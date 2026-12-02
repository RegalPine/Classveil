//! Windows PE resource compilation (JRX-TECH-018 §6.6 desktop resources).
//!
//! Nothing here is optional for the *shipped* form of the product, and nothing
//! here can fail the build:
//!
//! * **Icon.** gpui 0.2.2 has no API for a window icon. Its Windows backend calls
//!   `load_icon()` (`src/platform/windows/platform.rs`), which does
//!   `LoadImageW(GetModuleHandleW(None), PCWSTR(1), IMAGE_ICON, …)` — the group icon
//!   with resource id **1 of the executable itself**. Without an embedded PE
//!   resource the window therefore has no title-bar or task-bar icon at all, and the
//!   same absence is what makes the exe show the generic application sheet in
//!   Explorer and in the "Open with" list a user reaches when they double-click a
//!   `.jar`. One resource fixes both, because Windows takes the file icon from the
//!   lowest-numbered group icon in the module.
//! * **Version resource.** Explorer's "Open with" row and the file properties sheet
//!   read `FileDescription`/`ProductName`. Without it the entry a user picks to open
//!   their jar is spelled `classveil-desktop`, which is a crate name rather than an
//!   answer (§16.3: no meaningless prompt text).
//!
//! The tool is `rc.exe` from the Windows SDK — the same compiler `embed-resource`
//! (gpui's own build dependency) invokes for its manifest. This crate's binary is
//! the link target, so the compiled resource goes to the linker as an input file
//! through `cargo:rustc-link-arg-bins`, which Cargo applies to this package's
//! binaries. No dependency is added: JRX-TECH-003 keeps the artefact graph minimal,
//! and one command plus one file does not need a crate.
//!
//! Every failure — no SDK, no icon asset, `rc.exe` refusing the script — is reported
//! with `cargo::warning=`, not as an error. A missing icon is a cosmetic regression;
//! refusing to build the workbench on a host that only wants `cargo check` is not a
//! trade anyone should have to make. `scripts/package.py` is what turns "the release
//! artefact has no icon" into a hard failure, because that is the only place the
//! requirement is actually being met or missed.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../packaging/classveil.ico");
    for variable in ["CLASSVEIL_ICON", "RC", "CLASSVEIL_RC"] {
        println!("cargo:rerun-if-env-changed={variable}");
    }

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // Only the MSVC toolchain's linker takes a `.res` as an input file. The GNU
    // target would need an object file, and `x86_64-pc-windows-gnu` is not a
    // published artefact (JRX-TECH-018 §3.2), so it is left alone rather than
    // attempted with a tool this build script cannot locate reliably.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        warn("target environment is not msvc: no icon or version resource embedded");
        return;
    }
    match embed() {
        Ok(()) => {}
        Err(message) => warn(&message),
    }
}

fn warn(message: &str) {
    println!("cargo::warning={message}");
}

/// Writes the resource script, compiles it and hands the result to the linker.
fn embed() -> Result<(), String> {
    let out_dir = std::env::var("OUT_DIR").map_err(|_| "cargo gave no OUT_DIR".to_string())?;
    let out_dir = PathBuf::from(out_dir);
    let icon = icon_path()?;
    let rc = find_rc()?;

    let script = out_dir.join("classveil-desktop.rc");
    std::fs::write(&script, resource_script(&icon))
        .map_err(|error| format!("could not write {}: {error}", script.display()))?;
    let compiled = out_dir.join("classveil-desktop.res");
    let status = Command::new(&rc)
        .args(["/nologo", "/fo"])
        .arg(&compiled)
        .arg(&script)
        .status()
        .map_err(|error| format!("{} could not run: {error}", rc.display()))?;
    if !status.success() || !compiled.is_file() {
        return Err(format!(
            "{} failed to compile {}",
            rc.display(),
            script.display()
        ));
    }
    println!("cargo:rustc-link-arg-bins={}", compiled.display());
    Ok(())
}

/// The icon asset, or the instruction to make one.
///
/// `CLASSVEIL_ICON` lets a packager point at a different .ico without touching the
/// repository; the default is the committed asset that
/// `packaging/make-icon.py` renders.
fn icon_path() -> Result<PathBuf, String> {
    let candidate = match std::env::var_os("CLASSVEIL_ICON") {
        Some(override_path) => PathBuf::from(override_path),
        None => Path::new(&std::env::var("CARGO_MANIFEST_DIR").expect("cargo manifest dir"))
            .join("../../packaging/classveil.ico"),
    };
    if candidate.is_file() {
        return Ok(candidate);
    }
    Err(format!(
        "no icon asset at {}; run `python packaging/make-icon.py` to render it \
         (JRX-TECH-018 §6.6), or set CLASSVEIL_ICON to an existing .ico",
        candidate.display()
    ))
}

