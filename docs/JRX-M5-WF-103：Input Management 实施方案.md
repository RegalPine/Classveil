# JRX-M5-WF-103：Input Management 实施方案

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：本方案的输入持久化模型（§11、INPUT-018、“重启后可查询”）
> 已改判：Input Repository 为内存适配器，输入元数据只活在本会话，不落 SQLite；CLI 侧也不再
> 需要先注册输入，一次命令直接携带路径。扫描、哈希、分类与校验规则不变。

- **项目**：Classveil
- **阶段**：M5 — Application Ready
- **工作包**：WF-103
- **名称**：Input Management
- **版本**：1.0
- **状态**：Implementation Specification
- **前置工作包**：JRX-M5-WF-101、JRX-M5-WF-102
- **依据规范**：JRX-ARCH-004、JRX-TECH-004、005、006、010、011、012、019、JRX-M1-001 至 M1-009

---

## 1. 实施目标

建立统一输入管理能力，使 Classveil 可以从不同来源接收 Java Class 文件，并将其组织为可供反编译 Pipeline 消费的标准输入模型。

完成后必须支持：

1. 单个 `.class` 文件。
2. `.jar` 文件。
3. `.zip` 文件。
4. Class 文件目录。
5. 多输入批量登记。
6. Archive Entry 索引。
7. 输入格式识别。
8. 输入完整性校验。
9. 输入内容 Hash。
10. 输入变化检测。
11. 安全的容器读取。
12. 大型 JAR 流式处理。
13. 输入元数据持久化。
14. 输入来源追踪。
15. 输入生命周期管理。

### 1.1 边界约束

Input Management 不负责：

- Class Constant Pool 解析。
- Class Attributes 解析。
- Bytecode 指令解析。
- JVM Semantic Analysis。
- CFG、SSA 和 Dataflow。
- Java 源码恢复。

上述职责分别由 M1、M2、M3、M4 Engine 实现。

Input Management 的职责是安全地发现、定位、读取并交付原始 Class 字节。

---

## 2. 总体架构

```mermaid
flowchart TD
    A["User Input"] --> B["Input Source Resolver"]
    B --> C["Input Type Detector"]
    C --> D{"Input Type"}

    D -->|"Class"| E["Single Class Adapter"]
    D -->|"JAR / ZIP"| F["Archive Adapter"]
    D -->|"Directory"| G["Directory Adapter"]

    E --> H["Input Validator"]
    F --> I["Archive Security Validator"]
    I --> J["Archive Entry Scanner"]
    G --> K["Directory Scanner"]

    J --> H
    K --> H

    H --> L["Content Hash"]
    L --> M["Input Manifest"]
    M --> N["Input Repository"]
    M --> O["Input Content Provider"]
    O --> P["M1 Class Parser"]
```

### 2.1 架构组件

| 组件 | 职责 |
|---|---|
| Input Source Resolver | 解析输入来源 |
| Input Type Detector | 识别输入类型 |
| Single Class Adapter | 单 Class 输入适配 |
| Archive Adapter | JAR/ZIP 容器读取 |
| Directory Adapter | 目录扫描 |
| Archive Security Validator | 容器安全检查 |
| Input Validator | 输入基本验证 |
| Content Hash Service | 内容 Hash |
| Input Manifest Builder | 输入清单构建 |
| Input Repository | 输入元数据持久化 |
| Input Content Provider | 向 Engine 提供原始字节 |

---

## 3. 输入领域模型

### 3.1 InputSource

```rust
pub enum InputSource {
    ClassFile {
        path: PathBuf,
    },
    Archive {
        path: PathBuf,
    },
    Directory {
        path: PathBuf,
        recursive: bool,
    },
}
```

InputSource 表示用户提供的原始来源。

不能将物理路径直接当作 Input ID。

### 3.2 InputSourceKind

```rust
pub enum InputSourceKind {
    ClassFile,
    JarArchive,
    ZipArchive,
    Directory,
}
```

### 3.3 InputStatus

```rust
pub enum InputStatus {
    Registered,
    Inspecting,
    Ready,
    ReadyWithWarnings,
    Invalid,
    Unavailable,
    Changed,
}
```

状态说明：

| 状态 | 含义 |
|---|---|
| Registered | 已登记，尚未扫描 |
| Inspecting | 正在扫描 |
| Ready | 输入验证完成 |
| ReadyWithWarnings | 输入可用，但存在警告 |
| Invalid | 输入无效 |
| Unavailable | 原始输入无法访问 |
| Changed | 输入内容与已登记版本不同 |

