# JRX-M3-009：Data Flow Analysis Framework 规范

- **规范编号**：JRX-M3-009
- **规范名称**：Data Flow Analysis Framework 规范
- **所属系列**：JRX-M3 — IR & Analysis
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：
  - JRX-M3-002《Control Flow Graph 与 Basic Block 模型规范》
  - JRX-M3-003《CFG 构建与异常控制流规范》
  - JRX-M3-004《Dominance 与 Post-Dominance 分析规范》
  - JRX-M3-005《Loop Analysis 与自然循环规范》
  - JRX-M3-006《Method IR 与指令提升规范》
  - JRX-M3-007《SSA 与 Phi Node 规范》
  - JRX-M3-008《Def-Use 与 Use-Def Chain 规范》
- **后续规范**：
  - JRX-M3-010《JVM 类型传播与类型分析规范》
  - JRX-M3-011《Method Analysis Orchestration 与结果模型规范》
  - JRX-M3-012《M3 测试与验收规范》

---

## 1. 目的

本规范定义 Classveil 的通用 Data Flow Analysis Framework。

数据流分析通过 CFG 中节点和边之间的信息传递，计算程序状态在不同控制流位置上的变化。

主要目标：

1. 建立统一的数据流分析模型。
2. 定义 Forward Analysis 和 Backward Analysis。
3. 定义 May Analysis 和 Must Analysis。
4. 建立 Dataflow Lattice。
5. 定义 Transfer Function。
6. 定义 Meet Operator。
7. 定义 Worklist Algorithm。
8. 定义 Fixed-point Computation。
9. 支持 Normal Edge 和 Exceptional Edge。
10. 建立统一的 Analysis Result、Diagnostic 和 Convergence 状态。
11. 支持 Cancellation、Resource Budget 和确定性执行。
12. 为类型传播、常量分析、活跃变量分析等提供可复用基础。

本规范不直接定义某个具体分析算法的全部语义。

具体分析包括：

- Live Variable Analysis。
- Reaching Definitions。
- Available Expressions。
- Constant Propagation。
- Type Propagation。
- Nullness Analysis。
- Uninitialized Value Analysis。

这些算法由后续专项规范定义。

## 2. 核心设计原则

### 2.1 通用框架与具体分析分离

Data Flow Framework 只负责：

- 状态传播。
- 状态合并。
- Worklist 调度。
- 固定点计算。
- 资源限制。
- 结果验证。

具体分析负责：

- Domain 定义。
- Lattice 定义。
- Transfer Function。
- Meet Operator。
- 初始状态。
- 边状态转换规则。

### 2.2 不可变输入

分析输入包括 CFG、Method IR、SSA 和 Def-Use Index。

分析执行不得修改这些输入。

分析结果必须作为独立派生对象保存。

### 2.3 正确性优先

不得为了缩短计算时间而静默跳过必要节点。

如果资源不足、迭代超限或输入不完整，必须明确返回 Partial、Unsupported 或 Failed。

### 2.4 确定性

同一输入、相同配置和相同分析算法应产生确定性结果。

### 2.5 异常控制流一等公民

分析框架必须能够根据具体分析策略选择正常边、异常边或两者。

不得默认所有分析都使用相同的异常边策略。

---

## 3. 总体架构

```mermaid
flowchart TD
    A["Validated CFG / SSA / IR"] --> B["Analysis Input Adapter"]
    B --> C["Analysis Domain"]
    C --> D["Lattice"]
    D --> E["Transfer Function"]
    E --> F["Meet Operator"]
    F --> G["Worklist Scheduler"]
    G --> H["Fixed-point Engine"]
    H --> I["Edge State Store"]
    I --> J["Analysis Result"]
    J --> K["Result Validator"]
    K --> L["Published Analysis"]
```

### 3.1 组件职责

| 组件 | 职责 |
|---|---|
| Analysis Input Adapter | 统一适配 CFG、IR、SSA |
| Analysis Domain | 定义分析状态的数据结构 |
| Lattice | 定义状态偏序、Top、Bottom |
| Transfer Function | 定义节点状态转换 |
| Meet Operator | 合并多条控制流路径的状态 |
| Edge Transfer | 定义边上的状态转换 |
| Worklist Scheduler | 管理待处理节点 |
| Fixed-point Engine | 计算稳定状态 |
| Edge State Store | 保存边状态 |
| Analysis Result Builder | 组织分析结果 |
| Analysis Validator | 检查结果完整性和一致性 |
| Analysis Diagnostics | 输出分析诊断 |

