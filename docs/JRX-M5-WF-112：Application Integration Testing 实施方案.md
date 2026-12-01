# JRX-M5-WF-112：Application Integration Testing 实施方案

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：本方案中依赖真实持久层的测试已随代码删除：临时 SQLite
> 数据库与临时 Artifact Storage 目录类夹具、BOOT-005/006、ST-007/008、旧版 CE-002（写库后重启读回）；
> “任务恢复”与“Artifact 发布后可跨进程读取”两项验收目标不再适用。取而代之的是零磁盘足迹与
> 重启无历史的契约测试（见各入口 `*_integration.rs`）。故障注入、三入口一致性与其余集成项仍有效。

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M5-WF-112 |
| 文档名称 | Application Integration Testing 实施方案 |
| 所属产品 | Classveil |
| 所属阶段 | M5 — Application Ready |
| 工作包 | WF-112 |
| 测试对象 | Application Layer、Runtime、Infrastructure、CLI、Desktop、Agent Skill |
| 测试技术 | Rust Test、Integration Test、E2E、Contract Test、Fault Injection |
| 依赖工作包 | WF-101 至 WF-111 |
| 关联规范 | JRX-TECH-006、007、008、009、010、011、012、013、014、015、016、017、018、019 |
| 文档状态 | 实施方案 |
| 优先级 | P0 |
| 阶段目标 | M5 Application Ready 验收 |

---

## 1. 实施目标

### 1.1 建设目标

建立 Classveil Application 层及其产品入口的集成测试体系，验证各模块在真实组合环境中的行为。

测试重点：

1. Application Bootstrap 能够正确初始化和释放资源。
2. Application Services 能够正确编排业务用例。
3. Input Management 能够安全提供 Class 输入。
4. Pipeline 能够串联 M1–M4。
5. Task Runtime 能够正确执行、取消和恢复任务。
6. Result Management 能够正确保存和查询结果。
7. Artifact Management 能够正确发布、读取和导出 Artifact。
8. Diagnostics 能够统一保存、查询和关联诊断。
9. CLI 能够正确调用 Application Services。
10. Desktop 能够正确调用 Application Services。
11. Agent Skill 能够通过 CLI 完成预定工作流。
12. 各层之间的错误、状态、取消、资源和数据一致性符合规范。

### 1.2 验收原则

必须区分以下四种状态：

| 状态 | 含义 |
|---|---|
| Test Defined | 测试用例已经定义 |
| Test Implemented | 自动化测试代码已经实现 |
| Test Passed | 测试实际执行并通过 |
| Engineering Accepted | 满足全部验收门禁 |

测试文档完成不能视为测试完成。

测试通过也不能自动代表产品达到发布质量。

### 1.3 非目标

本工作包不负责：

- 重新实现 M1–M4 Engine 算法。
- 替代 M1–M4 各自的单元测试。
- 替代 M4 的源码恢复质量评估。
- 建设生产环境监控平台。
- 建设分布式压测系统。
- 将目标 Java 程序作为正常测试流程的一部分执行。
- 引入云端测试服务作为 V1 必需依赖。

---

## 2. 测试总体架构

### 2.1 被测系统结构

```mermaid
flowchart TB
    subgraph Entry["Product Entry"]
        CLI["CLI"]
        Desktop["Desktop"]
        Skill["Agent Skill"]
    end

    subgraph Application["Application Layer"]
        Bootstrap["Application Bootstrap"]
        Services["Application Services"]
        Project["Project Service"]
        Input["Input Service"]
        Decompile["Decompile Service"]
        Task["Task Service"]
        Result["Result Service"]
        Artifact["Artifact Service"]
        Diagnostic["Diagnostics Service"]
        Config["Configuration Service"]
    end

    subgraph Runtime["Execution Runtime"]
        Scheduler["Scheduler"]
        TaskRuntime["Task Runtime"]
        Pipeline["Pipeline Runtime"]
    end

    subgraph Engine["Core Engine"]
        M1["M1 Class Parsing"]
        M2["M2 JVM Semantic"]
        M3["M3 IR & Analysis"]
        M4["M4 Source Recovery"]
    end

    subgraph Infrastructure["Infrastructure"]
        DB["SQLite"]
        Storage["Artifact Storage"]
        Logs["Logging"]
    end

    CLI --> Bootstrap
    Desktop --> Bootstrap
    Skill --> CLI

    Bootstrap --> Services
    Services --> Project
    Services --> Input
    Services --> Decompile
    Services --> Task
    Services --> Result
    Services --> Artifact
    Services --> Diagnostic
    Services --> Config

    Decompile --> Scheduler
    Task --> TaskRuntime
    Scheduler --> TaskRuntime
    TaskRuntime --> Pipeline

    Pipeline --> M1
    M1 --> M2
    M2 --> M3
    M3 --> M4

    Services --> DB
    Services --> Storage
    Bootstrap --> Logs
```

### 2.2 测试层次

| 测试层 | 测试对象 | 目标 |
|---|---|---|
| Unit | 单个模块 | 验证局部逻辑 |
| Component | 单个服务或 Runtime 组件 | 验证组件协作 |
| Contract | 模块间接口 | 验证数据和行为契约 |
| Integration | 多模块组合 | 验证真实依赖协作 |
| Workflow | 完整业务用例 | 验证业务链路 |
| E2E | 产品入口 | 验证用户可执行流程 |
| Fault Injection | 故障场景 | 验证失败恢复 |
| Regression | 历史问题 | 防止问题复发 |
| Performance | 关键链路 | 验证资源和性能边界 |

### 2.3 测试环境原则

优先使用真实本地依赖：

- 临时 SQLite 数据库。
- 临时 Artifact Storage 目录。
- 真实 Application Services。
- 真实 Task Runtime。
- 真实 Pipeline Runtime。
- 真实 Core Engine。

允许使用 Test Double 的场景：

