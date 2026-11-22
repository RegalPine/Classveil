# JRX-CORE-009《Java 语义恢复架构规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-CORE-009 |
| 规范名称 | Java 语义恢复架构规范 |
| 产品 | Classveil |
| 规范系列 | JRX-CORE |
| 版本 | V1.0 |
| 状态 | 正式设计规范 |
| 技术语言 | Rust |
| 前置规范 | JRX-CORE-001 ～ JRX-CORE-008 |

---

# 1. 规范目的

建立 Classveil Java Semantic Recovery Engine（Java 语义恢复引擎），负责将 JVM 字节码、IR、CFG、DFG、类型推断及其他分析结果恢复为具有 Java 语言语义的程序结构。

Java Semantic Recovery 是 Classveil 从底层字节码分析向 Java 源码重建过渡的核心阶段。

本引擎将负责：

- Bytecode-to-Semantic Mapping。
- Expression Recovery。
- Statement Recovery。
- Variable Recovery。
- Assignment Recovery。
- Branch Recovery。
- Loop Recovery。
- Method Invocation Recovery。
- Object Construction Recovery。
- Field / Array Semantic Recovery。
- Exception Semantic Recovery。
- Semantic Region。
- Semantic Simplification。
- Recovery Conflict。
- Recovery Confidence。
- Semantic Validation。

本规范不直接定义最终 Java AST 的节点结构及源码输出格式，这些由 JRX-CORE-010、JRX-CORE-011 分别定义。

---

# 2. 设计目标

## 2.1 核心目标

| 目标 | 说明 |
|---|---|
| Semantic Mapping | 将 IR 转换为 Java 语义 |
| Expression Recovery | 恢复 Java 表达式 |
| Statement Recovery | 恢复 Java 语句 |
| Variable Recovery | 恢复变量语义 |
| Assignment Recovery | 恢复赋值结构 |
| Control Recovery | 恢复控制结构 |
| Loop Recovery | 恢复循环结构 |
| Invocation Recovery | 恢复方法调用 |
| Construction Recovery | 恢复对象构造 |
| Exception Recovery | 恢复异常处理结构 |
| Region Recovery | 识别语义区域 |
| Simplification | 消除非必要底层表达形式 |
| Confidence | 评估恢复可靠性 |
| Conflict Management | 管理语义冲突 |
| Source Mapping | 保留原始字节码位置 |

## 2.2 非目标

本引擎不直接负责：

- Java AST 的最终定义。
- Java Source Formatting。
- Java 文件生成。
- Java 编译。
- JVM 执行。
- 程序运行结果预测。
- 完整 Java Compiler Frontend。
- 跨方法完整程序语义分析。
- 任意复杂的符号执行。

---

# 3. Java Semantic Recovery 定位

## 3.1 核心架构关系

```mermaid
flowchart TD
    A[Class File] --> B[Bytecode Engine]
    B --> C[JVM Semantic Engine]
    C --> D[IR Engine]
    D --> E[CFG Engine]
    D --> F[Data Flow Engine]
    E --> G[Type Inference]
    F --> G
    E --> H[Semantic Recovery]
    F --> H
    G --> H
    D --> H
    H --> I[Java AST Engine]
    I --> J[Source Generator]
```

## 3.2 输入

- Bytecode Model。
- JVM Semantic Model。
- IR。
- CFG。
- DFG。
- SSA。
- Type Facts。
- Type Inference Result。
- Def-Use Chain。
- Use-Def Chain。
- Reaching Definitions。
- Live Variables。
- Value Provenance。
- Exception Table。
- Method Metadata。
- Field Metadata。
- Class Metadata。

## 3.3 输出

- Semantic Expression。
- Semantic Statement。
- Assignment Model。
- Variable Model。
- Condition Model。
- Branch Model。
- Loop Model。
- Invocation Model。
- Construction Model。
- Exception Semantic Model。
- Semantic Region。
- Recovery Diagnostics。
- Recovery Confidence。
- Source Mapping。

## 3.4 引擎边界

Java Semantic Recovery Engine 不依赖：

- Presentation Layer。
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

# 4. 语义恢复基本原则

## 4.1 不等于指令翻译

字节码翻译与语义恢复存在本质差异。

简单指令翻译：

```text
iload_1
iload_2
iadd
istore_3
```

只能得到低层操作。

语义恢复应尽可能恢复为：

```java
int result = a + b;
```

但是否恢复成局部变量声明、赋值或表达式，取决于 Variable Recovery、Data Flow、Type Inference 及上下文。

## 4.2 语义等价优先

恢复结果应优先保证：

1. Java 语义正确性。
2. 控制流行为一致。
3. 数据流行为一致。
4. 异常行为合理保留。
5. 类型约束一致。
6. 表达结构合理。
7. 源码可读性。

源码风格不是第一优先级。

## 4.3 不确定性原则

当无法可靠恢复某结构时：

- 保留已恢复部分。
- 使用 Semantic Fragment。
- 使用 Structured Fallback。
- 保留原始指令关联。
- 输出 Diagnostic。
- 不伪造高置信度结构。

