# JRX-TECH-003 Crate 边界与依赖治理规范

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：本文的 crate 边界与依赖方向约束全部仍有效，但
> Persistence 类已无成员：`rusqlite` / `libsqlite3-sys` / `tracing-appender` 已退出锁文件，
> Infrastructure 不实现 SQLite 与文件日志适配，仅保留内存仓库装配与控制台日志。下文
> “SQLite …” 能力描述均指目标形态，均未接线。

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-TECH-003 |
| 文档名称 | Crate 边界与依赖治理规范 |
| 所属系列 | JRX-TECH 技术架构与工程实现系列 |
| 版本 | V1.0 |
| 状态 | 正式规范 |
| 产品名称 | Classveil |
| 工程管理 | Cargo Workspace |
| 适用范围 | Classveil 全部 Rust Crate |

---

## 1. 文档目的

本规范定义 Classveil 各 Rust Crate 的职责边界、公开接口、允许依赖、禁止依赖和依赖治理机制。

本规范承接：

- JRX-TECH-001《Classveil 技术架构总体设计规范》
- JRX-TECH-002《Rust Workspace 总体结构规范》

目标是将总体架构中的逻辑分层落实为 Rust 编译期可约束的工程边界，防止随着功能增长出现循环依赖、跨层调用、基础设施侵入核心逻辑以及业务实现重复等问题。

本规范重点定义：

1. 各 Crate 的职责和所有权。
2. Crate 之间的依赖方向。
3. 允许依赖和禁止依赖关系。
4. 公共 API 与内部实现边界。
5. 跨层数据交换规则。
6. Trait、Port 和 Adapter 的归属原则。
7. 第三方依赖治理。
8. 依赖违规的检测与验收要求。

本规范不定义具体 Engine 算法、Application API 的完整方法签名或数据库表结构。

## 2. Crate 边界设计原则

### 2.1 基本原则

| 编号 | 原则 | 约束 |
|---|---|---|
| CBD-001 | Single Responsibility | 每个 Crate 具有明确且稳定的职责 |
| CBD-002 | Dependency Direction | 依赖方向必须符合架构分层 |
| CBD-003 | Dependency Inversion | 高层策略不依赖低层具体实现 |
| CBD-004 | Public API Minimalism | 仅公开必要接口 |
| CBD-005 | Implementation Encapsulation | 内部实现不得无理由暴露 |
| CBD-006 | No Circular Dependency | 禁止 Crate 循环依赖 |
| CBD-007 | Contract Stability | 跨 Crate 交互通过稳定契约 |
| CBD-008 | Explicit Ownership | 每类核心数据必须有明确的定义和维护者 |
| CBD-009 | Controlled Coupling | 限制跨层数据结构耦合 |
| CBD-010 | No Duplicate Business Logic | 不允许因入口不同而复制业务实现 |

### 2.2 Crate 与 Module 的边界

Crate 和 Module 是两个不同层次的组织机制。

| 判断维度 | Module | Crate |
|---|---|---|
| 组织目标 | 组织内部代码 | 建立工程级边界 |
| 编译边界 | 共享所属 Crate 的编译单元 | 独立编译单元 |
| 依赖管理 | 共享 Crate 依赖 | 可独立管理依赖 |
| API 边界 | Rust 可见性控制 | Crate 公共 API |
| 测试 | 单元测试及内部测试 | 可独立集成测试 |
| 适用场景 | 内聚的功能子系统 | 稳定、独立的职责单元 |

必须遵循：

- 一个算法不等于一个 Crate。
- 一个数据结构不等于一个 Crate。
- 一个 Pipeline Stage 不等于一个 Crate。
- 一个稳定的独立系统能力可以成为 Crate。
- Engine 内部子系统默认使用 Module 组织。

### 2.3 Crate 新增条件

新增 Crate 必须至少满足以下一项明确价值：

- 形成独立的架构职责。
- 具有独立的依赖约束。
- 需要独立编译或发布。
- 需要独立安全审查。
- 具有稳定的跨 Crate API。
- 能显著改善测试隔离或构建管理。

新增 Crate 必须经过架构评审，不得仅因目录规模或文件数量增加而拆分。

## 3. Crate 总体清单

### 3.1 V1 Crate

