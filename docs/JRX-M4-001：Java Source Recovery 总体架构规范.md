# JRX-M4-001：Java Source Recovery 总体架构规范

- **规范编号**：JRX-M4-001
- **规范名称**：Java Source Recovery 总体架构规范
- **所属系列**：JRX-M4 — Java Source Recovery
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：
  - JRX-ARCH-001 至 JRX-ARCH-006
  - JRX-CORE-001 至 JRX-CORE-012
  - JRX-M1-001 至 JRX-M1-009
  - JRX-M2-001 至 JRX-M2-010
  - JRX-M3-001 至 JRX-M3-012
- **后续规范**：JRX-M4-002 至 JRX-M4-012

---

## 1. 目的

本规范定义 Classveil Java Source Recovery 的总体架构、核心职责、输入输出、处理流程、组件划分和技术边界。

Java 反编译的核心问题是：

Java Class 文件保存的是 JVM 字节码和运行时元数据，而不是完整的原始 Java 源码。

编译过程中，以下信息可能丢失或发生变化：

- 局部变量名称。
- 原始表达式结构。
- 原始控制流结构。
- 部分泛型信息。
- 注释和格式。
- 部分源码类型信息。
- 原始变量声明位置。
- 编译器生成的桥接方法和合成结构。
- 某些语法结构的原始书写形式。

因此，Classveil 不能将字节码简单映射为 Java 语句，而必须通过语义恢复和结构化重建生成源码。

本规范建立 M4 的总体架构，为表达式恢复、语句恢复、控制流结构恢复、异常结构恢复、变量作用域恢复、Java AST 构建和源码生成提供统一基础。

## 2. 产品目标

### 2.1 核心目标

M4 必须具备以下能力：

1. Java 表达式恢复。
2. Java 语句恢复。
3. 结构化控制流恢复。
4. 异常处理结构恢复。
5. 局部变量与作用域恢复。
6. Java 语义模型构建。
7. Java AST 构建。
8. Java 源码生成。
9. 源码保真度评估。
10. 恢复结果质量诊断。

### 2.2 输出目标

输出源码应尽可能满足：

- Java 语法合法。
- 语义与目标字节码一致。
- 类型使用正确。
- 控制流行为一致。
- 异常传播行为一致。
- 局部变量作用域合法。
- 能够通过目标 Java 版本对应的编译器检查。
- 具有较好的可读性。

### 2.3 不可承诺的信息

反编译无法保证恢复原始源码的全部信息。

尤其是：

- 原始变量名称。
- 原始注释。
- 原始空白和格式。
- 原始表达式括号。
- 原始 if/loop 书写形式。
- 编译器优化前的局部结构。

这些信息如果没有保留在 Class 文件或外部调试元数据中，不得声称能够精确恢复。

## 3. 架构定位

### 3.1 M4 在 Classveil 中的位置

```mermaid
flowchart TD
    A["Class File Input"] --> B["M1 Class Foundation"]
    B --> C["M2 JVM Semantic Foundation"]
    C --> D["M3 IR & Analysis"]
    D --> E["M4 Java Source Recovery"]

    E --> F["Java Semantic Model"]
    F --> G["Expression Recovery"]
    G --> H["Statement Recovery"]
    H --> I["Control Flow Recovery"]
    I --> J["Exception Structure Recovery"]
    J --> K["Variable & Scope Recovery"]
    K --> L["Java AST"]
    L --> M["Java Source Generation"]
    M --> N["Source Quality Assessment"]
```

M4 处于 M3 之后、源码输出之前。

M4 负责将低层分析结构转换成高级 Java 语言结构。

### 3.2 M4 的职责边界

| 层次 | 职责 |
|---|---|
| M1 | Class 文件结构解析 |
| M2 | JVM 指令静态语义 |
| M3 | CFG、IR、SSA、数据流和类型分析 |
| M4 | Java 语言语义恢复和源码重建 |
| M5 | 后续产品集成与用户工作流 |

M4 不应重新实现 M1、M2 和 M3 已提供的基础能力。

## 4. 核心架构原则

### 4.1 Semantic-first

源码恢复必须以语义正确性为首要目标，而不是以代码外观相似为首要目标。

### 4.2 Structure-before-Rendering

先构建 Java 结构，再生成文本。

禁止直接在字节码遍历过程中拼接最终 Java 源码。

