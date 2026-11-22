# JRX-CORE-010《Java AST 架构规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-CORE-010 |
| 规范名称 | Java AST 架构规范 |
| 产品 | Classveil |
| 规范系列 | JRX-CORE |
| 版本 | V1.0 |
| 状态 | 正式设计规范 |
| 技术语言 | Rust |
| 前置规范 | JRX-CORE-001 ～ JRX-CORE-009 |

---

# 1. 规范目的

建立 Classveil 自研 Java Abstract Syntax Tree（AST）架构，负责将 Java Semantic Recovery 输出的语义模型转换为结构化、规范化、可验证、可遍历、可变换的 Java 语言抽象语法树。

Java AST Engine 是 Classveil 源码恢复体系的结构化核心，是 Java Semantic Recovery 与 Java Source Generator 之间的关键桥梁。

本规范建立：

- Java Language AST Model。
- Compilation Unit Model。
- Package / Import Model。
- Class / Interface / Enum / Record Model。
- Method / Constructor Model。
- Field / Variable Model。
- Expression AST。
- Statement AST。
- Type AST。
- Generic Type AST。
- Annotation AST。
- Modifier Model。
- Scope Model。
- Parent / Child Relationship。
- AST Transformation。
- AST Validation。
- Semantic-to-AST Mapping。
- Source Origin Mapping。
- Partial AST。
- Unknown Node。
- AST Versioning。

---

# 2. 设计目标

## 2.1 核心目标

| 目标 | 说明 |
|---|---|
| Java Language Model | 建立 Java 语言结构模型 |
| AST Node System | 建立统一节点体系 |
| Structural Integrity | 保证 AST 结构合法 |
| Type Representation | 表达 Java 类型 |
| Declaration Model | 表达类、方法、字段、变量声明 |
| Expression Model | 表达 Java 表达式 |
| Statement Model | 表达 Java 语句 |
| Scope Model | 管理作用域 |
| Transformation | 支持 AST 结构转换 |
| Validation | 验证 AST 结构与约束 |
| Source Mapping | 保留字节码及 IR 来源 |
| Partial Recovery | 支持不完整恢复 |
| Extensibility | 支持后续 Java 语言特性演进 |

## 2.2 非目标

Java AST Engine 不负责：

- Java 编译。
- Java 代码执行。
- JVM 运行。
- 字节码生成。
- 最终源码格式化。
- 源码文件写入。
- IDE UI。
- 语义推断的全部工作。
- Java Parser 的通用前端功能。
- 依赖第三方 AST 作为核心内部模型。

---

# 3. AST Engine 定位

## 3.1 架构关系

```mermaid
flowchart TD
    A[Class File Engine] --> B[Bytecode Engine]
    B --> C[JVM Semantic Engine]
    C --> D[IR Engine]
    D --> E[CFG / DFG]
    E --> F[Type Inference]
    F --> G[Java Semantic Recovery]
    G --> H[Java AST Engine]
    H --> I[AST Validation]
    I --> J[Java Source Generator]
    J --> K[Recovered Java Source]
```

## 3.2 AST Engine 职责

AST Engine 将语义模型转换为 Java Language AST，并提供：

- AST Construction。
- AST Node Management。
- AST Structural Validation。
- Scope Management。
- Declaration Resolution。
- AST Transformation。
- Node Traversal。
- AST Query。
- Origin Mapping。
- Partial AST Management。
- AST Snapshot。

## 3.3 AST Engine 输入

- Semantic Model。
- Recovered Expressions。
- Recovered Statements。
- Recovered Variables。
- Recovered Types。
- Recovered Methods。
- Recovered Control Structures。
- Recovered Exception Structures。
- Class Metadata。
- Method Metadata。
- Field Metadata。
- Source Origin。

## 3.4 AST Engine 输出

- Compilation Unit。
- Type Declarations。
- Member Declarations。
- Statement Trees。
- Expression Trees。
- Type Trees。
- Annotation Trees。
- Scope Metadata。
- AST Diagnostics。
- Source Origin Mapping。

---

# 4. Java AST 基本原则

## 4.1 AST 与 Semantic Model 分离

Semantic Model 与 AST 不能合并为同一模型。

| Semantic Model | Java AST |
|---|---|
| 面向语义恢复 | 面向 Java 语言结构 |
| 允许底层操作模型 | 具有语言语法结构 |
| 允许分析性节点 | 以 Java 语法节点为主 |
| 允许非结构化 Region | 需要明确节点层级 |
| 允许 Unknown Semantic | 允许 Unknown AST Node |
| 分析事实为中心 | 语言结构为中心 |
| 关注行为与依赖 | 关注声明、表达式、语句结构 |

## 4.2 AST 不等于源码文本

AST 节点不得以 Java 文本作为主要数据。

错误设计：

```rust
struct AstNode {
    source: String,
}
```

正确方向：

```rust
struct BinaryExpression {
    left: ExpressionId,
    operator: BinaryOperator,
    right: ExpressionId,
}
```

AST 应具有明确结构，源码文本由 Source Generator 根据 AST 生成。

## 4.3 AST 不强制完全恢复

由于 Java 反编译属于信息恢复过程，AST 必须支持：

- Complete AST。
- Partial AST。
- Recovered AST。
- Unknown AST Node。
- Unsupported AST Node。
- Invalid AST Node。

不能因部分节点恢复失败而放弃整个 Compilation Unit。

---

# 5. AST Node Architecture

## 5.1 Node 分类

```mermaid
flowchart TD
    A[Java AST] --> B[Compilation Unit]
    A --> C[Declaration]
    A --> D[Statement]
    A --> E[Expression]
    A --> F[Type]
    A --> G[Annotation]
    A --> H[Modifier]
    A --> I[Auxiliary Node]
    A --> J[Unknown Node]
```

## 5.2 AST Node 基础结构

```text
AST Node
├── Node ID
├── Node Kind
├── Parent
├── Children
├── Origin
├── Flags
├── Diagnostics
└── Version
```

## 5.3 Node ID

Node ID 必须：

- 在 AST Snapshot 中唯一。
- 支持引用。
- 支持 Transformation。
- 支持 Source Mapping。
- 支持 Diagnostics。
- 不依赖内存地址。
- 不要求跨重建永久稳定。

## 5.4 Node Kind

