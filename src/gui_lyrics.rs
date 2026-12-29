//! The "Lyrics" tab: the songs with the state of their lyrics on the left,
//! the picture for the singer in the middle, the keys on the right. Two
//! modes: listen (the lyrics run along) and tap (Space gives the next line
//! its time). What the keys do is in `lyrics_tap`, the picture in
//! `lyrics_view`, the file in `lyrics_file`; this only draws and calls them.
//!
//! The player is that of the Rehearsal tab, but with one song alone.

use crate::gui_app::{DIM, GREEN, LINE, ORANGE, PANEL, RED, TEXT};
use crate::gui_lyrics_stage::{fit, StageView};
use crate::gui_rehearsal::{RehearsalPanel, TRANSPORT_SMALL};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Key, Margin, RichText, Sense, Stroke, Ui};
use lp16_tool::lyrics::{Document, LineError, Lyrics};
use lp16_tool::lyrics_file::{check_times, times_checked, LyricsFile, Saved};
use lp16_tool::lyrics_tap::Tapper;
use lp16_tool::lyrics_view::{listening, notice, tapping, LyricsSettings, Stage};
use lp16_tool::path_key::same_path;
use lp16_tool::rehearsal::{fmt_clock, PlayState, Status};
use lp16_tool::rehearsal_session::{Session, SONG_SAVE_DELAY};
use lp16_tool::{read_midi_events, song_info, tr, SongProject, Tempo};
use std::io;
use std::path::Path;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const LIST_WIDTH: f32 = 270.0;
const MIN_LIST_WIDTH: f32 = 160.0;
const KEYS_WIDTH: f32 = 215.0;
const STEP_SECONDS: f64 = 5.0;
const LONG_STEP_SECONDS: f64 = 30.0;

/// How far the lyrics of a song are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// no file, or one without a line
    None,
    Errors,
    Untapped,
    Open(usize),
    Done,
}

impl State {
    fn of(doc: &Document, errors: &[LineError]) -> State {
        match doc.open_count() {
            _ if !errors.is_empty() => State::Errors,
            _ if doc.lines.is_empty() => State::None,
            0 => State::Done,
            _ if doc.untapped() => State::Untapped,
            n => State::Open(n),
        }
    }

    fn of_file(song: &Path) -> State {
        match LyricsFile::open(song) {
            Ok((_, Some(text))) => {
                let (doc, errors) = Document::parse(&text);
                State::of(&doc, &errors)
            }
            Ok((_, None)) => State::None,
            Err(_) => State::Errors,
        }
    }

    fn label(self) -> (String, Color32) {
        match self {
            State::None => (tr!("lyrics.state_none").to_string(), DIM),
            State::Errors => (tr!("lyrics.state_errors").to_string(), RED),
            State::Untapped => (tr!("lyrics.state_untapped").to_string(), ORANGE),
            State::Open(n) => (tr!("lyrics.state_open", n = n), ORANGE),
            State::Done => (tr!("lyrics.state_done").to_string(), GREEN),
        }
    }
}

struct SongRow {
    path: String,
    name: String,
    state: State,
}

/// What a key or its button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Space,
    Mode,
    Back,
    Forward,
    LongBack,
    LongForward,
    Start,
    Delete,
    Gap,
    Cue,
    EndSinging,
    PlayPause,
    Undo,
    Redo,
}

/// The keys: Ctrl, key, action.
const KEYS: [(bool, Key, Action); 14] = [
    (false, Key::Space, Action::Space),
    (false, Key::Enter, Action::Mode),
    (false, Key::ArrowLeft, Action::Back),
    (false, Key::ArrowRight, Action::Forward),
    (false, Key::PageUp, Action::LongBack),
    (false, Key::PageDown, Action::LongForward),
    (false, Key::Home, Action::Start),
    (false, Key::X, Action::Delete),
    (false, Key::A, Action::Gap),
    (false, Key::H, Action::Cue),
    (false, Key::E, Action::EndSinging),
    (false, Key::P, Action::PlayPause),
    (true, Key::Z, Action::Undo),
    (true, Key::Y, Action::Redo),
];

/// Take the presses of the keys out of the input, so nothing else (a
/// focused button) sees them. Holding a key down does not count again.
fn pressed_actions(ctx: &egui::Context) -> Vec<Action> {
    let mut out = Vec::new();
    ctx.input_mut(|i| {
        i.events.retain(|e| {
            let egui::Event::Key { key, pressed: true, repeat, modifiers, .. } = e else { return true };
            let found = KEYS.iter().find(|(ctrl, k, _)| k == key && *ctrl == modifiers.command && !modifiers.alt);
            if let (Some((_, _, action)), false) = (found, *repeat) {
                out.push(*action);
            }
            found.is_none()
        })
    });
    out
}

/// The song that is shown.
struct OpenSong {
    path: String,
    /// the name for the singer (the one on the printed setlist)
    title: String,
    project: SongProject,
    tempo: Vec<Tempo>,
    /// None: the file cannot be read (see `error`) and nothing is saved, or
    /// `saving` has it
    file: Option<LyricsFile>,
    /// the changes up to this revision are being written; in a thread,
    /// because a slow disk would delay the frame and with it a tap
    saving: Option<(u64, JoinHandle<(LyricsFile, io::Result<Saved>)>)>,
    tapper: Tapper,
    errors: Vec<LineError>,
    /// the times come from this other version of the song and nobody has
    /// checked them yet
    check: Option<String>,
    /// what is shown while listening, for this revision, length (ms) and
    /// pause setting
    shown: Option<((u64, u64, u32), Lyrics)>,
    /// revision in the file
    saved: u64,
    /// not saved yet, last changed at
    dirty: Option<Instant>,
    /// the file was changed by another program
    conflict: bool,
    /// why reading or saving failed
    error: Option<String>,
}

