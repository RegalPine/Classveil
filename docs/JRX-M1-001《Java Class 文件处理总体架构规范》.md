# JRX-M1-001《Java Class 文件处理总体架构规范》

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M1-001 |
| 文档名称 | Java Class 文件处理总体架构规范 |
| 所属阶段 | M1 — Java Class Foundation |
| 所属产品 | Classveil |
| 核心技术 | Rust |
| 架构类型 | 自研 Java Class 文件解析引擎 |
| 前置规范 | JRX-CORE-001 ～ JRX-CORE-012 |
| 关联规范 | JRX-TECH-001 ～ JRX-TECH-020 |
| 后续规范 | JRX-M1-002 ～ JRX-M1-009 |
| 文档状态 | 设计规范 |

---

# 1. 概述

## 1.1 建设背景

Java Class 文件是 JVM 执行 Java 程序的基础二进制格式。

Classveil 的核心目标是通过自研解析引擎恢复 Java 程序的结构和语义，并最终生成可读、可理解的 Java 源代码。

在进入 JVM 语义分析、控制流分析、数据流分析和源码恢复之前，必须首先建立可靠的 Class 文件处理能力。

M1 的任务是解决：

- 如何读取 Class 文件。
- 如何识别 Class 文件版本。
- 如何解析 Constant Pool。
- 如何恢复 Class、Field 和 Method 结构。
- 如何解析 Attributes。
- 如何读取 Code Attribute。
- 如何识别字节码指令的原始边界。
- 如何校验文件结构。
- 如何处理非法、截断和恶意构造的 Class 文件。

M1 不负责直接恢复 Java 源码。

## 1.2 建设目标

建立完整的 Java Class 文件结构解析基础设施，形成统一的 Class Model。

核心目标：

1. 支持 JVM Class 文件格式解析。
2. 支持不同 Class 文件版本。
3. 支持完整 Constant Pool 解析。
4. 支持类、字段和方法结构解析。
5. 支持标准 Attribute 解析。
6. 支持 Code Attribute 和 Exception Table 解析。
7. 支持字节码原始指令读取。
8. 支持格式验证与结构一致性检查。
9. 支持解析错误定位和诊断。
10. 为 M2 JVM Semantic Foundation 提供可靠输入。

## 1.3 设计原则

| 原则 | 说明 |
|---|---|
| Format First | 首先忠实解析 Class 文件格式 |
| Lossless | 尽可能保留原始信息 |
| Strict Structure | 严格检查结构合法性 |
| Extensible | 支持未知 Attribute 的保留 |
| Version Aware | 所有版本相关结构显式考虑版本 |
| Safe Parsing | 防止越界、溢出和资源耗尽 |
| Deterministic | 相同输入和配置产生一致结果 |
| Independent | 不依赖第三方反编译引擎 |
| Semantic Separation | 格式解析与 JVM 语义分析分离 |

---

# 2. Class 文件格式基础

## 2.1 文件整体结构

Java Class 文件采用大端字节序（Big-Endian）。

基本结构：

```text
ClassFile {
    u4 magic;
    u2 minor_version;
    u2 major_version;
    u2 constant_pool_count;
    cp_info constant_pool[];
    u2 access_flags;
    u2 this_class;
    u2 super_class;
    u2 interfaces_count;
    u2 interfaces[];
    u2 fields_count;
    field_info fields[];
    u2 methods_count;
    method_info methods[];
    u2 attributes_count;
    attribute_info attributes[];
}
```

其中：

- `u1`：无符号 8 位整数。
- `u2`：无符号 16 位整数。
- `u4`：无符号 32 位整数。
- `u8`：无符号 64 位整数。

Class 文件中的长度字段和索引字段必须按照规范解释，不能简单当作普通 Rust 整数处理。

## 2.2 Magic Number

每个合法 Class 文件以固定魔数开始：

```text
0xCAFEBABE
```

对应字节：