### 3.4 InputEntry

InputEntry 表示一个可供 Engine 处理的 Class 输入单元。

```rust
pub struct InputEntry {
    pub entry_id: InputEntryId,
    pub input_id: InputId,
    pub source_locator: SourceLocator,
    pub binary_name: Option<String>,
    pub content_size: u64,
    pub content_hash: ContentHash,
    pub status: InputEntryStatus,
}
```

### 3.5 SourceLocator

```rust
pub enum SourceLocator {
    StandaloneFile {
        path: PathBuf,
    },
    ArchiveEntry {
        archive_path: PathBuf,
        entry_name: String,
        entry_index: u64,
    },
    DirectoryFile {
        root: PathBuf,
        relative_path: PathBuf,
    },
}
```

SourceLocator 用于定位原始 Class 内容。

必须将逻辑定位与物理存储分离。

---

## 4. 输入类型识别

### 4.1 识别原则

输入类型不能只依赖文件扩展名。

应结合：

- 文件系统对象类型。
- 文件扩展名。
- 文件内容特征。
- 容器格式校验结果。

### 4.2 Class 文件识别

Class 文件具有固定魔数：

```text
CA FE BA BE
```

输入层只检查最基本的文件头特征。

完整 Class 文件结构验证交由 M1。

### 4.3 JAR 与 ZIP 识别

JAR 是基于 ZIP 的归档格式。

输入层识别：

- ZIP 容器结构。
- JAR 常见扩展名。
- `META-INF/MANIFEST.MF` 是否存在。

不得将存在 Manifest 当作 JAR 合法性的唯一依据。

对于有效 ZIP 但没有 JAR Manifest 的文件，仍可作为 ZIP 容器输入。

### 4.4 目录识别

目录扫描只发现符合 Class 输入条件的文件。

默认不递归符号链接。

### 4.5 识别结果

```rust
pub struct InputDetectionResult {
    pub detected_kind: InputSourceKind,
    pub confidence: DetectionConfidence,
    pub warnings: Vec<InputDiagnostic>,
}
```

如果文件扩展名和实际内容冲突，应以经过验证的实际内容为准，并保留警告。

---

## 5. Single Class Adapter

### 5.1 职责

处理独立 `.class` 文件。

### 5.2 处理流程

```mermaid
flowchart TD
    A["Class Path"] --> B["Filesystem Validation"]
    B --> C["File Header Read"]
    C --> D{"Magic Valid?"}
    D -->|"No"| E["Invalid Input"]
    D -->|"Yes"| F["File Metadata"]
    F --> G["Content Hash"]
    G --> H["InputEntry"]
```

### 5.3 约束

- 文件必须可读。
- 不允许将目录当作文件读取。
- 不允许默认修改原始文件。
- 文件大小不得超过配置限制。
- 文件内容交由 M1 完整解析。
- 不因文件头正确就宣称 Class 结构有效。

### 5.4 入口语义：一个 class 文件不等于一个类（2026-12-02）

本适配器把 `InputSource::ClassFile` 处理成**恰好一个 entry**，这条契约不变：CLI 的
`decompile class <path>`（冻结契约 cli-contract-v1）与任何直接调用者都依赖它。

「打开一个类」在**入口侧**通常意味着它所在的包树——`Outer.class` 与
`Outer$Inner.class` 是同一次编译的产物，被点类型的协作者就在包根下面的子目录里。桌面的
处理方式是：先按 §4.5「以经过验证的实际内容为准」读出该类自己声明的 `this_class`，核对
上级目录后把提交物换成 `InputSource::Directory(包根)`，即复用 §7.1 已实现的递归扫描，
不在输入层新增任何扫描能力。判定位置与回退规则见 JRX-TECH-013 §5.5.2。

两条与本规范相关的边界：

- 该判定需要解析类结构，因此**不属于**输入层（§1.1）：落在
  `classveil-application::pipeline_engine`，那里是唯一既能看见 engine 又能落盘的位置。
- §8.2 的 `maximum_entry_count` 超限返回整体 `Err(resource_limited)`，不是部分成功，
  因此调用方在展开前必须自己做有界计数，不能拿这条限制当兜底。

---

## 6. Archive Adapter

### 6.1 支持范围

