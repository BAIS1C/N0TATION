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
    let supporting = (root + third + fifth - strongest).min(0.20);
    1.24 * root + third + 0.89 * fifth + 0.7 * supporting
        - 1.34 * (strongest - 0.28).max(0.)
        - 0.405
}

// Viterbi with a common switch cost. For each column only the best
// previous state and the same-state predecessor can win.
fn track(blocks: &[Chroma], meter: u8) -> Vec<usize> {
    let mut history = Vec::with_capacity(blocks.len());
    let mut scores = [0.; STATES];
    let mut winner = UNKNOWN;
    for (i, block) in blocks.iter().enumerate() {
        let cost = if i % (2 * usize::from(meter)) == 0 {
            0.10
        } else if i % 2 == 0 {
            0.15
        } else {
            0.24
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
            *score += emission(block, state);
            if *score > best {
                best = *score;
                next = state;
            }
        }
        history.push(parents);
        winner = next;
    }
    let mut path = vec![UNKNOWN; blocks.len()];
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
    let mut chords = Vec::new();
    let mut last = UNKNOWN;
    for (i, state) in track(&blocks, meter).into_iter().enumerate() {
        if state == UNKNOWN || state == last {
            continue;
        }
        chords.push(Chord {
            start_pulse: i as u64 * step,
            symbol: name(state).to_owned(),
        });
        last = state;
    }
    (name(key(&blocks)).to_owned(), chords)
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
}
