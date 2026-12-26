//! ABC and Standard MIDI File export. Codex Desktop GPT-6 (gpt-6).
use crate::{Chord, Note, PPQN, Score};

const ABC_LIMIT: usize = 1024 * 1024;

struct Key {
    signature: [i8; 7],
    // Map each chromatic class to a letter index and accidental.
    spelling: [(usize, i8); 12],
}

impl Key {
    fn new(key: &str) -> Result<Self, String> {
        let fifths: i8 = match key {
            "Cb" | "Abm" => -7,
            "Gb" | "Ebm" => -6,
            "Db" | "Bbm" => -5,
            "Ab" | "Fm" => -4,
            "Eb" | "Cm" => -3,
            "Bb" | "Gm" => -2,
            "F" | "Dm" => -1,
            "C" | "Am" => 0,
            "G" | "Em" => 1,
            "D" | "Bm" => 2,
            "A" | "F#m" => 3,
            "E" | "C#m" => 4,
            "B" | "G#m" => 5,
            "F#" | "D#m" => 6,
            "C#" | "A#m" => 7,
            _ => return Err("Unsupported major or minor key".into()),
        };
        let mut signature = [0; 7];
        // C D E F G A B indices in order of sharps or flats.
        let order = if fifths < 0 {
            [6, 2, 5, 1, 4, 0, 3]
        } else {
            [3, 0, 4, 1, 5, 2, 6]
        };
        for &i in &order[..fifths.unsigned_abs() as usize] {
            signature[i] = fifths.signum();
        }

        // Prefer flats in flat keys and sharps elsewhere. Natural notes
        // take priority, then notes in the actual scale (including Cb/E#).
        let mut spelling = [(0, 0); 12];
        let bias = if fifths < 0 { -1 } else { 1 };
        for row in [[bias; 7], [0; 7], signature] {
            for (i, natural) in [0i8, 2, 4, 5, 7, 9, 11].into_iter().enumerate() {
                spelling[(natural + row[i]).rem_euclid(12) as usize] = (i, row[i]);
            }
        }
        Ok(Self {
            signature,
            spelling,
        })
    }

    fn pitch(&self, out: &mut String, midi: u8, carry: &mut [[i8; 7]; 12]) {
        let (index, shift) = self.spelling[usize::from(midi % 12)];
        let octave = (i16::from(midi) - i16::from(shift)).div_euclid(12);
        // Slot zero includes the B# below MIDI 0. A written accidental
        // affects only this letter in this octave until the next bar.
        let current = &mut carry[(octave + 1) as usize][index];
        if *current != shift {
            out.push(match shift {
                -1 => '_',
                0 => '=',
                _ => '^',
            });
            *current = shift;
        }
        let letter = b"CDEFGAB"[index] as char;
        if octave >= 6 {
            out.push(letter.to_ascii_lowercase());
            out.extend(std::iter::repeat_n('\'', (octave - 6) as usize));
        } else {
            out.push(letter);
            out.extend(std::iter::repeat_n(',', (5 - octave) as usize));
        }
    }
}

// The head of each slice is the next event, or the note still sounding
// across a chord, bar or four-bar line boundary.
struct Voice<'a> {
    notes: &'a [Note],
    chords: &'a [Chord],
}

impl Voice<'_> {
    fn bar(
        &mut self,
        out: &mut String,
        key: &Key,
        mut t: u64,
        end: u64,
        step: u64,
    ) -> Result<(), String> {
        let mut carry = [key.signature; 12];
        while t < end {
            if let Some(c) = self.chords.first().filter(|c| c.start_pulse == t) {
                out.push('"');
                out.push_str(&c.symbol);
                out.push('"');
                self.chords = &self.chords[1..];
            }
            let mut next = self.chords.first().map_or(end, |c| end.min(c.start_pulse));
            let mut tie = false;
            if let Some(n) = self.notes.first().filter(|n| n.start_pulse <= t) {
                let stop = n.start_pulse + n.duration_pulses;
                next = next.min(stop);
                key.pitch(out, n.pitch, &mut carry);
                tie = next < stop;
                if !tie {
                    self.notes = &self.notes[1..];
                }
            } else {
                if let Some(n) = self.notes.first() {
                    next = next.min(n.start_pulse);
                }
                out.push('z');
            }
            if next <= t || !next.is_multiple_of(step) {
                return Err("Nonpositive or off-grid ABC duration".into());
            }
            let units = (next - t) / step;
            if units > 1 {
                out.push_str(&units.to_string());
            }
            if tie {
                out.push('-');
            }
            t = next;
        }
        out.push_str(" |");
        Ok(())
    }
}

