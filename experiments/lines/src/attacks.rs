// Codex Desktop GPT-6 (gpt-6), 30 Dec 2026 SGT.
// Independent repeated-note experiment, N0TATION module guide §Analysis, 688566d.
//
// Time zero is sample zero. Only split inside a note. Preserve its pitch and
// outer boundaries, including the original release. Never snap to a beat.

/// Windowed pitch check on either side of a proposed attack. Test periods
/// within about one semitone of the input label, allowing modest vibrato.
/// A noisy consonant or a lone drum transient is poor evidence for a repeat.
fn periodic(x: &[f32], rate: f64, period: f64, center: usize) -> bool {
    let half = (rate * 0.021).max(2.2 * period).round() as usize;
    let w = &x[center.saturating_sub(half)..(center + half).min(x.len())];
    if (w.len() as f64) < period * 3.0 {
        return false;
    }
    let avg = w.iter().sum::<f32>() / w.len() as f32;
    for offset in [0., -0.025, 0.025, -0.05, 0.05] {
        let lag = (period * (1. + offset)).round() as usize;
        let (mut dot, mut power) = (0.0_f32, 0.0_f32);
        for (&a, &b) in w.iter().zip(&w[lag..]) {
            let (a, b) = (a - avg, b - avg);
            dot += a * b;
            power += a * a + b * b;
        }
        if 2.0 * dot > 0.59 * power {
            return true;
        }
    }
    false
}

fn near_pulse(beats: &[f64], time: f64) -> bool {
    let right = beats.partition_point(|&b| b < time);
    let (Some(&a), Some(&b)) = (beats.get(right.wrapping_sub(1)), beats.get(right)) else {
        return false;
    };
    let period = b - a;
    if !(0.25..=1.5).contains(&period) {
        return false;
    }
    let phase = (time - a) / (0.5 * period);
    (phase - phase.round()).abs() * (0.5 * period) <= 0.022
}

/// Median level in seven neighbouring frames. At most three isolated
/// high-energy frames cannot establish a sustained vowel.
fn level(frames: &[f32], at: usize) -> f32 {
    let mut window = [0.0; 7];
    window.copy_from_slice(&frames[at - 3..=at + 3]);
    *window.select_nth_unstable_by(3, f32::total_cmp).1
}

