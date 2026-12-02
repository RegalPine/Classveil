# JRX-TECH-014《命令行应用架构规范》

- **规范编号**：JRX-TECH-014
- **规范名称**：CLI Architecture Specification
- **所属系列**：JRX-TECH
- **版本**：1.0
- **状态**：设计基线
- **适用产品**：Classveil CLI
- **CLI 命令**：`classveil`
- **技术基线**：Rust + clap
- **前置规范**：
  - JRX-TECH-001《技术架构总体设计规范》
  - JRX-TECH-002《Rust Workspace 总体结构规范》
  - JRX-TECH-003《Crate 边界与依赖治理规范》
  - JRX-TECH-004《Core Engine API 规范》
  - JRX-TECH-005《Engine Contract 与数据交换规范》
  - JRX-TECH-006《Application Services 架构规范》
  - JRX-TECH-007《Task Runtime 架构规范》
  - JRX-TECH-008《Pipeline Execution Runtime 规范》
  - JRX-TECH-009《Resource & Cancellation Runtime 规范》
  - JRX-TECH-011《SQLite 数据架构规范》
  - JRX-TECH-012《分析产物存储架构规范》

> **顶注（2026-12-01，JRX-TECH-010 ADR-012）**：CLI 不再拥有或读写任何持久化状态：不创建
> 目录、不打开数据库、不写日志文件；`doctor` 上报 `store=memory`、`persistent=false`，
> `config path` 只报 `data_root`/`config_dir`/`logs`。因此本文中关于「下次启动恢复查询」、
> 「已落库记录」、「共用 SQLite 访问体系」的描述均已未接线（实现代码已删除）；命令面、退出码、
> 输出信封与取消语义部分仍有效。

---

## 1. 建设目标

### 1.1 建设背景

Classveil CLI 是 Classveil 的命令行交互入口。

CLI 不只是 Desktop 的简化版本，还承担自动化分析和 Agent 工具调用职责。

主要使用场景包括：

- 单个 Class 文件反编译。
- JAR 文件反编译。
- Java 项目静态分析。
- 指定类和方法分析。
- 字节码查看。
- IR、AST 和控制流信息导出。
- 分析报告生成。
- Artifact 查询与导出。
- 批量分析。
- 任务状态查询。
- 任务取消。
- Agent Skill 调用。
- CI/CD 自动化集成。

### 1.2 建设目标

1. 建立稳定的 `classveil` 命令体系。
2. 建立一致的参数和配置规范。
3. 支持交互式与非交互式执行。
4. 支持机器可读输出。
5. 支持自动化脚本集成。
6. 支持 Agent Skill 调用。
7. 支持长时间任务管理。
8. 支持批量分析。
9. 支持统一退出码。
10. 与 Desktop 共用 Application Services 和 Core Engine。

### 1.3 非目标

V1 不负责：

- 远程服务器控制。
- Daemon 服务。
- 网络 API。
- 多用户远程任务管理。
- 云端任务调度。
- 分布式 Worker。
- 独立实现反编译算法。
- 直接暴露 Engine 内部 Rust API。

---

## 2. 总体架构

### 2.1 架构定位

CLI 属于 Presentation Layer。

CLI 将命令行参数解析为 Application Commands，通过 Application Services 执行业务用例，并将执行结果转换为终端文本或结构化数据。

```mermaid
flowchart TB
    USER["User / Script / Agent"]

    subgraph CLI["Classveil CLI"]
        ENTRY["CLI Entry"]
        PARSER["Argument Parser"]
        COMMAND["Command Dispatcher"]
        CONTEXT["Execution Context"]
        FORMATTER["Output Formatter"]
        EXIT["Exit Code Mapper"]
    end

    subgraph APPLICATION["Application Layer"]
        FACADE["Application Facade"]
        COMMANDS["Command Services"]
        QUERIES["Query Services"]
        TASK["Task Runtime"]
        PIPELINE["Pipeline Runtime"]
    end

    subgraph CORE["Core Platform"]
        DOMAIN["Domain"]
        ENGINE["Core Engine"]
        INFRA["Infrastructure"]
    end

    USER --> ENTRY
    ENTRY --> PARSER
    PARSER --> COMMAND
    COMMAND --> CONTEXT
    CONTEXT --> FACADE
    FACADE --> COMMANDS
    FACADE --> QUERIES
    COMMANDS --> TASK
    TASK --> PIPELINE
    PIPELINE --> ENGINE
    COMMANDS --> DOMAIN
    QUERIES --> INFRA
    FACADE --> FORMATTER
    FORMATTER --> EXIT
```

