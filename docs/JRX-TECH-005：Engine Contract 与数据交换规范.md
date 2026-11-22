# JRX-TECH-005：Engine Contract 与数据交换规范

- **规范编号**：JRX-TECH-005
- **规范名称**：Engine Contract 与数据交换规范
- **所属产品**：Classveil
- **所属系列**：JRX-TECH 技术架构与工程实现系列
- **版本**：1.0
- **状态**：设计基线
- **适用范围**：Engine、Application Services、Task Runtime、Pipeline Runtime、Artifact Storage
- **上游规范**：JRX-TECH-004《Core Engine API 规范》
- **相关核心规范**：JRX-CORE-002、JRX-CORE-003、JRX-CORE-005、JRX-CORE-010、JRX-CORE-011、JRX-CORE-012

---

## 1. 规范目标

本规范定义 Classveil Core Engine 与 Application 层之间的数据交换契约，确保不同 Crate、不同执行阶段以及不同产品入口能够使用一致的数据模型和传输语义。

重点解决以下问题：

1. Engine 输入数据如何表达。
2. 大型 JAR、WAR、ZIP 等归档如何避免一次性加载。
3. Engine 内部模型与跨层 DTO 如何隔离。
4. 数据在 Crate 之间传递时如何管理所有权和生命周期。
5. 分析过程中的进度、诊断、结果如何流式交付。
6. 反编译源码、AST、分析报告等大型产物如何交付。
7. 如何定义稳定标识、内容摘要与来源映射。
8. 如何保障 Contract 的版本兼容性。

本规范不重新定义 Engine API 的具体功能，而是定义 API 使用的数据契约。

## 2. 设计原则

| 原则 | 说明 |
|---|---|
| Contract First | 跨 Crate 数据交换必须遵循统一契约 |
| Typed Data | 优先使用 Rust 强类型结构 |
| Ownership Safety | 数据所有权必须明确 |
| Streaming First | 大型数据优先采用流式处理 |
| Bounded Memory | 避免不受控的内存占用 |
| Stable Identity | 业务对象标识与内容摘要分离 |
| Internal Isolation | 内部 IR 不直接暴露给 Application |
| Storage Independence | Engine 不决定产物的最终存储位置 |
| Version Compatibility | 契约必须支持版本演进 |
| Offline Friendly | 不依赖网络、RPC 或远程服务 |

## 3. Contract 分层

### 3.1 总体结构

Contract 分为六类：

| 层级 | 类型 | 主要职责 |
|---|---|---|
| L1 | Request Contract | 描述分析请求和输入 |
| L2 | Response Contract | 描述执行结果 |
| L3 | Event Contract | 描述执行过程中的事件 |
| L4 | Artifact Contract | 描述输出产物 |
| L5 | Diagnostic Contract | 描述问题、警告和诊断 |
| L6 | Identity Contract | 描述对象标识和内容摘要 |

### 3.2 数据交换架构

```mermaid
flowchart TB
    APP[Application Services]
    REQ[Request Contract]
    INPUT[Input Contract]
    ENGINE[Core Engine]
    INTERNAL[Engine Internal Model]
    EVENT[Event Contract]
    RESULT[Response Contract]
    ARTIFACT[Artifact Contract]
    DIAG[Diagnostic Contract]
    SINK[Application Artifact Sink]
    STORE[Artifact Storage]

    APP --> REQ
    REQ --> INPUT
    INPUT --> ENGINE
    ENGINE <--> INTERNAL
    ENGINE --> EVENT
    ENGINE --> RESULT
    ENGINE --> ARTIFACT
    ENGINE --> DIAG
    ARTIFACT --> SINK
    SINK --> STORE
    EVENT --> APP
    RESULT --> APP
    DIAG --> APP
```

### 3.3 边界约束

必须遵循以下约束：

1. Application 只能依赖公开 Contract，不得依赖 Engine 内部 IR。
2. Engine 不得依赖 Application 的具体实现。
3. Contract 不得引用 SQLite Entity。
4. Contract 不得暴露具体文件系统路径作为持久化标识。
5. Contract 不得暴露 GUI 状态或 CLI 输出格式。
6. Engine 内部模型可以比 Contract 更丰富，但不得直接泄漏到跨层接口。

