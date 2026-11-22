# JRX-CORE-006《控制流分析架构规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-CORE-006 |
| 规范名称 | 控制流分析架构规范 |
| 产品 | Classveil |
| 规范系列 | JRX-CORE |
| 版本 | V1.0 |
| 状态 | 正式设计规范 |
| 技术语言 | Rust |
| 前置规范 | JRX-CORE-001 ～ JRX-CORE-005 |

---

# 1. 规范目的

建立 Classveil 控制流分析引擎（Control Flow Analysis Engine），规范 Java 字节码程序的控制流建模、图构建、路径分析、循环识别、支配关系分析及异常控制流处理。

控制流分析是程序理解及源码恢复的基础能力。

通过本规范，Classveil 能够从方法级字节码和 IR 中识别：

- 程序执行路径。
- 条件分支。
- 分支汇合点。
- 循环结构。
- 循环嵌套关系。
- 不可达代码。
- 方法出口。
- 异常处理路径。
- 控制依赖基础。
- 复杂及非结构化控制流。

本规范的核心目标是建立统一、可靠、可验证的 CFG 分析体系，为 DFG、数据流分析、SSA、Java 语义恢复及反编译质量评估提供基础。

---

# 2. 设计目标

## 2.1 核心目标

| 目标 | 说明 |
|---|---|
| CFG Construction | 构建方法级控制流图 |
| Block Identification | 正确识别 Basic Block |
| Edge Modeling | 统一控制流边类型 |
| Reachability | 识别可达与不可达代码 |
| Dominance | 建立支配关系 |
| Post-Dominance | 建立后支配关系 |
| Loop Detection | 识别循环 |
| Loop Nesting | 建立循环嵌套关系 |
| Exception Flow | 建立异常控制流 |
| Irreducible Flow | 识别非结构化控制流 |
| Graph Validation | 验证 CFG 完整性 |
| Recovery Support | 支持高级结构恢复 |

## 2.2 非目标

本引擎不负责：

- 执行目标 Java 程序。
- 构建真实 JVM Runtime。
- 生成 Java AST。
- 生成 Java 源码。
- 进行完整数据流分析。
- 进行变量恢复。
- 完成类型推断。
- 决定最终 Java 语句结构。
- 将所有 CFG 强制转换为结构化流程图。

控制流分析输出程序结构事实，而非最终源码结构。

---

# 3. 控制流分析引擎定位

## 3.1 引擎关系

```mermaid
flowchart TD
    A[Bytecode Engine] --> B[JVM Semantic Engine]
    B --> C[IR Engine]
    C --> D[Control Flow Analysis]
    D --> E[Data Flow Analysis]
    D --> F[Type Inference]
    D --> G[Java Semantic Recovery]
    E --> G
    F --> G
    G --> H[Java AST]
```

## 3.2 输入

- Method IR。
- Basic Block IR。
- Terminator。
- Branch Target。
- Exception Table。
- Semantic Diagnostics。
- Source Origin。
- Method Metadata。

## 3.3 输出

- Control Flow Graph。
- Basic Block。
- Edge。
- Reachability Facts。
- Dominator Tree。
- Post-Dominator Tree。
- Loop Information。
- Loop Nesting。
- Exceptional Control Flow。
- Control Flow Diagnostics。

## 3.4 边界

CFG Engine 不应依赖：

- GUI。
- CLI。
- Agent Skill。
- SQLite。
- 文件系统。
- 网络。
- JDK。
- JVM Runtime。
- 外部反编译器。

---

# 4. 控制流分析总体架构

## 4.1 模块组成

| 模块 | 职责 |
|---|---|
| CFG Builder | 构建控制流图 |
| Block Analyzer | 分析 Basic Block |
| Edge Manager | 管理控制流边 |
| Reachability Analyzer | 可达性分析 |
| Dominator Analyzer | 支配关系分析 |
| Post-Dominator Analyzer | 后支配分析 |
| Loop Analyzer | 循环检测 |
| Loop Nest Analyzer | 循环嵌套分析 |
| Exceptional CFG Analyzer | 异常控制流分析 |
| Graph Simplifier | 图结构简化 |
| CFG Validator | 图结构验证 |
| Diagnostics | 结构问题报告 |

