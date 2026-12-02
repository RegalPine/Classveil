# JRX-TECH-013《桌面应用架构规范》

- **规范编号**：JRX-TECH-013
- **规范名称**：Desktop Architecture Specification
- **所属系列**：JRX-TECH
- **版本**：1.0
- **状态**：设计基线
- **适用产品**：Classveil Desktop
- **技术基线**：Rust + gpui（`=0.2.2`，crates.io 官方发布，Zed 出品；渲染后端与事件循环，见 ADR-013）
- **前置规范**：
  - JRX-TECH-001《技术架构总体设计规范》
  - JRX-TECH-002《Rust Workspace 总体结构规范》
  - JRX-TECH-003《Crate 边界与依赖治理规范》
  - JRX-TECH-004《Core Engine API 规范》
  - JRX-TECH-006《Application Services 架构规范》
  - JRX-TECH-007《Task Runtime 架构规范》
  - JRX-TECH-008《Pipeline Execution Runtime 规范》
  - JRX-TECH-009《Resource & Cancellation Runtime 规范》
  - JRX-TECH-011《SQLite 数据架构规范》
  - JRX-TECH-012《分析产物存储架构规范》

> **顶注（2026-12-01，JRX-TECH-010 ADR-012）**：本文的界面/交互/渲染基线仍有效，但其中一切
> 假定桌面端持有或读写持久化状态的内容（启动流程中的目录/数据库/迁移/Artifact Storage 初始化、
> 关闭时的数据库释放、“允许持久化”的工作区状态）均已**未接线**：桌面使用与 CLI 同一个
> `ApplicationContext`，其仓库全为内存适配器，启动不创建任何目录或文件，关闭无东西可刷新。
> 冷启动不读回上一轮的任务、结果或产物：历史任务不展示。下文相应章节已逐项标注。

---

## 1. 建设目标

### 1.1 建设背景

Classveil Desktop 是 Classveil 的图形化桌面应用。

桌面应用负责为用户提供：

- 项目管理。
- Java 文件与 JAR 导入。
- Class 文件浏览。
- Java 反编译。
- 字节码浏览。
- AST 与 IR 浏览。
- 控制流和数据流分析结果展示。
- 诊断信息展示。
- 反编译质量评估。
- 分析任务管理。
- Artifact 管理。
- 源码检索与导航。
- 结果导出。

桌面端必须复用 Classveil Application Services 和 Core Engine，不得重新实现业务逻辑。

### 1.2 设计目标

1. 建立独立 Desktop Presentation Layer。
2. 统一 gpui 应用结构。
3. 建立视图、状态和事件管理机制。
4. 建立 UI 与 Application Services 的调用边界。
5. 支持长时间运行的分析任务。
6. 支持异步操作与 UI 帧循环协调。
7. 支持大型源码和分析结果的渐进式展示。
8. 支持多工作区、多面板布局。
9. 支持跨平台运行。
10. 保持 Desktop 与 CLI 的业务能力一致。

### 1.3 非目标

本规范不负责：

- Engine 算法实现。
- Application Services 内部业务流程。
- CLI 命令设计。
- Agent Skill 指令设计。
- 数据库 Schema。
- Artifact 文件格式。
- 自定义图形渲染引擎。
- 云端协作。
- 多用户远程会话。

---

## 2. 总体架构

### 2.1 架构定位

Desktop 属于 Presentation Layer。

其职责是将用户交互转换为 Application Commands，并将 Application Query 和 Events 转换为可视化界面。

```mermaid
flowchart TB
    USER["User"]

    subgraph Desktop["Classveil Desktop"]
        SHELL["Application Shell"]
        ROUTER["View Router"]
        VIEWS["Views"]
        STATE["Presentation State"]
        ADAPTER["Application Adapter"]
        EVENTS["Event Dispatcher"]
    end

    subgraph Application["Application Layer"]
        CMD["Command Services"]
        QUERY["Query Services"]
        TASK["Task Runtime"]
        PIPE["Pipeline Runtime"]
    end

    subgraph Core["Core Platform"]
        DOMAIN["Domain"]
        ENGINE["Core Engine"]
        INFRA["Infrastructure"]
    end

    USER --> SHELL
    SHELL --> ROUTER
    ROUTER --> VIEWS
    VIEWS --> STATE
    VIEWS --> ADAPTER
    ADAPTER --> CMD
    ADAPTER --> QUERY
    CMD --> TASK
    TASK --> PIPE
    PIPE --> ENGINE
    CMD --> DOMAIN
    QUERY --> INFRA
    EVENTS --> STATE
    CMD --> EVENTS
    TASK --> EVENTS
```

### 2.2 分层职责

| 层次 | 主要职责 | 禁止事项 |
|---|---|---|
| Application Shell | 应用启动、窗口生命周期 | 实现业务逻辑 |
| View Router | 页面和视图导航 | 操作 Engine |
| Views | UI 组件和交互 | 直接访问 SQLite |
| Presentation State | UI 状态 | 充当业务数据库 |
| Application Adapter | 调用 Application API | 实现分析算法 |
| Event Dispatcher | 应用事件转换 | 修改 Engine 内部状态 |
| Application Services | 用例执行 | 依赖 gpui |

### 2.3 核心原则

- UI 只负责呈现和交互。
- Application Services 是业务操作唯一入口。
- Presentation State 只保存界面状态。
- Domain 不依赖 gpui。
- Engine 不依赖 gpui。
- Infrastructure 不依赖 UI 组件。
- Desktop 不得绕过 Application Services 访问数据库。

---

## 3. 技术选型

### 3.1 核心技术

| 技术 | 职责 |
|---|---|
| Rust | 应用开发语言 |
| gpui | 保留模式（retained mode）GUI 框架，Zed 出品，Classveil 桌面的渲染后端 |
| Entity / Context | gpui 的视图所有权单元（`Entity<T>`）与其读写上下文（`Context<T>`），失效由 `Context::notify` 声明 |
| Element / Render | gpui 的绘制契约：视图实现 `Render`，返回 `impl IntoElement` 的元素树 |
| Tokio 或受控线程执行器 | 后台异步任务 |
| clap | 不属于 Desktop，供 CLI 使用 |
| SQLite | 通过 Application/Infrastructure 访问 |
| Filesystem | 通过 Artifact API 访问 |

### 3.2 gpui 选型原则

gpui 适合构建：

- 多面板桌面工具。
- 代码分析工作台。
- 结构化信息浏览器。
- 调试与诊断工具。
- 自定义可视化界面。

Classveil 的界面主要由菜单栏、树形导航、代码编辑/浏览区域、分析面板、诊断面板和任务面板构成。

选型约束（迁移后新增，均为 0.2.2 实测结论）：

