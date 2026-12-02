# Classveil M6 跨平台 UI 验证清单（M6-WF-06）

依据：JRX-TECH-019《跨平台架构规范》§10.3–§10.6、§15.3、§15.5、§21；JRX-TECH-013 §5.2–§5.4、§5.8、§12；M6 计划 WF-06。

本清单区分两类结论：**自动化已证明**（headless CI 三平台 Runner 上运行）与**必须手测**（需要真实显示器/桌面会话）。二者不得混用：本仓库 CI 无显示器，任何"渲染正确"的断言只能来自手测。

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：清单中与持久化有关的条目已失效：涉及
> Projects / Artifacts 页“读回已存数据”的手测项（§拖放、§状态恢复）在本构建中无对应行为：
> 冷启动不读回历史任务、结果与产物，启动也不创建目录/数据库/日志文件。渲染、字体、主题、
> 交互类条目不受影响。另需注意：本清单的自动化结论取自 macOS 宿主，在 Windows 宿主上复跑仍有
> 预存在的失败（POSIX 绝对路径判定与 CRLF）。

## 1. 分层与可测边界

`classveil-desktop` 的渲染面是 gpui（`app.rs` / `widgets.rs` / `pages.rs` / `input.rs`），跨平台决策全部下沉为纯层，因此三平台分支在同一台宿主上即可全部执行：

| 层 | 职责 | 自动化门禁 |
|---|---|---|
| `commands.rs` | 快捷键绑定表（框架无关）、平台标签、到 gpui keymap 的投影 | `commands` 单测 9 项 + DT-027 |
| `fonts.rs` | 三平台字体候选表、探测顺序、降级语义 | `fonts` 单测 8 项（含框架边界守卫）+ DT-027 |
| `filedialog.rs` | 对话框标题/过滤/起始目录决策、rfd 调用包装 | `filedialog` 单测 4 项 + DT-027 |
| `state.rs` | `PickTarget` 路由、`PathFields`、`cycle_tab` | `state` 单测 14 项 + DT-027 / DT-028 |
| `classveil-platform::filesystem` | 路径 join/读写/错误语义 | 本轮新增 3 项（空格+Unicode 深层路径、大小写变体、缺失/父为文件），共 8 项 |
| `app.rs` / `input.rs` / `widgets.rs` / `pages.rs` | 元素树投影、剪贴板读写、焦点请求、缩放读取 | 决策层自动化（`app` 5 项、`input` 6 项、`widgets` 8 项）+ `tests/gpui_smoke.rs` 5 项；像素级仍需显示器 |

**框架边界（迁移后收紧）**：`fonts.rs` 只允许向 `TextSystem` 注册字体字节并复核注册结果（回退链是被测试的决策，不是渲染），不得构造元素、着色器、窗口或任何绘制对象；该边界由 `fonts::tests::the_framework_surface_stays_confined_to_font_registration` 静态扫描自身源码守护，`lib.rs` 与 `app.rs` 文档同步说明了这条例外。旧登记中为 egui 开口子（构造 `FontDefinitions`、调用 `Context::set_fonts`）的两条例外随框架一并撤销。

## 2. 已知限制（登记）

- **无显示器 CI 不出图**：`cross-platform` Job 仅运行 `cargo check` / `cargo test`，真实渲染、原生对话框面板、拖放手势、剪贴板内容、DPI 缩放量均无法断言。gpui 的 `TestAppContext` 允许 headless 打开窗口并绘制一帧，故自动化覆盖到「首帧不 panic + 键位/输入/失效链路可达 + 空闲不重绘」，但不断言像素。这是迁移后的自动化上限，图像级验证仍留待 V1 打包阶段（JRX-TECH-018）随附手测。
- **文件系统用例覆盖不全**：只读目录、无访问权限目录、符号链接环、磁盘空间不足 4 项 §15.3 要求未自动化（宿主权限与 CI 缓存影响不确定），列于 §6 手测。
- **Linux 需要 GUI 系统库**：CI 的三个 ubuntu Job 都必须安装 `libfreetype-dev` 与 `libfontconfig-dev`（gpui 文本后端经 zed-font-kit 链接系统库），详见 JRX-TECH-019 §10.3.1。
- **`rfd` 平台后端可用性**：`pick()` 用 `catch_unwind` 包裹，后端初始化失败（如无 XDG portal 的 Linux 会话）降级为 `PickOutcome::Unavailable` 并提示"改为手动输入路径"，不 panic、不静默取消。真实面板显示与否属手测项。
- **字体不随包分发**：仅只读探测系统字体文件，因此无字体许可证审查项（TECH-019 §10.5 第 2 条不适用）；若后续内嵌字体，须补登记许可证。
- **跨平台检查只能由 CI 完成**：开发机 `rustup target list --installed` 仅有
  `aarch64-apple-darwin`，因此三平台各自的 `cargo check --workspace --locked` 不在本机取证
  范围内（Linux / Windows 目标未安装）；本节其余自动化结论均来自 macOS 宿主，平台分支由
  `cross-platform` Job 的矩阵覆盖。
