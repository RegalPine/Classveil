# M4 Fuzz / 鲁棒性报告

> 规范：`JRX-M4-012` §18。可执行门禁：
> `cargo test -p classveil-engine --test recovery_fuzz`。

## 输入类别（确定性、无 proptest/nightly）

| 类别 | 覆盖 | 用例数 |
|---|---|---|
| 单字节变异 | `java8/Minimal`、`m3/java8/LoopFor`、`m3/java8/TryCatchBasic` 逐字节 × {0x00,0xFF} | >100 |
| 前缀截断 | `m3/java8/TryCatchMulti` 每个偏移截断 | 全长度 |
| 伪随机缓冲 | xorshift64 定种子，半数为 CAFEBABE 魔数前缀 | 512 |

## 判定（§18.4 安全要求）

- 全部分支经完整编排器（parse → 分析 → 各恢复阶段 → AST → 生成 → 质量）。
- 断言：任意输入必返回结构化 `RecoveryOutcome`，**绝不 panic、绝不挂起**。
- `#![forbid(unsafe_code)]`：无内存不安全面。
- 非 `Complete` 结果必带诊断（Failure-visible）；`Failed` 仅出现在畸形输入。

## 结果

- `byte_mutations_never_panic` pass
- `truncations_never_panic` pass
- `pseudo_random_inputs_never_panic` pass

未发现可达 panic。定种子保证回归可逐字节复现。真实 `libFuzzer`/`afl` 语料
扩采属 CI 增强项（§22.2），非当前 M4 门禁缺口。
