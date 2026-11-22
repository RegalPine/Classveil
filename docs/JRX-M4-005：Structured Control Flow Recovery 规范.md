# JRX-M4-005：Structured Control Flow Recovery 规范

- **规范编号**：JRX-M4-005
- **规范名称**：Structured Control Flow Recovery 规范
- **所属系列**：JRX-M4 — Java Source Recovery
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：JRX-M4-001 至 JRX-M4-004、JRX-M3-002 至 JRX-M3-012

---

## 1. 目的

本规范定义 Classveil 结构化控制流恢复能力，规定从 JVM 方法控制流图和相关分析结果中识别 Java 控制结构的方法、数据模型、算法、验证机制及异常处理策略。

主要目标是将低层控制流恢复为：

- `if`
- `if/else`
- 嵌套条件
- `switch`
- `while`
- `do-while`
- `for`
- 嵌套循环
- `break`
- `continue`
- 带标签的循环和代码块
- 可识别的短路布尔表达式

恢复结果必须满足 Java 语法约束，并保持原始控制流的可观察语义。

## 2. 架构定位

### 2.1 处理链路

```mermaid
flowchart TD
    A["M3 Control Flow Graph"] --> F["Structured Control Flow Recovery"]
    B["Dominance / Post-Dominance"] --> F
    C["Loop Analysis"] --> F
    D["SSA / Phi"] --> F
    E["M4 Statement / Expression"] --> F
    F --> G["Control Structure Candidates"]
    G --> H["Region Construction"]
    H --> I["Control Transfer Resolution"]
    I --> J["Structured Statement Tree"]
    J --> K["Control Flow Validation"]
```

### 2.2 职责边界

| 模块 | 职责 |
|---|---|
| M3 CFG | 提供控制流图 |
| M3 Dominance | 提供支配关系 |
| M3 Post-Dominance | 提供后支配关系 |
| M3 Loop Analysis | 提供循环候选 |
| M3 SSA | 提供分支值合并关系 |
| M4-003 | 提供条件表达式 |
| M4-004 | 提供语句候选 |
| M4-005 | 恢复结构化控制流 |
| M4-006 | 恢复异常控制结构 |
| M4-008 | 构建最终 Java AST |

本规范不重新构建 CFG、Dominance、SSA 或 Dataflow。

## 3. 核心设计原则

### 3.1 CFG-driven

以 CFG 为控制流事实来源。

### 3.2 Region-based

通过控制流区域识别 Java 结构，不采用简单指令模式匹配作为唯一依据。

### 3.3 Semantics-preserving

恢复后的控制结构必须保持原始分支条件、路径和控制转移。

### 3.4 Dominance-aware

使用 Dominator Tree 和 Post-Dominator Tree 确定控制结构边界。

### 3.5 Loop-aware

循环结构必须结合 M3 Loop Analysis，而不是仅依据回边推断。

### 3.6 Exception-aware

异常边必须参与必要的区域约束分析，不能错误地跨越异常处理边界。

### 3.7 Structurability-aware

无法安全转换为结构化 Java 代码时，必须保留 Partial 或 Unsupported 状态。

## 4. 输入模型

### 4.1 输入实体

| 输入 | 来源 | 用途 |
|---|---|---|
| CFG | M3-002/003 | 控制流结构 |
| Dominator Tree | M3-004 | 支配关系 |
| Post-Dominator Tree | M3-004 | 合流点识别 |
| Loop Analysis | M3-005 | 循环区域 |
| Method IR | M3-006 | 分支和终结指令 |
| SSA Graph | M3-007 | Phi 和分支值 |
| Def-Use | M3-008 | 条件和数据依赖 |
| Dataflow Result | M3-009 | 补充分析信息 |
| Type Analysis | M3-010 | 条件类型 |
| Expression Graph | M4-003 | 条件表达式 |
| Statement Structure | M4-004 | 语句序列 |

### 4.2 输入完整性

