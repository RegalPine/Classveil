# JRX-TECH-016《日志与诊断架构规范》

- **规范编号**：JRX-TECH-016
- **规范名称**：Logging & Diagnostics Architecture Specification
- **所属系列**：JRX-TECH
- **版本**：1.0
- **状态**：设计基线
- **适用产品**：Classveil
- **技术语言**：Rust
- **适用组件**：Desktop、CLI、Application Services、Task Runtime、Pipeline Runtime、Core Engine、Infrastructure

> **顶注（2026-12-01，JRX-TECH-010 ADR-012）**：日志与诊断的**模型、级别、编码、关联与展示**部
> 分仍有效并已接线；但本文一切依赖落盘的能力均已**未接线**（实现代码已删除）：日志只输出到控制
> 台，不写 JSON Lines 文件、不轮转、不归档、不创建日志目录；诊断只保存在会话级内存仓库，不写入
> SQLite，进程退出即消失。CLI 与 Desktop 共用同一个 `ApplicationContext`，两者行为一致。下文相
> 应章节与验收项已逐项标注。

---

## 1. 建设目标

### 1.1 建设背景

Classveil 是一个执行复杂 Java 静态分析和源码恢复任务的本地化工具。

一次分析可能涉及：

- 文件读取和输入校验。
- Class 文件解析。
- 常量池解析。
- 字节码解码。
- JVM 语义分析。
- IR 构建。
- 控制流分析。
- 数据流分析。
- 类型推断。
- Java 语义恢复。
- AST 构建。
- Java 源码生成。
- 质量评估。
- Artifact 持久化。（未接线：产物字节仅存在于会话内存，见顶注）

当某个阶段发生异常时，需要能够定位：

1. 哪个 Project 发生问题。
2. 哪个 Task 执行失败。
3. 哪次 Pipeline Run 出现异常。
4. 哪个 Stage 发生问题。
5. 哪个 Class 或 Method 受到影响。
6. 是系统错误、输入问题，还是分析能力限制。
7. 是否存在可恢复的部分结果。
8. 是否需要重新执行任务。

因此，Classveil 必须建立统一的日志与诊断架构。

### 1.2 建设目标

- 建立统一日志体系。
- 建立统一诊断模型。
- 建立统一错误分类。
- 建立跨层关联标识。
- 支持 CLI 结构化输出。
- 支持 Desktop 诊断展示。
- 支持 Pipeline 阶段级诊断。
- 支持分析产物与诊断关联。
- 支持用户可理解的错误解释。
- 支持开发和测试阶段故障定位。
- 支持隐私保护与敏感信息治理。

### 1.3 非目标

本规范不建设：

- 云端日志服务。
- 远程日志采集平台。
- 分布式 Trace 平台。
- 独立监控服务器。
- 日志 SaaS 服务。
- 远程诊断中心。
- 自动上传用户分析文件。
- LLM 自动诊断服务。

V1 采用 Local-first 的日志和诊断方案。

---

## 2. 核心概念

### 2.1 四类信息

Classveil 必须区分四种信息。

| 类型 | 英文 | 主要用途 | 示例 |
|---|---|---|---|
| 日志 | Log | 记录运行过程 | 开始解析 Class |
| 诊断 | Diagnostic | 描述分析问题 | 无法恢复某个表达式 |
| 错误 | Error | 表达操作失败 | 无法读取输入文件 |
| 分析报告 | Analysis Report | 呈现分析结果 | 反编译质量评估 |

### 2.2 信息关系

```mermaid
flowchart TD
    A["Runtime Execution"] --> B["Log Events"]
    A --> C["Errors"]
    A --> D["Diagnostics"]

    D --> E["Analysis Result"]
    C --> F["Task Result"]
    B --> G["Execution History"]

    E --> H["Analysis Report"]
    F --> H
    G --> H
```

### 2.3 设计原则

- Log 不替代 Error。
- Error 不替代 Diagnostic。
- Diagnostic 不等于 Analysis Failure。
- Analysis Report 不直接复制全部运行日志。
- 每种信息使用独立的数据模型。
- 通过 Project、Task、Pipeline Run 和 Artifact ID 建立关联。

---

## 3. 总体架构

### 3.1 分层结构

