# JRX-CORE-011《Java 源码生成架构规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-CORE-011 |
| 规范名称 | Java 源码生成架构规范 |
| 产品 | Classveil |
| 规范系列 | JRX-CORE |
| 版本 | V1.0 |
| 状态 | 正式设计规范 |
| 技术语言 | Rust |
| 前置规范 | JRX-CORE-001 ～ JRX-CORE-010 |

---

# 1. 规范目的

建立 Classveil 自研 Java Source Generator，负责将 Java AST 转换为 Java 源码文本，形成完整的源码输出能力。

Source Generator 是 Classveil Java 反编译引擎的最后一个核心语言处理环节。

本规范定义：

- AST-to-Source Pipeline
- Java Syntax Rendering
- Declaration Rendering
- Type Rendering
- Expression Rendering
- Statement Rendering
- Operator Precedence
- Parentheses Management
- Formatting Policy
- Indentation
- Line Break
- Import Management
- Naming Policy
- Unknown Node Rendering
- Partial Source Generation
- Source Mapping
- Output Quality
- Validation
- Incremental Generation
- Multi-file Output

---

# 2. 设计目标

## 2.1 核心目标

| 目标 | 说明 |
|---|---|
| Source Rendering | AST 转换为 Java 源码 |
| Syntax Correctness | 保证生成结构符合 Java 语法 |
| Semantic Preservation | 尽可能保持 AST 所表达的语义 |
| Deterministic Output | 相同 AST 和配置生成一致结果 |
| Readability | 生成可阅读源码 |
| Formatting | 支持统一格式化 |
| Partial Generation | 支持不完整 AST |
| Unknown Handling | 支持未知节点 |
| Source Mapping | 输出位置关联 AST 与原始字节码 |
| Validation | 生成前后检查 |
| Incremental | 支持局部重新生成 |
| Multi-Version | 支持不同 Java 语言版本 |

## 2.2 非目标

Source Generator 不负责：

- Java 编译器。
- Java 代码执行。
- JVM 执行。
- AST 构建。
- 字节码生成。
- 语义恢复。
- CFG 分析。
- DFG 分析。
- 类型推断。
- Java 运行时环境管理。
- Maven/Gradle 构建。
- 依赖下载。
- 目标程序运行。

---

# 3. Source Generator 架构定位

## 3.1 核心流程

```mermaid
flowchart TD
    A[Java Class / Archive] --> B[Class File Engine]
    B --> C[Bytecode Engine]
    C --> D[JVM Semantic Engine]
    D --> E[IR Engine]
    E --> F[CFG / DFG / Type Inference]
    F --> G[Java Semantic Recovery]
    G --> H[Java AST Engine]
    H --> I[AST Validation]
    I --> J[Source Generator]
    J --> K[Generated Source]
    K --> L[Output Validation]
    L --> M[Source Artifact]
```

## 3.2 Source Generator 定位

Source Generator 位于：

- Java Semantic Recovery 之后。
- Java AST 之后。
- Output Artifact 之前。

它是语言模型输出层，不是分析层。

## 3.3 Source Generator 职责

- 接收 AST Snapshot。
- 接收 Source Generation Configuration。
- 验证 AST。
- 构建生成计划。
- 管理 Import。
- 管理 Naming。
- 管理 Formatting。
- 渲染声明。
- 渲染表达式。
- 渲染语句。
- 渲染类型。
- 管理 Parentheses。
- 生成 Source Mapping。
- 生成 Diagnostics。
- 输出 Source Artifact。

---

# 4. Source Generator Architecture

## 4.1 组件结构

```mermaid
flowchart TD
    A[Source Generator] --> B[Generation Coordinator]
    B --> C[AST Preflight]
    B --> D[Generation Plan]
    D --> E[Import Manager]
    D --> F[Name Resolver]
    D --> G[Formatting Context]
    D --> H[Rendering Engine]
    H --> I[Declaration Renderer]
    H --> J[Statement Renderer]
    H --> K[Expression Renderer]
    H --> L[Type Renderer]
    H --> M[Annotation Renderer]
    H --> N[Comment Renderer]
    H --> O[Unknown Renderer]
    B --> P[Source Mapping Engine]
    B --> Q[Output Validator]
    B --> R[Diagnostics Engine]
```

## 4.2 Generation Coordinator

负责：

- Generation Request。
- AST Snapshot。
- Generation Configuration。
- Pipeline Coordination。
- Cancellation。
- Resource Limits。
- Diagnostics。
- Output Assembly。

## 4.3 Generation Plan

Generation Plan 在渲染前建立。

包含：

- Compilation Unit Plan。
- Declaration Plan。
- Import Plan。
- Naming Plan。
- Formatting Plan。
- Partial Recovery Plan。
- Unknown Node Plan。
- Source Mapping Plan。

## 4.4 Rendering Engine

Rendering Engine 将 AST Node 转换为 Syntax Output。

各 Renderer 必须遵守统一接口，不得独立修改全局 Formatting Context。

---

# 5. Generation Request

## 5.1 Request Model

```text
Source Generation Request
├── AST Snapshot
├── Target Language Version
├── Formatting Profile
├── Naming Policy
├── Import Policy
├── Recovery Policy
├── Output Mode
├── Source Mapping Policy
├── Validation Policy
└── Resource Limits
```

## 5.2 Generation Modes

