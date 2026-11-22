# JRX-M4-009：Java Source Generation 规范

- **规范编号**：JRX-M4-009
- **规范名称**：Java Source Generation 规范
- **所属系列**：JRX-M4 — Java Source Recovery
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：JRX-M1、JRX-M2、JRX-M3、JRX-M4-001 至 JRX-M4-008

---

## 1. 目的

本规范定义 Classveil 将 Java AST 转换为 Java 源码文本的完整技术规范。

核心目标：

1. 将 Java AST 转换为合法 Java 源码。
2. 保持表达式求值顺序和运算符语义。
3. 正确生成类、接口、枚举、注解及 Record。
4. 正确生成字段、方法、构造方法和初始化器。
5. 正确生成变量声明和作用域。
6. 正确生成控制流结构。
7. 正确生成异常处理结构。
8. 正确处理类型、泛型和注解。
9. 自动管理 Import。
10. 提供可配置的源码格式化。
11. 提供源码与 AST、字节码之间的来源映射。
12. 对部分恢复和不支持节点提供明确降级策略。
13. 支持生成结果的语法验证和编译验证。

## 2. 架构定位

### 2.1 整体处理链路

```mermaid
flowchart TD
    A["Java AST"] --> B["AST Validation"]
    B --> C["Generation Planning"]
    C --> D["Type & Import Resolution"]
    D --> E["Declaration Generation"]
    E --> F["Statement Generation"]
    F --> G["Expression Generation"]
    G --> H["Source Formatting"]
    H --> I["Source Mapping"]
    I --> J["Generated Source"]
    J --> K["Syntax Validation"]
    K --> L["Quality Assessment"]
```

### 2.2 职责边界

| 模块 | 职责 |
|---|---|
| M4-008 | Java AST 构建 |
| M4-009 | AST 到 Java 源码生成 |
| M4-010 | Source Fidelity 与 Quality Assessment |
| M4-011 | 类和方法级恢复编排 |
| M4-012 | 测试与验收 |

本规范不负责：

- 重新恢复 Java 表达式。
- 重新分析 JVM 字节码。
- 重新构建 CFG。
- 重新执行 SSA。
- 修改 AST 的原始语义。
- 执行目标程序。

## 3. Source Generation 核心原则

### 3.1 AST-driven

源码生成必须以 Java AST 为唯一常规输入。

不允许绕过 AST 直接从字节码指令拼接 Java 源码。

### 3.2 Syntax Correctness

生成源码必须符合目标 Java Language Version。

### 3.3 Semantic Preservation

源码生成不得改变：

- 表达式求值顺序。
- 方法调用次数。
- 运算符语义。
- 变量绑定。
- 控制流。
- 异常传播。
- 对象初始化顺序。
- 资源关闭顺序。
- 同步语义。

### 3.4 Deterministic Output

相同 AST 和相同配置必须产生确定性输出。

### 3.5 Readability

在不改变语义的前提下，生成可读源码。

### 3.6 Fidelity-aware

生成结果必须区分原始源码可恢复程度和语法可生成程度。

### 3.7 No Silent Loss

未知节点不能被静默删除。

### 3.8 Reproducibility

源码生成过程必须保留配置、版本和诊断信息，支持结果复现。

## 4. 输入与输出模型

### 4.1 Generation Request

```rust
pub struct SourceGenerationRequest {
    pub ast: JavaAstRef,
    pub options: SourceGenerationOptions,
    pub target: SourceGenerationTarget,
}
```

### 4.2 Generation Target

```rust
pub struct SourceGenerationTarget {
    pub language_version: JavaLanguageVersion,
    pub encoding: SourceEncoding,
    pub output_layout: OutputLayout,
}
```

### 4.3 Generation Options

```rust
pub struct SourceGenerationOptions {
    pub formatting: FormattingOptions,
    pub imports: ImportOptions,
    pub naming: SourceNamingOptions,
    pub partial_policy: PartialGenerationPolicy,
    pub source_mapping: bool,
    pub include_diagnostics: bool,
    pub preserve_debug_names: bool,
}
```

### 4.4 Generation Result

