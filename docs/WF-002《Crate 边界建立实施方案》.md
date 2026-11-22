# WF-002《Crate 边界建立实施方案》

| 属性 | 内容 |
|---|---|
| 产品 | Classveil |
| 工作包 | WF-002 |
| 所属阶段 | M0 — Engineering Foundation |
| 文档编号 | JRX-M0-WF-002 |
| 优先级 | P0 |
| 前置依赖 | WF-001 |
| 交付目标 | 建立稳定的 Crate 职责边界和依赖治理机制 |
| 状态 | Ready |

---

## 1. 实施目标

建立 Classveil Rust Workspace 的正式模块边界，使每个 Crate 具备：

1. 单一、明确的架构职责。
2. 稳定且受控的公开 API。
3. 明确的上游依赖关系。
4. 明确的下游实现责任。
5. 可独立编译和测试的能力。
6. 不依赖 Desktop、CLI 等具体交互入口的业务逻辑。

本工作包的核心交付不是 Crate 数量，而是依赖关系的可验证性。

## 2. 架构边界模型

Classveil 采用六层架构：

| 架构层 | 职责 |
|---|---|
| Presentation | Desktop、CLI 等交互入口 |
| Application | Use Case、应用服务、任务编排 |
| Domain | 产品领域概念、业务规则和领域约束 |
| Engine | Java 反编译与静态分析核心计算 |
| Infrastructure | 持久化、文件存储、日志等基础设施适配器 |
| Platform | 操作系统差异和平台能力适配 |

需要特别区分：

- Domain 负责描述产品领域语义。
- Engine 负责 Java 程序分析和源码恢复。
- Application 负责组织用户请求、领域规则和 Engine 能力。
- Infrastructure 负责实现外部资源访问。
- Platform 负责隔离操作系统差异。
- Presentation 负责用户交互，不承载核心业务规则。

Domain 与 Engine 是不同的架构边界，不能因为二者都属于核心逻辑，就将其合并为一个大型 Crate。

## 3. Crate 职责定义

以下是本次实施采用的基线映射。正式创建或调整 Crate 前，应逐项核对 JRX-TECH-002 和 JRX-TECH-003 的原始定义。

### 3.1 classveil-domain

**架构层：Domain**

职责：

- 产品领域实体。
- 值对象。
- 领域规则。
- 领域状态与约束。
- 领域级标识。
- 领域服务及领域事件（确有必要时）。

不负责：

- Java Class 文件解析。
- JVM 字节码分析。
- 反编译算法。
- 文件系统访问。
- SQLite 操作。
- UI 状态管理。
- CLI 参数解析。

依赖约束：

- 不依赖 Application。
- 不依赖 Infrastructure。
- 不依赖 Desktop 或 CLI。
- 不依赖具体数据库和操作系统 API。

### 3.2 classveil-engine

**架构层：Engine**

职责：

- Java Class 文件处理。
- Constant Pool 解析。
- 字节码模型。
- JVM 指令模型。
- JVM 语义模型。
- IR。
- 控制流分析。
- 数据流分析。
- 类型推断。
- Java 语义恢复。
- Java AST。
- Java 源码生成。
- 反编译协调和质量评估。

Engine 内部可以根据 JRX-CORE 系列规范继续拆分内部模块，但不得在没有明确架构理由时，将每个算法模块都拆成独立 Workspace Crate。

不负责：

- 用户账户和产品配置。
- Desktop 界面。
- CLI 参数解析。
- SQLite 业务持久化。
- 文件选择对话框。
- Agent Skill 工作流。
- 目标 Java 程序执行。

依赖约束：

- 不依赖 Desktop 或 CLI。
- 不依赖 Application。
- 不依赖 Infrastructure。
- 不依赖具体操作系统实现。
- 不依赖外部反编译引擎作为运行时实现。

### 3.3 classveil-application

**架构层：Application**

职责：

- Application Services。
- Use Case。
- 任务生命周期管理。
- 任务编排。
- Pipeline 调度。
- 取消和资源协调。
- Engine 调用。
- 领域规则协调。
- 应用级错误转换。
- 应用级 Port 定义。

Application 是 Desktop、CLI 共用的业务入口。

不负责：

- 实现 Java 反编译算法。
- 直接操作 Desktop UI。
- 解析 CLI 命令行参数。
- 直接绑定 SQLite 实现。
- 直接绑定某一操作系统 API。

依赖约束：

- 可以依赖 Domain。
- 可以依赖 Engine 的稳定公开 API。
- 可以定义供 Infrastructure 实现的 Port。
- 不依赖 Infrastructure 的具体实现。
- 不依赖 Desktop 或 CLI。

### 3.4 classveil-infrastructure

**架构层：Infrastructure**