---

# 5. Semantic Recovery Pipeline

## 5.1 Pipeline

```mermaid
flowchart TD
    A[Method IR] --> B[Semantic Context Initialization]
    B --> C[Value & Operation Mapping]
    C --> D[Expression Recovery]
    D --> E[Variable Recovery]
    E --> F[Statement Recovery]
    F --> G[Control Structure Recovery]
    G --> H[Loop Recovery]
    H --> I[Exception Recovery]
    I --> J[Semantic Region Construction]
    J --> K[Semantic Simplification]
    K --> L[Semantic Validation]
    L --> M[Recovery Result]
```

## 5.2 Pipeline 阶段

| 阶段 | 职责 |
|---|---|
| Stage 1 | Semantic Context 初始化 |
| Stage 2 | IR 与 Value Mapping |
| Stage 3 | Expression Recovery |
| Stage 4 | Variable Recovery |
| Stage 5 | Assignment Recovery |
| Stage 6 | Statement Recovery |
| Stage 7 | Branch Recovery |
| Stage 8 | Loop Recovery |
| Stage 9 | Invocation / Construction Recovery |
| Stage 10 | Exception Recovery |
| Stage 11 | Semantic Region 构建 |
| Stage 12 | Semantic Simplification |
| Stage 13 | Semantic Validation |
| Stage 14 | Recovery Result 输出 |

## 5.3 Recovery Pass

语义恢复必须采用可组合的 Pass Architecture。

```text
Semantic Recovery Pass
├── Input
├── Preconditions
├── Transformation
├── Output
├── Diagnostics
├── Confidence
└── Validation
```

每个 Pass 必须：

- 具有明确输入。
- 具有明确输出。
- 记录变更。
- 不破坏未处理语义。
- 支持局部验证。
- 支持失败回退。

---

# 6. Semantic Model

## 6.1 定义

Semantic Model 是介于 IR 与 Java AST 之间的语义表示。

其目的在于将底层指令、值及控制流结构转化为更接近 Java 语言语义的表达，但尚不强制遵循最终 Java AST 的完整结构约束。

## 6.2 Semantic Model 分类

```text
Semantic Model
├── Expression
│   ├── Literal
│   ├── Variable Reference
│   ├── Binary
│   ├── Unary
│   ├── Cast
│   ├── Field Access
│   ├── Array Access
│   ├── Invocation
│   ├── Object Creation
│   ├── Array Creation
│   ├── Conditional
│   └── Unknown Expression
├── Statement
│   ├── Expression Statement
│   ├── Variable Declaration
│   ├── Assignment
│   ├── Return
│   ├── Throw
│   ├── If
│   ├── Switch
│   ├── Loop
│   ├── Break
│   ├── Continue
│   └── Unknown Statement
├── Region
├── Control Structure
├── Exception Structure
└── Semantic Fragment
```

## 6.3 Semantic Identity

Semantic Node 必须具有稳定身份，以便：

- Pass Transformation。
- Dependency Tracking。
- Recovery Mapping。
- Diagnostic。
- Incremental Recovery。
- AST Construction。

## 6.4 Semantic Origin

每个 Semantic Node 必须能够追踪其来源：

```text
Semantic Origin
├── Method ID
├── IR Node IDs
├── Value IDs
├── Operation IDs
├── Basic Block IDs
├── Instruction Offsets
├── Source Range Candidate
└── Recovery Pass IDs
```

---

# 7. Expression Recovery

## 7.1 定义

Expression Recovery 用于将 IR Operation 及数据依赖恢复为 Java 表达式。

## 7.2 表达式分类

| Expression | 示例 |
|---|---|
| Literal | `10` |
| Variable | `count` |
| Binary | `a + b` |
| Unary | `!enabled` |
| Cast | `(long) value` |
| Field Access | `obj.name` |
| Array Access | `arr[i]` |
| Invocation | `service.execute()` |
| Object Creation | `new User()` |
| Array Creation | `new int[10]` |
| Conditional | `a ? b : c` |
| Lambda Candidate | `x -> x + 1` |
| Method Reference Candidate | `User::getName` |

## 7.3 Expression Recovery Model

```text
Expression
├── Expression ID
├── Expression Kind
├── Type
├── Operands
├── Operator
├── Parent Context
├── Evaluation Order
├── Origin
├── Confidence
└── Diagnostics
```

## 7.4 Expression Construction

```mermaid
flowchart TD
    A[IR Operations] --> B[Operand Resolution]
    B --> C[Type Resolution]
    C --> D[Operation Semantics]
    D --> E[Expression Construction]
    E --> F[Expression Tree]
    F --> G[Validation]
```

## 7.5 Expression Recovery Constraints

- 必须保留 Operand 顺序。
- 必须保留运算优先级。
- 必须保留必要的括号语义。
- 必须保留显式 Cast。
- 必须考虑 Java Promotion Rules。
- 必须考虑 Evaluation Order。
- 必须考虑 Side Effects。
- 必须保留 Unknown Operand。
- 必须支持表达式嵌套。
- 不得将未知 Operation 伪装为普通函数调用。