```rust
pub enum ControlFlowInputStatus {
    Complete,
    Partial,
    Unsupported,
    Invalid,
}
```

必须验证：

- CFG 与 Method IR 一致。
- Dominator Tree 与 CFG 对应。
- Post-Dominator Tree 与 CFG 对应。
- Loop Analysis 使用的图视图明确。
- SSA Phi 的 Edge Identity 有效。
- Statement 和 Expression 来源映射完整。

### 4.3 图视图一致性

必须明确使用哪一种控制流视图：

- Normal Control Flow。
- Normal + Exceptional Control Flow。
- Semantic Exceptional Control Flow。

对于普通 Java 循环和条件结构，默认以 Normal Control Flow 为主要结构识别视图。

异常区域约束交由 M4-006 协同处理。

不得混用不同图视图下计算的支配和后支配结果。

## 5. 总体架构

### 5.1 组件

```mermaid
flowchart TB
    A["Control Flow Input Adapter"] --> B["Graph View Resolver"]
    B --> C["Region Analyzer"]
    C --> D["Conditional Region Detector"]
    C --> E["Loop Region Detector"]
    C --> F["Switch Region Detector"]
    D --> G["Region Candidate Registry"]
    E --> G
    F --> G
    G --> H["Region Nesting Resolver"]
    H --> I["Control Transfer Resolver"]
    I --> J["Structured Statement Builder"]
    J --> K["Structure Validator"]
    K --> L["Recovery Result"]
```

### 5.2 组件职责

| 组件 | 职责 |
|---|---|
| Input Adapter | 接入 M3/M4 结果 |
| Graph View Resolver | 选择图视图 |
| Region Analyzer | 识别候选区域 |
| Conditional Detector | 识别条件结构 |
| Loop Detector | 识别循环 |
| Switch Detector | 识别 Switch |
| Candidate Registry | 管理候选结构 |
| Nesting Resolver | 处理区域嵌套 |
| Transfer Resolver | 解析 Break/Continue |
| Statement Builder | 构建结构化语句 |
| Validator | 验证控制流等价约束 |

### 5.3 处理阶段

| 阶段 | 名称 |
|---|---|
| S0 | Input Validation |
| S1 | Graph View Selection |
| S2 | Region Discovery |
| S3 | Conditional Recovery |
| S4 | Switch Recovery |
| S5 | Loop Recovery |
| S6 | Region Nesting |
| S7 | Break/Continue Resolution |
| S8 | Statement Construction |
| S9 | Control Flow Validation |
| S10 | Result Publication |

## 6. 控制流区域模型

### 6.1 Region 定义

控制流区域由入口节点、区域节点集合、出口边界及区域内部控制流关系构成。

```rust
pub struct ControlFlowRegion {
    pub region_id: ControlFlowRegionId,
    pub entry: BasicBlockId,
    pub blocks: Vec<BasicBlockId>,
    pub exits: Vec<RegionExit>,
    pub parent: Option<ControlFlowRegionId>,
    pub children: Vec<ControlFlowRegionId>,
    pub region_kind: RegionKind,
    pub status: RegionStatus,
}
```

### 6.2 Region 类型

```rust
pub enum RegionKind {
    Conditional,
    IfElse,
    Switch,
    Loop,
    Sequence,
    Exception,
    Irreducible,
    Unstructured,
    Unknown,
}
```

### 6.3 Region Exit

```rust
pub struct RegionExit {
    pub source: BasicBlockId,
    pub target: Option<BasicBlockId>,
    pub edge_id: Option<EdgeId>,
    pub exit_kind: RegionExitKind,
}
```

```rust
pub enum RegionExitKind {
    FallThrough,
    Return,
    Throw,
    BreakCandidate,
    ContinueCandidate,
    ExternalTransfer,
    Unknown,
}
```

### 6.4 区域约束

