# JRX-TECH-011《SQLite 数据架构规范》

- **规范编号**：JRX-TECH-011
- **规范名称**：SQLite Data Architecture Specification
- **所属系列**：JRX-TECH
- **版本**：1.0
- **状态**：未接线的设计基线（实现已删除，见 JRX-TECH-010 ADR-012）
- **适用产品**：Classveil / Classveil Desktop / classveil CLI
- **技术基线**：Rust + SQLite
- **前置规范**：
  - JRX-TECH-010《缓存与持久化架构规范》
- **后续规范**：
  - JRX-TECH-012《Artifact Storage Architecture》

> **顶注（2026-12-01，JRX-TECH-010 ADR-012）**：本文描述的数据库、表结构与迁移在
> 当前代码中**不存在**：`classveil-infrastructure` 的 `database/`、`project.rs`、`task/`、
> `result/`、`diagnostics.rs`、`artifact/` 已删除，`rusqlite`（含 `libsqlite3-sys`/`hashlink`）
> 已退出 `Cargo.lock`，`CV-INF-DB-*` 与 `Sqlite*Error` 系列错误码已撤销（保留登记，不再分配）。
> 运行时不打开也不创建任何 `.sqlite` 文件。本文保留作为日后启用时的完整设计基线；启用前
> 不得以本文描述的行为对外许诺能力。

---

## 1. 概述

### 1.1 建设背景

Classveil 采用 Local-first、Offline-first 产品架构。

SQLite 是本地持久化基础设施，负责保存产品运行所需的结构化数据，包括：

- 项目元数据。
- 输入文件及归档索引元数据。
- 分析任务记录。
- Pipeline 执行记录。
- Stage 执行记录。
- 分析结果索引。
- Artifact 元数据。
- 运行诊断记录。
- 缓存索引与管理信息。
- 用户工作区和分析配置。

Classveil 的反编译过程会产生大量二进制数据、AST、IR、源码和中间分析产物。这些内容不适合全部放入 SQLite。

因此，必须建立清晰的数据边界，避免 SQLite 被用作大型二进制对象存储。

### 1.2 建设目标

| 目标 | 说明 |
|---|---|
| 数据域划分 | 明确各类结构化数据归属 |
| 实体模型 | 建立核心数据实体及关系 |
| 数据完整性 | 通过约束保证数据一致性 |
| 事务治理 | 明确事务边界和提交策略 |
| 并发访问 | 控制读写竞争 |
| Schema 管理 | 支持数据库版本迁移 |
| 故障恢复 | 支持异常退出后的数据恢复 |
| 数据清理 | 支持项目、任务和历史数据清理 |
| 跨平台 | 保证 Windows、macOS、Linux 行为一致 |

### 1.3 非目标

本规范不负责：

- Cache 算法。
- Artifact 文件目录设计。
- 大型二进制对象存储。
- Rust ORM 的最终选型。
- UI 数据状态管理。
- 分析 Engine 内部数据模型。
- 云端数据库。
- 多用户远程数据库。
- 分布式事务。

---

## 2. SQLite 技术定位

### 2.1 核心定位

SQLite 是 Classveil 本地结构化数据持久化引擎。

主要负责：

1. 结构化元数据存储。
2. Task 和 Pipeline 执行状态持久化。
3. 分析结果索引。
4. Artifact 元数据管理。
5. 数据库级事务。
6. Schema 版本管理。
7. 数据完整性约束。

### 2.2 存储边界

| 数据 | SQLite | 文件系统 |
|---|---|---|
| Project Metadata | 是 | 否 |
| Task Metadata | 是 | 否 |
| Pipeline Metadata | 是 | 否 |
| Stage Metadata | 是 | 否 |
| Class 原始内容 | 否 | 输入文件或归档 |
| 字节码模型 | 默认否 | 按需缓存 |
| CFG | 默认否 | 按需缓存 |
| IR | 默认否 | 按需缓存 |
| Java AST | 默认否 | 按需缓存或产物 |
| 反编译源码 | 否 | 是 |
| 分析报告文件 | 否 | 是 |
| Artifact 元数据 | 是 | 否 |
| Artifact 内容 | 否 | 是 |
| Cache Index | 是 | 可重建缓存文件 |
| 运行日志 | 仅索引或摘要 | 日志文件 |

### 2.3 禁止事项

禁止：

- 将大型 Class、JAR、WAR 直接保存为 SQLite BLOB。
- 将完整 AST 或 CFG 长期保存为普通业务表。
- 将最终源码全文写入 SQLite。
- 将缓存文件内容直接嵌入 SQLite。
- 在 SQLite 中维护第二份 Artifact 文件内容。
- 将数据库文件直接暴露给 Engine。

允许对小型、边界明确且有明确业务价值的二进制字段使用 BLOB，但必须设定大小上限和用途约束。

---

## 3. 总体数据架构

### 3.1 数据访问架构

