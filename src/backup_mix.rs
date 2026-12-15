//! The stereo export: one stereo file per song (MP3 or WAV), played from a
//! phone or a player when the LP-16 fails, or given to someone who wants to
//! hear the songs. Each side is a mono mix of the 16 LP-16 outputs with its
//! own faders: typically the backing tracks go left and the click (and
//! cues) go right.
//!
//! This is only the data and the maths: the named mix profiles (like the
//! presets of the rehearsal mix, but only for this export), the file
//! format, the target folder and the file name pattern, stored in
//! `lp16-tool.toml` (`backup.*`, `backup_*`). `backup.rs` renders and
//! encodes, the "Export to stereo" tab edits it.

use crate::mix::{clamp_db, fmt_db, level_gain, parse_db, parse_flag, validate_name, Preset, PresetLibrary, STRIPS};
use std::collections::BTreeMap;

/// File name pattern when none is set.
pub const DEFAULT_PATTERN: &str = "{nr} {song}";

/// One channel of one side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackupStrip {
    /// -60.0 ..= +6.0, `f32::NEG_INFINITY` = off
    pub level_db: f32,
    pub mute: bool,
}

impl Default for BackupStrip {
    /// Off: nothing reaches a side unless it is turned up.
    fn default() -> BackupStrip {
        BackupStrip { level_db: f32::NEG_INFINITY, mute: false }
    }
}

/// One side of the stereo file: a mono mix of the 16 outputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackupSide {
    pub master_db: f32,
    pub strips: [BackupStrip; STRIPS],
}

impl Default for BackupSide {
    fn default() -> BackupSide {
        BackupSide { master_db: 0.0, strips: [BackupStrip::default(); STRIPS] }
    }
}

impl BackupSide {
    /// Gain per output: fader x master, 0 if muted or off.
    pub fn gains(&self) -> [f32; STRIPS] {
        let master = level_gain(self.master_db);
        self.strips.map(|s| if s.mute { 0.0 } else { level_gain(s.level_db) * master })
    }

    /// Output `k` reaches this side.
    pub fn uses(&self, k: usize) -> bool {
        self.gains().get(k).map(|g| *g > 0.0).unwrap_or(false)
    }

    pub fn set_level(&mut self, k: usize, db: f32) {
        if let Some(s) = self.strips.get_mut(k) {
            s.level_db = clamp_db(db);
        }
    }

    pub fn set_mute(&mut self, k: usize, mute: bool) {
        if let Some(s) = self.strips.get_mut(k) {
            s.mute = mute;
        }
    }

    pub fn set_master(&mut self, db: f32) {
        self.master_db = clamp_db(db);
    }
}

/// The two sides.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct BackupMix {
    pub left: BackupSide,
    pub right: BackupSide,
    /// per output: LINK, the strip has the same level and mute on both
    /// sides and moves on both
    pub link: [bool; STRIPS],
}

impl BackupMix {
    /// (left, right) gain per output.
    pub fn gains(&self) -> ([f32; STRIPS], [f32; STRIPS]) {
        (self.left.gains(), self.right.gains())
    }

    pub fn side(&self, right: bool) -> &BackupSide {
        if right {
            &self.right
        } else {
            &self.left
        }
    }

    pub fn side_mut(&mut self, right: bool) -> &mut BackupSide {
        if right {
            &mut self.right
        } else {
            &mut self.left
        }
    }

    /// Output `k` is linked.
    pub fn linked(&self, k: usize) -> bool {
        self.link.get(k).copied().unwrap_or(false)
    }

    /// The level of output `k` on one side; a linked strip moves on the
    /// other side, too.
    pub fn set_level(&mut self, right: bool, k: usize, db: f32) {
        self.side_mut(right).set_level(k, db);
        if self.linked(k) {
            self.side_mut(!right).set_level(k, db);
        }
    }

    /// Mute of output `k` on one side; linked: on both.
    pub fn set_mute(&mut self, right: bool, k: usize, mute: bool) {
        self.side_mut(right).set_mute(k, mute);
        if self.linked(k) {
            self.side_mut(!right).set_mute(k, mute);
        }
    }

