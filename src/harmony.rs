//! Beat-synchronous harmony estimation. Codex Desktop GPT-6 (gpt-6).
use crate::{Chord, PPQN};

type Chroma = [f32; 12];
const UNKNOWN: usize = 24;
const STATES: usize = UNKNOWN + 1;
const MAJOR: [&str; 12] = [
    "C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
];
const MINOR: [&str; 12] = [
    "Cm", "C#m", "Dm", "Ebm", "Em", "Fm", "F#m", "Gm", "G#m", "Am", "Bbm", "Bm",
];
fn name(state: usize) -> &'static str {
    if state < 12 {
        MAJOR[state]
    } else {
        MINOR[state - 12]
    }
}

// Accumulate half a beat of harmonic evidence. Reduce the amplitudes of
// likely upper partials before folding octaves together. Low notes normally
// indicate harmony more reliably than a high, moving foreground.
fn chroma(block: &[[f32; 128]]) -> Chroma {
    let mut bins = [0.; 12];
    for frame in block {
        for p in 32..=92 {
            if frame[p] <= 0. {
                continue;
            }
            let shadow = (frame[p - 12] * 0.55)
                .max(frame[p - 19] * 0.48)
                .max(frame[p - 24] * 0.32)
                .max(frame[p - 28] * 0.25);
            let weight = match p {
                32..=49 => 1.5,
                50..=64 => 1.,
                65..=76 => 0.75,
                _ => 0.42,
            };
            bins[p % 12] += (frame[p] - shadow).max(0.).sqrt() * weight;
        }
    }
    let total = bins.iter().sum::<f32>();
    if total > 0. {
        for value in &mut bins {
            *value /= total;
        }
    }
    bins
}

// Score all rotations of the two scales. A stable tonic and fifth
// distinguish relative keys sharing the same pitch classes.
fn key(blocks: &[Chroma]) -> usize {
    let mut histogram = [0.; 12];
    for block in blocks {
        for (x, v) in histogram.iter_mut().zip(block) {
            *x += v;
        }
    }
    let mut best = (0, f32::NEG_INFINITY);
    for state in 0..24 {
        let mut score = 0.;
        for (pc, energy) in histogram.iter().enumerate() {
            let degree = (pc + 24 - state) % 12;
            let weight = match (state >= 12, degree) {
                (_, 0) => 1.,
                (_, 7) => 0.72,
                (false, 4) | (true, 3) => 0.65,
                (_, 5) => 0.50,
                (_, 2) | (false, 9) | (true, 8) => 0.35,
                (false, 11) | (true, 10) => 0.28,
                (true, 11) => -0.2,
                _ => -0.65,
            };
            score += energy * weight;
        }
        if score > best.1 {
            best = (state, score);
        }
    }
    best.0
}

// A root by itself does not tell us the chord quality. Reward
// simultaneous support and let the unknown state absorb ambiguous spans.
fn emission(x: &Chroma, state: usize) -> f32 {
    if state == UNKNOWN {
        return 0.;
    }
    let root = x[state % 12];
    let third = x[(state + if state < 12 { 4 } else { 3 }) % 12];
    let fifth = x[(state + 7) % 12];
    // Give the root a slight edge when competing triads overlap.
    // A single pitch needs a second pitch class before a chord is credible.
    let strongest = root.max(third).max(fifth);
    // Window sidelobes around a single sustained sinusoid can create
    // weak secondary peaks. Do not infer a triad from that leakage.
    if strongest > 0.78 {
        return -0.2;
    }
    let supporting = (root + third + fifth - strongest).min(0.20);
    1.24 * root + third + 0.89 * fifth + 0.7 * supporting
        - 1.34 * (strongest - 0.28).max(0.)
        - 0.405
}

// Keep the tonal bias small compared with a supported change. V is a
// legitimate major triad in a minor key as well as in a major key.
fn prior(state: usize, key: usize) -> f32 {
    if state == UNKNOWN {
        return 0.;
    }
    let degree = (state + 24 - key) % 12;
    match (key >= 12, degree, state >= 12) {
        (k, 0, c) if k == c => 0.055,
        (_, 7, false) => 0.04,
        (false, 5, false)
        | (false, 2 | 4 | 9, true)
        | (true, 3 | 8 | 10, false)
        | (true, 5 | 7, true) => 0.025,
        _ => -0.04,
    }
}

