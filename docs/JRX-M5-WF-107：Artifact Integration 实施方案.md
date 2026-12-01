# JRX-M5-WF-107：Artifact Integration 实施方案

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：本工作包的磁盘产物库已整体删除：不建 artifacts 目录、
> 不写内容寻址对象、无 `storage_ref` 落盘、无 GC 与完整性校验作业；产物字节只活在内存仓库里，
> 要拿到文件必须走显式导出（`decompile -o`）。Artifact 模型、摘要算法与导出布局规则仍有效。

- **项目**：Classveil
- **阶段**：M5 — Application Ready
- **工作包**：WF-107
- **名称**：Artifact Integration
- **版本**：1.0
- **状态**：Implementation Specification
- **前置工作包**：WF-101、WF-102、WF-104、WF-105、WF-106
- **依据规范**：JRX-TECH-010、JRX-TECH-011、JRX-TECH-012、JRX-TECH-016、JRX-M4-009、JRX-M4-010、JRX-M4-011

---

## 1. 实施目标

建立统一 Artifact Management 子系统，管理 Pipeline 和 Result 产生的文件型制品。

完成后必须具备：

1. Artifact Domain Model。
2. Artifact Metadata。
3. Artifact Type 与 Role。
4. Artifact Repository。
5. Artifact Storage Adapter。
6. Artifact Lifecycle。
7. Artifact Publish。
8. Atomic Publish。
9. Content Hash。
10. Artifact Integrity Verification。
11. Artifact Reference Resolution。
12. Artifact Retention。
13. Artifact Cleanup。
14. Result 与 Artifact 一致性。
15. Artifact Export。
16. Artifact Integration Tests。

### 1.1 核心职责

Artifact Management 负责：

- 接收待发布内容。
- 分配 Artifact Identity。
- 计算内容 Hash。
- 保存 Artifact Metadata。
- 发布文件内容。
- 校验文件完整性。
- 提供 Artifact Reference。
- 管理 Artifact 生命周期。
- 清理过期临时文件。
- 维护 Artifact 与 Result 的关联。

不负责：

- 反编译算法。
- AST 构建。
- 源码生成。
- Quality Assessment。
- Result 业务聚合。
- Desktop 文件预览界面。

---

## 2. 总体架构

```mermaid id="p0w6cx"
flowchart TD
    A["Pipeline Runtime"] --> B["Artifact Application Service"]
    B --> C["Artifact Domain"]
    B --> D["Artifact Repository"]
    B --> E["Artifact Storage Port"]

    D --> F["SQLite"]
    E --> G["Local Artifact Storage"]

    B --> H["Content Hash"]
    B --> I["Integrity Verification"]
    B --> J["Atomic Publisher"]
    B --> K["Lifecycle Manager"]

    B --> L["Result Application Service"]
    L --> M["Result Artifact Association"]
```

### 2.1 存储职责

| 数据 | 存储位置 |
|---|---|
| Artifact ID | SQLite |
| Artifact Type | SQLite |
| Artifact Role | SQLite |
| Artifact Size | SQLite |
| Content Hash | SQLite |
| Artifact Status | SQLite |
| Artifact Path | SQLite |
| Java Source | 文件系统 |
| Java AST | 文件系统 |
| IR / SSA | 文件系统 |
| Source Map | 文件系统 |
| Quality Report | 文件系统 |
| Export Package | 文件系统 |

SQLite 不存储大型 Artifact 的完整二进制内容。

### 2.2 存储边界

- Artifact Metadata 与 Content 分离。
- Application 层只依赖 Artifact Storage Port。
- Infrastructure 实现本地文件系统适配器。
- Desktop 和 CLI 不得直接拼接 Artifact 内部存储路径。
- 所有文件读取和发布必须经过 Artifact Application Service。

---

## 3. Artifact Domain Model

### 3.1 Artifact 定义

Artifact 是 Classveil 在执行过程中产生、管理或导出的独立内容对象。

每个 Artifact 具有：

- 唯一身份。
- 内容类型。
- 业务用途。
- 内容长度。
- Hash。
- 所属 Task。
- 所属 Result（可选）。
- 存储位置。
- 生命周期状态。
- 创建时间。

### 3.2 Artifact ID

```rust
pub struct ArtifactId(pub String);
```

