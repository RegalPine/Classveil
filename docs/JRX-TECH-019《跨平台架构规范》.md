# JRX-TECH-019《跨平台架构规范》

- **规范编号**：JRX-TECH-019
- **规范名称**：Cross-platform Architecture Specification
- **所属系列**：JRX-TECH
- **版本**：1.0
- **状态**：设计基线
- **适用产品**：Classveil
- **适用组件**：Classveil Desktop、Classveil CLI、Agent Skill
- **技术栈**：Rust、gpui、clap、SQLite

---

## 1. 规范目标

### 1.1 建设背景

Classveil 是采用 Rust 构建的本地 Java 逆向分析与源码恢复工作台，需要同时支持 Windows、macOS 和 Linux。

不同操作系统在以下方面存在差异：

- 文件系统和路径规则。
- 文件权限和访问控制。
- 进程管理。
- 动态库加载。
- 系统目录。
- 桌面窗口管理。
- 剪贴板和文件选择器。
- 字体与图形渲染。
- 安装和更新机制。
- CPU 架构和 ABI。
- 系统资源限制。

如果缺少统一的平台抽象机制，平台差异将逐渐进入 Application、Domain 和 Core Engine，增加维护成本。

因此，本规范建立 Classveil 跨平台架构基线。

### 1.2 建设目标

1. 建立统一跨平台架构。
2. 明确 Platform 层职责。
3. 建立平台能力抽象接口。
4. 规范跨平台文件系统操作。
5. 规范系统目录和路径管理。
6. 规范进程与系统资源管理。
7. 规范权限和安全边界。
8. 规范跨平台 GUI 行为。
9. 规范跨平台 SQLite 运行环境。
10. 建立多平台构建和测试矩阵。
11. 建立平台差异治理机制。
12. 保证核心反编译逻辑的平台无关性。

### 1.3 非目标

本规范不建设：

- 云端跨平台计算服务。
- 远程执行节点。
- 分布式分析 Runtime。
- 浏览器版本。
- 移动端版本。
- 平台专属反编译引擎。
- 操作系统内核级驱动。
- 系统级常驻服务。
- 平台专属自动更新服务。

---

## 2. 跨平台支持范围

### 2.1 目标操作系统

| 操作系统 | 架构 | 优先级 | 说明 |
|---|---|---|---|
| Windows 10/11 | x86_64 | P0 | 首要支持目标 |
| macOS | Apple Silicon | P0 | 原生 ARM64 |
| macOS | Intel x86_64 | P1 | 根据发布需求支持 |
| Linux | x86_64 | P0 | 主要桌面 Linux 环境 |
| Windows | ARM64 | P2 | 后续评估 |
| Linux | ARM64 | P2 | 后续评估 |

优先级是工程规划基线，不代表所有目标已经实现。

### 2.2 产品能力一致性

所有支持平台必须提供一致的核心能力：

| 能力 | Windows | macOS | Linux |
|---|---|---|---|
| Java Class 解析 | 必须 | 必须 | 必须 |
| Bytecode 分析 | 必须 | 必须 | 必须 |
| Java 反编译 | 必须 | 必须 | 必须 |
| IR 分析 | 必须 | 必须 | 必须 |
| Artifact 管理 | 必须 | 必须 | 必须 |
| SQLite 持久化 | 必须 | 必须 | 必须 |
| CLI | 必须 | 必须 | 必须 |
| Agent Skill | 必须 | 必须 | 必须 |
| Desktop GUI | 必须 | 必须 | 必须 |

### 2.3 能力一致性原则

- Core Engine 语义不得因操作系统不同而改变。
- 同一输入在相同 Engine 版本和配置下应产生一致的语义结果。
- 文件路径、时间戳和系统元数据可以存在平台差异。
- 平台特有功能必须通过统一接口暴露。
- 平台能力不可用时，应明确报告，不得静默模拟成功。

---

## 3. 跨平台总体架构

### 3.1 六层架构

延续 JRX-TECH-001 定义的六层结构：

1. Presentation
2. Application
3. Domain
4. Engine
5. Infrastructure
6. Platform

Platform 层为系统提供操作系统适配能力。

### 3.2 架构图

