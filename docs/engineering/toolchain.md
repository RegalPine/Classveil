# Classveil Toolchain 管理策略（WF-003）

依据：WF-003《Rust Toolchain 固定实施方案》、JRX-M0-ACCEPT-001 §4.4。

## 冻结基线

| 项目 | 值 | 配置位置 |
|---|---|---|
| Toolchain | 1.99.1（stable，2026-10-13 构建，本地验证通过） | `rust-toolchain.toml` |
| Edition | 2024 | 根 `Cargo.toml` `[workspace.package]` |
| MSRV | 1.89（初始 1.85；1.88 因 time 安全修复，1.89 因 rusqlite 0.41.1，见变更记录） | 根 `Cargo.toml` `rust-version` + `clippy.toml` |
| 组件 | rustfmt、clippy（profile minimal） | `rust-toolchain.toml` |
| Nightly/Beta | 禁止用于正式构建 | — |

三个概念严格区分：Toolchain 是实际构建编译器；Edition 是语言语义；MSRV 是产品最低兼容版本。

## 目标平台

| 操作系统 | 架构 | Target Triple | M0 验证方式 |
|---|---|---|---|
| Windows | x86_64 | `x86_64-pc-windows-msvc` | CI 原生 Runner |
| macOS | Apple Silicon | `aarch64-apple-darwin` | 本地 + CI 原生 Runner |
| macOS | Intel | `x86_64-apple-darwin` | 保留编译能力，发布矩阵按 JRX-TECH-019 决策 |
| Linux | x86_64 | `x86_64-unknown-linux-gnu` | CI 原生 Runner |

跨平台正式构建使用各自原生 Runner，不以交叉编译替代原生验证。

## 本地环境初始化

```bash
rustup install 1.99.1   # 或进入工程目录由 rust-toolchain.toml 自动选择
rustup show active-toolchain
cargo fmt --all -- --check
cargo check --workspace --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets -- -D warnings
```

IDE 必须使用工程 Toolchain（rust-analyzer 跟随 rust-toolchain.toml）。

## CI 一致性

- CI 唯一版本来源为仓库 `rust-toolchain.toml`（`rustup show` 自动安装）。
- MSRV 检查独立 Job：`cargo +1.89.0 check --workspace --locked`。
- 禁止 Workflow 中另行指定浮动 stable/nightly。

## MSRV 治理

- 所有 Workspace Crate 统一继承 MSRV。
- 引入新依赖必须核查其 MSRV；依赖不兼容当前 MSRV 时锁定兼容版本，或经评审后提升 MSRV 并记录原因。
- MSRV 提升属于工程兼容性决策，不得静默发生。

## 升级流程

1. 检查 Release Notes 与依赖兼容性。
2. 更新 `rust-toolchain.toml`。
3. 执行完整测试、Clippy、跨平台构建、MSRV 检查。
4. 记录升级决策（原版本/目标版本/原因/依赖影响/MSRV 影响/测试与平台结果）。
5. 全部通过后提交；失败则修复或回退。

## 升级记录

| 日期 | 原版本 | 目标版本 | 原因 | 结果 |
|---|---|---|---|---|
| 2026-11-22 | （初始化） | 1.99.1 | M0 基线冻结，本地 stable 验证 | Workspace 构建/测试/fmt/clippy 通过 |

## MSRV 变更记录

| 日期 | 原 MSRV | 新 MSRV | 原因 | 审批 |
|---|---|---|---|---|
| 2026-12-01 | 1.89 | 1.89（未变） | rusqlite（上一行记录的唯一 >1.88 需求方）已随 JRX-TECH-010 ADR-012 退出锁文件，理论上 1.88 可能重新可行；但本次未重跑 `cargo metadata` 全图最小值实测，gpui 0.2.2 仍无 `rust-version` 声明可静态证实，因此不降线，`rust-version = "1.89"` 与 `clippy.toml` `msrv = "1.88"` 的差异仍由 `msrv` Job 统一处置 | 持久化代码移除评审（2026-12-01） |
| 2026-11-28 | 1.88 | 1.89 | rusqlite 0.41.1 声明 `rust-version = 1.89.0`，使 `msrv` Job 在桌面渲染层迁移之前就已红灯；同时桌面新渲染后端 gpui 0.2.2 不声明 `rust-version`，其 1.88 兼容性无法静态证实。取 `cargo metadata` 全图（771 包）实测：唯一高于 1.88 的需求就是 rusqlite 的 1.89.0，gpui 依赖树未抬高任何需求，因此 1.89 是满足全部依赖的最小值。经评审抬线（gpui 计划 R1 决策项）；`rustup toolchain install 1.89.0` 由 CI 执行，开发机未装该 toolchain 且无外网，故 1.89 的精确编译验证只在 `msrv` Job 完成 |
| 2026-11-22 | 1.85 | 1.88 | time 0.3.45 存在中危 DoS 漏洞（RUSTSEC-2026-0009），修复版 ≥0.3.47 要求 Rust 1.88；选择修复漏洞而非忽略风险 | M0 实施评审（WF-006） |