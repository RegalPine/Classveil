# JRX-M5-WF-109：CLI Integration 实施方案

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：本方案的命令树与启动时序已部分失效：初始化步骤中的
> “Initialize SQLite / Artifact Storage / 数据目录”已删除（启动不留磁盘痕迹），`artifact` / `task` /
> `result` 等命令族也已不存在；`doctor` 不再上报 `schema_version`，改为 `store: "memory"` 与
> `persistent: false`，`config path` 只报 `data_root`/`config_dir`/`logs`。退出码、输出信封、
> stdout/stderr 隔离与一次性命令语义不变（当前契约见 `docs/engineering/contracts/cli-contract-v1.md`）。

- **项目**：Classveil
- **阶段**：M5 — Application Ready
- **工作包**：WF-109
- **名称**：CLI Integration
- **版本**：1.0
- **状态**：Implementation Specification
- **前置工作包**：WF-101 至 WF-108
- **依据规范**：JRX-TECH-006、JRX-TECH-014、JRX-TECH-015、JRX-TECH-016、JRX-TECH-017

---

## 1. 实施目标

建立统一、稳定、可脚本化的 `classveil` 命令行接口。

完成后必须具备：

1. CLI Bootstrap。
2. Clap Command Tree。
3. ApplicationContext 接入。
4. Project Commands。
5. Input Commands。
6. Decompile Commands。
7. Task Commands。
8. Result Commands。
9. Artifact Commands。
10. Diagnostic Commands。
11. Configuration Commands。
12. Human-readable Output。
13. JSON Output。
14. Exit Code Policy。
15. Error Mapping。
16. Progress Reporting。
17. Cancellation。
18. Agent Skill 调用契约。
19. CLI Integration Tests。

### 1.1 CLI 定位

CLI 是 Classveil 的正式产品接口之一。

```text
Desktop ─────┐
             ├── Application Services ── Core Engine
CLI ─────────┤
             └── Infrastructure
Agent Skill ─┘
```

CLI 不得：

- 直接调用 M1–M4 内部算法。
- 自己实现反编译 Pipeline。
- 自己操作 SQLite 表。
- 自己拼接 Artifact 内部路径。
- 绕过 Task Management。
- 复制 Desktop 的业务规则。
- 通过解析日志推断业务结果。

---

## 2. CLI 总体架构

```mermaid
flowchart TD
    A["User / Script / Agent Skill"] --> B["classveil Binary"]
    B --> C["Clap Parser"]
    C --> D["Command Dispatcher"]
    D --> E["CLI Application Adapter"]
    E --> F["ApplicationContext"]
    F --> G["Application Services"]
    G --> H["Pipeline / Task Runtime"]
    H --> I["M1-M4 Core Engine"]

    G --> J["SQLite"]
    G --> K["Artifact Storage"]

    E --> L["Output Formatter"]
    L --> M["Human Output"]
    L --> N["JSON Output"]
```

### 2.1 Crate 职责

CLI Binary 负责：

- 参数解析。
- 命令分发。
- 用户输入验证。
- ApplicationContext 初始化。
- Application Service 调用。
- 结果格式化。
- Exit Code 转换。
- 进度展示。
- 信号处理。

Application Services 负责：

- 业务规则。
- Task 创建与执行。
- Result 查询。
- Artifact 生命周期。
- Diagnostics 管理。
- 数据一致性。

---

## 3. Command Tree

### 3.1 顶层命令

建议 V1 使用以下命令结构：

```text
classveil
├── version
├── doctor
├── project
│   ├── create
│   ├── list
│   ├── show
│   └── delete
├── input
│   ├── inspect
│   └── validate
├── decompile
│   ├── class
│   ├── jar
│   ├── directory
│   └── task
├── task
│   ├── list
│   ├── show
│   ├── cancel
│   └── retry
├── result
│   ├── list
│   ├── show
│   └── inspect
├── artifact
│   ├── list
│   ├── show
│   ├── export
│   └── verify
├── diagnostic
│   ├── list
│   ├── show
│   ├── count
│   └── export
└── config
    ├── show
    ├── validate
    └── path
```

说明：

- `project delete` 必须有二次确认或显式 `--force`。
- `task retry` 必须检查原 Task 状态及其重试策略。
- `decompile task` 用于查询或执行已有任务时必须明确语义，避免与 `task show` 重复；V1 可不开放该别名。
- 命令树以稳定性为优先，不为了减少命令数量而混淆操作语义。