```mermaid
flowchart TB
    P["Presentation Layer"]
    A["Application Layer"]
    D["Domain Layer"]
    E["Core Engine"]
    I["Infrastructure Layer"]
    PL["Platform Layer"]

    P --> A
    A --> D
    A --> E
    A --> I
    I --> PL

    PL --> WIN["Windows Adapter"]
    PL --> MAC["macOS Adapter"]
    PL --> LINUX["Linux Adapter"]

    WIN --> OS1["Windows APIs"]
    MAC --> OS2["macOS APIs"]
    LINUX --> OS3["Linux APIs"]
```

### 3.3 依赖约束

| 层 | 是否允许直接依赖平台 API |
|---|---|
| Presentation | 仅通过平台接口 |
| Application | 不允许 |
| Domain | 不允许 |
| Engine | 不允许 |
| Infrastructure | 通过 Platform Adapter |
| Platform | 允许 |

Core Engine 不得依赖：

- Windows API。
- macOS Framework。
- Linux 系统调用。
- 特定平台文件路径。
- 平台 GUI 组件。

### 3.4 平台能力接口

Platform 层应提供统一的能力接口。

建议包括：

```rust
pub trait PlatformEnvironment {
    fn platform_info(&self) -> PlatformInfo;
}

pub trait FileSystemProvider {
    fn metadata(&self, path: &Path) -> Result<FileMetadata>;
}

pub trait SystemDirectoryProvider {
    fn data_dir(&self) -> Result<PathBuf>;
    fn config_dir(&self) -> Result<PathBuf>;
    fn cache_dir(&self) -> Result<PathBuf>;
}

pub trait ProcessProvider {
    fn current_process_info(&self) -> Result<ProcessInfo>;
}
```

以上为接口示意，实际定义应遵循 JRX-TECH-003 和 JRX-TECH-004 的 Crate 边界及 API 约束。

---

## 4. Platform Adapter 设计

### 4.1 Adapter 职责

Platform Adapter 负责将操作系统差异转换为统一应用能力。

包括：

- 操作系统识别。
- CPU 架构识别。
- 系统目录定位。
- 文件系统元数据访问。
- 文件权限检查。
- 系统环境变量读取。
- 临时目录管理。
- 进程信息读取。
- 平台特定 GUI 服务。
- 平台特定安装和分发行为。

### 4.2 Adapter 结构

```text
platform/
├── src/
│   ├── lib.rs
│   ├── environment.rs
│   ├── filesystem.rs
│   ├── directories.rs
│   ├── process.rs
│   ├── permissions.rs
│   ├── temp.rs
│   └── adapters/
│       ├── mod.rs
│       ├── windows.rs
│       ├── macos.rs
│       └── linux.rs
└── tests/
    ├── filesystem_tests.rs
    ├── directory_tests.rs
    └── permission_tests.rs
```

### 4.3 编译期平台选择

使用 Rust 条件编译隔离平台实现：

```rust
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "linux")]
mod linux;
```

统一出口：

```rust
pub fn create_platform_adapter() -> PlatformAdapter {
    // 根据目标平台返回对应实现
}
```

实际实现应避免将大量 `cfg` 判断散落在业务 Crate 中。

### 4.4 平台能力注册

平台能力必须通过统一接口提供。

禁止：

- Application 层直接调用 Win32 API。
- Core Engine 使用平台条件编译。
- Domain 根据操作系统分支业务规则。
- 通过操作系统名称判断反编译行为。

---

## 5. 文件系统与路径规范

### 5.1 基本原则

Classveil 必须正确处理三大平台的文件系统差异。

禁止：

- 假设所有路径均使用 `/`。
- 假设路径大小写敏感。
- 假设文件名编码完全一致。
- 通过字符串拼接生成文件路径。
- 将用户路径直接拼入 Shell 命令。

### 5.2 路径表示

统一使用 Rust `Path` 和 `PathBuf`。

```rust
use std::path::{Path, PathBuf};

fn resolve_artifact_path(
    root: &Path,
    artifact_id: &str,
) -> PathBuf {
    root.join("artifacts").join(artifact_id)
}
```

路径操作不得依赖平台分隔符字符串。

### 5.3 路径规范化

必须区分：

- 用户输入路径。
- 文件系统真实路径。
- 逻辑资源路径。
- Artifact 相对路径。
- 配置文件路径。

不能将逻辑路径和操作系统绝对路径混用。

