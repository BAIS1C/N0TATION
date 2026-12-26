//! ABC and Standard MIDI File export. Codex Desktop GPT-6 (gpt-6).
use crate::{PPQN, Score};

const STEP: u64 = PPQN / 8;
const ABC_LIMIT: usize = 1024 * 1024;

// Always spell the accidental, even on a natural. A key signature or
// accidental on an earlier note in the bar must never change the pitch.
fn pitch(out: &mut String, midi: u8) {
    let class = usize::from(midi % 12);
    let letter = b"CCDDEFFGGAAB"[class] as char;
    out.push(if [1, 3, 6, 8, 10].contains(&class) {
        '^'
    } else {
        '='
    });
    if midi >= 72 {
        out.push(letter.to_ascii_lowercase());
        out.extend(std::iter::repeat_n('\'', usize::from(midi / 12 - 6)));
    } else {
        out.push(letter);
        out.extend(std::iter::repeat_n(',', usize::from(5 - midi / 12)));
    }
}

fn voice(out: &mut String, score: &Score, vocal: bool) -> Result<(), String> {
    out.push_str(if vocal { "V: Vocal\n" } else { "V: Ins\n" });
    let mut notes = score
        .notes
        .iter()
        .filter(|_| score.vocal == vocal)
        .peekable();
    let mut chords = score.chords.iter().filter(|_| vocal).peekable();
    let bar = u64::from(score.meter) * PPQN;
    let end = score.end_pulse.div_ceil(bar) * bar;
    let mut t = 0;
    while t < end {
        if let Some(c) = chords.next_if(|c| c.start_pulse == t) {
            out.push('"');
            out.push_str(&c.symbol);
            out.push('"');
        }
        // Split the active note or rest only at the next required boundary.
        let mut next = (t / bar + 1) * bar;
        if let Some(c) = chords.peek() {
            next = next.min(c.start_pulse);
        }
        let mut tie = false;
        if let Some(n) = notes.peek().filter(|n| n.start_pulse <= t) {
            let stop = n.start_pulse + n.duration_pulses;
            next = next.min(stop);
            pitch(out, n.pitch);
            tie = next < stop;
            if !tie {
                notes.next();
            }
        } else {
            if let Some(n) = notes.peek() {
                next = next.min(n.start_pulse);
            }
            out.push('z');
        }
        if next <= t || !next.is_multiple_of(STEP) {
            return Err("Nonpositive or off-grid ABC duration".into());
        }
        let units = (next - t) / STEP;
        if units > 1 {
            out.push_str(&units.to_string());
        }
        if tie {
            out.push('-');
        }
        out.push(' ');
        t = next;
        if t.is_multiple_of(bar) {
            out.push('|');
            out.push(if t == end || t.is_multiple_of(4 * bar) {
                '\n'
            } else {
                ' '
            });
        }
        if out.len() > ABC_LIMIT {
            return Err("ABC exceeds 1 MiB".into());
        }
    }
    Ok(())
}

pub(crate) fn abc(score: &Score) -> Result<String, String> {
    if !matches!(score.meter, 3 | 4)
        || !(40.0..=240.0).contains(&score.bpm)
        || score.end_pulse == 0
        || score.end_pulse > 0x0fff_ffff
        || score.key.is_empty()
        || !score
            .key
            .chars()
            .all(|x| x.is_ascii_alphabetic() || x == '#')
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
    let mut out = format!(
        "X:1\nT:{}\nM:{}/4\nL:1/32\nQ:1/4={}\nV: Vocal name=\"Vocal Melody\"\nV: Ins name=\"Ins Melody\"\nK:{}\n",
        score.title, score.meter, score.bpm, score.key
    );
    voice(&mut out, score, true)?;
    voice(&mut out, score, false)?;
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
        let text = abc(&fixture()).unwrap();
        assert!(text.contains("M:3/4\nL:1/32\nQ:1/4=112.5\n"));
        assert!(text.contains("V: Vocal\nz23 =F- | =F2- \"C\"=F z21 |\n"));
        assert!(text.ends_with("V: Ins\nz24 | z24 |\n"));
    }

    #[test]
    fn instrumental_pitch_and_chord_use_distinct_voices() {
        let mut s = fixture();
        s.vocal = false;
        s.notes[0].pitch = 73;
        let text = abc(&s).unwrap();
        assert!(text.ends_with("V: Vocal\nz24 | z2 \"C\"z22 |\nV: Ins\nz23 ^c- | ^c3 z21 |\n"));
    }

    #[test]
    fn rejects_corrupt_grid_and_header() {
        let mut s = fixture();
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
