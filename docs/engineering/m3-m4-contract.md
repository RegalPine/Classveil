# M3 → M4 Contract（冻结接口）

依据：JRX-M3-001 §12（facade 唯一公共入口）、M3 实施计划 M3-L 交付项。
状态：以下接口自 M3 验收提交起冻结；M4（源码恢复）只能消费这些 API，
不得要求 M3 新增语义能力或改动既有行为。任何改动须走新一轮 ADR。

所有类型位于 `classveil_engine::analysis`（engine 内逻辑模块，TECH-003
冻结 7-Crate 布局）。生命周期参数与错误类型从属 `analysis::error` /
`classfile::diagnostics`，M4 不得重定义。

## 1. Method Analysis Result API（`analysis::orchestration`）

| 项 | 冻结签名 |
|---|---|
| 入口 | `MethodAnalyzer::analyze_method(&ClassFile, &MethodInfo, &AnalysisOptions) -> MethodAnalysisResult` |
| 类级 | `MethodAnalyzer::analyze_class(&ClassFile, &AnalysisOptions) -> ClassAnalysisReport` |
| 结果 | `MethodAnalysisResult { method: String, status: AnalysisStatus, stages: Vec<StageOutcome>, cfg: Option<ControlFlowGraph>, dominance: Option<DominanceInfo>, post_status: AnalysisStatus, loops: Option<LoopForest>, ir: Option<MethodIR>, ssa: Option<SsaFunction>, def_use: Option<DefUseInfo>, dataflow: Option<DataFlowFacts>, types: Option<TypePropagationResult>, diagnostics: Vec<ClassDiagnostic> }` |
| 阶段 | `StageOutcome { stage: AnalysisStage, status: AnalysisStatus }`，`stages` 恒按 `STAGES` 9 项顺序完整发布（含 Skipped） |
| 类报告 | `ClassAnalysisReport { class, status, methods（声明序）, diagnostics }` |

保证：同一输入重复分析结果逐字节一致（确定性，计划决策 9）；
`cfg/ir/ssa` 为 `#[serde(skip)]` 的图对象，需要序列化时 M4 自行按
本节 API 提取。

## 2. 状态与不确定性契约（`analysis`根）

- `AnalysisStatus { Complete, Partial, Unsupported, Unknown, Failed, Skipped }`；
  聚合优先级 `Failed > Unsupported > Partial > Unknown > Complete > Skipped`，
  空集 → Skipped（`AnalysisStatus::aggregate`）。
- `AnalysisOutcome<T> { status, result, diagnostics, statistics }` 是所有
  阶段 API 的统一返回；预算耗尽/上游 Incomplete 永不发布 Complete。
- M4 消费规则：
  - `Complete`：可无条件消费；
  - `Partial`：可消费已发布部分产物，但恢复源码必须携带不确定性标注
    （对应诊断码经 `AnalysisDiagnosticContext` 的 stage 字段归属阶段）；
  - `Unknown`：禁止猜测填充，必须回退到上一致状态或使用显式占位；
  - `Unsupported`：能力边界（jsr/ret、major≤49 lifting、层级缺口），
    M4 必须给出面向用户的降级路径而非内部重试；
  - `Failed`：上游一致性失败，M4 不得基于该方法的任何产物生成源码；
  - `Skipped`：仅表示"未执行"，不得视为否定证据。
- 类型置信度 `TypeConfidence { Exact, Strong, Inferred, Conservative, Unknown }`
  与 `TypeProvenance` 集合是 M4 表达式类型还原的唯一依据；
  merge 永不提升置信度（JRX-M3-010 §12.4）。

## 3. CFG 查询 API（`analysis::cfg`）

`ControlFlowGraph`：`entry()/exit()/code_length()/blocks()/block(id)/
block_at_offset(offset)/edges()/edge(id)/succ_of(id)/pred_of(id)/
normal_successors(id)/exceptional_successors(id)/all_successors(id)/
all_predecessors(id)/normal_predecessors(id)/exceptional_predecessors(id)/
is_reachable(id)/reachable_blocks()/handler_blocks()/has_subroutine()/
block_count()/edge_count()/reverse_post_order()`。

- `BasicBlock { id, kind: BlockKind{Entry,Normal,Handler,Exit},
  start_offset, end_offset, instruction_range: (u32,u32), terminator }`；
- `BlockTerminator { kind: TerminatorKind, instruction_offset,
  target: Option<u32>, cases: Vec<u32> }`、`may_fall_through()`；
- `EdgeKind::Normal(NormalEdgeKind) | Exceptional(ExceptionalEdgeInfo)`；
  异常边携带 `guard_start/guard_end/handler_index/catch_type`，M4 还原
  try/catch/finally 结构必须区分两类边，禁止把异常边当普通分支。
- 图不可变；不变量违例在 `assemble` 即拒绝（`AnalysisError::InvariantViolation`）。

## 4. Method IR 与 SourceMapping API（`analysis::ir`、`analysis::lifting`）

- `MethodIR { cfg, values: Vec<IrValue>, blocks: Vec<IrBlock>, return_type }`；
- `IrBlock { id, lifted: Lifted, operations, terminator,
  terminator_source, stack_in, stack_out, locals_in, locals_out }`；
  `Lifted::{Lifted, Unsupported { reason }}` 逐块发布；未提升块不伪造
  语义（M3-006）；