### 3.2 输入模型

框架支持三种主要输入视图：

| 输入 | 用途 |
|---|---|
| CFG | 基于 Basic Block 的分析 |
| Method IR | 基于 IR Operation 的分析 |
| SSA | 基于 SSA Value 的分析 |

具体分析必须声明所依赖的输入视图。

不能在同一个分析中隐式混合不同层次的状态语义。

---

## 4. Data Flow Analysis 模型

### 4.1 分析图

设控制流图：

\[
G=(V,E)
\]

其中：

- \(V\)：Basic Block 集合。
- \(E\)：控制流边集合。

边集合：

\[
E=E_N\cup E_X
\]

其中：

- \(E_N\)：Normal Edges。
- \(E_X\)：Exceptional Edges。

### 4.2 节点状态

对每个 Basic Block 定义：

- \(IN[B]\)：Block 输入状态。
- \(OUT[B]\)：Block 输出状态。

### 4.3 边状态

为准确表达异常和正常控制流，框架还定义：

- \(EDGE[e]\)：通过特定边传递的状态。

对于普通边：

\[
EDGE[e]=EdgeTransfer(e,OUT[B])
\]

对于异常边：

\[
EDGE[e]=ExceptionalTransfer(e,ExceptionInputState)
\]

不能无条件使用正常 Block Exit State 作为异常边输入。

### 4.4 Forward Analysis

Forward Analysis 沿 CFG 正向传播。

```text
Predecessor
    |
    v
Current Block
    |
    v
Successor
```

基本关系：

\[
IN[B]=\bigwedge_{e\in PredEdges(B)}EDGE[e]
\]

\[
OUT[B]=Transfer_B(IN[B])
\]

其中 \(\bigwedge\) 表示具体分析定义的 Meet Operator。

### 4.5 Backward Analysis

Backward Analysis 沿 CFG 反向传播。

```text
Predecessor
    |
    ^
    |
Current Block
    ^
    |
Successor
```

基本关系：

\[
OUT[B]=\bigwedge_{e\in SuccEdges(B)}EDGE[e]
\]

\[
IN[B]=Transfer_B(OUT[B])
\]

这里的 IN 和 OUT 是相对于基本块执行方向定义的标准数据流状态，不代表算法一定沿同一方向访问节点。

### 4.6 Edge Transfer

部分分析需要在 CFG Edge 上执行转换。

例如：

- Phi Node 在不同前驱边上的输入选择。
- Branch Condition 产生的路径约束。
- Exception Handler 的异常对象初始化。
- Switch Case 的条件约束。

框架必须允许定义 Edge Transfer Function。

---

## 5. Forward / Backward Analysis

### 5.1 Direction

```rust
pub enum AnalysisDirection {
    Forward,
    Backward,
}
```

### 5.2 Forward Analysis 规则

Forward Analysis：

1. 从入口节点开始。
2. 计算 Block 输入状态。
3. 执行 Transfer Function。
4. 计算边状态。
5. 更新后继节点。
6. 直到达到固定点或终止条件。

### 5.3 Backward Analysis 规则

Backward Analysis：

1. 从出口节点开始。
2. 计算 Block 输出状态。
3. 执行反向 Transfer Function。
4. 计算前驱边状态。
5. 更新前驱节点。
6. 直到达到固定点或终止条件。

### 5.4 Direction 不等于算法语义

Direction 只决定传播方向。

它不自动决定：

- Lattice 偏序。
- Top 与 Bottom。
- Meet 或 Join。
- 初始状态。
- 收敛方向。

这些必须由具体 Analysis Specification 定义。

---

## 6. May / Must Analysis

### 6.1 May Analysis

May Analysis 用于计算：

某个事实是否可能在某条路径上成立。

典型场景：

- Reaching Definitions。
- Live Variables。
- 可能抛出异常的路径信息。

典型合并策略为 Union：

\[
IN[B]=\bigcup_{P\in Pred(B)}OUT[P]
\]

### 6.2 Must Analysis

Must Analysis 用于计算：

某个事实是否在所有相关路径上成立。

典型场景：

- Available Expressions。
- 所有路径均成立的条件。
- 满足特定安全前提的分析。

典型合并策略为 Intersection：

