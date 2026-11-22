# WF-003《Rust Toolchain 固定实施方案》

| 属性 | 内容 |
|---|---|
| 产品 | Classveil |
| 工作包 | WF-003 |
| 所属阶段 | M0 — Engineering Foundation |
| 文档编号 | JRX-M0-WF-003 |
| 优先级 | P0 |
| 前置依赖 | WF-001 |
| 交付目标 | 建立统一、可复现的 Rust Toolchain |
| 状态 | Ready |

---

## 1. 实施目标

建立 Classveil 统一 Rust 工具链管理机制，保证：

1. 本地开发环境使用统一 Rust 编译器版本。
2. CI 环境使用相同编译器版本。
3. Rust Edition 保持一致。
4. 格式化和静态检查工具保持一致。
5. Windows、macOS、Linux 使用统一工具链策略。
6. 最低 Rust 兼容版本得到明确管理。
7. 工具链升级具有可追踪性和验证机制。

## 2. Toolchain 管理模型

Classveil 需要区分三个概念。

| 概念 | 配置位置 | 作用 |
|---|---|---|
| Rust Toolchain | rust-toolchain.toml | 固定实际开发和构建使用的工具链 |
| Rust Edition | Cargo.toml | 固定语言 Edition |
| Minimum Supported Rust Version | Cargo.toml | 定义最低支持 Rust 版本 |

三者不能混为一谈。

### 2.1 Rust Toolchain

用于控制实际执行的编译器及其工具组件。

### 2.2 Rust Edition

用于控制语言语义和 Cargo 工程规范。

Classveil 当前采用 Rust 2024 Edition。

### 2.3 MSRV

用于明确项目允许的最低 Rust 版本。

正式发布的 Crate 应当遵循统一 MSRV 策略，不能因为某个 Crate 的开发者使用了更新版本，就默认提高整个产品的最低要求。

## 3. Rust 版本策略

### 3.1 版本选择原则

Rust 版本选择应满足：

- 支持 Rust 2024 Edition。
- 支持 Workspace 所使用的依赖。
- 支持目标操作系统。
- 能够稳定执行 rustfmt 和 Clippy。
- 不依赖未稳定的 Rust 特性。
- 与 CI 环境保持一致。

Rust 2024 Edition 的最低编译器版本为 Rust 1.85.0。

这只是 Edition 的最低要求，不代表 Classveil 的最终 MSRV 必须锁定在 1.85.0。

### 3.2 版本策略

| 项目 | 策略 |
|---|---|
| Edition | 2024 |
| Toolchain Channel | Stable |
| Toolchain Version | 固定到经过验证的具体版本 |
| MSRV | 不低于 1.85.0 |
| Nightly | 默认禁止 |
| Beta | 禁止用于正式构建 |
| 未稳定语言特性 | 默认禁止 |

### 3.3 版本升级原则

Rust Toolchain 升级必须：

1. 检查 Release Notes。
2. 检查依赖兼容性。
3. 执行完整测试。
4. 执行 Clippy。
5. 执行跨平台构建。
6. 检查 MSRV 是否发生变化。
7. 记录升级决策。

禁止在没有验证的情况下自动升级正式构建工具链。

## 4. rust-toolchain.toml

### 4.1 配置文件

工程根目录：

`rust-toolchain.toml`

```toml
[toolchain]
channel = "1.85.0"
components = [
    "rustfmt",
    "clippy"
]
profile = "minimal"
```

说明：

- 此处 `1.85.0` 是符合 Edition 2024 最低版本要求的基线示例。
- 正式采用前应结合实际依赖和目标平台进行验证。
- 如果最终选择更高版本，应同步修改 CI 和开发环境配置。
- 不建议长期使用浮动的 `stable` 作为正式构建版本。

### 4.2 Toolchain 组件

| 组件 | 用途 | 是否必需 |
|---|---|---|
| rustc | Rust 编译器 | 必需 |
| cargo | 构建与依赖管理 | 必需 |
| rustfmt | 代码格式化 | 必需 |
| clippy | 静态质量检查 | 必需 |
| rust-analyzer | IDE 语言服务 | 推荐 |
| rust-src | 标准库源码 | 可选 |
| llvm-tools-preview | 特定分析工具 | 可选 |

