# JRX-M4-003：Expression Recovery 规范

- **规范编号**：JRX-M4-003
- **规范名称**：Expression Recovery 规范
- **所属系列**：JRX-M4 — Java Source Recovery
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：JRX-M4-001、JRX-M4-002、JRX-M1、JRX-M2、JRX-M3 全系列

---

## 1. 目的

本规范定义 Classveil Java Expression Recovery 的架构、输入输出、表达式恢复算法、操作符映射、类型转换、求值顺序、副作用和恢复质量约束。

表达式恢复的目标是将 JVM 低层计算过程转换为 Java 高层表达式。

例如，字节码和 IR 中可能存在：

```text
ILOAD 1
ILOAD 2
IADD
ISTORE 3
```

对应的 Java 语义可能是：

```java
int result = a + b;
```

但这种映射并非简单的一对一关系。

同一段字节码可能存在多种等价 Java 表达式；编译器也可能拆分、合并或优化原始表达式。

因此，Expression Recovery 必须同时考虑：

- SSA 数据依赖。
- 表达式类型。
- 操作符语义。
- 运算优先级。
- 左右求值顺序。
- 副作用。
- 异常行为。
- 变量生命周期。
- 控制流合并。
- 源码可表达性。

## 2. 架构定位

### 2.1 处理链路

```mermaid
flowchart TD
    A["M3 Method IR"] --> D["Expression Recovery"]
    B["M3 SSA / Def-Use"] --> D
    C["M3 Type Analysis"] --> D
    E["M2 Semantic Context"] --> D
    D --> F["Expression Graph"]
    F --> G["Expression Tree"]
    G --> H["Java Semantic Model"]
    H --> I["Statement Recovery"]
```

### 2.2 职责边界

| 层次 | 职责 |
|---|---|
| M2 | JVM 指令静态语义 |
| M3 | IR、SSA、数据依赖和类型分析 |
| M4-003 | Java 表达式恢复 |
| M4-004 | Java 语句恢复 |
| M4-008 | Java AST 构建 |
| M4-009 | Java 源码生成 |

Expression Recovery 不负责：

- 重新构建 SSA。
- 重新执行 JVM 指令语义分析。
- 完整恢复 Java 语句。
- 构建最终 Java AST。
- 直接生成 Java 源码文本。

## 3. 核心设计原则

### 3.1 SSA-driven

以 M3 SSA 和 Def-Use 为主要数据依赖来源。

不得仅通过连续 Opcode 匹配恢复表达式。

### 3.2 Type-aware

表达式恢复必须使用 M3 Type Analysis 和 M2 JVM Semantic Model。

### 3.3 Evaluation-order-preserving

不得改变 Java 表达式的求值顺序。

### 3.4 Side-effect-aware

必须识别可能产生副作用的表达式。

### 3.5 Semantics-preserving

生成表达式必须保持原始字节码的可观察语义。

### 3.6 Explicit Fallback

无法安全恢复时，保留低层语义节点并标记 Partial 或 Unsupported，不得生成看似合理但语义错误的 Java 表达式。

## 4. 输入模型

### 4.1 输入实体

| 输入 | 来源 | 用途 |
|---|---|---|
| Method IR | M3-006 | 指令级操作 |
| SSA Graph | M3-007 | 值依赖 |
| Def-Use Chain | M3-008 | 使用关系 |
| Type Analysis Result | M3-010 | 类型推断 |
| CFG | M3-002/003 | 控制流上下文 |
| Frame State | M2-007 | JVM 语义辅助 |
| Stack Effect | M2-006 | 操作数语义 |
| Semantic Validation | M2-009 | 指令合法性 |
| Class Model | M1 | 字段和方法签名 |
| Java Semantic Model | M4-002 | 类型及声明信息 |

### 4.2 输入完整性

```rust
pub enum ExpressionInputStatus {
    Complete,
    Partial,
    Unsupported,
    Invalid,
}
```

输入必须携带：

- Class Artifact Identity。
- Method Identity。
- IR Schema Version。
- SSA Schema Version。
- Type Analysis Status。
- Semantic Validation Status。

### 4.3 输入约束

1. 不允许直接使用未经验证的 IR。
2. 不允许把 Partial SSA 当作完整 SSA。
3. 不允许丢失 Source Mapping。
4. 不允许将 Unknown Type 自动转换为 Object。
5. 不允许忽略异常控制流中的值定义。
6. 输入不完整时必须保留影响范围。

