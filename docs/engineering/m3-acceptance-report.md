# M3 IR & Analysis 验收报告（M3 Acceptance Report）

依据：JRX-M3-012 §23（M3 工程验收）、§24（M4 Integration Acceptance）、§27（DEL-001～023）、§28（验收清单）、JRX-PLAN-001 §6.4。
验收口径：**本地 Verified + Conditional Go**（KI-001：远程 CI 未运行，三平台 Not Run）。
本报告与全部证据归档于提交 12（M3-L）。

## 1. 验收环境

| 字段 | 值 |
|---|---|
| 日期 | 2026-11-23 |
| 环境 | macOS 26.6.2，Apple M1（aarch64-apple-darwin） |
| 工具链 | stable rustc 1.99.1；MSRV 1.88.0 check；nightly 1.97.0 + cargo-fuzz 0.13.1（仅 fuzz） |
| 差分 oracle | 仓库内独立朴素实现（oracle I/II/III，冻结决策 10）；ASM/CFR/Vineflower 仅可选人工参考，不入 CI 与依赖树 |
| fixture 编译 | javac 1.8.0_202（major 52）；合成样本 major 49/50/52（决策 7） |
| 依赖 | 未新增任何 crate 依赖（冻结决策 10）；serde/serde_json 仅扩展现有用途 |

## 2. 工作包完成记录（12 提交）

| 提交 | 哈希 | 内容 |
|---|---|---|
| M3-A | bfe1952 | 骨架 + CFG/Block/Edge 模型（不变量校验、可达性、CV-ANL 码表、AnalysisLimits/CancellationToken） |
| M3-B | 9d1b39d | CFG Builder：Leader Discovery + Normal/Exceptional 边（first-match）+ Validator |
| M3-C | 639580b | Dominance/Post-Dominance：迭代 bitvector（CHKB）+ 支配前沿 + 一致性验证器 + oracle 对照 |
| M3-D | a18a6eb | Loop Analysis：支配 back edge + 自然循环并集 + 嵌套森林 + Irreducible 标记（迭代 Tarjan SCC） |
| M3-E | 3d07f58 | Method IR（arena+u32）+ Bytecode Lifting（M2 StackEffect 符号栈、双槽、handler 参数化、SourceMapping） |
| M3-F | 0955a14 | SSA：DEF 集驱动 pruned Φ 放置 + DFS 重命名 + 单定义校验 + 异常来源区分 |
| M3-G | 924a209 | Def-Use/Use-Def 双向链 + 一致性校验 + 查询 API |
| M3-H | 9900de0 | 通用数据流框架（Lattice/BlockTransfer/worklist 定点）+ 常量/到达定义/活跃变量 + 朴素 solver 交叉对照 |
| M3-I | 627f8a8 | 类型传播（M2 VerificationType 复用）+ TypeConfidence 五级 + provenance + 层级缺口显式 Unknown |
| M3-J | 2221656 | Orchestration：9 阶段流水线、失败隔离、取消/预算、聚合状态、MethodAnalyzer Facade |
| M3-K | a391103 | Corpus（27 样本）+ Golden（10 份）+ 差分 harness + 属性测试；lreturn/freturn opcode 修复、类型格收敛修复、诊断归并补全 |
| M3-L | （本提交） | 12 Fuzz target + 性能基线 + M4 Contract + 验收归档 |

实现规模：`crates/classveil-engine/src/analysis/` 共 10,001 行（含单元测试），
集成测试 `analysis_corpus/golden/properties/perf + m4_contract` 共 1,191 行，
全部继承 engine crate 的 `#![forbid(unsafe_code)]`。

## 3. §23.2 验收条件逐项核对