```mermaid
flowchart TB
    subgraph PRESENTATION["Presentation"]
        DESKTOP["Desktop UI"]
        CLI["CLI"]
    end

    subgraph APPLICATION["Application"]
        SERVICES["Application Services"]
        TASK["Task Runtime"]
        PIPE["Pipeline Runtime"]
    end

    subgraph OBSERVABILITY["Observability"]
        LOG["Logging Facade"]
        DIAG["Diagnostic Service"]
        ERR["Error Mapping"]
        CORR["Correlation Context"]
    end

    subgraph CORE["Core"]
        ENGINE["Core Engine"]
        DOMAIN["Domain"]
    end

    subgraph INFRA["Infrastructure"]
        LOGSTORE["Local Log Storage"]
        DIAGSTORE["Diagnostic Persistence"]
        CONFIG["Logging Configuration"]
    end

    DESKTOP --> SERVICES
    CLI --> SERVICES

    SERVICES --> TASK
    TASK --> PIPE
    PIPE --> ENGINE

    SERVICES --> LOG
    TASK --> LOG
    PIPE --> LOG
    ENGINE --> LOG

    ENGINE --> DIAG
    PIPE --> DIAG
    SERVICES --> ERR

    LOG --> CORR
    DIAG --> CORR
    ERR --> CORR

    LOG --> LOGSTORE
    DIAG --> DIAGSTORE
    CONFIG --> LOG
```

### 3.2 架构职责

| 模块 | 职责 |
|---|---|
| Logging Facade | 统一日志接口 |
| Diagnostic Service | 统一诊断管理 |
| Error Mapping | 错误分类和映射 |
| Correlation Context | 关联上下文管理 |
| Log Storage | 本地日志文件管理（未接线：日志仅控制台输出） |
| Diagnostic Persistence | 诊断元数据持久化（未接线：诊断存于内存仓库，进程退出即消失） |
| Logging Configuration | 日志级别和输出策略（`file_enabled` 等落盘参数已惰性化，不再读取） |

### 3.3 依赖约束

- Domain 不依赖具体日志实现。
- Core Engine 不依赖 Desktop 或 CLI。
- Core Engine 可以生成诊断数据。
- Application 负责组织诊断生命周期。
- Infrastructure 提供日志存储实现。（未接线：只提供控制台 subscriber，无文件 sink）
- Presentation 负责展示和筛选。
- 日志实现不得成为 Engine 的业务依赖。

---

## 4. 日志体系设计

### 4.1 日志级别

统一使用以下级别：

| 级别 | 用途 | 示例 |
|---|---|---|
| ERROR | 操作无法继续 | Artifact 写入失败 |
| WARN | 存在异常但可以继续 | 某方法语义恢复不完整 |
| INFO | 重要业务阶段 | Pipeline 开始执行 |
| DEBUG | 调试信息 | IR 构建参数 |
| TRACE | 详细执行信息 | 指令处理过程 |

### 4.2 日志级别使用约束

**ERROR**

仅用于需要关注的失败事件。

不能将每一个反编译不完整的 Method 都记录为 ERROR。

**WARN**

适用于：

- 不支持的字节码特性。
- 部分语义无法恢复。
- 可降级执行。
- 非关键分析阶段跳过。

**INFO**

适用于：

- 应用启动。
- 任务创建。
- Pipeline 开始和结束。
- Artifact 成功生成。
- 用户主动取消任务。

**DEBUG**

适用于开发和故障排查。

**TRACE**

仅用于需要详细分析执行过程的场景。

TRACE 不应默认启用。

### 4.3 日志事件分类

建议统一事件分类：

| 分类 | 事件前缀 | 说明 |
|---|---|---|
| Application | app | 应用生命周期 |
| Project | project | 项目操作 |
| Input | input | 输入处理 |
| Task | task | 任务生命周期 |
| Pipeline | pipeline | Pipeline 执行 |
| Stage | stage | 分析阶段 |
| Engine | engine | Engine 运行 |
| Artifact | artifact | 产物处理 |
| Storage | storage | 存储操作 |
| Diagnostic | diagnostic | 诊断事件 |
| Security | security | 安全相关事件 |

---

## 5. 结构化日志规范

### 5.1 日志格式

Classveil 内部统一使用结构化日志事件。

建议采用 Rust `tracing` 生态构建日志采集和 Span 关联能力。

日志文件采用 JSON Lines 格式。（未接线：日志仅以结构化事件输出到 stderr，不落盘）

### 5.2 标准日志字段

