# Classveil 依赖登记目录（Dependency Registry）

依据：WF-004 §7.3。每个正式第三方依赖引入时登记；例外审批须记录理由。

## 运行时依赖

| Dependency | Version（锁定见 Cargo.lock） | Category | 使用 Crate | Purpose | License | MSRV | Security | Approval |
|---|---|---|---|---|---|---|---|---|
| thiserror | 2 | Core Runtime | domain/engine/application/infrastructure/platform | 分层结构化错误类型（WF-005） | MIT OR Apache-2.0 | 1.61 | cargo audit 通过 | M0 计划批准 |
| tracing | 0.1 | Core Runtime | engine/application/infrastructure/platform | 结构化日志 API（WF-006） | MIT | 1.63 | cargo audit 通过 | M0 计划批准 |
| tracing-subscriber | 0.3（env-filter,fmt） | Infrastructure | infrastructure | Subscriber 与过滤（WF-006，仅启动边界使用） | MIT | 1.63 | cargo audit 通过 | M0 计划批准 |
| directories | 6 | Infrastructure | platform | 平台标准应用目录解析（WF-008） | MIT OR Apache-2.0 | 1.74 | cargo audit 通过 | M0 计划批准 |
| serde | 1（derive） | Core Runtime | infrastructure/engine | BuildInfo 序列化 （WF-009）；engine Class Model/Diagnostic Golden JSON 导出（M1 计划决策 5，仅 derive(Serialize)）；M2 语义模型/验证报告 Golden JSON（M2 计划决策 9，仅扩展现有消费方用途） | MIT OR Apache-2.0 | 1.31 | cargo audit 通过 | M0 计划批准；M1 新增 engine 消费方；M2 沿用 |
| serde_json | 1 | Core Runtime | infrastructure | BuildInfo JSON 输出（WF-009，M0-ACCEPT §7.6） | MIT OR Apache-2.0 | 1.56 | cargo audit 通过 | M0 计划批准 |
| toml | 0.8 | Application Support | application | application.toml 配置解析（WF-101 §5，serde 反序列化） | MIT OR Apache-2.0 | 1.70 | cargo audit 通过 | M5 计划批准（WF-101） |
| zip | 9（default-features=false, deflate） | Infrastructure | infrastructure | JAR/ZIP 容器读取（WF-103 §6）；仅启用 deflate，不引入 bzip2/zstd/aes 等重型后端；仅流式读取 entry，不解压到磁盘；dev-only 消费方：CLI 与 Desktop 的测试用它打包 fixture 归档，不进运行时图 | MIT | 1.85 | cargo audit 通过（选 9.7.3 规避 RUSTSEC-2026-0367/0368/0369/0429/0545/0548） | M5 计划批准（WF-103） |
| sha2 | 0.10 | Infrastructure | infrastructure | 输入内容 SHA-256 完整性 Hash（WF-103 §9） | MIT OR Apache-2.0 | 1.57 | cargo audit 通过 | M5 计划批准（WF-103） |
| gpui | =0.2.2（crates.io 官方发布，Zed 出品，非 git 依赖） | Presentation | desktop | 桌面工作台 GUI 框架（WF-110，TECH-013 ADR-001/002）：承担渲染面（Metal/Blade/CoreGraphics）、事件循环、键位表、剪贴板与字体加载，整体取代原 eframe/egui/egui-winit/arboard/winit 依赖链；文本输入控件由本 crate 自持实现（gpui 不提供） | Apache-2.0 | 未声明（0.2.2 无 `rust-version` 字段，无法静态证实其 MSRV；见审计记录 2026-11-28 两条取证与抬线决策） | cargo deny licenses/bans/sources ok；为 gpui 依赖链新增 4 项许可证例外（cbindgen/dwrote 的 MPL-2.0、ar_archive_writer 的 Apache-2.0 WITH LLVM-exception、libfuzzer-sys 的 NCSA）与 CC0-1.0 全局放行，同时撤销 epaint_default_fonts 例外；锁文件 470 → 771 包；egui/eframe/epaint/egui-winit/winit/arboard/clipboard-win/error-code/accesskit 已全部退出锁文件与依赖树；gpui-component / gpui-kit / tauri / slint / 自定义 wgpu 后端均未采用；**caret 收敛**（计划 R5）：gpui 自身对平台绑定采用 caret 需求（`ashpd "0.11"`、`core-text "21"`，cocoa / core-graphics 同理），锁文件实测将 ashpd 落在 0.11.1 + 0.12.3 双版本、core-text 21.0.0、zed-font-kit 随 gpui 自带，因此我方对 gpui 采用 `=` 精确钉版并在全部门禁与 CI 使用 `--locked`；任何 `cargo update` 若扰动这些版本，必须重跑 `m6-crossplatform-checklist.md` §6.6 的渲染面手测项 | M6 桌面渲染层迁移决策（egui → gpui 计划 S0/S1） |
| futures | 0.3（锁定 0.3.34） | Presentation | desktop | 桌面主循环的事件泵（WF-110，TECH-013 §5.2）：`futures::channel::mpsc::unbounded` 承载后台→UI 的 `Loaded` 消息，在 foreground executor 上以 `Stream` 被 `await`，生产者一发送即唤醒主循环，取代原先每 250 ms `request_repaint_after` 的空闲轮询 | MIT OR Apache-2.0 | 1.71（0.3.34 声明的 rust-version，远低于 workspace MSRV 1.89） | 仅取 `futures` 门面 crate 的 channel + Stream 能力，未引入 async-runtime（gpui 自带 executor）；deny check licenses/bans/sources ok，无新增许可证例外 | M6 桌面渲染层迁移评审（gpui 计划 S6） |
| rfd | 0.17（锁定 0.17.2；default-features=false + xdg-portal） | Presentation | desktop | 原生文件/目录选择对话框：Inputs、Decompile、Projects 工作目录、Artifacts 导出目录的路径由系统面板选择，替代手打绝对路径（WF-110 §12，M6 桌面 UX；拖拽落入复用 gpui 自身的 `FileDropEvent`，不引入依赖） | MIT | 未声明（0.17.2 无 rust-version；已用 `cargo +1.88.0 check -p rfd --locked` 验证 MSRV 1.88 可编译；rfd 0.18 要求 rustc 1.92，超出 workspace MSRV（现 1.89）故不升级） | cargo deny licenses/bans/sources ok；cargo audit 零漏洞；feature 裁剪关闭 `wayland`（其 wayland-backend `client_system` 会要求 Linux 链接系统 libwayland），保留纯 Rust XDG portal（D-Bus）路径；新增传递依赖仅 block2 0.6 + pollster，objc2/dispatch2 系列现随 gpui 存在于锁文件 | M6 桌面 UX 实施评审 |