要求：

- 全局唯一。
- 创建时分配。
- 不使用文件名作为身份。
- 文件名变化不改变 Artifact ID。
- 同一文件内容可以由不同 Artifact ID 表示不同业务对象。

### 3.3 Artifact 实体

```rust
pub struct Artifact {
    pub id: ArtifactId,
    pub task_id: TaskId,
    pub artifact_type: ArtifactType,
    pub role: ArtifactRole,
    pub format: ArtifactFormat,
    pub status: ArtifactStatus,
    pub content_hash: Option<ContentHash>,
    pub size_bytes: Option<u64>,
    pub storage_ref: Option<ArtifactStorageRef>,
    pub created_at: DateTime<Utc>,
    pub published_at: Option<DateTime<Utc>>,
}
```

### 3.4 ArtifactType

```rust
pub enum ArtifactType {
    SourceCode,
    JavaAst,
    IntermediateRepresentation,
    Ssa,
    ControlFlowGraph,
    SourceMap,
    QualityReport,
    DiagnosticReport,
    ClassMetadata,
    ExportPackage,
    ExecutionReport,
}
```

ArtifactType 表示内容类别，不代表文件扩展名。

### 3.5 ArtifactRole

```rust
pub enum ArtifactRole {
    PrimaryOutput,
    Intermediate,
    Diagnostic,
    Traceability,
    QualityAssessment,
    Export,
    Metadata,
}
```

ArtifactType 和 ArtifactRole 必须分离。

例如：

- Java Source：SourceCode + PrimaryOutput。
- Source Map：SourceMap + Traceability。
- Quality Report：QualityReport + QualityAssessment。
- SSA：Ssa + Intermediate。

### 3.6 ArtifactFormat

```rust
pub enum ArtifactFormat {
    Java,
    Json,
    JsonLines,
    Cbor,
    Binary,
    Zip,
    Text,
}
```

格式描述文件的序列化或封装形式。

不能仅凭扩展名推断内容类型。

---

## 4. Artifact Lifecycle

### 4.1 状态模型

```rust
pub enum ArtifactStatus {
    Pending,
    Staging,
    Validating,
    Publishing,
    Available,
    Failed,
    Deleting,
    Deleted,
    Corrupted,
}
```

### 4.2 生命周期

```mermaid
stateDiagram-v2
    [*] --> Pending
    Pending --> Staging
    Staging --> Validating
    Validating --> Publishing
    Publishing --> Available

    Staging --> Failed
    Validating --> Failed
    Publishing --> Failed

    Available --> Corrupted
    Available --> Deleting
    Corrupted --> Deleting
    Failed --> Deleting
    Deleting --> Deleted
```

### 4.3 状态规则

| 状态 | 说明 |
|---|---|
| Pending | 已创建发布请求 |
| Staging | 内容写入临时区域 |
| Validating | 校验内容与 Metadata |
| Publishing | 执行最终发布 |
| Available | 可以正常读取 |
| Failed | 发布失败 |
| Deleting | 正在清理 |
| Deleted | 已完成逻辑删除和清理 |
| Corrupted | 内容完整性检查失败 |

只有 Available 状态允许正常读取。

Corrupted Artifact 必须返回完整性错误，不得继续当作有效源码展示。

---

## 5. Artifact Storage Architecture

### 5.1 存储目录

建议采用受控目录：

```text
ClassveilData/
└── artifacts/
    ├── staging/
    ├── objects/
    │   ├── 00/
    │   ├── 01/
    │   ├── 02/
    │   └── ...
    ├── exports/
    └── quarantine/
```

目录由 Platform Path Provider 提供，不得在业务代码中硬编码操作系统路径。

### 5.2 文件命名

内部存储文件名不使用用户提供的原始文件名。

推荐采用 Artifact ID 或内容 Hash 作为内部对象名。

用户可见文件名保存在 Metadata 中。

### 5.3 Content Addressing

V1 可以使用 SHA-256 计算内容 Hash。

```rust
pub struct ContentHash {
    pub algorithm: HashAlgorithm,
    pub value: String,
}

pub enum HashAlgorithm {
    Sha256,
}
```

Hash 用于完整性验证和重复内容识别。

V1 不强制使用全局内容去重，避免不同 Task 的 Artifact 生命周期、权限和删除策略产生耦合。

