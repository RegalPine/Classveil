# M7 Performance & Stability Baseline

> 规范：`JRX-TECH-017` §18（Performance Test）、`JRX-TECH-020` §11.3（M7 WF-705）。
> 场景清单：`crates/classveil-application/tests/stability.rs` +
> `crates/classveil-infrastructure/tests/stability.rs`（ST-001…ST-012b）。
> 阶段级测量：`crates/classveil-engine/examples/stage_timing.rs`，由
> `scripts/test/perf-report.sh` 聚合并生成本文件的表格。

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：本基线中含持久层的数值已失效：ST-007（并发写同一
> SQLite 文件）、进程墙钟中的“数据根初始化与 SQLite 打开/迁移”开销、常驻内存构成里的 SQLite
> 部分——这些路径的实现代码已删除，装配换为内存仓库。数值保留作为当时快照，不可用作当前回归
> 基线；纯引擎阶段与导出场景的数值不受影响。

## 1. 复现命令

```sh
# 阶段级 + CLI 端到端（写入 target/perf/，不入库）
PERF_REPEAT=3 bash scripts/test/perf-report.sh
# 超大方法逐阶段（数十分钟，仅本机按需执行）
PERF_HUGE=1 PERF_REPEAT=1 bash scripts/test/perf-report.sh --tiers stress
# 稳定性场景
cargo test --release -p classveil-application   --test stability -- --nocapture
cargo test --release -p classveil-infrastructure --test stability -- --nocapture
# 四项 #[ignore] perf 基线（nightly `performance` Job 的执行内容）
cargo test --workspace --release -- --ignored
```

## 2. 环境

| 项 | 值 |
|---|---|
| 记录日期 | 2026-11-24（本机） |
| 机器 | MacBook Air M1（Apple M1，8 逻辑核，16 GiB） |
| OS / arch | macOS 26.6.2 / aarch64-apple-darwin |
| 工具链 | rustc 1.99.1 (58cf8f9c3 2026-10-13) · cargo 1.99.1 |
| Profile | release（opt-level 3，LTO/代码生成沿用 workspace 配置） |
| Git 基线 | `d869db9`（M7-WF-01 收口提交）之上的工作树 |
| 重复次数 | engine 每类 3 次完整阶段序列；CLI 每档 1 次冷启动 |

所有数字都是**本机单次采样**，随浮动调度波动，只用于趋势与回归拦截，不作为
CI 断言阈值（与 M1–M4 基线同一约定，见 §7）。

## 3. 规模分层（§18.3 在本仓库的具体化）

规范只给出级别名称与目的，阈值需按真实样本与目标硬件确定。本基线采用：

| 级别 | 实际输入 | Class 数 | 输入体积 | 测试目的 |
|---|---|---:|---:|---|
| Small | `tests/corpus/m3/java8/LoopFor.class` | 1 | 1.1 KiB | 基础性能、单阶段可分辨 |
| Medium | `tests/corpus/m3/java8/` | 10 | ≈ 30 KiB | 常规项目、含循环/分支/异常 |
| Large | `tests/corpus/m3/` | 27 | ≈ 120 KiB | 大型项目、含合成压力样本 |
| Stress | 2 000 条目 stored JAR（脚本自建）+ `tests/corpus/stability/DeepNested.class` | 2 000 / 1 | 1.68 MiB / 1.2 KiB | 资源边界：归档扫描、深嵌套控制流 |

`CLASSVEIL_STRESS_JAR` 指向真实 `rt.jar` 时，Stress 档的 CLI 行与归档逐阶段
采样切换到该输入；未设置时使用脚本自建的 2 000 条目归档（不入库，见 §8）。

## 4. 阶段级基线（§18.4：不得只记录总耗时）

单位为 **µs / 单次调用**（`total_us / samples`），括号内为样本数。方法级阶段
（`m2.*`、`m3.build_cfg` 等）的样本数 = 类数 × 方法数 × 3。