### 2.2 架构原则

- CLI 不实现业务逻辑。
- CLI 不直接调用 Engine。
- CLI 不直接操作 SQLite。
- CLI 不直接访问 Artifact 文件系统路径。
- 所有业务操作通过 Application Services。
- CLI 与 Desktop 共享 Application API。
- CLI 输出协议保持稳定。
- 非交互执行不依赖终端能力。

### 2.3 CLI 与 Desktop 的关系

| 维度 | Desktop | CLI |
|---|---|---|
| 产品定位 | 图形化工作台 | 命令行工具 |
| 用户交互 | GUI | Terminal |
| 参数入口 | UI Action | Command Arguments |
| 业务执行 | Application Services | Application Services |
| Engine | 共用 | 共用 |
| SQLite | 共用访问体系（未接线：无数据库，JRX-TECH-010 ADR-012） | 共用访问体系（未接线） |
| Artifact | 共用 | 共用 |
| Task Runtime | 共用 | 共用 |
| 结果输出 | View Model | Text/JSON |

二者只能在表现层存在差异，不能在业务规则上形成两套实现。

---

## 3. 工程结构

### 3.1 Crate 结构

建议使用独立 CLI Crate：

```text
crates/
└── classveil-cli/
    └── src/
        ├── main.rs
        ├── lib.rs
        │
        ├── bootstrap/
        │   ├── mod.rs
        │   ├── configuration.rs
        │   └── container.rs
        │
        ├── cli/
        │   ├── mod.rs
        │   ├── parser.rs
        │   ├── root.rs
        │   ├── arguments.rs
        │   └── validation.rs
        │
        ├── commands/
        │   ├── mod.rs
        │   ├── project.rs
        │   ├── import.rs
        │   ├── decompile.rs
        │   ├── analyze.rs
        │   ├── inspect.rs
        │   ├── artifact.rs
        │   ├── task.rs
        │   ├── report.rs
        │   └── config.rs
        │
        ├── context/
        │   ├── mod.rs
        │   ├── execution.rs
        │   └── output.rs
        │
        ├── formatter/
        │   ├── mod.rs
        │   ├── text.rs
        │   ├── json.rs
        │   └── jsonl.rs
        │
        ├── errors/
        │   ├── mod.rs
        │   └── exit_code.rs
        │
        └── terminal/
            ├── mod.rs
            ├── progress.rs
            ├── color.rs
            └── signal.rs
```

### 3.2 模块职责

| 模块 | 职责 |
|---|---|
| bootstrap | 初始化应用依赖 |
| cli | 命令定义与参数解析 |
| commands | 命令处理与 Application 调用 |
| context | 命令执行上下文 |
| formatter | 输出格式化 |
| errors | 错误映射 |
| terminal | 终端能力适配 |

### 3.3 命令模块约束

Command Handler 只能负责编排：

1. 接收解析后的参数。
2. 执行参数语义校验。
3. 构造 Application Command 或 Query。
4. 调用 Application Services。
5. 转换结果。
6. 返回 CLI Result。

不得在 Command Handler 内执行反编译算法。

---

## 4. 命令体系

### 4.1 命令设计原则

命令应体现用户任务，而不是 Engine 内部模块结构。

命令名称应：

- 简洁。
- 可预测。
- 具有明确业务含义。
- 支持自动补全。
- 保持向后兼容。

### 4.2 一级命令

> **已实施命令面以 `docs/engineering/contracts/cli-contract-v1.md` §2 为准**（v1 一次性
> 命令面修订，2026-11-28；Skill 交付面加法，2026-12-02）。CLI 实际交付的一级命令为
> `decompile`、`analyze`、`inspect`、`version`、`config`、`doctor`、`skill`：分析类命令
> 一次调用读入输入、恢复源码、写出结果并退出，不创建
> project/input/task，因此下表中的 `init`、`project`、`import`、`artifact`、`task`、
> `report` 以及 `result`、`diagnostic` 均未实现，传入即返回退出码 2。`skill` 是 §4.7
> 轻量模式的第三个分派面（与 `version` 同属 context-free），负责把 Agent Skill 载荷
> 投递到目标 agent 自己的目录（JRX-TECH-015 §16.3/§16.4）。本表保留原设计以便
> 追溯，不作为实现依据。

V1 建议定义以下一级命令：