开发环境可以额外安装 IDE 组件，但正式 CI 只安装必要组件。

## 5. Cargo MSRV 配置

根目录 `Cargo.toml`：

```toml
[workspace.package]
edition = "2024"
rust-version = "1.85"
```

各成员 Crate：

```toml
[package]
name = "classveil-engine"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
```

### 5.1 MSRV 治理规则

- 所有正式 Workspace Crate 使用统一 MSRV。
- 引入新依赖时检查其最低 Rust 版本。
- 不允许依赖在无评审的情况下提高产品 MSRV。
- MSRV 提升属于工程兼容性决策。
- 每次提升必须记录版本变更原因。

### 5.2 MSRV 验证

建议在 CI 中分别执行：

```bash
cargo +1.85.0 check --workspace
```

以及固定 Toolchain 下的完整质量检查。

注意：如果依赖树中出现不支持 MSRV 的新版本，应锁定兼容版本或经过评审后提升 MSRV，不能直接忽略错误。

## 6. 目标平台管理

### 6.1 V1 目标平台

| 操作系统 | 架构 | Rust Target |
|---|---|---|
| Windows | x86_64 | x86_64-pc-windows-msvc |
| macOS | Apple Silicon | aarch64-apple-darwin |
| macOS | Intel | x86_64-apple-darwin |
| Linux | x86_64 | x86_64-unknown-linux-gnu |

macOS Intel 是否进入正式发布支持矩阵，最终应由产品发布策略确定；工程上可以先保留编译验证能力。

### 6.2 Target 安装

通过 rustup 安装目标：

```bash
rustup target add x86_64-pc-windows-msvc
rustup target add aarch64-apple-darwin
rustup target add x86_64-apple-darwin
rustup target add x86_64-unknown-linux-gnu
```

注意：

Rust Target 安装只提供 Rust 编译目标支持，不代表已经具备完整的原生交叉编译环境。

例如：

- Windows MSVC 目标需要对应的 MSVC Build Tools。
- macOS 目标的构建需要 macOS SDK 和 Xcode Command Line Tools。
- Linux GNU 目标需要匹配的链接器及系统开发依赖。

跨平台正式构建优先使用各自原生 Runner，避免将交叉编译误认为原生平台验证。

## 7. 本地开发环境

### 7.1 环境初始化

```bash
rustup update
rustup component add rustfmt
rustup component add clippy
```

进入 Classveil 根目录：

```bash
rustc --version
cargo --version
rustup show
```

rustup 会根据工程根目录的 `rust-toolchain.toml` 选择指定版本。

### 7.2 IDE 环境

推荐使用支持 rust-analyzer 的 IDE。

IDE 必须使用 Workspace 对应的 Rust Toolchain，不允许独立使用另一套未经验证的编译器配置。

### 7.3 开发环境验证

```bash
cargo fmt --all -- --check

cargo check --workspace

cargo test --workspace

cargo clippy --workspace --all-targets -- -D warnings
```

所有命令均应在干净环境中执行成功。

## 8. CI Toolchain 一致性

CI 必须遵守以下原则：

1. 使用项目根目录的 `rust-toolchain.toml`。
2. 不在 Workflow 中单独指定不同的 Rust 版本。
3. 不使用浮动的 nightly。
4. 不允许开发环境和 CI 环境使用不同的 Edition。
5. MSRV 检查独立于正式 Toolchain 检查。

示例 GitHub Actions 片段：

```yaml
name: Rust Toolchain Validation

on:
  push:
    branches: [main]
  pull_request:

permissions:
  contents: read

jobs:
  toolchain:
    runs-on: ubuntu-latest

    steps:
      - name: Checkout
        uses: actions/checkout@v4

      - name: Install Rust Toolchain
        run: rustup show

      - name: Show Rust Version
        run: rustc --version

      - name: Show Cargo Version
        run: cargo --version

      - name: Check Formatting
        run: cargo fmt --all -- --check

      - name: Check Workspace
        run: cargo check --workspace

      - name: Run Tests
        run: cargo test --workspace

      - name: Run Clippy
        run: cargo clippy --workspace --all-targets -- -D warnings
```

