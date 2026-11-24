//! Lightweight pure-function Java lexical colorizer (M6-WF-02).
//!
//! Line-oriented on purpose: the Source Viewer renders one line at a time
//! inside a paged window, and a per-line pure function with an explicit
//! carry-over [`LineState`] is exactly what that needs — no incremental
//! parser state hidden in the UI, full unit-testability, zero new
//! dependencies (locked M6 decision; TECH-013 §12.3 source display).
//!
//! It is a *colorizer*, not a parser: spans never change the text, and an
//! unrecognized token simply renders as normal text.

/// What a span of source text represents, presentation-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// Language keyword (`public`, `return`, …).
    Keyword,
    /// Type-ish word: starts with an uppercase letter (class/interface names).
    Type,
    /// `@Annotation`.
    Annotation,
    /// String literal (including quotes).
    String,
    /// Char literal (including quotes).
    Char,
    /// Numeric literal.
    Number,
    /// Line or block comment (including markers).
    Comment,
    /// Ordinary identifier or punctuation.
    Normal,
}

/// One styled run of text within a single line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// Exact source text of the run (never rewritten).
    pub text: String,
    /// Presentation class.
    pub kind: TokenKind,
}

/// Carry-over lexer state between lines (only block comments span lines).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LineState {
    /// Inside an unterminated `/* …` block comment.
    pub in_block_comment: bool,
}

const KEYWORDS: &[&str] = &[
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "package",
    "private",
    "protected",
    "public",
    "record",
    "return",
    "sealed",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "try",
    "var",
    "virtual",
    "void",
    "volatile",
    "while",
    "yield",
    "true",
    "false",
    "null",
    "non-sealed",
    "permits",
];

/// Colorizes one source line, updating `state` for the next line.
///
/// Concatenating every span's `text` reproduces the input line exactly.
#[must_use]
pub fn highlight_line(line: &str, state: &mut LineState) -> Vec<Span> {
    let chars: Vec<char> = line.chars().collect();
    let mut spans = Vec::new();
    let mut i = 0;
    let mut plain_start = 0; // unclassified run

    while i < chars.len() {
        if state.in_block_comment {
            // One contiguous Comment span up to `*/` (inclusive) or the line
            // end, so a single-line `/*x*/` never splits or duplicates.
            let (end, closed) = find_block_comment_end(&chars, i);
            if closed {
                let stop = (end + 2).min(chars.len());
                push(&mut spans, &chars, i, stop, TokenKind::Comment);
                i = stop;
                plain_start = stop;
                state.in_block_comment = false;
            } else {
                push(&mut spans, &chars, i, end, TokenKind::Comment);
                i = end;
                plain_start = end;
            }
            continue;
        }
        let c = chars[i];
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            flush(&mut spans, &chars, plain_start, i, TokenKind::Normal);
            push(&mut spans, &chars, i, chars.len(), TokenKind::Comment);
            i = chars.len();
            plain_start = i;
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            flush(&mut spans, &chars, plain_start, i, TokenKind::Normal);
            // Leave `i` on the `/*` — the block-comment state consumes it (and
            // everything up to `*/` or the line end) as one span next pass.
            state.in_block_comment = true;
            continue;
        }
        if c == '"' || c == '\'' {
            flush(&mut spans, &chars, plain_start, i, TokenKind::Normal);
            let kind = if c == '"' {
                TokenKind::String
            } else {
                TokenKind::Char
            };
            let end = find_literal_end(&chars, i, c);
            push(&mut spans, &chars, i, end, kind);
            i = end;
            plain_start = end;
            continue;
        }
        if c.is_ascii_digit() && !starts_word(&chars, i) {
            flush(&mut spans, &chars, plain_start, i, TokenKind::Normal);
            let mut end = i;
            while end < chars.len()
                && (chars[end].is_ascii_alphanumeric() || chars[end] == '.' || chars[end] == '_')
            {
                end += 1;
            }
            push(&mut spans, &chars, i, end, TokenKind::Number);
            i = end;
            plain_start = end;
            continue;
        }
        if c == '@' {
            flush(&mut spans, &chars, plain_start, i, TokenKind::Normal);
            let mut end = i + 1;
            while end < chars.len()
                && (chars[end].is_alphanumeric() || chars[end] == '_' || chars[end] == '.')
            {
                end += 1;
            }
            push(&mut spans, &chars, i, end, TokenKind::Annotation);
            i = end;
            plain_start = end;
            continue;
        }
        if is_ident_start(c) {
            flush(&mut spans, &chars, plain_start, i, TokenKind::Normal);
            let mut end = i;
            while end < chars.len() && is_ident_part(chars[end]) {
                end += 1;
            }
            let word: String = chars[i..end].iter().collect();
            let kind = if KEYWORDS.contains(&word.as_str()) {
                TokenKind::Keyword
            } else if word.chars().next().is_some_and(|f| f.is_uppercase()) {
                TokenKind::Type
            } else {
                TokenKind::Normal
            };
            push(&mut spans, &chars, i, end, kind);
            i = end;
            plain_start = end;
            continue;
        }
        i += 1;
    }
    flush(
        &mut spans,
        &chars,
        plain_start,
        chars.len(),
        TokenKind::Normal,
    );
    spans
}

/// Whether the digit at `i` continues an identifier (e.g. `x2`) rather than
/// starting a numeric literal.
fn starts_word(chars: &[char], i: usize) -> bool {
    i > 0 && is_ident_part(chars[i - 1])
}

