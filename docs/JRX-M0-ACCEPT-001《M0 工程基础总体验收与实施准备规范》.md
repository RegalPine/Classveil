# JRX-M0-ACCEPT-001《M0 工程基础总体验收与实施准备规范》

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M0-ACCEPT-001 |
| 文档名称 | M0 工程基础总体验收与实施准备规范 |
| 所属阶段 | M0 — Engineering Foundation |
| 文档类型 | 工程实施与验收规范 |
| 适用产品 | Classveil |
| 关联规范 | JRX-TECH-001 ～ JRX-TECH-020 |
| 关联工作包 | JRX-M0-WF-001 ～ JRX-M0-WF-009 |
| 状态 | 待实施验收 |

---

## 1. 目的

本规范用于整合 M0 九个工作包的实施方案，形成统一、可执行、可验证的工程基础。

M0 的目标不是完成 Java 反编译功能，而是建立后续所有工程开发共同依赖的基础设施。

M0 验收通过后，Classveil 应具备：

1. 可重复初始化的 Rust Workspace。
2. 明确且可检查的 Crate 依赖边界。
3. 固定的 Rust Toolchain 和 MSRV。
4. 统一的 Cargo 依赖治理机制。
5. 统一的错误类型与错误编码约定。
6. 统一的结构化 Logging 能力。
7. 可运行的基础 CI 流水线。
8. 跨平台基础抽象。
9. 统一的产品版本与构建元数据。

## 2. 验收原则

### 2.1 方案完成不等于工程完成

当前九个工作包已经形成实施方案，但不能因此认定 M0 已经实施完成。

必须区分三个状态：

| 状态 | 含义 |
|---|---|
| Planned | 已形成实施计划 |
| Implemented | 已在工程仓库中实现 |
| Verified | 已执行验证并满足验收标准 |

只有满足实际工程验证要求，工作包才能标记为 Verified。

### 2.2 统一验收原则

M0 不能仅以九个工作包分别通过为依据。

还必须验证它们组合后是否能够正常工作。

例如：

- Toolchain 是否与 Cargo 依赖版本兼容。
- Crate 边界是否允许统一错误体系正确传递错误。
- Logging 是否能够关联 Task ID。
- Platform 是否能够被 Infrastructure 正确使用。
- BuildInfo 是否能够被 CLI 和 Desktop 共同访问。
- CI 是否能够执行全部工程质量检查。

### 2.3 不提前实现业务功能

M0 验收阶段不应提前开发：

- Class 文件解析器。
- JVM 字节码解码器。
- Java AST。
- 控制流分析。
- 数据流分析。
- 类型推断。
- Java 源码生成。

这些属于 M1 及后续阶段。

---

## 3. M0 总体组成

```mermaid
flowchart TB
    M0[M0 Engineering Foundation]

    M0 --> A[Workspace & Crate Structure]
    M0 --> B[Toolchain & Dependency Governance]
    M0 --> C[Error & Logging Foundation]
    M0 --> D[CI & Quality Gates]
    M0 --> E[Platform Abstraction]
    M0 --> F[Version & Build Metadata]

    A --> G[M0 Integration Verification]
    B --> G
    C --> G
    D --> G
    E --> G
    F --> G

    G --> H[M0 Acceptance]
    H --> I[M1 Java Class Foundation]
```

### 3.1 验收对象

| 编号 | 验收对象 | 对应工作包 |
|---|---|---|
| M0-A01 | Workspace 结构 | WF-001 |
| M0-A02 | Crate 边界 | WF-002 |
| M0-A03 | Toolchain | WF-003 |
| M0-A04 | Cargo 依赖治理 | WF-004 |
| M0-A05 | 错误体系 | WF-005 |
| M0-A06 | Logging | WF-006 |
| M0-A07 | CI | WF-007 |
| M0-A08 | Platform | WF-008 |
| M0-A09 | 版本和构建元数据 | WF-009 |
| M0-A10 | 跨工作包集成 | 全部 |

---

## 4. 第一阶段：工程基线冻结

在开始实施前，必须先完成工程基线冻结。

### 4.1 Workspace 结构冻结

以 JRX-TECH-002 和 JRX-TECH-003 为唯一结构依据。

实施时必须核实：

