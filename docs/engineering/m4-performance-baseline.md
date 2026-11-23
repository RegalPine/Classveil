# M4 性能基线

> 规范：`JRX-M4-012` §19。测量：
> `cargo test --release -p classveil-engine --test recovery_perf -- --ignored --nocapture`

## 场景

对 `tests/corpus/m3/java8/*.class`（10 个含循环/分支/异常的类）执行完整
字节码→源码恢复，每类取 20 次最短耗时为样本，`std::time::Instant` 计时，
无外部 bench crate（确定性计时，冻结决策）。

## 结果（本机 release，环境相关，仅供趋势）

| 指标 | 值 |
|---|---|
| 样本数 | 10（每类一项） |
| median | ≈ 0.52 ms |
| P95 | ≈ 0.67 ms |
| 回归上限（断言） | 50 ms |

结论：P95 远低于上限，无病态放大。上限用于在 CI 拦截 10×+ 级回归；绝对值
随机器浮动，故不断言精确数字，仅作趋势记录。

## 后续项（非 M4 门禁缺口）

- 大型 JAR / 全语料吞吐、单类多方法规模扩展曲线、内存峰值属 §19.2/§19.3
  扩展测量与 M5 并行调度基线。
