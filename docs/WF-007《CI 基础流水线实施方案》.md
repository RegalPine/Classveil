# WF-007《CI 基础流水线实施方案》

| 属性 | 内容 |
|---|---|
| 产品 | Classveil |
| 工作包 | WF-007 |
| 所属阶段 | M0 — Engineering Foundation |
| 文档编号 | JRX-M0-WF-007 |
| 优先级 | P0 |
| 前置依赖 | WF-001、WF-002、WF-003、WF-004、WF-005、WF-006 |
| 目标平台 | Windows / macOS / Linux |
| CI 平台 | GitHub Actions |
| 状态 | Ready |

---

## 1. 实施目标

建立统一的持续集成流水线，使 Classveil 每次代码变更都能够经过自动化验证。

具体目标：

1. 自动检查 Rust Workspace。
2. 验证 Toolchain 与 MSRV 约束。
3. 执行 Rustfmt。
4. 执行 Clippy。
5. 执行单元测试和集成测试。
6. 验证 Cargo.lock 一致性。
7. 执行依赖安全与许可证检查。
8. 验证多平台编译能力。
9. 为后续桌面应用和 CLI 发布提供构建基础。
10. 建立 CI 质量门禁。
11. 保留可定位的失败诊断信息。

本工作包只建设 CI 基础，不实现完整 CD、自动发布、自动更新或云端部署。

## 2. CI 设计原则

| 原则 | 要求 |
|---|---|
| Reproducible | 构建过程可重复 |
| Deterministic | 相同输入得到一致的构建行为 |
| Fail Fast | 尽早发现基础问题 |
| Multi-platform | 验证目标平台 |
| Security First | 依赖和供应链安全检查 |
| Quality Gate | 质量检查必须阻断不合格合并 |
| Least Privilege | CI 使用最小必要权限 |
| Local Consistency | 本地检查与 CI 检查保持一致 |
| Observable | 失败信息明确且可追踪 |

## 3. CI 总体架构

### 3.1 流水线结构

```mermaid
flowchart TD
    A[Code Push / Pull Request]
    A --> B[Checkout]
    B --> C[Toolchain Setup]
    C --> D[Dependency Validation]
    D --> E[Formatting]
    E --> F[Clippy]
    F --> G[Workspace Check]
    G --> H[Unit Tests]
    H --> I[Integration Tests]
    I --> J[Security Audit]
    J --> K[Architecture Checks]
    K --> L[Cross-platform Build]
    L --> M[Quality Gate]
    M --> N[CI Passed]
```

### 3.2 Job 划分

| Job | 职责 | 阻断合并 |
|---|---|---|
| setup | 环境准备 | 是 |
| format | Rustfmt | 是 |
| lint | Clippy | 是 |
| check | Workspace 编译 | 是 |
| test | 自动化测试 | 是 |
| dependency | 依赖治理 | 是 |
| security | 安全检查 | 是 |
| architecture | 架构约束检查 | 是 |
| cross-platform | 跨平台编译 | 是 |
| package | 初步打包验证 | 后续阶段启用 |

M0 先实现必要 Job，避免过早建设复杂的发布流水线。

## 4. 触发策略

### 4.1 Pull Request

目标分支：

- main
- develop（如果实际采用该分支）

触发：

- 新建 Pull Request。
- Pull Request 更新。
- 相关代码重新提交。

PR 必须通过基础质量门禁才能合并。

### 4.2 Push

建议触发：

- main 分支。
- develop 分支（如果采用）。
- 其他需要持续验证的集成分支。

### 4.3 手动触发

支持 `workflow_dispatch`，用于：

- 手动运行完整测试。
- 验证特定平台。
- 验证依赖更新。
- 调试 CI 问题。

### 4.4 路径过滤

M0 不建议对核心 CI 使用过于激进的路径过滤。

原因：

Workspace 中的 Manifest、公共接口、构建脚本和配置可能影响多个 Crate。错误的路径过滤会跳过必要检查。

## 5. Rust Toolchain 固定

### 5.1 唯一版本来源

CI 必须使用仓库中的 `rust-toolchain.toml`。

