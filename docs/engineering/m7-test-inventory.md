# Classveil M7 测试资产清单

文档编号：M7-TEST-INVENTORY-001
关联规范：JRX-TECH-017《测试架构规范》§18/§20/§21/§25、JRX-PLAN-001 §11.2（WF-01）、JRX-TECH-020 §11
工作包：M7-WF-01 全量测试收口
测量基线：提交 `803d6d6`（M6-WF-07 之后的 M7 首个提交），工具链 1.99.1 / aarch64-apple-darwin

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：本清单的登记数以基线提交为准，不代表当前仓。其中
> 与持久化相关的条目已失效：`classveil-infrastructure` 一行的 SQLite 持久化/迁移用例与
> ST-007/ST-008，`database_migration.rs` 等测试文件，以及 BOOT-005/006、CE-002 旧版——对应实现
> 与用例已删除。`rusqlite` / `libsqlite3-sys` / `tracing-appender` 已退出依赖树，因此依赖层面的
> 登记也已过期。其余条目仍描述基线当时的事实。

> 顶注（2026-12-02，JRX-TECH-013 §5.5.2）：`DT-xxx` 序列已延伸到 **DT-035**（DT-029…DT-033 为
> M6 单屏化与打包轮次所加，未回填本清单，故 §3 的 desktop 计数与 §5 的 `DT-xxx` 行均为基线快照）。
> DT-034/DT-035 证明的是「双击单个 `.class` 展开成它声明的包树」与「默认包仍只一个文件并报出
> 原因」，配套单元用例在 `classveil-application/src/pipeline_engine.rs`（5）、
> `classveil-desktop/src/runtime.rs`（3）、`classveil-desktop/src/app.rs`（5，定位与回退）。

---

## 1. 目的

M6 结束时测试资产分散在 45 个测试二进制、7 份语料目录与 22 个 fuzz target 中，但没有一份
"谁测什么、在哪一级跑、还缺什么" 的总账。M7 的发布门禁要求可复核的证据链，因此本清单先做一次
完整盘点，再按 JRX-TECH-017 §21.2 做一次性覆盖率测量，缺口在 §7 逐条列明并落到后续工作包。

本清单只做事实登记，不重复各里程碑验收报告的结论；测试语义以对应规范为准。

---

## 2. 执行入口

| 层级 | 命令 | 说明 |
|---|---|---|
| 本地总门禁 | `bash scripts/check.sh` | fmt / clippy `-D warnings` / check / test / doc test / doc build / architecture-check |
| 单元 + 集成 | `cargo test --workspace` | 一次运行全部 47 个测试二进制（含 `#[ignore]` 之外的全部） |
| 性能基线 | `cargo test --workspace --release -- --ignored` | 5 个 `#[ignore]` 基线用例，仅 release 有意义 |
| 阶段级基线 | `bash scripts/test/perf-report.sh` | `stage_timing` 探针逐 23 个 Stage × 四档 + CLI 端到端时序，结果见 `m7-performance-baseline.md` |
| 覆盖率 | `bash scripts/test/coverage.sh` | cargo-llvm-cov 插桩跑一次，按 §21.2 模块聚合，见 §8 |
| Fuzz | `bash scripts/test/fuzz.sh` | 22 个 cargo-fuzz target，`FUZZ_BUDGET` 控制每个目标秒数（默认 120）；M7 全量结果见 `m7-fuzz-report.md` |
| 差分 | `bash scripts/test/differential-{javap,verify,analysis}.sh` | javac/javap 对照（M1…M4 建立） |
| 语料生成 | `bash scripts/test/build-corpus.sh`、`scripts/test/gen-*.py` | 语料与合成样本可再生 |
| 依赖治理 | `cargo deny check`、`cargo audit` | CI `dependency` Job |