- 系统时钟。
- ID Generator。
- 难以稳定复现的系统错误。
- 特定资源限制和故障注入。
- 外部文件系统异常模拟。

不得在关键集成测试中将所有服务都替换成 Mock，否则无法验证真实模块之间的集成关系。

---

## 3. 测试环境与测试数据

### 3.1 测试环境隔离

每个 Integration Test 应具有独立测试环境：

```text
test-runtime/
├── test-case-001/
│   ├── config/
│   ├── database/
│   │   └── classveil.db
│   ├── artifacts/
│   ├── inputs/
│   ├── exports/
│   └── logs/
│
└── test-case-002/
    ├── config/
    ├── database/
    ├── artifacts/
    ├── inputs/
    ├── exports/
    └── logs/
```

要求：

1. 测试之间不得共享可变 SQLite 数据。
2. 测试之间不得共享 Artifact Storage。
3. 测试完成后清理临时资源。
4. 测试失败时保留必要诊断信息。
5. 测试不能依赖开发者本机的 Classveil 数据目录。
6. 测试不能依赖用户真实项目文件。

### 3.2 Test Environment

建议统一抽象：

```rust
pub struct IntegrationTestEnvironment {
    pub home_dir: std::path::PathBuf,
    pub database_path: std::path::PathBuf,
    pub artifact_dir: std::path::PathBuf,
    pub input_dir: std::path::PathBuf,
    pub export_dir: std::path::PathBuf,
}

pub struct IntegrationTestContext {
    pub environment: IntegrationTestEnvironment,
    pub application: std::sync::Arc<ApplicationContext>,
}
```

环境初始化：

```rust
pub async fn create_test_context(
    options: TestEnvironmentOptions,
) -> Result<IntegrationTestContext, TestError>;
```

测试上下文应支持：

- 初始化。
- 数据库迁移。
- 测试输入准备。
- ApplicationContext 装配。
- 故障注入配置。
- 测试结束清理。

### 3.3 测试 Corpus

测试输入至少覆盖：

| Corpus ID | 输入类型 | 测试目的 |
|---|---|---|
| CORP-001 | 简单 Class | 基础解析与源码恢复 |
| CORP-002 | 多 Method Class | 多 Method 结果聚合 |
| CORP-003 | 多 Class JAR | Archive 输入与批处理 |
| CORP-004 | 多 Package JAR | 包结构和类型关系 |
| CORP-005 | Multi-Release JAR | 多版本 Entry 处理 |
| CORP-006 | 含异常处理 Class | 异常恢复链路 |
| CORP-007 | 含 Lambda Class | InvokeDynamic 与 Lambda 恢复 |
| CORP-008 | 含复杂控制流 Class | CFG 和结构恢复 |
| CORP-009 | 损坏 Class | 输入和解析错误 |
| CORP-010 | 不支持结构 Class | Unsupported 状态 |
| CORP-011 | 大型 JAR | 资源控制 |
| CORP-012 | 重复 Entry Archive | 重复 Entry 处理 |
| CORP-013 | 空目录 | 空输入处理 |
| CORP-014 | 无效 ZIP | 容器错误处理 |
| CORP-015 | 特殊字符路径 | 路径和编码处理 |

测试 Corpus 应包含可追溯的样本元数据、生成方式、预期行为和测试覆盖范围。

原始源码可以作为独立测试 Oracle，但不得成为正常反编译流程的输入。

---

## 4. Bootstrap Integration Testing

### 4.1 测试目标

验证 WF-101 建立的统一 Bootstrap：

- 配置加载。
- Logging 初始化。
- SQLite 初始化。
- Artifact Storage 初始化。
- Task Runtime 初始化。
- Pipeline Runtime 初始化。
- Application Services 装配。
- Graceful Shutdown。

### 4.2 测试用例

| 编号 | 测试场景 | 验证内容 |
|---|---|---|
| INT-BT-001 | 正常启动 | ApplicationContext 可用 |
| INT-BT-002 | 配置缺失 | 使用规定默认值或明确失败 |
| INT-BT-003 | 配置无效 | 返回明确配置错误 |
| INT-BT-004 | SQLite 不可用 | 启动失败且资源清理 |
| INT-BT-005 | Artifact Storage 不可用 | 启动失败或按明确降级策略处理 |
| INT-BT-006 | Runtime 初始化失败 | 不遗留部分运行资源 |
| INT-BT-007 | 重复初始化 | 遵守实例生命周期约束 |
| INT-BT-008 | Graceful Shutdown | Runtime 和 Storage 安全关闭 |
| INT-BT-009 | Shutdown Failure | 错误可诊断 |
| INT-BT-010 | Restart Recovery | 重启后状态恢复符合策略 |

### 4.3 启动失败注入

必须覆盖：

```mermaid
flowchart TD
    A["Bootstrap Start"] --> B["Load Config"]
    B --> C["Init Logging"]
    C --> D["Init SQLite"]
    D --> E["Init Artifact Storage"]
    E --> F["Init Runtime"]
    F --> G["Assemble Services"]
    G --> H["Ready"]

    D -.-> X["Failure"]
    E -.-> X
    F -.-> X
    G -.-> X

    X --> Y["Rollback Initialized Resources"]
    Y --> Z["Return Startup Error"]
```

每个初始化阶段发生失败时，已创建资源必须进入明确的清理流程。

---

## 5. Application Services Integration Testing

### 5.1 测试目标

验证 WF-102 定义的 Application Services：

- Project。
- Input。
- Decompile。
- Task。
- Result。
- Artifact。
- Diagnostics。
- Configuration。

重点检查：

- Service 调用链。
- 事务边界。
- 幂等性。
- 错误映射。
- 资源所有权。
- 数据一致性。
- 业务约束。

### 5.2 服务测试矩阵

