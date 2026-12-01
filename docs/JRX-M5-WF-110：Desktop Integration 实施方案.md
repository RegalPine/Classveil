# JRX-M5-WF-110：Desktop Integration 实施方案

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：桌面与 CLI 共用同一个 `ApplicationContext`，其仓库全为
> 内存适配器：启动不建目录/不开库/不写日志，冷启动不再读回上一轮的任务、结果与产物（历史任务
> 不展示），也不再持久化工作区/UI 状态；关闭无库句柄可关。图中的 SQLite / Artifact Storage 节点、
> 启动恢复与“允许持久化的 UI 状态”均已**未接线**；界面布局、交互与渲染基线仍有效。

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M5-WF-110 |
| 文档名称 | Desktop Integration 实施方案 |
| 所属产品 | Classveil |
| 所属阶段 | M5 — Application Ready |
| 工作包 | WF-110 |
| 桌面技术 | Rust + gpui（`=0.2.2`，见 JRX-TECH-013 ADR-013） |
| 依赖工作包 | WF-101 至 WF-108 |
| 关联规范 | JRX-TECH-002、003、006、013、017、019 |
| 文档状态 | 实施方案 |
| 优先级 | P0 |
| 下一工作包 | JRX-M5-WF-111 Agent Skill Integration |

---

## 1. 实施目标

### 1.1 建设目标

建立 Classveil Desktop 桌面应用，使用户能够通过图形界面完成 Java Class、JAR、ZIP 和目录的导入、反编译任务管理、结果浏览、源码查看、诊断分析及 Artifact 管理。

Desktop 必须与 CLI 共享同一套 Application Services 和 Core Engine。

本工作包的核心目标：

1. 建立 Desktop 与 Application Bootstrap 的集成关系。
2. 建立桌面工作区和导航结构。
3. 建立各业务页面与 Application Services 的调用映射。
4. 建立 UI 状态管理和异步任务处理机制。
5. 建立源码、结果、Artifact、Diagnostic 的统一浏览体验。
6. 建立长时间任务的进度、取消和错误反馈机制。
7. 建立 Desktop 与 CLI 的业务一致性验证机制。
8. 建立可自动化测试的桌面应用结构。

### 1.2 非目标

本工作包不负责：

- 重新实现 Java Class 解析。
- 重新实现 JVM Semantic。
- 重新实现 CFG、SSA 和 Dataflow。
- 重新实现 Java Source Recovery。
- 直接访问 SQLite。
- 直接管理 Artifact 文件。
- 在 UI 线程执行反编译。
- 在 Desktop 内复制 CLI 的业务逻辑。
- 创建独立于 Application Layer 的业务规则。
- 建设云端服务或远程任务调度系统。

---

## 2. 总体架构

### 2.1 分层关系

```mermaid
flowchart TB
    subgraph Desktop["Desktop Presentation"]
        Shell["Application Shell"]
        Nav["Navigation"]
        Pages["Feature Pages"]
        State["UI State"]
        Components["Reusable UI Components"]
    end

    subgraph App["Application Layer"]
        Context["ApplicationContext"]
        Services["Application Services"]
        Task["Task Management"]
        Results["Result Management"]
        Artifacts["Artifact Management"]
        Diagnostics["Diagnostics Management"]
    end

    subgraph Runtime["Execution Runtime"]
        Scheduler["Task Scheduler"]
        Pipeline["Pipeline Runtime"]
        Engine["Core Engine M1-M4"]
    end

    subgraph Infra["Infrastructure"]
        SQLite["SQLite"]
        Storage["Artifact Storage"]
        Logging["Logging"]
    end

    Shell --> Context
    Pages --> Services
    Pages --> Task
    Pages --> Results
    Pages --> Artifacts
    Pages --> Diagnostics
    Pages --> State

    Services --> Scheduler
    Scheduler --> Pipeline
    Pipeline --> Engine

    Services --> SQLite
    Services --> Storage
    Context --> Logging
```

### 2.2 职责划分

| 层次 | 职责 |
|---|---|
| Desktop Shell | 应用窗口、导航、全局布局 |
| Feature Pages | 业务页面展示与用户交互 |
| UI State | 页面状态、筛选条件、选择状态 |
| UI Components | 可复用展示组件 |
| Application Services | 业务用例、事务协调、业务验证 |
| Task Runtime | 后台任务调度和执行 |
| Core Engine | Java 解析、分析与源码恢复 |
| Infrastructure | SQLite、Artifact Storage、Logging |

### 2.3 核心原则

Desktop 只能通过 Application Services 访问业务能力。

