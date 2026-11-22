# JRX-M4-002：Java Semantic Model 规范

- **规范编号**：JRX-M4-002
- **规范名称**：Java Semantic Model 规范
- **所属系列**：JRX-M4 — Java Source Recovery
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：JRX-M4-001、JRX-M1、JRX-M2、JRX-M3 全系列

---

## 1. 目的

本规范定义 Classveil 的 Java Semantic Model（JSM），规定 Java 语言语义实体、类型系统、声明模型、表达式语义、语句语义、控制流语义、来源追踪以及模型验证规则。

Java Semantic Model 是 M3 分析结果与 M4 Java AST 之间的语义桥梁。

其主要职责是：

1. 将 Method IR 和 SSA 转换为 Java 语言级语义实体。
2. 表达 Java 类型、声明、表达式和语句。
3. 保留 JVM 字节码与 Java 语言语义之间的映射关系。
4. 支持不同源码恢复策略。
5. 保留恢复结果的不确定性。
6. 为 Java AST 构建提供稳定输入。
7. 为源码质量评估提供语义依据。

本规范不定义完整的 Java AST，也不负责表达式和语句的具体恢复算法。

## 2. 架构定位

### 2.1 语义模型在 M4 中的位置

```mermaid
flowchart TD
    A["M1 Class Model"] --> D["Java Semantic Model"]
    B["M2 JVM Semantic Model"] --> D
    C["M3 Method IR / SSA / Analysis"] --> D
    D --> E["Expression Recovery"]
    D --> F["Statement Recovery"]
    D --> G["Control Flow Recovery"]
    D --> H["Exception Recovery"]
    D --> I["Variable & Scope Recovery"]
    E --> J["Java AST"]
    F --> J
    G --> J
    H --> J
    I --> J
    J --> K["Source Generation"]
```

### 2.2 模型职责边界

| 模型 | 主要职责 |
|---|---|
| M1 Class Model | Class 文件结构 |
| M2 JVM Semantic Model | JVM 静态执行语义 |
| M3 Method IR / SSA | 字节码级中间表示与分析 |
| Java Semantic Model | Java 语言级语义 |
| Java AST | Java 语法结构 |
| Source Artifact | 最终源码文本 |

### 2.3 核心原则

Java Semantic Model 必须满足：

- 语言语义独立性。
- 与 JVM 实现细节解耦。
- 类型信息显式化。
- 声明和引用分离。
- 表达式和语句分离。
- 控制流与数据依赖分离。
- 来源信息完整保留。
- 不确定性显式表达。
- 可验证、可序列化、可增量构建。

## 3. 模型总体结构

### 3.1 顶层模型

```rust
pub struct JavaSemanticModel {
    pub model_id: SemanticModelId,
    pub schema_version: SemanticSchemaVersion,
    pub class: JavaClassSemantic,
    pub type_table: JavaTypeTable,
    pub declaration_table: JavaDeclarationTable,
    pub method_bodies: Vec<JavaMethodBodySemantic>,
    pub provenance_table: ProvenanceTable,
    pub diagnostics: Vec<RecoveryDiagnostic>,
    pub status: SemanticModelStatus,
}
```

### 3.2 核心子模型

| 子模型 | 职责 |
|---|---|
| JavaClassSemantic | 类级语义 |
| JavaTypeTable | Java 类型实体 |
| JavaDeclarationTable | 声明实体索引 |
| JavaMethodBodySemantic | 方法体语义 |
| JavaExpressionSemantic | 表达式语义 |
| JavaStatementSemantic | 语句语义 |
| JavaControlSemantic | 控制流语义 |
| JavaScopeSemantic | 作用域语义 |
| ProvenanceTable | 来源追踪 |
| SemanticModelStatus | 模型状态 |

### 3.3 Identity 规则

所有模型实体使用稳定的内部标识符。

```rust
pub struct SemanticModelId(pub String);
pub struct JavaTypeId(pub String);
pub struct JavaDeclarationId(pub String);
pub struct JavaExpressionId(pub String);
pub struct JavaStatementId(pub String);
pub struct JavaScopeId(pub String);
pub struct JavaMethodId(pub String);
pub struct JavaFieldId(pub String);
```

标识符要求：

