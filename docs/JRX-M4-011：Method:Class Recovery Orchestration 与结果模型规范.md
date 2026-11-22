# JRX-M4-011：Method/Class Recovery Orchestration 与结果模型规范

- **规范编号**：JRX-M4-011
- **规范名称**：Method/Class Recovery Orchestration 与结果模型规范
- **所属系列**：JRX-M4 — Java Source Recovery
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：JRX-M1、JRX-M2、JRX-M3、JRX-M4-001 至 JRX-M4-010

---

## 1. 目的

定义 Classveil 从 Java Class 输入到 Java 源码恢复结果的统一编排机制。

本规范解决以下问题：

1. 如何统一编排 M1 Class Foundation、M2 JVM Semantic、M3 IR & Analysis 和 M4 Java Source Recovery。
2. 如何组织 Method、Class、Compilation Unit 多层级恢复任务。
3. 如何处理不同方法之间的独立性和依赖关系。
4. 如何处理单个方法失败而其他方法继续恢复的情况。
5. 如何管理中间产物、缓存、任务取消和资源限制。
6. 如何汇总 AST、源码、诊断和质量评价结果。
7. 如何保证 Desktop、CLI、Agent Skill 使用相同的恢复行为。
8. 如何确保恢复结果可追踪、可复现、可增量更新。

本规范不重新定义 M1、M2、M3 和 M4 的具体分析算法。

## 2. 架构定位

### 2.1 核心职责

Orchestration 是恢复流程的应用级协调层。

它负责：

- 接收恢复请求。
- 创建恢复任务。
- 确定恢复范围。
- 建立阶段依赖。
- 调用各层服务。
- 管理中间结果。
- 处理失败和取消。
- 汇总恢复结果。
- 调用质量评价服务。
- 发布最终 Artifact。

它不负责：

- Class 文件解析算法。
- JVM 指令语义实现。
- CFG、SSA 和 Dataflow 算法。
- Java 表达式与语句恢复算法。
- Java AST 节点定义。
- Java 源码渲染算法。

### 2.2 架构关系

```mermaid
flowchart TD
    A["CLI / Desktop / Agent Skill"] --> B["Application Services"]
    B --> C["Recovery Orchestrator"]
    C --> D["Input Processing"]
    C --> E["Method Recovery"]
    C --> F["Class Recovery"]
    C --> G["Compilation Unit Assembly"]
    C --> H["Quality Assessment"]
    D --> I["M1 Class Foundation"]
    E --> J["M2 JVM Semantic"]
    E --> K["M3 IR & Analysis"]
    E --> L["M4 Method Recovery"]
    F --> M["M4 Class Recovery"]
    G --> N["M4 AST & Source Generation"]
    H --> O["M4-010 Quality Assessment"]
    C --> P["Artifact Storage"]
    C --> Q["Diagnostics"]
```

### 2.3 分层职责

| 层级 | 主要职责 |
|---|---|
| Presentation | 用户请求与结果展示 |
| Application | 用例管理和编排 |
| Domain | 恢复任务、状态和结果语义 |
| Engine | Class 解析、语义分析、源码恢复 |
| Infrastructure | SQLite、文件存储、缓存 |
| Platform | OS、文件系统和进程能力 |

Recovery Orchestrator 属于 Application 层。

## 3. Recovery Scope

### 3.1 恢复范围

V1 支持四种恢复范围：

```rust
pub enum RecoveryScope {
    Method,
    Class,
    CompilationUnit,
    Project,
}
```

### 3.2 范围定义

| 范围 | 输入 | 输出 |
|---|---|---|
| Method | 单个方法及其所属 Class 上下文 | 方法恢复结果 |
| Class | 一个 Class | Class AST 与源码 |
| CompilationUnit | 一个或多个相关 Class | 编译单元源码 |
| Project | 多个输入 Class/JAR | 多个源码文件及项目报告 |

### 3.3 Scope 约束

Method Recovery 不代表可以完全脱离 Class 上下文。

方法恢复至少需要：

- Method Descriptor。
- 所属 Class 信息。
- Constant Pool。
- 必要的字段和方法引用。
- 访问标志。
- 相关 Attribute。
- 目标 Java Language Version。

当缺少上下文时，必须标记相应限制。

### 3.4 Scope Resolution

```rust
pub struct RecoveryScopeDescriptor {
    pub scope: RecoveryScope,
    pub target_classes: Vec<ClassId>,
    pub target_methods: Vec<MethodId>,
    pub include_dependencies: bool,
}
```

V1 不自动下载缺失依赖。

依赖解析仅限用户提供的本地输入和显式配置。

## 4. Recovery Pipeline

### 4.1 总体流程