\[
IN[B]=\bigcap_{P\in Pred(B)}OUT[P]
\]

### 6.3 May / Must 不决定传播方向

May / Must 与 Forward / Backward 是两个独立维度。

| 组合 | 说明 |
|---|---|
| Forward + May | 正向可能性分析 |
| Forward + Must | 正向必然性分析 |
| Backward + May | 反向可能性分析 |
| Backward + Must | 反向必然性分析 |

### 6.4 必须明确初始状态

Must Analysis 和 May Analysis 的初始化不能仅凭名称推断。

具体分析必须声明：

- Entry Boundary Condition。
- Exit Boundary Condition。
- Initial Node State。
- Unreachable Node State。
- Empty Predecessor / Successor 处理规则。

---

## 7. Dataflow Lattice

### 7.1 目的

Dataflow Lattice 用于描述分析状态之间的偏序关系和合并操作。

### 7.2 基本模型

```rust
pub trait DataflowDomain {
    type State: Clone + Eq;

    fn bottom(&self) -> Self::State;

    fn top(&self) -> Self::State;

    fn leq(
        &self,
        left: &Self::State,
        right: &Self::State,
    ) -> bool;

    fn meet(
        &self,
        left: &Self::State,
        right: &Self::State,
    ) -> Self::State;
}
```

### 7.3 偏序

记：

\[
a\sqsubseteq b
\]

表示状态 a 不大于状态 b。

具体偏序方向由 Domain 定义。

### 7.4 Top

Top 表示当前分析格中的最大元素。

它不等同于：

- Java Object。
- Unknown Java Type。
- 无效状态。
- 分析失败。

### 7.5 Bottom

Bottom 表示当前分析格中的最小元素。

它不等同于：

- 空指针。
- Java null。
- 未初始化变量。
- 空字符串。

### 7.6 Meet

Meet 必须满足具体格定义的代数性质。

对于两个元素 a、b：

\[
a\wedge b
\]

必须是它们的最大下界。

### 7.7 Join

部分分析需要 Join 操作。

```rust
pub trait JoinDomain: DataflowDomain {
    fn join(
        &self,
        left: &Self::State,
        right: &Self::State,
    ) -> Self::State;
}
```

不能默认 Meet 与 Join 使用同一实现。

### 7.8 Lattice 验证

必须通过测试验证：

- Reflexivity。
- Antisymmetry。
- Transitivity。
- Meet Correctness。
- Join Correctness（如果实现）。
- Idempotence。
- Commutativity。
- Associativity。

### 7.9 有限高度与收敛

有限高度 Lattice 在满足单调 Transfer Function 等条件时，可通过有限次状态更新达到固定点。

如果 Domain 允许无限高度状态，必须额外提供：

- Widening。
- Iteration Budget。
- Convergence Strategy。

V1 不要求支持任意无限高度抽象域。

---

## 8. Transfer Function

### 8.1 定义

Transfer Function 描述程序执行某个 Block 或 Operation 后，分析状态如何变化。

Forward：

\[
OUT[B]=F_B(IN[B])
\]

Backward：

\[
IN[B]=F_B(OUT[B])
\]

### 8.2 接口

```rust
pub trait TransferFunction<D: DataflowDomain> {
    fn transfer(
        &self,
        block: &AnalysisBlock,
        input: &D::State,
    ) -> Result<D::State, TransferError>;
}
```

### 8.3 Operation-level Transfer

部分分析需要逐条 IR Operation 处理。

```rust
pub trait OperationTransfer<D: DataflowDomain> {
    fn transfer_operation(
        &self,
        operation: &SsaOperation,
        state: &D::State,
    ) -> Result<D::State, TransferError>;
}
```

### 8.4 Block Transfer

Block Transfer 按 Operation 顺序执行。

Forward：

\[
F_B=f_n\circ f_{n-1}\circ \dots \circ f_1
\]

Backward：

\[
F_B=f_1\circ f_2\circ \dots \circ f_n
\]

其中 Backward 实现必须按逆序遍历 Block 内 Operation。

### 8.5 Transfer Function 约束

必须满足：

1. 输入状态不可被修改。
2. 返回新状态。
3. 不执行目标字节码。
4. 不依赖运行时外部副作用。
5. 对相同输入保持确定性。
6. 在适用的 Lattice 上满足单调性。
7. 错误必须可诊断。
8. 支持资源预算和取消。

---

## 9. Meet Operator