### 5.4 路径安全

输入路径必须进行安全检查：

- 拒绝不允许的路径穿越。
- 避免符号链接绕过目录边界。
- 检查文件类型。
- 检查访问权限。
- 检查路径长度及平台限制。
- 防止覆盖不应覆盖的文件。

### 5.5 Unicode 文件名

Classveil 应支持合法 Unicode 文件名。

注意：

- Windows 文件名使用 UTF-16 语义。
- Unix 文件名底层是字节序列，不保证一定是合法 UTF-8。
- macOS 文件系统可能涉及 Unicode 规范化差异。

因此，内部路径不能简单假设所有文件名都可无损转换成 UTF-8 字符串。

对外展示时，应提供安全的路径显示策略。

### 5.6 大小写敏感性

不得假设：

```text
Example.class
example.class
```

在所有平台上代表不同文件。

Archive Entry 和 Java 类型名称应遵循其自身语义，不得简单采用宿主文件系统规则进行身份判定。

---

## 6. 系统目录管理

### 6.1 目录分类

统一定义：

| 目录 | 用途 |
|---|---|
| Data | SQLite、持久化元数据 |
| Config | 用户配置 |
| Cache | 可重新生成的数据 |
| Logs | 日志 |
| Temp | 临时文件 |
| Artifacts | 正式分析产物 |
| Backups | 数据库备份 |

### 6.2 平台映射

| 类型 | Windows | macOS | Linux |
|---|---|---|---|
| Data | LocalAppData | Application Support | XDG_DATA_HOME |
| Config | AppData | Application Support | XDG_CONFIG_HOME |
| Cache | LocalAppData | Caches | XDG_CACHE_HOME |
| Logs | LocalAppData | Logs | XDG_STATE_HOME 或应用数据目录 |
| Temp | 系统临时目录 | 系统临时目录 | 系统临时目录 |

目录定位应优先使用经过验证的跨平台目录库，不自行硬编码所有操作系统目录规则。

### 6.3 数据目录自定义

允许用户指定数据根目录。

建议通过配置或 CLI 参数实现：

```bash
classveil --data-dir /path/to/classveil-data
```

具体参数应遵循 JRX-TECH-014 的 CLI 契约。

### 6.4 目录初始化

```mermaid
flowchart TD
    A["Application Start"] --> B["Resolve Platform Directories"]
    B --> C["Apply User Overrides"]
    C --> D["Validate Directory"]
    D --> E{"Writable?"}
    E -->|Yes| F["Initialize Storage"]
    E -->|No| G["Report Permission Error"]
    F --> H["Start Application"]
```

### 6.5 目录迁移

用户修改数据目录时：

- 不得直接删除原目录。
- 必须验证目标目录。
- 必须提供迁移状态。
- 必须验证数据库和 Artifact。
- 迁移完成前保留原始数据。

---

## 7. 文件权限与安全边界

### 7.1 权限原则

Classveil 采用最小权限原则。

不要求管理员权限或 root 权限运行核心分析功能。

### 7.2 平台差异

| 平台 | 权限模型 |
|---|---|
| Windows | ACL、用户访问令牌 |
| macOS | POSIX 权限、隐私访问控制及沙箱机制 |
| Linux | POSIX 权限、ACL、可能存在的 SELinux/AppArmor |

### 7.3 文件权限

对于数据库、配置、日志和 Artifact：

- 尽量限制为当前用户访问。
- 不创建不必要的全局可写目录。
- 不改变输入文件权限。
- 不修改系统级安全配置。

### 7.4 敏感文件

敏感配置不得以明文写入日志。

临时文件应避免保存不必要的敏感信息。

### 7.5 沙箱和系统隐私控制

macOS 等平台可能限制应用访问用户选择的文件和目录。

应用必须正确处理访问拒绝，并提示用户通过系统允许的方式授权。

不得通过隐蔽手段绕过系统权限控制。

---

## 8. 进程与资源管理

### 8.1 进程原则

V1 采用本地进程内分析架构。

不引入：

- 常驻后台服务。
- Daemon。
- Remote Worker。
- 分布式任务执行器。

### 8.2 进程抽象

Platform 层可以提供：

- 当前进程信息。
- 进程启动时间。
- 系统资源信息。
- 进程终止信号适配。
- 临时目录与进程关联管理。