## 4.2 分析流水线

```mermaid
flowchart TD
    A[Method IR] --> B[Block Boundary Validation]
    B --> C[CFG Construction]
    C --> D[Edge Construction]
    D --> E[CFG Verification]
    E --> F[Reachability Analysis]
    F --> G[Dominator Analysis]
    G --> H[Post-Dominator Analysis]
    H --> I[Loop Detection]
    I --> J[Loop Nesting]
    J --> K[Exceptional CFG]
    K --> L[CFG Analysis Result]
```

各分析阶段应支持独立运行及结果缓存。

---

# 5. Control Flow Graph

## 5.1 CFG 定义

Control Flow Graph 是表示方法内部控制转移关系的有向图。

定义：

\[
CFG = (V,E,Entry,Exit)
\]

其中：

- \(V\)：Basic Block 集合。
- \(E\)：Control Flow Edge 集合。
- \(Entry\)：方法入口 Block。
- \(Exit\)：方法出口节点集合或统一出口节点。

CFG 以 Block 为主要节点，而不是直接以每条 JVM 指令作为节点。

## 5.2 图结构

```mermaid
flowchart TD
    A[Entry Block] --> B{Condition}
    B -->|True| C[Block A]
    B -->|False| D[Block B]
    C --> E[Merge Block]
    D --> E
    E --> F[Exit]
```

## 5.3 CFG 属性

每个方法的 CFG 必须支持：

- Directed Graph。
- Entry。
- Exit。
- Basic Block。
- Edge。
- Reachability。
- Normal Flow。
- Exceptional Flow。
- Analysis Metadata。

## 5.4 方法级隔离

CFG 以方法为分析单位。

默认情况下：

- 不跨方法建立 CFG。
- 方法调用不会直接展开为调用目标 CFG。
- Call Graph 属于独立分析能力。
- 跨方法关系通过 Method Invocation Reference 表达。

---

# 6. Basic Block 识别

## 6.1 Basic Block 定义

Basic Block 是一段连续的 IR Instruction 序列，具有单一入口和明确的控制流出口。

在正常控制流语义下，Block 内部不允许控制跳转进入中间位置。

## 6.2 Leader 识别规则

以下位置必须被识别为 Basic Block Leader：

1. 方法入口指令。
2. 条件分支目标指令。
3. 无条件跳转目标指令。
4. Switch 所有分支目标。
5. 条件分支之后的 Fallthrough 指令。
6. Switch 之后的 Fallthrough 指令（若存在）。
7. Exception Handler 入口。
8. 终止指令之后存在的下一条指令。
9. 其他分析要求的显式结构边界。

## 6.3 Block 构建

```mermaid
flowchart TD
    A[Instruction Sequence] --> B[Leader Detection]
    B --> C[Sort Leaders]
    C --> D[Instruction Partition]
    D --> E[Basic Block Creation]
    E --> F[Terminator Assignment]
    F --> G[Block Validation]
```

## 6.4 Block 划分约束

- Block 内指令顺序必须保持原始语义顺序。
- Block 不得跨越控制转移指令。
- Terminator 必须是 Block 的最后一个控制结构。
- 不允许普通 Instruction 位于 Terminator 之后。
- 空 Block 必须有明确的结构性原因。
- 无效分支目标必须显式标记。
- Block ID 不得依赖 Offset 直接编码。

## 6.5 Block Metadata

```text
Basic Block
├── Block ID
├── Start Offset
├── End Offset
├── Instruction Range
├── Terminator
├── Predecessors
├── Successors
├── Reachability
├── Loop Membership
└── Diagnostics
```

---

# 7. Control Flow Edge Model

## 7.1 Edge 定义

