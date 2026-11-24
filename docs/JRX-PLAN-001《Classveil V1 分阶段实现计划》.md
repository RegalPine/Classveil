# JRX-PLAN-001《Classveil V1 分阶段实现计划》

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-PLAN-001 |
| 文档类型 | 分阶段实现计划（Master Implementation Plan） |
| 版本 | 1.0 |
| 状态 | Baseline |
| 适用产品 | Classveil — Java Reverse Engineering & Decompilation Workbench |
| 技术栈 | Rust、egui/eframe、clap、SQLite |
| 上位依据 | JRX-TECH-020《工程路线图与里程碑规范》 |
| 架构基线 | JRX-ARCH-001～006、JRX-CORE-001～012、JRX-TECH-001～020 |

---

## 1. 文档定位

### 1.1 目的

本计划将 JRX-TECH-020 定义的八阶段工程路线（Phase 0～7 / M0～M7）转化为一份可直接执行的总体实现计划：

1. 统一各阶段的实施顺序、工作包映射与交付物。
2. 打通已有各里程碑规范（JRX-M0～JRX-M5）之间的衔接关系。
3. 补齐尚无实施方案的 M6（Product Experience）与 M7（Release & Stabilization）的工作包定义。
4. 建立跨阶段的质量门禁、并行工作流、风险治理与进度追踪机制。
5. 给出当前可立即启动的执行清单。

### 1.2 与现有文档的关系

本计划不重复各规范的技术细节，仅做编排与衔接。实现细节以下列文档为准：

| 阶段 | 权威规范 | 已有实施文档 |
|---|---|---|
| M0 | JRX-TECH-001～020 | JRX-M0-PLAN-001（M0 任务清单）、WF-001～008、JRX-M0-ACCEPT-001 |
| M1 | JRX-CORE-002/003 | JRX-M1-001～009 |
| M2 | JRX-CORE-004 | JRX-M2-001～010 |
| M3 | JRX-CORE-005～008 | JRX-M3-001～012、JRX-M3-PLAN-001 |
| M4 | JRX-CORE-009～012 | JRX-M4-001～012 |
| M5 | JRX-TECH-006～012/016 | JRX-M5-PLAN-001、JRX-M5-WF-101～112 |
| M6 | JRX-TECH-013/014/015/019、JRX-ARCH-002 | 本计划第 10 章（首次定义） |
| M7 | JRX-TECH-017/018/019 | 本计划第 11 章（首次定义） |

### 1.3 编号约定

- JRX-TECH-020 中 Phase 1～4 的工作包编号（WF-101～WF-412）与 M5 实施方案编号（JRX-M5-WF-101～112）存在数字重叠。本计划统一约定：
  - M0 工作包沿用 `WF-001～WF-009`。
  - M1～M4 以里程碑规范编号（如 `JRX-M1-004`）作为实施单元，TECH-020 的 WF 编号仅作映射参考。
  - M5 工作包统一使用 `JRX-M5-WF-1xx` 全称。
  - M6/M7 新定义工作包使用 `M6-WF-0x` / `M7-WF-0x`，避免与既有编号冲突。
- 进度状态沿用 JRX-TECH-020 §17/§18：Planned → Ready → In Progress → In Review → Accepted；实现进度区分 Implemented / Verified / Accepted。

### 1.4 总体原则（继承 JRX-TECH-020）

1. 核心引擎优先：资源优先投入 M1～M4，UI 不得先于引擎完成度过度建设。
2. 端到端验证：每个里程碑必须形成可运行、可测试的链路结果，不以"单元测试通过"替代产品能力。
3. 里程碑串行准入：M0→M1→…→M7 依赖方向不可破坏；允许阶段内并行与跨阶段辅助工作流并行。
4. V1 范围冻结：新需求走变更记录，不得以新增规范代替工程验证。
5. 安全底线：不可信输入不导致无限内存分配、不触发目标程序执行、不破坏用户数据。

---

## 2. 总体阶段概览

### 2.1 阶段总表

| 里程碑 | 阶段名称 | 核心目标 | 关键交付物 | 规模 | 状态 |
|---|---|---|---|---|---|
| M0 | Engineering Foundation | 可编译、可测试、可 CI 的 Rust 工程基础 | Workspace、Crate 边界、错误/日志/CI/Platform | S | Verified（本地）；远程 CI 待运行 |
| M1 | Java Class Foundation | 安全解析 Class 文件与字节码 | Parser、Constant Pool、指令模型、Corpus | M | Verified（本地）；远程 CI 待运行（KI-001） |
| M2 | JVM Semantic Foundation | 字节码 → JVM 语义模型 | 类型系统、栈/局部变 量/Frame 模型、StackMapTable 验证 | M | Verified（本地）；远程 CI 待运行（KI-001） |
| M3 | IR & Analysis | 统一 IR 与静态分析 | CFG、Dominance、Loop、SSA、Def-Use、类型传播 | L | Verified（本地）；远程 CI 待运行（KI-001） |
| M4 | Java Source Recovery | 语义恢复与源码生成（核心里程碑） | 表达式/语句/控制流恢复、AST、Generator、质量评估 | L | Planned |
| M5 | Application Ready | 应用服务与完整 Pipeline | Application Services、Task/Pipeline Runtime、SQLite、Artifact、CLI/Desktop/Skill 基础集成 | L | Planned |
| M6 | Product Experience | 三形态产品体验完善与一致性 | Desktop 完整工作流、CLI 契约冻结、Skill 工作流、跨平台 UI 验证 | M | Planned |
| M7 | Release & Stabilization | 稳定性、跨平台与正式发布 | 全量测试门禁、三平台安装包、签名、Release Manifest、V1 发布 | M | Planned |

规模说明：S/M/L 为相对工作量级（非日历排期），用于资源分配参考；具体排期在各阶段启动时依据实际人力确定。

### 2.2 里程碑依赖与阶段内节奏

```mermaid
flowchart LR
    M0 --> M1 --> M2 --> M3 --> M4 --> M5 --> M6 --> M7
```

每个里程碑内部统一遵循以下节奏：

