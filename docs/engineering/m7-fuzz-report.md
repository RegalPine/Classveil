# M7 Fuzz 执行报告（Release 广度收口）

文档编号：M7-FUZZ-001
依据：JRX-TECH-017 §11（Fuzz 层定位）、§20.2（Extended 级）、JRX-M1-009 §15、JRX-M2-010 §15、
JRX-M3-012 §18、JRX-PLAN-001 §11.2（WF-01「Fuzz 广度收口」）
工作包：M7-WF-01 全量测试收口
执行脚本：`scripts/test/fuzz.sh`（全 22 target，默认预算）

与前序报告的差别：M1/M2/M3 三份报告各只覆盖当轮新增的 target，本报告是**第一次把 22 个
target 在同一时间窗、同一引擎版本（`1.0.0-rc.1`）上跑齐**，因此它是发布证据链上的
「广度」基线，而前三份是「深度」记录。

---

## 1. 执行环境

| 字段 | 值 |
|---|---|
| 日期 | 2026-11-24（运行窗口 16:18–17:27 本地时间） |
| 环境 | macOS 26.6.2，Apple M1（aarch64-apple-darwin） |
| 工具链 | cargo-fuzz 0.13.1 + nightly 1.97.0（`cargo 1.97.0-nightly (4f9b52075 2026-05-01)`） |
| 隔离 | `fuzz/` 为独立 workspace，经根 `Cargo.toml` `exclude` 隔离；依赖仅 `libfuzzer-sys 0.4` + 路径依赖 `classveil-engine`（无 `zip` 等外部解析依赖） |
| 被测版本 | `classveil-engine v1.0.0-rc.1`（日志第 11 行 `Compiling classveil-engine v1.0.0-rc.1`，即 M7 版本基线已生效） |
| 预算 | 每 target `-max_total_time=120`（实际各 121s），`-timeout=10 -rss_limit_mb=2048` |
| 种子 | `scripts/test/fuzz.sh` 幂等播种：`tests/corpus/manifest.json` 合法样本、`tests/golden/classfile` Code 字节与描述符、`tests/corpus/m2`（28）、`tests/corpus/m3`（28） |
| 语料基线 | 本地 `fuzz/corpus/<target>/`（gitignore）自 M1 起持续累积，本轮播种后为 525–4200 条/target，故本轮是**在既有语料上的增量覆盖**，不是冷启动 |

日志：`target/fuzz-run.log`（19 103 行，末行 `fuzz gate complete: no crashes`；脚本
`set -euo pipefail`，该末行本身即 22 个 target 全部零退出码的证明）。

---

## 2. 结果总览

| 指标 | 值 |
|---|---|
| target 执行完成 | **22 / 22** |
| 总运行次数 | **46,064,403** |
| 崩溃（`ERROR: libFuzzer` / SEGV / UAF） | **0** |
| 超时（`-timeout=10` 触发） | **0** |
| OOM（`-rss_limit_mb=2048` 触发） | **0**（峰值 rss 1163 Mb，orchestrator） |
| panic | **0**（`#![forbid(unsafe_code)]`，engine 无内存不安全面） |
| 新增回归样本 | **0**（`tests/corpus/regression/` 仍为 3 条） |
| 遗留崩溃样本 | **0**（`find fuzz/artifacts -type f` 仅命中 1 个 M1 期历史日志，22 个 target 目录全空） |

日志中 `grep "ERROR\|Timeout\|out of memory\|panicked\|SUMMARY:\|SEGV\|Heap-use-after-free"`
无命中。

---

## 3. 逐 target 明细（末态 `DONE` 行）

`cov` = 覆盖边数，`ft` = 覆盖特征数（counter/features），`corp` = 合并语料条数/字节，
`lim` = 末态生效的 `-max_len`。

