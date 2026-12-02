# JRX-TECH-018《打包与分发规范》

- **规范编号**：JRX-TECH-018
- **规范名称**：Packaging & Distribution Specification
- **所属系列**：JRX-TECH
- **版本**：1.0
- **状态**：设计基线
- **适用产品**：Classveil
- **适用组件**：Classveil Desktop、Classveil CLI、Agent Skill
- **技术栈**：Rust、gpui、clap、SQLite

---

## 1. 建设目标

### 1.1 建设背景

Classveil 采用 Rust 构建，提供三种主要使用形态：

| 产品组件 | 运行形态 | 主要用途 |
|---|---|---|
| Classveil Desktop | 桌面应用 | 可视化 Java 逆向分析 |
| Classveil CLI | 命令行工具 | 自动化分析和批量处理 |
| classveil-java-analysis | Agent Skill | 指导 Agent 调用 CLI |

三种形态共享 Core Engine 和 Application Services，但安装、分发和升级方式存在差异。

因此，需要建立统一的产品发布体系。

### 1.2 建设目标

1. 建立统一版本管理策略。
2. 建立统一构建和打包流程。
3. 建立 Windows、macOS、Linux 分发机制。
4. 建立 Desktop 安装包规范。
5. 建立 CLI 独立分发规范。
6. 建立 Agent Skill 分发规范。
7. 建立 SQLite 与用户数据目录初始化机制。
8. 建立升级与兼容性管理机制。
9. 建立发布签名和完整性验证机制。
10. 建立发布清单和制品追溯机制。
11. 建立离线安装与升级能力。
12. 建立可重复构建和发布质量门禁。

### 1.3 非目标

V1 不建设：

- SaaS 分发平台。
- 自动更新服务器。
- 云端许可证验证服务。
- 强制在线激活系统。
- 应用商店专属分发平台。
- 企业软件集中部署管理平台。
- 自动下载和安装 JDK。
- 第三方反编译器运行时分发。

---

## 2. 分发产品体系

### 2.1 产品分发单元

Classveil 定义三个主要分发单元。

| 分发单元 | 标识 | 内容 |
|---|---|---|
| Desktop Package | `classveil-desktop` | GUI 应用及必要运行资源 |
| CLI Package | `classveil-cli` | `classveil` 可执行程序 |
| Agent Skill Package | `classveil-java-analysis` | Skill 文档和辅助资源 |

### 2.2 分发关系

```mermaid
flowchart TB
    RELEASE["Classveil Release"]

    RELEASE --> DESKTOP["Classveil Desktop"]
    RELEASE --> CLI["Classveil CLI"]
    RELEASE --> SKILL["Agent Skill"]

    DESKTOP --> WIN["Windows Package"]
    DESKTOP --> MAC["macOS Package"]
    DESKTOP --> LINUX["Linux Package"]

    CLI --> WINCLI["Windows Binary"]
    CLI --> MACCLI["macOS Binary"]
    CLI --> LINUXCLI["Linux Binary"]

    SKILL --> SKILLDIR["Portable Skill Directory"]
    SKILL --> ARCHIVE["Skill Archive"]
```

### 2.3 统一分发原则

- Desktop 和 CLI 可以分别安装。
- Agent Skill 可以独立分发。
- Skill 不包含 Engine 实现。
- Skill 不包含 SQLite 数据库。
- CLI 不要求 Desktop 已安装。
- Desktop 不要求 CLI 独立安装。
- 同一版本的 Desktop 和 CLI 使用相同的 Core Engine 代码基线。
- 用户数据不随应用安装包覆盖。

### 2.4 安装关系

```mermaid
flowchart TD
    A["User Installation"]
    A --> B["Desktop"]
    A --> C["CLI"]
    A --> D["Agent Skill"]

    B --> E["Application Data"]
    C --> E
    D --> C

    E --> F["SQLite Metadata"]
    E --> G["Artifact Storage"]
    E --> H["Configuration"]
    E --> I["Logs"]
```

Desktop 和 CLI 可以共享本地数据目录，但必须遵守 SQLite 并发访问和数据一致性约束。

---

## 3. 版本管理规范

### 3.1 版本体系

采用 Semantic Versioning：

`MAJOR.MINOR.PATCH`

例如：

```text
1.0.0
1.1.0
1.1.1
2.0.0
```

### 3.2 版本含义

| 版本部分 | 含义 |
|---|---|
| MAJOR | 不兼容的公开接口或数据格式变更 |
| MINOR | 向后兼容的功能增加 |
| PATCH | 向后兼容的问题修复 |

### 3.3 版本统一

Classveil 产品发布版本作为统一版本基线。

建议：

