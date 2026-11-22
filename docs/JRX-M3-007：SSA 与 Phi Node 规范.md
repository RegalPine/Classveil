# JRX-M3-007：SSA 与 Phi Node 规范

- **规范编号**：JRX-M3-007
- **规范名称**：SSA 与 Phi Node 规范
- **所属系列**：JRX-M3 — IR & Analysis
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：
  - JRX-M2-004《Local Variable Frame Model 规范》
  - JRX-M2-005《JVM Verification Type System 规范》
  - JRX-M2-007《JVM Frame State 与 Method Context 规范》
  - JRX-M2-009《JVM Semantic Validation 规范》
  - JRX-M3-002《Control Flow Graph 与 Basic Block 模型规范》
  - JRX-M3-003《CFG 构建与异常控制流规范》
  - JRX-M3-004《Dominance 与 Post-Dominance 分析规范》
  - JRX-M3-005《Loop Analysis 与自然循环规范》
  - JRX-M3-006《Method IR 与指令提升规范》
- **后续规范**：
  - JRX-M3-008《Def-Use 与 Use-Def Chain 规范》
  - JRX-M3-009《Data Flow Analysis Framework 规范》
  - JRX-M3-010《JVM 类型传播与类型分析规范》
  - JRX-M4 Java Semantic Recovery 系列

---

## 1. 目的

本规范定义 Classveil 的 Static Single Assignment（SSA）表示及其构建算法。

SSA 的核心目标是保证每个逻辑变量在其 SSA 表示中只有一个定义，使数据依赖关系显式化。

主要目标：

1. 建立 SSA Value 和 SSA Variable 模型。
2. 定义 Local Slot 到 SSA Variable 的转换规则。
3. 定义 Phi Node 数据结构。
4. 使用 Dominance Frontier 驱动 Phi Node 插入。
5. 使用 Dominator Tree 执行 SSA Renaming。
6. 定义正常控制流和异常控制流中的 SSA 语义。
7. 建立 SSA 验证机制。
8. 为 Def-Use Chain 和 Data Flow Analysis 提供统一输入。
9. 保留原始字节码和非 SSA IR 的来源映射。

本规范不负责：

- Java 源码变量名恢复。
- Java 表达式重建。
- Java 语句结构恢复。
- SSA 优化。
- Dead Code Elimination。
- Constant Propagation。
- 完整控制依赖分析。
- Java AST 生成。

## 2. 设计原则

### 2.1 单一定义原则

每个 SSA Value 只能具有一个定义。

```text
%v1 = constant(10)
%v2 = constant(20)
%v3 = add(%v1, %v2)
```

不能出现：

```text
%v1 = constant(10)
%v1 = constant(20)
```

### 2.2 SSA Variable 与 JVM Local Slot 分离

JVM Local Slot 是运行时局部变量存储位置。

SSA Variable 是分析阶段的逻辑变量身份。

同一个 Local Slot 在不同控制流路径和不同时间点可能对应多个 SSA Value。

因此必须建立：

```text
Local Slot
    |
    v
SSA Variable
    |
    +-- SSA Value 1
    +-- SSA Value 2
    +-- SSA Value 3
    +-- Phi Value
```

### 2.3 Phi Node 只在控制流合并点引入

Phi Node 用于合并来自不同前驱路径的 SSA Value。

不能在每个 Basic Block 无条件插入 Phi Node。

### 2.4 Dominance 驱动

Phi Node 插入和变量重命名必须使用 M3-004 的 Dominator Tree 和 Dominance Frontier。

不得重新实现一套不兼容的 Dominance 算法。

### 2.5 异常控制流必须显式处理

SSA 构建不能仅考虑正常控制流边。

异常 Handler 的输入可能来自多个不同指令位置，其局部变量状态必须遵循 M2 Frame 语义和 M3 CFG 异常边模型。

### 2.6 不丢失原始 IR

SSA 是非 SSA Method IR 的派生分析表示。

不得覆盖或破坏 M3-006 原始 Method IR。

---

## 3. SSA 总体架构

```mermaid
flowchart TD
    A["Validated Method IR"] --> B["SSA Input Validation"]
    B --> C["Variable Discovery"]
    C --> D["Definition Collection"]
    D --> E["Dominance Frontier"]
    E --> F["Phi Placement"]
    F --> G["SSA Renaming"]
    G --> H["SSA Graph Construction"]
    H --> I["SSA Validation"]
    I --> J["Validated SSA IR"]
    J --> K["Def-Use Chain"]
    J --> L["Data Flow Analysis"]
```

