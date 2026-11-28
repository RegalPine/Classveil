//! The package a generated source declares for itself, and the on-disk tree that
//! follows from it (JRX-TECH-013 §5.8, JRX-TECH-014 §8.4).
//!
//! This lives in the Application layer because two entry points have to agree on it:
//! the desktop explorer groups files by package and the CLI writes them out, and a
//! file placed under `io/github/x/` by one entry while the other lists it flat is a
//! contradiction the user sees immediately. Both read the same rule from here.
//!
//! The authority is the file's own bytes, never a stored result row: a generated
//! `.java` states its package whether or not a structured result was ever published
//! for it, which is what lets a run whose metadata was lost still produce a package
//! tree instead of a flat pile of names.

/// How much of a generated source the package scan reads.
///
/// A compilation unit may put only whitespace and comments ahead of its `package`
/// declaration (JVLS 7.3), and the longest header this project's corpus carries is a
/// short licence block, so 16 KiB is headroom rather than a guess — while reading
/// every file whole would cost the caller bytes it does not need (§7.1).
pub const SOURCE_HEAD: u64 = 16 * 1024;

/// How many leading lines the scan is willing to look at before concluding that a
/// file states no package.
pub const PACKAGE_SCAN_LINES: usize = 256;

/// What a source file's own bytes say about where it belongs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageClaim {
    /// The file opens with `package a.b.c;`.
    Declared(String),
    /// The file was read and states no package, so it *is* default-package.
    Default,
    /// Its bytes could not be read, so nothing is known about it (§9.3).
    Unreadable,
}

/// Drops `//` and `/* … */` comments from one line, carrying the open-block state
/// across lines so a declaration inside a comment is never mistaken for the file's
/// own.
fn strip_comments(line: &str, in_block: &mut bool) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.char_indices().peekable();
    while let Some((_, ch)) = chars.next() {
        // The neighbour is read as a *character*, never as the next byte: a licence
        // header full of `©` would otherwise panic the scan that runs on every file.
        let next = chars.peek().map(|(_, c)| *c);
        if *in_block {
            if ch == '*' && next == Some('/') {
                *in_block = false;
                let _ = chars.next();
            }
            continue;
        }
        if ch == '/' {
            if next == Some('*') {
                *in_block = true;
                let _ = chars.next();
                continue;
            }
            if next == Some('/') {
                break;
            }
        }
        out.push(ch);
    }
    out
}

/// Whether `word` can stand as one Java package segment.
fn is_package_segment(word: &str) -> bool {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) if first.is_alphabetic() || first == '_' || first == '$' => {
            chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        }
        _ => false,
    }
}

/// The package a generated source declares for itself, `None` for a file that
/// declares none or whose first statement is not a package declaration.
///
/// Nothing is inferred: an unparseable declaration yields `None` rather than a
/// plausible-looking package, so a file lands at the tree's root instead of under a
/// folder the text never named (§9.3).
#[must_use]
pub fn package_of_source(text: &str) -> Option<String> {
    let mut head = String::new();
    let mut in_block = false;
    for line in text.lines().take(PACKAGE_SCAN_LINES) {
        head.push_str(strip_comments(line, &mut in_block).trim());
        head.push(' ');
        let code = head.trim();
        if code.is_empty() {
            continue;
        }
        // The first real token decides: it is either the declaration or the file
        // has none, and a header longer than the scan cap reads as "none" — the
        // honest root-level answer, since nothing here may invent a folder.
        if !code.starts_with("package") {
            return None;
        }
        // `package` has to be its own word: `packageInfo` is an identifier that
        // happens to begin with the keyword.
        if code
            .chars()
            .nth("package".len())
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$')
        {
            return None;
        }
        let rest = code["package".len()..].trim();
        let Some(declared) = rest.split_once(';').map(|(name, _)| name.trim()) else {
            head = format!("package {rest}");
            continue;
        };
        if declared.is_empty() || !declared.split('.').all(is_package_segment) {
            return None;
        }
        return Some(declared.to_owned());
    }
    None
}

/// The basename of a display name, rejected when it could escape the export
/// directory (`..`, an absolute path, an empty segment).
#[must_use]
pub fn export_file_name(display_name: &str) -> Option<String> {
    let base = display_name.rsplit(['/', '\\']).next().unwrap_or("");
    let leaf = base.trim();
    if leaf.is_empty() || leaf == "." || leaf == ".." {
        return None;
    }
    Some(leaf.to_owned())
}

/// Why one source did not reach the disk. The caller renders these into its own
/// wording — the Application layer states the fact, the entry point phrases it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportSkipReason {
    /// Its name cannot stand as a file inside the export directory.
    BadName,
    /// Its bytes could not be read.
    Unreadable,
    /// Reading stopped part-way through.
    ReadFailed(String),
    /// Another source already claimed the same path, so nothing was clobbered.
    Clash,
    /// The directory or file write itself failed.
    WriteFailed(String),
}

/// One source that was not written, named and explained.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportSkip {
    /// The name or path the entry was reported under.
    pub name: String,
    /// Why it was left out.
    pub reason: ExportSkipReason,
}

/// What writing a source tree produced.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceExport {
    /// Files written.
    pub files: usize,
    /// Bytes those files hold.
    pub bytes: u64,
    /// One entry per source that was *not* written, naming it and saying why.
    pub skipped: Vec<ExportSkip>,
}

/// One source offered to [`write_source_tree`]: a name and its whole content.
pub struct SourceItem<'a> {
    /// The file's display name; only its basename is used.
    pub name: &'a str,
    /// Its bytes, already read.
    pub content: &'a [u8],
}