## 5. Expression Recovery 总体架构

### 5.1 组件

```mermaid
flowchart TB
    A["Input Adapter"] --> B["Expression Candidate Builder"]
    B --> C["SSA Dependency Resolver"]
    C --> D["Operation Semantic Mapper"]
    D --> E["Type & Conversion Resolver"]
    E --> F["Expression Graph Builder"]
    F --> G["Evaluation Order Validator"]
    G --> H["Side Effect Analyzer"]
    H --> I["Expression Tree Normalizer"]
    I --> J["Expression Validator"]
    J --> K["Java Semantic Expression"]
```

### 5.2 组件职责

| 组件 | 职责 |
|---|---|
| Input Adapter | 接入 M3/M2 输入 |
| Candidate Builder | 识别表达式候选范围 |
| Dependency Resolver | 解析 SSA 依赖 |
| Semantic Mapper | IR Operation 到 Java 表达式语义 |
| Type Resolver | 解析表达式类型和转换 |
| Graph Builder | 构建表达式 DAG |
| Order Validator | 验证求值顺序 |
| Side Effect Analyzer | 识别副作用 |
| Normalizer | 规范化表达式结构 |
| Validator | 验证表达式语义 |

### 5.3 两阶段表达式构建

采用 Expression Graph → Expression Tree 两阶段结构。

第一阶段构建可共享节点的有向无环图。

第二阶段根据 Java 源码表达能力决定是否：

- 直接生成表达式树。
- 拆分为临时变量。
- 保留共享中间值。
- 标记无法安全内联。

不能为了生成简洁表达式而破坏值的单次求值语义。

## 6. 表达式基础模型

### 6.1 Expression Node

```rust
pub struct ExpressionNode {
    pub id: JavaExpressionId,
    pub kind: JavaExpressionKind,
    pub expression_type: JavaTypeRef,
    pub operands: Vec<JavaExpressionId>,
    pub properties: JavaExpressionProperties,
    pub provenance: SemanticOrigin,
    pub status: SemanticNodeStatus,
}
```

### 6.2 Expression Graph

```rust
pub struct ExpressionGraph {
    pub method_id: JavaMethodId,
    pub nodes: Vec<ExpressionNode>,
    pub roots: Vec<JavaExpressionId>,
    pub dependencies: Vec<ExpressionDependency>,
    pub status: ExpressionRecoveryStatus,
}
```

```rust
pub struct ExpressionDependency {
    pub producer: JavaExpressionId,
    pub consumer: JavaExpressionId,
    pub operand_position: u16,
}
```

### 6.3 节点身份

- 每个表达式节点必须具有唯一 ID。
- 不得使用 SSA Value ID 直接替代 Java Expression ID。
- Expression 与 SSA Value 通过 Provenance 关联。
- 一个表达式可以引用多个 SSA Value。
- 一个 SSA Value 可能对应多个表达式候选解释。

## 7. SSA 到表达式图的恢复

### 7.1 基本规则

SSA Definition 提供值来源。

SSA Use 提供依赖关系。

Expression Recovery 根据 Definition 的 Operation 类型建立表达式候选节点。

例如：

```text
v1 = Constant(10)
v2 = Constant(20)
v3 = Add(v1, v2)
v4 = Multiply(v3, v1)
```

候选表达式：

```java
(10 + 20) * 10
```

### 7.2 递归恢复

```rust
pub struct ExpressionResolver {
    // Memoized SSA-to-expression resolver
}
```

逻辑流程：

1. 获取目标 SSA Value。
2. 查询 Definition。
3. 判断 Definition Operation。
4. 获取 Operation 的输入 SSA Values。
5. 递归解析输入。
6. 检查循环依赖和递归深度。
7. 检查类型和副作用。
8. 构建 Expression Node。
9. 保存 SSA 与 Expression 映射。
10. 返回表达式候选结果。

### 7.3 Memoization

相同 SSA Value 在同一恢复上下文中应复用表达式候选节点。

但是，复用节点不代表生成源码时可以重复执行表达式。

例如：

```java
int x = getValue();
return x + x;
```

不能因为两个 Use 指向同一 SSA Value，就生成：

```java
return getValue() + getValue();
```