1. 每个区域具有明确入口。
2. 每个区域具有明确的出口集合。
3. 区域内部节点必须能映射到原始 CFG。
4. 嵌套关系必须可验证。
5. 区域不能错误吞并外部节点。
6. 共享节点不能在最终语句树中重复执行。
7. 无法确定的边界必须标记为 Unknown。

## 7. 基础序列恢复

### 7.1 Sequence Region

最简单的控制流是线性执行：

```text
B1 → B2 → B3 → B4
```

可以恢复为：

```java
statement1;
statement2;
statement3;
statement4;
```

### 7.2 合并条件

两个 Basic Block 可以作为一个连续语句序列恢复，需要满足：

- 控制流关系明确。
- 中间不存在外部入口。
- 不改变执行顺序。
- 不跨越不兼容的异常区域。
- 不破坏循环或条件区域边界。

### 7.3 无条件跳转

无条件跳转可能是：

- 普通顺序连接。
- 条件结构合流。
- 循环回边。
- Break。
- Continue。
- 标签跳转。
- 非结构化控制流。

不得直接将所有 Goto 归并为顺序语句。

## 8. If / If-Else 恢复

### 8.1 基本形式

```java
if (condition) {
    thenStatements;
}
```

```java
if (condition) {
    thenStatements;
} else {
    elseStatements;
}
```

### 8.2 候选识别

基本条件结构需要识别：

1. 条件分支块。
2. True Successor。
3. False Successor。
4. 分支区域。
5. 合流节点。
6. 分支出口。

### 8.3 合流节点

优先使用条件分支区域的共同 Post-Dominator 作为候选合流点。

但必须验证：

- 两条分支均能到达该节点。
- 不存在错误的外部入口。
- 分支区域不会发生不合法交叉。
- 合流点不属于其他不兼容结构。

若共同后支配节点不存在或不唯一，则需要进一步分析；不能任意选择一个共同后继。

### 8.4 If-Else 算法

```text
1. 读取条件分支块 B。
2. 解析 True Successor 和 False Successor。
3. 获取两分支的共同 Post-Dominator 候选。
4. 计算 Then Region。
5. 计算 Else Region。
6. 检查区域互斥性。
7. 检查出口和合流点。
8. 检查异常区域约束。
9. 构建 IfElse Candidate。
10. 通过 Validator 后发布。
```

### 8.5 单分支 If

如果一个分支直接到达合流点，另一个分支执行语句后到达合流点，可以恢复为单分支 If。

### 8.6 反向条件

条件表达式可以根据 True/False 分支方向进行逻辑反转。

例如：

```java
if (!condition) {
    execute();
}
```

但逻辑反转必须保留：

- 操作数求值次数。
- 方法调用次数。
- 短路语义。
- Null 检查。
- 比较 NaN 行为。

### 8.7 嵌套 If

允许递归识别嵌套条件，但必须保证子区域完整包含于父区域。

不得将两个存在交叉入口的条件块错误地拼接为嵌套 If。

## 9. 短路布尔表达式恢复

### 9.1 AND

目标：

```java
if (a && b) {
    execute();
}
```

CFG 通常表现为：

```text
Evaluate A
   ├─ false → Exit
   └─ true  → Evaluate B
                  ├─ false → Exit
                  └─ true  → Body
```

### 9.2 OR

目标：

```java
if (a || b) {
    execute();
}
```

CFG 通常表现为：

```text
Evaluate A
   ├─ true  → Body
   └─ false → Evaluate B
                  ├─ true  → Body
                  └─ false → Exit
```

### 9.3 恢复约束

必须确保：

- 第二个条件仅在需要时求值。
- 条件执行顺序一致。
- 副作用不被提前执行。
- 异常行为一致。
- 条件结果与控制流边一致。

### 9.4 复杂布尔表达式

支持在可证明条件下恢复：

```java
a && (b || c)
```

无法证明短路结构时，保留嵌套 If。

## 10. Switch 恢复

### 10.1 目标形式

