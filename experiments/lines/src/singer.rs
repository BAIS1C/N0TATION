//! Codex Desktop GPT-6 (gpt-6). Fuse independent spectral fits with the slower-moving pitch track.
//! The new pitch remains authoritative except for weak, transient, large changes.
//! Amplitude and voicing evidence are required to separate same-pitch events.
use crate::{contour, melody::Event};
fn rms(x: &[f32], at: f64) -> f32 {
    let i = (at.max(0.) * 12000.).round() as usize;
    let s = &x[i.saturating_sub(90).min(x.len())..(i + 90).min(x.len())];
    (s.iter().map(|v| v * v).sum::<f32>() / s.len().max(1) as f32).sqrt()
}
fn dip(x: &[f32], t: f64) -> bool {
    let energy = |i: i32| rms(x, t + i as f64 * 0.005);
    let before = (-13..=-6).map(energy).fold(0., f32::max);
    let after = (3..=11).map(energy).fold(0., f32::max);
    let valley = (-6..=1).map(energy).fold(f32::MAX, f32::min);
    before.min(after) > 1e-5 && valley < 0.56 * before.min(after)
}
fn combine(audio: &[f32], seed: &[Event], input: &[Event]) -> Vec<Event> {
    let mut notes: Vec<Event> = Vec::new();
    let mut j = 0;
    for (i, current) in input.iter().enumerate() {
        let mut n = current.clone();
        let len = n.stop - n.start;
        while j < seed.len() && seed[j].stop <= n.start {
            j += 1
        }
        let mut agreement = 0.;
        let mut main = (0., 0);
        for s in seed[j..].iter().take_while(|s| s.start < n.stop) {
            let share = (s.stop.min(n.stop) - s.start.max(n.start)) / len;
            if s.pitch == n.pitch {
                agreement += share
            }
            if share > main.0 {
                main = (share, s.pitch)
            }
        }
        let l = i
            .checked_sub(1)
            .map(|p| &input[p])
            .filter(|e| n.start - e.stop < 0.06);
        let r = input.get(i + 1).filter(|e| e.start - n.stop < 0.06);
        let jump = |p: u8| {
            [l, r]
                .into_iter()
                .flatten()
                .map(|e| e.pitch.abs_diff(p) as usize)
                .sum::<usize>()
        };
        let outlier = jump(n.pitch) > jump(main.1) + 6;
        let large = n.pitch.abs_diff(main.1) > 6;
        if main.0 >= 0.54
            && large
            && (outlier || n.confidence < 0.58)
            && (len <= 0.185 || n.confidence < 0.53)
        {
            n.pitch = main.1;
        } else if agreement < 0.12
            && len < 0.10
            && n.confidence < 0.61
            && ((l.is_none() && r.is_none()) || jump(n.pitch) > 11)
        {
            continue;
        } else if main.0 < 0.1 && agreement < 0.1 && n.confidence < 0.51 && len < 0.16 {
            continue;
        }
        // Repair short excursions if both neighbours and the original path support the held note.
        if let (Some(left), Some(right)) = (l, r) {
            if left.pitch == right.pitch
                && main.0 > 0.58
                && main.1 == left.pitch
                && len <= 0.115
                && (n.confidence < 0.64 || n.pitch.abs_diff(left.pitch) > 5)
            {
                n.pitch = left.pitch;
            }
        }
        if let Some(last) = notes.last_mut() {
            let gap = n.start - last.stop;
            if n.pitch == last.pitch && gap < 0.051 && !dip(audio, n.start) {
                last.stop = n.stop;
                last.confidence = last.confidence.max(n.confidence);
                continue;
            }
        }
        notes.push(n);
    }
    // A clear interruption in a sustained note may be a second syllable.
    // A move to a different pitch never needs an extra onset at the same time.
    let mut expanded = Vec::new();
    for mut n in notes {
        let start = seed.partition_point(|s| s.start < n.start + 0.072);
        for s in &seed[start..] {
            if s.start > n.stop - 0.065 {
                break;
            }
            if s.pitch != n.pitch || s.start < n.start + 0.072 || !dip(audio, s.start) {
                continue;
            }
            let mut first = n.clone();
            first.stop = s.start;
            expanded.push(first);
            n.start = s.start;
        }
        expanded.push(n);
    }
    expanded
}
pub fn detect(x: &[f32], seed: &[Event]) -> Vec<Event> {
    let raw = contour::track(x, seed);
    combine(x, seed, &raw)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn e(t: f64, z: f64, p: u8) -> Event {
        Event {
            start: t,
            stop: z,
            pitch: p,
            confidence: 0.8,
        }
    }
    #[test]
    fn heal_transient_harmonic() {
        let x = vec![0.12; 12000];
        let r = combine(
            &x,
            &[e(0., 1., 60)],
            &[e(0., 0.3, 60), e(0.3, 0.38, 72), e(0.38, 1., 60)],
        );
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].pitch, r[0].start, r[0].stop), (60, 0., 1.));
    }
    #[test]
    fn preserve_real_short_leap() {
        let x = vec![0.12; 12000];
        let r = [e(0., 0.3, 60), e(0.3, 0.38, 72), e(0.38, 1., 60)];
        assert_eq!(combine(&x, &r, &r).len(), 3);
    }
}
