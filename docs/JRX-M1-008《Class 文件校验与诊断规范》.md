# JRX-M1-008《Class 文件校验与诊断规范》

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M1-008 |
| 文档名称 | Class 文件校验与诊断规范 |
| 所属阶段 | M1 — Java Class Foundation |
| 所属模块 | Core Engine / Class File Processing |
| 技术栈 | Rust |
| 前置规范 | JRX-M1-001 ～ JRX-M1-007 |
| 关联规范 | JRX-CORE-002、JRX-CORE-003、JRX-TECH-004、JRX-TECH-016 |
| 后续规范 | JRX-M1-009《Class Foundation 测试与验收规范》 |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

Class 文件解析并不等于 Class 文件校验。

解析器负责将二进制数据转换为结构化模型；校验器负责判断结构化模型是否满足 JVM Class 文件规范及 Classveil 自身的数据完整性要求。

例如：

- Constant Pool 中的索引是否有效。
- Class、Field、Method 的引用关系是否正确。
- Attribute 是否出现在允许的 Owner 上。
- Attribute 是否满足长度和重复约束。
- Code 是否具有合法结构。
- 字节码分支是否指向有效指令边界。
- Class 文件版本与所包含结构是否兼容。

如果将这些检查全部放进 Parser，会导致解析和校验耦合，难以支持不同严格程度的分析任务。

因此必须建立独立的 Validator 子系统。

## 1.2 建设目标

本规范定义：

1. Class 文件校验总体架构。
2. 校验阶段与校验流程。
3. Validator 职责划分。
4. Constant Pool 引用校验。
5. Class、Field、Method 结构校验。
6. Attribute 校验。
7. Code 与 Bytecode 校验。
8. Class File Version 兼容性校验。
9. 诊断等级和错误分类。
10. 诊断定位模型。
11. Validation Report。
12. Rust API。
13. 测试与验收要求。

## 1.3 非目标

本篇不负责：

- JVM 字节码执行验证器的完整实现。
- 操作数栈类型状态分析。
- StackMapFrame 完整推导。
- 控制流图构建。
- 数据流分析。
- Java 类型推断。
- 源码级语义验证。
- 反编译结果正确性评估。

这些能力属于后续 M2、M3、M4。

## 1.4 核心原则

| 原则 | 说明 |
|---|---|
| Parsing First | 先完成解析，再执行结构校验 |
| Validation Separation | Parser 与 Validator 分离 |
| Layered Validation | 分层校验，避免职责混杂 |
| Deterministic | 相同输入产生确定结果 |
| Precise Diagnostics | 诊断必须尽可能精确定位 |
| Recoverable | 可恢复问题不应全部中断分析 |
| Strict by Default | 默认严格遵守 Class 文件规范 |
| Configurable | 允许调用方选择校验策略 |
| No Execution | 不执行目标 Java 程序 |

---

# 2. 校验总体架构

## 2.1 架构分层

Class 文件校验分为六个层次：

| 层次 | 校验内容 |
|---|---|
| Binary Validation | 二进制边界、长度和完整性 |
| Constant Pool Validation | 常量池索引、类型和引用 |
| Structure Validation | Class、Field、Method 结构 |
| Attribute Validation | Attribute Owner、长度、版本和约束 |
| Bytecode Validation | Opcode、操作数、指令边界和引用 |
| Cross-Reference Validation | 跨结构引用和一致性 |

其中 Cross-Reference Validation 不是单独的数据格式，而是对多个解析结果之间的关系进行统一检查。

## 2.2 校验总体流程

```mermaid
flowchart TD
    A[Class File Input] --> B[Binary Parsing]
    B --> C{Parsing Successful?}
    C -->|No| D[Parsing Diagnostics]
    C -->|Yes| E[Build Class Model]
    E --> F[Binary Validation]
    F --> G[Constant Pool Validation]
    G --> H[Structure Validation]
    H --> I[Attribute Validation]
    I --> J[Bytecode Validation]
    J --> K[Cross Reference Validation]
    K --> L[Validation Report]
    D --> L
```

## 2.3 Parser 与 Validator 分离

Parser 负责：

- 二进制读取。
- 数据结构构建。
- 原始偏移记录。
- 必要的边界安全检查。
- 不可恢复的格式错误处理。

Validator 负责：

- 模型完整性检查。
- 引用关系检查。
- 规范约束检查。
- 版本兼容检查。
- 字节码结构检查。
- 诊断结果生成。