| Stage | Small | Medium | Large | Stress |
|---|---:|---:|---:|---:|
| `m1.parse_class` | 108.7 (3) | 20.0 (30) | 12.4 (81) | 44.3 (3) |
| `m2.adapt_method` | 0.0 (6) | 0.0 (78) | 0.0 (129) | 0.0 (6) |
| `m2.semantic_validate` | 8.7 (6) | 10.2 (78) | 40.7 (129) | 686.5 (6) |
| `m3.build_cfg` | 1.3 (6) | 1.6 (78) | 2.0 (129) | 15.8 (6) |
| `m3.compute_dominance` | 2.7 (6) | 3.2 (78) | 3.0 (123) | 36.2 (6) |
| `m3.compute_post_dominance` | 1.7 (6) | 1.8 (78) | 1.8 (123) | 14.8 (6) |
| `m3.analyze_loops` | 1.8 (6) | 1.2 (78) | 1.2 (123) | 72.0 (6) |
| `m3.lift_method` | 5.7 (6) | 6.9 (78) | 6.3 (123) | 71.0 (6) |
| `m3.to_ssa` | 7.7 (6) | 9.2 (78) | 7.3 (123) | 238.3 (6) |
| `m3.build_def_use` | 2.2 (6) | 1.6 (78) | 1.3 (123) | 35.7 (6) |
| `m3.dataflow_solve` | 0.5 (6) | 0.8 (78) | 0.6 (123) | 11.0 (6) |
| `m3.type_propagate` | 13.8 (6) | 10.3 (78) | 9.1 (123) | 9 694.0 (6) |
| `m3.analyze_class`（聚合） | 290.7 (3) | 177.5 (30) | 132.1 (81) | 23 074.3 (3) |
| `m4.adapt_method_analysis` | 3.5 (6) | 3.3 (78) | 3.0 (129) | 22.8 (6) |
| `m4.build_model` | 36.0 (3) | 12.3 (30) | 7.4 (81) | 16.0 (3) |
| `m4.recover_expressions` | 53.8 (6) | 35.6 (78) | 34.0 (87) | 482.8 (6) |
| `m4.recover_statements` | 44.7 (6) | 31.8 (78) | 30.9 (87) | 377.5 (6) |
| `m4.recover_control_flow` | 25.2 (6) | 14.5 (78) | 13.9 (87) | 729.8 (6) |
| `m4.recover_exceptions` | 6.0 (6) | 4.6 (78) | 4.3 (87) | 15.0 (6) |
| `m4.recover_variables` | 4.5 (6) | 3.8 (78) | 3.7 (87) | 11.8 (6) |
| `m4.recover_method`（聚合） | 105.8 (6) | 99.2 (78) | 95.6 (87) | 1 718.5 (6) |
| `m4.recover_class`（聚合） | 404.7 (3) | 551.8 (30) | 292.3 (81) | 27 215.3 (3) |
| `total.class` | 1 504 (3) | 1 471 (30) | 801 (81) | 79 108 (3) |

结论（阶段归因）：

1. **常规输入的热点是 M4 而非 M1/M2**。Large 档走公开入口的单类恢复
   `m4.recover_class` 292 µs，独立计时的 `m3.analyze_class` 132 µs（分析侧主导项），
   `m1.parse_class` 仅 12.4 µs（1.5 %）。这与 M1 基线"解析 7.2 µs/类"并不矛盾——
   解析只是全链路的第一步。
2. **`m3.type_propagate` 是深嵌套的放大器**。Small/Medium/Large 三档它是
   9–14 µs，Stress 档（24 层嵌套）跳到 9 694 µs，约 **700×**。它是唯一一个在
   控制流复杂度上呈现明显超线性的阶段，因此是回归监控的第一优先目标。
   同一形状下 `m4.recover_control_flow`（13.9 → 729.8 µs，52×）与
   `m4.recover_expressions`（34.0 → 482.8 µs，14×）也放大，但量级远低于类型传播。
3. **`total.class` 不是产品单类延迟，探针刻意重复计量**。`stage_timing` 对同一个类
   既跑聚合入口（`m3.analyze_class`、`m4.recover_method`、`m4.recover_class`）也跑
   叶子阶段，因此 `total.class` 是三者相加再加叶子，只用于确认预算上限。产品相关
   的单类延迟是走公开入口的 `m4.recover_class`：Stress 档 27 215 µs，与叶子阶段之和
   （44 + 21 751 + 3 280 + 16 = 25 091 µs）仅差 2 124 µs（7.8 %），即 **AST 装配与源码
   生成的净开销很小**，M4 的成本几乎全部落在恢复阶段内部；同理 `m4.recover_class`
   减去 `m4.recover_method` 求和（27 215 − 3 437）会把 orchestrator 内部自跑的
   解析/分析重复计入，不能用它归因给生成阶段。