正式使用时还需要结合组织的 GitHub Actions 安全策略固定第三方 Action 的版本或 Commit SHA，并通过独立 CI 工作包建立完整的多平台流水线。

## 9. 工具链升级管理

### 9.1 升级触发条件

- Rust 稳定版发布。
- 当前版本出现安全问题。
- 关键依赖要求更高 Rust 版本。
- 新版编译器显著改善性能。
- 目标平台兼容性要求发生变化。

### 9.2 升级流程

```mermaid
flowchart TD
    A[提出 Toolchain 升级] --> B[检查 Release Notes]
    B --> C[检查依赖兼容性]
    C --> D[更新 Toolchain]
    D --> E[执行单元测试]
    E --> F[执行 Clippy]
    F --> G[执行跨平台构建]
    G --> H{全部通过?}
    H -->|是| I[提交升级变更]
    H -->|否| J[修复或回退]
    J --> D
```

### 9.3 升级记录

建议记录：

| 字段 | 说明 |
|---|---|
| previous_version | 原版本 |
| target_version | 目标版本 |
| upgrade_reason | 升级原因 |
| dependency_impact | 依赖影响 |
| msrv_impact | MSRV 影响 |
| test_result | 测试结果 |
| platform_result | 平台验证结果 |
| decision | 最终决策 |

## 10. Toolchain 质量检查

### 10.1 基础检查

```bash
rustc --version
cargo --version
rustup show

cargo fmt --all -- --check
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

### 10.2 配置一致性检查

- [ ] 所有 Crate 使用 Rust 2024 Edition。
- [ ] Workspace 统一声明 MSRV。
- [ ] rust-toolchain.toml 固定版本。
- [ ] CI 不使用另一套独立 Rust 版本。
- [ ] rustfmt 版本与 Toolchain 一致。
- [ ] Clippy 版本与 Toolchain 一致。
- [ ] 所有目标平台经过验证。

## 11. 交付物

| 编号 | 交付物 | 验收标准 |
|---|---|---|
| D-001 | rust-toolchain.toml | 固定版本 |
| D-002 | Workspace MSRV 配置 | 全部 Crate 一致 |
| D-003 | Toolchain 管理策略 | 文档完成 |
| D-004 | 目标平台清单 | 已确认 |
| D-005 | 本地开发环境说明 | 可复现 |
| D-006 | CI Toolchain 配置 | 版本一致 |
| D-007 | Toolchain 验证记录 | 检查通过 |

## 12. 验收清单

- [ ] Rust Toolchain 具体版本已确认。
- [ ] Rust 2024 Edition 已确认。
- [ ] MSRV 已确认。
- [ ] rustfmt 已安装并验证。
- [ ] Clippy 已安装并验证。
- [ ] Windows Target 已确认。
- [ ] macOS Target 已确认。
- [ ] Linux Target 已确认。
- [ ] 本地开发环境可以自动选择指定 Toolchain。
- [ ] CI 与本地 Toolchain 配置一致。
- [ ] Workspace 编译成功。
- [ ] Workspace 测试成功。
- [ ] Clippy 检查通过。

## 13. 完成条件

WF-003 完成后：

1. Rust Toolchain 版本固定。
2. Edition 和 MSRV 明确。
3. 目标平台明确。
4. 本地和 CI 环境一致。
5. 工具链升级有明确管理机制。
6. 基础编译和静态检查通过。

**完成判定：** 所有开发和 CI 环境可以依据同一份工程配置建立一致的 Rust 工具链。

---

## 14. 后续工作

下一工作包：

**WF-004《Cargo 依赖治理实施方案》**

重点建立：

- Workspace 统一依赖管理。
- 第三方依赖准入规则。
- 版本锁定策略。
- 许可证治理。
- 安全漏洞检查。
- 依赖更新和升级流程。
- 核心引擎第三方依赖边界。