//! Offline four-stem transcription experiment. Codex Desktop GPT-6 (gpt-6).
//! Uses N0TATION at 688566d by path, independent of any comparison data.
//! See docs/architecture.md, Analysis and Export.
#![forbid(unsafe_code)]
mod articulation;
mod attacks;
mod breath;
mod contour;
mod decode_lead;
#[path = "../../../src/dsp.rs"]
mod dsp;
#[path = "../../../src/export.rs"]
mod export;
#[path = "../../../src/grid.rs"]
mod grid;
#[path = "../../../src/harmony.rs"]
mod harmony;
#[path = "../../../src/melody.rs"]
mod melody;
mod midi;
mod partials;
mod period;
mod precise;
mod presence;
mod rhythm;
mod singer;
use n0tation::{Chord, Note, PPQN, Score};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::{env, fs, path::PathBuf, time::Instant};
type Line = Vec<(f64, f64, u8)>;

fn read(x: &Value) -> Line {
    x.as_array()
        .unwrap()
        .iter()
        .map(|n| {
            (
                n["start"].as_f64().unwrap(),
                n["end"].as_f64().unwrap(),
                n["pitch"].as_u64().unwrap() as u8,
            )
        })
        .collect()
}
fn precise_notes(events: &[melody::Event], bpm: f32, denominator: u64) -> (Vec<Note>, usize) {
    // Evaluate the same quantizer in a scaled timebase, then restore PPQN.
    assert!(matches!(denominator, 32 | 64 | 128 | 256));
    let scale = denominator / 32;
    let (mut notes, omitted) = grid::quantize(events, bpm * scale as f32, false);
    for note in &mut notes {
        note.start_pulse /= scale;
        note.duration_pulses /= scale;
    }
    (notes, omitted)
}
fn regions(events: &[melody::Event]) -> Value {
    let mut clips = Vec::new();
    let mut begin = 0;
    for (i, e) in events.iter().enumerate() {
        if i + 1 == events.len() || events[i + 1].start - e.stop >= 0.35 {
            clips.push(
                json!({"start":events[begin].start,"stop":e.stop,"index":begin,"count":i+1-begin}),
            );
            begin = i + 1;
        }
    }
    json!({"source":"vocals.json","index_base":0,"min_pause_s":0.35,"phrases":clips})
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let started = Instant::now();
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    if args.len() != 2 {
        return Err("usage: lines <stem folder or WAV> <new score folder>".into());
    }
    let dir = &args[0];
    let out = &args[1];
    if out.exists() {
        return Err("use a fresh result directory".into());
    }
    if dir.is_file() {
        let (signal, rate) = n0tation::decode(dir)?;
        if signal.iter().any(|v| !v.is_finite() || v.abs() > 16.) {
            return Err("non-finite or out-of-range audio".into());
        }
        let x = dsp::resample(&signal, rate);
        if x.len() < (dsp::RATE as usize) || x.iter().all(|v| *v == 0.0) {
            return Err("expected at least one second of non-silent audio".into());
        }
        let (seed, _) = melody::extract(&x, None, signal.len() as f64 / rate as f64, false, true);
        let baseline: Line = seed
            .notes
            .iter()
            .map(|n| (n.start, n.stop, n.pitch))
            .collect();
        let prev = attacks::refine(&x, dsp::RATE, &baseline, &[]);
        let stem: Vec<_> = prev
            .iter()
            .map(|&(start, stop, pitch)| json!({"start":start,"stop":stop,"pitch":pitch}))
            .collect();
        let events = decode_lead::detect(&x, &seed.notes);
        fs::create_dir(out)?;
        fs::write(
            out.join("baseline.json"),
            serde_json::to_vec(&json!({"events":seed.notes}))?,
        )?;
        fs::write(
            out.join("stem.json"),
            serde_json::to_vec(&json!({"events":stem}))?,
        )?;
        fs::write(
            out.join("candidate.json"),
            serde_json::to_vec(&json!({"events":events}))?,
        )?;
        return Ok(());
    }
    let dirs = ["vocals", "drums", "bass", "other"];
    let pcm: Vec<_> = dirs
        .par_iter()
        .map(|id| {
            let (mono, rs) = n0tation::decode(&dir.join(format!("{id}.wav")))?;
            if !mono.iter().all(|v| v.is_finite() && v.abs() <= 16.) {
                return Err(String::from("non-finite or out-of-range audio"));
            }
            Ok((mono.len(), rs, dsp::resample(&mono, rs)))
        })
        .collect::<Result<_, String>>()?;
    let duration = pcm[0].0 as f64 / pcm[0].1 as f64;
    if pcm.iter().any(|x| x.0 != pcm[0].0 || x.1 != pcm[0].1) || !(1.0..=600.0).contains(&duration)
    {
        return Err(
            "stems must have the same length and sample rate and last 1 to 600 seconds".into(),
        );
    }
    if pcm[0].2.iter().all(|sample| *sample == 0.0) {
        return Err("silent vocal stem".into());
    }
    let [v, d, b, o] = std::array::from_fn(|i| pcm[i].2.as_slice());
    let decoded = started.elapsed().as_secs_f64();
    // A sum of aligned stems supplies a weak pulse prior. Use the drums for the final grid.
    let ((vocal, _), ((instrument, mut spectra), prior)) = rayon::join(
        || melody::extract(v, None, duration, false, true),
        || {
            rayon::join(
                || melody::extract(o, None, duration, true, false),
                || {
                    let mix: Vec<_> = (0..v.len()).map(|i| v[i] + b[i] + o[i] + d[i]).collect();
                    let (onset, _) = melody::accompaniment(&mix);
                    let (candidate, strength) = grid::tempos(&melody::Analysis {
                        notes: vec![],
                        onset,
                        tuning: 0.,
                    })[0];
                    if strength > 0.08 { candidate } else { 120. }
                },
            )
        },
    );
    let extracted = started.elapsed().as_secs_f64();
    let (clock, lead) = rayon::join(
        || rhythm::analyze(d, b, dsp::RATE, prior as f64),
        || decode_lead::detect(v, &vocal.notes),
    );
    if lead.is_empty() {
        return Err("no pitched vocal lead detected".into());
    }
    let drums = read(&clock["drums"]);
    let bass = read(&clock["bass"]);
    let bpm = (clock["bpm"].as_f64().unwrap() * 10.).round() as f32 / 10.;
    let refined: Line = lead.iter().map(|n| (n.start, n.stop, n.pitch)).collect();
    let other: Line = instrument
        .notes
        .iter()
        .map(|n| (n.start, n.stop, n.pitch))
        .collect();
    // Fold low bass up to the chord detector's range as an extra vote, not a hard chord root.
    for &(start, end, pitch) in &bass {
        let mut p = pitch as usize;
        while p < 32 {
            p += 12
        }
        let last = spectra.len().min((end * 100.).round() as usize);
        for row in spectra[..last]
            .iter_mut()
            .skip((start * 100.).round() as usize)
        {
            let peak = row.iter().copied().fold(0f32, f32::max);
            row[p] += peak * 0.72;
        }
    }
    let basic_grid = (duration * f64::from(bpm) / 60. * 4.).ceil() as u64 * (PPQN / 4);
    let (key, chords) = harmony::estimate(&spectra, bpm, 4, basic_grid);
    let (notes, omitted) = precise_notes(&lead, bpm, 128);
    let end = basic_grid.max(notes.last().map_or(0, Note::end_pulse));
    let score = Score {
        title: "N0TATION Voice".into(),
        bpm,
        meter: 4,
        key,
        vocal: true,
        notes,
        chords,
        end_pulse: end,
    };
    let abc = precise::abc(&score, 128)?;
    let mut coarse = score.clone();
    let (coarse_notes, coarse_omitted) = grid::quantize(&lead, bpm, true);
    coarse.end_pulse = basic_grid.max(coarse_notes.last().map_or(0, Note::end_pulse));
    coarse.notes = coarse_notes;
    let abc16 = export::abc(&coarse)?;
    let detected = started.elapsed().as_secs_f64();
    fs::create_dir(out)?;
    fs::write(out.join("score.abc"), abc)?;
    fs::write(
        out.join("phrases.json"),
        serde_json::to_vec_pretty(&regions(&lead))?,
    )?;
    for div in [32, 64, 256] {
        let mut view = score.clone();
        view.notes = precise_notes(&lead, bpm, div).0;
        view.end_pulse = basic_grid.max(view.notes.last().map_or(0, Note::end_pulse));
        fs::write(
            out.join(format!("grid{div}.abc")),
            precise::abc(&view, div)?,
        )?;
    }
    fs::write(out.join("control16.abc"), abc16)?;
    let (old_notes, _) = grid::quantize(&vocal.notes, bpm, false);
    let mut original = score.clone();
    original.end_pulse = basic_grid.max(old_notes.last().map_or(0, Note::end_pulse));
    original.notes = old_notes;
    fs::write(out.join("baseline32.abc"), precise::abc(&original, 32)?)?;
    fs::write(out.join("score.mid"), export::midi(&score))?;
    fs::write(
        out.join("events.json"),
        serde_json::to_vec(&json!({"events":lead,"score":score}))?,
    )?;
    fs::write(
        out.join("unrefined.json"),
        serde_json::to_vec(&json!({"events":vocal.notes}))?,
    )?;
    fs::write(out.join("timeline.json"), serde_json::to_vec(&clock)?)?;
    let parts: [(&str, &[(f64, f64, u8)]); 4] = [
        ("vocals", &refined),
        ("drums", &drums),
        ("bass", &bass),
        ("other", &other),
    ];
    for (name, line) in parts {
        let ev: Vec<_> = line
            .iter()
            .map(|&(start, stop, pitch)| json!({"start":start,"stop":stop,"pitch":pitch}))
            .collect();
        let mut lane = json!({"part":name,"bpm":bpm,"duration_s":duration,"events":ev});
        if name == "other" {
            lane["chords"] = json!(score.chords);
            lane["ppqn"] = json!(PPQN);
        }
        fs::write(out.join(format!("{name}.json")), serde_json::to_vec(&lane)?)?;
    }
    midi::render(out, bpm as f64, duration, &parts)?;
    let summary = json!({"estimated_tuning":vocal.tuning,"duration_s":duration,"bpm":bpm,"sum_prior":prior,"key":score.key,
        "chords":score.chords.len(),"hits":drums.len(),"bass":bass.len(),"other":other.len(),
        "sixteenth_omitted":coarse_omitted,"vocal_original":vocal.notes.len(),"vocal_refined":lead.len(),"omitted":omitted,"written":score.notes.len(),
        "read_resample":decoded,"pitch_s":extracted-decoded,"combine_s":detected-extracted,
        "export_s":started.elapsed().as_secs_f64()-detected,"total_s":started.elapsed().as_secs_f64()});
    fs::write(
        out.join("analysis.json"),
        serde_json::to_vec_pretty(&summary)?,
    )?;
    println!("{summary}");
    Ok(())
}
