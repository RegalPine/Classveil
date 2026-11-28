# JRX-M3-006：Method IR 与指令提升规范

- **规范编号**：JRX-M3-006
- **规范名称**：Method IR 与指令提升规范
- **所属系列**：JRX-M3 — IR & Analysis
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：
  - JRX-M1-007《Code 与字节码读取规范》
  - JRX-M2-002《JVM Instruction Semantic Model 规范》
  - JRX-M2-003《Operand Stack Model 规范》
  - JRX-M2-004《Local Variable Frame Model 规范》
  - JRX-M2-006《Instruction Stack Effect 规范》
  - JRX-M2-007《JVM Frame State 与 Method Context 规范》
  - JRX-M2-009《JVM Semantic Validation 规范》
  - JRX-M3-002《Control Flow Graph 与 Basic Block 模型规范》
  - JRX-M3-003《CFG 构建与异常控制流规范》
  - JRX-M3-004《Dominance 与 Post-Dominance 分析规范》
  - JRX-M3-005《Loop Analysis 与自然循环规范》
- **后续规范**：
  - JRX-M3-007《SSA 与 Phi Node 规范》
  - JRX-M3-008《Def-Use 与 Use-Def Chain 规范》
  - JRX-M3-009《Data Flow Analysis Framework 规范》
  - JRX-M4 Java Semantic Recovery 系列

---

## 1. 目的

本规范定义 Classveil 的 Method Intermediate Representation（Method IR），以及从 JVM Stack-based Bytecode 到 Stackless IR 的指令提升过程。

主要目标：

1. 建立统一的 Method IR 数据模型。
2. 将 JVM Operand Stack 操作转换为显式 IR Value。
3. 将 JVM Local Variable 操作转换为显式变量读写。
4. 建立 IR Basic Block 和 Terminator 模型。
5. 表达算术、比较、类型转换、对象、字段、数组和方法调用等操作。
6. 保留控制流与异常控制流。
7. 保留字节码来源映射。
8. 为 SSA、Def-Use 和 Data Flow Analysis 提供统一输入。
9. 明确部分提升、不支持指令和语义不确定性的表达方式。

本规范不负责：

- SSA 构建。
- Phi Node 插入。
- 完整 Def-Use Chain。
- Java 变量名恢复。
- Java 表达式树恢复。
- Java `if`、`while`、`for` 等源码结构恢复。
- IR 优化。
- 目标程序执行。

## 2. 设计原则

### 2.1 Stackless IR

JVM 使用 Operand Stack 传递操作数，而 Method IR 使用显式 Value 引用表示数据依赖。

例如：

```java
int result = a + b;
```

JVM 字节码可能使用：

```text
iload_1
iload_2
iadd
istore_3
```

提升后的 IR：

```text
%v1 = local_read(slot=1)
%v2 = local_read(slot=2)
%v3 = iadd(%v1, %v2)
local_write(slot=3, value=%v3)
```

IR 不再依赖隐式 Operand Stack。

### 2.2 IR 与 JVM 语义分离

Method IR 是面向分析的中间表示，不是 JVM 字节码的另一种文本格式。

必须区分：

- JVM Opcode。
- JVM Instruction Semantic。
- IR Operation。
- IR Value。
- IR Terminator。

不能将 Opcode 名称直接作为 IR Operation 的完整语义。

### 2.3 复用 M2 语义

提升过程必须使用：

- Instruction Semantic Model。
- StackEffect。
- FrameState。
- VerificationType。
- MethodContext。
- SemanticValidationResult。

不得在 M3 重新实现一套互不兼容的 JVM 栈语义或类型系统。

### 2.4 保留来源映射

每个 IR Operation 必须能够追溯到对应的原始字节码指令。

一个 JVM 指令可以产生多个 IR Operation。

多个 JVM 指令也可以在特定情况下形成一个复合 IR Operation，但 V1 默认采用一条 JVM 指令对应一个或多个基础 IR Operation，不进行跨指令语义合并。

### 2.5 不猜测未知语义

当输入指令无法可靠提升时，必须显式标记：

- Unsupported。
- Partial。
- Unknown。
- Invalid。

不得生成看似正常但语义错误的 IR。

---

## 3. Method IR 总体架构

```mermaid
flowchart TD
    A["M1 Class Model"] --> B["M1 MethodCode"]
    C["M2 Semantic Context"] --> D["Frame & StackEffect"]
    E["M3 CFG"] --> F["CFG Basic Blocks"]
    B --> G["Bytecode Instruction Stream"]
    D --> H["Instruction Lifting"]
    F --> H
    G --> H
    H --> I["Method IR"]
    I --> J["IR Validation"]
    J --> K["Validated Method IR"]
    K --> L["SSA Construction"]
    K --> M["Def-Use Analysis"]
    K --> N["Data Flow Analysis"]
```

### 3.1 主要组件

| 组件 | 职责 |
|---|---|
| Bytecode Instruction Adapter | 提供 M1 指令输入 |
| Semantic Context Adapter | 提供 M2 指令语义 |
| CFG Adapter | 提供 M3 CFG |
| Frame State Resolver | 获取指令前后 Frame |
| Stack Value Resolver | 将 JVM 栈位置映射为 IR Value |
| Local Variable Resolver | 将局部变量读写转换为 IR Operation |
| Instruction Lifter | 指令提升 |
| Terminator Lifter | 控制流终结指令提升 |
| Exception IR Builder | 异常控制流关联 |
| Source Mapping Builder | 构建来源映射 |
| IR Validator | 验证 IR 完整性 |