Node Kind 用于区分 AST 节点类型。

```text
Node Kind
├── CompilationUnit
├── Declaration
├── Statement
├── Expression
├── Type
├── Annotation
├── Modifier
├── Auxiliary
└── Unknown
```

## 5.5 Node Flags

Node Flags 用于记录节点恢复属性。

例如：

- Recovered。
- Synthetic。
- Partial。
- Invalid。
- Unknown。
- Generated。
- Transformed。

Flags 不应替代节点自身的语义信息。

---

# 6. Compilation Unit

## 6.1 定义

Compilation Unit 是 Java AST 的顶层组织结构，对应一个 Java 源文件。

## 6.2 Compilation Unit Model

```text
Compilation Unit
├── Package Declaration
├── Import Declarations
├── Type Declarations
├── Module Declaration (Optional)
├── Comments / Trivia Metadata
├── Source Metadata
└── Diagnostics
```

## 6.3 Compilation Unit Structure

```mermaid
flowchart TD
    A[Compilation Unit] --> B[Package Declaration]
    A --> C[Imports]
    A --> D[Type Declaration 1]
    A --> E[Type Declaration 2]
    A --> F[Source Metadata]
```

## 6.4 Package Declaration

```text
Package Declaration
├── Package Name
├── Annotations
└── Origin
```

支持：

- Named Package。
- Package Annotations。
- Unknown Package Metadata。

## 6.5 Import Declaration

```text
Import Declaration
├── Import Kind
├── Qualified Name
├── Static
├── Wildcard
└── Origin
```

支持：

```java
import java.util.List;
import java.util.*;
import static java.lang.Math.max;
import static java.lang.Math.*;
```

Import 必须保持可区分：

- Type Import。
- Static Import。
- Single Import。
- Wildcard Import。

## 6.6 Type Declaration

Compilation Unit 必须支持：

- Class。
- Interface。
- Enum。
- Annotation Type。
- Record。
- Unknown Type Declaration。

---

# 7. Declaration AST

## 7.1 Declaration 分类

```mermaid
flowchart TD
    A[Declaration] --> B[Class Declaration]
    A --> C[Interface Declaration]
    A --> D[Enum Declaration]
    A --> E[Annotation Declaration]
    A --> F[Record Declaration]
    A --> G[Method Declaration]
    A --> H[Constructor Declaration]
    A --> I[Field Declaration]
    A --> J[Variable Declaration]
    A --> K[Initializer Declaration]
```

## 7.2 Declaration Common Model

```text
Declaration
├── Node ID
├── Name
├── Modifiers
├── Annotations
├── Type Parameters
├── Parent Scope
├── Origin
└── Diagnostics
```

并非所有 Declaration 都包含全部字段。

AST Node 类型必须决定合法字段组合，不能使用无约束的通用 Map 表达声明结构。

---

# 8. Class Declaration

## 8.1 Class Model

```text
Class Declaration
├── Name
├── Modifiers
├── Type Parameters
├── Super Class
├── Implemented Interfaces
├── Fields
├── Methods
├── Constructors
├── Initializers
├── Nested Types
├── Annotations
└── Origin
```

## 8.2 Class Structure

```mermaid
flowchart TD
    A[Class Declaration] --> B[Modifiers]
    A --> C[Type Parameters]
    A --> D[Extends]
    A --> E[Implements]
    A --> F[Members]
    F --> G[Fields]
    F --> H[Methods]
    F --> I[Constructors]
    F --> J[Initializer Blocks]
    F --> K[Nested Types]
```

## 8.3 Class Constraints

- Class Name 必须明确或具有生成名称。
- Class Body 必须允许 Partial。
- Super Class 可为 Unknown。
- Interfaces 可部分恢复。
- Member 顺序必须保留。
- Nested Type 必须支持。
- Synthetic Members 必须可以标记。
- Origin 必须保留。

---

# 9. Interface Declaration

## 9.1 Interface Model

```text
Interface Declaration
├── Name
├── Modifiers
├── Type Parameters
├── Extended Interfaces
├── Fields
├── Methods
├── Nested Types
├── Annotations
└── Origin
```

## 9.2 Interface Members

支持：

- Constant Fields。
- Abstract Methods。
- Default Methods。
- Static Methods。
- Private Methods。
- Nested Types。

## 9.3 Constraints

Interface AST 必须与 Class AST 在语义上区分，但可复用 Member Declaration Node。

---

# 10. Enum Declaration

## 10.1 Enum Model

```text
Enum Declaration
├── Name
├── Modifiers
├── Implemented Interfaces
├── Enum Constants
├── Fields
├── Methods
├── Constructors
├── Initializers
├── Nested Types
└── Origin
```

## 10.2 Enum Constant

```text
Enum Constant
├── Name
├── Arguments
├── Anonymous Class Body (Optional)
├── Origin
└── Diagnostics
```

## 10.3 Enum Constraints

- Enum Constant 顺序必须保留。
- Constant Arguments 必须支持。
- Constant Specific Class Body 必须支持。
- Synthetic Values / ValueOf 等运行时构造不能直接混入普通源码成员。
- 不完整 Enum 允许 Partial。

---

# 11. Annotation Declaration

## 11.1 Annotation Type Model

```text
Annotation Declaration
├── Name
├── Modifiers
├── Extended Metadata
├── Annotation Members
├── Nested Types
├── Annotations
└── Origin
```

## 11.2 Annotation Member

```text
Annotation Member
├── Name
├── Return Type
├── Default Value
├── Modifiers
├── Annotations
└── Origin
```

## 11.3 Annotation Value

```text
Annotation Value
├── Constant
├── Enum Value
├── Class Literal
├── Nested Annotation
├── Array Value
└── Unknown Value
```

---

# 12. Record Declaration

## 12.1 Record Model

```text
Record Declaration
├── Name
├── Modifiers
├── Type Parameters
├── Record Components
├── Implemented Interfaces
├── Fields
├── Methods
├── Constructors
├── Nested Types
└── Origin
```

## 12.2 Record Component

```text
Record Component
├── Name
├── Type
├── Annotations
├── Origin
└── Diagnostics
```

## 12.3 Record Constraints

- Component 顺序必须保留。
- Component 类型必须保留。
- Canonical Constructor 必须支持。
- Compact Constructor 必须支持。
- 不得将 Record 无条件降级为普通 Class。
- 无法恢复的 Record 信息必须明确标记。

