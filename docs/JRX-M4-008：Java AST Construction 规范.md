# JRX-M4-008：Java AST Construction 规范

- **规范编号**：JRX-M4-008
- **规范名称**：Java AST Construction 规范
- **所属系列**：JRX-M4 — Java Source Recovery
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：JRX-M1、JRX-M2、JRX-M3、JRX-M4-001 至 JRX-M4-007

---

## 1. 目的

本规范定义 Classveil 自研 Java Abstract Syntax Tree（Java AST）的数据模型、节点分类、构建流程、语义关联、来源映射、验证机制及对源码生成器的接口。

目标是将 M4 前序规范生成的语义恢复结果，统一组织为可验证、可遍历、可生成 Java 源码的 AST。

核心目标：

1. 建立统一 Java AST 类型体系。
2. 定义 Compilation Unit、Package、Import、Class、Interface、Enum、Record 等声明结构。
3. 定义字段、方法、构造方法、参数和局部变量节点。
4. 定义完整表达式节点体系。
5. 定义完整语句节点体系。
6. 定义结构化控制流节点。
7. 定义异常处理节点。
8. 定义类型、泛型和注解节点。
9. 定义作用域和符号引用。
10. 定义 AST 节点来源追踪。
11. 定义 AST 构建与验证机制。
12. 定义 AST 与源码生成器之间的契约。

## 2. 架构定位

### 2.1 M4 整体处理链路

```mermaid
flowchart TD
    A["M1 Class Model"] --> B["M2 JVM Semantic Model"]
    B --> C["M3 IR / CFG / SSA"]
    C --> D["M4 Expression Recovery"]
    D --> E["M4 Statement Recovery"]
    E --> F["M4 Control Flow Recovery"]
    F --> G["M4 Exception Recovery"]
    G --> H["M4 Variable & Scope Recovery"]
    H --> I["M4 Java AST Construction"]
    I --> J["M4 Java Source Generation"]
    J --> K["Java Source"]
```

### 2.2 职责边界

| 模块 | 职责 |
|---|---|
| M1 | Class 文件结构和字节码输入 |
| M2 | JVM 静态语义 |
| M3 | CFG、IR、SSA、数据流和类型分析 |
| M4-003 | Expression Recovery |
| M4-004 | Statement Recovery |
| M4-005 | Structured Control Flow Recovery |
| M4-006 | Exception Structure Recovery |
| M4-007 | Variable & Scope Recovery |
| M4-008 | 统一 Java AST 构建 |
| M4-009 | Java 源码文本生成 |

### 2.3 核心约束

- AST 不重新解析 Class 文件。
- AST 不重新实现 JVM 语义。
- AST 不重新构建 CFG。
- AST 不重新计算 SSA。
- AST 不执行目标程序。
- AST 不直接负责源码格式化。
- AST 不得丢弃来源映射和恢复状态。
- 不确定语义必须能够在 AST 中表达。

## 3. Java AST 设计原则

### 3.1 Java Language Model First

AST 必须表达 Java 语言结构，而不是简单地把 JVM 指令转换为语法节点。

### 3.2 Semantic Preservation

AST 必须保持已恢复的程序语义：

- 求值顺序。
- 运算符优先级。
- 副作用顺序。
- 变量绑定。
- 控制流。
- 异常行为。
- 类型关系。
- 方法调用关系。

### 3.3 Typed AST

AST 节点应尽可能具有明确类型信息。

### 3.4 Resolved Reference

变量、方法、字段和类型引用必须尽可能关联稳定的符号身份。

### 3.5 Provenance Preservation

每个节点必须能够关联其恢复来源。

### 3.6 Partial Recovery

AST 必须能够承载部分恢复结果，不得因为一个节点无法恢复而丢弃整个方法。

### 3.7 Version-aware

AST 必须记录目标 Java Language Version，并限制使用不兼容的语法结构。

### 3.8 Immutable Construction

AST 构建完成后原则上不可变。

需要修改时，采用明确的 AST Transformation，不能在多个阶段随意修改共享节点。

## 4. AST 总体结构

### 4.1 根节点

```rust
pub struct JavaAst {
    pub ast_id: JavaAstId,
    pub language_version: JavaLanguageVersion,
    pub compilation_units: Vec<CompilationUnit>,
    pub symbol_table: JavaSymbolTable,
    pub type_table: JavaTypeTable,
    pub source_map: JavaAstSourceMap,
    pub diagnostics: Vec<AstDiagnostic>,
    pub status: JavaAstStatus,
}
```

### 4.2 Compilation Unit

```rust
pub struct CompilationUnit {
    pub unit_id: CompilationUnitId,
    pub package: Option<PackageDeclaration>,
    pub imports: Vec<ImportDeclaration>,
    pub declarations: Vec<TypeDeclaration>,
    pub module: Option<ModuleDeclaration>,
    pub provenance: AstProvenance,
}
```

一个 Compilation Unit 对应一个 Java 源文件的语法单元。

### 4.3 AST 分层

```mermaid
flowchart TB
    A["JavaAst"]
    A --> B["CompilationUnit"]
    B --> C["Package / Import"]
    B --> D["TypeDeclaration"]
    D --> E["Field / Method / Constructor"]
    D --> F["Nested Type"]
    E --> G["Parameter / Body"]
    G --> H["Statement"]
    H --> I["Expression"]
    I --> J["Type / Literal / Reference"]
    A --> K["Symbol Table"]
    A --> L["Type Table"]
    A --> M["Source Map"]
    A --> N["Diagnostics"]
```