### 3.1 组件职责

| 组件 | 职责 |
|---|---|
| SSA Input Validator | 检查输入 Method IR |
| Variable Discovery | 发现需要版本化的变量 |
| Definition Collector | 收集变量定义位置 |
| Phi Placement | 插入 Phi Node |
| SSA Renamer | 生成 SSA Value 版本 |
| Dominator Tree Traversal | 控制变量重命名顺序 |
| Phi Operand Resolver | 绑定 Phi 输入 |
| Exception SSA Adapter | 处理异常控制流 |
| SSA Validator | 验证 SSA 不变量 |
| SSA Result Builder | 生成 SSA Method IR |

---

## 4. SSA 数据模型

### 4.1 SsaMethod

```rust
pub struct SsaMethod {
    pub method_id: MethodId,
    pub source_ir_id: MethodIrId,
    pub graph_id: GraphId,
    pub blocks: Vec<SsaBasicBlock>,
    pub values: Vec<SsaValue>,
    pub variables: Vec<SsaVariable>,
    pub phi_nodes: Vec<PhiNode>,
    pub source_map: SsaSourceMap,
    pub status: SsaBuildStatus,
}
```

### 4.2 SsaBasicBlock

```rust
pub struct SsaBasicBlock {
    pub id: SsaBlockId,
    pub source_block: IrBlockId,
    pub phi_nodes: Vec<PhiNodeId>,
    pub operations: Vec<SsaOperation>,
    pub terminator: SsaTerminator,
    pub predecessors: Vec<SsaBlockId>,
    pub successors: Vec<SsaBlockId>,
}
```

Phi Node 必须位于 Basic Block 的普通 Operation 之前。

### 4.3 ID 类型

```rust
pub struct SsaBlockId(pub u32);
pub struct SsaValueId(pub u32);
pub struct SsaVariableId(pub u32);
pub struct PhiNodeId(pub u32);
pub struct SsaOperationId(pub u32);
pub struct SsaVersion(pub u32);
```

所有 ID 在单个 SsaMethod 范围内唯一。

### 4.4 SSA Variable

```rust
pub struct SsaVariable {
    pub id: SsaVariableId,
    pub kind: SsaVariableKind,
    pub value_type: IrValueType,
    pub source_slot: Option<u16>,
}
```

```rust
pub enum SsaVariableKind {
    LocalSlot {
        slot: u16,
    },
    StackTemporary {
        source_value: IrValueId,
    },
    Parameter {
        parameter_index: u16,
    },
    ExceptionValue {
        handler_block: IrBlockId,
    },
}
```

约束：

- LocalSlot 变量由 JVM Local Slot 映射产生。
- StackTemporary 表示非 Local Slot 的中间计算值。
- Parameter 表示方法参数。
- ExceptionValue 表示 Handler 接收到的异常引用。
- SSA Variable 不等同于 Java 源码变量。

### 4.5 SSA Value

```rust
pub struct SsaValue {
    pub id: SsaValueId,
    pub variable: SsaVariableId,
    pub version: SsaVersion,
    pub value_type: IrValueType,
    pub definition: SsaDefinition,
}
```

```rust
pub enum SsaDefinition {
    Parameter {
        parameter_index: u16,
    },
    Operation {
        operation_id: SsaOperationId,
    },
    Phi {
        phi_node_id: PhiNodeId,
    },
    ExceptionEntry {
        handler_block: SsaBlockId,
    },
    Undefined {
        reason: UndefinedValueReason,
    },
}
```

每个 SsaValue 必须且只能具有一个 Definition。

---

## 5. SSA Variable 映射

### 5.1 Local Slot 映射

同一个 JVM Local Slot 对应一个稳定的 SSA Variable。

例如：

```text
slot 1
    |
    v
SSA Variable V1
    |
    +-- V1_0
    +-- V1_1
    +-- V1_2
    +-- V1_3
```

不同控制流路径可能形成不同版本。

### 5.2 类型变化

JVM Local Slot 可能在不同生命周期保存不同类型的值。

因此：

