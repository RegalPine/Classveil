# JRX-CORE-004《JVM 语义模型架构规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-CORE-004 |
| 规范名称 | JVM 语义模型架构规范 |
| 产品 | Classveil |
| 系列 | JRX-CORE |
| 版本 | V1.0 |
| 状态 | 正式设计规范 |
| 技术语言 | Rust |
| 前置规范 | JRX-CORE-001、002、003 |

---

## 1. 规范目的

定义 Classveil 对 Java 字节码 JVM 语义的建模机制，建立指令与程序状态之间的语义关联，为静态分析、IR 构建、控制流分析、数据流分析、类型推断及 Java 源码恢复提供基础。

本规范的核心是回答：

> 一条 JVM 指令在程序语义层面代表什么，以及它可能对程序状态产生哪些影响？

本规范不构建完整 JVM，也不执行目标程序。语义模型用于静态分析、状态推导和语义恢复。

---

## 2. 设计目标

### 2.1 核心目标

- 建立统一 JVM Semantic Model。
- 建立 JVM 类型体系。
- 建立 Operand Stack 模型。
- 建立 Local Variable Slot 模型。
- 建立 Frame 模型。
- 建立指令语义分类。
- 建立指令状态转换模型。
- 建立 Stack Effect 模型。
- 建立控制转移语义。
- 建立异常语义。
- 建立对象、数组、字段及方法操作语义。
- 为后续 IR 转换提供语义信息。
- 支持静态语义推导及不确定状态表达。

### 2.2 非目标

本模块不负责：

- Java 程序执行。
- JVM Runtime 构建。
- 真实对象实例创建。
- 实际方法调用。
- 动态类加载。
- JIT 编译。
- GC 执行。
- 操作系统资源交互。
- Java 源码生成。
- Java AST 构建。

---

## 3. JVM Semantic Engine 定位

JVM Semantic Engine 位于 Bytecode Engine 与后续 IR、分析引擎之间。

```mermaid
flowchart TD
    A[Class File Engine] --> B[Bytecode Engine]
    B --> C[JVM Semantic Engine]
    C --> D[IR Engine]
    C --> E[CFG Engine]
    C --> F[Type Inference Engine]
    D --> G[Decompilation Engine]
    E --> G
    F --> G
```

### 3.1 输入

- Decoded Instruction Sequence。
- Method Metadata。
- Class Metadata。
- Constant Pool。
- Exception Table。
- StackMapTable。
- Class File Version。
- Semantic Analysis Context。

### 3.2 输出

- Instruction Semantic Model。
- Stack Effect。
- Local Variable Effect。
- Frame State。
- Type Constraints。
- Control Transfer Semantics。
- Exception Transfer Semantics。
- Semantic Diagnostics。

### 3.3 边界约束

JVM Semantic Engine 不依赖：

- UI。
- CLI。
- Agent Skill。
- SQLite。
- Workspace。
- 文件系统。
- JDK。
- JVM Runtime。
- Maven。
- Gradle。
- 网络。
- 外部反编译器。

所有依赖通过明确的模型输入及内部接口提供。

---

## 4. 语义模型总体架构

### 4.1 模块划分

| 模块 | 职责 |
|---|---|
| JVM Type Model | JVM 类型及类型状态表达 |
| Frame Model | 方法执行状态抽象 |
| Operand Stack Model | 操作数栈结构 |
| Local Variable Model | 局部变量 Slot |
| Instruction Semantics | 指令语义定义 |
| Stack Effect Engine | 操作数栈变化 |
| State Transfer Engine | 指令状态转换 |
| Control Transfer Model | 控制流转移语义 |
| Exception Semantics | 异常传播语义 |
| Semantic Validator | 语义约束验证 |
| Semantic Context | 类、方法及版本上下文 |
| Diagnostics | 语义分析诊断 |

### 4.2 架构图

```mermaid
flowchart TD
    A[Decoded Bytecode] --> B[Semantic Context]
    B --> C[JVM Type Model]
    B --> D[Frame Model]
    A --> E[Instruction Semantics]
    E --> F[Stack Effect]
    E --> G[Local Variable Effect]
    E --> H[Control Transfer]
    E --> I[Exception Semantics]
    C --> J[Semantic State]
    D --> J
    F --> K[State Transfer]
    G --> K
    H --> K
    I --> K
    J --> K
    K --> L[Semantic Result]
    L --> M[IR Engine]
    L --> N[Analysis Engines]
```