## 5. AST 节点基础设施

### 5.1 Node Identity

```rust
pub struct AstNodeId(pub u64);
```

每个 AST 节点在同一个 AST 实例内具有唯一身份。

节点身份不应直接使用字节码 Offset。

### 5.2 Node Header

```rust
pub struct AstNodeHeader {
    pub node_id: AstNodeId,
    pub provenance: AstProvenance,
    pub confidence: SemanticConfidence,
    pub status: AstNodeStatus,
}
```

### 5.3 节点状态

```rust
pub enum AstNodeStatus {
    Complete,
    Partial,
    Approximate,
    Unsupported,
    Invalid,
}
```

状态含义：

| 状态 | 说明 |
|---|---|
| Complete | 语义和结构完整 |
| Partial | 结构存在，但部分信息缺失 |
| Approximate | 基于合理近似恢复 |
| Unsupported | 当前不支持该语法或语义 |
| Invalid | 节点违反 AST 或 Java 语义约束 |

### 5.4 Provenance

```rust
pub struct AstProvenance {
    pub bytecode_offsets: Vec<u32>,
    pub method_id: Option<JavaMethodId>,
    pub class_id: Option<JavaClassId>,
    pub expression_ids: Vec<JavaExpressionId>,
    pub statement_ids: Vec<JavaStatementId>,
    pub variable_ids: Vec<JavaVariableId>,
    pub source_refs: Vec<AstSourceReference>,
}
```

### 5.5 来源类型

```rust
pub enum AstSourceReference {
    ClassMember,
    BytecodeInstruction,
    IrOperation,
    SsaValue,
    PhiNode,
    ExpressionRecovery,
    StatementRecovery,
    ControlFlowRecovery,
    ExceptionRecovery,
    VariableRecovery,
    DebugMetadata,
    SyntheticInference,
}
```

### 5.6 来源约束

- 允许一个 AST 节点关联多个字节码指令。
- 允许一个字节码指令贡献多个 AST 节点。
- 不得假设 AST 和 Bytecode 是一对一映射。
- 来源缺失必须明确标记。
- Provenance 不参与 Java 语义求值。

## 6. Type AST

### 6.1 设计目标

Type AST 表达 Java 源码中的类型语法。

必须区分：

1. JVM Descriptor Type。
2. JVM Verification Type。
3. Java Semantic Type。
4. Java Source Type Syntax。

AST 中的 Type 节点表示 Java 源码类型表达。

### 6.2 类型节点

```rust
pub enum JavaTypeNode {
    Primitive(PrimitiveTypeNode),
    Void(VoidTypeNode),
    Named(NamedTypeNode),
    Array(ArrayTypeNode),
    Parameterized(ParameterizedTypeNode),
    Wildcard(WildcardTypeNode),
    TypeVariable(TypeVariableNode),
    Intersection(IntersectionTypeNode),
    Union(UnionTypeNode),
    Annotated(AnnotatedTypeNode),
    Unknown(UnknownTypeNode),
}
```

### 6.3 Primitive Type

支持：

- boolean
- byte
- char
- short
- int
- long
- float
- double

### 6.4 Named Type

```rust
pub struct NamedTypeNode {
    pub header: AstNodeHeader,
    pub symbol: Option<JavaTypeSymbolId>,
    pub qualified_name: Option<String>,
    pub segments: Vec<TypeNameSegment>,
}
```

### 6.5 Array Type

```rust
pub struct ArrayTypeNode {
    pub header: AstNodeHeader,
    pub element_type: Box<JavaTypeNode>,
    pub dimensions: Vec<ArrayDimension>,
}
```

### 6.6 Generic Type

```rust
pub struct ParameterizedTypeNode {
    pub header: AstNodeHeader,
    pub raw_type: Box<JavaTypeNode>,
    pub arguments: Vec<JavaTypeArgument>,
}
```

```rust
pub enum JavaTypeArgument {
    Exact(JavaTypeNode),
    Wildcard(WildcardTypeNode),
}
```

### 6.7 Wildcard

```rust
pub enum WildcardBound {
    Unbounded,
    Extends(Box<JavaTypeNode>),
    Super(Box<JavaTypeNode>),
}
```

### 6.8 Type Variable

```rust
pub struct TypeVariableNode {
    pub header: AstNodeHeader,
    pub symbol: Option<JavaTypeParameterId>,
    pub name: String,
}
```

### 6.9 Union Type

Union Type 主要用于多重异常捕获等 Java 语法场景。

不得把普通变量类型恢复成 Union Type。

### 6.10 Unknown Type

当泛型、继承或类型信息无法确定时，应使用显式 Unknown Type 或 Partial 类型状态。

不能随意生成一个看似真实的类名。

## 7. Declaration AST

### 7.1 声明体系

```rust
pub enum JavaDeclaration {
    Package(PackageDeclaration),
    Import(ImportDeclaration),
    Type(TypeDeclaration),
    Field(FieldDeclaration),
    Method(MethodDeclaration),
    Constructor(ConstructorDeclaration),
    Initializer(InitializerDeclaration),
    Parameter(ParameterDeclaration),
    Variable(VariableDeclaration),
    TypeParameter(TypeParameterDeclaration),
}
```

