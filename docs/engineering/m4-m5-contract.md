# M4 → M5 契约（Java Source Recovery Engine ↔ Application）

> 状态：冻结。任何破坏本文所述表面的改动都需要新的 ADR（JRX-M4-012 §26、
> JRX-M4-011 §18.1）。回归由 `crates/classveil-engine/tests/m5_contract.rs`
> 锁定。

## 1. 职责边界

| 层 | 归属 | 职责 |
|---|---|---|
| Engine（M4） | `classveil-engine::recovery` | 单类字节码 → 语义模型 → AST → 源码 → 质量 → `RecoveryResult`。同步、确定性、无 IO。 |
| Application（M5） | `classveil-application` | 异步任务编排、方法/类并行调度、多输入 fan-in、缓存与增量、产物持久化、取消传播、CLI/Desktop 接线。 |

M4 只暴露**同步** `RecoveryOrchestrator`（ADR-101）。M5 负责把它放入异步执行
框架；M4 不 fork 线程、不做文件读取（输入以 `Vec<u8>` 传入）。

## 2. 冻结入口

```rust
pub trait RecoveryOrchestrator {
    fn recover(&self, request: &RecoveryRequest) -> RecoveryOutcome<RecoveryResult>;
}

pub fn recover_with_cancellation(
    request: &RecoveryRequest,
    cancellation: CancellationToken,
) -> RecoveryOutcome<RecoveryResult>;
```

`SyncRecoveryOrchestrator` 是 engine 内唯一的 V1 实现，`Default` 可构造，
携带一个 `CancellationToken`。

## 3. 冻结输入（§9）

```text
RecoveryRequest { request_id, inputs: Vec<RecoveryInput>, scope, options }
RecoveryInput   = ClassBytes(Vec<u8>)            // 文件/容器读取属 M5 适配器
RecoveryScopeDescriptor = Class | Methods
RecoveryOptions { target_java_version, continue_on_method_failure,
                  include_synthetic_methods, include_native_methods,
                  enable_quality_assessment, enable_source_map }
```

默认策略集中在 `RecoveryOptions::default()`，M5 不得各自重定义（§9.4）。

## 4. 冻结输出（§16）

```text
RecoveryResult {
  task_id, status: RecoveryStatus, scope,
  classes: Vec<ClassRecoveryResult>,
  compilation_units: Vec<CompilationUnitRecoveryResult>,
  diagnostics: Vec<RecoveryDiagnostic>,
  quality: Option<QualityAssessmentResult>,
  artifacts: Vec<RecoveryArtifactMetadata>,
  summary: RecoverySummary,
}
ClassRecoveryResult       { class_id, status, methods, source_artifact, diagnostics }
MethodRecoveryResult      { method_id, status, has_body, diagnostics }
CompilationUnitRecoveryResult { file_name, status, classes, source, diagnostics }
RecoveryArtifactMetadata  { id, kind: ArtifactKind }
ArtifactKind              = GeneratedSource | SourceMap | QualityReport   // 恰为 3
```

`RecoverySummary` 的每个计数都由实际逐方法/逐类结果计算，绝不预估（§16.5）。

## 5. 状态语义（§8）

`RecoveryStatus = Complete | Partial | Approximate | Unsupported | Failed | Cancelled`

终态映射 `RecoveryTaskState::from_status(status, warnings)`：

| `RecoveryStatus` | `RecoveryTaskState` |
|---|---|
| `Complete` | `Completed` / `CompletedWithWarnings` |
| `Partial` \| `Approximate` | `PartiallyCompleted` |
| `Unsupported` | `PartiallyCompleted`（能力边界，非失败） |
| `Failed` | `Failed` |
| `Cancelled` | `Cancelled` |

硬约束（§8.4）：`Cancelled ≠ Failed`、`ResourceLimited ≠ Unsupported`；
`RecoveryOutcome` 不变量：非 `Complete` 必带诊断；`result` 仅在无一致产物时缺失。

## 6. 错误通道

所有诊断走 `RecoveryDiagnostic{ stage, code, status, message }`，`code` 取自
`docs/engineering/error-codes.md` 登记的 `CV-RCV-*`。M5 只读 `code`/`stage`/
`message`，不依赖 engine 内部结构。

## 7. 已知限制（M5 不得误信）

- 恢复源码的**表达式**在 AST/生成阶段以 `/* classveil: ... */` 占位渲染；
  完整表达式文本化尚未回流到 `body.expressions` → `generator`。
- `try/catch/finally` 的 handler/catch 结构由 M4-E 阶段产出，但 M4-J 区域物化
  当前只把异常区渲染为 `try { … }`（无 catch 子句）；带 catch 的完整源码化在
  M4 后续项内闭环。受影响方法状态为 `Partial`（非 `Failed`）。
- 多输入、嵌套/匿名类归属、Import 解析、Compilation-Unit 边界推断属 M5。