    /// Switch LINK of output `k` on or off, from the side `right`: when it
    /// is switched on, the other side takes the level and mute of this one.
    pub fn set_link(&mut self, right: bool, k: usize, on: bool) {
        let Some(l) = self.link.get_mut(k) else { return };
        *l = on;
        if on {
            let strip = self.side(right).strips[k];
            self.side_mut(!right).strips[k] = strip;
        }
    }
}

/// A named mix profile of the stereo export.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct NamedBackupMix {
    pub name: String,
    pub mix: BackupMix,
}

impl Preset for NamedBackupMix {
    fn name(&self) -> &str {
        &self.name
    }
    fn set_name(&mut self, name: String) {
        self.name = name;
    }
    /// Nothing turned up, as a new export starts.
    fn neutral(name: &str) -> NamedBackupMix {
        NamedBackupMix { name: name.to_string(), mix: BackupMix::default() }
    }
}

/// The mix profiles of the stereo export.
pub type BackupLibrary = PresetLibrary<NamedBackupMix>;

/// WAV sample rates that can be chosen.
pub const WAV_RATES: [u32; 2] = [44100, 48000];
/// WAV bit depths that can be chosen.
pub const WAV_BITS: [u16; 2] = [16, 24];

/// The kind of file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FileKind {
    /// MP3 192 kbit/s CBR, at the rate of the song
    #[default]
    Mp3,
    /// PCM WAV with `ExportFormat::wav_rate` and `wav_bits`
    Wav,
}

/// The file format of the export. The WAV values are kept while MP3 is
/// chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportFormat {
    pub kind: FileKind,
    /// 44100 or 48000
    pub wav_rate: u32,
    /// 16 or 24
    pub wav_bits: u16,
}

impl Default for ExportFormat {
    fn default() -> ExportFormat {
        ExportFormat { kind: FileKind::Mp3, wav_rate: 48000, wav_bits: 24 }
    }
}

impl ExportFormat {
    /// The file extension, with the dot.
    pub fn extension(&self) -> &'static str {
        match self.kind {
            FileKind::Mp3 => ".mp3",
            FileKind::Wav => ".wav",
        }
    }
}

/// Everything of the stereo export that is kept in the config.
#[derive(Clone, Debug, PartialEq)]
pub struct BackupSettings {
    /// the mix profiles; the active one is exported
    pub mixes: BackupLibrary,
    pub format: ExportFormat,
    /// target folder of the files
    pub dir: String,
    /// file name pattern, see `file_name`
    pub pattern: String,
    /// own names of the 16 outputs in the backup mixers (for all
    /// profiles); empty = the track names of the songs
    pub names: [String; STRIPS],
}

impl Default for BackupSettings {
    fn default() -> BackupSettings {
        BackupSettings {
            mixes: BackupLibrary::default(),
            format: ExportFormat::default(),
            dir: String::new(),
            pattern: DEFAULT_PATTERN.to_string(),
            names: Default::default(),
        }
    }
}

/// A strip name as it can be stored: no double quotes, no line breaks,
/// no spaces around it.
pub fn clean_label(text: &str) -> String {
    let s: String = text.chars().filter(|c| *c != '"' && !c.is_control()).collect();
    s.trim().to_string()
}

impl BackupSettings {
    /// Give output `k` the name `text`; empty or the same as `auto` (the
    /// name from the songs) removes the own name.
    pub fn set_name(&mut self, k: usize, text: &str, auto: &str) {
        let Some(n) = self.names.get_mut(k) else { return };
        let t = clean_label(text);
        *n = if t == auto.trim() { String::new() } else { t };
    }

    /// The name shown for output `k`: the own name, else `auto`.
    pub fn name<'a>(&'a self, k: usize, auto: &'a str) -> &'a str {
        match self.names.get(k) {
            Some(n) if !n.is_empty() => n,
            _ => auto,
        }
    }

    /// The mix of the active profile.
    pub fn mix(&self) -> &BackupMix {
        &self.mixes.active().mix
    }

