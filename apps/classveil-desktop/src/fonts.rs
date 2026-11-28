//! Font fallback chain (M6-WF-06, JRX-TECH-019 §10.5).
//!
//! gpui registers *one* family by default — the platform UI font — and ships no
//! CJK face, so Chinese labels would render as tofu on every platform. The rule
//! this module encodes: **never assume a platform font exists**. Candidates are
//! probed in a declared order through injected predicates, the first readable one
//! is handed to the text system, and when nothing is found the defaults are kept
//! — a degraded glyph set, never a panic and never a guessed path (§10.5).
//!
//! The module is split along that line:
//! * [`candidates`], [`resolve`], [`bundled`] and [`mono_family`] are pure
//!   decisions, unit-testable on a headless host with fake predicates;
//! * [`install`] is the crate's *only* text-system contact point — it hands the
//!   bytes to the text system and verifies the registration.

use std::borrow::Cow;

use gpui::TextSystem;

/// The family name gpui reserves for the platform UI font.
///
/// Every face this module falls back to when a platform-specific name would be a
/// guess uses it, because it is the one family that always resolves.
pub const SYSTEM_UI_FONT: &str = ".SystemUIFont";

/// One fallback candidate: a family label plus an absolute font path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    /// Human-readable family name, which is also the name gpui registers under.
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
    /// Nothing readable exists → keep the framework defaults.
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
    /// A system font was registered with the text system.
    Extended {
        /// The family that was added.
        family: &'static str,
    },
    /// The framework's default faces stay in charge, with the reason.
    Builtin {
        /// Why nothing was added (`no-candidate`, `unreadable`, …).
        reason: &'static str,
    },
}

/// What the platform has to offer as a display face, decided without gpui.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A readable font: the family it declares and its bytes.
    Font {
        /// The family name to register under.
        family: &'static str,
        /// The file contents.
        bytes: Vec<u8>,
    },
    /// Nothing usable exists, with the reason to report.
    Builtin {
        /// Why nothing was found.
        reason: &'static str,
    },
}