```text
准入核查（上一里程碑 Accepted + 架构基线确认）
  → 工作包实施（按依赖顺序，允许无依赖并行）
  → 阶段测试与质量门禁
  → 里程碑验收（Exit Criteria 全项通过）
  → 阶段报告归档（完成/未完成工作包、测试结果、质量指标、风险、变更记录）
  → 下一里程碑准入结论
```

### 2.3 允许的并行工作流

| 并行工作流 | 启动时机 | 约束 |
|---|---|---|
| Java Corpus 语料建设 | M0 期间启动，M1 起持续扩充 | 不阻塞引擎主线；分层语料按 TECH-017 |
| 测试基础设施（Golden/Fuzz 框架） | M1 起与引擎开发并行 | 测试代码与产品代码同门禁 |
| CLI 基础框架（clap 骨架、输出格式） | M4 后期可并行 | 命令契约以 TECH-014 为准，业务接线在 M5 |
| Desktop 基础界面骨架（eframe 窗口、导航） | M5 期间与 Application Services 并行 | 不得直接依赖 Engine 内部实现 |
| Skill 文档编写 | CLI 契约稳定后（M5-WF-109 验收后） | 仅工作流指导，不含业务逻辑 |
| 发布自动化（打包脚本、CI Release 流水线） | M5 期间提前建设 | 正式验证在 M7 |

---

## 3. M0：Engineering Foundation

### 3.1 目标与范围

建立统一 Rust Workspace 与工程基础设施。详细任务定义以《Classveil M0：Engineering Foundation 工程实施任务清单》（JRX-M0-PLAN-001）与 WF-001～008 实施方案为准，验收以 JRX-M0-ACCEPT-001 为准。

M0 不实现任何 Java 解析、反编译、UI、SQLite 业务模型功能。

### 3.2 工作包与执行顺序

| 顺序 | 工作包 | 内容 | 依据 | 优先级 |
|---|---|---|---|---|
| 1 | WF-001 | Rust Workspace 初始化 | TECH-002、WF-001 | P0 |
| 2 | WF-002 | Crate 边界建立 | TECH-003、WF-002 | P0 |
| 3 | WF-003 | Rust Toolchain 固定 | TECH-002、WF-003 | P0 |
| 4 | WF-004 | Cargo 依赖治理 | TECH-003、WF-004 | P0 |
| 5 | WF-005 | 统一错误体系 | TECH-004、WF-005 | P0 |
| 6 | WF-006 | Logging 基础建设 | TECH-016、WF-006 | P1 |
| 7 | WF-007 | CI 基础流水线 | TECH-017、WF-007 | P0 |
| 8 | WF-008 | Platform 基础抽象 | TECH-019、WF-008 | P1 |
| 9 | WF-009 | 版本和构建元数据 | TECH-018 | P1 |

Crate 结构以 JRX-TECH-002 冻结清单为准：

```text
crates/classveil-domain
crates/classveil-engine
crates/classveil-application
crates/classveil-infrastructure
crates/classveil-platform
apps/classveil-cli
apps/classveil-desktop
```

依赖方向：Domain ← Engine ← Application ← Apps；Infrastructure 实现 Application/Domain 定义的接口；Platform 仅供 Infrastructure 与 Apps 启动边界使用；禁止循环依赖与跨层捷径。

### 3.3 交付物

- Cargo Workspace（含 Cargo.lock、rust-toolchain.toml、rustfmt/clippy 配置）。
- 七个成员 Crate 骨架与依赖关系图。
- 统一错误类型（DomainError/EngineError/ApplicationError/InfrastructureError/PlatformError/ConfigurationError/InternalError）与错误链。
- 结构化日志 Bootstrap（tracing 体系，仅应用启动边界初始化）。
- GitHub Actions CI：fmt / clippy / test / check / 三平台构建 / 依赖审计。
- Platform 抽象（平台标识、应用目录、路径、文件系统、环境访问）。
- 构建元数据（version、git_commit、target、build_timestamp、rustc_version、profile）。

### 3.4 Exit Criteria（M0 Accepted）

- [ ] `cargo check --workspace`、`cargo test --workspace`、fmt、clippy 全部通过。
- [ ] Crate 依赖边界检查通过，无循环依赖。
- [ ] Toolchain 固定、Cargo.lock 提交。
- [ ] 错误体系、日志体系、构建元数据可用且有单元测试。
- [ ] CI 在 PR 上自动执行全部基础门禁。
- [ ] Windows x86_64、macOS（Apple Silicon）、Linux x86_64 编译验证通过。
- [ ] 按 JRX-M0-ACCEPT-001 完成总体验收并归档。

### 3.5 阶段风险

| 风险 | 应对 |
|---|---|
| Crate 边界与规范不一致导致后续返工 | WF-002 验收时逐项核对 TECH-002/003 冻结清单 |
| 浮动 stable 工具链导致构建不可复现 | 初始化时选定具体版本号写入 rust-toolchain.toml |
| 三平台 CI 环境差异 | WF-007 使用原生 Runner，禁用交叉编译替代验证 |

---

## 4. M1：Java Class Foundation

### 4.1 目标与范围

建立安全、完整的 Class 文件解析与字节码基础模型。技术细节以 JRX-M1-001～009 为准。

输入范围覆盖：类/接口、字段、方法、构造方法、静态初始化、常量池、注解、泛型签名、异常表、内部类、Lambda 相关结构（invokedynamic/BootstrapMethods）、Switch 相关结构、调试信息、Module 信息；明确声明支持的 Class File 版本范围（以 JRX-M1-003 冻结范围为准）。

### 4.2 子阶段与执行顺序（继承 JRX-M1-001 §16）