| # | 条件 | 结论 | 证据 |
|---|---|---|---|
| 1 | M3-002～011 核心能力完成 | ✅ | analysis/ 15 模块树（mod/cfg/cfg_builder/dominance/loop_/ir/lifting/ssa/defuse/dataflow/type_analysis/orchestration/diagnostics/error/limits）；architecture-check.py 通过 |
| 2 | 核心单元测试通过 | ✅ | workspace 514 passed / 0 failed / 3 ignored（debug 与 release 双 profile；ignored 为 M1/M2/M3 性能基线） |
| 3 | 组件集成测试通过 | ✅ | analysis_corpus.rs（3）+ analysis_golden.rs（2）+ analysis_properties.rs（7）+ m4_contract.rs（10） |
| 4 | 核心 JVMS 语义约束有测试覆盖 | ✅ | §7 追踪矩阵 JVM-CFG/IR/SSA/DF/TYPE 条目逐条映射测试（本文 §8） |
| 5 | CFG/IR/SSA/Def-Use/Dataflow/Type 结果通过验证 | ✅ | Golden 10 份结构 JSON + oracle I/II/III 全 PASS（m3-differential-report.md）+ 语料 27 样本期望状态全匹配 |
| 6 | Exception-aware 分析完整测试 | ✅ | m3_07/08/09 合成 + javac TryCatch*/TryFinallyNested；first-match、unreachable handler、异常边 Φ 来源、handler 块入边断言（properties） |
| 7 | Partial/Unsupported/Unknown 行为正确 | ✅ | major≤49 → 构造阶段 Complete + 语义阶段 Unsupported（决策 7，语料 13 样本）；层级缺口 → Unknown+META（R-004）；聚合优先级矩阵测试（orchestration/m4_contract） |
| 8 | Cancellation 与 Resource Budget 生效 | ✅ | tight_budgets_never_yield_complete + cancellation_yields_partial_with_diagnostic（properties）；预算五上限 + AllocationBudget 计费 |
| 9 | Regression Corpus 建立 | ✅ | tests/corpus/m3/（17 synthetic + 10 javac + manifest sha256 溯源）；fuzz 崩溃样本入 tests/corpus/regression/（M3-DEF-001） |
| 10 | Fuzz 无未解决阻断缺陷 | ✅ | 12 target × 120s，38,314,144 次执行，最终零崩溃/超时/OOM；唯一引擎缺陷 M3-DEF-001 已修复并有防回归测试（m3-fuzz-report.md） |
| 11 | Differential 差异分类处理 | ✅ | oracle I/II/III 六套件全 PASS；无未解释分歧（m3-differential-report.md） |
| 12 | 性能基准建立 | ✅ | PERF S1～S7（m3-performance-baseline.md）：S7 全流水线 11 类批处理（含 ~5k 指令压力样本）中位 1.89 ms；Peak RSS 4,240 KiB；定点迭代 ≤44 |
| 13 | M4 Contract 测试通过 | ✅ | m3-m4-contract.md 九节冻结 + m4_contract.rs 10 测试（§24.1 输入清单全覆盖读取） |
| 14 | 关键架构约束未破坏 | ✅ | 无新 crate、无新依赖、无 unsafe、M1/M2 语义未改动且全部测试不回归（§5） |

## 4. 测试分层执行记录（§4.1 T1～T8）

| 层 | 结果 |
|---|---|
| T1 Unit | analysis 各模块单元测试（不变量违例/leader 全形态/bitvector-CHKB 对照/循环形态/13 类 IR 构造/Φ 放置穷举/三数据流实例/置信度合成/聚合规则/取消预算矩阵） |
| T2 Component | CFG Builder、Dominance+PostDom、LoopForest、Lifting、SSA、Def-Use、Dataflow Solver、TypePropagator 各组件级测试 |
| T3 Integration | analysis_corpus（27 样本状态全匹配）+ analysis_golden（10 份）+ m4_contract（10 项） |
| T4 Specification | §7 追踪矩阵；JRX-M3-001～011 §测试清单逐项映射 |
| T5 Differential | oracle I（dominance 双实现 + 80 随机 CFG）、oracle II（数据流双实现）、oracle III（SSA ground truth）——差分全 PASS |
| T6 Fuzz | 12 target（FZ-001～012）38.3M runs 零崩溃 |
| T7 Regression | M3 corpus + golden + regression 样本；M1/M2 corpus/golden/测试零回归 |
| T8 Performance | PERF S1～S7 归档 |