| Mode | 说明 |
|---|---|
| Complete | 尽可能生成完整源码 |
| Partial | 允许部分结构输出 |
| Strict | 遇到严重 AST 问题时停止 |
| Best Effort | 尽可能输出可阅读源码 |
| Analysis | 生成源码与映射，不写文件 |

## 5.3 Generation Result

```text
Source Generation Result
├── Generated Source
├── Generation Status
├── Diagnostics
├── Source Mapping
├── Generation Metrics
├── AST Snapshot ID
└── Configuration Snapshot
```

## 5.4 Generation Status

- Complete。
- Complete With Warnings。
- Partial。
- Failed。
- Cancelled。

---

# 6. Generation Pipeline

## 6.1 Pipeline

```mermaid
flowchart TD
    A[Generation Request] --> B[AST Preflight]
    B --> C[AST Validation]
    C --> D[Generation Plan]
    D --> E[Import Analysis]
    E --> F[Name Resolution]
    F --> G[Formatting Context]
    G --> H[Syntax Rendering]
    H --> I[Source Mapping]
    I --> J[Output Validation]
    J --> K[Source Artifact]
```

## 6.2 Pipeline Stage

| Stage | 职责 |
|---|---|
| Preflight | 输入与配置检查 |
| AST Validation | AST 结构检查 |
| Generation Planning | 构建生成计划 |
| Import Analysis | Import 规划 |
| Name Resolution | 名称与类型输出策略 |
| Formatting Setup | 格式化上下文 |
| Syntax Rendering | Java 文本生成 |
| Mapping | 输出映射 |
| Output Validation | 生成结果检查 |
| Artifact Assembly | 输出 Artifact |

## 6.3 Pipeline Constraints

- Pipeline 必须确定性执行。
- Rendering 不得改变 AST。
- Import Plan 必须在主体渲染前完成。
- Formatting Policy 必须统一。
- Unknown Node 必须支持。
- Partial AST 必须支持。
- Pipeline 必须支持取消。
- Pipeline 必须受到资源限制。

---

# 7. Syntax Output Model

## 7.1 不直接拼接字符串

禁止将所有 Renderer 设计为大量字符串拼接操作。

不推荐：

```rust
let source = format!(
    "public class {} {{ {} }}",
    name,
    body
);
```

这种方式容易导致：

- 缩进不一致。
- 换行冲突。
- Parentheses 错误。
- Source Mapping 困难。
- Unknown Node 难以处理。
- 输出位置难以追踪。
- Formatting Policy 无法统一。

## 7.2 Syntax Output

Source Generator 应采用结构化 Syntax Output / Document Model。

```text
Document
├── Text
├── Line
├── SoftLine
├── HardLine
├── Indent
├── Group
├── Nest
├── Join
└── Source Marker
```

## 7.3 Document Model

```mermaid
flowchart TD
    A[Document] --> B[Text]
    A --> C[Line]
    A --> D[Soft Line]
    A --> E[Hard Line]
    A --> F[Group]
    A --> G[Nest]
    A --> H[Indent]
    A --> I[Join]
    A --> J[Source Marker]
```

## 7.4 Document Node

| Node | 功能 |
|---|---|
| Text | 输出文本 |
| Line | 可折叠换行 |
| SoftLine | 组内可空格或换行 |
| HardLine | 强制换行 |
| Group | 组合格式化单元 |
| Nest | 增加缩进层级 |
| Indent | 增加缩进 |
| Join | 组合文档节点 |
| Marker | Source Mapping 标记 |

## 7.5 Rendering

Document Model 最终由 Layout Renderer 转换为：

- Text。
- Line Break。
- Indentation。
- Output Offset。
- Source Mapping。

---

# 8. Formatting Architecture

## 8.1 Formatting Profile

Formatting Profile 必须独立于 AST。

```text
Formatting Profile
├── Indentation
├── Line Width
├── Line Ending
├── Brace Style
├── Blank Line Policy
├── Import Ordering
├── Expression Formatting
├── Declaration Formatting
├── Comment Formatting
└── Annotation Formatting
```

## 8.2 Formatting Profile 类型

- Default。
- Compact。
- Readable。
- Custom。

## 8.3 Default Profile

Classveil 默认采用：

- 4 Spaces Indentation。
- 不使用 Tab 作为缩进。
- LF Line Ending。
- K&R Brace Style。
- 单行表达式优先。
- 超长表达式适度换行。
- 声明之间保留可读空行。
- Import 按稳定顺序排列。
- 保留必要注释。
- 不追求与原始源码格式完全一致。

## 8.4 Formatting Configuration

```text
Formatting Configuration
├── Indent Width = 4
├── Indent Style = Spaces
├── Line Ending = LF
├── Max Line Width = 120
├── Brace Style = K&R
├── Blank Lines Between Members = 1
├── Blank Lines Between Types = 2
├── Trailing Comma Policy = Java Compatible
└── Comment Preservation = Enabled
```

## 8.5 Line Width

Max Line Width 是布局优化目标，不是绝对语法限制。

超过行宽时：

- 尝试 Group Break。
- 尝试参数换行。
- 尝试 Binary Expression 换行。
- 尝试 Chain Expression 换行。
- 不破坏语法结构。
- 不为达到行宽而产生语义变化。

---

# 9. Indentation

## 9.1 Indentation Model

