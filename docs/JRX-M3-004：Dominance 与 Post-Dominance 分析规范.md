# JRX-M3-004：Dominance 与 Post-Dominance 分析规范

- **规范编号**：JRX-M3-004
- **规范名称**：Dominance 与 Post-Dominance 分析规范
- **所属系列**：JRX-M3 — IR & Analysis
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：
  - JRX-M3-002《Control Flow Graph 与 Basic Block 模型规范》
  - JRX-M3-003《CFG 构建与异常控制流规范》
- **后续规范**：
  - JRX-M3-005《Loop Analysis 与自然循环规范》
  - JRX-M3-007《SSA 与 Phi Node 规范》
  - JRX-M3-009《Data Flow Analysis Framework 规范》

---

## 1. 目的

本规范定义 Classveil 对 Java 方法控制流图进行 Dominance 与 Post-Dominance 分析的统一模型、算法、接口及质量要求。

主要目标：

1. 建立基本块之间的支配关系。
2. 建立 Immediate Dominator 关系。
3. 构建 Dominator Tree。
4. 建立后支配关系及 Post-Dominator Tree。
5. 计算 Dominance Frontier。
6. 为 SSA 构建和 Phi Node 插入提供可靠的图分析接口。
7. 明确正常控制流、异常控制流和不可达节点的处理规则。
8. 为后续 Loop Analysis 提供支配关系查询能力。

本规范只负责图论层面的支配分析，不负责 SSA 构建、循环识别、控制依赖分析或 Java 源码结构恢复。

## 2. 设计原则

### 2.1 图分析与 CFG 分离

Dominance Analysis 是 CFG 的消费者，不得修改原始 CFG。

```mermaid
flowchart TD
    A["Method CFG"] --> B["CFG View Selection"]
    B --> C["Reachability Analysis"]
    C --> D["Dominator Analysis"]
    C --> E["Post-Dominator Analysis"]
    D --> F["Dominator Tree"]
    D --> G["Dominance Frontier"]
    E --> H["Post-Dominator Tree"]
    F --> I["Dominance Analysis Result"]
    G --> I
    H --> I
```

### 2.2 显式边过滤策略

CFG 同时包含正常控制流边和异常控制流边。不同分析目标可能需要不同的图视图。

因此，任何 Dominance 或 Post-Dominance 计算都必须明确声明 EdgeFilter。

禁止在算法内部隐式忽略异常边。

### 2.3 结果必须表达不确定性

分析结果至少区分：

- Complete：分析完整。
- Partial：部分节点或边无法参与分析。
- Unsupported：存在当前实现不支持的 CFG 结构。
- Failed：分析无法可靠完成。

不能将 Unsupported 或 Partial 结果当作 Complete。

### 2.4 确定性

相同 CFG、相同选项和相同算法实现，应产生稳定的结果。

节点遍历、集合输出、树节点顺序和 Frontier 输出必须采用确定性排序。

---

## 3. 核心术语

| 术语 | 定义 |
|---|---|
| Dominator | 支配节点 |
| Strict Dominator | 严格支配节点 |
| Immediate Dominator | 直接支配节点 |
| Dominator Tree | 支配树 |
| Dominance Frontier | 支配边界 |
| Post-Dominator | 后支配节点 |
| Immediate Post-Dominator | 直接后支配节点 |
| Post-Dominator Tree | 后支配树 |
| Reachable Block | 从指定入口可达的基本块 |
| Exit-Reachable Block | 能够到达指定 Exit 的基本块 |
| Edge Filter | 控制流边选择策略 |
| Virtual Exit | 用于多出口统一分析的虚拟出口节点 |

---

## 4. Dominance 数学模型

### 4.1 控制流图

给定方法控制流图：

\[
G=(V,E,Entry,Exit)
\]

其中：

- \(V\)：基本块集合。
- \(E\)：控制流边集合。
- \(Entry\)：方法入口。
- \(Exit\)：虚拟正常出口。
- \(E=E_N\cup E_X\)。
- \(E_N\)：正常控制流边。
- \(E_X\)：异常控制流边。

Dominance 分析不直接使用原始图，而使用指定边过滤策略得到的分析视图：

\[
G_f=(V,E_f,Entry)
\]

其中：

\[
E_f \subseteq E
\]

### 4.2 Dominator 定义