### 7.2 Type Declaration

```rust
pub enum TypeDeclaration {
    Class(ClassDeclaration),
    Interface(InterfaceDeclaration),
    Enum(EnumDeclaration),
    Annotation(AnnotationTypeDeclaration),
    Record(RecordDeclaration),
    Unknown(UnknownTypeDeclaration),
}
```

### 7.3 Class Declaration

```rust
pub struct ClassDeclaration {
    pub header: AstNodeHeader,
    pub symbol: Option<JavaTypeSymbolId>,
    pub modifiers: Vec<JavaModifier>,
    pub annotations: Vec<AnnotationNode>,
    pub name: String,
    pub type_parameters: Vec<TypeParameterDeclaration>,
    pub superclass: Option<JavaTypeNode>,
    pub interfaces: Vec<JavaTypeNode>,
    pub members: Vec<ClassMember>,
}
```

### 7.4 Interface Declaration

必须支持：

- 泛型参数。
- 父接口。
- 常量字段。
- Abstract Method。
- Default Method。
- Static Method。
- Nested Type。

### 7.5 Enum Declaration

必须支持：

- Enum Constant。
- 构造方法。
- 字段。
- 方法。
- 实现接口。
- Enum Constant Class Body。

Enum 的合成实现细节必须与真正的 Enum 源码结构区分。

### 7.6 Annotation Type Declaration

支持：

- Annotation Member。
- Default Value。
- Annotation 元注解。
- Annotation Target。
- Retention 等可恢复注解信息。

### 7.7 Record Declaration

Record 是 Java 语言版本相关结构。

仅在目标版本支持并且有充分证据时恢复 Record。

不得仅根据类具有若干 final 字段就推断为 Record。

### 7.8 Class Member

```rust
pub enum ClassMember {
    Field(FieldDeclaration),
    Method(MethodDeclaration),
    Constructor(ConstructorDeclaration),
    Initializer(InitializerDeclaration),
    NestedType(Box<TypeDeclaration>),
    Unknown(UnknownMemberDeclaration),
}
```

## 8. Field AST

### 8.1 模型

```rust
pub struct FieldDeclaration {
    pub header: AstNodeHeader,
    pub symbol: Option<JavaFieldSymbolId>,
    pub modifiers: Vec<JavaModifier>,
    pub annotations: Vec<AnnotationNode>,
    pub field_type: JavaTypeNode,
    pub declarators: Vec<VariableDeclarator>,
}
```

### 8.2 Variable Declarator

```rust
pub struct VariableDeclarator {
    pub header: AstNodeHeader,
    pub variable_id: Option<JavaVariableId>,
    pub name: String,
    pub extra_dimensions: Vec<ArrayDimension>,
    pub initializer: Option<Expression>,
}
```

### 8.3 Field 约束

- Field Descriptor 决定擦除类型。
- 泛型 Signature 可补充泛型类型。
- ConstantValue 可提供编译期常量线索。
- 字段初始化器必须遵守类初始化和实例初始化顺序。
- 不得把 `<clinit>` 中的所有操作直接合并成静态字段初始化表达式。
- 无法可靠恢复时允许保留初始化代码结构。

## 9. Method 与 Constructor AST

### 9.1 Method Declaration

```rust
pub struct MethodDeclaration {
    pub header: AstNodeHeader,
    pub symbol: Option<JavaMethodSymbolId>,
    pub modifiers: Vec<JavaModifier>,
    pub annotations: Vec<AnnotationNode>,
    pub type_parameters: Vec<TypeParameterDeclaration>,
    pub return_type: JavaTypeNode,
    pub name: String,
    pub parameters: Vec<ParameterDeclaration>,
    pub receiver_parameter: Option<ReceiverParameter>,
    pub throws_types: Vec<JavaTypeNode>,
    pub body: Option<BlockStatement>,
}
```

### 9.2 Constructor Declaration

```rust
pub struct ConstructorDeclaration {
    pub header: AstNodeHeader,
    pub symbol: Option<JavaMethodSymbolId>,
    pub modifiers: Vec<JavaModifier>,
    pub type_parameters: Vec<TypeParameterDeclaration>,
    pub name: String,
    pub parameters: Vec<ParameterDeclaration>,
    pub throws_types: Vec<JavaTypeNode>,
    pub invocation: Option<ConstructorInvocation>,
    pub body: BlockStatement,
}
```

### 9.3 Constructor Invocation

```rust
pub enum ConstructorInvocation {
    This(Vec<Expression>),
    Super(Vec<Expression>),
    QualifiedSuper {
        qualifier: Expression,
        arguments: Vec<Expression>,
    },
}
```

必须遵守目标 Java 版本对构造方法显式调用位置的语法规则。

不能将普通的 `invokespecial` 调用都恢复为构造方法调用。

### 9.4 Parameter Declaration

```rust
pub struct ParameterDeclaration {
    pub header: AstNodeHeader,
    pub variable_id: Option<JavaVariableId>,
    pub modifiers: Vec<JavaModifier>,
    pub annotations: Vec<AnnotationNode>,
    pub parameter_type: JavaTypeNode,
    pub name: String,
    pub varargs: bool,
}
```

### 9.5 Method Body

方法体使用 Statement AST 表示。

Abstract Method、Native Method 等没有 Java 方法体的成员使用 `body = None`。

### 9.6 Method Signature

必须区分：

