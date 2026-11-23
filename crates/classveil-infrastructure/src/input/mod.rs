//! Input management adapters (JRX-M5-WF-103 §4–§10).
//!
//! Implements the application `InputScannerPort` and `InputContentProviderPort`
//! over the local filesystem and ZIP/JAR containers. This layer only discovers,
//! validates, hashes and delivers raw class bytes; it never parses class
//! structure (M1's job). Archive reading is streaming and bounded by
//! `ArchiveSecurityLimits` — the whole container is never loaded into memory and
//! entries are never extracted to disk (§8.3, §10.4).

use std::fs::File;
use std::io::Read;
use std::path::{Component, Path};

use classveil_application::common::{InputId, InputSourceKind};
use classveil_application::dto::InputSource;
use classveil_application::error::ApplicationError;
use classveil_application::input::{
    ArchiveEntryMetadata, ArchiveSecurityLimits, ContentHash, DetectionConfidence, HashAlgorithm,
    InputContentProviderPort, InputDetectionResult, InputDiagnostic, InputEntry, InputEntryId,
    InputEntryStatus, InputManifest, InputScanOptions, InputScannerPort, SourceLocator,
};
use sha2::{Digest, Sha256};

/// Java class-file magic `CAFEBABE`.
const CLASS_MAGIC: [u8; 4] = [0xCA, 0xFE, 0xBA, 0xBE];
/// ZIP local-file-header magic `PK\x03\x04`.
const ZIP_MAGIC: [u8; 4] = [0x50, 0x4B, 0x03, 0x04];
/// Empty-archive ZIP magic `PK\x05\x06`.
const ZIP_EMPTY_MAGIC: [u8; 4] = [0x50, 0x4B, 0x05, 0x06];
/// Unix symlink file-type bits.
const S_IFLNK: u32 = 0o120_000;

fn resource_limited(reason: impl Into<String>) -> ApplicationError {
    ApplicationError::ResourceLimited {
        reason: reason.into(),
    }
}

fn diagnostic(code: &str, message: impl Into<String>, warning: bool) -> InputDiagnostic {
    InputDiagnostic {
        code: code.into(),
        message: message.into(),
        warning,
    }
}

/// Computes a SHA-256 content hash (§9).
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn content_hash(bytes: &[u8]) -> ContentHash {
    ContentHash {
        algorithm: HashAlgorithm::Sha256,
        value: sha256_hex(bytes),
    }
}

/// Streams a file's SHA-256 without loading it whole (§14.3), bounded by `max`.
fn hash_file_bounded(path: &Path, max: u64) -> Result<(ContentHash, u64), ApplicationError> {
    let mut file = File::open(path).map_err(|source| ApplicationError::Storage {
        operation: "input.open".into(),
        source: Box::new(source),
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 8192];
    let mut total = 0u64;
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|source| ApplicationError::Storage {
                operation: "input.read".into(),
                source: Box::new(source),
            })?;
        if read == 0 {
            break;
        }
        total += read as u64;
        if total > max {
            return Err(resource_limited(format!(
                "input exceeds the maximum size of {max} bytes"
            )));
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    let value = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok((
        ContentHash {
            algorithm: HashAlgorithm::Sha256,
            value,
        },
        total,
    ))
}

/// Derives a JVM binary name from a class-ish path (`com/foo/Bar.class`).
fn binary_name_from(relative: &str) -> Option<String> {
    let trimmed = relative.strip_suffix(".class")?;
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.replace('/', "."))
}

/// A path is safe when it is relative and has no `..` component (§7.3, §8.1).
fn is_safe_relative(name: &str) -> bool {
    let path = Path::new(name);
    if path.is_absolute() {
        return false;
    }
    !path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
}

/// The concrete input scanner/content provider.
#[derive(Debug, Default, Clone, Copy)]
pub struct LocalInputAdapter;

impl LocalInputAdapter {
    /// Creates the adapter.
    pub fn new() -> Self {
        Self
    }

