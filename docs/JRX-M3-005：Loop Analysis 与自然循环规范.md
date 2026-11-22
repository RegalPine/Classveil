# JRX-M3-005：Loop Analysis 与自然循环规范

- **规范编号**：JRX-M3-005
- **规范名称**：Loop Analysis 与自然循环规范
- **所属系列**：JRX-M3 — IR & Analysis
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：
  - JRX-M3-002《Control Flow Graph 与 Basic Block 模型规范》
  - JRX-M3-003《CFG 构建与异常控制流规范》
  - JRX-M3-004《Dominance 与 Post-Dominance 分析规范》
- **后续规范**：
  - JRX-M3-006《Method IR 与指令提升规范》
  - JRX-M3-007《SSA 与 Phi Node 规范》
  - JRX-M3-011《Method Analysis Orchestration 与结果模型规范》

---

## 1. 目的

本规范定义 Classveil 对 Java 方法级 CFG 进行循环分析的统一模型、算法、结果契约及测试要求。

核心目标：

1. 识别 CFG 中的 Back Edge。
2. 识别自然循环（Natural Loop）。
3. 确定循环头（Loop Header）。
4. 构建循环体（Loop Body）。
5. 识别循环入口和循环出口。
6. 建立循环嵌套关系。
7. 构建 Loop Nesting Tree。
8. 识别不可约控制流图（Irreducible CFG）。
9. 为后续 SSA、数据流分析和 Java 源码恢复提供循环结构信息。
10. 明确正常控制流与异常控制流对循环分析的影响。

本规范不负责将字节码恢复为 `for`、`while`、`do-while` 等 Java 源码结构。源码级循环结构恢复属于 M4。

## 2. 设计原则

### 2.1 Loop Analysis 依赖 Dominance

自然循环识别必须建立在 M3-004 的 Dominance Result 之上。

不允许在 Loop Analyzer 内重新实现 Dominator 算法。

### 2.2 Loop 是分析结果，不修改 CFG

Loop Analysis 不修改原始 CFG，不改变 BasicBlock、Edge 或 Instruction。

### 2.3 区分自然循环和一般循环区域

自然循环具有明确的单一 Header 和支配关系。

不可约控制流可能存在多个入口，不能强制归类为自然循环。

必须区分：

- Natural Loop。
- Irreducible Loop Region。
- Loop Candidate。
- Unsupported Loop Structure。

### 2.4 明确边语义

Loop Analysis 必须声明使用的 EdgeFilter。

Back Edge、Loop Body、Loop Exit 和 Loop Nesting 的计算必须使用一致的 CFG 视图及 Dominance Result。

### 2.5 不提前恢复源码结构

本规范只描述控制流图中的循环结构，不推断：

- Java `for`。
- Java `while`。
- Java `do-while`。
- 增强型 `for`。
- Iterator 循环。
- Stream 循环。
- Lambda 内部循环。

这些结构可能具有相似 CFG，但不能仅凭 CFG 直接确定原始源码形式。

---

## 3. 核心术语

| 术语 | 定义 |
|---|---|
| Loop | 控制流图中的循环区域 |
| Back Edge | 从节点指向其支配祖先的边 |
| Natural Loop | 具有单一 Header 的自然循环 |
| Loop Header | 自然循环入口头节点 |
| Loop Body | 循环包含的基本块集合 |
| Loop Entry | 从循环外部进入循环的边 |
| Loop Exit | 从循环内部离开循环的边 |
| Loop Preheader | 唯一进入 Header 的循环外部前驱块 |
| Loop Latch | 向 Header 形成 Back Edge 的节点 |
| Nested Loop | 包含在另一个循环中的循环 |
| Loop Nesting Tree | 表达循环嵌套关系的树 |
| Irreducible CFG | 无法按单一自然循环入口结构解释的控制流图 |
| Loop Region | 一组可能具有循环语义的 CFG 节点区域 |

---