- **依赖形态**：只取 crates.io 官方发布的 `gpui = "=0.2.2"`（Apache-2.0）。不用 `gpui-ce`（其 MSRV 1.95 高于 workspace 的 1.89），不用 git 依赖（`deny.toml` 的 `unknown-git = "deny"`），不用第三方组件库（gpui-component / gpui-kit），避免第二套主题令牌体系。
- **不提供输入控件**：0.2.2 的 `gpui` crate 内没有文本框（Zed 的 `ui_input` 在上层 crate），故 `src/input.rs` 自实现 `TextInput`，走 `EntityInputHandler` 接住 IME 与选区；表格同理由 `src/widgets.rs` 的 `uniform_list` 组合承担。
- **不提供图标/形状库**：形状类绘制用官方 `canvas()`，图标形状集中在 `widgets::Mark`，色值真值仍锁在 `style.rs` 令牌层。
- **不提供原生 menubar 与 Popup**：0.2.2 没有菜单条和浮层容器，菜单栏与下拉层均由 `src/app.rs` 在窗口内自绘（见 §6.2）；等价于 VS Code 的 `titleBarStyle: custom`。
- **平台前置**：Linux 需 FreeType 与 FontConfig 开发包（gpui 的文本后端经 zed-font-kit 链接系统库）；macOS 需 Metal 工具链编译内嵌着色器，或使用 `runtime-shaders` 特性改为运行期编译；Windows 需资源编译器（`embed-resource`）。
- **不引入 `unsafe`**：本 crate 保持 `#![forbid(unsafe_code)]`，gpui 自身的 FFI 不在本 crate 边界内。

### 3.3 UI 框架约束

- 不将 gpui 的 `Entity`/`Context` 传入 Domain。
- 不将 gpui 的 `Entity`/`Context` 传入 Engine。
- 不在 UI 渲染函数中执行阻塞式分析。
- 不在 UI 帧循环中执行大型文件读取。
- 不通过全局可变状态管理业务数据。
- 不允许组件绕过统一 Application Adapter 调用底层设施。

### 3.4 异步运行时

桌面应用需要支持：

- 长时间分析。
- 多任务并发。
- 文件导入。
- 大型 Artifact 读取。
- 后台索引。
- 取消任务。
- 任务状态更新。

异步运行时必须统一管理，避免每个 UI 组件自行创建独立 Runtime。

V1 可采用：

- 一个受控 Tokio Runtime，或者
- 专用后台线程池与消息通道。

具体采用哪种实现，应结合 TECH-007、TECH-008 的运行时实现统一确定。

不得在 UI 帧循环中创建和销毁 Runtime。

---

## 4. Workspace 工程结构

### 4.1 目录设计

建议 Desktop Crate 采用以下结构：

```text
crates/
└── classveil-desktop/
    └── src/
        ├── main.rs
        ├── lib.rs
        │
        ├── app/
        │   ├── mod.rs
        │   ├── application.rs
        │   ├── shell.rs
        │   └── lifecycle.rs
        │
        ├── bootstrap/
        │   ├── mod.rs
        │   ├── container.rs
        │   └── configuration.rs
        │
        ├── presentation/
        │   ├── mod.rs
        │   ├── state/
        │   ├── routing/
        │   ├── commands/
        │   └── events/
        │
        ├── views/
        │   ├── dashboard/
        │   ├── project/
        │   ├── explorer/
        │   ├── decompiler/
        │   ├── bytecode/
        │   ├── analysis/
        │   ├── diagnostics/
        │   ├── tasks/
        │   └── settings/
        │
        ├── components/
        │   ├── toolbar/
        │   ├── navigation/
        │   ├── tabs/
        │   ├── tree/
        │   ├── code_viewer/
        │   ├── graph_viewer/
        │   ├── data_table/
        │   └── status_bar/
        │
        ├── adapters/
        │   ├── application/
        │   ├── events/
        │   └── models/
        │
        ├── theme/
        ├── localization/
        └── resources/
```

### 4.2 模块职责

| 模块 | 职责 |
|---|---|
| app | 应用生命周期 |
| bootstrap | 依赖装配 |
| presentation | UI 状态和交互协调 |
| views | 页面 |
| components | 可复用 UI 组件 |
| adapters | Application API 适配 |
| theme | 视觉主题 |
| localization | 国际化 |
| resources | 静态资源 |

### 4.3 模块边界

View 不得直接持有 SQLite Connection。

View 不得直接持有 Core Engine 实例。

View 通过 Application Adapter 使用 Application Services。

---

## 5. 应用启动与生命周期

### 5.1 启动流程

```mermaid
flowchart TD
    A["Process Start"] --> B["Load Configuration"]
    B --> C["Initialize Logging"]
    C --> D["Resolve Application Paths"]
    D --> H["Initialize Application Services"]
    H --> I["Build Dependency Container"]
    I --> J["Initialize gpui Application"]
    J --> K["Render Main Window"]
```

已随 ADR-012 从启动流程中移除的步骤：创建数据目录、打开 SQLite、执行迁移、初始化产物文件库。
路径仅被推导用于上报（`data_root`/`config_dir`/`logs`），不存在对应的磁盘对象。

### 5.2 Bootstrap 职责

Bootstrap 负责：

- 读取配置。
- 初始化日志（仅控制台）。
- 初始化数据目录。（未接线：不创建目录，仅推导上报路径）
- 初始化数据库。（未接线：无数据库）
- 初始化 Artifact Storage。（未接线：产物字节在内存适配器中）
- 初始化 Application Services。
- 创建依赖容器。
- 创建 Desktop App。

### 5.3 生命周期

```mermaid
stateDiagram-v2
    [*] --> Starting
    Starting --> Running
    Running --> ShuttingDown
    ShuttingDown --> Stopped
    Starting --> Failed
    Running --> Failed
    Failed --> ShuttingDown
```

### 5.4 关闭流程

应用关闭时：

1. 停止接受新的用户操作。
2. 检查活动任务。
3. 根据用户选择取消或等待任务。
4. 发出协作式取消请求。
5. 等待有限时间的资源释放。
6. 保存允许持久化的 UI 状态。（未接线：当前无任何 UI 状态写盘）
7. 关闭后台任务接收通道。
8. 关闭数据库和存储服务。（未接线：无库句柄可关，内存仓库随 `Arc` 释放）
9. 释放 gpui 资源（`Application::on_window_closed` 中窗口清空后显式 `quit`；0.2.2 关闭最后一个窗口不保证进程退出）。

不得在窗口关闭回调中无限等待任务完成。

### 5.5 进程形态与输出面

发布构建以 GUI 子系统链接（`apps/classveil-desktop/src/main.rs` 的
`#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`）。依据是
JRX-TECH-018 §6.3 的桌面应用形态要求：从资源管理器或开始菜单启动时不得附带一个
控制台窗口。

