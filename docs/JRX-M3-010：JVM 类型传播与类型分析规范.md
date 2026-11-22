# JRX-M3-010：JVM 类型传播与类型分析规范

- **规范编号**：JRX-M3-010
- **规范名称**：JVM 类型传播与类型分析规范
- **所属系列**：JRX-M3 — IR & Analysis
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：
  - JRX-M1-004《Constant Pool 解析规范》
  - JRX-M1-005《Class 结构解析规范》
  - JRX-M2-005《JVM Verification Type System 规范》
  - JRX-M2-007《JVM Frame State 与 Method Context 规范》
  - JRX-M2-008《StackMapTable 语义解析与验证规范》
  - JRX-M2-009《JVM Semantic Validation 规范》
  - JRX-M3-006《Method IR 与指令提升规范》
  - JRX-M3-007《SSA 与 Phi Node 规范》
  - JRX-M3-008《Def-Use 与 Use-Def Chain 规范》
  - JRX-M3-009《Data Flow Analysis Framework 规范》
- **后续规范**：
  - JRX-M3-011《Method Analysis Orchestration 与结果模型规范》
  - JRX-M3-012《M3 测试与验收规范》

---

## 1. 目的

本规范定义 Classveil 的 JVM Type Analysis。

类型分析负责根据 JVM 字节码语义、Method Descriptor、Verification Type、IR Operation、SSA Definition 和控制流关系，推导程序中值的类型信息。

核心目标：

1. 建立统一的 IR Type Model。
2. 建立 JVM Verification Type 到 IR Type 的映射。
3. 定义 SSA Value 的类型推断。
4. 建立类型格 Type Lattice。
5. 定义 Phi Node 的类型合并。
6. 支持引用类型层次分析。
7. 支持数组类型分析。
8. 支持 Null、Uninitialized 和 Unknown 类型状态。
9. 支持方法调用、字段访问和对象创建的类型传播。
10. 支持异常控制流中的类型传播。
11. 建立类型置信度和诊断机制。
12. 为 M4 Java Semantic Recovery 提供可靠类型信息。

本规范只负责静态类型推断，不负责恢复 Java 源码变量声明、泛型声明或完整表达式类型。

## 2. 设计原则

### 2.1 复用 JVM Verification Type System

M2 已经定义 JVM Verification Type。

M3 不得重新定义一套与其冲突的 Verification Type。

本规范定义 IR Type，并建立二者之间的映射关系。

### 2.2 静态分析

不得：

- 执行目标 Java 程序。
- 调用目标方法。
- 执行 Bootstrap Method。
- 加载目标 Class 到 JVM。
- 依赖运行时反射。
- 通过执行目标程序获取真实类型。

### 2.3 类型推断与源码类型恢复分离

类型推断回答：

> 某个 IR Value 在 JVM 语义下具有什么类型约束？

源码类型恢复回答：

> 原始 Java 程序中开发者声明的变量或表达式使用了什么源代码类型？

两者不能等同。

### 2.4 类型信息必须保留来源

每项类型结论都必须能够追踪：

- Bytecode Offset。
- IR Operation。
- SSA Value。
- Method Descriptor。
- Constant Pool Entry。
- StackMapTable Frame。
- 类型合并来源。

### 2.5 不确定性显式表达

不能把 Unknown 类型强制转换为 Object，也不能把不完整类型信息当作精确类型。

---

## 3. 总体架构

```mermaid
flowchart TD
    A["Method IR / SSA"] --> B["Type Analysis Input Adapter"]
    C["M2 Verification Types"] --> B
    D["Class Metadata"] --> B
    E["Method Descriptors"] --> B

    B --> F["IR Type Model"]
    F --> G["Type Constraint Builder"]
    G --> H["Type Lattice"]
    H --> I["Type Transfer Functions"]
    I --> J["Dataflow Engine"]
    J --> K["Phi Type Merge"]
    K --> L["Type Propagation"]
    L --> M["Type Result Validator"]
    M --> N["Type Analysis Result"]
```

### 3.1 组件

| 组件 | 职责 |
|---|---|
| Type Analysis Input Adapter | 适配 M2/M3 输入 |
| IR Type Model | 定义 IR 类型 |
| Type Constraint Builder | 提取类型约束 |
| Type Lattice | 类型格和合并语义 |
| Type Hierarchy Resolver | 引用类型层次查询 |
| Type Transfer Functions | Operation 类型传播 |
| Phi Type Merger | SSA 合并值类型推断 |
| Type Propagation Engine | 调用 M3-009 |
| Type Result Validator | 类型结果验证 |
| Type Diagnostics | 类型诊断和来源追踪 |