---

## 4. Method IR 基础模型

### 4.1 MethodIR

```rust
pub struct MethodIR {
    pub method_id: MethodId,
    pub graph_id: GraphId,
    pub ir_version: IrVersion,
    pub blocks: Vec<IrBasicBlock>,
    pub entry: IrBlockId,
    pub exits: Vec<IrBlockId>,
    pub values: Vec<IrValue>,
    pub operations: Vec<IrOperation>,
    pub source_map: IrSourceMap,
    pub exception_regions: Vec<IrExceptionRegion>,
    pub status: IrBuildStatus,
}
```

说明：

- `method_id` 标识所属方法。
- `graph_id` 对应输入 CFG。
- `ir_version` 标识 IR 模型版本。
- `blocks` 为 IR 基本块集合。
- `entry` 为 IR 入口块。
- `exits` 为 IR 出口块集合。
- `values` 为显式数据值。
- `operations` 为 IR 操作。
- `source_map` 为字节码来源映射。
- `exception_regions` 为异常区域信息。
- `status` 为 IR 构建状态。

### 4.2 IrVersion

```rust
pub struct IrVersion {
    pub major: u16,
    pub minor: u16,
}
```

IR 模型发生不兼容变更时必须提升 Major Version。

### 4.3 ID 类型

```rust
pub struct IrBlockId(pub u32);
pub struct IrValueId(pub u32);
pub struct IrOperationId(pub u32);
pub struct IrInstructionId(pub u32);
pub struct IrExceptionRegionId(pub u32);
```

ID 在单个 MethodIR 内唯一。

不得将 BasicBlockId、IrBlockId、BytecodeOffset 混用。

---

## 5. IR Basic Block

### 5.1 定义

IR Basic Block 与 CFG Basic Block 一一对应。

V1 不允许通过 IR Lifting 自动拆分或合并 CFG Basic Block。

这样可以保持：

- CFG 与 IR 的节点对应。
- Dominance Result 可复用。
- Loop Analysis 可复用。
- Source Mapping 可追踪。

### 5.2 数据结构

```rust
pub struct IrBasicBlock {
    pub id: IrBlockId,
    pub source_block: BasicBlockId,
    pub operations: Vec<IrOperationId>,
    pub terminator: IrTerminator,
    pub predecessors: Vec<IrBlockId>,
    pub successors: Vec<IrBlockId>,
}
```

### 5.3 块内顺序

同一块内：

1. Operation 必须保持字节码指令的执行顺序。
2. 同一字节码指令生成的多个 Operation 必须保持定义顺序。
3. Terminator 必须位于所有普通 Operation 之后。
4. 不允许 Terminator 后继续存在普通 Operation。

### 5.4 空基本块

允许存在不包含普通 Operation 的 IR Basic Block。

例如：

- 仅包含 goto 的块。
- 仅包含 return 的块。
- 仅包含控制流转移的块。

空块不能因此被删除。

---

## 6. IR Value

### 6.1 定义

IR Value 表示一个显式数据值。

每个 Value 具有：

- 唯一 ID。
- 静态类型信息。
- 定义来源。
- 来源字节码位置。
- 可选的常量信息。

### 6.2 数据模型

```rust
pub struct IrValue {
    pub id: IrValueId,
    pub value_type: IrValueType,
    pub definition: IrValueDefinition,
    pub source: Option<BytecodeSource>,
}
```

### 6.3 Value Type

```rust
pub enum IrValueType {
    Int,
    Long,
    Float,
    Double,
    Reference(ReferenceType),
    ReturnAddress,
    Null,
    Unknown,
    Top,
}
```

注意：

1. Int 对应 JVM int 运算语义，不代表所有 Java 原始类型都可以直接恢复为 int。
2. Byte、Short、Char、Boolean 在 JVM 操作数栈中通常以 int 参与运算。
3. Long 和 Double 在 IR 中均为一个 Value，不再表达双 Slot 存储形式。
4. Reference 类型应复用 M2 Verification Type System 的引用语义。
5. Top 只允许在需要表达未定义或不可用状态时作为状态标记，不允许被当作普通可计算操作数。
6. Unknown 不表示 Object。
7. ReturnAddress 只用于显式支持旧式子程序语义的兼容场景。

### 6.4 ReferenceType

```rust
pub enum ReferenceType {
    Object {
        internal_name: Option<String>,
    },
    Array {
        component_type: Option<Box<IrValueType>>,
    },
    Null,
    Unknown,
}
```

ReferenceType 不得替代 M2 VerificationType。

M3 IR 类型用于分析，M2 VerificationType 仍是 JVM 验证语义的权威来源。

### 6.5 Value Definition

```rust
pub enum IrValueDefinition {
    OperationResult {
        operation_id: IrOperationId,
    },
    Parameter {
        parameter_index: u16,
    },
    ExceptionValue {
        handler_block: IrBlockId,
    },
    Undefined {
        reason: UndefinedValueReason,
    },
}
```

V1 不直接将 Local Slot 作为 Value Definition。

局部变量读取通过 LocalRead Operation 产生新的显式 Value。

SSA 阶段再建立版本化变量定义和 Phi Node。

---

## 7. IR Operation

### 7.1 Operation 基本结构

```rust
pub struct IrOperation {
    pub id: IrOperationId,
    pub kind: IrOperationKind,
    pub operands: Vec<IrOperand>,
    pub result: Option<IrValueId>,
    pub source: Vec<BytecodeSource>,
    pub effects: IrEffect,
}
```

### 7.2 IrOperand