| 编号 | Crate | 所属层 | 类型 |
|---|---|---|---|
| CR-001 | classveil-domain | Domain | Library |
| CR-002 | classveil-engine | Engine | Library |
| CR-003 | classveil-application | Application | Library |
| CR-004 | classveil-infrastructure | Infrastructure | Library |
| CR-005 | classveil-platform | Platform | Library |
| CR-006 | classveil-cli | Presentation | Binary |
| CR-007 | classveil-desktop | Presentation | Binary |

V1 不预设更多核心 Crate。

### 3.2 Crate 所有权

| Crate | 主要所有权 |
|---|---|
| classveil-domain | 项目、任务、产物、分析配置等领域概念 |
| classveil-engine | Class 解析、字节码、IR、分析、源码恢复 |
| classveil-application | 用例、应用服务、任务协调 |
| classveil-infrastructure | SQLite、Artifact、Cache、日志等适配实现（自 JRX-TECH-010 ADR-012 起：SQLite 与文件日志实现已删除，仅保留控制台日志与内存仓库装配） |
| classveil-platform | 操作系统和本地环境适配 |
| classveil-cli | 命令行交互和输出 |
| classveil-desktop | 桌面交互和展示 |

每个领域概念应有唯一权威定义位置。

其他 Crate 如需使用该概念，应通过公开契约或明确的转换模型访问，不得复制一套含义相近但生命周期不同的类型。

## 4. Crate 依赖关系

### 4.1 允许依赖图

```mermaid
flowchart BT
    DOMAIN["classveil-domain"]
    ENGINE["classveil-engine"]
    APPLICATION["classveil-application"]
    PLATFORM["classveil-platform"]
    INFRA["classveil-infrastructure"]
    CLI["classveil-cli"]
    DESKTOP["classveil-desktop"]

    APPLICATION --> DOMAIN
    APPLICATION --> ENGINE

    INFRA --> DOMAIN
    INFRA --> APPLICATION
    INFRA --> PLATFORM

    CLI --> APPLICATION
    DESKTOP --> APPLICATION
```

箭头表示源 Crate 依赖目标 Crate。

该图定义 V1 的总体允许关系。具体实现必须尽量减少非必要依赖。

### 4.2 允许依赖矩阵

| 源 Crate | Domain | Engine | Application | Infrastructure | Platform | CLI | Desktop |
|---|---:|---:|---:|---:|---:|---:|---:|
| Domain | — | 禁止 | 禁止 | 禁止 | 禁止 | 禁止 | 禁止 |
| Engine | 禁止 | — | 禁止 | 禁止 | 禁止 | 禁止 | 禁止 |
| Application | 允许 | 允许 | — | 禁止 | 禁止 | 禁止 | 禁止 |
| Infrastructure | 允许 | 按需禁止 | 允许 | — | 允许 | 禁止 | 禁止 |
| Platform | 禁止 | 禁止 | 禁止 | 禁止 | — | 禁止 | 禁止 |
| CLI | 禁止 | 禁止 | 允许 | 通过组装间接使用 | 禁止 | — | 禁止 |
| Desktop | 禁止 | 禁止 | 允许 | 通过组装间接使用 | 禁止 | 禁止 | — |

补充说明：

1. Infrastructure 可以依赖 Application，以实现 Application 定义的 Port。
2. Application 不得依赖 Infrastructure 的具体实现。
3. Platform 不应依赖上层业务 Crate。
4. Engine 不应为了访问文件或数据库而依赖 Infrastructure。
5. CLI 和 Desktop 通过 Application API 使用业务能力。
6. 入口层可以在应用启动阶段参与依赖组装，但不能直接访问基础设施内部实现。

### 4.3 组合根原则

依赖注入和具体 Adapter 的组装应集中在应用启动边界。

V1 可分别在 CLI 和 Desktop 启动代码中完成 Composition Root：

```text
CLI main
  ├── 创建 Platform Adapter
  ├── 创建 Infrastructure Adapter
  ├── 创建 Application Services
  └── 启动命令处理

Desktop main
  ├── 创建 Platform Adapter
  ├── 创建 Infrastructure Adapter
  ├── 创建 Application Services
  └── 启动 GUI
```