| 命令 | 职责 |
|---|---|
| `version` | 查看版本 |
| `init` | 初始化本地数据环境 |
| `project` | 项目管理 |
| `import` | 导入 Java 输入 |
| `decompile` | 反编译 |
| `analyze` | 静态分析 |
| `inspect` | 查看字节码和结构 |
| `artifact` | Artifact 管理 |
| `task` | 任务管理 |
| `report` | 报告生成与导出 |
| `config` | 配置管理 |

### 4.3 命令树

```mermaid
flowchart TD
    ROOT["classveil"]
    ROOT --> VERSION["version"]
    ROOT --> INIT["init"]
    ROOT --> PROJECT["project"]
    ROOT --> IMPORT["import"]
    ROOT --> DECOMPILE["decompile"]
    ROOT --> ANALYZE["analyze"]
    ROOT --> INSPECT["inspect"]
    ROOT --> ARTIFACT["artifact"]
    ROOT --> TASK["task"]
    ROOT --> REPORT["report"]
    ROOT --> CONFIG["config"]

    PROJECT --> P1["list"]
    PROJECT --> P2["show"]
    PROJECT --> P3["create"]
    PROJECT --> P4["delete"]

    IMPORT --> I1["jar"]
    IMPORT --> I2["class"]

    ARTIFACT --> A1["list"]
    ARTIFACT --> A2["show"]
    ARTIFACT --> A3["export"]
    ARTIFACT --> A4["verify"]

    TASK --> T1["list"]
    TASK --> T2["show"]
    TASK --> T3["cancel"]
```

### 4.4 命令层级约束

一级命令对应主要业务能力。

二级命令用于管理该业务能力下的具体资源。

不得为了暴露每一个 Engine Stage 而无限增加一级命令。

### 4.5 反编译命令

示例：

```bash
classveil decompile ./example.jar
```

指定项目：

```bash
classveil decompile ./example.jar \
  --project demo \
  --output-format json
```

指定类：

```bash
classveil decompile ./example.jar \
  --class com.example.UserService
```

指定输出：

```bash
classveil decompile ./example.jar \
  --output ./output \
  --overwrite
```

说明：

- `--output` 表示用户导出目录。
- 内部 Artifact 仍然由 Artifact Storage 管理。
- 不允许 CLI 将用户指定输出目录直接当作内部 Artifact 根目录。

### 4.6 分析命令

```bash
classveil analyze ./example.jar
```

指定分析范围：

```bash
classveil analyze ./example.jar \
  --scope class \
  --class com.example.UserService
```

指定分析能力：

```bash
classveil analyze ./example.jar \
  --include cfg,dataflow,type-inference
```

分析能力选项必须映射到正式定义的 Analysis Profile，不允许任意字符串直接传递给 Engine。

### 4.7 轻量分派（实现基线，2026-12-02）

`main` 按命令需要多少运行时分成三条路径，判据集中在 `commands::is_context_free` 与
`commands::needs_services`，二者互斥：

| 分派 | 命令 | 建立什么 |
|---|---|---|
| context-free | `version`、`skill install\|list\|uninstall` | 不解析应用路径、不建装配根、不创建数据根 |
| one-shot | `inspect`、`decompile`、`analyze` | `ApplicationBootstrap::build_oneshot`，不打开也不创建 SQLite |
| services | `doctor`、`config` | 完整 `build`，按需完成 first-run 初始化 |

放在装配根之前分派的理由是**副作用**而不是性能：`version` 只报告编译进去的信息，
`skill` 只在用户点名的两个目录之间搬文件，为它们解析应用路径会凭空创建一个
`~/.classveil`（JRX-TECH-010 ADR-012 的可弃数据根语义）。任何越界命令进入 dispatch 时报
`CV-APP-OPS-001`，不静默降级。

`skill` 族的语义边界由 JRX-TECH-015 §16.3/§16.4 定义（目标目录属于 agent、更新不得覆盖
用户内容），CLI 侧的契约登记见 `docs/engineering/contracts/cli-contract-v1.md` §2 与 §5
（`CV-CLI-SKL-001..004`）。它不新增业务面：命令不读 Engine、不写存储，因此与一次性命令
一样接受“跑完不留对象”的同一组断言。

---

## 5. 参数设计

### 5.1 参数分类

| 参数类型 | 示例 |
|---|---|
| 位置参数 | JAR 文件路径 |
| 选项参数 | `--project` |
| 开关参数 | `--overwrite` |
| 枚举参数 | `--format json` |
| 多值参数 | `--include cfg,ir` |
| 全局参数 | `--config` |
| 环境参数 | `CLASSVEIL_HOME` |