---

## 6. Artifact Storage Port

### 6.1 接口定义

```rust
pub trait ArtifactStorage: Send + Sync {
    fn create_staging(
        &self,
        artifact_id: &ArtifactId,
    ) -> Result<StagingWriter, StorageError>;

    fn publish(
        &self,
        staging: StagingReference,
        target: ArtifactStorageRef,
    ) -> Result<(), StorageError>;

    fn open(
        &self,
        reference: &ArtifactStorageRef,
    ) -> Result<Box<dyn Read + Send>, StorageError>;

    fn delete(
        &self,
        reference: &ArtifactStorageRef,
    ) -> Result<(), StorageError>;
}
```

实际实现需要支持流式写入、受控缓冲、取消和磁盘空间检查。

### 6.2 Storage Adapter

```text
ArtifactStorage
├── LocalFilesystemArtifactStorage
├── StagingManager
├── AtomicPublisher
├── ContentHasher
└── IntegrityVerifier
```

V1 只实现本地文件系统 Storage Adapter。

---

## 7. Artifact Publish

### 7.1 发布流程

```mermaid
sequenceDiagram
    participant P as Pipeline
    participant A as Artifact Service
    participant S as Storage
    participant H as Hash Service
    participant D as SQLite

    P->>A: Create Artifact
    A->>D: Save Pending Metadata
    A->>S: Create Staging File
    P->>S: Write Content
    S-->>A: Staging Complete
    A->>H: Calculate SHA-256
    H-->>A: Content Hash
    A->>D: Update Validating
    A->>S: Validate and Publish
    S-->>A: Published
    A->>D: Update Available
    A-->>P: Artifact Reference
```

### 7.2 发布阶段

1. 创建 Artifact ID。
2. 创建 Pending Metadata。
3. 创建 Staging File。
4. 流式写入内容。
5. 检查实际文件大小。
6. 计算 SHA-256。
7. 校验预期格式和内容。
8. 执行 Atomic Publish。
9. 持久化 Available 状态。
10. 返回 Artifact Reference。

### 7.3 失败处理

如果文件已经发布，但 Metadata 更新失败：

- 不得直接删除最终文件。
- 标记发布状态需要恢复。
- 启动恢复流程重新校验文件。
- 校验成功后补全 Metadata。
- 校验失败后移动至 Quarantine 或清理。

如果 Metadata 已存在但文件不存在：

- 标记 Artifact 为 Corrupted 或 Failed。
- 不允许返回 Available。
- 生成诊断记录。

---

## 8. Atomic Publish

### 8.1 目标

确保用户不会读取到尚未完成写入的 Artifact。

### 8.2 发布策略

在同一文件系统中：

1. 将完整内容写入 staging 文件。
2. Flush 文件内容。
3. 根据平台能力执行必要的同步操作。
4. 完成 Hash 和格式校验。
5. 原子重命名至目标位置。
6. 根据需要同步父目录元数据。
7. 更新 SQLite 状态。

### 8.3 跨平台约束

不同平台的文件系统对 rename、replace 和持久化语义存在差异。

Platform Adapter 必须明确：

- 临时文件与目标文件是否处于同一文件系统。
- 目标路径是否已经存在。
- 原子重命名能力。
- 文件同步能力。
- 父目录同步能力。

不允许跨文件系统复制后直接宣称具有原子发布保证。

### 8.4 可见性规则

Artifact 只有在文件发布成功且 Metadata 状态变为 Available 后才能被正常查询。

文件先于 Metadata 可见属于内部恢复状态，不等于业务可用。

---

## 9. Artifact Integrity Verification

### 9.1 校验内容

- 文件是否存在。
- 文件大小是否一致。
- Hash 是否一致。
- 文件格式是否符合声明。
- Metadata 与 Storage Reference 是否一致。

### 9.2 校验接口

```rust
pub trait ArtifactIntegrityVerifier: Send + Sync {
    fn verify(
        &self,
        artifact: &Artifact,
    ) -> Result<IntegrityVerificationResult, IntegrityError>;
}
```

### 9.3 校验结果

```rust
pub enum IntegrityStatus {
    Valid,
    Missing,
    SizeMismatch,
    HashMismatch,
    FormatMismatch,
    Unreadable,
}
```