## 5. 质量门禁证据（提交 12 实测）

| 门禁 | 结果 |
|---|---|
| `cargo fmt --all -- --check` | PASS |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | PASS |
| `cargo test --workspace`（debug） | PASS：514 passed / 0 failed / 3 ignored |
| `cargo test --workspace --release` | PASS：514 passed / 0 failed / 3 ignored |
| `cargo doc --workspace --no-deps` | PASS |
| `cargo +1.88.0 check --workspace`（MSRV） | PASS |
| `python3 scripts/architecture-check.py` | PASS |
| `cargo deny --offline check` | PASS |
| `cargo audit --no-fetch --no-yanked` | PASS |
| M1/M2 全部测试不回归 | PASS（corpus/golden/差分/属性/contract 全绿） |

## 6. 交付物对照（§27，DEL-001～023）

| 编号 | 交付物 | 落点 | 状态 |
|---|---|---|---|
| DEL-001 | M3 Test Strategy | 本节 + §4 分层记录 | ✅ 提交 12 |
| DEL-002 | M3 Test Plan | M3 实施计划 Test Plan 节（每提交全门禁） | ✅ 计划批准 |
| DEL-003 | M3 Test Dataset | tests/corpus/m3/（27 样本 + manifest 溯源） | ✅ 提交 11 |
| DEL-004 | CFG Test Suite | cfg/cfg_builder 单测 + corpus M3-CFG-* 类目 | ✅ 提交 1–2 |
| DEL-005 | Exception-aware CFG Test Suite | M3-EXCEPTION 样本 + exceptional_cfg fuzz + handler 不变量 | ✅ 提交 2/11/12 |
| DEL-006 | Dominance Test Suite | dominance 单测 + oracle I + properties | ✅ 提交 3/11 |
| DEL-007 | Loop Analysis Test Suite | loop_ 单测（含 irreducible）+ corpus M3-LOOP-* | ✅ 提交 4/11 |
| DEL-008 | IR Lifting Test Suite | lifting 单测 + R-002 语料提升验证 + ir_lifter fuzz | ✅ 提交 5/12 |
| DEL-009 | SSA Test Suite | ssa 单测 + oracle III + 单定义不变量 | ✅ 提交 6/11 |
| DEL-010 | Def-Use Test Suite | defuse 单测 + 交叉校验 + properties | ✅ 提交 7/11 |
| DEL-011 | Dataflow Test Suite | dataflow 单测 + oracle II 三实例 | ✅ 提交 8/11 |
| DEL-012 | Type Analysis Test Suite | type_analysis 单测（merge/置信度/缺口） | ✅ 提交 9/11 |
| DEL-013 | Orchestration Test Suite | orchestration 单测（顺序/隔离/取消/聚合/幂等） | ✅ 提交 10/11 |
| DEL-014 | Specification Traceability Matrix | 本文 §7/§8 | ✅ 提交 12 |
| DEL-015 | Differential Test Suite | differential-analysis.sh + m3-differential-report.md | ✅ 提交 11 |
| DEL-016 | Fuzz Test Suite | fuzz/targets/ 12 target + m3-fuzz-report.md | ✅ 提交 12 |
| DEL-017 | Regression Corpus | tests/corpus/m3/ + tests/corpus/regression/（M3-DEF-001） | ✅ 提交 11/12 |
| DEL-018 | Performance Benchmark Suite | analysis_perf.rs + m3-performance-baseline.md | ✅ 提交 12 |
| DEL-019 | Determinism Test Suite | corpus 双跑一致 + golden 序列化稳定 + 排序不变量 | ✅ 提交 11 |
| DEL-020 | CI Quality Gate | ci.yml fuzz-smoke 扩至 22 target；九门禁本地全过 | ✅ 提交 12 |
| DEL-021 | M3 Acceptance Report | 本报告 | ✅ 提交 12 |
| DEL-022 | M4 Integration Contract Report | m3-m4-contract.md + m4_contract.rs（10 项） | ✅ 提交 12 |
| DEL-023 | M3 Known Limitations Register | 本文 §9 | ✅ 提交 12 |

