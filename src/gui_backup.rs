//! The "Export to stereo" tab: stereo files (MP3 or WAV) of a setlist or of
//! a single song, e.g. as a backup for the case that the LP-16 fails. Left
//! and right are two mono mixes of the 16 outputs (typically backings left,
//! click right), each with its own mixer; the mixes are kept as named
//! profiles (like the presets of the rehearsal mix, but only for this
//! export). All the logic is in the library (`lp16_tool::backup_mix`,
//! `lp16_tool::backup`); this draws, edits the settings and runs the export
//! in a background thread, one file after the other.
//!
//! The preview player at the top is the player of the Rehearsal tab (one
//! audio stream, one engine): while this tab is shown the engine mixes with
//! the active profile (`RehearsalPanel::set_stereo`, see `preview_gains`)
//! instead of the rehearsal mix, so what is heard is what the file gets.
//! Any song can be previewed with any profile.

use crate::gui_app::{folder_btn, small_btn, DIM, ORANGE, PANEL, RED, TEXT};
use crate::gui_mixer::{update_shown, PresetBar, FLOOR_DB, GREEN};
use crate::gui_mixer_tab::backup_side;
use crate::gui_playlist::playlist_combo;
use crate::gui_rehearsal::{RehearsalPanel, TRANSPORT_SMALL};
use lp16_tool::rehearsal_session::track_names;
use eframe::egui::{self, vec2, Align2, Color32, FontId, RichText, Sense, Stroke, Ui};
use lp16_tool::tr;
use lp16_tool::backup::{render_song, Tags};
use lp16_tool::backup_mix::{file_name, unique_names, BackupMix, BackupSettings, ExportFormat, FileKind, WAV_BITS, WAV_RATES};
use lp16_tool::mix::STRIPS;
use lp16_tool::rehearsal::{fmt_clock, PlayState, Status, StereoGains};
use lp16_tool::{PlaylistSong, SongProject};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Fill of the strips that reach a side.
const LEFT_FILL: Color32 = Color32::from_rgb(0x28, 0x3c, 0x4a);
const RIGHT_FILL: Color32 = Color32::from_rgb(0x4a, 0x36, 0x28);
/// Height of the report below the settings.
const REPORT_H: f32 = 150.0;

/// One line of the report.
struct Line {
    /// file name (or song name, if it failed before)
    name: String,
    ok: bool,
    /// duration, or the error
    text: String,
    /// orange notes: tracks left out, clipping, ...
    notes: Vec<String>,
}

/// The running (or finished) export.
struct Job {
    total: usize,
    done: usize,
    current: String,
    /// fraction of the current song
    frac: f64,
    lines: Vec<Line>,
    finished: bool,
    cancel: bool,
    started: Instant,
    elapsed: f64,
    dir: String,
}

/// What is exported.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Source {
    /// all songs of a playlist, numbered
    #[default]
    Setlist,
    /// one song of the library
    Song,
}

#[derive(Default)]
pub struct BackupPanel {
    audio_lib: String,
    library: Vec<(String, Vec<PlaylistSong>)>,
    /// all songs of the library, in the order of the Home tab (the list the
    /// player loads for "single song")
    all_songs: Vec<PlaylistSong>,
    source: Source,
    playlist: Option<String>,
    /// the chosen single song (its .songprj)
    song: Option<String>,
    /// track names per output, for the songs in `names_for`
    names: [String; STRIPS],
    names_for: Option<String>,
    /// name of the first song to export, for the file name example
    first_song: String,
    job: Option<Arc<Mutex<Job>>>,
    message: Option<String>,
    /// what the preview plays: both sides, or one side on both speakers
    monitor: Monitor,
    /// the song chosen in the preview while another playlist is loaded
    preview_index: usize,
    /// the shown meter values (16 strips, master left, master right)
    shown: Option<[f32; STRIPS + 2]>,
    /// the bar of the mix profiles
    profiles: PresetBar,
    /// the song of the library list the player had at the last frame:
    /// when it moves on, the chosen single song follows
    last_index: Option<usize>,
}

/// What the preview player plays.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Monitor {
    /// left side left, right side right, as in the file
    #[default]
    Stereo,
    /// only the left side, on both speakers
    Left,
    /// only the right side, on both speakers
    Right,
}