```mermaid
flowchart TB
    subgraph Consumers["Application Consumers"]
        APP["Application Services"]
        TASK["Task Runtime"]
        PIPE["Pipeline Runtime"]
        CACHE["Cache Runtime"]
    end

    subgraph Persistence["Persistence Layer"]
        REPO["Repository Interfaces"]
        UOW["Unit of Work"]
        COORD["Persistence Coordinator"]
    end

    subgraph SQLiteAdapter["SQLite Infrastructure"]
        POOL["Connection Manager"]
        MIG["Migration Manager"]
        TX["Transaction Manager"]
        REPOIMPL["Repository Implementations"]
    end

    subgraph Database["Classveil Database"]
        SYS["System Domain"]
        PROJECT["Project Domain"]
        EXEC["Execution Domain"]
        ANALYSIS["Analysis Domain"]
        ART["Artifact Metadata"]
        CACHEMETA["Cache Metadata"]
        DIAG["Diagnostics"]
    end

    APP --> REPO
    TASK --> REPO
    PIPE --> REPO
    CACHE --> REPO

    REPO --> REPOIMPL
    UOW --> TX
    COORD --> UOW

    REPOIMPL --> POOL
    POOL --> TX
    MIG --> TX

    TX --> SYS
    TX --> PROJECT
    TX --> EXEC
    TX --> ANALYSIS
    TX --> ART
    TX --> CACHEMETA
    TX --> DIAG
```

### 3.2 依赖规则

1. Application 依赖 Repository Interface。
2. Repository Interface 不依赖 SQLite。
3. SQLite Adapter 实现 Repository Interface。
4. Engine 不直接访问数据库。
5. Desktop 和 CLI 不直接操作 SQLite。
6. 所有持久化写入必须通过 Application Persistence Services。
7. Migration Manager 仅负责数据库 Schema 生命周期。

### 3.3 数据访问分层

```text
Application Services
        |
        v
Persistence Interfaces
        |
        v
SQLite Adapter
        |
        +-- Connection Manager
        +-- Transaction Manager
        +-- Migration Manager
        +-- Repository Implementations
        |
        v
SQLite Database
```

---

## 4. 数据域划分

### 4.1 Domain 划分

Classveil SQLite 数据库按照业务职责划分为以下逻辑数据域。

| 数据域 | 主要职责 | 核心实体 |
|---|---|---|
| System | 产品运行和配置 | SystemConfig |
| Project | 项目及输入管理 | Project、InputSource |
| Execution | 任务执行管理 | Task、PipelineRun、StageRun |
| Analysis | 分析结果索引 | AnalysisResult |
| Artifact | 产物元数据 | Artifact |
| Cache | 缓存管理元数据 | CacheEntry |
| Diagnostics | 诊断与错误记录 | Diagnostic |
| Workspace | 用户工作区 | Workspace、RecentProject |

### 4.2 数据域关系

```mermaid
flowchart TD
    SYSTEM["System Domain"]
    WORKSPACE["Workspace Domain"]
    PROJECT["Project Domain"]
    EXEC["Execution Domain"]
    ANALYSIS["Analysis Domain"]
    ART["Artifact Domain"]
    CACHE["Cache Domain"]
    DIAG["Diagnostics Domain"]

    WORKSPACE --> PROJECT
    PROJECT --> EXEC
    EXEC --> ANALYSIS
    ANALYSIS --> ART
    EXEC --> DIAG
    PROJECT --> CACHE
    SYSTEM --> WORKSPACE
```

### 4.3 逻辑隔离

各数据域可以使用独立 Repository，但 V1 使用单个 SQLite 数据库文件。

这样可以：

- 简化本地部署。
- 统一事务管理。
- 简化备份。
- 降低跨数据库一致性复杂度。
- 支持统一 Schema Migration。

数据域隔离通过表命名、Repository 边界和迁移模块实现，不采用多数据库文件拆分。

---

## 5. 核心实体模型

### 5.1 Project

Project 表示一个用户管理的 Java 分析项目。

| 字段 | 类型 | 约束 | 说明 |
|---|---|---|---|
| id | TEXT | PK | 项目 ID |
| name | TEXT | NOT NULL | 项目名称 |
| description | TEXT | NULL | 项目描述 |
| project_type | TEXT | NOT NULL | 项目类型 |
| root_path | TEXT | NOT NULL | 项目根路径 |
| status | TEXT | NOT NULL | 项目状态 |
| created_at | INTEGER | NOT NULL | 创建时间 |
| updated_at | INTEGER | NOT NULL | 更新时间 |

约束：

- 项目 ID 全局唯一。
- 项目路径不作为唯一身份。
- 同一路径允许建立多个逻辑项目。
- 路径必须经过规范化处理。
- 项目名称不要求全局唯一。

### 5.2 InputSource

InputSource 表示项目使用的分析输入。

| 字段 | 类型 | 约束 | 说明 |
|---|---|---|---|
| id | TEXT | PK | 输入 ID |
| project_id | TEXT | FK | 所属项目 |
| name | TEXT | NOT NULL | 输入名称 |
| source_type | TEXT | NOT NULL | 输入类型 |
| source_path | TEXT | NOT NULL | 输入路径 |
| fingerprint | TEXT | NULL | 内容指纹 |
| size_bytes | INTEGER | NULL | 输入大小 |
| modified_at | INTEGER | NULL | 文件修改时间 |
| created_at | INTEGER | NOT NULL | 创建时间 |