### 5.2 全局参数

建议支持：

```bash
classveil \
  --config ./classveil.toml \
  --data-dir ./classveil-data \
  --log-level info \
  --output-format json \
  decompile ./example.jar
```

全局参数：

| 参数 | 说明 |
|---|---|
| `--config` | 配置文件 |
| `--data-dir` | 产品数据目录 |
| `--log-level` | 日志级别 |
| `--output-format` | 输出格式 |
| `--no-color` | 禁用终端颜色 |
| `--quiet` | 减少非必要输出 |
| `--verbose` | 增加诊断信息 |
| `--help` | 帮助 |
| `--version` | 版本 |

### 5.3 参数优先级

配置来源优先级：

1. 命令行参数。
2. 环境变量。
3. 配置文件。
4. 产品默认值。

相同配置项必须遵循统一优先级。

### 5.4 参数验证

参数验证分为：

**语法验证**

由 clap 完成：

- 参数是否存在。
- 类型是否正确。
- 枚举值是否合法。
- 是否存在冲突参数。

**语义验证**

由 Command/Application 完成：

- 输入文件是否存在。
- 文件类型是否支持。
- 项目是否有效。
- 分析选项是否兼容。
- 输出路径是否允许写入。
- 资源预算是否满足。

### 5.5 参数兼容性

已发布参数不得随意改变含义。

废弃参数必须：

1. 标记为 Deprecated。
2. 输出迁移提示。
3. 保留合理兼容期。
4. 在正式删除前更新文档。

---

## 6. 执行模式

### 6.1 模式分类

CLI 支持三种执行模式：

| 模式 | 说明 |
|---|---|
| Interactive | 面向用户的终端交互 |
| Non-interactive | 脚本自动化 |
| Machine-readable | 机器可解析输出 |

### 6.2 自动模式识别

CLI 应检测：

- stdin 是否为 TTY。
- stdout 是否为 TTY。
- stderr 是否为 TTY。

但不能只根据 TTY 状态推断用户是否允许交互。

建议提供显式参数：

```bash
--yes
--no-interactive
```

### 6.3 非交互原则

在 Non-interactive 模式下：

- 不弹出确认提示。
- 不等待用户输入。
- 缺少必要参数时返回错误。
- 危险操作必须通过显式参数授权。
- 进度信息不得污染机器可读 stdout。

### 6.4 确认机制

危险操作示例：

```bash
classveil project delete demo
```

交互式模式可以请求确认。

非交互式模式必须要求：

```bash
classveil project delete demo --yes
```

---

## 7. 输出协议

### 7.1 输出格式

V1 支持：

- Text。
- JSON。
- JSONL。

### 7.2 输出通道

| 通道 | 用途 |
|---|---|
| stdout | 正常结果 |
| stderr | 诊断、警告、进度和错误 |
| Exit Code | 命令执行结果 |

必须遵循：

**stdout 在 JSON/JSONL 模式下只能输出约定的数据内容。**

不得混入：

- 进度条。
- 彩色日志。
- 调试信息。
- 非结构化错误提示。

### 7.3 JSON 输出

> **修订说明（M6-WF-04 契约冻结，2026-11-24）**：实现基线的 envelope 冻结为
> `schema_version: "1"`（字符串）、三态 `status ∈ {success, partial, error}`
> 与恒定存在的 `data`/`error`/`meta`（含 `request_id`）键。三态 status 是
> §8.4 PARTIAL_SUCCESS 在数据面的必要表达（`success` 布尔无法区分 partial），
> 且 M5 Agent Skill 已按此形状发布。下方示例保留原始意图，权威形状以
> `docs/engineering/contracts/cli-contract-v1.md` §3 与
> `envelope.schema.json` 为准。

成功示例：

```json
{
  "schema_version": 1,
  "success": true,
  "command": "decompile",
  "data": {
    "task_id": "task-001",
    "analysis_result_id": "result-001",
    "artifact_count": 12
  }
}
```

失败示例：

```json
{
  "schema_version": 1,
  "success": false,
  "command": "decompile",
  "error": {
    "code": "ART-008",
    "message": "Insufficient storage space",
    "retryable": false
  }
}
```

### 7.4 JSONL 输出