禁止以下依赖：

```text
Desktop UI
    ├── SQLite Connection
    ├── rusqlite / sqlx Repository
    ├── Artifact File Path
    └── Core Engine Internal API
```

正确关系：

```text
Desktop UI
    ↓
Application Services
    ↓
Application Ports
    ↓
Infrastructure Implementations
```

Desktop 不应知道数据库表结构和 Artifact 的内部物理存储路径。

---

## 3. Desktop Bootstrap

### 3.1 Bootstrap 复用

Desktop 必须复用 WF-101 建立的 Application Bootstrap。

不得在 Desktop 内重新创建独立服务容器。

启动过程：

```mermaid
sequenceDiagram
    participant Main as Desktop Main
    participant Boot as Application Bootstrap
    participant Ctx as ApplicationContext
    participant UI as Desktop Shell

    Main->>Boot: initialize(config)
    Boot->>Boot: Load Configuration
    Boot->>Boot: Initialize Logging
    Boot->>Boot: Initialize SQLite
    Boot->>Boot: Initialize Artifact Storage
    Boot->>Boot: Initialize Task Runtime
    Boot->>Boot: Assemble Application Services
    Boot-->>Ctx: ApplicationContext
    Ctx-->>Main: Ready
    Main->>UI: Launch gpui Application
    UI->>Ctx: Use Application Services
```

### 3.2 初始化接口

```rust
pub struct DesktopBootstrapOptions {
    pub home_dir: Option<std::path::PathBuf>,
    pub config_path: Option<std::path::PathBuf>,
}

pub struct DesktopRuntime {
    pub application: std::sync::Arc<ApplicationContext>,
}

pub async fn initialize_desktop(
    options: DesktopBootstrapOptions,
) -> Result<DesktopRuntime, ApplicationError>;
```

说明：

- `ApplicationContext` 是 WF-101 的统一上下文。
- Desktop Runtime 仅保存对上下文的共享引用。
- 不允许页面自行初始化 Repository。
- 不允许 Desktop 创建第二套 Task Runtime。
- 启动失败必须返回明确错误并释放已初始化资源。

### 3.3 窗口关闭

窗口关闭时：

1. 检查是否存在运行中的任务。
2. 如果存在任务，提示用户选择关闭策略。
3. 发送 Graceful Shutdown 请求。
4. 停止接受新的任务。
5. 根据应用关闭策略处理正在执行的任务。
6. 等待可安全完成的资源清理。
7. 关闭数据库和 Artifact Storage。
8. 结束进程。

关闭窗口不能直接强制终止正在写入 Artifact 的任务。

---

## 4. 主窗口与工作区

### 4.1 总体布局

```text
┌──────────────────────────────────────────────────────────────┐
│ Classveil                               Settings   Help       │
├──────────────┬───────────────────────────────────────────────┤
│              │                                               │
│ Dashboard    │                                               │
│              │                Workspace                      │
│ Projects     │                                               │
│              │                                               │
│ Inputs       │                                               │
│              │                                               │
│ Decompile    │                                               │
│              │                                               │
│ Tasks        │                                               │
│              │                                               │
│ Results      │                                               │
│              │                                               │
│ Artifacts    │                                               │
│              │                                               │
│ Diagnostics  │                                               │
│              │                                               │
│ Settings     │                                               │
├──────────────┴───────────────────────────────────────────────┤
│ Ready | Active Tasks: 0 | Diagnostics: 0                    │
└──────────────────────────────────────────────────────────────┘
```

### 4.2 页面导航

| 页面 | 页面标识 | 主要功能 |
|---|---|---|
| Dashboard | dashboard | 最近项目、最近任务、系统状态 |
| Projects | projects | 项目创建、查询和管理 |
| Inputs | inputs | 输入文件与输入清单 |
| Decompile | decompile | 创建反编译任务 |
| Tasks | tasks | 任务列表和任务详情 |
| Results | results | 反编译结果浏览 |
| Source Viewer | source | Java 源码查看 |
| Artifacts | artifacts | Artifact 管理 |
| Diagnostics | diagnostics | 诊断信息分析 |
| Settings | settings | 应用配置 |

Source Viewer 可以作为 Results 的子视图，不要求必须成为独立一级导航。

### 4.3 全局 UI 状态

```rust
pub struct DesktopState {
    pub active_page: PageId,
    pub selected_project: Option<ProjectId>,
    pub selected_task: Option<TaskId>,
    pub selected_class: Option<ClassResultId>,
    pub selected_method: Option<MethodResultId>,
    pub notifications: Vec<UiNotification>,
}
```