### 8.3 取消机制

任务取消由 JRX-TECH-009 定义的 Resource & Cancellation Runtime 负责。

平台层只提供必要的操作系统适配能力。

不能让 Core Engine 直接依赖某个操作系统的信号机制。

### 8.4 资源治理

需要关注：

- 内存限制。
- 文件描述符限制。
- 临时磁盘空间。
- 最大文件大小。
- 线程数量。
- 并行任务数。
- 文件句柄释放。

### 8.5 资源限制处理

当操作系统资源不足时：

- 返回明确错误。
- 保留可恢复的分析状态。
- 记录诊断信息。
- 尽可能清理临时资源。
- 不得将资源错误误报为反编译语义错误。

---

## 9. SQLite 跨平台运行规范

### 9.1 运行要求

SQLite 必须在所有支持平台上保持一致的数据语义。

### 9.2 数据库文件

数据库位于用户 Data 目录，不得位于：

- 安装目录。
- 应用 Bundle 内部。
- 临时目录。
- 只读资源目录。

### 9.3 并发访问

Desktop 和 CLI 可能同时访问同一数据目录。

必须明确：

- SQLite Journal Mode。
- Busy Timeout。
- Transaction Boundary。
- Connection Lifecycle。
- Migration Lock。
- Backup Consistency。

### 9.4 文件锁

SQLite 文件锁行为必须在目标文件系统上验证。

特别关注：

- Windows 文件句柄。
- macOS 文件系统行为。
- Linux 本地文件系统。
- 网络挂载文件系统的限制。

V1 不承诺所有网络文件系统均支持可靠的并发访问。

### 9.5 数据库一致性

数据库必须通过：

- Transaction。
- Integrity Check。
- Migration Validation。
- Backup Validation。

保证数据完整性。

---

## 10. Desktop GUI 跨平台规范

### 10.1 GUI 技术

Desktop 使用：

- Rust。
- gpui（`"=0.2.2"`，crates.io 官方发布，Apache-2.0）。

原方案使用 egui + eframe，已整体改判为 gpui 承担渲染面与事件循环（理由、被否选项与代价见 `JRX-TECH-013` ADR-013）。三平台各自的窗口后端由 gpui 内部选择：macOS 走 AppKit + Metal，Windows 走 Direct2D/DirectWrite，Linux 走 X11 或 Wayland（Blade/wgpu 渲染）。

### 10.2 统一交互原则

三大平台应尽量保持：

- 信息架构一致。
- 核心工作流一致。
- 主要快捷键一致。
- 分析结果展示一致。
- 错误反馈一致。

### 10.3 平台适配

以下功能可能需要平台适配：

| 功能 | 平台差异 |
|---|---|
| 文件选择器 | 原生文件对话框 |
| 窗口管理 | 窗口生命周期和行为 |
| 剪贴板 | 平台剪贴板接口 |
| 字体 | 系统字体与字体回退 |
| 图标 | 平台资源 |
| DPI | 缩放策略 |
| 深色模式 | 系统主题适配 |
| 文件拖放 | 窗口事件差异 |

#### 10.3.1 构建与链接前置（迁移后的实测结论）

GUI 框架本身是 Rust 源码依赖，但它把平台的文本与图形栈留给系统，故三平台的构建前提不同，CI 必须按此配置：

| 平台 | 前置 | 来源 |
|---|---|---|
| Linux | `pkg-config`、`libfreetype-dev`、`libfontconfig-dev` | gpui 的文本后端经 zed-font-kit 引入 `freetype-sys`（`links = "freetype"`）与 `yeslogic-fontconfig-sys`（`links = "fontconfig"`），缺开发包时连 `cargo check` 都无法通过；X11 侧是纯 Rust 协议实现，Wayland 侧运行期 `dlopen`，均不需额外系统库 |
| macOS | Metal 工具链（`xcrun metal`），或以 `runtime-shaders` 特性改为运行期编译着色器 | gpui 的 `build.rs` 默认把 `.metal` 着色器编进产物 |
| Windows | 资源编译器（`rc` / MSVC SDK，由 `embed-resource` 调用） | gpui 的 `build.rs` 嵌入应用资源（`windows-manifest` 特性） |