- SSA Variable 身份不直接由某个单一 Java 类型决定。
- 每个 SSA Value 都具有独立类型。
- Phi Node 输入必须进行类型兼容性检查。
- 类型合并使用 M2 Verification Type System 和 M3-010 类型传播规则。

如果类型无法可靠合并，必须标记 Unknown 或 Unsupported，不能随意选择某个输入类型。

### 5.3 Long 和 Double

Long 和 Double 在 JVM Local Frame 中占两个 Slot。

但在 SSA 中：

- 一个 Long 对应一个 SSA Value。
- 一个 Double 对应一个 SSA Value。
- 其第二 Slot 不创建独立 SSA Variable。
- Slot 覆盖规则复用 M2-004。

### 5.4 参数初始化

参数应具有初始 SSA Definition。

```text
parameter 0 -> %v0
parameter 1 -> %v1
parameter 2 -> %v2
```

Instance Method 的 `this` 是独立参数。

构造方法中的 `this` 必须保留 UninitializedThis 状态，直到对应初始化操作完成。

---

## 6. Phi Node

### 6.1 定义

Phi Node 用于在控制流汇合时选择当前路径对应的 SSA Value。

例如：

```mermaid
flowchart TD
    A["Entry"] --> B["x = 10"]
    A --> C["x = 20"]
    B --> D["Merge"]
    C --> D
    D --> E["use x"]
```

非 SSA 语义：

```text
if condition:
    x = 10
else:
    x = 20

use(x)
```

SSA：

```text
Block B:
    %x1 = constant(10)

Block C:
    %x2 = constant(20)

Block D:
    %x3 = phi(B: %x1, C: %x2)
    use(%x3)
```

### 6.2 PhiNode

```rust
pub struct PhiNode {
    pub id: PhiNodeId,
    pub block: SsaBlockId,
    pub variable: SsaVariableId,
    pub result: SsaValueId,
    pub incoming: Vec<PhiIncoming>,
    pub phi_kind: PhiKind,
}
```

```rust
pub struct PhiIncoming {
    pub predecessor: SsaBlockId,
    pub value: SsaValueId,
}
```

### 6.3 PhiKind

```rust
pub enum PhiKind {
    LocalVariable,
    ExceptionState,
    StackMerge,
}
```

V1 应以 LocalVariable Phi 为主要目标。

ExceptionState 和 StackMerge 必须在明确的输入语义和测试覆盖后启用。

### 6.4 Phi 输入

Phi Node 的输入必须按 CFG 前驱关系建立。

对于一个具有 N 个前驱的 Block，普通 Phi Node 必须具有与所选 SSA 控制流视图对应的 N 个前驱输入。

如果存在平行边：

- Phi 输入按前驱 Block 的语义身份处理。
- 不应仅因存在多条同一源块到目标块的平行边，就重复创建相同变量的 Phi 输入。
- 如不同边具有不同状态语义，必须保留 Edge 身份和边状态，不能简单折叠。

### 6.5 Phi Node 类型

Phi Node 的结果类型必须满足所有有效输入值的类型兼容要求。

禁止：

- 随意将不同类型合并为 Object。
- 丢失 Null 与 Reference 的区别。
- 忽略 Uninitialized Reference 状态。
- 将 Unknown 当作合法具体类型。

---

## 7. Dominance Frontier 与 Phi 插入

### 7.1 依赖

Phi Placement 使用 M3-004 输出：

- Dominator Tree。
- Immediate Dominator。
- Dominance Frontier。
- Reachability。
- CFG Edge Filter。

### 7.2 定义位置

对每个 SSA Variable，收集其所有定义所在 Basic Block。

定义来源包括：

- Parameter Initialization。
- LocalWrite。
- StackTemporary Definition。
- Exception Entry。
- 其他经批准的 SSA Definition。

### 7.3 Iterated Dominance Frontier

对于变量 x，其 Phi 插入候选位置来自：

\[
DF(x)=\bigcup_{d\in DefBlocks(x)}DF(d)
\]

实际算法需要计算 Iterated Dominance Frontier，而不是仅检查原始 Definition Block 的一次 Frontier。

### 7.4 Worklist 算法

```text
for each variable v:
    worklist = definition_blocks(v)
    visited = empty_set

    while worklist is not empty:
        block = worklist.pop()

        for frontier_block in dominance_frontier(block):
            if frontier_block not in visited:
                insert_phi(frontier_block, v)
                visited.add(frontier_block)

                if frontier_block not in definition_blocks(v):
                    worklist.push(frontier_block)
```