| 顺序 | 子阶段 | 内容 | 权威规范 | TECH-020 映射 |
|---|---|---|---|---|
| 1 | M1-A | Class 文件处理总体架构落地 | JRX-M1-001 | WF-101 |
| 2 | M1-B | Binary Reader（边界检查、安全读取） | JRX-M1-002 | WF-101 |
| 3 | M1-C | Header & Version 解析 | JRX-M1-003 | WF-101 |
| 4 | M1-D | Constant Pool 解析 | JRX-M1-004 | WF-102 |
| 5 | M1-E | Class/Field/Method 结构与 Descriptor 解析 | JRX-M1-005 | WF-103/105 |
| 6 | M1-F | Attributes 解析 | JRX-M1-006 | WF-104 |
| 7 | M1-G | Code、字节码读取、指令模型与解码、Exception Table | JRX-M1-007 | WF-106/107/108 |
| 8 | M1-H | Validation & Diagnostics | JRX-M1-008 | WF-109 |
| 9 | M1-I | Testing & Acceptance（Golden/Fuzz/Corpus） | JRX-M1-009 | WF-110 |

并行项：Class Corpus 分层语料建设（M1-B 起持续进行，M1-I 前完成基础层）。

### 4.3 交付物

- Class File Parser（含 Binary Reader、版本策略）。
- Constant Pool Model、Class Structure Model、Descriptor Model。
- Bytecode Instruction Model 与 Instruction Decoder（全 opcode 覆盖声明范围内的指令）。
- Exception Table 模型。
- Class Validation Report（Fatal/Error/Warning/Info/Hint 分级、稳定诊断编码、文件偏移与 Code Offset 定位）。
- Class Corpus（合法样本 + 非法/损坏样本）与 Parser Golden Tests、Fuzz 基础测试。

### 4.4 Exit Criteria（M1 Accepted）

- [x] 声明范围内 Class 版本解析正确，Golden Tests 通过。
- [x] 常量池、结构、属性、Code、异常表解析与交叉引用校验通过。
- [x] 指令解码覆盖声明范围全部 opcode，wide/tableswitch/lookupswitch 等变长指令正确。
- [x] 非法 Class 安全拒绝：无 panic、无无限内存分配、不执行目标代码。
- [x] Fuzz 基础门禁通过（按 JRX-M1-009 定义的时长与规模）。
- [x] 诊断可定位到文件偏移/Code Offset。
- [x] 按 JRX-M1-009 完成测试与验收归档（docs/engineering/m1-acceptance-report.md；本地 Verified + Conditional Go，与 M0 同口径）。

### 4.5 阶段风险

| 风险 | 应对 |
|---|---|
| 常量池/属性边界情况遗漏（R-010） | 分层 Corpus 覆盖 JDK 各版本编译产物与主流框架产物 |
| 不可信输入资源耗尽（R-005） | Binary Reader 层强制长度/数量上限，Fuzz 常态化 |
| 属性解析范围蔓延 | 未知属性按规范保留原始字节并跳过，不阻塞解析 |

---

## 5. M2：JVM Semantic Foundation

### 5.1 目标与范围

建立字节码到 JVM 语义模型的转换与验证能力。技术细节以 JRX-M2-001～010 为准。

范围衔接说明：JRX-TECH-020 Phase 2 中 WF-207～209（Basic Block/CFG/异常控制流）的正式图模型与分析由 M3 规范（JRX-M3-002/003）承接；M2 仅实现 StackMapTable 验证所需的最小基本块划分与帧传播，不提前建设完整 CFG 分析能力。此映射为本计划的编排决策，实施时以 JRX-M2-001 与 JRX-M3-001 的边界定义为准。

### 5.2 实施单元与执行顺序

| 顺序 | 实施单元 | 内容 | TECH-020 映射 |
|---|---|---|---|
| 1 | JRX-M2-001 | 总体架构落地、模块边界确认 | — |
| 2 | JRX-M2-002 | Instruction Semantic Model（指令语义分类与操作数模型） | WF-205 |
| 3 | JRX-M2-005 | Verification Type System（验证类型格、合并规则） | WF-201 |
| 4 | JRX-M2-003 | Operand Stack Model | WF-202 |
| 5 | JRX-M2-004 | Local Variable Frame Model（含 long/double 双槽语义） | WF-203 |
| 6 | JRX-M2-006 | Instruction Stack Effect（全指令栈效果表） | WF-206 |
| 7 | JRX-M2-007 | Frame State 与 Method Context | WF-204 |
| 8 | JRX-M2-008 | StackMapTable 语义解析与验证 | WF-210 |
| 9 | JRX-M2-009 | JVM Semantic Validation（非法字节码诊断） | WF-210 |
| 10 | JRX-M2-010 | 测试与验收 | — |

顺序说明：类型系统（M2-005）先于栈/局部变量模型，因后两者以验证类型为元素；可按依赖微调，但不得跳过栈效果一致性验证。

### 5.3 交付物

- JVM 指令语义模型与全指令栈效果定义。
- Verification Type System（含类型合并/兼容规则）。
- Operand Stack、Local Variable、Frame State、Method Context 模型。
- StackMapTable 解析与帧一致性验证。
- 语义验证诊断（可定位到原始指令偏移）。
- JVM 语义测试集（指令级 + 方法级 + 非法字节码样本）。

### 5.4 Exit Criteria（M2 Accepted）

- [x] 声明范围内全部指令具备语义定义与栈效果，测试覆盖达标（按 JRX-M2-010）。
- [x] Frame 状态传播与验证正确，long/double 双槽、分支合并、异常处理器入口语义正确。
- [x] StackMapTable 验证与主流 JDK 编译产物一致（JDK 8 -Xverify:all 差分 26 样本 0 未解释分歧）。
- [x] 非法字节码产生结构化诊断而非 panic（DS-012 非法家族 + 变异扫描）。
- [x] 对象构造（new/dup/invokespecial）、方法调用、返回语义正确处理。
- [x] 按 JRX-M2-010 完成测试与验收归档（docs/engineering/m2-acceptance-report.md；本地 Verified + Conditional Go，与 M0/M1 同口径）。

### 5.5 阶段风险

| 风险 | 应对 |
|---|---|
| JVM 语义理解不足（R-001） | 以 JVMS 为基准逐指令建立语义测试；语料含多版本 JDK 产物 |
| 栈效果表遗漏特殊指令 | 建立 opcode 全覆盖清单核对，未实现指令显式报 Unsupported |
| StackMapTable 变体遗漏 | same_frame/append/chop/full_frame 全变体 Golden 覆盖 |

---

## 6. M3：IR & Analysis

