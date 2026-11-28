# WF-001《Rust Workspace 初始化实施方案》

| 属性 | 内容 |
|---|---|
| 产品 | Classveil |
| 工作包 | WF-001 |
| 所属阶段 | M0 — Engineering Foundation |
| 文档编号 | JRX-M0-WF-001 |
| 优先级 | P0 |
| 前置依赖 | 无 |
| 交付目标 | 可编译的 Rust Workspace 工程骨架 |
| 状态 | Ready |

---

## 1. 实施目标

建立 Classveil 的 Rust 工程根目录和 Workspace，使后续所有模块可以在统一工程中开发、测试和构建。

本工作包只建立工程骨架，不实现具体业务逻辑，也不在此阶段引入反编译算法。

完成后应具备：

- 统一 Cargo Workspace。
- 统一 package 基础元数据。
- 统一 Rust Edition。
- 统一工程目录。
- 各基础 Crate 的最小编译入口。
- Desktop、CLI 的最小应用入口。
- 可执行的 Workspace 构建和测试命令。

## 2. Workspace 结构

### 2.1 目标目录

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
│
├── crates/
│   ├── domain/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       └── lib.rs
│   │
│   ├── engine/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       └── lib.rs
│   │
│   ├── application/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       └── lib.rs
│   │
│   ├── infrastructure/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       └── lib.rs
│   │
│   └── platform/
│       ├── Cargo.toml
│       └── src/
│           └── lib.rs
│
├── apps/
│   ├── cli/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       └── main.rs
│   │
│   └── desktop/
│       ├── Cargo.toml
│       └── src/
│           └── main.rs
│
├── skills/
│   └── classveil-java-analysis/
│
├── docs/
│
└── tests/
```

说明：

1. `domain`、`engine`、`application`、`infrastructure`、`platform` 是当前工程骨架的职责占位。
2. 以上 Crate 名称和数量需要在实际创建前与 JRX-TECH-002、JRX-TECH-003 的冻结定义核对。
3. 不预设 `shared` Crate，避免形成无边界的公共模块。
4. Skill 是独立的文件型交付物，不作为 Rust Crate。
5. Desktop 暂不引入 egui/eframe，GUI 实现在后续工作包实施。
6. `tests/` 作为后续集成测试的预留目录，不需要为了占位而加入虚构业务测试。

## 3. 根 Cargo.toml

在项目根目录创建 `Cargo.toml`。

```toml
[workspace]
resolver = "3"
members = [
    "crates/domain",
    "crates/engine",
    "crates/application",
    "crates/infrastructure",
    "crates/platform",
    "apps/cli",
    "apps/desktop",
]

[workspace.package]
version = "0.1.0"
edition = "2024"
rust-version = "1.85"
license = "Apache-2.0"

[workspace.lints.rust]
unsafe_code = "forbid"

[workspace.lints.clippy]
all = "warn"

[profile.dev]
debug = 1

[profile.release]
lto = "thin"
codegen-units = 1
strip = true
```

设计说明：

- `resolver = "3"`：使用 Rust Edition 2024 对应的依赖解析器。
- `workspace.package`：集中管理版本、Edition、最低 Rust 版本和许可证。
- `unsafe_code = "forbid"`：默认禁止不安全 Rust 代码。
- `clippy all = "warn"`：建立基础静态检查规则。
- Release Profile：采用 Thin LTO 和单代码生成单元，初步兼顾优化质量与构建成本。

`rust-version` 是最低兼容版本，不等同于实际构建使用的 Rust Toolchain 版本。

## 4. Toolchain 配置

创建 `rust-toolchain.toml`：

```toml
[toolchain]
channel = "stable"
components = [
    "rustfmt",
    "clippy"
]
profile = "minimal"
```

当前先使用 stable 通道建立环境。

正式进入团队持续开发前，应记录经过验证的具体 Rust 版本，并将 `channel` 固定为具体版本号，避免不同开发环境使用不同编译器版本。

## 5. Rust 格式化配置

创建 `rustfmt.toml`：

```toml
edition = "2024"
max_width = 100
use_small_heuristics = "Default"
```

创建 `clippy.toml`：

```toml
msrv = "1.85"
```

说明：后续如发现特定代码风格规则影响可读性，应在工程评审后统一调整，不应由各 Crate 自行维护格式配置。

## 6. Crate Manifest

各 Crate 统一继承 Workspace 元数据和 Lint 配置。

### 6.1 Domain

`crates/domain/Cargo.toml`

```toml
[package]
name = "classveil-domain"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true

