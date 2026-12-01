# JRX-M5-WF-101：Application Bootstrap 实施方案

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：本方案的持久化部分已改判：`build()` 不再创建数据
> 目录、不再打开 SQLite、不再初始化磁盘 Artifact Storage、日志仅控制台；`BootstrapError` 的
> `Database`/`ArtifactStorage`/`Recovery` 三变体已撤销，`ApplicationContext` 不再持有 database /
> artifacts 字段。其余装配顺序（config → logging → runtime → services）与错误契约仍有效。

- **项目**：Classveil
- **阶段**：M5 — Application Ready
- **工作包**：WF-101
- **名称**：Application Bootstrap
- **版本**：1.0
- **状态**：Implementation Specification
- **前置规划**：JRX-M5-PLAN-001
- **依据规范**：JRX-TECH-001、002、003、006、007、009、010、011、012、013、014、016、019

---

## 1. 实施目标

建立统一的 Application Bootstrap，使 Classveil 的 Desktop 和 CLI 使用相同的应用初始化、依赖装配及生命周期管理机制。

完成后必须实现：

1. 统一应用上下文。
2. 统一配置加载。
3. 统一工作目录管理。
4. 统一日志初始化。
5. 统一 SQLite 初始化。
6. 统一 Artifact Storage 初始化。
7. 统一 Task Runtime 初始化。
8. 统一 Pipeline Runtime 初始化。
9. 统一 Application Services 装配。
10. 统一启动错误处理。
11. 统一应用关闭和资源释放。

### 1.1 核心原则

- 一个 Application Bootstrap。
- 多个 Presentation Entry。
- Desktop 与 CLI 共用 Application Context。
- 依赖显式装配，不使用隐式全局 Service Locator。
- 初始化失败不得进入 Ready 状态。
- 资源释放必须遵循依赖逆序。
- Bootstrap 不承载反编译业务逻辑。

---

## 2. 总体设计

```mermaid
flowchart TD
    A["Desktop Entry / CLI Entry"] --> B["Bootstrap Options"]
    B --> C["Application Bootstrap"]
    C --> D["Load Configuration"]
    D --> E["Resolve Application Paths"]
    E --> F["Initialize Logging"]
    F --> G["Initialize Database"]
    G --> H["Initialize Artifact Storage"]
    H --> I["Initialize Task Runtime"]
    I --> J["Initialize Pipeline Runtime"]
    J --> K["Build Application Services"]
    K --> L["Application Context"]
    L --> M["Application Ready"]
```

Application Context 是应用层依赖装配的最终结果。

```text
ApplicationContext
├── ApplicationConfig
├── ApplicationPaths
├── Database
├── ArtifactStorage
├── TaskRuntime
├── PipelineRuntime
├── ApplicationServices
└── ShutdownController
```

Desktop 和 CLI 不应分别创建自己的数据库、Artifact Storage 或 Engine 实例。

---

## 3. Crate 与模块组织

建议在既有 Workspace 中建立或完善以下模块。具体 Crate 名称以 JRX-TECH-002、003 的实际仓库结构为准，不能因为本工作包而重复创建职责相同的 Crate。

```text
crates/
├── classveil-application/
│   ├── src/
│   │   ├── lib.rs
│   │   ├── bootstrap/
│   │   │   ├── mod.rs
│   │   │   ├── builder.rs
│   │   │   ├── options.rs
│   │   │   ├── context.rs
│   │   │   ├── lifecycle.rs
│   │   │   └── error.rs
│   │   ├── config/
│   │   ├── services/
│   │   └── runtime/
│   │
│   └── tests/
│       ├── bootstrap_tests.rs
│       ├── lifecycle_tests.rs
│       └── shutdown_tests.rs
│
├── classveil-infrastructure/
│   └── src/
│       ├── database/
│       ├── artifact/
│       ├── logging/
│       └── platform/
│
├── classveil-desktop/
│   └── src/main.rs
│
└── classveil-cli/
    └── src/main.rs
```