| 编号 | 服务 | 测试场景 |
|---|---|---|
| INT-AS-001 | Project | 创建和查询 |
| INT-AS-002 | Project | 更新和删除 |
| INT-AS-003 | Input | 输入扫描与 Manifest |
| INT-AS-004 | Input | 输入失效和变更检测 |
| INT-AS-005 | Decompile | 提交任务 |
| INT-AS-006 | Task | 查询状态和历史 |
| INT-AS-007 | Task | 取消与重试 |
| INT-AS-008 | Result | 保存和查询结果 |
| INT-AS-009 | Artifact | 发布和读取 |
| INT-AS-010 | Artifact | 导出和完整性验证 |
| INT-AS-011 | Diagnostics | 持久化和查询 |
| INT-AS-012 | Configuration | 查询、修改和验证 |

### 5.3 幂等性测试

需要验证：

- 重复提交相同幂等请求不会意外创建重复任务。
- 重复发布相同 Publication ID 不会重复发布 Artifact。
- 重复写入相同 Diagnostic Event 时遵循既定去重策略。
- 重复导出请求不会破坏已有文件。
- 重试操作能够关联原任务和新任务。

幂等性必须依据具体操作定义，不能要求所有业务操作都具有相同的去重行为。

### 5.4 分页与筛选

所有列表查询至少验证：

- 第一页。
- 中间页。
- 最后一页。
- 空结果。
- 无效分页参数。
- 排序稳定性。
- 筛选组合。
- 数据变化后的分页行为。

必须验证稳定排序，不能依赖 SQLite 未指定的默认返回顺序。

---

## 6. Input Integration Testing

### 6.1 测试目标

验证 WF-103 Input Management 与 M1 Class Parser 的交付边界。

Input Management 负责发现和读取 Class 原始字节。

M1 负责解析 Class 文件结构。

不得在 Input Adapter 中重复实现完整 Class Parser。

### 6.2 核心测试

| 编号 | 测试场景 | 验证内容 |
|---|---|---|
| INT-IN-001 | 单 Class | 正确交付 Class 字节 |
| INT-IN-002 | JAR | 正确发现 Class Entry |
| INT-IN-003 | ZIP | 正确读取压缩 Entry |
| INT-IN-004 | 目录 | 正确发现 Class |
| INT-IN-005 | 重复 Entry | 不静默覆盖 |
| INT-IN-006 | Multi-Release JAR | 保留版本关系 |
| INT-IN-007 | ZIP Slip | 拒绝不安全路径 |
| INT-IN-008 | ZIP Bomb | 资源限制生效 |
| INT-IN-009 | 超大 Entry | 限制生效 |
| INT-IN-010 | 损坏 Archive | 返回明确诊断 |
| INT-IN-011 | 文件变更 | 检测输入快照失效 |
| INT-IN-012 | 符号链接 | 遵循明确安全策略 |
| INT-IN-013 | 加密 Entry | 明确报告不支持或无法读取 |

### 6.3 Input → M1 契约

必须验证：

```text
InputSource
    ↓
InputManifest
    ↓
InputEntry
    ↓
InputContentProvider
    ↓
Class Bytes
    ↓
M1 Class Parser
    ↓
Class Model / Parse Diagnostics
```

关键验收：

- Input Entry 身份稳定。
- Class 字节内容与输入一致。
- Input 扫描状态准确。
- M1 解析结果不被 Input 层篡改。
- 输入安全限制在 M1 之前生效。

---

## 7. Pipeline Integration Testing

### 7.1 测试目标

验证 WF-104 Pipeline Integration 将 M1–M4 组合成完整执行链路。

```mermaid
flowchart LR
    A["Input Entry"] --> B["M1 Class Parsing"]
    B --> C["M2 JVM Semantic"]
    C --> D["M3 IR & Analysis"]
    D --> E["M4 Java Source Recovery"]
    E --> F["Result Aggregation"]
    F --> G["Artifact Publication"]
```

### 7.2 Stage Contract 测试

| 阶段 | 输入 | 输出 | 主要验证 |
|---|---|---|---|
| M1 | Class Bytes | Class Model | 解析状态和诊断 |
| M2 | Class Model | JVM Semantic Model | Frame 和指令语义 |
| M3 | M1/M2 Model | CFG/IR/SSA | 分析结果完整性 |
| M4 | M1/M2/M3 Model | Java Source Result | 源码恢复状态 |
| Aggregation | Stage Results | Task/Class/Method Results | 状态和诊断聚合 |
| Publication | Results/Artifacts | Published Artifacts | Artifact 一致性 |

测试必须确认：

1. 各阶段使用规定的输入输出契约。
2. 前一阶段失败时，后续阶段按 Failure Policy 处理。
3. Partial 不得自动变成 Complete。
4. Unsupported 不得自动变成 Failed。
5. Cancellation 能传播到所有可取消阶段。
6. Resource Limited 能够被准确记录。
7. Diagnostic 和 Provenance 不丢失。
8. Artifact Reference 传递正确。
9. 多 Class 任务支持隔离失败。

### 7.3 多 Class 隔离

构造一个包含多个 Class 的输入：

- 正常 Class。
- 解析失败 Class。
- Unsupported Class。
- 部分恢复 Class。
- 正常恢复 Class。

验收：

- 单个 Class 失败不必然导致其他 Class 全部失败。
- Task Result 正确记录每个 Class 的状态。
- 任务整体状态依据聚合策略计算。
- 不得将局部成功掩盖为全局 Complete。
- 诊断能够关联到正确的 Class 和 Method。

### 7.4 确定性测试

相同输入、相同配置、相同 Engine 版本和相同分析策略，在不受外部环境因素影响的范围内应产生稳定结果。

比较内容：

- Class/Method 数量。
- 结果状态。
- Source Artifact Hash。
- Diagnostic Code 和关联关系。
- Source Map。
- Fidelity/Quality 报告。
- 结果排序。