同一张表推翻了此前对文件对话框依赖「零 GUI 系统库」的表述：桌面 crate 现在整体需要上表的 GUI 系统库，`rfd` 自身的 XDG portal 路径只是其中最小的一段。

### 10.4 DPI 与缩放

DPI 由 GUI 框架负责换算，Desktop 只读取不自算：缩放系数取自 `Window::scale_factor()`（替代原 egui 的 `pixels_per_point`），并原样显示在状态栏，使缩放是**可观察**的而不是假设的；布局尺寸仍以逻辑像素声明，由框架换算到物理像素。

必须验证：

- 高 DPI 显示器。
- 不同缩放比例。
- 多显示器。
- 窗口尺寸变化。
- 字体缩放。
- 代码区域布局。

### 10.5 字体

不得假设所有平台都安装相同字体。

建议：

- 提供明确的字体回退策略。
- 对必要字体进行许可证审查。
- 支持 Unicode 和 Java 标识符显示。
- 对无法显示的字符提供合理提示。

落地方式（迁移后）：框架自带的字体面只覆盖拉丁字符，中文回退改为「按平台字体面板挑选可加载的文件 → `TextSystem::add_fonts` 注册 → 用 `all_font_names()` 复核是否真的注册成功」，结果向 UI 报告为事实而不是期望；注册失败或系统未装该字体时降级为内置字体面并说明原因。原先「向 egui 的 `FontDefinitions` 追加 Proportional/Monospace 回退链」的做法随框架一并废止：`fonts.rs` 不再构造任何渲染对象，只做加载与诊断。

### 10.6 键盘快捷键

定义平台快捷键映射层：

| 操作 | Windows/Linux | macOS |
|---|---|---|
| 复制 | Ctrl+C | Command+C |
| 粘贴 | Ctrl+V | Command+V |
| 全选 | Ctrl+A | Command+A |
| 保存 | Ctrl+S | Command+S |
| 查找 | Ctrl+F | Command+F |

快捷键应通过统一命令映射实现，而不是将按键判断散落在业务界面中。

落地方式：命令表在 `apps/classveil-desktop/src/commands.rs` 中保持框架无关（`Command` 枚举 + `BINDINGS`），启动时交给 `App::bind_keys` 生成 gpui keymap，视图根节点声明 `key_context` 并在窗口首次绘制时取得焦点——gpui 按 focus path 解析绑定，窗口无焦点时一条快捷键都到不了命令层。迁移期间曾有「macOS 下 ⌘ 组合键要先转成 Copy/Paste 事件」的特殊处理，那是旧框架窗口后端的限制，已随 egui 删除；gpui 的键位表直接命中 `cmd-c` 这类字面量。帮助面板文案仍由 `shortcut_label` 按平台渲染（Windows/Linux 显示 Ctrl，macOS 显示 ⌘），以保持「同一 host 遍历三种标签」的可测性。

---

## 11. CLI 跨平台规范

### 11.1 命令一致性

所有支持平台的 CLI 命令和参数必须保持一致。

### 11.2 输出编码

- 默认使用 UTF-8 输出。
- JSON 输出必须遵循统一 Schema。
- 不因操作系统改变字段含义。
- stdout 与 stderr 分离。
- 遵循 JRX-TECH-014 的退出码约定。

### 11.3 终端能力

需要检测：

- TTY。
- 非交互执行环境。
- 终端宽度。
- 颜色支持。
- Unicode 显示能力。

### 11.4 输出模式

| 模式 | 用途 |
|---|---|
| Text | 人类阅读 |
| JSON | 机器处理 |
| JSONL | 流式处理 |

非交互环境不得强制等待用户输入。

### 11.5 信号处理

跨平台取消必须由统一 Runtime 管理。

平台信号只负责触发取消请求，不直接决定 Engine 的内部行为。

---

## 12. 压缩包与文件编码兼容

### 12.1 Java 输入文件

Classveil 主要处理：

- `.class`
- `.jar`
- `.war`
- `.ear`
- ZIP 兼容 Archive。

输入格式的解析规则不能依赖宿主操作系统。

### 12.2 Archive Entry

Archive Entry 是逻辑路径，不等同于宿主文件系统路径。

必须分别处理：

- Entry Name。
- Entry Encoding。
- Directory Entry。
- Path Traversal。
- Duplicate Entry。
- Invalid Name。
- Symbolic Link Entry。

