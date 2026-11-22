# JRX-M1-004《Constant Pool 解析规范》

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M1-004 |
| 文档名称 | Constant Pool 解析规范 |
| 所属阶段 | M1 — Java Class Foundation |
| 所属模块 | Core Engine / Class File Processing |
| 技术栈 | Rust |
| 前置规范 | JRX-M1-001、JRX-M1-002、JRX-M1-003 |
| 关联规范 | JRX-CORE-002、JRX-CORE-003、JRX-TECH-004、JRX-TECH-005 |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

Java Class 文件通过 Constant Pool 保存编译期常量和符号引用。

其内容包括：

- 数值常量。
- 字符串常量。
- 类与接口名称。
- 字段和方法名称。
- 字段与方法描述符。
- 方法句柄。
- 方法类型。
- 动态调用信息。
- 模块和包信息。

Constant Pool 是后续 Class 结构解析、JVM 语义分析和 Java 源码恢复的基础。

## 1.2 建设目标

本规范定义：

1. Constant Pool 二进制结构。
2. Constant Pool Entry 类型体系。
3. Constant Pool 索引模型。
4. 双槽常量处理。
5. Modified UTF-8 解码。
6. Entry 引用关系。
7. 版本兼容规则。
8. Constant Pool 完整性验证。
9. Rust 数据模型和解析 API。
10. 测试与验收标准。

## 1.3 设计原则

| 原则 | 说明 |
|---|---|
| Index Preserving | 保留原始索引 |
| Tag Driven | 根据 Tag 决定 Entry 结构 |
| Two-slot Aware | 正确处理双槽常量 |
| Version Aware | 根据 Class 版本限制 Entry 类型 |
| Reference Safe | 所有交叉引用必须校验 |
| Raw Data Preservation | 保留必要的原始数据 |
| No Premature Resolution | 解析阶段与语义解析阶段分离 |
| Bounded Parsing | 所有长度和分配受资源预算约束 |

---

# 2. Constant Pool 二进制结构

## 2.1 基本结构

Class 文件中的 Constant Pool 位于 Header 之后。

```text
ClassFile {
    u4 magic;
    u2 minor_version;
    u2 major_version;
    u2 constant_pool_count;
    cp_info constant_pool[constant_pool_count - 1];
    ...
}
```

`constant_pool_count` 表示 Constant Pool 的索引空间大小，而不是实际 Entry 数量。

## 2.2 索引规则

Constant Pool 索引从 1 开始。

索引 0 保留，不对应有效 Entry。

例如：

```text
constant_pool_count = 5

Index:
0  Reserved
1  Entry
2  Entry
3  Entry
4  Entry
```

合法索引范围：

\[
1 \le index < constant\_pool\_count
\]

索引 0 不允许作为普通 Constant Pool 引用。

## 2.3 双槽常量

`CONSTANT_Long_info` 和 `CONSTANT_Double_info` 占用两个索引位置。

例如：

```text
Index 0: Reserved
Index 1: CONSTANT_Utf8
Index 2: CONSTANT_Long
Index 3: ReservedByLong
Index 4: CONSTANT_Class
```

双槽 Entry 后面的索引位置不能被其他 Entry 使用。

重要约束：

- 双槽 Entry 的索引仍然是有效 Entry 索引。
- 双槽 Entry 的第二个槽位不是有效 Entry。
- 第二个槽位不能被引用。
- 不得将双槽 Entry 解释为两个独立 Entry。
- 双槽占用必须在解析过程中体现。

## 2.4 数据结构示意

```mermaid
flowchart TD
    A[Constant Pool Parser] --> B[Read constant_pool_count]
    B --> C[Initialize Index Space]
    C --> D[Read Entry Tag]
    D --> E[Resolve Entry Layout]
    E --> F{Long or Double?}
    F -->|Yes| G[Reserve Next Slot]
    F -->|No| H[Continue]
    G --> H
    H --> I{More Entries?}
    I -->|Yes| D
    I -->|No| J[Build Constant Pool]
    J --> K[Reference Validation]
```