```mermaid
flowchart TD
    A["Recovery Request"] --> B["Request Validation"]
    B --> C["Input Discovery"]
    C --> D["Class Parsing"]
    D --> E["Class Validation"]
    E --> F["Method Discovery"]
    F --> G["Method Analysis"]
    G --> H["Method Recovery"]
    H --> I["Class Assembly"]
    I --> J["Compilation Unit Assembly"]
    J --> K["Source Generation"]
    K --> L["Quality Assessment"]
    L --> M["Artifact Publication"]
    M --> N["Recovery Result"]
```

### 4.2 阶段定义

| 阶段 | 编号 | 输入 | 输出 |
|---|---|---|---|
| Request Validation | R0 | RecoveryRequest | ValidatedRequest |
| Input Discovery | R1 | Input Source | Input Manifest |
| Class Parsing | R2 | Class Bytes | Class Model |
| Class Validation | R3 | Class Model | Validation Result |
| Method Discovery | R4 | Class Model | Method Manifest |
| Method Analysis | R5 | Method Model | Semantic/IR Analysis |
| Method Recovery | R6 | Analysis Result | Method Semantic Result |
| Class Assembly | R7 | Method Results | Class AST |
| Compilation Unit Assembly | R8 | Class AST | Compilation Unit AST |
| Source Generation | R9 | Compilation Unit AST | Source Artifact |
| Quality Assessment | R10 | Recovery Artifacts | Quality Result |
| Artifact Publication | R11 | Recovery Results | Published Artifacts |

### 4.3 阶段执行约束

- 各阶段必须有明确输入输出契约。
- 上游阶段失败时，不得伪造下游输入。
- 可独立恢复的其他方法应继续执行。
- 失败结果必须保留诊断。
- 阶段结果必须支持缓存和追踪。
- 取消任务必须停止尚未提交的工作。
- 资源超限必须产生明确状态。

## 5. Method Recovery Orchestration

### 5.1 方法恢复边界

Method 是 M2、M3 和 M4 核心分析的主要执行单元。

方法恢复由以下步骤组成：

```mermaid
flowchart TD
    A["Method Model"] --> B["JVM Semantic Analysis"]
    B --> C["Semantic Validation"]
    C --> D["Method IR Lifting"]
    D --> E["CFG / SSA / Dataflow"]
    E --> F["Expression Recovery"]
    F --> G["Statement Recovery"]
    G --> H["Control Flow Recovery"]
    H --> I["Exception Recovery"]
    I --> J["Variable & Scope Recovery"]
    J --> K["Method AST Construction"]
    K --> L["Method Validation"]
    L --> M["Method Recovery Result"]
```

### 5.2 方法恢复依赖

| 阶段 | 依赖 |
|---|---|
| JVM Semantic | M1 Method Code、Constant Pool |
| IR Lifting | M1 Bytecode、M2 FrameState、StackEffect |
| CFG | M1 Code、ExceptionTable |
| SSA | M3 CFG、Method IR |
| Expression | M3 IR、SSA、Def-Use |
| Statement | Expression Recovery |
| Control Flow | CFG、Dominance、Loop Analysis、Statement |
| Exception | ExceptionTable、Exceptional CFG、SSA、Statement |
| Variable & Scope | LocalVariableTable、SSA、M4 Semantic Model |
| AST | 所有已恢复的语义节点 |

### 5.3 方法执行策略

方法之间可以并行执行，但同一个方法内部必须遵守依赖顺序。

```mermaid
flowchart TD
    A["Class Model"] --> B["Method Manifest"]
    B --> C["Method A"]
    B --> D["Method B"]
    B --> E["Method C"]
    C --> F["Method Result A"]
    D --> G["Method Result B"]
    E --> H["Method Result C"]
    F --> I["Class Assembly"]
    G --> I
    H --> I
```

### 5.4 方法分类

```rust
pub enum MethodKind {
    Ordinary,
    Constructor,
    StaticInitializer,
    InstanceInitializer,
    Abstract,
    Native,
    Synthetic,
    Bridge,
}
```

### 5.5 特殊方法处理

| 方法类型 | 策略 |
|---|---|
| 普通方法 | 标准恢复流程 |
| Constructor | 保留构造语义和初始化顺序 |
| Static Initializer | 恢复静态初始化逻辑 |
| Instance Initializer | 与构造方法协同处理 |
| Abstract | 恢复声明，不执行方法分析 |
| Native | 恢复声明，标记无方法体 |
| Synthetic | 根据可恢复语义处理 |
| Bridge | 保留桥接方法语义，不随意删除 |

### 5.6 构造方法与实例初始化

Java 源码中的实例初始化块可能在多个构造方法中被编译器内联。

