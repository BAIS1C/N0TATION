// Codex Desktop GPT-6 (gpt-6), 30 Dec 2026 SGT.
// N0TATION 688566d, docs/architecture.md §Export. Independent four-part trial.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::Path;

const PPQ: u16 = 960;
const MAX_DELTA: u32 = 0x0fff_ffff;
// Track name, zero-based channel and optional zero-based General MIDI program.
// Percussion uses channel 10. The other programs are choir, bass and piano.
const LANES: [(&str, u8, Option<u8>); 4] = [
    ("vocals", 0, Some(52)),
    ("drums", 9, None),
    ("bass", 1, Some(33)),
    ("other", 2, Some(0)),
];

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, message)
}

fn delta(out: &mut Vec<u8>, n: u32) {
    debug_assert!(n <= MAX_DELTA);
    for shift in [21, 14, 7] {
        if n >> shift != 0 {
            out.push(((n >> shift) as u8 & 0x7f) | 0x80);
        }
    }
    out.push((n & 0x7f) as u8);
}

fn named_track(name: &str) -> Vec<u8> {
    let mut data = vec![0, 0xff, 0x03, name.len() as u8];
    data.extend_from_slice(name.as_bytes());
    data
}

fn end_track(out: &mut Vec<u8>, remaining: u32) {
    delta(out, remaining);
    out.extend_from_slice(&[0xff, 0x2f, 0]);
}

struct Clock {
    tempo: u32,
    end: u32,
    duration: f64,
    ticks_per_second: f64,
}

impl Clock {
    fn new(bpm: f64, duration: f64) -> io::Result<Self> {
        let micros = (60_000_000. / bpm).round();
        if !(1.0..=16_777_215.).contains(&micros) || !duration.is_finite() || duration <= 0. {
            return Err(invalid("Unrepresentable tempo or duration"));
        }
        // The file stores a whole number of microseconds per quarter. Use that
        // exact value for the sample-zero clock, including trailing silence.
        let ticks_per_second = f64::from(PPQ) * 1e6 / micros;
        let last = (duration * ticks_per_second).round().max(1.);
        if last > f64::from(MAX_DELTA) {
            return Err(invalid("Duration exceeds one MIDI delta"));
        }
        Ok(Self {
            tempo: micros as u32,
            end: last as u32,
            duration,
            ticks_per_second,
        })
    }

    fn conductor(&self) -> Vec<u8> {
        let mut out = named_track("Conductor");
        out.extend_from_slice(&[0, 0xff, 0x51, 3]);
        out.extend_from_slice(&self.tempo.to_be_bytes()[1..]);
        end_track(&mut out, self.end);
        out
    }

    fn track(&self, lane: usize, notes: &[(f64, f64, u8)]) -> io::Result<Vec<u8>> {
        let (name, ch, program) = LANES[lane];
        let mut out = named_track(name);
        if let Some(p) = program {
            out.extend_from_slice(&[0, 0xc0 | ch, p]);
        }
        let mut spans = Vec::<(u8, u32, u32)>::with_capacity(notes.len());
        for &(start, stop, pitch) in notes {
            if !start.is_finite() || !stop.is_finite() || stop <= start || pitch > 127 {
                return Err(invalid("Invalid MIDI note time or pitch"));
            }
            if start >= self.duration || stop <= 0. {
                continue;
            }
            let tick = |t: f64| (t.clamp(0., self.duration) * self.ticks_per_second).round() as u32;
            let on = tick(start).min(self.end - 1);
            let off = tick(stop).clamp(on + 1, self.end);
            spans.push((pitch, on, off));
        }
        spans.sort_unstable();
        // A same-key reattack releases the previous note immediately. Coalesce
        // attacks that round to one tick, retaining their longest release.
        let mut edges = Vec::with_capacity(2 * spans.len());
        let mut iter = spans.into_iter().peekable();
        while let Some((pitch, on, mut off)) = iter.next() {
            while let Some(&(other, next, release)) = iter.peek() {
                if other != pitch {
                    break;
                }
                if next != on {
                    off = off.min(next);
                    break;
                }
                off = off.max(release);
                iter.next();
            }
            edges.push((on, 0x90 | ch, pitch, 90));
            edges.push((off, 0x80 | ch, pitch, 0));
        }
        // MIDI status order places note-offs before note-ons at a shared tick.
        edges.sort_unstable();
        let mut cursor = 0;
        for (at, status, pitch, velocity) in edges {
            delta(&mut out, at - cursor);
            out.extend_from_slice(&[status, pitch, velocity]);
            cursor = at;
        }
        end_track(&mut out, self.end - cursor);
        Ok(out)
    }
}

