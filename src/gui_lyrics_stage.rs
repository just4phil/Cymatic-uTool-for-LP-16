//! Draws the picture of the lyrics (`lyrics_view::Stage`) into any
//! rectangle. All sizes are shares of the rectangle and the wrapping is
//! measured in one fixed font size, so a small picture wraps like a big one.

use eframe::egui::{self, pos2, vec2, Color32, FontFamily, FontId, Painter, Pos2, Rect};
use lp16_tool::lyrics_view::{chords_of_rows, wrap, Block, Ink, Stage};
use std::sync::Arc;
use std::time::{Duration, Instant};

const FAMILY: &str = "lyrics";
/// Height of the bar at the bottom, share of the height.
const BAR: f32 = 0.07;
const BAR_FILL: Color32 = Color32::from_rgb(25, 25, 25);
/// The text slides up this long when the next line begins.
const SLIDE: Duration = Duration::from_millis(180);
/// The font size the wrapping is measured in.
const MEASURE: f32 = 64.0;
// Sizes per "font height" of the setting. They give the picture of the
// Python program the lyrics came from: the same height of the capitals and
// the same distance of the rows.
const FONT_SIZE: f32 = 0.743;
const ROW: f32 = 0.683;
/// The font leaves more room above the capitals than a row has (per size).
const RISE: f32 = 0.18;
/// Size of the chords and height of their row, share of those of the text.
const CHORD: f32 = 0.6;

/// The fonts of the program: those of egui and the bold one of the lyrics.
pub fn font_definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let bold = include_bytes!("../fonts/AtkinsonHyperlegible-Bold.ttf");
    fonts.font_data.insert(FAMILY.into(), egui::FontData::from_static(bold));
    // characters it does not have come from the other fonts
    let mut family = vec![FAMILY.to_string()];
    family.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    fonts.families.insert(FontFamily::Name(FAMILY.into()), family);
    fonts
}

fn font(size: f32) -> FontId {
    FontId::new(size.max(1.0), FontFamily::Name(Arc::from(FAMILY)))
}

fn color(ink: Ink) -> Color32 {
    let [r, g, b] = ink.rgb();
    Color32::from_rgb(r, g, b)
}

/// Width of `text` per font size.
fn width_of(ctx: &egui::Context, text: &str) -> f32 {
    let font = font(MEASURE);
    ctx.fonts(|f| text.chars().map(|c| f.glyph_width(&font, c)).sum::<f32>()) / MEASURE
}

/// The biggest 16:9 rectangle in `area`, centred at its top.
pub fn fit(area: Rect) -> Rect {
    let w = area.width().min(area.height() * 16.0 / 9.0).max(0.0);
    Rect::from_min_size(pos2(area.center().x - w / 2.0, area.top()), vec2(w, w * 9.0 / 16.0))
}

/// The rows of a block in a picture with sides `size`; `percent`: the font
/// height of the setting.
fn rows(ctx: &egui::Context, text: &str, cue: &str, size: egui::Vec2, percent: f32) -> Vec<(String, String)> {
    let em = FONT_SIZE * percent / 100.0 * size.y;
    let room = size.x - 2.0 * margin(size);
    wrap(text, cue, room / em.max(0.001), |t| width_of(ctx, t))
}

fn margin(size: egui::Vec2) -> f32 {
    size.x / 50.0
}

/// A picture that is drawn again and again; knows when to slide.
#[derive(Default)]
pub struct StageView {
    current: Option<usize>,
    slide: Option<Instant>,
    /// where the running line was in the last picture (share of the height),
    /// the line above it and whether a blank line was between them
    at: f32,
    above: Option<Block>,
    above_gap: bool,
    /// while it slides: where the line began that is above now, and the one
    /// that leaves the picture
    from: f32,
    leaving: Option<(Block, bool)>,
}