V1 必须区分：

- 原始构造方法。
- 可识别的实例初始化逻辑。
- `this()` 构造器委托。
- `super()` 调用。
- 编译器生成的初始化序列。

只有证据足够时才恢复为 Instance Initializer。

不得因为多个构造方法存在相同字节码片段，就直接推断其一定来自同一个初始化块。

## 6. Class Recovery Orchestration

### 6.1 Class Recovery 目标

将同一个 Class 中的字段、方法、构造方法、初始化逻辑和嵌套类型组织成完整 Java Type AST。

### 6.2 Class Recovery 流程

```mermaid
flowchart TD
    A["Class Model"] --> B["Class Metadata Recovery"]
    A --> C["Field Recovery"]
    A --> D["Method Recovery"]
    A --> E["Constructor Recovery"]
    A --> F["Initializer Recovery"]
    A --> G["Nested Type Discovery"]
    B --> H["Class Semantic Model"]
    C --> H
    D --> H
    E --> H
    F --> H
    G --> H
    H --> I["Class AST Assembly"]
    I --> J["Class AST Validation"]
    J --> K["Class Recovery Result"]
```

### 6.3 Class 内容

至少包括：

- Package。
- Class Name。
- Access Flags。
- Superclass。
- Interfaces。
- Generic Signature。
- Annotations。
- Fields。
- Constructors。
- Methods。
- Initializers。
- Nested Types。
- Record Components。
- Enum Constants。

不支持的结构必须保留 Unsupported 状态。

### 6.4 成员顺序

Class 成员的恢复顺序必须明确。

优先考虑：

1. Class 文件中实际存在的成员顺序。
2. 原始字段和方法声明顺序的可用线索。
3. 结构语义要求。
4. 确定性的稳定排序策略。

必须注意：Class 文件成员排列不一定完整保留原始源码的声明顺序。

因此不得将 Class 文件顺序直接宣称为原始源码顺序。

### 6.5 Field Recovery

字段恢复需要：

- Field Descriptor。
- ConstantValue。
- Signature。
- Annotation。
- Access Flags。
- Synthetic/Deprecated 信息。
- 字段名称和来源。

字段初始化表达式可能来自 `<clinit>` 或构造方法。

字段声明与初始化表达式的对应必须有明确证据。

### 6.6 Nested Type Recovery

嵌套类型需要综合：

- InnerClasses。
- EnclosingMethod。
- NestHost。
- NestMembers。
- Class 文件命名。
- 访问标志。
- 相关类输入。

如果缺少嵌套 Class 文件，只能恢复当前可用部分。

不得仅凭 `$` 命名形式推断嵌套类型的完整语义。

## 7. Compilation Unit Assembly

### 7.1 目标

将一个或多个 Type AST 组织成 Java Compilation Unit。

### 7.2 处理内容

- Package Declaration。
- Import Declarations。
- Top-level Types。
- Nested Types。
- Type Reference Resolution。
- Name Conflict Resolution。
- Source File Naming。

### 7.3 多 Class 输入

必须区分：

- 一个 Compilation Unit 中的多个顶层类型。
- 独立的 Class 文件。
- 内部类。
- 匿名类。
- 编译器生成的辅助类。

Class 文件本身不能完整证明原始源码文件边界。

因此，V1 默认采用可验证的类型归属关系和显式用户配置组织 Compilation Unit。

### 7.4 Compilation Unit 约束

- 不得将不相关 Class 强行合并。
- 不得因文件名相同就认定类型属于同一源码文件。
- 不得丢弃重复或冲突的类型声明。
- Import Resolver 复用 M4-009。
- 类型命名冲突必须有确定性处理策略。

## 8. Recovery Task Model

### 8.1 Task 定义

每次恢复操作对应一个 Recovery Task。

```rust
pub struct RecoveryTask {
    pub task_id: RecoveryTaskId,
    pub request: RecoveryRequest,
    pub state: RecoveryTaskState,
    pub created_at: Timestamp,
    pub started_at: Option<Timestamp>,
    pub completed_at: Option<Timestamp>,
}
```

### 8.2 Task 状态

```rust
pub enum RecoveryTaskState {
    Created,
    Validating,
    Discovering,
    Parsing,
    Analyzing,
    Recovering,
    Generating,
    Assessing,
    Publishing,
    Completed,
    CompletedWithWarnings,
    PartiallyCompleted,
    Failed,
    Cancelled,
    ResourceLimited,
}
```

### 8.3 状态迁移

