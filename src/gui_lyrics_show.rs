//! The lyrics in the Rehearsal tab: they follow the song in the player and
//! cannot be changed here (that is the Lyrics tab, `gui_lyrics`).

use crate::gui_app::{DIM, LINE};
use crate::gui_lyrics::{place, title_and_tempo};
use crate::gui_lyrics_stage::StageView;
use eframe::egui::{Color32, Rect, Sense, Stroke, Ui};
use lp16_tool::lyrics::{Document, Lyrics};
use lp16_tool::lyrics_file::LyricsFile;
use lp16_tool::lyrics_view::{listening, notice, LyricsSettings, Stage};
use lp16_tool::path_key::same_path;
use lp16_tool::rehearsal::{PlayState, Status};
use lp16_tool::rehearsal_session::Session;
use lp16_tool::{tr, SongProject, Tempo};
use std::path::Path;
use std::time::Instant;

struct Shown {
    path: String,
    title: String,
    tempo: Vec<Tempo>,
    /// Err: why the file cannot be read
    doc: Result<Document, String>,
    /// with pauses, for this length (ms) and pause setting
    lyrics: Option<((u64, u32), Lyrics)>,
}

impl Shown {
    fn load(project: &SongProject) -> Shown {
        let (title, tempo) = title_and_tempo(project);
        let doc = LyricsFile::open(Path::new(&project.path))
            .map(|(_, text)| Document::parse(&text.unwrap_or_default()).0)
            .map_err(|e| tr!("lyrics.cannot_read", err = e));
        Shown { path: project.path.clone(), title, tempo, doc, lyrics: None }
    }

    fn stage(&mut self, pos: f64, length: f64, set: &LyricsSettings) -> Stage {
        let doc = match &self.doc {
            Err(e) => return notice(&self.title, e),
            Ok(doc) if doc.lines.is_empty() => return notice(&self.title, tr!("lyrics.none")),
            Ok(doc) => doc,
        };
        let key = (length as u64, set.pause_s);
        if self.lyrics.as_ref().map(|(k, _)| *k != key).unwrap_or(true) {
            self.lyrics = Some((key, Lyrics::new(doc, length).with_pauses(length, set.pause_s as f64 * 1000.0)));
        }
        let lyrics = self.lyrics.as_ref().map(|(_, l)| l).expect("set above");
        listening(&self.title, lyrics, pos, set.lead_ms as f64, &self.tempo).with(set.text, set.chords)
    }
}

#[derive(Default)]
pub struct LyricsShow {
    shown: Option<Shown>,
    view: StageView,
}

impl LyricsShow {
    /// The files may have changed: read them again.
    pub fn reload(&mut self) {
        self.shown = None;
    }

    /// Fill the rest of `ui` with the lyrics of the loaded song.
    pub fn ui(&mut self, ui: &mut Ui, session: &Session, status: Option<&Status>, set: &LyricsSettings) {
        let rect = Rect::from_min_size(ui.available_rect_before_wrap().min, ui.available_size().max(egui_min()));
        ui.allocate_rect(rect, Sense::hover());
        let project = status.filter(|s| s.state != PlayState::Empty).and_then(|s| s.index).and_then(|i| session.project(i));
        let (Some(project), Some(st)) = (project, status) else {
            self.shown = None;
            ui.painter().rect(rect, 0.0, Color32::BLACK, Stroke::new(1.0_f32, LINE));
            let font = eframe::egui::FontId::proportional(15.0);
            ui.painter().text(rect.center(), eframe::egui::Align2::CENTER_CENTER, tr!("lyrics.no_song"), font, DIM);
            return;
        };
        if !self.shown.as_ref().map(|s| same_path(&s.path, &project.path)).unwrap_or(false) {
            self.shown = Some(Shown::load(project));
            self.view = StageView::default();
        }
        let now = Instant::now();
        let pos = place(session, status, now).pos;
        let length = if st.length_seconds > 0.0 { st.length_seconds } else { project.duration() } * 1000.0;
        let Some(shown) = self.shown.as_mut() else { return };
        let stage = shown.stage(pos, length, set);
        if self.view.draw(ui.painter(), rect, &stage, set.font_percent as f32, now) {
            ui.ctx().request_repaint();
        }
        ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0_f32, LINE));
    }

    #[cfg(test)]
    pub fn title(&self) -> Option<&str> {
        self.shown.as_ref().map(|s| s.title.as_str())
    }
}

/// Never draw into an empty rectangle.
fn egui_min() -> eframe::egui::Vec2 {
    eframe::egui::vec2(40.0, 20.0)
}
