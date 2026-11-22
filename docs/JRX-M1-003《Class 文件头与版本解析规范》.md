# JRX-M1-003《Class 文件头与版本解析规范》

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M1-003 |
| 文档名称 | Class 文件头与版本解析规范 |
| 所属阶段 | M1 — Java Class Foundation |
| 所属模块 | Core Engine / Class File Processing |
| 核心技术 | Rust |
| 前置规范 | JRX-M1-001、JRX-M1-002 |
| 关联规范 | JRX-CORE-001、JRX-TECH-004、JRX-TECH-005 |
| 后续规范 | JRX-M1-004 ～ JRX-M1-009 |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

Java Class 文件以固定文件头开始。文件头包含：

- Magic Number。
- Minor Version。
- Major Version。

这三个字段决定解析器能否识别文件，以及后续应当采用哪一套 Class 文件格式规则。

Classveil 必须建立独立的文件头与版本解析能力，不能将版本判断分散在 Constant Pool、Attribute 和其他 Parser 中。

## 1.2 建设目标

本规范定义：

1. Class 文件头的数据结构。
2. Magic Number 验证规则。
3. Minor Version 和 Major Version 的解析规则。
4. Class 文件版本与 Java 发布版本的映射。
5. Preview Feature 版本识别。
6. 版本支持能力模型。
7. 不支持版本的处理策略。
8. 版本相关格式特性的识别机制。
9. 文件头解析 API。
10. 版本解析测试与验收标准。

## 1.3 核心原则

| 原则 | 说明 |
|---|---|
| Header First | 文件头必须在其他结构之前解析 |
| Exact Version | 保存原始版本号，不进行有损转换 |
| Version Aware | 后续解析阶段必须能够访问版本上下文 |
| Explicit Support | 区分版本识别和版本完整支持 |
| Preview Aware | 正确识别 Preview Class 文件 |
| Forward Compatible | 对未来版本采用明确的不支持策略 |
| No Guessing | 不通过修改版本号强行解析 |
| Deterministic | 相同文件头得到相同版本判定 |

---

# 2. Class 文件头结构

## 2.1 二进制结构

Class 文件头位于文件最开始的 8 个字节。

```text
ClassFile {
    u4 magic;
    u2 minor_version;
    u2 major_version;
    ...
}
```

字节布局：

```text
Offset  Length  Field
------  ------  ----------------
0x00    4       magic
0x04    2       minor_version
0x06    2       major_version
------  ------  ----------------
Total   8 bytes
```

## 2.2 Magic Number

固定值：

```text
0xCAFEBABE
```

对应字节：

```text
CA FE BA BE
```

验证要求：

- 必须完整读取 4 个字节。
- 必须按照 Big-Endian 解释。
- 必须与标准 Magic Number 精确比较。
- 不允许仅通过文件扩展名识别 Class 文件。
- 不允许在 Magic Number 不匹配时继续进行标准 Class 文件解析。

## 2.3 版本字段

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClassFileVersion {
    pub minor: u16,
    pub major: u16,
}
```

必须保留两个原始字段。

不能仅将版本转换为 Java 版本字符串后丢弃原始数据。

## 2.4 Header 模型

建议定义：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassFileHeader {
    pub magic: u32,
    pub version: ClassFileVersion,
}
```

Header Parser 的输出应包含完整原始文件头信息。

---

# 3. 文件头解析流程

## 3.1 解析流程

```mermaid
flowchart TD
    A[Input Bytes] --> B[Check Minimum Header Length]
    B --> C[Read Magic Number]
    C --> D{Magic Valid?}
    D -->|No| E[Invalid Class File]
    D -->|Yes| F[Read Minor Version]
    F --> G[Read Major Version]
    G --> H[Build ClassFileHeader]
    H --> I[Resolve Version]
    I --> J[Evaluate Support Policy]
    J --> K[Header Parse Result]
```

## 3.2 解析顺序

必须严格遵守：

1. 检查输入是否至少包含 8 字节。
2. 读取 Magic Number。
3. 验证 Magic Number。
4. 读取 Minor Version。
5. 读取 Major Version。
6. 创建 Header。
7. 解析版本信息。
8. 执行版本支持策略判断。

不允许在 Magic Number 验证失败后读取后续 Class 结构。

## 3.3 Header Parser API

建议：