impl OpenSong {
    fn load(path: &str, audio_lib: &str) -> Result<OpenSong, String> {
        let project = SongProject::load(path, audio_lib).map_err(|e| e.to_string())?;
        let stored = song_info::load(Path::new(path)).print_title;
        let title = if stored.is_empty() { song_info::default_print_title(&project.name) } else { stored };
        let tempo = project.midi_path().and_then(|p| read_midi_events(&p)).map(|m| m.tempo).unwrap_or_default();
        let mut song = OpenSong {
            path: path.to_string(),
            title,
            project,
            tempo,
            file: None,
            saving: None,
            tapper: Tapper::default(),
            errors: Vec::new(),
            check: None,
            shown: None,
            saved: 0,
            dirty: None,
            conflict: false,
            error: None,
        };
        song.read();
        Ok(song)
    }

    /// Read the lyrics from the file; changes that are not saved are gone.
    fn read(&mut self) {
        self.shown = None;
        self.dirty = None;
        self.conflict = false;
        self.error = None;
        let text = match LyricsFile::open(Path::new(&self.path)) {
            Ok((file, text)) => {
                self.file = Some(file);
                text.unwrap_or_default()
            }
            Err(e) => {
                self.file = None;
                self.error = Some(tr!("lyrics.cannot_read", err = e));
                String::new()
            }
        };
        let (doc, errors) = Document::parse(&text);
        self.check = check_times(&text).map(str::to_string);
        self.tapper = Tapper::new(doc);
        self.errors = errors;
        self.saved = self.tapper.revision();
        // new lyrics are tapped first, others are listened to
        if self.editable() && self.tapper.doc().untapped() {
            self.tapper.toggle_mode(0);
        }
    }

    /// There is something to tap, and saving it loses nothing.
    fn editable(&self) -> bool {
        (self.file.is_some() || self.saving.is_some()) && self.errors.is_empty() && !self.tapper.doc().lines.is_empty()
    }

    /// Notice a change of the lyrics.
    fn note_change(&mut self) {
        let written = self.saving.as_ref().map(|(r, _)| *r).unwrap_or(self.saved);
        if self.tapper.revision() != written && self.dirty.is_none() {
            self.dirty = Some(Instant::now());
        }
    }

    /// Start writing the changes, unless that is going on already.
    fn start_saving(&mut self, ctx: &egui::Context) {
        if self.dirty.is_none() || self.saving.is_some() {
            return;
        }
        let Some(mut file) = self.file.take() else { return };
        let text = self.tapper.tidy().write();
        let ctx = ctx.clone();
        let job = std::thread::spawn(move || {
            let result = file.save(&text, false);
            ctx.request_repaint();
            (file, result)
        });
        self.saving = Some((self.tapper.revision(), job));
        self.dirty = None;
    }

    /// Take over a finished write (`wait`: wait for it).
    fn finish_saving(&mut self, wait: bool) {
        match self.saving.take() {
            Some((revision, job)) if wait || job.is_finished() => {
                if let Ok((file, result)) = job.join() {
                    self.file = Some(file);
                    self.saved_as(revision, result);
                }
            }
            job => self.saving = job,
        }
    }

    fn saved_as(&mut self, revision: u64, result: io::Result<Saved>) {
        match result {
            Ok(Saved::Done) => {
                self.saved = revision;
                self.conflict = false;
                self.error = None;
                return;
            }
            Ok(Saved::Conflict) => self.conflict = true,
            Err(e) => self.error = Some(tr!("lyrics.cannot_save", err = e)),
        }
        self.dirty = Some(Instant::now()); // still to be saved
    }

    /// Write changed lyrics now. True if nothing is left to save.
    fn save(&mut self, force: bool) -> bool {
        self.finish_saving(true);
        self.note_change();
        if self.dirty.take().is_some() {
            let (revision, text) = (self.tapper.revision(), self.tapper.tidy().write());
            if let Some(file) = self.file.as_mut() {
                let result = file.save(&text, force);
                self.saved_as(revision, result);
            }
        }
        self.dirty.is_none()
    }

    fn stage(&mut self, pos: f64, length: f64, set: &LyricsSettings) -> Stage {
        if self.tapper.doc().lines.is_empty() {
            return notice(&self.title, tr!("lyrics.none"));
        }
        if self.tapper.tapping() {
            return tapping(&self.title, &self.tapper, pos);
        }
        let key = (self.tapper.revision(), length as u64, set.pause_s);
        if self.shown.as_ref().map(|(k, _)| *k != key).unwrap_or(true) {
            let lyrics = Lyrics::new(self.tapper.doc(), length).with_pauses(length, set.pause_s as f64 * 1000.0);
            self.shown = Some((key, lyrics));
        }
        let lyrics = self.shown.as_ref().map(|(_, l)| l).expect("set above");
        listening(&self.title, lyrics, pos, set.lead_ms as f64, &self.tempo)
    }
}

/// The cue of a line while it is written; the music waits.
struct CueEdit {
    line: usize,
    text: String,
    was_playing: bool,
}

#[derive(Default)]
pub struct LyricsPanel {
    audio_lib: String,
    songs: Vec<SongRow>,
    search: String,
    open: Option<OpenSong>,
    cue: Option<CueEdit>,
    view: StageView,
    /// why the chosen song cannot be opened
    error: Option<String>,
}

