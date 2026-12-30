//! Codex Desktop GPT-6 (gpt-6), 30 Dec 2026 SGT.
//! Fit the spectral partials of a vocal stem in continuous frequency.
//! Resolve rests and pitch changes before marking discrete rearticulations.
use crate::{dsp, melody::Event};
use rayon::prelude::*;
use rustfft::{FftPlanner, num_complex::Complex32};

const HOP: usize = 120;
const W: usize = 600;
const FFT: usize = 2048;
const LOW: usize = 40;
const QUIET: usize = 52;
const STATES: usize = QUIET + 1;
const BIN: f32 = 12000. / FFT as f32;
#[derive(Clone, Copy, Default)]
struct Frame {
    pitch: f32,
    clarity: f32,
    energy: f32,
    focus: f32,
}
fn fit(peaks: &[(f32, f32)]) -> (f32, f32) {
    if peaks.is_empty() {
        return (0., 0.);
    }
    let total = peaks.iter().map(|x| x.1).sum::<f32>().max(1e-12);
    let mut best = (0., 0.);
    for &(freq, _) in peaks.iter().take(7) {
        for order in 1..=8 {
            let f = freq / order as f32;
            if f < 78. {
                break;
            }
            if f > 1610. {
                continue;
            }
            let (mut numer, mut denom, mut odd, mut even) = (0., 0., 0., 0.);
            for &(hz, mag) in peaks {
                let n = (hz / f).round();
                if !(1.0..=18.).contains(&n) {
                    continue;
                }
                let err = (hz - n * f) / (4.5 + 0.015 * hz).min(0.37 * f);
                if err.abs() > 2. {
                    continue;
                }
                let w = mag / (1. + err * err) / (0.935 + 0.065 * n);
                numer += w * hz / n;
                denom += w;
                if n as usize % 2 == 1 {
                    odd += w
                } else {
                    even += w
                }
            }
            // Reward harmonic families with consecutive odd/even evidence.
            // Multiplying a pure tone's period cannot increase its score.
            let score = (denom + 0.42 * f32::min(odd, even)) / total;
            if score > best.1 {
                best = (numer / denom, score);
            }
        }
    }
    best
}

fn frames(audio: &[f32]) -> Vec<Frame> {
    let count = audio.len().div_ceil(HOP);
    let hann: Vec<_> = (0..W)
        .map(|k| 0.5 - 0.5 * (std::f32::consts::TAU * k as f32 / W as f32).cos())
        .collect();
    let fft = FftPlanner::new().plan_fft_forward(FFT);
    let mut result = vec![Frame::default(); count];
    result
        .par_chunks_mut(80)
        .enumerate()
        .for_each(|(block, group)| {
            let mut x = vec![Complex32::default(); FFT];
            let mut work = vec![Complex32::default(); fft.get_inplace_scratch_len()];
            let mut peaks = Vec::with_capacity(128);
            let mut power = [0f32; 850];
            for (local, frame) in group.iter_mut().enumerate() {
                let center = (block * 80 + local) * HOP;
                x.fill(Complex32::default());
                let mut energy = 0.;
                for (k, gain) in hann.iter().enumerate() {
                    let v = audio
                        .get((center + k).wrapping_sub(W / 2))
                        .copied()
                        .unwrap_or(0.);
                    if (W / 2 - 90..W / 2 + 90).contains(&k) {
                        energy += v * v
                    }
                    x[k].re = v * gain;
                }
                frame.energy = (energy / 180.).sqrt();
                if frame.energy < 1e-7 {
                    continue;
                }
                fft.process_with_scratch(&mut x, &mut work);
                for (k, a) in power.iter_mut().enumerate() {
                    *a = x[k].norm_sqr()
                }
                let total = power[10..].iter().sum::<f32>().max(1e-15);
                let high = power[10..].iter().copied().fold(0., f32::max);
                peaks.clear();
                let mut centered = 0.;
                for k in 12..power.len() - 1 {
                    let p = power[k];
                    if p < 0.003 * high || p <= power[k - 1] || p < power[k + 1] {
                        continue;
                    }
                    let l = power[k - 1];
                    let r = power[k + 1];
                    let off = (0.5 * (r - l) / (2. * p - l - r).max(1e-15)).clamp(-0.5, 0.5);
                    peaks.push(((k as f32 + off) * BIN, p.sqrt()));
                    centered += p;
                }
                peaks.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
                peaks.truncate(16);
                let (f, quality) = fit(&peaks);
                if f > 0. {
                    frame.pitch = 69. + 12. * (f / 440.).log2();
                    frame.focus = (5.1 * centered / total).min(1.);
                    frame.clarity = quality * frame.focus;
                }
            }
        });
    result
}