### 3.2 Clap 定义示例

```rust
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "classveil",
    version,
    about = "Java Reverse Engineering & Decompilation Workbench"
)]
pub struct Cli {
    #[arg(long, global = true)]
    pub home: Option<std::path::PathBuf>,

    #[arg(long, global = true)]
    pub output: Option<OutputFormat>,

    #[arg(long, global = true)]
    pub quiet: bool,

    #[arg(long, global = true)]
    pub no_color: bool,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    Version,
    Doctor,
    Project(ProjectArgs),
    Input(InputArgs),
    Decompile(DecompileArgs),
    Task(TaskArgs),
    Result(ResultArgs),
    Artifact(ArtifactArgs),
    Diagnostic(DiagnosticArgs),
    Config(ConfigArgs),
}
```

所有命令结构必须与应用服务接口保持分离。

---

## 4. CLI Bootstrap

### 4.1 启动流程

```mermaid
sequenceDiagram
    participant U as User
    participant C as CLI
    participant B as Bootstrap
    participant A as ApplicationContext
    participant S as Services

    U->>C: classveil command
    C->>C: Parse Arguments
    C->>B: Bootstrap Request
    B->>A: Initialize
    A->>A: Load Configuration
    A->>A: Initialize Paths
    A->>A: Initialize Logging
    A->>A: Initialize SQLite
    A->>A: Initialize Artifact Storage
    A->>S: Assemble Services
    S-->>C: Ready
    C->>S: Execute Use Case
    S-->>C: Application Result
    C-->>U: Formatted Output
```

### 4.2 Bootstrap 要求

复用 WF-101 的 Application Bootstrap。

CLI 不得创建另一套独立的：

- SQLite 初始化逻辑。
- Artifact Storage 初始化逻辑。
- Task Runtime。
- Pipeline Runtime。
- Configuration Repository。
- Logging 基础设施。

### 4.3 启动模式

支持两种模式：

**只读或轻量模式**

适用于：

- version。
- 部分 doctor 检查。
- config show。
- config path。

**完整应用模式**

适用于：

- decompile。
- task。
- result。
- artifact。
- diagnostic。
- project。

是否初始化完整 Runtime 应由 Bootstrap Profile 决定。

---

## 5. Global Options

### 5.1 通用参数

| 参数 | 说明 |
|---|---|
| `--home` | 指定 Classveil 数据根目录 |
| `--output` | 输出格式 |
| `--quiet` | 减少非必要输出 |
| `--no-color` | 禁止 ANSI 颜色 |
| `--verbose` | 增加运行信息 |
| `--config` | 指定配置文件 |
| `--help` | 帮助信息 |
| `--version` | 版本信息 |

### 5.2 OutputFormat

```rust
#[derive(Clone, Copy, clap::ValueEnum)]
pub enum OutputFormat {
    Human,
    Json,
}
```

默认输出为 Human。

Agent Skill 和自动化脚本必须优先使用 JSON。

---

## 6. Project Commands

### 6.1 Project Create

```bash
classveil project create \
  --name demo \
  --path ./demo-project
```

职责：

- 调用 Project Application Service。
- 校验项目路径。
- 创建 Project Metadata。
- 返回 Project ID。

### 6.2 Project List

```bash
classveil project list
```

### 6.3 Project Show

```bash
classveil project show <project-id>
```

### 6.4 Project Delete

```bash
classveil project delete <project-id>
```

必须执行：

- 关联 Task 检查。
- Result 检查。
- Artifact 保留策略检查。
- 用户确认。

不得默认物理删除所有相关文件。

---

## 7. Input Commands

### 7.1 Inspect

```bash
classveil input inspect ./app.jar
```

返回：

- 输入类型。
- 文件大小。
- Entry 数量。
- Class 数量。
- Java Class 版本分布。
- Multi-Release JAR 信息。
- 输入警告。
- 安全检查结果。

其中 Class 数量和版本分布只有在相应检查完成后才能输出。

### 7.2 Validate

```bash
classveil input validate ./app.jar
```

执行输入层安全与结构验证。

不执行 Java 程序。

不将输入验证与完整反编译混为一谈。

---

## 8. Decompile Commands

### 8.1 单 Class

```bash
classveil decompile class \
  ./Example.class \
  --output-dir ./output
```

### 8.2 JAR