```mermaid
stateDiagram-v2
    [*] --> Created
    Created --> Validating
    Validating --> Discovering
    Discovering --> Parsing
    Parsing --> Analyzing
    Analyzing --> Recovering
    Recovering --> Generating
    Generating --> Assessing
    Assessing --> Publishing
    Publishing --> Completed
    Publishing --> CompletedWithWarnings
    Publishing --> PartiallyCompleted
    Validating --> Failed
    Parsing --> Failed
    Analyzing --> PartiallyCompleted
    Recovering --> PartiallyCompleted
    Generating --> PartiallyCompleted
    Assessing --> CompletedWithWarnings
    Analyzing --> Cancelled
    Recovering --> Cancelled
    Generating --> Cancelled
```

### 8.4 状态约束

- Task 状态必须单调推进，不允许无依据回退。
- Cancelled 不等于 Failed。
- ResourceLimited 不等于 Unsupported。
- 部分成功必须显式表示。
- Completed 不代表所有质量维度均已验证通过。
- 最终结果必须保留失败和跳过的阶段信息。

## 9. Recovery Request

### 9.1 请求模型

```rust
pub struct RecoveryRequest {
    pub request_id: RecoveryRequestId,
    pub inputs: Vec<RecoveryInput>,
    pub scope: RecoveryScopeDescriptor,
    pub options: RecoveryOptions,
    pub output: RecoveryOutputOptions,
}
```

### 9.2 输入类型

```rust
pub enum RecoveryInput {
    ClassFile {
        path: PathBuf,
    },
    ArchiveFile {
        path: PathBuf,
    },
    Directory {
        path: PathBuf,
    },
}
```

输入适配器负责读取文件和识别容器。

Class 文件解析本身仍由 M1 负责。

### 9.3 Recovery Options

```rust
pub struct RecoveryOptions {
    pub target_java_version: JavaLanguageVersion,
    pub parallelism: usize,
    pub continue_on_method_failure: bool,
    pub include_synthetic_methods: bool,
    pub include_native_methods: bool,
    pub enable_quality_assessment: bool,
    pub enable_source_map: bool,
}
```

### 9.4 默认策略

| 配置 | 默认值 |
|---|---|
| continue_on_method_failure | true |
| include_synthetic_methods | true |
| include_native_methods | true |
| enable_quality_assessment | true |
| enable_source_map | true |
| parallelism | 受 Resource Budget 限制 |

默认值应集中管理，不得在 Desktop、CLI 中分别定义。

## 10. Failure Isolation

### 10.1 设计目标

单个方法失败不应导致整个 Class 或 Project 的恢复任务无条件失败。

### 10.2 故障隔离范围

| 故障范围 | 默认处理 |
|---|---|
| 单个表达式恢复失败 | 方法 Partial |
| 单个语句恢复失败 | 方法 Partial |
| 单个方法恢复失败 | 继续其他方法 |
| 单个 Class 解析失败 | 继续其他独立 Class |
| 单个 Compilation Unit 组装失败 | 保留其他独立单元 |
| 输入容器损坏 | 跳过无法读取的条目并记录诊断 |
| 全局资源耗尽 | 停止或限制整个任务 |

### 10.3 Continue-on-Failure

当 `continue_on_method_failure=true`：

- 失败方法保留失败结果。
- 其他独立方法继续处理。
- Class 级结果标记 Partial。
- 最终报告列出失败方法。

当设置为 false：

- 首个方法失败时停止后续方法调度。
- 已完成结果仍然保留。
- 整体任务状态按实际完成情况确定。

### 10.4 错误传播

必须区分：

- Input Error。
- Parsing Error。
- Semantic Error。
- Analysis Error。
- Recovery Error。
- Generation Error。
- Assessment Error。
- Persistence Error。
- Resource Error。
- Cancellation。

不得将所有错误包装为通用 Decompilation Failed。

## 11. Partial Recovery

### 11.1 设计原则

允许部分恢复，但必须显式暴露未恢复部分。

### 11.2 恢复状态

```rust
pub enum RecoveryStatus {
    Complete,
    Partial,
    Approximate,
    Unsupported,
    Failed,
}
```

### 11.3 状态定义

| 状态 | 含义 |
|---|---|
| Complete | 所有要求的恢复步骤完成 |
| Partial | 部分内容未恢复 |
| Approximate | 存在近似结构或推断 |
| Unsupported | 输入包含当前实现不支持的结构 |
| Failed | 恢复无法产生有效结果 |

### 11.4 Partial Result 要求

必须包含：

- 已恢复节点。
- 未恢复节点。
- Unsupported 节点。
- Unknown 节点。
- 诊断。
- 来源映射。
- 阶段状态。
- 质量评价结果（如果已启用）。

### 11.5 占位节点

如果使用 M4-009 定义的 DiagnosticPlaceholder：