### 9.1 定义

Meet Operator 将多个控制流路径的状态合并为一个节点状态。

### 9.2 前驱合并

Forward Analysis：

\[
IN[B]=\bigwedge_{e\in PredEdges(B)}EDGE[e]
\]

### 9.3 后继合并

Backward Analysis：

\[
OUT[B]=\bigwedge_{e\in SuccEdges(B)}EDGE[e]
\]

### 9.4 Edge-aware Meet

```rust
pub trait MeetOperator<D: DataflowDomain> {
    fn merge(
        &self,
        states: &[D::State],
    ) -> Result<D::State, MeetError>;
}
```

如果分析需要知道状态来源，应使用带 EdgeId 的输入：

```rust
pub struct IncomingState<S> {
    pub edge: EdgeId,
    pub source: SsaBlockId,
    pub state: S,
}
```

### 9.5 无输入节点

无前驱或无后继节点的状态必须由具体分析定义。

框架不得无条件把空集合 Meet 定义成 Top 或 Bottom。

### 9.6 多重边

多个 Edge 即使来自同一 Block，也不能在未经语义判断的情况下折叠。

例如：

- Conditional True 和 False。
- Switch Case。
- Normal Edge 和 Exceptional Edge。

---

## 10. Worklist Algorithm

### 10.1 目的

Worklist 负责管理需要重新计算的数据流节点。

### 10.2 数据结构

```rust
pub struct Worklist {
    queue: VecDeque<SsaBlockId>,
    queued: HashSet<SsaBlockId>,
}
```

### 10.3 初始化

初始化策略由分析方向决定：

- Forward：从入口或受影响节点开始。
- Backward：从出口或受影响节点开始。

对存在多个入口、多个出口的分析，必须明确虚拟 Entry/Exit 的处理方式。

### 10.4 Forward Worklist

```text
initialize(entry_blocks)

while worklist not empty:
    block = pop()

    in_state = merge_predecessor_edges(block)
    out_state = transfer(block, in_state)

    if state_changed(out_state):
        publish(block, in_state, out_state)

        for edge in selected_successor_edges(block):
            edge_state = edge_transfer(edge, out_state)
            update_edge_state(edge, edge_state)

            if target_state_changed(edge):
                enqueue(target(edge))
```

### 10.5 Backward Worklist

```text
initialize(exit_blocks)

while worklist not empty:
    block = pop()

    out_state = merge_successor_edges(block)
    in_state = backward_transfer(block, out_state)

    if state_changed(in_state):
        publish(block, in_state, out_state)

        for edge in selected_predecessor_edges(block):
            edge_state = backward_edge_transfer(edge, in_state)

            if source_state_changed(edge):
                enqueue(source(edge))
```

### 10.6 去重

同一个 Block 同时存在于 Worklist 时，只保留一个待处理实例。

### 10.7 Worklist 策略

```rust
pub enum WorklistStrategy {
    Fifo,
    ReversePostOrder,
    PostOrder,
    Priority,
}
```

默认策略：

- Forward：ReversePostOrder。
- Backward：PostOrder。

Priority 只作为后续可选优化，不属于 V1 必须能力。

不同策略不得改变最终正确固定点。

---

## 11. Fixed-point Computation

### 11.1 固定点定义

当所有节点状态满足分析方程，且继续执行 Transfer 和 Meet 不会产生状态变化时，达到固定点。

\[
F(X)=X
\]

### 11.2 状态变化判断

状态更新必须使用 Domain 定义的等价关系。

V1 可使用 State 的结构相等比较。

### 11.3 单调性

Transfer Function 和 Meet Operator 必须遵循具体分析的 Lattice 语义。

对状态更新方向必须有明确约束。

如果分析采用单调递增迭代，则：

\[
X_i\sqsubseteq X_{i+1}
\]

如果采用单调递减迭代，则必须声明相反方向的关系。

不能只依赖状态是否发生变化而忽略偏序方向。

### 11.4 收敛策略

```rust
pub struct ConvergencePolicy {
    pub max_iterations: usize,
    pub max_state_updates: usize,
    pub max_duration: Option<Duration>,
    pub allow_partial_result: bool,
}
```

### 11.5 迭代超限

达到预算上限时：

- 停止继续迭代。
- 保留当前状态快照。
- 记录尚未收敛的节点。
- 返回 Partial 或 Failed。
- 不得将结果标记为 Complete。