- **release 为 GUI 子系统**：`classveil-desktop` 的发布构建以 GUI 子系统链接，双击启动不再
  附带控制台窗口（JRX-TECH-013 §5.5）。一项代价：终端里直接跑 release exe 的
  `--version-json` 看不到输出（它无自己的控制台句柄，且不靠 `AttachConsole` 接回父进
  程——那是 FFI，`unsafe_code = "forbid"`），必须重定向或交给管道读取；终端诊断走 debug
  构建或 `classveil version`。启动失败已不静默（仅 Windows）：`report` 用 `as_raw_handle`
  发现 stderr 句柄为 `NULL`/`-1`（即无处可写）就用 `rfd::MessageDialog` 弹原生错误框；
  不能拿写入结果当判据，因为 `std` 对无效标准句柄会返回写入成功。§5.5 冒烟与 MSI 解包
  验证把子进程 stdio 接为管道，句柄有效，因此不会弹框卡住脚本。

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
| CopyPath 复制本页路径 | ⌘C | Ctrl+C | 按键 |
| PastePath 粘贴到本页路径 | ⌘V | Ctrl+V | 按键 |

规则（由测试固化，改动须同步本表）：

1. **一律声明 `Modifiers { command: true, .. }`**，`keystroke()` 在 macOS 生成 `cmd-…`、其余平台生成 `ctrl-…`，绑定表本身不做 `cfg!(target_os)` 分支。
2. **字母键必须带 command 修饰键**，裸字母不绑定，避免抢占文本输入。
3. **修饰键精确匹配**：多出的 Alt/Shift 使绑定不触发，而不是触发近似动作。
4. **剪贴板两项是普通按键绑定**：gpui 的键位表直接命中 `cmd-c` / `ctrl-c`，不再需要旧框架（egui-winit 把 ⌘/Ctrl+C 提前转成 `Event::Copy`）的特殊通道。`Cut` 仍有意不绑定——路径不应被"剪切"。
5. **文本框优先**：焦点落在 `TextInput` 时，其 `EntityInputHandler` 先消费按键，desktop 不抢夺；根节点的 key context 随浮层切换为 `OVERLAY_CONTEXT`，此时工作台区绑定不生效（Esc 归浮层）。
6. 与 §10.6 标准表的偏差：全选（Ctrl/⌘+A）与保存（Ctrl/⌘+S）无对应动作——desktop 无编辑区全选语义，导出/持久化统一由 Application Services 完成，不做"保存"动作，故不注册该两个按键。
7. macOS 的 ⌘Q 由系统级 Quit 处理（gpui 安装的应用菜单），与 ⌘W 关闭标签互不影响；关闭最后一个窗口不保证进程退出，故 `main` 用 `on_window_closed` 在 `windows().is_empty()` 时显式 `quit`（见 §6.6）。

## 4. 字体回退（TECH-019 §10.5）

`fonts::candidates(os)` 只列该操作系统自带的字体；未知 OS 返回空表（不探测、不假设）。

| 平台 | 候选顺序 |
|---|---|
| macOS | PingFang SC → Hiragino Sans GB → Arial Unicode |
| Windows | Microsoft YaHei → SimHei |
| Linux | Noto Sans CJK SC（`opentype/noto`）→ Noto Sans CJK SC（`google-noto-cjk`）→ WenQuanYi Micro Hei → Droid Sans Fallback |

语义：`bundled()` 先确定随框架分发的拉丁字体家族（主位不变），`install()` 再把首个"存在且可读"的候选注册进 `TextSystem` 作为回退，并用 `all_font_names()` 复核**是否真的注册成功**——报告只写文本系统承认的事实；无候选或读取失败 → 只保留内置字体并在「输出」面板报告原因，不 panic、不猜路径。首帧结果写入输出通道（`Workbench::output_lines()` 的 `字体链：` 行，手测时以该行为判据；状态栏不再携带自诊断段，见 TECH-013 §6.1）。

## 5. 对话框与拖放（rfd 决策登记）