1. 在所属模型内唯一。
2. 不使用 Vec 下标作为持久化身份。
3. 同一输入和相同构建策略下保持确定性。
4. 跨模型引用必须包含模型或 Artifact 上下文。
5. 删除和重建节点时，不得错误复用已失效引用。

## 4. Java 类型模型

### 4.1 类型分类

Java Semantic Model 必须支持以下类型：

| 类型类别 | 示例 |
|---|---|
| Primitive | int、long、boolean |
| Reference | String、Object |
| Array | int[]、String[][] |
| Type Variable | T、E、K、V |
| Parameterized | List<String> |
| Wildcard | ?、? extends T |
| Intersection | T & Serializable |
| Null Type | null 表达式类型 |
| Void | void |
| Unknown | 无法确定的类型 |

### 4.2 类型引用

```rust
pub struct JavaTypeRef {
    pub type_id: Option<JavaTypeId>,
    pub display_name: Option<String>,
    pub resolution: TypeResolutionStatus,
}
```

```rust
pub enum TypeResolutionStatus {
    Resolved,
    PartiallyResolved,
    Inferred,
    Unknown,
    Unsupported,
}
```

类型引用不应通过字符串名称作为唯一身份。

### 4.3 类型定义

```rust
pub enum JavaTypeKind {
    Primitive(PrimitiveType),
    Class(JavaClassType),
    Interface(JavaInterfaceType),
    Array(JavaArrayType),
    TypeVariable(JavaTypeVariable),
    Parameterized(JavaParameterizedType),
    Wildcard(JavaWildcardType),
    Intersection(JavaIntersectionType),
    Void,
    Null,
    Unknown,
}
```

```rust
pub enum PrimitiveType {
    Boolean,
    Byte,
    Short,
    Char,
    Int,
    Long,
    Float,
    Double,
}
```

### 4.4 类类型

```rust
pub struct JavaClassType {
    pub binary_name: String,
    pub package_name: Option<String>,
    pub enclosing_type: Option<JavaTypeId>,
    pub generic_parameters: Vec<JavaTypeId>,
}
```

必须区分：

- Binary Name。
- Canonical Name（可恢复时）。
- Simple Name。
- Package Name。
- Enclosing Type。

内部类名称不能仅通过简单字符串替换 `$` 和 `.` 得到可靠结果，应结合 Class 元数据及相关类结构。

### 4.5 数组类型

```rust
pub struct JavaArrayType {
    pub component_type: JavaTypeRef,
    pub dimensions: u16,
}
```

数组类型应保留元素类型和维度。

### 4.6 泛型类型

```rust
pub struct JavaParameterizedType {
    pub raw_type: JavaTypeRef,
    pub arguments: Vec<JavaTypeArgument>,
}
```

```rust
pub enum JavaTypeArgument {
    Exact(JavaTypeRef),
    Wildcard(JavaWildcardType),
}
```

```rust
pub struct JavaWildcardType {
    pub bound: Option<JavaTypeRef>,
    pub variance: WildcardVariance,
}

pub enum WildcardVariance {
    Unbounded,
    Extends,
    Super,
}
```

泛型信息来源可能包括：

- Signature Attribute。
- Method Signature。
- Class Signature。
- LocalVariableTypeTable。
- 其他可验证的类型元数据。

缺失泛型信息时不得凭借运行时擦除类型伪造原始泛型参数。

### 4.7 类型来源与可信度

```rust
pub enum TypeOrigin {
    ClassDescriptor,
    GenericSignature,
    StackMapTable,
    M2VerificationType,
    M3TypeAnalysis,
    DebugMetadata,
    InferredFromContext,
    Synthetic,
    Unknown,
}
```

类型来源和类型可信度必须分开管理。

例如：

- Descriptor 可以确定 JVM 擦除类型。
- Signature 可以提供泛型签名信息。
- M3 Type Analysis 可以推导表达式类型。
- Debug Metadata 可能提供局部变量泛型类型。

推断结果不得覆盖更高可信度的直接元数据。

## 5. 声明模型

### 5.1 声明分类

Java Semantic Model 至少支持：

- Package Declaration。
- Import Declaration。
- Class Declaration。
- Interface Declaration。
- Enum Declaration。
- Record Declaration。
- Annotation Declaration。
- Field Declaration。
- Method Declaration。
- Constructor Declaration。
- Parameter Declaration。
- Local Variable Declaration。
- Type Parameter Declaration。

