//! N0TATION transcribes a vocal or instrumental line and chord symbols from PCM.
//! Codex Desktop GPT-6 (gpt-6).
//!
//! ~~~
//! use n0tation::{transcribe, Options};
//! let signal: Vec<f32> = (0..24_000)
//!     .map(|s| (s as f32 * std::f32::consts::TAU * 440.0 / 12_000.0).sin())
//!     .collect();
//! let take = transcribe(&signal, 12_000, &Options::default()).unwrap();
//! assert!(take.abc.contains("L:1/16"));
//! assert!(take.midi.starts_with(b"MThd"));
//! ~~~
#![forbid(unsafe_code)]

#[cfg(feature = "decode")]
mod decode;
#[cfg(feature = "decode")]
pub use decode::{Decoded, decode, decode_mix};
#[path = "vocal/articulation.rs"]
mod articulation;
#[path = "vocal/attacks.rs"]
mod attacks;
#[path = "vocal/breath.rs"]
mod breath;
#[path = "vocal/contour.rs"]
mod contour;
#[path = "vocal/decode_lead.rs"]
mod decode_lead;
mod dsp;
mod export;
mod grid;
mod harmony;
mod melody;
#[path = "vocal/partials.rs"]
mod partials;
#[cfg(feature = "decode")]
pub mod parts;
#[path = "vocal/period.rs"]
mod period;
#[path = "parts/precise.rs"]
mod precise;
#[path = "vocal/presence.rs"]
mod presence;
#[path = "vocal/singer.rs"]
mod singer;
#[path = "vocal/sustain.rs"]
mod sustain;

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
    /// Apply vocal tracking and write the melody to the Vocal voice.
    pub vocal: bool,
    /// Optional written octave shift (-2 to 2). None keeps the detected
    /// pitch. Raw events are never transposed.
    pub octave: Option<i8>,
    /// Quarter notes per minute. None estimates a constant tempo.
    pub bpm: Option<f32>,
    /// Quarter notes per bar. Select 2, 3 or 4. Defaults to 4.
    pub meter: u8,
    /// Single-line title for the ABC header.
    pub title: String,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            treble: false,
            vocal: true,
            octave: None,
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
    /// Octaves added to raw detections in ABC, MIDI and score.notes.
    pub written_octaves: i8,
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
    transcribe_mix(mono, None, sample_rate, options)
}

/// As [transcribe], with an optional sample-aligned stereo difference channel.
/// `mono` is (left + right)/2 and `side` is (left - right)/2.
/// Only the vocal tracker uses stereo position. Harmony hears the full mix.
pub fn transcribe_mix(
    mono: &[f32],
    side: Option<&[f32]>,
    sample_rate: u32,
    options: &Options,
) -> Result<Transcription, String> {
    analyse(mono, side, sample_rate, None, options)
}

/// Follow a supplied, time-aligned mono vocal stem while measuring the
/// tempo, key and chords on the original mono mix. Keep the same time
/// origin in both files. The sample rates may differ. At most 20 ms of
/// end padding is trimmed or added to the stem to accommodate codecs.
pub fn transcribe_with_vocal_stem(
    mix: &[f32],
    mix_rate: u32,
    vocals: &[f32],
    vocal_rate: u32,
    options: &Options,
) -> Result<Transcription, String> {
    analyse(mix, None, mix_rate, Some((vocals, vocal_rate)), options)
}