节点 \(d\) 支配节点 \(n\)，当且仅当从入口 Entry 到达 n 的每一条路径都经过 d。

记为：

\[
d \ dom\ n
\]

对于入口节点：

\[
Entry\ dom\ Entry
\]

入口节点支配所有入口可达节点。

### 4.3 Strict Dominator

如果：

\[
d\ dom\ n \land d\neq n
\]

则 d 是 n 的严格支配节点。

### 4.4 Immediate Dominator

对于非入口可达节点 n，其 Immediate Dominator 是严格支配 n 的节点中距离 n 最近的唯一节点。

记为：

\[
idom(n)
\]

入口节点没有 Immediate Dominator。

### 4.5 Dominator 集合

对于入口可达节点：

\[
Dom(Entry)=\{Entry\}
\]

对于其他节点：

\[
Dom(n)=\{n\}\cup
\bigcap_{p\in Pred(n)}Dom(p)
\]

其中 Pred(n) 必须使用当前 EdgeFilter 产生的前驱集合。

该递推式主要用于定义语义、测试 Oracle 和小图参考实现。

---

## 5. Dominator Tree

### 5.1 定义

Dominator Tree 是由 Immediate Dominator 关系构成的有根树：

\[
T_D=(V_R,E_D)
\]

其中：

- \(V_R\)：入口可达节点集合。
- \(E_D\)：Immediate Dominator 父子关系。

如果：

\[
idom(n)=d
\]

则 Dominator Tree 中存在：

\[
(d,n)\in E_D
\]

### 5.2 树结构要求

必须满足：

1. 入口节点是唯一根节点。
2. 每个非入口可达节点有且仅有一个父节点。
3. 不存在环。
4. 所有入口可达节点都属于 Dominator Tree。
5. 不可达节点不得被错误加入该树。

### 5.3 Dominator Tree 查询能力

至少支持：

- 获取节点的 Immediate Dominator。
- 获取节点的直接支配子节点。
- 判断节点 a 是否支配节点 b。
- 获取节点的支配祖先链。
- 获取节点的支配树深度。
- 获取节点的 DFS 入序和出序。
- 获取 Dominator Tree 的根节点。

建议通过 DFS 时间区间优化支配关系查询：

\[
a\ dom\ b
\iff
tin(a)\le tin(b)
\land tout(b)\le tout(a)
\]

其中 tin/tout 为 Dominator Tree DFS 区间。

---

## 6. Dominance Frontier

### 6.1 定义

节点 x 的 Dominance Frontier 表示：

> x 支配某个节点的至少一个前驱，但 x 不严格支配该节点。

记为：

\[
DF(x)=
\{y\mid
\exists p\in Pred(y):
x\ dom\ p
\land
x\not\ strictly\ dom\ y
\}
\]

### 6.2 设计用途

Dominance Frontier 是 SSA Phi Node 插入的重要基础。

典型场景：

```mermaid
flowchart TD
    A["Entry"] --> B["Branch"]
    B --> C["Left"]
    B --> D["Right"]
    C --> E["Merge"]
    D --> E
    E --> F["Exit"]
```

在上述结构中，Branch 支配 Left、Right 和 Merge，但 Left、Right 分别定义的变量需要在 Merge 处进行合并。

Dominance Frontier 为 SSA 构建提供候选合并位置。

### 6.3 计算约束

本规范负责计算 Dominance Frontier，不负责：

- 变量定义点收集。
- 变量活跃性分析。
- Phi Node 插入。
- Phi Operand 填充。
- SSA Renaming。

上述工作由 JRX-M3-007 负责。

### 6.4 计算公式

对于节点 b：

\[
DF(b)=
\bigcup_{s\in Succ(b)}
\{y\mid
b\ dom\ y
\land
y\neq idom(s)
\}
\]

该表达式仅适用于正确构造的 Dominator Tree 和选定 CFG 视图。

实现时必须保证对多重边进行节点级去重，不能因为两个不同 Edge 指向同一个节点而产生重复 Frontier 节点。

### 6.5 输出要求

每个可达节点都应具有一个 Dominance Frontier 集合，即使集合为空。

输出按 BasicBlockId 稳定排序。

---

## 7. Post-Dominance 数学模型

### 7.1 定义

节点 p 后支配节点 n，当且仅当从 n 到指定 Exit 的所有有效路径都经过 p。

记为：