## 7. JVMS 与算法追踪矩阵（DEL-014）

| 条目 | 规范/算法来源 | 实现 | 测试证据 |
|---|---|---|---|
| JVM-CFG-001 | JVMS 4.7.3 指令边界 | M1 boundary map + leader 对齐校验 | cfg_builder 边界目标拒绝测试 |
| JVM-CFG-002 | JVMS 2.6.4.1 / 4.7.3 异常表（区间半开 + first-match） | Exceptional Edge guard_range/catch_type=0→Throwable | m3_07/08/09 + TryCatch* + exceptional_cfg fuzz |
| JVM-CFG-003 | JVMS 6.5 分支目标 = 指令 opcode 偏移 | validate_target + CFG Validator | 非法目标诊断（M3-INVALID） |
| JVM-IR-001 | JVMS 6.5 操作数栈行为 | lifting 符号栈消费 M2 ResolvedStackEffect（禁 opcode 模式猜测） | lifting 单测 + R-002 语料验证 |
| JVM-IR-002 | JVMS 2.6.2 双槽 long/double | 双槽 producer 绑定 | lifting 双槽测试 |
| JVM-SSA-001 | Cytron et al. 1991（DF 放置）+ Cooper et al. pruned Φ | 使用点驱动的 pruned 放置 | ssa 单测 + oracle III |
| JVM-DOM-001 | Cooper–Harvey–Kennedy 2001（Lengauer-Tarjan 替代：迭代 bitvector） | dominance.rs CHKB bitvector | oracle I（双实现 + 80 随机 CFG） |
| JVM-DOM-002 | JVMS 无正常出口 → PostDom 未定义 | 虚拟 Exit + Unknown 降级 | post-dominance 边界测试 |
| JVM-LOOP-001 | JVMS + Aho/Lam/Weing/Pfingston（自然循环） | back edge 支配判定 + 反向可达并集 | loop_ 单测含 irreducible |
| JVM-DF-001 | JVMS 4.10 dataflow 约束框架 | worklist 定点 + meet-semilattice 声明 | dataflow 单测 + oracle II |
| JVM-TYPE-001 | JVMS 4.10.1.3 类型 merge | 复用 M2 merge_types/VerificationType | type_analysis merge/置信度测试 |
| JVM-EXEC-001 | jsr/ret（JSR 202 后弃用）| 全链 Unsupported（决策 7） | m3_14 + M2 同基线 |

## 8. §24 M4 集成验收映射

§24.1 输入清单：MethodAnalysisResult/CFG/IR/SSA/DefUse/Dominance/Loop/Dataflow/Type/SourceMapping/Diagnostics —— m4_contract.rs 十项测试逐项读取成功（类型路径与字段冻结）。

§24.2 场景矩阵证据：

| Test ID | 场景 | 证据 |
|---|---|---|
| M4-IT-001 | Complete 分析 | corpus Complete 类目 10 样本 |
| M4-IT-002 | Partial IR | lifting block Unsupported 路径 + TryFinallyNested |
| M4-IT-003 | Unsupported opcode | m3_14（jsr/ret）全链 Unsupported |
| M4-IT-004 | Unknown 类型 | 层级缺口样本 + TYPE-002 诊断 |
| M4-IT-005 | Uninitialized 对象 | type_analysis 排除未初始化对象测试 |
| M4-IT-006 | Exception Handler | handler Φ/异常边来源测试 |
| M4-IT-007 | Loop 结构 | LoopForest golden + properties |
| M4-IT-008 | Phi Node | ssa 单定义 + oracle III |
| M4-IT-009 | Missing Hierarchy | META 诊断 → Partial（TryCatch* 3 样本） |
| M4-IT-010 | Source Mapping | ir_values traceable 测试（m4_contract item4） |
| M4-IT-011 | Cancelled 分析 | cancellation_yields_partial_with_diagnostic |
| M4-IT-012 | Failed Stage | m3_15 + 失败隔离编排测试 |

