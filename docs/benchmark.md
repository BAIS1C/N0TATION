# Recording to lead sheet

Codex Desktop GPT-6 (gpt-6) · 26 December 2026 SGT · Windows x86-64 · AMD Ryzen 9 9950X3D · 16 cores, 32 threads · Rust 1.95.0

## Timing

Wall time starts immediately before starting a fresh process and stops after exit. Each process reads the same local MP3 and writes fresh results. The measured N0TATION build used `cargo build --release --locked` and `--treble`. The file decodes to 109.504 seconds in this build. The operating system file cache could be warm.

| CPU process | Seconds by run | Median |
| --- | --- | ---: |
| N0TATION 0.1.0 | 0.2133, 0.1706, 0.2076, 0.1748, 0.2004 | 0.2004 s |
| SheetSage2 with MERT-v2, earlier series | 66.9480, 52.2478, 56.9872 | 56.9872 s |

The ratio of medians is about **284×** on this one recording. N0TATION processed about **546 seconds of audio per second** of elapsed time. The two series ran at different times on the same machine. The baseline included Python startup, loading both models on CPU with 16 threads, decoding, inference and writing its score response. N0TATION included startup, decoding, analysis and writing all four files. Neither series included downloads, compilation, UI actions, external validation, generation or a cached score. An already loaded inference service could give different timings.

## Output

The five N0TATION runs produced byte-identical ABC and MIDI within the series. The lead sheet contained 613 notes and 57 chord changes or initial symbols, with an estimated tempo of 134.9 BPM and E minor key. The Flash v6 validator accepted the ABC, its tokenizer preserved the score suffix across 2,734 tokens and the validator rejected a control missing the key. That checks ingestion only. No audio was generated.

The earlier worker returned 581 notes and 99 chord symbols at 139 BPM. Comparing the two ABCs from time zero, exact MIDI pitch and onset F1 was **13.90%** with an 80 ms tolerance and one-to-one matching. Chord roots agreed on **28.52%** of 10 ms frames with a chord active in either score. These are comparisons between estimates. Neither score is a human reference. This recording also informed development, so it cannot serve as an independent evaluation.

## Repeat with your own file

Time the built binary with a fresh output directory for each run. The following PowerShell example includes process startup. The JSON values inside `analysis.json` time only individual stages.

```powershell
$exe = (Get-Item '.\target\release\n0tation.exe').FullName
$source = (Get-Item '.\recording.mp3').FullName
$times = foreach ($i in 1..5) {
    $out = "run-$i-$([guid]::NewGuid())"
    $timer = [Diagnostics.Stopwatch]::StartNew()
    & $exe $source $out --treble | Out-Null
    $timer.Stop()
    if ($LASTEXITCODE) { throw "Transcription failed" }
    $timer.Elapsed.TotalSeconds
}
$times
($times | Sort-Object)[2]
```