## 4. Back Edge 模型

### 4.1 定义

对于 CFG 中的一条边：

\[
e=(u,v)
\]

如果：

\[
v\ dom\ u
\]

则该边是 Back Edge。

其中：

- u 是源节点。
- v 是目标节点。
- v 支配 u。

因此，目标节点 v 是该自然循环的 Header。

### 4.2 示例

```mermaid
flowchart TD
    A["Entry"] --> B["Loop Header"]
    B --> C["Loop Body"]
    C --> D{"Condition"}
    D -->|"Continue"| B
    D -->|"Exit"| E["Exit"]
```

其中 D 到 B 的边是 Back Edge，因为 B 支配 D。

### 4.3 Back Edge 与普通回跳的区别

字节码中出现向前或向后的跳转，不代表一定是 Back Edge。

必须通过 Dominance 判断。

例如：

```text
A -> B -> C -> D
     ^         |
     |---------|
```

只有当回跳目标支配回跳源时，该边才满足自然循环 Back Edge 定义。

### 4.4 BackEdge 数据模型

```rust
pub struct BackEdge {
    pub edge_id: EdgeId,
    pub source: BasicBlockId,
    pub target: BasicBlockId,
    pub loop_header: BasicBlockId,
}
```

要求：

- 每条 Back Edge 必须关联唯一 EdgeId。
- Back Edge 的 target 必须支配 source。
- 多条 Back Edge 可以指向同一个 Header。
- 不同 Edge 指向同一目标时，必须保留原始 Edge 身份。

---

## 5. Natural Loop 模型

### 5.1 定义

给定 Back Edge：

\[
u\rightarrow h
\]

其中 h 支配 u。

该 Back Edge 对应的 Natural Loop 是：

- Header h。
- Back Edge Source u。
- 从 u 反向遍历前驱节点，直到到达 h。
- 将遍历过程中满足条件的节点加入循环体。

### 5.2 循环体定义

\[
Loop(h,u)=\{h,u\}\cup Pred^*(u)
\]

其中反向遍历必须：

1. 仅使用当前 EdgeFilter 的有效边。
2. 以 h 为停止边界。
3. 不继续将 h 的外部前驱加入循环体。
4. 只纳入能够通过当前图视图到达该 Back Edge Source 的节点。
5. 仅处理当前入口可达节点。

### 5.3 算法示意

```mermaid
flowchart TD
    A["发现 Back Edge u -> h"] --> B["初始化 Loop = {h, u}"]
    B --> C["将 u 加入工作队列"]
    C --> D["取出节点 n"]
    D --> E["遍历 n 的有效前驱"]
    E --> F{"前驱是否为 h 或已访问？"}
    F -->|"是"| G["跳过"]
    F -->|"否"| H["加入 Loop 并入队"]
    G --> I{"队列是否为空？"}
    H --> I
    I -->|"否"| D
    I -->|"是"| J["生成 Natural Loop"]
```

### 5.4 Rust API

```rust
pub struct NaturalLoop {
    pub loop_id: LoopId,
    pub header: BasicBlockId,
    pub body: Vec<BasicBlockId>,
    pub back_edges: Vec<EdgeId>,
    pub latches: Vec<BasicBlockId>,
}
```

要求：

- `body` 必须包含 `header`。
- `body` 必须包含所有对应 Back Edge 的源节点。
- body 按 BasicBlockId 稳定排序。
- back_edges 按 EdgeId 稳定排序。
- latches 是所有 Back Edge 源节点的去重集合。

---

## 6. 多 Back Edge 与循环合并

### 6.1 同一 Header 的多条 Back Edge

一个循环可能存在多个回边源节点：

```mermaid
flowchart TD
    A["Entry"] --> B["Header"]
    B --> C["Path A"]
    B --> D["Path B"]
    C --> E["Latch A"]
    D --> F["Latch B"]
    E --> B
    F --> B
    B --> G["Exit"]
```