---

# 8. Expression Precedence

## 8.1 定义

Expression Precedence Model 用于确保恢复表达式的运算顺序符合 Java 语义。

## 8.2 优先级

恢复表达式必须使用统一的 Operator Metadata。

| 优先级层级 | 运算符 |
|---|---|
| Primary | Literal、Variable、Access、Invocation |
| Postfix | `x++`、`x--` |
| Unary | `!`、`~`、`+`、`-` |
| Multiplicative | `*`、`/`、`%` |
| Additive | `+`、`-` |
| Shift | `<<`、`>>`、`>>>` |
| Relational | `<`、`>`、`<=`、`>=`、`instanceof` |
| Equality | `==`、`!=` |
| Bitwise AND | `&` |
| Bitwise XOR | `^` |
| Bitwise OR | `|` |
| Logical AND | `&&` |
| Logical OR | `||` |
| Conditional | `?:` |
| Assignment | `=`、`+=` 等 |
| Lambda | `->` |
| Method Reference | `::` |

## 8.3 Parenthesization

- 表达式树应保存结构，不依赖文本拼接。
- Parentheses 由后续 AST / Source Generator 根据优先级生成。
- 当结构无法确定时，允许保守增加括号。
- 不允许通过删除括号改变语义。

---

# 9. Variable Recovery

## 9.1 定义

Variable Recovery 用于从 Local Slot、Value、Definition、Use、DFG 及类型信息中恢复 Java Variable 的语义身份与生命周期。

## 9.2 Variable Categories

```text
Variable
├── Method Parameter
├── Local Variable
├── Temporary Variable
├── Catch Parameter
├── Loop Variable
├── Pattern Variable Candidate
├── Synthetic Variable
└── Unknown Variable
```

## 9.3 Variable Identity

Java Variable Identity 不得直接使用 Local Slot Index。

因为：

- Slot 可以复用。
- 多个变量可能在不同生命周期使用同一 Slot。
- 同一个变量可能因控制流分析产生不同 Value。
- SSA Value 与 Java Variable 并非一一对应。

## 9.4 Variable Model

```text
Recovered Variable
├── Variable ID
├── Variable Kind
├── Type
├── Name Candidate
├── Definitions
├── Uses
├── Live Range
├── Slot Candidates
├── Scope Candidate
├── Origin
├── Confidence
└── Diagnostics
```

## 9.5 Variable Grouping

Variable Grouping 用于将多个 Definition / SSA Value 归属于同一 Java Variable Candidate。

Grouping 依据：

- Local Slot。
- Live Range。
- Definition / Use。
- CFG。
- Type Compatibility。
- Assignment。
- Value Provenance。
- Scope Candidate。

不得仅因相同 Slot 就认定变量身份相同。

## 9.6 Variable Name Recovery

名称来源优先级：

1. LocalVariableTable。
2. Method Parameter Metadata。
3. LocalVariableTypeTable。
4. Debug Metadata。
5. 可靠的原始名称信息。
6. Generated Name。

Generated Name 必须遵循统一命名策略，并避免冲突。

名称恢复与变量身份恢复必须分离。

---

# 10. Assignment Recovery

## 10.1 定义

Assignment Recovery 用于恢复 Java 赋值语义。

## 10.2 Assignment 分类

```text
Assignment
├── Local Assignment
├── Field Assignment
├── Static Field Assignment
├── Array Assignment
├── Compound Assignment
├── Increment
├── Decrement
├── Initialization
└── Unknown Assignment
```

## 10.3 Assignment Model

```text
Assignment
├── Target
├── Value
├── Assignment Kind
├── Conversion
├── Evaluation Order
├── Side Effect
├── Origin
└── Confidence
```

## 10.4 Assignment Recovery Example

Bytecode-Level Pattern：

```text
load a
load b
add
store c
```

Semantic Candidate：

```java
c = a + b;
```

若满足变量生命周期及声明约束，则进一步候选为：

```java
int c = a + b;
```

## 10.5 Compound Assignment

可能恢复：

```java
x += y;
```

或：

```java
x = x + y;
```

二者在 Java 中并不总是语义等价，特别是涉及：

- Cast。
- Numeric Promotion。
- Receiver Evaluation。
- Field Access。
- Array Access。
- Side Effects。

因此 Compound Assignment Recovery 必须满足专门的语义等价验证，不能只依赖指令序列形状。

---

# 11. Branch Recovery

## 11.1 定义

Branch Recovery 用于将 CFG 分支结构恢复为 Java 条件语句。

## 11.2 Branch 分类

```text
Branch
├── Conditional Branch
├── Unconditional Branch
├── Switch Branch
├── Null Branch
├── Type Branch
├── Guard Branch
└── Unknown Branch
```

## 11.3 Branch Model

```text
Branch Semantic
├── Condition
├── True Region
├── False Region
├── Merge Region
├── Branch Type
├── CFG Mapping
├── Origin
└── Confidence
```

