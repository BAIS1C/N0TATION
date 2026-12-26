# N0TATION

**Turn a recording into a vocal lead sheet and MIDI, locally in Rust.** The CLI and library estimate one foreground melody, key, constant tempo and chord symbols. They run on a CPU without Python, model weights or a network connection.

**Experimental · [MIT + NO CLAUDE (MITNC-1.0)](LICENSE)**

Version 0.2 defaults to a vocal score. On one 226-second stereo track the median process time was **0.355 seconds**. The result had no jumps larger than an octave and used 51% fewer Flash score tokens than 0.1. Pitch and rhythm agreement with another transcription remain low. [Read the measurements and limitations](docs/vocal-evaluation.md).

## Try a recording

Use Rust 1.88 or newer with Cargo. The first build fetches dependencies.

```sh
git clone https://github.com/BAIS1C/N0TATION.git
cd N0TATION
cargo build --release --locked
cargo run --release --locked -- recording.mp3 first-take
```

Run `target/release/n0tation` directly after building. On Windows the executable is `target\release\n0tation.exe`. You can also drop a recording onto it. A single input creates a sibling folder named `recording.mp3.n0tation`. The CLI refuses existing output folders.

```text
n0tation INPUT [NEW_DIRECTORY] [--treble] [--vocal|--instrumental] [--octave -2..2] [--bpm 40..240] [--meter 2|3|4] [--title TEXT]
```

| Goal | Option |
| --- | --- |
| Vocal lead sheet | Default or `--vocal`. Prefers centred harmonic sources, uses the Vocal voice and a 1/16 grid. |
| Keep detected pitches in ABC and MIDI | `--octave 0`. Otherwise vocal mode may shift the entire score one octave into a higher or lower register. |
| Transpose the written part | `--octave -2` through `--octave 2`. Raw events always retain detected pitches. |
| Instrumental or wider range | `--instrumental` uses the Ins voice, a 1/32 grid and no automatic octave shift. |
| Favour a moving high line | Add `--treble` to either mode. |
| Supply a known pulse or meter | `--bpm 96 --meter 3` for 96 BPM in 3/4. The defaults estimate one tempo and assume 4/4. |
| Name the score | `--title "First take"` sets a single-line ABC title. |

The decoder supports MP3, PCM WAV, FLAC, Ogg Vorbis and AAC in M4A. Use a single audio track of 1 to 600 seconds, 8 to 192 kHz and up to 256 MiB. Stereo focus is available through 96 kHz. Other layouts and higher rates use the channel average.

## Read the result

| File | Contents |
| --- | --- |
| `score.abc` | Four-bar blocks with Vocal and Ins voices, one melody, chord symbols when detected, rests and ties |
| `score.mid` | Format 0 with tempo, meter, the written melody and chord markers at 960 pulses per quarter |
| `analysis.json` | Source duration, voice, tempo, key, written octave shift, counts, partial status and timings |
| `events.json` | Raw detections in seconds plus the written score in pulses |

Check `written_octaves` before comparing pitches. With eight or more notes, the vocal default raises a median MIDI pitch of 65 or lower by one octave, or lowers a median of 78 or higher by one octave. The shift applies to every written note. Use `--octave 0` when matching the sound of a recording matters.

Check `partial` and `grid_collisions_omitted` for attacks that could not fit the grid. Zero omissions means all detected events fit. The detector can still miss notes or follow accompaniment. Use `duration_s` for the source duration. ABC rests complete the last bar. Review the result before using it for performance. This is a single-line estimate without lyrics or stem separation.

## Use the Rust library

For a host that supplies PCM, disable the decoder and CLI.

```toml
[dependencies]
n0tation = { git = "https://github.com/BAIS1C/N0TATION.git", tag = "v0.2.0", default-features = false }
```

```rust
use n0tation::{Options, Transcription, transcribe};

fn analyse(samples: &[f32], sample_rate: u32) -> Result<Transcription, String> {
    let options = Options { octave: Some(0), ..Options::default() };
    transcribe(samples, sample_rate, &options)
}
```

Supply finite mono samples with nominal amplitude from -1 to 1. For stereo use `transcribe_mix(&mid, Some(&side), sample_rate, &options)` where mid is (left + right)/2 and side is (left - right)/2. With default features, `decode_mix(path)` supplies these channels. The mono `decode(path)` API remains available.

**Migrating from 0.1** Set `vocal: false` to keep instrumental routing. Add `octave: None` to complete `Options` literals or use `..Options::default()`. Output layout, timing and chord estimates have changed in both modes.

## Verify locally

```sh
cargo fmt --all -- --check
cargo test --release --locked
cargo test --release --locked --no-default-features
cargo clippy --release --locked --all-targets -- -D warnings
```

Tests use synthetic signals. No recordings or reference scores are bundled. See the [module guide](docs/architecture.md) for the signal path and [0.1 benchmark](docs/benchmark.md) for the earlier CPU comparison.

## Licence

N0TATION is source-available under [MIT + NO CLAUDE 1.0](LICENSE) (`LicenseRef-MITNC-1.0`). Section 2 excludes Anthropic and the other parties it defines. The [original licence template](https://github.com/the-shop/mitnc/blob/8dea197056e82416279401cd7223d6ff8ad0f198/versions/MITNC-1.0/LICENSE) is pinned to version 1.0. Dependencies retain their own licences, including MPL-2.0 for the optional Symphonia decoder family. See [dependency notes](docs/dependencies.md).

Engineering · Codex Desktop GPT-6 (gpt-6) · 26 December 2026 SGT