pub(crate) fn abc(score: &Score) -> Result<String, String> {
    if !matches!(score.meter, 2..=4)
        || !(40.0..=240.0).contains(&score.bpm)
        || score.end_pulse == 0
        || score.end_pulse > 0x0fff_ffff
        || score.title.chars().any(|x| x.is_control() || x == '%')
    {
        return Err("Invalid ABC header or duration".into());
    }
    let mut prev_end = 0;
    for n in &score.notes {
        if n.start_pulse < prev_end
            || n.duration_pulses == 0
            || n.pitch > 127
            || n.start_pulse.saturating_add(n.duration_pulses) > score.end_pulse
        {
            return Err("Invalid or overlapping note".into());
        }
        prev_end = n.start_pulse + n.duration_pulses;
    }
    if score.chords.iter().any(|c| {
        c.start_pulse >= score.end_pulse
            || c.symbol.is_empty()
            || c.symbol.len() > 64
            || c.symbol
                .chars()
                .any(|x| x.is_control() || matches!(x, '"' | '%' | '\\'))
    }) {
        return Err("Invalid ABC chord".into());
    }
    let key = Key::new(&score.key)?;
    let denominator = if score.vocal { 16 } else { 32 };
    let step = 4 * PPQN / denominator;
    let mut out = format!(
        "X:1\nT:{}\nM:{}/4\nL:1/{denominator}\nQ:1/4={}\nV: Vocal name=\"Vocal Melody\"\nV: Ins name=\"Ins Melody\"\nK:{}\n",
        score.title, score.meter, score.bpm, score.key
    );
    let mut vocal = Voice {
        notes: if score.vocal { &score.notes } else { &[] },
        chords: &score.chords,
    };
    let mut ins = Voice {
        notes: if score.vocal { &[] } else { &score.notes },
        chords: &[],
    };
    let bar = u64::from(score.meter) * PPQN;
    let count = score.end_pulse.div_ceil(bar);
    for first in (0..count).step_by(4) {
        let limit = count.min(first + 4);
        for (label, voice) in [("V: Vocal\n", &mut vocal), ("V: Ins\n", &mut ins)] {
            out.push_str(label);
            for i in first..limit {
                voice.bar(&mut out, &key, i * bar, (i + 1) * bar, step)?;
                out.push(if i + 1 == limit { '\n' } else { ' ' });
            }
            if out.len() > ABC_LIMIT {
                return Err("ABC exceeds 1 MiB".into());
            }
        }
    }
    Ok(out)
}

// MIDI uses most-significant groups first, with a continuation bit on all but the last.
fn vlq(out: &mut Vec<u8>, value: u64) {
    if value >= 128 {
        vlq(out, value >> 7);
        *out.last_mut().unwrap() |= 0x80;
    }
    out.push((value & 127) as u8);
}