## 11.4 If Recovery

```mermaid
flowchart TD
    A[Condition Block] -->|True| B[Then Region]
    A -->|False| C[Else Region]
    B --> D[Merge]
    C --> D
```

## 11.5 If Recovery Requirements

- Condition 必须可恢复或明确 Unknown。
- True / False Region 必须与 CFG 对应。
- Merge 必须正确。
- 不可达分支必须正确识别。
- Nested Branch 必须支持。
- Branch Condition 不得因格式化而改变。
- Branch Recovery 必须保留原始控制流来源。

## 11.6 Boolean Expression Recovery

必须支持：

- Negation。
- Comparison。
- Logical AND。
- Logical OR。
- Null Check。
- Instanceof。
- Boolean Constant。
- Nested Condition。
- Branch Inversion。

Branch Inversion 必须基于语义规则，而非文本替换。

---

# 12. Switch Recovery

## 12.1 定义

Switch Recovery 用于将多个 CFG 分支恢复为 Java Switch 语义。

## 12.2 Switch Model

```text
Switch Semantic
├── Selector
├── Cases
├── Default Region
├── Case Values
├── Case Regions
├── Fallthrough
├── Exit Region
├── CFG Mapping
└── Confidence
```

## 12.3 Switch Types

- Integer Switch。
- Enum Switch Candidate。
- String Switch Candidate。
- Pattern Switch Candidate。
- Unknown Switch。

## 12.4 Switch Recovery Constraints

- Case Value 必须明确。
- Default Region 必须明确。
- Fallthrough 必须保留。
- Case Merge 必须正确。
- Switch Exit 必须与 CFG 一致。
- 不得凭代码布局猜测 Case。
- Enum / String Switch 必须结合相关数据流恢复。

---

# 13. Loop Recovery

## 13.1 定义

Loop Recovery 用于从 CFG、Dominator、Back Edge、Natural Loop、Loop Nesting 及数据流事实恢复 Java Loop。

## 13.2 Loop 分类

```text
Loop
├── While
├── Do While
├── For
├── Enhanced For Candidate
├── Infinite Loop
├── Nested Loop
└── Irreducible Loop
```

## 13.3 Loop Model

```text
Loop Semantic
├── Loop ID
├── Loop Header
├── Loop Body
├── Loop Condition
├── Loop Update
├── Loop Exit
├── Initializer
├── Continue Targets
├── Break Targets
├── Loop Type Candidate
├── CFG Mapping
└── Confidence
```

## 13.4 Loop Recovery Pipeline

```mermaid
flowchart TD
    A[CFG] --> B[Loop Detection]
    B --> C[Loop Region]
    C --> D[Condition Extraction]
    D --> E[Body Recovery]
    E --> F[Initializer Detection]
    F --> G[Update Detection]
    G --> H[Loop Form Classification]
    H --> I[Validation]
```

## 13.5 While Recovery

典型结构：

```java
while (condition) {
    body;
}
```

恢复依据：

- Loop Header。
- Condition Branch。
- Back Edge。
- Loop Body。
- Exit Edge。

## 13.6 Do-While Recovery

典型结构：

```java
do {
    body;
} while (condition);
```

恢复依据：

- Body Entry。
- Condition 位于循环主体之后。
- Condition True Edge 回到 Loop。
- False Edge 离开 Loop。

## 13.7 For Recovery

典型结构：

```java
for (initializer; condition; update) {
    body;
}
```

For Recovery 必须识别：

- Initializer。
- Condition。
- Body。
- Update。
- Continue Semantics。

如果无法可靠恢复 For 结构，可降级为 While 形式。

## 13.8 Enhanced For Candidate

Enhanced For 可能通过：

- Iterator Pattern。
- Array Index Pattern。
- Length Pattern。
- Iterator Invocation。
- Element Assignment。

识别。

必须结合 DFG、Type Inference、CFG Pattern，不得仅依赖指令序列。

## 13.9 Irreducible Loop

对于 Irreducible CFG：

- 不强制恢复为标准 Loop。
- 保留 Region。
- 使用 Structured Fallback。
- 不强行构造错误 While / For。
- 记录结构化失败原因。

---

# 14. Method Invocation Recovery

## 14.1 定义

Method Invocation Recovery 用于将 JVM Method Invocation 指令及其相关 Value Flow 恢复为 Java 方法调用表达式。

## 14.2 Invocation Types

| JVM Invocation | Java Semantic |
|---|---|
| invokevirtual | Instance Invocation |
| invokestatic | Static Invocation |
| invokespecial | Special Invocation / Constructor |
| invokeinterface | Interface Invocation |
| invokedynamic | Dynamic Invocation |

## 14.3 Invocation Model

```text
Method Invocation
├── Invocation ID
├── Invocation Kind
├── Receiver
├── Method Reference
├── Arguments
├── Return Type
├── Evaluation Order
├── Generic Candidates
├── Origin
└── Confidence
```

## 14.4 Recovery