- **决策变更**：M6 计划原定为"FileDialogPort trait + 原生接入留 M7"。实施现场已存在可用的原生对话框接入，经评审（2026-11-24）**保留 `rfd` 0.17**（`default-features=false` + `xdg-portal`，锁 0.17.2；0.18 需 rustc 1.92，超出当时 MSRV 1.88（现 1.89，结论不变）），trait 抽象随之取消。登记见 `docs/engineering/dependency-registry.md` 运行表与审计记录。
- 目标路由：`PickTarget::{InputFile, InputDirectory, DecompileFile, DecompileDirectory, ProjectDirectory, ExportDirectory}`；`for_drop(page, is_dir)` 决定拖放落点，目录型页面忽略拖入的文件，无路径字段的页面拒绝并提示（不猜意图）。
- 文件过滤固定为 `class` 与 `jar/zip/war/ear`，恰为 `runtime::detect_input_source` 能判定的类型集合。
- 起始目录取字段现值的父目录；空值/相对名/父目录不存在 → 交系统默认，不伪造位置。
- 拖放经根节点的 `on_drop::<FileDropEvent>`，由 gpui 提供路径（未引入额外依赖）；路径仍走同一 `PickTarget::for_drop` 决策表，框架事件不进决策层。

## 6. 手测清单

每项需在对应平台真实会话中勾选，结果记入 §7。

### 6.1 DPI 与布局（§10.4）

- [ ] macOS 100% / 200%（Retina）：输出面板的「界面缩放」行随缩放变化，源码区行高与行号对齐无裁切。
- [ ] Windows 100% / 150% / 200%，并在 150% 下拖拽窗口尺寸：布局不溢出、分页控件可达。
- [ ] Linux（X11 与 Wayland 各一次）`GDK_SCALE`/分数缩放：输出面板的「界面缩放」行与实际一致。
- [ ] 多显示器混合 DPI：窗口从 200% 屏拖到 100% 屏后文字清晰、无重新缩放导致的错位。
- [ ] 窗口缩至最小 720×420：导航栏 + 源码区仍可用，无重叠。
- [ ] 深色/浅色主题切换后 CJK 字形与语法配色均可读（TECH-013 §14.1）。

### 6.2 字体（§10.5）

- [ ] 三平台默认安装状态下反编译含中文注释/标识符的 class：无豆腐块（tofu）。
- [ ] 删除/隐藏首选候选字体（或 Linux 未装 Noto）后启动：输出面板报告 `no system CJK font found; using bundled fonts`，应用正常可用。
- [ ] 候选存在但不可读（权限收窄）：输出面板报告 `font fallback candidate could not be read`，不崩溃。

### 6.3 对话框与拖放（§10.3、§15.5）

- [ ] macOS：「文件」菜单与侧栏空状态/欢迎页上的打开入口弹出 NSOpenPanel，标题与 §5 路由一致；取消 → 状态栏显示 `selection cancelled`。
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

## 6.6 渲染面迁移（egui → gpui）手测项