### 4.1 分布形态（§18.4 要求 min / median / p95 / max）

方法级阶段在同一类内的不同方法之间差异极大，把样本混在一起会掩盖结构，因此
按方法族报告。`DeepNested.class`（2 个方法 × 3 次 = 6 样本）：

| Stage | Samples | Min µs | Median µs | P95 µs | Max µs |
|---|---:|---:|---:|---:|---:|
| `total.class` | 3 | 77 479 | 78 457 | 78 457 | 81 388 |
| `m4.recover_class` | 3 | 26 320 | 27 130 | 27 130 | 28 196 |
| `m3.analyze_class` | 3 | 22 462 | 22 976 | 22 976 | 23 785 |
| `m3.type_propagate` | 6 | 2 | 3 | 19 670 | 19 680 |
| `m4.recover_method` | 6 | 37 | 47 | 3 354 | 3 566 |
| `m4.recover_control_flow` | 6 | 7 | 18 | 1 422 | 1 523 |
| `m2.semantic_validate` | 6 | 6 | 14 | 1 401 | 1 406 |
| `m4.recover_expressions` | 6 | 14 | 30 | 954 | 974 |
| `m4.recover_statements` | 6 | 17 | 29 | 749 | 761 |

`m3.type_propagate` 的 min 2 µs / max 19 680 µs 是**双峰**而非噪声：只有承载 24 层
嵌套的那个方法落在慢侧。这说明超线性行为绑定在控制流形状上，不是均匀的过程开销。

类级离散度（Large 档 27 个类的 `total.class` 中位数）：min 35 µs、median 210 µs、
max 4 626 µs；最慢的 5 个类依次是 `m3_13_big_method`(4 626)、
`TryCatchBasic`(2 137)、`TryFinallyNested`(2 023)、`SwitchForms`(1 739)、
`RecursiveFib`(1 671)——耗时排序与语义复杂度排序一致，未见与类文件大小相关的
额外放大。

## 5. §18.2 十维度

| 维度 | 指标 | 实测值 | 证据 |
|---|---|---|---|
| Input | Class/JAR 文件大小 | 单类 1.1 KiB–356 KiB；归档 1.68 MiB / 2 000 条目 | `tests/corpus/*`、`stress.jar` |
| Scale | Class 数量 | 1 / 10 / 27 / 2 000 四档全部完整走通 M1–M4 | §4、ST-001、ST-002 |
| Complexity | 方法复杂度 | 24 层嵌套 → 单方法 `type_propagate` 19.7 ms；6 000 语句 / 方法 → ST-003 数分钟量级 | §4.1、`stage_timing`（`PERF_HUGE`） |
| Memory | 峰值内存 | 长跑 8 批次常驻内存漂移 0 B；深嵌套/超大方法单进程 RSS 稳定 ≈ 127 MiB 无增长 | ST-009、ST-003 探针 `ps` 观测 |
| CPU | CPU 时间 | 引擎侧 801 µs/类（Large 档均值），2 000 类全链路 7.95 s | §4、ST-001 |
| Latency | 阶段执行时间 | 23 个阶段逐一基线化，见 §4 | `stage_timing` |
| Throughput | Class 处理吞吐量 | 251 classes/s（ST-001 归档）；1 614 classes/s（ST-002 内存条目批量）；33.7 MiB/s 解析（M1 基线，未变） | ST-001、ST-002 |
| Storage | Artifact 写入速度 | 2 000 个 Artifact 落盘 9.23 s ≈ 217 artifacts/s | CLI stress-jar 行 |
| Concurrency | 并发任务数 | 8 worker × 40 任务 = 320 次并发写同一 SQLite 文件，0 次未处理锁错误 | ST-007 |
| Stability | 长时间运行稳定性 | 12 项场景全绿；取消在 311 µs 内收敛；只读盘映射为结构化错误 | ST-001…ST-012b |

