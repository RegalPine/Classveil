# JRX-M3-002：Control Flow Graph 与 Basic Block 模型规范

## 1. 文档信息

| 属性 | 内容 |
|---|---|
| 文档编号 | JRX-M3-002 |
| 文档名称 | Control Flow Graph 与 Basic Block 模型规范 |
| 所属产品 | Classveil |
| 所属阶段 | M3 — IR & Analysis |
| 文档版本 | 1.0 |
| 文档状态 | 设计规范 |
| 前置规范 | JRX-M3-001 |
| 关联规范 | JRX-M1-005、JRX-M1-007、JRX-M1-008、JRX-M2-007、JRX-M2-009 |
| 后续规范 | JRX-M3-003 |

---

## 2. 设计目标

### 2.1 建设目标

建立统一的 JVM Method Control Flow Graph 模型，将方法中的字节码指令组织为基本块，并通过有向边表达控制流关系。

CFG 必须支持：

1. 方法级控制流图。
2. 基本块划分。
3. 指令与基本块映射。
4. 正常控制流边。
5. 异常控制流边。
6. 条件分支。
7. 无条件分支。
8. Switch 多分支。
9. 方法入口与出口。
10. 不可达基本块。
11. 多前驱与多后继关系。
12. Dominance、Loop、IR 等下游分析。

### 2.2 核心设计原则

| 原则 | 说明 |
|---|---|
| Method Scoped | 每个 CFG 对应一个方法 |
| Directed Graph | 控制流使用有向图 |
| Explicit Edges | 所有控制流关系显式表达 |
| Instruction Traceability | 保留字节码指令来源 |
| Normal/Exceptional Separation | 正常和异常边分离 |
| Stable Identity | Block 和 Edge 具有稳定的图内标识 |
| Immutable Result | 已完成 CFG 以不可变方式供下游使用 |
| Deterministic Ordering | 图节点、边和序列化顺序确定 |
| Semantic Reuse | 复用 M1/M2 模型 |

---

## 3. CFG 定义

### 3.1 数学定义

对于一个 Java 方法，定义其控制流图：

\[
CFG(M) = (V, E, Entry, Exit)
\]

其中：

| 符号 | 含义 |
|---|---|
| \(M\) | 当前分析的方法 |
| \(V\) | Basic Block 集合 |
| \(E\) | Control Flow Edge 集合 |
| \(Entry\) | 方法入口 |
| \(Exit\) | 方法出口集合 |

进一步定义：

\[
E = E_N \cup E_X
\]

其中：

- \(E_N\)：Normal Control Flow Edges。
- \(E_X\)：Exceptional Control Flow Edges。

两种边必须能够被独立查询和分析。

### 3.2 方法级隔离

一个 CFG 只能表示一个 Method。

不同 Method 之间不得共享 BasicBlockId 或 EdgeId 的图内语义。

方法调用不是 CFG 中跨方法的控制流边。

例如：

```java
int calculate(int x) {
    int y = normalize(x);
    return y + 1;
}
```

`normalize(x)` 在当前方法 CFG 中表示为方法调用指令，而不是跳转到 `normalize` 方法内部。

### 3.3 CFG 与调用图的区别

| 对象 | 表示内容 |
|---|---|
| CFG | 单个方法内部的控制流 |
| Call Graph | 方法之间的调用关系 |
| Class Dependency Graph | 类之间的依赖关系 |
| Data Flow Graph | 数据定义和使用关系 |

M3-002 只定义 CFG，不建立 Call Graph。

---

## 4. Basic Block 模型

### 4.1 定义

Basic Block 是一段连续的字节码指令序列，满足：

1. 只有一个入口。
2. 除第一条指令外，不允许从外部跳转进入中间指令。
3. 除最后一条指令外，不允许从内部指令直接离开基本块。
4. 块内指令按原始字节码顺序排列。
5. 控制流转移由基本块终结指令决定，或由异常边关联信息补充。

基本块中的正常执行顺序是顺序执行。