```bash
classveil decompile jar \
  ./application.jar \
  --output-dir ./decompiled
```

### 8.3 目录

```bash
classveil decompile directory \
  ./classes \
  --output-dir ./decompiled
```

### 8.4 主要参数

| 参数 | 说明 |
|---|---|
| `--output-dir` | 用户导出目录 |
| `--project` | 所属 Project |
| `--target-version` | 目标 Java Language Version |
| `--retain-intermediate` | 保留可选中间 Artifact |
| `--quality-report` | 是否生成质量报告 |
| `--diagnostics` | 是否导出诊断报告 |
| `--jobs` | 并发限制 |
| `--timeout` | 可选执行时间限制 |

参数必须映射到现有 Pipeline Options，不得由 CLI 自行实现。

### 8.5 执行语义

命令执行：

1. 创建 Task。
2. 提交 Task。
3. 执行或等待 Task。
4. 获取 Task Result。
5. 按要求导出 Artifact。
6. 返回最终状态。

如果采用同步等待模式，必须明确区分：

- Task 已提交。
- Task 正在运行。
- Task 已完成。
- Task 部分完成。
- Task 失败。
- Task 已取消。

### 8.6 输出示例

Human：

```text
Classveil Decompilation

Task ID: task_abc123
Input: application.jar
Status: Completed

Classes:
  Total: 128
  Completed: 124
  Partial: 3
  Failed: 1

Artifacts:
  Java Sources: 124
  Source Maps: 124
  Quality Reports: 1

Output: ./decompiled
```

JSON：

```json
{
  "schema_version": "1",
  "task": {
    "id": "task_abc123",
    "status": "completed"
  },
  "summary": {
    "total_classes": 128,
    "completed": 124,
    "partial": 3,
    "failed": 1
  },
  "artifacts": {
    "source_count": 124,
    "source_map_count": 124,
    "quality_report_count": 1
  }
}
```

以上是输出结构示例，实际数量必须来自 Result Service。

---

## 9. Task Commands

### 9.1 List

```bash
classveil task list \
  --status running \
  --limit 20
```

### 9.2 Show

```bash
classveil task show <task-id>
```

### 9.3 Cancel

```bash
classveil task cancel <task-id>
```

取消操作必须经过 Task Application Service。

CLI 收到取消请求不等于 Task 已取消。

必须等待或查询实际状态。

### 9.4 Retry

```bash
classveil task retry <task-id>
```

Retry 规则：

- 只能对符合重试策略的 Task 执行。
- 必须创建新的 Task 或新的执行记录，保留历史。
- 不得覆盖原 Result。
- 不得跳过输入完整性验证。
- 必须复用原任务的可追溯输入快照或重新验证输入。

---

## 10. Result Commands

### 10.1 List

```bash
classveil result list --task <task-id>
```

### 10.2 Show

```bash
classveil result show <result-id>
```

### 10.3 Inspect

```bash
classveil result inspect <result-id>
```

Inspect 可以提供：

- Class 结果。
- Method 结果。
- 恢复状态。
- Fidelity。
- Quality。
- Diagnostic Count。
- Artifact Availability。
- Provenance。

结果查询必须复用 WF-106。

---

## 11. Artifact Commands

### 11.1 List

```bash
classveil artifact list --task <task-id>
```

### 11.2 Show

```bash
classveil artifact show <artifact-id>
```

### 11.3 Export

```bash
classveil artifact export \
  <artifact-id> \
  --output ./Example.java
```

### 11.4 Verify

```bash
classveil artifact verify <artifact-id>
```

Verify 必须调用 Artifact Application Service。

CLI 不得直接计算内部文件路径或绕过完整性检查。

---

## 12. Diagnostic Commands

### 12.1 List

```bash
classveil diagnostic list \
  --task <task-id> \
  --severity warning,error,fatal
```

### 12.2 Show

```bash
classveil diagnostic show <diagnostic-id>
```

### 12.3 Count

```bash
classveil diagnostic count --task <task-id>
```

### 12.4 Export

```bash
classveil diagnostic export \
  --task <task-id> \
  --format json \
  --output diagnostics.json
```

CLI 只负责参数转换和输出，不重新计算 Diagnostic。

---

## 13. Configuration Commands

### 13.1 Show

```bash
classveil config show
```

默认应隐藏敏感值或未来可能出现的秘密字段。

### 13.2 Validate

```bash
classveil config validate
```

