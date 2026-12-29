//! The lyrics on the screen: which blocks stand below each other in which
//! colour, the bar at the bottom, the bars left until the next line, and
//! where long lines wrap. Nothing is drawn here (see `gui_lyrics_stage`).

use crate::lyrics::{chords, has_gap, line_text, Lyrics, ShowLine};
use crate::lyrics_tap::Tapper;
use crate::Tempo;

/// More lines than this never fit on the screen.
const MAX_COMING: usize = 12;
/// The countdown turns orange at this many bars (or seconds).
const LAST_BARS: u32 = 2;
const LAST_SECONDS: u32 = 4;

/// How the lyrics are shown (`lyrics_*` in lp16-tool.toml).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LyricsSettings {
    /// font height in percent of the height of the picture
    pub font_percent: u32,
    /// a line turns white this much early (ms)
    pub lead_ms: u32,
    /// a pause is shown from this many seconds without singing on
    pub pause_s: u32,
    /// show the sung text, the chords; at least one of them
    pub text: bool,
    pub chords: bool,
}

/// The parts of the Rehearsal tab that are shown (`rehearsal_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RehearsalView {
    pub player: bool,
    pub lyrics: bool,
    pub mixer: bool,
}

impl Default for RehearsalView {
    fn default() -> Self {
        RehearsalView { player: true, lyrics: true, mixer: true }
    }
}

impl RehearsalView {
    /// A line of the config file; an invalid value is ignored.
    pub fn feed(&mut self, key: &str, value: &str) {
        let Ok(on) = value.parse::<bool>() else { return };
        match key {
            "rehearsal_player" => self.player = on,
            "rehearsal_lyrics" => self.lyrics = on,
            "rehearsal_mixer" => self.mixer = on,
            _ => {}
        }
    }

    pub fn to_config_text(&self) -> String {
        format!(
            "rehearsal_player = \"{}\"\r\nrehearsal_lyrics = \"{}\"\r\nrehearsal_mixer = \"{}\"\r\n",
            self.player, self.lyrics, self.mixer
        )
    }
}

impl LyricsSettings {
    pub const FONT_PERCENT: std::ops::RangeInclusive<u32> = 5..=40;
    pub const LEAD_MS: std::ops::RangeInclusive<u32> = 0..=2000;
    pub const PAUSE_S: std::ops::RangeInclusive<u32> = 2..=60;

    /// A line of the config file; an invalid value is ignored.
    pub fn feed(&mut self, key: &str, value: &str) {
        if let Ok(on) = value.parse::<bool>() {
            match key {
                "lyrics_text" => self.show_text(on),
                "lyrics_chords" => self.show_chords(on),
                _ => {}
            }
        }
        let Ok(v) = value.parse::<u32>() else { return };
        match key {
            "lyrics_font_percent" if Self::FONT_PERCENT.contains(&v) => self.font_percent = v,
            "lyrics_lead_ms" if Self::LEAD_MS.contains(&v) => self.lead_ms = v,
            "lyrics_pause_s" if Self::PAUSE_S.contains(&v) => self.pause_s = v,
            _ => {}
        }
    }

    /// Switching the last of the two off switches the other one on.
    pub fn show_text(&mut self, on: bool) {
        self.text = on;
        self.chords |= !on;
    }

    pub fn show_chords(&mut self, on: bool) {
        self.chords = on;
        self.text |= !on;
    }

    pub fn to_config_text(&self) -> String {
        // the chords first: read in this order both come back as they are
        format!(
            "lyrics_font_percent = \"{}\"\r\nlyrics_lead_ms = \"{}\"\r\nlyrics_pause_s = \"{}\"\r\n\
             lyrics_chords = \"{}\"\r\nlyrics_text = \"{}\"\r\n",
            self.font_percent, self.lead_ms, self.pause_s, self.chords, self.text
        )
    }
}