---

# 3. Constant Pool Entry 类型体系

## 3.1 Tag 定义

Constant Pool Entry 通过一个 `u1 tag` 标识类型。

| Tag | 名称 | Java 版本要求 | 槽位 |
|---:|---|---|---:|
| 1 | CONSTANT_Utf8 | 所有支持版本 | 1 |
| 3 | CONSTANT_Integer | 所有支持版本 | 1 |
| 4 | CONSTANT_Float | 所有支持版本 | 1 |
| 5 | CONSTANT_Long | 所有支持版本 | 2 |
| 6 | CONSTANT_Double | 所有支持版本 | 2 |
| 7 | CONSTANT_Class | 所有支持版本 | 1 |
| 8 | CONSTANT_String | 所有支持版本 | 1 |
| 9 | CONSTANT_Fieldref | 所有支持版本 | 1 |
| 10 | CONSTANT_Methodref | 所有支持版本 | 1 |
| 11 | CONSTANT_InterfaceMethodref | 所有支持版本 | 1 |
| 12 | CONSTANT_NameAndType | 所有支持版本 | 1 |
| 15 | CONSTANT_MethodHandle | Java 7+ | 1 |
| 16 | CONSTANT_MethodType | Java 7+ | 1 |
| 17 | CONSTANT_Dynamic | Java 11+ | 1 |
| 18 | CONSTANT_InvokeDynamic | Java 7+ | 1 |
| 19 | CONSTANT_Module | Java 9+ | 1 |
| 20 | CONSTANT_Package | Java 9+ | 1 |

注：版本要求必须以 JVM Specification 对应版本的 Class 文件规则为准。实现时应以 Major Version 和规范规定的适用范围校验，不能只依赖表中的 Java 版本字符串。

## 3.2 Rust Entry 枚举

建议：

```rust
#[derive(Debug, Clone, PartialEq)]
pub enum ConstantPoolEntry {
    Utf8 {
        value: ModifiedUtf8,
    },

    Integer {
        value: i32,
    },

    Float {
        bits: u32,
    },

    Long {
        value: i64,
    },

    Double {
        bits: u64,
    },

    Class {
        name_index: CpIndex,
    },

    String {
        string_index: CpIndex,
    },

    Fieldref {
        class_index: CpIndex,
        name_and_type_index: CpIndex,
    },

    Methodref {
        class_index: CpIndex,
        name_and_type_index: CpIndex,
    },

    InterfaceMethodref {
        class_index: CpIndex,
        name_and_type_index: CpIndex,
    },

    NameAndType {
        name_index: CpIndex,
        descriptor_index: CpIndex,
    },

    MethodHandle {
        reference_kind: u8,
        reference_index: CpIndex,
    },

    MethodType {
        descriptor_index: CpIndex,
    },

    Dynamic {
        bootstrap_method_attr_index: u16,
        name_and_type_index: CpIndex,
    },

    InvokeDynamic {
        bootstrap_method_attr_index: u16,
        name_and_type_index: CpIndex,
    },

    Module {
        name_index: CpIndex,
    },

    Package {
        name_index: CpIndex,
    },
}
```

Float 和 Double 建议保留原始位模式，避免解析过程中发生 NaN 规范化或其他浮点值转换导致原始信息丢失。

## 3.3 未知 Tag

遇到未知 Tag：

- 不得猜测 Entry 长度。
- 不得跳过未知 Entry。
- 不得继续按照错误偏移解析后续 Entry。
- 必须产生明确的 Unsupported Constant Pool Tag 错误。

原因是未知 Tag 的二进制布局未知，无法安全确定下一个 Entry 的位置。

---

# 4. Constant Pool 索引模型

## 4.1 类型化索引