\[
p\ postdom\ n
\]

Post-Dominance 是基于反向控制流图的支配分析。

### 7.2 Immediate Post-Dominator

对于具有有效 Exit 路径的节点 n，其 Immediate Post-Dominator 是严格后支配 n 且距离 n 最近的唯一节点。

记为：

\[
ipdom(n)
\]

### 7.3 多出口统一处理

方法可能存在多个正常出口，例如：

- 多个 return 基本块。
- 多个返回路径。
- 多个显式终止节点。

分析时应建立虚拟 Super Exit：

```mermaid
flowchart TD
    A["Return Block A"] --> X["Virtual Super Exit"]
    B["Return Block B"] --> X
    C["Return Block C"] --> X
```

虚拟 Super Exit 不属于原始 CFG，不得写回 CFG。

### 7.4 无 Exit 路径节点

以下情况必须单独处理：

- 无限循环。
- 无法到达正常出口的循环。
- 永不返回的方法路径。
- 不可达代码。
- 异常逃逸导致没有正常返回的路径。

不能将没有路径到达 Super Exit 的节点错误地纳入普通 Post-Dominator Tree。

推荐采用以下处理方式：

1. 从 Super Exit 在反向图中进行可达性分析。
2. 仅将能够到达 Super Exit 的节点纳入标准 Post-Dominator Analysis。
3. 不能到达 Super Exit 的节点标记为 NoExitPath。
4. 对 NoExitPath 节点不提供普通 Post-Dominator 结论。
5. 如果需要分析无出口区域，应在未来独立定义无限执行语义，而不是将其伪装成普通后支配结果。

### 7.5 Post-Dominator Tree

对于能够到达 Super Exit 的节点，构建以 Super Exit 为根的 Post-Dominator Tree。

必须满足：

- Super Exit 是唯一根节点。
- 每个其他纳入分析的节点有唯一 Immediate Post-Dominator。
- 所有纳入分析的节点均可沿后支配关系到达 Super Exit。
- NoExitPath 节点不进入该树。

---

## 8. 正常控制流与异常控制流策略

### 8.1 EdgeFilter

定义：

```rust
pub enum EdgeFilter {
    NormalOnly,
    NormalAndExceptional,
    ExceptionalOnly,
}
```

语义：

| 策略 | 正常边 | 异常边 | 典型用途 |
|---|---:|---:|---|
| NormalOnly | 包含 | 排除 | 常规结构化控制流分析 |
| NormalAndExceptional | 包含 | 包含 | 完整方法控制流分析 |
| ExceptionalOnly | 排除 | 包含 | 异常路径专项分析 |

ExceptionalOnly 是诊断用途，不建议用于默认 Dominance 结果。

### 8.2 默认策略

推荐默认策略：

| 分析类型 | 默认策略 | 说明 |
|---|---|---|
| Dominance | NormalOnly | 为常规控制结构分析提供稳定视图 |
| Post-Dominance | NormalOnly | 与常规结构化控制流保持一致 |
| SSA Dominance | 由 M3-007 显式指定 | 必须与 SSA 输入 CFG 视图一致 |
| 异常路径分析 | NormalAndExceptional | 显式考虑异常边 |

注意：

NormalOnly 的 Dominance 结果不能被解释为完整 JVM 执行语义下的控制流支配关系。

当 M3-007 选择 NormalAndExceptional 构建 SSA 时，必须使用相同 EdgeFilter 重新计算或复用对应视图的 Dominance 和 Dominance Frontier。

### 8.3 异常边分析注意事项

异常边不是普通条件分支。

异常边可能代表：

- 某条指令执行期间发生异常。
- 一个受保护区间内的异常转移。
- 一个或多个 Handler 的潜在接收路径。

M3-003 定义的 ConservativeProtectedRegion 异常边不意味着对应块中的每条指令都必然抛异常。

因此：

1. Dominance 必须保留异常边来源。
2. 不得把保守异常边解释为确定发生的运行时路径。
3. Post-Dominance 结果必须标明所采用的异常边策略。
4. 使用 NormalAndExceptional 时，结果应保留异常边保守性信息。
5. 不得将异常控制流的分析结果直接用于 Java try/finally 源码恢复。

---

## 9. 不可达节点处理

### 9.1 Reachability

Dominance 默认只针对从 CFG Entry 出发，在当前 EdgeFilter 下可达的节点。

