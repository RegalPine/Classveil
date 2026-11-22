# JRX-CORE-008《类型推断架构规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-CORE-008 |
| 规范名称 | 类型推断架构规范 |
| 产品 | Classveil |
| 规范系列 | JRX-CORE |
| 版本 | V1.0 |
| 状态 | 正式设计规范 |
| 技术语言 | Rust |
| 前置规范 | JRX-CORE-001 ～ JRX-CORE-007 |

---

# 1. 规范目的

建立 Classveil Type Inference Engine（类型推断引擎），统一管理 Java 字节码逆向过程中的类型信息提取、类型约束生成、约束传播、类型合并、类型求解、类型层次分析及 Java 源码类型恢复。

类型推断是 Java 语义恢复的关键基础。字节码中的类型信息并不总能直接映射为 Java 源码类型，例如：

- Local Variable Slot 不具有完整 Java 类型声明信息。
- JVM Stack 中的计算值可能仅体现 Verification Type。
- 泛型类型可能因 Type Erasure 丢失。
- Method Invocation 的返回值可能需要结合调用上下文分析。
- 多控制路径汇合可能形成复杂类型合并。
- 数组、对象、接口、Lambda 及方法引用存在不同推断需求。
- Primitive 与 Reference 类型之间存在转换和装箱关系。
- 多个分析结果可能产生冲突或不完整约束。

本规范定义：

- Type Inference Engine 架构。
- JVM Verification Type。
- IR Type。
- Java Source Type。
- Type Constraint。
- Constraint Generation。
- Constraint Propagation。
- Constraint Solver。
- Type Merge。
- Primitive Type Inference。
- Reference Type Inference。
- Array Type Inference。
- Type Hierarchy。
- Generic Type Recovery。
- Nullability Analysis。
- Type Confidence。
- Type Inference 与 CFG、DFG、SSA、Semantic Recovery 的协作。

---

# 2. 设计目标

## 2.1 核心目标

| 目标 | 说明 |
|---|---|
| Type Extraction | 提取已有类型信息 |
| Type Modeling | 统一类型表达模型 |
| Constraint Generation | 生成类型约束 |
| Constraint Propagation | 传播类型信息 |
| Constraint Solving | 求解类型约束 |
| Type Merge | 合并不同路径类型 |
| Primitive Inference | 恢复基础类型 |
| Reference Inference | 恢复引用类型 |
| Array Inference | 恢复数组类型 |
| Hierarchy Resolution | 解析继承与接口关系 |
| Generic Recovery | 恢复泛型信息 |
| Nullability | 分析 Null 可能性 |
| Confidence | 评估推断可靠性 |
| Conflict Resolution | 管理类型冲突 |
| Incremental Inference | 支持局部重分析 |

## 2.2 非目标

Type Inference Engine 不直接负责：

- Java AST 构建。
- Java 源码生成。
- Java 代码格式化。
- Java 编译。
- JVM 执行。
- Class Loading。
- Classpath 构建。
- Maven / Gradle 解析。
- 完整 Java 编译器类型检查。
- 任意 Java 表达式的完整语义验证。

上述能力由其他引擎或未来独立规范定义。

---

# 3. 类型系统总体模型

## 3.1 三层类型体系

Classveil 必须区分三种类型体系。

```mermaid
flowchart TD
    A[JVM Type Information] --> B[JVM Verification Type]
    A --> C[IR Type]
    A --> D[Java Source Type]
    B --> E[Type Constraint Generation]
    C --> E
    D --> E
    E --> F[Constraint Solver]
    F --> G[Recovered Java Type]
```

| 类型层 | 定义 | 主要用途 |
|---|---|---|
| JVM Verification Type | JVM 验证与栈帧类型信息 | 字节码语义分析 |
| IR Type | Classveil 中间表示的类型抽象 | IR 分析、数据流及计算 |
| Java Source Type | Java 源码语言层类型 | 源码恢复 |

## 3.2 类型推断基本原则

1. 已知的精确类型信息优先于推断信息。
2. 推断类型不得覆盖已验证的事实。
3. 类型冲突必须显式表示。
4. 类型推断不得因缺失信息而中止整个方法分析。
5. 推断结果必须保留来源。
6. 推断结果必须具有置信度或可靠性等级。
7. 类型推断必须允许重新求解。
8. 不确定类型不得被强制转换为确定类型。
9. JVM 类型不能直接等同 Java 源码类型。
10. Type Inference 不得执行目标程序。

---

# 4. Type Inference Engine 定位

## 4.1 架构关系

```mermaid
flowchart TD
    A[Class File Engine] --> B[Bytecode Engine]
    B --> C[JVM Semantic Engine]
    C --> D[IR Engine]
    D --> E[CFG Engine]
    D --> F[Data Flow Engine]
    E --> G[Type Inference Engine]
    F --> G
    D --> G
    G --> H[Java Semantic Recovery]
    H --> I[Java AST Engine]
    I --> J[Source Generator]
```

## 4.2 输入

- Class Metadata。
- Constant Pool。
- Field Descriptor。
- Method Descriptor。
- Local Variable Metadata。
- StackMapTable。
- IR。
- CFG。
- DFG。
- SSA Values。
- Phi Nodes。
- Operation Semantics。
- Method Invocation Metadata。
- Type Hierarchy Information。
- Generic Signature。
- Annotation Metadata。

## 4.3 输出

- Type Facts。
- Type Constraints。
- Constraint Graph。
- Recovered Types。
- Type Hierarchy Relations。
- Type Merge Results。
- Generic Type Candidates。
- Nullability Facts。
- Type Conflict Diagnostics。
- Type Confidence。
- Type Analysis Status。

