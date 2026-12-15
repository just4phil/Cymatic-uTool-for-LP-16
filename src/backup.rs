//! Renders a song into the stereo file (MP3 or WAV): every track goes to its
//! LP-16 output, each output adds to the left and the right side with the
//! gains of the backup mix (`crate::backup_mix`) times the song mix of the
//! song (`crate::mix::song_gains`, the uTool2 mixer values, like in the
//! rehearsal player). Samples beyond full scale are clipped at +-1.0 and
//! counted, so the report can warn.
//!
//! WAV: PCM 16 or 24 bit at 44.1 or 48 kHz; songs at another rate are
//! converted (`crate::resample`). 16 bit gets TPDF dither. Title, album and
//! track go into a LIST/INFO chunk (UTF-8).
//!
//! MP3: LAME, CBR 192 kbit/s, quality 0 (best), plain stereo (not
//! joint stereo: the two sides are unrelated mono mixes, the click must not
//! leak into the backing side). In front of the audio comes an ID3v2.3 tag
//! (title, album, track). The file is written atomically (`write_atomic`).

use crate::backup_mix::{BackupMix, ExportFormat, FileKind};
use crate::resample::Resampler;
use crate::mix::{song_gains, STRIPS};
use crate::{open_song_tracks, write_atomic, SongProject, WavReader};
use mp3lame_encoder::{max_required_buffer_size, Bitrate, Builder, DualPcm, FlushNoGap, Mode, Quality};
use std::io::Write;
use std::path::Path;

/// Frames read, mixed and encoded at once.
const BLOCK: usize = 4096;

/// The tags of one file (ID3 in an MP3, LIST/INFO in a WAV).
#[derive(Clone, Debug, Default)]
pub struct Tags {
    pub title: String,
    pub album: String,
    /// position in the playlist (1-based) and its length; 0 = no track
    pub track: usize,
    pub total: usize,
}

/// What happened while one song was rendered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SongReport {
    pub seconds: f64,
    /// highest sample before clipping, in dBFS (-inf for silence)
    pub peak_db: f32,
    /// samples (left and right counted separately) clipped at +-1.0
    pub clipped: u64,
    /// tracks left out, MIDI not included, nothing mixed, ...
    pub warnings: Vec<String>,
}

/// The mixing part, without encoding: reads all tracks block by block and
/// sums them into left and right.
pub struct Mixdown {
    tracks: Vec<(usize, WavReader)>,
    left_gain: [f32; STRIPS],
    right_gain: [f32; STRIPS],
    rate: u32,
    frames: u64,
    done: u64,
    scratch: Vec<f32>,
    peak: f32,
    clipped: u64,
    warnings: Vec<String>,
}