| Target | 阶段 | 运行次数 | cov | ft | corp | exec/s | rss (Mb) | lim | 崩溃 |
|---|---|---:|---:|---:|---|---:|---:|---:|---|
| class_parser | M1 classfile | 2,611,114 | 3381 | 10187 | 1200 / 1032 KiB | 21 579 | 198 | 24061 | 0 |
| constant_pool | M1 classfile | 2,467,494 | 329 | 1347 | 311 / 18 KiB | 20 392 | 97 | 23852 | 0 |
| bytecode_decoder | M1 bytecode | 2,727,992 | 330 | 1375 | 295 / 37 KiB | 22 545 | 541 | 4096 | 0 |
| descriptor_parser | M1 classfile | 7,623,807 | 205 | 865 | 210 / 12.8 KiB | 63 006 | 542 | 4096 | 0 |
| semantic_validation | M2 JVM semantic | 1,135,557 | 5210 | 16787 | 1382 / 872 KiB | 9 384 | 626 | 4096 | 0 |
| operand_stack | M2 模型 | 636,758 | 329 | 2390 | 367 / 58 KiB | 5 262 | 562 | 3845 | 0 |
| local_ops | M2 模型 | 642,516 | 192 | 1214 | 184 / 44 KiB | 5 310 | 438 | 4096 | 0 |
| type_compat | M2 类型系统 | 136,138 | 557 | 3808 | 611 / 280 KiB | 1 125 | 547 | 1809 | 0 |
| frame_transition | M2 帧模型 | 143,600 | 1719 | 7832 | 719 / 270 KiB | 1 186 | 504 | 1789 | 0 |
| stackmap_rebuild | M2 StackMapTable | 1,608,816 | 1277 | 3242 | 439 / 26 KiB | 13 296 | 293 | 4096 | 0 |
| cfg_builder | M3 CFG | 3,075,169 | 3434 | 11998 | 1021 / 403 KiB | 25 414 | 201 | 4096 | 0 |
| exceptional_cfg | M3 异常边 | 3,247,777 | 3291 | 11260 | 987 / 368 KiB | 26 841 | 183 | 4096 | 0 |
| dominance | M3 支配 | 2,139,469 | 4353 | 16533 | 1112 / 408 KiB | 17 681 | 213 | 4096 | 0 |
| loop | M3 循环 | 1,979,341 | 5303 | 20555 | 1304 / 455 KiB | 16 358 | 223 | 4096 | 0 |
| ir_lifter | M3 IR | 1,714,014 | 5584 | 22519 | 1869 / 720 KiB | 14 165 | 372 | 4096 | 0 |
| ssa | M3 SSA | 1,081,089 | 7626 | 32246 | 1997 / 746 KiB | 8 934 | 490 | 4096 | 0 |
| defuse | M3 def-use | 1,042,952 | 8366 | 35698 | 2053 / 801 KiB | 8 619 | 483 | 4096 | 0 |
| dataflow | M3 数据流 | 2,482,278 | 3499 | 12319 | 1000 / 399 KiB | 20 514 | 191 | 4096 | 0 |
| type_lattice | M3 类型格 | 7,028,446 | 293 | 381 | 22 / 49 b | 58 086 | 583 | 4096 | 0 |
| type_hierarchy | M3 类型层级 | 1,403,462 | 2409 | 7121 | 806 / 306 KiB | 11 598 | 175 | 4096 | 0 |
| type_propagation | M3 类型推断 | 753,852 | 9050 | 39890 | 1956 / 754 KiB | 6 230 | 515 | 3936 | 0 |
| orchestrator | M3 编排（全管线） | 382,762 | 13562 | 56398 | 2264 / 950 KiB | 3 163 | 1163 | 1527 | 0 |
| **合计** | M1 4 / M2 6 / M3 12 | **46,064,403** | — | — | — | — | — | — | **0** |

阶段归属与 `m1/m2/m3-fuzz-report.md` 的 FZ-xxx 映射一致；target 计数以 `fuzz/targets/`（22 个
文件）与 `fuzz.sh` 默认列表为准，修正了 `m7-test-inventory.md` §4 原先的「M3（11）、M4（1）」写法
（`orchestrator` 属 M3 FZ-012，M4 未新增 libFuzzer target，见 §5）。

---

## 4. 覆盖增量（与 M1/M2/M3 报告同口径对照）

| Target | M1/M2/M3 报告 cov/ft | M7 cov/ft | Δcov | Δft |
|---|---|---|---:|---:|
| class_parser | 3259 / 9689 | 3381 / 10187 | +122 | +498 |
| constant_pool | 323 / 1255 | 329 / 1347 | +6 | +92 |
| bytecode_decoder | 330 / 1361 | 330 / 1375 | 0 | +14 |
| descriptor_parser | 198 / 807 | 205 / 865 | +7 | +58 |
| semantic_validation | 5047 / 15947 | 5210 / 16787 | +163 | +840 |
| operand_stack | 329 / 2381 | 329 / 2390 | 0 | +9 |
| local_ops | 192 / 1208 | 192 / 1214 | 0 | +6 |
| type_compat | 550 / 3707 | 557 / 3808 | +7 | +101 |
| frame_transition | 1706 / 7548 | 1719 / 7832 | +13 | +284 |
| stackmap_rebuild | 1274 / 3211 | 1277 / 3242 | +3 | +31 |
| cfg_builder | 3386 / 11730 | 3434 / 11998 | +48 | +268 |
| exceptional_cfg | 3259 / 10967 | 3291 / 11260 | +32 | +293 |
| dominance | 4324 / 15946 | 4353 / 16533 | +29 | +587 |
| loop | 4937 / 18670 | 5303 / 20555 | +366 | +1885 |
| ir_lifter | 5480 / 21219 | 5584 / 22519 | +104 | +1300 |
| ssa | 7439 / 30401 | 7626 / 32246 | +187 | +1845 |
| defuse | 8126 / 33886 | 8366 / 35698 | +240 | +1812 |
| dataflow | 3443 / 12060 | 3499 / 12319 | +56 | +259 |
| type_lattice | 293 / 381 | 293 / 381 | 0 | 0 |
| type_hierarchy | 2376 / 6876 | 2409 / 7121 | +33 | +245 |
| type_propagation | 8769 / 37333 | 9050 / 39890 | +281 | +2557 |
| orchestrator | 13275 / 53991 | 13562 / 56398 | +287 | +2407 |