```text
Indent Context
├── Indent Level
├── Indent Width
├── Indent Style
└── Current Nesting
```

## 9.2 Indentation Rules

| Structure | Indentation |
|---|---|
| Class Body | +1 |
| Method Body | +1 |
| Block Body | +1 |
| Switch Body | +1 |
| Case Body | Policy Defined |
| Continuation Line | Configurable |
| Nested Expression | Layout Controlled |

## 9.3 Indentation Constraints

- Indentation 必须由 Layout Renderer 管理。
- Renderer 不得直接计算绝对空格数量。
- Nested Block 必须使用统一 Nest Context。
- 不得出现重复缩进。
- Unknown Node 必须遵守当前 Context。

---

# 10. Line Break Architecture

## 10.1 Line Break 类型

- Mandatory Line Break。
- Optional Line Break。
- Group Line Break。
- Continuation Line Break。
- Blank Line。

## 10.2 Line Break Policy

```mermaid
flowchart TD
    A[Document Layout] --> B{Line Width}
    B -->|Fits| C[Flat Layout]
    B -->|Does Not Fit| D[Broken Layout]
    C --> E[Render]
    D --> F[Group Break]
    F --> E
```

## 10.3 Break Priority

优先考虑：

1. Syntax Correctness。
2. Readability。
3. Structure Preservation。
4. Configured Line Width。
5. Minimal Unnecessary Breaks。

---

# 11. Declaration Rendering

## 11.1 Declaration Renderer

```mermaid
flowchart TD
    A[Declaration Renderer] --> B[Class]
    A --> C[Interface]
    A --> D[Enum]
    A --> E[Annotation Type]
    A --> F[Record]
    A --> G[Method]
    A --> H[Constructor]
    A --> I[Field]
    A --> J[Variable]
    A --> K[Initializer]
```

## 11.2 Class Rendering

生成结构：

```java
[Annotations]
[Modifiers] class Name [TypeParameters] [Extends] [Implements] {
    Members
}
```

规则：

- Annotation 独立行。
- Modifier 按稳定顺序。
- Class Header 必须完整表达可恢复信息。
- Body 成员顺序默认保持 AST 顺序。
- Nested Type 必须按声明顺序生成。
- 空 Class Body 必须合法输出。

## 11.3 Interface Rendering

支持：

- Type Parameters。
- Extended Interfaces。
- Constant Fields。
- Abstract Methods。
- Default Methods。
- Static Methods。
- Private Methods。
- Nested Types。

## 11.4 Enum Rendering

Enum Constant 必须：

- 保留声明顺序。
- 正确输出参数。
- 正确输出 Constant-Specific Body。
- 处理 Constant 与 Member 之间分隔符。
- 正确处理空 Enum。
- 正确处理无 Member Enum。

## 11.5 Annotation Type Rendering

支持：

- Annotation Declaration。
- Annotation Member。
- Default Value。
- Annotation Member Type。
- Nested Annotation。

## 11.6 Record Rendering

支持：

- Record Header。
- Record Components。
- Generic Parameters。
- Implements。
- Constructors。
- Methods。
- Nested Types。

## 11.7 Method Rendering

```java
[Annotations]
[Modifiers] [Type Parameters] ReturnType Name(Parameters) [Throws] {
    Body
}
```

支持：

- Abstract Method。
- Interface Method。
- Default Method。
- Static Method。
- Private Method。
- Native Method。
- Generic Method。

## 11.8 Constructor Rendering

```java
[Modifiers] ConstructorName(Parameters) [Throws] {
    [this(...) / super(...)]
    Body
}
```

必须遵守 Constructor Invocation 位置规则。

## 11.9 Field Rendering

支持：

- Annotation。
- Modifier。
- Type。
- Name。
- Initializer。
- Constant Field。

## 11.10 Variable Rendering

支持：

- Local Variable。
- Parameter。
- Catch Parameter。
- Resource Variable。
- Enhanced For Variable。
- Pattern Variable。

---

# 12. Type Rendering

## 12.1 Type Renderer

```mermaid
flowchart TD
    A[Type Renderer] --> B[Primitive]
    A --> C[Reference]
    A --> D[Array]
    A --> E[Parameterized]
    A --> F[Wildcard]
    A --> G[Type Variable]
    A --> H[Intersection]
    A --> I[Union]
    A --> J[Void]
    A --> K[Unknown]
```

## 12.2 Primitive Rendering

直接输出 Java Primitive Keywords。

## 12.3 Reference Rendering

支持：

- Simple Name。
- Qualified Name。
- Nested Type。
- Type Arguments。

## 12.4 Array Rendering

支持：

- Single Dimension。
- Multi-Dimension。
- Annotated Dimensions。
- Array Type Nesting。

## 12.5 Generic Rendering

```java
List<String>
Map<String, Integer>
```

## 12.6 Wildcard Rendering

```java
?
? extends Number
? super Integer
```

## 12.7 Type Variable Rendering

```java
T
T extends Number
T extends Serializable & Comparable<T>
```

## 12.8 Union Type Rendering

```java
IOException | SQLException
```

仅在合法的 Java 语法上下文中生成。

## 12.9 Unknown Type Rendering

Unknown Type 处理策略：

- 使用可信候选类型。
- 使用保守合法类型。
- 采用 Partial Output。
- 输出诊断。
- 必要时生成注释标记。

不得直接输出非法 Type Token。

---