### 11.6 Widening

V1 不要求提供通用 Widening 算法。

如果后续 Domain 引入无限高度格，必须由对应分析规范明确 Widening 语义、精度损失和验证方式。

---

## 12. Exception-aware Dataflow

### 12.1 Edge Policy

```rust
pub enum DataflowEdgePolicy {
    NormalOnly,
    NormalAndExceptional,
    SemanticExceptional,
}
```

### 12.2 默认策略

框架不设统一的强制异常边默认值。

每个具体分析必须声明 Edge Policy。

建议：

- Live Variable Analysis：NormalAndExceptional。
- Type Propagation：根据异常边状态精度选择。
- Constant Propagation：必须明确 Handler 状态合并规则。
- 仅分析正常返回路径的专项分析：允许 NormalOnly，但必须声明适用范围。

### 12.3 异常状态

对于异常边：

\[
EDGE[e]=ExceptionalTransfer(e,State_{throw})
\]

其中 \(State_{throw}\) 是异常发生点的输入状态，而不是普通 Block 执行结束后的状态。

### 12.4 Exception Handler

Handler 入口需要考虑：

- 异常对象状态。
- Local Variable 状态。
- 多异常来源合并。
- Catch Type。
- ExceptionTable 顺序。
- 保守异常边可信度。

### 12.5 保守异常边

如果输入异常边仅由保护范围保守推导：

- 允许参与保守数据流分析。
- 结果必须携带 Conservative 标记。
- 不得据此断言目标指令必然抛出异常。

---

## 13. Phi Node 与 Dataflow

### 13.1 SSA Phi

在 SSA 输入视图中，Phi Node 作为显式合并节点。

框架必须明确 Phi 的处理方式：

- 将 Phi 作为 Block Entry 的状态转换。
- 或将 Phi 输入作为 CFG Edge Transfer。

### 13.2 V1 统一策略

V1 对 SSA Value 数据流采用 Edge-based Phi Semantics：

1. Phi Result 属于目标 Block。
2. 每个 Phi Incoming 关联来源 Edge。
3. Edge Transfer 根据 Edge 选择对应 Incoming Value。
4. Phi Result 在目标 Block 内可供后续 Operation 使用。

### 13.3 禁止重复合并

不能先通过 Phi Node 完成路径选择，再将同一 Phi Incoming 当成普通 Block 内部所有路径的独立值重复合并。

### 13.4 非 SSA 输入

如果分析直接使用非 SSA Method IR，Phi 语义不适用。

变量状态合并由对应分析的 Transfer 和 Meet 定义。

---

## 14. Analysis Domain 与 Result

### 14.1 Analysis Identity

```rust
pub struct AnalysisId(pub u32);
```

### 14.2 Analysis Definition

```rust
pub struct AnalysisDescriptor {
    pub id: AnalysisId,
    pub name: String,
    pub direction: AnalysisDirection,
    pub edge_policy: DataflowEdgePolicy,
    pub input_kind: AnalysisInputKind,
}
```

### 14.3 Input Kind

```rust
pub enum AnalysisInputKind {
    Cfg,
    MethodIr,
    Ssa,
}
```

### 14.4 Block State

```rust
pub struct BlockDataflowState<S> {
    pub block: SsaBlockId,
    pub input: Option<S>,
    pub output: Option<S>,
}
```

### 14.5 Edge State

```rust
pub struct EdgeDataflowState<S> {
    pub edge: EdgeId,
    pub source: SsaBlockId,
    pub target: SsaBlockId,
    pub state: S,
    pub confidence: EdgeStateConfidence,
}
```

```rust
pub enum EdgeStateConfidence {
    Exact,
    Conservative,
    Unknown,
}
```

### 14.6 Result

```rust
pub struct DataflowResult<S> {
    pub analysis_id: AnalysisId,
    pub block_states: Vec<BlockDataflowState<S>>,
    pub edge_states: Vec<EdgeDataflowState<S>>,
    pub convergence: ConvergenceStatus,
    pub diagnostics: Vec<DataflowDiagnostic>,
}
```

### 14.7 Convergence Status

```rust
pub enum ConvergenceStatus {
    Converged,
    Partial,
    IterationLimitReached,
    ResourceLimitReached,
    Cancelled,
    Failed,
}
```

---

## 15. Analysis Engine API

### 15.1 Analysis Definition

