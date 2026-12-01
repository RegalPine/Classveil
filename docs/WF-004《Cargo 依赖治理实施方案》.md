# WF-004《Cargo 依赖治理实施方案》

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：本方案中的 `rusqlite`（连同 `libsqlite3-sys` /
> `hashlink`）与 `tracing-appender` 已退出锁文件，因此“Infrastructure | 持久化与存储 | SQLite”
> 分类行与“后续：rusqlite、SQLite 持久化实施时引入”条目已失效；相关 MSRV 抬高依据见
> `docs/engineering/toolchain.md` 变更记录与 `dependency-registry.md` 的“已移除的运行时依赖”表。
> 其余治理规则（deny.toml、workspace 集中声明、分类目录）仍有效。

| 属性 | 内容 |
|---|---|
| 产品 | Classveil |
| 工作包 | WF-004 |
| 所属阶段 | M0 — Engineering Foundation |
| 文档编号 | JRX-M0-WF-004 |
| 优先级 | P0 |
| 前置依赖 | WF-001、WF-003 |
| 交付目标 | 建立统一、可审计、可维护的 Cargo 依赖治理体系 |
| 状态 | Ready |

---

## 1. 实施目标

建立 Classveil 第三方依赖的完整治理机制。

需要解决以下问题：

1. 依赖版本如何统一管理。
2. 依赖如何引入和审批。
3. 不同 Crate 如何控制依赖范围。
4. 如何避免依赖版本冲突。
5. 如何管理许可证合规。
6. 如何检查安全漏洞。
7. 如何控制供应链风险。
8. 如何升级和淘汰第三方依赖。
9. 如何确保 Core Engine 不被外部反编译引擎替代。

最终形成统一的 Cargo 依赖管理规范。

## 2. 依赖治理原则

### 2.1 最小依赖原则

只引入当前工程确实需要的第三方依赖。

不允许：

- 为未来可能使用的功能提前引入依赖。
- 多个 Crate 重复引入功能相同的库。
- 引入无法说明用途的依赖。
- 引入只使用少量功能却带来大量无关依赖的库。

### 2.2 依赖集中管理原则

所有 Workspace 内部共享的第三方依赖版本，优先通过根 Cargo.toml 管理。

示例：

```toml
[workspace.dependencies]
serde = {
    version = "1",
    features = ["derive"]
}

thiserror = "2"

tracing = "0.1"
tracing-subscriber = {
    version = "0.3",
    features = ["env-filter", "fmt"]
}
```

成员 Crate：

```toml
[dependencies]
serde.workspace = true
thiserror.workspace = true
```

说明：

- Workspace dependencies 负责统一版本声明。
- 成员 Crate 仍然需要明确声明自身实际使用的依赖。
- 不允许为了方便而在所有 Crate 中统一引入全部依赖。

### 2.3 可审计原则

每个第三方依赖必须能够回答：

- 为什么需要它？
- 哪个 Crate 使用它？
- 使用了哪些功能？
- 它的许可证是什么？
- 是否存在安全漏洞？
- 是否存在替代方案？
- 如果未来移除它，需要修改哪些模块？

### 2.4 核心实现自主性原则

Classveil 的 Java 反编译核心引擎必须完全自研。

禁止把以下产品作为正式运行时反编译实现：

- CFR
- Vineflower
- Procyon
- JD-Core
- FernFlower

它们可以用于研究、对照和测试，但不能成为 Classveil 的生产反编译引擎依赖。

## 3. 依赖分类体系

将依赖划分为六类。

| 类别 | 说明 | 示例 |
|---|---|---|
| Core Runtime | 核心运行时基础 | 错误、序列化、日志 |
| Engine Support | 引擎基础支持 | 位操作、数据结构 |
| Application Support | 应用服务支持 | 任务和配置 |
| Infrastructure | 持久化与存储 | SQLite、文件处理 |
| Presentation | 用户交互 | gpui、clap |
| Development | 开发和测试 | 测试、基准、检查工具 |

每个依赖必须归属于明确类别。

## 4. Crate 依赖边界

不同 Crate 应具有独立依赖白名单。

