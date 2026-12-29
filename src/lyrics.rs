//! Song lyrics: the file format, the times of the lines and the pauses
//! between them. No window, no sound card, no files (see `lyrics_file`).
//!
//! ```text
//! # comment
//! == Verse 1 ==
//! 0:28.310 | First [Am]line of the verse
//! 0:31.466 | Second line {STOP}
//! a line without a time yet
//! ```
//!
//! Every time counts from the first sample of the song, like the position
//! of the player. `[...]` is a chord (shown if wanted), `{...}` a cue
//! shown in colour, a line that is only a cue is a pause from there on,
//! `>` before the text asks for a blank line above.
//!
//! [`Document`] is the file: what is tapped, edited and written. [`Lyrics`]
//! is what is shown: every line has a time (missing ones are spread
//! between their neighbours), and [`Lyrics::with_pauses`] adds the pauses.

/// A gap at least this long counts as no singing speed (ms).
const LONG_GAP: f64 = 10_000.0;
/// Singing speed if the lyrics do not tell it (ms per character).
const DEFAULT_SPEED: f64 = 80.0;

// ---------------------------------------------------------------------------
// one line of the file
// ---------------------------------------------------------------------------

/// `text` without the parts between `open` and `close`; the inner texts go
/// to `inner`. An `open` without a `close` stays.
fn cut(text: &str, open: char, close: char, mut inner: impl FnMut(&str)) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(a) = rest.find(open) {
        let Some(len) = rest[a + 1..].find(close) else { break };
        out.push_str(&rest[..a]);
        inner(&rest[a + 1..a + 1 + len]);
        rest = &rest[a + 1 + len + 1..];
    }
    out.push_str(rest);
    out
}

/// What a raw line shows.
#[derive(Clone, Debug, PartialEq)]
pub struct LineText {
    /// without chords and cues; the name of a pause ("" = automatic)
    pub text: String,
    pub cue: String,
    /// not a sung line but a pause
    pub pause: bool,
}

pub fn line_text(raw: &str) -> LineText {
    let body = raw.trim_start();
    let body = body.strip_prefix('>').unwrap_or(body);
    let mut cues: Vec<String> = Vec::new();
    let text = cut(&cut(body, '[', ']', |_| {}), '{', '}', |c| cues.push(c.trim().to_string()));
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let any = !cues.is_empty();
    cues.retain(|c| !c.is_empty());
    let cue = cues.join(" ");
    if any && text.is_empty() {
        LineText { text: cue, cue: String::new(), pause: true }
    } else {
        LineText { text, cue, pause: false }
    }
}