返回配置合法性、无效字段和诊断信息。

### 13.3 Path

```bash
classveil config path
```

显示：

- Data Root。
- Database Path。
- Artifact Storage Path。
- Log Directory。
- Configuration File Path。

这些路径通过 Platform Path Provider 获取。

---

## 14. Output Architecture

### 14.1 输出结构

```text
CLI Output
├── HumanOutputFormatter
├── JsonOutputFormatter
├── TableRenderer
├── DiagnosticRenderer
└── ProgressRenderer
```

### 14.2 JSON Envelope

所有 JSON 命令应遵循统一外层结构：

```json
{
  "schema_version": "1",
  "command": "task.show",
  "status": "success",
  "data": {},
  "error": null,
  "meta": {
    "request_id": "request-id"
  }
}
```

错误响应：

```json
{
  "schema_version": "1",
  "command": "task.show",
  "status": "error",
  "data": null,
  "error": {
    "code": "TASK_NOT_FOUND",
    "message": "Task was not found"
  },
  "meta": {
    "request_id": "request-id"
  }
}
```

### 14.3 输出稳定性

- JSON 字段名称稳定。
- 字段类型稳定。
- 时间使用 ISO 8601 UTC。
- Enum 使用稳定字符串。
- 不输出内部 Rust Debug 格式。
- 不输出 SQLite Row 原始结构。
- 不输出内部绝对路径，除非命令明确用于显示配置路径。
- 新增可选字段应保持向后兼容。

### 14.4 Stdout 与 Stderr

| 内容 | 输出流 |
|---|---|
| 业务结果 | stdout |
| JSON 结果 | stdout |
| 进度 | stderr |
| Logging | stderr 或日志文件 |
| 错误说明 | stderr |
| 帮助信息 | stdout |
| 版本信息 | stdout |

`--quiet` 不得抑制最终业务结果。

`--output json` 时，stdout 必须只包含合法 JSON，不得混入进度条或日志。

---

## 15. Exit Code Policy

### 15.1 Exit Code

| Code | 名称 | 含义 |
|---|---|---|
| 0 | Success | 命令成功 |
| 1 | General Error | 未分类错误 |
| 2 | Invalid Arguments | 参数错误 |
| 3 | Configuration Error | 配置错误 |
| 4 | Input Error | 输入错误 |
| 5 | Task Failed | Task 执行失败 |
| 6 | Task Cancelled | Task 被取消 |
| 7 | Resource Limit | 资源限制触发 |
| 8 | Artifact Error | Artifact 不可用或导出失败 |
| 9 | Data Integrity Error | 持久化或完整性问题 |
| 10 | Internal Error | 内部错误 |

### 15.2 Partial Success

Partial 不得统一映射为普通 Success 而不提供说明。

建议：

- 命令执行流程完整，且用户接受部分结果：Exit Code 0，JSON 状态 `partial`。
- 用户使用 `--require-complete`：出现 Partial 时返回专用非零状态（可扩展为 11）。
- Task 本身 Failed：返回 5。
- Task Cancelled：返回 6。

退出码和 JSON 状态必须一致。

### 15.3 Exit Code 稳定性

发布后的 Exit Code 属于 CLI 公共契约，不得随意改变语义。

---

## 16. Progress Reporting

### 16.1 进度来源

进度只能来自：

- Task Runtime。
- Pipeline Runtime。
- Stage Execution Events。
- Class/Method Result Events。

不得通过耗时估算虚构百分比。

### 16.2 进度模型

```rust
pub struct CliProgress {
    pub task_id: TaskId,
    pub phase: String,
    pub completed_units: Option<u64>,
    pub total_units: Option<u64>,
    pub message: Option<String>,
}
```

如果没有可靠的总工作量，只展示阶段和已完成数量，不显示百分比。

### 16.3 输出模式

Human：

```text
[Running] Parsing Class files
[Running] JVM Semantic Analysis
[Running] IR & Data Flow Analysis
[Running] Java Source Recovery
[Completed] Publishing Artifacts
```

JSON 模式：

- 默认只输出最终 JSON。
- 如用户明确要求机器可读进度，可使用独立的 JSONL 事件模式。
- JSONL 事件必须与最终 JSON 结果明确区分。
- 不得将 JSONL 伪装成单个 JSON 文档。

---

## 17. Cancellation 与信号处理

### 17.1 支持行为