若某些字段包含时间戳、运行 ID 等非确定性数据，应在比较时单独处理，不得将其误认为业务结果差异。

---

## 8. Task Runtime Integration Testing

### 8.1 测试目标

验证 WF-105 Task Management 与 WF-104 Pipeline Runtime 的集成。

重点关注：

- Task 状态机。
- Dispatch Outbox。
- Scheduler。
- 执行事件。
- 取消。
- 重试。
- 恢复。
- 并发。
- 任务历史。

### 8.2 状态机测试

```mermaid
stateDiagram-v2
    [*] --> Created
    Created --> Queued
    Queued --> Dispatching
    Dispatching --> Running
    Running --> Cancelling
    Cancelling --> Cancelled
    Running --> Completed
    Running --> Partial
    Running --> Failed
    Queued --> Cancelled
    Dispatching --> Cancelled
```

测试要求：

- 非法状态迁移必须被拒绝。
- 终态不能被普通更新覆盖。
- 重试创建新的任务执行记录或遵循既定任务模型。
- 历史事件必须保留。
- 取消请求与取消完成不能混为一谈。

### 8.3 Dispatch 一致性测试

验证 SQLite 任务记录与 Dispatch Outbox 的一致性。

重点场景：

1. Task 和 Outbox 同一事务成功提交。
2. 数据库事务失败时两者均不提交。
3. Outbox 提交后进程崩溃。
4. Dispatch 前进程崩溃。
5. Dispatch 成功但状态更新失败。
6. 重启后重复 Dispatch。
7. 已取消任务被错误调度的防护。

必须证明不会因为进程崩溃而静默丢失已接受的任务。

### 8.4 Cancellation 测试

至少覆盖：

- 排队状态取消。
- 正在执行时取消。
- Pipeline Stage 取消。
- Artifact 写入过程中取消。
- 取消后资源清理。
- 取消与完成同时发生。
- 重复取消请求。

取消竞争场景必须通过明确的状态迁移规则确定最终状态。

### 8.5 并发测试

验证：

- 多 Task 并发提交。
- 并发查询。
- 并发取消。
- 任务资源预算。
- Runtime Worker 数量限制。
- SQLite 并发访问。
- Artifact 写入隔离。

不得因为 UI 和 CLI 同时运行就启动两套独立任务调度器。

---

## 9. Result Integration Testing

### 9.1 测试目标

验证 WF-106 Result Management 能够正确接收 Pipeline 输出并保存结果。

### 9.2 测试矩阵

| 编号 | 测试场景 | 验证内容 |
|---|---|---|
| INT-RE-001 | Task Result | 正确保存 |
| INT-RE-002 | Class Result | 正确聚合 |
| INT-RE-003 | Method Result | 正确关联 |
| INT-RE-004 | Partial Result | 保留部分结果 |
| INT-RE-005 | Unsupported Result | 保留不支持状态 |
| INT-RE-006 | Failed Result | 保留失败信息 |
| INT-RE-007 | Result History | 不覆盖历史结果 |
| INT-RE-008 | Duplicate Publication | 遵守幂等策略 |
| INT-RE-009 | Pagination | 分页稳定 |
| INT-RE-010 | Result Provenance | 来源可追踪 |

### 9.3 聚合一致性

必须验证：

```text
Method Results
    ↓
Class Result
    ↓
Task Result
```

聚合状态必须遵循明确的业务规则。

不能通过简单的“存在一个成功 Method”就将 Class Result 标记为 Complete。

Task Result 同样不能仅根据部分 Class 的成功情况判断完整成功。

### 9.4 结果可追溯性

每个 Method Result 应能够在适用情况下关联：

- 对应 Class。
- 对应 Task。
- Java Source Artifact。
- Diagnostic。
- Source Map。
- Fidelity Assessment。
- Quality Assessment。

关联缺失必须有明确状态，不能生成伪造引用。

---

## 10. Artifact Integration Testing

### 10.1 测试目标

验证 WF-107 Artifact Management 的文件系统和 SQLite Metadata 协调机制。

### 10.2 Artifact 发布测试

```mermaid
sequenceDiagram
    participant App as Application Service
    participant FS as Artifact Storage
    participant DB as SQLite
    participant Journal as Publish Journal

    App->>FS: Create Staging File
    App->>FS: Write Content
    App->>FS: Calculate Hash
    App->>FS: Validate Content
    App->>Journal: Record Publish Intent
    App->>FS: Atomic Publish
    App->>DB: Commit Metadata
    App->>Journal: Mark Completed
    App-->>App: Artifact Available
```

必须测试：

- Staging 创建失败。
- 写入中断。
- Hash 计算失败。
- 内容校验失败。
- 原子发布失败。
- SQLite 提交失败。
- Journal 更新失败。
- 进程在不同阶段崩溃。
- 重启后恢复。
- Orphan Artifact 检测。

### 10.3 Artifact 完整性

验证：

- SHA-256 正确。
- Metadata Size 正确。
- Artifact 类型正确。
- Artifact Reference 有效。
- 物理内容与 Metadata 一致。
- 文件缺失能够识别。
- 内容损坏能够识别。
- 重复发布不覆盖不相关 Artifact。

### 10.4 Artifact 导出

测试：

- 导出正常 Artifact。
- 导出 Partial Artifact。
- 导出大文件。
- 导出目录不存在。
- 导出目标已存在。
- 导出权限不足。
- 导出中断。
- 路径冲突。
- 非法文件名处理。

导出失败不得损坏原始 Artifact。

---

## 11. Diagnostics Integration Testing

### 11.1 测试目标

验证 M1–M4、Application、Runtime、Storage 产生的 Diagnostic 能够统一持久化和查询。

### 11.2 诊断链路

