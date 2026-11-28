# Classveil M0：Engineering Foundation 工程实施任务清单

| 文档属性 | 内容 |
|---|---|
| 产品 | Classveil |
| 阶段 | M0 — Engineering Foundation |
| 文档编号 | JRX-M0-PLAN-001 |
| 文档类型 | 工程实施计划 |
| 依据 | JRX-TECH-001 ～ JRX-TECH-020 |
| 阶段目标 | 建立可编译、可测试、可持续集成的 Rust 工程基础 |
| 阶段状态 | Implemented（本地 Verified；远程 CI 待运行，见 docs/engineering/m0-acceptance-report.md） |

---

## 1. 阶段目标

M0 的目标是完成 Classveil 的工程基础设施建设，使项目具备以下能力：

1. 建立统一 Rust Workspace。
2. 建立符合架构规范的 Crate 边界。
3. 固定 Rust Toolchain 与依赖治理策略。
4. 建立统一错误处理与诊断机制。
5. 建立结构化日志体系。
6. 建立跨平台 CI 基础流水线。
7. 建立 Platform Adapter 最小抽象。
8. 建立统一版本及构建元数据。
9. 保证所有 Crate 可以独立测试并参与 Workspace 集成测试。

M0 完成后，工程团队应能够在 Windows、macOS、Linux 环境中执行统一的构建、测试和质量检查流程。

## 2. 实施范围

### 2.1 In Scope

| 范围 | 实施内容 |
|---|---|
| Workspace | Cargo Workspace 初始化 |
| Crate | 建立架构规定的 Crate 边界 |
| Toolchain | Rust 版本和工具链配置 |
| Dependency | 依赖版本及安全治理 |
| Error | 统一错误类型与错误上下文 |
| Logging | 结构化日志基础 |
| CI | 自动格式检查、静态检查、测试和构建 |
| Platform | 平台信息与基础能力抽象 |
| Metadata | 版本、提交号、构建目标等元数据 |

### 2.2 Out of Scope

M0 不实施以下功能：

- Java Class 文件解析。
- JVM 字节码解析。
- Constant Pool 解析。
- 字节码指令模型。
- JVM 语义分析。
- IR 构建。
- 控制流和数据流分析。
- Java AST 构建。
- Java 源码生成。
- 反编译 Pipeline。
- gpui 桌面界面。
- 完整 CLI 命令体系。
- SQLite 业务数据模型。
- Agent Skill 工作流。

上述内容按 M1 及后续阶段实施。

## 3. 任务分解

M0 共包含 9 个工作包。

| 工作包 | 名称 | 优先级 | 依赖 |
|---|---|---|---|
| WF-001 | Rust Workspace 初始化 | P0 | 无 |
| WF-002 | Crate 边界建立 | P0 | WF-001 |
| WF-003 | Rust Toolchain 固定 | P0 | WF-001 |
| WF-004 | Cargo 依赖治理 | P0 | WF-001 |
| WF-005 | 统一错误体系 | P0 | WF-002 |
| WF-006 | Logging 基础建设 | P1 | WF-002、WF-004 |
| WF-007 | CI 基础流水线 | P0 | WF-001～WF-004 |
| WF-008 | Platform 基础抽象 | P1 | WF-002 |
| WF-009 | 版本和构建元数据 | P1 | WF-003、WF-004 |

## 4. 工作包详细定义

### 4.1 WF-001：Rust Workspace 初始化

**目标**

建立 Classveil 根工程和 Cargo Workspace，形成统一的构建入口。

**实施任务**

- 创建 Classveil 工程根目录。
- 创建 Workspace 根 Cargo.toml。
- 配置统一 Workspace Resolver。
- 建立统一 package metadata。
- 建立基础 README。
- 建立 LICENSE。
- 建立 `.gitignore`。
- 建立基础目录结构。
- 验证 Workspace 可执行 Cargo 检查。

**建议根目录结构**

```text
classveil/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── rustfmt.toml
├── clippy.toml
├── README.md
├── LICENSE
├── .gitignore
├── .github/
│   └── workflows/
├── crates/
│   ├── core/
│   ├── application/
│   ├── domain/
│   ├── infrastructure/
│   ├── platform/
│   └── shared/
├── apps/
│   ├── desktop/
│   └── cli/
├── skills/
│   └── classveil-java-analysis/
├── tests/
└── docs/
```

