# JRX-TECH-006：Application Services 架构规范

- **规范编号**：JRX-TECH-006
- **规范名称**：Application Services 架构规范
- **所属产品**：Classveil
- **所属系列**：JRX-TECH 技术架构与工程实现系列
- **版本**：1.0
- **状态**：设计基线
- **适用范围**：Application、Engine、Task Runtime、Artifact、Persistence、Desktop、CLI、Agent Skill
- **上游规范**：JRX-TECH-001 至 JRX-TECH-005
- **核心关联规范**：JRX-CORE-001、JRX-CORE-012

---

## 1. 规范目标

本规范定义 Classveil Application Services 的职责、模块边界、用例模型、执行协调方式及其与 Engine、Infrastructure、Presentation 的交互规则。

Application Services 是 Classveil 的应用编排层，负责把底层 Engine 能力组织成用户可执行的产品用例。

本层不实现 Java 字节码解析、控制流分析、数据流分析、类型推断和 Java 源码生成。这些能力属于 Core Engine。

本层也不负责 GUI 展示、CLI 命令解析或 Agent 对话行为。

核心目标：

1. 建立统一的应用用例模型。
2. 统一 Desktop、CLI、Agent Skill 的业务执行入口。
3. 协调 Engine、Task Runtime、Artifact Storage 和 Persistence。
4. 管理请求校验、任务生命周期和结果交付。
5. 建立清晰的应用服务与领域服务边界。
6. 避免不同产品入口重复实现业务逻辑。
7. 保证应用层可测试、可替换、可独立演进。

## 2. Application Layer 定位

### 2.1 架构位置

```mermaid
flowchart TB
    subgraph Presentation["Presentation Layer"]
        DESKTOP["Classveil Desktop"]
        CLI["classveil CLI"]
        SKILL["Agent Skill"]
    end

    subgraph Application["Application Layer"]
        FACADE["Application Facade"]
        USECASE["Use Cases"]
        SERVICE["Application Services"]
        COORD["Execution Coordinator"]
        RESULT["Result Coordinator"]
    end

    subgraph Core["Core Layer"]
        DOMAIN["Domain"]
        ENGINE["Core Engine"]
    end

    subgraph Infrastructure["Infrastructure Layer"]
        INPUT["Input Adapters"]
        PERSIST["Persistence"]
        ARTIFACT["Artifact Storage"]
        DIAG["Diagnostics"]
    end

    DESKTOP --> FACADE
    CLI --> FACADE
    SKILL --> CLI

    FACADE --> USECASE
    USECASE --> SERVICE
    SERVICE --> COORD
    SERVICE --> RESULT

    COORD --> ENGINE
    SERVICE --> DOMAIN

    SERVICE --> INPUT
    RESULT --> ARTIFACT
    RESULT --> PERSIST
    SERVICE --> DIAG
```

### 2.2 核心定位

Application Layer 负责：

- 用例入口。
- 用例编排。
- 执行上下文创建。
- 请求校验。
- Engine 调用。
- 任务协调。
- 结果汇总。
- 产物交付。
- 诊断汇总。
- 持久化协调。
- 应用级错误转换。

Application Layer 不负责：

- 字节码解析算法。
- JVM 语义实现。
- 反编译算法。
- AST 构建算法。
- 代码生成算法。
- GUI Widget。
- CLI 参数解析。
- SQLite SQL 语句。
- 文件系统底层操作。

## 3. 设计原则

| 原则 | 说明 |
|---|---|
| Use Case Driven | 以用户可执行用例组织应用服务 |
| Single Application Logic | 所有入口共享应用逻辑 |
| Explicit Orchestration | 执行流程必须明确 |
| Engine Delegation | 计算任务委托 Engine |
| Infrastructure Isolation | 不直接依赖具体基础设施 |
| Transaction Boundary | 明确应用操作的事务边界 |
| Observable Execution | 任务执行过程可观察 |
| Result Preservation | 保留部分成功结果 |
| Idempotent Where Appropriate | 可重试操作具备幂等策略 |
| Testability | 可使用 Mock/Fake Port 独立测试 |

## 4. Application Services 能力划分

### 4.1 能力模块

| 模块 | 职责 |
|---|---|
| Application Facade | 统一应用入口 |
| Use Case Registry | 用例组织和发现 |
| Request Validation | 请求校验 |
| Project Services | 项目及分析工作区管理 |
| Input Services | 输入资源准备 |
| Analysis Services | 反编译和分析用例 |
| Execution Coordinator | Engine 执行协调 |
| Task Services | 任务生命周期管理 |
| Result Services | 结果汇总 |
| Artifact Services | 产物交付协调 |
| Diagnostic Services | 诊断汇总 |
| History Services | 历史记录管理 |
| Export Services | 结果导出协调 |