该结构应形成一个 Natural Loop：

- Header：B。
- Latches：E、F。
- Back Edges：E → B、F → B。
- Body：B、C、D、E、F。

### 6.2 合并规则

对于相同 Header 的多个 Back Edge：

1. 分别计算各自 Natural Loop。
2. 按 Header 合并循环体。
3. 合并 Back Edge 集合。
4. 合并 Latch 集合。
5. 验证合并后的循环体闭包条件。

不得因存在多条 Back Edge 而错误生成多个同 Header 的独立循环。

### 6.3 不同 Header 的循环

不同 Header 的自然循环可能存在：

- 完全不相交。
- 严格嵌套。
- 相同循环体的候选重叠。
- 非嵌套重叠。

严格嵌套关系由后续 Loop Nesting 分析建立。

非嵌套重叠必须保留为独立分析结果，并触发结构验证，不能强制转化为嵌套树。

---

## 7. Loop Entry 与 Loop Exit

### 7.1 Loop Entry

给定 Loop Body：

\[
B_L
\]

如果边：

\[
(u,v)
\]

满足：

\[
u\notin B_L
\land
v\in B_L
\]

则该边是 Loop Entry。

对于合法 Natural Loop，所有从外部进入循环体的有效路径必须经过 Header。

即：

\[
v=Header
\]

如果发现有效外部边直接进入非 Header 节点，应标记 Natural Loop 结构异常。

### 7.2 Loop Exit

如果边：

\[
(u,v)
\]

满足：

\[
u\in B_L
\land
v\notin B_L
\]

则该边是 Loop Exit。

必须保留：

- EdgeId。
- Source Block。
- Target Block。
- Edge Kind。
- 是否为异常边。

### 7.3 Loop Exit 目标

一个循环可以存在多个出口。

不能假定循环只有一个 Exit Block。

### 7.4 Rust API

```rust
pub struct LoopEntry {
    pub edge_id: EdgeId,
    pub source: BasicBlockId,
    pub target: BasicBlockId,
}

pub struct LoopExit {
    pub edge_id: EdgeId,
    pub source: BasicBlockId,
    pub target: BasicBlockId,
    pub kind: LoopExitKind,
}

pub enum LoopExitKind {
    Normal,
    Exceptional,
}
```

Loop Entry 和 Loop Exit 的集合必须依据当前 EdgeFilter 计算。

---

## 8. Loop Preheader 与 Latch

### 8.1 Loop Preheader

Loop Preheader 是循环 Header 唯一的循环外部前驱块。

满足：

1. 该块不属于 Loop Body。
2. 存在该块到 Header 的有效边。
3. Header 的有效循环外部前驱只有该块。
4. 不存在其他外部边直接进入 Loop Body 的非 Header 节点。

### 8.2 Preheader 状态

```rust
pub enum PreheaderStatus {
    Exists(BasicBlockId),
    Missing,
    MultipleExternalEntries,
    Unsupported,
}
```

不得为了得到 Preheader 而修改 CFG。

未来 SSA 或 IR 优化阶段可以引入 Synthetic Preheader，但必须作为新 IR 变换处理，不能伪装成原始字节码 BasicBlock。

### 8.3 Loop Latch

Latch 是形成 Back Edge 的源节点。

一个自然循环可以有多个 Latch。

```rust
pub struct LoopLatchInfo {
    pub latch_blocks: Vec<BasicBlockId>,
    pub back_edges: Vec<EdgeId>,
}
```

---

## 9. Loop Nesting 模型

### 9.1 嵌套关系

如果：

\[
Body(L_1)\subset Body(L_2)
\]

且：

\[
Body(L_1)\neq Body(L_2)
\]

则 L1 严格嵌套于 L2。

### 9.2 父循环

对于一个自然循环 L，其 Parent Loop 是严格包含 L 的最小自然循环。

### 9.3 Loop Nesting Tree