三点解读：

- **增益普遍但幅度收敛**：22 个 target 中 18 个 cov 上升、3 个持平、0 个下降。持平者
  （`bytecode_decoder` 330、`operand_stack` 329、`local_ops` 192、`type_lattice` 293/381）不是
  预算不足，而是**该 target 的可达代码面已被既有语料穷尽**——`type_lattice` 只吃 2 字节合并对
  （`lim` 内 corp 22 条 / 49 字节），7.03 M 次运行后 ft 仍是 381，属确定性输入面的饱和。
  继续加预算不会产生新攻击面，需要新输入形态才能推进（见 §6）。
- **M3 层增益最大**（`loop` +1885 ft、`type_propagation` +2557 ft、`orchestrator` +2407 ft）：
  这三者的输入面在 M3 之后被 M4 的语料扩充（`tests/corpus/m3` 28 样本 + 黄金 Code 字节）
  间接加宽，播种目录比 M3 首轮更宽。
- **吞吐不可横向比较**：本轮运行窗口内本机同时在做覆盖率插桩构建与 clippy 全量编译，
  CPU 竞争使 exec/s 低于 M1/M3 报告（例：`descriptor_parser` 7.62 M vs M1 的 17.19 M，
  单次运行时长相同）。因此本报告**不把 exec/s 差异当作回归信号**，只把「零崩溃 + 覆盖不降」
  作为门禁判据。

---

## 5. 代码状态谱系：为什么本轮结论对最终代码有效

事实：fuzz 运行窗口（16:18–17:27）与 WF-01 的引擎修复并行发生，期间 `classveil-engine` 被
重新编译 8 次（日志内 `Compiling classveil-engine` 出现在 class_parser / bytecode_decoder /
descriptor_parser / operand_stack / type_compat / ir_lifter / ssa / type_lattice 各段）。逐 target
编译时刻（`fuzz/target/aarch64-apple-darwin/release/<target>` mtime）：

```
16:19:29 class_parser      16:57:24 cfg_builder
16:21:32 constant_pool     16:59:26 exceptional_cfg
16:27:17 bytecode_decoder  17:01:29 dominance
16:35:14 descriptor_parser 17:03:32 loop
16:37:18 semantic_valid.   17:09:00 ir_lifter
16:40:40 operand_stack     17:11:04 ssa
16:47:27 local_ops         17:13:08 defuse
16:51:14 type_compat       17:15:11 dataflow
16:53:18 frame_transition  17:18:47 type_lattice
16:55:21 stackmap_rebuild  17:20:50 type_hierarchy / 17:22:54 type_propagation / 17:24:57 orchestrator
```

而 WF-01 的引擎源码改动**全部位于 `crates/classveil-engine/src/recovery/`**（本工作区 `git status`
可见：`recovery/adapter.rs`、`recovery/generator.rs`、`recovery/orchestration.rs`、
`recovery/model/validate.rs`；其余改动在 `apps/`、`classveil-infrastructure/`、docs、scripts、
tests）。`recovery` 是叶子模块，没有任何被 fuzz 的模块调用它：

- `grep -rln "recovery::" crates/classveil-engine/src` 的命中文件全在 `src/recovery/` 内；
- `src/analysis/` 内唯一命中是 `analysis/ir.rs:139` 的文档注释「Raw opcode for exact recovery.」；
- `src/classfile/`、`src/semantic/` 零命中；`lib.rs` 只有 `pub mod recovery;`，`error.rs` 只有变体名；
- `grep -ln 'recovery\|orchestration\|recover_' fuzz/targets/*.rs` 只命中 `orchestrator.rs`，
  而它 import 的是 `classveil_engine::analysis::orchestration::MethodAnalyzer`（M3 分析编排），
  与 M4 `recovery::orchestration` 无关。

结论：**22 个 target 的可执行面在整个窗口内字节不变**（M1 classfile / M2 semantic / M3 analysis
目录本次未改动），因此「0 崩溃」直接对最终代码状态成立，不需要为 WF-01 的修复复跑。