### 12.3 安全约束

解压或导出时不得允许：

- 路径穿越。
- 覆盖任意系统文件。
- 越权写入用户目录。
- 通过符号链接逃逸目标目录。

### 12.4 文件名冲突

在大小写不敏感文件系统中，两个不同的 Archive Entry 可能映射到同一个物理文件名。

因此，导出过程必须具备冲突检测机制。

不能通过简单覆盖解决冲突。

---

## 13. 动态库与运行时依赖

### 13.1 基本原则

Classveil 应尽量使用 Rust 静态编译能力降低运行时依赖。

但不得假设所有平台都可以完全静态链接。

### 13.2 依赖分类

| 依赖类型 | 管理方式 |
|---|---|
| Rust Crate | Cargo 管理 |
| 系统 C Runtime | 目标平台适配 |
| 图形系统库 | Desktop 打包检查 |
| 字体 | 字体回退与资源策略 |
| SQLite | 固定实现与版本策略 |
| 操作系统 API | Platform Adapter |

### 13.3 Linux ABI

Linux 发布必须明确：

- libc 目标。
- 最低运行环境。
- 动态库依赖。
- CPU 架构。
- 图形环境依赖。

如果采用 GNU libc 构建，应在受控的最低兼容环境中构建和测试。

musl 可以作为独立目标评估，不得假定其与 GNU libc 产物可以互换。

### 13.4 Windows

应验证：

- MSVC Runtime。
- Windows 系统 API 可用性。
- 图形依赖。
- 文件路径和权限行为。

### 13.5 macOS

应验证：

- Deployment Target。
- 系统 Framework。
- Apple Silicon 和 Intel 架构。
- Code Signing。
- Notarization。
- Bundle 资源完整性。

---

## 14. 跨平台构建矩阵

### 14.1 目标 Triple

| 平台 | Target Triple |
|---|---|
| Windows x86_64 | `x86_64-pc-windows-msvc` |
| Windows ARM64 | `aarch64-pc-windows-msvc` |
| macOS x86_64 | `x86_64-apple-darwin` |
| macOS ARM64 | `aarch64-apple-darwin` |
| Linux x86_64 GNU | `x86_64-unknown-linux-gnu` |
| Linux ARM64 GNU | `aarch64-unknown-linux-gnu` |

### 14.2 构建策略

优先使用原生平台 Runner。

| 平台 | 推荐构建环境 |
|---|---|
| Windows | Windows Runner |
| macOS | macOS Runner |
| Linux | Linux Runner |

交叉编译需要额外验证：

- Linker。
- 系统库。
- 目标 ABI。
- 资源文件。
- 安装包工具链。

### 14.3 CI 架构

```mermaid
flowchart TD
    A["Source Commit"] --> B["Common Tests"]
    B --> C["Platform Build Matrix"]

    C --> D["Windows Runner"]
    C --> E["macOS Runner"]
    C --> F["Linux Runner"]

    D --> G["Platform Tests"]
    E --> H["Platform Tests"]
    F --> I["Platform Tests"]

    G --> J["Artifact Validation"]
    H --> J
    I --> J

    J --> K["Release Gate"]
```

### 14.4 构建一致性

同一 Git Commit 的平台构建必须：

- 使用一致的源码。
- 使用锁定的依赖。
- 使用明确的工具链。
- 记录平台差异。
- 生成独立构建报告。

---

## 15. 跨平台测试体系

### 15.1 测试原则

不能仅通过 Linux 测试就认定跨平台兼容。

所有 P0 平台必须拥有独立测试结果。

### 15.2 测试分类

| 测试类型 | 内容 |
|---|---|
| Unit Test | 平台无关逻辑 |
| Platform Test | 平台适配 |
| Integration Test | 文件系统、SQLite、Runtime |
| GUI Test | Desktop 启动和交互 |
| CLI Test | 命令和输出 |
| Packaging Test | 安装与卸载 |
| Security Test | 路径和权限 |
| Performance Test | 资源表现 |

### 15.3 文件系统测试

必须覆盖：

- 中文文件名。
- Unicode 文件名。
- 空格路径。
- 超长路径。
- 大小写冲突。
- 只读目录。
- 无访问权限目录。
- 符号链接。
- 不存在路径。
- 磁盘空间不足。

