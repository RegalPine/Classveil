# JRX-TECH-004 Core Engine API 规范

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-TECH-004 |
| 文档名称 | Core Engine API 规范 |
| 所属系列 | JRX-TECH 技术架构与工程实现系列 |
| 版本 | V1.0 |
| 状态 | 正式规范 |
| 产品名称 | Classveil |
| 核心实现 | Rust |
| 所属 Crate | `classveil-engine` |
| API 调用方 | `classveil-application` |
| 适用范围 | Java 静态分析与反编译引擎 |

---

## 1. 文档目的

本规范定义 Classveil 自研 Core Engine 对外提供的统一 API，明确 Engine 与 Application 之间的调用边界、接口职责、输入输出、错误处理和执行约束。

Core Engine 是 Classveil 的核心计算组件。其 API 必须满足：

1. 不依赖 Desktop、CLI 和 Agent。
2. 不依赖 SQLite、用户项目管理和具体文件系统实现。
3. 不执行目标 Java 程序。
4. 支持单 Class 和归档级分析。
5. 支持多种反编译 Pipeline Profile。
6. 支持诊断、部分结果和质量评估。
7. 支持资源约束和取消检查。
8. 允许未来扩展分析能力，而不破坏既有调用契约。

本规范只定义 Engine 对外 API，不定义具体算法内部实现、IR 节点结构和 JVM 指令处理细节。

## 2. API 设计原则

### 2.1 核心原则

| 编号 | 原则 | 说明 |
|---|---|---|
| EAP-001 | Engine Independence | Engine 独立于应用入口和基础设施 |
| EAP-002 | Explicit Input | 输入必须显式声明 |
| EAP-003 | Typed Contract | 使用强类型请求和响应 |
| EAP-004 | Stable Boundary | 不暴露内部算法实现 |
| EAP-005 | Deterministic Result | 相同输入与配置尽可能产生一致结果 |
| EAP-006 | Partial Result | 允许部分恢复结果 |
| EAP-007 | Structured Diagnostics | 诊断信息结构化 |
| EAP-008 | Resource Awareness | 支持资源约束 |
| EAP-009 | Cancellation Support | 支持协作式取消 |
| EAP-010 | Versioned Capability | 支持能力发现和演进 |

### 2.2 API 分层

Engine API 分为四类：

| API 类型 | 职责 |
|---|---|
| Engine Facade API | 对外统一入口 |
| Analysis API | 分析和反编译操作 |
| Capability API | 引擎能力查询 |
| Diagnostic API | 诊断与质量结果访问 |

内部模块 API 不属于公共 API。

## 3. Engine API 总体架构

```mermaid
flowchart TB
    APP["classveil-application"]
    FAC["Engine Facade API"]

    subgraph ENGINE["classveil-engine"]
        CAP["Capability API"]
        INPUT["Input API"]
        ANALYSIS["Analysis API"]
        RESULT["Result API"]
        DIAG["Diagnostic API"]
        ORCH["Decompilation Orchestrator"]

        PARSER["Class Parser"]
        MODEL["Bytecode / JVM Model"]
        IR["IR"]
        STATIC["Static Analysis"]
        AST["Java AST"]
        GEN["Source Generator"]
        QUALITY["Quality Assessment"]
    end

    APP --> FAC
    FAC --> CAP
    FAC --> INPUT
    FAC --> ANALYSIS
    FAC --> RESULT
    FAC --> DIAG

    ANALYSIS --> ORCH
    ORCH --> PARSER
    PARSER --> MODEL
    MODEL --> IR
    IR --> STATIC
    STATIC --> AST
    AST --> GEN
    ORCH --> QUALITY
```

Engine Facade 对外提供统一接口。

Application 不应直接调用 Parser、IR、AST 或 Code Generator 等内部模块。

## 4. API 模块组织

建议 `classveil-engine` 采用以下结构：

```text
classveil-engine/
├── Cargo.toml
└── src/
    ├── lib.rs
    ├── api/
    │   ├── mod.rs
    │   ├── engine.rs
    │   ├── capability.rs
    │   ├── request.rs
    │   ├── response.rs
    │   ├── config.rs
    │   └── error.rs
    ├── diagnostic/
    ├── classfile/
    ├── bytecode/
    ├── jvm/
    ├── ir/
    ├── control_flow/
    ├── data_flow/
    ├── type_inference/
    ├── semantic/
    ├── ast/
    ├── codegen/
    ├── decompile/
    └── quality/
```