- 必须保留诊断标识。
- 必须标记非语义源码。
- 不得将占位文本标记为 Valid Java Source。
- 不得将其编译失败归因于原始 Java 程序。

## 12. Intermediate Artifact Management

### 12.1 中间产物

编排流程中的主要中间产物：

| 阶段 | 产物 |
|---|---|
| M1 | Class Model |
| M2 | JVM Semantic Result |
| M3 | CFG |
| M3 | Method IR |
| M3 | SSA |
| M3 | Dataflow Result |
| M4 | Expression Result |
| M4 | Statement Result |
| M4 | Control Flow Result |
| M4 | Exception Result |
| M4 | Variable & Scope Result |
| M4 | Java AST |
| M4 | Generated Source |
| M4 | Quality Assessment |

### 12.2 Artifact Identity

每个产物必须有稳定身份。

```rust
pub struct RecoveryArtifactMetadata {
    pub artifact_id: ArtifactId,
    pub task_id: RecoveryTaskId,
    pub parent_artifacts: Vec<ArtifactId>,
    pub stage: RecoveryStage,
    pub content_hash: String,
    pub producer_version: String,
}
```

### 12.3 Artifact Dependency

产物必须记录上游依赖。

例如：

```mermaid
flowchart TD
    A["Class Model"] --> B["JVM Semantic"]
    B --> C["Method IR"]
    C --> D["SSA"]
    D --> E["Method AST"]
    E --> F["Generated Source"]
    F --> G["Quality Assessment"]
```

### 12.4 持久化策略

- 大型中间产物优先存储在 Artifact Storage。
- SQLite 保存元数据、索引和状态。
- 可复用产物由 Cache 管理。
- 不允许将大规模 IR 或 AST JSON 无限制塞入 SQLite。
- 具体存储实现复用 JRX-TECH-010、011、012。

## 13. Incremental Recovery

### 13.1 目标

当输入或配置变化时，仅重新执行受影响的恢复阶段。

### 13.2 失效传播

| 变化 | 必须失效的阶段 |
|---|---|
| Class Bytes 变化 | M1 及全部下游 |
| Class Parser Version 变化 | M1 及依赖下游 |
| Semantic Engine Version 变化 | M2 及依赖下游 |
| IR Engine Version 变化 | M3 及依赖下游 |
| Expression Recovery Version 变化 | Expression 及下游 |
| Control Flow Recovery Version 变化 | Control Flow 及下游 |
| AST Construction Version 变化 | AST 及下游 |
| Source Generation Options 变化 | Generation 及下游 |
| Quality Ruleset 变化 | Assessment |

### 13.3 Cache Key

```rust
pub struct RecoveryCacheKey {
    pub input_hash: String,
    pub engine_version: String,
    pub stage: RecoveryStage,
    pub options_hash: String,
    pub dependency_hashes: Vec<String>,
}
```

### 13.4 增量约束

- 不得只依赖文件名判断输入相同。
- 必须使用内容哈希和依赖版本。
- 缓存结果必须可验证。
- 取消的任务不能发布不完整的缓存产物。
- 部分结果必须明确标记其完整性。

## 14. Parallel Execution

### 14.1 并行范围

V1 允许：

- 多个 Class 并行解析。
- 同一 Class 的独立方法并行分析。
- 多个独立 Compilation Unit 并行生成。

### 14.2 不可并行条件

以下任务必须遵守依赖关系：

- 同一个 Method 的 JVM Frame 顺序处理。
- 同一个 Method 的指令级语义状态传播。
- 同一个 CFG 的依赖性分析。
- 同一个 SSA 构建任务。
- 依赖前序 AST 的结构组装。
- 共享状态的非线程安全操作。

### 14.3 并行约束

- 统一使用 JRX-TECH-007 Task Runtime。
- 统一使用 JRX-TECH-008 Pipeline Runtime。
- 统一使用 JRX-TECH-009 Resource & Cancellation Runtime。
- 不在 Orchestrator 内另建线程池体系。
- 任务调度顺序可以变化，但最终结果必须确定性。

## 15. Resource Budget 与 Cancellation

### 15.1 资源限制

Recovery Task 必须接受资源预算：

```rust
pub struct RecoveryResourceBudget {
    pub max_parallel_tasks: usize,
    pub max_memory_bytes: u64,
    pub max_artifact_bytes: u64,
    pub max_method_count: usize,
    pub max_class_count: usize,
    pub max_execution_duration_ms: u64,
}
```

此处 execution duration 指本地静态分析任务耗时，不是目标 Java 程序执行时间。

### 15.2 取消行为

- 接收取消请求后停止新任务调度。
- 向运行中阶段传递 Cancellation Token。
- 阶段在安全检查点终止。
- 保留已完成的可复用产物。
- 不发布未完成的最终源码。
- 取消状态必须持久化。