支持的输入类型：

- CLASS。
- JAR。
- WAR。
- DIRECTORY。
- ZIP。
- 其他经过支持性验证的 Java 归档格式。

原始输入内容不写入 SQLite。

### 5.3 Task

Task 表示一次应用级分析任务。

| 字段 | 类型 | 约束 | 说明 |
|---|---|---|---|
| id | TEXT | PK | Task ID |
| project_id | TEXT | FK | 所属项目 |
| name | TEXT | NULL | 任务名称 |
| task_type | TEXT | NOT NULL | 任务类型 |
| status | TEXT | NOT NULL | 当前状态 |
| priority | INTEGER | NOT NULL | 优先级 |
| progress | REAL | NOT NULL | 进度 |
| started_at | INTEGER | NULL | 开始时间 |
| completed_at | INTEGER | NULL | 完成时间 |
| created_at | INTEGER | NOT NULL | 创建时间 |
| updated_at | INTEGER | NOT NULL | 更新时间 |
| error_code | TEXT | NULL | 错误代码 |
| error_message | TEXT | NULL | 错误摘要 |

Task 状态必须与 TECH-007 定义的状态机保持一致。

数据库存储状态不构成第二套 Task 状态机。

### 5.4 PipelineRun

PipelineRun 表示 Task 内的一次 Pipeline 执行实例。

| 字段 | 类型 | 约束 | 说明 |
|---|---|---|---|
| id | TEXT | PK | Pipeline Run ID |
| task_id | TEXT | FK | 所属 Task |
| pipeline_type | TEXT | NOT NULL | Pipeline 类型 |
| status | TEXT | NOT NULL | 执行状态 |
| started_at | INTEGER | NULL | 开始时间 |
| completed_at | INTEGER | NULL | 完成时间 |
| created_at | INTEGER | NOT NULL | 创建时间 |

### 5.5 StageRun

StageRun 表示 Pipeline 内一个 Stage 的执行记录。

| 字段 | 类型 | 约束 | 说明 |
|---|---|---|---|
| id | TEXT | PK | Stage Run ID |
| pipeline_run_id | TEXT | FK | 所属 Pipeline |
| stage_id | TEXT | NOT NULL | Stage 定义 ID |
| stage_name | TEXT | NOT NULL | Stage 名称 |
| status | TEXT | NOT NULL | 执行状态 |
| attempt | INTEGER | NOT NULL | 执行次数 |
| started_at | INTEGER | NULL | 开始时间 |
| completed_at | INTEGER | NULL | 完成时间 |
| error_code | TEXT | NULL | 错误代码 |
| error_message | TEXT | NULL | 错误摘要 |

### 5.6 AnalysisResult

AnalysisResult 表示一次分析产生的结构化结果索引。

| 字段 | 类型 | 约束 | 说明 |
|---|---|---|---|
| id | TEXT | PK | 结果 ID |
| task_id | TEXT | FK | 所属 Task |
| pipeline_run_id | TEXT | FK | 所属 Pipeline |
| result_type | TEXT | NOT NULL | 结果类型 |
| status | TEXT | NOT NULL | 结果状态 |
| input_fingerprint | TEXT | NOT NULL | 输入指纹 |
| engine_version | TEXT | NOT NULL | Engine 版本 |
| result_fingerprint | TEXT | NULL | 结果指纹 |
| created_at | INTEGER | NOT NULL | 创建时间 |

AnalysisResult 不保存完整分析对象。

结果内容由 Artifact Storage 或其他经过定义的结果存储负责。

### 5.7 Artifact

Artifact 表示分析产物的元数据。

| 字段 | 类型 | 约束 | 说明 |
|---|---|---|---|
| id | TEXT | PK | Artifact ID |
| analysis_result_id | TEXT | FK | 所属分析结果 |
| artifact_type | TEXT | NOT NULL | 产物类型 |
| logical_path | TEXT | NOT NULL | 逻辑路径 |
| storage_key | TEXT | NOT NULL | 存储标识 |
| fingerprint | TEXT | NOT NULL | 内容指纹 |
| size_bytes | INTEGER | NOT NULL | 文件大小 |
| status | TEXT | NOT NULL | 产物状态 |
| created_at | INTEGER | NOT NULL | 创建时间 |

实际文件路径和存储布局由 TECH-012 定义。

### 5.8 CacheEntry

CacheEntry 表示缓存索引元数据。

| 字段 | 类型 | 约束 | 说明 |
|---|---|---|---|
| id | TEXT | PK | 缓存记录 ID |
| namespace | TEXT | NOT NULL | Namespace |
| cache_key | TEXT | NOT NULL | Cache Key |
| schema_version | INTEGER | NOT NULL | Schema 版本 |
| engine_version | TEXT | NOT NULL | Engine 版本 |
| storage_key | TEXT | NULL | 缓存对象位置标识 |
| size_bytes | INTEGER | NOT NULL | 缓存大小 |
| status | TEXT | NOT NULL | 缓存状态 |
| created_at | INTEGER | NOT NULL | 创建时间 |
| last_accessed_at | INTEGER | NULL | 最后访问时间 |