/// The chords of a raw line and where they belong: the character of
/// `line_text(raw).text` they stand above.
pub fn chords(raw: &str) -> Vec<(usize, String)> {
    let body = raw.trim_start();
    let mut rest = body.strip_prefix('>').unwrap_or(body);
    let mut out = Vec::new();
    // characters of the text so far; a space counts when a word follows
    let (mut len, mut space) = (0, false);
    while let Some(c) = rest.chars().next() {
        let close = match c {
            '[' => Some(']'),
            '{' => Some('}'),
            _ => None,
        };
        if let Some(end) = close.and_then(|close| rest.find(close)) {
            if c == '[' && !rest[1..end].trim().is_empty() {
                out.push((len + (space && len > 0) as usize, rest[1..end].trim().to_string()));
            }
            rest = &rest[end + 1..];
            continue;
        }
        if c.is_whitespace() {
            space = true;
        } else {
            len += 1 + (space && len > 0) as usize;
            space = false;
        }
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// The line asks for a blank line above it (`>`).
pub fn has_gap(raw: &str) -> bool {
    raw.trim_start().starts_with('>')
}

pub fn set_gap(raw: &str, on: bool) -> String {
    let body = raw.trim_start();
    let body = body.strip_prefix('>').unwrap_or(body).trim_start();
    if on { format!("> {}", body) } else { body.to_string() }
}

/// Set, replace or (empty) remove the cue of a line. Brackets in the cue
/// would break the file and are dropped.
pub fn set_cue(raw: &str, cue: &str) -> String {
    let body = cut(raw, '{', '}', |_| {});
    let body = body.trim();
    let cue: String = cue.chars().filter(|c| !"{}[]\r\n".contains(*c)).collect();
    let cue = cue.trim();
    if cue.is_empty() { body.to_string() } else { format!("{} {{{}}}", body, cue) }
}

/// "== Name ==" -> "Name".
fn heading(line: &str) -> Option<&str> {
    let inner = line.trim().strip_prefix("==")?.strip_suffix("==")?.trim();
    (!inner.is_empty()).then_some(inner)
}

enum Stamp<'a> {
    None,
    /// looks like a time but is none
    Broken,
    At(i64, &'a str),
}

/// The time in front of a line, "m:ss.mmm | text".
fn stamp(line: &str) -> Stamp<'_> {
    let Some((head, text)) = line.split_once('|') else { return Stamp::None };
    let head = head.trim();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    // a typing error like "0:2x.310" is meant as a time, too
    let begins_like_one = head.len() <= 12 && head.split_once(':').map(|(min, _)| digits(min.trim())).unwrap_or(false);
    if head.is_empty() || !begins_like_one && !head.chars().all(|c| c.is_ascii_digit() || "-.,:".contains(c)) {
        return Stamp::None;
    }
    let parse = || -> Option<i64> {
        let (min, sec) = head.split_once(':')?;
        let (whole, frac) = sec.split_once('.').unwrap_or((sec, "0"));
        if !digits(min) || !digits(whole) || !digits(frac) {
            return None;
        }
        // more than a day is no time of a song (and would overflow)
        let min: f64 = min.parse().ok().filter(|m| *m < 1440.0)?;
        let sec: f64 = sec.parse().ok().filter(|s| *s < 86_400.0)?;
        Some(((min * 60.0 + sec) * 1000.0).round() as i64)
    };
    match parse() {
        Some(ms) => Stamp::At(ms, text.trim()),
        None => Stamp::Broken,
    }
}

/// "m:ss.mmm"
pub fn fmt_time(ms: i64) -> String {
    let ms = ms.max(0);
    format!("{}:{:02}.{:03}", ms / 60_000, ms % 60_000 / 1000, ms % 1000)
}

// ---------------------------------------------------------------------------
// the file
// ---------------------------------------------------------------------------

/// What stands between the lines of the lyrics.
#[derive(Clone, Debug, PartialEq)]
pub enum Between {
    /// name of a part
    Heading(String),
    /// a comment or an unreadable line, kept as it is
    Verbatim(String),
}

/// One line of the lyrics (also a pause).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    /// ms from the start of the song; None = not tapped yet
    pub time: Option<i64>,
    /// as in the file, with chords and cues
    pub raw: String,
    pub before: Vec<Between>,
    /// headings switched off (`Tapper::toggle_gap`), to get them back;
    /// not written to the file
    pub hidden: Vec<String>,
}