| 字段 | 类型 | 必需 | 说明 |
|---|---|---|---|
| timestamp | ISO 8601 | 是 | 时间 |
| level | String | 是 | 日志级别 |
| target | String | 是 | 模块目标 |
| event | String | 是 | 事件名称 |
| message | String | 是 | 日志描述 |
| app_version | String | 是 | 应用版本 |
| process_id | Integer | 是 | 进程 ID |
| project_id | String | 否 | Project 标识 |
| task_id | String | 否 | Task 标识 |
| pipeline_run_id | String | 否 | Pipeline 标识 |
| stage_id | String | 否 | Stage 标识 |
| artifact_id | String | 否 | Artifact 标识 |
| correlation_id | String | 是 | 关联标识 |
| duration_ms | Integer | 否 | 执行耗时 |
| error_code | String | 否 | 错误代码 |

### 5.3 示例

```json
{
  "timestamp": "2026-11-22T10:30:00Z",
  "level": "INFO",
  "target": "classveil::engine::decompiler",
  "event": "stage.completed",
  "message": "Java source generation completed",
  "app_version": "1.0.0",
  "process_id": 1024,
  "project_id": "project-001",
  "task_id": "task-001",
  "pipeline_run_id": "run-001",
  "stage_id": "java-source-generation",
  "artifact_id": "artifact-001",
  "correlation_id": "corr-001",
  "duration_ms": 1250
}
```

### 5.4 事件命名

建议使用：

```text
<domain>.<operation>.<state>
```

例如：

```text
task.created
task.started
task.completed
task.failed
task.cancelled

pipeline.started
pipeline.completed
pipeline.failed

stage.started
stage.completed
stage.failed

artifact.created
artifact.exported
artifact.verified
```

事件名称必须稳定，不得随意更改。

---

## 6. 关联上下文

### 6.1 关联目标

一次分析可能产生大量日志和诊断。

需要通过统一上下文建立关联。

### 6.2 关联标识

| 标识 | 用途 |
|---|---|
| session_id | 当前应用会话 |
| correlation_id | 一次操作的全局关联 |
| project_id | 项目 |
| task_id | 任务 |
| pipeline_run_id | Pipeline 执行 |
| stage_id | 分析阶段 |
| artifact_id | 分析产物 |

### 6.3 关联结构

```mermaid
flowchart TD
    S["Session"] --> C["Correlation"]
    C --> P["Project"]
    P --> T["Task"]
    T --> R["Pipeline Run"]
    R --> ST["Stage"]
    ST --> D["Diagnostic"]
    ST --> A["Artifact"]
```

### 6.4 上下文传播

每个 Application Use Case 应建立关联上下文。

上下文沿调用链传播：

```text
Application Service
    ↓
Task Runtime
    ↓
Pipeline Runtime
    ↓
Stage Execution
    ↓
Engine
```

### 6.5 并发任务

不同 Task 必须拥有独立上下文。

不得依赖全局可变变量存储当前 Task ID。

异步执行时必须正确传播 Span 和关联上下文。

---

## 7. 诊断模型

### 7.1 Diagnostic 定义

Diagnostic 表示 Classveil 在输入解析、字节码分析、语义恢复或源码生成过程中发现的问题、限制或警告。

诊断不必导致任务失败。

例如：

- 某个字节码指令不支持。
- 类型推断存在歧义。
- 异常控制流恢复不完整。
- 某个方法无法生成完整源码。
- 质量评估发现结构缺失。

### 7.2 Diagnostic 数据模型

| 字段 | 类型 | 说明 |
|---|---|---|
| diagnostic_id | UUID/String | 诊断标识 |
| code | String | 稳定诊断代码 |
| category | Enum | 诊断分类 |
| severity | Enum | 严重级别 |
| message | String | 简短描述 |
| detail | String | 详细说明 |
| source_location | Object | 来源位置 |
| project_id | String | 项目标识 |
| task_id | String | 任务标识 |
| pipeline_run_id | String | Pipeline 标识 |
| stage_id | String | 阶段标识 |
| class_name | String | Java 类名 |
| method_signature | String | 方法签名 |
| bytecode_offset | Integer | 字节码位置 |
| recoverable | Boolean | 是否可恢复 |
| related_artifact_ids | Array | 关联产物 |
| created_at | Timestamp | 创建时间 |

### 7.3 诊断分类