| 构建 | 子系统 | 控制台输出 |
|---|---|---|
| debug（`cargo run -p classveil-desktop`） | console | 可见；tracing 日志的唯一落点（JRX-TECH-010 ADR-012） |
| release（发布包） | GUI | 仅当调用方重定向 stdio 时可得——`scripts/package.py` 的 §5.5 冒烟走管道 |

三条由此产生的实现约束：

- `--version` / `--version-json` 与所有启动失败提示必须走丢弃写入结果的 `emit` /
  `report`，不得用 `println!` / `eprintln!`。两个宏在写入返回错误时 panic
  （“failed printing to stdout”），调用方提前关掉管道就是这种情形。但无控制台句柄
  是**另一种**失效：`std` 对无效标准句柄直接返回写入成功、字节被丢弃，既不崩也没人
  看得见——不要把“没 panic”误读为“送到了”。
- 不用 `AttachConsole` 把 release 进程接回父控制台。那是 FFI 调用，违反 §3.2 与
  JRX-TECH-002 §4.1 的 `unsafe_code = "forbid"`（调整它需要专项架构决策，不是局部
  绕过）。终端里确认构建身份用 `classveil version`，CLI 是 console 子系统。
- `report` 先写 stderr，再用 `stderr_reachable` 判断这句话有没有人读得到，读不到
  才用 `rfd::MessageDialog` 弹原生错误框（`main.rs` 的 `alert`）。不能用写入结果做
  判据：`std` 发现标准句柄无效时会直接返回写入成功（“假装已写入”），实测无控制台的
  进程跑 `--home`（缺值）退出码为 1且声称写成功——必须问句柄本身（`as_raw_handle`，
  安全 API，不进 FFI）：`NULL` / `-1` 就是双击启动那个“无处可写”的情形。
  接成管道的调用方（`scripts/package.py` 的 §5.5 冒烟、MSI 解包验证）句柄有效，
  本来就拿得到文本，不会额外挨一个模态框。
  用 `rfd::MessageDialog` 而不是新引依赖或 `MessageBoxW` FFI 的理由：本 workspace 的
  rfd feature 组合关掉了 `common-controls-v6`，其 Windows 后端因此走 `MessageBoxW`
  而非 COM shell，不需要 STA 公寓线程，绕开了文件对话框在 gpui MTA 后台执行器上被
  静默吞掉的陷阱（见 `app.rs` 的 `browse`）；调用点只出现在 `main` 自己的线程上。
  弹框本身失败被吞掉，非零退出码是兜底（§16.3 不隐藏错误，但报告路径不得变成第二个
  故障）。本行为限于 Windows；macOS / Linux 无句柄可问，仍只走 stderr。

保留的代价只有一项：release 版在终端里直跑 `--version-json` 看不到输出（它没有自己
的控制台句柄，必须重定向或交给管道）。启动失败不再静默——双击场景由错误框承接，
管道场景由调用方读取。

### 5.5.1 启动参数面（实现基线，2026-12-02）

`main.rs` 的 `StartupRequest::parse` 是进程唯一的参数入口，一次遍历产出「数据根 +
待打开路径」两项：

| 形态 | 处理 |
|---|---|
| `--version` / `--version-json` | 不 bootstrap 任何资源即答（WF-009 冻结契约） |
| `--home <DIR>` / `--home=<DIR>` | 数据根；缺值与重复各给一条确定错误 |
| `--open <PATH>` / `--open=<PATH>` | 显式打开；路径不存在即启动失败 |
| 裸路径参数 | 存在即打开——这是 Windows 递交 `.jar` 的唯一形态 |
| 以 `-` 开头的其它参数、不存在的裸 token | 忽略，不报错 |

三点理由：

- **裸路径必须被当作输入。** 资源管理器启动
  `classveil-desktop.exe C:\x\app.jar` 时只传这一个参数。此前 `startup_home` 把非
  `--home` 的一切丢掉，进程确实起来了、窗口也确实画了，只是把用户的请求扔了——表现
  即「设为默认打开后双击没反应」。
- **不存在的裸 token 不得报错。** macOS 的文档握手会塞进
  `-NSDocumentRevisionsDebugMode YES`，其中 `YES` 不是路径；对它报错会让一次正常启动
  卡在用户无法操作的模态框里（§16.3）。以 `-` 开头的参数永不作为路径。显式 `--open`
  不享受这条豁免，因为它没有别名歧义，写错就该说。
- 路径在进入分析层之前统一 `anchored` 成绝对形式（相对路径按调用方 cwd 解析），与 CLI
  同一语义；`--home` 保持原样交给平台层，避免两处对相对根各有一套规则。

汇入点是 `Workbench::open_startup_paths` → 既有的 `apply_drop` → `submit_decompile`：
双击与拖拽共用同一条提交链，不另开第二条，因此分类（jar/zip/war/ear/class/目录）、
排队与失败上报全部继承已验证的行为。该方法不写启动提示——运行时第一条消息（项目、
`running · <stage>`）随即覆盖它，写一句来不及被看见的句子属于装饰而非报告。

**双击与拖拽有一个时序差别，2026-12-02 的实测踩的就是它：启动比项目早到。**
`Workbench::new` 只把「查项目 / 建项目」排进后台加载线程，`selected_project` 要等
`Loaded::Projects` 或 `Loaded::Created` 回来才被赋值；而 `submit_decompile` 取
`project_id()`，这段间歇里它返回字面量 `DEFAULT_PROJECT`（`"desktop"`），库里从没存在
过这个项目，`register_input` 直接判未知项目并返回错误。后果是路径进了字段、任务没建、
`selected_task` 保持空、右侧仍是冷启动提示——用户看到的还是「不反编译」，只是这一次
窗口和图标都正常。拖拽不受影响，因为拖的时候项目早已就位；这也解释了为什么它只在双击
上复现。

规则：启动路径在项目就位之前**等待而不是提交**。`open_startup_paths` 把它存进
`pending_open`，`apply_loaded` 在 `selected_project` 由无到有的两处（采纳项目列表首项、
`Loaded::Created`）调用 `flush_pending_open` 放行。放行的触发条件就是使提交成立的那个
事实本身，不用计时器；也不把项目创建改成同步执行——那会在 UI 线程上等存储，违 §7.1。

回归由 `apps/classveil-desktop/tests/gpui_smoke.rs` 两条测试钉住：
`a_path_from_the_shell_becomes_a_task_the_workbench_runs` 断言的是**任务**而不是字段文本
（旧断言只看字段，正是它放过了这个 bug）；`a_launched_jar_ends_up_as_readable_source`
用 `zip` 现造一个 stored jar 走完整链，直到 `BodyPlan::Loaded` 里 `classes == 2` 且
`rows > 0`——这也是桌面全量服务图第一次执行 `InputSource::Archive`（CLI 的 one-shot
上下文不经过该图，不能替它作证）。两条在退回旧实现时都失败。

