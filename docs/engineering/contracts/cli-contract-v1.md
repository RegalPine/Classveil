# Classveil CLI 契约 v1（M6-WF-04 冻结）

- 编号：CV-CONTRACT-CLI-V1
- 冻结基线：JRX-TECH-014《命令行应用架构规范》§4/§5/§7/§8
- 冻结测试：`apps/classveil-cli/tests/cli_contract.rs`（CT-001..CT-006）
- Schema：`envelope.schema.json`（JSON envelope）、`jsonl-event.schema.json`（JSONL 事件行）

本文档是 `classveil` CLI 的对外稳定契约。V1 内只允许**加法变更**（新命令、
新可选参数、envelope `data` 内新字段）；任何破坏性变更必须提升
`schema_version` 并在本文件登记版本历史。

## 1. 全局参数

全部为 global flag，可出现在命令任意位置：

| 参数 | 取值 | 默认 | 语义 |
|---|---|---|---|
| `--home <DIR>` | 路径 | 平台数据根 | Classveil 数据目录（TECH-014 §5.1） |
| `--output <FMT>` | `human` \| `json` \| `jsonl` | `human` | 输出呈现格式（§5.2、§7.1） |
| `--quiet` | flag | off | 精简输出；从不抑制业务结果（§14.4） |
| `--no-color` | flag | off | 关闭 human 输出 ANSI 颜色 |
| `--verbose` | flag | off | 提高运行日志详细度 |
| `--config <FILE>` | 路径 | 自动发现 | 显式配置文件（§5.1） |

## 2. 命令树（封闭集，31 个叶子命令）

CT-001 断言 `--help` 输出恰好覆盖下列一级命令；CT-002 对每个命令族做
`--help` 冒烟（exit 0 且含 `Usage`）。envelope `command` 字段使用表中
点号标签（稳定，不随文案变化）。

| 命令 | envelope 标签 | 位置参数 | 专属参数 |
|---|---|---|---|
| `version` | `version` | — | — |
| `init` | `init` | — | — |
| `doctor` | `doctor` | — | — |
| `inspect <PATH> --project <ID>` | `inspect` | PATH | `--project`（必填） |
| `report [--project ID] [--task ID] [--output-file F]` | `report` | — | `--project`/`--task`（至少一个生效，`--task` 优先）/`--output-file` |
| `import class\|jar\|directory <PATH> --project <ID>` | `import.class` 等 | PATH | `--project`（必填） |
| `project create --name N [--description D] [--path P]` | `project.create` | — | `--name` 必填 |
| `project list [--limit N] [--offset N]` | `project.list` | — | limit 默认 50，offset 默认 0 |
| `project show <ID>` | `project.show` | ID | — |
| `project delete <ID> [--force]` | `project.delete` | ID | 非交互缺 `--force` 时拒绝（§6.4） |
| `input inspect --project P <PATH>` | `input.inspect` | PATH | `--project` 必填 |
| `input validate --project P <PATH>` | `input.validate` | PATH | `--project` 必填 |
| `decompile class\|jar\|directory <PATH> --project P …` | `decompile.class` 等 | PATH | `--project` 必填；`--output-dir`；`--target-version N`；`--quality-report BOOL`（默认 true）；`--require-complete`；`--timeout S`（默认 300） |
| `analyze class\|jar\|directory <PATH> --project P …` | `analyze.class` 等 | PATH | `--project` 必填；`--profile quick\|standard\|deep`（默认 standard，封闭枚举）；`--timeout S`（默认 300） |
| `task list --project P [--limit N]` | `task.list` | — | limit 默认 50 |
| `task show <ID>` / `task cancel <ID>` / `task retry <ID>` | `task.show` 等 | ID | — |
| `result list --task T` / `result inspect --task T` | `result.list` / `result.inspect` | — | `--task` 必填 |
| `result show <ID>` | `result.show` | ID | — |
| `artifact list --task T` | `artifact.list` | — | `--task` 必填 |
| `artifact show <ID>` / `artifact verify <ID>` | `artifact.show` / `artifact.verify` | ID | — |
| `artifact export <ID> --output-file F` | `artifact.export` | ID | `--output-file` 必填 |
| `diagnostic list --task T [--severity S] [--limit N]` | `diagnostic.list` | — | `--severity` 逗号分隔；limit 默认 50 |
| `diagnostic show <ID>` / `diagnostic count --task T` | `diagnostic.show` / `diagnostic.count` | ID / — | — |
| `diagnostic export --task T [--format json\|jsonl\|json-lines\|text] [--output-file F]` | `diagnostic.export` | — | format 默认 `json` |
| `config show` / `config validate` / `config path` | `config.show` 等 | — | — |