这会改变方法调用次数和副作用。

### 7.4 循环依赖

SSA 图中的循环依赖通常通过 Phi Node 表示。

Expression Resolver 不得无限递归展开 Phi。

Phi 应作为控制流合并候选，交由表达式与控制结构联合恢复。

### 7.5 单次定义与多次使用

| 情况 | 策略 |
|---|---|
| 纯常量，多次使用 | 可共享表达式 |
| 无副作用计算，多次使用 | 根据成本和上下文决定内联 |
| 方法调用，多次使用 | 禁止直接复制执行 |
| 字段读取，多次使用 | 需考虑 volatile、并发和可观察状态 |
| 数组读取，多次使用 | 需考虑数组修改和异常 |
| 分配对象，多次使用 | 禁止重复分配替代共享值 |

## 8. JVM Operation 到 Java Expression 映射

### 8.1 常量

支持：

- Integer。
- Long。
- Float。
- Double。
- String。
- Null。
- Class Literal。
- Primitive Constant。

特殊数值必须正确生成：

```java
Float.NaN
Double.NaN
Float.POSITIVE_INFINITY
Double.NEGATIVE_INFINITY
```

必须考虑浮点常量精度和字面量后缀。

### 8.2 算术表达式

| IR Operation | Java 表达式 |
|---|---|
| Add | `a + b` |
| Subtract | `a - b` |
| Multiply | `a * b` |
| Divide | `a / b` |
| Remainder | `a % b` |
| Negate | `-a` |
| ShiftLeft | `a << b` |
| ShiftRight | `a >> b` |
| UnsignedShiftRight | `a >>> b` |

必须根据操作数类型确定 Java 运算符语义。

特别注意：

- 整数溢出行为。
- 整数除零异常。
- 浮点 NaN。
- 浮点无穷大。
- 移位距离掩码。
- byte、short、char 的一元数值提升。
- long 与 int 的二元数值提升。

### 8.3 比较表达式

支持：

```java
a == b
a != b
a < b
a <= b
a > b
a >= b
```

必须区分：

- Primitive Value Comparison。
- Reference Identity Comparison。
- Null Comparison。
- Floating-point Comparison。

JVM 的 `lcmp`、`fcmpl`、`fcmpg`、`dcmpl`、`dcmpg` 可能被用于构造 Java 条件表达式。

NaN 的比较行为必须与 JVM 语义保持一致。

### 8.4 逻辑表达式

支持：

```java
a && b
a || b
!a
```

逻辑短路表达式与按位布尔运算不能混淆。

只有在能够证明控制流和求值顺序一致时，才允许将分支结构恢复为 `&&` 或 `||`。

### 8.5 字段访问

支持：

```java
object.field
ClassName.field
this.field
super.field
```

必须保留：

- Receiver。
- Owner Type。
- Field Type。
- Static/Instance 属性。
- 字段访问顺序。
- 可能的 NullPointerException。
- volatile 访问语义。

不能随意将实例字段访问改写成静态字段访问。

### 8.6 数组访问

支持：

```java
array[index]
```

必须保留：

- Array Expression。
- Index Expression。
- 元素类型。
- 求值顺序。
- NullPointerException。
- ArrayIndexOutOfBoundsException。

### 8.7 方法调用

支持：

```java
object.method(arg)
ClassName.method(arg)
this.method(arg)
super.method(arg)
```

恢复时必须检查：

1. 调用目标。
2. 调用类型。
3. Receiver。
4. 参数数量。
5. 参数顺序。
6. 参数类型。
7. 返回类型。
8. 异常行为。
9. 求值顺序。

不能仅根据方法名和参数数量确定调用目标。

### 8.8 构造对象

支持：

```java
new User()
new User(name)
```

必须结合 M2 的 Uninitialized Reference 和 `<init>` 调用语义。

必须正确区分：

- 对象分配。
- 构造方法调用。
- 构造参数。
- 构造方法所属类型。
- 构造完成前的未初始化引用。

禁止将不完整构造过程当作普通方法调用。

### 8.9 数组创建

支持：

```java
new int[10]
new String[rows][columns]
new int[] {1, 2, 3}
```

必须区分：

- newarray。
- anewarray。
- multianewarray。
- 数组初始化表达式。

只有能够证明初始化值和分配结构一致时，才生成数组初始化器。

