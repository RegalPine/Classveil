//! The editor's text selection, as data (JRX-TECH-013 §2.3).
//!
//! gpui 0.2.2 ships no selectable text: `SelectableText` is a Zed `ui`-crate
//! component that the published crate does not carry, so a `StyledText` row is
//! ink and nothing else. The source pane therefore owns its selection, and this
//! module is that ownership with no window in it — an anchor and a focus, each a
//! `(line, column)` pair, plus the questions the render surface asks them: which
//! rows get a band, and what text ⌘C puts on the clipboard.
//!
//! `column` counts **utf-8 bytes**, the same unit [`crate::highlight`] spans,
//! `TextRun::len` and `SourceText::ranges` are written in, so a band never splits
//! a character and no index conversion happens while a row paints (§9.3: the
//! highlight says exactly the bytes the copy will hand over, because both read
//! the same two numbers).
//!
//! The line is 0-based, matching the row index the virtualised list renders by;
//! the 1-based spelling a locate or a diagnostic uses stays in `app`, where that
//! convention already lives.

use std::ops::Range;

/// One end of a selection: a line, and a byte column inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor {
    /// The line, 0-based.
    pub line: usize,
    /// The byte offset from the start of that line's text, terminator excluded.
    pub column: usize,
}

impl Anchor {
    #[must_use]
    pub fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

/// A selection: where the drag started and where it stands.
///
/// Kept as two points rather than as a start and an end, because that is how a
/// drag behaves: the anchor stays under the finger that pressed, the focus runs
/// ahead, and reading them in document order is a query, not a mutation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    /// The end the press planted.
    pub anchor: Anchor,
    /// The end the pointer is at now.
    pub focus: Anchor,
}

impl Selection {
    /// A collapsed selection — a caret, which highlights nothing.
    #[must_use]
    pub fn caret(line: usize, column: usize) -> Self {
        let at = Anchor::new(line, column);
        Self {
            anchor: at,
            focus: at,
        }
    }

    #[must_use]
    pub fn between(anchor: Anchor, focus: Anchor) -> Self {
        Self { anchor, focus }
    }

    /// A selection covering one whole line's text.
    #[must_use]
    pub fn line(line: usize, text_len: usize) -> Self {
        Self::between(Anchor::new(line, 0), Anchor::new(line, text_len))
    }

