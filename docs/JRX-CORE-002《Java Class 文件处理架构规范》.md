# JRX-CORE-002《Java Class 文件处理架构规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-CORE-002 |
| 规范名称 | Java Class 文件处理架构规范 |
| 产品 | Classveil |
| 系列 | JRX-CORE |
| 版本 | V1.0 |
| 状态 | 正式设计规范 |
| 技术语言 | Rust |
| 处理对象 | JVM Class File Format |
| 前置规范 | JRX-CORE-001 |

---

## 1. 规范目的

定义 Classveil 对 Java Class 文件的读取、解析、结构化建模、验证、版本识别、属性处理、错误恢复及原始数据保留能力。

本规范建立 Classveil Class File Engine 的统一架构，确保后续字节码解码、JVM 语义分析、程序结构分析及 Java 源码恢复能够依赖稳定、完整且可信的 Class 文件模型。

本规范解决以下问题：

- Class 文件如何被安全读取？
- 如何识别 Class 文件版本？
- 如何解析 Class 文件结构？
- 如何处理常量池？
- 如何处理字段、方法及属性？
- 如何处理不同 Java 版本引入的结构？
- 如何验证 Class 文件结构与索引引用？
- 如何处理未知属性？
- 如何在结构异常时保留可恢复信息？
- 如何避免解析过程中出现内存、递归及资源耗尽？

---

## 2. 设计目标

### 2.1 核心目标

| 目标 | 说明 |
|---|---|
| Binary Accuracy | 准确读取 Class 文件二进制结构 |
| Version Awareness | 识别 Class 文件版本及兼容特性 |
| Structural Integrity | 建立完整的结构化模型 |
| Reference Integrity | 校验常量池、索引与结构引用 |
| Extensibility | 支持新增 Class 文件结构及属性 |
| Unknown Preservation | 保留未知属性原始内容 |
| Fault Isolation | 错误限定在可识别的结构边界 |
| Recovery | 支持合理范围内的部分解析 |
| Resource Safety | 防止恶意文件造成资源消耗 |
| Source Mapping | 保留原始字节偏移及结构位置 |
| Determinism | 相同输入与策略产生稳定解析结果 |

### 2.2 非目标

Class File Engine 不负责：

- JVM 指令语义解释。
- 字节码反编译。
- Java AST 构建。
- Java 源码生成。
- Java 程序执行。
- Class 加载。
- 类初始化。
- 依赖下载。
- Maven / Gradle 项目构建。
- Java 运行环境管理。

这些职责由其他 Engine 模块承担。

---

## 3. Class File Engine 定位

Class File Engine 是 Classveil Engine 的基础二进制结构处理模块。

其职责是将原始 Class 文件转换为结构化的 Class File Model，并提供必要的结构验证结果。

```mermaid
flowchart TD
    A[Raw Class Bytes] --> B[Class File Engine]
    B --> C[Header Parsing]
    C --> D[Constant Pool Parsing]
    D --> E[Class Structure Parsing]
    E --> F[Field Parsing]
    F --> G[Method Parsing]
    G --> H[Attribute Parsing]
    H --> I[Structural Validation]
    I --> J[Class File Model]
    I --> K[Diagnostics]
```

### 3.1 模块边界

Class File Engine 的输入是原始二进制字节数据及解析策略。

输出是：

- Class File Model。
- Class File Metadata。
- Parsed Attributes。
- Validation Results。
- Parse Diagnostics。
- Source Offset Mapping。

它不负责对字节码指令进行语义分析。

---

## 4. Class 文件处理总体架构

### 4.1 内部模块划分

| 模块 | 职责 |
|---|---|
| Binary Reader | 二进制读取及位置控制 |
| Header Parser | Magic、版本、基础头部 |
| Constant Pool Parser | 常量池解析与结构建模 |
| Class Structure Parser | 类结构解析 |
| Field Parser | 字段结构解析 |
| Method Parser | 方法结构解析 |
| Attribute Parser | 属性统一解析框架 |
| Attribute Registry | 属性类型识别及解析器注册 |
| Structural Validator | 结构与引用校验 |
| Version Resolver | Class 文件版本及特性兼容性识别 |
| Recovery Manager | 可恢复解析策略 |
| Model Builder | 统一模型构建 |
| Diagnostic Collector | 解析诊断信息收集 |