图标不在本节：Windows 的 exe 图标、标题栏与任务栏图标都取自 PE 资源，见
JRX-TECH-018 §6.3/§6.6。

### 5.5.2 单个 class 输入按它声明的包根展开（实现基线，2026-12-02）

打开一个 `.class` 不等于打开一个类。`Outer.class` 旁边的 `Outer$Inner.class`、
`Outer$1.class` 是同一次编译的产物，被点的那个类引用的类型多半就在包根下面的子目录里；
只反编译一个文件，读者拿到的是一段无法求证的上下文。因此桌面的单屏流程把「打开这个类」
解释为**这个类自己声明的包树**：

| 判据（按文件内容，不按路径猜测） | 提交 |
|---|---|
| `this_class`（JVMS §4.4.8，常量池解析）有包名，且向上逐级目录名与之相符 | `InputSource::Directory(包根)`，由既有 `scan_directory` 递归扫全部子包 |
| 默认包（无 `/`） | `InputSource::ClassFile`，理由随消息报出 |
| 上级目录与声明的包名不符（被单独拷出） | 同上——它的邻居本就不在旁边 |
| 类名读不出（缺文件/超 32 MiB/解析失败） | 同上，不猜 |
| 包根下 class 数 > `runtime::MAX_TREE_CLASSES`（2000） | 同上，并提示改用目录输入 |
| 向上顶到盘符或文件系统根 | 同上——「包根」是整块磁盘时不叫包根 |

四条实现要点：

- **判定落在 `classveil-application::pipeline_engine::placement_of_class_file`，与
  `classify_source` 并列。** 依据 JRX-TECH-003 §4.2：只有 application 能看见 engine，
  desktop 不得命名任何 engine 类型（`ClassParser` 因此不能出现在本 crate），而
  `classveil-infrastructure/src/input.rs` 的模块文档规定输入层不解析类结构（§1.1）。
  application 返回的是纯数据（`ClassPlacement`），桌面只转述它。
- **为什么不复用输入层的上限。** `scan_directory` 已经会递归子目录，但它的
  `maximum_entry_count`（100 000）超限返回的是整体 `Err(resource_limited)`——整个输入
  失败，而不是「只处理前面那些」。所以展开前必须自己做一次**有界**预扫描（数到
  limit+1 即停），把「太大」变成可回退、可说明的情形。
- **它在 Worker 上做。** `runtime::drive` 的 step 0 调 `place_input`，先于
  `register_input` 与 `TaskSubmitted`：读文件、遍历目录都是 IO，UI 线程的
  `detect_input_source` 仍只做 `is_dir()` 与扩展名（§7.1）。展开结果通过
  `DesktopMessage::InputPlaced { origin, notice }` 回报，`origin` 是读者真正点的那个类。
- **结果要定位回被点的类。** 生成的源文件按简单类型名存放（`Counter.java`，包名不在
  其中，`PipelineCompilationUnit` 也不带 package），所以 `Loaded::ArtifactIndex` 到达时
  先用 `view::source_matches_class` 匹配；同名多命中则等 `Loaded::Packages` 用文件自己
  声明的包来消歧——在那之前**不开默认首个文件**，否则等待没有意义。无命中或包扫描失败
  时清掉请求并退回原有的「开首个文件」，绝不留一个空白编辑器（§9.3）。新的
  `submit_decompile` 会清掉上一个提交遗留的定位请求。

展开与回退的原因都写进 `notice`（状态栏即时可见）与 `input_report`（输出面板的
`输入：…` 行，进度消息接管状态栏之后仍可查）——少做了事必须说出来，§16.3。

CLI 不受本节影响：`docs/engineering/contracts/cli-contract-v1.md` 是冻结契约，
`decompile class <path>` 的语义就是单文件，整树另有 `decompile dir`。

回归分布：`crates/classveil-application/src/pipeline_engine.rs` 5 条（含上限两侧边界与
被拷出的类），`apps/classveil-desktop/src/runtime.rs` 3 条，
`tests/desktop_integration.rs` 的 DT-034（真反编译出 2 个类而非 1 个）与 DT-035
（默认包仍只 1 个且报出原因），`src/app.rs` 5 条定位/回退用例。退回旧实现时 DT-034、
DT-035 与 app 侧 4 条全部失败。

---

## 6. 应用窗口与工作区

### 6.1 主窗口

Classveil Desktop 采用单主窗口工作台模式，界面骨架与 VS Code 严格一致，由六个区块组成。区块职责是排他的：一个控件只属于职责相符的那个区块，不属于它的控件必须移到它在 VS Code 中所在的位置，而不是两处并存。

| 区块 | 实现入口 | 承载内容 | 明确不承载 |
|---|---|---|---|
| 标题栏（菜单栏） | `app::render_title_bar` | 五个菜单标题：文件、编辑、视图、转到、运行 | 品牌标识、输入路径框、任何直接动作按钮 |
| 活动栏 | `app::render_activity_bar` | 视图切换图标（当前仅资源管理器） | 打开入口、任务动作、状态指示 |
| 侧栏（资源管理器） | `pages::render_sidebar` | 视图标题、可折叠节及其节工具栏、输入文件树；空状态下的打开入口 | 面板开关、主题与设置命令 |
| 编辑器组 | `pages::render_body` | 标签条、面包屑、源码区、底部面板、查找浮层 | 导出按钮、打开入口 |
| 底部面板 | `pages::render_panel` | 问题、输出、恢复详情三个 tab；最大化与关闭图标 | 无数据支撑的第四个 tab |
| 状态栏 | `app::render_statusbar` | 左：错误与警告计数、忙碌、提示；右：行区间、语言 | 运行时自诊断段 |

区块职责的三条约束：

1. **入口只有一处语义**。打开文件 / 打开目录出现在「文件」菜单、侧栏空状态与欢迎页三处，三者都汇入同一个 `Workbench::open_and_decompile`；标题栏与活动栏不再另设图标。
2. **状态栏只报被数据支撑的事实**。计数段是否出现由 `Workbench::problem_counts()` 决定；生命周期、界面缩放、字体链、数据根、命中数属于进程而不属于文档，一律下沉到「输出」通道（`Workbench::output_lines()`）。
3. **面板 tab 与菜单同源**。tab 清单由 `Workbench::panel_tabs()` 单点定义，「视图」菜单的对应行从同一份数据生成，两侧拼写与顺序不可能漂移（由 `the_menu_and_the_panel_strip_offer_the_same_views` 守卫）。`BottomTab::SourceMap` 保留在状态模型里但不进面板：本流程从不加载映射列表，空面板即虚假控件。

### 6.2 布局结构