## 4.4 引擎边界

Type Inference Engine 不依赖：

- GUI。
- CLI。
- Agent Skill。
- SQLite。
- Workspace。
- 文件系统。
- 网络。
- JVM Runtime。
- JDK。
- 外部反编译器。

---

# 5. 类型推断总体架构

## 5.1 模块划分

| 模块 | 职责 |
|---|---|
| Type Model | 类型结构及身份 |
| Type Registry | 类型对象注册 |
| Type Extractor | 提取已有类型信息 |
| Type Constraint Generator | 生成类型约束 |
| Constraint Graph | 建立约束关系 |
| Constraint Propagator | 类型传播 |
| Constraint Solver | 约束求解 |
| Type Merge Engine | 类型合并 |
| Primitive Inference | 基础类型推断 |
| Reference Inference | 引用类型推断 |
| Array Inference | 数组类型推断 |
| Hierarchy Engine | 类型层次关系 |
| Generic Recovery | 泛型恢复 |
| Nullability Analyzer | Null 可能性分析 |
| Type Confidence | 置信度评估 |
| Type Validator | 类型结果验证 |
| Diagnostics | 类型问题记录 |
| Incremental Inference | 局部重新推断 |

## 5.2 推断流程

```mermaid
flowchart TD
    A[IR / CFG / DFG] --> B[Type Information Extraction]
    B --> C[Initial Type Facts]
    C --> D[Constraint Generation]
    D --> E[Constraint Graph]
    E --> F[Constraint Propagation]
    F --> G[Constraint Solver]
    G --> H{Converged?}
    H -->|No| F
    H -->|Yes| I[Type Resolution]
    I --> J[Type Validation]
    J --> K[Confidence Assessment]
    K --> L[Recovered Type Result]
```

## 5.3 推断阶段

| 阶段 | 内容 |
|---|---|
| Stage 1 | 已知类型提取 |
| Stage 2 | 初始类型事实建立 |
| Stage 3 | 类型约束生成 |
| Stage 4 | Constraint Graph 构建 |
| Stage 5 | 约束传播 |
| Stage 6 | 类型求解 |
| Stage 7 | 类型合并 |
| Stage 8 | 冲突处理 |
| Stage 9 | 类型验证 |
| Stage 10 | 置信度评估 |
| Stage 11 | 输出类型结果 |

---

# 6. Type Model

## 6.1 类型结构

```text
Type
├── Primitive
│   ├── Boolean
│   ├── Byte
│   ├── Char
│   ├── Short
│   ├── Int
│   ├── Long
│   ├── Float
│   └── Double
├── Reference
│   ├── Class
│   ├── Interface
│   ├── Enum
│   ├── Annotation
│   └── Record
├── Array
├── Generic
├── Type Variable
├── Wildcard
├── Null
├── Void
├── Never
├── Unknown
├── Conflict
└── Inferred
```

## 6.2 Primitive Type

```text
Primitive Type
├── Boolean
├── Byte
├── Char
├── Short
├── Int
├── Long
├── Float
└── Double
```

Primitive 类型必须区分：

- JVM Computational Type。
- Java Source Primitive Type。
- IR Primitive Type。
- Primitive Conversion。
- Primitive Promotion。

## 6.3 Reference Type

```text
Reference Type
├── Class Type
├── Interface Type
├── Enum Type
├── Annotation Type
├── Record Type
├── Generic Reference Type
└── Unknown Reference Type
```

## 6.4 Array Type

Array Type 必须支持：

- Component Type。
- Dimensions。
- Primitive Array。
- Reference Array。
- Nested Array。
- Unknown Component Type。

## 6.5 Unknown Type

Unknown Type 表示当前分析阶段无法确定类型。

Unknown 必须包含原因：

```text
UnknownType
├── MissingInformation
├── UnsupportedOperation
├── UnresolvedReference
├── ConflictingConstraints
├── IncompleteAnalysis
└── ResourceLimit
```

Unknown 不等于 Java Object。

不能将所有未知引用类型强制推断为 `java.lang.Object`。

---

# 7. JVM Verification Type

## 7.1 定义

JVM Verification Type 表示 JVM 验证及 StackMapFrame 中使用的类型信息。

Verification Type 是类型推断的重要来源，但不是 Java Source Type 的完整表达。

## 7.2 Verification Type 分类

| Verification Type | Java Source 对应可能性 |
|---|---|
| Integer | int、boolean、byte、short、char |
| Float | float |
| Long | long |
| Double | double |
| Null | 任意 Reference Type |
| Object | Class、Interface、Array |
| Uninitialized | 构造阶段对象 |
| UninitializedThis | 构造方法中的 this |
| Top | 不可用或占位状态 |

## 7.3 Integer 类型歧义

JVM 将部分 Java Primitive Types 统一表示为 Integer Verification Type。

因此：

```text
JVM Integer
├── Java int
├── Java boolean
├── Java byte
├── Java short
└── Java char
```

仅凭 Verification Type 无法确定最终 Java Primitive Type。

需要结合：

- Method Descriptor。
- Field Descriptor。
- Operation Semantics。
- Branch Conditions。
- Conversion Instructions。
- API Signatures。
- Constant Metadata。
- Local Variable Metadata。
- Data Flow Constraints。

## 7.4 Verification Type 使用规则

- 作为基础类型事实。
- 作为约束来源。
- 不直接作为最终 Java Type。
- 不覆盖其他更精确的类型事实。
- Uninitialized 状态必须单独保留。
- Top 不得直接转换为 Java Object。

---

# 8. IR Type

## 8.1 定义