```mermaid
flowchart TD
    A[Invocation Instruction] --> B[Resolve Method Metadata]
    B --> C[Receiver Recovery]
    C --> D[Argument Recovery]
    D --> E[Type Constraint Validation]
    E --> F[Invocation Semantic]
```

## 14.5 Invocation Constraints

- 参数顺序必须正确。
- Receiver 必须正确。
- Static Method 不应恢复为 Instance Call。
- Invocation Kind 必须保留。
- Descriptor 必须参与类型推断。
- Generic Signature 允许恢复泛型。
- Virtual Dispatch 不得伪造实际实现目标。
- Unknown Method 必须允许 Fallback。

---

# 15. Object Construction Recovery

## 15.1 定义

Object Construction Recovery 用于恢复 Java 对象创建语义。

## 15.2 Construction Model

```text
Object Construction
├── Allocation
├── Constructor Invocation
├── Type
├── Arguments
├── Initialization Effects
├── Evaluation Order
├── Origin
└── Confidence
```

## 15.3 基础模式

```java
new User(name, age)
```

需要组合识别：

- New Object。
- Constructor Invocation。
- Duplication Pattern。
- Argument Evaluation。
- Constructor Descriptor。
- Type Facts。

## 15.4 Construction Constraints

- Allocation Type 必须明确或保留候选。
- Constructor 必须关联正确。
- 参数必须匹配。
- Initialization Sequence 不得丢失。
- Constructor Invocation 不得独立于 Allocation 错误恢复。
- 不完整构造模式必须降级。

---

# 16. Field 与 Array Semantic Recovery

## 16.1 Field Access

```text
Field Access
├── Instance Field Read
├── Static Field Read
├── Instance Field Write
├── Static Field Write
└── Unknown Field Access
```

## 16.2 Field Model

```text
Field Semantic
├── Owner Type
├── Receiver
├── Field Name
├── Field Type
├── Access Kind
├── Value
├── Memory Effect
├── Origin
└── Confidence
```

## 16.3 Array Access

```text
Array Semantic
├── Array Reference
├── Index
├── Component Type
├── Read / Write
├── Bounds Semantics
├── Origin
└── Confidence
```

## 16.4 Constraints

- Receiver Evaluation Order 必须保留。
- Field Owner 与 Receiver Type 必须区分。
- Static Field 不得误恢复为 Instance Field。
- Array Index 不得丢失。
- Array Access 必须保留可能的异常语义。
- Memory Effect 必须参与语义分析。

---

# 17. Exception Semantic Recovery

## 17.1 定义

Exception Semantic Recovery 用于恢复 Java 异常控制结构及其语义区域。

## 17.2 Exception Structure

```text
Exception Semantic
├── Try Region
├── Catch Region
├── Finally Region
├── Throw
├── Exception Dispatch
├── Exceptional Exit
└── Unknown Exception Region
```

## 17.3 Try-Catch Recovery

```mermaid
flowchart TD
    A[Try Entry] --> B[Try Body]
    B --> C[Normal Exit]
    B -. Exception .-> D[Exception Dispatch]
    D --> E[Catch A]
    D --> F[Catch B]
    E --> G[Merge]
    F --> G
    C --> G
```

## 17.4 Exception Model

```text
Exception Region
├── Protected Range
├── Exception Type
├── Handler
├── Handler Order
├── Exception Value
├── Normal Exit
├── Exceptional Exit
├── CFG Mapping
└── Confidence
```

## 17.5 Finally Recovery

Finally Recovery 必须结合：

- Exception Table。
- CFG。
- Handler。
- Normal Exit。
- Exceptional Exit。
- Duplicate Cleanup Pattern。
- Resource Cleanup Pattern。

不能仅凭重复指令片段识别 Finally。

## 17.6 Try-With-Resources Candidate

需要分析：

- Resource Allocation。
- Resource Initialization。
- Close Invocation。
- Exception Suppression。
- Cleanup。
- CFG。
- Type Metadata。

不满足可靠条件时，降级为普通 Try-Catch-Finally Semantic Region。

---

# 18. Semantic Region

## 18.1 定义

Semantic Region 表示程序中具有明确语义边界的一组 IR、CFG Block、Operation 或 Semantic Node。

## 18.2 Region 分类

```text
Semantic Region
├── Expression Region
├── Statement Region
├── Branch Region
├── Loop Region
├── Switch Region
├── Exception Region
├── Invocation Region
├── Initialization Region
├── Cleanup Region
└── Unknown Region
```

## 18.3 Region Model

```text
Semantic Region
├── Region ID
├── Region Type
├── Parent Region
├── Child Regions
├── Entry
├── Exit
├── Blocks
├── Semantic Nodes
├── Origin
├── Confidence
└── Diagnostics
```

## 18.4 Region Constraints

- Region 必须具有明确边界。
- Region 可嵌套。
- Region 之间可以引用。
- Region 不得丢失原始 CFG。
- Region 必须支持 Unknown。
- Region 必须支持部分结构。
- Region 必须支持 Validation。

---