\[
V_R=Reachable(Entry,E_f)
\]

### 9.2 不可达节点分类

```rust
pub enum BlockReachability {
    Reachable,
    Unreachable,
}
```

不可达节点：

- 不属于当前 Dominator Tree。
- 不具有当前入口下的 Immediate Dominator。
- 不参与当前 Dominance Frontier。
- 不得被错误地赋予 Entry 支配关系。

### 9.3 不可达区域

V1 可以保留不可达区域供诊断展示，但不要求构建完整的不可达子图 Dominator Forest。

未来若有需要，可以将不可达区域划分为独立分析分区，以各分区选定根节点执行单独的 Dominance Analysis。

该能力不属于当前强制交付范围。

### 9.4 结果状态

建议：

```rust
pub enum DominanceAvailability {
    Available,
    Unreachable,
    Unsupported,
}
```

Unavailable 结果不得通过伪造 Immediate Dominator 来填充。

---

## 10. 算法设计

### 10.1 算法候选

允许选择以下算法：

| 算法 | 特点 | 定位 |
|---|---|---|
| Iterative Dominator Sets | 简单直观 | 测试 Oracle、小图参考实现 |
| Cooper-Harvey-Kennedy | 实现相对简单、工程成熟 | V1 推荐候选 |
| Lengauer-Tarjan | 大图性能较好 | 后续性能优化候选 |

### 10.2 V1 推荐算法

推荐优先实现 Cooper-Harvey-Kennedy 算法。

理由：

1. 实现复杂度相对可控。
2. 易于验证和调试。
3. 对一般方法级 CFG 具有较好的工程适用性。
4. 能够满足 V1 Dominance Tree 构建需求。

不得仅凭理论复杂度判断算法优劣，必须通过真实 Class 文件和合成 CFG 性能测试验证。

### 10.3 算法选择策略

V1 不要求同时实现两种生产算法。

建议定义内部算法接口：

```rust
pub enum DominanceAlgorithm {
    CooperHarveyKennedy,
    LengauerTarjan,
}
```

实际可用算法由当前构建版本决定。

如果后续实现 Lengauer-Tarjan，应通过相同测试 Oracle 和 Regression Corpus 验证，不得改变 Dominance 对外语义。

### 10.4 复杂度

设：

- \(V\)：节点数量。
- \(E\)：边数量。

迭代支配集算法在简单实现中可能达到较高迭代成本，适合测试和小图参考。

Cooper-Harvey-Kennedy 算法在实际 CFG 中通常具有良好表现，但其具体复杂度取决于图结构和迭代次数。

Lengauer-Tarjan 算法具有接近线性时间的理论性能表现，适合大型图优化。

性能报告必须区分：

- CFG 节点数量。
- CFG 边数量。
- 迭代次数。
- Dominator Tree 构建时间。
- Dominance Frontier 计算时间。
- 内存使用情况。

不得将理论复杂度直接作为产品性能承诺。

---

## 11. Dominance Frontier 算法

### 11.1 计算步骤

1. 遍历所有可达 CFG 节点。
2. 获取节点的有效前驱。
3. 对前驱数量小于 2 的节点执行必要的局部处理。
4. 对具有多个有效前驱的节点，沿各前驱的 Dominator Tree 祖先链向上遍历。
5. 在达到该节点的 Immediate Dominator 时停止。
6. 将当前节点加入相应支配节点的 Frontier。
7. 对结果进行节点级去重和稳定排序。

### 11.2 实现约束

- 必须处理多重边。
- 必须处理自环。
- 必须处理不可约 CFG。
- 必须处理异常边过滤。
- 必须保证 Frontier 与 Dominator Tree 使用同一 EdgeFilter。
- 必须避免重复加入同一个 BasicBlockId。

### 11.3 与 SSA 的契约

M3-007 可以直接使用：

```rust
DominanceResult::frontier(block_id)
```

不允许 M3-007 根据 CFG 重新实现一套不一致的 Dominance Frontier 算法。

---

## 12. 统一数据模型

### 12.1 DominanceAnalysisOptions

```rust
pub struct DominanceAnalysisOptions {
    pub edge_filter: EdgeFilter,
    pub algorithm: DominanceAlgorithm,
    pub compute_frontier: bool,
    pub include_unreachable_metadata: bool,
}
```