## 9. Java 类型转换恢复

### 9.1 类型转换分类

- Primitive Widening。
- Primitive Narrowing。
- Reference Cast。
- Boxing。
- Unboxing。
- Numeric Promotion。
- Assignment Conversion。
- Invocation Conversion。
- String Conversion。

### 9.2 显式转换

示例：

```java
int value = (int) longValue;
String text = (String) object;
```

必须区分真实 Java Cast 与 JVM 内部计算所需的类型转换。

### 9.3 隐式转换

例如：

```java
long result = intValue + longValue;
```

不一定需要显式输出：

```java
long result = (long) intValue + longValue;
```

但省略转换必须确保 Java 编译器产生相同运算语义。

### 9.4 类型转换恢复规则

| 情况 | 处理 |
|---|---|
| Java 语言必需显式 Cast | 生成 Cast |
| Java 隐式转换可表达 | 优先省略 |
| 字节码转换仅为计算实现细节 | 不直接生成 Cast |
| 转换影响溢出行为 | 保留必要转换 |
| 类型未知 | 标记 Partial |
| 转换关系无法证明 | 不做猜测性简化 |

### 9.5 Boxing / Unboxing

支持：

```java
Integer.valueOf(value)
integerValue.intValue()
```

可以在满足语义约束时恢复为：

```java
Integer value = number;
int result = integerValue;
```

必须考虑：

- 自动装箱。
- 自动拆箱。
- NullPointerException。
- Integer Cache 不得用于改变对象身份语义。
- 泛型上下文。

不能仅因为出现 `valueOf` 就断定原始源码一定使用了自动装箱。

## 10. 操作符优先级与结合性

### 10.1 优先级模型

必须维护 Java 操作符优先级表。

| 优先级（高到低） | 操作符 |
|---|---|
| 1 | 后缀 `expr++`、`expr--` |
| 2 | 一元 `++`、`--`、`+`、`-`、`!`、`~`、Cast |
| 3 | `*`、`/`、`%` |
| 4 | `+`、`-` |
| 5 | `<<`、`>>`、`>>>` |
| 6 | `<`、`>`、`<=`、`>=`、`instanceof` |
| 7 | `==`、`!=` |
| 8 | `&` |
| 9 | `^` |
| 10 | `|` |
| 11 | `&&` |
| 12 | `||` |
| 13 | `?:` |
| 14 | `=` 及复合赋值 |

### 10.2 结合性

- 大多数二元运算符左结合。
- 一元运算符按 Java 语法规则解析。
- 三元条件表达式右结合。
- 赋值表达式右结合。

### 10.3 Parentheses Policy

生成表达式时必须根据父子节点的优先级和结合性决定是否需要括号。

例如：

```java
a + b * c
```

不能错误输出为：

```java
(a + b) * c
```

对非结合运算符还必须考虑操作数位置。

例如：

```java
a - (b - c)
```

不能简化为：

```java
a - b - c
```

### 10.4 保守原则

当无法证明去除括号不改变语义时，保留括号。

括号属于源码表达形式，不应被用作语义恢复的替代品。

## 11. 求值顺序与副作用

### 11.1 Java 求值顺序

Java 表达式通常遵循从左到右的求值规则，但不同结构有各自的控制语义。

恢复时必须准确保留：

- Receiver 求值。
- 参数求值。
- 数组引用求值。
- 数组索引求值。
- 二元表达式操作数求值。
- 赋值左侧求值。
- 赋值右侧求值。
- 短路条件求值。

### 11.2 副作用分类

```rust
pub enum SideEffectKind {
    MethodInvocation,
    FieldWrite,
    ArrayWrite,
    VolatileAccess,
    ObjectAllocation,
    ArrayAllocation,
    MonitorOperation,
    ExceptionObservable,
    Unknown,
}
```

### 11.3 副作用属性

```rust
pub struct SideEffectSummary {
    pub effects: Vec<SideEffectKind>,
    pub is_pure: Option<bool>,
    pub may_throw: Option<bool>,
    pub observable_order_required: bool,
}
```

### 11.4 内联策略

允许内联：

- 常量。
- 已证明纯净且不会引入额外异常行为的计算。
- 不改变求值次数和顺序的表达式。

谨慎内联：