`api/` 是唯一对外 API 聚合边界。

内部模块默认私有。

## 5. Engine Facade

### 5.1 接口职责

Engine Facade 负责：

- 暴露引擎能力。
- 接收分析请求。
- 执行分析任务。
- 返回统一结果。
- 管理分析上下文。
- 提供诊断信息。
- 处理取消和资源限制。
- 屏蔽内部 Pipeline 实现细节。

### 5.2 核心 Trait

建议定义：

```rust
pub trait Engine: Send + Sync {
    fn capabilities(&self) -> EngineCapabilities;

    fn inspect(
        &self,
        request: InspectRequest,
        context: &ExecutionContext,
    ) -> Result<InspectResult, EngineError>;

    fn decompile(
        &self,
        request: DecompileRequest,
        context: &ExecutionContext,
    ) -> Result<DecompileResult, EngineError>;

    fn analyze(
        &self,
        request: AnalyzeRequest,
        context: &ExecutionContext,
    ) -> Result<AnalysisResult, EngineError>;
}
```

说明：

- 这是对外逻辑接口示例。
- 具体方法可以采用同步或异步实现，但不得改变语义。
- 如果采用同步接口，Application 负责将耗时计算调度到合适的工作线程。
- `ExecutionContext` 只提供执行控制能力，不承担应用任务管理职责。

### 5.3 Engine 实例

建议提供默认实现：

```rust
pub struct ClassveilEngine {
    config: EngineConfig,
}

impl ClassveilEngine {
    pub fn new(config: EngineConfig) -> Self {
        Self { config }
    }
}
```

Engine 实例应避免保存与单次任务相关的可变状态。

单次任务状态放入独立 ExecutionContext 或内部执行会话。

## 6. 能力发现 API

### 6.1 EngineCapabilities

Engine 应提供能力描述。

```rust
pub struct EngineCapabilities {
    pub engine_version: String,
    pub api_version: String,
    pub supported_class_versions: ClassVersionRange,
    pub input_formats: Vec<InputFormat>,
    pub analysis_modes: Vec<AnalysisMode>,
    pub pipeline_profiles: Vec<PipelineProfile>,
    pub output_formats: Vec<OutputFormat>,
    pub features: Vec<EngineFeature>,
}
```

### 6.2 能力分类

| 能力 | 说明 |
|---|---|
| Class Version | 支持的 Class 文件版本 |
| Input Format | 支持的输入格式 |
| Analysis Mode | 支持的分析模式 |
| Pipeline Profile | 支持的 Pipeline 配置 |
| Output Format | 支持的输出形式 |
| Semantic Recovery | Java 语义恢复能力 |
| Quality Assessment | 质量评估能力 |
| Partial Recovery | 部分恢复能力 |

### 6.3 能力发现原则

- 能力必须反映实际可用实现。
- 不得声明尚未实现的功能。
- 能力版本变化应有明确兼容策略。
- 不得将外部 Decompiler 的能力误报为 Classveil 自研能力。

## 7. 输入模型

### 7.1 EngineInput

Engine 输入应采用明确的类型体系。

```rust
pub enum EngineInput {
    ClassFile(ClassInput),
    Archive(ArchiveInput),
    ClassCollection(ClassCollectionInput),
}
```

输入类型说明：

| 类型 | 说明 |
|---|---|
| ClassFile | 单个 Class 文件 |
| Archive | JAR 或受支持的归档 |
| ClassCollection | 多个 Class 文件的逻辑集合 |

具体归档格式支持情况由能力描述返回。

### 7.2 ClassInput

```rust
pub struct ClassInput {
    pub source_id: SourceId,
    pub bytes: Vec<u8>,
    pub logical_path: Option<String>,
}
```

约束：

- `bytes` 表示输入 Class 文件的字节内容。
- `source_id` 用于结果关联。
- `logical_path` 是逻辑来源标识，不代表可以直接访问的文件路径。
- 不允许 Engine 根据逻辑路径自行访问任意本地文件。

