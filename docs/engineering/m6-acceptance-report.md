# JRX-M6-ACCEPTANCE-001 — Classveil Product Experience 阶段验收报告

> 迁移顶注（2026-11-28）：本报告记录该里程碑当时的验收事实，其 Desktop 渲染后端为
> egui/eframe；该后端已在后续里程碑整体迁移为 gpui `=0.2.2`（决策见 JRX-TECH-013
> ADR-013，复跑证据见 `m6-crossplatform-checklist.md` §7）。迁移不改变本报告关于状态层、
> 呈现层与集成契约的判定，仅使其中「渲染正确」类结论的后端名称失效。

> 迁移顶注（2026-12-01，JRX-TECH-010 ADR-012）：本报告中以持久层为对象的证据已失效：
> `SqliteTaskEventRepository::list`、`DiagnosticQuery`、`artifact list` 等“先落库再读回”的入口
> 已随持久化代码删除，冷启动不再展示历史任务/结果/产物，项目切换不再持久化 UI 状态。
> CE-003 「不直连 driver」断言仍成立，但被断言的 SQLite driver 已不在依赖树中。CLI 契约冻结、
> 退出码、Skill 工作流与三形态一致性结论不变。

> 规范依据：`JRX-PLAN-001` §10.4 Exit Criteria（六条）、`JRX-TECH-020` §10.6 验收标准（八条）。
> 范围：M6 Product Experience（M6-WF-01 … M6-WF-07）——Desktop 体验完善、CLI 契约冻结、
> Agent Skill 完善、跨平台 UI 验证、三形态一致性验收与对外契约归档。
> 结论证据均来自本轮在 worktree 上的实际构建与测试（基线提交 `2b4854f` + 本次 WF-07 变更），
> 非引用规范推断。Engine（M1–M4）算法与 Application 架构（M5）不在本阶段重复验收。

## 1. 验收范围

M6 交付的是「同一套 Application Services 之上的三种可用水泥形态」：

- **Desktop**：十项 MVP 能力从「可用」到「好用」（项目工作流、导入、Class Explorer、
  源码阅读、任务状态、诊断与质量、导出、Artifact 管理）；
- **CLI**：命令树/参数/退出码/输出 Schema 冻结为 v1 契约并版本化归档；
- **Agent Skill**：七类工作流文档可被 Agent 逐条执行；
- **三形态一致性**：同一输入经 Desktop / CLI / Skill 得到语义一致的结果，且该一致性进入 CI。

不覆盖（属 M7）：三平台打包与签名分发、系统级性能基准体系、真实 LLM Agent 宿主抽检、
桌面像素级端到端人工回归。

## 2. 工作包完成情况

| 工作包 | 名称 | 提交 | 状态 |
|---|---|---|---|
| M6-WF-01 | Desktop 工作流完善 | `a1a8310` | 完成 |
| M6-WF-02 | 源码阅读体验 | `b37d484` | 完成 |
| M6-WF-03 | 诊断与质量报告 UI | `c60fb0f` | 完成 |
| M6-WF-04 | CLI 契约冻结 | `67f4f2d` | 完成 |
| M6-WF-05 | Agent Skill 完善 | `ffee29b` | 完成 |
| M6-WF-06 | 跨平台 UI 验证 | `2b4854f` | 完成 |
| M6-WF-07 | 三形态一致性验收 + 归档 | 本次提交 | 完成 |

M6 实施计划 7/7 全部实现并通过门禁；WF-07 另发现并修复两处 M5 遗留缺陷（见第 6 节）。

## 3. §10.4 Exit Criteria 逐项证据

### 3.1 Desktop 十项 MVP 能力全部可演示且通过 UI 冒烟测试 —— 达成

十项能力（JRX-PLAN-001 §10.2 M6-WF-01 目标列举）与自动化证据一一对应；
`desktop_integration.rs` **28 passed**（DT-001…028）+ `classveil-desktop` lib **61 passed**
（commands / fonts / filedialog / state / outline / highlight / view 单测）：