异常控制流不要求所有受保护指令都单独成为基本块。

### 4.2 基本块属性

```rust
pub struct BasicBlock {
    pub id: BasicBlockId,

    pub start_offset: BytecodeOffset,
    pub end_offset: BytecodeOffset,

    pub instructions: Vec<InstructionId>,

    pub predecessors: Vec<EdgeId>,
    pub successors: Vec<EdgeId>,

    pub terminator: BasicBlockTerminator,

    pub flags: BasicBlockFlags,
}
```

字段说明：

| 字段 | 说明 |
|---|---|
| id | 图内唯一标识 |
| start_offset | 首条指令字节码偏移 |
| end_offset | 最后一条指令的结束偏移，不包含该位置 |
| instructions | 块内指令 ID，保持原始顺序 |
| predecessors | 指向当前块的边 |
| successors | 从当前块出发的边 |
| terminator | 块的正常控制流终结语义 |
| flags | 基本块属性 |

### 4.3 Block ID

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BasicBlockId(pub u32);
```

要求：

- 在一个 CFG 内唯一。
- 不要求跨分析运行保持相同 ID。
- 默认按照基本块起始字节码偏移排序分配。
- 虚拟基本块使用独立的 ID 分配区域或独立节点类型。
- 不得将 ID 数值本身作为程序语义。

### 4.4 字节码范围

基本块采用半开区间：

\[
[start\_offset, end\_offset)
\]

例如：

```text
Block A:
  start_offset = 0
  end_offset   = 12

Block B:
  start_offset = 12
  end_offset   = 19
```

Block A 包含偏移位于 0 至 11 的指令。

不得将 end_offset 解释为最后一条指令的起始偏移。

### 4.5 基本块类型

```rust
pub enum BasicBlockKind {
    Entry,
    Normal,
    ExceptionHandler,
    Exit,
    Unreachable,
}
```

说明：

| 类型 | 含义 |
|---|---|
| Entry | 方法入口节点 |
| Normal | 普通字节码基本块 |
| ExceptionHandler | 异常处理入口 |
| Exit | 方法出口节点 |
| Unreachable | 不可达代码块 |

实现时必须注意：不可达性是基于指定 CFG 边集合的图可达性结论，而不是对代码运行时永远不可执行的证明。

如果某个 Handler Entry 同时是普通跳转目标，应保留其 Handler 属性，不能简单将其覆盖为 Normal。

因此，实际实现可以将 Kind 与 Flags 分离，避免一个枚举无法表达多个独立属性。

推荐：

```rust
pub struct BasicBlockFlags {
    pub is_entry: bool,
    pub is_handler_entry: bool,
    pub is_exit: bool,
    pub is_unreachable: bool,
    pub is_synthetic: bool,
}
```

---

## 5. Basic Block Leader 模型

### 5.1 Leader 定义

Leader 是一个基本块的第一条字节码指令。

所有 Leader 集合确定后，按照字节码顺序划分连续指令序列，形成基本块。

### 5.2 Leader 识别规则

必须识别以下 Leader：

| 编号 | 规则 | Leader 来源 |
|---|---|---|
| L-01 | 方法第一条指令 | Method Entry |
| L-02 | 条件分支目标 | Branch Target |
| L-03 | 无条件分支目标 | Branch Target |
| L-04 | Switch Case 目标 | Switch Target |
| L-05 | Switch Default 目标 | Default Target |
| L-06 | 条件分支后的下一条指令 | Conditional Fall-through |
| L-07 | Switch 指令后的下一条指令 | Switch Fall-through Boundary |
| L-08 | 无条件控制转移后的下一条指令 | Disconnected Code Boundary |
| L-09 | 返回或抛出指令后的下一条指令 | Disconnected Code Boundary |
| L-10 | 异常 Handler 入口 | Handler Entry |
| L-11 | Exception Protected Range 的必要边界 | Exception Range Boundary |

### 5.3 重要边界说明

#### 5.3.1 条件分支

例如：

```java
if (x > 0) {
    return 1;
}
return 0;
```

条件分支指令的目标必须成为 Leader。

条件分支后继指令也必须成为 Leader，因为该位置对应条件不成立时的 Fall-through 路径。

#### 5.3.2 无条件跳转

无条件跳转目标必须成为 Leader。

跳转之后的下一条指令，即使没有正常控制流前驱，也必须作为潜在独立基本块边界处理，以保留死代码结构。

#### 5.3.3 Switch

Switch 的所有 Case Target 和 Default Target 必须成为 Leader。

Switch 后继指令不得错误地当作正常 Fall-through。若它不是某个显式目标，也应作为后续字节码序列的边界进行保守划分。

#### 5.3.4 返回与抛出

Return 和显式 Throw 终结当前正常控制流路径。

其后的字节码若存在，应作为独立代码区域保留，不得并入已终结基本块。

#### 5.3.5 Exception Protected Range

异常表使用半开区间：

\[
[start\_pc, end\_pc)
\]

Protected Range 的边界应在基本块划分时予以考虑。

但是：

**不得将 Protected Range 中的每一条指令都强制切分成单独基本块。**

只有当保护区间边界位于指令之间、且该位置是有效指令边界时，才需要形成对应的块边界。

异常边的精确建立粒度由 JRX-M3-003 定义。

---

## 6. Control Flow Edge 模型

### 6.1 边定义

Control Flow Edge 表示两个基本块之间存在控制流关系。

```rust
pub struct ControlFlowEdge {
    pub id: EdgeId,

