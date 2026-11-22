# JRX-M1-005《Class 结构解析规范》

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M1-005 |
| 文档名称 | Class 结构解析规范 |
| 所属阶段 | M1 — Java Class Foundation |
| 所属模块 | Core Engine / Class File Processing |
| 技术栈 | Rust |
| 前置规范 | JRX-M1-001 ～ JRX-M1-004 |
| 关联规范 | JRX-CORE-002、JRX-CORE-003、JRX-TECH-004、JRX-TECH-005 |
| 后续规范 | JRX-M1-006《Class Attributes 解析规范》 |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

Class 文件完成 Header 和 Constant Pool 解析后，接下来是 Class 主体结构。

Class 主体结构描述：

- 当前 Class 的身份。
- 当前 Class 的访问属性。
- 当前 Class 的父类。
- 当前 Class 实现的接口。
- 当前 Class 声明的字段。
- 当前 Class 声明的方法。
- 当前 Class 自身的 Attributes。

这些信息构成 Java 类型的基础结构，也是后续语义恢复和源码生成的重要依据。

## 1.2 建设目标

本规范定义：

1. Class 文件主体结构。
2. ClassFile 数据模型。
3. Access Flags 类型体系。
4. This Class 与 Super Class 解析。
5. Interfaces 列表解析。
6. FieldInfo 结构解析。
7. MethodInfo 结构解析。
8. 成员名称和描述符解析。
9. 成员 Attribute 关联。
10. Class 结构合法性校验。
11. Rust API 和测试规范。

## 1.3 核心设计原则

| 原则 | 说明 |
|---|---|
| Structure First | 先完成结构解析，再执行语义分析 |
| Index Preserving | 保留原始 Constant Pool 索引 |
| Raw Flag Preserving | 保留原始访问标志位 |
| Version Aware | 访问标志与结构规则受版本约束 |
| Attribute Decoupled | Attribute 解析与主体结构解析解耦 |
| Ordered Preservation | 保留字段、方法和接口的原始顺序 |
| Explicit Validation | 结构校验独立于二进制读取 |
| No Runtime Linking | 不执行 JVM 类加载和链接 |

---

# 2. Class 文件主体结构

## 2.1 二进制结构

Class 文件在 Constant Pool 之后包含：

```text
ClassFile {
    u2 access_flags;
    u2 this_class;
    u2 super_class;

    u2 interfaces_count;
    u2 interfaces[interfaces_count];

    u2 fields_count;
    field_info fields[fields_count];

    u2 methods_count;
    method_info methods[methods_count];

    u2 attributes_count;
    attribute_info attributes[attributes_count];
}
```

完整结构：

```mermaid
flowchart TD
    A[Class File Header] --> B[Constant Pool]
    B --> C[Access Flags]
    C --> D[This Class]
    D --> E[Super Class]
    E --> F[Interfaces]
    F --> G[Fields]
    G --> H[Methods]
    H --> I[Class Attributes]
```

## 2.2 结构解析顺序

必须严格遵循文件格式顺序：

1. Access Flags。
2. This Class。
3. Super Class。
4. Interfaces Count。
5. Interfaces。
6. Fields Count。
7. Fields。
8. Methods Count。
9. Methods。
10. Attributes Count。
11. Class Attributes。

不得因为字段、方法或属性之间存在引用关系而改变二进制读取顺序。

## 2.3 结构边界

本规范负责解析字段、方法及 Class 主体结构中的 Attribute 容器边界。

Attribute 的具体内容由 JRX-M1-006 负责。

因此：

- 本规范读取 `attributes_count`。
- 本规范读取每个 Attribute 的名称索引和长度。
- 本规范调用 Attribute Parser。
- 本规范不重复实现 Attribute 的具体格式解析。

---

# 3. ClassFile 数据模型

## 3.1 核心模型

建议：