### 4.3 Explicit Uncertainty

无法确定的信息必须通过显式状态表达。

例如：

- Unknown。
- Inferred。
- Approximate。
- Unsupported。
- Partial。

不得将推测信息伪装为原始事实。

### 4.4 Reuse Existing Analysis

复用 M3 的 CFG、IR、SSA、Def-Use、Dominance、Loop 和 Type Analysis。

### 4.5 Deterministic Recovery

相同输入、相同配置和相同分析上下文应产生确定性恢复结果。

### 4.6 Recoverable Failure

某个方法无法完整恢复时，应尽可能保留已经恢复的其他方法和类结构。

### 4.7 Independent AST

Java AST 不得直接依赖 M3 内部数据结构。

M4 应建立自己的 Java 语言节点模型。

### 4.8 Source Provenance

每个重要恢复节点应能够追踪到其来源：

- Bytecode Offset。
- IR Operation。
- SSA Value。
- CFG Block。
- Type Fact。
- Debug Metadata。

## 5. M4 输入模型

### 5.1 输入数据

M4 接收以下数据：

| 输入 | 来源 | 用途 |
|---|---|---|
| Class Model | M1 | 类、字段、方法和属性 |
| Method Code | M1 | 字节码来源信息 |
| JVM Semantic Context | M2 | JVM 类型与执行语义 |
| Semantic Validation Result | M2 | 语义验证状态 |
| CFG | M3 | 控制流结构 |
| Method IR | M3 | 语义操作 |
| SSA | M3 | 值定义与合并 |
| Def-Use | M3 | 数据依赖 |
| Dominance | M3 | 结构恢复 |
| Loop Analysis | M3 | 循环识别 |
| Type Analysis | M3 | 类型推断 |
| Debug Metadata | M1 | 变量名和行号等信息 |

### 5.2 输入状态

```rust
pub enum RecoveryInputStatus {
    Complete,
    Partial,
    Unsupported,
    Invalid,
}
```

### 5.3 输入约束

1. 输入必须携带 Artifact Identity。
2. 输入必须具有 Schema Version。
3. M3 结果必须标记 Analysis Status。
4. Partial 输入必须保留缺失信息。
5. Unsupported 输入不得自动视为有效完整输入。
6. 类型推断结果必须保留 Confidence 和 Provenance。
7. Source Mapping 不得在 M4 转换中丢失。

## 6. M4 总体架构

### 6.1 架构组件

```mermaid
flowchart TB
    subgraph Input["Input Layer"]
        A["Class Model"]
        B["Method Analysis Result"]
        C["Debug Metadata"]
    end

    subgraph Recovery["Recovery Engine"]
        D["Recovery Coordinator"]
        E["Java Semantic Model"]
        F["Expression Recovery"]
        G["Statement Recovery"]
        H["Control Flow Recovery"]
        I["Exception Recovery"]
        J["Variable & Scope Recovery"]
    end

    subgraph AST["Java AST Layer"]
        K["Java AST Builder"]
        L["AST Validator"]
    end

    subgraph Output["Source Output"]
        M["Source Generator"]
        N["Quality Assessment"]
        O["Source Artifact"]
    end

    A --> D
    B --> D
    C --> D
    D --> E
    E --> F
    F --> G
    G --> H
    H --> I
    I --> J
    J --> K
    K --> L
    L --> M
    M --> N
    N --> O
```

### 6.2 组件职责

| 组件 | 职责 |
|---|---|
| Recovery Coordinator | 协调源码恢复流程 |
| Java Semantic Model | 保存恢复后的语言语义 |
| Expression Recovery | 恢复表达式 |
| Statement Recovery | 恢复语句 |
| Control Flow Recovery | 恢复结构化控制流 |
| Exception Recovery | 恢复异常处理结构 |
| Variable Recovery | 恢复局部变量 |
| Scope Recovery | 恢复变量作用域 |
| Java AST Builder | 构建 Java AST |
| AST Validator | 验证 AST 合法性 |
| Source Generator | 生成 Java 源码 |
| Quality Assessment | 评估源码质量 |

### 6.3 组件依赖原则

- Recovery Coordinator 负责流程协调。
- 各 Recovery 组件通过明确的模型接口协作。
- Java AST Builder 不负责重新推断 JVM 语义。
- Source Generator 不负责修复错误的语义模型。
- Quality Assessment 不得改变源码语义。
- 所有组件必须支持诊断和部分结果。