全局状态仅用于页面导航和跨页面选择。

业务实体必须通过 Application Services 查询，不能将 UI 缓存当作业务事实来源。

---

## 5. 页面实施方案

### 5.1 Dashboard

主要展示：

- 最近访问项目。
- 最近提交任务。
- 当前运行任务。
- 最近完成任务。
- 最近诊断摘要。
- Artifact 存储状态。

Dashboard 不应自行聚合底层数据库数据。

使用 Project、Task、Result、Diagnostics 等 Application Services 提供的查询接口。

V1 不建设复杂的统计分析中心。

### 5.2 Project 管理

功能：

- 项目列表。
- 创建项目。
- 查看项目。
- 修改项目元数据。
- 删除项目。
- 查看项目关联任务。

页面操作映射：

| 操作 | Application Service |
|---|---|
| 创建 | ProjectApplicationService |
| 查询列表 | ProjectQueryService |
| 查询详情 | ProjectQueryService |
| 更新 | ProjectApplicationService |
| 删除 | ProjectApplicationService |
| 查询任务 | TaskQueryService |

删除项目必须检查关联任务和 Artifact 的保留策略。

禁止 UI 直接删除目录。

### 5.3 Input 管理

功能：

- 选择单个 `.class` 文件。
- 选择 `.jar` 文件。
- 选择 `.zip` 文件。
- 选择目录。
- 执行输入扫描。
- 查看 Input Manifest。
- 查看 Class Entry。
- 查看扫描警告和失败原因。

输入状态：

```rust
pub enum InputViewStatus {
    NotScanned,
    Scanning,
    Complete,
    CompletedWithWarnings,
    Partial,
    Failed,
    Cancelled,
}
```

Input 页面只展示 WF-103 的扫描结果。

文件选择器负责选择路径，不负责读取、解析或验证 Class 文件内容。

### 5.4 Decompile Workflow

反编译工作流分为五个步骤：

```mermaid
flowchart TD
    A["选择项目"] --> B["选择输入"]
    B --> C["检查输入清单"]
    C --> D["设置反编译选项"]
    D --> E["确认任务"]
    E --> F["提交 Decompile Task"]
    F --> G["进入 Task Center"]
```

反编译选项包括：

- 输入来源。
- 目标 Java Language Version。
- 是否生成 Java AST Artifact。
- 是否保存 IR/CFG/SSA Artifact。
- 是否生成 Source Map。
- 是否生成质量评估报告。
- 部分恢复策略。
- 资源限制。

选项必须映射到已有 Application DTO，不得由 UI 定义一套新的 Engine 参数体系。

任务提交：

```rust
pub struct DecompileViewModel {
    pub project_id: Option<ProjectId>,
    pub input_id: Option<InputId>,
    pub target_java_version: Option<u16>,
    pub include_analysis_artifacts: bool,
    pub generate_source_map: bool,
    pub generate_quality_report: bool,
}
```

```rust
pub async fn submit_decompile(
    service: &dyn DecompileApplicationService,
    request: DecompileRequest,
) -> Result<TaskId, ApplicationError>;
```

提交成功后展示 Task ID，并跳转 Task Center。

### 5.5 Task Center

主要功能：

- 查询任务列表。
- 按状态筛选。
- 查看任务详情。
- 查看任务阶段。
- 查看真实执行进度。
- 请求取消。
- 重试允许重试的任务。
- 查看任务历史事件。
- 查看任务失败原因。

任务状态展示：

| 业务状态 | UI 展示 |
|---|---|
| Created | Created |
| Queued | Queued |
| Dispatching | Dispatching |
| Running | Running |
| Cancelling | Cancelling |
| Completed | Completed |
| Partial | Partial |
| Failed | Failed |
| Cancelled | Cancelled |

必须区分：

- 用户发出了取消请求。
- Runtime 已接受取消请求。
- Runtime 已完成取消。
- Artifact 正在执行安全清理。

进度展示只使用真实 Task Events 和 Pipeline Events。

不得使用固定时间估算或人为增长的百分比伪装执行进度。

### 5.6 Result Explorer

结果采用层级结构：

```text
Task Result
  ├── Class Result
  │     ├── Class Metadata
  │     ├── Method Result
  │     │     ├── Java Source
  │     │     ├── Recovery Status
  │     │     ├── Fidelity Assessment
  │     │     ├── Quality Assessment
  │     │     └── Diagnostics
  │     └── Class Diagnostics
  └── Task Diagnostics
```

结果状态必须明确区分：

