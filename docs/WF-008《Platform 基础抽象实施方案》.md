# WF-008《Platform 基础抽象实施方案》

| 属性 | 内容 |
|---|---|
| 产品 | Classveil |
| 工作包 | WF-008 |
| 所属阶段 | M0 — Engineering Foundation |
| 文档编号 | JRX-M0-WF-008 |
| 优先级 | P0 |
| 前置依赖 | WF-001、WF-002、WF-003、WF-005、WF-006、WF-007 |
| 目标平台 | Windows / macOS / Linux |
| 技术语言 | Rust |
| 交付目标 | 建立统一的平台能力抽象和跨平台适配基础 |
| 状态 | Ready |

---

## 1. 实施目标

建立 Classveil 的 Platform 基础抽象层，统一处理不同操作系统之间的技术差异。

具体目标：

1. 建立平台能力抽象边界。
2. 统一应用数据目录、配置目录和缓存目录访问。
3. 统一文件系统基础操作。
4. 统一路径处理和路径规范化策略。
5. 提供平台信息识别能力。
6. 提供文件系统能力检测。
7. 处理 Windows、macOS 和 Linux 的平台差异。
8. 为 SQLite、Artifact Storage 和 Logging 提供平台基础能力。
9. 为 Desktop 和 CLI 提供一致的平台访问接口。
10. 建立跨平台测试基础。

本工作包不实现完整操作系统服务框架，不引入不必要的系统调用封装。

## 2. 架构定位

### 2.1 Platform 的职责

Platform 是操作系统差异隔离层。

它负责：

- 操作系统识别。
- 应用目录解析。
- 路径与文件系统基础能力。
- 平台特性检测。
- 平台相关资源访问。
- 平台错误转换。

它不负责：

- Java Class 解析。
- JVM 语义分析。
- 反编译算法。
- 领域业务规则。
- 任务编排。
- 用户界面业务逻辑。
- Artifact 业务生命周期。

### 2.2 六层架构关系

```mermaid
flowchart TD
    P[Presentation]
    A[Application]
    D[Domain]
    E[Engine]
    I[Infrastructure]
    S[Platform]

    P --> A
    A --> D
    A --> E
    A --> I
    I --> S
```

Platform 处于基础设施底层，为 Infrastructure 提供操作系统能力。

需要特别区分：

- Infrastructure 表达业务应用所需的技术能力。
- Platform 表达操作系统提供的基础能力。

例如：

```text
Application
    |
    v
Artifact Storage Port
    |
    v
Artifact Storage Adapter
    |
    v
Platform File System
    |
    v
Operating System
```

Artifact Storage 属于 Infrastructure，文件系统访问属于 Platform。

### 2.3 设计原则

| 原则 | 要求 |
|---|---|
| Minimal Abstraction | 只抽象实际存在的平台差异 |
| Cross-platform | 三大桌面平台保持一致行为 |
| No Business Logic | 不承载业务规则 |
| Explicit Capability | 平台能力显式表达 |
| Testable | 平台访问可以测试 |
| Safe | 文件访问和路径处理安全 |
| Replaceable | 平台适配实现可替换 |
| Dependency Controlled | 上层不直接依赖平台细节 |

## 3. Platform 能力域

建议将 Platform 基础能力划分为以下领域。

| 能力域 | 说明 | M0 |
|---|---|---|
| Platform Identity | 操作系统与架构识别 | 必须 |
| Application Directories | 应用目录解析 | 必须 |
| File System | 基础文件系统操作 | 必须 |
| Path Handling | 路径处理 | 必须 |
| Environment Access | 环境信息访问 | 基础 |
| Storage Capability | 存储能力检测 | 基础 |
| Process Information | 进程基础信息 | 可选 |
| Native Integration | 原生系统集成 | 暂缓 |
| File Association | 文件关联 | 暂缓 |
| Shell Integration | 系统 Shell 集成 | 暂缓 |
| Notification | 系统通知 | 暂缓 |
| Clipboard | 剪贴板 | 暂缓 |

M0 只实现当前工程确实需要的能力。

## 4. Platform Identity