// A seventh must accompany a complete triad for most of the run.
// A passing melody note or a lone upper partial is insufficient.
fn seventh(x: &Chroma, state: usize) -> Option<&'static str> {
    let low = x[state % 12]
        .min(x[(state + if state < 12 { 4 } else { 3 }) % 12])
        .min(x[(state + 7) % 12]);
    if low < 0.10 {
        return None;
    }
    let minor = x[(state + 10) % 12];
    let major = x[(state + 11) % 12];
    let threshold = (0.65 * low).max(0.135);
    if minor >= threshold && minor > 1.75 * major {
        Some("7")
    } else if state < 12 && major >= threshold && major > 1.75 * minor {
        Some("maj7")
    } else {
        None
    }
}

fn symbol(state: usize, key: usize, run: &[Chroma]) -> String {
    let flats = matches!(key, 1 | 3 | 5 | 8 | 10 | 12 | 14 | 15 | 17 | 19 | 22);
    let root = if flats {
        [
            "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
        ][state % 12]
    } else if matches!(key, 2 | 4 | 6 | 7 | 9 | 11 | 13 | 16 | 18 | 20 | 23) {
        [
            "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
        ][state % 12]
    } else {
        return extended(name(state).to_owned(), state, run);
    };
    let mut name = root.to_owned();
    if state >= 12 {
        name.push('m');
    }
    extended(name, state, run)
}

fn extended(mut name: String, state: usize, run: &[Chroma]) -> String {
    if run.len() >= 2 {
        for suffix in ["7", "maj7"] {
            let count = run
                .iter()
                .filter(|x| seventh(x, state) == Some(suffix))
                .count();
            if count * 3 >= run.len() * 2 {
                name.push_str(suffix);
                break;
            }
        }
    }
    name
}

// Keep half-beat observations for key and extension support, but only
// permit chord changes on beats. Give downbeats and the middle of a
// four-beat bar lower transition costs than weak beats.
fn track(blocks: &[Chroma], meter: u8, key: usize) -> Vec<usize> {
    let mut history = Vec::with_capacity(blocks.len().div_ceil(2));
    let mut scores = [0.; STATES];
    let mut winner = UNKNOWN;
    for (i, beat) in blocks.chunks(2).enumerate() {
        let cost = match (meter, i % usize::from(meter)) {
            (_, 0) => 0.18,
            (4, 2) => 0.23,
            _ => 0.32,
        };
        let switch = scores[winner] - cost;
        let mut parents = [0u8; STATES];
        let mut best = f32::NEG_INFINITY;
        let mut next = UNKNOWN;
        for (state, score) in scores.iter_mut().enumerate() {
            let from = if *score < switch {
                *score = switch;
                winner
            } else {
                state
            };
            parents[state] = from as u8;
            let mut value = 0.;
            for block in beat {
                value += emission(block, state);
                if state != UNKNOWN && seventh(block, state).is_some() {
                    value += 0.12;
                }
            }
            *score += value / beat.len() as f32 + prior(state, key);
            if *score > best {
                best = *score;
                next = state;
            }
        }
        history.push(parents);
        winner = next;
    }
    let mut path = vec![UNKNOWN; history.len()];
    for (i, row) in history.iter().enumerate().rev() {
        path[i] = winner;
        winner = row[winner] as usize;
    }
    path
}