## 4. Request Contract

### 4.1 请求结构

请求契约描述一次分析任务的输入条件。

建议结构：

```rust
pub struct EngineRequest {
    pub request_id: RequestId,
    pub input: EngineInput,
    pub profile: AnalysisProfile,
    pub options: AnalysisOptions,
    pub limits: ResourceLimits,
}
```

其中：

- `request_id`：本次请求标识。
- `input`：待分析输入。
- `profile`：分析配置档位。
- `options`：功能选项。
- `limits`：资源约束。

请求对象应保持不可变语义。执行期间如需修改配置，应通过新建请求完成，不允许隐式修改已提交请求。

### 4.2 AnalysisProfile

```rust
pub enum AnalysisProfile {
    P0,
    P1,
    P2,
}
```

具体分析范围遵循 JRX-CORE-012 的定义。

Profile 只负责声明分析深度，不直接承担资源配额配置职责。

### 4.3 AnalysisOptions

```rust
pub struct AnalysisOptions {
    pub generate_source: bool,
    pub generate_ast: bool,
    pub analyze_control_flow: bool,
    pub analyze_data_flow: bool,
    pub recover_semantics: bool,
    pub include_debug_info: bool,
}
```

要求：

- 不支持的选项必须产生明确诊断。
- 选项之间的依赖关系必须在请求校验阶段检查。
- 默认值必须集中管理，不得散落在多个入口。
- 新增选项不得改变既有字段的语义。

## 5. Input Contract

### 5.1 输入类型

Classveil V1 定义以下输入类型：

```rust
pub enum EngineInput {
    Class(ClassInput),
    Archive(ArchiveInput),
    ClassCollection(ClassCollectionInput),
}
```

| 输入类型 | 内容 | 典型用途 |
|---|---|---|
| Class | 单个 Class 文件 | 单类反编译 |
| Archive | JAR、WAR、ZIP 等归档 | 完整归档分析 |
| ClassCollection | 多个 Class 输入 | 多类关联分析 |

### 5.2 输入来源抽象

输入来源不得与本地文件系统实现绑定。

建议定义：

```rust
pub enum InputSource {
    Memory(Bytes),
    Stream(Box<dyn Read + Send>),
}
```

以上结构为概念示例，实际实现应根据异步与同步执行模型统一选择，不得同时维护两套互不兼容的输入契约。

对于归档文件，应支持：

- 有界读取。
- 条目级读取。
- 条目元数据读取。
- 按需读取条目内容。
- 取消后及时释放读取资源。

### 5.3 输入元数据

```rust
pub struct InputMetadata {
    pub logical_name: String,
    pub media_type: Option<String>,
    pub declared_size: Option<u64>,
    pub content_hash: Option<ContentHash>,
}
```

`logical_name` 是用户可见的逻辑名称，不是文件系统访问路径。

`media_type` 用于辅助识别输入类型，不得作为唯一格式判断依据。

`declared_size` 仅作为输入声明信息，不能替代实际读取字节数统计。

### 5.4 文件路径语义

Contract 中必须区分：

| 字段 | 含义 | 是否允许作为访问路径 |
|---|---|---|
| logical_name | 逻辑名称 | 否 |
| entry_path | 归档内部条目路径 | 否 |
| source_uri | 来源描述 | 否 |
| local_path | 本地文件路径 | 不进入 Engine 公共 Contract |
| artifact_location | 产物存储位置 | 不由 Engine 决定 |

Engine 不得根据 `logical_name` 或 `source_uri` 自动打开本地文件。

本地文件读取由 Infrastructure 或 Application 的受控输入适配器负责。

### 5.5 Archive Entry Contract

```rust
pub struct ArchiveEntryMetadata {
    pub entry_id: EntryId,
    pub path: ArchiveEntryPath,
    pub compressed_size: Option<u64>,
    pub uncompressed_size: Option<u64>,
    pub compression_method: Option<String>,
    pub crc32: Option<u32>,
}
```

归档条目路径必须执行规范化和安全校验。

至少禁止：

- 绝对路径。
- `../` 路径穿越。
- 空路径和非法路径编码。
- 重复条目造成的结果歧义。
- 超出资源限制的解压操作。

