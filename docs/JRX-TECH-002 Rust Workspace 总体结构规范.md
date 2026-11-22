# JRX-TECH-002 Rust Workspace 总体结构规范

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-TECH-002 |
| 文档名称 | Rust Workspace 总体结构规范 |
| 所属系列 | JRX-TECH 技术架构与工程实现系列 |
| 版本 | V1.0 |
| 状态 | 正式规范 |
| 产品名称 | Classveil |
| 技术语言 | Rust |
| 工程管理 | Cargo Workspace |
| 适用范围 | Classveil 全部 Rust 工程 |

---

## 1. 文档目的

本规范定义 Classveil Rust 工程的 Workspace 组织方式，建立统一的工程目录、Crate 成员管理、依赖版本管理、构建配置和开发约束。

本规范承接 JRX-TECH-001《Classveil 技术架构总体设计规范》，将六层技术架构落实为可实施的 Cargo Workspace 工程结构。

本规范重点解决：

1. Workspace 根目录如何组织。
2. Crate 如何按架构职责划分。
3. Desktop、CLI 和 Core Engine 如何共享工程代码。
4. Workspace 依赖和版本如何统一管理。
5. 开发、测试、构建和发布目录如何组织。
6. 如何防止工程结构随着功能增长而失控。

本规范不定义各 Crate 的内部模块结构和具体 API。Crate 依赖关系及边界由 JRX-TECH-003 定义。

## 2. Workspace 设计原则

### 2.1 基本原则

| 编号 | 原则 | 要求 |
|---|---|---|
| WSP-001 | Single Workspace | Classveil 使用统一 Cargo Workspace |
| WSP-002 | Responsibility-oriented | Crate 按职责划分 |
| WSP-003 | Layer-aware | Workspace 结构体现总体架构层次 |
| WSP-004 | Shared Core | Desktop 和 CLI 共享核心实现 |
| WSP-005 | Explicit Members | Workspace 成员必须显式管理 |
| WSP-006 | Centralized Dependencies | 统一管理依赖版本 |
| WSP-007 | Reproducible Build | 保证构建过程可重复 |
| WSP-008 | Testability | 支持独立和集成测试 |
| WSP-009 | Cross-platform | 支持多操作系统构建 |
| WSP-010 | Controlled Expansion | 新增 Crate 必须有明确职责 |

### 2.2 不采用的组织方式

V1 不采用以下工程组织方式：

- Desktop 和 CLI 各自复制一份 Engine。
- 将所有代码放入单一超大型 Crate。
- 每个 Java 分析算法都独立建立一个 Crate。
- 将测试代码混入生产代码目录。
- 将 Agent Skill 实现为独立业务引擎。
- 为不同操作系统复制整套工程。
- 为每个功能点创建独立 Workspace。

Workspace 的目标是形成清晰的工程边界，而不是最大化 Crate 数量。

## 3. Workspace 总体目录

### 3.1 根目录结构

Classveil 采用以下工程目录：

```text
classveil/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── rustfmt.toml
├── clippy.toml
├── .cargo/
│   └── config.toml
│
├── crates/
│   ├── classveil-domain/
│   ├── classveil-engine/
│   ├── classveil-application/
│   ├── classveil-infrastructure/
│   └── classveil-platform/
│
├── apps/
│   ├── classveil-cli/
│   └── classveil-desktop/
│
├── skills/
│   └── classveil-java-analysis/
│       ├── SKILL.md
│       ├── references/
│       └── examples/
│
├── tests/
│   ├── fixtures/
│   ├── integration/
│   ├── compatibility/
│   └── regression/
│
├── benches/
│
├── docs/
│   ├── architecture/
│   ├── engineering/
│   └── decisions/
│
├── scripts/
│   ├── build/
│   ├── test/
│   └── release/
│
├── resources/
│   ├── icons/
│   └── templates/
│
├── packaging/
│   ├── desktop/
│   └── cli/
│
└── target/
```

`target/` 为 Cargo 构建目录，通常由 Cargo 自动创建，不纳入版本控制。

### 3.2 顶层目录职责

| 目录 | 职责 | 是否为 Workspace Member |
|---|---|---|
| crates/ | 核心库 Crate | 是 |
| apps/ | 可执行产品入口 | 是 |
| skills/ | Agent Skill 资产 | 否 |
| tests/ | 跨 Crate 测试资源 | 否 |
| benches/ | 性能基准 | 按需 |
| docs/ | 规范与工程文档 | 否 |
| scripts/ | 自动化脚本 | 否 |
| resources/ | 产品资源 | 否 |
| packaging/ | 发布配置 | 否 |
| target/ | 构建产物 | 否 |

