//! Vocal and instrumental regression signals. Codex Desktop GPT-6 (gpt-6).
use n0tation::{Options, PPQN, transcribe, transcribe_mix};
use std::f32::consts::TAU;

const RATE: u32 = 12000;
fn tone(t: u32, hz: f32) -> f32 {
    (TAU * hz * (t as f32 / RATE as f32)).sin()
}

#[test]
fn centred_harmonic_lead_survives_a_louder_panned_tone_bass_and_treble() {
    let (mid, side): (Vec<_>, Vec<_>) = (0..RATE * 3)
        .map(|i| {
            let panned = 0.26 * tone(i, 330.);
            let lead = 0.13 * tone(i, 440.) + 0.08 * tone(i, 880.) + 0.06 * tone(i, 1320.);
            let extremes = 0.23 * tone(i, 98.) + 0.20 * tone(i, 3300.);
            (panned + lead + extremes, panned)
        })
        .unzip();
    let result = transcribe_mix(&mid, Some(&side), RATE, &Options::default()).unwrap();
    let sustained: f64 = result
        .events
        .iter()
        .filter(|e| e.pitch == 69)
        .map(|e| e.stop - e.start)
        .sum();
    assert!(sustained > 2.8, "{:?}", result.events);
    assert!(result.score.vocal);
    assert!(result.abc.contains("L:1/16\n"));
    assert_eq!(result.omitted_events, 0);
}

#[test]
fn default_preserves_low_pitches_and_only_explicit_octaves_transpose() {
    let x: Vec<_> = (0..RATE * 5)
        .map(|i| {
            if i % (RATE / 2) < RATE / 3 {
                tone(i, 220.) * 0.7
            } else {
                0.
            }
        })
        .collect();
    let opts = Options {
        meter: 2,
        bpm: Some(120.),
        ..Default::default()
    };
    let concert = transcribe(&x, RATE, &opts).unwrap();
    let shifted = transcribe(
        &x,
        RATE,
        &Options {
            octave: Some(1),
            ..opts
        },
    )
    .unwrap();
    assert_eq!(shifted.written_octaves, 1);
    assert_eq!(concert.written_octaves, 0);
    assert_eq!(shifted.events.len(), 10);
    assert_eq!(shifted.score.notes.len(), 10);
    assert_eq!(concert.score.notes.len(), 10);
    for ((e, a), b) in shifted
        .events
        .iter()
        .zip(&shifted.score.notes)
        .zip(&concert.score.notes)
    {
        assert_eq!(e.pitch, 57);
        assert_eq!(b.pitch, e.pitch);
        assert_eq!(a.pitch, b.pitch + 12);
        assert_eq!(
            (a.start_pulse, a.duration_pulses),
            (b.start_pulse, b.duration_pulses)
        );
    }
    assert_eq!(concert.abc.matches("V: Vocal\n").count(), 2);
    assert_eq!(concert.abc.matches("V: Ins\n").count(), 2);
    assert!(concert.abc.ends_with("V: Ins\nz8 |\n"));
}

#[test]
fn instrumental_keeps_low_pitches_and_the_finer_grid() {
    let x: Vec<_> = (0..RATE * 2).map(|i| tone(i, 110.)).collect();
    let opts = Options {
        vocal: false,
        bpm: Some(120.),
        ..Default::default()
    };
    let out = transcribe(&x, RATE, &opts).unwrap();
    assert_eq!(out.written_octaves, 0);
    assert!(out.abc.contains("L:1/32\n"));
    assert!(out.abc.contains("V: Vocal\nz32 |\nV: Ins\n"));
    assert!(out.score.notes.iter().all(|n| n.pitch == 45));
}

#[test]
fn bad_side_channels_and_octave_overrides_are_rejected() {
    let x = vec![0.; RATE as usize];
    let mut y = x.clone();
    y[5] = f32::NAN;
    for side in [&x[1..], &y[..]] {
        assert!(
            transcribe_mix(&x, Some(side), RATE, &Options::default())
                .unwrap_err()
                .contains("side channel")
        );
    }
    for octave in [-3, 3] {
        let opt = Options {
            octave: Some(octave),
            ..Default::default()
        };
        assert!(transcribe(&x, RATE, &opt).unwrap_err().contains("octave"));
    }
}

#[test]
fn decimal_tempo_at_an_exact_bar_boundary_does_not_append_a_bar() {
    let x: Vec<_> = (0..RATE * 50)
        .map(|i| if i < RATE * 2 { tone(i, 440.) } else { 0. })
        .collect();
    let opt = Options {
        bpm: Some(110.4),
        ..Default::default()
    };
    let result = transcribe(&x, RATE, &opt).unwrap();
    assert_eq!(result.score.end_pulse, 23 * 4 * PPQN);
    assert_eq!(result.abc.matches('|').count(), 2 * 23);
}