## 7. Java Semantic Model

### 7.1 定位

Java Semantic Model 是 M4 的中间语义层。

它将 M3 低层 IR 转换为 Java 语言层面的语义实体。

它不是 Java AST，也不是 JVM IR。

### 7.2 核心实体

```rust
pub struct JavaSemanticModel {
    pub model_id: SemanticModelId,
    pub class_id: ClassId,
    pub methods: Vec<JavaMethodSemantic>,
    pub fields: Vec<JavaFieldSemantic>,
    pub types: Vec<JavaTypeSemantic>,
    pub diagnostics: Vec<RecoveryDiagnostic>,
    pub status: RecoveryStatus,
}
```

```rust
pub struct JavaMethodSemantic {
    pub method_id: MethodId,
    pub parameters: Vec<JavaParameterSemantic>,
    pub body: Option<JavaBlockSemantic>,
    pub return_type: JavaTypeRef,
    pub recovery_status: RecoveryStatus,
}
```

### 7.3 语义实体分类

- Class。
- Interface。
- Enum。
- Record。
- Annotation。
- Field。
- Method。
- Constructor。
- Parameter。
- Local Variable。
- Expression。
- Statement。
- Block。
- Control Structure。
- Exception Structure。
- Type Reference。

具体语义模型由 JRX-M4-002 详细定义。

## 8. 恢复流程

### 8.1 总体阶段

| 阶段 | 名称 | 输出 |
|---|---|---|
| R0 | Input Validation | 输入检查结果 |
| R1 | Semantic Preparation | 语义准备结果 |
| R2 | Expression Recovery | 表达式模型 |
| R3 | Statement Recovery | 语句模型 |
| R4 | Control Flow Structuring | 结构化控制流 |
| R5 | Exception Structuring | 异常结构 |
| R6 | Variable & Scope Recovery | 变量与作用域 |
| R7 | Java AST Construction | Java AST |
| R8 | AST Validation | AST 验证结果 |
| R9 | Source Generation | Java Source |
| R10 | Quality Assessment | 质量报告 |

### 8.2 流程图

```mermaid
flowchart TD
    A["Recovery Input"] --> B["R0 Input Validation"]
    B --> C["R1 Semantic Preparation"]
    C --> D["R2 Expression Recovery"]
    D --> E["R3 Statement Recovery"]
    E --> F["R4 Control Flow Structuring"]
    F --> G["R5 Exception Structuring"]
    G --> H["R6 Variable & Scope Recovery"]
    H --> I["R7 Java AST Construction"]
    I --> J["R8 AST Validation"]
    J --> K["R9 Source Generation"]
    K --> L["R10 Quality Assessment"]
    L --> M["Recovery Result"]
```

### 8.3 阶段约束

阶段之间必须通过显式 Artifact Contract 传递结果。

禁止通过共享可变状态隐式依赖其他组件。

### 8.4 阶段失败策略

| 状态 | 处理方式 |
|---|---|
| Complete | 正常进入后续阶段 |
| Partial | 根据依赖能力决定是否继续 |
| Unsupported | 记录能力限制 |
| Failed | 保留已有结果并生成诊断 |
| Cancelled | 停止后续阶段 |
| Invalid | 拒绝处理无效输入 |

## 9. 恢复能力模型

### 9.1 恢复能力分类

| 能力 ID | 能力名称 | 目标 |
|---|---|---|
| RC-001 | Expression Recovery | 表达式恢复 |
| RC-002 | Statement Recovery | 语句恢复 |
| RC-003 | Conditional Recovery | 条件结构恢复 |
| RC-004 | Loop Recovery | 循环结构恢复 |
| RC-005 | Switch Recovery | Switch 恢复 |
| RC-006 | Exception Recovery | 异常结构恢复 |
| RC-007 | Variable Recovery | 局部变量恢复 |
| RC-008 | Scope Recovery | 作用域恢复 |
| RC-009 | Type Presentation | 类型表示 |
| RC-010 | AST Construction | AST 构建 |
| RC-011 | Source Generation | 源码生成 |
| RC-012 | Source Quality | 质量评估 |

### 9.2 恢复能力状态

```rust
pub enum RecoveryStatus {
    Complete,
    Partial,
    Approximate,
    Unsupported,
    Failed,
    Cancelled,
}
```