### 4.2 模块架构图

```mermaid
flowchart TD
    A[Class Input] --> B[Binary Reader]
    B --> C[Header Parser]
    C --> D[Version Resolver]
    C --> E[Constant Pool Parser]
    E --> F[Class Structure Parser]
    F --> G[Field Parser]
    F --> H[Method Parser]
    F --> I[Attribute Parser]
    I --> J[Attribute Registry]
    J --> K[Known Attribute Parsers]
    J --> L[Unknown Attribute Handler]
    G --> M[Model Builder]
    H --> M
    I --> M
    E --> M
    M --> N[Structural Validator]
    N --> O[Class File Model]
    N --> P[Diagnostic Collector]
```

---

## 5. Class 文件输入模型

### 5.1 输入类型

Class File Engine 支持：

- 单独的 `.class` 文件字节数据。
- JAR 中提取的 Class 文件数据。
- ZIP 归档中的 Class 文件数据。
- 内存缓冲区中的 Class 文件数据。
- Application 提供的抽象输入对象。

### 5.2 输入抽象

Engine 不直接依赖文件路径。

建议采用逻辑输入抽象：

```rust
pub struct ClassInput<'a> {
    pub bytes: &'a [u8],
    pub origin: ClassOrigin,
}

pub enum ClassOrigin {
    Direct,
    ArchiveEntry,
    Memory,
}
```

`ClassOrigin` 是逻辑来源标识，不应包含 Workspace、UI 或具体文件系统依赖。

### 5.3 输入约束

输入处理必须支持：

- 空输入检测。
- 最小长度检查。
- Magic 检查。
- 输入大小限制。
- 解析范围边界控制。
- 偏移记录。
- 资源限制。
- 取消检查。

---

## 6. Binary Reader 架构

### 6.1 设计定位

Binary Reader 是 Class 文件解析的基础设施组件。

负责在受控字节范围内读取数据，不负责理解 Class 文件语义。

### 6.2 支持的数据类型

| 数据类型 | 字节数 | 说明 |
|---|---:|---|
| u1 | 1 | 无符号 8-bit |
| u2 | 2 | 无符号 16-bit |
| u4 | 4 | 无符号 32-bit |
| u8 | 8 | 无符号 64-bit |
| Bytes | N | 原始字节序列 |

Class 文件多字节整数采用 Big-Endian 编码。

### 6.3 Reader 能力

Reader 必须支持：

- Sequential Read。
- Bounded Read。
- Current Position。
- Remaining Bytes。
- Skip。
- Slice。
- Sub-Reader。
- Offset Tracking。
- Bounds Validation。

### 6.4 Reader 逻辑结构

```mermaid
flowchart TD
    A[Binary Reader] --> B[Cursor]
    A --> C[Input Bounds]
    A --> D[Read Primitive]
    A --> E[Read Byte Range]
    A --> F[Create Sub Reader]
    A --> G[Offset Tracking]
    D --> H[Bounds Check]
    E --> H
    F --> H
    H --> I[Safe Read Result]
```

### 6.5 读取安全原则

任何读取操作均必须满足：

1. 读取前验证剩余长度。
2. 不允许越过输入边界。
3. 不允许整数溢出绕过长度检查。
4. 不允许无约束内存分配。
5. 不允许将解析错误转换为未定义行为。
6. 所有读取位置均可追踪。

### 6.6 Sub-Reader

Sub-Reader 用于解析具有明确长度的结构，尤其是 Attribute。

```text
Parent Reader
    |
    +-- Attribute Header
    |
    +-- Attribute Length
    |
    +-- Sub-Reader(Attribute Content)
            |
            +-- Parse Content
            |
            +-- Verify Remaining Bytes
```

Attribute Parser 不允许读取其所属 Attribute 的范围之外的数据。

---

## 7. Class 文件版本管理

### 7.1 Header 结构

Class 文件头部包含：

| 字段 | 类型 | 说明 |
|---|---|---|
| magic | u4 | Class 文件标识 |
| minor_version | u2 | 次版本 |
| major_version | u2 | 主版本 |

Magic 固定为：

`0xCAFEBABE`

### 7.2 版本模型

Classveil 采用独立的 Class File Version Model。

```rust
pub struct ClassFileVersion {
    pub minor: u16,
    pub major: u16,
}
```