    fn read_header(path: &Path) -> Result<[u8; 4], ApplicationError> {
        let mut file = File::open(path).map_err(|source| ApplicationError::Storage {
            operation: "input.open".into(),
            source: Box::new(source),
        })?;
        let mut header = [0u8; 4];
        let read = file
            .read(&mut header)
            .map_err(|source| ApplicationError::Storage {
                operation: "input.read".into(),
                source: Box::new(source),
            })?;
        if read < 4 {
            // Too short to carry any recognized magic; report zeros so the
            // caller classifies it as neither class nor zip.
            return Ok([0u8; 4]);
        }
        Ok(header)
    }

    fn scan_class_file(
        &self,
        input_id: &InputId,
        path: &Path,
        options: &InputScanOptions,
    ) -> Result<InputManifest, ApplicationError> {
        let warnings = Vec::new();
        let header = Self::read_header(path)?;
        if header != CLASS_MAGIC {
            return Err(ApplicationError::Validation {
                reason: "file is not a Java class file (bad CAFEBABE magic)".into(),
            });
        }
        let size = path
            .metadata()
            .map_err(|source| ApplicationError::Storage {
                operation: "input.metadata".into(),
                source: Box::new(source),
            })?
            .len();
        if size > options.limits.maximum_entry_uncompressed_size {
            return Err(resource_limited("class file exceeds the maximum size"));
        }
        let (hash, _) = hash_file_bounded(path, options.limits.maximum_entry_uncompressed_size)?;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let entry = InputEntry {
            entry_id: InputEntryId(format!("{input_id}#0")),
            input_id: input_id.clone(),
            source_locator: SourceLocator::StandaloneFile {
                path: path.to_path_buf(),
            },
            binary_name: binary_name_from(&name),
            content_size: size,
            content_hash: Some(hash.clone()),
            status: InputEntryStatus::Accepted,
        };
        Ok(InputManifest {
            input_id: input_id.clone(),
            source_hash: Some(hash),
            entries: vec![entry],
            archive_entries: Vec::new(),
            total_entries: 1,
            class_entry_count: 1,
            rejected_entries: 0,
            warnings,
        })
    }