# 13. Expression Rendering

## 13.1 Expression Renderer

Expression Renderer 必须支持所有 JRX-CORE-010 定义的 Expression Node。

## 13.2 Operator Precedence

Renderer 必须维护 Java Operator Precedence。

| 优先级 | 运算类别 | 示例 |
|---|---|---|
| 1 | Postfix | `a++` |
| 2 | Unary | `!a`, `-a` |
| 3 | Multiplicative | `a * b` |
| 4 | Additive | `a + b` |
| 5 | Shift | `a << b` |
| 6 | Relational | `a < b` |
| 7 | Equality | `a == b` |
| 8 | Bitwise AND | `a & b` |
| 9 | Bitwise XOR | `a ^ b` |
| 10 | Bitwise OR | `a \| b` |
| 11 | Logical AND | `a && b` |
| 12 | Logical OR | `a \|\| b` |
| 13 | Conditional | `a ? b : c` |
| 14 | Assignment | `a = b` |
| 15 | Lambda | `x -> x` |

> 上表是渲染层的优先级分组概要。具体 Operator 必须采用 Java Language Specification 定义的精确优先级及结合性，不以表格序号直接代替实现定义。

## 13.3 Parentheses Management

Parentheses Management 是 Expression Renderer 的核心功能。

必须依据：

- Parent Operator。
- Child Operator。
- Precedence。
- Associativity。
- Operand Position。
- Expression Context。
- AST Semantics。

决定是否需要括号。

## 13.4 Parentheses Rules

```mermaid
flowchart TD
    A[Render Child Expression] --> B[Get Parent Context]
    B --> C[Compare Precedence]
    C --> D[Check Associativity]
    D --> E[Check Operand Position]
    E --> F{Parentheses Required?}
    F -->|Yes| G[Wrap Expression]
    F -->|No| H[Render Directly]
```

## 13.5 Examples

AST：

```text
a + (b * c)
```

输出：

```java
a + b * c
```

AST：

```text
(a + b) * c
```

输出：

```java
(a + b) * c
```

AST：

```text
a - (b - c)
```

输出：

```java
a - (b - c)
```

AST：

```text
(a - b) - c
```

输出：

```java
a - b - c
```

## 13.6 Associativity

必须处理：

- Left Associative。
- Right Associative。
- Non-Associative Context。

不能仅通过 Precedence 判断是否移除括号。

## 13.7 Evaluation Order

Renderer 必须保留 AST 的 Evaluation Order。

不得为了简化表达式而：

- 调换操作数。
- 合并不等价表达式。
- 删除可能有副作用的调用。
- 将多个 Expression 重新排列。
- 将 Expression 展平造成语义变化。

## 13.8 Invocation Rendering

支持：

```java
method()
object.method()
ClassName.method()
this.method()
super.method()
```

参数：

- 按原顺序。
- 保留表达式。
- 支持 Generic Invocation。
- 支持复杂参数换行。

## 13.9 Object Creation

支持：

```java
new Object()
new HashMap<String, Integer>()
new Outer().new Inner()
```

以及 Anonymous Class Body。

## 13.10 Lambda Rendering

支持：

```java
x -> x + 1
(a, b) -> a + b
() -> execute()
```

必须遵守 Lambda Parameter Syntax：

- 单个明确参数可按 AST 信息生成省略括号形式。
- 多参数必须合法输出。
- Typed Parameters 必须保留。
- Unknown Lambda Body 必须安全回退。

## 13.11 Method Reference Rendering

支持：

```java
ClassName::method
object::method
ClassName::new
Type[]::new
```

## 13.12 Expression Formatting

支持：

- Inline。
- Multiline。
- Parameter Wrapping。
- Argument Wrapping。
- Binary Expression Wrapping。
- Chain Wrapping。
- Conditional Wrapping。

---

# 14. Statement Rendering

## 14.1 Statement Renderer

支持：

- Block。
- Expression Statement。
- Variable Declaration。
- If。
- Switch。
- While。
- Do-While。
- For。
- Enhanced For。
- Return。
- Throw。
- Break。
- Continue。
- Try。
- Synchronized。
- Assert。
- Label。
- Unknown Statement。

## 14.2 Block Rendering

```java
{
    statement1;
    statement2;
}
```

规则：

- Block 内部缩进。
- 非空 Block 具有必要换行。
- 空 Block 可以采用 `{}` 或多行形式，遵循 Formatting Profile。
- Nested Block 正确叠加缩进。

## 14.3 If Rendering

```java
if (condition) {
    statement;
} else {
    statement;
}
```

支持：

- Else If。
- Single Statement。
- Block。
- Unknown Statement。

Classveil 默认将需要恢复可读性或存在多条语句的分支统一规范为 Block。

## 14.4 Loop Rendering

支持：

- While。
- Do-While。
- For。
- Enhanced For。

Renderer 不得改变 Loop Condition 或 Body 的执行顺序。

## 14.5 Switch Rendering

支持：

- Case。
- Default。
- Fallthrough。
- Statement Case。
- Rule Case Candidate。

Case 顺序必须保留。

## 14.6 Return / Throw Rendering

支持：

```java
return;
return value;
throw exception;
```

## 14.7 Try Rendering

支持：

```java
try (Resource resource = acquire()) {
    execute();
} catch (Exception e) {
    handle(e);
} finally {
    cleanup();
}
```