| 分类 | 说明 |
|---|---|
| Input | 输入问题 |
| Parsing | Class 解析问题 |
| Bytecode | 字节码问题 |
| Semantic | 语义恢复问题 |
| ControlFlow | 控制流问题 |
| DataFlow | 数据流问题 |
| TypeInference | 类型推断问题 |
| AST | AST 构建问题 |
| CodeGeneration | 源码生成问题 |
| Quality | 质量评价问题 |
| Resource | 资源限制 |
| Storage | 存储问题 |
| Compatibility | 兼容性问题 |

### 7.4 严重级别

| 级别 | 含义 | 示例 |
|---|---|---|
| Info | 提示 | 某项优化未启用 |
| Warning | 存在限制 | 类型推断不确定 |
| Error | 局部操作失败 | 某个方法无法恢复 |
| Critical | 影响整体分析 | 核心输入结构无法解析 |

Diagnostic Severity 不直接等同于 CLI Exit Code。

---

## 8. 诊断代码体系

### 8.1 编码规则

建议使用：

```text
JRX-<DOMAIN>-<NUMBER>
```

例如：

```text
JRX-INPUT-001
JRX-PARSE-001
JRX-BYTECODE-001
JRX-SEMANTIC-001
JRX-CFG-001
JRX-DATAFLOW-001
JRX-TYPE-001
JRX-AST-001
JRX-CODEGEN-001
JRX-QUALITY-001
JRX-RESOURCE-001
JRX-STORAGE-001
```

### 8.2 编码稳定性

诊断代码是外部可观察契约。

必须遵循：

- 已发布代码不得重新分配。
- 诊断含义发生重大变化时使用新代码。
- 代码与自然语言描述分离。
- UI 不依赖消息文本进行分类。
- Agent 可通过代码识别诊断类别。

### 8.3 诊断文档

每个正式诊断代码应包含：

- Code。
- Title。
- Category。
- Default Severity。
- Description。
- Possible Causes。
- Recommended Actions。
- Recoverability。

---

## 9. 错误模型

### 9.1 Error 与 Diagnostic 的区别

| 比较项 | Error | Diagnostic |
|---|---|---|
| 含义 | 操作失败 | 分析问题或限制 |
| 是否终止操作 | 通常是 | 不一定 |
| 是否属于业务结果 | 通常不是 | 是 |
| 是否可独立存在 | 是 | 是 |
| 是否需要错误码 | 是 | 是 |
| 是否影响质量评价 | 间接影响 | 直接影响 |

### 9.2 统一错误分类

建议定义：

```rust
pub enum ClassveilError {
    Argument(ArgumentError),
    Input(InputError),
    Configuration(ConfigurationError),
    Storage(StorageError),
    Analysis(AnalysisError),
    Resource(ResourceError),
    Cancelled,
    NotFound(NotFoundError),
    Integrity(IntegrityError),
    Internal(InternalError),
}
```

具体实现应与 JRX-TECH-014 的 CLI 错误映射保持一致。

### 9.3 错误信息结构

```rust
pub struct ErrorDetail {
    pub code: String,
    pub message: String,
    pub category: String,
    pub recoverable: bool,
    pub correlation_id: Option<String>,
}
```

错误的内部源信息可以包含调用位置和原因链，但对外输出不得泄露敏感的内部路径或环境信息。

---

## 10. CLI 诊断输出

### 10.1 输出原则

CLI 必须保持：

- stdout：机器可消费的数据。
- stderr：运行日志和诊断性文本。
- Exit Code：操作执行状态。

### 10.2 JSON 输出示例

```json
{
  "schema_version": 1,
  "status": "partial_success",
  "task_id": "task-001",
  "result_id": "result-001",
  "summary": {
    "classes_processed": 120,
    "classes_succeeded": 116,
    "classes_failed": 4
  },
  "diagnostics": [
    {
      "diagnostic_id": "diag-001",
      "code": "JRX-SEMANTIC-001",
      "severity": "warning",
      "message": "Method semantic recovery is incomplete",
      "class_name": "com.example.Service",
      "method_signature": "execute()V",
      "recoverable": true
    }
  ]
}
```

### 10.3 退出码对齐

必须遵循 JRX-TECH-014：

| Exit Code | 含义 |
|---:|---|
| 0 | Success |
| 1 | General Error |
| 2 | Argument Error |
| 3 | Input Error |
| 4 | Configuration Error |
| 5 | Storage Error |
| 6 | Analysis Error |
| 7 | Resource Error |
| 8 | Cancelled |
| 9 | Partial Success |
| 10 | Not Found |
| 11 | Integrity Error |
| 12 | Internal Error |