约束：

- `(namespace, cache_key)` 必须唯一。
- 缓存内容不存储在该表中。
- 缓存索引可以重建。
- CacheEntry 不属于用户正式分析成果。

### 5.9 Diagnostic

Diagnostic 表示需要持久保留的结构化诊断记录。

| 字段 | 类型 | 约束 | 说明 |
|---|---|---|---|
| id | TEXT | PK | 诊断 ID |
| task_id | TEXT | NULL | 关联 Task |
| pipeline_run_id | TEXT | NULL | 关联 Pipeline |
| stage_run_id | TEXT | NULL | 关联 Stage |
| severity | TEXT | NOT NULL | 严重级别 |
| category | TEXT | NOT NULL | 诊断类别 |
| code | TEXT | NOT NULL | 诊断代码 |
| message | TEXT | NOT NULL | 诊断摘要 |
| details_ref | TEXT | NULL | 详细信息引用 |
| created_at | INTEGER | NOT NULL | 发生时间 |

完整日志和大型诊断详情不直接存入该表。

---

## 6. 实体关系模型

### 6.1 ER 图

```mermaid
erDiagram
    PROJECT ||--o{ INPUT_SOURCE : contains
    PROJECT ||--o{ TASK : owns
    TASK ||--o{ PIPELINE_RUN : executes
    PIPELINE_RUN ||--o{ STAGE_RUN : contains
    TASK ||--o{ ANALYSIS_RESULT : produces
    PIPELINE_RUN ||--o{ ANALYSIS_RESULT : produces
    ANALYSIS_RESULT ||--o{ ARTIFACT : generates
    TASK ||--o{ DIAGNOSTIC : reports
    PIPELINE_RUN ||--o{ DIAGNOSTIC : reports
    STAGE_RUN ||--o{ DIAGNOSTIC : reports

    PROJECT {
        text id PK
        text name
        text root_path
        text status
    }

    INPUT_SOURCE {
        text id PK
        text project_id FK
        text source_type
        text source_path
        text fingerprint
    }

    TASK {
        text id PK
        text project_id FK
        text task_type
        text status
        integer created_at
    }

    PIPELINE_RUN {
        text id PK
        text task_id FK
        text pipeline_type
        text status
    }

    STAGE_RUN {
        text id PK
        text pipeline_run_id FK
        text stage_id
        text status
    }

    ANALYSIS_RESULT {
        text id PK
        text task_id FK
        text pipeline_run_id FK
        text result_type
        text status
    }

    ARTIFACT {
        text id PK
        text analysis_result_id FK
        text artifact_type
        text storage_key
    }

    DIAGNOSTIC {
        text id PK
        text task_id
        text severity
        text code
    }
```

### 6.2 关系约束

| 关系 | 基数 | 约束 |
|---|---|---|
| Project - InputSource | 1:N | 输入属于一个项目 |
| Project - Task | 1:N | Task 属于一个项目 |
| Task - PipelineRun | 1:N | Task 可以执行多个 Pipeline |
| PipelineRun - StageRun | 1:N | Pipeline 包含多个 Stage 执行记录 |
| Task - AnalysisResult | 1:N | Task 可以产生多个结果 |
| AnalysisResult - Artifact | 1:N | 结果可以产生多个产物 |
| Task - Diagnostic | 1:N | Task 可以产生多个诊断 |

### 6.3 外键规则

必须启用 SQLite 外键约束。

默认删除策略：

- Project 删除采用受控级联清理。
- Task 删除不能自动删除 Artifact 文件。
- AnalysisResult 删除必须经过产物引用检查。
- Artifact 元数据删除必须与文件系统清理协调。
- CacheEntry 删除不影响正式分析结果。
- Diagnostic 删除遵循历史保留策略。

涉及跨数据库记录与文件系统资源的删除，不能依赖 SQLite `ON DELETE CASCADE` 单独完成。

---

## 7. 数据类型规范

### 7.1 基础类型

| 业务类型 | SQLite 类型 | 说明 |
|---|---|---|
| ID | TEXT | UUID 或稳定 ID |
| Name | TEXT | UTF-8 文本 |
| Description | TEXT | 可空文本 |
| Status | TEXT | 枚举字符串 |
| Boolean | INTEGER | 0 或 1 |
| Timestamp | INTEGER | Unix 时间戳 |
| Size | INTEGER | 字节数 |
| Progress | REAL | 0.0 到 1.0 |
| Fingerprint | TEXT | 十六进制摘要 |
| Structured Metadata | TEXT | JSON 文本 |

### 7.2 时间规范

统一采用 UTC Unix 时间戳。

建议使用毫秒精度。

禁止：

- 同一字段混用秒和毫秒。
- 使用本地时区时间作为持久化时间。
- 使用非标准日期字符串作为排序依据。

