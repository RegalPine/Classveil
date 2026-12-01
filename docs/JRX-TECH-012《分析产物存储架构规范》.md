# JRX-TECH-012《分析产物存储架构规范》

- **规范编号**：JRX-TECH-012
- **规范名称**：Artifact Storage Architecture Specification
- **所属系列**：JRX-TECH
- **版本**：1.0
- **状态**：部分接线（生命周期/发布模型仍生效）；**存储层未接线**，见 JRX-TECH-010 ADR-012
- **适用产品**：Classveil / Classveil Desktop / classveil CLI
- **技术基线**：Rust + SQLite + Local Filesystem
- **前置规范**：
  - JRX-TECH-010《缓存与持久化架构规范》
  - JRX-TECH-011《SQLite 数据架构规范》
- **后续规范**：
  - JRX-TECH-013《Desktop Architecture》

> **顶注（2026-12-01，JRX-TECH-010 ADR-012）**：产物元数据行与对象文件的持久化实现已删除。
> 当前：产物字节住在 `MemoryArtifactStorage` （进程内存），无 staging/objects 目录、无原子
> rename、无 `CV-INF-ART-*` 错误码；发布/引用校验/生命周期转换仍是可执行代码（内存适配器），
> 但一行产物的寿命等于进程寿命。用户仍可把源码**手动导出**到自己选定的目录，那是唯一会写
> 磁盘的路径，由用户显式发起。本文的对象存储与库表章节保留为待启用时的设计基线。

---

## 1. 概述

### 1.1 建设背景

Classveil 是 Java 程序逆向分析与源码恢复工作台。

一次完整分析可能产生大量中间数据与最终成果，例如：

- Class 文件解析结果。
- 字节码模型。
- 控制流图。
- 数据流分析结果。
- 类型推断结果。
- 中间表示 IR。
- Java AST。
- Java 源码。
- 分析诊断。
- 质量评估报告。
- 结构化分析报告。
- 导出文件。

这些数据具有不同的生命周期、访问频率、体积和持久化要求。

SQLite 适合管理结构化元数据，但不适合作为所有大型分析产物的统一存储容器。

因此，Classveil 必须建立独立的 Artifact Storage 子系统。

### 1.2 建设目标

1. 建立统一的 Artifact 概念。
2. 明确 Artifact 类型和生命周期。
3. 建立统一的文件系统存储布局。
4. 支持原子写入和提交。
5. 支持内容完整性验证。
6. 支持 Artifact 版本与引用管理。
7. 支持产物清理和空间治理。
8. 支持异常中断后的恢复。
9. 支持 Desktop、CLI 和 Agent Skill 共用产物访问能力。
10. 保证产物存储与反编译 Engine 解耦。

### 1.3 非目标

本规范不负责：

- SQLite Schema 的具体定义。
- Cache 算法和缓存命中策略。
- Engine 内部 IR 的具体结构。
- Java 源码生成规则。
- UI 展示方式。
- 云存储。
- 网络文件系统。
- 分布式对象存储。
- 多设备同步。

---

## 2. Artifact 定义

### 2.1 核心定义

Artifact 是 Classveil 在输入处理、程序分析、源码恢复、质量评估及导出过程中产生的、具有明确身份和生命周期的持久化数据对象。

Artifact 不等同于普通文件。

Artifact 必须具备：

- 唯一身份。
- 类型定义。
- 所属上下文。
- 内容位置。
- 内容指纹。
- 创建时间。
- 生命周期状态。
- 完整性信息。
- 可访问性描述。

### 2.2 Artifact 分类

| 一级类别 | Artifact 类型 | 说明 |
|---|---|---|
| Input | InputSnapshot | 输入快照 |
| Parsing | ClassMetadata | Class 元数据 |
| Parsing | BytecodeModel | 字节码模型 |
| Analysis | ControlFlowGraph | 控制流图 |
| Analysis | DataFlowResult | 数据流分析结果 |
| Analysis | TypeInferenceResult | 类型推断结果 |
| Analysis | IntermediateRepresentation | 中间表示 |
| Analysis | SemanticModel | Java 语义模型 |
| Analysis | JavaAst | Java AST |
| Decompilation | JavaSource | 反编译源码 |
| Diagnostics | DiagnosticReport | 诊断报告 |
| Quality | QualityReport | 质量评估报告 |
| Export | SourceArchive | 源码归档 |
| Export | AnalysisReport | 分析报告 |
| Export | MetadataExport | 元数据导出 |