这些是逻辑职责模块，不要求全部拆分为独立 Crate。

### 4.2 V1 核心用例

| 用例编号 | 用例 | 说明 |
|---|---|---|
| UC-001 | Inspect Class | 检查单个 Class |
| UC-002 | Decompile Class | 反编译单个 Class |
| UC-003 | Inspect Archive | 检查归档结构 |
| UC-004 | Decompile Archive | 批量反编译归档 |
| UC-005 | Analyze Class | 对 Class 执行深度分析 |
| UC-006 | Analyze Archive | 对归档执行分析 |
| UC-007 | Retrieve Task | 查询任务状态和摘要 |
| UC-008 | Cancel Task | 取消运行中的任务 |
| UC-009 | Retrieve Results | 获取分析结果 |
| UC-010 | Export Artifacts | 导出分析产物 |
| UC-011 | Browse History | 查询历史任务 |
| UC-012 | Compare Results | 比较已有分析结果 |

UC-012 是否在首个可交付版本启用，取决于结果比较能力的具体实现，不应因此扩大 Application Layer 的职责范围。

## 5. Application Facade

### 5.1 设计目标

Application Facade 是 Presentation 层访问应用能力的统一边界。

Desktop、CLI 和其他入口不得绕过 Facade 直接调用内部 Use Case 实现。

### 5.2 参考结构

```rust
pub struct ApplicationFacade {
    analysis: AnalysisApplicationService,
    task: TaskApplicationService,
    result: ResultApplicationService,
    export: ExportApplicationService,
}
```

### 5.3 接口原则

Facade 应提供稳定的应用级能力入口：

```rust
pub trait AnalysisApplication {
    fn inspect(
        &self,
        request: InspectRequest,
    ) -> ApplicationResult<TaskSubmission>;

    fn decompile(
        &self,
        request: DecompileRequest,
    ) -> ApplicationResult<TaskSubmission>;

    fn analyze(
        &self,
        request: AnalyzeRequest,
    ) -> ApplicationResult<TaskSubmission>;
}
```

以上为逻辑接口示例，实际同步或异步形式应与 JRX-TECH-007 Task Runtime 保持一致。

Facade 不应直接暴露：

- Engine 内部 IR。
- SQLite Connection。
- 文件句柄。
- GUI State。
- CLI 输出格式。
- Agent Prompt。

## 6. Use Case 设计

### 6.1 Use Case 定义

Use Case 表示一个具有明确业务目标、输入条件和结果语义的应用操作。

每个 Use Case 应定义：

1. 用例标识。
2. 用例名称。
3. 输入 DTO。
4. 前置条件。
5. 执行步骤。
6. 输出 DTO。
7. 失败语义。
8. 权限或资源约束（如适用）。
9. 可观察事件。
10. 幂等性策略。

### 6.2 用例执行模型

```mermaid
flowchart TD
    A["Receive Request"] --> B["Validate Request"]
    B --> C{"Valid?"}
    C -->|No| D["Return Validation Error"]
    C -->|Yes| E["Resolve Input"]
    E --> F["Create Execution Context"]
    F --> G["Submit Engine Task"]
    G --> H["Observe Execution"]
    H --> I["Coordinate Artifacts"]
    I --> J["Collect Diagnostics"]
    J --> K["Persist Summary"]
    K --> L["Return Task Submission"]
```

### 6.3 请求校验

校验分为三个层次：

| 校验类型 | 责任方 | 示例 |
|---|---|---|
| Structural Validation | Application | 必填字段、参数格式 |
| Semantic Validation | Application / Domain | 选项组合是否合法 |
| Technical Validation | Engine | Class 格式、字节码结构 |

Application 不应重复实现 Engine 的 Class 文件解析逻辑。

### 6.4 用例编排

Use Case 负责组织步骤，但不负责实现具体计算算法。

例如 Decompile Archive：

1. 校验请求。
2. 解析输入资源。
3. 创建任务上下文。
4. 提交 Engine 执行。
5. 订阅任务事件。
6. 接收产物。
7. 协调持久化。
8. 汇总诊断。
9. 保存任务摘要。
10. 返回任务提交信息或最终结果。

## 7. Application Service

