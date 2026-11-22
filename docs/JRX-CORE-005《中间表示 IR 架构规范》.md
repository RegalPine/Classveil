# JRX-CORE-005《中间表示 IR 架构规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-CORE-005 |
| 规范名称 | 中间表示 IR 架构规范 |
| 产品 | Classveil |
| 规范系列 | JRX-CORE |
| 版本 | V1.0 |
| 状态 | 正式设计规范 |
| 技术语言 | Rust |
| 前置规范 | JRX-CORE-001 ～ JRX-CORE-004 |

---

# 1. 规范目的

建立 Classveil 核心引擎统一的 Intermediate Representation（IR，中间表示）架构，规范 Java 字节码到程序语义 IR 的转换方式，以及 IR 在控制流分析、数据流分析、类型推断、Java 语义恢复与源码生成中的职责。

IR 是 Classveil 将 JVM 字节码转换为可分析、可理解、可恢复程序结构的核心基础设施。

本规范重点解决：

- IR 的定位及边界。
- IR 与 Bytecode Model 的关系。
- IR 与 JVM Semantic Model 的关系。
- IR 的层级设计。
- IR Instruction 模型。
- Value 模型。
- Expression 与 Operation 模型。
- Basic Block 模型。
- SSA 设计。
- Phi 节点设计。
- IR 转换流程。
- IR 验证机制。
- IR 优化边界。
- IR 与后续分析引擎的契约。

---

# 2. IR 设计目标

## 2.1 核心目标

Classveil IR 必须满足：

| 目标 | 说明 |
|---|---|
| Semantic Preservation | 保留原始程序语义 |
| Analysis Friendly | 支持静态分析 |
| Decompilation Friendly | 支持 Java 源码恢复 |
| Structure Friendly | 支持程序结构重建 |
| Type Friendly | 支持类型推断 |
| Provenance Friendly | 保留来源追踪 |
| Transformable | 支持多阶段转换 |
| Verifiable | 可验证 IR 合法性 |
| Incremental | 支持局部转换及后续增量分析 |
| Recoverable | 允许不完整或不确定语义 |
| Stable | 具备稳定的内部数据契约 |

## 2.2 非目标

Classveil IR 不以以下目标为主：

- CPU Machine Code 生成。
- Native Code 编译。
- JIT 编译。
- JVM 执行。
- 运行时优化。
- 通用编译器后端。
- LLVM IR 兼容。
- 代码生成器兼容性。
- 将 Java 程序编译为其他语言。

Classveil IR 是逆向分析与源码恢复领域的内部表示，不是通用编译器输出格式。

---

# 3. IR 在核心引擎中的定位

## 3.1 核心流水线

```mermaid
flowchart TD
    A[Class File Model] --> B[Bytecode Model]
    B --> C[JVM Semantic Model]
    C --> D[IR Construction]
    D --> E[IR Verification]
    E --> F[CFG Analysis]
    F --> G[DFG Analysis]
    G --> H[Type Inference]
    H --> I[Semantic Recovery]
    I --> J[Java AST]
    J --> K[Source Generation]
```

IR 是从 JVM 指令语义向高级程序结构分析过渡的统一表达层。

## 3.2 IR 的职责

IR 负责：

- 表达程序操作。
- 表达数据依赖。
- 表达值来源。
- 表达变量及赋值关系。
- 表达控制流组织。
- 表达方法调用。
- 表达异常行为。
- 表达类型信息。
- 表达程序结构恢复所需的语义事实。
- 保留原始字节码映射关系。

IR 不负责：

- 原始 Class 文件解析。
- Opcode 解码。
- JVM 指令语义定义。
- 完整 CFG 算法。
- 完整 DFG 算法。
- 完整类型推断。
- Java AST 生成。
- 最终 Java 文本输出。

---

# 4. IR 架构决策

## 4.1 采用分层 IR

Classveil 不采用单一 IR 表达所有阶段。

采用多阶段 IR 体系：

```text
Bytecode-Aligned IR
        ↓
Control Flow IR
        ↓
SSA Analysis IR
        ↓
Semantic Recovery IR
        ↓
Java AST
```

各层次服务不同目的，不能强制所有分析及恢复任务使用同一种表示。

## 4.2 IR 层次