## 已移除的运行时依赖

| Dependency | 原版本 | 原用途 | 移除原因 | 决定 |
|---|---|---|---|---|
| rusqlite | 0.41（bundled） | SQLite 状态层：项目/任务/结果/Artifact/Diagnostic 行（WF-101/105/107） | 状态层改为会话级内存存储，实现代码（`database/`、`artifact/`、`project.rs`、`task/`、`result/`、`diagnostics.rs`）已删除 | JRX-TECH-010 ADR-012 |
| libsqlite3-sys / hashlink | rusqlite 传递依赖 | SQLite C 源与哈希索引 | 随 rusqlite 退出锁文件 | JRX-TECH-010 ADR-012 |
| tracing-appender | 0.2 | 按日轮转文件日志（WF-006） | 日志改为 console-only，不写文件 | JRX-TECH-010 ADR-012 |

移除后 `Cargo.lock` 不再包含上述包；磁盘上已存在的历史数据库与产物对象不受影响（既不读也
不删）。`toml`/`directories` 保留：配置文件仍要读，目录仍要解析以便导出路径与诊断上报有名字可用。

## 开发依赖

| Dependency | Version | Category | 使用 Crate | Purpose | License | Approval |
|---|---|---|---|---|---|---|
| tempfile | 3 | Development | infrastructure/platform | 文件系统/日志测试隔离 | MIT OR Apache-2.0 | M0 计划批准 |
| serde_json | 1 | Development | engine | Golden/Corpus/性能基线测试 JSON 读写（M1-I；M2-J/K/L 语义 corpus/golden/性能/M3 contract；M3-K/L analysis corpus/golden/properties/M4 contract） | MIT OR Apache-2.0 | M1 计划批准；M2/M3 沿用 |
| libfuzzer-sys | 0.4 | Development（fuzz 专用） | fuzz/（workspace exclude，不入产品依赖树） | cargo-fuzz target 运行时（M1-I 4 target；M2-L 新增 6 语义 target；M3-L 新增 12 分析 target，nightly 独立构建） | MIT OR Apache-2.0 | M1 计划批准；M2/M3 沿用 |

## 环境工具（不入产品依赖树）

| 工具 | 版本 | 用途 |
|---|---|---|
| cargo-deny | 0.20.2 | 许可证/来源/公告/重复依赖检查 |
| cargo-audit | 0.22.2 | RustSec 漏洞审计 |
| cargo-fuzz | 0.13.1 | Fuzz 门禁（scripts/test/fuzz.sh，nightly 工具链，M1-I） |
| rust nightly | 1.97.0-nightly | 仅 fuzz 构建/运行；产品与 stable 门禁仍用 rust-toolchain.toml 固定工具链 |
| python3 | 系统 | 架构边界检查脚本；合成语料生成（gen-synthetic-corpus.py / gen-m2-corpus.py）；javap 差分（differential-javap.sh）；JDK8 语义差分（differential-verify.sh） |
| javac/javap/java | 1.8.0_202（本地 JDK 8） | 真实语料编译与差分对照（build-corpus.sh / differential-javap.sh / differential-verify.sh，java -Xverify:all oracle 不执行目标代码） |