### 7.5 Pruned SSA

V1 采用 Pruned SSA 作为目标。

即只在变量在对应控制流区域可能被使用的情况下插入 Phi Node。

需要使用变量活跃性信息或可靠的向前活跃分析减少无效 Phi。

实现策略：

1. 初期允许实现完整 SSA。
2. 在算法正确性得到验证后引入 Pruned SSA。
3. Phi 插入必须保持语义等价。
4. 不得以过度优化影响正确性。

### 7.6 Phi Placement 结果

```rust
pub struct PhiPlacementResult {
    pub inserted: Vec<PhiNodeId>,
    pub variable_count: usize,
    pub block_count: usize,
    pub status: PhiPlacementStatus,
}
```

---

## 8. SSA Renaming

### 8.1 目的

SSA Renaming 为每个变量定义生成唯一版本，并替换所有变量使用。

### 8.2 算法基础

使用 Dominator Tree 的深度优先遍历。

每个变量维护：

- 当前版本计数器。
- 当前版本栈。

### 8.3 Renaming State

```rust
pub struct SsaRenameState {
    pub counters: HashMap<SsaVariableId, u32>,
    pub stacks: HashMap<SsaVariableId, Vec<SsaValueId>>,
}
```

### 8.4 版本生成

```rust
fn new_version(
    variable: SsaVariableId,
    state: &mut SsaRenameState,
) -> SsaValueId;
```

每次创建新的 Definition：

1. 增加对应变量版本。
2. 创建新的 SSA Value。
3. 将 SSA Value 压入变量版本栈。
4. 将定义结果绑定到 Operation 或 Phi Node。

### 8.5 重命名顺序

每个 Block 按以下顺序处理：

1. 处理 Block 开头的 Phi Node。
2. 为每个 Phi Node 结果创建 SSA Value。
3. 按顺序处理普通 Operation。
4. 替换 Operation 的变量输入。
5. 为 Operation 定义创建 SSA Value。
6. 为 CFG 后继 Block 的 Phi Node 填充当前输入。
7. 递归处理 Dominator Tree 子节点。
8. 回退当前 Block 中创建的变量版本。

### 8.6 Dominator Tree Traversal

```text
rename(block):
    process_phi_definitions(block)
    process_operations(block)
    fill_successor_phi_inputs(block)

    for child in dominator_tree.children(block):
        rename(child)

    restore_variable_stacks(block)
```

必须记录每个 Block 的 Stack Push 数量，以便正确恢复变量版本。

### 8.7 未定义变量

如果某条路径读取变量时没有可用 Definition：

- 不得伪造一个普通常量。
- 不得任意引用其他路径的 Value。
- 必须生成明确的 Undefined Definition 或 Unknown 状态。
- 记录诊断。
- 根据输入 IR 状态确定 SSA Result 是 Partial 还是 Unsupported。

### 8.8 确定性

版本编号和遍历顺序必须确定。

建议：

- Variable 按稳定 ID 排序。
- Block 按稳定 ID 排序。
- Dominator Tree 子节点按稳定 Block ID 排序。
- Phi Incoming 按稳定前驱 ID 排序。

同一输入应产生一致的 SSA 结构。

---

## 9. Exception-aware SSA

### 9.1 基本原则

异常边也是控制流的一部分，但异常发生于普通指令执行期间，因此不能直接把异常控制流等同于普通 Block Terminator。

### 9.2 Exception Edge View

SSA 构建必须明确指定控制流视图：

```rust
pub enum SsaEdgeView {
    NormalOnly,
    NormalAndExceptional,
    SemanticExceptional,
}
```

说明：

| 模式 | 含义 |
|---|---|
| NormalOnly | 仅正常控制流 |
| NormalAndExceptional | 包含 CFG 中全部已构建异常边 |
| SemanticExceptional | 根据可信异常语义构建异常状态 |

默认策略：

- 普通局部变量 SSA 使用 NormalAndExceptional。
- 如果异常边仅为 ConservativeProtectedRegion，必须保留其不确定性。
- SemanticExceptional 仅在输入提供可信异常点位和状态信息时启用。

### 9.3 异常点位状态

对于可能抛出异常的 Operation，必须区分：