impl Line {
    /// The headings right before the line: the last one is its part, the
    /// ones before are parts without lines (solo, bridge).
    pub fn headings(&self) -> Vec<&str> {
        self.before
            .iter()
            .filter_map(|b| match b {
                Between::Heading(h) => Some(h.as_str()),
                Between::Verbatim(_) => None,
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// looks like a time, but cannot be read
    BadTime,
    /// begins earlier than a line above it
    Order,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineError {
    /// 1-based line of the file
    pub line: usize,
    pub problem: Problem,
}

impl LineError {
    pub fn message(&self) -> String {
        match self.problem {
            Problem::BadTime => tr!("lyrics.err_time", n = self.line),
            Problem::Order => tr!("lyrics.err_order", n = self.line),
        }
    }
}

/// The content of a lyrics file, in the order of the file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    pub lines: Vec<Line>,
    /// what follows the last line
    pub tail: Vec<Between>,
}

impl Document {
    /// Read a file. Broken places are reported, the rest still counts: on
    /// stage lyrics with a gap are better than none.
    pub fn parse(text: &str) -> (Document, Vec<LineError>) {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut doc = Document::default();
        let mut errors = Vec::new();
        let mut before = Vec::new();
        let mut latest = i64::MIN;
        for (i, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.starts_with('#') {
                before.push(Between::Verbatim(trimmed.to_string()));
                continue;
            }
            if let Some(h) = heading(line) {
                before.push(Between::Heading(h.to_string()));
                continue;
            }
            let (time, raw) = match stamp(line) {
                Stamp::None => (None, trimmed),
                Stamp::Broken => {
                    errors.push(LineError { line: i + 1, problem: Problem::BadTime });
                    before.push(Between::Verbatim(trimmed.to_string()));
                    continue;
                }
                Stamp::At(ms, raw) => {
                    if ms < latest {
                        errors.push(LineError { line: i + 1, problem: Problem::Order });
                    }
                    latest = latest.max(ms);
                    (Some(ms), raw)
                }
            };
            doc.lines.push(Line { time, raw: raw.to_string(), before: std::mem::take(&mut before), hidden: Vec::new() });
        }
        doc.tail = before;
        (doc, errors)
    }

    /// The content of the file.
    pub fn write(&self) -> String {
        fn put(out: &mut String, items: &[Between]) {
            for b in items {
                match b {
                    Between::Heading(h) => {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        out.push_str(&format!("== {} ==\n", h));
                    }
                    Between::Verbatim(v) => {
                        out.push_str(v);
                        out.push('\n');
                    }
                }
            }
        }
        let mut out = String::new();
        for l in &self.lines {
            put(&mut out, &l.before);
            if let Some(t) = l.time {
                out.push_str(&fmt_time(t));
                out.push_str(" | ");
            }
            out.push_str(&l.raw);
            out.push('\n');
        }
        put(&mut out, &self.tail);
        out
    }

    /// Lines without a time.
    pub fn open_count(&self) -> usize {
        self.lines.iter().filter(|l| l.time.is_none()).count()
    }

    /// No line has a time yet.
    pub fn untapped(&self) -> bool {
        self.lines.iter().all(|l| l.time.is_none())
    }

    /// Name of the part line `i` belongs to.
    pub fn part(&self, i: usize) -> &str {
        self.lines.iter().take(i + 1).rev().find_map(|l| l.headings().last().copied()).unwrap_or("")
    }
}

// ---------------------------------------------------------------------------
// what is shown
// ---------------------------------------------------------------------------

/// A line or a pause with its time.
#[derive(Clone, Debug, PartialEq)]
pub struct ShowLine {
    /// ms from the start of the song
    pub start: f64,
    /// the sung text, or the name of the pause
    pub text: String,
    pub cue: String,
    /// see `chords`
    pub chords: Vec<(usize, String)>,
    pub pause: bool,
    /// a blank line above
    pub gap: bool,
    pub headings: Vec<String>,
    /// has no time in the file, `start` is spread
    pub estimated: bool,
}

/// The lyrics with times, sorted by time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lyrics {
    pub lines: Vec<ShowLine>,
}

/// Put the missing times evenly into the gaps: before the first time
/// counts 0, after the last one the length of the song.
fn spread(times: &[Option<i64>], length: f64) -> Vec<f64> {
    let mut out = Vec::with_capacity(times.len());
    let mut i = 0;
    while i < times.len() {
        if let Some(t) = times[i] {
            out.push(t as f64);
            i += 1;
            continue;
        }
        let n = times[i..].iter().take_while(|t| t.is_none()).count();
        let from = out.last().copied().unwrap_or(0.0);
        let to = match times.get(i + n) {
            Some(Some(t)) => *t as f64,
            _ => length.max(from),
        };
        out.extend((1..=n).map(|k| from + k as f64 * (to - from) / (n + 1) as f64));
        i += n;
    }
    out
}

/// The name of a pause from the parts without lines, e.g. "BRIDGE / SOLO".
fn pause_name<'a>(empty_parts: impl Iterator<Item = &'a String>) -> String {
    let mut names: Vec<String> = Vec::new();
    for p in empty_parts {
        let p = p.to_uppercase();
        if !names.contains(&p) {
            names.push(p);
        }
    }
    if names.is_empty() { tr!("lyrics.pause").to_string() } else { names.join(" / ") }
}

impl Lyrics {
    /// The lines of `doc` for a song of `length` ms, without the
    /// automatic pauses.
    pub fn new(doc: &Document, length: f64) -> Lyrics {
        let times: Vec<Option<i64>> = doc.lines.iter().map(|l| l.time).collect();
        let mut lines: Vec<ShowLine> = doc
            .lines
            .iter()
            .zip(spread(&times, length))
            .map(|(l, start)| {
                let t = line_text(&l.raw);
                let headings: Vec<String> = l.headings().into_iter().map(str::to_string).collect();
                ShowLine {
                    start,
                    text: t.text,
                    cue: t.cue,
                    chords: chords(&l.raw),
                    pause: t.pause,
                    gap: !headings.is_empty() || has_gap(&l.raw),
                    headings,
                    estimated: l.time.is_none(),
                }
            })
            .collect();
        lines.sort_by(|a, b| a.start.total_cmp(&b.start));
        Lyrics { lines }
    }