## 许可证例外记录

| 许可证 | 涉及 Crate | 理由 | 审批 |
|---|---|---|---|
| Unicode-3.0 | unicode-ident（thiserror → proc-macro2/syn 传递依赖） | Unicode 数据文件的宽松许可，仅覆盖标识符数据表，不影响产品分发义务；Rust 生态标准组件 | M0 计划批准（WF-005 引入时审查） |
| MPL-2.0 | option-ext（directories → dirs-sys 传递依赖） | 文件级弱 copyleft：以未修改库形式使用，不传染产品其余部分；MPL 覆盖源码经 crates.io 公开可得，满足提供义务；deny.toml 按 crate 限定例外，未全局放行 | M0 实施评审（WF-008） |
| MPL-2.0 | cbindgen（gpui build-dependency，生成嵌入方 C 头）、dwrote（gpui → zed-font-kit 的 Windows DirectWrite 文本后端） | 同 option-ext 判据：两者均以未修改的库/构建工具形式使用，MPL 义务只覆盖其自身源码文件（crates.io 公开可得），不触及 Classveil 代码；cbindgen 仅在构建期运行，产物是 gpui 的头文件；deny.toml 按 crate 限定例外，未全局放行 MPL-2.0 | M6 桌面渲染层迁移评审（gpui 计划 S1） |
| Apache-2.0 WITH LLVM-exception | ar_archive_writer（gpui → stacksafe → stacker → psm 的构建期依赖） | LLVM-exception 只是把「链接该库生成的目标文件」从 copyleft 义务中豁免，相比纯 Apache-2.0 不增加任何义务；按整条 SPDX 表达式限定到该 crate，未放宽全局 Apache-2.0 条目 | M6 桌面渲染层迁移评审（gpui 计划 S1） |
| NCSA | libfuzzer-sys（gpui → image → ravif → rav1e 传递依赖） | NCSA（UIUC）为 BSD 风格宽松许可，义务仅为保留声明。须留意：该 crate 原本只出现在 `fuzz/`（workspace exclude，不入产品树），现经 gpui 的图像解码链进入产品依赖图，故 deny.toml 需要按 crate 例外；评审时已确认 rav1e 仅用于 `image` 的 AVIF 解码路径，桌面端不解码 AVIF，链接与否不改变许可义务 | M6 桌面渲染层迁移评审（gpui 计划 S1） |
| CC0-1.0 | hexf-parse（gpui → naga → blade-graphics）、imgref（cosmic-text）、constant_time_eq 与 dunce（image/ravif 链）、tiny-keccak（Linux 上 const-random-macro → ahash） | CC0 是无条件公有领域 dedication，对再分发者不设任何义务，义务等级低于已在白名单内的 MIT/BSD/ISC，故全局放行（非按 crate 例外） | M6 桌面渲染层迁移评审（gpui 计划 S1） |
| Zlib | foldhash（hashbrown 与 serde_json 传递依赖） | Zlib 为 OSI 认证、FSF 自由的宽松许可，与既有白名单（MIT/ISC/BSD）义务同级，无 copyleft 传染；仅以未修改库形式传递引入 | M5 实施评审（WF-101，deny.toml 全局放行并记录）；2026-12-01 持久化代码移除后重新归因（原记录含 rusqlite → hashlink 链） |
| BSL-1.0 | ryu（serde_json 传递依赖） | BSL-1.0（Boost）为 OSI 认证、FSF 自由的宽松许可，唯一分发义务是在再分发该库源码时保留声明，与既有白名单义务同级，无 copyleft 传染；仅以未修改库形式传递引入 | M6-WF-01 实施评审首次登记（当时覆盖 error-code）；M6 桌面渲染层迁移复核并重新归因：error-code（clipboard-win → arboard → egui-winit/eframe）随 egui 退出依赖图，三平台实测 BSL-1.0 只剩 ryu 一个持有者，全局条目因此仍需保留 |
| ~~OFL-1.1 + Ubuntu-font-1.0~~ | ~~epaint_default_fonts（egui 内置字体内容）~~ | 已撤销：egui/epaint 退出依赖图后该许可证表达式不再出现，deny.toml 的按 crate 例外同步删除（中文字体改由 `fonts.rs` 从系统面板加载 + gpui 内置拉丁字体兜底，见 TECH-013 §字体） | M6 桌面渲染层迁移评审（gpui 计划 S1）撤销 |

## 审计记录