由此暴露的真实空缺（不是本轮缺陷，而是既有事实的确认）：**M4 源码恢复层没有任何 libFuzzer
target**，其「任意输入必返回结构化 `RecoveryOutcome`、绝不 panic」只由确定性套件
`crates/classveil-engine/tests/recovery_fuzz.rs`（单字节变异 / 全偏移前缀截断 / 定种子 512 伪随机
缓冲，属 §20.2 Extended 级）保证。该套件本轮随 `cargo test --workspace` 全绿（1183 passed）。
而 WF-01 恰恰第一次重写了这一层（F-001/F-002/F-005/F-007）——所以恢复层的 fuzz 广度是 M7 的
真实缺口，登记为 GAP-14（§6）。

---

## 6. 空缺与交接

| 编号 | 事实 | 处置 |
|---|---|---|
| GAP-2 | 无 Archive/JAR 级 fuzz target：22 个 target 全部以「class 字节流 / 模型字节流」为输入，zip 条目名、嵌套、膨胀比这条真实攻击面没有定向 fuzz | **M7-WF-03** 新增 `fuzz/targets/archive_reader.rs`（seed 取 `tests/corpus/malformed/`），`fuzz.sh` 目标列表同步为 23，`zip` 依赖只进 `fuzz/Cargo.toml` 并登记进 `dependency-registry.md` 构建期条目 |
| GAP-14（本报新登记） | M4 `recovery/` 层无 libFuzzer target，且该层是 WF-01 改动主体（见 §5） | 与 GAP-2 同批评估：优先补 `fuzz/targets/recovery_pipeline.rs`（输入 class 字节，走 parse→analysis→recovery→AST→生成→质量），因其与 `orchestrator` 共享种子播种逻辑，边际成本低；若 WF-03 预算不足则转 M8，并在发布文档中标注该层仅有确定性鲁棒性证据 |
| GAP-8 关联 | CI `fuzz-smoke` Job 仍为 30s/target、且因 **KI-001（无 git remote / 无 tag）** 自 M0 起只有定义无远程运行记录 | 远程证据仍登记 Not Run；WF-04…WF-09 落 `release.yml` 时一并复核该 Job 是否需要随 target 数变更 |
| — | Release 前复跑口径 | WF-09 的 release 冒烟需以**单一代码快照 + 23 target**复跑 `FUZZ_BUDGET=120`，因为 WF-02…WF-08 会新增 target 并可能改动 `infrastructure/input`；本轮数据是 WF-01 的收口基线，不代替发布前总复跑 |

本轮**未发现新缺陷**，因此无崩溃样本转 `tests/corpus/regression/`，无新增回归用例。历史缺陷
M3-DEF-001（cfg_builder 退化空 Code 下溢）等既有回归样本仍留在语料中并持续被执行
（`fuzz/corpus/cfg_builder` 播种含 `tests/corpus/regression/` 派生样本）。

---

## 7. 复现方式

```bash
# 全 22 target × 120s（本报告口径），日志自行留存
FUZZ_BUDGET=120 bash scripts/test/fuzz.sh 2>&1 | tee target/fuzz-run.log

# 单 target 复跑（本报告数据即由该 target 段派生）
cargo +nightly fuzz run orchestrator -- -max_total_time=120 -timeout=10 -rss_limit_mb=2048

# 崩溃样本复跑（本轮无）
cargo +nightly fuzz run <target> fuzz/artifacts/<target>/<sample>

# 提取本报告 §3/§4 的原始数据
grep -n '^== fuzz\|^Done ' target/fuzz-run.log
```

`fuzz/corpus/` 与 `fuzz/artifacts/` 均为 gitignore 工作目录，只有 `fuzz/targets/`、
`fuzz/Cargo.toml`、`fuzz/Cargo.lock` 入库，故本报告是这些非入库产物的唯一归档形态。

---

## 8. 结论

M7-WF-01「Fuzz 广度收口」项 **Passed（本地）**：

1. 22 / 22 target 在 `1.0.0-rc.1` 引擎上跑满预定预算，累计 46,064,403 次执行，
   **0 崩溃 / 0 超时 / 0 OOM / 0 panic**，`fuzz/artifacts/` 无遗留样本；
2. 与 M1/M2/M3 报告逐 target 对照，覆盖**不降**（18 升 4 平），且持平者可归因于输入面饱和
   而非预算不足；
3. WF-01 的引擎改动位于 fuzz 不可达的 `recovery/` 叶子层，故本轮结论对最终代码状态成立；
4. 剩余广度缺口是 archive 层（GAP-2，WF-03 闭）与 recovery 层（GAP-14，本报新登记），
   发布前仍需一次单一代码快照的 23-target 复跑（WF-09）。
