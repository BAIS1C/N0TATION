//! Same-pitch recovery from local vocal dynamics and short-time tuning.
//! Codex Desktop GPT-6 (gpt-6), 30 December 2026 SGT.
//! Uses only the mono vocal stream and the previous independent estimator.
use crate::{decode_lead, dsp, melody::Event, period};
fn hop(t: f64) -> usize {
    (200. * t).round() as usize
}
fn envelope(x: &[f32]) -> Vec<f32> {
    let p: Vec<_> = x
        .chunks(60)
        .map(|s| s.iter().map(|a| a * a).sum::<f32>() / 60.)
        .collect();
    (0..p.len())
        .map(|i| {
            let sl = &p[i.saturating_sub(1)..(i + 2).min(p.len())];
            (sl.iter().sum::<f32>() / sl.len() as f32).sqrt()
        })
        .collect()
}
fn mean(x: &[f32]) -> f32 {
    x.iter().sum::<f32>() / x.len().max(1) as f32
}
fn max(x: &[f32]) -> f32 {
    x.iter().copied().fold(0., f32::max)
}

fn restart(notes: &[Event], e: &[f32], f: &[period::Estimate], floor: f32) -> Option<(f64, f64)> {
    let [l, m, r] = notes else { return None };
    // The same pitch must already be present on both sides of a short
    // excursion. Never synthesize a repeat from an isolated rise.
    if l.pitch != r.pitch
        || l.pitch.abs_diff(m.pitch) != 1
        || l.stop - l.start < 0.070
        || r.stop - r.start < 0.085
        || r.start - l.stop > 0.190
        || m.start - l.stop > 0.030
        || r.start - m.stop > 0.030
    {
        return None;
    }
    let a = hop(m.start);
    let b = hop(m.stop);
    let left = hop(l.start);
    let right = hop(r.stop).min(e.len());
    if a < left + 12 || b + 15 >= right {
        return None;
    }
    let base = mean(&e[a.saturating_sub(19).max(left)..a - 4]);
    let release = max(&e[b..(b + 14).min(right)]);
    if base.min(release) < floor {
        return None;
    }
    // Look for a real vocal attack through the turn. Compare short
    // overlapping windows so that a gradual tremolo is insufficient.
    let mut best = None;
    let mut score = 0.;
    for j in a.saturating_sub(5).max(9)..(b + 4).min(right - 10) {
        let trough = e[j - 9..j].iter().copied().fold(f32::INFINITY, f32::min);
        let up = mean(&e[j + 2..j + 9]);
        if trough > base * 0.57 || trough > up * 0.48 || up < 0.50 * release || up < floor {
            continue;
        }
        let speed = mean(&e[j + 1..j + 4]) - mean(&e[j - 4..j - 1]);
        if speed > 0.33 * up && speed > score {
            score = speed;
            best = Some(j)
        }
    }
    let j = best?;
    // Protect an actual intervening semitone. Ignore pitch estimates on
    // the noise floor and require a sustained high-confidence plateau.
    let mut held = 0;
    let mut near = 0;
    let mut far = 0;
    let level = (base.min(release) * 0.32).max(floor * 0.7);
    for i in a..b {
        let p = f[i];
        let voiced = p.clarity >= 0.66 && e[i] > level;
        if voiced && (p.pitch - m.pitch as f32).abs() < 0.19 {
            held += 1
        } else {
            held = 0
        }
        if held >= 11 {
            return None;
        }
        if voiced {
            let d = (p.pitch - l.pitch as f32).abs();
            if d < 0.75 { near += 1 } else { far += 1 }
        }
    }
    // A brief pickup after a closure can be a full semitone out.
    // Count its sounding time separately from the unvoiced gap.
    let muted = e[a..b].iter().filter(|&&v| v < level).count();
    let pickup = muted * 2 >= b - a && far + near <= 8 && (b - a) >= 12;
    if far > near && far > 4 && !pickup {
        return None;
    }
    let split = (j as f64 + 0.5) * 0.005;
    if split - l.start < 0.075 || r.stop - split < 0.075 {
        return None;
    }
    // Preserve real breath closures. Mark the end of the old syllable
    // before a break and place the next at the measured recovery.
    let mut off = j;
    while off > a && e[off - 1] < base * 0.29 {
        off -= 1
    }
    let end = if j - off >= 5 {
        (off as f64 + 0.5) * 0.005
    } else {
        split
    };
    Some((end, split))
}
fn join(notes: &mut Vec<Event>, e: &[f32], f: &[period::Estimate]) {
    let floor = dsp::quantile(e, 0.90) * 0.10;
    let mut i = 0;
    while i + 2 < notes.len() {
        if let Some((end, on)) = restart(&notes[i..i + 3], e, f, floor) {
            notes[i].stop = end;
            notes[i + 2].start = on;
            notes.remove(i + 1);
        }
        i += 1;
    }
}
pub fn detect(x: &[f32], seed: &[Event]) -> Vec<Event> {
    if x.is_empty() {
        return vec![];
    }
    let (mut notes, curve) = rayon::join(
        || decode_lead::detect(x, seed),
        || period::track(x, 660, 0.52),
    );
    let e = envelope(x);
    join(&mut notes, &e, &curve);
    notes
}
#[cfg(test)]
mod tests {
    use super::*;
    fn note(start: f64, stop: f64, pitch: u8) -> Event {
        Event {
            start,
            stop,
            pitch,
            confidence: 0.92,
        }
    }
    fn cases() -> Vec<Event> {
        vec![
            note(0., 0.35, 60),
            note(0.35, 0.47, 61),
            note(0.47, 0.82, 60),
        ]
    }
    #[test]
    fn dip_and_shallow_scoop_produce_a_restart() {
        let mut e = vec![1.; 164];
        e[67..81].fill(0.08);
        let mut v = cases();
        let f = vec![
            period::Estimate {
                pitch: 60.42,
                clarity: 0.94,
                runner: 0.1
            };
            164
        ];
        join(&mut v, &e, &f);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].pitch, v[1].pitch);
        assert!(v[0].stop < v[1].start && (v[1].start - 0.405).abs() < 0.03);
    }
    #[test]
    fn genuine_deviation_or_steady_level_keeps_the_middle_note() {
        let mut e = vec![1.; 164];
        let mut f = vec![
            period::Estimate {
                pitch: 60.5,
                clarity: 0.92,
                runner: 0.1
            };
            164
        ];
        let mut v = cases();
        join(&mut v, &e, &f);
        assert_eq!(v.len(), 3);
        e[69..75].fill(0.1);
        for p in &mut f[75..94] {
            p.pitch = 60.99
        }
        join(&mut v, &e, &f);
        assert_eq!(v.len(), 3);
    }
    #[test]
    fn weak_gap_then_short_scoop() {
        let mut e = vec![1.; 164];
        e[69..87].fill(0.04);
        let mut f = vec![
            period::Estimate {
                pitch: 60.,
                clarity: 0.91,
                runner: 0.15
            };
            164
        ];
        for p in &mut f[70..94] {
            p.pitch = 60.98
        }
        let mut v = cases();
        join(&mut v, &e, &f);
        assert_eq!(v.len(), 2);
        assert!((0.08..0.105).contains(&(v[1].start - v[0].stop)));
    }
    #[test]
    fn no_restart_across_silence() {
        let mut v = cases();
        v[2].start = 0.62;
        let mut e = vec![1.; 164];
        e[60..122].fill(0.);
        join(&mut v, &e, &vec![period::Estimate::default(); 164]);
        assert_eq!(v.len(), 3);
        assert!(detect(&[0.; 24000], &[]).is_empty());
    }
}