### 7.3 ArchiveInput

```rust
pub struct ArchiveInput {
    pub source_id: SourceId,
    pub entries: Vec<ArchiveEntryInput>,
}

pub struct ArchiveEntryInput {
    pub entry_id: EntryId,
    pub path: String,
    pub bytes: Vec<u8>,
}
```

Engine 应对归档条目执行路径和结构校验。

输入适配层负责归档读取、解压规模控制和基础容器安全检查；Engine 仍必须校验进入解析流程的数据结构。

对于大型归档，实际实现可以采用流式输入接口，避免一次性将全部条目加载到内存。该实现不得改变 Archive 的逻辑语义。

### 7.4 输入大小限制

输入数据必须受到资源约束。

```rust
pub struct InputLimits {
    pub max_class_bytes: u64,
    pub max_archive_entries: u64,
    pub max_total_bytes: u64,
    pub max_entry_bytes: u64,
    pub max_path_length: usize,
}
```

限制值由 Application 根据用户配置和运行环境传入。

Engine 必须执行自身能够验证的限制，不得完全信任上游。

## 8. 请求模型

### 8.1 InspectRequest

用于 Class 结构检查。

```rust
pub struct InspectRequest {
    pub input: EngineInput,
    pub options: InspectOptions,
}

pub struct InspectOptions {
    pub include_constant_pool: bool,
    pub include_methods: bool,
    pub include_fields: bool,
    pub include_attributes: bool,
    pub include_annotations: bool,
}
```

检查操作不应默认执行完整反编译。

### 8.2 DecompileRequest

用于源码恢复。

```rust
pub struct DecompileRequest {
    pub input: EngineInput,
    pub profile: PipelineProfile,
    pub options: DecompileOptions,
}

pub struct DecompileOptions {
    pub target_class: Option<String>,
    pub include_inner_classes: bool,
    pub generate_source: bool,
    pub generate_diagnostics: bool,
    pub generate_quality_report: bool,
}
```

### 8.3 AnalyzeRequest

用于执行独立或组合分析。

```rust
pub struct AnalyzeRequest {
    pub input: EngineInput,
    pub analyses: Vec<AnalysisOperation>,
    pub options: AnalysisOptions,
}

pub enum AnalysisOperation {
    ClassStructure,
    ControlFlow,
    DataFlow,
    TypeInference,
    SemanticRecovery,
    QualityAssessment,
}
```

分析操作应遵循内部依赖关系。

当某项分析依赖其他阶段时，Engine 必须自动补齐必要的前置阶段，或返回明确的配置错误。

## 9. Pipeline Profile

### 9.1 Profile 定义

V1 沿用 CORE 系列定义的三种 Pipeline Profile：

| Profile | 名称 | 目标 |
|---|---|---|
| P0 | Basic Recovery | 基础结构解析和基础源码恢复 |
| P1 | Standard Decompilation | 标准反编译 |
| P2 | Deep Analysis | 深度语义分析和质量评估 |

### 9.2 Profile 行为

**P0 Basic Recovery**

- 完成基础 Class 解析。
- 构建必要的字节码模型。
- 恢复基础方法结构。
- 对无法恢复的结构生成诊断。
- 尽可能生成可读源码。

**P1 Standard Decompilation**

- 执行完整标准分析流程。
- 进行控制流和数据流分析。
- 执行类型推断。
- 进行 Java 语义恢复。
- 生成结构化源码。
- 计算基础质量指标。

**P2 Deep Analysis**

- 执行更完整的语义分析。
- 尝试处理复杂控制流和类型问题。
- 增强诊断信息。
- 执行更完整的质量评估。
- 输出更详细的分析结果。

Profile 是预定义执行策略，不是三个独立引擎。

### 9.3 Profile 扩展

未来可以增加专门分析配置，但必须保持：

- 统一请求模型。
- 统一任务执行语义。
- 统一诊断模型。
- 统一结果模型。

不得通过为每种 Profile 建立独立 API 体系造成接口分裂。

## 10. 执行上下文

### 10.1 ExecutionContext

执行上下文用于提供单次 Engine 调用所需的运行控制信息。