### 3.1 模块职责

| 模块 | 职责 |
|---|---|
| bootstrap | 应用装配入口 |
| options | Bootstrap 输入参数 |
| builder | 依赖初始化与装配 |
| context | 应用依赖上下文 |
| lifecycle | 生命周期控制 |
| error | Bootstrap 错误模型 |
| config | 配置加载和验证 |
| services | Application Services |
| runtime | Task 与 Pipeline Runtime 装配 |

Infrastructure 实现具体数据库、文件系统和日志适配器。

Application 通过既有 Port 接口使用 Infrastructure，不直接依赖其内部实现细节。

---

## 4. Bootstrap Options

### 4.1 设计目标

BootstrapOptions 表达应用启动所需的外部输入，不直接包含已经创建的基础设施对象。

### 4.2 数据模型

```rust
pub struct BootstrapOptions {
    pub mode: ApplicationMode,
    pub config_path: Option<PathBuf>,
    pub workspace_path: Option<PathBuf>,
    pub data_path: Option<PathBuf>,
    pub log_level: Option<LogLevel>,
    pub database_path: Option<PathBuf>,
    pub artifact_path: Option<PathBuf>,
    pub enable_recovery: bool,
}

pub enum ApplicationMode {
    Desktop,
    Cli,
    Test,
}
```

### 4.3 参数优先级

配置值采用以下优先级：

```text
Explicit CLI / Desktop Options
        >
Environment Overrides
        >
Configuration File
        >
Built-in Defaults
```

禁止将敏感信息写入普通日志。

### 4.4 BootstrapOptions 约束

- 所有路径必须经过标准化。
- 不允许路径越界。
- 测试模式必须支持临时目录。
- CLI 可以覆盖输出和数据目录。
- Desktop 可以使用默认用户数据目录。
- 不允许依赖当前工作目录作为唯一数据目录依据。

---

## 5. Application Configuration

### 5.1 配置结构

```rust
pub struct ApplicationConfig {
    pub application: ApplicationSettings,
    pub storage: StorageSettings,
    pub database: DatabaseSettings,
    pub runtime: RuntimeSettings,
    pub logging: LoggingSettings,
    pub decompiler: DecompilerSettings,
}
```

### 5.2 ApplicationSettings

```rust
pub struct ApplicationSettings {
    pub name: String,
    pub version: String,
    pub data_directory: PathBuf,
    pub workspace_directory: PathBuf,
}
```

### 5.3 StorageSettings

```rust
pub struct StorageSettings {
    pub artifact_directory: PathBuf,
    pub temporary_directory: PathBuf,
    pub maximum_artifact_size: u64,
}
```

### 5.4 DatabaseSettings

```rust
pub struct DatabaseSettings {
    pub database_path: PathBuf,
    pub busy_timeout_ms: u64,
}
```

### 5.5 RuntimeSettings

```rust
pub struct RuntimeSettings {
    pub max_concurrent_tasks: usize,
    pub task_queue_capacity: usize,
    pub shutdown_timeout_ms: u64,
}
```

### 5.6 DecompilerSettings

```rust
pub struct DecompilerSettings {
    pub default_target_java_version: Option<u16>,
    pub maximum_class_size: u64,
    pub maximum_archive_entries: usize,
}
```

配置验证必须在基础设施初始化之前完成。

无效配置应产生结构化错误，不得在运行过程中静默替换为默认值。

---

## 6. Application Paths

### 6.1 路径模型

```rust
pub struct ApplicationPaths {
    pub root: PathBuf,
    pub config: PathBuf,
    pub data: PathBuf,
    pub database: PathBuf,
    pub artifacts: PathBuf,
    pub cache: PathBuf,
    pub logs: PathBuf,
    pub temporary: PathBuf,
}
```

### 6.2 推荐目录

```text
Classveil/
├── config/
│   └── application.toml
├── data/
│   └── classveil.sqlite
├── artifacts/
│   ├── projects/
│   └── tasks/
├── cache/
├── logs/
└── tmp/
```

