# Classveil M6 跨平台 UI 验证清单（M6-WF-06）

依据：JRX-TECH-019《跨平台架构规范》§10.3–§10.6、§15.3、§15.5、§21；JRX-TECH-013 §5.2–§5.4、§5.8、§12；M6 计划 WF-06。

本清单区分两类结论：**自动化已证明**（headless CI 三平台 Runner 上运行）与**必须手测**（需要真实显示器/桌面会话）。二者不得混用：本仓库 CI 无显示器，任何"渲染正确"的断言只能来自手测。

## 1. 分层与可测边界

`classveil-desktop` 只有 `app.rs` 进行 egui 渲染。跨平台决策全部下沉为纯层，因此三平台分支在同一台宿主上即可全部执行：

| 层 | 职责 | 自动化门禁 |
|---|---|---|
| `commands.rs` | 快捷键绑定表、平台标签、剪贴板事件映射 | `commands` 单测 7 项 + DT-027 |
| `fonts.rs` | 三平台字体候选表、探测顺序、降级语义 | `fonts` 单测 7 项（含 egui 边界守卫）+ DT-027 |
| `filedialog.rs` | 对话框标题/过滤/起始目录决策、rfd 调用包装 | `filedialog` 单测 4 项 + DT-027 |
| `state.rs` | `PickTarget` 路由、`PathFields`、`cycle_tab` | `state` 单测 14 项 + DT-027 / DT-028 |
| `classveil-platform::filesystem` | 路径 join/读写/错误语义 | 本轮新增 3 项（空格+Unicode 深层路径、大小写变体、缺失/父为文件），共 8 项 |
| `app.rs` | egui 投影、剪贴板读写、焦点请求、缩放读取 | 不在自动化范围（需显示器） |

**egui 边界例外登记**：`fonts.rs` 允许构造 `egui::FontDefinitions` 并调用 `Context::set_fonts`（回退链是被测试的决策，不是渲染），但禁止创建 widget、读取 frame 或使用窗口后端；该边界由 `fonts::tests::the_egui_surface_stays_confined_to_the_font_pipeline` 静态扫描自身源码守护，`lib.rs` 与 `app.rs` 文档同步说明了这一条例外。

## 2. 已知限制（登记）

- **无显示器 CI 不出图**：`cross-platform` Job 仅运行 `cargo check` / `cargo test`，egui 渲染、原生对话框面板、拖放手势、剪贴板内容、DPI 缩放量均无法断言。这是 M6 的自动化下限，图像级验证留待 V1 打包阶段（JRX-TECH-018）随附手测。
- **`rfd` 平台后端可用性**：`pick()` 用 `catch_unwind` 包裹，后端初始化失败（如无 XDG portal 的 Linux 会话）降级为 `PickOutcome::Unavailable` 并提示"改为手动输入路径"，不 panic、不静默取消。真实面板显示与否属手测项。
- **字体不随包分发**：仅只读探测系统字体文件，因此无字体许可证审查项（TECH-019 §10.5 第 2 条不适用）；若后续内嵌字体，须补登记许可证。
- **文件系统用例覆盖不全**：只读目录、无访问权限目录、符号链接环、磁盘空间不足 4 项 §15.3 要求未自动化（宿主权限与 CI 缓存影响不确定），列于 §6 手测。

## 3. 快捷键契约（TECH-019 §10.6）

绑定表位于 `commands::BINDINGS`，Settings 页的"Keyboard shortcuts"面板由 `bound_actions()` 生成，UI 无法与表漂移。

| 动作 | macOS | Windows / Linux | 触发方式 |
|---|---|---|---|
| FindFocus 查找框聚焦 | ⌘F | Ctrl+F | 按键 |
| FindNext 下一个命中 | F3 | F3 | 按键 |
| FindPrev 上一个命中 | ⇧F3 | Shift+F3 | 按键 |
| CloseTab 关闭当前标签 | ⌘W | Ctrl+W | 按键 |
| NextTab 下一个标签 | ⌘Tab | Ctrl+Tab | 按键 |
| PrevTab 上一个标签 | ⌘⇧Tab | Ctrl+Shift+Tab | 按键 |
| Refresh 重载当前页 | F5 | F5 | 按键 |
| CancelTask 取消运行中任务 | Esc | Esc | 按键 |
| CopyPath 复制本页路径 | ⌘C | Ctrl+C | Copy 事件 |
| PastePath 粘贴到本页路径 | ⌘V | Ctrl+V | Paste 事件 |