```rust
pub enum IrOperand {
    Value(IrValueId),
    Constant(IrConstant),
    LocalSlot(u16),
    MethodReference(MethodReference),
    FieldReference(FieldReference),
    TypeReference(TypeReference),
    BranchTarget(IrBlockId),
    SwitchCase(i32, IrBlockId),
    ExceptionRegion(IrExceptionRegionId),
}
```

### 7.3 Operation 分类

```rust
pub enum IrOperationKind {
    Constant,
    LocalRead,
    LocalWrite,
    ArrayRead,
    ArrayWrite,
    StackValue,
    Arithmetic,
    Bitwise,
    Shift,
    Compare,
    Convert,
    TypeCheck,
    ObjectAllocate,
    ObjectInitialize,
    FieldRead,
    FieldWrite,
    Invoke,
    Monitor,
    ThrowValue,
    LegacySubroutine,
    Unknown,
}
```

### 7.4 常量

```rust
pub enum IrConstant {
    Int(i32),
    Long(i64),
    FloatBits(u32),
    DoubleBits(u64),
    StringConstant {
        constant_pool_index: u16,
    },
    Null,
    ClassLiteral {
        class_reference: TypeReference,
    },
}
```

Float 和 Double 建议保留原始位模式，避免 NaN、负零等值在表示转换中丢失信息。

动态常量和复杂 Constant Pool 引用必须通过明确的解析状态表示，不得在 IR 构建过程中执行 Bootstrap Method。

### 7.5 算术操作

```rust
pub enum ArithmeticOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Negate,
}
```

### 7.6 位运算

```rust
pub enum BitwiseOperator {
    And,
    Or,
    Xor,
    ShiftLeft,
    ShiftRight,
    UnsignedShiftRight,
}
```

### 7.7 比较操作

```rust
pub enum CompareOperator {
    IntEqual,
    IntNotEqual,
    IntLessThan,
    IntGreaterThan,
    IntLessOrEqual,
    IntGreaterOrEqual,
    LongCompare,
    FloatCompare,
    DoubleCompare,
    ReferenceEqual,
    ReferenceNotEqual,
}
```

### 7.8 转换操作

```rust
pub enum ConversionOperator {
    IntToLong,
    IntToFloat,
    IntToDouble,
    LongToInt,
    LongToFloat,
    LongToDouble,
    FloatToInt,
    FloatToLong,
    FloatToDouble,
    DoubleToInt,
    DoubleToLong,
    DoubleToFloat,
    IntToByte,
    IntToChar,
    IntToShort,
}
```

### 7.9 类型操作

```rust
pub enum TypeCheckOperator {
    InstanceOf,
    CheckCast,
}
```

### 7.10 方法调用

```rust
pub struct InvokeInfo {
    pub kind: InvokeKind,
    pub method: MethodReference,
    pub arguments: Vec<IrValueId>,
    pub receiver: Option<IrValueId>,
    pub result_type: Option<IrValueType>,
}
```

```rust
pub enum InvokeKind {
    Static,
    Virtual,
    Interface,
    Special,
    Dynamic,
}
```

约束：

- 参数数量和类型由 Method Descriptor 决定。
- 实例调用必须显式保留 Receiver。
- 返回值由调用 Descriptor 决定。
- void 调用不产生结果 Value。
- invokedynamic 保留 CallSite 相关信息。
- 不执行 Bootstrap Method。
- 不调用目标方法。
- 不依赖外部 JVM。

### 7.11 字段操作

```rust
pub struct FieldReference {
    pub owner: String,
    pub name: String,
    pub descriptor: String,
}
```

字段读写必须保留：

- 静态或实例属性。
- Owner。
- Field Name。
- Field Descriptor。
- Receiver（实例字段）。
- 读取或写入的 Value。

### 7.12 数组操作

数组读写必须保留：

- Array Reference。
- Index Value。
- Element Value。
- Element Type。
- 访问类型。

不能将所有数组操作简化成普通字段操作。

---

## 8. Local Variable IR

### 8.1 LocalRead

```rust
pub struct LocalReadInfo {
    pub slot: u16,
    pub value_type: IrValueType,
}
```

LocalRead 从指定 JVM Local Slot 产生一个显式 IR Value。

### 8.2 LocalWrite

```rust
pub struct LocalWriteInfo {
    pub slot: u16,
    pub value: IrValueId,
    pub value_type: IrValueType,
}
```

LocalWrite 将 Value 写入指定 JVM Local Slot。

### 8.3 双 Slot 变量

Long 和 Double 在 JVM Local Variable Frame 中占用两个 Slot，但在 IR 中仍为一个 Value。

例如：

```text
lload_1
lstore_3
```

提升后：

```text
%v1 = local_read(slot=1, type=Long)
local_write(slot=3, value=%v1, type=Long)
```

不得在 IR 中错误生成两个 Long Value。

### 8.4 Local Variable Slot 与 Java Variable

Local Slot 不等同于 Java 源码变量。

一个 Slot 可能在不同时间保存不同变量。

多个 Slot 也可能对应同一个源码变量在不同生命周期内的存储形式。

因此：

- M3 只保留 Slot 读写语义。
- 不恢复源码变量名。
- 不建立最终 Java Variable Identity。
- 源码变量恢复由 M4 结合 LVT、数据流和 SSA 处理。

---

## 9. IR Terminator

### 9.1 定义

每个 IR Basic Block 必须且只能具有一个 Terminator。

### 9.2 数据结构

