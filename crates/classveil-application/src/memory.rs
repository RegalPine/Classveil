//! In-memory repository adapters (JRX-M5-WF-102 §13, §17.3).
//!
//! These satisfy the repository port contracts so the Application Services are
//! injectable and testable now. WF-105/WF-106/WF-107 add SQLite-backed adapters
//! implementing the same traits; the services never change. Ordering is always
//! by identifier, so pagination is deterministic (§4.2).

use std::collections::BTreeMap;
use std::sync::Mutex;

use crate::bootstrap::ApplicationConfig;
use crate::common::{ArtifactId, InputId, Page, PageRequest, ProjectId, ResultId, TaskId};
use crate::error::ApplicationError;
use crate::repo::{
    ArtifactRecord, ArtifactRepository, ConfigurationRepository, DiagnosticQuery, DiagnosticRecord,
    DiagnosticRepository, InputRecord, InputRepository, ProjectRecord, ProjectRepository,
    ResultRecord, ResultRepository, TaskRecord, TaskRepository,
};
use crate::result::{
    ClassResult, ClassResultQuery, ClassResultSummary, MethodResult, MethodResultQuery,
    ResultQuery, ResultQueryRepository, ResultRepository as RichResultRepository,
    TaskResultSnapshot,
};

/// Lock helper: a poisoned lock still holds valid data.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/// Applies offset/limit to an id-ordered vector and builds a page.
fn paginate<T: Clone>(items: &[T], request: PageRequest) -> Page<T> {
    let request = request.clamped();
    let total = items.len() as u64;
    let start = (request.offset as usize).min(items.len());
    let end = start
        .saturating_add(request.limit as usize)
        .min(items.len());
    Page::new(items[start..end].to_vec(), total, request)
}

/// In-memory project repository.
#[derive(Debug, Default)]
pub struct MemoryProjectRepository {
    rows: Mutex<BTreeMap<ProjectId, ProjectRecord>>,
}

impl ProjectRepository for MemoryProjectRepository {
    fn create(&self, record: ProjectRecord) -> Result<(), ApplicationError> {
        let mut rows = lock(&self.rows);
        if rows.values().any(|row| row.name == record.name) {
            return Err(ApplicationError::Conflict {
                reason: format!("project name '{}' already exists", record.name),
            });
        }
        rows.insert(record.id.clone(), record);
        Ok(())
    }
    fn find(&self, id: &ProjectId) -> Result<Option<ProjectRecord>, ApplicationError> {
        Ok(lock(&self.rows).get(id).cloned())
    }
    fn find_by_name(&self, name: &str) -> Result<Option<ProjectRecord>, ApplicationError> {
        Ok(lock(&self.rows).values().find(|r| r.name == name).cloned())
    }
    fn update(&self, record: ProjectRecord) -> Result<(), ApplicationError> {
        let mut rows = lock(&self.rows);
        if !rows.contains_key(&record.id) {
            return Err(ApplicationError::NotFound {
                entity: "project",
                id: record.id.to_string(),
            });
        }
        rows.insert(record.id.clone(), record);
        Ok(())
    }
    fn delete(&self, id: &ProjectId) -> Result<(), ApplicationError> {
        lock(&self.rows).remove(id);
        Ok(())
    }
    fn list(&self, page: PageRequest) -> Result<Page<ProjectRecord>, ApplicationError> {
        let rows = lock(&self.rows);
        let items: Vec<ProjectRecord> = rows.values().cloned().collect();
        Ok(paginate(&items, page))
    }
}

/// In-memory input repository.
#[derive(Debug, Default)]
pub struct MemoryInputRepository {
    rows: Mutex<BTreeMap<InputId, InputRecord>>,
}

impl InputRepository for MemoryInputRepository {
    fn create(&self, record: InputRecord) -> Result<(), ApplicationError> {
        lock(&self.rows).insert(record.id.clone(), record);
        Ok(())
    }
    fn find(&self, id: &InputId) -> Result<Option<InputRecord>, ApplicationError> {
        Ok(lock(&self.rows).get(id).cloned())
    }
    fn list_by_project(
        &self,
        project_id: &ProjectId,
        page: PageRequest,
    ) -> Result<Page<InputRecord>, ApplicationError> {
        let rows = lock(&self.rows);
        let items: Vec<InputRecord> = rows
            .values()
            .filter(|r| &r.project_id == project_id)
            .cloned()
            .collect();
        Ok(paginate(&items, page))
    }
    fn update(&self, record: InputRecord) -> Result<(), ApplicationError> {
        lock(&self.rows).insert(record.id.clone(), record);
        Ok(())
    }
    fn delete(&self, id: &InputId) -> Result<(), ApplicationError> {
        lock(&self.rows).remove(id);
        Ok(())
    }
}