不建议在整个 Engine 中直接使用裸 `u16` 表示 Constant Pool 索引。

建议：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CpIndex(pub u16);
```

## 4.2 索引状态

建议：

```rust
#[derive(Debug, Clone, PartialEq)]
pub enum ConstantPoolSlot {
    ReservedZero,
    Entry(ConstantPoolEntry),
    Unusable,
}
```

其中：

- `ReservedZero`：索引 0。
- `Entry`：实际常量池 Entry。
- `Unusable`：双槽 Entry 占用的第二个槽位。

## 4.3 ConstantPool 模型

```rust
#[derive(Debug, Clone)]
pub struct ConstantPool {
    slots: Vec<ConstantPoolSlot>,
}
```

要求：

- `slots[0]` 必须为 `ReservedZero`。
- `slots.len()` 必须等于 `constant_pool_count`。
- 每个有效 Entry 必须保留原始索引。
- 双槽 Entry 后的第二个位置必须为 `Unusable`。

建议对外提供只读访问接口，不直接暴露内部 Vec 的可变引用。

## 4.4 安全访问

```rust
impl ConstantPool {
    pub fn get(
        &self,
        index: CpIndex,
    ) -> Option<&ConstantPoolEntry> {
        // 检查索引范围及槽位类型。
        todo!()
    }
}
```

不得让调用者直接通过 `slots[index]` 绕过边界和槽位状态检查。

## 4.5 索引错误分类

| 错误 | 说明 |
|---|---|
| ZeroIndex | 使用索引 0 |
| OutOfRange | 超出 Constant Pool 范围 |
| UnusableSlot | 引用了双槽常量的第二个槽位 |
| WrongEntryType | 引用的 Entry 类型不符合要求 |

---

# 5. Modified UTF-8

## 5.1 设计背景

`CONSTANT_Utf8_info` 使用 Modified UTF-8 编码，而不是普通 UTF-8。

不能直接使用：

```rust
String::from_utf8(bytes)
```

作为唯一解码方案。

## 5.2 结构

```text
CONSTANT_Utf8_info {
    u1 tag;
    u2 length;
    u1 bytes[length];
}
```

其中：

- `tag = 1`。
- `length` 为编码数据的字节数。
- `bytes` 为 Modified UTF-8 编码内容。

## 5.3 编码特征

Modified UTF-8 的重要差异：

1. U+0000 使用双字节形式 `C0 80` 编码。
2. U+0001 至 U+007F 使用单字节形式。
3. 其他 BMP 字符采用相应的多字节形式。
4. UTF-16 代理项分别编码为三个字节。
5. 补充平面字符通过 UTF-16 代理项对表示，因此通常需要六个字节。

## 5.4 数据模型

建议：

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModifiedUtf8 {
    raw: Vec<u8>,
    decoded: Option<String>,
}
```

实现应明确区分：

- 原始 Modified UTF-8 字节。
- 解码后的 Unicode 字符串。
- 解码错误。

## 5.5 解码策略

建议提供独立解码器：

```rust
pub struct ModifiedUtf8Decoder;

impl ModifiedUtf8Decoder {
    pub fn decode(
        input: &[u8],
    ) -> Result<String, ModifiedUtf8Error> {
        todo!()
    }
}
```

要求：

- 验证编码序列完整性。
- 验证 continuation byte。
- 验证非法编码形式。
- 正确处理 U+0000。
- 正确处理 UTF-16 代理项对。
- 不允许静默替换非法字节。
- 保留原始字节用于诊断和必要的无损处理。

注意：Modified UTF-8 的解码规则必须严格依据 JVM Specification 实现，不应直接照搬普通 UTF-8 的合法性规则。

## 5.6 长度限制

`length` 为 u2。

因此单个 Utf8 Entry 的编码长度最大为：

\[
2^{16}-1 = 65535
\]

读取时仍需通过 BinaryReader 和 ParseBudget 执行边界与资源限制检查。