- 方法调用。
- 字段读取。
- 数组读取。
- 对象分配。
- 可能抛出异常的运算。

禁止：

- 将多次引用同一 SSA Value 改写为多次执行有副作用的表达式。
- 改变方法调用参数顺序。
- 将短路运算改成无条件计算。
- 删除可能影响异常行为的表达式。

## 12. 条件表达式恢复

### 12.1 三元表达式

目标形式：

```java
condition ? trueValue : falseValue
```

需要满足：

1. 条件控制流能够识别。
2. 两个分支具有可合并结果。
3. Phi 输入与分支对应关系正确。
4. 表达式求值顺序一致。
5. 分支副作用没有被改变。

### 12.2 布尔表达式

条件分支可能恢复为：

```java
a && b
```

或：

```java
a || b
```

但不能仅依据 CFG 的形状进行判断，必须检查短路语义。

### 12.3 嵌套条件

支持嵌套三元表达式，但应根据优先级和可读性策略控制括号。

无法可靠恢复时，保留 Statement-level 条件结构，交由 JRX-M4-004 和 JRX-M4-005 处理。

## 13. 字符串拼接

### 13.1 支持形式

```java
"Hello " + name
```

### 13.2 invokedynamic 字符串拼接

Java 编译器可能使用 `invokedynamic` 和 StringConcatFactory 实现字符串拼接。

Classveil 必须：

1. 解析调用点描述符。
2. 读取 Bootstrap Method 元数据。
3. 识别已知字符串拼接机制。
4. 根据可验证的拼接配方恢复字符串表达式。
5. 保留动态参数的顺序。
6. 对无法识别的动态调用标记 Unsupported 或 Partial。

不得执行 Bootstrap Method。

### 13.3 字符串转换

必须考虑 Java 字符串拼接时的字符串转换规则。

不能将所有操作数无条件转换为普通 `toString()` 调用，因为 null、基本类型和特殊对象的转换行为可能不同。

## 14. Lambda 与 Method Reference

### 14.1 定位

Lambda 和 Method Reference 可能通过 invokedynamic、LambdaMetafactory 等机制实现。

### 14.2 Lambda 模型

目标形式：

```java
x -> x + 1
```

或：

```java
(a, b) -> calculate(a, b)
```

### 14.3 Method Reference

目标形式：

```java
String::valueOf
object::method
Type::new
```

### 14.4 恢复依赖

必须结合：

- invokedynamic CallSite Descriptor。
- Bootstrap Method Handle。
- Bootstrap Arguments。
- Functional Interface Type。
- SAM Method Descriptor。
- Implementation Method Handle。
- Captured Arguments。
- Synthetic Lambda Method。

### 14.5 恢复策略

| 场景 | 策略 |
|---|---|
| 标准 LambdaMetafactory | 尝试恢复 Lambda |
| 标准 altMetafactory | 解析支持的标志和参数 |
| 已识别方法引用 | 尝试恢复 Method Reference |
| 捕获变量明确 | 建立 Lambda 参数和闭包捕获映射 |
| Bootstrap 未知 | 保留动态调用语义 |
| 元数据不完整 | Partial |
| 不支持的动态机制 | Unsupported |

### 14.6 安全约束

Bootstrap Method 仅进行静态元数据分析。

绝不执行目标 Bootstrap Method。

## 15. 自增、自减与复合赋值

### 15.1 自增表达式

支持：

```java
i++;
++i;
```

必须区分：

- Prefix Increment。
- Postfix Increment。
- Increment Result Value。

### 15.2 复合赋值

支持：

```java
a += b;
array[index] *= value;
```

恢复复合赋值必须证明：

- 左侧表达式只求值一次。
- 右侧求值顺序一致。
- 类型转换一致。
- 运算结果一致。

否则应恢复为显式计算和赋值结构，或者保留更低层语义表示。

## 16. 表达式恢复状态

```rust
pub enum ExpressionRecoveryStatus {
    Complete,
    Partial,
    Approximate,
    Unsupported,
    Failed,
}
```

```rust
pub struct ExpressionRecoveryResult {
    pub graph: Option<ExpressionGraph>,
    pub expressions: Vec<JavaExpressionSemantic>,
    pub status: ExpressionRecoveryStatus,
    pub diagnostics: Vec<RecoveryDiagnostic>,
}
```

### 16.1 状态要求