Edge 表示一个 Basic Block 到另一个 Basic Block 的控制流关系。

Edge 具有独立身份及类型。

## 7.2 Edge 类型

| 类型 | 说明 |
|---|---|
| Fallthrough | 顺序流 |
| Unconditional | 无条件跳转 |
| ConditionalTrue | 条件成立 |
| ConditionalFalse | 条件不成立 |
| SwitchCase | Switch Case 路径 |
| SwitchDefault | Switch 默认路径 |
| Exception | 异常路径 |
| FinallyContinuation | Finally 相关延续路径 |
| Unresolved | 无法解析的目标 |

## 7.3 Edge 结构

```text
Control Flow Edge
├── Edge ID
├── Source Block
├── Target Block
├── Edge Type
├── Branch Condition
├── Case Value
├── Exception Type
├── Origin
└── Validation Status
```

## 7.4 Edge Identity

Edge ID 不得直接依赖 Source Block + Target Block 的组合。

同一对 Block 之间可能存在多个不同语义的 Edge，例如：

- 条件成立路径。
- 条件不成立路径。
- Switch Case 路径。
- Exceptional Path。

必须保留不同 Edge 的独立身份。

## 7.5 Edge 双向索引

CFG 必须支持：

```text
Block
├── Outgoing Edges
└── Incoming Edges
```

Predecessor / Successor 必须由 Edge 关系统一管理，避免两套关系产生不一致。

---

# 8. Terminator 分析

## 8.1 Terminator 类型

| 类型 | CFG 处理 |
|---|---|
| Branch | 单一目标 |
| Conditional Branch | 两个逻辑目标 |
| Switch | 多个 Case Target |
| Return | 方法出口 |
| Throw | 异常控制出口 |
| Unreachable | 无正常后继 |
| Unknown | 未知出口结构 |

## 8.2 Branch

无条件 Branch 必须建立唯一正常控制流目标。

## 8.3 Conditional Branch

Conditional Branch 必须建立：

- True Edge。
- False Edge。

如果两个逻辑路径指向同一 Block，仍必须保留条件语义或明确进行安全规范化。

## 8.4 Switch

Switch 必须支持：

- Table Switch。
- Lookup Switch。
- Case Value。
- Default Target。
- 多个 Case 指向同一 Block。
- Case 合并关系。

## 8.5 Return

Return 不建立正常后继 Block。

必须建立方法正常出口关联。

## 8.6 Throw

Throw 指令可能进入 Exception Handler，也可能导致方法异常终止。

CFG 必须根据异常分析模式建立对应关系。

---

# 9. CFG Entry 与 Exit

## 9.1 Entry

方法入口必须唯一。

Entry Block 来源于方法首条可执行指令。

对于缺失指令或无法确定入口的异常方法结构，必须建立 Incomplete Entry 状态。

## 9.2 Exit Model

Classveil 采用逻辑统一 Exit Node 的设计。

方法可以具有多个 Return Block，但它们可以关联同一个逻辑 Exit Node。

```mermaid
flowchart TD
    A[Entry] --> B[Block 1]
    B --> C[Return Block A]
    B --> D[Return Block B]
    C --> E[Logical Exit]
    D --> E
```

## 9.3 Exit 分类

- Normal Exit。
- Exceptional Exit。
- Unreachable Exit。
- Unknown Exit。

## 9.4 Exit 约束

- Return 与 Throw 不应混为同一种出口。
- Normal Exit 用于正常完成路径。
- Exceptional Exit 用于未处理异常终止路径。
- 统一 Exit 仅为分析结构，不应丢失出口类型信息。

---

# 10. Reachability Analysis

## 10.1 定义

Reachability Analysis 用于确定从 Entry 出发，哪些 Block 在控制流图上可达。

## 10.2 Reachability 状态

| 状态 | 说明 |
|---|---|
| Reachable | 已确定可达 |
| Unreachable | 已确定不可达 |
| Unknown | 图结构不完整，无法确定 |
| Incomplete | 受不完整控制流影响 |