说明：以上是工程目录草案。实际 Crate 拆分、名称和依赖关系必须与 JRX-TECH-002、JRX-TECH-003 中冻结的结构逐项核对，不得因为目录示例而擅自增加或合并架构边界。

**交付物**

- Cargo Workspace。
- 根目录工程文件。
- 基础工程目录。
- Workspace 构建验证记录。

**验收标准**

- `cargo metadata --no-deps` 正常执行。
- `cargo check --workspace` 正常执行。
- 所有成员 Crate 被 Workspace 正确识别。
- 不存在循环依赖。

### 4.2 WF-002：Crate 边界建立

**目标**

按照六层架构建立 Crate 依赖边界。

**实施任务**

1. 建立 Domain 层基础 Crate。
2. 建立 Engine 层基础 Crate。
3. 建立 Application 层基础 Crate。
4. 建立 Infrastructure 层基础 Crate。
5. 建立 Platform 层基础 Crate。
6. 建立 Shared 层基础 Crate（仅在冻结架构确有共享职责时建立）。
7. 建立 Desktop 和 CLI 应用入口 Crate。
8. 为各 Crate 建立最小 `lib.rs` 或 `main.rs`。
9. 验证依赖方向。

**依赖治理原则**

- Domain 不依赖 Infrastructure。
- Domain 不依赖 Desktop 或 CLI。
- Engine 不依赖 Desktop 或 CLI。
- Application 不依赖具体 UI 实现。
- Infrastructure 通过架构规定的接口实现外部能力。
- Platform 不承载业务逻辑。
- Desktop 与 CLI 通过 Application Services 访问产品能力。
- 禁止通过 Shared Crate 绕过正常依赖边界。

**交付物**

- Crate 清单。
- Crate manifest。
- Crate 依赖关系图。
- 依赖边界检查记录。

**验收标准**

- 所有 Crate 可以独立编译。
- 不存在循环依赖。
- 不存在 UI 到 Engine 内部实现的违规直接依赖。
- Crate 职责与 JRX-TECH-003 一致。

### 4.3 WF-003：Rust Toolchain 固定

**目标**

建立可复现的 Rust 开发和构建环境。

**实施任务**

- 固定 Rust stable 工具链。
- 配置 `rust-toolchain.toml`。
- 固定组件：rustfmt、clippy。
- 固定目标平台列表。
- 建立本地开发环境说明。
- 记录最低支持 Rust 版本策略。

**建议配置**

```toml
[toolchain]
channel = "stable"
components = ["rustfmt", "clippy"]
profile = "minimal"
```

说明：具体工具链版本应在工程初始化时选定并提交固定配置，不应长期依赖浮动的 stable。

**交付物**

- `rust-toolchain.toml`
- 工具链说明文档。
- 本地环境验证记录。

**验收标准**

- 新开发环境能够通过配置自动安装所需组件。
- `cargo fmt --all -- --check` 正常执行。
- `cargo clippy --workspace --all-targets` 正常执行。

### 4.4 WF-004：Cargo 依赖治理

**目标**

建立统一、可审计、可维护的第三方依赖管理机制。

**实施任务**

- 统一 Workspace dependencies。
- 提交 Cargo.lock。
- 统一依赖版本管理。
- 建立依赖引入审查原则。
- 禁止无必要的重复依赖。
- 禁止在多个 Crate 中随意声明不同版本。
- 建立许可证审查机制。
- 建立依赖安全检查机制。
- 明确开发依赖与运行时依赖边界。

**依赖治理原则**

| 原则 | 要求 |
|---|---|
| 集中管理 | 版本优先在 Workspace 根部声明 |
| 锁定版本 | 应用工程提交 Cargo.lock |
| 最小依赖 | 只引入明确需要的依赖 |
| 可审计 | 记录依赖来源及许可证 |
| 可替换 | 避免业务逻辑绑定第三方库 |
| 安全性 | 定期检查漏洞与弃用依赖 |

**交付物**