版本识别必须使用 Class 文件实际版本，不应依赖安装的 JDK 版本。

### 7.3 主版本与 Java 版本关系

| Major Version | Java |
|---:|---|
| 45 | Java 1.1 |
| 46 | Java 1.2 |
| 47 | Java 1.3 |
| 48 | Java 1.4 |
| 49 | Java 5 |
| 50 | Java 6 |
| 51 | Java 7 |
| 52 | Java 8 |
| 53 | Java 9 |
| 54 | Java 10 |
| 55 | Java 11 |
| 56 | Java 12 |
| 57 | Java 13 |
| 58 | Java 14 |
| 59 | Java 15 |
| 60 | Java 16 |
| 61 | Java 17 |
| 62 | Java 18 |
| 63 | Java 19 |
| 64 | Java 20 |
| 65 | Java 21 |
| 66 | Java 22 |
| 67 | Java 23 |
| 68 | Java 24 |
| 69 | Java 25 |
| 70 | Java 26 |

### 7.4 版本兼容状态

版本处理结果分为：

| 状态 | 说明 |
|---|---|
| Supported | 版本及结构完全支持 |
| SupportedWithLimitations | 版本可解析，但部分特性不支持 |
| UnsupportedVersion | 超出可支持的版本范围 |
| InvalidVersion | 版本字段不符合规范约束 |
| PreviewVersion | 包含预览版本标识 |

### 7.5 版本策略

Engine 必须将版本识别与结构解析分离。

即使某版本暂未被完整支持：

- 尝试解析兼容的公共结构。
- 保留原始版本字段。
- 未知特性不得擅自转换为已知结构。
- 生成明确的版本诊断。
- 根据策略决定完整解析、部分解析或终止。

### 7.6 Preview Class

对于采用 Preview Feature 版本标记的 Class 文件：

- 保留 Minor Version。
- 识别预览标识。
- 生成 Preview Feature Diagnostic。
- 不将 Preview Class 自动归类为普通正式版本。
- 不因预览标识而无条件拒绝解析。

---

## 8. Class 文件完整结构

### 8.1 标准结构

```text
ClassFile
├── magic
├── minor_version
├── major_version
├── constant_pool
├── access_flags
├── this_class
├── super_class
├── interfaces
├── fields
├── methods
└── attributes
```

### 8.2 结构解析顺序

Class 文件必须按照二进制格式规定的顺序解析。

```mermaid
flowchart TD
    A[Header] --> B[Constant Pool]
    B --> C[Access Flags]
    C --> D[This Class]
    D --> E[Super Class]
    E --> F[Interfaces]
    F --> G[Fields]
    G --> H[Methods]
    H --> I[Class Attributes]
```

### 8.3 结构完整性

Parser 必须验证：

- Header 完整性。
- Constant Pool 完整性。
- 类引用有效性。
- 接口列表有效性。
- 字段数量与结构完整性。
- 方法数量与结构完整性。
- Attribute 结构完整性。
- 输入结束位置与格式要求一致。

---

## 9. Constant Pool 解析架构

### 9.1 设计定位

Constant Pool Parser 负责解析 Class 文件常量池，构建可供其他模块访问的常量模型。

常量池是 Class 文件中重要的索引引用体系，后续字节码解码、类型分析和源码恢复均依赖其正确性。

### 9.2 常量池结构

| Tag | 类型 | 说明 |
|---:|---|---|
| 1 | Utf8 | Modified UTF-8 字符串 |
| 3 | Integer | 整数常量 |
| 4 | Float | 浮点常量 |
| 5 | Long | 长整数常量 |
| 6 | Double | 双精度常量 |
| 7 | Class | 类或接口引用 |
| 8 | String | 字符串引用 |
| 9 | Fieldref | 字段引用 |
| 10 | Methodref | 方法引用 |
| 11 | InterfaceMethodref | 接口方法引用 |
| 12 | NameAndType | 名称与描述符 |
| 15 | MethodHandle | 方法句柄 |
| 16 | MethodType | 方法类型 |
| 17 | Dynamic | 动态常量 |
| 18 | InvokeDynamic | 动态调用 |
| 19 | Module | 模块 |
| 20 | Package | 包 |

### 9.3 常量池模型

常量池必须采用类型化模型，而不是统一字符串存储。