```rust
pub struct SourceGenerationResult {
    pub generated_units: Vec<GeneratedCompilationUnit>,
    pub status: SourceGenerationStatus,
    pub diagnostics: Vec<GenerationDiagnostic>,
    pub statistics: GenerationStatistics,
}
```

### 4.5 Generated Compilation Unit

```rust
pub struct GeneratedCompilationUnit {
    pub unit_id: CompilationUnitId,
    pub file_name: String,
    pub package_name: Option<String>,
    pub source: String,
    pub source_map: Option<GeneratedSourceMap>,
    pub status: GeneratedUnitStatus,
}
```

### 4.6 状态模型

```rust
pub enum SourceGenerationStatus {
    Complete,
    Partial,
    Approximate,
    Unsupported,
    Failed,
}
```

```rust
pub enum GeneratedUnitStatus {
    Generated,
    GeneratedWithWarnings,
    Partial,
    Unsupported,
    Failed,
}
```

不得因为源码文本成功输出，就把语义恢复状态标记为 Complete。

## 5. 总体架构

### 5.1 组件结构

```mermaid
flowchart TB
    A["Source Generation API"] --> B["AST Preflight Validator"]
    B --> C["Generation Planner"]
    C --> D["Type Renderer"]
    C --> E["Import Resolver"]
    C --> F["Declaration Renderer"]
    F --> G["Statement Renderer"]
    G --> H["Expression Renderer"]
    D --> I["Source Writer"]
    E --> I
    H --> I
    I --> J["Formatter"]
    J --> K["Source Map Builder"]
    K --> L["Output Validator"]
    L --> M["Generated Source Artifact"]
```

### 5.2 逻辑组件

| 组件 | 职责 |
|---|---|
| SourceGenerationService | 用例入口 |
| AstPreflightValidator | 生成前 AST 检查 |
| GenerationPlanner | 生成计划 |
| TypeRenderer | Java 类型文本 |
| ImportResolver | Import 管理 |
| DeclarationRenderer | 声明生成 |
| StatementRenderer | 语句生成 |
| ExpressionRenderer | 表达式生成 |
| SourceWriter | 文本写入 |
| Formatter | 格式化 |
| SourceMapBuilder | 源码映射 |
| OutputValidator | 输出验证 |

### 5.3 分层约束

Renderer 负责 Java 语法生成。

Formatter 负责格式和布局。

ImportResolver 负责名称解析和 Import 组织。

SourceWriter 负责字符输出、缩进和位置跟踪。

这些组件不得互相承担不属于自身的职责。

## 6. Generation Planning

### 6.1 目标

在开始输出文本之前，对 Compilation Unit 建立生成计划。

### 6.2 生成计划

```rust
pub struct SourceGenerationPlan {
    pub compilation_unit_id: CompilationUnitId,
    pub package_plan: PackageGenerationPlan,
    pub import_plan: ImportGenerationPlan,
    pub declaration_plan: Vec<DeclarationGenerationPlan>,
    pub diagnostics: Vec<GenerationDiagnostic>,
    pub status: GenerationPlanStatus,
}
```

### 6.3 Planning 阶段

| 阶段 | 名称 |
|---|---|
| P0 | AST Preflight |
| P1 | Target Version Validation |
| P2 | Type Reference Collection |
| P3 | Import Resolution |
| P4 | Name Conflict Resolution |
| P5 | Declaration Ordering |
| P6 | Partial Node Policy |
| P7 | Source Layout Planning |
| P8 | Publish Generation Plan |

### 6.4 Declaration Ordering

必须保持 Java 语言要求的成员语义。

特别注意：

- 字段声明顺序。
- 静态初始化器顺序。
- 实例初始化器顺序。
- 构造方法执行顺序。
- 枚举常量顺序。
- 嵌套类型顺序。

不得为了代码整洁而任意排序字段或初始化器。

## 7. Java Type Rendering

### 7.1 类型生成

```rust
pub trait JavaTypeRenderer {
    fn render(
        &self,
        ty: &JavaTypeNode,
        context: &mut GenerationContext,
    ) -> Result<RenderedType, GenerationError>;
}
```

### 7.2 Primitive Type

直接生成对应 Java 类型名称。

### 7.3 Named Type

根据 Import Plan 决定生成：

- 简单名称。
- 完整限定名称。
- 同包类型名称。