### 15.3 资源超限

资源超限必须：

- 记录超限类型。
- 记录实际处理范围。
- 标记受影响的阶段。
- 保留已经完成的结果。
- 不将结果标记为 Complete。

## 16. Recovery Result Model

### 16.1 总体结果

```rust
pub struct RecoveryResult {
    pub task_id: RecoveryTaskId,
    pub status: RecoveryStatus,
    pub scope: RecoveryScopeDescriptor,
    pub classes: Vec<ClassRecoveryResult>,
    pub compilation_units: Vec<CompilationUnitRecoveryResult>,
    pub diagnostics: Vec<RecoveryDiagnostic>,
    pub quality: Option<QualityAssessmentResult>,
    pub artifacts: Vec<RecoveryArtifactMetadata>,
    pub summary: RecoverySummary,
}
```

### 16.2 Method Result

```rust
pub struct MethodRecoveryResult {
    pub method_id: MethodId,
    pub status: RecoveryStatus,
    pub semantic_result: Option<MethodSemanticModel>,
    pub ast: Option<MethodAst>,
    pub source_span: Option<SourceSpan>,
    pub diagnostics: Vec<RecoveryDiagnostic>,
    pub quality: Option<QualityAssessmentResult>,
}
```

### 16.3 Class Result

```rust
pub struct ClassRecoveryResult {
    pub class_id: ClassId,
    pub status: RecoveryStatus,
    pub semantic_model: Option<ClassSemanticModel>,
    pub ast: Option<ClassAst>,
    pub methods: Vec<MethodRecoveryResult>,
    pub source_artifact: Option<ArtifactId>,
    pub diagnostics: Vec<RecoveryDiagnostic>,
    pub quality: Option<QualityAssessmentResult>,
}
```

### 16.4 Compilation Unit Result

```rust
pub struct CompilationUnitRecoveryResult {
    pub unit_id: CompilationUnitId,
    pub status: RecoveryStatus,
    pub ast: Option<CompilationUnitAst>,
    pub classes: Vec<ClassId>,
    pub source_artifact: Option<ArtifactId>,
    pub diagnostics: Vec<RecoveryDiagnostic>,
    pub quality: Option<QualityAssessmentResult>,
}
```

### 16.5 Summary

```rust
pub struct RecoverySummary {
    pub total_classes: usize,
    pub completed_classes: usize,
    pub partial_classes: usize,
    pub failed_classes: usize,
    pub unsupported_classes: usize,
    pub total_methods: usize,
    pub completed_methods: usize,
    pub partial_methods: usize,
    pub failed_methods: usize,
    pub unsupported_methods: usize,
}
```

统计结果必须由实际结果计算，不得在任务运行过程中提前发布最终计数。

## 17. Diagnostics

### 17.1 诊断模型

```rust
pub struct RecoveryDiagnostic {
    pub diagnostic_id: DiagnosticId,
    pub code: RecoveryDiagnosticCode,
    pub severity: DiagnosticSeverity,
    pub stage: RecoveryStage,
    pub message: String,
    pub scope: EvaluationScope,
    pub evidence_refs: Vec<EvidenceId>,
    pub bytecode_offsets: Vec<u32>,
    pub ast_node_ids: Vec<AstNodeId>,
}
```

### 17.2 诊断严重程度

```rust
pub enum DiagnosticSeverity {
    Fatal,
    Error,
    Warning,
    Info,
}
```

### 17.3 诊断原则

- 诊断必须具有稳定代码。
- 诊断必须标明所属阶段。
- 诊断必须尽可能定位到方法或字节码偏移。
- 相同错误不应无限重复。
- 用户可见描述与内部错误上下文分离。
- 敏感本地路径不应无条件写入外部报告。

## 18. Recovery Orchestrator API

### 18.1 核心接口

```rust
pub trait RecoveryOrchestrator {
    fn execute(
        &self,
        request: RecoveryRequest,
        context: RecoveryExecutionContext,
    ) -> Result<RecoveryResult, RecoveryError>;
}
```

### 18.2 异步接口

具体异步任务生命周期由 JRX-TECH-006 和 JRX-TECH-007 管理。

Application Service 可以向 Desktop 和 CLI 暴露：

```rust
pub trait RecoveryApplicationService {
    fn submit(
        &self,
        request: RecoveryRequest,
    ) -> Result<RecoveryTaskId, RecoveryError>;

    fn status(
        &self,
        task_id: RecoveryTaskId,
    ) -> Result<RecoveryTaskStatus, RecoveryError>;

    fn result(
        &self,
        task_id: RecoveryTaskId,
    ) -> Result<Option<RecoveryResult>, RecoveryError>;

    fn cancel(
        &self,
        task_id: RecoveryTaskId,
    ) -> Result<(), RecoveryError>;
}
```

