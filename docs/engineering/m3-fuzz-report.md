# M3 Fuzz 执行报告

依据：JRX-M3-012 §18（FZ-001～012）、M3 实施计划冻结决策 12。
执行脚本：`scripts/test/fuzz.sh`（cargo-fuzz 0.13.1，nightly 1.97.0，独立于 stable workspace）。
本次执行覆盖 M3 新增 12 target（M1 4 target、M2 6 target 已分别在 M1/M2 验收中执行）。

## 1. 执行环境

| 字段 | 值 |
|---|---|
| 日期 | 2026-11-23 |
| 环境 | macOS 26.6.2，Apple M1（aarch64-apple-darwin） |
| 工具链 | cargo-fuzz 0.13.1 + nightly 1.97.0（`fuzz/` 独立 workspace，不入产品依赖树） |
| 预算 | 每 target `-max_total_time=120` 秒（实际各 121s），`-timeout=10 -rss_limit_mb=2048` |
| 种子 | `tests/corpus/m3/` 全部 27 样本（synthetic + javac）播种 11 个 class 级 target；type_lattice 以 m3 样本相邻双字节对（确定性合成）播种 2 字节模型输入 |

## 2. 执行结果

| Target | FZ 覆盖 | 运行次数 | 最终覆盖（cov/ft） | 语料库 | 崩溃 |
|---|---|---:|---|---|---|
| cfg_builder | FZ-001 | 3,947,486 | 3386 / 11730 | 1037 条 / 411 KiB | 0（修复后复跑） |
| exceptional_cfg | FZ-002 | 4,221,705 | 3259 / 10967 | 1200 条 / 471 KiB | 0 |
| dominance | FZ-003/004 | 2,972,984 | 4324 / 15946 | 1338 条 / 545 KiB | 0 |
| loop | FZ-005 | 3,067,005 | 4937 / 18670 | 1503 条 / 566 KiB | 0 |
| ir_lifter | FZ-006 | 2,347,132 | 5480 / 21219 | 2311 条 / 947 KiB | 0 |
| ssa | FZ-007 | 1,386,145 | 7439 / 30401 | 2281 条 / 911 KiB | 0 |
| defuse | FZ-008 | 1,228,927 | 8126 / 33886 | 2292 条 / 932 KiB | 0 |
| dataflow | FZ-009 | 4,068,283 | 3443 / 12060 | 1256 条 / 544 KiB | 0 |
| type_lattice | FZ-010 | 11,885,012 | 293 / 381 | 23 条 / 51 KiB | 0（修复后复跑） |
| type_hierarchy | FZ-011 | 1,748,180 | 2376 / 6876 | 922 条 / 368 KiB | 0 |
| type_propagation | FZ-012a | 905,425 | 8769 / 37333 | 2239 条 / 914 KiB | 0 |
| orchestrator | FZ-012 | 535,860 | 13275 / 53991 | 2499 条 / 1118 KiB | 0 |
| **合计** | FZ-001～012 | **38,314,144** | — | — | **0** |

- `fuzz/artifacts/` 十二个 M3 target 目录最终无任何崩溃/超时/OOM 样本；
  脚本以 "fuzz gate complete: no crashes" 结束。

## 3. Fuzz 期间发现并修复的缺陷

1. **M3-DEF-001（引擎缺陷，cfg_builder）**：leader 分区对退化空 Code
   （零长度代码或空首块）执行 `end_index - 1` 减法下溢 panic。
   修复：`checked_sub` + `Unsupported` 诊断（CV-ANL-LIFT-002），不伪造图。
   最小复现样本入库 `tests/corpus/regression/fz_m3_cfg_builder_degenerate_code.class`
   （sha256 8d0b643a…ddbfb65），防回归测试
   `analysis_properties.rs::fuzz_regression_degenerate_code_is_rejected_not_panicking`。
2. **harness 缺陷（type_lattice target 自身）**：模型输入构造中 u8 加法
   溢出（byte=0xFE, i=5）。非引擎问题；target 改用 usize 算术后复跑通过。

## 4. 复现方式

```bash
# 全 22 target（M1 4 + M2 6 + M3 12），默认 120s/target
bash scripts/test/fuzz.sh
# 仅 M3 12 target
FUZZ_BUDGET=120 bash scripts/test/fuzz.sh cfg_builder exceptional_cfg \
    dominance loop ir_lifter ssa defuse dataflow type_lattice \
    type_hierarchy type_propagation orchestrator
# 单个崩溃样本复跑
cargo +nightly fuzz run <target> fuzz/artifacts/<target>/<sample>
```

CI（ci.yml `fuzz-smoke` Job）已扩至 22 target（30s/target，nightly schedule/
manual 触发）；远程运行证据待 KI-001 关闭后归档。