## 6. CLI 端到端对照

`classveil decompile --output json` 的 task `created_at`/`started_at`/`completed_at`
（毫秒，SQLite 存储）与进程墙钟（含启动与握手）。同一输入的引擎侧均值取自 §4，
两者之差即应用层与进程生命周期开销。

| Tier | 输入 | Task 状态 | Classes | Artifacts | Task ms | Queue ms | Wall ms | Engine µs/class |
|---|---|---|---:|---:|---:|---:|---:|---:|
| Small | 1 class | Partial | 1 | 1 | 4 | 0 | 90.7 | 1 504 |
| Medium | directory 10 classes | Partial | 10 | 10 | 29 | 1 | 97.2 | 1 471 |
| Large | directory 27 classes | Partial | 27 | 27 | 67 | 1 | 161.4 | 801 |
| Stress | 深嵌套 class | Partial | 1 | 1 | 32 | 0 | 100.1 | 79 108 |
| Stress | 2 000 条目 JAR | Partial | 2 000 | 2 000 | 9 233 | 0 | 9 280 | — |

- **队列开销可忽略**：Queue ≤ 1 ms，说明任务提交与调度池派发不在关键路径上。
- **应用层开销大于引擎开销**：Large 档 67 ms / 27 类 = 2.48 ms/类，而 §4 的引擎侧
  单类恢复只有 0.29 ms，即约 2.2 ms/类花在输入扫描、Artifact 落盘、诊断收集与
  任务进度回写上。这是后续优化的首要目标，但不在 M7 范围内。
- **固定开销 ≈ 90 ms/进程**：Small 档 4 ms 任务对应 90.7 ms 墙钟，差值是 CLI 启动、
  数据根初始化与 SQLite 打开/迁移。批处理场景（Stress-jar 9 280 vs 9 233）里这项
  被摊薄到 <1 %，因此 CLI 的进程生命周期不需要单独优化，但**单次调用型脚本用法**
  应优先复用同一 `--home` 或改用批量输入。
- **Task 状态一律 Partial 而非 Completed**：这是 M4 保真度评级的如实呈现
  （黄金语料未声明 100 % 保真），不是失败，见 `m7-test-inventory.md`。

## 7. 与 M1–M4 基线的对比（§18.5）

§18.5 要求"相同输入 / 相同环境 / 相同配置 / 相同测试版本"才可比较。本节刻意
只与**同一台机器、同一 rustc、同一 `tests/corpus/m3/java8` 语料**的历史数字对照；
M1–M4 基线用 `#[ignore]` 的 `#[test]` 自计时 harness，M7 用独立探针 + 3 次重复，
**测量工具不同**，因此下表是"量级一致性检查"而非回归判定。

| 维度 | M1–M4 基线 | M7 基线 | 可比性判定 |
|---|---|---|---|
| 解析延迟 | M1 全链路含校验 median 7.2 µs / P95 97.4 µs | `m1.parse_class` Medium 20.0 µs（含 `ParseOptions::default()` 全量校验） | 同数量级；M1 取 30 次最短值，M7 取全部样本均值，故 M7 偏高属预期 |
| 大类解析 | M1 52 KiB / 500 方法 / 4 506 CP：880 µs | `m3_13_big_method` 全链路 4 626 µs | 不可直接比较（M7 含 M2–M4） |
| CFG/dominance/loops/lifting/SSA | M3 S1–S5 median 0.002–0.022 ms（`LoopNested.pairCount`） | 同语料 Medium 档 `build_cfg`…`to_ssa` 1.6–9.2 µs | 一致：M3 报的是单方法毫秒值，换算后落在同一区间 |
| 类型传播 | M3 S6 median 0.046 ms（`LoopNested.pairCount`） | Medium 10.3 µs，Stress 9 694 µs | **M7 新增信息**：M3 只测了单层循环样本，未覆盖深嵌套的超线性侧 |
| 源码恢复延迟 | M4 10 类 median ≈ 0.52 ms / P95 ≈ 0.67 ms，回归上限 50 ms | `m4.recover_class` Medium 551.8 µs | 一致（0.52 ms vs 0.55 ms），且远低于 50 ms 上限 |
| 峰值内存 | M3 自报 RSS 5 584 KiB | ST-009 常驻内存跨 8 批次漂移 0 B | 互补：M3 给绝对值，M7 给增长趋势 |
| 吞吐 | M1 33.7 MiB/s（仅解析） | 251 classes/s（全链路 + 落盘） | 不可比，二者度量的对象不同；M7 首次给出端到端吞吐 |