[dependencies]

[lints]
workspace = true
```

`crates/domain/src/lib.rs`

```rust
//! Classveil Domain
//!
//! Contains domain concepts, invariants and domain-level abstractions.

#![forbid(unsafe_code)]
```

### 6.2 Engine

`crates/engine/Cargo.toml`

```toml
[package]
name = "classveil-engine"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true

[dependencies]

[lints]
workspace = true
```

`crates/engine/src/lib.rs`

```rust
//! Classveil Core Engine
//!
//! Provides the foundation for Java program analysis and
//! source reconstruction capabilities.

#![forbid(unsafe_code)]
```

### 6.3 Application

`crates/application/Cargo.toml`

```toml
[package]
name = "classveil-application"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true

[dependencies]

[lints]
workspace = true
```

`crates/application/src/lib.rs`

```rust
//! Classveil Application Services
//!
//! Coordinates application use cases and execution workflows.

#![forbid(unsafe_code)]
```

### 6.4 Infrastructure

`crates/infrastructure/Cargo.toml`

```toml
[package]
name = "classveil-infrastructure"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true

[dependencies]

[lints]
workspace = true
```

`crates/infrastructure/src/lib.rs`

```rust
//! Classveil Infrastructure
//!
//! Contains infrastructure adapters and external resource integrations.

#![forbid(unsafe_code)]
```

### 6.5 Platform

`crates/platform/Cargo.toml`

```toml
[package]
name = "classveil-platform"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true

[dependencies]

[lints]
workspace = true
```

`crates/platform/src/lib.rs`

```rust
//! Classveil Platform Abstraction
//!
//! Provides operating-system-specific capabilities behind stable interfaces.

#![forbid(unsafe_code)]
```

## 7. Application Crate

### 7.1 CLI

`apps/cli/Cargo.toml`

```toml
[package]
name = "classveil-cli"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true

[[bin]]
name = "classveil"
path = "src/main.rs"

[dependencies]

[lints]
workspace = true
```

`apps/cli/src/main.rs`

```rust
fn main() {
    println!("Classveil CLI - Java Reverse Engineering Workbench");
}
```

本阶段只验证 CLI 应用入口，不引入 clap。命令体系在后续 CLI 实施任务中建立。

### 7.2 Desktop

`apps/desktop/Cargo.toml`

```toml
[package]
name = "classveil-desktop"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true

[[bin]]
name = "classveil-desktop"
path = "src/main.rs"

[dependencies]