特别要求：

**Exit Code 9 表示部分成功，Agent 和 Desktop 不得将其当作完全失败，也不得将其当作完全成功。**

### 10.4 JSON 与日志隔离

JSON 模式下：

- stdout 不得输出普通日志。
- stderr 可以输出日志。
- 结构化结果必须符合 Schema Version。
- 不得在 JSON 前后追加非 JSON 文本。

JSONL 模式下：

- 每行必须是独立合法 JSON 对象。
- 事件类型必须明确。
- 最终结果必须可以识别。
- 不得依赖行顺序以外的隐式状态。

---

## 11. Pipeline 诊断

### 11.1 阶段诊断

每个 Pipeline Stage 可以产生独立诊断。

例如：

```text
Class Parsing
    ├── Diagnostic A
    └── Diagnostic B

Bytecode Analysis
    └── Diagnostic C

Type Inference
    ├── Diagnostic D
    └── Diagnostic E

Java Generation
    └── Diagnostic F
```

### 11.2 阶段诊断要求

每个诊断应尽可能关联：

- Pipeline Run ID。
- Stage ID。
- Class。
- Method。
- Bytecode Offset。
- Related Artifact。

### 11.3 阶段失败与任务失败

阶段失败不必然意味着整个任务失败。

需要结合 Pipeline 的依赖关系判断：

- 是否存在可替代路径。
- 是否可以跳过非关键阶段。
- 是否可以生成部分结果。
- 是否影响最终结果质量。

### 11.4 诊断聚合

Pipeline 完成时应支持诊断聚合：

- 按 Severity。
- 按 Category。
- 按 Class。
- 按 Method。
- 按 Stage。
- 按 Diagnostic Code。

避免将大量重复诊断直接展示给用户。

---

## 12. 本地日志存储

> 本章 §12.2–§12.5 描述的文件目录、轮转、归档与清理能力均未接线（JRX-TECH-010 ADR-012）：
> 启动不创建任何目录，无 `LoggingGuard`、无文件 sink、无归档。保留本文内容作为重新启用时的
> 目标基线。

### 12.1 存储原则

日志和业务数据分离。

下表的存储位置为目标形态；自 JRX-TECH-010 ADR-012 起，标记为 SQLite / 文件系统的行均未接线，
实际仅存在于会话内存。

| 数据 | 存储位置 |
|---|---|
| Project Metadata | SQLite |
| Task Metadata | SQLite |
| Artifact Metadata | SQLite |
| Artifact Content | 文件系统 |
| Runtime Logs | 文件系统 |
| Diagnostic Metadata | SQLite |
| Diagnostic Details | 根据大小选择 SQLite 或文件系统 |

### 12.2 日志目录

建议：（未接线：不创建下列任何目录或文件）

```text
classveil-data/
├── database/
│   └── classveil.db
│
├── logs/
│   ├── current/
│   │   └── classveil.log
│   └── archive/
│       ├── classveil-2026-11-21.log
│       └── classveil-2026-11-20.log
│
└── artifacts/
```

实际根目录由平台存储规范确定。目前只用于上报（`config path` / `doctor` 的 `logs` 字段），不对应磁盘对象。

### 12.3 日志轮转

必须支持：（未接线：无日志文件可轮转）

- 按文件大小轮转。
- 按时间轮转。
- 历史日志数量限制。
- 历史日志空间限制。
- 归档文件完整性检查。

### 12.4 默认策略

建议初始默认值：

| 配置 | 默认值 |
|---|---|
| Log Level | INFO |
| 单文件最大大小 | 20 MiB |
| 归档保留周期 | 14 天 |
| 归档最大数量 | 10 |
| TRACE | 关闭 |
| DEBUG | 关闭 |

上述参数为初始工程基线，最终应通过实际负载测试调整。

### 12.5 日志清理

日志清理必须：（未接线：无日志产生，因此无需清理）

- 不影响当前写入文件。
- 不删除用户正式 Artifact。
- 不删除仍被诊断关联引用的数据。
- 不与业务 Artifact GC 混用。
- 提供明确的保留策略。

---

## 13. Diagnostic 持久化

> 本章目标形态（SQLite 表、索引、事务边界）均未接线（JRX-TECH-010 ADR-012）：诊断只进入内存
> 仓库，任务完成后仅在同一进程内可查，CLI 与 Desktop 退出即消失。下文 §14、§17 的展示与查询
> 能力仍然有效，但数据源已改为内存仓库。