不能因为某个结构违反规范，就在 Parser 中随意补齐默认值，使其看起来合法。

## 2.4 校验流程中的错误处理

| 情况 | 处理方式 |
|---|---|
| 无法安全读取 | Parser 失败 |
| 结构缺失 | 根据是否影响后续读取决定失败或诊断 |
| 引用索引越界 | Error |
| 引用类型错误 | Error |
| 不支持的版本 | 按策略决定 Error 或 Unsupported |
| 未知 Attribute | 默认保留，不自动判定非法 |
| 非法 Opcode | Error |
| 结构可疑但仍可分析 | Warning |
| 工具自身不支持的检查 | Not Evaluated |

---

# 3. Validation Context

## 3.1 校验上下文

所有 Validator 共享统一上下文：

```rust
pub struct ValidationContext<'a> {
    pub class_file: &'a ClassFile,
    pub version: ClassFileVersion,
    pub options: &'a ValidationOptions,
    pub diagnostics: DiagnosticCollector,
}
```

实际实现应根据所有权模型调整引用生命周期。

## 3.2 ValidationOptions

```rust
pub struct ValidationOptions {
    pub mode: ValidationMode,
    pub validate_constant_pool: bool,
    pub validate_structure: bool,
    pub validate_attributes: bool,
    pub validate_bytecode: bool,
    pub validate_cross_references: bool,
    pub validate_version_compatibility: bool,
}
```

## 3.3 ValidationMode

```rust
pub enum ValidationMode {
    Strict,
    Standard,
    Lenient,
}
```

| 模式 | 行为 |
|---|---|
| Strict | 执行全部已支持的规范检查，规范违规作为 Error |
| Standard | 执行常规检查，保留可恢复诊断 |
| Lenient | 尽可能保留模型并继续检查，不能降低内存和安全约束 |

重要：Lenient 不意味着允许越界读取、整数溢出或无限资源消耗。

安全边界不能通过校验模式关闭。

---

# 4. Validator 总体设计

## 4.1 Validator Trait

```rust
pub trait Validator {
    fn validate(
        &self,
        context: &ValidationContext,
    ) -> ValidationResult;
}
```

建议：

```rust
pub struct ValidationResult {
    pub diagnostics: Vec<Diagnostic>,
    pub status: ValidationStatus,
}
```

## 4.2 Validator 划分

```text
validator/
├── mod.rs
├── context.rs
├── options.rs
├── pipeline.rs
├── result.rs
├── binary_validator.rs
├── constant_pool_validator.rs
├── class_structure_validator.rs
├── field_validator.rs
├── method_validator.rs
├── attribute_validator.rs
├── code_validator.rs
├── bytecode_validator.rs
├── cross_reference_validator.rs
├── version_validator.rs
└── report.rs
```

## 4.3 Validator 依赖关系

```mermaid
flowchart TD
    A[Validation Pipeline] --> B[Binary Validator]
    A --> C[Constant Pool Validator]
    A --> D[Structure Validator]
    A --> E[Attribute Validator]
    A --> F[Code Validator]
    A --> G[Bytecode Validator]
    A --> H[Version Validator]
    A --> I[Cross Reference Validator]
    B --> J[Diagnostic Collector]
    C --> J
    D --> J
    E --> J
    F --> J
    G --> J
    H --> J
    I --> J
    J --> K[Validation Report]
```

---

# 5. Binary Validation

## 5.1 校验范围

Binary Validator 负责检查已经解析的数据是否满足二进制完整性约束。

主要检查：

- 文件 Magic。
- Class 文件头完整性。
- Constant Pool 结构完整性。
- Attribute 长度与实际内容一致。
- Code 长度与实际内容一致。
- 所有解析区域不重叠。
- 所有偏移和长度处于文件有效范围。

## 5.2 Offset 和 Length

对所有区域执行：

\[
end = offset + length
\]

必须使用 checked arithmetic。

```rust
pub fn checked_end(
    offset: u64,
    length: u64,
) -> Result<u64, ValidationError> {
    offset
        .checked_add(length)
        .ok_or(ValidationError::OffsetOverflow)
}
```

必须保证：

\[
end \le file\_length
\]

## 5.3 资源约束

验证过程中不得出现：

- 超出 ParseBudget 的数据分配。
- 未受限的递归 Attribute 解析。
- 无上限的集合增长。
- 未检查的整数转换。

资源预算必须由统一 Parsing Runtime 管理，不能由 Validator 重新建立一套互相冲突的预算体系。