### 5.2 声明基础结构

```rust
pub struct JavaDeclaration {
    pub declaration_id: JavaDeclarationId,
    pub name: Option<String>,
    pub declaration_kind: DeclarationKind,
    pub modifiers: JavaModifierSet,
    pub annotations: Vec<JavaAnnotationSemantic>,
    pub origin: SemanticOrigin,
}
```

```rust
pub enum DeclarationKind {
    Class,
    Interface,
    Enum,
    Record,
    Annotation,
    Field,
    Method,
    Constructor,
    Parameter,
    LocalVariable,
    TypeParameter,
}
```

### 5.3 类声明

```rust
pub struct JavaClassSemantic {
    pub declaration_id: JavaDeclarationId,
    pub name: String,
    pub class_kind: JavaClassKind,
    pub modifiers: JavaModifierSet,
    pub superclass: Option<JavaTypeRef>,
    pub interfaces: Vec<JavaTypeRef>,
    pub fields: Vec<JavaFieldSemantic>,
    pub methods: Vec<JavaMethodSemantic>,
    pub nested_types: Vec<JavaTypeId>,
    pub type_parameters: Vec<JavaTypeId>,
}
```

```rust
pub enum JavaClassKind {
    Class,
    Interface,
    Enum,
    Record,
    Annotation,
}
```

类类型识别必须结合 Class 文件属性和结构，不得只通过访问标志判断。

### 5.4 字段声明

```rust
pub struct JavaFieldSemantic {
    pub declaration_id: JavaDeclarationId,
    pub name: String,
    pub field_type: JavaTypeRef,
    pub modifiers: JavaModifierSet,
    pub constant_value: Option<JavaConstantSemantic>,
    pub initializer: Option<JavaExpressionId>,
}
```

### 5.5 方法声明

```rust
pub struct JavaMethodSemantic {
    pub declaration_id: JavaDeclarationId,
    pub name: String,
    pub return_type: JavaTypeRef,
    pub parameters: Vec<JavaParameterSemantic>,
    pub type_parameters: Vec<JavaTypeId>,
    pub thrown_types: Vec<JavaTypeRef>,
    pub modifiers: JavaModifierSet,
    pub body: Option<JavaMethodBodySemantic>,
    pub method_kind: JavaMethodKind,
}
```

### 5.6 方法类别

```rust
pub enum JavaMethodKind {
    Ordinary,
    Constructor,
    StaticInitializer,
    Abstract,
    Native,
    Bridge,
    Synthetic,
}
```

Bridge 和 Synthetic 是 Class 文件层面的属性，不应直接被当作普通 Java 源码声明。

是否保留或隐藏，交由 Class Recovery 策略处理。

### 5.7 参数声明

```rust
pub struct JavaParameterSemantic {
    pub declaration_id: JavaDeclarationId,
    pub name: Option<String>,
    pub parameter_type: JavaTypeRef,
    pub position: u16,
    pub modifiers: JavaModifierSet,
    pub is_synthetic: bool,
    pub is_mandated: bool,
}
```

参数名称恢复优先使用：

1. MethodParameters Attribute。
2. LocalVariableTable 中可靠的参数项。
3. 其他可验证元数据。
4. 确定性生成名称。

生成名称必须标记 Synthetic 或 Inferred，不能伪装成原始参数名。

## 6. 修饰符与注解模型

### 6.1 修饰符

```rust
pub struct JavaModifierSet {
    pub visibility: Visibility,
    pub flags: Vec<JavaModifier>,
}
```

```rust
pub enum Visibility {
    Public,
    Protected,
    PackagePrivate,
    Private,
}
```

```rust
pub enum JavaModifier {
    Static,
    Final,
    Abstract,
    Native,
    Synchronized,
    Strictfp,
    Transient,
    Volatile,
    Default,
    Sealed,
    NonSealed,
}
```

Modifier 的合法性必须依据声明类型和目标 Java 版本验证。

不得将 JVM Access Flags 与 Java Source Modifiers 直接视为一一对应。

### 6.2 注解

```rust
pub struct JavaAnnotationSemantic {
    pub annotation_type: JavaTypeRef,
    pub elements: Vec<JavaAnnotationElement>,
    pub origin: SemanticOrigin,
}
```