```rust
pub enum IrTerminator {
    FallThrough {
        target: IrBlockId,
    },
    Branch {
        condition: IrValueId,
        true_target: IrBlockId,
        false_target: IrBlockId,
    },
    Jump {
        target: IrBlockId,
    },
    Switch {
        selector: IrValueId,
        cases: Vec<IrSwitchCase>,
        default_target: IrBlockId,
    },
    Return {
        value: Option<IrValueId>,
    },
    Throw {
        exception: IrValueId,
    },
    Unreachable,
    Unsupported {
        reason: String,
    },
}
```

### 9.3 条件分支

条件分支必须将 JVM Branch 指令转换为显式 Condition Value。

例如：

```text
iload_1
ifeq L1
```

提升：

```text
%v1 = local_read(slot=1)
%v2 = compare(%v1, 0, Equal)
branch %v2, true=L1, false=Next
```

条件的 True/False 语义必须与 JVM Opcode 的跳转条件一致。

### 9.4 Switch

Switch 必须保留：

- Selector。
- 每个 Case Key。
- 每个 Case Target。
- Default Target。

不得将 Switch 简化为无条件跳转。

### 9.5 Return

Return 必须保留返回 Value。

void return 不产生 Value。

### 9.6 Throw

`athrow` 必须转换为 Throw Terminator，并保留异常对象 Value。

异常 Handler 转移由 Exception IR 关联模型表示，不得把 Throw 简单转换成普通 Jump。

---

## 10. Exception-aware IR

### 10.1 设计目标

JVM 异常控制流可能发生在普通 Operation 执行期间。

因此，不能只在 BasicBlock Terminator 中表达异常控制流。

Method IR 必须保留异常操作点及其关联 Handler 信息。

### 10.2 Exception Region

```rust
pub struct IrExceptionRegion {
    pub id: IrExceptionRegionId,
    pub source_exception_table_index: u16,
    pub protected_blocks: Vec<IrBlockId>,
    pub start_offset: u32,
    pub end_offset: u32,
    pub handler: IrBlockId,
    pub catch_type: Option<TypeReference>,
    pub table_order: u16,
}
```

### 10.3 Exception Site

```rust
pub struct IrExceptionSite {
    pub operation_id: IrOperationId,
    pub source_offset: u32,
    pub exception_regions: Vec<IrExceptionRegionId>,
    pub exception_semantics: ExceptionSemantics,
}
```

```rust
pub enum ExceptionSemantics {
    ExplicitThrow,
    PotentiallyThrowing,
    ConservativeProtectedRegion,
    Unknown,
}
```

### 10.4 关联关系

每个可能抛出异常的 Operation 必须能够关联到其来源异常区域。

异常处理顺序必须保留 ExceptionTable 原始顺序。

不能仅凭异常区域覆盖就断言 Operation 必然抛出异常。

### 10.5 Handler Entry

Handler Entry 需要接收异常 Value。

```rust
pub struct IrExceptionEntry {
    pub handler_block: IrBlockId,
    pub exception_value: IrValueId,
    pub source_regions: Vec<IrExceptionRegionId>,
}
```

异常 Value 不能通过普通 LocalRead 获得。

其类型和局部变量状态必须复用 M2 Frame State 与 Handler Frame 语义。

### 10.6 异常边与异常 Operation

必须区分：

- Exception Region：受保护范围。
- Exception Site：可能产生异常的具体 Operation。
- Exceptional Edge：CFG 中从源块到 Handler 的异常控制流关系。
- Exception Value：Handler 接收到的异常引用。

四者不能合并为一个简单 Exception Operation。

### 10.7 异常状态来源

异常 Handler 的 Local Variables 状态应取异常边对应的输入 Frame，而非正常路径执行完毕后的 Frame。

本规范只保留该语义关联，不在 IR Lifting 中重复执行 M2 Frame Merge。

---

## 11. Bytecode 到 IR 的提升

### 11.1 输入

Instruction Lifter 至少需要：

- MethodCode。
- Instruction Stream。
- Constant Pool。
- CFG。
- M2 Semantic Context。
- StackEffect。
- FrameState。
- SemanticValidationResult。

### 11.2 提升流程

```mermaid
flowchart TD
    A["Load Method Inputs"] --> B["Validate CFG & Semantic Context"]
    B --> C["Create IR Basic Blocks"]
    C --> D["Resolve Block Entry Frame"]
    D --> E["Create Initial Value State"]
    E --> F["Traverse Bytecode Instructions"]
    F --> G["Resolve Instruction Semantic"]
    G --> H["Resolve Stack Effect"]
    H --> I["Read Stack & Local Values"]
    I --> J["Generate IR Operations"]
    J --> K["Update Abstract IR State"]
    K --> L{"Terminator?"}
    L -->|"No"| F
    L -->|"Yes"| M["Build IR Terminator"]
    M --> N["Build Exception Associations"]
    N --> O["Build Source Map"]
    O --> P["Validate Method IR"]
    P --> Q["Publish IR Result"]
```

### 11.3 指令提升的基本步骤

对每条字节码指令：

1. 读取 Opcode 和 Operand。
2. 读取 M2 Instruction Semantic。
3. 获取 ResolvedStackEffect。
4. 获取指令前 FrameState。
5. 根据 StackEffect 确定输入 Value。
6. 根据指令语义生成一个或多个 IR Operation。
7. 创建结果 Value。
8. 更新抽象 IR Operand Stack。
9. 更新 Local Slot 到 Value 的映射。
10. 保留来源映射。
11. 处理异常语义。
12. 验证指令提升后的状态。

### 11.4 IR Abstract State