fn find_block_comment_end(chars: &[char], from: usize) -> (usize, bool) {
    let mut i = from;
    while i + 1 < chars.len() {
        if chars[i] == '*' && chars[i + 1] == '/' {
            return (i, true);
        }
        i += 1;
    }
    (chars.len(), false)
}

fn find_literal_end(chars: &[char], open: usize, quote: char) -> usize {
    let mut i = open + 1;
    while i < chars.len() {
        if chars[i] == '\\' {
            i += 2;
            continue;
        }
        if chars[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    chars.len() // unterminated literal: the rest of the line
}

fn flush(spans: &mut Vec<Span>, chars: &[char], from: usize, to: usize, kind: TokenKind) {
    if to > from {
        let text: String = chars[from..to].iter().collect();
        spans.push(Span { text, kind });
    }
}

fn push(spans: &mut Vec<Span>, chars: &[char], from: usize, to: usize, kind: TokenKind) {
    if to > from {
        let text: String = chars[from.min(chars.len())..to].iter().collect();
        spans.push(Span { text, kind });
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}

fn is_ident_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans_of(line: &str) -> Vec<Span> {
        let mut state = LineState::default();
        highlight_line(line, &mut state)
    }

    fn kinds(line: &str) -> Vec<(TokenKind, String)> {
        spans_of(line)
            .into_iter()
            .map(|s| (s.kind, s.text))
            .collect()
    }

    fn rejoin(runs: &[(TokenKind, String)]) -> String {
        runs.iter().map(|(_, t)| t.as_str()).collect::<String>()
    }

    #[test]
    fn highlights_keywords_types_literals_and_comments() {
        let runs = kinds("    private static final int COUNT = 42; // note");
        assert!(runs.contains(&(TokenKind::Keyword, "private".to_string())));
        assert!(runs.contains(&(TokenKind::Keyword, "int".to_string())));
        assert!(runs.contains(&(TokenKind::Number, "42".to_string())));
        assert!(
            runs.iter()
                .any(|(k, t)| *k == TokenKind::Comment && t == "// note")
        );
        // Reconstruction is lossless.
        assert_eq!(
            rejoin(&runs),
            "    private static final int COUNT = 42; // note"
        );
    }

    #[test]
    fn strings_keep_braces_and_keywords_inert() {
        let runs = kinds("String s = \"if (class) { }\";");
        assert!(
            runs.iter()
                .any(|(k, t)| *k == TokenKind::String && t == "\"if (class) { }\"")
        );
        assert_eq!(rejoin(&runs), "String s = \"if (class) { }\";");
    }

    #[test]
    fn block_comment_state_carries_across_lines() {
        let mut state = LineState::default();
        let first = highlight_line("/* opens here", &mut state);
        assert!(state.in_block_comment);
        assert!(first.iter().all(|s| s.kind == TokenKind::Comment));
        let middle = highlight_line("still comment { } class", &mut state);
        assert!(state.in_block_comment);
        assert!(middle.iter().all(|s| s.kind == TokenKind::Comment));
        let last = highlight_line("ends */ int x;", &mut state);
        assert!(!state.in_block_comment);
        assert!(
            last.iter()
                .any(|s| s.kind == TokenKind::Comment && s.text.contains("ends"))
        );
        assert!(
            last.iter()
                .any(|s| s.kind == TokenKind::Keyword && s.text == "int")
        );
    }

    #[test]
    fn single_line_block_comment_is_not_duplicated() {
        let runs = kinds("public /*constructor*/() {");
        assert_eq!(rejoin(&runs), "public /*constructor*/() {");
        assert_eq!(
            runs.iter()
                .filter(|(k, _)| *k == TokenKind::Comment)
                .count(),
            1
        );
    }

    #[test]
    fn annotations_and_char_literals() {
        let runs = kinds("@Override public char c = 'a';");
        assert!(runs.contains(&(TokenKind::Annotation, "@Override".to_string())));
        assert!(runs.contains(&(TokenKind::Char, "'a'".to_string())));
    }

    #[test]
    fn uppercase_words_are_types_lowercase_are_normal() {
        let runs = kinds("Foo bar");
        assert!(runs.contains(&(TokenKind::Type, "Foo".to_string())));
        assert!(runs.contains(&(TokenKind::Normal, "bar".to_string())));
    }

    #[test]
    fn unicode_identifiers_and_cjk_comments() {
        // CJK has no letter case: identifiers stay Normal, comments are
        // detected, and reconstruction is lossless.
        let runs = kinds("数据 处理; // 中文注释");
        assert!(
            runs.iter()
                .any(|(k, t)| *k == TokenKind::Normal && t == "数据")
                || runs
                    .iter()
                    .any(|(k, t)| *k == TokenKind::Type && t == "数据")
        );
        assert!(
            runs.iter()
                .any(|(k, t)| *k == TokenKind::Comment && t.contains("中文注释"))
        );
        assert_eq!(rejoin(&runs), "数据 处理; // 中文注释");
    }

    #[test]
    fn unterminated_string_runs_to_end_of_line() {
        let runs = kinds("String s = \"oops");
        assert!(
            runs.iter()
                .any(|(k, t)| *k == TokenKind::String && t == "\"oops")
        );
        assert_eq!(rejoin(&runs), "String s = \"oops");
    }
}