重复条目必须保留冲突诊断，不能静默覆盖。

### 5.6 归档安全策略

| 风险 | 控制措施 |
|---|---|
| ZIP Bomb | 限制实际解压字节数及压缩比 |
| 超大条目 | 单条目大小上限 |
| 超大归档 | 总解压大小上限 |
| 条目数量攻击 | 最大条目数量 |
| 路径穿越 | 归档路径规范化 |
| 重复条目 | 冲突检测和诊断 |
| 畸形数据 | 解析边界检查 |
| 无限读取 | 输入读取超时或取消机制 |

所有限制必须由 ResourceLimits 统一约束。

## 6. Data Ownership 与生命周期

### 6.1 所有权原则

数据在跨 Crate 传递时必须具有清晰的所有权语义。

| 数据类型 | 推荐方式 | 说明 |
|---|---|---|
| 小型元数据 | Owned Struct | 直接转移所有权 |
| 不可变字节数据 | `Bytes` 或 `Arc<[u8]>` | 支持共享读取 |
| 大型归档内容 | Stream | 避免整体载入 |
| 内部分析结构 | Engine Internal Ownership | 由 Engine 管理 |
| 产物内容 | Stream / Chunk | 交由 Artifact Sink 接收 |
| 诊断信息 | Owned Struct | 可独立保存 |

### 6.2 生命周期约束

禁止将复杂的 Rust 生命周期暴露给 Application API 消费者。

推荐：

- API 输入采用 Owned 数据结构。
- 内部解析阶段允许借用数据。
- 跨任务共享使用 `Arc` 或不可变共享缓冲区。
- 大型输入使用受控流。
- 任务结束后释放内部临时数据。

不推荐将 Engine 公共接口设计为大量生命周期参数，例如：

```rust
pub struct PublicRequest<'a> {
    pub bytes: &'a [u8],
}
```

这类设计会将 Engine 内部生命周期复杂度传播至 Application、CLI 和 Desktop。

### 6.3 复制策略

允许必要的数据复制，但必须避免无意义的重复复制。

重点控制：

1. 输入文件整体复制。
2. Archive Entry 重复解压。
3. Class 字节数组多次转换。
4. 大型 AST 在多个层级重复克隆。
5. 源码文本与产物存储之间的重复缓冲。

性能优化不得破坏所有权安全和任务隔离。

## 7. Event Contract

### 7.1 事件模型

执行过程采用结构化事件传递。

```rust
pub struct EngineEventEnvelope {
    pub task_id: TaskId,
    pub sequence: u64,
    pub timestamp: Timestamp,
    pub event: EngineEvent,
}
```

事件类型：

```rust
pub enum EngineEvent {
    TaskStarted(TaskStartedEvent),
    StageStarted(StageStartedEvent),
    StageProgress(StageProgressEvent),
    EntryCompleted(EntryCompletedEvent),
    DiagnosticReported(Diagnostic),
    ArtifactProduced(ArtifactDescriptor),
    TaskCompleted(TaskCompletedEvent),
    TaskFailed(TaskFailedEvent),
    TaskCancelled(TaskCancelledEvent),
}
```

### 7.2 事件语义

| 事件 | 含义 |
|---|---|
| TaskStarted | 任务正式开始 |
| StageStarted | 分析阶段开始 |
| StageProgress | 阶段进度变化 |
| EntryCompleted | 一个归档条目处理完成 |
| DiagnosticReported | 产生诊断 |
| ArtifactProduced | 产生新产物 |
| TaskCompleted | 任务成功结束 |
| TaskFailed | 任务失败 |
| TaskCancelled | 任务取消 |

### 7.3 事件顺序

每个任务必须具有独立的递增序列号。

约束：

1. 同一任务的事件序列号严格递增。
2. 事件不得跨任务混淆。
3. 任务终态事件最多出现一次。
4. 终态事件后不得再产生普通执行事件。
5. 允许不同任务之间并发交错。
6. 不保证不同任务之间的全局事件顺序。

### 7.4 进度事件

```rust
pub struct StageProgressEvent {
    pub stage_id: StageId,
    pub completed_units: Option<u64>,
    pub total_units: Option<u64>,
    pub percentage: Option<f32>,
    pub message: Option<String>,
}
```

进度要求：