示例：

```toml
[toolchain]
channel = "1.85.0"
profile = "minimal"
components = [
    "rustfmt",
    "clippy"
]
```

该版本仅展示配置格式。正式版本应以 WF-003 的实际验证结果为准。

禁止：

- CI 使用一个版本、本地使用另一个未经验证的版本。
- 使用 `stable` 代替明确的生产 Toolchain 基线。
- 在不同 Job 中隐式安装不同版本。

### 5.2 Toolchain 验证

执行：

```bash
rustc --version
cargo --version
rustup show active-toolchain
```

CI 日志必须输出实际使用的版本。

## 6. Cargo 依赖一致性检查

### 6.1 Cargo.lock

Classveil 应将 Cargo.lock 纳入版本控制。

CI 执行：

```bash
cargo check --workspace --locked
cargo test --workspace --locked
```

`--locked` 保证 CI 不会静默修改依赖锁定文件。

### 6.2 Manifest 检查

检查：

- Workspace dependencies 统一管理。
- 不存在未经批准的依赖版本。
- 不存在重复声明的公共依赖。
- Feature 使用符合依赖治理要求。
- 正式运行时不依赖第三方 Java 反编译引擎。

### 6.3 依赖树

可使用：

```bash
cargo tree --workspace
cargo tree --workspace -d
```

用于发现：

- 重复依赖版本。
- 不必要的依赖。
- 依赖链异常。
- 意外引入的第三方组件。

重复版本不应一律判定失败，应结合实际依赖兼容性判断。

## 7. Rustfmt 检查

执行：

```bash
cargo fmt --all -- --check
```

要求：

- 所有 Rust 代码符合统一格式。
- 不允许 CI 自动修改 PR 代码。
- 格式问题必须由开发者修复后重新提交。

Rustfmt 是阻断性检查。

## 8. Clippy 检查

执行：

```bash
cargo clippy \
  --workspace \
  --all-targets \
  --all-features \
  -- -D warnings
```

检查目标：

- 常见 Rust 代码质量问题。
- 不合理的 API 使用。
- 潜在逻辑错误。
- 无效代码。
- 不必要的复杂表达。

注意：

`--all-features` 只有在所有 Feature 组合均有明确兼容语义时才适用。如果未来出现互斥 Feature，应通过专门的 Feature Matrix 验证，不能假设所有 Feature 可以同时启用。

## 9. Workspace 编译检查

执行：

```bash
cargo check --workspace --locked
```

目的：

- 验证所有 Crate 编译。
- 验证依赖关系。
- 验证公共接口。
- 尽早发现类型和生命周期问题。

建议后续增加：

```bash
cargo check --workspace --all-targets --locked
```

以检查测试和其他目标的编译情况。

## 10. 自动化测试

### 10.1 单元测试

```bash
cargo test --workspace --lib --locked
```

覆盖：

- Domain 规则。
- Engine 基础模型。
- 错误体系。
- 日志上下文。
- Application 服务。
- 基础 Platform Adapter。

### 10.2 集成测试

```bash
cargo test --workspace --tests --locked
```

覆盖：

- Crate 边界集成。
- Application Services。
- Persistence Adapter。
- CLI 参数解析。
- 任务执行基础能力。

### 10.3 文档测试

```bash
cargo test --workspace --doc --locked
```

确保公开 API 示例可运行。

### 10.4 测试失败诊断

CI 必须保留：

- 测试名称。
- 失败断言。
- 错误输出。
- 运行平台。
- Rust Toolchain 版本。

不能只显示一个无上下文的失败状态。

## 11. 依赖安全检查

### 11.1 cargo-audit

用于检查 RustSec Advisory 数据库中的已知安全漏洞。

建议：

```bash
cargo audit
```

发现漏洞后：

1. 确认受影响依赖。
2. 检查实际调用路径。
3. 评估漏洞严重程度。
4. 升级或替换依赖。
5. 对暂时无法修复的情况建立明确风险记录。

不得为了通过 CI 而无条件忽略安全公告。

### 11.2 cargo-deny

建议执行：

```bash
cargo deny check
```