- Workspace 成员。
- Crate 名称。
- Crate 所属架构层。
- 每个 Crate 的职责。
- Crate 对外公开 API。
- Crate 之间的依赖方向。
- 哪些 Crate 可以被 CLI 和 Desktop 使用。
- 哪些 Crate 属于内部实现。

不得直接复制工作包中的示例目录树作为最终 Workspace 结构。

### 4.2 建议的逻辑架构

```mermaid
flowchart TB
    subgraph Presentation
        CLI[CLI]
        Desktop[Desktop]
    end

    subgraph Application
        App[Application Services]
        Runtime[Task Runtime]
        Pipeline[Pipeline Runtime]
    end

    subgraph Domain
        Domain[Domain Model]
    end

    subgraph Engine
        Engine[Core Engine]
    end

    subgraph Infrastructure
        Infra[Infrastructure Adapters]
        SQLite[SQLite]
        Artifact[Artifact Storage]
        Logging[Logging Adapter]
    end

    subgraph Platform
        Platform[Platform Services]
    end

    CLI --> App
    Desktop --> App
    App --> Domain
    App --> Engine
    App --> Runtime
    App --> Pipeline
    Infra --> Platform
    App -. Ports .-> Infra
    Infra --> SQLite
    Infra --> Artifact
    Infra --> Logging
```

说明：

1. 这是逻辑依赖示意图，不代替 JRX-TECH-003 的正式依赖矩阵。
2. Infrastructure 实现 Application 定义的 Port。
3. Platform 提供操作系统差异隔离能力。
4. Domain 不依赖 Infrastructure、Presentation 和 Platform。
5. Core Engine 不依赖 CLI、Desktop 和具体数据库实现。
6. Composition Root 负责具体 Adapter 装配。

### 4.3 依赖关系检查

必须形成最终依赖矩阵。

| 架构层 | Domain | Engine | Application | Infrastructure | Platform | Presentation |
|---|---:|---:|---:|---:|---:|---:|
| Domain | — | 按正式规范 | 否 | 否 | 否 | 否 |
| Engine | 否 | — | 否 | 否 | 否 | 否 |
| Application | 是 | 是 | — | 通过 Port | 不直接依赖具体实现 | 否 |
| Infrastructure | 按 Adapter 需要 | 否 | 实现其 Port | — | 是 | 否 |
| Platform | 否 | 否 | 否 | 否 | — | 否 |
| Presentation | 否 | 否 | 是 | 仅在装配边界 | 仅在装配边界 | — |

注意：Engine 与 Domain 是否存在单向依赖，最终必须以 JRX-TECH-003 的冻结定义为准。不得为了套用此示意矩阵而改变既有架构决策。

### 4.4 Toolchain 冻结

形成唯一的 Toolchain 配置：

```text
rust-toolchain.toml
```

必须明确：

- Rust Channel。
- Rust Version。
- Edition。
- MSRV。
- 安装组件。
- 目标平台。
- 本地开发与 CI 使用的版本一致性。

不得同时维护多份相互冲突的 Rust 版本定义。

`rust-version` 表示项目声明的最低支持 Rust 版本，不等于当前开发环境实际安装的版本。

### 4.5 Cargo 依赖基线

最终形成：

```text
Cargo.toml
Cargo.lock
deny.toml
```

要求：

- Workspace 统一管理共享依赖版本。
- Cargo.lock 纳入版本控制。
- 依赖必须经过准入审查。
- 禁止随意增加重复功能依赖。
- 禁止将第三方 Java 反编译器作为正式运行时引擎。
- 开发、测试和正式构建依赖应明确区分。

---

## 5. 第二阶段：公共工程契约统一

本阶段是 M0 最重要的集成工作。

九个工作包虽然分别定义了能力，但真正实施时必须统一公共接口。

### 5.1 统一错误体系

最终错误层级：

```text
DomainError
EngineError
ApplicationError
InfrastructureError
PlatformError
PresentationError
```

错误传播方向：

```mermaid
flowchart TD
    A[Platform / Infrastructure Error]
    B[Application Error]
    C[Presentation Error]

    A --> B
    B --> C

    D[Engine Error] --> B
    E[Domain Error] --> B
```

要求：