```mermaid
flowchart TB
    TITLE["标题栏 / 菜单栏（文件·编辑·视图·转到·运行）"]
    MENU["下拉层（根的兄弟，窗口内绝对定位）"]

    subgraph BODY["工作区"]
        ACT["活动栏"]
        SIDE["侧栏 / 资源管理器"]
        subgraph GROUP["编辑器组"]
            TABS["标签条"]
            STAGE["面包屑 + 源码（uniform_list）"]
            PANEL["底部面板（问题·输出·恢复详情）"]
        end
    end

    STATUS["状态栏"]

    TITLE --> BODY
    BODY --> STATUS
    TITLE -.弹出.-> MENU
```

布局规则：

- **六区块常驻**。两侧列在每个状态都参与布局，活动栏的唯一作用是切换侧栏显示；随引擎推进而替换的只是编辑器组的 stage：无输入为欢迎页，运行中为进度，出源码后为阅读区。
- **标签条跟标签数量走**，不跟加载状态走；运行中同样可以激活与关闭某个文件。
- **面板最大化只抢高度**：最大化时 stage 不绘制而标签条保留，面板关闭时 `panel_maximized` 同步复位，不会出现「面板已关、编辑区仍空」。
- **下拉层是根的兄弟元素而非嵌套层**：遮罩从标题栏下沿起算，因此点击相邻菜单标题是一次切换，不是「先关闭再打开」；列位置由 `layout::MENU_ITEM` 固定槽位算术得出，因为 gpui 无法在此测量兄弟宽度。
- **菜单展开期间键位静默**：键位上下文切到 overlay，与 VS Code 下拉持有焦点时的行为一致，避免快捷键穿透到浮层之下。

### 6.3 工作区模式

V1 采用以下工作区：

1. Dashboard。
2. Project Workspace。
3. Class Explorer。
4. Decompiler Workspace。
5. Analysis Workspace。
6. Diagnostics Workspace。
7. Task Center。
8. Settings。

上述工作区在实现中是 `state::Page` 的取值，作用是决定哪个查询该跑（`Workbench::on_enter`），而不是一个占据独立区块的页面：渲染面始终只有 §6.1 的六区块单屏，活动栏也不以图标切换它们（§6.2）。

### 6.4 工作区状态

允许持久化（目标形态；自 JRX-TECH-010 ADR-012 起均未接线，桌面不写任何状态文件）：

- 最近打开的 Project。
- 当前工作区。
- 面板展开状态。
- 面板尺寸。
- 最近打开的文件。
- 标签页布局。
- 用户主题设置。

不允许将业务分析状态仅保存在 UI 状态中。

---

## 7. Presentation State

### 7.1 定义

Presentation State 是 UI 渲染所需的界面状态。

例如：

- 当前选择的项目。
- 当前打开的 Class。
- 当前选中的 Artifact。
- 当前激活的 Tab。
- 当前展开的树节点。
- 当前搜索关键字。
- 当前滚动位置。
- 面板是否显示。

### 7.2 状态分类

| 状态类别 | 示例 | 持久化 |
|---|---|---|
| Navigation State | 当前页面 | 可选 |
| Workspace State | 面板布局 | 是 |
| Selection State | 当前选中对象 | 可选 |
| View State | 搜索词、滚动位置 | 可选 |
| Dialog State | 当前对话框 | 否 |
| Loading State | 数据加载中 | 否 |
| Error State | 当前界面错误 | 否 |
| Task Projection | 任务状态展示 | 可重建 |

### 7.3 状态所有权

Presentation State 不得成为业务数据的唯一来源。

例如：

- Project 是否存在，以 Application Query 为准。
- Task 是否成功，以 Task Runtime 为准。
- Artifact 是否可用，以 Artifact Registry 为准。
- 反编译是否完成，以 Pipeline Runtime 为准。

### 7.4 状态结构示例

```rust
pub struct DesktopState {
    pub navigation: NavigationState,
    pub workspace: WorkspaceState,
    pub selection: SelectionState,
    pub dialogs: DialogState,
    pub task_center: TaskCenterState,
    pub notifications: NotificationState,
}
```

### 7.5 更新原则

- UI 状态只允许通过明确的 Action 更新。
- 不允许跨 View 随意修改内部状态。
- 共享状态应由统一 State Owner 管理。
- 大型数据对象不得直接复制到多个 View State。
- 使用 ID 和轻量级 View Model 传递引用。

---

## 8. View 与组件架构

### 8.1 View 定义

View 是面向具体用户任务的页面级 UI 单元。

例如：

- ProjectView。
- DecompilerView。
- BytecodeView。
- AnalysisView。
- TaskCenterView。

### 8.2 View 职责

View 负责：

1. 接收 Presentation State。
2. 渲染 UI。
3. 捕获用户操作。
4. 产生 UI Action。
5. 展示 View Model。
6. 展示加载、错误和空状态。

View 不负责：

- 业务事务。
- 数据库访问。
- 文件系统操作。
- Engine 调用。
- Pipeline 编排。
- 复杂数据转换。

### 8.3 组件层次

```mermaid
flowchart TD
    APP["Desktop App"]
    SHELL["Application Shell"]
    PAGE["Page View"]
    PANEL["Panel View"]
    COMPONENT["Reusable Component"]
    WIDGET["gpui Element"]

    APP --> SHELL
    SHELL --> PAGE
    PAGE --> PANEL
    PANEL --> COMPONENT
    COMPONENT --> WIDGET
```

### 8.4 组件复用

以下组件应优先建设为公共组件：

- Project Tree。
- Package Tree。
- Class Tree。
- Source Viewer。
- Bytecode Viewer。
- Artifact Browser。
- Diagnostic List。
- Task Progress。
- Search Input。
- Data Table。
- Property Inspector。
- Empty State。
- Error State。

### 8.5 组件约束

公共组件不得隐式访问 Application Services。

组件通过属性、轻量级状态和 Action 与上层交互。

---

## 9. Application Adapter

### 9.1 设计目的

Application Adapter 是 Desktop 与 Application Services 的适配层。

它将用户操作转换为 Application Commands，并将查询结果转换为 View Models。

### 9.2 职责

- 参数校验。
- Command 提交。
- Query 调用。
- 结果转换。
- 错误转换。
- 事件订阅。
- 任务句柄管理。

### 9.3 Command 示例

```rust
pub struct StartDecompilationCommand {
    pub project_id: ProjectId,
    pub class_id: ClassId,
    pub options: DecompilationOptions,
}
```

### 9.4 Query 示例

```rust
pub struct GetDecompilationResultQuery {
    pub analysis_result_id: AnalysisResultId,
}
```

### 9.5 接口原则

```rust
pub trait DesktopApplicationFacade: Send + Sync {
    fn start_decompilation(
        &self,
        command: StartDecompilationCommand,
    ) -> Result<TaskHandle, ApplicationError>;

    fn get_project_overview(
        &self,
        project_id: ProjectId,
    ) -> Result<ProjectOverviewView, ApplicationError>;

    fn get_task_snapshot(
        &self,
        task_id: TaskId,
    ) -> Result<TaskSnapshotView, ApplicationError>;
}
```

