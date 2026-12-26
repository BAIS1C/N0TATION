# N0TATION module guide

Codex Desktop GPT-6 (gpt-6) · 26 December 2026 SGT

## Input and boundaries

The CLI decodes a local recording into finite mono PCM. The library accepts PCM and sample rate with no path, subprocess, weights or network. Reject invalid settings, unsupported media, oversized input and silence. Keep sample zero as the time origin. Do not include recordings in this repository.

## Analysis

Resample once to 12 kHz. The melody tracker measures harmonic peaks, onsets and pitch paths. The grid infers constant tempo and converts events to positive 1/32 durations at 960 pulses per quarter. Harmony uses the same time origin to estimate key and chords. Report omissions and the actual source duration. This is a single foreground line with optional treble emphasis.

## Export

Write ABC with key, tempo, meter, chord symbols, rests, bar ties, and Vocal and Ins voices. Encode the foreground as MIDI. Keep rest padding separate from the source duration. A fresh output directory holds the score and diagnostics. Keep the API deterministic and measure time separately.

## Checks

Use generated test signals, boundary cases, offline release builds and independent consumer checks. Benchmark full processes with fresh outputs and record the hardware, flags and timing boundaries. Musical agreement and execution speed are separate measurements.