### 7.4 Array Type

支持：

```java
int[] values;
String[][] names;
```

数组维度必须保留。

### 7.5 Parameterized Type

支持：

```java
List<String>
Map<String, Integer>
```

不能将 Generic Signature 缺失的类型自动补全为猜测泛型。

### 7.6 Wildcard

支持：

```java
List<?>
List<? extends Number>
List<? super Integer>
```

### 7.7 Type Variable

支持：

```java
<T>
<T extends Number>
<T extends Number & Comparable<T>>
```

必须保证类型参数在合法声明范围内。

### 7.8 Intersection Type

主要用于类型边界和类型约束。

不得在不合法的 Java 类型位置直接生成交叉类型表达式。

### 7.9 Union Type

主要用于 Multi-Catch：

```java
catch (IOException | SQLException ex) {
}
```

不得把 Union Type 作为普通字段或局部变量类型输出。

### 7.10 Unknown Type

策略：

1. 优先使用有证据支持的可表达类型。
2. 可以使用合法的保守类型时，记录降级诊断。
3. 无法保证类型安全时，标记 Unsupported。
4. 禁止输出不存在的类型名称。

## 8. Import Resolution

### 8.1 目标

根据 AST 中所有类型引用生成正确 Import。

### 8.2 Import 模型

```rust
pub struct ImportGenerationPlan {
    pub explicit_imports: Vec<String>,
    pub static_imports: Vec<String>,
    pub wildcard_imports: Vec<String>,
    pub conflicts: Vec<ImportConflict>,
    pub diagnostics: Vec<GenerationDiagnostic>,
}
```

### 8.3 Import 分类

- 普通 Import。
- Static Import。
- Wildcard Import。
- 同包引用。
- java.lang 隐式引用。

### 8.4 冲突处理

例如两个包存在同名类型：

```java
com.example.alpha.User
com.example.beta.User
```

必须选择合法的名称表达策略：

- 对一个类型使用 Import。
- 对另一个类型使用完整限定名称。

不能生成两个冲突的简单名称 Import。

### 8.5 默认策略

V1 默认：

- 优先显式 Import。
- 不主动生成 Wildcard Import。
- 同包类型不生成 Import。
- java.lang 类型不生成普通 Import。
- 冲突类型使用完整限定名称。
- Static Import 仅在有明确语义依据时生成。

### 8.6 Import 排序

采用确定性排序：

1. 普通 Import。
2. Static Import。
3. 每组内部按完整名称字典序排序。

组间空行由 Formatter 配置决定。

### 8.7 不完整类型信息

不确定类型不应产生伪造 Import。

## 9. Declaration Rendering

### 9.1 Package

```java
package com.example.application;
```

无 Package Declaration 时不生成 package 语句。

### 9.2 Import

由 ImportResolver 提供计划。

Renderer 不得自行重复收集和判断 Import。

### 9.3 Class

```java
public class Example {
}
```

必须生成：

- Modifier。
- Annotation。
- 类型参数。
- Superclass。
- Interfaces。
- Members。

### 9.4 Interface

正确生成 Interface 继承和方法声明。

### 9.5 Enum

必须保持 Enum Constant 顺序。

有字段、构造方法或其他成员时，正确生成分号分隔。

### 9.6 Annotation Type

正确生成 Annotation Member 和 Default Value。

### 9.7 Record

仅在目标 Java 版本支持并且 AST 有充分证据时生成 Record。

### 9.8 Field

支持：

```java
private final int count = 10;
```

多个 Declarator 必须保持原始语义。

不能把具有不同类型或初始化顺序要求的字段合并成一个声明。

### 9.9 Method

生成：

- Modifier。
- Annotation。
- Type Parameters。
- Return Type。
- Name。
- Parameters。
- Throws。
- Body。

Abstract 和 Native 方法不生成普通方法体。

### 9.10 Constructor

支持：

- 构造方法名称。
- 参数。
- Throws。
- this(...)。
- super(...)。
- 构造方法主体。

显式构造方法调用必须位于目标 Java 版本允许的位置。

### 9.11 Initializer

分别生成静态和实例初始化器。

必须保持原始初始化顺序。

### 9.12 Annotation