## 4. Cargo Workspace 根配置

### 4.1 根 Cargo.toml

根目录 `Cargo.toml` 负责：

- 声明 Workspace。
- 管理成员。
- 管理统一依赖版本。
- 统一 Rust Edition。
- 统一内部 Crate 版本。
- 管理 Workspace 级构建配置。

建议初始配置：

```toml
[workspace]
resolver = "3"
members = [
    "crates/classveil-domain",
    "crates/classveil-engine",
    "crates/classveil-application",
    "crates/classveil-infrastructure",
    "crates/classveil-platform",
    "apps/classveil-cli",
    "apps/classveil-desktop",
]

[workspace.package]
version = "0.1.0"
edition = "2024"
license = "SEE LICENSE IN LICENSE"
repository = "https://github.com/RegalPine/classveil"
rust-version = "1.85"

[workspace.dependencies]
# Serialization
serde = { version = "1", features = ["derive"] }
serde_json = "1"

# Error handling
thiserror = "2"
anyhow = "1"

# CLI
clap = { version = "4", features = ["derive"] }

# GUI
eframe = "0.33"
egui = "0.33"

# Persistence
rusqlite = { version = "0.38", features = ["bundled"] }

# Diagnostics
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter"] }

# Async runtime
tokio = { version = "1", features = ["rt-multi-thread", "macros", "sync", "time"] }

[workspace.lints.rust]
unsafe_code = "deny"

[workspace.lints.clippy]
all = "warn"
```

说明：

1. 上述版本号为初始技术基线，不代表永久锁定版本。
2. 实际依赖版本以经过验证的 Cargo.lock 为准。
3. `resolver = "3"` 与 Rust Edition 2024 配套使用。
4. `rust-version` 应与实际 CI 构建环境一致。
5. 对不支持当前工具链的依赖，不得通过随意降低工程约束解决，应先评估升级或替代方案。
6. `unsafe_code = "deny"` 为默认约束。如未来出现不可避免的底层需求，应通过专项架构决策调整，而不是局部绕过。

### 4.2 Workspace Member 配置

每个正式 Crate 必须显式声明 Workspace 归属。

示例：

```toml
[package]
name = "classveil-domain"
version.workspace = true
edition.workspace = true
license.workspace = true
rust-version.workspace = true

[dependencies]
serde.workspace = true
thiserror.workspace = true

[lints]
workspace = true
```

禁止在成员 Crate 中重复声明已经由 Workspace 统一管理的依赖版本。

### 4.3 依赖版本管理

必须遵循：

- 第三方依赖版本优先在根 Cargo.toml 中声明。
- 成员 Crate 通过 `workspace = true` 引用。
- Cargo.lock 必须纳入版本控制。
- CI 使用 `--locked` 验证依赖锁定状态。
- 依赖升级应进行兼容性和安全性评估。
- 不允许随意引入重复实现同一职责的依赖。

## 5. 核心 Crate 组织

### 5.1 初始 Crate 清单

| Crate | 架构层 | 类型 | 职责 |
|---|---|---|---|
| classveil-domain | Domain | Library | 领域模型和规则 |
| classveil-engine | Engine | Library | Java 解析与反编译核心 |
| classveil-application | Application | Library | 用例和业务编排 |
| classveil-infrastructure | Infrastructure | Library | 数据库、文件存储和缓存 |
| classveil-platform | Platform | Library | OS 适配 |
| classveil-cli | Presentation | Binary | CLI 入口 |
| classveil-desktop | Presentation | Binary | Desktop 入口 |

以上为 V1 初始工程边界。

不因某个 Engine 子系统存在就自动建立独立 Crate。只有在存在明确的独立依赖边界、复用需求、编译隔离收益或测试隔离价值时，才考虑拆分。

### 5.2 classveil-domain

```text
crates/classveil-domain/
├── Cargo.toml
└── src/
    ├── lib.rs
    ├── project/
    ├── task/
    ├── artifact/
    ├── analysis/
    ├── configuration/
    └── diagnostic/
```

职责：

- 定义领域实体和值对象。
- 定义领域状态。
- 定义领域规则。
- 定义领域错误。
- 定义必要的领域端口。
- 管理领域对象之间的约束。

禁止：

- 依赖 egui。
- 依赖 clap。
- 依赖 SQLite 驱动。
- 依赖具体文件系统实现。
- 实现字节码解析算法。
- 直接执行 I/O。