| MVP 能力 | 实现位置 | 证据 |
|---|---|---|
| 项目创建 | `view.rs::create_project` | DT-003、DT-021 |
| 项目打开 | `state.rs` 项目切换与当前项目持久化 | DT-021 |
| JAR/ZIP 导入 | `runtime.rs` 按后缀探测 `InputSource` | DT-004 |
| Class/目录 导入 | Inputs 页扫描/列表/移除 | DT-022、DT-023 |
| Class Explorer | `view.rs` 结果层级树 | DT-009、DT-010 |
| 类结构/方法/字段浏览 | `outline.rs` 纯词法大纲 | DT-024 |
| 源码查看（高亮/行号/搜索/标记/多标签） | `highlight.rs`、`view.rs`、`state.rs::tabs` | DT-011、DT-012、DT-025、DT-028 |
| 任务状态与取消 | `runtime.rs` worker 提交 + `view::cancel_task` | DT-005、DT-006、DT-007、DT-008、DT-018 |
| 诊断展示（分级过滤 + 定位跳转 + 质量） | `view::present_diagnostics`、质量四桶条 | DT-016、DT-026 |
| 导出与 Artifact 管理 | `view::export_artifact`、Artifacts 页 | DT-014、DT-015、DT-020、DT-028 |

「可演示」的判定同时要求不谎报：进度绝不伪造（DT-006）、Partial 不塌缩为 Failed（DT-010）、
SourceMap 缺失位置不虚构（DT-012）、Artifact 缺失不空白呈现（DT-015）。

### 3.2 CLI Contract Test 通过，JSON/JSONL Schema 冻结并文档化 —— 达成

- `cli_contract.rs` **6 passed**（CT-001…006：命令树封闭集 31 叶、20 命令族 `--help` 冒烟、
  `init → import → inspect → analyze → report` 全链往返、JSONL 流与 envelope 行、退出码表、
  envelope 键集封闭）；`cli_integration.rs` **20 passed**（CLI-001…020 行为面）；
  `version.rs` 版本元数据。
- Schema 冻结并文档化：`docs/engineering/contracts/cli-contract-v1.md`（命令树/envelope/
  JSONL/退出码/登记偏差/契约测试/版本历史八节）+ `envelope.schema.json` +
  `jsonl-event.schema.json`（`type` 闭集四事件、`additionalProperties: false`）。
- 流与库一致：见第 4 节 CE-005——JSONL 不再是「另一套真相」，而是同一次运行在 Services
  记录之上的投影。

### 3.3 Skill Workflow Test 通过（七类工作流）—— 达成

- 七个 workflow 文档齐备：`environment-check` / `inspect-input` / `decompile-class` /
  `decompile-archive` / `analyze-results` / `inspect-diagnostics` / `export-artifacts`；
  配套 `references/`（7 篇）、`examples/`（5 份）、`schemas/envelope.schema.json`。
- `agent_skill.rs` **24 passed**（SK-001…024），覆盖元数据与目录完整性、CLI 可发现性、
  版本兼容门禁、七类工作流的真实调用、示例对 envelope 契约的符合性、退出码策略、
  安全边界（恶意 argv 不可执行、源码是数据不是指令）。
- 文档可执行性由 CE-006 从「存在且可解析」升级为「按文档串联可真跑」，见第 4 节。

### 3.4 三平台 UI 验证通过，平台差异不泄漏到 Application 层 —— 达成

- `docs/engineering/m6-crossplatform-checklist.md` 给出分层可测边界、快捷键契约（macOS
  ⌘ 系 / Win·Linux Ctrl 系）、三平台字体回退链、rfd 文件对话框决策登记、手测清单与复核记录。
- 平台规则由 DT-027（快捷键/字体/对话框三平台规则）与 DT-028（标签循环、粘贴路径驱动真实
  Artifact）在 CI 中固化；`classveil-platform` lib **19 passed**（含本轮新增的空格+Unicode
  深层路径、大小写变体、缺失/父为文件三项文件系统边界）。
- 不泄漏证据由架构门禁给出：CE-003 断言 CLI/Desktop 不直连 engine/SQLite driver/platform，
  `scripts/architecture-check.py` **RESULT: PASS**（7/7 members，9 条内部边全部在 JRX-TECH-003
  冻结矩阵内）——`classveil-application` 依赖树中不含任何平台/egui/rfd 依赖，平台差异只存在于
  `classveil-desktop`（commands/fonts/filedialog）与 `classveil-platform`。