> **修订说明（M6-WF-04 契约冻结，2026-11-24）**：事件 `type` 冻结为闭集
> `{task_started, progress, diagnostic, task_completed}`；`progress` 只携带
> 真实运行时计数（`stage`/`completed`/`total`，未知即省略、绝不估算百分比），
> 不使用示例中的 `progress: 25` 百分比字段。流式命令以 `task_completed`
> 收尾且不再追加最终 envelope。权威结构以
> `docs/engineering/contracts/jsonl-event.schema.json` 为准。
>
> **修订说明（M6-WF-07 三形态一致性验收，2026-11-24）**：
>
> 1. `task_completed.success` 的判定规则冻结为「镜像任务状态」的显式集合：
>    `Completed` / `CompletedWithWarnings` / `Partial` 为 `true`，其余终态为 `false`。
>    该集合与 §8.2 中退出码 0（SUCCESS）/9（PARTIAL_SUCCESS）的成功面一致，
>    实现单点为 `output::status_success`；此前实现遗漏 `CompletedWithWarnings`，
>    会出现「exit 0 但 `success: false`」的自相矛盾，已修正。
> 2. `diagnostic` 事件的数据源明确为**已记录的诊断**：Application Pipeline 在
>    写出终态之前将 M1–M4 产生的恢复诊断 ingest 进 Diagnostics 存储（JRX-M5-WF-108
>    §15.2/§20），因此「观测到终态即观测到完整诊断集」，CLI 流式诊断与
>    `diagnostic count/list` 查询、Desktop 诊断页必然一致（回归断言见
>    `cross_entry_consistency.rs` CE-005）。此前该链路只保留计数，事件与查询恒为空。

适合：

- 大型批量分析。
- 多任务执行。
- 流式诊断输出。
- Agent 消费。

每行必须是独立合法 JSON 对象。

示例：

```json
{"type":"task_started","task_id":"task-001"}
{"type":"progress","task_id":"task-001","progress":25}
{"type":"diagnostic","code":"DEC-001","message":"Method recovery incomplete"}
{"type":"task_completed","task_id":"task-001","success":true}
```

### 7.5 Schema Version

JSON 和 JSONL 必须有明确版本策略。

字段增加原则上保持向后兼容。

字段删除或语义变化必须进行版本管理。

### 7.6 输出确定性

机器可读输出必须尽可能保持稳定：

- 字段名称固定。
- 枚举值固定。
- 时间格式固定。
- 错误代码稳定。
- 不依赖终端语言环境。

默认时间格式使用 UTC ISO 8601。

---

## 8. 退出码规范

### 8.1 设计原则

退出码是 CLI 自动化集成的重要协议。

必须稳定、明确、可预测。

### 8.2 退出码定义

| 退出码 | 名称 | 说明 |
|---:|---|---|
| 0 | SUCCESS | 成功 |
| 1 | GENERAL_ERROR | 通用错误 |
| 2 | ARGUMENT_ERROR | 参数错误 |
| 3 | INPUT_ERROR | 输入文件或数据错误 |
| 4 | CONFIGURATION_ERROR | 配置错误 |
| 5 | STORAGE_ERROR | 存储错误 |
| 6 | ANALYSIS_ERROR | 分析失败 |
| 7 | RESOURCE_ERROR | 资源不足 |
| 8 | CANCELLED | 用户取消 |
| 9 | PARTIAL_SUCCESS | 部分成功 |
| 10 | NOT_FOUND | 对象不存在 |
| 11 | INTEGRITY_ERROR | 完整性校验失败 |
| 12 | INTERNAL_ERROR | 内部错误 |

### 8.3 退出码映射

CLI 必须将 Application Error 映射为稳定 Exit Code。

不得直接将 Rust 内部错误类型或系统 errno 作为公开退出码。

### 8.4 部分成功

批量分析可能存在部分成功。

例如：

- 100 个 Class 中 95 个成功。
- 5 个 Class 发生反编译失败。

如果批量任务完成且产生有效结果，应返回 PARTIAL_SUCCESS，并在结果中说明成功和失败数量。

### 8.5 取消语义

用户取消任务后，应在任务真正进入 Cancelled 终态时返回取消退出码。

不能在取消请求发出时就认定任务已取消。

---

## 9. 长时间任务管理

### 9.1 任务模式

CLI 支持：

- 前台阻塞执行。
- 前台流式输出。
- 返回 Task ID 后退出。

V1 不提供后台 Daemon 或独立服务模式。

### 9.2 前台执行

```bash
classveil decompile ./example.jar
```

命令等待任务完成。

终端可以显示进度条。