规则（由测试固化，改动须同步本表）：

1. **一律使用 `i.modifiers.command`**，macOS 解析为 ⌘、其余平台为 Ctrl，不做 `cfg!(target_os)` 分支。
2. **字母键必须带 command 修饰键**，裸字母不绑定，避免抢占文本输入。
3. **修饰键精确匹配**：多出的 Alt/Shift 使绑定不触发，而不是触发近似动作。
4. **剪贴板两项走事件流而非按键**：egui-winit 在按键送达前将 ⌘/Ctrl+C、+V、+X 转为 `Event::Copy`/`Paste`/`Cut`，因此 `⌘C` 型按键绑定在任何平台都不可能观测到。`Cut` 有意不绑定——路径不应被"剪切"。
5. **文本框优先**：任一 widget 持有焦点时剪贴板事件归该 widget，desktop 不抢夺；有 popup 打开时跳过按键动作（Esc 归 popup）。
6. 与 §10.6 标准表的偏差：全选（Ctrl/⌘+A）与保存（Ctrl/⌘+S）无对应动作——desktop 无编辑区全选语义，导出/持久化统一由 Application Services 完成，不做"保存"动作，故不注册该两个按键。
7. macOS 的 ⌘Q 由系统级 Quit 处理（winit 默认应用菜单），与 ⌘W 关闭标签互不影响。

## 4. 字体回退（TECH-019 §10.5）

`fonts::candidates(os)` 只列该操作系统自带的字体；未知 OS 返回空表（不探测、不假设）。

| 平台 | 候选顺序 |
|---|---|
| macOS | PingFang SC → Hiragino Sans GB → Arial Unicode |
| Windows | Microsoft YaHei → SimHei |
| Linux | Noto Sans CJK SC（`opentype/noto`）→ Noto Sans CJK SC（`google-noto-cjk`）→ WenQuanYi Micro Hei → Droid Sans Fallback |

语义：首个"存在且可读"的候选被**追加**到 `Proportional` 与 `Monospace` 家族尾部（bundled 字体保持主位，Latin 渲染不变）；无候选或读取失败 → 保留 egui 内置字体并在状态栏报告原因，不 panic、不猜路径。首帧结果写入状态栏（`font_report`），手测时以该文本为判据。

## 5. 对话框与拖放（rfd 决策登记）

- **决策变更**：M6 计划原定为"FileDialogPort trait + 原生接入留 M7"。实施现场已存在可用的原生对话框接入，经评审（2026-11-24）**保留 `rfd` 0.17**（`default-features=false` + `xdg-portal`，锁 0.17.2；0.18 需 rustc 1.92 超 MSRV 1.88），trait 抽象随之取消。登记见 `docs/engineering/dependency-registry.md` 运行表与审计记录。
- 目标路由：`PickTarget::{InputFile, InputDirectory, DecompileFile, DecompileDirectory, ProjectDirectory, ExportDirectory}`；`for_drop(page, is_dir)` 决定拖放落点，目录型页面忽略拖入的文件，无路径字段的页面拒绝并提示（不猜意图）。
- 文件过滤固定为 `class` 与 `jar/zip/war/ear`，恰为 `runtime::detect_input_source` 能判定的类型集合。
- 起始目录取字段现值的父目录；空值/相对名/父目录不存在 → 交系统默认，不伪造位置。
- 拖放经 `ctx.input(|i| i.raw.dropped_files)`，由 winit 提供绝对路径，未引入额外依赖。

## 6. 手测清单

每项需在对应平台真实会话中勾选，结果记入 §7。

### 6.1 DPI 与布局（§10.4）