- 百分比范围为 0 至 100。
- 未知总量时允许不提供百分比。
- 不得通过估算伪造精确进度。
- 阶段进度与整体任务进度必须区分。
- 进度事件应进行合并或节流，避免高频事件淹没消费者。

### 7.5 背压机制

事件消费者可能慢于 Engine 生产者。

必须支持有界事件缓冲：

```text
Engine Producer
      |
      v
Bounded Event Channel
      |
      v
Application Consumer
```

当缓冲区满时：

- 不得无限增加内存。
- 低优先级进度事件允许合并。
- 诊断、产物描述和终态事件不得静默丢弃。
- 必须支持消费者取消。
- 产物内容不得通过无界事件队列传输。

## 8. Response Contract

### 8.1 统一响应结构

```rust
pub struct EngineResponse {
    pub task_id: TaskId,
    pub status: ExecutionStatus,
    pub summary: ExecutionSummary,
    pub artifacts: Vec<ArtifactDescriptor>,
    pub diagnostics: Vec<Diagnostic>,
    pub quality_report: Option<QualityReport>,
}
```

### 8.2 执行状态

```rust
pub enum ExecutionStatus {
    Completed,
    CompletedWithWarnings,
    Partial,
    Failed,
    Cancelled,
}
```

状态语义必须与 JRX-TECH-004 保持一致。

### 8.3 部分成功

部分成功是 Classveil 必须支持的正式结果。

例如：

- 一个 JAR 包含 100 个 Class，其中 90 个反编译成功。
- 5 个 Class 只能完成解析。
- 3 个 Class 不受支持。
- 2 个 Class 解析失败。

此时任务可以返回 `Partial`，并保留全部可用结果。

不得因为单个 Class 失败而默认丢弃整个归档的分析结果。

## 9. Artifact Contract

### 9.1 产物类型

```rust
pub enum ArtifactKind {
    DecompiledSource,
    JavaAst,
    ClassMetadata,
    BytecodeReport,
    ControlFlowReport,
    DataFlowReport,
    TypeAnalysisReport,
    DiagnosticReport,
    QualityReport,
}
```

### 9.2 ArtifactDescriptor

```rust
pub struct ArtifactDescriptor {
    pub artifact_id: ArtifactId,
    pub kind: ArtifactKind,
    pub logical_name: String,
    pub media_type: String,
    pub size: Option<u64>,
    pub content_hash: Option<ContentHash>,
}
```

ArtifactDescriptor 仅描述产物，不负责定义其最终存储位置。

### 9.3 产物交付模式

| 模式 | 使用场景 | 处理方式 |
|---|---|---|
| Inline | 小型产物 | 内存直接返回 |
| Stream | 大型产物 | 流式传输 |
| Chunk | 超大产物 | 分块传输 |
| Descriptor | 已交付产物 | 仅返回元数据 |

### 9.4 Artifact Sink

Engine 不得直接写入 Application 的 SQLite 数据库或产品目录。

产物通过受控交付接口传递：

```rust
pub trait ArtifactSink {
    fn begin(&mut self, descriptor: ArtifactDescriptor)
        -> Result<ArtifactWriter, ArtifactError>;
}
```

以上为概念示例。具体实现应支持异步或同步执行模型的一致选择。

职责划分：

- Engine：生成产物内容。
- Application：协调产物交付。
- Infrastructure：实现实际存储。
- Artifact Storage：负责文件持久化、索引及生命周期。

### 9.5 产物完整性

每个可持久化产物应支持：

- 字节大小。
- 内容摘要。
- 逻辑名称。
- 产物类型。
- MIME 类型。
- 完整写入确认。

内容摘要应在实际内容完整生成后确认，不能仅使用预估值。

## 10. Diagnostic Contract

### 10.1 诊断结构

```rust
pub struct Diagnostic {
    pub diagnostic_id: DiagnosticId,
    pub code: DiagnosticCode,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub location: Option<SourceLocation>,
    pub related_locations: Vec<SourceLocation>,
    pub context: Option<DiagnosticContext>,
}
```

### 10.2 诊断级别

```rust
pub enum DiagnosticSeverity {
    Info,
    Warning,
    Error,
    Fatal,
}
```

### 10.3 诊断分类

