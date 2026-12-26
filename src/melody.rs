//! Full-mix contour tracking. A state is one possible foreground pitch or a rest.
//! Magnitudes are always computed from the recording, never from a score.
//! Codex Desktop GPT-6 (gpt-6).
use crate::dsp::{RATE, quantile};
use rayon::prelude::*;
use rustfft::{FftPlanner, num_complex::Complex32};
const HOP: usize = 120;
const WINDOW: usize = 1024;
const FFT: usize = 2048;
const LOW: usize = 43;
const HIGH: usize = 104;
const REST: usize = HIGH - LOW + 1;
const STATES: usize = REST + 1;
#[derive(Clone, Debug, serde::Serialize)]
pub struct Event {
    pub start: f64,
    pub stop: f64,
    pub pitch: u8,
    pub confidence: f32,
}
pub struct Analysis {
    pub notes: Vec<Event>,
    pub onset: Vec<f32>,
    pub tuning: f32,
}
struct Frame {
    amp: [f32; 128],
    centre: [f32; 128],
    flux: f32,
    level: f32,
}
fn spectra(signal: &[f32], side: Option<&[f32]>) -> (Vec<Frame>, f32) {
    // Partition into fixed contiguous chunks. Each chunk computes one
    // additional frame of context so onset strength is continuous.
    let fft = FftPlanner::new().plan_fft_forward(FFT);
    let window: Vec<f32> = (0..WINDOW)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (WINDOW - 1) as f32).cos())
        .collect();
    let count = signal.len().div_ceil(HOP);
    let chunks: Vec<_> = (0..count.div_ceil(64))
        .into_par_iter()
        .map(|idx| {
            let mut prev = [0f32; FFT / 2];
            let mut side_mag = [0f32; FFT / 2];
            let mut mags = [0f32; FFT / 2];
            let mut work = vec![Complex32::default(); FFT];
            let mut scratch = vec![Complex32::default(); fft.get_inplace_scratch_len()];
            let mut rows = Vec::with_capacity(64);
            let (mut x, mut y) = (0f32, 0f32);
            let first = idx * 64;
            for i in first.saturating_sub(1)..count.min(first + 64) {
                if let Some(diff) = side {
                    work.fill(Complex32::default());
                    for (j, &gain) in window.iter().enumerate() {
                        let at = (i * HOP + j).wrapping_sub(WINDOW / 2);
                        work[j].re = diff.get(at).copied().unwrap_or(0.) * gain;
                    }
                    fft.process_with_scratch(&mut work, &mut scratch);
                    for (v, z) in side_mag.iter_mut().zip(&work) {
                        *v = z.norm_sqr();
                    }
                }
                work.fill(Complex32::default());
                for (j, &gain) in window.iter().enumerate() {
                    let at = (i * HOP + j).wrapping_sub(WINDOW / 2);
                    work[j].re = signal.get(at).copied().unwrap_or(0.) * gain;
                }
                fft.process_with_scratch(&mut work, &mut scratch);
                let mut flux = 0f32;
                let mut level = 0f32;
                for k in 9..FFT / 2 {
                    let amplitude = work[k].norm_sqr().sqrt();
                    level = level.max(amplitude);
                    mags[k] = amplitude;
                    let root = amplitude.sqrt();
                    flux += (root - prev[k]).max(0.);
                    prev[k] = root;
                }
                if i < first {
                    continue;
                }
                let mut peaks = Vec::new();
                for k in 10..FFT / 2 - 1 {
                    let (l, m, r) = (mags[k - 1], mags[k], mags[k + 1]);
                    if m <= l || m < r || m < level * 0.015 {
                        continue;
                    }
                    let delta = 0.5 * (l - r) / ((l - m) + (r - m));
                    let hz = (k as f32 + delta) * RATE as f32 / FFT as f32;
                    let pitch = 69. + 12. * (hz / 440.).log2();
                    if (165.0..=2200.0).contains(&hz) {
                        let (s, c) = (pitch * std::f32::consts::TAU).sin_cos();
                        x += c * m;
                        y += s * m;
                    }
                    // Penalise side-dominant peaks only in the vocal tracker.
                    let center = m * m / (m * m + 2. * side_mag[k] + 1e-14);
                    peaks.push((pitch, m, center));
                }
                rows.push((peaks, flux, level));
            }
            (rows, x, y)
        })
        .collect();
    let x = chunks.iter().map(|c| c.1).sum::<f32>();
    let y = chunks.iter().map(|c| c.2).sum::<f32>();
    let frames = chunks.into_iter().flat_map(|c| c.0);
    let tuning = y.atan2(x) / std::f32::consts::TAU;
    let frames = frames
        .map(|(peaks, flux, level)| {
            let mut amp = [0f32; 128];
            let mut centre = [0f32; 128];
            for (p, a, ratio) in peaks {
                let p = p - tuning;
                let idx = p.round() as usize;
                if idx < 128 {
                    let evidence = a * (1. - 0.7 * (p - p.round()).abs());
                    amp[idx] = amp[idx].max(evidence);
                    centre[idx] = centre[idx].max(evidence * (0.16 + 0.84 * ratio));
                }
            }
            Frame {
                amp,
                centre,
                flux,
                level,
            }
        })
        .collect();
    (frames, tuning)
}