### 6.1 目标与范围

建立统一中间表示与静态分析能力。技术细节以 JRX-M3-001～012 与 JRX-M3-PLAN-001 为准。

### 6.2 实施单元与执行顺序

| 顺序 | 实施单元 | 内容 | TECH-020 映射 |
|---|---|---|---|
| 1 | JRX-M3-001 | 总体架构落地 | WF-301 |
| 2 | JRX-M3-002 | CFG 与 Basic Block 模型 | WF-207/208、WF-304 |
| 3 | JRX-M3-003 | CFG 构建与异常控制流 | WF-209 |
| 4 | JRX-M3-004 | Dominance 与 Post-Dominance | WF-304 |
| 5 | JRX-M3-005 | Loop Analysis 与自然循环 | WF-304 |
| 6 | JRX-M3-006 | Method IR 与指令提升 | WF-301/302 |
| 7 | JRX-M3-007 | SSA 与 Phi Node | WF-303/308 |
| 8 | JRX-M3-008 | Def-Use 与 Use-Def Chain | WF-306 |
| 9 | JRX-M3-009 | Data Flow Analysis Framework | WF-305 |
| 10 | JRX-M3-010 | JVM 类型传播与类型分析 | WF-307 |
| 11 | JRX-M3-011 | Method Analysis Orchestration 与结果模型 | WF-309/310 |
| 12 | JRX-M3-012 | 测试与验收 | — |

关键路径：CFG → Dominance → IR 提升 → SSA → Def-Use → 数据流/类型传播 → Orchestration。Loop Analysis 可与 IR 提升并行。

### 6.3 交付物

- CFG/Basic Block 模型（含异常边、不可达块处理）。
- Dominator Tree、Post-Dominator、自然循环识别。
- Method IR（表达 Constant/Variable/Operation/Branch/Jump/Phi/Call/Field/Array/ObjectCreation/ExceptionFlow/Return）。
- SSA 形式与 Phi 放置、Def-Use/Use-Def 链。
- 通用数据流分析框架（格、转移函数、工作表求解、收敛保证）。
- 类型传播与类型推断（含置信度与不确定性表达）。
- Method Analysis Orchestration（阶段编排、失败隔离、资源限制、诊断定位到原始指令）。
- Property Tests、Golden Tests、大型方法压力样本。

### 6.4 Exit Criteria（M3 Accepted）

- [x] IR 完整表达目标指令语义，CFG 与 IR 映射关系明确且可追溯。
- [x] SSA 转换正确（Phi 放置、变量版本一致性 Property Test 通过）。
- [x] Def-Use 链正确，数据流分析在声明范围内收敛。
- [x] 类型推断结果带置信度，不确定类型显式表达。
- [x] 分析错误可定位到原始字节码偏移。
- [x] 超大方法具备资源限制与降级路径，不导致进程失控。
- [x] 按 JRX-M3-012 完成测试与验收归档（docs/engineering/m3-acceptance-report.md；本地 Verified + Conditional Go，与 M0/M1/M2 同口径）。

### 6.5 阶段风险

| 风险 | 应对 |
|---|---|
| IR 设计不适用导致返工（R-002） | M3-006 完成后立即用真实 Corpus 方法做提升验证，再推进 SSA |
| 异常控制流建模错误 | 异常边与 M2 异常处理器语义逐样本比对 |
| 数据流不收敛/超时 | 框架层强制迭代上限与资源预算，超限输出 Partial 结果 |
| 类型推断不准确（R-004） | 置信度分级 + 不确定性显式标注，禁止静默猜测 |

---

## 7. M4：Java Source Recovery（核心里程碑）

### 7.1 目标与范围

将 IR 与分析结果恢复为 Java 高层结构并生成可阅读、可验证的源码，形成自主反编译引擎 MVP。技术细节以 JRX-M4-001～012 为准。

能力优先级（继承 JRX-TECH-020 §8.3）：

- P0（M4 必须）：局部变量、常量、表达式、赋值、方法调用、Return、If/Else、基本循环、Field Access、Object Creation。
- P1（M4 尽力，允许降级）：For/While/Do-While、Switch、Try/Catch/Finally、Break/Continue、多层嵌套。
- P2（可延后至 M6/M7 或 V1.x）：Lambda、Method Reference、泛型恢复、Enum、Record、Annotation、Inner Class、Synthetic 识别。P2 未完成不得阻塞 M4 验收，但必须有明确降级输出与诊断。

### 7.2 实施单元与执行顺序

| 顺序 | 实施单元 | 内容 | TECH-020 映射 |
|---|---|---|---|
| 1 | JRX-M4-001 | 总体架构落地 | WF-401 |
| 2 | JRX-M4-002 | Java Semantic Model | WF-401 |
| 3 | JRX-M4-003 | Expression Recovery | WF-403 |
| 4 | JRX-M4-004 | Statement Recovery | WF-404 |
| 5 | JRX-M4-005 | Structured Control Flow Recovery（if/loop/switch/break/continue） | WF-405/406/407 |
| 6 | JRX-M4-006 | Exception Structure Recovery | WF-408 |
| 7 | JRX-M4-007 | Variable & Scope Recovery | WF-402 |
| 8 | JRX-M4-008 | Java AST Construction | WF-409 |
| 9 | JRX-M4-009 | Java Source Generation（格式、Import、命名） | WF-410/411 |
| 10 | JRX-M4-010 | Source Fidelity & Quality Assessment | WF-412 |
| 11 | JRX-M4-011 | Method/Class Recovery Orchestration 与结果模型 | — |
| 12 | JRX-M4-012 | 测试与验收 | — |

端到端验证点：M4-009 完成后立即打通"单方法字节码 → 源码文本"最小链路；M4-011 完成后打通"整类 → 源码文件"链路，再做质量评估与验收。

### 7.3 交付物