- Java 方法名称。
- JVM 方法 Descriptor。
- Java 返回类型。
- Java 参数类型。
- 泛型方法签名。
- Throws 声明。

不能把 JVM Descriptor 直接作为 Java 方法签名文本。

## 10. Modifier AST

### 10.1 Modifier

```rust
pub enum JavaModifier {
    Public,
    Protected,
    Private,
    Abstract,
    Static,
    Final,
    Strictfp,
    Synchronized,
    Native,
    Transient,
    Volatile,
    Default,
    Sealed,
    NonSealed,
}
```

### 10.2 版本约束

Modifier 是否合法取决于声明类型和 Java 版本。

例如：

- `default` 适用于接口方法场景。
- `sealed` 和 `non-sealed` 受 Java 版本限制。
- `synchronized` 不能随意添加到普通方法。
- `final` 不能仅因字节码没有写入变量就推断。
- 编译器生成的标志不一定等同于显式源码 Modifier。

### 10.3 隐式 Modifier

Java 语言中存在隐式 Modifier。

AST 可以保留语义有效的 Modifier 信息，但源码生成器应依据目标 Java 语法规则决定是否输出。

## 11. Annotation AST

### 11.1 模型

```rust
pub struct AnnotationNode {
    pub header: AstNodeHeader,
    pub annotation_type: JavaTypeNode,
    pub arguments: Vec<AnnotationArgument>,
}
```

```rust
pub enum AnnotationArgument {
    Single(Expression),
    Named {
        name: String,
        value: Expression,
    },
}
```

### 11.2 Annotation Value

支持：

- Primitive Constant。
- String Constant。
- Enum Constant。
- Class Literal。
- Nested Annotation。
- Array Value。

### 11.3 元数据来源

Annotation 可来自：

- RuntimeVisibleAnnotations。
- RuntimeInvisibleAnnotations。
- Parameter Annotations。
- Type Annotations。
- Annotation Default。

### 11.4 保真原则

运行时可见性和 CLASS 保留信息不应混为一谈。

无法确定源码中注解书写位置时，应保留语义关联，不得虚构精确源码布局。

## 12. Expression AST

### 12.1 表达式分类

```rust
pub enum Expression {
    Literal(LiteralExpression),
    Name(NameExpression),
    This(ThisExpression),
    Super(SuperExpression),
    FieldAccess(FieldAccessExpression),
    ArrayAccess(ArrayAccessExpression),
    MethodInvocation(MethodInvocationExpression),
    ConstructorInvocation(ConstructorExpression),
    Binary(BinaryExpression),
    Unary(UnaryExpression),
    Assignment(AssignmentExpression),
    Conditional(ConditionalExpression),
    Cast(CastExpression),
    InstanceOf(InstanceOfExpression),
    Lambda(LambdaExpression),
    MethodReference(MethodReferenceExpression),
    ArrayCreation(ArrayCreationExpression),
    ArrayInitializer(ArrayInitializerExpression),
    ClassLiteral(ClassLiteralExpression),
    Parenthesized(ParenthesizedExpression),
    Unknown(UnknownExpression),
}
```

每种表达式都必须包含统一 Node Header。

### 12.2 Literal

```rust
pub enum LiteralValue {
    Boolean(bool),
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Char(char),
    String(String),
    Null,
}
```

必须保留数值语义和类型信息。

源码字面量的具体文本表示由 M4-009 决定。

### 12.3 Name Expression

```rust
pub struct NameExpression {
    pub header: AstNodeHeader,
    pub identifier: String,
    pub binding: Option<SymbolReference>,
}
```

Name Expression 必须关联变量、字段或其他合法符号。

不能仅依靠字符串名称解析变量。

### 12.4 Field Access

```rust
pub struct FieldAccessExpression {
    pub header: AstNodeHeader,
    pub target: Option<Box<Expression>>,
    pub field: SymbolReference,
}
```

必须区分：

- 静态字段访问。
- 实例字段访问。
- 隐式 this 访问。
- 外部类字段访问。

### 12.5 Method Invocation

```rust
pub struct MethodInvocationExpression {
    pub header: AstNodeHeader,
    pub target: Option<Box<Expression>>,
    pub method: Option<JavaMethodSymbolId>,
    pub name: String,
    pub type_arguments: Vec<JavaTypeNode>,
    pub arguments: Vec<Expression>,
    pub invocation_kind: InvocationKind,
}
```

### 12.6 Invocation Kind

```rust
pub enum InvocationKind {
    Static,
    Virtual,
    Interface,
    Special,
    Dynamic,
    Unknown,
}
```

Invocation Kind 是语义信息。

源码生成器不能简单把它转换为同名 Java 关键字或方法调用形式。

### 12.7 Binary Expression

支持：

- Arithmetic。
- Relational。
- Equality。
- Bitwise。
- Logical。
- Shift。

```rust
pub struct BinaryExpression {
    pub header: AstNodeHeader,
    pub left: Box<Expression>,
    pub operator: BinaryOperator,
    pub right: Box<Expression>,
}
```

必须保留左到右求值顺序。

### 12.8 Unary Expression

支持：

- Unary Plus。
- Unary Minus。
- Logical Not。
- Bitwise Complement。
- Prefix Increment。
- Prefix Decrement。
- Postfix Increment。
- Postfix Decrement。

前缀和后缀操作不可混淆。