impl Mixdown {
    /// Open the tracks of `project` with the gains of `mix` x song mix.
    pub fn new(project: &SongProject, mix: &BackupMix) -> Mixdown {
        let opened = open_song_tracks(project);
        let (l, r) = mix.gains();
        let song = song_gains(project);
        let left_gain: [f32; STRIPS] = std::array::from_fn(|k| l[k] * song[k]);
        let right_gain: [f32; STRIPS] = std::array::from_fn(|k| r[k] * song[k]);
        let mut warnings = opened.warnings;
        if project.midi_path().is_some() {
            warnings.push(tr!("backup.midi_not_in_mp3").to_string());
        }
        // the length of the song: the longest track, also the silent ones
        let frames = opened.tracks.iter().map(|(_, r)| r.frames()).max().unwrap_or(0);
        // tracks that reach neither side need not be read
        let tracks: Vec<_> =
            opened.tracks.into_iter().filter(|(k, _)| left_gain[*k] > 0.0 || right_gain[*k] > 0.0).collect();
        if tracks.is_empty() {
            warnings.push(tr!("backup.silent").to_string());
        }
        Mixdown {
            tracks,
            left_gain,
            right_gain,
            rate: opened.rate,
            frames,
            done: 0,
            scratch: vec![0.0; BLOCK],
            peak: 0.0,
            clipped: 0,
            warnings,
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Mix the next block into `left` and `right` (resized to the frames
    /// of the block). Returns the number of frames, 0 at the end.
    pub fn next_block(&mut self, left: &mut Vec<f32>, right: &mut Vec<f32>) -> usize {
        let n = (self.frames - self.done).min(BLOCK as u64) as usize;
        left.clear();
        left.resize(n, 0.0);
        right.clear();
        right.resize(n, 0.0);
        if n == 0 {
            return 0;
        }
        for (k, reader) in self.tracks.iter_mut() {
            let got = reader.read(&mut self.scratch[..n]);
            let (gl, gr) = (self.left_gain[*k], self.right_gain[*k]);
            for (i, s) in self.scratch[..got].iter().enumerate() {
                left[i] += s * gl;
                right[i] += s * gr;
            }
        }
        for s in left.iter_mut().chain(right.iter_mut()) {
            let a = s.abs();
            if a > self.peak {
                self.peak = a;
            }
            if a > 1.0 {
                self.clipped += 1;
                *s = s.clamp(-1.0, 1.0);
            }
        }
        self.done += n as u64;
        n
    }

    /// Frames mixed so far.
    pub fn position(&self) -> u64 {
        self.done
    }

    fn report(self) -> SongReport {
        SongReport {
            seconds: if self.rate > 0 { self.frames as f64 / self.rate as f64 } else { 0.0 },
            peak_db: if self.peak > 0.0 { 20.0 * self.peak.log10() } else { f32::NEG_INFINITY },
            clipped: self.clipped,
            warnings: self.warnings,
        }
    }
}

/// The MP3 sample rate for a song rate: MPEG-1 has 32, 44.1 and 48 kHz;
/// other rates are resampled by LAME.
fn mp3_rate(rate: u32) -> u32 {
    match rate {
        32000 | 44100 | 48000 => rate,
        r if r % 11025 == 0 => 44100,
        _ => 48000,
    }
}

fn cancelled() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled")
}

/// Render `project` into `dest` in `format`. `progress` gets the fraction
/// done (0..1) after every block; when it returns false the export stops,
/// no file is left behind and the error kind is `Interrupted`.
pub fn render_song(
    project: &SongProject,
    mix: &BackupMix,
    format: &ExportFormat,
    tags: &Tags,
    dest: &Path,
    progress: &mut dyn FnMut(f64) -> bool,
) -> std::io::Result<SongReport> {
    match format.kind {
        FileKind::Mp3 => render_mp3(project, mix, tags, dest, progress),
        FileKind::Wav => render_wav(project, mix, format.wav_rate, format.wav_bits, tags, dest, progress),
    }
}

/// The MP3: LAME at the rate of the song (see `mp3_rate`).
fn render_mp3(
    project: &SongProject,
    mix: &BackupMix,
    tags: &Tags,
    dest: &Path,
    progress: &mut dyn FnMut(f64) -> bool,
) -> std::io::Result<SongReport> {
    let mut mixdown = Mixdown::new(project, mix);
    if mixdown.rate() == 0 {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, tr!("backup.no_rate")));
    }
    let mut encoder = encoder(mixdown.rate())?;
    let total = mixdown.frames().max(1) as f64;
    let (mut left, mut right) = (Vec::with_capacity(BLOCK), Vec::with_capacity(BLOCK));
    let mut mp3 = Vec::with_capacity(max_required_buffer_size(BLOCK));
    write_atomic(dest, |w| {
        w.write_all(&id3_tag(tags))?;
        loop {
            let n = mixdown.next_block(&mut left, &mut right);
            if n == 0 {
                break;
            }
            mp3.clear();
            encoder.encode_to_vec(DualPcm { left: &left, right: &right }, &mut mp3).map_err(lame_error)?;
            w.write_all(&mp3)?;
            if !progress(mixdown.position() as f64 / total) {
                return Err(cancelled());
            }
        }
        mp3.clear();
        mp3.reserve(7200);
        encoder.flush_to_vec::<FlushNoGap>(&mut mp3).map_err(lame_error)?;
        w.write_all(&mp3)
    })?;
    Ok(mixdown.report())
}