### 9.4 校验策略

- 发布后必须执行一次完整性校验。
- 读取时可选择执行 Hash 校验。
- V1 支持显式全量 Integrity Scan。
- 不要求每次读取大型 Artifact 都重新计算完整 Hash。
- 发现损坏必须记录 Diagnostic。
- 不自动覆盖损坏内容。

---

## 10. Artifact Reference

### 10.1 引用模型

```rust
pub struct ArtifactReference {
    pub artifact_id: ArtifactId,
    pub artifact_type: ArtifactType,
    pub role: ArtifactRole,
    pub display_name: String,
    pub size_bytes: u64,
    pub content_hash: ContentHash,
}
```

ArtifactReference 不暴露内部绝对路径。

### 10.2 Reference Resolution

```rust
pub trait ArtifactReferenceResolver: Send + Sync {
    fn resolve(
        &self,
        artifact_id: &ArtifactId,
    ) -> Result<Option<ResolvedArtifact>, ArtifactError>;
}
```

### 10.3 安全要求

- 不允许客户端自行拼接内部文件路径。
- 不允许路径穿越。
- 不允许通过 Artifact ID 读取任意文件。
- 所有读取必须校验 Metadata 和 Storage Reference。
- Deleted Artifact 不可读取。
- Corrupted Artifact 不可作为正常内容返回。

---

## 11. Artifact Repository

### 11.1 Repository Contract

```rust
pub trait ArtifactRepository: Send + Sync {
    fn insert(
        &self,
        artifact: &Artifact,
    ) -> Result<(), RepositoryError>;

    fn find_by_id(
        &self,
        id: &ArtifactId,
    ) -> Result<Option<Artifact>, RepositoryError>;

    fn update(
        &self,
        artifact: &Artifact,
        expected_version: u64,
    ) -> Result<(), RepositoryError>;

    fn list_by_task(
        &self,
        task_id: &TaskId,
        query: ArtifactQuery,
    ) -> Result<ArtifactPage, RepositoryError>;
}
```

### 11.2 SQLite 表结构

#### `artifacts`

| 字段 | 类型 | 说明 |
|---|---|---|
| id | TEXT | Artifact ID |
| task_id | TEXT | Task ID |
| artifact_type | TEXT | 类型 |
| artifact_role | TEXT | 用途 |
| format | TEXT | 文件格式 |
| status | TEXT | 状态 |
| display_name | TEXT | 用户可见名称 |
| storage_ref | TEXT | 内部存储引用 |
| content_hash | TEXT | SHA-256 |
| size_bytes | INTEGER | 内容长度 |
| created_at | TEXT | 创建时间 |
| published_at | TEXT | 发布完成时间 |
| version | INTEGER | 乐观锁版本 |

索引：

- `(task_id, created_at)`。
- `(task_id, artifact_type)`。
- `(task_id, status)`。
- `(content_hash)`。

### 11.3 发布记录

增加 `artifact_publications`：

| 字段 | 类型 | 说明 |
|---|---|---|
| id | TEXT | Publication ID |
| artifact_id | TEXT | Artifact ID |
| status | TEXT | 发布状态 |
| staging_ref | TEXT | 临时文件引用 |
| target_ref | TEXT | 目标文件引用 |
| attempt | INTEGER | 尝试次数 |
| last_error | TEXT | 最近错误 |
| updated_at | TEXT | 更新时间 |

Publication ID 必须支持幂等重试。

---

## 12. Artifact Application Service

### 12.1 职责

- 创建 Artifact。
- 发布 Artifact。
- 查询 Artifact。
- 解析 Artifact Reference。
- 读取 Artifact。
- 导出 Artifact。
- 校验 Artifact。
- 删除 Artifact。
- 恢复未完成发布。

### 12.2 接口

```rust
pub trait ArtifactApplicationService: Send + Sync {
    fn create_publication(
        &self,
        request: CreateArtifactRequest,
    ) -> Result<ArtifactId, ApplicationError>;

    fn publish(
        &self,
        artifact_id: &ArtifactId,
    ) -> Result<ArtifactReference, ApplicationError>;

    fn get(
        &self,
        artifact_id: &ArtifactId,
    ) -> Result<Option<Artifact>, ApplicationError>;

    fn open(
        &self,
        artifact_id: &ArtifactId,
    ) -> Result<Box<dyn Read + Send>, ApplicationError>;

    fn verify(
        &self,
        artifact_id: &ArtifactId,
    ) -> Result<IntegrityVerificationResult, ApplicationError>;
}
```