    pub source: BasicBlockId,
    pub target: BasicBlockId,

    pub kind: ControlFlowEdgeKind,
}
```

### 6.2 Edge ID

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EdgeId(pub u32);
```

要求：

- 在单个 CFG 内唯一。
- 允许两个不同语义的边连接同一对 Block。
- 不允许根据 source 和 target 唯一确定 Edge。
- Edge ID 不承载语义信息。

### 6.3 边类型

```rust
pub enum ControlFlowEdgeKind {
    Normal(NormalEdgeKind),
    Exceptional(ExceptionEdgeKind),
}
```

正常边：

```rust
pub enum NormalEdgeKind {
    FallThrough,
    ConditionalTrue,
    ConditionalFalse,
    Unconditional,
    SwitchCase {
        key: i32,
    },
    SwitchDefault,
}
```

异常边：

```rust
pub struct ExceptionEdgeKind {
    pub handler_index: u16,
    pub catch_type: Option<ClassTypeId>,
}
```

### 6.4 边语义

| 边类型 | 说明 |
|---|---|
| FallThrough | 顺序执行到下一基本块 |
| ConditionalTrue | 条件成立路径 |
| ConditionalFalse | 条件不成立路径 |
| Unconditional | 无条件跳转 |
| SwitchCase | 指定 Case 路径 |
| SwitchDefault | 默认路径 |
| Exceptional | 异常转移至 Handler |

### 6.5 多重边

CFG 必须支持多重边。

例如：

```java
switch (x) {
    case 1:
    case 2:
        return 10;
    default:
        return 0;
}
```

多个 Case 可能指向同一目标块。

不同 Case 的语义信息必须保留，不得因为 source 和 target 相同而错误合并。

### 6.6 异常边元数据

异常边需要保留对应 ExceptionTable 条目的身份。

推荐增加：

```rust
pub struct ExceptionEdgeMetadata {
    pub exception_table_index: u16,
    pub protected_start: BytecodeOffset,
    pub protected_end: BytecodeOffset,
    pub handler_offset: BytecodeOffset,
    pub catch_type: Option<ClassTypeId>,
}
```

该结构是 CFG 对异常表的引用性元数据，不负责重新定义 M1 ExceptionTable。

如果多个异常边对应同一个 Handler，必须保留其来源关联，不能仅保存 Handler Block ID。

---

## 7. Entry 与 Exit 模型

### 7.1 方法入口

每个 CFG 必须有且只有一个逻辑入口。

推荐使用独立的 Entry 节点。

