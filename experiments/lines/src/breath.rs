//! Local dynamics distinguish breath gaps, held pitches and fresh attacks.
//! Codex Desktop GPT-6 (gpt-6), 30 December 2026 SGT.
use crate::{dsp, melody::Event};
const STEP: usize = 60;
fn envelope(x: &[f32]) -> Vec<f32> {
    let power: Vec<_> = x
        .chunks(STEP)
        .map(|a| a.iter().map(|v| v * v).sum::<f32>() / STEP as f32)
        .collect();
    (0..power.len())
        .map(|i| {
            let s = &power[i.saturating_sub(1)..(i + 2).min(power.len())];
            (s.iter().sum::<f32>() / s.len() as f32).sqrt()
        })
        .collect()
}
fn bounds(env: &[f32], a: f64, b: f64) -> (usize, usize) {
    (
        (a * 200.).round() as usize,
        ((b * 200.).round() as usize).min(env.len()),
    )
}
fn mean(x: &[f32]) -> f32 {
    x.iter().sum::<f32>() / x.len().max(1) as f32
}
/// A dip and recovery can include a short scoop on the second syllable.
/// Require a new attack. Do not collapse the middle of a trill at full level.
fn renewals(e: &[f32], notes: &mut Vec<Event>) {
    let mut i = 1;
    while i + 1 < notes.len() {
        let (l, m, r) = (&notes[i - 1], &notes[i], &notes[i + 1]);
        if l.pitch != r.pitch
            || !(1..=2).contains(&l.pitch.abs_diff(m.pitch))
            || l.stop - l.start < 0.105
            || r.stop - r.start < 0.105
            || r.start - l.stop > 0.140
            || m.stop - m.start > 0.135
        {
            i += 1;
            continue;
        }
        let (a, b) = bounds(e, l.stop, r.start);
        if a < 20 || b + 20 >= e.len() {
            i += 1;
            continue;
        }
        let left = mean(&e[a - 20..a - 9]);
        let right = mean(&e[b + 8..b + 20]);
        let shoulder = left.min(right);
        let v = (a - 10..b + 5)
            .min_by(|&j, &k| e[j].total_cmp(&e[k]))
            .unwrap();
        if shoulder < 1e-5
            || e[v] > shoulder * 0.48
            || mean(&e[v + 4..v + 11]) < e[v] * 1.9
            || v > a + 10
        {
            i += 1;
            continue;
        }
        // A whole-step scoop or longer slide needs a much deeper break.
        if (l.pitch.abs_diff(m.pitch) > 1 || m.stop - m.start > 0.115)
            && (e[v] > shoulder * 0.21 || v > a + 6)
        {
            i += 1;
            continue;
        }
        let split = (v as f64 + 0.5) / 200.;
        if split - l.start < 0.080 || r.stop - split < 0.080 {
            i += 1;
            continue;
        }
        notes[i - 1].stop = split;
        notes[i + 1].start = split;
        notes.remove(i);
        i += 1;
    }
}

pub fn clean(x: &[f32], mut notes: Vec<Event>) -> Vec<Event> {
    if notes.is_empty() {
        return notes;
    }
    let env = envelope(x);
    renewals(&env, &mut notes);
    // A long low-level tail can be pitched leakage from the backing.
    // Hold the gate open through brief closures. Use a lower threshold for
    // the last few milliseconds of a real note than for a long pause.
    let peak = dsp::quantile(&env, 0.90)
        .max(0.28 * dsp::quantile(&env, 0.99))
        .max(1e-7);
    let mut quiet = vec![false; env.len()];
    for (level, frames) in [(0.082, 42), (0.033, 10)] {
        let mut a = 0;
        while a < env.len() {
            if env[a] > peak * level {
                a += 1;
                continue;
            }
            let mut b = a + 1;
            while b < env.len() && env[b] <= peak * level {
                b += 1
            }
            if b - a >= frames {
                quiet[a..b].fill(true)
            }
            a = b;
        }
    }
    let mut result = Vec::with_capacity(notes.len());
    for n in notes {
        let (mut a, b) = bounds(&env, n.start, n.stop);
        while a < b {
            if quiet[a] {
                a += 1;
                continue;
            }
            let mut j = a + 1;
            while j < b && !quiet[j] {
                j += 1
            }
            let mut h = n.clone();
            h.start = n.start.max(a as f64 / 200. - 0.0025);
            h.stop = n.stop.min(j as f64 / 200. + 0.0025);
            if h.stop - h.start >= 0.0399 {
                result.push(h)
            }
            a = j;
        }
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    fn note(a: f64, b: f64, k: u8) -> Event {
        Event {
            start: a,
            stop: b,
            pitch: k,
            confidence: 0.95,
        }
    }
    #[test]
    fn quiet_tonal_leak_cannot_bridge_a_breath() {
        let x: Vec<_> = (0..24000)
            .map(|i| {
                ((i as f32) * 0.13).sin()
                    * if (8400..15600).contains(&i) {
                        0.046
                    } else {
                        1.
                    }
            })
            .collect();
        let y = clean(&x, vec![note(0., 2., 59)]);
        assert_eq!(y.len(), 2);
        assert!(y[0].stop < 0.72 && y[1].start > 1.28);
    }
    #[test]
    fn require_an_attack_to_collapse_a_short_turn() {
        let mut e = vec![0.5; 200];
        let mut n = vec![note(0., 0.4, 59), note(0.4, 0.48, 60), note(0.48, 1., 59)];
        renewals(&e, &mut n);
        assert_eq!(n.len(), 3);
        e[76..81].fill(0.08);
        renewals(&e, &mut n);
        assert_eq!(n.len(), 2);
        assert_eq!(n[0].stop, n[1].start);
        assert_eq!(n[1].pitch, n[0].pitch);
    }
}