支持：

```java
@Override
@SuppressWarnings("unchecked")
```

复杂 Annotation Value 由表达式 Renderer 处理。

## 10. Expression Rendering

### 10.1 核心要求

表达式生成是源码生成中最容易引入语义错误的部分。

必须严格处理：

- 运算符优先级。
- 结合性。
- 左右操作数。
- 求值顺序。
- 类型转换。
- 短路行为。
- 副作用。
- 前缀与后缀差异。

### 10.2 Expression Renderer

```rust
pub trait ExpressionRenderer {
    fn render(
        &self,
        expression: &Expression,
        context: &mut GenerationContext,
        parent_precedence: Option<ExpressionPrecedence>,
    ) -> Result<RenderedExpression, GenerationError>;
}
```

### 10.3 运算符优先级

| 优先级 | 类别 | 运算符 |
|---|---|---|
| 1 | Primary | `()`, `[]`, `.`, Method Call |
| 2 | Unary | `++`, `--`, `+`, `-`, `!`, `~` |
| 3 | Multiplicative | `*`, `/`, `%` |
| 4 | Additive | `+`, `-` |
| 5 | Shift | `<<`, `>>`, `>>>` |
| 6 | Relational | `<`, `>`, `<=`, `>=`, instanceof |
| 7 | Equality | `==`, `!=` |
| 8 | Bitwise AND | `&` |
| 9 | Bitwise XOR | `^` |
| 10 | Bitwise OR | `|` |
| 11 | Logical AND | `&&` |
| 12 | Logical OR | `||` |
| 13 | Conditional | `?:` |
| 14 | Assignment | `=`, `+=`, `-=`, 等 |

具体实现必须遵守目标 Java 语法规则。

### 10.4 Parentheses

Renderer 必须依据父子表达式优先级和结合性决定是否添加括号。

不能仅根据运算符优先级判断。

例如：

```java
a - (b - c)
```

与：

```java
a - b - c
```

语义不同，括号不能被错误删除。

### 10.5 Binary Expression

必须保持操作数顺序。

不能把：

```java
a() + b()
```

转换成：

```java
b() + a()
```

即使在某些情况下数学结果相同，也可能改变副作用和异常行为。

### 10.6 Logical Expression

`&&` 和 `||` 必须保留短路求值。

不能将它们替换为 `&` 和 `|`。

### 10.7 Numeric Promotion

源码生成器必须尊重 AST 类型信息。

不能通过简单文本拼接丢失：

- Primitive Widening。
- Numeric Promotion。
- Cast。
- Integer Overflow 语义。
- Long 运算。
- Float/Double 运算。

### 10.8 Floating Point Literal

必须生成合法的 Float/Double 字面量。

需要避免：

- 类型后缀丢失。
- 精度变化。
- 非法指数形式。
- 负零语义丢失。
- NaN/Infinity 表示错误。

### 10.9 String 和 Char Escape

必须正确转义：

- 引号。
- 反斜杠。
- 换行。
- 制表符。
- 控制字符。
- Unicode 字符。

不得生成非法 Java 字面量。

### 10.10 Cast

Cast 必须保留必要的运行时类型检查。

只有经过类型验证的安全转换才允许省略。

### 10.11 Assignment

复合赋值必须保持原有语义。

不能简单将：

```java
value += expression;
```

转换为：

```java
value = value + expression;
```

因为复杂左值表达式可能涉及求值次数和副作用差异。

### 10.12 Method Invocation

必须保留：

- 调用目标。
- 参数顺序。
- 类型参数。
- 静态与实例调用语义。
- 必要的显式接收者。
- 方法重载解析约束。

### 10.13 Lambda

根据 AST Body 形式生成：

```java
value -> transform(value)
```

或者：

```java
value -> {
    return transform(value);
}
```

不能随意改变 Lambda 的返回语义。

### 10.14 Method Reference

支持：

```java
String::valueOf
System.out::println
ArrayList::new
```

无法确定合法目标时降级为普通 Lambda 需要有充分的类型和调用语义证据。

### 10.15 Array

正确生成数组创建和初始化：

```java
new int[10]
new int[][] {{1, 2}, {3, 4}}
```

### 10.16 Unknown Expression

