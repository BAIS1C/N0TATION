// Experiment generated from N0TATION 688566d src/export.rs, ABC writer only. Selectable subdivisions in either voice.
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

pub(crate) fn abc(score: &Score, denominator: u64) -> Result<String, String> {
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
    if !matches!(denominator, 32 | 64 | 128 | 256) {
        return Err("Invalid subdivision".into());
    }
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