```mermaid
flowchart TD
    A["Method Loop Root"]
    A --> B["Outer Loop"]
    B --> C["Inner Loop 1"]
    B --> D["Inner Loop 2"]
    A --> E["Independent Loop"]
```

没有父循环的自然循环作为根节点。

方法中可以存在多个根循环。

建议增加虚拟 Loop Root 以统一表达：

```rust
pub struct LoopNestingTree {
    pub root: LoopNestingRoot,
    pub nodes: Vec<LoopNestingNode>,
}

pub struct LoopNestingRoot {
    pub children: Vec<LoopId>,
}

pub struct LoopNestingNode {
    pub loop_id: LoopId,
    pub parent: Option<LoopId>,
    pub children: Vec<LoopId>,
}
```

虚拟 Root 不属于真实循环，不映射到 CFG Block。

### 9.4 嵌套树验证

必须满足：

1. 每个自然循环最多一个父循环。
2. 父循环严格包含子循环。
3. 不存在循环嵌套环。
4. 同一父循环下的子循环不能发生不符合自然嵌套定义的重叠。
5. 所有可构建嵌套关系的自然循环都必须出现在树中。

### 9.5 重叠循环处理

对于两个循环：

\[
A\cap B\neq\emptyset
\]

但：

\[
A\not\subseteq B
\land
B\not\subseteq A
\]

属于非嵌套重叠。

不得强行构建父子关系。

应产生 LoopOverlap Diagnostic，并将相关区域标记为 Irreducible 或 OverlappingLoopRegion，具体分类由后续 Irreducible 检测确定。

---

## 10. Irreducible CFG

### 10.1 定义

不可约 CFG 是指存在循环区域，无法通过单一入口 Header 和自然循环结构完整表达。

典型情况是循环区域存在多个外部入口，或者循环区域内部存在不能被某个统一 Header 支配的节点。

### 10.2 示例

```mermaid
flowchart TD
    A["Entry"] --> B["A"]
    A --> C["B"]
    B --> C
    C --> B
    B --> D["Exit"]
```

在上述图中，B 和 C 可能形成循环区域，但不存在一个能够支配另一个的统一入口节点。

### 10.3 检测原则

V1 至少支持以下检测：

1. 自然循环重叠检测。
2. 多外部入口检测。
3. 循环区域入口一致性验证。
4. Dominance 与循环闭包条件验证。

对于复杂不可约图，允许只标记 IrreducibleCandidate，而不强行构建完整的 Irreducible Region。

### 10.4 状态模型

```rust
pub enum LoopRegionKind {
    NaturalLoop,
    IrreducibleRegion,
    IrreducibleCandidate,
    OverlappingRegion,
    Unsupported,
}
```

### 10.5 不可约区域结果

```rust
pub struct IrreducibleRegion {
    pub region_id: LoopRegionId,
    pub blocks: Vec<BasicBlockId>,
    pub entry_edges: Vec<EdgeId>,
    pub internal_edges: Vec<EdgeId>,
    pub classification: LoopRegionKind,
}
```

### 10.6 不可约图与 SSA

不可约 CFG 不得导致 SSA 构建整体失败。

M3-007 必须能够识别：

- Natural Loop。
- Irreducible Region。
- Loop Analysis Partial。
- Unsupported Region。

SSA 的正确性不得依赖所有循环都是自然循环。

---

## 11. 异常控制流策略

### 11.1 EdgeFilter

复用 M3-004 的 EdgeFilter：

```rust
pub enum EdgeFilter {
    NormalOnly,
    NormalAndExceptional,
    ExceptionalOnly,
}
```

本规范不重复定义 EdgeFilter。

### 11.2 默认策略

| 分析内容 | 默认策略 |
|---|---|
| Back Edge | NormalOnly |
| Natural Loop | NormalOnly |
| Loop Entry | NormalOnly |
| Loop Exit | NormalOnly |
| Irreducible 检测 | NormalOnly |
| 异常路径循环专项分析 | NormalAndExceptional |

