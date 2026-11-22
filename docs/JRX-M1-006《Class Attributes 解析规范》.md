# JRX-M1-006《Class Attributes 解析规范》

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M1-006 |
| 文档名称 | Class Attributes 解析规范 |
| 所属阶段 | M1 — Java Class Foundation |
| 所属模块 | Core Engine / Class File Processing |
| 技术栈 | Rust |
| 前置规范 | JRX-M1-001 ～ JRX-M1-005 |
| 关联规范 | JRX-CORE-002、JRX-CORE-003、JRX-TECH-004、JRX-TECH-005 |
| 后续规范 | JRX-M1-007《Code 与字节码读取规范》 |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

Class 文件通过 Attribute 机制表达大量附加结构信息。

Attribute 可以出现在：

- Class 层。
- Field 层。
- Method 层。
- Code 层。

不同 Attribute 具有不同的二进制布局、版本约束和语义。

例如：

| Attribute | 主要用途 |
|---|---|
| ConstantValue | 字段常量值 |
| Code | 方法字节码 |
| StackMapTable | 验证类型状态信息 |
| Exceptions | 方法声明异常 |
| InnerClasses | 内部类信息 |
| EnclosingMethod | 局部类和匿名类信息 |
| Signature | 泛型签名 |
| SourceFile | 源文件名称 |
| LineNumberTable | 行号映射 |
| LocalVariableTable | 局部变量信息 |
| BootstrapMethods | 动态调用引导方法 |
| MethodParameters | 方法参数元数据 |
| RuntimeVisibleAnnotations | 运行时可见注解 |
| RuntimeInvisibleAnnotations | 运行时不可见注解 |
| Record | Record 组件信息 |
| PermittedSubclasses | 密封类许可子类 |

Attribute 是 Java 源码恢复的重要信息来源。

## 1.2 建设目标

本规范定义：

1. Attribute 通用二进制结构。
2. Attribute Owner 模型。
3. Attribute Name 识别机制。
4. Attribute 长度隔离机制。
5. 标准 Attribute 类型体系。
6. 未知 Attribute 保留策略。
7. 嵌套 Attribute 解析。
8. 版本兼容检查。
9. 跨 Attribute 引用校验。
10. Rust 数据模型和 Parser API。
11. 测试及验收规范。

## 1.3 核心原则

| 原则 | 说明 |
|---|---|
| Length Isolation | 每个 Attribute 必须严格受自身长度约束 |
| Owner Aware | Attribute 必须知道所属结构 |
| Version Aware | Attribute 解析必须考虑 Class 版本 |
| Unknown Preservation | 未知 Attribute 必须保留原始内容 |
| Typed Parsing | 已支持 Attribute 使用类型化模型 |
| Nested Support | 支持 Code 等结构中的嵌套 Attribute |
| Cross Reference | 跨 Attribute 引用采用后置校验 |
| Bounded Parsing | 长度、嵌套层级和分配受资源预算限制 |

---

# 2. Attribute 二进制结构

## 2.1 通用结构

所有 Attribute 均遵循统一外层结构：

```text
attribute_info {
    u2 attribute_name_index;
    u4 attribute_length;
    u1 info[attribute_length];
}
```

字段含义：

| 字段 | 类型 | 说明 |
|---|---|---|
| attribute_name_index | u2 | 指向 Utf8 Entry |
| attribute_length | u4 | Attribute 内容长度 |
| info | u1[] | Attribute 内容 |

## 2.2 Attribute Name

`attribute_name_index` 必须指向 Constant Pool 中的 `CONSTANT_Utf8_info`。

例如：

```text
Constant Pool:
#12 = Utf8 "SourceFile"
#13 = Utf8 "BootstrapMethods"
#14 = Utf8 "Signature"
```

Attribute Parser 应根据名称识别属性类型。

不能直接将 Constant Pool 索引作为属性类型标识。

## 2.3 Attribute Length

`attribute_length` 为 u4。

表示当前 Attribute 的 `info` 部分长度，不包含：

- `attribute_name_index` 的 2 字节。
- `attribute_length` 自身的 4 字节。

因此：

\[
AttributeTotalLength = 6 + attribute\_length
\]

必须通过 Checked Arithmetic 计算总长度。

禁止直接执行可能溢出的加法或无检查类型转换。