检查：

- Advisories
- Licenses
- Bans
- Sources

配置文件：

```text
deny.toml
```

应根据真实依赖树维护。

### 11.3 安全检查策略

| 检查项 | 策略 |
|---|---|
| 已确认高危漏洞 | 阻断 |
| 已确认严重漏洞 | 阻断 |
| 中低风险漏洞 | 根据实际风险评估 |
| 未批准许可证 | 阻断 |
| 未批准依赖源 | 阻断 |
| 重复依赖 | 检查并评估 |
| 未知许可证 | 不自动放行 |

依赖安全检查失败时必须提供具体依赖和公告信息。

## 12. 架构约束检查

这是 Classveil CI 与普通 Rust 项目的重要区别。

CI 不仅要检查代码质量，还要检查六层架构是否被破坏。

### 12.1 架构边界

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

这是概念依赖关系示意，具体允许的依赖边必须以 JRX-TECH-002 和 JRX-TECH-003 冻结的依赖矩阵为准。

### 12.2 检查内容

| 检查项 | 目标 |
|---|---|
| Domain 独立性 | 不依赖 Infrastructure |
| Engine 独立性 | 不依赖 Presentation |
| Application 边界 | 不依赖具体 GUI |
| Infrastructure 边界 | 不向上层泄漏实现 |
| Platform 边界 | 不承载业务规则 |
| Engine 自研约束 | 不引入第三方反编译引擎作为运行时实现 |

### 12.3 实施方式

M0 建议采用两级检查：

**第一阶段：Cargo 依赖检查**

使用：

```bash
cargo tree --workspace
```

结合 Cargo Metadata 检查不允许的 Crate 依赖。

**第二阶段：架构规则自动化**

建立可执行的架构规则，例如：

```text
Rule: DOMAIN-001
Domain MUST NOT depend on Infrastructure.

Rule: ENGINE-001
Engine MUST NOT depend on Presentation.

Rule: APP-001
Application MUST NOT depend on concrete GUI implementation.

Rule: ENGINE-002
Core Engine MUST NOT depend on third-party decompiler engines.
```

具体检查程序应读取真实 Workspace Crate 清单和依赖矩阵，不应依赖不稳定的 Crate 名称猜测。

M0 可以先通过脚本实现基础检查，暂不建设通用架构规则引擎。

## 13. 多平台编译验证

### 13.1 目标矩阵

建议目标：

| 操作系统 | Target | 说明 |
|---|---|---|
| Windows | x86_64-pc-windows-msvc | Windows x64 |
| macOS | aarch64-apple-darwin | Apple Silicon |
| macOS | x86_64-apple-darwin | Intel Mac，按发布范围决定 |
| Linux | x86_64-unknown-linux-gnu | Linux x64 |

### 13.2 平台验证

原则：

- Windows 使用 Windows Runner。
- macOS 使用 macOS Runner。
- Linux 使用 Linux Runner。
- 不依赖单一平台交叉编译代替全部平台验证。

### 13.3 编译命令

```bash
cargo check --workspace --locked
cargo test --workspace --locked
```

跨平台 Job 应在对应原生 Runner 上执行。

M0 阶段重点验证 Rust Workspace 和 Platform 抽象，不要求所有平台都完成正式安装包制作。

## 14. GitHub Actions 工作流

### 14.1 建议目录

```text
.github/
└── workflows/
    ├── ci.yml
    ├── security.yml
    └── architecture.yml
```

M0 初期也可以先使用单个 `ci.yml`，只有在职责和运行频率确实不同后再拆分。

### 14.2 基础 CI 示例

以下是可执行方向的初始模板，正式使用前需要结合实际 Workspace 和 Toolchain 进行验证。