逻辑模型：

```text
ConstantPool
├── Utf8
├── Integer
├── Float
├── Long
├── Double
├── Class
├── String
├── FieldRef
├── MethodRef
├── InterfaceMethodRef
├── NameAndType
├── MethodHandle
├── MethodType
├── Dynamic
├── InvokeDynamic
├── Module
└── Package
```

### 9.4 Constant Pool Index

常量池索引是 Class 文件内部引用体系。

必须支持：

- 索引范围验证。
- 常量类型验证。
- 常量引用验证。
- 双槽常量处理。
- 循环引用检测。
- 延迟解析。
- 结构化错误报告。

### 9.5 双槽常量

Long 与 Double 常量占用两个 Constant Pool 索引位置。

Parser 必须：

- 正确记录双槽占用。
- 禁止将第二个槽解释为普通常量。
- 在索引访问时识别不可用槽。
- 验证边界是否合法。

### 9.6 常量池引用解析

常量池引用关系：

```mermaid
flowchart TD
    A[Constant Pool Entry] --> B{Entry Type}
    B --> C[Class]
    B --> D[Field / Method Reference]
    B --> E[Dynamic]
    B --> F[Method Handle]
    C --> G[Utf8]
    D --> H[Class]
    D --> I[NameAndType]
    I --> J[Utf8 Name]
    I --> K[Utf8 Descriptor]
    E --> L[Bootstrap Method Reference]
    F --> M[Referenced Member]
```

解析器不得因常量池引用关系复杂而产生无限递归。

---

## 10. Modified UTF-8 处理

### 10.1 规范要求

Class 文件 Constant Pool 中的 Utf8 项使用 Modified UTF-8，而不是普通 UTF-8。

Classveil 必须独立实现 Modified UTF-8 解码能力。

### 10.2 处理要求

- 正确处理 ASCII 范围。
- 正确处理多字节编码。
- 识别 Modified UTF-8 的 NUL 表示方式。
- 正确处理 UTF-16 surrogate 编码相关规则。
- 验证编码序列合法性。
- 避免无效编码导致崩溃。
- 在严格模式下报告格式错误。
- 在恢复模式下允许保留原始字节。

### 10.3 字符串模型

建议同时保留：

- 原始编码字节。
- 解码后的字符串。
- 解码状态。
- 原始 Constant Pool Index。

当无法完整解码时，不得静默丢弃原始数据。

---

## 11. Class Structure Model

### 11.1 Class Model

Class File Model 必须完整表示：

- 版本。
- 类访问标志。
- 当前类引用。
- 父类引用。
- 接口列表。
- 字段列表。
- 方法列表。
- Class Attributes。

### 11.2 Field Model

字段模型包含：

- Access Flags。
- Name Index。
- Descriptor Index。
- Attribute Collection。

### 11.3 Method Model

方法模型包含：

- Access Flags。
- Name Index。
- Descriptor Index。
- Attribute Collection。

### 11.4 模型关系

```mermaid
flowchart TD
    A[Class File Model] --> B[Constant Pool]
    A --> C[Class Metadata]
    A --> D[Interface References]
    A --> E[Fields]
    A --> F[Methods]
    A --> G[Class Attributes]
    E --> H[Field Attributes]
    F --> I[Method Attributes]
```

### 11.5 原始引用保留

Class File Model 必须保留原始 Index。

不允许仅存储解析后的名称而丢失原始引用。

例如：

```text
Field
├── name_index
├── name
├── descriptor_index
├── descriptor
└── attributes
```

解析后的 Name 和 Descriptor 属于便捷访问模型；原始索引仍是格式事实。

---

## 12. Access Flags 解析

### 12.1 Access Flags

Class、Field、Method 的 Access Flags 具有不同语义。

Parser 必须根据所属结构类型解释标志，而不是使用单一全局枚举语义。

### 12.2 处理要求

- 保留原始 Flags 位。
- 解析已知标志。
- 识别结构类型相关的标志。
- 验证非法组合。
- 允许未知标志在非严格模式下保留。
- 产生可定位的 Diagnostic。

### 12.3 原始与解释模型

```text
AccessFlags
├── Raw Value
├── Known Flags
├── Unknown Bits
└── Validation Status
```

---

## 13. Attribute 处理架构