### 12.2 DominanceResult

```rust
pub struct DominanceResult {
    pub graph_id: GraphId,
    pub edge_filter: EdgeFilter,
    pub algorithm: DominanceAlgorithm,
    pub entry: BasicBlockId,
    pub reachable_blocks: Vec<BasicBlockId>,
    pub unreachable_blocks: Vec<BasicBlockId>,
    pub immediate_dominators: DominatorMap,
    pub dominator_tree: DominatorTree,
    pub dominance_frontiers: Option<DominanceFrontierMap>,
    pub status: AnalysisStatus,
}
```

### 12.3 DominatorMap

```rust
pub struct DominatorMap {
    pub entries: Vec<DominatorEntry>,
}

pub struct DominatorEntry {
    pub block_id: BasicBlockId,
    pub immediate_dominator: Option<BasicBlockId>,
}
```

入口节点的 Immediate Dominator 为 None。

不可达节点不应出现在 immediate_dominators 中。

### 12.4 DominatorTree

```rust
pub struct DominatorTree {
    pub root: BasicBlockId,
    pub parent: Vec<DominatorTreeParent>,
    pub children: Vec<DominatorTreeChildren>,
    pub dfs_intervals: Vec<DominatorDfsInterval>,
}

pub struct DominatorTreeParent {
    pub block_id: BasicBlockId,
    pub parent_id: Option<BasicBlockId>,
}

pub struct DominatorTreeChildren {
    pub block_id: BasicBlockId,
    pub children: Vec<BasicBlockId>,
}

pub struct DominatorDfsInterval {
    pub block_id: BasicBlockId,
    pub tin: u32,
    pub tout: u32,
}
```

### 12.5 DominanceFrontierMap

```rust
pub struct DominanceFrontierMap {
    pub entries: Vec<DominanceFrontierEntry>,
}

pub struct DominanceFrontierEntry {
    pub block_id: BasicBlockId,
    pub frontier: Vec<BasicBlockId>,
}
```

### 12.6 PostDominanceResult

```rust
pub struct PostDominanceResult {
    pub graph_id: GraphId,
    pub edge_filter: EdgeFilter,
    pub virtual_exit: VirtualExitId,
    pub exit_reachable_blocks: Vec<BasicBlockId>,
    pub no_exit_path_blocks: Vec<BasicBlockId>,
    pub immediate_post_dominators: PostDominatorMap,
    pub post_dominator_tree: PostDominatorTree,
    pub status: AnalysisStatus,
}
```

### 12.7 Post-Dominance 状态

```rust
pub enum PostDominanceAvailability {
    Available,
    NoExitPath,
    Unreachable,
    Unsupported,
}
```

Post-Dominance 的查询 API 必须能够区分：

- 正常计算得到的后支配关系。
- 不存在 Exit 路径。
- 从当前 Entry 不可达。
- 当前图结构无法支持可靠分析。

### 12.8 分析状态

```rust
pub enum AnalysisStatus {
    Complete,
    Partial,
    Unsupported,
    Failed,
}
```

状态说明：

| 状态 | 含义 |
|---|---|
| Complete | 所有目标节点完成分析 |
| Partial | 存在部分无法计算的节点或结果 |
| Unsupported | 当前算法不支持输入结构 |
| Failed | 无法得到可信分析结果 |

---

## 13. API 设计

### 13.1 DominanceAnalyzer

```rust
pub trait DominanceAnalyzer {
    fn analyze(
        &self,
        cfg: &ControlFlowGraph,
        options: &DominanceAnalysisOptions,
    ) -> Result<DominanceResult, DominanceError>;
}
```

### 13.2 PostDominanceAnalyzer

```rust
pub trait PostDominanceAnalyzer {
    fn analyze(
        &self,
        cfg: &ControlFlowGraph,
        options: &PostDominanceAnalysisOptions,
    ) -> Result<PostDominanceResult, DominanceError>;
}
```

### 13.3 查询接口

```rust
impl DominanceResult {
    pub fn immediate_dominator(
        &self,
        block: BasicBlockId,
    ) -> Option<BasicBlockId>;

    pub fn dominates(
        &self,
        dominator: BasicBlockId,
        target: BasicBlockId,
    ) -> Option<bool>;

    pub fn frontier(
        &self,
        block: BasicBlockId,
    ) -> Option<&[BasicBlockId]>;
}
```