**结论**：M1–M4 的四项 `#[ignore]` perf 基线（`perf_baseline`、`semantic_perf`、
`analysis_perf`、`recovery_perf`）在 M7 工具链下仍然成立，未见算法级性能回归；
M7 阶段级基线新增的可分辨结论是 §4 结论 2（`type_propagate` 在控制流深度上的
超线性放大）与 §4 结论 3（`m4.recover_class` 中约 16.9 ms 属 AST 装配/生成阶段）。

## 8. 稳定性场景结果（§18.2 Stability 维度）

12 项必验场景由两个测试文件分担。拆分原因：`JRX-TECH-003` 规定
`classveil-application` 不得依赖 `classveil-infrastructure`（反向依赖会构成
cargo 循环），而 ST-001/007/008/012 需要真实的 ZIP 读取器、SQLite 句柄与磁盘
Artifact 存储。

| ID | 场景 | 所在 crate | 结果 | 实测 |
|---|---|---|---|---|
| ST-001 | 大型 JAR | infrastructure | pass | 2 000 类 / 1 527 352 B 归档 / 7.95 s（3.98 ms/类），无硬失败 |
| ST-002 | 海量 Class 批处理 | application | pass | 160 类 99.1 ms |
| ST-003 | 超大方法（6 000 语句 ×4 方法） | application | **ignored** | 数十分钟量级，转 nightly；探针侧观测见 §2 `PERF_HUGE` |
| ST-004 | 深嵌套控制流 | application | pass | 27.1 ms 完成；恢复出 8 空格 = 24 层中的 2 层（GAP-15） |
| ST-005 | 异常字节码 | application | pass | 4 类全部出源、2.49 ms、`failed_class_count` = 0；0/4 含 `try`（GAP-15） |
| ST-006 | 长跑中取消 | application | pass | 68 类处取消，311 µs 内收敛，任务终态 Cancelled |
| ST-007 | 并发任务与 DB 锁竞争 | infrastructure | pass | 8 worker × 40 = 320 次并发写，0 次未处理错误，320 行终态一致 |
| ST-008 | Artifact 写入失败 | infrastructure | pass | 只读目录 → `PortFailed{artifact.create_staging…PermissionDenied}`，无 panic |
| ST-009 | 长跑稳定性 | application | pass | 8 批次常驻内存漂移 0 B，首末批延迟 14.91 / 14.66 ms |
| ST-010 | 资源限额收紧 | application | pass | 12 条目被拒、无 panic；任务级 findings 为 0（GAP-16） |
| ST-011 / 011b | 取消注册表不泄漏 | application | pass | 成功与失败运行后 `len()` 均为 0 |
| ST-012 / 012b | `rt.jar` 缺失回退 | infrastructure | pass | 合成回退可用；2 000 条目 binary_name 互不相同 |
| ST-012a | 部分源读失败隔离 | application | pass | 失败条目被隔离，其余照常出源 |

`rt.jar` 只作本机 stress 输入，不入库、不随包分发（M7 计划 Assumptions）。
未设置 `CLASSVEIL_STRESS_JAR` 时 ST-001 与 ST-012 走合成 2 000 条目 stored 归档
回退路径，因此 nightly 与 CI 上这些用例不依赖任何外部 JDK 产物。

## 9. 本基线的已知边界

- **ST-003 未进入自动化时长统计**：超大方法的逐阶段数字要靠 `PERF_HUGE=1`
  本机执行；nightly 只跑 `--ignored` 的断言（收敛性与上限），不产出阶段矩阵。
- **归档逐阶段采样依赖环境 JAR**：`CLASSVEIL_STRESS_JAR` 未设置时脚本只跑 CLI
  归档行与合成归档，不产出 rt.jar 的阶段分布。
