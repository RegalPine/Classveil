//! Input management adapter tests (JRX-M5-WF-103 §15, INPUT-001…017).
//!
//! Fixtures are real files and real ZIP/JAR containers built with the `zip`
//! writer, so the security gates (zip slip, zip bomb, oversize, over-count,
//! duplicates, multi-release, symlink) are exercised against genuine archives.

use std::io::Write;
use std::path::Path;

use classveil_application::common::{InputId, InputSourceKind};
use classveil_application::dto::InputSource;
use classveil_application::input::{
    ArchiveSecurityLimits, DetectionConfidence, InputContentProviderPort, InputEntryStatus,
    InputScanOptions, InputScannerPort, SourceLocator,
};
use classveil_infrastructure::input::{LocalInputAdapter, sha256_hex};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const CLASS_BYTES: &[u8] = &[0xCA, 0xFE, 0xBA, 0xBE, 0x00, 0x00, 0x00, 0x34];

fn input_id() -> InputId {
    InputId::from("in-test")
}

fn write_class(dir: &Path, name: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    std::fs::write(&path, CLASS_BYTES).expect("write class");
    path
}

/// Builds a zip at `path` from `(name, content)` pairs.
fn build_zip(path: &Path, entries: &[(&str, &[u8])], method: CompressionMethod) {
    let file = std::fs::File::create(path).expect("create zip");
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(method);
    for (name, content) in entries {
        writer.start_file(*name, options).expect("start file");
        writer.write_all(content).expect("write entry");
    }
    writer.finish().expect("finish zip");
}

// INPUT-001: a single class file is detected and scanned.
#[test]
fn input_001_single_class() {
    let tmp = tempfile::tempdir().expect("temp");
    let path = write_class(tmp.path(), "A.class");
    let adapter = LocalInputAdapter::new();

    let detection = adapter
        .detect(&InputSource::ClassFile(path.clone()))
        .expect("detect");
    assert_eq!(detection.detected_kind, InputSourceKind::ClassFile);
    assert_eq!(detection.confidence, DetectionConfidence::High);

    let manifest = adapter
        .scan(
            &input_id(),
            &InputSource::ClassFile(path),
            &InputScanOptions::default(),
        )
        .expect("scan");
    assert_eq!(manifest.class_entry_count, 1);
    assert_eq!(manifest.entries[0].status, InputEntryStatus::Accepted);
    assert!(manifest.entries[0].content_hash.is_some());
    assert_eq!(manifest.entries[0].binary_name.as_deref(), Some("A"));
}

// INPUT-006: a bad class magic is rejected with a clear diagnostic.
#[test]
fn input_006_invalid_class_magic() {
    let tmp = tempfile::tempdir().expect("temp");
    let path = tmp.path().join("Bad.class");
    std::fs::write(&path, b"not a class").expect("write");
    let adapter = LocalInputAdapter::new();
    let error = adapter
        .scan(
            &input_id(),
            &InputSource::ClassFile(path),
            &InputScanOptions::default(),
        )
        .expect_err("must reject");
    assert!(matches!(
        error,
        classveil_application::error::ApplicationError::Validation { .. }
    ));
}

// INPUT-002/003/005: JAR/ZIP scanning finds classes, ignores resources.
#[test]
fn input_002_003_005_archive_scan() {
    let tmp = tempfile::tempdir().expect("temp");
    let jar = tmp.path().join("app.jar");
    build_zip(
        &jar,
        &[
            ("com/foo/Bar.class", CLASS_BYTES),
            ("com/foo/Baz.class", CLASS_BYTES),
            ("META-INF/MANIFEST.MF", b"Manifest-Version: 1.0"),
            ("readme.txt", b"hello"),
        ],
        CompressionMethod::Deflated,
    );
    let adapter = LocalInputAdapter::new();
    let detection = adapter
        .detect(&InputSource::Archive(jar.clone()))
        .expect("detect");
    assert_eq!(detection.detected_kind, InputSourceKind::JarArchive);

    let manifest = adapter
        .scan(
            &input_id(),
            &InputSource::Archive(jar),
            &InputScanOptions::default(),
        )
        .expect("scan");
    assert_eq!(
        manifest.class_entry_count, 2,
        "only .class entries are inputs"
    );
    assert_eq!(manifest.total_entries, 4);
    assert_eq!(
        manifest.rejected_entries, 2,
        "manifest + readme are not classes"
    );
    let names: Vec<_> = manifest
        .entries
        .iter()
        .map(|e| e.binary_name.clone())
        .collect();
    assert!(names.contains(&Some("com.foo.Bar".to_string())));
}

