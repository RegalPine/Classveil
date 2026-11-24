# Classveil 依赖登记目录（Dependency Registry）

依据：WF-004 §7.3。每个正式第三方依赖引入时登记；例外审批须记录理由。

## 运行时依赖

| Dependency | Version（锁定见 Cargo.lock） | Category | 使用 Crate | Purpose | License | MSRV | Security | Approval |
|---|---|---|---|---|---|---|---|---|
| thiserror | 2 | Core Runtime | domain/engine/application/infrastructure/platform | 分层结构化错误类型（WF-005） | MIT OR Apache-2.0 | 1.61 | cargo audit 通过 | M0 计划批准 |
| tracing | 0.1 | Core Runtime | engine/application/infrastructure/platform | 结构化日志 API（WF-006） | MIT | 1.63 | cargo audit 通过 | M0 计划批准 |
| tracing-subscriber | 0.3（env-filter,fmt） | Infrastructure | infrastructure | Subscriber 与过滤（WF-006，仅启动边界使用） | MIT | 1.63 | cargo audit 通过 | M0 计划批准 |
| tracing-appender | 0.2 | Infrastructure | infrastructure | 按日轮转文件日志（WF-006） | MIT | 1.63 | cargo audit 通过 | M0 计划批准 |
| directories | 6 | Infrastructure | platform | 平台标准应用目录解析（WF-008） | MIT OR Apache-2.0 | 1.74 | cargo audit 通过 | M0 计划批准 |
| serde | 1（derive） | Core Runtime | infrastructure/engine | BuildInfo 序列化 （WF-009）；engine Class Model/Diagnostic Golden JSON 导出（M1 计划决策 5，仅 derive(Serialize)）；M2 语义模型/验证报告 Golden JSON（M2 计划决策 9，仅扩展现有消费方用途） | MIT OR Apache-2.0 | 1.31 | cargo audit 通过 | M0 计划批准；M1 新增 engine 消费方；M2 沿用 |
| serde_json | 1 | Core Runtime | infrastructure | BuildInfo JSON 输出（WF-009，M0-ACCEPT §7.6） | MIT OR Apache-2.0 | 1.56 | cargo audit 通过 | M0 计划批准 |
| rusqlite | 0.41（bundled） | Infrastructure | infrastructure | SQLite 持久化：任务/结果/Artifact 元数据（WF-101/105/107）；bundled 编译自带 SQLite C 源，避免系统库差异 | MIT | 1.77 | cargo audit 通过（选 0.41 使 libsqlite3-sys ≥ 0.39.1，规避 RUSTSEC-2026-0459） | M5 计划批准（WF-101） |
| toml | 0.8 | Application Support | application | application.toml 配置解析（WF-101 §5，serde 反序列化） | MIT OR Apache-2.0 | 1.70 | cargo audit 通过 | M5 计划批准（WF-101） |
| zip | 9（default-features=false, deflate） | Infrastructure | infrastructure | JAR/ZIP 容器读取（WF-103 §6）；仅启用 deflate，不引入 bzip2/zstd/aes 等重型后端；仅流式读取 entry，不解压到磁盘 | MIT | 1.85 | cargo audit 通过（选 9.7.3 规避 RUSTSEC-2026-0367/0368/0369/0429/0545/0548） | M5 计划批准（WF-103） |
| sha2 | 0.10 | Infrastructure | infrastructure | 输入内容 SHA-256 完整性 Hash（WF-103 §9） | MIT OR Apache-2.0 | 1.57 | cargo audit 通过 | M5 计划批准（WF-103） |
| eframe / egui | 0.33.3 | Presentation | desktop | 桌面工作台 GUI 框架（WF-110，TECH-013 ADR-001/002） | MIT OR Apache-2.0 | 1.88 | 传递依赖 arboard→clipboard-win→error-code 含 BSL-1.0，见许可证例外记录 | M5 计划批准（WF-110）；BSL 例外 M6-WF-01 复核 |
| rfd | 0.17（锁定 0.17.2；default-features=false + xdg-portal） | Presentation | desktop | 原生文件/目录选择对话框：Inputs、Decompile、Projects 工作目录、Artifacts 导出目录的路径由系统面板选择，替代手打绝对路径（WF-110 §12，M6 桌面 UX；拖拽落入复用 egui/winit 既有 dropped_files，不引入依赖） | MIT | 未声明（0.17.2 无 rust-version；已用 `cargo +1.88.0 check -p rfd --locked` 验证 MSRV 1.88 可编译；rfd 0.18 要求 rustc 1.92，超出 workspace MSRV 故不升级） | cargo deny licenses/bans/sources ok；cargo audit 零漏洞；feature 裁剪关闭 `wayland`（其 wayland-backend `client_system` 会要求 Linux 链接系统 libwayland），保留纯 Rust XDG portal（D-Bus）路径；新增传递依赖仅 block2 0.6 + pollster，objc2/dispatch2 系列已随 eframe 存在于锁文件 | M6 桌面 UX 实施评审 |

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
| Zlib | foldhash（hashbrown 传递依赖；rusqlite → hashlink → hashbrown 与 toml → toml_edit → indexmap → hashbrown 引入） | Zlib 为 OSI 认证、FSF 自由的宽松许可，与既有白名单（MIT/ISC/BSD）义务同级，无 copyleft 传染；仅以未修改库形式传递引入 | M5 实施评审（WF-101，deny.toml 全局放行并记录） |
| BSL-1.0 | error-code（clipboard-win → arboard → egui-winit/eframe 传递依赖） | BSL-1.0（Boost）为 OSI 认证、FSF 自由的宽松许可，唯一分发义务是在再分发该库源码时保留声明，与既有白名单义务同级，无 copyleft 传染；仅以未修改库形式传递引入，桌面 GUI 依赖链固有 | M6-WF-01 实施评审（deny.toml 全局放行并记录；补齐 eframe 依赖链的许可证审查缺口） |
| OFL-1.1 + Ubuntu-font-1.0 | epaint_default_fonts（egui 内置字体内容） | 两者均为字体内容宽松许可：只要字体以未修改形式随应用分发（事实如此），对宿主应用无任何传染或开源义务；OFL 为 OSI 认证；deny.toml 按 crate 限定例外，未全局放行 | M6-WF-01 实施评审（同 eframe 链审查一并登记） |