实际默认根目录由 Platform Adapter 根据操作系统用户数据目录确定。

### 6.3 路径安全

必须满足：

- 数据目录与安装目录分离。
- Artifact 目录与临时目录分离。
- 用户输入路径不得直接成为内部存储路径。
- 路径创建失败必须中止启动。
- 不允许静默覆盖用户已有文件。
- 符号链接和路径规范化必须考虑跨平台差异。

---

## 7. Application Bootstrap Builder

### 7.1 核心接口

```rust
pub struct ApplicationBootstrap;

impl ApplicationBootstrap {
    pub fn build(
        options: BootstrapOptions,
    ) -> Result<ApplicationContext, BootstrapError> {
        // 1. Load and validate configuration
        // 2. Resolve application paths
        // 3. Initialize logging
        // 4. Initialize database
        // 5. Initialize artifact storage
        // 6. Initialize runtimes
        // 7. Assemble application services
        // 8. Construct application context

        todo!()
    }
}
```

实际工程可使用异步 Bootstrap，以适配运行时初始化和异步存储操作；同步与异步入口必须共享相同的初始化规则。

### 7.2 装配过程

```mermaid
flowchart TD
    A["BootstrapOptions"] --> B["Config Loader"]
    B --> C["Config Validator"]
    C --> D["Path Resolver"]
    D --> E["Logging Adapter"]
    E --> F["Database Adapter"]
    F --> G["Artifact Adapter"]
    G --> H["Task Runtime"]
    H --> I["Pipeline Runtime"]
    I --> J["Application Services"]
    J --> K["ApplicationContext"]
```

### 7.3 失败处理

任何初始化步骤失败：

1. 记录当前失败阶段。
2. 保留原始错误来源。
3. 释放已经初始化的资源。
4. 清理可安全删除的临时资源。
5. 返回 BootstrapError。
6. 不产生 Application Ready 状态。

不得通过 `unwrap()` 或 `expect()` 将正常运行期间可能发生的外部错误转化为进程 Panic。

---

## 8. Application Context

### 8.1 设计目标

ApplicationContext 是已完成初始化的应用依赖集合。

### 8.2 数据模型

```rust
pub struct ApplicationContext {
    pub config: Arc<ApplicationConfig>,
    pub paths: Arc<ApplicationPaths>,
    pub services: Arc<ApplicationServices>,
    pub lifecycle: Arc<ApplicationLifecycle>,
}
```

Infrastructure 资源通过 ApplicationServices 所依赖的 Port 实现持有，或者由专门的运行时所有者管理。

### 8.3 Application Services

```rust
pub struct ApplicationServices {
    pub project: Arc<dyn ProjectService>,
    pub input: Arc<dyn InputService>,
    pub decompile: Arc<dyn DecompileService>,
    pub task: Arc<dyn TaskService>,
    pub result: Arc<dyn ResultService>,
    pub artifact: Arc<dyn ArtifactService>,
    pub diagnostics: Arc<dyn DiagnosticsService>,
    pub configuration: Arc<dyn ConfigurationService>,
}
```

所有 Service 必须在 Bootstrap 阶段完成装配。

不允许 Service 在第一次调用时自行创建数据库连接、Runtime 或 Storage。

---

## 9. Application Lifecycle

### 9.1 生命周期状态

```rust
pub enum ApplicationState {
    Initializing,
    Ready,
    ShuttingDown,
    Stopped,
    Failed,
}
```

### 9.2 状态转换

```mermaid
stateDiagram-v2
    [*] --> Initializing
    Initializing --> Ready
    Initializing --> Failed
    Ready --> ShuttingDown
    ShuttingDown --> Stopped
    ShuttingDown --> Failed
    Failed --> [*]
    Stopped --> [*]
```

### 9.3 生命周期约束