```rust
pub struct IrAbstractState {
    pub operand_stack: Vec<IrValueId>,
    pub locals: Vec<IrLocalState>,
}
```

```rust
pub enum IrLocalState {
    Value(IrValueId),
    Uninitialized,
    Top,
    Unknown,
}
```

该状态只用于 Lifting 阶段追踪 Value 映射，不替代 M2 FrameState。

### 11.5 栈状态转换

对于一条指令：

\[
S_{before}\xrightarrow{Instruction}S_{after}
\]

必须满足：

- 输入 Value 数量符合 ResolvedStackEffect。
- 输入 Value 类型满足指令契约。
- 输出 Value 数量符合 StackEffect。
- 输出 Value 顺序与 JVM 栈语义一致。
- Long/Double 作为一个 IR Value。
- 所有 Value 引用有效。

### 11.6 Dup 系列

dup、dup_x1、dup_x2、dup2、dup2_x1、dup2_x2、swap 等指令必须按照 M2 已验证的合法栈排列更新 IR Value Stack。

例如：

```text
stack = [a, b]
dup
stack = [a, b, b]
```

该操作不需要生成新的计算 Value。

如果需要追踪原始指令执行，可生成无结果的 StackValue Operation，但不得伪造新的计算定义。

### 11.7 Local Variable 指令

load 指令：

1. 从 Local Slot 状态读取 Value。
2. 如果不存在可靠 Value，必须产生 Unknown 或 Undefined 状态。
3. 生成 LocalRead Operation。
4. 将结果 Value 压入 IR Value Stack。

store 指令：

1. 从 IR Value Stack 取出 Value。
2. 生成 LocalWrite Operation。
3. 更新 Slot 到 Value 的映射。

iinc：

1. 读取指定 Local Slot 的当前 Value。
2. 生成常量增量。
3. 生成加法 Operation。
4. 生成 LocalWrite Operation。

不得将 iinc 简化为没有来源记录的变量修改。

---

## 12. 基本指令提升映射

### 12.1 常量指令

| JVM 指令 | IR |
|---|---|
| aconst_null | Constant(Null) |
| iconst_* | Constant(Int) |
| lconst_* | Constant(Long) |
| fconst_* | Constant(FloatBits) |
| dconst_* | Constant(DoubleBits) |
| bipush | Constant(Int) |
| sipush | Constant(Int) |
| ldc | 根据常量类型创建 Constant |

### 12.2 局部变量指令

| JVM 指令类别 | IR |
|---|---|
| iload / lload | LocalRead |
| fload / dload | LocalRead |
| aload | LocalRead |
| istore / lstore | LocalWrite |
| fstore / dstore | LocalWrite |
| astore | LocalWrite |
| iinc | LocalRead + Constant + Arithmetic + LocalWrite |

### 12.3 算术指令

| JVM 指令类别 | IR |
|---|---|
| iadd/ladd/fadd/dadd | Arithmetic(Add) |
| isub/lsub/fsub/dsub | Arithmetic(Subtract) |
| imul/lmul/fmul/dmul | Arithmetic(Multiply) |
| idiv/ldiv/fdiv/ddiv | Arithmetic(Divide) |
| irem/lrem/frem/drem | Arithmetic(Remainder) |
| ineg/lneg/fneg/dneg | Arithmetic(Negate) |

必须保留操作数类型。

不能将整数除法和浮点除法合并为同一无类型 Operation。

### 12.4 位运算

| JVM 指令类别 | IR |
|---|---|
| iand/land | Bitwise(And) |
| ior/lor | Bitwise(Or) |
| ixor/lxor | Bitwise(Xor) |
| ishl/lshl | Bitwise(ShiftLeft) |
| ishr/lshr | Bitwise(ShiftRight) |
| iushr/lushr | Bitwise(UnsignedShiftRight) |

### 12.5 比较指令

包括：

- lcmp。
- fcmpl。
- fcmpg。
- dcmpl。
- dcmpg。
- ifeq。
- ifne。
- iflt。
- ifge。
- ifgt。
- ifle。
- if_icmp*。
- if_acmp*。
- ifnull。
- ifnonnull。

比较指令必须保留 NaN 处理差异。

不能将 fcmpl 和 fcmpg 直接转换成语义相同的普通浮点比较。

### 12.6 数组指令

包括：

- newarray。
- anewarray。
- multianewarray。
- arraylength。
- iaload 等各类型加载指令。
- iastore 等各类型存储指令。

必须保留数组引用、索引和元素类型。

### 12.7 对象与类型指令

包括：

- new。
- checkcast。
- instanceof。
- athrow。
- monitorenter。
- monitorexit。

`new` 产生的对象引用必须保留 Uninitialized 语义，直到构造方法初始化过程完成。

### 12.8 字段指令

包括：

- getstatic。
- putstatic。
- getfield。
- putfield。

字段 Descriptor 必须参与类型解析。

### 12.9 方法调用指令

包括：

- invokevirtual。
- invokespecial。
- invokestatic。
- invokeinterface。
- invokedynamic。

必须使用 Method Descriptor 确定参数和返回值。

invokespecial 构造方法调用需要结合 M2 Uninitialized Reference 语义更新 Value 状态。

invokedynamic 不执行 Bootstrap Method。

### 12.10 控制流指令

包括：

- goto。
- goto_w。
- if*。
- tableswitch。
- lookupswitch。
- 各类 return。
- athrow。

必须提升为 Terminator 或对应的控制流关联模型。

### 12.11 Legacy Subroutine

对于 jsr、jsr_w、ret：