fn analyse(
    mono: &[f32],
    side: Option<&[f32]>,
    sample_rate: u32,
    stem: Option<(&[f32], u32)>,
    options: &Options,
) -> Result<Transcription, String> {
    if !(8_000..=192_000).contains(&sample_rate)
        || !(sample_rate as usize..=600 * sample_rate as usize).contains(&mono.len())
    {
        return Err("Expected 1 to 600 seconds of mono PCM at 8 to 192 kHz".into());
    }
    if !matches!(options.meter, 2..=4) || options.bpm.is_some_and(|b| !(40.0..=240.0).contains(&b))
    {
        return Err("Meter must be 2, 3 or 4 and BPM must be 40 to 240".into());
    }
    if options.octave.is_some_and(|n| !(-2..=2).contains(&n)) {
        return Err("Written octave shift must be -2 to 2".into());
    }
    if side
        .is_some_and(|s| s.len() != mono.len() || s.iter().any(|v| !v.is_finite() || v.abs() > 16.))
    {
        return Err("Stereo side channel must be finite, scaled and aligned to mono".into());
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
    if let Some((v, rate)) = stem {
        if !options.vocal {
            return Err("A vocal stem requires vocal mode".into());
        }
        if !(8_000..=192_000).contains(&rate)
            || !(rate as usize..=600 * rate as usize).contains(&v.len())
            || (v.len() as u64 * u64::from(sample_rate))
                .abs_diff(mono.len() as u64 * u64::from(rate))
                * 50
                > u64::from(rate) * u64::from(sample_rate)
            || v.iter().any(|n| !n.is_finite() || n.abs() > 16.)
        {
            return Err("Supply finite vocal stem PCM at 8 to 192 kHz matching the mix duration within 20 ms".into());
        }
    }
    let signal = dsp::resample(mono, sample_rate);
    let difference = if options.vocal {
        side.map(|s| dsp::resample(s, sample_rate))
    } else {
        None
    };
    let (analysis, spectra) = if let Some((v, rate)) = stem {
        let mut lead = dsp::resample(v, rate);
        lead.resize(signal.len(), 0.);
        let (mut analysis, _) =
            melody::extract(&lead, None, duration_seconds, options.treble, true);
        let mut refined = sustain::detect(&lead, &analysis.notes);
        if options.treble {
            sustain::preserve_focus(&mut refined, &analysis.notes);
        }
        analysis.notes = refined;
        let (onset, spectra) = melody::accompaniment(&signal);
        analysis.onset = onset;
        (analysis, spectra)
    } else {
        let (mut analysis, spectra) = melody::extract(
            &signal,
            difference.as_deref(),
            duration_seconds,
            options.treble,
            options.vocal,
        );
        if options.vocal {
            let mut refined = sustain::detect(&signal, &analysis.notes);
            if options.treble
                || difference
                    .as_ref()
                    .is_some_and(|s| s.iter().any(|v| v.abs() > 1e-6))
            {
                sustain::preserve_focus(&mut refined, &analysis.notes);
            }
            analysis.notes = refined;
        }
        (analysis, spectra)
    };
    if analysis.notes.is_empty() {
        return Err("No pitched lead detected".into());
    }
    let bpm = options.bpm.unwrap_or_else(|| {
        let (candidate, strength) = grid::tempos(&analysis)[0];
        if strength > 0.08 { candidate } else { 120. }
    });
    let bpm = (bpm * 10.).round() / 10.;
    let (mut notes, omitted_events) = grid::quantize(&analysis.notes, bpm, options.vocal);
    let written_octaves = options.octave.unwrap_or(0);
    for n in &mut notes {
        let pitch = i16::from(n.pitch) + i16::from(written_octaves) * 12;
        if !(0..=127).contains(&pitch) {
            return Err("Octave shift exceeded the MIDI range".into());
        }
        n.pitch = pitch as u8;
    }
    let divisions = if options.vocal { 4 } else { 8 };
    let step = PPQN / divisions;
    // An f32 tempo can push an exact bar boundary a fraction of a
    // sample past the end and force an entire extra bar of ABC padding.
    let tenths = (bpm * 10.).round() as u64;
    let cells = (mono.len() as u64 * tenths * divisions).div_ceil(u64::from(sample_rate) * 600);
    let end_pulse = (cells * step).max(notes.last().map_or(0, Note::end_pulse));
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
        written_octaves,
        omitted_events,
        tuning_semitones: analysis.tuning,
    })
}

fn precise_notes(events: &[melody::Event], bpm: f32, denominator: u64) -> (Vec<Note>, usize) {
    // Evaluate the same quantizer in a scaled timebase, then restore PPQN.
    assert!(matches!(denominator, 32 | 64 | 128 | 256));
    let scale = denominator / 32;
    let (mut notes, omitted) = grid::quantize(events, bpm * scale as f32, false);
    for note in &mut notes {
        note.start_pulse /= scale;
        note.duration_pulses /= scale;
    }
    (notes, omitted)
}

impl Transcription {
    /// Rebuild the vocal score on the 1/128 grid from original event times.
    /// This preserves written transposition and avoids rounding a second time.
    pub fn fine_vocal_score(mut self) -> Result<Self, String> {
        if !self.score.vocal {
            return Err("Fine vocal grid requires a vocal part".into());
        }
        let (mut notes, omitted) = precise_notes(&self.events, self.score.bpm, 128);
        for n in &mut notes {
            let pitch = i16::from(n.pitch) + i16::from(self.written_octaves) * 12;
            if !(0..=127).contains(&pitch) {
                return Err("Octave shift exceeded the MIDI range".into());
            }
            n.pitch = pitch as u8;
        }
        self.score.end_pulse = self
            .score
            .end_pulse
            .max(notes.last().map_or(0, Note::end_pulse));
        self.score.notes = notes;
        self.omitted_events = omitted;
        self.abc = precise::abc(&self.score, 128)?;
        self.midi = export::midi(&self.score);
        Ok(self)
    }
}