| Crate | 允许的依赖类别 | 禁止事项 |
|---|---|---|
| Domain | 必要的通用基础库 | 数据库、GUI、平台实现 |
| Engine | 算法和通用数据结构 | 外部反编译引擎、GUI |
| Application | 应用编排、错误和任务支持 | 具体数据库实现 |
| Infrastructure | 存储、日志、文件系统适配 | 反编译算法 |
| Platform | 操作系统适配 | 领域业务逻辑 |
| CLI | clap、Application API | 独立业务实现 |
| Desktop | gpui、futures、rfd、Application API | 独立业务实现 |

具体依赖是否允许，应同时满足对应 Crate 的职责定义。

## 5. Workspace 依赖配置

### 5.1 根 Cargo.toml

建议使用以下组织方式：

```toml
[workspace.dependencies]

# Serialization
serde = {
    version = "1",
    features = ["derive"]
}
serde_json = "1"

# Error handling
thiserror = "2"
anyhow = "1"

# Logging and diagnostics
tracing = "0.1"
tracing-subscriber = {
    version = "0.3",
    features = ["env-filter", "fmt"]
}

# CLI
clap = {
    version = "4",
    features = ["derive"]
}

# Desktop
gpui = "=0.2.2"
futures = "0.3"

# Persistence
rusqlite = {
    version = "0.38",
    features = ["bundled"]
}

# Testing
tempfile = "3"
```

**重要：以上是候选依赖清单，不代表 M0 必须全部引入。**

各依赖的实际版本应在正式引入时通过 Cargo Registry、Rust 版本兼容性及许可证审查进行确认。未使用的依赖不应仅因为出现在示例中就进入 Cargo.lock。

### 5.2 依赖启用策略

建议按工作包引入：

| 阶段 | 依赖 | 引入时机 |
|---|---|---|
| M0 | thiserror | WF-005 |
| M0 | tracing | WF-006 |
| M0 | tracing-subscriber | WF-006 |
| M0 | tempfile | 有实际测试需要时 |
| M1 | byteorder 等必要基础库 | Class 文件解析实施时 |
| M1 | serde | 确定需要结构化模型序列化时 |
| 后续 | clap | CLI 正式实施时 |
| 后续 | gpui / futures | Desktop 渲染层正式实施时（M7 落地，替代原 egui / eframe 计划） |
| 后续 | rusqlite | SQLite 持久化实施时 |

不要为了建立依赖清单而提前下载所有依赖。

## 6. Cargo.lock 管理

### 6.1 基本规则

Classveil 是包含 Desktop 和 CLI 的产品型 Workspace，应提交 Cargo.lock。

原因：

- 固定完整依赖解析结果。
- 保证本地与 CI 构建一致。
- 避免依赖自动升级带来不可预测变化。
- 支持问题复现。
- 支持软件供应链审计。

### 6.2 管理命令

生成锁文件：

```bash
cargo generate-lockfile
```

检查锁文件：

```bash
cargo metadata --locked --format-version 1
```

验证构建：

```bash
cargo check --workspace --locked
cargo test --workspace --locked
```

CI 中使用 `--locked`，避免构建时静默更新依赖解析结果。

### 6.3 升级锁文件

正常升级：

```bash
cargo update
```

指定依赖升级：

```bash
cargo update -p serde
```

升级后必须重新执行完整检查。

不允许无评审地提交大范围 Cargo.lock 变更。

## 7. 第三方依赖准入

### 7.1 准入流程

```mermaid
flowchart TD
    A[提出依赖需求] --> B[确认功能必要性]
    B --> C{已有依赖能否满足?}
    C -->|是| D[复用已有依赖]
    C -->|否| E[候选依赖评估]
    E --> F[许可证检查]
    F --> G[安全检查]
    G --> H[MSRV与平台兼容性]
    H --> I[依赖规模和维护状态评估]
    I --> J{评估通过?}
    J -->|是| K[加入Workspace]
    J -->|否| L[拒绝或寻找替代方案]
    K --> M[测试与记录]
```

### 7.2 依赖评估项目

| 评估项 | 检查内容 |
|---|---|
| Necessity | 是否有明确需求 |
| License | 许可证是否允许产品使用 |
| Security | 是否存在已知漏洞 |
| Maintenance | 是否持续维护 |
| MSRV | 是否符合工程版本要求 |
| Platform | 是否支持目标平台 |
| Dependencies | 是否引入过多传递依赖 |
| Performance | 是否影响核心性能 |
| API Stability | API 是否稳定 |
| Alternatives | 是否存在更合适方案 |