CI 阶段映射（`.github/workflows/ci.yml`）：`quality`（含 test）、`msrv`、`dependency`、
`architecture`、`cross-platform`（macOS/Windows/Linux 矩阵）、`fuzz-smoke`、
`performance`（nightly）。对应 JRX-TECH-017 §20.2 的 Fast/Standard/Extended/Security/Nightly
五级；**Nightly 性能级已在 M7-WF-02 补齐**（`performance` Job，仅 `schedule`/`workflow_dispatch`
触发，不阻断 PR），Release 级在 WF-04…WF-09 中补齐，见 §7。

---

## 3. 按 crate 的测试清单

| Crate | 单元（`src`） | 集成（`tests`） | 集成文件 | 主要覆盖维度（§18.2） |
|---|---:|---:|---:|---|
| `classveil-domain` | 2 | 0 | — | 领域模型不变量（薄层，语义主要由上层测试承载） |
| `classveil-engine` | 689 | 69（+4 ignored） | 19 | 解析、语义、IR/CFG、数据流、类型、恢复、AST、生成、黄金语料、语义模型、属性、变异 |
| `classveil-application` | 101 | 22（+1 ignored） | 2 | 应用服务、输入管理、任务/结果/产物/诊断、流水线、稳定性 ST-002…ST-012a |
| `classveil-infrastructure` | 35 | 104 | 11 | SQLite 持久化、迁移、Artifact 存储、bootstrap、关闭、取消、稳定性 ST-001/007/008/012 |
| `classveil-platform` | 19 | 0 | — | 平台抽象、路径、进程/资源边界 |
| `classveil-cli`（apps） | 5 | 59 | 5 | CLI 契约（CT）、三形态一致性（CE）、Skill（SK）、端到端（CLI）、version（§3.4 八项）、退出码映射 |
| `classveil-desktop`（apps） | 61 | 31 | 2 | 桌面状态机与视图（DT）、端到端、version（§3.4 八项） |
| **合计** | **912** | **285** | **39** | — |

`cargo test --workspace` 实测：**1197 passed / 0 failed / 5 ignored**（不含 doc 测试）。

engine 集成测试文件（19）：`analysis_corpus`、`analysis_golden`、`analysis_perf`、
`analysis_properties`、`corpus`、`golden`、`m3_contract`、`m4_contract`、`m5_contract`、
`mutation`、`recovery_corpus`、`recovery_fuzz`、`recovery_perf`、`semantic_corpus`、
`semantic_golden`、`semantic_model`、`semantic_perf`、`semantic_properties`、`perf_baseline`。

infrastructure 集成测试文件（11）：`artifact_tests`（ART-xxx）、`bootstrap`、
`bootstrap_tests`（BOOT-xxx）、`database_migration`（迁移链 v1…v5 → v6）、
`diagnostics_tests`（DIA-xxx）、`input_tests`（14）、`stability`（ST-xxx）、
`pipeline_tests`（PIPE-xxx）、`result_tests`（RES-xxx）、`shutdown_tests`（关闭/取消）、
`task_tests`（TASK-xxx）。

application 集成测试文件（2）：`application_services`（APP-xxx）、`stability`（ST-xxx）。
稳定性序列跨两个 crate：`JRX-TECH-003` 不允许 application 依赖 infrastructure，而
ST-001/007/008/012 需要真实 ZIP 读取器、SQLite 句柄与磁盘 Artifact 存储，因此这四个
用例落在 `crates/classveil-infrastructure/tests/stability.rs`，其余八个留在
`crates/classveil-application/tests/stability.rs`，共用同一 ST-xxx 序列号。

apps 集成测试文件（7）：`agent_skill`（SK-001…024）、`cli_contract`（CT-001…008）、
`cli_integration`（20 条端到端）、`cross_entry_consistency`（CE-001…006）、
`desktop_integration`（DT-xxx，28 条）、两个 `version`（各 3 例，含 JRX-TECH-018 §3.4
八项版本标识在两个二进制上的对称断言）。

---

## 4. 语料与夹具资产