- [ ] 三平台逐一核对 25 个 `Mark` 图标形状（`widgets::Mark` 由 `mark_prims()` 展开为 `Prim` 图元、经 `mark_element()` 成元素，另有 `Mark::None` 占位）：箭头、勾选、叉、点、状态形状与迁移前一致，无缺失或错位。
- [ ] 悬停提示缺口确认：工具栏 chip 与行内 marker 的 `on_hover_text` 在 gpui 0.2.2 无轻量等价物（tooltip 需 `AnyView` 层），迁移后只保留文本截断（`fit_text`），不做悬停说明。手测时确认这一降级可接受，否则按 TECH-013 §3.2 的约束另立任务。
- [ ] 固定栏高：标题栏（菜单栏）30px、状态栏 22px、活动栏 48px、侧栏 268px、面板 tab 条 24px 在缩放后仍不塌陷、不溢出（`flex_none()` + 显式高度，真值见 `style::layout`）。
- [ ] CJK 回退：含中文注释/标识符的产物不乱码，且内置拉丁字体仍是主位（Latin 字形不变）。
- [ ] 明暗主题切换：色值取自 `style.rs` 令牌，切换后菜单栏/下拉层/源码区/状态栏对比度与迁移前一致。
- [ ] 拖放 `.jar` 落到 Inputs / Decompile 的路径框，路径写入后立即可反编译。
- [ ] ⌘/Ctrl 快捷键与 Settings 页帮助面板文案逐条一致（§3 表）。
- [ ] 关闭主窗口后进程干净退出（0.2.2 需显式 `quit`，见 `main.rs`）：`pgrep classveil-desktop` 无残留。
- [ ] 直接 exec 二进制（非 `.app` bundle）时确认窗口正常连续刷新：gpui 的帧由 CVDisplayLink 驱动，而 display link 只在窗口上报可见时启动，进程未被激活就会停在首帧（基线采集时实测到，见 `m7-performance-baseline.md` §10.2）。
- [ ] macOS 默认构建路径跑一次：在装有 Metal Toolchain 的宿主上（`xcode-select -p` 指向完整 Xcode 且 `xcrun -sdk macosx metal --version` 有输出）**不带** `runtime-shaders` 执行 `cargo run -p classveil-desktop`，确认内嵌 `shaders.metallib` 的首帧与滚动正常。迁移期的本机全部编译、测试与 §10 性能数据均取自 `runtime-shaders` 构建（见 `m7-performance-baseline.md` §10.5），发布形态实际使用的默认路径尚无运行证据；`ci.yml` 的 cross-platform macOS job 已加条件式工具链 preflight，它只保证能编译，不代替本项对像素的确认。
- [ ] Windows 图标与「打开方式」（JRX-TECH-018 §6.3）：在资源管理器里确认 `classveil-desktop.exe` 显示 Classveil 图标而非通用应用页；把 `.jar` 的「打开方式」指向该 exe 后双击，工作台窗口内出现该 jar 的反编译任务（标题栏 / 任务栏同样带图标）。安装包**不**注册 ProgID，也不改 `.jar` 的既有默认打开程序。本项在 2026-12-02 有过第二次失败，成因与 argv 和图标都无关：启动路径抢在会话项目创建完成之前提交，`register_input` 判未知项目，于是字段里有 jar、右侧仍是冷启动提示（JRX-TECH-013 §5.5.1）；判据取「窗口内出现任务并展开出源码」，不是「窗口打开了」。
- [ ] Windows 开始菜单条目（JRX-TECH-018 §6.3）：装完后在开始菜单里搜 Classveil，确认条目存在、图标是 Classveil 而非通用页，且启动的是 `<安装目录>\bin\classveil-desktop.exe`。这一项在 2026-12-02 之前必然失败——快捷方式被 WiX v2 遗留目录名挂到了源盘根目录，不是图标问题。
- [ ] Windows 发布形态的启动面（JRX-TECH-013 §5.5）：双击或从开始菜单启动 `classveil-desktop.exe`，确认**只有工作台窗口、没有控制台窗口伴随**且首帧正常；同时确认 `bin\classveil-desktop.exe --version-json > version.json` 重定向时有内容（终端直跑无输出为预期行为，不是缺陷）。再跑一次失败路径：无控制台地启动 `classveil-desktop.exe --home`（缺值），确认弹出标题为 `Classveil Desktop` 的错误框、正文带 `--home needs a directory`，点确定后退出码为 1——本项只在能弹窗的桌面会话里算验过，管道调用不弹框同样是预期行为。

## 7. 复核记录