---

# 13. Method Declaration

## 13.1 Method Model

```text
Method Declaration
├── Name
├── Modifiers
├── Type Parameters
├── Return Type
├── Parameters
├── Receiver Parameter
├── Throws Types
├── Body
├── Annotations
├── Default Value
└── Origin
```

## 13.2 Method Structure

```mermaid
flowchart TD
    A[Method Declaration] --> B[Modifiers]
    A --> C[Type Parameters]
    A --> D[Return Type]
    A --> E[Parameters]
    A --> F[Throws]
    A --> G[Body]
    A --> H[Annotations]
```

## 13.3 Method Constraints

- Method Descriptor 必须保留。
- Return Type 必须明确或 Unknown。
- Parameter 顺序必须保留。
- Throws Type 可部分恢复。
- Method Body 允许 Partial。
- Abstract Method 允许无 Body。
- Native Method 允许无 Body。
- Synthetic Method 必须标记。
- Bridge Method 必须标记。
- Generic Signature 必须支持。

---

# 14. Constructor Declaration

## 14.1 Constructor Model

```text
Constructor Declaration
├── Name
├── Modifiers
├── Type Parameters
├── Parameters
├── Throws Types
├── Constructor Invocation
├── Body
├── Annotations
└── Origin
```

## 14.2 Constructor Invocation

支持：

```java
this(...);
super(...);
```

Constructor Invocation 是 Constructor Body 的特殊结构，不能简单作为普通 Method Invocation Statement 处理。

## 14.3 Constraints

- Constructor Name 必须与所属 Class 对应。
- `this()` 与 `super()` 必须区分。
- Constructor Invocation 位置必须满足 AST 约束。
- Constructor Chain 必须保留。
- 无法恢复时允许 Unknown Constructor Invocation。

---

# 15. Field Declaration

## 15.1 Field Model

```text
Field Declaration
├── Name
├── Type
├── Modifiers
├── Initializer
├── Annotations
├── Origin
└── Diagnostics
```

## 15.2 Field Constraints

- Field Type 必须保留。
- Static 与 Instance 必须区分。
- Final 必须保留。
- Initializer 必须支持。
- Synthetic Field 必须标记。
- Constant Value 必须支持。
- 多声明 Field 可规范化为独立 Field Node，同时保留源结构关系。

---

# 16. Variable Declaration

## 16.1 Variable 分类

```text
Variable Declaration
├── Field Variable
├── Local Variable
├── Parameter
├── Catch Parameter
├── Resource Variable
├── Enhanced For Variable
├── Pattern Variable
└── Unknown Variable
```

## 16.2 Variable Model

```text
Variable Declaration
├── Name
├── Type
├── Modifiers
├── Initializer
├── Variable Kind
├── Scope
├── Origin
└── Diagnostics
```

## 16.3 Local Variable Constraints

- Variable Scope 必须明确或部分明确。
- Type 必须明确或 Unknown。
- Initializer 可缺失。
- Variable Name 必须在所属 Scope 中满足必要的冲突检查。
- Variable Identity 不得依赖 Slot Index。
- Variable Lifetime Metadata 不应成为 AST 的核心语法字段。

---

# 17. Type AST

## 17.1 Type 分类

```mermaid
flowchart TD
    A[Type AST] --> B[Primitive Type]
    A --> C[Reference Type]
    A --> D[Array Type]
    A --> E[Parameterized Type]
    A --> F[Wildcard Type]
    A --> G[Type Variable]
    A --> H[Intersection Type]
    A --> I[Union Type]
    A --> J[Void Type]
    A --> K[Unknown Type]
```

## 17.2 Primitive Type

支持：

- byte
- short
- int
- long
- float
- double
- char
- boolean

## 17.3 Reference Type

```text
Reference Type
├── Qualified Name
├── Type Arguments
├── Enclosing Type
└── Origin
```

支持：

- Simple Type。
- Qualified Type。
- Nested Type。
- Member Type。

## 17.4 Array Type

```text
Array Type
├── Component Type
├── Dimensions
├── Dimension Annotations
└── Origin
```

必须支持多维数组与维度 Annotation。

## 17.5 Parameterized Type

示例：

```java
List<String>
Map<String, Integer>
Outer<String>.Inner<Long>
```

模型：

```text
Parameterized Type
├── Raw Type
├── Type Arguments
├── Enclosing Type
└── Origin
```

## 17.6 Wildcard Type

支持：

```java
?
? extends Number
? super Integer
```

模型：

```text
Wildcard Type
├── Bound Kind
│   ├── Unbounded
│   ├── Extends
│   └── Super
├── Bound Type
└── Origin
```

## 17.7 Type Variable

```text
Type Variable
├── Name
├── Bounds
├── Declaration Owner
└── Origin
```

## 17.8 Intersection Type

支持：

```java
T extends Serializable & Comparable<T>
```

## 17.9 Union Type

支持：

```java
catch (IOException | SQLException ex)
```

## 17.10 Unknown Type

Unknown Type 是正式 AST 类型，用于：

- Type Inference 失败。
- Metadata 不完整。
- Generic 信息丢失。
- Recovery Conflict。
- Unsupported Type Structure。

Unknown Type 必须保留相关诊断及来源。

---

# 18. Generic AST

## 18.1 Generic Declaration

```text
Generic Declaration
├── Type Parameters
├── Type Parameter Names
├── Bounds
├── Annotations
└── Origin
```

## 18.2 Generic Usage

支持：

- Type Parameter Declaration。
- Generic Method。
- Generic Class。
- Parameterized Type。
- Wildcard。
- Bound。
- Generic Invocation Candidate。

## 18.3 Erasure Constraints

Java Class 文件可能仅保留 Erased Descriptor，Generic Signature 信息可能缺失。

AST 必须区分：

- Recovered Generic。
- Metadata Generic。
- Inferred Generic Candidate。
- Erased Type。
- Unknown Generic。

不得将推断出来的 Generic Type 伪装为原始签名中明确存在的内容。

---

# 19. Modifier AST

## 19.1 Modifier Model

```text
Modifier
├── Visibility
├── abstract
├── static
├── final
├── synchronized
├── native
├── strictfp
├── transient
├── volatile
├── sealed
├── non-sealed
├── default
└── Unknown Modifier
```