返回值语义：

- `Some(true)`：能够证明支配关系成立。
- `Some(false)`：能够证明支配关系不成立。
- `None`：节点不属于当前分析域或结果不可用。

Post-Dominance 使用对应的查询接口，并额外暴露 NoExitPath 状态。

### 13.4 取消与资源预算

```rust
pub struct DominanceExecutionOptions {
    pub max_nodes: Option<usize>,
    pub max_edges: Option<usize>,
    pub max_iterations: Option<usize>,
    pub cancellation: CancellationToken,
}
```

约束：

1. 分析开始前检查节点和边预算。
2. 迭代算法在每轮迭代检查取消状态。
3. Frontier 计算必须支持取消。
4. 资源超限返回明确错误。
5. 不得发布部分构建且未经标记的 DominanceResult。

具体 CancellationToken 复用 JRX-TECH-009，不重复定义。

---

## 14. 错误模型

```rust
pub enum DominanceError {
    InvalidCfg,
    MissingEntry,
    InvalidEdgeReference,
    UnsupportedGraphStructure,
    ResourceLimitExceeded,
    Cancelled,
    AlgorithmDidNotConverge,
    InternalInvariantViolation,
}
```

错误应接入统一错误体系，复用 JRX-TECH-005 的 Engine Contract。

不得通过 panic 处理不可信 CFG 输入。

---

## 15. 验证与一致性约束

### 15.1 Dominator Tree 验证

必须验证：

1. Root 等于 CFG Entry。
2. 每个入口可达非根节点恰有一个父节点。
3. 不存在父子环。
4. 所有树节点均来自当前可达子图。
5. 每条父子关系符合 Immediate Dominator Map。
6. DFS 时间区间有效。
7. 支配关系查询与 Dominator Tree 祖先关系一致。

### 15.2 Dominance Frontier 验证

必须验证：

1. Frontier 中所有节点均属于当前分析域。
2. Frontier 不存在重复节点。
3. Frontier 与所选 EdgeFilter 一致。
4. 对小图，和集合迭代 Oracle 的结果一致。
5. 不可达节点不进入 Frontier。

### 15.3 Post-Dominator 验证

必须验证：

1. Super Exit 作为唯一根。
2. 所有树节点均能够到达 Super Exit。
3. NoExitPath 节点不进入普通 Post-Dominator Tree。
4. 多出口连接正确。
5. 反向图的前驱、后继关系正确。
6. Post-Dominator 查询与树祖先关系一致。

### 15.4 不变量

对于 Dominator：

\[
idom(n)\ dom\ n
\]

对于 Dominator Tree：

\[
a\ dom\ b
\iff
a\text{ 是 }b\text{ 的树祖先或自身}
\]

对于 Post-Dominator：

\[
ipdom(n)\ postdom\ n
\]

对于 Post-Dominator Tree：

\[
a\ postdom\ b
\iff
a\text{ 是 }b\text{ 的后支配树祖先或自身}
\]

以上不变量仅对各自有效分析域中的节点成立。

---

## 16. 测试规范

### 16.1 Unit Tests

| 编号 | 场景 | 验证目标 |
|---|---|---|
| UT-001 | 单节点 CFG | Entry 自支配 |
| UT-002 | 直线 CFG | 链式支配关系 |
| UT-003 | Diamond CFG | 分支汇合 |
| UT-004 | Nested Branch | 嵌套支配关系 |
| UT-005 | Loop Back Edge | 回边支配关系 |
| UT-006 | Self Loop | 自环处理 |
| UT-007 | Multiple Exit | 多出口后支配 |
| UT-008 | Unreachable Block | 不可达节点隔离 |
| UT-009 | Multiple Edges | 多重边去重 |
| UT-010 | Dominance Frontier | Frontier 正确性 |

### 16.2 CFG Integration Tests

必须覆盖：

- 正常分支。
- Switch 多分支。
- 嵌套条件分支。
- 异常 Handler。
- 同一块对应多个 ExceptionTable 范围。
- 多个 Handler 指向同一目标。
- Return 与 Throw 混合。
- 保守异常边。
- 不可约 CFG。

### 16.3 Post-Dominance Tests