pub(crate) fn midi(score: &Score) -> Vec<u8> {
    let tempo = (60_000_000.0_f64 / f64::from(score.bpm)).round() as u32;
    let mut track = vec![0, 0xff, 0x51, 3];
    track.extend_from_slice(&tempo.to_be_bytes()[1..]);
    track.extend_from_slice(&[0, 0xff, 0x58, 4, score.meter, 2, 24, 8]);
    let mut events = Vec::new();
    for n in &score.notes {
        events.push((
            n.start_pulse,
            2,
            vec![0x90, n.pitch, n.velocity.clamp(1, 127)],
        ));
        events.push((n.start_pulse + n.duration_pulses, 0, vec![0x80, n.pitch, 0]));
    }
    for c in &score.chords {
        let mut marker = vec![0xff, 6];
        vlq(&mut marker, c.symbol.len() as u64);
        marker.extend_from_slice(c.symbol.as_bytes());
        events.push((c.start_pulse, 1, marker));
    }
    // At a repeated attack, release the old key before starting the new one.
    events.sort_by_key(|&(t, priority, _)| (t, priority));
    let mut prev = 0;
    for (t, _, bytes) in events {
        vlq(&mut track, t - prev);
        track.extend_from_slice(&bytes);
        prev = t;
    }
    vlq(&mut track, score.end_pulse.saturating_sub(prev));
    track.extend_from_slice(&[0xff, 0x2f, 0]);
    let mut file = b"MThd\0\0\0\x06\0\0\0\x01".to_vec();
    file.extend_from_slice(&(PPQN as u16).to_be_bytes());
    file.extend_from_slice(b"MTrk");
    file.extend_from_slice(&(track.len() as u32).to_be_bytes());
    file.extend_from_slice(&track);
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Chord, Note};

    const STEP: u64 = PPQN / 8;

    fn fixture() -> Score {
        Score {
            title: "Boundaries".into(),
            bpm: 112.5,
            meter: 3,
            key: "Em".into(),
            vocal: true,
            notes: vec![Note {
                pitch: 65,
                start_pulse: 23 * STEP,
                duration_pulses: 4 * STEP,
                velocity: 90,
            }],
            chords: vec![Chord {
                start_pulse: 26 * STEP,
                symbol: "C".into(),
            }],
            end_pulse: 27 * STEP,
        }
    }

    #[test]
    fn ties_over_bar_and_chord_change_and_pads_both_voices() {
        let mut s = fixture();
        s.notes[0].start_pulse = 22 * STEP;
        s.notes[0].duration_pulses = 8 * STEP;
        s.chords[0].start_pulse = 28 * STEP;
        s.end_pulse = 30 * STEP;
        let text = abc(&s).unwrap();
        assert!(text.contains("M:3/4\nL:1/16\nQ:1/4=112.5\n"));
        assert!(text.contains("V: Vocal\nz11=F- | =F2-\"C\"Fz9 |\n"));
        assert!(text.ends_with("V: Ins\nz12 | z12 |\n"));
    }

    #[test]
    fn instrumental_pitch_and_chord_use_distinct_voices() {
        let mut s = fixture();
        s.vocal = false;
        s.notes[0].pitch = 73;
        let text = abc(&s).unwrap();
        assert!(text.contains("L:1/32\n"));
        assert!(text.ends_with("V: Vocal\nz24 | z2\"C\"z22 |\nV: Ins\nz23^c- | ^c3z21 |\n"));
    }

    #[test]
    fn ties_survive_four_bar_voice_switch_and_short_final_block() {
        let mut s = fixture();
        s.meter = 2;
        s.chords.clear();
        s.notes[0].start_pulse = 31 * 2 * STEP;
        s.notes[0].duration_pulses = 6 * STEP;
        s.end_pulse = 68 * STEP;
        let text = abc(&s).unwrap();
        assert!(text.contains("M:2/4\nL:1/16"));
        assert!(text.ends_with(concat!(
            "V: Vocal\nz8 | z8 | z8 | z7=F- |\n",
            "V: Ins\nz8 | z8 | z8 | z8 |\n",
            "V: Vocal\n=F2z6 |\n",
            "V: Ins\nz8 |\n",
        )));
    }

    #[test]
    fn g_minor_spelling_tracks_each_octave_and_resets_at_bar() {
        let mut s = fixture();
        s.key = "Gm".into();
        s.meter = 2;
        s.chords.clear();
        s.notes = [70, 71, 71, 82, 70, 63, 64, 64, 70, 63, 64, 63]
            .into_iter()
            .enumerate()
            .map(|(i, pitch)| Note {
                pitch,
                start_pulse: i as u64 * 2 * STEP,
                duration_pulses: 2 * STEP,
                velocity: 80,
            })
            .collect();
        s.end_pulse = 24 * STEP;
        assert!(
            abc(&s)
                .unwrap()
                .contains("V: Vocal\nB=BBb_BE=EE | BE=E_Ez4 |\n")
        );
    }

    #[test]
    fn diatonic_spelling_handles_octave_crossings_and_all_midi_pitches() {
        for (name, midi, expected) in [
            ("Ebm", 59, "C"),
            ("F#", 65, "E"),
            ("C#", 60, "B,"),
            ("Bb", 61, "_D"),
        ] {
            let key = Key::new(name).unwrap();
            let mut out = String::new();
            key.pitch(&mut out, midi, &mut [key.signature; 12]);
            assert_eq!(out, expected);
            for pitch in 0..=127 {
                key.pitch(&mut out, pitch, &mut [key.signature; 12]);
            }
        }
    }

    #[test]
    fn rejects_corrupt_grid_and_header() {
        let mut s = fixture();
        assert!(abc(&s).is_err()); // A half-step outside the vocal grid.
        s.vocal = false;
        s.notes[0].duration_pulses -= 1;
        assert!(abc(&s).is_err());
        s.notes.clear();
        s.title.push_str("\nK:C");
        assert!(abc(&s).is_err());
    }

    #[test]
    fn midi_keeps_original_note_whole_and_inserts_marker() {
        let bytes = midi(&fixture());
        assert_eq!(&bytes[..14], b"MThd\0\0\0\x06\0\0\0\x01\x03\xc0");
        assert_eq!(
            u32::from_be_bytes(bytes[18..22].try_into().unwrap()) as usize,
            bytes.len() - 22
        );
        assert!(bytes.ends_with(&[
            0x95, 0x48, 0x90, 65, 90, 0x82, 0x68, 0xff, 6, 1, b'C', 120, 0x80, 65, 0, 0, 0xff,
            0x2f, 0
        ]));
    }
}