## 2.4 Attribute 长度隔离

每个 Attribute 必须在独立的二进制区域内解析。

例如：

```text
Parent Reader
    |
    +-- Attribute Header
    |
    +-- Attribute Info Region
            |
            +-- Attribute Parser
```

要求：

- Attribute Parser 只能读取当前 Attribute 的 `info` 区域。
- 不允许读取下一个 Attribute 的数据。
- 不允许越过父级结构的边界。
- 已知 Attribute 必须验证是否完整消费其区域。
- 未知 Attribute 可以直接保留原始区域。
- Parser 失败不得导致父 Reader 偏移失控。

---

# 3. Attribute Owner 模型

## 3.1 Owner 类型

建议：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttributeOwner {
    Class,
    Field,
    Method,
    Code,
}
```

## 3.2 Owner 约束

不同 Attribute 只允许出现在规范规定的位置。

例如：

| Attribute | Class | Field | Method | Code |
|---|---:|---:|---:|---:|
| ConstantValue | 否 | 是 | 否 | 否 |
| Code | 否 | 否 | 是 | 否 |
| StackMapTable | 否 | 否 | 否 | 是 |
| Exceptions | 否 | 否 | 是 | 否 |
| InnerClasses | 是 | 否 | 否 | 否 |
| EnclosingMethod | 是 | 否 | 否 | 否 |
| Synthetic | 是 | 是 | 是 | 否 |
| Deprecated | 是 | 是 | 是 | 否 |
| Signature | 是 | 是 | 是 | 否 |
| SourceFile | 是 | 否 | 否 | 否 |
| LineNumberTable | 否 | 否 | 否 | 是 |
| LocalVariableTable | 否 | 否 | 否 | 是 |
| LocalVariableTypeTable | 否 | 否 | 否 | 是 |
| BootstrapMethods | 是 | 否 | 否 | 否 |
| MethodParameters | 否 | 否 | 是 | 否 |
| RuntimeVisibleAnnotations | 是 | 是 | 是 | 否 |
| RuntimeInvisibleAnnotations | 是 | 是 | 是 | 否 |
| RuntimeVisibleParameterAnnotations | 否 | 否 | 是 | 否 |
| RuntimeInvisibleParameterAnnotations | 否 | 否 | 是 | 否 |
| AnnotationDefault | 否 | 否 | 是 | 否 |
| RuntimeVisibleTypeAnnotations | 是 | 是 | 是 | 是 |
| RuntimeInvisibleTypeAnnotations | 是 | 是 | 是 | 是 |
| Record | 是 | 否 | 否 | 否 |
| PermittedSubclasses | 是 | 否 | 否 | 否 |
| Module | 是 | 否 | 否 | 否 |
| ModulePackages | 是 | 否 | 否 | 否 |
| ModuleMainClass | 是 | 否 | 否 | 否 |

注：

1. 表格是主要标准属性的 Owner 速查表。
2. 正式实现必须根据 JVM Specification 的具体版本核对属性适用范围。
3. 不能将表格当作完整的版本约束表。
4. RuntimeVisibleTypeAnnotations 和 RuntimeInvisibleTypeAnnotations 的 Code 级规则需要按不同目标类型解析。

## 3.3 Owner 校验

Attribute Parser 必须检查：

- Attribute 是否允许出现在当前 Owner。
- 是否满足版本约束。
- 是否符合该 Owner 的结构要求。
- 是否存在重复属性限制。

---

# 4. Attribute 数据模型

## 4.1 通用模型

建议：

```rust
#[derive(Debug, Clone)]
pub struct AttributeInfo {
    pub name_index: CpIndex,
    pub name: String,
    pub length: u32,
    pub kind: AttributeKind,
    pub raw_info: RawAttributeData,
}
```

实际实现需要避免同时保存完整 `raw_info` 和全部已解析内容导致不必要的内存重复。

可以使用共享字节区间或借用输入数据的方式管理原始内容。

## 4.2 AttributeKind

建议：

```rust
#[derive(Debug, Clone)]
pub enum AttributeKind {
    Known(KnownAttribute),
    Unknown(UnknownAttribute),
}
```

## 4.3 KnownAttribute

```rust
#[derive(Debug, Clone)]
pub enum KnownAttribute {
    ConstantValue(ConstantValueAttribute),
    Code(CodeAttribute),
    StackMapTable(StackMapTableAttribute),
    Exceptions(ExceptionsAttribute),
    InnerClasses(InnerClassesAttribute),
    EnclosingMethod(EnclosingMethodAttribute),
    Synthetic,
    Deprecated,
    Signature(SignatureAttribute),
    SourceFile(SourceFileAttribute),
    LineNumberTable(LineNumberTableAttribute),
    LocalVariableTable(LocalVariableTableAttribute),
    LocalVariableTypeTable(LocalVariableTypeTableAttribute),
    BootstrapMethods(BootstrapMethodsAttribute),
    MethodParameters(MethodParametersAttribute),
    Annotations(AnnotationsAttribute),
    ParameterAnnotations(ParameterAnnotationsAttribute),
    AnnotationDefault(AnnotationDefaultAttribute),
    TypeAnnotations(TypeAnnotationsAttribute),
    Record(RecordAttribute),
    PermittedSubclasses(PermittedSubclassesAttribute),
    Module(ModuleAttribute),
    ModulePackages(ModulePackagesAttribute),
    ModuleMainClass(ModuleMainClassAttribute),
}
```

该枚举是 M1 目标类型体系，不意味着所有属性都必须在 M1 首次实现时完成深度语义解析。

## 4.4 UnknownAttribute

```rust
#[derive(Debug, Clone)]
pub struct UnknownAttribute {
    pub name: String,
    pub raw_info: RawAttributeData,
}
```

未知属性必须保留：

- 原始名称。
- 原始长度。
- 原始内容。
- 原始偏移。

未知属性不能被静默删除。

## 4.5 原始数据模型

建议：

```rust
#[derive(Debug, Clone)]
pub struct RawAttributeData {
    pub offset: ByteOffset,
    pub bytes: Vec<u8>,
}
```

如果输入缓冲区生命周期允许，优先使用借用切片或共享不可变字节存储。

对于无法安全保留借用关系的长期持久化场景，可以采用受预算控制的拥有型数据。

---

# 5. Attribute Parser 架构

## 5.1 总体结构

```mermaid
flowchart TD
    A[Attribute Count] --> B[Read Attribute Header]
    B --> C[Resolve Name Index]
    C --> D[Create Bounded Reader]
    D --> E{Known Attribute?}
    E -->|Yes| F[Dispatch Typed Parser]
    E -->|No| G[Preserve Raw Attribute]
    F --> H[Validate Consumption]
    G --> I[Build AttributeInfo]
    H --> I
    I --> J[Owner Validation]
    J --> K{More Attributes?}
    K -->|Yes| B
    K -->|No| L[Attribute Collection]