```text
Entry
  |
  v
Block 0
```

Entry 节点是合成节点，不对应真实字节码指令。

如果方法 Code 为空，应根据方法结构和 M1 校验结果确定 CFG 表示，不能伪造一个字节码块。

### 7.2 方法出口

方法出口分为：

- 正常返回出口。
- 异常传播出口。

建议采用单一虚拟 Exit 节点，并通过边类型区分不同出口语义。

```rust
pub enum ExitKind {
    NormalReturn,
    ExceptionalEscape,
}
```

虚拟 Exit 不对应真实字节码指令。

### 7.3 Return 终结

所有正常 Return 指令均应产生到虚拟 Exit 的正常出口边。

Return 类型由原始指令和 M2 语义确定。

### 7.4 Throw 终结

显式 `athrow` 结束当前正常控制流。

是否存在异常 Handler 路径，由 ExceptionTable 和异常语义决定。

若异常未被当前方法处理，应允许连接至 Exceptional Exit。

### 7.5 无后继路径

无正常后继不等同于方法返回。

CFG 必须区分：

- 正常返回。
- 异常传播。
- 不可达代码。
- 分析不完整。
- 非正常终止的未知情况。

不得把所有无后继 Block 自动连接为正常 Exit。

---

## 8. Basic Block Terminator

### 8.1 设计目标

Terminator 用于明确表达基本块最后一条指令的正常控制流语义。

```rust
pub enum BasicBlockTerminator {
    FallThrough,

    ConditionalBranch {
        condition: BranchCondition,
    },

    UnconditionalBranch,

    Switch,

    Return,

    Throw,

    LegacySubroutine,

    Unknown,
}
```

具体的分支目标和字节码来源由 Edge 和 Source Mapping 保存。

### 8.2 Terminator 与 Edge 的关系

| Terminator | 正常后继边 |
|---|---|
| FallThrough | 0 或 1 |
| ConditionalBranch | 2 个逻辑分支 |
| UnconditionalBranch | 1 个 |
| Switch | 多个 |
| Return | Exit |
| Throw | 不产生普通 Fall-through |
| LegacySubroutine | 由专门策略处理 |
| Unknown | 不能假定正常控制流 |

条件分支的两个逻辑后继可以指向同一个基本块，必须保留两条具有不同语义的边。

### 8.3 异常边与 Terminator

异常边不是普通 Terminator 的替代品。

一条普通指令可能存在：

- 正常执行后继。
- 一个或多个异常 Handler 后继。

因此异常边应独立于正常 Terminator 保存。

---

## 9. ControlFlowGraph 完整模型

### 9.1 数据结构

```rust
pub struct ControlFlowGraph {
    pub method_id: MethodId,

    pub entry: BasicBlockId,
    pub exit: BasicBlockId,

    pub blocks: Vec<BasicBlock>,
    pub edges: Vec<ControlFlowEdge>,

    pub instruction_to_block:
        HashMap<InstructionId, BasicBlockId>,

    pub offset_to_block:
        BTreeMap<BytecodeOffset, BasicBlockId>,

    pub metadata: CfgMetadata,
}
```

### 9.2 元数据

```rust
pub struct CfgMetadata {
    pub block_count: usize,
    pub normal_edge_count: usize,
    pub exceptional_edge_count: usize,

    pub is_complete: bool,
    pub has_legacy_subroutine: bool,

    pub construction_version: u32,
}
```

### 9.3 图访问接口

```rust
pub trait ControlFlowGraphView {
    fn entry(&self) -> BasicBlockId;

    fn exit(&self) -> BasicBlockId;

    fn block(&self, id: BasicBlockId)
        -> Option<&BasicBlock>;

    fn edge(&self, id: EdgeId)
        -> Option<&ControlFlowEdge>;

    fn predecessors(
        &self,
        block: BasicBlockId,
    ) -> &[EdgeId];

    fn successors(
        &self,
        block: BasicBlockId,
    ) -> &[EdgeId];
}
```

### 9.4 图遍历接口