```text
CA FE BA BE
```

解析器必须在进入后续结构解析之前验证 Magic Number。

如果 Magic Number 不匹配，应返回格式错误，不得继续将输入解释为 Class 文件。

## 2.3 Class 文件版本

Class 文件头包含：

```text
minor_version
major_version
```

解析器必须同时保存：

- Major Version。
- Minor Version。

版本信息不能仅保存为字符串。

建议模型：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassFileVersion {
    pub minor: u16,
    pub major: u16,
}
```

版本支持策略：

- 识别已知版本。
- 保留原始版本号。
- 对不支持的版本提供明确诊断。
- 不允许通过修改版本号掩盖格式不兼容。
- Preview Feature 的版本规则应单独处理。

具体版本与特性兼容关系由 JRX-M1-003 定义。

---

# 3. 系统总体架构

## 3.1 逻辑架构

Class 文件处理引擎划分为以下逻辑组件：

```mermaid
flowchart TB
    A[Class File Input] --> B[Binary Reader]
    B --> C[Header Parser]
    C --> D[Constant Pool Parser]
    D --> E[Class Structure Parser]
    E --> F[Attribute Parser]
    F --> G[Code Attribute Parser]
    G --> H[Bytecode Reader]
    H --> I[Class Model]
    I --> J[Structural Validator]
    J --> K[Parsed Class Result]
    J --> L[Diagnostics]
```

### 组件职责

| 组件 | 职责 |
|---|---|
| Binary Reader | 安全读取二进制数据 |
| Header Parser | 解析 Magic 和版本 |
| Constant Pool Parser | 解析常量池 |
| Class Structure Parser | 解析 Class、Field、Method |
| Attribute Parser | 解析通用及具体 Attribute |
| Code Attribute Parser | 解析 Code 和 Exception Table |
| Bytecode Reader | 读取字节码指令边界及操作数 |
| Class Model | 保存结构化解析结果 |
| Structural Validator | 检查格式和结构约束 |
| Diagnostics | 生成错误和警告 |

上述组件是逻辑职责划分，不要求每个组件对应一个独立 Crate。

## 3.2 解析阶段

M1 采用分阶段解析。

```mermaid
flowchart TD
    A[Input Bytes] --> B[Input Validation]
    B --> C[Header Parsing]
    C --> D[Version Resolution]
    D --> E[Constant Pool Parsing]
    E --> F[Class Header Parsing]
    F --> G[Interface Parsing]
    G --> H[Field Parsing]
    H --> I[Method Parsing]
    I --> J[Class Attribute Parsing]
    J --> K[Bytecode Structure Parsing]
    K --> L[Structural Validation]
    L --> M[Parsed Class]
```

实际解析顺序必须遵循 Class 文件格式规定。

例如：

- Constant Pool 必须先于依赖常量池的 Class 结构完成解析。
- Code Attribute 必须在 Method Attribute 解析过程中识别。
- Code 内部的指令读取不能越过 Code Attribute 定义的长度边界。

## 3.3 解析与验证分离

必须区分：

**解析（Parsing）**

将字节流转换为结构化数据。

**验证（Validation）**

检查结构化数据是否满足 Class 文件格式约束。

**语义分析（Semantic Analysis）**

解释 JVM 指令及其运行时语义，属于 M2 及后续阶段。

```mermaid
flowchart LR
    A[Binary Bytes] --> B[Parsing]
    B --> C[Class Model]
    C --> D[Structural Validation]
    D --> E[Validated Class Model]
    E --> F[M2 JVM Semantic Analysis]