/// The WAV: PCM `bits` (16, 24) at `rate`; songs at another rate are
/// converted.
fn render_wav(
    project: &SongProject,
    mix: &BackupMix,
    rate: u32,
    bits: u16,
    tags: &Tags,
    dest: &Path,
    progress: &mut dyn FnMut(f64) -> bool,
) -> std::io::Result<SongReport> {
    let mut mixdown = Mixdown::new(project, mix);
    if mixdown.rate() == 0 {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, tr!("backup.no_rate")));
    }
    let mut resampler = if mixdown.rate() == rate {
        None
    } else {
        let r = Resampler::new(mixdown.rate(), rate).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, tr!("backup.cannot_resample", from = mixdown.rate(), to = rate))
        })?;
        Some(r)
    };
    let frames = resampler.as_ref().map(|r| r.output_frames(mixdown.frames())).unwrap_or(mixdown.frames());
    let mut pcm = Pcm::new(bits);
    let total = mixdown.frames().max(1) as f64;
    let (mut left, mut right) = (Vec::with_capacity(BLOCK), Vec::with_capacity(BLOCK));
    let (mut rl, mut rr) = (Vec::new(), Vec::new());
    let mut bytes = Vec::new();
    write_atomic(dest, |w| {
        w.write_all(&wav_header(rate, bits, frames, tags))?;
        let mut written = 0u64;
        // writes at most the frames the header announces
        let mut put = |l: &[f32], r: &[f32], w: &mut std::io::BufWriter<std::fs::File>| -> std::io::Result<u64> {
            let n = (l.len() as u64).min(frames - written) as usize;
            bytes.clear();
            pcm.encode(&l[..n], &r[..n], &mut bytes);
            written += n as u64;
            w.write_all(&bytes)?;
            Ok(frames - written)
        };
        let mut missing = frames;
        loop {
            let n = mixdown.next_block(&mut left, &mut right);
            if n == 0 {
                break;
            }
            match resampler.as_mut() {
                Some(rs) => {
                    rl.clear();
                    rr.clear();
                    rs.process(&left, &right, &mut rl, &mut rr);
                    missing = put(&rl, &rr, w)?;
                }
                None => missing = put(&left, &right, w)?,
            }
            if !progress(mixdown.position() as f64 / total) {
                return Err(cancelled());
            }
        }
        if let Some(rs) = resampler.as_mut() {
            rl.clear();
            rr.clear();
            rs.finish(&mut rl, &mut rr);
            missing = put(&rl, &rr, w)?;
        }
        // the length was announced in the header: never fewer frames
        if missing > 0 {
            let zeros = vec![0f32; missing as usize];
            put(&zeros, &zeros, w)?;
        }
        Ok(())
    })?;
    Ok(mixdown.report())
}

/// Float samples to little-endian PCM; 16 bit with TPDF dither (+-1 LSB).
struct Pcm {
    bits: u16,
    /// xorshift state of the dither
    seed: u32,
}

impl Pcm {
    fn new(bits: u16) -> Pcm {
        Pcm { bits, seed: 0x1234_5678 }
    }

    /// Uniform in [0, 1).
    fn random(&mut self) -> f32 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    fn encode(&mut self, left: &[f32], right: &[f32], out: &mut Vec<u8>) {
        let bytes = self.bits as usize / 8;
        out.reserve(left.len() * 2 * bytes);
        for (l, r) in left.iter().zip(right) {
            for s in [*l, *r] {
                if self.bits == 16 {
                    let d = self.random() - self.random();
                    let v = (s * 32767.0 + d).round().clamp(-32768.0, 32767.0) as i16;
                    out.extend_from_slice(&v.to_le_bytes());
                } else {
                    let v = (s as f64 * 8_388_607.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
                    out.extend_from_slice(&v.to_le_bytes()[..3]);
                }
            }
        }
    }
}

/// RIFF header, fmt (PCM, stereo), LIST/INFO with the tags (if any) and the
/// header of the data chunk for `frames` frames.
pub fn wav_header(rate: u32, bits: u16, frames: u64, tags: &Tags) -> Vec<u8> {
    let block = 2 * bits as u32 / 8;
    let data_len = (frames * block as u64).min(u32::MAX as u64 - 1024) as u32;
    let mut info = Vec::new();
    let mut text = |id: &[u8; 4], t: &str| {
        if t.is_empty() {
            return;
        }
        let mut body = t.as_bytes().to_vec();
        body.push(0);
        info.extend_from_slice(id);
        info.extend_from_slice(&(body.len() as u32).to_le_bytes());
        if body.len() % 2 == 1 {
            body.push(0);
        }
        info.extend_from_slice(&body);
    };
    text(b"INAM", &tags.title);
    text(b"IPRD", &tags.album);
    if tags.track > 0 {
        text(b"ITRK", &tags.track.to_string());
    }
    let list_len = if info.is_empty() { 0 } else { 8 + 4 + info.len() as u32 };
    let mut h = Vec::with_capacity(44 + list_len as usize);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(4 + 24 + list_len + 8 + data_len).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes()); // PCM
    h.extend_from_slice(&2u16.to_le_bytes()); // stereo
    h.extend_from_slice(&rate.to_le_bytes());
    h.extend_from_slice(&(rate * block).to_le_bytes());
    h.extend_from_slice(&(block as u16).to_le_bytes());
    h.extend_from_slice(&bits.to_le_bytes());
    if !info.is_empty() {
        h.extend_from_slice(b"LIST");
        h.extend_from_slice(&(4 + info.len() as u32).to_le_bytes());
        h.extend_from_slice(b"INFO");
        h.extend_from_slice(&info);
    }
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data_len.to_le_bytes());
    h
}

