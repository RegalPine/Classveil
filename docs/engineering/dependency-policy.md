# Classveil Cargo 依赖治理策略（WF-004）

依据：WF-004《Cargo 依赖治理实施方案》、JRX-TECH-003。

## 基本原则

1. **最小依赖**：只引入当前确实需要的依赖；不为未来功能提前引入。
2. **集中管理**：共享第三方依赖版本统一在根 `Cargo.toml` `[workspace.dependencies]` 声明；成员 Crate 以 `*.workspace = true` 引用并仅声明自身实际使用的依赖。
3. **锁定版本**：Cargo.lock 纳入版本控制；本地与 CI 检查一律 `--locked`。
4. **可审计**：每个依赖登记于 `dependency-registry.md`（用途/使用位置/许可证/MSRV/安全状态/审批）。
5. **核心自主**：禁止 CFR、Vineflower、Procyon、JD-Core、FernFlower 等第三方反编译器进入正式运行时依赖链；仅允许在独立测试设施（`tests/differential/`）中用于对照研究。

## 依赖分类

| 类别 | 说明 | M0 已引入 |
|---|---|---|
| Core Runtime | 错误、序列化、日志 | thiserror、tracing、serde/serde_json（WF-009） |
| Engine Support | 位操作、数据结构 | （M1 起按需） |
| Application Support | 任务与配置 | （M5 起按需） |
| Infrastructure | 运行时、日志与文件适配 | tracing-subscriber、directories（原持久化类 rusqlite 与文件日志类 tracing-appender 已随 JRX-TECH-010 ADR-012 移除） |
| Presentation | 用户交互 | （clap、gpui） |
| Development | 测试与检查工具 | tempfile；cargo-deny/cargo-audit 为环境工具不入依赖树 |

## Crate 依赖白名单

| Crate | 允许类别 | 禁止 |
|---|---|---|
| Domain | 必要通用基础库 | 数据库、GUI、平台实现 |
| Engine | 算法与通用数据结构 | 外部反编译引擎、GUI |
| Application | 编排、错误、任务支持 | 具体数据库实现 |
| Infrastructure | 存储、日志、文件适配 | 反编译算法 |
| Platform | 操作系统适配 | 领域业务逻辑 |
| CLI | clap（后续）、Application API | 独立业务实现 |
| Desktop | gpui（`=0.2.2`）、futures、rfd、Application API | 独立业务实现 |

## 准入流程

需求确认 → 已有依赖复用评估 → 候选评估（许可证/安全/MSRV/平台/传递依赖规模/维护状态/API 稳定性/替代方案）→ 加入 Workspace → 登记 registry → 测试验证。

## 许可证策略

- 允许：MIT、Apache-2.0、BSD-2-Clause、BSD-3-Clause、ISC。
- 需审查：MPL-2.0、LGPL、Unicode-3.0 等（例外须在 registry 记录理由）。
- 禁止：GPL（除非正式法律审查）、AGPL。
- 自动化：`cargo deny check licenses`（`deny.toml`）。

## 安全治理

- `cargo audit` + `cargo deny check advisories` 互补执行，纳入 CI。
- Critical/High 阻断发布；Medium 评估影响安排修复；Low 记录纳入维护。
- 漏洞处理结合实际调用路径判断，不盲目升级，不为过 CI 忽略公告。

## 来源与供应链

- 仅允许 crates.io 官方 Registry；Git 依赖须固定 revision 并经审查。
- 禁止未知 Registry、未审查 Git 分支、无 Commit 的 Git 依赖。
- 引入带 `build.rs` 的依赖须审查其行为（网络/外部命令/环境变量/写入范围）。
- CI 第三方 Action 固定版本或 Commit SHA。

## Cargo.lock 与升级

- 升级：`cargo update [-p <crate>]` 后必须重跑完整检查与 deny/audit。
- Patch 常规回归；Minor 检查 API；Major 技术评审；Security Fix 按漏洞优先级；MSRV 变化必须评估。
- 不允许无评审的大范围 lock 变更。
- 淘汰条件：停止维护、许可证不合规、不可接受安全风险、被内部实现替代。

## Feature 治理

- Feature 仅用于明确可选能力；禁止用 Feature 隐藏错误依赖或替换自研 Engine。
- 正式支持的 Feature 组合建立独立构建测试（`cargo tree -e features` 审查）。