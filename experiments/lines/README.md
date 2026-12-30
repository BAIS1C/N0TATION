# Lines · Original four-stem experiment

For current use, build [N0TATION from the repository root](../../README.md). The default command includes Sustain and handles both files and stem folders. This earlier detector and its separate runner remain here for reproducible comparisons.

Codex Desktop GPT-6 (gpt-6) · 30 December 2026 SGT

**Already have stems?** Build the Rust program and point it at four aligned WAVs. Starting with a stereo mix? The optional Python runner uses local Stem Fission Small checkpoints to separate the mix, then invokes the same Rust program. Both routes produce a vocal lead sheet, a combined MIDI file and separate annotations for each part.

This experiment lives in its own Cargo workspace. Keep it inside the N0TATION checkout because it shares the [root signal processing and score modules](../../docs/architecture.md). It does not change the default CLI.

## Build and test

Run from the repository root with Rust 1.88 or newer. The first command prepares the Cargo cache. Skip it when dependencies are already available.

```sh
cargo fetch --locked --manifest-path experiments/lines/Cargo.toml
cargo build --locked --release --offline --manifest-path experiments/lines/Cargo.toml --bin lines --target-dir target/lines
cargo test --locked --release --offline --manifest-path experiments/lines/Cargo.toml --all-targets --target-dir target/lines
```

## Transcribe existing stems

Supply a folder containing `vocals.wav`, `drums.wav`, `bass.wav` and `other.wav`. Use the same start time, sample rate and frame count for all four files. The accepted duration is 1 to 600 seconds. A pitched vocal is required. Use a new output directory whose parent exists.

```sh
./target/lines/release/lines stems score
```

On Windows in PowerShell, run `& .\target\lines\release\lines.exe .\stems .\score`. A single file in place of the input directory runs a vocal diagnostic that writes three JSON predictions only.

## Separate and transcribe a local mix

Use a stereo 44.1 kHz WAV lasting 8 to 600 seconds. The separation runner requires an NVIDIA GPU with BF16 support. Memory use grows with song length. Start with batch size one.

1. Prepare Python 3.11 or later with CUDA PyTorch and torchaudio compatible with the upstream package, NumPy and SoundFile. Use a local installation of [Stem Fission at revision 68b464e](https://github.com/facebookresearch/stem-fission/tree/68b464ecb92f6d6b60747e52a46279b77e401db5) with its dependencies. Alternatively, put that checkout's root on `PYTHONPATH` in the prepared environment. The runner uses the upstream window and final chunk helpers, which can change between versions.
2. Obtain [the v1-Small checkpoints](https://huggingface.co/facebook/stem-fission/tree/ae009a93ae9a4eeecc05568b55ce9f13056ca335) separately. Retain the applicable upstream license notices. Put `stem-fission-v1-Small-encoder-da2aaa09.pt` and `stem-fission-v1-Small-separator-967e9642.pt` in a directory called `weights` outside this checkout. The runner checks both SHA-256 digests and reads only local files.
3. In the examples below the mix and weights directory are next to the repository. Replace the example arguments with your own paths. Choose a fresh output directory each time.

```sh
python -B experiments/lines/test_runner.py
python -B experiments/lines/separate.py ../mix.wav ../take01 --weights ../weights --lines ./target/lines/release/lines --runs 2
```

The second command also works in PowerShell with the Windows binary.

```powershell
python -B experiments/lines/separate.py ..\mix.wav ..\take01 --weights ..\weights --lines .\target\lines\release\lines.exe --runs 2
```

The runner uses one pass, eight-second windows and seven-second hops. This differs from the upstream default overlap. It writes completed audio while the GPU processes later windows. Only after all four WAVs close does Rust read them. With `--runs 2`, both runs read the mix and separate it from scratch. Run zero includes model loading. Run one reuses the loaded separator. Use `--runs 1` for a single take.

## Read the output

The Python route creates `take01/0/` and optionally more numbered directories. Each contains four stereo float WAVs, `timings.json` and a `score/` folder. The Rust-only route writes that score folder directly. Keep the stems aligned at sample zero and allow headroom for peaks above unity. An interrupted or failed run may leave incomplete files.

| File inside the score folder | Contents |
| --- | --- |
| `full.mid` | Four editable parts at detected times rounded to MIDI ticks |
| `vocals`, `drums`, `bass`, `other` with `.mid` and `.json` extensions | One MIDI part and its original event times in seconds |
| `score.abc` and `score.mid` | Vocal lead and chord markers on a 1/128 grid |
| `grid32.abc`, `grid64.abc`, `grid256.abc` | Alternative timing grids for the same detected lead |
| `phrases.json` | Zero-based ranges in `vocals.json`, grouped by pauses of at least 350 ms |
| `events.json`, `analysis.json`, `timeline.json` | Detected and written notes, diagnostics, and rhythm estimates |

The vocal path checks harmonic peaks and periodicity every 5 ms, then checks dips and renewed energy for repeated attacks. It can confuse short slides with new notes. Phrase ranges are navigation cues. The score assumes 4/4 and a fixed tempo. The bass and other instrument tracks each follow a single line. Drums use three estimated classes. Validate pitches, boundaries and chords before using the result as a performance score.

The [repository license](../../LICENSE) covers this experiment. Upstream software, weights and recordings are not distributed here.