## 5.7 字符串解码时机

建议分为两个阶段：

**阶段一：二进制读取**

- 读取原始字节。
- 验证长度和输入边界。
- 保存原始数据。

**阶段二：文本解码**

- 执行 Modified UTF-8 解码。
- 生成文本表示。
- 记录解码诊断。

对于必须参与结构引用解析的 UTF-8 内容，应在引用解析前完成解码或确保有可靠的惰性解码访问机制。

---

# 6. Constant Pool Entry 二进制解析

## 6.1 解析流程

```mermaid
flowchart TD
    A[Read constant_pool_count] --> B[Validate Count]
    B --> C[Initialize Slot Vector]
    C --> D[Read Tag]
    D --> E[Dispatch Entry Parser]
    E --> F[Read Entry Payload]
    F --> G{Two-slot Entry?}
    G -->|Yes| H[Reserve Next Slot]
    G -->|No| I[Store Entry]
    H --> I
    I --> J{More Entries?}
    J -->|Yes| D
    J -->|No| K[Build ConstantPool]
    K --> L[Validate References]
```

## 6.2 解析器接口

```rust
pub struct ConstantPoolParser;

impl ConstantPoolParser {
    pub fn parse(
        reader: &mut BinaryReader<'_>,
        context: &ClassParseContext,
    ) -> Result<ConstantPool, ConstantPoolParseError> {
        todo!()
    }
}
```

## 6.3 Tag Dispatch

建议采用明确的 Tag Dispatch：

```rust
fn parse_entry(
    reader: &mut BinaryReader<'_>,
    tag: u8,
    context: &ClassParseContext,
) -> Result<ConstantPoolEntry, ConstantPoolParseError> {
    match tag {
        1 => parse_utf8(reader),
        3 => parse_integer(reader),
        4 => parse_float(reader),
        5 => parse_long(reader),
        6 => parse_double(reader),
        7 => parse_class(reader),
        8 => parse_string(reader),
        9 => parse_fieldref(reader),
        10 => parse_methodref(reader),
        11 => parse_interface_methodref(reader),
        12 => parse_name_and_type(reader),
        15 => parse_method_handle(reader, context),
        16 => parse_method_type(reader, context),
        17 => parse_dynamic(reader, context),
        18 => parse_invoke_dynamic(reader, context),
        19 => parse_module(reader, context),
        20 => parse_package(reader, context),
        _ => Err(ConstantPoolParseError::UnknownTag(tag)),
    }
}
```

上述代码为设计示意，正式实现必须在每个 Tag 分支中验证版本适用性。

## 6.4 双槽解析算法

建议：

```rust
while next_index < constant_pool_count {
    let entry = parse_entry(reader, context)?;

    let index = next_index;

    if entry.is_two_slot() {
        if next_index + 1 >= constant_pool_count {
            return Err(ConstantPoolParseError::InvalidTwoSlotEntry);
        }

        slots[index] = ConstantPoolSlot::Entry(entry);
        slots[index + 1] = ConstantPoolSlot::Unusable;

        next_index += 2;
    } else {
        slots[index] = ConstantPoolSlot::Entry(entry);
        next_index += 1;
    }
}
```

正式实现应使用经过检查的索引运算，避免整数溢出。

## 6.5 Count 合法性

`constant_pool_count` 为 u2。

- 0 非法。
- 1 表示没有有效 Entry。
- 最大值为 65535。
- 双槽 Entry 必须完整落在索引空间内。

不得将 `constant_pool_count` 直接当作有效 Entry 数量。

---

# 7. 交叉引用解析

## 7.1 引用关系

Constant Pool 内部存在多层引用关系。

例如：

```mermaid
flowchart TD
    A[Methodref] --> B[Class]
    A --> C[NameAndType]
    B --> D[Utf8: Class Name]
    C --> E[Utf8: Member Name]
    C --> F[Utf8: Descriptor]
```