### 13.1 持久化目标

诊断属于分析结果的一部分，需要支持：（未接线：下表仅“Desktop 展示”与“CLI 查询”在同一会话内成立）

- 任务完成后查询。
- Desktop 展示。
- CLI 查询。
- Agent 后续消费。
- 报告生成。
- 历史结果比较。

### 13.2 SQLite 模型

建议建立：（未接线：无表、无迁移、无数据库文件）

`diagnostics`

| 字段 | 类型 | 说明 |
|---|---|---|
| id | TEXT | 主键 |
| code | TEXT | 诊断代码 |
| category | TEXT | 分类 |
| severity | TEXT | 严重级别 |
| message | TEXT | 消息 |
| detail | TEXT | 详细说明 |
| project_id | TEXT | Project |
| task_id | TEXT | Task |
| pipeline_run_id | TEXT | Pipeline Run |
| stage_id | TEXT | Stage |
| class_name | TEXT | 类名 |
| method_signature | TEXT | 方法签名 |
| bytecode_offset | INTEGER | 指令位置 |
| recoverable | INTEGER | 是否可恢复 |
| created_at | TEXT | 创建时间 |

### 13.3 索引

至少建立：

```sql
CREATE INDEX idx_diagnostics_task
ON diagnostics(task_id);

CREATE INDEX idx_diagnostics_code
ON diagnostics(code);

CREATE INDEX idx_diagnostics_severity
ON diagnostics(severity);

CREATE INDEX idx_diagnostics_pipeline
ON diagnostics(pipeline_run_id);
```

### 13.4 数据一致性

Diagnostic 的持久化必须遵循事务边界。（未接线：无跨过持久层的提交需要协调）

不得出现：

- Task 已完成但诊断全部丢失。
- Artifact 已提交但关联诊断记录缺失。
- Diagnostic 指向不存在的 Task。
- Diagnostic 关联错误的 Pipeline Run。

对于需要跨文件系统与 SQLite 提交的结果，应遵循 JRX-TECH-012 定义的提交协调机制。（未接线）

---

## 14. Desktop 诊断展示

### 14.1 展示目标

Desktop 应提供统一的 Diagnostics View。

建议包含：

- Summary。
- Severity 分布。
- Diagnostic 列表。
- 按 Class 筛选。
- 按 Method 筛选。
- 按 Stage 筛选。
- 诊断详情。
- 关联 Artifact 跳转。

### 14.2 交互模型

```mermaid
flowchart TD
    A["Analysis Result"] --> B["Diagnostic Summary"]
    B --> C["Diagnostic List"]
    C --> D["Diagnostic Detail"]
    D --> E["Related Class"]
    D --> F["Related Method"]
    D --> G["Related Artifact"]
```

### 14.3 展示约束

- 不只使用颜色表达 Severity。
- 支持文本和图标辅助识别。
- 支持诊断代码复制。
- 支持关联对象跳转。
- 支持大量诊断分页或虚拟滚动。
- 不将所有运行日志直接展示在诊断列表中。

### 14.4 用户可理解性

界面应同时提供：

1. 原始诊断消息。
2. 面向用户的解释。
3. 可能影响。
4. 推荐操作。

不得为了简化展示而丢失原始诊断代码。

---

## 15. CLI 诊断查询能力

诊断信息应作为正式分析结果的一部分。

其查询方式应遵循 JRX-TECH-014 的命令设计和实际能力边界。

本规范不新增未经确认的 CLI 子命令。

如果 CLI 已提供 Task 或 Result 查询接口，应在对应结果中提供诊断摘要或诊断引用。

后续如需独立的 Diagnostic 查询命令，应通过 CLI 命令规范变更流程定义，而不是由 Skill 或 UI 自行实现。

---

## 16. 性能与资源治理

### 16.1 日志开销

日志系统不得显著影响反编译性能。

必须避免：

- 每条字节码指令默认生成 INFO 日志。
- 在 TRACE 关闭时仍执行昂贵的格式化。
- 将完整 Class 文件内容写入日志。
- 大型对象重复序列化。
- 在高频循环中同步写盘。

### 16.2 日志异步处理

建议使用有界缓冲区。

当日志消费者速度不足时：

