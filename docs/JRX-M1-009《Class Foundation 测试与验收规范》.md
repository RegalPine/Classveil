# JRX-M1-009《Class Foundation 测试与验收规范》

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M1-009 |
| 文档名称 | Class Foundation 测试与验收规范 |
| 所属阶段 | M1 — Java Class Foundation |
| 所属模块 | Core Engine / Class File Processing |
| 技术栈 | Rust |
| 前置规范 | JRX-M1-001 ～ JRX-M1-008 |
| 关联规范 | JRX-TECH-017《Testing Architecture》 |
| 后续阶段 | M2 — JVM Semantic Foundation |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

M1 是 Classveil 核心引擎的第一个工程里程碑。

M1 的目标不是实现完整反编译能力，而是建立可靠的 Java Class 文件基础设施，使系统能够：

1. 读取 Java Class 文件。
2. 解析 Class 文件头和版本。
3. 解析 Constant Pool。
4. 解析 Class、Field、Method 结构。
5. 解析标准和未知 Attribute。
6. 解析 Code Attribute。
7. 识别 JVM 字节码指令。
8. 建立指令边界。
9. 校验 Class 文件结构。
10. 输出准确、可定位的诊断信息。

这些能力必须经过系统化测试，而不能仅依靠少量手工构造的 Class 文件证明可用。

## 1.2 测试目标

建立覆盖以下维度的测试体系：

- 功能正确性。
- 二进制解析正确性。
- JVM 规范符合性。
- 版本兼容性。
- 边界条件。
- 错误恢复。
- 安全性。
- 性能。
- 确定性。
- 跨平台一致性。

## 1.3 M1 验收原则

| 原则 | 说明 |
|---|---|
| Specification Driven | 以 JVM 规范作为主要依据 |
| Testable Requirements | 每项核心要求必须可以测试 |
| Reproducible | 测试可以重复执行 |
| Regression Protected | 修复问题必须增加回归测试 |
| Differential Verification | 使用独立工具辅助交叉验证 |
| Security First | 恶意输入必须受到资源和边界限制 |
| No False Completion | 未执行的测试不得标记通过 |

---

# 2. M1 测试范围

## 2.1 测试对象

| 对象 | 测试内容 |
|---|---|
| BinaryReader | 字节读取、偏移、边界和长度 |
| Class Header | Magic、Major、Minor |
| Constant Pool | Tag、Entry、引用关系 |
| Class Structure | Class、Field、Method |
| Attributes | 标准属性和未知属性 |
| Code Attribute | Code 结构及嵌套属性 |
| Bytecode Reader | 原始指令读取 |
| Instruction Decoder | Opcode 和操作数解析 |
| Switch Decoder | tableswitch、lookupswitch |
| Wide Decoder | wide 指令 |
| Exception Table | 异常处理表 |
| Validator | 分层结构校验 |
| Diagnostic | 错误编码、等级、定位 |
| Validation Report | 校验状态和统计 |

## 2.2 非测试目标

M1 不验收：

- 完整 JVM 执行语义。
- 操作数栈类型模拟。
- 完整 StackMapFrame 推导。
- CFG 构建。
- 数据流分析。
- 类型推断。
- Java AST。
- Java 源码恢复质量。

这些属于后续里程碑。

## 2.3 测试边界

M1 允许测试使用 JDK 或其他 Java 工具生成测试 Class 文件，但正式产品运行时不依赖 JDK/JVM。

测试环境中的外部工具不得成为正式运行时依赖。

---

# 3. 测试架构

## 3.1 测试分层

| 层级 | 测试类型 | 目标 |
|---|---|---|
| T1 | Unit Test | 单个解析器和模型 |
| T2 | Component Test | 多个模块协作 |
| T3 | Integration Test | 完整 Class 文件解析 |
| T4 | Specification Test | JVM 规范符合性 |
| T5 | Differential Test | 独立工具交叉对照 |
| T6 | Fuzz Test | 非结构化和恶意输入 |
| T7 | Performance Test | 时间、内存和吞吐 |
| T8 | Regression Test | 已知问题不再复现 |

