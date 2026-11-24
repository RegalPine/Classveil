//! Font fallback chain (M6-WF-06, JRX-TECH-019 §10.5).
//!
//! egui ships bundled Latin fonts only, so CJK and other non-Latin glyphs would
//! render as tofu on every platform. The rule this module encodes:
//! **never assume a platform font exists**. Candidates are probed in a declared
//! order through injected predicates, the first readable one is appended to
//! egui's fallback families, and when nothing is found the bundled defaults are
//! kept — a degraded glyph set, never a panic and never a guessed path (§10.5).
//!
//! [`resolve`] and [`candidates`] are pure and unit-tested with fake
//! predicates; only [`install`] touches egui, and it takes the file reader as a
//! parameter so its failure paths are testable too.
//!
//! This module is the **registered exception** to the crate rule "only `app`
//! uses egui" (see the crate docs): handling a `FontDefinitions` chain is a
//! tested decision rather than rendering. The boundary stays narrow — no
//! windowing backend, no widget, no frame — and a unit test guards it.

/// One fallback candidate: a family label plus an absolute font path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    /// Human-readable family name, also the egui font-data key.
    pub family: &'static str,
    /// Absolute path as shipped by that platform.
    pub path: &'static str,
}

/// The declared candidate list for a platform, in preference order.
///
/// Only fonts that ship with the named OS are listed for it; Linux lists the
/// common distro package layouts. An unknown platform gets an empty list —
/// no probing, no assumption (`std::env::consts::OS` values are used).
#[must_use]
pub fn candidates(os: &str) -> &'static [Candidate] {
    const MACOS: &[Candidate] = &[
        Candidate {
            family: "PingFang SC",
            path: "/System/Library/Fonts/PingFang.ttc",
        },
        Candidate {
            family: "Hiragino Sans GB",
            path: "/System/Library/Fonts/Hiragino Sans GB.ttc",
        },
        Candidate {
            family: "Arial Unicode",
            path: "/Library/Fonts/Arial Unicode.ttf",
        },
    ];
    const WINDOWS: &[Candidate] = &[
        Candidate {
            family: "Microsoft YaHei",
            path: "C:\\Windows\\Fonts\\msyh.ttc",
        },
        Candidate {
            family: "SimHei",
            path: "C:\\Windows\\Fonts\\simhei.ttf",
        },
    ];
    const LINUX: &[Candidate] = &[
        Candidate {
            family: "Noto Sans CJK SC",
            path: "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        },
        Candidate {
            family: "Noto Sans CJK SC",
            path: "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        },
        Candidate {
            family: "WenQuanYi Micro Hei",
            path: "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        },
        Candidate {
            family: "Droid Sans Fallback",
            path: "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
        },
    ];
    if os.eq_ignore_ascii_case("macos") {
        MACOS
    } else if os.eq_ignore_ascii_case("windows") {
        WINDOWS
    } else if os.eq_ignore_ascii_case("linux") {
        LINUX
    } else {
        &[]
    }
}

/// What the resolver decided, before any font is loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    /// A candidate was found; its index into [`candidates`] is given.
    Found(usize),
    /// Nothing readable exists → keep egui's bundled defaults.
    Builtin,
}

/// Picks the first candidate the predicate accepts. Pure: tests inject their
/// own existence/readability rules so every platform branch is covered on any
/// host.
#[must_use]
pub fn resolve(os: &str, mut readable: impl FnMut(&Candidate) -> bool) -> Resolution {
    for (index, candidate) in candidates(os).iter().enumerate() {
        if readable(candidate) {
            return Resolution::Found(index);
        }
    }
    Resolution::Builtin
}

/// The outcome of installing the fallback chain, reportable in the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Installed {
    /// A system font was added to the fallback families.
    Extended {
        /// The family that was added.
        family: &'static str,
    },
    /// egui's bundled fonts stay in charge, with the reason.
    Builtin {
        /// Why nothing was added (`no-candidate`, `unreadable`, …).
        reason: &'static str,
    },
}

/// Appends one family to the fallback list of both text families.
///
/// The bundled fonts stay primary — the fallback is *appended*, so Latin
/// rendering is unchanged and only glyphs the bundled set lacks are resolved
/// (§10.5). Idempotent: a family already present is not listed twice.
pub fn apply(definitions: &mut egui::FontDefinitions, family: &str, bytes: Vec<u8>) {
    let name = family.to_string();
    definitions.font_data.insert(
        name.clone(),
        std::sync::Arc::new(egui::FontData::from_owned(bytes)),
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        let list = definitions.families.entry(family).or_default();
        if !list.iter().any(|existing| existing == &name) {
            list.push(name.clone());
        }
    }
}