impl Default for LyricsSettings {
    fn default() -> Self {
        LyricsSettings { font_percent: 17, lead_ms: 300, pause_s: 6, text: true, chords: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    /// the line that is being sung
    Now,
    /// lines to come
    Coming,
    /// cues, the last bars of a countdown
    Cue,
    /// a pause that is running
    Pause,
    /// a pause to come
    ComingPause,
    /// the chords of the running line, of lines to come
    Chord,
    ComingChord,
    /// the line before the running one, and a cue behind it
    Past,
    PastCue,
}

impl Ink {
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Ink::Now => [255, 255, 255],
            Ink::Coming => [150, 150, 150],
            Ink::Cue => [255, 170, 0],
            Ink::Pause => [90, 170, 255],
            Ink::ComingPause => [60, 115, 170],
            Ink::Chord => [120, 220, 120],
            Ink::ComingChord => [75, 140, 75],
            Ink::Past => [120, 120, 120],
            Ink::PastCue => [150, 105, 20],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// a blank line
    Gap,
    /// text, and behind it a cue in its own colour
    Text {
        text: String,
        ink: Ink,
        cue: String,
        /// above which character of the text they stand; None: not a sung line
        chords: Option<Vec<(usize, String)>>,
    },
}

impl Block {
    fn new(text: impl Into<String>, ink: Ink) -> Block {
        Block::Text { text: text.into(), ink, cue: String::new(), chords: None }
    }

    fn line(l: &ShowLine, ink: Ink) -> Block {
        Block::Text { text: l.text.clone(), ink, cue: l.cue.clone(), chords: (!l.pause).then(|| l.chords.clone()) }
    }
}

/// One picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stage {
    pub blocks: Vec<Block>,
    /// index of the running line (to slide when it moves on by one)
    pub current: Option<usize>,
    /// the line before the running one; it stays above it, so a singer can
    /// finish it when the next one turns white early
    pub gone: Option<Block>,
    /// a blank line belongs between that line and the running one
    pub current_gap: bool,
    /// the bar at the bottom: song and part, the next part
    pub left: String,
    pub right: String,
}

impl Stage {
    /// Only the sung text, only the chords, or both.
    pub fn with(mut self, show_text: bool, show_chords: bool) -> Stage {
        for b in self.blocks.iter_mut().chain(self.gone.as_mut()) {
            let Block::Text { text, chords, .. } = b else { continue };
            let Some(list) = chords.as_ref().filter(|_| !show_text || !show_chords) else { continue };
            if !show_text {
                // a line without chords keeps its place
                let names: Vec<&str> = list.iter().map(|(_, c)| c.as_str()).collect();
                *text = if names.is_empty() { "\u{2013}".to_string() } else { names.join(" ") };
            }
            *chords = None;
        }
        self
    }
}

/// The chords for each of the rows `wrap` made of the text, counted from the
/// start of the row.
pub fn chords_of_rows(rows: &[(String, String)], chords: &[(usize, String)]) -> Vec<Vec<(usize, String)>> {
    let mut out: Vec<Vec<(usize, String)>> = vec![Vec::new(); rows.len()];
    let mut starts = Vec::new();
    let mut at = 0;
    for (i, (text, _)) in rows.iter().enumerate() {
        if i == 0 || !text.is_empty() {
            starts.push((i, at));
            at += text.chars().count() + 1;
        }
    }
    for (pos, name) in chords {
        if let Some((row, start)) = starts.iter().rev().find(|(_, start)| start <= pos) {
            out[*row].push((pos - start, name.clone()));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// bars
// ---------------------------------------------------------------------------

/// The time left until a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    Bars(u32),
    Seconds(u32),
}

/// The bars (rounded up) from `pos` to `target` (ms); without a tempo (no
/// MIDI file) the seconds. Changes of the tempo in between count.
pub fn left(target: f64, pos: f64, tempo: &[Tempo]) -> Left {
    // 1 ms less: exactly on the bar line it is one bar less
    let target = target - 1.0;
    if tempo.is_empty() {
        return Left::Seconds(((target - pos) / 1000.0).ceil().max(0.0) as u32);
    }
    let mut bars = 0.0;
    for (i, t) in tempo.iter().enumerate() {
        let from = if i == 0 { f64::MIN } else { t.time * 1000.0 }.max(pos);
        let to = tempo.get(i + 1).map(|n| n.time * 1000.0).unwrap_or(f64::MAX).min(target);
        if to > from {
            bars += (to - from) / (t.bar_seconds() * 1000.0);
        }
    }
    // the sum over several tempos is not exact
    Left::Bars((bars - 1e-6).ceil().max(0.0) as u32)
}

impl Left {
    fn soon(self) -> bool {
        match self {
            Left::Bars(n) => n <= LAST_BARS,
            Left::Seconds(n) => n <= LAST_SECONDS,
        }
    }

    /// "4 more bars"
    fn countdown(self) -> String {
        match self {
            Left::Bars(1) => tr!("lyrics.one_bar_left").to_string(),
            Left::Bars(n) => tr!("lyrics.bars_left", n = n),
            Left::Seconds(n) => tr!("lyrics.seconds_left", n = n),
        }
    }

    /// "SOLO (16 bars)"
    fn after_name(self, name: &str) -> String {
        match self {
            Left::Bars(1) => tr!("lyrics.pause_one_bar", name = name),
            Left::Bars(n) => tr!("lyrics.pause_bars", name = name, n = n),
            Left::Seconds(n) => tr!("lyrics.pause_seconds", name = name, n = n),
        }
    }

    /// "Chorus 1 in 4 bars"
    fn until(self, name: &str) -> String {
        match self {
            Left::Bars(1) => tr!("lyrics.in_one_bar", name = name),
            Left::Bars(n) => tr!("lyrics.in_bars", name = name, n = n),
            Left::Seconds(n) => tr!("lyrics.in_seconds", name = name, n = n),
        }
    }
}

// ---------------------------------------------------------------------------
// the pictures
// ---------------------------------------------------------------------------

fn bar_left(song: &str, part: &str) -> String {
    if part.is_empty() { song.to_string() } else { format!("{} - {}", song, part) }
}

/// The song has no lyrics, or none that can be shown.
pub fn notice(song: &str, text: &str) -> Stage {
    Stage {
        blocks: vec![Block::new(song, Ink::Now), Block::new(text, Ink::Coming)],
        left: song.to_string(),
        ..Default::default()
    }
}

/// The picture at `pos` (ms). `lyrics`: with pauses; a line turns white
/// `lead` ms early.
pub fn listening(song: &str, lyrics: &Lyrics, pos: f64, lead: f64, tempo: &[Tempo]) -> Stage {
    if lyrics.lines.is_empty() {
        return notice(song, tr!("lyrics.untapped"));
    }
    let lines = &lyrics.lines;
    let (current, next) = lyrics.at(pos, lead);
    let mut blocks = Vec::new();
    if let Some(l) = current.map(|i| &lines[i]) {
        if !l.pause {
            blocks.push(Block::line(l, Ink::Now));
        } else {
            blocks.push(Block::new(&l.text, Ink::Pause));
            if let Some(n) = lines.get(next) {
                let left = left(n.start, pos, tempo);
                blocks.push(Block::new(left.countdown(), if left.soon() { Ink::Cue } else { Ink::Pause }));
            }
        }
    }
    for (i, l) in lines.iter().enumerate().skip(next).take(MAX_COMING) {
        if !blocks.is_empty() && (l.gap || l.pause) {
            blocks.push(Block::Gap);
        }
        blocks.push(match (l.pause, lines.get(i + 1)) {
            (false, _) => Block::line(l, Ink::Coming),
            (true, Some(n)) => Block::new(left(n.start, l.start, tempo).after_name(&l.text), Ink::ComingPause),
            (true, None) => Block::new(&l.text, Ink::ComingPause),
        });
    }
    let gone = current.and_then(|i| i.checked_sub(1)).map(|i| {
        let l = &lines[i];
        Block::line(l, if l.pause { Ink::ComingPause } else { Ink::Past })
    });
    Stage {
        blocks,
        current,
        gone,
        current_gap: current.map(|i| lines[i].gap || lines[i].pause).unwrap_or(false),
        left: bar_left(song, current.map(|i| lyrics.part(i)).unwrap_or("")),
        right: lyrics.next_part(next).map(|(name, start)| left(start, pos, tempo).until(name)).unwrap_or_default(),
    }
}

/// The picture while tapping: white is the line tapped last, without lead
/// and without automatic pauses.
pub fn tapping(song: &str, tapper: &Tapper, pos: f64) -> Stage {
    let doc = tapper.doc();
    let current = tapper.current(pos as i64);
    let block = |i: usize, now: bool| {
        let t = line_text(&doc.lines[i].raw);
        let name = if t.pause && t.text.is_empty() { tr!("lyrics.pause").to_string() } else { t.text };
        let ink = match (t.pause, now) {
            (false, true) => Ink::Now,
            (false, false) => Ink::Coming,
            (true, true) => Ink::Pause,
            (true, false) => Ink::ComingPause,
        };
        let chords = (!t.pause).then(|| chords(&doc.lines[i].raw));
        (Block::Text { text: name, ink, cue: t.cue, chords }, t.pause)
    };
    let gap_above = |i: usize, pause: bool| pause || !doc.lines[i].headings().is_empty() || has_gap(&doc.lines[i].raw);
    let mut blocks = Vec::new();
    if current.is_none() {
        blocks.push(Block::new(tr!("lyrics.first_tap"), Ink::Pause));
    }
    let first = current.unwrap_or(0);
    for i in first..doc.lines.len().min(first + 1 + MAX_COMING) {
        let (b, pause) = block(i, current == Some(i));
        if i > first && gap_above(i, pause) {
            blocks.push(Block::Gap);
        }
        blocks.push(b);
    }
    if tapper.done() {
        blocks.push(Block::new(tr!("lyrics.all_tapped"), Ink::Pause));
    }
    Stage {
        blocks,
        current,
        gone: current.and_then(|i| i.checked_sub(1)).map(|i| {
            let mut b = block(i, false).0;
            if let Block::Text { ink: ink @ Ink::Coming, .. } = &mut b {
                *ink = Ink::Past;
            }
            b
        }),
        current_gap: current.map(|i| gap_above(i, block(i, true).1)).unwrap_or(false),
        left: bar_left(song, current.map(|i| doc.part(i)).unwrap_or("")),
        right: String::new(),
    }
}

/// Spread the words of a text and the cue behind it over rows not wider
/// than `width`. Returns per row the text and the cue on it. A word that
/// is too long stands alone.
pub fn wrap(text: &str, cue: &str, width: f32, measure: impl Fn(&str) -> f32) -> Vec<(String, String)> {
    fn join(a: &str, b: &str) -> String {
        if a.is_empty() || b.is_empty() { format!("{}{}", a, b) } else { format!("{} {}", a, b) }
    }
    let mut rows = Vec::new();
    let mut row = (String::new(), String::new());
    let words = text.split_whitespace().map(|w| (w, false)).chain(cue.split_whitespace().map(|w| (w, true)));
    for (word, is_cue) in words {
        let mut longer = row.clone();
        let side = if is_cue { &mut longer.1 } else { &mut longer.0 };
        *side = join(side, word);
        let empty = row.0.is_empty() && row.1.is_empty();
        if !empty && measure(&join(&longer.0, &longer.1)) > width {
            rows.push(std::mem::take(&mut row));
            let side = if is_cue { &mut row.1 } else { &mut row.0 };
            side.push_str(word);
        } else {
            row = longer;
        }
    }
    rows.push(row);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::tests::doc;

    fn tempo(list: &[(f64, f64)]) -> Vec<Tempo> {
        list.iter().map(|(time, bpm)| Tempo { time: *time, bpm: *bpm, beats: 4, beat_type: 4 }).collect()
    }

    /// 120 BPM: a bar lasts 2 s.
    fn t120() -> Vec<Tempo> {
        tempo(&[(0.0, 120.0)])
    }

    fn shown(s: &Stage) -> Vec<(&str, Ink)> {
        s.blocks
            .iter()
            .map(|b| match b {
                Block::Gap => ("", Ink::Coming),
                Block::Text { text, ink, .. } => (text.as_str(), *ink),
            })
            .collect()
    }

    #[test]
    fn counting_down_the_bars() {
        let at = |p: f64| left(10_000.0, p, &t120());
        assert_eq!([5990.0, 6000.0, 8000.0, 9990.0, 10_000.0, 12_000.0].map(at), [3, 2, 1, 1, 0, 0].map(Left::Bars));
        // 4 s at 120 BPM and 4 s at 60 BPM
        let two = tempo(&[(0.0, 120.0), (6.0, 60.0)]);
        assert_eq!(left(10_000.0, 2000.0, &two), Left::Bars(3));
        assert_eq!(left(10_000.0, 6000.0, &two), Left::Bars(1));
        // 3/4 and 6/8
        let mut t = t120();
        (t[0].beats, t[0].beat_type) = (3, 4);
        assert_eq!(left(6000.0, 0.0, &t), Left::Bars(4));
        (t[0].beats, t[0].beat_type) = (6, 8);
        assert_eq!(left(6000.0, 0.0, &t), Left::Bars(4));
        // no MIDI file
        assert_eq!(left(10_000.0, 2500.0, &[]), Left::Seconds(8));
        assert_eq!(left(10_000.0, 10_000.0, &[]), Left::Seconds(0));
    }

    const SONG: &str = "== Verse ==\n0:02 | a {STOP}\n0:06 | b\n== Solo ==\n== Chorus ==\n0:20 | c\n0:22 | > d\n";

    fn lyrics() -> Lyrics {
        Lyrics::new(&doc(SONG), 28_000.0).with_pauses(28_000.0, 6000.0)
    }

    #[test]
    fn a_line_is_sung() {
        let s = listening("Lied", &lyrics(), 1800.0, 300.0, &t120());
        // per character 4, 2 and (after the long gap) no seconds: the upper
        // one of the two middle values, 4 s, times 1.2
        let solo = tr!("lyrics.pause_bars", name = "SOLO", n = 5);
        assert_eq!(
            shown(&s),
            [
                ("a", Ink::Now),
                ("b", Ink::Coming),
                ("", Ink::Coming),
                (solo.as_str(), Ink::ComingPause),
                ("", Ink::Coming),
                ("c", Ink::Coming),
                ("", Ink::Coming),
                ("d", Ink::Coming),
                ("", Ink::Coming),
                (tr!("lyrics.end"), Ink::ComingPause),
            ]
        );
        assert!(matches!(&s.blocks[0], Block::Text { cue, .. } if cue == "STOP"));
        assert_eq!((s.current, s.left.as_str()), (Some(1), "Lied - Verse"));
        assert_eq!(s.right, tr!("lyrics.in_bars", name = "SOLO", n = 5));
        assert_eq!(s.gone, Some(Block::new(tr!("lyrics.intro"), Ink::ComingPause)));
    }

    #[test]
    fn a_pause_runs() {
        let s = listening("Lied", &lyrics(), 14_000.0, 300.0, &t120());
        assert_eq!(shown(&s)[0], ("SOLO", Ink::Pause));
        assert_eq!(shown(&s)[1], (tr!("lyrics.bars_left", n = 3).as_str(), Ink::Pause));
        assert_eq!(shown(&s)[2..4], [("", Ink::Coming), ("c", Ink::Coming)]);
        let s = listening("Lied", &lyrics(), 18_500.0, 300.0, &t120());
        assert_eq!(shown(&s)[1], (tr!("lyrics.one_bar_left"), Ink::Cue));
        let s = listening("Lied", &lyrics(), 12_500.0, 300.0, &[]);
        assert_eq!(shown(&s)[1], (tr!("lyrics.seconds_left", n = 8).as_str(), Ink::Pause));
    }

    #[test]
    fn nothing_tapped_yet() {
        let l = Lyrics::new(&doc("a\nb\n"), 9000.0).with_pauses(9000.0, 6000.0);
        let s = listening("Lied", &l, 0.0, 300.0, &[]);
        assert_eq!(shown(&s), [("Lied", Ink::Now), (tr!("lyrics.untapped"), Ink::Coming)]);
        assert_eq!(s.current, None);
    }

    #[test]
    fn the_picture_while_tapping() {
        let mut t = Tapper::new(doc("== Verse ==\na\nb {x}\n== Chorus ==\nc\n{}\n"));
        t.toggle_mode(0);
        let s = tapping("Lied", &t, 0.0);
        assert_eq!(
            shown(&s),
            [
                (tr!("lyrics.first_tap"), Ink::Pause),
                ("a", Ink::Coming),
                ("b", Ink::Coming),
                ("", Ink::Coming),
                ("c", Ink::Coming),
                ("", Ink::Coming),
                (tr!("lyrics.pause"), Ink::ComingPause),
            ]
        );
        for p in [100, 200, 300] {
            t.tap(p);
        }
        let s = tapping("Lied", &t, 300.0);
        assert_eq!((shown(&s)[0], s.left.as_str(), s.current), (("c", Ink::Now), "Lied - Chorus", Some(2)));
        t.tap(400);
        assert_eq!(
            shown(&tapping("Lied", &t, 400.0)),
            [(tr!("lyrics.pause"), Ink::Pause), (tr!("lyrics.all_tapped"), Ink::Pause)]
        );
    }

    #[test]
    fn long_lines_wrap_at_words() {
        let rows = |text: &str, cue: &str| wrap(text, cue, 10.0, |t| t.chars().count() as f32);
        let r = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(rows("eins zwei drei", "STOP"), [r("eins zwei", ""), r("drei", "STOP")]);
        assert_eq!(rows("eins zwei", "STOP"), [r("eins zwei", ""), r("", "STOP")]);
        assert_eq!(rows("Donaudampfschiff ab", ""), [r("Donaudampfschiff", ""), r("ab", "")]);
        assert_eq!(rows("", ""), [r("", "")]);
    }

    #[test]
    fn text_and_chords_can_be_switched() {
        let l = Lyrics::new(&doc("0:02 | [Am]la lo[C]lo {STOP}\n0:04 | lu\n"), 9000.0).with_pauses(9000.0, 6000.0);
        let first = |text, chords| match &listening("Lied", &l, 2000.0, 0.0, &[]).with(text, chords).blocks[..2] {
            [Block::Text { text: a, cue, chords, .. }, Block::Text { text: b, .. }] => {
                (a.clone(), b.clone(), cue.clone(), chords.as_ref().map(Vec::len))
            }
            _ => panic!(),
        };
        let row = |a: &str, b: &str, n| (a.to_string(), b.to_string(), "STOP".to_string(), n);
        assert_eq!(first(true, true), row("la lolo", "lu", Some(2)));
        assert_eq!(first(true, false), row("la lolo", "lu", None));
        assert_eq!(first(false, true), row("Am C", "\u{2013}", None));
        // a notice is no sung line
        let s = notice("Lied", "x");
        assert_eq!(s.clone().with(false, true), s);
        // never both off
        let mut set = LyricsSettings::default();
        set.show_text(false);
        assert_eq!((set.text, set.chords), (false, true));
        set.show_chords(false);
        assert_eq!((set.text, set.chords), (true, false));
    }

    #[test]
    fn chords_follow_the_text_into_the_next_row() {
        let rows = wrap("aa bb cc", "X", 5.0, |t| t.chars().count() as f32);
        assert_eq!(rows.len(), 2);
        let chords = [(0, "Am".to_string()), (4, "F".to_string()), (6, "G".to_string()), (9, "C".to_string())];
        let out = chords_of_rows(&rows, &chords);
        assert_eq!(out[0], [(0, "Am".to_string()), (4, "F".to_string())]);
        assert_eq!(out[1], [(0, "G".to_string()), (3, "C".to_string())]);
        // a row with only the rest of the cue gets none
        let rows = wrap("aa", "xxxx", 4.0, |t| t.chars().count() as f32);
        assert_eq!(chords_of_rows(&rows, &chords[..1]), [vec![(0, "Am".to_string())], vec![]]);
    }
}