```rust
pub enum EdgeFilter {
    NormalOnly,
    ExceptionalOnly,
    All,
}
```

```rust
pub trait CfgTraversal {
    fn reachable_blocks(
        &self,
        start: BasicBlockId,
        filter: EdgeFilter,
    ) -> Vec<BasicBlockId>;
}
```

实现必须保证遍历顺序确定。

### 9.5 图存储原则

1. Block 使用连续或稳定索引存储。
2. Edge 使用独立存储。
3. Predecessors 和 Successors 保存 Edge ID。
4. 不得只保存邻接 Block ID 而丢失边语义。
5. 指令映射必须能够从 InstructionId 查询 Block。
6. 偏移映射只允许有效指令起始偏移。
7. 虚拟节点不应伪造 BytecodeOffset。
8. 对外公开的数据结构不得暴露可随意修改的内部容器。

---

## 10. CFG 不变量

CFG 构建完成后必须满足以下不变量。

### 10.1 节点不变量

| 编号 | 约束 |
|---|---|
| CFG-I-001 | 每个 Block ID 唯一 |
| CFG-I-002 | 每个真实指令最多属于一个 Basic Block |
| CFG-I-003 | Block 内指令顺序与原字节码一致 |
| CFG-I-004 | Block 指令范围连续 |
| CFG-I-005 | Block 的偏移范围合法 |
| CFG-I-006 | Entry 唯一 |
| CFG-I-007 | Exit 唯一（采用单一虚拟 Exit 策略时） |

### 10.2 边不变量

| 编号 | 约束 |
|---|---|
| CFG-I-008 | Edge ID 唯一 |
| CFG-I-009 | Edge Source 必须存在 |
| CFG-I-010 | Edge Target 必须存在 |
| CFG-I-011 | 每条边必须具有明确类型 |
| CFG-I-012 | Predecessor 和 Successor 索引一致 |
| CFG-I-013 | 多重边不得错误合并 |
| CFG-I-014 | 异常边必须保留 Handler 来源 |

### 10.3 指令映射不变量

| 编号 | 约束 |
|---|---|
| CFG-I-015 | InstructionId 必须对应 M1 指令 |
| CFG-I-016 | Instruction Offset 必须与 Block 范围一致 |
| CFG-I-017 | offset_to_block 不得包含非指令起始位置 |
| CFG-I-018 | 不得静默遗漏不支持的指令 |

### 10.4 结构一致性

对每条 Edge：

```text
edge.source.successors 包含 edge.id
edge.target.predecessors 包含 edge.id
```

对每个 Block：

```text
block.successors 中的每条边 source 必须等于 block.id
block.predecessors 中的每条边 target 必须等于 block.id
```

所有不变量必须通过 CFG Validator 检查。

---

## 11. 可达性模型

### 11.1 可达性定义

可达性是相对于起点和边过滤策略的图论性质。

```rust
pub enum Reachability {
    Reachable,
    Unreachable,
    Unknown,
}
```

### 11.2 边过滤

CFG 至少支持三种可达性计算模式：

| 模式 | 参与边 |
|---|---|
| Normal | 仅正常边 |
| Exceptional | 仅异常边 |
| Combined | 正常边与异常边 |

默认用于完整方法控制流分析的可达性应采用 Combined。

### 11.3 不可达代码

不可达代码仍然需要保留在 CFG 中。

不得因为某个 Block 不可达而删除原始字节码。

不可达代码可能包含：

- 编译器生成的残留结构。
- 无法通过当前入口到达的代码。
- 字节码混淆结构。
- 非标准或异常生成的字节码。
- 需要供逆向分析展示的代码片段。

### 11.4 可达性与语义有效性

Unreachable 不意味着字节码非法。

CFG 可达性分析不能代替 M1 Class Validation 或 M2 Semantic Validation。

---

## 12. Legacy Subroutine 表示约束

### 12.1 涉及指令

需要特别处理历史 JVM 字节码中的：

- `jsr`
- `jsr_w`
- `ret`