impl StageView {
    /// Draw `stage` into `rect`. True while the text slides (draw again
    /// soon).
    pub fn draw(&mut self, painter: &Painter, rect: Rect, stage: &Stage, percent: f32, now: Instant) -> bool {
        // exactly one line further: slide up, so the eye finds the line
        // again; otherwise change at once
        if stage.current != self.current {
            let one_on = matches!((self.current, stage.current), (Some(a), Some(b)) if b == a + 1);
            self.slide = one_on.then_some(now);
            self.current = stage.current;
            self.from = self.at;
            self.leaving = self.above.take().map(|b| (b, self.above_gap));
        }
        let part = self.slide.map(|s| now.saturating_duration_since(s).as_secs_f32() / SLIDE.as_secs_f32()).unwrap_or(1.0);
        if part >= 1.0 {
            self.slide = None;
        }

        let ctx = painter.ctx().clone();
        let p = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        p.rect_filled(rect, 0.0, Color32::BLACK);
        let size = rect.size();
        let unit = percent / 100.0 * size.y;
        let row = ROW * unit;
        let (between, blank) = (row / 4.0, row * 0.6);
        let bottom = rect.bottom() - BAR * size.y;
        let x = rect.left() + margin(size);
        // draws a block (`paint`) and returns its height
        let block = |b: &Block, top: f32, paint: bool| -> f32 {
            let Block::Text { text, ink, cue, chords } = b else { return 0.0 };
            let rows = rows(&ctx, text, cue, size, percent);
            let chords = chords_of_rows(&rows, chords.as_deref().unwrap_or(&[]));
            let mut y = top;
            for ((text, cue), chords) in rows.iter().zip(&chords) {
                let above = if chords.is_empty() { 0.0 } else { CHORD * row };
                if paint && y < bottom && y + above + row > rect.top() {
                    if !chords.is_empty() {
                        let chord = if *ink == Ink::Now { Ink::Chord } else { Ink::ComingChord };
                        draw_chords(&p, pos2(x, y), FONT_SIZE * unit, size.x - 2.0 * margin(size), text, chords, color(chord));
                    }
                    draw_row(&p, pos2(x, y + above), FONT_SIZE * unit, text, *ink, cue);
                }
                y += above + row;
            }
            y - top
        };

        // the running line is the second one: room for the line before it is
        // kept even if there is none, so it does not jump
        let mut y = rect.top() + margin(size);
        let distance = |gap: bool| between + if gap { blank } else { 0.0 };
        if stage.current.is_some() {
            let with_chords = |b: &Block| matches!(b, Block::Text { chords: Some(c), .. } if !c.is_empty());
            let chords = stage.blocks.iter().chain(&stage.gone).any(with_chords);
            let least = row * if chords { 1.0 + CHORD } else { 1.0 } + between;
            let high = stage.gone.as_ref().map(|b| block(b, y, false) + distance(stage.current_gap)).unwrap_or(0.0);
            y += least.max(high);
            self.at = (y - rect.top()) / size.y;
            if let Some(gone) = &stage.gone {
                let top = y - high;
                let shift = if part < 1.0 { (rect.top() + self.from * size.y - top) * (1.0 - part) } else { 0.0 };
                block(gone, top + shift, true);
                if let (true, Some((b, gap))) = (part < 1.0, &self.leaving) {
                    let high = block(b, y, false) + distance(*gap);
                    block(b, top + shift - high, true);
                }
                y += shift;
            }
            self.above = stage.gone.clone();
            self.above_gap = stage.current_gap;
        }
        for b in &stage.blocks {
            if y >= bottom {
                break;
            }
            match b {
                Block::Gap => y += blank,
                Block::Text { .. } => y += block(b, y, true) + between,
            }
        }
        self.bar(&p, Rect::from_min_max(pos2(rect.left(), bottom), rect.max), stage);
        self.slide.is_some()
    }

    fn bar(&self, p: &Painter, rect: Rect, stage: &Stage) {
        p.rect_filled(rect, 0.0, BAR_FILL);
        let size = rect.height() * 0.62;
        let side = rect.width() / 50.0;
        let right = p.layout_no_wrap(stage.right.clone(), font(size), color(Ink::Pause));
        let y = rect.center().y - right.size().y / 2.0;
        let room = rect.width() - 3.0 * side - right.size().x;
        let mut left = stage.left.clone();
        let mut chars = left.chars().count();
        while chars > 1 && width_of(p.ctx(), &left) * size > room {
            chars -= 1;
            left = stage.left.chars().take(chars).chain(['…']).collect();
        }
        p.galley(pos2(rect.right() - side - right.size().x, y), right, Color32::WHITE);
        let left = p.layout_no_wrap(left, font(size), color(Ink::Coming));
        p.galley(pos2(rect.left() + side, y), left, Color32::WHITE);
    }
}

/// The chords above one row of text; they never overlap.
fn draw_chords(p: &Painter, at: Pos2, size: f32, room: f32, text: &str, chords: &[(usize, String)], ink: Color32) {
    let small = size * CHORD;
    let space = width_of(p.ctx(), " ") * small;
    let mut free = 0.0_f32;
    for (pos, name) in chords {
        let before: String = text.chars().take(*pos).collect();
        let galley = p.layout_no_wrap(name.clone(), font(small), ink);
        let w = galley.size().x;
        let dx = (width_of(p.ctx(), &before) * size).min(room - w).max(free);
        p.galley(at + vec2(dx, -RISE * small), galley, ink);
        free = dx + w + space;
    }
}