- Operation 执行前状态。
- Operation 正常执行后状态。
- Operation 异常转移状态。

不能无条件将正常执行后的 Local Variable 状态用于 Handler。

异常边的 Local Variable 输入必须与 M2 Frame State 的异常边输入语义一致。

### 9.4 Handler Phi

当多个异常来源到达同一个 Handler，并且对应 Local Variable 状态不同，可能需要 Phi Node。

Handler 的异常对象本身由 Exception Entry Value 提供。

对于不同 ExceptionTable Entry 到达同一 Handler 的情况：

- 保留 ExceptionTable 原始顺序。
- 保留异常来源信息。
- 不得把不同异常来源未经类型检查直接合并。
- 异常对象的具体类型应由 Handler Frame 和 M2 Verification Type System 约束。

### 9.5 保守异常边

如果 CFG 使用保守异常边，但无法证明某条异常边的实际运行时状态：

- SSA 可以构建结构性保守结果。
- 必须记录来源和可信度。
- 不得声称所有 Phi 输入都对应已证明可发生的运行时路径。
- 相关分析结果需要保留 Conservative 标记。

### 9.6 异常状态与 Phi

Phi Node 必须按实际选择的 CFG Edge View 建立输入。

不允许：

- 正常控制流下构建 Phi，之后偷偷混入异常输入。
- 将 Exception Site 的输入状态错误替换为 Block Exit State。
- 丢失 ExceptionTable 来源。
- 将不确定异常边当作确定执行路径。

---

## 10. Stack Temporary SSA

### 10.1 目的

M3-006 中的 StackTemporary 表示由 JVM Operand Stack 转换产生的中间计算值。

这些值通常天然具有单一定义，但必须明确建立 SSA 映射。

### 10.2 转换规则

对于：

```text
%v3 = add(%v1, %v2)
```

SSA：

```text
%ssa3 = add(%ssa1, %ssa2)
```

如果同一个非 SSA Value 被多个 Operation 使用，所有使用必须引用同一个 SSA Definition。

### 10.3 跨 Block Value

非 SSA IR 中不允许将某个只在局部块内有效的临时栈值任意传递到其他块。

跨 Block 的数据必须通过：

- Local Slot 状态。
- CFG 合并状态。
- Phi Node。
- 显式 Exception Entry。

如果出现无法解释的跨 Block StackTemporary，应判定输入 IR 或 Lifting 结果存在不一致。

---

## 11. SSA Operation

### 11.1 基本结构

```rust
pub struct SsaOperation {
    pub id: SsaOperationId,
    pub kind: IrOperationKind,
    pub operands: Vec<SsaOperand>,
    pub result: Option<SsaValueId>,
    pub source_operations: Vec<IrOperationId>,
}
```

### 11.2 Operand

```rust
pub enum SsaOperand {
    Value(SsaValueId),
    Constant(IrConstant),
    MethodReference(MethodReference),
    FieldReference(FieldReference),
    TypeReference(TypeReference),
    BlockReference(SsaBlockId),
}
```

### 11.3 LocalRead / LocalWrite

在 SSA 转换完成后：

- LocalRead 转换为对当前 SSA Value 的引用。
- LocalWrite 转换为新的 SSA Definition。
- LocalRead 和 LocalWrite 的来源信息必须保留。
- 原始 Slot 信息保留在来源映射和变量元数据中。

最终 SSA 中不应再依赖可变 Local Slot 状态表达数据流。

---

## 12. SSA Terminator

SSA Terminator 与非 SSA Terminator 保持一致的控制流结构，但其中所有 Value 引用都必须转换为 SSA Value。

```rust
pub enum SsaTerminator {
    FallThrough {
        target: SsaBlockId,
    },
    Branch {
        condition: SsaValueId,
        true_target: SsaBlockId,
        false_target: SsaBlockId,
    },
    Jump {
        target: SsaBlockId,
    },
    Switch {
        selector: SsaValueId,
        cases: Vec<SsaSwitchCase>,
        default_target: SsaBlockId,
    },
    Return {
        value: Option<SsaValueId>,
    },
    Throw {
        exception: SsaValueId,
    },
    Unreachable,
    Unsupported {
        reason: String,
    },
}
```

所有引用必须满足 SSA Definition 的支配约束。

---

## 13. SSA 验证

### 13.1 唯一定义

