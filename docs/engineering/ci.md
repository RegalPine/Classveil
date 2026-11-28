# Classveil CI 说明（WF-007）

依据：WF-007《CI 基础流水线实施方案》、JRX-TECH-017。

## 流水线

`.github/workflows/ci.yml`，触发：push main / PR main / 手动 workflow_dispatch /
定时 schedule（每日 03:00 UTC，仅 Nightly 两个 Job 命中）。
权限最小化（contents: read）；同 ref 并发自动取消旧运行。

| Job | 内容 | 阻断合并 |
|---|---|---|
| quality | fmt / clippy -D warnings / check / test / doc-test / doc build（全部 --locked） | 是 |
| msrv | `cargo +1.89.0 check --workspace --locked`（与 workspace rust-version 同步） | 是 |
| dependency | cargo deny check + cargo audit | 是 |
| architecture | scripts/architecture-check.py（冻结依赖矩阵 + 循环检测） | 是 |
| cross-platform | ubuntu / windows / macos 原生 Runner check + test；Linux 前置 `pkg-config libfreetype-dev libfontconfig-dev`，macOS 前置 Metal 工具链（gpui `build.rs` 要 `xcrun metal`，镜像缺失时自动下载 Metal Toolchain 组件） | 是 |
| fuzz-smoke | 22 个 cargo-fuzz target 短预算冒烟（schedule / workflow_dispatch） | 否 |
| performance | `cargo test --workspace --release -- --ignored` + 两个 stability 套件 + `scripts/test/perf-report.sh --repeat 5`，上传 `target/perf/*.jsonl`（M7-WF-02，JRX-TECH-017 §18） | 否 |

两个 Nightly Job 以 `if: github.event_name == 'schedule' || github.event_name ==
'workflow_dispatch'` 守卫，因此普通 push/PR 不会被长耗时拖慢；基线数字写入
`docs/engineering/m7-performance-baseline.md`，CI 只归档原始数据不卡阈值。

## Toolchain 一致性

- 唯一版本来源：仓库 `rust-toolchain.toml`（1.99.1）；CI 通过 `rustup show active-toolchain` 自动安装，不另行指定版本。
- MSRV Job 独立安装 1.89.0；MSRV 变更须同步修改 workflow 与 toolchain.md。
- 第三方 Action 固定主版本（checkout@v4、rust-cache@v2、install-action@v2）；正式强化时可固定 Commit SHA。

## 缓存

Swatinem/rust-cache@v2，key 区分 Job/平台；缓存失效不影响构建正确性。

## 本地一致性

```bash
./scripts/check.sh      # macOS / Linux
./scripts/check.ps1     # Windows PowerShell
```

与 CI quality + architecture 门禁等价。依赖治理本地执行：`cargo deny check`、`cargo audit`。

本地 macOS 宿主若未安装 Metal Toolchain（`xcrun -sdk macosx metal --version` 无输出，常见于
`xcode-select -p` 指向 Command Line Tools），任何触及 gpui 的命令（build / check / test / clippy）
都会被其 `build.rs` 以 `metal shader compilation failed` 拦下：加 `--features runtime-shaders`
可绕过（运行期编译内嵌着色器）。该特性只影响本地构建形态，CI 与发布产物仍走默认路径，
因此默认路径的运行证据属于手测项（`m6-crossplatform-checklist.md` §6.6）。

## 安全

- Fork PR 不获得 Secrets；普通 CI 只读权限。
- 不在 CI 中执行目标 Java 程序。
- workflow 不将事件载荷（PR 标题/分支名等）插入 shell 命令；仅使用静态 matrix 值与 concurrency 分组引用。

## 待用户侧配置

- GitHub 远端仓库创建与推送（KI-001）。未配置前 fuzz-smoke / performance 仅为定义，
  无实际运行证据。
- Branch Protection：将 quality / msrv / dependency / architecture / cross-platform 全部 Job 设为 Required Checks。