- Complete：所有目标表达式均在支持范围内完成恢复。
- Partial：部分表达式未能恢复。
- Approximate：部分结构依赖推断。
- Unsupported：存在不支持的操作语义。
- Failed：恢复过程发生不可恢复错误。

局部表达式失败不应无条件导致整个方法失败。

## 17. Expression Validator

### 17.1 验证类别

| Validator | 检查内容 |
|---|---|
| DependencyValidator | SSA 依赖完整性 |
| TypeValidator | 表达式类型 |
| OperatorValidator | 操作符合法性 |
| EvaluationOrderValidator | 求值顺序 |
| SideEffectValidator | 副作用保持 |
| InvocationValidator | 调用目标和参数 |
| ConversionValidator | 类型转换 |
| PrecedenceValidator | 优先级和括号 |
| ProvenanceValidator | 来源追踪 |
| CycleValidator | 循环依赖 |

### 17.2 验证结果

```rust
pub struct ExpressionValidationResult {
    pub valid: bool,
    pub errors: Vec<ExpressionValidationIssue>,
    pub warnings: Vec<ExpressionValidationIssue>,
    pub incomplete_nodes: Vec<JavaExpressionId>,
}
```

### 17.3 原则

Validator 不得静默修复语义错误。

所有修复或规范化必须通过显式 Transformation Rule，并保留转换前后的来源关系。

## 18. Rust API 设计

```rust
pub struct ExpressionRecoveryRequest {
    pub method_id: JavaMethodId,
    pub ir: MethodIrRef,
    pub ssa: SsaGraphRef,
    pub type_analysis: TypeAnalysisRef,
    pub options: ExpressionRecoveryOptions,
}
```

```rust
pub struct ExpressionRecoveryOptions {
    pub allow_pure_expression_inline: bool,
    pub allow_conditional_expression: bool,
    pub allow_lambda_recovery: bool,
    pub allow_string_concat_recovery: bool,
    pub preserve_parentheses: bool,
    pub max_expression_depth: usize,
}
```

```rust
pub trait ExpressionRecoveryEngine {
    fn recover(
        &self,
        request: ExpressionRecoveryRequest,
    ) -> Result<ExpressionRecoveryResult, ExpressionRecoveryError>;
}
```

### 18.1 API 约束

- 输入引用必须不可变。
- 恢复过程必须可取消。
- 必须支持资源预算。
- 必须支持诊断。
- 必须保持确定性。
- 必须支持 Partial Result。
- 不得执行目标代码。
- 错误必须接入统一错误体系。

## 19. 性能与资源管理

必须防范：

- 深层表达式导致递归溢出。
- SSA 图重复展开。
- 大型表达式 DAG。
- 循环依赖。
- 超大方法。
- Lambda 捕获链过深。
- 超大 Bootstrap 元数据。

建议采用：

- Memoization。
- 有界遍历。
- 迭代式图遍历。
- Expression Node Budget。
- Recursion Depth Limit。
- Cancellation Token。
- Deterministic Traversal。

资源限制触发时返回 Partial 或明确的资源限制诊断，不得伪装为 Complete。

## 20. 测试与验收

### 20.1 单元测试

| 测试域 | 内容 |
|---|---|
| Constant | 常量与特殊浮点值 |
| Arithmetic | 算术和移位 |
| Comparison | 比较和 NaN |
| Logical | 短路逻辑 |
| Field | 字段访问 |
| Array | 数组访问 |
| Invocation | 方法调用 |
| Construction | 对象创建 |
| Conversion | 类型转换 |
| Conditional | 三元表达式 |
| String | 字符串拼接 |
| Lambda | Lambda |
| Method Reference | 方法引用 |
| Assignment | 赋值和复合赋值 |
| Side Effect | 副作用与求值次数 |

### 20.2 语义测试

重点验证：

1. 左右操作数求值顺序。
2. 方法调用次数。
3. 字段访问次数。
4. 数组访问次数。
5. 异常发生顺序。
6. 整数溢出。
7. 浮点 NaN。
8. 短路行为。
9. 类型转换。
10. SSA Value 多次使用。

### 20.3 编译测试

恢复的 Java 表达式应嵌入有效测试上下文，并通过目标 Java 版本编译器检查。

编译通过不代表语义等价，必须与独立语义测试结合。

### 20.4 Differential Testing

