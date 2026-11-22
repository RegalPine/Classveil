# M2 Fuzz 执行报告

依据：JRX-M2-010 §15（FZ-001～010）、M2 实施计划冻结决策 11。
执行脚本：`scripts/test/fuzz.sh`（cargo-fuzz 0.13.1，nightly 1.97.0，独立于 stable workspace）。
本次执行覆盖 M2 新增 6 target（M1 4 target 已在 M1 验收中执行，见 m1-fuzz-report.md）。

## 1. 执行环境

| 字段 | 值 |
|---|---|
| 日期 | 2026-11-22 |
| 环境 | macOS 26.6.2，Apple M1（aarch64-apple-darwin） |
| 工具链 | cargo-fuzz 0.13.1 + nightly 1.97.0（`fuzz/` 经 workspace `exclude` 隔离） |
| 预算 | 每 target `-max_total_time=120` 秒（实际各 121s），`-timeout=10 -rss_limit_mb=2048` |
| 种子 | semantic_validation/stackmap_rebuild：`tests/corpus/m2/` 全部 class 样本；operand_stack/local_ops/type_compat/frame_transition：m2 corpus Code 字节体 + 随机模型构造（确定性播种） |

## 2. 执行结果

| Target | FZ 覆盖 | 运行次数 | 最终覆盖（cov/ft） | 语料库 | 崩溃 |
|---|---|---:|---|---|---|
| semantic_validation | FZ-009/010 | 1,301,837 | 5047 / 15947 | 1552 条 / 1049 KiB | 0 |
| operand_stack | FZ-002 | 505,512 | 329 / 2381 | 420 条 / 102 KiB | 0 |
| local_ops | FZ-003 | 771,233 | 192 / 1208 | 185 条 / 65 KiB | 0 |
| type_compat | FZ-004/005 | 126,953 | 550 / 3707 | 699 条 / 394 KiB | 0 |
| frame_transition | FZ-001/006 | 83,616 | 1706 / 7548 | 875 条 / 481 KiB | 0 |
| stackmap_rebuild | FZ-007/008 | 1,559,454 | 1274 / 3211 | 530 条 / 29 KiB | 0 |
| **合计** | FZ-001～010 | **4,348,605** | — | — | **0** |

- `fuzz/artifacts/` 六个 M2 target 目录均无任何崩溃/超时/OOM 样本；脚本以
  "fuzz gate complete: no crashes" 结束。
- 本次 fuzz 未发现新缺陷，无新增 regression 样本。
- M2 期间唯一真实分歧（ds010_stackmap 基本块边界帧）由 JDK 8 差分发现，
  经 JVMS 4.10.1 裁定为语料缺陷并已重生成（见 m2-differential-report.md
  裁定日志），非引擎缺陷。
- type_compat/frame_transition 吞吐较低（~1k exec/s）系随机模型构造 +
  兼容矩阵/帧传播路径较深所致，120s 预算内覆盖特征数（ft）仍持续增长后收敛。

## 3. 复现方式

```bash
scripts/test/fuzz.sh                 # 全部 10 target（M1 4 + M2 6），各 120s
FUZZ_BUDGET=30 scripts/test/fuzz.sh  # CI fuzz-smoke 等价预算
scripts/test/fuzz.sh semantic_validation operand_stack local_ops \
  type_compat frame_transition stackmap_rebuild   # 仅 M2 6 target
```

CI 侧 `.github/workflows/ci.yml` 的 `fuzz-smoke` Job 默认遍历 `fuzz/targets/`
全部 10 target（30s/target，nightly cron + 手动触发）；远程运行待 KI-001
关闭（当前仅落定义，Not Run）。

## 4. 结论

M2 六个语义 fuzz target 在约定预算（120s/target）内累计执行 4,348,605 次，
零崩溃、零超时、零 OOM，满足 JRX-M2-010 §15 与 §20.3 "Fuzz 测试达到项目
约定门槛" 的验收要求（本地证据；远程 CI 证据待 KI-001）。