### 2.3 Artifact 与 Cache 的区别

Artifact 与 Cache 必须严格区分。

| 维度 | Artifact | Cache |
|---|---|---|
| 定位 | 正式分析产物 | 可重建计算数据 |
| 生命周期 | 受项目和结果管理 | 受缓存策略管理 |
| 删除条件 | 引用和保留策略 | 淘汰策略 |
| 用户价值 | 可作为分析成果使用 | 主要用于性能优化 |
| 持久性 | 默认持久 | 可随时清理 |
| 完整性 | 必须验证 | 可通过重建恢复 |
| 元数据 | Artifact Metadata | Cache Metadata |

重要约束：

**不能因为某个文件可以重新计算，就自动将其定义为 Cache；也不能因为某个缓存文件被用户查看过，就将其升级为正式 Artifact。**

Artifact 与 Cache 的分类应由产品业务语义决定。

---

## 3. 总体架构

### 3.1 组件结构

```mermaid
flowchart TB
    subgraph Consumers["Consumers"]
        APP["Application Services"]
        TASK["Task Runtime"]
        PIPE["Pipeline Runtime"]
        DESKTOP["Desktop"]
        CLI["CLI"]
        SKILL["Agent Skill"]
    end

    subgraph ArtifactSystem["Artifact Storage System"]
        API["Artifact API"]
        REG["Artifact Registry"]
        LIFE["Lifecycle Manager"]
        TX["Artifact Commit Coordinator"]
        VERIFY["Integrity Verifier"]
        GC["Garbage Collector"]
    end

    subgraph Storage["Storage Infrastructure"]
        META["SQLite Metadata"]
        FS["Filesystem Storage"]
        TEMP["Temporary Workspace"]
    end

    APP --> API
    TASK --> API
    PIPE --> API
    DESKTOP --> API
    CLI --> API
    SKILL --> CLI

    API --> REG
    API --> LIFE
    API --> TX
    API --> VERIFY
    API --> GC

    REG --> META
    TX --> FS
    TX --> TEMP
    VERIFY --> FS
    GC --> META
    GC --> FS
```

### 3.2 架构职责

| 组件 | 职责 |
|---|---|
| Artifact API | 提供统一产物访问接口 |
| Artifact Registry | 管理 Artifact 元数据 |
| Lifecycle Manager | 管理生命周期状态 |
| Commit Coordinator | 协调文件与元数据提交 |
| Integrity Verifier | 校验文件完整性 |
| Garbage Collector | 清理无引用产物 |
| Filesystem Storage | 存储实际文件内容 |
| Temporary Workspace | 保存未提交的临时产物 |

### 3.3 架构约束

- Engine 不直接操作最终 Artifact 目录。
- Application 通过 Artifact API 管理产物。
- SQLite 保存元数据。
- 文件系统保存实际内容。
- 所有最终产物写入必须经过 Commit Coordinator。
- 临时产物与正式产物必须隔离。
- Cache 不得通过 Artifact Registry 冒充正式成果。

---

## 4. 存储布局

### 4.1 存储根目录

Artifact Storage 使用独立的产品数据目录。

逻辑结构：

```text
classveil-data/
├── database/
│   └── classveil.db
│
├── artifacts/
│   ├── objects/
│   ├── manifests/
│   ├── indexes/
│   └── quarantine/
│
├── cache/
│
├── temp/
│
├── logs/
│
└── backups/
```

说明：

- `database/`：SQLite 数据库。
- `artifacts/objects/`：正式 Artifact 内容。
- `artifacts/manifests/`：产物清单及必要的可移植描述。
- `artifacts/indexes/`：可重建索引。
- `artifacts/quarantine/`：校验失败或异常文件隔离区。
- `cache/`：可重建缓存。
- `temp/`：临时工作区。
- `logs/`：运行日志。
- `backups/`：本地备份。

### 4.2 项目目录

Artifact Storage 默认采用产品级集中存储，不强制将文件写入用户原始 Java 项目目录。

项目相关产物通过 Project ID 和 Analysis Result ID 关联。

```text
artifacts/
└── objects/
    └── <project-id>/
        └── <analysis-result-id>/
            ├── source/
            ├── analysis/
            ├── diagnostics/
            └── reports/
```