## 10.3 算法

使用 DFS 或 BFS 进行图遍历。

```mermaid
flowchart TD
    A[Entry] --> B[Initialize Worklist]
    B --> C[Pop Block]
    C --> D[Visit Successors]
    D --> E{New Block?}
    E -->|Yes| F[Mark Reachable]
    F --> G[Push Worklist]
    E -->|No| H[Continue]
    G --> H
    H --> I{Worklist Empty?}
    I -->|No| C
    I -->|Yes| J[Complete]
```

## 10.4 Reachability 约束

- Entry 必须可达。
- 未从 Entry 遍历到的 Block 标记为 Unreachable。
- Unresolved Edge 不得被当作确定可达路径。
- Exception Edge 是否参与遍历必须由分析配置决定。
- Normal CFG 与 Exceptional CFG 必须支持独立可达分析。

## 10.5 Unreachable Block

不可达 Block 不得自动删除。

必须保留：

- 原始 Offset。
- 原始 Instruction。
- Origin Mapping。
- Unreachable Reason。
- Diagnostic。

不可达代码可能来自：

- 编译器生成。
- 混淆器。
- Dead Code。
- 异常控制流。
- 不完整解析。
- 非标准字节码。

---

# 11. Dominator Analysis

## 11.1 定义

在 CFG 中，如果从 Entry 到 Block \(B\) 的所有路径都经过 Block \(A\)，则 \(A\) 支配 \(B\)。

记作：

\[
A \ dom\ B
\]

## 11.2 支配关系

Dominator Analysis 是：

- Loop Detection。
- SSA 构建。
- Control Dependency。
- Program Structure Recovery。

的重要基础。

## 11.3 Dominator Set

对于每个 Block \(B\)，定义：

\[
Dom(B)
\]

表示支配 \(B\) 的全部 Block 集合。

初始状态：

\[
Dom(Entry)=\{Entry\}
\]

其他节点初始为所有可达节点集合。

迭代更新：

\[
Dom(B)=\{B\}\cup\bigcap_{P\in Pred(B)}Dom(P)
\]

直到集合不再变化。

## 11.4 Dominator Tree

Dominator Tree 表示支配关系的树形结构。

```mermaid
flowchart TD
    A[Entry] --> B[Block 1]
    B --> C[Block 2]
    B --> D[Block 3]
    C --> E[Block 4]
    D --> E
```

Dominator Tree 中每个 Block 除 Entry 外有唯一 Immediate Dominator。

## 11.5 Immediate Dominator

Immediate Dominator（IDom）是严格支配某 Block 的所有节点中最接近该 Block 的节点。

必须支持：

- IDom 查询。
- Dominator Tree。
- Dominator Tree Traversal。
- Dominance Relation 查询。

## 11.6 算法选择

初期采用适用于中小型方法 CFG 的简单迭代算法。

后续可根据性能测量采用：

- Lengauer-Tarjan。
- Semi-NCA。
- 其他高性能 Dominator 算法。

算法替换不得影响公开分析结果契约。

---

# 12. Post-Dominator Analysis

## 12.1 定义

若从 Block \(B\) 出发的所有路径都必须经过 Block \(A\) 才能到达出口，则 \(A\) 后支配 \(B\)。

记作：

\[
A\ pdom\ B
\]

## 12.2 应用场景

Post-Dominator 可用于：

- 分支汇合点识别。
- 控制依赖分析。
- 条件结构恢复。
- 多路径收敛分析。
- 高级源码结构重建。

## 12.3 算法

Post-Dominator 可通过 CFG 反向分析实现。

将 Exit 作为反向图入口，沿反向边计算 Dominator。

## 12.4 多出口处理

由于 Java 方法可能存在多个正常出口和异常出口，必须支持逻辑 Exit Node。

分析配置决定：

- 仅 Normal Exit。
- Normal + Exceptional Exit。
- 指定出口集合。