- 优先保障业务分析继续执行。
- 对低优先级日志允许丢弃。
- 对重要错误保留尽可能多的信息。
- 记录日志丢弃计数。
- 不得因为日志写入失败而破坏 Artifact 提交。

### 16.3 诊断数量限制

针对大型 JAR，应支持诊断聚合与数量控制。

需要区分：

- 原始诊断数量。
- 聚合诊断数量。
- 展示诊断数量。

被聚合的诊断仍应保留必要的统计和追溯信息。

---

## 17. 安全与隐私

### 17.1 禁止记录内容

默认禁止写入：

- 用户完整源码。
- 完整 Class 二进制内容。
- 完整 JAR 内容。
- 用户密码。
- 访问令牌。
- 私钥。
- 环境变量中的敏感值。
- 用户个人文件的无关内容。

### 17.2 路径处理

日志可以记录必要的文件标识，但应避免暴露完整用户目录。

建议：

- 对路径进行适当脱敏。
- 使用 Project ID 和 Input ID 关联文件。
- 在必要时记录文件名。
- 不记录无关父目录信息。

### 17.3 导出日志

用户主动导出诊断包时：

1. 明确展示包含的数据类别。
2. 清理敏感信息。
3. 不默认包含完整输入文件。
4. 不默认包含完整源码 Artifact。
5. 由用户确认导出位置。
6. 不自动上传到外部服务器。

### 17.4 不可信数据

分析文件中包含的字符串、注释、路径和元数据必须视为不可信输入。

不得直接作为日志模板、Shell 命令或诊断 SQL 片段。

---

## 18. Rust 技术实现建议

### 18.1 日志技术

建议采用 Rust `tracing` 生态。

可选组件：

| 组件 | 用途 |
|---|---|
| tracing | 结构化事件与 Span |
| tracing-subscriber | Subscriber 和 Layer 管理 |
| tracing-appender | 文件输出与轮转（已移除：不在依赖树中，见 JRX-TECH-010 ADR-012） |
| thiserror | 错误类型定义 |
| serde | 结构化数据序列化 |

最终依赖版本由工程依赖治理规范确定。

### 18.2 Crate 组织

建议：

```text
crates/
├── classveil-observability/
│   ├── src/
│   │   ├── lib.rs
│   │   ├── context.rs
│   │   ├── logging.rs
│   │   ├── diagnostic.rs
│   │   ├── error.rs
│   │   └── event.rs
│
├── classveil-infrastructure/
│   └── src/
│       ├── log_storage.rs
│       └── diagnostic_repository.rs
```

实际 Crate 归属应服从 JRX-TECH-002 和 JRX-TECH-003 已确定的 Workspace 与依赖边界，不得因为本规范重复创建功能相同的 Crate。

### 18.3 日志初始化

建议由应用启动入口初始化 Subscriber。

CLI 和 Desktop 可以使用不同的输出 Layer，但共享统一日志事件和关联上下文。

### 18.4 错误链

错误类型应保留必要的原因链。

内部错误可以保留源错误，但对外展示时应映射为稳定错误代码和安全描述。

---

## 19. 测试要求

### 19.1 单元测试

覆盖：

- Log Level 过滤。
- 事件字段序列化。
- Diagnostic Code 校验。
- Diagnostic 分类。
- Error Mapping。
- Correlation Context。
- 路径脱敏。
- 敏感字段过滤。

### 19.2 集成测试

覆盖：

- CLI JSON 输出。
- CLI JSONL 输出。
- stdout/stderr 隔离。
- 日志轮转。（未接线：对应实现已删除）
- 诊断持久化。（未接线：改为内存仓库内的会话级汇总与查询）
- Task 与 Diagnostic 关联。
- Pipeline Stage 诊断聚合。
- Artifact 与 Diagnostic 关联。

### 19.3 故障注入

至少模拟：

- 日志目录不可写。（不适用：无目录创建）
- SQLite 写入失败。（不适用：无数据库）
- 磁盘空间不足。
- 日志缓冲区满。
- Pipeline Stage 异常。
- Task 取消。
- Artifact 提交失败。
- 诊断记录数量超限。

### 19.4 验收原则

日志系统故障不能导致核心分析结果损坏。

诊断持久化失败必须被明确处理，不能静默丢失。（未接线：无持久化失败可处理；内存仓库写入失败仍必须显式上报）

---

## 20. 验收标准

