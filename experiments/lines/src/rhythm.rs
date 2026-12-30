//! Offline percussion and bass estimates. Codex Desktop GPT-6 (gpt-6), 30 Dec 2026 SGT.
//! Standalone experiment. N0TATION docs/architecture.md sections Input and Analysis
//! define sample zero as the common clock. No reference transcription is used.
use rustfft::{FftPlanner, num_complex::Complex32};
use serde_json::{Value, json};
use std::f64::consts::TAU;

#[derive(Clone, Copy)]
struct Note {
    start: f64,
    end: f64,
    pitch: u8,
}
fn events(notes: &[Note]) -> Vec<Value> {
    notes
        .iter()
        .map(|n| json!({"start":n.start,"pitch":n.pitch,"end":n.end}))
        .collect()
}
fn percentile(xs: &[f32], p: f32) -> f32 {
    if xs.is_empty() {
        return 0.;
    }
    let mut v = xs.to_vec();
    let k = ((v.len() - 1) as f32 * p).round() as usize;
    *v.select_nth_unstable_by(k, f32::total_cmp).1
}
fn avg(x: &[f32], factor: usize) -> Vec<f32> {
    x.chunks(factor)
        .map(|z| z.iter().sum::<f32>() / z.len() as f32)
        .collect()
}

// Short-time spectral flux, separately measured in low, body, crack and air bands.
// Determine local attacks before assigning classes. Concurrent hits are permitted.
fn percussion(input: &[f32], rate: u32) -> (Vec<Note>, Vec<(f64, f64)>) {
    const N: usize = 512;
    let factor = (rate as usize / 16000).max(1);
    let fs = rate as f64 / factor as f64;
    let pcm = avg(input, factor);
    let hop = (fs / 200.).round() as usize;
    let dt = hop as f64 / fs;
    let duration = input.len() as f64 / rate as f64;
    let fft = FftPlanner::<f32>::new().plan_fft_forward(N);
    let mut tmp = vec![Complex32::default(); fft.get_inplace_scratch_len()];
    let mut buf = [Complex32::default(); N];
    let window: [f32; N] =
        std::array::from_fn(|i| (0.5 - 0.5 * (TAU * i as f64 / (N - 1) as f64).cos()) as f32);
    let band: Vec<usize> = (0..N / 2)
        .map(|i| {
            let hz = i as f64 * fs / N as f64;
            if hz < 145. {
                0
            } else if hz < 390. {
                1
            } else if hz < 3700. {
                2
            } else {
                3
            }
        })
        .collect();
    let mut prev = [0f32; N / 2];
    let mut flux = Vec::new();
    let mut energy = Vec::new();
    for center in (0..pcm.len()).step_by(hop) {
        for (j, c) in buf.iter_mut().enumerate() {
            let x = pcm
                .get((center + j).wrapping_sub(N / 2))
                .copied()
                .unwrap_or(0.);
            *c = Complex32::new(x * window[j], 0.);
        }
        fft.process_with_scratch(&mut buf, &mut tmp);
        let (mut e, mut f) = ([0f32; 4], [0f32; 4]);
        for k in 1..N / 2 {
            let a = buf[k].norm();
            e[band[k]] += a * a;
            let change = (a - prev[k]).max(0.);
            f[band[k]] += change * change;
            prev[k] = a;
        }
        energy.push(e.map(f32::sqrt));
        flux.push(f.map(f32::sqrt));
    }
    let len = flux.len();
    let mut notes = Vec::new();
    let mut accents = Vec::new();
    // A sparse stem may contain very few attacks. Retain a fraction of peak as a floor.
    for (channel, key, hold, refractory, weight) in [
        (0usize, 36u8, 0.095, 0.085, 1.),
        (2, 38, 0.10, 0.085, 0.92),
        (3, 42, 0.055, 0.052, 0.32),
    ] {
        let curve: Vec<_> = (0..len)
            .map(|i| {
                let value =
                    |j: usize| flux[j][channel] + if key == 38 { 0.32 * flux[j][1] } else { 0. };
                value(i) + 0.7 * value(i.saturating_sub(1)) + 0.3 * value(i.saturating_sub(2))
            })
            .collect();
        let level = percentile(&curve, 0.975).max(curve.iter().copied().fold(0f32, f32::max) * 0.1);
        if level < 1e-5 {
            continue;
        }
        let mut last = -1.;
        for i in 0..len {
            let a = curve[i];
            if a < level * 0.25
                || curve[i.saturating_sub(3)..i].iter().any(|&v| v >= a)
                || curve[i + 1..len.min(i + 4)].iter().any(|&v| v > a)
            {
                continue;
            }
            let context = &curve[i.saturating_sub(24)..len.min(i + 25)];
            if a < 2.2 * context.iter().sum::<f32>() / context.len() as f32 + level * 0.08 {
                continue;
            }
            let mut e = [0f32; 4];
            for frame in &energy[i..len.min(i + 7)] {
                for k in 0..4 {
                    e[k] = e[k].max(frame[k]);
                }
            }
            let [low, body, mid, hi] = e;
            let pass = match key {
                36 => low > 0.52 * body && low > 0.17 * (mid + hi),
                38 => mid + 0.5 * body > 0.20 * low && mid > 0.24 * hi && mid > 0.15 * body,
                _ => hi > 1.65 * mid && hi > 0.025 * low && hi > 1.10 * body,
            };
            let t = i as f64 * dt;
            if !pass || t - last < refractory || t >= duration {
                continue;
            }
            last = t;
            notes.push(Note {
                start: t,
                end: (t + hold).min(duration),
                pitch: key,
            });
            accents.push((t, weight * ((a / level).clamp(0.05, 3.0) as f64).sqrt()));
        }
    }
    notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
    (notes, accents)
}