```rust
pub struct ClassHeaderParser;

impl ClassHeaderParser {
    pub fn parse(
        reader: &mut BinaryReader<'_>,
    ) -> Result<ClassFileHeader, HeaderParseError> {
        todo!()
    }
}
```

Header Parser 不负责解析 Constant Pool。

它只负责文件头本身及基础版本识别。

---

# 4. Class 文件版本体系

## 4.1 版本号定义

Class 文件版本由两个字段组成：

```text
minor_version
major_version
```

Major Version 表示主要格式版本。

Minor Version 表示次要版本信息，其含义与具体 Class 文件版本规则有关。

不能将 Minor Version 简单视为普通补丁版本。

## 4.2 Java 版本映射

常见 Java Class 文件 Major Version：

| Java 平台版本 | Major Version |
|---|---:|
| Java 1.1 | 45 |
| Java 1.2 | 46 |
| Java 1.3 | 47 |
| Java 1.4 | 48 |
| Java 5 | 49 |
| Java 6 | 50 |
| Java 7 | 51 |
| Java 8 | 52 |
| Java 9 | 53 |
| Java 10 | 54 |
| Java 11 | 55 |
| Java 12 | 56 |
| Java 13 | 57 |
| Java 14 | 58 |
| Java 15 | 59 |
| Java 16 | 60 |
| Java 17 | 61 |
| Java 18 | 62 |
| Java 19 | 63 |
| Java 20 | 64 |
| Java 21 | 65 |
| Java 22 | 66 |
| Java 23 | 67 |
| Java 24 | 68 |
| Java 25 | 69 |
| Java 26 | 70 |

以上是主要版本映射。正式支持矩阵应以对应版本的 JVM Specification 为准，并通过测试样本校验。

## 4.3 Java 版本转换

对于 Java 5 及之后的常规版本：

\[
JavaVersion = MajorVersion - 44
\]

例如：

\[
69 - 44 = 25
\]

得到 Java 25。

该公式不能无条件用于 Java 1.1 等早期版本。

## 4.4 版本对象