该布局用于逻辑组织，不代表目录名是业务身份。

Artifact 的权威身份仍然是 Artifact ID。

### 4.3 物理对象命名

文件名不得依赖用户提供的原始文件名。

建议使用稳定对象 ID 或内容指纹。

示例：

```text
objects/
└── <project-id>/
    └── <analysis-result-id>/
        ├── <artifact-id>.bin
        ├── <artifact-id>.json
        └── <artifact-id>.java
```

原始文件名保存在元数据中。

### 4.4 路径规范

必须：

- 使用路径组件逐级构造。
- 校验所有 ID 的合法字符。
- 禁止路径穿越。
- 不允许用户直接指定内部对象绝对路径。
- 不信任数据库中未经验证的路径。
- 统一处理 Windows、macOS、Linux 的路径差异。

### 4.5 存储位置配置

支持配置产品数据根目录。

V1 不支持单个 Artifact 自由选择任意外部目录作为内部存储位置。

用户导出目录属于 Export 功能，不属于内部 Artifact Storage。

---

## 5. Artifact 数据模型

### 5.1 Artifact Identity

Artifact ID 是产物的稳定身份。

推荐使用 UUID。

不得使用文件路径作为 Artifact ID。

### 5.2 Artifact Metadata

Artifact 元数据至少包括：

| 属性 | 类型 | 说明 |
|---|---|---|
| artifact_id | String | 唯一标识 |
| project_id | String | 所属项目 |
| analysis_result_id | String | 所属分析结果 |
| artifact_type | String | 产物类型 |
| schema_version | Integer | 内容结构版本 |
| content_format | String | 内容格式 |
| storage_key | String | 存储位置标识 |
| content_hash | String | 内容摘要 |
| size_bytes | Integer | 文件大小 |
| status | String | 生命周期状态 |
| created_at | Timestamp | 创建时间 |
| completed_at | Timestamp | 完成时间 |
| engine_version | String | 产生该产物的 Engine 版本 |

### 5.3 内容格式

支持的内容格式由 Artifact 类型决定。

| 内容格式 | 常见用途 |
|---|---|
| Binary | 二进制模型 |
| JSON | 结构化数据 |
| CBOR | 紧凑结构化数据 |
| Text | 文本结果 |
| Java | Java 源码 |
| ZIP | 多文件归档 |
| SQLite-independent Index | 可移植索引数据 |

具体格式必须具有明确的版本和读取规则。

禁止将内部 Rust 内存布局直接序列化为长期稳定 Artifact 格式。

### 5.4 Schema Version

结构化 Artifact 必须声明 Schema Version。

当 IR、AST、语义模型或其他结构发生变化时，必须明确：

- 旧格式是否仍然可读取。
- 是否需要升级转换。
- 是否需要重新分析。
- 是否允许直接废弃旧产物。

Artifact Schema Version 与数据库 Schema Version 相互独立。

---

## 6. Artifact 生命周期

### 6.1 状态模型

```mermaid
stateDiagram-v2
    [*] --> Creating
    Creating --> Staged
    Staged --> Committing
    Committing --> Available
    Creating --> Failed
    Staged --> Failed
    Committing --> Failed
    Available --> Verifying
    Verifying --> Available
    Verifying --> Corrupted
    Available --> Deleting
    Corrupted --> Quarantined
    Quarantined --> Deleting
    Deleting --> Deleted
    Failed --> Deleting
```

### 6.2 状态说明

| 状态 | 说明 |
|---|---|
| Creating | 正在生成 |
| Staged | 已写入临时区域 |
| Committing | 正在提交 |
| Available | 正式可用 |
| Verifying | 正在校验 |
| Corrupted | 内容损坏 |
| Quarantined | 已隔离 |
| Failed | 生成或提交失败 |
| Deleting | 正在删除 |
| Deleted | 已删除 |

### 6.3 状态约束

- 只有 Available 状态的 Artifact 可以作为正式结果读取。
- Creating 和 Staged 不允许被普通消费者访问。
- Corrupted 不允许作为可信分析结果使用。
- Quarantined 不允许进入正常读取路径。
- Deleted 状态不允许恢复为 Available。
- 恢复操作必须产生新的 Artifact 或经过显式恢复流程。

### 6.4 生命周期所有权

Artifact 的生命周期由 Application 管理。

Engine 只负责提供计算结果或写入请求，不决定正式产物的保留和删除策略。