### 4.1 目标

统一识别运行环境：

- Operating System。
- CPU Architecture。
- Target Environment。
- Platform Version（按需）。
- Runtime Capability。

### 4.2 数据模型

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperatingSystem {
    Windows,
    MacOS,
    Linux,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Architecture {
    X86_64,
    Aarch64,
    X86,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformInfo {
    pub operating_system: OperatingSystem,
    pub architecture: Architecture,
}
```

### 4.3 实现建议

可以使用 Rust 编译目标常量：

```rust
pub fn current_platform() -> PlatformInfo {
    let operating_system = if cfg!(target_os = "windows") {
        OperatingSystem::Windows
    } else if cfg!(target_os = "macos") {
        OperatingSystem::MacOS
    } else if cfg!(target_os = "linux") {
        OperatingSystem::Linux
    } else {
        OperatingSystem::Other
    };

    let architecture = if cfg!(target_arch = "x86_64") {
        Architecture::X86_64
    } else if cfg!(target_arch = "aarch64") {
        Architecture::Aarch64
    } else if cfg!(target_arch = "x86") {
        Architecture::X86
    } else {
        Architecture::Other
    };

    PlatformInfo {
        operating_system,
        architecture,
    }
}
```

注意：`cfg!` 只适合编译目标判断，不能代替运行时系统能力检测。

## 5. Application Directories

### 5.1 目录分类

Classveil 至少需要区分：

| 目录 | 用途 |
|---|---|
| Data Directory | 应用持久化数据 |
| Config Directory | 应用配置 |
| Cache Directory | 可重建缓存 |
| Log Directory | 日志 |
| State Directory | 可恢复运行状态 |
| Temp Directory | 临时文件 |

建议的目录逻辑关系：

```text
Classveil/
├── data/
├── config/
├── cache/
├── logs/
├── state/
└── temp/
```

实际部署时使用平台标准目录布局，不要求所有平台使用完全相同的物理路径。

### 5.2 平台目录规范

| 平台 | Data | Config | Cache |
|---|---|---|---|
| Windows | Local AppData | AppData | Local AppData |
| macOS | Application Support | Application Support | Caches |
| Linux | XDG Data Home | XDG Config Home | XDG Cache Home |

Linux 目录应遵循 XDG Base Directory 规范。

Windows 应根据应用数据类型区分 Roaming 与 Local 数据。

macOS 应使用标准用户 Library 目录。

### 5.3 接口

```rust
use std::path::PathBuf;

pub trait ApplicationDirectories {
    fn data_dir(&self) -> Result<PathBuf, PlatformError>;

    fn config_dir(&self) -> Result<PathBuf, PlatformError>;

    fn cache_dir(&self) -> Result<PathBuf, PlatformError>;

    fn log_dir(&self) -> Result<PathBuf, PlatformError>;

    fn state_dir(&self) -> Result<PathBuf, PlatformError>;

    fn temp_dir(&self) -> Result<PathBuf, PlatformError>;
}
```

建议通过专门的 Adapter 实现平台目录解析。

### 5.4 目录创建策略

目录解析和目录创建必须分离。

```rust
pub fn ensure_directory(
    path: &std::path::Path,
) -> Result<(), PlatformError> {
    std::fs::create_dir_all(path)
        .map_err(PlatformError::DirectoryCreationFailed)?;

    Ok(())
}
```

目录创建时应：

- 只创建应用拥有的目录。
- 不覆盖已有文件。
- 明确处理权限不足。
- 不递归修改用户已有目录权限。
- 不默认删除目录中的其他内容。

## 6. File System Abstraction

### 6.1 设计原则

Platform 提供通用文件系统能力，不负责 Artifact 的业务语义。

基础能力包括：

- 文件存在性检测。
- 文件元数据读取。
- 目录创建。
- 文件读取。
- 文件写入。
- 文件删除。
- 文件复制。
- 目录遍历。
- 文件系统空间检测（按需）。

### 6.2 最小接口

```rust
use std::path::Path;
use std::fs::Metadata;

pub trait FileSystem {
    fn exists(&self, path: &Path) -> bool;

    fn metadata(
        &self,
        path: &Path,
    ) -> Result<Metadata, PlatformError>;

    fn create_dir_all(
        &self,
        path: &Path,
    ) -> Result<(), PlatformError>;

    fn remove_file(
        &self,
        path: &Path,
    ) -> Result<(), PlatformError>;
}
```

不要为了统一接口而将所有 `std::fs` API 全部包装一遍。

需要文件读取和写入时，应优先评估使用标准库 API 是否已经满足需求。

### 6.3 大文件处理

Classveil 可能处理大型 JAR 和 Class 文件。

因此：

- 不应默认将整个文件读入内存。
- 优先支持流式读取。
- 读取过程中支持取消检查。
- 资源限制由 Engine 和 Application 策略控制。
- Platform 不决定 Java 文件的业务大小限制。

## 7. Path Handling

### 7.1 基本原则

跨平台路径处理不能依赖字符串拼接。

禁止：

```rust
let path = format!("{}/logs/classveil.log", home);
```

推荐：

```rust
let path = home
    .join("logs")
    .join("classveil.log");
```

### 7.2 路径分类

| 类型 | 说明 |
|---|---|
| Absolute Path | 绝对路径 |
| Relative Path | 相对路径 |
| Canonical Path | 规范化路径 |
| Display Path | 用于展示的路径 |
| Storage Path | 持久化存储路径 |

这些路径具有不同语义，不应混用。

### 7.3 路径安全

需要特别关注：

- `..` 路径穿越。
- 符号链接。
- Windows 盘符与 UNC 路径。
- 大小写敏感性。
- 非 UTF-8 路径。
- 网络文件系统。
- 文件名保留字符。

Rust 的 `Path` 和 `PathBuf` 应作为内部路径表示。

不能假设所有操作系统路径都可以无损转换为 UTF-8 字符串。

### 7.4 路径展示

内部路径和用户展示路径应分离。

```rust
pub struct DisplayPath {
    pub value: String,
}
```

`DisplayPath` 仅用于展示，不应替代文件系统操作所需的 `PathBuf`。

### 7.5 安全写入

对于需要避免部分写入的关键文件，建议：

1. 在目标目录创建临时文件。
2. 写入完整内容。
3. 执行必要的同步操作。
4. 完成关闭。
5. 在适当的平台语义下执行原子替换。
6. 失败时清理临时文件。

原子替换的具体保证依赖文件系统和操作系统，不能笼统宣称所有平台、所有文件系统都具有完全相同的原子性。

## 8. Storage Capability

### 8.1 设计目标

提供基础存储能力检测，为 SQLite、Artifact Storage 和日志系统提供支持。

检测项目：

- 目录是否存在。
- 是否可以读取。
- 是否可以写入。
- 是否具有足够可用空间（按需）。
- 文件系统是否支持所需操作。

### 8.2 数据模型

```rust
#[derive(Debug, Clone)]
pub struct StorageCapabilities {
    pub readable: bool,
    pub writable: bool,
    pub available_bytes: Option<u64>,
}
```

### 8.3 责任边界

Platform 只提供检测能力。

以下策略由上层决定：

- SQLite 是否可以初始化。
- Artifact 是否可以写入。
- 是否提示用户更换目录。
- 是否限制大型分析任务。
- 是否允许继续执行。

## 9. Environment Access

### 9.1 目标

控制对操作系统环境变量的访问。

### 9.2 原则

- 不在 Domain 和 Engine 中直接读取环境变量。
- 配置加载由 Application 或 Platform Adapter 负责。
- 不将所有环境变量导出到日志。
- 环境变量读取失败应有明确处理方式。

### 9.3 接口

```rust
pub trait Environment {
    fn get(&self, key: &str) -> Option<String>;
}
```

只允许读取应用明确需要的环境变量。

例如 Linux XDG 目录配置和受支持的运行时配置。

## 10. Platform Error

### 10.1 错误类型

```rust
#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("Application directory unavailable")]
    DirectoryUnavailable,

    #[error("Directory creation failed")]
    DirectoryCreationFailed(#[source] std::io::Error),

    #[error("File metadata operation failed")]
    MetadataFailed(#[source] std::io::Error),

    #[error("File system operation failed")]
    FileSystemFailed(#[source] std::io::Error),

    #[error("Unsupported platform capability: {0}")]
    UnsupportedCapability(String),
}
```

正式实现应根据操作场景细化错误语义，同时遵循 WF-005 的错误编码与上下文规范。

禁止：

- 仅返回错误字符串。
- 丢失原始 IO 错误。
- 把权限不足和文件不存在混为一类。
- 把用户取消误报为平台错误。

## 11. Rust Crate 与模块结构

### 11.1 建议模块结构

```text
platform/
└── src/
    ├── lib.rs
    ├── error.rs
    ├── identity/
    │   ├── mod.rs
    │   └── info.rs
    ├── directories/
    │   ├── mod.rs
    │   ├── resolver.rs
    │   └── paths.rs
    ├── filesystem/
    │   ├── mod.rs
    │   └── operations.rs
    ├── environment/
    │   └── mod.rs
    └── capability/
        └── mod.rs
```

以上是模块组织建议，不意味着需要为每个目录建立独立 Crate。

### 11.2 依赖建议

| 依赖 | 用途 | 必要性 |
|---|---|---|
| std::fs | 文件系统 | 必须 |
| std::path | 路径处理 | 必须 |
| std::env | 环境访问 | 必须 |
| directories | 平台应用目录 | 推荐 |
| sysinfo | 系统信息 | 暂缓 |
| fs2 | 文件系统辅助操作 | 按需 |

优先使用标准库，只有标准库无法合理满足需求时才增加依赖。

具体应用目录库应在 WF-004 的依赖审查中确认。

## 12. Infrastructure 集成

Platform 不应直接实现 Artifact Storage 或 SQLite Repository。

正确依赖关系：

```mermaid
flowchart TD
    APP[Application]
    PORT[Storage Port]
    ADAPTER[Infrastructure Adapter]
    FS[Platform File System]
    OS[Operating System]

    APP --> PORT
    ADAPTER --> PORT
    ADAPTER --> FS
    FS --> OS
```

例如：

| Infrastructure 能力 | Platform 依赖 |
|---|---|
| SQLite Persistence | 目录解析、文件系统 |
| Artifact Storage | 文件读写、路径处理 |
| Logging | 日志目录、文件系统 |
| Cache | 缓存目录、文件系统 |
| Configuration | 配置目录、环境访问 |

Infrastructure 负责技术适配和业务持久化语义。

## 13. 跨平台差异处理

### 13.1 Windows

需要处理：

- 盘符路径。
- UNC 路径。
- 路径大小写语义。
- 文件占用。
- 文件权限。
- 文件替换语义。
- 应用数据目录。

### 13.2 macOS

需要处理：

- Application Support。
- Caches。
- 用户 Library。
- 文件系统大小写语义。
- 应用沙箱环境（如果未来启用）。
- Intel 与 Apple Silicon 架构差异。

### 13.3 Linux

需要处理：

- XDG Base Directory。
- 不同发行版的文件系统差异。
- POSIX 权限。
- 符号链接。
- 非 UTF-8 文件名。
- 不同文件系统的能力差异。

### 13.4 差异隔离策略

优先采用：

1. Rust 标准库跨平台实现。
2. 跨平台第三方库。
3. 少量 `cfg(target_os = "...")`。
4. 必要时引入独立平台适配实现。

禁止将大量平台判断散落在 Application 和 Engine 中。

## 14. 测试策略

### 14.1 单元测试

- [ ] Platform Identity 识别正确。
- [ ] 目录分类正确。
- [ ] 路径组合正确。
- [ ] 路径展示转换正确。
- [ ] 文件系统错误保留。
- [ ] 环境变量访问符合预期。
- [ ] 存储能力检测结果正确。

### 14.2 跨平台集成测试

在 Windows、macOS、Linux 原生 Runner 上验证：

- [ ] 应用目录解析。
- [ ] 目录创建。
- [ ] 文件读取和写入。
- [ ] 文件删除。
- [ ] Unicode 文件名。
- [ ] 空间与权限异常。
- [ ] 路径分隔符差异。
- [ ] 文件占用及替换行为。

### 14.3 安全测试

- [ ] 路径穿越输入。
- [ ] 符号链接场景。
- [ ] 非 UTF-8 路径。
- [ ] 大文件流式访问。
- [ ] 权限不足。
- [ ] 不会删除用户非应用数据。

## 15. 实施顺序

| 顺序 | 任务 | 交付结果 |
|---|---|---|
| 1 | 确认 Platform Crate 边界 | Crate 结构 |
| 2 | 实现 Platform Identity | 平台识别 |
| 3 | 实现 Application Directories | 应用目录 |
| 4 | 实现 Path Handling | 路径能力 |
| 5 | 实现 File System | 文件系统基础操作 |
| 6 | 实现 Environment Access | 环境访问 |
| 7 | 实现 Storage Capability | 存储检测 |
| 8 | 接入 Infrastructure | Adapter 集成 |
| 9 | 完成跨平台测试 | 测试报告 |
| 10 | 接入 CI | 持续验证 |

## 16. 验收标准

### 16.1 架构验收

- [ ] Platform 不包含业务规则。
- [ ] Domain 不依赖 Platform。
- [ ] Engine 不依赖具体操作系统 API。
- [ ] Infrastructure 通过 Platform 使用操作系统能力。
- [ ] Desktop 和 CLI 不重复实现应用目录解析。

### 16.2 功能验收

- [ ] 支持 Windows、macOS、Linux。
- [ ] 支持应用数据目录解析。
- [ ] 支持配置、缓存、日志和状态目录。
- [ ] 支持基础文件系统操作。
- [ ] 支持跨平台路径处理。
- [ ] 支持基础存储能力检测。
- [ ] 支持环境变量访问边界。

### 16.3 安全验收

- [ ] 不使用字符串拼接构造文件路径。
- [ ] 不假设所有路径均为 UTF-8。
- [ ] 不允许任意目录递归清理。
- [ ] 不默认修改用户目录权限。
- [ ] 对路径穿越和符号链接场景具有明确策略。

### 16.4 工程验收

```bash
cargo check --workspace --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets -- -D warnings
```

并在 Windows、macOS、Linux 原生 Runner 上执行相关测试。

## 17. 交付物

| 编号 | 交付物 | 内容 |
|---|---|---|
| D-001 | Platform Architecture | Platform 架构 |
| D-002 | Platform Identity | 平台识别 |
| D-003 | Directory Resolver | 应用目录解析 |
| D-004 | File System Adapter | 文件系统基础操作 |
| D-005 | Path Handling | 路径处理 |
| D-006 | Environment Adapter | 环境访问 |
| D-007 | Storage Capability | 存储能力检测 |
| D-008 | Platform Error | 平台错误模型 |
| D-009 | Cross-platform Tests | 跨平台测试 |

## 18. 完成条件

WF-008 完成后：

1. Platform 具有明确的架构职责。
2. 三大操作系统具有统一的平台访问接口。
3. 应用目录解析能够正常工作。
4. 文件系统和路径处理具备基础能力。
5. Infrastructure 可以通过 Platform 访问操作系统资源。
6. 跨平台测试能够在 CI 中执行。
7. Platform 不向上层泄漏不必要的平台实现细节。

**完成判定：** Classveil 已具备支持跨平台桌面应用、CLI 和本地存储的基础操作系统适配能力。

---

## 19. 后续工作

下一工作包：

**WF-009《版本和构建元数据实施方案》**

主要建设：

- 产品版本模型。
- Workspace 版本管理。
- Crate 版本策略。
- Git Commit 信息。
- 构建时间与构建目标。
- Rust Toolchain 元数据。
- Debug / Release 构建区分。
- CLI 版本输出。
- Desktop About 信息。
- 可复现构建元数据。

WF-009 完成后，M0 的九个工作包全部形成实施方案，进入 M0 总体验收与 M1 Java Class Foundation 实施准备。