| 类别 | 示例 |
|---|---|
| Input | 输入格式不合法 |
| Archive | 归档结构异常 |
| ClassFile | Class 文件解析失败 |
| Bytecode | 字节码结构异常 |
| Semantic | 语义恢复不完整 |
| Decompiler | 反编译失败 |
| Resource | 资源限制触发 |
| Compatibility | 不支持的版本特性 |
| Artifact | 产物生成或交付失败 |

诊断代码必须稳定、可枚举、可测试。

不得使用自然语言 message 作为程序判断条件。

## 11. Source Mapping Contract

### 11.1 目标

源码恢复结果必须保留从生成源码到原始 Class、Method 和 Bytecode 的关联信息。

```mermaid
flowchart LR
    BYTECODE[Bytecode Location]
    METHOD[Method Location]
    CLASS[Class Location]
    AST[Java AST Node]
    SOURCE[Generated Source Range]

    BYTECODE --> METHOD
    METHOD --> CLASS
    CLASS --> AST
    AST --> SOURCE
```

### 11.2 位置模型

```rust
pub struct SourceLocation {
    pub class_id: Option<ClassId>,
    pub method_id: Option<MethodId>,
    pub bytecode_offset: Option<u32>,
    pub source_range: Option<SourceRange>,
}
```

源码范围：

```rust
pub struct SourceRange {
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: u32,
    pub end_column: u32,
}
```

### 11.3 映射约束

1. Bytecode Offset 必须使用原始字节码位置。
2. Method ID 必须在所属 Class 范围内稳定。
3. Source Range 使用生成源码的行列坐标。
4. 无法建立精确映射时允许为空。
5. 不得将推测映射标记为精确映射。
6. 映射关系必须能够表达一对多和多对一。

## 12. Identity 与 Content Hash

### 12.1 标识体系

Classveil 必须区分对象身份与内容身份。

| 标识 | 用途 | 稳定性 |
|---|---|---|
| RequestId | 请求标识 | 请求生命周期内 |
| TaskId | 任务标识 | 任务生命周期内 |
| EntryId | 归档条目标识 | 归档分析范围内 |
| ClassId | Class 对象标识 | 分析对象范围内 |
| MethodId | 方法标识 | Class 范围内 |
| ArtifactId | 产物标识 | 产物生命周期内 |
| DiagnosticId | 诊断标识 | 诊断记录生命周期内 |
| ContentHash | 内容摘要 | 内容不变时稳定 |

### 12.2 ContentHash

V1 推荐采用 SHA-256。

```rust
pub struct ContentHash {
    pub algorithm: HashAlgorithm,
    pub value: String,
}
```

```rust
pub enum HashAlgorithm {
    Sha256,
}
```

内容摘要必须基于实际字节计算。

### 12.3 内容身份与对象身份分离

例如两个不同 JAR 中可能包含字节完全相同的 Class：

- 它们可以具有相同的 ContentHash。
- 它们在不同归档中的 EntryId 可以不同。
- 它们的分析任务可以具有不同 TaskId。

不得将 ContentHash 直接用作所有业务对象的唯一主键。

## 13. 序列化契约

### 13.1 基本原则

Classveil V1 的本地调用以 Rust 强类型结构为主要交换方式。

不得为了本地函数调用强行引入 JSON 序列化。

### 13.2 Serde 使用范围

允许使用 serde 的场景：

- 配置文件。
- 诊断报告导出。
- 任务摘要持久化。
- 结构化分析报告。
- 测试 Fixture。
- 后续明确设计的跨进程交换。

不允许：

- 将大型 Class 字节数组编码成 JSON Base64 作为常规传输方式。
- 将内部 IR 无条件序列化为公开数据模型。
- 通过 JSON 字符串代替强类型接口。
- 将 Rust Debug 输出当作稳定序列化格式。

### 13.3 二进制内容

Class 文件、归档条目、源码产物等二进制或大型文本内容，应使用字节缓冲区、流或分块接口交付。

### 13.4 序列化版本

需要持久化的结构必须包含明确的 Schema Version。

```rust
pub struct VersionedPayload<T> {
    pub schema_version: u32,
    pub payload: T,
}
```

Schema Version 与产品版本、Crate 版本分离管理。

