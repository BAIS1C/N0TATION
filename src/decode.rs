//! Local recording decoder. Codex Desktop GPT-6 (gpt-6).

use std::{fs::File, io::ErrorKind, path::Path};
use symphonia::core::{
    audio::{AudioBufferRef, Layout, SampleBuffer, Signal},
    errors::Error,
    formats::FormatOptions,
    io::{MediaSource, MediaSourceStream},
    probe::Hint,
};
use symphonia::default::{get_codecs, get_probe};

const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_SECONDS: usize = 600;

/// PCM at the recording's original sampling rate.
#[derive(Debug)]
pub struct Decoded {
    /// Arithmetic mean of the input channels.
    pub mono: Vec<f32>,
    /// Sample-aligned (left - right) / 2 for stereo recordings up to 96 kHz.
    pub side: Option<Vec<f32>>,
    /// Samples per second for both signals.
    pub sample_rate: u32,
}

/// Decode a single audio track to mono PCM and its original sample rate in Hz.
/// Accepts local files up to 256 MiB, lasting 1 to 600 seconds at 8 to 192 kHz.
/// The arithmetic mean of all channels preserves the signal's time origin.
pub fn decode(path: &Path) -> Result<(Vec<f32>, u32), String> {
    let pcm = read_file(path, false)?;
    Ok((pcm.mono, pcm.sample_rate))
}

/// Decode with the same limits as `decode` and preserve stereo differences
/// through 96 kHz. Other layouts and higher rates return mono alone.
pub fn decode_mix(path: &Path) -> Result<Decoded, String> {
    read_file(path, true)
}

fn read_file(path: &Path, keep_side: bool) -> Result<Decoded, String> {
    let file = File::open(path).map_err(|e| format!("Cannot open recording: {e}"))?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || !(1..=MAX_BYTES).contains(&meta.len()) {
        return Err("Choose a nonempty local file up to 256 MiB".into());
    }
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|x| x.to_str()) {
        hint.with_extension(ext);
    }
    read_stream(Box::new(file), &hint, keep_side)
}