IR Type 是 Classveil 内部计算及语义分析使用的类型抽象。

IR Type 应表达：

- Operation 输入类型。
- Operation 输出类型。
- Value 类型。
- Stack 类型。
- Local 类型。
- Reference 类型。
- Array 类型。
- 类型约束。
- 类型未知状态。

## 8.2 IR Type 与 Java Source Type

```mermaid
flowchart TD
    A[JVM Verification Type] --> D[IR Type]
    B[Method Descriptor] --> D
    C[Field Descriptor] --> D
    D --> E[Type Constraints]
    E --> F[Java Source Type Recovery]
```

## 8.3 IR Type 要求

- 不强制携带 Java Variable Name。
- 不强制携带源码声明。
- 支持未知类型。
- 支持类型冲突。
- 支持引用层次信息。
- 支持 Primitive 与 Reference。
- 支持 Array。
- 支持 Generic Candidate。
- 支持 Type Confidence。
- 支持类型更新及传播。

---

# 9. Java Source Type

## 9.1 定义

Java Source Type 表示最终源码恢复所使用的类型信息。

## 9.2 类型分类

| 类别 | 示例 |
|---|---|
| Primitive | `int` |
| Reference | `String` |
| Class | `ArrayList` |
| Interface | `List` |
| Array | `int[]` |
| Generic | `List<String>` |
| Type Variable | `T` |
| Wildcard | `? extends Number` |
| Void | `void` |
| Null | Null Type |
| Unknown | 未确定类型 |

## 9.3 Source Type 恢复原则

- 优先使用明确的 Descriptor。
- 优先使用完整 Generic Signature。
- 使用 Operation 推断。
- 使用 DFG 传播。
- 使用 CFG Merge。
- 使用 Type Hierarchy。
- 使用 API Signature。
- 使用 Method Context。
- 使用可恢复的源码信息。
- 不得因源码表达偏好而改变真实语义。

---

# 10. Type Constraint

## 10.1 定义

Type Constraint 表示对一个或多个 Type 之间关系的约束。

类型推断不应仅依赖局部规则，而应将类型信息转化为可求解约束。

## 10.2 Constraint 分类

| Constraint | 说明 |
|---|---|
| Equality | 类型相等 |
| Subtype | 子类型关系 |
| Supertype | 父类型关系 |
| Assignable | 可赋值关系 |
| Conversion | 类型转换 |
| Arithmetic | 算术运算约束 |
| Comparison | 比较约束 |
| Invocation | 方法调用约束 |
| Return | 返回类型约束 |
| Field | 字段访问约束 |
| Array | 数组约束 |
| Merge | 多路径合并约束 |
| Generic | 泛型约束 |
| Nullability | Null 约束 |

## 10.3 Constraint Structure

```text
Type Constraint
├── Constraint ID
├── Left Type
├── Constraint Kind
├── Right Type
├── Source Operation
├── Source Value
├── Bytecode Offset
├── Constraint Origin
├── Confidence
└── Resolution Status
```

## 10.4 Constraint Examples

### Equality

\[
T_a=T_b
\]

### Subtype

\[
T_a <: T_b
\]

### Assignability

\[
T_{source}\rightarrow T_{target}
\]

### Array Component

\[
T_{array}=Array(T_{component})
\]

### Invocation

\[
T_{receiver}\text{ invokes }M
\]

### Return

\[
T_{expression}\rightarrow T_{return}
\]

---

# 11. Constraint Generation

## 11.1 定义

Constraint Generation 根据 IR Operation、Descriptor、CFG、DFG、SSA 及已有类型信息生成类型约束。

## 11.2 输入来源

```text
Constraint Sources
├── Constant
├── Local Variable
├── Parameter
├── Field Access
├── Array Operation
├── Arithmetic Operation
├── Comparison
├── Conversion
├── Invocation
├── Return
├── Phi
├── Branch
├── Allocation
├── Exception
└── Generic Metadata
```

## 11.3 Operation Constraint Mapping

| Operation | 约束 |
|---|---|
| Constant | Constant Type Fact |
| Load | Value 与 Local State 关联 |
| Store | Value 与 Local Definition 关联 |
| Arithmetic | Numeric Constraint |
| Compare | Compatible Type Constraint |
| Convert | Source / Target Conversion |
| Invoke | Receiver / Arguments / Return |
| Field Read | Receiver 与 Field Type |
| Field Write | Value 与 Field Type |
| Array Read | Array Component Type |
| Array Write | Component 与 Value |
| Return | Expression 与 Return Descriptor |
| Phi | Input Type Merge |
| Branch | Condition Type Constraint |
| New | Allocation Type Fact |

## 11.4 Constraint Source

每条 Constraint 必须保存来源：

- Bytecode Offset。
- IR Operation ID。
- Value ID。
- CFG Block ID。
- Metadata Source。
- Inference Rule ID。

---

# 12. Constraint Graph

## 12.1 定义

Constraint Graph 表示 Type Variables、Type Facts 与 Constraint Relations 的关系图。

## 12.2 图模型

\[
TG=(T,C)
\]

其中：

- \(T\)：Type Variable / Type Node。
- \(C\)：Constraint Edge。

## 12.3 Graph Structure

```mermaid
flowchart TD
    A[Type Variable A] -->|Equality| B[Type Variable B]
    B -->|Subtype| C[Type Variable C]
    D[Known Type String] -->|Assignable| B
    E[Known Type Object] -->|Supertype| C
```

## 12.4 Constraint Graph 要求

- Node Identity 唯一。
- Edge 类型明确。
- Constraint Source 可追踪。
- 支持增量更新。
- 支持冲突定位。
- 支持求解分区。
- 支持可视化。
- 支持局部查询。