---

## 5. JVM 语义状态模型

### 5.1 语义状态

JVM Semantic Engine 采用静态语义状态模型表达指令执行前后的状态关系。

```text
Semantic State
├── Frame
│   ├── Local Variables
│   └── Operand Stack
├── Type State
├── Control State
├── Exception State
└── Analysis Facts
```

### 5.2 State Transition

一条指令的语义可以抽象为：

```text
Instruction
+
Input Semantic State
+
Semantic Context
→
Output Semantic State
+
Semantic Effects
+
Possible Exceptions
```

该过程不是实际执行 JVM 指令，而是静态推导指令所表达的状态变化。

### 5.3 状态转换模型

```mermaid
flowchart LR
    A[Input State] --> B[Instruction]
    B --> C[Semantic Rule]
    C --> D[Stack Transfer]
    C --> E[Local Transfer]
    C --> F[Type Constraints]
    C --> G[Control Transfer]
    C --> H[Exception Effects]
    D --> I[Output State]
    E --> I
    F --> I
    G --> J[Successor States]
    H --> K[Exception States]
```

---

## 6. JVM Type Model

### 6.1 类型体系

JVM 语义类型用于表达指令处理的数据类型、操作数栈类型、局部变量类型以及验证状态。

```text
JVM Type
├── Primitive
│   ├── Int
│   ├── Float
│   ├── Long
│   └── Double
├── Reference
│   ├── Class
│   ├── Array
│   ├── Interface
│   └── Null
├── Return Address
├── Uninitialized
└── Unknown
```

### 6.2 Primitive Types

| JVM 类型 | Slot 数量 | 说明 |
|---|---:|---|
| Int | 1 | 包含部分整数类值 |
| Float | 1 | 浮点值 |
| Long | 2 | 64-bit 整数 |
| Double | 2 | 64-bit 浮点值 |

JVM 验证类型中的 `int` 类别涵盖 byte、short、char、boolean 等相关操作所使用的计算类型表达。

### 6.3 Reference Types

Reference Type 用于表示：

- Class。
- Interface。
- Array。
- Null。
- 未解析引用。
- 可能的公共父类型。

引用类型的精确关系需要结合 Class Metadata、Hierarchy Metadata 及类型推断结果。

### 6.4 Type State

类型状态不仅表示确定类型，也必须表达分析不确定性。

| 状态 | 说明 |
|---|---|
| Known | 确定类型 |
| Unknown | 当前无法确定 |
| Unresolved | 类型引用尚未解析 |
| Conflict | 类型约束冲突 |
| Null | Null 类型状态 |
| Uninitialized | 尚未完成初始化的对象引用 |

### 6.5 类型模型约束

- JVM Verification Type 不直接等同于 Java Source Type。
- 类型推断结果不应覆盖原始验证类型。
- 未解析类不能自动转换为 Object。
- 类型冲突必须可追踪。
- 类型精度允许随分析阶段提升。

---

## 7. Local Variable Slot Model

### 7.1 定义

Local Variable Table 是方法 Frame 中的局部变量存储区域。

其索引基于 Slot，而非 Java 变量名称。

### 7.2 Slot 类型

| 类型 | Slot |
|---|---:|
| Int | 1 |
| Float | 1 |
| Reference | 1 |
| Long | 2 |
| Double | 2 |

### 7.3 Local Variable State

```text
Local Variable State
├── Slot 0
├── Slot 1
├── Slot 2
├── ...
└── Slot N
```

每个 Slot 必须支持：

- Slot Index。
- 当前类型状态。
- 值来源。
- 写入位置。
- 读取位置。
- 生命周期状态。
- 关联调试信息。
- 类型变化记录。

### 7.4 Slot 状态

```text
Empty
Assigned
Unknown
Invalid
```

### 7.5 Long 与 Double

Long 和 Double 占用两个 Local Variable Slots。

模型必须明确表示其双槽占用，避免将第二个 Slot 误识别为独立变量。

### 7.6 Local Variable 与 Java Variable

JVM Slot 不等同于 Java Source Variable。

同一个 Slot 在不同生命周期区间可能对应：

- 不同 Java 变量。
- 不同类型变量。
- 编译器临时变量。
- 合并后的变量。
- 无法恢复名称的变量。