### 7.1 服务职责

Application Service 负责一个或多个相关 Use Case 的应用级协调。

建议按业务能力组织：

```text
application/
├── facade/
├── analysis/
│   ├── inspect_service.rs
│   ├── decompile_service.rs
│   └── analyze_service.rs
├── task/
│   ├── task_service.rs
│   └── cancellation_service.rs
├── result/
│   ├── result_service.rs
│   └── diagnostic_service.rs
├── artifact/
│   ├── artifact_service.rs
│   └── export_service.rs
├── history/
└── ports/
```

### 7.2 服务设计约束

- 一个服务应具有明确的职责边界。
- 不应创建只有转发功能且没有协调价值的服务。
- 不应让一个 Application Service 承担所有产品功能。
- 不应在服务中实现反编译算法。
- 不应直接访问 SQLite。
- 不应直接操作 gpui 视图状态。
- 不应直接格式化 CLI 输出。

### 7.3 服务之间的依赖

推荐依赖方向：

```mermaid
flowchart TD
    F["Application Facade"]
    A["Analysis Service"]
    T["Task Service"]
    R["Result Service"]
    X["Artifact Service"]
    H["History Service"]
    P["Application Ports"]

    F --> A
    F --> T
    F --> R
    F --> X
    F --> H

    A --> P
    T --> P
    R --> P
    X --> P
    H --> P
```

避免服务之间形成循环依赖。

## 8. Application Ports

### 8.1 设计目标

Application 定义自己需要的外部能力接口，Infrastructure 提供实现。

### 8.2 Port 分类

| Port | 职责 |
|---|---|
| InputResolver | 解析和准备输入 |
| EnginePort | 调用 Core Engine |
| TaskRepository | 任务记录访问 |
| ResultRepository | 结果摘要访问 |
| ArtifactRepository | 产物元数据访问 |
| ArtifactWriter | 产物内容写入 |
| EventPublisher | 应用级事件发布 |
| Clock | 时间服务 |
| IdGenerator | 标识生成 |
| HistoryRepository | 历史记录访问 |

### 8.3 EnginePort

```rust
pub trait EnginePort {
    fn submit(
        &self,
        request: EngineRequest,
    ) -> ApplicationResult<TaskSubmission>;
}
```

此处只表达 Application 所需的能力边界。具体任务句柄、事件流及异步执行语义由 TECH-007 和 TECH-008 进一步规定。

### 8.4 ArtifactWriter

```rust
pub trait ArtifactWriter {
    fn write(
        &mut self,
        chunk: &[u8],
    ) -> ApplicationResult<()>;

    fn finish(
        self,
    ) -> ApplicationResult<StoredArtifact>;
}
```

Application 通过 Port 使用产物存储能力，不直接依赖文件系统实现。

## 9. Task 与 Result 协调

### 9.1 职责边界

Application 管理任务的应用级生命周期和业务状态。

Engine 管理内部 Pipeline 执行。

两者状态不能混为一体。

| Engine 状态 | Application 任务状态 |
|---|---|
| 未启动 | Submitted |
| 正在执行 | Running |
| 执行成功 | Completed |
| 有警告完成 | CompletedWithWarnings |
| 部分成功 | Partial |
| 执行失败 | Failed |
| 已取消 | Cancelled |

Application 可以额外定义 `Queued`、`Persisting` 等状态，但必须明确这些状态属于应用层，不应直接塞入 Engine ExecutionStatus。

### 9.2 结果协调

Result Service 负责：

- 收集 EngineResponse。
- 汇总诊断。
- 关联产物。
- 维护结果摘要。
- 保存任务与结果关联。
- 为 Presentation 提供查询模型。

不得将完整 Engine 内部对象直接保存为应用历史记录。

### 9.3 部分结果

Application 必须保留可用结果。

例如归档分析中部分 Class 失败时：

- 已成功生成的源码应保留。
- 已完成的分析报告应保留。
- 失败条目的诊断应保留。
- 任务最终状态应准确表达部分成功。

## 10. 事务边界

### 10.1 原则

Application 是应用级事务协调边界，但不意味着一次反编译任务必须处于单个数据库事务中。

大型归档分析可能持续较长时间，不允许使用一个长事务覆盖整个分析过程。

### 10.2 事务划分

| 事务 | 操作 |
|---|---|
| T1 | 创建任务记录 |
| T2 | 保存阶段性结果摘要 |
| T3 | 记录产物元数据 |
| T4 | 更新任务终态 |
| T5 | 保存诊断与统计信息 |