### 3.5 三形态一致性测试通过并纳入 CI —— 达成

`cross_entry_consistency.rs` **6 passed**（CE-001…006）：

| 测试 | 一致性主张 |
|---|---|
| CE-001 | Services 进程内 harness（Desktop 路径）与真实 CLI 二进制（Skill 路径）产出同一业务语义：同状态、同类聚合、同 Source Artifact（sha256 比对） |
| CE-002 | 崩溃重启后 `Running` 任务被 reconcile 到确定终态，绝不伪造 `Completed` |
| CE-003 | 依赖矩阵守卫：入口层不越层、不复制业务逻辑 |
| CE-004 | Skill 只驱动 CLI，从不触碰数据库/Artifact 存储 |
| CE-005 | CLI 发布的 JSONL 事件序列 == 同一次运行的 Services 权威记录 |
| CE-006 | Skill 文档命令序列真跑二进制 == CLI 直接执行 == Application Services 路径 |

CI 覆盖复核（无需新增 job）：`.github/workflows/ci.yml` 的 `quality` Job `Test` 步骤
（`cargo test --workspace --locked`）与 `cross-platform` matrix（ubuntu/windows/macos 三平台
同一命令）均覆盖该测试文件；本轮已实测确认其为一个 workspace 测试目标，非独立脚本。

### 3.6 对外契约（CLI Contract、Skill 接口、Artifact Format）版本化归档 —— 达成

- **CLI Contract**：`docs/engineering/contracts/cli-contract-v1.md`，第 8 节版本历史记 v1
  冻结内容与三项对 TECH-014 的登记偏差；envelope `schema_version: "1"` 由 CT-006/SK-020 锁定。
- **JSONL 事件**：`jsonl-event.schema.json`（闭集判别式 + 每事件必填键集）。
- **Skill 接口**：`skills/classveil-java-analysis/SKILL.md`（front-matter 含 `min_cli_version`）
  + `schemas/envelope.schema.json` + `references/json-output-contract.md` /
  `cli-command-reference.md`，SK-001/002/014/020 断言其与冻结契约同步。
- **Artifact Format**：`references/artifact-reference.md` 固定 `artifact_type`/`format`/
  `content_hash{algorithm,value}` 呈现面与 `storage_ref` 不可触碰规则；导出内容按 hash 校验
  （CE-006 第 6 步、DT-014、SK-013）。

## 4. M6-WF-07 新增证据（CE-005 / CE-006 实测细节）

### CE-005：JSONL 流是同一运行记录的投影

对 `Constants.class` 的一次真实 `--output jsonl` 运行，同时读取进程内 stdout 与 CLI 写下的
数据目录（`SqliteTaskEventRepository::list` / `DiagnosticQuery` / `artifact list`）后断言：

- 每类事件的键集落在 `jsonl-event.schema.json` 的封闭表内（未声明字段即失败），首行
  `task_started`（且唯一、`input` 等于给定路径）、末行 `task_completed`、中间仅
  `progress`/`diagnostic`；任务级事件的 `task_id` 全程一致；
- `progress` 单调不回退且 `completed <= total`，**流末进度 == 运行时存储进度**
  （`completed_units` 语义为成功类数，故 Partial 样本诚实报 0/1，不谎报为 1/1）；
- Services 侧追加式历史合法：`sequence` 为稠密 `1..=n`，首个事件 `TaskCreated`，
  唯一 `TaskStarted`，末位事件 == `event_type_for_status(status)` 且只出现一次；
- **流内 diagnostic 集合 == 库内诊断集合**（无凭空事件、无真实遗漏），且
  `task_completed.status` == 存储状态、`success` 由状态镜像；
- 该次运行确实发布了 `SourceCode` Artifact。

### CE-006：Skill 文档驱动路径与另两形态收敛

从七个 workflow markdown 解析出全部 `Executable:` / `Arguments:` 块（**19 个命令块**，含
`decompile-class.md` 的对齐续行、`decompile-archive.md` 的 `# or` 备选、同一 fence 内多组
Executable/Arguments），然后：