源码变量恢复由后续数据流分析与 Java 语义恢复模块负责。

---

## 8. Operand Stack Model

### 8.1 定义

Operand Stack 是 JVM 指令进行中间计算、操作数传递及结果存储的栈结构。

JVM 指令通常通过 Operand Stack 读取输入并写入计算结果。

### 8.2 Stack Model

```text
Operand Stack
├── Stack Entry 0
├── Stack Entry 1
├── Stack Entry 2
└── ...
```

### 8.3 Stack Entry

每个 Stack Entry 必须表达：

- JVM Type。
- Value Category。
- Value Origin。
- Producer Instruction。
- Abstract Value。
- Type Confidence。

### 8.4 Stack Depth

Stack Depth 表示当前 Operand Stack 中的逻辑值数量。

Stack Height 表示 JVM Stack Slot 占用高度。

两者必须区分，因为 Long 与 Double 的 Slot 占用为 2。

### 8.5 Stack State

```text
Stack State
├── Entries
├── Logical Depth
├── Slot Height
├── Maximum Capacity
└── Validation Status
```

### 8.6 Stack 操作

语义模型必须支持：

- Push。
- Pop。
- Peek。
- Duplication。
- Swap。
- Category-1 Value。
- Category-2 Value。

所有操作必须遵循 JVM 指令的类型及栈约束。

---

## 9. Frame Model

### 9.1 Frame 定义

Frame 表示 JVM 方法执行过程中的局部语义状态抽象。

Classveil 使用 Frame 进行静态推导，而不是构建真实 JVM Frame。

### 9.2 Frame 结构

```text
Frame
├── Local Variables
├── Operand Stack
├── Frame Status
└── Semantic Constraints
```

### 9.3 Frame State

Frame State 表示某一字节码位置对应的抽象状态。

```text
Frame State
├── Instruction Offset
├── Local Variable State
├── Operand Stack State
├── Type State
├── Validation State
└── Diagnostics
```

### 9.4 Frame 输入

Frame State 可来源于：

- 方法入口初始状态。
- 前驱指令状态。
- CFG 前驱合并。
- StackMapTable。
- 类型推断约束。
- 语义恢复推导。

### 9.5 Frame 输出

Frame Transfer 产生：

- Local Variables 更新。
- Operand Stack 更新。
- Type State 更新。
- Control State 更新。
- Exception State。
- Semantic Effects。

---

## 10. 方法入口 Frame 初始化

### 10.1 初始状态

方法入口 Frame 根据方法定义初始化。

### 10.2 Local Variables 初始化

| 方法类型 | Slot 初始化 |
|---|---|
| Instance Method | Slot 0 为当前对象引用 |
| Static Method | Slot 0 起为第一个参数 |
| Constructor | Slot 0 为未初始化的当前对象引用 |
| 参数 | 根据 Descriptor 初始化 |
| Long / Double | 占用两个 Slot |

### 10.3 参数类型

Method Descriptor 是方法入口 Frame 的基础类型来源。

例如：

```text
(Ljava/lang/String;I)J
```

表示：

```text
Local Variables
├── Slot 0: this (Instance Method 时)
├── Slot 1: String
└── Slot 2: Int

Return Type
└── Long
```

静态方法与实例方法的 Slot 编排不同。

### 10.4 初始 Frame 约束

- Slot 数量不得超过 Max Locals。
- 参数类型必须符合 Descriptor。
- 参数占用必须正确。
- Constructor 的初始化状态必须保留。
- 参数状态不得被错误推断为已知具体值。

---

## 11. Instruction Semantic Model

### 11.1 语义分类

每条 Opcode 必须映射到语义定义。

| 类别 | 语义 |
|---|---|
| Constant | 生成常量抽象值 |
| Load | 读取 Local Slot 并推入 Stack |
| Store | 从 Stack 写入 Local Slot |
| Stack | 操作 Stack Entries |
| Arithmetic | 数值计算及类型转换 |
| Conversion | 类型转换 |
| Comparison | 比较及条件结果 |
| Branch | 条件控制转移 |
| Switch | 多条件控制转移 |
| Return | 方法终止及返回值 |
| Field | 字段读取与写入 |
| Invocation | 方法调用 |
| Allocation | 对象及数组创建 |
| Array | 数组访问与更新 |
| Type | 类型检查及转换 |
| Exception | 异常产生与传播 |
| Monitor | 监视器语义 |
| Special | 特殊指令语义 |

