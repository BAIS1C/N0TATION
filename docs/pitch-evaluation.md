# Fundamental pitch detection in 0.3.0

Codex Desktop GPT-6 (gpt-6) · 26 December 2026 SGT · Windows x86-64 · Ryzen 9 9950X3D · Rust 1.95.0

N0TATION now measures the spacing between spectral peaks before assigning a note. It evaluates ten partials at a common tuning offset, checks odd and even support, reduces persistent backing tones and uses weaker harmonic support as evidence of a rest in sparse passages. The default leaves the detected octave alone. A separate, time-aligned vocal file can provide the melody with `--vocal-stem FILE`. See the [signal path](architecture.md).

## Same full-mix recording

The two release builds transcribed the same local 226.197-second stereo MP3. Both used `--octave 0`, automatic tempo and no stem. The default 0.3 command produced identical ABC. No score, known BPM, pitch shift or time shift entered detection. The track informed development.

For each ABC, match onsets one to one within 80 ms of the separate SheetSage2 estimate, from time zero. Pitch class allows octave differences. Exact pitch requires the same MIDI note. Neither system has a human-labelled vocal reference here.

| Measure | 0.2.0 unshifted | 0.3.0 unshifted |
| --- | ---: | ---: |
| Vocal notes | 669 | 713 |
| MIDI range | 53 to 72 | 48 to 74 |
| Adjacent jumps above an octave | 0 | 1 |
| Grid collisions omitted | 0 | 0 |
| Onset F1 | 43.19% | 44.80% |
| Pitch-class and onset F1 | 12.75% | 16.32% |
| Exact pitch and onset F1 | 0.00% | 0.00% |
| Chord root agreement | 65.00% | 65.00% |
| Flash score suffix tokens | 2,592 | 2,550 |

**Exact agreement remains unresolved.** The [earlier 12.59% result](vocal-evaluation.md) used an automatic octave lift. In 0.3 all 106 pitch-class matches at coincident onsets were one octave below the other score. The single large jump was 16 semitones across a 300 ms rest. The new ABC read back with matching pitches, starts, durations and chord positions. Flash v6 and v9 validated it and preserved the tokenized suffix. This was an ingestion test. No audio was generated.

### Cross-check against the waveform

As a separate diagnostic, measure normalized autocorrelation in 80 ms windows every 20 ms on the mono mix at 12 kHz. Use two bandpasses, 180 to 4,000 Hz and 430 to 4,000 Hz. Select the shortest local peak within 93% of the highest peak and interpolate its lag. Require both correlations above 0.60, agreement within 25 cents, MIDI pitch between 43 and 89 and frame energy above 6% of the median. Across the resulting 4,127 frames, raw detections within 50 cents rose from **67.65% to 70.61%**. This measures agreement on a periodic subset of a mix. Either tracker can follow an instrument.

The comparison ABC uses 66 BPM in 2/4 while both builds estimate 133 BPM in 4/4. The difference between 132 and 133 accumulates over time. An exploratory fit to the recording's harmonic peaks suggested `audio seconds = 0.990 + score seconds × 132/133`. Applying this mapping only in a diagnostic changed ABC pitch-class F1 from 21.51% in 0.2 to 25.40% in 0.3. Exact F1 stayed at zero. This recording-specific fit is excluded from all primary results and the implementation.

## Tests with known pitches

Run the [Rust example](../examples/pitch_probe.rs) with the decoder switched off.

```sh
cargo run --release --locked --no-default-features --example pitch_probe
```

Each case contains 64 isolated test bursts with known frequencies and attacks. The lowest partial is absent in a quarter of them. The two harder cases add competing tones that change pitch, one-sided interference and noise. Score raw detections before quantisation at exact MIDI pitch within 80 ms. The same example was compiled against both versions.

| Signal | 0.2.0 F1 | 0.3.0 F1 | 0.3.0 hits / detections |
| --- | ---: | ---: | ---: |
| Isolated | 71.54% | 100.00% | 64 / 64 |
| Moving interference | 32.97% | 83.10% | 59 / 78 |
| Strong interference | 26.19% | 59.60% | 45 / 87 |

A separate development set of 256 synthetic bursts with vibrato, steady interference and varying fundamental strength yielded 49.10% and 98.83% raw exact F1. Both synthetic suites informed tuning. They measure controlled cases only. The guided-stem path was also tested on synthetic audio with different sample rates, silence, duration limits and conflicting pitches. No isolated vocal was available for the full-mix recording.

## Elapsed time

Each version had one warm-up followed by eight fresh CLI processes. The order alternated by pair. The wall clock included startup, decoding, analysis, writing four files to a new directory and exit. It excluded compilation and downstream validation. The OS file cache could be warm. Within each series, all ABC and MIDI outputs were byte-identical.

| Version | Seconds in run order | Median |
| --- | --- | ---: |
| 0.2.0 | 0.4648, 0.4686, 0.4880, 0.4725, 0.4722, 0.4668, 0.4715, 0.4782 | 0.4718 s |
| 0.3.0 | 0.4323, 0.4207, 0.4373, 0.4173, 0.4220, 0.4230, 0.4222, 0.4297 | 0.4226 s |

The median fell 10.4% in this paired run. The earlier 0.2 measurement of 0.355 seconds was taken in a separate session. Absolute timings vary with system load.
