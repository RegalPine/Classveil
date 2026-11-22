# JRX-M2-005 JVM Verification Type System 规范

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M2-005 |
| 文档名称 | JVM Verification Type System 规范 |
| 所属阶段 | M2 — JVM Semantic Foundation |
| 所属模块 | Core Engine / JVM Semantic / Verification Types |
| 前置规范 | JRX-M1-004、JRX-M1-005、JRX-M1-006、JRX-M1-007、JRX-M1-008、JRX-M2-001 至 JRX-M2-004 |
| 后续规范 | JRX-M2-006、JRX-M2-007、JRX-M2-008、JRX-M2-009 |
| 技术语言 | Rust |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

JVM 字节码指令操作的是具有验证类型的值。

例如：

```text
iconst_1
istore_0
iload_0
ireturn
```

在这段指令执行过程中，局部变量和操作数栈中的值都需要具有一致的验证类型。

M2-002 已定义指令语义模型。

M2-003 已定义操作数栈。

M2-004 已定义局部变量表。

本规范统一定义它们共同使用的 Verification Type System。

## 1.2 建设目标

建立：

1. Verification Type 分类体系。
2. Primitive Verification Type。
3. Reference Verification Type。
4. Null Type。
5. Uninitialized Type。
6. UninitializedThis。
7. ReturnAddress 兼容性处理。
8. Object Type 与 Array Type。
9. 类型兼容性规则。
10. 类型替换规则。
11. 类型合并规则。
12. Class Hierarchy 查询接口。
13. 类型验证错误模型。
14. Rust 类型 API。

## 1.3 设计原则

| 原则 | 说明 |
|---|---|
| JVM Aligned | 遵循 JVMS 验证类型定义 |
| Explicit Type | 类型状态显式表示 |
| No Runtime Loading | 不加载目标 JVM 类 |
| No Code Execution | 不执行目标程序 |
| Context Aware | 类型判断考虑方法和指令上下文 |
| Deterministic | 类型计算可重复 |
| Conservative | 信息不足时不猜测类型 |
| Extensible | 支持未来版本的 JVM 类型扩展 |

---

# 2. Verification Type 概念

## 2.1 定义

Verification Type 是 JVM 字节码验证过程中使用的抽象类型。

它描述：

- 当前值属于哪一类 JVM 值。
- 当前值能否用于某类指令。
- 当前值占用多少 Slot。
- 当前值是否具有未初始化状态。
- 当前值是否能够与其他类型合并。

Verification Type 不是源码声明类型的完整表达。

## 2.2 与 Java 类型的区别

| Java 源码类型 | JVM Verification Type |
|---|---|
| boolean | Integer |
| byte | Integer |
| char | Integer |
| short | Integer |
| int | Integer |
| float | Float |
| long | Long |
| double | Double |
| 普通类引用 | Object |
| 数组引用 | Object（携带数组描述符） |
| null | Null |
| 尚未初始化的对象 | Uninitialized |

特别注意：

Java 的 boolean、byte、char、short、int 在 JVM 验证类型体系中统一使用 Integer。

## 2.3 与 JVM Descriptor 的区别

Descriptor 表示方法和字段的声明类型。

Verification Type 表示字节码执行状态中的抽象类型。

例如：

```text
Descriptor: Z
Verification Type: Integer
```

不能直接使用 Descriptor 代替 Verification Type。

---

# 3. Verification Type 分类

## 3.1 分类体系

```mermaid
flowchart TD
    A["VerificationType"] --> B["Primitive"]
    A --> C["Reference"]
    A --> D["Uninitialized"]
    A --> E["Special"]
    B --> B1["Integer"]
    B --> B2["Float"]
    B --> B3["Long"]
    B --> B4["Double"]
    C --> C1["Object"]
    C --> C2["Null"]
    D --> D1["Uninitialized"]
    D --> D2["UninitializedThis"]
    E --> E1["Top"]
    E --> E2["ReturnAddress Compatibility"]
```

本模型还必须支持 StackMapTable 中的 Top 表示。

ReturnAddress 则需要作为历史字节码兼容能力单独处理，不得与普通引用混淆。