| 编号 | 场景 | 预期 |
|---|---|---|
| PD-001 | 单一 Return | 唯一出口 |
| PD-002 | 多 Return | Virtual Super Exit |
| PD-003 | Diamond | 汇合节点后支配关系 |
| PD-004 | Infinite Loop | NoExitPath |
| PD-005 | Return 与 Infinite Loop | 分别标记 |
| PD-006 | 无正常出口 | 无普通 Post-Dominator Tree 节点，Super Exit 除外 |
| PD-007 | 不可达 Return | 不混入 Entry 分析域 |
| PD-008 | Exceptional Exit | 根据 EdgeFilter 分别验证 |

### 16.4 Differential Tests

对于随机生成的小型 CFG：

1. 使用生产 Dominance 算法计算结果。
2. 使用 Iterative Dominator Sets 参考算法计算结果。
3. 对比 Dominator 集合和 Immediate Dominator。
4. 对比 Dominance Frontier。
5. 对比 Post-Dominator 结果。
6. 对不同 EdgeFilter 分别执行。

生产算法和 Oracle 不一致时，必须阻止结果进入 Regression Corpus。

### 16.5 Fuzz Tests

输入包括：

- 随机节点数量。
- 随机边关系。
- 自环。
- 多重边。
- 不可约图。
- 不可达区域。
- 多出口。
- 无出口路径。
- 正常边和异常边混合。

要求：

- 不崩溃。
- 不死循环。
- 不产生非法树。
- 不违反资源预算。
- 取消操作可及时响应。
- 结果具有确定性。

---

## 17. 性能要求

性能测试至少覆盖：

| 数据集 | 节点规模 | 目的 |
|---|---:|---|
| CFG-SMALL | 1–50 | 基础方法 |
| CFG-MEDIUM | 51–500 | 普通业务方法 |
| CFG-LARGE | 501–5,000 | 大型方法 |
| CFG-STRESS | 5,001–50,000 | 压力测试 |

以上是测试规模，不是产品性能承诺。

需要测量：

- Dominance 计算时间。
- Post-Dominance 计算时间。
- Frontier 计算时间。
- Dominator Tree 构建时间。
- 峰值内存。
- 取消响应时间。
- 资源预算命中情况。

优化不得改变结果语义。

---

## 18. 与其他模块的边界

| 模块 | 责任 |
|---|---|
| M1 Class Foundation | 提供字节码、指令和 ExceptionTable |
| M2 JVM Semantic | 提供指令语义和 Frame State |
| M3-002 CFG Model | 提供 CFG 数据结构 |
| M3-003 CFG Builder | 构建正常与异常控制流 |
| M3-004 Dominance | 支配、后支配和 Dominance Frontier |
| M3-005 Loop Analysis | 使用 Dominance 识别自然循环 |
| M3-006 Method IR | 将 JVM 指令提升为 Method IR |
| M3-007 SSA | 使用 Dominance Tree 和 Frontier 构建 SSA |
| M3-008 Def-Use | 构建定义使用链 |
| M3-009 Data Flow | 提供通用数据流分析框架 |
| M4 Java Semantic Recovery | 使用 M3 分析结果恢复 Java 语义 |

### 18.1 与 M3-005 的边界

本规范提供支配关系。

M3-005 负责：

- Back Edge 识别。
- Natural Loop 构建。
- Loop Nesting。
- Loop Header。
- Loop Exit。

### 18.2 与 M3-007 的边界

本规范提供：

- Immediate Dominator。
- Dominator Tree。
- Dominance Frontier。
- 支配关系查询。

M3-007 负责：

- SSA Value。
- Phi Node。
- Variable Definition。
- SSA Renaming。
- Phi Operand。
- SSA Validation。

M3-007 必须声明其 SSA 所使用的 EdgeFilter，并保证与 Dominance Result 一致。

---

## 19. 安全与可靠性

1. CFG 输入视为不可信数据。
2. 节点与边索引必须执行边界检查。
3. 不允许使用无限制递归遍历大型图。
4. 遍历实现优先采用显式栈。
5. 必须设置资源预算。
6. 必须支持任务取消。
7. 必须保证分析失败不污染原始 CFG。
8. 不允许因算法不收敛而无限循环。
9. 不得将部分分析结果标记为 Complete。
10. 所有结果应记录 CFG 标识、EdgeFilter、算法版本和分析状态。

---

## 20. 交付物

本规范对应的工程交付物：