- 不得按普通 Jump 处理。
- 必须保留 LegacySubroutine 语义。
- V1 默认 Unsupported 或 PreserveUnsupported。
- 不得静默生成错误的 Stackless IR。

具体支持策略复用 JRX-M3-003。

---

## 13. StackMapTable 与 IR Value 的关系

StackMapTable 描述 JVM 验证 Frame，不描述源码变量和 SSA Value。

因此：

1. StackMapTable 不直接生成 IR Value。
2. StackMapTable 用于验证 IR Lifting 前后的类型和 Frame 一致性。
3. Handler Entry 的异常 Value 必须符合 Handler Frame。
4. Long/Double 的 JVM 双 Slot 语义不能映射为两个 IR Value。
5. Uninitialized Reference 必须保留其初始化阶段信息。
6. StackMapTable 的 Frame 合并不能替代 SSA Phi Node。

M3-007 必须独立完成 SSA Value 合并。

---

## 14. Source Mapping

### 14.1 设计目标

Method IR 必须具备从 IR 回溯到 JVM 字节码的能力。

### 14.2 BytecodeSource

```rust
pub struct BytecodeSource {
    pub method_id: MethodId,
    pub instruction_id: IrInstructionId,
    pub bytecode_offset: u32,
    pub opcode: u8,
}
```

### 14.3 IrSourceMap

```rust
pub struct IrSourceMap {
    pub operation_sources: Vec<OperationSourceMapping>,
    pub value_sources: Vec<ValueSourceMapping>,
    pub terminator_sources: Vec<TerminatorSourceMapping>,
}
```

### 14.4 一对多关系

一个字节码指令可以产生多个 IR Operation。

例如 iinc：

```text
iinc 1, 2
```

可能提升为：

```text
%v1 = local_read(slot=1)
%v2 = constant(2)
%v3 = add(%v1, %v2)
local_write(slot=1, value=%v3)
```

这四个 Operation 都应关联同一字节码指令来源。

### 14.5 多对一关系

V1 默认不跨多条字节码指令合并 Operation。

未来若增加复合 Operation，必须保留完整 Source Set。

### 14.6 Source Mapping API

```rust
impl IrSourceMap {
    pub fn operations_for_instruction(
        &self,
        instruction_id: IrInstructionId,
    ) -> &[IrOperationId];

    pub fn source_for_operation(
        &self,
        operation_id: IrOperationId,
    ) -> &[BytecodeSource];
}
```

### 14.7 来源完整性

除显式合成的 IR 节点外：

- 每个 Operation 必须具有来源。
- 每个 Terminator 必须具有来源。
- 每个 Value 必须能追溯到参数、Operation、异常入口或明确的 Undefined 来源。

---

## 15. IR 构建状态

```rust
pub enum IrBuildStatus {
    Complete,
    Partial,
    Unsupported,
    Failed,
}
```

### 15.1 Complete

所有目标指令都被可靠提升，IR 结构和来源映射完整。

### 15.2 Partial

部分指令可以提升，但存在明确标记的 Unknown 或 Unsupported 区域。

### 15.3 Unsupported

当前方法包含 V1 无法可靠处理的核心结构，无法形成可供下游安全使用的完整 IR。

### 15.4 Failed

输入无效、内部不变量破坏或资源限制导致无法完成构建。

### 15.5 Partial IR

Partial IR 可以用于诊断和局部分析，但必须携带：

- Unsupported Operation。
- Unknown Value。
- 影响范围。
- 诊断原因。
- 来源映射。

下游 SSA 和 Data Flow Analysis 必须显式检查 IR 状态。

不得把 Partial IR 自动当作完整方法 IR。

---

## 16. IR Validation

### 16.1 结构验证

必须检查：

1. MethodIR 的 MethodId 有效。
2. Entry Block 存在。
3. 所有 IrBlockId 唯一。
4. 所有 IrValueId 唯一。
5. 所有 IrOperationId 唯一。
6. 每个块恰有一个 Terminator。
7. Operation 引用的 Value 存在。
8. Terminator 目标块存在。
9. CFG 与 IR Block 映射完整。
10. 不存在非法的悬空引用。

### 16.2 Value 验证

检查：

- Value 类型。
- Definition。
- Operation Result。
- Operand 类型兼容性。
- Local Slot 类型。
- Constructor Initialization 状态。
- Unknown 和 Undefined 的传播。

### 16.3 控制流验证

检查：

- IR Predecessor/Successor 与 CFG 一致。
- Branch 目标与 CFG Edge 一致。
- Switch Target 完整。
- Return 与 CFG Exit 对应。
- Throw 与异常控制流关联一致。
- Unsupported Terminator 不被误认为普通控制流。

### 16.4 异常验证

检查：

- Exception Region 范围。
- ExceptionTable 原始顺序。
- Handler Block 映射。
- Exception Site 对应 Operation。
- Handler Exception Value。
- 异常边来源。
- 保守异常边标记。

### 16.5 来源映射验证

检查：

- Operation Source 存在。
- Bytecode Offset 有效。
- Instruction ID 可定位。
- Terminator Source 存在。
- 多 Operation 来源映射完整。

---

## 17. Rust 模块组织

建议在现有 Workspace 中增加或完善：