| 日期 | 环境 | 命令/结论 |
|---|---|---|
| 2026-11-24 | macOS（Apple Silicon，无显示器 CI 等价 headless） | `cargo test -p classveil-desktop`：61 lib + 28 集成 + 2 version 全通过；`cargo test -p classveil-platform`：19 通过；`cargo clippy --workspace --all-targets -- -D warnings` 干净。三平台字体/快捷键/对话框分支均在 mac 宿主上经注入谓词覆盖。 |
| 2026-11-24 | 同上 | 遗留 rfd 改动经评审保留（§5 决策登记）；`cargo deny check licenses bans sources` 与 `cargo audit --no-fetch` 复核通过，锁文件净增 rfd / block2 0.6.2 / pollster 三包。 |
| 2026-11-28 | macOS（Apple Silicon，`--features runtime-shaders`） | 渲染后端由 egui/eframe 迁移至 gpui `=0.2.2` 后的等价复跑：`cargo test -p classveil-desktop --features runtime-shaders` → 125 lib + 28 集成（DT-001~028 无回退）+ 5 gpui 冒烟 + 3 version 全通过；`cargo clippy -p classveil-desktop --all-targets` 干净；`cargo deny check licenses bans sources` ok（新增 cbindgen/dwrote/ar_archive_writer/libfuzzer-sys 四项例外与 CC0-1.0 全局放行，撤销 epaint_default_fonts 例外，BSL-1.0 重新归因到 ryu）；egui/eframe/epaint/egui-winit/winit/arboard/clipboard-win/error-code 已全部退出 `Cargo.lock`。新增自动化：首帧渲染不 panic、keystroke→action→notify、TextInput 输入回读、两套 keymap 可解析、fonts 适配器只声明文本系统认可的族、空闲 60 秒渲染次数为 0。§6.6 为迁移新增的三平台手测项，待执行。本轮另按计划的量化判据补了两项 headless 断言：`an_idle_shell_repaints_never`（虚拟推进 60 秒重绘次数不变）与 `the_last_page_of_a_thirty_thousand_line_file_lexes_only_its_own_window`——后者当场打出一个真缺陷：`SourceBody::spans()` 的 `anchors` 是逐行连续推进的，直接跳末页会把前 29 999 行全部送入着色器。修法是利用「跨行状态只剩 `in_block_comment`」这一事实把状态推进（`highlight::block_comment_tail()`，纯字符扫描）与完整着色解耦，再加行级 span 缓存；末页单帧 lexing 由 29 999 行降到 150 行（≤ 可见行 + 8），两个函数的状态等价性由 `block_comment_tail_matches_the_colorer_state` 逐行守死（含藏在行注释/字符串/字符字面量/转义符后的注释标记）。全 workspace 串行复跑：1358 passed / 0 failed、clippy `--locked -D warnings` 干净、`cargo doc --no-deps` 与 doc tests 通过、`scripts/architecture-check.py` PASS、truth-check（fixture 语料）15/15 导出 / javac 0 / 占位符全 0 / methods 129/129，与迁移前基线数值完全一致（迁移不触碰引擎，此项为回归护栏）。 |
| 2026-11-28 | macOS（Apple Silicon，release 双二进制对照） | 计划判据 4 的三项相对数字用 `git worktree` 在迁移前提交 `f550b7c` 上实测采集（两侧插入逐字相同的临时探针，采完即删）：单帧 UI pass P95 0.112 → 0.083 ms（74%，绝对值低于 8 ms 闸门两个数量级）、峰值 RSS 162.6 → 159.7 MB（98%）、冷启动到首帧 475 → 518 ms（1.09×）。**「≤ 基线 40%」与「≤ 基线 80%」两条未达标**，成因是单页最多 100 行、每帧成本由固定外壳主导；已达标的是空闲 240 → 0 帧/分钟、末页单帧 lexing 29 999 → 150 行、每帧 clone → 0。方法、对照样本与测量边界见 `m7-performance-baseline.md` §10。未达标两项经用户决策改为**绝对值 + 不回退**判据（P95 ≤ 8 ms 且不比基线差、RSS ≤ 基线），修订后的六项全部通过，记录在 §10.6；原 40% / 80% 目标值保留为未达标记录，不改写。 |
| 2026-12-02 | Windows x64（本机、release 产物） | 桌面改为 GUI 子系统（JRX-TECH-013 §5.5）后的启动面取证：PE `Subsystem` 实测 `classveil-desktop.exe` = 2（WINDOWS_GUI）、`classveil.exe` = 3（console，未受影响）；以 `DETACHED_PROCESS`（完全无控制台）跑 `--version` / `--version-json` 退出码 0、`--home`（缺值，走 `report` 错误路径）退出码 1，均无 101 panic（证明 `emit`/`report` 的丢弃写入结果必要且充分）；无参脱离控制台启动后 `EnumWindows` 见到 `title='Classveil' class='Zed::Window'` 客户区 1280x800、无控制台窗口伴随，`PostMessage(WM_CLOSE)` 后退出码 0（§3.3 优雅关闭在 GUI 子系统下仍成立）；经管道调 `--version-json` 返回 465 字节合法 JSON（WF-009 契约与 `scripts/package.py` 的 §5.5 冒烟、MSI 解包验证同走此路径，因此不受子系统切换影响）。本轮只验证到窗口存在与退出链，像素级首帧内容仍属 §6.6 手测项。 |
| 2026-12-02 | Windows x64（本机、release 与 `dist/` 产物） | 启动失败改为可见提示（JRX-TECH-013 §5.5 第三条）：`report` 在 stderr 不可达时用 `rfd::MessageDialog` 弹原生错误框。**纠正上一行的推断**：无控制台句柄下 `writeln!` 返回的是 `Ok` 而非 `Err`——`std` 对无效标准句柄“假装已写入”并丢弃字节，所以“没有 101 panic”只说明未崩、不说明送达；判据因此取 `std::io::stderr().as_raw_handle()`（安全 API，只与 `0`/`-1` 比较，不入 FFI），而首版按写入结果实现的版本实测永不触发（进程已退出且 `EnumWindows` 查无对话框）。取证：解包 `dist/classveil-desktop-windows-x64.zip` 后 exe `Subsystem` = 2；脱离控制台跑 `--home`（缺值）出现 caption `Classveil Desktop` 的对话框，正文为 `--home needs a directory` + `Executable: <路径>`，弹框期间进程阻塞、`PostMessage(WM_CLOSE)` 后退出码 1；管道场景不弹框（`capture_output` 立即返回 rc 1、stderr 带原文），`--version-json` 经管道仍为 465 字节合法 JSON rc 0。选 rfd 而非新依赖 / `MessageBoxW` FFI 的依据是源码核对：本 workspace 关掉了 `common-controls-v6`，rfd 的 Windows 后端因此走 `MessageBoxW` 而非 COM shell，不需 STA 公寓线程，不受 gpui MTA 后台池陷阱影响。门禁：`cargo test -p classveil-desktop` 203 lib + 5 bin（新增 2 条）+ 33 集成 + 5 冒烟 + 3 version 全通过；`cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`architecture-check.py` 均干净/PASS；`python scripts/package.py` rc 0，4 产物 SHA256 独立复核 4/4 OK，MSI 解出的 GUI exe 仍答 `--version-json`。macOS / Linux 无句柄可问，仍只走 stderr（已写入 §5.5 边界）。 |
| 2026-12-02 | Windows x64（本机，Skill 交付面 + 合并安装包门禁复跑） | 把顶注那句“预存在的失败”落到可核对的粒度：`cargo test --workspace --locked --no-fail-fast` 得 1398 passed / 6 failed，其中 **5 条为顶注所指的 POSIX 绝对路径判定**（`classveil-application::bootstrap::paths::tests` 三条、`artifact::tests::display_name_rejects_traversal`、`classveil-platform::directories::tests::display_path_is_lossy_and_separate`；三个源文件相对 HEAD 未改动，失败由 `Path::is_absolute()` 在 Windows 上视 `/tmp/cv` 为相对路径所致，`DisplayName::new("/etc/passwd")` 在 Windows 上返回 `Ok` 属同一判定的生产侧缺口），**1 条为时序抖动**（`st_006_cancellation_mid_run_converges_in_budget`：并发全量跑一次通过、隔离单线程跑三次为失败/通过/失败，本机该运行快于测试固定 40 ms 取消延时，信号落在收尾处 → `status=Cancelled` 而 `cancellation_count=0`）。本轮改动面自身全绿：`cargo fmt --all --check` 0、`cargo clippy --workspace --all-targets --locked -- -D warnings` 0 error、`cargo test --workspace --doc --locked` 0、`architecture-check.py` PASS、CT 8/8、SK 24/24、CE 6/6、CLI bin 单测 32/32、`cli_integration` 20/20。取证中暴露并修掉一处真问题：CE-006 的 `documented_commands()` 是按目录通配收集 `Arguments:` 块的，新增的 `install-skill.md` 因此被卷进来（报“占位符未登记”），而它的命令写真实 agent 目录、绝不该由测试执行——改为 `NOT_CE006_EXECUTABLES` 显式声明跳过 + 未登记文档仍然判失败，机制已写入契约 §7。 |
| 2026-12-02 | Windows x64（本机，图标 + 「打开方式」传参，重新打包） | 两个用户可见症状一并修掉并取证。**症状一（双击 `.jar` 无反应）根因不在启动**：`main.rs` 的 `startup_home()` 把非 `--home` 的 argv 全部丢弃，资源管理器只传 `classveil-desktop.exe C:\x\app.jar` 一个参数，于是进程起来了、窗口画了、请求被扔了。改为 `StartupRequest::parse()`：裸位置参数即输入、`--open <path>` / `--open=<path>` 为显式写法、`--home` 语义与原文案不变；输入路径绝对化（`--home` 刻意不绝对化，数据根的相对路径规则归 `DesktopBootstrap`/平台层），不存在的路径直接报 `nothing to open at X`，去重后交给 `open_startup_paths → apply_drop → submit_decompile`，即与拖放同一条已验证链。**症状二（无图标）**：gpui 0.2.2 无窗口图标 API，`platform/windows/platform.rs::load_icon()` 只 `LoadImageW(GetModuleHandleW(None), MAKEINTRESOURCE(1), IMAGE_ICON)`，所以图标必须躺在 exe 自己的 PE 资源里。`packaging/make-icon.py`（纯标准库，16/20/24/32/40/48/64/128 走 DIB、256 走 PNG，`--check` 全 `unchanged`，产物 114 700 bytes / 9 槽）+ `apps/classveil-desktop/build.rs`（`rc.exe` 编 `1 ICON` 与 `VS_VERSION_INFO`，`cargo:rustc-link-arg-bins`，找不到 rc 只发 `cargo::warning`，不阻断无 SDK 宿主）。**纠正一个此前的错误论断**：上一轮我说 gpui 的 link-arg / manifest 不会传播到下游 exe——不成立，实测成品资源表含 `RT_MANIFEST`（PerMonitorV2 + Common-Controls 6，来自 gpui 自己的 build script），因此本 crate 不重复嵌 manifest。**PE 探测**（`scripts/package.py` 的 `pe_resource_ids`/`check_desktop_resources`）踩过三处格式坑：`IMAGE_DATA_DIRECTORY` 条目是 `(rva, size)` 地址在前；节表起点是 optional header + `SizeOfOptionalHeader`（u16 @ pe+20）而非定长 224/240；资源树根层每一项都是子目录（高位标记），类型 id 只能从根层 entry 的 ident 收。取证：`target/release/classveil-desktop.exe` 与从 `dist/classveil-desktop-windows-x64.zip` 解出的 exe 均报 `version + RT_GROUP_ICON, RT_VERSION, RT_MANIFEST`（类型 id `[3, 14, 16, 24]`）；MSI 内 `packaging/classveil.ico` 逐字节内嵌命中、`ARPPRODUCTICON` 与 `ClassveilIco` 均在，`product.wxs` 的开始菜单 `<Shortcut Icon="ClassveilIco" IconIndex="0"/>` 与 `<Icon SourceFile>` 指向同一份资产。安装包**不**注册 ProgID、不改 `.jar` 既有默认打开程序（已确认范围）。门禁：`cargo fmt --all --check` 0、`cargo clippy --workspace --all-targets --locked -- -D warnings` 0、`architecture-check.py` PASS、`cargo test -p classveil-desktop --locked` 203 lib + 9 bin（新增 4 条 argv 用例）+ 33 集成 + 7 冒烟（新增 2 条启动路径用例）+ 3 version 全通过；`cargo test --workspace --locked --no-fail-fast` 仍只剩既有 5 条 Windows POSIX 路径判定失败（同第 162/163 行）；`python scripts/package.py --installer msi` rc 0 → 4 产物。**仍未验**：Explorer / 标题栏 / 任务栏的目视图标、真实双击落点、图标像素观感——属本文件 §6.6 与 JRX-TECH-018 §22 手测项，需在桌面会话里勾选。 |
| 2026-12-02 | Windows x64（本机，安装面：1638 与开始菜单快捷方式） | 用户报「装不上，提示已经安装了该产品的另一个版本」，查成两条独立缺陷并各自取证。**其一，身份规则**：`product_code()` 种子只有 `package/version/target`，12:23 那份与 14:32 这份 ProductCode 相同（`{1B900E17-…}`），而 `<Package>` 未写 `Id`，WiX 每次随机 PackageCode——同产品不同包、版本仍是 1.0.0，Windows Installer 回 1638，`<MajorUpgrade>` 救不了（只在版本严格更高时触发），这违反 `product_code()` 自己注释里写的「同一版本号不得承载不同内容」。修法是把 PackageCode 也按 uuid5 固定（`package_code()`），实测装上的 `PackageCode = {0DDE65F7-…}` 与 `package_code('classveil','1.0.0-rc.1','x86_64-pc-windows-msvc')` 逐字相等。**取证中自己踩的坑要记下**：校验时拿 `1.0.0` 而不是发布版本号 `1.0.0-rc.1` 去算，一度得出「固定没生效」的错误结论；`msiexec /l*v` 写的是 UTF-16，按 utf-8 读会让所有关键字探针假报 0 命中。另确认 `classveil` 与 `classveil-desktop` 是两个不同 UpgradeCode（`{6D9C23C4-…}` / `{7710027A-…}`），合并包无法自动替换旧包，旧条目 `{AFB4698A}` 已实测卸载（`MsiGetProductInfo` 转 1605）。**其二，开始菜单快捷方式从来没建在正确位置**：wxs 用的是 WiX v2 遗留目录名 `MenuProgramsFolder` / `APPSTARTMENU`，Windows Installer 没有对应属性，整棵树被当相对路径挂在 TARGETDIR 下，安装日志实测 `APPSTARTMENU = F:\Classveil\`——`.lnk` 落在源盘根目录，开始菜单里查无此项（图标做得再对也看不见）。改为 `ProgramMenuFolder` + 子目录 `STARTMENUDIR` 后日志给出 `C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Classveil\`，`Classveil.lnk`（2 191 bytes）实测存在，垃圾目录 `F:\Classveil` 由卸载的 RemoveFolder 清掉。WiX 的 ICE38/ICE43/ICE57 因 `ProgramMenuFolder` 视为 per-user 而拒绝 HKLM KeyPath（`light` 报 LGHT0204 硬失败），取舍是把 KeyPath 改 HKCU 满足检查、保留 ICE 闸门而非 `-sice:` 关闭，并按 MSI 组件规则换掉 `component_code` 种子为 `start-menu-per-user`；残留不对称（机器级数据 + 安装用户态 KeyPath，换账号 repair 不可见）写进注释与 §6.3。**执行链**：一次 UAC 提权内顺序 `msiexec /x`（旧 desktop、已装合并包）+ `/i` 新包，三步 rc 均 0，装完 `MsiQueryProductState = 5(local)`，`C:\Program Files\Classveil\bin\classveil-desktop.exe` 由 12:23 的 13 668 864 bytes（PE 探测直接抛 `carries no RT_GROUP_ICON`，即用户看到无图标的原因）换成 13 791 744 bytes 且报 `version + RT_GROUP_ICON, RT_VERSION, RT_MANIFEST`，`--version-json` rc 0。`python scripts/package.py --skip-build --installer msi` rc 0 出 4 产物、`architecture-check.py` PASS、`package.py` 在 `-W error::SyntaxWarning` 下编译干净（注释里的 Windows 反斜杠曾触发 `\P` 转义告警，已改正斜杠）。Explorer 目视图标与真实双击 `.jar` 仍属本文件 §6.6 手测项。 |
| 2026-12-02 | Windows x64（本机，双击 jar 不反编译：启动抢在项目之前） | 图标与窗口都正常后用户报「但是不反编译」，截图特征为资源管理器挂着 `LETTUCE-3.4.2.FINALJAR`、徽标 `0`、右侧仍是冷启动提示。**对照实验先排除引擎**：`classveil decompile jar <同一 jar>` `--output json` 得 rc 0、`status: partial`、`classes.total 217 / completed 30 / partial 187 / failed 0`，源码正常写出，所以缺陷在桌面提交链。读码定位：`explorer_empty_line()` 那句冷启动对应 `tasks == ViewState::Empty` 且 `cold_start` 要求 `selected_task.is_none()`，而 `apply_message` 里 `TaskSubmitted` 必然把 `selected_task` 置上——即“任务从未提交”。链条是 `Workbench::new` 只 `reload_projects()` 排队，`selected_project` 要等 `Loaded::Projects`/`Loaded::Created` 才赋值；`open_startup_paths` 在这段间歇里 `submit_decompile`，`project_id()` 回落字面量 `DEFAULT_PROJECT = "desktop"`，`drive()` 第一步 `register_input` 判未知项目返回 `Err`，`run()` 只发 `ActionFailed`（一条状态栏句子），任务不建。拖拽不受影响因为拖时项目已就位；这也说明该缺陷只在双击路径复现。**修法**：新增 `pending_open` 字段，`open_startup_paths` 在项目未就绪时只存不提交，`apply_loaded` 在 `selected_project` 由无到有的两处调用 `flush_pending_open` 放行；不改同步建项目（会在 UI 线程等存储，违 §7.1），不用计时器。**测试补强**：原冒烟断言只看 `decompile_field()`，恰好无法区分“参数丢了”和“提交了但失败”，改为断言 `selected_task()` 出现；并新增 `a_launched_jar_ends_up_as_readable_source`——用 dev-only `zip`（CLI-007 已有同用法）现造 stored jar，断到 `BodyPlan::Loaded` 的 `classes == 2` 且 `rows > 0`，这是桌面全量服务图首次执行 `InputSource::Archive`（CLI 走 store-free `build_oneshot`，不能替它作证）。两条均在临时退回旧实现时失败（分别 2.17 s、6.45 s），恢复后通过。等待用 `run_until_parked` + 5 ms 真实睡眠轮询，因生产者都是 `std::thread`。**一条负面结论**：以 `CLASSVEIL_LOG_LEVEL=debug` 重定向 stderr 跑新旧两个 exe，二者的 classveil 自有日志完全相同（只有 `classveil desktop started launched_with=1` 与字体 WARN），任务链不产生任何日志，`--home` 目录也保持空（会话在内存，符合设计），因此“双击是否反编译”无法靠日志外部观测，只能靠 UI 内断言——记为 §6.6 手测项存在的原因。**门禁**：`cargo fmt --check -p classveil-desktop` 0、`cargo clippy -p classveil-desktop --all-targets --locked -- -D warnings` 0、`cargo test -p classveil-desktop --locked` 203 lib + 9 bin + 33 集成 + 8 冒烟 + 3 version 全通过、`architecture-check.py` PASS、`python scripts/package.py --installer msi` rc 0 出 4 产物（`target/release/classveil-desktop.exe` 15:22:06 / 13 792 256 bytes 晚于 `app.rs` 15:19:04，制品含最终代码）。`Cargo.lock` 净增一行（desktop dev-dep 边 `zip`，包已在锁内，无新包），依赖登记表 zip 行补了 dev-only 消费方说明。**未装到机器上**：本机 `ShellExecuteExW(verb=runas)` 对 `python.exe` 与 `cmd.exe` 一律返回 `ERROR_ACCESS_DENIED(5)`（`IsUserAnAdmin` 为 0），提权安装在此环境不可行；用户需先在「应用和功能」卸载 Classveil 再装 `dist/classveil-windows-x64.msi`（版本号未变而 PackageCode 已固定，新旧两份包身份完全相同，按 §3.1 的规则变更内容必须换版本号或先卸载——「同身份会走 repair 而非写入新内容」这一步是按 MSI 语义推断，本轮未实测），或用免管理员的 `dist/classveil-desktop-windows-x64.zip` 解包后把 `.jar` 的「打开方式」指向该 exe。 |
| — | Windows / Linux 真实桌面 | §6 手测项待执行人填写。 |
