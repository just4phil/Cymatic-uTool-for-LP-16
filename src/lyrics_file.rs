//! The lyrics on disk: `<name>.songtext` next to the song project, like the
//! `.songinfo` (uTool2 only lists *.songprj). The format is in `lyrics`.
//!
//! The times are tapped by hand, so nothing here throws lyrics away: the
//! version before the first change is kept (`.songtext.bak`), a file that
//! was changed by another program is not overwritten ([`Saved::Conflict`]),
//! and the lyrics of a deleted song move to a sub folder.

use crate::{natural_cmp, song_info, write_bytes_atomic};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

/// File extension of the file next to the .songprj.
pub const EXT: &str = "songtext";
/// Sub folder of the songs for the lyrics of deleted songs.
pub const DELETED_DIR: &str = "Deleted Lyrics";
/// First line of lyrics that were taken over from another version of the
/// song. A comment, so every reader of the file skips it.
const CHECK_TIMES: &str = "# check times, taken from: ";

/// The lyrics of the song project `song` (a .songprj path).
pub fn path_of(song: &Path) -> PathBuf {
    song.with_extension(EXT)
}

/// The version before the last changes.
pub fn backup_of(song: &Path) -> PathBuf {
    song.with_extension(format!("{}.bak", EXT))
}

fn read_if_there(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

// ---------------------------------------------------------------------------
// one open file
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    Done,
    /// the file is not what was read or written last; nothing was written
    Conflict,
}

/// The lyrics of one song while they are shown and changed.
#[derive(Debug)]
pub struct LyricsFile {
    song: PathBuf,
    /// the content as read or written last; None = there was no file
    known: Option<Vec<u8>>,
    /// the version found at the start is in the backup
    backed_up: bool,
}

impl LyricsFile {
    /// Read the lyrics of `song`; the text is None without a file. A file
    /// that is not UTF-8 is an error (saving it would destroy it).
    pub fn open(song: &Path) -> io::Result<(LyricsFile, Option<String>)> {
        let known = read_if_there(&path_of(song))?;
        let text = match &known {
            Some(b) => Some(String::from_utf8(b.clone()).map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?),
            None => None,
        };
        Ok((LyricsFile { song: song.to_path_buf(), known, backed_up: false }, text))
    }

    pub fn song(&self) -> &Path {
        &self.song
    }

    /// Whether the file is no longer what was read or written last.
    pub fn changed_outside(&self) -> io::Result<bool> {
        Ok(read_if_there(&path_of(&self.song))? != self.known)
    }

    /// Write `text`. Before the first change the version found at the start
    /// goes to the backup. `force`: also over a file that was changed by
    /// another program (that version is then the backup).
    pub fn save(&mut self, text: &str, force: bool) -> io::Result<Saved> {
        let disk = read_if_there(&path_of(&self.song))?;
        if disk != self.known {
            if !force {
                return Ok(Saved::Conflict);
            }
            self.backed_up = false;
        }
        if disk.as_deref() == Some(text.as_bytes()) {
            self.known = disk;
            return Ok(Saved::Done);
        }
        if let (Some(old), false) = (&disk, self.backed_up) {
            write_bytes_atomic(&backup_of(&self.song), old)?;
        }
        self.backed_up = true;
        write_bytes_atomic(&path_of(&self.song), text.as_bytes())?;
        self.known = Some(text.as_bytes().to_vec());
        Ok(Saved::Done)
    }

    /// Write `text` next to the file (`.songtext.mine`), for a program that
    /// ends while the file is in conflict.
    pub fn save_aside(&self, text: &str) -> io::Result<()> {
        write_bytes_atomic(&self.song.with_extension(format!("{}.mine", EXT)), text.as_bytes())
    }
}

// ---------------------------------------------------------------------------
// following the song
// ---------------------------------------------------------------------------

/// Copy the lyrics of `from` to the new song `to` (copy, or the first step
/// of a rename). Lyrics that lie there without a song are put aside.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if !crate::path_key::same_path(&from.to_string_lossy(), &to.to_string_lossy()) {
        put_aside(to)?;
    }
    match read_if_there(&path_of(from))? {
        Some(b) => write_bytes_atomic(&path_of(to), &b),
        None => Ok(()),
    }
}