职责：

- SQLite Repository 实现。
- Artifact 文件存储实现。
- 日志输出适配。
- 缓存持久化。
- 文件访问适配。
- 配置存储。
- 外部资源访问实现。

依赖约束：

- 可以依赖 Application 定义的 Port。
- 可以依赖 Domain 的公开类型。
- 可以依赖 Platform。
- 不反向要求 Application 依赖 Infrastructure。
- 不承载反编译算法。

### 3.5 classveil-platform

**架构层：Platform**

职责：

- 操作系统识别。
- 平台路径能力。
- 平台目录解析。
- 平台环境信息。
- 文件系统相关平台差异。
- 平台级系统能力封装。

依赖约束：

- 不依赖 Domain。
- 不依赖 Engine。
- 不依赖 Application。
- 不依赖 Infrastructure。
- 不依赖 Desktop 或 CLI。

Platform 是底层能力适配边界，不是所有公共代码的集中位置。

### 3.6 classveil-cli

**架构层：Presentation**

职责：

- CLI 参数解析。
- 命令定义。
- 命令输入验证。
- Application Services 调用。
- 结果输出。
- 退出码处理。

依赖约束：

- 可以依赖 Application。
- 可以参与 Infrastructure 的启动装配。
- 不直接实现 Engine 算法。
- 不复制 Application Services。
- 不直接访问 Engine 内部模块。

### 3.7 classveil-desktop

**架构层：Presentation**

职责：

- egui/eframe 桌面界面。
- 用户交互。
- UI 状态。
- Application Services 调用。
- 结果展示。
- 交互反馈。

依赖约束：

- 可以依赖 Application。
- 可以参与 Infrastructure 的启动装配。
- 不直接实现反编译业务流程。
- 不复制 CLI 的业务逻辑。
- 不直接依赖 Engine 内部实现。

## 4. Crate 依赖方向

### 4.1 依赖原则

Classveil 采用依赖倒置原则。

上层定义所需抽象，下层提供实现；上层不依赖下层具体实现。

核心规则：

1. Domain 不依赖其他业务层。
2. Engine 保持独立的计算边界。
3. Application 依赖 Domain 和 Engine 的公开能力。
4. Infrastructure 实现 Application 所需的外部能力。
5. Platform 不依赖上层业务模块。
6. Desktop 和 CLI 共用 Application Services。
7. 具体实现的装配发生在应用启动边界。

### 4.2 依赖矩阵

符号说明：

- ✓：允许依赖。
- —：禁止依赖。
- 条件：仅允许依照公开接口或明确的装配职责依赖。

| Source \ Target | Domain | Engine | Application | Infrastructure | Platform |
|---|---:|---:|---:|---:|---:|
| Domain | — | — | — | — | — |
| Engine | — | — | — | — | — |
| Application | ✓ | ✓ | — | — | — |
| Infrastructure | ✓ | — | ✓（Port） | — | ✓ |
| Platform | — | — | — | — | — |
| CLI | 条件 | — | ✓ | ✓（装配） | ✓（装配） |
| Desktop | 条件 | — | ✓ | ✓（装配） | ✓（装配） |

说明：

- Domain 和 Engine 在当前基线中保持独立，不通过相互依赖共享类型。
- Application 是二者的应用级协调者。
- Infrastructure 对 Application 的依赖只用于实现其定义的接口，不允许调用 Application 的 Use Case 形成反向业务流程。
- CLI、Desktop 对 Infrastructure 的依赖仅限于组合根和启动装配，不允许在 UI 或命令处理代码中散布数据库实现调用。
- 如果原始 JRX-TECH 规范对上述任一关系有更严格的约束，以原始规范为准。

### 4.3 Mermaid 依赖图

```mermaid
flowchart TB
    subgraph Presentation
        CLI[classveil-cli]
        Desktop[classveil-desktop]
    end

    subgraph ApplicationLayer
        App[classveil-application]
    end

    subgraph Core
        Domain[classveil-domain]
        Engine[classveil-engine]
    end

    subgraph Adapters
        Infra[classveil-infrastructure]
        Platform[classveil-platform]
    end

    CLI --> App
    Desktop --> App

    App --> Domain
    App --> Engine

    Infra --> App
    Infra --> Domain
    Infra --> Platform

    CLI -. startup composition .-> Infra
    Desktop -. startup composition .-> Infra

    CLI -. platform composition .-> Platform
    Desktop -. platform composition .-> Platform
```

图中的虚线表示应用启动装配关系，不表示业务层可以直接调用底层实现。

## 5. Port 与 Adapter 机制

### 5.1 基本原则

Application 定义应用所需的外部能力接口。

Infrastructure 实现接口。

这样可以避免 Application 直接依赖 SQLite、文件系统或具体日志实现。