必须正确生成：

- Resources。
- Catch Clauses。
- Multi-Catch。
- Finally。
- Partial Try Structure。

## 14.8 Synchronized Rendering

```java
synchronized (lock) {
    execute();
}
```

## 14.9 Assert Rendering

```java
assert condition;
assert condition : message;
```

## 14.10 Unknown Statement Rendering

Unknown Statement 输出策略：

1. 优先渲染已恢复的子结构。
2. 不输出非法 Java Token。
3. 在允许的上下文输出 Recovery Comment。
4. 保留原始来源。
5. 生成诊断。

示例：

```java
// Classveil: statement recovery incomplete
```

Recovery Comment 不能代替真实执行逻辑，但可以作为明确的源码恢复标记。

---

# 15. Import Management

## 15.1 Import Manager

Import Manager 负责：

- 收集 AST 中使用的类型。
- 分析 Qualified Type。
- 计算 Import Candidate。
- 识别冲突。
- 决定 Simple Name 或 Qualified Name。
- 生成 Import Declaration。
- 稳定排序。
- 避免重复 Import。

## 15.2 Import Pipeline

```mermaid
flowchart TD
    A[AST Scan] --> B[Collect Type References]
    B --> C[Build Import Candidates]
    C --> D[Resolve Conflicts]
    D --> E[Determine Simple / Qualified Name]
    E --> F[Apply Import Policy]
    F --> G[Generate Import List]
```

## 15.3 Import Policy

支持：

- Preserve Recovered Imports。
- Optimize Imports。
- Fully Qualified Names。
- Minimal Imports。
- Stable Imports。

## 15.4 Default Policy

Classveil 默认：

- 移除重复 Import。
- 不生成同包不必要 Import。
- 不生成 `java.lang` Import。
- 优先 Simple Name。
- 同名类型冲突时使用 Qualified Name。
- Wildcard Import 默认不主动引入。
- 保留可确认有效的原始 Import。
- 对缺失依赖采用保守策略。

## 15.5 Import Conflict

例如：

```java
import java.util.Date;
import java.sql.Date;
```

同名类型冲突时，必须：

- 保留合法 Import。
- 对冲突类型使用 Qualified Name。
- 避免生成歧义源码。

## 15.6 Import Ordering

默认分组：

1. `java.*`
2. `javax.*`
3. `jakarta.*`
4. Third-party Packages
5. Project Packages
6. Static Imports

组间空行。

排序规则应稳定、可配置。

---

# 16. Naming Policy

## 16.1 定义

Naming Policy 负责生成合法、可读的 Java Identifier。

## 16.2 Naming Sources

名称优先级：

1. 原始 LocalVariableTable 信息。
2. Method Parameter Metadata。
3. Class / Field / Method Metadata。
4. Recovered Name。
5. Semantic Candidate。
6. Type-Based Name。
7. Generated Name。

## 16.3 Generated Naming

当无法恢复原始变量名时：

```text
var_0
var_1
arg_0
arg_1
tmp_0
tmp_1
```

实际生成策略应依据变量语义及作用域选择。

## 16.4 Naming Constraints

- 必须是合法 Java Identifier。
- 必须处理 Java Keywords。
- 必须处理重复名称。
- 必须处理 Scope Conflict。
- 必须处理 Shadowing。
- 必须处理 Unicode Identifier。
- 必须处理特殊字符。
- 必须保持同一 Declaration 引用名称一致。

## 16.5 Naming Consistency

同一个 Variable Declaration 的所有引用必须使用一致名称。

Naming Policy 不得仅依据 AST 出现顺序独立重命名 Name Expression。

---

# 17. Annotation Rendering

## 17.1 Annotation Rendering

支持：

```java
@Override
@SuppressWarnings("unchecked")
@CustomAnnotation(value = "x")
```

## 17.2 Annotation Value

支持：

- Primitive。
- String。
- Class Literal。
- Enum。
- Nested Annotation。
- Array。

## 17.3 Annotation Formatting

- Annotation 默认独立行。
- 多个 Annotation 按 AST 顺序输出。
- 参数较长时支持换行。
- Annotation Value 不允许错误转义。
- Unknown Annotation 必须采用安全回退。

---

# 18. Comment Rendering

## 18.1 Comment Model

支持：

- Line Comment。
- Block Comment。
- Javadoc。
- Recovery Comment。
- Generated Comment。

## 18.2 Comment Policy

- 保留已获取的原始注释。
- 不虚构原始 Javadoc。
- Recovery Comment 必须标识 Classveil。
- Comment Formatting 不得改变注释语义。
- Comment 必须支持 Source Mapping。

## 18.3 Generated Comment

允许输出：

```java
// Decompiled by Classveil
```

是否生成由 Generation Configuration 控制。

---

# 19. Unknown Node Rendering

## 19.1 Unknown Node

Unknown Node 是 AST 恢复过程中正式支持的结构。

## 19.2 Rendering Strategy

```mermaid
flowchart TD
    A[Unknown AST Node] --> B{Known Children?}
    B -->|Yes| C[Render Recoverable Children]
    B -->|No| D[Recovery Comment]
    C --> E[Syntax Context Validation]
    D --> E
    E --> F[Output Diagnostics]
```

## 19.3 Constraints