- [ ] 建立统一日志 Facade。
- [ ] 建立统一 Diagnostic 模型。
- [ ] 建立统一 Error Mapping。
- [ ] 建立关联上下文。
- [ ] 日志采用结构化格式（已接线：输出到控制台，不落盘）。
- [ ] ~~支持 JSON Lines 日志存储~~（撤销：JRX-TECH-010 ADR-012，日志不落盘）。
- [ ] ~~支持日志轮转和保留策略~~（撤销：JRX-TECH-010 ADR-012）。
- [ ] ~~支持 Diagnostic SQLite 持久化~~（撤销：JRX-TECH-010 ADR-012，诊断存于内存仓库）。
- [ ] 支持 Pipeline Stage 级诊断。
- [ ] 支持 Task 和 Artifact 关联。
- [ ] CLI 保持 stdout/stderr 隔离。
- [ ] Exit Code 与 TECH-014 一致。
- [ ] 正确处理 Exit Code 9。
- [ ] Desktop 能展示诊断摘要和详情。
- [ ] Agent 能读取结构化诊断。
- [ ] 敏感数据不进入默认日志。
- [ ] 日志失败不破坏正式分析结果。
- [ ] 完成故障注入和集成测试。

---

## 21. 技术决策记录

| 决策编号 | 决策事项 | 结论 |
|---|---|---|
| JRX-TECH-016-ADR-001 | 日志技术 | Rust tracing 生态 |
| JRX-TECH-016-ADR-002 | 日志格式 | Structured JSON |
| JRX-TECH-016-ADR-003 | 日志存储 | ~~本地文件系统~~ 改判：仅控制台输出，不落盘（JRX-TECH-010 ADR-012） |
| JRX-TECH-016-ADR-004 | 诊断存储 | ~~SQLite Metadata~~ 改判：会话级内存仓库（JRX-TECH-010 ADR-012） |
| JRX-TECH-016-ADR-005 | 日志级别 | ERROR/WARN/INFO/DEBUG/TRACE |
| JRX-TECH-016-ADR-006 | 诊断编码 | JRX Domain Code |
| JRX-TECH-016-ADR-007 | 关联机制 | Correlation Context + tracing Span |
| JRX-TECH-016-ADR-008 | CLI 输出 | stdout 数据、stderr 日志 |
| JRX-TECH-016-ADR-009 | 运行模式 | Local-first |
| JRX-TECH-016-ADR-010 | 远程采集 | V1 不支持 |
| JRX-TECH-016-ADR-011 | 日志与诊断落盘 | 撤销 ADR-003 / ADR-004：日志仅控制台、诊断仅内存（改判顶据为 JRX-TECH-010 ADR-012） |

---

## 22. 与其他规范的关系

| 规范 | 关系 |
|---|---|
| JRX-TECH-002 | Workspace 组织 |
| JRX-TECH-003 | Crate 依赖治理 |
| JRX-TECH-004 | Engine API 错误与诊断契约 |
| JRX-TECH-005 | 数据交换契约 |
| JRX-TECH-006 | Application 服务层错误处理 |
| JRX-TECH-007 | Task 生命周期事件 |
| JRX-TECH-008 | Pipeline 执行事件 |
| JRX-TECH-009 | 资源和取消诊断 |
| JRX-TECH-010 | Cache 相关诊断 |
| JRX-TECH-011 | SQLite 持久化（未接线：实现已删除） |
| JRX-TECH-012 | Artifact 提交与诊断关联 |
| JRX-TECH-013 | Desktop 诊断展示 |
| JRX-TECH-014 | CLI 输出与退出码 |
| JRX-TECH-015 | Agent 结构化诊断消费 |

---

## 23. 本规范结论

Classveil 建立统一的本地可观测性体系。

其核心结构为：

- Logging：记录系统运行过程。
- Diagnostic：描述分析过程中的问题和限制。
- Error：描述操作失败。
- Correlation：关联不同层次的运行事件。
- Persistence：保存可追溯诊断。（未接线：持久层已删除，诊断仅在同一会话内可追溯）
- Presentation：向用户和 Agent 提供可理解的信息。

本规范强调三个重要原则：

1. **运行过程与分析结果分离**：日志不是分析报告。
2. **局部诊断与任务失败分离**：分析不完整不意味着任务必然失败。
3. **内部信息与用户信息分离**：内部日志应支持工程排错，对外诊断应安全、稳定、可理解。

本规范完成后，Classveil 的日志与诊断架构设计基线正式确定。