```text
M1/M2/M3/M4 Diagnostic
           |
           v
   Pipeline Diagnostic
           |
           v
 Application Diagnostic
           |
           v
 Diagnostic Repository
           |
           v
 Diagnostic Query Service
           |
           +---- Task
           +---- Class
           +---- Method
           +---- Stage
           +---- Artifact
           +---- Source Location
```

### 11.3 测试内容

| 编号 | 场景 | 验证内容 |
|---|---|---|
| INT-DG-001 | M1 Diagnostic | 正确接收 |
| INT-DG-002 | M2 Diagnostic | 正确接收 |
| INT-DG-003 | M3 Diagnostic | 正确接收 |
| INT-DG-004 | M4 Diagnostic | 正确接收 |
| INT-DG-005 | Runtime Diagnostic | 正确接收 |
| INT-DG-006 | Diagnostic Link | 关联对象正确 |
| INT-DG-007 | Fingerprint | 去重规则正确 |
| INT-DG-008 | Query | 筛选正确 |
| INT-DG-009 | Pagination | 分页稳定 |
| INT-DG-010 | Evidence | Artifact Reference 正确 |
| INT-DG-011 | Persistence Failure | 失败策略有效 |

Diagnostic Persistence Failure 不得静默吞掉关键诊断。

需要根据诊断级别和系统状态执行明确的降级或失败策略。

---

## 12. CLI Integration Testing

### 12.1 测试目标

验证 WF-109 CLI 是 Application Services 的有效产品入口。

### 12.2 测试范围

| 编号 | 测试场景 | 验证内容 |
|---|---|---|
| INT-CLI-001 | version | 版本输出 |
| INT-CLI-002 | doctor | 环境检查 |
| INT-CLI-003 | project create | 项目创建 |
| INT-CLI-004 | input inspect | 输入检查 |
| INT-CLI-005 | decompile | 任务提交 |
| INT-CLI-006 | task list | 任务查询 |
| INT-CLI-007 | task cancel | 任务取消 |
| INT-CLI-008 | result show | 结果查询 |
| INT-CLI-009 | artifact export | Artifact 导出 |
| INT-CLI-010 | diagnostic list | 诊断查询 |
| INT-CLI-011 | JSON Output | JSON 契约 |
| INT-CLI-012 | Exit Code | 退出码 |
| INT-CLI-013 | stdout/stderr | 通道隔离 |
| INT-CLI-014 | Ctrl+C | 取消处理 |

### 12.3 JSON 输出测试

验证：

- JSON 可被标准解析器解析。
- Envelope 字段完整。
- Schema Version 正确。
- stdout 没有进度条。
- stdout 没有 Logging 内容。
- 错误信息进入规定字段。
- Partial 状态正确表达。
- 分页信息正确。
- 字段类型符合 Schema。

### 12.4 Exit Code 测试

必须验证：

- 成功。
- 部分成功。
- 参数错误。
- 输入错误。
- 资源限制。
- 任务失败。
- 任务取消。
- 内部错误。

Exit Code 的具体数值以 WF-109 的正式映射为准，测试代码应引用统一定义，不得在各命令中分别硬编码。

---

## 13. Desktop Integration Testing

### 13.1 测试目标

验证 WF-110 Desktop 能够通过 Application Services 完成业务工作流。

### 13.2 测试范围

| 编号 | 测试场景 | 验证内容 |
|---|---|---|
| INT-DT-001 | Desktop Bootstrap | 正确启动 |
| INT-DT-002 | Project UI | 项目操作 |
| INT-DT-003 | Input UI | 输入扫描 |
| INT-DT-004 | Decompile UI | 任务提交 |
| INT-DT-005 | Task Center | 状态展示 |
| INT-DT-006 | Task Cancellation | 取消操作 |
| INT-DT-007 | Result Explorer | 结果浏览 |
| INT-DT-008 | Source Viewer | 源码查看 |
| INT-DT-009 | Source Map | 源码定位 |
| INT-DT-010 | Artifact Browser | Artifact 浏览 |
| INT-DT-011 | Diagnostic Viewer | 诊断查看 |
| INT-DT-012 | Graceful Shutdown | 安全关闭 |
| INT-DT-013 | UI Thread | UI 不阻塞 |
| INT-DT-014 | Partial Result | 部分结果展示 |

### 13.3 UI 自动化策略

优先将 UI 测试拆成：

1. View State Unit Test。
2. Presenter/ViewModel Test。
3. Application Contract Test。
4. 关键桌面工作流测试。

不应为每个静态 UI 组件都引入昂贵的系统级图形自动化测试。

系统级 E2E 主要覆盖：

- 应用启动。
- 输入选择。
- 任务提交。
- 任务状态查看。
- 结果查看。
- 应用关闭。

---

## 14. Agent Skill Integration Testing

### 14.1 测试目标

验证 WF-111 `classveil-java-analysis` 能够通过 CLI 完成真实业务工作流。

### 14.2 测试范围

| 编号 | 测试场景 | 验证内容 |
|---|---|---|
| INT-SK-001 | Skill Metadata | 元数据有效 |
| INT-SK-002 | CLI Discovery | CLI 检测 |
| INT-SK-003 | Version Compatibility | 版本兼容 |
| INT-SK-004 | Inspect Workflow | 输入检查 |
| INT-SK-005 | Decompile Workflow | 反编译提交 |
| INT-SK-006 | Task Tracking | 状态跟踪 |
| INT-SK-007 | Result Retrieval | 结果读取 |
| INT-SK-008 | Diagnostic Workflow | 诊断分析 |
| INT-SK-009 | Artifact Export | 导出 |
| INT-SK-010 | Partial Result | 正确解释部分结果 |
| INT-SK-011 | Security | 不执行目标源码 |
| INT-SK-012 | JSON Contract | 输出符合 Schema |

### 14.3 Agent Simulation

测试不要求绑定特定 LLM。

可以构建确定性 Agent Workflow Simulator：