每个 SSA Value 必须恰有一个 Definition。

### 13.2 使用有效性

每个 SSA Operand 必须引用已定义的 SSA Value，或者明确标记为 Undefined。

### 13.3 Dominance 验证

普通 Operation 使用的 SSA Value，其 Definition 必须支配该 Use。

同一 Block 内，Definition 必须在 Use 之前。

Phi Node 输入采用边支配语义：

- Phi Incoming 对应特定前驱边。
- 输入 Value 必须在对应前驱路径上可用。
- 不能简单按 Phi Node 所在 Block 内的普通指令顺序验证。

### 13.4 Phi 验证

必须检查：

- Phi Node 位于 Block 开头。
- Phi Variable 合法。
- Phi Result 唯一。
- Incoming 前驱有效。
- Incoming Value 有效。
- Incoming 与 CFG Edge View 一致。
- Phi 输入类型兼容。
- 不存在遗漏的必要前驱输入。

### 13.5 Renaming 验证

检查：

- 版本唯一。
- 版本顺序稳定。
- Variable Stack 恢复正确。
- 不同路径的 Value 不发生错误串用。
- Dominator Tree Traversal 完整。

### 13.6 异常验证

检查：

- Handler Entry Value 合法。
- Exception Phi 输入来源明确。
- Exception Edge View 一致。
- 异常输入状态与 M2 Frame 语义一致。
- Conservative 异常来源得到标记。

### 13.7 验证结果

```rust
pub struct SsaValidationResult {
    pub status: SsaValidationStatus,
    pub diagnostics: Vec<SsaDiagnostic>,
}
```

```rust
pub enum SsaValidationStatus {
    Valid,
    Invalid,
    Partial,
    Unsupported,
}
```

---

## 14. SSA 构建状态

```rust
pub enum SsaBuildStatus {
    Complete,
    Partial,
    Unsupported,
    Failed,
}
```

### Complete

输入 Method IR 完整，所有需要转换的变量均完成 SSA 转换，所有 Phi 和引用通过验证。

### Partial

部分变量或控制流区域完成转换，但存在明确标记的 Unknown、Undefined 或不确定异常状态。

### Unsupported

输入包含当前实现不能可靠处理的结构。

### Failed

输入无效、资源超限或内部不变量破坏。

Partial 和 Unsupported 结果不得直接作为完整 Def-Use 或 Data Flow Analysis 输入。

---

## 15. Rust 模块组织

建议模块：

```text
classveil-ssa/
├── src/
│   ├── lib.rs
│   ├── ids.rs
│   ├── method.rs
│   ├── block.rs
│   ├── variable.rs
│   ├── value.rs
│   ├── phi.rs
│   ├── operation.rs
│   ├── terminator.rs
│   ├── source_map.rs
│   ├── edge_view.rs
│   ├── variable_discovery.rs
│   ├── definition_collector.rs
│   ├── phi_placement.rs
│   ├── renaming.rs
│   ├── exception_adapter.rs
│   ├── validation.rs
│   └── diagnostics.rs
```

实际 Crate 划分服从 JRX-TECH-002、JRX-TECH-003。

### 15.1 主要 API

```rust
pub struct SsaBuildOptions {
    pub edge_view: SsaEdgeView,
    pub pruned_ssa: bool,
    pub validate_result: bool,
    pub max_phi_nodes: usize,
    pub max_values: usize,
}
```

```rust
pub trait SsaBuilder {
    fn build(
        &self,
        input: &MethodIR,
        dominance: &DominanceResult,
        options: &SsaBuildOptions,
    ) -> Result<SsaBuildOutcome, SsaBuildError>;
}
```

```rust
pub struct SsaBuildOutcome {
    pub method: SsaMethod,
    pub diagnostics: Vec<SsaDiagnostic>,
}
```

构建过程必须支持：

- Cancellation。
- Resource Budget。
- Deterministic Output。
- Diagnostic Collection。

---

## 16. 性能要求

重点测量：

| 场景 | 指标 |
|---|---|
| 简单方法 | SSA 基础开销 |
| 大量 Local Slot | Variable Discovery |
| 多定义变量 | Phi Placement |
| 大型 Dominator Tree | Renaming |
| 高度汇合 CFG | Phi Node 数量 |
| 深层循环 | 版本创建 |
| 大量异常边 | Exception SSA |
| 不可约 CFG | SSA 完整性 |

