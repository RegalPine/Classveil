# JRX-M5-ACCEPTANCE-001 — Classveil Application Ready 阶段验收报告

> 迁移顶注（2026-11-28）：本报告记录该里程碑当时的验收事实，其 Desktop 渲染后端为
> egui/eframe；该后端已在后续里程碑整体迁移为 gpui `=0.2.2`（决策见 JRX-TECH-013
> ADR-013，复跑证据见 `m6-crossplatform-checklist.md` §7）。迁移不改变本报告关于状态层、
> 呈现层与集成契约的判定，仅使其中「渲染正确」类结论的后端名称失效。

> 迁移顶注（2026-12-01，JRX-TECH-010 ADR-012）：本报告中依赖持久化状态层的结论已失效：
> SQLite schema 迁移至 v6、`context.database.schema_version()`、BOOT-005 的迁移失败清理、
> Artifact Storage 写入/发布、启动恢复扫描、`rusqlite` 依赖治理条目——对应实现代码已于
> 2026-12-01 删除，仓库全部换为会话级内存适配器，启动不创建目录/数据库/日志文件，
> 也不读回上一轮的任务与结果。装配顺序、服务契约、三入口一致性与集成测试覆盖面仍作为
> 当时事实保留。

> 规范：`JRX-M5-WF-112：Application Integration Testing 实施方案` §22–§23。
> 范围：M5 Application Ready（WF-101 … WF-112）——Application Layer、Runtime、
> Infrastructure、CLI、Desktop、Agent Skill 的产品级组合与集成验收。
> 结论证据均来自本轮在 worktree 上的实际构建与测试，非引用规范推断。

## 1. 验收范围

M5 交付的是「完整可调用、可持久化、多入口一致的 Classveil 应用能力」：
统一 Bootstrap 装配、八大 Application Services、Input 管理、串联 M1–M4 的
Pipeline、Task Runtime 的执行/取消/重试/恢复、Result、Artifact、Diagnostics，
以及 CLI、Desktop、Agent Skill 三个产品入口。Engine（M1–M4）算法本身不在本阶段
验收范围内，仅验收其被 Application Layer 正确编排。

不覆盖（属 M6/M7）：产品级交互打磨、性能基准体系、跨平台发布、签名/校验、
升级迁移策略。

## 2. 工作包完成情况

| 工作包 | 名称 | 提交 | 状态 |
|---|---|---|---|
| WF-101 | Application Bootstrap | `0ee0695` | 完成 |
| WF-103 | Input Management | `c61600f` | 完成 |
| WF-104 | Pipeline Integration | `c5acb1d` | 完成 |
| WF-105 | Task Management Integration | `fc5fea5` / `e9ba9bb` | 完成 |
| WF-106 | Result Management | `feaac40` | 完成 |
| WF-107 | Artifact Integration | `ce9d6d8` | 完成 |
| WF-108 | Diagnostics Integration | `3f23504` | 完成 |
| WF-109 | CLI Integration | `b800199` | 完成 |
| WF-110 | Desktop Integration | `9faa030` | 完成 |
| WF-111 | Agent Skill Integration | `5effa99` | 完成 |
| WF-112 | Application Integration Testing | 本次提交 | 完成 |
| WF-102 | Application Services Integration | 并入 WF-104/105/106/107/108 装配 | 完成 |

M5 实施方案 12/12 全部实现并通过门禁。

## 3. Application 架构实现情况

- 统一 Composition Root：`classveil_infrastructure::ApplicationBootstrap::build`
  按固定顺序装配 config → logging → SQLite → Artifact Storage → Runtime → Services；
  任一步失败即回滚已建资源并返回 `BootstrapError`，绝不带着部分初始化进入 `Ready`。
- 八大服务经 `ApplicationServices::assemble` 从显式 `ServiceDependencies` 端口装配；
  Infrastructure 实现全部 Ports，Application 不反向依赖基础设施细节。
- SQLite schema 迁移至 **v6**（`context.database.schema_version() == 6`）：
  task / dispatch outbox / result（富结构）/ artifact（lifecycle+publication ledger+
  reference check）/ diagnostics / projects / inputs。