### 12.3 CreateArtifactRequest

```rust
pub struct CreateArtifactRequest {
    pub task_id: TaskId,
    pub artifact_type: ArtifactType,
    pub role: ArtifactRole,
    pub format: ArtifactFormat,
    pub display_name: String,
    pub expected_size: Option<u64>,
    pub expected_hash: Option<ContentHash>,
}
```

### 12.4 流式写入

对于大型 Source Map、IR、SSA 或 Export Package，不得强制一次性将全部内容装入内存。

提供流式写入能力：

```rust
pub trait ArtifactWriter: Send {
    fn write_chunk(
        &mut self,
        data: &[u8],
    ) -> Result<(), ArtifactWriteError>;

    fn finish(
        self: Box<Self>,
    ) -> Result<StagingReference, ArtifactWriteError>;

    fn abort(
        self: Box<Self>,
    ) -> Result<(), ArtifactWriteError>;
}
```

---

## 13. Result 与 Artifact 集成

### 13.1 集成关系

WF-106 Result Management 只保存 Artifact Reference，不保存文件内容。

```mermaid
flowchart TD
    A["Pipeline Output"] --> B["Artifact Service"]
    B --> C["Artifact Metadata"]
    B --> D["Artifact Content"]
    C --> E["Artifact Reference"]
    E --> F["Result Service"]
    F --> G["Result Artifact Association"]
    G --> H["Result Query"]
    H --> I["Artifact Resolution"]
```

### 13.2 一致性要求

- Result 只能关联已发布的 Artifact。
- Artifact 必须存在且状态为 Available。
- Result Publication 与 Artifact Publication 必须通过 Publication ID 关联。
- Artifact 删除前必须检查 Result 引用。
- Result 删除不能直接删除共享 Artifact。
- Artifact 丢失必须反映在 Result 的 Artifact Availability 状态中。

### 13.3 Artifact Availability

```rust
pub enum ArtifactAvailability {
    Available,
    Missing,
    Corrupted,
    Deleted,
    Unknown,
}
```

查询 Result 时不需要默认扫描所有 Artifact 文件；可以结合 Metadata 状态返回可用性。

---

## 14. Artifact Export

### 14.1 导出目标

允许用户将反编译结果导出至指定目录。

支持：

- 单个 Java 源文件。
- 单个 Class 的源码集合。
- 一个 Task 的完整源码集合。
- 带 Source Map 和 Quality Report 的分析包。
- ZIP 导出包。

### 14.2 导出目录结构

```text
export/
├── sources/
│   └── com/
│       └── example/
│           └── Example.java
├── reports/
│   └── quality-report.json
├── diagnostics/
│   └── diagnostics.json
└── metadata/
    └── manifest.json
```

### 14.3 Export Policy

- 默认保留 Java Package 目录结构。
- 必须检测同名文件冲突。
- 不允许覆盖用户已有文件，除非用户明确选择覆盖。
- 不允许路径穿越。
- 导出失败必须清理不完整临时文件。
- ZIP Entry 名称必须经过安全校验。
- 导出内容必须来自 Available Artifact。

### 14.4 Export Manifest

```rust
pub struct ExportManifest {
    pub task_id: TaskId,
    pub result_id: ResultId,
    pub exported_artifacts: Vec<ArtifactReference>,
    pub exported_at: DateTime<Utc>,
    pub manifest_version: String,
}
```

### 14.5 导出与内部存储分离

导出是文件复制或封装操作，不改变内部 Artifact 的身份和生命周期。

导出目标目录不属于 Classveil 内部 Artifact Storage。

---

## 15. Artifact Retention 与 Cleanup

### 15.1 生命周期策略

Artifact 根据 Role 区分保留策略：

| Role | 默认策略 |
|---|---|
| PrimaryOutput | 保留 |
| Intermediate | 按配置保留或清理 |
| Diagnostic | 与 Result 一起保留 |
| Traceability | 默认保留 |
| QualityAssessment | 默认保留 |
| Export | 由用户导出目录管理 |
| Metadata | 随 Artifact 元数据生命周期管理 |