| 日期 | 命令 | 结果 |
|---|---|---|
| 2026-11-22 | cargo deny check / cargo audit | 见 m0-acceptance-report.md |
| 2026-11-22 | cargo deny --offline check / cargo audit --no-fetch（M1 提交 10） | 见 m1-acceptance-report.md；serde 新消费方未引入新 crate，白名单无变更 |
| 2026-11-23 | cargo deny check licenses / cargo audit --no-fetch（M5 WF-101 引入 rusqlite+toml） | licenses ok（新增 Zlib 例外）；audit 零漏洞（88 依赖）；rusqlite 选 0.41.1 → libsqlite3-sys 0.39.1 |
| 2026-11-23 | cargo deny check licenses bans / cargo audit（M5 WF-103 引入 zip+sha2） | licenses ok / bans ok；audit 零漏洞（106 依赖）；zip 选 9.7.3 规避 6 则公告（含 1 critical） |
| 2026-11-24 | cargo deny check licenses bans sources（M6-WF-01） | 发现 eframe（M5 WF-110 引入）传递链 error-code 的 BSL-1.0 未登记；评审后全局放行并补登 eframe 条目与例外记录；复扫 ok |
| 2026-11-24 | cargo deny check licenses bans sources / cargo audit（M6 桌面 UX 引入 rfd 0.17.2） | licenses ok / bans ok（block2 0.5↔0.6 双版本为 warn，源自既有 objc2 代际差异）/ sources ok；audit 零漏洞（5 条既有 unmaintained 警告，无新增）；锁文件净增 3 包（rfd、block2 0.6.2、pollster）；`cargo +1.88.0 check -p rfd --locked` 通过 |
| 2026-11-28 | cargo deny check licenses bans sources（M6 桌面渲染层 egui → gpui 迁移，计划 S1） | licenses ok / bans ok（gpui 链的 multiple-versions 为 warn，属传递树规模所致，未强制 `duplicate` 合并）/ sources ok（全链 crates.io，无 git 依赖）。新增按 crate 例外：cbindgen 与 dwrote（MPL-2.0）、ar_archive_writer（Apache-2.0 WITH LLVM-exception）、libfuzzer-sys（NCSA）；新增全局白名单条目 CC0-1.0；撕销 epaint_default_fonts 的 OFL-1.1 + Ubuntu-font-1.0 例外；BSL-1.0 保留但重新归因为仅剩 ryu。egui / eframe / epaint / egui-winit / winit / arboard / clipboard-win / error-code / accesskit 已全部退出 `Cargo.lock`，锁文件 470 → 771 包。advisories 段本次未跑——开发机无外网，无法拉取 RustSec 数据库，交由 CI 执行 |
| 2026-11-28 | MSRV 闸门取证（gpui 计划 S0/闸门 1） | `gpui 0.2.2` 未声明 `rust-version`（`cargo metadata` 字段为 null），因此 1.88 兼容性无声明式证据。`cargo +1.88.0 check --workspace --locked` 失败于 `rusqlite@0.41.1 requires rustc 1.89.0`；`git log` 对比确认 rusqlite 版本与迁移前的 HEAD 相同，即 `msrv` Job 在本次迁移之前已为红灯，不由 gpui 引入。针对 `-p gpui` 的单目标验证受制于两个环境障碍：非 workspace 成员不能写 `--features`，registry 源码目录内 `--offline` 解析 lyon 失败 → **gpui@1.88 仍未证实**，待用户就 MSRV 底线或 gpui 版本做决策（计划 R1）。**决策已定（2026-11-28）：MSRV 1.88 → 1.89**——取 `cargo metadata` 全图实测，771 个包中唯一高于 1.88 的需求就是 rusqlite 0.41.1 的 1.89.0，gpui 依赖树一条都没抬高，故 1.89 是满足全部依赖的最小值；1.89 的精确编译验证由 CI `msrv` Job 执行（开发机无该 toolchain 且无外网），gpui@1.89 与 rusqlite@1.89 同侧编译即同时闭合本次迁移的 MSRV 缺口 |

## 安全修复记录

| 日期 | 公告 | 受影响 Crate | 处理 |
|---|---|---|---|
| 2026-11-22 | RUSTSEC-2026-0009（中危 DoS） | time 0.3.45（tracing-appender 传递依赖） | 升级 time → 0.3.55；修复版要求 Rust 1.88，经评审 MSRV 1.85 → 1.88（见 toolchain.md 变更记录）；复扫零漏洞 |
| 2026-11-23 | RUSTSEC-2026-0459（中危，libsqlite3-sys 内置 SQLite C CVE） | rusqlite 0.32 → libsqlite3-sys 0.30.1 | 引入时即选 rusqlite 0.41.1（libsqlite3-sys 0.39.1 ≥ 修复版 0.39.0）规避；未使用受影响版本；audit --no-fetch 零漏洞 |