/// The gains of the preview for `mix` and `monitor`: the gains of the
/// file, or one side on both outputs.
pub fn preview_gains(mix: &BackupMix, monitor: Monitor) -> StereoGains {
    let (l, r) = mix.gains();
    match monitor {
        Monitor::Stereo => (l, r),
        Monitor::Left => (l, l),
        Monitor::Right => (r, r),
    }
}

/// Per output the first track name found in the songs.
fn playlist_track_names(songs: &[PlaylistSong], audio_lib: &str) -> [String; STRIPS] {
    let mut names: [String; STRIPS] = Default::default();
    for s in songs {
        let Ok(p) = SongProject::load(&s.songprj, audio_lib) else { continue };
        for (n, t) in names.iter_mut().zip(track_names(&p)) {
            if n.is_empty() {
                *n = t;
            }
        }
    }
    names
}

/// The strip meters of the two mixers. The engine measures one level per
/// strip, after the larger of its two preview gains; each side shows it
/// scaled to its own gain (off or muted on a side: nothing there). A side
/// that is not heard (monitor) shows nothing.
fn side_meters(shown: &[f32; STRIPS], mix: &BackupMix, monitor: Monitor) -> ([f32; STRIPS], [f32; STRIPS]) {
    let (pl, pr) = preview_gains(mix, monitor);
    let (l, r) = mix.gains();
    let scaled = |k: usize, gain: f32, heard: bool| {
        let measured = pl[k].max(pr[k]);
        if !heard || gain <= 0.0 || measured <= 0.0 {
            FLOOR_DB
        } else {
            (shown[k] + 20.0 * (gain / measured).log10()).max(FLOOR_DB)
        }
    };
    (
        std::array::from_fn(|k| scaled(k, l[k], monitor != Monitor::Right)),
        std::array::from_fn(|k| scaled(k, r[k], monitor != Monitor::Left)),
    )
}

/// "L: 1 2 3   R: 16   both: -   none: 4 5" for the outputs with a track
/// (or all, without names).
fn routing(mix: &BackupMix, names: &[String; STRIPS]) -> String {
    let any_names = names.iter().any(|n| !n.is_empty());
    let (mut l, mut r, mut both, mut none) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for k in 0..STRIPS {
        let n = (k + 1).to_string();
        match (mix.left.uses(k), mix.right.uses(k)) {
            (true, true) => both.push(n),
            (true, false) => l.push(n),
            (false, true) => r.push(n),
            (false, false) if !any_names || !names[k].is_empty() => none.push(n),
            _ => {}
        }
    }
    let list = |v: &Vec<String>| if v.is_empty() { "\u{2014}".to_string() } else { v.join(" ") };
    tr!("backup.routing", left = list(&l), right = list(&r), both = list(&both), none = list(&none))
}

impl BackupPanel {
    /// The playlists of the project library (called when it is read).
    pub fn set_library(&mut self, audio_lib: &str, playlists: Vec<(String, Vec<PlaylistSong>)>) {
        self.audio_lib = audio_lib.to_string();
        self.library = playlists;
        if let Some(p) = &self.playlist {
            if !self.library.iter().any(|(n, _)| n == p) {
                self.playlist = None;
            }
        }
        self.names_for = None; // read the names again
    }

    /// All songs of the library, in the order of the Home tab (called when
    /// it is read): the songs "single song" offers.
    pub fn set_library_songs(&mut self, songs: Vec<PlaylistSong>) {
        self.all_songs = songs;
        if let Some(s) = &self.song {
            if !self.all_songs.iter().any(|x| &x.songprj == s) {
                self.song = None;
            }
        }
        self.names_for = None;
    }

    fn running(&self) -> bool {
        self.job.as_ref().map(|j| !j.lock().unwrap().finished).unwrap_or(false)
    }

    /// The gains the preview player should use now.
    pub fn preview(&self, mix: &BackupMix) -> StereoGains {
        preview_gains(mix, self.monitor)
    }

    /// The songs to export: the playlist, or the single song.
    fn songs(&self) -> Option<&[PlaylistSong]> {
        match self.source {
            Source::Setlist => {
                let name = self.playlist.as_ref()?;
                self.library.iter().find(|(n, _)| n == name).map(|(_, s)| s.as_slice())
            }
            Source::Song => self.song_index().map(|i| std::slice::from_ref(&self.all_songs[i])),
        }
    }