- 断言每条命令的可执行程序恒为 `classveil`（Skill 只能驱动 CLI）；七个文档全部贡献可执行块；
- 按文档顺序真跑：环境检查（`version`/`init`/`doctor`/`config validate`/`config path`）→
  输入检查（`project create` 取 `data.id`、`input inspect` 要求 `data.input.status == Ready`）→
  提交（`decompile class`，取 `data.task.id` / `data.task.status` / `data.result.*`）→
  结果分析（`result inspect` 的 `status`/`summary`/`class_results[]` 字段齐备）→
  诊断解释（`diagnostic count` 六桶、`diagnostic list --severity warning,error` 的 total
  与 count 的 warning+error 相符、`diagnostic show` 的 `category`/`title`/`message`/
  `context`/`location{bytecode_offset,source_span,line}`/`evidence`）→
  Artifact 导出（`artifact list` 只取 Available、`verify` 必须复现 listing 报告的 hash、
  `export` 落盘字节的 sha256 == 声称的 `content_hash`）；
- 文档备选路径互相一致：`decompile jar` 与 `decompile directory`（同一两类）给出相同状态与计数；
  `decompile <class|jar|directory> … --output-dir` 三种输入形态各自成立，且
  `data.exported_count` 等于目录中真实写出的文件数；
- **每一块文档命令均被执行一次且无一因参数解析失败退出 2**（未登记的占位符直接 panic，
  迫使文档与解析器同步演进）；
- 最终把文档驱动得到的业务结论与 `cli_decompile`（直接执行）、`harness_decompile`
  （Application Services / Desktop 路径）三者比对 **完全相等**，含 Source Artifact 的 sha256。

反向验证（确认该测试确实可证伪）：把 `inspect-diagnostics.md` 中 `--severity` 改写为
`--sev` 后重跑，CE-006 立即以
`the documented argv … was rejected by the CLI: error: unexpected argument '--sev' found`
失败；随后已还原文档并复测通过。

## 5. TECH-020 §10.6 八条验收标准对照

| §10.6 标准 | 证据 |
|---|---|
| Desktop 能完成基础项目工作流 | DT-003、DT-021、DT-022 |
| Desktop 能展示反编译源码 | DT-011、DT-024、DT-025、DT-028 |
| Desktop 能查看分析诊断 | DT-016、DT-026 |
| CLI 能独立完成核心工作流 | CT-003、CLI-001…020 |
| JSON/JSONL 输出稳定 | CT-004、CT-006、SK-020、SK-023、CE-005 |
| Skill 能正确调用 CLI | SK-001…024、CE-004、CE-006 |
| 三种形态共享 Application Services | CE-001、DT-001、DT-020、APP-SVC-015、架构门禁 |
| 三种形态结果语义一致 | CE-001、CE-005、CE-006 |

## 6. WF-07 发现并修复的缺陷（M5 遗留）

### DEF-M6-001 引擎诊断未进入 Diagnostics 存储（阻塞三形态一致性）

- **现象**：`decompile --output jsonl` 的流中从不出现 `diagnostic` 事件；
  `diagnostic count --task` 恒返回 `total 0`，而 `result list` 显示该类 diagnostics total 为 1。
  Desktop 诊断页查的是同一个空 store，故「诊断展示」这一 MVP 能力在真实运行下无数据可展示。
- **根因**：`pipeline_engine.rs` 只保留 `diagnostic_count: usize`，丢弃了 Engine
  `RecoveryDiagnostic` 原文；全仓 `DiagnosticRepository::append` 在生产路径无调用点
  （`ingest(` 仅出现在测试）。M5-WF-108 §20 核心验收「完成一次反编译任务后系统能够统一保存
  M1–M4 产生的诊断，按 Task/Class/Method 查询」因此未在真实链路上闭合。
