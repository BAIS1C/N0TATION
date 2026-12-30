//! Vowel energy, pauses and rearticulation on the original 12 kHz stem.
//! Codex Desktop GPT-6 (gpt-6). This module receives no labels or score.
use crate::{dsp, melody::Event, singer};

const STEP: usize = 60;
fn envelope(x: &[f32]) -> Vec<f32> {
    // 15 ms RMS, centered on a 5 ms hop. Use overlapping windows so that
    // a lone zero crossing cannot become a false attack.
    let p: Vec<_> = x
        .chunks(STEP)
        .map(|row| row.iter().map(|a| a * a).sum::<f32>())
        .collect();
    (0..p.len())
        .map(|i| {
            let a = i.saturating_sub(1);
            let b = (i + 2).min(p.len());
            (p[a..b].iter().sum::<f32>() / ((b - a) * STEP) as f32).sqrt()
        })
        .collect()
}
fn attenuate(x: &[f32], env: &[f32]) -> Vec<f32> {
    let top = dsp::quantile(env, 0.90).max(dsp::quantile(env, 0.99) * 0.28);
    let base = dsp::quantile(env, 0.03);
    // Ignore a steady bed when there is clear dynamic separation. If nearly
    // everything is loud, a global percentile is not a reliable noise floor.
    let floor = if base < top * 0.17 {
        (1.58 * base).max(0.013 * top)
    } else {
        0.013 * top
    };
    if floor < 1e-8 {
        return x.to_vec();
    }
    let gain: Vec<_> = env
        .iter()
        .map(|&v| {
            let u = ((v / floor - 0.80) / 0.52).clamp(0., 1.);
            u * u * (3. - 2. * u)
        })
        .collect();
    x.iter()
        .enumerate()
        .map(|(i, &v)| {
            let t = i.saturating_sub(STEP / 2);
            let a = t / STEP;
            let b = (a + 1).min(gain.len() - 1);
            v * (gain[a] + (gain[b] - gain[a]) * (t % STEP) as f32 / STEP as f32)
        })
        .collect()
}
fn sharp_dips(env: &[f32], e: &Event) -> Vec<f64> {
    // Detect compact V-shaped articulations that retain continuous pitch.
    // Ignore slow tremolo and the approach to a different note.
    let a = (e.start * 200.).round() as usize;
    let b = ((e.stop * 200.).round() as usize).min(env.len());
    if b <= a + 40 {
        return vec![];
    }
    let mut cuts: Vec<(f32, usize)> = vec![];
    for i in a + 20..b - 19 {
        if env[i] >= env[i - 1] || env[i] > env[i + 1] {
            continue;
        }
        let avg = |x: usize| env[x..x + 5].iter().sum::<f32>() * 0.2;
        let l = avg(i - 10).min(avg(i - 14));
        let r = avg(i + 6).min(avg(i + 10));
        let shoulder = l.min(r);
        if shoulder < 1e-6 || l.max(r) > 2.2 * shoulder {
            continue;
        }
        let depth = 1. - env[i] / shoulder;
        if depth < 0.34 || env[i - 5] < 0.78 * l || env[i + 5] < 0.78 * r {
            continue;
        }
        let rise = (i..i + 5).map(|t| env[t + 1] - env[t]).fold(0., f32::max);
        let fall = (i - 5..i).map(|t| env[t] - env[t + 1]).fold(0., f32::max);
        if rise < 0.095 * r || fall < 0.095 * l {
            continue;
        }
        cuts.push((depth, i));
    }
    cuts.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut accepted: Vec<usize> = vec![];
    for (_, i) in cuts {
        if accepted.iter().all(|&j| j.abs_diff(i) >= 24) {
            accepted.push(i)
        }
    }
    accepted.sort_unstable();
    accepted.iter().map(|&i| (i as f64 + 0.5) / 200.).collect()
}
pub fn detect(x: &[f32], seed: &[Event]) -> Vec<Event> {
    if x.is_empty() {
        return Vec::new();
    }
    let env = envelope(x);
    let clean = attenuate(x, &env);
    let mut result = Vec::new();
    for mut n in singer::detect(&clean, seed) {
        for t in sharp_dips(&env, &n) {
            let mut left = n.clone();
            left.stop = t;
            result.push(left);
            n.start = t;
        }
        result.push(n);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    fn tone(a: f32, t: usize) -> f32 {
        a * (std::f32::consts::TAU * 277.0 * t as f32 / 12000.).sin()
    }
    #[test]
    fn quiet_leak_is_not_a_note() {
        let x: Vec<_> = (0..24000)
            .map(|i| {
                tone(
                    if (6000..18000).contains(&i) {
                        0.7
                    } else {
                        0.03
                    },
                    i,
                )
            })
            .collect();
        let env = envelope(&x);
        let y = attenuate(&x, &env);
        assert_eq!(&x[8000..15600], &y[8000..15600]);
        assert!(y[1000..5000].iter().all(|&v| v.abs() < 1e-5));
    }
    #[test]
    fn leave_uniform_low_level_tone_alone() {
        let x: Vec<_> = (0..24000).map(|i| tone(0.003, i)).collect();
        assert_eq!(x, attenuate(&x, &envelope(&x)));
    }
    #[test]
    fn ignore_long_smooth_tremolo() {
        let env: Vec<_> = (0..600)
            .map(|i| 0.7 + 0.26 * (std::f32::consts::TAU * i as f32 / 50.).sin())
            .collect();
        assert!(
            sharp_dips(
                &env,
                &Event {
                    pitch: 60,
                    start: 0.,
                    stop: 3.,
                    confidence: 1.
                }
            )
            .is_empty()
        );
    }
}