    /// Index of the chosen single song in `all_songs`.
    fn song_index(&self) -> Option<usize> {
        let s = self.song.as_ref()?;
        self.all_songs.iter().position(|x| &x.songprj == s)
    }

    /// What the track names and the file name example are read for.
    fn names_key(&self) -> Option<String> {
        match self.source {
            Source::Setlist => self.playlist.as_ref().map(|p| format!("playlist:{}", p)),
            Source::Song => self.song.as_ref().map(|s| format!("song:{}", s)),
        }
    }

    /// The single song `i` of the library is chosen; the player follows if
    /// it has the library list loaded.
    fn choose_song(&mut self, i: usize, player: &mut RehearsalPanel, playing: bool) {
        let Some(s) = self.all_songs.get(i) else { return };
        self.song = Some(s.songprj.clone());
        self.message = None;
        if player.session.library_is_loaded() {
            player.session.preview_library_song(i, playing);
        }
    }

    /// Draw the tab; true if the settings changed (the caller saves them).
    pub fn ui(&mut self, ui: &mut Ui, settings: &mut BackupSettings, player: &mut RehearsalPanel) -> bool {
        let mut changed = false;
        let status = player.begin_frame(ui.ctx());
        let levels = player.take_levels();
        let shown = update_shown(ui, &mut self.shown, &levels);
        let running = self.running();
        if running {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        if self.playlist.is_none() {
            self.playlist = self.library.first().map(|(n, _)| n.clone());
        }
        if self.song.is_none() {
            self.song = self.all_songs.first().map(|s| s.songprj.clone());
        }
        let key = self.names_key();
        if self.names_for != key {
            self.names = self.songs().map(|s| playlist_track_names(s, &self.audio_lib)).unwrap_or_default();
            self.first_song = self
                .songs()
                .and_then(|s| s.first())
                .map(|s| SongProject::load(&s.songprj, &self.audio_lib).map(|p| p.name).unwrap_or_else(|_| s.name.clone()))
                .unwrap_or_default();
            self.names_for = key;
        }
        let song_count = self.songs().map(|s| s.len()).unwrap_or(0);
        let playing = status.as_ref().map(|s| s.state == PlayState::Playing).unwrap_or(false);

        // ---- settings ----
        ui.add_enabled_ui(!running, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("backup.source")).size(14.0).color(TEXT));
                for (src, label) in [(Source::Setlist, tr!("backup.src_setlist")), (Source::Song, tr!("backup.src_song"))] {
                    if ui.selectable_label(self.source == src, RichText::new(label).size(14.0)).clicked() && self.source != src {
                        self.source = src;
                        self.message = None;
                    }
                }
                ui.add_space(8.0);
                match self.source {
                    Source::Setlist => {
                        let names: Vec<String> = self.library.iter().map(|(n, _)| n.clone()).collect();
                        if let Some(p) = playlist_combo(ui, "backup_playlist", 220.0, &names, self.playlist.as_deref(), false) {
                            self.playlist = Some(p);
                            self.message = None;
                        }
                        ui.label(RichText::new(tr!("backup.n_songs", n = song_count)).size(12.5).color(DIM));
                    }
                    Source::Song => {
                        let current = self.song_index();
                        let shown = current.map(|i| self.all_songs[i].name.clone()).unwrap_or_else(|| "\u{2014}".to_string());
                        let mut chosen = None;
                        egui::ComboBox::from_id_source("backup_song").width(260.0).selected_text(shown).show_ui(ui, |ui| {
                            for (i, s) in self.all_songs.iter().enumerate() {
                                if ui.selectable_label(Some(i) == current, &s.name).clicked() {
                                    chosen = Some(i);
                                }
                            }
                        });
                        if let Some(i) = chosen {
                            self.choose_song(i, player, playing);
                        }
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("backup.file_format")).size(14.0).color(TEXT));
                changed |= format_row(ui, &mut settings.format);
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("backup.target_folder")).size(14.0).color(TEXT));
                if folder_btn(ui, tr!("backup.choose_folder")) {
                    let mut dlg = rfd::FileDialog::new().set_title(tr!("backup.folder_title"));
                    if Path::new(&settings.dir).is_dir() {
                        dlg = dlg.set_directory(&settings.dir);
                    }
                    if let Some(dir) = dlg.pick_folder() {
                        settings.dir = dir.to_string_lossy().into_owned();
                        changed = true;
                    }
                }
                if ui.add(egui::TextEdit::singleline(&mut settings.dir).desired_width(320.0)).changed() {
                    changed = true;
                }
                ui.add_space(16.0);
                ui.label(RichText::new(tr!("backup.file_names")).size(14.0).color(TEXT));
                let ext = settings.format.extension();
                match self.source {
                    Source::Setlist => {
                        if ui
                            .add(egui::TextEdit::singleline(&mut settings.pattern).desired_width(200.0))
                            .on_hover_text(tr!("backup.pattern_tip"))
                            .changed()
                        {
                            changed = true;
                        }
                        let example = (song_count > 0).then(|| {
                            file_name(&settings.pattern, 1, song_count, &self.first_song, self.playlist.as_deref().unwrap_or(""), ext)
                        });
                        ui.label(
                            RichText::new(format!(
                                "{{nr}} {{song}} {{playlist}}   \u{2192}   {}",
                                example.unwrap_or_else(|| "\u{2014}".to_string())
                            ))
                            .size(12.5)
                            .color(DIM),
                        );
                    }
                    Source::Song => {
                        let example = (song_count > 0).then(|| single_name(&self.first_song, ext));
                        ui.label(RichText::new(example.unwrap_or_else(|| "\u{2014}".to_string())).size(13.0).color(TEXT))
                            .on_hover_text(tr!("backup.single_name_tip"));
                    }
                }
            });
            ui.add_space(2.0);
            changed |= self.profiles.ui(ui, "backup_profile", tr!("backup.profile"), &mut settings.mixes, |ui| {
                ui.add_space(8.0);
                ui.label(RichText::new(tr!("backup.profile_hint")).size(12.5).color(DIM));
            });
        });
        ui.add_space(4.0);
        self.player_bar(ui, player, status.as_ref(), levels.clip, song_count);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if running {
                if small_btn(ui, tr!("common.cancel"), true) {
                    if let Some(j) = &self.job {
                        j.lock().unwrap().cancel = true;
                    }
                }
            } else if ui
                .add_enabled(song_count > 0, egui::Button::new(RichText::new(tr!("backup.export")).size(14.0).color(TEXT)).fill(ORANGE))
                .clicked()
            {
                self.start(ui.ctx(), settings);
            }
            ui.add_space(12.0);
            ui.label(RichText::new(routing(settings.mix(), &std::array::from_fn(|k| settings.name(k, &self.names[k]).to_string()))).size(12.5).color(TEXT));
        });
        if let Some(m) = &self.message {
            ui.label(RichText::new(m).size(12.5).color(RED));
        }
        self.job_view(ui);
        ui.add_space(4.0);

        // ---- the two mixers ----
        let h = ((ui.available_height() - 2.0 * 22.0) / 2.0).max(120.0);
        egui::ScrollArea::vertical().id_source("backup_mixers").auto_shrink([false, false]).show(ui, |ui| {
            ui.label(RichText::new(tr!("backup.left_side")).size(14.0).strong().color(TEXT));
            // the master meters show the side that is heard on them
            let (ml, mr) = match self.monitor {
                Monitor::Stereo => (shown[STRIPS], shown[STRIPS + 1]),
                Monitor::Left => (shown[STRIPS], FLOOR_DB),
                Monitor::Right => (FLOOR_DB, shown[STRIPS + 1]),
            };
            let strips: [f32; STRIPS] = std::array::from_fn(|k| shown[k]);
            let (left_strips, right_strips) = side_meters(&strips, settings.mix(), self.monitor);
            let BackupSettings { mixes, names, .. } = settings;
            let mix = &mut mixes.active_mut().mix;
            changed |= backup_side(ui, "bl", tr!("backup.left"), h, mix, false, names, &self.names, LEFT_FILL, !running, (left_strips, ml));
            ui.label(RichText::new(tr!("backup.right_side")).size(14.0).strong().color(TEXT));
            changed |= backup_side(ui, "br", tr!("backup.right"), h, mix, true, names, &self.names, RIGHT_FILL, !running, (right_strips, mr));
        });
        changed
    }

    /// The preview player: song, transport, time, what is heard, clip LED,
    /// and below it the timeline (click or drag to jump). For a setlist it
    /// plays the playlist, for a single song the library list (as "single
    /// song" in the Rehearsal tab does).
    fn player_bar(&mut self, ui: &mut Ui, player: &mut RehearsalPanel, status: Option<&Status>, clip: bool, song_count: usize) {
        let playlist = self.playlist.clone();
        let (songs, ours): (Vec<String>, bool) = match self.source {
            Source::Setlist => {
                let Some(p) = playlist.as_deref() else { return };
                (
                    self.songs().map(|s| s.iter().map(|s| s.name.clone()).collect()).unwrap_or_default(),
                    player.session.loaded_playlist() == Some(p),
                )
            }
            Source::Song => (self.all_songs.iter().map(|s| s.name.clone()).collect(), player.session.library_is_loaded()),
        };
        // the player has these songs loaded: its transport applies
        let st = status.filter(|s| ours && s.state != PlayState::Empty);
        if let Some(st) = st {
            player.keys(ui, st);
        }
        let playing = st.map(|s| s.state == PlayState::Playing).unwrap_or(false);
        let index = st.and_then(|s| s.index);
        // the player moved on in the library list: the single song follows
        if self.source == Source::Song && ours && index.is_some() && index != self.last_index {
            if let Some(s) = index.and_then(|i| self.all_songs.get(i)) {
                self.song = Some(s.songprj.clone());
            }
        }
        self.last_index = if ours { index } else { None };
        let fallback = match self.source {
            Source::Setlist => self.preview_index.min(song_count.saturating_sub(1)),
            Source::Song => self.song_index().unwrap_or(0),
        };
        let current = index.unwrap_or(fallback);
        egui::Frame::none().fill(PANEL).inner_margin(egui::Margin::same(6.0)).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("backup.preview")).size(14.0).strong().color(ORANGE));
                let shown = songs.get(current).map(|n| format!("{:02}  {}", current + 1, n)).unwrap_or_else(|| "\u{2014}".to_string());
                match self.source {
                    Source::Setlist => {
                        let mut chosen = None;
                        egui::ComboBox::from_id_source("backup_preview_song").width(260.0).selected_text(shown).show_ui(ui, |ui| {
                            for (i, n) in songs.iter().enumerate() {
                                if ui.selectable_label(i == current, format!("{:02}  {}", i + 1, n)).clicked() {
                                    chosen = Some(i);
                                }
                            }
                        });
                        if let (Some(i), Some(p)) = (chosen, playlist.as_deref()) {
                            self.preview_index = i;
                            player.session.preview_song(p, i, playing);
                        }
                    }
                    // the song is chosen above
                    Source::Song => {
                        let name = songs.get(current).cloned().unwrap_or_else(|| "\u{2014}".to_string());
                        ui.add_sized(vec2(260.0, 20.0), egui::Label::new(RichText::new(name).size(14.0).color(TEXT)).truncate(true));
                    }
                }
                ui.add_space(8.0);
                if ours {
                    player.transport(ui, status, TRANSPORT_SMALL);
                } else {
                    let tip = match self.source {
                        Source::Setlist => tr!("backup.play_tip"),
                        Source::Song => tr!("backup.play_song_tip"),
                    };
                    let play = egui::Button::new(RichText::new(format!("\u{25b6}  {}", tr!("backup.play"))).size(14.0).color(TEXT)).min_size(vec2(80.0, 28.0));
                    if ui.add_enabled(song_count > 0, play).on_hover_text(tip).clicked() {
                        match (self.source, playlist.as_deref()) {
                            (Source::Setlist, Some(p)) => player.session.preview_song(p, current, true),
                            (Source::Song, _) => player.session.preview_library_song(current, true),
                            _ => {}
                        }
                    }
                }
                if let Some(st) = st {
                    let (text, dragging) = player.time_text(st);
                    ui.label(RichText::new(text).size(15.0).monospace().color(if dragging { ORANGE } else { TEXT }));
                }
                ui.add_space(12.0);
                ui.label(RichText::new(tr!("backup.listen")).size(13.0).color(DIM));
                for (m, label, tip) in [
                    (Monitor::Stereo, "L + R", tr!("backup.mon_both_tip")),
                    (Monitor::Left, tr!("backup.mon_left"), tr!("backup.mon_left_tip")),
                    (Monitor::Right, tr!("backup.mon_right"), tr!("backup.mon_right_tip")),
                ] {
                    if ui.selectable_label(self.monitor == m, RichText::new(label).size(13.0)).on_hover_text(tip).clicked() {
                        self.monitor = m;
                    }
                }
                ui.add_space(12.0);
                let (rect, resp) = ui.allocate_exact_size(vec2(56.0, 18.0), Sense::click());
                let p = ui.painter();
                p.circle_filled(egui::pos2(rect.left() + 9.0, rect.center().y), 5.0, if clip { RED } else { Color32::from_rgb(0x50, 0x28, 0x28) });
                p.text(egui::pos2(rect.left() + 20.0, rect.center().y), Align2::LEFT_CENTER, "CLIP", FontId::proportional(11.0), if clip { RED } else { DIM });
                if resp.on_hover_text(tr!("backup.clip_tip")).clicked() {
                    player.session.reset_clip();
                }
            });
            if let Some(st) = st {
                ui.add_space(4.0);
                let w = ui.available_width();
                player.progress(ui, st, w);
            }
            if let Some(e) = player.session.error() {
                ui.label(RichText::new(e).size(12.5).color(RED));
            } else if !ours && status.map(|s| s.state == PlayState::Playing).unwrap_or(false) {
                ui.label(
                    RichText::new(tr!("backup.other_playlist"))
                        .size(12.5)
                        .color(DIM),
                );
            }
            if let Some(st) = st {
                for w in st.warnings.iter() {
                    ui.label(RichText::new(tr!("common.warning", text = w)).size(12.5).color(ORANGE));
                }
            }
        });
    }

    /// Progress bar while running, the report when done.
    fn job_view(&mut self, ui: &mut Ui) {
        let Some(job) = self.job.clone() else { return };
        let j = job.lock().unwrap();
        ui.add_space(4.0);
        if !j.finished {
            let frac = if j.total > 0 { ((j.done as f64 + j.frac) / j.total as f64) as f32 } else { 0.0 };
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
            ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0_f32, ORANGE));
            let mut fill = rect.shrink(2.0);
            fill.set_width(fill.width() * frac.clamp(0.0, 1.0));
            ui.painter().rect_filled(fill, 2.0, ORANGE);
            ui.painter().text(
                rect.left_center() + vec2(8.0, 0.0),
                Align2::LEFT_CENTER,
                tr!("backup.progress", n = (j.done + 1).min(j.total), total = j.total, name = j.current),
                FontId::proportional(12.5),
                Color32::WHITE,
            );
            return;
        }
        let errors = j.lines.iter().filter(|l| !l.ok).count();
        let notes = j.lines.iter().filter(|l| !l.notes.is_empty()).count();
        let title = if j.cancel {
            tr!("backup.cancelled").to_string()
        } else if errors > 0 {
            tr!("backup.errors", n = errors)
        } else {
            tr!("backup.done", n = j.lines.len(), dir = j.dir, time = fmt_clock(j.elapsed))
        };
        let color = if errors > 0 || j.cancel { RED } else if notes > 0 { ORANGE } else { GREEN };
        let mut close = false;
        egui::Frame::none().fill(PANEL).inner_margin(egui::Margin::same(6.0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(14.0).color(color));
                if small_btn(ui, tr!("backup.close_report"), true) {
                    close = true;
                }
            });
            egui::ScrollArea::vertical().id_source("backup_report").max_height(REPORT_H).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for l in &j.lines {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("- {}: ", l.name)).size(13.0));
                        ui.label(RichText::new(&l.text).size(13.0).color(if l.ok { GREEN } else { RED }));
                    });
                    for n in &l.notes {
                        ui.label(RichText::new(format!("      {}", n)).size(12.5).color(ORANGE));
                    }
                }
            });
        });
        drop(j);
        if close {
            self.job = None;
        }
    }

    /// Check the settings and start the export thread.
    fn start(&mut self, ctx: &egui::Context, settings: &BackupSettings) {
        self.message = None;
        let Some(songs) = self.songs().map(|s| s.to_vec()).filter(|s| !s.is_empty()) else {
            self.message = Some(match self.source {
                Source::Setlist => tr!("backup.choose_playlist"),
                Source::Song => tr!("backup.choose_song"),
            }
            .to_string());
            return;
        };
        let dir = settings.dir.trim().to_string();
        if dir.is_empty() {
            self.message = Some(tr!("backup.choose_target").to_string());
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.message = Some(tr!("backup.folder_failed", err = e));
            return;
        }
        let mix = *settings.mix();
        let format = settings.format;
        let (l, r) = mix.gains();
        if l.iter().chain(r.iter()).all(|g| *g == 0.0) {
            self.message = Some(tr!("backup.nothing_up").to_string());
            return;
        }
        let job = Arc::new(Mutex::new(Job {
            total: songs.len(),
            done: 0,
            current: String::new(),
            frac: 0.0,
            lines: Vec::new(),
            finished: false,
            cancel: false,
            started: Instant::now(),
            elapsed: 0.0,
            dir: dir.clone(),
        }));
        self.job = Some(job.clone());
        let audio_lib = self.audio_lib.clone();
        // a single song: no playlist, the file is named after the song
        let (playlist, pattern) = match self.source {
            Source::Setlist => (self.playlist.clone().unwrap_or_default(), Some(settings.pattern.clone())),
            Source::Song => (String::new(), None),
        };
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            run(&job, &songs, &audio_lib, &playlist, pattern.as_deref(), &mix, &format, Path::new(&dir));
            let mut j = job.lock().unwrap();
            j.elapsed = j.started.elapsed().as_secs_f64();
            j.finished = true;
            drop(j);
            ctx.request_repaint();
        });
    }
}

