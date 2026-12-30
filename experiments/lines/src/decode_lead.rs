//! Codex Desktop GPT-6 (gpt-6), 30 December 2026 SGT.
//! Evidence is computed from a single 12 kHz mono stem, including the
//! previous harmonic estimator. Never consult an evaluation stem or score.
use crate::{articulation, attacks, dsp, melody::Event, partials, period, presence};
use partials::SECONDS;
const BASE: usize = 40;
const REST: usize = 52;
const COUNT: usize = REST + 1;
fn frame(s: f64) -> usize {
    (s / SECONDS).round() as usize
}

fn path(samples: &[f32], old: &[Event]) -> (Vec<usize>, Vec<f32>) {
    // A second, brighter estimate helps distinguish a strong second
    // harmonic from the fundamental. Prefer agreement with the spectrum.
    let (spec, (periods, bright)) = rayon::join(
        || partials::measure(samples, 1024, 0.16),
        || {
            rayon::join(
                || period::track(samples, 960, 0.38),
                || period::track(samples, 960, 0.85),
            )
        },
    );
    let n = spec.len();
    let mut prior = vec![0u8; n];
    for e in old {
        let a = frame(e.start).min(n);
        let b = frame(e.stop).min(n);
        prior[a..b].fill(e.pitch);
    }
    let energy: Vec<_> = spec.iter().map(|p| p.rms).collect();
    let peak = dsp::quantile(&energy, 0.90)
        .max(dsp::quantile(&energy, 0.99) * 0.28)
        .max(1e-6);
    let floor = dsp::quantile(&energy, 0.03);
    let gate = if floor < 0.17 * peak {
        (1.49 * floor).max(0.014 * peak)
    } else {
        0.014 * peak
    };
    let mut history = vec![[0u8; COUNT]; n];
    let mut costs = [0.; COUNT];
    let mut confidence = vec![0.; n];
    for i in 0..n {
        let a = spec[i];
        let mut b = periods[i];
        let high = bright[i];
        if (high.pitch - b.pitch).abs() > 6.
            && high.clarity > 0.54
            && ((high.pitch - a.midi).abs() < 0.55
                || (high.pitch - prior[i] as f32).abs() < 0.5 && b.runner < 0.06)
        {
            b = high;
        }
        let active = prior[i] != 0;
        let level = ((a.rms / gate - 0.64) * 1.8).clamp(0., 1.);
        let stable = ((b.clarity - 0.26) / 0.42).clamp(0., 1.);
        let rich = ((a.strength - 0.15) / 0.43).clamp(0., 1.);
        let present = if active {
            0.40 + 0.46 * stable + 0.14 * rich
        } else {
            0.81 * stable + 0.19 * rich
        };
        let mut trusted = present * level;
        if !active && b.clarity < 0.53 && a.strength < 0.48 {
            trusted *= 0.32
        }
        let mut pitch = b.pitch;
        let diff = (a.midi - b.pitch).abs();
        if diff < 0.50 {
            pitch += 0.08 * (a.midi - b.pitch);
        } else if b.clarity < 0.5 && a.strength > 0.48 && a.margin > 0.055 {
            pitch = a.midi;
        } else if b.runner < 0.015
            && b.clarity < 0.71
            && a.periodic > 0.27
            && (a.midi - prior[i] as f32).abs() < 0.48
            && diff > 6.
        {
            pitch = a.midi;
        }
        if !(39.5..91.5).contains(&pitch) {
            trusted *= 0.1;
        }
        confidence[i] = trusted;
        let mut best = 0;
        for k in 1..REST {
            if costs[k] > costs[best] {
                best = k
            }
        }
        let mut next = [0.; COUNT];
        for k in 0..COUNT {
            let mut prev = k;
            let mut val = costs[k];
            let tax = if k == REST {
                2.85
            } else {
                match k.abs_diff(best) {
                    0..=2 => 1.8,
                    3..=7 => 4.4,
                    _ => 7.0,
                }
            };
            if costs[best] - tax > val {
                prev = best;
                val = costs[best] - tax
            }
            if k != REST && costs[REST] - 2.85 > val {
                prev = REST;
                val = costs[REST] - 2.85
            }
            let reward = if k == REST {
                0.5 - 0.91 * trusted
            } else {
                let delta = ((BASE + k) as f32 - pitch).abs();
                let support = if BASE + k == prior[i] as usize {
                    0.12 * (1. - 0.88 * stable)
                } else {
                    0.
                };
                trusted * (1.22 - 1.45 * delta.min(1.)) - 0.36 + support
            };
            history[i][k] = prev as u8;
            next[k] = val + reward;
        }
        let maximum = next.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        costs = next.map(|a| a - maximum);
    }
    let mut state = costs.iter().position(|&v| v == 0.).unwrap_or(REST);
    let mut labels = vec![REST; n];
    for i in (0..n).rev() {
        labels[i] = state;
        state = history[i][state] as usize
    }
    (labels, confidence)
}

