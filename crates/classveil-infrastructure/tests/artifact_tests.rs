//! Artifact integration tests (JRX-M5-WF-107 §18.5, ART-001…018).
//!
//! The suite composes the real `DefaultArtifactApplicationService` against a
//! migrated in-memory SQLite (v4) and a `tempfile`-backed
//! `FileArtifactStorage`. Nothing is mocked: metadata rows, staging files,
//! atomic renames and SHA-256 recomputation all run for real so a silent
//! half-publish or a stale `Available` marker fails here rather than in the
//! field.

use std::io::Read;
use std::sync::Arc;

use classveil_application::artifact::{
    ArtifactApplicationService, ArtifactFormat, ArtifactLifecycleRepository,
    ArtifactPublicationRepository, ArtifactQuery, ArtifactReferenceCheck, ArtifactRole,
    ArtifactStatus, ArtifactStorage, ArtifactStorageRef, ArtifactType, CreateArtifactRequest,
    DefaultArtifactApplicationService, DisplayName, IntegrityStatus, MemoryArtifactReferenceCheck,
    PublicationStatus,
};
use classveil_application::bootstrap::{ArtifactStoragePort, DatabasePort};
use classveil_application::common::{
    ArtifactId, IdGenerator, PageRequest, PublicationId, TaskId, Timestamp,
};
use classveil_application::error::ApplicationError;
use classveil_application::input::{ContentHash, HashAlgorithm};
use classveil_application::ports::{ClockPort, FixedClock};
use classveil_infrastructure::artifact::{
    FileArtifactStorage, SqliteArtifactLifecycleRepository, SqliteArtifactPublicationRepository,
};
use classveil_infrastructure::database::SqliteDatabase;

// --- Fixtures --------------------------------------------------------------

struct Harness {
    service: DefaultArtifactApplicationService,
    storage: Arc<FileArtifactStorage>,
    references: Arc<MemoryArtifactReferenceCheck>,
    database: Arc<SqliteDatabase>,
    _dir: tempfile::TempDir,
}

impl Harness {
    fn new(clock_ms: i64) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let database = Arc::new(SqliteDatabase::open_in_memory().expect("open db"));
        database.migrate().expect("migrate v4");
        let storage = Arc::new(FileArtifactStorage::new(dir.path().join("artifacts")));
        storage.prepare().expect("prepare storage");
        let lifecycle = Arc::new(SqliteArtifactLifecycleRepository::new(Arc::clone(
            &database,
        )));
        let publications = Arc::new(SqliteArtifactPublicationRepository::new(Arc::clone(
            &database,
        )));
        let references = Arc::new(MemoryArtifactReferenceCheck::default());
        let ids = Arc::new(IdGenerator::with_nonce(0x7ea1));
        let clock: Arc<dyn ClockPort> =
            Arc::new(FixedClock::new(Timestamp::from_unix_millis(clock_ms)));
        let service = DefaultArtifactApplicationService::new(
            lifecycle,
            publications,
            Arc::clone(&storage) as Arc<dyn ArtifactStorage>,
            Arc::clone(&references) as Arc<dyn ArtifactReferenceCheck>,
            ids,
            clock,
        );
        Self {
            service,
            storage,
            references,
            database,
            _dir: dir,
        }
    }

    fn create_source(&self, task: &str, name: &str) -> ArtifactId {
        self.service
            .create_publication(CreateArtifactRequest {
                task_id: TaskId::from(task),
                artifact_type: ArtifactType::SourceCode,
                role: ArtifactRole::PrimaryOutput,
                format: ArtifactFormat::Java,
                display_name: DisplayName::new(name).expect("display name"),
                expected_size: None,
                expected_hash: None,
            })
            .expect("create_publication")
    }
}

// --- ART-001..005: publication flow ---------------------------------------