### 13.1 Attribute 结构

标准 Attribute 结构：

```text
attribute_info
├── attribute_name_index
├── attribute_length
└── info
```

### 13.2 Attribute Parser 设计

所有 Attribute 通过统一框架解析：

```mermaid
flowchart TD
    A[Attribute Header] --> B[Name Index]
    B --> C[Length]
    C --> D[Bounded Reader]
    D --> E[Attribute Registry]
    E --> F{Recognized?}
    F -->|Yes| G[Known Parser]
    F -->|No| H[Unknown Attribute]
    G --> I[Parsed Attribute]
    H --> J[Raw Attribute]
    I --> K[Validation]
    J --> K
```

### 13.3 Attribute Registry

Registry 用于将 Attribute Name 映射到对应 Parser。

Registry 负责：

- 属性名称识别。
- Parser 选择。
- 版本适用性识别。
- 所属结构类型识别。
- 解析结果封装。

Registry 不允许通过不受控的动态代码加载方式扩展。

### 13.4 Unknown Attribute

未知 Attribute 必须保留：

- Attribute Name Index。
- Attribute Name。
- Attribute Length。
- 原始内容。
- 所属结构。
- 原始字节偏移。

未知属性不得默认导致整个 Class 解析失败。

### 13.5 Attribute 完整性

每个 Attribute Parser 必须：

1. 在其限定的 Sub-Reader 中解析。
2. 验证字段长度。
3. 验证引用索引。
4. 验证预期字节消耗。
5. 禁止越界访问。
6. 保留必要的原始信息。

---

## 14. 主要 Attribute 体系

### 14.1 Attribute 分类

Classveil 采用按语义分类的 Attribute 管理方式。

| 分类 | 代表 Attribute |
|---|---|
| Code | Code |
| Debug | LineNumberTable、LocalVariableTable、LocalVariableTypeTable |
| Annotation | RuntimeVisibleAnnotations、RuntimeInvisibleAnnotations |
| Parameter | MethodParameters、参数 Annotation |
| Signature | Signature |
| Exception | Exceptions |
| Constant | ConstantValue |
| Control | StackMapTable |
| Bootstrap | BootstrapMethods |
| Inner Type | InnerClasses、EnclosingMethod |
| Synthetic | Synthetic、Deprecated |
| Module | Module、ModulePackages、ModuleMainClass |
| Record | Record |
| Nest | NestHost、NestMembers |
| Permitted Type | PermittedSubclasses |

### 14.2 Code Attribute

Code Attribute 是 Method 级别的重要属性。

其逻辑结构：

```text
Code
├── max_stack
├── max_locals
├── code_length
├── code[]
├── exception_table
└── attributes
```

Class File Engine 负责：

- Code Attribute 结构解析。
- Code Length 边界验证。
- 原始 Code 字节保留。
- Exception Table 解析。
- Code 内嵌 Attributes 解析。
- 结构化位置映射。

**Code 内部的字节码 Instruction 语义解析由 Bytecode Engine 负责。**

### 14.3 Exception Table

Exception Table 结构：

```text
Exception Table Entry
├── start_pc
├── end_pc
├── handler_pc
└── catch_type
```

Parser 必须验证：

- Code 范围边界。
- Start 与 End 关系。
- Handler 位置有效性。
- Catch Type 引用有效性。
- 相关结构是否存在。

Instruction 边界的精确验证依赖 Bytecode Engine 后续提供的解码信息。

### 14.4 StackMapTable

StackMapTable 用于验证与表达方法中的验证类型状态。

Class File Engine 负责：

- Attribute 结构解析。
- Frame 类型识别。
- Offset Delta 解析。
- Verification Type 解析。
- 相关索引验证。
- 原始结构保留。

StackMapTable 与 JVM 验证语义之间的关系由 JRX-CORE-004 进一步定义。

---

## 15. 版本兼容性与特性识别

### 15.1 特性版本注册

Classveil 必须建立 Class File Feature Registry。

每项特性至少定义：

- Feature Identifier。
- Introduced Version。
- Applicable Structure。
- Attribute 或 Constant Pool 关联。
- Parser Support Status。
- Validation Rules。
- Recovery Strategy。

### 15.2 特性支持状态