不得静默输出 `null`、`0` 或空表达式。

默认策略：

- 标记生成失败或 Partial。
- 输出诊断。
- 保留关联来源。
- 允许调用方选择是否输出非可编译的诊断占位文本。

## 11. Statement Rendering

### 11.1 Block

```java
{
    statement;
}
```

缩进由 Formatter 管理。

### 11.2 Variable Declaration

```java
int count = 10;
```

变量名称、类型、初始化表达式来自 AST。

### 11.3 If

正确生成 If/Else 和嵌套分支。

### 11.4 Switch

支持传统 Switch：

```java
switch (value) {
    case 1:
        consume();
        break;
    default:
        fallback();
}
```

必须保持 Fall-through 语义。

### 11.5 Switch Expression

仅在目标版本支持时生成：

```java
int result = switch (value) {
    case 1 -> 10;
    default -> 20;
};
```

必须保持结果值语义和 Yield 关系。

### 11.6 While / Do-While / For

必须保持：

- 条件执行时机。
- 初始化顺序。
- 更新顺序。
- Break 目标。
- Continue 目标。

### 11.7 Enhanced For

只有 AST 已经可靠恢复 Enhanced For 时才能生成。

### 11.8 Break / Continue

必须保持标签和目标结构。

不能因为输出更简洁就删除必要标签。

### 11.9 Return / Throw

必须保留返回表达式、异常对象和原始控制流。

### 11.10 Synchronized

必须保证 Monitor 进入和退出语义与恢复结构一致。

### 11.11 Assert

仅在 AST 有充分证据时生成。

### 11.12 Unknown Statement

不能将 Unknown Statement 变成空语句。

必须通过 Partial Policy 决定输出行为。

## 12. Exception Rendering

### 12.1 Try-Catch

支持：

```java
try {
    execute();
} catch (IOException ex) {
    handle(ex);
}
```

### 12.2 Multi-Catch

支持：

```java
catch (IOException | SQLException ex) {
}
```

### 12.3 Finally

支持：

```java
try {
    execute();
} finally {
    cleanup();
}
```

### 12.4 Try-With-Resources

支持：

```java
try (InputStream input = open()) {
    consume(input);
}
```

必须遵守资源关闭顺序和异常语义。

### 12.5 不可靠恢复

如果 AST 中只有低置信度 Finally Candidate，不得直接生成 finally。

应保留显式清理路径或标记 Unsupported。

## 13. Modifier 和 Annotation Rendering

### 13.1 Modifier

Modifier 输出必须根据声明上下文和目标 Java 版本验证。

不能简单输出字节码 Access Flags 的所有标志。

### 13.2 Synthetic / Bridge

Synthetic 和 Bridge 是字节码层属性。

不能直接生成同名 Java Modifier。

### 13.3 Annotation

Annotation 输出必须符合 Java Annotation 语法。

如果元数据无法确定原始书写形式，可以生成语义等价的合法形式，并标记来源差异。

### 13.4 注解顺序

在没有明确顺序证据时使用稳定确定性排序。

如果顺序可能影响工具或框架行为，则优先保留可获得的原始顺序。

## 14. Source Formatting

### 14.1 格式化职责

Formatter 只负责文本格式。

不得修改 AST 语义。

### 14.2 配置模型

```rust
pub struct FormattingOptions {
    pub indentation: IndentationStyle,
    pub indent_size: u8,
    pub line_ending: LineEnding,
    pub max_line_width: Option<u16>,
    pub blank_lines_between_members: u8,
    pub spaces_around_operators: bool,
    pub brace_style: BraceStyle,
}
```

### 14.3 Indentation

```rust
pub enum IndentationStyle {
    Spaces,
    Tabs,
}
```

### 14.4 Line Ending

```rust
pub enum LineEnding {
    Lf,
    CrLf,
}
```

### 14.5 Brace Style

```rust
pub enum BraceStyle {
    SameLine,
    NextLine,
}
```

### 14.6 默认格式

V1 默认：

- 4 个空格缩进。
- LF 换行。
- 左大括号同行。
- 右大括号独立成行。
- 运算符两侧空格。
- 方法和类型成员之间空行。
- 不使用 Wildcard Import。

### 14.7 格式稳定性

