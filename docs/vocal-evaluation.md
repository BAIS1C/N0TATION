# Vocal lead sheets in 0.2.0

Codex Desktop GPT-6 (gpt-6) · 26 December 2026 SGT · Windows x86-64 · AMD Ryzen 9 9950X3D · 16 cores, 32 threads · Rust 1.95.0

## What changed on one stereo recording

The default CLI processed the same local 226.197-second, 48 kHz MP3 in each release. A separate SheetSage2 ABC served as a comparison. The track informed development and neither estimate has a human accuracy label. No reference notes or chord labels were supplied to N0TATION.

| Measure | 0.1.0 | 0.2.0 | Comparison ABC |
| --- | ---: | ---: | ---: |
| Notes in Vocal / Ins | 0 / 1,074 | 669 / 0 | 586 / 0 |
| Written MIDI range | 43 to 104 | 65 to 84 | 65 to 87 |
| Adjacent jumps over 12 semitones | 133 | 0 | 2 |
| Grid collisions omitted | 3 | 0 | Unknown |
| Key | G minor | G minor | G minor |
| Quarter BPM, meter | 133.3, 4/4 | 133, 4/4 | 66, 2/4 |
| Written duration with padding | 226.86 s | 227.37 s | 227.27 s |
| Default note length | 1/32 | 1/16 | 1/16 |
| Chord symbols | 140 | 65 | 151 |
| ABC bytes | 6,880 | 3,594 | 2,827 |
| Flash score suffix tokens | 5,101 | 2,504 | 1,967 |

The saved 0.2 ABC was read back independently. All 669 note pitches, starts and durations and all 65 chord positions matched the written JSON score. Flash v6 and v9 accepted both releases, extracted the tempo, key and meter and preserved the score suffix through a local tokenizer round trip. A control missing the key was rejected. This tested ingestion only. No model inference or audio rendering was performed.

## How closely do the scores agree?

Match onsets one to one within 80 ms, combining voices from time zero without a timing offset or duration requirement. Pitch-class F1 ignores octaves. Frame agreement samples every 10 ms, excluding frames silent in both scores for the feature being compared.

| Compared with the same ABC | 0.1.0 | 0.2.0 |
| --- | ---: | ---: |
| Onset F1 | 43.98% | 43.19% |
| Pitch-class and onset F1 | 12.53% | 12.75% |
| Written pitch and onset F1 | 1.20% | 12.59% |
| Active written pitch set agreement | 3.70% | 24.84% |
| Chord root agreement | 61.05% | 65.00% |
| Chord root and known quality agreement | 10.44% | 14.32% |

**The octave choice matters.** The 0.2 detector returned MIDI 53 to 72. Its median of 63 triggered a uniform one-octave lift in the written score. With `--octave 0`, pitch and onset F1 was **0.00%**. The default matched 79 written pitches at matching onsets. Pitch-class F1 barely changed and onset F1 decreased slightly. A narrower, more readable line can still track accompaniment or miss the singer.

Specifying `--bpm 66 --meter 2` increased written pitch and onset F1 to 17.58% and onset F1 to 63.18%. The coarser time grid lost 49 attacks and produced a partial score. Those settings require prior knowledge of the comparison score. The default keeps the estimated pulse.

## CPU time

The release CLIs ran in alternating order. After one warm-up per version, each timed process started fresh, decoded the recording, analysed it, wrote four files to a new folder and exited. The timer excluded builds, consumer checks and model inference. The OS file cache could be warm. Within each series all ABC and MIDI files were byte-identical.

| Default CLI | Elapsed seconds, five runs | Median |
| --- | --- | ---: |
| 0.1.0 | 0.2920, 0.3337, 0.3541, 0.2828, 0.3092 | 0.3092 s |
| 0.2.0 | 0.3288, 0.3649, 0.4095, 0.3549, 0.3511 | 0.3549 s |

The new vocal default added 46 ms to the median, about 15%. It processed about 637 seconds of audio per second of wall time. These measurements are specific to this recording and machine.

### Earlier instrumental case

On the separate 109.504-second file from the [0.1 timing study](benchmark.md), `--instrumental --treble` took 0.1829, 0.1793, 0.2153, 0.1770 and 0.1884 seconds. The median was 0.1829 seconds. The earlier SheetSage2 CPU worker median was 56.9872 seconds on that file, including startup and model loading. The two series ran at different times. This ratio does not measure vocal-mode speed or equal accuracy. The 0.2 instrumental result had 611 notes, 16 chord symbols, 13.42% pitch and onset F1 and 44.42% chord root agreement against the earlier output.