    pub fn mix_mut(&mut self) -> &mut BackupMix {
        &mut self.mixes.active_mut().mix
    }

    /// The `backup*` lines of `lp16-tool.toml` (CRLF).
    pub fn to_config_text(&self) -> String {
        let mut t = String::new();
        t.push_str(&format!("backup_dir = \"{}\"\r\n", self.dir));
        t.push_str(&format!("backup_pattern = \"{}\"\r\n", self.pattern));
        let kind = match self.format.kind {
            FileKind::Mp3 => "mp3",
            FileKind::Wav => "wav",
        };
        t.push_str(&format!("backup_format = \"{}\"\r\n", kind));
        t.push_str(&format!("backup_wav = \"{} {}\"\r\n", self.format.wav_rate, self.format.wav_bits));
        for (k, n) in self.names.iter().enumerate().filter(|(_, n)| !n.is_empty()) {
            t.push_str(&format!("backup.name.ch{} = \"{}\"\r\n", k + 1, n));
        }
        for (i, m) in self.mixes.presets().iter().enumerate() {
            let n = i + 1;
            t.push_str(&format!("backup.mix.{}.name = \"{}\"\r\n", n, m.name));
            let links: Vec<String> = (0..STRIPS).filter(|k| m.mix.linked(*k)).map(|k| (k + 1).to_string()).collect();
            if !links.is_empty() {
                t.push_str(&format!("backup.mix.{}.link = \"{}\"\r\n", n, links.join(" ")));
            }
            for (name, side) in [("left", &m.mix.left), ("right", &m.mix.right)] {
                t.push_str(&format!("backup.mix.{}.{}.master = \"{}\"\r\n", n, name, fmt_db(side.master_db)));
                for (k, s) in side.strips.iter().enumerate() {
                    t.push_str(&format!("backup.mix.{}.{}.ch{} = \"{} {}\"\r\n", n, name, k + 1, fmt_db(s.level_db), s.mute as u8));
                }
            }
        }
        t.push_str(&format!("backup_mix_active = \"{}\"\r\n", self.mixes.active_name()));
        t
    }
}

/// A key that belongs to the backup settings.
pub fn is_backup_key(key: &str) -> bool {
    key.starts_with("backup_") || key.starts_with("backup.")
}

/// Collects the backup lines while the config is read.
#[derive(Default)]
pub struct BackupParser {
    settings: BackupSettings,
    /// the profiles by their number in the file
    entries: BTreeMap<u32, (Option<String>, BackupMix)>,
    active: Option<String>,
    /// the one mix of files before the profiles (`backup.left.*`,
    /// `backup.right.*`): becomes the profile "Default"
    legacy: Option<BackupMix>,
}

/// `master` or `ch<k>` of one side.
fn feed_side(side: &mut BackupSide, field: &str, value: &str) {
    if field == "master" {
        if let Some(db) = parse_db(value) {
            side.master_db = db;
        }
    } else if let Some(k) = field.strip_prefix("ch").and_then(|k| k.parse::<usize>().ok()) {
        if (1..=STRIPS).contains(&k) {
            if let Some(strip) = parse_strip(value) {
                side.strips[k - 1] = strip;
            }
        }
    }
}

/// `left` or `right` of a mix.
fn side_of<'a>(mix: &'a mut BackupMix, name: &str) -> Option<&'a mut BackupSide> {
    match name {
        "left" => Some(&mut mix.left),
        "right" => Some(&mut mix.right),
        _ => None,
    }
}