### 7.3 依赖记录

建议建立：

`docs/engineering/dependency-registry.md`

记录：

| 字段 | 说明 |
|---|---|
| Dependency | 依赖名称 |
| Version | 使用版本 |
| Category | 依赖类别 |
| Crate | 使用位置 |
| Purpose | 引入原因 |
| License | 许可证 |
| MSRV | 最低 Rust 版本 |
| Security Status | 安全状态 |
| Approval | 审批状态 |

## 8. 许可证治理

### 8.1 目标

保证 Classveil 的依赖许可证符合产品分发要求。

### 8.2 许可证策略

建立许可证白名单、条件审查名单和禁止名单。

初始建议：

| 许可证 | 策略 |
|---|---|
| MIT | 允许 |
| Apache-2.0 | 允许 |
| BSD-2-Clause | 允许 |
| BSD-3-Clause | 允许 |
| ISC | 允许 |
| MPL-2.0 | 需要审查 |
| LGPL | 需要审查 |
| GPL | 禁止直接引入，除非经过正式法律审查和产品许可决策 |
| AGPL | 禁止直接引入 |

这是一份工程初始政策，不代替正式法律意见。特别是静态链接、动态链接、源码分发和修改传播义务，需要结合具体许可证文本及实际分发方式评估。

### 8.3 检查工具

可采用 cargo-deny：

```bash
cargo install cargo-deny
cargo deny init
```

建议建立：

```text
deny.toml
```

配置至少包含：

- advisories
- licenses
- bans
- sources

许可证和依赖源策略应在 `deny.toml` 中明确配置，不能只依靠人工阅读 Cargo.toml。

## 9. 安全漏洞治理

### 9.1 检查范围

包括：

- 直接依赖。
- 间接依赖。
- 开发依赖。
- 构建脚本依赖。
- 平台特定依赖。

### 9.2 检查命令

```bash
cargo audit
```

也可以使用：

```bash
cargo deny check advisories
```

两者可以互补使用，不需要重复维护互相冲突的漏洞规则。

### 9.3 漏洞处理策略

| 严重程度 | 处理要求 |
|---|---|
| Critical | 阻止发布，立即处理 |
| High | 原则上阻止发布 |
| Medium | 评估影响并安排修复 |
| Low | 记录并纳入常规维护 |

漏洞是否影响 Classveil，应结合实际调用路径和受影响版本判断，不能只根据扫描结果盲目升级。

## 10. 依赖来源与供应链

### 10.1 来源策略

默认允许：

- 官方 crates.io Registry。
- 官方 Rust 工具链分发渠道。
- 经过审核的 Git 仓库依赖。

禁止：

- 未知来源的二进制依赖。
- 未审查的 Git 分支依赖。
- 无明确 Commit 的 Git 依赖。
- 无法确认来源的私有 Registry。
- 未经批准的本地路径依赖。

### 10.2 Git 依赖

如果确实需要 Git 依赖：

- 必须固定到具体 revision。
- 记录仓库地址。
- 记录使用原因。
- 记录许可证。
- 评估上游维护风险。

正式产品依赖优先使用经过发布的 Registry 版本。

### 10.3 构建脚本

引入带 `build.rs` 的依赖时，应检查：

- 构建脚本执行内容。
- 是否访问网络。
- 是否执行外部命令。
- 是否读取环境变量。
- 是否写入工程目录以外的位置。
- 是否引入平台相关工具链要求。

## 11. 第三方反编译工具隔离

### 11.1 正式运行时约束

以下工具不能作为 Classveil 正式反编译运行时依赖：

- CFR
- Vineflower
- Procyon
- JD-Core
- FernFlower

### 11.2 允许用途

可以用于：

- 反编译结果对照。
- 兼容性测试。
- 研究 Java 语言恢复算法。
- 分析不同反编译器的边界行为。
- 构建内部测试样本。

### 11.3 隔离方式

测试对照工具应放在独立测试设施中，不得通过正式产品 Crate 的依赖链引入。

建议：

```text
tests/
└── differential/
    ├── fixtures/
    ├── adapters/
    └── reports/
```

上述目录仅为测试组织方案，具体工具的分发和调用仍须遵守其许可证及使用条件。

## 12. Cargo Feature 治理

### 12.1 原则