// Harmonic support, octave-shadow suppression, and local contrast against
// sustained backing. Soft register weighting still allows low solo lines.
fn evidence(frames: &[Frame], treble: bool) -> Vec<[f32; STATES]> {
    let loud = quantile(&frames.iter().map(|f| f.level).collect::<Vec<_>>(), 0.85).max(1e-6);
    let mut background = [0f32; 128];
    let mut rows = Vec::new();
    for f in frames {
        let mut row = [0.; STATES];
        let mut best = 0f32;
        for p in LOW..=HIGH {
            let a = f.amp[p];
            if a == 0. {
                continue;
            }
            let harmonic = |k: usize| f.amp.get(p + k).copied().unwrap_or_default().min(a * 1.5);
            let support = 0.51 * harmonic(12)
                + 0.34 * harmonic(19)
                + 0.22 * harmonic(24)
                + 0.16 * harmonic(28);
            let shadow = 0.42 * f.amp[p - 12].min(a) + 0.27 * f.amp[p - 19].min(a);
            let balance = (2.0f32).powf((p as f32 - 68.).clamp(-18., 20.) / 23.);
            let attack = 1. + 0.23 * (1. - background[p] / a).clamp(0., 1.);
            // On bright arrangements the strongest line is often a sustained
            // accompaniment. Prefer moving upper partial families, limiting
            // the tilt so that isolated high overtones do not dominate.
            let z = if treble {
                let tilt = 2.0f32.powf((p as f32 - 72.).clamp(-24., 16.) / 12.);
                let novelty = a / (a + 1.5 * background[p] + 1e-8);
                (a + support - shadow) * tilt * (0.45 + novelty) * attack
            } else {
                (a + support - shadow) * balance * attack
            };
            row[p - LOW] = z;
            best = best.max(z);
        }
        for (b, &a) in background.iter_mut().zip(&f.amp) {
            *b += 0.035 * (a - *b)
        }
        let denom = best.max(loud * 0.035);
        for v in &mut row[..REST] {
            *v = if treble {
                (*v / denom).powf(0.8)
            } else {
                (*v / denom).sqrt()
            };
        }
        row[REST] = if best < loud * 0.006 {
            1.5
        } else {
            (0.07 * f.level / denom).clamp(0.19, 1.12)
        };
        rows.push(row);
    }
    rows
}