具体接口可根据 Application Services 实际异步模型调整。

### 9.6 错误转换

Application Error 必须转换为用户可理解的展示模型。

不能直接将 Rust Debug 输出作为 UI 错误提示。

---

## 10. 事件通信

### 10.1 事件来源

Desktop 需要处理：

- 用户交互事件。
- Application Events。
- Task Events。
- Pipeline Events。
- Artifact Events。
- 系统生命周期事件。

### 10.2 事件流

```mermaid
sequenceDiagram
    participant U as User
    participant V as View
    participant A as Application Adapter
    participant S as Application Services
    participant E as Event Channel
    participant P as Presentation State

    U->>V: Click Decompile
    V->>A: StartDecompilation
    A->>S: Submit Command
    S-->>A: TaskHandle
    S->>E: TaskStarted
    E->>P: Update Task Projection
    S->>E: ProgressUpdated
    E->>P: Update Progress
    S->>E: TaskCompleted
    E->>P: Update Result State
    P-->>V: Re-render
```

### 10.3 事件类型

建议包括：

| 事件 | 说明 |
|---|---|
| ProjectOpened | 项目打开 |
| ProjectClosed | 项目关闭 |
| TaskStarted | 任务启动 |
| TaskProgressUpdated | 任务进度变化 |
| TaskCompleted | 任务完成 |
| TaskFailed | 任务失败 |
| TaskCancelled | 任务取消 |
| ArtifactCreated | 产物创建 |
| ArtifactAvailable | 产物可用 |
| DiagnosticRaised | 诊断产生 |

### 10.4 事件处理约束

- 事件必须具有明确来源。
- 事件处理不得阻塞 UI 帧循环。
- 高频进度事件允许合并。
- 重要生命周期事件不得无条件丢弃。
- 事件消费失败必须有诊断记录。
- UI 状态应能够通过 Query 重新构建。

### 10.5 高频事件合并

例如任务进度更新：

```text
10%
11%
12%
13%
14%
```

在 UI 尚未完成一次渲染时，可以只保留最新的 14%。

但 TaskCompleted、TaskFailed 等终态事件不得被普通进度事件合并机制覆盖。

---

## 11. 后台任务与 UI 协调

### 11.1 基本原则

耗时操作必须在后台执行。

例如：

- JAR 导入。
- Class 解析。
- 全项目反编译。
- AST 构建。
- 控制流分析。
- 数据流分析。
- 质量评估。
- Artifact 导出。

### 11.2 任务提交

UI 只提交 Command，不直接启动 Engine Pipeline。

```mermaid
flowchart TD
    UI["User Action"]
    CMD["Application Command"]
    RT["Task Runtime"]
    PIPE["Pipeline"]
    ENGINE["Core Engine"]
    EVENT["Task Events"]
    VIEW["UI Projection"]

    UI --> CMD
    CMD --> RT
    RT --> PIPE
    PIPE --> ENGINE
    RT --> EVENT
    EVENT --> VIEW
```

### 11.3 任务状态展示

任务展示状态应与 Task Runtime 的真实状态一致。

| Runtime 状态 | UI 展示 |
|---|---|
| Pending | 等待中 |
| Running | 执行中 |
| Pausing | 暂停处理中（仅当 Runtime 支持） |
| Paused | 已暂停（仅当 Runtime 支持） |
| Cancelling | 正在取消 |
| Cancelled | 已取消 |
| Succeeded | 已完成 |
| Failed | 失败 |

UI 不得自行推断任务成功或失败。

### 11.4 进度展示

进度分为：

- 确定性进度。
- 阶段进度。
- 不确定进度。

对于无法准确估算的阶段，应展示活动状态，不得伪造百分比。

### 11.5 取消操作

取消按钮通过 Application Services 提交取消请求。

取消是协作式的。

UI 应展示：

- 正在取消。
- 等待资源释放。
- 已取消。

不能在点击取消后立即将任务状态标记为 Cancelled。

---

## 12. 大型数据展示

### 12.1 设计背景

Java 项目可能包含大量 Class、方法、字节码指令、AST 节点和诊断记录。

不能将所有数据一次性加载到 UI 内存中。

### 12.2 渐进式加载

采用：

- 分页加载。
- 懒加载。
- 按需读取。
- 可见区域优先加载。
- 增量刷新。
- 轻量级 View Model。

### 12.3 源码展示

源码展示组件必须支持：

- UTF-8 文本读取。
- 行号。
- 滚动。
- 搜索。
- 选中。
- 长文件分块读取。
- 诊断位置跳转。
- Artifact 关联。

### 12.4 AST 与树结构

AST、Package Tree 和 Class Tree 应采用按需展开方式。

不得在 UI 初始化时递归加载全部节点。

### 12.5 图形展示

控制流图和其他分析图采用独立 Graph View Component。

图形布局计算不得阻塞 UI 渲染。

大图必须考虑：

- 节点数量。
- 边数量。
- 缩放。
- 平移。
- 局部渲染。
- 视口裁剪。
- 布局计算资源。

### 12.6 渲染预算

UI 每帧应保持轻量。

复杂数据准备、排序、布局计算和文件解析应在后台完成，再将结果交给 UI 展示。

---

## 13. 导航与标签页

### 13.1 导航结构

主导航采用固定功能入口与项目上下文结合的方式。

建议：

```text
Classveil
├── Dashboard
├── Projects
│   └── Project Workspace
│       ├── Explorer
│       ├── Decompiler
│       ├── Bytecode
│       ├── Analysis
│       └── Diagnostics
├── Tasks
└── Settings
```

### 13.2 标签页

支持：

- 多 Class 标签页。
- 多 Artifact 标签页。
- 源码与字节码切换。
- 标签页关闭。
- 最近访问。
- 当前标签高亮。

### 13.3 标签身份

Tab 必须使用稳定业务 ID，而不是展示标题作为唯一身份。

例如：

- Project ID。
- Class ID。
- Artifact ID。

### 13.4 导航状态

标签页与布局可以持久化（未接线：会话级内存存储不跨启动，因此也不存在“重新打开后恢复”的
标签页）。

重新打开应用时，应校验相关业务对象仍然存在。

不存在的对象应展示明确提示，而不是恢复出错误页面。

---

## 14. 主题与国际化

### 14.1 主题

支持：

- Light。
- Dark。
- System。

主题应通过统一 Theme Manager 管理。

禁止各组件自行定义不一致的颜色体系。

### 14.2 视觉设计

应建立统一的：

- 色彩语义。
- 字体层级。
- 间距体系。
- 圆角规范。
- 边框规范。
- 图标规范。
- 状态样式。
- 错误与警告样式。

### 14.3 国际化

V1 至少为以下语言预留完整国际化能力：

- 简体中文。
- English。