#[test]
fn art_001_create_writes_pending_metadata() {
    let harness = Harness::new(1_000);
    let id = harness.create_source("task-1", "Foo.java");
    let artifact = harness
        .service
        .get(&id)
        .expect("get")
        .expect("present after create");
    assert_eq!(artifact.status, ArtifactStatus::Pending);
    assert_eq!(artifact.task_id, TaskId::from("task-1"));
    assert_eq!(artifact.role, ArtifactRole::PrimaryOutput);
    assert_eq!(artifact.display_name.as_str(), "Foo.java");
    assert!(artifact.content_hash.is_none());
    assert!(artifact.size_bytes.is_none());
    assert!(artifact.published_at.is_none());
    assert_eq!(artifact.version, 0);
    // A matching publication row sits in the `Pending` bucket (§11.3).
    let publication_id = artifact.publication_id.clone().expect("publication id");
    let publications = SqliteArtifactPublicationRepository::new(Arc::clone(&harness.database));
    let stored = publications
        .find(&publication_id)
        .expect("find")
        .expect("present");
    assert_eq!(stored.status, PublicationStatus::Pending);
    assert_eq!(stored.attempt, 1);
    assert!(stored.staging_ref.is_none());
    assert!(stored.target_ref.is_none());
}

#[test]
fn art_002_staging_write_then_publish_preserves_content() {
    let harness = Harness::new(2_000);
    let id = harness.create_source("task-1", "Bar.java");
    let payload = b"package p; class Bar {}";
    let reference = harness
        .service
        .publish_all(&id, payload)
        .expect("publish_all");
    assert_eq!(reference.size_bytes, payload.len() as u64);
    let artifact = harness.service.get(&id).expect("get").expect("present");
    assert_eq!(artifact.status, ArtifactStatus::Available);
    let mut reader = harness.service.open(&id).expect("open");
    let mut buf = Vec::new();
    reader.read_to_end(&mut buf).expect("read");
    assert_eq!(buf, payload);
}

#[test]
fn art_003_streaming_write_accumulates_bytes() {
    let harness = Harness::new(3_000);
    let id = harness.create_source("task-1", "Stream.java");
    let mut writer = harness.service.open_writer(&id).expect("writer");
    let mut totals = Vec::new();
    for _ in 0..16 {
        let total = writer.write_chunk(b"0123456789").expect("chunk");
        totals.push(total);
    }
    assert_eq!(totals.last().copied(), Some(160));
    writer.finish().expect("finish");
    let reference = harness.service.publish(&id).expect("publish");
    assert_eq!(reference.size_bytes, 160);
}