- [ ] macOS 100% / 200%（Retina）：状态栏 `px/pt` 报告随缩放变化，源码区行高与行号对齐无裁切。
- [ ] Windows 100% / 150% / 200%，并在 150% 下拖拽窗口尺寸：布局不溢出、分页控件可达。
- [ ] Linux（X11 与 Wayland 各一次）`GDK_SCALE`/分数缩放：状态栏 `px/pt` 与实际一致。
- [ ] 多显示器混合 DPI：窗口从 200% 屏拖到 100% 屏后文字清晰、无重新缩放导致的错位。
- [ ] 窗口缩至最小 720×420：导航栏 + 源码区仍可用，无重叠。
- [ ] 深色/浅色主题切换后 CJK 字形与语法配色均可读（TECH-013 §14.1）。

### 6.2 字体（§10.5）

- [ ] 三平台默认安装状态下反编译含中文注释/标识符的 class：无豆腐块（tofu）。
- [ ] 删除/隐藏首选候选字体（或 Linux 未装 Noto）后启动：状态栏报告 `no system CJK font found; using bundled fonts`，应用正常可用。
- [ ] 候选存在但不可读（权限收窄）：报告 `font fallback candidate could not be read`，不崩溃。

### 6.3 对话框与拖放（§10.3、§15.5）

- [ ] macOS：Inputs/Decompile/Projects/Artifacts 四处 Browse 弹出 NSOpenPanel，标题与 §5 路由一致；取消 → 状态栏显示 `selection cancelled`。
- [ ] Windows：同上，走 COM shell；过滤下拉显示 "Java class" / "Java archive"。
- [ ] Linux XDG portal：面板出现；无 portal 环境（`DBUS_SESSION_BUS_ADDRESS` 清空）→ 报告 Unavailable 且手输路径仍可用。
- [ ] 拖放：`.class` 落入 Inputs 与 Decompile 生效；目录落入 Projects/Artifacts 生效；落入 Tasks/Results 等页给出"不能放置于此页"提示。
- [ ] 含空格与中文的路径经对话框与拖放两条路径写入后，Scan/Decompile 实际读取到同一文件。

### 6.4 剪贴板与快捷键（§10.6、§15.5）

- [ ] 无焦点时 ⌘/Ctrl+C：状态栏 `copied …`，粘贴到任意文本编辑器得到该路径。
- [ ] 无焦点时 ⌘/Ctrl+V：路径写入本页字段，首尾空白被去除；剪贴板为空/非路径文本 → 报告 `clipboard holds no path`。
- [ ] 焦点在 find 输入框时 ⌘/Ctrl+C、+V 只对文本框生效，不改路径字段。
- [ ] ⌘F 聚焦查找框；输入词后首次 F3 落在**第一个**命中，再次 F3 前进、⇧F3 后退。
- [ ] ⌘W 在无标签时报告 `no tab to close`；Esc 在无运行时报告 `no task is running`。
- [ ] Settings 页快捷键面板标签与 §3 表逐条一致（平台拼写不同、动作集合相同）。

### 6.5 文件系统边界（§15.3 未自动化项）

- [ ] 只读工作目录：导出与项目创建返回错误文案，不静默失败。
- [ ] 无访问权限目录：错误提示包含 `CV-PLT-FS-001` 语义的可读信息。
- [ ] 符号链接输入（class 与目录两种）：扫描与反编译按链接目标处理且不越出根目录。
- [ ] 磁盘空间不足时导出：报告失败并保留已发布产物一致性。

## 7. 复核记录

| 日期 | 环境 | 命令/结论 |
|---|---|---|
| 2026-11-24 | macOS（Apple Silicon，无显示器 CI 等价 headless） | `cargo test -p classveil-desktop`：61 lib + 28 集成 + 2 version 全通过；`cargo test -p classveil-platform`：19 通过；`cargo clippy --workspace --all-targets -- -D warnings` 干净。三平台字体/快捷键/对话框分支均在 mac 宿主上经注入谓词覆盖。 |
| 2026-11-24 | 同上 | 遗留 rfd 改动经评审保留（§5 决策登记）；`cargo deny check licenses bans sources` 与 `cargo audit --no-fetch` 复核通过，锁文件净增 rfd / block2 0.6.2 / pollster 三包。 |
| — | Windows / Linux 真实桌面 | §6 手测项待执行人填写。 |