- Workspace dependencies 配置。
- Cargo.lock。
- 依赖清单。
- 依赖审查规则。

**验收标准**

- Workspace 依赖统一管理。
- Cargo.lock 已提交。
- 不存在未经审查的运行时依赖。
- 依赖版本冲突得到处理。

### 4.5 WF-005：统一错误体系

**目标**

建立全产品统一的错误分类、错误传播与诊断上下文机制。

**错误分类**

| 错误类别 | 说明 |
|---|---|
| DomainError | 领域约束错误 |
| EngineError | 核心引擎错误 |
| ApplicationError | 应用服务错误 |
| InfrastructureError | 基础设施错误 |
| PlatformError | 平台能力错误 |
| ConfigurationError | 配置错误 |
| InternalError | 未预期的内部错误 |

**实施任务**

- 定义统一错误编码原则。
- 建立各层错误类型。
- 建立错误上下文传播机制。
- 保留原始错误链。
- 建立用户可理解的错误消息与内部诊断信息分离机制。
- 禁止直接吞掉错误。
- 禁止使用无意义的字符串替代结构化错误。
- 明确错误边界转换规则。

**交付物**

- 错误类型定义。
- 错误编码规范。
- 错误转换规则。
- 单元测试。

**验收标准**

- 各层错误可被明确识别。
- 错误原因可追踪。
- 错误链可保留。
- 用户界面不直接暴露内部敏感信息。
- 错误能够传递到 CLI 和 Desktop 的统一呈现边界。

### 4.6 WF-006：Logging 基础建设

**目标**

建立结构化日志和诊断基础。

**实施任务**

- 建立统一日志初始化入口。
- 建立日志级别策略。
- 建立结构化字段规范。
- 建立模块和目标分类。
- 建立日志输出配置。
- 建立敏感信息过滤原则。
- 建立日志与错误诊断关联机制。

**建议日志级别**

| 级别 | 用途 |
|---|---|
| ERROR | 运行失败 |
| WARN | 可恢复异常 |
| INFO | 重要业务事件 |
| DEBUG | 开发诊断 |
| TRACE | 详细执行追踪 |

**建议结构化字段**

- timestamp
- level
- target
- module
- operation
- task_id
- error_code
- duration_ms

**交付物**

- Logging 初始化模块。
- 日志配置。
- 日志字段规范。
- 测试记录。

**验收标准**

- Workspace 内可以统一初始化日志。
- 各 Crate 使用统一日志约定。
- 日志不会记录敏感内容。
- 日志初始化失败有明确处理策略。

### 4.7 WF-007：CI 基础流水线

**目标**

建立自动化工程质量验证流程。

**实施任务**

- 建立 GitHub Actions Workflow。
- 建立格式检查任务。
- 建立 Clippy 检查任务。
- 建立 Workspace 测试任务。
- 建立跨平台构建任务。
- 建立依赖安全检查任务。
- 建立 Pull Request 验证流程。

**CI 最小流水线**

```text
Pull Request
     |
     v
  Checkout
     |
     v
  Toolchain Setup
     |
     +------> cargo fmt --check
     |
     +------> cargo clippy
     |
     +------> cargo test
     |
     +------> cargo check
     |
     +------> Platform Build
     |
     v
  Quality Gate
```

**平台覆盖**

| 平台 | 目标 |
|---|---|
| Linux | x86_64 |
| Windows | x86_64 |
| macOS | Apple Silicon；必要时补充 x86_64 |

**验收标准**

- PR 自动触发 CI。
- 所有质量检查均可执行。
- 失败时可以定位具体任务。
- 主分支禁止合入未通过基础质量检查的变更。

### 4.8 WF-008：Platform 基础抽象

**目标**

建立平台能力隔离基础，为后续跨平台文件系统、路径、系统信息及进程能力提供统一边界。

**实施任务**

- 建立 Platform 模块。
- 定义平台标识。
- 定义基础路径能力接口。
- 定义平台信息获取接口。
- 建立 Windows、macOS、Linux 的实现入口。
- 建立平台条件编译策略。
- 建立跨平台测试策略。

**边界要求**

Platform 只提供操作系统相关能力，不承载：