    fn scan_archive(
        &self,
        input_id: &InputId,
        path: &Path,
        options: &InputScanOptions,
    ) -> Result<InputManifest, ApplicationError> {
        let limits = options.limits;
        let archive_size = path
            .metadata()
            .map_err(|source| ApplicationError::Storage {
                operation: "input.metadata".into(),
                source: Box::new(source),
            })?
            .len();
        if archive_size > limits.maximum_archive_size {
            return Err(resource_limited("archive exceeds the maximum size"));
        }
        let (archive_hash, _) = hash_file_bounded(path, limits.maximum_archive_size)?;

        let file = File::open(path).map_err(|source| ApplicationError::Storage {
            operation: "input.open".into(),
            source: Box::new(source),
        })?;
        let mut zip = zip::ZipArchive::new(file).map_err(|source| ApplicationError::Storage {
            operation: "input.archive".into(),
            source: Box::new(source),
        })?;

        let total = zip.len() as u64;
        if total > limits.maximum_entry_count {
            return Err(resource_limited(format!(
                "archive has {total} entries, over the limit of {}",
                limits.maximum_entry_count
            )));
        }

        let mut warnings = Vec::new();
        let mut entries = Vec::new();
        let mut archive_entries = Vec::new();
        let mut seen_names: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut total_uncompressed = 0u64;
        let mut class_count = 0u64;
        let mut rejected = 0u64;

        for index in 0..zip.len() {
            let mut zip_file = zip
                .by_index(index)
                .map_err(|source| ApplicationError::Storage {
                    operation: "input.archive.entry".into(),
                    source: Box::new(source),
                })?;
            let name = zip_file
                .name()
                .map_err(|source| ApplicationError::Storage {
                    operation: "input.archive.entry".into(),
                    source: Box::new(source),
                })?
                .into_owned();
            let uncompressed = zip_file.size();
            let compressed = zip_file.compressed_size();
            let is_dir = zip_file.is_dir();
            let crc32 = Some(zip_file.crc32());

            total_uncompressed = total_uncompressed.saturating_add(uncompressed);
            if total_uncompressed > limits.maximum_total_uncompressed_size {
                return Err(resource_limited(
                    "archive uncompressed total exceeds the limit (possible zip bomb)",
                ));
            }

            let is_class_candidate = !is_dir && name.ends_with(".class");
            let multi_release = name.starts_with("META-INF/versions/");

            // Security gates (§8.1). Rejected entries stay in the manifest but
            // never become class inputs.
            let mut entry_status = InputEntryStatus::Accepted;
            let mut reject_reason: Option<&str> = None;
            if name.len() > limits.maximum_entry_name_length {
                reject_reason = Some("entry name too long");
            } else if !is_safe_relative(&name) || zip_file.enclosed_name().is_none() {
                reject_reason = Some("entry path escapes the archive root (zip slip)");
            } else if zip_file
                .unix_mode()
                .is_some_and(|mode| mode & S_IFLNK == S_IFLNK)
            {
                reject_reason = Some("symlink entry is not followed");
            } else if uncompressed > limits.maximum_entry_uncompressed_size {
                reject_reason = Some("entry exceeds the maximum uncompressed size");
            } else if compressed > 0
                && uncompressed / compressed.max(1) > u64::from(limits.maximum_compression_ratio)
            {
                reject_reason = Some("entry compression ratio exceeds the limit (zip bomb)");
            }
            if reject_reason.is_some() {
                entry_status = InputEntryStatus::Rejected;
            }

            // Duplicate names keep independent identities (§6.6).
            if !seen_names.insert(name.clone()) {
                warnings.push(diagnostic(
                    "CV-INF-INP-DUP",
                    format!("duplicate archive entry '{name}' kept as a separate identity"),
                    true,
                ));
            }

            archive_entries.push(ArchiveEntryMetadata {
                entry_index: index as u64,
                entry_name: name.clone(),
                compressed_size: compressed,
                uncompressed_size: uncompressed,
                crc32,
                is_directory: is_dir,
                is_class_candidate,
                is_multi_release_entry: multi_release && options.detect_multi_release,
            });

            if is_dir || !is_class_candidate {
                if !is_dir && reject_reason.is_none() {
                    // A non-class resource: recorded, not a class input (§6.4).
                    rejected += 1;
                }
                if reject_reason.is_some() {
                    rejected += 1;
                    warnings.push(diagnostic(
                        "CV-INF-INP-SEC",
                        reject_reason.unwrap_or("unsafe"),
                        false,
                    ));
                }
                continue;
            }

            if let Some(reason) = reject_reason {
                rejected += 1;
                warnings.push(diagnostic(
                    "CV-INF-INP-SEC",
                    format!("entry '{name}' rejected: {reason}"),
                    false,
                ));
                continue;
            }

            let entry_hash = if options.calculate_entry_hashes {
                let mut bytes = Vec::new();
                zip_file
                    .by_ref()
                    .take(limits.maximum_entry_uncompressed_size)
                    .read_to_end(&mut bytes)
                    .map_err(|source| ApplicationError::Storage {
                        operation: "input.archive.read".into(),
                        source: Box::new(source),
                    })?;
                Some(content_hash(&bytes))
            } else {
                None
            };

            class_count += 1;
            entries.push(InputEntry {
                entry_id: InputEntryId(format!("{input_id}#{index}")),
                input_id: input_id.clone(),
                source_locator: SourceLocator::ArchiveEntry {
                    archive_path: path.to_path_buf(),
                    entry_name: name.clone(),
                    entry_index: index as u64,
                },
                binary_name: binary_name_from(&name),
                content_size: uncompressed,
                content_hash: entry_hash,
                status: entry_status,
            });
        }

        Ok(InputManifest {
            input_id: input_id.clone(),
            source_hash: Some(archive_hash),
            entries,
            archive_entries,
            total_entries: total,
            class_entry_count: class_count,
            rejected_entries: rejected,
            warnings,
        })
    }