- 不输出不可信原始文本作为 Java 代码。
- 不输出任意 Binary Data。
- 不执行任何内容。
- 不伪造可编译语句。
- 保留 Unknown 信息。
- 保留 Origin。
- 生成 Recovery Diagnostics。

---

# 20. Partial Source Generation

## 20.1 定义

Partial Source Generation 是对不完整 AST 输出可阅读的 Java 源码片段。

## 20.2 Partial Source 场景

- Method Recovery 不完整。
- Type Recovery 不完整。
- Statement Recovery 不完整。
- Expression Recovery 不完整。
- Unknown Node。
- Unsupported Language Feature。
- CFG Recovery Conflict。

## 20.3 Recovery Policy

```text
Partial Source Policy
├── Preserve Recovered Structure
├── Render Known Nodes
├── Mark Unknown Nodes
├── Avoid Invalid Tokens
├── Emit Diagnostics
├── Preserve Origin
└── Continue Generation
```

## 20.4 Partial Output

Partial Output 必须：

- 尽可能保留合法声明。
- 尽可能保留合法语句。
- 不因一个 Method 失败而丢弃其他 Method。
- 不因一个 Class 失败而丢弃整个 Compilation Unit。
- 对无法生成的结构进行明确标记。
- 提供 Recovery Report。

## 20.5 Strict Mode

Strict Mode 允许：

- 结构性错误停止。
- 关键 Type 错误停止。
- 无法安全渲染的节点停止。

Strict Mode 不应因为普通 Warning 立即失败。

---

# 21. Source Mapping

## 21.1 定义

Source Mapping 将生成源码位置与 AST Node 及原始 Bytecode Origin 建立关联。

## 21.2 Source Mapping Model

```text
Source Mapping
├── Generated File ID
├── AST Node ID
├── Start Offset
├── End Offset
├── Start Line
├── End Line
├── Start Column
├── End Column
├── Original Bytecode Origin
└── Mapping Kind
```

## 21.3 Mapping Kind

- Exact Node Mapping。
- Structural Mapping。
- Expression Mapping。
- Statement Mapping。
- Declaration Mapping。
- Synthetic Mapping。
- Recovery Mapping。

## 21.4 Mapping Requirements

- Node Mapping 必须稳定。
- Offset 必须正确。
- Line / Column 必须统一采用明确的计数规则。
- 支持 AST 查询。
- 支持 Bytecode Offset 反向定位。
- 支持 UI Highlight。
- 支持 Diagnostics 定位。
- 支持生成质量分析。

## 21.5 Mapping Pipeline

```mermaid
flowchart TD
    A[AST Node] --> B[Begin Marker]
    B --> C[Render Document]
    C --> D[End Marker]
    D --> E[Layout Resolution]
    E --> F[Offset Resolution]
    F --> G[Line / Column Resolution]
    G --> H[Source Mapping Artifact]
```

---

# 22. Output Validation

## 22.1 Validation 分类

| Validation | 说明 |
|---|---|
| Text Validation | 输出文本合法 |
| Structural Validation | 声明及结构完整 |
| Syntax Validation | 基础语法结构检查 |
| Import Validation | Import 无明显冲突 |
| Naming Validation | Identifier 合法 |
| Mapping Validation | Source Mapping 正确 |
| Recovery Validation | Partial / Unknown 标记正确 |

## 22.2 Validation Strategy

Classveil 不要求安装 JDK 才能进行基础 Output Validation。

基础 Validation 由内部机制完成：

- Renderer Invariants。
- AST Structural Validation。
- Syntax Context Validation。
- Identifier Validation。
- Import Conflict Validation。
- Output Offset Validation。

## 22.3 Optional External Validation

用户可以在外部环境自行使用 Java Compiler 验证生成源码。

该验证属于可选外部验证，不是 Classveil Core 的运行依赖。

---

# 23. Generation Quality

## 23.1 Quality Dimensions

| Dimension | 说明 |
|---|---|
| Syntax Correctness | 语法正确性 |
| Structural Completeness | 结构完整度 |
| Semantic Preservation | 语义保真度 |
| Readability | 可读性 |
| Formatting Consistency | 格式一致性 |
| Naming Quality | 命名质量 |
| Recovery Transparency | 恢复透明度 |
| Mapping Coverage | 映射覆盖度 |

## 23.2 Quality Metrics

```text
Generation Metrics
├── Total AST Nodes
├── Rendered Nodes
├── Unknown Nodes
├── Partial Nodes
├── Validation Errors
├── Validation Warnings
├── Source Mapping Coverage
├── Generated Line Count
├── Generation Duration
└── Recovery Coverage
```

## 23.3 Quality Constraints

- 质量指标不得替代语义正确性。
- 不得将格式美观作为语义正确的证明。
- Unknown Node 必须影响质量评估。
- Partial Generation 必须影响质量评估。
- Metrics 必须可追溯。

---

# 24. Incremental Generation

## 24.1 定义

Incremental Generation 根据 AST 变化，仅重新生成受影响的输出区域。

## 24.2 Pipeline

```mermaid
flowchart TD
    A[AST Snapshot Change] --> B[Change Detection]
    B --> C[Impact Analysis]
    C --> D[Invalidate Output Regions]
    D --> E[Re-render Nodes]
    E --> F[Re-layout Document]
    F --> G[Update Source Mapping]
    G --> H[Validate Output]
```

## 24.3 Requirements

