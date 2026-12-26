//! Codex Desktop GPT-6 (gpt-6).
//! Infer a constant ABC pulse from where attacks recur, including subdivisions.
//! Score time zero remains sample zero even when the first beat is late.
use crate::melody::{Analysis, Event};
use crate::{Note, PPQN};
use rayon::prelude::*;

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
    let ac: Vec<_> = (0..=1800)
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
    // A beat rounded to a 10 ms hop can drift by several seconds over a
    // song. Refine the short-lag estimate against longer multiples, where
    // the same rounding error is divided by the number of beats.
    if x.len() >= 800 && best[0].1 > 0.08 {
        let centre = (best[0].0 * 10.).round() as i32;
        let span = centre / 32;
        let score = |b: i32| {
            let lag = 60000. / b as f32;
            let mut total = 0.;
            let mut weight = 0f32;
            for beats in [1., 2., 3., 4., 6., 8., 12., 16., 24., 32.] {
                let d = lag * beats;
                if d >= 1798. || d > x.len() as f32 * 0.55 {
                    continue;
                }
                let w = if beats >= 4. { 1. } else { 0.5 };
                total += w * (0.5 * at(d) + 0.25 * (at(d - 1.) + at(d + 1.)));
                weight += w;
            }
            total / weight.max(1.0f32)
        };
        let b = (centre - span..=centre + span)
            .max_by(|a, b| score(*a).total_cmp(&score(*b)))
            .unwrap_or(centre);
        if score(b) > 0.10 {
            best[0].0 = b as f32 / 10.;
        }
    }
    best
}
// First try the nearer free neighbouring slot. Cap displacement from the
// measured attack at 0.7 grid units, even in a dense run. Otherwise retain
// the stronger event, reporting each omitted onset as a partial.
pub fn quantize(events: &[Event], bpm: f32, vocal: bool) -> (Vec<Note>, usize) {
    let divisions = if vocal { 4 } else { 8 };
    let unit = PPQN / divisions;
    let ticks = |s: f64| s * f64::from(bpm) * divisions as f64 / 60.;
    let at = |s: f64| ticks(s).round() as u64 * unit;
    let mut starts: Vec<u64> = events.iter().map(|e| at(e.start)).collect();
    for i in 1..events.len() {
        let t = starts[i];
        if t != starts[i - 1] {
            continue;
        }
        let left = ticks(events[i - 1].start) - (t / unit) as f64 + 1.;
        let right = (t / unit) as f64 + 1. - ticks(events[i].start);
        let earlier = t >= unit && left <= 0.7 && (i == 1 || starts[i - 2] < t - unit);
        let later = right <= 0.7 && starts.get(i + 1).is_none_or(|next| *next > t + unit);
        if earlier && (!later || left <= right) {
            starts[i - 1] -= unit;
        } else if later {
            starts[i] += unit;
        }
    }
    let mut notes = Vec::<Note>::new();
    let mut omitted = 0;
    let mut rank = 0.;
    for (e, t) in events.iter().zip(starts) {
        let stop = at(e.stop).max(t + unit);
        let new = Note {
            pitch: e.pitch,
            start_pulse: t,
            duration_pulses: stop - t,
            velocity: (48. + e.confidence.min(1.) * 60.) as u8,
        };
        let strength = (e.stop - e.start) * f64::from(e.confidence);
        if let Some(prev) = notes.last_mut() {
            if t == prev.start_pulse {
                if prev.pitch == new.pitch {
                    prev.duration_pulses = prev.duration_pulses.max(new.duration_pulses);
                    prev.velocity = prev.velocity.max(new.velocity);
                    rank += strength;
                } else if strength > rank {
                    *prev = new;
                    rank = strength;
                }
                omitted += 1;
                continue;
            }
            prev.duration_pulses = prev.duration_pulses.min(t - prev.start_pulse);
        }
        notes.push(new);
        rank = strength;
    }
    (notes, omitted)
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
        let (n, lost) = quantize(&[ev(0.50, 0.98), ev(0.98, 1.002)], 120., false);
        assert_eq!(lost, 0);
        assert!(n[0].end_pulse() <= n[1].start_pulse);
        assert_eq!(n[0].start_pulse, 960);
        assert_eq!(n[1].duration_pulses, 120);
    }
    #[test]
    fn collisions_dont_push_later_events() {
        let e = |start, stop, pitch| Event {
            start,
            stop,
            pitch,
            confidence: 1.,
        };
        let (n, lost) = quantize(
            &[e(0., 0.01, 72), e(0.01, 0.10, 65), e(0.125, 0.25, 66)],
            120.,
            true,
        );
        assert_eq!(lost, 1);
        assert_eq!(n[0].pitch, 65);
        assert_eq!(n[1].start_pulse, 240);
        assert_eq!(n[0].end_pulse(), 240);
    }
    #[test]
    fn attacks_at_opposite_edges_of_a_cell_survive_without_drift() {
        let e = |start, pitch| Event {
            start,
            stop: start + 0.10,
            pitch,
            confidence: 1.,
        };
        let events = [e(0., 60), e(0.20, 62), e(0.30, 64), e(0.49, 65)];
        let (notes, lost) = quantize(&events, 120., true);
        assert_eq!(lost, 0);
        assert_eq!(notes.len(), 4);
        assert_eq!(notes[3].start_pulse, PPQN);
        assert!(
            notes
                .windows(2)
                .all(|p| p[0].end_pulse() <= p[1].start_pulse)
        );
    }
    #[test]
    fn fractional_beat_does_not_snap_to_a_whole_hop() {
        let mut onset = vec![0.; 15000];
        for i in 0..315 {
            onset[(i as f32 * 6000. / 127.).round() as usize] = 1.;
        }
        let m = Analysis {
            onset,
            notes: vec![],
            tuning: 0.,
        };
        assert!((tempos(&m)[0].0 - 127.).abs() < 0.25);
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