§24.3 不变量 1–10：分别由 ssa.rs（identity/Φ edge）、ir.rs SourceMapping、type_analysis（confidence+provenance）、lifting（Unsupported 不伪装）、状态聚合（Partial≠Complete）、cfg EdgeKind::Exceptional 来源、serde 序列化（golden/双跑）、m4_contract（独立读取路径，不重算）覆盖。

## 9. 已知限制清单（DEL-023 / §23.4）

| 编号 | 影响阶段 | 描述 | 影响 | 处置 |
|---|---|---|---|---|
| KI-001（沿用） | 全部 | 远程 CI 未运行，三平台 Not Run | 验收 = 本地 Verified + Conditional Go | 推送后补证据转 Accepted |
| M3-KI-001 | 差分 | oracle 为仓库内独立实现 + 人工 ground truth，非外部工业工具 | 差异维度限于算法对照 | ASM/CFR 类对照登记为后续增强（不入依赖树） |
| M3-KI-002 | CFG/IR/SSA | jsr/ret 方法全链 Unsupported | ≤ major 50 含子例程方法无 SSA | 显式 CV-SEM-UNS 基线（与 M2 一致） |
| M3-KI-003 | PostDom | 无正常出口方法 PostDom Unknown | 下游不得断言 unreachable return | Contract §6 声明 |
| M3-KI-004 | Loop | Irreducible CFG 不消除直接建模 | M4 需走 goto/标签降级 | LoopForest.irreducible 显式标记 |
| M3-KI-005 | Lifting/Type | major≤49 与层级缺失方法语义阶段 Unsupported/Partial | 结构层仍 Complete 可消费 | 决策 7 + R-004 口径 |
| M3-KI-006 | Runtime | CancellationToken 为简化预演（非 TECH-009 Task Runtime） | 取消仅在阶段边界生效 | M5 应用层替换完整形态 |

## 10. 缺陷记录（M3 期间发现并修复）

1. **M3-DEF-001（fuzz FZ-001）**：build_cfg 对退化空 Code `end_index-1` 下溢 panic → checked_sub + Unsupported 诊断；regression 样本 + 防回归测试。
2. **M3-DEF-002（corpus 暴露）**：lifting 返回指令 lreturn/freturn opcode 映射互换（JVMS 6.5 0xad=lreturn）→ 修正映射。
3. **M3-DEF-003（golden 暴露）**：TypeProvenance 列表无界增长导致类型传播定点不收敛（hang）→ provenance 集语义（sort+dedup）。
4. **M3-DEF-004（properties 暴露）**：orchestration 丢失 lifting/SSA/loop/type 阶段诊断（Partial 未记录原因，违决策 2）→ 诊断按阶段归并。
5. **M3-DEF-005（golden 暴露）**：phi_index/per_value 非字符串键 map 无法 JSON 序列化 → 条目列表编码。
6. 早期提交中修复：CFG "entry 无入边"不变量过强（回跳 offset 0 合法）、bitvector meet 顺序、支配前沿停止条件、iconst 编码、switch 重复边等（详见各提交信息）。

## 11. 结论与 M4 准入

**M3 阶段验收结论：Verified（本地）+ Conditional Go；对照 §23.3 = AcceptedWithLimitations（限制均已登记 §9）。**

§23.2 十四项验收条件全部满足（§3），DEL-001～023 全部交付（§6），
M1/M2 全部资产零回归。正式 Accepted 待 KI-001 关闭。

M4（Java Source Recovery）准入条件已满足：
- M3→M4 冻结接口经 m3-m4-contract.md（九节）与 tests/m4_contract.rs（10 测试）验证；
- §24.2 十二场景全部具备证据映射（§8）；
- 不确定性传递约定（Partial/Unsupported/Unknown 消费规则）已写入 Contract §2，M4 不得将不确定性静默转为确定结论；
- SourceMapping 保证任何恢复语句可回溯原始字节码偏移。