```rust
pub struct ExecutionContext {
    pub cancellation: CancellationToken,
    pub limits: ResourceLimits,
    pub execution_id: ExecutionId,
}
```

### 10.2 ResourceLimits

```rust
pub struct ResourceLimits {
    pub max_memory_bytes: Option<u64>,
    pub max_execution_time_ms: Option<u64>,
    pub max_class_count: Option<u64>,
    pub max_method_count: Option<u64>,
    pub max_output_bytes: Option<u64>,
    pub max_analysis_depth: Option<u32>,
}
```

资源限制应在可以可靠控制的边界上执行。

如果某项资源无法被精确限制，必须明确其限制粒度和误差范围，不得宣称具备无法实现的硬性隔离能力。

### 10.3 CancellationToken

取消应采用协作式机制。

```rust
pub struct CancellationToken {
    // Internal cancellation state.
}

impl CancellationToken {
    pub fn is_cancelled(&self) -> bool {
        // Check cancellation state.
        false
    }

    pub fn check_cancelled(&self) -> Result<(), EngineError> {
        if self.is_cancelled() {
            return Err(EngineError::Cancelled);
        }

        Ok(())
    }
}
```

以上为接口示意。

实现必须允许外部请求取消，并在 Pipeline 阶段边界、循环处理和长时间计算中检查取消状态。

禁止通过强制终止线程作为常规取消机制。

## 11. 结果模型

### 11.1 结果分类

Engine 结果分为：

- 检查结果。
- 分析结果。
- 反编译结果。
- 诊断结果。
- 质量评估结果。

结果模型应支持完整结果和部分结果。

### 11.2 DecompileResult

```rust
pub struct DecompileResult {
    pub execution_id: ExecutionId,
    pub status: ExecutionStatus,
    pub classes: Vec<ClassDecompileResult>,
    pub diagnostics: Vec<EngineDiagnostic>,
    pub quality: Option<QualityReport>,
    pub summary: DecompileSummary,
}
```

### 11.3 ClassDecompileResult

```rust
pub struct ClassDecompileResult {
    pub class_id: ClassId,
    pub class_name: Option<String>,
    pub source: Option<String>,
    pub status: ClassResultStatus,
    pub diagnostics: Vec<EngineDiagnostic>,
}
```

### 11.4 ExecutionStatus

```rust
pub enum ExecutionStatus {
    Completed,
    CompletedWithWarnings,
    Partial,
    Failed,
    Cancelled,
}
```

### 11.5 ClassResultStatus

```rust
pub enum ClassResultStatus {
    Decompiled,
    PartiallyDecompiled,
    ParsedOnly,
    Unsupported,
    Failed,
}
```

### 11.6 结果语义

| 状态 | 含义 |
|---|---|
| Completed | 全部目标成功完成 |
| CompletedWithWarnings | 已完成，但存在警告 |
| Partial | 部分目标完成 |
| Failed | 无法产生有效任务结果 |
| Cancelled | 任务被取消 |

必须区分：

- 任务整体状态。
- 单个 Class 状态。
- 单个方法的恢复状态。
- 诊断严重程度。

不得用单一布尔值表达复杂反编译结果。

## 12. 诊断 API

### 12.1 EngineDiagnostic

```rust
pub struct EngineDiagnostic {
    pub code: DiagnosticCode,
    pub severity: DiagnosticSeverity,
    pub stage: PipelineStage,
    pub message: String,
    pub location: Option<SourceLocation>,
    pub context: Option<DiagnosticContext>,
}
```

### 12.2 DiagnosticSeverity

```rust
pub enum DiagnosticSeverity {
    Info,
    Warning,
    Error,
    Fatal,
}
```

### 12.3 诊断要求

每条诊断必须：

- 有稳定的诊断代码。
- 标明所属 Pipeline Stage。
- 区分错误和警告。
- 尽可能关联 Class、Method 或 Bytecode Location。
- 提供可解释的信息。
- 避免只输出无法定位的通用错误文本。

诊断代码应使用稳定命名空间，便于 Desktop、CLI 和 Skill 统一识别。

### 12.4 诊断与错误的区别

诊断是分析过程中的发现。

错误是 API 调用无法正常完成的原因。

例如：