    /// The lyrics as the singer sees them: with intro, pauses (gaps of at
    /// least `pause_from` ms) and end. Empty without a single tapped time:
    /// guessed times for a whole song help nobody.
    pub fn with_pauses(&self, length: f64, pause_from: f64) -> Lyrics {
        let sung: Vec<&ShowLine> = self.lines.iter().filter(|l| !l.pause).collect();
        if sung.is_empty() || self.lines.iter().all(|l| l.estimated) {
            return Lyrics::default();
        }
        // Nothing tells when a line is over. It is estimated from its length
        // and the speed of the song, 20 % more so that a line turns grey
        // rather too late than too early.
        let chars = |l: &ShowLine| l.text.chars().count() as f64;
        let mut speeds: Vec<f64> = sung
            .windows(2)
            .filter(|w| w[1].start - w[0].start < LONG_GAP)
            .map(|w| (w[1].start - w[0].start) / chars(w[0]).max(1.0))
            .collect();
        speeds.sort_by(f64::total_cmp);
        let speed = speeds.get(speeds.len() / 2).copied().unwrap_or(DEFAULT_SPEED);
        let end = |l: &ShowLine| l.start + (chars(l) * speed * 1.2).clamp(1500.0, 8000.0);
        let pause = |start: f64, text: String| ShowLine {
            start,
            text,
            cue: String::new(),
            chords: Vec::new(),
            pause: true,
            gap: false,
            headings: Vec::new(),
            estimated: false,
        };
        // the parts without lines before `next`
        let empty_parts = |next: Option<&ShowLine>| -> Vec<String> {
            next.map(|n| n.headings[..n.headings.len().saturating_sub(1)].to_vec()).unwrap_or_default()
        };

        let mut out = Vec::with_capacity(self.lines.len() + 8);
        if self.lines[0].start > 0.0 && !self.lines[0].pause {
            out.push(pause(0.0, tr!("lyrics.intro").to_string()));
        }
        for (i, l) in self.lines.iter().enumerate() {
            let next = self.lines.get(i + 1);
            let mut l = l.clone();
            if l.pause {
                if l.text.is_empty() {
                    // a heading right before the pause names it, too
                    let mut parts = l.headings.clone();
                    parts.extend(empty_parts(next));
                    l.text = pause_name(parts.iter());
                }
                out.push(l);
                continue;
            }
            let over = end(&l);
            out.push(l);
            match next {
                None if length - over > 1000.0 => out.push(pause(over, tr!("lyrics.end").to_string())),
                Some(n) if !n.pause && n.start - over >= pause_from => {
                    out.push(pause(over, pause_name(empty_parts(next).iter())))
                }
                _ => {}
            }
        }
        out.sort_by(|a, b| a.start.total_cmp(&b.start));
        Lyrics { lines: out }
    }