- Complete
- Partial
- Unsupported
- Failed
- Cancelled

Fidelity 和 Quality 必须分开展示。

示例：

| 评价维度 | 展示内容 |
|---|---|
| Semantic Fidelity | 语义恢复保真度 |
| Source Quality | 源码质量 |
| Compilation Validity | 编译验证状态 |
| Recovery Completeness | 恢复完整性 |

不能将多个维度简单平均后只显示一个“反编译质量分数”。

### 5.7 Java Source Viewer

源码查看器应提供：

- Java 源码文本。
- 行号。
- 复制源码。
- 方法定位。
- Diagnostic 定位。
- Source Map 导航。
- Class/Method 信息。
- 恢复状态。
- 质量评价摘要。

建议布局：

```text
┌─────────────────────────────────────────────────────────────┐
│ ExampleClass.java       Complete       Fidelity: ...        │
├─────────────────────────────────────────────────────────────┤
│ Source Tree         │ Source Editor                          │
│                     │                                        │
│ ExampleClass        │  1 package example;                    │
│  ├─ methodA()       │  2                                      │
│  ├─ methodB()       │  3 public class ExampleClass {          │
│  └─ methodC()       │  4     public void methodA() {          │
│                     │  5         ...                          │
├─────────────────────┴────────────────────────────────────────┤
│ Diagnostics | Source Map | Recovery Details                  │
└─────────────────────────────────────────────────────────────┘
```

源码读取必须通过 Artifact Application Service。

禁止将 Artifact 内部路径传递给 Source Viewer。

#### 大文件处理

V1 应采用受控读取策略：

1. 优先支持常规源码文件完整读取。
2. 对超大文件实施大小限制。
3. 对文件读取进行异步处理。
4. 避免在每帧重新读取 Artifact。
5. 缓存最近打开的源码内容。
6. 缓存必须受内存预算控制。

虚拟滚动和分页读取可以作为性能优化项，不应在缺乏实际测量时过度设计。

#### Source Map 定位

需要严格区分：

- UTF-8 Byte Offset。
- Unicode 字符位置。
- 行号。
- 列号。

Rust String 的字节索引不能直接作为 UI 字符列位置。

定位过程：

```text
Diagnostic Location
    ↓
Source Map
    ↓
Generated Source Span
    ↓
Source Viewer Position
    ↓
Highlight Range
```

若定位信息缺失，仍应展示诊断，但不能伪造源码位置。

### 5.8 Artifact Browser

功能：

- Artifact 列表。
- Artifact 类型筛选。
- Artifact 归属信息。
- Artifact Metadata。
- Hash。
- Size。
- 创建时间。
- 完整性状态。
- 预览。
- 导出。
- 验证。

页面必须通过 Artifact Application Service 获取信息。

Artifact 内部存储路径不得暴露给 UI。

导出操作调用 Artifact Export Service。

对于 Unavailable 或 Corrupted Artifact，显示 Broken Reference，并提供诊断信息。

### 5.9 Diagnostic Viewer

功能：

- Diagnostic 列表。
- 严重级别筛选。
- Category 筛选。
- Code 搜索。
- Task/Class/Method 筛选。
- Stage 筛选。
- 诊断详情。
- Evidence 查看。
- 源码位置跳转。

筛选字段：

| 字段 | 用途 |
|---|---|
| Severity | 严重级别 |
| Category | 诊断类别 |
| Code | 诊断代码 |
| Task ID | 任务范围 |
| Class ID | Class 范围 |
| Method ID | Method 范围 |
| Stage | Pipeline 阶段 |
| Status | 诊断状态 |

Diagnostic 与 Logging 必须分离。

日志用于运行时观察，Diagnostic 用于解释输入、分析和恢复过程中发生的问题。

### 5.10 Configuration UI

功能：

- 查看当前配置。
- 修改允许编辑的配置。
- 验证配置。
- 展示配置错误。
- 保存配置。
- 恢复默认值。

配置编辑必须调用 Configuration Application Service。

不能直接修改本地配置文件。

涉及路径、资源限制和安全边界的配置应提供明确验证结果。

---

## 6. UI 状态管理

### 6.1 状态分类

区分三类状态：

| 状态类别 | 示例 | 生命周期 |
|---|---|---|
| UI View State | 当前页、展开节点、筛选条件 | 短期 |
| Application State | Task 状态、Project 数据 | Application 管理 |
| Persistent State | 配置、项目、任务历史 | 持久化 |

UI View State 不得成为业务事实来源。

### 6.2 页面状态模型

建议使用明确状态枚举：