```text
Classveil: 1.0.0
Desktop:   1.0.0
CLI:       1.0.0
Skill:     1.0.0
```

允许未来不同组件独立修复发布，但必须明确记录组件版本和产品兼容关系。

### 3.4 版本标识

每个构建产物应能够提供：

- Product Version。
- Component Version。
- Build Identifier。
- Git Commit。
- Build Timestamp。
- Target Triple。
- Rust Toolchain Version。
- Release Channel。

### 3.5 Release Channel

| Channel | 用途 |
|---|---|
| Stable | 正式稳定版本 |
| Preview | 预览版本 |
| Nightly | 开发验证版本 |

Nightly 不应作为普通用户的默认下载版本。

---

## 4. 构建架构

### 4.1 构建原则

- 使用 Cargo Workspace 统一管理。
- 使用锁定的依赖版本。
- 使用确定的 Rust Toolchain。
- Desktop 和 CLI 共享 Workspace 核心 Crates。
- 构建产物与测试产物分离。
- 构建过程不得访问用户数据目录。
- 发布构建应尽可能可重复。

### 4.2 构建结构

```mermaid
flowchart TD
    A["Source Repository"] --> B["Dependency Resolution"]
    B --> C["Cargo Workspace Build"]
    C --> D["Core Engine"]
    C --> E["Application"]
    C --> F["Infrastructure"]

    D --> G["CLI Binary"]
    E --> G
    F --> G

    D --> H["Desktop Binary"]
    E --> H
    F --> H

    G --> I["CLI Packaging"]
    H --> J["Desktop Packaging"]

    K["Skill Sources"] --> L["Skill Validation"]
    L --> M["Skill Packaging"]

    I --> N["Release Artifacts"]
    J --> N
    M --> N
```

### 4.3 构建配置

建议通过 Cargo Profile 区分开发和发布构建。

| Profile | 用途 |
|---|---|
| dev | 本地开发 |
| test | 自动化测试 |
| release | 正式发布 |
| profiling | 性能分析 |

发布构建应评估：

- LTO。
- Codegen Units。
- Panic Strategy。
- Strip。
- Binary Size。
- Startup Performance。

具体参数以实际性能测试为准，不得为了减小文件体积而牺牲错误诊断和稳定性。

### 4.4 构建可追溯性

每个发布构建必须关联：

- Git Commit。
- Release Tag。
- Cargo.lock。
- Toolchain。
- Build Target。
- 构建流水线版本。
- 测试结果。

---

## 5. CLI 打包规范

### 5.1 产品定义

CLI 命令：

`classveil`

CLI 应作为独立可执行程序分发。

### 5.2 文件结构

```text
classveil-cli/
├── bin/
│   └── classveil
├── LICENSE
├── NOTICE
├── README.md
└── VERSION
```

Windows 平台：

```text
classveil.exe
```

### 5.3 安装方式

支持：

- ZIP 压缩包。
- TAR.GZ 压缩包。
- 平台原生包管理格式，按实际发布能力逐步支持。

用户可以将可执行文件所在目录加入 PATH。

### 5.4 CLI 独立性

CLI 安装不得要求：

- Classveil Desktop。
- JDK。
- JVM。
- Maven。
- Gradle。
- 第三方 Decompiler Runtime。

### 5.5 命令验证

安装后执行：

```bash
classveil version
classveil --help
```

验证：

- 命令能够启动。
- 版本信息正确。
- Help 信息完整。
- 输出格式正常。
- 不存在意外的外部运行时依赖。

### 5.6 CLI 配置与数据

CLI 可独立配置数据目录。

但当用户有意让 CLI 与 Desktop 共享数据时，必须使用统一的数据目录管理策略。

---

## 6. Desktop 打包规范

### 6.1 产品定义

Desktop 产品名称：

**Classveil Desktop**

采用 Rust + gpui。

### 6.2 平台分发格式

| 平台 | 推荐分发格式 |
|---|---|
| Windows | `.msi` 或 `.exe` Installer |
| macOS | `.dmg`，可附带 `.pkg` |
| Linux | `.AppImage`、`.deb`、`.rpm` |

具体格式根据平台发布和维护成本确定。

### 6.2.1 合并安装包（实现基线，2026-12-02）

`scripts/package.py` 每次发布只产出**一个**原生安装包，同时携带 CLI、Desktop 与
Skill 载荷，制品名为 `classveil-<platform>.msi` / `classveil-<platform>.deb`：

- 不再为 CLI 与 Desktop 各出一个安装包。Windows Installer 按**组件**引用计数文件，
  两个产品把同一个 `classveil.exe` 放进同一目录时，卸载其中一个会让另一半留在磁盘上；
  单产品单包从根上消除这一状态。