```rust
#[derive(Debug, Clone)]
pub struct ClassFile {
    pub header: ClassFileHeader,
    pub constant_pool: ConstantPool,

    pub access_flags: ClassAccessFlags,

    pub this_class: CpIndex,
    pub super_class: Option<CpIndex>,

    pub interfaces: Vec<CpIndex>,
    pub fields: Vec<FieldInfo>,
    pub methods: Vec<MethodInfo>,

    pub attributes: Vec<AttributeInfo>,
}
```

说明：

- `this_class` 保留原始索引。
- `super_class` 使用 Option 表达索引 0 的特殊语义。
- `interfaces` 保留原始顺序。
- `fields` 和 `methods` 保留原始声明顺序。
- `attributes` 保留原始文件顺序。

## 3.2 身份信息

ClassFile 应提供只读访问方法：

```rust
impl ClassFile {
    pub fn this_class_name(&self) -> Option<&str>;

    pub fn super_class_name(&self) -> Option<&str>;

    pub fn interface_names(&self) -> Vec<Option<&str>>;
}
```

这些方法应基于 Constant Pool 解析结果，不应重复执行二进制读取。

## 3.3 原始信息与解析信息分离

建议将原始结构信息和派生语义信息区分。

例如：

```rust
pub struct ResolvedClassIdentity {
    pub internal_name: String,
    pub package_name: Option<String>,
    pub simple_name: String,
}
```

`ResolvedClassIdentity` 属于派生信息。

它不应替代 ClassFile 中的原始索引。

---

# 4. Access Flags

## 4.1 基本定义

Access Flags 是一个 `u2` 位掩码。

不同结构具有不同的标志语义：

- Class Access Flags。
- Field Access Flags。
- Method Access Flags。

不能使用单一枚举解释全部 Access Flags。

## 4.2 Class Access Flags

| 标志 | 值 | 说明 |
|---|---:|---|
| ACC_PUBLIC | 0x0001 | Public |
| ACC_FINAL | 0x0010 | Final |
| ACC_SUPER | 0x0020 | 历史名称 ACC_SUPER |
| ACC_INTERFACE | 0x0200 | Interface |
| ACC_ABSTRACT | 0x0400 | Abstract |
| ACC_SYNTHETIC | 0x1000 | Synthetic |
| ACC_ANNOTATION | 0x2000 | Annotation |
| ACC_ENUM | 0x4000 | Enum |
| ACC_MODULE | 0x8000 | Module |

不同版本可能存在额外约束或特殊语义，必须结合版本规则进行校验。

## 4.3 Field Access Flags

| 标志 | 值 | 说明 |
|---|---:|---|
| ACC_PUBLIC | 0x0001 | Public |
| ACC_PRIVATE | 0x0002 | Private |
| ACC_PROTECTED | 0x0004 | Protected |
| ACC_STATIC | 0x0008 | Static |
| ACC_FINAL | 0x0010 | Final |
| ACC_VOLATILE | 0x0040 | Volatile |
| ACC_TRANSIENT | 0x0080 | Transient |
| ACC_SYNTHETIC | 0x1000 | Synthetic |
| ACC_ENUM | 0x4000 | Enum Constant |

## 4.4 Method Access Flags

| 标志 | 值 | 说明 |
|---|---:|---|
| ACC_PUBLIC | 0x0001 | Public |
| ACC_PRIVATE | 0x0002 | Private |
| ACC_PROTECTED | 0x0004 | Protected |
| ACC_STATIC | 0x0008 | Static |
| ACC_FINAL | 0x0010 | Final |
| ACC_SYNCHRONIZED | 0x0020 | Synchronized |
| ACC_BRIDGE | 0x0040 | Bridge |
| ACC_VARARGS | 0x0080 | Varargs |
| ACC_NATIVE | 0x0100 | Native |
| ACC_ABSTRACT | 0x0400 | Abstract |
| ACC_STRICT | 0x0800 | Strict |
| ACC_SYNTHETIC | 0x1000 | Synthetic |