```

M1 不应将 JVM 验证器的完整语义验证工作提前塞入 Class Parser。

---

# 4. 输入与输出边界

## 4.1 输入类型

M1 核心解析器只负责单个 Class 文件字节内容。

支持的输入来源可以包括：

- 独立 `.class` 文件。
- JAR 中提取的 Class 文件。
- ZIP 容器中提取的 Class 文件。
- 内存中的 Class 字节缓冲区。
- 后续应用层提供的字节流。

M1 不负责 ZIP/JAR 容器解析。

JAR、ZIP 文件读取和 Class Entry 提取属于上层输入适配能力，不能将容器格式与 Class 文件格式混为一体。

## 4.2 输入抽象

建议定义：

```rust
pub trait ClassInput {
    fn read_all(&mut self) -> Result<Vec<u8>, ClassInputError>;
}
```

上述接口仅用于表达输入适配边界。

对于大型输入和后续流式读取，正式实现应评估基于 `Read`、切片和有界缓冲区的组合方案，避免强制复制全部输入。

解析器的核心 API 应优先接受稳定的字节视图或受控输入对象，而不是绑定某一种文件系统路径。

## 4.3 输出类型

解析结果至少包含：

```rust
pub struct ParsedClass {
    pub class_file: ClassFile,
    pub diagnostics: Vec<ClassDiagnostic>,
}
```

其中：

- `ClassFile` 保存结构化 Class 数据。
- `ClassDiagnostic` 保存解析期间产生的警告和诊断信息。

不能把诊断信息简单附加到字符串日志中而不保留结构化结果。

## 4.4 解析结果状态

建议区分：

| 状态 | 含义 |
|---|---|
| Parsed | 结构解析完成 |
| Validated | 结构验证通过 |
| ParsedWithWarnings | 解析完成但存在警告 |
| Rejected | 无法安全解析 |
| Unsupported | 遇到不支持的格式或版本 |

解析失败与版本不支持必须区分。

如果解析器能够安全保留未知 Attribute，不应仅因为该 Attribute 未被解释就拒绝整个 Class 文件。

---

# 5. Class Model 总体设计

## 5.1 模型目标

Class Model 是 M1 最重要的输出。

它必须忠实表示 Class 文件中存在的结构，不提前混入后续反编译阶段才产生的语义推断结果。

模型需要满足：

1. 保留原始结构。
2. 保留常量池索引。
3. 保留版本信息。
4. 保留原始 Attribute 信息。
5. 支持未知 Attribute。
6. 支持后续语义分析。
7. 支持结构校验。
8. 支持稳定序列化需求的后续扩展。

## 5.2 顶层结构

建议定义：

```rust
pub struct ClassFile {
    pub version: ClassFileVersion,
    pub constant_pool: ConstantPool,
    pub access_flags: ClassAccessFlags,
    pub this_class: ConstantPoolIndex,
    pub super_class: Option<ConstantPoolIndex>,
    pub interfaces: Vec<ConstantPoolIndex>,
    pub fields: Vec<FieldInfo>,
    pub methods: Vec<MethodInfo>,
    pub attributes: Vec<AttributeInfo>,
}
```

说明：

- `super_class` 为 Option，支持 `java.lang.Object` 等特殊情况。
- Constant Pool Index 应采用明确的类型，不能在所有地方直接使用裸 `u16`。
- Access Flags 应使用专门类型封装。
- Field 和 Method 应保留其原始 Attribute 列表。

## 5.3 FieldInfo

```rust
pub struct FieldInfo {
    pub access_flags: u16,
    pub name_index: ConstantPoolIndex,
    pub descriptor_index: ConstantPoolIndex,
    pub attributes: Vec<AttributeInfo>,
}
```

## 5.4 MethodInfo

```rust
pub struct MethodInfo {
    pub access_flags: u16,
    pub name_index: ConstantPoolIndex,
    pub descriptor_index: ConstantPoolIndex,
    pub attributes: Vec<AttributeInfo>,
}
```

Field 和 Method 的共同结构可以在实现中适当抽象，但不应为了代码复用而抹平两者在 JVM 语义和约束上的差异。

## 5.5 Constant Pool

Constant Pool 必须保留：

- Entry 类型。
- 原始索引。
- 交叉引用。
- 双槽占用信息。
- 原始数值。
- UTF-8 数据。
- 解析错误上下文。

不能将常量池简化为一个字符串数组。

具体结构由 JRX-M1-004 定义。

## 5.6 Attribute

Attribute 采用可扩展模型。

```rust
pub struct AttributeInfo {
    pub name_index: ConstantPoolIndex,
    pub declared_length: u32,
    pub kind: AttributeKind,
    pub raw_payload: Vec<u8>,
}
```

该结构仅为初步示意。

正式模型需要解决：

- 已知 Attribute 的类型化表达。
- 未知 Attribute 的原始数据保留。
- Attribute 长度与实际读取长度的一致性。
- 不同 Attribute 所属上下文。
- 不同 Class 版本的适用性。

不应让每一种 Attribute 都退化为无法理解的字节数组。

同时也不应强制解析器必须理解所有未来可能出现的 Attribute。

## 5.7 Code Attribute

Code Attribute 是后续字节码分析的重要基础。

其内容包括：

- `max_stack`
- `max_locals`
- `code_length`
- `code[]`
- `exception_table`
- `attributes`

建议模型：

```rust
pub struct CodeAttribute {
    pub max_stack: u16,
    pub max_locals: u16,
    pub code: Vec<u8>,
    pub exception_table: Vec<ExceptionHandler>,
    pub attributes: Vec<AttributeInfo>,
}
```

具体解析规则由 JRX-M1-007 定义。

---

# 6. 常量池索引与引用模型

## 6.1 索引类型

建议引入强类型索引：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConstantPoolIndex(pub u16);
```