- Java 解析逻辑。
- 反编译算法。
- 领域规则。
- 产品业务流程。
- Desktop UI 逻辑。

**交付物**

- Platform Crate。
- 平台能力接口。
- 各平台最小实现。
- 跨平台编译验证。

**验收标准**

- 不同平台使用统一接口。
- 平台差异不会泄漏到 Domain 和 Engine。
- Windows、macOS、Linux 均能通过编译。

### 4.9 WF-009：版本和构建元数据

**目标**

建立统一构建元数据体系，为日志、诊断、问题报告和发布管理提供基础信息。

**元数据字段**

| 字段 | 说明 |
|---|---|
| product_name | Classveil |
| version | 产品版本 |
| git_commit | Git Commit |
| target | 构建目标 |
| build_timestamp | 构建时间 |
| rustc_version | Rust 编译器版本 |
| profile | 构建配置 |

**实施任务**

- 建立版本管理策略。
- 建立构建元数据生成机制。
- 建立运行时元数据访问接口。
- 建立 CLI 元数据输出预留接口。
- 建立构建产物元数据验证。

**验收标准**

- 构建产物具有可识别版本。
- Git Commit 可以追踪。
- Target 信息准确。
- 元数据不会依赖运行时网络访问。

## 5. 任务依赖关系

```mermaid
flowchart TD
    A[WF-001 Workspace] --> B[WF-002 Crate Boundaries]
    A --> C[WF-003 Toolchain]
    A --> D[WF-004 Dependency Governance]
    B --> E[WF-005 Error System]
    B --> F[WF-006 Logging]
    D --> F
    A --> G[WF-007 CI]
    B --> G
    C --> G
    D --> G
    B --> H[WF-008 Platform]
    C --> I[WF-009 Build Metadata]
    D --> I
```

## 6. 工程质量门禁

M0 所有工作包必须通过以下质量门禁：

| 门禁 | 检查内容 |
|---|---|
| Build Gate | Workspace 完整编译 |
| Format Gate | Rust 格式统一 |
| Lint Gate | Clippy 检查通过 |
| Test Gate | 单元测试通过 |
| Dependency Gate | 依赖治理规则通过 |
| Architecture Gate | Crate 依赖边界符合规范 |
| Platform Gate | 三大平台编译验证 |
| CI Gate | 自动化流水线运行成功 |

## 7. M0 完成条件

M0 必须同时满足以下条件：

- [ ] Workspace 初始化完成。
- [ ] Crate 边界建立完成。
- [ ] Rust Toolchain 固定。
- [ ] Cargo 依赖治理机制建立。
- [ ] 统一错误体系建立。
- [ ] 结构化日志基础建立。
- [ ] CI 流水线建立。
- [ ] Platform 基础抽象建立。
- [ ] 构建元数据机制建立。
- [ ] Windows 编译验证通过。
- [ ] macOS 编译验证通过。
- [ ] Linux 编译验证通过。
- [ ] 所有基础质量门禁通过。
- [ ] M0 工程交付物归档。

## 8. M0 Exit Criteria

**M0 — Engineering Foundation Accepted**

阶段完成后，Classveil 必须达到：

1. 可以从干净环境初始化 Rust 工程。
2. 可以通过统一 Cargo 命令完成构建。
3. 所有 Crate 具备明确职责和依赖边界。
4. 错误、日志和构建元数据具备统一基础。
5. CI 能够自动执行基础质量检查。
6. 三大目标操作系统均具备基础编译能力。
7. 工程结构符合 JRX-TECH 系列规范。

M0 不以实现任何 Java 反编译功能为验收条件。

## 9. 后续实施顺序

建议严格按照以下顺序执行：

1. WF-001 Rust Workspace 初始化。
2. WF-002 Crate 边界建立。
3. WF-003 Rust Toolchain 固定。
4. WF-004 Cargo 依赖治理。
5. WF-005 统一错误体系。
6. WF-006 Logging 基础建设。
7. WF-007 CI 基础流水线。
8. WF-008 Platform 基础抽象。
9. WF-009 版本和构建元数据。

**下一阶段：M1 — Java Class Foundation。**

M1 将正式开始 Classveil 自研 Java Class 文件解析引擎的工程实现。