//! Pure lexical Java source outline extraction (M6-WF-01, Class Explorer).
//!
//! The desktop must browse class structure, methods and fields without
//! reaching into the engine or changing the Application Services boundary
//! (JRX-PLAN-001 §9). The authoritative published Java Source Artifacts
//! already carry the recovered structure, so the outline is derived here by a
//! small *presentation-only* scanner: it blanks comments and string/char
//! literal bodies (preserving offsets and newlines), then walks the tokens
//! tracking a brace scope stack. Fully unit-testable, zero dependencies.
//!
//! Honest limitations: it is an outline, not a parser — anonymous-class
//! initializers may surface as fields, and unparseable text simply yields
//! fewer entries; nothing is fabricated.

/// One member row (method or field) in an outline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineEntry {
    /// Member name (method or field identifier).
    pub name: String,
    /// Declaration text, whitespace-collapsed and truncated.
    pub signature: String,
    /// 1-based line of the declaration start.
    pub line: usize,
}

/// One type (class/interface/enum/record/annotation) found in a source text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassOutline {
    /// Simple type name.
    pub name: String,
    /// Declaration kind: `class` | `interface` | `enum` | `record` |
    /// `@interface`.
    pub kind: String,
    /// Package as declared by the `package` statement, empty when absent.
    pub package: String,
    /// 1-based line of the type keyword.
    pub line: usize,
    /// Methods and constructors, in source order.
    pub methods: Vec<OutlineEntry>,
    /// Fields (and enum constants), in source order.
    pub fields: Vec<OutlineEntry>,
}

/// Extracts the type outline of a Java source text (flat, source order).
#[must_use]
pub fn outline_of(text: &str) -> Vec<ClassOutline> {
    let clean: Vec<char> = strip_comments_and_literals(text).chars().collect();
    Scanner::scan(&clean)
}

