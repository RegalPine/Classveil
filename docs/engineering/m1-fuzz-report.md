# M1 Fuzz 执行报告

依据：JRX-M1-009 §15、JRX-TECH-017 §11、M1 实施计划冻结决策 6。
执行脚本：`scripts/test/fuzz.sh`（cargo-fuzz 0.13.1，nightly 1.97.0，独立于 stable workspace）。

## 1. 执行环境

| 字段 | 值 |
|---|---|
| 日期 | 2026-11-22 |
| 环境 | macOS 26.6.2，Apple M1（aarch64-apple-darwin） |
| 工具链 | cargo-fuzz 0.13.1 + nightly 1.97.0（`fuzz/` 经 workspace `exclude` 隔离） |
| 预算 | 每 target `-max_total_time=120` 秒（实际各 121s），`-timeout=10 -rss_limit_mb=2048` |
| 种子 | `tests/corpus/` 全部合法样本（class_parser/constant_pool）；Golden Code 字节（bytecode_decoder）；Golden 描述符字符串（descriptor_parser） |

## 2. 执行结果

| Target | 运行次数 | 最终覆盖（cov/ft） | 语料库 | 崩溃 |
|---|---:|---|---|---|
| class_parser | 2,791,575 | 3259 / 9689 | 1275 条 / 1203 KiB | 0 |
| constant_pool | 3,942,198 | 323 / 1255 | 340 条 / 18 KiB | 0 |
| bytecode_decoder | 3,043,266 | 330 / 1361 | 304 条 / 40 KiB | 0 |
| descriptor_parser | 17,186,610 | 198 / 807 | 222 条 / 12.5 KiB | 0 |
| **合计** | **26,495,649** | — | — | **0** |

- `fuzz/artifacts/` 无任何崩溃/超时/OOM 样本；脚本以 "fuzz gate complete: no crashes" 结束。
- 本次 fuzz 未发现新缺陷，无新增 regression 样本。
- M1 期间唯一真实缺陷 M1-DEF-001（LVT 范围诊断 u16 加法溢出）由确定性变异测试
  （`tests/mutation.rs` length 轰炸）发现，已修复并归档
  `tests/corpus/regression/lvt_scope_overflow.class`（见 regression/README.md）。

## 3. 复现方式

```bash
scripts/test/fuzz.sh                 # 全部 4 target，各 120s
FUZZ_BUDGET=30 scripts/test/fuzz.sh  # CI fuzz-smoke 等价预算
```

CI 侧 `.github/workflows/ci.yml` 已定义 `fuzz-smoke` Job（nightly cron + 手动触发，
30s/target）；远程运行待 KI-001 关闭（当前仅落定义，Not Run）。

## 4. 结论

M1 安全门槛之 Fuzz 项 **Passed（本地）**：达到预定执行预算，无未修复 Panic，
无崩溃样本遗留。