fn lame_error(e: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::other(tr!("backup.encoder", err = e))
}

/// LAME: stereo, CBR 192 kbit/s, quality 0, no VBR/LAME info frame.
fn encoder(rate: u32) -> std::io::Result<mp3lame_encoder::Encoder> {
    let mut b = Builder::new().ok_or_else(|| lame_error(tr!("backup.encoder_create")))?;
    b.set_num_channels(2).map_err(lame_error)?;
    b.set_sample_rate(rate).map_err(lame_error)?;
    b.set_output_sample_rate(std::num::NonZeroU32::new(mp3_rate(rate))).map_err(lame_error)?;
    b.set_vbr_mode(mp3lame_encoder::VbrMode::Off).map_err(lame_error)?;
    b.set_brate(Bitrate::Kbps192).map_err(lame_error)?;
    b.set_mode(Mode::Stereo).map_err(lame_error)?;
    b.set_quality(Quality::Best).map_err(lame_error)?;
    b.set_to_write_vbr_tag(false).map_err(lame_error)?;
    b.build().map_err(lame_error)
}

/// An ID3v2.3 tag with TIT2, TALB and TRCK (empty values are left out).
/// Texts are UTF-16 with BOM, so umlauts survive on every player.
pub fn id3_tag(tags: &Tags) -> Vec<u8> {
    fn text_frame(id: &[u8; 4], text: &str) -> Vec<u8> {
        let mut body = vec![1u8, 0xFF, 0xFE];
        for u in text.encode_utf16() {
            body.extend_from_slice(&u.to_le_bytes());
        }
        let mut f = Vec::with_capacity(10 + body.len());
        f.extend_from_slice(id);
        f.extend_from_slice(&(body.len() as u32).to_be_bytes());
        f.extend_from_slice(&[0, 0]);
        f.extend_from_slice(&body);
        f
    }
    let mut frames = Vec::new();
    if !tags.title.is_empty() {
        frames.extend(text_frame(b"TIT2", &tags.title));
    }
    if !tags.album.is_empty() {
        frames.extend(text_frame(b"TALB", &tags.album));
    }
    if tags.track > 0 {
        let t = if tags.total > 0 { format!("{}/{}", tags.track, tags.total) } else { tags.track.to_string() };
        frames.extend(text_frame(b"TRCK", &t));
    }
    if frames.is_empty() {
        return Vec::new();
    }
    let size = frames.len() as u32;
    let mut tag = b"ID3\x03\x00\x00".to_vec();
    // the size is "syncsafe": 7 bits per byte
    tag.extend_from_slice(&[(size >> 21 & 0x7F) as u8, (size >> 14 & 0x7F) as u8, (size >> 7 & 0x7F) as u8, (size & 0x7F) as u8]);
    tag.extend(frames);
    tag
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::temp_dir;
    use crate::{generate_songprj, ProjectTrack};
    use std::fs;

    const RATE: u32 = 48000;

    /// 16 bit mono WAV with a constant value
    fn wav(dir: &Path, name: &str, rate: u32, frames: usize, value: f32) -> String {
        let s = (value * 32767.0) as i16;
        let data_len = frames * 2;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data_len as u32).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 2).to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(data_len as u32).to_le_bytes());
        for _ in 0..frames {
            b.extend_from_slice(&s.to_le_bytes());
        }
        let p = dir.join(format!("{}.wav", name));
        fs::write(&p, b).unwrap();
        p.to_str().unwrap().to_string()
    }

    /// a song with one track per WAV, track i on output i+1
    fn song(dir: &Path, wavs: &[&str]) -> SongProject {
        let audio_lib = dir.to_str().unwrap();
        let mut prj = SongProject::parse(&generate_songprj("Test", 0, RATE, 16, 1), audio_lib);
        prj.tracks = wavs.iter().enumerate().map(|(i, w)| ProjectTrack::new(i as i32, w, audio_lib)).collect();
        prj
    }

    fn mixdown_all(m: &mut Mixdown) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r, mut al, mut ar) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        while m.next_block(&mut l, &mut r) > 0 {
            al.extend_from_slice(&l);
            ar.extend_from_slice(&r);
        }
        (al, ar)
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn outputs_go_to_their_side() {
        let dir = temp_dir("backup-sides");
        let a = wav(&dir, "backing", RATE, 10000, 0.25);
        let b = wav(&dir, "click", RATE, 6000, 0.5);
        let c = wav(&dir, "nowhere", RATE, 12000, 0.5);
        let prj = song(&dir, &[&a, &b, &c]);
        let mut mix = BackupMix::default();
        mix.left.set_level(0, 0.0);
        mix.right.set_level(1, -6.0);
        let mut m = Mixdown::new(&prj, &mix);
        assert_eq!(m.frames(), 12000, "the longest track, also a silent one");
        let (l, r) = mixdown_all(&mut m);
        assert_eq!(l.len(), 12000);
        assert!(close(l[0], 0.25) && close(r[0], 0.5 * 0.501187));
        assert!(close(l[7000], 0.25) && r[7000] == 0.0, "the click track has ended");
        assert!(l[11000] == 0.0 && r[11000] == 0.0, "output 3 goes nowhere");
        let rep = m.report();
        assert_eq!(rep.clipped, 0);
        assert!((rep.peak_db + 12.0).abs() < 0.1, "{}", rep.peak_db);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_song_mix_counts() {
        let dir = temp_dir("backup-songmix");
        let a = wav(&dir, "a", RATE, 100, 0.25);
        let b = wav(&dir, "b", RATE, 100, 0.25);
        let mut prj = song(&dir, &[&a, &b]);
        prj.tracks[0].monitor_level = "-6.0".into();
        prj.tracks[1].monitor_mute = "1".into();
        let mut mix = BackupMix::default();
        mix.left.set_level(0, 0.0);
        mix.left.set_level(1, 0.0);
        let (l, _) = mixdown_all(&mut Mixdown::new(&prj, &mix));
        assert!(close(l[0], 0.25 * 0.501187), "{}", l[0]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn overload_is_clipped_and_counted() {
        let dir = temp_dir("backup-clip");
        let a = wav(&dir, "a", RATE, 50, 0.8);
        let b = wav(&dir, "b", RATE, 50, 0.8);
        let prj = song(&dir, &[&a, &b]);
        let mut mix = BackupMix::default();
        mix.left.set_level(0, 0.0);
        mix.left.set_level(1, 0.0);
        let mut m = Mixdown::new(&prj, &mix);
        let (l, r) = mixdown_all(&mut m);
        assert!(l.iter().all(|s| *s == 1.0) && r.iter().all(|s| *s == 0.0));
        let rep = m.report();
        assert_eq!(rep.clipped, 50);
        assert!(close(rep.peak_db, 20.0 * 1.6f32.log10()), "{}", rep.peak_db);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn warnings_for_left_out_tracks_midi_and_silence() {
        let dir = temp_dir("backup-warn");
        let a = wav(&dir, "a", RATE, 100, 0.1);
        let b = wav(&dir, "b", 44100, 100, 0.1);
        let mut prj = song(&dir, &[&a, &b]);
        prj.midi_file = "x.mid".into();
        let rep = Mixdown::new(&prj, &BackupMix::default()).report();
        let all = rep.warnings.join("\n");
        assert!(all.contains("sample rate 44100"), "{}", all);
        assert!(all.contains("MIDI"), "{}", all);
        assert!(all.contains("silent"), "{}", all);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn id3_tag_layout() {
        let t = id3_tag(&Tags { title: "Gr\u{fc}n".into(), album: "Tour".into(), track: 3, total: 12 });
        assert_eq!(&t[0..6], b"ID3\x03\x00\x00");
        let size = ((t[6] as usize) << 21) | ((t[7] as usize) << 14) | ((t[8] as usize) << 7) | t[9] as usize;
        assert_eq!(size, t.len() - 10);
        assert_eq!(&t[10..14], b"TIT2");
        // encoding 1, BOM, "Grün" in UTF-16LE
        assert_eq!(&t[20..23], &[1, 0xFF, 0xFE]);
        assert_eq!(&t[23..31], &[b'G', 0, b'r', 0, 0xFC, 0, b'n', 0]);
        let s = String::from_utf8_lossy(&t);
        assert!(s.contains("TALB") && s.contains("TRCK"));
        assert!(id3_tag(&Tags::default()).is_empty());
    }

    #[test]
    fn mp3_is_plain_stereo_192_kbit() {
        let dir = temp_dir("backup-mp3");
        let a = wav(&dir, "a", RATE, RATE as usize, 0.3);
        let prj = song(&dir, &[&a]);
        let mut mix = BackupMix::default();
        mix.left.set_level(0, 0.0);
        let dest = dir.join("out.mp3");
        let tags = Tags { title: "Test".into(), album: "P".into(), track: 1, total: 1 };
        let mut calls = 0;
        let rep = render_song(&prj, &mix, &ExportFormat::default(), &tags, &dest, &mut |f| {
            calls += 1;
            assert!((0.0..=1.0).contains(&f));
            true
        })
        .unwrap();
        assert!(calls > 0);
        assert!((rep.seconds - 1.0).abs() < 1e-9);
        let b = fs::read(&dest).unwrap();
        let tag_len = 10 + (((b[6] as usize) << 21) | ((b[7] as usize) << 14) | ((b[8] as usize) << 7) | b[9] as usize);
        let h = &b[tag_len..tag_len + 4];
        assert_eq!(h[0], 0xFF, "frame sync");
        assert_eq!(h[1] & 0xFE, 0xFA, "MPEG-1 Layer III");
        assert_eq!(h[2] >> 4, 11, "bitrate index 11 = 192 kbit/s");
        assert_eq!((h[2] >> 2) & 3, 1, "48 kHz");
        assert_eq!(h[3] >> 6, 0, "mode 00 = stereo, not joint stereo");
        // about 1 s at 192 kbit/s
        let audio = b.len() - tag_len;
        assert!((20_000..30_000).contains(&audio), "{}", audio);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancel_leaves_no_file() {
        let dir = temp_dir("backup-cancel");
        let a = wav(&dir, "a", RATE, RATE as usize, 0.3);
        let prj = song(&dir, &[&a]);
        let dest = dir.join("out.mp3");
        let err = render_song(&prj, &BackupMix::default(), &ExportFormat::default(), &Tags::default(), &dest, &mut |_| false).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);
        assert!(!dest.exists());
        assert_eq!(fs::read_dir(&dir).unwrap().filter(|e| e.as_ref().unwrap().path().extension().map(|x| x == "lp16tmp").unwrap_or(false)).count(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    /// The fmt values, the INFO texts and the samples of a WAV we wrote.
    fn read_wav(b: &[u8]) -> (u32, u16, Vec<(Vec<u8>, String)>, Vec<u8>) {
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize, b.len() - 8, "RIFF size");
        assert_eq!(&b[8..12], b"WAVE");
        let (mut rate, mut bits, mut info, mut data) = (0, 0, Vec::new(), Vec::new());
        let mut at = 12;
        while at + 8 <= b.len() {
            let id = &b[at..at + 4];
            let len = u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap()) as usize;
            let body = &b[at + 8..at + 8 + len];
            match id {
                b"fmt " => {
                    assert_eq!(u16::from_le_bytes([body[0], body[1]]), 1, "PCM");
                    assert_eq!(u16::from_le_bytes([body[2], body[3]]), 2, "stereo");
                    rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
                    bits = u16::from_le_bytes([body[14], body[15]]);
                    let block = u16::from_le_bytes([body[12], body[13]]);
                    assert_eq!(block, 2 * bits / 8);
                    assert_eq!(u32::from_le_bytes(body[8..12].try_into().unwrap()), rate * block as u32);
                }
                b"LIST" => {
                    assert_eq!(&body[0..4], b"INFO");
                    let mut i = 4;
                    while i < body.len() {
                        let l = u32::from_le_bytes(body[i + 4..i + 8].try_into().unwrap()) as usize;
                        let t = String::from_utf8(body[i + 8..i + 8 + l - 1].to_vec()).unwrap();
                        info.push((body[i..i + 4].to_vec(), t));
                        i += 8 + l + l % 2;
                    }
                }
                b"data" => data = body.to_vec(),
                _ => panic!("unknown chunk"),
            }
            at += 8 + len + len % 2;
        }
        (rate, bits, info, data)
    }

    #[test]
    fn wav_24_bit_at_the_song_rate() {
        let dir = temp_dir("backup-wav24");
        let a = wav(&dir, "a", RATE, 1000, 0.5);
        let b = wav(&dir, "b", RATE, 1000, 0.25);
        let prj = song(&dir, &[&a, &b]);
        let mut mix = BackupMix::default();
        mix.left.set_level(0, 0.0);
        mix.right.set_level(1, 0.0);
        let dest = dir.join("out.wav");
        let format = ExportFormat { kind: FileKind::Wav, wav_rate: 48000, wav_bits: 24 };
        let tags = Tags { title: "Gr\u{fc}n".into(), album: "Tour".into(), track: 3, total: 12 };
        let rep = render_song(&prj, &mix, &format, &tags, &dest, &mut |_| true).unwrap();
        assert_eq!(rep.clipped, 0);
        let (rate, bits, info, data) = read_wav(&fs::read(&dest).unwrap());
        assert_eq!((rate, bits), (48000, 24));
        assert_eq!(data.len(), 1000 * 6);
        let sample = |i: usize| i32::from_le_bytes([0, data[i * 3], data[i * 3 + 1], data[i * 3 + 2]]) >> 8;
        // the WAVs are 16 bit: 0.5 -> 16383/32768
        assert!((sample(0) as f32 / 8_388_607.0 - 0.5).abs() < 1e-3, "{}", sample(0));
        assert!((sample(1) as f32 / 8_388_607.0 - 0.25).abs() < 1e-3, "{}", sample(1));
        assert_eq!(
            info,
            [(b"INAM".to_vec(), "Gr\u{fc}n".to_string()), (b"IPRD".to_vec(), "Tour".into()), (b"ITRK".to_vec(), "3".into())]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn wav_16_bit_converted_to_44_1_khz() {
        let dir = temp_dir("backup-wav16");
        let a = wav(&dir, "a", RATE, RATE as usize, 0.5);
        let prj = song(&dir, &[&a]);
        let mut mix = BackupMix::default();
        mix.left.set_level(0, 0.0);
        let dest = dir.join("out.wav");
        let format = ExportFormat { kind: FileKind::Wav, wav_rate: 44100, wav_bits: 16 };
        let rep = render_song(&prj, &mix, &format, &Tags::default(), &dest, &mut |_| true).unwrap();
        assert!((rep.seconds - 1.0).abs() < 1e-9);
        let (rate, bits, info, data) = read_wav(&fs::read(&dest).unwrap());
        assert_eq!((rate, bits), (44100, 16));
        assert!(info.is_empty(), "no tags: no LIST chunk");
        assert_eq!(data.len(), 44100 * 4, "1 s at 44.1 kHz");
        let at = |i: usize, ch: usize| i16::from_le_bytes([data[i * 4 + ch * 2], data[i * 4 + ch * 2 + 1]]);
        // the middle: the constant level, +-1 LSB of dither
        for i in [1000, 20000, 40000] {
            assert!((at(i, 0) as i32 - 16383).abs() <= 2, "{}", at(i, 0));
            assert!(at(i, 1).abs() <= 1, "right: silence with dither, {}", at(i, 1));
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn wav_cancel_leaves_no_file() {
        let dir = temp_dir("backup-wavcancel");
        let a = wav(&dir, "a", RATE, RATE as usize, 0.3);
        let prj = song(&dir, &[&a]);
        let dest = dir.join("out.wav");
        let format = ExportFormat { kind: FileKind::Wav, wav_rate: 44100, wav_bits: 24 };
        let err = render_song(&prj, &BackupMix::default(), &format, &Tags::default(), &dest, &mut |_| false).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);
        assert!(!dest.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mp3_rates() {
        assert_eq!(mp3_rate(44100), 44100);
        assert_eq!(mp3_rate(48000), 48000);
        assert_eq!(mp3_rate(88200), 44100);
        assert_eq!(mp3_rate(96000), 48000);
    }
}