- 只有全部必需组件初始化成功才允许 Ready。
- ShuttingDown 状态禁止提交新任务。
- 已提交任务必须收到取消或停止信号。
- 资源释放必须等待有界时间。
- 超时后必须记录未完成的清理工作。
- Stopped 状态不得再次执行服务调用。

---

## 10. 优雅关闭机制

### 10.1 关闭顺序

```mermaid
flowchart TD
    A["Shutdown Requested"] --> B["Reject New Tasks"]
    B --> C["Stop Task Submission"]
    C --> D["Cancel or Drain Running Tasks"]
    D --> E["Flush Result Metadata"]
    E --> F["Flush Artifact Operations"]
    F --> G["Close Database"]
    G --> H["Flush Logging"]
    H --> I["Release Platform Resources"]
    I --> J["Stopped"]
```

### 10.2 关闭策略

提供两种关闭策略：

| 策略 | 行为 |
|---|---|
| Graceful | 等待运行任务在规定时间内完成 |
| Immediate | 发出取消信号并尽快释放资源 |

默认采用 Graceful。

超时后进入受控的强制关闭流程，但不得宣称尚未完成的任务成功。

### 10.3 崩溃恢复

进程异常退出后：

- 上次处于 Running 的任务不得恢复为 Completed。
- 未完成 Artifact 应通过 Manifest 和 Hash 检查识别。
- 临时文件应在启动恢复阶段清理。
- 数据库事务由 SQLite 恢复机制处理。
- 无法确定状态的任务标记为 Interrupted 或 RecoveryRequired。

---

## 11. Desktop 与 CLI 接入

### 11.1 Desktop

```rust
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = BootstrapOptions::for_desktop();

    let context = ApplicationBootstrap::build(options)?;

    run_desktop(context)?;

    Ok(())
}
```

Desktop 负责：

- 创建 BootstrapOptions。
- 调用 Bootstrap。
- 启动 gpui `Application`。
- 处理退出事件。
- 触发优雅关闭。

### 11.2 CLI

```rust
fn main() -> ExitCode {
    let options = BootstrapOptions::for_cli();

    let context = match ApplicationBootstrap::build(options) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };

    execute_cli(context)
}
```

CLI 负责：

- 解析命令参数。
- 构造 BootstrapOptions。
- 调用 Bootstrap。
- 调用 Application Services。
- 将结果转换为文本或 JSON。
- 返回明确退出码。

### 11.3 共用约束

Desktop 与 CLI 不允许各自实现：

- 数据库初始化。
- Artifact 初始化。
- Pipeline 装配。
- Task Runtime 装配。
- Application Services 创建。

---

## 12. 错误模型

### 12.1 BootstrapError

```rust
pub enum BootstrapError {
    Configuration(ConfigError),
    PathResolution(PathError),
    Logging(LoggingError),
    Database(DatabaseError),
    ArtifactStorage(ArtifactStorageError),
    Runtime(RuntimeError),
    ServiceAssembly(ServiceAssemblyError),
}
```

### 12.2 错误要求

- 错误必须有稳定分类。
- 必须保留底层错误。
- 必须包含初始化阶段。
- 日志不得暴露敏感路径之外的敏感配置内容。
- 面向用户的错误信息必须可理解。
- CLI 可以将错误转换为机器可读 JSON。

---

## 13. 测试方案

### 13.1 Unit Tests

- 配置默认值。
- 配置覆盖优先级。
- 配置验证。
- 路径解析。
- 状态转换。
- 错误映射。

### 13.2 Integration Tests

- 正常启动。
- 数据库初始化失败。
- Artifact Storage 初始化失败。
- 日志初始化失败。
- Runtime 初始化失败。
- Application Services 装配失败。
- 优雅关闭。
- 重启恢复。

### 13.3 Failure Injection

为每个初始化阶段提供可替换依赖，模拟失败。

重点验证：

1. 前序组件已成功初始化。
2. 后续组件初始化失败。
3. 前序资源正确释放。
4. 临时资源没有残留。
5. 应用没有进入 Ready 状态。

### 13.4 测试矩阵