    /// Whether the two ends are the same point.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.anchor == self.focus
    }

    /// The earlier end, in document order.
    #[must_use]
    pub fn start(&self) -> Anchor {
        if self.anchor.line <= self.focus.line && self.earlier_column() {
            self.anchor
        } else {
            self.focus
        }
    }

    /// The later end, in document order.
    #[must_use]
    pub fn end(&self) -> Anchor {
        if self.start() == self.anchor {
            self.focus
        } else {
            self.anchor
        }
    }

    /// The lines the band has to touch, as a 0-based range. A caret touches none,
    /// so nothing is painted for a click that selected nothing (§12.2).
    #[must_use]
    pub fn lines(&self) -> Range<usize> {
        if self.is_empty() {
            return 0..0;
        }
        self.start().line..self.end().line + 1
    }

    /// The bytes of line `line` (0-based, `text_len` long) that are selected, or
    /// `None` where the row paints no band.
    ///
    /// Columns are clamped to the line's own length: a selection made before the
    /// text changed describes a place that no longer exists, and slicing there
    /// would panic rather than show a shorter highlight (§9.3).
    #[must_use]
    pub fn range_on_line(&self, line: usize, text_len: usize) -> Option<Range<usize>> {
        if self.is_empty() {
            return None;
        }
        let (start, end) = (self.start(), self.end());
        if line < start.line || line > end.line {
            return None;
        }
        let from = if line == start.line {
            start.column.min(text_len)
        } else {
            0
        };
        let to = if line == end.line {
            end.column.min(text_len)
        } else {
            text_len
        };
        (from < to).then_some(from..to)
    }

    /// The selected text, given the text of every line the selection touches, in
    /// document order starting at [`Selection::start`]'s line.
    ///
    /// Lines come in as data rather than through a getter because a closure that
    /// borrows the document cannot be written in this position without a
    /// higher-ranked bound the caller cannot satisfy.
    ///
    /// Line terminators are re-joined as `\n`: every row break the selection
    /// crosses contributes exactly one, whether or not the row has text on its
    /// selected side, which is what makes a copy of a blank line still two lines.
    #[must_use]
    pub fn text(&self, lines: &[&str]) -> String {
        if self.is_empty() {
            return String::new();
        }
        let (start, end) = (self.start(), self.end());
        let mut out = String::new();
        for (index, text) in lines.iter().enumerate() {
            let line = start.line + index;
            if line > end.line {
                break;
            }
            let from = if line == start.line {
                start.column.min(text.len())
            } else {
                0
            };
            let to = if line == end.line {
                end.column.min(text.len())
            } else {
                text.len()
            };
            if line > start.line {
                out.push('\n');
            }
            if from < to {
                out.push_str(&text[from..to]);
            }
        }
        out
    }

    /// The selection a double-click makes on line `line`: the identifier under
    /// the pointer, or the single character there when it is punctuation.
    ///
    /// Identifier characters are Java's — letters, digits, `_` and `$` — so a
    /// click inside `getCount` and one inside `1_000` both select a word, while a
    /// click on `(` selects the bracket and a click on empty space selects
    /// nothing (an invented word would be a highlight the text does not have).
    #[must_use]
    pub fn word(line: usize, text: &str, column: usize) -> Self {
        // A pointer position arrives in pixels, not in characters, so it can land
        // inside a multi-byte character; walking back to its first byte keeps every
        // slice below on a boundary.
        let mut column = column.min(text.len());
        while column > 0 && !text.is_char_boundary(column) {
            column -= 1;
        }
        let left = column.checked_sub(1).and_then(|_| {
            let c = text[..column].chars().next_back()?;
            is_ident(c).then_some(column - c.len_utf8())
        });
        let right = text[column..]
            .chars()
            .next()
            .filter(|c| is_ident(*c))
            .map(|_| column);
        let hit = match (left, right) {
            // The pointer sits inside a word, or on its last character.
            (Some(at), _) | (None, Some(at)) => at,
            (None, None) => {
                // No identifier here. A punctuation character still gets picked as
                // word-sized a unit as VS Code would take, and empty space does not.
                let at = column.min(text.len());
                return match text[at..].chars().next() {
                    Some(c) => {
                        Self::between(Anchor::new(line, at), Anchor::new(line, at + c.len_utf8()))
                    }
                    None if at > 0 => {
                        let c = text[..at].chars().next_back().unwrap_or(' ');
                        Self::between(Anchor::new(line, at - c.len_utf8()), Anchor::new(line, at))
                    }
                    None => Self::caret(line, 0),
                };
            }
        };
        let from = text[..hit]
            .char_indices()
            .rfind(|(_, c)| !is_ident(*c))
            .map_or(0, |(at, c)| at + c.len_utf8());
        let to = text[hit..]
            .char_indices()
            .find(|(_, c)| !is_ident(*c))
            .map_or(text.len(), |(offset, _)| hit + offset);
        Self::between(Anchor::new(line, from), Anchor::new(line, to))
    }

    /// Whether the two ends order the way `start` claims, comparing columns only
    /// once the lines are equal — spelled out because `Anchor`'s derived `Ord`
    /// would need both fields to be ordered anyway.
    fn earlier_column(&self) -> bool {
        self.anchor.line != self.focus.line || self.anchor.column <= self.focus.column
    }
}