## 3.2 Rust 枚举

```rust
pub enum VerificationType {
    Top,
    Integer,
    Float,
    Long,
    Double,
    Null,
    Object(ObjectType),
    Uninitialized(UninitializedObject),
    UninitializedThis,
    ReturnAddress(ReturnAddressType),
}
```

上述代码是模型设计示意。

实际实现应根据支持的 Class 版本和验证策略确定 ReturnAddress 的启用条件。

---

# 4. Primitive Verification Types

## 4.1 Integer

表示 JVM 整数类验证值。

对应：

- boolean。
- byte。
- char。
- short。
- int。

适用指令包括：

- iload。
- istore。
- iadd。
- isub。
- imul。
- idiv。
- irem。
- iand。
- ior。
- ixor。
- ireturn。

## 4.2 Float

表示 JVM float 验证值。

主要适用：

- fload。
- fstore。
- fadd。
- fsub。
- fmul。
- fdiv。
- frem。
- freturn。

## 4.3 Long

表示 JVM long 验证值。

特点：

- Category 2。
- 占用两个 Slot。
- 在 Operand Stack 中作为一个 Value。
- 在 Local Variables 中占用两个连续 Slot。

## 4.4 Double

表示 JVM double 验证值。

特点：

- Category 2。
- 占用两个 Slot。
- 在 Operand Stack 中作为一个 Value。
- 在 Local Variables 中占用两个连续 Slot。

## 4.5 Primitive 分类表

| 类型 | Category | Slot 宽度 |
|---|---:|---:|
| Integer | 1 | 1 |
| Float | 1 | 1 |
| Long | 2 | 2 |
| Double | 2 | 2 |

## 4.6 禁止事项

不得在 Verification Type 层将 Integer 细分为 Boolean、Byte、Char、Short、Int。

这些信息如需恢复，应由 Descriptor、常量、指令上下文和源码恢复阶段共同判断。

---

# 5. Reference Verification Types

## 5.1 Object

Object 表示 JVM 引用类型。

```rust
pub struct ObjectType {
    pub class_type: ReferenceClassType,
}
```

## 5.2 ReferenceClassType

```rust
pub enum ReferenceClassType {
    Class(ClassName),
    Array(ArrayType),
}
```

其中：

- Class 表示普通类或接口。
- Array 表示数组类型。

## 5.3 ClassName

内部类名必须使用 JVM 内部名称格式。

例如：

```text
java/lang/String
com/example/OrderService
com/example/model/Order
```

不得直接使用 Java 源码形式：

```text
java.lang.String
```

## 5.4 ArrayType

```rust
pub struct ArrayType {
    pub component_type: ArrayComponentType,
    pub dimensions: u8,
}
```

组件类型：

```rust
pub enum ArrayComponentType {
    Primitive(PrimitiveArrayType),
    Object(ClassName),
    Nested(Box<ArrayType>),
}
```

实现中必须以合法 JVM Array Descriptor 为基础进行规范化。

数组维度和组件类型应遵守 JVM Class 文件格式限制。

## 5.5 Array 类型示例