### 12.2 设计要求

不得直接将这些指令当作普通 Goto 处理。

其子程序调用、返回地址和控制流关系具有特殊语义。

CFG 模型必须能够表达：

- Legacy Subroutine Terminator。
- Legacy Subroutine Call Edge。
- Legacy Subroutine Return 关系。
- 当前分析是否支持完整展开。

### 12.3 模型预留

```rust
pub enum LegacySubroutineStatus {
    NotPresent,
    Supported,
    PreservedUnsupported,
}
```

实际支持策略由 JRX-M3-003 确定。

如果实现不支持完整分析，应保留原始指令和相关关系，并将结果标记为 Unsupported 或 Partial。

---

## 13. CFG 与其他分析模型的关系

### 13.1 Dominance

Dominator 以 CFG 的节点和边为基础。

必须允许调用方明确选择：

- 仅正常控制流。
- 正常与异常控制流联合分析。

支配关系的具体语义及默认策略由 JRX-M3-004 定义。

### 13.2 Loop Analysis

Loop Analysis 通过 CFG 的 Back Edge 和 Dominance 识别自然循环。

CFG 本身不保存循环结论。

### 13.3 Method IR

IR Basic Block 应与 CFG Basic Block 保持可追溯关系。

但两者不要求具有相同的 ID 或相同数量。

例如：

- IR 可以插入合成指令。
- IR 可以把一条字节码指令拆分为多个 IR 操作。
- IR 可以将多条字节码指令合并为一个抽象操作。
- IR 可以表达 JVM 字节码中没有直接对应物的显式数据依赖。

### 13.4 SSA

SSA 依赖 CFG 的前驱关系。

异常边必须纳入 SSA 的控制流一致性设计。

### 13.5 Data Flow

Data Flow Analysis 可以基于 CFG 的正常边或完整边集合执行。

具体分析必须声明所采用的 EdgeFilter。

---

## 14. CFG 查询与工具接口

建议提供以下查询能力：

| 接口 | 功能 |
|---|---|
| get_block | 根据 ID 查询基本块 |
| get_edge | 根据 ID 查询边 |
| block_at_offset | 根据字节码偏移查询 Block |
| block_of_instruction | 查询指令所属 Block |
| predecessors | 查询前驱边 |
| successors | 查询后继边 |
| normal_successors | 查询正常后继 |
| exceptional_successors | 查询异常后继 |
| reachable_blocks | 查询可达 Block |
| unreachable_blocks | 查询不可达 Block |
| handler_blocks | 查询 Handler Entry |
| return_blocks | 查询正常返回 Block |
| exceptional_exit_blocks | 查询异常传播路径 |

查询接口应避免返回可变引用。

---

## 15. 性能与资源约束

### 15.1 时间复杂度目标

设：

- \(N\)：方法指令数量。
- \(V\)：基本块数量。
- \(E\)：控制流边数量。

CFG 数据模型的构建和基础索引操作应以线性复杂度为目标：

\[
O(N + V + E)
\]

具体构建算法由 JRX-M3-003 定义。

### 15.2 空间复杂度目标

CFG 模型应保持：

\[
O(N + V + E)
\]

不得为每个 Block 保存重复的完整 Method Instruction 列表。

### 15.3 大型方法

必须支持：

- 大量指令。
- 大量分支。
- 多个 Handler。
- 高密度异常表。
- 大量不可达代码。
- 多重边。
- 高扇入和高扇出节点。

必须设置合理资源预算，并复用统一 Task Runtime。

---

## 16. 测试规范

### 16.1 单元测试

| 测试编号 | 场景 |
|---|---|
| CFG-T-001 | 单基本块方法 |
| CFG-T-002 | 两个顺序基本块 |
| CFG-T-003 | 条件分支 |
| CFG-T-004 | 无条件跳转 |
| CFG-T-005 | Switch 多目标 |
| CFG-T-006 | 多 Case 指向同一目标 |
| CFG-T-007 | 多 Return |
| CFG-T-008 | Throw |
| CFG-T-009 | 不可达代码 |
| CFG-T-010 | 多 Handler |
| CFG-T-011 | 多重边 |
| CFG-T-012 | 虚拟 Entry/Exit |
| CFG-T-013 | Category 2 指令所在 Block |
| CFG-T-014 | Legacy Subroutine |
| CFG-T-015 | 指令与 Block 映射 |
| CFG-T-016 | Predecessor/Successor 一致性 |