# 19. Semantic Simplification

## 19.1 定义

Semantic Simplification 用于将恢复出的底层表达结构转换为更自然、更简洁的 Java 语义表达。

## 19.2 Simplification 分类

- Expression Simplification。
- Assignment Simplification。
- Branch Simplification。
- Loop Simplification。
- Invocation Simplification。
- Variable Simplification。
- Region Simplification。

## 19.3 示例

低层表达：

```java
if (condition == true) {
    execute();
}
```

候选简化：

```java
if (condition) {
    execute();
}
```

低层表达：

```java
x = x + 1;
```

候选简化：

```java
x++;
```

但后者是否安全取决于：

- Value Use。
- Expression Context。
- Side Effect。
- Numeric Type。
- Overflow Semantics。
- Evaluation Order。

## 19.4 Simplification Constraints

- 必须保留语义。
- 必须保留 Side Effect。
- 必须保留 Evaluation Order。
- 必须保留 Exception Behavior。
- 不得依赖文本替换。
- 必须记录 Transformation。
- 必须支持回退。
- 必须验证结果。

---

# 20. Recovery Confidence

## 20.1 定义

Recovery Confidence 用于评估语义恢复结构的可靠性。

## 20.2 Confidence Levels

| Level | 名称 | 说明 |
|---|---|---|
| R0 | Unknown | 无法恢复 |
| R1 | Weak | 弱结构候选 |
| R2 | Candidate | 存在结构依据 |
| R3 | Supported | 多项分析支持 |
| R4 | Strong | 结构高度可靠 |
| R5 | Exact | 有明确原始语义事实 |

## 20.3 Confidence Factors

- CFG Integrity。
- IR Integrity。
- Type Confidence。
- Data Flow Completeness。
- Pattern Match。
- Semantic Constraints。
- Exception Modeling。
- Region Structure。
- Conflict Count。

## 20.4 Confidence Rules

- Confidence 不等于统计概率。
- Confidence 不得仅根据匹配数量累加。
- 强语义约束可以提高 Confidence。
- 不完整 CFG 必须影响 Confidence。
- Unknown Operation 必须影响 Confidence。
- Recovery Conflict 必须影响 Confidence。
- Simplification 不得无条件提高 Confidence。

---

# 21. Recovery Conflict

## 21.1 定义

Recovery Conflict 表示多个语义恢复结果互相矛盾，或当前结构无法满足 Java 语义约束。

## 21.2 Conflict 分类

| 类型 | 说明 |
|---|---|
| Expression Conflict | 表达式结构冲突 |
| Variable Conflict | 变量身份冲突 |
| Control Conflict | 控制结构冲突 |
| Loop Conflict | 循环结构冲突 |
| Type Conflict | 类型不一致 |
| Exception Conflict | 异常结构冲突 |
| Region Conflict | Region 边界冲突 |
| Source Mapping Conflict | 原始映射冲突 |

## 21.3 Conflict Handling

- 保留冲突结构。
- 不覆盖原始 CFG。
- 保留 IR Mapping。
- 允许局部降级。
- 允许 Fallback。
- 记录 Diagnostic。
- 支持后续 Pass 重新恢复。

---

# 22. Structured Fallback

## 22.1 定义

Structured Fallback 是当 Java 结构恢复失败时，Classveil 保留局部可恢复结构与底层 IR 关联的机制。

## 22.2 Fallback 分类

```text
Structured Fallback
├── Expression Fallback
├── Statement Fallback
├── Region Fallback
├── Control Flow Fallback
├── Loop Fallback
├── Exception Fallback
└── Method-Level Fallback
```

## 22.3 原则

- 尽可能保留已恢复语义。
- 保留原始指令来源。
- 保留 CFG。
- 保留 DFG。
- 保留 Type Facts。
- 不将整个方法退化为不可读字节码文本。
- 不伪造结构。
- 允许局部 Fallback。

---

# 23. Semantic Validation

## 23.1 定义

Semantic Validation 用于验证恢复结果与 IR、CFG、DFG、Type Facts 及 JVM 语义之间的一致性。

## 23.2 Validation 内容

| 验证 | 说明 |
|---|---|
| Expression Validation | 表达式结构是否合法 |
| Type Validation | 类型关系是否合法 |
| CFG Validation | 控制结构映射一致 |
| Region Validation | Region 边界一致 |
| Variable Validation | Definition / Use 一致 |
| Assignment Validation | 赋值语义一致 |
| Loop Validation | Loop Entry / Exit 一致 |
| Exception Validation | Exception Mapping 一致 |
| Origin Validation | 来源映射完整 |
| Transformation Validation | Transformation 语义有效 |

## 23.3 Validation Result

```text
Validation Result
├── Valid
├── ValidWithWarnings
├── Partial
├── Invalid
└── Unknown
```

## 23.4 Validation 原则

- 不因一个错误中断整个方法。
- 保留局部验证结果。
- 输出结构化 Diagnostic。
- Invalid Region 允许降级。
- 原始 CFG 必须保留。