### 11.3 异常边专项结果

当使用 NormalAndExceptional 时：

- 异常边可以参与循环结构计算。
- 异常边必须保留原始来源。
- ConservativeProtectedRegion 不得解释为确定的循环执行路径。
- 异常边导致的循环候选必须单独标记其证据来源。
- 不得将异常循环候选直接转换为 Java 循环语句。

---

## 12. Loop Analysis 数据模型

### 12.1 LoopAnalysisOptions

```rust
pub struct LoopAnalysisOptions {
    pub edge_filter: EdgeFilter,
    pub detect_irreducible: bool,
    pub build_nesting_tree: bool,
    pub validate_loop_regions: bool,
}
```

### 12.2 LoopAnalysisResult

```rust
pub struct LoopAnalysisResult {
    pub graph_id: GraphId,
    pub dominance_result_id: DominanceResultId,
    pub edge_filter: EdgeFilter,
    pub back_edges: Vec<BackEdge>,
    pub natural_loops: Vec<NaturalLoop>,
    pub nesting_tree: Option<LoopNestingTree>,
    pub irreducible_regions: Vec<IrreducibleRegion>,
    pub diagnostics: Vec<LoopDiagnostic>,
    pub status: AnalysisStatus,
}
```

### 12.3 LoopDiagnostic

```rust
pub struct LoopDiagnostic {
    pub code: LoopDiagnosticCode,
    pub severity: DiagnosticSeverity,
    pub affected_blocks: Vec<BasicBlockId>,
    pub affected_edges: Vec<EdgeId>,
    pub message: String,
}
```

诊断消息用于用户展示和调试，不应成为程序逻辑判断的唯一依据。

### 12.4 LoopDiagnosticCode

至少支持：

- LOOP_BACK_EDGE_FOUND。
- LOOP_MULTIPLE_LATCHES。
- LOOP_MULTIPLE_EXITS。
- LOOP_PREHEADER_MISSING。
- LOOP_MULTIPLE_EXTERNAL_ENTRIES。
- LOOP_OVERLAPPING_REGIONS。
- LOOP_IRREDUCIBLE_CANDIDATE。
- LOOP_UNSUPPORTED_CONTROL_FLOW。
- LOOP_DOMINANCE_MISMATCH。
- LOOP_EXCEPTION_EDGE_CONSERVATIVE。

---

## 13. LoopAnalyzer API

### 13.1 核心接口

```rust
pub trait LoopAnalyzer {
    fn analyze(
        &self,
        cfg: &ControlFlowGraph,
        dominance: &DominanceResult,
        options: &LoopAnalysisOptions,
    ) -> Result<LoopAnalysisResult, LoopAnalysisError>;
}
```

### 13.2 关键约束

分析前必须验证：

1. CFG 与 Dominance Result 的 GraphId 一致。
2. EdgeFilter 一致。
3. Dominance Result 状态允许继续分析。
4. Dominator Tree 结构合法。
5. 所有 Back Edge 的端点存在。
6. Dominance 查询结果可用。

若 Dominance 使用 NormalOnly，而 Loop Analysis 使用 NormalAndExceptional，不得直接复用前者计算后者的 Back Edge。

### 13.3 查询接口

```rust
impl LoopAnalysisResult {
    pub fn loop_by_id(
        &self,
        loop_id: LoopId,
    ) -> Option<&NaturalLoop>;

    pub fn loops_for_block(
        &self,
        block_id: BasicBlockId,
    ) -> Vec<&NaturalLoop>;

    pub fn containing_loops(
        &self,
        block_id: BasicBlockId,
    ) -> Vec<LoopId>;

    pub fn is_loop_header(
        &self,
        block_id: BasicBlockId,
    ) -> bool;

    pub fn back_edges_for_header(
        &self,
        header: BasicBlockId,
    ) -> Vec<&BackEdge>;
}
```