- `.jar`
- `.zip`

输入层应使用成熟的 Rust ZIP 读取库，不自行实现 ZIP 解压算法。

具体依赖必须经过 JRX-TECH-004 的依赖治理要求。

### 6.2 Archive Manifest

```rust
pub struct ArchiveManifest {
    pub input_id: InputId,
    pub archive_hash: ContentHash,
    pub entries: Vec<ArchiveEntryMetadata>,
    pub total_entries: u64,
    pub total_uncompressed_size: u64,
    pub class_entry_count: u64,
    pub warnings: Vec<InputDiagnostic>,
}
```

### 6.3 Entry 元数据

```rust
pub struct ArchiveEntryMetadata {
    pub entry_index: u64,
    pub entry_name: String,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub crc32: Option<u32>,
    pub is_directory: bool,
    pub is_class_candidate: bool,
    pub is_multi_release_entry: bool,
}
```

### 6.4 Entry 筛选

默认识别以 `.class` 结尾的 Entry。

以下内容不直接进入 Class Pipeline：

- 图片。
- 文本资源。
- 配置文件。
- Native Library。
- 其他非 Class 文件。

这些资源可以保留在 Archive Manifest 中，但不应误识别为 Class 输入。

### 6.5 Multi-Release JAR

支持识别：

```text
META-INF/versions/{N}/...
```

必须保留：

- 原始 Entry 名称。
- 版本号。
- 基础 Class 与版本化 Class 的关系。

输入层负责识别，不负责根据目标 Java 版本选择最终 Class。

版本选择属于后续 Decompile Pipeline 的输入解析策略。

### 6.6 重复 Entry

如果 ZIP 中存在重复 Entry 名称：

- 不得静默覆盖。
- 保留 Entry Index。
- 生成 DuplicateEntry 诊断。
- 默认按 Archive 内部顺序保留独立 Entry 身份。
- 后续 Pipeline 必须明确选择或隔离存在歧义的条目。

---

## 7. Directory Adapter

### 7.1 扫描策略

支持：

- 指定目录。
- 可配置递归。
- 忽略隐藏目录策略。
- 忽略符号链接策略。
- 文件大小限制。
- 最大扫描文件数。

### 7.2 目录扫描流程

```mermaid
flowchart TD
    A["Directory Input"] --> B["Validate Root"]
    B --> C["Initialize Scanner"]
    C --> D["Enumerate Entries"]
    D --> E["Check File Type"]
    E --> F{"Class Candidate?"}
    F -->|"No"| D
    F -->|"Yes"| G["Validate File"]
    G --> H["Build Input Entry"]
    H --> D
    D --> I["Build Directory Manifest"]
```

### 7.3 路径约束

- 所有 Entry 必须相对于根目录记录。
- 不允许 `..` 越界。
- 不允许默认跟随符号链接。
- 文件扫描必须处理访问权限错误。
- 单个文件错误不得默认导致整个目录扫描失败。

### 7.4 扫描结果

支持：

- Complete。
- CompleteWithWarnings。
- Partial。
- Failed。
- Cancelled。

不能将部分扫描结果标记为 Complete。

---

## 8. Archive Security

Archive 读取属于不可信输入处理，必须建立明确资源限制。

### 8.1 安全风险

| 风险 | 处理策略 |
|---|---|
| ZIP Slip | 校验 Entry 路径 |
| ZIP Bomb | 压缩比与解压大小限制 |
| 超大 Entry | 单 Entry 大小限制 |
| Entry 数量攻击 | 最大 Entry 数限制 |
| 超大归档 | 最大归档大小限制 |
| 重复 Entry | 独立身份和诊断 |
| 恶意压缩数据 | 解压错误隔离 |
| 超长文件名 | 文件名长度限制 |
| 符号链接 | 默认不跟随、不自动提取 |
| 加密 Entry | 明确标记不支持 |

### 8.2 资源限制配置

```rust
pub struct ArchiveSecurityLimits {
    pub maximum_archive_size: u64,
    pub maximum_entry_count: u64,
    pub maximum_entry_uncompressed_size: u64,
    pub maximum_total_uncompressed_size: u64,
    pub maximum_compression_ratio: u32,
    pub maximum_entry_name_length: usize,
}
```

具体默认值应根据真实样本、测试设备和性能测试确定，并允许用户配置受控上限。

### 8.3 解压策略

M5 默认不需要将整个 JAR 解压到文件系统。