```java
switch (value) {
    case 1:
        executeA();
        break;
    case 2:
        executeB();
        break;
    default:
        executeDefault();
}
```

### 10.2 输入来源

- JVM tableswitch。
- JVM lookupswitch。
- M3 CFG Switch Terminator。
- Switch Case Edge。
- Switch Default Edge。

### 10.3 Switch 模型

```rust
pub struct SwitchRegion {
    pub selector: JavaExpressionId,
    pub cases: Vec<SwitchCaseRegion>,
    pub default_region: Option<SwitchCaseRegion>,
    pub exit: Option<BasicBlockId>,
    pub source_terminator: BasicBlockId,
}
```

```rust
pub struct SwitchCaseRegion {
    pub labels: Vec<SwitchLabel>,
    pub statements: Vec<JavaStatementId>,
    pub next_case: Option<usize>,
    pub terminates: bool,
}
```

### 10.4 Case 标签

必须保留：

- 整数 Case Key。
- Default。
- 多个标签共享同一执行区域。
- Case 顺序。
- Fall-through 关系。

### 10.5 Fall-through

例如：

```java
switch (value) {
    case 1:
    case 2:
        execute();
        break;
}
```

两个标签可能共享同一个执行区域。

不能把共享区域错误复制成两份独立语句。

### 10.6 Break 恢复

Switch 内部跳转到 Switch 出口的控制流可以作为 Break 候选。

但必须排除：

- 循环外层 Break。
- 其他标签跳转。
- 异常出口。
- 普通条件合流。

### 10.7 String Switch

Java String Switch 通常经过：

- hashCode。
- 字符串相等比较。
- 整数 Switch。
- Case 分发。

只有在能够识别完整的编译器生成模式且证明字符串匹配语义一致时，才恢复为 String Switch。

### 10.8 Enum Switch

Enum Switch 可能经过合成映射数组或其他编译器生成结构。

必须识别枚举类型、Case 映射和原始分支关系。

无法证明时保留底层 Switch 结构。

### 10.9 Switch 表达式

Java Switch Expression 与传统 Switch Statement 不同。

恢复为：

```java
int result = switch (value) {
    case 1 -> 10;
    case 2 -> 20;
    default -> 0;
};
```

必须确认目标 Java 版本支持 Switch Expression，并确认所有结果路径与 SSA Phi 输入一致。

不满足时恢复为 Switch Statement 加赋值结构。

## 11. Loop 恢复

### 11.1 循环识别基础

复用 M3-005 Loop Analysis 的结果。

不得重新实现自然循环发现算法作为第二套权威实现。

需要读取：

- Loop Header。
- Back Edge。
- Loop Body。
- Exit Edges。
- Loop Nesting。
- Loop Entry。
- Loop Type。
- Reducibility Status。

### 11.2 循环模型

```rust
pub struct LoopRegion {
    pub loop_id: LoopRegionId,
    pub header: BasicBlockId,
    pub body: Vec<BasicBlockId>,
    pub latches: Vec<BasicBlockId>,
    pub exits: Vec<RegionExit>,
    pub parent_loop: Option<LoopRegionId>,
    pub children: Vec<LoopRegionId>,
    pub reducible: bool,
    pub status: RegionStatus,
}
```

### 11.3 While

目标形式：

```java
while (condition) {
    body;
}
```

典型结构：

```text
Header
  ├─ true → Body → Back Edge → Header
  └─ false → Exit
```

恢复条件：

- Header 可识别。
- 条件表达式可恢复。
- 循环体区域明确。
- 回边与 Loop Analysis 一致。
- Exit 路径明确。
- 不存在未处理的外部入口。

### 11.4 Do-While

目标形式：

```java
do {
    body;
} while (condition);
```

典型结构：

```text
Entry → Body → Condition
                  ├─ true → Body
                  └─ false → Exit
```

必须证明循环体至少执行一次。

### 11.5 For

目标形式：