查询返回的循环必须按嵌套深度和稳定 LoopId 排序。

---

## 14. Loop ID 与稳定性

### 14.1 LoopId

LoopId 是分析结果内唯一标识。

建议：

```rust
pub struct LoopId(pub u32);
```

### 14.2 生成规则

同一 CFG 和同一选项下，LoopId 必须稳定。

建议按照以下字段排序后分配：

1. Header 的 BasicBlockId。
2. Body 的最小 BasicBlockId。
3. Body 的节点数量。
4. Back Edge 集合的稳定排序结果。

不得使用 HashMap 的随机迭代顺序决定 LoopId。

### 14.3 跨版本稳定性

LoopId 不承诺跨 CFG 版本保持不变。

如果 CFG 发生结构变化，LoopId 可以重新分配。

---

## 15. 验证规范

### 15.1 Back Edge 验证

对每条 Back Edge：

\[
target\ dom\ source
\]

必须成立。

### 15.2 Natural Loop 验证

必须验证：

- Header 在 Body 中。
- 所有 Latch 在 Body 中。
- 所有 Back Edge 的目标是 Header。
- 所有循环体节点均在当前分析域。
- 循环入口只进入 Header。
- Body 对应 Back Edge 的反向可达闭包。
- 循环体节点集合没有重复。

### 15.3 Loop Exit 验证

每条 Loop Exit 必须满足：

\[
source\in Body
\land
target\notin Body
\]

### 15.4 Loop Nesting 验证

必须验证：

- 父循环包含子循环。
- 父子关系严格。
- 不存在循环树环。
- 不存在无法解释的嵌套重叠。
- 所有循环都能找到唯一父循环或成为根循环。

### 15.5 Irreducible 验证

对于标记为 IrreducibleRegion 的区域，必须保存入口边和内部边证据。

不能仅凭循环体重叠就断言整个区域是不可约 CFG。

---

## 16. 测试规范

### 16.1 Unit Tests

| 编号 | 测试场景 | 预期结果 |
|---|---|---|
| UT-001 | 单一 Back Edge | 识别自然循环 |
| UT-002 | 非支配回跳 | 不识别为 Back Edge |
| UT-003 | 单 Latch | 正确循环体 |
| UT-004 | 多 Latch | 合并同 Header 循环 |
| UT-005 | 单 Exit | 正确出口 |
| UT-006 | 多 Exit | 保留全部出口 |
| UT-007 | 单 Preheader | 正确识别 |
| UT-008 | 缺少 Preheader | 标记 Missing |
| UT-009 | 嵌套循环 | 构建嵌套树 |
| UT-010 | 平行循环 | 独立根节点 |
| UT-011 | 自环 | 识别单块自然循环 |
| UT-012 | 不可约 CFG | 不强制自然循环分类 |

### 16.2 Integration Tests

必须覆盖：

- while 风格 CFG。
- do-while 风格 CFG。
- for 风格 CFG。
- 多分支循环。
- 多 Latch 循环。
- 多出口循环。
- 嵌套循环。
- 异常 Handler 与循环交互。
- Switch 构建的循环。
- 不可达代码中的回跳。
- 不可约控制流。

以上是测试 CFG 形状，不代表源码结构恢复能力。

### 16.3 Differential Tests

构造小型 CFG：

1. 使用生产算法识别 Back Edge。
2. 使用 Dominator Set Oracle 重新验证支配关系。
3. 使用参考反向闭包算法计算 Natural Loop。
4. 对比 Body、Header、Latch 和 Back Edge。
5. 验证 Loop Nesting。

### 16.4 Fuzz Tests

生成随机 CFG，重点覆盖：

- 自环。
- 多重边。
- 多 Latch。
- 嵌套循环。
- 重叠循环。
- 不可约图。
- 不可达节点。
- 异常边。
- 无出口循环。

要求：