建议：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JavaRelease {
    Java1,
    Java5,
    Java6,
    Java7,
    Java8,
    Java9,
    Java10,
    Java11,
    Java12,
    Java13,
    Java14,
    Java15,
    Java16,
    Java17,
    Java18,
    Java19,
    Java20,
    Java21,
    Java22,
    Java23,
    Java24,
    Java25,
    Java26,
    Unknown(u16),
}
```

该枚举仅表示 Java 平台版本映射的示意。

正式实现应避免使用枚举穷举限制未来版本。原始 Major Version 始终是权威数据。

---

# 5. Minor Version 语义

## 5.1 基本规则

Minor Version 必须独立保留。

对于不同年代的 Class 文件：

- 早期 Class 文件具有不同的次版本使用规则。
- Java 12 起，Minor Version `65535` 用于 Preview Class 文件标识。
- 普通非 Preview Class 文件通常使用 Minor Version `0`。

因此，不得简单将所有非零 Minor Version 都判断为 Preview。

## 5.2 Preview 标识

对于支持 Preview Feature 机制的版本：

```text
minor_version = 65535
```

表示该 Class 文件与对应 Java 版本的 Preview Feature 机制相关。

Preview Class 文件必须与对应 Java 发布版本关联。

不能将某一版本生成的 Preview Class 文件视为下一版本的普通 Class 文件。

## 5.3 Preview 判定

建议：

```rust
pub enum ClassFileVariant {
    Standard,
    Preview,
    LegacyMinorVersion(u16),
}
```

判定逻辑应结合 Major Version：

```rust
pub fn classify_variant(
    version: ClassFileVersion,
) -> ClassFileVariant {
    // 根据正式版本规则判断。
    todo!()
}
```

不得简单采用：

```rust
version.minor == 65535
```

作为不考虑 Major Version 的全局 Preview 判断。

## 5.4 Preview 兼容约束

Preview Class 文件具有以下约束：

1. 必须识别其目标 Java 版本。
2. 不得自动转换为标准 Class 文件。
3. 不得忽略 Preview 标记。
4. 不得仅根据 Major Version 推断其完全兼容。
5. 必须在解析诊断和产品界面中明确显示 Preview 状态。

Classveil 的静态解析器可以识别和分析 Preview Class 文件，但不代表能够执行它们。

---

# 6. 版本识别与版本支持分离

## 6.1 核心概念

必须区分：

**Version Recognition**

解析器能够读取并识别文件头版本号。

**Version Support**

解析器具备对应版本所需的格式结构解析能力。

**Feature Support**

解析器具备某个具体 Class 文件特性的解析能力。

三者不能混为一谈。

例如：

- Classveil 可以识别 Major Version 70。
- 但如果尚未实现 Java 26 新增格式特性，就不能宣称完整支持 Java 26。
- 如果未知 Attribute 能够被保留，仍然可能安全解析其他已知结构。

## 6.2 支持级别

建议：

| 级别 | 名称 | 含义 |
|---|---|---|
| L0 | Recognized | 能够识别文件头 |
| L1 | Header Supported | 能够解析文件头并应用版本规则 |
| L2 | Structure Supported | 能够解析主要 Class 结构 |
| L3 | Feature Supported | 已实现对应版本的格式特性 |
| L4 | Fully Supported | 通过完整版本兼容测试 |

正式产品支持等级必须通过测试结果确定，不能仅凭代码存在某个 Parser 就声明支持。

## 6.3 支持状态

建议定义：

```rust
pub enum VersionSupportStatus {
    Supported,
    PartiallySupported,
    RecognizedOnly,
    Unsupported,
}
```

## 6.4 版本判定结果

```rust
pub struct VersionAssessment {
    pub version: ClassFileVersion,
    pub release: Option<JavaRelease>,
    pub variant: ClassFileVariant,
    pub support: VersionSupportStatus,
    pub diagnostics: Vec<VersionDiagnostic>,
}
```

该结构是架构模型建议。

正式实现应与统一 Diagnostic 体系保持一致。

---

# 7. 版本能力模型

## 7.1 设计目的

不能在每个 Parser 中重复编写：

```rust
if major >= 61 {
    ...
}
```

这种散落式版本判断。

需要建立统一的版本能力模型。

## 7.2 Feature Capability

建议：

```rust
pub enum ClassFileFeature {
    ModuleInfo,
    Nestmates,
    Records,
    PermittedSubclasses,
    PreviewFeatures,
}
```

该列表不是完整的 JVM 特性目录，后续可以随着格式支持范围增加。

## 7.3 Feature Availability

建议：

```rust
pub enum FeatureAvailability {
    Available,
    Unavailable,
    PreviewOnly,
    Unsupported,
}
```

实际实现中，特性适用性应依据规范规定的 Major/Minor Version 条件判断，而不是只使用 Java 发布版本的整数比较。

## 7.4 版本能力查询

建议：

```rust
pub trait VersionCapabilities {
    fn supports(
        &self,
        feature: ClassFileFeature,
    ) -> FeatureAvailability;
}
```

对于简单且稳定的版本映射，优先采用静态数据表或匹配逻辑。

不需要为版本能力模型引入复杂动态插件系统。

## 7.5 能力模型约束

- 所有版本判断集中管理。
- Parser 不直接维护独立版本映射表。
- 未知版本不得默认视为最新版本。
- 新版本能力必须经过测试后开放。
- Feature Availability 必须保留 Unknown/Unsupported 的语义区别。

---

# 8. 版本策略与未来兼容

## 8.1 已知版本

对于已知且受支持的版本：

- 正常解析。
- 应用正确的格式规则。
- 记录原始版本。
- 执行版本对应的结构验证。

## 8.2 已知但部分支持的版本

对于已知版本但部分特性尚未实现：

- 解析能够安全处理的结构。
- 保留未知 Attribute。
- 对未实现的结构提供诊断。
- 不得伪造成功的完整解析状态。

## 8.3 未知 Major Version

对于未来未知版本：

- 保留原始 Major Version。
- 可以提供文件头识别结果。
- 不得自动套用最高已支持版本的全部规则。
- 如果后续结构无法安全识别，应终止完整解析。
- 返回明确的 Unsupported Version 诊断。

## 8.4 未知 Minor Version

对于已知 Major Version 但不符合该版本规则的 Minor Version：

- 必须根据该 Major Version 的正式规范判断。
- 对非法组合报告格式错误。
- 对明确支持的 Preview 组合识别 Preview 状态。
- 不允许将未知 Minor Version 静默归一化为 0。

## 8.5 不进行版本篡改

禁止：

- 修改 Major Version 后重试解析。
- 自动将 Preview Class 标记改为普通版本。
- 删除版本字段以规避解析错误。
- 将不支持版本伪装成已支持版本。

---

# 9. 版本信息在解析流水线中的传递

## 9.1 统一上下文

版本信息必须从 Header Parser 传递到后续 Parser。

建议：

```rust
pub struct ClassParseContext {
    pub version: ClassFileVersion,
    pub variant: ClassFileVariant,
    pub support: VersionSupportStatus,
}
```

## 9.2 流程

```mermaid
flowchart TD
    A[Binary Reader] --> B[Header Parser]
    B --> C[Version Resolver]
    C --> D[Class Parse Context]
    D --> E[Constant Pool Parser]
    D --> F[Structure Parser]
    D --> G[Attribute Parser]
    D --> H[Code Parser]
    E --> I[Class Model]
    F --> I
    G --> I
    H --> I