## 7.2 引用校验原则

必须验证：

- 引用索引不为 0。
- 引用索引处于合法范围。
- 引用索引不能指向 Unusable Slot。
- 引用的 Entry 类型必须符合规范。
- 版本相关引用必须满足目标版本要求。

## 7.3 引用类型约束

| Entry | 引用目标 | 要求 |
|---|---|---|
| Class | Utf8 | name_index |
| String | Utf8 | string_index |
| Fieldref | Class、NameAndType | 两个引用均合法 |
| Methodref | Class、NameAndType | 两个引用均合法 |
| InterfaceMethodref | Class、NameAndType | 两个引用均合法 |
| NameAndType | Utf8、Utf8 | 名称和描述符 |
| MethodType | Utf8 | 方法描述符 |
| Module | Utf8 | 模块名称 |
| Package | Utf8 | 包名称 |
| MethodHandle | 多种成员引用 | 受 reference_kind 约束 |
| Dynamic | NameAndType | 动态常量描述 |
| InvokeDynamic | NameAndType | 动态调用描述 |

## 7.4 MethodHandle 验证

`reference_kind` 合法范围为 1 至 9。

| Kind | 名称 | 引用类型 |
|---:|---|---|
| 1 | REF_getField | Fieldref |
| 2 | REF_getStatic | Fieldref |
| 3 | REF_putField | Fieldref |
| 4 | REF_putStatic | Fieldref |
| 5 | REF_invokeVirtual | Methodref |
| 6 | REF_invokeStatic | Methodref，特定版本规则允许 InterfaceMethodref |
| 7 | REF_invokeSpecial | Methodref，特定版本规则允许 InterfaceMethodref |
| 8 | REF_newInvokeSpecial | Methodref |
| 9 | REF_invokeInterface | InterfaceMethodref |

必须根据对应 Class 文件版本应用完整的 MethodHandle 引用类型规则。

不能只检查 reference_kind 是否位于 1 至 9。

## 7.5 Dynamic 与 InvokeDynamic

两者都包含：

- bootstrap_method_attr_index。
- name_and_type_index。

其中：

- bootstrap_method_attr_index 指向 BootstrapMethods Attribute 中的引导方法表项。
- name_and_type_index 指向 NameAndType Entry。

重要约束：

Bootstrap Method 的实际存在性与索引合法性，必须在 BootstrapMethods Attribute 已经解析后进行跨结构校验。

因此 Constant Pool Parser 不能单独完成全部 Dynamic/InvokeDynamic 校验。

## 7.6 分阶段引用校验

建议：

**第一阶段：索引结构校验**

- 索引范围。
- 双槽位置。
- Entry 类型。
- MethodHandle 局部约束。

**第二阶段：语义引用校验**

- 类名结构。
- 字段名和方法名。
- 字段描述符和方法描述符。
- 动态调用引导方法关系。
- 版本特性约束。

第二阶段可以依赖后续 Class Structure 和 Attribute Parser 的结果。

---

# 8. 版本兼容约束

## 8.1 基本原则

Constant Pool Entry 的可用性与 Class 文件版本相关。

不能仅仅因为某个 Tag 被识别，就允许它出现在所有版本中。

## 8.2 版本约束

| Entry | 最低版本要求 |
|---|---|
| MethodHandle | Java 7 |
| MethodType | Java 7 |
| InvokeDynamic | Java 7 |
| Module | Java 9 |
| Package | Java 9 |
| Dynamic | Java 11 |

其他基础 Entry 按各自适用规范处理。

## 8.3 版本检查接口

```rust
pub fn validate_entry_version(
    tag: ConstantPoolTag,
    version: ClassFileVersion,
) -> Result<(), VersionCompatibilityError> {
    todo!()
}
```

## 8.4 版本约束责任

- Tag Parser 负责解析对应二进制布局。
- Version Resolver 负责提供版本能力信息。
- Constant Pool Validator 负责校验 Entry 与版本是否兼容。
- Application 不参与具体格式规则判断。