---

## 4. IR Type Model

### 4.1 类型分类

IR Type 分为：

1. Primitive Type。
2. Reference Type。
3. Array Type。
4. Null Type。
5. Uninitialized Type。
6. Return Address Type。
7. Top Type。
8. Bottom Type。
9. Unknown Type。

### 4.2 Primitive Type

```rust
pub enum PrimitiveType {
    Boolean,
    Byte,
    Char,
    Short,
    Int,
    Long,
    Float,
    Double,
}
```

JVM 操作数栈上的 boolean、byte、char、short 通常按 int 计算。

因此必须区分：

- Java Source Primitive Type。
- JVM Computational Type。

### 4.3 Computational Type

```rust
pub enum ComputationalType {
    Int,
    Long,
    Float,
    Double,
    Reference,
    ReturnAddress,
}
```

说明：

- Boolean、Byte、Char、Short 在多数 JVM 运算中归入 Int。
- Long、Double 属于 Category 2。
- Reference 不等同于具体 Java Class。
- ReturnAddress 用于历史字节码兼容处理。

### 4.4 Reference Type

```rust
pub enum ReferenceType {
    Class(ClassType),
    Array(ArrayType),
}
```

### 4.5 Class Type

```rust
pub struct ClassType {
    pub internal_name: String,
}
```

使用 JVM Internal Name，例如：

- `java/lang/Object`
- `java/lang/String`
- `java/util/List`

不得混淆 Internal Name 与 Java Source Name。

### 4.6 Array Type

```rust
pub struct ArrayType {
    pub component: Box<IrType>,
    pub dimensions: u16,
}
```

需要保留数组维度和元素类型。

示例：

```text
int[]
java/lang/String[]
java/lang/String[][]
```

数组类型的引用层次合并必须遵循 JVM 数组类型规则，不能只按名称字符串比较。

### 4.7 完整 IR Type

```rust
pub enum IrType {
    Primitive(PrimitiveType),
    Reference(ReferenceType),
    Null,
    Uninitialized(UninitializedType),
    ReturnAddress,
    Top,
    Bottom,
    Unknown(UnknownType),
}
```

### 4.8 Uninitialized Type

```rust
pub struct UninitializedType {
    pub allocation_offset: u32,
    pub class_type: Option<ClassType>,
}
```

Uninitialized 类型必须保留对象创建指令的字节码位置。

对于构造方法中的 UninitializedThis，必须复用 M2 的对应语义，不得自行推断其已初始化。

### 4.9 Unknown Type

```rust
pub enum UnknownType {
    MissingMetadata,
    MissingHierarchy,
    UnsupportedOperation,
    ConflictingConstraints,
    IncompleteInput,
    LegacySubroutine,
}
```

Unknown 必须携带具体原因。

不能把 Unknown 直接当作 `java/lang/Object`。

---

## 5. JVM Verification Type 映射

### 5.1 映射关系

| Verification Type | IR Type |
|---|---|
| Integer | Computational Int |
| Float | Float |
| Long | Long |
| Double | Double |
| Null | Null |
| Object | Reference |
| Uninitialized | Uninitialized |
| UninitializedThis | Uninitialized |
| Top | Top |

### 5.2 映射接口

```rust
pub struct VerificationTypeMapper;

impl VerificationTypeMapper {
    pub fn map(
        verification_type: &VerificationType,
        context: &TypeMappingContext,
    ) -> Result<IrType, TypeMappingError>;
}
```

### 5.3 类型信息损失

Verification Type 中的 Integer 不足以直接恢复原始 Java 类型：

- boolean
- byte
- char
- short
- int

这些类型可能共享 JVM Computational Type。

因此：

```text
VerificationType::Integer
    -> ComputationalType::Int
    -> IrType::Primitive(Int)
```

不能仅凭此映射推断原始源码一定声明为 `int`。

### 5.4 StackMapTable 来源

StackMapTable 提供的是验证类型约束，不是完整源码类型表。

必须标记类型来源为：

`StackMapDerived`

---

## 6. Type Fact 与 Type Constraint

### 6.1 Type Fact

Type Fact 表示某个 SSA Value 当前已知的类型信息。