| Descriptor | Verification Type |
|---|---|
| [I | Object(Array<int>) |
| [J | Object(Array<long>) |
| [Ljava/lang/String; | Object(Array<String>) |
| [[I | Object(Array<Array<int>>) |
| [[Ljava/lang/Object; | Object(Array<Array<Object>>) |

## 5.6 Null

Null 是独立验证类型。

```rust
VerificationType::Null
```

Null 可以赋值给合法引用类型变量。

Null 不属于 Object 的子类，也不是普通 Object 类型。

## 5.7 Reference Slot 宽度

Object 和 Null 均为 Category 1。

---

# 6. Uninitialized Verification Types

## 6.1 设计背景

JVM 对象创建过程分为分配和初始化两个阶段。

例如：

```text
new java/lang/StringBuilder
dup
invokespecial java/lang/StringBuilder/<init>()V
```

执行 new 后，对象尚未完成构造。

因此必须区别：

- 已初始化对象引用。
- 尚未初始化对象引用。

## 6.2 Uninitialized

```rust
pub struct UninitializedObject {
    pub allocation_site: InstructionOffset,
    pub allocated_type: ClassName,
}
```

其中：

| 字段 | 说明 |
|---|---|
| allocation_site | 对象分配指令位置 |
| allocated_type | new 指令指定的类 |

同一方法中，不同 new 指令产生的 Uninitialized 类型必须具有不同的身份。

不能仅根据 allocated_type 判断两个未初始化对象是否相同。

## 6.3 UninitializedThis

构造方法入口处的 this 具有特殊状态：

```rust
VerificationType::UninitializedThis
```

它不是普通 Object。

## 6.4 初始化转换

执行合法的 invokespecial 构造方法调用后，相关未初始化引用状态转换为初始化后的 Object 类型。

例如：

```text
Before:
Local[0] = UninitializedThis
Stack.top = UninitializedThis

After:
Local[0] = Object(CurrentClass)
Stack.top = Object(CurrentClass)
```

实际需要替换的引用范围应由调用语义和对象身份确定。

## 6.5 替换规则

```rust
pub struct InitializationTarget {
    pub allocation_site: Option<InstructionOffset>,
    pub is_uninitialized_this: bool,
}
```

```rust
pub fn initialize_reference(
    frame: &mut FrameState,
    target: &InitializationTarget,
    initialized_type: ObjectType,
) -> Result<(), VerificationError>;
```

约束：

1. 只能初始化合法的未初始化引用。
2. 必须匹配对象身份。
3. 必须更新局部变量中的相关引用。
4. 必须更新操作数栈中的相关引用。
5. 不得影响其他分配位置产生的未初始化对象。
6. 转换必须原子化。
7. 构造方法调用是否合法由指令语义和验证上下文共同决定。

## 6.6 使用限制

Uninitialized 和 UninitializedThis 不能被当作普通 Object 使用。

它们只能参与 JVM 规范允许的特定指令操作。

具体指令限制由 JRX-M2-002、JRX-M2-006 和 JRX-M2-009 协同定义。

---

# 7. Top Verification Type

## 7.1 定义

Top 表示验证状态中不可作为普通可用值读取的类型状态。

它主要用于 StackMapTable 和局部变量验证帧表达。

## 7.2 与 LocalVariableSlot 的关系

M2-004 已定义：

- Uninitialized。
- Value。
- SecondSlot。
- Unusable。

这些属于局部变量存储模型。

Verification Type 的 Top 属于类型体系。

两者不是同一个概念。

建议映射关系：

| Verification Type | LocalVariableSlot |
|---|---|
| Top | Unusable |
| Integer | Value(Integer) |
| Float | Value(Float) |
| Long | Value(Long) + SecondSlot |
| Double | Value(Double) + SecondSlot |
| Object | Value(Object) |
| Uninitialized | Value(Uninitialized) |
| UninitializedThis | Value(UninitializedThis) |

注意：

局部变量表初始的 Uninitialized 状态不等于 Verification Type::Top。

## 7.3 Operand Stack 限制

Top 不能作为普通 Operand Stack Value。

如果 StackMapTable 或验证输入出现不允许的 Top 栈项，应由验证层拒绝。

---

# 8. ReturnAddress 兼容性

## 8.1 定义

ReturnAddress 是旧版 JVM `jsr` / `ret` 子程序机制中的特殊验证类型。

它不是普通引用。

## 8.2 兼容策略

Class 文件可能包含旧版本字节码结构。

因此：

- M1 必须能够读取相关指令。
- M2 必须能够识别相关语义。
- 不得将 ReturnAddress 伪装成 Object。
- 不得将其当作普通 Integer。
- 对现代 Class 版本的非法使用必须进行版本校验。

## 8.3 模型

```rust
pub struct ReturnAddressType {
    pub return_offset: InstructionOffset,
}
```

ReturnAddress 的精确验证规则应以 JVMS 对 `jsr`、`jsr_w` 和 `ret` 的规定为依据。

## 8.4 不支持策略

如果某个版本或验证模式不支持 ReturnAddress 的完整分析：

- 应明确报告 Unsupported。
- 不得假定其类型安全。
- 不得继续执行依赖未知状态的验证操作。
- 不得误报为目标 Class 一定非法。

---

# 9. 类型宽度模型

## 9.1 TypeWidth

```rust
pub enum TypeWidth {
    Category1,
    Category2,
}
```

## 9.2 类型宽度映射

| Verification Type | Width |
|---|---|
| Integer | Category 1 |
| Float | Category 1 |
| Long | Category 2 |
| Double | Category 2 |
| Null | Category 1 |
| Object | Category 1 |
| Uninitialized | Category 1 |
| UninitializedThis | Category 1 |
| ReturnAddress | Category 1 |
| Top | 不作为普通值计算 |

## 9.3 API

```rust
pub fn width_of(
    value_type: &VerificationType,
) -> Option<TypeWidth>;
```

Top 返回 None。

---

# 10. 类型兼容规则

## 10.1 设计目标

类型兼容检查用于判断某个值能否用于指定的 JVM 操作。

不能简单使用 Rust enum 相等判断代替所有 JVM 类型兼容规则。

## 10.2 兼容类别

| 类型关系 | 规则 |
|---|---|
| Integer 与 Integer | 兼容 |
| Float 与 Float | 兼容 |
| Long 与 Long | 兼容 |
| Double 与 Double | 兼容 |
| Null 与 Object | 在允许的引用上下文中兼容 |
| Object 与 Object | 根据引用类型规则判断 |
| Uninitialized 与 Object | 不允许直接视为普通兼容 |
| UninitializedThis 与 Object | 不允许直接视为普通兼容 |
| Top 与普通值 | 不允许作为普通可读值 |

## 10.3 Primitive Compatibility

Primitive Verification Type 必须匹配对应类型。

例如：

```text
iload 需要 Integer
fload 需要 Float
lload 需要 Long
dload 需要 Double
```

## 10.4 Reference Compatibility

Reference 类型判断需要 Class Hierarchy 信息。

例如：

```text
String <: Object
Array <: Object
```

具体继承关系不能通过类名猜测。

## 10.5 Null Compatibility

Null 可以赋值给引用类型。

例如：

```text
Null -> Object(java/lang/String)
```

但是 Null 不兼容 Integer、Float、Long、Double。

## 10.6 Compatibility API

```rust
pub enum CompatibilityResult {
    Compatible,
    Incompatible,
    Unknown,
}
```

```rust
pub fn is_assignable(
    source: &VerificationType,
    target: &VerificationType,
    hierarchy: &dyn ClassHierarchy,
) -> CompatibilityResult;
```

Unknown 代表缺少足够信息，不得静默当作 Compatible。

---

# 11. Class Hierarchy 抽象

## 11.1 设计目标

Verification Type System 需要了解引用类型之间的继承关系。

但不能为了获取继承关系而：

- 加载目标 Class 到 JVM。
- 执行目标代码。
- 调用目标类初始化方法。
- 依赖本机安装的 JDK。

## 11.2 ClassHierarchy

```rust
pub trait ClassHierarchy {
    fn get_super_class(
        &self,
        class_name: &ClassName,
    ) -> Result<Option<ClassName>, HierarchyError>;

    fn get_interfaces(
        &self,
        class_name: &ClassName,
    ) -> Result<Vec<ClassName>, HierarchyError>;

    fn is_interface(
        &self,
        class_name: &ClassName,
    ) -> Result<bool, HierarchyError>;

    fn is_assignable_from(
        &self,
        target: &ClassName,
        source: &ClassName,
    ) -> Result<HierarchyRelation, HierarchyError>;
}
```

## 11.3 HierarchyRelation

```rust
pub enum HierarchyRelation {
    Yes,
    No,
    Unknown,
}
```

## 11.4 数据来源

ClassHierarchy 可使用：

1. 当前分析输入中的 Class。
2. 用户显式提供的依赖 JAR。
3. 用户提供的 Class 文件目录。
4. 已缓存的 Class 元数据。
5. 明确配置的 JDK API 元数据索引。

JDK 元数据索引是可选的离线数据资源，不是运行时 JDK 依赖。

## 11.5 Unknown 策略

当缺少类层次信息时：

- 返回 Unknown。
- 保留原始类型信息。
- 输出诊断。
- 避免错误地推断为 Object 或其他具体类型。

## 11.6 数组类型

数组类型需要遵循 JVM 数组类型规则。

至少支持：

- 数组向 Object 的引用关系。
- 数组向 Cloneable 的引用关系。
- 数组向 Serializable 的引用关系。
- 引用数组的组件类型兼容性。
- 基本类型数组的组件类型精确匹配。
- 多维数组的递归组件类型判断。

不能将所有数组简单视为相同类型。

---

# 12. 类型合并规则

## 12.1 Merge 概念

在控制流汇合点，不同路径的局部变量或操作数栈可能具有不同验证类型。

例如：

```text
Path A: Object(String)
Path B: Object(Integer)
```

需要得到能够表示两条路径共同状态的合并类型。

该操作服务于后续 CFG 和 Frame State 分析。

## 12.2 MergeResult

```rust
pub enum TypeMergeResult {
    Merged(VerificationType),
    Incompatible,
    Unknown,
}
```

## 12.3 Primitive Merge

| 左侧 | 右侧 | 结果 |
|---|---|---|
| Integer | Integer | Integer |
| Float | Float | Float |
| Long | Long | Long |
| Double | Double | Double |
| Integer | Float | Incompatible |
| Long | Double | Incompatible |

## 12.4 Reference Merge

两个引用类型的合并需要根据 Class Hierarchy 寻找合法共同类型。

例如：

```text
String + Integer
```

可能合并为：

```text
Object
```

但不能将此规则扩展为所有类都无条件合并到 Object。

接口、多重继承关系、数组协变关系和验证上下文都可能影响结果。

## 12.5 Null Merge

```text
Null + Object(String)
```

结果为：

```text
Object(String)
```

## 12.6 Uninitialized Merge

Uninitialized 类型必须按照对象分配身份处理。

例如：

```text
Uninitialized(new@10) + Uninitialized(new@10)
```

可以保留相同的未初始化身份。

但是：

```text
Uninitialized(new@10) + Uninitialized(new@20)
```

不能直接合并为普通 Object。

UninitializedThis 也必须单独处理。

具体非法合并场景由 JVM 验证规则决定。

## 12.7 Top Merge

Top 用于表示无法在当前合并位置作为有效值使用的局部变量状态。

对于 Operand Stack，不能直接套用局部变量 Top 合并规则。

Stack 和 Local Variables 的合并策略必须分别定义。

## 12.8 Merge API

```rust
pub fn merge_types(
    left: &VerificationType,
    right: &VerificationType,
    context: &TypeMergeContext,
) -> Result<TypeMergeResult, VerificationError>;
```

## 12.9 Merge Context

```rust
pub struct TypeMergeContext<'a> {
    pub hierarchy: &'a dyn ClassHierarchy,
    pub method_context: &'a MethodContext,
}
```

后续 M2-007 将统一定义 Frame State 与 Method Context。

---

# 13. Descriptor 到 Verification Type 的转换

## 13.1 转换目标

方法参数和字段 Descriptor 需要映射为 Verification Type。

## 13.2 转换示例

| Descriptor | Verification Type |
|---|---|
| Z | Integer |
| B | Integer |
| C | Integer |
| S | Integer |
| I | Integer |
| F | Float |
| J | Long |
| D | Double |
| Ljava/lang/String; | Object(String) |
| [I | Object(Array<int>) |
| [[Ljava/lang/String; | Object(Array<Array<String>>) |

## 13.3 API

```rust
pub fn from_field_descriptor(
    descriptor: &FieldDescriptor,
) -> Result<VerificationType, DescriptorError>;
```

方法 Descriptor 通过参数列表逐项转换。

返回类型 Void 不得转换为普通 Verification Type。

## 13.4 职责边界

Descriptor Parser 负责语法解析。

Verification Type Factory 负责类型映射。

不得将两者耦合成一个不可复用的解析模块。

---

# 14. Rust 模块设计

```text
verification_types/
├── mod.rs
├── types.rs
├── primitive.rs
├── reference.rs
├── array.rs
├── uninitialized.rs
├── return_address.rs
├── width.rs
├── compatibility.rs
├── merge.rs
├── hierarchy.rs
├── descriptor_mapping.rs
├── factory.rs
└── error.rs
```

具体 Crate 归属服从 JRX-TECH-002、JRX-TECH-003。

## 14.1 核心接口

```rust
pub trait VerificationTypeSystem {
    fn width_of(
        &self,
        value_type: &VerificationType,
    ) -> Option<TypeWidth>;

    fn is_assignable(
        &self,
        source: &VerificationType,
        target: &VerificationType,
    ) -> CompatibilityResult;

    fn merge(
        &self,
        left: &VerificationType,
        right: &VerificationType,
    ) -> Result<TypeMergeResult, VerificationError>;
}
```

具体实现必须持有明确的 ClassHierarchy 和分析上下文，不能依赖隐式全局状态。

---

# 15. 错误与诊断

## 15.1 VerificationError

```rust
pub enum VerificationError {
    IncompatibleTypes,
    InvalidReferenceType,
    InvalidArrayType,
    InvalidUninitializedType,
    InvalidInitializationTransition,
    InvalidReturnAddress,
    InvalidMerge,
    HierarchyUnavailable,
    UnsupportedType,
}
```

## 15.2 诊断信息

建议包含：

- Class 标识。
- Method 标识。
- Instruction Offset。
- 左侧验证类型。
- 右侧验证类型。
- 期望类型。
- 实际类型。
- Class Hierarchy 查询结果。
- 发生错误的验证阶段。

## 15.3 错误分类

必须区分：

| 状态 | 含义 |
|---|---|
| Invalid | 已有证据证明违反规范 |
| Unsupported | 当前实现不支持该语义 |
| Unknown | 信息不足，无法判定 |
| Internal Error | 工具内部实现异常 |

不能将 Unsupported 或 Unknown 自动转换为 Invalid。

---

# 16. 测试规范

## 16.1 Primitive 类型测试

- [ ] Integer。
- [ ] Float。
- [ ] Long。
- [ ] Double。
- [ ] Category 1/2。
- [ ] Descriptor 映射。
- [ ] Void 拒绝。

## 16.2 Reference 类型测试

- [ ] Class Reference。
- [ ] Interface Reference。
- [ ] Array Reference。
- [ ] Null。
- [ ] 数组维度。
- [ ] 基本类型数组。
- [ ] 引用类型数组。
- [ ] 多维数组。

## 16.3 Uninitialized 测试

- [ ] new 产生 Uninitialized。
- [ ] 不同分配位置具有不同身份。
- [ ] UninitializedThis。
- [ ] 合法构造方法初始化。
- [ ] 局部变量状态替换。
- [ ] 操作数栈状态替换。
- [ ] 非法初始化转换拒绝。

## 16.4 Compatibility 测试

- [ ] Primitive 精确匹配。
- [ ] Null 到 Reference。
- [ ] String 到 Object。
- [ ] 子类到父类。
- [ ] 接口实现关系。
- [ ] 数组到 Object。
- [ ] 数组到 Cloneable。
- [ ] 数组到 Serializable。
- [ ] 数组组件类型兼容。
- [ ] Hierarchy Unknown。

## 16.5 Merge 测试

- [ ] Primitive 相同类型。
- [ ] Primitive 不同类型。
- [ ] Null 与 Reference。
- [ ] 子类与父类。
- [ ] 不同类共同父类。
- [ ] 接口关系。
- [ ] 数组合并。
- [ ] Uninitialized 相同身份。
- [ ] Uninitialized 不同身份。
- [ ] Top 局部变量合并。
- [ ] Stack 与 Local 合并规则隔离。

---

# 17. 安全与性能约束

## 17.1 安全约束

- 不执行目标代码。
- 不加载目标类到 JVM。
- 不调用 Bootstrap Method。
- 不初始化目标类。
- 不执行类静态初始化器。
- 不信任不完整的 Class Hierarchy 数据。
- 不允许类型合并导致无依据的信息丢失。

## 17.2 性能约束

- Primitive 类型应使用轻量表示。
- ClassName 应考虑共享或驻留。
- Array 类型应避免不必要的重复解析。
- Class Hierarchy 查询应支持缓存。
- Merge 结果可缓存，但缓存键必须包含必要的上下文信息。
- 不得为了缓存引入无法控制的全局状态。

---

# 18. 与其他规范的关系

| 规范 | 集成关系 |
|---|---|
| M2-002 | Instruction Semantic Model 使用 Verification Type |
| M2-003 | Operand Stack 存储 Verification Type |
| M2-004 | Local Variable 存储 Verification Type |
| M2-006 | Stack Effect 使用 Verification Type |
| M2-007 | Frame State 使用统一类型体系 |
| M2-008 | StackMapTable 转换为 Verification Type |
| M2-009 | Semantic Validation 使用类型兼容和验证规则 |
| M3 | CFG、数据流和类型合并消费统一类型模型 |

---

# 19. 架构决策记录

| 编号 | 决策 |
|---|---|
| M2-ADR-051 | Verification Type 与 Java 源码类型分离 |
| M2-ADR-052 | boolean、byte、char、short、int 映射为 Integer |
| M2-ADR-053 | Long/Double 使用 Category 2 |
| M2-ADR-054 | Null 是独立 Verification Type |
| M2-ADR-055 | Object Type 区分 Class 和 Array |
| M2-ADR-056 | Uninitialized 使用分配位置标识身份 |
| M2-ADR-057 | UninitializedThis 独立表示 |
| M2-ADR-058 | Top 与 LocalVariableSlot 的 Unusable 分层表示 |
| M2-ADR-059 | ReturnAddress 作为历史字节码兼容类型处理 |
| M2-ADR-060 | Class Hierarchy 采用静态元数据抽象 |
| M2-ADR-061 | 类型兼容结果支持 Compatible、Incompatible、Unknown |
| M2-ADR-062 | 类型合并与类型兼容分离 |
| M2-ADR-063 | Stack 与 Local Variables 的 Top 处理规则分离 |
| M2-ADR-064 | Uninitialized 对象初始化必须按对象身份替换 |

---

# 20. 验收标准

## 20.1 类型体系

- [ ] Verification Type 分类完整。
- [ ] Primitive 类型定义完整。
- [ ] Reference 类型定义完整。
- [ ] Array 类型定义完整。
- [ ] Null 独立表示。
- [ ] Uninitialized 和 UninitializedThis 独立表示。
- [ ] Top 定义完整。
- [ ] ReturnAddress 兼容策略明确。

## 20.2 类型运算

- [ ] 类型宽度计算。
- [ ] 类型兼容性判断。
- [ ] 类型合并。
- [ ] Descriptor 映射。
- [ ] Class Hierarchy 查询。
- [ ] Unknown 状态处理。
- [ ] 未初始化对象替换。

## 20.3 集成

- [ ] Operand Stack 集成。
- [ ] Local Variables 集成。
- [ ] Frame State 集成接口明确。
- [ ] StackMapTable 集成接口明确。
- [ ] Semantic Validator 集成接口明确。
- [ ] 测试覆盖主要类型和边界场景。

---

# 21. 下一篇规范

**JRX-M2-006《Instruction Stack Effect 规范》**

重点定义：

1. 指令对 Operand Stack 的输入输出。
2. Stack Pop / Push 类型契约。
3. Category 1 / Category 2 约束。
4. 字段访问 Stack Effect。
5. 方法调用 Stack Effect。
6. InvokeDynamic Stack Effect。
7. 数组操作 Stack Effect。
8. 算术和类型转换 Stack Effect。
9. 分支与 Switch Stack Effect。
10. 返回和异常 Stack Effect。
11. 指令语义与 Stack Effect Registry 集成。
12. Rust API、测试与验收。

该规范将把 M2-002 的指令语义定义、M2-003 的操作数栈模型和 M2-005 的验证类型体系连接起来，为后续完整 Frame State 转换提供统一的 Stack Effect 契约。