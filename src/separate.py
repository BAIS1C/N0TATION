"""Local Stem Fission Small separation and N0TATION Sustain transcription.

Codex Desktop GPT-6 (gpt-6). Use the upstream package and weights locally.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack

RATE = 44_100
WINDOW = 8 * RATE
HOP = 7 * RATE
PINS = {
    "stem-fission-v1-Small-encoder-da2aaa09.pt":
        "da2aaa09c546e89a4cb7329797e0dc8c7430befb42652e62fe184f6b71b3ceee",
    "stem-fission-v1-Small-separator-967e9642.pt":
        "967e9642af28005e741453542be00846cccb0dbd58bff67c0164514f60ebcef3",
}


def arguments():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mix", type=Path, help="stereo 44.1 kHz WAV, 8 to 600 seconds")
    parser.add_argument("output", type=Path, help="new directory for numbered runs")
    parser.add_argument("--weights", type=Path, required=True, help="local v1-Small files")
    parser.add_argument("--lines", type=Path, required=True, help="compiled Rust binary")
    parser.add_argument("--runs", type=int, default=1, help="reuse the loaded separator")
    parser.add_argument("--batch", type=int, choices=(1, 2, 4), default=1)
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    if args.output.exists():
        parser.error("output already exists, choose a new directory")
    if not args.mix.is_file() or not args.lines.is_file():
        parser.error("supply an existing input WAV and lines executable")
    if not args.weights.is_dir():
        parser.error("supply the local model directory")
    return args


def check_weights(folder):
    for name, expected in PINS.items():
        path = folder / name
        with path.open("rb") as handle:
            actual = hashlib.file_digest(handle, "sha256").hexdigest()
        if actual != expected:
            raise ValueError(f"Wrong v1-Small checkpoint digest for {name}")


def load_small(folder):
    import torch
    from stem_fission import MODELS, StemSeparator
    from stem_fission.encoder import AudioEncoder
    from stem_fission.pipeline import CHUNK_LENGTH
    from stem_fission.separator import SAMPLE_RATE, Separator

    if not torch.cuda.is_available() or not torch.cuda.is_bf16_supported():
        raise RuntimeError("The separation runner requires CUDA with BF16 support")
    if SAMPLE_RATE != RATE or CHUNK_LENGTH != WINDOW:
        raise ValueError("Unexpected Stem Fission sample rate or window")
    spec = MODELS["v1-Small"]
    ((names, separator_file),) = spec.separator_weights.items()
    if (len(names) != 4 or set(names) != {"vocals", "drums", "bass", "other"}
            or spec.residual is not None or not spec.extend_edges
            or {spec.encoder_weights, separator_file} != set(PINS)):
        raise ValueError("Unexpected Stem Fission model definition")
    def local_module(factory, config, name):
        # Only load the two verified local checkpoints. Avoid network loaders.
        state = torch.load(folder / name, map_location="cpu", weights_only=True, mmap=True)
        with torch.device("meta"):
            module = factory(config)
        tensors = {k: v.to(device="cuda", dtype=torch.bfloat16) for k, v in state.items()}
        module.load_state_dict(tensors, strict=True, assign=True)
        return module.eval().requires_grad_(False)

    encoder = local_module(AudioEncoder, spec.encoder, spec.encoder_weights)
    net = local_module(Separator, spec.separator, separator_file)
    return StemSeparator(encoder, {names: net}, spec.stems, passes=1, overlap=2,
                         extend_edges=spec.extend_edges)


def separate_to(model, wave, folder, batch_size):
    import numpy as np
    import soundfile as sf
    import torch

    # Network outputs follow the separator mapping, which can have a
    # different order from the advertised model stem list.
    ((names, net),) = model.separators.items()
    frames = wave.shape[1]
    pad = WINDOW - HOP
    x = torch.nn.functional.pad(wave.to(model.device), (pad, pad), mode="reflect")
    starts = range(0, frames + pad, HOP)
    covered = [s for s in starts if s + WINDOW <= x.size(1)]
    total = torch.zeros(4, 2, x.size(1), device=model.device)
    weights = torch.zeros(x.size(1), device=model.device)
    boundary = pad
    pending = []
    with ExitStack() as stack:
        files = [
            stack.enter_context(sf.SoundFile(
                folder / f"{name}.wav", "x", RATE, 2, subtype="FLOAT", format="WAV"
            ))
            for name in names
        ]
        writer = stack.enter_context(ThreadPoolExecutor(max_workers=1))

        def commit(host, ready):
            ready.synchronize()
            pcm = host.numpy()
            if not np.isfinite(pcm).all():
                raise ValueError("Separator produced non-finite audio")
            for output, samples in zip(files, pcm, strict=True):
                output.write(samples)

        def flush(limit):
            nonlocal boundary
            end = min(frames + pad, limit)
            if end <= boundary:
                return
            # Future windows cannot affect the prefix below this boundary.
            block = total[..., boundary:end] / weights[boundary:end]
            block = block.transpose(1, 2).contiguous()
            host = torch.empty_like(block, device="cpu", pin_memory=True)
            host.copy_(block, non_blocking=True)
            ready = torch.cuda.Event()
            ready.record()
            pending.append(writer.submit(commit, host, ready))
            boundary = end

        for i in range(0, len(covered), batch_size):
            group = covered[i:i + batch_size]
            inputs = torch.stack([x[:, s:s + WINDOW] for s in group])
            estimates = net(inputs, model.encoder(inputs), model.passes)
            for start, prediction in zip(group, estimates, strict=True):
                end = start + WINDOW
                w = model._window(WINDOW, start == 0, end == x.size(1))
                total[..., start:end].addcmul_(prediction, w)
                weights[start:end] += w
            flush(group[-1] + HOP)
            del inputs, estimates, prediction

        for start in starts[len(covered):]:
            tail = model._separate_chunk(x[:, start:])
            w = model._window(tail.size(-1), False, True)
            total[..., start:] += tail * w
            weights[start:] += w
        flush(frames + pad)
        for future in pending:
            future.result()
        if any(f.tell() != frames for f in files):
            raise ValueError("Stem length changed")
    torch.cuda.synchronize()


def read_mix(path):
    import numpy as np
    import soundfile as sf

    with sf.SoundFile(path) as f:
        if f.format not in ("WAV", "WAVEX") or f.samplerate != RATE or f.channels != 2:
            raise ValueError("Expected a stereo 44.1 kHz WAV")
        if not WINDOW <= f.frames <= 600 * RATE:
            raise ValueError("Audio must last 8 to 600 seconds")
        pcm = f.read(dtype="float32", always_2d=True)
        if len(pcm) != f.frames or not np.isfinite(pcm).all():
            raise ValueError("Incomplete or non-finite PCM")
        if not 0 < np.max(np.abs(pcm)) <= 16:
            raise ValueError("Silent or out-of-range audio")
        return pcm


def main():
    start = time.perf_counter()
    args = arguments()
    exe = args.lines.resolve(strict=True)
    check_weights(args.weights)
    import torch

    torch.set_num_threads(8)
    model = None
    for run in range(args.runs):
        before = time.perf_counter()
        dest = args.output if args.runs == 1 else args.output / str(run)
        wave = torch.from_numpy(read_mix(args.mix).T.copy())
        decoded = time.perf_counter()
        if model is None:
            model = load_small(args.weights)
            torch.cuda.synchronize()
            args.output.mkdir(parents=True, exist_ok=False)
        if args.runs > 1:
            dest.mkdir()
        ready = time.perf_counter()
        with torch.inference_mode():
            separate_to(model, wave, dest, args.batch)
        written = time.perf_counter()
        subprocess.run([os.fspath(exe), os.fspath(dest), os.fspath(dest / "score")],
                       check=True, stdout=subprocess.DEVNULL)
        end = time.perf_counter()
        timings = {
            "run": run, "batch": args.batch, "gpu": torch.cuda.get_device_name(0),
            "decode_s": decoded - before, "model_load_s": ready - decoded if not run else 0,
            "separate_and_write_s": written - ready, "score_s": end - written,
            "first_output_s": end - start if not run else None,
            "loaded_request_s": end - before if run else None,
        }
        with (dest / "timings.json").open("x", encoding="utf8") as f:
            json.dump(timings, f, indent=2)
        print(json.dumps(timings), flush=True)


if __name__ == "__main__":
    main()
