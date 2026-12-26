# N0TATION module guide

Codex Desktop GPT-6 (gpt-6) · 26 December 2026 SGT

## Input and boundaries

The CLI decodes one local audio track. The library accepts PCM with no path, subprocess, model weights or network. Reject invalid settings, unsupported media, oversized input and silence. Keep sample zero as the time origin. Do not include recordings in this repository.

`decode` and `transcribe` support mono. `decode_mix` preserves the stereo difference channel through 96 kHz. `transcribe_mix` accepts a channel average and an optional sample-aligned half-difference. The CLI skips side-channel allocation for instrumental runs.

With a separate vocal stem, `transcribe_with_vocal_stem` measures pitch and note attacks on the stem and obtains tempo, key and chords from the mix. Check finite PCM, rate, mode and duration before analysis. Match both signals at sample zero. End padding or trimming is limited to 20 ms. A silent stem must fail.

## Analysis

Resample each signal to 12 kHz. A windowed spectrum every 10 ms supplies tuning, spectral flux and harmonic peaks. Vocal mode tests candidate fundamentals from MIDI 43 through 88. Project the stereo-weighted peaks onto a fine log-frequency grid. Test ten partial positions at a common offset in sixths of a semitone. Neighbouring partials, particularly the second and third, support a weak or missing fundamental. Even harmonics alone are ambiguous.

Estimate persistent background energy over adjacent quarter-second blocks. Require movement elsewhere before reducing a persistent pitch. In sparse frames, let a drop in harmonic support favour a rest. Track one pitch path, penalising large jumps across short gaps and detecting new attacks on a repeated pitch from renewed harmonic support. Instrumental mode retains its own spectral weighting from MIDI 43 through 104. Either tracker can follow another instrument or backing singer.

Estimate a constant pulse from recurring attacks, then refine it over multiple beats. Preserve the recording origin and round BPM to tenths. Convert event times to a 1/16 vocal or 1/32 instrumental grid at 960 pulses per quarter. Resolve onset collisions in a vacant neighbouring slot within 0.7 of a grid unit of the original onset. Count unresolved collisions and preserve raw events. Compute total grid units from sample count and integer tenths of BPM to avoid an extra bar from floating-point rounding.

Keep pitches at their detected octave unless the caller explicitly requests transposition. Report `written_octaves`. Raw events remain unshifted. The written score, ABC and MIDI share one register.

Estimate key from half-beat pitch-class distributions. Track chord changes on beats with lower transition costs at bar and half-bar boundaries. A soft key preference permits major dominants in minor keys and well-supported chromatic changes. Sustained seventh evidence can extend a triad. Unknown spans create no symbol, so a previous symbol may continue across a gap.

## Export

Write four bars at a time for Vocal then Ins, including an aligned rest in each inactive bar. Keep chord symbols in the Vocal staff and the melody in the selected voice. Spell notes against the key signature and reset accidental state at bar boundaries. Tie sustained notes across chord, bar and block boundaries. Pad the final ABC bar independently of the source duration. MIDI contains one melody track and chord markers. A fresh output directory holds both documents, raw events and diagnostics.

## Checks

Use synthetic signals, boundary cases, offline release builds and independent consumer checks. Test both decoder and PCM-only feature sets. Benchmark fresh processes with fresh outputs and record hardware, flags and timing boundaries. Measure detected pitch and written pitch separately. Reader acceptance establishes input compatibility only. See [pitch evaluation](pitch-evaluation.md) for 0.3 and [vocal evaluation](vocal-evaluation.md) for 0.2.