### 7.3 枚举规范

状态等枚举使用稳定字符串。

例如：

- `pending`
- `running`
- `completed`
- `failed`
- `cancelled`
- `interrupted`

枚举值必须与领域模型保持一致。

不能通过数据库字段直接创建未经领域验证的状态。

### 7.4 JSON 字段

JSON 仅用于具有结构变化需求的辅助元数据。

以下内容不应使用 JSON 字段替代关系模型：

- Task 与 Project 关系。
- Pipeline 与 Stage 关系。
- Artifact 与 AnalysisResult 关系。
- 需要频繁过滤和索引的状态。
- 需要外键约束的实体关联。

---

## 8. 数据库约束与索引

### 8.1 主键

所有核心实体必须具有稳定主键。

V1 推荐使用 UUID 字符串作为实体 ID。

### 8.2 唯一约束

至少建立以下唯一约束：

| 表 | 唯一约束 |
|---|---|
| Project | id |
| InputSource | id |
| Task | id |
| PipelineRun | id |
| StageRun | id |
| AnalysisResult | id |
| Artifact | id |
| CacheEntry | namespace + cache_key |
| Diagnostic | id |

### 8.3 索引策略

| 表 | 索引 | 用途 |
|---|---|---|
| Project | status | 项目筛选 |
| Project | updated_at | 最近项目 |
| InputSource | project_id | 项目输入查询 |
| Task | project_id, created_at | 项目任务历史 |
| Task | status, created_at | 任务状态查询 |
| PipelineRun | task_id | Pipeline 查询 |
| StageRun | pipeline_run_id | Stage 查询 |
| StageRun | status | 执行状态查询 |
| AnalysisResult | task_id | 分析结果查询 |
| Artifact | analysis_result_id | 产物查询 |
| CacheEntry | namespace, cache_key | 缓存定位 |
| CacheEntry | last_accessed_at | 淘汰候选查询 |
| Diagnostic | task_id, created_at | 诊断查询 |

### 8.4 索引原则

- 仅为实际查询路径建立索引。
- 避免过多索引影响写入性能。
- 高频过滤字段优先建立组合索引。
- 时间字段应明确排序方向。
- 不能仅为了未来可能的查询提前建立大量索引。

---

## 9. 数据库连接管理

### 9.1 连接模型

V1 采用单数据库文件、多连接访问模型。

建议：

- 单一受控写入通道。
- 有界读取连接池。
- Repository 不持有全局可变 Connection。
- 连接生命周期由 SQLite Adapter 管理。
- 所有连接采用统一初始化配置。

### 9.2 并发访问

SQLite 支持并发读取，但写事务之间仍存在竞争。

因此采用：

```mermaid
flowchart TD
    A["Application Requests"] --> B["Repository Layer"]
    B --> C{"Read or Write?"}
    C -->|Read| D["Bounded Read Connections"]
    C -->|Write| E["Serialized Write Queue"]
    D --> F["SQLite Database"]
    E --> F
```

### 9.3 写入协调

写入请求应通过受控写入协调器提交。

不允许多个业务模块各自建立不受管理的写入线程。

写入队列必须有界。

队列达到容量上限时，应采用明确的背压或拒绝策略。

### 9.4 WAL 模式

V1 推荐采用 SQLite WAL 模式。

优势：

- 读写并发能力更好。
- 读取操作通常不会阻塞写入。
- 减少频繁写入导致的读阻塞。

启用 WAL 后必须正确处理：

- WAL 文件。
- SHM 文件。
- Checkpoint。
- 应用关闭。
- 数据库备份。

不能只复制主数据库文件作为运行中数据库的完整备份。

### 9.5 Busy Timeout

应配置有限的 Busy Timeout。

数据库锁竞争超过允许时间后，返回明确错误。

禁止无限等待数据库锁。

---

## 10. 事务管理

### 10.1 事务原则

每个事务必须具有明确的业务边界。

不允许：

- 长时间持有数据库事务执行反编译。
- 在事务中执行大型文件写入。
- 在事务中等待用户交互。
- 在事务中等待长时间网络或 IO 操作。
- 将整个 Task 生命周期放入一个事务。

### 10.2 事务类型

| 类型 | 说明 |
|---|---|
| Read Transaction | 一致性读取 |
| Write Transaction | 单次写入 |
| Batch Transaction | 小批量结构化写入 |
| Migration Transaction | Schema 迁移 |
| Recovery Transaction | 恢复状态更新 |

### 10.3 事务隔离

使用 SQLite 提供的事务机制。

普通业务查询采用短事务。

需要一致性读取时使用显式只读事务。

写入采用明确的事务开始和提交策略。

### 10.4 事务示例

```rust
pub trait UnitOfWork {
    fn begin(&self) -> Result<TransactionHandle, PersistenceError>;

    fn commit(
        &self,
        transaction: TransactionHandle,
    ) -> Result<(), PersistenceError>;

    fn rollback(
        &self,
        transaction: TransactionHandle,
    ) -> Result<(), PersistenceError>;
}
```