### 18.3 内部阶段接口

```rust
pub trait RecoveryStageExecutor {
    fn stage(&self) -> RecoveryStage;

    fn execute(
        &self,
        context: &RecoveryStageContext,
    ) -> Result<RecoveryStageResult, RecoveryStageError>;
}
```

### 18.4 API 约束

- Orchestrator 不直接访问 GUI。
- Orchestrator 不依赖 CLI 参数。
- Orchestrator 不依赖 Agent Skill 文件。
- 各阶段通过明确的服务接口调用。
- 持久化通过 Application Ports。
- 不允许通过全局可变状态传递恢复上下文。

## 19. Desktop、CLI 与 Agent Skill 集成

### 19.1 统一调用关系

```mermaid
flowchart TD
    A["Classveil Desktop"] --> D["Recovery Application Service"]
    B["classveil CLI"] --> D
    C["classveil-java-analysis Skill"] --> B
    D --> E["Recovery Orchestrator"]
    E --> F["Core Engine"]
    E --> G["Persistence"]
    E --> H["Artifact Storage"]
```

### 19.2 Desktop

Desktop 负责：

- 输入文件选择。
- 恢复范围配置。
- 任务进度展示。
- 方法和类级恢复状态。
- 源码浏览。
- 诊断展示。
- 质量报告展示。

Desktop 不实现独立恢复算法。

### 19.3 CLI

CLI 负责：

- 接收输入路径。
- 接收恢复参数。
- 提交恢复任务。
- 输出任务状态。
- 导出源码。
- 输出 JSON 或 Markdown 报告。

示例：

```bash
classveil decompile ./app.jar \
  --output ./decompiled \
  --target-java 17 \
  --quality-report markdown
```

具体 CLI 命令及参数定义由 JRX-TECH-014 约束。

### 19.4 Agent Skill

Agent Skill 负责：

- 识别用户的逆向分析目标。
- 选择适当的 CLI 操作。
- 组织命令参数。
- 读取结构化报告。
- 指导后续分析。

Skill 不得直接调用 Engine 内部实现，也不承载恢复算法。

## 20. Result Publication

### 20.1 发布原则

最终源码和质量报告必须通过统一 Artifact Storage 发布。

### 20.2 发布内容

- Java Source。
- Source Map。
- Quality Report。
- Recovery Manifest。
- Diagnostics。
- Artifact Metadata。

### 20.3 原子性

- 单个文件写入应避免产生半写入文件。
- 文件发布成功后再登记完成状态。
- 发布失败必须保留失败诊断。
- 多文件输出应生成可识别的任务清单。
- 不允许将未完成任务误标记为已发布。

### 20.4 输出目录策略

默认不覆盖用户已有文件。

覆盖行为必须由显式配置授权，并保留输出冲突诊断。

## 21. Determinism 与 Reproducibility

### 21.1 确定性要求

相同输入、引擎版本、规则版本和配置，应产生相同语义结果。

### 21.2 允许变化的内容

以下信息可以变化，但不能影响语义产物：

- Task ID。
- 时间戳。
- 运行时诊断顺序。
- 并行调度顺序。

### 21.3 稳定输出

必须保证：

- 类型排序确定。
- 成员排序确定。
- Import 排序确定。
- AST 节点身份稳定策略明确。
- Source Generation 确定。
- Quality Assessment 规则版本固定。

## 22. Testing

### 22.1 测试层次

| 层次 | 测试目标 |
|---|---|
| Unit | Task、Result、State Model |
| Component | 各 Stage Executor |
| Integration | Method Recovery |
| Integration | Class Recovery |
| Integration | Compilation Unit Assembly |
| Failure Injection | 阶段失败隔离 |
| Cancellation | 取消与资源清理 |
| Incremental | 缓存与增量恢复 |
| Determinism | 并行与串行结果一致 |
| End-to-End | CLI 完整恢复流程 |

### 22.2 核心测试场景

必须覆盖：

1. 单个普通方法恢复。
2. 多方法并行恢复。
3. 单方法失败、其他方法成功。
4. 单个 Class 解析失败。
5. 多 Class 输入。
6. 嵌套 Class。
7. 匿名 Class。
8. Enum。
9. Interface。
10. Record。
11. Abstract Method。
12. Native Method。
13. Synthetic Method。
14. Bridge Method。
15. Static Initializer。
16. 多构造方法。
17. `this()` 构造器委托。
18. 部分异常恢复。
19. Unsupported Bytecode。
20. 大型 JAR 输入。
21. Cancellation。
22. Resource Limited。
23. Artifact Publication Failure。
24. Incremental Recovery。
25. Cache Invalidation。
26. Serial/Parallel Determinism。
27. Quality Assessment Failure。
28. Compilation Unit Name Conflict。