## 3.2 测试流程

```mermaid
flowchart TD
    A[Source Requirements] --> B[Test Case Design]
    B --> C[Unit Tests]
    C --> D[Component Tests]
    D --> E[Integration Tests]
    E --> F[Specification Tests]
    F --> G[Differential Tests]
    G --> H[Fuzz Tests]
    H --> I[Performance Tests]
    I --> J[Regression Tests]
    J --> K[M1 Acceptance]
```

## 3.3 测试职责

- Unit Test：验证独立函数和数据结构。
- Component Test：验证 Parser、Decoder、Validator 的协作。
- Integration Test：验证完整 Class 文件处理。
- Specification Test：验证 JVM 规范要求。
- Differential Test：发现不同实现之间的差异。
- Fuzz Test：发现崩溃、越界和异常资源消耗。
- Performance Test：建立可重复的性能基线。
- Regression Test：固化已修复缺陷。

---

# 4. 测试数据体系

## 4.1 测试数据来源

测试数据应由以下来源构成：

1. 手工构造的二进制测试样本。
2. Rust 单元测试生成的最小 Class 文件。
3. Java 编译器生成的标准 Class 文件。
4. 不同 Java 版本编译器生成的 Class 文件。
5. 开源项目中合法的 Class 文件样本。
6. 人工构造的非法 Class 文件。
7. Fuzz 生成的变异样本。
8. 已知工具或解析器报告过问题的回归样本。

## 4.2 测试数据分层

| 数据集 | 内容 | 用途 |
|---|---|---|
| DS-001 | 最小合法 Class | 基础解析 |
| DS-002 | 常见 Java Class | 标准结构 |
| DS-003 | Constant Pool 边界 | 常量池测试 |
| DS-004 | Attribute 集合 | 属性测试 |
| DS-005 | Bytecode 指令集合 | 指令解码 |
| DS-006 | Switch 与 Wide | 变长指令 |
| DS-007 | Exception Table | 异常处理表 |
| DS-008 | Java 版本集合 | 版本兼容 |
| DS-009 | 非法 Class | 错误校验 |
| DS-010 | Fuzz Corpus | 安全性 |
| DS-011 | Regression Corpus | 缺陷回归 |
| DS-012 | 大型 Class | 性能测试 |

## 4.3 数据集元数据

每个测试样本必须记录：

```json
{
  "id": "DS-001-CASE-001",
  "name": "minimal-valid-class",
  "source": "generated",
  "class_major_version": 65,
  "expected_parse": "success",
  "expected_validation": "passed",
  "features": [
    "class-header",
    "constant-pool",
    "class-structure"
  ]
}
```

建议增加：

- 文件 SHA-256。
- 样本来源。
- 生成工具及版本。
- 预期结果。
- 覆盖的规范条款。
- 已知限制。
- 是否允许分发。

测试数据的许可证和来源必须可追溯。

---

# 5. BinaryReader 测试

## 5.1 基础读取

必须覆盖：

- u1。
- u2。
- u4。
- u8。
- i1。
- i2。
- i4。
- Big-Endian。
- 连续读取。
- 空 Reader。
- 完整读取。

## 5.2 边界测试

| 测试编号 | 场景 | 预期结果 |
|---|---|---|
| BIN-001 | 空输入读取 u1 | 失败 |
| BIN-002 | 一个字节读取 u2 | 失败 |
| BIN-003 | 三字节读取 u4 | 失败 |
| BIN-004 | 精确长度读取 | 成功 |
| BIN-005 | 超出区域读取 | 失败 |
| BIN-006 | 子 Reader 越界 | 失败 |
| BIN-007 | 父 Reader 与子 Reader 边界 | 正确 |
| BIN-008 | 偏移溢出 | 失败 |
| BIN-009 | 失败后读取位置 | 保持不变 |
| BIN-010 | 资源预算耗尽 | 失败 |

## 5.3 不变量