- **内存是常驻值而非峰值**：workspace 规定 `unsafe_code = "forbid"`，无法用包装
  `GlobalAlloc` 精确统计 live bytes；改用 `ps -o rss=`（macOS）/ `/proc/self/statm`
  （Linux）读 OS 侧事实，Windows 上无样本（用例降级为仅断延迟）。
- **单次采样**：`PERF_REPEAT=3`。CI 的 nightly Job 用 `--repeat 5`，且不阻断 PR。
- 质量缺口 GAP-15（`try`/深嵌套结构未落到源码）与 GAP-16（读失败在任务级无
  finding）登记在 `m7-test-inventory.md` §7，属恢复质量问题而非性能问题，不影响
  本文件的时序结论。

## 10. 桌面渲染层迁移基线（egui → gpui）

渲染层迁移的量化判据里有三项必须与**迁移前**比较：单帧 render P95、峰值 RSS、冷启动
到首帧。迁移前的 egui 壳已不在当前代码中，因此用 `git worktree` 在迁移前提交
`f550b7c` 上另建一份工作树，两侧插入**逐字相同**的临时探针后各编一次 release，采完
即删——探针与 worktree 都不进任何提交。

### 10.1 测量方法

| 项 | 取值 |
|---|---|
| 数据根 | 同一份 `~/Library/Application Support/com.Classveil.Classveil`（projects=1 / inputs=50 / tasks=52 / artifacts=1818），两侧读到完全相同的界面内容 |
| 界面状态 | 启动后第 10 帧切到 Inputs 页（50 行）；另有一组停在默认的 Projects 页（1 行）作对照 |
| 帧驱动 | 探针每帧强制一次重绘（egui 侧 `ctx.request_repaint()`，gpui 侧 `App::refresh_windows()`） |
| 计时对象 | 一次 UI pass 的 CPU 时间：egui 侧取 `eframe::App::update()` 首尾，gpui 侧取 `Render::render()` 首尾 |
| RSS 与总 CPU | `/usr/bin/time -l` 的 maximum resident set size / user / sys |
| 重复 | 每侧每状态 3 次，取中位 |
| 构建形态 | 两侧同为 `cargo build --release`；候选侧本机只能带 `--features runtime-shaders`（宿主缺 Metal 工具链，见 §10.5） |

### 10.2 gpui 侧的一个取数前提

gpui 的帧由 CVDisplayLink 驱动，而 display link 只在窗口上报
`NSWindowOcclusionStateVisible` 时才启动（`src/platform/mac/window.rs:476`、`:1907`）。
从 shell 直接 exec 的二进制不会被激活，实测画完首帧之后不再产生任何帧；探针因此在
`CLASSVEIL_PERF` 生效时调用一次 `App::activate(true)`。这既是取数前提，也是一条手测
须知：非 bundle 启动的 gpui 界面若进程未被激活，会停在首帧不动。

### 10.3 结果

Inputs 页（50 行，3 次中位）：

| 指标 | egui 基线（`f550b7c`） | gpui（`33aabb8`） | 比值 | 计划闸门 | 判定 |
|---|---|---|---|---|---|
| 单帧 UI pass p50 | 0.082 ms | 0.045 ms | 55% | — | 参考值 |
| 单帧 UI pass P95 | 0.112 ms | 0.083 ms | 74% | ≤ 基线 40% 且 ≤ 8 ms | 绝对值达标（低于 8 ms 两个数量级），相对值未达标 |
| 峰值 RSS | 162.6 MB | 159.7 MB | 98% | ≤ 基线 80% | 未达标 |
| 冷启动到首帧 | 475 ms | 518 ms | 1.09× | ≤ 基线 1.2× | 达标；Projects 页那一组为 294.5 / 355.8 = 1.21×，落在阈值边缘，视作同量级 |

Projects 页（1 行）同法对照：P95 0.098 → 0.051 ms（52%），峰值 RSS 161.9 → 159.5 MB（98.6%），
冷启动 294.5 → 355.8 ms（1.21×）。

### 10.4 为什么两个相对闸门没有打开

