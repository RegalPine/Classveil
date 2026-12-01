# M7 覆盖率报告（JRX-TECH-017 §21.2 / §21.3）

由 `bash scripts/test/coverage.sh` 生成（`cargo-llvm-cov` 一次性分模块测量，产物落
`target/coverage/`）。本报告是 M7-WF-01 的收口证据：**§21.2 的 14 个受阈模块全部 PASS**。

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：本报告的分模块百分比取自当时的仓，其中
> `infrastructure/database`（含已删除的 `tests/database_migration.rs`）与 SQLite/磁盘 Artifact 存储
> 相关的模块已不存在，相关行与缺口条目不再适用；`artifact.rs`、`artifact/mod.rs` 的分母也随持久
> 代码删除而改变。数值保留作为当时快照，当前基线需重新测量。

## 1. 测量环境

| 项目 | 值 |
|---|---|
| 采集时间（UTC） | 2026-11-24T09:11Z（run4） |
| 基线提交 | `803d6d6`（M6-WF-07）+ M7-WF-01 工作区改动 |
| CPU / OS | Apple M1 / macos 26.6.2 / aarch64-apple-darwin |
| rustc | 1.99.1 (58cf8f9c3 2026-10-13) |
| 工具 | cargo-llvm-cov 0.8.5（llvm-tools-preview，随 rust-toolchain 固定） |
| Profile | instrumentation 构建（debug + `-Cinstrument-coverage`） |
| 被测用例 | `cargo test --workspace` 全量：run4 当时 1181 passed / 0 failed / 4 ignored（WF-01 收口时另补两个 `version.rs` 用例，最终全量为 **1183 passed / 0 failed / 4 ignored**，见表下说明） |

## 2. 口径

- **Line Coverage**，逐文件采集后按 §21.2 的模块名聚合；判定以**模块**为单位，不用
  workspace 平均值掩盖单模块缺口。
- 排除 `tests/`、`examples/`、`benches/`、`build.rs`、`classfile/testutil.rs`——把测试
  辅助代码算进生产行会直接违反 §21.3。
- 只跑一次插桩测试，`cargo llvm-cov report --html` 复用同一 profdata 出 HTML，避免二次计数漂移。
- 本报告第 6 节的逐文件明细改用 `--lcov` 对同一 profdata 重新渲染（lcov 只统计带 `DA:` 的
  可执行行，分母比 JSON summary 小约 3%，因此逐文件百分比与第 3 节模块值会有 ≤1pt 出入，
  **判定以第 3 节为准**）。

## 3. 逐模块结果（run4，权威）

| Module | §21.2 target | Line coverage | Lines | Status |
|---|---:|---:|---:|---|
| Domain | 85 | 100.00% | 21 | pass |
| Class Parser | 90 | 95.01% | 4365 | pass |
| Bytecode Decoder | 90 | 95.25% | 590 | pass |
| JVM Semantic | 85 | 91.74% | 6100 | pass |
| IR | 85 | 88.19% | 1871 | pass |
| CFG | 85 | 92.19% | 2421 | pass |
| Data Flow | 80 | 90.49% | 904 | pass |
| Type Inference | 80 | 89.59% | 567 | pass |
| Semantic Recovery | 80 | 84.35% | 17268 | pass |
| AST | 85 | **87.12%** | 5839 | **pass** |
| Code Generator | 85 | 94.03% | 1693 | pass |
| Application | 80 | 83.96% | 5730 | pass |
| Infrastructure | 75 | 82.31% | 4697 | pass |
| CLI | 80 | 84.91% | 1551 | pass |
| Desktop | — | 55.77% | 3771 | info（§21.2 未设阈，由 UI Smoke 承担） |
| Platform | — | 90.30% | 330 | info |
| Engine (shared) | — | 94.39% | 766 | info |

Workspace overall：**85.32%**（49896/58484 行）。

run4 之后补的两个用例（`apps/classveil-cli/tests/version.rs` 与
`apps/classveil-desktop/tests/version.rs` 的 `version_json_reports_the_eight_identity_fields`）
不参与插桩行计数：它们 `Command::new` spawn 已构建的二进制并只读 stdout，不向插桩库
回写 profdata，因此本表逐模块百分比不因它们改变；1181→1183 只是用例口径的同步
（JRX-TECH-018 §3.4 八项版本标识断言）。

`COVERAGE_GATE=1 bash scripts/test/coverage.sh --no-run` 退出码 0，即门禁判定为
**PASS，无模块缺口**。

## 4. 四轮演进与因果链

AST 是唯一从 FAIL 走到 PASS 的模块。四轮实测（同机、同语料、同口径）：

| 轮次 | AST | workspace overall | AST 行数 | 触发变量 |
|---|---:|---:|---:|---|
| run1（起点） | 77.98% FAIL | 83.96% | 5803 | M7-WF-01 之前的既有测试 |
| run2 | 79.69% FAIL | 84.38% | 5844 | F-001/F-002：生成器补类型/注解渲染臂、修饰符成行修复 |
| run3 | 81.62% FAIL | 84.77% | 5844 | F-005：四个 body arena 投影 + `semantic_model.rs` 6 例集成门禁 |
| run4 | 87.12% PASS | 85.32% | 5839 | F-007：51 例逐规则故障注入矩阵 + Validator 三条死分支修复 |