每次成功读取：

\[
position_{new} = position_{old} + bytes\_read
\]

失败读取：

\[
position_{new} = position_{old}
\]

所有读取必须满足区域边界。

---

# 6. Class Header 测试

## 6.1 测试范围

- Magic Number。
- Minor Version。
- Major Version。
- Preview Minor Version。
- 不支持版本。
- 截断 Header。
- 非法 Magic。

## 6.2 版本测试矩阵

至少覆盖：

- Java 8。
- Java 11。
- Java 17。
- Java 21。
- Java 25。
- 当前实现声明支持的最新版本。

测试版本不等于产品承诺支持版本。

实际支持范围必须通过 Classveil 的版本支持矩阵明确发布。

## 6.3 验收要求

- Magic 错误能够准确定位。
- Major/Minor 不得混淆。
- 未支持版本不得误判为格式错误。
- Preview 状态能够正确识别。
- 不完整 Header 不得生成伪造模型。

---

# 7. Constant Pool 测试

## 7.1 Tag 覆盖

必须覆盖所有当前 JVM 规范定义的 Constant Pool Entry 类型：

| Tag | 类型 |
|---:|---|
| 1 | Utf8 |
| 3 | Integer |
| 4 | Float |
| 5 | Long |
| 6 | Double |
| 7 | Class |
| 8 | String |
| 9 | Fieldref |
| 10 | Methodref |
| 11 | InterfaceMethodref |
| 12 | NameAndType |
| 15 | MethodHandle |
| 16 | MethodType |
| 17 | Dynamic |
| 18 | InvokeDynamic |
| 19 | Module |
| 20 | Package |

## 7.2 特殊情况

- Constant Pool Count 为边界值。
- Long 和 Double 双槽位。
- 非法 Tag。
- 非法索引。
- 引用类型不匹配。
- Utf8 内容边界。
- 非法 Modified UTF-8。
- Bootstrap Method 引用越界。

## 7.3 验收标准

- 所有受支持 Tag 均可解析。
- 非法 Tag 安全失败。
- 双槽位规则正确。
- Constant Pool 索引类型检查正确。
- Modified UTF-8 按 JVM Class 文件规则处理。

---

# 8. Class Structure 测试

## 8.1 测试对象

- ClassFile。
- FieldInfo。
- MethodInfo。
- Access Flags。
- This Class。
- Super Class。
- Interfaces。
- Name。
- Descriptor。

## 8.2 测试场景

- 普通 Class。
- Interface。
- Annotation。
- Enum。
- Abstract Class。
- Final Class。
- Module Class。
- Record Class。
- 包含内部类的 Class。
- 包含匿名类的 Class。
- 构造方法。
- 类初始化方法。
- Native 方法。
- Abstract 方法。

## 8.3 Descriptor 测试

必须覆盖：

- Primitive Field Descriptor。
- Object Field Descriptor。
- Array Descriptor。
- 多维数组。
- Primitive Method Parameter。
- Object Method Parameter。
- Array Method Parameter。
- Void Return。
- 非法 Descriptor。
- 参数槽位计算。

方法描述符的参数长度必须符合 JVM 规范限制。

---

# 9. Attribute 测试

## 9.1 属性覆盖

至少覆盖以下属性：

| 类别 | 属性 |
|---|---|
| 基础 | ConstantValue、Code、Exceptions |
| 结构 | InnerClasses、EnclosingMethod |
| 源码信息 | SourceFile、LineNumberTable |
| 调试信息 | LocalVariableTable、LocalVariableTypeTable |
| 泛型 | Signature |
| 编译器信息 | Synthetic、Deprecated |
| 验证 | StackMapTable |
| 动态调用 | BootstrapMethods |
| 方法参数 | MethodParameters |
| 注解 | RuntimeVisibleAnnotations、RuntimeInvisibleAnnotations |
| 参数注解 | RuntimeVisibleParameterAnnotations、RuntimeInvisibleParameterAnnotations |
| 类型注解 | RuntimeVisibleTypeAnnotations、RuntimeInvisibleTypeAnnotations |
| 注解默认值 | AnnotationDefault |
| 模块 | Module、ModulePackages、ModuleMainClass |
| 新型结构 | Record、PermittedSubclasses |
| Nest | NestHost、NestMembers |