### 10.3 产物与元数据一致性

产物文件写入和 SQLite 元数据写入不能假设天然具有原子性。

必须定义：

1. 产物临时写入。
2. 产物完整性校验。
3. 产物最终确认。
4. 元数据提交。
5. 异常情况下的清理或恢复。

具体存储恢复机制由 JRX-TECH-010 至 JRX-TECH-012 规定。

### 10.4 一致性策略

V1 采用本地最终一致性协调：

- 已完成的产物可以独立保留。
- 元数据提交失败时记录可恢复状态。
- 未完成的临时产物不得显示为正式产物。
- 任务终态必须反映结果持久化状态。
- 不引入分布式事务或消息中间件。

## 11. 幂等性与重试

### 11.1 幂等性分类

| 操作 | 幂等性要求 |
|---|---|
| 查询任务 | 必须幂等 |
| 查询结果 | 必须幂等 |
| 查询历史 | 必须幂等 |
| 提交分析任务 | 默认非幂等 |
| 取消任务 | 重复调用应安全 |
| 导出产物 | 相同参数可重复执行 |
| 删除历史记录 | 需明确删除策略 |

### 11.2 请求去重

任务提交可支持可选 IdempotencyKey。

```rust
pub struct TaskSubmissionRequest {
    pub idempotency_key: Option<String>,
}
```

要求：

- 相同 Key 和相同请求内容可以返回既有提交结果。
- 相同 Key 但请求内容不一致时必须拒绝。
- 去重记录必须具有明确作用范围和保留期限。
- V1 不要求构建复杂的全局幂等服务。

## 12. 错误处理

### 12.1 Application Error

```rust
pub enum ApplicationError {
    Validation(ValidationError),
    Input(InputError),
    Engine(EngineError),
    Task(TaskError),
    Artifact(ArtifactError),
    Persistence(PersistenceError),
    Internal(InternalError),
}
```

### 12.2 错误转换

Application 负责把底层错误转换成应用可理解的错误。

例如：

```text
Engine Parser Error
        |
        v
Engine Diagnostic
        |
        v
Application Result
        |
        v
Desktop / CLI Presentation
```

不得在 Engine 内直接生成 GUI 弹窗或 CLI 文本。

### 12.3 错误保留

错误转换不得丢失：

- 原始错误类别。
- 稳定错误代码。
- 关联任务。
- 关联 Class 或 Archive Entry。
- 可恢复性信息。
- 底层错误上下文（必要时）。

## 13. Desktop、CLI、Agent Skill 统一入口

### 13.1 统一执行原则

三个入口只负责不同的交互方式，不拥有独立的业务实现。

| 入口 | 负责 | 不负责 |
|---|---|---|
| Desktop | 交互、展示、用户操作 | 反编译业务逻辑 |
| CLI | 参数、命令、终端输出 | 独立任务编排 |
| Agent Skill | 指导 Agent 使用工具 | 自行实现反编译逻辑 |
| Application | 用例编排 | 算法实现 |
| Engine | 分析与反编译 | 用户交互 |

### 13.2 统一调用结构

```mermaid
flowchart TB
    DESKTOP["Classveil Desktop"]
    CLI["classveil"]
    SKILL["classveil-java-analysis"]

    APP["Application Facade"]
    USECASE["Use Case Services"]
    ENGINE["Core Engine"]

    DESKTOP --> APP
    CLI --> APP
    SKILL --> CLI

    APP --> USECASE
    USECASE --> ENGINE
```

### 13.3 Agent Skill 边界

Agent Skill 通过 CLI 完成操作：

- 不直接调用 Engine 内部模块。
- 不自行解析 Class 文件。
- 不保存独立任务状态。
- 不复制 Application 用例逻辑。
- 不将 LLM 引入 Engine 执行链。

## 14. Application Configuration

### 14.1 配置分类

| 配置类别 | 示例 |
|---|---|
| Analysis Defaults | 默认分析 Profile |
| Resource Defaults | 默认资源限制 |
| Artifact Defaults | 默认产物类型 |
| History Defaults | 历史记录策略 |
| Execution Defaults | 并发任务限制 |
| Diagnostic Defaults | 诊断保留策略 |

### 14.2 配置管理原则

- 配置具有明确默认值。
- 配置必须经过校验。
- 配置不得由 Presentation 层自行解释。
- 任务提交时应固定本次有效配置快照。
- 后续全局配置修改不得改变已提交任务的配置语义。