- `IrValue { id: ValueId(u32), operation: IrOperation,
  result_type: Option<VerificationType>, source: SourceMapping }`；
- `IrOperation` 13 类表达（Constant/LocalLoad/LocalStore/Increment/
  Algebraic/Field/Call/Array/ObjectCreation/ExceptionFlow/Phi/BlockParam
  及 terminator）；
- `SourceMapping { bytecode_offset: u32, instruction_index: u32 }`：
  每个 IR 值可追溯回原始指令（M3-006 Exit Criteria 1）；M4 的行号/
  列定位还原必须以此为锚，不得假设指令一一对应。
- 生命周期：arena + u32 索引，值编号在同一 `MethodIR` 内稳定；跨方法
  编号无意义。禁止 M4 侧克隆后按指针身份比较。

## 5. SSA 查询 API（`analysis::ssa`、`analysis::defuse`）

- `SsaFunction { values: Vec<IrValue>, blocks: Vec<SsaBlock>,
  phi_index: BTreeMap<(BasicBlockId, SsaKey), ValueId> }`；
- `SsaBlock { id, phis, operations, terminator }`（phis 先于 operations）；
- `SsaKey::{Local(u16), Stack(usize)}`；异常边来源的 Φ incoming 仍按
  `(BasicBlockId, ValueId)` 表达，前驱身份即来源标记；
- `single_definition_holds()` 恒为 true 才会发布；
- `DefUseInfo`：`def_of(ValueId) -> Option<DefSite>`、
  `uses_of(ValueId) -> &[UseSite]`、`use_count(ValueId)`、
  `dead_values()`；`operands_of(&IrOperation)`/`terminator_operands`
  为公开的读操作数枚举；`build_def_use(&SsaFunction) ->
  Result<DefUseInfo, AnalysisError>` 自带一致性校验。

## 6. 结构分析 API（`analysis::dominance`、`analysis::loop_`）

- `compute_dominance(&CFG) -> Result<DominanceInfo, AnalysisError>`；
  `DominanceInfo { dominators: DominatorTree, frontier_normal,
  frontier_all }`；`DominatorTree::idom/dominates/strictly_dominates/
  dominated_by/children/rpo`；
- `compute_post_dominance(&CFG) -> AnalysisOutcome<PostDominatorTree>`；
  无正常出口 → status `Unknown`（M4 不得据此断言 unreachable return）；
- `analyze_loops(&CFG, &DominatorTree) -> AnalysisOutcome<LoopForest>`；
  `LoopForest { loops, parents, irreducible, irreducible_entries }`；
  `LoopInfo { loop_id, head, blocks, latches, exits, preheader,
  multiple_entries }`；loop_id 按 entry 偏移确定性分配；
- Irreducible CFG 不做 TSSA 消除直接建模：M4 遇到 `irreducible` 必须
  走 goto/标签降级路径。

## 7. 数据流与类型 API（`analysis::dataflow`、`analysis::type_analysis`）

- `Lattice`/`BlockTransfer` trait + `solve(&CFG, &T, &AnalysisLimits,
  &CancellationToken) -> AnalysisOutcome<DataflowResult<S>>`；
  `DataflowResult { entries, exits, iterations }`；M4 可注入自有域，
  但必须声明 meet 收敛保证并遵守同一预算（决策 8）；
- `DataFlowFacts { per_block: Vec<(u32 block, Vec<u32 defs>)>,
  iterations }` 是 orchestration 内置 reaching-definitions 摘要；
- `TypePropagator::propagate(&CFG, &SsaFunction, &dyn ClassHierarchy,
  &AnalysisLimits, &CancellationToken) ->
  AnalysisOutcome<TypePropagationResult>`；
  `TypePropagationResult { per_value: BTreeMap<u32, TypeState>,
  unresolved, confidence_profile, iterations }`；
  `TypeState { ty: VerificationType, confidence, provenance }`；
  层级缺口 → `Unknown` + META 诊断（R-004），M4 不得静默补类型。

## 8. 诊断与错误 API

- 阶段归属：`ClassDiagnostic` + `code_offset`（字节码偏移）为主渠道；
  `AnalysisDiagnosticContext { stage, block, … }` 附加方法/块上下文；
- CV-ANL-* 码表登记于 `docs/engineering/error-codes.md`，M4 新增面向
  用户消息时必须引用既有码，不得私改语义；
- 内部一致性错误 `AnalysisError`（`From<AnalysisError> for EngineError`
  已冻结）；取消 `CancellationToken`（阶段边界生效，Cancelled → Partial
  + `ANL_CAN_001`）。

## 9. 边界声明

- M4 不获得任何字节码解析或验证能力：一切输入模型以
  `classfile`（M1）与 `semantic`（M2）公共类型为准，M3 不提供绕过
  M2 verdict 的入口；
- 本契约不承诺源码恢复专用 API（如语句重排、修饰符推断）——那是 M4
  自身职责；M3 仅冻结以上只读事实层；
- `MethodAnalysisResult` 的字段追加（非改名/改型）视为兼容性演进，
  须附 M4 侧消费评审；任何字段语义变化须新 ADR。