## 19.2 Modifier Constraints

- Modifier 必须按声明类型验证合法性。
- Visibility 互斥关系必须检查。
- Synthetic 不属于 Java Source Modifier。
- Bridge 不属于 Java Source Modifier。
- Bytecode Flags 与 Java AST Modifiers 必须分离。
- Unknown Modifier 必须可保留。

---

# 20. Annotation AST

## 20.1 Annotation Model

```text
Annotation
├── Annotation Type
├── Arguments
├── Named Arguments
├── Origin
└── Diagnostics
```

## 20.2 Annotation Expression

```java
@Override
@Deprecated
@SuppressWarnings("unchecked")
```

支持：

- Marker Annotation。
- Single Element Annotation。
- Normal Annotation。
- Nested Annotation。
- Array Annotation Value。

## 20.3 Annotation Constraints

- Annotation Type 必须明确或 Unknown。
- Argument 类型必须支持。
- Value 必须保留。
- 不允许将 Annotation 当作普通方法调用。
- Retention 信息不得与 AST Annotation 使用信息混淆。

---

# 21. Expression AST

## 21.1 Expression 分类

```mermaid
flowchart TD
    A[Expression] --> B[Literal]
    A --> C[Name]
    A --> D[Binary]
    A --> E[Unary]
    A --> F[Assignment]
    A --> G[Conditional]
    A --> H[Cast]
    A --> I[Invocation]
    A --> J[Field Access]
    A --> K[Array Access]
    A --> L[Object Creation]
    A --> M[Array Creation]
    A --> N[Lambda]
    A --> O[Method Reference]
    A --> P[Instanceof]
    A --> Q[Class Literal]
    A --> R[This]
    A --> S[Super]
    A --> T[Unknown]
```

## 21.2 Literal

支持：

- Integer Literal。
- Long Literal。
- Float Literal。
- Double Literal。
- Boolean Literal。
- Character Literal。
- String Literal。
- Null Literal。

Literal AST 必须保留必要的 Type / Value 信息。

## 21.3 Name Expression

```text
Name Expression
├── Identifier
├── Binding Candidate
├── Type Candidate
└── Origin
```

Name Expression 不代表 Binding 已成功解析。

## 21.4 Binary Expression

```text
Binary Expression
├── Left
├── Operator
├── Right
└── Origin
```

支持：

- Arithmetic。
- Relational。
- Equality。
- Logical。
- Bitwise。
- Shift。

## 21.5 Unary Expression

支持：

- Unary Plus。
- Unary Minus。
- Logical Not。
- Bitwise Not。
- Prefix Increment。
- Prefix Decrement。
- Postfix Increment。
- Postfix Decrement。

## 21.6 Assignment Expression

支持：

- Simple Assignment。
- Compound Assignment。

Compound Assignment 包括：

- `+=`
- `-=`
- `*=`
- `/=`
- `%=`
- `&=`
- `|=`
- `^=`
- `<<=`
- `>>=`
- `>>>=`

## 21.7 Conditional Expression

```java
condition ? trueExpression : falseExpression
```

必须保留：

- Condition。
- True Expression。
- False Expression。
- Type Candidate。
- Origin。

## 21.8 Cast Expression

```java
(Type) expression
```

支持：

- Primitive Cast。
- Reference Cast。
- Generic Cast Candidate。
- Unknown Cast。

## 21.9 Method Invocation Expression

```java
receiver.method(arguments)
ClassName.method(arguments)
method(arguments)
```

模型：

```text
Method Invocation
├── Receiver
├── Method Name
├── Type Arguments
├── Arguments
├── Invocation Kind
├── Binding
└── Origin
```

## 21.10 Field Access Expression

```java
object.field
ClassName.field
this.field
super.field
```

## 21.11 Array Access Expression

```java
array[index]
```

## 21.12 Object Creation Expression

```java
new Type(arguments)
```

支持：

- Constructor Arguments。
- Type Arguments。
- Anonymous Class Body。
- Qualified Instance Creation。
- Unknown Construction。

## 21.13 Array Creation Expression

支持：

```java
new int[10]
new String[2][3]
new int[] {1, 2, 3}
```

## 21.14 Lambda Expression

支持：

```java
x -> x + 1
(a, b) -> a + b
() -> execute()
```

模型：

```text
Lambda Expression
├── Parameters
├── Body
├── Functional Type Candidate
├── Captured Variables
└── Origin
```

## 21.15 Method Reference

支持：

```java
String::valueOf
obj::execute
ClassName::new
```

分类：

- Static Method Reference。
- Bound Instance Method Reference。
- Unbound Instance Method Reference。
- Constructor Reference。
- Array Constructor Reference。

## 21.16 Instanceof Expression

支持：

```java
value instanceof String
value instanceof String text
```

包含 Pattern Candidate 支持。

## 21.17 Class Literal

支持：

```java
String.class
int.class
void.class
```

## 21.18 This / Super

支持：

- This Expression。
- Qualified This。
- Super Expression。
- Qualified Super。

## 21.19 Unknown Expression

Unknown Expression 必须具备：

```text
Unknown Expression
├── Reason
├── Recovered Operands
├── Raw Semantic Reference
├── Origin
└── Diagnostics
```

Unknown Expression 必须能够嵌入合法 AST 的部分结构中。

---

# 22. Statement AST

## 22.1 Statement 分类

```mermaid
flowchart TD
    A[Statement] --> B[Block]
    A --> C[Expression Statement]
    A --> D[Variable Declaration Statement]
    A --> E[If]
    A --> F[Switch]
    A --> G[While]
    A --> H[Do While]
    A --> I[For]
    A --> J[Enhanced For]
    A --> K[Return]
    A --> L[Throw]
    A --> M[Break]
    A --> N[Continue]
    A --> O[Try]
    A --> P[Synchronized]
    A --> Q[Assert]
    A --> R[Label]
    A --> S[Unknown]
```

## 22.2 Block Statement

```text
Block
├── Statements
├── Scope
├── Origin
└── Diagnostics
```

Block 用于组织多个 Statement，并建立局部作用域。

## 22.3 Expression Statement

支持合法 Java Expression Statement：

- Assignment。
- Method Invocation。
- Object Creation。
- Increment / Decrement。

不得将任意 Expression 自动转换为 Expression Statement。