### 11.2 Semantic Definition

每条指令的语义定义至少包括：

```text
Instruction Semantic
├── Opcode
├── Input Requirements
├── Stack Effect
├── Local Variable Effect
├── Type Constraints
├── Control Transfer
├── Exception Effects
└── Validation Rules
```

### 11.3 Semantic Registry

Opcode Semantic Registry 用于管理指令与语义规则之间的映射。

必须保证：

- 每个已支持 Opcode 有对应语义定义。
- Opcode 与 Semantic Definition 类型一致。
- 操作数要求明确。
- Stack Effect 明确。
- 控制转移明确。
- 可能异常明确。
- 不支持语义具有显式状态。

---

## 12. Stack Effect Model

### 12.1 定义

Stack Effect 描述指令对 Operand Stack 的抽象影响。

### 12.2 典型示例

| 指令 | 输入 | 输出 |
|---|---|---|
| iconst | 无 | Int |
| iload | 无 | Int |
| istore | Int | 无 |
| iadd | Int, Int | Int |
| dup | Value | Value, Value |
| pop | Value | 无 |
| getfield | Reference | Field Type |
| putfield | Reference, Field Value | 无 |
| invoke | Arguments, Receiver | Return Value（若非 void） |

表格表示逻辑栈效果，实际 Operand Stack 的弹出顺序必须遵循 JVM 指令规范。

### 12.3 Stack Effect 表达

Stack Effect 不应仅表示固定 Pop/Push 数量。

必须支持：

- 固定 Stack Effect。
- 类型依赖 Stack Effect。
- 参数数量依赖 Stack Effect。
- 动态返回类型。
- Category-1 / Category-2 约束。
- 不确定类型状态。

### 12.4 Stack Effect 验证

必须验证：

- Stack 不会非法下溢。
- 操作数类型匹配。
- Category-1 / Category-2 约束合法。
- Stack Height 满足约束。
- Max Stack 限制符合要求。
- 返回指令 Stack 状态符合方法返回类型。

---

## 13. Instruction State Transfer

### 13.1 定义

State Transfer 是将指令语义应用于输入 Frame State，并产生输出状态的静态推导过程。

### 13.2 Transfer Function

```text
Transfer Function

Instruction
+
Input Frame
+
Semantic Context
→
Output Frame
+
Effects
+
Constraints
```

### 13.3 Transfer Pipeline

```mermaid
flowchart TD
    A[Instruction] --> B[Semantic Lookup]
    B --> C[Input State Validation]
    C --> D[Stack Transfer]
    C --> E[Local Variable Transfer]
    C --> F[Type Constraint Generation]
    C --> G[Control Transfer]
    C --> H[Exception Transfer]
    D --> I[Output State]
    E --> I
    F --> J[Constraint Set]
    G --> K[Successor States]
    H --> L[Exception States]
```

### 13.4 Transfer Result

Transfer Result 必须包含：

- Output Frame。
- Stack Effects。
- Local Effects。
- Type Constraints。
- Control Effects。
- Exception Effects。
- Validation Status。
- Diagnostics。

---

## 14. Control Transfer Semantics

### 14.1 定义

Control Transfer 描述指令对程序执行路径的语义影响。

本模块不构建完整 CFG，而是提供指令级控制转移描述。

### 14.2 控制类型

| 类型 | 说明 |
|---|---|
| FallThrough | 顺序执行至下一指令 |
| Conditional | 条件分支 |
| Unconditional | 无条件跳转 |
| MultiBranch | 多分支 |
| Return | 方法返回 |
| Throw | 异常转移 |
| Terminal | 终止路径 |

### 14.3 Control Transfer Model

```text
Control Transfer
├── FallThrough Target
├── Branch Targets
├── Conditional Expression
├── Terminal State
└── Exceptional Targets
```

### 14.4 控制目标

控制目标必须通过 Bytecode Engine 的 Offset Map 建立关联。

非法目标不得被自动转换为合法控制路径。

### 14.5 CFG 边界

JVM Semantic Engine 提供控制转移事实。

CFG Engine 负责：

- Basic Block 构建。
- Successor / Predecessor。
- Edge 类型。
- Dominator。
- Loop。
- CFG 验证。

