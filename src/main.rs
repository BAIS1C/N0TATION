//! N0TATION command-line interface. Codex Desktop GPT-6 (gpt-6).
#![forbid(unsafe_code)]
use n0tation::{Decoded, Options, decode, decode_mix, transcribe_mix, transcribe_with_vocal_stem};
use serde_json::json;
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Instant,
};
const USAGE: &str = "n0tation INPUT [NEW_DIRECTORY] [--treble] [--vocal|--instrumental] [--vocal-stem FILE] [--octave -2..2] [--bpm 40..240] [--meter 2|3|4] [--title TEXT]";
fn save(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let mut f = fs::File::create_new(dir.join(name)).map_err(|e| format!("{name}: {e}"))?;
    f.write_all(bytes)
        .and_then(|()| f.sync_all())
        .map_err(|e| format!("{name}: {e}"))
}
fn run() -> Result<(), String> {
    let start = Instant::now();
    let mut args = env::args_os().skip(1).peekable();
    let Some(input) = args.next() else {
        return Err(USAGE.into());
    };
    if input == "--help" || input == "-h" {
        println!(
            "N0TATION {}\n{USAGE}\n\nOutputs score.abc, score.mid, analysis.json and events.json.\nDefault directory: INPUT.n0tation. Existing directories are left alone.\nVocal is the default. Detected pitches are preserved unless you set --octave.\n--treble favours a moving upper register. --instrumental selects the instrumental tracker.\n--vocal-stem FILE follows an aligned vocal track while reading tempo and harmony from INPUT.\nDefault meter is 4/4. BPM is estimated unless specified.",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    if input == "--version" || input == "-V" {
        println!("N0TATION {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let dir = if args
        .peek()
        .is_some_and(|s| !s.to_string_lossy().starts_with('-'))
    {
        PathBuf::from(args.next().unwrap())
    } else {
        let mut dst = input.clone();
        dst.push(".n0tation");
        PathBuf::from(dst)
    };
    let mut opt = Options::default();
    let mut stem_path = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--treble") => opt.treble = true,
            Some("--vocal") => opt.vocal = true,
            Some("--instrumental") => opt.vocal = false,
            Some("--vocal-stem") => {
                stem_path = Some(PathBuf::from(
                    args.next().ok_or("Expected --vocal-stem FILE")?,
                ));
            }
            Some("--octave") => {
                opt.octave = Some(
                    args.next()
                        .and_then(|s| s.to_str()?.parse().ok())
                        .ok_or("Expected --octave -2 to 2")?,
                )
            }
            Some("--bpm") => {
                opt.bpm = Some(
                    args.next()
                        .and_then(|s| s.to_str()?.parse().ok())
                        .ok_or("Expected --bpm NUMBER")?,
                )
            }
            Some("--meter") => {
                opt.meter = args
                    .next()
                    .and_then(|s| s.to_str()?.parse().ok())
                    .ok_or("Expected --meter 2, 3 or 4")?
            }
            Some("--title") => {
                opt.title = args
                    .next()
                    .and_then(|s| s.into_string().ok())
                    .ok_or("Expected --title TEXT")?
            }
            _ => {
                return Err(format!(
                    "Unknown option: {}\n{USAGE}",
                    arg.to_string_lossy()
                ));
            }
        }
    }
    if dir.try_exists().map_err(|e| e.to_string())? {
        return Err("Choose a new output directory".into());
    }
    if !opt.vocal && stem_path.is_some() {
        return Err("A vocal stem requires vocal mode".into());
    }
    let audio = if opt.vocal && stem_path.is_none() {
        decode_mix(Path::new(&input))?
    } else {
        let (mono, sample_rate) = decode(Path::new(&input))?;
        Decoded {
            mono,
            side: None,
            sample_rate,
        }
    };
    let rate = audio.sample_rate;
    let stem = stem_path.as_deref().map(decode).transpose()?;
    let decoded = start.elapsed();
    let take = if let Some((vocals, vocal_rate)) = &stem {
        transcribe_with_vocal_stem(&audio.mono, rate, vocals, *vocal_rate, &opt)?
    } else {
        transcribe_mix(&audio.mono, audio.side.as_deref(), rate, &opt)?
    };
    let analysed = start.elapsed();
    let s = &take.score;
    let summary = json!({
        "product":"N0TATION","version":env!("CARGO_PKG_VERSION"),
        "duration_s":take.duration_seconds,"sample_rate":rate,"ppqn":n0tation::PPQN,
        "written_octaves":take.written_octaves,"stereo_focus":opt.vocal && audio.side.is_some(),
        "vocal_stem":stem.is_some(),
        "treble":opt.treble,"voice":if opt.vocal{"Vocal"}else{"Ins"},
        "bpm":(f64::from(s.bpm)*10.).round()/10.,"meter":format!("{}/4",s.meter),"key":s.key,"notes":s.notes.len(),
        "chords":s.chords.len(),"grid_collisions_omitted":take.omitted_events,
        "partial":take.omitted_events>0,"detected_events":take.events.len(),
        "jumps_over_octave":s.notes.windows(2).filter(|p|p[0].pitch.abs_diff(p[1].pitch)>12).count(),
        "tuning_semitones":take.tuning_semitones,
        "decode_s":decoded.as_secs_f64(),"transcribe_s":(analysed-decoded).as_secs_f64()
    });
    let pretty = serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?;
    let events =
        serde_json::to_vec(&json!({"events":take.events,"score":s})).map_err(|e| e.to_string())?;
    if let Some(parent) = dir.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    save(&dir, "score.abc", take.abc.as_bytes())?;
    save(&dir, "score.mid", &take.midi)?;
    save(&dir, "events.json", &events)?;
    save(&dir, "analysis.json", pretty.as_bytes())?;
    println!("{pretty}");
    if take.omitted_events > 0 {
        eprintln!(
            "Partial score: {} grid collisions. Raw detections are in events.json.",
            take.omitted_events
        );
    }
    eprintln!(
        "Wrote {} in {:.3} s",
        dir.display(),
        start.elapsed().as_secs_f64()
    );
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("n0tation: {e}");
            ExitCode::FAILURE
        }
    }
}