/// Blanks comment bodies and literal contents while preserving every newline
/// and the total character count, so line numbers of the code structure stay
/// exact even across block comments and multi-line-safe unterminated literals.
fn strip_comments_and_literals(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut state = CodeState::Normal;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match state {
            CodeState::Normal => {
                if c == '/' && next == Some('/') {
                    state = CodeState::LineComment;
                    out.push(' ');
                    i += 1;
                } else if c == '/' && next == Some('*') {
                    state = CodeState::BlockComment;
                    out.push(' ');
                    i += 1;
                } else if c == '"' || c == '\'' {
                    state = if c == '"' {
                        CodeState::String
                    } else {
                        CodeState::Char
                    };
                    out.push(' ');
                    // Consume the opening quote here; the closing quote is
                    // handled (and consumed) by the literal state itself.
                    i += 1;
                } else {
                    out.push(c);
                    i += 1;
                }
            }
            CodeState::LineComment => {
                out.push(if c == '\n' { '\n' } else { ' ' });
                if c == '\n' {
                    state = CodeState::Normal;
                }
                i += 1;
            }
            CodeState::BlockComment => {
                if c == '*' && next == Some('/') {
                    out.push_str("  ");
                    state = CodeState::Normal;
                    i += 2;
                } else {
                    out.push(if c == '\n' { '\n' } else { ' ' });
                    i += 1;
                }
            }
            CodeState::String | CodeState::Char => {
                let quote = if state == CodeState::String {
                    '"'
                } else {
                    '\''
                };
                if c == '\\' {
                    out.push(' ');
                    if let Some(n) = next {
                        out.push(if n == '\n' { '\n' } else { ' ' });
                        i += 2;
                    } else {
                        i += 1;
                    }
                } else if c == quote {
                    out.push(' ');
                    state = CodeState::Normal;
                    i += 1;
                } else {
                    out.push(if c == '\n' { '\n' } else { ' ' });
                    i += 1;
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CodeState {
    Normal,
    LineComment,
    BlockComment,
    String,
    Char,
}

const TYPE_KEYWORDS: &[&str] = &["class", "interface", "enum", "record"];
/// Words that never name a method when seen before `(`.
const NON_METHOD_WORDS: &[&str] = &[
    "if",
    "for",
    "while",
    "switch",
    "catch",
    "return",
    "new",
    "synchronized",
    "super",
    "this",
    "class",
    "record",
];
/// Declaration modifiers that cannot be a field name on their own.
const MODIFIERS: &[&str] = &[
    "public",
    "private",
    "protected",
    "static",
    "final",
    "abstract",
    "default",
    "native",
    "synchronized",
    "transient",
    "volatile",
    "sealed",
    "non-sealed",
    "permits",
    "extends",
    "implements",
];

/// A scope on the brace stack.
#[derive(Debug, Clone)]
enum Scope {
    /// A type body. `body_depth` is the brace depth *inside* its `{`;
    /// declarations collected at exactly that depth are members.
    Type { outline: usize, body_depth: usize },
    /// Any other brace scope (method body, initializer block, …).
    Block,
}

struct Scanner {
    depth: usize,
    line: usize,
    scopes: Vec<Scope>,
    outlines: Vec<ClassOutline>,
    package: String,
    /// Tokens of the member declaration being collected (only inside a Type
    /// scope at member depth).
    buffer: Vec<String>,
    buffer_line: usize,
    /// Set between a `class X` keyword and the `{` opening its body.
    pending_type: Option<usize>,
    /// Set right after `@` so the annotation name is not collected.
    at_pending: bool,
}

impl Scanner {
    fn scan(chars: &[char]) -> Vec<ClassOutline> {
        let mut s = Scanner {
            depth: 0,
            line: 1,
            scopes: Vec::new(),
            outlines: Vec::new(),
            package: String::new(),
            buffer: Vec::new(),
            buffer_line: 0,
            pending_type: None,
            at_pending: false,
        };
        let mut i = 0;
        let mut prev_word = String::new();
        while i < chars.len() {
            let c = chars[i];
            if c == '\n' {
                s.line += 1;
                i += 1;
                continue;
            }
            if c.is_whitespace() {
                i += 1;
                continue;
            }
            match c {
                '{' => {
                    s.at_pending = false;
                    s.on_open_brace();
                    s.depth += 1;
                    prev_word.clear();
                    i += 1;
                }
                '}' => {
                    s.at_pending = false;
                    s.depth = s.depth.saturating_sub(1);
                    s.on_close_brace();
                    prev_word.clear();
                    i += 1;
                }
                ';' => {
                    s.at_pending = false;
                    s.on_semicolon();
                    prev_word.clear();
                    i += 1;
                }
                '@' => {
                    s.at_pending = true;
                    prev_word.clear();
                    i += 1;
                }
                '=' if s.at_member_depth() => {
                    s.push("=".to_string());
                    i += 1;
                }
                _ if is_ident_start(c) => {
                    let word_line = s.line;
                    let mut word = String::new();
                    while i < chars.len() && is_ident_part(chars[i]) {
                        word.push(chars[i]);
                        i += 1;
                    }
                    // Right after `@`: the word is an annotation name (or the
                    // `interface` of an `@interface` declaration), never a
                    // member token. Its `(...)` arguments are skipped whole.
                    if s.at_pending {
                        s.at_pending = false;
                        if word == "interface" {
                            let (name, next) = s.read_type_name(chars, i, word_line);
                            s.open_type(&name, "@interface", word_line);
                            i = next;
                            prev_word.clear();
                            continue;
                        }
                        i = s.skip_annotation_args(chars, i);
                        prev_word.clear();
                        continue;
                    }
                    if word == "package" && s.scopes.is_empty() && s.buffer.is_empty() {
                        i = s.read_package(chars, i);
                        prev_word.clear();
                        continue;
                    }
                    if TYPE_KEYWORDS.contains(&word.as_str()) && prev_word != "." {
                        let (name, next) = s.read_type_name(chars, i, word_line);
                        s.open_type(&name, &word, word_line);
                        i = next;
                        prev_word.clear();
                        continue;
                    }
                    s.push(word.clone());
                    prev_word = word;
                }
                '(' | ')' | '[' | ']' | '.' | ',' | '<' | '>' | ':' => {
                    s.at_pending = false;
                    if s.at_member_depth() {
                        s.buffer.push(c.to_string());
                    }
                    if c == '.' {
                        prev_word = ".".to_string();
                    }
                    i += 1;
                }
                _ => {
                    s.at_pending = false;
                    prev_word.clear();
                    i += 1;
                }
            }
        }
        for outline in &mut s.outlines {
            outline.package.clone_from(&s.package);
        }
        s.outlines
    }

    fn at_member_depth(&self) -> bool {
        matches!(self.scopes.last(), Some(Scope::Type { body_depth, .. })
            if self.depth == *body_depth)
    }

    fn push(&mut self, word: String) {
        if self.at_member_depth() {
            if self.buffer.is_empty() {
                self.buffer_line = self.line;
            }
            self.buffer.push(word);
        }
    }

    /// Skip `(...)` trailing an annotation name, keeping line counts exact.
    fn skip_annotation_args(&mut self, chars: &[char], mut i: usize) -> usize {
        while i < chars.len() && chars[i].is_whitespace() {
            if chars[i] == '\n' {
                self.line += 1;
            }
            i += 1;
        }
        if i < chars.len() && chars[i] == '(' {
            let mut open = 0usize;
            while i < chars.len() {
                match chars[i] {
                    '(' => open += 1,
                    ')' => {
                        open -= 1;
                        if open == 0 {
                            return i + 1;
                        }
                    }
                    '\n' => self.line += 1,
                    _ => {}
                }
                i += 1;
            }
        }
        i
    }

    fn read_package(&mut self, chars: &[char], mut i: usize) -> usize {
        i += 1; // past `package`
        let mut name = String::new();
        while i < chars.len() {
            let c = chars[i];
            if c == ';' {
                break;
            }
            if is_ident_part(c) || c == '.' {
                name.push(c);
            }
            i += 1;
        }
        self.package = name.trim().to_string();
        i + 1
    }

    fn read_type_name(&mut self, chars: &[char], mut i: usize, line: usize) -> (String, usize) {
        i += 1; // past the keyword
        while i < chars.len() && !chars[i].is_whitespace() && !is_ident_start(chars[i]) {
            i += 1;
        }
        let mut name = String::new();
        while i < chars.len() && is_ident_part(chars[i]) {
            name.push(chars[i]);
            i += 1;
        }
        if name.is_empty() {
            name = format!("<anonymous@{line}>");
        }
        (name, i)
    }

    fn open_type(&mut self, name: &str, kind: &str, line: usize) {
        let outline = ClassOutline {
            name: name.to_string(),
            kind: kind.to_string(),
            package: String::new(),
            line,
            methods: Vec::new(),
            fields: Vec::new(),
        };
        self.outlines.push(outline);
        self.pending_type = Some(self.outlines.len() - 1);
        self.buffer.clear();
    }

    fn on_open_brace(&mut self) {
        if let Some(outline) = self.pending_type.take() {
            // The caller increments `depth` right after; the body's member
            // depth is that incremented value.
            self.scopes.push(Scope::Type {
                outline,
                body_depth: self.depth + 1,
            });
            self.buffer.clear();
            return;
        }
        if self.at_member_depth() && !self.buffer.is_empty() {
            self.classify_member();
        }
        self.buffer.clear();
        self.scopes.push(Scope::Block);
    }

    fn on_close_brace(&mut self) {
        if let Some(Scope::Type { .. }) = self.scopes.pop() {
            self.pending_type = None;
        }
        self.buffer.clear();
    }

    fn on_semicolon(&mut self) {
        if self.at_member_depth() && !self.buffer.is_empty() {
            self.classify_member();
        }
        self.buffer.clear();
    }

    fn classify_member(&mut self) {
        let buffer = std::mem::take(&mut self.buffer);
        let line = self.buffer_line;
        let Some(&Scope::Type { outline, .. }) = self.scopes.last() else {
            return;
        };
        let Some(target) = self.outlines.get_mut(outline) else {
            return;
        };
        let signature = collapse(&buffer);
        if let Some(name) = method_name(&buffer) {
            target.methods.push(OutlineEntry {
                name,
                signature,
                line,
            });
        } else if let Some(name) = field_name(&buffer) {
            target.fields.push(OutlineEntry {
                name,
                signature,
                line,
            });
        }
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}

fn is_ident_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// Joins declaration tokens back into one readable signature line.
fn collapse(buffer: &[String]) -> String {
    let mut out = String::new();
    for token in buffer {
        let glue = out.ends_with('(')
            || out.ends_with('<')
            || token == ")"
            || token == ","
            || token == "]"
            || token == ".";
        if !out.is_empty() && !glue {
            out.push(' ');
        }
        out.push_str(token);
    }
    if out.chars().count() > 120 {
        let cut = out.char_indices().nth(117).map_or(out.len(), |(i, _)| i);
        out.truncate(cut);
        out.push_str("...");
    }
    out
}

/// Method rule: a top-level `(` whose preceding identifier is a plausible
/// name, with no `=` before it (that would be a field initializer).
fn method_name(buffer: &[String]) -> Option<String> {
    let eq = buffer.iter().position(|w| w == "=");
    let open = buffer.iter().position(|w| w == "(")?;
    if eq.is_some_and(|e| e < open) {
        return None;
    }
    let name = buffer.get(open.checked_sub(1)?)?;
    if !is_ident_start(name.chars().next()?) || NON_METHOD_WORDS.contains(&name.as_str()) {
        return None;
    }
    Some(name.clone())
}

/// Field rule: the identifier before the first `=`, else the last identifier
/// that is not a bare modifier (a lone word is never a member).
fn field_name(buffer: &[String]) -> Option<String> {
    if buffer.len() <= 1 || buffer.iter().all(|w| MODIFIERS.contains(&w.as_str())) {
        return None;
    }
    let name = if let Some(eq) = buffer.iter().position(|w| w == "=") {
        buffer.get(eq.checked_sub(1)?)
    } else {
        buffer.iter().rev().find(|w| {
            w.chars()
                .next()
                .is_some_and(|c| is_ident_start(c) && !c.is_ascii_digit())
                && !MODIFIERS.contains(&w.as_str())
                && !TYPE_KEYWORDS.contains(&w.as_str())
        })
    }?;
    if !name
        .chars()
        .next()
        .is_some_and(|c| is_ident_start(c) && !c.is_ascii_digit())
        || MODIFIERS.contains(&name.as_str())
    {
        return None;
    }
    Some(name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(rows: &[ClassOutline]) -> Vec<(&str, &str)> {
        rows.iter()
            .map(|c| (c.name.as_str(), c.kind.as_str()))
            .collect()
    }

    #[test]
    fn extracts_package_class_methods_and_fields() {
        let src = "\
package com.example;

public class Greeter extends Object implements Runnable {
    private static final String GREETING = \"hi\";
    int count;
    public Greeter() {
        this.count = 0;
    }
    public String greet(String who) {
        return GREETING + \" \" + who;
    }
    @Override
    public void run() {
        for (int i = 0; i < count; i++) {
            System.out.println(i);
        }
    }
}
";
        let rows = outline_of(src);
        assert_eq!(kinds(&rows), vec![("Greeter", "class")]);
        assert_eq!(rows[0].package, "com.example");
        let methods: Vec<&str> = rows[0].methods.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(methods, vec!["Greeter", "greet", "run"]);
        let fields: Vec<&str> = rows[0].fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(fields, vec!["GREETING", "count"]);
        assert_eq!(rows[0].line, 3);
        assert_eq!(rows[0].methods[1].line, 9);
    }

    #[test]
    fn braces_inside_strings_and_comments_do_not_shift_scopes() {
        let src = "\
class Packer {
    String tricky = \"} { }{\";
    // comment with } brace
    /* block { spanning
       lines } with } brace */
    void pack() {
        body();
    }
}
";
        let rows = outline_of(src);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].methods.len(), 1);
        assert_eq!(rows[0].methods[0].name, "pack");
        assert_eq!(rows[0].fields.len(), 1);
        assert_eq!(rows[0].fields[0].name, "tricky");
    }

    #[test]
    fn interfaces_and_enums_report_members() {
        let src = "\
public interface Shape {
    double area();
    String NAME = \"shape\";
    default void draw() {
        render();
    }
}

enum Level {
    LOW, HIGH;
    public String label() {
        return name();
    }
}
";
        let rows = outline_of(src);
        assert_eq!(
            kinds(&rows),
            vec![("Shape", "interface"), ("Level", "enum")]
        );
        assert_eq!(rows[0].methods[0].name, "area");
        assert_eq!(rows[0].methods[1].name, "draw");
        assert_eq!(rows[0].fields[0].name, "NAME");
        assert_eq!(rows[1].fields[0].name, "HIGH"); // LOW, HIGH; — last name
        assert_eq!(rows[1].methods[0].name, "label");
    }

    #[test]
    fn nested_types_are_reported_flat_in_source_order() {
        let src = "\
package p;
public class Outer {
    int a;
    static class Inner {
        int b;
        void run() {}
    }
    void out() {}
}
";
        let rows = outline_of(src);
        assert_eq!(kinds(&rows), vec![("Outer", "class"), ("Inner", "class")]);
        assert_eq!(rows[0].fields[0].name, "a");
        assert_eq!(rows[1].fields[0].name, "b");
        assert_eq!(rows[1].methods[0].name, "run");
        assert_eq!(rows[0].methods[0].name, "out");
    }

    #[test]
    fn generic_and_array_signatures_resolve() {
        let src = "\
class Box<T> {
    private Map<String, List<T>> items = new HashMap<>();
    String[] names;
    public <R> R map(Function<T, R> f) {
        return f.apply(get());
    }
    public T get() { return value; }
}
";
        let rows = outline_of(src);
        let methods: Vec<&str> = rows[0].methods.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(methods, vec!["map", "get"]);
        let fields: Vec<&str> = rows[0].fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(fields, vec!["items", "names"]);
    }

    #[test]
    fn annotation_arguments_do_not_leak_into_members() {
        let src = "\
class Annotated {
    @SuppressWarnings(\"unchecked\")
    public void skip(String x) {
    }
    @Deprecated
    int legacy;
}
";
        let rows = outline_of(src);
        let methods: Vec<&str> = rows[0].methods.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(methods, vec!["skip"]);
        let fields: Vec<&str> = rows[0].fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(fields, vec!["legacy"]);
    }

    #[test]
    fn unicode_identifiers_survive() {
        let src = "\
class 数据 {
    int 数量;
    void 处理(String 名称) {
    }
}
";
        let rows = outline_of(src);
        assert_eq!(rows[0].name, "数据");
        assert_eq!(rows[0].fields[0].name, "数量");
        assert_eq!(rows[0].methods[0].name, "处理");
    }

    #[test]
    fn unparseable_text_yields_no_fabricated_members() {
        let rows = outline_of("this is not java ][ ??");
        assert!(rows.is_empty());
    }
}