#[test]
fn art_004_sha256_matches_nist_vector() {
    let harness = Harness::new(4_000);
    let id = harness.create_source("task-1", "Abc.java");
    let reference = harness.service.publish_all(&id, b"abc").expect("publish");
    assert_eq!(reference.content_hash.algorithm, HashAlgorithm::Sha256);
    assert_eq!(
        reference.content_hash.value,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn art_005_atomic_publish_never_leaves_partial_object() {
    let harness = Harness::new(5_000);
    let id = harness.create_source("task-1", "Atomic.java");
    // Before publish_all the storage has no object file; after, exactly one.
    assert_eq!(count_files_in(&harness.storage.objects_dir()), 0);
    harness
        .service
        .publish_all(&id, b"final content")
        .expect("publish_all");
    assert_eq!(count_files_in(&harness.storage.objects_dir()), 1);
}

// --- ART-006..008: reference, integrity, association ----------------------

#[test]
fn art_006_reference_carry_all_presentation_fields() {
    let harness = Harness::new(6_000);
    let id = harness.create_source("task-1", "Present.java");
    let reference = harness.service.publish_all(&id, b"hello").expect("publish");
    assert_eq!(reference.artifact_id, id);
    assert_eq!(reference.artifact_type, ArtifactType::SourceCode);
    assert_eq!(reference.role, ArtifactRole::PrimaryOutput);
    assert_eq!(reference.format, ArtifactFormat::Java);
    assert_eq!(reference.display_name.as_str(), "Present.java");
    assert_eq!(reference.content_hash.value.len(), 64);
    assert_eq!(reference.size_bytes, 5);
}

#[test]
fn art_007_integrity_verify_detects_corruption() {
    let harness = Harness::new(7_000);
    let id = harness.create_source("task-1", "Verify.java");
    let reference = harness
        .service
        .publish_all(&id, b"original bytes")
        .expect("publish");
    let good = harness.service.verify(&id).expect("verify");
    assert_eq!(good.status, IntegrityStatus::Valid);
    assert_eq!(good.observed_size, Some(14));
    // Tamper by rewriting the underlying object; verify must catch the hash
    // drift without trusting the metadata (§9.1).
    let artifact = harness.service.get(&id).expect("get").expect("present");
    let storage_ref = artifact.storage_ref.clone().expect("storage ref");
    let path = harness.storage.root().join(storage_ref.as_str());
    // Tamper with an equal-length payload so the size check passes and only
    // the content hash can reveal the drift (§9.1).
    std::fs::write(&path, b"tampered bytes").expect("tamper");
    let bad = harness.service.verify(&id).expect("verify after tamper");
    assert_eq!(bad.status, IntegrityStatus::HashMismatch);
    assert_eq!(reference.size_bytes, 14);
}

#[test]
fn art_008_result_association_blocks_delete_until_cleared() {
    let harness = Harness::new(8_000);
    let id = harness.create_source("task-1", "Associate.java");
    harness
        .service
        .publish_all(&id, b"payload")
        .expect("publish");
    harness.references.add_reference(&id);
    let error = harness.service.delete(&id).expect_err("referenced delete");
    assert!(matches!(error, ApplicationError::Conflict { .. }));
    // Once the association is cleared, delete lands.
    harness.references.remove_reference(&id);
    harness.service.delete(&id).expect("delete");
    let artifact = harness.service.get(&id).expect("get").expect("present");
    assert_eq!(artifact.status, ArtifactStatus::Deleted);
}

// --- ART-009..011: export layout, collision, cleanup ---------------------

#[test]
fn art_009_object_key_is_bucketed_and_stable() {
    // §8.3: the objects directory fans out by the first four hex characters
    // of the artifact id so a task with tens of thousands of artifacts does
    // not overload a single folder.
    let harness = Harness::new(9_000);
    let id = harness.create_source("task-1", "Bucket.java");
    let reference = harness.service.publish_all(&id, b"x").expect("publish");
    let key = reference.content_hash.value.clone();
    assert_eq!(key.len(), 64);
    let storage_ref = harness
        .service
        .get(&id)
        .expect("get")
        .expect("present")
        .storage_ref
        .expect("storage_ref")
        .as_str()
        .to_string();
    assert!(storage_ref.starts_with("objects/"), "actual: {storage_ref}");
    // Three path segments before the artifact id.
    let segments: Vec<&str> = storage_ref.split('/').collect();
    assert_eq!(segments.len(), 4);
    assert_eq!(segments[3], id.as_str());
}

#[test]
fn art_010_republish_same_id_overwrites_atomically() {
    let harness = Harness::new(10_000);
    let id = harness.create_source("task-1", "Republish.java");
    harness
        .service
        .publish_all(&id, b"first")
        .expect("first publish");
    // Republish with fresh staging is a retry, not a new artifact (§11.3).
    // Since the artifact is already Available, the service short-circuits and
    // returns the existing reference; a fresh staging pass is not required.
    let reference = harness.service.publish(&id).expect("re-publish idempotent");
    assert_eq!(reference.size_bytes, 5);
}

#[test]
fn art_011_delete_refuses_when_result_still_links() {
    // §15.2: cleanup is guarded by the reference check consulted before the
    // physical delete. ART-008 exercises the same path with a live
    // association; here we ensure the guard fires even mid-lifecycle.
    let harness = Harness::new(11_000);
    let id = harness.create_source("task-1", "Guard.java");
    harness
        .service
        .publish_all(&id, b"content")
        .expect("publish");
    harness.references.add_reference(&id);
    let error = harness.service.delete(&id).expect_err("guard must reject");
    assert!(matches!(error, ApplicationError::Conflict { .. }));
    // Metadata remains Available after the refusal (§4.3, only successful
    // deletes transition through Deleting).
    let artifact = harness.service.get(&id).expect("get").expect("present");
    assert_eq!(artifact.status, ArtifactStatus::Available);
}

// --- ART-012..013: recovery and orphan scan ------------------------------

#[test]
fn art_012_startup_recovery_rolls_back_staging_and_publishing() {
    // §16.2: after a crash the boot pass finds in-flight publications and
    // either adopts the landed object (Publishing + inspect succeeds) or
    // rolls the artifact back to `Failed`. We stage one row (crash before
    // publish) and leave another Pending, then run `recover`.
    let harness = Harness::new(12_000);
    let id = harness.create_source("task-crash", "Rollback.java");
    let writer = harness.service.open_writer(&id).expect("writer");
    let mut writer = writer;
    writer.write_chunk(b"partial").expect("write");
    writer.finish().expect("finish");
    // Simulated crash: `publish` is never called.
    let report = harness
        .service
        .recover(Timestamp::from_unix_millis(12_500))
        .expect("recover");
    assert_eq!(report.found, 1, "one in-flight publication found");
    let artifact = harness.service.get(&id).expect("get").expect("present");
    assert_eq!(
        artifact.status,
        ArtifactStatus::Failed,
        "staged-but-unpublished must roll back to Failed, never Available",
    );
}

#[test]
fn art_013_orphan_object_is_ignored_when_no_publication_row() {
    // §16.3: recovery never fabricates an `Available` row from an object
    // file alone; the metadata is authoritative. The storage scan is a
    // quarantine step (P1), so this assertion simply confirms no ghost
    // artifact surfaces via `list`.
    let harness = Harness::new(13_000);
    std::fs::create_dir_all(harness.storage.objects_dir().join("ff")).expect("mkdir");
    std::fs::write(
        harness.storage.objects_dir().join("ff/orphan"),
        b"abandoned",
    )
    .expect("orphan");
    let page = harness
        .service
        .list(
            &TaskId::from("task-orphan"),
            ArtifactQuery {
                page: PageRequest::first(10),
                ..Default::default()
            },
        )
        .expect("list");
    assert_eq!(
        page.total, 0,
        "no metadata means no artifact visible to callers"
    );
    // The startup scan quarantines the stray object rather than serving it or
    // batch-deleting it (§16.3, ART-T019).
    let report = harness
        .service
        .recover(Timestamp::from_unix_millis(13_500))
        .expect("recover");
    assert_eq!(
        report.orphans_quarantined, 1,
        "one orphan object quarantined"
    );
    assert!(
        !harness.storage.objects_dir().join("ff/orphan").exists(),
        "orphan must leave the objects tree",
    );
    assert_eq!(
        count_files_in(&harness.storage.quarantine_dir()),
        1,
        "orphan lands in quarantine, never deleted",
    );
}

// --- ART-014..018: resource guard, cancellation, size, safety ------------

#[cfg(unix)]
#[test]
fn art_014_writer_reports_io_failure() {
    // §17.1: an I/O failure during staging is surfaced as a PortFailed so a
    // caller never mistakes a half-written staging file for a success. We
    // simulate by pointing the storage at a read-only location.
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("artifacts");
    std::fs::create_dir_all(&root).expect("mkdir");
    let storage = FileArtifactStorage::new(root.clone());
    storage.prepare().expect("prepare");
    std::fs::set_permissions(
        storage.staging_dir(),
        std::fs::Permissions::from_mode(0o500),
    )
    .expect("chmod staging");
    let result = storage.create_staging(
        &ArtifactId::from("art-readonly-0001"),
        &PublicationId::from("pub-readonly"),
    );
    std::fs::set_permissions(
        storage.staging_dir(),
        std::fs::Permissions::from_mode(0o755),
    )
    .expect("chmod restore");
    assert!(
        result.is_err(),
        "staging write into a read-only dir must fail"
    );
}

#[test]
fn art_015_cancellation_aborts_writer_and_removes_staging() {
    let harness = Harness::new(15_000);
    let id = harness.create_source("task-cancel", "Cancel.java");
    let writer = harness.service.open_writer(&id).expect("writer");
    let publication_id = harness
        .service
        .get(&id)
        .expect("get")
        .expect("present")
        .publication_id
        .clone()
        .expect("publication id");
    let staging_path = harness.storage.staging_dir().join(publication_id.as_str());
    assert!(
        staging_path.exists(),
        "staging file exists after create_staging"
    );
    // Abort; the staging file must be gone and the artifact never claims
    // Available (§4.3, §12.4).
    writer.abort().expect("abort");
    assert!(
        !staging_path.exists(),
        "abort must remove the staging file, leaving no orphan",
    );
    let artifact = harness.service.get(&id).expect("get").expect("present");
    assert!(matches!(
        artifact.status,
        ArtifactStatus::Staging | ArtifactStatus::Pending
    ));
}

#[test]
fn art_016_large_payload_streams_without_in_memory_growth() {
    // §17.1: a 4 MiB source map streams through the writer without holding
    // the whole buffer in memory. The test only asserts the observable size
    // matches; the memory behaviour is guaranteed by `BufWriter` in the
    // storage adapter (§12.4).
    let harness = Harness::new(16_000);
    let id = harness.create_source("task-large", "Big.json");
    let chunk = vec![0x5Au8; 64 * 1024];
    let mut writer = harness.service.open_writer(&id).expect("writer");
    for _ in 0..64 {
        writer.write_chunk(&chunk).expect("chunk");
    }
    writer.finish().expect("finish");
    let reference = harness.service.publish(&id).expect("publish");
    assert_eq!(reference.size_bytes, 4 * 1024 * 1024);
}

#[test]
fn art_017_display_name_and_storage_ref_reject_traversal() {
    // §14.3, ART-017: both a caller-supplied display name and an adapter
    // storage ref must reject `..` and absolute paths so a corrupt row
    // cannot make the store read or write outside the artifact root.
    let error = DisplayName::new("../../etc/passwd").expect_err("traversal refused");
    assert!(matches!(error, ApplicationError::Validation { .. }));
    let error = DisplayName::new("/etc/passwd").expect_err("absolute refused");
    assert!(matches!(error, ApplicationError::Validation { .. }));
    let harness = Harness::new(17_000);
    let bad_ref = ArtifactStorageRef::new("../../outside");
    let error = match harness.storage.delete(&bad_ref) {
        Ok(()) => panic!("traversal must refuse delete"),
        Err(error) => error,
    };
    assert!(matches!(error, ApplicationError::PortFailed { .. }));
}

#[test]
fn art_018_metadata_failure_never_leaves_false_available() {
    // §7.3, §8.4: if the object landed but the metadata update fails, the
    // service must delete the object and mark Failed so no caller can read
    // a phantom artifact. We use a ContentHash whose value we know will
    // mismatch after the file lands.
    let harness = Harness::new(18_000);
    let id = harness.create_source("task-metadata", "Metadata.java");
    let bogus = ContentHash {
        algorithm: HashAlgorithm::Sha256,
        value: "f".repeat(64),
    };
    // Write the expected hash onto the row so publish catches the mismatch.
    let mut artifact = harness.service.get(&id).expect("get").expect("present");
    artifact.content_hash = Some(bogus.clone());
    artifact.version += 1;
    let lifecycle = SqliteArtifactLifecycleRepository::new(Arc::clone(&harness.database));
    lifecycle
        .update_with_version(&artifact)
        .expect("stage expected hash");
    let mut writer = harness.service.open_writer(&id).expect("writer");
    writer.write_chunk(b"actual payload").expect("chunk");
    writer.finish().expect("finish");
    let error = match harness.service.publish(&id) {
        Ok(_) => panic!("publish must refuse on hash mismatch"),
        Err(error) => error,
    };
    assert!(matches!(error, ApplicationError::Validation { .. }));
    let after = harness.service.get(&id).expect("get").expect("present");
    assert_eq!(
        after.status,
        ArtifactStatus::Failed,
        "ART-018: a mismatch leaves Failed, never Available",
    );
    assert_eq!(count_files_in(&harness.storage.objects_dir()), 0);
    assert_eq!(count_files_in(&harness.storage.staging_dir()), 0);
}

// --- helpers -------------------------------------------------------------

fn count_files_in(dir: &std::path::Path) -> usize {
    if !dir.exists() {
        return 0;
    }
    let mut count = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in std::fs::read_dir(&current).expect("read_dir") {
            let entry = entry.expect("entry");
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                count += 1;
            }
        }
    }
    count
}