---

# 6. Constant Pool Validation

## 6.1 校验范围

Constant Pool Validator 检查：

1. 索引范围。
2. Entry 类型。
3. Entry 之间的引用。
4. 双槽位 Entry。
5. 名称和描述符引用。
6. Bootstrap Method 关联。
7. 版本兼容性。

## 6.2 索引校验

Constant Pool 索引必须满足 JVM 规范定义的范围。

注意：

- 索引 0 不是普通 Constant Pool Entry。
- long 和 double 占用两个 Constant Pool 索引位置。
- 第二个槽位不能被当作独立 Entry 使用。
- 索引不能指向不存在的 Entry。

## 6.3 引用类型校验

| 引用来源 | 目标类型 |
|---|---|
| Class.name_index | CONSTANT_Utf8 |
| String.string_index | CONSTANT_Utf8 |
| Fieldref.class_index | CONSTANT_Class |
| Fieldref.name_and_type_index | CONSTANT_NameAndType |
| Methodref.class_index | CONSTANT_Class |
| Methodref.name_and_type_index | CONSTANT_NameAndType |
| NameAndType.name_index | CONSTANT_Utf8 |
| NameAndType.descriptor_index | CONSTANT_Utf8 |
| MethodHandle.reference_index | 与 reference_kind 对应的引用类型 |
| MethodType.descriptor_index | CONSTANT_Utf8 |
| Dynamic.name_and_type_index | CONSTANT_NameAndType |
| InvokeDynamic.name_and_type_index | CONSTANT_NameAndType |
| Module.name_index | CONSTANT_Utf8 |
| Package.name_index | CONSTANT_Utf8 |

## 6.4 MethodHandle 校验

`reference_kind` 必须处于 JVM 规范定义的合法范围。

引用类型必须与 reference_kind 相匹配。

对于：

- REF_getField
- REF_getStatic
- REF_putField
- REF_putStatic
- REF_invokeVirtual
- REF_invokeStatic
- REF_invokeSpecial
- REF_newInvokeSpecial
- REF_invokeInterface

必须根据规范检查对应的 Fieldref、Methodref 或 InterfaceMethodref 类型，以及相关版本约束。

不能仅检查索引是否存在。

## 6.5 BootstrapMethods 校验

当 Constant Pool 中存在 Dynamic 或 InvokeDynamic Entry 时：

- 必须存在对应 BootstrapMethods Attribute。
- bootstrap_method_attr_index 必须在有效范围内。
- bootstrap_method_ref 必须指向合法 MethodHandle。
- bootstrap_arguments 中每个索引必须指向规范允许的常量类型。

Bootstrap Method 的实际执行语义不属于 M1。

---

# 7. Class Structure Validation

## 7.1 Class 基本字段

检查：

- this_class 必须指向 CONSTANT_Class。
- super_class 必须符合规范。
- interfaces 中每个索引必须指向 CONSTANT_Class。
- interfaces 不得出现非法重复项。
- Class 名称必须符合相应名称约束。

对于 `java.lang.Object`、Module Class 等特殊情况，必须按照 JVM 规范进行条件校验，不能简单要求所有 Class 都有父类。

## 7.2 Access Flags

Class Access Flags 必须满足：

- 只包含当前版本和上下文允许的标志。
- 不能存在互相冲突的标志组合。
- Interface、Annotation、Enum、Module 等特殊类型满足各自约束。

Field 和 Method Access Flags 必须使用对应上下文的合法标志集合。

不能用一个通用 Access Flags Validator 处理所有结构。

## 7.3 Field 校验

检查：

- name_index。
- descriptor_index。
- Access Flags。
- ConstantValue 与字段类型关系。
- Signature 格式。
- 属性重复限制。
- 字段名称和描述符的合法性。

## 7.4 Method 校验

检查：

- name_index。
- descriptor_index。
- Access Flags。
- Code Attribute 存在性。
- Abstract 与 Native 方法不能具有 Code。
- 方法描述符格式。
- 参数槽位数量。
- 特殊方法命名和返回类型约束。
- MethodParameters 等属性的合法性。

`<init>` 和 `<clinit>` 必须分别按 JVM 规范检查。

## 7.5 名称和描述符

应建立统一 Descriptor Parser。

支持：

- Field Descriptor。
- Method Descriptor。
- Array Type。
- Object Type。
- Primitive Type。
- Return Type。
- 参数槽位数量计算。