```rust
pub struct TypeFact {
    pub value: SsaValueId,
    pub ty: IrType,
    pub confidence: TypeConfidence,
    pub provenance: Vec<TypeProvenance>,
}
```

### 6.2 Type Constraint

```rust
pub enum TypeConstraint {
    Exact(IrType),
    UpperBound(IrType),
    LowerBound(IrType),
    AssignableTo(IrType),
    EqualTo(SsaValueId),
    MergeOf(Vec<SsaValueId>),
    Unknown,
}
```

### 6.3 约束来源

```rust
pub enum TypeConstraintSource {
    MethodDescriptor,
    FieldDescriptor,
    ConstantPool,
    InstructionSemantics,
    StackMapTable,
    PhiNode,
    TypeCheck,
    Invocation,
    ArrayOperation,
    ClassHierarchy,
    ExceptionHandler,
}
```

### 6.4 约束强度

必须区分：

- Exact：精确类型事实。
- UpperBound：上界约束。
- LowerBound：下界约束。
- AssignableTo：赋值兼容约束。
- Unknown：无法确定。

不能将 AssignableTo 自动提升为 Exact。

---

## 7. Type Lattice

### 7.1 目的

Type Lattice 用于合并控制流路径上的类型信息。

它必须支持：

- 类型相等。
- 引用类型上界。
- Null 合并。
- 数组类型合并。
- 不兼容类型。
- 未初始化类型约束。
- Unknown。

### 7.2 类型格模型

```rust
pub struct TypeLattice {
    hierarchy: TypeHierarchyResolver,
}
```

### 7.3 类型合并结果

```rust
pub enum TypeMergeResult {
    Merged(IrType),
    Incompatible {
        left: IrType,
        right: IrType,
    },
    Unknown(UnknownType),
    Invalid {
        reason: String,
    },
}
```

### 7.4 Primitive 类型合并

规则：

- 相同 Primitive Type：保留该类型。
- 不同 Primitive Type：按 JVM 指令语义检查兼容性。
- 不允许任意将 int 与 float 合并为 Number。
- 不允许将 long 与 double 合并为 Object。

### 7.5 Reference 类型合并

两个 Reference Type 的合并需要计算公共上界。

例如：

```text
String
Integer
    |
    v
Object
```

但不能简单认为所有引用类型都只合并到 Object。

应优先利用可用的 Class Hierarchy Metadata。

### 7.6 Null 合并

\[
merge(Null,T)=T
\]

对于 Reference Type，Null 可以作为引用类型的一个合法值。

但 Null 不能与 Primitive Type 直接合并为引用类型。

### 7.7 数组类型合并

数组类型合并遵循 JVM 类型规则。

示例：

```text
String[]
Integer[]
    |
    v
Object[]
```

对于 Primitive Array：

```text
int[]
long[]
```

不能推断为 Object[]。

两者可以存在共同的引用上界，但该上界必须通过 JVM 数组类型规则计算。

### 7.8 Uninitialized 类型合并

两个 Uninitialized Value 只有在满足相同 allocation identity 等严格条件时才允许合并。

Uninitialized 与 Initialized Reference 不得直接合并为普通 Reference。

如果无法建立合法合并，必须报告类型冲突或验证错误。

### 7.9 Top、Bottom、Unknown

必须区分：

- Bottom：没有可达值或格中的最小元素。
- Top：格中的最大元素。
- Unknown：当前分析无法确定类型。
- Top 不等于 Unknown。
- Bottom 不等于 Null。

---

## 8. Class Hierarchy Resolver

### 8.1 目的

Class Hierarchy Resolver 负责查询 Class、Interface 和 Array 的继承关系。

### 8.2 输入

优先使用：

- 当前 Class 文件。
- 用户提供的 Classpath。
- 用户提供的 JAR。
- 已解析的 Class Metadata。
- 可用的 JDK API 元数据。

Classveil 不要求系统安装 JDK。

### 8.3 缺失类型

如果某个父类或接口缺失：

- 保留已知直接继承关系。
- 标记层次不完整。
- 不得自行补造不存在的继承信息。
- 必要时返回 Unknown。

### 8.4 接口关系

必须支持：

- Class extends Class。
- Class implements Interface。
- Interface extends Interface。
- 多接口继承。
- Object 根类型。

### 8.5 Resolver API