```java
for (int i = 0; i < limit; i++) {
    execute(i);
}
```

需要识别：

- Initialization。
- Condition。
- Update。
- Body。
- Loop Back Edge。

For Recovery 不得仅凭循环头部的变量递增操作判断。

必须验证初始化、条件、更新和循环体的实际执行顺序。

### 11.6 For 与 While 的选择

如果无法可靠识别初始化和更新语句，可以恢复为：

```java
int i = 0;
while (i < limit) {
    execute(i);
    i++;
}
```

源码形式不一定与原始源码一致，但必须保持语义。

### 11.7 Enhanced For

目标形式：

```java
for (String item : items) {
    execute(item);
}
```

可能的底层结构：

- Iterator 获取。
- hasNext 调用。
- next 调用。
- 数组长度检查。
- 数组索引递增。
- 元素读取。

必须区分数组增强 for 与 Iterable 增强 for。

只有完整识别编译器生成模式时才能恢复增强 for。

不得将任意 Iterator 循环自动简化为增强 for。

## 12. Break 与 Continue 解析

### 12.1 Break

Break 目标必须对应：

- 最近循环出口。
- Switch 出口。
- 外层循环或 Switch 的显式标签目标。

### 12.2 Continue

Continue 目标必须对应具体循环的：

- Header。
- Condition。
- Update。
- 相应的控制流继续位置。

特别注意 For 循环中的 Continue 通常需要执行 Update 后再检查 Condition。

### 12.3 解析算法

```text
1. 获取控制转移源块。
2. 获取目标 CFG Block。
3. 查询当前嵌套 Region Stack。
4. 查找目标所在控制结构。
5. 判断 Break 或 Continue 语义。
6. 验证目标边与循环或 Switch 结构一致。
7. 必要时生成 Label。
8. 更新结构化语句树。
```

### 12.4 Label

允许恢复：

```java
outer:
for (...) {
    for (...) {
        if (condition) {
            continue outer;
        }
    }
}
```

只有在普通 Break/Continue 无法表达原始跳转目标时才使用标签。

不得为了代码形式而任意创建标签。

## 13. 嵌套控制流

### 13.1 嵌套规则

支持：

- If 中包含 If。
- If 中包含 Loop。
- Loop 中包含 If。
- Loop 中包含 Switch。
- Switch 中包含 If。
- 多层嵌套 Loop。
- 带标签的跨层控制转移。

### 13.2 Region Tree

```mermaid
flowchart TD
    A["Method Body"] --> B["Outer Loop"]
    B --> C["If Region"]
    C --> D["Switch Region"]
    D --> E["Case 1"]
    D --> F["Case 2"]
    C --> G["Else Region"]
    B --> H["Loop Exit"]
```

### 13.3 嵌套约束

1. 子区域必须完整包含于父区域。
2. 不允许语句节点重复归属。
3. 不允许丢失 CFG Edge。
4. 不允许错误跨越 Loop Boundary。
5. 不允许破坏 Switch Fall-through。
6. 外层 Break/Continue 必须保留目标。
7. 异常区域必须保留边界。

## 14. Irreducible Control Flow

### 14.1 问题

部分字节码可能包含不可约控制流。

典型情况：

- 多入口循环。
- 非自然循环。
- 复杂交叉跳转。
- 无法形成严格嵌套的区域。

### 14.2 处理策略

```rust
pub enum IrreducibleRecoveryPolicy {
    PreserveUnsupported,
    AttemptStructuring,
    PreserveWithLabels,
}
```

默认采用 PreserveWithLabels，但必须经过验证。

### 14.3 安全要求

不得通过虚构 If 或 Loop 结构掩盖不可约控制流。

当无法构造语义可靠的 Java 结构时：

- 标记 Unstructured。
- 保留原始 CFG 来源。
- 输出诊断。
- 允许方法级 Partial。
- 不阻断其他可恢复区域。

### 14.4 V1 范围