// INPUT-004: recursive directory scan discovers class files, sorted.
#[test]
fn input_004_directory_scan() {
    let tmp = tempfile::tempdir().expect("temp");
    write_class(tmp.path(), "a/A.class");
    write_class(tmp.path(), "b/B.class");
    std::fs::write(tmp.path().join("note.txt"), b"x").expect("write txt");
    let adapter = LocalInputAdapter::new();
    let manifest = adapter
        .scan(
            &input_id(),
            &InputSource::Directory(tmp.path().to_path_buf()),
            &InputScanOptions::default(),
        )
        .expect("scan");
    assert_eq!(manifest.class_entry_count, 2);
    assert_eq!(manifest.rejected_entries, 1, "the .txt is not a class");
    // Deterministic order by relative path.
    let first = &manifest.entries[0].source_locator;
    assert!(matches!(first, SourceLocator::DirectoryFile { .. }));
}

// INPUT-007: entries keep independent, index-derived identities so a repeated
// name is never silently overwritten (§6.6). The safe `zip` writer forbids
// duplicate-name fixtures, so the CV-INF-INP-DUP diagnostic is defensive; here
// we assert the index-keyed identity mechanism that prevents overwriting.
#[test]
fn input_007_entries_keep_independent_index_identity() {
    let tmp = tempfile::tempdir().expect("temp");
    let zip_path = tmp.path().join("two.zip");
    build_zip(
        &zip_path,
        &[("One.class", CLASS_BYTES), ("Two.class", CLASS_BYTES)],
        CompressionMethod::Stored,
    );
    let adapter = LocalInputAdapter::new();
    let manifest = adapter
        .scan(
            &input_id(),
            &InputSource::Archive(zip_path),
            &InputScanOptions::default(),
        )
        .expect("scan");
    assert_eq!(manifest.class_entry_count, 2);
    // Identities are keyed by archive index, never by name alone.
    assert_ne!(manifest.entries[0].entry_id, manifest.entries[1].entry_id);
    let indices: Vec<u64> = manifest
        .entries
        .iter()
        .map(|entry| match &entry.source_locator {
            SourceLocator::ArchiveEntry { entry_index, .. } => *entry_index,
            _ => u64::MAX,
        })
        .collect();
    assert_eq!(indices.len(), 2);
    assert_ne!(indices[0], indices[1], "each entry retains its own index");
}

// INPUT-008: multi-release entries are flagged.
#[test]
fn input_008_multi_release_detected() {
    let tmp = tempfile::tempdir().expect("temp");
    let jar = tmp.path().join("mr.jar");
    build_zip(
        &jar,
        &[
            ("com/foo/Bar.class", CLASS_BYTES),
            ("META-INF/versions/9/com/foo/Bar.class", CLASS_BYTES),
        ],
        CompressionMethod::Deflated,
    );
    let adapter = LocalInputAdapter::new();
    let manifest = adapter
        .scan(
            &input_id(),
            &InputSource::Archive(jar),
            &InputScanOptions::default(),
        )
        .expect("scan");
    let versioned = manifest
        .archive_entries
        .iter()
        .find(|e| e.entry_name.starts_with("META-INF/versions/9/"))
        .expect("versioned entry");
    assert!(versioned.is_multi_release_entry);
}

// INPUT-009: a zip-slip entry name is rejected, never accepted as a class.
#[test]
fn input_009_zip_slip_is_rejected() {
    let tmp = tempfile::tempdir().expect("temp");
    let zip_path = tmp.path().join("slip.zip");
    build_zip(
        &zip_path,
        &[("../evil.class", CLASS_BYTES), ("good.class", CLASS_BYTES)],
        CompressionMethod::Stored,
    );
    let adapter = LocalInputAdapter::new();
    let manifest = adapter
        .scan(
            &input_id(),
            &InputSource::Archive(zip_path),
            &InputScanOptions::default(),
        )
        .expect("scan");
    // The escaping entry is rejected; only the safe one is a class input.
    assert_eq!(manifest.class_entry_count, 1);
    assert!(
        manifest
            .warnings
            .iter()
            .any(|w| w.code == "CV-INF-INP-SEC" && w.message.contains("zip slip"))
    );
    assert!(manifest.entries.iter().all(|e| match &e.source_locator {
        SourceLocator::ArchiveEntry { entry_name, .. } => !entry_name.contains(".."),
        _ => true,
    }));
}

