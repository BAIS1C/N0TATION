// Codex Desktop GPT-6 (gpt-6), 30 Dec 2026 SGT.
// N0TATION 688566d docs/architecture.md §Analysis. Lab-only same-key restarts.

const SR: f64 = 12_000.;
const HOP: usize = 30; // 2.5 ms

// A centered Hann window spans at least two cycles of the indicated pitch.
// This keeps interactions between vowel partials out of the level estimate.
fn levels(x: &[f32], cycle: f64) -> (usize, Vec<f32>) {
    let half = (1.2 * cycle).ceil().max(72.) as usize;
    let kernel: Vec<_> = (0..2 * half + 1)
        .map(|j| {
            (0.5 - 0.5 * (std::f64::consts::PI * j as f64 / half as f64).cos()) as f32 / half as f32
        })
        .collect();
    let env = x
        .windows(kernel.len())
        .step_by(HOP)
        .map(|w| {
            w.iter()
                .zip(&kernel)
                .map(|(&a, &b)| a * a * b)
                .sum::<f32>()
                .sqrt()
        })
        .collect();
    (half, env)
}

// Check one period on the sustained flanks. A click, breath or drum leak
// alone cannot establish the pitch. Small deviations allow for vibrato.
fn voiced(x: &[f32], mid: usize, cycle: f64) -> bool {
    let width = (2. * cycle).ceil().max(180.) as usize;
    let y = &x[mid - width..=mid + width];
    let mean = y.iter().sum::<f32>() / y.len() as f32;
    let lag = cycle.round() as usize;
    let radius = (cycle * 0.055).ceil() as usize;
    (lag - radius..=lag + radius).any(|k| {
        let (mut cross, mut norm) = (0., 0.);
        for (&a, &b) in y.iter().zip(&y[k..]) {
            let (u, v) = (a - mean, b - mean);
            cross += u * v;
            norm += u * u + v * v;
        }
        2. * cross > 0.62 * norm
    })
}

// Compare a 17.5 ms recovery with the full change over 40-60 ms.
// A smooth trough can be deep while changing very little near its center.
// A compact rearticulation makes most of the change close to the minimum.
fn flank(at: impl Fn(usize) -> f32) -> Option<(f32, f32, f32)> {
    let mean = |start| (start..start + 7).map(&at).sum::<f32>() / 7.;
    let inner = mean(12); // 30-45 ms
    let outer = mean(21); // 52.5-67.5 ms
    let base = inner.min(outer);
    if base < 1e-5 || inner.max(outer) > 1.38 * base {
        return None;
    }
    let drop = base - at(0);
    let depth = drop / base;
    if depth < 0.14 {
        return None;
    }
    let compact = (at(7) - at(0)) / drop;
    let step = (0..=9).map(|j| at(j + 4) - at(j)).fold(0., f32::max) / drop;
    // Reject ragged or oscillating flanks, particularly beating between
    // close partials. A modest variation in the wider plateau is fine.
    let trough = (11..=27).map(&at).fold(f32::INFINITY, f32::min);
    if trough < base - 0.44 * drop {
        return None;
    }
    // A modulated held note often changes just as quickly on the shoulders.
    let motion = (11..=23)
        .map(|j| (at(j + 4) - at(j)).abs())
        .fold(0., f32::max);
    if motion > 0.78 * step * drop {
        return None;
    }
    Some((depth, compact, step))
}