```rust
pub trait DataflowAnalysis {
    type Domain: DataflowDomain;

    fn descriptor(&self) -> AnalysisDescriptor;

    fn initial_state(
        &self,
        block: SsaBlockId,
    ) -> Option<<Self::Domain as DataflowDomain>::State>;

    fn transfer(
        &self,
        block: &AnalysisBlock,
        state: &<Self::Domain as DataflowDomain>::State,
    ) -> Result<
        <Self::Domain as DataflowDomain>::State,
        TransferError,
    >;

    fn edge_transfer(
        &self,
        edge: &AnalysisEdge,
        state: &<Self::Domain as DataflowDomain>::State,
    ) -> Result<
        <Self::Domain as DataflowDomain>::State,
        TransferError,
    >;
}
```

### 15.2 Engine

```rust
pub struct DataflowEngine;

impl DataflowEngine {
    pub fn run<A: DataflowAnalysis>(
        &self,
        graph: &AnalysisGraph,
        analysis: &A,
        options: &DataflowOptions,
    ) -> Result<
        DataflowResult<A::Domain::State>,
        DataflowError,
    >;
}
```

实际 Rust 实现中应根据类型约束和生命周期要求调整关联类型语法，不改变接口语义。

### 15.3 Options

```rust
pub struct DataflowOptions {
    pub worklist_strategy: WorklistStrategy,
    pub convergence: ConvergencePolicy,
    pub validate_lattice: bool,
    pub validate_result: bool,
    pub collect_edge_states: bool,
}
```

---

## 16. 诊断体系

### 16.1 Diagnostic Category

```rust
pub enum DataflowDiagnosticKind {
    InvalidInput,
    InvalidLattice,
    NonMonotoneTransfer,
    MissingBoundaryCondition,
    InvalidEdgeState,
    UnsupportedEdge,
    IterationLimit,
    ResourceLimit,
    UndefinedInput,
    IncompleteInput,
    InternalInvariantViolation,
}
```

### 16.2 Diagnostic Severity

```rust
pub enum DataflowSeverity {
    Info,
    Warning,
    Error,
}
```

### 16.3 诊断内容

```rust
pub struct DataflowDiagnostic {
    pub kind: DataflowDiagnosticKind,
    pub severity: DataflowSeverity,
    pub block: Option<SsaBlockId>,
    pub edge: Option<EdgeId>,
    pub message: String,
}
```

### 16.4 诊断要求

- 不确定状态必须可追踪。
- 不支持的边必须记录。
- 迭代超限必须报告未收敛范围。
- Lattice 不满足要求时必须阻止错误发布。
- 不能将诊断 Warning 自动解释为分析成功。

---

## 17. 资源治理与取消

### 17.1 Resource Budget

```rust
pub struct DataflowResourceBudget {
    pub max_blocks: usize,
    pub max_edges: usize,
    pub max_iterations: usize,
    pub max_state_updates: usize,
    pub max_state_bytes: usize,
}
```

### 17.2 Cancellation

分析执行必须支持：

- 用户主动取消。
- Task Runtime 取消。
- 上层 Pipeline 取消。
- 资源预算终止。

### 17.3 原子性

- 分析状态保存在独立运行上下文。
- 取消不得修改输入 CFG 或 SSA。
- 取消后可以返回有限的部分结果。
- 部分结果必须标记 Partial 或 Cancelled。
- 不得伪装成完整固定点结果。

### 17.4 超大状态

Domain 必须避免无界增长。

必要时采用：

- Compact Representation。
- BitSet。
- Interning。
- Sparse State。
- State Deduplication。

具体实现由 Benchmark 决定。

---

## 18. 确定性与可重复性

必须保证：

1. 输入 CFG 顺序稳定。
2. Worklist 策略确定。
3. Edge 遍历顺序确定。
4. Meet 输入顺序不影响数学结果。
5. 相同输入产生一致的收敛结果。
6. Diagnostic 顺序稳定。
7. 不依赖系统时间决定分析语义。
8. 并行调度不得改变最终正确结果。

V1 默认使用单线程 Worklist Engine。

并行 Dataflow Engine 属于后续性能优化，不是本规范的必需能力。

---

## 19. 测试规范

### 19.1 Lattice Unit Tests