```rust
pub enum ViewState<T> {
    Initial,
    Loading,
    Ready(T),
    Empty,
    Partial {
        data: T,
        warnings: Vec<UiDiagnostic>,
    },
    Failed(UiError),
}
```

不要通过多个独立布尔变量表达同一个页面状态。

例如，避免：

```rust
struct PageState {
    loading: bool,
    failed: bool,
    empty: bool,
    completed: bool,
}
```

这类设计容易产生互相矛盾的状态组合。

### 6.3 状态更新

推荐采用：

```text
User Interaction
    ↓
UI Action
    ↓
Application Service
    ↓
Application Result / Event
    ↓
UI Message
    ↓
UI State Update
    ↓
Context::notify 标记窗口脏 → gpui 只重绘受影响节点
```

业务操作成功与否必须由 Application Service 的真实返回结果决定。

---

## 7. 异步执行与 UI 线程

### 7.1 基本原则

反编译、输入扫描、Artifact 导出、结果查询等耗时操作不得阻塞 gpui 主线程。

特别禁止：

- 在 `Workbench::render`（实现 `gpui::Render`）中执行完整反编译。
- 在 UI 帧循环中同步读取大型 Artifact。
- 在 UI 帧循环中执行复杂结果聚合。
- 在 UI 帧循环中执行大规模目录扫描。

### 7.2 异步消息模型

推荐使用后台执行与 UI 消息传递机制。

```rust
pub enum DesktopMessage {
    ProjectLoaded(ProjectList),
    InputScanCompleted(InputScanResult),
    TaskSubmitted(TaskId),
    TaskUpdated(TaskSnapshot),
    TaskCancelled(TaskId),
    ResultLoaded(TaskResult),
    ArtifactLoaded(ArtifactContent),
    DiagnosticLoaded(DiagnosticPage),
    OperationFailed(UiError),
}
```

后台任务完成后，通过线程安全消息通道通知 UI。

UI 在每帧或受控刷新周期消费消息。

### 7.3 并发控制

必须限制：

- 同时执行的 UI 查询数量。
- 同时打开的源码 Artifact 数量。
- 后台文件读取数量。
- UI 消息队列积压。
- 高频 Task Event 刷新。

UI 刷新频率与 Engine 执行频率分离。

### 7.4 Task 进度

进度事件由 Task Runtime 和 Pipeline Runtime 提供。

```rust
pub struct TaskProgressView {
    pub task_id: TaskId,
    pub current_stage: Option<String>,
    pub completed_units: Option<u64>,
    pub total_units: Option<u64>,
    pub status: TaskStatus,
}
```

如果 Runtime 没有可靠的 `total_units`，UI 应显示阶段状态和已处理数量，而不是构造百分比。

---

## 8. Application Services 调用映射

| Desktop 功能 | Application Service | 主要操作 |
|---|---|---|
| Dashboard | Project/Task/Diagnostics Query | 聚合查询 |
| Project | Project Service | CRUD |
| Input | Input Service | Scan/Inspect/Validate |
| Decompile | Decompile Service | Submit |
| Tasks | Task Service | List/Show/Cancel/Retry |
| Results | Result Service | List/Show/Inspect |
| Source Viewer | Artifact Service | Read Source |
| Artifact Browser | Artifact Service | List/Show/Export/Verify |
| Diagnostics | Diagnostics Service | Query/Show/Export |
| Settings | Configuration Service | Show/Validate/Update |

Desktop 不应依赖各 Repository 接口。

---

## 9. 错误反馈与交互规范

### 9.1 错误分类

| 类型 | UI 处理 |
|---|---|
| Validation Error | 就地展示字段错误 |
| Input Error | 展示输入路径和诊断 |
| Unsupported | 显示不支持原因 |
| Partial Result | 展示可用结果和警告 |
| Runtime Error | 展示任务错误详情 |
| Storage Error | 展示 Artifact 存储问题 |
| Internal Error | 展示错误编号和诊断入口 |

### 9.2 操作确认

以下操作需要明确确认：

- 删除项目。
- 删除 Artifact。
- 清理历史任务。
- 覆盖或替换已有输出。
- 退出时中断运行任务。

取消任务与删除任务必须是不同操作。

### 9.3 页面状态覆盖

每个数据页面必须考虑：

- Initial。
- Loading。
- Empty。
- Ready。
- Partial。
- Failed。

不能只实现正常数据加载状态。

### 9.4 通知

通知分为：

- Success。
- Information。
- Warning。
- Error。

短暂通知不能替代持久化的 Task 或 Diagnostic 信息。

---