```rust
pub trait TypeHierarchyResolver {
    fn direct_super_class(
        &self,
        class: &ClassType,
    ) -> Result<Option<ClassType>, HierarchyError>;

    fn direct_interfaces(
        &self,
        class: &ClassType,
    ) -> Result<Vec<ClassType>, HierarchyError>;

    fn is_assignable(
        &self,
        source: &IrType,
        target: &IrType,
    ) -> Result<TypeRelation, HierarchyError>;

    fn common_super_type(
        &self,
        left: &IrType,
        right: &IrType,
    ) -> Result<TypeMergeResult, HierarchyError>;
}
```

### 8.6 类型关系

```rust
pub enum TypeRelation {
    Equal,
    Assignable,
    NotAssignable,
    Unknown,
}
```

### 8.7 接口公共上界

如果两个 Class 实现多个共同接口，可能存在多个共同上界。

V1 应采用明确、确定性的合并策略：

1. 保留已知公共接口集合。
2. 根据 JVMS 可验证约束筛选合法上界。
3. 如果需要单一类型，选择符合策略的保守公共上界。
4. 无法确定时返回 Unknown 或带有候选上界的分析结果。

不得随意依赖 HashMap 遍历顺序选择接口。

### 8.8 缺失 JDK 类型

对于常见类型，可以使用经过版本管理的轻量级平台类型元数据。

但必须：

- 记录来源和版本。
- 允许用户 Classpath 覆盖。
- 明确标记外部元数据。
- 不得把外部元数据伪装成目标 Class 文件证据。

---

## 9. Type Transfer Function

### 9.1 总体规则

每个 IR Operation 必须具有明确的类型传播规则。

不支持的 Operation 不得默认传播任意类型。

### 9.2 常量

| Operation | 类型来源 |
|---|---|
| Integer Constant | Int |
| Long Constant | Long |
| Float Constant | Float |
| Double Constant | Double |
| String Constant | java/lang/String |
| Null Constant | Null |
| Class Constant | java/lang/Class |
| Method Handle Constant | java/lang/invoke/MethodHandle |
| Method Type Constant | java/lang/invoke/MethodType |

Constant Dynamic 的类型由 Constant Pool 中的 NameAndType Descriptor 确定。

不得执行其 Bootstrap Method。

### 9.3 Arithmetic

根据 Operand Computational Type 和 Opcode 推导结果。

例如：

```text
iadd -> Int
ladd -> Long
fadd -> Float
dadd -> Double
```

非法 Operand Type 必须产生诊断。

### 9.4 Conversion

类型转换严格遵循 JVM Opcode：

```text
i2l -> Long
i2f -> Float
i2d -> Double
l2i -> Int
f2d -> Double
```

不能只根据输入和输出的源码类型名称推断。

### 9.5 Comparison

比较指令结果类型根据 Opcode 决定。

JVM 比较指令通常生成 int 结果。

条件分支本身不产生普通 SSA Value，除非 IR 明确定义条件值。

### 9.6 Array Operation

必须根据 Array Reference 和 Opcode 校验：

- Array Load。
- Array Store。
- Array Length。
- Array Creation。
- Multi-dimensional Array Creation。

Array Load 的结果类型必须遵循 Opcode 和数组组件类型。

Array Store 必须验证值类型与数组组件类型之间的兼容关系。

### 9.7 Object Allocation

`new` 产生与分配 Class 对应的 Uninitialized Type。

只有满足 M2 构造方法语义的初始化操作，才能将对应 Uninitialized Value 转换为 Initialized Reference。

### 9.8 Type Check

`instanceof` 产生 Int 结果。

`checkcast` 产生目标 Reference Type 约束。

不能将 `checkcast` 理解为执行时必然成功。

### 9.9 Field Access

字段类型来源于 Field Descriptor。

- getfield：根据字段 Descriptor 确定结果类型。
- putfield：验证输入值与字段类型兼容。
- getstatic：同样根据字段 Descriptor。
- putstatic：同样进行兼容性检查。

### 9.10 Method Invocation

方法调用结果类型来自 Method Descriptor。

```text
Invocation
    |
    v
Method Descriptor
    |
    +--> Parameter Types
    |
    +--> Return Type
```

必须校验：

- Receiver Type。
- Parameter Count。
- Parameter Types。
- Return Type。
- Static/Instance 调用形式。
- Interface Invocation 语义。
- Constructor Invocation 语义。

对于 void 返回值，不生成普通返回 SSA Value。

### 9.11 InvokeDynamic

