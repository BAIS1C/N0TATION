//! Signal preparation. Codex Desktop GPT-6 (gpt-6).
use rayon::prelude::*;
use std::f64::consts::PI;

pub const RATE: u32 = 12_000;
const PHASES: usize = 256;
pub fn quantile(values: &[f32], q: f32) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let mut x = values.to_vec();
    let pos = (q * (x.len() - 1) as f32).round() as usize;
    *x.select_nth_unstable_by(pos, f32::total_cmp).1
}

// Zero-centred, windowed sinc filters. Scale their width with the input rate
// to keep a similar transition band at different downsampling ratios.
pub fn resample(input: &[f32], rate: u32) -> Vec<f32> {
    if rate == RATE {
        return input.to_vec();
    }
    let ratio = f64::from(rate) / f64::from(RATE);
    let radius = (ratio.max(1.) * 8.).ceil() as usize;
    let cutoff = 0.86 / ratio.max(1.);
    let weights: Vec<Vec<f32>> = (0..PHASES)
        .map(|phase| {
            let mut row = Vec::with_capacity(2 * radius);
            for k in 0..radius * 2 {
                let t = k as f64 + 1. - radius as f64 - phase as f64 / PHASES as f64;
                let angle = PI * t * cutoff;
                let sinc = if angle.abs() < 1e-10 {
                    1.
                } else {
                    angle.sin() / angle
                };
                let window = 0.5 + 0.5 * (PI * t / radius as f64).cos();
                row.push((sinc * window) as f32);
            }
            let mass = row.iter().sum::<f32>();
            for v in &mut row {
                *v /= mass;
            }
            row
        })
        .collect();
    let len = (input.len() as u64 * u64::from(RATE)).div_ceil(u64::from(rate)) as usize;
    let mut output = vec![0.; len];
    output
        .par_chunks_mut(4096)
        .enumerate()
        .for_each(|(chunk, block)| {
            for (j, y) in block.iter_mut().enumerate() {
                let n = (chunk * 4096 + j) as u64 * u64::from(rate);
                let centre = (n / u64::from(RATE)) as usize;
                let coeff = &weights[((n % u64::from(RATE)) as usize) * PHASES / RATE as usize];
                let offset = centre.wrapping_add(1).wrapping_sub(radius);
                *y = if offset <= input.len().saturating_sub(coeff.len()) {
                    input[offset..offset + coeff.len()]
                        .iter()
                        .zip(coeff)
                        .map(|(x, c)| x * c)
                        .sum()
                } else {
                    coeff
                        .iter()
                        .enumerate()
                        .map(|(k, &v)| input.get(offset.wrapping_add(k)).copied().unwrap_or(0.) * v)
                        .sum()
                };
            }
        });
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_dc_at_common_rates() {
        for r in [8000, 12000, 22050, 44100, 48000, 96000, 192000] {
            let pcm = resample(&vec![0.5; r], r as u32);
            assert_eq!(pcm.len(), 12000);
            assert!(pcm[20..11980].iter().all(|v| (v - 0.5).abs() < 1e-5));
        }
    }
    #[test]
    fn filters_aliases() {
        let tone: Vec<_> = (0..48000)
            .map(|i| (i as f32 * std::f32::consts::TAU * 9500. / 48000.).sin())
            .collect();
        let out = resample(&tone, 48000);
        assert!(out[10..11990].iter().all(|p| p.abs() < 0.02));
    }
}