Cargo Feature 应用于明确的可选能力，不应用于随意控制架构边界。

允许的场景：

- 可选存储后端。
- 平台特定功能。
- 可选调试能力。
- 可选测试能力。

禁止：

- 使用 Feature 隐藏错误的模块依赖。
- 使用大量 Feature 形成难以理解的产品组合。
- 用 Feature 将 Engine 替换成外部反编译器。
- 在没有必要时引入复杂的 Feature 组合。

### 12.2 Feature 检查

```bash
cargo tree -e features
```

对正式支持的 Feature 组合，应建立独立构建测试。

## 13. 自动化治理配置

### 13.1 工程目录

```text
classveil/
├── Cargo.toml
├── Cargo.lock
├── deny.toml
├── docs/
│   └── engineering/
│       └── dependency-registry.md
└── .github/
    └── workflows/
        └── dependency-check.yml
```

### 13.2 deny.toml 初始配置

```toml
[advisories]
version = 2

[licenses]
version = 2
allow = [
    "MIT",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
]

[bans]
multiple-versions = "warn"
wildcards = "deny"

[sources]
unknown-registry = "deny"
unknown-git = "deny"
```

该配置是初始治理基线。正式启用前必须根据实际依赖树确认许可证识别、例外处理和 Registry 策略，不能为了让 CI 通过而随意增加白名单。

### 13.3 检查命令

```bash
cargo deny check
```

建议在 CI 中执行：

```bash
cargo deny check advisories
cargo deny check licenses
cargo deny check bans
cargo deny check sources
```

### 13.4 安全审计

```bash
cargo audit
```

安全检查需要定期执行，并在依赖更新时重新执行。

### 13.5 大型 GUI 依赖树的实测治理（M7）

§13.2 的初始基线在渲染后端迁移时受到首次真实压力测试：gpui 一个直接依赖带来
`Cargo.lock` 从 470 包增长到 771 包。该增量不是治理失效，而是「直接渲染、自带平台
面」的 GUI 框架的固有形态（Metal/OpenGL/Blade 后端、wgpu/naga 着色器链、字体栈、
剪贴板、D-Bus portal）。据此确认以下五条，作为后续任何大型依赖入图的判例：

1. **许可证白名单按实测扩展，不按预告扩展。** 新增条目只有 `CC0-1.0`（全局，义务
   等级低于已在白名单内的 MIT/BSD/ISC），按 crate 例外四项：cbindgen 与 dwrote
   （MPL-2.0）、ar_archive_writer（Apache-2.0 WITH LLVM-exception）、libfuzzer-sys
   （NCSA）。判据一律取 `cargo deny check licenses` 的实际拒绝列表，而不是上游自述。
2. **既有例外的归因必须复核。** `BSL-1.0` 原为 error-code（clipboard-win → arboard →
   egui-winit）而放行；egui 链退出后三平台实测唯一持有者只剩 `ryu`，例外保留但重新
   归因。同理 `epaint_default_fonts` 的 OFL-1.1 + Ubuntu-font-1.0 例外随该 crate 退出
   依赖图而撤销。例外不是永久资产，依赖变更时必须重算。
3. **`multiple-versions` 维持 warn 的理由要写下来。** `cargo deny check bans` 对 gpui 树报出
   68 条 duplicate（ashpd、bitflags、cocoa、core-graphics、digest 系列等），结论仍是
   `bans ok`。升级判据是「多版本是否带来不同许可证或已知公告」，而不是版本重复的数量；
   本轮实测两条均不成立，故不升级为 error，也不强制合并。
4. **`wildcards = "deny"` 与 `unknown-git = "deny"` 不为 GUI 依赖放宽。** gpui 全链来自
   crates.io，因此选型阶段直接排除 git 依赖方案，避免在 `sources` 上开口子——这是
   §13.2 基线在本轮唯一被「考验但未突破」的约束。
5. **锁文件增长要登记净增数与原因。** 见 `docs/engineering/dependency-registry.md`
   审计记录 2026-11-28 两条：一条记 deny 结果与例外变更，一条记 MSRV 闸门取证——
   gpui 0.2.2 未声明 `rust-version`，`cargo +1.88.0 check --workspace --locked` 因
   rusqlite 0.41.1 要求 1.89.0 而失败（迁移前既有红灯），故其 1.88 兼容性目前无证据。
   属于必须交回决策的开放项，不能以「CI 绿」替代——已决策抬 MSRV 至 1.89（全图实测唯一
   高于 1.88 的需求就是 rusqlite 的 1.89.0，gpui 树未抬高任何需求），见 toolchain.md 变更记录。