建议独立模块：

```text
descriptor/
├── parser.rs
├── field_descriptor.rs
├── method_descriptor.rs
├── type_descriptor.rs
└── validator.rs
```

Descriptor Parser 是 M1 的结构基础，不负责 Java 泛型语义推断。

---

# 8. Attribute Validation

## 8.1 通用校验

所有 Attribute 必须检查：

- name_index 合法。
- name_index 指向 CONSTANT_Utf8。
- attribute_length 与实际区域匹配。
- Owner 合法。
- 版本兼容。
- 重复约束。
- 属性内容完整性。

## 8.2 Owner 校验

| Attribute | Owner |
|---|---|
| ConstantValue | Field |
| Code | Method |
| StackMapTable | Code |
| Exceptions | Method |
| InnerClasses | Class |
| EnclosingMethod | Class |
| Synthetic | Class / Field / Method |
| Deprecated | Class / Field / Method |
| Signature | Class / Field / Method / RecordComponent |
| SourceFile | Class |
| LineNumberTable | Code |
| LocalVariableTable | Code |
| LocalVariableTypeTable | Code |
| BootstrapMethods | Class |
| MethodParameters | Method |
| RuntimeVisibleAnnotations | Class / Field / Method / RecordComponent |
| RuntimeInvisibleAnnotations | Class / Field / Method / RecordComponent |
| RuntimeVisibleParameterAnnotations | Method |
| RuntimeInvisibleParameterAnnotations | Method |
| AnnotationDefault | Method |
| RuntimeVisibleTypeAnnotations | 按目标类型约束 |
| RuntimeInvisibleTypeAnnotations | 按目标类型约束 |
| Record | Class |
| PermittedSubclasses | Class |
| Module | Class |
| ModulePackages | Class |
| ModuleMainClass | Class |

实际实现必须根据 JVMS 版本和属性定义维护权威表。

不能仅根据属性名称推断其 Owner。

## 8.3 重复约束

Attribute 重复约束必须逐项维护。

建议：

```rust
pub enum AttributeMultiplicity {
    ExactlyOne,
    ZeroOrOne,
    ZeroOrMore,
}
```

但不能简单把所有属性都归入同一默认规则。

例如：

- Code：普通具体方法通常需要且只能有一个。
- ConstantValue：Field 上最多一个。
- SourceFile：Class 上最多一个。
- LineNumberTable：Code 中允许多个。
- LocalVariableTable：Code 中允许多个。

## 8.4 Unknown Attribute

未知 Attribute：

- 不应仅因名称未知而判定为非法。
- 必须保留原始内容。
- 必须记录 Owner。
- 必须记录文件偏移。
- 不应假定能够校验其内部语义。

如果未知 Attribute 的外层长度和二进制边界合法，可以继续处理其他结构。

## 8.5 Attribute 版本校验

Attribute 必须根据其引入版本和适用范围执行检查。

例如：

- StackMapTable。
- BootstrapMethods。
- MethodParameters。
- Module。
- NestHost。
- NestMembers。
- Record。
- PermittedSubclasses。

对于版本较新的属性，不能简单使用“属性已识别”替代版本合法性判断。

---

# 9. Code Validation

## 9.1 Code 基础约束

检查：

- Code Attribute 长度。
- code_length。
- max_stack。
- max_locals。
- 原始字节码完整性。
- 指令序列完整性。
- Exception Table。
- 嵌套 Attribute。

## 9.2 指令边界

建立 Instruction Boundary Map 后检查：

\[
InstructionEnd_i = InstructionStart_{i+1}
\]

最终：

\[
InstructionEnd_{last} = code\_length
\]

不能存在：

- 指令重叠。
- 指令间空洞。
- 指令越界。
- 未消费的字节码。
- 不完整操作数。

## 9.3 Branch Target

所有 Branch Target 必须：

- 位于 Code 范围内。
- 对应真实指令起始位置。
- 不指向指令操作数中间。
- 不指向 Code 末尾。

## 9.4 Switch

检查：

- Padding。
- Default Offset。
- Case Offset。
- low/high。
- npairs。
- Match 排序。
- 所有跳转目标。

## 9.5 Exception Table

检查：

\[
0 \le start\_pc < end\_pc \le code\_length
\]

同时：

- start_pc 是指令边界。
- end_pc 是指令边界或 code_length。
- handler_pc 是指令边界。
- catch_type 为 0 或有效的 Class Entry。