### 5.2 示例：Artifact Storage Port

Application 定义接口：

```rust
pub trait ArtifactStorage: Send + Sync {
    fn store(
        &self,
        artifact: &ArtifactData,
    ) -> Result<ArtifactLocation, StorageError>;

    fn load(
        &self,
        location: &ArtifactLocation,
    ) -> Result<ArtifactData, StorageError>;
}
```

Infrastructure 提供实现：

```rust
pub struct FileSystemArtifactStorage {
    // Filesystem-specific implementation.
}
```

注意：以上是说明 Port 与 Adapter 关系的接口草案，不是已经冻结的正式 API。真实接口应与 JRX-TECH-004、JRX-TECH-005、JRX-TECH-012 一致。

### 5.3 禁止的实现方式

禁止在 Application 中直接编写：

```rust
// Forbidden architectural coupling.

let connection = rusqlite::Connection::open("classveil.db")?;
```

Application 不应该知道数据库连接的创建过程。

同样，Engine 不应该知道 Artifact 最终存储在什么目录。

## 6. 组合根与启动装配

### 6.1 组合根定义

Desktop 和 CLI 是应用组合根。

其职责是：

1. 初始化配置。
2. 初始化 Platform Adapter。
3. 初始化 Infrastructure Adapter。
4. 装配 Application Services。
5. 启动交互入口。
6. 管理应用级资源生命周期。

### 6.2 装配示意

```rust
fn build_application() -> Application {
    // 1. Initialize platform capabilities.
    // 2. Initialize infrastructure adapters.
    // 3. Construct application ports.
    // 4. Build application services.

    todo!("Implemented in application integration phase")
}
```

此代码仅说明装配位置，不要求在 WF-002 中实现完整的应用启动容器。

### 6.3 多入口一致性

```mermaid
flowchart TD
    CLI[CLI Entry]
    Desktop[Desktop Entry]

    CLI --> CLIComposition[CLI Composition Root]
    Desktop --> DesktopComposition[Desktop Composition Root]

    CLIComposition --> Application[Application Services]
    DesktopComposition --> Application

    Application --> Engine[Core Engine]
    Application --> Domain[Domain]

    CLIComposition --> Infrastructure[Infrastructure Adapters]
    DesktopComposition --> Infrastructure
```

Desktop 和 CLI 可以拥有不同的交互方式，但不得拥有不同的核心业务实现。

## 7. Cargo Workspace 依赖配置

在依赖关系确认后，逐步将 Crate 依赖集中配置到 Workspace 根 `Cargo.toml`。

示意：

```toml
[workspace.dependencies]
classveil-domain = {
    path = "crates/domain"
}

classveil-engine = {
    path = "crates/engine"
}

classveil-application = {
    path = "crates/application"
}

classveil-infrastructure = {
    path = "crates/infrastructure"
}

classveil-platform = {
    path = "crates/platform"
}
```

Application：

```toml
[dependencies]
classveil-domain.workspace = true
classveil-engine.workspace = true
```

Infrastructure：

```toml
[dependencies]
classveil-application.workspace = true
classveil-domain.workspace = true
classveil-platform.workspace = true
```

CLI：

```toml
[dependencies]
classveil-application.workspace = true
classveil-infrastructure.workspace = true
classveil-platform.workspace = true
```

Desktop：

```toml
[dependencies]
classveil-application.workspace = true
classveil-infrastructure.workspace = true
classveil-platform.workspace = true
```

说明：

- 示例用于表达依赖配置方式。
- 实际配置必须遵守最终确认的 Crate 清单。
- 不应为了满足示例而引入没有真实职责的依赖。
- Desktop 和 CLI 的装配依赖应通过专门的启动模块组织，不能让 UI 或命令处理模块直接使用数据库类型。

## 8. 公共 API 边界

### 8.1 API 暴露原则

每个 Library Crate 应通过 `lib.rs` 暴露有限的公开 API。

禁止：

- 无约束地将内部模块声明为 `pub`。
- 将内部数据结构全部暴露给其他 Crate。
- 让外部 Crate 依赖内部实现细节。
- 为避免编译问题而随意扩大公开接口。

### 8.2 推荐模块组织

```rust
mod internal;

pub mod api;
pub mod error;

pub use api::PublicService;
pub use error::ModuleError;
```

实际模块结构以对应 Crate 的规范为准。

### 8.3 API 稳定性

| API 类型 | 稳定性要求 |
|---|---|
| Public API | 需要兼容性评估 |
| Internal API | 允许内部调整 |
| Test API | 不承诺运行时兼容 |
| Experimental API | 明确标记实验性 |

## 9. 架构边界自动检查

### 9.1 检查目标