    fn scan_directory(
        &self,
        input_id: &InputId,
        root: &Path,
        options: &InputScanOptions,
    ) -> Result<InputManifest, ApplicationError> {
        let mut warnings = Vec::new();
        let mut entries = Vec::new();
        let mut index = 0u64;
        let mut rejected = 0u64;
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let read = match std::fs::read_dir(&dir) {
                Ok(read) => read,
                Err(error) => {
                    warnings.push(diagnostic(
                        "CV-INF-INP-DIR",
                        format!("cannot read {}: {error}", dir.display()),
                        true,
                    ));
                    continue;
                }
            };
            for entry in read {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        warnings.push(diagnostic(
                            "CV-INF-INP-DIR",
                            format!("entry error: {error}"),
                            true,
                        ));
                        continue;
                    }
                };
                let path = entry.path();
                // Never follow symlinks (§4.4, §7.3).
                if entry
                    .file_type()
                    .map(|kind| kind.is_symlink())
                    .unwrap_or(false)
                {
                    continue;
                }
                if path.is_dir() {
                    if options.recursive {
                        stack.push(path);
                    }
                    continue;
                }
                let is_class = path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("class"));
                if !is_class {
                    rejected += 1;
                    continue;
                }
                if index >= options.limits.maximum_entry_count {
                    return Err(resource_limited("directory has too many class files"));
                }
                let relative = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
                let header = Self::read_header(&path).unwrap_or([0u8; 4]);
                if header != CLASS_MAGIC {
                    rejected += 1;
                    warnings.push(diagnostic(
                        "CV-INF-INP-MAGIC",
                        format!("{} is not a valid class file", relative.display()),
                        true,
                    ));
                    continue;
                }
                let size = path.metadata().map(|m| m.len()).unwrap_or(0);
                if size > options.limits.maximum_entry_uncompressed_size {
                    rejected += 1;
                    warnings.push(diagnostic(
                        "CV-INF-INP-SIZE",
                        format!("{} exceeds the maximum class size", relative.display()),
                        true,
                    ));
                    continue;
                }
                let relative_str = relative.to_string_lossy().replace('\\', "/");
                entries.push(InputEntry {
                    entry_id: InputEntryId(format!("{input_id}#{index}")),
                    input_id: input_id.clone(),
                    source_locator: SourceLocator::DirectoryFile {
                        root: root.to_path_buf(),
                        relative_path: relative.clone(),
                    },
                    binary_name: binary_name_from(&relative_str),
                    content_size: size,
                    content_hash: None,
                    status: InputEntryStatus::Accepted,
                });
                index += 1;
            }
        }
        // Sort by relative path for a deterministic manifest (§4.2).
        entries.sort_by(|a, b| match (&a.source_locator, &b.source_locator) {
            (
                SourceLocator::DirectoryFile {
                    relative_path: a, ..
                },
                SourceLocator::DirectoryFile {
                    relative_path: b, ..
                },
            ) => a.cmp(b),
            _ => std::cmp::Ordering::Equal,
        });
        let class_count = entries.len() as u64;
        Ok(InputManifest {
            input_id: input_id.clone(),
            source_hash: None,
            entries,
            archive_entries: Vec::new(),
            total_entries: class_count + rejected,
            class_entry_count: class_count,
            rejected_entries: rejected,
            warnings,
        })
    }
}

impl InputScannerPort for LocalInputAdapter {
    fn detect(&self, source: &InputSource) -> Result<InputDetectionResult, ApplicationError> {
        let path = source.path();
        if path.is_dir() {
            return Ok(InputDetectionResult {
                detected_kind: InputSourceKind::Directory,
                confidence: DetectionConfidence::High,
                warnings: Vec::new(),
            });
        }
        let header = Self::read_header(path)?;
        let extension_kind = source.kind();
        if header == CLASS_MAGIC {
            return Ok(InputDetectionResult {
                detected_kind: InputSourceKind::ClassFile,
                confidence: DetectionConfidence::High,
                warnings: Vec::new(),
            });
        }
        if header == ZIP_MAGIC || header == ZIP_EMPTY_MAGIC {
            // A valid ZIP; jar-vs-zip refined by extension (§4.3).
            return Ok(InputDetectionResult {
                detected_kind: match extension_kind {
                    InputSourceKind::JarArchive => InputSourceKind::JarArchive,
                    _ => InputSourceKind::ZipArchive,
                },
                confidence: DetectionConfidence::High,
                warnings: Vec::new(),
            });
        }
        // Content disagrees with the extension: trust content, warn (§4.5).
        Ok(InputDetectionResult {
            detected_kind: extension_kind,
            confidence: DetectionConfidence::Low,
            warnings: vec![diagnostic(
                "CV-INF-INP-DETECT",
                "file content does not match a class or zip header",
                true,
            )],
        })
    }