---

# 9. Constant Pool Validator

## 9.1 职责

Validator 负责检查 Constant Pool 的结构与引用合法性。

不负责 JVM 运行时链接。

## 9.2 检查项目

| 检查项 | 说明 |
|---|---|
| Slot Layout | 索引空间布局正确 |
| Entry Count | Count 与槽位数量一致 |
| Double Slot | Long/Double 双槽正确 |
| Index Range | 所有引用在范围内 |
| Index Type | 所有引用类型正确 |
| Tag Version | Tag 与 Class 版本兼容 |
| Utf8 Encoding | Modified UTF-8 合法 |
| MethodHandle | reference_kind 与目标类型一致 |
| Dynamic Reference | NameAndType 引用合法 |
| Reserved Slot | 不允许引用 Unusable Slot |

## 9.3 Validator API

```rust
pub struct ConstantPoolValidator;

impl ConstantPoolValidator {
    pub fn validate(
        pool: &ConstantPool,
        context: &ClassParseContext,
    ) -> Vec<ConstantPoolDiagnostic> {
        todo!()
    }
}
```

Validator 的诊断输出应使用统一 Diagnostic 模型。

---

# 10. 数据模型与架构边界

## 10.1 模块划分建议

```text
class-file/
├── header/
│   ├── parser.rs
│   └── version.rs
├── constant-pool/
│   ├── mod.rs
│   ├── entry.rs
│   ├── index.rs
│   ├── parser.rs
│   ├── utf8.rs
│   ├── resolver.rs
│   └── validator.rs
└── model/
    ├── class_file.rs
    └── constant_pool.rs
```

该目录为逻辑组织建议，最终 Crate 归属必须服从 JRX-TECH-002 与 JRX-TECH-003 的边界约束。

## 10.2 责任边界

| 组件 | 职责 |
|---|---|
| BinaryReader | 二进制读取 |
| ConstantPoolParser | Entry 解析 |
| ConstantPool | 索引与槽位存储 |
| ModifiedUtf8Decoder | 字符串解码 |
| ConstantPoolValidator | 结构和引用校验 |
| VersionResolver | 版本能力判断 |
| Diagnostic | 错误和诊断表达 |

## 10.3 不属于本规范的职责

本规范不负责：

- JVM 符号解析和运行时链接。
- 类加载。
- Bootstrap Method 执行。
- 动态调用执行。
- 字段与方法的实际解析。
- 字节码操作数栈分析。
- Java 源码生成。

这些属于后续核心引擎阶段。

---

# 11. 错误与诊断

## 11.1 错误类型

```rust
pub enum ConstantPoolParseError {
    InvalidCount,
    TruncatedEntry,
    UnknownTag(u8),
    InvalidIndex,
    InvalidTwoSlotEntry,
    InvalidModifiedUtf8,
    UnsupportedEntryVersion,
    InvalidEntryPayload,
}
```

## 11.2 错误编码建议

| 编码 | 说明 |
|---|---|
| CV-ENG-CP-001 | Invalid Constant Pool Count |
| CV-ENG-CP-002 | Unknown Constant Pool Tag |
| CV-ENG-CP-003 | Invalid Constant Pool Index |
| CV-ENG-CP-004 | Invalid Two-slot Entry |
| CV-ENG-CP-005 | Invalid Modified UTF-8 |
| CV-ENG-CP-006 | Unsupported Entry Version |
| CV-ENG-CP-007 | Invalid Entry Reference |
| CV-ENG-CP-008 | Invalid Method Handle Reference |
| CV-ENG-CP-009 | Invalid Constant Pool Structure |
| CV-ENG-CP-010 | Invalid Dynamic Constant Reference |

错误编码最终应与统一错误体系登记，不得在各 Parser 中随意分配冲突编码。

## 11.3 诊断定位