### 9.3 JSON 流式执行

```bash
classveil decompile ./example.jar \
  --output-format jsonl
```

执行期间通过 stdout 输出结构化事件。

### 9.4 Task 查询

```bash
classveil task list
```

```bash
classveil task show task-001
```

### 9.5 Task 取消

```bash
classveil task cancel task-001
```

CLI 只提交取消请求。

实际取消由 Task Runtime 执行。

### 9.6 前后台边界

V1 不允许命令退出后依赖一个隐藏常驻进程继续执行任务。

如果 CLI 进程退出，当前进程拥有的活动任务必须按照 Task Runtime 的关闭与取消策略处理。

已提交的 Artifact 和已持久化的任务记录应能够在下次启动时恢复查询。（未接线：JRX-TECH-010
ADR-012 后无跨进程记录，下次启动什么也恢复不到；CLI 与 Desktop 共用同一个会话级存储。）

---

## 10. 批量分析

### 10.1 使用场景

支持：

- 多个 JAR。
- 多个 Class。
- 多项目。
- 批量 Artifact 导出。
- 批量完整性验证。

### 10.2 批量输入

示例：

```bash
classveil decompile \
  ./lib-a.jar \
  ./lib-b.jar \
  ./lib-c.jar
```

也可使用输入清单：

```bash
classveil decompile \
  --input-list ./inputs.txt
```

### 10.3 批量执行

批量执行必须通过统一 Task Runtime 管理。

不能在 CLI 层自行创建无限数量的并发任务。

### 10.4 结果汇总

批量任务应包含：

- 总输入数量。
- 成功数量。
- 失败数量。
- 跳过数量。
- 部分成功数量。
- Artifact 数量。
- 总耗时。
- 诊断摘要。

### 10.5 失败策略

支持明确的批量失败策略：

| 策略 | 说明 |
|---|---|
| Continue | 单项失败后继续 |
| Fail Fast | 首个失败后停止提交新任务 |
| Best Effort | 尽可能完成并汇总 |

失败策略必须映射到正式 Application 执行选项。

---

## 11. 文件导入与导出

### 11.1 导入

支持：

```bash
classveil import jar ./example.jar
```

```bash
classveil import class ./UserService.class
```

导入结果返回 Project ID、Input ID 或 Task ID 等稳定标识。

### 11.2 导出

源码导出：

```bash
classveil artifact export \
  --result result-001 \
  --type java-source \
  --output ./sources
```

完整性验证：

```bash
classveil artifact verify artifact-001
```

### 11.3 路径安全

- 输入路径允许用户指定。
- 输出路径必须经过安全校验。
- 不允许覆盖内部 Artifact。
- 覆盖用户文件必须由显式选项授权。
- 归档导出必须防止路径穿越。
- 不允许通过文件名隐式执行任何程序。

---

## 12. 配置管理

### 12.1 配置文件

建议使用 TOML。

示例：

```toml
[application]
data_dir = "~/.local/share/classveil"
language = "en"

[engine]
max_parallel_tasks = 4

[storage]
max_artifact_size_mb = 1024
temp_storage_limit_mb = 2048

[output]
format = "text"
color = "auto"

[logging]
level = "info"
```

具体配置字段以 Application 与 Runtime 的正式配置模型为准。

### 12.2 配置命令

```bash
classveil config show
```

```bash
classveil config get engine.max_parallel_tasks
```

```bash
classveil config set engine.max_parallel_tasks 4
```

### 12.3 配置校验

配置修改必须经过统一校验。

非法配置不得静默忽略。

### 12.4 敏感信息

不得将密码、密钥或其他敏感凭证直接写入普通配置文件。

Classveil V1 不需要为本地分析建立独立的云凭证管理体系。

---

## 13. 信号处理与取消

### 13.1 信号处理

CLI 必须支持操作系统中断信号。

主要包括：

- Ctrl+C。
- SIGINT。
- SIGTERM（平台支持时）。

### 13.2 取消流程

```mermaid
sequenceDiagram
    participant U as User
    participant C as CLI
    participant A as Application
    participant T as Task Runtime
    participant E as Engine

    U->>C: Ctrl+C
    C->>A: Cancel Request
    A->>T: Request Cancellation
    T->>E: Cancellation Token
    E-->>T: Stop at Safe Point
    T-->>A: Cancelled
    A-->>C: Final Task State
    C-->>U: Exit Code 8
```

### 13.3 取消约束