/// The place in the song for this frame.
#[derive(Clone, Copy, Default)]
struct Place {
    /// ms
    pos: f64,
    /// the song moves on (else no line is tapped)
    moving: bool,
}

impl LyricsPanel {
    // -- the owner tells ---------------------------------------------------------

    /// The songs of the library (path, name), whenever it is read again.
    pub fn set_songs(&mut self, audio_lib: &str, songs: impl Iterator<Item = (String, String)>) {
        self.audio_lib = audio_lib.to_string();
        self.songs = songs.map(|(path, name)| SongRow { state: State::of_file(Path::new(&path)), path, name }).collect();
        // renamed or deleted: its lyrics moved along
        if let Some(o) = &self.open {
            if !self.songs.iter().any(|s| same_path(&s.path, &o.path)) {
                self.open = None;
                self.cue = None;
            }
        }
    }

    /// The tab is shown now: a song that plays goes on here, else the one
    /// that was open last is loaded again.
    pub fn enter(&mut self, session: &mut Session) {
        if let Some(o) = self.open.as_mut().filter(|o| o.dirty.is_none() && o.saving.is_none()) {
            let changed = o.file.as_ref().map(|f| f.changed_outside().unwrap_or(true)).unwrap_or(true);
            if changed {
                o.read();
            }
        }
        let listed = |p: &&str| self.songs.iter().any(|s| same_path(&s.path, p));
        let loaded = session.current_path().filter(listed).map(str::to_string);
        let path = match (&self.open, loaded) {
            (Some(o), Some(p)) if session.is_playing() && !same_path(&o.path, &p) => Some(p),
            (None, loaded) => loaded,
            (Some(_), _) => None,
        };
        match path {
            Some(p) => self.select(&p, session),
            None => {
                if let Some(o) = self.open.as_mut() {
                    // the song itself may have been edited in between
                    if let Ok(p) = SongProject::load(&o.path, &self.audio_lib) {
                        o.project = p;
                    }
                    session.play_alone(&o.project);
                }
            }
        }
    }

    /// Another tab is shown: tapping ends, changes are saved.
    pub fn leave(&mut self, session: &Session) {
        self.cue = None;
        let place = place(session, session.current_status().as_ref(), Instant::now());
        if let Some(o) = self.open.as_mut() {
            if o.tapper.tapping() {
                o.tapper.toggle_mode(place.pos as i64);
            }
        }
        self.save_now();
    }

    /// Every frame, whichever tab is shown: save changes a moment after the
    /// first one, ask what to do about a file changed by another program.
    pub fn tick(&mut self, ctx: &egui::Context) {
        let Some(o) = self.open.as_mut() else { return };
        o.finish_saving(false);
        o.note_change();
        if let Some(since) = o.dirty.filter(|_| !o.conflict) {
            match SONG_SAVE_DELAY.checked_sub(since.elapsed()).filter(|d| !d.is_zero()) {
                Some(wait) => ctx.request_repaint_after(wait),
                None => o.start_saving(ctx),
            }
        }
        self.conflict_window(ctx);
    }

    /// Save before the program ends. A question can no longer be asked: if
    /// the file was changed by another program, ours goes next to it.
    pub fn shutdown(&mut self, session: &Session) {
        self.leave(session);
        if let Some(o) = self.open.as_mut().filter(|o| o.dirty.is_some()) {
            if let Some(f) = &o.file {
                let _ = f.save_aside(&o.tapper.tidy().write());
            }
        }
    }

    // -- the song ----------------------------------------------------------------

    /// Save changes; true if nothing is left to save.
    fn save_now(&mut self) -> bool {
        let Some(o) = self.open.as_mut() else { return true };
        let done = o.save(false);
        let state = State::of(o.tapper.doc(), &o.errors);
        if let Some(row) = self.songs.iter_mut().find(|s| same_path(&s.path, &o.path)) {
            row.state = state;
        }
        done
    }

    /// Show the song `path` and load it, without starting it. If the lyrics
    /// of the one before cannot be saved it stays.
    fn select(&mut self, path: &str, session: &mut Session) {
        if !self.save_now() {
            return;
        }
        self.cue = None;
        self.view = StageView::default();
        match OpenSong::load(path, &self.audio_lib) {
            Ok(o) => {
                self.error = None;
                session.play_alone(&o.project);
                self.open = Some(o);
            }
            Err(e) => {
                self.open = None;
                self.error = Some(tr!("common.song_cant_open", err = e));
            }
        }
    }