### 12.9 Assignment Expression

```rust
pub struct AssignmentExpression {
    pub header: AstNodeHeader,
    pub target: Box<Expression>,
    pub operator: AssignmentOperator,
    pub value: Box<Expression>,
}
```

必须区分普通赋值和复合赋值。

### 12.10 Conditional Expression

```rust
pub struct ConditionalExpression {
    pub header: AstNodeHeader,
    pub condition: Box<Expression>,
    pub then_expression: Box<Expression>,
    pub else_expression: Box<Expression>,
}
```

必须保持条件表达式的短路和分支求值语义。

### 12.11 Cast Expression

必须包含：

- 目标类型。
- 被转换表达式。
- 类型转换来源。
- 可能的运行时检查语义。

不得随意删除具有运行时检查意义的 Cast。

### 12.12 InstanceOf

支持普通 instanceof，以及目标 Java 版本支持的 Pattern Variable 形式。

### 12.13 Lambda Expression

```rust
pub struct LambdaExpression {
    pub header: AstNodeHeader,
    pub parameters: Vec<ParameterDeclaration>,
    pub body: LambdaBody,
    pub captured_variables: Vec<JavaVariableId>,
}
```

```rust
pub enum LambdaBody {
    Expression(Box<Expression>),
    Block(BlockStatement),
}
```

### 12.14 Method Reference

```rust
pub struct MethodReferenceExpression {
    pub header: AstNodeHeader,
    pub target: MethodReferenceTarget,
    pub method_name: Option<String>,
}
```

目标包括：

- Type::method。
- expression::method。
- Type::new。
- expression::new。
- super::method。
- Type.super::method。

### 12.15 Array Creation

必须区分：

- 指定维度创建。
- 多维数组。
- 数组初始化器。
- 部分指定维度。

### 12.16 Unknown Expression

```rust
pub struct UnknownExpression {
    pub header: AstNodeHeader,
    pub reason: String,
    pub original_values: Vec<JavaValueId>,
    pub source_offsets: Vec<u32>,
}
```

Unknown Expression 是结构化占位，不代表可以直接生成非法 Java 语法。

## 13. Statement AST

### 13.1 语句分类

```rust
pub enum Statement {
    Block(BlockStatement),
    Empty(EmptyStatement),
    Expression(ExpressionStatement),
    VariableDeclaration(VariableDeclaration),
    If(IfStatement),
    Switch(SwitchStatement),
    While(WhileStatement),
    DoWhile(DoWhileStatement),
    For(ForStatement),
    EnhancedFor(EnhancedForStatement),
    Break(BreakStatement),
    Continue(ContinueStatement),
    Return(ReturnStatement),
    Throw(ThrowStatement),
    Try(TryStatement),
    Synchronized(SynchronizedStatement),
    Labeled(LabeledStatement),
    Assert(AssertStatement),
    Yield(YieldStatement),
    Unknown(UnknownStatement),
}
```

### 13.2 Block

```rust
pub struct BlockStatement {
    pub header: AstNodeHeader,
    pub scope_id: Option<JavaScopeId>,
    pub statements: Vec<Statement>,
}
```

### 13.3 Variable Declaration

```rust
pub struct VariableDeclaration {
    pub header: AstNodeHeader,
    pub modifiers: Vec<JavaModifier>,
    pub variable_type: JavaTypeNode,
    pub declarators: Vec<VariableDeclarator>,
}
```

### 13.4 If

```rust
pub struct IfStatement {
    pub header: AstNodeHeader,
    pub condition: Expression,
    pub then_statement: Box<Statement>,
    pub else_statement: Option<Box<Statement>>,
}
```

### 13.5 Switch

```rust
pub struct SwitchStatement {
    pub header: AstNodeHeader,
    pub selector: Expression,
    pub cases: Vec<SwitchCase>,
    pub expression_form: bool,
}
```

`expression_form` 用于区分 Switch Statement 和 Switch Expression 的语义模型；实际建模时必须确保两者在类型和结果表达上满足对应 Java 版本规则。

### 13.6 Switch Case

```rust
pub struct SwitchCase {
    pub header: AstNodeHeader,
    pub labels: Vec<SwitchLabel>,
    pub body: SwitchCaseBody,
}
```

支持：

- 常量标签。
- Enum 标签。
- String 标签。
- Default 标签。
- Pattern 标签（目标版本支持且证据充分时）。

必须保留 Fall-through 语义。

### 13.7 Loop

```rust
pub struct WhileStatement {
    pub header: AstNodeHeader,
    pub condition: Expression,
    pub body: Box<Statement>,
}
```

```rust
pub struct DoWhileStatement {
    pub header: AstNodeHeader,
    pub body: Box<Statement>,
    pub condition: Expression,
}
```

```rust
pub struct ForStatement {
    pub header: AstNodeHeader,
    pub initializers: Vec<ForInitializer>,
    pub condition: Option<Expression>,
    pub updates: Vec<Expression>,
    pub body: Box<Statement>,
}
```

```rust
pub struct EnhancedForStatement {
    pub header: AstNodeHeader,
    pub variable: VariableDeclaration,
    pub iterable: Expression,
    pub body: Box<Statement>,
}
```

### 13.8 Break / Continue

```rust
pub struct BreakStatement {
    pub header: AstNodeHeader,
    pub label: Option<String>,
    pub target_region: Option<JavaScopeId>,
}
```