- 取消是协作式的。
- CLI 必须允许必要的清理时间。
- 取消不能导致正式 Artifact 被误标记为可用。
- 已提交的 Artifact 应保持有效。
- 未提交的临时 Artifact 应进入清理流程。

### 13.4 重复信号

第一次中断触发正常取消。

重复中断可以触发更严格的退出策略，但必须记录可能存在的未完成清理。

---

## 14. Agent 友好性

### 14.1 设计定位

CLI 是 Agent Skill 的执行接口之一。

Agent Skill 通过命令行调用 Classveil 能力，不应直接操作 Rust 内部 API。

### 14.2 Agent 使用要求

CLI 必须提供：

- 稳定命令名称。
- 明确参数。
- 机器可读输出。
- 稳定退出码。
- 稳定错误代码。
- 可查询任务状态。
- 可取消任务。
- 明确的输入输出路径。
- 不依赖交互式确认的执行方式。

### 14.3 示例

```bash
classveil decompile ./target.jar \
  --no-interactive \
  --output-format json
```

Agent 可以根据返回结果继续处理：

```text
1. 读取 task_id。
2. 查询任务状态。
3. 检查分析结果。
4. 查询 Artifact。
5. 导出 Java 源码。
6. 读取质量报告。
```

### 14.4 安全边界

Agent 调用 CLI 不代表获得系统任意文件访问权限。

所有输入输出路径必须遵循应用安全策略。

CLI 不得将不可信参数拼接为 Shell 命令执行。

---

## 15. 帮助系统与文档

### 15.1 帮助信息

所有命令必须支持：

```bash
classveil --help
```

```bash
classveil decompile --help
```

### 15.2 帮助内容

至少包括：

- 命令说明。
- 参数说明。
- 参数类型。
- 默认值。
- 枚举值。
- 示例。
- 注意事项。

### 15.3 示例一致性

帮助示例必须可以实际执行，不能使用未实现的参数或虚构功能。

### 15.4 Shell Completion

V1 应支持常见 Shell 的命令补全生成：

- Bash。
- Zsh。
- Fish。
- PowerShell。

具体完成脚本通过 clap 的补全能力生成。

---

## 16. 版本与兼容性

### 16.1 版本查询

```bash
classveil version
```

建议输出：

```text
Classveil 1.0.0
Platform: macOS
Architecture: aarch64
Engine: 1.0.0
Data Schema: 1
```

### 16.2 命令兼容性

- 已发布命令不得随意重命名。
- 参数语义不得静默改变。
- 输出 Schema 必须版本化。
- 退出码不得随意重新分配。
- Deprecated 命令必须有迁移周期。

### 16.3 版本信息

CLI、Application、Engine 和数据 Schema 版本应分别管理。

不得假设产品版本与 Engine 版本完全相同。

---

## 17. 可观测性

### 17.1 日志

CLI 日志默认写入 stderr 或应用日志文件。

机器可读 stdout 不得混入日志。

### 17.2 日志级别

支持：

- error。
- warn。
- info。
- debug。
- trace。

### 17.3 命令执行记录

建议记录：

- Command Name。
- 参数摘要。
- Task ID。
- Project ID。
- 执行耗时。
- Exit Code。
- 失败代码。

不得默认记录完整文件内容或可能泄露用户数据的敏感参数。

### 17.4 诊断输出

Verbose 模式可输出更详细的诊断信息。

普通模式应保持简洁。

---

## 18. 性能与资源治理

### 18.1 资源控制

CLI 必须遵循统一 Resource Governance：

- CPU 并发许可。
- 内存预算。
- 临时磁盘空间预算。
- Artifact 空间限制。
- Task Runtime 并发限制。

### 18.2 输入流

大型输入必须采用受控读取方式。

不应默认将整个 JAR 文件复制到内存。

### 18.3 输出流

大型分析结果应支持：

- 流式输出。
- 分页查询。
- Artifact 导出。
- JSONL 事件输出。

### 18.4 输出背压

如果下游管道无法及时消费输出，CLI 应避免无限制缓存输出数据。

应通过受控缓冲和任务取消机制管理背压。

---

## 19. 测试架构

### 19.1 测试分层

| 测试类型 | 测试对象 |
|---|---|
| Parser Test | clap 参数解析 |
| Validation Test | 参数语义验证 |
| Command Test | 命令执行 |
| Formatter Test | Text/JSON/JSONL |
| Exit Code Test | 退出码映射 |
| Integration Test | Application Services |
| Automation Test | Shell 脚本集成 |
| Agent Test | 机器可读交互 |
| Cross-platform Test | Windows/macOS/Linux |