## 9.6 Local Variable Index

M1 可以进行基础范围检查：

- 显式 local variable index 是否处于 max_locals 可表示范围。
- wide 指令索引是否处于合法范围。
- long/double 等双槽位访问是否满足槽位边界要求。

更完整的类型和执行状态检查留给 M2。

---

# 10. Version Compatibility Validation

## 10.1 版本模型

ClassFileVersion：

```rust
pub struct ClassFileVersion {
    pub minor_version: u16,
    pub major_version: u16,
}
```

Validator 必须以版本模型作为上下文。

## 10.2 校验内容

- Class File Major Version。
- Minor Version。
- Preview Feature 标识。
- Constant Pool Tag 的引入版本。
- Attribute 的引入版本。
- Opcode 的引入版本或适用限制。
- Access Flags 的版本约束。
- Module、Nest、Record、Sealed Class 等相关结构。

## 10.3 Preview Version

对于 Preview Class：

- 需要结合对应 Major Version 判断。
- 需要识别 Preview Minor Version 的特殊取值。
- 不得将普通 Minor Version 与 Preview Minor Version 混为一谈。
- 记录 Preview 状态。

是否允许继续分析由 ValidationOptions 决定。

## 10.4 版本检查结果

```rust
pub enum CompatibilityStatus {
    Compatible,
    Incompatible,
    Unsupported,
    Unknown,
}
```

说明：

- Compatible：已知符合版本约束。
- Incompatible：明确违反规范。
- Unsupported：Classveil 当前不支持对应版本或结构。
- Unknown：现有信息不足以判断。

不能将 Unsupported 自动转换为 Incompatible。

---

# 11. 诊断体系

## 11.1 诊断等级

```rust
pub enum DiagnosticSeverity {
    Fatal,
    Error,
    Warning,
    Info,
    Hint,
}
```

| 等级 | 说明 |
|---|---|
| Fatal | 无法安全继续当前解析或校验流程 |
| Error | 明确违反 Class 文件规范 |
| Warning | 可疑或存在兼容性风险 |
| Info | 有助于理解文件结构的信息 |
| Hint | 可选的后续处理建议 |

Fatal 和 Error 必须严格区分。

Fatal 表示当前任务无法继续安全执行；Error 表示发现规范违规，但其他部分可能仍可继续检查。

## 11.2 Diagnostic 模型

```rust
pub struct Diagnostic {
    pub code: DiagnosticCode,
    pub severity: DiagnosticSeverity,
    pub category: DiagnosticCategory,
    pub message: String,
    pub location: Option<DiagnosticLocation>,
    pub related_locations: Vec<DiagnosticLocation>,
    pub help: Option<String>,
}
```

## 11.3 DiagnosticCategory

```rust
pub enum DiagnosticCategory {
    BinaryFormat,
    ConstantPool,
    ClassStructure,
    Field,
    Method,
    Attribute,
    Bytecode,
    VersionCompatibility,
    CrossReference,
    ResourceLimit,
    UnsupportedFeature,
}
```

## 11.4 DiagnosticLocation

```rust
pub struct DiagnosticLocation {
    pub file_offset: Option<u64>,
    pub code_offset: Option<CodeOffset>,
    pub constant_pool_index: Option<CpIndex>,
    pub attribute_name: Option<String>,
    pub method_index: Option<u16>,
    pub field_index: Option<u16>,
    pub instruction_index: Option<u32>,
}
```

不能要求每个诊断都必须具有所有定位字段。

根据诊断来源填充必要信息即可。

## 11.5 Related Locations

某些错误需要关联多个位置。

例如：

- 一个 Constant Pool Entry 引用另一个非法 Entry。
- BootstrapMethods 中的索引指向不存在的 Bootstrap Method。
- Branch Target 指向另一条指令的操作数区域。
- Method Descriptor 与其他结构不一致。

Related Locations 用于表达关联关系。

---

# 12. Diagnostic Collector

## 12.1 统一收集器

```rust
pub struct DiagnosticCollector {
    diagnostics: Vec<Diagnostic>,
}
```

接口建议：

```rust
impl DiagnosticCollector {
    pub fn push(&mut self, diagnostic: Diagnostic);

    pub fn has_fatal(&self) -> bool;

    pub fn has_errors(&self) -> bool;

    pub fn len(&self) -> usize;

    pub fn is_empty(&self) -> bool;
}
```

## 12.2 确定性排序

报告中的诊断建议按照以下优先级排序：