相同 AST、配置和版本必须产生相同文本。

格式化不得引入随机排序或依赖 HashMap 遍历顺序。

## 15. Source Writer

### 15.1 职责

SourceWriter 统一负责：

- 文本追加。
- 缩进。
- 换行。
- 空格。
- 当前字符位置。
- 行列位置。
- Source Map 事件记录。

### 15.2 模型

```rust
pub struct SourceWriter {
    pub output: String,
    pub indentation_level: usize,
    pub line: u32,
    pub column: u32,
    pub offset: u64,
}
```

### 15.3 Source Span

```rust
pub struct SourceSpan {
    pub start_offset: u64,
    pub end_offset: u64,
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: u32,
    pub end_column: u32,
}
```

字符偏移和字节偏移必须明确区分。

Rust String 的索引以 UTF-8 字节为基础，不能将字符列位置直接当作字节偏移。

### 15.4 性能

大文件生成应避免重复 String 拼接造成不必要的内存复制。

优先采用可追加缓冲区。

## 16. Source Mapping

### 16.1 目标

建立 Java 源码和 AST 之间的双向追踪能力。

### 16.2 映射模型

```rust
pub struct GeneratedSourceMap {
    pub compilation_unit_id: CompilationUnitId,
    pub mappings: Vec<GeneratedSourceMapping>,
}
```

```rust
pub struct GeneratedSourceMapping {
    pub node_id: AstNodeId,
    pub source_span: SourceSpan,
    pub provenance: AstProvenance,
}
```

### 16.3 映射关系

```mermaid
flowchart LR
    A["Generated Java Source"] --> B["Source Span"]
    B --> C["AST Node"]
    C --> D["Recovery Result"]
    D --> E["IR / SSA"]
    E --> F["Bytecode Offset"]
```

### 16.4 映射要求

- 每个可定位 AST 节点尽量生成 Source Span。
- 节点生成失败时保留失败诊断。
- 父子节点映射允许重叠。
- 多个 AST 节点可以映射到相同字节码 Offset。
- 一个 AST 节点可以映射到多个字节码 Offset。
- Source Map 不得改变源码内容。

### 16.5 查询能力

至少支持：

- Source Position → AST Node。
- AST Node → Source Span。
- AST Node → Bytecode Offset。
- Bytecode Offset → AST Node。
- Method → Generated Source Span。

## 17. Partial Generation Policy

### 17.1 策略模型

```rust
pub enum PartialGenerationPolicy {
    Strict,
    BestEffort,
    DiagnosticPlaceholder,
}
```

### 17.2 Strict

任何影响语义正确性的关键未知节点导致对应 Compilation Unit 生成失败。

适合自动化构建和编译验证。

### 17.3 BestEffort

尽可能生成已知结构。

无法生成的节点通过诊断说明。

不得静默删除有副作用的语句。

### 17.4 DiagnosticPlaceholder

允许在明确的诊断输出模式下使用非标准占位文本。

此模式生成的文本不能标记为 Valid Java Source。

### 17.5 Partial Boundary

Partial 应尽可能限制在 Method 或 Compilation Unit 局部。

一个方法失败不应自动导致其他方法无法输出。

但输出文件必须准确标记完整性。

## 18. Java Version Compatibility

### 18.1 目标版本

Generation Target 必须包含明确 Java Language Version。

### 18.2 语法门禁

生成前检查：

- Record。
- Sealed Class。
- Pattern Matching。
- Switch Expression。
- Text Block。
- Module。
- Var。
- Lambda。
- Method Reference。
- Try-With-Resources。
- 其他版本相关语法。

### 18.3 降级规则

不允许为了生成更现代的源码而改变目标版本。

若高级语法无法在目标版本使用：

- 可安全降级时生成等价旧语法。
- 无法证明等价时标记 Unsupported。
- 保留诊断和来源。

### 18.4 编译验证

建议使用目标 JDK 的 `javac` 作为外部验证工具。

`javac` 不属于 Classveil 核心运行时依赖，也不是反编译引擎的一部分。

## 19. Diagnostics

### 19.1 诊断模型

```rust
pub struct GenerationDiagnostic {
    pub code: GenerationDiagnosticCode,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub node_id: Option<AstNodeId>,
    pub provenance: Option<AstProvenance>,
}
```