- Java Semantic Model 与表达式/语句恢复器。
- 结构化控制流恢复（含不可结构化区域的降级策略：带标签块/goto 注释等，按 JRX-M4-005）。
- 异常结构恢复（try/catch/finally 模式识别与降级）。
- 变量与作用域恢复（调试信息利用、命名策略、冲突消解）。
- Java AST 与源码生成器（稳定缩进/格式、Import 管理、不确定性注释标识）。
- 质量评估报告（Syntax Validity、Structural/Semantic/Control Flow Fidelity、Type Recovery、Readability、Completeness、Uncertainty 八维度）。
- Recovery Orchestration（方法级失败隔离、Partial 结果、诊断关联）。
- Golden Tests + 编译器辅助语法验证（javac 仅作测试工具，不成为运行时依赖）。

### 7.4 Exit Criteria（M4 Accepted）

- [ ] P0 能力全部恢复正确，Golden Test 通过。
- [ ] P1 能力按 JRX-M4-012 达标或具备明确降级与诊断。
- [ ] 生成源码语法有效率达标（编译器辅助验证，目标值按 JRX-M4-012 与语料规模确定）。
- [ ] 源码格式稳定（同输入多次生成结果一致）。
- [ ] 不确定语义显式报告，不静默输出错误语义。
- [ ] 质量报告可生成且八维度可测量。
- [ ] 单方法/整类恢复链路端到端可运行。
- [ ] 按 JRX-M4-012 完成测试与验收归档。

### 7.5 阶段风险

| 风险 | 应对 |
|---|---|
| 控制流恢复困难（R-003） | 结构化优先 + 分级降级，保留可诊断的非结构化输出 |
| 表达式重组歧义（栈序/三元/短路） | 以 SSA Def-Use 为依据建立模式库，逐模式 Golden 覆盖 |
| 变量命名/作用域冲突 | 命名策略分层（调试信息 > 类型推断 > 序号），冲突显式消解 |
| 质量误判（仅文本快照） | 语法验证 + 语义/控制流一致性验证 + 已知差异报告组合门禁 |

---

## 8. M5：Application Ready

### 8.1 目标与范围

将核心引擎集成为统一应用服务与完整分析 Pipeline，并完成 CLI/Desktop/Skill 的基础集成。以 JRX-M5-PLAN-001 与 JRX-M5-WF-101～112 为准。

范围衔接说明：JRX-M5-PLAN-001 已将 CLI/Desktop/Skill 的基础工作流纳入 M5（WF-109/110/111），覆盖 TECH-020 Phase 6 的基础部分；M6 定位为体验完善、契约冻结与跨平台一致性验证（见第 10 章），不重复建设基础集成。

### 8.2 工作包与执行顺序（继承 JRX-M5-PLAN-001 §16）

| 顺序 | 工作包 | 内容 |
|---|---|---|
| 1 | JRX-M5-WF-101 | Application Bootstrap（统一 ApplicationContext 组装） |
| 2 | JRX-M5-WF-102 | Application Services Integration |
| 3 | JRX-M5-WF-103 | Input Management（Class/JAR 输入、Archive 处理） |
| 4 | JRX-M5-WF-104 | Pipeline Integration（M1→M4 全链路接线） |
| 5 | JRX-M5-WF-105 | Task Management Integration（生命周期、进度、取消） |
| 6 | JRX-M5-WF-106 | Result Management |
| 7 | JRX-M5-WF-107 | Artifact Integration（文件系统存储 + SQLite 索引、Commit 一致性） |
| 8 | JRX-M5-WF-108 | Diagnostics Integration |
| 9 | JRX-M5-WF-109 | CLI Integration |
| 10 | JRX-M5-WF-110 | Desktop Integration |
| 11 | JRX-M5-WF-111 | Agent Skill Integration |
| 12 | JRX-M5-WF-112 | Application Integration Testing |

并行项：WF-109/110/111 在 WF-108 验收后可并行；发布自动化脚本建设可同期启动。

### 8.3 关键架构约束

- Desktop/CLI 只经 Application Services 访问能力；Skill 只经 CLI；三形态结果语义一致。
- SQLite 仅存 Metadata/索引；Artifact 内容存文件系统；Commit 具备一致性与完整性验证。
- Pipeline 支持取消、资源限制、失败隔离、Partial 成功表达。
- Application 层不复制 Engine 算法，不承担字节码语义分析。

### 8.4 Exit Criteria（M5 Accepted）

- [ ] 完整 Pipeline（Input Validation → … → Quality Assessment → Artifact Commit）端到端运行。
- [ ] 任务生命周期完整，取消与资源限制生效，失败阶段可诊断。
- [ ] SQLite 持久化、Migration 基础、Artifact Commit 一致性测试通过。
- [ ] 缓存失效与重建正常。
- [ ] CLI 核心命令、Desktop 基础工作流、Skill 基础工作流可用且共享 Application Services。
- [ ] 按 JRX-M5-WF-112 完成集成测试（含失败注入测试）并归档。

### 8.5 阶段风险

| 风险 | 应对 |
|---|---|
| SQLite 数据损坏（R-007） | Migration 版本化、事务边界、Integrity Check、备份策略 |
| Artifact 丢失（R-008） | Commit Coordinator 两阶段提交语义 + 完整性校验 |
| 大 JAR 资源耗尽（R-005） | Resource Governance 全链路预算、逐类失败隔离 |
| 三形态语义漂移 | 统一结果模型 + 跨入口一致性集成测试 |

---

## 9. M5 → M6 衔接原则

M5 验收后，产品已具备"可用"形态；M6 的目标是"好用且一致"。M6 不新增引擎能力、不改变 Application Services 边界，仅做体验层完善与契约冻结。M6 期间发现的引擎缺陷按缺陷流程回流修复，不作为 M6 新功能。

---

## 10. M6：Product Experience（本计划首次定义工作包）

### 10.1 目标

完善 Desktop、CLI、Agent Skill 三形态体验，冻结对外契约，完成跨平台 UI 验证，达到 JRX-TECH-020 §10 的 M6 验收标准。

### 10.2 工作包定义