算法性能应通过实际 Benchmark 验证，不设未经测量的固定承诺。

Phi Placement 必须避免重复插入。

Renaming 必须避免对变量版本栈进行无意义全量复制。

---

## 17. 测试规范

### 17.1 Unit Tests

| 编号 | 测试场景 | 验证目标 |
|---|---|---|
| UT-001 | 单一定义 | SSA Value 唯一性 |
| UT-002 | 多次 LocalWrite | 版本生成 |
| UT-003 | 单一 LocalRead | Use 替换 |
| UT-004 | Diamond CFG | Phi 插入 |
| UT-005 | Nested Branch | 多层 Phi |
| UT-006 | Loop | 循环 Phi |
| UT-007 | Nested Loop | 多层循环 |
| UT-008 | Multiple Definitions | Iterated DF |
| UT-009 | Unreachable Block | 可达性策略 |
| UT-010 | Long/Double | 双 Slot 语义 |
| UT-011 | Parameter | 初始 Definition |
| UT-012 | Undefined Local | Undefined 处理 |
| UT-013 | Dominator Traversal | 重命名顺序 |
| UT-014 | Phi Input | 前驱输入正确性 |
| UT-015 | Exception Handler | 异常 SSA |
| UT-016 | Conservative Edge | 不确定性标记 |
| UT-017 | Irreducible CFG | 一般图支持 |
| UT-018 | Source Mapping | 来源保留 |

### 17.2 Integration Tests

至少覆盖：

- 简单局部变量赋值。
- 连续覆盖赋值。
- If/Else。
- 多层 If/Else。
- Switch。
- While。
- Do-While。
- For 编译后的循环结构。
- Break。
- Continue。
- 多层嵌套循环。
- 多入口不可约 CFG。
- try/catch。
- 多 Handler。
- finally 相关结构。
- 构造方法。
- invokedynamic。
- Long/Double 参数和返回值。

### 17.3 Differential Tests

对照：

- 独立 SSA Reference Implementation。
- Dominance Frontier Reference Algorithm。
- Iterative Dominance Set Oracle。
- 独立生成的随机 CFG。
- 手工定义的 SSA 测试样例。

参考实现仅用于测试，不成为正式运行时依赖。

### 17.4 Property Tests

至少验证：

1. SSA Value 定义唯一。
2. 所有 Use 引用有效 Definition。
3. Phi 输入与前驱一致。
4. Phi Result 定义唯一。
5. Definition 支配普通 Use。
6. Phi Input 满足边支配规则。
7. SSA 版本编号确定。
8. SSA 与原始 IR 的语义保持一致。
9. Local Slot 双槽约束没有被破坏。
10. 异常边来源没有丢失。

### 17.5 Fuzz Tests

输入包括：

- 随机 CFG。
- 随机 Dominator Tree。
- 多重边 CFG。
- 不可约 CFG。
- 多异常 Handler CFG。
- 大量 Phi 候选点。
- 不可达 Block。
- Undefined Local。
- 不完整 IR。

要求：

- 不 panic。
- 不无限循环。
- 不产生重复 Definition。
- 不产生悬空 Value 引用。
- 超出资源预算时返回明确错误。

---

## 18. 安全与可靠性

1. SSA 构建不得执行目标程序。
2. SSA 不依赖 JVM。
3. 输入 IR 必须经过结构验证。
4. Dominance 输入必须与 CFG 版本一致。
5. 不允许跨 Method 混用 SSA Value。
6. 不允许跨 Graph 混用 Block ID。
7. 不允许把 Unknown 转换为确定类型。
8. 不允许遗漏异常边而标记完整结果。
9. 所有资源消耗必须受到限制。
10. 所有结果必须可重复构建。
11. 失败不得破坏原始 Method IR。
12. SSA 构建必须支持取消。

---

## 19. 交付物

| 编号 | 交付物 |
|---|---|
| DEL-001 | SSA Data Model |
| DEL-002 | SSA Variable Model |
| DEL-003 | SSA Value Model |
| DEL-004 | Phi Node Model |
| DEL-005 | Dominance Frontier Integration |
| DEL-006 | Phi Placement Algorithm |
| DEL-007 | SSA Renaming Algorithm |
| DEL-008 | Exception-aware SSA |
| DEL-009 | SSA Terminator |
| DEL-010 | SSA Validator |
| DEL-011 | SSA Diagnostics |
| DEL-012 | Source Mapping Integration |
| DEL-013 | Unit & Integration Tests |
| DEL-014 | Differential Tests |
| DEL-015 | Fuzz Tests |
| DEL-016 | Performance Benchmark |
| DEL-017 | M3-008 Def-Use Integration Contract |