证据：`bootstrap_tests.rs` BOOT-001..014（11 passed）、`application_services.rs`
APP-SVC-001..015（12 passed）。

## 4. Pipeline 集成结果（WF-104）

`EnginePipeline` 将 Input Entry → M1 → M2 → M3 → M4 → Aggregation → Publication
串成一条链路，源码经 `ArtifactApplicationService` 发布为一等 Artifact。

关键验收（`pipeline_tests.rs`，7 passed）：
- PIPE-001 单 Class 端到端产出可读 Source Artifact 且恢复出 `while` 结构；
- PIPE-002 多 Class 批处理结果隔离；PIPE-004 单个非法 Entry 不拖垮整批；
- PIPE-010 取消 ≠ 失败（取消的运行不发布任何 Artifact）；
- PIPE-012 Artifact 发布失败被如实上报；PIPE-013 指标采集；缺失输入返回结构化错误。
- Partial 不自动升为 Complete、Unsupported 不自动降为 Failed（配合 Engine
  `m5_contract.rs` 5 passed 与 Result 聚合不变量共同保证）。

## 5. Task Runtime 验收结果（WF-105）

状态机合法迁移、乐观锁、事务型 Dispatch Outbox、追加式单调事件历史、
原子有界 Dispatch 认领、启动恢复扫描均经真实 SQLite 验证。

证据（`task_tests.rs` 13 passed）：
- TASK-002 创建任务与写入 Outbox 同事务，已接受任务必带可恢复调度记录；
- `terminal_update_reconciles_dispatch_outbox` 终态收敛 Outbox；
- `task_010_recovery_*`：持久化的 `Running` 任务重启后判为 `Failed`（CV-INF-TASK-003，
  Retryable）而非假定存活，`Cancelling` 补完取消，`Queued` 重新入队；
- `task_012_optimistic_lock_conflict` 终态不被普通更新覆盖。
- 取消与完成并发由明确状态迁移规则定夺（`cancellation` 注册表跨 Services/Pipeline 共享）。

## 6. Result / Artifact / Diagnostics 验收结果

- **Result（WF-106，`result_tests.rs` 19 passed + application lib 101 passed）**：
  Method→Class→Task 聚合规守业务规则；`result::tests` 断言「存在一个成功 Method
  不得把 Class 判 Complete」「取消记为 Cancelled 而非 Failed」「带失败类的 Completed
  降级为 Partial」「拒绝伪造空 Complete」。Result History 不被覆盖、Provenance 可追溯。
- **Artifact（WF-107，`artifact_tests.rs` 18 passed）**：Staging→写入→SHA-256→校验→
  原子发布→Metadata 提交→Journal；ART-005 原子发布不残留半对象；ART-007 篡改可被
  hash 检出；ART-012 启动回滚悬挂的 staging/publishing；ART-013 无 publication 行的
  孤立对象被隔离入 quarantine，绝不伪造 `Available`；ART-008/011 Result 仍引用时拒绝删除。
- **Diagnostics（WF-108，`diagnostics_tests.rs` 9 passed）**：M1–M4/Runtime/Storage
  诊断经 Normalizer 统一落库，Fingerprint 去重、按 Task/Class/Method/Stage/Artifact
  关联、筛选/分页、诊断报告经 Artifact 服务导出，与 Logging 关联。

## 7. CLI 验收结果（WF-109）

CLI 是 Application Services 的薄产品入口：命令仅调用 `ApplicationBootstrap::build`，
绝不直接触达 Engine/SQLite/Platform。`cli_integration.rs`（20 passed）覆盖
version/doctor/project/input/decompile/task/result/artifact/diagnostic/config 全流程，
JSON envelope 契约（`schema_version:"1"`、status∈{success,partial,error}、data/error
一致性、分页字段）、Exit Code 统一映射（0/1/2/4/5/6/7/8/9/11）、stdout/stderr 通道隔离
（进度走 stderr，stdout 仅一份 JSON）、Ctrl+C/取消、持久化（v6 projects/inputs）。