用户可在 Settings 中切换语言。

### 14.4 文本约束

UI 不得将业务错误代码直接作为主要提示文本。

错误代码用于诊断，面向用户的提示应使用本地化消息。

---

## 15. 配置与用户偏好

### 15.1 配置分类

| 配置 | 存储位置 |
|---|---|
| 应用级配置 | 用户配置目录 |
| 界面主题 | 用户配置 |
| 语言 | 用户配置 |
| 面板布局 | 用户配置 |
| 最近项目 | SQLite 或应用配置 |
| 分析选项 | Project/Task 配置 |
| Engine 参数 | Application 配置 |

### 15.2 配置所有权

业务配置由 Application 管理。

纯 UI 偏好由 Desktop 管理。

不得将分析参数仅保存于 UI 内存中。

### 15.3 配置版本

用户配置必须具有版本号。

配置升级应支持默认值补齐和旧版本迁移。

---

## 16. 错误处理与通知

### 16.1 错误分类

| 错误类别 | 展示方式 |
|---|---|
| 用户输入错误 | 输入区域提示 |
| 业务规则错误 | 操作反馈 |
| 文件系统错误 | 错误通知 |
| Artifact 错误 | 产物状态提示 |
| Engine 错误 | 分析诊断 |
| Runtime 错误 | 任务状态与诊断 |
| 系统错误 | 全局通知 |

### 16.2 通知等级

- Information。
- Success。
- Warning。
- Error。

### 16.3 错误展示原则

- 不隐藏错误。
- 不将失败显示为成功。
- 不使用无意义的通用错误提示。
- 提供可追踪的诊断 ID。
- 对可恢复错误提供明确恢复建议。

### 16.4 错误边界

UI 不得直接处理 Engine 内部异常细节。

应由 Application 层转换成稳定错误模型。

---

## 17. 可访问性与交互质量

### 17.1 基础要求

- 常用操作支持键盘。
- 关键功能具有明确快捷键。
- 当前焦点可见。
- 重要状态具有文字表达。
- 不单纯依赖颜色表达错误状态。
- 对话框支持合理的关闭行为。
- 长时间任务提供明确反馈。

### 17.2 快捷键规划

| 快捷键 | 操作 |
|---|---|
| Ctrl/Cmd + O | 打开项目或输入 |
| Ctrl/Cmd + S | 保存当前允许保存的工作内容 |
| Ctrl/Cmd + F | 当前视图搜索 |
| Ctrl/Cmd + W | 关闭当前标签 |
| Ctrl/Cmd + Shift + P | 命令面板 |
| F5 | 重新执行当前分析操作（在上下文允许时） |
| Esc | 关闭当前弹窗或退出局部交互 |

具体快捷键必须根据操作系统习惯进行平台适配。

上表是规划清单。当前实现的键位契约以 `src/commands.rs` 的 `BINDINGS` 为唯一真值（10 个 Action，含各自的平台修饰符展示），且每一个已绑定动作均对应一行菜单项，由 `the_menu_bar_covers_the_whole_keyboard_contract` 守卫；本轮未新增键位（§6.2）。

### 17.3 命令面板

V1 可建设轻量级 Command Palette，用于快速访问：

- 打开项目。
- 导入 JAR。
- 搜索 Class。
- 开始反编译。
- 打开任务中心。
- 打开设置。

命令面板只负责分发 Action，不承担业务执行。

---

## 18. 性能要求

### 18.1 UI 性能

- 普通界面交互不得等待 Engine 执行。
- 大型列表采用虚拟化或分页。
- 大型源码采用渐进式读取。
- 图形布局计算在后台执行。
- 高频事件允许合并。
- 不在 UI 渲染路径执行完整内容哈希。

### 18.2 内存管理

- View Model 尽量轻量。
- 大型数据通过 ID 引用。
- 读取大型 Artifact 时采用流式接口。
- 不在多个 View 中复制完整分析结果。
- 对长期打开的 Tab 设置资源释放机制。

### 18.3 后台并发

Desktop 的并发上限必须服从 Task Runtime 和 Resource Governance。

UI 不得自行决定绕过 Runtime 的并发限制。

---

## 19. 测试架构

### 19.1 测试分层

| 测试类型 | 测试对象 |
|---|---|
| Unit Test | State、Reducer、View Model 转换 |
| Adapter Test | Application Adapter |
| Component Test | 公共 UI 组件 |
| Integration Test | Desktop 与 Application Services |
| Lifecycle Test | 启动和关闭 |
| Event Test | 事件消费与状态更新 |
| Performance Test | 大型列表和源码展示 |
| Cross-platform Test | Windows/macOS/Linux |

### 19.2 关键场景

- 启动时数据库初始化失败。
- 项目打开失败。
- 反编译任务启动。
- 任务进度更新。
- 任务取消。
- 任务失败。
- Artifact 损坏。
- 应用关闭时仍有任务运行。
- 超大 JAR 导入。
- 大型 AST 展开。
- 多标签页切换。
- 后台事件高频更新。

### 19.3 UI 测试原则

核心业务逻辑必须通过 Application 和 Engine 测试保证。

不能将业务正确性依赖于 UI 自动化测试。

UI 测试主要验证：

- 布局与交互。
- 状态展示。
- 事件响应。
- 导航行为。
- 错误反馈。

---

## 20. 技术决策记录

| 决策编号 | 决策事项 | 结论 |
|---|---|---|
| JRX-TECH-013-ADR-001 | GUI 框架 | gpui（原为 egui，M6 渲染层迁移改判，见 ADR-013） |
| JRX-TECH-013-ADR-002 | 桌面运行框架 | gpui `Application`（原为 eframe，见 ADR-013） |
| JRX-TECH-013-ADR-003 | UI 架构 | Presentation Layer |
| JRX-TECH-013-ADR-004 | 业务入口 | Application Services |
| JRX-TECH-013-ADR-005 | 状态管理 | Presentation State |
| JRX-TECH-013-ADR-006 | 事件通信 | Application Events + Channel |
| JRX-TECH-013-ADR-007 | 长任务执行 | 统一 Task Runtime |
| JRX-TECH-013-ADR-008 | 数据展示 | 渐进式加载 |
| JRX-TECH-013-ADR-009 | 主窗口模式 | 单主窗口工作台 |
| JRX-TECH-013-ADR-010 | 业务状态持久化 | Application/Infrastructure（未接线，见 JRX-TECH-010 ADR-012） |
| JRX-TECH-013-ADR-011 | UI 偏好持久化 | Desktop |
| JRX-TECH-013-ADR-012 | 主题与国际化 | 统一管理 |
| JRX-TECH-013-ADR-013 | 渲染后端迁移 | eframe/egui → gpui `=0.2.2` |
| JRX-TECH-013-ADR-014 | 界面骨架 | 六区块职责与 VS Code 严格对齐 |