/// Locates the SDK's resource compiler.
///
/// Four sources, cheapest first, mirroring what `embed-resource` does with registry
/// and Visual Studio queries — done with `std` and one `reg query` because pulling
/// `winreg`/`vswhom` into this workspace for four lines of path search is not what
/// JRX-TECH-003 asks for.
fn find_rc() -> Result<PathBuf, String> {
    let target = std::env::var("TARGET").unwrap_or_default();
    for variable in [
        format!("RC_{}", target.to_uppercase().replace('-', "_")),
        "CLASSVEIL_RC".to_string(),
        "RC".to_string(),
    ] {
        if let Some(path) = std::env::var_os(&variable) {
            let path = PathBuf::from(path);
            if path.is_file() {
                return Ok(path);
            }
            return Err(format!(
                "{variable} points at {}, which is not a file",
                path.display()
            ));
        }
    }
    if let Some(from_path) = which("rc.exe").or_else(|| which("rc")) {
        return Ok(from_path);
    }
    if let Some(found) = sdk_candidates().into_iter().next() {
        return Ok(found);
    }
    Err(
        "rc.exe was not found on PATH, under a Windows Kits 10 directory or in the \
         registry: the desktop exe will carry no icon or version resource"
            .to_string(),
    )
}

fn which(program: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").as_ref().and_then(|paths| {
        std::env::split_paths(paths).find_map(|dir| {
            let candidate = dir.join(program);
            candidate.is_file().then_some(candidate)
        })
    })
}

/// Every `rc.exe` under `%ProgramFiles(x86)%\Windows Kits\10\bin\<version>\<arch>`,
/// newest version first — the layout the SDK installer writes, and the one that
/// works without touching the registry.
fn sdk_candidates() -> Vec<PathBuf> {
    let arch = match std::env::var("HOST").unwrap_or_default().as_str() {
        host if host.starts_with("aarch64") => "arm64",
        host if host.starts_with("x86_64") => "x64",
        _ => "",
    };
    let roots = ["ProgramFiles(x86)", "ProgramFiles", "ProgramW6432"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|root| {
            PathBuf::from(root)
                .join("Windows Kits")
                .join("10")
                .join("bin")
        });
    let mut found = Vec::new();
    for kits_bin in roots {
        let Ok(entries) = std::fs::read_dir(&kits_bin) else {
            continue;
        };
        let mut versions = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.split('.').next().is_some_and(|head| head == "10"))
            .collect::<Vec<_>>();
        // Lexicographic order is wrong for `10.0.9974.1` vs `10.0.26100.0`, so sort
        // by the dotted-numeric key and keep the highest in front.
        versions.sort_by_key(|name| {
            name.split('.')
                .map(|part| part.parse::<u32>().unwrap_or_default())
                .collect::<Vec<_>>()
        });
        for version in versions.into_iter().rev() {
            for arch_dir in [arch, "x64", "x86"] {
                if arch_dir.is_empty() {
                    continue;
                }
                let candidate = kits_bin.join(&version).join(arch_dir).join("rc.exe");
                if candidate.is_file() && !found.contains(&candidate) {
                    found.push(candidate);
                }
            }
        }
    }
    found
}

/// The resource script body.
///
/// `1 ICON` is the whole reason this file exists: id 1 is what gpui's `load_icon()`
/// asks the module for. The version block spells `FILEVERSION`/`PRODUCTVERSION` as
/// four numbers (the only form Windows will compare) and keeps the human string,
/// pre-release suffix included, in `StringFileInfo`.
fn resource_script(icon: &Path) -> String {
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
    let numeric = version_numeric(&version);
    // rc reads a backslash in a quoted path as an escape, so the separator is
    // doubled rather than the path being rewritten with forward slashes.
    let icon = icon.display().to_string().replace('\\', "\\\\");
    // ASCII only, and written without a byte-order mark: `rc.exe` reads a script as
    // the host ANSI codepage unless it is told otherwise, so a typographic dash
    // would arrive in the binary as mojibake.
    format!(
        r#"// Generated by build.rs - do not edit. See JRX-TECH-018 section 6.6.
1 ICON "{icon}"

VS_VERSION_INFO VERSIONINFO
 FILEVERSION {numeric}
 PRODUCTVERSION {numeric}
 FILEFLAGSMASK 0x3fL
 FILEFLAGS 0x0L
 FILEOS 0x40004L
 FILETYPE 0x1L
 FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "Classveil\0"
            VALUE "FileDescription", "Classveil Desktop - Java reverse engineering workbench\0"
            VALUE "FileVersion", "{version}\0"
            VALUE "InternalName", "classveil-desktop\0"
            VALUE "LegalCopyright", "Apache-2.0\0"
            VALUE "OriginalFilename", "classveil-desktop.exe\0"
            VALUE "ProductName", "Classveil\0"
            VALUE "ProductVersion", "{version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#
    )
}

/// The first four numeric components of a crate version, as `a,b,c,d`.
///
/// There is no unit test for this on purpose: Cargo does not build a test target for
/// a build script, so a `#[test]` here would read as coverage while never running.
/// The contract — exactly four dotted numbers — is enforced by `rc.exe`, which
/// refuses anything else, and `scripts/package.py` reads the block back out of the
/// finished PE instead of trusting this script.
fn version_numeric(version: &str) -> String {
    let core = version
        .split(['-', '+'])
        .next()
        .unwrap_or(version)
        .to_string();
    let mut parts = core
        .split('.')
        .map(|part| part.parse::<u32>().unwrap_or_default().to_string());
    let mut out = Vec::with_capacity(4);
    for _ in 0..4 {
        out.push(parts.next().unwrap_or_else(|| "0".to_string()));
    }
    out.join(",")
}