| 层级 | 名称 | 主要职责 |
|---|---|---|
| L0 | Bytecode-Aligned IR | 保留指令对应关系，表达语义操作 |
| L1 | Control Flow IR | 基于 Basic Block 组织程序结构 |
| L2 | SSA IR | 表达变量定义、使用及数据依赖 |
| L3 | Semantic Recovery IR | 表达高层程序结构和恢复结果 |
| L4 | Java AST | 表达可生成 Java 源码的语法结构 |

本规范重点定义 L0、L1 与 L2 的基础契约。L3 将由 Java 语义恢复相关规范继续定义。

---

# 5. IR 总体模型

## 5.1 IR Module

IR Module 是方法级及类级 IR 的组织容器。

```text
IR Module
├── Module Metadata
├── Class IR
│   ├── Field IR
│   ├── Method IR
│   │   ├── Method Metadata
│   │   ├── Basic Blocks
│   │   ├── Instructions
│   │   ├── Values
│   │   ├── Control Flow
│   │   └── Exception Regions
│   └── Source Mapping
```

## 5.2 IR 范围

Classveil IR 必须支持：

- Class。
- Field。
- Method。
- Basic Block。
- Instruction。
- Value。
- Operation。
- Expression。
- Terminator。
- Control Flow Edge。
- Exception Region。
- Type Annotation。
- Source Origin。

## 5.3 IR 组织方式

```mermaid
flowchart TD
    A[IR Module] --> B[Class IR]
    B --> C[Field IR]
    B --> D[Method IR]
    D --> E[IR Function]
    E --> F[Basic Block]
    F --> G[IR Instruction]
    G --> H[Value]
    G --> I[Operation]
    E --> J[Terminator]
    E --> K[Control Flow]
    E --> L[Exception Region]
    E --> M[Source Origin]
```

---

# 6. L0：Bytecode-Aligned IR

## 6.1 定义

Bytecode-Aligned IR 是从 JVM Bytecode 及 JVM Semantic Model 转换得到的语义化指令表示。

它保留字节码位置、指令顺序、指令语义与操作数关联，同时将 JVM 指令转化为统一的 IR Operation。

## 6.2 设计原则

L0 必须：

- 保留原始字节码顺序。
- 保留原始 Offset。
- 保留 Opcode 来源。
- 保留操作数来源。
- 将 JVM 指令映射为统一 Operation。
- 具备明确的输入与输出 Value。
- 保留副作用。
- 保留异常可能性。
- 不强制进行高级语义重建。

## 6.3 L0 示例

原始 Java：

```java
int sum = a + b;
```

对应字节码可能表达：

```text
iload_1
iload_2
iadd
istore_3
```

L0 IR：

```text
%v1 = local_load slot_1 : int
%v2 = local_load slot_2 : int
%v3 = int_add %v1, %v2
local_store slot_3, %v3
```

L0 IR 不再依赖具体 Opcode 编码形式，但保留 Opcode 关联信息。

## 6.4 L0 与 Bytecode 的关系

```mermaid
flowchart LR
    A[JVM Opcode] --> B[Bytecode Decoder]
    B --> C[Instruction Model]
    C --> D[JVM Semantic Model]
    D --> E[L0 IR Operation]
    E --> F[Value / Effect / Origin]
```

L0 不允许无依据地删除、合并或重写原始指令语义。

---

# 7. L1：Control Flow IR

## 7.1 定义

Control Flow IR 将方法级 L0 IR 按控制流组织为 Basic Block，并建立明确的控制流关系。

L1 是 Classveil 后续 CFG 分析与程序结构理解的主要基础。

## 7.2 Basic Block

Basic Block 是具有单一入口及明确终止控制行为的指令序列。

Basic Block 的基本约束：

- 一个 Block 有唯一入口。
- Block 内部不发生外部控制跳转。
- Block 由 Terminator 结束。
- Terminator 决定后继控制路径。
- Block 内普通 Instruction 按顺序执行语义解释。

## 7.3 Basic Block 结构

```text
Basic Block
├── Block ID
├── Instructions
├── Terminator
├── Predecessors
├── Successors
├── Block Metadata
└── Validation State
```

## 7.4 Block ID

Block ID 为方法级唯一标识。

不得将 Bytecode Offset 直接作为 Block ID。

两者分别承担：

- Block ID：IR 内部结构身份。
- Bytecode Offset：原始程序位置关联。

## 7.5 Block 边类型