## 9.2 Unknown Attribute

测试：

- 未知名称。
- 合法长度。
- 零长度内容。
- 大长度内容。
- 内容截断。
- Owner 保留。
- 原始数据保留。
- 未知属性不影响后续已知属性解析。

## 9.3 重复和版本

测试：

- 不允许重复的属性重复出现。
- 允许重复的属性多次出现。
- 属性出现在错误 Owner。
- 属性出现在不兼容版本。
- 属性内容格式错误。

---

# 10. Code 与 Bytecode 测试

## 10.1 指令覆盖

必须覆盖 JVM 指令集的所有已定义 Opcode。

测试不能只覆盖常见的 `aload`、`invokevirtual`、`return` 等指令。

每条指令至少需要一个合法编码样本。

## 10.2 操作数测试

覆盖：

- Immediate。
- Constant Pool Index。
- Local Variable Index。
- Branch Offset。
- Invoke Operand。
- Type Operand。
- Multidimensional Array Operand。

## 10.3 Switch 测试

`tableswitch`：

- 各种 Padding 长度。
- low/high 正常范围。
- 负数范围。
- 非法范围。
- 默认目标。
- Case 目标。
- 数据截断。
- 整数溢出。

`lookupswitch`：

- 零 Pair。
- 一个 Pair。
- 多 Pair。
- 递增 Match。
- 重复 Match。
- 乱序 Match。
- 负数 npairs。
- 非法跳转目标。

## 10.4 Wide 测试

所有支持的 Wide Modified Opcode 必须有测试。

重点覆盖：

- index 0。
- index 最大值。
- iinc 正数。
- iinc 负数。
- iinc 极值。
- 非法 Modified Opcode。
- 操作数截断。

## 10.5 Branch Target 测试

测试：

- 向前跳转。
- 向后跳转。
- 跳转到第一条指令。
- 跳转到最后一条合法指令。
- 跳转到操作数中间。
- 跳转到 Code 末尾。
- 跳转到 Code 范围之外。
- 偏移计算溢出。

---

# 11. Exception Table 测试

测试：

- 单个异常处理项。
- 多个异常处理项。
- 重叠保护范围。
- start_pc 等于 end_pc。
- end_pc 超出 Code。
- handler_pc 越界。
- handler_pc 非指令边界。
- catch_type 为 0。
- catch_type 指向合法 Class。
- catch_type 指向错误类型 Entry。

必须区分结构合法性和异常处理语义。

M1 不需要判断异常处理逻辑是否符合 Java 源码预期。

---

# 12. Validator 测试

## 12.1 分层校验

必须分别测试：

- Binary Validator。
- Constant Pool Validator。
- Class Structure Validator。
- Field Validator。
- Method Validator。
- Attribute Validator。
- Code Validator。
- Bytecode Validator。
- Version Validator。
- Cross Reference Validator。

## 12.2 校验模式

分别测试：

| 模式 | 重点 |
|---|---|
| Strict | 完整规范检查 |
| Standard | 常规检查与可恢复诊断 |
| Lenient | 尽可能继续分析，但不降低安全限制 |

同一输入在不同模式下可以具有不同的报告结果，但不能因为模式不同而出现不同的越界安全行为。

## 12.3 诊断测试

- Diagnostic Code 稳定。
- Severity 正确。
- Category 正确。
- File Offset 正确。
- Code Offset 正确。
- Constant Pool Index 正确。
- Related Locations 正确。
- 排序稳定。
- 数量限制有效。

## 12.4 报告测试

验证：

- Passed。
- PassedWithWarnings。
- Failed。
- Incomplete。
- 错误和警告计数。
- 已完成检查数量。
- 跳过检查数量。
- JSON 序列化。