实际实现必须避免将数据库连接或事务句柄泄露到 Domain 和 Engine。

### 10.5 批量写入

适合批量事务的场景：

- Stage 状态更新。
- 诊断记录批量写入。
- 输入文件索引更新。
- 缓存索引批量更新。

批量写入必须设置最大批次大小和最大事务持续时间。

---

## 11. Schema Migration

### 11.1 设计目标

数据库 Schema 必须支持显式版本管理。

每次结构变化都必须有对应迁移记录。

### 11.2 Schema Version

使用独立 Migration Version 管理数据库结构。

可使用 SQLite `PRAGMA user_version` 或统一迁移元数据表。

V1 选定一种权威机制，不允许两套版本号互相矛盾。

### 11.3 Migration 结构

```text
migrations/
├── 0001_initial_schema.sql
├── 0002_add_input_fingerprint.sql
├── 0003_add_execution_indexes.sql
└── 0004_add_artifact_metadata.sql
```

### 11.4 迁移规则

1. Migration 必须具有唯一版本号。
2. Migration 必须具有明确执行顺序。
3. 已发布 Migration 不允许直接修改。
4. 新增结构使用新 Migration。
5. Migration 执行前检查数据库版本。
6. Migration 失败必须回滚可回滚的结构变更。
7. 不支持版本升级时必须明确拒绝启动或进入恢复流程。
8. 迁移前应执行必要的备份或具备可恢复机制。

### 11.5 Migration 流程

```mermaid
flowchart TD
    A["Application Startup"] --> B["Open Database"]
    B --> C["Read Schema Version"]
    C --> D{"Version Supported?"}
    D -->|No| E["Reject / Recovery"]
    D -->|Yes| F{"Migration Required?"}
    F -->|No| G["Validate Schema"]
    F -->|Yes| H["Create Backup or Recovery Point"]
    H --> I["Execute Migrations"]
    I --> J["Validate Migration"]
    J --> K["Update Schema Version"]
    K --> G
    G --> L["Enable Application"]
```

### 11.6 降级兼容

V1 不要求支持任意数据库版本降级。

如果新版本已经执行破坏性 Schema 迁移，旧版本不得假设能够继续打开数据库。

应用版本兼容策略应在产品发布和升级流程中统一管理。

---

## 12. 数据一致性

### 12.1 一致性要求

必须保证：

- Task 引用的 Project 存在。
- PipelineRun 引用的 Task 存在。
- StageRun 引用的 PipelineRun 存在。
- AnalysisResult 引用的 Task 存在。
- Artifact 引用的 AnalysisResult 存在。
- CacheEntry 的唯一键不重复。
- 时间字段符合统一格式。
- 状态值属于合法枚举。

### 12.2 状态一致性

Task、PipelineRun、StageRun 状态必须与对应 Runtime 状态机保持一致。

数据库不允许绕过 Application Service 直接改变业务状态。

### 12.3 跨存储一致性

SQLite 与 Artifact Storage 之间采用 TECH-010 定义的提交协调机制。

数据库外键不能保证文件系统资源存在。

因此需要额外执行 Artifact 完整性检查。

### 12.4 数据完整性检查

支持：

- 外键检查。
- Schema 检查。
- 关键索引检查。
- Artifact 引用检查。
- 任务状态一致性检查。
- 数据库完整性检查。

SQLite 完整性检查可结合 `PRAGMA integrity_check` 和 `PRAGMA foreign_key_check`。

---

## 13. 数据清理与保留策略

### 13.1 清理分类

| 数据 | 默认清理策略 |
|---|---|
| 项目 | 用户显式删除 |
| 输入索引 | 随项目管理 |
| 已完成 Task | 按历史保留策略 |
| 失败 Task | 按历史保留策略 |
| PipelineRun | 随 Task 历史管理 |
| StageRun | 随 Pipeline 历史管理 |
| Diagnostic | 按诊断保留策略 |
| CacheEntry | 可独立清理 |
| Artifact 元数据 | 与 Artifact 生命周期协调 |

### 13.2 历史清理

历史清理必须支持：

- 时间范围。
- Task 状态。
- Project 范围。
- 产物保留状态。
- 用户明确保留的数据。

### 13.3 删除顺序

跨存储删除应采用可恢复的状态协调流程：

1. 标记待删除对象。
2. 检查关联关系。
3. 清理或转移 Artifact。
4. 删除关联执行记录。
5. 删除项目或结果元数据。
6. 验证是否存在孤立记录。
7. 完成删除状态。

不能在删除数据库记录后才发现文件系统中的正式产物需要保留。

### 13.4 清理安全

清理逻辑必须避免：

- 路径穿越。
- 删除项目目录之外的文件。
- 删除仍被其他结果引用的 Artifact。
- 将缓存清理误认为项目删除。
- 将逻辑删除误认为物理删除成功。

---

## 14. 数据库备份与恢复

### 14.1 备份目标

支持本地数据库备份，避免应用升级、异常退出和用户操作导致结构化数据丢失。

### 14.2 备份策略

推荐采用 SQLite 官方备份能力或经过验证的安全备份方式。