| Edge | 说明 |
|---|---|
| Normal | 普通控制流 |
| True | 条件为真 |
| False | 条件为假 |
| Switch Case | Switch 分支 |
| Default | Switch 默认分支 |
| Exceptional | 异常控制流 |
| Unresolved | 未能解析的控制目标 |

## 7.6 Control Flow IR

```mermaid
flowchart TD
    B0[Block 0] -->|True| B1[Block 1]
    B0 -->|False| B2[Block 2]
    B1 --> B3[Block 3]
    B2 --> B3
    B3 --> B4[Exit]
```

## 7.7 L1 必须支持

- Basic Block。
- Block Terminator。
- Successor。
- Predecessor。
- Conditional Branch。
- Unconditional Branch。
- Switch。
- Return。
- Throw。
- Exceptional Edge。
- Unreachable Block。

---

# 8. L2：SSA Analysis IR

## 8.1 定义

SSA（Static Single Assignment，静态单赋值）是一种变量定义形式：每个 SSA Value 在逻辑上只具有一个定义位置。

Classveil 将 SSA 作为分析 IR 的重要形式，但不将 SSA 强制应用于全部 IR 层。

## 8.2 架构决策

Classveil 采用：

> **多层 IR + 可选 SSA 化的分析表示。**

不将 L0 Bytecode-Aligned IR 强制改造成 SSA。

不将 Java Source Recovery IR 限定为 SSA。

SSA 用于数据流分析、值追踪、变量关系推导和类型推断。

## 8.3 SSA 的优势

- 单一定义。
- 显式值依赖。
- 简化 Def-Use 分析。
- 提升数据流分析效率。
- 便于类型传播。
- 便于常量传播。
- 便于表达变量合并。
- 便于追踪值来源。
- 便于识别变量生命周期。

## 8.4 SSA 示例

Java：

```java
int x = 1;

if (flag) {
    x = 2;
} else {
    x = 3;
}

return x;
```

普通 IR：

```text
x = 1

if flag:
    x = 2
else:
    x = 3

return x
```

SSA IR：

```text
x_0 = 1

if flag:
    x_1 = 2
else:
    x_2 = 3

x_3 = phi(x_1, x_2)

return x_3
```

SSA 将变量的不同定义表示为不同 Value，并通过 Phi 表达控制流汇合处的值选择。

## 8.5 SSA 适用范围

| 分析任务 | SSA 适用性 |
|---|---|
| Def-Use Analysis | 高 |
| Data Flow Analysis | 高 |
| Type Inference | 高 |
| Constant Propagation | 高 |
| Value Tracking | 高 |
| Variable Recovery | 高 |
| Control Flow Analysis | 辅助 |
| Java Structure Recovery | 辅助 |
| Source Generation | 非直接输出形式 |

---

# 9. Phi Node Model

## 9.1 定义

Phi Node 表达多个控制流前驱到达当前 Block 时，某个 SSA Value 的来源选择关系。

## 9.2 Phi 的作用

Phi 不是 JVM 字节码指令。

Phi 是 IR 分析阶段的结构性表达。

它用于表示：

- 多路径赋值汇合。
- 循环变量状态。
- 条件分支变量合并。
- 多个 Def 的值选择。

## 9.3 Phi 结构

```text
Phi Node
├── Output Value
├── Incoming Values
│   ├── Predecessor Block
│   └── Value
└── Type Constraint
```

## 9.4 Phi 示例

```mermaid
flowchart TD
    A[Entry] --> B{Condition}
    B -->|True| C[x = 1]
    B -->|False| D[x = 2]
    C --> E[Merge]
    D --> E
    E --> F[phi x]
    F --> G[Return]
```

## 9.5 Phi 约束

- Phi 的输入必须与前驱控制流对应。
- 输入 Value 必须可追踪。
- Phi 输出具有唯一 Value ID。
- Phi 类型必须可推导或显式标记 Unknown。
- Phi 不得丢失输入来源信息。
- Phi 必须支持异常控制流汇合场景。
- Phi 的输入数量和 CFG 前驱关系必须一致。

---

# 10. IR Value Model

## 10.1 Value 定义

Value 是 IR 中数据流实体的统一抽象。

Value 不等同于 Java Variable。

Value 可以表示：

- 常量。
- 指令计算结果。
- 参数。
- 字段读取结果。
- 方法调用结果。
- 数组读取结果。
- Phi 输出。
- 未解析值。
- 不确定值。