## 22.4 Variable Declaration Statement

```java
int count = 10;
String name;
```

## 22.5 If Statement

```java
if (condition) {
    thenStatement;
} else {
    elseStatement;
}
```

模型：

```text
If Statement
├── Condition
├── Then Statement
├── Else Statement (Optional)
└── Origin
```

## 22.6 Switch Statement

支持：

- Traditional Switch。
- Switch Expression Candidate。
- Case Label。
- Default Label。
- Fallthrough。
- Rule Case Candidate。

Switch AST 必须保留 Case 的顺序。

## 22.7 While Statement

```java
while (condition) {
    body;
}
```

## 22.8 Do-While Statement

```java
do {
    body;
} while (condition);
```

## 22.9 For Statement

```java
for (int i = 0; i < n; i++) {
    body;
}
```

模型：

```text
For Statement
├── Initializers
├── Condition
├── Updates
├── Body
└── Origin
```

## 22.10 Enhanced For Statement

```java
for (String item : items) {
    process(item);
}
```

模型：

```text
Enhanced For
├── Variable
├── Iterable Expression
├── Body
└── Origin
```

## 22.11 Return Statement

支持：

- Void Return。
- Value Return。
- Unknown Return。

## 22.12 Throw Statement

```java
throw exception;
```

## 22.13 Break / Continue

支持：

- Unlabeled Break。
- Labeled Break。
- Unlabeled Continue。
- Labeled Continue。

## 22.14 Try Statement

```java
try {
    body;
} catch (Exception e) {
    handler;
} finally {
    cleanup;
}
```

支持：

- Try Block。
- Catch Clauses。
- Finally Block。
- Resource Specification。

## 22.15 Synchronized Statement

```java
synchronized (lock) {
    body;
}
```

必须保留 Monitor Expression 及其 Body。

## 22.16 Assert Statement

```java
assert condition;
assert condition : message;
```

## 22.17 Labeled Statement

```java
label:
    statement;
```

## 22.18 Unknown Statement

Unknown Statement 必须：

- 保留来源。
- 保留关联 Semantic Model。
- 支持局部恢复。
- 支持诊断。
- 不破坏 Block 结构。

---

# 23. Scope Architecture

## 23.1 Scope 定义

Scope 用于描述 Java AST 中 Declaration 的可见性、生命周期及名称解析范围。

## 23.2 Scope 类型

```mermaid
flowchart TD
    A[Scope] --> B[Compilation Scope]
    A --> C[Type Scope]
    A --> D[Method Scope]
    A --> E[Block Scope]
    A --> F[Loop Scope]
    A --> G[Catch Scope]
    A --> H[Lambda Scope]
    A --> I[Resource Scope]
```

## 23.3 Scope Model

```text
Scope
├── Scope ID
├── Scope Kind
├── Parent Scope
├── Child Scopes
├── Declarations
├── Name Index
├── Start / End Context
└── Diagnostics
```

## 23.4 Scope Constraints

- Scope 必须支持嵌套。
- Scope 必须支持 Declaration Index。
- Scope 必须支持名称冲突检查。
- Scope 必须支持 Shadowing。
- Scope 必须支持部分恢复。
- Scope 不得以 Local Slot 替代。
- Scope 不得以 CFG Block 替代。
- Scope 与 JVM Local Variable 生命周期必须分离。

## 23.5 Name Resolution

Name Resolution 负责将 Name Expression 与 Declaration Candidate 关联。

解析结果：

```text
Name Resolution
├── Resolved
├── Ambiguous
├── Unresolved
├── Partial
└── Unknown
```

Name Resolution 必须支持：

- Local Variables。
- Parameters。
- Fields。
- Methods。
- Types。
- Type Parameters。
- Nested Declarations。
- Shadowing。

反编译场景下允许 Unresolved Name，不能因为缺少完整依赖信息而伪造 Binding。

---

# 24. Parent / Child Relationship

## 24.1 Node Relationship

AST 必须支持：

- Parent。
- Children。
- Sibling。
- Ancestor。
- Descendant。
- Containment。
- Reference。

## 24.2 Relationship 分类

| Relationship | 说明 |
|---|---|
| Structural Parent | 结构父节点 |
| Structural Child | 结构子节点 |
| Semantic Reference | 语义引用 |
| Declaration Reference | 声明关联 |
| Type Reference | 类型关联 |
| Origin Reference | 来源关联 |

## 24.3 Relationship Constraints

- Structural Relationship 必须形成合法 AST 层级。
- AST Structural Parent 不得形成环。
- Semantic Reference 允许跨层引用。
- Reference 不应被当作 Child。
- Declaration Reference 不得破坏 AST Tree。
- Node Removal 必须检查关联引用。

---

# 25. AST Storage Model

## 25.1 设计要求

Classveil AST 应采用 Rust 友好的 Arena / Indexed Storage 设计。

推荐：

- Node ID。
- Typed Node ID。
- Arena。
- Index-Based Reference。
- Immutable Snapshot。
- Controlled Mutation。

## 25.2 Arena Model

```mermaid
flowchart TD
    A[AST Arena] --> B[Declaration Arena]
    A --> C[Statement Arena]
    A --> D[Expression Arena]
    A --> E[Type Arena]
    A --> F[Annotation Arena]
    A --> G[Auxiliary Arena]
    H[Node ID Registry] --> A
```

## 25.3 Storage Constraints

- Node Reference 不依赖 Rust 内存地址。
- 避免大量 Box 递归分配。
- 支持节点索引。
- 支持节点遍历。
- 支持 Transformation。
- 支持 Snapshot。
- 支持 Origin 查询。
- 支持 Diagnostics 查询。

## 25.4 Typed Node ID

推荐：

```rust
struct ExprId(u32);
struct StmtId(u32);
struct DeclId(u32);
struct TypeId(u32);
struct ScopeId(u32);
struct AnnotationId(u32);
```

不同 Node 类型使用不同 ID，避免错误引用。

---

# 26. AST Traversal

## 26.1 Traversal Types

- Pre-Order。
- Post-Order。
- Breadth-First。
- Depth-First。
- Declaration Traversal。
- Expression Traversal。
- Statement Traversal。
- Scope Traversal。
- Origin Traversal。

## 26.2 Visitor Pattern

AST Engine 必须提供统一 Traversal API。