```

## 5.2 Parser 接口

建议：

```rust
pub struct AttributeParserService;

impl AttributeParserService {
    pub fn parse_attributes(
        reader: &mut BinaryReader<'_>,
        count: u16,
        context: &ClassParseContext,
        owner: AttributeOwner,
        constant_pool: &ConstantPool,
    ) -> Result<Vec<AttributeInfo>, AttributeParseError> {
        todo!()
    }
}
```

## 5.3 Attribute Registry

建议：

```rust
pub enum AttributeId {
    ConstantValue,
    Code,
    StackMapTable,
    Exceptions,
    InnerClasses,
    EnclosingMethod,
    Signature,
    SourceFile,
    LineNumberTable,
    LocalVariableTable,
    LocalVariableTypeTable,
    BootstrapMethods,
    MethodParameters,
    Record,
    PermittedSubclasses,
    Module,
    ModulePackages,
    ModuleMainClass,
}
```

Registry 负责：

- Attribute Name 到 AttributeId 的映射。
- Owner 约束。
- 版本约束。
- 是否允许重复。
- 对应 Parser 的分发。

不要将 Registry 设计成允许任意动态代码执行的插件系统。

## 5.4 Attribute Definition

建议：

```rust
pub struct AttributeDefinition {
    pub id: AttributeId,
    pub name: &'static str,
    pub allowed_owners: &'static [AttributeOwner],
}
```

版本约束与重复属性规则也应作为定义元数据集中维护。

---

# 6. 标准 Attribute 类型体系

## 6.1 ConstantValue

用途：描述字段的常量值。

结构：

```text
ConstantValue_attribute {
    u2 attribute_name_index;
    u4 attribute_length;
    u2 constantvalue_index;
}
```

约束：

- 只允许出现在 Field。
- Attribute Length 必须为 2。
- 引用目标必须是允许的常量类型。
- 必须结合字段描述符进行一致性验证。

建议模型：

```rust
pub struct ConstantValueAttribute {
    pub constantvalue_index: CpIndex,
}
```

## 6.2 Code

用途：保存方法的字节码和相关信息。

结构：

```text
Code_attribute {
    u2 attribute_name_index;
    u4 attribute_length;
    u2 max_stack;
    u2 max_locals;
    u4 code_length;
    u1 code[code_length];
    u2 exception_table_length;
    exception_table[exception_table_length];
    u2 attributes_count;
    attribute_info attributes[attributes_count];
}
```

本篇只定义 Attribute 入口与模型关联。

Code 的详细解析由 JRX-M1-007 负责。

## 6.3 Exceptions

用途：保存方法声明的异常类型。

结构：

```text
Exceptions_attribute {
    u2 number_of_exceptions;
    u2 exception_index_table[number_of_exceptions];
}
```

每个索引必须指向 Class Entry。

## 6.4 InnerClasses

用途：描述内部类、嵌套类和相关访问标志。

主要内容：

- inner_class_info_index。
- outer_class_info_index。
- inner_name_index。
- inner_class_access_flags。

索引 0 在特定字段中具有规范定义的特殊语义，不能一概视为错误。

## 6.5 EnclosingMethod

用途：描述局部类或匿名类的外围类及方法关系。

字段：

- class_index。
- method_index。

`method_index` 可以为 0，表示没有指定外围方法。

## 6.6 Synthetic

用途：标识编译器生成的结构。

其 `attribute_length` 必须为 0。

## 6.7 Deprecated

用途：标识已废弃的结构。

其 `attribute_length` 必须为 0。

## 6.8 Signature

用途：保留 Java 泛型签名信息。

字段：

```text
u2 signature_index;
```

Signature 与普通 JVM Descriptor 不同。

例如：

```text
Ljava/util/List<Ljava/lang/String;>;
```

本阶段保存签名字符串。

泛型签名语法解析可在后续语义恢复阶段扩展。

## 6.9 SourceFile

用途：保存原始源文件名称。

字段：

```text
u2 sourcefile_index;
```

只允许出现在 Class 层。

## 6.10 LineNumberTable

用途：描述字节码偏移与源码行号之间的对应关系。

结构：

```text
LineNumberTable_attribute {
    u2 line_number_table_length;
    {
        u2 start_pc;
        u2 line_number;
    } line_number_table[];
}
```

属于 Code Attribute 的嵌套属性。

## 6.11 LocalVariableTable

用途：描述局部变量信息。

包含：

- start_pc。
- length。
- name_index。
- descriptor_index。
- index。

属于 Code Attribute 的嵌套属性。

## 6.12 LocalVariableTypeTable

用途：提供局部变量的泛型签名信息。

与 LocalVariableTable 不同，它使用 Signature，而不是普通 Descriptor。

## 6.13 BootstrapMethods

用途：描述 Dynamic 和 InvokeDynamic 所引用的 Bootstrap Method。

结构：

```text
BootstrapMethods_attribute {
    u2 num_bootstrap_methods;
    bootstrap_methods[num_bootstrap_methods];
}
```

每个 Bootstrap Method 包含：

- bootstrap_method_ref。
- num_bootstrap_arguments。
- bootstrap_arguments[]。

必须校验 MethodHandle 类型和参数索引。

## 6.14 MethodParameters

用途：描述方法参数名称及访问标志。

结构：

```text
MethodParameters_attribute {
    u1 parameters_count;
    {
        u2 name_index;
        u2 access_flags;
    } parameters[];
}
```

`name_index` 可以为 0，表示参数名称不可用。

## 6.15 Annotation Attributes

包括：

- RuntimeVisibleAnnotations。
- RuntimeInvisibleAnnotations。
- RuntimeVisibleParameterAnnotations。
- RuntimeInvisibleParameterAnnotations。
- AnnotationDefault。

这些属性应共享 Annotation 结构解析组件。

建议定义：

```rust
pub struct Annotation {
    pub type_index: CpIndex,
    pub elements: Vec<ElementValuePair>,
}