// Ignore sub-bass fundamentals and high percussion in vocal mode.
// The harmonic stack still has access to the full spectrum.
const VOCAL_LOW: usize = 52;
const VOCAL_HIGH: usize = 84;
fn voice_rows(frames: &[Frame], treble: bool) -> Vec<[f32; STATES]> {
    let loud = quantile(&frames.iter().map(|f| f.level).collect::<Vec<_>>(), 0.85).max(1e-6);
    let mut rows = Vec::with_capacity(frames.len());
    let mut bed = [0f32; 128];
    for frame in frames {
        let mut row = [0.; STATES];
        let mut best = 0f32;
        let a = &frame.centre;
        for p in VOCAL_LOW..=VOCAL_HIGH {
            // Evaluate both even and odd overtones. A strong isolated
            // overtone with a lower harmonic parent receives less credit.
            let f = a[p];
            let h2 = a[p + 12];
            let h3 = a[p + 19];
            let h4 = a[p + 24];
            let h5 = a[p + 28];
            let support = 0.58 * h2 + 0.45 * h3 + 0.25 * h4 + 0.17 * h5;
            let source =
                f + 0.36 * f.min(h2) + 0.36 * f.min(h3) + support.min(f * 1.8 + 0.9 * h2.min(h3));
            let shadow = 0.65 * a[p - 12].min(f) + 0.38 * a[p - 19].min(f);
            let centre = if treble { 69.0 } else { 64.0 };
            let register = 1. / (1. + ((p as f32 - centre) / 10.).powi(2));
            let novelty = 0.55 + 0.65 * f / (f + bed[p] + 1e-8);
            // A singer often has several resolvable upper partials even
            // when a competing instrument has a louder fundamental.
            let stack = (h2.min(f) + h3.min(f) + h4.min(f) + h5.min(f)) / (f + 0.015 * loud);
            let value = (source - shadow).max(0.) * register * novelty * (1. + 0.58 * stack);
            row[p - LOW] = value;
            best = best.max(value);
            bed[p] += 0.017 * (f - bed[p]);
        }
        let scale = best.max(loud * 0.033);
        for v in &mut row[..REST] {
            *v = (*v / scale).sqrt();
        }
        row[REST] = if best < loud * 0.008 {
            1.35
        } else {
            (0.20 * frame.level / scale).clamp(0.32, 1.18)
        };
        rows.push(row);
    }
    rows
}

fn smooth_gaps(notes: &mut Vec<Event>) {
    // Reconnect a pitch interrupted by a short detector dropout, while
    // preserving deliberate back-to-back attacks at exactly the same time.
    let mut clean: Vec<Event> = Vec::with_capacity(notes.len());
    for e in notes.drain(..) {
        if let Some(prev) = clean.last_mut() {
            let gap = e.start - prev.stop;
            if prev.pitch == e.pitch && gap > 1e-6 && gap < 0.09 {
                prev.stop = e.stop;
                prev.confidence = prev.confidence.max(e.confidence);
                continue;
            }
        }
        clean.push(e);
    }
    *notes = clean;
}