### 15.2 Cleanup 条件

必须同时满足：

- Artifact 不再被有效 Result 引用。
- Artifact 不属于正在运行的 Task。
- Artifact 不处于 Publishing。
- Artifact 不处于恢复处理中。
- 用户没有明确要求保留。

### 15.3 清理流程

```mermaid
flowchart TD
    A["Cleanup Request"] --> B["Load Artifact Metadata"]
    B --> C["Check Result References"]
    C --> D{"Referenced?"}
    D -->|"Yes"| E["Keep Artifact"]
    D -->|"No"| F["Mark Deleting"]
    F --> G["Delete Physical Content"]
    G --> H["Mark Deleted"]
    G --> I["Record Cleanup Failure"]
```

### 15.4 安全要求

- 删除前校验内部 Storage Reference。
- 只删除 Classveil 管理的路径。
- 不跟随不可信符号链接执行删除。
- 删除失败必须可重试。
- 不允许清理用户原始输入文件。

---

## 16. Recovery 与一致性检查

### 16.1 启动恢复

应用启动后检查：

- Pending Artifact。
- Staging Artifact。
- Validating Artifact。
- Publishing Artifact。
- Deleting Artifact。

### 16.2 恢复策略

| 状态 | 处理 |
|---|---|
| Pending | 检查是否存在有效发布请求 |
| Staging | 校验临时文件，按策略恢复或清理 |
| Validating | 重新执行校验 |
| Publishing | 检查目标文件与 Hash |
| Deleting | 继续清理 |
| Available | 可选执行完整性检查 |

### 16.3 孤立文件扫描

定期或启动时扫描受控 Storage Directory：

- 有文件无 Metadata。
- 有 Metadata 无文件。
- 有 Staging 无 Publication Record。
- Hash 不一致。
- 无法识别的内部文件。

孤立文件先进入 Quarantine 或待确认状态，不得直接批量删除。

---

## 17. Resource 与 Security

### 17.1 资源控制

Artifact 写入必须受统一 Resource Budget 控制：

- 最大 Artifact 大小。
- 最大单次写入量。
- 最大总存储占用。
- 临时目录空间。
- 最大导出大小。
- 最大 ZIP Entry 数量。

### 17.2 安全要求

- 不使用用户输入直接构建内部绝对路径。
- 不允许路径穿越。
- 不允许符号链接逃逸。
- 不允许覆盖内部 Metadata 文件。
- 对 ZIP 导出和导入执行 Entry 名称检查。
- 对不可信 Artifact Metadata 执行结构校验。
- Hash 不等于来源可信证明，不得将完整性与真实性混淆。

---

## 18. 测试方案

### 18.1 Unit Tests

- Artifact Domain。
- ArtifactType。
- ArtifactRole。
- ArtifactStatus。
- Lifecycle Transition。
- Content Hash。
- Reference Resolution。
- Cleanup Eligibility。

### 18.2 Storage Tests

- Staging Write。
- Streaming Write。
- Atomic Publish。
- Hash Verification。
- Integrity Verification。
- Read。
- Delete。
- Storage Failure Recovery。

### 18.3 Integration Tests

- Pipeline → Artifact Service。
- Artifact → Result Association。
- Artifact Export。
- Result Query → Artifact Resolution。
- Artifact Retention。
- Artifact Cleanup。
- Startup Recovery。

### 18.4 Failure Injection Tests

模拟：

- 文件写入中断。
- 磁盘空间不足。
- Hash 计算失败。
- 原子重命名失败。
- SQLite 状态更新失败。
- 文件发布成功但 Metadata 提交失败。
- Metadata 存在但文件丢失。
- 文件损坏。
- 删除中断。
- 导出中途取消。
- 同名文件冲突。

### 18.5 测试矩阵