1. 文件偏移。
2. 诊断等级。
3. 诊断类别。
4. 诊断代码。

相同输入必须生成稳定的诊断顺序。

## 12.3 去重

允许对完全相同的诊断进行去重，但必须保留不同定位的信息。

不能因为诊断代码相同就将不同位置的错误合并。

---

# 13. Validation Report

## 13.1 报告模型

```rust
pub struct ValidationReport {
    pub status: ValidationStatus,
    pub diagnostics: Vec<Diagnostic>,
    pub summary: ValidationSummary,
    pub compatibility: CompatibilityStatus,
}
```

## 13.2 ValidationStatus

```rust
pub enum ValidationStatus {
    Passed,
    PassedWithWarnings,
    Failed,
    Incomplete,
}
```

| 状态 | 条件 |
|---|---|
| Passed | 所有已执行检查通过 |
| PassedWithWarnings | 无 Error，但存在 Warning |
| Failed | 存在 Fatal 或 Error |
| Incomplete | 部分检查无法执行或未完成 |

如果某项检查未启用，不能将其视为已经通过。

## 13.3 ValidationSummary

```rust
pub struct ValidationSummary {
    pub files_checked: u32,
    pub classes_checked: u32,
    pub errors: u32,
    pub warnings: u32,
    pub infos: u32,
    pub hints: u32,
    pub checks_completed: u32,
    pub checks_skipped: u32,
}
```

对于单 Class 验证，相关计数可以为 1。

对于后续 JAR 批量分析，报告可以扩展为多 Class 汇总。

## 13.4 报告示例

```json
{
  "status": "Failed",
  "compatibility": "Compatible",
  "summary": {
    "classes_checked": 1,
    "errors": 1,
    "warnings": 2,
    "checks_completed": 8,
    "checks_skipped": 0
  },
  "diagnostics": [
    {
      "code": "CV-ENG-CODE-008",
      "severity": "Error",
      "category": "Bytecode",
      "message": "Branch target does not point to an instruction boundary",
      "location": {
        "code_offset": 12,
        "method_index": 2
      }
    }
  ]
}
```

该 JSON 为报告结构示意，实际序列化字段应由正式模型统一定义。

---

# 14. 错误编码规范

## 14.1 编码格式

统一建议：

`CV-{SUBSYSTEM}-{CATEGORY}-{NUMBER}`

## 14.2 校验错误编码

| 编码 | 说明 |
|---|---|
| CV-VAL-BIN-001 | Invalid Binary Region |
| CV-VAL-BIN-002 | Length Mismatch |
| CV-VAL-BIN-003 | Offset Overflow |
| CV-VAL-CP-001 | Invalid Constant Pool Index |
| CV-VAL-CP-002 | Invalid Constant Pool Entry Type |
| CV-VAL-CP-003 | Invalid Constant Pool Reference |
| CV-VAL-CP-004 | Invalid Bootstrap Method Reference |
| CV-VAL-CLS-001 | Invalid This Class |
| CV-VAL-CLS-002 | Invalid Super Class |
| CV-VAL-CLS-003 | Invalid Interface Reference |
| CV-VAL-CLS-004 | Invalid Access Flags |
| CV-VAL-FLD-001 | Invalid Field Name |
| CV-VAL-FLD-002 | Invalid Field Descriptor |
| CV-VAL-MTH-001 | Invalid Method Descriptor |
| CV-VAL-MTH-002 | Invalid Code Attribute Presence |
| CV-VAL-ATT-001 | Invalid Attribute Owner |
| CV-VAL-ATT-002 | Duplicate Attribute |
| CV-VAL-ATT-003 | Invalid Attribute Version |
| CV-VAL-CODE-001 | Invalid Code Structure |
| CV-VAL-CODE-002 | Invalid Instruction Boundary |
| CV-VAL-CODE-003 | Invalid Branch Target |
| CV-VAL-CODE-004 | Invalid Exception Table |
| CV-VAL-VER-001 | Unsupported Class Version |
| CV-VAL-VER-002 | Invalid Version Feature Combination |

## 14.3 错误体系关系

M1-008 负责定义校验错误的语义分类。

JRX-TECH-005 和 JRX-TECH-016 负责统一错误数据交换及日志诊断集成。

不得在不同模块重复定义互相冲突的错误编码。

---

# 15. Rust API 设计

## 15.1 Validation Service