---

# 13. Constraint Propagation

## 13.1 定义

Constraint Propagation 是将已知类型事实传播到相关 Value、Operation 及其他 Type Variable 的过程。

## 13.2 传播方向

- Forward。
- Backward。
- Bidirectional。

## 13.3 示例

```mermaid
flowchart LR
    A[Known Type: int] --> B[Arithmetic Constraint]
    C[Unknown Type] --> B
    B --> D[Result Type: int]
    D --> E[Return Constraint]
    E --> F[Recovered Return Type]
```

## 13.4 传播规则

- Known Type 向相邻 Constraint 传播。
- Constraint Resolution 更新 Type Variable。
- Type Change 触发相关 Constraint 重求。
- Conflict 传播时不得被隐藏。
- Unknown 传播应具有保守语义。
- 无变化时停止传播。

## 13.5 Propagation Budget

- 最大传播次数。
- 最大 Constraint 数量。
- 最大 Graph Node 数量。
- 最大推断深度。
- Cancellation Token。

---

# 14. Constraint Solver

## 14.1 定义

Constraint Solver 根据类型约束及类型关系，计算满足约束的 Type State。

## 14.2 Solver 组成

```text
Constraint Solver
├── Constraint Index
├── Worklist
├── Type Variable State
├── Constraint Evaluator
├── Propagation Engine
├── Type Merge Engine
├── Conflict Resolver
├── Convergence Detector
└── Result Builder
```

## 14.3 求解过程

```mermaid
flowchart TD
    A[Constraint Graph] --> B[Initialize Type Variables]
    B --> C[Worklist]
    C --> D[Evaluate Constraint]
    D --> E[Update Type State]
    E --> F{Changed?}
    F -->|Yes| G[Enqueue Related Constraints]
    G --> C
    F -->|No| H{Worklist Empty?}
    H -->|No| C
    H -->|Yes| I[Converged]
    I --> J[Resolve Type]
    J --> K[Validate]
```

## 14.4 Solver 要求

- 不得依赖固定单次扫描。
- 支持迭代传播。
- 支持多种 Constraint。
- 支持冲突。
- 支持 Unknown。
- 支持 Partial Result。
- 支持取消。
- 支持资源限制。
- 支持确定性结果。
- 支持增量求解。

---

# 15. Type Merge

## 15.1 定义

Type Merge 用于合并来自不同计算路径、不同 Definition 或不同 Constraint 的类型信息。

## 15.2 Merge 场景

- CFG Branch Merge。
- Phi Node。
- SSA Value。
- Reaching Definitions。
- Method Return Paths。
- Exception Paths。
- Generic Candidates。
- Reference Hierarchy。

## 15.3 Primitive Merge

```text
int + int       → int
byte + byte     → 根据 Operation 语义推断
int + long      → 结合 Operation 规则推断
int + float     → 结合 Operation 规则推断
```

不能仅依赖输入类型做统一合并，必须根据实际 Operation Semantics 判断。

## 15.4 Reference Merge

```text
String + String       → String
ArrayList + List     → 可能为 List
Dog + Animal         → 可能为 Animal
Dog + Cat           → Common Supertype Candidate
```

Reference Merge 必须结合 Type Hierarchy。

## 15.5 Merge Result

```text
Merge Result
├── Exact Type
├── Common Supertype
├── Candidate Set
├── Unknown
├── Conflict
└── Incomplete
```

## 15.6 Merge Constraints

- 不得任意选择某一个输入类型。
- 不得将所有 Reference 强制合并为 Object。
- 优先保留更精确的合法公共类型。
- 接口关系必须参与分析。
- 多个合理候选允许保留 Candidate Set。
- Type Hierarchy 不完整时必须降低可靠性。

---

# 16. Primitive Type Inference

## 16.1 推断对象

```text
Primitive Inference
├── Boolean
├── Byte
├── Char
├── Short
├── Int
├── Long
├── Float
└── Double
```

## 16.2 信息来源

- Constant Pool。
- Method Descriptor。
- Field Descriptor。
- Conversion Instructions。
- Arithmetic Instructions。
- Comparison Instructions。
- Return Instructions。
- API Signature。
- Local Variable Metadata。
- Operation Constraints。

## 16.3 Primitive Conversion

必须支持：

- Widening Primitive Conversion。
- Narrowing Primitive Conversion。
- Numeric Promotion。
- Cast。
- Boolean Context。
- Byte / Short / Char / Int 相关语义。
- Primitive to Reference Boxing。
- Reference to Primitive Unboxing。

## 16.4 推断规则

- Descriptor 是强类型事实。
- Conversion Instruction 是强类型约束。
- Arithmetic Operation 结合 JVM 语义及 Java 表达式规则推断。
- Branch Condition 必须结合操作语义推断。
- Integer Verification Type 不能直接推断为 int。
- 无法确定 Primitive Source Type 时保留 Candidate Set。

---

# 17. Reference Type Inference

## 17.1 定义

Reference Type Inference 用于恢复 Class、Interface、Enum、Record、Annotation 及其他 Reference 类型。

## 17.2 信息来源

- Constant Pool Class Reference。
- Method Descriptor。
- Field Descriptor。
- Allocation。
- Field Access。
- Invocation。
- Cast。
- Array。
- Exception Handler。
- Generic Signature。
- Type Hierarchy。

## 17.3 Receiver Inference

Method Invocation Receiver 必须分析：

- Receiver Value Type。
- Declared Method Owner。
- Invocation Kind。
- Inheritance。
- Interface Dispatch。
- Cast。
- Receiver Merge。

## 17.4 Reference Resolution