```rust
pub struct ContinueStatement {
    pub header: AstNodeHeader,
    pub label: Option<String>,
    pub target_region: Option<JavaScopeId>,
}
```

必须绑定正确的目标 Loop 或 Switch。

### 13.9 Return / Throw

```rust
pub struct ReturnStatement {
    pub header: AstNodeHeader,
    pub expression: Option<Expression>,
}
```

```rust
pub struct ThrowStatement {
    pub header: AstNodeHeader,
    pub expression: Expression,
}
```

### 13.10 Labeled Statement

必须保留标签与 Break/Continue 目标之间的绑定关系。

### 13.11 Synchronized

```rust
pub struct SynchronizedStatement {
    pub header: AstNodeHeader,
    pub monitor: Expression,
    pub body: BlockStatement,
}
```

只有在 M4-005 和 M4-006 证明其结构时才能恢复 synchronized 语法。

### 13.12 Assert

Assert 需要结合目标版本和断言编译结构恢复。

不能将普通条件分支直接转成 assert。

### 13.13 Yield

Yield 仅适用于支持 Switch Expression 的目标语言版本。

### 13.14 Unknown Statement

Unknown Statement 必须保留来源、控制流位置和恢复原因。

不得用空语句替代具有实际副作用的未知操作。

## 14. Exception AST

### 14.1 Try Statement

```rust
pub struct TryStatement {
    pub header: AstNodeHeader,
    pub resources: Vec<ResourceDeclaration>,
    pub body: BlockStatement,
    pub catches: Vec<CatchClause>,
    pub finally_block: Option<BlockStatement>,
}
```

### 14.2 Catch Clause

```rust
pub struct CatchClause {
    pub header: AstNodeHeader,
    pub parameter: ParameterDeclaration,
    pub body: BlockStatement,
}
```

### 14.3 Resource Declaration

```rust
pub struct ResourceDeclaration {
    pub header: AstNodeHeader,
    pub variable: Option<VariableDeclaration>,
    pub expression: Option<Expression>,
}
```

必须区分声明资源与 Java 语言版本支持的既有变量资源形式。

### 14.4 Multi-Catch

Catch Parameter 类型允许使用 Union Type 表达多重捕获。

必须保留每个异常类型的独立语义关联。

### 14.5 Finally

Finally Block 必须来自 M4-006 的可靠结构恢复结果。

不得仅凭 catch-all Handler 创建 Finally。

### 14.6 Exception Provenance

Try、Catch、Finally、Resource 节点必须能够回溯：

- Exception Table。
- Handler。
- Exceptional CFG Edge。
- IR Exception Site。
- SSA Exception Value。
- M4-006 Recovery Result。

## 15. Symbol Table

### 15.1 目标

AST 不能仅靠名称字符串表达实体关系。

必须建立独立符号表。

### 15.2 符号分类

```rust
pub enum JavaSymbol {
    Type(JavaTypeSymbol),
    Field(JavaFieldSymbol),
    Method(JavaMethodSymbol),
    Variable(JavaVariableSymbol),
    TypeParameter(JavaTypeParameterSymbol),
}
```

### 15.3 Symbol Reference

```rust
pub enum SymbolReference {
    Type(JavaTypeSymbolId),
    Field(JavaFieldSymbolId),
    Method(JavaMethodSymbolId),
    Variable(JavaVariableId),
    TypeParameter(JavaTypeParameterId),
    Unresolved(UnresolvedSymbol),
}
```

### 15.4 符号解析

必须支持：

- 类内部符号。
- 父类成员。
- 接口成员。
- 外部类型引用。
- 局部变量。
- 参数。
- 字段。
- 泛型参数。
- Lambda 捕获变量。

### 15.5 Shadowing

同名变量可能位于不同 Scope。

符号解析必须使用作用域链和变量身份，不得仅通过字符串名称匹配。

### 15.6 Unresolved Symbol

无法确定引用对象时必须保留 Unresolved Symbol，并附加诊断。

不得绑定到一个名称相同但语义不确定的成员。

## 16. AST Construction Pipeline

### 16.1 构建流程

```mermaid
flowchart TD
    A["Recovery Results"] --> B["Input Contract Validation"]
    B --> C["Create Compilation Unit"]
    C --> D["Create Type Declarations"]
    D --> E["Create Member Declarations"]
    E --> F["Build Symbol Table"]
    F --> G["Build Type Nodes"]
    G --> H["Build Method Parameters"]
    H --> I["Build Expression Nodes"]
    I --> J["Build Statement Nodes"]
    J --> K["Build Exception Nodes"]
    K --> L["Bind Variables and Symbols"]
    L --> M["Attach Scope and Provenance"]
    M --> N["Validate AST"]
    N --> O["Publish Immutable AST"]
```

### 16.2 构建阶段

| 阶段 | 名称 | 说明 |
|---|---|---|
| A0 | Input Validation | 输入契约检查 |
| A1 | Compilation Unit | 文件结构 |
| A2 | Type Declaration | 类及类型声明 |
| A3 | Member Declaration | 字段、方法、构造方法 |
| A4 | Symbol Table | 符号定义 |
| A5 | Type Nodes | 类型语法节点 |
| A6 | Parameter Nodes | 参数节点 |
| A7 | Expression Nodes | 表达式 |
| A8 | Statement Nodes | 语句 |
| A9 | Exception Nodes | 异常结构 |
| A10 | Symbol Binding | 符号绑定 |
| A11 | Scope Binding | 作用域绑定 |
| A12 | Provenance | 来源关联 |
| A13 | Validation | AST 验证 |
| A14 | Publication | 发布不可变 AST |