---

## 15. Exception Semantics

### 15.1 定义

Exception Semantics 描述指令可能产生的异常状态及其传播路径。

### 15.2 异常来源

异常来源包括：

- 显式 Throw。
- Null Reference 操作。
- 数组访问。
- 数组边界。
- 数值运算。
- 类型转换。
- 对象创建。
- 字段访问。
- 方法调用。
- Monitor 操作。

### 15.3 Exception Effect

```text
Exception Effect
├── Possible Exception Types
├── Exception Origin
├── Throw State
├── Handler Candidates
└── Propagation Status
```

### 15.4 异常状态

异常状态必须记录：

- 异常来源指令。
- Exception Type。
- 当前 Frame State。
- Handler Candidate。
- Exception Table 关联。
- 是否已解析。
- 是否存在不确定传播路径。

### 15.5 Handler Frame

进入 Exception Handler 的语义状态需要：

- 保留可用 Local Variable State。
- 清空 Operand Stack。
- 将异常引用作为唯一 Stack Entry。
- 根据 Handler 目标建立状态关联。

### 15.6 异常语义边界

JVM Semantic Engine 生成异常语义事实。

CFG Engine 后续负责将这些事实转化为 Exceptional CFG Edges，并完成控制流组织。

---

## 16. Field 与 Method 语义

### 16.1 Field Operations

Field 指令语义必须表达：

- Field Reference。
- Owner Type。
- Field Name。
- Field Descriptor。
- Receiver Type。
- Value Type。
- Stack Effect。
- 可能异常。

### 16.2 Field Instruction

| 指令 | 语义 |
|---|---|
| getstatic | 读取静态字段 |
| putstatic | 写入静态字段 |
| getfield | 读取实例字段 |
| putfield | 写入实例字段 |

Field Semantic Model 不执行真实字段读写。

### 16.3 Method Invocation

Invocation 语义必须表达：

- Invocation Type。
- Target Reference。
- Owner。
- Method Name。
- Method Descriptor。
- Receiver。
- Arguments。
- Return Type。
- Stack Effect。
- Possible Exceptions。

### 16.4 Invocation 类型

| 指令 | 类型 |
|---|---|
| invokevirtual | 虚方法调用 |
| invokespecial | 特殊调用 |
| invokestatic | 静态调用 |
| invokeinterface | 接口调用 |
| invokedynamic | 动态调用 |

### 16.5 Invocation Semantics

方法调用语义需要：

1. 解析 Method Descriptor。
2. 确定参数类型及数量。
3. 确定 Receiver 要求。
4. 建立 Stack Pop 规则。
5. 建立 Return Push 规则。
6. 建立类型约束。
7. 建立可能异常。
8. 保留目标引用信息。

方法目标解析与调用动态分派分析属于后续分析能力，不在本规范内完成。

---

## 17. Object 与 Array Semantics

### 17.1 Object Semantics

对象语义包括：

- Object Allocation。
- Uninitialized Reference。
- Initialization。
- Reference Assignment。
- Type Cast。
- Type Check。
- Reference Comparison。

### 17.2 Object Initialization

对象初始化具有特殊语义。

`new` 产生的对象引用在完成构造初始化之前必须被标记为 Uninitialized。

构造调用后，相关状态才允许转变为 Initialized Reference。

模型必须支持：

- Uninitialized Object。
- Initialization Site。
- Constructor Target。
- Initialization Transition。
- Initialized Object Reference。

不能将 `new` 与构造方法调用直接合并成一个无条件完成的对象创建操作。

### 17.3 Array Semantics

数组语义包括：

- Array Allocation。
- Multi-dimensional Array Allocation。
- Array Load。
- Array Store。
- Array Length。
- Array Type。
- Index Type。
- Element Type。

### 17.4 Array State

```text
Array Semantic Model
├── Array Reference
├── Array Type
├── Element Type
├── Dimension
├── Index
├── Value
└── Possible Exceptions
```

静态语义不计算真实数组元素值，除非后续分析阶段能安全推导相关 Abstract Value。

---

## 18. Monitor Semantics

### 18.1 指令

- monitorenter
- monitorexit

### 18.2 语义模型

Monitor Semantics 表达：