---

## 7. Artifact 写入机制

### 7.1 写入要求

必须支持：

- 分块写入。
- 临时文件写入。
- 内容指纹计算。
- 文件长度统计。
- 写入完成验证。
- 原子提交。
- 数据库元数据登记。
- 失败回滚或补偿。

### 7.2 原子提交

Artifact 文件系统与 SQLite 不共享事务。

因此不能宣称二者具有真正的跨资源 ACID 原子事务。

V1 采用可恢复的提交协议。

### 7.3 提交协议

```mermaid
sequenceDiagram
    participant A as Application
    participant T as Temp Workspace
    participant F as Filesystem
    participant D as SQLite
    participant C as Commit Coordinator

    A->>C: Begin Artifact Commit
    C->>D: Create Pending Metadata
    C->>T: Create Temporary File
    A->>T: Write Content
    T->>T: Calculate Hash
    T->>T: Flush and Close
    C->>F: Move to Final Location
    C->>D: Mark Artifact Available
    D-->>C: Commit Success
    C-->>A: Artifact Available
```

### 7.4 具体步骤

1. 生成 Artifact ID。
2. 创建 Pending 元数据记录。
3. 创建临时文件。
4. 流式写入内容。
5. 计算内容摘要。
6. 执行必要的 Flush。
7. 关闭文件句柄。
8. 将临时文件移动到正式存储位置。
9. 验证正式文件存在及基本属性。
10. 更新 SQLite 元数据为 Available。
11. 提交数据库事务。
12. 返回 Artifact Reference。

### 7.5 原子移动

临时文件和正式文件应位于同一文件系统，以提高原子重命名成功的可能性。

跨文件系统移动不得假设具有原子性。

如果必须跨文件系统，应采用复制、校验、切换引用、清理旧文件的补偿流程。

### 7.6 崩溃恢复

考虑以下情况：

| 中断位置 | 可能状态 | 恢复处理 |
|---|---|---|
| 临时文件创建前 | 无文件 | 清理 Pending 记录 |
| 临时文件写入中 | 不完整临时文件 | 删除或隔离 |
| 临时文件完成后 | Staged 文件 | 校验后继续或清理 |
| 文件移动后 | 正式文件存在、元数据 Pending | 校验后补全提交 |
| 元数据提交后 | 正常 Available | 验证后保留 |
| 文件丢失 | 元数据存在、文件缺失 | 标记 Corrupted |

### 7.7 提交幂等性

同一提交请求必须具备稳定的提交标识。

重复提交不能导致：

- 重复登记同一 Artifact。
- 覆盖其他 Artifact。
- 将不同内容误认为相同内容。
- 重复释放资源。

---

## 8. Artifact 读取机制

### 8.1 读取流程

```mermaid
flowchart TD
    A["Read Artifact"] --> B["Resolve Artifact ID"]
    B --> C["Load Metadata"]
    C --> D{"Status Available?"}
    D -->|No| E["Reject Read"]
    D -->|Yes| F["Resolve Storage Key"]
    F --> G["Validate File Exists"]
    G --> H{"Valid?"}
    H -->|No| I["Mark Corrupted"]
    H -->|Yes| J["Open Read Handle"]
    J --> K["Return Artifact Reader"]
```

### 8.2 读取接口

建议提供流式读取接口。

```rust
pub trait ArtifactReader: Send {
    fn artifact_id(&self) -> &str;

    fn content_length(&self) -> u64;

    fn read_chunk(
        &mut self,
        buffer: &mut [u8],
    ) -> Result<usize, ArtifactError>;
}
```

### 8.3 读取约束

- 不要求将大型 Artifact 一次性载入内存。
- 必须验证 Artifact 状态。
- 必须处理文件不存在。
- 必须处理读取中断。
- 必须支持取消。
- 不能绕过 Artifact API 直接访问内部路径。

### 8.4 校验策略

根据产物类型和访问场景确定校验方式：

- 元数据检查。
- 文件长度检查。
- 内容摘要检查。
- Schema Version 检查。
- 格式解析检查。

完整内容哈希不必在每次读取时重复计算。

可以采用创建时完整校验、普通读取时轻量检查、定期抽检和按需深度验证相结合的策略。

---

## 9. 内容完整性与指纹

### 9.1 指纹算法

V1 推荐 SHA-256 作为内容完整性摘要算法。