---

## 20. 验收标准

- [ ] SSA 数据模型完成。
- [ ] SSA Variable 与 JVM Local Slot 分离。
- [ ] SSA Value 单一定义约束完成。
- [ ] 参数初始 Definition 完成。
- [ ] Phi Node 模型完成。
- [ ] Dominance Frontier 集成完成。
- [ ] Iterated Dominance Frontier Phi 插入完成。
- [ ] SSA Renaming 完成。
- [ ] Dominator Tree Traversal 完成。
- [ ] Phi Incoming 绑定完成。
- [ ] LocalRead / LocalWrite SSA 转换完成。
- [ ] Long/Double 双 Slot 语义正确。
- [ ] Exception Edge View 策略完成。
- [ ] Handler SSA 状态处理完成。
- [ ] Undefined 与 Unknown 处理完成。
- [ ] SSA Validator 完成。
- [ ] Definition Dominance 检查完成。
- [ ] Phi 输入验证完成。
- [ ] Source Mapping 完整。
- [ ] 通过 Diamond、Loop、Nested Loop 测试。
- [ ] 通过 Exception CFG 测试。
- [ ] 通过不可约 CFG 测试。
- [ ] 通过 Differential Tests。
- [ ] 通过 Fuzz Tests。
- [ ] 支持 Cancellation 和 Resource Budget。
- [ ] 不执行目标程序。

规范编制完成不代表代码实现或工程验收通过。

---

## 21. 架构决策记录

### JRX-M3-ADR-067：采用 SSA 作为分析阶段主要数据流表示

**决策**：Method IR 完成提升后，使用 SSA 表示显式定义和数据依赖。

**原因**：降低 Def-Use、常量传播和类型传播的复杂度。

### JRX-M3-ADR-068：SSA Variable 与 Local Slot 分离

**决策**：Local Slot 作为来源存储位置，SSA Variable 作为逻辑变量身份。

**原因**：一个 Slot 在不同路径和生命周期内可能产生多个值。

### JRX-M3-ADR-069：使用 Dominance Frontier 插入 Phi

**决策**：使用 M3-004 Dominance Frontier 驱动 Phi Placement。

**原因**：建立统一的控制流与变量合并模型。

### JRX-M3-ADR-070：使用 Dominator Tree 执行 SSA Renaming

**决策**：通过 Dominator Tree DFS 和变量版本栈完成变量重命名。

**原因**：保证变量定义和使用关系满足支配约束。

### JRX-M3-ADR-071：V1 采用 Pruned SSA 演进策略

**决策**：优先保证完整 SSA 正确性，再引入基于活跃性信息的 Phi 剪枝。

**原因**：避免过早引入复杂优化，影响核心正确性。

### JRX-M3-ADR-072：异常控制流纳入 SSA 模型

**决策**：支持 NormalOnly、NormalAndExceptional、SemanticExceptional 三种 Edge View。

**原因**：避免异常 Handler 的局部变量状态被错误处理。

### JRX-M3-ADR-073：SSA 作为派生表示，不覆盖 Method IR

**决策**：保留原始非 SSA IR，并单独构建 SsaMethod。

**原因**：支持结果对照、诊断、重建和回归测试。

### JRX-M3-ADR-074：Phi Incoming 保留前驱身份

**决策**：Phi 输入必须保留来源前驱 Block，必要时保留 Edge 身份。

**原因**：保证多重边、异常边和控制流合并语义正确。

---

## 22. 后续工作

下一篇：

**JRX-M3-008《Def-Use 与 Use-Def Chain 规范》**

主要内容：

1. Definition 和 Use 模型。
2. Def-Use Chain。
3. Use-Def Chain。
4. Phi Node 的 Use 语义。
5. Operation Operand 关系。
6. SSA Value 索引。
7. 局部和全局数据依赖。
8. 跨 Block 数据依赖。
9. 异常控制流数据依赖。
10. Def-Use 验证。
11. 与 Data Flow Analysis 的集成。