    fn scan(
        &self,
        input_id: &InputId,
        source: &InputSource,
        options: &InputScanOptions,
    ) -> Result<InputManifest, ApplicationError> {
        let detection = self.detect(source)?;
        match detection.detected_kind {
            InputSourceKind::ClassFile => self.scan_class_file(input_id, source.path(), options),
            InputSourceKind::JarArchive | InputSourceKind::ZipArchive => {
                self.scan_archive(input_id, source.path(), options)
            }
            InputSourceKind::Directory => self.scan_directory(input_id, source.path(), options),
        }
    }
}

impl InputContentProviderPort for LocalInputAdapter {
    fn read_entry(
        &self,
        locator: &SourceLocator,
        limits: &ArchiveSecurityLimits,
    ) -> Result<Vec<u8>, ApplicationError> {
        match locator {
            SourceLocator::StandaloneFile { path } => {
                let mut file = File::open(path).map_err(|source| ApplicationError::Storage {
                    operation: "input.read".into(),
                    source: Box::new(source),
                })?;
                let mut bytes = Vec::new();
                file.by_ref()
                    .take(limits.maximum_entry_uncompressed_size)
                    .read_to_end(&mut bytes)
                    .map_err(|source| ApplicationError::Storage {
                        operation: "input.read".into(),
                        source: Box::new(source),
                    })?;
                Ok(bytes)
            }
            SourceLocator::DirectoryFile {
                root,
                relative_path,
            } => {
                // Re-validate the relative path never escapes the root (§7.3).
                if !relative_path.is_relative()
                    || relative_path
                        .components()
                        .any(|c| matches!(c, Component::ParentDir))
                {
                    return Err(ApplicationError::Validation {
                        reason: "directory entry path escapes the root".into(),
                    });
                }
                self.read_entry(
                    &SourceLocator::StandaloneFile {
                        path: root.join(relative_path),
                    },
                    limits,
                )
            }
            SourceLocator::ArchiveEntry {
                archive_path,
                entry_name,
                entry_index,
            } => {
                if !is_safe_relative(entry_name) {
                    return Err(ApplicationError::Validation {
                        reason: "archive entry path escapes the archive root".into(),
                    });
                }
                let file =
                    File::open(archive_path).map_err(|source| ApplicationError::Storage {
                        operation: "input.read".into(),
                        source: Box::new(source),
                    })?;
                let mut zip =
                    zip::ZipArchive::new(file).map_err(|source| ApplicationError::Storage {
                        operation: "input.archive".into(),
                        source: Box::new(source),
                    })?;
                let index =
                    usize::try_from(*entry_index).map_err(|_| ApplicationError::Validation {
                        reason: "archive entry index out of range".into(),
                    })?;
                let mut zip_file =
                    zip.by_index(index)
                        .map_err(|source| ApplicationError::Storage {
                            operation: "input.archive.entry".into(),
                            source: Box::new(source),
                        })?;
                let zip_name = zip_file
                    .name()
                    .map_err(|source| ApplicationError::Storage {
                        operation: "input.archive.entry".into(),
                        source: Box::new(source),
                    })?;
                if zip_name.as_ref() != entry_name.as_str() {
                    return Err(ApplicationError::Validation {
                        reason: "archive entry index does not match the recorded name".into(),
                    });
                }
                if zip_file.size() > limits.maximum_entry_uncompressed_size {
                    return Err(resource_limited("archive entry exceeds the maximum size"));
                }
                let mut bytes = Vec::new();
                zip_file
                    .by_ref()
                    .take(limits.maximum_entry_uncompressed_size)
                    .read_to_end(&mut bytes)
                    .map_err(|source| ApplicationError::Storage {
                        operation: "input.archive.read".into(),
                        source: Box::new(source),
                    })?;
                Ok(bytes)
            }
        }
    }
}