### 2.1 analyze profile 语义（TECH-014 §4.6）

profile 名是封闭枚举，映射到固定 pipeline 选项快照，绝不把任意能力字符串
透传给引擎：

| profile | generate_source | generate_source_map | generate_quality_report |
|---|---|---|---|
| `quick` | false | false | true |
| `standard` | true | false | true |
| `deep` | true | true | true |

## 3. JSON envelope（`--output json` / 非流式 `jsonl`）

stdout 恰好一个 JSON 文档（json 为 pretty，jsonl 为单行紧凑）。键集封闭：

```
schema_version : "1"（字符串）
command        : 点号标签（§2 表）
status         : "success" | "partial" | "error"
data           : 命令载荷；status=error 时为 null
error          : null，或 { code, message, retryable }（code 为稳定 CV-* 业务码）
meta           : { request_id, …允许加法字段 }
```

`status` 描述**命令**结果类别，不描述反编译完整度；完整度在
`data`（result/task 视图）内表达。机器可读输出确定性遵循 §7.6：字段名、
枚举值固定，时间为 UTC ISO 8601，不依赖终端语言环境。

## 4. JSONL 事件流（`--output jsonl`，长任务命令）

`decompile *` 与 `analyze *` 在 `--output jsonl` 下进入流式模式：stdout 只
输出独立合法 JSON 对象行，事件 `type` 为**闭集**（TECH-014 §7.4，冻结于
`jsonl-event.schema.json`）：

| 事件 | 字段 | 时机 |
|---|---|---|
| `task_started` | `task_id`, `input` | 任务被接受进入运行时 |
| `progress` | `task_id`, `stage?`, `completed?`, `total?` | 运行时快照变化时；未知字段省略、绝不估算 |
| `diagnostic` | `code`, `severity`, `message` | 终态后逐条（首批诊断）；与 `diagnostic count/list` **同源**（均为已落库记录） |
| `task_completed` | `task_id`, `status`, `success` | 终态；`success` = `status ∈ {Completed, CompletedWithWarnings, Partial}`，镜像任务状态而非进程退出码 |

流式模式序列契约（CT-004 断言）：首行 `task_started`，尾行
`task_completed`，中间仅允许 `progress`/`diagnostic`；流式命令**不再**追加
最终 envelope（事件行已携带结局）。失败时任务命令以 `task_completed`
后跟单行 error envelope 结束，退出码 6。非流式命令的 jsonl 输出即单行
envelope。进度人话与日志一律 stderr（§7.2、§16.3）。

M6-WF-07 补充两项约束（TECH-014 §7.4 修订说明）：其一，`progress` 的
`completed` 语义是**已成功处理的单元数**，因此 `Partial` 运行报 `0/1` 是诚实值
而非缺陷，流末进度必等于运行时存储的进度；其二，`diagnostic` 事件来自
Application Pipeline 在写终态**之前** ingest 的诊断记录，故观测到终态即观测到
完整诊断集。两项均由 `cross_entry_consistency.rs` CE-005 对同一次运行的
「流 vs Services 记录」逐项比对锁定。

## 5. 退出码（TECH-014 §8.2，冻结）

| 退出码 | 名称 | 触发 |
|---:|---|---|
| 0 | SUCCESS | 成功 |
| 1 | GENERAL_ERROR | 通用错误、冲突（`ApplicationError::Conflict` 等） |
| 2 | ARGUMENT_ERROR | clap 解析失败、非法枚举值（profile/severity/export format） |
| 3 | INPUT_ERROR | 输入文件/数据错误（`ApplicationError::Domain`、路径不存在） |
| 4 | CONFIGURATION_ERROR | 配置错误（bootstrap/config） |
| 5 | STORAGE_ERROR | 存储/工件错误（`Storage`、artifact 读写；别名 ARTIFACT） |
| 6 | ANALYSIS_ERROR | 任务失败、引擎/运行时错误、`TimedOut` |
| 7 | RESOURCE_ERROR | `ResourceLimited` |
| 8 | CANCELLED | 任务真正进入 Cancelled 终态（§8.5，非取消请求发出时） |
| 9 | PARTIAL_SUCCESS | 批量任务部分成功（§8.4）；`--require-complete` 下存在 partial 类 |
| 10 | NOT_FOUND | 对象不存在（project/task/result/artifact/diagnostic 查询未命中） |
| 11 | INTEGRITY_ERROR | `Repository` 完整性校验失败 |
| 12 | INTERNAL_ERROR | `Internal`、unwrap 防御失败 |