- Monitor Reference。
- Enter / Exit Operation。
- Monitor State。
- Ownership Constraint。
- Potential Exception。
- Control Flow Effect。

### 18.3 约束

Classveil 不创建真实线程同步行为。

Monitor 状态仅用于：

- 静态分析。
- 同步结构理解。
- 异常分析。
- Java 源码恢复。
- 结构一致性验证。

---

## 19. StackMapTable 语义关联

### 19.1 设计定位

StackMapTable 提供 JVM 验证相关的 Frame 类型状态信息。

JVM Semantic Engine 将 StackMapTable 转换为可关联的 Semantic Frame Facts。

### 19.2 关联过程

```mermaid
flowchart TD
    A[StackMapTable] --> B[Frame Parsing]
    B --> C[Offset Resolution]
    C --> D[Verification Types]
    D --> E[Semantic Frame Facts]
    E --> F[Frame State Comparison]
    F --> G[Validation Diagnostics]
```

### 19.3 使用原则

- StackMapTable 是验证类型信息来源之一。
- 不应视为完整数据流分析结果。
- 不应替代 CFG。
- 不应覆盖冲突的分析事实而不记录。
- 不应直接生成 Java 变量声明。

---

## 20. Semantic Validation

### 20.1 验证分类

| 分类 | 内容 |
|---|---|
| Stack Validation | 栈高度、操作数、类型 |
| Local Validation | Slot 读取、写入、类型状态 |
| Frame Validation | Frame 状态完整性 |
| Instruction Validation | 指令语义约束 |
| Control Validation | 控制转移合法性 |
| Exception Validation | 异常传播约束 |
| Type Validation | 类型兼容性 |
| Initialization Validation | 对象初始化状态 |

### 20.2 验证状态

```text
Valid
ValidWithWarnings
Invalid
Incomplete
Unknown
```

### 20.3 语义冲突

当不同路径产生不一致状态：

- 记录冲突位置。
- 保留前驱状态。
- 生成类型约束。
- 不采用任意路径作为最终事实。
- 将冲突提交给后续 Merge / Inference 机制处理。

---

## 21. Semantic Context

### 21.1 Context 定义

Semantic Context 提供指令语义推导所需的静态环境信息。

### 21.2 Context 内容

```text
Semantic Context
├── Class File Version
├── Current Class
├── Current Method
├── Method Descriptor
├── Access Flags
├── Constant Pool
├── Max Stack
├── Max Locals
├── Exception Table
├── StackMapTable
└── Type Metadata
```

### 21.3 Context Provider

Context Provider 负责提供静态结构信息。

不得通过 Context Provider：

- 加载目标 Class 到 JVM。
- 执行目标方法。
- 调用目标程序。
- 访问目标程序运行时状态。
- 依赖外部网络获取类型。

无法获得的类型信息必须以 Unknown 或 Unresolved 表示。

---

## 22. Semantic Diagnostics

### 22.1 Diagnostic Model

```text
Semantic Diagnostic
├── Code
├── Severity
├── Instruction Offset
├── Instruction Identity
├── Category
├── Message
├── Related Facts
└── Recovery Status
```

### 22.2 Severity

| 等级 | 说明 |
|---|---|
| Info | 信息 |
| Warning | 语义警告 |
| Error | 语义错误 |
| Fatal | 无法继续可靠分析 |

### 22.3 Diagnostic 原则

- 必须关联具体指令或结构。
- 必须区分格式错误与语义错误。
- 必须区分确定错误与推断冲突。
- 必须支持后续分析引用。
- 不允许以日志文本代替结构化 Diagnostic。

---

## 23. Rust 工程模块建议

```text
classveil-jvm-semantic/
├── src/
│   ├── lib.rs
│   ├── types/
│   │   ├── mod.rs
│   │   ├── jvm_type.rs
│   │   ├── reference_type.rs
│   │   └── verification_type.rs
│   ├── frame/
│   │   ├── mod.rs
│   │   ├── frame.rs
│   │   ├── local_variables.rs
│   │   ├── operand_stack.rs
│   │   └── frame_state.rs
│   ├── semantics/
│   │   ├── mod.rs
│   │   ├── registry.rs
│   │   ├── definition.rs
│   │   ├── stack_effect.rs
│   │   ├── state_transfer.rs
│   │   ├── control_transfer.rs
│   │   ├── exception.rs
│   │   ├── field.rs
│   │   ├── invocation.rs
│   │   ├── object.rs
│   │   ├── array.rs
│   │   └── monitor.rs
│   ├── context/
│   │   ├── mod.rs
│   │   └── semantic_context.rs
│   ├── validation/
│   │   ├── mod.rs
│   │   ├── stack.rs
│   │   ├── frame.rs
│   │   ├── type.rs
│   │   └── instruction.rs
│   ├── diagnostics/
│   │   └── mod.rs
└── tests/
```