### 22.3 测试判定

必须区分：

- 代码实现已存在。
- 测试已执行。
- 测试已通过。
- 工程验收已通过。

不能将测试计划当作实际测试结果。

## 23. 验收标准

| 编号 | 验收项目 | 通过条件 |
|---|---|---|
| AC-001 | Recovery Scope | 四级范围明确 |
| AC-002 | Pipeline | 阶段依赖完整 |
| AC-003 | Method Orchestration | 方法恢复流程可编排 |
| AC-004 | Class Orchestration | Class 成员组织正确 |
| AC-005 | Compilation Unit | 编译单元组装有边界 |
| AC-006 | Task State | 状态迁移有效 |
| AC-007 | Failure Isolation | 单方法失败可隔离 |
| AC-008 | Partial Recovery | 部分结果完整保留 |
| AC-009 | Artifact Management | 中间产物可追踪 |
| AC-010 | Incremental Recovery | 依赖变化可正确失效 |
| AC-011 | Parallel Execution | 并行调度安全 |
| AC-012 | Cancellation | 取消行为正确 |
| AC-013 | Resource Budget | 资源限制有效 |
| AC-014 | Result Model | 结果模型完整 |
| AC-015 | Diagnostics | 问题定位有效 |
| AC-016 | Quality Integration | 质量评价正确集成 |
| AC-017 | Publication | Artifact 发布可靠 |
| AC-018 | Determinism | 结果可复现 |
| AC-019 | CLI Integration | CLI 使用统一服务 |
| AC-020 | Desktop Integration | Desktop 使用统一服务 |
| AC-021 | Agent Skill Integration | Skill 通过 CLI 调用 |
| AC-022 | End-to-End | 完整恢复流程通过 |

## 24. 架构决策记录

### JRX-M4-ADR-101：Recovery Orchestrator 属于 Application 层

恢复编排不属于 Core Engine 内部算法。

### JRX-M4-ADR-102：Method 是主要分析执行单元

M2、M3 和 M4 方法级分析以 Method 为主要边界。

### JRX-M4-ADR-103：Method Failure Isolation

单方法失败默认不阻断其他独立方法。

### JRX-M4-ADR-104：多级 Recovery Scope

支持 Method、Class、Compilation Unit 和 Project 四级范围。

### JRX-M4-ADR-105：统一 Recovery Result

所有入口共用相同的结果模型。

### JRX-M4-ADR-106：Partial Recovery First

允许部分恢复，但不允许隐瞒未恢复内容。

### JRX-M4-ADR-107：中间产物显式管理

中间结果通过 Artifact Identity 和依赖关系管理。

### JRX-M4-ADR-108：增量恢复依赖内容与版本

缓存失效不能只依赖文件名或时间戳。

### JRX-M4-ADR-109：并行调度复用既有 Runtime

不创建第二套 Task Runtime。

### JRX-M4-ADR-110：统一 Artifact Publication

Desktop、CLI 和 Agent Skill 使用同一产物发布机制。

---

## 25. 本规范交付物

1. Recovery Orchestrator。
2. Recovery Request Model。
3. Recovery Scope Model。
4. Recovery Task Model。
5. Recovery Pipeline。
6. Method Recovery Coordinator。
7. Class Recovery Coordinator。
8. Compilation Unit Assembler。
9. Failure Isolation Mechanism。
10. Partial Recovery Model。
11. Intermediate Artifact Management。
12. Incremental Recovery。
13. Resource Budget Integration。
14. Cancellation Integration。
15. Recovery Result Model。
16. Diagnostic Aggregation。
17. Quality Assessment Integration。
18. Artifact Publication。
19. Desktop/CLI/Agent Skill Integration。

## 26. 后续规范衔接

| 规范 | 内容 | 状态 |
|---|---|---|
| JRX-M4-010 | Source Fidelity & Quality Assessment | 已完成 |
| JRX-M4-011 | Method/Class Recovery Orchestration | 已完成 |
| JRX-M4-012 | M4 测试与验收规范 | 待生成 |

**规范状态：JRX-M4-011 已完成规范编制。**

M4 当前进度：11/12。

下一篇为最后一篇：

**JRX-M4-012《Java Source Recovery 测试与验收规范》**。

该规范将统一 M4 的单元测试、组件测试、集成测试、差分测试、回归测试、语义验证、质量评价和最终验收标准。完成后，M4 规范系列正式收敛为 12 篇，不再扩展新的 M4 架构规范。