---

# 13. JVM 规范符合性测试

## 13.1 权威依据

M1 测试应以 JVM Specification 为主要依据。

主要参考：

- Java Virtual Machine Specification。
- Class File Format。
- Constant Pool。
- Fields。
- Methods。
- Attributes。
- Instructions。
- Verification 相关规范。

## 13.2 规范条款追踪

每个规范要求应关联测试编号。

建议建立追踪矩阵：

| 规范要求 | 对应模块 | 测试编号 |
|---|---|---|
| Class Magic | Header Parser | HDR-001 |
| Constant Pool Tag | CP Parser | CP-001 |
| Double Slot | CP Parser | CP-002 |
| Attribute Length | Attribute Parser | ATT-001 |
| Code Length | Code Parser | CODE-001 |
| Instruction Boundary | Decoder | BC-001 |
| Switch Alignment | Switch Decoder | BC-SW-001 |
| Exception Table | Exception Parser | EX-001 |
| Branch Target | Bytecode Validator | BC-VAL-001 |
| Version Compatibility | Version Validator | VER-001 |

正式实施时必须扩展为逐条规范要求追踪，而不是只保留上述示例。

## 13.3 规范版本管理

测试必须记录所依据的 JVMS 版本。

当 JVMS 发生变化时：

1. 更新版本支持矩阵。
2. 识别新增或修改的结构。
3. 更新 Opcode Registry。
4. 更新 Attribute Registry。
5. 更新测试向量。
6. 执行全量回归。
7. 更新 Classveil 兼容性声明。

---

# 14. Differential Testing

## 14.1 目标

使用独立实现对 Classveil 的解析结果进行交叉验证。

参考工具：

- ASM。
- CFR。
- Vineflower。
- Procyon。
- FernFlower。

## 14.2 对照内容

| 对照维度 | 内容 |
|---|---|
| Header | 版本 |
| Constant Pool | Entry 数量、类型 |
| Class Structure | 类名、字段、方法 |
| Attribute | 属性数量和类型 |
| Code | 原始字节码 |
| Instruction | Opcode、偏移和长度 |
| Exception Table | 异常处理项 |
| Validation | 规范错误 |

## 14.3 对照原则

不能要求不同工具产生完全相同的诊断文本。

应比较：

- 是否正确读取。
- 是否识别相同结构。
- 是否定位相同错误。
- 是否违反相同规范约束。

差异必须保留为测试记录，经过人工确认后决定是否形成缺陷。

## 14.4 差分测试限制

独立工具不是绝对正确的规范来源。

JVMS 才是最终依据。

---

# 15. Fuzz Testing

## 15.1 Fuzz 目标

重点针对：

- BinaryReader。
- Constant Pool Parser。
- Attribute Parser。
- Code Parser。
- Instruction Decoder。
- Switch Decoder。
- Wide Decoder。
- Validator。

## 15.2 Fuzz 类型

| 类型 | 说明 |
|---|---|
| Random Fuzz | 随机字节 |
| Mutation Fuzz | 基于合法样本变异 |
| Structure-aware Fuzz | 根据 Class 文件结构变异 |
| Boundary Fuzz | 针对长度和索引边界 |
| Semantic-invalid Fuzz | 结构完整但语义引用非法 |

## 15.3 Fuzz 工具

优先考虑 Rust 生态中的：

- cargo-fuzz。
- libFuzzer。
- AFL++。

具体工具应由 JRX-TECH-017 的统一测试策略管理。

## 15.4 安全验收

Fuzz 必须保证：

- 不发生 Panic。
- 不发生越界。
- 不发生未检查整数溢出。
- 不发生无限循环。
- 不产生无界内存分配。
- 不执行目标代码。
- 不因单个异常样本破坏后续任务。

## 15.5 Corpus 管理

所有确认有效的 Fuzz 样本应进入回归 Corpus。

样本必须记录：

- 来源。
- SHA-256。
- 发现时间。
- 缺陷编号。
- 修复版本。
- 预期行为。