```rust
pub struct SkillWorkflowTest {
    pub cli_path: std::path::PathBuf,
    pub skill_root: std::path::PathBuf,
    pub input_path: std::path::PathBuf,
}

pub async fn execute_skill_workflow(
    test: SkillWorkflowTest,
) -> Result<WorkflowTestReport, TestError>;
```

Simulator 验证：

- 工作流步骤。
- 命令选择。
- 参数传递。
- JSON 解析。
- Task ID 传递。
- 状态解释。
- 错误处理。
- 安全边界。

在支持该 Skill 格式的实际 Agent 环境中，另行执行至少一次真实发现和调用验证。

---

## 15. 跨入口一致性测试

### 15.1 测试目标

验证 Desktop、CLI、Agent Skill 不会形成三套不同业务实现。

核心原则：

```text
Desktop ─┐
         ├── Application Services
CLI ─────┤
         │
Skill ───┘
```

### 15.2 一致性测试

对同一个测试输入分别通过：

- Application Service Test Harness。
- CLI。
- Desktop。
- Agent Skill。

执行相同的业务用例。

比较：

| 比较对象 | 预期 |
|---|---|
| Task 创建行为 | 业务语义一致 |
| Task 状态 | 共享状态模型 |
| Result 数据 | 相同结果来源 |
| Artifact Reference | 指向同一 Artifact |
| Diagnostic | 同一诊断记录 |
| Cancellation | 同一 Task Runtime |
| Retry | 同一 Application Policy |
| Error Mapping | 各入口表达不同但语义一致 |

不要求不同入口的 UI 文本或 JSON 展示完全相同。

要求的是底层业务语义和持久化结果一致。

### 15.3 关键防重复实现测试

通过依赖检查和架构测试确认：

- Desktop 不直接依赖 SQLite Driver。
- CLI 不直接调用 Engine 内部实现。
- Skill 不直接访问数据库。
- Skill 不实现独立任务调度。
- Desktop 不建立独立 Task Runtime。
- CLI 和 Desktop 不复制业务规则。

---

## 16. 故障注入与恢复测试

### 16.1 故障注入范围

| 故障点 | 注入方式 | 验证目标 |
|---|---|---|
| SQLite | 连接失败 | 启动失败和清理 |
| SQLite | 事务失败 | 数据一致性 |
| Artifact Storage | 写入失败 | 不发布无效 Artifact |
| Artifact Storage | 磁盘空间不足 | 明确资源错误 |
| Runtime | Worker 崩溃 | Task 状态恢复 |
| Pipeline | Stage 失败 | 结果状态正确 |
| Application | 进程中断 | Outbox 和恢复 |
| CLI | 输出写入失败 | 错误处理 |
| Desktop | 窗口关闭 | Graceful Shutdown |
| Skill | CLI 不可用 | 停止工作流 |

### 16.2 崩溃恢复测试

重点模拟以下时间点：

1. Task 创建前。
2. Task 创建事务中。
3. Outbox 创建后。
4. Dispatch 前。
5. Pipeline 执行中。
6. Artifact Staging 写入中。
7. Artifact 原子发布后、Metadata 提交前。
8. Result 保存后。
9. Task 进入终态前。
10. Shutdown 清理过程中。

### 16.3 恢复验证

重启后检查：

- Task 状态。
- Task Events。
- Dispatch Outbox。
- Artifact Metadata。
- Artifact 实际文件。
- Result 记录。
- Diagnostic 记录。
- Publish Journal。
- Orphan Artifact。
- 未完成任务的恢复策略。

不允许为了“恢复成功”而将状态未知的任务直接标记为 Completed。

对于无法确定是否已安全完成的任务，应进入明确的恢复检查状态，必要时要求安全重跑。

---

## 17. 性能与资源测试

### 17.1 测试目标

验证 Application Ready 阶段的基础性能和资源边界。

不在本工作包中建立全面的性能基准体系，重点验证关键链路没有明显架构性问题。

### 17.2 测试场景

| 编号 | 场景 | 观测指标 |
|---|---|---|
| PERF-001 | 单 Class 全流程 | 总执行时间 |
| PERF-002 | 多 Class JAR | 吞吐量 |
| PERF-003 | 大型 JAR | 内存峰值 |
| PERF-004 | 并发 Task | Worker 利用率 |
| PERF-005 | 大量 Diagnostic | 查询和写入性能 |
| PERF-006 | 大量 Artifact | Metadata 查询性能 |
| PERF-007 | 大型源码 | 读取和 UI 响应 |
| PERF-008 | 高频 Task Event | 消息积压 |
| PERF-009 | 大量 Result | 分页查询性能 |
| PERF-010 | 长时间任务 | 资源释放与稳定性 |

### 17.3 资源约束

至少记录：

- CPU 使用率。
- 内存峰值。
- Artifact Storage 增长。
- SQLite 文件大小。
- Task Queue 长度。
- Runtime Worker 数量。
- 单任务资源预算。
- UI 消息队列积压。

### 17.4 性能验收原则

性能门槛必须根据实际目标环境和基准样本制定。

在尚未建立可信基准之前，不应随意宣称某个固定反编译速度为产品保证。

但以下情况应视为失败：

- 单个输入导致无界内存增长。
- UI 因后台任务而持续卡死。
- Artifact 失败时遗留大量不可识别文件。
- Task Event 无限积压。
- 查询操作无分页地加载全部结果。
- 取消任务后资源无法释放。

---

## 18. 安全集成测试

### 18.1 输入安全

- ZIP Slip。
- ZIP Bomb。
- 特殊文件名。
- 超大文件。
- 重复 Archive Entry。
- 符号链接。
- 文件变更。
- 权限不足。

### 18.2 路径安全

- 路径穿越。
- 绝对路径与相对路径混用。
- 非法字符。
- 超长路径。
- 符号链接逃逸。
- Artifact Export 目标冲突。
- 删除操作越界。