- 某个方法无法恢复，但其他方法成功：返回部分结果和诊断。
- 输入不是有效 Class 文件，无法开始解析：返回 EngineError。
- 用户主动取消：返回取消状态或明确的取消错误，具体形式由调用模式统一约定。

## 13. 质量评估 API

### 13.1 QualityReport

```rust
pub struct QualityReport {
    pub overall_score: Option<f64>,
    pub metrics: Vec<QualityMetric>,
    pub warnings: Vec<String>,
    pub explanation: Vec<QualityExplanation>,
}
```

### 13.2 QualityMetric

```rust
pub struct QualityMetric {
    pub metric_id: String,
    pub score: Option<f64>,
    pub numerator: Option<u64>,
    pub denominator: Option<u64>,
    pub description: String,
}
```

### 13.3 质量指标

至少支持以下评价维度：

| 维度 | 评价目标 |
|---|---|
| Parse Coverage | Class 解析覆盖 |
| Method Coverage | 方法处理覆盖 |
| Semantic Recovery | 语义恢复程度 |
| Unknown Ratio | 未知结构比例 |
| Partial Ratio | 部分恢复比例 |
| Source Quality | 源码结构质量 |
| Diagnostic Density | 诊断分布和密度 |

质量评分必须具有可解释性。

不得仅通过生成源码的字符数量或文件数量计算反编译质量。

具体评分算法沿用 JRX-CORE-012 定义，并在实现中保持可追溯。

## 14. 错误模型

### 14.1 EngineError

```rust
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("unsupported format: {0}")]
    UnsupportedFormat(String),

    #[error("invalid class file: {0}")]
    InvalidClassFile(String),

    #[error("resource limit exceeded: {0}")]
    ResourceLimitExceeded(String),

    #[error("execution cancelled")]
    Cancelled,

    #[error("analysis failed: {0}")]
    AnalysisFailed(String),

    #[error("internal engine error: {0}")]
    Internal(String),
}
```

### 14.2 错误分类

| 错误类别 | 示例 |
|---|---|
| InputError | 输入为空或格式不合法 |
| FormatError | 不支持的文件格式 |
| ParseError | Class 结构损坏 |
| ResourceError | 超出资源限制 |
| CancellationError | 用户取消任务 |
| AnalysisError | 无法继续分析 |
| InternalError | 引擎内部异常 |

### 14.3 错误处理要求

- 不允许使用字符串错误代替所有错误类型。
- 不允许静默吞掉内部错误。
- 不允许将部分恢复误报为完全失败。
- 不允许将用户输入错误伪装成内部错误。
- 对外错误消息应避免泄露内部敏感数据。
- 详细上下文应保存在诊断信息中。

## 15. 同步执行与并发约束

### 15.1 API 执行模型

V1 Engine API 采用独立调用模型。

每次调用：

- 有独立 ExecutionContext。
- 有独立执行 ID。
- 不共享可变的任务状态。
- 不依赖 GUI 线程。
- 不依赖 CLI 生命周期。

### 15.2 并发安全

Engine 实例在满足 `Send + Sync` 的实现条件下可以被 Application 共享。

但必须保证：

- 单次执行状态相互隔离。
- 取消令牌相互独立。
- 分析缓存具有并发安全性。
- 可变内部状态受到明确保护。
- 并行任务不会突破资源限制。

如果某些内部算法暂不支持并发，应在能力描述或执行配置中明确限制，而不是隐式产生数据竞争。

### 15.3 并行策略

Engine 内部可以使用并行计算，但必须遵守统一资源预算。

不得出现：

- 外层任务并行度与内层分析并行度相乘导致资源失控。
- 同一任务无限制创建线程。
- 大型归档无界并行加载。
- 取消请求无法传递到内部任务。

具体调度策略由 JRX-TECH-007 和 JRX-TECH-008 定义。

## 16. 输入与输出的生命周期

### 16.1 输入生命周期

Engine 不负责用户输入文件的永久存储。

输入数据由调用方提供，并在任务结束后按所有权规则释放。

### 16.2 输出生命周期

Engine 输出应以结构化内存结果或受控数据流形式交付。

V1 推荐：

- 小型元数据通过结构化结果返回。
- 源码通过结果对象或流式输出接口交付。
- 大型分析产物由 Application 协调写入 Artifact Storage。