```rust
pub struct ClassValidator {
    validators: Vec<Box<dyn Validator>>,
}

impl ClassValidator {
    pub fn validate(
        &self,
        class_file: &ClassFile,
        options: &ValidationOptions,
    ) -> ValidationReport {
        todo!()
    }
}
```

## 15.2 Validation Pipeline

```rust
pub struct ValidationPipeline {
    stages: Vec<ValidationStage>,
}
```

```rust
pub enum ValidationStage {
    Binary,
    ConstantPool,
    Structure,
    Attributes,
    Code,
    Bytecode,
    CrossReference,
    Version,
}
```

阶段之间需要显式依赖关系。

例如：

- Constant Pool Validation 依赖 Constant Pool Parsing。
- Attribute Validation 依赖 Attribute Parsing。
- Bytecode Validation 依赖 Instruction Decoding。
- Cross Reference Validation 依赖前序结构建立。

## 15.3 校验接口

```rust
pub trait ClassValidationService {
    fn validate(
        &self,
        class_file: &ClassFile,
        options: &ValidationOptions,
    ) -> Result<ValidationReport, ValidationExecutionError>;
}
```

注意区分：

- `ValidationReport`：Class 文件校验结论。
- `ValidationExecutionError`：校验器自身无法正常执行。

不能将工具内部异常错误伪装成 Class 文件格式错误。

---

# 16. 安全与健壮性

## 16.1 安全要求

所有校验过程必须：

- 不执行目标代码。
- 不加载目标 Class 到 JVM。
- 不依赖目标环境。
- 不访问目标程序外部资源。
- 不触发网络请求。
- 不进行无边界内存分配。
- 不允许恶意输入导致无限循环。

## 16.2 恶意输入防护

重点处理：

- 巨大 Constant Pool。
- 超长 Attribute。
- 嵌套结构异常。
- 非法索引循环引用。
- 超大 Switch。
- 非法分支目标。
- 非法 Descriptor。
- 恶意构造的 BootstrapMethods。
- 极端数量的诊断结果。

## 16.3 诊断数量限制

必须设置最大诊断数量。

达到上限时：

- 保留已收集诊断。
- 生成诊断截断提示。
- 不允许无限增长。

## 16.4 确定性

相同输入、相同版本支持范围、相同 ValidationOptions 应产生：

- 相同校验状态。
- 相同诊断集合。
- 相同诊断顺序。
- 相同报告摘要。

---

# 17. 测试规范

## 17.1 Constant Pool 测试

- 非法索引。
- 错误 Entry 类型。
- 双槽位错误引用。
- MethodHandle 非法引用。
- Bootstrap Method 越界。
- Dynamic/InvokeDynamic 引用不完整。

## 17.2 Structure 测试

- 非法 this_class。
- 非法 super_class。
- 非法 interfaces。
- 非法 Access Flags。
- 非法 Field Descriptor。
- 非法 Method Descriptor。
- 非法特殊方法声明。
- Code Attribute 缺失或重复。

## 17.3 Attribute 测试

- 非法 Owner。
- 非法长度。
- 重复属性。
- 未知属性。
- 不支持的版本属性。
- 非法嵌套属性。
- 属性引用越界。

## 17.4 Bytecode 测试

- 非法 Opcode。
- 指令截断。
- 非法 Switch。
- 非法 Wide。
- 非法 Branch Target。
- 非法 Exception Table。
- 非法 Constant Pool 引用。

## 17.5 报告测试

- Passed。
- PassedWithWarnings。
- Failed。
- Incomplete。
- 诊断排序。
- 诊断定位。
- 诊断数量限制。
- JSON 序列化。
- 相同输入的确定性。

## 17.6 差分测试

允许使用以下成熟反编译器和解析器进行测试对照：

- ASM。
- CFR。
- Vineflower。
- Procyon。
- FernFlower。

它们只作为测试参考，不进入 Classveil 正式运行时依赖。

对照时必须区分：

- Class 文件解析能力。
- Class 文件规范校验能力。
- 字节码语义验证能力。
- 反编译能力。

不同工具的错误恢复策略可能不同，不能直接把工具输出差异判定为 Classveil 错误。

---

# 18. 实施任务