| 资产 | 路径 | 数量 | 用途 |
|---|---|---:|---|
| Class 语料清单 | `tests/corpus/manifest.json` | 119 条 | 期望值驱动的解析/语义语料 |
| Java 8 真实 class | `tests/corpus/java8/` | 22 | javac 1.8 产物，含 StackMapTable |
| Java 8 无调试信息 | `tests/corpus/java8-nodebug/` | 1 | 无 LocalVariableTable 路径 |
| M2 语义语料 | `tests/corpus/m2/` | 28 | 操作数栈/帧/验证类型 |
| M3 分析语料 | `tests/corpus/m3/` | 28 | CFG/SSA/数据流/类型推断 |
| 畸形样本 | `tests/corpus/malformed/` | 78 | 截断、越界、非法常量池、伪造属性 |
| 回归样本 | `tests/corpus/regression/` | 3 | 历史缺陷固化 |
| 稳定性样本 | `tests/corpus/stability/` | 2 | `DeepNested.class`（24 层嵌套）、`HugeMethod.class`（4 × ≈ 48 004 指令，逼近 65 535 字节方法上限），由 `scripts/test/gen-stability-fixtures.py` 用 javac 生成 |
| 合成样本 | `tests/corpus/synthetic/` | 17 | 生成器产出的边界形状 |
| 黄金对照 | `tests/golden/classfile/` | 46 | 结构级 JSON 快照 |
| 黄金对照 | `tests/golden/analysis/` | 10 | CFG/SSA/数据流快照 |
| 黄金对照 | `tests/golden/semantic/` | 9 | 帧状态与验证类型快照 |
| 黄金对照 | `tests/golden/recovery/` | 1 | 源码级快照（Thin，见 §7） |
| Java 源夹具 | `tests/fixtures/java-src/` | 33 个 `.java` | javac 编译后驱动语料构建（含 `m7/DeepNested.java`） |
| Fuzz target | `fuzz/targets/` | 22 | M1（4）、M2（6）、M3（12，含 `orchestrator`）；M4 无 libFuzzer target（见 GAP-14） |
| Fuzz 语料 | `fuzz/corpus/` | 按 target 分目录 | 由 `scripts/test/fuzz.sh` 幂等播种 |
| 阶段计时探针 | `crates/classveil-engine/examples/stage_timing.rs` | 23 stage | JRX-TECH-017 §18.4 阶段级基线载体；不属交付，不被产品 target 引用 |

---

## 5. 契约标识索引

| ID 前缀 | 位置 | 契约来源 |
|---|---|---|
| `CT-001…008` | `apps/classveil-cli/tests/cli_contract.rs` | CLI Contract v1（命令树、退出码、envelope、JSONL、Skill 交付面） |
| `CE-001…006` | `apps/classveil-cli/tests/cross_entry_consistency.rs` | M6 三形态一致性（CLI/Desktop/Skill） |
| `SK-001…024` | `apps/classveil-cli/tests/agent_skill.rs` | JRX-TECH-015 Agent Skill 集成 |
| `DT-xxx` | `apps/classveil-desktop/tests/desktop_integration.rs` | JRX-TECH-013 桌面架构 |
| `CLI-xxx` | `apps/classveil-cli/tests/cli_integration.rs` | JRX-TECH-014 命令行架构 |
| `APP-xxx` | `crates/classveil-application/tests/application_services.rs` | JRX-TECH-006 应用服务 |
| `ST-001…ST-012b` | `crates/classveil-{application,infrastructure}/tests/stability.rs` | JRX-TECH-017 §18、JRX-TECH-020 §11.3（M7 WF-705 十二项必验场景） |
| `BOOT/TASK/RES/ART/DIA/PIPE` | `crates/classveil-infrastructure/tests/*` | JRX-TECH-007/008/010/011/012/016 |
| `M3/M4/M5 CONTRACT` | `crates/classveil-engine/tests/m{3,4,5}_contract.rs` | 里程碑间引擎输出契约 |
| `§14.1/§14.3/§14.4/§14.5/§14.6/§12/§9/§8.3/§6.1/§5.2/§5.4`（51 例） | `crates/classveil-engine/tests/semantic_model.rs::each_integrity_rule_detects_its_own_violation` | JRX-M4-002 §14/§15（AC-010 逐规则），用例名就是它证明的规范条款 |