```text
AST Visitor
├── Visit Compilation Unit
├── Visit Declaration
├── Visit Type
├── Visit Statement
├── Visit Expression
├── Visit Annotation
└── Visit Unknown Node
```

## 26.3 Visitor Constraints

- Visitor 不修改 AST。
- Traversal 顺序必须稳定。
- Unknown Node 必须可访问。
- 支持局部停止。
- 支持 Skip Children。
- 支持 Diagnostics 收集。

---

# 27. AST Transformation

## 27.1 定义

AST Transformation 用于对 AST 结构执行受控修改。

## 27.2 Transformation 类型

```text
AST Transformation
├── Structural Transformation
├── Expression Transformation
├── Statement Transformation
├── Declaration Transformation
├── Type Transformation
├── Scope Transformation
├── Normalization
└── Recovery Transformation
```

## 27.3 Transformation Pipeline

```mermaid
flowchart TD
    A[AST Snapshot] --> B[Transformation Selection]
    B --> C[Precondition Validation]
    C --> D[Transform]
    D --> E[Relationship Update]
    E --> F[Scope Update]
    F --> G[Origin Update]
    G --> H[AST Validation]
    H --> I[New Snapshot]
```

## 27.4 Transformation Requirements

- 必须具有明确范围。
- 必须具有 Precondition。
- 必须具有 Transformation Rule。
- 必须维护 Structural Relationship。
- 必须维护 Scope。
- 必须维护 Origin。
- 必须维护 Diagnostics。
- 必须验证 Transformation Result。
- 失败必须允许回滚。

## 27.5 Transformation History

```text
Transformation Record
├── Transformation ID
├── Target Nodes
├── Before Snapshot
├── After Snapshot
├── Transformation Kind
├── Origin
├── Validation Result
└── Diagnostics
```

---

# 28. AST Validation

## 28.1 Validation 分类

| Validation | 说明 |
|---|---|
| Structural | Tree 结构是否合法 |
| Node Type | 节点字段组合是否合法 |
| Declaration | 声明结构是否合法 |
| Scope | Scope Relationship 合法 |
| Type | 类型结构合法 |
| Expression | 表达式结构合法 |
| Statement | 语句结构合法 |
| Reference | Reference 合法 |
| Origin | 来源映射完整 |
| Transformation | 变换结果合法 |

## 28.2 Structural Validation

检查：

- Node ID 唯一。
- Parent / Child 合法。
- Structural Cycle 不存在。
- Child Node 类型合法。
- 必要字段存在。
- Node Kind 与实际结构一致。

## 28.3 Declaration Validation

检查：

- Name。
- Modifier。
- Type。
- Parameter。
- Constructor。
- Method。
- Field。
- Generic。
- Declaration Relationship。

## 28.4 Expression Validation

检查：

- Operand 数量。
- Operand Type。
- Operator。
- Precedence Metadata。
- Evaluation Order。
- Expression Context。
- Unknown Expression。

## 28.5 Statement Validation

检查：

- Statement 结构。
- Block。
- Condition。
- Loop。
- Return。
- Break / Continue。
- Try / Catch / Finally。
- Synchronized。

## 28.6 Validation Result

```text
AST Validation Result
├── Valid
├── Valid With Warnings
├── Partial
├── Invalid
└── Unknown
```

Validation 不要求整个 AST 必须 Valid 才能继续源码生成。

---

# 29. AST Diagnostics

## 29.1 Diagnostic 分类

- AST Construction Error。
- Structural Error。
- Type Error。
- Scope Error。
- Declaration Error。
- Expression Error。
- Statement Error。
- Unsupported Language Feature。
- Unknown Node。
- Recovery Conflict。
- Origin Mapping Error。
- Transformation Error。

## 29.2 Diagnostic Model

```text
AST Diagnostic
├── Diagnostic ID
├── Severity
├── Category
├── Node ID
├── Origin
├── Message
├── Recovery Action
└── Context
```

## 29.3 Severity

- Info。
- Warning。
- Error。
- Critical。

---

# 30. Source Origin Mapping

## 30.1 定义

Source Origin Mapping 用于将 AST 节点映射到原始 Java Class 文件中的相关指令、IR、Semantic Node 及恢复过程。

## 30.2 Origin Model

```text
AST Origin
├── Class ID
├── Method ID
├── IR Node IDs
├── Semantic Node IDs
├── Basic Block IDs
├── Instruction Offsets
├── Bytecode Ranges
├── Recovery Pass IDs
└── Mapping Confidence
```

## 30.3 Mapping Types

- Exact。
- One-to-One。
- One-to-Many。
- Many-to-One。
- Region Mapping。
- Approximate。
- Unknown。

## 30.4 Origin Requirements

- AST Transformation 不得无故丢失 Origin。
- Synthetic Node 可以没有直接 Bytecode Origin。
- Generated Node 必须标记。
- Origin 必须支持反向查询。
- Origin 必须支持源码质量评估。
- Origin 必须支持 UI 定位。

---

# 31. Partial AST 与 Recovery AST

## 31.1 定义

Partial AST 表示仅部分恢复完成的 AST。

## 31.2 Partial AST 原因

- Semantic Recovery 失败。
- Type Inference 不完整。
- CFG 不完整。
- Exception Structure 不完整。
- Unsupported Language Feature。
- Recovery Conflict。
- Resource Limit。
- Malformed Input。

## 31.3 Recovery AST Model

```text
Recovery AST
├── Complete Nodes
├── Partial Nodes
├── Unknown Nodes
├── Invalid Nodes
├── Diagnostics
├── Origin
└── Recovery Status
```

## 31.4 Recovery Status

- Complete。
- Partial。
- Recovered With Warnings。
- Failed。
- Unknown。

## 31.5 Constraints

- Partial AST 仍然必须保持可遍历。
- Unknown Node 仍然必须保持结构合法。
- Invalid Node 必须明确标记。
- Source Generator 必须能够处理 Partial AST。
- 不允许将整个 AST 失败作为默认回退。

---

# 32. AST 与 Semantic Recovery 协作

## 32.1 Mapping