### 16.3 节点创建

节点 ID 必须在单个 AST 实例内稳定唯一。

推荐使用集中式 NodeIdAllocator，避免不同 Crate 并行构建时发生冲突。

### 16.4 节点引用

AST 内部引用应优先使用稳定 ID，而不是任意共享可变对象。

### 16.5 不完整输入

如果某个方法无法恢复：

- 可以保留方法声明。
- 可以标记方法体 Unsupported。
- 可以输出局部 AST。
- 不得将整个 Class 标记为 Complete。

## 17. AST Transformation Contract

### 17.1 设计目标

后续源码生成前可能需要执行语义等价的 AST 转换。

转换必须独立于 AST Construction。

### 17.2 Transformation 模型

```rust
pub struct AstTransformationResult {
    pub input_ast_id: JavaAstId,
    pub output_ast_id: JavaAstId,
    pub changed_nodes: Vec<AstNodeId>,
    pub diagnostics: Vec<AstDiagnostic>,
    pub status: TransformationStatus,
}
```

### 17.3 转换约束

- 必须保持符号绑定正确。
- 必须保持类型约束。
- 必须保持表达式求值顺序。
- 必须保持异常语义。
- 必须保持控制流。
- 必须更新 Provenance。
- 必须重新执行相关 Validator。

### 17.4 不允许的转换

不得在 AST Construction 中隐式执行：

- 常量折叠。
- 死代码删除。
- 变量内联。
- 方法内联。
- 表达式重写。
- 控制流优化。

这些转换不属于本规范的构建职责。

## 18. AST Validator

### 18.1 验证组件

| Validator | 职责 |
|---|---|
| CompilationUnitValidator | 文件结构 |
| DeclarationValidator | 声明合法性 |
| TypeValidator | 类型节点 |
| ModifierValidator | Modifier 约束 |
| AnnotationValidator | 注解结构 |
| ExpressionValidator | 表达式 |
| StatementValidator | 语句 |
| ControlFlowValidator | Break/Continue/Loop |
| ExceptionValidator | Try/Catch/Finally |
| VariableBindingValidator | 变量绑定 |
| SymbolValidator | 符号引用 |
| ScopeValidator | 作用域 |
| VersionValidator | Java 版本 |
| ProvenanceValidator | 来源映射 |

### 18.2 关键不变量

1. Node ID 唯一。
2. AST 根节点完整。
3. Compilation Unit 声明结构合法。
4. Type Declaration 层次合法。
5. Field 和 Method 签名一致。
6. 参数绑定正确。
7. 表达式类型约束一致。
8. 变量引用均有明确绑定或 Unresolved 状态。
9. Break/Continue 目标有效。
10. Try/Catch/Finally 结构合法。
11. Scope 引用有效。
12. Symbol Reference 不存在悬空 ID。
13. AST 不包含非法版本语法。
14. Provenance 不丢失。
15. Partial 节点不能被整体 Complete 状态掩盖。

### 18.3 Validator 结果

```rust
pub struct AstValidationResult {
    pub status: AstValidationStatus,
    pub errors: Vec<AstDiagnostic>,
    pub warnings: Vec<AstDiagnostic>,
}
```

```rust
pub enum AstValidationStatus {
    Valid,
    ValidWithWarnings,
    Partial,
    Invalid,
}
```

## 19. AST 与 Source Generator 接口

### 19.1 输入契约

M4-009 只消费已构建的 Java AST。

不得直接依赖 M3 内部 IR 结构作为源码生成的常规输入。

### 19.2 输出契约

```rust
pub struct JavaSourceGenerationInput {
    pub ast: JavaAstRef,
    pub options: JavaSourceGenerationOptions,
}
```

### 19.3 AST 节点完整性

源码生成器必须能够区分：

- 可正常生成。
- 可生成但有警告。
- 需要降级表示。
- 不支持。
- 无法生成。

### 19.4 不允许静默丢弃

不能把 Unknown Expression 或 Unknown Statement 静默删除。

无法生成合法源码时必须输出明确诊断。

### 19.5 Source Mapping

源码生成器必须能够利用 AST Provenance 建立：

Java 源码位置 → AST Node → Recovery Result → Bytecode Offset

的追踪链路。

## 20. Rust Crate 建议

遵守 JRX-TECH-002 和 JRX-TECH-003 已确定的 Workspace 和 Crate 边界。

建议由现有 M4 AST 相关 Crate 承载，逻辑职责包括：

| 模块 | 职责 |
|---|---|
| ast-core | AST 基础设施 |
| ast-types | Java Type AST |
| ast-declarations | 声明节点 |
| ast-expressions | 表达式节点 |
| ast-statements | 语句节点 |
| ast-symbols | 符号表 |
| ast-source-map | 来源映射 |
| ast-builder | AST 构建 |
| ast-validator | AST 验证 |

以上为逻辑模块划分，不代表必须创建九个独立 Crate。

是否拆分独立 Crate 必须遵守 JRX-TECH-003，避免过度碎片化。

## 21. 测试规范

### 21.1 Unit Tests