可与 CFR、Vineflower、Procyon 等输出进行结构差异比较。

不得将其他反编译器的输出作为唯一正确答案。

## 21. 验收标准

| 编号 | 验收项目 | 通过条件 |
|---|---|---|
| AC-001 | SSA 依赖 | 能正确解析 Def-Use |
| AC-002 | Expression Graph | 能构建表达式 DAG |
| AC-003 | 基础表达式 | 支持常量、算术、比较 |
| AC-004 | 复杂表达式 | 支持逻辑、条件和赋值 |
| AC-005 | 调用表达式 | Receiver 和参数顺序正确 |
| AC-006 | 类型转换 | 转换语义一致 |
| AC-007 | 求值顺序 | 不改变 Java 求值顺序 |
| AC-008 | 副作用 | 不引入重复执行 |
| AC-009 | 字符串拼接 | 支持可识别的标准形式 |
| AC-010 | Lambda | 支持标准 LambdaMetafactory 场景 |
| AC-011 | Method Reference | 支持可识别场景 |
| AC-012 | 括号 | 优先级和结合性正确 |
| AC-013 | Provenance | 来源可追踪 |
| AC-014 | 不确定性 | Partial/Unsupported 正确传播 |
| AC-015 | Resource Budget | 超限可控 |
| AC-016 | Regression | 固定语义测试集通过 |

## 22. 架构决策记录

### JRX-M4-ADR-020：SSA 驱动表达式恢复

表达式恢复以 SSA 和 Def-Use 为主要数据依赖依据，不采用简单 Opcode Pattern Matching。

### JRX-M4-ADR-021：Expression Graph 与 Expression Tree 分离

先建立表达式 DAG，再根据源码可表达性转换为树或引入临时变量。

### JRX-M4-ADR-022：表达式内联必须满足副作用约束

禁止因为 SSA Value 被多次使用而重复执行其对应表达式。

### JRX-M4-ADR-023：求值顺序优先于源码简洁性

不能为了生成更短源码而改变 Java 的求值顺序。

### JRX-M4-ADR-024：类型转换语义显式建模

显式和隐式转换均需进入语义模型，不得仅依赖文本生成阶段处理。

### JRX-M4-ADR-025：操作符优先级统一管理

建立集中式 Java Operator Precedence Model。

### JRX-M4-ADR-026：Lambda 静态恢复

仅分析 Bootstrap 元数据，不执行 Bootstrap Method。

### JRX-M4-ADR-027：无法安全恢复时保留低层结构

不允许猜测性生成语义不可靠的 Java 表达式。

### JRX-M4-ADR-028：表达式恢复与语句恢复分离

表达式层不承担完整控制结构和语句生成职责。

---

## 23. 本规范交付物

1. Expression Recovery Architecture。
2. Expression Graph Model。
3. SSA-to-Expression Mapping。
4. JVM Operation-to-Java Expression Mapping。
5. Java Operator Model。
6. Type Conversion Model。
7. Evaluation Order Model。
8. Side Effect Model。
9. String Concatenation Recovery Contract。
10. Lambda and Method Reference Recovery Contract。
11. Expression Validator。
12. Expression Recovery API。
13. Expression Recovery Test Matrix。

## 24. 后续规范衔接

| 后续规范 | 依赖内容 |
|---|---|
| JRX-M4-004 Statement Recovery | Expression Graph、Expression Semantic |
| JRX-M4-005 Control Flow Recovery | Conditional Expression |
| JRX-M4-006 Exception Recovery | Exception Behavior |
| JRX-M4-007 Variable & Scope Recovery | SSA Value、Variable Reference |
| JRX-M4-008 Java AST Construction | 完整表达式语义 |
| JRX-M4-009 Source Generation | Operator、Precedence、Parentheses |
| JRX-M4-010 Quality Assessment | Status、Confidence、Provenance |
| JRX-M4-011 Recovery Orchestration | Recovery Result |

---

**规范状态：JRX-M4-003 已完成规范编制。**

M4 当前进度：3/12。

下一篇：**JRX-M4-004《Statement Recovery 规范》**，定义从 IR、SSA 和 Expression Graph 恢复 Java Block、变量声明、表达式语句、赋值、Return、Throw、Break、Continue 等语句的规则，并建立语句顺序、副作用和语义一致性约束。