/// Installs the fallback chain into an egui context.
///
/// `exists` / `read` are injected so the failure paths (missing file, unreadable
/// file, unknown platform) are testable without touching the host filesystem.
/// A font that cannot be read degrades to the bundled defaults instead of
/// failing the frame (§10.5).
pub fn install(
    ctx: &egui::Context,
    os: &str,
    mut exists: impl FnMut(&str) -> bool,
    mut read: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Installed {
    let Resolution::Found(index) = resolve(os, |candidate| exists(candidate.path)) else {
        return Installed::Builtin {
            reason: "no system CJK font found; using bundled fonts",
        };
    };
    let candidate = &candidates(os)[index];
    let Some(bytes) = read(candidate.path) else {
        // Found on disk but not readable → degrade instead of failing the frame.
        tracing::warn!(
            event_category = "ui",
            component = "desktop",
            font = candidate.family,
            "font fallback candidate is unreadable"
        );
        return Installed::Builtin {
            reason: "font fallback candidate could not be read",
        };
    };
    let mut definitions = egui::FontDefinitions::default();
    apply(&mut definitions, candidate.family, bytes);
    ctx.set_fonts(definitions);
    Installed::Extended {
        family: candidate.family,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_egui_surface_stays_confined_to_the_font_pipeline() {
        // lib.rs registers this module as the one egui exception; the guard keeps
        // it an exception instead of a second `app`. Only the code above the test
        // module is scanned — the forbidden list below is itself a mention of them.
        let source = include_str!("fonts.rs");
        let code = source
            .split("#[cfg(test)]")
            .next()
            .expect("the module body precedes its tests");
        for forbidden in [
            "eframe",
            "egui::Ui",
            "egui::Response",
            "CentralPanel",
            "TopBottomPanel",
            "SidePanel",
            ".button(",
            ".label(",
            "fn update",
        ] {
            assert!(
                !code.contains(forbidden),
                "fonts.rs must not use {forbidden}"
            );
        }
        assert!(
            source.contains("egui::FontDefinitions"),
            "installing the fallback chain is the point of this module"
        );
    }

    #[test]
    fn each_platform_lists_only_its_own_fonts() {
        for candidate in candidates("macos") {
            assert!(
                candidate.path.starts_with("/System/Library/Fonts")
                    || candidate.path.starts_with("/Library/Fonts"),
                "macOS candidate outside a system location: {}",
                candidate.path
            );
        }
        for candidate in candidates("windows") {
            assert!(
                candidate.path.starts_with("C:\\Windows\\Fonts"),
                "Windows candidate outside the font directory: {}",
                candidate.path
            );
        }
        for candidate in candidates("linux") {
            assert!(
                candidate.path.starts_with("/usr/share/fonts"),
                "Linux candidate outside the font directory: {}",
                candidate.path
            );
        }
    }

    #[test]
    fn unknown_platform_assumes_nothing() {
        assert!(candidates("freebsd").is_empty());
        assert_eq!(resolve("freebsd", |_| true), Resolution::Builtin);
    }

    #[test]
    fn preference_order_wins_and_absence_degrades_to_builtin() {
        // The first readable candidate is chosen, not the last.
        let picked = resolve("windows", |candidate| candidate.family != "Microsoft YaHei");
        assert_eq!(picked, Resolution::Found(1), "SimHei is second");
        // Nothing present → bundled defaults, never a fabricated path.
        assert_eq!(resolve("linux", |_| false), Resolution::Builtin);
        assert_eq!(
            resolve("macos", |_| false),
            Resolution::Builtin,
            "no display font must not fail startup"
        );
    }

    #[test]
    fn every_candidate_path_is_absolute() {
        for os in ["macos", "windows", "linux"] {
            for candidate in candidates(os) {
                assert!(
                    candidate.path.starts_with('/') || candidate.path.contains(":\\"),
                    "candidate path must be absolute: {}",
                    candidate.path
                );
                assert!(!candidate.family.is_empty());
            }
        }
    }

    #[test]
    fn apply_appends_the_fallback_without_losing_the_bundled_fonts() {
        let mut definitions = egui::FontDefinitions::default();
        let before = definitions
            .families
            .get(&egui::FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        assert!(!before.is_empty(), "egui ships a default chain");

        apply(&mut definitions, "Test Fallback", vec![0u8; 8]);

        let after = definitions
            .families
            .get(&egui::FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        assert_eq!(&after[..before.len()], &before[..], "primary order kept");
        assert_eq!(after.last().map(String::as_str), Some("Test Fallback"));
        assert!(
            definitions.font_data.contains_key("Test Fallback"),
            "font data must be registered under the family name"
        );

        // Idempotent: applying twice does not duplicate the entry.
        apply(&mut definitions, "Test Fallback", vec![0u8; 8]);
        let twice = definitions
            .families
            .get(&egui::FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        assert_eq!(twice, after);
    }

    #[test]
    fn install_degrades_to_builtin_for_unreachable_platforms() {
        // No display, no readable font, unknown OS — all three must return a
        // Builtin report and must not touch egui (headless-safe path).
        let ctx = egui::Context::default();
        let nothing = |_: &str| false;
        let unreadable = |_: &str| None;
        for os in ["freebsd", "linux", "macos"] {
            let outcome = install(&ctx, os, nothing, unreadable);
            assert!(
                matches!(outcome, Installed::Builtin { .. }),
                "{os}: {outcome:?}"
            );
        }
        // Present but unreadable → the second Builtin reason.
        let present = |_: &str| true;
        let outcome = install(&ctx, "macos", present, |_: &str| None);
        assert_eq!(
            outcome,
            Installed::Builtin {
                reason: "font fallback candidate could not be read"
            }
        );
    }
}