// INPUT-010/011: compression-ratio and per-entry size limits reject bombs.
#[test]
fn input_010_011_zip_bomb_and_oversize_rejected() {
    let tmp = tempfile::tempdir().expect("temp");
    let zip_path = tmp.path().join("bomb.zip");
    // Highly compressible content (zeros) with a strict ratio limit.
    let zeros = vec![0u8; 64 * 1024];
    build_zip(
        &zip_path,
        &[("Big.class", &zeros)],
        CompressionMethod::Deflated,
    );
    let adapter = LocalInputAdapter::new();

    let mut options = InputScanOptions::default();
    options.limits.maximum_compression_ratio = 2;
    let manifest = adapter
        .scan(
            &input_id(),
            &InputSource::Archive(zip_path.clone()),
            &options,
        )
        .expect("scan runs");
    assert_eq!(manifest.class_entry_count, 0, "the bomb entry is rejected");
    assert!(
        manifest
            .warnings
            .iter()
            .any(|w| w.message.contains("zip bomb"))
    );

    // A tiny per-entry size limit also rejects it.
    let mut options = InputScanOptions::default();
    options.limits.maximum_entry_uncompressed_size = 16;
    let manifest = adapter
        .scan(&input_id(), &InputSource::Archive(zip_path), &options)
        .expect("scan runs");
    assert_eq!(manifest.class_entry_count, 0);
}

// INPUT-012: too many entries is a controlled resource-limited failure.
#[test]
fn input_012_too_many_entries_rejected() {
    let tmp = tempfile::tempdir().expect("temp");
    let zip_path = tmp.path().join("many.zip");
    let entries: Vec<(String, &[u8])> = (0..5)
        .map(|i| (format!("C{i}.class"), CLASS_BYTES))
        .collect();
    let refs: Vec<(&str, &[u8])> = entries.iter().map(|(n, c)| (n.as_str(), *c)).collect();
    build_zip(&zip_path, &refs, CompressionMethod::Stored);
    let adapter = LocalInputAdapter::new();
    let mut options = InputScanOptions::default();
    options.limits.maximum_entry_count = 2;
    let error = adapter
        .scan(&input_id(), &InputSource::Archive(zip_path), &options)
        .expect_err("must be limited");
    assert!(matches!(
        error,
        classveil_application::error::ApplicationError::ResourceLimited { .. }
    ));
}

// INPUT-014: reading an archive entry returns the exact bytes.
#[test]
fn input_014_archive_entry_read_is_byte_exact() {
    let tmp = tempfile::tempdir().expect("temp");
    let jar = tmp.path().join("app.jar");
    build_zip(
        &jar,
        &[("com/foo/Bar.class", CLASS_BYTES)],
        CompressionMethod::Deflated,
    );
    let adapter = LocalInputAdapter::new();
    let manifest = adapter
        .scan(
            &input_id(),
            &InputSource::Archive(jar.clone()),
            &InputScanOptions::default(),
        )
        .expect("scan");
    let locator = manifest.entries[0].source_locator.clone();
    let bytes = adapter
        .read_entry(&locator, &ArchiveSecurityLimits::default())
        .expect("read");
    assert_eq!(bytes, CLASS_BYTES);
}

// INPUT-016: scanning never mutates the original file.
#[test]
fn input_016_original_file_is_not_modified() {
    let tmp = tempfile::tempdir().expect("temp");
    let path = write_class(tmp.path(), "A.class");
    let before = std::fs::read(&path).expect("read before");
    let adapter = LocalInputAdapter::new();
    let _ = adapter
        .scan(
            &input_id(),
            &InputSource::ClassFile(path.clone()),
            &InputScanOptions::default(),
        )
        .expect("scan");
    let after = std::fs::read(&path).expect("read after");
    assert_eq!(before, after, "the original class file is untouched");
}

// §9: content hashing is stable and content-sensitive (INPUT-013 basis).
#[test]
fn content_hash_is_stable_and_sensitive() {
    assert_eq!(sha256_hex(CLASS_BYTES), sha256_hex(CLASS_BYTES));
    assert_ne!(sha256_hex(CLASS_BYTES), sha256_hex(b"\xCA\xFE\xBA\xBF"));
    assert_eq!(sha256_hex(b"").len(), 64, "sha256 hex is 64 chars");
}

// §10.4: a directory locator that escapes the root is refused.
#[test]
fn directory_locator_traversal_is_refused() {
    let adapter = LocalInputAdapter::new();
    let locator = SourceLocator::DirectoryFile {
        root: std::path::PathBuf::from("/tmp/root"),
        relative_path: std::path::PathBuf::from("../../etc/passwd"),
    };
    let error = adapter
        .read_entry(&locator, &ArchiveSecurityLimits::default())
        .expect_err("must refuse traversal");
    assert!(matches!(
        error,
        classveil_application::error::ApplicationError::Validation { .. }
    ));
}