    fn act(&mut self, action: Action, session: &mut Session, status: Option<&Status>, place: Place, lead: f64) {
        let Some(o) = self.open.as_mut() else { return };
        let editable = o.editable();
        let tapping = o.tapper.tapping();
        let pos = place.pos as i64;
        // while listening a line is white a little early
        let seen = if tapping { pos } else { (place.pos + lead) as i64 };
        let state = status.map(|s| s.state).unwrap_or(PlayState::Empty);
        let toggle = |session: &mut Session| {
            if state == PlayState::Empty {
                session.play_alone(&o.project); // it was unloaded (e.g. saved in the editor)
            }
            if let Some(st) = session.current_status() {
                session.toggle_play(&st);
            }
        };
        match action {
            Action::Space if tapping && state == PlayState::Playing => {
                if place.moving {
                    o.tapper.tap(pos);
                }
            }
            // everything is tapped; from the start again it would not be
            Action::Space | Action::PlayPause if tapping && state == PlayState::Ended => {}
            Action::Space | Action::PlayPause => toggle(session),
            Action::Mode => {
                if editable {
                    o.tapper.toggle_mode(pos);
                }
            }
            Action::Back | Action::Forward | Action::LongBack | Action::LongForward | Action::Start => {
                if tapping && action != Action::Back {
                    return;
                }
                let Some(st) = status else { return };
                let target = match action {
                    Action::Back => session.seek_by(st, -STEP_SECONDS),
                    Action::Forward => session.seek_by(st, STEP_SECONDS),
                    Action::LongBack => session.seek_by(st, -LONG_STEP_SECONDS),
                    Action::LongForward => session.seek_by(st, LONG_STEP_SECONDS),
                    _ => session.seek_by(st, -st.length_seconds),
                };
                o.tapper.jump((target * 1000.0) as i64);
            }
            Action::Undo => o.tapper.undo(pos),
            Action::Redo => o.tapper.redo(pos),
            _ if !editable => {}
            Action::Delete => o.tapper.delete_next(),
            Action::Gap => o.tapper.toggle_gap(seen),
            Action::EndSinging => o.tapper.pause(pos),
            Action::Cue => {
                let line = o.tapper.current(seen);
                if let Some((line, text)) = line.and_then(|i| o.tapper.cue(i).map(|c| (i, c))) {
                    let was_playing = state == PlayState::Playing;
                    if was_playing {
                        toggle(session);
                    }
                    self.cue = Some(CueEdit { line, text, was_playing });
                }
            }
        }
    }

    // -- drawing -----------------------------------------------------------------

    /// Draw the tab. `keys`: the keys belong to the tab (no dialog is
    /// open). Returns true if `set` was changed.
    pub fn ui(&mut self, ui: &mut Ui, player: &mut RehearsalPanel, set: &mut LyricsSettings, keys: bool) -> bool {
        let ctx = ui.ctx().clone();
        let status = player.begin_frame(&ctx).filter(|s| s.state != PlayState::Empty);
        // A press is seen up to one frame after it happened, so on average
        // half a frame late.
        let late = Duration::from_secs_f32((ctx.input(|i| i.unstable_dt) / 2.0).clamp(0.0, 0.02));
        let now = Instant::now();
        let pressed_at = now.checked_sub(late).unwrap_or(now);
        let lead = set.lead_ms as f64;

        let conflict = self.open.as_ref().map(|o| o.conflict).unwrap_or(false);
        if keys && !conflict && self.cue.is_none() && !ctx.wants_keyboard_input() {
            for action in pressed_actions(&ctx) {
                // several keys in one frame: each one sees what the one
                // before did to the player
                let status = player.session.current_status().filter(|s| s.state != PlayState::Empty);
                let at = place(&player.session, status.as_ref(), pressed_at);
                self.act(action, &mut player.session, status.as_ref(), at, lead);
                if self.cue.is_some() {
                    // the letter that opened the field does not belong in it
                    ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
                    break;
                }
            }
        }

        let max_list = (ui.available_width() * 0.4).max(MIN_LIST_WIDTH);
        egui::SidePanel::left("lyrics_list_panel")
            .resizable(true)
            .default_width(LIST_WIDTH)
            .width_range(MIN_LIST_WIDTH..=max_list)
            .frame(egui::Frame::none().inner_margin(Margin { right: 6.0, ..Default::default() }))
            .show_inside(ui, |ui| self.list(ui, &mut player.session));
        let mut clicked = None;
        egui::SidePanel::right("lyrics_keys_panel")
            .resizable(false)
            .exact_width(KEYS_WIDTH)
            .frame(egui::Frame::none().inner_margin(Margin { left: 8.0, ..Default::default() }))
            .show_inside(ui, |ui| clicked = self.key_list(ui, keys && !conflict));
        let mut changed = false;
        egui::CentralPanel::default()
            .frame(egui::Frame::none().inner_margin(Margin { left: 6.0, ..Default::default() }))
            .show_inside(ui, |ui| changed = self.song(ui, player, status.as_ref(), set, now, &mut clicked));
        if let Some(action) = clicked {
            let at = place(&player.session, status.as_ref(), now);
            self.act(action, &mut player.session, status.as_ref(), at, lead);
            ctx.request_repaint();
        }

        let tapping = self.open.as_ref().map(|o| o.tapper.tapping()).unwrap_or(false);
        if tapping && player.session.is_playing() {
            ctx.request_repaint(); // full frame rate, or a press is seen late
        }
        changed
    }