/// Resolves the fallback font for one platform: the first candidate that exists
/// *and* reads.
///
/// Pure by construction — `exists` / `read` are injected, so the missing-file and
/// unreadable-file branches are covered on any host without touching a filesystem
/// (§10.5). This is the decision half of the chain; [`install`] is the only
/// consumer that needs a text system.
#[must_use]
pub fn bundled(
    os: &str,
    mut exists: impl FnMut(&str) -> bool,
    mut read: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Source {
    let Resolution::Found(index) = resolve(os, |candidate| exists(candidate.path)) else {
        return Source::Builtin {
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
        return Source::Builtin {
            reason: "font fallback candidate could not be read",
        };
    };
    Source::Font {
        family: candidate.family,
        bytes,
    }
}

/// The monospace family to request on one platform.
///
/// gpui exposes no monospace face of its own, so a code listing has to name one.
/// The same §10.5 discipline applies: only families the named OS ships are
/// listed, and an unknown host gets the system UI font instead of a guess.
#[must_use]
pub fn mono_family(os: &str) -> &'static str {
    if os.eq_ignore_ascii_case("macos") {
        "Menlo"
    } else if os.eq_ignore_ascii_case("windows") {
        "Consolas"
    } else if os.eq_ignore_ascii_case("linux") {
        "DejaVu Sans Mono"
    } else {
        SYSTEM_UI_FONT
    }
}

/// Registers the fallback font with gpui's text system.
///
/// The one framework contact point of this module. A font that cannot be read,
/// cannot be registered or does not show up under the expected family name
/// degrades to [`Installed::Builtin`] instead of failing the frame — a missing
/// display face is a glyph-quality problem, never a reason to lose the window
/// (§10.5).
///
/// Registration is verified against the text system's font list because
/// font-kit keys a face by the name *inside* the file: a `.ttc` whose declared
/// family differs from our label would otherwise silently buy nothing.
pub fn install(
    text_system: &TextSystem,
    os: &str,
    exists: impl FnMut(&str) -> bool,
    read: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Installed {
    // `bundled` already logged and named the reason; report it verbatim.
    let (family, bytes) = match bundled(os, exists, read) {
        Source::Font { family, bytes } => (family, bytes),
        Source::Builtin { reason } => return Installed::Builtin { reason },
    };
    let bytes: Cow<'static, [u8]> = Cow::Owned(bytes);
    if let Err(error) = text_system.add_fonts(vec![bytes]) {
        tracing::warn!(
            event_category = "ui",
            component = "desktop",
            font = family,
            %error,
            "font fallback could not be registered"
        );
        return Installed::Builtin {
            reason: "font fallback could not be registered",
        };
    }
    let registered = text_system
        .all_font_names()
        .iter()
        .any(|name| name.eq_ignore_ascii_case(family));
    if !registered {
        tracing::warn!(
            event_category = "ui",
            component = "desktop",
            font = family,
            "font fallback registered under an unexpected family name"
        );
        return Installed::Builtin {
            reason: "font fallback registered under a different family name",
        };
    }
    Installed::Extended { family }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_framework_surface_stays_confined_to_font_registration() {
        // This module used to be a *registered exception* (it configured an egui
        // `Context`). It is no longer: it may name `TextSystem` at exactly one
        // contact point and must not be able to name a window, an element or a
        // frame at all — the boundary is now structural, not permitted.
        let source = include_str!("fonts.rs");
        let code = source
            .split("#[cfg(test)]")
            .next()
            .expect("the module body precedes its tests");
        // Literals are blanked first: `C:\Windows\Fonts` is the *point* of this
        // module, and the guard is about names the code can call, not text it
        // carries.
        let code = strip_string_literals(code);
        for forbidden in [
            "eframe",
            "egui",
            "gpui::Window",
            "Window",
            "div(",
            "fn render",
            "Context<",
            ".button(",
        ] {
            assert!(
                !code.contains(forbidden),
                "fonts.rs must not use {forbidden}"
            );
        }
        assert!(
            code.contains("TextSystem"),
            "registering the fallback chain is the point of this module"
        );
        assert_eq!(
            code.matches("add_fonts").count(),
            1,
            "exactly one framework contact point is allowed"
        );
    }

    /// The source with every string literal's contents removed, keeping the
    /// quotes so the rest of the text stays aligned.
    fn strip_string_literals(source: &str) -> String {
        let mut out = String::with_capacity(source.len());
        let mut inside = false;
        let mut escaped = false;
        for ch in source.chars() {
            if inside {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    inside = false;
                    out.push('"');
                }
                continue;
            }
            if ch == '"' {
                inside = true;
            }
            out.push(ch);
        }
        out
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
    fn bundled_reads_the_first_candidate_and_keeps_the_family_label() {
        // The decision half is testable with no filesystem and no text system.
        let declared = candidates("macos")
            .iter()
            .find(|candidate| candidate.path.ends_with("PingFang.ttc"))
            .expect("PingFang is offered on macOS")
            .path
            .to_owned();
        let source = bundled(
            "macos",
            |path| path.ends_with("PingFang.ttc"),
            |path| Some(vec![b'x'; path.len()]),
        );
        match source {
            Source::Font { family, bytes } => {
                assert_eq!(family, "PingFang SC");
                // The bytes come from reading *that* path: what the existence
                // predicate accepted is what `read` is handed, not a neighbour.
                assert_eq!(bytes.len(), declared.len(), "read {declared}");
            }
            Source::Builtin { reason } => unreachable!("expected a font, got {reason}"),
        }
        // Preference order wins: the second candidate is picked only when the
        // first is absent.
        let second = bundled(
            "windows",
            |path| path.contains("simhei"),
            |_| Some(vec![0u8; 4]),
        );
        assert_eq!(
            second,
            Source::Font {
                family: "SimHei",
                bytes: vec![0u8; 4]
            }
        );
    }

    #[test]
    fn bundled_degrades_to_builtin_on_every_miss() {
        // Unknown platform, nothing present, present but unreadable — each must
        // name its own reason so the UI can report why CJK may look plain.
        assert_eq!(
            bundled("freebsd", |_| true, |_| Some(vec![1])),
            Source::Builtin {
                reason: "no system CJK font found; using bundled fonts"
            }
        );
        assert_eq!(
            bundled("linux", |_| false, |_| Some(vec![1])),
            Source::Builtin {
                reason: "no system CJK font found; using bundled fonts"
            }
        );
        assert_eq!(
            bundled("macos", |_| true, |_| None),
            Source::Builtin {
                reason: "font fallback candidate could not be read"
            }
        );
    }

    #[test]
    fn mono_family_names_only_what_the_os_ships() {
        assert_eq!(mono_family("macos"), "Menlo");
        assert_eq!(mono_family("windows"), "Consolas");
        assert_eq!(mono_family("linux"), "DejaVu Sans Mono");
        // §10.5: no assumption for an unlisted host, so the system face is used.
        assert_eq!(mono_family("freebsd"), SYSTEM_UI_FONT);
    }
}