```text
crates/
├── classveil-ir/
│   ├── src/
│   │   ├── lib.rs
│   │   ├── ids.rs
│   │   ├── version.rs
│   │   ├── method.rs
│   │   ├── block.rs
│   │   ├── value.rs
│   │   ├── operation.rs
│   │   ├── terminator.rs
│   │   ├── types.rs
│   │   ├── exception.rs
│   │   ├── source_map.rs
│   │   ├── diagnostics.rs
│   │   └── validation.rs
│   │
│   ├── crates/
│   │   └── classveil-ir-lifter/
│   │       └── src/
│   │           ├── lib.rs
│   │           ├── context.rs
│   │           ├── stack_resolver.rs
│   │           ├── local_resolver.rs
│   │           ├── instruction_lifter.rs
│   │           ├── terminator_lifter.rs
│   │           ├── exception_builder.rs
│   │           ├── source_map_builder.rs
│   │           └── validation.rs
```

以上是逻辑模块示意，实际 Crate 划分必须服从 JRX-TECH-002 和 JRX-TECH-003 的 Workspace 与依赖治理规则。

如果现有 Workspace 不适合嵌套 Crate，可以将 `classveil-ir-lifter` 放在 Workspace 一级 Crate。

不得为了照搬目录示例而破坏现有 Crate 边界。

---

## 18. 依赖关系

允许：

```mermaid
flowchart TD
    A["classveil-ir"] --> B["classveil-ir-lifter"]
    C["classveil-bytecode"] --> B
    D["classveil-jvm-semantic"] --> B
    E["classveil-cfg"] --> B
    B --> F["Application Analysis Service"]
```

约束：

1. IR Core 不依赖 Desktop。
2. IR Core 不依赖 CLI。
3. IR Core 不依赖 SQLite。
4. IR Core 不依赖 gpui。
5. IR Core 不依赖 LLM。
6. IR Lifter 不执行目标程序。
7. IR Lifter 不直接访问文件系统。
8. 输入输出通过明确的 Application Contract 传递。
9. 不得形成 Core Engine 内部循环依赖。

---

## 19. 测试规范

### 19.1 Unit Tests

| 编号 | 测试场景 | 验证目标 |
|---|---|---|
| UT-001 | Constant Lifting | 常量语义 |
| UT-002 | Local Load | LocalRead |
| UT-003 | Local Store | LocalWrite |
| UT-004 | Long/Double | 双 Slot 映射 |
| UT-005 | Arithmetic | 算术操作 |
| UT-006 | Conversion | 类型转换 |
| UT-007 | Compare | 比较语义 |
| UT-008 | Dup Family | 栈 Value 重排 |
| UT-009 | Array Access | 数组操作 |
| UT-010 | Field Access | 字段操作 |
| UT-011 | Method Invoke | 调用参数和返回值 |
| UT-012 | Constructor | Uninitialized 更新 |
| UT-013 | Branch | 条件分支 |
| UT-014 | Switch | 多路分支 |
| UT-015 | Return | 返回语义 |
| UT-016 | Throw | 异常终结 |
| UT-017 | Exception Site | 异常来源 |
| UT-018 | Source Mapping | 字节码映射 |

### 19.2 Integration Tests

必须覆盖：

- 简单算术方法。
- 局部变量密集方法。
- 长整型和双精度方法。
- 数组读写。
- 字段访问。
- 构造方法。
- 多种调用类型。
- invokedynamic。
- Switch。
- 多层分支。
- 循环。
- 多 Latch 循环。
- 嵌套循环。
- try/catch。
- finally 相关字节码结构。
- 多异常 Handler。
- 不可约 CFG。
- 不支持的 Legacy Subroutine。

### 19.3 Differential Tests

与独立参考实现对照：

- JVM 指令 StackEffect。
- M2 FrameState。
- 指令前后抽象栈状态。
- Local Slot 状态。
- IR Control Flow。
- Constant Pool 引用。
- Method Descriptor 参数数量和类型。

CFR、Vineflower、Procyon、ASM 等仅可作为研究和测试参考，不作为正式运行时依赖。

### 19.4 Property Tests

至少验证：

1. 所有 IR Value 引用有效。
2. 所有 Operation 的来源映射有效。
3. IR Block 与 CFG Block 对应。
4. Stack Value 消费符合 StackEffect。
5. Local Slot 更新符合 FrameState。
6. 每个块恰有一个 Terminator。
7. 相同输入产生确定性 IR。
8. Partial 状态不会被错误升级为 Complete。

### 19.5 Fuzz Tests

输入包括：

- 合法 Class 文件。
- 边界条件 Class 文件。
- 非法字节码。
- 复杂控制流。
- 复杂异常表。
- 特殊 Descriptor。
- 大型 Method Code。
- 动态调用指令。
- 旧式子程序指令。

要求：

- 不 panic。
- 不执行目标程序。
- 不无限分配内存。
- 支持取消。
- 错误输入产生诊断。
- 不产生不可信的 Complete IR。

---

## 20. 性能要求

必须测试：

| 场景 | 测量目标 |
|---|---|
| 简单方法 | 基础提升开销 |
| 大型方法 | 大规模 Operation 创建 |
| 大型 Switch | 分支目标解析 |
| 深层循环 | IR Block 与 CFG 对应 |
| 多异常区域 | Exception Region 关联 |
| 高密度栈操作 | Stack Value Resolver |
| 大型参数列表 | Invoke 参数映射 |

至少测量：

- Bytecode Instruction 数量。
- IR Operation 数量。
- IR Value 数量。
- Lifting 时间。
- Validation 时间。
- 峰值内存。
- Source Mapping 构建时间。

不得以未经测量的性能数字作为验收承诺。

---

## 21. 安全与可靠性