```text
Reference Resolution
├── Exact Class
├── Exact Interface
├── Known Supertype
├── Common Supertype
├── Candidate Types
├── Unknown Reference
└── Unresolved Reference
```

## 17.5 Reference Constraints

- 不得将 Method Owner 无条件视为 Receiver 的精确类型。
- Method Owner 可能是声明类型，而非实际类型。
- Virtual Dispatch 不代表 Receiver 必然为某具体实现类。
- Interface Method Invocation 必须考虑接口类型。
- Cast Type 作为显式约束。
- Unknown Reference 必须保留不确定性。

---

# 18. Array Type Inference

## 18.1 定义

Array Type Inference 用于恢复数组类型、维度及 Component Type。

## 18.2 Array Model

```text
Array Type
├── Dimension
├── Component Type
├── Element Type
├── Allocation Type
├── Load Constraint
├── Store Constraint
└── Array Merge
```

## 18.3 Array Operations

| Operation | 约束 |
|---|---|
| Array Allocation | 建立 Array Type |
| Array Load | Element Type 推断 |
| Array Store | Element Type Compatibility |
| Array Length | Array Reference Constraint |
| Multi-Dimensional Allocation | Dimension Constraints |
| Array Cast | Explicit Array Type |
| Array Merge | Component Type Merge |

## 18.4 Array Merge

例如：

```text
String[] + Integer[]
```

不能简单推断为：

```text
Object[]
```

必须考虑 Java 数组协变规则、类型层次及具体分析场景。

若无法确定最精确公共数组类型，可以保留：

- Candidate Array Type。
- Common Supertype。
- Unknown Array Component。

---

# 19. Type Hierarchy Engine

## 19.1 定义

Type Hierarchy Engine 用于建立 Class、Interface 与其他 Reference Type 之间的继承及实现关系。

## 19.2 关系

```mermaid
flowchart TD
    A[Object] --> B[Base Class]
    B --> C[Sub Class]
    D[Interface A] -.-> C
    E[Interface B] -.-> C
```

## 19.3 Hierarchy Metadata

```text
Type Hierarchy
├── Type ID
├── Superclass
├── Interfaces
├── Children
├── Implementors
├── Generic Signature
├── Resolution Status
└── Source Metadata
```

## 19.4 Hierarchy Operations

- Is Subtype。
- Is Supertype。
- Common Supertype。
- Common Interface。
- Assignability。
- Inheritance Path。
- Interface Resolution。
- Candidate Set。

## 19.5 Resolution Sources

- Current Class。
- Class Metadata。
- Parsed Class Files。
- Project Workspace。
- Imported Archive。
- Known JDK API Metadata。
- External Dependency Metadata。

## 19.6 Hierarchy Incomplete

Classveil 不要求所有外部依赖都存在。

如果父类或接口信息缺失：

- 保留已知关系。
- 标记 Incomplete。
- 允许局部推断。
- 不得伪造继承链。
- 不得自动把缺失类型转换为 Object 以掩盖信息缺失。

---

# 20. Generic Type Recovery

## 20.1 定义

Generic Type Recovery 用于恢复 Java 泛型信息。

Java Generics 通常通过 Type Erasure 实现。部分泛型信息可以通过 Signature Attribute 保留，但运行时类型信息可能不完整。

## 20.2 信息来源

- Signature Attribute。
- Generic Class Declaration。
- Generic Method Declaration。
- Generic Field。
- Generic Superclass。
- Generic Interface。
- Method Invocation Context。
- API Metadata。
- Type Constraints。

## 20.3 Generic Type Model

```text
Generic Type
├── Parameterized Type
├── Type Variable
├── Wildcard
├── Upper Bound
├── Lower Bound
├── Generic Array
├── Raw Type
└── Unknown Generic
```

## 20.4 示例

```java
List<String>
Map<String, Integer>
T
T extends Number
? extends Number
? super Integer
```

## 20.5 Generic Recovery Strategy

```mermaid
flowchart TD
    A[Generic Metadata] --> B[Signature Parsing]
    B --> C[Generic Type Model]
    C --> D[Constraint Generation]
    E[Call Context] --> D
    F[Type Hierarchy] --> D
    D --> G[Generic Constraint Solver]
    G --> H[Recovered Generic Type]
```

## 20.6 Recovery Priority

1. Explicit Signature。
2. Declared Generic Metadata。
3. Known API Generic Signature。
4. Contextual Constraint。
5. DFG Propagation。
6. Hierarchy Inference。
7. Candidate Recovery。
8. Unknown。

## 20.7 Generic Recovery Constraints

- 不得根据方法名猜测泛型。
- 不得根据变量名猜测泛型。
- Raw Type 必须保留。
- Type Erasure 必须显式处理。
- Missing Signature 不得伪造。
- Generic Candidate 必须标记推断来源。
- Generic Inference 与 Java AST 表达能力保持分离。

---

# 21. Nullability Analysis

## 21.1 定义

Nullability Analysis 用于分析 Reference Value 是否可能为 Null。

Nullability 并非 Java Reference Type 的完整类型，但它是源码恢复与表达式分析的重要事实。

## 21.2 状态模型

```text
Nullability
├── NonNull
├── Nullable
├── NullOnly
├── Unknown
└── Conflict
```

## 21.3 信息来源

- ACONST_NULL。
- Allocation。
- Method Return。
- Field Read。
- Parameter。
- Branch Condition。
- Null Comparison。
- Cast。
- Phi。
- Annotation。
- Known API Metadata。

## 21.4 Null Merge