---

# 16. Performance Testing

## 16.1 性能测试目标

M1 不要求达到最终产品性能，但必须建立可重复的性能基线。

## 16.2 性能指标

| 指标 | 说明 |
|---|---|
| Parse Latency | 单 Class 解析耗时 |
| Validation Latency | 单 Class 校验耗时 |
| Throughput | 每秒处理 Class 数量 |
| Memory Usage | 解析过程内存占用 |
| Allocation Count | 内存分配次数 |
| Instruction Decode Rate | 指令解码吞吐量 |
| Large Class Stability | 大型 Class 稳定性 |

## 16.3 基准数据集

建议建立：

- Small Class：简单业务类。
- Medium Class：常规大型业务类。
- Large Class：大量方法和属性。
- Bytecode Dense：高密度指令。
- Constant Pool Dense：大量常量。
- Attribute Dense：大量属性。
- Switch Dense：大量 Switch 指令。

## 16.4 基准测试要求

每次性能测试必须记录：

- CPU 型号。
- 操作系统。
- Rust 版本。
- 编译模式。
- 优化参数。
- 测试样本数量。
- 测试样本总大小。
- 运行次数。
- 中位数。
- P95。
- 峰值内存。

## 16.5 性能目标

M1 阶段先建立基线，不在缺少真实样本数据时虚构绝对性能指标。

后续优化必须满足：

- 不牺牲解析正确性。
- 不牺牲错误定位能力。
- 不绕过资源预算。
- 不丢弃未知属性。
- 不降低安全约束。

---

# 17. Regression Testing

## 17.1 缺陷回归流程

```mermaid
flowchart TD
    A[Bug Found] --> B[Create Minimal Reproducer]
    B --> C[Add Regression Test]
    C --> D[Fix Implementation]
    D --> E[Run Targeted Test]
    E --> F[Run Full M1 Suite]
    F --> G{Passed?}
    G -->|No| D
    G -->|Yes| H[Update Regression Corpus]
```

## 17.2 回归样本要求

每个已修复的解析缺陷应至少具备一个可重复的测试样本。

不能只依赖人工确认修复成功。

## 17.3 回归分类

- Parsing Regression。
- Constant Pool Regression。
- Attribute Regression。
- Bytecode Regression。
- Validation Regression。
- Security Regression。
- Performance Regression。

---

# 18. CI 测试要求

## 18.1 CI 分层

建议流水线：

```mermaid
flowchart TD
    A[Pull Request] --> B[Format Check]
    B --> C[Clippy]
    C --> D[Unit Tests]
    D --> E[Component Tests]
    E --> F[Integration Tests]
    F --> G[Regression Tests]
    G --> H[Security Tests]
    H --> I[Build Artifacts]
    I --> J[Merge Gate]
```

## 18.2 基础命令

```bash
cargo fmt --all -- --check

cargo clippy --workspace --all-targets --all-features -- -D warnings

cargo test --workspace

cargo test --workspace --release
```

实际项目可以根据 Workspace 和 Crate 结构调整命令。

## 18.3 CI 质量门禁

以下情况不得通过：

- 编译失败。
- 单元测试失败。
- 集成测试失败。
- 回归测试失败。
- 发现未处理的安全缺陷。
- 关键模块没有最低限度的测试覆盖。

## 18.4 测试覆盖率

覆盖率仅作为质量指标，不能代替规范覆盖。

必须分别跟踪：

- 行覆盖率。
- 分支覆盖率。
- Opcode 覆盖率。
- Attribute 覆盖率。
- JVM 规范条款覆盖率。
- 异常路径覆盖率。

不能仅凭 90% 代码覆盖率就认定 M1 已经通过。

---

# 19. 跨平台测试

## 19.1 目标平台

- Windows。
- macOS。
- Linux。

## 19.2 测试重点

- 文件读取。
- 路径处理。
- 大文件处理。
- 文件权限。
- Unicode 文件名。
- 不同平台下的文件长度处理。
- 资源释放。
- 构建一致性。