- 安装布局：程序进 `<安装目录>/bin`，Skill 载荷进与其同级的 `<安装目录>/skills`
  （Linux 走文件系统层次：`/usr/bin` 与 `/usr/share/classveil/skills`）。这一 sibling
  布局正是 `classveil skill` 无需任何配置就能定位载荷所依赖的条件（TECH-015 §16.3）。
- 安装包只把 `bin` 加进 PATH（MSI 用 Environment 表，卸载时自动撤销），**不**写任何
  agent 目录：Skill 与 agent 目录的关系由 `classveil skill install --agent <name>`
  建立，因为目录布局属于 agent（§7.4）。
- 便携归档（§5.2/§6.6 的 zip/tar.gz）继续独立发布，与合并安装包并行。
- Release Manifest 里 CLI/Desktop 两个组件行的 `installer` 字段记录的是这个合并包的
  状态；包本身另占一个 `classveil` 组件行，`carries` 列出它装了什么。
- 未覆盖项如实记录：`.dmg`/`.AppImage` 在本仓库没有可用工具链时记 `pending`；
  MSI 数据库含随机 revision GUID，字节不可复现（§4.1 例外）。

#### 安装包标识（实现基线，2026-12-02）

`ProductCode` / `PackageCode` / `ComponentCode` 三者一律由 `package` / `version` /
`target` 经 uuid5 派生，不用 WiX 的随机值——否则同一个提交构建两次就是两个产品。
这条派生规则有两个后果，都必须知道而不是碰运气撞上：

- **同一个版本号重建 = 同一个产品同一个包。** 已装过 1.0.0 的机器再跑 1.0.0 的安装包，
  Windows Installer 不会重装它。内容变了就必须升版本号（§3.1 本来就这么要求），或者
  先卸载已有条目。`PackageCode` 在 2026-12-02 之前是 WiX 每次随机的：固定 `ProductCode`
  配随机 `PackageCode`，重建包对已装机器就是「同一产品的另一个包」，实测报 1638
  （「已经安装了该产品的另一个版本」），既不给修复也不给升级，纯死路。固定之后同一版本
  重建是同一个包，身份完全确定，§4.1 的例外只剩 revision GUID。
- **合并包无法自动替换按组件发布的旧包。** `upgrade_code()` 按 package 名派生，
  `classveil` 与 `classveil-desktop` 因此是两个不同的 `UpgradeCode`（实测
  `{6D9C23C4-…}` 与 `{7710027A-…}`），`<MajorUpgrade>` 只认同一个 `UpgradeCode`，
  所以旧条目必须手动卸载，否则会两条并列在 Apps & features 里。
- 派生用的版本号是**发布版本号**（`1.0.0-rc.1`），不是 `numeric_version()` 给
  `Product/@Version` 用的 MSI 数值形式（`1.0.0`）；校验身份时必须按前者计算，
  否则会得出「没固定住」的错误结论——本次就错过一次。

### 6.3 Windows

要求：

- 提供独立安装程序。
- 正确配置应用名称和图标。
- 支持标准安装目录。
- 支持卸载。
- 不覆盖用户数据目录。
- 评估代码签名。

实现基线（2026-12-02）：

- **应用名称与图标取自 exe 自身的 PE 资源**，不是取自安装器。gpui 0.2.2 没有窗口图标
  API，其 Windows 后端调用 `LoadImageW(GetModuleHandleW(None), PCWSTR(1), IMAGE_ICON, …)`，
  即取**模块内 id 1 的 group icon**；因此 `apps/classveil-desktop/build.rs` 用 SDK 的
  `rc.exe` 把 `1 ICON "packaging/classveil.ico"` 与 `VS_VERSION_INFO` 编译进去，经
  `cargo:rustc-link-arg-bins` 交给链接器。一处资源同时确定标题栏、任务栏、Explorer
  与「打开方式」列表里的图标和名称。
- `rc.exe` 找不到、资产缺失或 `rc` 拒绝脚本都只降级为 `cargo::warning`，不阻断
  `cargo check`（JRX-TECH-013 §3.2 的 `unsafe_code = "forbid"` 下，构建脚本没有资格
  让一台只想做类型检查的机器构建失败）。把「发布产物没有图标」变成硬失败的位置是
  `scripts/package.py`：§5.5 冒烟解析成品 PE 的资源目录，要求 `RT_GROUP_ICON` 与
  `RT_VERSION` 同时存在。
- MSI 侧 `<Icon>` + `ARPPRODUCTICON` 与开始菜单 `Shortcut Icon=` 复用**同一份**资产
  （`--icon`，默认 `packaging/classveil.ico`，`--icon none` 显式放弃并在发布说明里记
  一条），避免程序图标与 Add/Remove Programs 图标各画各的。