## 10. 可访问性与可用性

V1 至少满足：

1. 主要页面支持键盘导航。
2. 明确显示当前焦点。
3. 操作按钮提供可理解的文本或提示。
4. 状态不能只通过颜色区分。
5. 错误信息提供可读文本。
6. 源码文本具备合理对比度。
7. 长文本可滚动和选择。
8. 危险操作提供确认。
9. 窗口缩放时主要布局保持可用。
10. 不将过多信息堆积在单一页面。

---

## 11. Crate 与模块结构

建议结构：

```text
crates/
├── classveil-application/
│   └── src/
│
├── classveil-desktop/
│   └── src/
│       ├── main.rs
│       ├── bootstrap.rs
│       ├── app.rs
│       ├── shell/
│       │   ├── mod.rs
│       │   ├── navigation.rs
│       │   ├── layout.rs
│       │   └── notifications.rs
│       ├── state/
│       │   ├── mod.rs
│       │   ├── desktop_state.rs
│       │   └── message.rs
│       ├── features/
│       │   ├── dashboard/
│       │   ├── projects/
│       │   ├── inputs/
│       │   ├── decompile/
│       │   ├── tasks/
│       │   ├── results/
│       │   ├── source_viewer/
│       │   ├── artifacts/
│       │   ├── diagnostics/
│       │   └── settings/
│       ├── components/
│       ├── services/
│       └── theme/
│
└── classveil-ui-components/
    └── src/
        ├── status.rs
        ├── tables.rs
        ├── dialogs.rs
        ├── notifications.rs
        ├── source.rs
        └── pagination.rs
```

是否单独建立 `classveil-ui-components` Crate，应依据复用程度决定。初期可以先作为 Desktop 内部模块，避免过早拆分。

### 11.1 依赖约束

```text
classveil-desktop
    ├── classveil-application
    ├── classveil-domain
    ├── classveil-ui-components
    └── gpui / futures

classveil-application
    ├── classveil-domain
    ├── classveil-engine-contracts
    └── Application Ports
```

Desktop 不得依赖：

- SQLite Driver。
- Artifact Storage 实现。
- M1/M2/M3/M4 内部实现 Crate。
- 具体文件系统存储目录。

---

## 12. 关键接口示例

### 12.1 Desktop Application

```rust
pub struct Workbench {
    pub(crate) context: Arc<ApplicationContext>,
    pub(crate) state: DesktopState,
    pub(crate) runner: TaskRunner,
    // `futures` 的 unbounded 通道而不是 `std::sync::mpsc`：读取端是 foreground
    // executor 上被 `await` 的 Stream，生产者一发送就唤醒主循环，故不需要
    // 定时轮询重绘。
    pub(crate) loaded_tx: UnboundedSender<Loaded>,
}

impl Render for Workbench {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("workbench")
            .track_focus(&self.focus_handle)
            .key_context(if self.state.overlay_open {
                commands::OVERLAY_CONTEXT
            } else {
                commands::CONTEXT
            })
            // 十条命令各接一个 `on_action`；命令本身是框架无关的 `Command`
            .on_action(cx.listener(|this, _: &commands::FindFocus, _window, cx| {
                this.apply_action(Command::FindFocus, cx);
                cx.notify();
            }))
            /* … FindNext / FindPrev / CloseTab / NextTab / PrevTab /
               Refresh / CancelTask / CopyPath / PastePath 同形 … */
            .child(self.render_toolbar(cx))
            .child(self.render_body(cx))
            .child(self.render_statusbar())
    }
}
```

与旧方案的结构性差别：不再有「每帧重新执行一遍全部逻辑」的 `update`，也没有每 250 ms 一次的空闲轮询。视图只在 `cx.notify()` 声明失效后的下一帧重绘，后台消息由被 `await` 的 Stream 到达时唤醒主循环，因此空闲状态的渲染次数为 0（由 `app::tests::an_idle_shell_repaints_never` 断言）。`main` 侧改为 `Application::new().run(...)` 打开窗口，并用 `on_window_closed` 在 `windows().is_empty()` 时显式 `quit`——0.2.2 关闭最后一个窗口不保证进程退出。

该示例仅展示结构。实际异步 Runtime、消息通道和线程安全边界应遵循 JRX-TECH-007、009、013。

### 12.2 页面接口