不同出口策略产生的 Post-Dominator 结果必须明确记录配置。

---

# 13. Loop Detection

## 13.1 Loop 定义

Loop 是 CFG 中形成循环执行关系的结构。

控制流分析必须识别循环，而不仅是识别回跳指令。

## 13.2 Loop 类型

| 类型 | 说明 |
|---|---|
| Natural Loop | 由 Back Edge 与 Header 构成 |
| Nested Loop | Loop 内包含其他 Loop |
| Self Loop | Block 指向自身 |
| Multiple Entry Loop | 多入口循环区域 |
| Irreducible Loop Region | 无法归入简单 Natural Loop 的循环区域 |

## 13.3 Back Edge

若 Edge \(A\rightarrow B\) 满足：

\[
B\ dom\ A
\]

则该 Edge 为 Back Edge 候选。

即 Target 支配 Source。

## 13.4 Natural Loop

Natural Loop 由：

- Loop Header。
- Back Edge。
- Loop Body。
- Loop Exit。

组成。

## 13.5 Loop Identification

```mermaid
flowchart TD
    A[CFG] --> B[Dominator Analysis]
    B --> C[Back Edge Detection]
    C --> D[Loop Header Identification]
    D --> E[Backward Predecessor Traversal]
    E --> F[Loop Body Construction]
    F --> G[Loop Validation]
```

## 13.6 Loop Header

Loop Header 是 Natural Loop 的入口节点。

必须支持：

- Header Block。
- Back Edge 集合。
- Loop Body。
- Exit Edge。
- Loop Parent。
- Loop Children。
- Loop Depth。

## 13.7 Loop Body

Loop Body 应从 Back Edge Source 反向遍历 Predecessors，直至 Header。

必须满足：

- Header 在 Loop Body 中。
- Back Edge Source 在 Loop Body 中。
- Loop Body 成员具有可追踪关系。
- 不越界到不属于该 Loop 的节点。

---

# 14. Loop Nesting

## 14.1 定义

Loop Nesting 表示循环之间的包含关系。

如果 Loop A 的 Body 完全包含 Loop B 的 Body，且两者不是同一个 Loop，则 A 是 B 的 Parent Loop。

## 14.2 Loop Tree

```mermaid
flowchart TD
    A[Method CFG] --> B[Outer Loop]
    B --> C[Inner Loop 1]
    B --> D[Inner Loop 2]
```

## 14.3 Loop Metadata

```text
Loop
├── Loop ID
├── Header
├── Body Blocks
├── Back Edges
├── Exit Edges
├── Parent Loop
├── Child Loops
├── Loop Depth
├── Preheader
└── Loop Classification
```

## 14.4 Loop Depth

- 非循环 Block：Depth = 0。
- 最外层 Loop：Depth = 1。
- 嵌套 Loop：Depth 递增。

## 14.5 Loop Exit

Loop Exit Edge 表示从 Loop Body 指向 Loop 外部的控制流边。

必须支持：

- Single Exit。
- Multiple Exit。
- Conditional Exit。
- Exceptional Exit。
- Unknown Exit。

不允许假定所有循环只有一个出口。

---

# 15. Irreducible CFG

## 15.1 定义

Irreducible CFG 是无法通过单一 Header 及标准 Natural Loop 结构描述的控制流区域。

Java 字节码经过混淆、优化或特殊编译转换后可能产生复杂非结构化 CFG。

## 15.2 典型特征

- 多入口循环区域。
- 无法确定唯一 Loop Header。
- 多个入口 Block。
- 控制流交叉。
- 不满足 Natural Loop 结构约束。

## 15.3 处理原则

Classveil 不应强行将 Irreducible CFG 转换为普通循环结构。

应保留：

- 原始 CFG。
- Region。
- Entry Set。
- Exit Set。
- Irreducible Classification。
- Recovery Difficulty。

## 15.4 Region Model