/// In-memory task repository.
#[derive(Debug, Default)]
pub struct MemoryTaskRepository {
    rows: Mutex<BTreeMap<TaskId, TaskRecord>>,
}

impl TaskRepository for MemoryTaskRepository {
    fn create(&self, record: TaskRecord) -> Result<(), ApplicationError> {
        lock(&self.rows).insert(record.id.clone(), record);
        Ok(())
    }
    fn find(&self, id: &TaskId) -> Result<Option<TaskRecord>, ApplicationError> {
        Ok(lock(&self.rows).get(id).cloned())
    }
    fn list_by_project(
        &self,
        project_id: &ProjectId,
        page: PageRequest,
    ) -> Result<Page<TaskRecord>, ApplicationError> {
        let rows = lock(&self.rows);
        let items: Vec<TaskRecord> = rows
            .values()
            .filter(|r| &r.project_id == project_id)
            .cloned()
            .collect();
        Ok(paginate(&items, page))
    }
    fn update(&self, record: TaskRecord) -> Result<(), ApplicationError> {
        let mut rows = lock(&self.rows);
        let existing = rows
            .get(&record.id)
            .ok_or_else(|| ApplicationError::NotFound {
                entity: "task",
                id: record.id.to_string(),
            })?;
        // Optimistic lock (JRX-M5-WF-105 §7.2): a stale version is a conflict,
        // never a silent overwrite.
        if existing.version != record.version {
            return Err(ApplicationError::Conflict {
                reason: format!(
                    "task {} version conflict (submitted {}, stored {})",
                    record.id, record.version, existing.version
                ),
            });
        }
        let mut updated = record;
        updated.version += 1;
        rows.insert(updated.id.clone(), updated);
        Ok(())
    }
    fn find_non_terminal(&self) -> Result<Vec<TaskRecord>, ApplicationError> {
        Ok(lock(&self.rows)
            .values()
            .filter(|record| !record.status.is_terminal())
            .cloned()
            .collect())
    }
}

/// In-memory result repository.
#[derive(Debug, Default)]
pub struct MemoryResultRepository {
    rows: Mutex<BTreeMap<ResultId, ResultRecord>>,
}

impl ResultRepository for MemoryResultRepository {
    fn create(&self, record: ResultRecord) -> Result<(), ApplicationError> {
        lock(&self.rows).insert(record.id.clone(), record);
        Ok(())
    }
    fn find(&self, id: &ResultId) -> Result<Option<ResultRecord>, ApplicationError> {
        Ok(lock(&self.rows).get(id).cloned())
    }
    fn find_by_task(&self, task_id: &TaskId) -> Result<Option<ResultRecord>, ApplicationError> {
        Ok(lock(&self.rows)
            .values()
            .find(|r| &r.task_id == task_id)
            .cloned())
    }
}

/// In-memory artifact repository.
#[derive(Debug, Default)]
pub struct MemoryArtifactRepository {
    rows: Mutex<BTreeMap<ArtifactId, ArtifactRecord>>,
}

impl ArtifactRepository for MemoryArtifactRepository {
    fn create(&self, record: ArtifactRecord) -> Result<(), ApplicationError> {
        lock(&self.rows).insert(record.id.clone(), record);
        Ok(())
    }
    fn find(&self, id: &ArtifactId) -> Result<Option<ArtifactRecord>, ApplicationError> {
        Ok(lock(&self.rows).get(id).cloned())
    }
    fn list_by_result(
        &self,
        result_id: &ResultId,
        page: PageRequest,
    ) -> Result<Page<ArtifactRecord>, ApplicationError> {
        let rows = lock(&self.rows);
        let items: Vec<ArtifactRecord> = rows
            .values()
            .filter(|r| &r.result_id == result_id)
            .cloned()
            .collect();
        Ok(paginate(&items, page))
    }
}

/// In-memory diagnostic repository.
#[derive(Debug, Default)]
pub struct MemoryDiagnosticRepository {
    rows: Mutex<Vec<DiagnosticRecord>>,
}

impl DiagnosticRepository for MemoryDiagnosticRepository {
    fn append(&self, records: Vec<DiagnosticRecord>) -> Result<(), ApplicationError> {
        lock(&self.rows).extend(records);
        Ok(())
    }
    fn query(&self, query: &DiagnosticQuery) -> Result<Page<DiagnosticRecord>, ApplicationError> {
        let rows = lock(&self.rows);
        let mut items: Vec<DiagnosticRecord> = rows
            .iter()
            .filter(|r| {
                query
                    .task_id
                    .as_ref()
                    .is_none_or(|t| r.task_id.as_ref() == Some(t))
                    && query
                        .class_id
                        .as_ref()
                        .is_none_or(|c| r.class_id.as_ref() == Some(c))
                    && query
                        .method_id
                        .as_ref()
                        .is_none_or(|m| r.method_id.as_ref() == Some(m))
                    && query.severity.is_none_or(|s| r.severity == s)
                    && query.stage.as_ref().is_none_or(|st| &r.stage == st)
            })
            .cloned()
            .collect();
        items.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(paginate(&items, query.page))
    }
}