## 19.3 平台差异隔离

Class 文件解析本身必须与操作系统无关。

不能因为不同平台的字节序、路径格式或文件 API 差异而改变 Class 解析结果。

---

# 20. M1 验收门槛

## 20.1 功能门槛

- [ ] Class Header 解析完成。
- [ ] Constant Pool 全部受支持 Tag 解析完成。
- [ ] Class、Field、Method 解析完成。
- [ ] 标准 Attribute 解析完成。
- [ ] Unknown Attribute 保留完成。
- [ ] Code Attribute 解析完成。
- [ ] JVM 指令解码覆盖完成。
- [ ] Switch 指令解析完成。
- [ ] Wide 指令解析完成。
- [ ] Exception Table 解析完成。
- [ ] Instruction Boundary Map 建立完成。
- [ ] Class Validator 完成。
- [ ] Diagnostic 和 Validation Report 完成。

## 20.2 正确性门槛

- [ ] 所有强制测试通过。
- [ ] 所有受支持 Opcode 测试通过。
- [ ] 所有受支持标准 Attribute 测试通过。
- [ ] 版本测试通过。
- [ ] 差分测试无未解释的关键差异。
- [ ] 回归测试全部通过。

## 20.3 安全门槛

- [ ] Fuzz 测试达到预定执行预算。
- [ ] 无未修复的 Panic。
- [ ] 无已知越界读取。
- [ ] 无未检查整数溢出。
- [ ] 无无界内存分配。
- [ ] 资源限制生效。
- [ ] 不执行目标 Java 代码。

## 20.4 工程门槛

- [ ] Workspace 构建成功。
- [ ] CI 流水线成功。
- [ ] Clippy 无未处理错误。
- [ ] 测试数据可追溯。
- [ ] 测试报告可复现。
- [ ] 规范条款与测试用例存在追踪关系。

---

# 21. M1 里程碑验收

## 21.1 里程碑定义

| 属性 | 内容 |
|---|---|
| 里程碑 | M1 |
| 名称 | Class Foundation |
| 目标 | 建立可靠的 Java Class 文件解析和校验能力 |
| 核心输出 | Class Model、Instruction Model、Validation Report |
| 后续依赖 | M2 JVM Semantic Foundation |

## 21.2 M1 交付物

| 编号 | 交付物 |
|---|---|
| DEL-M1-001 | Class File Parser |
| DEL-M1-002 | BinaryReader |
| DEL-M1-003 | Class Header Model |
| DEL-M1-004 | Constant Pool Model |
| DEL-M1-005 | Class Structure Model |
| DEL-M1-006 | Attribute Model |
| DEL-M1-007 | Code Model |
| DEL-M1-008 | Instruction Model |
| DEL-M1-009 | Instruction Boundary Map |
| DEL-M1-010 | Class Validator |
| DEL-M1-011 | Diagnostic Model |
| DEL-M1-012 | Validation Report |
| DEL-M1-013 | Test Corpus |
| DEL-M1-014 | Regression Corpus |
| DEL-M1-015 | M1 Test Report |

## 21.3 M1 验收结果

```rust
pub struct M1AcceptanceReport {
    pub milestone: String,
    pub build_passed: bool,
    pub tests_passed: bool,
    pub specification_coverage_passed: bool,
    pub security_checks_passed: bool,
    pub regression_passed: bool,
    pub performance_baseline_established: bool,
    pub accepted: bool,
}
```

`accepted` 必须根据所有强制验收条件计算，不能由人工随意指定。

## 21.4 M1 退出条件

只有满足以下条件，才允许进入正式 M1 完成状态：

1. 所有强制功能完成。
2. 所有强制测试通过。
3. 安全验收通过。
4. 回归测试通过。
5. 测试报告完成。
6. 未解决的阻断问题为零。
7. M1 验收报告经过确认。

**文档完成不等于工程实现完成。**

当前完成的是 M1 的规范设计，尚不能据此宣称 M1 工程里程碑已经通过。