| Input A | Input B | Merge |
|---|---|---|
| NonNull | NonNull | NonNull |
| NonNull | NullOnly | Nullable |
| NonNull | Unknown | Unknown / Partial |
| Nullable | NonNull | Nullable |
| NullOnly | NullOnly | NullOnly |
| Unknown | Unknown | Unknown |

## 21.5 Nullability Constraints

- Null 仅适用于 Reference。
- Primitive 不允许 Null。
- Unknown 必须保留。
- Nullability 不得替代 Reference Type。
- 缺少 Nullness Annotation 不等于 NonNull。
- Nullability 结果必须记录推断来源。

---

# 22. Type Confidence

## 22.1 定义

Type Confidence 用于表达推断结果的可靠性。

它不是概率，除非 Classveil 未来建立了具有统计校准依据的概率模型。

## 22.2 Confidence Levels

| Level | 名称 | 说明 |
|---|---|---|
| C0 | Unknown | 无法确定 |
| C1 | Weak | 弱推断 |
| C2 | Candidate | 有候选依据 |
| C3 | Supported | 多个分析事实支持 |
| C4 | Strong | 强约束推断 |
| C5 | Exact | 明确类型事实 |

## 22.3 Confidence Sources

- Descriptor。
- Signature。
- Constant。
- Bytecode Instruction。
- Operation Semantics。
- DFG。
- CFG。
- Type Hierarchy。
- API Metadata。
- Local Variable Metadata。
- Generic Metadata。
- Contextual Constraints。

## 22.4 Confidence Evaluation

Confidence 不得仅通过累加来源数量获得。

必须考虑：

- 来源是否独立。
- 是否存在冲突。
- 是否存在 Unknown。
- 分析是否完整。
- 约束是否精确。
- 推断是否依赖缺失类型。
- 类型是否经过合法 Merge。

## 22.5 Confidence Propagation

弱类型信息传播后，不应自动成为强类型事实。

例如：

```text
Weak Candidate
    ↓
Arithmetic Constraint
    ↓
Supported Candidate
```

只有当新约束具有明确语义依据时，才能提升可靠性等级。

---

# 23. Type Conflict

## 23.1 定义

Type Conflict 表示多个类型事实无法在当前约束体系下得到一致解释。

## 23.2 Conflict 分类

| 类型 | 说明 |
|---|---|
| Primitive Conflict | Primitive 类型矛盾 |
| Reference Conflict | Reference 类型关系矛盾 |
| Constraint Conflict | Constraint 无法满足 |
| Hierarchy Conflict | 继承信息矛盾 |
| Merge Conflict | Merge 无法确定 |
| Metadata Conflict | Metadata 互相冲突 |
| Analysis Conflict | 分析不完整引发矛盾 |

## 23.3 Conflict Handling

- 保留冲突来源。
- 不直接选择任意一方。
- 支持局部隔离。
- 支持降级为 Candidate。
- 支持 Unknown。
- 输出 Diagnostic。
- 允许其他类型推断继续运行。

---

# 24. Type Inference 与 Data Flow 协作

## 24.1 协作模型

```mermaid
flowchart TD
    A[DFG] --> B[Type Inference]
    C[Definition] --> B
    D[Use] --> B
    E[Phi] --> B
    B --> F[Type Constraint]
    F --> G[Constraint Propagation]
    G --> H[Updated Type Facts]
    H --> I[DFG Type Annotation]
```

## 24.2 Value Type Propagation

Type Inference 可以沿 DFG 传播类型信息。

例如：

```text
Value A: int
    ↓
Add
    ↓
Value B: inferred int
    ↓
Multiply
    ↓
Value C: inferred int
```

## 24.3 Data Flow Integration

- Definition Type 参与推断。
- Use Constraints 参与推断。
- Reaching Definitions 提供变量来源。
- Phi 提供多路径类型合并。
- Provenance 提供类型来源。
- Live Variable Analysis 可辅助变量范围识别。
- DFG 不直接决定最终 Java Type。

---

# 25. Type Inference 与 CFG 协作

## 25.1 CFG Merge

CFG 分支汇合处可能产生不同类型。

```mermaid
flowchart TD
    A[Branch] --> B[Path A: Value Type A]
    A --> C[Path B: Value Type B]
    B --> D[Merge]
    C --> D
    D --> E[Type Merge]
```

## 25.2 Merge Constraints

- CFG Merge 必须建立类型关系。
- Phi Input 必须分别记录来源。
- Merge 不得丢失路径来源。
- Exception Edge 参与分析时必须保留异常路径。
- Irreducible CFG 不应破坏类型推断。
- CFG 不完整时降低 Confidence。

---

# 26. Type Inference 与 SSA 协作

## 26.1 SSA Integration

SSA Value 为 Type Inference 提供明确的 Definition Identity。

```mermaid
flowchart TD
    A[Value v1: Type A] --> C[Phi]
    B[Value v2: Type B] --> C
    C --> D[Value v3: Merged Type]
```

## 26.2 SSA Type Constraints

- 每个 SSA Value 具有独立 Type Variable。
- Phi Node 产生 Merge Constraint。
- Operation 产生 Operand Constraints。
- Return 产生 Return Constraint。
- Invocation 产生 Parameter Constraint。
- Cast 产生明确 Type Constraint。

## 26.3 SSA 非强制

SSA 不是 Type Inference 的必要前提。

Type Inference 必须兼容：

- Bytecode-Aligned IR。
- Control Flow IR。
- SSA IR。
- Semantic Recovery IR。

当 SSA 不可用时，允许使用 Definition / Use 及 CFG 数据流进行推断。

---

# 27. Type Inference 与 Java Semantic Recovery

## 27.1 协作定位