- AST Node Identity 尽可能保持。
- Output Region 必须可识别。
- Import 变化可能触发全文件重新布局。
- Naming 变化必须更新关联引用。
- Formatting Configuration 变化允许全文件重生成。
- Source Mapping 必须同步更新。

## 24.4 Fallback

无法确定影响范围时，允许执行完整 Source Generation。

正确性优先于增量性能。

---

# 25. Multi-File Source Generation

## 25.1 定义

Multi-File Generation 根据 Java Class / Type 组织源码 Artifact。

## 25.2 Output Structure

```text
Generated Sources
├── Package Directory
│   ├── TypeA.java
│   ├── TypeB.java
│   └── Nested Types
└── Generation Manifest
```

## 25.3 File Naming

- Top-Level Type 名称决定文件名。
- 文件名遵循 Java 类型命名。
- 多 Top-Level Type 按 Java 源文件合法性策略处理。
- Unknown Type 必须使用安全生成名称。
- Filename Collision 必须检测。

## 25.4 Multi-File Pipeline

```mermaid
flowchart TD
    A[Compilation Unit AST] --> B[Type Partitioning]
    B --> C[File Plan]
    C --> D[Package Resolution]
    D --> E[Import Planning]
    E --> F[Per-File Rendering]
    F --> G[Mapping Generation]
    G --> H[Validation]
    H --> I[Source Artifacts]
```

## 25.5 Multi-File Constraints

- 不得覆盖未经授权的用户文件。
- Output Artifact 必须先建立输出计划。
- File Collision 必须显式处理。
- 不得将未知来源文件名直接作为路径。
- Output Path 必须经过安全校验。
- Generation Engine 不负责任意路径写入。

---

# 26. Source Artifact

## 26.1 Artifact Model

```text
Source Artifact
├── Artifact ID
├── File Name
├── Package Name
├── Generated Source
├── Source Mapping
├── Diagnostics
├── Quality Metrics
├── AST Snapshot
├── Generation Configuration
└── Generation Status
```

## 26.2 Artifact Storage

Source Generator 仅产生 Artifact 数据。

文件持久化由 Application / Infrastructure 层负责。

## 26.3 Artifact Requirements

- Artifact 必须独立于 UI。
- Artifact 必须独立于 CLI。
- Artifact 必须具有明确状态。
- Artifact 必须能够重新生成。
- Artifact 必须具有 AST Snapshot 引用。
- Artifact 必须支持 Diagnostics。

---

# 27. Rust Module Architecture

```text
classveil-source-generator/
├── src/
│   ├── lib.rs
│   ├── coordinator/
│   │   ├── mod.rs
│   │   └── generation_coordinator.rs
│   ├── request/
│   │   ├── mod.rs
│   │   ├── generation_request.rs
│   │   └── generation_result.rs
│   ├── plan/
│   │   ├── mod.rs
│   │   └── generation_plan.rs
│   ├── renderer/
│   │   ├── mod.rs
│   │   ├── declaration_renderer.rs
│   │   ├── statement_renderer.rs
│   │   ├── expression_renderer.rs
│   │   ├── type_renderer.rs
│   │   ├── annotation_renderer.rs
│   │   ├── comment_renderer.rs
│   │   └── unknown_renderer.rs
│   ├── document/
│   │   ├── mod.rs
│   │   ├── document.rs
│   │   ├── document_builder.rs
│   │   ├── layout.rs
│   │   ├── group.rs
│   │   └── source_marker.rs
│   ├── formatting/
│   │   ├── mod.rs
│   │   ├── formatting_profile.rs
│   │   ├── indentation.rs
│   │   ├── line_break.rs
│   │   ├── layout_context.rs
│   │   └── formatter.rs
│   ├── precedence/
│   │   ├── mod.rs
│   │   ├── operator_precedence.rs
│   │   ├── associativity.rs
│   │   └── parentheses.rs
│   ├── imports/
│   │   ├── mod.rs
│   │   ├── import_manager.rs
│   │   ├── import_collector.rs
│   │   ├── import_resolver.rs
│   │   └── import_sorter.rs
│   ├── naming/
│   │   ├── mod.rs
│   │   ├── naming_policy.rs
│   │   ├── name_generator.rs
│   │   └── identifier_validator.rs
│   ├── mapping/
│   │   ├── mod.rs
│   │   ├── source_mapping.rs
│   │   ├── mapping_builder.rs
│   │   └── offset_resolver.rs
│   ├── validation/
│   │   ├── mod.rs
│   │   ├── preflight.rs
│   │   ├── output_validator.rs
│   │   └── syntax_context.rs
│   ├── recovery/
│   │   ├── mod.rs
│   │   └── partial_generation.rs
│   ├── artifact/
│   │   ├── mod.rs
│   │   └── source_artifact.rs
│   ├── incremental/
│   │   ├── mod.rs
│   │   └── incremental_generation.rs
├── tests/
│   ├── declaration_rendering.rs
│   ├── expression_rendering.rs
│   ├── statement_rendering.rs
│   ├── type_rendering.rs
│   ├── formatting.rs
│   ├── import_management.rs
│   ├── source_mapping.rs
│   ├── partial_generation.rs
│   └── regression.rs
```

---

# 28. Testing Strategy

## 28.1 Rendering Tests

- Compilation Unit。
- Class。
- Interface。
- Enum。
- Annotation。
- Record。
- Method。
- Constructor。
- Field。
- Variable。