// Evaluate phase coherence across the entire song to resolve fractional tempo.
// The mix estimate is a weak preference for choosing a metrical level only.
fn clock(accents: &[(f64, f64)], duration: f64, prior: f64) -> (f64, f64, Vec<f64>) {
    let prior = if (35.0..=260.).contains(&prior) {
        prior
    } else {
        120.
    };
    if accents.len() < 4 || duration < 1. {
        return (prior, 0., Vec::new());
    }
    const B: usize = 48;
    let basis: [(f64, f64); B] = std::array::from_fn(|i| (TAU * i as f64 / B as f64).sin_cos());
    let weight = accents.iter().map(|x| x.1).sum::<f64>().max(1e-6);
    let quality = |tempo: f64| {
        let mut bins = [0.; B];
        for &(t, w) in accents {
            let x = t * (tempo / 60.) * B as f64;
            let j = x as usize % B;
            let f = x.fract();
            bins[j] += w * (1. - f);
            bins[(j + 1) % B] += w * f;
        }
        let strength = |mult: usize| {
            let (mut x, mut y) = (0., 0.);
            for (i, &v) in bins.iter().enumerate() {
                let (s, c) = basis[i * mult % B];
                x += v * c;
                y += v * s;
            }
            x.hypot(y) / weight
        };
        let close = |p: f64, width: f64| (-0.5 * ((tempo / p).log2() / width).powi(2)).exp();
        let score = (strength(1) + 0.48 * strength(2) + 0.18 * strength(4))
            * (0.76 + 0.16 * close(prior, 0.20) + 0.08 * close(116., 0.65));
        (score, bins)
    };
    let mut best = (0., prior, [0.; B]);
    let step = (4. / duration).clamp(0.008, 0.25);
    let mut t = 55.;
    while t <= 210. {
        let (s, b) = quality(t);
        if s > best.0 {
            best = (s, t, b);
        }
        t += step;
    }
    let center = best.1;
    for i in -12..=12 {
        t = center + i as f64 * step / 12.;
        let (s, b) = quality(t);
        if s > best.0 {
            best = (s, t, b);
        }
    }
    let period = 60. / best.1;
    let bins = &best.2;
    let mut peak = 0.;
    let mut fraction = 0.;
    for i in 0..B {
        let (mut mass, mut shift) = (0., 0.);
        for j in -5i32..=5 {
            let v = bins[(i as i32 + j).rem_euclid(B as i32) as usize]
                * (-0.125 * f64::from(j * j)).exp();
            mass += v;
            shift += v * f64::from(j);
        }
        if mass > peak {
            peak = mass;
            fraction = ((i as f64 + shift / mass) / B as f64).rem_euclid(1.);
        }
    }
    let phase = if fraction > 0.985 {
        0.
    } else {
        fraction * period
    };
    let beats = (0..)
        .map(|j| phase + j as f64 * period)
        .take_while(|&t| t < duration)
        .collect();
    (best.1, phase, beats)
}