| 状态 | 说明 |
|---|---|
| Fully Supported | 完整解析与验证 |
| Parsed | 可解析，但部分语义验证未实现 |
| Preserved | 仅保留原始结构 |
| Unsupported | 不支持解析 |
| Invalid | 与格式要求不一致 |

### 15.3 兼容原则

Classveil 不应仅通过 Major Version 拒绝整个 Class 文件。

应以实际结构支持程度确定解析能力。

例如：

- 新版本 Class 文件包含旧版本兼容结构时，允许解析可识别部分。
- 新增 Attribute 未实现时，允许原始保留。
- 新增 Constant Pool 类型未支持时，必须明确标记，不能伪装为已识别常量。
- 新增结构不影响其他独立结构的解析时，允许继续处理。

---

## 16. Structural Validation

### 16.1 验证体系

验证分为四类：

| 验证类型 | 内容 |
|---|---|
| Binary Validation | 二进制范围、长度、编码 |
| Structural Validation | Class 文件结构合法性 |
| Reference Validation | 索引与引用合法性 |
| Version Validation | 结构与版本特性关系 |

### 16.2 验证阶段

```mermaid
flowchart TD
    A[Parsed Model] --> B[Binary Validation]
    B --> C[Structural Validation]
    C --> D[Reference Validation]
    D --> E[Version Validation]
    E --> F[Validation Report]
```

### 16.3 验证规则

包括但不限于：

- Magic 合法性。
- Class 文件版本合法性。
- Constant Pool Entry 类型合法性。
- Constant Pool 引用有效性。
- 双槽常量合法性。
- this_class 合法性。
- super_class 合法性。
- Interface Index 合法性。
- Field Descriptor 合法性。
- Method Descriptor 合法性。
- Attribute Name Index 合法性。
- Attribute Length 合法性。
- Code Attribute 长度合法性。
- Exception Table 合法性。
- 属性所属结构合法性。
- 版本与特性兼容性。
- 结构间约束一致性。

### 16.4 验证模式

| 模式 | 说明 |
|---|---|
| Strict | 发现规范错误后拒绝相关结构 |
| Normal | 解析结构并报告错误，尽可能保留结果 |
| Recovery | 尽可能恢复结构，保留原始数据并报告降级 |

Strict、Normal、Recovery 是解析策略，不代表对格式合法性做不同定义。

---

## 17. 异常解析与恢复

### 17.1 恢复原则

恢复能力必须建立在可靠的结构边界上。

Classveil 不允许通过猜测任意偏移继续解析。

### 17.2 恢复策略

| 异常类型 | 策略 |
|---|---|
| Header 不完整 | 终止解析 |
| Magic 错误 | 终止或按诊断模式拒绝 |
| Constant Pool 结构异常 | 停止依赖常量池的解析 |
| 单个常量异常 | 标记对应 Entry，继续条件允许的部分解析 |
| Field 解析异常 | 保留前序 Fields，标记当前结构 |
| Method 解析异常 | 保留前序 Methods，标记当前结构 |
| Attribute 解析异常 | 保留原始 Attribute，尝试下一个边界 |
| 未知 Attribute | 原始保留 |
| 版本未知 | 尝试兼容解析 |
| 结构验证失败 | 保留模型并生成 Validation Report |

### 17.3 Recovery Boundary

```mermaid
flowchart TD
    A[Parsing Structure] --> B{Valid?}
    B -->|Yes| C[Commit Model]
    B -->|No| D{Reliable Boundary?}
    D -->|Yes| E[Isolate Failure]
    E --> F[Preserve Raw Bytes]
    F --> G[Continue]
    D -->|No| H[Stop Dependent Parsing]
    C --> I[Next Structure]
    G --> I
```

### 17.4 恢复限制

Recovery 不得：

- 猜测错误结构长度。
- 自动修复原始二进制。
- 将未知数据解释为已知结构。
- 丢弃原始数据而不报告。
- 将解析成功与验证成功混为一谈。

---

## 18. Class File Model

### 18.1 模型设计

Class File Model 是 Class File Engine 的核心输出。

```text
ClassFileModel
├── Header
│   ├── Magic
│   ├── Version
│   └── Parse Status
├── ConstantPool
├── ClassInfo
│   ├── AccessFlags
│   ├── ThisClass
│   ├── SuperClass
│   └── Interfaces
├── Fields
├── Methods
├── Attributes
├── SourceMap
├── Diagnostics
└── ValidationReport
```