### 5.3 classveil-engine

```text
crates/classveil-engine/
├── Cargo.toml
└── src/
    ├── lib.rs
    ├── classfile/
    ├── bytecode/
    ├── jvm/
    ├── ir/
    ├── control_flow/
    ├── data_flow/
    ├── type_inference/
    ├── semantic/
    ├── ast/
    ├── codegen/
    ├── decompile/
    └── quality/
```

职责：

- Java Class 文件解析。
- 字节码模型。
- JVM 语义模型。
- 中间表示。
- 静态分析。
- 类型推断。
- Java 语义恢复。
- AST 构建。
- Java 源码生成。
- 反编译协调和质量评估。

Engine 必须保持独立，不直接依赖用户项目、数据库和 GUI。

### 5.4 classveil-application

```text
crates/classveil-application/
├── Cargo.toml
└── src/
    ├── lib.rs
    ├── facade/
    ├── use_cases/
    ├── services/
    ├── task/
    ├── commands/
    ├── queries/
    └── ports/
```

职责：

- 统一应用 API。
- 组织业务用例。
- 协调 Domain 和 Engine。
- 管理任务执行。
- 组织数据持久化调用。
- 转换应用请求和响应。
- 聚合执行结果和诊断。

Application 不应将 Engine 的内部数据结构直接作为所有外部 API 的公共契约。

### 5.5 classveil-infrastructure

```text
crates/classveil-infrastructure/
├── Cargo.toml
└── src/
    ├── lib.rs
    ├── persistence/
    │   └── sqlite/
    ├── artifact/
    ├── cache/
    ├── diagnostics/
    └── configuration/
```

职责：

- SQLite 数据访问。
- Repository 实现。
- Artifact Storage 实现。
- 缓存实现。
- 日志与诊断输出。
- 配置文件读写。

Infrastructure 实现 Application 或 Domain 定义的接口，不得让上层依赖具体数据库驱动。

### 5.6 classveil-platform

```text
crates/classveil-platform/
├── Cargo.toml
└── src/
    ├── lib.rs
    ├── os/
    ├── filesystem/
    ├── paths/
    ├── environment/
    └── process/
```

职责：

- 操作系统差异适配。
- 应用数据目录定位。
- 临时目录和缓存目录定位。
- 文件系统平台差异处理。
- 平台能力探测。

V1 不承担远程执行、守护进程和分布式工作节点能力。

## 6. 应用入口 Crate

### 6.1 classveil-cli

```text
apps/classveil-cli/
├── Cargo.toml
└── src/
    ├── main.rs
    ├── cli.rs
    ├── commands/
    ├── output/
    └── error.rs
```

职责：

- CLI 参数解析。
- 命令分发。
- 调用 Application API。
- 结果格式化。
- 退出码管理。

CLI 不允许直接调用 Engine 内部模块。

### 6.2 classveil-desktop

```text
apps/classveil-desktop/
├── Cargo.toml
└── src/
    ├── main.rs
    ├── app.rs
    ├── state/
    ├── screens/
    ├── components/
    ├── dialogs/
    ├── events/
    └── theme/
```

职责：

- egui/eframe 应用初始化。
- 窗口和页面组织。
- 用户交互。
- UI 状态管理。
- Application API 调用。
- 结果展示。

Desktop 不得将业务规则写入 UI 组件。

### 6.3 Agent Skill

```text
skills/classveil-java-analysis/
├── SKILL.md
├── references/
│   ├── cli-usage.md
│   ├── input-formats.md
│   ├── output-format.md
│   └── diagnostics.md
└── examples/
    ├── inspect-class.md
    ├── decompile-jar.md
    └── analyze-results.md
```

Skill 不是 Rust Crate。

它通过 `classveil` CLI 与产品交互，不直接访问 SQLite 或 Engine。

## 7. 测试工程结构

### 7.1 测试目录

```text
tests/
├── fixtures/
│   ├── class/
│   ├── jar/
│   ├── malformed/
│   └── edge_cases/
│
├── integration/
│   ├── application/
│   ├── persistence/
│   └── artifact/
│
├── compatibility/
│   ├── java_versions/
│   └── bytecode_features/
│
└── regression/
    ├── decompilation/
    └── issue_cases/
```

### 7.2 测试资源原则

- 测试输入必须可追溯。
- 测试样本应明确许可证和来源。
- 恶意或畸形样本应隔离管理。
- 大型测试样本不得无理由进入普通源码目录。
- 测试输出不得污染用户工作区。
- 回归样本应关联缺陷或规范编号。