### 19.2 关键测试场景

- 参数缺失。
- 参数冲突。
- 输入文件不存在。
- 不支持的文件格式。
- 输出路径不可写。
- 磁盘空间不足。
- 任务取消。
- 批量部分失败。
- JSON 输出无污染。
- JSONL 流式事件完整。
- stdout/stderr 分离。
- Ctrl+C 正常取消。
- 非交互模式下危险操作拒绝执行。
- 配置优先级正确。
- Shell Completion 正常生成。

### 19.3 自动化验收

所有核心命令必须具备可重复执行的自动化测试。

测试应验证：

- 命令返回码。
- stdout 内容。
- stderr 内容。
- 数据库结果。（未接线：无数据库；改断言为“命令不留任何存储”）
- Artifact 结果。
- Task 终态。

---

## 20. 技术决策记录

| 决策编号 | 决策事项 | 结论 |
|---|---|---|
| JRX-TECH-014-ADR-001 | CLI 命令 | `classveil` |
| JRX-TECH-014-ADR-002 | 参数解析 | clap |
| JRX-TECH-014-ADR-003 | 架构定位 | Presentation Layer |
| JRX-TECH-014-ADR-004 | 业务执行 | Application Services |
| JRX-TECH-014-ADR-005 | 一级命令 | 按业务能力划分 |
| JRX-TECH-014-ADR-006 | 输出格式 | Text/JSON/JSONL |
| JRX-TECH-014-ADR-007 | 标准输出 | 机器数据专用 |
| JRX-TECH-014-ADR-008 | 错误协议 | 稳定错误代码 |
| JRX-TECH-014-ADR-009 | 退出码 | 统一退出码体系 |
| JRX-TECH-014-ADR-010 | 长任务 | Task Runtime |
| JRX-TECH-014-ADR-011 | 后台常驻服务 | V1 不支持 |
| JRX-TECH-014-ADR-012 | Agent 集成 | CLI + Skill |
| JRX-TECH-014-ADR-013 | 配置格式 | TOML |
| JRX-TECH-014-ADR-014 | Shell Completion | V1 支持主流 Shell |
| JRX-TECH-014-ADR-015 | 反编译/分析/查看命令的执行形态 | 一次性执行：不建 project/input/task，不进 Task Runtime；Task Runtime 与存储层保留给桌面端与后续批量场景（2026-12-01 补记：存储层已改为会话级内存，见 JRX-TECH-010 ADR-012，“不写 SQLite”对所有命令成立） |

---

## 21. 验收标准

- [ ] `classveil` 命令能够独立运行。
- [ ] 所有一级命令具备统一命令结构。
- [ ] clap 参数解析工作正常。
- [ ] 全局配置优先级正确。
- [ ] 支持 Text、JSON、JSONL。
- [ ] JSON/JSONL stdout 不受日志污染。
- [ ] 退出码稳定。
- [ ] 支持非交互执行。
- [ ] 支持任务进度输出。
- [ ] 支持协作式取消。
- [ ] 支持批量分析。
- [ ] 支持 Artifact 查询和导出。
- [ ] 支持任务查询和取消。
- [ ] 支持配置查询与修改。
- [ ] 支持 Shell Completion。
- [ ] Agent 能通过 CLI 完成机器可读调用。
- [ ] CLI 不直接依赖 Engine 内部实现。
- [ ] CLI 与 Desktop 共享 Application Services。
- [ ] CLI 与 Desktop 的业务结果一致。
- [ ] 支持 Windows/macOS/Linux。

---

## 22. 本规范结论

Classveil CLI 采用 Rust + clap 构建，作为 Classveil 的命令行应用入口。

核心原则：

1. CLI 是独立 Presentation Adapter。
2. `classveil` 是唯一正式 CLI 命令。
3. 命令按业务能力组织。
4. Application Services 是唯一业务入口。
5. Text、JSON、JSONL 构成统一输出体系。
6. stdout 与 stderr 严格分离。
7. 退出码构成稳定自动化协议。
8. 长时间任务由统一 Task Runtime 管理。
9. 支持非交互和批量分析。
10. 为 Agent Skill 提供稳定调用接口。
11. Desktop 与 CLI 共享核心业务能力。
12. V1 不建设后台 Daemon 或远程任务服务。

**本规范完成后，Classveil 的命令行应用架构和自动化调用边界正式确定。**