### 18.2 模型要求

- 保留原始 Index。
- 保留原始字节位置。
- 提供类型化数据访问。
- 提供安全引用解析。
- 支持解析状态表达。
- 支持错误结构表达。
- 支持未知属性保留。
- 支持后续模块只读消费。

### 18.3 Parse Status

```text
Complete
CompleteWithWarnings
Partial
Failed
```

Parse Status 不等同于 Validation Status。

例如：

```text
Parse Status      = Complete
Validation Status = Invalid
```

表示结构成功解析，但结构中存在规范违规。

---

## 19. Source Offset 与结构映射

### 19.1 设计目标

Classveil 必须保留 Class 文件结构与原始字节之间的映射关系。

用于：

- 解析错误定位。
- 二进制查看。
- 字节码定位。
- 反编译诊断。
- 后续逆向分析。
- 原始数据回溯。

### 19.2 Offset Model

每个可定位结构应尽可能记录：

| 字段 | 说明 |
|---|---|
| Start Offset | 结构起始字节位置 |
| End Offset | 结构结束字节位置 |
| Length | 结构长度 |
| Parent | 所属结构 |
| Structure Type | 结构类型 |

### 19.3 Source Mapping

```mermaid
flowchart LR
    A[Raw Class Bytes] --> B[Byte Offset]
    B --> C[Class Header]
    B --> D[Constant Pool]
    B --> E[Field]
    B --> F[Method]
    B --> G[Attribute]
    G --> H[Code Bytes]
    H --> I[Bytecode Instruction Mapping]
```

Class File Engine 提供字节位置基础映射；指令级映射由 Bytecode Engine 补充。

---

## 20. 性能与内存管理

### 20.1 性能目标

- 尽量避免重复扫描输入。
- 通过 Reader 控制解析边界。
- 对大规模常量池保持高效访问。
- 对大规模 Attribute 采用受控处理。
- 避免不必要的字符串复制。
- 允许原始数据与解析模型分离存储。
- 支持按需解析可选结构。

### 20.2 数据策略

| 数据 | 策略 |
|---|---|
| Class Header | 立即解析 |
| Constant Pool | 必须解析 |
| Class Structure | 必须解析 |
| Fields | 必须解析 |
| Methods | 必须解析 |
| Attribute Header | 必须解析 |
| Known Attribute | 根据支持策略解析 |
| Unknown Attribute | 原始保留 |
| Code Bytes | 保留原始字节，指令解码交由 Bytecode Engine |

### 20.3 内存策略

- 输入大小限制。
- Attribute 长度限制。
- Constant Pool 数量限制。
- 结构数量限制。
- 避免无约束分配。
- 优先复用输入字节。
- 解析数据按需构建。
- 对大型输入支持资源预算控制。

---

## 21. Rust 工程模块建议

建议模块结构：

```text
classveil-classfile/
├── src/
│   ├── lib.rs
│   ├── reader/
│   │   ├── mod.rs
│   │   ├── binary_reader.rs
│   │   └── bounded_reader.rs
│   ├── parser/
│   │   ├── mod.rs
│   │   ├── header.rs
│   │   ├── constant_pool.rs
│   │   ├── class_structure.rs
│   │   ├── field.rs
│   │   ├── method.rs
│   │   └── attribute.rs
│   ├── attributes/
│   │   ├── mod.rs
│   │   ├── registry.rs
│   │   ├── code.rs
│   │   ├── signature.rs
│   │   ├── annotation.rs
│   │   ├── stack_map.rs
│   │   ├── bootstrap_methods.rs
│   │   ├── record.rs
│   │   └── module.rs
│   ├── model/
│   │   ├── mod.rs
│   │   ├── class_file.rs
│   │   ├── constant_pool.rs
│   │   ├── class_info.rs
│   │   ├── field.rs
│   │   ├── method.rs
│   │   └── attribute.rs
│   ├── validation/
│   │   ├── mod.rs
│   │   ├── structural.rs
│   │   ├── reference.rs
│   │   └── version.rs
│   ├── recovery/
│   │   ├── mod.rs
│   │   └── strategy.rs
│   ├── diagnostics/
│   │   ├── mod.rs
│   │   └── diagnostic.rs
│   └── tests/
```

