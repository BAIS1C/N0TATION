//! N0TATION turns mono PCM into a single lead line with chord symbols.
//! Codex Desktop GPT-6 (gpt-6).
//!
//! ~~~
//! use n0tation::{transcribe, Options};
//! let signal: Vec<f32> = (0..24_000)
//!     .map(|s| (s as f32 * std::f32::consts::TAU * 440.0 / 12_000.0).sin())
//!     .collect();
//! let take = transcribe(&signal, 12_000, &Options::default()).unwrap();
//! assert!(take.abc.contains("L:1/32"));
//! assert!(take.midi.starts_with(b"MThd"));
//! ~~~
#![forbid(unsafe_code)]

#[cfg(feature = "decode")]
mod decode;
#[cfg(feature = "decode")]
pub use decode::decode;
mod dsp;
mod export;
mod grid;
mod harmony;
mod melody;
pub use melody::Event;
use serde::Serialize;

/// Pulses per quarter note in the score and MIDI output.
pub const PPQN: u64 = 960;

/// A grid-aligned pitch in the foreground melody.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Note {
    pub pitch: u8,
    pub start_pulse: u64,
    pub duration_pulses: u64,
    pub velocity: u8,
}
impl Note {
    pub fn end_pulse(&self) -> u64 {
        self.start_pulse + self.duration_pulses
    }
}

/// A chord is active until the next change or the end of the score.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Chord {
    pub start_pulse: u64,
    pub symbol: String,
}

/// Timing is relative to the start of the recording, including leading rests.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Score {
    pub title: String,
    pub bpm: f32,
    pub meter: u8,
    pub key: String,
    pub vocal: bool,
    pub notes: Vec<Note>,
    pub chords: Vec<Chord>,
    pub end_pulse: u64,
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Select a moving high line in preference to a strong accompaniment.
    pub treble: bool,
    /// Put the line in the Vocal voice. Does not separate sources.
    pub vocal: bool,
    /// Quarter notes per minute. None estimates a constant tempo.
    pub bpm: Option<f32>,
    /// Quarter notes per bar. Select 3 or 4. Defaults to 4.
    pub meter: u8,
    /// Single-line title for the ABC header.
    pub title: String,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            treble: false,
            vocal: false,
            bpm: None,
            meter: 4,
            title: "N0TATION".into(),
        }
    }
}

/// Generated documents plus both original event times and quantized score.
#[derive(Debug)]
pub struct Transcription {
    pub abc: String,
    pub midi: Vec<u8>,
    pub score: Score,
    pub events: Vec<Event>,
    pub duration_seconds: f64,
    pub omitted_events: usize,
    pub tuning_semitones: f32,
}

/// Transcribe 1 to 600 seconds of finite, mono floating-point PCM.
/// Give the actual sample rate (8 to 192 kHz). Nominal amplitude is -1 to 1.
/// Fails for invalid input, a missing pitched line, or an invalid export.
pub fn transcribe(
    mono: &[f32],
    sample_rate: u32,
    options: &Options,
) -> Result<Transcription, String> {
    if !(8_000..=192_000).contains(&sample_rate)
        || !(sample_rate as usize..=600 * sample_rate as usize).contains(&mono.len())
    {
        return Err("Expected 1 to 600 seconds of mono PCM at 8 to 192 kHz".into());
    }
    if !matches!(options.meter, 3 | 4) || options.bpm.is_some_and(|b| !(40.0..=240.0).contains(&b))
    {
        return Err("Meter must be 3 or 4 and BPM must be 40 to 240".into());
    }
    let title = options.title.trim();
    if title.is_empty()
        || title.len() > 256
        || options
            .title
            .chars()
            .any(|c| c.is_control() || c == '%' || c == '\\' || c == '\u{2028}' || c == '\u{2029}')
    {
        return Err(
            "Use a single title of 1 to 256 bytes without control characters, % or backslashes"
                .into(),
        );
    }
    if mono.iter().any(|v| !v.is_finite() || v.abs() > 16.0) {
        return Err("PCM samples must be finite and scaled to nominal unit amplitude".into());
    }
    let duration_seconds = mono.len() as f64 / sample_rate as f64;
    let signal = dsp::resample(mono, sample_rate);
    let (analysis, spectra) = melody::extract(&signal, duration_seconds, options.treble);
    if analysis.notes.is_empty() {
        return Err("No pitched lead detected".into());
    }
    let bpm = options.bpm.unwrap_or_else(|| {
        let (candidate, strength) = grid::tempos(&analysis)[0];
        if strength > 0.08 { candidate } else { 120. }
    });
    let bpm = (bpm * 10.).round() / 10.;
    let (notes, omitted_events) = grid::quantize(&analysis.notes, bpm);
    let step = PPQN / 8;
    let end_pulse = ((duration_seconds * f64::from(bpm) * 8. / 60.).ceil() as u64 * step)
        .max(notes.last().map_or(0, Note::end_pulse));
    let (key, chords) = harmony::estimate(&spectra, bpm, options.meter, end_pulse);
    let score = Score {
        title: title.into(),
        bpm,
        meter: options.meter,
        key,
        vocal: options.vocal,
        notes,
        chords,
        end_pulse,
    };
    let abc = export::abc(&score)?;
    let midi = export::midi(&score);
    Ok(Transcription {
        score,
        abc,
        midi,
        events: analysis.notes,
        duration_seconds,
        omitted_events,
        tuning_semitones: analysis.tuning,
    })
}