## 8. Desktop 验收结果（WF-110）

`egui`/`eframe` 工作台复用同一 `ApplicationBootstrap` 与 `ApplicationServices`；
headless 层（ViewModel/Presenter + `TaskRunner`）经 `desktop_integration.rs`
（20 passed）验证 DT-001..020：Bootstrap、项目/输入/提交、任务中心状态、取消、
结果浏览、源码/Artifact/诊断查看、Graceful Shutdown、UI 线程不被后台任务阻塞、
Partial 结果如实展示。

## 9. Agent Skill 验收结果（WF-111）

`classveil-java-analysis` Skill 包（SKILL.md + 7 references + 6 workflows +
4 examples + envelope schema）以真实 CLI 为唯一权威契约，不含任何自实现业务。
`agent_skill.rs`（20 passed，SK-001..020）通过真实二进制调用验证元数据、目录完整性、
CLI 发现、版本兼容、inspect/decompile/task/result/diagnostic/artifact 工作流、
Partial 诚实解释、退出码、Shell 注入防护、含空格路径、以及「源码不可信、绝不执行」。

## 10. Integration Test 结果（本轮实测）

本轮全工作区一次性运行（`cargo test --workspace --offline`）：

| 指标 | 数值 |
|---|---|
| 通过 | **1085** |
| 失败 | **0** |
| 忽略 | 4（性能基线，`#[ignore]`，release 门禁另跑） |

按入口/层分布（节选）：engine lib 686 · application lib 101 · services 12 ·
infra bootstrap 11 / task 13 / result 19 / artifact 18 / diagnostics 9 / input 13 /
pipeline 7 / shutdown 4 · CLI 集成 20 · Desktop 集成 20 · Skill 20 ·
**跨入口一致性 + 崩溃恢复（WF-112 新增）4（ce001..ce004）**。

WF-112 新增 `cross_entry_consistency.rs`：
- **CE-001（§15.2）**：同一 Class（`Constants`）分别经「进程内 Application Services
  Harness（Desktop 所走路径）」与「已发布 CLI 二进制（Skill 所走路径）」执行，产出
  **完全一致**的持久化业务语义——Task 状态同为 `Partial`、类聚合计数逐项相等，
  且二者发布的 Java Source 为**同一内容**（SHA-256 相等），证明入口不复制业务。
- **CE-002（§16.2/§16.3）**：把一条 `Running` 任务留在数据目录后重启，真实
  Composition Root 的启动恢复扫描将其收敛为确定、可检阅的终态 `Failed`
  （CV-INF-TASK-003），既不静默丢失也绝不谎报 `Completed`。
- **CE-003（§15.3）**：解析 CLI/Desktop 的 `Cargo.toml`，断言二者均不直接依赖
  `classveil-engine` / `classveil-domain` / `classveil-platform` / `rusqlite` 等，
  只能通过 Application + Infrastructure 装配产品。
- **CE-004（§15.3/§18.4）**：断言 Skill 仅驱动 `classveil` CLI、不出现任何数据库/
  SQLite 直访，并声明生成源码「untrusted、绝不执行」。

`scripts/architecture-check.py`：RESULT **PASS**（冻结依赖矩阵无违边、无环）。

## 11. Fault Injection 结果

覆盖并全绿（均为真实依赖，非 Mock）：
- SQLite：连接/迁移失败 → 启动失败并清理（BOOT-005）；事务失败 → Task+Outbox 均不提交。
- Artifact Storage：写入/发布失败不产出无效 Artifact（PIPE-012、ART-014）；
  崩溃于不同阶段 → 重启回滚 staging/publishing、隔离 orphan（ART-012/013）。
- Runtime/Pipeline：Stage 失败结果状态正确、Entry 级失败隔离（PIPE-004）；
  进程中断后 Outbox/任务恢复不丢（TASK-002、CE-002）。
- Skill：CLI 不可用时工作流停止（SK-004/SK-020 版本兼容门禁）。
- Desktop：Graceful Shutdown 安全关闭（DT-*、BOOT shutdown 4 passed）。