---

## 24. 测试体系

### 24.1 Semantic Unit Tests

覆盖：

- 类型模型。
- Stack Effect。
- Local Variable Effect。
- Frame 初始化。
- Frame Transfer。
- Type Constraint。
- Branch Semantics。
- Return Semantics。
- Exception Semantics。

### 24.2 Instruction Semantic Tests

针对各指令族建立语义测试：

- Constants。
- Loads / Stores。
- Stack Operations。
- Arithmetic。
- Conversion。
- Comparison。
- Branch。
- Switch。
- Return。
- Field。
- Invocation。
- Object。
- Array。
- Monitor。

### 24.3 Frame Tests

- 方法入口初始化。
- Instance / Static 方法。
- Constructor。
- 参数 Slot。
- Category-2 类型。
- Max Stack。
- Max Locals。
- Frame Merge 前置状态。

### 24.4 Cross-Engine Tests

验证：

```text
Class File Model
    ↓
Bytecode Model
    ↓
JVM Semantic Model
```

必须确保：

- Offset 一致。
- Opcode 一致。
- Operand 一致。
- Constant Pool 引用一致。
- Semantic Definition 完整。
- Diagnostic 可追踪。

---

## 25. 架构决策记录

| ADR | 决策 | 状态 |
|---|---|---|
| JVM-ADR-001 | JVM 静态语义模型独立于执行环境 | Accepted |
| JVM-ADR-002 | 类型模型独立于 Java Source Type | Accepted |
| JVM-ADR-003 | Frame 作为静态状态抽象 | Accepted |
| JVM-ADR-004 | Local Variable 以 Slot 为基础 | Accepted |
| JVM-ADR-005 | Operand Stack 类型化建模 | Accepted |
| JVM-ADR-006 | Stack Effect 独立表达 | Accepted |
| JVM-ADR-007 | State Transfer 机制 | Accepted |
| JVM-ADR-008 | 控制转移语义与 CFG 分离 | Accepted |
| JVM-ADR-009 | 异常语义与异常 CFG 分离 | Accepted |
| JVM-ADR-010 | StackMapTable 作为验证事实来源 | Accepted |
| JVM-ADR-011 | 类型不确定性显式表达 | Accepted |
| JVM-ADR-012 | 不执行目标 Java 程序 | Accepted |

---

## 26. 验收标准

- [x] JVM Semantic Engine 定位明确。
- [x] Semantic State Model 明确。
- [x] JVM Type Model 明确。
- [x] Local Variable Slot Model 明确。
- [x] Operand Stack Model 明确。
- [x] Frame Model 明确。
- [x] 方法入口 Frame 初始化明确。
- [x] Instruction Semantic Model 明确。
- [x] Stack Effect Model 明确。
- [x] State Transfer 明确。
- [x] Control Transfer Semantics 明确。
- [x] Exception Semantics 明确。
- [x] Field 与 Method Semantics 明确。
- [x] Object 与 Array Semantics 明确。
- [x] Monitor Semantics 明确。
- [x] StackMapTable 关联明确。
- [x] Semantic Validation 明确。
- [x] Semantic Context 明确。
- [x] Diagnostics 明确。
- [x] Rust 工程结构明确。
- [x] 测试体系明确。

---

## 27. 后续规范

下一规范：

**JRX-CORE-005《中间表示 IR 架构规范》**

重点设计：

1. Classveil IR 定位。
2. IR 设计目标及非目标。
3. IR 与 JVM Bytecode 的关系。
4. IR 与 JVM Semantic Model 的关系。
5. IR 层级设计。
6. Value、Operation、Expression 模型。
7. Basic Block 与 IR 指令组织。
8. SSA 与非 SSA 的选择及适用边界。
9. IR 转换流水线。
10. IR Verification。
11. IR Optimization。
12. IR 与 Java 源码恢复之间的契约。