- 不 panic。
- 不死循环。
- 不产生非法循环树。
- 结果具有确定性。
- 资源预算和取消机制有效。

---

## 17. 性能与资源控制

### 17.1 复杂度

设：

- \(V\)：CFG 节点数量。
- \(E\)：CFG 边数量。
- \(L\)：自然循环数量。

Back Edge 检测主要依赖 Dominance 查询，使用 M3-004 的 DFS 区间查询时，单次查询可在常数时间内完成。

Natural Loop 反向闭包计算的成本取决于循环体规模和重复节点访问情况。

应通过同 Header 合并、节点访问标记和结果缓存减少重复计算。

### 17.2 资源控制

必须支持：

- 最大 CFG 节点数。
- 最大 CFG 边数。
- 最大循环数量。
- 最大循环体节点总量。
- 取消令牌。
- 最大分析时间或资源预算。

不能因为嵌套循环重复遍历而导致无界内存增长。

### 17.3 缓存策略

允许缓存：

- Back Edge 集合。
- Natural Loop Body。
- Loop Nesting Tree。
- Loop Exit 集合。

缓存键必须包含：

- GraphId。
- DominanceResultId。
- EdgeFilter。
- 分析选项版本。

---

## 18. 与其他模块的边界

| 模块 | 责任 |
|---|---|
| M1 Class Foundation | 提供字节码和指令 |
| M2 JVM Semantic | 提供 JVM 静态语义 |
| M3-002 CFG Model | 提供 CFG |
| M3-003 CFG Builder | 构建 CFG |
| M3-004 Dominance | 提供支配分析 |
| M3-005 Loop Analysis | 提供循环分析 |
| M3-006 Method IR | 将 JVM 指令提升为 IR |
| M3-007 SSA | 构建 SSA 和 Phi Node |
| M3-009 Data Flow | 执行数据流分析 |
| M4 Java Semantic Recovery | 恢复 Java 循环语义 |

### 18.1 与 M3-006 的关系

M3-006 应保留：

- Loop Header 对应的 BasicBlockId。
- Back Edge 来源。
- Loop Body 映射。
- Loop Exit 映射。

不得在 IR 指令提升阶段丢失字节码来源映射。

### 18.2 与 M3-007 的关系

M3-007 可使用 Loop Analysis：

- 识别循环中的变量定义。
- 辅助 SSA 变量分析。
- 识别循环 Header 的 Phi 候选。
- 识别循环回边上的数据流输入。

SSA 正确性不能依赖 Loop Analysis 完整成功。

### 18.3 与 M4 的关系

M4 可以使用 Loop Analysis 作为结构恢复证据，但必须结合：

- CFG。
- IR。
- SSA。
- Branch Condition。
- Data Flow。
- Java Semantic Recovery。

不能直接把 NaturalLoop 映射为 Java `while` 或 `for`。

---

## 19. 安全与可靠性

1. CFG 和 Dominance Result 均视为不可信输入。
2. 必须验证 GraphId 和 EdgeFilter。
3. 所有节点和边引用必须进行边界检查。
4. 避免无界递归。
5. 反向遍历必须具有访问标记。
6. 不允许无限循环。
7. 必须支持取消。
8. 不允许修改原始 CFG。
9. 结果必须标记完整性。
10. 不可约区域必须保留诊断证据。
11. 异常边的保守语义必须保留。
12. 不得执行目标程序。

---

## 20. 交付物

| 编号 | 交付物 |
|---|---|
| DEL-001 | Back Edge Model |
| DEL-002 | Back Edge Detector |
| DEL-003 | Natural Loop Model |
| DEL-004 | Natural Loop Builder |
| DEL-005 | Loop Entry & Exit Model |
| DEL-006 | Preheader & Latch Analysis |
| DEL-007 | Loop Nesting Tree |
| DEL-008 | Irreducible CFG Detector |
| DEL-009 | Loop Analysis Validator |
| DEL-010 | Loop Diagnostic Model |
| DEL-011 | Unit & Integration Tests |
| DEL-012 | Differential & Fuzz Tests |
| DEL-013 | Performance Benchmark |
| DEL-014 | M3-006 / M3-007 Integration Contract |