### 19.2 诊断类别

- AST_INVALID。
- TYPE_UNRESOLVED。
- IMPORT_CONFLICT。
- EXPRESSION_UNSUPPORTED。
- STATEMENT_UNSUPPORTED。
- VERSION_INCOMPATIBLE。
- UNKNOWN_NODE。
- SOURCE_MAP_INCOMPLETE。
- PARTIAL_OUTPUT。
- COMPILATION_VALIDATION_FAILED。

### 19.3 诊断要求

诊断必须：

- 可定位。
- 可分类。
- 可追踪。
- 不包含无关敏感数据。
- 能够关联 AST Node。
- 支持 CLI 和 Desktop 展示。

## 20. Rust API 设计

### 20.1 Service

```rust
pub trait JavaSourceGenerationService {
    fn generate(
        &self,
        request: SourceGenerationRequest,
    ) -> Result<SourceGenerationResult, SourceGenerationError>;
}
```

### 20.2 Renderer

```rust
pub trait JavaSourceRenderer {
    fn render(
        &self,
        ast: &JavaAst,
        context: &mut GenerationContext,
    ) -> Result<RenderedSource, GenerationError>;
}
```

### 20.3 Formatter

```rust
pub trait SourceFormatter {
    fn format(
        &self,
        source: &str,
        options: &FormattingOptions,
    ) -> Result<FormattedSource, FormattingError>;
}
```

### 20.4 Import Resolver

```rust
pub trait ImportResolver {
    fn resolve(
        &self,
        unit: &CompilationUnit,
    ) -> Result<ImportGenerationPlan, ImportResolutionError>;
}
```

### 20.5 API 约束

- 所有输入只读。
- 支持 Cancellation。
- 支持 Resource Budget。
- 输出具有确定性。
- 诊断统一。
- Source Map 可选。
- 不执行目标程序。
- 不依赖 LLM。
- 不要求本机 JDK。

## 21. 性能和资源管理

### 21.1 性能目标

重点关注：

- 大型 Compilation Unit。
- 大量类成员。
- 超长表达式。
- 深层嵌套语句。
- 大量泛型引用。
- 大型字符串常量。
- 大型数组初始化器。
- Source Map 记录数量。

### 21.2 内存控制

建议：

- 预估输出容量。
- 复用 Render Context。
- 采用追加式 Writer。
- 避免重复计算 Import。
- 缓存类型名称解析。
- 分 Compilation Unit 生成。
- 支持取消和资源预算。

### 21.3 确定性

不能依赖非确定性集合遍历顺序。

同一个 AST 和配置必须产生字节级一致的输出。

## 22. 测试规范

### 22.1 Unit Tests

| 测试域 | 内容 |
|---|---|
| Type Rendering | 类型生成 |
| Import Resolution | Import 冲突 |
| Declaration | 声明 |
| Expression | 表达式 |
| Precedence | 运算符优先级 |
| Parentheses | 括号 |
| Literal | 字面量 |
| Statement | 语句 |
| Exception | 异常 |
| Formatter | 格式化 |
| Source Map | 源码映射 |
| Partial Policy | 降级策略 |

### 22.2 Expression Tests

必须覆盖：

1. 算术优先级。
2. 比较运算。
3. 逻辑短路。
4. 位运算。
5. 移位。
6. 赋值。
7. 复合赋值。
8. 前缀和后缀。
9. 条件表达式。
10. Cast。
11. Method Invocation。
12. Lambda。
13. Method Reference。
14. Array。
15. Floating Point。
16. String Escape。
17. Unicode。

### 22.3 Statement Tests

必须覆盖：

- If/Else。
- Switch/Fall-through。
- Switch Expression。
- While。
- Do-While。
- For。
- Enhanced For。
- Break/Continue。
- Return。
- Throw。
- Try/Catch。
- Finally。
- Try-With-Resources。
- Synchronized。
- Assert。

### 22.4 Syntax Validation

通过外部 Java Parser 或 javac 验证语法。

外部验证器仅作为测试依赖，不成为 Classveil 反编译引擎的运行时依赖。

### 22.5 Compilation Validation