// Monophonic bass. Low-pass by a short averaging cascade before decimation.
// Normalized correlation with parabolic lag refinement. Prefer the first strong
// local peak to reduce subharmonic errors. 10 ms frame spacing, centered windows.
fn low_line(input: &[f32], rate: u32) -> Vec<Note> {
    let div = (rate as usize / 2000).max(1);
    let fs = rate as f64 / div as f64;
    let mut x = avg(input, div);
    let mut dc = 0.;
    let a = (1. - (-TAU * 19. / fs).exp()) as f32;
    for y in &mut x {
        dc += a * (*y - dc);
        *y -= dc;
    }
    for _ in 0..2 {
        let mut prev = 0.;
        for y in &mut x {
            let s = *y;
            *y = 0.5 * (*y + prev);
            prev = s;
        }
    }
    let hop = (0.010 * fs).round() as usize;
    let dt = hop as f64 / fs;
    let rms: Vec<f32> = (0..x.len())
        .step_by(hop)
        .map(|i| {
            let w = &x[i.saturating_sub(2 * hop)..x.len().min(i + 2 * hop)];
            (w.iter().map(|y| y * y).sum::<f32>() / w.len() as f32).sqrt()
        })
        .collect();
    let gate = (percentile(&rms, 0.93) * 0.055).max(1e-5);
    let minlag = (fs / 190.).floor() as usize;
    let maxlag = (fs / 29.).ceil() as usize;
    let mut freqs = vec![0i16; rms.len()];
    let mut corr = vec![0.; maxlag + 2];
    for (i, &energy) in rms.iter().enumerate() {
        if energy < gate {
            continue;
        }
        let at = i * hop;
        let w = &x[at.saturating_sub(5 * hop)..x.len().min(at + 5 * hop)];
        if w.len() < maxlag + hop {
            continue;
        }
        for (lag, val) in corr.iter_mut().enumerate().skip(minlag - 1) {
            let (mut cross, mut power) = (0f32, 0f32);
            for (&a, &b) in w.iter().zip(&w[lag..]) {
                cross += a * b;
                power += a * a + b * b;
            }
            *val = 2. * cross / power.max(1e-16);
        }
        let high = corr[minlag..=maxlag].iter().copied().fold(0., f32::max);
        for k in minlag..=maxlag {
            let (l, c, r) = (corr[k - 1], corr[k], corr[k + 1]);
            if c < (high * 0.93).max(0.58) || c <= l || c < r {
                continue;
            }
            let offset = 0.5 * ((l - r) / (l + r - 2. * c).min(-1e-7)).clamp(-1., 1.);
            let hz = fs / (k as f64 + offset as f64);
            let midi = (69. + 12. * (hz / 440.).log2()).round() as i16;
            if (22..=54).contains(&midi) {
                freqs[i] = midi;
            }
            break;
        }
    }
    let mut path = freqs.clone();
    for i in 2..freqs.len().saturating_sub(2) {
        let mut w = [0i16; 5];
        w.copy_from_slice(&freqs[i - 2..=i + 2]);
        w.sort_unstable();
        path[i] = w[2];
    }
    let mut out = Vec::new();
    let mut i = 0;
    let duration = input.len() as f64 / rate as f64;
    while i < path.len() {
        let note = path[i];
        let mut j = i + 1;
        while j < path.len() && path[j] == note {
            j += 1;
        }
        if note > 0 && j - i >= 7 {
            let mut start = i;
            for k in (i + 10)..j.saturating_sub(7) {
                if k - start < 12 {
                    continue;
                }
                let low = rms[k - 6..k].iter().copied().fold(f32::INFINITY, f32::min);
                if rms[k] > low * 2.25 && rms[k] > gate * 2. && rms[k] > rms[k - 1] * 1.18 {
                    out.push(Note {
                        start: start as f64 * dt,
                        end: k as f64 * dt,
                        pitch: note as u8,
                    });
                    start = k;
                }
            }
            out.push(Note {
                start: start as f64 * dt,
                end: (j as f64 * dt).min(duration),
                pitch: note as u8,
            });
        }
        i = j;
    }
    out
}

/// Approximate events from sample-aligned, already isolated mono stems.
/// Beats are one constant extrapolated pulse, with phase_s measured from sample zero.
/// No reliable pulse from very sparse inputs returns an empty beat list.
pub fn analyze(drums: &[f32], bass: &[f32], rate: u32, mix_bpm: f64) -> Value {
    if !(8000..=192000).contains(&rate) || drums.iter().chain(bass).any(|v| !v.is_finite()) {
        return json!({"bpm":0.0,"phase_s":0.0,"beats":[],"drums":[],"bass":[]});
    }
    let (percs, accents) = percussion(drums, rate);
    let (bpm, phase, beats) = clock(&accents, drums.len() as f64 / rate as f64, mix_bpm);
    let bass_notes = low_line(bass, rate);
    json!({"bpm":bpm,"phase_s":phase,"beats":beats,"drums":events(&percs),"bass":events(&bass_notes)})
}