说明：

- Complete：在当前约定支持范围内完成恢复。
- Partial：仅恢复了部分结构。
- Approximate：结果依赖合理推断，不能视为精确还原。
- Unsupported：输入涉及尚未支持的语言结构。
- Failed：恢复过程发生错误。
- Cancelled：任务被取消。

### 9.3 状态传播

上游 Partial 不必然导致整个方法 Partial，但下游必须保留受影响范围。

例如：

一个方法中只有单个复杂表达式无法恢复，不应自动导致整个 Class 的所有方法失效。

## 10. Source Provenance

### 10.1 目的

每个重要 Java 语义节点应保留来源信息。

### 10.2 来源类型

```rust
pub enum SourceOrigin {
    BytecodeOffset {
        offset: u32,
    },
    IrOperation {
        operation_id: String,
    },
    SsaValue {
        value_id: String,
    },
    CfgBlock {
        block_id: String,
    },
    DebugMetadata {
        metadata_id: String,
    },
    Inferred,
    Synthetic,
}
```

### 10.3 来源要求

- Expression 应保留相关 SSA Value 来源。
- Statement 应保留相关 IR Operation 来源。
- Control Structure 应保留相关 CFG Block 来源。
- Variable 应保留 Local Slot、SSA Definition 和调试元数据来源。
- Synthetic 节点应标记 Synthetic。
- 无法确定来源时应显式记录。

### 10.4 Source Mapping

源码生成后，应支持：

```text
Generated Source Location
    -> Java AST Node
    -> Java Semantic Node
    -> IR Operation / SSA Value
    -> Bytecode Offset
```

Source Mapping 是 Classveil 诊断和后续交互分析的重要基础。

## 11. Java AST 架构原则

### 11.1 独立性

Java AST 必须是独立的 Java 语言模型。

不得直接将 M3 IR Operation 作为 AST Node。

### 11.2 语言版本

AST 必须声明目标 Java Language Version。

### 11.3 节点分类

至少包括：

- CompilationUnit。
- PackageDeclaration。
- ImportDeclaration。
- ClassDeclaration。
- InterfaceDeclaration。
- EnumDeclaration。
- RecordDeclaration。
- AnnotationDeclaration。
- FieldDeclaration。
- MethodDeclaration。
- ConstructorDeclaration。
- Parameter。
- VariableDeclaration。
- Block。
- Expression。
- Statement。
- TypeReference。
- Annotation。
- Modifier。

### 11.4 AST 验证

必须支持：

- 结构合法性。
- 类型引用合法性。
- Statement 与 Expression 位置合法性。
- Scope 合法性。
- Return 约束。
- Constructor 约束。
- Exception 结构约束。
- 语言版本约束。

详细规则由 JRX-M4-008 定义。

## 12. Source Generation 架构原则

### 12.1 AST 驱动

源码生成必须以 Java AST 为输入。

禁止直接根据 CFG 或 IR 拼接最终源码。

### 12.2 输出能力

- Java 源码文本。
- 文件和目录结构。
- Package 路径。
- Class 文件对应的源码文件。
- 源码 Source Mapping。
- 生成诊断。

### 12.3 格式策略

支持统一格式配置：

- Indentation。
- Line Ending。
- Brace Style。
- Import Ordering。
- Blank Lines。
- Maximum Line Width。
- Expression Parentheses。

### 12.4 格式与语义分离

格式化不得改变 Java AST 的语义。

## 13. Source Quality Assessment

### 13.1 评价维度

| 维度 | 评价内容 |
|---|---|
| Syntax Validity | Java 语法有效性 |
| Semantic Fidelity | 语义保真度 |
| Type Correctness | 类型正确性 |
| Control Flow Fidelity | 控制流保真度 |
| Exception Fidelity | 异常行为保真度 |
| Variable Quality | 变量恢复质量 |
| Structural Readability | 结构可读性 |
| Source Mapping Coverage | 来源映射覆盖度 |
| Recovery Completeness | 恢复完整性 |

### 13.2 评价原则

不能将源码格式漂亮等同于反编译正确。

质量评价必须区分：

- 语义正确性。
- 语法正确性。
- 恢复完整性。
- 可读性。
- 推断可信度。

### 13.3 评价输出

