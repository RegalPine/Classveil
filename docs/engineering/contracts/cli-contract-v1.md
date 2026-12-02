# Classveil CLI 契约 v1（M6-WF-04 冻结）

- 编号：CV-CONTRACT-CLI-V1
- 冻结基线：JRX-TECH-014《命令行应用架构规范》§4/§5/§7/§8
- 冻结测试：`apps/classveil-cli/tests/cli_contract.rs`（CT-001..CT-007）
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

## 2. 命令树（封闭集，15 个叶子命令）

CT-001 断言 `--help` 输出恰好覆盖下列一级命令（`version`、`doctor`、
`inspect`、`decompile`、`analyze`、`config`、`skill` + clap 自带的 `help`），并且 9 个
已退役命令族（`init`/`project`/`import`/`input`/`task`/`result`/`artifact`/
`diagnostic`/`report`）仍被解析器拒绝（exit 2，而非被 help 兜底吞掉）；
CT-002 对每个命令族做 `--help` 冒烟（exit 0、含 `Usage`、且不创建数据根）。
envelope `command` 字段使用表中点号标签（稳定，不随文案变化）。

| 命令 | envelope 标签 | 位置参数 | 专属参数 |
|---|---|---|---|
| `version` | `version` | — | — |
| `doctor` | `doctor` | — | — |
| `inspect <PATH>` | `inspect` | PATH | — |
| `decompile class\|jar\|directory <PATH> …` | `decompile.class` 等 | PATH | `-o/--output-dir DIR`；`--target-version N`；`--quality-report BOOL`（默认 true）；`--require-complete`；`--timeout S`（默认 300） |
| `analyze class\|jar\|directory <PATH> …` | `analyze.class` 等 | PATH | `--profile quick\|standard\|deep`（默认 standard，封闭枚举）；`--timeout S`（默认 300）；**无** `-o`：analyze 报告结果，不交付文件 |
| `config show` / `config validate` / `config path` | `config.show` 等 | — | — |
| `skill install` / `skill list` / `skill uninstall` | `skill.install` 等 | — | 共用：`-a/--agent claude\|qoder\|kiro\|inagent\|auto`（可重复，封闭枚举，默认 auto）。install/uninstall 另有 `--scope user\|project`（默认 user）、`--dir <SKILLS ROOT>`。install 另有 `--source <DIR>`、`--force`、`--dry-run`；list 只接受 `--agent` |

`skill` 族是 v1 冻结后的**加法变更**（JRX-TECH-015 §16.3/§16.4 的交付要求）：它不改动
任何既有命令的参数、标签或退出码语义，只把一级命令集合从 6 个扩到 7 个，CT-001 的
`COMMANDS` 常量随之登记。参数细节以
`skills/classveil-java-analysis/references/cli-command-reference.md` 的 `## skill`
章节为准。

### 2.1 一次性命令与存储命令的分界（精简修订）

`inspect` / `decompile` / `analyze` 是**一次性命令**：经
`ApplicationBootstrap::build_oneshot` 装配，不打开也不创建 SQLite，不注册
project/input/task，运行结束后数据根里不留任何对象（CT-007 逐命令断言
一次性命令面不留库、不留 artifact）。`version` / `doctor` / `config` 的
职责是描述持久化环境，走完整 `build`，首次调用按需完成 first-run 初始化；
`classveil init` 已删除，重跑 `doctor` 就是它宣称的幂等再确认。
`main` 依据 `commands::is_context_free()` / `commands::needs_services()` 三条路径路由，
任一 dispatch 收到越界命令时报 `CV-APP-OPS-001`，绝不静默降级。

`version` 与 `skill` 族是**无上下文命令**：在装配根建立之前分派
（`commands::dispatch_context_free`），因此既不解析应用路径也不创建数据根——
`skill` 只在用户点名的两个目录之间搬文件，让它顺带建一个 `~/.classveil` 是没有
资格的副作用（TECH-014 §4.7 轻量分派）。CT-002 的 `--help` 冒烟与 SK 系列用例都用
“事先不存在的 `--home`”断言这一点。

推论：一次性命令**没有**后续查询面。没有 `task show` 可轮询、没有
`result inspect` 可回读、没有 `artifact list/export` 可取文件，`run_id` 也就
不是查询键。命令的全部答案在这一个 envelope（§3）里，`-o/--output-dir`
是唯一的文件交付方式，写完即结束。

### 2.2 analyze profile 语义（TECH-014 §4.6）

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

`status` 描述**命令**结果类别。一次性反编译命令下它与恢复完整度同源：
`data.status == "Partial"` 时信封 `status` 恒为 `"partial"`（§5 的 No False
Pass），`--require-complete` 只决定这个诚实答案是否再付出 9 号退出码，
不改变任何数据。`version` / `doctor` / `config` 的 `status` 仍只表示命令
本身是否办成。