1. 各层保留自身错误语义。
2. 跨层转换必须明确。
3. 不允许将所有错误统一转换为字符串。
4. 必须保留错误链。
5. 取消、超时、资源不足和用户输入错误必须区分。
6. Core Engine 不使用 `anyhow::Error` 作为公开 API 错误类型。

错误编码建议：

```text
CV-{LAYER}-{CATEGORY}-{NUMBER}
```

示例：

```text
CV-ENG-FMT-001
CV-APP-TASK-001
CV-INF-STORE-001
CV-PLT-FS-001
```

最终错误编码登记表应由统一错误模块维护。

### 5.2 统一 Logging

统一采用 tracing 体系。

基本原则：

- Subscriber 只在应用入口初始化。
- Core Engine 使用 tracing API。
- Application 负责任务上下文关联。
- Infrastructure 负责日志输出适配。
- CLI 与 Desktop 使用统一 Logging Bootstrap。

上下文关联：

```text
Application
    |
    +-- Task ID
    |
    +-- Operation ID
    |
    +-- Pipeline ID
    |
    +-- Stage ID
```

禁止：

- 每个 Crate 单独初始化 Subscriber。
- 在 Core Engine 中配置日志文件位置。
- 直接输出敏感文件内容。
- 将日志失败升级为普通反编译任务失败。

### 5.3 统一 BuildInfo

建立统一的构建元数据访问接口。

```rust
pub struct BuildInfo {
    pub product_version: String,
    pub git_commit: Option<String>,
    pub git_tag: Option<String>,
    pub git_dirty: Option<bool>,
    pub target: String,
    pub profile: String,
    pub channel: String,
    pub rustc_version: Option<String>,
}
```

CLI 和 Desktop 共享同一个 BuildInfo。

不得分别采集 Git 信息或自行拼装产品版本。

### 5.4 统一基础类型边界

M0 应明确以下基础类型的归属：

| 类型 | 建议归属 |
|---|---|
| Error Code | 公共错误契约 |
| Error Context | 错误基础模块 |
| Task ID | Application |
| Operation ID | Application |
| BuildInfo | 产品构建元数据 |
| Platform Path | Platform |
| Storage Port | Application 或对应业务边界 |
| Logging Context | Application |
| Cancellation Token | Runtime / Application |

不要因为多个 Crate 需要某个类型，就将其放入一个无边界的 common 或 utils Crate。

只有存在稳定、明确的公共语义时才建立共享模块。

---

## 6. 第三阶段：工程实施顺序

建议按以下顺序实施。

| 顺序 | 工作内容 | 关联工作包 | 前置条件 |
|---|---|---|---|
| 1 | 创建 Workspace | WF-001 | 工程基线冻结 |
| 2 | 建立 Crate 骨架 | WF-002 | Workspace 完成 |
| 3 | 固定 Toolchain | WF-003 | 环境确认 |
| 4 | 配置 Cargo 依赖治理 | WF-004 | Crate 清单确定 |
| 5 | 建立错误体系 | WF-005 | 公共类型边界确定 |
| 6 | 建立 Logging | WF-006 | 错误体系初步完成 |
| 7 | 建立 CI | WF-007 | 基础 Workspace 可编译 |
| 8 | 建立 Platform 抽象 | WF-008 | Crate 边界确定 |
| 9 | 建立版本和构建元数据 | WF-009 | Workspace 与 Toolchain 确定 |
| 10 | 集成测试 | 全部 | 前九项完成 |

### 6.1 实施阶段关系

```mermaid
flowchart TD
    A[基线冻结] --> B[Workspace]
    B --> C[Crate Skeleton]
    C --> D[Toolchain & Dependencies]
    D --> E[Error Foundation]
    E --> F[Logging Foundation]
    F --> G[Platform Foundation]
    G --> H[Build Metadata]
    H --> I[CI Integration]
    I --> J[M0 Verification]
```

实际实施中，CI 可以较早建立最小流水线，再随其他工作包逐步增加检查项；上图表示最终集成依赖，不要求所有工作严格串行。

---

## 7. 第四阶段：M0 验收测试

### 7.1 Workspace 验收

执行：

```bash
cargo metadata --format-version 1
cargo check --workspace
cargo test --workspace
```

验收：

- 所有 Workspace 成员能够被 Cargo 识别。
- Workspace 依赖解析成功。
- 所有 Crate 能够编译。
- 基础测试能够执行。