## 28.2 Expression Tests

- Operator Precedence。
- Associativity。
- Parentheses。
- Invocation。
- Field Access。
- Array Access。
- Cast。
- Conditional。
- Lambda。
- Method Reference。
- Object Creation。
- Unknown Expression。

## 28.3 Statement Tests

- Block。
- If / Else。
- Switch。
- Loop。
- Return。
- Throw。
- Break / Continue。
- Try / Catch / Finally。
- Synchronized。
- Assert。
- Label。

## 28.4 Formatting Tests

- Indentation。
- Line Width。
- Line Break。
- Blank Line。
- Brace Style。
- Nested Expressions。
- Long Parameters。
- Long Generic Types。

## 28.5 Import Tests

- Duplicate Import。
- Same Name Conflict。
- Static Import。
- Wildcard。
- Package Type。
- `java.lang`。
- Import Sorting。

## 28.6 Recovery Tests

- Partial AST。
- Unknown Node。
- Missing Type。
- Invalid Expression。
- Invalid Statement。
- Recovery Comment。
- Strict Mode。
- Best Effort Mode。

## 28.7 Source Mapping Tests

- Node Start Offset。
- Node End Offset。
- Line / Column。
- Nested Node Mapping。
- Synthetic Node。
- Unknown Node。
- Transformation Mapping。

## 28.8 Deterministic Tests

相同 AST Snapshot + 相同 Configuration 必须生成一致的源码输出及稳定的 Mapping Result。

---

# 29. Architecture Decision Records

| ADR | 决策 | 状态 |
|---|---|---|
| SG-ADR-001 | 自研 Java Source Generator | Accepted |
| SG-ADR-002 | AST 是唯一结构输入 | Accepted |
| SG-ADR-003 | Renderer 不修改 AST | Accepted |
| SG-ADR-004 | 采用 Document Model | Accepted |
| SG-ADR-005 | Formatting 独立管理 | Accepted |
| SG-ADR-006 | Parentheses 由 Precedence Engine 管理 | Accepted |
| SG-ADR-007 | Import Planning 独立 | Accepted |
| SG-ADR-008 | Naming Policy 独立 | Accepted |
| SG-ADR-009 | Unknown Node 支持 | Accepted |
| SG-ADR-010 | Partial Source Generation 支持 | Accepted |
| SG-ADR-011 | Source Mapping 内置 | Accepted |
| SG-ADR-012 | Output Validation 内置 | Accepted |
| SG-ADR-013 | Incremental Generation 支持 | Accepted |
| SG-ADR-014 | Multi-File Generation 支持 | Accepted |
| SG-ADR-015 | Artifact 与文件持久化分离 | Accepted |
| SG-ADR-016 | Deterministic Generation | Accepted |
| SG-ADR-017 | JDK 不作为 Core Runtime Dependency | Accepted |

---

# 30. Acceptance Criteria

- [x] Source Generator 定位明确。
- [x] Generation Pipeline 明确。
- [x] Generation Request 明确。
- [x] Document Model 明确。
- [x] Formatting Architecture 明确。
- [x] Indentation 明确。
- [x] Line Break 明确。
- [x] Declaration Rendering 明确。
- [x] Type Rendering 明确。
- [x] Expression Rendering 明确。
- [x] Operator Precedence 明确。
- [x] Parentheses Management 明确。
- [x] Statement Rendering 明确。
- [x] Import Management 明确。
- [x] Naming Policy 明确。
- [x] Annotation Rendering 明确。
- [x] Comment Rendering 明确。
- [x] Unknown Node Rendering 明确。
- [x] Partial Generation 明确。
- [x] Source Mapping 明确。
- [x] Output Validation 明确。
- [x] Generation Quality 明确。
- [x] Incremental Generation 明确。
- [x] Multi-File Generation 明确。
- [x] Source Artifact 明确。
- [x] Rust Module Architecture 明确。
- [x] Testing Strategy 明确。

---

# 31. 本规范结论

Java Source Generator 是 Classveil 自研反编译引擎的源码输出核心。

本规范确立了从 AST 到 Java 源码的完整生成架构，确保：

1. AST 与源码文本分离。
2. Rendering 与 Semantic Recovery 分离。
3. Formatting 与 Syntax Rendering 分离。
4. Import 与 Naming 独立规划。
5. Expression Precedence 正确处理。
6. Unknown / Partial AST 可持续输出。
7. Source Mapping 全程保留。
8. Output Validation 独立执行。
9. Multi-File Generation 可统一管理。
10. Core Engine 不依赖 JDK。

Source Generator 不追求简单地把字节码转成文本，而是基于 Java 语言结构，形成可阅读、可追溯、可验证的源码恢复结果。

---

# 32. 下一规范

**JRX-CORE-012《反编译协调与质量评估规范》**

最后一篇核心引擎规范将定义：

- Decompilation Coordinator。
- End-to-End Pipeline。
- Engine Orchestration。
- Stage Dependency。
- Recovery Strategy。
- Fallback Strategy。
- Quality Assessment。
- Source Quality Metrics。
- Confidence Model。
- Error Propagation。
- Resource Governance。
- Cancellation。
- Incremental Decompilation。
- Result Aggregation。
- Regression Evaluation。
- Decompilation Benchmark。

完成 CORE-012 后，JRX-CORE 系列正式闭环。

