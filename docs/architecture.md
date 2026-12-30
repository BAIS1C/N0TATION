# N0TATION module guide

Codex Desktop GPT-6 (gpt-6) · 30 December 2026 SGT

## Input and boundaries

The CLI selects a pipeline by input. A directory calls `parts::transcribe` on aligned vocals, drums, bass and other WAVs. It never launches Python. For a mix with `--weights` or `N0TATION_WEIGHTS`, the CLI launches the embedded `src/separate.py` runner with the current Rust executable. The runner verifies the two local Small checkpoint hashes before loading, writes four stereo WAVs and calls the same executable on their directory. It reads eight-second windows with seven-second hops and closes the writers before starting Rust. Model code and weights are user-installed.

A file without a configured separator uses Rust on CPU. The PCM API needs no paths, subprocesses, model weights or network. Reject invalid settings, unsupported media, oversized input and silence. Keep sample zero as the time origin. Do not include recordings in this repository.

`decode` and `transcribe` support mono. `decode_mix` preserves the stereo difference channel through 96 kHz. `transcribe_mix` accepts a channel average and an optional sample-aligned half-difference. The CLI skips side-channel allocation for instrumental runs.

With a separate vocal stem, `transcribe_with_vocal_stem` measures pitch and note attacks on the stem and obtains tempo, key and chords from the mix. Check finite PCM, rate, mode and duration before analysis. Match both signals at sample zero. End padding or trimming is limited to 20 ms. A silent stem must fail.

## Analysis

Resample each signal to 12 kHz. A windowed spectrum every 10 ms supplies tuning, spectral flux and harmonic peaks. Vocal mode tests candidate fundamentals from MIDI 43 through 88. Project the stereo-weighted peaks onto a fine log-frequency grid. Test ten partial positions at a common offset in sixths of a semitone. Neighbouring partials, particularly the second and third, support a weak or missing fundamental. Even harmonics alone are ambiguous.

Estimate persistent background energy over adjacent quarter-second blocks. Require movement elsewhere before reducing a persistent pitch. In sparse frames, let a drop in harmonic support favour a rest. Track one pitch path, penalising large jumps across short gaps and detecting new attacks on a repeated pitch from renewed harmonic support. Instrumental mode retains its own spectral weighting from MIDI 43 through 104. Either tracker can follow another instrument or backing singer.

For vocals, the initial pitch track seeds Sustain. The modules in `src/vocal` combine spectral peaks and period estimates at five-millisecond intervals, then check renewed attacks. `pickup` tests a short excursion between same-pitch events against the local envelope and a 55 ms pitch estimate. A sustained intervening semitone keeps its own note. `sustain` trims quiet tails and recovers up to 20 ms at strongly voiced edges without extending into a quiet core. When stereo or treble focus is available, a focused pitch covering at least 80% of an event can resolve a disagreement of three or more semitones. A supplied stem uses its own samples for the entire vocal analysis.

In four-part mode, the summed stems give a tempo prior. Drum attacks refine the pulse. The bass line casts an extra vote in chord estimation over the other stem. The parts keep detected times for the combined and individual MIDI files. Vocal phrase ranges split at gaps of at least 350 ms.

Estimate a constant pulse from recurring attacks, then refine it over multiple beats. Preserve the recording origin and round BPM to tenths. The PCM library preserves a 1/16 vocal grid by default for compatibility. The CLI calls `fine_vocal_score()` to quantize original events on a 1/128 grid. Four-part scores also use 1/128. Instrumental scoring uses 1/32. All use 960 pulses per quarter. Resolve onset collisions in a vacant neighbouring slot within 0.7 of a grid unit of the original onset. Count unresolved collisions and preserve raw events. Compute total grid units from sample count and integer tenths of BPM to avoid an extra bar from floating-point rounding.

Keep pitches at their detected octave unless the caller explicitly requests transposition. Report `written_octaves`. Raw events remain unshifted. The written score, ABC and MIDI share one register.

Estimate key from half-beat pitch-class distributions. Track chord changes on beats with lower transition costs at bar and half-bar boundaries. A soft key preference permits major dominants in minor keys and well-supported chromatic changes. Sustained seventh evidence can extend a triad. Unknown spans create no symbol, so a previous symbol may continue across a gap.

## Export

Write four bars at a time for Vocal then Ins, including an aligned rest in each inactive bar. Keep chord symbols in the Vocal staff and the melody in the selected voice. Spell notes against the key signature and reset accidental state at bar boundaries. Tie sustained notes across chord, bar and block boundaries. Pad the final ABC bar independently of the source duration. The lead MIDI contains one melody track and chord markers. Four-part mode adds `full.mid`, four individual MIDI files, per-part JSON, a timeline and alternate ABC grids. The single-file phrase index references `events.json`. The four-part index references `vocals.json`. A fresh output directory holds both documents, raw events and diagnostics.

## Checks

Use synthetic signals, boundary cases, offline release builds and independent consumer checks. Test both decoder and PCM-only feature sets. Benchmark fresh processes with fresh outputs and record hardware, flags and timing boundaries. Measure detected pitch and written pitch separately. Reader acceptance establishes input compatibility only. See [pitch evaluation](pitch-evaluation.md) for 0.3 and [vocal evaluation](vocal-evaluation.md) for 0.2.