### 16.2 属性测试

至少验证：

1. Block 内指令偏移严格递增。
2. 每个真实指令最多属于一个 Block。
3. 每条 Edge 的 Source 和 Target 均存在。
4. Predecessor/Successor 关系双向一致。
5. 所有指令映射可以反向查询。
6. 多重边保留各自语义。
7. CFG 序列化和反序列化不改变图语义。
8. 相同输入重复构建得到相同的规范化图结构。

### 16.3 Fuzz 测试

重点覆盖：

- 非法跳转目标。
- 重叠或异常 ExceptionTable。
- 非法 Handler Offset。
- 空方法 Code。
- 极端 Switch。
- 大量重复跳转目标。
- 非法指令边界。
- Legacy Subroutine。
- 不完整的 M1 输入模型。

M1 已经完成的字节码合法性验证不应在 M3 重复实现。M3 应验证 CFG 构建所依赖的前置契约，并正确处理未通过验证的输入。

---

## 17. 验收标准

### 17.1 模型验收

- [ ] CFG 方法级边界明确。
- [ ] BasicBlock 数据结构完整。
- [ ] Edge 数据结构完整。
- [ ] Normal/Exceptional Edge 区分明确。
- [ ] Entry/Exit 策略明确。
- [ ] Terminator 模型完整。
- [ ] Leader 规则明确。
- [ ] 不可达代码保留。
- [ ] Legacy Subroutine 具备明确表达方式。
- [ ] Instruction Mapping 完整。
- [ ] CFG 不变量可自动检查。

### 17.2 工程验收

- [ ] CFG Model 实现完成。
- [ ] CFG Validator 实现完成。
- [ ] 图遍历 API 实现完成。
- [ ] Block 和 Edge 查询接口实现完成。
- [ ] 多重边测试通过。
- [ ] 正常和异常边测试通过。
- [ ] Fuzz 测试通过。
- [ ] 性能测试符合项目预算。
- [ ] 测试结果可追溯。

---

## 18. 架构决策记录

| ADR | 决策 |
|---|---|
| JRX-M3-ADR-016 | CFG 以单个 Method 为作用域 |
| JRX-M3-ADR-017 | CFG 使用有向多重图模型 |
| JRX-M3-ADR-018 | BasicBlock 使用半开字节码范围 |
| JRX-M3-ADR-019 | Normal 与 Exceptional Edge 分开建模 |
| JRX-M3-ADR-020 | Edge 使用独立身份标识 |
| JRX-M3-ADR-021 | Entry 和 Exit 采用合成节点模型 |
| JRX-M3-ADR-022 | 不可达 Block 必须保留 |
| JRX-M3-ADR-023 | CFG 必须支持多重边 |
| JRX-M3-ADR-024 | CFG 不变量由独立 Validator 检查 |
| JRX-M3-ADR-025 | Legacy Subroutine 不得按普通 Goto 处理 |
| JRX-M3-ADR-026 | CFG 不承担 Java 源码结构恢复 |

---

## 19. 后续规范

下一篇：

**JRX-M3-003《CFG 构建与异常控制流规范》**

重点定义：

1. Leader Discovery 算法。
2. Basic Block Partitioning。
3. Branch 和 Switch 边构建。
4. ExceptionTable 与 CFG 的映射。
5. Protected Range 与异常边的关联粒度。
6. Handler Entry Frame State 关联。
7. Legacy Subroutine 的支持和降级策略。
8. CFG 构建验证和 Rust 实现接口。

本规范定义的是 CFG 数据模型与不变量，不代表 CFG Builder 已经实现。