fn track(rows: &[[f32; STATES]], onsets: &[f32], vocal: bool) -> Vec<usize> {
    let mut costs = [0f32; STATES];
    let mut back = vec![[0u8; STATES]; rows.len()];
    let mut last_pitch = REST;
    let mut gap = 0usize;
    for (i, row) in rows.iter().enumerate() {
        let mut next = [f32::NEG_INFINITY; STATES];
        let strength = onsets[i.saturating_sub(3)..(i + 2).min(rows.len())]
            .iter()
            .copied()
            .fold(0f32, f32::max);
        for (to, &weight) in row.iter().enumerate() {
            if weight == 0.
                && to != REST
                && (!vocal || !(VOCAL_LOW..=VOCAL_HIGH).contains(&(to + LOW)))
            {
                continue;
            }
            for (from, &cost) in costs.iter().enumerate() {
                let jump = to.abs_diff(from);
                let toll = if jump == 0 {
                    0.
                } else if vocal && from == REST && last_pitch != REST && gap < 24 {
                    // Passing through one unvoiced frame must not be a
                    // shortcut around the octave penalty. A new phrase
                    // after a rest is free to start in another register.
                    let d = to.abs_diff(last_pitch) as f32;
                    3.15 + (1. - gap as f32 / 24.) * 0.036 * d * d
                } else if to == REST || from == REST {
                    if vocal { 3.15 } else { 1.85 }
                } else if vocal {
                    let d = jump as f32;
                    2.8 * (1. - 0.36 * strength.min(1.)) + 0.24 * d + 0.029 * d * d
                } else {
                    (2.25 + 0.095 * jump as f32) * (1. - 0.44 * strength.min(1.))
                };
                let v = cost - toll + weight;
                if v > next[to] {
                    next[to] = v;
                    back[i][to] = from as u8;
                }
            }
        }
        let parent = back[i][REST] as usize;
        if parent != REST {
            last_pitch = parent;
            gap = 0;
        }
        gap += 1;
        let top = next.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        costs = next.map(|v| v - top);
    }
    let mut p = costs.iter().position(|&x| x == 0.).unwrap_or(REST);
    let mut path = vec![0; rows.len()];
    for i in (0..rows.len()).rev() {
        path[i] = p;
        p = back[i][p] as usize;
    }
    path
}
pub fn extract(
    signal: &[f32],
    side: Option<&[f32]>,
    duration: f64,
    treble: bool,
    vocal: bool,
) -> (Analysis, Vec<[f32; 128]>) {
    let (frames, tuning) = spectra(signal, side);
    let rows = if vocal {
        voice_rows(&frames, treble)
    } else {
        evidence(&frames, treble)
    };
    let onset: Vec<f32> = frames.iter().map(|f| f.flux).collect();
    let scale = quantile(&onset, 0.94).max(1e-6);
    let onset: Vec<f32> = onset.iter().map(|&f| f / scale).collect();
    let path = track(&rows, &onset, vocal);
    let mut notes = Vec::new();
    let mut i = 0;
    while i < path.len() {
        let state = path[i];
        let mut j = i + 1;
        while j < path.len() && path[j] == state {
            j += 1;
        }
        if state != REST {
            let pitch = (state + LOW) as u8;
            let mut start = i;
            for t in (i + 6)..j.saturating_sub(5) {
                let peak = onset[t] > 0.7 && onset[t - 2..=t + 2].iter().all(|&f| f <= onset[t]);
                if !peak || t - start < if vocal { 11 } else { 8 } || (vocal && j - t < 9) {
                    continue;
                }
                let a = |k: usize| frames[k].amp[pitch as usize];
                let low = (t - 5..t).map(a).fold(f32::INFINITY, f32::min);
                if a(t + 2) > 2.1 * low && a(t + 2) > frames[t + 2].level * 0.18 {
                    notes.push(Event {
                        start: start as f64 / 100.,
                        stop: t as f64 / 100.,
                        pitch,
                        confidence: rows[(start + t) / 2][state],
                    });
                    start = t;
                }
            }
            // Keep a short clipped terminal event. Suppress isolated interior flicker.
            if j - start >= if vocal { 9 } else { 4 } || j == path.len() {
                notes.push(Event {
                    start: start as f64 / 100.,
                    stop: (j as f64 / 100.).min(duration),
                    pitch,
                    confidence: rows[start..j].iter().map(|r| r[state]).sum::<f32>()
                        / (j - start) as f32,
                });
            }
        }
        i = j;
    }
    if vocal {
        smooth_gaps(&mut notes);
    }
    (
        Analysis {
            notes,
            onset,
            tuning,
        },
        frames.into_iter().map(|f| f.amp).collect(),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn silence_has_no_foreground() {
        let (frames, _) = spectra(&vec![0.; RATE as usize], None);
        assert!(
            track(&evidence(&frames, false), &vec![0.; frames.len()], false)
                .iter()
                .all(|&p| p == REST)
        );
    }
    #[test]
    fn harmonic_stack_tracks_fundamental() {
        let s: Vec<f32> = (0..RATE)
            .map(|t| {
                let x = t as f32 * std::f32::consts::TAU * 440. / RATE as f32;
                x.sin() + 0.6 * (x * 2.).sin()
            })
            .collect();
        let (frames, _) = spectra(&s, None);
        for treble in [false, true] {
            let path = track(&evidence(&frames, treble), &vec![0.; frames.len()], false);
            assert!(path.iter().filter(|&&p| p + LOW == 69).count() > 90);
        }
    }
}