    fn list(&mut self, ui: &mut Ui, session: &mut Session) {
        ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(tr!("lyrics.search")).desired_width(f32::INFINITY));
        ui.add_space(6.0);
        let search = self.search.trim().to_lowercase();
        let mut click = None;
        egui::ScrollArea::vertical().id_source("lyrics_list_scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if self.songs.is_empty() {
                ui.label(RichText::new(tr!("rehearsal.no_songs")).size(13.0).color(DIM));
            }
            for s in self.songs.iter().filter(|s| s.name.to_lowercase().contains(&search)) {
                let on = self.open.as_ref().map(|o| same_path(&o.path, &s.path)).unwrap_or(false);
                // the one that is open may be ahead of its file
                let state = match &self.open {
                    Some(o) if on && (o.file.is_some() || o.saving.is_some()) => State::of(o.tapper.doc(), &o.errors),
                    _ => s.state,
                };
                if song_row(ui, &s.name, state, on) && !on {
                    click = Some(s.path.clone());
                }
            }
        });
        if let Some(path) = click {
            self.select(&path, session);
        }
    }

    /// The keys of the mode, each one also a button. Returns the clicked one.
    fn key_list(&self, ui: &mut Ui, enabled: bool) -> Option<Action> {
        let o = self.open.as_ref()?;
        let mut clicked = None;
        let editable = o.editable();
        let tapping = o.tapper.tapping();
        ui.spacing_mut().item_spacing.y = 3.0;
        let (title, color) = if tapping { (tr!("lyrics.mode_tap"), ORANGE) } else { (tr!("lyrics.mode_listen"), TEXT) };
        ui.label(RichText::new(title).size(18.0).strong().color(color));
        ui.add_space(4.0);
        if self.cue.is_some() {
            ui.label(RichText::new(tr!("lyrics.cue_keys")).size(13.0).color(DIM));
            return None;
        }
        let mut row = |ui: &mut Ui, key: &str, text: &str, action: Action, on: bool| {
            if key_row(ui, key, text, on && enabled) {
                clicked = Some(action);
            }
        };
        if tapping {
            row(ui, tr!("lyrics.key_space"), tr!("lyrics.do_tap"), Action::Space, true);
            row(ui, "Enter", tr!("lyrics.do_listen"), Action::Mode, editable);
            row(ui, tr!("lyrics.key_left"), tr!("lyrics.do_back_tap"), Action::Back, true);
            row(ui, "X", tr!("lyrics.do_delete"), Action::Delete, editable && !o.tapper.done());
        } else {
            row(ui, tr!("lyrics.key_space"), tr!("lyrics.do_play"), Action::Space, true);
            row(ui, "Enter", tr!("lyrics.do_tap_here"), Action::Mode, editable);
            row(ui, tr!("lyrics.key_left"), tr!("lyrics.do_back"), Action::Back, true);
            row(ui, tr!("lyrics.key_right"), tr!("lyrics.do_forward"), Action::Forward, true);
            row(ui, tr!("lyrics.key_page_up"), tr!("lyrics.do_long_back"), Action::LongBack, true);
            row(ui, tr!("lyrics.key_page_down"), tr!("lyrics.do_long_forward"), Action::LongForward, true);
            row(ui, tr!("lyrics.key_home"), tr!("lyrics.do_start"), Action::Start, true);
        }
        ui.add_space(8.0);
        row(ui, "A", tr!("lyrics.do_gap"), Action::Gap, editable);
        row(ui, "H", tr!("lyrics.do_cue"), Action::Cue, editable);
        row(ui, "E", tr!("lyrics.do_end"), Action::EndSinging, editable);
        row(ui, "P", tr!("lyrics.do_pause"), Action::PlayPause, true);
        row(ui, tr!("lyrics.key_undo"), tr!("lyrics.do_undo"), Action::Undo, o.tapper.can_undo());
        row(ui, tr!("lyrics.key_redo"), tr!("lyrics.do_redo"), Action::Redo, o.tapper.can_redo());
        clicked
    }

    /// The middle: mode and messages, the picture, the player.
    fn song(
        &mut self,
        ui: &mut Ui,
        player: &mut RehearsalPanel,
        status: Option<&Status>,
        set: &mut LyricsSettings,
        now: Instant,
        clicked: &mut Option<Action>,
    ) -> bool {
        let old = *set;
        if let Some(e) = &self.error {
            ui.add(egui::Label::new(RichText::new(e).size(15.0).color(RED)).wrap(true));
        }
        let Some(o) = self.open.as_mut() else {
            if self.error.is_none() {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| ui.label(RichText::new(tr!("lyrics.choose")).size(15.0).color(DIM)));
            }
            return false;
        };
        let place = place(&player.session, status, now);
        let length = status.map(|s| s.length_seconds).filter(|l| *l > 0.0).unwrap_or(o.project.duration()) * 1000.0;
        let stage = o.stage(place.pos, length, set);

        // mode, time, part, open lines
        ui.horizontal(|ui| {
            let tapping = o.tapper.tapping();
            for (on, text) in [(!tapping, tr!("lyrics.mode_listen")), (tapping, tr!("lyrics.mode_tap"))] {
                let button = egui::Button::new(RichText::new(text).size(15.0).color(if on { Color32::WHITE } else { TEXT }))
                    .fill(if on { ORANGE } else { PANEL })
                    .min_size(vec2(90.0, 28.0));
                if ui.add_enabled(on || o.editable(), button).clicked() && !on {
                    *clicked = Some(Action::Mode);
                }
            }
            ui.add_space(12.0);
            let clock = format!("{} / {}", fmt_clock(place.pos / 1000.0), fmt_clock(length / 1000.0));
            ui.label(RichText::new(clock).size(18.0).color(TEXT));
            if status.map(|s| s.state != PlayState::Playing).unwrap_or(true) {
                ui.label(RichText::new(tr!("lyrics.standing")).size(13.0).color(DIM));
            }
            ui.add_space(12.0);
            let part = match stage.current {
                Some(i) if tapping => o.tapper.doc().part(i),
                Some(i) => o.shown.as_ref().map(|(_, l)| l.part(i)).unwrap_or(""),
                None => "",
            };
            ui.label(RichText::new(part).size(15.0).color(Color32::from_rgb(90, 170, 255)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (text, color) = State::of(o.tapper.doc(), &o.errors).label();
                ui.add_space(8.0);
                ui.label(RichText::new(text).size(15.0).color(color));
            });
        });
        ui.add_space(4.0);
        let say = |ui: &mut Ui, text: &str, color: Color32| {
            ui.add(egui::Label::new(RichText::new(text).size(13.0).color(color)).wrap(true));
        };
        if let Some(from) = o.check.clone() {
            ui.horizontal_wrapped(|ui| {
                say(ui, &tr!("lyrics.check_times", name = from), ORANGE);
                if o.editable() && ui.button(tr!("lyrics.times_ok")).clicked() {
                    let doc = Document::parse(&times_checked(&o.tapper.tidy().write())).0;
                    o.tapper.replace(doc, place.pos as i64);
                    o.check = None;
                }
            });
        }
        if !o.errors.is_empty() {
            for e in o.errors.iter().take(4) {
                say(ui, &e.message(), RED);
            }
            say(ui, tr!("lyrics.locked"), ORANGE);
        }
        for e in o.error.as_deref().into_iter().chain(player.session.error()) {
            say(ui, e, RED);
        }
        for w in status.iter().flat_map(|s| s.warnings.iter()) {
            say(ui, &tr!("common.warning", text = w), ORANGE);
        }

        // the picture, as big as the room above the player allows
        let below = 104.0;
        let area = ui.available_rect_before_wrap();
        let area = egui::Rect::from_min_size(area.min, vec2(area.width(), (area.height() - below).max(60.0)));
        let rect = fit(area);
        ui.allocate_rect(egui::Rect::from_min_size(area.min, vec2(area.width(), rect.height())), Sense::hover());
        if self.view.draw(ui.painter(), rect, &stage, set.font_percent as f32, now) {
            ui.ctx().request_repaint();
        }
        ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0_f32, LINE));
        ui.add_space(8.0);

        if self.cue.is_some() {
            self.cue_field(ui, &mut player.session);
            return false;
        }
        if let Some(st) = status {
            let width = (ui.available_width() - 8.0).max(100.0);
            if let Some(target) = player.progress(ui, st, width) {
                o.tapper.jump((target * 1000.0) as i64);
            }
            if st.underruns > 0 {
                say(ui, &tr!("rehearsal.dropouts", n = st.underruns), RED);
            }
        }
        ui.horizontal(|ui| {
            let playing = status.map(|s| s.state == PlayState::Playing).unwrap_or(false);
            if player.play_button(ui, playing, TRANSPORT_SMALL) {
                *clicked = Some(Action::PlayPause);
            }
            ui.add_space(14.0);
            for (text, tip, value, range, unit) in [
                (tr!("lyrics.set_font"), tr!("lyrics.set_font_tip"), &mut set.font_percent, LyricsSettings::FONT_PERCENT, " %"),
                (tr!("lyrics.set_lead"), tr!("lyrics.set_lead_tip"), &mut set.lead_ms, LyricsSettings::LEAD_MS, " ms"),
                (tr!("lyrics.set_pause"), tr!("lyrics.set_pause_tip"), &mut set.pause_s, LyricsSettings::PAUSE_S, " s"),
            ] {
                let speed = if unit == " ms" { 5.0 } else { 0.1 };
                ui.label(RichText::new(text).size(13.0).color(DIM)).on_hover_text(tip);
                ui.add(egui::DragValue::new(value).clamp_range(range).suffix(unit).speed(speed)).on_hover_text(tip);
                ui.add_space(8.0);
            }
        });
        *set != old
    }

    /// The field for the cue of the white line. All keys belong to it.
    fn cue_field(&mut self, ui: &mut Ui, session: &mut Session) {
        let Some(edit) = self.cue.as_mut() else { return };
        let mut done = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("lyrics.cue")).size(15.0).color(ORANGE));
            let field = ui.add(egui::TextEdit::singleline(&mut edit.text).hint_text("STOP").desired_width(260.0));
            field.request_focus();
            if ui.button(tr!("common.ok")).clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                done = Some(true);
            }
            if ui.button(tr!("common.cancel")).clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                done = Some(false);
            }
            if done.is_some() {
                field.surrender_focus();
            }
        });
        let Some(take) = done else { return };
        let Some(edit) = self.cue.take() else { return };
        if let (true, Some(o)) = (take, self.open.as_mut()) {
            o.tapper.set_cue(edit.line, &edit.text);
        }
        if let Some(st) = session.current_status().filter(|s| edit.was_playing && s.state == PlayState::Paused) {
            session.toggle_play(&st);
        }
    }

    fn conflict_window(&mut self, ctx: &egui::Context) {
        let Some(o) = self.open.as_mut().filter(|o| o.conflict) else { return };
        let mut force = None;
        egui::Window::new(tr!("lyrics.conflict_title"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_max_width(460.0);
                ui.label(tr!("lyrics.conflict", name = o.project.name));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(tr!("lyrics.conflict_mine")).clicked() {
                        force = Some(true);
                    }
                    if ui.button(tr!("lyrics.conflict_theirs")).clicked() {
                        force = Some(false);
                    }
                });
            });
        match force {
            Some(true) => {
                o.save(true);
            }
            Some(false) => o.read(),
            None => {}
        }
    }
}