- Ctrl+C。
- Task Cancel Command。
- 运行超时。
- 进程正常退出。

### 17.2 取消流程

```mermaid
sequenceDiagram
    participant U as User
    participant C as CLI
    participant T as Task Service
    participant R as Task Runtime
    participant P as Pipeline

    U->>C: Ctrl+C
    C->>T: Request Cancellation
    T->>R: Cancel Task
    R->>P: Propagate Cancellation
    P->>P: Stop at Safe Boundary
    P-->>R: Cancelled
    R-->>T: Task Status
    T-->>C: Final State
    C-->>U: Exit Code
```

### 17.3 约束

- CLI 信号处理只负责发出取消请求。
- Pipeline 必须在安全边界响应取消。
- Artifact Staging 必须执行清理或恢复标记。
- 不允许直接强制终止线程导致 SQLite 和 Artifact 状态不一致。
- 若进程被操作系统强制终止，恢复由 WF-105 和 WF-107 负责。

---

## 18. Agent Skill Integration Contract

### 18.1 调用方式

Agent Skill 通过本地 CLI 执行业务操作：

```bash
classveil --output json decompile jar ./application.jar
```

### 18.2 Agent Skill 职责

Agent Skill：

- 识别用户任务。
- 选择 CLI 命令。
- 构造参数。
- 调用本地 CLI。
- 解析 JSON。
- 汇报执行结果。
- 根据诊断决定是否继续。

Agent Skill 不负责：

- 解析 Class 文件。
- 执行反编译算法。
- 直接读写 SQLite。
- 修改 Artifact 内部文件。
- 伪造 Task 进度。
- 将 Partial 结果报告为 Complete。

### 18.3 调用契约

必须提供：

- 命令清单。
- 参数定义。
- JSON Schema。
- Exit Code 文档。
- 错误 Code 文档。
- 版本兼容说明。
- 示例工作流。

### 18.4 Skill 与 CLI 版本

Skill 必须能够检查 CLI 版本。

CLI 不兼容时应明确报告版本问题，不得盲目调用未知参数。

CLI V1 不要求 MCP Server，也不引入后台服务。

---

## 19. CLI Error Mapping

### 19.1 统一错误转换

```rust
pub struct CliError {
    pub code: String,
    pub message: String,
    pub exit_code: i32,
    pub retryable: bool,
}
```

映射关系：

```text
ApplicationError
      ↓
CLI Error Mapper
      ↓
CliError
      ├── Human Error
      ├── JSON Error
      └── Exit Code
```

### 19.2 错误要求

- 保留稳定业务错误 Code。
- 用户消息不包含内部 Stack Trace。
- 调试信息通过 `--verbose` 输出。
- 原始错误通过 Logging 记录。
- Retryable 只能依据明确重试策略确定。
- 不将所有错误转换为字符串后丢失类型信息。

---

## 20. Rust Module 建议

在既有 CLI Crate 中扩展：

```text
cli/
└── src/
    ├── main.rs
    ├── cli.rs
    ├── commands/
    │   ├── mod.rs
    │   ├── project.rs
    │   ├── input.rs
    │   ├── decompile.rs
    │   ├── task.rs
    │   ├── result.rs
    │   ├── artifact.rs
    │   ├── diagnostic.rs
    │   └── config.rs
    ├── bootstrap.rs
    ├── dispatcher.rs
    ├── output/
    │   ├── mod.rs
    │   ├── human.rs
    │   ├── json.rs
    │   └── progress.rs
    ├── error.rs
    └── signal.rs
```

不得将所有命令逻辑集中在 `main.rs`。

---

## 21. 测试方案

### 21.1 Unit Tests

- Clap 参数定义。
- 命令映射。
- Output Formatter。
- JSON Envelope。
- Error Mapping。
- Exit Code。
- Progress Rendering。
- Global Options。

### 21.2 Integration Tests

- Project Commands。
- Input Commands。
- Decompile Commands。
- Task Commands。
- Result Commands。
- Artifact Commands。
- Diagnostic Commands。
- Config Commands。

### 21.3 Contract Tests

- JSON Schema。
- Exit Code Contract。
- CLI Help Snapshot。
- Agent Skill Invocation Contract。
- CLI Version Contract。

### 21.4 测试矩阵