| 工作包 | 名称 | 目标 | 依据 | 依赖 |
|---|---|---|---|---|
| M6-WF-01 | Desktop 工作流完善 | 项目创建/打开、JAR/Class 导入、Class Explorer、类结构/方法/字段浏览、源码查看、任务状态、诊断展示、导出、Artifact 管理十项 MVP 能力完整可用 | TECH-013、ARCH-002 | M5 Accepted |
| M6-WF-02 | 源码阅读体验 | 源码视图语法高亮、行号、诊断标记内联、不确定语义标识展示、方法定位导航 | TECH-013 | M6-WF-01 |
| M6-WF-03 | 诊断与质量报告 UI | 诊断分级过滤、定位跳转（Class/Method/Offset）、质量报告可视化、Partial/Unsupported/Failed 状态清晰表达 | TECH-013/016 | M6-WF-01 |
| M6-WF-04 | CLI 契约冻结 | 命令层级/参数/退出码按 TECH-014 冻结；version/inspect/decompile/analyze/report/export 全命令验收；JSON/JSONL 输出 Schema 冻结并版本化 | TECH-014 | M5-WF-109 |
| M6-WF-05 | Agent Skill 完善 | 环境检查、Class/JAR 分析、反编译执行、结果查询、诊断解释、Artifact 导出七类工作流文档与示例完整；Skill 与冻结后 CLI 契约对齐 | TECH-015 | M6-WF-04 |
| M6-WF-06 | 跨平台 UI 验证 | Windows/macOS/Linux 三平台 Desktop 冒烟与关键工作流验证；DPI/字体/路径/文件对话框差异处理 | TECH-019 | M6-WF-01～03 |
| M6-WF-07 | 三形态一致性验收 | 同一输入经 Desktop/CLI/Skill 产生语义一致的结果；一致性测试纳入 CI | TECH-020 §10.6 | M6-WF-04/05/06 |

### 10.3 执行顺序

```mermaid
flowchart TD
    A[M6-WF-01 Desktop 工作流] --> B[M6-WF-02 源码阅读]
    A --> C[M6-WF-03 诊断 UI]
    D[M6-WF-04 CLI 契约冻结] --> E[M6-WF-05 Skill 完善]
    B --> F[M6-WF-06 跨平台 UI 验证]
    C --> F
    E --> G[M6-WF-07 一致性验收]
    F --> G
```

M6-WF-04 与 M6-WF-01～03 可并行。

### 10.4 Exit Criteria（M6 Accepted）

- [x] Desktop 十项 MVP 能力全部可演示且通过 UI 冒烟测试（DT-001…028，28 passed + lib 61 passed）。
- [x] CLI Contract Test 通过，JSON/JSONL Schema 冻结并文档化（CT-001…006 + contracts/ 三份文件）。
- [x] Skill Workflow Test 通过（七类工作流；SK-001…024，24 passed，CE-006 逐块真跑文档命令）。
- [x] 三平台 UI 验证通过，平台差异不泄漏到 Application 层（m6-crossplatform-checklist.md + DT-027/028 + 架构门禁 PASS）。
- [x] 三形态一致性测试通过并纳入 CI（CE-001…006，由 ci.yml quality Test 与三平台 matrix 覆盖）。
- [x] 对外契约（CLI Contract、Skill 接口、Artifact Format）版本化归档（contracts/ + skills/ schemas/references）。
- [x] 按 JRX-PLAN-001 §10.4 / JRX-TECH-020 §10.6 完成验收归档（docs/engineering/m6-acceptance-report.md；本地 Verified + Conditional Go，与 M0…M5 同口径）。

---

## 11. M7：Release & Stabilization（本计划首次定义工作包）

### 11.1 目标

完成全量质量门禁、稳定性验证、三平台打包签名与正式发布，达成 JRX-TECH-020 §11/§21 的 V1 最终验收。

### 11.2 工作包定义

| 工作包 | 名称 | 目标 | 依据 | TECH-020 映射 |
|---|---|---|---|---|
| M7-WF-01 | 全量测试收口 | Unit/Integration/Corpus/Golden/Property/Fuzz 全量执行并达标；测试缺口补齐 | TECH-017 | WF-701～704 |
| M7-WF-02 | 性能与稳定性测试 | 大型 JAR、海量 Class、超大方法、深嵌套、长时任务、取消、DB 锁竞争、磁盘/内存不足场景验证；建立性能基线 | TECH-017 | WF-705 |
| M7-WF-03 | 安全验证 | 非法 Class/损坏 Archive/恶意构造输入 Fuzz 收口；资源耗尽防护验证；依赖漏洞审计清零或登记豁免 | TECH-017 | WF-706 |
| M7-WF-04 | Windows 打包 | 安装包/便携包构建、安装卸载验证 | TECH-018 | WF-707 |
| M7-WF-05 | macOS 打包 | .app/DMG 构建、Gatekeeper 策略处理、安装验证 | TECH-018 | WF-708 |
| M7-WF-06 | Linux 打包 | 发布格式按 TECH-018 冻结、安装验证 | TECH-018 | WF-709 |
| M7-WF-07 | 签名与完整性 | 代码签名、Checksum、签名验证流程 | TECH-018 | WF-710 |
| M7-WF-08 | Release Manifest | 版本、平台、Checksum、Artifact Format、SQLite Schema、CLI Contract、Skill 兼容性清单 | TECH-018 | WF-711 |
| M7-WF-09 | Release 冒烟与跨平台验收 | 发布产物在干净环境安装后执行核心工作流冒烟；Migration/Artifact 兼容性验证 | TECH-018/019 | WF-712/713 |
| M7-WF-10 | 发布文档 | 用户文档、安装指南、CLI 参考、Skill 使用说明、已知限制清单、Release Notes | TECH-018 | WF-714 |

### 11.3 执行顺序

```mermaid
flowchart TD
    A[M7-WF-01 测试收口] --> B[M7-WF-02 性能稳定性]
    A --> C[M7-WF-03 安全验证]
    B --> D[M7-WF-04/05/06 三平台打包]
    C --> D
    D --> E[M7-WF-07 签名完整性]
    E --> F[M7-WF-08 Release Manifest]
    F --> G[M7-WF-09 冒烟与跨平台验收]
    G --> H[M7-WF-10 发布文档]
    H --> I[V1 Release]
```

三平台打包（WF-04/05/06）可并行；发布自动化在 M5 已提前建设的基础上扩展。