### 15.4 SQLite 测试

必须覆盖：

- 并发读写。
- 锁竞争。
- 事务回滚。
- 迁移。
- 备份。
- 恢复。
- 非法数据库文件。

### 15.5 Desktop 测试

必须覆盖：

- 启动。
- 窗口关闭。
- DPI。
- 多显示器。
- 文件选择。
- 拖放。
- 剪贴板。
- 字体显示。
- 系统主题。

### 15.6 CLI 测试

必须覆盖：

- UTF-8 输出。
- JSON。
- JSONL。
- stdout/stderr。
- 退出码。
- 非交互模式。
- 中断和取消。

### 15.7 与 TECH-017 的关系

本规范定义跨平台测试范围。

测试分层、测试数据集、Golden Test、Fuzz、性能门禁和 CI 质量门禁仍由 JRX-TECH-017 管理。

不得重复建立第二套测试架构。

---

## 16. 平台能力差异治理

### 16.1 差异分类

| 类别 | 处理方式 |
|---|---|
| 纯实现差异 | Platform Adapter |
| UI 差异 | Presentation Adapter |
| 文件系统差异 | FileSystem Provider |
| 系统目录差异 | Directory Provider |
| 系统能力差异 | Capability Detection |
| 不可支持能力 | 明确报告 |

### 16.2 Capability Model

建议定义平台能力模型：

```rust
pub struct PlatformCapabilities {
    pub native_file_dialog: bool,
    pub clipboard: bool,
    pub file_drag_drop: bool,
    pub code_signing: bool,
    pub system_theme_detection: bool,
}
```

实际字段应反映产品确实需要的能力，不得将平台存在某个 API 等同于产品已经实现该能力。

### 16.3 能力检测

系统应区分：

- Supported。
- Unsupported。
- Available。
- Unavailable。
- PermissionDenied。
- NotConfigured。

不能只使用布尔值表达所有平台状态。

### 16.4 功能降级

当平台能力不可用时：

- 提供替代工作流。
- 明确提示原因。
- 保证核心反编译能力可用。
- 不静默丢失用户操作。

---

## 17. 性能与资源一致性

### 17.1 基本原则

跨平台性能目标应以统一测试数据集和统一工作负载定义。

### 17.2 关键指标

- Application Startup Time。
- Class Parsing Throughput。
- Decompilation Throughput。
- Peak Memory Usage。
- Artifact Write Throughput。
- SQLite Query Latency。
- UI Responsiveness。

### 17.3 性能比较

不同平台的性能结果应分别记录。

不得直接将不同 CPU、磁盘和系统环境下的测量值作为唯一性能结论。

### 17.4 资源治理

Core Engine 资源策略由 JRX-TECH-009 管理。

Platform 层提供平台资源信息和必要适配，不重复实现任务调度和资源治理。

---

## 18. 工程目录与 Crate 边界

### 18.1 建议结构

```text
crates/
├── classveil-domain/
├── classveil-engine/
├── classveil-application/
├── classveil-infrastructure/
├── classveil-platform/
│   └── src/
│       ├── filesystem/
│       ├── directories/
│       ├── permissions/
│       ├── process/
│       └── adapters/
├── classveil-desktop/
└── classveil-cli/
```

该结构是逻辑组织示例，最终目录应服从 JRX-TECH-002 和 JRX-TECH-003 的冻结结构。

### 18.2 依赖约束

```mermaid
flowchart BT
    DOMAIN["Domain"]
    ENGINE["Engine"]
    APP["Application"]
    INFRA["Infrastructure"]
    PLATFORM["Platform"]
    DESKTOP["Desktop"]
    CLI["CLI"]

    DOMAIN --> APP
    ENGINE --> APP
    APP --> INFRA
    INFRA --> PLATFORM
    DESKTOP --> APP
    CLI --> APP
```

箭头表示依赖方向时，应以实际 Cargo 依赖关系和接口调用方向为准；图中只表达逻辑层次，不构成对现有 crate 依赖的重新定义。

### 18.3 约束检查

CI 应检查：

- Domain 不依赖 Platform。
- Engine 不依赖 Platform。
- Application 不依赖具体操作系统 API。
- 平台特定实现只存在于 Platform 或专用适配模块。
- 不允许未经评审的 `cfg(target_os)` 扩散。

---