采用强类型可以减少：

- 索引和普通数值混用。
- 错误地将其他结构索引传入常量池。
- 不同常量池引用类型混淆。

## 6.2 索引验证

所有常量池引用都必须验证：

1. 索引是否在合法范围。
2. 是否引用了不可使用的槽位。
3. 引用类型是否符合要求。
4. 关联 Entry 是否存在。
5. Entry 内部引用是否有效。

不能只验证索引小于 `constant_pool_count`。

## 6.3 延迟解析与引用解析

M1 可以采用两种处理策略：

- 解析阶段保存索引和原始 Entry。
- 验证阶段检查引用关系。

不要求解析阶段将所有引用立即转换为字符串或递归对象。

这样可以避免循环引用导致的复杂性，也能保留原始格式关系。

---

# 7. 版本兼容架构

## 7.1 版本感知

Class 文件解析必须是 Version-aware 的。

某些常量类型、Attribute 和访问标志只在特定 Class 文件版本中有效。

因此：

- 不应只根据当前最高版本编写解析器。
- 不应假定所有 Class 文件使用同一组结构规则。
- 不应忽略 Minor Version。
- 不应把未知版本直接当作已知版本解析。

## 7.2 版本能力模型

建议将版本支持能力抽象为：

```rust
pub struct ClassVersionCapabilities {
    pub supports_module_info: bool,
    pub supports_nestmates: bool,
    pub supports_records: bool,
    pub supports_permitted_subclasses: bool,
    pub supports_preview_features: bool,
}
```

该结构仅作为设计示意。

正式实现应以 JVM 规范中的版本适用条件为依据，不应仅依赖固定布尔字段覆盖所有未来特性。

## 7.3 兼容策略

| 场景 | 处理策略 |
|---|---|
| 已支持版本 | 正常解析 |
| 已知但部分能力未实现 | 解析可识别结构并提供诊断 |
| 未知版本 | 明确报告不支持 |
| 未知 Attribute | 保留原始数据 |
| 未知 Constant Pool Tag | 安全拒绝或报告不支持 |
| Preview 版本 | 按版本规则单独判断 |

未知 Constant Pool Tag 不能像未知 Attribute 一样无条件跳过，因为 Constant Pool Entry 的长度和内部引用结构需要依据 Tag 才能正确识别。

---

# 8. 字节码读取边界