| 任务 | 内容 | 交付物 |
|---|---|---|
| WF-M1-008-01 | Validation Context | 校验上下文 |
| WF-M1-008-02 | Validation Options | 校验策略 |
| WF-M1-008-03 | Validator Pipeline | 校验流水线 |
| WF-M1-008-04 | Constant Pool Validator | 常量池校验器 |
| WF-M1-008-05 | Structure Validator | 结构校验器 |
| WF-M1-008-06 | Descriptor Validator | 描述符校验器 |
| WF-M1-008-07 | Attribute Validator | 属性校验器 |
| WF-M1-008-08 | Code Validator | Code 校验器 |
| WF-M1-008-09 | Version Validator | 版本校验器 |
| WF-M1-008-10 | Diagnostic Collector | 诊断收集器 |
| WF-M1-008-11 | Validation Report | 校验报告 |
| WF-M1-008-12 | Test & Fuzz | 校验测试与 Fuzz |

---

# 19. 验收标准

## 19.1 架构验收

- [ ] Parser 和 Validator 完全分离。
- [ ] Validator 统一使用 ValidationContext。
- [ ] 校验流程具备明确阶段划分。
- [ ] 各 Validator 职责清晰。
- [ ] 诊断统一收集。
- [ ] 校验结果统一输出。

## 19.2 功能验收

- [ ] Constant Pool 引用完整校验。
- [ ] Class 结构完整校验。
- [ ] Field 结构校验。
- [ ] Method 结构校验。
- [ ] Descriptor 校验。
- [ ] Attribute Owner 校验。
- [ ] Attribute 重复约束校验。
- [ ] Code 结构校验。
- [ ] Branch Target 校验。
- [ ] Exception Table 校验。
- [ ] 版本兼容性校验。
- [ ] Cross Reference 校验。

## 19.3 诊断验收

- [ ] Fatal、Error、Warning、Info、Hint 分级。
- [ ] 诊断具有稳定编码。
- [ ] 诊断支持文件偏移定位。
- [ ] 诊断支持 Code Offset 定位。
- [ ] 诊断支持关联位置。
- [ ] 诊断排序确定。
- [ ] 诊断数量受限。
- [ ] Validation Report 支持序列化。

## 19.4 安全验收

- [ ] 无目标代码执行。
- [ ] 无无界资源分配。
- [ ] 无整数溢出。
- [ ] 无越界读取。
- [ ] 恶意输入不会导致 Panic。
- [ ] Lenient 模式不会绕过安全限制。

---

# 20. 架构决策总结

| 决策编号 | 决策内容 |
|---|---|
| M1-ADR-080 | Parser 与 Validator 必须分离 |
| M1-ADR-081 | Class 校验采用分层 Validator 架构 |
| M1-ADR-082 | 所有 Validator 共享统一 ValidationContext |
| M1-ADR-083 | 校验模式分为 Strict、Standard、Lenient |
| M1-ADR-084 | 资源安全限制不允许被校验模式关闭 |
| M1-ADR-085 | Constant Pool 引用必须进行类型级验证 |
| M1-ADR-086 | Attribute 校验必须考虑 Owner、版本和重复约束 |
| M1-ADR-087 | Bytecode 校验依赖 Instruction Boundary Map |
| M1-ADR-088 | 版本兼容性与工具支持能力分别表达 |
| M1-ADR-089 | Diagnostic 使用统一结构和等级 |
| M1-ADR-090 | Validation Report 是校验结果的标准输出 |
| M1-ADR-091 | Unsupported 不等于 Incompatible |
| M1-ADR-092 | 校验过程不得执行目标 Java 程序 |

---

# 21. M1 进度

| 编号 | 规范 | 状态 |
|---|---|---|
| JRX-M1-001 | Java Class 文件处理总体架构规范 | 已生成 |
| JRX-M1-002 | Class 文件二进制读取规范 | 已生成 |
| JRX-M1-003 | Class 文件头与版本解析规范 | 已生成 |
| JRX-M1-004 | Constant Pool 解析规范 | 已生成 |
| JRX-M1-005 | Class 结构解析规范 | 已生成 |
| JRX-M1-006 | Class Attributes 解析规范 | 已生成 |
| JRX-M1-007 | Code 与字节码读取规范 | 已生成 |
| JRX-M1-008 | Class 文件校验与诊断规范 | 本篇完成 |
| JRX-M1-009 | Class Foundation 测试与验收规范 | 待生成 |

**下一篇：JRX-M1-009《Class Foundation 测试与验收规范》。**

这是 M1 最后一篇规范，将统一前八篇的测试体系、测试数据集、JVM 规范对照、差分测试、Fuzz、性能基线和里程碑验收。

完成后 M1 九篇规范全部结束，进入 M1 工程实施与验收。