Engine 不得自行决定用户工作区的最终目录。

### 16.3 避免无界内存占用

对于大规模 JAR：

- 不应默认将所有输入和所有源码同时保留在内存。
- 应支持逐条目处理。
- 应允许分批产生结果。
- 应支持取消和资源检查。
- 应允许 Application 将结果及时交付存储层。

具体流式契约由 JRX-TECH-005 定义。

## 17. API 兼容性与版本治理

### 17.1 API 版本

Engine 应暴露：

- Engine Version。
- API Version。
- Capability Version（如适用）。

Engine 内部算法变化不一定导致 API 版本变化。

### 17.2 兼容性要求

以下变更通常属于破坏性变更：

- 删除公开类型。
- 删除公开方法。
- 修改公共方法的语义。
- 删除必需字段。
- 改变状态含义。
- 改变错误处理语义。
- 改变结果字段的单位或计算定义。

以下变化通常可以兼容：

- 增加新的诊断代码。
- 增加可选能力。
- 增加新的分析指标。
- 增加新的 Pipeline Profile。
- 增加可选配置项。

对 Rust 公共结构体，应谨慎使用允许外部直接构造的字段布局。必要时采用私有字段和构造函数，避免增加字段就破坏外部调用方。

### 17.3 版本策略

V1 可采用：

- 产品版本统一管理。
- Engine API 使用独立语义版本。
- Capability 明确声明实际能力。
- 破坏性 API 变更通过版本升级和迁移说明处理。

## 18. API 测试规范

### 18.1 契约测试

必须验证：

- 请求参数校验。
- 输入格式处理。
- Profile 选择。
- 正常结果结构。
- 部分结果结构。
- 错误模型。
- 取消语义。
- 资源限制。
- 诊断关联。
- 质量评估结果。

### 18.2 回归测试

每次 Engine API 重大变更必须执行：

1. 单 Class 测试。
2. 多 Class 测试。
3. JAR 测试。
4. 畸形 Class 测试。
5. 大型输入测试。
6. 部分恢复测试。
7. 取消测试。
8. 资源限制测试。
9. 结果兼容性测试。

### 18.3 独立测试

Engine 必须能够脱离 Application 和 Infrastructure 独立测试。

测试不能要求：

- 启动 GUI。
- 启动 CLI。
- 连接 SQLite。
- 安装 JDK。
- 启动 JVM。
- 连接网络服务。

## 19. API 验收标准

### 19.1 接口边界

- [ ] 存在统一 Engine Facade。
- [ ] Application 只能通过公开 API 使用 Engine。
- [ ] Engine 内部模块默认私有。
- [ ] 不暴露 IR、AST 等不稳定内部结构，除非明确作为正式能力。
- [ ] 不依赖具体存储实现。

### 19.2 请求与响应

- [ ] 输入类型明确。
- [ ] 请求配置强类型化。
- [ ] 支持单 Class 和归档输入。
- [ ] 支持 P0、P1、P2。
- [ ] 结果支持部分恢复。
- [ ] 诊断结构化。
- [ ] 质量评估可解释。

### 19.3 执行控制

- [ ] 支持取消。
- [ ] 支持资源约束。
- [ ] 单次执行上下文隔离。
- [ ] 不阻塞 GUI 主线程。
- [ ] 不执行目标 Java 程序。
- [ ] 不依赖 JDK/JVM。

### 19.4 演进能力

- [ ] API 版本可识别。
- [ ] 能力发现结果准确。
- [ ] 错误代码稳定。
- [ ] 新增能力不要求重建入口层业务逻辑。
- [ ] API 契约具有自动化测试。

## 20. 规范总结

Classveil Core Engine API 是自研反编译引擎与 Application 之间唯一正式的技术调用边界。

其设计应坚持：

1. 统一入口。
2. 强类型请求。
3. 结构化结果。
4. 可解释诊断。
5. 可量化质量评估。
6. 协作式取消。
7. 资源约束。
8. 稳定版本契约。

Engine 专注 Java 静态分析和源码恢复，Application 专注产品用例和执行编排。两者通过稳定 API 解耦，使引擎算法可以持续演进，而不要求 Desktop、CLI 和 Agent Skill 同步重写业务实现。