### 7.3 测试代码归属

| 测试类型 | 主要位置 |
|---|---|
| 单元测试 | 对应 Crate 的 `src` 测试模块 |
| Crate 集成测试 | 对应 Crate 的 `tests/` |
| 跨 Crate 集成测试 | Workspace 根 `tests/` |
| 性能测试 | `benches/` |
| GUI 自动化测试 | Desktop 专项测试目录 |
| CLI 端到端测试 | CLI 专项测试目录 |

## 8. Workspace 构建配置

### 8.1 工具链配置

`rust-toolchain.toml`：

```toml
[toolchain]
channel = "1.85.0"
components = [
    "rustfmt",
    "clippy",
]
profile = "minimal"
```

工具链版本必须根据依赖兼容性和 CI 验证结果统一升级。

禁止开发者在本地使用未经验证的工具链版本作为正式发布依据。

### 8.2 Cargo 配置

`.cargo/config.toml` 可以集中管理：

- 构建别名。
- 目标平台配置。
- 开发环境参数。
- 必要的链接器设置。

示例：

```toml
[alias]
check-all = "check --workspace --all-targets"
test-all = "test --workspace --all-targets"
lint-all = "clippy --workspace --all-targets -- -D warnings"
```

不得将开发者个人机器路径、私有凭证或环境专属配置提交到公共仓库。

### 8.3 格式化

统一使用 rustfmt。

要求：

- 提交前执行格式检查。
- 不允许通过大量局部格式化配置制造不一致。
- 格式化规则由根目录统一管理。

### 8.4 Clippy

统一执行 Workspace 级 Clippy 检查。

对必要的 lint 例外，必须：

1. 明确具体原因。
2. 限定影响范围。
3. 提供注释。
4. 在代码评审中确认。

## 9. 依赖管理规则

### 9.1 依赖分层

| Crate | 允许的主要依赖 |
|---|---|
| Domain | serde、thiserror 等基础库 |
| Engine | Rust 基础库、解析与算法相关库 |
| Application | Domain、Engine、异步和错误处理基础库 |
| Infrastructure | Application/Domain 契约、SQLite、文件系统、缓存 |
| Platform | OS 和路径适配相关库 |
| CLI | Application、clap、输出格式化 |
| Desktop | Application、egui、eframe |

此表是依赖类别约束，不是对每个 Crate 的完整依赖清单。

### 9.2 依赖准入

新增第三方依赖前应评估：

- 是否确实需要。
- 是否与已有依赖功能重复。
- 是否维护活跃。
- 是否具有合理许可证。
- 是否引入额外系统依赖。
- 是否影响跨平台构建。
- 是否影响离线运行。
- 是否增加攻击面。
- 是否增加编译时间和二进制体积。

### 9.3 依赖更新

依赖升级应：

1. 检查变更日志。
2. 检查 Rust MSRV。
3. 执行 Workspace 测试。
4. 执行 Clippy。
5. 执行目标平台构建。
6. 更新 Cargo.lock。
7. 记录重要兼容性变化。

## 10. Cargo Feature 规范

### 10.1 Feature 使用原则

Feature 用于明确控制可选能力，不得用来掩盖不合理的 Crate 依赖。

允许的用途：

- 可选的输出格式。
- 可选的平台适配能力。
- 可选的诊断增强。
- 可选的开发测试能力。

禁止：

- 通过大量 Feature 将一个 Crate 变成多个互不相关的产品。
- 让核心反编译能力在不同入口下产生不可预期的语义差异。
- 让 Desktop 和 CLI 各自启用不同版本的 Engine 逻辑。

### 10.2 默认 Feature

核心 Engine 的默认 Feature 应保持精简。

生产构建和测试构建可以启用不同的辅助能力，但必须确保核心语义一致。

## 11. 版本与发布管理

### 11.1 版本策略

V1 阶段建议：

- Workspace 内部 Crate 使用统一版本号。
- Desktop 和 CLI 使用统一产品版本。
- Skill 通过兼容性声明标识 CLI 最低版本。
- 数据库 Schema 使用独立迁移版本。

### 11.2 Cargo.lock

必须提交 Cargo.lock。

所有正式构建应使用锁定依赖：

```bash
cargo build --workspace --locked
cargo test --workspace --locked
```

### 11.3 构建产物

构建产物不得提交到源代码仓库。

以下内容应纳入忽略规则：

```gitignore
/target/
/dist/
*.tmp
*.log
.DS_Store
Thumbs.db
```