`decompile *` / `analyze *` 的 `data` 载荷键集封闭：

```
run_id           : "run-…"，仅用于关联本次流式事件与诊断，不是后续查询键
input / kind     : 给定路径原样回显；kind ∈ class | archive | directory（取自输入形状）
status           : Completed | CompletedWithWarnings | Partial | Failed | Cancelled | ResourceLimited
                   （unit 级只会出现前四者；Unsupported/Approximate 折叠进 Partial）
classes          : { total, completed, partial, failed }，按 class 的恢复保真度
units[]          : { file, package, status, lines }，每个生成文件一条，完整无分页
                   package 为默认包时为 ""
exported_dir     : -o 给出的绝对目标目录；未给 -o 时 null
exported_count   : 实际写入的文件数；未给 -o 时 null
export_skipped[] : 每一条被拒绝写入的源（撞名/非法名/不可读写）；未给 -o 时 null
diagnostics[]    : { code, severity, message, class_id, method_id, stage, bytecode_offset }
```

`inspect <PATH>` 的 `data` 载荷：`input`（路径原样）、
`source_hash { algorithm, value } | null`（目录无单一内容哈希，故为 null）、
`total_entries` / `class_entries` / `rejected_entries`（**全量**计数）、
`entries[]`（至多 25 条，`{ binary_name, size, status, locator }`）、
`listed`（实际展示条数）、`warnings[] { code, message }`。列表有界、计数
全量，长清单不会被静默截断其总数。

### 3.1 导出目录布局

`-o DIR` 按每个恢复文件**自己声明**的 package 建目录树（`source_export`）：
`package com.example;` 的 `Greeter.java` 落到 `DIR/com/example/Greeter.java`，
默认包文件落在根。目录按需创建，写入者永不覆盖已存在的文件——冲突作为
`export_skipped` 条目报告，而不是静默重写。

机器可读输出确定性遵循 §7.6：字段名、枚举值固定，时间为 UTC ISO 8601，
不依赖终端语言环境。

## 4. JSONL 事件流（`--output jsonl`，长任务命令）

`decompile *` 与 `analyze *` 在 `--output jsonl` 下进入流式模式：stdout 只
输出独立合法 JSON 对象行，事件 `type` 为**闭集**（TECH-014 §7.4，冻结于
`jsonl-event.schema.json`）：

| 事件 | 字段 | 时机 |
|---|---|---|
| `task_started` | `task_id`, `input` | 一次性运行开始；`task_id` 即该次运行的 `run_id` |
| `progress` | `task_id`, `stage?`, `completed?`, `total?` | 保留在闭集中，但一次性运行**不发布**（见下） |
| `diagnostic` | `code`, `severity`, `message` | 终态事件之前逐条发出；与 `data.diagnostics` **同源**（同一次运行的引擎发现） |
| `task_completed` | `task_id`, `status`, `success` | 终态；`success` = `status ∈ {Completed, CompletedWithWarnings, Partial}`，镜像运行状态而非进程退出码 |

流式模式序列契约（CT-004 断言）：首行 `task_started`，尾行
`task_completed`，中间仅允许 `diagnostic`；流式命令**不再**追加
最终 envelope（事件行已携带结局）。失败时命令以 `task_completed`
后跟单行 error envelope 结束，退出码 6。非流式命令的 jsonl 输出即单行
envelope。进度人话与日志一律 stderr（§7.2、§16.3）。

一次性运行不进 Task Runtime，pipeline 结束前没有任何中间态可报，因此
不发布 `progress`：能拿到的只有估算值，而估算值违反 §7.6 的确定性承诺。
M6-WF-07 确立的两项同源约束仍然成立，只是对照面从“同一个库”改为
“同一输入的一次进程内 Application Services 运行”：其一，运行报出的
终态与发现必须与 Services 侧记录逐项相等；其二，流内 `diagnostic`
行与信封 `data.diagnostics` 同源、无多余无遗漏。两项均由
`cross_entry_consistency.rs` CE-005 锁定。

## 5. 退出码（TECH-014 §8.2，冻结）