- **修复**（不新增 Engine 能力、不改 Services 边界、不新增依赖）：
  `ports.rs` 增 `PipelineDiagnostic` 与 `PipelineOutcome.diagnostics`；
  `pipeline_engine.rs` 收集 class/method 级 findings 并以 `recovery_diagnostic` 翻译严重度
  （`Hint→Trace`，只升不降，绝不弱化）；`diagnostics.rs` 增 `from_pipeline_diagnostic` +
  `source_for_stage`（`gen/qual→SourceGenerator`，其余→`SourceRecovery`），context 写入
  task/class/method/stage，location 仅在确有值时给出 class/method/bytecode_offset（不虚构偏移）；
  `services.rs` 在**写终态之前** ingest，使「观测到终态即观测到完整诊断」，消除 CLI/Desktop
  查询与落库之间的竞态；`assembly.rs` 将 diagnostics/artifact 应用服务构造上移至 decompile
  服务之前。
- **验证**：`cargo test -p classveil-application --test application_services` →
  **13 passed**（新增 APP-SVC-016 断言 findings 携 context 落库）；真实二进制复跑出现
  `{"code":"CV-RCV-GEN-001","severity":"Info","type":"diagnostic"}`，
  `diagnostic count` → `info 1 / total 1`，`diagnostic list` 显示 `category: SourceGeneration`、
  `context{class_id: Constants, stage_id: gen}`、fingerprint 与 `diag-*` id；CE-005 以「流 == 库」
  硬断言固化，集合为空即失败。

### DEF-M6-002 `task_completed.success` 与退出码自相矛盾

- **现象/根因**：`decompile.rs` 以 `matches!(Completed | Partial)` 计算 JSONL 的 `success`，
  把 `CompletedWithWarnings` 判为 `false`，而该状态的进程退出码是 0——同一结局两种说法。
- **修复**：`output.rs` 新增 `status_success(TaskStatus)`（`Completed` /
  `CompletedWithWarnings` / `Partial` 为真，与 §8.2 的 0/9 成功面一致），`decompile.rs` 改用该
  单点判定；契约文档同步登记（cli-contract-v1.md §4 与 TECH-014 §7.4 修订说明）。
- **验证**：CE-005 断言 `success == true` 且与存储状态一致；CT-004 流结构不回归。

## 7. 全量门禁结果（本轮实测）