## 8.1 M1 的目标

M1 只建立字节码原始结构读取能力。

包括：

- 指令 Opcode 读取。
- 指令长度识别。
- 操作数边界识别。
- 指令偏移量记录。
- `tableswitch` 和 `lookupswitch` 等变长指令的结构读取。
- `wide` 指令处理。
- 指令序列完整性检查。

## 8.2 M1 不负责的内容

以下内容属于 M2 或 M3：

- JVM 操作数栈语义。
- Local Variable 状态推断。
- 类型推断。
- 控制流图构建。
- StackMapTable 的完整验证语义。
- 数据流分析。
- 指令语义归一化。

## 8.3 原始指令模型

建议：

```rust
pub struct RawInstruction {
    pub offset: u32,
    pub opcode: u8,
    pub operands: Vec<u8>,
    pub length: u32,
}
```

正式模型应进一步考虑：

- 指令类型。
- 操作数结构。
- 指令长度。
- 原始字节区间。
- 对齐要求。
- 指令偏移量与 Code 长度的关系。

不能将变长指令错误地当作固定长度指令解析。

---

# 9. 结构校验体系

## 9.1 校验层次

M1 校验分为四层：

| 层次 | 内容 |
|---|---|
| Binary Validation | 输入边界、长度和基本字节结构 |
| Format Validation | Class 文件格式约束 |
| Reference Validation | 常量池索引与引用关系 |
| Structural Validation | Class、Field、Method、Attribute 之间的一致性 |

## 9.2 校验示例

必须验证：

- Magic Number 正确。
- Class 文件版本字段完整。
- Constant Pool Entry 合法。
- 常量池引用有效。
- `this_class` 指向合法 Class Entry。
- `super_class` 满足格式要求。
- Field Name 和 Descriptor 引用类型正确。
- Method Name 和 Descriptor 引用类型正确。
- Attribute 长度一致。
- Code 长度合法。
- Exception Table 边界合法。
- 指令序列没有越过 Code 边界。

## 9.3 与 JVM Bytecode Verification 的边界

Class 格式解析成功不代表 JVM 字节码验证一定通过。

例如：

- 指令编码完整，不代表操作数栈类型正确。
- 跳转目标在 Code 范围内，不代表它一定是合法指令边界。
- StackMapTable 格式正确，不代表类型状态满足 JVM 验证规则。

这些属于后续 JVM 验证与语义分析范畴。

M1 必须明确区分结构合法性和运行时语义合法性。

---

# 10. 安全解析架构

## 10.1 安全目标

Class 文件是外部输入，可能包含恶意构造的数据。

解析器必须将输入视为不可信数据。

核心安全目标：

1. 不发生越界读取。
2. 不发生整数溢出。
3. 不因长度字段导致无限制内存分配。
4. 不因递归结构导致栈溢出。
5. 不执行 Class 文件中的代码。
6. 不自动加载目标 Class。
7. 不触发目标程序静态初始化。
8. 不访问目标程序声明的外部资源。

## 10.2 资源限制

建议建立统一解析预算：

```rust
pub struct ParseLimits {
    pub max_class_file_size: u64,
    pub max_constant_pool_entries: u32,
    pub max_attributes: u32,
    pub max_attribute_length: u64,
    pub max_code_length: u32,
    pub max_total_allocation: u64,
}
```

字段为建议设计，最终默认值应通过真实样本、性能测试和安全测试确定。

不能仅因为 Class 文件格式字段最大值允许，就无条件分配相应内存。

## 10.3 长度安全

解析任何变长数据时必须执行：

1. 读取长度字段。
2. 检查长度是否满足当前上下文约束。
3. 检查长度是否超过剩余输入。
4. 检查长度是否超过资源预算。
5. 使用安全的整数转换。
6. 读取指定区间。
7. 检查实际读取长度。

禁止：

```rust
let data = vec![0u8; declared_length as usize];
```