---

# 24. Source Mapping

## 24.1 定义

Source Mapping 用于建立 Semantic Node 与原始 Bytecode / IR 的映射关系。

## 24.2 Mapping Model

```text
Source Mapping
├── Semantic Node
├── IR Nodes
├── Operations
├── Values
├── Basic Blocks
├── Instruction Offsets
├── Bytecode Ranges
└── Mapping Confidence
```

## 24.3 Mapping 类型

- Exact Mapping。
- One-to-One。
- One-to-Many。
- Many-to-One。
- Region Mapping。
- Approximate Mapping。
- Unknown Mapping。

## 24.4 Mapping 要求

- 所有可恢复结构尽可能保留来源。
- Transformation 不得丢失来源。
- Source Mapping 必须支持反向查询。
- Mapping 必须支持诊断。
- Mapping 必须支持源码恢复质量评估。

---

# 25. Incremental Semantic Recovery

## 25.1 失效原因

- IR 修改。
- CFG 修改。
- DFG 修改。
- Type Facts 修改。
- Variable Grouping 修改。
- Region 修改。
- Recovery Pass 修改。
- Simplification 修改。

## 25.2 Incremental Recovery Pipeline

```mermaid
flowchart TD
    A[Analysis Change] --> B[Impact Classification]
    B --> C[Affected Semantic Regions]
    C --> D[Invalidate Related Nodes]
    D --> E[Re-run Recovery Passes]
    E --> F[Validate]
    F --> G[Updated Semantic Result]
```

## 25.3 原则

- Pass Dependency 必须明确。
- Semantic Node Identity 尽可能稳定。
- 变更必须可追踪。
- 缓存绑定 IR Version。
- 缓存绑定 CFG Version。
- 不确定影响范围时允许全方法恢复。
- 不允许使用过期 Semantic Result。

---

# 26. Rust Module Architecture

```text
classveil-semantic-recovery/
├── src/
│   ├── lib.rs
│   ├── model/
│   │   ├── mod.rs
│   │   ├── semantic_node.rs
│   │   ├── expression.rs
│   │   ├── statement.rs
│   │   ├── variable.rs
│   │   ├── assignment.rs
│   │   ├── region.rs
│   │   └── origin.rs
│   ├── context/
│   │   ├── mod.rs
│   │   └── recovery_context.rs
│   ├── expression/
│   │   ├── mod.rs
│   │   ├── builder.rs
│   │   ├── operand_resolver.rs
│   │   ├── operator.rs
│   │   ├── precedence.rs
│   │   └── validator.rs
│   ├── variable/
│   │   ├── mod.rs
│   │   ├── grouping.rs
│   │   ├── lifecycle.rs
│   │   ├── scope.rs
│   │   └── naming.rs
│   ├── assignment/
│   │   ├── mod.rs
│   │   ├── local.rs
│   │   ├── field.rs
│   │   ├── array.rs
│   │   └── compound.rs
│   ├── statement/
│   │   ├── mod.rs
│   │   ├── builder.rs
│   │   ├── return_stmt.rs
│   │   ├── throw_stmt.rs
│   │   └── sequencing.rs
│   ├── control/
│   │   ├── mod.rs
│   │   ├── branch.rs
│   │   ├── switch.rs
│   │   ├── loop_recovery.rs
│   │   ├── condition.rs
│   │   └── region.rs
│   ├── invocation/
│   │   ├── mod.rs
│   │   ├── method_call.rs
│   │   ├── receiver.rs
│   │   └── argument.rs
│   ├── construction/
│   │   ├── mod.rs
│   │   ├── object.rs
│   │   └── array.rs
│   ├── exception/
│   │   ├── mod.rs
│   │   ├── try_region.rs
│   │   ├── catch_region.rs
│   │   ├── finally_region.rs
│   │   └── resource_region.rs
│   ├── simplification/
│   │   ├── mod.rs
│   │   ├── expression.rs
│   │   ├── statement.rs
│   │   └── control.rs
│   ├── passes/
│   │   ├── mod.rs
│   │   ├── pass.rs
│   │   ├── pipeline.rs
│   │   └── registry.rs
│   ├── fallback/
│   │   ├── mod.rs
│   │   └── structured_fallback.rs
│   ├── validation/
│   │   ├── mod.rs
│   │   └── semantic_validator.rs
│   ├── source_mapping/
│   │   ├── mod.rs
│   │   └── mapping.rs
│   ├── diagnostics/
│   │   ├── mod.rs
│   │   └── diagnostic.rs
│   └── incremental/
│       ├── mod.rs
│       └── invalidation.rs
└── tests/
```

---

# 27. Testing Strategy

## 27.1 Expression Tests

- Constant。
- Variable。
- Binary。
- Unary。
- Cast。
- Field Access。
- Array Access。
- Invocation。
- Construction。
- Conditional。
- Nested Expression。
- Precedence。
- Evaluation Order。

## 27.2 Variable Tests