pub fn refine(
    vocals: &[f32],
    rate: u32,
    events: &[(f64, f64, u8)],
    beats: &[f64],
) -> Vec<(f64, f64, u8)> {
    if !(8000..=192000).contains(&rate) || vocals.is_empty() {
        return events.to_vec();
    }
    let sr = rate as f64;
    let hop = (sr * 0.005).round() as usize;
    let mut result = Vec::with_capacity(events.len());
    for &(start, end, pitch) in events {
        let original = (start, end, pitch);
        if !start.is_finite()
            || !end.is_finite()
            || start < 0.0
            || end - start < 0.2
            || end > vocals.len() as f64 / sr + 0.020
            || !(36..=96).contains(&pitch)
        {
            result.push(original);
            continue;
        }
        let begin = (start * sr).round() as usize;
        let stop = ((end * sr).round() as usize).min(vocals.len());
        let x = &vocals[begin..stop];
        if !x.iter().all(|v| v.is_finite()) {
            result.push(original);
            continue;
        }
        let period = sr / (440. * 2.0_f64.powf((pitch as f64 - 69.) / 12.));
        let power: Vec<f32> = x
            .chunks_exact(hop)
            .map(|block| block.iter().map(|s| s * s).sum::<f32>() / hop as f32)
            .collect();
        // Each 15 ms RMS frame is centered (i + 1.5) hops after begin.
        let env: Vec<f32> = power
            .windows(3)
            .map(|p| ((p[0] + p[1] + p[2]) / 3.).sqrt())
            .collect();
        let sample = |i: usize| (i + 1) * hop + hop / 2;
        let slope = |i: usize| env[i + 1] - env[i - 1];
        let mut candidates: Vec<(f64, f32)> = Vec::new();
        for i in 19..env.len().saturating_sub(17) {
            let rise = slope(i);
            if rise <= 1e-6 || rise <= slope(i - 1) || rise < slope(i + 1) {
                continue;
            }
            let after = level(&env, i + 7);
            if after < 1e-5 || rise < 0.255 * after || level(&env, i + 12) < 0.50 * after {
                continue;
            }
            // Find a valley that lasts for two overlapping frames. Measure
            // its depth relative to the quieter side, never the song peak.
            let (mut valley, mut low) = (i - 2, f32::INFINITY);
            for k in (i - 8)..i - 1 {
                let v = env[k].max(env[k + 1]);
                if v <= low {
                    (valley, low) = (k, v);
                }
            }
            let time = (begin + sample(i)) as f64 / sr;
            let limit = if near_pulse(beats, time) { 0.56 } else { 0.48 };
            if low > limit * after || env[i + 3] < 0.65 * after {
                continue;
            }
            let (mut pre, mut before) = (0, 0.0);
            for k in (i.saturating_sub(50).max(4)..=valley - 5).rev().step_by(3) {
                let v = level(&env, k);
                if v > before {
                    (pre, before) = (k, v);
                }
            }
            if before < 1e-5
                || low > limit * before
                || !periodic(x, sr, period, sample(pre))
                || !periodic(x, sr, period, sample(i + 7))
            {
                continue;
            }
            let strength = (1. - low / before.min(after)) * (rise / after).min(1.);
            candidates.push((time, strength));
        }
        // Resolve clustered rises by strength. A beat never creates a split.
        candidates.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.total_cmp(&b.0)));
        let mut cuts = Vec::<f64>::new();
        for (time, _) in candidates {
            if time - start >= 0.100
                && end - time >= 0.090
                && cuts.iter().all(|&t| (t - time).abs() >= 0.110)
            {
                cuts.push(time);
            }
        }
        cuts.sort_unstable_by(f64::total_cmp);
        let mut prev = start;
        for cut in cuts {
            result.push((prev, cut, pitch));
            prev = cut;
        }
        result.push((prev, end, pitch));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn burst_train(sr: u32, gap: usize, pitch: u8, noise: f64) -> Vec<f32> {
        let f0 = 440. * 2.0_f64.powf((pitch as f64 - 69.) / 12.);
        let mut seed = 99_u64;
        let duration = 8 * 320 + 7 * gap;
        (0..(duration * sr as usize / 1000))
            .map(|i| {
                let t = i as f64 / sr as f64;
                let ms = (t * 1000.) % ((320 + gap) as f64);
                let a = if gap == 0 {
                    1.
                } else {
                    (ms.min(320. - ms) / 6.).clamp(0., 1.)
                };
                let angle = TAU * f0 * t + 0.8 * (TAU * 5.1 * t).sin();
                let voice = (0.40 * angle.sin() + 0.16 * (2. * angle).sin())
                    * (0.83 + 0.17 * (TAU * 3.7 * t).sin());
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let random = (seed >> 32) as f64 / 2147483648. - 1.;
                let bleed = noise
                    * (0.65 + 0.60 * (TAU * 2.63 * t).sin())
                    * ((TAU * 173. * t).sin() + 0.25 * random);
                (a * voice + bleed) as f32
            })
            .collect()
    }

    #[test]
    fn known_repeats_and_controls() {
        let mut scores = [(0_usize, 0_usize, 0_usize); 3];
        for sr in [12000, 44100, 48000] {
            for pitch in [48, 57, 64, 72] {
                for gap in [0, 20, 35, 65, 100, 180] {
                    for (idx, noise) in [0., 0.05, 0.12].into_iter().enumerate() {
                        let audio = burst_train(sr, gap, pitch, noise);
                        let end = audio.len() as f64 / sr as f64;
                        let events = refine(&audio, sr, &[(0., end, pitch)], &[]);
                        assert_eq!(events[0].0, 0.);
                        assert_eq!(events.last().unwrap().1, end);
                        assert!(events.iter().all(|e| e.2 == pitch && e.1 - e.0 >= 0.09));
                        assert!(events.windows(2).all(|w| w[0].1 == w[1].0));
                        if gap == 0 {
                            assert_eq!(events.len(), 1, "held control {sr} {pitch} {noise}");
                            continue;
                        }
                        let hits = (1..8)
                            .filter(|&i| {
                                let at = (i * (320 + gap)) as f64 / 1000.;
                                events[1..].iter().any(|e| (e.0 - at).abs() < 0.025)
                            })
                            .count();
                        scores[idx].0 += hits;
                        scores[idx].1 += 7;
                        scores[idx].2 += events.len() - 1 - hits;
                    }
                }
            }
        }
        eprintln!("Restarts within 25 ms (hits, expected, extras), clean/light/strong: {scores:?}");
        assert_eq!(scores[0].0, scores[0].1);
        assert!(scores.iter().all(|s| s.2 == 0));
        assert!(scores[1].0 * 100 >= 95 * scores[1].1);
        assert!(scores[2].0 * 100 >= 70 * scores[2].1);
    }

    #[test]
    fn reject_transients_and_preserve_invalid_or_short_events() {
        let events = [(0.0, 1.0, 57), (1.0, 1.05, 60), (1.05, 2.0, 64)];
        let mut x = vec![0.0_f32; 24000];
        for i in (0..x.len()).step_by(3000) {
            x[i] = 1.;
        }
        let beats = [0., 0.5, 1., 1.5, 2.];
        assert_eq!(refine(&x, 12000, &events, &beats), events);
        x[6600] = f32::NAN;
        assert_eq!(refine(&x, 12000, &events, &beats), events);
        assert_eq!(refine(&x, 0, &events, &beats), events);
        assert_eq!(refine(&[], 12000, &events, &beats), events);
    }

    #[test]
    fn smooth_dynamics_and_clicks_do_not_trigger_even_on_beats() {
        let sample_rate = 12000u32;
        let beats: Vec<_> = (0..=8).map(|i| i as f64 * 0.50).collect();
        let events = [(0., 4., 57)];
        for speed in [1.0, 3.0, 5.8] {
            let audio: Vec<f32> = (0..4 * sample_rate)
                .map(|i| {
                    let t = i as f64 / sample_rate as f64;
                    let phase = TAU * 220. * t + 1.3 * (TAU * 5.3 * t).sin();
                    let envelope = 0.50 + 0.34 * (TAU * speed * t).sin();
                    let click = if i % 3000 == 0 { 0.70 } else { 0. };
                    (envelope * phase.sin() + click) as f32
                })
                .collect();
            assert_eq!(refine(&audio, sample_rate, &events, &beats), events);
        }
    }

    #[test]
    fn keep_absolute_offbeat_timing_and_ignore_unrelated_pitches() {
        let (sr, start) = (12000, 0.137);
        let mut audio = vec![0.; 1644];
        audio.extend(burst_train(sr, 100, 57, 0.));
        let end = audio.len() as f64 / sr as f64;
        let beats: Vec<_> = (0..=9).map(|i| i as f64 * 0.5).collect();
        let got = refine(&audio, sr, &[(start, end, 57)], &beats);
        assert_eq!(got.len(), 8);
        for (i, e) in got.iter().enumerate() {
            assert!((e.0 - (start + i as f64 * 0.420)).abs() <= 0.015);
        }
        let wrong = [(start, end, 64)];
        assert_eq!(refine(&audio, sr, &wrong, &beats), wrong);
    }
}