/// One row: the text and the cue behind it.
fn draw_row(p: &Painter, at: Pos2, size: f32, text: &str, ink: Ink, cue: &str) {
    let cue_ink = color(if ink == Ink::Past { Ink::PastCue } else { Ink::Cue });
    let ink = color(ink);
    let mut at = at - vec2(0.0, RISE * size);
    if !text.is_empty() {
        let galley = p.layout_no_wrap(text.to_string(), font(size), ink);
        let w = galley.size().x;
        p.galley(at, galley, ink);
        at.x += w + width_of(p.ctx(), " ") * size;
    }
    if !cue.is_empty() {
        p.galley(at, p.layout_no_wrap(cue.to_string(), font(size), cue_ink), cue_ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn in_frame(ppp: f32, f: impl Fn(&egui::Context) + 'static) {
        let ctx = egui::Context::default();
        ctx.set_fonts(font_definitions());
        ctx.set_pixels_per_point(ppp);
        for _ in 0..2 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| f(ctx));
        }
    }

    #[test]
    fn a_small_picture_wraps_like_a_big_one() {
        let text = "Weit hinten am Fluss steht ein altes Haus und wartet auf den Regen im November";
        let result = Arc::new(std::sync::Mutex::new(Vec::new()));
        for ppp in [1.0, 1.25, 1.5, 2.0] {
            for h in [90.0, 400.0, 1080.0, 2160.0] {
                let result = result.clone();
                in_frame(ppp, move |ctx| {
                    let r = rows(ctx, text, "STOP", vec2(h * 16.0 / 9.0, h), 17.0);
                    result.lock().unwrap().push(r);
                });
            }
        }
        let all = result.lock().unwrap();
        assert!(all[0].len() > 1, "{:?}", all[0]);
        assert!(all.iter().all(|r| *r == all[0]), "{:?}", all);
    }

    #[test]
    fn the_picture_is_16_to_9_and_inside() {
        let wide = fit(Rect::from_min_size(pos2(10.0, 20.0), vec2(1000.0, 90.0)));
        assert_eq!((wide.size(), wide.center().x, wide.top()), (vec2(160.0, 90.0), 510.0, 20.0));
        assert_eq!(fit(Rect::from_min_size(pos2(0.0, 0.0), vec2(160.0, 900.0))).size(), vec2(160.0, 90.0));
    }

    #[test]
    fn it_slides_only_to_the_next_line() {
        in_frame(1.0, |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0));
            let mut view = StageView::default();
            let now = Instant::now();
            let mut draw = |current: Option<usize>, ms: u64| {
                let line = Block::Text { text: "la".into(), ink: Ink::Now, cue: "x".into(), chords: Some(vec![(0, "Am".into()), (1, "C".into())]) };
                let stage = Stage { blocks: vec![line.clone(), Block::Gap, line.clone()], current, gone: Some(line), ..Default::default() };
                view.draw(&painter, rect, &stage, 17.0, now + Duration::from_millis(ms))
            };
            assert!(!draw(None, 0) && !draw(Some(0), 0));
            assert!(draw(Some(1), 10) && draw(Some(1), 150));
            assert!(!draw(Some(1), 200));
            assert!(!draw(Some(5), 300) && !draw(Some(4), 400));
        });
    }

    #[test]
    fn the_running_line_keeps_the_second_place() {
        in_frame(1.0, |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0));
            let line = |t: &str| Block::Text { text: t.into(), ink: Ink::Past, cue: String::new(), chords: Some(vec![(0, "Am".into())]) };
            let at = |gone: Option<Block>| {
                let mut view = StageView::default();
                let stage = Stage { blocks: vec![line("la")], current: Some(1), gone, ..Default::default() };
                view.draw(&painter, rect, &stage, 17.0, Instant::now());
                view.at * 900.0
            };
            // text, chords and the distance to the next line
            let row = ROW * 0.17 * 900.0;
            let expected = 32.0 + row * (1.0 + CHORD + 0.25);
            assert!((at(None) - expected).abs() < 0.1 && (at(Some(line("la"))) - expected).abs() < 0.1);
            // a long line before it is shown in full, too
            assert!(at(Some(line(&"la ".repeat(40)))) > expected + 0.9 * row);
        });
    }
}