    /// The running line (None before the first one) and the index of the
    /// first one to come. A line runs `lead` ms early: singers read ahead.
    pub fn at(&self, pos: f64, lead: f64) -> (Option<usize>, usize) {
        let next = self.lines.partition_point(|l| l.start <= pos + lead);
        (next.checked_sub(1), next)
    }

    /// Name of the part line `i` belongs to; a pause is its own part.
    pub fn part(&self, i: usize) -> &str {
        self.lines
            .iter()
            .take(i + 1)
            .rev()
            .find_map(|l| if l.pause { Some(l.text.as_str()) } else { l.headings.last().map(String::as_str) })
            .unwrap_or("")
    }

    /// Name and start of the first part that begins at line `i` or later.
    pub fn next_part(&self, i: usize) -> Option<(&str, f64)> {
        self.lines.iter().skip(i).find_map(|l| {
            let name = if l.pause { Some(l.text.as_str()) } else { l.headings.last().map(String::as_str) };
            name.map(|n| (n, l.start))
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const LENGTH: f64 = 28_000.0;
    const PAUSE: f64 = 6000.0;

    pub(crate) fn doc(text: &str) -> Document {
        let (d, errors) = Document::parse(text);
        assert_eq!(errors, []);
        d
    }

    fn read(text: &str) -> Lyrics {
        Lyrics::new(&doc(text), LENGTH)
    }

    fn texts(l: &Lyrics) -> Vec<&str> {
        l.lines.iter().map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn chords_stand_above_their_syllable() {
        let at = |raw: &str| chords(raw).into_iter().map(|(i, c)| format!("{}{}", i, c)).collect::<Vec<_>>().join(" ");
        assert_eq!(at("[Am]la lo[C]lo"), "0Am 5C");
        // before a word, right behind one, at the end, side by side
        assert_eq!(at(">  la  [Am]lo {STOP} [G]"), "3Am 6G");
        assert_eq!(at("la[Am] lo"), "2Am");
        assert_eq!(at("[Am] [F]"), "0Am 0F");
        // characters, not bytes; a bracket that never closes is text
        assert_eq!(at("\u{e4}\u{f6}[E]\u{fc} [x"), "2E");
        assert_eq!(line_text(">  la  [Am]lo {STOP} [G]").text, "la lo");
    }

    #[test]
    fn a_typing_error_in_a_time_is_an_error() {
        let bad = |t: &str| Document::parse(t).1.len();
        assert_eq!((bad("0:2x.310 | la"), bad("0:28 310 | la"), bad("0;28 | la")), (1, 1, 0));
        assert_eq!((bad("la: 1 | lo"), bad("la 0:28 | lo"), bad("0:28.310 | la")), (0, 0, 0));
    }

    #[test]
    fn times_parts_and_chords() {
        let text = "\u{feff}# comment\n== Intro ==\n==Verse==\n0:02 | Hallo [Am] Welt\n1:00.5 | b\n > c\n== Outro ==\n";
        let l = read(text);
        assert_eq!((l.lines[0].start, l.lines[0].text.as_str(), l.lines[0].gap), (2000.0, "Hallo Welt", true));
        assert_eq!(l.lines[0].headings, ["Intro", "Verse"]);
        assert_eq!((l.lines[1].start, l.lines[1].gap), (60_500.0, false));
        assert_eq!((l.lines[2].text.as_str(), l.lines[2].gap, l.lines[2].estimated), ("c", true, true));
        assert_eq!(doc(text).tail, [Between::Heading("Outro".into())]);
    }

    #[test]
    fn lines_without_a_time_are_spread() {
        let l = read("a\n0:04 | b\nc\n0:08 | d\ne\n");
        assert_eq!(l.lines.iter().map(|l| l.start).collect::<Vec<_>>(), [2000.0, 4000.0, 6000.0, 8000.0, 18_000.0]);
        let l = read("0:03 | a\nb\nc\n0:09 | d\n");
        assert_eq!(l.lines.iter().map(|l| l.start).collect::<Vec<_>>(), [3000.0, 5000.0, 7000.0, 9000.0]);
    }

    #[test]
    fn errors_are_reported_and_the_rest_counts() {
        let (d, errors) = Document::parse("0:06 | a\n0:05 | b\n1.250 | c\n0:07 | d\n0:06.5 | e\n");
        assert_eq!(
            errors,
            [
                LineError { line: 2, problem: Problem::Order },
                LineError { line: 3, problem: Problem::BadTime },
                LineError { line: 5, problem: Problem::Order },
            ]
        );
        assert_eq!(texts(&Lyrics::new(&d, LENGTH)), ["b", "a", "e", "d"]);
        assert!(errors[0].message().contains('2'));
        // the unreadable line is not lost
        assert!(d.write().contains("\n1.250 | c\n"));
        // a bar in the text is no time
        assert_eq!(texts(&read("left | right\n| x\n")), ["left | right", "| x"]);
    }

    /// The template takes the name of a pause from the light show if the
    /// lyrics have none; here it has to come from the lyrics.
    const SONG: &str = "== Verse ==\n0:02 | a\n0:06 | b\n== Solo ==\n== Chorus ==\n0:20 | c\n";

    #[test]
    fn pauses_are_found() {
        // 4000 ms per character, so a line lasts 4.8 s: 9.2 s are left
        // after b, 3.2 s after c
        let l = read(SONG).with_pauses(LENGTH, PAUSE);
        let got: Vec<(&str, f64, bool)> = l.lines.iter().map(|l| (l.text.as_str(), l.start, l.pause)).collect();
        assert_eq!(
            got,
            [
                (tr!("lyrics.intro"), 0.0, true),
                ("a", 2000.0, false),
                ("b", 6000.0, false),
                ("SOLO", 10_800.0, true),
                ("c", 20_000.0, false),
                (tr!("lyrics.end"), 24_800.0, true),
            ]
        );
        assert_eq!(l.at(10_700.0, 0.0), (Some(2), 3));
        assert_eq!(l.at(10_700.0, 300.0), (Some(3), 4));
        assert_eq!(l.at(-500.0, 0.0), (None, 0));
    }

    #[test]
    fn the_name_of_a_pause() {
        let name = |heads: &str| {
            let l = read(&SONG.replace("== Solo ==\n", heads)).with_pauses(LENGTH, PAUSE);
            l.lines[3].text.clone()
        };
        assert_eq!(name("== Bridge ==\n== Zwischenspiel ==\n== Bridge ==\n"), "BRIDGE / ZWISCHENSPIEL");
        assert_eq!(name(""), tr!("lyrics.pause"));
        // a pause of the file is named by the heading before it as well
        assert_eq!(name("== Solo ==\n0:09 | {}\n"), "SOLO");
    }

    #[test]
    fn parts_for_the_bar() {
        let l = read(SONG).with_pauses(LENGTH, PAUSE);
        let parts: Vec<&str> = (0..6).map(|i| l.part(i)).collect();
        assert_eq!(parts, [tr!("lyrics.intro"), "Verse", "Verse", "SOLO", "Chorus", tr!("lyrics.end")]);
        assert_eq!(l.next_part(2), Some(("SOLO", 10_800.0)));
        assert_eq!(l.next_part(4), Some(("Chorus", 20_000.0)));
        assert_eq!(l.next_part(6), None);
    }

    #[test]
    fn a_short_gap_is_no_pause() {
        let l = read("0:02 | a\n0:06 | b\n0:11 | c").with_pauses(LENGTH, PAUSE);
        assert_eq!(texts(&l), [tr!("lyrics.intro"), "a", "b", "c", tr!("lyrics.end")]);
    }

    #[test]
    fn own_pauses_and_cues() {
        let l = read("0:02 | [Am]a b {STOP} {now}\n0:06 | {}\n0:12 | {Solo Kim}\n0:20 | c");
        let got: Vec<(&str, &str, bool)> = l.lines.iter().map(|l| (l.text.as_str(), l.cue.as_str(), l.pause)).collect();
        assert_eq!(got, [("a b", "STOP now", false), ("", "", true), ("Solo Kim", "", true), ("c", "", false)]);
        let shown = l.with_pauses(LENGTH, PAUSE);
        let pauses: Vec<&str> = shown.lines.iter().filter(|l| l.pause).map(|l| l.text.as_str()).collect();
        assert_eq!(pauses, [tr!("lyrics.intro"), tr!("lyrics.pause"), "Solo Kim", tr!("lyrics.end")]);
    }

    #[test]
    fn untapped_lyrics_are_not_shown() {
        assert!(read("== Verse ==\na\nb\n").with_pauses(LENGTH, PAUSE).lines.is_empty());
        assert!(doc("# only\n== Verse ==\n").lines.is_empty());
    }

    #[test]
    fn cues_and_gaps_are_set_in_the_raw_line() {
        assert_eq!(set_cue("[C]a {x}", "ST{OP}"), "[C]a {STOP}");
        assert_eq!(set_cue("> [C]a {x}", " "), "> [C]a");
        assert_eq!(set_gap("a {x}", true), "> a {x}");
        assert_eq!(set_gap(">  a", false), "a");
        // an open bracket is text
        assert_eq!(line_text("a [b {c").text, "a [b {c");
    }

    #[test]
    fn reading_and_writing_keeps_everything() {
        let text = "# Titel\n\n== Intro ==\n\n== Verse ==\n0:03.000 | [Am]a {x}\n# mitten drin\n> b\n\n== Chorus ==\n61:00.400 | c\n\n== Outro ==\n# Ende\n";
        let d = doc(text);
        assert_eq!(d.write(), text);
        // blank lines and the spelling of the times are normalised
        let again = doc("# Titel\n== Intro ==\n==  Verse==\n\n\n0:3 |[Am]a {x}\r\n# mitten drin\n> b\n== Chorus ==\n61:0.4| c\n== Outro ==\n# Ende");
        assert_eq!(again.write(), text);
        assert_eq!(fmt_time(-5), "0:00.000");
        assert_eq!((d.open_count(), d.untapped(), d.part(1)), (1, false, "Verse"));
    }

    /// Reads the lyrics of a real folder (LP16_TEST_LYRICS): reading,
    /// writing and reading again gives the same. Prints numbers only.
    #[test]
    #[ignore]
    fn real_files_survive_a_round_trip() {
        let dir = std::env::var("LP16_TEST_LYRICS").expect("LP16_TEST_LYRICS is not set");
        let mut files = 0;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().extension().map(|x| x != "txt" && x != "songtext").unwrap_or(true) {
                continue;
            }
            let text = std::fs::read_to_string(e.path()).unwrap();
            let (d, errors) = Document::parse(&text);
            assert_eq!(errors, [], "{}", e.path().display());
            assert_eq!(Document::parse(&d.write()).0, d);
            let squeeze = |t: &str| t.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect::<Vec<_>>();
            assert_eq!(squeeze(&d.write()), squeeze(text.trim_start_matches('\u{feff}')), "{}", e.path().display());
            println!("{}: {} lines, {} open", e.path().display(), d.lines.len(), d.open_count());
            files += 1;
        }
        println!("{} files", files);
        assert!(files > 0);
    }
}