| 测试编号 | 场景 | 验收标准 |
|---|---|---|
| BOOT-001 | 默认配置启动 | 成功 |
| BOOT-002 | 指定配置文件 | 正确加载 |
| BOOT-003 | 非法配置 | 拒绝启动 |
| BOOT-004 | 路径不可写 | 明确失败 |
| BOOT-005 | 数据库初始化失败 | 回滚 |
| BOOT-006 | Artifact 初始化失败 | 回滚 |
| BOOT-007 | Runtime 初始化失败 | 回滚 |
| BOOT-008 | Desktop Bootstrap | 共用 Context |
| BOOT-009 | CLI Bootstrap | 共用 Context |
| BOOT-010 | 正常关闭 | 资源释放 |
| BOOT-011 | 关闭超时 | 有界关闭 |
| BOOT-012 | 异常退出恢复 | 状态正确 |
| BOOT-013 | 重复启动 | 数据安全 |
| BOOT-014 | 测试临时目录 | 无环境污染 |

---

## 14. 性能与可靠性要求

- Bootstrap 不得执行任何 Class 反编译工作。
- SQLite 初始化不得扫描整个 Artifact 目录。
- Artifact Storage 初始化不得读取所有 Artifact 内容。
- 日志初始化不得阻塞 UI 主线程。
- 启动失败必须及时返回。
- 关闭等待必须有明确超时。
- 初始化过程应输出可观测阶段信息。

具体启动时间预算在 M5 集成测试阶段根据目标设备建立基准，不在缺少测量数据时虚构固定性能指标。

---

## 15. 实施任务清单

| 任务编号 | 任务 | 优先级 |
|---|---|---|
| BOOT-T001 | 核对 Workspace 和 Crate 结构 | P0 |
| BOOT-T002 | 建立 BootstrapOptions | P0 |
| BOOT-T003 | 建立 ApplicationConfig | P0 |
| BOOT-T004 | 实现 Config Loader | P0 |
| BOOT-T005 | 实现 ApplicationPaths | P0 |
| BOOT-T006 | 实现 Logging 初始化 | P0 |
| BOOT-T007 | 实现 Database 初始化 | P0 |
| BOOT-T008 | 实现 Artifact Storage 初始化 | P0 |
| BOOT-T009 | 实现 Runtime 装配 | P0 |
| BOOT-T010 | 实现 Application Services 装配 | P0 |
| BOOT-T011 | 实现 ApplicationContext | P0 |
| BOOT-T012 | 实现 Lifecycle | P0 |
| BOOT-T013 | 实现 Graceful Shutdown | P0 |
| BOOT-T014 | 接入 Desktop | P1 |
| BOOT-T015 | 接入 CLI | P1 |
| BOOT-T016 | 完成 Failure Injection Tests | P0 |

---

## 16. WF-101 完成标准

必须同时满足：

- [ ] BootstrapOptions 完成。
- [ ] ApplicationConfig 完成。
- [ ] ApplicationPaths 完成。
- [ ] Logging 初始化完成。
- [ ] SQLite 初始化完成。
- [ ] Artifact Storage 初始化完成。
- [ ] Task Runtime 初始化完成。
- [ ] Pipeline Runtime 初始化完成。
- [ ] Application Services 装配完成。
- [ ] ApplicationContext 完成。
- [ ] 生命周期管理完成。
- [ ] 优雅关闭完成。
- [ ] Desktop 接入完成。
- [ ] CLI 接入完成。
- [ ] 失败注入测试通过。
- [ ] 启动和关闭集成测试通过。

**只有代码实现和测试证据全部具备，才能将 WF-101 标记为 Accepted。**

---

## 17. 后续工作

WF-101 完成后进入：

**JRX-M5-WF-102《Application Services Integration 实施方案》**

该工作包将建立 Project、Input、Decompile、Task、Result、Artifact、Diagnostics、Configuration 八类应用服务的完整接口、依赖 Port、请求与响应模型及错误边界。