/// Where the song is at `at`.
fn place(session: &Session, status: Option<&Status>, at: Instant) -> Place {
    status
        .map(|st| {
            let (seconds, moving) = session.heard(st, at);
            Place { pos: seconds * 1000.0, moving }
        })
        .unwrap_or_default()
}

/// One song of the list; true if it was clicked.
fn song_row(ui: &mut Ui, name: &str, state: State, on: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, 26.0), Sense::click());
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if on {
        p.rect_filled(rect, 3.0, Color32::from_rgba_unmultiplied(0xf0, 0x6b, 0x19, 0x70));
        p.rect_stroke(rect.shrink(0.5), 3.0, Stroke::new(1.0_f32, ORANGE));
    } else if resp.hovered() {
        p.rect_filled(rect, 3.0, PANEL);
    }
    let (label, color) = state.label();
    let y = rect.center().y;
    let label = p.layout_no_wrap(label, FontId::proportional(12.0), if on { TEXT } else { color });
    let left = rect.right() - 8.0 - label.size().x;
    let names = p.with_clip_rect(egui::Rect::from_min_max(rect.min, pos2(left - 6.0, rect.bottom())).intersect(p.clip_rect()));
    names.text(pos2(rect.left() + 8.0, y), Align2::LEFT_CENTER, name, FontId::proportional(14.0), if state == State::None && !on { DIM } else { TEXT });
    p.galley(pos2(left, y - label.size().y / 2.0), label, TEXT);
    resp.on_hover_text(name).clicked()
}