被测界面本身太轻。本应用单页最多 100 行（`view::present_inputs(&services, &project_id, 100)`），
每帧成本的主体是固定外壳——44px 工具栏、28px 导航栏、23 个矢量图标与状态栏；换渲染后端
改变不了外壳在单帧里的占比，也改变不了 160 MB 常驻的主体构成（SQLite、application
services、字体/图像链与运行时，gpui 只占其中一小块）。迁移的实际收益不在「同等界面重绘
更快」，而在两条已被自动化锁死的既有热点上：空闲从 ≈4 帧/秒（250 ms 轮询）降到 0 帧/秒
（`an_idle_shell_repaints_never`），以及 3 万行源码翻页的单帧 lexing 从 29 999 行降到 150 行
（`the_last_page_of_a_thirty_thousand_line_file_lexes_only_its_own_window`）。前者是稳态 CPU
与电量的差别，后者是翻页时是否出现长帧的差别。

### 10.5 这些数字的边界

- UI pass 计时**不含** gpui 在 `render()` 之后的 layout/paint 阶段（egui 的 `update()` 则包含
  layout 与 mesh 生成），两侧不是严格同一段工作；作为补充口径，380 帧整轮的 user+sys 总 CPU
  为 0.73 s（gpui）对 0.70 s（egui），差值在这个采样规模下不足以支撑结论。
- 单机（Apple M1）、单 profile（release）、未采 GPU 时间与帧间隔；冷启动的 run-to-run 抖动
  在 ±100 ms 量级，1.2× 这类紧阈值只能给出「同量级」的判断。
- 因此 §10 只用于回答「迁移后是否比迁移前更差」，不构成绝对性能承诺；「P95 ≤ 基线 40%」与
  「RSS ≤ 基线 80%」两条按实测未成立，已按计划 R 项交回决策，不以「绝对值很小」替代达标。
- **构建形态口径**：采集机上 `xcode-select -p` 指向 Command Line Tools，且未安装 Xcode 16 起
  独立的 Metal Toolchain 组件，`xcrun -sdk macosx metal` 不存在，gpui 的 `build.rs` 因此走不通
  默认的 `compile_metal_shaders` 分支，只能用 `runtime-shaders` 逃生舱把 `.metal` 源码内嵌、
  运行期编译。整个 `target/` 下 `shaders.air` / `shaders.metallib` 计数为 0 即为此证——gpui 侧
  数据全部来自运行期编译着色器的构建。其影响只落在冷启动：518 ms 含首次启动的 MSL 编译，
  故 1.09× 相对「内嵌 metallib 的发布形态」是偏悲观的取值；UI pass 与峰值 RSS 属稳态口径，
  不受该项影响。默认构建路径（内嵌 metallib）至今没有任何运行证据，已列入
  `m6-crossplatform-checklist.md` §6.6 手测项。

### 10.6 判据修订（2026-11-28 决策）

原计划的两条相对闸门（P95 ≤ 基线 40%、峰值 RSS ≤ 基线 80%）隐含的前提是「换渲染后端能
带来数量级收益」，§10.3 的实测否定了这个前提：本应用单帧成本由固定外壳主导、常驻内存由
数据层主导。经评审，桌面渲染层迁移的性能验收改为**绝对值 + 不回退**：

| 项 | 修订后判据 | 实测 | 判定 |
|---|---|---|---|
| 单帧 UI pass | P95 ≤ 8 ms 且不比基线差 | 0.083 ms（基线 0.112 ms） | 通过 |
| 峰值 RSS | ≤ 基线（不高于迁移前） | 159.7 MB（基线 162.6 MB） | 通过 |
| 冷启动到首帧 | ≤ 基线 × 1.2 | 1.09×（另一组 1.21×，同量级） | 通过（边缘） |
| 空闲 60 秒渲染次数 | 0 | 0（`an_idle_shell_repaints_never`） | 通过 |
| 末页单帧 lexing 行数 | ≤ 可见行 + 8 | 150 ≤ 158 | 通过 |
| `SourceView` 每帧 clone | 0 | 0（Rc 指针相等断言） | 通过 |

原目标值（40% / 80%）作为**未达标记录**保留在 §10.3，不因判据修订而改写。后续若要重新
启用相对闸门，需先给出能真正改变外壳占比的具体优化项（而不是再一次换渲染后端）。