```rust
// 页面不是对象而是枚举：当前页由 Presentation State 决定，渲染入口 `render_body`
// 是 `impl Workbench` 的方法而实现体在 `src/pages.rs`（同一类型的 impl 块允许
// 分布在多个模块），返回 gpui 元素而不是往借用式 `Ui` 上画。
pub trait DesktopPage {
    fn title(&self) -> &'static str;

    fn on_enter(
        &mut self,
        context: &DesktopPageContext,
    );

    fn render(
        &mut self,
        cx: &mut Context<Workbench>,
        context: &DesktopPageContext,
    ) -> AnyElement;

    fn on_leave(
        &mut self,
        context: &DesktopPageContext,
    );
}
```

页面不能持有 Infrastructure Repository。

### 12.3 ViewModel

```rust
pub struct TaskListViewModel {
    pub items: Vec<TaskListItem>,
    pub state: ViewState<()>,
    pub filter: TaskFilter,
    pub selected_task: Option<TaskId>,
}

pub struct TaskListItem {
    pub id: TaskId,
    pub name: String,
    pub status: TaskStatus,
    pub created_at: String,
    pub current_stage: Option<String>,
}
```

ViewModel 只服务于 UI 呈现，不取代 Application DTO 和 Domain Model。

---

## 13. 测试方案

### 13.1 测试分层

| 测试类型 | 测试目标 |
|---|---|
| Unit Test | View State、筛选、格式化、导航 |
| Component Test | 通用 UI 组件 |
| Presenter Test | ViewModel 转换 |
| Application Contract Test | Service 调用契约 |
| Integration Test | 页面与 Application Services 集成 |
| Async Test | 后台任务和消息通知 |
| E2E Test | 完整桌面工作流 |
| Regression Test | 已修复 UI 问题回归 |

### 13.2 核心测试矩阵

| 编号 | 测试场景 | 验收条件 |
|---|---|---|
| DT-001 | Desktop Bootstrap | 成功初始化共享 ApplicationContext |
| DT-002 | Bootstrap Failure | 初始化失败可清理资源 |
| DT-003 | Project Workflow | 创建、查询和修改成功 |
| DT-004 | Input Scan | 正确展示扫描结果 |
| DT-005 | Decompile Submission | 创建真实 Task |
| DT-006 | Task Progress | 展示真实执行事件 |
| DT-007 | Task Cancellation | 正确区分请求和完成 |
| DT-008 | Task Retry | 遵守 Application Retry Policy |
| DT-009 | Result Explorer | 正确展示分层结果 |
| DT-010 | Partial Result | 不丢失部分结果和警告 |
| DT-011 | Source Viewer | 正确读取源码 Artifact |
| DT-012 | Source Map Navigation | 正确定位源码位置 |
| DT-013 | Large Source | 不阻塞 UI |
| DT-014 | Artifact Export | 正确导出 Artifact |
| DT-015 | Corrupted Artifact | 正确展示损坏状态 |
| DT-016 | Diagnostic Navigation | 可定位到相关结果 |
| DT-017 | Configuration Validation | 正确展示配置错误 |
| DT-018 | UI Thread Safety | 耗时任务不阻塞 UI |
| DT-019 | Graceful Shutdown | 关闭时正确处理运行任务 |
| DT-020 | CLI/Desktop Consistency | 同一 Service 用例结果一致 |

### 13.3 关键质量门禁

必须通过：

- 不在 UI 线程执行 Engine。
- 不直接访问 SQLite。
- 不暴露 Artifact 内部路径。
- 不丢弃 Partial Result。
- 不伪造 Task Progress。
- 不把 Diagnostic 当作 Logging。
- 不在 UI 层重新实现业务规则。
- 不破坏 CLI 与 Desktop 的 Application Service 一致性。

---

## 14. 实施任务拆分

### P0：桌面主流程

| 任务 | 内容 | 交付物 |
|---|---|---|
| DT-WF110-001 | Desktop Bootstrap 集成 | Desktop Runtime |
| DT-WF110-002 | ApplicationContext 注入 | 统一上下文 |
| DT-WF110-003 | 主窗口与导航 | Application Shell |
| DT-WF110-004 | UI State 与消息机制 | 状态管理模块 |
| DT-WF110-005 | Project 页面 | Project UI |
| DT-WF110-006 | Input 页面 | Input UI |
| DT-WF110-007 | Decompile Workflow | 任务提交 UI |
| DT-WF110-008 | Task Center | Task UI |
| DT-WF110-009 | Result Explorer | Result UI |
| DT-WF110-010 | Source Viewer | 源码查看器 |
| DT-WF110-011 | Artifact Browser | Artifact UI |
| DT-WF110-012 | Diagnostic Viewer | 诊断 UI |
| DT-WF110-013 | Graceful Shutdown | 生命周期管理 |