两个入口可以分别完成对象组装，但不能各自实现不同的业务规则。

如果后续出现明显的重复组装代码，可在不改变架构依赖方向的前提下抽取统一的组装模块。V1 不因此预先增加一个独立 Crate。

## 5. Domain Crate 边界

### 5.1 职责

`classveil-domain` 是领域模型的唯一权威定义位置。

负责：

- 项目领域模型。
- 任务领域模型。
- Artifact 领域模型。
- 分析配置模型。
- 领域状态及状态转换规则。
- 领域标识符。
- 领域约束和不变量。
- 必要的领域 Port。

### 5.2 禁止职责

Domain 不负责：

- Class 文件解析。
- JVM 字节码分析。
- Java AST 生成。
- SQLite Repository 实现。
- 文件读写。
- GUI 状态管理。
- CLI 命令解析。
- 操作系统路径探测。

### 5.3 公共 API 约束

建议使用：

```rust
pub mod artifact;
pub mod project;
pub mod task;
pub mod analysis;
pub mod configuration;
pub mod diagnostic;
```

内部实现使用私有模块或私有成员。

领域实体应优先通过构造函数维护不变量，避免暴露可随意修改的内部状态。

例如：

```rust
pub struct TaskId(String);

impl TaskId {
    pub fn parse(value: String) -> Result<Self, TaskIdError> {
        if value.trim().is_empty() {
            return Err(TaskIdError::Empty);
        }

        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
```

以上仅示意值对象封装方式，具体 ID 类型由 Domain 详细设计决定。

## 6. Engine Crate 边界

### 6.1 职责

`classveil-engine` 是自研 Java 反编译引擎的唯一核心实现位置。

负责：

- Class File Parser。
- Bytecode Model。
- JVM Semantic Model。
- Intermediate Representation。
- Control Flow Analysis。
- Data Flow Analysis。
- Type Inference。
- Java Semantic Recovery。
- Java AST。
- Source Generator。
- Decompilation Orchestrator。
- Quality Assessment。

### 6.2 Engine 独立性

Engine 必须能够在不启动 Desktop、CLI 和数据库的情况下独立测试。

Engine 的主要输入是内存中的受控数据或明确的输入数据接口。

对于大文件读取：

- 由上层提供受控输入。
- 或由 Engine 使用与业务基础设施无关的输入抽象。
- 不得直接依赖用户项目管理和 SQLite。

### 6.3 禁止依赖

Engine 不得依赖：

- `classveil-application`
- `classveil-infrastructure`
- `classveil-cli`
- `classveil-desktop`
- `classveil-platform`

尤其不得通过 Engine 调用 Application 以获得任务状态或项目数据。

Engine 可以拥有自己的内部诊断、执行上下文和分析配置，但不得将其与用户项目管理领域模型混为一体。

## 7. Application Crate 边界

### 7.1 职责

`classveil-application` 负责将 Domain 和 Engine 组合成产品可用的应用能力。

负责：

- Application Facade。
- Use Case。
- Command Handler。
- Query Handler。
- Task Coordinator。
- Engine 调用协调。
- 领域对象生命周期协调。
- 结果转换。
- 诊断聚合。
- Port 定义。

### 7.2 Port 定义原则

Port 应由实际使用它的上层策略定义。

例如：

- Application 需要持久化 Task，因此可以定义 TaskRepository Port。
- Application 需要保存 Artifact，因此可以定义 ArtifactStorage Port。
- Application 需要读取配置，因此可以定义 ConfigurationProvider Port。

示意：

```rust
pub trait TaskRepository: Send + Sync {
    fn save(&self, task: &Task) -> Result<(), RepositoryError>;

    fn find_by_id(
        &self,
        id: &TaskId,
    ) -> Result<Option<Task>, RepositoryError>;
}
```

Infrastructure 提供具体实现。

### 7.3 禁止职责

Application 不负责：

- 字节码指令解码。
- 控制流图算法。
- 类型推断算法。
- Java AST 内部构建细节。
- SQLite SQL 语句。
- GUI 控件。
- CLI 参数解析。

## 8. Infrastructure Crate 边界

### 8.1 职责

Infrastructure 负责具体技术能力的实现。

包括：