每个 Entry 应记录或能够推导：

- Constant Pool Index。
- Tag。
- Entry 起始 ByteOffset。
- 错误字段的 ByteOffset（可获得时）。
- 错误原因。
- 关联版本信息。

建议诊断模型：

```rust
pub struct ConstantPoolDiagnostic {
    pub index: Option<CpIndex>,
    pub tag: Option<u8>,
    pub offset: ByteOffset,
    pub code: DiagnosticCode,
    pub message: String,
}
```

---

# 12. 测试规范

## 12.1 基础 Entry 测试

覆盖所有已定义 Tag：

- Utf8。
- Integer。
- Float。
- Long。
- Double。
- Class。
- String。
- Fieldref。
- Methodref。
- InterfaceMethodref。
- NameAndType。
- MethodHandle。
- MethodType。
- Dynamic。
- InvokeDynamic。
- Module。
- Package。

## 12.2 双槽测试

必须覆盖：

1. Long 位于第一个有效索引。
2. Double 位于最后一个可用双槽位置。
3. Long 后一个槽位被正确保留。
4. Double 后一个槽位被正确保留。
5. 双槽 Entry 不完整。
6. 双槽 Entry 后的 Unusable Slot 被引用。
7. Count 与双槽占用不一致。

## 12.3 Modified UTF-8 测试

必须覆盖：

- ASCII。
- U+0000。
- 多字节 BMP 字符。
- UTF-16 代理项对。
- 孤立高代理项。
- 孤立低代理项。
- 非法 continuation byte。
- 不完整编码序列。
- 超长编码输入。
- 编码长度与实际数据不匹配。

## 12.4 引用关系测试

必须覆盖：

- 正常 Class 引用。
- 错误 Entry 类型。
- 越界索引。
- 索引 0。
- Unusable Slot。
- 非法 MethodHandle。
- 非法 MethodType。
- Dynamic 的 NameAndType 引用。
- InvokeDynamic 的 NameAndType 引用。
- 版本不兼容 Entry。

## 12.5 Fuzz 测试

对 Constant Pool Parser 进行结构化 Fuzz：

- 随机 Tag。
- 随机长度。
- 随机索引。
- 双槽边界。
- Modified UTF-8 非法序列。
- 大量重复 Entry。
- 截断输入。
- 版本与 Tag 不匹配。

验收要求：

- 不允许 Panic。
- 不允许越界读取。
- 不允许无限循环。
- 不允许未经预算控制的大规模内存分配。
- 相同输入应产生确定性结果。

---

# 13. 性能与资源约束

## 13.1 内存管理

Constant Pool 的最大槽位数由 u2 的 `constant_pool_count` 限制。

但不能因此忽略资源预算。

要求：

- 在分配前验证 Count。
- 使用受控容量分配。
- 原始字节尽可能借用输入缓冲区。
- 解码后的字符串按需要创建。
- 避免重复构建相同字符串。
- 避免不必要的 Entry 克隆。

## 13.2 时间复杂度

设 Constant Pool 槽位数为 \(N\)，Entry 总数不超过 \(N-1\)。

解析复杂度：

\[
O(N)
\]

对全部引用执行一次校验：

\[
O(N)
\]

不应在每个 Entry 的校验中重复全量扫描 Constant Pool。

## 13.3 索引访问

建议通过直接索引访问实现常数时间查找：

\[
T_{lookup}=O(1)
\]

不得使用线性搜索替代索引访问。

---

# 14. 实施任务

| 任务 | 内容 | 交付物 |
|---|---|---|
| WF-M1-004-01 | Constant Pool Model | Entry 与 Slot 模型 |
| WF-M1-004-02 | Constant Pool Index | 类型化索引 |
| WF-M1-004-03 | Tag Dispatcher | Tag 分发器 |
| WF-M1-004-04 | Basic Entry Parser | 基础 Entry 解析 |
| WF-M1-004-05 | Two-slot Entry | 双槽处理 |
| WF-M1-004-06 | Modified UTF-8 | 解码器 |
| WF-M1-004-07 | Reference Validation | 引用校验 |
| WF-M1-004-08 | Version Validation | 版本兼容校验 |
| WF-M1-004-09 | Diagnostics | 诊断集成 |
| WF-M1-004-10 | Fuzz & Tests | 测试和 Fuzz |