| 门禁 | 命令 | 结果 |
|---|---|---|
| 格式 | `cargo fmt --all --check` | CLEAN |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` | CLEAN |
| 测试 | `cargo test --workspace` | **1157 passed / 0 failed**（49 个测试目标全绿，4 项性能门禁按惯例 `--ignored` 单独执行） |
| 架构 | `python3 scripts/architecture-check.py` | PASS（7/7 members，9 edges） |
| 依赖治理 | `cargo deny check licenses bans sources` | bans ok, licenses ok, sources ok |
| 安全审计 | `cargo audit` | 0 error（5 条既有 warning 均在 allow 列表内，属 rfd→zbus 链） |
| 文档构建 | `cargo doc --workspace --no-deps` | 通过（WF-04 起纳入本地惯例门禁） |

本轮**未新增任何依赖**：诊断链路只使用既有 `classveil-application` 依赖与既有 Service API；
CE-006 复用已有 dev-dependency（`zip`、`tempfile`）。M5/M1–M4 全部测试不回归。

## 8. 已知问题与风险

- `environment-check.md` 所述 `data.schema_version` 是**存储迁移级别**（当前 6），与 envelope 顶层
  的契约版本 `"1"` 不同义；本轮已在文档中补注区分，避免 Agent 误判契约版本。
- Desktop 渲染（egui/eframe）在无头 CI 不能出图：本轮自动化覆盖到状态层与呈现层规则，
  像素级三平台人工回归仍按 `m6-crossplatform-checklist.md` 第 6 节手测清单执行（属 M7 发布前动作）。
- Skill 的真实 LLM 宿主抽检：以确定性 CLI 调用等价证明工作流契约（CE-006），宿主端发现效果需
  在支持该 Skill 格式的宿主另行抽检。
- `CompletedWithWarnings` 在真实语料上暂未由任何 Engine 路径产出（恢复诊断目前落 Info/Warning），
  其 `success` 规则由单元测试与文档约束保证，端到端样本待 M7 语料扩充补强。
- Multi-Release JAR、加密 Entry、外部反编译器差分对照仍属后续里程碑边界（M5 报告已登记）。

## 9. 验收结论

**结论：Accepted with Conditions。**

达成依据（全部为实测证据）：

1. §10.4 六条 Exit Criteria 逐条达成，且每条都有可重放的自动化测试或已归档契约文件为证
   （第 3 节）；TECH-020 §10.6 八条标准逐条对应到具体测试编号（第 5 节）。
2. 三形态一致性的证据强度从「最终状态一致」（CE-001）提升到「事件流与权威记录一致」
   （CE-005）与「文档驱动路径与直接执行一致」（CE-006）——即 Skill 文档本身成为可执行契约，
   而不是靠人工信任。
3. WF-07 发现的两处 M5 遗留缺陷均已修复并各自绑定回归断言，修复未扩大架构边界。
4. 全量门禁绿：fmt / clippy `-D warnings` / 1157 tests / 架构矩阵 / deny / audit。

条件（Conditions）：第 8 节所列边界项须在 M7 收口——三平台像素级人工回归、真实 Agent 宿主抽检、
`CompletedWithWarnings` 端到端样本、Multi-Release JAR 与加密 Entry 处理、发布签名与打包。
上述条件不影响 M6 产品体验与三形态一致性的成立，故 M6 判定为 **有条件通过（Accepted with
Conditions）**，具备进入 M7 Release & Stabilization 的准入条件。

## 10. 增补记录（2026-12-02）：Skill 交付面与合并安装包

本节记录 M6 验收结论之后落地的一项能力补齐，不改动第 3–9 节的判定与证据。

### 10.1 CLI 新增 Skill 交付命令

`classveil skill install | list | uninstall`（TECH-015 §16.3/§16.4 要求的交付动作）：

- 一级命令树 6 → 7、叶子命令 12 → 15（契约 §2 的封闭集随之登记，`CT-001` 快照同步）。
- `--agent claude|qoder|kiro|inagent|auto` 对应四套**实测确认**的目录布局，`auto` 展开为
  本机已存在的 agent；未登记的 agent 由 `--dir <SKILLS ROOT>` 可达，`--scope project`
  写项目级目录，多个 `--agent` 依次 fan-out。
- 更新安全靠目标目录里的 `.classveil-install.json` marker：与 marker 摘要不符的文件判定为
  用户内容 → 保留 + exit 1 `CV-CLI-SKL-003`，仅 `--force` 可越过并单独计 `replaced`；
  卸载只删 marker 能证明的文件，无 marker 记 `refused`。
- 三条命令都是 context-free 分派（`commands::is_context_free`），不创建应用数据根。
- 新增错误码 `CV-CLI-SKL-001..004`，已登记到 `engineering/error-codes.md` 与契约 §5。
- 本轮修复的真实缺陷：`SKILL.md` 用 `description: >` 折叠块时，frontmatter 解析被无冒号的
  正文行短路，`skill list` 报 `skill_version: null`；已改为只认顶层键并补回归用例。

回归绑定：`CT-008`（安装/幂等/冲突/force/卸载全往返 + 未映射 agent → exit 2 + 数据根不被创建）、
`SK-001…024`（含 `install-skill.md` 工作流与 `skill-install-example.json` 示例的文档契约）。

Skill 文档由七类工作流扩为八类：新增 `workflows/install-skill.md`（4 个 `Executable:` 块），
`SKILL.md` 能力表加了「把 Skill 放进 agent 目录」一行，`references/cli-command-reference.md`
新增 `## skill` 章节。CE-006 的 `WORKFLOWS` 清单仍是七个**分析类**文档——`install-skill.md`
的命令写真实 agent 目录，不在测试里真跑，改由 `SK-024` 用临时 skills 根逐块执行。

### 10.2 合并安装包（JRX-TECH-018 §6.2.1）

一次发布只出一个安装包，CLI + Desktop + Skill 同包（Windows Installer 按组件引用计数文件，
两个产品投同一个 `classveil.exe` 会在卸载后留下半套）。实测结果：