| 编号 | 交付物 |
|---|---|
| DEL-001 | Dominance Data Model |
| DEL-002 | Dominator Algorithm |
| DEL-003 | Dominator Tree |
| DEL-004 | Dominance Frontier |
| DEL-005 | Post-Dominance Algorithm |
| DEL-006 | Post-Dominator Tree |
| DEL-007 | EdgeFilter Integration |
| DEL-008 | Reachability Classification |
| DEL-009 | Dominance Validator |
| DEL-010 | Post-Dominance Validator |
| DEL-011 | Unit & Integration Tests |
| DEL-012 | Differential & Fuzz Tests |
| DEL-013 | Performance Benchmark |
| DEL-014 | M3-005 / M3-007 Integration Contract |

---

## 21. 验收标准

满足以下全部条件，才可判定本模块工程实现验收通过：

- [ ] 支持指定 EdgeFilter。
- [ ] 能够计算所有入口可达节点的 Dominance。
- [ ] 能够正确构建 Dominator Tree。
- [ ] 支持 Immediate Dominator 查询。
- [ ] 支持 DFS 区间支配关系查询。
- [ ] 能够计算 Dominance Frontier。
- [ ] 能够构建多出口 Virtual Super Exit。
- [ ] 能够正确计算 Post-Dominance。
- [ ] 能够标记 NoExitPath 节点。
- [ ] 不可达节点不会混入入口 Dominator Tree。
- [ ] 正常边和异常边语义不混淆。
- [ ] 通过随机 CFG 差分测试。
- [ ] 通过 Fuzz Tests。
- [ ] 通过资源预算和取消测试。
- [ ] 输出结果具有确定性。
- [ ] M3-005 和 M3-007 集成契约通过。

规范文档生成不代表上述代码实现和测试已经完成。

---

## 22. 架构决策记录

### JRX-M3-ADR-039：Dominance 独立分析模块

**决策**：Dominance 与 CFG Builder 分离。

**原因**：CFG 构建与支配分析具有不同职责和算法生命周期。

### JRX-M3-ADR-040：Dominance 使用显式 EdgeFilter

**决策**：所有分析必须显式声明正常边和异常边策略。

**原因**：避免不同分析模块对异常控制流产生不一致解释。

### JRX-M3-ADR-041：V1 优先 Cooper-Harvey-Kennedy

**决策**：优先实现 Cooper-Harvey-Kennedy 算法，保留替换为 Lengauer-Tarjan 的能力。

**原因**：降低 V1 实现复杂度，并通过基准测试决定后续优化。

### JRX-M3-ADR-042：不可达节点不参与入口 Dominator Tree

**决策**：默认只分析 Entry 可达子图。

**原因**：避免人为构造不符合入口可达语义的支配关系。

### JRX-M3-ADR-043：Post-Dominance 使用 Virtual Super Exit

**决策**：将多个正常出口统一连接到虚拟 Super Exit。

**原因**：统一多出口方法的后支配计算。

### JRX-M3-ADR-044：NoExitPath 独立分类

**决策**：无法到达 Super Exit 的节点不进入普通 Post-Dominator Tree。

**原因**：避免无限循环和无正常出口路径产生错误的后支配结论。

### JRX-M3-ADR-045：Dominance Frontier 由本模块提供

**决策**：Dominance Frontier 作为 M3-004 的标准输出能力。

**原因**：为 M3-007 提供统一的 SSA Phi Node 插入基础。

### JRX-M3-ADR-046：迭代支配集算法作为测试 Oracle

**决策**：允许实现简单参考算法用于小型 CFG 差分测试。

**原因**：独立验证生产算法的正确性。

### JRX-M3-ADR-047：分析结果必须携带 EdgeFilter

**决策**：Dominance 和 Post-Dominance 结果均记录使用的 EdgeFilter。

**原因**：避免下游模块误用不同 CFG 视图的分析结果。

---

## 23. 后续工作

下一篇：

**JRX-M3-005《Loop Analysis 与自然循环规范》**

将基于本篇的 Dominator Tree 和支配关系，定义：

1. Back Edge。
2. Natural Loop。
3. Loop Header。
4. Loop Body。
5. Loop Exit。
6. Nested Loop。
7. Loop Nesting Tree。
8. 不可约控制流图处理。
9. Loop Analysis Result。
10. 与 Method IR、SSA 的集成契约。

