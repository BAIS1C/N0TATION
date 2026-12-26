# N0TATION

**Local audio to ABC lead sheet and MIDI in Rust.** N0TATION estimates one foreground melody, tempo, key and major/minor chord changes from a recording. It runs on the CPU without Python, model weights, a GPU or a network connection.

**Experimental · [MIT + NO CLAUDE (MITNC-1.0)](LICENSE)**

On one 109.5-second MP3, the release CLI finished in **0.200 s** median across five fresh processes on a Ryzen 9 9950X3D. The earlier SheetSage2 CPU worker took 56.987 s on the same file. The two scores differ substantially. [Timing method and accuracy limitations](docs/benchmark.md)

## Try a recording

Use Rust 1.88 or newer with Cargo. The first build fetches dependencies.

```sh
git clone https://github.com/BAIS1C/N0TATION.git
cd N0TATION
cargo build --release --locked
cargo run --release --locked -- recording.mp3 first-take --treble
```

Run `target/release/n0tation` directly after building. On Windows the executable is `target\release\n0tation.exe`. You can also drop a recording onto it. A single input creates a sibling folder named `recording.mp3.n0tation`. The CLI refuses existing output folders.

```text
n0tation INPUT [NEW_DIRECTORY] [--treble] [--vocal] [--bpm 40..240] [--meter 3|4] [--title TEXT]
```

- `--treble` favours a moving high line in a busy arrangement. Start without it for a lower solo instrument.
- `--vocal` assigns the detected melody to the Vocal voice. The default voice is Ins. No vocal separation or lyrics are inferred.
- `--bpm` overrides automatic constant-tempo estimation. `--meter 3` selects 3/4. The default is 4/4.
- `--title` sets the single-line ABC title. The default is `N0TATION`.

The decoder supports MP3, PCM WAV, FLAC, Ogg Vorbis and AAC in M4A. Use a single audio track of 1 to 600 seconds, 8 to 192 kHz and up to 256 MiB. Channels are averaged to mono.

| Output | Contents |
| --- | --- |
| `score.abc` | Two voices, one melody, chord symbols when detectable, 1/32 units, rests and ties |
| `score.mid` | MIDI format 0 with tempo, meter, melody and chord markers at 960 pulses per quarter |
| `analysis.json` | Duration, tempo, key, counts, grid omissions, decode and transcription times |
| `events.json` | Raw note times in seconds and a quantized score in pulses |

Use `duration_s` for the original decoded duration. The ABC includes rests to complete its last bar. Review pitch, rhythm and chords before performing or publishing a score. Fast passages, octave ambiguity, tempo changes, silence between chords and dense mixes can cause errors. Event confidence is relative salience, not a probability.

## Use the Rust library

For a host that already supplies mono PCM, disable the decoder and CLI.

```toml
[dependencies]
n0tation = { git = "https://github.com/BAIS1C/N0TATION.git", tag = "v0.1.0", default-features = false }
```

```rust
use n0tation::{Options, Transcription, transcribe};

fn analyse(samples: &[f32], sample_rate: u32) -> Result<Transcription, String> {
    let options = Options { treble: true, ..Options::default() };
    transcribe(samples, sample_rate, &options)
}
```

Supply finite mono samples with nominal amplitude from -1 to 1. The result provides `abc`, `midi`, `score`, `events`, `duration_seconds` and `omitted_events`. With default features enabled, `n0tation::decode(path)` returns mono samples and the source sample rate.

## Verify locally

```sh
cargo fmt --all -- --check
cargo test --release --locked
cargo test --release --locked --no-default-features
cargo clippy --release --locked --all-targets -- -D warnings
```

Tests use synthetic signals. No recordings or reference scores are bundled. See the [module guide](docs/architecture.md) for the signal path.

## Licence

N0TATION is source-available under [MIT + NO CLAUDE 1.0](LICENSE) (`LicenseRef-MITNC-1.0`). Section 2 excludes Anthropic and the other parties it defines. The [original licence template](https://github.com/the-shop/mitnc/blob/8dea197056e82416279401cd7223d6ff8ad0f198/versions/MITNC-1.0/LICENSE) is pinned to version 1.0. Dependencies retain their own licences, including MPL-2.0 for the optional Symphonia decoder family. See [dependency notes](docs/dependencies.md).

Engineering · Codex Desktop GPT-6 (gpt-6) · 26 December 2026 SGT