```rust
pub enum JavaAnnotationElement {
    Constant(JavaConstantSemantic),
    EnumConstant {
        enum_type: JavaTypeRef,
        constant_name: String,
    },
    ClassLiteral(JavaTypeRef),
    NestedAnnotation(JavaAnnotationSemantic),
    Array(Vec<JavaAnnotationElement>),
    Unknown,
}
```

注解信息应区分 RuntimeVisible、RuntimeInvisible 等元数据来源。

## 7. 表达式语义模型

### 7.1 表达式基础结构

```rust
pub struct JavaExpressionSemantic {
    pub expression_id: JavaExpressionId,
    pub expression_kind: JavaExpressionKind,
    pub expression_type: JavaTypeRef,
    pub operands: Vec<JavaExpressionId>,
    pub origin: SemanticOrigin,
    pub status: SemanticNodeStatus,
}
```

### 7.2 表达式分类

```rust
pub enum JavaExpressionKind {
    Literal,
    VariableReference,
    ThisReference,
    SuperReference,
    FieldAccess,
    ArrayAccess,
    MethodInvocation,
    ConstructorInvocation,
    NewObject,
    NewArray,
    Unary,
    Binary,
    Assignment,
    CompoundAssignment,
    Cast,
    Conditional,
    InstanceOf,
    Lambda,
    MethodReference,
    ClassLiteral,
    ArrayInitializer,
    Parenthesized,
    Unknown,
}
```

### 7.3 表达式操作符

```rust
pub enum JavaOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,

    BitAnd,
    BitOr,
    BitXor,
    LeftShift,
    RightShift,
    UnsignedRightShift,

    Equal,
    NotEqual,
    LessThan,
    LessThanOrEqual,
    GreaterThan,
    GreaterThanOrEqual,

    LogicalAnd,
    LogicalOr,

    UnaryPlus,
    UnaryMinus,
    LogicalNot,
    BitwiseNot,

    PreIncrement,
    PostIncrement,
    PreDecrement,
    PostDecrement,

    Assign,
    AddAssign,
    SubtractAssign,
    MultiplyAssign,
    DivideAssign,
    RemainderAssign,
    BitAndAssign,
    BitOrAssign,
    BitXorAssign,
    LeftShiftAssign,
    RightShiftAssign,
    UnsignedRightShiftAssign,
}
```

### 7.4 调用语义

```rust
pub struct JavaInvocationSemantic {
    pub receiver: Option<JavaExpressionId>,
    pub method: JavaMethodReference,
    pub arguments: Vec<JavaExpressionId>,
    pub invocation_kind: InvocationKind,
}
```

```rust
pub enum InvocationKind {
    Static,
    Virtual,
    Interface,
    Special,
    Dynamic,
}
```

JVM Invocation Kind 与 Java 源码调用表达式之间不是简单的一一映射。

例如：

- invokespecial 可能表示构造方法调用。
- invokespecial 也可能表示 super 调用。
- invokedynamic 可能对应 Lambda、方法引用、字符串拼接或其他动态调用机制。

不得仅凭 Opcode 直接生成 Java 语法结构。

### 7.5 表达式值语义

表达式必须能够表达：

- Result Type。
- Value Category。
- Side Effect。
- Evaluation Order。
- Nullability（能够推断时）。
- Exception Behavior。
- Source Provenance。

```rust
pub struct JavaExpressionProperties {
    pub has_side_effect: Option<bool>,
    pub may_throw: Option<bool>,
    pub evaluation_order: EvaluationOrder,
    pub value_category: ValueCategory,
}
```

```rust
pub enum EvaluationOrder {
    LeftToRight,
    Explicit,
    Unknown,
}
```

```rust
pub enum ValueCategory {
    Value,
    Variable,
    MethodReference,
    Unknown,
}
```

对于具有副作用的表达式，恢复过程中不得任意改变求值顺序。

## 8. 语句语义模型

### 8.1 语句基础结构

```rust
pub struct JavaStatementSemantic {
    pub statement_id: JavaStatementId,
    pub statement_kind: JavaStatementKind,
    pub children: Vec<JavaStatementId>,
    pub expressions: Vec<JavaExpressionId>,
    pub origin: SemanticOrigin,
    pub status: SemanticNodeStatus,
}
```