/// Whether a character continues a Java identifier.
fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: [&str; 4] = ["int a = 1;", "return a;", "", "a"];

    /// The whole fixture, in document order — what a caller would hand to
    /// [`Selection::text`] for a selection that starts on row 0.
    const LINES: &[&str] = &TEXT;

    #[test]
    fn a_caret_highlights_nothing() {
        let at = Selection::caret(2, 4);
        assert!(at.is_empty());
        assert_eq!(at.lines(), 0..0);
        assert_eq!(at.range_on_line(2, 7), None);
        assert_eq!(at.text(LINES), "");
    }

    #[test]
    fn the_ends_are_read_in_document_order_not_in_press_order() {
        // A drag upwards is the same selection as the drag downwards.
        let down = Selection::between(Anchor::new(0, 4), Anchor::new(2, 3));
        let up = Selection::between(Anchor::new(2, 3), Anchor::new(0, 4));
        assert_eq!(down.start(), up.start());
        assert_eq!(down.end(), up.end());
        assert_eq!(down.lines(), 0..3);
        assert_eq!(down.text(LINES), up.text(LINES));
    }

    #[test]
    fn a_band_covers_the_tail_the_middle_and_the_head() {
        let sel = Selection::between(Anchor::new(0, 4), Anchor::new(3, 1));
        assert_eq!(sel.range_on_line(0, 10), Some(4..10));
        assert_eq!(sel.range_on_line(1, 9), Some(0..9));
        assert_eq!(
            sel.range_on_line(2, 0),
            None,
            "an empty line paints nothing"
        );
        assert_eq!(sel.range_on_line(3, 1), Some(0..1));
        assert_eq!(sel.range_on_line(4, 1), None, "past the selection");
        assert_eq!(sel.text(LINES), "a = 1;\nreturn a;\n\na");
    }

    #[test]
    fn a_focus_at_a_rows_start_still_carries_the_break_before_it() {
        // The band stops at the row's start — none of row 1 is highlighted — while
        // the copy keeps the line break the drag crossed, which is what VS Code
        // hands over for a selection that ends on the next row's first column.
        let sel = Selection::between(Anchor::new(0, 8), Anchor::new(1, 0));
        assert_eq!(sel.range_on_line(1, 9), None);
        assert_eq!(sel.text(LINES), "1;\n");
        let sel = Selection::between(Anchor::new(0, 4), Anchor::new(1, 0));
        assert_eq!(sel.text(LINES), "a = 1;\n");
    }

    #[test]
    fn stale_columns_are_clamped_instead_of_panicking() {
        // The text was reloaded shorter than the selection the drag left behind.
        let sel = Selection::between(Anchor::new(0, 40), Anchor::new(1, 90));
        assert_eq!(sel.range_on_line(0, 10), None);
        assert_eq!(sel.range_on_line(1, 9), Some(0..9));
        // Row 0's tail is empty, but the break after it is still inside the
        // selection, so the copy keeps it rather than inventing a shorter span.
        assert_eq!(sel.text(LINES), "\nreturn a;");
    }

    #[test]
    fn a_double_click_takes_the_identifier_it_lands_in() {
        let line = "int a = f();";
        // Anywhere inside, on the first character, and just past the last one.
        for column in [0, 2, 3] {
            assert_eq!(
                Selection::word(0, line, column),
                Selection::between(Anchor::new(0, 0), Anchor::new(0, 3)),
                "column {column} is on `int`"
            );
        }
        assert_eq!(
            Selection::word(0, line, 4),
            Selection::between(Anchor::new(0, 4), Anchor::new(0, 5)),
            "the single-letter local"
        );
        // A click right after a call's name still takes the name, not the bracket.
        assert_eq!(
            Selection::word(0, line, 9),
            Selection::between(Anchor::new(0, 8), Anchor::new(0, 9))
        );
        // Punctuation with no word on either side is taken as itself.
        assert_eq!(
            Selection::word(0, line, 10),
            Selection::between(Anchor::new(0, 10), Anchor::new(0, 11))
        );
        assert_eq!(
            Selection::word(0, "a b", 1),
            Selection::between(Anchor::new(0, 0), Anchor::new(0, 1)),
            "a click just past a word takes the word, as VS Code does"
        );
        assert_eq!(
            Selection::word(0, "ab", 2),
            Selection::between(Anchor::new(0, 0), Anchor::new(0, 2))
        );
        assert_eq!(Selection::word(0, "", 0), Selection::caret(0, 0));
    }

    #[test]
    fn identifiers_include_the_dollar_and_non_ascii_letters() {
        assert_eq!(
            Selection::word(0, "String $naïve = s;", 9),
            Selection::between(Anchor::new(0, 7), Anchor::new(0, 14))
        );
        assert_eq!(
            Selection::word(0, "String $naïve = s;", 16),
            Selection::between(Anchor::new(0, 16), Anchor::new(0, 17))
        );
    }

    #[test]
    fn a_selection_band_only_ever_starts_and_ends_on_a_character() {
        // `TextRun` lengths and `&str` ranges both count bytes, and a split in the
        // middle of one would panic inside gpui's highlight assert.
        let line = "// 注释 with CJK";
        for column in 0..=line.len() {
            let sel = Selection::word(0, line, column);
            let (start, end) = (sel.start(), sel.end());
            assert!(
                line.is_char_boundary(start.column) && line.is_char_boundary(end.column),
                "column {column} produced a cut inside a character"
            );
            // Reading the band is the part that slices, so the range it reports
            // has to be a pair of boundaries too.
            if let Some(range) = sel.range_on_line(0, line.len()) {
                assert!(
                    line.is_char_boundary(range.start) && line.is_char_boundary(range.end),
                    "column {column} produced an unusable band"
                );
            }
        }
    }

    #[test]
    fn a_whole_line_is_the_line_without_its_terminator() {
        let sel = Selection::line(1, TEXT[1].len());
        assert_eq!(sel.lines(), 1..2);
        assert_eq!(sel.text(&LINES[1..]), "return a;");
    }
}
