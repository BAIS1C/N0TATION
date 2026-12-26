//! Codex Desktop GPT-6 (gpt-6).
//! Infer a constant ABC pulse from where attacks recur, including subdivisions.
//! Score time zero remains sample zero even when the first beat is late.
use crate::melody::{Analysis, Event};
use crate::{Note, PPQN};
use rayon::prelude::*;
const UNIT: u64 = PPQN / 8;
fn correlation(onset: &[f32], delay: f32) -> f32 {
    let lag = delay.floor() as usize;
    if lag + 2 >= onset.len() {
        return 0.;
    }
    let fraction = delay - lag as f32;
    let (mut dot, mut a2, mut b2) = (0., 0., 0.);
    for i in lag + 1..onset.len() {
        let x = onset[i];
        let y = onset[i - lag] * (1. - fraction) + onset[i - lag - 1] * fraction;
        dot += x * y;
        a2 += x * x;
        b2 += y * y;
    }
    dot / (a2 * b2).sqrt().max(1e-8)
}
pub fn tempos(m: &Analysis) -> Vec<(f32, f32)> {
    let mut x = m.onset.clone();
    let mean = x.iter().sum::<f32>() / x.len() as f32;
    for v in &mut x {
        *v = (*v - mean).clamp(-1., 2.);
    }
    let ac: Vec<_> = (0..=500)
        .into_par_iter()
        .map(|lag| correlation(&x, lag as f32))
        .collect();
    let at = |d: f32| {
        let i = d as usize;
        ac[i] + (d.fract()) * (ac[i + 1] - ac[i])
    };
    let mut scored = Vec::new();
    for b in 550..=1950 {
        let bpm = b as f32 / 10.;
        let d = 6000. / bpm;
        let value = at(d)
            + 0.52 * at(2. * d)
            + 0.28 * at(3. * d)
            + 0.34 * at(4. * d)
            + 0.47 * at(d / 2.)
            + 0.26 * at(d / 4.);
        // A perfectly regular pulse also correlates with every other beat.
        // Use a broad, octave-symmetric tactus prior to break that ambiguity.
        let prior = 1. / (1. + 0.35 * (bpm / 120.).log2().powi(2));
        scored.push((bpm, value * prior));
    }
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut best: Vec<(f32, f32)> = Vec::new();
    for s in scored {
        if best.iter().all(|q| (q.0 - s.0).abs() > q.0 * 0.06) {
            best.push(s)
        }
        if best.len() == 4 {
            break;
        }
    }
    best
}
pub fn quantize(events: &[Event], bpm: f32) -> (Vec<Note>, usize) {
    let position = |s: f64| (s * f64::from(bpm) * 8. / 60.).round() as u64;
    let mut notes = Vec::<Note>::new();
    let mut collisions = 0;
    for (i, e) in events.iter().enumerate() {
        let mut start = position(e.start) * UNIT;
        if let Some(prev) = notes.last_mut() {
            if start <= prev.start_pulse {
                let free = prev.start_pulse + UNIT;
                if events
                    .get(i + 1)
                    .is_some_and(|next| position(next.start) * UNIT <= free)
                {
                    collisions += 1;
                    continue;
                }
                start = free;
            }
            prev.duration_pulses = prev.duration_pulses.min(start - prev.start_pulse);
        }
        let end = (position(e.stop) * UNIT).max(start + UNIT);
        notes.push(Note {
            pitch: e.pitch,
            start_pulse: start,
            duration_pulses: end - start,
            velocity: (48. + e.confidence.min(1.) * 60.) as u8,
        });
    }
    (notes, collisions)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_substep_is_a_positive_note_and_the_take_keeps_its_intro() {
        let ev = |start, stop| Event {
            start,
            stop,
            pitch: 67,
            confidence: 1.,
        };
        let (n, lost) = quantize(&[ev(0.50, 0.98), ev(0.98, 1.002)], 120.);
        assert_eq!(lost, 0);
        assert!(n[0].end_pulse() <= n[1].start_pulse);
        assert_eq!(n[0].start_pulse, 960);
        assert_eq!(n[1].duration_pulses, 120);
    }
    #[test]
    fn pulse_search_finds_regular_quarter_notes() {
        let mut onset = vec![0.; 1200];
        for k in (0..1200).step_by(50) {
            onset[k] = 1.;
        }
        let m = Analysis {
            onset,
            notes: vec![],
            tuning: 0.,
        };
        assert!((tempos(&m)[0].0 - 120.).abs() < 1.);
    }
}
