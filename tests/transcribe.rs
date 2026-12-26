//! Public API checks using synthetic signals. Codex Desktop GPT-6 (gpt-6).
use n0tation::{Options, PPQN, transcribe};
use std::f32::consts::TAU;

fn sine(hz: f32, t: usize, rate: usize) -> f32 {
    (TAU * hz * (t as f32 / rate as f32)).sin()
}

#[test]
fn silence_invalid_samples_and_header_injection_fail() {
    let mut x = vec![0.; 12000];
    let defaults = Options::default();
    assert!(transcribe(&x, 12_000, &defaults).is_err());
    assert!(transcribe(&x, 0, &defaults).is_err());
    assert!(transcribe(&x, 48_000, &defaults).is_err());
    let bad = Options {
        title: "header\nK:C".into(),
        ..defaults.clone()
    };
    assert!(transcribe(&x, 12000, &bad).unwrap_err().contains("title"));
    for bpm in [0., f32::NAN, 241.] {
        let bad = Options {
            bpm: Some(bpm),
            ..defaults.clone()
        };
        assert!(transcribe(&x, 12000, &bad).unwrap_err().contains("BPM"));
    }
    x[100] = f32::NAN;
    assert!(
        transcribe(&x, 12000, &defaults)
            .unwrap_err()
            .contains("finite")
    );
}

#[test]
fn resampling_respects_source_origin_and_leading_rest() {
    for rate in [8000, 44100, 48000] {
        let mut x = vec![0.; rate * 2];
        for (i, s) in x[rate / 2..rate * 3 / 2].iter_mut().enumerate() {
            *s = 0.7 * sine(440., i, rate);
        }
        let settings = Options {
            meter: 3,
            vocal: true,
            bpm: Some(120.),
            ..Default::default()
        };
        let out = transcribe(&x, rate as u32, &settings).unwrap();
        let longest = out
            .score
            .notes
            .iter()
            .max_by_key(|n| n.duration_pulses)
            .unwrap();
        assert_eq!(longest.pitch, 69);
        assert!(longest.start_pulse.abs_diff(PPQN) <= PPQN / 8);
        assert!(longest.duration_pulses.abs_diff(2 * PPQN) <= PPQN / 4);
        assert_eq!(out.duration_seconds, 2.);
        assert!(out.abc.contains("M:3/4\n"));
        assert!(out.abc.contains("V: Vocal\nz"));
        assert!(out.abc.ends_with("V: Ins\nz24 | z24 |\n"));
        assert!(out.midi.starts_with(b"MThd"));
    }
}

#[test]
fn a_sustained_triad_produces_chord_symbols_and_repeatable_scores() {
    let x: Vec<_> = (0..48000)
        .map(|t| {
            (sine(261.6256, t, 12000) + sine(329.6276, t, 12000) + sine(391.9954, t, 12000)) * 0.25
        })
        .collect();
    let settings = Options {
        treble: true,
        bpm: Some(112.5),
        ..Default::default()
    };
    let take = transcribe(&x, 12000, &settings).unwrap();
    assert_eq!(take.score.key, "C");
    assert!(take.abc.contains("\"C\""));
    assert!(take.abc.contains("Q:1/4=112.5"));
    assert!(
        take.score
            .notes
            .iter()
            .all(|n| n.duration_pulses > 0 && n.end_pulse() <= take.score.end_pulse)
    );
    let again = transcribe(&x, 12000, &settings).unwrap();
    assert_eq!(take.abc, again.abc);
    assert_eq!(take.midi, again.midi);
}

#[cfg(feature = "decode")]
#[test]
fn cli_refuses_an_existing_output_directory() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_n0tation"))
        .args(["unused-input.wav", "."])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("new output directory"));
}