指纹必须基于实际存储字节计算。

不得使用文件名、文件大小或修改时间替代内容摘要。

### 9.2 完整性验证

至少验证：

1. 文件存在。
2. 文件长度一致。
3. 内容摘要一致。
4. Artifact 类型与格式匹配。
5. Schema Version 可识别。

### 9.3 损坏处理

检测到损坏后：

1. 停止将其作为可信产物返回。
2. 更新 Artifact 状态。
3. 记录 Diagnostic。
4. 根据策略隔离文件。
5. 判断是否能够从输入重新生成。
6. 向用户提供明确的恢复结果。

### 9.4 指纹与去重

V1 不强制实现全局内容寻址存储。

Artifact ID 与内容摘要必须分离。

相同内容可以被不同 Artifact 引用，但不意味着必须共享同一个物理文件。

如果未来引入内容去重，必须额外设计引用计数、并发写入、删除保护和恢复机制。

---

## 10. Artifact 引用管理

### 10.1 引用关系

Artifact 通过元数据与分析结果关联。

```mermaid
flowchart TD
    P["Project"] --> T["Task"]
    T --> R["Analysis Result"]
    R --> A1["Artifact A"]
    R --> A2["Artifact B"]
    R --> A3["Artifact C"]
    A1 --> F1["Physical File A"]
    A2 --> F2["Physical File B"]
    A3 --> F3["Physical File C"]
```

### 10.2 引用规则

- Artifact 必须具有有效所属关系。
- Artifact 不得脱离元数据管理。
- 删除 Task 前必须检查关联结果和 Artifact。
- Artifact 不能仅根据目录存在与否认定有效。
- 物理文件不能通过路径猜测建立业务引用。

### 10.3 共享引用

V1 默认采用一个 Artifact 对应一个独立逻辑产物的模型。

如果多个分析结果需要引用同一份物理文件，必须通过明确的共享存储抽象管理。

不得直接复制 storage_key 后忽略引用生命周期。

### 10.4 孤立文件

以下情况属于孤立文件：

- 文件存在但数据库没有对应记录。
- 文件对应的数据库记录已经删除。
- 提交中断导致文件未被正式登记。
- 文件移动后旧路径残留。

孤立文件必须经过扫描、确认和清理流程。

---

## 11. 删除与垃圾回收

### 11.1 删除原则

删除 Artifact 必须经过 Lifecycle Manager。

禁止直接删除正式 Artifact 目录中的文件。

### 11.2 删除流程

```mermaid
flowchart TD
    A["Delete Request"] --> B["Load Artifact Metadata"]
    B --> C["Check References"]
    C --> D{"Still Referenced?"}
    D -->|Yes| E["Reject or Defer"]
    D -->|No| F["Mark Deleting"]
    F --> G["Move to Quarantine or Delete"]
    G --> H["Verify Physical Cleanup"]
    H --> I["Update Metadata"]
    I --> J["Deleted"]
```

### 11.3 删除策略

支持：

- 单 Artifact 删除。
- 分析结果级清理。
- Task 历史清理。
- Project 清理。
- 过期产物清理。
- 异常产物清理。

### 11.4 延迟删除

对于需要较强恢复能力的删除操作，可先移动至隔离区，再延迟物理删除。

隔离区必须有容量上限和保留期限。

### 11.5 垃圾回收

GC 必须：

- 识别无效元数据。
- 识别孤立文件。
- 检查引用关系。
- 避免删除活动任务正在生成的文件。
- 支持 Dry Run。
- 支持执行报告。
- 支持取消。
- 限制每轮清理数量。

GC 不得在没有明确策略的情况下删除所有未被近期访问的 Artifact。

---

## 12. 存储空间与资源治理

### 12.1 空间统计

至少统计：

- Artifact 总量。
- Artifact 总大小。
- Project 级产物大小。
- Task 级产物大小。
- 各类型产物大小。
- 临时文件大小。
- 隔离区大小。
- 孤立文件大小。

### 12.2 空间预算

Artifact 写入必须遵循 TECH-TECH-009 定义的资源预算与许可机制。

资源治理包括：

- 临时磁盘空间预算。
- 单 Artifact 大小限制。
- 单 Task 产物空间预算。
- 产品级空间告警阈值。
- 可用磁盘空间检查。

### 12.3 空间不足

空间不足时：