```

## 9.3 上下文约束

- 所有版本相关 Parser 必须使用同一份版本上下文。
- 不允许每个 Parser 自行猜测版本。
- 不允许上层传入互相矛盾的版本信息。
- 版本上下文应在单次 Class 解析期间保持不可变。

---

# 10. 错误与诊断

## 10.1 错误分类

| 错误 | 说明 |
|---|---|
| InvalidMagic | Magic Number 不正确 |
| TruncatedHeader | 文件头不完整 |
| UnsupportedMajorVersion | Major Version 不支持 |
| InvalidMinorVersion | Minor Version 不合法 |
| UnsupportedPreviewVersion | Preview 版本不支持 |
| UnsupportedVersionFeature | 版本特性未实现 |

## 10.2 错误编码

建议：

| 编码 | 说明 |
|---|---|
| CV-ENG-HDR-001 | Invalid Magic Number |
| CV-ENG-HDR-002 | Truncated Header |
| CV-ENG-HDR-003 | Unsupported Major Version |
| CV-ENG-HDR-004 | Invalid Minor Version |
| CV-ENG-HDR-005 | Unsupported Preview Version |
| CV-ENG-HDR-006 | Unsupported Version Feature |

正式错误登记应并入 JRX-M0-WF-005 的统一错误编码体系。

## 10.3 诊断示例

```text
CV-ENG-HDR-003

Unsupported Class File Version.

Major Version: 71
Minor Version: 0

Recognized: Yes
Supported: No

The file header is valid, but the current parser
does not support this Class File version.
```

Preview 示例：

```text
Class File Version: 69.65535
Java Release: 25
Variant: Preview

The file is identified as a Preview Class File.
Preview-specific compatibility rules apply.
```

---

# 11. Rust API 设计

## 11.1 Header Parser

```rust
pub struct ClassHeaderParser;

impl ClassHeaderParser {
    pub fn parse(
        reader: &mut BinaryReader<'_>,
    ) -> Result<ClassFileHeader, HeaderParseError>;
}
```

## 11.2 Version Resolver

```rust
pub struct ClassVersionResolver;