Application Error → 退出码映射集中在 `error.rs::app_exit_code`，按错误
类别（非消息字符串）选择；CLI 绝不泄漏 Rust 内部错误类型或 errno。

## 6. 对 TECH-014 的登记偏差（修订说明）

以下偏差在契约冻结评审时确认为**实现基线**，已回写 TECH-014 §7.3/§7.4
修订说明，不视为违约：

1. **envelope 形状**：TECH-014 §7.3 示例为 `schema_version: 1`（数字）+
   `success: bool`。实现冻结为 `schema_version: "1"`（字符串）+
   `status ∈ {success, partial, error}` 三态 + 恒定存在的 `error`/`meta`
   键。三态 status 是 §8.4 PARTIAL_SUCCESS 在数据面的必要表达，`success`
   布尔无法区分 partial；`meta.request_id` 提供调用关联。M5 Agent Skill
   （JRX-M5-WF-111）已按此形状发布，故保留。
2. **`inspect --project` 必填**：TECH-014 §4.2 未标必填。项目 id 由
   `ids.project_id()` 生成、无法约定固定 "default"，且 Input 注册强校验
   项目存在，故 inspect 要求显式 `--project` 以保证输入可归属。
3. **导出目标参数命名**：`artifact export` / `diagnostic export` / `report`
   使用 `--output-file`，因全局 `--output` 已被呈现格式占用（§5.1 示例中
   的 `--output` 碰撞）。

## 7. 契约测试与门禁

| 测试 | 内容 |
|---|---|
| CT-001 | 一级命令树封闭集（help 快照） |
| CT-002 | 20 个命令族 `--help` 冒烟均 exit 0 |
| CT-003 | `init → import class → inspect → analyze --profile quick → report` 全链往返（json） |
| CT-004 | jsonl：`version` 单行 envelope；`decompile` 事件流结构（§4 序列契约） |
| CT-005 | 退出码抽查：非法 profile→2、缺输入→3、ghost artifact→10、`--require-complete` partial→9 |
| CT-006 | envelope 键集封闭（schema_version/command/status/data/error/meta） |

回归联动：`agent_skill.rs`、`cli_integration.rs`、`cross_entry_consistency.rs`
断言与 §5 退出码表同步（NotFound=10、Input=3、Partial=9）。

三形态一致性联动（M6-WF-07）：`cross_entry_consistency.rs` 的 CE-005 断言本契约
§4 的事件序列与 Services 侧记录同源，CE-006 逐块解析七个 Skill workflow 文档的
`Executable:`/`Arguments:` 块并真跑二进制，要求无一因参数解析失败退出 2，且文档
驱动的业务结论与直接执行、Application Services 路径完全相等。

## 8. 版本历史

| 版本 | 日期 | 变更 |
|---|---|---|
| v1 | 2026-11-24 | M6-WF-04 首次冻结：新增 init/import/inspect/analyze/report 与 `--output jsonl`；退出码按 §8.2 重排（3=INPUT、4=CONFIG、5=STORAGE、6=ANALYSIS、9=PARTIAL、10=NOT_FOUND、11=INTEGRITY、12=INTERNAL）；envelope 形状保留 M5 基线并登记偏差 |
| v1（WF-07 修订） | 2026-11-24 | M6-WF-07 一致性验收：冻结 `task_completed.success` 的显式状态集合（补上 `CompletedWithWarnings`）；明确 `diagnostic` 事件与 `diagnostic count/list` 同源（终态前 ingest）；明确 `progress.completed` 为成功单元计数；新增 CE-005/CE-006 作为契约回归锁定 |