Type Inference 提供类型事实。

Java Semantic Recovery 负责结合：

- Type Facts。
- Data Flow。
- Control Flow。
- Operation Semantics。
- Java Language Semantics。

恢复 Java 层语义。

## 27.2 输出协作

```mermaid
flowchart TD
    A[Type Inference] --> B[Type Facts]
    C[Data Flow] --> D[Value Relations]
    E[Control Flow] --> F[Path Relations]
    G[JVM Semantics] --> H[Operation Semantics]
    B --> I[Java Semantic Recovery]
    D --> I
    F --> I
    H --> I
    I --> J[Semantic Expressions]
```

## 27.3 Semantic Recovery 约束

- Type Inference 不直接生成 Java Expression。
- Type Inference 不决定变量命名。
- Type Inference 不决定代码格式。
- Type Inference 不直接生成 AST。
- Type Inference 不直接输出 Java Source。

---

# 28. Incremental Type Inference

## 28.1 失效原因

- IR Operation 修改。
- Value 修改。
- CFG 修改。
- DFG 修改。
- Phi 修改。
- Descriptor 修改。
- Signature 修改。
- Type Hierarchy 修改。
- API Metadata 修改。
- Generic Constraint 修改。

## 28.2 失效流程

```mermaid
flowchart TD
    A[Change Event] --> B[Change Classification]
    B --> C[Affected Constraints]
    C --> D[Related Type Variables]
    D --> E[Invalidate Solver State]
    E --> F[Recompute]
    F --> G[Validate]
    G --> H[Updated Type Result]
```

## 28.3 Incremental Constraints

- Constraint 必须具有唯一 ID。
- Constraint 必须记录依赖。
- Type Variable 更新必须传播。
- 缓存绑定 IR Version。
- 缓存绑定 Hierarchy Version。
- 不确定影响范围时允许全方法推断。
- 不允许使用过期类型结果。

---

# 29. Error Handling

## 29.1 错误分类

| 错误 | 处理 |
|---|---|
| Missing Type Fact | Unknown |
| Unsupported Operation | Unknown Constraint |
| Invalid Constraint | Diagnostic |
| Constraint Conflict | Conflict State |
| Missing Hierarchy | Partial Result |
| Missing Signature | Generic Recovery Limited |
| Incomplete DFG | Partial Inference |
| Solver Budget Exceeded | Incomplete |
| Non-Convergence | Incomplete |
| Invalid IR | Restricted Inference |

## 29.2 Recovery Principles

- 保留已确认类型事实。
- 保留冲突信息。
- 保留类型候选。
- 不伪造确定类型。
- 不静默覆盖冲突。
- 支持局部恢复。
- 支持 Partial Result。
- 允许后续分析重新推断。

---

# 30. Performance & Resource Limits

## 30.1 Metrics

- Type Variable Count。
- Constraint Count。
- Constraint Graph Size。
- Solver Iterations。
- Propagation Count。
- Type Merge Count。
- Hierarchy Lookup Count。
- Generic Resolution Depth。
- Conflict Count。
- Analysis Time。
- Memory Usage。

## 30.2 Limits

- Maximum Type Variables。
- Maximum Constraints。
- Maximum Solver Iterations。
- Maximum Propagation Depth。
- Maximum Hierarchy Depth。
- Maximum Generic Depth。
- Maximum Candidate Count。
- Maximum Memory Budget。
- Cancellation Token。

## 30.3 Optimization Principles

- Constraint Index。
- Type Variable Index。
- Worklist Solver。
- Constraint Deduplication。
- Hierarchy Cache。
- Incremental Solving。
- Lazy Generic Resolution。
- Lazy Provenance。
- Candidate Set Limits。
- Method-Level Analysis Isolation。

---

# 31. Rust Module Architecture

```text
classveil-type-inference/
├── src/
│   ├── lib.rs
│   ├── model/
│   │   ├── mod.rs
│   │   ├── type_id.rs
│   │   ├── type_kind.rs
│   │   ├── primitive.rs
│   │   ├── reference.rs
│   │   ├── array.rs
│   │   ├── generic.rs
│   │   ├── unknown.rs
│   │   └── nullability.rs
│   ├── facts/
│   │   ├── mod.rs
│   │   ├── type_fact.rs
│   │   ├── fact_origin.rs
│   │   └── confidence.rs
│   ├── constraints/
│   │   ├── mod.rs
│   │   ├── constraint.rs
│   │   ├── constraint_kind.rs
│   │   ├── constraint_graph.rs
│   │   ├── generator.rs
│   │   └── registry.rs
│   ├── solver/
│   │   ├── mod.rs
│   │   ├── solver.rs
│   │   ├── worklist.rs
│   │   ├── propagation.rs
│   │   ├── resolution.rs
│   │   └── convergence.rs
│   ├── merge/
│   │   ├── mod.rs
│   │   ├── primitive_merge.rs
│   │   ├── reference_merge.rs
│   │   └── array_merge.rs
│   ├── inference/
│   │   ├── mod.rs
│   │   ├── primitive.rs
│   │   ├── reference.rs
│   │   ├── array.rs
│   │   ├── generic.rs
│   │   └── invocation.rs
│   ├── hierarchy/
│   │   ├── mod.rs
│   │   ├── type_hierarchy.rs
│   │   ├── subtype.rs
│   │   └── common_supertype.rs
│   ├── nullability/
│   │   ├── mod.rs
│   │   ├── state.rs
│   │   └── analyzer.rs
│   ├── validation/
│   │   ├── mod.rs
│   │   └── validator.rs
│   ├── diagnostics/
│   │   ├── mod.rs
│   │   └── diagnostic.rs
│   ├── incremental/
│   │   ├── mod.rs
│   │   └── invalidation.rs
│   └── context/
│       ├── mod.rs
│       └── inference_context.rs
└── tests/
```

