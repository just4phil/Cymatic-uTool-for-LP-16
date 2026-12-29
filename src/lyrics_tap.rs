//! Tapping the lyrics: every press gives the next line its time. No window
//! and no sound; the positions (ms from the start of the song) come from
//! the caller.
//!
//! The white line is always the one that is being sung, never the next one.
//! Before the first press everything is grey.

use crate::lyrics::{has_gap, line_text, set_cue, set_gap, Between, Document, Line};

/// Steps that can be taken back.
const MAX_UNDO: usize = 200;

#[derive(Clone, Debug, Default)]
pub struct Tapper {
    doc: Document,
    /// the line that is tapped next (only counts while tapping)
    next: usize,
    tapping: bool,
    undo: Vec<Document>,
    redo: Vec<Document>,
    /// counts every change of the document
    revision: u64,
}

impl Tapper {
    pub fn new(doc: Document) -> Tapper {
        Tapper { doc, ..Default::default() }
    }

    pub fn doc(&self) -> &Document {
        &self.doc
    }

    pub fn tapping(&self) -> bool {
        self.tapping
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn open_count(&self) -> usize {
        self.doc.open_count()
    }

    /// While tapping: every line has been tapped.
    pub fn done(&self) -> bool {
        self.next >= self.doc.lines.len()
    }

    /// Remember the document before a change.
    fn change(&mut self) {
        if self.undo.len() == MAX_UNDO {
            self.undo.remove(0);
        }
        self.undo.push(self.doc.clone());
        self.redo.clear();
        self.revision += 1;
    }

    /// The line after the last one that has begun at `pos`. Open lines
    /// further up do not count, or a place late in the song could not be
    /// tapped while something is open before it.
    fn after(&self, pos: i64) -> usize {
        self.doc.lines.iter().rposition(|l| l.time.map(|t| t <= pos).unwrap_or(false)).map(|i| i + 1).unwrap_or(0)
    }

    /// The white line, None = none yet: in both modes the one that began
    /// last.
    pub fn current(&self, pos: i64) -> Option<usize> {
        if self.tapping { self.next } else { self.after(pos) }.checked_sub(1)
    }

    /// Between tapping and listening.
    pub fn toggle_mode(&mut self, pos: i64) {
        if self.tapping {
            let tidy = self.tidy();
            if tidy != self.doc {
                self.change();
                self.doc = tidy;
            }
        } else {
            self.next = self.after(pos);
        }
        self.tapping = !self.tapping;
    }

    /// The document as it is saved: old times further on that no longer
    /// come after the last tapped one are open.
    pub fn tidy(&self) -> Document {
        let mut doc = self.doc.clone();
        if let (true, Some(last)) = (self.tapping, self.next.checked_sub(1)) {
            if let Some(last) = doc.lines[last].time {
                for l in doc.lines[self.next..].iter_mut() {
                    l.time = l.time.filter(|t| *t > last);
                }
            }
        }
        doc
    }

    /// The next line begins at `pos`. False if there is none.
    pub fn tap(&mut self, pos: i64) -> bool {
        if !self.tapping || self.done() {
            return false;
        }
        self.change();
        // never before the line above
        let above = self.doc.lines[..self.next].iter().rev().find_map(|l| l.time).unwrap_or(0);
        self.doc.lines[self.next].time = Some(pos.max(above));
        self.next += 1;
        true
    }

    /// The next line is not sung: remove it. Its headings go to the line
    /// after it.
    pub fn delete_next(&mut self) {
        if !self.tapping || self.done() {
            return;
        }
        self.change();
        let gone = self.doc.lines.remove(self.next);
        let after = match self.doc.lines.get_mut(self.next) {
            Some(l) => &mut l.before,
            None => &mut self.doc.tail,
        };
        after.splice(0..0, gone.before);
    }

    /// The singing ends at `pos`: a pause begins after the white line. If a
    /// pause made this way runs already, it begins now instead.
    pub fn pause(&mut self, pos: i64) {
        self.change();
        let current = self.current(pos);
        if let Some(l) = current.map(|i| &mut self.doc.lines[i]).filter(|l| l.raw == "{}") {
            l.time = Some(pos);
            return;
        }
        let at = current.map(|i| i + 1).unwrap_or(0);
        self.doc.lines.insert(at, Line { time: Some(pos), raw: "{}".into(), ..Default::default() });
        if self.tapping {
            self.next += 1;
        }
    }

    /// The cue of line `i`; None for a pause (it cannot have one).
    pub fn cue(&self, i: usize) -> Option<String> {
        self.doc.lines.get(i).map(|l| line_text(&l.raw)).filter(|t| !t.pause).map(|t| t.cue)
    }

    pub fn set_cue(&mut self, i: usize, cue: &str) {
        let Some(raw) = self.doc.lines.get(i).map(|l| set_cue(&l.raw, cue)) else { return };
        if raw != self.doc.lines[i].raw {
            self.change();
            self.doc.lines[i].raw = raw;
        }
    }

    /// The blank line after the white line on or off. If a part begins
    /// there, its headings are taken away, and come back the next time.
    pub fn toggle_gap(&mut self, pos: i64) {
        let Some(i) = self.current(pos).map(|i| i + 1).filter(|i| *i < self.doc.lines.len()) else { return };
        self.change();
        let l = &mut self.doc.lines[i];
        if !l.headings().is_empty() {
            l.hidden = l.headings().into_iter().map(str::to_string).collect();
            l.before.retain(|b| matches!(b, Between::Verbatim(_)));
        } else if !l.hidden.is_empty() {
            l.before.extend(std::mem::take(&mut l.hidden).into_iter().map(Between::Heading));
        } else {
            l.raw = set_gap(&l.raw, !has_gap(&l.raw));
        }
    }

    /// The playback jumps to `pos`. While tapping, the lines from there to
    /// the current one are open again; later ones keep their times.
    pub fn jump(&mut self, pos: i64) {
        if !self.tapping {
            return;
        }
        let mut to = self.next;
        while to > 0 && self.doc.lines[to - 1].time.map(|t| t >= pos).unwrap_or(true) {
            to -= 1;
        }
        if self.doc.lines[to..self.next].iter().any(|l| l.time.is_some()) {
            self.change();
            for l in self.doc.lines[to..self.next].iter_mut() {
                l.time = None;
            }
        }
        // forward: on with the line after the one that has begun there
        self.next = if to == self.next { to.max(self.after(pos)) } else { to };
    }

    /// Replace the whole text (one step to take back).
    pub fn replace(&mut self, doc: Document, pos: i64) {
        self.change();
        self.doc = doc;
        self.next = self.after(pos);
    }

    /// Replace the whole text as part of the change before (writing on in
    /// the editor is one step to take back, not one per letter).
    pub fn amend(&mut self, doc: Document, pos: i64) {
        self.doc = doc;
        self.restored(pos);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Take the last change back; `pos`: where the song is now.
    pub fn undo(&mut self, pos: i64) {
        if let Some(doc) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.doc, doc));
            self.restored(pos);
        }
    }

    pub fn redo(&mut self, pos: i64) {
        if let Some(doc) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.doc, doc));
            self.restored(pos);
        }
    }

    fn restored(&mut self, pos: i64) {
        self.next = self.after(pos);
        self.revision += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::tests::doc;

    fn tapper(text: &str) -> Tapper {
        Tapper::new(doc(text))
    }

    fn times(t: &Tapper) -> Vec<Option<i64>> {
        t.doc().lines.iter().map(|l| l.time).collect()
    }

    fn raws(t: &Tapper) -> Vec<&str> {
        t.doc().lines.iter().map(|l| l.raw.as_str()).collect()
    }

    #[test]
    fn tap_save_load() {
        let mut t = tapper("== Intro ==\n== Verse ==\n[Am]a\nb\n== Chorus ==\nc\nd\n== Outro ==\n");
        t.toggle_mode(0);
        for p in [3000, 4500, 60_400] {
            assert!(t.tap(p));
        }
        let text = t.tidy().write();
        assert_eq!(
            text,
            "== Intro ==\n\n== Verse ==\n0:03.000 | [Am]a\n0:04.500 | b\n\n== Chorus ==\n1:00.400 | c\nd\n\n== Outro ==\n"
        );
        assert_eq!(&doc(&text), t.doc());
    }

    #[test]
    fn going_back_opens_the_lines_again() {
        let mut t = tapper("a\nb\nc\n0:20 | d\n");
        t.toggle_mode(0);
        for p in [2500, 4000, 6000] {
            t.tap(p);
        }
        t.jump(3000);
        assert_eq!(times(&t), [Some(2500), None, None, Some(20_000)]);
        assert_eq!(t.current(3000), Some(0));
        t.tap(3500);
        assert_eq!(times(&t)[1], Some(3500));
    }

    #[test]
    fn white_is_always_the_running_line() {
        let mut t = tapper("a\nb\n");
        t.toggle_mode(0);
        assert_eq!(t.current(2000), None); // all grey before the first tap
        t.tap(2500);
        assert_eq!(t.current(2500), Some(0));
        t.tap(4000);
        assert!(t.done() && !t.tap(5000));
        t.toggle_mode(5000);
        let white: Vec<_> = [2400, 2500, 3999, 4000].map(|p| t.current(p)).to_vec();
        assert_eq!(white, [None, Some(0), Some(0), Some(1)]);
    }

    #[test]
    fn mending_a_place() {
        let mut t = tapper("0:02 | a\n0:04 | b\n0:06 | c\n0:08 | d\n");
        t.jump(3000); // changes nothing while listening
        assert_eq!(t.revision(), 0);
        t.toggle_mode(3000);
        t.tap(6500); // b, after the old time of c, which is void now
        // saved in the middle of it, the file is in order already
        assert_eq!(crate::lyrics::Document::parse(&t.tidy().write()).1, []);
        t.toggle_mode(6600);
        assert_eq!(times(&t), [Some(2000), Some(6500), None, Some(8000)]);
    }

    #[test]
    fn a_line_late_in_the_song_while_earlier_ones_are_open() {
        let mut t = tapper("0:02 | a\nb\n0:06 | c\nd\n0:12 | e\n");
        t.toggle_mode(7000);
        t.tap(8000);
        t.toggle_mode(8100);
        assert_eq!(times(&t), [Some(2000), None, Some(6000), Some(8000), Some(12_000)]);
    }

    #[test]
    fn pause_and_cue_while_tapping() {
        let mut t = tapper("[C]a\nb\n");
        t.toggle_mode(0);
        t.tap(2500);
        t.pause(4000);
        t.pause(4500); // again: the same pause begins later
        t.tap(9000);
        t.set_cue(0, "ST{OP}");
        assert_eq!(raws(&t), ["[C]a {STOP}", "{}", "b"]);
        assert_eq!(times(&t), [Some(2500), Some(4500), Some(9000)]);
        assert_eq!(&doc(&t.tidy().write()), t.doc());
        assert_eq!((t.cue(0).as_deref(), t.cue(1)), (Some("STOP"), None));
        t.set_cue(0, "");
        assert_eq!(raws(&t)[0], "[C]a");
    }

    #[test]
    fn switching_the_blank_line() {
        let mut t = tapper("0:02 | a\n# note\n== Chorus ==\n0:04 | [C]b {STOP}\n0:06 | c\n");
        t.toggle_gap(2000);
        assert!(t.doc().lines[1].headings().is_empty());
        assert!(t.tidy().write().contains("# note\n0:04"));
        t.toggle_gap(2000);
        assert_eq!(t.doc().lines[1].headings(), ["Chorus"]);
        t.toggle_gap(4000);
        assert_eq!(raws(&t)[2], "> c");
        t.toggle_gap(4000);
        assert_eq!(raws(&t)[2], "c");
        let before = t.revision();
        t.toggle_gap(9000); // after the last line: nothing to do
        assert_eq!(t.revision(), before);
    }

    #[test]
    fn deleting_lines() {
        let mut t = tapper("== Verse ==\na\nb\n== Chorus ==\nc\n");
        t.delete_next(); // no effect while listening
        t.toggle_mode(0);
        t.delete_next();
        assert_eq!((raws(&t), t.doc().lines[0].headings()), (vec!["b", "c"], vec!["Verse"]));
        t.tap(100);
        t.delete_next();
        assert!(!t.tap(200));
        assert_eq!(t.doc().write(), "== Verse ==\n0:00.100 | b\n\n== Chorus ==\n");
    }

    #[test]
    fn undo_and_redo_over_both_modes() {
        let mut t = tapper("a\nb\nc\n");
        let start = t.doc().clone();
        t.toggle_mode(0);
        t.tap(1000);
        t.tap(2000);
        t.undo(2500);
        // the second line is the next one again
        assert_eq!((times(&t), t.current(2500)), (vec![Some(1000), None, None], Some(0)));
        t.tap(2600);
        assert!(!t.can_redo());
        t.jump(500);
        assert_eq!(t.open_count(), 3);
        t.undo(500);
        assert_eq!(times(&t), [Some(1000), Some(2600), None]);
        t.redo(500);
        assert_eq!(t.open_count(), 3);
        t.undo(500);
        t.toggle_mode(3000);
        t.set_cue(0, "x");
        for _ in 0..3 {
            t.undo(3000);
        }
        assert_eq!((t.doc(), t.can_undo()), (&start, false));
        // many steps are kept
        t.toggle_mode(0);
        for i in 0..60 {
            t.set_cue(0, &i.to_string());
        }
        for _ in 0..60 {
            t.undo(0);
        }
        assert_eq!(t.doc(), &start);
    }

    #[test]
    fn a_tap_is_never_before_the_line_above() {
        let mut t = tapper("a\nb\n");
        t.toggle_mode(0);
        t.tap(1000);
        t.tap(990);
        assert_eq!(times(&t), [Some(1000), Some(1000)]);
    }

    #[test]
    fn a_jump_forward_goes_on_after_the_line_there() {
        let mut t = tapper("a\n0:02 | b\n0:06 | c\nd\n");
        t.toggle_mode(0);
        t.jump(7000);
        assert_eq!((t.current(7000), t.revision()), (Some(2), 0));
        t.jump(6500); // between c and here nothing was tapped
        t.tap(8000);
        assert_eq!(times(&t), [None, Some(2000), Some(6000), Some(8000)]);
    }
}