---

## 6. `#[ignore]` 性能基线

| 测试 | 位置 | 触发方式 |
|---|---|---|
| `performance_baseline` | `crates/classveil-engine/tests/perf_baseline.rs` | `cargo test --release -p classveil-engine -- --ignored` |
| `analysis_performance_baseline` | `crates/classveil-engine/tests/analysis_perf.rs` | 同上 |
| `semantic_performance_baseline` | `crates/classveil-engine/tests/semantic_perf.rs` | 同上 |
| `recovery_latency_within_ceiling` | `crates/classveil-engine/tests/recovery_perf.rs` | 同上 |
| `st_003_oversized_method_converges` | `crates/classveil-application/tests/stability.rs` | 同上（nightly `performance` Job） |

四个 engine 基线覆盖 JRX-TECH-017 §18.4 "每个核心 Stage 独立基线" 的要求；
M7-WF-02 在其上补齐：

- 阶段级基线不再依赖 harness 自计时，改由 `crates/classveil-engine/examples/stage_timing.rs`
  逐 23 个 Stage 输出 min/median/p95/max，`scripts/test/perf-report.sh` 按 Small/Medium/
  Large/Stress 四档聚合，结果落 `docs/engineering/m7-performance-baseline.md`。
- 真实大语料（rt.jar 级）分层门禁：`CLASSVEIL_STRESS_JAR` 未设置时回退到脚本/测试
  自建的 2 000 条目归档，因此 nightly 不依赖任何不入库的外部产物。
- release 性能运行接入 CI Nightly：`ci.yml` 的 `performance` Job 跑
  `cargo test --workspace --release -- --ignored` + 两个 stability 套件 + `perf-report.sh
  --repeat 5`，仅在 `schedule`/`workflow_dispatch` 触发，不阻断 PR。

---

## 7. 盘点发现的空缺