V1 重点支持可约控制流。

复杂不可约控制流允许保留为 Unsupported 或显式标签结构，不要求全部还原成自然 Java 代码。

## 15. 结构化语句树

### 15.1 模型

```rust
pub struct StructuredControlFlow {
    pub method_id: JavaMethodId,
    pub root: StructuredRegionId,
    pub regions: Vec<StructuredRegion>,
    pub status: ControlFlowRecoveryStatus,
    pub diagnostics: Vec<RecoveryDiagnostic>,
}
```

```rust
pub struct StructuredRegion {
    pub region_id: StructuredRegionId,
    pub kind: RegionKind,
    pub entry: BasicBlockId,
    pub blocks: Vec<BasicBlockId>,
    pub statements: Vec<JavaStatementId>,
    pub children: Vec<StructuredRegionId>,
    pub parent: Option<StructuredRegionId>,
    pub provenance: SemanticOrigin,
    pub status: RegionStatus,
}
```

### 15.2 恢复状态

```rust
pub enum ControlFlowRecoveryStatus {
    Complete,
    Partial,
    Approximate,
    Unsupported,
    Failed,
}
```

### 15.3 Region 状态

```rust
pub enum RegionStatus {
    Valid,
    Partial,
    Irreducible,
    Unstructured,
    Unsupported,
    Invalid,
}
```

### 15.4 结构与语句关系

最终结构必须引用 M4-004 的语句节点。

不允许在控制流恢复阶段复制并重新生成表达式或普通语句。

## 16. Control Flow Validator

### 16.1 验证维度

| Validator | 验证内容 |
|---|---|
| RegionBoundaryValidator | 区域边界 |
| EntryExitValidator | 入口和出口 |
| DominanceValidator | 支配关系 |
| PostDominanceValidator | 合流点 |
| LoopValidator | 循环结构 |
| SwitchValidator | Case 和 Fall-through |
| TransferValidator | Break/Continue |
| NestingValidator | 嵌套关系 |
| EdgeCoverageValidator | CFG Edge 覆盖 |
| StatementOwnershipValidator | 语句唯一归属 |
| ExceptionBoundaryValidator | 异常区域约束 |
| ProvenanceValidator | 来源追踪 |

### 16.2 Edge Coverage

所有属于已恢复结构的正常控制流边必须具有明确归属：

- Region Internal Edge。
- Branch Edge。
- Loop Back Edge。
- Loop Exit Edge。
- Switch Case Edge。
- Switch Default Edge。
- Break Edge。
- Continue Edge。
- Return Edge。

无法归属的边必须显式记录。

### 16.3 结构正确性

Validator 必须检查：

1. 区域入口合法。
2. 区域出口完整。
3. 子区域不交叉。
4. 语句归属唯一。
5. 控制转移目标合法。
6. 循环回边完整。
7. Switch Case 无丢失。
8. 不改变条件求值顺序。
9. 不改变副作用顺序。
10. 不破坏异常边界。

## 17. Rust API 设计

```rust
pub struct ControlFlowRecoveryRequest {
    pub method_id: JavaMethodId,
    pub cfg: ControlFlowGraphRef,
    pub dominators: DominatorResultRef,
    pub post_dominators: PostDominatorResultRef,
    pub loops: LoopAnalysisResultRef,
    pub ssa: SsaGraphRef,
    pub statements: StatementRecoveryResultRef,
    pub expressions: ExpressionGraphRef,
    pub options: ControlFlowRecoveryOptions,
}
```

```rust
pub struct ControlFlowRecoveryOptions {
    pub graph_view: ControlFlowGraphView,
    pub irreducible_policy: IrreducibleRecoveryPolicy,
    pub enable_short_circuit_recovery: bool,
    pub enable_string_switch_recovery: bool,
    pub enable_enum_switch_recovery: bool,
    pub enable_switch_expression_recovery: bool,
    pub enable_enhanced_for_recovery: bool,
    pub max_region_depth: usize,
    pub max_region_count: usize,
}
```

