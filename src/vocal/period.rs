//! Codex Desktop GPT-6 (gpt-6). Sliding squared waveform differences.
//! Center each candidate lag symmetrically and retain a fractional period.
//! A complementary pitch cue to the harmonic fit. No score input.
use crate::partials::HOP;
use rayon::prelude::*;
#[derive(Default, Clone, Copy)]
pub struct Estimate {
    pub pitch: f32,
    pub clarity: f32,
    pub runner: f32,
}
const MAX: usize = 158;
pub fn track(x: &[f32], win: usize, pre: f32) -> Vec<Estimate> {
    // A high fundamental can be half a sample away from a lag bin.
    // Interpolate the minimum with a windowed sinc kernel at short lags,
    // so a better-aligned octave below does not win from discretization.
    let kernels: [[f32; 11]; 17] = std::array::from_fn(|j| {
        let t = (j as f32 - 8.) / 16.;
        let sinc = |x: f32| {
            if x.abs() < 1e-7 {
                1.
            } else {
                let a = std::f32::consts::PI * x;
                a.sin() / a
            }
        };
        let mut taps: [f32; 11] = std::array::from_fn(|i| {
            let z = t + 5. - i as f32;
            sinc(z) * sinc(z / 5.5)
        });
        let mass = taps.iter().sum::<f32>();
        for a in &mut taps {
            *a /= mass
        }
        taps
    });
    let n = x.len().div_ceil(HOP);
    let pad = win / 2 + MAX + HOP;
    let mut y = vec![0f32; x.len() + pad * 2];
    let mut prev = 0.;
    for (i, a) in x.iter().enumerate() {
        // Two taps of low pass and mild pre-emphasis reduce dominance by the loudest low partial.
        let t = a + x.get(i.wrapping_sub(1)).copied().unwrap_or(0.);
        y[pad + i] = t - pre * prev;
        prev = t;
    }
    let mut result = vec![Estimate::default(); n];
    result.par_chunks_mut(96).enumerate().for_each(|(j, out)| {
        let mut costs = [[0f32; MAX + 1]; 96];
        let begin = j * 96 * HOP + pad - win / 2;
        let len = out.len();
        for lag in 1..=MAX {
            let p = begin + lag / 2;
            let count = win - lag;
            let mut sum = 0f64;
            for i in 0..count {
                let z = y[p + i] - y[p + i + lag];
                sum += (z * z) as f64;
            }
            costs[0][lag] = (sum / count as f64) as f32;
            for (h, row) in costs[1..len].iter_mut().enumerate() {
                let a = p + h * HOP;
                let b = a + count;
                for i in 0..HOP {
                    let z = y[a + i] - y[a + i + lag];
                    let t = y[b + i] - y[b + i + lag];
                    sum += (t * t) as f64 - (z * z) as f64;
                }
                row[lag] = (sum / count as f64) as f32;
            }
        }
        for (row, value) in costs.iter_mut().zip(out) {
            let mut avg = 0.;
            for (k, value) in row.iter_mut().enumerate().take(MAX + 1).skip(1) {
                avg += *value;
                *value = *value * k as f32 / (avg + 1e-13);
            }
            if avg < 1e-9 {
                continue;
            }
            let mut lowest = 2.;
            let mut next = 2.;
            let mut cycle = 0.;
            let mut clarity = 0.;
            for k in 8..MAX {
                let (l, m, r) = (row[k - 1], row[k], row[k + 1]);
                if m > l || m >= r {
                    continue;
                }
                let frac = (0.5 * (l - r) / (l + r - 2. * m).max(1e-9)).clamp(-0.5, 0.5);
                let (cost, frac) = if k <= 26 && m < 0.7 {
                    let mut best = (m, 0.);
                    for (j, kernel) in kernels.iter().enumerate() {
                        let value = kernel
                            .iter()
                            .zip(&row[k - 5..=k + 5])
                            .map(|(a, b)| a * b)
                            .sum::<f32>();
                        if value < best.0 {
                            best = (value, (j as f32 - 8.) / 16.)
                        }
                    }
                    (best.0.max(0.), best.1)
                } else {
                    ((m - 0.25 * frac * (l - r)).max(0.), frac)
                };
                let adjusted = cost + 0.068 * (k as f32 / 30.).log2();
                if adjusted < lowest {
                    next = lowest;
                    lowest = adjusted;
                    cycle = k as f32 + frac;
                    clarity = (1. - cost).clamp(0., 1.);
                } else if adjusted < next {
                    next = adjusted
                }
            }
            if cycle > 0. {
                value.pitch = 69. + 12. * (12000. / (440. * cycle)).log2();
                value.clarity = clarity;
                value.runner = next - lowest;
            }
        }
    });
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_and_impulse_free() {
        assert!(
            track(&[0.; 12000], 960, 0.7)
                .iter()
                .all(|p| p.clarity == 0.)
        )
    }
    #[test]
    fn clean_and_weak_fundamental() {
        for pitch in [43., 55., 64., 71., 79., 84.] {
            let f = 440. * 2f32.powf((pitch - 69.) / 12.);
            let x: Vec<_> = (0..24000)
                .map(|i| {
                    let a = std::f32::consts::TAU * i as f32 * f / 12000.;
                    0.10 * a.sin() + 0.65 * (2. * a).sin() + 0.45 * (3. * a).sin()
                })
                .collect();
            let out = track(&x, 960, 0.68);
            assert!(out[20..380].iter().all(|v| (v.pitch - pitch).abs() < 0.18));
        }
    }
}