`invokedynamic` 的调用点参数和返回类型来自其调用点 Descriptor。

不得执行 Bootstrap Method。

Bootstrap Method 的潜在动态行为不能被静态分析框架假定为已经解析。

---

## 10. SSA Value 类型传播

### 10.1 SSA Value

每个 SSA Value 必须拥有独立类型事实。

```rust
pub struct SsaValueType {
    pub value: SsaValueId,
    pub ty: IrType,
    pub confidence: TypeConfidence,
    pub source: Vec<TypeProvenance>,
}
```

### 10.2 Definition 驱动

类型约束优先由 Definition 产生。

例如：

- Constant Definition。
- Arithmetic Definition。
- Conversion Definition。
- Invocation Result Definition。
- Field Read Definition。
- Array Read Definition。
- Phi Definition。

### 10.3 Use 校验

Use 必须与 Definition 的类型约束一致。

如果 Use 的上下文要求某种类型，而 Definition 不能满足：

- 输出 Type Conflict。
- 保留来源。
- 不得静默修改 Definition 类型。

### 10.4 参数

方法参数类型直接来自 Method Descriptor。

Instance Method 的 Receiver 来自 this 参数约束。

构造方法中的 this 必须遵循 UninitializedThis 规则。

### 10.5 Phi Node 类型

Phi Result 类型根据所有有效 Incoming Edge 对应的 Value Type 合并。

\[
T_{\phi}=merge(T_1,T_2,\ldots,T_n)
\]

合并必须按 EdgeId 区分 Incoming。

不同 Edge 来自同一 Predecessor Block 时，不得擅自丢弃边身份。

### 10.6 循环 Phi

循环中的 Phi 可能产生递归类型约束。

V1 必须使用 M3-009 的固定点框架解决类型传播。

不能通过一次性遍历 SSA Graph 得出最终结果。

### 10.7 不可达 Block

不可达 Block 的类型信息必须与可达路径区分。

不能将不可达 Block 中的定义当成可达运行路径上的真实类型事实。

---

## 11. Exception-aware Type Propagation

### 11.1 异常边

类型传播必须复用 M3-003 的 Exceptional Edge。

### 11.2 Handler Exception Value

Handler 入口异常对象类型来自 ExceptionTable 的 Catch Type。

如果 Catch Type 为 catch-all，则根据 JVM 语义处理 Throwable 范围。

不能将 catch-all 直接解释为 Throwable 的精确运行时类型。

### 11.3 Handler Local Variables

Handler 的 Local Variable 状态必须来自异常发生点的输入 Frame。

不能使用异常指令正常执行后的 Local Variables 状态。

### 11.4 多异常来源

多个异常边进入同一 Handler 时：

- 异常对象类型根据边来源合并。
- Local Variable 状态根据异常边状态合并。
- 保留 ExceptionTable 顺序。
- 缺失类型元数据时保留 Unknown。

### 11.5 保守异常边

对于 Conservative Exception Edge：

- 可以参与保守类型分析。
- 结果置信度不得高于其来源证据。
- 不得将保守推断当作精确异常类型。

---

## 12. Type Confidence

### 12.1 目的

类型分析结果必须区分类型值和证据强度。

### 12.2 Confidence

```rust
pub enum TypeConfidence {
    Exact,
    Strong,
    Inferred,
    Conservative,
    Unknown,
}
```

### 12.3 含义

| 级别 | 说明 |
|---|---|
| Exact | 有明确 Descriptor 或确定指令语义支持 |
| Strong | 多个独立强约束一致 |
| Inferred | 根据控制流或类型关系推断 |
| Conservative | 使用保守公共上界或不完整层次 |
| Unknown | 无法可靠确定 |

### 12.4 置信度传播

类型合并不能无条件提升置信度。

例如：

- Exact + Exact：结果可能仍为 Exact，但必须检查合并类型是否唯一且有完整依据。
- Exact + Inferred：通常不得高于 Inferred。
- Inferred + Conservative：结果不得高于 Conservative。
- Unknown 参与关键约束：必须评估是否导致最终结果 Unknown。

### 12.5 Confidence 不等于概率

Confidence 是证据等级，不是统计概率。

不得把 Strong 解释成 90% 等数字。

---

## 13. Type Provenance

### 13.1 来源模型

