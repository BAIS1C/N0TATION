//! Codex Desktop GPT-6 (gpt-6). Spectral partial tracking on 12 kHz mono vocals.
//! Independent pitch evidence before note segmentation. Each frame gets one
//! fractional fundamental, periodic energy fraction, ambiguity and local RMS.
use rayon::prelude::*;
use rustfft::{FftPlanner, num_complex::Complex32};

pub const HOP: usize = 60;
pub const SECONDS: f64 = HOP as f64 / 12000.;
const N: usize = 2048;
const HZ: f32 = 12000. / N as f32;
#[derive(Clone, Copy, Default, Debug)]
pub struct Frame {
    pub midi: f32,
    pub strength: f32,
    pub margin: f32,
    pub rms: f32,
    pub periodic: f32,
}
fn fit(peaks: &[(f32, f32)], total: f32, width: f32) -> Frame {
    let mut out = Frame::default();
    if peaks.is_empty() || total < 1e-14 {
        return out;
    }
    let mut tested = [0u16; 440];
    let mut winner = 0.;
    let mut best = 0.;
    let mut runner = 0.;
    let mut quality = 0.;
    let mut fraction = 0.;
    for &(hz, _) in peaks.iter().take(7) {
        for k in 1..=11 {
            let f = hz / k as f32;
            if f < 79. {
                break;
            }
            if f > 1400. {
                continue;
            }
            // Skip only redundant candidates. All trials come from observed peaks.
            let index = (f * 2.).round() as usize;
            let mask = 1u16 << (index % 16);
            if tested[index / 16] & mask != 0 {
                continue;
            }
            tested[index / 16] |= mask;
            let mut num = 0.;
            let mut denom = 0.;
            let mut weight = 0.;
            let mut odd = 0.;
            let mut first = 0.;
            let mut second = 0.;
            let mut partials = 0.;
            let band = (0.12 * f).max(width);
            for &(h, power) in peaks {
                let order = (h / f).round();
                if !(1.0..=28.).contains(&order) {
                    continue;
                }
                let shift = h - f * order;
                if shift.abs() > band * 2.5 {
                    continue;
                }
                let z = shift / band;
                let w = power / (1. + z * z);
                let fit_w = w * w / (power + 1e-10);
                num += fit_w * order * h;
                denom += fit_w * order * order;
                weight += w;
                partials += w * order.min(12.);
                if !(order as u32).is_multiple_of(2) {
                    odd += w
                }
                if order == 1. {
                    first += w
                }
                if order == 2. {
                    second += w
                }
            }
            if weight <= 1e-10 {
                continue;
            }
            let pitch = num / denom.max(1e-12);
            let richness = (odd / weight).min(0.16) * 0.55;
            let score =
                weight * (1. + richness) - 0.012 * partials + 0.026 * first + 0.012 * second;
            if score > best {
                if winner > 0. && (pitch - winner).abs() > 0.045 * winner {
                    runner = best
                }
                best = score;
                winner = pitch;
                quality = weight / total;
                fraction = odd / weight;
            } else if score > runner && (pitch - winner).abs() > 0.045 * winner {
                runner = score;
            }
        }
    }
    if winner > 0. {
        out.midi = 69. + 12. * (winner / 440.).log2();
        out.strength = quality;
        out.margin = (best - runner) / best.max(1e-12);
        out.periodic = fraction;
    }
    out
}
pub fn measure(signal: &[f32], length: usize, taper: f32) -> Vec<Frame> {
    assert!((360..=1440).contains(&length));
    let fft = FftPlanner::new().plan_fft_forward(N);
    let window: Vec<_> = (0..length)
        .map(|k| {
            let fade = (k.min(length - 1 - k) as f32 / (length as f32 * taper)).min(1.);
            0.5 - 0.5 * (std::f32::consts::PI * fade).cos()
        })
        .collect();
    let mut out = vec![Frame::default(); signal.len().div_ceil(HOP)];
    out.par_chunks_mut(100).enumerate().for_each(|(i, part)| {
        let mut x = vec![Complex32::default(); N];
        let mut work = vec![Complex32::default(); fft.get_inplace_scratch_len()];
        let mut power = [0f32; 800];
        let mut peaks = Vec::with_capacity(100);
        for (j, frame) in part.iter_mut().enumerate() {
            let center = (i * 100 + j) * HOP;
            x.fill(Complex32::default());
            let mut energy = 0.;
            for k in 0..length {
                let s = signal
                    .get((center + k).wrapping_sub(length / 2))
                    .copied()
                    .unwrap_or(0.);
                x[k].re = s * window[k];
                if k.abs_diff(length / 2) < 120 {
                    energy += s * s
                }
            }
            if energy < 1e-11 {
                continue;
            }
            fft.process_with_scratch(&mut x, &mut work);
            for (dst, v) in power.iter_mut().zip(&x) {
                *dst = v.norm_sqr()
            }
            let high = power[14..].iter().copied().fold(0., f32::max);
            let sum = power[14..].iter().sum::<f32>();
            peaks.clear();
            for k in 14..power.len() - 2 {
                let p = power[k];
                if p < high * 0.0018 || p < power[k - 1] || p <= power[k + 1] {
                    continue;
                }
                let left = power[k - 1].max(1e-15).ln();
                let right = power[k + 1].max(1e-15).ln();
                let offset = (0.5 * (right - left) / (2. * p.ln() - left - right).max(1e-12))
                    .clamp(-0.5, 0.5);
                let hz = (k as f32 + offset) * HZ;
                let mass = power[k - 1] + p + power[k + 1];
                peaks.push((hz, mass));
            }
            peaks.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
            peaks.truncate(22);
            *frame = fit(&peaks, sum, 7200. / length as f32);
            frame.rms = (energy / 239.).sqrt();
        }
    });
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_periodicity_when_silent() {
        assert!(
            measure(&[0.; 12000], 900, 0.16)
                .iter()
                .all(|f| f.midi == 0.)
        );
    }
    #[test]
    fn recover_odd_and_even_partials() {
        for tone in [97., 164., 221., 370., 578., 926.] {
            let x: Vec<_> = (0..8000)
                .map(|i| {
                    let a = std::f32::consts::TAU * i as f32 * tone / 12000.;
                    (2. * a).sin() * 0.6 + (3. * a).sin() * 0.35 + (4. * a).sin() * 0.32
                })
                .collect();
            let p = measure(&x, 900, 0.16);
            let target = 69. + 12. * (tone / 440.).log2();
            assert!((p[40].midi - target).abs() < 0.12);
        }
    }
}