/// In-memory configuration repository seeded from a bootstrap config.
#[derive(Debug)]
pub struct MemoryConfigurationRepository {
    config: Mutex<ApplicationConfig>,
}

impl MemoryConfigurationRepository {
    /// Seeds the store with `config`.
    pub fn new(config: ApplicationConfig) -> Self {
        Self {
            config: Mutex::new(config),
        }
    }
}

impl ConfigurationRepository for MemoryConfigurationRepository {
    fn get(&self) -> Result<ApplicationConfig, ApplicationError> {
        Ok(lock(&self.config).clone())
    }
    fn update(&self, config: ApplicationConfig) -> Result<(), ApplicationError> {
        config
            .validate()
            .map_err(|error| ApplicationError::Validation {
                reason: error.to_string(),
            })?;
        *lock(&self.config) = config;
        Ok(())
    }
}

/// In-memory structured result repository (JRX-M5-WF-106 §8). Keyed by the
/// producing task id so distinct tasks never overwrite one another (§14.3) and
/// a re-publish of the same task is idempotent (§15.3).
#[derive(Debug, Default)]
pub struct MemoryRichResultRepository {
    snapshots: Mutex<BTreeMap<String, TaskResultSnapshot>>,
}

impl RichResultRepository for MemoryRichResultRepository {
    fn save(&self, snapshot: &TaskResultSnapshot) -> Result<(), ApplicationError> {
        let mut stored = snapshot.clone();
        let key = stored.result.task_id.as_str().to_string();
        let mut rows = lock(&self.snapshots);
        // Optimistic version: a re-publish bumps the stored version (§9.1).
        stored.result.version = rows.get(&key).map(|s| s.result.version + 1).unwrap_or(0);
        rows.insert(key, stored);
        Ok(())
    }
    fn find_task_result(
        &self,
        task_id: &TaskId,
    ) -> Result<Option<crate::result::TaskResult>, ApplicationError> {
        Ok(lock(&self.snapshots)
            .get(task_id.as_str())
            .map(|s| s.result.clone()))
    }
    fn find_class_result(
        &self,
        id: &crate::common::ClassResultId,
    ) -> Result<Option<ClassResult>, ApplicationError> {
        Ok(lock(&self.snapshots)
            .values()
            .find_map(|snapshot| snapshot.class_results.iter().find(|c| &c.id == id).cloned()))
    }
    fn find_method_result(
        &self,
        id: &crate::common::MethodResultId,
    ) -> Result<Option<MethodResult>, ApplicationError> {
        Ok(lock(&self.snapshots).values().find_map(|snapshot| {
            snapshot
                .class_results
                .iter()
                .find_map(|class| class.method_results.iter().find(|m| &m.id == id))
                .cloned()
        }))
    }
}