```rust
pub enum TypeProvenance {
    MethodDescriptor {
        method: MethodId,
        parameter_index: Option<u16>,
    },
    FieldDescriptor {
        field: FieldId,
    },
    BytecodeInstruction {
        offset: u32,
    },
    StackMapFrame {
        offset: u32,
    },
    PhiMerge {
        phi: PhiNodeId,
    },
    ClassHierarchy {
        class: ClassType,
    },
    ExceptionHandler {
        handler_offset: u32,
    },
    ConstantPool {
        index: u16,
    },
}
```

### 13.2 来源链

一个类型结论可以具有多个来源。

必须能够查询：

- 类型为什么被推导出来。
- 哪些 Definition 参与合并。
- 哪些 CFG Edge 参与合并。
- 是否使用不完整的 Class Hierarchy。
- 是否使用 Conservative Exception Edge。

### 13.3 来源稳定性

Provenance 应采用稳定排序。

不得依赖 HashMap 随机遍历顺序。

---

## 14. 类型结果模型

### 14.1 Analysis Result

```rust
pub struct MethodTypeAnalysisResult {
    pub method_id: MethodId,
    pub values: Vec<SsaValueType>,
    pub diagnostics: Vec<TypeDiagnostic>,
    pub status: TypeAnalysisStatus,
}
```

### 14.2 Status

```rust
pub enum TypeAnalysisStatus {
    Complete,
    Partial,
    Unsupported,
    Failed,
    Cancelled,
}
```

### 14.3 Type Diagnostic

```rust
pub enum TypeDiagnosticKind {
    TypeConflict,
    InvalidOperationType,
    InvalidInvocationType,
    InvalidFieldType,
    InvalidArrayType,
    InvalidConstructorState,
    MissingHierarchyMetadata,
    UnknownType,
    UninitializedUse,
    IncompatiblePhiInputs,
    IncompleteExceptionType,
    UnsupportedTypeOperation,
}
```

### 14.4 结果完整性

- Complete：所有声明支持的分析范围均已完成。
- Partial：存在未解决的类型约束或不完整输入。
- Unsupported：存在不支持的类型语义。
- Failed：分析发生不可恢复错误。
- Cancelled：分析被取消。

Unknown Type 不自动意味着整个 Method Analysis Failed。

但必须反映在对应 Value 的结果和诊断中。

---

## 15. API 设计

### 15.1 Type Analyzer

```rust
pub struct TypeAnalyzer;

impl TypeAnalyzer {
    pub fn analyze(
        &self,
        method: &SsaMethod,
        context: &TypeAnalysisContext,
        options: &TypeAnalysisOptions,
    ) -> Result<
        MethodTypeAnalysisResult,
        TypeAnalysisError,
    >;
}
```

### 15.2 Context

```rust
pub struct TypeAnalysisContext {
    pub class_hierarchy: Arc<dyn TypeHierarchyResolver>,
    pub verification_context: VerificationContext,
    pub method_metadata: MethodMetadata,
}
```

### 15.3 Options

```rust
pub struct TypeAnalysisOptions {
    pub use_stack_map_constraints: bool,
    pub use_class_hierarchy: bool,
    pub include_exception_edges: bool,
    pub max_iterations: usize,
    pub max_type_constraints: usize,
    pub validate_result: bool,
}
```

### 15.4 Crate 建议

| Crate | 职责 |
|---|---|
| classveil-type | IR Type Model |
| classveil-type-lattice | Type Lattice |
| classveil-type-hierarchy | Class Hierarchy Resolver |
| classveil-type-analysis | Type Constraint 与传播 |
| classveil-analysis | 通用 Dataflow Framework |

具体 Crate 是否独立，必须遵循 JRX-TECH-003 的依赖治理原则。

不能仅为了目录完整而拆分过多 Crate。

---

## 16. 安全与资源治理

### 16.1 输入限制

必须限制：

- Class Hierarchy 深度。
- 类型约束数量。
- Phi Incoming 数量。
- 类型合并次数。
- 分析迭代次数。
- 类型来源链长度。
- 数组维度。

### 16.2 循环继承

如果输入 Class Metadata 存在非法继承循环：

- 输出诊断。
- 停止相关层次查询或返回 Unknown。
- 不允许无限递归。

### 16.3 不可信 Class Metadata

Class 文件及外部 Classpath 都属于不可信输入。

不得因为 Class Metadata 声称某个继承关系就跳过基本一致性检查。

### 16.4 取消

Type Analysis 必须支持 Task Runtime Cancellation。

取消后不得发布 Complete 状态。

---