### 11.4 Exit Criteria（M7 Accepted / V1 Release）

- [ ] JRX-TECH-020 §21 最终验收清单全项通过。
- [ ] 质量指标（Parser Success Rate、Semantic Recovery Rate、Syntax Validity、Pipeline Completion Rate、Crash Rate 等）基于真实语料测量并达标。
- [ ] 三平台安装包在干净环境完成安装→核心工作流→卸载验证。
- [ ] SQLite Migration 与 Artifact 兼容性验证通过。
- [ ] 签名、Checksum、Release Manifest 完整。
- [ ] 已知问题与已知限制全部登记并随 Release Notes 发布。
- [ ] V1 范围冻结项无未登记蔓延。

---

## 12. 跨阶段质量门禁

### 12.1 分层门禁（继承 JRX-TECH-020 §14，落到阶段）

| 阶段 | 最低门禁 |
|---|---|
| M0 | Build、Format、Lint、Unit、Dependency、Architecture、Platform、CI |
| M1 | Golden、Fuzz、安全拒绝测试 |
| M2 | Semantic Test（指令级全覆盖清单核对） |
| M3 | Property、Golden、收敛与资源限制测试 |
| M4 | Golden、Syntax Validation（编译器辅助）、质量八维度测量 |
| M5 | Integration、Failure Injection、一致性测试 |
| M6 | UI Smoke、CLI Contract、Skill Workflow、跨入口一致性 |
| M7 | Platform、Packaging、Security、Performance、Release Smoke |

### 12.2 持续追踪指标

自 M1 起每阶段报告记录：Parser Success Rate、Instruction Coverage、Semantic Recovery Rate、Source Syntax Validity、Pipeline Completion Rate（M5 起）、Crash Rate、Resource Failure Rate、Artifact Integrity Rate（M5 起）、Cross-platform Pass Rate。目标值在对应阶段测试规范中依据语料规模确定，禁止以缺样本统计宣称达标。

### 12.3 正确性验证组合

反编译结果验证必须组合：源码语法验证 + 字节码语义验证 + 控制流结构验证 + 数据流一致性验证 + 编译器辅助验证 + 已知语义差异报告。javac 等编译器仅为测试工具，不进入运行时依赖。

---

## 13. 风险与范围治理

### 13.1 核心风险登记（继承 TECH-020 §15，关联阶段）

| 风险 | 描述 | 主责阶段 | 应对 |
|---|---|---|---|
| R-001 | JVM 语义理解不足 | M2 | 逐指令语义测试 + 多版本 JDK 语料 |
| R-002 | IR 设计不适用 | M3 | IR 提升后立即真实样本验证再推进 |
| R-003 | 控制流恢复困难 | M4 | 分级恢复 + 结构化降级 |
| R-004 | 类型推断不准确 | M3/M4 | 置信度 + 不确定性显式表达 |
| R-005 | 超大输入资源耗尽 | M1/M3/M5 | 全链路 Resource Governance |
| R-006 | 跨平台差异 | M0/M6/M7 | 原生平台 CI + 发布冒烟 |
| R-007 | SQLite 数据损坏 | M5/M7 | Migration、Backup、Integrity Check |
| R-008 | Artifact 管理不当 | M5 | Commit Coordinator + 完整性验证 |
| R-009 | 规范过度扩展 | 全程 | V1 范围冻结 + 变更评审 |
| R-010 | 测试语料不足 | M1 起全程 | 分层 Java Corpus 持续建设 |

### 13.2 变更治理

- Bug Fix：缺陷流程，回流对应阶段修复。
- Implementation Adjustment：实现层调整，记录工程决策。
- Architecture Change：ADR 评审，优先修订现有规范而非新增系列。
- Scope Change：产品范围评审，判定 V1/V1.x 归属。
- 每项重大实现决策记录：背景、备选、理由、影响范围、关联规范、调整条件。

---

## 14. 进度追踪与立即执行清单

### 14.1 阶段报告模板

每里程碑验收后归档：已完成/未完成工作包、测试结果、质量指标、重大问题、风险状态、变更记录、下一阶段准入结论。

### 14.2 当前状态与下一步

M0 已完成本地实施与验证（WF-001～009，见 docs/engineering/m0-acceptance-report.md）；
剩余条件：远端 CI（含 Windows/Linux 原生 Runner）运行成功。

M1 已完成本地实施与验证（M1-A～I，10 个提交，见 docs/engineering/m1-acceptance-report.md）：
classfile 子系统（BinaryReader/版本策略/常量池 17 Tag/结构/描述符/26 类已知属性/全 opcode 解码/四层校验）、
119 样本 Corpus、46 份 Golden、javap 差分 22/22 一致、确定性变异测试、4 target Fuzz（120s/target 无崩溃）、
性能基线归档；全量本地门禁通过。版本支持范围冻结为 major 45–69（识别至 70，见 class-version-support.md）。
剩余条件：远端 CI 证据（KI-001）；多 JDK 真实语料扩充（M1-KI-002）。

M2 已完成本地实施与验证（M2-A～L，12 个提交，见 docs/engineering/m2-acceptance-report.md）：
engine 内 semantic 子系统（验证类型系统 + 最小 JDK 核心层次索引/操作数栈 dup 全形式/局部变量双槽四覆盖/Frame 与 Method Context/202 指令语义注册/栈效果解析/描述符驱动求值与对象生命周期/StackMapTable 七帧型重建与对照/V0–V9 验证流水线与最小 worklist 传播/三模式 Facade）、
27 样本 M2 Corpus（DS-001～012）、9 份语义 Golden、JDK 8 -Xverify:all 差分 26 样本 0 未解释分歧、不变量 A–E 属性测试与变异扫描、6 新 Fuzz target（120s/target 无崩溃）、
性能基线（PERF-001～010）与 M3 Contract（十项）归档；全量本地门禁通过，M1 全部测试不回归。未新增依赖。
剩余条件：远端 CI 证据（KI-001）；完整 JDK 元数据索引与多 JDK 真实语料（索引外类型 → Unknown/Incomplete，不阻塞）。