1. 拒绝新的非必要写入。
2. 尝试清理可安全删除的临时文件。
3. 不得擅自删除正式 Artifact。
4. 保留必要诊断信息。
5. 将任务置为明确失败或部分完成状态。
6. 提供可操作的错误信息。

### 12.4 临时空间

临时文件必须：

- 使用独立目录。
- 有明确创建者。
- 具备清理登记。
- 受到空间预算约束。
- 在任务结束后释放。
- 支持应用异常退出后的清理。

---

## 13. Manifest 设计

### 13.1 设计目的

Manifest 用于描述 Artifact 集合及其关系。

适用于：

- 分析结果导出。
- 产物完整性验证。
- 项目迁移。
- 备份恢复。
- 跨环境导入。

### 13.2 Manifest 内容

建议包含：

```json
{
  "manifest_version": 1,
  "product": "Classveil",
  "project_id": "project-id",
  "analysis_result_id": "analysis-result-id",
  "engine_version": "1.0.0",
  "created_at": 1795348800000,
  "artifacts": [
    {
      "artifact_id": "artifact-id",
      "artifact_type": "java-source",
      "content_format": "java",
      "schema_version": 1,
      "storage_key": "objects/example/source.java",
      "content_hash": "sha256-value",
      "size_bytes": 1024
    }
  ]
}
```

### 13.3 Manifest 约束

- Manifest 必须有版本号。
- 不得包含用户机器的敏感绝对路径。
- 不得将内部临时路径作为正式存储标识。
- 内容摘要必须对应实际文件内容。
- Manifest 本身也应受到完整性校验。
- 导入外部 Manifest 时必须视为不可信输入。

### 13.4 可移植性

Manifest 应优先描述逻辑关系和相对存储位置。

不能假定导入环境具有与导出环境相同的绝对目录结构。

---

## 14. 导入与导出

### 14.1 导入

Artifact 导入必须执行：

1. 文件格式检查。
2. Manifest 版本检查。
3. 文件路径安全检查。
4. 内容摘要校验。
5. Schema Version 检查。
6. 空间预算检查。
7. 元数据创建。
8. 正式提交。

### 14.2 导出

导出应使用独立 Export Service。

支持：

- Java 源码目录。
- Java 源码 ZIP。
- 分析报告。
- 结构化分析数据。
- 完整分析结果包。

### 14.3 导出边界

内部 Artifact Storage 不应直接暴露给用户作为可编辑工作目录。

导出结果可以被用户编辑，但修改后的文件不能自动视为原 Artifact 的新版本。

如果需要重新导入，应创建新的 Artifact 或新的分析输入。

---

## 15. 并发与锁管理

### 15.1 并发访问

多个 Task 可以同时生成不同 Artifact。

必须避免：

- 文件名冲突。
- 临时路径冲突。
- 同一 Artifact 重复提交。
- 删除正在写入的文件。
- GC 与提交过程发生竞争。

### 15.2 写入隔离

每次写入必须使用独立的写入上下文。

```text
temp/
├── task-001/
│   └── artifact-001.tmp
├── task-002/
│   └── artifact-002.tmp
└── task-003/
    └── artifact-003.tmp
```

### 15.3 锁策略

优先使用进程内受控状态和原子文件操作。

不应为了普通 Artifact 写入引入复杂的跨进程分布式锁机制。

V1 不支持多个 Classveil 进程同时管理同一数据目录。

### 15.4 GC 协调

GC 必须识别以下状态：

- Creating。
- Staged。
- Committing。
- Available。
- Deleting。

GC 不得清理正在提交或仍被活动任务占用的文件。

---

## 16. 安全要求

### 16.1 路径安全

所有存储路径必须由 Storage Service 构造。

严禁直接使用外部输入拼接内部存储路径。

### 16.2 符号链接

处理内部存储路径时必须考虑符号链接和重解析点风险。

不能仅通过字符串前缀判断文件是否位于存储根目录之下。

必要时应使用平台支持的安全文件打开方式验证实际文件位置。

### 16.3 文件覆盖

禁止默认覆盖已存在的正式 Artifact。

提交必须使用唯一目标或明确的替换协议。

### 16.4 不可信内容

Artifact 内容可能包含：

- 用户输入的源码。
- 恶意构造的序列化数据。
- 超大文本。
- 异常结构化数据。
- 非法路径信息。

读取、解析和导入时必须执行大小限制和格式校验。

### 16.5 权限