ACC_STRICT 的适用范围与 Class 文件版本有关，不能将其当作所有版本中的普通有效标志。

## 4.5 Rust Flag 模型

建议：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassAccessFlags(pub u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldAccessFlags(pub u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MethodAccessFlags(pub u16);
```

使用不同类型防止将 Field 标志错误应用于 Method。

建议提供：

```rust
impl ClassAccessFlags {
    pub fn contains(&self, flag: u16) -> bool {
        self.0 & flag == flag
    }
}
```

Field 和 Method Flags 使用相同形式的访问接口，但各自维护合法标志集合。

## 4.6 未知标志位

解析器必须保留原始 `u16`。

对于未知或不适用于当前版本的标志位：

- 不允许直接丢弃。
- 必须产生适当诊断。
- 不允许仅凭未知位就随意改变二进制结构读取方式。

未知标志位与非法标志组合需要区别处理。

---

# 5. This Class 与 Super Class

## 5.1 This Class

`this_class` 必须指向一个 `CONSTANT_Class_info`。

该 Entry 的 `name_index` 必须指向 `CONSTANT_Utf8_info`。

```text
this_class
    |
    v
CONSTANT_Class
    |
    v
CONSTANT_Utf8
```

必须验证完整引用链。

## 5.2 Super Class

`super_class` 表示当前 Class 的直接父类。

规则：

- 普通 Class 通常具有有效父类。
- `java.lang.Object` 的 `super_class` 为 0。
- Interface 的 `super_class` 为 `java.lang.Object`。
- Module Class 的特殊结构必须遵守模块 Class 文件规则。

因此：

```rust
pub super_class: Option<CpIndex>
```

是对原始字段的语义表达。

但如果需要完全无损保存，建议同时保留原始值：

```rust
pub struct SuperClassReference {
    pub raw_index: u16,
}
```

通过方法将索引 0 转换为无父类语义。

## 5.3 内部类名

Class 名称使用 JVM 内部名称形式。

示例：

```text
java/lang/Object
java/util/List
com/example/OrderService
```

不能将 `/` 替换为 `.` 后再保存为原始类名。

二者用途不同：

- Internal Name：Class 文件结构标识。
- Binary Name：面向 Java 工具和展示层的名称。

---

# 6. Interfaces 解析

## 6.1 二进制结构

```text
u2 interfaces_count;
u2 interfaces[interfaces_count];
```

每个接口索引必须指向 `CONSTANT_Class_info`。

## 6.2 数据模型

```rust
pub struct InterfaceReference {
    pub index: CpIndex,
}
```

ClassFile：

```rust
pub interfaces: Vec<InterfaceReference>,
```

## 6.3 校验规则

- 每个索引必须有效。
- 每个索引必须指向 Class Entry。
- 不允许索引 0。
- 不允许引用 Unusable Slot。
- 保留原始声明顺序。
- 重复接口引用应产生结构诊断。

是否允许接口列表中的其他语义组合，应按照对应版本 JVM 规范处理。

---

# 7. FieldInfo 解析

## 7.1 二进制结构

```text
field_info {
    u2 access_flags;
    u2 name_index;
    u2 descriptor_index;
    u2 attributes_count;
    attribute_info attributes[attributes_count];
}
```

## 7.2 数据模型

```rust
#[derive(Debug, Clone)]
pub struct FieldInfo {
    pub access_flags: FieldAccessFlags,
    pub name_index: CpIndex,
    pub descriptor_index: CpIndex,
    pub attributes: Vec<AttributeInfo>,
}
```

## 7.3 字段名称

`name_index` 必须指向 Utf8 Entry。

字段名称需要满足 JVM 字段名称规则。

不能仅凭它是合法 Modified UTF-8 就认为字段名称合法。

## 7.4 字段描述符

`descriptor_index` 必须指向 Utf8 Entry。

字段描述符示例：

| Java 类型 | Descriptor |
|---|---|
| boolean | Z |
| byte | B |
| char | C |
| short | S |
| int | I |
| float | F |
| long | J |
| double | D |
| Object | Ljava/lang/String; |
| int[] | [I |
| String[][] | [[Ljava/lang/String; |

字段描述符必须符合 JVM FieldDescriptor 语法。

完整描述符解析器建议在 M2 JVM Semantic Foundation 中进一步统一实现。

M1 可以先完成基本格式验证与原始字符串保存。

## 7.5 字段顺序

字段必须按 Class 文件中的声明顺序保存。

不能使用 HashMap 作为唯一存储结构。

后续可构建辅助索引，但不得丢失原始顺序。

---

# 8. MethodInfo 解析

## 8.1 二进制结构

```text
method_info {
    u2 access_flags;
    u2 name_index;
    u2 descriptor_index;
    u2 attributes_count;
    attribute_info attributes[attributes_count];
}
```

## 8.2 数据模型

```rust
#[derive(Debug, Clone)]
pub struct MethodInfo {
    pub access_flags: MethodAccessFlags,
    pub name_index: CpIndex,
    pub descriptor_index: CpIndex,
    pub attributes: Vec<AttributeInfo>,
}
```

## 8.3 方法名称

常见特殊方法名称：

| 名称 | 语义 |
|---|---|
| `<init>` | 实例构造方法 |
| `<clinit>` | 类或接口初始化方法 |

其他普通方法名称必须满足 JVM 方法命名规则。

特殊名称必须根据对应版本和方法描述符约束验证。

## 8.4 方法描述符

方法描述符包含参数类型和返回类型。

示例：

```text
()V
(I)V
(Ljava/lang/String;)V
(II)I
([Ljava/lang/String;)V
```

结构：

```text
MethodDescriptor:
    (
      ParameterDescriptor*
    )
    ReturnDescriptor
```

建议在后续建立统一的 Descriptor AST：

```rust
pub struct MethodDescriptor {
    pub parameters: Vec<TypeDescriptor>,
    pub return_type: ReturnDescriptor,
}
```

本阶段不要求完整实现 JVM 类型语义，但应确保原始描述符不会丢失。

## 8.5 方法属性

常见方法属性包括：

- Code。
- Exceptions。
- MethodParameters。
- AnnotationDefault。
- RuntimeVisibleAnnotations。
- RuntimeInvisibleAnnotations。
- RuntimeVisibleParameterAnnotations。
- RuntimeInvisibleParameterAnnotations。
- RuntimeVisibleTypeAnnotations。
- RuntimeInvisibleTypeAnnotations。
- Signature。
- Synthetic。
- Deprecated。

具体解析规则属于 JRX-M1-006。

## 8.6 Abstract 与 Native 方法

Abstract 和 Native 方法不能按照普通具备 Code 属性的方法处理。

Code 属性的存在性约束必须在结构验证阶段检查。

---

# 9. Attribute 容器关联

## 9.1 三类 Attribute 容器

Class 文件中 Attribute 可以出现在：

1. Class 层。
2. Field 层。
3. Method 层。

此外，Code Attribute 内部还有自己的嵌套 Attribute 容器。

## 9.2 统一模型

建议：

```rust
pub struct AttributeContainer {
    pub attributes: Vec<AttributeInfo>,
}
```

ClassFile：

```rust
pub struct ClassFile {
    // ...
    pub attributes: Vec<AttributeInfo>,
}
```

FieldInfo 和 MethodInfo 同样持有各自的 Attribute 列表。

不建议为了形式统一而在每个模型中额外引入复杂的继承层次。

## 9.3 Attribute Parser 协作

建议通过接口协作：

```rust
pub trait AttributeParser {
    fn parse_attributes(
        &self,
        reader: &mut BinaryReader<'_>,
        context: &ClassParseContext,
        owner: AttributeOwner,
    ) -> Result<Vec<AttributeInfo>, AttributeParseError>;
}
```

`AttributeOwner` 至少区分：

```rust
pub enum AttributeOwner {
    Class,
    Field,
    Method,
    Code,
}
```

Code 的嵌套属性由 JRX-M1-006 与 JRX-M1-007 协作确定。

---

# 10. Class 主体解析器

## 10.1 Parser API

```rust
pub struct ClassStructureParser;

impl ClassStructureParser {
    pub fn parse(
        reader: &mut BinaryReader<'_>,
        context: &ClassParseContext,
        constant_pool: &ConstantPool,
        attribute_parser: &dyn AttributeParser,
    ) -> Result<ClassStructure, ClassStructureParseError> {
        todo!()
    }
}
```

建议将主体结构与完整 ClassFile 模型的组装分离。

## 10.2 解析流程

```mermaid
flowchart TD
    A[Class Header + Constant Pool] --> B[Read Access Flags]
    B --> C[Read This Class]
    C --> D[Read Super Class]
    D --> E[Read Interfaces]
    E --> F[Read Fields]
    F --> G[Read Methods]
    G --> H[Read Class Attributes]
    H --> I[Build Class Structure]
    I --> J[Validate Structure]
    J --> K[Class File Model]
```

## 10.3 数量和资源限制

所有数量字段都是 u2。

解析器必须：

- 在分配前检查数量。
- 使用 ParseBudget。
- 检查每个结构的最小字节需求。
- 避免根据不可信数量直接执行大规模分配。
- 对截断数据返回明确错误。

## 10.4 解析与验证分离

Parser 负责：

- 按文件顺序读取。
- 构建原始模型。
- 维护原始索引和顺序。

Validator 负责：

- 检查引用合法性。
- 检查访问标志。
- 检查成员约束。
- 检查 Class 结构一致性。

不得在 Parser 中混入大量复杂语义判断。

---

# 11. Class Structure Validator

## 11.1 校验范围

建议分为五个维度：

| 维度 | 检查内容 |
|---|---|
| Identity | This Class、Super Class |
| Inheritance | 父类引用规则 |
| Interfaces | 接口引用和结构 |
| Members | Field、Method 合法性 |
| Access Flags | 标志位和组合约束 |

## 11.2 Class 身份校验

必须检查：

- This Class 指向 Class Entry。
- This Class 名称指向 Utf8。
- Super Class 索引满足规范。
- This Class 名称满足内部名称规则。
- Super Class 不能形成直接自引用。

本地解析器无法仅通过单个 Class 文件判断完整继承链是否存在循环。

跨 Class 的继承关系检查属于后续项目级分析能力。

## 11.3 Access Flags 校验

必须检查：

- 不适用当前结构的标志位。
- 不允许的标志组合。
- 版本相关标志。
- Abstract 与 Final 的冲突。
- Interface 的特殊约束。
- Annotation 与 Interface 的关系。
- Field 和 Method 的特殊限制。

## 11.4 Field 校验

至少包括：

- 名称引用合法。
- 描述符引用合法。
- 字段描述符符合语法。
- 字段名称符合规则。
- Access Flags 合法。
- 不允许不合法的重复字段声明组合。
- 属性容器合法。

## 11.5 Method 校验

至少包括：

- 名称引用合法。
- 描述符引用合法。
- 方法描述符符合语法。
- 特殊方法名称规则。
- Access Flags 合法。
- Abstract、Native 与 Code 属性约束。
- 方法属性容器合法。
- 参数槽位和参数数量符合格式约束。

---

# 12. ClassFile 与解析状态

## 12.1 解析结果

建议：

```rust
pub struct ClassParseResult {
    pub class_file: ClassFile,
    pub diagnostics: Vec<ClassDiagnostic>,
    pub validation_status: ValidationStatus,
}
```

## 12.2 校验状态

```rust
pub enum ValidationStatus {
    Valid,
    ValidWithWarnings,
    Invalid,
    NotValidated,
}
```

不能将“成功读取全部字节”直接等同于“Class 文件合法”。

## 12.3 原始结构与派生索引

可在后续建立：

```rust
pub struct ClassMemberIndex {
    pub fields_by_name: HashMap<String, Vec<usize>>,
    pub methods_by_name: HashMap<String, Vec<usize>>,
}
```

但它只能是派生索引。

不能替代原始有序的 FieldInfo 和 MethodInfo 列表。

---

# 13. 错误与诊断

## 13.1 错误类型

```rust
pub enum ClassStructureParseError {
    TruncatedStructure,
    InvalidAccessFlags,
    InvalidThisClass,
    InvalidSuperClass,
    InvalidInterfaceReference,
    InvalidFieldStructure,
    InvalidMethodStructure,
    InvalidAttributeContainer,
    ResourceLimitExceeded,
}
```

## 13.2 错误编码建议

| 编码 | 说明 |
|---|---|
| CV-ENG-CLS-001 | Invalid Class Access Flags |
| CV-ENG-CLS-002 | Invalid This Class Reference |
| CV-ENG-CLS-003 | Invalid Super Class Reference |
| CV-ENG-CLS-004 | Invalid Interface Reference |
| CV-ENG-CLS-005 | Invalid Field Structure |
| CV-ENG-CLS-006 | Invalid Method Structure |
| CV-ENG-CLS-007 | Invalid Member Name |
| CV-ENG-CLS-008 | Invalid Descriptor |
| CV-ENG-CLS-009 | Invalid Access Flag Combination |
| CV-ENG-CLS-010 | Invalid Class Structure |
| CV-ENG-CLS-011 | Resource Limit Exceeded |

错误编码应最终登记到统一错误体系。

## 13.3 诊断定位

每个结构诊断应尽可能包含：

- Class 文件偏移。
- 所属结构类型。
- Field 或 Method 索引。
- Constant Pool 索引。
- 原始标志位。
- 目标版本。
- 诊断级别。

---

# 14. 测试规范

## 14.1 Class 主体结构测试

覆盖：

- 普通 Class。
- Abstract Class。
- Final Class。
- Interface。
- Annotation。
- Enum。
- Module Class。
- 无接口 Class。
- 多接口 Class。
- 无字段 Class。
- 多字段 Class。
- 无方法 Class。
- 多方法 Class。

## 14.2 Field 测试

覆盖：

- 各种基础类型字段。
- 对象字段。
- 数组字段。
- Static 字段。
- Final 字段。
- Volatile 字段。
- Transient 字段。
- Enum Constant。
- Synthetic 字段。
- 非法名称。
- 非法描述符。
- 非法 Access Flags。

## 14.3 Method 测试

覆盖：

- 普通实例方法。
- Static 方法。
- Abstract 方法。
- Native 方法。
- Constructor。
- Class Initializer。
- Bridge 方法。
- Varargs 方法。
- Synchronized 方法。
- 不同返回类型。
- 不同参数类型。
- 非法描述符。
- 非法特殊方法组合。

## 14.4 引用测试

覆盖：

- This Class 越界。
- Super Class 越界。
- Interface 越界。
- Field Name 错误类型。
- Method Name 错误类型。
- Descriptor 错误类型。
- 索引 0。
- Unusable Slot。

## 14.5 Fuzz 测试

对 Class Structure Parser 进行结构化 Fuzz：

- 随机 Access Flags。
- 随机成员数量。
- 随机 Constant Pool 索引。
- 随机 Attribute 数量。
- 截断成员结构。
- 错误描述符。
- 极端字段和方法数量。

要求：

- 不发生 Panic。
- 不发生越界读取。
- 不出现无限循环。
- 不发生无预算的大规模分配。
- 错误能够定位到具体结构。

---

# 15. 实施任务

| 任务 | 内容 | 交付物 |
|---|---|---|
| WF-M1-005-01 | ClassFile Model | Class 主体模型 |
| WF-M1-005-02 | Access Flags | 类型化访问标志 |
| WF-M1-005-03 | Class Identity | This/Super Class 解析 |
| WF-M1-005-04 | Interface Parser | 接口列表解析 |
| WF-M1-005-05 | Field Parser | 字段解析器 |
| WF-M1-005-06 | Method Parser | 方法解析器 |
| WF-M1-005-07 | Attribute Container | 属性容器集成 |
| WF-M1-005-08 | Structure Validator | 主体结构校验 |
| WF-M1-005-09 | Diagnostics | 诊断集成 |
| WF-M1-005-10 | Tests & Fuzz | 测试与 Fuzz |

---

# 16. 验收标准

## 16.1 功能验收

- [ ] 能够解析完整 Class 主体结构。
- [ ] 能够解析 This Class 和 Super Class。
- [ ] 能够解析 Interfaces。
- [ ] 能够解析 FieldInfo。
- [ ] 能够解析 MethodInfo。
- [ ] 能够保留原始 Access Flags。
- [ ] 能够保留成员原始顺序。
- [ ] 能够关联 Attribute 容器。
- [ ] 能够校验 Constant Pool 引用。
- [ ] 能够输出结构诊断。

## 16.2 安全验收

- [ ] 不可信数量字段受到资源预算限制。
- [ ] 非法索引不会导致 Panic。
- [ ] 不完整结构能够安全失败。
- [ ] 未知标志位不会被静默丢弃。
- [ ] 解析器不执行目标 Java 程序。
- [ ] 不通过 JVM 加载目标 Class。

## 16.3 集成验收

- [ ] 与 Header Parser 集成。
- [ ] 与 Constant Pool Parser 集成。
- [ ] 与 Attribute Parser 集成。
- [ ] 与 Class Model 集成。
- [ ] 与统一 Diagnostic 集成。
- [ ] 输出能够作为 M2 JVM Semantic Foundation 的输入。

---

# 17. 架构决策总结

| 决策编号 | 决策内容 |
|---|---|
| M1-ADR-045 | Class 主体按 JVM 规范顺序解析 |
| M1-ADR-046 | ClassFile 保留原始 Constant Pool 索引 |
| M1-ADR-047 | Class、Field、Method 使用独立 Access Flags 类型 |
| M1-ADR-048 | 原始 Access Flags 必须保留 |
| M1-ADR-049 | Field 和 Method 保留声明顺序 |
| M1-ADR-050 | Super Class 使用显式的无父类语义表达 |
| M1-ADR-051 | Class 主体解析与 Attribute 具体解析分离 |
| M1-ADR-052 | Class 主体解析与结构校验分离 |
| M1-ADR-053 | 名称和描述符保留原始 Constant Pool 引用 |
| M1-ADR-054 | 派生成员索引不得替代原始有序成员集合 |

---

# 18. M1 进度

| 编号 | 规范 | 状态 |
|---|---|---|
| JRX-M1-001 | Java Class 文件处理总体架构规范 | 已生成 |
| JRX-M1-002 | Class 文件二进制读取规范 | 已生成 |
| JRX-M1-003 | Class 文件头与版本解析规范 | 已生成 |
| JRX-M1-004 | Constant Pool 解析规范 | 已生成 |
| JRX-M1-005 | Class 结构解析规范 | 本篇完成 |
| JRX-M1-006 | Class Attributes 解析规范 | 待生成 |
| JRX-M1-007 | Code 与字节码读取规范 | 待生成 |
| JRX-M1-008 | Class 文件校验与诊断规范 | 待生成 |
| JRX-M1-009 | Class Foundation 测试与验收规范 | 待生成 |

**下一篇：JRX-M1-006《Class Attributes 解析规范》。**

重点设计 Attribute 通用容器、Attribute Name 识别、长度隔离、标准 Attribute 类型体系、未知 Attribute 保留、嵌套 Attribute 处理，以及 BootstrapMethods 等跨结构引用校验。