### 7.2 代码质量验收

执行：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo doc --workspace --no-deps
```

注意：正式执行时应确认 `--all-features` 不会启用互斥或仅用于特殊平台的 Feature；必要时将 Feature 验收拆分为独立矩阵。

### 7.3 依赖治理验收

执行：

```bash
cargo tree --workspace
cargo deny check
cargo audit
```

要求：

- 不存在未经批准的依赖。
- 不存在不符合许可证策略的依赖。
- 不存在未处理的安全风险。
- 依赖树能够解释。
- 不存在错误的架构层依赖。

漏洞扫描结果应结合漏洞影响范围和修复策略处理，不得仅为通过流水线而忽略风险。

### 7.4 Platform 验收

测试内容：

- 应用目录获取。
- Config、Data、Cache、Log、Temp 路径分类。
- 路径创建与访问。
- 文件系统错误转换。
- 非 UTF-8 路径处理策略。
- 文件系统权限不足。
- 符号链接与路径安全处理。

### 7.5 Logging 验收

测试内容：

- CLI 启动后 Logging 正常初始化。
- Desktop 启动后 Logging 正常初始化。
- Subscriber 不重复初始化。
- 日志包含必要上下文。
- 错误链能够输出。
- 敏感信息经过脱敏。
- 日志目录不可用时应用行为符合既定降级策略。

### 7.6 BuildInfo 验收

测试内容：

- 正确读取产品版本。
- 正确读取 Target Triple。
- Git 信息存在时正常显示。
- Git 信息缺失时仍然可以构建。
- Dirty 状态可识别。
- CLI 与 Desktop 版本一致。
- JSON 输出合法。
- 不包含本机敏感路径。

### 7.7 跨平台验收

最低目标平台建议：

| 平台 | Target Triple |
|---|---|
| Windows x86_64 | `x86_64-pc-windows-msvc` |
| macOS Apple Silicon | `aarch64-apple-darwin` |
| Linux x86_64 | `x86_64-unknown-linux-gnu` |

macOS Intel 是否纳入 V1 正式支持矩阵，按照 JRX-TECH-019 的发布决策执行。

至少应使用对应平台的原生 Runner 验证编译。

不能将单一平台成功编译等同于跨平台验收通过。

---

## 8. M0 验收矩阵

| 编号 | 验收项 | 验收方法 | 通过标准 |
|---|---|---|---|
| M0-AT-001 | Workspace | Cargo Metadata | 成员完整 |
| M0-AT-002 | Crate 边界 | 依赖检查 | 无非法依赖 |
| M0-AT-003 | Toolchain | 本地与 CI 对比 | 一致 |
| M0-AT-004 | Cargo 依赖 | deny/audit | 符合策略 |
| M0-AT-005 | Error System | 单元测试 | 错误转换正确 |
| M0-AT-006 | Logging | 集成测试 | 初始化与输出正常 |
| M0-AT-007 | CI | GitHub Actions | 基础流水线成功 |
| M0-AT-008 | Platform | 跨平台测试 | 平台基础能力可用 |
| M0-AT-009 | BuildInfo | 集成测试 | 版本信息一致 |
| M0-AT-010 | Overall | 完整测试 | 所有关键门禁通过 |

## 9. M0 验收结果记录模板

每项验收都必须记录真实执行结果。

| 字段 | 说明 |
|---|---|
| Acceptance ID | 验收编号 |
| Work Package | 对应工作包 |
| Repository Commit | 验收代码提交 |
| Environment | 验收环境 |
| Toolchain | Rust Toolchain |
| Command | 实际执行命令 |
| Expected Result | 预期结果 |
| Actual Result | 实际结果 |
| Status | Passed / Failed / Blocked |
| Evidence | 日志、测试报告或截图 |
| Reviewer | 验收人员 |
| Date | 验收日期 |

状态定义：

- Passed：已执行且通过。
- Failed：已执行但未通过。
- Blocked：受环境、依赖或前置条件阻塞。
- Not Run：尚未执行。

不得将 Not Run 或 Blocked 标记为 Passed。

## 10. M0 Exit Criteria

M0 必须满足以下全部条件才能正式结束。

### 10.1 工程结构

- [ ] Workspace 结构已冻结。
- [ ] Crate 职责已明确。
- [ ] Crate 依赖矩阵已核实。
- [ ] Composition Root 已明确。
- [ ] 各 Crate 基础骨架已建立。

### 10.2 开发环境

- [ ] Rust Toolchain 已冻结。
- [ ] Edition 与 MSRV 已确定。
- [ ] Cargo Workspace 依赖管理已配置。
- [ ] Cargo.lock 已纳入版本控制。
- [ ] 依赖准入策略已启用。

### 10.3 公共工程能力

- [ ] 统一错误体系已实现。
- [ ] Logging 基础能力已实现。
- [ ] Platform 基础抽象已实现。
- [ ] BuildInfo 已实现。
- [ ] CLI 与 Desktop 版本来源一致。

### 10.4 自动化质量门禁

- [ ] CI 基础流水线已运行。
- [ ] Formatting 检查通过。
- [ ] Clippy 检查通过。
- [ ] Workspace 测试通过。
- [ ] 依赖安全检查完成。
- [ ] 文档构建检查通过。
- [ ] 跨平台基础编译通过。

### 10.5 工程交付

- [ ] M0 验收记录完整。
- [ ] 已知问题清单已建立。
- [ ] 阻塞 M1 的问题全部解决。
- [ ] 工程初始化说明已形成。
- [ ] M1 开发环境可以直接复用。

---

## 11. M0 与 M1 的边界

M0 结束后，不再继续扩展基础设施工作包。

后续开发遵循：

**基础工程能力已经建立，后续只在具体业务需求出现时扩展基础设施。**

例如：

- M1 需要二进制文件流式读取时，扩展对应文件读取能力。
- M1 需要解析错误定位时，扩展诊断上下文。
- M1 需要大文件处理时，扩展资源预算与内存控制。
- 后续需要并行反编译时，再完善并行执行策略。

不能在 M0 阶段提前构建尚无业务验证价值的通用框架。

## 12. M1 启动条件

M0 验收通过后，进入：

**M1 — Java Class Foundation**

M1 的目标是建立 Java Class 文件处理基础。

主要能力：

1. Class 文件字节流读取。
2. Magic Number 和版本检查。
3. Constant Pool 解析。
4. Access Flags 解析。
5. This Class、Super Class 和 Interfaces 解析。
6. Field 结构解析。
7. Method 结构解析。
8. Attribute 解析。
9. Code Attribute 解析。
10. Exception Table 解析。
11. Bytecode 原始指令结构读取。
12. Class 文件格式校验。
13. 解析诊断与错误定位。
14. 基础测试样本库。

M1 首要交付物是可靠的 Class 文件结构模型，而不是直接生成 Java 源码。

### M1 技术路线

```mermaid
flowchart TD
    A[Class File Bytes] --> B[Binary Reader]
    B --> C[Header Parser]
    C --> D[Constant Pool Parser]
    D --> E[Class Structure Parser]
    E --> F[Field Parser]
    E --> G[Method Parser]
    F --> H[Attribute Parser]
    G --> H
    H --> I[Code Attribute Parser]
    I --> J[Bytecode Raw Structure]
    J --> K[Class Model]
    K --> L[Validation & Diagnostics]
```

M1 应优先保证解析正确性、格式兼容性、错误定位和资源安全。

---

## 13. 最终工程决策

M0 实施阶段统一遵循以下决策：

| 决策项 | 冻结原则 |
|---|---|
| 工程语言 | Rust |
| Workspace | Cargo Workspace |
| Edition | Rust 2024，最终以 Toolchain 验证为准 |
| 版本管理 | Workspace 统一版本 |
| 依赖管理 | Workspace Dependencies |
| 错误处理 | 分层强类型错误 |
| Logging | tracing |
| CI | GitHub Actions |
| 数据库 | SQLite |
| Platform | 独立平台抽象 |
| 构建元数据 | 统一 BuildInfo |
| CLI | clap |
| Desktop | egui/eframe |
| Agent Skill | Markdown 工作流 + CLI |
| 反编译引擎 | 完全自研 |

**最终结论：M0 的设计工作已经收敛，当前任务转为按既定方案实施和验收。只有实际代码、自动化测试和 CI 证据满足 Exit Criteria 后，才能宣布 M0 完成。**