```rust
pub struct SourceQualityReport {
    pub report_id: String,
    pub syntax_validity: QualityDimension,
    pub semantic_fidelity: QualityDimension,
    pub structural_readability: QualityDimension,
    pub recovery_completeness: QualityDimension,
    pub source_mapping_coverage: QualityDimension,
    pub diagnostics: Vec<RecoveryDiagnostic>,
}
```

具体评分和权重由 JRX-M4-010 定义。

## 14. Class 与 Method 恢复边界

### 14.1 Method Recovery

Method 是 M4 的核心恢复单元。

必须支持：

- 普通方法。
- 静态方法。
- 实例方法。
- 构造方法。
- 抽象方法。
- Native 方法。
- Bridge Method。
- Synthetic Method。

### 14.2 Class Recovery

Class Recovery 负责：

- 类声明。
- 继承关系。
- 接口关系。
- 字段。
- 方法。
- 构造方法。
- 内部类。
- 静态初始化。
- 实例初始化。
- 泛型签名（元数据存在时）。
- 注解（元数据存在时）。

### 14.3 合成结构

编译器生成的合成结构必须有明确策略：

- 保留。
- 识别并隐藏。
- 转换为高级语言结构。
- 标记 Unsupported。

不得无依据删除可能影响语义的结构。

## 15. Java 版本兼容策略

### 15.1 版本模型

Classveil 必须区分：

- Class File Version。
- JVM Specification Version。
- Java Language Version。
- Source Generation Target Version。

### 15.2 版本约束

输入 Class 版本与输出 Java 源码版本不是同一个概念。

例如：

一个较新版本的 Class 文件，不一定能够在较旧 Java 语言版本下表达全部语义。

### 15.3 版本策略

- 尽可能生成与输入语义兼容的源码。
- 不支持的语言结构必须产生诊断。
- 不得仅依据 Class File Version 推断全部源码语法特征。
- 必须明确声明生成源码的目标语言版本。

## 16. M4 与外部工具边界

M4 的反编译能力由 Classveil 自研引擎实现。

CFR、Vineflower、Procyon、JD-Core、FernFlower 可以用于：

- 算法研究。
- 输出对照。
- 差分测试。
- 特定边界案例分析。

不得将这些工具包装成 Classveil 的正式运行时反编译引擎。

不得让 M4 的核心语义模型依赖这些工具的内部数据结构。

## 17. Rust Crate 架构建议

遵守 JRX-TECH-002 和 JRX-TECH-003 的 Workspace 与 Crate 边界约束。

建议 M4 模块：

| Crate | 职责 |
|---|---|
| classveil-recovery | Recovery 公共协调接口 |
| classveil-java-semantic | Java Semantic Model |
| classveil-expression-recovery | Expression Recovery |
| classveil-statement-recovery | Statement Recovery |
| classveil-control-recovery | Control Flow Recovery |
| classveil-exception-recovery | Exception Recovery |
| classveil-variable-recovery | Variable & Scope Recovery |
| classveil-java-ast | Java AST |
| classveil-source-generator | Source Generation |
| classveil-source-quality | Quality Assessment |

上述为逻辑边界建议，不意味着必须机械地创建十个独立 Crate。

是否拆分独立 Crate，应依据 JRX-TECH-003 的依赖治理原则和实际代码规模确定。

## 18. 资源与安全约束

M4 必须遵循：

1. 不执行目标 Java 程序。
2. 不调用目标 Class 中的方法。
3. 不执行 Bootstrap Method。
4. 不访问目标程序的外部资源。
5. 不允许无界 AST 节点生成。
6. 不允许无界递归。
7. 不允许无限控制流结构搜索。
8. 不允许无界类型层次解析。
9. 支持 Cancellation。
10. 支持 Resource Budget。
11. 支持 Partial Result。
12. 诊断必须保留来源。

## 19. 核心 API 草案

```rust
pub struct RecoveryRequest {
    pub request_id: RecoveryRequestId,
    pub class_artifact: ClassArtifactId,
    pub methods: Vec<MethodId>,
    pub target_java_version: JavaLanguageVersion,
    pub options: RecoveryOptions,
}

pub struct RecoveryOptions {
    pub recover_expressions: bool,
    pub recover_control_flow: bool,
    pub recover_exceptions: bool,
    pub recover_variables: bool,
    pub build_ast: bool,
    pub generate_source: bool,
    pub assess_quality: bool,
}

pub struct RecoveryResult {
    pub request_id: RecoveryRequestId,
    pub class_id: ClassId,
    pub semantic_model: Option<JavaSemanticModel>,
    pub ast: Option<JavaCompilationUnit>,
    pub source_artifacts: Vec<SourceArtifact>,
    pub quality_report: Option<SourceQualityReport>,
    pub diagnostics: Vec<RecoveryDiagnostic>,
    pub status: RecoveryStatus,
}
```