在没有边界和资源检查的情况下直接根据外部输入长度分配内存。

## 10.4 不执行目标程序

Classveil 的 M1 只解析二进制结构。

禁止通过：

- JVM ClassLoader。
- Java Reflection。
- 动态类加载。
- 目标代码执行。
- 自动运行目标程序。

来获取 Class 文件信息。

---

# 11. 错误与诊断架构

## 11.1 错误分类

建议分类：

| 错误类别 | 示例 |
|---|---|
| InputError | 输入不可读取 |
| MagicError | Magic Number 错误 |
| VersionError | 版本不支持 |
| TruncatedInput | 文件提前结束 |
| ConstantPoolError | 常量池结构错误 |
| ReferenceError | 常量池引用无效 |
| AttributeError | Attribute 解析错误 |
| CodeError | Code 结构错误 |
| InstructionError | 指令编码错误 |
| ResourceLimitError | 超过解析资源限制 |

## 11.2 诊断信息

建议统一诊断结构：

```rust
pub struct ClassDiagnostic {
    pub severity: DiagnosticSeverity,
    pub code: String,
    pub message: String,
    pub byte_offset: Option<u64>,
    pub context: Option<String>,
}
```

正式实现应与 JRX-M0-WF-005 的错误体系对齐。

不能让 Class Parser 自行建立与全局错误体系冲突的错误编码。

## 11.3 错误定位

错误信息应尽可能提供：

- Class 文件偏移量。
- 当前解析阶段。
- 当前结构类型。
- Constant Pool Index。
- Attribute 名称。
- Method 上下文。
- 预期数据长度。
- 实际剩余长度。

例如：

```text
CV-ENG-FMT-001

Class file parsing failed:
Unexpected end of input.

Offset: 0x00000128
Context: MethodInfo / Code Attribute
Expected: 4 bytes
Remaining: 2 bytes
```

---

# 12. 性能与内存架构

## 12.1 设计目标

M1 不要求提前进行复杂性能优化，但必须避免明显低效的实现。

重点：

- 尽量减少不必要的数据复制。
- 大文件采用受控读取。
- 常量池解析避免重复字符串转换。
- Attribute 解析遵循长度边界。
- 指令读取避免逐条分配过多小对象。
- 解析资源预算可配置。

## 12.2 原始数据保留策略

对需要保留原始数据的结构，可以使用：

- 原始字节范围。
- 共享字节缓冲区。
- 有界切片视图。
- 必要时复制的数据。

具体采用哪种方案，由后续实现根据生命周期、安全性和性能进行评估。

不能为了追求零拷贝而引入复杂且难以维护的生命周期设计。

## 12.3 并发边界

M1 首先保证单 Class 解析器的确定性和线程安全使用方式。

多个 Class 文件之间的并行调度由 Application Task Runtime 负责。

单个 Class 内部的解析并行化不属于 M1 的必要目标。

---

# 13. 模块与 Crate 边界

## 13.1 设计原则

M1 的逻辑模块应归属 Core Engine 的 Class File Processing 能力。

不应为了每一个 Parser 创建一个独立 Crate。

建议的逻辑模块：

```text
Class File Processing
    ├── binary
    ├── header
    ├── constant_pool
    ├── structure
    ├── attribute
    ├── code
    ├── bytecode
    ├── validation
    └── diagnostics
```

实际目录和 Crate 名称必须服从 JRX-TECH-002、JRX-TECH-003 已冻结的 Workspace 定义。

## 13.2 模块依赖

```mermaid
flowchart TD
    A[Class File Facade]
    A --> B[Binary Reader]
    A --> C[Header Parser]
    A --> D[Constant Pool]
    A --> E[Structure Parser]
    E --> F[Attribute Parser]
    F --> G[Code Parser]
    G --> H[Bytecode Reader]
    A --> I[Validator]
    I --> J[Diagnostics]
```

模块之间通过明确的数据结构和接口协作。