采用按 Entry 读取的流式策略：

```text
Archive
  ↓
Read Central Directory
  ↓
Select Class Entry
  ↓
Bounded Entry Reader
  ↓
Class Byte Stream
  ↓
M1 Parser
```

### 8.4 路径安全补充

如果将来需要导出或提取 Entry，必须：

1. 校验 Entry 路径。
2. 拒绝绝对路径。
3. 拒绝路径穿越。
4. 校验规范化后的目标路径仍位于输出根目录内。
5. 防止符号链接造成目录逃逸。
6. 使用安全的临时文件和发布机制。

输入扫描与实际解压必须分离。

---

## 9. Content Hash 与变更检测

### 9.1 Hash 策略

使用 SHA-256 作为输入内容完整性标识。

```rust
pub struct ContentHash {
    pub algorithm: HashAlgorithm,
    pub value: String,
}
```

```rust
pub enum HashAlgorithm {
    Sha256,
}
```

### 9.2 Hash 对象

分别计算：

- 原始 Class 文件 Hash。
- 原始 Archive Hash。
- 必要时单个 Archive Entry 的解压内容 Hash。
- 目录输入中每个 Class 文件 Hash。

### 9.3 变更检测

不能只依据：

- 文件名。
- 文件大小。
- 修改时间。

建议组合使用：

1. 文件元数据快速检查。
2. 必要时重新计算 SHA-256。
3. Archive 内容发生变化时重新生成 Manifest。
4. Class Entry 内容变化时更新 Entry Hash。

### 9.4 输入快照

提交反编译任务时必须记录输入快照。

如果原始文件在任务执行期间发生变化，不允许将新旧内容混合处理。

可以采用：

- 打开文件句柄并固定读取对象。
- 任务开始时生成受控输入快照。
- 将需要长期保留的输入内容复制到应用管理的内容存储。

具体方式由输入大小、资源限制和存储策略决定。

---

## 10. Input Content Provider

### 10.1 设计目标

为 M1 Engine 提供统一 Class 字节访问能力。

Engine 不需要了解输入来自独立文件、JAR 还是目录。

### 10.2 接口

```rust
pub trait InputContentProvider: Send + Sync {
    fn open_entry(
        &self,
        entry_id: &InputEntryId,
    ) -> Result<Box<dyn Read + Send>, InputContentError>;
}
```

若 Engine 使用异步读取，则采用对应的异步 Port；不得在同一个接口中混用同步和异步语义。

### 10.3 Provider 实现

```text
InputContentProvider
├── StandaloneClassProvider
├── ArchiveEntryProvider
└── DirectoryClassProvider
```

### 10.4 约束

- 不返回未经验证的路径拼接结果。
- 读取必须遵循资源限制。
- Entry 必须与登记时的输入快照一致。
- 读取失败必须返回结构化错误。
- 不得将整个大型 Archive 无条件加载到内存。
- Provider 不负责解析 Class 内部结构。

---

## 11. 输入持久化模型

### 11.1 数据表

建议建立以下 Metadata 表：

| 表名 | 用途 |
|---|---|
| `inputs` | 输入主记录 |
| `input_entries` | Class 输入条目 |
| `input_manifests` | 输入清单 |
| `input_diagnostics` | 输入诊断 |
| `input_snapshots` | 输入快照 |
| `input_hashes` | 内容 Hash |

具体 SQL 类型、索引和迁移机制遵循 JRX-TECH-011。

### 11.2 输入主记录

```sql
CREATE TABLE inputs (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    source_kind TEXT NOT NULL,
    source_reference TEXT NOT NULL,
    source_hash TEXT,
    status TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
```

### 11.3 Entry 记录

```sql
CREATE TABLE input_entries (
    id TEXT PRIMARY KEY,
    input_id TEXT NOT NULL,
    entry_index INTEGER,
    entry_name TEXT NOT NULL,
    binary_name TEXT,
    content_size INTEGER NOT NULL,
    content_hash TEXT,
    status TEXT NOT NULL,
    FOREIGN KEY(input_id) REFERENCES inputs(id)
);
```

以上 SQL 为逻辑结构示例，实际迁移必须增加必要的约束、索引和外键配置。

### 11.4 持久化原则

- 不在 SQLite 保存完整 Class 字节。
- 原始文件默认保留在用户指定位置。
- 输入 Manifest 可以作为 Metadata 持久化。
- 若采用应用管理的输入快照，其内容应由文件系统存储。
- 数据库记录必须能追溯原始来源。