```yaml
name: Classveil CI

on:
  push:
    branches:
      - main

  pull_request:
    branches:
      - main

  workflow_dispatch:

permissions:
  contents: read

concurrency:
  group: classveil-ci-${{ github.ref }}
  cancel-in-progress: true

jobs:
  quality:
    name: Quality Checks
    runs-on: ubuntu-latest

    steps:
      - name: Checkout
        uses: actions/checkout@v4

      - name: Install Rust
        uses: dtolnay/rust-toolchain@master
        with:
          toolchain: 1.85.0
          components: rustfmt, clippy

      - name: Verify Toolchain
        run: |
          rustc --version
          cargo --version

      - name: Format
        run: cargo fmt --all -- --check

      - name: Clippy
        run: |
          cargo clippy \
            --workspace \
            --all-targets \
            -- -D warnings

      - name: Check
        run: cargo check --workspace --locked

      - name: Test
        run: cargo test --workspace --locked

      - name: Documentation Tests
        run: cargo test --workspace --doc --locked

  cross-platform:
    name: Cross Platform Check

    strategy:
      fail-fast: false
      matrix:
        include:
          - os: ubuntu-latest
            target: x86_64-unknown-linux-gnu

          - os: windows-latest
            target: x86_64-pc-windows-msvc

          - os: macos-latest
            target: aarch64-apple-darwin

    runs-on: ${{ matrix.os }}

    steps:
      - name: Checkout
        uses: actions/checkout@v4

      - name: Install Rust
        uses: dtolnay/rust-toolchain@master
        with:
          toolchain: 1.85.0
          targets: ${{ matrix.target }}

      - name: Build
        run: cargo check --workspace --target ${{ matrix.target }} --locked
```

重要说明：

1. `1.85.0` 只是示例，必须替换为 WF-003 最终冻结的 Toolchain。
2. Action 的版本必须按供应链策略固定；正式环境优先使用经过审查的完整 Commit SHA。
3. 示例中的 macOS Runner 需要确认实际架构与 target 一致。
4. Linux、Windows、macOS 应在原生 Runner 上验证。
5. 后续引入 SQLite、GUI 和平台相关依赖后，需要重新验证系统依赖。（M7 已复验：渲染后端 gpui 使三个 ubuntu Job 必须安装 `pkg-config libfreetype-dev libfontconfig-dev`，判据是依赖图的 `links=` 字段，见 JRX-TECH-019 §10.3.1。）
6. PR 来自 Fork 时，不能向不可信工作流暴露 Secrets。

## 15. CI 缓存策略

### 15.1 缓存目标

可以缓存：

- Cargo registry。
- Cargo git index。
- Cargo build artifacts。

### 15.2 缓存原则

- 缓存不能改变构建结果。
- 缓存失效不能导致构建失败。
- Cache Key 必须包含 Toolchain 和依赖锁文件相关信息。
- 不同平台的编译产物不能无条件混用。
- 不缓存敏感凭证。

缓存是性能优化，不是构建正确性的基础。

## 16. 安全与权限

### 16.1 最小权限

默认：

```yaml
permissions:
  contents: read
```

只有确实需要时才开放：

- Pull Request 写权限。
- Packages 发布权限。
- Release 创建权限。

M0 不需要为普通 CI 授予写入仓库的权限。

### 16.2 不可信代码

对于外部 Fork PR：

- 不执行具有敏感权限的发布任务。
- 不开放 Secrets。
- 不允许不可信代码直接触发具有写权限的工作流。
- 不在 CI 中执行目标 Java 程序。

Classveil 的反编译引擎应保持静态分析边界。

## 17. 本地与 CI 一致性

建议提供统一本地检查脚本：

```text
scripts/
├── check.sh
├── check.ps1
└── architecture-check.py
```

`check.sh` 示例：

```bash
#!/usr/bin/env bash

set -euo pipefail

cargo fmt --all -- --check

cargo clippy \
  --workspace \
  --all-targets \
  -- -D warnings

cargo check --workspace --locked

cargo test --workspace --locked

cargo test --workspace --doc --locked
```

Windows 提供等价 PowerShell 脚本。

目标是开发者在本地可以执行与 CI 基础质量门禁一致的检查。

## 18. 质量门禁

### 18.1 必须通过

| 检查 | PR 合并要求 |
|---|---|
| Rustfmt | 必须通过 |
| Clippy | 必须通过 |
| Workspace Check | 必须通过 |
| Unit Tests | 必须通过 |
| Integration Tests | 必须通过 |
| Dependency Lock | 必须通过 |
| Security Policy | 必须通过 |
| Architecture Rules | 必须通过 |
| Target Build | 必须通过 |