## 13.3 与其他架构层的关系

| 架构层 | M1 职责 |
|---|---|
| Presentation | 不直接参与解析 |
| Application | 发起解析任务、传递配置 |
| Domain | 使用解析后的领域数据时保持边界 |
| Engine | 实现 Class 文件解析 |
| Infrastructure | 提供输入适配、文件访问等能力 |
| Platform | 提供操作系统基础能力 |

Core Engine 不应该直接依赖 SQLite、Desktop GUI 或文件系统路径。

---

# 14. Core Engine API 设计

## 14.1 核心解析入口

建议定义：

```rust
pub struct ClassParser;

impl ClassParser {
    pub fn parse(
        input: &[u8],
        options: &ParseOptions,
    ) -> Result<ParsedClass, ClassParseError> {
        todo!()
    }
}
```

此代码是接口设计示意，不代表已实现。

## 14.2 ParseOptions

```rust
pub struct ParseOptions {
    pub strict: bool,
    pub limits: ParseLimits,
    pub preserve_unknown_attributes: bool,
    pub parse_bytecode: bool,
}
```

配置应避免过度扩展。

例如：

- `strict`：控制格式错误和警告的处理策略。
- `limits`：限制资源使用。
- `preserve_unknown_attributes`：控制未知 Attribute 的保留策略。
- `parse_bytecode`：控制是否继续解析 Code 内部的指令结构。

如果不解析字节码，仍应保留 Code 的原始字节信息。

## 14.3 解析结果

```rust
pub struct ParsedClass {
    pub class_file: ClassFile,
    pub diagnostics: Vec<ClassDiagnostic>,
}
```

对于格式严重损坏、无法安全构建基本结构的输入，返回错误。

对于能够安全保留但存在未知或暂不支持内容的输入，可以返回带诊断的解析结果。

## 14.4 API 稳定性

M1 阶段 API 主要服务于内部工程模块。

在 Class Model 尚未经过实际样本验证之前，不应承诺外部长期兼容性。

不过必须保证：

- 所有接口职责明确。
- 所有错误类型可识别。
- 不将底层解析状态泄漏到上层。
- 后续 M2 能够稳定使用解析结果。

---

# 15. 测试架构

## 15.1 测试分类

| 测试类型 | 目标 |
|---|---|
| Unit Test | 二进制读取、索引、长度等基础逻辑 |
| Parser Test | 各结构解析正确性 |
| Integration Test | 完整 Class 文件解析 |
| Compatibility Test | 不同 Java 版本 |
| Negative Test | 非法和截断输入 |
| Fuzz Test | 恶意输入和边界组合 |
| Regression Test | 已修复缺陷回归 |
| Performance Test | 解析速度和资源使用 |

## 15.2 测试样本

建议建立独立测试样本分类：

```text
class-test-corpus/
    ├── minimal/
    ├── constants/
    ├── fields/
    ├── methods/
    ├── attributes/
    ├── bytecode/
    ├── modern-java/
    ├── malformed/
    └── regression/
```

测试样本应具有来源和授权记录。

## 15.3 样本覆盖范围

至少覆盖：

- 最小合法 Class。
- 普通类。
- 接口。
- 抽象类。
- Enum。
- Record。
- Module-info。
- 泛型。
- Lambda。
- 注解。
- 内部类。
- 异常处理。
- Switch。
- 多维数组。
- 大型 Constant Pool。
- 大型 Attribute。
- 未知 Attribute。
- 截断文件。
- 非法索引。
- 非法长度。
- 非法指令编码。

测试样本覆盖的 Java 版本应与 M1 版本支持策略一致。

## 15.4 Fuzz Testing

Class Parser 必须预留 Fuzz Testing。

重点输入：

- 随机字节流。
- 随机 Magic。
- 随机版本字段。
- 非法 Constant Pool Tag。
- 超大长度字段。
- 无效引用。
- 嵌套 Attribute。
- 截断 Code。
- 非法 Switch 指令结构。