在可验证场景下使用目标 Java 版本编译生成源码。

必须区分：

- 语法错误。
- 类型错误。
- 缺失外部依赖。
- 不完整恢复。
- 目标版本不匹配。

不能把缺失第三方依赖误判为反编译生成错误。

### 22.6 Differential Testing

可以使用：

- javac。
- JavaParser。
- Eclipse JDT。
- CFR。
- Vineflower。
- Procyon。

作为对照和回归参考。

不得将上述工具作为正式运行时反编译引擎。

### 22.7 Determinism Tests

相同 AST 和配置连续生成多次，输出必须字节级一致。

## 23. 验收标准

| 编号 | 验收项目 | 通过条件 |
|---|---|---|
| AC-001 | AST Input | 输入契约有效 |
| AC-002 | Generation Planning | 计划正确 |
| AC-003 | Type Rendering | 类型生成正确 |
| AC-004 | Import Resolution | Import 合法 |
| AC-005 | Class Generation | 类声明正确 |
| AC-006 | Method Generation | 方法声明正确 |
| AC-007 | Constructor Generation | 构造方法正确 |
| AC-008 | Annotation | 注解合法 |
| AC-009 | Generic | 泛型正确 |
| AC-010 | Expression | 表达式语义正确 |
| AC-011 | Precedence | 优先级正确 |
| AC-012 | Statement | 语句合法 |
| AC-013 | Control Flow | 控制流保持 |
| AC-014 | Exception | 异常语义保持 |
| AC-015 | Formatting | 格式稳定 |
| AC-016 | Source Map | 来源可追踪 |
| AC-017 | Partial Generation | 降级策略正确 |
| AC-018 | Version Compatibility | 目标版本合法 |
| AC-019 | Determinism | 输出确定 |
| AC-020 | Syntax Validation | 语法验证通过 |
| AC-021 | Compilation Validation | 可验证样本编译通过 |
| AC-022 | Regression | 回归测试通过 |

## 24. 架构决策记录

### JRX-M4-ADR-081：源码生成以 Java AST 为唯一常规输入

禁止绕过 AST 直接生成源码。

### JRX-M4-ADR-082：生成规划与文本渲染分离

先解析类型、Import 和声明顺序，再输出文本。

### JRX-M4-ADR-083：表达式渲染必须显式处理优先级和结合性

不得依赖简单字符串拼接。

### JRX-M4-ADR-084：Import 由独立 Resolver 统一管理

Renderer 不得各自生成 Import。

### JRX-M4-ADR-085：Formatter 不得修改语义

格式化仅处理文本布局。

### JRX-M4-ADR-086：Source Map 是正式生成产物

生成源码必须能够追踪回 AST 和原始字节码来源。

### JRX-M4-ADR-087：Partial Output 必须显式标记

不完整源码不得标记为完整有效源码。

### JRX-M4-ADR-088：目标 Java 版本决定可生成语法

不允许未经授权使用较新语言语法。

### JRX-M4-ADR-089：javac 仅用于外部验证

Classveil 核心不依赖 JDK 或 JVM。

### JRX-M4-ADR-090：源码生成必须确定性

相同输入和配置必须产生相同输出。

---

## 25. 本规范交付物

1. Source Generation API。
2. Generation Planner。
3. Java Type Renderer。
4. Import Resolver。
5. Declaration Renderer。
6. Expression Renderer。
7. Statement Renderer。
8. Exception Renderer。
9. Source Writer。
10. Source Formatter。
11. Source Map Builder。
12. Output Validator。
13. Generation Diagnostics。
14. Source Generation Test Matrix。

## 26. 后续规范衔接

| 后续规范 | 依赖内容 |
|---|---|
| JRX-M4-010 | Source Map、AST 状态、Generation Diagnostics |
| JRX-M4-011 | Source Generation Service 编排 |
| JRX-M4-012 | 生成源码测试和编译验证 |

---

**规范状态：JRX-M4-009 已完成规范编制。**

M4 当前进度：9/12。

下一篇：**JRX-M4-010《Source Fidelity & Quality Assessment 规范》**，定义反编译源码的保真度、语义正确性、结构完整性、可读性、编译验证、置信度、质量评分及问题诊断体系。