fn events(x: &[f32], states: &[usize], confidence: &[f32]) -> Vec<Event> {
    let mut notes: Vec<Event> = vec![];
    let mut i = 0;
    while i < states.len() {
        let state = states[i];
        let mut j = i + 1;
        while j < states.len() && states[j] == state {
            j += 1
        }
        if state != REST {
            let dur = j - i;
            let quality = confidence[i..j].iter().sum::<f32>() / dur as f32;
            let pitch = (BASE + state) as u8;
            // Exclude isolated fluctuations. A fast pitch transition can
            // survive only if there is strong support across the segment.
            if dur >= 8 && (quality > 0.69 || dur >= 13) {
                let e = Event {
                    start: (i as f64 - 0.5).max(0.) * SECONDS,
                    stop: ((j as f64 - 0.5) * SECONDS).min(x.len() as f64 / 12000.),
                    pitch,
                    confidence: quality,
                };
                if let Some(last) = notes.last_mut() {
                    let gap = e.start - last.stop;
                    if pitch == last.pitch && gap < 0.028 {
                        last.stop = e.stop;
                        i = j;
                        continue;
                    }
                }
                notes.push(e);
            }
        }
        i = j;
    }
    notes
}
pub fn detect(x: &[f32], seed: &[Event]) -> Vec<Event> {
    let old = presence::detect(x, seed);
    let (states, confidence) = path(x, &old);
    let notes = events(x, &states, &confidence);
    let mut marked: Vec<_> = old
        .windows(2)
        .filter(|ab| ab[0].pitch == ab[1].pitch && ab[1].start - ab[0].stop < 0.10)
        .map(|ab| (ab[1].start, ab[1].pitch))
        .collect();
    let runs: Vec<_> = notes.iter().map(|n| (n.start, n.stop, n.pitch)).collect();
    let reattacks = attacks::refine(x, 12000, &runs, &[]);
    for w in reattacks.windows(2) {
        if w[0].2 == w[1].2 && (w[1].0 - w[0].1).abs() < 0.0001 {
            marked.push((w[1].0, w[1].2))
        }
    }
    let mut out = vec![];
    for mut note in notes {
        let mut cuts = Vec::<f64>::new();
        let ok = |t: f64| t >= note.start + 0.075 && t <= note.stop - 0.065;
        for &(t, key) in &marked {
            if key == note.pitch && ok(t) && cuts.iter().all(|&p| (p - t).abs() > 0.09) {
                cuts.push(t)
            }
        }
        for t in articulation::splits(x, note.start, note.stop, note.pitch) {
            if ok(t) && cuts.iter().all(|&p| (p - t).abs() > 0.10) {
                cuts.push(t)
            }
        }
        cuts.sort_unstable_by(f64::total_cmp);
        for t in cuts {
            let mut before = note.clone();
            before.stop = t;
            out.push(before);
            note.start = t;
        }
        out.push(note);
    }
    crate::breath::clean(x, out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_sound_no_events() {
        assert!(detect(&vec![0.; 24000], &[]).is_empty())
    }
    #[test]
    fn connected_and_rest() {
        let x: Vec<_> = (0..24000)
            .map(|i| {
                if (10000..14000).contains(&i) {
                    0.
                } else {
                    let t = std::f32::consts::TAU * i as f32 * 220. / 12000.;
                    t.sin() * 0.5 + (2. * t).sin() * 0.25
                }
            })
            .collect();
        let y = detect(&x, &[]);
        assert_eq!(y.len(), 2);
        assert!(y.iter().all(|e| e.pitch == 57));
        assert!(y[0].stop < 0.90 && y[1].start > 1.1);
    }
}