pub struct ElementValuePair {
    pub element_name_index: CpIndex,
    pub value: ElementValue,
}
```

ElementValue 必须根据 JVM 规范定义的 tag 分支解析。

## 6.16 Type Annotation Attributes

包括：

- RuntimeVisibleTypeAnnotations。
- RuntimeInvisibleTypeAnnotations。

Type Annotation 包含：

- target_type。
- target_info。
- type_path。
- annotation。

其结构取决于目标类型。

Code 内部的类型注解必须与 Code 结构和字节码偏移关联。

## 6.17 Record

用途：描述 Record 组件。

结构包含：

- components_count。
- name_index。
- descriptor_index。
- attributes_count。
- attributes[]。

Record 组件内部具有自己的 Attribute 容器。

因此需要扩展 Attribute Owner：

```rust
pub enum AttributeOwner {
    Class,
    Field,
    Method,
    Code,
    RecordComponent,
}
```

Record 组件结构由本篇负责定义，后续实现应纳入 Class 主体模型。

## 6.18 PermittedSubclasses

用途：描述 Sealed Class 允许的直接子类。

包含：

- number_of_classes。
- classes[]。

每个索引必须指向 Class Entry。

## 6.19 Module 系列

包括：

- Module。
- ModulePackages。
- ModuleMainClass。

用于描述 Java Module 系统。

Module Attribute 包含：

- 模块名称。
- 模块标志。
- 版本信息。
- requires。
- exports。
- opens。
- uses。
- provides。

其内部引用需要进行类型和索引验证。

---

# 7. 未知 Attribute 处理

## 7.1 基本策略

未知 Attribute 不意味着整个 Class 文件不可解析。

只要其外层长度合法，解析器就可以安全跳过并保留其原始数据。

## 7.2 处理流程

```mermaid
flowchart TD
    A[Unknown Attribute Name] --> B[Read Attribute Length]
    B --> C[Create Bounded Region]
    C --> D[Preserve Raw Bytes]
    D --> E[Advance Parent Reader]
    E --> F[Continue Parsing]