## 10.2 Value 类型

```text
IR Value
├── Constant
├── Parameter
├── Instruction Result
├── Phi Result
├── Exception Value
├── Unknown Value
└── Unresolved Value
```

## 10.3 Value Identity

每个 Value 必须具备稳定的内部标识。

Value ID：

- 在所属 IR Function 范围内唯一。
- 不依赖 Java 变量名称。
- 不依赖 Slot Index。
- 不依赖 Bytecode Offset。
- 不依赖显示文本。

## 10.4 Value Metadata

```text
Value
├── Value ID
├── Value Kind
├── Type State
├── Definition
├── Uses
├── Origin
├── Confidence
└── Metadata
```

## 10.5 Value Origin

Value Origin 用于追踪 Value 的来源。

可能来源：

- Method Parameter。
- Constant Pool。
- Local Slot。
- Instruction。
- Field。
- Method Call。
- Array。
- Phi。
- Exception。
- Unknown。

Origin 必须允许多来源关系。

---

# 11. IR Operation Model

## 11.1 定义

Operation 表示程序语义操作，不直接绑定 JVM Opcode 编码。

一个 Opcode 可以转换为一个或多个 IR Operations。

多个 Opcode 也可以在后续 IR Transform 中合并为一个高级 Operation，但必须满足语义保真及来源追踪要求。

## 11.2 Operation 分类

| Operation Category | 示例 |
|---|---|
| Constant | Constant Integer |
| Arithmetic | Add / Sub / Mul / Div |
| Bitwise | And / Or / Xor |
| Comparison | Compare / Equal |
| Conversion | Cast / Convert |
| Memory | Local Load / Store |
| Field | Field Load / Store |
| Invocation | Method Call |
| Object | Allocate / Initialize |
| Array | Array Load / Store / Length |
| Control | Branch / Switch |
| Return | Return / Return Value |
| Exception | Throw |
| Monitor | Monitor Enter / Exit |
| Phi | Merge Value |
| Unknown | Unsupported Operation |

## 11.3 Operation 结构

```text
IR Operation
├── Operation ID
├── Operation Kind
├── Inputs
├── Outputs
├── Type Constraints
├── Effects
├── Origin
└── Metadata
```

## 11.4 Operation 与 Expression

Classveil IR 不强制每个 Operation 都构建为嵌套 Expression Tree。

采用：

- Operation-based IR 为主。
- Expression metadata 为辅助。
- 需要源码恢复时再构建表达式树或 AST。

此设计避免复杂表达式、循环、条件和异常行为被过早嵌套，导致数据流关系难以分析。

---

# 12. Terminator Model

## 12.1 定义

Terminator 是 Basic Block 中控制流终止及转移的结构。

Terminator 不属于普通 IR Instruction。

## 12.2 Terminator 类型

```text
Terminator
├── Branch
├── Conditional Branch
├── Switch
├── Return
├── Throw
├── Unreachable
└── Unknown
```

## 12.3 Branch

```text
Branch
└── Target Block
```

## 12.4 Conditional Branch

```text
Conditional Branch
├── Condition Value
├── True Target
└── False Target
```

## 12.5 Switch

```text
Switch
├── Selector Value
├── Case Values
├── Case Targets
└── Default Target
```

## 12.6 Return

```text
Return
├── Return Type
└── Return Value (Optional)
```

## 12.7 Throw

```text
Throw
└── Exception Value
```

Terminator 必须明确表示 Block 的所有正常控制出口。

---

# 13. IR Type Model

## 13.1 类型定位

IR Type 是 IR Value 的分析类型。

它与 JVM Verification Type、Java Source Type 和 Descriptor Type 存在关联，但不是同一个概念。

## 13.2 IR Type 分类

```text
IR Type
├── Void
├── Integer
├── Float
├── Long
├── Double
├── Reference
│   ├── Class
│   ├── Interface
│   └── Array
├── Null
├── Uninitialized
├── Unknown
└── Conflict
```

## 13.3 类型信息来源

- JVM Semantic Model。
- Method Descriptor。
- Field Descriptor。
- StackMapTable。
- Instruction Semantics。
- Value Flow。
- Type Inference。
- Class Hierarchy。
- Semantic Recovery。

## 13.4 类型置信度

IR Type 必须支持推断状态及置信度关联。

```text
Type Resolution
├── Exact
├── Inferred
├── Partial
├── Unknown
├── Unresolved
└── Conflict
```