/// The file name of a single song: its name and `ext`.
fn single_name(song: &str, ext: &str) -> String {
    file_name("{song}", 1, 1, song, "", ext)
}

/// MP3 or WAV, and for WAV the rate and the bits; true if changed.
fn format_row(ui: &mut Ui, f: &mut ExportFormat) -> bool {
    let before = *f;
    for (kind, label, tip) in [(FileKind::Mp3, "MP3", tr!("backup.format")), (FileKind::Wav, "WAV", tr!("backup.wav_tip"))] {
        if ui.selectable_label(f.kind == kind, RichText::new(label).size(14.0)).on_hover_text(tip).clicked() {
            f.kind = kind;
        }
    }
    ui.add_space(8.0);
    match f.kind {
        FileKind::Mp3 => {
            ui.label(RichText::new(tr!("backup.format")).size(12.5).color(DIM));
        }
        FileKind::Wav => {
            let rate_name = |r: u32| if r == 44100 { tr!("backup.rate_44") } else { tr!("backup.rate_48") };
            egui::ComboBox::from_id_source("backup_wav_rate").width(90.0).selected_text(rate_name(f.wav_rate)).show_ui(ui, |ui| {
                for r in WAV_RATES {
                    ui.selectable_value(&mut f.wav_rate, r, rate_name(r));
                }
            });
            egui::ComboBox::from_id_source("backup_wav_bits").width(70.0).selected_text(tr!("backup.bits", n = f.wav_bits)).show_ui(ui, |ui| {
                for b in WAV_BITS {
                    ui.selectable_value(&mut f.wav_bits, b, tr!("backup.bits", n = b));
                }
            });
            ui.label(RichText::new(tr!("backup.wav_note")).size(12.5).color(DIM));
        }
    }
    *f != before
}