```mermaid
flowchart TD
    A[Semantic Model] --> B[Semantic Node Mapping]
    B --> C[Declaration Mapping]
    B --> D[Expression Mapping]
    B --> E[Statement Mapping]
    B --> F[Control Mapping]
    B --> G[Type Mapping]
    C --> H[AST Construction]
    D --> H
    E --> H
    F --> H
    G --> H
    H --> I[Scope Construction]
    I --> J[AST Validation]
```

## 32.2 Mapping Rules

| Semantic Model | AST |
|---|---|
| Semantic Expression | Expression AST |
| Semantic Statement | Statement AST |
| Recovered Variable | Variable Declaration / Name |
| Semantic Branch | If / Conditional / Switch |
| Semantic Loop | While / Do-While / For |
| Semantic Invocation | Method Invocation |
| Semantic Construction | Object Creation |
| Semantic Region | Block / Structured Statement |
| Semantic Type | Type AST |
| Unknown Semantic | Unknown AST Node |

## 32.3 Mapping Constraints

- Mapping 必须保持语义。
- 不应仅按 Semantic Node Kind 机械映射。
- Context 必须参与映射。
- Expression 与 Statement Context 必须区分。
- Declaration Identity 必须保留。
- Source Origin 必须传递。
- Unknown Semantic 必须允许 Fallback。

---

# 33. AST 与 Source Generator 协作

## 33.1 Boundary

AST Engine 负责：

- AST Construction。
- AST Validation。
- Scope。
- Node Relationship。
- Transformation。
- Origin Mapping。

Source Generator 负责：

- Java Syntax Rendering。
- Whitespace。
- Indentation。
- Line Break。
- Parentheses。
- Formatting。
- Source Output。

## 33.2 Generator Contract

AST 必须向 Source Generator 提供：

- Valid Structural Model。
- Node Kind。
- Declaration Order。
- Expression Tree。
- Statement Tree。
- Type Structure。
- Modifier。
- Annotation。
- Partial / Unknown Information。
- Origin Metadata。

## 33.3 禁止职责混合

AST Engine 不应直接：

- 拼接完整 Java Source。
- 管理缩进。
- 管理输出文件。
- 写入磁盘。
- 决定最终输出目录。
- 管理 UI 显示格式。

---

# 34. Incremental AST

## 34.1 失效原因

- Semantic Model 变化。
- Recovery Result 变化。
- AST Transformation。
- Scope 变化。
- Type Mapping 变化。
- Declaration Mapping 变化。
- Source Origin 变化。

## 34.2 Incremental Pipeline

```mermaid
flowchart TD
    A[Semantic Change] --> B[Impact Analysis]
    B --> C[AST Node Invalidation]
    C --> D[Reconstruct Affected Nodes]
    D --> E[Relationship Update]
    E --> F[Scope Update]
    F --> G[Validation]
    G --> H[New AST Snapshot]
```

## 34.3 Requirements

- AST Snapshot 必须明确版本。
- Node ID 在可行情况下保持稳定。
- 失效范围必须可追踪。
- Scope 必须更新。
- Parent / Child 必须一致。
- Origin 必须更新。
- 允许局部重建。
- 无法确定影响范围时允许完整重建。

---

# 35. Rust Module Architecture

```text
classveil-java-ast/
├── src/
│   ├── lib.rs
│   ├── arena/
│   │   ├── mod.rs
│   │   ├── ast_arena.rs
│   │   └── node_registry.rs
│   ├── ids/
│   │   ├── mod.rs
│   │   └── node_ids.rs
│   ├── compilation_unit/
│   │   ├── mod.rs
│   │   ├── package_decl.rs
│   │   └── import_decl.rs
│   ├── declaration/
│   │   ├── mod.rs
│   │   ├── class.rs
│   │   ├── interface.rs
│   │   ├── enum.rs
│   │   ├── annotation_decl.rs
│   │   ├── record.rs
│   │   ├── method.rs
│   │   ├── constructor.rs
│   │   ├── field.rs
│   │   └── variable.rs
│   ├── expression/
│   │   ├── mod.rs
│   │   ├── literal.rs
│   │   ├── name.rs
│   │   ├── binary.rs
│   │   ├── unary.rs
│   │   ├── assignment.rs
│   │   ├── conditional.rs
│   │   ├── cast.rs
│   │   ├── invocation.rs
│   │   ├── field_access.rs
│   │   ├── array_access.rs
│   │   ├── object_creation.rs
│   │   ├── array_creation.rs
│   │   ├── lambda.rs
│   │   ├── method_reference.rs
│   │   ├── instanceof.rs
│   │   ├── class_literal.rs
│   │   ├── this_expr.rs
│   │   ├── super_expr.rs
│   │   └── unknown.rs
│   ├── statement/
│   │   ├── mod.rs
│   │   ├── block.rs
│   │   ├── expression_stmt.rs
│   │   ├── variable_stmt.rs
│   │   ├── if_stmt.rs
│   │   ├── switch_stmt.rs
│   │   ├── while_stmt.rs
│   │   ├── do_while_stmt.rs
│   │   ├── for_stmt.rs
│   │   ├── enhanced_for.rs
│   │   ├── return_stmt.rs
│   │   ├── throw_stmt.rs
│   │   ├── break_stmt.rs
│   │   ├── continue_stmt.rs
│   │   ├── try_stmt.rs
│   │   ├── synchronized_stmt.rs
│   │   ├── assert_stmt.rs
│   │   ├── labeled_stmt.rs
│   │   └── unknown.rs
│   ├── types/
│   │   ├── mod.rs
│   │   ├── primitive.rs
│   │   ├── reference.rs
│   │   ├── array.rs
│   │   ├── parameterized.rs
│   │   ├── wildcard.rs
│   │   ├── type_variable.rs
│   │   ├── intersection.rs
│   │   ├── union.rs
│   │   └── unknown.rs
│   ├── generics/
│   │   ├── mod.rs
│   │   └── type_parameters.rs
│   ├── annotations/
│   │   ├── mod.rs
│   │   ├── annotation.rs
│   │   └── annotation_value.rs
│   ├── modifiers/
│   │   ├── mod.rs
│   │   └── modifier.rs
│   ├── scope/
│   │   ├── mod.rs
│   │   ├── scope.rs
│   │   ├── scope_builder.rs
│   │   └── name_resolution.rs
│   ├── relationships/
│   │   ├── mod.rs
│   │   └── node_relationships.rs
│   ├── traversal/
│   │   ├── mod.rs
│   │   ├── visitor.rs
│   │   └── walker.rs
│   ├── transformation/
│   │   ├── mod.rs
│   │   ├── transformer.rs
│   │   └── transformation_history.rs
│   ├── mapping/
│   │   ├── mod.rs
│   │   └── semantic_mapping.rs
│   ├── validation/
│   │   ├── mod.rs
│   │   ├── structural.rs
│   │   ├── declaration.rs
│   │   ├── expression.rs
│   │   ├── statement.rs
│   │   ├── scope.rs
│   │   └── reference.rs
│   ├── origin/
│   │   ├── mod.rs
│   │   └── source_origin.rs
│   ├── diagnostics/
│   │   ├── mod.rs
│   │   └── diagnostic.rs
│   ├── snapshot/
│   │   ├── mod.rs
│   │   └── ast_snapshot.rs
│   └── incremental/
│       ├── mod.rs
│       └── invalidation.rs
└── tests/
```