---

## 12. Application Service 接口

### 12.1 InputApplicationService

```rust
pub trait InputApplicationService: Send + Sync {
    fn register(
        &self,
        request: RegisterInputRequest,
    ) -> Result<InputDto, ApplicationError>;

    fn inspect(
        &self,
        input_id: &InputId,
    ) -> Result<InputInspectionDto, ApplicationError>;

    fn scan(
        &self,
        request: ScanInputRequest,
    ) -> Result<InputScanResultDto, ApplicationError>;

    fn get(
        &self,
        input_id: &InputId,
    ) -> Result<Option<InputDto>, ApplicationError>;

    fn list(
        &self,
        query: InputQuery,
    ) -> Result<Page<InputDto>, ApplicationError>;

    fn remove(
        &self,
        input_id: &InputId,
        policy: InputRemovalPolicy,
    ) -> Result<(), ApplicationError>;
}
```

如果项目已采用异步服务接口，本接口必须统一调整为异步形式。

### 12.2 扫描请求

```rust
pub struct ScanInputRequest {
    pub input_id: InputId,
    pub options: InputScanOptions,
}

pub struct InputScanOptions {
    pub recursive: bool,
    pub calculate_entry_hashes: bool,
    pub detect_multi_release: bool,
    pub limits: InputResourceLimits,
}
```

### 12.3 扫描结果

```rust
pub struct InputScanResultDto {
    pub input_id: InputId,
    pub status: InputScanStatus,
    pub total_entries: u64,
    pub class_entries: u64,
    pub rejected_entries: u64,
    pub diagnostics: Vec<InputDiagnosticDto>,
}
```

---

## 13. 输入生命周期

### 13.1 状态转换

```mermaid
stateDiagram-v2
    [*] --> Registered
    Registered --> Inspecting
    Inspecting --> Ready
    Inspecting --> ReadyWithWarnings
    Inspecting --> Invalid
    Inspecting --> Cancelled
    Ready --> Changed
    ReadyWithWarnings --> Changed
    Changed --> Inspecting
    Invalid --> Inspecting
    Ready --> Unavailable
    ReadyWithWarnings --> Unavailable
```

### 13.2 生命周期约束

- Registered 只代表登记成功。
- Ready 代表输入扫描和必要验证完成。
- ReadyWithWarnings 表示存在警告但仍可使用。
- Invalid 不得提交正常反编译任务。
- Changed 必须重新确认输入快照。
- Unavailable 不得继续读取原始输入。
- 取消扫描不能伪装为完整扫描。

### 13.3 删除策略

```rust
pub enum InputRemovalPolicy {
    RemoveMetadataOnly,
    RemoveManagedSnapshot,
    RemoveMetadataAndManagedSnapshot,
}
```

不得删除用户提供的原始 Class、JAR 或目录内容。

---

## 14. 性能设计

### 14.1 大型 Archive

必须：

- 流式读取。
- 限制并发 Entry Reader。
- 避免整个 Archive 加载到内存。
- 避免重复计算同一内容 Hash。
- 支持扫描取消。
- 支持资源超限诊断。

### 14.2 目录扫描

- 使用受控遍历。
- 支持取消。
- 支持扫描数量限制。
- 不在 UI 线程执行。
- 避免无界并发文件读取。

### 14.3 Hash 计算

Hash 应采用流式计算，避免将大型文件全部读入内存。

### 14.4 性能验收

使用不同规模的 Class、JAR 和目录建立测试基线。

至少记录：

- 输入大小。
- Entry 数量。
- Class 数量。
- 扫描时间。
- Hash 时间。
- 峰值内存。
- 取消响应时间。

不在没有实测数据时预设虚假的性能保证。

---

## 15. 测试方案

### 15.1 单元测试

- 文件类型识别。
- Class Magic 检查。
- Archive Entry 名称解析。
- Multi-Release Entry 识别。
- Hash 计算。
- 状态转换。
- 路径校验。
- 资源限制。

### 15.2 集成测试

- 单 Class 登记。
- JAR 扫描。
- ZIP 扫描。
- 目录递归扫描。
- 输入变化检测。
- Archive Entry 流式读取。
- 输入 Metadata 持久化。
- 删除策略。

### 15.3 安全测试

必须覆盖：