fn read_stream(
    source: Box<dyn MediaSource>,
    hint: &Hint,
    keep_side: bool,
) -> Result<Decoded, String> {
    let stream = MediaSourceStream::new(source, Default::default());
    let options = FormatOptions {
        enable_gapless: true,
        ..Default::default()
    };
    let mut reader = get_probe()
        .format(hint, stream, &options, &Default::default())
        .map_err(|e| format!("Cannot identify audio: {e}"))?
        .format;
    let codecs = get_codecs();
    let mut audio = reader
        .tracks()
        .iter()
        .filter(|t| codecs.get_codec(t.codec_params.codec).is_some());
    let track = audio.next().ok_or("No supported audio track")?;
    if audio.next().is_some() {
        return Err("Select a recording with one audio track".into());
    }
    let id = track.id;
    let params = &track.codec_params;
    if params
        .sample_rate
        .is_some_and(|r| !(8000..=192000).contains(&r))
    {
        return Err("Unsupported recording sample rate".into());
    }
    // Only use the header as a small allocation hint. Count actual decoded frames below.
    let mut mono = Vec::with_capacity(params.n_frames.unwrap_or(0).min(8_000_000) as usize);
    let mut side: Option<Vec<f32>> = None;
    let mut decoder = codecs
        .make(params, &Default::default())
        .map_err(|e| e.to_string())?;
    let mut signal = None;
    let mut scratch: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match reader.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(format!("Cannot read packet: {e}")),
        };
        if packet.track_id() != id {
            return Err("Unexpected track in recording".into());
        }
        let block = decoder
            .decode(&packet)
            .map_err(|e| format!("Cannot decode audio: {e}"))?;
        let spec = *block.spec();
        let channels = spec.channels.count();
        if !(8000..=192000).contains(&spec.rate) || channels == 0 {
            return Err("Invalid sample rate or channel layout".into());
        }
        if signal.replace(spec).is_some_and(|s| s != spec) {
            return Err("Audio format changed within the recording".into());
        }
        let frames = block.frames();
        if frames > MAX_SECONDS * spec.rate as usize - mono.len() {
            return Err("Recording exceeds 600 seconds".into());
        }
        if frames == 0 {
            continue;
        }
        if mono.is_empty()
            && keep_side
            && spec.rate <= 96_000
            && spec.channels == Layout::Stereo.into_channels()
        {
            side = Some(Vec::with_capacity(mono.capacity()));
        }
        // MP3 and AAC normally provide planar floats. Avoid an interleaved copy.
        match block {
            AudioBufferRef::F32(b) if channels == 1 => mono.extend_from_slice(b.chan(0)),
            AudioBufferRef::F32(b) if channels == 2 => {
                let pairs = b.chan(0).iter().zip(b.chan(1));
                if let Some(out) = &mut side {
                    out.extend(pairs.clone().map(|(&l, &r)| (l - r) * 0.5));
                }
                mono.extend(pairs.map(|(&l, &r)| (l + r) * 0.5));
            }
            other => {
                if scratch
                    .as_ref()
                    .is_none_or(|b| b.capacity() < frames * channels)
                {
                    scratch = Some(SampleBuffer::new(frames as u64, spec));
                }
                let buf = scratch.as_mut().ok_or("Missing sample buffer")?;
                buf.copy_interleaved_ref(other);
                if let Some(out) = &mut side {
                    out.extend(buf.samples().chunks_exact(2).map(|x| (x[0] - x[1]) * 0.5));
                }
                mono.extend(
                    buf.samples()
                        .chunks_exact(channels)
                        .map(|x| x.iter().sum::<f32>() / channels as f32),
                );
            }
        }
    }
    let rate = signal.ok_or("No audio packets")?.rate;
    if mono.len() < rate as usize {
        return Err("Recording must be at least one second".into());
    }
    if !mono
        .iter()
        .chain(side.as_deref().unwrap_or_default())
        .all(|x| x.is_finite())
    {
        return Err("Recording contains invalid PCM samples".into());
    }
    Ok(Decoded {
        mono,
        side,
        sample_rate: rate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn stereo_wav(rate: u32, frames: u32) -> Box<dyn MediaSource> {
        pcm_wav(rate, frames, &[16384, 0])
    }

    fn pcm_wav(rate: u32, frames: u32, frame: &[i16]) -> Box<dyn MediaSource> {
        let channels = frame.len() as u16;
        let align = channels * 2;
        let size = frames * u32::from(align);
        let mut w = b"RIFF".to_vec();
        w.extend((36 + size).to_le_bytes());
        w.extend(b"WAVEfmt \x10\0\0\0\x01\0");
        w.extend(channels.to_le_bytes());
        w.extend(rate.to_le_bytes());
        w.extend((rate * u32::from(align)).to_le_bytes());
        w.extend(align.to_le_bytes());
        w.extend(b"\x10\0data");
        w.extend(size.to_le_bytes());
        for _ in 0..frames {
            for sample in frame {
                w.extend(sample.to_le_bytes());
            }
        }
        Box::new(Cursor::new(w))
    }

    #[test]
    fn stereo_pcm_is_averaged_without_resampling() {
        let pcm = read_stream(stereo_wav(8000, 8000), &Hint::new(), false).unwrap();
        assert_eq!(pcm.sample_rate, 8000);
        assert_eq!(pcm.mono.len(), 8000);
        assert!(pcm.mono.iter().all(|x| (x - 0.25).abs() < 1e-5));
        assert!(pcm.side.is_none());
    }

    #[test]
    fn stereo_difference_retains_sign_and_alignment() {
        let input = pcm_wav(96_000, 96_000, &[-8192, 16384]);
        let pcm = read_stream(input, &Hint::new(), true).unwrap();
        let side = pcm.side.unwrap();
        assert_eq!(side.len(), pcm.mono.len());
        assert_eq!(side.len(), 96_000);
        assert!(pcm.mono.iter().all(|x| (x - 0.125).abs() < 1e-5));
        assert!(side.iter().all(|x| (x + 0.375).abs() < 1e-5));
    }

    #[test]
    fn mono_and_high_rate_stereo_omit_side() {
        for input in [pcm_wav(8000, 8000, &[8192]), stereo_wav(192_000, 192_000)] {
            let pcm = read_stream(input, &Hint::new(), true).unwrap();
            assert!(pcm.side.is_none());
            assert!(pcm.mono.iter().all(|x| (x - 0.25).abs() < 1e-5));
        }
    }

    #[test]
    fn rejects_short_slow_and_invalid_inputs() {
        assert!(read_stream(stereo_wav(8000, 7999), &Hint::new(), false).is_err());
        assert!(read_stream(stereo_wav(4000, 8000), &Hint::new(), false).is_err());
        let invalid = Box::new(Cursor::new(vec![0u8; 128]));
        assert!(read_stream(invalid, &Hint::new(), false).is_err());
    }
}