```text
Control Region
├── Region ID
├── Member Blocks
├── Entry Blocks
├── Exit Blocks
├── Region Type
├── Parent Region
└── Diagnostics
```

Region 用于表达复杂结构，不等同于 Basic Block 或 Loop。

---

# 16. Exception Control Flow

## 16.1 定义

Exception Control Flow 描述指令可能发生异常时，从当前 Block 转移至 Exception Handler 或异常出口的控制关系。

## 16.2 异常 CFG 模式

Classveil 支持两种逻辑分析视图：

| 模式 | 内容 |
|---|---|
| Normal CFG | 仅正常控制流 |
| Exceptional CFG | 正常控制流 + 异常控制流 |

Normal CFG 与 Exceptional CFG 共享 Block 集合，可通过 Edge Filter 获得不同视图。

## 16.3 Exception Edge

```text
Exception Edge
├── Source Block
├── Target Handler
├── Exception Type
├── Protected Region
├── Handler Priority
├── Origin Instruction
└── Resolution Status
```

## 16.4 Handler 关联

根据 Exception Table 建立：

- Protected Range。
- Handler Offset。
- Catch Type。
- Handler Priority。
- Handler Block。

## 16.5 Handler Priority

当多个 Handler 匹配同一异常来源时，必须保留 Exception Table 的顺序语义。

不能仅按 Catch Type 排序。

## 16.6 Exception Edge 粒度

异常可能发生于 Block 内不同指令。

因此异常边必须支持指令级 Origin，避免仅通过 Block 粒度推断而丢失异常发生位置。

## 16.7 Finally 相关路径

编译器可能将 Finally 逻辑展开到多个控制流位置。

CFG Engine 不应仅根据代码外观判定 Finally。

应保留：

- 入口。
- 执行路径。
- 异常路径。
- 返回路径。
- 重复代码关联。

Finally 的高级语义识别由后续 Java Semantic Recovery Engine 负责。

---

# 17. Control Dependency

## 17.1 定义

Control Dependency 表示一个 Block 的执行是否受另一个 Block 的条件控制影响。

## 17.2 设计定位

Control Dependency 依赖：

- CFG。
- Dominator。
- Post-Dominator。

Control Dependency 为后续程序结构恢复及分析提供事实。

## 17.3 应用场景

- If 结构识别。
- 条件表达式恢复。
- 分支语义。
- Program Slicing。
- 控制依赖图。
- 源码结构恢复。

## 17.4 分析输出

```text
Control Dependency
├── Controller Block
├── Controlled Block
├── Condition Value
├── Branch Edge
└── Dependency Type
```

## 17.5 约束

控制依赖不直接等同于 Java If Statement。

一个 Java 条件可能对应多个 Block、多个 Edge 及多个控制依赖。

高级结构恢复必须结合：

- CFG。
- DFG。
- Value。
- Type。
- Expression。
- Region。

---

# 18. CFG Simplification

## 18.1 目标

CFG Simplification 用于降低图复杂度，改善分析效率与源码恢复能力。

## 18.2 初期简化能力

- Empty Block Simplification。
- Unconditional Branch Simplification。
- Duplicate Edge Normalization。
- Trivial Block Merge。
- Reachability Classification。
- Branch Target Normalization。

## 18.3 Simplification 原则

- 不改变控制流语义。
- 不丢失 Exception Edge。
- 不删除 Unreachable Block 的原始证据。
- 不丢失 Bytecode Origin。
- 保留 Transformation History。
- 支持 Simplified CFG 与 Original CFG 的关联。

## 18.4 Original 与 Simplified Graph

Classveil 应保留原始 CFG 分析结果，并允许生成 Simplified View。

```text
CFG Repository
├── Original CFG
├── Simplified CFG
├── Analysis Graph
└── Transformation History
```

简化图不得覆盖原始图，除非通过明确的版本化转换建立新状态。

---

# 19. CFG Validation

## 19.1 验证目标

验证 CFG 是否满足图结构、控制流语义及分析约束。