fn write_file(path: &Path, conductor: &[u8], tracks: &[Vec<u8>]) -> io::Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(b"MThd\0\0\0\x06\0\x01")?;
    file.write_all(&((tracks.len() + 1) as u16).to_be_bytes())?;
    file.write_all(&PPQ.to_be_bytes())?;
    for data in std::iter::once(conductor).chain(tracks.iter().map(Vec::as_slice)) {
        file.write_all(b"MTrk")?;
        file.write_all(&(data.len() as u32).to_be_bytes())?;
        file.write_all(data)?;
    }
    file.flush()
}

/// Write Type 1 files on a shared tempo clock. Input spans are in absolute
/// seconds. Clip valid spans to the recording and preserve empty lanes.
/// Refuse existing destinations. Write full.mid last, after the four lanes.
pub fn render(
    dir: &Path,
    bpm: f64,
    duration: f64,
    parts: &[(&str, &[(f64, f64, u8)])],
) -> io::Result<()> {
    if parts.len() != LANES.len() || parts.iter().zip(LANES).any(|(p, cfg)| p.0 != cfg.0) {
        return Err(invalid("Expected vocals, drums, bass, other in order"));
    }
    let clock = Clock::new(bpm, duration)?;
    let conductor = clock.conductor();
    let tracks: Vec<_> = parts
        .iter()
        .enumerate()
        .map(|(i, part)| clock.track(i, part.1))
        .collect::<io::Result<_>>()?;
    if tracks.iter().any(|t| t.len() > u32::MAX as usize) {
        return Err(invalid("MIDI track exceeds the chunk size limit"));
    }
    let paths = LANES.map(|lane| dir.join(format!("{}.mid", lane.0)));
    let full = dir.join("full.mid");
    fs::create_dir_all(dir)?;
    for path in paths.iter().chain(std::iter::once(&full)) {
        match fs::symlink_metadata(path) {
            Ok(_) => {
                return Err(io::Error::new(
                    ErrorKind::AlreadyExists,
                    path.display().to_string(),
                ));
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }
    for (path, track) in paths.iter().zip(&tracks) {
        write_file(path, &conductor, std::slice::from_ref(track))?;
    }
    write_file(&full, &conductor, &tracks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch() -> std::path::PathBuf {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("midi-trial-{}-{id}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    fn chunks(file: &[u8]) -> Vec<&[u8]> {
        assert_eq!(&file[..10], b"MThd\0\0\0\x06\0\x01");
        assert_eq!(&file[12..14], &[0x03, 0xc0]);
        let count = u16::from_be_bytes([file[10], file[11]]);
        let mut file = &file[14..];
        let mut tracks = Vec::new();
        for _ in 0..count {
            assert_eq!(&file[..4], b"MTrk");
            let len = u32::from_be_bytes(file[4..8].try_into().unwrap()) as usize;
            tracks.push(&file[8..8 + len]);
            file = &file[8 + len..];
        }
        assert!(file.is_empty());
        tracks
    }

    fn timeline(data: &[u8]) -> (u32, Vec<(u32, u8, u8)>) {
        let mut events = Vec::new();
        let mut cursor = 0;
        let mut i = 0;
        loop {
            let mut d = 0u32;
            loop {
                let b = data[i];
                i += 1;
                d = (d << 7) | u32::from(b & 127);
                if b < 128 {
                    break;
                }
            }
            cursor += d;
            match data[i] {
                0xff if data[i + 1] == 0x2f => {
                    assert_eq!(&data[i..], &[0xff, 0x2f, 0]);
                    return (cursor, events);
                }
                0xff => i += 3 + data[i + 2] as usize,
                0xc0..=0xcf => i += 2,
                0x80..=0x9f => {
                    events.push((cursor, data[i], data[i + 1]));
                    i += 3;
                }
                _ => panic!("invalid event"),
            }
        }
    }

    #[test]
    fn same_ticks_names_and_tracks_in_all_five_files() {
        let dir = scratch();
        let vocals = [(0.5, 1.1, 60), (0.0, 1.3, 60), (0.5, 0.7, 60)];
        let drums = [(0.25, 0.26, 36)];
        let chord = [(0., 2.3, 62), (0., 2., 65)];
        let parts: [(&str, &[(f64, f64, u8)]); 4] = [
            ("vocals", &vocals),
            ("drums", &drums),
            ("bass", &[]),
            ("other", &chord),
        ];
        render(&dir, 120., 2., &parts).unwrap();
        let full = fs::read(dir.join("full.mid")).unwrap();
        let tracks = chunks(&full);
        assert_eq!(tracks.len(), 5);
        assert!(
            tracks[0]
                .windows(6)
                .any(|w| w == [0xff, 0x51, 3, 7, 161, 32])
        );
        for t in &tracks {
            assert_eq!(timeline(t).0, 3840);
        }
        for (i, (name, _)) in parts.iter().enumerate() {
            let data = fs::read(dir.join(format!("{name}.mid"))).unwrap();
            assert_eq!(chunks(&data), [tracks[0], tracks[i + 1]]);
            assert!(
                tracks[i + 1]
                    .windows(name.len())
                    .any(|w| w == name.as_bytes())
            );
        }
        assert_eq!(
            timeline(tracks[1]).1,
            [
                (0, 0x90, 60),
                (960, 0x80, 60),
                (960, 0x90, 60),
                (2112, 0x80, 60)
            ]
        );
        assert_eq!(timeline(tracks[2]).1, [(480, 0x99, 36), (499, 0x89, 36)]);
        assert!(timeline(tracks[3]).1.is_empty());
        assert_eq!(timeline(tracks[4]).1.len(), 4);
        assert_eq!(
            render(&dir, 120., 2., &parts).unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(dir.join("full.mid")).unwrap(), full);
    }

    #[test]
    fn preflight_and_invalid_input_leave_no_partial_lanes() {
        let dir = scratch();
        let mut parts: [(&str, &[(f64, f64, u8)]); 4] = [
            ("vocals", &[]),
            ("drums", &[]),
            ("bass", &[]),
            ("other", &[]),
        ];
        assert!(render(&dir, 0., 2., &parts).is_err());
        assert!(render(&dir, 120., f64::NAN, &parts).is_err());
        parts[3] = ("other", &[(1., 2., 128)]);
        assert!(render(&dir, 120., 2., &parts).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        parts[3] = ("other", &[]);
        File::create_new(dir.join("other.mid"))
            .unwrap()
            .write_all(b"prior")
            .unwrap();
        assert_eq!(
            render(&dir, 120., 2., &parts).unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        assert_eq!(fs::read(dir.join("other.mid")).unwrap(), b"prior");
    }

    #[test]
    fn long_fractional_clock_and_subtick_note() {
        let clock = Clock::new(133.1, 7700.123).unwrap();
        let t = clock.track(2, &[(7700.12299, 7700.123, 33)]).unwrap();
        let (end, edges) = timeline(&t);
        assert_eq!(end, clock.end);
        assert_eq!(edges, [(end - 1, 0x91, 33), (end, 0x81, 33)]);
        let secs = f64::from(end) / 960. * f64::from(clock.tempo) / 1e6;
        assert!((secs - clock.duration).abs() < 0.5 / clock.ticks_per_second);
        let mut max = vec![];
        delta(&mut max, MAX_DELTA);
        assert_eq!(max, [0xff, 0xff, 0xff, 0x7f]);
    }
}
