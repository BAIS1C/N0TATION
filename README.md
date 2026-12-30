# N0TATION

Turn a recording into a vocal lead sheet, or split a mix into four editable MIDI parts. **Sustain is the default vocal engine** in the main `n0tation` command and Rust library. It checks repeated syllables, short pitch scoops and quiet gaps before writing the notes.

**0.4.0-dev on main** · [MIT + NO CLAUDE (MITNC-1.0)](LICENSE) · [How it works](docs/architecture.md)

| Starting point | Command after building | What you get |
| --- | --- | --- |
| A recording | `n0tation song.mp3 lead` | Vocal ABC, MIDI, event times and phrases on CPU |
| Four aligned WAVs | `n0tation stems parts` | A lead sheet, combined MIDI and separate MIDI and JSON for each stem on CPU |
| A stereo WAV and [Stem Fission Small](#separate-a-mix-locally) | `n0tation mix.wav take --weights ../weights` | Four WAVs on disk, plus the complete four-part transcription |

## Build once

Use Rust 1.88 or later. The first build fetches Rust dependencies. Run from the repository root.

```sh
git clone https://github.com/BAIS1C/N0TATION.git
cd N0TATION
cargo build --release --locked
cargo run --release --locked -- song.mp3 lead
```

Replace `song.mp3` with a local recording. The executable is `./target/release/n0tation` or `.\target\release\n0tation.exe` in Windows PowerShell. Omit the destination for a sibling folder named `song.mp3.n0tation`. Choose a fresh directory for each take. An interrupted run can leave incomplete files.

Upgrading from 0.3? Rebuild from main. There is no second Rust binary to install. The old [Lines experiment](https://github.com/BAIS1C/N0TATION/tree/main/experiments/lines) remains available for comparisons.

## Score one recording

The CPU route supports MP3, PCM WAV, FLAC, Ogg Vorbis and AAC in M4A. Supply one track of 1 to 600 seconds at 8 to 192 kHz, up to 256 MiB. Stereo focus is available through 96 kHz. No model, Python or network is needed for this route.

```sh
n0tation song.wav guided --vocal-stem vocals.wav
n0tation song.wav waltz --bpm 96 --meter 3 --title "First take"
n0tation solo.flac solo-score --instrumental
```

- With `--vocal-stem`, Sustain follows the isolated voice and takes tempo, key and chords from the mix. Keep both files aligned at sample zero. Rates may differ. Durations must match within 20 ms. A silent vocal fails.
- Vocal scores use a 1/128 grid. `--instrumental` uses the instrumental tracker and a 1/32 grid. `--treble` favours a moving upper line. `--octave -2` through `--octave 2` transpose only the written part. The default keeps detected pitch.
- The default is one estimated tempo in 4/4. Use `--bpm` for 40 to 240 BPM and `--meter` for 2, 3 or 4 quarter notes per bar. These score options apply to single files.

## Score existing stems

Put `vocals.wav`, `drums.wav`, `bass.wav` and `other.wav` in a folder called `stems`. Start them at sample zero with the same rate and frame count. A pitched vocal is required. Run `n0tation stems parts`. This route bypasses the separator, even when weights are configured.

## Separate a mix locally

Start with a **stereo 44.1 kHz WAV, 8 to 600 seconds**. The optional separator needs an NVIDIA GPU with CUDA BF16 support. Install the dependencies and checkpoints separately. N0TATION verifies both checkpoint hashes before loading them and does not download models.

1. Use Python 3.11 or later with compatible CUDA PyTorch, torchaudio, NumPy and SoundFile. Install [Meta Stem Fission at revision 68b464e](https://github.com/facebookresearch/stem-fission/tree/68b464ecb92f6d6b60747e52a46279b77e401db5) and its dependencies, or add its checkout root to `PYTHONPATH`. The runner uses that revision's window and final chunk helpers.
2. Obtain the [v1-Small weights](https://huggingface.co/facebook/stem-fission/tree/ae009a93ae9a4eeecc05568b55ce9f13056ca335) under their upstream terms. Place `stem-fission-v1-Small-encoder-da2aaa09.pt` and `stem-fission-v1-Small-separator-967e9642.pt` together outside the checkout.
3. Activate that environment or set `N0TATION_PYTHON` to its interpreter. Pass the weights directory once per command, or set `N0TATION_WEIGHTS` to make separation automatic for a mix.

```sh
./target/release/n0tation mix.wav take --weights ../weights
```

In PowerShell, with the weights folder next to the checkout, you can set the default for the current session.

```powershell
$env:N0TATION_WEIGHTS = (Resolve-Path ..\weights).Path
.\target\release\n0tation.exe mix.wav take
```

A single run writes four stereo float WAVs, `timings.json` and a `score/` folder in `take/`. Add `--runs 3` to repeat the complete separation and scoring process in `take/0`, `take/1` and `take/2`. The first run loads the model. Subsequent runs reuse it and read the mix again. A new CLI process starts cold. For CPU-only scoring when weights are configured, use `--no-separate`. Supplying an isolated vocal or selecting instrumental mode also bypasses the configured model.

## Read the score

| File | Contents |
| --- | --- |
| `score.abc` and `score.mid` | Lead and chord symbols or markers, with MIDI at 960 pulses per quarter |
| `events.json` and `analysis.json` | Original events, written score, engine, grid, tempo, key, counts and timings |
| `phrases.json` | Vocal groups separated by at least 350 ms. Zero-based ranges refer to the file named in `source`. |
| `full.mid` | Four editable tracks on the shared clock, with detected times rounded to ticks |
| `vocals`, `bass`, `drums`, `other` with `.mid` and `.json` extensions | Individual parts and original event times in seconds |
| `timeline.json` and `grid*.abc` | Rhythm estimates and alternate timing grids for the four-part take |

The last three rows are specific to four-part output. Check `omitted` for four parts or `grid_collisions_omitted` for one recording. Zero omissions means the detected notes fit the grid. It says nothing about missed notes. Review repeated syllables, soft consonants and short semitone turns by ear. Bass and other each follow one line. Drums use three estimated classes. Four-part scoring uses a fixed tempo in 4/4.

## Use the Rust library

```toml
[dependencies]
n0tation = { git = "https://github.com/BAIS1C/N0TATION.git", branch = "main", default-features = false }
```

```rust
use n0tation::{Options, Transcription, transcribe};

fn analyse(samples: &[f32], rate: u32) -> Result<Transcription, String> {
    transcribe(samples, rate, &Options::default())?.fine_vocal_score()
}
```

Supply finite mono PCM with nominal amplitude from -1 to 1. `transcribe`, `transcribe_mix` and `transcribe_with_vocal_stem` use Sustain for vocals. The library keeps the 1/16 vocal output grid for compatibility. Call `fine_vocal_score()` for the CLI's 1/128 grid. With default features enabled, `parts::transcribe(input_dir, output_dir)` reads four stems and writes the score. Python runs only from the CLI when separation is configured.

## Verify locally

```sh
cargo fmt --all -- --check
cargo test --release --locked
cargo test --release --locked --no-default-features
cargo clippy --release --locked --all-targets -- -D warnings
python -B tests/test_separation.py
```

The Python checks need NumPy and SoundFile. The Rust tests and Python checks use synthetic inputs. No song, score fixture or model weights ship with the source.

## Licence

N0TATION is source-available under [MIT + NO CLAUDE 1.0](LICENSE) (`LicenseRef-MITNC-1.0`). Section 2 excludes Anthropic and the other parties it defines. The [original licence template](https://github.com/the-shop/mitnc/blob/8dea197056e82416279401cd7223d6ff8ad0f198/versions/MITNC-1.0/LICENSE) is pinned to version 1.0. Dependencies retain their own licences, including MPL-2.0 for the optional Symphonia decoder family. See [dependency notes](docs/dependencies.md).

Engineering · Codex Desktop GPT-6 (gpt-6) · 30 December 2026 SGT