---

# 15. 验收标准

## 15.1 功能验收

- [ ] 支持全部已定义 Constant Pool Tag。
- [ ] 正确维护索引 0。
- [ ] 正确维护双槽 Entry。
- [ ] 正确解析所有 Entry 二进制结构。
- [ ] 正确解码 Modified UTF-8。
- [ ] 正确校验索引范围。
- [ ] 正确校验引用类型。
- [ ] 正确处理版本约束。
- [ ] 正确输出结构诊断。
- [ ] 正确处理 Dynamic 和 InvokeDynamic 的局部引用关系。

## 15.2 安全验收

- [ ] 非法 Tag 不会导致错误偏移继续解析。
- [ ] 非法索引不会触发 Panic。
- [ ] 双槽占用不会导致越界。
- [ ] 非法 UTF-8 不会静默替换。
- [ ] 所有内存分配受到预算约束。
- [ ] Fuzz 测试不存在已知崩溃输入。

## 15.3 集成验收

- [ ] 与 Header Parser 集成。
- [ ] 与 Version Resolver 集成。
- [ ] 与 Class Model 集成。
- [ ] 能够向 Class Structure Parser 提供只读索引访问。
- [ ] 能够向 Attribute Parser 提供符号引用访问。
- [ ] 能够与统一 Diagnostic 体系集成。

---

# 16. 架构决策总结

| 决策编号 | 决策内容 |
|---|---|
| M1-ADR-033 | Constant Pool 索引从 1 开始 |
| M1-ADR-034 | 索引 0 永久保留 |
| M1-ADR-035 | Long 和 Double 使用双槽模型 |
| M1-ADR-036 | Constant Pool Entry 使用类型化枚举 |
| M1-ADR-037 | 未知 Tag 不允许猜测长度 |
| M1-ADR-038 | Modified UTF-8 独立实现 |
| M1-ADR-039 | Constant Pool 索引使用 CpIndex 类型 |
| M1-ADR-040 | Constant Pool 引用采用分阶段校验 |
| M1-ADR-041 | Constant Pool Entry 必须接受版本约束 |
| M1-ADR-042 | Dynamic 与 InvokeDynamic 的引导方法关系采用跨 Attribute 校验 |
| M1-ADR-043 | 原始浮点位模式应予以保留 |
| M1-ADR-044 | Constant Pool 解析与 JVM 运行时链接严格分离 |

---

# 17. M1 进度

| 编号 | 规范 | 状态 |
|---|---|---|
| JRX-M1-001 | Java Class 文件处理总体架构规范 | 已生成 |
| JRX-M1-002 | Class 文件二进制读取规范 | 已生成 |
| JRX-M1-003 | Class 文件头与版本解析规范 | 已生成 |
| JRX-M1-004 | Constant Pool 解析规范 | 本篇完成 |
| JRX-M1-005 | Class 结构解析规范 | 待生成 |
| JRX-M1-006 | Class Attributes 解析规范 | 待生成 |
| JRX-M1-007 | Code 与字节码读取规范 | 待生成 |
| JRX-M1-008 | Class 文件校验与诊断规范 | 待生成 |
| JRX-M1-009 | Class Foundation 测试与验收规范 | 待生成 |

**下一篇：JRX-M1-005《Class 结构解析规范》。**

重点设计 ClassFile 主体结构、Access Flags、This/Super Class、Interfaces、Fields、Methods、成员属性关联，以及 Constant Pool 与 Class 主体结构之间的引用关系。