impl ResultQueryRepository for MemoryRichResultRepository {
    fn search(
        &self,
        query: ResultQuery,
    ) -> Result<Page<crate::result::TaskResult>, ApplicationError> {
        let rows = lock(&self.snapshots);
        let mut items: Vec<crate::result::TaskResult> = rows
            .values()
            .map(|s| s.result.clone())
            .filter(|result| {
                query
                    .task_id
                    .as_ref()
                    .is_none_or(|task| result.task_id == *task)
                    && query.status.is_none_or(|status| result.status == status)
                    && query
                        .created_after
                        .is_none_or(|after| result.created_at >= after)
                    && query
                        .created_before
                        .is_none_or(|before| result.created_at <= before)
            })
            .collect();
        // Stable sort: newest first, ties broken by id (§10.5, §11).
        items.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(paginate(&items, query.page))
    }
    fn list_classes(
        &self,
        query: ClassResultQuery,
    ) -> Result<Page<ClassResultSummary>, ApplicationError> {
        let rows = lock(&self.snapshots);
        let mut items: Vec<ClassResultSummary> = rows
            .values()
            .find(|snapshot| snapshot.result.id == query.task_result_id)
            .map(|snapshot| snapshot.result.class_results.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|class| {
                query
                    .class_name
                    .as_ref()
                    .is_none_or(|name| class.class_name.as_deref() == Some(name.as_str()))
                    && query.package_name.as_ref().is_none_or(|package| {
                        class.package_name.as_deref() == Some(package.as_str())
                    })
                    && query.status.is_none_or(|status| class.status == status)
            })
            .collect();
        items.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(paginate(&items, query.page))
    }
    fn list_methods(
        &self,
        query: MethodResultQuery,
    ) -> Result<Page<MethodResult>, ApplicationError> {
        let rows = lock(&self.snapshots);
        let mut items: Vec<MethodResult> = rows
            .values()
            .find_map(|snapshot| {
                snapshot
                    .class_results
                    .iter()
                    .find(|class| class.id == query.class_result_id)
            })
            .map(|class| class.method_results.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|method| {
                query
                    .method_name
                    .as_ref()
                    .is_none_or(|name| method.identity.method_name == *name)
                    && query
                        .descriptor
                        .as_ref()
                        .is_none_or(|descriptor| method.identity.descriptor == *descriptor)
                    && query.status.is_none_or(|status| method.status == status)
            })
            .collect();
        items.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(paginate(&items, query.page))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::{InputSourceKind, InputStatus, TaskStatus, Timestamp};
    use std::path::PathBuf;

    fn project(id: &str, name: &str) -> ProjectRecord {
        ProjectRecord {
            id: ProjectId::from(id),
            name: name.into(),
            description: None,
            workspace_path: None,
            created_at: Timestamp::from_unix_millis(0),
            updated_at: Timestamp::from_unix_millis(0),
        }
    }

    #[test]
    fn project_create_rejects_duplicate_name() {
        let repo = MemoryProjectRepository::default();
        repo.create(project("prj-1", "Demo")).expect("first");
        let error = repo
            .create(project("prj-2", "Demo"))
            .expect_err("duplicate");
        assert!(matches!(error, ApplicationError::Conflict { .. }));
    }

    #[test]
    fn pagination_is_deterministic_and_bounded() {
        let repo = MemoryProjectRepository::default();
        for index in 0..5 {
            repo.create(project(&format!("prj-{index}"), &format!("p{index}")))
                .expect("create");
        }
        let page = repo
            .list(PageRequest {
                offset: 0,
                limit: 2,
            })
            .expect("list");
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.total, 5);
        assert!(page.has_more);
        // A huge limit is clamped, never unbounded.
        let all = repo
            .list(PageRequest {
                offset: 0,
                limit: 100_000,
            })
            .expect("list");
        assert_eq!(all.limit, crate::common::MAX_PAGE_SIZE);
    }

    #[test]
    fn task_update_rejects_unknown_id() {
        let repo = MemoryTaskRepository::default();
        let record = TaskRecord {
            id: TaskId::from("task-x"),
            project_id: ProjectId::from("prj-1"),
            input_id: InputId::from("in-1"),
            status: TaskStatus::Created,
            progress: Default::default(),
            options: Default::default(),
            task_type: crate::task::TaskType::DecompileClass,
            pipeline_version: "1.0.0".into(),
            failure: None,
            version: 0,
            created_at: Timestamp::from_unix_millis(0),
            started_at: None,
            completed_at: None,
        };
        let error = repo.update(record).expect_err("unknown");
        assert!(matches!(error, ApplicationError::NotFound { .. }));
    }

    #[test]
    fn diagnostic_query_filters_by_task() {
        let repo = MemoryDiagnosticRepository::default();
        repo.append(vec![
            DiagnosticRecord {
                id: crate::common::DiagnosticId::from("diag-1"),
                task_id: Some(TaskId::from("task-a")),
                class_id: None,
                method_id: None,
                stage: "parse".into(),
                code: "CV-ENG-PAR-001".into(),
                severity: crate::common::DiagnosticSeverity::Error,
                message: "bad".into(),
            },
            DiagnosticRecord {
                id: crate::common::DiagnosticId::from("diag-2"),
                task_id: Some(TaskId::from("task-b")),
                class_id: None,
                method_id: None,
                stage: "parse".into(),
                code: "CV-ENG-PAR-001".into(),
                severity: crate::common::DiagnosticSeverity::Info,
                message: "ok".into(),
            },
        ])
        .expect("append");
        let page = repo
            .query(&DiagnosticQuery {
                task_id: Some(TaskId::from("task-a")),
                ..Default::default()
            })
            .expect("query");
        assert_eq!(page.total, 1);
        assert_eq!(page.items[0].id.as_str(), "diag-1");
    }

    #[test]
    fn input_list_filters_by_project() {
        let repo = MemoryInputRepository::default();
        repo.create(InputRecord {
            id: InputId::from("in-1"),
            project_id: ProjectId::from("prj-1"),
            source_kind: InputSourceKind::ClassFile,
            source_name: "A.class".into(),
            source_path: PathBuf::from("/x/A.class"),
            class_count: None,
            source_hash: None,
            status: InputStatus::Registered,
        })
        .expect("create");
        let page = repo
            .list_by_project(&ProjectId::from("prj-1"), PageRequest::default())
            .expect("list");
        assert_eq!(page.total, 1);
        let other = repo
            .list_by_project(&ProjectId::from("prj-2"), PageRequest::default())
            .expect("list");
        assert_eq!(other.total, 0);
    }
}