/// The export thread: all songs one after the other. Without a `pattern`
/// (a single song) the files are named after the songs.
#[allow(clippy::too_many_arguments)]
fn run(
    job: &Mutex<Job>,
    songs: &[PlaylistSong],
    audio_lib: &str,
    playlist: &str,
    pattern: Option<&str>,
    mix: &BackupMix,
    format: &ExportFormat,
    dir: &Path,
) {
    let total = songs.len();
    let projects: Vec<Result<SongProject, String>> =
        songs.iter().map(|s| SongProject::load(&s.songprj, audio_lib).map_err(|e| e.to_string())).collect();
    let names = unique_names(
        projects
            .iter()
            .zip(songs)
            .enumerate()
            .map(|(i, (p, s))| {
                let song = p.as_ref().map(|p| p.name.clone()).unwrap_or_else(|_| s.name.clone());
                match pattern {
                    Some(pattern) => file_name(pattern, i + 1, total, &song, playlist, format.extension()),
                    None => single_name(&song, format.extension()),
                }
            })
            .collect(),
    );
    for (i, (project, file)) in projects.into_iter().zip(names).enumerate() {
        {
            let mut j = job.lock().unwrap();
            if j.cancel {
                return;
            }
            j.current = file.clone();
            j.frac = 0.0;
        }
        let line = match project {
            Err(e) => Line { name: file, ok: false, text: e, notes: Vec::new() },
            Ok(p) => {
                let tags = match pattern {
                    Some(_) => Tags { title: p.name.clone(), album: playlist.to_string(), track: i + 1, total },
                    None => Tags { title: p.name.clone(), ..Default::default() },
                };
                let dest: PathBuf = dir.join(&file);
                let mut progress = |f: f64| {
                    let mut j = job.lock().unwrap();
                    j.frac = f;
                    !j.cancel
                };
                match render_song(&p, mix, format, &tags, &dest, &mut progress) {
                    Ok(rep) => {
                        let mut notes = rep.warnings;
                        if rep.clipped > 0 {
                            notes.insert(
                                0,
                                tr!("backup.clipped", peak = format!("{:+.1}", rep.peak_db), n = rep.clipped),
                            );
                        }
                        Line { name: file, ok: true, text: fmt_clock(rep.seconds), notes }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => return,
                    Err(e) => Line { name: file, ok: false, text: tr!("export.error_line", err = e), notes: Vec::new() },
                }
            }
        };
        let mut j = job.lock().unwrap();
        j.lines.push(line);
        j.done += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_hears_the_file_or_one_side() {
        let mut m = BackupMix::default();
        m.left.set_level(0, 0.0);
        m.right.set_level(15, 0.0);
        let (l, r) = preview_gains(&m, Monitor::Stereo);
        assert_eq!((l[0], r[0], l[15], r[15]), (1.0, 0.0, 0.0, 1.0));
        let (l, r) = preview_gains(&m, Monitor::Left);
        assert_eq!((l[0], r[0], l[15], r[15]), (1.0, 1.0, 0.0, 0.0));
        let (l, r) = preview_gains(&m, Monitor::Right);
        assert_eq!((l[0], r[0], l[15], r[15]), (0.0, 0.0, 1.0, 1.0));
    }

    #[test]
    fn a_strip_meter_shows_only_on_the_side_it_goes_to() {
        let mut m = BackupMix::default();
        m.right.set_level(15, 0.0); // click: right only
        m.left.set_level(0, 0.0); // backing on both, right 6 dB lower
        m.right.set_level(0, -6.0);
        let mut shown = [FLOOR_DB; STRIPS];
        shown[15] = -3.0;
        shown[0] = -10.0;
        let (l, r) = side_meters(&shown, &m, Monitor::Stereo);
        assert_eq!(l[15], FLOOR_DB, "the click is not on the left");
        assert_eq!(r[15], -3.0);
        assert!((l[0] + 10.0).abs() < 1e-3 && (r[0] + 16.0).abs() < 0.01, "{} {}", l[0], r[0]);
        // one side heard: the other shows nothing
        let (l, r) = side_meters(&shown, &m, Monitor::Right);
        assert_eq!(l, [FLOOR_DB; STRIPS]);
        assert_eq!(r[15], -3.0);
        let (l, r) = side_meters(&shown, &m, Monitor::Left);
        assert!((l[0] + 10.0).abs() < 1e-3);
        assert_eq!(r, [FLOOR_DB; STRIPS]);
        // muted on a side: nothing there
        m.right.set_mute(15, true);
        assert_eq!(side_meters(&shown, &m, Monitor::Stereo).1[15], FLOOR_DB);
    }

    #[test]
    fn a_single_song_is_named_after_it() {
        assert_eq!(single_name("Intro", ".wav"), "Intro.wav");
        assert_eq!(single_name("AC/DC", ".mp3"), "AC_DC.mp3");
    }

    #[test]
    fn routing_line() {
        let mut m = BackupMix::default();
        m.left.set_level(0, 0.0);
        m.left.set_level(1, 0.0);
        m.right.set_level(15, 0.0);
        m.right.set_level(1, -6.0);
        let mut names: [String; STRIPS] = Default::default();
        names[0] = "Synth".into();
        names[1] = "Pad".into();
        names[2] = "Bass".into();
        names[15] = "Click".into();
        assert_eq!(routing(&m, &names), "Left: 1     Right: 16     Both: 2     Not used: 3");
        // without names every output that is not used counts
        let none = routing(&BackupMix::default(), &Default::default());
        assert!(none.starts_with("Left: \u{2014}     Right: \u{2014}     Both: \u{2014}     Not used: 1 2 3"), "{}", none);
    }
}