| 编号 | 测试场景 | 验收标准 |
|---|---|---|
| CLI-001 | CLI Bootstrap | ApplicationContext 初始化正确 |
| CLI-002 | Help | 命令树完整 |
| CLI-003 | Version | 版本信息正确 |
| CLI-004 | Project | CRUD 语义正确 |
| CLI-005 | Input Inspect | 输入信息准确 |
| CLI-006 | Decompile Class | 结果正确 |
| CLI-007 | Decompile JAR | 多 Class 处理正确 |
| CLI-008 | Task Query | 状态查询正确 |
| CLI-009 | Task Cancel | 取消语义正确 |
| CLI-010 | Result Query | Result 数据正确 |
| CLI-011 | Artifact Export | 文件导出正确 |
| CLI-012 | Artifact Verify | 完整性验证正确 |
| CLI-013 | Diagnostic Query | 条件查询正确 |
| CLI-014 | Diagnostic Export | 报告导出正确 |
| CLI-015 | JSON Output | JSON 可解析 |
| CLI-016 | Exit Code | 错误映射正确 |
| CLI-017 | Progress | 不虚构进度 |
| CLI-018 | Cancellation | 取消和恢复正确 |
| CLI-019 | Agent Skill | 调用契约稳定 |
| CLI-020 | Stdout/Stderr | 输出流隔离正确 |

---

## 22. 实施任务清单

| 编号 | 任务 | 优先级 |
|---|---|---|
| CLI-T001 | Clap Command Tree | P0 |
| CLI-T002 | CLI Bootstrap | P0 |
| CLI-T003 | ApplicationContext 接入 | P0 |
| CLI-T004 | Global Options | P0 |
| CLI-T005 | Project Commands | P1 |
| CLI-T006 | Input Commands | P0 |
| CLI-T007 | Decompile Commands | P0 |
| CLI-T008 | Task Commands | P0 |
| CLI-T009 | Result Commands | P0 |
| CLI-T010 | Artifact Commands | P0 |
| CLI-T011 | Diagnostic Commands | P0 |
| CLI-T012 | Configuration Commands | P0 |
| CLI-T013 | Human Output Formatter | P0 |
| CLI-T014 | JSON Output Formatter | P0 |
| CLI-T015 | Exit Code Policy | P0 |
| CLI-T016 | Error Mapping | P0 |
| CLI-T017 | Progress Reporting | P1 |
| CLI-T018 | Cancellation Handling | P0 |
| CLI-T019 | Agent Skill Contract | P0 |
| CLI-T020 | CLI Integration Tests | P0 |

---

## 23. WF-109 完成标准

- [ ] Clap Command Tree 完成。
- [ ] CLI Bootstrap 完成。
- [ ] ApplicationContext 接入完成。
- [ ] Global Options 完成。
- [ ] Project Commands 完成。
- [ ] Input Commands 完成。
- [ ] Decompile Commands 完成。
- [ ] Task Commands 完成。
- [ ] Result Commands 完成。
- [ ] Artifact Commands 完成。
- [ ] Diagnostic Commands 完成。
- [ ] Configuration Commands 完成。
- [ ] Human Output 完成。
- [ ] JSON Output 完成。
- [ ] Exit Code Policy 完成。
- [ ] Error Mapping 完成。
- [ ] Progress Reporting 完成。
- [ ] Cancellation Handling 完成。
- [ ] Agent Skill Contract 完成。
- [ ] JSON Schema 测试通过。
- [ ] 命令集成测试通过。
- [ ] Stdout/Stderr 隔离测试通过。
- [ ] 取消与故障恢复测试通过。

**核心验收条件：用户能够仅通过 `classveil` 完成输入检查、Class/JAR 反编译、Task 查询、Result 查询、Artifact 导出和 Diagnostic 查询；脚本与 Agent Skill 能够通过稳定 JSON 契约调用 CLI，并可靠判断命令执行结果。**

---

## 24. 下一工作包

下一工作包：

**JRX-M5-WF-110《Desktop Integration 实施方案》**

重点实现：

- Desktop Bootstrap。
- ApplicationContext 接入。
- gpui 主窗口。
- Workspace 与导航结构。
- Project 管理界面。
- Input 管理界面。
- Decompile Workflow。
- Task Center。
- Result Explorer。
- Java Source Viewer。
- Artifact Browser。
- Diagnostic Viewer。
- Configuration UI。
- Progress 与 Cancellation。
- Desktop State Management。
- Desktop Integration Tests。

继续沿用 M5 原定 12 个工作包，不新增规范系列。