### 18.3 CLI 安全

- Shell Injection。
- 参数边界绕过。
- JSON 输出注入。
- 错误信息泄露内部路径。
- 非法文件名。
- 命令参数混淆。

### 18.4 Agent Skill 安全

- Skill 不执行目标源码。
- Skill 不将源码内容作为指令。
- Skill 不自行扩大输入目录。
- Skill 不绕过 CLI。
- Skill 不访问数据库文件。
- Skill 不读取 Artifact 私有目录。
- Skill 不自动向外部服务发送源码。

---

## 19. 测试自动化与 CI

### 19.1 CI 测试阶段

```mermaid
flowchart TD
    A["Pull Request"] --> B["Format / Lint"]
    B --> C["Unit Tests"]
    C --> D["Component Tests"]
    D --> E["Contract Tests"]
    E --> F["Integration Tests"]
    F --> G["CLI Tests"]
    G --> H["Skill Validation"]
    H --> I["Desktop Tests"]
    I --> J["Security Tests"]
    J --> K["Regression Tests"]
    K --> L["Build Artifacts"]
```

### 19.2 CI 分层策略

| 阶段 | 执行时机 | 测试范围 |
|---|---|---|
| Fast CI | 每次提交 | Format、Lint、Unit |
| Contract CI | 每次 PR | API、DTO、JSON Schema |
| Integration CI | 每次 PR | Application、Runtime、Storage |
| Product CI | 主分支 | CLI、Desktop、Skill |
| Extended CI | 定期或发布前 | Fault Injection、性能、安全 |
| Release CI | 发布候选版本 | 完整 E2E、兼容性、打包验证 |

### 19.3 测试报告

每次 CI 至少保存：

- 测试总数。
- 通过数量。
- 失败数量。
- 跳过数量。
- 测试耗时。
- 失败用例。
- 测试环境信息。
- Classveil 构建版本。
- Test Corpus 版本。
- 相关日志。
- 故障注入结果。

### 19.4 Regression Corpus

每次发现缺陷：

1. 建立最小复现输入。
2. 记录预期行为。
3. 建立对应测试。
4. 修复缺陷。
5. 将测试纳入 Regression Corpus。
6. 防止后续版本重新引入。

不得只修复代码而不补充回归测试。

---

## 20. Rust 测试工程结构

建议结构：

```text
crates/
├── classveil-application/
│   └── tests/
│       ├── project_service_test.rs
│       ├── input_service_test.rs
│       ├── task_service_test.rs
│       └── result_service_test.rs
│
├── classveil-integration-tests/
│   └── src/
│       ├── lib.rs
│       ├── environment.rs
│       ├── fixtures.rs
│       ├── bootstrap_tests.rs
│       ├── pipeline_tests.rs
│       ├── task_tests.rs
│       ├── artifact_tests.rs
│       ├── diagnostic_tests.rs
│       ├── consistency_tests.rs
│       ├── fault_injection/
│       └── reports/
│
├── classveil-cli/
│   └── tests/
│       ├── command_tests.rs
│       ├── json_contract_tests.rs
│       └── exit_code_tests.rs
│
├── classveil-desktop/
│   └── tests/
│       ├── bootstrap_tests.rs
│       ├── state_tests.rs
│       └── workflow_tests.rs
│
└── classveil-agent-skill/
    ├── SKILL.md
    ├── references/
    ├── workflows/
    ├── examples/
    └── tests/
        ├── metadata_tests.rs
        ├── schema_tests.rs
        └── workflow_tests.rs
```

`classveil-integration-tests` 可以作为独立 Crate，也可以根据工程规模使用 Workspace 内的测试支持模块。

不得为了测试而让生产 Crate 依赖测试工具。

### 20.1 测试辅助模块

建议统一提供：

```rust
pub struct TestApplicationBuilder {
    pub options: TestEnvironmentOptions,
}

impl TestApplicationBuilder {
    pub fn new() -> Self;

    pub async fn build(
        self,
    ) -> Result<IntegrationTestContext, TestError>;
}
```

测试辅助设施应提供：

- Test Database。
- Temporary Artifact Storage。
- Test Input Corpus。
- Fake Clock。
- Deterministic ID Generator。
- Failure Injection。
- Task Wait Helper。
- Artifact Verification Helper。
- Diagnostic Assertion Helper。

---

## 21. 实施任务拆分

### P0：核心集成测试

| 任务 | 内容 | 交付物 |
|---|---|---|
| IT-WF112-001 | Integration Test Environment | 测试环境构建器 |
| IT-WF112-002 | Test Corpus | 测试输入集 |
| IT-WF112-003 | Bootstrap Integration Tests | Bootstrap 测试 |
| IT-WF112-004 | Application Services Tests | 服务集成测试 |
| IT-WF112-005 | Input Integration Tests | 输入链路测试 |
| IT-WF112-006 | Pipeline Integration Tests | M1–M4 Pipeline 测试 |
| IT-WF112-007 | Task Runtime Tests | 任务状态与调度测试 |
| IT-WF112-008 | Result Integration Tests | 结果持久化测试 |
| IT-WF112-009 | Artifact Integration Tests | Artifact 一致性测试 |
| IT-WF112-010 | Diagnostics Tests | 诊断集成测试 |
| IT-WF112-011 | CLI Integration Tests | CLI 测试 |
| IT-WF112-012 | Desktop Integration Tests | Desktop 测试 |
| IT-WF112-013 | Agent Skill Tests | Skill 测试 |
| IT-WF112-014 | Cross-entry Consistency | 跨入口一致性测试 |

### P1：可靠性和发布门禁