```rust
pub trait StructuredControlFlowRecoveryEngine {
    fn recover(
        &self,
        request: ControlFlowRecoveryRequest,
    ) -> Result<StructuredControlFlowRecoveryResult, ControlFlowRecoveryError>;
}
```

```rust
pub struct StructuredControlFlowRecoveryResult {
    pub method_id: JavaMethodId,
    pub structure: Option<StructuredControlFlow>,
    pub status: ControlFlowRecoveryStatus,
    pub diagnostics: Vec<RecoveryDiagnostic>,
}
```

### 17.1 API 约束

- 所有分析输入不可变。
- 必须复用 M3 分析结果。
- 必须支持取消。
- 必须支持资源预算。
- 必须保留 CFG 和 Bytecode Provenance。
- 必须允许局部恢复失败。
- 不得执行目标程序。
- 不得直接输出 Java 源码文本。

## 18. 性能与资源管理

必须防范：

- 超大 CFG。
- 深层嵌套 Region。
- 大量 Switch Case。
- 不可约控制流。
- 多重回边。
- 大型循环嵌套。
- 复杂控制转移解析。
- 区域候选组合爆炸。

建议：

- Region Candidate Index。
- Dominator 查询缓存。
- Post-Dominator 查询缓存。
- Loop Nesting Index。
- 有界 Region Expansion。
- 增量结构验证。
- Iterative Traversal。
- Cancellation Token。
- Resource Budget。

达到资源限制时必须返回 Partial 或 ResourceLimit 诊断，不得标记 Complete。

## 19. 测试与验收

### 19.1 单元测试

| 测试域 | 内容 |
|---|---|
| Sequence | 线性控制流 |
| If | 单分支 If |
| IfElse | 双分支 |
| NestedIf | 嵌套条件 |
| ShortCircuit | AND/OR |
| Switch | 整数 Switch |
| FallThrough | Case Fall-through |
| StringSwitch | 字符串 Switch |
| EnumSwitch | 枚举 Switch |
| While | While Loop |
| DoWhile | Do-While |
| For | For Loop |
| EnhancedFor | 数组和 Iterator |
| Break | Break |
| Continue | Continue |
| Label | 标签控制转移 |
| NestedLoop | 多层循环 |
| Irreducible | 不可约 CFG |

### 19.2 结构测试

必须覆盖：

- 多入口条件区域。
- 多出口循环。
- 多重回边。
- 多个 Switch Case 指向同一区域。
- 循环内部 Switch。
- Switch 内部 Loop。
- If 与异常处理区域交叉。
- Phi 驱动条件表达式。
- 外层 Break 和 Continue。

### 19.3 语义测试

必须验证：

1. 分支条件一致。
2. 条件执行次数一致。
3. 短路行为一致。
4. 循环迭代次数一致。
5. 循环 Update 顺序一致。
6. Break/Continue 目标一致。
7. Switch Fall-through 一致。
8. Return 路径一致。
9. 异常路径一致。
10. 副作用执行顺序一致。

### 19.4 编译验证

恢复后的结构必须能够通过目标 Java 版本的编译检查。

编译通过不能替代控制流等价验证。

## 20. 验收标准