---

## 21. 验收标准

- [ ] 能够基于 Dominance 识别 Back Edge。
- [ ] 能够构建 Natural Loop。
- [ ] 能够合并同 Header 的多条 Back Edge。
- [ ] 能够识别 Loop Header。
- [ ] 能够识别多个 Latch。
- [ ] 能够识别 Loop Entry。
- [ ] 能够识别多个 Loop Exit。
- [ ] 能够识别 Loop Preheader 状态。
- [ ] 能够构建 Loop Nesting Tree。
- [ ] 能够检测循环重叠。
- [ ] 能够识别不可约 CFG 候选。
- [ ] 能够区分自然循环和不可约循环区域。
- [ ] 支持正常边与异常边过滤。
- [ ] 能够处理不可达节点。
- [ ] 通过随机 CFG 差分测试。
- [ ] 通过 Fuzz Tests。
- [ ] 支持取消和资源预算。
- [ ] 结果具有确定性。
- [ ] 能够为 M3-006 和 M3-007 提供稳定接口。

规范文档完成不代表代码实现和工程验收完成。

---

## 22. 架构决策记录

### JRX-M3-ADR-048：Back Edge 基于 Dominance 定义

**决策**：只有目标节点支配源节点的 CFG 边才定义为 Back Edge。

**原因**：避免将所有向后跳转误判为自然循环回边。

### JRX-M3-ADR-049：Natural Loop 使用反向闭包算法

**决策**：通过 Back Edge Source 的反向前驱闭包构建循环体。

**原因**：符合自然循环定义，且能够复用 CFG 和 Dominance。

### JRX-M3-ADR-050：相同 Header 的 Back Edge 合并

**决策**：相同 Header 的多个回边形成一个 Natural Loop。

**原因**：避免一个循环被拆分成多个错误的独立循环。

### JRX-M3-ADR-051：Loop Analysis 不修改 CFG

**决策**：循环分析只产生独立结果，不在原始 CFG 中插入 Preheader 或其他节点。

**原因**：保持字节码映射和分析结果可追溯。

### JRX-M3-ADR-052：Preheader 作为分析属性

**决策**：Preheader 只识别和记录，不自动创建。

**原因**：Synthetic Preheader 属于后续 IR 变换，而非原始 CFG 分析。

### JRX-M3-ADR-053：Loop Nesting 仅表达严格包含关系

**决策**：只有严格包含的自然循环才能建立父子关系。

**原因**：避免将重叠循环强制转换为错误的嵌套结构。

### JRX-M3-ADR-054：不可约 CFG 独立分类

**决策**：不可约区域不强制转化为 Natural Loop。

**原因**：保证对复杂控制流结构的分析诚实性。

### JRX-M3-ADR-055：V1 默认分析正常控制流

**决策**：Back Edge 和 Natural Loop 默认使用 NormalOnly。

**原因**：提供适合常规控制结构和源码恢复的基础循环模型，同时保留完整异常边分析能力。

### JRX-M3-ADR-056：LoopId 不承诺跨 CFG 版本稳定

**决策**：LoopId 只在特定 CFG 分析结果内稳定。

**原因**：控制流结构变化可能导致循环集合和嵌套关系变化。

---

## 23. 后续工作

下一篇：

**JRX-M3-006《Method IR 与指令提升规范》**

主要内容：

1. Method IR 总体模型。
2. Stackless IR。
3. JVM Stack-based Instruction 到 IR 的提升。
4. IR Value 与 Operation。
5. Basic Block 与 Terminator。
6. Branch 与 Switch。
7. Exception-aware IR。
8. 字节码来源映射。
9. IR Validation。
10. 与 Dominance、Loop Analysis、SSA 的集成契约。