不得将 Unknown Type 自动转换为确定类型。

---

# 14. Side Effect Model

## 14.1 定义

Side Effect 描述 Operation 除产生 Value 之外，对程序状态或外部语义产生的影响。

## 14.2 Effect 分类

| Effect | 说明 |
|---|---|
| Pure | 无可观察副作用 |
| Local Write | 局部状态更新 |
| Field Read | 字段读取 |
| Field Write | 字段写入 |
| Array Read | 数组读取 |
| Array Write | 数组写入 |
| Invocation | 方法调用 |
| Allocation | 对象或数组分配 |
| Monitor | 同步操作 |
| Exception | 可能产生异常 |
| Unknown | 无法确定 |

## 14.3 Effect 约束

- 不得将未知副作用视为 Pure。
- Method Invocation 默认具有不确定副作用。
- Field Write 必须保留。
- Array Write 必须保留。
- Monitor 操作必须保留。
- Exception Effect 不得在未验证情况下移除。
- Optimization 必须满足语义等价约束。

---

# 15. Source Origin 与 Bytecode Mapping

## 15.1 设计目标

IR 必须能够将每个 Operation、Value 及 Block 回溯至原始 Java Class 字节码位置。

## 15.2 Origin Model

```text
IR Origin
├── Class Identity
├── Method Identity
├── Bytecode Offset
├── Opcode
├── Source Line
├── Source File
├── Transformation History
└── Origin Confidence
```

## 15.3 Mapping 类型

| Mapping | 说明 |
|---|---|
| One-to-One | 一个字节码指令对应一个 IR Operation |
| One-to-Many | 一条字节码指令产生多个 IR Operation |
| Many-to-One | 多条字节码指令合并为一个 Operation |
| Synthetic | 分析过程中产生的结构 |
| Unmapped | 暂时无法关联来源 |

## 15.4 Mapping 约束

- 原始 Bytecode Offset 不可丢失。
- 合并 Operation 必须保留多个来源。
- Synthetic IR 必须明确标识。
- Phi Node 必须关联相关前驱路径。
- Source Line 仅作为辅助信息，不作为唯一定位标识。

---

# 16. IR Construction Pipeline

## 16.1 转换流程

```mermaid
flowchart TD
    A[Bytecode Instructions] --> B[Semantic Binding]
    B --> C[L0 IR Construction]
    C --> D[L0 Validation]
    D --> E[Block Boundary Identification]
    E --> F[L1 CFG IR Construction]
    F --> G[L1 Validation]
    G --> H[SSA Transformation]
    H --> I[L2 SSA Validation]
    I --> J[Analysis Ready IR]
```

## 16.2 Stage 1：Semantic Binding

建立 Bytecode Instruction 与 JVM Semantic Definition 的对应关系。

## 16.3 Stage 2：L0 Construction

将指令转化为语义 Operation，并建立 Value 及 Origin 关系。

## 16.4 Stage 3：Block Identification

识别：

- Method Entry。
- Branch Target。
- Switch Target。
- Branch Fallthrough。
- Exception Handler。
- Return。
- Throw。
- Unreachable Region。

## 16.5 Stage 4：L1 Construction

将 L0 Operation 组织为 Basic Block，建立控制流边及 Terminator。

## 16.6 Stage 5：SSA Transformation

根据 CFG 建立 SSA Value 定义关系。

## 16.7 Stage 6：IR Verification

对各阶段 IR 进行结构、类型、控制流、Value 及来源关联验证。

---

# 17. IR Transformation Framework

## 17.1 定义

IR Transformation 用于对 IR 进行结构调整、表达转换、优化及分析准备。

## 17.2 Transform 类型

| 类型 | 说明 |
|---|---|
| Structural Transform | 结构转换 |
| Normalization | 规范化 |
| SSA Transform | SSA 建立或调整 |
| Value Transform | Value 重写 |
| Expression Transform | 表达式转换 |
| Semantic Transform | 高层语义提升 |
| Optimization | 语义保持优化 |
| Recovery Transform | 源码恢复准备 |

## 17.3 Transform Contract

每个 Transform 必须声明：

- 输入 IR 层级。
- 输出 IR 层级。
- 变更范围。
- 变更内容。
- 语义保真约束。
- Origin Mapping 策略。
- Diagnostic 处理策略。
- Verification 要求。