/// A key and what it does; true if it was clicked.
fn key_row(ui: &mut Ui, key: &str, text: &str, enabled: bool) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), sense);
    let p = ui.painter();
    if enabled && resp.hovered() {
        p.rect_filled(rect, 3.0, PANEL);
    }
    let (strong, weak) = if enabled { (TEXT, DIM) } else { (LINE, LINE) };
    p.text(pos2(rect.left() + 6.0, rect.top() + 2.0), Align2::LEFT_TOP, key, FontId::proportional(15.0), strong);
    p.text(pos2(rect.left() + 6.0, rect.bottom() - 2.0), Align2::LEFT_BOTTOM, text, FontId::proportional(12.5), weak);
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lp16_tool::lyrics_file::path_of;
    use lp16_tool::rehearsal_session::memory::MemoryDevice;
    use lp16_tool::{generate_songprj, ProjectTrack};
    use std::path::PathBuf;

    const RATE: u32 = 48000;

    /// A library with one quiet song per name, and the tab.
    struct Rig {
        dir: PathBuf,
        ctx: egui::Context,
        dev: MemoryDevice,
        player: RehearsalPanel,
        panel: LyricsPanel,
        set: LyricsSettings,
    }

    impl Rig {
        fn new(name: &str, songs: &[(&str, Option<&str>)], seconds: u32) -> Rig {
            let dir = std::env::temp_dir().join(format!("lp16-gui-lyrics-{}-{}", name, std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let lib = dir.to_string_lossy().into_owned();
            for (song, text) in songs {
                let wav = dir.join(format!("{}.wav", song));
                let bytes = RATE * seconds * 2;
                let mut b = Vec::new();
                b.extend_from_slice(b"RIFF");
                b.extend_from_slice(&(36 + bytes).to_le_bytes());
                b.extend_from_slice(b"WAVEfmt ");
                b.extend_from_slice(&16u32.to_le_bytes());
                b.extend_from_slice(&[1, 0, 1, 0]);
                b.extend_from_slice(&RATE.to_le_bytes());
                b.extend_from_slice(&(RATE * 2).to_le_bytes());
                b.extend_from_slice(&[2, 0, 16, 0]);
                b.extend_from_slice(b"data");
                b.extend_from_slice(&bytes.to_le_bytes());
                b.resize(b.len() + bytes as usize, 0);
                std::fs::write(&wav, b).unwrap();
                let mut prj = SongProject::parse(&generate_songprj(song, 0, RATE, 16, 1), &lib);
                prj.tracks = vec![ProjectTrack::new(0, &wav.to_string_lossy(), &lib)];
                prj.save_as(&dir.join(format!("{}.songprj", song)).to_string_lossy()).unwrap();
                if let Some(t) = text {
                    std::fs::write(dir.join(format!("{}.songtext", song)), t).unwrap();
                }
            }
            let ctx = egui::Context::default();
            ctx.set_fonts(crate::gui_lyrics_stage::font_definitions());
            let dev = MemoryDevice::new();
            let mut player = RehearsalPanel::default();
            player.session = Session::new(Box::new(dev.clone()));
            player.session.set_autoplay(true);
            let mut panel = LyricsPanel::default();
            let list: Vec<_> = songs.iter().map(|(n, _)| (dir.join(format!("{}.songprj", n)).to_string_lossy().into_owned(), n.to_string())).collect();
            panel.set_songs(&lib, list.into_iter());
            Rig { dir, ctx, dev, player, panel, set: LyricsSettings::default() }
        }

        fn song(&self, name: &str) -> PathBuf {
            self.dir.join(format!("{}.songprj", name))
        }

        fn select(&mut self, name: &str) {
            let path = self.song(name).to_string_lossy().into_owned();
            self.panel.select(&path, &mut self.player.session);
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            let size = vec2(1500.0, 950.0);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(pos2(0.0, 0.0), size)),
                events,
                ..Default::default()
            };
            let (panel, player, set) = (&mut self.panel, &mut self.player, &mut self.set);
            let _ = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| panel.ui(ui, player, set, true));
                panel.tick(ctx);
            });
        }

        fn event(key: Key, pressed: bool) -> egui::Event {
            egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() }
        }

        fn press(&mut self, key: Key) {
            self.frame(vec![Rig::event(key, true)]);
            self.frame(vec![Rig::event(key, false)]);
        }

        /// A tenth of a second goes by.
        fn play(&mut self) {
            self.player.session.current_status();
            self.dev.render(RATE as usize / 10);
        }

        fn times(&self) -> Vec<Option<i64>> {
            self.panel.open.as_ref().unwrap().tapper.doc().lines.iter().map(|l| l.time).collect()
        }

        fn state(&self) -> PlayState {
            self.player.session.current_status().unwrap().state
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn tapping_with_the_keys() {
        let mut r = Rig::new("tap", &[("A", Some("la\nlo\nlu\n")), ("B", None)], 2);
        r.select("A");
        r.frame(vec![]);
        // new lyrics open for tapping, nothing plays by itself
        assert!(r.panel.open.as_ref().unwrap().tapper.tapping());
        assert_eq!(r.state(), PlayState::Stopped);
        // the first Space starts the music, only then lines are set
        r.press(Key::Space);
        assert_eq!((r.state(), r.times()), (PlayState::Playing, vec![None; 3]));
        r.play();
        r.play();
        // held down: one line
        r.frame(vec![Rig::event(Key::Space, true)]);
        for _ in 0..5 {
            r.frame(vec![Rig::event(Key::Space, true)]);
        }
        r.frame(vec![Rig::event(Key::Space, false)]);
        let t = r.times();
        assert!(t[0].is_some() && t[1].is_none(), "{:?}", t);
        // the changes are written by themselves
        std::thread::sleep(SONG_SAVE_DELAY + Duration::from_millis(20));
        r.frame(vec![]);
        r.panel.open.as_mut().unwrap().finish_saving(true);
        let disk = || std::fs::read_to_string(path_of(&r.song("A"))).unwrap();
        assert!(disk().contains(" | la\nlo\nlu\n"), "{}", disk());
        // to the end with autoplay on: no other song starts
        for _ in 0..25 {
            r.play();
        }
        assert_eq!(r.state(), PlayState::Ended);
        r.press(Key::Space); // does not start again and spoil everything
        assert_eq!((r.state(), r.times()), (PlayState::Ended, t));
        assert!(r.player.session.autoplay());
        // back opens the line again
        r.press(Key::ArrowLeft);
        assert_eq!(r.times(), [None; 3]);
    }

    #[test]
    fn a_cue_is_written_while_the_music_waits() {
        let mut r = Rig::new("cue", &[("A", Some("0:00.000 | la\n0:01.500 | lo\n"))], 2);
        r.select("A");
        r.press(Key::Space);
        r.play();
        r.frame(vec![Rig::event(Key::H, true), egui::Event::Text("h".into())]);
        assert_eq!(r.state(), PlayState::Paused);
        // letters belong to the field now
        r.frame(vec![Rig::event(Key::H, false), Rig::event(Key::X, true), egui::Event::Text("X".into())]);
        r.frame(vec![Rig::event(Key::Enter, true)]);
        assert_eq!(r.state(), PlayState::Playing);
        let o = r.panel.open.as_ref().unwrap();
        assert_eq!((o.tapper.doc().lines[0].raw.as_str(), o.tapper.tapping()), ("la {X}", false));
    }

    #[test]
    fn leaving_and_changing_the_song_saves() {
        let mut r = Rig::new("leave", &[("A", Some("0:01.000 | la\nlo\n")), ("B", None)], 2);
        r.select("A");
        r.press(Key::Enter);
        r.press(Key::A); // no white line yet: nothing
        r.press(Key::X);
        r.select("B");
        assert_eq!(std::fs::read_to_string(path_of(&r.song("A"))).unwrap(), "lo\n");
        assert_eq!(std::fs::read_to_string(r.dir.join("A.songtext.bak")).unwrap(), "0:01.000 | la\nlo\n");
        assert_eq!(r.panel.songs[0].state, State::Untapped);
        // a song without lyrics stays without a file
        r.press(Key::E);
        r.press(Key::X);
        r.panel.leave(&r.player.session);
        assert!(!path_of(&r.song("B")).exists());
    }

    #[test]
    fn a_file_changed_outside_stops_the_saving() {
        let mut r = Rig::new("conflict", &[("A", Some("0:01.000 | la\n0:02.000 | lo\n")), ("B", None)], 3);
        r.select("A");
        std::fs::write(path_of(&r.song("A")), "0:01.000 | other\n").unwrap();
        r.press(Key::Enter);
        r.press(Key::X);
        r.select("B"); // refused, or the change would be lost
        assert!(r.panel.open.as_ref().unwrap().conflict);
        r.frame(vec![]);
        assert_eq!(std::fs::read_to_string(path_of(&r.song("A"))).unwrap(), "0:01.000 | other\n");
        r.panel.shutdown(&r.player.session);
        assert_eq!(std::fs::read_to_string(r.dir.join("A.songtext.mine")).unwrap(), "0:02.000 | lo\n");
    }

    #[test]
    fn errors_lock_the_lyrics() {
        let mut r = Rig::new("errors", &[("A", Some("0:01.000 | la\n0.100 | lo\n"))], 2);
        assert_eq!(r.panel.songs[0].state, State::Errors);
        r.select("A");
        for key in [Key::Enter, Key::X, Key::E, Key::A] {
            r.press(key);
        }
        let o = r.panel.open.as_ref().unwrap();
        assert_eq!((o.tapper.tapping(), o.tapper.revision()), (false, 0));
    }

    #[test]
    fn a_song_of_the_rehearsal_goes_on_in_the_tab() {
        let mut r = Rig::new("enter", &[("A", None), ("B", Some("la\n"))], 2);
        let prj = SongProject::load(&r.song("B").to_string_lossy(), &r.dir.to_string_lossy()).unwrap();
        r.player.session.play_song(&prj);
        r.play();
        r.panel.enter(&mut r.player.session);
        r.frame(vec![]);
        assert_eq!((r.panel.open.as_ref().unwrap().path.as_str(), r.state()), (prj.path.as_str(), PlayState::Playing));
    }
}