## 19.2 验证项目

| 项目 | 验证内容 |
|---|---|
| Entry | 唯一入口 |
| Block Identity | Block ID 唯一 |
| Terminator | Block 终止结构合法 |
| Edge | Edge Source / Target 合法 |
| Branch | Target 合法 |
| Fallthrough | 顺序流合法 |
| Switch | Case 与 Default 合法 |
| Predecessor | 入边索引一致 |
| Successor | 出边索引一致 |
| Reachability | 可达状态一致 |
| Loop | Header / Body / Back Edge 合法 |
| Exception | Handler 关联合法 |
| Exit | 出口分类合法 |

## 19.3 Validation Result

```text
CFG Validation
├── Valid
├── ValidWithWarnings
├── Incomplete
├── Invalid
└── Unsupported
```

## 19.4 验证失败处理

- 不允许静默修复结构。
- 不允许删除错误路径。
- 必须生成 Diagnostic。
- 必须保留原始结构。
- 允许建立 Incomplete CFG。
- 分析结果必须标记可靠性。

---

# 20. CFG Analysis Result

## 20.1 结果结构

```text
CFG Analysis Result
├── CFG
├── Reachability
├── Dominator Tree
├── Post-Dominator Tree
├── Loop Information
├── Region Information
├── Control Dependency
├── Exception Flow
├── Diagnostics
└── Analysis Status
```

## 20.2 Analysis Status

| 状态 | 说明 |
|---|---|
| Complete | 分析完整 |
| Partial | 部分结果可用 |
| Incomplete | 受不完整输入影响 |
| Failed | 无法产生可靠结果 |
| Unsupported | 存在不支持的结构 |

## 20.3 分析结果独立性

不同分析结果必须可以独立保存及失效。

例如：

- CFG 更新后 Reachability 需要重新计算。
- CFG 更新后 Dominator 需要重新计算。
- Dominator 更新后 Loop Analysis 需要重新计算。
- Exceptional CFG 更新后 Control Dependency 可能需要重新计算。

---

# 21. Rust 工程模块结构

```text
classveil-control-flow/
├── src/
│   ├── lib.rs
│   ├── graph/
│   │   ├── mod.rs
│   │   ├── cfg.rs
│   │   ├── block.rs
│   │   ├── edge.rs
│   │   ├── node.rs
│   │   └── exit.rs
│   ├── builder/
│   │   ├── mod.rs
│   │   ├── leader.rs
│   │   ├── block_builder.rs
│   │   ├── edge_builder.rs
│   │   └── cfg_builder.rs
│   ├── reachability/
│   │   ├── mod.rs
│   │   └── analyzer.rs
│   ├── dominance/
│   │   ├── mod.rs
│   │   ├── dominator.rs
│   │   ├── post_dominator.rs
│   │   └── tree.rs
│   ├── loops/
│   │   ├── mod.rs
│   │   ├── back_edge.rs
│   │   ├── natural_loop.rs
│   │   ├── nesting.rs
│   │   └── irreducible.rs
│   ├── exceptions/
│   │   ├── mod.rs
│   │   ├── handler.rs
│   │   └── exceptional_cfg.rs
│   ├── dependency/
│   │   ├── mod.rs
│   │   └── control_dependency.rs
│   ├── simplification/
│   │   ├── mod.rs
│   │   └── simplify.rs
│   ├── validation/
│   │   ├── mod.rs
│   │   └── cfg_validator.rs
│   └── diagnostics/
│       └── mod.rs
└── tests/
```

---

# 22. 测试体系

## 22.1 CFG Construction Tests

测试：

- Linear Flow。
- Conditional Branch。
- Unconditional Branch。
- Switch。
- Multiple Return。
- Throw。
- Handler。
- Fallthrough。
- Invalid Target。

## 22.2 Reachability Tests

- All Reachable。
- Unreachable Block。
- Dead Code。
- Branch Merge。
- Unresolved Edge。
- Exceptional Reachability。