- SQLite 连接和迁移。
- Repository 实现。
- Artifact 文件存储。
- Cache 实现。
- 日志和诊断输出。
- 配置文件存储。
- 必要的文件系统适配。

### 8.2 Adapter 实现原则

Infrastructure 应通过 Adapter 实现上层 Port。

```mermaid
flowchart LR
    A["Application Port"]
    B["Infrastructure Adapter"]
    C["SQLite / File System"]

    B -.implements.-> A
    B --> C
```

### 8.3 禁止职责

Infrastructure 不负责：

- 定义核心领域规则。
- 定义反编译算法。
- 决定 Java 语义恢复策略。
- 直接控制 GUI。
- 解析 CLI 参数。

Infrastructure 可以进行技术层面的数据映射，但不得改变领域对象的语义。

## 9. Platform Crate 边界

### 9.1 职责

Platform 负责跨平台差异封装。

例如：

- 操作系统识别。
- 应用数据目录。
- 配置目录。
- 缓存目录。
- 临时目录。
- 路径处理。
- 平台相关文件能力。

### 9.2 禁止职责

Platform 不负责：

- 用户项目业务规则。
- 任务业务状态。
- 反编译算法。
- 数据库 Repository。
- GUI 页面。
- CLI 命令。

Platform 应尽量保持轻量，避免演变成通用基础设施大杂烩。

## 10. Presentation Crate 边界

### 10.1 CLI

CLI 只负责命令行交互。

允许：

- 参数解析。
- 命令路由。
- 请求构造。
- 调用 Application。
- 结果序列化。
- 退出码映射。

禁止：

- 直接访问 Engine 内部模块。
- 直接编写任务业务流程。
- 直接实现反编译算法。
- 自行实现一套任务状态管理。
- 绕过 Application 修改领域数据。

### 10.2 Desktop

Desktop 只负责图形交互。

允许：

- 页面和组件。
- UI 状态。
- 用户操作。
- Application API 调用。
- 进度和结果展示。

禁止：

- 在 UI 组件中实现业务规则。
- 在 UI 层操作 SQLite。
- 直接调用 Engine 内部模块。
- 在 UI 线程执行耗时反编译计算。
- 自行维护与 Domain 冲突的任务状态定义。

### 10.3 Agent Skill

Agent Skill 不属于 Rust Crate。

它通过 CLI 调用产品能力，不能绕过 CLI 访问内部模块。

Skill 中可以定义：

- 工作流程。
- 命令示例。
- 参数解释。
- 结果解读规则。
- 诊断处理指引。

Skill 不得复制 Engine 的算法逻辑或创建独立的反编译流程实现。

## 11. Trait 与 Port 的归属规范

### 11.1 基本规则

Trait 的定义位置应由抽象的所有权决定，而不是由实现者决定。

| Trait 类型 | 定义位置 | 实现位置 |
|---|---|---|
| Repository Port | Application 或 Domain | Infrastructure |
| Artifact Storage Port | Application | Infrastructure |
| Configuration Port | Application | Infrastructure |
| Platform Capability | 按使用方抽象归属 | Platform |
| Engine 内部策略接口 | Engine | Engine |
| Application Service API | Application | Application |
| GUI 组件接口 | Desktop | Desktop |

### 11.2 不允许的模式

禁止将所有 Trait 集中到一个没有明确职责的 `common` Crate。

禁止为了避免循环依赖而提前建立泛化的 `interfaces`、`contracts` 或 `shared` Crate。

只有当多个 Crate 共享一组稳定且具有独立语义的契约，并且拆分能够真实改善依赖结构时，才考虑建立契约 Crate。

### 11.3 Trait 设计约束

- Trait 必须具有清晰的使用场景。
- 不为单一结构体的每个方法机械创建 Trait。
- 不通过过度泛化隐藏具体业务契约。
- 不将数据库实现细节暴露到上层。
- 对象安全、泛型和异步 Trait 的选择必须根据实际使用方式确定。

## 12. 跨 Crate 数据模型规范

### 12.1 数据模型分类

Classveil 应区分以下模型：