### 8.2 语句分类

```rust
pub enum JavaStatementKind {
    Block,
    Expression,
    VariableDeclaration,
    If,
    Switch,
    While,
    DoWhile,
    For,
    EnhancedFor,
    Return,
    Throw,
    Break,
    Continue,
    Labeled,
    Try,
    Synchronized,
    Assert,
    Empty,
    Unknown,
}
```

### 8.3 语句和表达式分离

表达式不能被直接当作语句。

例如：

```java
a + b;
```

与：

```java
return a + b;
```

具有不同的语句语义。

模型必须保留 Statement 与 Expression 的关系。

### 8.4 Block 结构

Block 必须保持语句的执行顺序。

不得因为源码格式化或 AST 构建而改变语句顺序。

## 9. 控制流语义模型

### 9.1 定位

JavaControlSemantic 表示 Java 语言层面的控制结构，不直接等同于 M3 CFG。

### 9.2 结构分类

```rust
pub enum JavaControlKind {
    Conditional,
    Switch,
    WhileLoop,
    DoWhileLoop,
    ForLoop,
    EnhancedForLoop,
    LabeledBlock,
    BreakTransfer,
    ContinueTransfer,
}
```

### 9.3 控制结构

```rust
pub struct JavaControlSemantic {
    pub control_id: String,
    pub control_kind: JavaControlKind,
    pub condition: Option<JavaExpressionId>,
    pub body: Vec<JavaStatementId>,
    pub parent_control: Option<String>,
    pub source_blocks: Vec<String>,
}
```

### 9.4 控制目标

Break 和 Continue 必须具有明确目标。

```rust
pub struct JavaControlTransfer {
    pub transfer_kind: ControlTransferKind,
    pub target_control_id: String,
    pub label: Option<String>,
}

pub enum ControlTransferKind {
    Break,
    Continue,
}
```

无法确定目标时不得生成无标签 break/continue 作为猜测。

## 10. 变量和作用域语义模型

### 10.1 变量分类

- Field。
- Parameter。
- Local Variable。
- Catch Parameter。
- Resource Variable。
- Enhanced For Variable。
- Pattern Variable。
- Synthetic Variable。

### 10.2 变量模型

```rust
pub struct JavaVariableSemantic {
    pub declaration_id: JavaDeclarationId,
    pub name: Option<String>,
    pub variable_type: JavaTypeRef,
    pub variable_kind: JavaVariableKind,
    pub scope_id: Option<JavaScopeId>,
    pub origin: SemanticOrigin,
}
```

### 10.3 变量类别

```rust
pub enum JavaVariableKind {
    Field,
    Parameter,
    Local,
    CatchParameter,
    Resource,
    EnhancedFor,
    Pattern,
    Synthetic,
}
```

### 10.4 Scope 模型

```rust
pub struct JavaScopeSemantic {
    pub scope_id: JavaScopeId,
    pub parent_scope: Option<JavaScopeId>,
    pub declarations: Vec<JavaDeclarationId>,
    pub children: Vec<JavaScopeId>,
    pub scope_kind: ScopeKind,
}
```

```rust
pub enum ScopeKind {
    Class,
    Method,
    Constructor,
    Block,
    Loop,
    Catch,
    TryResource,
    Lambda,
    Pattern,
}
```

### 10.5 作用域约束

- 变量引用必须能够关联声明，或明确标记为未解析。
- 同一作用域中的名称冲突必须被检测。
- 变量生命周期不能简单等同于 JVM Local Slot 生命周期。
- SSA Value 不能直接等同于 Java 局部变量。
- 一个 Java 变量可能对应多个 SSA Definition。
- 一个 Local Slot 可能在不同生命周期被不同 Java 变量复用。

变量恢复的具体算法由 JRX-M4-007 定义。

## 11. 语义来源与可信度

### 11.1 来源模型

```rust
pub struct SemanticOrigin {
    pub sources: Vec<SourceOrigin>,
    pub confidence: SemanticConfidence,
    pub inference: InferenceKind,
}
```

```rust
pub enum SemanticConfidence {
    Certain,
    High,
    Medium,
    Low,
    Unknown,
}
```

```rust
pub enum InferenceKind {
    DirectMetadata,
    DerivedFromAnalysis,
    StructuralInference,
    Heuristic,
    Synthetic,
    Unknown,
}
```