## 19. 平台支持和发布策略

### 19.1 分阶段支持

| 阶段 | 平台目标 |
|---|---|
| Phase 1 | Windows x86_64、macOS ARM64、Linux x86_64 |
| Phase 2 | macOS x86_64 |
| Phase 3 | Windows ARM64、Linux ARM64 |

### 19.2 支持声明

产品发布说明必须区分：

- 已正式支持。
- 已完成构建但未完整验证。
- 实验性支持。
- 尚未支持。

### 19.3 平台最低版本

每个正式支持平台必须明确最低操作系统版本。

最低版本应由 GUI 框架、系统库和实际测试结果共同决定，不在缺乏验证时提前承诺。

### 19.4 平台淘汰

停止支持某个平台时必须：

- 公布停止支持的版本。
- 说明原因。
- 保留已发布版本信息。
- 提供数据导出能力。
- 明确历史数据读取策略。

---

## 20. 技术决策记录

| 决策编号 | 决策事项 | 结论 |
|---|---|---|
| JRX-TECH-019-ADR-001 | 跨平台总体架构 | 六层架构 |
| JRX-TECH-019-ADR-002 | 平台适配边界 | Platform Adapter |
| JRX-TECH-019-ADR-003 | 核心逻辑 | 平台无关 |
| JRX-TECH-019-ADR-004 | 路径处理 | Rust Path/PathBuf |
| JRX-TECH-019-ADR-005 | 用户数据目录 | 操作系统标准目录 |
| JRX-TECH-019-ADR-006 | 权限模型 | 最小权限 |
| JRX-TECH-019-ADR-007 | SQLite | 统一数据语义 |
| JRX-TECH-019-ADR-008 | GUI | gpui（原 egui/eframe，改判见 JRX-TECH-013 ADR-013） |
| JRX-TECH-019-ADR-009 | CLI | 统一命令契约 |
| JRX-TECH-019-ADR-010 | 平台构建 | 原生 Runner 优先 |
| JRX-TECH-019-ADR-011 | 测试 | 平台独立验证 |
| JRX-TECH-019-ADR-012 | 平台能力 | Capability Model |
| JRX-TECH-019-ADR-013 | 版本支持 | 分阶段发布 |

---

## 21. 验收标准

### 架构

- [ ] 六层架构边界明确。
- [ ] Platform Adapter 接口建立。
- [ ] Domain 和 Engine 不依赖平台 API。
- [ ] 平台特定代码集中管理。

### 文件系统

- [ ] Path/PathBuf 统一使用。
- [ ] Unicode 路径测试通过。
- [ ] 大小写冲突测试通过。
- [ ] 路径穿越防护测试通过。
- [ ] 权限异常处理通过。

### 存储

- [ ] 各平台 SQLite 测试通过。
- [ ] 并发访问测试通过。
- [ ] 数据库迁移测试通过。
- [ ] Artifact 读写测试通过。

### Desktop

- [ ] 各平台正常启动。
- [ ] 高 DPI 测试通过。
- [ ] 文件选择和拖放测试通过。
- [ ] 快捷键映射正确。
- [ ] 字体回退正常。

### CLI

- [ ] 命令行为一致。
- [ ] JSON/JSONL 一致。
- [ ] 退出码一致。
- [ ] UTF-8 输出正常。
- [ ] 取消和异常处理正常。

### 发布

- [ ] P0 平台构建通过。
- [ ] P0 平台安装验证通过。
- [ ] P0 平台 Smoke Test 通过。
- [ ] 发布制品具备完整性验证信息。
- [ ] 平台支持状态准确。

---

## 22. 本规范结论

Classveil 采用统一的跨平台六层架构，以 Platform Adapter 隔离操作系统差异。

Core Engine、Domain 和 Application 保持平台无关，Platform 层统一处理文件系统、目录、权限、进程、系统能力和平台特定 GUI 行为。

Windows、macOS 和 Linux 提供一致的核心分析能力，同时允许必要的系统交互差异。

跨平台支持以实际构建、安装和运行测试为准，不以能够交叉编译作为正式支持的唯一依据。

**Classveil 的跨平台设计必须保证：核心逻辑一致、平台差异隔离、数据安全、行为可验证、能力可扩展。**

本规范完成后，Classveil 跨平台架构设计基线正式确定。