恢复验证遵循 §16.3：状态未知的任务进入明确恢复检查（`Failed`/Retryable 或重新入队），
绝不为「恢复成功」而直接标记 `Completed`。

## 12. Security Test 结果

- 输入安全：ZIP Slip 路径穿越在 M1 之前被拒（BOOT-004、input_tests）；ZIP Bomb/
  超大 Entry 受资源限制；损坏/加密 Archive 返回明确诊断而非 panic。
- 路径安全：Artifact 对象键 bucketed 稳定（ART-009）；导出目标冲突/缺失目录明确报错
  且不损坏原 Artifact。
- CLI 安全：JSON 输出注入无门（stdout 恒为单一 JSON）；Shell 注入防护经真实 argv 数组
  验证——恶意路径 `nonexistent.class; touch <marker>` 作为单个 argv 传入返回 Exit 4，
  marker 文件绝不产生（SK-017）；含空格路径正常处理（SK-018）。
- Skill 安全：不执行目标源码、不将源码内容作为指令、不绕过 CLI、不访问数据库/私有
  Artifact 目录、不自动外发源码（CE-004 + safety-and-limitations.md）。

## 13. Performance Test 结果

M5 不建立全面基准体系，仅验证关键链路无架构性问题（§17.4 失败项均未出现）：
- 单 Class 全流程端到端在测试中断言完成且确定；Engine 单类恢复 median≈0.5 ms、
  P95≈0.7 ms（见 `m4-performance-baseline.md`），Application 编排开销可控。
- 列表查询均分页（Result/Artifact/Diagnostic/Task），不存在「无分页全量加载」。
- Task Runtime Worker 受限（默认并发 4），SQLite 经 busy_timeout 与乐观锁治理并发；
  Artifact 写入隔离；取消/完成后资源经 Shutdown 释放。
- 性能门禁（4 项）在 release 下以 `--ignored` 单独执行；debug 集成测试不含无界增长。

## 14. 已知问题与风险

均为已登记、非 M5 验收缺口的边界项：
- Engine M4 表达式文本化仍以 `/* classveil: */` 占位；`try/catch/finally` catch 子句
  源码化未完全闭环（相关方法诚实标 `Partial`）——属 M4 Known Limitations，M5 已正确
  透传 Partial 语义，不谎报完成。
- Multi-Release JAR / 加密 Entry 的完整处理、差分反编译器对照属后续里程碑。
- Desktop 渲染（egui/eframe）在无头 CI 不能出图，验收覆盖 headless 状态/呈现层；
  像素级系统 E2E 归 M6。
- Skill 的真实 LLM Agent 环境端到端发现需在支持该格式的宿主另行抽检（§14.3），
  本轮以确定性 CLI 调用等价证明工作流契约。

## 15. 验收结论

**结论：Accepted with Conditions。**

达成依据（全部为实测证据）：
1. 四门禁全绿——`cargo fmt --all --check` CLEAN、
   `cargo clippy --workspace --all-targets -- -D warnings` CLEAN、
   `cargo test --workspace` **1085 passed / 0 failed**、`architecture-check.py` PASS。
2. §22.1 功能验收十项、§22.2 数据一致性八项、§22.3 架构九项均通过，且由 CE-001..004
   对「Application Services 为统一入口、三入口不复制业务、恢复不谎报完成」给出跨入口级
   直接证据。
3. §22.4 十条「不得通过」情形逐条未触发（无静默丢任务、无 Partial 冒充 Complete、
   无取消资源泄漏、无 UI 阻塞、CLI JSON 纯净、Skill 不绕过 CLI、关键错误均成诊断、
   核心工作流均有自动化集成测试）。

条件（Conditions）：第 14 节所列 Known Limitations 与后续里程碑边界项，须在 M6
产品体验与 M7 发布阶段继续闭合；Engine 表达式/异常子句源码保真度、真实 Agent 环境
抽检、Desktop 像素级 E2E 不在 M5 关闭。上述条件不影响 Application Ready 的架构与
一致性成立，故 M5 判定为 **有条件通过（Accepted with Conditions）**。