/// Return extra absolute split times, strictly inside one existing voiced
/// event on a mono 12 kHz stem. No clock, learned templates, or score input.
pub fn splits(x: &[f32], start: f64, stop: f64, pitch: u8) -> Vec<f64> {
    if !start.is_finite()
        || !stop.is_finite()
        || start < 0.
        || stop - start < 0.18
        || !(43..=88).contains(&pitch)
    {
        return vec![];
    }
    let begin = (start * SR).round() as usize;
    let end = ((stop * SR).round() as usize).min(x.len());
    if end.saturating_sub(begin) < 2160 {
        return vec![];
    }
    let y = &x[begin..end];
    if !y.iter().all(|s| s.is_finite()) {
        return vec![];
    }
    let cycle = SR / (440. * 2.0_f64.powf((pitch as f64 - 69.) / 12.));
    let (half, env) = levels(y, cycle);
    let mut pool = Vec::new();
    for i in 32..env.len().saturating_sub(32) {
        if env[i] >= env[i - 1] || env[i] > env[i + 1] {
            continue;
        }
        let Some((left, a, fall)) = flank(|j| env[i - j]) else {
            continue;
        };
        let Some((right, b, rise)) = flank(|j| env[i + j]) else {
            continue;
        };
        let depth = left.min(right);
        // Shallow dips require two steep edges and stable shoulders. Allow
        // more separation between the edges of an obvious interruption.
        let compact = a.min(b) > 0.58 && rise.min(fall) > 0.38;
        let interruption = depth > 0.50 && rise > 0.52 && fall > 0.43;
        if !(compact || interruption) {
            continue;
        }
        let center = half + i * HOP;
        if !voiced(y, center - 18 * HOP, cycle) || !voiced(y, center + 18 * HOP, cycle) {
            continue;
        }
        // For an extended closure, count the actual restart, not its start.
        let recovery = if compact {
            0
        } else {
            let target = 0.5 * (env[i] + env[i + 14]);
            (1..=14).find(|&j| env[i + j] >= target).unwrap_or(0)
        };
        let t = center + recovery * HOP;
        if t >= 1080 && y.len() - t >= 1080 {
            pool.push((depth * rise.min(1.), t));
        }
    }
    // A ragged closure may include more than one minimum. Only the strongest
    // recovery within 110 ms can split this event.
    pool.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut times = Vec::<usize>::new();
    for (_, t) in pool {
        if times.iter().all(|&u| t.abs_diff(u) >= 1320) {
            times.push(t);
        }
    }
    times.sort_unstable();
    times.into_iter().map(|t| (begin + t) as f64 / SR).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn vowel(p: u8, amp: impl Fn(f64) -> f64) -> Vec<f32> {
        let f = 440. * 2.0_f64.powf((p as f64 - 69.) / 12.);
        (0..24000)
            .map(|i| {
                let t = i as f64 / SR;
                let phi = TAU * f * t + 0.003 * f * (TAU * 5.15 * t).sin();
                (amp(t) * (0.39 * phi.sin() + 0.23 * (2. * phi).sin() + 0.1 * (3. * phi).sin()))
                    as f32
            })
            .collect()
    }

    #[test]
    fn shallow_same_pitch_attacks_at_absolute_times() {
        for p in [43, 50, 57, 64, 72, 83] {
            let x = vowel(p, |t| {
                let dist = (t - 0.624).abs().min((t - 1.317).abs());
                1. - 0.245 * (1. - dist / 0.021).max(0.)
            });
            let got = splits(&x, 0.213, 1.804, p);
            assert_eq!(got.len(), 2, "{p} {got:?}");
            assert!((got[0] - 0.624).abs() < 0.010 && (got[1] - 1.317).abs() < 0.010);
        }
    }

    #[test]
    fn long_tremolo_and_vibrato_do_not_split() {
        for p in [43, 50, 57, 64, 72, 83] {
            for rate in [1., 3.7, 5., 6.4, 8., 9., 11., 14., 20.] {
                for gain in [0.12, 0.49, 0.86] {
                    let x = vowel(p, |t| 1. + gain * (TAU * rate * t).sin());
                    let got = splits(&x, 0., 2., p);
                    assert!(got.is_empty(), "{p} {rate} {gain} {got:?}");
                }
            }
        }
    }

    #[test]
    fn preserve_boundaries_and_check_voicing() {
        let x = vowel(57, |t| if (t - 1.).abs() < 0.012 { 0.03 } else { 1. });
        let got = splits(&x, 0., 2., 57);
        assert_eq!(got.len(), 1);
        assert!((got[0] - 1.).abs() < 0.025);
        assert!(splits(&x, 0., 1.05, 57).is_empty());
        assert!(splits(&x, 0.94, 2., 57).is_empty());
        assert!(splits(&x, 0., 2., 64).is_empty());
        assert!(splits(&x, 0., 0.005, 57).is_empty());
        assert!(splits(&x, f64::NAN, 1., 57).is_empty());
        assert!(splits(&[0.; 12000], 0., 1., 57).is_empty());
        assert!(splits(&[], 0., 1., 57).is_empty());
    }

    #[test]
    fn stable_syllables_with_gentle_dynamics_and_weak_bleed() {
        for p in [48, 57, 64, 72] {
            let mut x = vowel(p, |t| {
                let d = (t - 0.89).abs();
                let gate = if d < 0.021 {
                    0.5 + 0.5 * (std::f64::consts::PI * d / 0.021).cos()
                } else {
                    0.
                };
                (1. - 0.27 * gate) * (1. + 0.09 * (TAU * 3.7 * t).sin())
            });
            for (j, y) in x.iter_mut().enumerate() {
                *y += 0.013 * (TAU * 173. * j as f64 / SR).sin() as f32;
            }
            let got = splits(&x, 0., 2., p);
            assert_eq!(got.len(), 1, "{p}: {got:?}");
            assert!((got[0] - 0.89).abs() < 0.012);
        }
    }
}