| 编号 | 测试场景 | 验收标准 |
|---|---|---|
| ART-001 | 创建 Artifact | Metadata 正确 |
| ART-002 | Staging Write | 内容完整 |
| ART-003 | Streaming Write | 内存受控 |
| ART-004 | SHA-256 | Hash 正确 |
| ART-005 | Atomic Publish | 不暴露半成品 |
| ART-006 | Artifact Resolve | Reference 有效 |
| ART-007 | Integrity Verify | 损坏可识别 |
| ART-008 | Result Association | 关联一致 |
| ART-009 | Artifact Export | 目录结构正确 |
| ART-010 | Export Collision | 不误覆盖 |
| ART-011 | Artifact Cleanup | 引用安全 |
| ART-012 | Startup Recovery | 发布状态恢复 |
| ART-013 | Orphan Scan | 孤立文件识别 |
| ART-014 | Disk Full | 资源受控 |
| ART-015 | Cancellation | 临时内容清理 |
| ART-016 | Large Artifact | 流式处理 |
| ART-017 | Path Traversal | 安全拦截 |
| ART-018 | Metadata Failure | 无虚假 Available |

---

## 19. 实施任务清单

| 编号 | 任务 | 优先级 |
|---|---|---|
| ART-T001 | 建立 Artifact Domain Model | P0 |
| ART-T002 | 定义 ArtifactType 与 Role | P0 |
| ART-T003 | 建立 Artifact Lifecycle | P0 |
| ART-T004 | 实现 Artifact Repository | P0 |
| ART-T005 | 建立 SQLite Migration | P0 |
| ART-T006 | 实现 Local Filesystem Storage | P0 |
| ART-T007 | 实现 Staging Manager | P0 |
| ART-T008 | 实现 Streaming Writer | P0 |
| ART-T009 | 实现 Content Hash | P0 |
| ART-T010 | 实现 Atomic Publisher | P0 |
| ART-T011 | 实现 Integrity Verifier | P0 |
| ART-T012 | 实现 Artifact Reference Resolver | P0 |
| ART-T013 | 实现 Artifact Application Service | P0 |
| ART-T014 | 集成 Result Management | P0 |
| ART-T015 | 实现 Artifact Export | P0 |
| ART-T016 | 实现 Retention Policy | P1 |
| ART-T017 | 实现 Cleanup Manager | P0 |
| ART-T018 | 实现 Startup Recovery | P0 |
| ART-T019 | 实现 Orphan Scanner | P1 |
| ART-T020 | 完成 Artifact Integration Tests | P0 |

---

## 20. WF-107 完成标准

- [ ] Artifact Domain Model 完成。
- [ ] Artifact Type 与 Role 完成。
- [ ] Artifact Lifecycle 完成。
- [ ] Artifact Repository 完成。
- [ ] SQLite Migration 完成。
- [ ] Local Filesystem Storage 完成。
- [ ] Staging Manager 完成。
- [ ] Streaming Writer 完成。
- [ ] Content Hash 完成。
- [ ] Atomic Publisher 完成。
- [ ] Integrity Verifier 完成。
- [ ] Artifact Reference Resolver 完成。
- [ ] Artifact Application Service 完成。
- [ ] Result Integration 完成。
- [ ] Artifact Export 完成。
- [ ] Retention Policy 完成。
- [ ] Cleanup Manager 完成。
- [ ] Startup Recovery 完成。
- [ ] Orphan Scanner 完成。
- [ ] 文件系统故障测试通过。
- [ ] 磁盘空间不足测试通过。
- [ ] Artifact 与 Result 一致性测试通过。
- [ ] 路径安全测试通过。

**核心验收条件：一次反编译任务完成后，系统能够将生成的 Java 源码、Source Map 和质量报告安全发布到本地 Artifact Storage，通过 Result 查询定位并读取；在应用异常退出后能够恢复未完成的发布操作，且不会将损坏或未完成的文件作为有效结果提供。**

---

## 21. 下一工作包

下一工作包：

**JRX-M5-WF-108《Diagnostics Integration 实施方案》**

重点实现：

- Diagnostic Domain Model。
- Diagnostic Code Registry。
- Diagnostic Severity。
- Diagnostic Category。
- Diagnostic Source。
- Diagnostic Context。
- Diagnostic Repository。
- Diagnostic Aggregation。
- Diagnostic Filtering。
- Diagnostic Query。
- Task/Class/Method/Stage 诊断关联。
- Bytecode Offset 与 Source Span 定位。
- Diagnostic Export。
- Diagnostics Application Service。
- Diagnostics Integration Tests。

继续沿用 M5 原定 12 个工作包，不增加规范系列。