- **开始菜单快捷方式必须挂在 `ProgramMenuFolder` 下**，不能用 WiX v2 遗留的
  `MenuProgramsFolder` / `APPSTARTMENU`：后两个名字 WiX 认、Windows Installer 却没有对应
  属性，于是整条目录树被当成 `TARGETDIR` 下的相对路径。实测安装日志里
  `APPSTARTMENU = F:\Classveil\`——快捷方式落到**源盘根目录**，开始菜单里根本没有它，
  而图标做得再对也看不见。改对之后同一份日志给出
  `STARTMENUDIR = <ProgramData>\Microsoft\Windows\Start Menu\Programs\Classveil\`，
  `.lnk` 确实出现在全用户开始菜单。
- 该组件的 KeyPath 取 **HKCU**：`ProgramMenuFolder` 这个目录名会让 WiX 的 ICE38/ICE43/ICE57
  按「per-user 文件夹配 per-machine KeyPath」报错，而 `light` 把 ICE 当硬失败。取舍是用
  HKCU 满足这三条检查、保留 ICE 闸门，而不是 `-sice:` 把它们关掉。残留的不对称写进注释而
  不掩盖：组件写的是机器级数据、状态却记在安装用户名下，换账号做 repair 看不到它。
  KeyPath 类型变了就换 `component_code()` 的种子（本次为 `start-menu-per-user`），
  这是 MSI 对组件结构变化要求重新生成 ComponentCode 的规则。
- **不注册文件关联**：安装包与命令都不写 ProgID、不改 `.jar` 的既有默认打开程序（那是
  JDK 的所有关系，§1.3 非目标）。用户可以在「打开方式」里手动选本 exe，因为它会把
  位置参数当作待反编译路径——启动参数面见 JRX-TECH-013 §5.5.1。
- 不重复嵌入 `RT_MANIFEST`：DPI 感知与通用控件 6 的 manifest 由 gpui 自己链接进来，
  再出一份会与之争 id 1。实测 release exe 的资源类型为
  `RT_ICON / RT_GROUP_ICON / RT_VERSION / RT_MANIFEST`。

### 6.4 macOS

要求：

- 生成标准 `.app` Bundle。
- 提供 `.dmg` 分发包。
- 配置 Bundle Identifier。
- 配置应用图标。
- 评估 Developer ID 签名。
- 正式公开分发时完成适用的公证流程。

### 6.5 Linux

要求：

- 提供可执行应用包。
- 明确系统动态库要求。
- 提供适用的安装和卸载说明。
- 避免依赖用户未安装的特殊运行环境。

AppImage、DEB 和 RPM 应分别验证依赖与运行行为。

### 6.6 Desktop 资源

应用资源包括：

- Icon。
- 字体。
- 内置 UI 资源。
- 必要配置模板。
- 许可证和 NOTICE。

不应将用户分析数据打包进应用程序。

Icon 资源的实现基线（2026-12-02）：

- 图标是**推导出来的，不是手绘位图**：`packaging/make-icon.py` 用 1024 单位设计网格上的
  闭式距离函数逐子像素求值，纯标准库、零依赖、可重跑，`--check` 校验已提交资产与脚本
  输出一致。理由与 §15.1 同源——一个无法回答「这个像素从哪来」的二进制 blob 没法做
  许可与来源审查。
- 配色取自应用自身的令牌层（`src/style.rs` 的 DARK 调色板），使任务栏图标与窗口内容
  读起来是同一个应用。
- 笔画宽度、缺口角度与描边按尺寸分档而非等比缩放：16px 的图形若是 256px 的缩小版就是一
  团糊。分档表在脚本里是可见的常量，相当于人工 icon editor 的 hinting。
- 产出 `packaging/classveil.ico`（16/20/24/32/40/48/64/128/256 九槽；20 与 40 是
  125%/150% 缩放步，缺了 Explorer 会重采样 16/32 而发虚）与 `packaging/png/` 同图 PNG
  集，供 Linux hicolor 与文档使用。
- 该文件是**唯一**的图标真值：exe 的 PE 资源（`build.rs`）、MSI 的 `--icon` 默认值
  都指向它，因此三处不可能不一致。

---

## 7. Agent Skill 打包规范

### 7.1 产品定义

Skill 名称：

`classveil-java-analysis`

Skill 的职责是指导 Agent 通过 CLI 使用 Classveil。

Skill 本身不是可执行反编译引擎。

### 7.2 分发目录

```text
classveil-java-analysis/
├── SKILL.md
├── references/
│   ├── cli-commands.md
│   ├── output-schema.md
│   ├── workflows.md
│   └── security.md
├── examples/
│   ├── decompile-example.md
│   └── analysis-example.md
└── scripts/
    └── validate-environment.sh
