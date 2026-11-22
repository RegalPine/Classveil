# M0 工程基础验收报告（M0 Acceptance Report）

依据：JRX-M0-ACCEPT-001《M0 工程基础总体验收与实施准备规范》。
本报告记录真实执行结果；Not Run / Blocked 不标记为 Passed。

## 1. 验收环境

| 字段 | 值 |
|---|---|
| 日期 | 2026-11-22 |
| 环境 | macOS 26.6.2，Apple Silicon（aarch64-apple-darwin） |
| Toolchain | rustc 1.99.1 (58cf8f9c3 2026-10-13)，由 rust-toolchain.toml 固定 |
| MSRV 验证工具链 | 1.88.0（本地安装并验证） |
| 验收代码提交 | 9bcad43（WF-009）及本报告提交 |
| 依赖检查工具 | cargo-deny 0.20.2、cargo-audit 0.22.2 |

## 2. 工作包完成记录

| 工作包 | 提交 | 状态 | 说明 |
|---|---|---|---|
| WF-001 Workspace 初始化 | 5e225ab | Verified（本地） | 7 成员冻结结构，构建/测试/fmt/clippy 通过 |
| WF-002 Crate 边界 | 5e225ab | Verified（本地） | 冻结依赖矩阵 + architecture-check.py PASS |
| WF-003 Toolchain 固定 | 5e225ab / 84e1f6d | Verified（本地） | 1.99.1 固定；MSRV 1.88（变更已记录） |
| WF-004 依赖治理 | 84e1f6d | Verified（本地） | deny.toml + registry + policy；deny/audit 通过 |
| WF-005 错误体系 | ff8cd02 | Verified | 分层错误 + 稳定编码 + 错误链测试 |
| WF-006 Logging | f92e218 | Verified | tracing 体系、双入口统一初始化、降级策略 |
| WF-007 CI | a2a8560 | Implemented；远程运行 Not Run | workflow 语法验证 + 本地等价门禁全通过；待远端仓库触发 |
| WF-008 Platform | 6f4710f | Verified（macOS 本地） | 六类目录/文件系统/环境/能力检测；Windows/Linux 待 CI |
| WF-009 BuildInfo | 9bcad43 | Verified | 双入口一致、JSON 合法、git 缺失可构建 |

## 3. 验收矩阵执行结果（M0-ACCEPT-001 §8）

| 编号 | 验收项 | 命令/方法 | 实际结果 | 状态 |
|---|---|---|---|---|
| M0-AT-001 | Workspace | `cargo metadata --locked --format-version 1` | exit 0，7 成员完整 | Passed |
| M0-AT-002 | Crate 边界 | `python3 scripts/architecture-check.py` | 9 条内部依赖边全部合法，无循环，RESULT: PASS | Passed |
| M0-AT-003 | Toolchain | `rustup show active-toolchain`；CI 配置核对 | 1.99.1 由 rust-toolchain.toml 唯一来源；CI 使用同一文件 | Passed（本地） |
| M0-AT-004 | Cargo 依赖 | `cargo deny --offline check`；`cargo audit --no-fetch` | advisories/bans/licenses/sources 全 ok；0 漏洞（58 crate） | Passed |
| M0-AT-005 | Error System | `cargo test --workspace --locked` | 编码稳定/错误链/转换方向/取消超时语义/用户映射测试通过 | Passed |
| M0-AT-006 | Logging | 单元 + tests/bootstrap.rs 集成测试 | 初始化/重复拒绝/文件写入/task_id 关联/降级测试通过 | Passed |
| M0-AT-007 | CI | YAML 语法验证 + scripts/check.sh 等价执行 | 本地全门禁 exit 0；GitHub Actions 远程运行需远端仓库 | Blocked（待远端） |
| M0-AT-008 | Platform | macOS 本地单元/集成测试 | 目录/文件系统/环境/能力/Unicode/错误源测试通过 | Passed（macOS）；Windows/Linux Not Run |
| M0-AT-009 | BuildInfo | 单元测试 + CLI/Desktop 二进制契约测试 | 版本一致、target 正确、JSON 合法、无敏感路径、双入口一致 | Passed |
| M0-AT-010 | Overall | scripts/check.sh + deny + audit + MSRV check | 全部 exit 0；45 测试通过；MSRV 1.88.0 check 通过 | Passed（本地范围） |

## 4. 质量门禁证据