| 模型类型 | 所属位置 | 目的 |
|---|---|---|
| Domain Model | Domain | 表达业务概念 |
| Engine Model | Engine | 表达 JVM 和反编译语义 |
| Application DTO | Application | 表达用例输入输出 |
| Persistence Model | Infrastructure | 表达数据库存储结构 |
| Presentation Model | Desktop / CLI | 表达界面和命令行状态 |

### 12.2 禁止模型混用

以下情况禁止：

- 将 SQLite Row 直接作为 Domain Entity。
- 将 GUI ViewModel 作为 Application 请求对象。
- 将 Engine 内部 IR 节点作为 SQLite 表模型。
- 将 CLI 输出结构直接作为 Domain Model。
- 将 Domain Entity 直接作为所有层的通用 DTO。

### 12.3 显式转换

跨层数据转换必须显式完成。

例如：

```text
SQLite Record
    ↓
Repository Mapping
    ↓
Domain Entity
    ↓
Application Mapping
    ↓
Application Response
    ↓
Presentation Model
```

对于 Engine：

```text
Application Request
    ↓
Engine Input Mapping
    ↓
Engine Internal Model
    ↓
Engine Result
    ↓
Application Result Mapping
    ↓
Application Response
```

转换过程应有明确的错误处理，不能通过丢弃字段或默认值掩盖语义损失。

## 13. 公共 API 与可见性治理

### 13.1 默认私有

Rust 模块、类型和方法默认保持私有。

只有跨 Crate 确实需要使用的接口才声明为 `pub`。

### 13.2 公共 API 组织

每个 Crate 通过 `lib.rs` 控制公开接口。

示例：

```rust
mod internal;
mod parser;
mod analysis;

pub mod api;
pub mod model;

pub use api::{
    DecompileInput,
    DecompileOutput,
    Engine,
    EngineError,
};
```

具体 API 以对应 Crate 的专项规范为准。

### 13.3 API 变更要求

公共 API 变更必须检查：

- 现有调用方是否受影响。
- 是否存在不必要的实现细节暴露。
- 是否影响 CLI 和 Desktop。
- 是否影响测试和 Skill 使用方式。
- 是否需要迁移或兼容处理。

不允许通过无约束地暴露内部模块解决短期开发问题。

## 14. 第三方依赖治理

### 14.1 依赖分类

| 类别 | 示例 | 治理要求 |
|---|---|---|
| Core Utility | serde、thiserror | 控制版本和使用范围 |
| GUI | gpui、futures | 限定 Desktop |
| CLI | clap | 限定 CLI |
| Persistence | ~~rusqlite~~（已移除） | 限定 Infrastructure；当前无成员，重新引入需先满足 JRX-TECH-010 ADR-012 的重新启用路径 |
| Diagnostics | tracing | 统一日志接口 |
| Async Runtime | Tokio | 限定实际需要的执行边界 |
| Platform | 平台 API 封装 | 限定 Platform |

### 14.2 依赖准入检查

新增依赖应检查：

1. 许可证兼容性。
2. 安全漏洞和维护状态。
3. Rust 版本要求。
4. 跨平台兼容性。
5. 编译时间影响。
6. 二进制体积影响。
7. 离线构建能力。
8. 是否引入不必要的运行时依赖。
9. 是否违反 Crate 分层。

### 14.3 依赖使用范围

依赖应尽量限制在真正需要它的 Crate。

例如：

- `clap` 仅由 CLI 使用。
- `gpui` 及其事件泵 `futures` 仅由 Desktop 使用。
- SQLite 驱动仅由 Infrastructure 使用。
- Engine 不得因为需要输出 JSON 而依赖 GUI 或 CLI。
- Domain 不得依赖数据库驱动。

### 14.4 禁止依赖污染

不允许在 Workspace 根目录中把所有第三方依赖都声明为所有 Crate 的公共依赖。

Workspace 统一管理版本，不意味着每个 Crate 都应该依赖全部组件。

## 15. 依赖违规检测

### 15.1 静态检查

应通过以下方式检查依赖边界：

- Cargo metadata。
- 依赖图分析。
- Crate 依赖白名单。
- CI 自动检查。
- 架构评审。

可以在工程脚本中使用：

```bash
cargo metadata --format-version 1 --no-deps
cargo tree --workspace
cargo tree -p classveil-engine
cargo tree -p classveil-domain
```