## 17. 测试规范

### 17.1 IR Type Tests

| 编号 | 测试 |
|---|---|
| UT-001 | Primitive Type |
| UT-002 | Computational Type |
| UT-003 | Reference Type |
| UT-004 | Array Type |
| UT-005 | Null Type |
| UT-006 | Uninitialized Type |
| UT-007 | Unknown Type |
| UT-008 | Type Provenance |

### 17.2 Verification Mapping Tests

- Integer。
- Float。
- Long。
- Double。
- Null。
- Object。
- Uninitialized。
- UninitializedThis。
- Top。

验证不得错误恢复原始 Java Primitive Type。

### 17.3 Lattice Tests

- 相同类型合并。
- 不同 Primitive 类型。
- String 与 Object。
- Class 与 Interface。
- 多接口公共上界。
- Null 与 Reference。
- Primitive Array。
- Reference Array。
- 不兼容 Uninitialized。
- Unknown 合并。
- Top 和 Bottom。

### 17.4 Operation Transfer Tests

- Constant。
- Arithmetic。
- Conversion。
- Compare。
- Array Load/Store。
- Array Creation。
- Object Allocation。
- Constructor Invocation。
- Field Read/Write。
- Method Invocation。
- InvokeDynamic。
- Checkcast。
- Instanceof。
- Return。

### 17.5 SSA Tests

- 参数类型传播。
- Constant 类型传播。
- 多 Definition。
- Diamond Phi。
- Loop Phi。
- Nested Phi。
- Phi Edge Identity。
- 不兼容 Phi。
- 不可达 Block。
- 未初始化对象传播。

### 17.6 Exception Tests

- 单 Handler。
- 多 Handler。
- Catch Type。
- Catch-all。
- 多异常来源。
- Handler Local Variable Merge。
- Conservative Edge。
- Unknown Hierarchy。

### 17.7 Differential Tests

使用独立参考实现和测试工具验证：

- JVM Verification Type。
- StackMapTable。
- Method Descriptor。
- 字段 Descriptor。
- Class Hierarchy。
- 数组类型关系。

CFR、Vineflower、ASM 等工具只能用于测试和对照，不作为正式运行时依赖。

### 17.8 Fuzz Tests

覆盖：

- 深层继承关系。
- 多接口继承。
- 缺失父类。
- 循环继承。
- 多维数组。
- 复杂 Phi。
- 类型冲突。
- Uninitialized Value。
- 异常 Handler。
- 超大类型约束集合。

---

## 18. 性能基准

主要指标：

| 指标 | 说明 |
|---|---|
| SSA Value Count | Value 数量 |
| Phi Count | Phi 数量 |
| Type Constraint Count | 类型约束数量 |
| Merge Count | 类型合并次数 |
| Hierarchy Query Count | 层次查询次数 |
| Cache Hit Rate | 类型查询缓存命中率 |
| Iteration Count | 固定点迭代次数 |
| Memory Usage | 内存消耗 |
| Total Duration | 总耗时 |

优化方向：

1. Type Interning。
2. Hierarchy Query Cache。
3. Memoized Common Super Type。
4. Compact Type Representation。
5. Sparse Constraint Storage。
6. Provenance Deduplication。

任何缓存不得破坏类型分析的确定性。

---

## 19. 与 M4 Java Source Recovery 的关系

M3-010 输出类型事实，供 M4 使用。

M4 可以结合：

- Type Fact。
- Type Confidence。
- Type Provenance。
- Method Descriptor。
- Field Descriptor。
- Local Variable Table。
- Generic Signature。
- Source-level Semantic Constraints。

恢复 Java 源码表达式和变量声明类型。

但不能将 M3 推导类型直接视为原始源码类型。

例如：

```java
Object value = getValue();
```

如果方法返回类型为 Object，M3 可以确认 Object 类型。

但如果原始源码声明为接口类型，而字节码和当前元数据无法区分，M3 不得虚构源码声明。

### 19.1 M4 输入契约

M4 必须能够获取：

- 每个 SSA Value 的类型。
- 类型置信度。
- 类型来源。
- 未解决类型约束。
- 类型诊断。
- 分析完成状态。

---

## 20. 交付物