```

实际内容必须遵循 JRX-TECH-015。

### 7.3 分发格式

支持：

- 原始目录。
- ZIP 压缩包。
- Git 仓库目录。

Skill 应能够独立分发，不要求用户安装 Desktop。

### 7.4 Skill 安装前置条件

Agent 环境必须：

1. 能够读取 Skill 文件。
2. 具备执行本地 CLI 的能力。
3. 获得用户授权的文件访问权限。
4. 能够处理 CLI 的结构化输出。

Skill 交付到 agent 目录由 CLI 完成，不由安装包完成（TECH-015 §16.3）：合并安装包只
保证载荷与程序同包（§6.2.1），`classveil skill install --agent <name>` 才决定它在
某个 agent 里的位置，`--dir <SKILLS ROOT>` 覆盖未登记的 agent，`--scope project`
写入项目级 agent 目录。安装写 provenance marker，因此更新能区分“我们发布的旧版”与
“用户改过的文件”，后者默认保留（TECH-015 §16.4）。

### 7.5 Skill 与 CLI 版本

Skill 必须明确其兼容的 CLI 版本范围。

CLI 与 Skill 不兼容时：

- 不得假设命令有效。
- 不得继续调用未经确认的参数。
- 应提示用户升级或使用兼容 Skill。
- 不得通过模拟 CLI 行为掩盖不兼容。

---

## 8. 统一安装目录规范

### 8.1 应用安装目录

应用程序和用户数据必须分离。

推荐结构：

```text
Application Installation
├── binaries/
├── resources/
└── licenses/
```

用户数据：

```text
User Data
├── config/
├── database/
├── artifacts/
├── logs/
├── cache/
└── backups/
```

### 8.2 平台目录

应遵循操作系统标准应用目录。

| 平台 | 应用数据参考 |
|---|---|
| Windows | `%LOCALAPPDATA%/Classveil` |
| macOS | `~/Library/Application Support/Classveil` |
| Linux | `$XDG_DATA_HOME/classveil` |

配置和缓存目录应分别遵循操作系统对应的配置目录与缓存目录标准。

### 8.3 目录管理原则

- 应用升级不删除用户数据。
- 用户卸载不默认删除分析 Artifact。
- 数据目录可以由用户配置。
- 临时文件与正式 Artifact 分离。
- 日志与 Artifact 分离。
- 缓存可以重建。
- 数据库必须支持备份和恢复。

---

## 9. SQLite 初始化与迁移

### 9.1 初始化

首次启动时：

1. 确定用户数据目录。
2. 创建必要目录。
3. 检查数据库是否存在。
4. 不存在时初始化 SQLite。
5. 执行 Schema Migration。
6. 验证数据库完整性。
7. 初始化必要配置。

### 9.2 Migration 规范

数据库 Schema Version 必须独立管理。

应用版本与数据库版本不能直接等同。

### 9.3 迁移策略

```mermaid
flowchart TD
    A["Application Startup"] --> B["Read Schema Version"]
    B --> C{"Version Match?"}
    C -->|Yes| D["Open Database"]
    C -->|No| E["Check Migration Path"]
    E --> F["Create Backup"]
    F --> G["Execute Migration"]
    G --> H{"Migration Success?"}
    H -->|Yes| I["Verify Schema"]
    H -->|No| J["Report Error"]
    I --> D
```

### 9.4 迁移安全

- 迁移前评估备份策略。
- 迁移过程必须具有一致性保证。
- 失败时保留可恢复状态。
- 不得静默丢弃用户数据。
- 不支持的数据库版本必须明确报错。
- 不得通过直接修改数据库文件绕过 Migration。

---

## 10. Artifact 数据兼容性

### 10.1 数据独立性

Artifact 不属于应用安装包。

应用升级不得直接覆盖或删除 Artifact 文件。

### 10.2 格式版本

Artifact Manifest 应包含：

- Artifact Format Version。
- Producer Version。
- Artifact Type。
- Content Metadata。
- Integrity Information。

### 10.3 兼容性策略

| 情况 | 处理策略 |
|---|---|
| 当前版本格式 | 正常读取 |
| 较旧兼容格式 | 兼容读取 |
| 可迁移格式 | 通过受控迁移 |
| 不兼容格式 | 明确提示 |
| 损坏格式 | 完整性错误 |

### 10.4 数据迁移约束

不得将所有历史 Artifact 迁移强制绑定到应用安装流程。

Artifact 迁移应独立、可追踪、可验证。

---

## 11. 升级机制

### 11.1 升级原则

V1 采用用户主动下载安装包的升级模式。

不建设强制自动更新机制。

### 11.2 升级流程

```mermaid
flowchart TD
    A["Download New Version"] --> B["Verify Signature"]
    B --> C["Verify Checksum"]
    C --> D["Install New Application"]
    D --> E["Detect Existing Data"]
    E --> F["Check Schema Compatibility"]
    F --> G["Run Migration If Needed"]
    G --> H["Start Application"]
    H --> I["Verify Successful Startup"]
