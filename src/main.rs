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
const USAGE: &str = "n0tation INPUT [NEW_DIRECTORY] [--weights DIR] [--runs N] [--no-separate]
         [--treble] [--vocal|--instrumental] [--vocal-stem FILE]
         [--octave -2..2] [--bpm 40..240] [--meter 2|3|4] [--title TEXT]";
const HELP: &str = "
A file produces a Sustain vocal score on a 1/128 grid without requiring a model.
A folder with vocals.wav, drums.wav, bass.wav and other.wav produces four
annotated parts, full.mid, score.abc, score.mid and timing data.

For local Stem Fission Small separation use --weights DIR or N0TATION_WEIGHTS
with a stereo 44.1 kHz WAV (8 to 600 seconds). Requires CUDA BF16, compatible
Python packages and both verified checkpoints. Set N0TATION_PYTHON to the
interpreter path if needed. --runs N reuses the loaded model for N takes.
--no-separate skips configured weights. Existing stems never invoke Python.

Single-file scoring options:
  --vocal             Sustain vocal tracking (default)
  --vocal-stem FILE   Follow an aligned vocal using the mix for harmony
  --instrumental      Instrumental pitch tracking (1/32 grid)
  --treble            Prefer the moving upper register
  --octave -2..2      Written shift only (default 0)
  --bpm 40..240       Supply one tempo instead of estimating
  --meter 2|3|4       Quarter notes per bar (default 4)
  --title TEXT        Single-line ABC title
Default output is INPUT.n0tation. Existing output folders are never reused.";

// Keep the Python boundary limited to the optional local CUDA separator.
// Pass paths as distinct arguments and embed the runner for installed binaries.
fn separate(input: &Path, out: &Path, weights: &Path, runs: u32) -> Result<(), String> {
    if !input.is_file() || !weights.is_dir() {
        return Err(
            "Supply an existing stereo WAV and a local Stem Fission Small weights directory".into(),
        );
    }
    let python = env::var_os("N0TATION_PYTHON").unwrap_or_else(|| {
        if cfg!(windows) {
            "python".into()
        } else {
            "python3".into()
        }
    });
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let status = std::process::Command::new(python)
        .args(["-B", "-P", "-c", include_str!("separate.py")])
        .arg("--weights")
        .arg(weights)
        .arg("--lines")
        .arg(exe)
        .arg("--runs")
        .arg(runs.to_string())
        .arg("--")
        .arg(input)
        .arg(out)
        .env_remove("N0TATION_WEIGHTS")
        .status()
        .map_err(|e| {
            format!("Cannot start Python for Stem Fission Small ({e}). Set N0TATION_PYTHON.")
        })?;
    if !status.success() {
        return Err(format!(
            "Local Stem Fission Small pipeline failed ({status})"
        ));
    }
    Ok(())
}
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
        println!("N0TATION {}\n{USAGE}\n{HELP}", env!("CARGO_PKG_VERSION"));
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
    let mut weights = None;
    let mut runs = None;
    let mut no_separate = false;
    let mut score_flag = None;
    while let Some(arg) = args.next() {
        if !matches!(
            arg.to_str(),
            Some("--weights" | "--runs" | "--no-separate" | "--vocal")
        ) {
            score_flag = Some(arg.clone());
        }
        match arg.to_str() {
            Some("--weights") => {
                weights = Some(PathBuf::from(args.next().ok_or("Expected --weights DIR")?))
            }
            Some("--runs") => {
                runs = Some(
                    args.next()
                        .and_then(|s| s.to_str()?.parse::<u32>().ok())
                        .filter(|&n| n > 0)
                        .ok_or("Expected --runs N with N greater than zero")?,
                )
            }
            Some("--no-separate") => no_separate = true,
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
    let input = Path::new(&input);
    if input.is_dir() {
        if weights.is_some() || runs.is_some() || score_flag.is_some() {
            return Err("An aligned stem folder uses its own tempo and parts. Supply just INPUT and NEW_DIRECTORY.".into());
        }
        let summary = n0tation::parts::transcribe(input, &dir).map_err(|e| e.to_string())?;
        println!("{summary}");
        return Ok(());
    }
    if no_separate && weights.is_some() {
        return Err("Choose --weights or --no-separate".into());
    }
    if weights.is_none() && !no_separate && opt.vocal && stem_path.is_none() {
        weights = env::var_os("N0TATION_WEIGHTS")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from);
    }
    if let Some(folder) = weights {
        if let Some(arg) = score_flag {
            return Err(format!(
                "{} is for single-file scoring. Use --no-separate for that mode.",
                arg.to_string_lossy()
            ));
        }
        return separate(input, &dir, &folder, runs.unwrap_or(1));
    }
    if runs.is_some() {
        return Err("--runs requires Stem Fission Small weights".into());
    }
    let audio = if opt.vocal && stem_path.is_none() {
        decode_mix(input)?
    } else {
        let (mono, sample_rate) = decode(input)?;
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
    let take = if opt.vocal {
        take.fine_vocal_score()?
    } else {
        take
    };
    let analysed = start.elapsed();
    let s = &take.score;
    let summary = json!({
        "product":"N0TATION","engine":if opt.vocal{"sustain"}else{"instrumental"},"grid":if opt.vocal{128}else{32},"version":env!("CARGO_PKG_VERSION"),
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
    if opt.vocal {
        let groups = n0tation::parts::regions(&take.events, "events.json");
        let index = serde_json::to_vec_pretty(&groups).map_err(|e| e.to_string())?;
        save(&dir, "phrases.json", &index)?;
    }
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