| 退出码 | 名称 | 触发 |
|---:|---|---|
| 0 | SUCCESS | 成功 |
| 1 | GENERAL_ERROR | 通用错误、冲突（`ApplicationError::Conflict` 等）；`CV-CLI-SKL-003` |
| 2 | ARGUMENT_ERROR | clap 解析失败、非法枚举值（`--profile`、`--quality-report` 的 BOOL、`--agent`）、已退役命令；`CV-CLI-SKL-004` |
| 3 | INPUT_ERROR | 输入文件/数据错误（`ApplicationError::Domain`、路径不存在）；`CV-CLI-SKL-001` |
| 4 | CONFIGURATION_ERROR | 配置错误（bootstrap/config） |
| 5 | STORAGE_ERROR | 存储/工件错误（`Storage`）；分析类一次性运行不碰存储，只有 `doctor`/`config` 与 `skill` 的目录/marker 写入（`CV-CLI-SKL-002`）可能触发 |
| 6 | ANALYSIS_ERROR | 运行失败、引擎错误、`TimedOut`（超时前已写出的文件仍会在错误消息里报告） |
| 7 | RESOURCE_ERROR | `ResourceLimited` |
| 8 | CANCELLED | 运行真正进入 Cancelled 终态（§8.5，非取消请求发出时） |
| 9 | PARTIAL_SUCCESS | `--require-complete` 且存在 partial 类（§8.4）；信封照常返回真实 `data` |
| 10 | NOT_FOUND | 对象不存在；一次性命令面无 id 查询，仅保留给存储型命令与后续加法变更 |
| 11 | INTEGRITY_ERROR | `Repository` 完整性校验失败 |
| 12 | INTERNAL_ERROR | `Internal`、unwrap 防御失败 |

Application Error → 退出码映射集中在 `error.rs::app_exit_code`，按错误
类别（非消息字符串）选择；CLI 绝不泄漏 Rust 内部错误类型或 errno。

`CV-CLI-SKL-001..004` 是 `skill` 族的本地编码，由 `commands::skill` 直接构造
`CliError`，不经过 `ApplicationError`（该命令没有可映射的装配根）；失败信封 `data` 为
`null`，逐项含义见 `docs/engineering/error-codes.md` 的 Presentation 一节。

## 6. 对 TECH-014 的登记偏差（修订说明）

以下偏差在契约冻结评审时确认为**实现基线**，已回写 TECH-014 §7.3/§7.4
修订说明，不视为违约：

1. **envelope 形状**：TECH-014 §7.3 示例为 `schema_version: 1`（数字）+
   `success: bool`。实现冻结为 `schema_version: "1"`（字符串）+
   `status ∈ {success, partial, error}` 三态 + 恒定存在的 `error`/`meta`
   键。三态 status 是 §8.4 PARTIAL_SUCCESS 在数据面的必要表达，`success`
   布尔无法区分 partial；`meta.request_id` 提供调用关联。M5 Agent Skill
   （JRX-M5-WF-111）已按此形状发布，故保留。
2. **导出目标参数命名**：全局 `--output` 已被呈现格式占用（TECH-014 §5.1
   示例中的碰撞），故交付文件的目标目录用 `-o/--output-dir DIR`。它始
   终是**目录**而不是文件：写入器在目录内建 package 树（§3.1）。
3. **`--quality-report` 是取值选项**：实现为 `BOOL`（默认 true，可接
   `false`，非法值 exit 2）而非仅存在性开关。开关只能表达“开”，一个
   永远为真的选项是装饰性的，契约会写的 `BOOL` 只有在解析器层真实
   接值才算落实（`cli.rs` 的单测钉住四种形态）。

### 6.1 一次性命令面对 TECH-014 的有意缩减

TECH-014 §4.4/§4.5/§4.7/§4.8 设计的 project / input / task / result / artifact /
diagnostic 管理命令，连同 `init` 与 `report`，在发布形态中**不提供**：反编译
工具的答案全在本次运行里，把已恢复的 Java 先存进 SQLite 再“取”出来，是用
“任务系统”的外壳包裹一个本应直接交付结果的工具。因此：

- 无 `--project`；输入路径就是命令的全部上下文（残留 `--project` 得 exit 2）；
- 无 `import`/`input validate`：`inspect` 直接对路径给出结构与安全信息；
- 诊断不再入库，而是随信封 `data.diagnostics` 一次性返回，无 `--severity`/
  `--limit` 可筛（集合已完整，在 JSON 里选即可）；
- 文件交付唯一靠 `-o`，不存在 `artifact export` 能从存储里取东西。

这条缩减由 `cross_entry_consistency.rs` CE-001/CE-006 钉住：它同时跑桌面同
一条 Application Services 路径（会落库）与 CLI 一次性路径（不落库），并证明
两者的业务结论与导出内容哈希逐项相等——缩减只删了持久化的外壳，没删语义。

## 7. 契约测试与门禁

