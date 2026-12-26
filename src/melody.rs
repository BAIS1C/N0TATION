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
    salience: [f32; STATES],
    flux: f32,
    level: f32,
}
fn spectra(signal: &[f32], side: Option<&[f32]>, vocal: bool) -> (Vec<Frame>, f32) {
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
    let tuning = y.atan2(x) / std::f32::consts::TAU;
    let frames = chunks
        .into_par_iter()
        .flat_map_iter(|c| c.0)
        .map(|(peaks, flux, level)| {
            let mut amp = [0f32; 128];
            let salience = if vocal {
                comb(&peaks, tuning)
            } else {
                [0.; STATES]
            };
            for (p, a, _) in peaks {
                let p = p - tuning;
                let idx = p.round() as usize;
                if idx < 128 {
                    let evidence = a * (1. - 0.7 * (p - p.round()).abs());
                    amp[idx] = amp[idx].max(evidence);
                }
            }
            Frame {
                amp,
                salience,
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

// Resolve harmonic spacing before rounding any pitch to the score grid.
// A missing fundamental can still be supported by the second and third
// partials. An isolated second harmonic cannot make that decision.
const VOCAL_LOW: usize = 43;
const VOCAL_HIGH: usize = 88;
const SUB: usize = 6;
const PARTIALS: usize = 10;

fn comb(peaks: &[(f32, f32, f32)], tuning: f32) -> [f32; STATES] {
    let mut bins = [0f32; 128 * SUB + 16];
    for &(p, amplitude, centre) in peaks {
        let x = (p - tuning) * SUB as f32;
        let centre_gain = 0.10 + 0.90 * centre * centre;
        let height = (amplitude * centre_gain).sqrt();
        let k = x.round() as usize;
        if k < 3 || k + 3 >= bins.len() {
            continue;
        }
        for (i, v) in bins[k - 3..=k + 3].iter_mut().enumerate() {
            let d = (k + i - 3) as f32 - x;
            *v = v.max(height * (1. - 0.108 * d * d).max(0.));
        }
    }
    // Round the exact frequency ratios 1:2:...:10 to sixths of a semitone.
    let offsets: [usize; PARTIALS] = [0, 72, 114, 144, 167, 186, 202, 216, 228, 239];
    let mut output = [0f32; STATES];
    for p in VOCAL_LOW..=VOCAL_HIGH {
        for b in p * SUB - 3..=p * SUB + 3 {
            let h = offsets.map(|d| bins[b + d]);
            let [
                f,
                second,
                third,
                fourth,
                fifth,
                sixth,
                seventh,
                eighth,
                ninth,
                tenth,
            ] = h;
            let anchor = f.max(second.min(third));
            if anchor == 0. {
                continue;
            }
            // Require neighbouring partials at the same fractional tuning.
            // This limits matches from alternating harmonics of a higher note.
            let mut paired = 0.;
            for (i, w) in [1.0, 1.0, 0.85, 0.75, 0.65, 0.55, 0.5, 0.45, 0.4]
                .iter()
                .enumerate()
            {
                paired += w * h[i].min(h[i + 1]);
            }
            let odds = third + 0.85 * fifth + 0.7 * seventh + 0.5 * ninth;
            let evens = second + 0.85 * fourth + 0.7 * sixth + 0.6 * eighth + 0.5 * tenth;
            let family = (odds + f).min(evens);
            let consensus = 0.55 * f + 0.38 * second.min(third) + 1.1 * family + paired;
            let distance = b.abs_diff(p * SUB) as f32;
            let val = consensus
                * (0.52 + 0.48 * anchor / (anchor + 0.45 * consensus))
                * (1. - 0.036 * distance * distance);
            output[p - LOW] = output[p - LOW].max(val);
        }
    }
    output
}
// Estimate persistent tonal interference using neighbouring 250 ms blocks.
// A held solo note should survive. Require independent pitch movement
// before subtracting the part of the spectrum present across the window.
fn persistent(frames: &[Frame], loud: f32) -> Vec<[f32; STATES]> {
    const WINDOW_BLOCKS: usize = 25;
    let blocks: Vec<_> = frames
        .chunks(25)
        .map(|fs| {
            let mut avg = [0f32; STATES];
            for f in fs {
                for (x, &s) in avg.iter_mut().zip(f.salience.iter()) {
                    *x += s / fs.len() as f32;
                }
            }
            avg
        })
        .collect();
    (0..blocks.len())
        .map(|i| {
            let start = i
                .saturating_sub(WINDOW_BLOCKS / 2)
                .min(blocks.len().saturating_sub(WINDOW_BLOCKS));
            let window = &blocks[start..blocks.len().min(start + WINDOW_BLOCKS)];
            let mut floor = [0f32; STATES];
            let mut moving = 0;
            for k in 0..=VOCAL_HIGH - LOW {
                let mut values = [0f32; WINDOW_BLOCKS];
                for (b, out) in window.iter().zip(&mut values) {
                    *out = b[k];
                }
                let v = &mut values[..window.len()];
                v.sort_unstable_by(f32::total_cmp);
                let low = v[window.len() / 6];
                let high = v[window.len() * 9 / 10];
                if high > 2. * low + 0.24 * loud {
                    moving += 1;
                }
                floor[k] = if low > 0.12 * loud && low > 0.68 * v[window.len() * 3 / 5] {
                    low
                } else {
                    0.
                };
            }
            if moving < 2 || window.len() < 12 {
                floor.fill(0.);
            }
            floor
        })
        .collect()
}
fn voice_rows(frames: &[Frame], treble: bool) -> Vec<[f32; STATES]> {
    let loud = quantile(&frames.iter().map(|f| f.level).collect::<Vec<_>>(), 0.85)
        .max(1e-6)
        .sqrt();
    let mut rows = Vec::with_capacity(frames.len());
    let mut bed = [0f32; STATES];
    let floors = persistent(frames, loud);
    // A mix with strong harmonic families can include backing-only
    // passages. Let the unvoiced state compete when evidence falls back
    // to just one or two partials. A solo sinusoid needs no such gate.
    let richness: Vec<_> = frames
        .iter()
        .map(|f| f.salience.iter().copied().fold(0f32, f32::max) / f.level.sqrt().max(loud * 0.25))
        .collect();
    let gate = 0.42 * quantile(&richness, 0.85);
    for (i, frame) in frames.iter().enumerate() {
        let mut row = [0.; STATES];
        let mut best = 0f32;
        for p in VOCAL_LOW..=VOCAL_HIGH {
            let idx = p - LOW;
            let s = (frame.salience[idx] - 1.2 * floors[i / 25][idx]).max(0.);
            let centre = if treble { 70.0 } else { 64.0 };
            // A register preference should not silence an isolated high or
            // low voice, or override the spacing of a clear harmonic family.
            let register = (1. / (1. + ((p as f32 - centre) / 16.).powi(2))).max(0.68);
            let novelty = 0.42 + 0.80 * s / (s + 1.6 * bed[idx] + 1e-8);
            let value = s * register * novelty;
            row[idx] = value;
            best = best.max(value);
            bed[idx] += 0.011 * (s - bed[idx]);
        }
        let scale = best.max(loud * 0.16);
        for v in &mut row[..REST] {
            *v /= scale;
        }
        row[REST] = if best < loud * 0.035 {
            1.35
        } else {
            let rest = if floors[i / 25].iter().any(|&s| s > 0.27 * loud) {
                0.32
            } else {
                0.14
            };
            // Only use harmonic contrast as a rest cue in sparse frames.
            // Crowded spectra can mask the overtones of a real voice.
            let peaks = frame
                .amp
                .iter()
                .filter(|&&a| a > 0.04 * frame.level)
                .count();
            let sparse = ((12. - peaks as f32) / 6.).clamp(0., 1.);
            (rest * frame.level.sqrt() / scale)
                .max(sparse * gate / richness[i].max(0.01))
                .clamp(0.30, 1.35)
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
        // Cache the transition cost by interval. All incoming path
        // scores are <= 0, so a jump costing more than the deficit of
        // the current pitch cannot beat staying on that pitch.
        let pitches = if vocal { VOCAL_HIGH - LOW + 1 } else { REST };
        let mut tolls = [0f32; STATES];
        for (jump, toll) in tolls.iter_mut().enumerate().take(pitches).skip(1) {
            let d = jump as f32;
            *toll = if vocal {
                3.4 * (1. - 0.34 * strength.min(1.)) + 0.25 * d + 0.032 * d * d
            } else {
                (2.25 + 0.095 * d) * (1. - 0.44 * strength.min(1.))
            };
        }
        let rest_cost = if vocal { 3.15 } else { 1.85 };
        for to in 0..pitches {
            if !vocal && row[to] == 0. {
                continue;
            }
            let radius = tolls[..pitches]
                .partition_point(|&cost| cost <= -costs[to])
                .saturating_sub(1);
            for from in to.saturating_sub(radius)..=(to + radius).min(pitches - 1) {
                let v = costs[from] - tolls[to.abs_diff(from)] + row[to];
                if v > next[to] {
                    next[to] = v;
                    back[i][to] = from as u8;
                }
            }
            // A brief dropout cannot erase the cost of an octave jump.
            let toll = if vocal && last_pitch != REST && gap < 24 {
                let d = to.abs_diff(last_pitch) as f32;
                rest_cost + (1. - gap as f32 / 24.) * 0.055 * d * d
            } else {
                rest_cost
            };
            let v = costs[REST] - toll + row[to];
            if v > next[to] {
                next[to] = v;
                back[i][to] = REST as u8;
            }
        }
        for from in (0..pitches).chain(std::iter::once(REST)) {
            let toll = if from == REST { 0. } else { rest_cost };
            let v = costs[from] - toll + row[REST];
            if v > next[REST] {
                next[REST] = v;
                back[i][REST] = from as u8;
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
fn normalised_onset(frames: &[Frame]) -> Vec<f32> {
    let mut flux: Vec<f32> = frames.iter().map(|f| f.flux).collect();
    let scale = quantile(&flux, 0.94).max(1e-6);
    for f in &mut flux {
        *f /= scale;
    }
    flux
}

pub(crate) fn accompaniment(signal: &[f32]) -> (Vec<f32>, Vec<[f32; 128]>) {
    let (frames, _) = spectra(signal, None, false);
    (
        normalised_onset(&frames),
        frames.into_iter().map(|f| f.amp).collect(),
    )
}

pub fn extract(
    signal: &[f32],
    side: Option<&[f32]>,
    duration: f64,
    treble: bool,
    vocal: bool,
) -> (Analysis, Vec<[f32; 128]>) {
    let (frames, tuning) = spectra(signal, side, vocal);
    let rows = if vocal {
        voice_rows(&frames, treble)
    } else {
        evidence(&frames, treble)
    };
    let onset = normalised_onset(&frames);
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
                let a = |k: usize| {
                    if vocal {
                        frames[k].salience[state]
                    } else {
                        frames[k].amp[pitch as usize]
                    }
                };
                let low = (t - 5..t).map(a).fold(f32::INFINITY, f32::min);
                let attack = if vocal {
                    a(t + 2) > 1.75 * low && a(t + 2) > 0.58 * frames[t + 2].level.sqrt()
                } else {
                    a(t + 2) > 2.1 * low && a(t + 2) > frames[t + 2].level * 0.18
                };
                if attack {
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
        let (frames, _) = spectra(&vec![0.; RATE as usize], None, false);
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
        let (frames, _) = spectra(&s, None, false);
        for treble in [false, true] {
            let path = track(&evidence(&frames, treble), &vec![0.; frames.len()], false);
            assert!(path.iter().filter(|&&p| p + LOW == 69).count() > 90);
        }
    }
}