### 11.2 来源追踪要求

每个语义节点应能够记录：

- Bytecode Offset。
- Method IR Operation。
- SSA Value。
- CFG Block。
- M2 Semantic Fact。
- Debug Metadata。
- 推断规则 ID。

### 11.3 可信度规则

1. 直接元数据不等于完整源码信息。
2. 结构推断必须保留推断依据。
3. 启发式结果必须标记 Heuristic。
4. Unknown 不得转化为 Certain。
5. Synthetic 节点必须标记 Synthetic。
6. 多来源冲突必须保留冲突诊断。

## 12. 节点状态与不确定性

### 12.1 节点状态

```rust
pub enum SemanticNodeStatus {
    Complete,
    Partial,
    Approximate,
    Unsupported,
    Invalid,
}
```

### 12.2 不确定性模型

```rust
pub struct SemanticUncertainty {
    pub reason: UncertaintyReason,
    pub description: String,
    pub affected_sources: Vec<SourceOrigin>,
}
```

```rust
pub enum UncertaintyReason {
    MissingMetadata,
    AmbiguousControlFlow,
    AmbiguousType,
    AmbiguousVariable,
    UnsupportedOpcodeSemantics,
    UnsupportedLanguageFeature,
    ConflictingEvidence,
    LostSourceInformation,
}
```

### 12.3 不确定性传播

不确定性应局部传播。

例如：

某个变量名称无法恢复，不应影响表达式的运算类型和方法调用语义。

但若表达式类型不确定影响到重载方法解析，则该表达式及其依赖节点必须保留相应的不确定性。

## 13. M3 到 Java Semantic Model 的映射

### 13.1 映射原则

M3 的分析结果是事实来源，Java Semantic Model 是语言级解释。

映射不能改变 M3 已经确认的 JVM 语义。

### 13.2 核心映射关系

| M3 实体 | Java Semantic Model |
|---|---|
| MethodIR | JavaMethodSemantic |
| SSA Value | JavaExpressionSemantic 或中间值 |
| IR Operation | Expression/Statement 来源 |
| CFG BasicBlock | JavaControlSemantic 来源 |
| Phi Node | 条件表达式、变量合并等候选语义 |
| Def-Use Chain | 变量引用关系候选 |
| Type Fact | JavaTypeRef |
| Exception Edge | Java 异常控制语义候选 |
| Loop Analysis | Java Loop Semantic 候选 |

上述关系不是一一映射。

一个 Java 表达式可能包含多个 IR Operation；一个 IR Operation 也可能参与多个高级语义结构的恢复。

### 13.3 Phi Node 处理

Phi Node 不能直接转化为 Java 变量声明。

例如：

```java
int result;

if (condition) {
    result = 1;
} else {
    result = 2;
}
```

其 Phi 可能代表条件汇合点，但是否能恢复为局部变量声明、条件表达式或其他结构，必须结合：

- 定义位置。
- Use 位置。
- Dominance。
- 变量生命周期。
- 表达式副作用。
- 控制结构。

### 13.4 Exception Edge 处理

M3 Exception Edge 是控制流分析实体。

Java Semantic Model 不能直接将每条异常边生成一个 catch 块。

必须结合 ExceptionTable、Handler、异常类型、受保护区间和实际控制结构恢复 try/catch/finally。

## 14. 模型一致性约束

### 14.1 Identity Integrity

所有引用必须指向有效模型实体。

### 14.2 Type Integrity

类型引用必须满足：

- 类型实体存在，或状态明确为 Unknown。
- 参数类型与方法 Descriptor 不冲突。
- 字段类型与字段 Descriptor 不冲突。
- 数组组件类型合法。
- 泛型边界满足模型约束。

### 14.3 Declaration Integrity

- 声明名称在对应作用域内合法。
- 参数位置唯一。
- 方法参数数量与方法签名一致。
- 构造方法不得具有普通返回类型声明。
- 非法修饰符组合必须诊断。

### 14.4 Expression Integrity

- 操作数引用有效。
- 运算符与操作数类型兼容。
- 调用参数与目标方法签名兼容。
- 表达式结果类型明确或标记 Unknown。
- 副作用和求值顺序不能被丢失。

### 14.5 Scope Integrity