| 编号 | 验收项目 | 通过条件 |
|---|---|---|
| AC-001 | CFG 输入 | 正确复用 M3 CFG |
| AC-002 | Dominance | 正确使用支配信息 |
| AC-003 | Post-Dominance | 正确识别合流候选 |
| AC-004 | Sequence | 支持线性结构 |
| AC-005 | If | 支持单分支和双分支 |
| AC-006 | Nested If | 支持嵌套 |
| AC-007 | Short Circuit | 保留短路语义 |
| AC-008 | Switch | 支持 Case 和 Default |
| AC-009 | Fall-through | 正确保留共享执行区域 |
| AC-010 | While | 支持 While |
| AC-011 | Do-While | 支持 Do-While |
| AC-012 | For | 支持 For |
| AC-013 | Enhanced For | 支持可识别模式 |
| AC-014 | Break/Continue | 控制目标正确 |
| AC-015 | Labels | 支持必要标签 |
| AC-016 | Nested Loop | 支持嵌套循环 |
| AC-017 | Irreducible CFG | 不产生虚假结构 |
| AC-018 | Exception Boundary | 不破坏异常区域 |
| AC-019 | Edge Coverage | 控制流边有明确归属 |
| AC-020 | Provenance | 来源可追踪 |
| AC-021 | Partial Recovery | 局部失败可控 |
| AC-022 | Regression | 固定测试集通过 |

## 21. 架构决策记录

### JRX-M4-ADR-039：控制流恢复采用 Region-based 架构

通过控制流区域构建结构化 Java 控制语句，不使用简单 Goto 替换。

### JRX-M4-ADR-040：支配和后支配结果复用

不重复实现 M3 Dominator/Post-Dominator 分析。

### JRX-M4-ADR-041：循环识别复用 M3 Loop Analysis

M4 负责将循环分析结果映射为 Java 循环语句。

### JRX-M4-ADR-042：优先恢复可约控制流

不可约控制流不允许通过猜测性结构化处理。

### JRX-M4-ADR-043：条件表达式与控制结构协同恢复

短路布尔表达式必须通过控制流和表达式语义共同验证。

### JRX-M4-ADR-044：Switch 保留 Fall-through 语义

多个 Case 共享执行区域时不得复制语句。

### JRX-M4-ADR-045：For 恢复必须验证执行顺序

不能仅依据递增指令识别 For。

### JRX-M4-ADR-046：增强 For 采用完整模式识别

不能将任意 Iterator 或数组循环改写为增强 For。

### JRX-M4-ADR-047：Break/Continue 必须绑定控制目标

不允许只依据跳转指令生成控制转移语句。

### JRX-M4-ADR-048：Irreducible CFG 显式保留

不能用虚假的 Java 嵌套结构掩盖不可约控制流。

### JRX-M4-ADR-049：控制流结构必须保留 CFG Edge Provenance

所有恢复结果必须能够追溯到原始控制流边。

### JRX-M4-ADR-050：结构恢复与源码生成分离

本规范只输出结构化语义模型，不直接生成 Java 文本。

---

## 22. 本规范交付物

1. Structured Control Flow Recovery Architecture。
2. Control Flow Region Model。
3. If/If-Else Recovery Algorithm。
4. Short-Circuit Recovery Contract。
5. Switch Recovery Model。
6. Loop Recovery Model。
7. Break/Continue Resolution。
8. Region Nesting Model。
9. Irreducible Control Flow Policy。
10. Structured Statement Tree。
11. Control Flow Validator。
12. Structured Control Flow Recovery API。
13. Control Flow Test Matrix。

## 23. 后续规范衔接

| 后续规范 | 依赖内容 |
|---|---|
| JRX-M4-006 | Structured Region、Throw、Exception Edge |
| JRX-M4-007 | Loop Scope、Block Scope、Variable Lifetime |
| JRX-M4-008 | Structured Statement Tree |
| JRX-M4-009 | If、Switch、Loop 源码生成 |
| JRX-M4-010 | Region Status、Control Flow Provenance |
| JRX-M4-011 | Control Flow Recovery Result |
| JRX-M4-012 | Control Flow Regression Suite |

---

**规范状态：JRX-M4-005 已完成规范编制。**

M4 当前进度：5/12。

下一篇：**JRX-M4-006《Exception Structure Recovery 规范》**，定义如何从 Exception Table、异常 CFG Edge、Handler Frame、SSA 和 Statement Structure 恢复 Java `try/catch/finally`、多重 catch、异常传播、资源释放以及 try-with-resources 等结构。