```

## 7.3 保留要求

必须保留：

- Attribute 名称。
- Attribute Name Index。
- Attribute Length。
- 原始内容。
- 文件偏移。
- Owner 类型。

## 7.4 未知 Attribute 的限制

不得：

- 猜测未知 Attribute 的内部结构。
- 将未知 Attribute 转换为已知类型。
- 丢弃未知 Attribute。
- 将其原始内容错误地解释为 UTF-8。
- 因为未知 Attribute 而越过长度边界。

## 7.5 无损性

Classveil 应尽可能支持未知 Attribute 的无损保留。

需要区分：

- Parse Preservation：保留未知内容。
- Model Preservation：保留原始顺序及相关元数据。
- Binary Round-trip：重建与原始文件完全相同的字节序列。

前两项属于本阶段目标。

Binary Round-trip 需要进一步保证所有结构的原始编码和字节区间均被保留，不能仅凭未知 Attribute 原始内容保留就宣称实现完整无损重建。

---

# 8. 嵌套 Attribute

## 8.1 嵌套场景

主要嵌套结构包括：

```text
Class
 ├── Attributes
 ├── Fields
 │    └── Attributes
 └── Methods
      └── Attributes
           └── Code
                └── Attributes
```

Record 组件也拥有自己的 Attribute 容器。

## 8.2 嵌套深度

必须限制最大嵌套深度。

建议：

```rust
pub struct AttributeParseBudget {
    pub max_nesting_depth: u32,
    pub current_depth: u32,
    pub max_total_attributes: u64,
}
```

实际实现应复用 ParseBudget，避免创建互相矛盾的资源限制体系。

## 8.3 深度检查

每次进入嵌套 Attribute 容器时：

1. 检查当前深度。
2. 消耗深度预算。
3. 进入子 Reader。
4. 解析子属性。
5. 完成后恢复父级上下文。

不得允许攻击者通过深度嵌套触发无限递归。

## 8.4 Code Attribute

Code 的内部 Attribute 由 JRX-M1-007 深入处理。

M1-006 必须保证：

- 能识别 Code。
- 能建立 Code Attribute 的解析入口。
- 能正确建立嵌套 Attribute 容器。
- 能保留未知嵌套属性。

---

# 9. 跨 Attribute 引用校验

## 9.1 设计背景

部分 Attribute 之间存在依赖关系。

例如：

```mermaid
flowchart TD
    A[Constant Pool Dynamic] --> B[BootstrapMethods]
    C[Constant Pool InvokeDynamic] --> B
    D[Record Attribute] --> E[Record Components]
    F[Method Code] --> G[StackMapTable]
    F --> H[LineNumberTable]
    F --> I[LocalVariableTable]