### ADR-013：桌面渲染后端由 egui/eframe 迁移至 gpui

- **决策**：`apps/classveil-desktop` 的渲染面与事件循环整体改用 `gpui = "=0.2.2"`，删除 `eframe`/`egui`/`egui-winit`/`arboard`/`winit` 依赖链，不保留双后端、不加 feature 开关；`style.rs`/`fonts.rs` 的框架映射段替换，`state.rs`/`view.rs`/`outline.rs`/`filedialog.rs`/`bootstrap.rs` 的决策逻辑不动。
- **理由**：立即模式每帧重建全部 UI，空闲状态仍需轮询重绘（实测约 240 次/小时），源码浏览的逐帧 lexer 与列表重建成本随体量线性增长；gpui 的保留模式 + 脏标记使空闲渲染次数为 0，`uniform_list` 提供虚拟化，字体/DPI/剪贴板/键位由框架统一承担，且依赖是 crates.io 官方发布的 Apache-2.0 单 crate，与 `deny.toml` 的 `unknown-git = "deny"` 相容。
- **被否选项**：`gpui-ce`（MSRV 1.95 打断 `msrv` job）；`gpui-component`/`gpui-kit`（再拉一棵大依赖树且带来第二套主题令牌）；git 依赖 `zed-industries/zed`（违反来源白名单且 API 漂移）；保留 egui 双后端逐页搬迁（用户明确否决，且本 crate 只有单屏三态，无可分阶段搬迁的边界）；自绘 `Vec<Prim>` 中间表示层（等于在保留模式上重做立即模式）。
- **代价与边界**：文本输入控件与表格需在 crate 内自实现；渲染层不做像素级自动回归（无头 runner 无法真实渲染），改以 `body_plan()` 决策断言 + `#[gpui::test]` 冒烟 + 三平台手测清单覆盖，见 `docs/engineering/m6-crossplatform-checklist.md`。决策层不动是本次迁移的硬边界，实测只有三处必要偏差：`state.rs` 新增 `overlay_open: bool`（gpui 无可查询的 popup 注册表，「浮层持键时工作台区绑定不生效」必须成为显式状态，而不是从 widget 树推断）、`runtime.rs` 的消息发送端换成 `futures` channel（6 处类型，无逻辑改动）、`highlight.rs` 新增 `block_comment_tail()` 纯函数（把跨行状态推进与完整着色解耦，使 3 万行文件末页的单帧 lexing 从 29 999 行降到 150 行）。`view.rs` / `outline.rs` / `filedialog.rs` / `bootstrap.rs` 的 diff 为零。性能假设的实测结果与原目标不一致：单帧 UI pass P95 为基线的 74%（而非 ≤ 40%）、峰值 RSS 为基线的 98%（而非 ≤ 80%）、冷启动 1.09×（达标），成因是本应用单页上限 100 行、单帧成本由固定外壳主导；经评审本迁移的验收判据修订为绝对值 + 不回退，取数方法与决策过程见 `docs/engineering/m7-performance-baseline.md` §10。

### ADR-014：功能布局与操作模式对齐 VS Code

- **决策**：渲染面的六个区块按 VS Code 的职责划分严格化：标题栏只作菜单栏（文件 / 编辑 / 视图 / 转到 / 运行），活动栏只作视图切换，打开入口归位到「文件」菜单、侧栏空状态与欢迎页，状态栏只留 VS Code 标准段，运行时自诊断事实下沉到「输出」面板。本轮不做命令面板、快速打开、右键菜单、多编辑器组分屏、sash 拖拽与新增键位。
- **理由**：本应用的使用者把源文件读出来就走了，它的肌肉记忆来自 VS Code；同一个动作在两个区块各出现一次、或把进程自诊断摆在状态栏上，都会让读者多花一次确认。菜单行与快捷键同源于 `commands::BINDINGS`，布局决策仍由 `body_plan()` / `layout_plan()` / `panel_plan()` / `status_model()` 等纯函数给出，所以测试与画面不可能两套说法。
- **被否选项**：保留标题栏上的打开按钮与活动栏打开图标（两套入口并存，与 VS Code 相反）；把缩放 / 字体链 / 数据根留在状态栏（VS Code 的状态栏描述文档，不描述进程）；为下拉菜单引入第三方浮层 crate（与 ADR-013 的令牌单一来源相左）；把 `BottomTab::SourceMap` 画成第四个 tab（无查询支撑的空面板即虚假控件）。
- **代价与边界**：菜单必须自绘，因此没有原生键盘菜单导航（Alt 唤起、方括号跳菜单均不可用），下拉展开时工作区键位靠 `overlay` 上下文整体静默；`layout::MENU_ITEM` 是固定槽位宽度，菜单标题文案不能再长；`section_header_row` 的折叠目标必须是工具栏的兄弟而非父元素，因为 gpui 的 `ClickEvent` 不带 `stop_propagation`。

---

## 21. 验收标准

- [ ] gpui 应用能够独立启动。
- [ ] Bootstrap 能够正确初始化基础设施。
- [ ] Desktop 不直接依赖 Engine 内部实现。
- [ ] Desktop 不直接访问 SQLite。
- [ ] Desktop 不直接管理 Artifact 文件路径。
- [ ] 所有业务操作通过 Application Services。
- [ ] 具备统一 Presentation State。
- [ ] 具备统一 View Router。
- [ ] 六个区块的职责与 §6.1 一致：标题栏只作菜单栏，活动栏只作视图切换，状态栏只报文档级事实，运行时自诊断走「输出」通道。
- [ ] 具备统一 Application Adapter。
- [ ] 具备事件通信机制。
- [ ] 长时间任务不会阻塞 UI。
- [ ] 支持任务进度展示。
- [ ] 支持协作式任务取消。
- [ ] 支持大型源码渐进式展示。
- [ ] 支持 Class、AST、IR 等结构浏览。
- [ ] 支持诊断和质量报告展示。
- [ ] 支持项目工作区与多标签页。
- [ ] 支持主题与国际化。
- [ ] 支持跨平台构建。
- [ ] 应用异常退出后可恢复基础业务状态。

---

## 22. 本规范结论

Classveil Desktop 采用 Rust + gpui 构建，作为 Classveil 的独立 Presentation 应用。

桌面端采用以下架构原则：

1. UI 与业务逻辑严格分离。
2. Application Services 是唯一业务入口。
3. Presentation State 与业务状态分离。
4. 统一后台任务执行体系。
5. 统一事件通信机制。
6. 大型分析数据渐进式加载。
7. Artifact 通过统一 API 访问。
8. 主题、国际化和用户偏好统一管理。
9. Desktop 与 CLI 共享业务能力。
10. UI 不直接依赖 Engine 和 Infrastructure 内部实现。

**本规范完成后，Classveil Desktop 的技术边界、运行结构和交互架构正式确定。**