内部存储目录应使用当前用户可访问的最小权限。

不得依赖文件名隐藏或目录混淆实现安全保护。

---

## 17. Rust 工程实现

### 17.1 Crate 职责

建议由独立的 Infrastructure Crate 实现文件系统存储。

```text
crates/
├── classveil-artifact/
│   └── src/
│       ├── lib.rs
│       ├── model/
│       ├── types/
│       ├── traits/
│       ├── reference.rs
│       └── error.rs
│
├── classveil-artifact-fs/
│   └── src/
│       ├── lib.rs
│       ├── storage.rs
│       ├── writer.rs
│       ├── reader.rs
│       ├── commit.rs
│       ├── verifier.rs
│       ├── lifecycle.rs
│       ├── garbage_collector.rs
│       ├── manifest.rs
│       └── path.rs
```

具体 Crate 是否独立发布由 TECH-002、TECH-003 的边界决定。

### 17.2 核心接口

```rust
pub trait ArtifactStorage: Send + Sync {
    fn begin_write(
        &self,
        request: ArtifactWriteRequest,
    ) -> Result<ArtifactWriter, ArtifactError>;

    fn open_read(
        &self,
        artifact_id: &ArtifactId,
    ) -> Result<ArtifactReader, ArtifactError>;

    fn verify(
        &self,
        artifact_id: &ArtifactId,
    ) -> Result<ArtifactVerification, ArtifactError>;

    fn delete(
        &self,
        artifact_id: &ArtifactId,
    ) -> Result<(), ArtifactError>;
}
```

### 17.3 Writer

```rust
pub trait ArtifactWriteSession {
    fn write_chunk(
        &mut self,
        bytes: &[u8],
    ) -> Result<(), ArtifactError>;

    fn finalize(
        self,
    ) -> Result<PendingArtifact, ArtifactError>;

    fn abort(
        self,
    ) -> Result<(), ArtifactError>;
}
```

### 17.4 Commit Coordinator

Commit Coordinator 负责：

- 写入会话登记。
- 元数据 Pending 创建。
- 临时文件提交。
- 最终路径确定。
- 完整性验证。
- 元数据 Available 更新。
- 失败补偿。
- 异常恢复。

### 17.5 RAII 约束

Rust 文件句柄和临时资源应采用 RAII 管理。

但不能将关键清理完全依赖 Drop：

- Drop 不得执行长时间阻塞清理。
- Drop 不得承担数据库跨资源事务提交。
- 显式 finalize 是成功提交的必要条件。
- 显式 abort 是正常失败路径。
- Drop 只负责尽力释放未提交资源。
- 异常退出后的残留资源由 Recovery Service 处理。

### 17.6 Engine 边界

Engine 不得：

- 自行构造最终 Artifact 路径。
- 自行修改 Artifact Metadata。
- 绕过 Application 提交产物。
- 将临时结果直接标记为正式产物。

Engine 只能通过已定义的结果输出契约提交计算结果。

---

## 18. 监控与诊断

### 18.1 运行指标

至少记录：

- Artifact 创建数量。
- Artifact 提交成功数量。
- Artifact 提交失败数量。
- Artifact 读取失败数量。
- 完整性校验失败数量。
- 孤立文件数量。
- GC 清理数量。
- 临时文件残留数量。
- 总存储空间。
- 各类 Artifact 占用空间。

### 18.2 诊断代码

建议定义：

| 代码 | 说明 |
|---|---|
| ART-001 | Artifact 不存在 |
| ART-002 | Artifact 状态不可读取 |
| ART-003 | Artifact 写入失败 |
| ART-004 | Artifact 提交失败 |
| ART-005 | Artifact 内容摘要不匹配 |
| ART-006 | Artifact 文件长度不匹配 |
| ART-007 | Artifact Schema 不兼容 |
| ART-008 | Artifact 存储空间不足 |
| ART-009 | Artifact 路径不合法 |
| ART-010 | Artifact 删除失败 |
| ART-011 | Artifact 恢复失败 |
| ART-012 | 检测到孤立 Artifact |

### 18.3 日志要求

日志应包含：

- Artifact ID。
- Project ID。
- Task ID。
- 操作类型。
- 操作结果。
- 错误代码。
- 耗时。
- 必要的空间统计。

不得默认记录完整 Artifact 内容。

---

## 19. 测试与验收标准

### 19.1 基础能力