## 14. 错误传播与数据完整性

### 14.1 错误边界

错误必须区分：

- 请求校验错误。
- 输入读取错误。
- 解析错误。
- 分析阶段错误。
- 资源限制错误。
- 产物生成错误。
- 产物交付错误。
- 任务取消。
- 系统内部错误。

### 14.2 错误传播原则

1. 可恢复错误转换为 Diagnostic。
2. 不可恢复错误转换为任务终态。
3. 单条目错误不应无条件升级为整个任务失败。
4. 资源限制触发必须产生可识别诊断。
5. 取消操作必须保留已完成结果。
6. 产物交付失败必须明确标记，不得报告产物已成功持久化。

### 14.3 数据完整性

所有跨层传输的数据必须遵循：

- 输入完整性可验证。
- 产物完整性可验证。
- 事件关联关系可验证。
- 诊断关联对象可识别。
- 任务终态唯一。
- 部分结果不丢失。

## 15. Contract Versioning

### 15.1 版本策略

Contract 版本与产品版本分离。

建议采用：

```rust
pub struct ContractVersion {
    pub major: u16,
    pub minor: u16,
}
```

| 变化 | 版本策略 |
|---|---|
| 新增可选字段 | Minor |
| 新增兼容事件类型 | Minor |
| 新增可选枚举扩展 | Minor，但消费者必须支持未知值策略 |
| 删除字段 | Major |
| 修改字段含义 | Major |
| 修改已有字段类型 | Major |
| 修改事件顺序语义 | Major |
| 修改标识规则 | Major |

### 15.2 未知值处理

消费者必须考虑未来扩展：

- 不认识的诊断代码不得导致崩溃。
- 不认识的非关键元数据可以忽略。
- 不认识的关键执行状态必须安全失败。
- 产物类型无法识别时不得误判为其他类型。

### 15.3 兼容性测试

必须提供 Contract Compatibility Tests，验证：

- 新旧版本字段兼容性。
- 枚举扩展处理。
- 序列化和反序列化。
- 持久化 Schema 迁移。
- 事件顺序约束。
- 标识稳定性。

## 16. Crate 边界约束

建议 Contract 归属：

| Crate | 职责 |
|---|---|
| `classveil-contract` | 公共数据契约 |
| `classveil-engine` | Engine Facade 与执行入口 |
| `classveil-engine-model` | Engine 内部模型 |
| `classveil-application` | 请求编排与结果协调 |
| `classveil-artifact` | 产物抽象与交付接口 |
| `classveil-diagnostics` | 诊断类型及代码体系 |

以上是职责划分，不意味着必须将每个模块立即拆成独立 Crate。若拆分会造成过度依赖管理，可先在现有 Workspace 内部模块化实现。

依赖约束：

```mermaid
flowchart TB
    CONTRACT[classveil-contract]
    ENGINE[classveil-engine]
    MODEL[classveil-engine-model]
    APP[classveil-application]
    ARTIFACT[classveil-artifact]
    DIAG[classveil-diagnostics]

    ENGINE --> CONTRACT
    ENGINE --> MODEL
    ENGINE --> DIAG
    APP --> CONTRACT
    APP --> ENGINE
    APP --> ARTIFACT
    ARTIFACT --> CONTRACT
    DIAG --> CONTRACT
```

关键约束：

- `classveil-contract` 不依赖 Engine。
- Engine 内部模型不直接暴露给 Application。
- Application 通过 Contract 消费 Engine 结果。
- Artifact 实现不得反向依赖 Desktop 或 CLI。
- Diagnostics 不得依赖 GUI 展示组件。

## 17. 完整数据交换流程

```mermaid
sequenceDiagram
    participant UI as Desktop/CLI
    participant APP as Application
    participant ENG as Engine
    participant SRC as Input Source
    participant SINK as Artifact Sink
    participant STORE as Artifact Storage

    UI->>APP: 提交请求
    APP->>APP: 校验 Request Contract
    APP->>ENG: 提交 Engine Request
    ENG->>SRC: 读取输入
    SRC-->>ENG: 输入数据/归档条目
    ENG-->>APP: TaskStarted
    ENG-->>APP: StageProgress
    ENG->>ENG: 解析与分析
    ENG-->>APP: DiagnosticReported
    ENG->>SINK: 交付产物内容
    SINK->>STORE: 持久化产物
    STORE-->>SINK: 完整性确认
    SINK-->>APP: ArtifactDescriptor
    ENG-->>APP: TaskCompleted
    APP-->>UI: EngineResponse
```