1. 输入 Class 文件视为不可信。
2. 不执行任何目标字节码。
3. 不加载目标 Class 到 JVM。
4. 不调用目标方法。
5. 不执行 Bootstrap Method。
6. 不访问外部网络。
7. 不依赖目标项目构建工具。
8. 所有数组和索引必须执行边界检查。
9. 所有 IR 引用必须通过 Validator 检查。
10. 所有分析过程必须支持取消和资源预算。
11. 不允许未知语义被静默忽略。
12. 不允许错误结果被标记为 Complete。

---

## 22. 交付物

| 编号 | 交付物 |
|---|---|
| DEL-001 | Method IR Data Model |
| DEL-002 | IR Basic Block Model |
| DEL-003 | IR Value Model |
| DEL-004 | IR Operation Model |
| DEL-005 | IR Terminator Model |
| DEL-006 | Local Variable IR |
| DEL-007 | Exception-aware IR |
| DEL-008 | Bytecode Instruction Lifter |
| DEL-009 | Stack Value Resolver |
| DEL-010 | Local Variable Resolver |
| DEL-011 | Source Mapping |
| DEL-012 | IR Validator |
| DEL-013 | Lifting Diagnostics |
| DEL-014 | Unit & Integration Tests |
| DEL-015 | Differential & Fuzz Tests |
| DEL-016 | Performance Benchmark |
| DEL-017 | M3-007 / M3-008 Integration Contract |

---

## 23. 验收标准

- [ ] Method IR 数据模型完成。
- [ ] IR Basic Block 与 CFG Block 正确对应。
- [ ] Stackless Value 模型完成。
- [ ] LocalRead 和 LocalWrite 完成。
- [ ] 算术、比较、转换操作完成。
- [ ] 数组与字段操作完成。
- [ ] 方法调用模型完成。
- [ ] Constructor Uninitialized 语义得到保留。
- [ ] Branch、Switch、Return、Throw Terminator 完成。
- [ ] Exception Region 模型完成。
- [ ] Exception Site 关联完成。
- [ ] Handler Exception Value 模型完成。
- [ ] Bytecode Source Mapping 完成。
- [ ] StackEffect 驱动的指令提升完成。
- [ ] IR Validation 完成。
- [ ] Partial、Unsupported、Failed 状态区分正确。
- [ ] 通过全部指令类别测试。
- [ ] 通过异常控制流测试。
- [ ] 通过差分测试。
- [ ] 通过 Fuzz Tests。
- [ ] 支持取消和资源预算。
- [ ] 结果具有确定性。
- [ ] 不执行目标程序。

规范编制完成不代表代码实现或工程验收通过。

---

## 24. 架构决策记录

### JRX-M3-ADR-057：采用 Stackless Method IR

**决策**：Method IR 使用显式 Value 表示数据依赖，不保留 JVM 隐式 Operand Stack 作为主要计算模型。

**原因**：降低后续 SSA、Def-Use 和 Data Flow Analysis 的复杂度。

### JRX-M3-ADR-058：IR Basic Block 与 CFG Basic Block 一一对应

**决策**：V1 不允许 Instruction Lifter 自动拆分或合并 CFG Basic Block。

**原因**：保持 CFG、Dominance、Loop Analysis 和 IR 的映射一致。

### JRX-M3-ADR-059：IR Value 与 Local Slot 分离

**决策**：Local Slot 通过 LocalRead 和 LocalWrite 访问，Value 使用独立身份。

**原因**：JVM Local Slot 不等于 Java 源码变量，也不等于 SSA Value。

### JRX-M3-ADR-060：IR Lifting 复用 M2 StackEffect

**决策**：所有指令栈输入输出必须由 M2 ResolvedStackEffect 驱动。

**原因**：避免在 M3 重复实现 JVM 栈语义。

### JRX-M3-ADR-061：保留指令级异常来源

**决策**：Method IR 同时记录 Exception Region、Exception Site、Exceptional Edge 和 Exception Value。

**原因**：异常控制流可能发生于普通 Operation 执行期间，不能仅依赖 Block Terminator 表达。

### JRX-M3-ADR-062：V1 不执行跨指令 IR 合并

**决策**：默认按单条 JVM 指令产生一个或多个基础 IR Operation。

**原因**：保持来源映射和语义诊断的简单性。

### JRX-M3-ADR-063：Partial IR 必须显式标记

**决策**：未知或不支持指令必须进入明确的 Partial 或 Unsupported 状态。

**原因**：防止下游分析错误消费不完整 IR。

### JRX-M3-ADR-064：Source Mapping 是 IR 一等数据

**决策**：Operation、Value 和 Terminator 必须保留字节码来源。

**原因**：支持调试、差异定位、分析证据和源码恢复。

### JRX-M3-ADR-065：V1 不执行 Bootstrap Method

**决策**：invokedynamic 仅解析和保存调用点相关元数据。

**原因**：避免目标代码执行和外部运行时依赖。

### JRX-M3-ADR-066：IR 与 SSA 分离

**决策**：M3-006 先生成非 SSA IR，M3-007 独立完成 SSA 转换。

**原因**：将 JVM 指令提升与变量版本化、Phi 插入分离，降低耦合。

---

## 25. 后续工作

下一篇：

**JRX-M3-007《SSA 与 Phi Node 规范》**

主要内容：

1. SSA 总体模型。
2. SSA Value。
3. Variable Definition。
4. Phi Node。
5. Dominance Frontier 驱动的 Phi 插入。
6. SSA Renaming。
7. Dominator Tree 遍历。
8. Local Slot 与 SSA Variable 的关系。
9. Exception-aware SSA。
10. SSA Validation。
11. 与 M3-008 Def-Use Chain 的集成。