- [ ] Artifact 创建。
- [ ] Artifact 写入。
- [ ] Artifact 读取。
- [ ] Artifact 删除。
- [ ] Artifact 元数据登记。
- [ ] Artifact 状态转换。
- [ ] Artifact 类型验证。

### 19.2 提交可靠性

- [ ] 临时文件写入。
- [ ] 内容摘要计算。
- [ ] 正式路径提交。
- [ ] SQLite 元数据提交。
- [ ] 提交幂等性。
- [ ] 文件系统操作失败补偿。
- [ ] 数据库提交失败补偿。
- [ ] 应用异常退出恢复。

### 19.3 完整性

- [ ] 文件缺失检测。
- [ ] 内容篡改检测。
- [ ] 文件长度不匹配检测。
- [ ] Schema 不兼容检测。
- [ ] Manifest 校验。
- [ ] 孤立文件检测。

### 19.4 并发

- [ ] 多 Task 并发写入。
- [ ] 同一 Artifact 重复提交。
- [ ] GC 与写入并发。
- [ ] 读取与删除竞争。
- [ ] 取消后的临时资源清理。

### 19.5 安全

- [ ] 路径穿越防护。
- [ ] 符号链接处理。
- [ ] 非法 Artifact ID 拒绝。
- [ ] 超大文件限制。
- [ ] 不可信 Manifest 导入。
- [ ] 正式产物覆盖保护。

### 19.6 跨平台

- [ ] Windows 文件系统。
- [ ] macOS 文件系统。
- [ ] Linux 文件系统。
- [ ] 原子重命名行为。
- [ ] 文件占用和删除行为。
- [ ] 文件名及路径编码。
- [ ] 应用退出后的文件清理。

### 19.7 最终验收

- [ ] Artifact 与 Cache 职责分离。
- [ ] SQLite 与文件系统职责分离。
- [ ] Artifact 生命周期明确。
- [ ] 提交协议明确。
- [ ] 崩溃恢复机制明确。
- [ ] 完整性校验机制明确。
- [ ] 引用管理机制明确。
- [ ] 删除与 GC 机制明确。
- [ ] 资源预算机制明确。
- [ ] Manifest 格式明确。
- [ ] Desktop、CLI 共用 Artifact API。
- [ ] Engine 不直接管理正式产物。

---

## 20. 技术决策记录

| 决策编号 | 决策事项 | 结论 |
|---|---|---|
| JRX-TECH-012-ADR-001 | Artifact 存储介质 | 本地文件系统 |
| JRX-TECH-012-ADR-002 | Artifact 元数据 | SQLite |
| JRX-TECH-012-ADR-003 | Artifact 身份 | UUID |
| JRX-TECH-012-ADR-004 | 内容指纹 | SHA-256 |
| JRX-TECH-012-ADR-005 | 写入方式 | 临时文件 + 提交协调 |
| JRX-TECH-012-ADR-006 | 跨资源一致性 | 可恢复提交协议 |
| JRX-TECH-012-ADR-007 | 临时存储 | 独立 Temp Workspace |
| JRX-TECH-012-ADR-008 | 内容去重 | V1 不强制 |
| JRX-TECH-012-ADR-009 | 物理路径 | Storage Service 管理 |
| JRX-TECH-012-ADR-010 | 删除方式 | 生命周期管理 + GC |
| JRX-TECH-012-ADR-011 | 完整性 | 长度校验 + SHA-256 |
| JRX-TECH-012-ADR-012 | Manifest | 版本化、可移植描述 |

---

## 21. 本规范结论

Classveil 采用独立 Artifact Storage 子系统管理正式分析产物。

核心原则：

1. SQLite 保存 Artifact Metadata。
2. 文件系统保存 Artifact Content。
3. Artifact 与 Cache 严格分离。
4. Artifact 具有独立身份和生命周期。
5. 所有正式产物写入经过 Commit Coordinator。
6. 跨文件系统与数据库操作采用可恢复提交协议。
7. 通过 SHA-256 验证内容完整性。
8. 通过 Manifest 支持产物描述和迁移。
9. 删除必须经过引用检查。
10. GC 不得误删活动产物。
11. Engine 不直接管理正式产物存储。
12. Desktop、CLI 共用统一 Artifact API。

**JRX-TECH-012 完成后，Classveil 的结构化数据存储与大型分析产物存储边界正式确定。**