## 18. V1 实施范围

### 18.1 必须实现

- 统一 Request Contract。
- 统一 Response Contract。
- 统一 Diagnostic Contract。
- 统一 Artifact Descriptor。
- 输入元数据和逻辑路径模型。
- Class、Archive、ClassCollection 输入模型。
- 有界流式读取。
- 事件序列号与任务关联。
- 有界事件缓冲与背压。
- 产物流式交付。
- ContentHash。
- SourceLocation。
- Contract Version。
- 基本兼容性测试。

### 18.2 暂不实现

以下能力不纳入 V1：

- RPC。
- HTTP API。
- Protobuf。
- gRPC。
- 远程 Worker。
- 分布式事件总线。
- 网络流式传输。
- 外部插件二进制协议。
- 跨机器共享 Artifact Storage。

这些能力不是当前 Local-first 产品运行模式的必要条件。

## 19. 测试要求

| 测试类别 | 验证内容 |
|---|---|
| Contract Unit Tests | DTO、枚举、标识 |
| Input Contract Tests | 输入类型和元数据 |
| Archive Security Tests | 路径穿越、重复条目、ZIP Bomb |
| Ownership Tests | 所有权与资源释放 |
| Streaming Tests | 大型归档流式处理 |
| Event Tests | 序列号、事件顺序、终态唯一 |
| Backpressure Tests | 慢消费者与缓冲区上限 |
| Artifact Tests | 产物交付与摘要验证 |
| Diagnostic Tests | 诊断代码和位置映射 |
| Compatibility Tests | Schema 和 Contract 版本兼容 |
| Failure Tests | 部分成功、取消和交付失败 |

## 20. 验收标准

本规范实施完成后，必须满足：

1. Application 与 Engine 之间具有统一、稳定的数据契约。
2. Engine 内部 IR 不泄漏到 Application。
3. 大型归档可以流式读取，不要求整体载入内存。
4. 输入逻辑名称与文件系统访问路径严格分离。
5. 不可信归档输入具有明确的安全限制。
6. 事件具有任务关联和单调递增序列号。
7. 事件通道具有容量上限和背压策略。
8. 进度事件允许合并，但关键事件不可静默丢失。
9. 大型产物支持流式交付。
10. Engine 不负责最终产物存储位置。
11. 诊断可以关联 Class、Method、Bytecode 和源码位置。
12. 内容摘要与业务对象标识相互独立。
13. 取消和部分失败能够保留已完成结果。
14. Contract 版本具有兼容性治理机制。
15. Desktop、CLI 和 Agent Skill 使用同一套数据交换契约。
16. V1 不引入不必要的远程通信基础设施。

## 21. 设计决策汇总

| 决策项 | 最终决策 |
|---|---|
| Contract 实现 | Rust 强类型结构 |
| 数据边界 | 独立 Contract 模型 |
| 输入方式 | Memory + Controlled Stream |
| 大型归档 | Entry-level Streaming |
| 内部数据 | Engine Internal Model |
| 数据所有权 | Owned + Shared Immutable Buffer |
| 执行通知 | Typed Event |
| 事件缓冲 | Bounded Channel |
| 大型产物 | Stream / Chunk |
| 产物持久化 | Application 协调 |
| 内容摘要 | SHA-256 |
| 来源映射 | Class / Method / Bytecode / Source |
| 序列化 | 按持久化和导出场景有限使用 Serde |
| RPC | V1 不引入 |
| 远程执行 | V1 不引入 |

---

**本规范结论**

JRX-TECH-005 确立 Classveil 的统一数据交换边界：通过强类型 Contract 隔离 Engine 内部实现，通过流式输入和产物交付控制内存使用，通过结构化事件和诊断保持执行过程可观察性，通过稳定标识与版本治理保障长期演进。

本规范不要求 Engine 与 Application 采用进程隔离，也不为未来可能出现的远程执行提前引入 RPC 或网络协议。