## 17.4 Transform Pipeline

```mermaid
flowchart LR
    A[Input IR] --> B[Transform Pass]
    B --> C[IR Verification]
    C --> D{Valid?}
    D -->|Yes| E[Next Pass]
    D -->|No| F[Diagnostic]
    E --> G[Output IR]
```

## 17.5 Transform 隔离

Transform 不得直接修改其他分析模块内部状态。

所有变更必须通过 IR Transform API 进行，且相关分析缓存必须能够被识别为失效或需要重新计算。

---

# 18. IR Verification

## 18.1 验证目标

验证 IR 是否满足其所属层级的结构与语义约束。

## 18.2 L0 Verification

- Operation ID 唯一。
- Value ID 唯一。
- Operation Inputs 合法。
- Operation Outputs 合法。
- Operation Type 合法。
- Stack Effect 约束一致。
- Origin Mapping 合法。
- Instruction Coverage 可追踪。
- 不支持指令具有显式表示。

## 18.3 L1 Verification

- Block ID 唯一。
- Entry Block 存在。
- Terminator 存在。
- Branch Target 存在或明确 Unresolved。
- Predecessor / Successor 一致。
- Block 内指令顺序合法。
- 控制流边类型合法。
- Exception Edge 可追踪。
- Unreachable Block 状态明确。

## 18.4 L2 Verification

- SSA Value 定义唯一。
- Use 必须关联有效 Def 或显式 Unknown。
- Phi Input 与 CFG 前驱匹配。
- Dominance 约束满足。
- 类型约束一致。
- 循环 Phi 关系合法。
- Value Origin 可追踪。
- Unresolved Value 显式标记。

## 18.5 Verification Result

```text
IR Verification Result
├── Valid
├── ValidWithWarnings
├── Invalid
├── Incomplete
└── Unsupported
```

Verification 失败不应直接导致整个反编译任务终止。Application 层根据失败范围、恢复能力及质量策略决定是否继续。

---

# 19. IR Optimization Policy

## 19.1 优化定位

IR Optimization 用于改善分析质量及源码恢复质量，不以运行性能为主要目标。

## 19.2 初期允许的优化

- Constant Folding。
- Constant Propagation。
- Dead Value Detection。
- Redundant Operation Detection。
- Value Simplification。
- Type Refinement。
- Local Expression Simplification。
- Copy Propagation。
- Basic Block Simplification。

## 19.3 优化约束

优化必须：

- 保持程序语义。
- 保持异常行为语义。
- 保持副作用语义。
- 保留来源追踪。
- 支持验证。
- 具备失败回退能力。
- 避免破坏源码恢复信息。

## 19.4 不应过早实施

- 复杂全局优化。
- 以性能为目标的优化。
- 跨方法激进内联。
- 大范围结构重写。
- 丢弃字节码关联的不可逆优化。
- 将所有表达式统一转化为复杂树结构。

---

# 20. IR 与分析引擎契约

## 20.1 CFG Engine

CFG Engine 使用 L1 IR。

负责：

- Basic Block 关系。
- Predecessor / Successor。
- Dominator。
- Post-Dominator。
- Loop Detection。
- Edge Analysis。
- Reachability。
- Exceptional Control Flow。

IR 提供基础 Block 与控制流信息，CFG Engine 提供完整控制流分析能力。

## 20.2 DFG Engine

DFG Engine 使用 L0/L1/L2 IR。

负责：

- Value Definition。
- Use-Def。
- Def-Use。
- Data Dependency。
- Value Flow。
- Phi Dependency。
- Data Flow Graph。
- Dependency Analysis。

## 20.3 Type Inference Engine

使用：

- IR Type。
- Value。
- Operation。
- Phi。
- Type Constraints。
- CFG。
- DFG。

负责建立类型约束、类型传播、类型合并及推断结果。

## 20.4 Java Semantic Recovery Engine

使用 L0、L1、L2 IR，并在必要时产生 L3 Semantic Recovery IR。

负责恢复：

- Variables。
- Expressions。
- Conditions。
- Loops。
- Switch。
- Method Invocation。
- Object Creation。
- Exception Structures。
- High-Level Statements。

## 20.5 Java AST Engine

Java AST 不直接将 SSA IR 作为最终输出。

需要通过 Semantic Recovery IR 完成：