具体忽略规则可以根据平台和构建工具补充。

## 12. CI 工程要求

### 12.1 基础 CI 流程

```mermaid
flowchart TD
    A["Push / Pull Request"] --> B["Checkout"]
    B --> C["Install Rust Toolchain"]
    C --> D["Check Formatting"]
    D --> E["Cargo Check"]
    E --> F["Clippy"]
    F --> G["Unit Tests"]
    G --> H["Integration Tests"]
    H --> I["Build CLI"]
    I --> J["Build Desktop"]
    J --> K["Publish CI Result"]
```

### 12.2 必须执行的检查

```bash
cargo fmt --all -- --check

cargo check \
  --workspace \
  --all-targets \
  --locked

cargo clippy \
  --workspace \
  --all-targets \
  --locked \
  -- -D warnings

cargo test \
  --workspace \
  --all-targets \
  --locked
```

### 12.3 跨平台 CI

至少建立 Windows、macOS、Linux 的构建验证。

在早期开发阶段，可根据资源情况分阶段启用完整测试，但发布前必须完成目标平台验证。

## 13. 工程扩展与 Crate 新增规则

新增 Crate 必须回答：

1. 当前 Crate 是否已经承担多个独立职责？
2. 新 Crate 是否具有稳定、独立的职责边界？
3. 是否有独立的依赖约束？
4. 是否有独立的测试或构建需求？
5. 是否能减少而不是增加系统复杂度？
6. 是否会破坏既有依赖方向？

以下情况不应直接创建新 Crate：

- 仅增加一个算法。
- 仅增加一个数据结构。
- 仅增加一个小型工具函数。
- 仅为目录结构看起来整齐。
- 仅为了减少单个文件的代码行数。

Engine 内部子系统优先通过模块组织。

只有当模块形成稳定的独立工程边界时，才允许提升为独立 Crate。

## 14. 工程质量验收标准

### 14.1 Workspace 结构

- [ ] 存在唯一 Workspace 根目录。
- [ ] 所有正式 Crate 显式加入 Workspace。
- [ ] Desktop 与 CLI 使用共享核心 Crate。
- [ ] Skill 不作为业务 Crate。
- [ ] 测试资源具有独立目录。
- [ ] 文档和工程脚本有明确归属。

### 14.2 依赖治理

- [ ] 统一管理依赖版本。
- [ ] Cargo.lock 纳入版本控制。
- [ ] 使用 Workspace 统一 lint。
- [ ] 依赖升级经过验证。
- [ ] 不存在不必要的重复依赖。
- [ ] 不存在循环依赖。

### 14.3 工程构建

- [ ] 支持 Workspace 级构建。
- [ ] 支持 Workspace 级测试。
- [ ] 支持格式和静态检查。
- [ ] 支持 CLI 构建。
- [ ] 支持 Desktop 构建。
- [ ] 支持跨平台 CI 验证。

## 15. 与后续规范的关系

本规范建立 Cargo Workspace 的整体组织方式。

后续规范进一步细化：

| 文档编号 | 文档名称 | 重点 |
|---|---|---|
| JRX-TECH-003 | Crate 边界与依赖治理规范 | 依赖图、接口边界、循环依赖防护 |
| JRX-TECH-004 | Core Engine API 规范 | Engine 对外接口 |
| JRX-TECH-005 | Engine Contract 与数据交换规范 | 输入输出契约 |
| JRX-TECH-006 | Application Services 架构规范 | 用例与应用服务 |
| JRX-TECH-007 | Task Runtime 架构规范 | 任务生命周期和执行 |
| JRX-TECH-008 | Pipeline Execution Runtime 规范 | Pipeline 执行 |
| JRX-TECH-009 | Resource & Cancellation Runtime 规范 | 资源与取消机制 |

## 16. 规范总结

Classveil 使用单一 Cargo Workspace 管理所有 Rust 工程。

工程采用核心 Crate 与应用入口分离的组织方式：

- `crates/` 管理核心业务和基础能力。
- `apps/` 管理 Desktop 和 CLI。
- `skills/` 管理 Agent Skill。
- `tests/` 管理跨 Crate 测试资源。
- `docs/` 管理工程规范和架构决策。
- `scripts/` 管理自动化工程任务。
- `packaging/` 管理发布配置。

Workspace 的核心目标是维护清晰的工程边界、统一的依赖管理和稳定的构建流程。

任何工程扩展都必须服从既定架构边界，不得通过无约束地增加 Crate、Feature 或依赖来扩大系统复杂度。