| 测试域 | 内容 |
|---|---|
| Node Identity | Node ID 唯一性 |
| Type AST | 类型节点 |
| Declaration AST | 声明 |
| Expression AST | 表达式 |
| Statement AST | 语句 |
| Exception AST | 异常 |
| Symbol Table | 符号 |
| Scope Binding | 作用域 |
| Provenance | 来源映射 |
| Validator | 不变量 |

### 21.2 Integration Tests

必须覆盖：

1. 普通 Java Class。
2. Interface。
3. Enum。
4. Annotation。
5. Record。
6. 泛型类和泛型方法。
7. 多重字段声明。
8. 静态初始化器。
9. 构造方法。
10. 方法参数。
11. Lambda。
12. Method Reference。
13. 多层嵌套控制流。
14. Switch Statement。
15. Switch Expression。
16. Try-With-Resources。
17. Multi-Catch。
18. Finally。
19. Synchronized。
20. Pattern Variable。

### 21.3 AST Structural Tests

验证：

- 节点结构。
- 父子关系。
- 节点唯一性。
- Symbol Reference。
- Variable Binding。
- Scope。
- Type。
- Provenance。

### 21.4 Version Compatibility Tests

必须覆盖目标 Java 版本之间的语法差异。

不能用较新版本语法输出较旧版本目标源码。

### 21.5 Differential Tests

可以使用 JavaParser、Eclipse JDT、javac 等作为外部语法和编译验证参考。

这些工具仅用于测试对照，不成为 Classveil 运行时依赖。

## 22. 验收标准

| 编号 | 验收项目 | 通过条件 |
|---|---|---|
| AC-001 | AST Root | 根结构完整 |
| AC-002 | Compilation Unit | 文件结构正确 |
| AC-003 | Type Declaration | 类型节点完整 |
| AC-004 | Class Member | 成员声明正确 |
| AC-005 | Type AST | 类型表达正确 |
| AC-006 | Generic AST | 泛型信息正确 |
| AC-007 | Annotation AST | 注解信息正确 |
| AC-008 | Method AST | 方法结构正确 |
| AC-009 | Constructor AST | 构造方法正确 |
| AC-010 | Expression AST | 表达式完整 |
| AC-011 | Statement AST | 语句完整 |
| AC-012 | Control Flow AST | 控制流结构正确 |
| AC-013 | Exception AST | 异常结构正确 |
| AC-014 | Variable Binding | 变量绑定正确 |
| AC-015 | Symbol Table | 符号关系正确 |
| AC-016 | Scope Binding | 作用域正确 |
| AC-017 | Provenance | 来源完整 |
| AC-018 | Version Compatibility | 版本合法 |
| AC-019 | Partial Recovery | 不确定性保留 |
| AC-020 | AST Validation | 验证通过 |
| AC-021 | Source Generator Contract | 接口完整 |
| AC-022 | Regression | 回归测试通过 |

## 23. 架构决策记录

### JRX-M4-ADR-071：自研 Java AST

Classveil 建立独立 Java AST，不直接将第三方 Java Parser 作为内部核心模型。

### JRX-M4-ADR-072：Java AST 与 Method IR 分离

IR 服务于程序分析，AST 服务于 Java 语义表达和源码生成。

### JRX-M4-ADR-073：统一 Node Header

所有 AST 节点统一具有身份、来源、置信度和恢复状态。

### JRX-M4-ADR-074：符号引用使用稳定 ID

变量、字段、方法和类型引用不得仅依赖字符串名称。

### JRX-M4-ADR-075：AST 类型系统独立于 JVM Verification Type

Java Source Type 和 JVM Verification Type 分别建模，通过已有类型分析结果建立映射。

### JRX-M4-ADR-076：Unknown Node 是正式模型

未知语义必须显式表达，不允许静默丢弃。

### JRX-M4-ADR-077：AST 构建与 Transformation 分离

AST Construction 只负责结构建立，优化和重写由独立转换流程承担。

### JRX-M4-ADR-078：AST 必须保留 Provenance

所有恢复节点必须保留可追踪来源。

### JRX-M4-ADR-079：目标 Java 版本约束 AST 语法

不允许生成不符合目标语言版本的语法节点。

### JRX-M4-ADR-080：AST 完整性与源码可生成性分离

AST 合法不意味着所有节点都可以无损生成 Java 源码。

---

## 24. 本规范交付物

1. Java AST Root Model。
2. Compilation Unit Model。
3. Type AST。
4. Declaration AST。
5. Expression AST。
6. Statement AST。
7. Exception AST。
8. Symbol Table。
9. Scope Binding Model。
10. AST Provenance。
11. AST Builder。
12. AST Validator。
13. Source Generator Contract。
14. AST Test Matrix。

## 25. 后续规范衔接

| 后续规范 | 依赖内容 |
|---|---|
| JRX-M4-009 | Java AST → Java Source |
| JRX-M4-010 | AST 来源和恢复状态 → Fidelity / Quality |
| JRX-M4-011 | AST 构建编排 |
| JRX-M4-012 | AST 结构及源码生成回归 |

---

**规范状态：JRX-M4-008 已完成规范编制。**

M4 当前进度：8/12。

下一篇：**JRX-M4-009《Java Source Generation 规范》**，定义 Java AST 到源码文本的生成流程、语法规则、运算符优先级、格式化、导入管理、版本兼容、源码映射、错误降级和输出质量要求。