/// The last step of a rename: the lyrics of `old` were copied to `new`, now
/// the backup moves there and the old file goes.
pub fn finish_rename(old: &Path, new: &Path) -> io::Result<()> {
    match fs::rename(backup_of(old), backup_of(new)) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    match fs::remove_file(path_of(old)) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Move the lyrics of `song` (and their backup) to the sub folder for
/// deleted ones, under a name that is still free.
pub fn put_aside(song: &Path) -> io::Result<()> {
    let files = [path_of(song), backup_of(song)];
    if !files.iter().any(|f| f.exists()) {
        return Ok(());
    }
    let (Some(dir), Some(stem)) = (song.parent(), song.file_stem()) else { return Ok(()) };
    let dir = dir.join(DELETED_DIR);
    fs::create_dir_all(&dir)?;
    let stem = stem.to_string_lossy();
    let target = (1..)
        .map(|n| if n == 1 { format!("{}.songprj", stem) } else { format!("{} ({}).songprj", stem, n) })
        .map(|name| dir.join(name))
        .find(|t| !path_of(t).exists() && !backup_of(t).exists())
        .unwrap_or_default();
    for (from, to) in files.iter().zip([path_of(&target), backup_of(&target)]) {
        if from.exists() {
            fs::rename(from, to)?;
        }
    }
    Ok(())
}

/// Give the new song `song` (its audio files in `date_dir`, a date folder
/// of a song folder) the lyrics of the newest older version that has some,
/// marked with a note to check the times. A song that has lyrics keeps
/// them. Returns whether something was taken over.
pub fn inherit(song: &Path, date_dir: &Path, audio_lib: &str) -> io::Result<bool> {
    if path_of(song).exists() {
        return Ok(false);
    }
    let own = date_dir.file_name().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let older = |date: &str, _: &Path| natural_cmp(date, &own).is_lt();
    let Some(from) = song_info::newest_version(song, date_dir, audio_lib, EXT, older) else { return Ok(false) };
    let text = fs::read_to_string(path_of(&from))?;
    let name = from.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let text = format!("{}{}\n{}", CHECK_TIMES, name, times_checked(text.trim_start_matches('\u{feff}')));
    write_bytes_atomic(&path_of(song), text.as_bytes())?;
    Ok(true)
}

/// The song these lyrics were taken from, if nobody has checked the times
/// since.
pub fn check_times(text: &str) -> Option<&str> {
    text.lines().find_map(|l| l.strip_prefix(CHECK_TIMES)).map(str::trim)
}

/// The lyrics without the note to check the times.
pub fn times_checked(text: &str) -> String {
    text.split_inclusive('\n').filter(|l| !l.starts_with(CHECK_TIMES)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::temp_dir;

    #[test]
    fn saving_keeps_the_version_before() {
        let dir = temp_dir("lyrics-save");
        let song = dir.join("My.Song.songprj");
        assert_eq!(path_of(&song), dir.join("My.Song.songtext"));
        let read = |p: PathBuf| fs::read_to_string(p).ok();
        // a new file has nothing to back up
        let (mut f, text) = LyricsFile::open(&song).unwrap();
        assert_eq!(text, None);
        assert_eq!(f.save("a\n", false).unwrap(), Saved::Done);
        f.save("b\n", false).unwrap();
        assert_eq!((read(path_of(&song)), read(backup_of(&song))), (Some("b\n".into()), None));
        // opened again: the version found is kept through all changes
        let (mut f, text) = LyricsFile::open(&song).unwrap();
        assert_eq!(text.as_deref(), Some("b\n"));
        f.save("b\n", false).unwrap(); // no change, no backup
        assert_eq!(read(backup_of(&song)), None);
        f.save("c\n", false).unwrap();
        f.save("d\n", false).unwrap();
        assert_eq!((read(path_of(&song)), read(backup_of(&song))), (Some("d\n".into()), Some("b\n".into())));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_changed_by_another_program_is_not_overwritten() {
        let dir = temp_dir("lyrics-conflict");
        let song = dir.join("S.songprj");
        fs::write(path_of(&song), "a\n").unwrap();
        let (mut f, _) = LyricsFile::open(&song).unwrap();
        f.save("b\n", false).unwrap();
        fs::write(path_of(&song), "other\n").unwrap();
        assert!(f.changed_outside().unwrap());
        assert_eq!(f.save("c\n", false).unwrap(), Saved::Conflict);
        assert_eq!(fs::read_to_string(path_of(&song)).unwrap(), "other\n");
        // on request it is, and the other version is the backup
        assert_eq!(f.save("c\n", true).unwrap(), Saved::Done);
        assert_eq!(fs::read_to_string(path_of(&song)).unwrap(), "c\n");
        assert_eq!(fs::read_to_string(backup_of(&song)).unwrap(), "other\n");
        // a deleted file counts as changed as well
        fs::remove_file(path_of(&song)).unwrap();
        assert_eq!(f.save("d\n", false).unwrap(), Saved::Conflict);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_utf8_is_opened() {
        let dir = temp_dir("lyrics-utf8");
        let song = dir.join("S.songprj");
        fs::write(path_of(&song), b"\xfcber\n").unwrap();
        assert!(LyricsFile::open(&song).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