- Parameter。
- Local。
- Slot Reuse。
- Multiple Definitions。
- SSA Values。
- Phi。
- Live Range。
- Name Recovery。
- Generated Names。
- Scope Candidate。

## 27.3 Assignment Tests

- Local Assignment。
- Field Assignment。
- Static Field Assignment。
- Array Assignment。
- Compound Assignment。
- Increment / Decrement。
- Conversion。
- Side Effect。
- Receiver Evaluation。

## 27.4 Branch Tests

- If。
- If-Else。
- Nested If。
- Branch Merge。
- Boolean Simplification。
- Null Check。
- Comparison。
- Branch Inversion。

## 27.5 Loop Tests

- While。
- Do-While。
- For。
- Nested Loop。
- Infinite Loop。
- Break。
- Continue。
- Loop Update。
- Loop Exit。
- Irreducible CFG。

## 27.6 Switch Tests

- Integer Switch。
- Default。
- Fallthrough。
- Nested Switch。
- Switch Exit。
- String Switch Candidate。
- Enum Switch Candidate。

## 27.7 Exception Tests

- Try-Catch。
- Multiple Catch。
- Finally。
- Nested Exception。
- Exceptional Exit。
- Cleanup。
- Resource Close。
- Try-With-Resources Candidate。

## 27.8 Validation Tests

- Valid Structure。
- Invalid CFG Mapping。
- Type Conflict。
- Unknown Region。
- Partial Recovery。
- Fallback。
- Origin Mapping。
- Transformation Validation。

---

# 28. Architecture Decision Records

| ADR | 决策 | 状态 |
|---|---|---|
| SEM-ADR-001 | Semantic Recovery 独立于 AST | Accepted |
| SEM-ADR-002 | 采用 Semantic Model 中间层 | Accepted |
| SEM-ADR-003 | Recovery 采用 Pass Architecture | Accepted |
| SEM-ADR-004 | Expression 结构化恢复 | Accepted |
| SEM-ADR-005 | Variable Identity 与 Slot 分离 | Accepted |
| SEM-ADR-006 | Variable Grouping 基于多维分析 | Accepted |
| SEM-ADR-007 | Assignment Recovery 独立 | Accepted |
| SEM-ADR-008 | Branch Recovery 基于 CFG | Accepted |
| SEM-ADR-009 | Loop Recovery 基于 CFG 及分析事实 | Accepted |
| SEM-ADR-010 | Irreducible CFG 支持 Fallback | Accepted |
| SEM-ADR-011 | Invocation Recovery 保留 Invocation Kind | Accepted |
| SEM-ADR-012 | Object Construction 独立识别 | Accepted |
| SEM-ADR-013 | Exception Recovery 基于 Exception Table 与 CFG | Accepted |
| SEM-ADR-014 | Semantic Region 独立建模 | Accepted |
| SEM-ADR-015 | Simplification 必须验证语义 | Accepted |
| SEM-ADR-016 | Recovery Confidence 显式表达 | Accepted |
| SEM-ADR-017 | Recovery Conflict 显式表达 | Accepted |
| SEM-ADR-018 | Structured Fallback 作为正式机制 | Accepted |
| SEM-ADR-019 | Source Mapping 全程保留 | Accepted |
| SEM-ADR-020 | Incremental Recovery 支持局部失效 | Accepted |

---

# 29. Acceptance Criteria

- [x] Semantic Recovery 定位明确。
- [x] 输入输出明确。
- [x] Pipeline 明确。
- [x] Semantic Model 明确。
- [x] Expression Recovery 明确。
- [x] Expression Precedence 明确。
- [x] Variable Recovery 明确。
- [x] Variable Identity 明确。
- [x] Variable Grouping 明确。
- [x] Assignment Recovery 明确。
- [x] Branch Recovery 明确。
- [x] Switch Recovery 明确。
- [x] Loop Recovery 明确。
- [x] Method Invocation Recovery 明确。
- [x] Object Construction Recovery 明确。
- [x] Field / Array Recovery 明确。
- [x] Exception Recovery 明确。
- [x] Semantic Region 明确。
- [x] Semantic Simplification 明确。
- [x] Recovery Confidence 明确。
- [x] Recovery Conflict 明确。
- [x] Structured Fallback 明确。
- [x] Semantic Validation 明确。
- [x] Source Mapping 明确。
- [x] Incremental Recovery 明确。
- [x] Rust Module Architecture 明确。
- [x] Testing Strategy 明确。

---

# 30. 后续规范

下一规范：

**JRX-CORE-010《Java AST 架构规范》**

重点设计：

1. Java AST Engine 定位。
2. Java Language Model。
3. AST Node Hierarchy。
4. Compilation Unit。
5. Class / Interface / Enum / Record。
6. Method / Constructor。
7. Field / Variable。
8. Expression AST。
9. Statement AST。
10. Type AST。
11. Annotation AST。
12. Modifier。
13. Generic AST。
14. AST Parent / Child / Scope。
15. AST Validation。
16. AST Transformation。
17. Semantic Model 到 AST Mapping。
18. AST 与 Source Generator 协作。