### P1：完善体验

| 任务 | 内容 | 交付物 |
|---|---|---|
| DT-WF110-014 | Dashboard | 状态概览 |
| DT-WF110-015 | Configuration UI | 配置管理 |
| DT-WF110-016 | Source Map Navigation | 源码定位 |
| DT-WF110-017 | 大文件优化 | 受控读取与缓存 |
| DT-WF110-018 | Accessibility | 键盘与焦点支持 |
| DT-WF110-019 | UI E2E Tests | 自动化测试 |
| DT-WF110-020 | CLI/Desktop 一致性验证 | 契约测试报告 |

实施顺序应优先建立最小可用主流程，再完善高级展示能力。

---

## 15. 验收标准

### 15.1 功能验收

- [ ] Desktop 可以通过统一 Bootstrap 启动。
- [ ] Desktop 和 CLI 使用同一 ApplicationContext 组装机制。
- [ ] Project 管理可用。
- [ ] Input 扫描和查看可用。
- [ ] 可以提交反编译任务。
- [ ] 可以查看任务状态与进度。
- [ ] 可以请求取消任务。
- [ ] 可以浏览 Task/Class/Method 结果。
- [ ] 可以查看 Java 源码。
- [ ] 可以查看 Artifact。
- [ ] 可以查看 Diagnostic。
- [ ] 可以导出 Artifact。
- [ ] 可以查看 Partial/Unsupported/Failed 状态。
- [ ] 应用关闭时可以执行安全清理。

### 15.2 架构验收

- [ ] UI 不包含反编译算法。
- [ ] UI 不直接访问 SQLite。
- [ ] UI 不直接操作 Artifact 内部存储。
- [ ] 耗时任务不阻塞 UI 线程。
- [ ] Task Progress 来自真实事件。
- [ ] UI 状态不取代 Domain State。
- [ ] CLI/Desktop 共用 Application Services。
- [ ] 不引入云端和分布式执行依赖。

### 15.3 完成定义

WF-110 的完成必须同时满足：

1. Desktop 集成代码已实现。
2. P0 核心工作流可运行。
3. 关键集成测试通过。
4. UI 线程安全和生命周期测试通过。
5. CLI/Desktop 共享服务契约验证通过。
6. 形成可复现的构建和测试记录。

仅完成页面原型、静态布局或接口定义，不能认定 WF-110 已完成。

---

## 16. 工作包依赖与后续计划

```mermaid
flowchart TD
    A["WF-101 Bootstrap"] --> B["WF-110 Desktop"]
    C["WF-102 Application Services"] --> B
    D["WF-103 Input Management"] --> B
    E["WF-104 Pipeline Integration"] --> B
    F["WF-105 Task Management"] --> B
    G["WF-106 Result Management"] --> B
    H["WF-107 Artifact Integration"] --> B
    I["WF-108 Diagnostics Integration"] --> B
    J["WF-109 CLI Integration"] --> K["WF-112 Integration Testing"]
    B --> K
    L["WF-111 Agent Skill Integration"] --> K
```

下一工作包：

**JRX-M5-WF-111《Agent Skill Integration 实施方案》**

重点建立 `classveil-java-analysis` Agent Skill，通过本地 `classveil` CLI 提供可发现、可调用、可验证的 Java 逆向分析工作流。

必须坚持：

- Skill 是工作流和工具使用指导，不是新的业务引擎。
- CLI 是 Skill 的执行入口。
- JSON 输出优先。
- 不依赖特定 Agent 平台。
- 不引入 MCP Server。
- 不允许 Agent 绕过 Application Services 直接访问数据库或 Artifact Storage。

---

## 17. 当前工作包状态

| 工作包 | 状态 |
|---|---|
| WF-101 Application Bootstrap | 实施方案已生成 |
| WF-102 Application Services Integration | 实施方案已生成 |
| WF-103 Input Management | 实施方案已生成 |
| WF-104 Pipeline Integration | 实施方案已生成 |
| WF-105 Task Management Integration | 实施方案已生成 |
| WF-106 Result Management | 实施方案已生成 |
| WF-107 Artifact Integration | 实施方案已生成 |
| WF-108 Diagnostics Integration | 实施方案已生成 |
| WF-109 CLI Integration | 实施方案已生成 |
| WF-110 Desktop Integration | 实施方案已生成 |
| WF-111 Agent Skill Integration | 待生成 |
| WF-112 Application Integration Testing | 待生成 |

**M5 方案进度：10/12。**

注意：上述状态表示实施方案已经形成，不代表对应代码、测试或验收已经完成。