impl BackupParser {
    /// One `key = value` pair (value without the quotes). Lines that cannot
    /// be read are ignored.
    pub fn feed(&mut self, key: &str, value: &str) {
        let s = &mut self.settings;
        match key {
            "backup_dir" => s.dir = value.to_string(),
            "backup_pattern" => {
                if !value.trim().is_empty() {
                    s.pattern = value.to_string();
                }
            }
            "backup_format" => match value.trim() {
                "mp3" => s.format.kind = FileKind::Mp3,
                "wav" => s.format.kind = FileKind::Wav,
                _ => {}
            },
            "backup_wav" => {
                let mut parts = value.split_whitespace();
                let rate = parts.next().and_then(|r| r.parse::<u32>().ok()).filter(|r| WAV_RATES.contains(r));
                let bits = parts.next().and_then(|b| b.parse::<u16>().ok()).filter(|b| WAV_BITS.contains(b));
                if let (Some(rate), Some(bits)) = (rate, bits) {
                    s.format.wav_rate = rate;
                    s.format.wav_bits = bits;
                }
            }
            "backup_mix_active" => self.active = Some(value.to_string()),
            _ => {
                let Some(rest) = key.strip_prefix("backup.") else { return };
                let Some((first, field)) = rest.split_once('.') else { return };
                match first {
                    "name" => {
                        if let Some(k) = field.strip_prefix("ch").and_then(|k| k.parse::<usize>().ok()) {
                            if (1..=STRIPS).contains(&k) {
                                s.names[k - 1] = clean_label(value);
                            }
                        }
                    }
                    "mix" => {
                        // backup.mix.<n>.name, backup.mix.<n>.<side>.<field>
                        let Some((n, field)) = field.split_once('.') else { return };
                        let Ok(n) = n.parse::<u32>() else { return };
                        let entry = self.entries.entry(n).or_insert_with(|| (None, BackupMix::default()));
                        if field == "name" {
                            if let Ok(name) = validate_name(value) {
                                entry.0 = Some(name);
                            }
                        } else if field == "link" {
                            // the linked outputs, "1 5 16"; others are ignored
                            for k in value.split_whitespace().filter_map(|k| k.parse::<usize>().ok()) {
                                if (1..=STRIPS).contains(&k) {
                                    entry.1.link[k - 1] = true;
                                }
                            }
                        } else if let Some((side, field)) = field.split_once('.') {
                            if let Some(side) = side_of(&mut entry.1, side) {
                                feed_side(side, field, value);
                            }
                        }
                    }
                    side => {
                        let legacy = self.legacy.get_or_insert_with(BackupMix::default);
                        if let Some(side) = side_of(legacy, side) {
                            feed_side(side, field, value);
                        }
                    }
                }
            }
        }
    }

    /// The settings. Profiles without a valid name or with a taken name
    /// are dropped; without any profile the mix of an older file (or a
    /// neutral one) becomes "Default".
    pub fn finish(self) -> BackupSettings {
        let mut settings = self.settings;
        let presets: Vec<NamedBackupMix> =
            self.entries.into_values().filter_map(|(name, mix)| Some(NamedBackupMix { name: name?, mix })).collect();
        settings.mixes = if presets.is_empty() {
            let mut lib = BackupLibrary::default();
            lib.active_mut().mix = self.legacy.unwrap_or_default();
            lib
        } else {
            BackupLibrary::from_presets(presets, self.active.as_deref())
        };
        settings
    }
}

