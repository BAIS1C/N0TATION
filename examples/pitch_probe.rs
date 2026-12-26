//! Deterministic measurement with isolated signal bursts and competing tones.
//! Run with cargo run --release --example pitch_probe --no-default-features.
//! Codex Desktop GPT-6 (gpt-6).
use n0tation::{Options, transcribe_mix};
use std::f32::consts::TAU;

const RATE: usize = 12000;
const BURSTS: usize = 64;

fn frequency(note: usize) -> f32 {
    440. * 2f32.powf((note as f32 - 69.) / 12.)
}

fn main() {
    // Every one-second slot contains one labelled, detached test tone.
    // Deliberately vary both the lead and interference within a slot.
    for (case, level) in [
        ("isolated", 0.),
        ("moving interference", 0.75),
        ("strong interference", 1.5),
    ] {
        let mut mid = vec![0.; RATE * BURSTS];
        let mut side = mid.clone();
        let mut expected = Vec::new();
        let mut noise = 12345u32;
        for i in 0..BURSTS {
            let pitch = 49 + (i * 17 + i / 3 * 7) % 36;
            let offset = 0.15 + 0.012 * ((i * 13) % 19) as f32;
            let length = 0.38 + ((i * 7) % 9) as f32 * 0.026;
            expected.push((i as f64 + f64::from(offset), pitch as u8));
            for j in 0..RATE {
                let t = j as f32 / RATE as f32;
                let time = t - offset;
                let mut lead = 0.;
                if (0.0..length).contains(&time) {
                    let phase = TAU * frequency(pitch) * time + 0.44 * (TAU * 5.3 * time).sin();
                    let env = (time / 0.025).min((length - time) / 0.055).min(1.);
                    let f0 = [0., 0.12, 0.65, 1.][i % 4];
                    lead = env
                        * (f0 * phase.sin()
                            + 0.74 * (2. * phase).sin()
                            + 0.53 * (3. * phase).sin()
                            + 0.36 * (4. * phase).sin()
                            + 0.24 * (5. * phase).sin());
                }
                let band = frequency(45 + (i * 11) % 24);
                let carrier = TAU * band * t;
                let centre = (0.65 + 0.32 * (TAU * 2. * t).sin())
                    * (carrier.sin() + 0.42 * (2. * carrier).sin());
                let left = (TAU * frequency(54 + (i * 13) % 25) * t).sin();
                noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
                let hiss = (noise as f32 / u32::MAX as f32 - 0.5)
                    * if j % (RATE / 4) < 360 { 0.9 } else { 0.05 };
                let pos = i * RATE + j;
                side[pos] = 0.12 * level * 0.7 * left;
                mid[pos] = 0.12 * (lead + level * (centre + hiss)) + side[pos];
            }
        }
        let opts = Options {
            bpm: Some(120.),
            octave: Some(0),
            ..Options::default()
        };
        let take = transcribe_mix(&mid, Some(&side), RATE as u32, &opts).expect("probe");
        assert_eq!(take.written_octaves, 0);
        // Reference windows never overlap. Count each burst at most once.
        let hits = expected
            .iter()
            .filter(|&&(t, p)| {
                take.events
                    .iter()
                    .any(|e| e.pitch == p && (e.start - t).abs() <= 0.080)
            })
            .count();
        let f1 = 200. * hits as f64 / (BURSTS + take.events.len()) as f64;
        println!(
            "{case}: {hits}/{BURSTS} hits, {} detections, unshifted raw pitch and onset F1 {f1:.2}%",
            take.events.len()
        );
    }
}