fn trace(fr: &[Frame], seed: &[Event], scale: f32) -> Vec<usize> {
    let mut anchor = vec![0u8; fr.len()];
    for n in seed {
        let a = (n.start * 100.).round() as usize;
        let b = ((n.stop * 100.).round() as usize).min(fr.len());
        if a < b {
            anchor[a..b].fill(n.pitch)
        }
    }
    let mut history = vec![[0u8; STATES]; fr.len()];
    let mut costs = [0f32; STATES];
    for (i, f) in fr.iter().enumerate() {
        let loud = ((f.energy / scale - 0.007) / 0.055).clamp(0., 1.);
        let support = ((f.clarity - 0.21) / 0.43).clamp(0., 1.);
        let trust = loud * (0.05 + 0.95 * support);
        let prior = if anchor[i] > 0 { 0.22 } else { 0. };
        let mut local = [0f32; STATES];
        for (s, v) in local[..QUIET].iter_mut().enumerate() {
            let note = (LOW + s) as f32;
            let diff = (note - f.pitch).abs();
            let exact = (1.0 - 0.84 * diff * diff).max(-0.35);
            let same = if anchor[i] as usize == s + LOW {
                prior
            } else {
                0.
            };
            *v = (trust * exact + same - 0.25).max(-0.62);
        }
        local[QUIET] = 0.28 - 0.53 * trust - prior * 0.46;
        let mut next = [0.; STATES];
        for (s, v) in next.iter_mut().enumerate() {
            let mut best = costs[s];
            let mut prev = s;
            for (k, &score) in costs.iter().enumerate() {
                if score <= best {
                    continue;
                }
                let dist = k.abs_diff(s);
                let tax = if k == QUIET || s == QUIET {
                    1.06
                } else {
                    2.20 + 0.102 * (dist.min(14) as f32) + if dist >= 11 { 0.85 } else { 0. }
                };
                if score - tax > best {
                    best = score - tax;
                    prev = k
                }
            }
            history[i][s] = prev as u8;
            *v = best + local[s];
        }
        let max = next.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        costs = next.map(|x| x - max);
    }
    let mut state = costs.iter().position(|&x| x == 0.).unwrap_or(QUIET);
    let mut path = vec![QUIET; fr.len()];
    for i in (0..path.len()).rev() {
        path[i] = state;
        state = history[i][state] as usize;
    }
    path
}

// Local RMS with a short window distinguishes an interruption from vibrato.
// Require stable energy on both sides, a downslope and a subsequent attack.
fn cuts(fr: &[Frame], a: usize, b: usize) -> Vec<usize> {
    if b - a < 14 {
        return vec![];
    }
    let mut options = Vec::new();
    for i in a + 6..b - 6 {
        let e = |k: usize| fr[k].energy;
        if e(i) > e(i - 1) || e(i) >= e(i + 1) {
            continue;
        }
        let mean = |k: usize| (e(k) + e(k + 1) + e(k + 2)) / 3.;
        let before = mean(i - 6).max(mean(i - 5));
        let after = mean(i + 3).max(mean(i + 4));
        if e(i) > 0.52 * before.min(after) || before.min(after) < 1e-7 {
            continue;
        }
        let mut t = i + 1;
        for j in i + 2..=i + 4 {
            if e(j) - e(j - 1) > e(t) - e(t - 1) {
                t = j;
            }
        }
        if e(t) - e(t - 1) < 0.18 * after || e(i + 4) < 0.45 * after {
            continue;
        }
        let strength = 1. - e(i) / before.min(after);
        options.push((strength, t));
    }
    options.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut times = Vec::<usize>::new();
    for (_, t) in options {
        if t >= a + 7 && t + 6 <= b && times.iter().all(|&x| x.abs_diff(t) >= 8) {
            times.push(t)
        }
    }
    times.sort_unstable();
    times
}

pub fn track(audio: &[f32], seed: &[Event]) -> Vec<Event> {
    if audio.is_empty() {
        return vec![];
    }
    let fr = frames(audio);
    let scale = dsp::quantile(&fr.iter().map(|f| f.energy).collect::<Vec<_>>(), 0.85).max(1e-5);
    let mut path = trace(&fr, seed, scale);
    let mut a = 0;
    while a < path.len() {
        let mut b = a + 1;
        while b < path.len() && path[b] == path[a] {
            b += 1
        }
        if a > 0
            && b < path.len()
            && path[a] == QUIET
            && b - a <= 4
            && path[a - 1] == path[b]
            && fr[a..b].iter().all(|x| x.energy > 0.032 * scale)
        {
            let saved = path[a - 1];
            path[a..b].fill(saved);
        }
        a = b;
    }
    let mut events: Vec<Event> = Vec::new();
    a = 0;
    while a < path.len() {
        let mut b = a + 1;
        while b < path.len() && path[b] == path[a] {
            b += 1;
        }
        if path[a] != QUIET && b - a >= 5 {
            let pitch = (path[a] + LOW) as u8;
            let mut left = a;
            for right in cuts(&fr, a, b).into_iter().chain([b]) {
                let mut mass = 0.;
                for frame in &fr[left..right] {
                    if (frame.pitch - pitch as f32).abs() < 0.78 {
                        mass += frame.clarity.min(1.);
                    }
                }
                let confidence = mass / (right - left) as f32;
                if confidence >= 0.21 {
                    events.push(Event {
                        start: left as f64 * 0.01,
                        stop: (right as f64 * 0.01).min(audio.len() as f64 / 12000.),
                        pitch,
                        confidence,
                    });
                }
                left = right;
            }
        }
        a = b;
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pulses(f: f32, gap: usize) -> Vec<f32> {
        (0..12000)
            .map(|k| {
                if k >= 6000 - gap && k < 6000 {
                    0.
                } else {
                    let x = std::f32::consts::TAU * f * k as f32 / 12000.;
                    0.3 * (2. * x).sin() + 0.22 * (3. * x).sin() + 0.15 * (4. * x).sin()
                }
            })
            .collect()
    }
    #[test]
    fn no_voice() {
        assert!(track(&vec![0.; 24000], &[]).is_empty());
    }
    #[test]
    fn missing_fundamental() {
        let n = track(&pulses(220., 0), &[]);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].pitch, 57);
    }
    #[test]
    fn reattack() {
        let n = track(&pulses(220., 360), &[]);
        assert_eq!(n.len(), 2);
        assert!((n[1].start - 0.5).abs() < 0.03);
    }
}