```

### 11.3 升级前检查

- 安装包签名。
- 文件完整性。
- 目标平台。
- 当前应用版本。
- 数据库版本。
- Artifact 格式兼容性。
- 磁盘剩余空间。

### 11.4 升级失败

升级失败时：

- 不得删除旧数据。
- 保留诊断日志。
- 提供恢复说明。
- 避免重复执行不安全的迁移。
- 允许用户重新启动旧版本（前提是数据格式兼容）。

---

## 12. 签名与完整性验证

### 12.1 建设目标

确保发布制品来自可信构建过程，并且在传输和分发过程中未被篡改。

### 12.2 验证机制

建议组合使用：

- SHA-256 Checksum。
- 平台代码签名。
- Release Manifest。
- Git Tag。
- 构建来源证明。

### 12.3 发布文件

每个正式版本应包含：

```text
release/
├── classveil-windows-x64.msi            # 合并安装包：CLI + Desktop + Skill（§6.2.1）
├── classveil-linux-x64.deb
├── classveil-desktop-macos-aarch64.dmg
├── classveil-desktop-linux-x64.AppImage
├── classveil-cli-windows-x64.zip
├── classveil-desktop-windows-x64.zip
├── classveil-cli-macos-aarch64.tar.gz
├── classveil-cli-linux-x64.tar.gz
├── classveil-java-analysis.zip
├── SHA256SUMS
├── SHA256SUMS.sig
├── release-manifest.json
└── CHANGELOG.md
```

具体文件名必须与实际构建目标一致。

> 修订（2026-12-02）：Windows/Linux 的原生安装包由 `classveil-desktop-<platform>.msi`
> 更名为合并包 `classveil-<platform>.<msi|deb>`（§6.2.1），便携归档名不变。

### 12.4 签名要求

- 私钥不得存储在源码仓库。
- 签名凭据应使用受控 CI Secret。
- 签名过程应与普通开发构建隔离。
- 发布文件应能够验证签名。
- 签名失败不得发布正式版本。

### 12.5 完整性与真实性

Checksum 用于检测文件是否变化。

签名用于验证发布者身份和文件真实性。

二者不能相互替代。

---

## 13. 离线分发

### 13.1 建设目标

Classveil 采用 Local-first 和 Offline-first 原则。

正式安装包不得要求用户在线下载核心运行组件。

### 13.2 离线安装要求

- Desktop 安装包包含必要应用资源。
- CLI 安装包包含完整可执行程序。
- Skill 包含完整文档和必要辅助文件。
- 不要求在线拉取第三方反编译引擎。
- 不要求运行时下载 JDK。
- 不要求启动在线授权服务。

### 13.3 离线升级

用户可以通过独立安装包完成版本升级。

离线环境下，签名和 Checksum 验证仍然有效。

---

## 14. 发布清单与制品管理

### 14.1 Release Manifest

每个正式版本必须生成统一发布清单。

示例：

```json
{
  "product": "Classveil",
  "version": "1.0.0",
  "channel": "stable",
  "git_commit": "example-commit",
  "components": [
    {
      "name": "classveil-desktop",
      "version": "1.0.0",
      "target": "x86_64-pc-windows-msvc"
    },
    {
      "name": "classveil-cli",
      "version": "1.0.0",
      "target": "x86_64-unknown-linux-gnu"
    },
    {
      "name": "classveil-java-analysis",
      "version": "1.0.0"
    }
  ]
}
```

### 14.2 制品清单字段

至少包括：

- Product Name。
- Product Version。
- Component Name。
- Component Version。
- Platform。
- Architecture。
- File Name。
- File Size。
- SHA-256。
- Signature Status。
- Build Commit。
- Build Timestamp。

### 14.3 制品保存

发布制品应具有：

- 唯一版本标识。
- 不可变发布记录。
- 完整校验信息。
- 对应源代码版本。
- 对应测试结果。

正式发布的文件不得被静默替换。

---

## 15. 许可证与第三方声明

### 15.1 许可证要求

每个发布包应提供适用的许可证信息。

### 15.2 第三方依赖

应生成第三方依赖清单，明确：

- 依赖名称。
- 版本。
- 许可证。
- 来源。
- 使用范围。

### 15.3 许可证审查

正式发布前应检查：

- Rust Crate 许可证。
- UI 依赖许可证。
- SQLite 相关许可证。
- 字体许可证。
- 图标资源许可证。
- 打包工具许可证。

不得因依赖工具自动生成清单就视为许可证审查已经完成。

---

## 16. 发布流程

### 16.1 发布阶段

```mermaid
flowchart TD
    A["Release Candidate"] --> B["Version Freeze"]
    B --> C["Build Matrix"]
    C --> D["Run Test Suites"]
    D --> E["Package Artifacts"]
    E --> F["Verify Dependencies"]
    F --> G["Generate Manifest"]
    G --> H["Sign Packages"]
    H --> I["Verify Signatures"]
    I --> J["Publish Release"]
    J --> K["Post-release Smoke Test"]