| 编号 | 测试场景 | 验证目标 |
|---|---|---|
| UT-001 | Bottom | 最小元素 |
| UT-002 | Top | 最大元素 |
| UT-003 | Reflexivity | 自反性 |
| UT-004 | Antisymmetry | 反对称性 |
| UT-005 | Transitivity | 传递性 |
| UT-006 | Meet | 最大下界 |
| UT-007 | Join | 最小上界 |
| UT-008 | Idempotence | 幂等性 |
| UT-009 | Commutativity | 交换性 |
| UT-010 | Associativity | 结合性 |

### 19.2 Transfer Tests

- 空 Block。
- 单 Operation。
- 多 Operation。
- Forward 顺序。
- Backward 逆序。
- Identity Transfer。
- 单调 Transfer。
- 非单调 Transfer 检测。
- Transfer Error。
- Edge Transfer。

### 19.3 Worklist Tests

- 单 Block。
- 线性 CFG。
- Diamond CFG。
- 多层 Branch。
- 单循环。
- 嵌套循环。
- 不可约 CFG。
- 多入口 CFG。
- 多出口 CFG。
- 不可达 Block。
- 多重边。

### 19.4 Exception Tests

- 单异常边。
- 多异常来源。
- 多 Handler。
- Handler Local Variable Merge。
- Conservative Exception Edge。
- Exception Entry Value。
- 异常边状态与正常出口状态差异。
- ExceptionTable 顺序。

### 19.5 Fixed-point Tests

- 一次迭代收敛。
- 多次迭代收敛。
- 循环收敛。
- 状态不变。
- 迭代超限。
- 状态预算超限。
- 取消。
- 不收敛输入。
- 不合法 Lattice。

### 19.6 Property Tests

1. Transfer Function 确定性。
2. Meet Operator 代数性质。
3. 状态更新满足声明的单调方向。
4. 收敛后所有节点满足分析方程。
5. 不同 Worklist 顺序产生相同正确固定点。
6. Edge State 与 Edge Policy 一致。
7. 异常状态没有错误复用正常出口状态。
8. 取消不修改输入。
9. 超限结果不能标记 Converged。

### 19.7 Differential Tests

使用独立 Reference Solver 对照：

- 简单 DAG。
- 循环 CFG。
- 多入口 CFG。
- 多出口 CFG。
- 异常 CFG。
- 随机有限格。
- 随机单调 Transfer Function。

Reference Solver 仅用于测试。

---

## 20. 性能基准

主要指标：

| 指标 | 说明 |
|---|---|
| Block Count | 分析 Block 数量 |
| Edge Count | 分析 Edge 数量 |
| Iteration Count | 迭代次数 |
| State Update Count | 状态更新次数 |
| Meet Count | 合并次数 |
| Transfer Count | Transfer 次数 |
| Worklist Peak Size | Worklist 峰值 |
| State Memory | 状态内存 |
| Total Duration | 总耗时 |

基准方法：

1. 构造不同规模 CFG。
2. 构造不同循环深度。
3. 构造不同分支密度。
4. 构造不同异常边比例。
5. 分别测试 Forward 和 Backward。
6. 比较 FIFO、RPO、PostOrder。
7. 记录时间、内存和迭代次数。

不得在缺少实际测量时宣称固定性能指标。

---

## 21. 与 Classveil 其他模块的关系

### 21.1 M3-007 SSA

复用：

- SsaMethod。
- SsaValue。
- PhiNode。
- SsaBasicBlock。
- Edge Mapping。

### 21.2 M3-008 Def-Use

复用：

- DefinitionIndex。
- UseIndex。
- DefUseIndex。
- UseDefIndex。
- DataDependencyGraph。

### 21.3 M3-010 类型分析

M3-010 应复用本篇：

- DataflowDomain。
- Lattice。
- Transfer Function。
- Meet Operator。
- Worklist。
- Fixed-point Engine。
- Analysis Result。

不得为类型分析重新建立另一套通用 Dataflow Framework。

### 21.4 M3-011 分析编排

M3-011 负责组织多个 Analysis Task 的执行顺序、依赖和结果状态。

本篇不负责跨方法、跨 Class 的分析编排。

---

## 22. 交付物