- SSA Value 到 Variable 的映射。
- Phi 到赋值或表达式结构的转换。
- Block 到 Java Statement 的转换。
- 控制流结构化。
- Java 语法约束处理。

---

# 21. IR 数据模型与 Rust 类型设计原则

## 21.1 核心类型原则

Rust 实现应优先使用：

- Strongly Typed ID。
- Enum。
- Struct。
- Arena 或索引式存储。
- 显式引用关系。
- 不可变分析快照。
- 可验证的变更接口。

避免依赖：

- 字符串作为主要 Operation 类型。
- 字符串作为 Value ID。
- 任意 JSON 结构作为 IR 核心。
- 递归嵌套表达所有操作。
- 大量动态 Any 类型。
- 无约束的共享可变状态。

## 21.2 ID 类型

```rust
struct FunctionId(u32);
struct BlockId(u32);
struct ValueId(u32);
struct OperationId(u32);
struct EdgeId(u32);
```

不同 ID 不得混用。

## 21.3 IR Operation

```rust
enum IrOperationKind {
    Constant,
    Arithmetic,
    Comparison,
    Conversion,
    LocalLoad,
    LocalStore,
    FieldLoad,
    FieldStore,
    Invocation,
    Allocation,
    ArrayOperation,
    TypeOperation,
    MonitorOperation,
    Phi,
    Unknown,
}
```

此代码仅用于表达架构方向，实际 Operation 应继续细化为具备输入、输出、类型、效果与来源信息的结构化模型。

## 21.4 Storage

IR Storage 可采用：

- Function Arena。
- Block Arena。
- Value Arena。
- Operation Arena。
- Index-based References。

优先采用稳定索引及集中存储，避免大型 IR 中复杂的对象所有权、递归引用及多层 Arc/Rc 引用。

---

# 22. IR 生命周期与版本

## 22.1 IR Lifecycle

```mermaid
stateDiagram-v2
    [*] --> Constructing
    Constructing --> Built
    Built --> Verified
    Verified --> Transforming
    Transforming --> Verified
    Verified --> Analyzing
    Analyzing --> RecoveryReady
    Built --> Incomplete
    Verified --> Incomplete
    Incomplete --> RecoveryReady
    RecoveryReady --> [*]
```

## 22.2 IR Version

IR 必须支持版本标识，用于：

- IR Schema 变更。
- Analysis Cache。
- Transform Compatibility。
- Serialization。
- Debugging。
- Reproducibility。

## 22.3 IR Snapshot

分析过程中应支持 IR Snapshot 或等价的稳定状态引用。

Snapshot 用于：

- 分析任务隔离。
- Transform 回滚。
- Analysis Cache。
- Debugging。
- 对比不同 IR 状态。

Snapshot 不要求每次都复制完整 IR，可采用版本化、增量或共享不可变数据结构。

---

# 23. 错误处理与恢复

## 23.1 错误分类

| 错误 | 处理 |
|---|---|
| Semantic Mapping Missing | Unknown Operation |
| Invalid Value Reference | Diagnostic |
| Missing Block Target | Unresolved Edge |
| Invalid Phi | Phi Diagnostic |
| Type Conflict | Conflict Type |
| Origin Missing | Unmapped Origin |
| Transform Failure | Pass Failure |
| Verification Failure | Invalid IR |
| Unsupported Opcode | Explicit Unsupported Operation |

## 23.2 Recovery 原则

- 尽可能保留有效 IR。
- 局部错误不应扩大为全局失败。
- 错误必须结构化。
- Unknown 必须保留。
- 不允许静默丢弃 Operation。
- 不允许用虚构语义填充缺失信息。
- 允许生成 Incomplete IR。
- 允许后续分析在局部降级状态下继续。

---

# 24. 性能与资源管理

## 24.1 性能目标

IR 必须适用于大型 Java Class、复杂方法以及较大的 Jar 分析场景。

## 24.2 资源约束

- IR Memory Budget。
- Value 数量限制。
- Operation 数量限制。
- Basic Block 数量限制。
- SSA 构建限制。
- Transform Pass 时间限制。
- Recursion 限制。
- Snapshot 内存限制。

## 24.3 性能原则

- 避免频繁深拷贝。
- 优先使用索引引用。
- 避免重复解析 Descriptor。
- 避免重复生成 Semantic Context。
- 支持按 Method 构建 IR。
- 支持按需构建 SSA。
- 支持分析缓存。
- 支持局部失效。
- 保持跨方法分析按需执行。

