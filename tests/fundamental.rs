//! Independent frequency and routing probes. Codex Desktop GPT-6 (gpt-6).
use n0tation::{Options, transcribe, transcribe_with_vocal_stem};
use std::f32::consts::TAU;

const RATE: u32 = 12000;

fn wave(f: f32, rate: u32, n: u32) -> f32 {
    (TAU * f * (n as f32 / rate as f32)).sin()
}

#[test]
fn neighbouring_partials_recover_the_missing_fundamental_without_transposition() {
    for pitch in [49, 57, 62, 69, 76, 81] {
        let f = 440. * 2f32.powf((pitch as f32 - 69.) / 12.);
        let x: Vec<_> = (0..RATE)
            .map(|i| {
                0.36 * wave(2. * f, RATE, i)
                    + 0.25 * wave(3. * f, RATE, i)
                    + 0.16 * wave(4. * f, RATE, i)
                    + 0.12 * wave(5. * f, RATE, i)
            })
            .collect();
        let take = transcribe(&x, RATE, &Options::default()).unwrap();
        let best = take
            .events
            .iter()
            .max_by(|a, b| (a.stop - a.start).total_cmp(&(b.stop - b.start)))
            .unwrap();
        assert_eq!(take.written_octaves, 0);
        assert_eq!(best.pitch, pitch);
        assert!(best.stop - best.start > 0.9);
    }
}

#[test]
fn single_tones_do_not_acquire_an_unobserved_lower_octave() {
    for pitch in [45, 57, 69, 81, 87] {
        let hz = 440. * 2f32.powf((pitch as f32 - 69.) / 12.);
        let pcm: Vec<_> = (0..RATE * 4).map(|n| 0.6 * wave(hz, RATE, n)).collect();
        let t =
            transcribe(&pcm, RATE, &Options::default()).unwrap_or_else(|e| panic!("{pitch}: {e}"));
        assert!(
            t.events.iter().all(|s| s.pitch == pitch),
            "{pitch}: {:?}",
            t.events
        );
        assert!(t.events.iter().map(|s| s.stop - s.start).sum::<f64>() > 3.8);
    }
}

#[test]
fn guided_vocal_uses_the_mix_for_tempo_chords_and_duration() {
    let backing: Vec<_> = (0..4 * RATE)
        .map(|i| {
            let envelope = if i % (RATE / 2) < RATE / 12 {
                0.3
            } else {
                0.12
            };
            envelope * (wave(261.6256, RATE, i) + wave(329.6276, RATE, i) + wave(391.9954, RATE, i))
        })
        .collect();
    let v: Vec<_> = (0..4 * 16000)
        .map(|n| {
            if (16000..48000).contains(&n) {
                0.65 * wave(440., 16000, n)
            } else {
                0.
            }
        })
        .collect();
    let opt = Options::default();
    let direct = transcribe(&backing, RATE, &opt).unwrap();
    let guided = transcribe_with_vocal_stem(&backing, RATE, &v, 16000, &opt).unwrap();
    assert_eq!(guided.duration_seconds, 4.);
    assert_eq!(guided.score.bpm, direct.score.bpm);
    assert_eq!(guided.score.key, direct.score.key);
    assert_eq!(guided.score.chords[0].symbol, "C");
    assert_eq!(guided.score.chords.len(), direct.score.chords.len());
    assert_eq!(guided.score.notes.len(), 1);
    assert_eq!(guided.score.notes[0].pitch, 69);
    assert!((guided.events[0].start - 1.).abs() < 0.05);
    assert!((guided.events[0].stop - 3.).abs() < 0.05);
}

#[test]
fn invalid_or_silent_stems_never_fall_back_to_the_mix() {
    let mix: Vec<_> = (0..RATE * 2).map(|n| 0.6 * wave(440., RATE, n)).collect();
    let opt = Options::default();
    let mut v = mix.clone();
    v[134] = f32::INFINITY;
    for (s, rate) in [(&v[..], RATE), (&mix[..mix.len() - 241], RATE), (&mix, 0)] {
        assert!(
            transcribe_with_vocal_stem(&mix, RATE, s, rate, &opt)
                .unwrap_err()
                .contains("stem")
        );
    }
    assert!(transcribe_with_vocal_stem(&mix, RATE, &mix[..mix.len() - 240], RATE, &opt).is_ok());
    let silent = vec![0.; mix.len()];
    assert!(
        transcribe_with_vocal_stem(&mix, RATE, &silent, RATE, &opt)
            .unwrap_err()
            .contains("pitched")
    );
    let instrumental = Options {
        vocal: false,
        ..opt
    };
    assert!(
        transcribe_with_vocal_stem(&mix, RATE, &mix, RATE, &instrumental)
            .unwrap_err()
            .contains("vocal mode")
    );
}