WAL 模式下不能仅复制主数据库文件并宣称备份完整。

### 14.3 备份内容

至少包括：

- SQLite 数据库。
- 必要的 Schema Version。
- 备份时间。
- 产品版本。
- 数据库版本。
- 备份校验信息。

Artifact 文件是否纳入完整备份，由 TECH-012 的产物存储策略决定。

### 14.4 恢复流程

```mermaid
flowchart TD
    A["Restore Request"] --> B["Validate Backup"]
    B --> C{"Backup Valid?"}
    C -->|No| D["Reject Restore"]
    C -->|Yes| E["Stop Database Access"]
    E --> F["Create Recovery Copy"]
    F --> G["Restore Database"]
    G --> H["Run Integrity Check"]
    H --> I["Validate Schema"]
    I --> J["Validate Artifact References"]
    J --> K["Resume Application"]
```

### 14.5 恢复约束

- 恢复前停止数据库写入。
- 恢复前保留当前数据库副本。
- 恢复后执行完整性检查。
- 检查数据库与 Artifact 的引用关系。
- 失败时不得静默覆盖原始数据库。
- 恢复操作必须记录诊断信息。

---

## 15. 安全规范

### 15.1 SQL 安全

所有业务 SQL 必须使用参数化查询。

禁止将用户输入直接拼接为 SQL 语句。

### 15.2 文件路径安全

数据库中存储的路径必须经过校验。

不能直接将数据库中的路径当作可信路径执行删除或覆盖操作。

### 15.3 数据库文件保护

- 数据库目录应位于用户应用数据目录。
- 不应放在可执行文件安装目录。
- 应用必须明确控制数据库文件权限。
- 不应将数据库文件暴露给不可信插件。
- 不应在日志中输出敏感路径和不必要的输入信息。

### 15.4 输入数据隔离

外部 Java 输入文件的名称、路径、Manifest 内容和归档条目名称均属于不可信数据。

不得直接将其用于 SQL、数据库路径或文件系统操作。

---

## 16. Rust 工程实现约束

### 16.1 SQLite Adapter

SQLite 具体实现必须封装在 Infrastructure 层。

建议逻辑结构：

```text
crates/
├── classveil-persistence/
│   └── src/
│       ├── lib.rs
│       ├── repository/
│       ├── transaction/
│       ├── migration/
│       ├── recovery/
│       └── error.rs
│
├── classveil-infrastructure/
│   └── src/
│       └── sqlite/
│           ├── mod.rs
│           ├── connection.rs
│           ├── pool.rs
│           ├── transaction.rs
│           ├── migration.rs
│           ├── repositories/
│           └── error.rs
```

### 16.2 数据库访问规则

- Repository 不得向外暴露 SQLite 原生类型。
- Application 通过抽象接口访问数据。
- Domain 不依赖 SQL。
- Engine 不依赖 SQLite Crate。
- 数据库连接不得在 UI 线程长期持有。
- 数据库访问必须受控并发。
- 事务必须尽可能短。

### 16.3 异步与阻塞

SQLite 操作属于可能发生阻塞的本地 IO。

如果 Application 使用异步 Runtime：

- 不得在异步执行器的关键调度线程中执行长时间数据库操作。
- 数据库操作应通过受控阻塞执行资源运行。
- 写入应采用统一协调机制。
- 数据库连接池必须有界。

### 16.4 技术选型约束

具体 Rust SQLite 驱动、连接池和迁移工具应在工程实现阶段根据：

- Windows/macOS/Linux 支持情况。
- SQLite 版本。
- 静态链接需求。
- WAL 支持。
- 事务 API。
- 编译和发布复杂度。
- 许可证兼容性。

统一选型。

不得在多个 Crate 中引入互不兼容的 SQLite 驱动实现。

---

## 17. 性能要求

### 17.1 查询性能

核心列表查询必须使用适当索引。

重点关注：

- 最近项目。
- 项目任务列表。
- 活动 Task。
- Pipeline 执行历史。
- Stage 执行历史。
- 分析结果列表。
- Artifact 元数据查询。

### 17.2 写入性能

高频状态更新不能形成过度碎片化写入。

建议：

- 进度更新合并。
- 诊断信息批量写入。
- 状态变化使用明确事务。
- 避免每条字节码指令写入数据库。
- 避免将分析中间对象作为数据库事件持续写入。

### 17.3 数据增长控制

必须为以下数据设置保留策略：

- Task 历史。
- Pipeline 历史。
- Stage 历史。
- Diagnostic。
- CacheEntry。
- 过期索引。

不能无限累积运行记录。

### 17.4 性能验收

应在目标桌面平台上验证：

- 项目列表查询。
- 大量 Task 历史查询。
- Pipeline 历史查询。
- 高频状态更新。
- 大批量诊断写入。
- 数据库迁移。
- WAL Checkpoint。
- 备份和恢复。

具体性能阈值由 TECH-017 测试架构和 TECH-020 工程里程碑结合目标硬件确定。

---

## 18. 数据库初始化流程

### 18.1 初始化步骤