### 18.2 失败处理

失败时必须：

1. 标识失败 Job。
2. 输出具体错误。
3. 保留必要日志。
4. 提供失败步骤。
5. 不允许静默跳过必要质量门禁。

### 18.3 临时例外

确实需要临时豁免时，应记录：

- 规则编号。
- 豁免原因。
- 风险说明。
- 责任人。
- 到期时间。
- 恢复计划。

不得通过永久关闭检查来消除 CI 失败。

## 19. CI 执行阶段

| 阶段 | 内容 | 完成标准 |
|---|---|---|
| CI-01 | GitHub Actions 基础配置 | 工作流可以触发 |
| CI-02 | Toolchain 固定 | 版本一致 |
| CI-03 | Rustfmt | 检查通过 |
| CI-04 | Clippy | 检查通过 |
| CI-05 | Workspace Check | 编译通过 |
| CI-06 | Tests | 测试通过 |
| CI-07 | Dependency Audit | 依赖检查通过 |
| CI-08 | Architecture Check | 架构规则通过 |
| CI-09 | Cross-platform | 目标平台构建通过 |
| CI-10 | Quality Gate | 所有必要 Job 成功 |

## 20. 测试与验证

### 20.1 正常场景

- [ ] 正常 Push 可以触发 CI。
- [ ] PR 更新可以触发 CI。
- [ ] 手动触发正常。
- [ ] 所有 Job 能够正确执行。
- [ ] 通过后可以作为 Branch Protection 的 Required Checks。

### 20.2 异常场景

- [ ] Rustfmt 失败能够阻断。
- [ ] Clippy 失败能够阻断。
- [ ] 测试失败能够阻断。
- [ ] Cargo.lock 不一致能够被发现。
- [ ] 不允许的依赖能够被发现。
- [ ] 架构违规能够被发现。
- [ ] 跨平台编译失败能够被发现。

### 20.3 安全场景

- [ ] Fork PR 不获得敏感 Secrets。
- [ ] 普通 CI 使用只读权限。
- [ ] Action 版本经过审查。
- [ ] 不执行不可信 Java 程序。
- [ ] CI 日志不泄漏敏感信息。

## 21. 交付物

| 编号 | 交付物 | 说明 |
|---|---|---|
| D-001 | CI Workflow | GitHub Actions 配置 |
| D-002 | Toolchain Integration | Rust Toolchain 集成 |
| D-003 | Quality Checks | 格式、Lint、编译检查 |
| D-004 | Test Pipeline | 自动化测试流水线 |
| D-005 | Dependency Audit | 依赖安全检查 |
| D-006 | Architecture Check | 架构约束检查 |
| D-007 | Platform Matrix | 多平台编译验证 |
| D-008 | Local Check Scripts | 本地检查脚本 |
| D-009 | CI Documentation | CI 使用说明 |

## 22. 完成条件

WF-007 完成后：

1. GitHub Actions 基础流水线正常工作。
2. Toolchain 版本固定。
3. Rustfmt 和 Clippy 检查自动执行。
4. Workspace 编译和测试自动执行。
5. Cargo.lock 一致性得到保障。
6. 依赖安全检查接入。
7. 基础架构约束检查接入。
8. Windows、macOS、Linux 目标编译得到验证。
9. CI 质量门禁可以阻止不合格代码合并。
10. 本地与 CI 具备一致的基础检查流程。

**完成判定：** Classveil 已具备持续验证工程质量的基础设施，可以在后续 M1 开发过程中持续使用。

---

## 23. 后续工作

下一工作包：

**WF-008《Platform 基础抽象实施方案》**

主要建设：

- 操作系统能力抽象。
- 文件系统与路径处理。
- 应用目录解析。
- 平台信息识别。
- 环境变量访问边界。
- 进程与系统能力边界。
- Windows/macOS/Linux 差异隔离。
- Platform Adapter 与 Infrastructure 集成。