| 门禁 | 命令 | 结果 |
|---|---|---|
| Build | `cargo check --workspace --locked` | Finished，exit 0 |
| Format | `cargo fmt --all -- --check` | exit 0 |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` | exit 0 |
| Test | `cargo test --workspace --locked` | 45 passed / 0 failed |
| Doc | `cargo test --workspace --doc --locked`；`cargo doc --workspace --no-deps --locked` | exit 0 |
| Dependency | `cargo deny --offline check` | advisories ok, bans ok, licenses ok, sources ok |
| Security | `cargo audit --no-fetch` | 0 vulnerabilities |
| Architecture | `scripts/architecture-check.py` | PASS |
| MSRV | `cargo +1.88.0 check --workspace --locked` | Finished，exit 0 |
| Platform（macOS） | 原生本地执行 | Passed |
| Platform（Windows/Linux） | 需原生 Runner | Not Run（CI 待远端触发） |

## 5. 关键工程决策记录

| 决策 | 结论 | 依据 |
|---|---|---|
| Workspace 目录命名 | 采用 TECH-002 冻结名（crates/classveil-*），不采用 WF-001 草案目录 | M0-ACCEPT-001 §4.1 |
| 组合根落点 | Infrastructure 公开 bootstrap::ApplicationContext 唯一装配入口；CLI/Desktop 不直接依赖 Platform | TECH-003 §4.2/4.3 |
| 错误编码落点 | 各层自持 code()，集中登记 docs/engineering/error-codes.md；不设跨层共享错误 Crate | Engine/Domain 互相独立 |
| MSRV 1.85 → 1.88 | time 0.3.45 中危漏洞（RUSTSEC-2026-0009）修复版要求 1.88；修复优先于忽略 | WF-003 §5.1、WF-004 §9.3 |
| 许可证例外 | Unicode-3.0（unicode-ident）全局允许；MPL-2.0（option-ext）按 crate 限定例外 | dependency-registry.md |
| BuildInfo/Logging 归属 | Infrastructure（build.rs + logging 模块） | TECH-016、冻结 Crate 清单 |

## 6. 已知问题清单

| 编号 | 问题 | 影响 | 处理计划 |
|---|---|---|---|
| KI-001 | GitHub 远端仓库未配置，CI 未实际远程运行 | M0-AT-007 与 Windows/Linux 平台验证阻塞 | 用户创建远端并推送后触发 CI；Branch Protection 设置 Required Checks |
| KI-002 | 本地网络访问 github.com 不稳定，advisory 数据库使用本地缓存（--offline/--no-fetch） | 审计数据库可能略旧 | CI 环境在线拉取最新 advisory-db 复核 |
| KI-003 | 用户全局 ~/.cargo/config 弃用警告 | 仅提示，不影响构建 | 用户环境事项，不在本工程范围 |
| KI-004 | macOS Intel（x86_64-apple-darwin）未验证 | 发布矩阵待定 | 按 JRX-TECH-019 发布决策，CI 可补充 |

## 7. Exit Criteria 核对（M0-ACCEPT-001 §10）

- [x] Workspace 结构冻结、Crate 职责明确、依赖矩阵核实、Composition Root 明确、骨架建立
- [x] Toolchain 冻结、Edition/MSRV 确定、Workspace 依赖管理配置、Cargo.lock 提交、准入策略启用
- [x] 统一错误体系 / Logging / Platform / BuildInfo 实现，CLI 与 Desktop 版本来源一致
- [x] Formatting / Clippy / 测试 / 依赖安全 / 文档构建检查通过（本地）
- [ ] CI 基础流水线远程运行（Blocked：KI-001）
- [ ] 跨平台基础编译三平台全通过（macOS Passed；Windows/Linux Not Run：KI-001）
- [x] 验收记录完整、已知问题清单建立、工程初始化说明形成（README + docs/engineering/*）

## 8. 结论与 M1 准入

**M0 本地实施与验证完成（Implemented + Verified local）。** 核心工程基础全部就绪：
冻结 Workspace、可验证架构边界、固定工具链、依赖治理、统一错误/日志/平台/构建元数据、
45 项自动化测试与全量本地质量门禁通过。

**M0 正式 Accepted 的剩余条件**：远端 CI 运行成功（含 Windows/Linux 原生 Runner 编译与测试）。
该条件不阻塞 M1 开发启动（M1 开发环境已可直接复用），但必须在 M1 验收前补齐 CI 证据。

**M1 准入结论：有条件通过（Conditional Go）** —— 可启动 M1 Java Class Foundation；
KI-001 关闭后 M0 转为正式 Accepted。