```mermaid
flowchart TD
    A["Application Start"] --> B["Resolve Data Directory"]
    B --> C["Open SQLite Database"]
    C --> D["Configure Connection"]
    D --> E["Enable Foreign Keys"]
    E --> F["Configure Journal Mode"]
    F --> G["Check Schema Version"]
    G --> H["Run Migration"]
    H --> I["Validate Schema"]
    I --> J["Run Recovery"]
    J --> K["Initialize Repositories"]
    K --> L["Enable Application Services"]
```

### 18.2 初始化失败

以下情况必须阻止业务服务启动：

- 数据库文件无法打开。
- 数据库损坏。
- Schema 版本不支持。
- Migration 失败。
- 核心表缺失。
- 必要索引缺失。
- 外键配置未生效。
- 数据库恢复未完成。

不能在数据库初始化失败时自动创建空数据库并覆盖原始数据。

---

## 19. 测试与验收标准

### 19.1 Schema 测试

- [ ] 所有核心表具有主键。
- [ ] 外键约束有效。
- [ ] 唯一约束有效。
- [ ] 索引符合查询需求。
- [ ] 枚举值符合领域规范。
- [ ] 时间格式统一。
- [ ] 不存在不必要的大型 BLOB。

### 19.2 Repository 测试

- [ ] Project CRUD。
- [ ] InputSource CRUD。
- [ ] Task CRUD。
- [ ] PipelineRun CRUD。
- [ ] StageRun CRUD。
- [ ] AnalysisResult CRUD。
- [ ] Artifact Metadata CRUD。
- [ ] CacheEntry CRUD。
- [ ] Diagnostic CRUD。

### 19.3 事务测试

- [ ] 正常提交。
- [ ] 异常回滚。
- [ ] 并发写入。
- [ ] 写入队列背压。
- [ ] Busy Timeout。
- [ ] 事务超时。
- [ ] 重复提交幂等性。

### 19.4 Migration 测试

- [ ] 全新数据库初始化。
- [ ] 历史版本逐级升级。
- [ ] Migration 中断。
- [ ] Migration 失败回滚。
- [ ] Schema 版本校验。
- [ ] 不兼容旧版本拒绝启动。
- [ ] Migration 完成后的完整性校验。

### 19.5 恢复测试

- [ ] WAL 模式恢复。
- [ ] 数据库备份。
- [ ] 数据库恢复。
- [ ] 数据库损坏检测。
- [ ] Artifact 引用一致性检查。
- [ ] 孤立元数据识别。
- [ ] 异常退出后的数据库重新打开。

### 19.6 最终验收

- [ ] SQLite 仅承担结构化持久化职责。
- [ ] 单数据库文件方案成立。
- [ ] 数据域划分明确。
- [ ] 核心实体及关系定义完成。
- [ ] Repository 与 SQLite 解耦。
- [ ] 事务边界明确。
- [ ] WAL 和连接管理明确。
- [ ] Schema Migration 机制明确。
- [ ] 数据删除具备跨存储协调。
- [ ] 备份恢复流程明确。
- [ ] 跨平台行为通过验证。
- [ ] 通过数据完整性和并发测试。

---

## 20. 技术决策记录

| 决策编号 | 决策 | 结论 |
|---|---|---|
| JRX-TECH-011-ADR-001 | 数据库产品 | SQLite |
| JRX-TECH-011-ADR-002 | 数据库文件 | V1 单数据库文件 |
| JRX-TECH-011-ADR-003 | 数据存储定位 | 结构化元数据和运行状态 |
| JRX-TECH-011-ADR-004 | 大型对象存储 | 文件系统 |
| JRX-TECH-011-ADR-005 | 数据访问 | Repository 抽象 |
| JRX-TECH-011-ADR-006 | 并发模型 | 有界读连接 + 受控写入 |
| JRX-TECH-011-ADR-007 | Journal Mode | WAL |
| JRX-TECH-011-ADR-008 | Schema 管理 | 显式 Migration |
| JRX-TECH-011-ADR-009 | 时间格式 | UTC Unix 毫秒 |
| JRX-TECH-011-ADR-010 | 主键 | UUID 字符串 |
| JRX-TECH-011-ADR-011 | 数据域 | 单库逻辑分区 |
| JRX-TECH-011-ADR-012 | 数据恢复 | SQLite 恢复 + 跨存储一致性检查 |

---

## 21. 本规范结论

JRX-TECH-011 建立 Classveil 本地 SQLite 数据架构。

最终采用：

- 单 SQLite 数据库文件。
- 逻辑数据域隔离。
- Repository 数据访问抽象。
- WAL 读写模式。
- 有界读取连接。
- 受控写入协调器。
- 显式 Schema Migration。
- UTC Unix 毫秒时间。
- UUID 字符串主键。
- 结构化元数据与大型文件分离。
- 数据库与 Artifact Storage 的提交协调。

SQLite 不承担大型反编译中间数据和最终产物存储职责。

**本规范完成后，SQLite 作为 Classveil 本地结构化数据持久化基础设施进入技术架构基线。**