| 编号 | 交付物 |
|---|---|
| DEL-001 | IR Type Model |
| DEL-002 | Computational Type Model |
| DEL-003 | Verification Type Mapper |
| DEL-004 | Type Constraint Model |
| DEL-005 | Type Lattice |
| DEL-006 | Class Hierarchy Resolver |
| DEL-007 | Type Transfer Functions |
| DEL-008 | SSA Value Type Propagation |
| DEL-009 | Phi Type Merge |
| DEL-010 | Exception-aware Type Analysis |
| DEL-011 | Type Confidence Model |
| DEL-012 | Type Provenance Model |
| DEL-013 | Type Diagnostic Model |
| DEL-014 | Method Type Analysis Result |
| DEL-015 | Type Analysis API |
| DEL-016 | Unit Tests |
| DEL-017 | Integration Tests |
| DEL-018 | Differential Tests |
| DEL-019 | Fuzz Tests |
| DEL-020 | Performance Benchmarks |
| DEL-021 | M4 Type Analysis Contract |

---

## 21. 验收标准

- [ ] IR Type Model 完成。
- [ ] Computational Type Model 完成。
- [ ] Verification Type Mapping 完成。
- [ ] Type Constraint Model 完成。
- [ ] Type Lattice 完成。
- [ ] Null Type 语义完成。
- [ ] Uninitialized Type 语义完成。
- [ ] Array Type 合并完成。
- [ ] Class Hierarchy Resolver 完成。
- [ ] 缺失类型处理完成。
- [ ] Operation Type Transfer 完成。
- [ ] SSA Value Type Propagation 完成。
- [ ] Phi Type Merge 完成。
- [ ] Loop Phi 固定点传播完成。
- [ ] Exception-aware Type Propagation 完成。
- [ ] Type Confidence 完成。
- [ ] Type Provenance 完成。
- [ ] Type Diagnostic 完成。
- [ ] Resource Budget 完成。
- [ ] Cancellation 完成。
- [ ] Complete/Partial/Unsupported 状态完成。
- [ ] 单元测试通过。
- [ ] 集成测试通过。
- [ ] 差分测试通过。
- [ ] Fuzz 测试通过。
- [ ] 不执行目标程序。
- [ ] M4 类型输入契约明确。

本规范的编制完成不代表代码实现和上述测试已经完成。

---

## 22. 架构决策记录

### JRX-M3-ADR-090：独立建立 IR Type Model

**决策**：M3 定义 IR Type，复用 M2 Verification Type。

**原因**：Verification Type 是 JVM 验证模型，不等同于完整的分析类型模型。

### JRX-M3-ADR-091：区分 Computational Type 与 Source Type

**决策**：类型分析区分 JVM Computational Type 和 Java Source Primitive Type。

**原因**：避免将 JVM int 计算类型错误恢复为源码 int 声明。

### JRX-M3-ADR-092：采用 Type Lattice

**决策**：类型传播通过 Lattice 和固定点算法实现。

**原因**：支持控制流合并和循环 Phi。

### JRX-M3-ADR-093：类型合并依赖 Class Hierarchy

**决策**：引用类型公共上界依赖 Class Hierarchy Resolver。

**原因**：避免简单将不同引用类型统一降级到 Object。

### JRX-M3-ADR-094：缺失层次信息不伪造

**决策**：缺失父类或接口元数据时返回 Unknown 或保守结果。

**原因**：保证类型推断的可解释性。

### JRX-M3-ADR-095：Phi 使用 Edge-aware Merge

**决策**：Phi 类型合并按照 Edge Identity 处理。

**原因**：保留多重边和异常路径的语义。

### JRX-M3-ADR-096：类型结果附带 Confidence

**决策**：所有类型结论可以附带证据等级。

**原因**：为源码恢复和反编译质量评估提供可靠依据。

### JRX-M3-ADR-097：不执行 Bootstrap Method

**决策**：InvokeDynamic 和 ConstantDynamic 只解析静态描述信息。

**原因**：遵循 Classveil 静态分析和安全边界。

---

## 23. 后续工作

下一篇：

**JRX-M3-011《Method Analysis Orchestration 与结果模型规范》**

主要内容：

1. Method Analysis Pipeline。
2. M1/M2/M3 分析阶段集成。
3. CFG、IR、SSA、Def-Use、Dataflow、Type Analysis 的依赖关系。
4. Analysis Task DAG。
5. Analysis Context。
6. Result Aggregation。
7. Partial / Unsupported / Failed 状态传播。
8. Cancellation 与 Resource Budget。
9. Cache 与 Analysis Fingerprint。
10. M4 交付接口。
11. 测试和验收。