| 编号 | 事实 | 处置 |
|---|---|---|
| GAP-1 | 全 workspace doc 测试为 0（6 个 crate 的 `Doc-tests` 均 "running 0 tests"），`check.sh` 的 doc test 阶段实际为空跑 | 记录事实；M7 不以补 doc 测试凑指标（§21.3），留待文档完善时自然产生 |
| GAP-2 | 无 Archive/JAR 级 fuzz target（22 个 target 均针对 class 字节码与分析阶段） | M7-WF-03 新增 `fuzz/targets/archive_reader.rs` |
| GAP-3 | 无真实大语料（`tests/corpus` 内 0 个 `.jar`），压力路径仅由合成样本覆盖 | M7-WF-02 `stability.rs` 以 `CLASSVEIL_STRESS_JAR` 驱动，缺失时回退合成 2 000 类 JAR |
| GAP-4 | ~~数据库仅有幂等迁移测试，无 v1…v5 → v6 的升级兼容用例（`SCHEMA_VERSION = 6`）~~ | **M7-WF-01 已闭合**：`crates/classveil-infrastructure/tests/database_migration.rs` 以「全量迁移后回退到 v」的方式真实走 v1…v5 → v6 增量分支（含行存活、stamp 序列、迁移失败/Open 失败/闭包错误四类错误分支）；WF-09 的 `migration_compat.rs` 只需补跨版本 Artifact 兼容 |
| GAP-5 | 无端到端安装包冒烟（现有 CLI 测试直接跑 `target/` 二进制） | M7-WF-09 `scripts/release/smoke.sh` 对安装包内二进制运行 |
| GAP-6 | 安全边界（zip slip、zip bomb、符号链接、条目名上限）已由 `crates/classveil-infrastructure/src/input/mod.rs` 的六道守卫实现，但只在 `input_tests.rs` 内以单元形式覆盖，无 CLI 层回归 | M7-WF-03 `apps/classveil-cli/tests/security.rs`（SEC-001…012） |
| GAP-7 | ~~`infrastructure/database`、`application` 失败注入、`cli/error.rs` 13 档退出码映射、`platform` 边界存在覆盖率缺口~~ | **M7-WF-01 已闭合**：`database_migration.rs`（4 例）、`apps/classveil-cli/src/error.rs` 单测（5 例，覆盖 12 个可变体的退出码映射 + 0…12 冻结集 + `BootstrapError` 推导）、`platform` 既有 19 例边界测试实测 90.30%；`application` 失败注入按 §21.2 实测 83.96% ≥ 80% 不补（§21.3），见 `m7-coverage-report.md` |
| GAP-8 | CI 缺 Nightly 性能阶段与 Release 打包阶段 | M7-WF-02（nightly `performance` Job）、WF-04…WF-09（`release.yml`） |
| GAP-9 | `recovery/model`（语义模型层，共 5 803 行，其中 Validator 2 408 行）在 M7 之前**没有任何集成级测试**：`crates/classveil-engine/tests/` 里没有文件引用 `JavaSemanticModel`，模型层只被单元测试夹具触及，§21.2 的 AST 模块因此不达标 | **M7-WF-01 已闭合**：新增 `crates/classveil-engine/tests/semantic_model.rs`（7 例，走生产 `adapter::build_model` 与 `orchestration::recover_method` 路径覆盖全部可解析语料：51 个模型 / 125 个方法体），其中 `each_integrity_rule_detects_its_own_violation` 是 **51 例逐规则故障注入矩阵**，按 §14.1/§14.3/§14.4/§14.5/§14.6/§12/§9/§8.3/§6.1/§5.2/§5.4 逐条注入该规则专门负责的违规并要求产生新 finding（AC-010 per rule）；矩阵修出 F-003…F-007 五个真实缺陷 |
| GAP-10 | `JavaSemanticModel::validate`（JRX-M4-002 §15 的九族 Validator）在生产管线中没有调用点：`recovery::orchestration` 建模型后直接进入 AST 装配，模型一致性只在测试中被检查 | 登记为已知限制：M4-011 未把 model validation 列为 Stage，`RecoveryOutcome` 也不暴露 `JavaSemanticModel`（`recover_method` 是私有的），接入需要 M4 层 API 变更；M7 只做“Validator 契约本身可测”的收口（GAP-9），接入点转 M8 议题 |
| GAP-11 | 生产 `recover_method` 装配 `JavaMethodBodySemantic` 时把 `controls`/`scopes`/`variables`/`transfers` 四个 arena 一律写成 `Vec::new()`（F-005），即 M4-D/M4-E/M4-F 的阶段结果只用于状态计算，从未进入语义模型；后果是 §14.1/§14.6 的跨 arena 闭包检查在**任何**输入上都是永真 | **M7-WF-01 已修复**：新增 `project_controls` / `project_variables` 投影（`RegionId` 就是 `JavaControlId`，`variable` 阶段已复用 model 的 `JavaScopeSemantic`，因此不新造身份）；对生成输出零影响（这四个 arena 在 M4 里没有生产消费者，AST/生成走 `statements`/`blocks`），但让 §14 检查第一次真正生效，也正是它暴露了 F-006 |
| GAP-12 | F-006 的后果仍在：`statement.declared` 的变量身份锚定在 store 偏移（`statement.rs:1963/1996`），而 M4-F 锚定在 LocalVariableTable 的生命周期起点（`variable.rs:991`），两者对同一变量必然错开一条指令；且 `variable.rs` **完全不消费** `StatementRecoveryResult::declarations`（M4-D §9.2 的交接），无调试信息语料的局部变量因此没有对应变量节点 | 登记为发布级已知限制：修复需要统一 M4-D/M4-F 的变量身份锚点并实现 declarations 交接，属 M4 行为变更（`var:s{slot}@{offset}` 标识会进入回退语句文本，恢复黄金与两阶段单测需重录），M7 内不改，转 M8；`semantic_model.rs` 的门禁把该 finding 类精确过滤并注明闭合条件 |
| GAP-13 | 生产管线只在测试里调用 `JavaSemanticModel::validate`（GAP-10 已记录），因此 Validator 内部规则**永远不会影响生成输出**：`recovery/model/validate.rs` 之外没有任何 `.validate(` 调用点 | 这是 F-007 可以安全修复的前提（见 §7.1）；同时说明 Validator 目前是「模型层自证契约」而非发布闸门，接入点仍转 M8 |
| GAP-14 | `recovery/`（M4 源码恢复层）没有任何 libFuzzer target：`fuzz/targets/` 中唯一含 orchestration 字样的 `orchestrator.rs` import 的是 `analysis::orchestration::MethodAnalyzer`（M3 分析编排），不是 `recovery::orchestration`。该层「任意输入绝不 panic」只由确定性 `recovery_fuzz.rs` 保证，而 M7-WF-01 恰恰重写了这一层 | 见 `docs/engineering/m7-fuzz-report.md` §5/§6：与 GAP-2 同批评估 `fuzz/targets/recovery_pipeline.rs`（与 `orchestrator` 共享播种逻辑）；WF-01 改动均位于 fuzz 不可达的 `recovery/` 叶子模块（`recovery::` 在 `classfile/`、`semantic/`、`analysis/` 中零调用点），因此 22-target 零崩溃结论对最终代码仍成立 |
| GAP-15 | 真实 exception / 深嵌套语料上，`try/catch/finally` 与嵌套层级**没有落到源码**：`ST-005` 对 4 个含异常处理器类实测 0/4 输出含 `try`、3/4 带 `classveil: unknown` 占位符，并泄漏 `/*?*/ var:TryFinallyNested.nested:(I[I)I:s65535@20;`（GAP-12 的错开标识直接落到输出上）；`ST-004` 对 24 层嵌套的 `DeepNested.class` 实测只恢复出 8 空格缩进 = 2 层 | 登记为发布级已知限制，M7 不改恢复行为：AST 层是**支持** try 的（`recovery/ast.rs:326 AstNodeKind::Try(TryPayload)`、`ast.rs:1704 JavaStatementKind::Try => AstNodeKind::Try(…)`），缺口在上游 statement / control-flow 阶段未对真实 exception 语料产出 `JavaStatementKind::Try`（`grep -rln 'contains("try")'` 在 engine `src/`+`tests/` 仅命中 `recovery/exception.rs` 自身）。`ST-004`/`ST-005` 因此只断言**稳定性契约**（不 panic / 不挂起 / 全量出源 / `failed_class_count` = 0 / 预算内完成 / 状态不得伪称 Completed / 有诊断）并把实测层数与 try 计数打印出来，修复转 M8，与 GAP-12 同源 | 
| GAP-16 | `read_entry` 失败在任务级**没有 finding**：`pipeline_engine.rs:270-300` 的读失败分支只 `metrics.stage_failure_count += 1; totals.3 += 1;` 并写 `ClassPipelineResult { diagnostic_count: 1 }`，**不 push `PipelineDiagnostic`**，且 `class_count` 不含失败项。`ST-010` 实测 12 条目被拒而 `outcome.diagnostics` 为空 | 登记为已知限制：与 `JRX-M5-WF-108`（Diagnostics Integration）的失败可诊断意图不符，但不构成假通过——失败仍通过 `stage_failure_count`、per-class `diagnostic_count` 与非 Completed 状态三个渠道外露，且不产源码。`ST-010` 断言这三个现存信号一致并打印 findings 数；补齐 `PipelineDiagnostic` 接入需改 application 层产出结构，转 M8 |
| GAP-17 | 在 Windows 主机（x86_64-pc-windows-msvc / rustc 1.99.1）上 `cargo test --workspace --locked --no-fail-fast` 有 **5 例失败，全部是测试自身的 POSIX 路径假设**，与 JRX-TECH-013 §5.5.2 的输入展开改动无关（三条 `git diff` 证据：本轮只动了 `classveil-application/src/pipeline_engine.rs`，`classveil-platform` 零改动）：`bootstrap/paths.rs:155/178/189` 用 `Path::new("/tmp/cv")` 当绝对根，而 Windows 上 `is_absolute()` 为 `false`，于是拿到 `CV-APP-PTH-001`（relative root）而不是期望的 `CV-APP-PTH-002`；`artifact.rs:1783` 断言 `DisplayName::new("/etc/passwd").is_err()`；`directories.rs:142` 断言 `PathBuf::from("/tmp").join(...).is_absolute()`。CI `cross-platform` Job 在 windows-latest 上跑的是同一条 `cargo test --workspace --locked`，推断同样会红（本轮未联网验证 CI 结论） | 登记事实，不在本轮修：修法是让这三处用例改用平台无关的绝对路径（`std::env::temp_dir()` 或带前缀的 `C:\`/UNC），而不是放宽生产校验——`DisplayName` 的越界拒绝属输入安全边界（JRX-M5-WF-103 §7），按 Windows 语义放宽会弱化守卫；落点另开工作包 |

### 7.1 M7-WF-01 覆盖率盘点暴露并修复的缺陷（F-xxx）

这七个缺陷都不是“缺一个用例”：覆盖率低的原因是**实现不完备或规则写错**，因此按 §21.3
以修实现 + 真实断言的方式收口，而不是往测试里堆空壳用例。

| 编号 | 缺陷与证据 | 修复 |
|---|---|---|
| F-001 | `generator.rs` 把修饰符单独成行，输出 `public\nclass Generics {` 这样的非 Java 文本；该缺陷已被恢复黄金 `tests/golden/recovery/LoopFor.java` 固化（旧内容 `class LoopFor {`） | `render_type_declaration` 改为修饰符前缀声明头；黄金在 `CV_BLESS_GOLDEN=1` 下重录为 `public final class LoopFor {` |
| F-002 | 生产路径 `ast.rs::build_type_ref` 会构造 `ArrayType`，而生成器对该类类型节点**没有渲染臂**，真实输出为 `public /* classveil: unrendered expression */ matrix(int arg0)`；`GenericType`/`Wildcard`/`UnionType`/`Annotation`/`Import`/`Finally` 同样无臂 | `render_expression` 补五个类型/注解渲染臂，`block_of` 解包 `Finally`，`generate_source` 输出 `payload.imports`；Code Generator 模块 60.70% → 94.03% |
| F-003 | Validator 对方法名无条件走 `is_java_identifier`，`<init>`/`<clinit>`（JVMS §2.9 允许且不可能是 Java 标识符）被判为 **Error**：任何带构造器的真实类模型均为 `Invalid`——这正是 §15 Validator 从未被接入生产的直接原因 | `validate_declarations` 按 `method_kind` 校验特殊名（kind ⇒ 必为 `<init>`/`<clinit>`，反向也校验归类错误），并补全语料级集成用例 |
| F-004 | 局部类的 simple name 从二进制名尾部派生成 `1Local`，而 class file 已记录真名：`javap -v tests/corpus/java8/InnerClasses$1Local.class` 给出 `InnerClasses: #14= #3; //Local=class InnerClasses$1Local` 与 `#14 = Utf8 Local`；同时 `module-info`（JVMS §2.4）也被当作非法标识符 | `assemble_declarations` 新增 `declared_inner_name`，优先取 `InnerClasses` 自身的 `inner_name` 证据；匿名类（无 `inner_name`）与 `module-info` 在 Validator 里降级为 Warning |
| F-005 | `orchestration.rs` 装配 body 时 `controls: Vec::new(), scopes: Vec::new(), variables: Vec::new(), transfers: Vec::new()`，把 M4-D/M4-E/M4-F 已算出的阶段结果全部丢弃；`recover_variables`/`recover_control_flow` 的产物只用于 `body_status` 与诊断。后果不只是模型不完整：§14.1 的“statement→variable / block→scope / control→statement / transfer→control”闭包不变量因此在真实输入上永真，Validator 形同空转 | 新增 `project_controls`（Conditional/IfElse/Switch/Loop 按 `LoopShape` 映射 `JavaControlKind`，非结构 region 不谎称为控制结构，转移只在 owner 与 statement 都入 arena 时登记）与 `project_variables`（scope 原样携带，`JavaVariable` 按 role/status 映射 `JavaVariableKind`/`SemanticNodeStatus`）；实测 51 模型 / 125 body 全部通过 Identity 与 Control 族门禁（F-006 一类除外） |
| F-006 | arena 装配后 Validator 立刻报 `statement stmt:Arrays.sum:([I)I:@0#1 declares missing variable var:Arrays.sum:([I)I:s3@3`：M4-D 用 store 偏移命名声明、M4-F 用 LVT 生命周期起点命名，同一变量错开一条指令；无 LocalVariableTable 时 M4-F 根本不产出局部变量节点，`statement.declared` 悬空 | **M7 内不修**（见 GAP-12）：需要统一变量身份锚点并实现 `StatementRecoveryResult::declarations` 交接，属 M4 行为变更且牵动黄金；测试门禁按精确文本模式过滤这一类 finding，其余必须为空 |
| F-007 | 注入矩阵证明三条规则**永远不可能触发**：`validate_expressions` 的 `expected_operand_count` 对 `VariableReference` 返回 `None` 即 `continue`，把 §14.5「Variable Reference 必须具有可追踪的目标」的两条子规则（既无 variable 又无 name、variable 不在 arena）整段跳过；`validate_statements` 的通用 arity 守卫同样先 `continue`，而 `Empty`/`Break`/`Continue` 的期望子节点数都是 `[0]`，于是 §8.3「空语句不携带内容」的 `!children && !expressions` 与「简单语句不得嵌套」都成了死分支——后果不只是消息缺失：只带 `expressions` 的 `Empty` 语句当时能顺利通过 StatementValidator | 修 `validate.rs` 而非改测试：把两条 variable-reference 规则上移到 arity 守卫之前（规则针对的是引用目标而非操作数元数），把两条 §8.3 形态规则上移到通用 arity 之前并在命中后 `continue`（形态规则更具体，不与通用元数重复报告），`Empty` 的条件改为 `!children \|\| !expressions`。安全性由 GAP-13 保证：`validate` 在生产路径没有调用点，改动对生成输出与黄金零影响；`cargo test --workspace` 1183 例全绿 |

AST 模块补测后的实测值、逐模块对照表以及仍未达阈的部分见
`docs/engineering/m7-coverage-report.md`。

---

## 8. 覆盖率测量

`bash scripts/test/coverage.sh` 的口径：

- 排除 `tests/`、`examples/`、`benches/`、`build.rs`、`classfile/testutil.rs`，避免把测试
  辅助代码算作生产行（§21.3 "不能通过无意义测试提高覆盖率"）。
- 按 JRX-TECH-017 §21.2 的 14 个模块（+ Desktop/Platform/Engine-shared 三个仅参考项）聚合
  per-file line coverage，逐模块对照阈值判定，模块级不达标即门禁失败（`COVERAGE_GATE=0` 只测量
  不判定）。
- 产物：`target/coverage/coverage.json`、`target/coverage/html/`、`target/coverage/module-summary.md`。

逐模块结果：`bash scripts/test/coverage.sh`（run4，2026-11-24）**§21.2 的 14 个受阈模块全部
PASS**，AST 由起点 77.98% FAIL 抬到 87.12%，workspace overall 85.32%；完整数据、四轮
演进因果链（F-001…F-007）与逐文件缺口主体见 `docs/engineering/m7-coverage-report.md`。