- Scope Parent 不得形成循环。
- Declaration 不得同时属于互不兼容的作用域。
- Variable Reference 必须具有可追踪的目标。
- 跨作用域访问必须符合 Java 语言约束。

### 14.6 Control Integrity

- Break/Continue 目标必须有效。
- 控制结构父子关系必须无环。
- Return 必须符合方法返回类型。
- 异常结构必须保留控制流来源。

## 15. Java Semantic Model Validator

### 15.1 组件

```rust
pub struct JavaSemanticModelValidator {
    // Validator implementation
}
```

### 15.2 验证类别

| Validator | 检查内容 |
|---|---|
| IdentityValidator | ID 和引用完整性 |
| TypeValidator | 类型一致性 |
| DeclarationValidator | 声明合法性 |
| ExpressionValidator | 表达式语义 |
| StatementValidator | 语句语义 |
| ScopeValidator | 作用域关系 |
| ControlValidator | 控制目标 |
| ProvenanceValidator | 来源信息 |
| UncertaintyValidator | 不确定性传播 |

### 15.3 验证结果

```rust
pub struct SemanticModelValidationResult {
    pub status: SemanticModelStatus,
    pub errors: Vec<SemanticValidationIssue>,
    pub warnings: Vec<SemanticValidationIssue>,
    pub incomplete_nodes: Vec<String>,
}
```

```rust
pub enum SemanticModelStatus {
    Valid,
    ValidWithWarnings,
    Partial,
    Invalid,
}
```

### 15.4 验证策略

- Strict：违反语义约束时拒绝发布完整模型。
- Standard：允许局部不完整节点，但必须保留诊断。
- BestEffort：尽可能保留恢复结果，明确标注风险。

验证器不得通过自动修改语义节点来掩盖错误。

## 16. 序列化与版本管理

### 16.1 序列化要求

Java Semantic Model 应支持稳定序列化，供：

- Recovery Pipeline。
- SQLite 元数据索引。
- 文件系统 Artifact。
- 调试工具。
- Regression Test。
- Desktop 和 CLI 查询。

### 16.2 版本信息

```rust
pub struct SemanticSchemaVersion {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}
```

### 16.3 兼容策略

- Major：不兼容模型变更。
- Minor：向后兼容扩展。
- Patch：不改变模型语义的修正。
- 未知字段应允许按兼容策略处理。
- 反序列化失败必须生成明确诊断。

## 17. Rust Crate 建议

| Crate | 职责 |
|---|---|
| classveil-java-semantic | Java Semantic Model 核心实体 |
| classveil-java-types | Java 类型模型 |
| classveil-java-declarations | Java 声明模型 |
| classveil-java-expressions | 表达式语义模型 |
| classveil-java-statements | 语句语义模型 |
| classveil-java-scopes | 变量与作用域模型 |
| classveil-semantic-validator | 语义模型验证 |

上述是逻辑模块边界，不要求全部独立 Crate。

依赖约束：

- Java Semantic Model 可以依赖稳定的公共 ID、诊断和类型接口。
- 不得反向依赖 Desktop、CLI。
- 不得依赖具体 Source Generator。
- 不得直接持有 M3 内部可变数据结构。
- M3 到 M4 的转换通过显式 Adapter 完成。

## 18. 测试与验收要求

### 18.1 单元测试

覆盖：

- Java Type Model。
- Declaration Model。
- Expression Model。
- Statement Model。
- Control Model。
- Scope Model。
- Provenance Model。
- Uncertainty Model。

### 18.2 集成测试

至少覆盖：

1. M3 Method IR 到 Java Semantic Model。
2. SSA Value 到表达式来源映射。
3. Type Fact 到 JavaTypeRef。
4. Phi Node 与条件汇合语义。
5. Exception Edge 与异常结构候选。
6. Debug Metadata 与变量名称映射。
7. 不完整分析结果的局部传播。

### 18.3 一致性测试

必须验证：

- 所有引用均可解析。
- 所有类型关系合法。
- 声明关系一致。
- 表达式操作数完整。
- Scope 无循环。
- Control Transfer 目标有效。
- Source Provenance 可追踪。

### 18.4 差分测试

可使用 CFR、Vineflower、Procyon 等工具输出作为辅助参考。

差分结果不能直接作为正确性判据，必须结合 JVM 规范和 Java 编译器验证。