### 15.2 重点违规模式

必须检查：

- Domain 依赖 Infrastructure。
- Engine 依赖 Application。
- Engine 依赖 GUI。
- Application 依赖 SQLite 驱动。
- CLI 直接依赖 Engine。
- Desktop 直接依赖 Engine。
- Platform 依赖业务 Crate。
- 不必要的 Crate 循环依赖。
- 不受控的公共类型泄漏。

### 15.3 CI 验收

CI 至少应保证：

- Workspace 可完整解析。
- 所有 Crate 可以独立编译。
- 依赖关系符合白名单。
- 核心 Crate 不引入入口层依赖。
- 禁止依赖不会因后续重构而悄然进入。

具体自动化检查脚本可以在工程实施阶段实现，不要求为此额外建立一个独立 Crate。

## 16. 架构变更治理

### 16.1 需要架构评审的变更

以下变更必须经过架构评审：

- 新增正式 Crate。
- 删除正式 Crate。
- 改变 Crate 所属架构层。
- 改变 Crate 之间的依赖方向。
- 将 Module 提升为 Crate。
- 引入新的共享契约 Crate。
- 引入影响多个 Crate 的公共依赖。
- 将基础设施依赖引入核心层。

### 16.2 变更记录

架构变更应记录：

| 字段 | 说明 |
|---|---|
| Decision ID | 决策编号 |
| Context | 变更背景 |
| Current State | 当前结构 |
| Proposed State | 目标结构 |
| Alternatives | 备选方案 |
| Consequences | 影响 |
| Migration | 迁移策略 |
| Validation | 验证方式 |

### 16.3 禁止临时绕过

禁止通过以下方式掩盖架构问题：

- 将不合理依赖标记为通用工具。
- 将业务类型移动到公共模块以绕开边界。
- 使用全局静态对象替代合理的依赖注入。
- 使用大量 `pub` 暴露内部实现。
- 通过不必要的 Trait 间接调用制造形式上的解耦。

## 17. 架构验收标准

### 17.1 职责边界

- [ ] 每个 Crate 有唯一明确的主要职责。
- [ ] Domain 只包含领域概念和规则。
- [ ] Engine 只承担 Java 静态分析与源码恢复。
- [ ] Application 负责用例和任务编排。
- [ ] Infrastructure 负责具体技术实现。
- [ ] Platform 负责操作系统差异。
- [ ] Presentation 不包含核心业务逻辑。

### 17.2 依赖关系

- [ ] 不存在 Crate 循环依赖。
- [ ] Engine 不依赖 Application。
- [ ] Engine 不依赖 Infrastructure。
- [ ] Domain 不依赖任何具体基础设施。
- [ ] Application 不依赖具体 Adapter。
- [ ] CLI 和 Desktop 只通过 Application 使用业务能力。

### 17.3 数据与 API

- [ ] 各类模型具有明确归属。
- [ ] 跨层转换显式执行。
- [ ] 公共 API 最小化。
- [ ] 内部实现默认私有。
- [ ] Port 与 Adapter 的归属明确。

### 17.4 依赖治理

- [ ] 第三方依赖具有明确使用范围。
- [ ] 依赖版本统一管理。
- [ ] 依赖许可证经过检查。
- [ ] 依赖升级经过测试。
- [ ] CI 能识别禁止依赖。

## 18. 规范总结

Classveil 的 Crate 设计以架构职责为核心，而不是以技术名词或代码数量为核心。

V1 保持七个正式 Crate：

1. `classveil-domain`
2. `classveil-engine`
3. `classveil-application`
4. `classveil-infrastructure`
5. `classveil-platform`
6. `classveil-cli`
7. `classveil-desktop`

其中：

- Domain 管理业务概念。
- Engine 管理 Java 静态分析和源码恢复。
- Application 负责用例和编排。
- Infrastructure 负责具体资源实现。
- Platform 负责操作系统适配。
- CLI 和 Desktop 负责交互。

通过严格的依赖方向、模型所有权和公共 API 控制，确保 Classveil 在功能持续增长时仍保持可理解、可测试和可演进的工程结构。

本规范不鼓励提前拆分 Crate。后续只有在实际工程复杂度证明有必要时，才允许通过架构决策扩展工程边界。