Fuzz 测试必须验证：

- 不发生 Panic。
- 不发生越界访问。
- 不发生无限循环。
- 不出现不可控内存分配。
- 不执行目标代码。

---

# 16. M1 实施阶段划分

M1 按以下顺序推进：

| 子阶段 | 内容 | 对应规范 |
|---|---|---|
| M1-A | Class 文件处理架构 | M1-001 |
| M1-B | Binary Reader | M1-002 |
| M1-C | Header & Version | M1-003 |
| M1-D | Constant Pool | M1-004 |
| M1-E | Class Structure | M1-005 |
| M1-F | Attributes | M1-006 |
| M1-G | Code & Bytecode | M1-007 |
| M1-H | Validation & Diagnostics | M1-008 |
| M1-I | Testing & Acceptance | M1-009 |

建议实际实现顺序可以根据依赖关系微调，但不得跳过必要的结构约束和安全检查。

---

# 17. M1 完成标准

M1 完成时必须具备：

1. 能够安全读取 Class 文件。
2. 能够解析 Class 文件头和版本。
3. 能够完整解析支持范围内的 Constant Pool。
4. 能够解析 Class、Field、Method。
5. 能够解析支持范围内的标准 Attribute。
6. 能够解析 Code Attribute。
7. 能够读取原始字节码指令结构。
8. 能够执行基础结构验证。
9. 能够保留未知 Attribute。
10. 能够生成结构化诊断。
11. 能够处理非法和恶意构造输入。
12. 能够通过 M1 测试验收。

M1 不要求：

- 恢复 Java 源码。
- 构建完整 CFG。
- 完成 JVM 操作数栈分析。
- 完成类型推断。
- 完成反编译质量评估。

这些由 M2、M3 和 M4 负责。

---

# 18. 后续规范

M1 共规划九篇规范，本篇完成后按以下目录推进：

| 编号 | 名称 | 主要交付 |
|---|---|---|
| JRX-M1-001 | Java Class 文件处理总体架构规范 | 总体架构 |
| JRX-M1-002 | Class 文件二进制读取规范 | Binary Reader |
| JRX-M1-003 | Class 文件头与版本解析规范 | Header Parser |
| JRX-M1-004 | Constant Pool 解析规范 | Constant Pool Model |
| JRX-M1-005 | Class 结构解析规范 | Class/Field/Method Model |
| JRX-M1-006 | Class Attributes 解析规范 | Attribute Model |
| JRX-M1-007 | Code 与字节码读取规范 | Code/Bytecode Model |
| JRX-M1-008 | Class 文件校验与诊断规范 | Validator/Diagnostics |
| JRX-M1-009 | Class Foundation 测试与验收规范 | 测试体系及 M1 验收 |

---

# 19. 架构决策总结

| 决策编号 | 决策内容 |
|---|---|
| M1-ADR-001 | Class 文件解析引擎完全自研 |
| M1-ADR-002 | Class 文件解析与 JVM 语义分析分离 |
| M1-ADR-003 | 采用分阶段解析流水线 |
| M1-ADR-004 | 建立统一 Class Model |
| M1-ADR-005 | Constant Pool 使用强类型索引 |
| M1-ADR-006 | Attribute 采用可扩展模型 |
| M1-ADR-007 | 保留未知 Attribute 原始信息 |
| M1-ADR-008 | 字节码读取与指令语义分析分离 |
| M1-ADR-009 | 结构验证与 JVM 语义验证分离 |
| M1-ADR-010 | 所有外部输入执行资源限制 |
| M1-ADR-011 | 不执行目标 Java 程序 |
| M1-ADR-012 | CLI、Desktop 不直接依赖解析实现细节 |

**最终结论：M1 建立 Classveil 自研 Java Class 文件处理能力。Class Model 是本阶段核心产物，也是 M2 JVM Semantic Foundation 的唯一基础输入之一。**