impl ClassVersionResolver {
    pub fn resolve(
        version: ClassFileVersion,
    ) -> VersionAssessment;
}
```

## 11.3 Header Parse Result

建议：

```rust
pub struct HeaderParseResult {
    pub header: ClassFileHeader,
    pub assessment: VersionAssessment,
}
```

如果后续发现 VersionAssessment 需要在整个解析流程共享，则由 Parse Context 持有，避免在多个模型中重复维护。

## 11.4 API 约束

- Header Parser 不依赖 Application。
- Version Resolver 不依赖 SQLite。
- 不依赖 JVM 或 JDK。
- 不调用外部 Java 命令。
- 不执行目标 Class。
- 不依赖第三方反编译器。

---

# 12. 测试规范

## 12.1 文件头测试

| 测试项 | 输入 | 预期 |
|---|---|---|
| Valid Magic | CAFEBABE | 成功 |
| Invalid Magic | 非 CAFEBABE | 失败 |
| Empty Input | 空输入 | Truncated Header |
| 1–3 Bytes | 不完整 Magic | Truncated Header |
| 4–7 Bytes | 不完整版本字段 | Truncated Header |
| Valid Header | 完整 8 字节 | 成功 |
| Big-Endian | 正确字节顺序 | 版本正确 |
| Reversed Endian | 反向字节顺序 | 不匹配 Magic |

## 12.2 版本测试

必须覆盖：

- Java 8。
- Java 11。
- Java 17。
- Java 21。
- Java 25。
- 当前计划支持的其他版本。
- 未知 Major Version。
- 非法 Minor Version。
- Preview Class。
- 历史版本 Minor Version。

## 12.3 Preview 测试

至少覆盖：

- 普通 Class 文件。
- Preview Class 文件。
- 不同 Major Version 的 Preview 标记。
- Preview 与普通版本混淆的情况。
- 未知版本的 Preview 标记。

测试必须依据目标版本的 JVM 规范定义期望值，不能通过简单的数值比较生成测试结论。

## 12.4 版本映射测试

要求：

- 每个已支持版本都有映射测试。
- 未知版本保留原始 Major Version。
- Java 版本映射不发生偏移错误。
- Preview 状态判断正确。
- 版本能力表与 Parser 实际实现一致。

---

# 13. 实施任务

| 任务 | 内容 | 交付物 |
|---|---|---|
| WF-M1-003-01 | Header Parser | 文件头解析器 |
| WF-M1-003-02 | Magic Validation | Magic 校验 |
| WF-M1-003-03 | Version Model | 版本数据模型 |
| WF-M1-003-04 | Java Version Mapping | Java 版本映射 |
| WF-M1-003-05 | Preview Detection | Preview 判定 |
| WF-M1-003-06 | Version Capability | 版本能力模型 |
| WF-M1-003-07 | Diagnostics | 版本诊断 |
| WF-M1-003-08 | Unit Tests | 单元测试 |
| WF-M1-003-09 | Compatibility Tests | 版本兼容测试 |

---

# 14. 验收标准

## 14.1 功能验收

- [ ] 正确读取 8 字节文件头。
- [ ] 正确验证 Magic Number。
- [ ] 正确读取 Major Version。
- [ ] 正确读取 Minor Version。
- [ ] 保留原始版本字段。
- [ ] 支持 Java 版本映射。
- [ ] 支持 Preview Class 识别。
- [ ] 支持未知版本识别。
- [ ] 支持版本能力判断。
- [ ] 版本上下文能够传递到后续 Parser。

## 14.2 安全验收

- [ ] 不完整文件头不会触发 Panic。
- [ ] 不使用未经验证的索引。
- [ ] 不通过修改版本号规避解析限制。
- [ ] 不自动执行目标程序。
- [ ] 版本不支持时产生明确诊断。

## 14.3 集成验收

- [ ] 与 Binary Reader 集成。
- [ ] 与 Class Model 集成。
- [ ] Constant Pool Parser 可以读取版本上下文。
- [ ] Attribute Parser 可以查询版本能力。
- [ ] 版本诊断与统一错误体系一致。

---

# 15. 架构决策总结

| 决策编号 | 决策内容 |
|---|---|
| M1-ADR-023 | Class 文件头固定为 8 字节结构 |
| M1-ADR-024 | Magic Number 必须精确验证 |
| M1-ADR-025 | 原始 Major/Minor Version 必须保留 |
| M1-ADR-026 | Java 版本映射集中管理 |
| M1-ADR-027 | Preview Class 必须独立识别 |
| M1-ADR-028 | 版本识别与版本支持分离 |
| M1-ADR-029 | 版本能力统一通过 Version Resolver 提供 |
| M1-ADR-030 | 未知版本不得自动套用最新已支持版本 |
| M1-ADR-031 | 不允许通过修改版本号规避解析限制 |
| M1-ADR-032 | 版本上下文在单次解析中保持不可变 |

---

# 16. M1 进度

| 编号 | 规范 | 状态 |
|---|---|---|
| JRX-M1-001 | Java Class 文件处理总体架构规范 | 已生成 |
| JRX-M1-002 | Class 文件二进制读取规范 | 已生成 |
| JRX-M1-003 | Class 文件头与版本解析规范 | 本篇完成 |
| JRX-M1-004 | Constant Pool 解析规范 | 待生成 |
| JRX-M1-005 | Class 结构解析规范 | 待生成 |
| JRX-M1-006 | Class Attributes 解析规范 | 待生成 |
| JRX-M1-007 | Code 与字节码读取规范 | 待生成 |
| JRX-M1-008 | Class 文件校验与诊断规范 | 待生成 |
| JRX-M1-009 | Class Foundation 测试与验收规范 | 待生成 |

**下一篇：JRX-M1-004《Constant Pool 解析规范》。**

重点设计 Constant Pool Entry 类型体系、索引模型、双槽占用、Modified UTF-8、交叉引用解析和版本兼容规则。