pub(crate) fn estimate(
    frames: &[[f32; 128]],
    bpm: f32,
    meter: u8,
    end_pulse: u64,
) -> (String, Vec<Chord>) {
    if frames.is_empty() || end_pulse == 0 || !(40.0..=240.0).contains(&bpm) || meter == 0 {
        return ("C".into(), Vec::new());
    }
    let frames_per_step = 3000. / f64::from(bpm);
    let step = PPQN / 2;
    let mut blocks = Vec::new();
    let mut start = 0;
    while start < frames.len() && (blocks.len() as u64) * step < end_pulse {
        // Absolute boundaries prevent drift at non-integer tempos.
        let stop =
            (((blocks.len() + 1) as f64 * frames_per_step).round() as usize).min(frames.len());
        blocks.push(chroma(&frames[start..stop]));
        start = stop;
    }
    let mut chords = Vec::<Chord>::new();
    let key = key(&blocks);
    let path = track(&blocks, meter, key);
    let mut beat = 0;
    while beat < path.len() {
        let state = path[beat];
        let start = beat;
        while beat < path.len() && path[beat] == state {
            beat += 1;
        }
        if state == UNKNOWN {
            continue;
        }
        let run = &blocks[start * 2..(beat * 2).min(blocks.len())];
        let label = symbol(state, key, run);
        if chords.last().is_none_or(|c| c.symbol != label) {
            chords.push(Chord {
                start_pulse: start as u64 * PPQN,
                symbol: label,
            });
        }
    }
    (name(key).to_owned(), chords)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(pitches: &[usize]) -> [f32; 128] {
        let mut f = [0.; 128];
        for &p in pitches {
            f[p] = 1.;
        }
        f
    }
    #[test]
    fn minor_triad_and_silence() {
        let mut signal = vec![[0.; 128]; 100];
        signal.extend(vec![frame(&[52, 55, 59]); 200]);
        let (key, c) = estimate(&signal, 120., 3, 6 * PPQN);
        assert_eq!(key, "Em");
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].symbol, "Em");
        assert_eq!(c[0].start_pulse, 2 * PPQN);
    }
    #[test]
    fn changes_land_on_the_grid_and_stop_at_the_end() {
        let mut signal = vec![frame(&[48, 52, 55]); 200];
        signal.extend(vec![frame(&[53, 57, 60]); 200]);
        signal.extend(vec![frame(&[55, 59, 62]); 200]);
        let (_, c) = estimate(&signal, 120., 4, 8 * PPQN);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].symbol, "C");
        assert_eq!(c[1].symbol, "F");
        assert_eq!(c[1].start_pulse, 4 * PPQN);
    }
    #[test]
    fn isolated_pitch_does_not_force_a_chord() {
        for pitch in [[0.; 128], frame(&[60])] {
            assert!(estimate(&[pitch; 50], 120., 4, PPQN).1.is_empty());
        }
    }

    #[test]
    fn flat_tonic_spelling_in_duple_meter() {
        let signal = vec![frame(&[49, 53, 56]); 200];
        let (key, c) = estimate(&signal, 120., 2, 4 * PPQN);
        assert_eq!(key, "Db");
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].symbol, "Db");
        assert_eq!(symbol(13, 5, &[]), "Dbm");
        assert_eq!(symbol(6, 1, &[]), "Gb");
    }

    #[test]
    fn a_passing_tone_and_jitter_do_not_change_the_chord() {
        let mut signal = vec![frame(&[48, 52, 55]); 300];
        signal[40..55].fill(frame(&[48, 52, 55, 59]));
        signal[106..124].fill(frame(&[50, 53, 57]));
        let (key, c) = estimate(&signal, 120., 3, 6 * PPQN);
        assert_eq!(key, "C");
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].symbol, "C");
    }

    #[test]
    fn a_clear_chromatic_chord_survives_the_key_prior() {
        let mut signal = vec![frame(&[48, 52, 55]); 700];
        signal[199..302].fill(frame(&[54, 58, 61]));
        let (key, c) = estimate(&signal, 120., 4, 14 * PPQN);
        assert_eq!(key, "C");
        assert_eq!(c.len(), 3);
        assert_eq!(c[1].symbol, "F#");
        assert_eq!(c[1].start_pulse, 4 * PPQN);
        assert_eq!(c[2].start_pulse, 6 * PPQN);
        assert!(c.iter().all(|x| x.start_pulse % PPQN == 0));
    }

    #[test]
    fn dominant_seventh_in_minor_and_other_supported_extensions() {
        let mut signal = vec![frame(&[57, 60, 64]); 800];
        signal[200..300].fill(frame(&[52, 56, 59, 62]));
        let (key, c) = estimate(&signal, 120., 2, 16 * PPQN);
        assert_eq!(key, "Am");
        assert_eq!(c.len(), 3);
        assert_eq!(c[1].symbol, "E7");
        for (extra, suffix) in [(58, "Cm7"), (59, "Cmaj7")] {
            let third = if extra == 58 { 51 } else { 52 };
            let signal = vec![frame(&[48, third, 55, extra]); 100];
            let (_, c) = estimate(&signal, 120., 4, 2 * PPQN);
            assert_eq!(c[0].symbol, suffix);
        }
    }
}