```

这些关系无法在单个 Attribute 解析时全部完成校验。

## 9.2 BootstrapMethods

必须验证：

- Dynamic 的 bootstrap_method_attr_index 在范围内。
- InvokeDynamic 的 bootstrap_method_attr_index 在范围内。
- Bootstrap Method Reference 指向 MethodHandle。
- Bootstrap 参数引用类型合法。
- BootstrapMethods Attribute 满足 Owner 和版本规则。

## 9.3 Code 嵌套属性

必须验证：

- LineNumberTable 的 start_pc 合法。
- LocalVariableTable 的范围不超出 Code 长度。
- StackMapTable 的帧结构满足 Code 约束。
- Type Annotation 的目标偏移合法。

具体 Code 偏移验证由 M1-007 协作完成。

## 9.4 Attribute 重复规则

不同 Attribute 的重复规则不同。

例如：

- 某些结构属性在同一 Owner 下只能出现一次。
- 某些注解相关属性允许与对应的另一种可见性属性同时存在。
- 某些 Code 嵌套属性可能存在规范允许的多实例情形。

不能统一采用“所有 Attribute 名称不得重复”的规则。

Registry 应声明每种 Attribute 的重复策略。

建议：

```rust
pub enum AttributeMultiplicity {
    ExactlyOne,
    ZeroOrOne,
    ZeroOrMore,
}
```

实际规范中还需要对依赖 Owner 的规则进行单独定义。

---

# 10. 版本兼容策略

## 10.1 版本约束

每种标准 Attribute 都需要定义：

- 最低适用版本。
- 最高适用版本（如果规范存在）。
- Owner 限制。
- 结构变化。
- Preview 特殊规则。

## 10.2 主要版本参考

| Attribute | 引入版本参考 |
|---|---|
| Code | 初始 Class 文件格式 |
| ConstantValue | 初始 Class 文件格式 |
| Exceptions | 初始 Class 文件格式 |
| InnerClasses | Java 1.1 |
| EnclosingMethod | Java 5 |
| Signature | Java 5 |
| StackMapTable | Java 6 |
| BootstrapMethods | Java 7 |
| MethodParameters | Java 8 |
| RuntimeVisibleTypeAnnotations | Java 8 |
| RuntimeInvisibleTypeAnnotations | Java 8 |
| Module | Java 9 |
| ModulePackages | Java 9 |
| ModuleMainClass | Java 9 |
| NestHost | Java 11 |
| NestMembers | Java 11 |
| Record | Java 16 |
| PermittedSubclasses | Java 17 |

注：版本映射应在正式实现前逐项核对对应 JVM Specification。特别是历史属性的适用版本、特殊版本规则和后续规范修订，不能只依赖此速查表。

## 10.3 未知版本

对于未知 Major Version：

- 保留 Attribute 原始数据。
- 只执行能够确定安全的通用边界解析。
- 不推断未知版本的内部结构。
- 不宣称完整 Attribute 兼容。

---

# 11. Rust API 设计

## 11.1 Attribute Parser

```rust
pub struct AttributeParserService;