## 22.3 Dominator Tests

- Linear Graph。
- Diamond Graph。
- Nested Branch。
- Multiple Exit。
- Loop。
- Nested Loop。
- Irreducible Graph。

## 22.4 Loop Tests

- While Loop。
- Do-While Loop。
- For Loop。
- Infinite Loop。
- Self Loop。
- Nested Loop。
- Multiple Exit Loop。
- Multiple Back Edge。
- Irreducible Loop。

## 22.5 Exception Tests

- Single Handler。
- Multiple Catch。
- Nested Try。
- Catch Ordering。
- Finally Pattern。
- Exceptional Exit。
- Exception in Handler。
- Overlapping Protected Regions。

## 22.6 Performance Tests

- Large Method。
- Large Block Count。
- Dense CFG。
- Deep Loop Nesting。
- High Branch Density。
- Multiple Exception Regions。

---

# 23. 架构决策记录

| ADR | 决策 | 状态 |
|---|---|---|
| CFG-ADR-001 | 方法级 CFG | Accepted |
| CFG-ADR-002 | Basic Block 作为主要节点 | Accepted |
| CFG-ADR-003 | Edge 独立身份 | Accepted |
| CFG-ADR-004 | Normal / Exceptional Flow 分离视图 | Accepted |
| CFG-ADR-005 | Reachability 独立分析 | Accepted |
| CFG-ADR-006 | Dominator Analysis | Accepted |
| CFG-ADR-007 | Post-Dominator Analysis | Accepted |
| CFG-ADR-008 | Natural Loop 基于 Back Edge 识别 | Accepted |
| CFG-ADR-009 | Loop Nesting Tree | Accepted |
| CFG-ADR-010 | Irreducible CFG 显式建模 | Accepted |
| CFG-ADR-011 | Exception Edge 保留指令来源 | Accepted |
| CFG-ADR-012 | Control Dependency 独立计算 | Accepted |
| CFG-ADR-013 | Original CFG 保留 | Accepted |
| CFG-ADR-014 | CFG Simplification 可追踪 | Accepted |
| CFG-ADR-015 | 不强制结构化所有 CFG | Accepted |

---

# 24. 验收标准

- [x] 控制流分析引擎定位明确。
- [x] CFG 模型明确。
- [x] Basic Block 识别规则明确。
- [x] Leader 规则明确。
- [x] Edge Model 明确。
- [x] Edge Identity 明确。
- [x] Terminator 处理明确。
- [x] Entry / Exit 模型明确。
- [x] Reachability Analysis 明确。
- [x] Unreachable Block 处理明确。
- [x] Dominator Analysis 明确。
- [x] Immediate Dominator 明确。
- [x] Dominator Tree 明确。
- [x] Post-Dominator Analysis 明确。
- [x] 多出口处理明确。
- [x] Back Edge 明确。
- [x] Natural Loop 明确。
- [x] Loop Nesting 明确。
- [x] Irreducible CFG 明确。
- [x] Exception Control Flow 明确。
- [x] Finally 路径处理边界明确。
- [x] Control Dependency 明确。
- [x] CFG Simplification 明确。
- [x] Original CFG 与 Simplified CFG 关系明确。
- [x] CFG Validation 明确。
- [x] Analysis Result 明确。
- [x] Rust 模块结构明确。
- [x] 测试体系明确。

---

# 25. 后续规范

下一规范：

**JRX-CORE-007《数据流分析架构规范》**

重点设计：

1. Data Flow Analysis Engine 定位。
2. DFG 架构。
3. Value Definition 与 Use。
4. Def-Use Chain。
5. Use-Def Chain。
6. Reaching Definitions。
7. Live Variable Analysis。
8. Dead Code Analysis。
9. Data Flow Lattice。
10. Fixed-Point Solver。
11. Forward / Backward Analysis。
12. Inter-Block Data Flow。
13. Value Provenance。
14. 与 SSA、CFG、类型推断的协同关系。