- ZIP Slip。
- ZIP Bomb。
- 超大 Entry。
- 超量 Entry。
- 重复 Entry。
- 非法 Entry 名称。
- 恶意压缩数据。
- 加密 Entry。
- 符号链接越界。
- 路径穿越。
- 输入文件扫描期间被替换。

### 15.4 测试矩阵

| 编号 | 测试场景 | 验收标准 |
|---|---|---|
| INPUT-001 | 单 Class 输入 | 正确登记 |
| INPUT-002 | JAR 输入 | 正确扫描 |
| INPUT-003 | ZIP 输入 | 正确扫描 |
| INPUT-004 | 目录输入 | 正确发现 Class |
| INPUT-005 | 非 Class 文件 | 不误识别 |
| INPUT-006 | 无效 Class 魔数 | 明确诊断 |
| INPUT-007 | 重复 Archive Entry | 不静默覆盖 |
| INPUT-008 | Multi-Release JAR | 正确识别 |
| INPUT-009 | ZIP Slip | 安全拒绝 |
| INPUT-010 | ZIP Bomb | 资源限制生效 |
| INPUT-011 | 超大 Entry | 受控拒绝 |
| INPUT-012 | 超量 Entry | 受控拒绝 |
| INPUT-013 | 输入文件变化 | 正确标记 Changed |
| INPUT-014 | Archive Entry 读取 | 字节一致 |
| INPUT-015 | 取消扫描 | 正确标记 Cancelled |
| INPUT-016 | 原始文件只读 | 不发生修改 |
| INPUT-017 | 大型 JAR | 内存受控 |
| INPUT-018 | 输入元数据恢复 | 重启后可查询 |

---

## 16. 实施任务清单

| 编号 | 任务 | 优先级 |
|---|---|---|
| INPUT-T001 | 建立 Input Domain Model | P0 |
| INPUT-T002 | 建立 InputSourceResolver | P0 |
| INPUT-T003 | 实现 InputTypeDetector | P0 |
| INPUT-T004 | 实现 Single Class Adapter | P0 |
| INPUT-T005 | 实现 Archive Adapter | P0 |
| INPUT-T006 | 实现 Directory Adapter | P0 |
| INPUT-T007 | 实现 Archive Security Validator | P0 |
| INPUT-T008 | 实现 Archive Manifest | P0 |
| INPUT-T009 | 实现 Content Hash Service | P0 |
| INPUT-T010 | 实现 Input Manifest Builder | P0 |
| INPUT-T011 | 实现 InputContentProvider | P0 |
| INPUT-T012 | 实现 Input Repository | P0 |
| INPUT-T013 | 实现 Input Application Service | P0 |
| INPUT-T014 | 实现输入变更检测 | P1 |
| INPUT-T015 | 实现输入快照机制 | P1 |
| INPUT-T016 | 完成安全测试 | P0 |
| INPUT-T017 | 完成性能测试 | P1 |

---

## 17. WF-103 完成标准

- [ ] 支持单 Class 输入。
- [ ] 支持 JAR 输入。
- [ ] 支持 ZIP 输入。
- [ ] 支持目录输入。
- [ ] 输入识别机制完成。
- [ ] Archive Manifest 完成。
- [ ] Multi-Release JAR 识别完成。
- [ ] 重复 Entry 处理完成。
- [ ] ZIP 安全防护完成。
- [ ] Content Hash 完成。
- [ ] 输入变更检测完成。
- [ ] InputContentProvider 完成。
- [ ] 输入 Metadata 持久化完成。
- [ ] Application Service 集成完成。
- [ ] 安全测试通过。
- [ ] 真实 JAR 集成测试通过。
- [ ] 大型输入性能测试通过。

**必须通过不可信 Archive 输入安全测试，才能将 WF-103 标记为 Accepted。**

---

## 18. 后续工作

下一工作包：

**JRX-M5-WF-104《Pipeline Integration 实施方案》**

将把 M1–M4 Engine 串联为统一反编译 Pipeline，重点定义：

- Pipeline Stage Contract。
- Stage 输入输出。
- Stage Dependency。
- Class 与 Method 级执行策略。
- 阶段间数据传递。
- Pipeline Context。
- Partial/Unsupported/Failed 状态传播。
- Cancellation 与 Resource Limits。
- Provenance 和诊断聚合。
- Pipeline 集成测试与验收。

M5 继续按原定 12 个工作包推进。