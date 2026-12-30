//! End-to-end CLI checks with generated PCM. Codex Desktop GPT-6 (gpt-6).
#![cfg(feature = "decode")]

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::time::SystemTime;

const PARTS: [&str; 4] = ["vocals", "drums", "bass", "other"];

fn scratch(name: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("n0tation-{name}-{}-{stamp}", process::id()));
    fs::create_dir(&dir).unwrap();
    dir
}

fn wav(path: &Path, frames: u32, vocal: bool) {
    let mut bytes = Vec::from(*b"RIFF");
    bytes.extend((36 + 2 * frames).to_le_bytes());
    bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    bytes.extend(12_000_u32.to_le_bytes());
    bytes.extend(24_000_u32.to_le_bytes());
    bytes.extend(b"\x02\0\x10\0data");
    bytes.extend((2 * frames).to_le_bytes());
    for i in 0..frames {
        let gain = if !vocal {
            0.
        } else if (9_000..15_000).contains(&i) {
            400.
        } else {
            20_000.
        };
        let phase = std::f32::consts::TAU * 220. * i as f32 / 12_000.;
        bytes.extend(((gain * phase.sin()) as i16).to_le_bytes());
    }
    File::create_new(path).unwrap().write_all(&bytes).unwrap();
}

fn cli(input: &Path, out: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_n0tation"));
    cmd.env_remove("N0TATION_WEIGHTS").arg(input).arg(out);
    cmd
}

fn success(cmd: &mut Command) {
    let run = cmd.output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

fn read(dir: &Path, name: &str) -> serde_json::Value {
    serde_json::from_slice(&fs::read(dir.join(name)).unwrap()).unwrap()
}

fn midi(dir: &Path, name: &str) {
    let bytes = fs::read(dir.join(name)).unwrap();
    assert!(bytes.starts_with(b"MThd") && bytes.len() > 22);
}

#[test]
fn file_uses_sustain_and_preserves_score_options() {
    let dir = scratch("file");
    let input = dir.join("voice.wav");
    let out = dir.join("take");
    wav(&input, 24_000, true);
    success(cli(&input, &out).args(["--bpm", "120", "--title", "Test tone", "--meter", "3"]));
    let abc = fs::read_to_string(out.join("score.abc")).unwrap();
    for field in ["L:1/128", "T:Test tone", "Q:1/4=120", "M:3/4"] {
        assert!(abc.contains(field), "{abc}");
    }
    assert_eq!(read(&out, "analysis.json")["engine"], "sustain");
    let document = read(&out, "events.json");
    let events = document["events"].as_array().unwrap();
    assert!(events.len() >= 2);
    assert_eq!(events[0]["pitch"], 57);
    midi(&out, "score.mid");
}

#[test]
fn four_aligned_stems_bypass_separation_and_preserve_previous_output() {
    let dir = scratch("aligned");
    for part in PARTS {
        wav(&dir.join(format!("{part}.wav")), 24_000, part == "vocals");
    }
    let out = dir.join("score");
    let mut cmd = cli(&dir, &out);
    cmd.env("N0TATION_WEIGHTS", dir.join("missing"));
    success(&mut cmd);
    midi(&out, "full.mid");
    for part in PARTS {
        midi(&out, &format!("{part}.mid"));
        let lane = read(&out, &format!("{part}.json"));
        assert_eq!(lane["part"], part);
        assert!(lane["events"].is_array());
    }
    let phrases = read(&out, "phrases.json");
    assert!(!phrases["phrases"].as_array().unwrap().is_empty());
    let before = fs::read(out.join("analysis.json")).unwrap();
    assert!(!cmd.output().unwrap().status.success());
    assert_eq!(fs::read(out.join("analysis.json")).unwrap(), before);
}

#[test]
fn even_one_missing_sample_rejects_the_set_before_writing() {
    let dir = scratch("unaligned");
    for part in PARTS {
        let frames = if part == "other" { 23_999 } else { 24_000 };
        wav(&dir.join(format!("{part}.wav")), frames, part == "vocals");
    }
    let out = dir.join("score");
    assert!(!cli(&dir, &out).output().unwrap().status.success());
    assert!(!out.exists());
}

#[test]
fn missing_explicit_weights_do_not_fall_back_or_create_output() {
    let dir = scratch("weights");
    let input = dir.join("voice.wav");
    let out = dir.join("take");
    wav(&input, 24_000, true);
    let run = cli(&input, &out)
        .arg("--weights")
        .arg(dir.join("missing"))
        .output()
        .unwrap();
    assert!(!run.status.success());
    assert!(!out.exists());
}

#[test]
fn guided_audio_uses_sustain_and_instrumental_keeps_its_grid() {
    let dir = scratch("modes");
    let input = dir.join("voice.wav");
    wav(&input, 24_000, true);
    let guided = dir.join("guided");
    success(
        cli(&input, &guided)
            .env("N0TATION_WEIGHTS", dir.join("missing"))
            .arg("--vocal-stem")
            .arg(&input)
            .arg("--treble"),
    );
    let info = read(&guided, "analysis.json");
    assert_eq!(info["engine"], "sustain");
    assert_eq!(info["vocal_stem"], true);
    assert_eq!(info["treble"], true);
    let ins = dir.join("instrumental");
    success(
        cli(&input, &ins)
            .env("N0TATION_WEIGHTS", dir.join("missing"))
            .arg("--instrumental"),
    );
    assert_eq!(read(&ins, "analysis.json")["engine"], "instrumental");
    assert!(
        fs::read_to_string(ins.join("score.abc"))
            .unwrap()
            .contains("L:1/32")
    );
}

#[test]
fn configured_separator_can_be_skipped_but_never_fails_silently() {
    let dir = scratch("configured");
    let input = dir.join("voice.wav");
    wav(&input, 24_000, true);
    let out = dir.join("score");
    let missing = dir.join("missing");
    let mut cmd = cli(&input, &out);
    cmd.env("N0TATION_WEIGHTS", &missing);
    assert!(!cmd.output().unwrap().status.success());
    assert!(!out.exists());
    success(cmd.arg("--no-separate"));
    let info = read(&out, "analysis.json");
    assert_eq!(info["engine"], "sustain");
    let phrases = read(&out, "phrases.json");
    assert_eq!(phrases["source"], "events.json");
    assert!(!phrases["phrases"].as_array().unwrap().is_empty());
}

#[test]
fn silent_vocal_stem_prevents_partial_score() {
    let dir = scratch("silent");
    for part in PARTS {
        wav(&dir.join(format!("{part}.wav")), 24_000, part == "other");
    }
    let out = dir.join("score");
    let run = cli(&dir, &out).output().unwrap();
    assert!(!run.status.success());
    assert!(String::from_utf8_lossy(&run.stderr).contains("silent vocal stem"));
    assert!(!out.exists());
}