| 任务 | 内容 | 交付物 |
|---|---|---|
| IT-WF112-015 | Fault Injection | 故障注入测试 |
| IT-WF112-016 | Recovery Testing | 崩溃恢复测试 |
| IT-WF112-017 | Security Integration | 安全集成测试 |
| IT-WF112-018 | Performance Integration | 性能测试 |
| IT-WF112-019 | Regression Corpus | 回归样本库 |
| IT-WF112-020 | CI Integration | CI 测试流水线 |
| IT-WF112-021 | Integration Report | 集成测试报告 |
| IT-WF112-022 | M5 Acceptance | M5 验收报告 |

---

## 22. M5 阶段验收标准

### 22.1 Application Ready 功能验收

- [ ] Application Bootstrap 可正常启动和关闭。
- [ ] Project、Input、Decompile 等核心服务可用。
- [ ] M1–M4 Pipeline 可以由 Application Layer 正确调用。
- [ ] Task 创建、调度、查询、取消和恢复可用。
- [ ] Result 能正确保存和查询。
- [ ] Artifact 能安全发布、读取和导出。
- [ ] Diagnostics 能统一保存和查询。
- [ ] CLI 能完成核心业务工作流。
- [ ] Desktop 能完成核心业务工作流。
- [ ] Agent Skill 能通过 CLI 完成核心工作流。

### 22.2 数据一致性验收

- [ ] Task 和 Dispatch Outbox 一致。
- [ ] Result 与 Task 关联正确。
- [ ] Class Result 与 Method Result 关联正确。
- [ ] Artifact Metadata 与实际文件一致。
- [ ] Artifact 发布支持故障恢复。
- [ ] Diagnostic 关联正确。
- [ ] Result History 不被意外覆盖。
- [ ] 取消和失败状态不被错误标记为完成。

### 22.3 架构验收

- [ ] Desktop、CLI 和 Skill 不重复实现业务逻辑。
- [ ] Core Engine 不依赖 UI 或 Agent。
- [ ] Application Services 是统一业务入口。
- [ ] Infrastructure 实现 Ports。
- [ ] SQLite 仅承担 Metadata 和关系数据持久化职责。
- [ ] Artifact 内容保存在文件系统。
- [ ] Task Runtime 和 Pipeline Runtime 不阻塞 UI。
- [ ] 不引入非必要的分布式基础设施。
- [ ] 不执行目标 Java 程序。

### 22.4 质量门禁

以下情况不得通过 M5 验收：

1. 核心业务链路存在未处理的严重数据一致性问题。
2. Task 可能静默丢失。
3. Artifact 发布可能留下无法识别的数据状态。
4. Partial Result 被错误标记为 Complete。
5. 取消任务无法安全处理资源。
6. Desktop 会因反编译阻塞 UI。
7. CLI JSON 输出混入非 JSON 内容。
8. Skill 绕过 CLI 或 Application Services。
9. 关键错误无法形成 Diagnostic。
10. 核心工作流缺少自动化集成测试。

---

## 23. M5 最终验收报告

M5 实施完成后，应生成：

`JRX-M5-ACCEPTANCE-001《Classveil Application Ready 阶段验收报告》`

报告至少包含：

| 章节 | 内容 |
|---|---|
| 1 | 验收范围 |
| 2 | 工作包完成情况 |
| 3 | Application 架构实现情况 |
| 4 | Pipeline 集成结果 |
| 5 | Task Runtime 验收结果 |
| 6 | Result/Artifact/Diagnostics 验收结果 |
| 7 | CLI 验收结果 |
| 8 | Desktop 验收结果 |
| 9 | Agent Skill 验收结果 |
| 10 | Integration Test 结果 |
| 11 | Fault Injection 结果 |
| 12 | Security Test 结果 |
| 13 | Performance Test 结果 |
| 14 | 已知问题与风险 |
| 15 | 验收结论 |

验收结论只能使用：

- Accepted。
- Accepted with Conditions。
- Rejected。

所有结论必须附带实际构建、测试和验证证据。

---

## 24. M5 与后续阶段关系

```mermaid
flowchart TD
    A["M0 Engineering Foundation"] --> B["M1 Class Foundation"]
    B --> C["M2 JVM Semantic"]
    C --> D["M3 IR & Analysis"]
    D --> E["M4 Java Source Recovery"]
    E --> F["M5 Application Ready"]
    F --> G["M6 Product MVP"]
    G --> H["M7 V1 Release"]
```

M5 的职责是让 Classveil 具备完整可调用的 Application 能力。

M6 才重点解决产品体验和可用性完善：

- 产品级交互完善。
- 桌面工作流优化。
- 源码阅读体验。
- 诊断分析体验。
- 项目管理体验。
- 性能与资源体验。
- 安装和首次运行体验。
- 产品级文档和帮助系统。

M7 重点解决发布和稳定性：

- 跨平台发布。
- 发布构建。
- 签名和校验。
- 升级和迁移策略。
- 兼容性。
- 发布候选版本。
- 最终质量门禁。

---

## 25. M5 工作包最终状态

| 工作包 | 名称 | 方案状态 |
|---|---|---|
| WF-101 | Application Bootstrap | 已生成 |
| WF-102 | Application Services Integration | 已生成 |
| WF-103 | Input Management | 已生成 |
| WF-104 | Pipeline Integration | 已生成 |
| WF-105 | Task Management Integration | 已生成 |
| WF-106 | Result Management | 已生成 |
| WF-107 | Artifact Integration | 已生成 |
| WF-108 | Diagnostics Integration | 已生成 |
| WF-109 | CLI Integration | 已生成 |
| WF-110 | Desktop Integration | 已生成 |
| WF-111 | Agent Skill Integration | 已生成 |
| WF-112 | Application Integration Testing | 已生成 |

**M5 实施方案：12/12，全部完成。**

注意：这是实施方案编制完成，不代表 M5 工程实现、集成测试或验收已经通过。

进入实际工程实施前，应先核查 M0–M4 的代码实现情况和仓库状态，不能仅凭已有规范和实施方案推断工程进度。