/// Writes each source under `root`, one folder per package segment of the package it
/// declares for itself (§5.8).
///
/// The layout comes from each file's own declaration, which is what makes an export
/// compile: `javac` and every IDE expect `io/github/x/Foo.java`, not a flat pile of
/// names. Two sources resolving to the same path is a real clash rather than a
/// re-export, so the second one is reported instead of silently clobbering the first.
/// A failure on one entry never aborts the rest — the summary is the honest answer
/// about what is on disk.
pub fn write_source_tree<'a>(
    root: &std::path::Path,
    items: impl IntoIterator<Item = SourceItem<'a>>,
) -> SourceExport {
    let mut summary = SourceExport::default();
    let mut written = std::collections::HashSet::new();
    for item in items {
        let Some(name) = export_file_name(item.name) else {
            summary.skipped.push(ExportSkip {
                name: item.name.to_owned(),
                reason: ExportSkipReason::BadName,
            });
            continue;
        };
        let package = package_of_source(&String::from_utf8_lossy(item.content)).unwrap_or_default();
        let mut path = root.to_path_buf();
        for segment in package.split('.') {
            if !segment.is_empty() {
                path.push(segment);
            }
        }
        path.push(&name);
        if !written.insert(path.clone()) {
            summary.skipped.push(ExportSkip {
                name,
                reason: ExportSkipReason::Clash,
            });
            continue;
        }
        let outcome = std::fs::create_dir_all(path.parent().unwrap_or(root))
            .and_then(|()| std::fs::write(&path, item.content));
        match outcome {
            Ok(()) => {
                summary.files += 1;
                summary.bytes += item.content.len() as u64;
            }
            Err(source) => summary.skipped.push(ExportSkip {
                name: path.display().to_string(),
                reason: ExportSkipReason::WriteFailed(source.to_string()),
            }),
        }
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_plain_declaration() {
        assert_eq!(
            package_of_source("package io.github.x;\npublic class Foo {}\n"),
            Some("io.github.x".into())
        );
    }

    #[test]
    fn skips_a_licence_header_and_block_comments() {
        let text = "/* Copyright © 2026\n   a multi-line block\n   package decoy; */\n// package other;\npackage real.pkg;\nclass T {}\n";
        assert_eq!(package_of_source(text), Some("real.pkg".into()));
    }

    #[test]
    fn never_invents_a_package() {
        // Not the keyword, a keyword-shaped identifier, an empty or malformed
        // name, a name that is not a legal identifier, a declaration without its
        // terminator, a commented-out declaration and no declaration at all all
        // read as "none", which the caller renders as "the default package".
        for text in [
            "class Foo {}",
            "public class A {}\n",
            "",
            "packageInfo.foo;\nclass T {}",
            "String packageInfo = \"x\";",
            "package;",
            "package com..example;",
            "package 1bad;",
            "package com.example\nclass T {}",
            "// package com.example;\npublic class A {}",
        ] {
            assert_eq!(package_of_source(text), None, "for `{text}`");
        }
    }

    #[test]
    fn a_declaration_split_across_lines_still_resolves() {
        // The declaration ends at its semicolon, not at a newline, so a wrapped
        // name is the same name (JVLS 7.3).
        assert_eq!(
            package_of_source("package com.\n    example;\n\npublic class A {}"),
            Some("com.example".into())
        );
    }

    #[test]
    fn multi_byte_header_does_not_panic_the_comment_strip() {
        // The `©` sits exactly where a `//` probe would cut a byte slice.
        let text = "// © 2026 JRX\npackage ok;\n";
        assert_eq!(package_of_source(text), Some("ok".into()));
    }

    #[test]
    fn keeps_only_the_basename_so_a_path_cannot_escape() {
        // Taking the basename is what neutralises a traversal, not rejecting it: a
        // display name of `../secret` contributes `secret`, which lands inside the
        // export directory like any other file. Only a basename that is itself
        // unusable is refused, and a trailing separator is exactly that.
        assert_eq!(export_file_name("../secret").as_deref(), Some("secret"));
        assert_eq!(export_file_name("/etc/passwd").as_deref(), Some("passwd"));
        assert_eq!(export_file_name(".."), None);
        assert_eq!(export_file_name(""), None);
        assert_eq!(export_file_name("."), None);
        assert_eq!(export_file_name("io/github/"), None);
        // A nested display name contributes only its basename, in either spelling:
        // a name read straight out of a Windows-authored archive arrives slashed
        // or backslashed, and neither may carry a directory into the export.
        assert_eq!(export_file_name("Foo.java").as_deref(), Some("Foo.java"));
        assert_eq!(
            export_file_name("io/github/Foo.java").as_deref(),
            Some("Foo.java")
        );
        assert_eq!(
            export_file_name("C:\\..\\Foo.java").as_deref(),
            Some("Foo.java")
        );
    }

    #[test]
    fn writes_one_folder_per_package_segment() {
        let root = std::env::temp_dir().join(format!("cv-source-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let units = [
            SourceItem {
                name: "Foo.java",
                content: "package io.github.x;\nclass Foo {}\n".as_bytes(),
            },
            SourceItem {
                name: "Bar.java",
                content: "class Bar {}\n".as_bytes(),
            },
            // The same resolved path twice: the second is reported, never written
            // over the first.
            SourceItem {
                name: "Foo.java",
                content: "package io.github.x;\nclass Foo {}\n".as_bytes(),
            },
        ];
        let summary = write_source_tree(&root, units);
        assert_eq!(summary.files, 2, "one nested, one at the root");
        assert_eq!(summary.skipped.len(), 1);
        assert_eq!(summary.skipped[0].reason, ExportSkipReason::Clash);
        assert!(root.join("io/github/x/Foo.java").is_file());
        assert!(root.join("Bar.java").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }
}
