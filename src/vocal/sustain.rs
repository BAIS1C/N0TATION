//! Suppress low vocal tails that persist into bounded inter-syllable rests.
//! Codex Desktop GPT-6 (gpt-6), 30 December 2026 SGT.
#[path = "pickup.rs"]
mod pickup;
use crate::{dsp, melody::Event};
const H: f64 = 0.005;

fn measure(x: &[f32]) -> (Vec<(f64, f64)>, Vec<f32>, f32) {
    let mut result = vec![];
    let p: Vec<_> = x
        .chunks(60)
        .map(|s| s.iter().map(|v| v * v).sum::<f32>() / 60.)
        .collect();
    let env: Vec<_> = (0..p.len())
        .map(|i| {
            let s = &p[i.saturating_sub(2)..(i + 3).min(p.len())];
            (s.iter().sum::<f32>() / s.len() as f32).sqrt()
        })
        .collect();
    if env.len() < 45 {
        return (result, env, 1.);
    }
    let peak = dsp::quantile(&env, 0.90)
        .max(dsp::quantile(&env, 0.99) * 0.3)
        .max(1e-6);
    let mut i = 0;
    while i < env.len() {
        if env[i] > peak * 0.085 {
            i += 1;
            continue;
        }
        let a = i;
        while i < env.len() && env[i] <= peak * 0.085 {
            i += 1
        }
        if i - a < 19 || i == env.len() || a == 0 {
            continue;
        }
        // Require a clear contrast with neighboring activity. Sparse
        // leakage after a note is typically much lower than both vowels.
        let before = dsp::quantile(&env[a.saturating_sub(65)..a], 0.85);
        let after = dsp::quantile(&env[i..(i + 90).min(env.len())], 0.85);
        let bed = dsp::quantile(&env[a..i], 0.60);
        let high = before.max(after);
        if high < 0.23 * peak || bed > 0.22 * high || bed > 0.52 * before.min(after) {
            continue;
        }
        // Fade allowance both sides. An onset may be several milliseconds
        // before its energy reaches the threshold.
        result.push(((a + 3) as f64 * H, (i - 3) as f64 * H));
    }
    (result, env, peak)
}
// The pitch window can lag a loud onset or anticipate a release. Anchor
// the edge to the audible vowel whenever the envelope stays strong all
// the way from the pitch lock. Move by at most a quarter of the pitch
// window, and only on the boundaries of a measured silence.
fn edges(out: &mut [Event], gaps: &[(f64, f64)], env: &[f32], peak: f32) {
    let mut j = 0;
    for &(start, stop) in gaps {
        while j < out.len() && out[j].stop <= start + 1e-8 {
            j += 1
        }
        if j > 0 {
            let left = &mut out[j - 1];
            if left.stop - left.start >= 0.11 && start - left.stop < 0.12 {
                for _ in 0..4 {
                    let k = (left.stop / H).round() as usize;
                    if left.stop + H > start || k >= env.len() || env[k] < 0.13 * peak {
                        break;
                    }
                    left.stop += H;
                }
            }
        }
        let right = out[j..].iter_mut().find(|n| n.start >= stop - 1e-8);
        if let Some(n) = right
            && n.stop - n.start >= 0.11
            && n.start - stop < 0.12
        {
            for _ in 0..4 {
                let k = (n.start / H).round() as usize;
                if n.start - H < stop || k == 0 || k > env.len() || env[k - 1] < 0.13 * peak {
                    break;
                }
                n.start -= H;
            }
        }
    }
}

fn clip(notes: Vec<Event>, spaces: &[(f64, f64)]) -> Vec<Event> {
    let mut j = 0;
    let mut out = Vec::with_capacity(notes.len());
    for mut n in notes {
        while j < spaces.len() && spaces[j].1 <= n.start {
            j += 1
        }
        for &(a, b) in &spaces[j..] {
            if a >= n.stop {
                break;
            }
            if a - n.start >= 0.040 {
                out.push(Event {
                    stop: a,
                    ..n.clone()
                })
            }
            n.start = n.start.max(b);
            if n.start >= n.stop {
                break;
            }
        }
        if n.stop - n.start >= 0.0399 {
            out.push(n)
        }
    }
    out
}
pub fn detect(x: &[f32], seed: &[Event]) -> Vec<Event> {
    let (notes, (gaps, env, peak)) = rayon::join(|| pickup::detect(x, seed), || measure(x));
    let mut result = clip(notes, &gaps);
    edges(&mut result, &gaps, &env, peak);
    result
}

// The mono tracker cannot see stereo placement or an explicit treble preference.
// Keep its attack and rest boundaries. Correct large register disagreements
// only when one focused pitch covers nearly the entire candidate.
pub(crate) fn preserve_focus(events: &mut [Event], focused: &[Event]) {
    let mut i = 0;
    for event in events {
        while i < focused.len() && focused[i].stop <= event.start {
            i += 1;
        }
        for prior in &focused[i..] {
            if prior.start >= event.stop {
                break;
            }
            let overlap = event.stop.min(prior.stop) - event.start.max(prior.start);
            if overlap >= 0.80 * (event.stop - event.start)
                && prior.stop - prior.start >= 0.12
                && prior.pitch.abs_diff(event.pitch) >= 3
            {
                event.pitch = prior.pitch;
                event.confidence = prior.confidence;
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn note(start: f64, stop: f64) -> Event {
        Event {
            start,
            stop,
            pitch: 62,
            confidence: 0.92,
        }
    }
    #[test]
    fn separate_short_hushed_gaps() {
        let x: Vec<_> = (0..24000)
            .map(|i| (i as f32 * 0.12).sin() * if (8400..10200).contains(&i) { 0.05 } else { 1. })
            .collect();
        let gaps = measure(&x).0;
        let r = clip(vec![note(0., 2.)], &gaps);
        assert_eq!(r.len(), 2);
        assert!((r[1].start - r[0].stop) > 0.075);
        assert!(measure(&x[..8100]).0.is_empty());
    }
    #[test]
    fn only_audible_shoulders_may_expand() {
        let mut y = vec![note(0., 0.2), note(0.45, 0.7)];
        let mut e = vec![1.; 150];
        e[40..78].fill(0.02);
        edges(&mut y, &[(0.24, 0.39)], &e, 1.);
        assert_eq!(y[0].stop, 0.2);
        assert!((y[1].start - 0.43).abs() < 1e-6);
    }
    #[test]
    fn overlapping_notes_do_not_reintroduce_a_rest() {
        let r = clip(
            vec![note(0., 0.19), note(0.2, 0.27), note(0.27, 0.56)],
            &[(0.125, 0.30)],
        );
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].stop, 0.125);
        assert_eq!(r[1].start, 0.30);
    }
}