## 审计记录

| 日期 | 命令 | 结果 |
|---|---|---|
| 2026-11-22 | cargo deny check / cargo audit | 见 m0-acceptance-report.md |
| 2026-11-22 | cargo deny --offline check / cargo audit --no-fetch（M1 提交 10） | 见 m1-acceptance-report.md；serde 新消费方未引入新 crate，白名单无变更 |
| 2026-11-23 | cargo deny check licenses / cargo audit --no-fetch（M5 WF-101 引入 rusqlite+toml） | licenses ok（新增 Zlib 例外）；audit 零漏洞（88 依赖）；rusqlite 选 0.41.1 → libsqlite3-sys 0.39.1 |
| 2026-11-23 | cargo deny check licenses bans / cargo audit（M5 WF-103 引入 zip+sha2） | licenses ok / bans ok；audit 零漏洞（106 依赖）；zip 选 9.7.3 规避 6 则公告（含 1 critical） |
| 2026-11-24 | cargo deny check licenses bans sources（M6-WF-01） | 发现 eframe（M5 WF-110 引入）传递链 error-code 的 BSL-1.0 未登记；评审后全局放行并补登 eframe 条目与例外记录；复扫 ok |
| 2026-11-24 | cargo deny check licenses bans sources / cargo audit（M6 桌面 UX 引入 rfd 0.17.2） | licenses ok / bans ok（block2 0.5↔0.6 双版本为 warn，源自既有 objc2 代际差异）/ sources ok；audit 零漏洞（5 条既有 unmaintained 警告，无新增）；锁文件净增 3 包（rfd、block2 0.6.2、pollster）；`cargo +1.88.0 check -p rfd --locked` 通过 |

## 安全修复记录

| 日期 | 公告 | 受影响 Crate | 处理 |
|---|---|---|---|
| 2026-11-22 | RUSTSEC-2026-0009（中危 DoS） | time 0.3.45（tracing-appender 传递依赖） | 升级 time → 0.3.55；修复版要求 Rust 1.88，经评审 MSRV 1.85 → 1.88（见 toolchain.md 变更记录）；复扫零漏洞 |
| 2026-11-23 | RUSTSEC-2026-0459（中危，libsqlite3-sys 内置 SQLite C CVE） | rusqlite 0.32 → libsqlite3-sys 0.30.1 | 引入时即选 rusqlite 0.41.1（libsqlite3-sys 0.39.1 ≥ 修复版 0.39.0）规避；未使用受影响版本；audit --no-fetch 零漏洞 |