[lints]
workspace = true
```

`apps/desktop/src/main.rs`

```rust
fn main() {
    println!("Classveil Desktop - Java Reverse Engineering Workbench");
}
```

本阶段不引入 eframe、egui 或其他 GUI 依赖，避免将 GUI 初始化和产品界面建设提前到 M0。

## 8. 基础工程文件

### 8.1 .gitignore

```gitignore
/target/
**/*.rs.bk

# IDE
.idea/
.vscode/
*.swp
*.swo

# OS
.DS_Store
Thumbs.db

# Local environment
.env
.env.*
!.env.example

# Local logs
*.log

# Temporary files
.tmp/
temp/
```

### 8.2 README.md

```markdown
# Classveil

Java Reverse Engineering & Decompilation Workbench.

Classveil is a local-first Java reverse engineering
and decompilation workbench built with Rust.

## Components

- Classveil Desktop
- Classveil CLI
- Classveil Core Engine
- Classveil Agent Skill

## Technology

- Rust
- egui / eframe（M7 起改为 gpui，见 JRX-TECH-013 ADR-013）
- clap
- SQLite

## Development

### Check

cargo check --workspace

### Test

cargo test --workspace

### Format

cargo fmt --all -- --check

### Lint

cargo clippy --workspace --all-targets -- -D warnings

## Architecture

See the JRX architecture specifications in `docs/`.
```

### 8.3 LICENSE

如果项目最终采用 Apache License 2.0，应在工程根目录放置完整 Apache-2.0 许可证文本，而不是只写许可证名称。

正式确认许可证前，`license.workspace` 的值应与实际许可证保持一致。

## 9. Workspace 初始化命令

### 9.1 创建工程目录

```bash
mkdir classveil
cd classveil

mkdir -p crates/domain/src
mkdir -p crates/engine/src
mkdir -p crates/application/src
mkdir -p crates/infrastructure/src
mkdir -p crates/platform/src

mkdir -p apps/cli/src
mkdir -p apps/desktop/src

mkdir -p skills/classveil-java-analysis
mkdir -p docs
mkdir -p tests
```

### 9.2 初始化 Git

```bash
git init
```

### 9.3 验证 Rust 环境

```bash
rustc --version
cargo --version

rustup component add rustfmt
rustup component add clippy
```

### 9.4 验证 Workspace

```bash
cargo metadata --no-deps --format-version 1

cargo check --workspace

cargo test --workspace

cargo fmt --all -- --check

cargo clippy --workspace --all-targets -- -D warnings
```

### 9.5 生成锁文件

```bash
cargo generate-lockfile
```

将 `Cargo.lock` 提交到 Git 仓库。

## 10. Workspace 构建验证

M0 阶段至少完成以下验证：

| 编号 | 命令 | 预期结果 |
|---|---|---|
| V-001 | `cargo metadata --no-deps` | 成功 |
| V-002 | `cargo check --workspace` | 成功 |
| V-003 | `cargo test --workspace` | 成功 |
| V-004 | `cargo fmt --all -- --check` | 成功 |
| V-005 | `cargo clippy --workspace --all-targets -- -D warnings` | 成功 |
| V-006 | `cargo build --workspace` | 成功 |

## 11. 架构约束

本次初始化必须遵守以下约束：

1. 不允许在 Engine 中引用 Desktop 或 CLI。
2. 不允许在 Domain 中引用 Infrastructure。
3. 不允许通过全局公共 Crate 绕过架构边界。
4. 不允许在各 Crate 内重复声明 Workspace 统一配置。
5. 不允许把反编译算法直接放进 Application。
6. 不允许将 Agent Skill 实现为一个必须常驻运行的服务。
7. 不允许在 M0 引入 Java 运行环境依赖。
8. 不允许在 M0 引入非必要的第三方反编译引擎依赖。

本工作包只创建结构，不提前锁定尚未实施的具体模块 API。

## 12. 交付物清单

| 编号 | 交付物 | 验收 |
|---|---|---|
| D-001 | 根 Cargo.toml | 已提交 |
| D-002 | Workspace Crate 骨架 | 已提交 |
| D-003 | CLI 最小入口 | 已提交 |
| D-004 | Desktop 最小入口 | 已提交 |
| D-005 | rust-toolchain.toml | 已提交 |
| D-006 | rustfmt.toml | 已提交 |
| D-007 | clippy.toml | 已提交 |
| D-008 | README.md | 已提交 |
| D-009 | .gitignore | 已提交 |
| D-010 | Cargo.lock | 已提交 |
| D-011 | Workspace 验证记录 | 已完成 |

## 13. WF-001 验收清单

- [ ] 工程根目录创建完成。
- [ ] Workspace 配置完成。
- [ ] Crate 目录创建完成。
- [ ] 各 Crate Manifest 创建完成。
- [ ] CLI 入口创建完成。
- [ ] Desktop 入口创建完成。
- [ ] Rust Toolchain 配置完成。
- [ ] 格式化配置完成。
- [ ] Clippy 配置完成。
- [ ] README 创建完成。
- [ ] LICENSE 已确认并放置。
- [ ] Cargo.lock 已生成。
- [ ] Workspace 检查通过。
- [ ] Workspace 测试通过。
- [ ] Workspace 格式检查通过。
- [ ] Workspace Clippy 检查通过。

**完成判定：** 所有必要工程文件已提交，且基础构建、测试和静态检查均通过。

---

## 14. 后续工作

WF-001 完成后，进入：

**WF-002《Crate 边界建立》**

重点工作：

- 核对 JRX-TECH-002 的最终 Workspace 成员。
- 核对 JRX-TECH-003 的 Crate 职责。
- 确定各 Crate 的正式名称。
- 建立正式依赖方向。
- 建立架构边界验证机制。
- 确保 Application、Domain、Engine、Infrastructure、Platform 之间不存在职责混淆。

WF-002 完成前，不应将本方案中的占位 Crate 视为最终冻结的工程模块清单。