---

# 36. Testing Strategy

## 36.1 Compilation Unit Tests

- Package。
- Import。
- Multiple Types。
- Nested Types。
- Annotation。
- Unknown Declaration。

## 36.2 Declaration Tests

- Class。
- Interface。
- Enum。
- Annotation Type。
- Record。
- Method。
- Constructor。
- Field。
- Variable。
- Initializer。

## 36.3 Type Tests

- Primitive。
- Reference。
- Qualified。
- Array。
- Generic。
- Wildcard。
- Type Variable。
- Intersection。
- Union。
- Unknown。

## 36.4 Expression Tests

- Literal。
- Name。
- Binary。
- Unary。
- Assignment。
- Conditional。
- Cast。
- Invocation。
- Field。
- Array。
- Object Creation。
- Lambda。
- Method Reference。
- Instanceof。
- Class Literal。
- This / Super。
- Unknown。

## 36.5 Statement Tests

- Block。
- If。
- Switch。
- While。
- Do-While。
- For。
- Enhanced For。
- Return。
- Throw。
- Break / Continue。
- Try。
- Synchronized。
- Assert。
- Label。
- Unknown。

## 36.6 Scope Tests

- Nested Scope。
- Shadowing。
- Name Conflict。
- Declaration Resolution。
- Partial Scope。
- Unknown Declaration。

## 36.7 Transformation Tests

- Node Insertion。
- Node Removal。
- Node Replacement。
- Scope Update。
- Origin Preservation。
- Validation。
- Rollback。

## 36.8 Recovery Tests

- Complete AST。
- Partial AST。
- Unknown Node。
- Invalid Node。
- Unsupported Feature。
- Semantic Mapping Failure。
- Origin Mapping Failure。

---

# 37. Architecture Decision Records

| ADR | 决策 | 状态 |
|---|---|---|
| AST-ADR-001 | 自研 Java AST | Accepted |
| AST-ADR-002 | AST 与 Semantic Model 分离 | Accepted |
| AST-ADR-003 | AST 不以文本为核心 | Accepted |
| AST-ADR-004 | Typed Node ID | Accepted |
| AST-ADR-005 | Arena / Indexed Storage | Accepted |
| AST-ADR-006 | Declaration 类型体系独立建模 | Accepted |
| AST-ADR-007 | Expression 与 Statement 分离 | Accepted |
| AST-ADR-008 | Type AST 独立建模 | Accepted |
| AST-ADR-009 | Generic AST 独立建模 | Accepted |
| AST-ADR-010 | Annotation AST 独立建模 | Accepted |
| AST-ADR-011 | Scope 与 Slot 分离 | Accepted |
| AST-ADR-012 | Parent / Child 与 Semantic Reference 分离 | Accepted |
| AST-ADR-013 | Unknown Node 正式支持 | Accepted |
| AST-ADR-014 | Partial AST 正式支持 | Accepted |
| AST-ADR-015 | Visitor 作为 Traversal 机制 | Accepted |
| AST-ADR-016 | Transformation 采用受控机制 | Accepted |
| AST-ADR-017 | AST Validation 独立 | Accepted |
| AST-ADR-018 | Source Origin 全程保留 | Accepted |
| AST-ADR-019 | AST Engine 不负责 Source Rendering | Accepted |
| AST-ADR-020 | Incremental AST 支持局部更新 | Accepted |

---

# 38. Acceptance Criteria

- [x] AST Engine 定位明确。
- [x] AST 与 Semantic Model 分离。
- [x] Node Architecture 明确。
- [x] Compilation Unit 明确。
- [x] Class Declaration 明确。
- [x] Interface Declaration 明确。
- [x] Enum Declaration 明确。
- [x] Annotation Declaration 明确。
- [x] Record Declaration 明确。
- [x] Method Declaration 明确。
- [x] Constructor Declaration 明确。
- [x] Field Declaration 明确。
- [x] Variable Declaration 明确。
- [x] Type AST 明确。
- [x] Generic AST 明确。
- [x] Modifier AST 明确。
- [x] Annotation AST 明确。
- [x] Expression AST 明确。
- [x] Statement AST 明确。
- [x] Scope Architecture 明确。
- [x] Parent / Child Relationship 明确。
- [x] AST Storage Model 明确。
- [x] Traversal 明确。
- [x] Transformation 明确。
- [x] Validation 明确。
- [x] Diagnostics 明确。
- [x] Source Origin Mapping 明确。
- [x] Partial AST 明确。
- [x] Semantic Recovery Mapping 明确。
- [x] Source Generator Boundary 明确。
- [x] Incremental AST 明确。
- [x] Rust Module Architecture 明确。
- [x] Testing Strategy 明确。

---

# 39. 后续规范

下一规范：

**JRX-CORE-011《Java 源码生成架构规范》**

重点设计：

1. Source Generator 定位与职责。
2. AST-to-Source Pipeline。
3. Java Syntax Rendering。
4. Expression Rendering。
5. Statement Rendering。
6. Declaration Rendering。
7. Type Rendering。
8. Operator Precedence 与 Parentheses。
9. Formatting Policy。
10. Indentation。
11. Line Break。
12. Import Optimization。
13. Naming Policy。
14. Unknown Node Rendering。
15. Partial Source Generation。
16. Source Mapping。
17. Output Quality。
18. Source Generator Validation。
19. Incremental Generation。
20. Multi-file Output。