---

# 25. 测试架构

## 25.1 IR Unit Tests

| 测试模块 | 测试目标 |
|---|---|
| IR Module | 模块结构 |
| IR Function | 方法结构 |
| Basic Block | Block 约束 |
| Operation | Operation 结构 |
| Value | Value Identity |
| Terminator | 控制出口 |
| Origin | 来源映射 |
| Type | 类型状态 |

## 25.2 Construction Tests

验证：

- Bytecode 到 L0 IR。
- L0 到 L1。
- L1 到 L2 SSA。
- Opcode 覆盖率。
- Semantic Mapping 完整性。
- Exception Mapping。
- Source Origin Mapping。

## 25.3 SSA Tests

- 单一定义。
- Def-Use。
- Phi。
- Branch Merge。
- Loop Phi。
- Dominance。
- Type Merge。
- Unreachable Block。
- Exception Edge。

## 25.4 Verification Tests

构造非法 IR，验证：

- Invalid Value。
- Missing Def。
- Invalid Terminator。
- Invalid Target。
- Invalid Phi。
- Invalid Type。
- Invalid Origin。
- Invalid CFG。

---

# 26. IR 架构决策记录

| ADR | 决策 | 状态 |
|---|---|---|
| IR-ADR-001 | 采用多层 IR | Accepted |
| IR-ADR-002 | IR 不等同于 Bytecode | Accepted |
| IR-ADR-003 | L0 保留字节码语义关联 | Accepted |
| IR-ADR-004 | L1 以 Basic Block 为核心 | Accepted |
| IR-ADR-005 | SSA 作为分析表示 | Accepted |
| IR-ADR-006 | 不强制所有 IR 进入 SSA | Accepted |
| IR-ADR-007 | Phi 作为结构性 IR 节点 | Accepted |
| IR-ADR-008 | Value 独立于 Java Variable | Accepted |
| IR-ADR-009 | Operation-based IR 为主 | Accepted |
| IR-ADR-010 | Expression Tree 按需构建 | Accepted |
| IR-ADR-011 | Terminator 独立于普通 Instruction | Accepted |
| IR-ADR-012 | Side Effect 显式建模 | Accepted |
| IR-ADR-013 | Source Origin 必须可追踪 | Accepted |
| IR-ADR-014 | IR Transform 必须具备验证契约 | Accepted |
| IR-ADR-015 | Unknown 与 Unsupported 显式表达 | Accepted |
| IR-ADR-016 | IR 支持局部恢复及不完整状态 | Accepted |

---

# 27. 验收标准

- [x] IR 定位明确。
- [x] IR 设计目标明确。
- [x] IR 非目标明确。
- [x] IR 与 Bytecode 的关系明确。
- [x] IR 与 JVM Semantic Model 的关系明确。
- [x] 多层 IR 架构明确。
- [x] L0 Bytecode-Aligned IR 明确。
- [x] L1 Control Flow IR 明确。
- [x] L2 SSA IR 明确。
- [x] SSA 采用策略明确。
- [x] Phi Node 模型明确。
- [x] Value Model 明确。
- [x] Operation Model 明确。
- [x] Terminator Model 明确。
- [x] IR Type Model 明确。
- [x] Side Effect Model 明确。
- [x] Source Origin 明确。
- [x] IR Construction Pipeline 明确。
- [x] IR Transform Framework 明确。
- [x] IR Verification 明确。
- [x] IR Optimization Policy 明确。
- [x] CFG、DFG、Type Inference 契约明确。
- [x] Rust 实现原则明确。
- [x] 生命周期、版本及 Snapshot 明确。
- [x] 错误处理及恢复明确。
- [x] 性能及资源约束明确。
- [x] 测试架构明确。

---

# 28. 后续规范

下一规范：

**JRX-CORE-006《控制流分析架构规范》**

重点设计：

1. CFG 分析引擎定位。
2. Basic Block 识别与组织。
3. Control Flow Graph。
4. Edge 体系。
5. Predecessor / Successor。
6. Reachability Analysis。
7. Dominator / Post-Dominator。
8. Loop Detection。
9. Natural Loop。
10. Irreducible CFG。
11. Exception Control Flow。
12. Control Flow Simplification。
13. CFG 与 IR 的契约。
14. CFG 与 Java 结构恢复的关联。