---

# 32. Testing Strategy

## 32.1 Type Model Tests

- Primitive。
- Reference。
- Array。
- Generic。
- Type Variable。
- Wildcard。
- Unknown。
- Conflict。
- Nullability。

## 32.2 Constraint Tests

- Equality。
- Subtype。
- Assignability。
- Conversion。
- Arithmetic。
- Invocation。
- Return。
- Field。
- Array。
- Phi。
- Generic。

## 32.3 Primitive Tests

- Integer Ambiguity。
- Numeric Promotion。
- Conversion。
- Boolean Context。
- Cast。
- Boxing。
- Unboxing。

## 32.4 Reference Tests

- Exact Class。
- Interface。
- Subtype。
- Supertype。
- Common Supertype。
- Receiver。
- Virtual Invocation。
- Missing Hierarchy。

## 32.5 Array Tests

- Primitive Array。
- Reference Array。
- Multi-Dimensional Array。
- Array Load。
- Array Store。
- Array Merge。
- Unknown Component。

## 32.6 Generic Tests

- Generic Signature。
- Raw Type。
- Type Variable。
- Upper Bound。
- Lower Bound。
- Wildcard。
- Generic Array。
- Missing Signature。
- Erasure。

## 32.7 Solver Tests

- Single Constraint。
- Multiple Constraints。
- Propagation。
- Merge。
- Conflict。
- Convergence。
- Non-Convergence。
- Budget Exceeded。
- Cancellation。
- Incremental Update。

## 32.8 Confidence Tests

- Exact Descriptor。
- Strong Constraint。
- Multiple Independent Evidence。
- Weak Candidate。
- Conflicting Facts。
- Incomplete Analysis。
- Unknown。

---

# 33. Architecture Decision Records

| ADR | 决策 | 状态 |
|---|---|---|
| TYPE-ADR-001 | JVM Verification Type、IR Type、Java Source Type 分离 | Accepted |
| TYPE-ADR-002 | Type Inference 采用 Constraint-Based Architecture | Accepted |
| TYPE-ADR-003 | Constraint Graph 独立建模 | Accepted |
| TYPE-ADR-004 | Constraint Propagation 采用 Worklist | Accepted |
| TYPE-ADR-005 | Constraint Solver 支持增量求解 | Accepted |
| TYPE-ADR-006 | Type Merge 独立组件 | Accepted |
| TYPE-ADR-007 | Unknown Type 显式表达 | Accepted |
| TYPE-ADR-008 | Type Conflict 显式表达 | Accepted |
| TYPE-ADR-009 | Primitive Inference 独立分析 | Accepted |
| TYPE-ADR-010 | Reference Inference 独立分析 | Accepted |
| TYPE-ADR-011 | Array Type 独立建模 | Accepted |
| TYPE-ADR-012 | Type Hierarchy 独立组件 | Accepted |
| TYPE-ADR-013 | Generic Recovery 独立组件 | Accepted |
| TYPE-ADR-014 | Nullability 独立分析 | Accepted |
| TYPE-ADR-015 | Type Confidence 非概率化 | Accepted |
| TYPE-ADR-016 | Type Inference 不直接生成 AST | Accepted |
| TYPE-ADR-017 | 初期以方法级推断为主 | Accepted |
| TYPE-ADR-018 | 推断结果保留来源 | Accepted |
| TYPE-ADR-019 | 推断结果支持 Candidate Set | Accepted |
| TYPE-ADR-020 | 资源受限推断 | Accepted |

---

# 34. Acceptance Criteria

- [x] Type Inference Engine 定位明确。
- [x] 三层类型体系明确。
- [x] Type Model 明确。
- [x] JVM Verification Type 明确。
- [x] IR Type 明确。
- [x] Java Source Type 明确。
- [x] Type Constraint 明确。
- [x] Constraint Generation 明确。
- [x] Constraint Graph 明确。
- [x] Constraint Propagation 明确。
- [x] Constraint Solver 明确。
- [x] Type Merge 明确。
- [x] Primitive Type Inference 明确。
- [x] Reference Type Inference 明确。
- [x] Array Type Inference 明确。
- [x] Type Hierarchy Engine 明确。
- [x] Generic Type Recovery 明确。
- [x] Nullability Analysis 明确。
- [x] Type Confidence 明确。
- [x] Type Conflict 明确。
- [x] Data Flow 协作明确。
- [x] CFG 协作明确。
- [x] SSA 协作明确。
- [x] Java Semantic Recovery 协作明确。
- [x] Incremental Inference 明确。
- [x] Error Handling 明确。
- [x] Performance Limits 明确。
- [x] Rust Module Architecture 明确。
- [x] Testing Strategy 明确。

---

# 35. 后续规范

下一规范：

**JRX-CORE-009《Java 语义恢复架构规范》**

重点设计：

1. Java Semantic Recovery Engine 定位。
2. Semantic Recovery Pipeline。
3. Bytecode-to-Semantic Mapping。
4. Expression Recovery。
5. Statement Recovery。
6. Variable Recovery。
7. Assignment Recovery。
8. Branch Recovery。
9. Loop Recovery。
10. Exception Semantic Recovery。
11. Method Invocation Recovery。
12. Object Construction Recovery。
13. Field / Array Semantic Recovery。
14. Semantic Confidence。
15. Recovery Conflict。
16. Semantic Region。
17. Semantic Simplification。
18. 与 IR、CFG、DFG、Type Inference 协作。