| 编号 | 交付物 |
|---|---|
| DEL-001 | Dataflow Framework Architecture |
| DEL-002 | Analysis Direction Model |
| DEL-003 | May/Must Analysis Model |
| DEL-004 | Dataflow Domain Trait |
| DEL-005 | Lattice Model |
| DEL-006 | Transfer Function API |
| DEL-007 | Meet Operator API |
| DEL-008 | Edge Transfer API |
| DEL-009 | Worklist Scheduler |
| DEL-010 | Fixed-point Engine |
| DEL-011 | Exception-aware Dataflow |
| DEL-012 | Analysis Result Model |
| DEL-013 | Diagnostic Model |
| DEL-014 | Resource Budget |
| DEL-015 | Cancellation Integration |
| DEL-016 | Lattice Tests |
| DEL-017 | Worklist Tests |
| DEL-018 | Fixed-point Tests |
| DEL-019 | Exception Tests |
| DEL-020 | Differential Tests |
| DEL-021 | Performance Benchmarks |
| DEL-022 | M3-010 Integration Contract |

---

## 23. 验收标准

- [ ] Forward Analysis 模型完成。
- [ ] Backward Analysis 模型完成。
- [ ] May Analysis 模型完成。
- [ ] Must Analysis 模型完成。
- [ ] Dataflow Domain 完成。
- [ ] Lattice 抽象完成。
- [ ] Top 和 Bottom 语义明确。
- [ ] Meet Operator 完成。
- [ ] Join Operator 扩展接口明确。
- [ ] Transfer Function 完成。
- [ ] Edge Transfer 完成。
- [ ] Normal Edge 支持。
- [ ] Exceptional Edge 支持。
- [ ] Phi Edge Semantics 支持。
- [ ] Worklist Scheduler 完成。
- [ ] Fixed-point Engine 完成。
- [ ] Convergence Status 完成。
- [ ] Iteration Budget 完成。
- [ ] Cancellation 完成。
- [ ] Resource Budget 完成。
- [ ] 结果验证完成。
- [ ] Diagnostic 完成。
- [ ] 确定性执行要求完成。
- [ ] 通过 Lattice Unit Tests。
- [ ] 通过 Worklist Tests。
- [ ] 通过 Exception Tests。
- [ ] 通过 Fixed-point Tests。
- [ ] 通过 Differential Tests。
- [ ] 不执行目标程序。

本规范完成仅表示架构规范编制完成，不代表代码实现、测试执行或工程验收已经完成。

---

## 24. 架构决策记录

### JRX-M3-ADR-082：建立通用 Dataflow Framework

**决策**：不同数据流分析共享统一的计算框架。

**原因**：避免 Live Variable、Constant Propagation 和 Type Propagation 各自实现重复的迭代引擎。

### JRX-M3-ADR-083：Direction 与 May/Must 分离

**决策**：Forward/Backward 和 May/Must 是两个独立维度。

**原因**：传播方向和事实合并语义解决不同问题。

### JRX-M3-ADR-084：引入显式 Lattice

**决策**：所有分析必须声明状态偏序及合并语义。

**原因**：保证固定点计算具有明确的数学基础。

### JRX-M3-ADR-085：引入 Edge State

**决策**：框架支持独立的 Edge State。

**原因**：准确表达分支、Phi 和异常控制流状态。

### JRX-M3-ADR-086：采用 Worklist Fixed-point Engine

**决策**：V1 使用 Worklist 算法计算固定点。

**原因**：避免对所有节点进行无效的全量重复扫描。

### JRX-M3-ADR-087：V1 默认单线程

**决策**：V1 使用确定性单线程 Worklist。

**原因**：优先保证正确性、可重复性和诊断稳定性。

### JRX-M3-ADR-088：明确异常状态转换

**决策**：异常边使用异常发生点输入状态，不默认复用正常 Block Exit State。

**原因**：避免 Handler 分析产生错误的数据流结论。

### JRX-M3-ADR-089：资源超限不标记成功

**决策**：迭代、状态或时间预算耗尽时返回明确的非 Complete 状态。

**原因**：防止不完整分析结果被下游误用。

---

## 25. 后续工作

下一篇：

**JRX-M3-010《JVM 类型传播与类型分析规范》**

主要内容：

1. JVM Type Analysis 总体模型。
2. Verification Type 与 IR Type 映射。
3. SSA Value Type。
4. Type Lattice。
5. Reference Type Hierarchy。
6. Null Type。
7. Array Type。
8. Uninitialized Type。
9. Type Transfer Function。
10. Phi Type Merge。
11. Method Invocation Type Analysis。
12. Exception-aware Type Propagation。
13. Type Inference Confidence。
14. 类型诊断与测试验收。