```

### 16.2 发布门禁

正式发布必须满足：

1. Release Tag 已创建。
2. Workspace 构建成功。
3. 测试质量门禁通过。
4. 所有目标平台构建通过。
5. 安装包验证通过。
6. CLI Smoke Test 通过。
7. Desktop 启动验证通过。
8. Skill 结构检查通过。
9. 许可证审查完成。
10. Checksum 生成完成。
11. 签名验证通过。
12. Release Manifest 完整。

### 16.3 发布后验证

正式发布后应进行：

- 安装测试。
- 启动测试。
- CLI 基本命令测试。
- Skill 目录验证。
- 文件完整性验证。
- 数据目录初始化测试。

---

## 17. 发布故障与回滚

### 17.1 故障类型

| 故障 | 处理方式 |
|---|---|
| 构建失败 | 停止发布 |
| 测试失败 | 停止发布 |
| 打包失败 | 停止发布 |
| 签名失败 | 停止发布 |
| 文件损坏 | 撤回发布制品 |
| 安装失败 | 提供修复版本 |
| 数据迁移失败 | 保留数据并提供恢复路径 |
| 版本兼容问题 | 发布修复版本或回退方案 |

### 17.2 发布撤回

撤回发布时：

- 保留发布记录。
- 标记版本状态。
- 停止推荐下载。
- 保留问题诊断。
- 不得静默删除历史版本信息。

### 17.3 数据回滚

应用程序回滚不等于数据库自动回滚。

必须先确认旧版本能否读取当前数据库和 Artifact 格式。

---

## 18. 版本兼容矩阵

### 18.1 组件兼容

建议建立统一兼容矩阵：

| Desktop | CLI | Skill | 状态 |
|---|---|---|---|
| 1.0.x | 1.0.x | 1.0.x | 完全兼容 |
| 1.1.x | 1.1.x | 1.0.x | 按 CLI 契约验证 |
| 1.1.x | 1.0.x | 1.0.x | 需要兼容性检查 |
| 2.x | 1.x | 1.x | 默认不保证兼容 |

实际矩阵必须依据真实 CLI Contract、输出 Schema 和 Artifact Format 版本生成。

### 18.2 兼容性检查

启动时或调用前应识别：

- CLI 版本。
- CLI 输出 Schema Version。
- Skill 声明的兼容版本。
- 数据库 Schema Version。
- Artifact Format Version。

### 18.3 向后兼容

版本升级不得无理由破坏：

- CLI 已发布命令契约。
- JSON Schema 契约。
- Artifact 读取能力。
- SQLite Migration 路径。

重大不兼容变化必须通过 MAJOR 版本和迁移说明表达。

---

## 19. 安装与卸载安全

### 19.1 安装安全

- 验证安装包来源。
- 验证签名。
- 验证文件完整性。
- 限制安装目录。
- 不执行目标 Java 文件。
- 不修改无关系统配置。

### 19.2 卸载安全

卸载程序必须区分：

| 数据 | 默认处理 |
|---|---|
| 应用二进制 | 删除 |
| 应用资源 | 删除 |
| 用户配置 | 保留或提供明确选择 |
| SQLite 数据库 | 保留 |
| Artifact | 保留 |
| 日志 | 提供清理选择 |
| Cache | 可清理 |

不得将删除用户 Artifact 作为默认卸载行为。

### 19.3 覆盖安装

覆盖安装必须避免：

- 覆盖数据库。
- 覆盖用户配置。
- 覆盖 Artifact。
- 删除用户自定义 Skill 文件。
- 清理用户指定的数据目录。

---

## 20. 发布自动化

### 20.1 自动化目标

自动化处理：

- 版本检查。
- 多平台构建。
- 测试。
- 打包。
- 文件校验。
- 签名。
- Manifest 生成。
- 发布。

### 20.2 自动化边界

发布自动化不得：

- 修改用户数据。
- 自动覆盖正式 Artifact。
- 在未通过测试时发布 Stable。
- 将未授权文件打入安装包。
- 泄露签名密钥。

### 20.3 构建缓存

可以使用 Cargo Build Cache 提高 CI 效率。

但缓存必须满足：

- 版本隔离。
- 平台隔离。
- 工具链隔离。
- 不把缓存作为正式发布制品。
- 缓存损坏时能够重新构建。

---

## 21. 技术决策记录

| 决策编号 | 决策事项 | 结论 |
|---|---|---|
| JRX-TECH-018-ADR-001 | 产品分发单元 | Desktop、CLI、Skill 三类 |
| JRX-TECH-018-ADR-002 | 版本管理 | Semantic Versioning |
| JRX-TECH-018-ADR-003 | 构建体系 | Cargo Workspace |
| JRX-TECH-018-ADR-004 | CLI 分发 | 独立二进制 |
| JRX-TECH-018-ADR-005 | Desktop 分发 | 平台原生安装包 |
| JRX-TECH-018-ADR-006 | Skill 分发 | 可移植目录与 ZIP |
| JRX-TECH-018-ADR-007 | 用户数据 | 与应用安装目录分离 |
| JRX-TECH-018-ADR-008 | SQLite Migration | 独立 Schema Version |
| JRX-TECH-018-ADR-009 | 升级 | V1 用户主动升级 |
| JRX-TECH-018-ADR-010 | 完整性 | Checksum 与签名 |
| JRX-TECH-018-ADR-011 | 离线能力 | 独立离线安装 |
| JRX-TECH-018-ADR-012 | 发布制品 | Release Manifest |
| JRX-TECH-018-ADR-013 | 数据安全 | 默认保留用户数据 |
| JRX-TECH-018-ADR-014 | 发布流程 | 自动化构建和质量门禁 |

---

## 22. 验收标准

### 构建与版本

- [ ] 产品版本管理规范建立。
- [ ] Cargo Workspace 发布构建成功。
- [ ] 构建产物包含版本和 Commit 信息。
- [ ] 构建结果可追溯。

### CLI

- [ ] CLI 独立分发。
- [ ] Windows、macOS、Linux 目标构建通过。
- [ ] 无 JDK/JVM 运行时依赖。
- [ ] 安装和卸载验证通过。

### Desktop

- [ ] Windows 安装包生成。
- [ ] macOS 应用包生成。
- [ ] Linux 分发包生成。
- [ ] 各平台启动验证通过。
- [ ] 用户数据与应用安装目录分离。
- [ ] 每次发布只出一个合并安装包，CLI/Desktop/Skill 同包（§6.2.1）。
- [ ] 安装包解包后的布局可被 `classveil skill list` 直接识别（无需环境变量）。
- [ ] Windows 桌面 exe 的 PE 资源含 `RT_GROUP_ICON` 与 `RT_VERSION`，由 §5.5 冒烟自动
      校验（§6.3）；`packaging/make-icon.py --check` 通过。
- [ ] 把 exe 设为 `.jar` 的「打开方式」后双击，工作台窗口内出现该路径的反编译任务
      （§6.3 不注册关联，但传进来的路径必须被接住）。

### Skill

- [ ] Skill 目录结构完整。
- [ ] Skill 独立分发。
- [ ] Skill 与 CLI 版本兼容关系明确。
- [ ] 示例工作流验证通过。
- [ ] `classveil skill install --agent <name>` 覆盖已登记 agent，未登记 agent 由 `--dir` 可达（§7.4）。
- [ ] 安装记录 provenance marker，用户改过的文件不被静默覆盖，卸载只删可证明的文件。

### 数据与升级

- [ ] SQLite 初始化通过。
- [ ] Schema Migration 测试通过。
- [ ] Artifact 兼容性验证通过。
- [ ] 用户数据保留机制通过。
- [ ] 离线升级验证通过。

### 发布安全

- [ ] SHA-256 文件清单生成。
- [ ] 正式制品签名。
- [ ] 签名验证通过。
- [ ] 第三方许可证清单生成。
- [ ] Release Manifest 完整。
- [ ] 发布后 Smoke Test 通过。

---

## 23. 本规范结论

Classveil 采用统一产品版本体系和独立分发单元。

Desktop、CLI 和 Agent Skill 可以独立安装、升级和使用，但共享同一套产品能力契约。

应用程序安装目录与用户数据目录严格分离，SQLite Schema 和 Artifact Format 独立管理版本。

V1 采用离线安装和用户主动升级模式，不引入自动更新服务、在线激活系统或云端分发依赖。

**Classveil 的分发体系必须保证：安装简单、运行独立、版本可追溯、数据不丢失、制品可验证、离线可使用。**

本规范完成后，Classveil 打包与分发架构设计基线正式确定。