结论（写入 §21.3 的口径下才成立）：**AST 达标的先修条件是模型层自身的完备性，不是补用例。**
run1→run3 的 +3.6pt 全部来自“实现不完备导致代码路径不存在”（F-001/F-002 无渲染臂、
F-005 arena 恒空使 §14 检查永真），run3→run4 的 +5.5pt 才来自测试——而且这 5.5pt 的
主要来源不是新增行数覆盖，而是 `validate.rs` 的**规则分支第一次被真正执行**：注入矩阵
逐条构造违规，把此前只在手写夹具里跑过的 §14/§12/§9/§8.3/§6.1/§5.x 规则在真实恢复体上
全部走通，并顺带证明三条规则不可达（F-007）。

## 5. 补测决策（§21.3「不能通过无意义测试提高覆盖率」）

| 对象 | 实测 | 决策 |
|---|---|---|
| `recovery/model`（AST 主体） | 87.12% ≥ 85 | 已达标；补测方式是 51 例逐规则注入矩阵（AC-010 per rule），每例都断言“注入该规则专门负责的违规 ⇒ 产生新 finding”，不存在只为覆盖行的断言 |
| `infrastructure/database` 迁移与错误分支 | GAP-4 | 已补 `crates/classveil-infrastructure/tests/database_migration.rs`（4 例，真实走 v1…v5 → v6 增量分支与 4 类错误分支） |
| `cli/error.rs` 13 档退出码映射 | GAP-7 | 已补 5 例单测（12 个可变体映射 + 0…12 冻结集 + `BootstrapError` 推导） |
| `application` 失败注入路径 | 83.96% ≥ 80 | **不补**：已过阈，且剩余行集中在 I/O 失败的 OS 相关分支，写假 mock 只会稀释断言强度 |
| `platform` 边界 | 90.30% | 不补，既有 19 例已足够 |
| Desktop 55.77% | §21.2 无阈值 | 不以覆盖率补测；桌面层由 `desktop_integration.rs`（DT-xxx 28 例）与 WF-09 的安装包冒烟承担 |

## 6. 逐文件缺口主体（lcov 口径，供 M8 参考）

| 模块 | 最大缺口文件 | 未覆盖行 / 总行 | 文件覆盖 |
|---|---|---:|---:|
| AST | `recovery/model/validate.rs` | 242 / 2358 | 89.7% |
| AST | `recovery/ast.rs` | 209 / 918 | 77.2% |
| AST | `recovery/model/semantics.rs` | 91 / 417 | 78.2% |
| Semantic Recovery | `recovery/expression.rs` | 816 / 4889 | 83.3% |
| Semantic Recovery | `recovery/statement.rs` | 547 / 3820 | 85.7% |
| Semantic Recovery | `recovery/control_flow.rs` | 436 / 1716 | 74.6% |
| Application | `artifact.rs` | 223 / 1015 | 78.0% |
| Application | `memory.rs` | 151 / 439 | 65.6% |
| Infrastructure | `input/mod.rs` | 116 / 538 | 78.4% |
| Infrastructure | `artifact/mod.rs` | 113 / 417 | 72.9% |
| CLI | `commands/task.rs` | 41 / 89 | 53.9% |

这些缺口的共同性质是分两类的，逐行核对 lcov 的 `DA:` 计数可以区分：

- **规则已执行、但违规形态未被语料触发**——`ast.rs` 的 209 行里有 85 行属于
  `referenced_children`（1050–1225，148 行中 85 行未覆盖）：该函数由 AST 的 invariant 12
  悬空引用检查驱动，实测入口计数 36 120 次（即生产 `construct_ast` 确实在跑），未覆盖的是
  `Synchronized`、`Conditional`/`Switch` 表达式形态、`Try`-with-resources 等**当前语料不产生**
  的节点分支；`validate.rs` 剩余 242 行同属此类（993–1024、1511–1540 是尚未被任何输入触发的
  规则分支）。→ 收口方式是扩语料（M8），不是再改实现。
- **需要 OS 级失败或攻击面输入才能进入**——`application/memory.rs`（65.6%）、
  `infrastructure/input/mod.rs`（78.4%）、`artifact/mod.rs`（72.9%）、`cli/commands/task.rs`（53.9%）。
  其中 `input/mod.rs` 的主体由 M7-WF-03 的 SEC-xxx 用例与 `fuzz/targets/archive_reader.rs` 接手。

其余留 M8；判定依据是 §21.2 已无模块缺口，而不是“差不多”。

## 7. 遗留与交接

| 项 | 状态 |
|---|---|
| §21.2 十四模块 | **全部 PASS**，无遗留阈值缺口 |
| F-006（变量身份锚点 / declarations 交接） | 未修，登记 GAP-12，转 M8；不影响任何模块达阈 |
| 覆盖率进 CI | 不进（决策 4）：`coverage.sh` 仅本地/一次性执行，插桩重建成本约 3 min，且 §21.2 明确“工程初始目标”而非回归闸门 |
| 复现 | `bash scripts/test/coverage.sh`（首次）／`bash scripts/test/coverage.sh --no-run`（复用 `target/coverage/coverage.json` 重渲染并判定） |
| 归档产物 | `target/coverage/coverage.json`、`target/coverage/lcov.info`、`target/coverage/html/`、`target/coverage/module-summary.md` |