建立可自动化的依赖边界检查，避免架构约束只存在于文档中。

### 9.2 最小检查项

- Domain 不依赖 Application。
- Domain 不依赖 Infrastructure。
- Domain 不依赖 Platform。
- Engine 不依赖 Application。
- Engine 不依赖 Infrastructure。
- Application 不依赖 Infrastructure。
- Application 不依赖 Desktop 或 CLI。
- Platform 不依赖上层业务 Crate。
- 不允许出现循环依赖。
- 不允许未授权的外部依赖。

### 9.3 Cargo 元数据检查

可以使用：

```bash
cargo metadata --format-version 1 --no-deps
```

取得 Workspace 的包和依赖信息，再由架构检查脚本进行规则验证。

建议后续建立：

```text
tools/
└── architecture-check/
    ├── Cargo.toml
    └── src/
        └── main.rs
```

该检查工具应当是开发辅助工具，不应被引入产品运行时。

### 9.4 检查结果

建议使用以下状态：

| 状态 | 含义 |
|---|---|
| PASS | 依赖关系符合规则 |
| FAIL | 存在禁止依赖 |
| REVIEW | 存在需要人工评审的依赖 |
| SKIP | 当前规则不适用 |

任何 FAIL 都应阻止相关代码合入。

## 10. 测试边界

| Crate | 测试重点 |
|---|---|
| Domain | 领域规则和不变量 |
| Engine | 算法、模型及分析结果 |
| Application | Use Case 和流程编排 |
| Infrastructure | Adapter 实现和资源访问 |
| Platform | 操作系统能力适配 |
| CLI | 命令解析和输出 |
| Desktop | UI 与 Application 集成 |

测试约束：

- 单元测试优先放在所属 Crate。
- 跨 Crate 测试放在明确的集成测试位置。
- 不允许为了测试方便而开放不必要的生产 API。
- Engine 测试不能依赖 Desktop 或 CLI。
- Application 测试应能通过替身 Adapter 验证业务流程。

## 11. 实施步骤

| 顺序 | 实施任务 | 交付结果 |
|---|---|---|
| 1 | 核对 JRX-TECH-002 Workspace 结构 | Crate 清单 |
| 2 | 核对 JRX-TECH-003 边界定义 | 职责矩阵 |
| 3 | 调整 Workspace members | 正式成员配置 |
| 4 | 调整各 Crate Manifest | 依赖配置 |
| 5 | 建立公开 API 边界 | API 骨架 |
| 6 | 建立组合根位置 | 启动装配骨架 |
| 7 | 建立依赖检查规则 | 架构检查脚本 |
| 8 | 执行 Workspace 验证 | 验证记录 |

## 12. 验收标准

### 12.1 结构验收

- [ ] 所有 Crate 均有明确职责。
- [ ] Crate 名称与冻结架构一致。
- [ ] Workspace members 与正式 Crate 清单一致。
- [ ] 不存在无职责的占位 Crate。
- [ ] Desktop、CLI 的业务能力入口统一。

### 12.2 依赖验收

- [ ] Domain 不依赖基础设施。
- [ ] Engine 保持独立计算边界。
- [ ] Application 不依赖 Infrastructure 实现。
- [ ] Infrastructure 实现规定的 Port。
- [ ] Platform 不依赖业务层。
- [ ] 不存在循环依赖。
- [ ] 不存在未经批准的跨层依赖。

### 12.3 构建验收

```bash
cargo check --workspace
cargo test --workspace
cargo tree --workspace
cargo metadata --format-version 1 --no-deps
```

所有命令必须成功执行。

### 12.4 架构验收

- [ ] 依赖矩阵已确认。
- [ ] Crate 职责矩阵已确认。
- [ ] 组合根边界已确认。
- [ ] Port / Adapter 机制已建立。
- [ ] 公开 API 与内部 API 已区分。
- [ ] 自动化架构检查规则已建立。

## 13. 完成条件

WF-002 完成后，应形成以下工程资产：

1. 正式 Workspace Crate 清单。
2. Crate 职责定义。
3. Crate 依赖矩阵。
4. Cargo 依赖配置。
5. Crate 公开 API 骨架。
6. 组合根骨架。
7. 架构依赖检查规则。
8. Workspace 验证报告。

**完成判定：** Crate 的职责、依赖方向和公开 API 边界均已确认，Workspace 编译通过，架构依赖检查通过。

---

## 14. 后续工作

WF-002 完成后进入：

**WF-003《Rust Toolchain 固定》**

主要工作：

- 确定经过验证的 Rust 稳定版本。
- 固定 Rust Toolchain。
- 固定目标平台。
- 建立一致的本地开发环境。
- 建立 Rust 版本兼容策略。
- 建立跨平台编译验证基线。