## 19. 验收标准

本规范的实施验收必须满足：

| 编号 | 验收项目 | 通过条件 |
|---|---|---|
| AC-001 | 顶层模型 | JavaSemanticModel 可构建 |
| AC-002 | 类型模型 | 支持规定类型分类 |
| AC-003 | 声明模型 | 支持规定声明实体 |
| AC-004 | 表达式模型 | 支持规定表达式分类 |
| AC-005 | 语句模型 | 支持规定语句分类 |
| AC-006 | 控制模型 | 控制目标可追踪 |
| AC-007 | Scope 模型 | 声明和引用关系完整 |
| AC-008 | Provenance | 来源信息可追踪 |
| AC-009 | Uncertainty | 不确定性可表达和传播 |
| AC-010 | Validator | 可检测模型不一致 |
| AC-011 | Serialization | 模型可稳定序列化 |
| AC-012 | M3 Adapter | 能消费规定 M3 输入 |
| AC-013 | Regression | 固定数据集回归通过 |

规范完成不代表上述工程验收已经通过。

## 20. 架构决策记录

### JRX-M4-ADR-010：建立独立 Java Type Model

Java 类型模型独立于 JVM Verification Type 和 M3 Type Fact。

### JRX-M4-ADR-011：声明与引用分离

Java Declaration 与 Expression Reference 分别建模，避免变量声明和使用混合。

### JRX-M4-ADR-012：表达式与语句分离

Expression 和 Statement 使用独立模型，避免源码生成阶段进行语义猜测。

### JRX-M4-ADR-013：SSA Value 不等同于 Java Variable

SSA 是数据流分析实体，Java Variable 是语言声明实体，两者通过恢复映射关联。

### JRX-M4-ADR-014：Phi Node 不直接生成源码结构

Phi 仅提供控制流汇合和数据值合并信息，必须通过结构恢复算法解释。

### JRX-M4-ADR-015：类型可信度与类型状态分离

类型是否解析成功和类型来源可信度分别表达。

### JRX-M4-ADR-016：统一 Source Provenance

所有关键语义节点保留来源追踪。

### JRX-M4-ADR-017：局部不确定性传播

局部恢复失败不得无条件扩大为整个方法或 Class 的失败。

### JRX-M4-ADR-018：Java Semantic Model 独立于 Java AST

语义模型服务于多种恢复和输出策略，AST 负责具体语法结构。

### JRX-M4-ADR-019：模型版本显式化

Java Semantic Model 必须具有独立 Schema Version。

---

## 21. 本规范交付物

1. Java Semantic Model 顶层模型。
2. Java Type Model。
3. Java Declaration Model。
4. Java Expression Semantic Model。
5. Java Statement Semantic Model。
6. Java Control Semantic Model。
7. Java Variable & Scope Semantic Model。
8. Semantic Provenance Model。
9. Semantic Uncertainty Model。
10. Semantic Model Validator Contract。
11. Serialization Contract。
12. M3-to-M4 Adapter Contract。

## 22. 后续规范衔接

| 后续规范 | 依赖本规范的内容 |
|---|---|
| JRX-M4-003 Expression Recovery | Java Type、Expression、Provenance |
| JRX-M4-004 Statement Recovery | Statement、Expression |
| JRX-M4-005 Control Flow Recovery | Control、Statement |
| JRX-M4-006 Exception Recovery | Control、Statement、Type |
| JRX-M4-007 Variable & Scope Recovery | Declaration、Variable、Scope、SSA Mapping |
| JRX-M4-008 Java AST Construction | 全部语义实体 |
| JRX-M4-009 Java Source Generation | Java AST |
| JRX-M4-010 Quality Assessment | Status、Confidence、Provenance |
| JRX-M4-011 Recovery Orchestration | 全部模型和状态 |
| JRX-M4-012 Testing & Acceptance | 全部模型契约 |

---

**规范状态：JRX-M4-002 已完成规范编制。**

M4 当前进度：2/12。

下一篇：**JRX-M4-003《Expression Recovery 规范》**，重点定义 JVM Stack-based IR/SSA 到 Java 表达式树的恢复算法，包括运算符优先级、类型转换、方法调用、字段访问、数组访问、短路逻辑、条件表达式、Lambda 与 invokedynamic 的处理策略。