本轮未量化 CI 构建时长与产物体积的增量，留待打包阶段（JRX-TECH-018）复测。

## 14. 依赖升级策略

### 14.1 升级分类

| 类型 | 处理策略 |
|---|---|
| Patch | 常规升级，执行回归检查 |
| Minor | 检查 API 和依赖变化 |
| Major | 需要技术评审和迁移计划 |
| Security Fix | 按漏洞优先级处理 |
| MSRV Change | 必须评估兼容性影响 |

### 14.2 升级流程

```mermaid
flowchart TD
    A[发现升级需求] --> B[分析变更]
    B --> C[检查兼容性]
    C --> D[更新 Cargo.lock]
    D --> E[执行构建]
    E --> F[执行测试]
    F --> G[安全与许可证检查]
    G --> H[评审]
    H --> I[合并升级]
```

### 14.3 依赖淘汰

出现以下情况时应考虑移除依赖：

- 项目停止维护。
- 许可证不再符合产品策略。
- 出现无法接受的安全风险。
- 功能已被内部模块替代。
- 存在更合适的替代实现。
- 引入的复杂度超过实际收益。

## 15. 验收标准

### 15.1 基础治理

- [ ] Workspace 依赖集中管理。
- [ ] Cargo.lock 已提交。
- [ ] 各 Crate 仅声明自身实际使用的依赖。
- [ ] 不存在无用途的依赖。
- [ ] 依赖来源可追踪。

### 15.2 安全治理

- [ ] cargo-audit 检查机制建立。
- [ ] cargo-deny 检查机制建立。
- [ ] 漏洞处理规则建立。
- [ ] 依赖源规则建立。
- [ ] 构建脚本审查规则建立。

### 15.3 许可证治理

- [ ] 许可证白名单建立。
- [ ] 条件审查机制建立。
- [ ] 禁止名单建立。
- [ ] 许可证检查纳入 CI。
- [ ] 例外审批机制建立。

### 15.4 架构治理

- [ ] Engine 不依赖外部反编译引擎。
- [ ] Domain 不依赖数据库。
- [ ] Application 不依赖具体 Infrastructure 实现。
- [ ] Presentation 不复制业务逻辑。
- [ ] Feature 不用于规避架构约束。

### 15.5 工程验证

```bash
cargo metadata --locked --format-version 1

cargo check --workspace --locked

cargo test --workspace --locked

cargo tree --workspace

cargo deny check

cargo audit
```

所有命令均应成功执行；对于安全扫描发现的漏洞或许可证例外，必须有明确处理结论。

## 16. 交付物

| 编号 | 交付物 | 说明 |
|---|---|---|
| D-001 | Workspace Dependencies | 统一依赖版本 |
| D-002 | Cargo.lock | 依赖锁文件 |
| D-003 | deny.toml | 许可证与来源治理 |
| D-004 | Dependency Registry | 依赖清单 |
| D-005 | Dependency Admission Policy | 依赖准入规则 |
| D-006 | Security Audit Policy | 安全审计规则 |
| D-007 | License Policy | 许可证治理规则 |
| D-008 | Dependency CI Workflow | 自动化检查 |
| D-009 | Dependency Audit Report | 依赖审计记录 |

## 17. 完成条件

WF-004 完成后：

1. 所有依赖版本可以统一治理。
2. 所有正式依赖均有明确用途。
3. Cargo.lock 可以保证可复现依赖解析。
4. 许可证和安全检查纳入工程流程。
5. 第三方反编译引擎被排除在生产运行时依赖之外。
6. 依赖升级和淘汰有明确流程。

**完成判定：** 依赖治理配置已提交，依赖审计和安全检查可以在本地及 CI 环境执行。

---

## 18. 后续工作

下一工作包：

**WF-005《统一错误体系实施方案》**

重点建设：

- 统一错误分类。
- 错误编码。
- 错误上下文。
- 错误链传播。
- Domain、Engine、Application、Infrastructure、Platform 的错误边界。
- 用户错误信息与内部诊断信息分离。
- CLI 和 Desktop 统一错误呈现基础。