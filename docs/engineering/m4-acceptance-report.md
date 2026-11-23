# M4 Java Source Recovery — 工程验收报告

> 规范：`JRX-M4-012：Java Source Recovery 测试与验收规范` §23–§25。
> 范围：engine 内同步恢复管线（M4-A … M4-L）。异步编排、多输入、持久化、
> CLI/Desktop 接线属 M5。

## Environment

- 工具链：stable Rust（workspace `classveil-engine`，`#![forbid(unsafe_code)]`）。
- 门禁：`cargo fmt --all --check` / `cargo clippy --workspace --all-targets -- -D warnings`
  / `cargo test --workspace` / `scripts/architecture-check.py`。
- 语料：`tests/corpus/{java8,m2,m3,malformed,regression}`，golden：
  `tests/golden/recovery/`。

## Test Summary

| 目标 | 位置 | 结果 |
|---|---|---|
| 阶段单元 + 编排单测 | `src/recovery/**`（lib） | 686 passed / 0 failed |
| M4-J 编排 §22 | `src/recovery/orchestration.rs` tests（7） | pass |
| 语料 / golden / 属性 / 语义等价 | `tests/recovery_corpus.rs`（6） | pass |
| Fuzz / 鲁棒性 §18 | `tests/recovery_fuzz.rs`（3） | pass |
| M4→M5 契约 §26 | `tests/m5_contract.rs`（5） | pass |
| 性能基线 §19 | `tests/recovery_perf.rs`（1，`#[ignore]`） | pass（release） |
| 架构一致性 | `architecture-check.py` | PASS |

## Functional Coverage（M4-012 里程碑）

- M4-A 骨架 + Semantic Model + Adapter ✔
- M4-B Expression Recovery ✔ · M4-C Statement ✔ · M4-D Control Flow ✔
- M4-E Exception Structure ✔ · M4-F Variable & Scope ✔ · M4-G AST ✔
- M4-H Source Generation ✔ · M4-I Quality ✔ · M4-J Orchestration ✔
- M4-K Corpus/Golden/Property/Equivalence ✔ · M4-L Fuzz/Perf/Contract/验收 ✔

## Semantic Validation

- 整类字节码 → 源码端到端在 m3/java8 全语料上：无 panic、双跑字节一致
  （`corpus_recovery_terminates_and_is_deterministic`、
  `recovery_is_deterministic_across_runs`）。
- 控制流物化：loop→`while`、switch→`switch`、if→`if`、region 嵌套正确
  （`corpus_source_preserves_identity_and_is_structurally_balanced`：花括号平衡、
  类型名保留）。
- 统计由实际结果计算、聚合等于最差方法态（`corpus_summary_and_aggregate_follow_*`）。
- 语义等价为**结构化**判定，非文本相等（JRX-M4-ADR-114）。

## Regression

- 失败隔离（ADR-103）：抽象/native 方法 `Unsupported` 不阻断其它方法恢复。
- 取消 ≠ 失败（§8.4）：预取消令牌 → `Cancelled` 且 `result` 为空、带诊断。
- 畸形/回归输入（`malformed`、`regression`）只产生 `Failed`+诊断，绝不 panic。

## Performance

- m3/java8 全类恢复（release）：median ≈ 0.5 ms，P95 ≈ 0.7 ms，远低于 50 ms
  回归上限。详见 `m4-performance-baseline.md`。

## Known Limitations

- 表达式文本化以 `/* classveil: … */` 占位；完整字面量/变量名回流未闭合。
- `try/catch/finally` 的 catch 子句源码化未闭环（当前渲染 `try { … }`，
  相关方法标 `Partial`）。
- 多 Class 输入、嵌套/匿名类归属、Import 解析、Compilation-Unit 边界、
  差分反编译器对照、真实 `javac` 重编译等价 → 属 M5 / 后续项。

## 验收结论

M4 engine 内 12 个里程碑（M4-A…M4-L）实现、测试、门禁、契约与本报告全部完成；
所有可执行门禁通过。剩余项为已登记的 Known Limitations 与 M5 边界职责，
非 M4 验收缺口。M4 工程验收：通过。