| 测试 | 内容 |
|---|---|
| CT-001 | 一级命令树封闭集（help 快照）+ 9 个已退役命令族仍 exit 2 |
| CT-002 | 16 个命令族 `--help` 冒烟均 exit 0，且 `--help` 不创建数据根 |
| CT-003 | `inspect <PATH> → decompile class <PATH> -o DIR` 无项目全链往返（json）：标签、计数、`exported_count`、package 树均文档一致 |
| CT-004 | jsonl：`version` 单行 envelope；`decompile` 事件流结构（§4 序列契约，中间仅 `diagnostic`） |
| CT-005 | 退出码抽查：非法 profile→2、缺输入→3、残留 `--project`→2、`--require-complete` partial→9 |
| CT-006 | envelope 键集封闭（schema_version/command/status/data/error/meta） |
| CT-007 | 一次性命令面不写库：`inspect`/`decompile -o`/`analyze` 跑完后数据根仍然为空，而导出确实发生了 |
| CT-008 | `skill install/list/uninstall` 全往返：`--dry-run` 零写入、marker 落盘、重跑 `unchanged`、用户编辑→exit 1 `CV-CLI-SKL-003` 且文件原样保留、`--force` 单独计入 `replaced`、`list` 报告全部 4 个映射 agent、卸载 `removed` 且不留目录、未映射的 `--agent cursor`→exit 2，全程不创建数据根 |

回归联动：`agent_skill.rs`、`cli_integration.rs`、`cross_entry_consistency.rs`
断言与 §5 退出码表同步（Input=3、Analysis=6、Partial=9），并在每个一次性
命令测试里附 `assert_no_store` 同类守卫。

三形态一致性联动（M6-WF-07）：`cross_entry_consistency.rs` 的 CE-005 断言本契约
§4 的事件序列与同输入的 Services 侧记录同源，CE-006 逐块解析七个**分析类** Skill workflow
文档（`WORKFLOWS` 常量）的 `Executable:`/`Arguments:` 块并真跑二进制，要求无一因参数解析失败退出 2，
文档驱动的业务结论与直接执行、Application Services 路径完全相等，并且一次性
那半文档块在一个全新数据根上跑完后根内不留任何文件。

第八个 workflow 文档 `install-skill.md` 不在 CE-006 执行清单里：它的命令写的是 agent 目录，
不能在别人的 `~/.claude` 上真跑。它由 `SK-024` 覆盖——占位符解析到临时 skills 根与真实
载荷目录后逐块执行，断言没有任何一条因“命令或参数不存在”退出 2。

豁免是**显式登记**而非目录扫描的副作用：`documented_commands()` 通读 `workflows/` 下全部
markdown，把文件名列在 `WORKFLOWS`（执行）与 `NOT_CE006_EXECUTABLES`（声明跳过）之外的
带块文档一律判失败，然后只把 `WORKFLOWS` 的块交给 CE-006。因此新增一份可执行 workflow
文档时，要么它被真跑，要么作者必须写下跳过它的理由——不存在“放进目录就没人管”的第三态。

## 8. 版本历史

| 版本 | 日期 | 变更 |
|---|---|---|
| v1 | 2026-11-24 | M6-WF-04 首次冻结：新增 init/import/inspect/analyze/report 与 `--output jsonl`；退出码按 §8.2 重排（3=INPUT、4=CONFIG、5=STORAGE、6=ANALYSIS、9=PARTIAL、10=NOT_FOUND、11=INTEGRITY、12=INTERNAL）；envelope 形状保留 M5 基线并登记偏差 |
| v1（WF-07 修订） | 2026-11-24 | M6-WF-07 一致性验收：冻结 `task_completed.success` 的显式状态集合（补上 `CompletedWithWarnings`）；明确 `diagnostic` 事件与 `diagnostic count/list` 同源（终态前 ingest）；明确 `progress.completed` 为成功单元计数；新增 CE-005/CE-006 作为契约回归锁定 |
| v1（一次性命令面修订） | 2026-11-28 | 命令面从 31 个叶子命令精简为 12 个（§6.1）：删除 `init`/`project`/`import`/`input`/`task`/`result`/`artifact`/`diagnostic`/`report` 全族与所有 `--project`；新增 §2.1/§3.1/§6.1 与 CT-007。保留命令的位置参数、envelope 键集与退出码数值不变，故 `schema_version` 仍为 `"1"`：该 rc 二进制无外部调用方，而被删管理面“不得静默长回来”由 `RETIRED` 快照 + exit 2 断言升级为契约本身 |
| v1（Skill 交付面加法） | 2026-12-02 | 新增 `skill install/list/uninstall` 三个叶子命令（12→15），envelope 标签 `skill.*`；§2.1 明确它们与 `version` 同为无上下文命令；§5 登记 `CV-CLI-SKL-001..004` 的退出码归属并修正 exit 5 的“只有 doctor/config”旧表述；新增 CT-008。既有命令的参数、标签、退出码数值与 envelope 键集逐项不变，`schema_version` 仍为 `"1"` |