impl AttributeParserService {
    pub fn parse_one(
        reader: &mut BinaryReader<'_>,
        context: &ClassParseContext,
        owner: AttributeOwner,
        constant_pool: &ConstantPool,
    ) -> Result<AttributeInfo, AttributeParseError>;
}
```

## 11.2 Bounded Reader

建议 Attribute 解析采用独立子 Reader：

```rust
pub fn parse_attribute_region<'a>(
    reader: &mut BinaryReader<'a>,
    length: u32,
) -> Result<BinaryReader<'a>, BinaryReadError> {
    // 验证剩余长度。
    // 建立受限区域。
    // 安全推进父 Reader。
    todo!()
}
```

必须与 JRX-M1-002 的 Reader 设计保持一致。

## 11.3 Attribute Parser 分发

```rust
pub trait AttributePayloadParser {
    fn parse(
        &self,
        reader: &mut BinaryReader<'_>,
        context: &ClassParseContext,
        constant_pool: &ConstantPool,
        owner: AttributeOwner,
    ) -> Result<KnownAttribute, AttributeParseError>;
}
```

## 11.4 统一服务边界

Attribute Parser 属于 Core Engine。

不得：

- 访问 SQLite。
- 访问 GUI。
- 访问 CLI。
- 调用外部反编译器。
- 依赖 Application Services。

---

# 12. 错误与诊断

## 12.1 错误类型

```rust
pub enum AttributeParseError {
    InvalidNameIndex,
    InvalidNameType,
    InvalidLength,
    TruncatedAttribute,
    AttributeLengthMismatch,
    UnsupportedAttribute,
    InvalidOwner,
    InvalidVersion,
    InvalidAttributeStructure,
    DuplicateAttribute,
    NestingLimitExceeded,
    InvalidCrossReference,
}
```

## 12.2 错误编码建议

| 编码 | 说明 |
|---|---|
| CV-ENG-ATT-001 | Invalid Attribute Name Index |
| CV-ENG-ATT-002 | Invalid Attribute Name Type |
| CV-ENG-ATT-003 | Invalid Attribute Length |
| CV-ENG-ATT-004 | Truncated Attribute |
| CV-ENG-ATT-005 | Attribute Length Mismatch |
| CV-ENG-ATT-006 | Invalid Attribute Owner |
| CV-ENG-ATT-007 | Unsupported Attribute Version |
| CV-ENG-ATT-008 | Invalid Attribute Structure |
| CV-ENG-ATT-009 | Duplicate Attribute |
| CV-ENG-ATT-010 | Attribute Nesting Limit Exceeded |
| CV-ENG-ATT-011 | Invalid Attribute Cross Reference |

最终错误编码必须登记到统一错误体系。

## 12.3 诊断信息

诊断应包含：

- Attribute Name。
- Attribute Owner。
- Attribute Offset。
- Attribute Length。
- Constant Pool Name Index。
- Class File Version。
- 错误字段偏移。
- 关联结构索引。

---

# 13. 测试规范

## 13.1 通用测试

覆盖：

- 合法 Attribute。
- 空 Attribute。
- 未知 Attribute。
- 非法 Name Index。
- 非法 Name Entry 类型。
- 长度越界。
- 截断数据。
- 长度与实际内容不一致。
- Attribute Owner 不匹配。
- 重复属性。
- 非法版本组合。

## 13.2 标准 Attribute 测试

必须覆盖本规范定义的全部标准属性类型。

其中：

- 先保证二进制布局正确。
- 再保证 Constant Pool 引用正确。
- 最后保证 Owner 和版本规则正确。

## 13.3 未知 Attribute 测试

测试：

- 未知名称。
- 零长度内容。
- 大长度内容。
- 内容包含任意字节。
- 嵌套未知 Attribute。
- 多个未知 Attribute 连续出现。

验收要求：未知 Attribute 的保留内容必须与原始 `info` 字节完全一致。

## 13.4 边界测试

覆盖：

- `attribute_length = 0`。
- `attribute_length = u32::MAX`。
- 长度超出父 Reader 剩余区域。
- 长度计算溢出。
- Attribute 嵌套超过预算。
- 属性数量超过预算。
- Attribute 内容截断。

## 13.5 Fuzz 测试

重点覆盖：

- 随机 Attribute Name Index。
- 随机 Attribute Length。
- 随机 Owner。
- 随机嵌套结构。
- 随机 Constant Pool 引用。
- 随机 Attribute 数量。
- 版本与 Attribute 不匹配。

必须保证：

- 无 Panic。
- 无越界读取。
- 无无限递归。
- 无无预算分配。
- 父 Reader 偏移状态确定。
- 未知属性保留不会破坏后续解析。

---

# 14. 实施任务

| 任务 | 内容 | 交付物 |
|---|---|---|
| WF-M1-006-01 | Attribute Model | 通用属性模型 |
| WF-M1-006-02 | Attribute Owner | Owner 类型体系 |
| WF-M1-006-03 | Attribute Registry | 属性注册表 |
| WF-M1-006-04 | Bounded Reader | 属性长度隔离 |
| WF-M1-006-05 | Unknown Preservation | 未知属性保留 |
| WF-M1-006-06 | Standard Attributes | 标准属性解析器 |
| WF-M1-006-07 | Nested Attributes | 嵌套属性处理 |
| WF-M1-006-08 | Version Validation | 属性版本校验 |
| WF-M1-006-09 | Cross Reference Validation | 跨属性引用校验 |
| WF-M1-006-10 | Diagnostics | 诊断集成 |
| WF-M1-006-11 | Tests & Fuzz | 测试和 Fuzz |

---

# 15. 验收标准

## 15.1 功能验收

- [ ] 正确读取 Attribute Name Index。
- [ ] 正确读取 Attribute Length。
- [ ] 正确建立长度隔离区域。
- [ ] 正确解析标准 Attribute。
- [ ] 正确识别 Attribute Owner。
- [ ] 正确处理未知 Attribute。
- [ ] 正确处理嵌套 Attribute。
- [ ] 正确检查版本约束。
- [ ] 正确执行重复属性检查。
- [ ] 正确处理跨 Attribute 引用。

## 15.2 安全验收

- [ ] 不允许 Attribute Parser 越界读取。
- [ ] 长度计算采用 Checked Arithmetic。
- [ ] 未知 Attribute 不猜测内部布局。
- [ ] 嵌套深度受预算控制。
- [ ] Attribute 数量受预算控制。
- [ ] 不发生无控制的内存分配。
- [ ] 不允许解析失败后父 Reader 状态不确定。

## 15.3 集成验收

- [ ] 与 Constant Pool Parser 集成。
- [ ] 与 Class Structure Parser 集成。
- [ ] 与 Version Resolver 集成。
- [ ] 与 Code Parser 接口集成。
- [ ] 与统一 Diagnostic 集成。
- [ ] 与 Class Model 集成。

---

# 16. 架构决策总结

| 决策编号 | 决策内容 |
|---|---|
| M1-ADR-055 | Attribute 使用统一外层二进制结构 |
| M1-ADR-056 | Attribute Name 必须通过 Constant Pool 解析 |
| M1-ADR-057 | 每个 Attribute 使用长度隔离的子 Reader |
| M1-ADR-058 | Attribute Parser 必须感知 Owner |
| M1-ADR-059 | 标准 Attribute 使用类型化模型 |
| M1-ADR-060 | 未知 Attribute 必须保留原始数据 |
| M1-ADR-061 | Attribute Registry 统一维护名称、Owner 和版本规则 |
| M1-ADR-062 | Attribute 重复规则按类型定义 |
| M1-ADR-063 | 嵌套 Attribute 必须受到深度和数量预算限制 |
| M1-ADR-064 | 跨 Attribute 引用采用后置校验 |
| M1-ADR-065 | Code Attribute 的深度解析由 M1-007 负责 |
| M1-ADR-066 | Attribute 解析与 JVM 运行时语义严格分离 |

---

# 17. M1 进度

| 编号 | 规范 | 状态 |
|---|---|---|
| JRX-M1-001 | Java Class 文件处理总体架构规范 | 已生成 |
| JRX-M1-002 | Class 文件二进制读取规范 | 已生成 |
| JRX-M1-003 | Class 文件头与版本解析规范 | 已生成 |
| JRX-M1-004 | Constant Pool 解析规范 | 已生成 |
| JRX-M1-005 | Class 结构解析规范 | 已生成 |
| JRX-M1-006 | Class Attributes 解析规范 | 本篇完成 |
| JRX-M1-007 | Code 与字节码读取规范 | 待生成 |
| JRX-M1-008 | Class 文件校验与诊断规范 | 待生成 |
| JRX-M1-009 | Class Foundation 测试与验收规范 | 待生成 |

**下一篇：JRX-M1-007《Code 与字节码读取规范》。**

重点设计 Code Attribute、原始字节码读取、Instruction 边界、变长指令、Switch 指令、Wide 指令、Exception Table、字节码偏移和嵌套 Attribute 的统一模型。

本篇完成后，M1 将进入字节码读取这一关键环节，为 M2 的 JVM 语义分析奠定基础。