## 15. 可观测性

Application 必须提供应用级执行信息：

- Request ID。
- Task ID。
- Use Case ID。
- 执行状态。
- 提交时间。
- 开始时间。
- 结束时间。
- 输入摘要。
- 结果摘要。
- 产物数量。
- 诊断数量。
- 失败原因。

应用级日志不得包含不必要的完整 Class 内容或敏感本地路径。

Engine 内部 Pipeline 指标由 Engine 和 Task Runtime 提供，Application 负责关联和汇总。

## 16. 测试架构

### 16.1 测试层次

| 测试类别 | 目标 |
|---|---|
| Use Case Unit Tests | 用例编排正确性 |
| Application Service Tests | 服务职责与交互 |
| Port Contract Tests | Port 行为契约 |
| Engine Integration Tests | Engine 调用 |
| Persistence Integration Tests | 持久化协调 |
| Artifact Integration Tests | 产物交付 |
| Failure Recovery Tests | 异常与恢复 |
| Entry Consistency Tests | 多入口结果一致性 |

### 16.2 Fake Port

Application 测试应优先使用 Fake 或 Mock Port。

例如：

```rust
pub struct FakeEnginePort {
    pub response: Option<EngineResponse>,
}
```

测试重点不是重复验证 Engine 算法，而是验证 Application 是否正确协调 Engine 和其他依赖。

### 16.3 多入口一致性

对于相同输入、相同 Profile 和相同选项：

- Desktop 与 CLI 必须使用同一用例逻辑。
- Agent Skill 通过 CLI 调用时必须得到相同业务结果。
- 展示格式可以不同。
- 任务状态语义必须一致。
- 产物内容和诊断语义必须一致。

## 17. V1 实施范围

### 17.1 必须实现

- Application Facade。
- 核心 Use Case。
- Analysis Application Service。
- Task Application Service。
- Result Application Service。
- Artifact Application Service。
- InputResolver Port。
- EnginePort。
- TaskRepository Port。
- ArtifactWriter Port。
- 统一 Application Error。
- 统一任务查询和取消入口。
- 部分结果协调。
- 事务边界和异常恢复策略。
- Application 独立测试。

### 17.2 暂不实现

- Web Application Server。
- 多租户应用服务。
- 分布式任务调度。
- 远程执行协调。
- 多用户协作。
- 云端任务管理。
- 微服务拆分。
- 复杂工作流编排引擎。
- LLM Agent Runtime。

这些能力超出 Classveil V1 的 Local-first 产品边界。

## 18. 验收标准

1. Desktop 和 CLI 使用同一 Application Facade。
2. Agent Skill 通过 CLI 复用应用能力。
3. 所有核心用例具有明确输入和输出。
4. Application 不实现反编译算法。
5. Application 不直接依赖 SQLite 实现。
6. Application 不直接操作 GUI 或 CLI 展示组件。
7. Engine 调用通过统一 Port 协调。
8. 任务状态与 Engine 内部状态明确区分。
9. 部分成功结果能够保留。
10. 产物持久化与元数据提交具有恢复策略。
11. 长时间分析不占用单个长期数据库事务。
12. 关键操作具有明确幂等性策略。
13. 错误转换不丢失关键诊断上下文。
14. Application 可通过 Fake Port 独立测试。
15. 多入口的业务执行结果保持一致。

## 19. 设计决策汇总

| 决策项 | 最终决策 |
|---|---|
| 应用入口 | Application Facade |
| 应用组织方式 | Use Case Driven |
| 服务组织方式 | 按能力划分 |
| Engine 调用 | EnginePort |
| 外部依赖 | Application Ports |
| 输入准备 | InputResolver |
| 任务协调 | Task Application Service |
| 结果协调 | Result Application Service |
| 产物协调 | Artifact Application Service |
| 事务策略 | 短事务 + 本地最终一致性 |
| 幂等策略 | 按用例定义 |
| 多入口 | 共享 Application |
| Agent 集成 | Skill → CLI → Application |
| 分布式能力 | V1 不引入 |

---

**本规范结论**

JRX-TECH-006 确立 Classveil 的应用服务架构：Application Layer 以 Use Case 为中心组织产品能力，通过 Facade 向 Desktop、CLI 和 Agent Skill 提供统一入口，通过 Ports 隔离基础设施，通过服务编排协调 Engine、Task、Artifact 和 Persistence。

Application 是产品业务流程的组织者，不是反编译算法的实现者，也不是 GUI 或 CLI 的展示层。