/// `"<level> <mute>"`; None if it cannot be read.
fn parse_strip(value: &str) -> Option<BackupStrip> {
    let mut parts = value.split_whitespace();
    let level_db = parse_db(parts.next()?)?;
    let mute = parse_flag(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some(BackupStrip { level_db, mute })
}

/// The file name of song `nr` (1-based) of `total`: the pattern with
/// `{nr}` (zero-padded to at least 2 digits), `{song}` and `{playlist}`
/// replaced, characters Windows does not allow replaced by "_", `ext`
/// (".mp3", ".wav") appended. An empty result becomes the song name.
pub fn file_name(pattern: &str, nr: usize, total: usize, song: &str, playlist: &str, ext: &str) -> String {
    let width = total.max(nr).to_string().len().max(2);
    let pattern = if pattern.trim().is_empty() { DEFAULT_PATTERN } else { pattern };
    let raw = pattern
        .replace("{nr}", &format!("{:0width$}", nr, width = width))
        .replace("{song}", song)
        .replace("{playlist}", playlist);
    let mut name = clean_name(&raw);
    if name.is_empty() {
        name = clean_name(song);
    }
    if name.is_empty() {
        name = format!("{:0width$}", nr, width = width);
    }
    name.push_str(ext);
    name
}

/// Invalid characters become "_"; no leading or trailing spaces and no
/// trailing dots (Windows drops them).
fn clean_name(raw: &str) -> String {
    let s: String = raw
        .chars()
        .map(|c| {
            if matches!(c, '"' | '*' | '/' | ':' | '<' | '>' | '?' | '\\' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    s.trim().trim_end_matches(['.', ' ']).to_string()
}

/// Names that occur more than once (ignoring case, like Windows) get
/// " (2)", " (3)", ... before the extension.
pub fn unique_names(names: Vec<String>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        let (stem, ext) = match name.rfind('.') {
            Some(i) => (name[..i].to_string(), name[i..].to_string()),
            None => (name.clone(), String::new()),
        };
        let mut candidate = name.clone();
        let mut n = 2;
        while seen.contains(&candidate.to_lowercase()) {
            candidate = format!("{} ({}){}", stem, n, ext);
            n += 1;
        }
        seen.push(candidate.to_lowercase());
        out.push(candidate);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn nothing_is_mixed_by_default() {
        let m = BackupMix::default();
        let (l, r) = m.gains();
        assert_eq!(l, [0.0; STRIPS]);
        assert_eq!(r, [0.0; STRIPS]);
        assert_eq!(BackupSettings::default().pattern, DEFAULT_PATTERN);
    }

    #[test]
    fn gains_follow_fader_mute_and_master() {
        let mut m = BackupMix::default();
        m.left.set_level(0, 0.0);
        m.left.set_level(1, -6.0);
        m.right.set_level(15, 0.0);
        m.right.set_master(-6.0);
        let (l, r) = m.gains();
        assert_eq!(l[0], 1.0);
        assert!(close(l[1], 0.501187));
        assert_eq!(l[15], 0.0);
        assert!(close(r[15], 0.501187));
        assert!(m.left.uses(0) && !m.right.uses(0) && m.right.uses(15));
        m.left.set_mute(0, true);
        assert_eq!(m.left.gains()[0], 0.0);
        assert!(!m.left.uses(0));
        // limited, ignored beyond the strips
        m.left.set_level(2, 40.0);
        m.left.set_level(99, 0.0);
        assert_eq!(m.left.strips[2].level_db, 6.0);
        // side by flag
        m.side_mut(true).set_level(3, -3.0);
        assert_eq!(m.side(true).strips[3].level_db, -3.0);
        assert_eq!(m.side(false).strips[3].level_db, f32::NEG_INFINITY);
    }

    fn parse(text: &str) -> BackupSettings {
        let mut p = BackupParser::default();
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                if is_backup_key(k.trim()) {
                    p.feed(k.trim(), v.trim().trim_matches('"'));
                }
            }
        }
        p.finish()
    }

    #[test]
    fn config_text_roundtrip() {
        let mut s = BackupSettings { dir: "D:\\Backup MP3".into(), pattern: "{playlist} - {nr} {song}".into(), ..Default::default() };
        s.format = ExportFormat { kind: FileKind::Wav, wav_rate: 44100, wav_bits: 16 };
        s.mixes.rename_active("Backup Bühne").unwrap();
        s.mix_mut().left.set_level(0, -3.5);
        s.mix_mut().left.set_mute(4, true);
        s.mix_mut().left.set_master(-1.0);
        s.mix_mut().right.set_level(15, 2.0);
        s.mixes.new_mix();
        s.mix_mut().left.set_level(2, 0.0);
        s.mix_mut().set_link(false, 2, true);
        s.mix_mut().set_link(false, 15, true);
        s.mixes.select("Backup Bühne").unwrap();
        s.set_name(15, "Click + Cues", "Click");
        s.set_name(0, "Synth", "Synth");
        let text = s.to_config_text();
        assert!(text.contains("backup.name.ch16 = \"Click + Cues\"\r\n"), "{}", text);
        assert!(!text.contains("backup.name.ch1 "), "the same as the song name: not stored");
        assert!(text.contains("backup.mix.1.name = \"Backup Bühne\"\r\n"), "{}", text);
        assert!(text.contains("backup.mix.1.left.ch1 = \"-3.5 0\"\r\n"), "{}", text);
        assert!(text.contains("backup.mix.1.left.ch5 = \"off 1\"\r\n"));
        assert!(text.contains("backup.mix.1.right.ch16 = \"2.0 0\"\r\n"));
        assert!(text.contains("backup.mix.2.left.ch3 = \"0.0 0\"\r\n"));
        assert!(text.contains("backup.mix.2.link = \"3 16\"\r\n"), "{}", text);
        assert!(!text.contains("backup.mix.1.link"), "nothing linked: no line");
        assert!(text.contains("backup_mix_active = \"Backup Bühne\"\r\n"));
        assert!(text.contains("backup_format = \"wav\"\r\nbackup_wav = \"44100 16\"\r\n"), "{}", text);
        assert_eq!(parse(&text), s);
    }

    #[test]
    fn the_mix_of_an_older_file_becomes_default() {
        let s = parse("backup.left.ch1 = \"-6.0 0\"\nbackup.right.ch16 = \"0.0 0\"\nbackup_dir = \"D:\\x\"\n");
        assert_eq!(s.mixes.presets().len(), 1);
        assert_eq!(s.mixes.active_name(), "Default");
        assert_eq!(s.mix().left.strips[0].level_db, -6.0);
        assert!(s.mix().right.uses(15));
        assert_eq!(s.format, ExportFormat::default(), "MP3, as before");
        // once there are profiles, the old lines do not count
        let s = parse("backup.left.ch1 = \"-6.0 0\"\nbackup.mix.1.name = \"A\"\n");
        assert_eq!(s.mixes.active_name(), "A");
        assert!(!s.mix().left.uses(0));
        // nothing at all: one empty "Default"
        let s = parse("");
        assert_eq!(s, BackupSettings::default());
    }

    #[test]
    fn broken_lines_are_ignored() {
        let s = parse(
            "backup.mix.1.name = \"P\"\n\
             backup.mix.1.left.ch1 = \"-6.0 0\"\n\
             backup.mix.1.left.ch2 = \"-6.0\"\n\
             backup.mix.1.left.ch3 = \"x 0\"\n\
             backup.mix.1.left.ch17 = \"0.0 0\"\n\
             backup.mix.1.middle.ch1 = \"0.0 0\"\n\
             backup.mix.1.right.master = \"banana\"\n\
             backup.mix.1.right.ch4 = \"99 1\"\n\
             backup.mix.x.name = \"Q\"\n\
             backup.mix.2.left.ch1 = \"0.0 0\"\n\
             backup.mix.3.name = \"P\"\n\
             backup_mix_active = \"unknown\"\n\
             backup_format = \"ogg\"\n\
             backup_wav = \"96000 24\"\n\
             backup_pattern = \"\"\n",
        );
        let names: Vec<_> = s.mixes.presets().iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["P"], "no name and duplicate names are dropped");
        assert_eq!(s.mix().left.strips[0], BackupStrip { level_db: -6.0, mute: false });
        assert_eq!(s.mix().left.strips[1], BackupStrip::default());
        assert_eq!(s.mix().left.strips[2], BackupStrip::default());
        assert_eq!(s.mix().right.master_db, 0.0);
        assert_eq!(s.mix().right.strips[3], BackupStrip { level_db: 6.0, mute: true });
        assert_eq!(s.pattern, DEFAULT_PATTERN, "an empty pattern keeps the default");
        assert_eq!(s.format, ExportFormat::default(), "unknown format and rate keep the default");
    }

    #[test]
    fn a_linked_strip_moves_on_both_sides() {
        let mut m = BackupMix::default();
        m.left.set_level(0, -6.0);
        m.left.set_mute(0, true);
        m.right.set_level(0, 2.0);
        // switched on from the left: the right takes the left values
        m.set_link(false, 0, true);
        assert!(m.linked(0));
        assert_eq!(m.right.strips[0], BackupStrip { level_db: -6.0, mute: true });
        // from either side, both move
        m.set_level(true, 0, -3.0);
        assert_eq!((m.left.strips[0].level_db, m.right.strips[0].level_db), (-3.0, -3.0));
        m.set_mute(false, 0, false);
        assert!(!m.left.strips[0].mute && !m.right.strips[0].mute);
        m.set_level(false, 0, f32::NEG_INFINITY);
        assert!(!m.left.uses(0) && !m.right.uses(0));
        // other strips and the masters are not linked
        m.set_level(false, 1, 0.0);
        assert!(m.left.uses(1) && !m.right.uses(1));
        // switched off: each side on its own again, the values stay
        m.set_level(true, 0, -10.0);
        m.set_link(true, 0, false);
        m.set_level(true, 0, 0.0);
        assert_eq!((m.left.strips[0].level_db, m.right.strips[0].level_db), (-10.0, 0.0));
        // switched on from the right: the left takes the right values
        m.set_link(true, 0, true);
        assert_eq!(m.left.strips[0].level_db, 0.0);
        m.set_link(false, 99, true); // ignored
    }

    #[test]
    fn broken_link_lines_are_ignored() {
        let s = parse("backup.mix.1.name = \"A\"\nbackup.mix.1.link = \"2 x 0 17 16\"\n");
        let linked: Vec<usize> = (0..STRIPS).filter(|k| s.mix().linked(*k)).collect();
        assert_eq!(linked, [1, 15]);
    }

    #[test]
    fn profiles_are_presets() {
        let mut s = BackupSettings::default();
        s.mix_mut().right.set_level(15, 0.0);
        s.mixes.copy_active();
        assert_eq!(s.mixes.active_name(), "Default copy");
        assert!(s.mix().right.uses(15), "a copy keeps the values");
        s.mixes.reset_active();
        assert_eq!(*s.mix(), BackupMix::default(), "reset: nothing turned up");
        s.mixes.select("Default").unwrap();
        assert!(s.mix().right.uses(15), "each profile has its own values");
    }

    #[test]
    fn own_strip_names() {
        let mut s = BackupSettings::default();
        assert_eq!(s.name(3, "Bass"), "Bass");
        s.set_name(3, "  Bass \"DI\"\n ", "Bass");
        assert_eq!(s.name(3, "Bass"), "Bass DI");
        s.set_name(3, "", "Bass");
        assert_eq!(s.name(3, "Bass"), "Bass", "empty: back to the song name");
        s.set_name(99, "x", ""); // ignored
        assert_eq!(clean_label(" a\"b\tc "), "abc");
    }

    #[test]
    fn file_names_from_the_pattern() {
        assert_eq!(file_name("{nr} {song}", 3, 12, "Intro", "Tour", ".mp3"), "03 Intro.mp3");
        assert_eq!(file_name("{nr} {song}", 7, 120, "Intro", "Tour", ".mp3"), "007 Intro.mp3");
        assert_eq!(file_name("{playlist}_{nr}_{song}", 1, 1, "A", "Sommer 26", ".mp3"), "Sommer 26_01_A.mp3");
        assert_eq!(file_name("", 2, 5, "Song", "P", ".mp3"), "02 Song.mp3", "empty pattern: the default");
        assert_eq!(file_name("{song}", 1, 1, "AC/DC: Live?", "P", ".mp3"), "AC_DC_ Live_.mp3");
        assert_eq!(file_name("{song}...", 1, 1, "Ende", "P", ".mp3"), "Ende.mp3");
        assert_eq!(file_name("{song}", 4, 9, "", "P", ".mp3"), "04.mp3");
        assert_eq!(file_name("Fix", 1, 2, "A", "P", ".wav"), "Fix.wav");
        assert_eq!(ExportFormat { kind: FileKind::Wav, ..Default::default() }.extension(), ".wav");
    }

    #[test]
    fn duplicate_names_are_numbered() {
        let names = vec!["01 A.mp3".to_string(), "x.mp3".into(), "X.mp3".into(), "x.mp3".into()];
        assert_eq!(unique_names(names), ["01 A.mp3", "x.mp3", "X (2).mp3", "x (3).mp3"]);
    }
}