M3 已完成本地实施与验证（M3-A～L，12 个提交，见 docs/engineering/m3-acceptance-report.md）：
engine 内 analysis 子系统（CFG/Basic Block 模型与不变量、Leader 发现 + first-match 异常边、CHKB bitvector 支配/后支配/支配前沿、自然循环+嵌套森林+Irreducible 标记、arena+u32 Method IR + M2 栈效果提升 + SourceMapping、pruned Φ SSA + 单定义校验、Def-Use 双向链、通用 worklist 数据流框架（常量/到达定义/活跃变量）、复用 M2 类型格的置信度传播、9 阶段 Orchestration + MethodAnalyzer Facade）、
27 样本 M3 Corpus（合成 + javac 8 fixture，期望状态规范推导）、10 份结构 Golden、仓库内 oracle I/II/III 差分全 PASS（决策 10：不引入外部工具）、属性测试（CFG≡字节码可达/支配树合法/单定义/预算与取消永不 Complete/双跑一致）、12 新 Fuzz target（120s/target，累计 38,314,144 次零崩溃；1 个引擎缺陷 M3-DEF-001 已修复并入 regression）、
性能基线（PERF S1～S7，全流水线 11 类批处理含 ~5k 指令压力样本中位 1.89 ms）与 M4 Contract（九节 + 10 项测试）归档；全量本地门禁通过，M1/M2 全部测试不回归。未新增依赖。
剩余条件：远端 CI 证据（KI-001）；外部工具对照（ASM/CFR 类）登记为后续增强，不入依赖树。

M4 已完成本地实施与验证（M4-A～M4-L，见 docs/engineering/m4-acceptance-report.md）：
engine 内同步恢复管线（语义模型/表达式恢复/语句恢复/结构化控制流/异常结构/变量与作用域
/AST 构建/源码生成/保真度与质量评估/编排），686 项 lib 单测 + golden 与 corpus 基线、
M5 Contract 归档；全量本地门禁通过，M1/M2/M3 不回归。剩余条件：表达式文本化与
try/catch/finally 子句源码保真度（已登记 Known Limitations，由 M5 诚实透传 Partial）。

M5 已完成本地实施与验证（WF-101～112，12 个提交，见 docs/engineering/m5-acceptance-report.md）：
统一 Composition Root（ApplicationBootstrap）+ 八大 Application Services + Input 管理 +
串联 M1–M4 的 Pipeline + Task Runtime（执行/取消/重试/启动恢复）+ Result/Artifact/Diagnostics
与 CLI/Desktop/Agent Skill 三入口；SQLite schema 升至 v6；1085 passed / 0 failed；
CE-001..004 给出跨入口业务等价与不越层证据。剩余条件：远端 CI 证据（KI-001）；
诊断落库链路在真实运行上闭合（由 M6-WF-07 DEF-M6-001 修复）。

M6 已完成本地实施与验证（M6-WF-01～07，7 个提交，见 docs/engineering/m6-acceptance-report.md）：
Desktop 十项 MVP（项目创建/打开、JAR/Class/目录导入、Class Explorer、outline、源码阅读
高亮/行号/搜索/标记/多标签、任务状态与取消、诊断与质量报告 UI、导出与 Artifact 管理）、
CLI 契约 v1 冻结（31 叶命令树 / 13 档退出码 / envelope 与 JSONL Schema 版本化归档）、
Agent Skill 七类工作流文档可执行化、三平台 UI 规则（快捷键/字体回退/路径/文件对话框 rfd
决策）登记、三形态一致性 CE-001…006（新增 CE-005 流 vs Services 记录、CE-006 文档驱动路径
与直接执行/Services 路径三方收敛）；1157 passed / 0 failed，全量本地门禁通过，未新增依赖。
本包同时修复 M5 遗留 DEF-M6-001（引擎诊断未落库）与 DEF-M6-002（`task_completed.success`
与退出码不自洽）并回写 TECH-014 / cli-contract-v1.md 修订说明。
剩余条件：远端 CI 证据（KI-001）；三平台像素级人工回归与真实 LLM Agent 宿主抽检（属 M7）。

立即执行顺序：

1. **关闭 KI-001**：配置 GitHub 远端并推送，触发 CI（含 fuzz-smoke Job 覆盖 22 target），设置 Branch Protection Required Checks；补齐远端与三平台证据后 M0…M6 转正式 Accepted。
2. **启动 M7（准入已给出）**：按 §11 十个工作包推进全量测试收口、性能与稳定性、安全验证、三平台打包签名与正式发布；消费 M6 冻结契约（docs/engineering/contracts/）作为发布入参。
3. **并行 Corpus 扩充**：多 JDK（11/17/21/25）真实编译产物与主流框架 JAR 样本，替换/补充合成样本证据级别；扩充 JDK 核心元数据索引（缓解 M2-KI-001/M3-KI-005），并为 M6 登记的 `CompletedWithWarnings` 端到端样本提供输入。
4. **M7 发布前**：执行 `docs/engineering/m6-crossplatform-checklist.md` 第 6 节手测清单（三平台像素级 DPI/字体/对话框/剪贴板回归），并完成真实 LLM Agent 宿主抽检。

### 14.3 里程碑准入检查单（通用）

- [ ] 上一里程碑全部工作包 Accepted。
- [ ] 阶段自动化测试与质量门禁通过。
- [ ] 核心链路可运行演示。
- [ ] 已知问题登记完毕。
- [ ] 关键架构约束未被破坏（依赖方向、层次边界）。
- [ ] 交付物与阶段报告归档可追溯。

---

## 15. 结论

本计划以 JRX-TECH-020 八阶段路线为骨架，将 M0～M5 已有规范与实施方案编排为统一执行序列，并首次定义 M6（7 个工作包）与 M7（10 个工作包）的实施边界。全计划共约 60 个实施单元，关键路径为 M0 → M1 → M2 → M3 → M4 → M5，M4 为最重要技术里程碑，M7 为 V1 发布门禁。

执行本计划时，技术细节一律以对应里程碑规范为准；本计划仅负责顺序、衔接、门禁与治理。任何与本计划冲突的规范细节，以冻结的架构规范为准，并按 §13.2 变更流程处理。