---

# 22. M1 实施执行顺序

建议按照以下顺序实施：

| 顺序 | 工作内容 | 依赖 |
|---|---|---|
| 1 | BinaryReader | M0 基础设施 |
| 2 | Class Header | BinaryReader |
| 3 | Constant Pool | Header、BinaryReader |
| 4 | Class Structure | Constant Pool |
| 5 | Attribute Framework | Class Structure |
| 6 | Code Attribute | Attribute Framework |
| 7 | Bytecode Decoder | Code Model |
| 8 | Instruction Boundary Map | Bytecode Decoder |
| 9 | Validator | 所有解析模块 |
| 10 | Diagnostic Report | Validator |
| 11 | Test Corpus | 所有解析模块 |
| 12 | M1 Acceptance | 全部工作包 |

---

# 23. M1 架构决策总结

| 决策编号 | 决策内容 |
|---|---|
| M1-ADR-093 | M1 使用分层测试架构 |
| M1-ADR-094 | JVM Specification 是主要测试依据 |
| M1-ADR-095 | 测试数据必须具备可追溯元数据 |
| M1-ADR-096 | Opcode 覆盖必须达到全部受支持指令 |
| M1-ADR-097 | Attribute 覆盖必须达到全部受支持标准属性 |
| M1-ADR-098 | 差分测试只作为辅助验证 |
| M1-ADR-099 | Fuzz 是 M1 安全验收的必要组成 |
| M1-ADR-100 | 已修复缺陷必须增加回归样本 |
| M1-ADR-101 | 性能指标先建立可复现基线 |
| M1-ADR-102 | 测试覆盖率不能代替规范覆盖率 |
| M1-ADR-103 | 三大操作系统均需进行工程测试 |
| M1-ADR-104 | M1 必须形成正式验收报告 |
| M1-ADR-105 | 规范完成与工程验收通过必须分开记录 |

---

# 24. M1 规范系列最终状态

| 编号 | 规范名称 | 状态 |
|---|---|---|
| JRX-M1-001 | Java Class 文件处理总体架构规范 | 已生成 |
| JRX-M1-002 | Class 文件二进制读取规范 | 已生成 |
| JRX-M1-003 | Class 文件头与版本解析规范 | 已生成 |
| JRX-M1-004 | Constant Pool 解析规范 | 已生成 |
| JRX-M1-005 | Class 结构解析规范 | 已生成 |
| JRX-M1-006 | Class Attributes 解析规范 | 已生成 |
| JRX-M1-007 | Code 与字节码读取规范 | 已生成 |
| JRX-M1-008 | Class 文件校验与诊断规范 | 已生成 |
| JRX-M1-009 | Class Foundation 测试与验收规范 | 本篇完成 |

<PRIVATE_PERSON> **M1 九篇规范文档全部生成完成。**

---

# 25. 下一阶段：M1 工程实施与 M2 入口

M1 规范设计已经收敛，接下来不再增加新的 M1 架构规范。

建议先进行 M1 工程实施，而不是直接跳过基础解析层进入 M2。

工程执行分为三个动作：

1. **M0 基础设施状态核实**：确认 Workspace、Crate、Toolchain、错误体系、Logging、CI、Platform 和构建元数据的真实状态，特别核实 WF-009。
2. **M1 工程任务拆解**：把本系列九篇规范转化为可执行任务、依赖关系和验收检查点。
3. **M1 实施与验收**：按任务顺序实现 Parser、Model、Decoder、Validator 和测试体系。

M1 完成后再进入 M2：

**M2 — JVM Semantic Foundation**

核心目标是从原始字节码结构进入 JVM 语义层，建立：

- Operand Stack Model。
- Local Variable Frame Model。
- JVM Instruction Semantic Model。
- Stack Effect。
- Type State。
- Method Execution Context。
- StackMapFrame 语义验证基础。

**建议下一步：开始 M1 工程实施规划，先核实 M0 实际完成状态，再生成 M1 工程任务清单。**