该结构属于逻辑组织建议。实施阶段允许在不改变职责边界的情况下调整文件布局。

---

## 22. 测试体系

### 22.1 单元测试

针对：

- Binary Reader。
- Big-Endian 读取。
- Bounds Check。
- Constant Pool Parser。
- 双槽常量。
- Modified UTF-8。
- Descriptor 基础解析。
- Attribute Parser。
- Version Resolver。
- Structural Validator。

### 22.2 测试样本

建立 Class File Fixtures，至少包含：

- 不同 Java 版本编译的 Class。
- 普通类。
- Interface。
- Enum。
- Annotation。
- Record。
- Module。
- Generic Class。
- Inner Class。
- Lambda。
- String Concatenation。
- Exception Handler。
- Annotation。
- Bootstrap Methods。
- Preview Feature Class。
- Unknown Attribute。
- Malformed Class。

### 22.3 测试流程

```mermaid
flowchart TD
    A[Test Fixtures] --> B[Binary Parsing]
    B --> C[Model Assertions]
    C --> D[Reference Validation]
    D --> E[Version Validation]
    E --> F[Recovery Tests]
    F --> G[Fuzz Tests]
    G --> H[Regression Tests]
```

### 22.4 验收指标

| 指标 | 验收要求 |
|---|---|
| 正常 Class 解析 | 预期结构完整解析 |
| 常量池 | 类型及引用正确 |
| 双槽常量 | Index 占用正确 |
| Modified UTF-8 | 合法编码正确解码 |
| Attribute | 已支持属性正确解析 |
| Unknown Attribute | 原始内容保留 |
| Bounds Safety | 所有越界读取被阻止 |
| Version | 版本正确识别 |
| Recovery | 可恢复错误不导致进程崩溃 |
| Diagnostics | 错误具有分类及位置 |
| Fuzz | 不出现未处理崩溃及无限资源消耗 |

---

## 23. 架构决策记录

| ADR | 决策 | 状态 |
|---|---|---|
| CF-ADR-001 | Class 文件独立解析模块 | Accepted |
| CF-ADR-002 | Big-Endian Binary Reader | Accepted |
| CF-ADR-003 | 结构化 Class File Model | Accepted |
| CF-ADR-004 | 类型化 Constant Pool | Accepted |
| CF-ADR-005 | Attribute Registry | Accepted |
| CF-ADR-006 | Unknown Attribute 原始保留 | Accepted |
| CF-ADR-007 | 解析与验证分离 | Accepted |
| CF-ADR-008 | 版本与解析能力分离 | Accepted |
| CF-ADR-009 | Sub-Reader 限定属性解析范围 | Accepted |
| CF-ADR-010 | Source Offset Mapping | Accepted |
| CF-ADR-011 | 支持部分解析及恢复 | Accepted |
| CF-ADR-012 | Class File Engine 不承担字节码语义分析 | Accepted |

---

## 24. 本规范验收标准

- [x] Class File Engine 定位明确。
- [x] 输入抽象明确。
- [x] Binary Reader 架构明确。
- [x] Class 文件头解析明确。
- [x] 版本管理机制明确。
- [x] Constant Pool 体系明确。
- [x] Modified UTF-8 处理明确。
- [x] Class、Field、Method Model 明确。
- [x] Access Flags 解析明确。
- [x] Attribute 统一解析机制明确。
- [x] Unknown Attribute 保留机制明确。
- [x] Code Attribute 边界明确。
- [x] 版本兼容策略明确。
- [x] Structural Validation 明确。
- [x] 异常恢复策略明确。
- [x] 原始偏移映射明确。
- [x] 内存与性能原则明确。
- [x] Rust 工程模块结构明确。
- [x] 测试体系明确。

---

## 25. 后续规范

下一规范：

**JRX-CORE-003《字节码模型与指令体系规范》**

重点设计：

1. JVM Opcode 体系。
2. Instruction Model。
3. Operand Model。
4. Instruction Decoder。
5. 指令长度计算。
6. Switch Instruction 特殊结构。
7. Wide Instruction。
8. Instruction Offset 与映射。
9. 异常指令解码。
10. 指令模型验证。
11. Class File Model 到 Bytecode Model 的转换边界。
12. 字节码解码与 JVM 语义分析的职责分离。