| 项 | 实测值 |
|---|---|
| 制品 | `dist/classveil-windows-x64.msi`，6 602 752 字节，`SHA256 7eec32d275bc47cbe317da11c6d8fb54c7ab78dacdb1074d5fc9e209f31d650e`（clippy 修复后由 `python scripts/package.py --installer msi` 重新构建并复验的同号制品） |
| 包内容 | 29 个暂存文件：`bin/classveil.exe`、`bin/classveil-desktop.exe`、`LICENSE`/`NOTICE`/`README.md`/`VERSION`、`skills/classveil-java-analysis/**` 23 个载荷文件 |
| 解包验证 | `msiexec /a` admin 抽取后两个程序均可执行 `--version-json`，抽取目录布局与包内 File/Directory 表一致 |
| 交付验证 | 从抽取出的安装树直接跑 `classveil skill list`（载荷因 `bin` 与 `skills` 同级而被自动定位）→ `skill install --dir <抽取内临时 skills 根>` 写入 23 个文件 → `skill uninstall` 报 `removed` 并清空该目录 |
| deb 侧 | 合并布局 `/usr/bin/{classveil,classveil-desktop}` + `/usr/share/classveil/skills/classveil-java-analysis/**`（23 文件）+ `/usr/share/doc/classveil` + `.desktop`；本轮以标准库写入器 + 解析回读校验成员清单与 md5sums 一致，定位规则（`$prefix/share/classveil/skills`）与 CLI 侧一致 |

`installer` 字段在 Release Manifest 的三个组件行（`classveil-cli`/`classveil-desktop`/`classveil`）
记录同一份合并包状态，包自身的 `carries` 列出所载组件。

### 10.3 未验证项

- PATH 写入与撤销、真实安装/卸载/升级路径只在系统装机上发生，admin 抽取不覆盖；需要人工装机核验。
- 合并包是新的产品标识，不会自动升级此前按组件发布的 `classveil-desktop` MSI，需先卸载旧产品
  （已写入 manifest note 与 README）。
- `.dmg` / `.AppImage` 仍无本仓库可用工具链，记 `pending`；deb 需要 Linux 主机（或交叉构建的二进制）
  才能产出正式制品。
- MSI 字节不可复现（Windows Installer 每库随机 revision GUID），归档与 deb 仍可复现。

### 10.4 门禁复跑（Windows x64 宿主）

| 门禁 | 结果 |
|---|---|
| `cargo fmt --all -- --check` | 0（先跑 `cargo fmt --all` 归位 skill.rs / cli_contract.rs 的排版） |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 0 error；唯一命中是 `prefixes_of` 的 `collapsible_if`，改为 let-chain 后复检干净 |
| `python scripts/architecture-check.py` | `RESULT: PASS`（members 7/7、internal edges 9 全 ok） |
| `cargo test --workspace --locked --no-fail-fast` | 1398 passed / 6 failed；改动面 5 个 target 全绿（CLI bin 单测 32、`agent_skill` 24、`cli_contract` 8、`cli_integration` 20、`cross_entry_consistency` 6），6 条失败全部落在**本次未改动的文件**上：5 条为 `m6-crossplatform-checklist.md` 顶注已登记的 Windows POSIX 绝对路径判定，1 条为 `st_006` 时序抖动（隔离复跑 3 次 = 失败/通过/失败）。逐条取证见该清单 §7 同日行 |
| `cargo test --workspace --doc --locked` | 0 |
| `python scripts/package.py --installer msi` | rc 0：release 重建 → 4 制品 + SHA256SUMS + manifest → WiX candle/light → `msiexec /a` 抽取 → 从安装树跑 skill install/uninstall 往返（23 文件写入并全部删除） |
| `cargo deny` / `cargo audit` | 本机未装 `cargo-deny`，报 `no such command`，记为 tool missing 而非通过；上一轮在 macOS 宿主跑过（`m6-crossplatform-checklist.md` §7） |

`--gates` 未使用：它把 `cargo test --workspace` 算作总体验收 gate，一失败就终止发布流程，
而本机那 5 条已声明的 Windows 既存失败必然触发它。等价门禁因此逐项手工复跑并如实记录，
`release-manifest.json` 的 `quality_gates` 留空（不写未经该路径验证的结论）。