以上为架构级 API 草案。

具体字段、错误类型和序列化契约由后续规范细化。

## 20. M4 测试原则

M4 必须覆盖：

- Java 表达式语义。
- Java 语句语义。
- 控制流结构。
- 异常结构。
- 变量作用域。
- AST 结构。
- 源码生成。
- 生成源码编译。
- 反编译结果与原始程序的语义对照。
- Source Mapping。
- 不完整信息和 Unsupported 场景。

不能仅通过源码字符串快照判断反编译质量。

详细测试和验收要求由 JRX-M4-012 定义。

## 21. 架构决策记录

### JRX-M4-ADR-001：建立独立 Java Semantic Model

**决策**：M4 在 M3 IR 与 Java AST 之间建立独立语义层。

**原因**：避免低层字节码模型直接污染 Java 语言模型。

### JRX-M4-ADR-002：采用 Structure-before-Rendering

**决策**：先建立完整 Java 结构，再生成文本。

**原因**：保证语义恢复与文本格式化分离。

### JRX-M4-ADR-003：复用 M3 分析结果

**决策**：M4 不重新实现 CFG、SSA、Def-Use 和 Dataflow。

**原因**：保持架构职责单一。

### JRX-M4-ADR-004：建立统一 Source Provenance

**决策**：恢复节点必须尽可能追踪到原始字节码和分析来源。

**原因**：支持诊断、调试、质量评价和逆向分析。

### JRX-M4-ADR-005：区分恢复状态和信息可信度

**决策**：Recovery Status 和 Confidence/Provenance 分别管理。

**原因**：Partial 不代表低可信度，Approximate 也不代表一定失败。

### JRX-M4-ADR-006：Java AST 独立于 Method IR

**决策**：Java AST 使用独立语言节点模型。

**原因**：保持 M3 与 M4 的接口稳定。

### JRX-M4-ADR-007：源码生成以 AST 为唯一结构输入

**决策**：Source Generator 不直接消费 CFG 或 IR 生成最终源码。

**原因**：避免恢复逻辑和文本输出逻辑耦合。

### JRX-M4-ADR-008：不承诺恢复不可观测的源码信息

**决策**：对于已丢失的信息，不作精确恢复承诺。

**原因**：明确反编译能力边界。

### JRX-M4-ADR-009：M4 采用有限规范系列

**决策**：M4 采用预先规划的 12 篇规范，不随意扩展。

**原因**：控制架构设计规模，尽早进入实现阶段。

---

## 22. M4 规范目录

| 编号 | 规范名称 | 状态 |
|---|---|---|
| JRX-M4-001 | Java Source Recovery 总体架构规范 | 已完成 |
| JRX-M4-002 | Java Semantic Model 规范 | 待生成 |
| JRX-M4-003 | Expression Recovery 规范 | 待生成 |
| JRX-M4-004 | Statement Recovery 规范 | 待生成 |
| JRX-M4-005 | Structured Control Flow Recovery 规范 | 待生成 |
| JRX-M4-006 | Exception Structure Recovery 规范 | 待生成 |
| JRX-M4-007 | Variable & Scope Recovery 规范 | 待生成 |
| JRX-M4-008 | Java AST Construction 规范 | 待生成 |
| JRX-M4-009 | Java Source Generation 规范 | 待生成 |
| JRX-M4-010 | Source Fidelity & Quality Assessment 规范 | 待生成 |
| JRX-M4-011 | Method/Class Recovery Orchestration 与结果模型规范 | 待生成 |
| JRX-M4-012 | M4 测试与验收规范 | 待生成 |

**本规范完成状态：1/12。**

下一篇进入 JRX-M4-002《Java Semantic Model 规范》，定义 Classveil 独立的 Java 语言语义模型、类型与声明模型、表达式和语句的语义载体，以及与 M3 IR、SSA、Type Fact 的映射契约。