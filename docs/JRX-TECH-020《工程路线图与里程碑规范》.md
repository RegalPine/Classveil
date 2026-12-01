# JRX-TECH-020《工程路线图与里程碑规范》

- **规范编号**：JRX-TECH-020
- **规范名称**：Engineering Roadmap & Milestones Specification
- **所属系列**：JRX-TECH
- **版本**：1.0
- **状态**：设计基线
- **适用产品**：Classveil
- **产品定位**：Java Reverse Engineering & Decompilation Workbench
- **技术栈**：Rust、gpui、clap（~~SQLite~~：持久化实现已于 2026-12-01 删除，见顶注）
- **架构基础**：JRX-ARCH、JRX-CORE、JRX-TECH

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：本路线图关于“SQLite Persistence / Artifact Storage /
> 启动恢复 / 日志轮转”的里程碑条目与验收项（含 WF-507、R-007、各阶段清单中的“SQLite 持久化
> 完成/正常”）已完成又于 2026-12-01 整体撤销：状态层现为会话级内存仓库，不写磁盘。已达成里程
> 碑的历史事实保留，但上述条目不得作为当前或未来验收依据；如需重新启用，走 JRX-TECH-010
> ADR-012 的“重新启用路径”。

---

## 1. 规范目标

### 1.1 建设背景

Classveil 已完成产品架构、核心引擎架构和技术架构设计。

目前已经形成三层设计体系：

1. JRX-ARCH：产品架构。
2. JRX-CORE：核心反编译引擎架构。
3. JRX-TECH：技术架构与工程实现。

架构设计完成并不意味着产品已经具备可交付能力。

工程实施仍然需要解决：

- Rust Workspace 落地。
- Crate 边界实现。
- Java Class 文件解析。
- JVM 字节码与语义模型。
- IR 构建和分析。
- Java 语义恢复。
- 源码生成。
- 反编译质量评估。
- Application Services。
- Task Runtime 和 Pipeline Runtime。
- SQLite 和 Artifact Storage。
- Desktop、CLI 和 Skill 集成。
- 自动化测试。
- 多平台打包与发布。

本规范用于将架构设计转化为工程实施路线图。

### 1.2 建设目标

1. 定义工程实施阶段。
2. 明确各阶段建设目标。
3. 建立工作包划分。
4. 明确任务依赖关系。
5. 建立阶段交付物。
6. 建立里程碑验收标准。
7. 定义工程优先级。
8. 建立质量门禁。
9. 建立风险管理机制。
10. 建立版本发布路线。
11. 控制范围和需求变更。
12. 明确 V1 完成标准。

### 1.3 非目标

本规范不定义：

- 具体 Java 反编译算法实现细节。
- 具体 Rust 函数实现。
- 具体 UI 页面设计。
- 完整项目排期和人员分工。
- 未经验证的性能承诺。
- 云端产品路线。
- 分布式任务系统建设。
- MCP Server 建设。

上述事项应在具体工程实施和对应架构规范范围内处理。

---

## 2. 工程建设原则

### 2.1 架构先行，纵向验证

工程实施应遵循：

- 先建立稳定的工程基础。
- 再建立核心模型。
- 再完成核心分析链路。
- 再建立应用服务。
- 再接入产品界面。
- 最后完成发布和交付。

但不能只进行长期横向基础设施建设。

每个关键阶段都应尽早形成可运行、可测试的端到端结果。

### 2.2 核心引擎优先

Classveil 的核心竞争力是自主 Java 反编译引擎。

因此工程资源应优先投入：

- Class 文件解析。
- JVM 语义理解。
- 控制流分析。
- 数据流分析。
- 类型推断。
- Java 语义恢复。
- AST 构建。
- Java 源码生成。
- 反编译质量评估。

Desktop 和 CLI 是核心能力的使用入口，不应先于核心引擎完成度进行过度建设。

### 2.3 端到端交付

每个主要能力应形成完整链路：

```text
输入
  ↓
解析
  ↓
分析
  ↓
语义恢复
  ↓
源码生成
  ↓
质量评估
  ↓
结果持久化
  ↓
结果展示或导出
```

不能将“某个算法单元测试通过”视为完整产品能力已经完成。

### 2.4 可验证原则

每个工作包必须定义：

- 输入条件。
- 输出结果。
- 质量要求。
- 测试方式。
- 验收标准。
- 已知限制。

### 2.5 范围控制

V1 不应因为实现过程中发现新的技术方向而无限扩展规范和功能范围。

新需求必须经过：

1. 需求记录。
2. 影响分析。
3. 优先级评估。
4. 版本归属判断。
5. 变更批准。

---

## 3. 工程实施总体阶段

### 3.1 阶段划分

Classveil V1 工程实施划分为八个阶段。

| 阶段 | 名称 | 核心目标 |
|---|---|---|
| Phase 0 | Engineering Foundation | 工程基础设施 |
| Phase 1 | Java Class Foundation | Class 文件与字节码 |
| Phase 2 | JVM Semantic Foundation | JVM 语义模型 |
| Phase 3 | Analysis & IR | 中间表示与静态分析 |
| Phase 4 | Java Source Recovery | Java 语义恢复与源码生成 |
| Phase 5 | Application Integration | 应用服务与任务运行时 |
| Phase 6 | Product Experience | Desktop、CLI、Skill |
| Phase 7 | Release & Stabilization | 测试、跨平台和正式发布 |

### 3.2 总体路线图

```mermaid
flowchart TD
    P0["Phase 0<br/>Engineering Foundation"]
    P1["Phase 1<br/>Class Foundation"]
    P2["Phase 2<br/>JVM Semantic Foundation"]
    P3["Phase 3<br/>Analysis & IR"]
    P4["Phase 4<br/>Java Source Recovery"]
    P5["Phase 5<br/>Application Integration"]
    P6["Phase 6<br/>Product Experience"]
    P7["Phase 7<br/>Release & Stabilization"]

    P0 --> P1
    P1 --> P2
    P2 --> P3
    P3 --> P4
    P4 --> P5
    P5 --> P6
    P6 --> P7
```

### 3.3 并行建设

部分工作可以并行：

- 测试基础设施可以与 Engine 开发并行。
- CLI 基础框架可以与 Engine 后期开发并行。
- Desktop 基础界面可以与 Application Services 开发并行。
- 发布自动化可以提前建设。
- Skill 文档可以在 CLI 契约稳定后并行编写。

但并行不能改变模块依赖关系。

---

## 4. Phase 0：Engineering Foundation

### 4.1 阶段目标

建立 Classveil 工程基础，使后续开发具有统一的代码结构、依赖管理、构建和测试机制。

### 4.2 工作包

| 工作包 | 建设内容 | 主要依据 |
|---|---|---|
| WF-001 | Rust Workspace 初始化 | TECH-002 |
| WF-002 | Crate 边界建立 | TECH-003 |
| WF-003 | Rust Toolchain 固定 | TECH-002 |
| WF-004 | Cargo 依赖治理 | TECH-003 |
| WF-005 | 错误体系建立 | TECH-004 |
| WF-006 | Logging 基础建设 | TECH-016 |
| WF-007 | CI 基础流水线 | TECH-017 |
| WF-008 | Platform 基础抽象 | TECH-019 |
| WF-009 | 版本和构建元数据 | TECH-018 |

### 4.3 主要交付物

```text
classveil/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── crates/
├── apps/
├── tests/
├── fixtures/
├── docs/
└── .github/
```

以上为建议组织示意，实际目录应与已经冻结的 JRX-TECH-002、003 保持一致。

### 4.4 验收标准

- [ ] Workspace 能够成功构建。
- [ ] Crate 依赖方向符合规范。
- [ ] Toolchain 固定。
- [ ] Cargo.lock 纳入版本控制。
- [ ] 错误体系可用。
- [ ] 日志体系可用。
- [ ] CI 能执行基础测试。
- [ ] Windows、macOS、Linux 至少完成基础构建验证。

### 4.5 里程碑

**M0：工程基础就绪**

完成后进入核心引擎实现。

---

## 5. Phase 1：Java Class Foundation

### 5.1 阶段目标

建立 Java Class 文件解析与字节码基础模型。

### 5.2 工作包

| 工作包 | 建设内容 | 对应规范 |
|---|---|---|
| WF-101 | Class 文件结构解析 | CORE-002 |
| WF-102 | Constant Pool 解析 | CORE-002 |
| WF-103 | Field/Method 解析 | CORE-002 |
| WF-104 | Attribute 解析 | CORE-002 |
| WF-105 | Descriptor 解析 | CORE-002 |
| WF-106 | Bytecode Instruction Model | CORE-003 |
| WF-107 | Instruction Decoder | CORE-003 |
| WF-108 | Exception Table 解析 | CORE-003 |
| WF-109 | Class Validation | CORE-002 |
| WF-110 | Class Corpus 建设 | TECH-017 |

### 5.3 输入范围

V1 应覆盖主流 Java Class 文件结构，并明确支持的 Class File 版本范围。

不能只验证简单 HelloWorld。

至少覆盖：

- 类和接口。
- 字段。
- 方法。
- 构造方法。
- 静态初始化方法。
- 常量池。
- 注解。
- 泛型签名。
- 异常表。
- 内部类。
- Lambda 相关结构。
- Switch 相关结构。
- 调试信息。
- Module 信息。

### 5.4 交付物

- Class File Parser。
- Constant Pool Model。
- Class Structure Model。
- Bytecode Instruction Model。
- Instruction Decoder。
- Class Validation Report。
- Class Corpus。

### 5.5 验收标准

- [ ] 支持声明范围内的 Class 版本。
- [ ] 常见 Class 结构解析正确。
- [ ] 指令解码正确。
- [ ] 非法 Class 文件能够安全拒绝。
- [ ] 不可信输入不会导致无限内存分配。
- [ ] 不可信输入不会触发目标程序执行。
- [ ] Parser Golden Tests 通过。
- [ ] Fuzz 基础测试通过。

### 5.6 里程碑

**M1：Class 文件解析能力完成**

此时 Classveil 应能够稳定读取和展示 Class 结构，但不要求已经能够恢复完整 Java 源码。

---

## 6. Phase 2：JVM Semantic Foundation

### 6.1 阶段目标

建立字节码到 JVM 语义模型的转换能力。

### 6.2 工作包

| 工作包 | 建设内容 | 对应规范 |
|---|---|---|
| WF-201 | JVM Type Model | CORE-004 |
| WF-202 | JVM Operand Stack | CORE-004 |
| WF-203 | Local Variable Model | CORE-004 |
| WF-204 | JVM Frame Model | CORE-004 |
| WF-205 | Instruction Semantics | CORE-004 |
| WF-206 | Stack Effect Analysis | CORE-004 |
| WF-207 | Basic Block Construction | CORE-006 |
| WF-208 | Control Flow Graph | CORE-006 |
| WF-209 | Exception Control Flow | CORE-006 |
| WF-210 | Frame Validation | CORE-004 |

### 6.3 关键能力

需要正确处理：

- Operand Stack。
- Local Variables。
- JVM Type。
- Frame。
- Stack Map Table。
- Branch。
- Exception Handler。
- Method Invocation。
- Object Construction。
- Return Semantics。

### 6.4 验收标准

- [ ] JVM 指令语义模型建立。
- [ ] 指令执行栈效果正确。
- [ ] Frame 状态能够验证。
- [ ] 控制流图构建正确。
- [ ] 异常控制流得到表达。
- [ ] 非法字节码能够诊断。
- [ ] JVM 语义测试集通过。

### 6.5 里程碑

**M2：JVM 语义分析基础完成**

此时系统应能够理解方法内部的基本执行结构，但还不能将其完整恢复成 Java 源码。

---

## 7. Phase 3：Analysis & IR

### 7.1 阶段目标

建立统一中间表示和静态分析能力，为 Java 语义恢复提供可靠基础。

### 7.2 工作包

| 工作包 | 建设内容 | 对应规范 |
|---|---|---|
| WF-301 | IR Model | CORE-005 |
| WF-302 | IR Builder | CORE-005 |
| WF-303 | SSA Representation | CORE-005 |
| WF-304 | Control Flow Analysis | CORE-006 |
| WF-305 | Data Flow Analysis | CORE-007 |
| WF-306 | Def-Use Chain | CORE-007 |
| WF-307 | Type Inference | CORE-008 |
| WF-308 | Merge and Phi Handling | CORE-005 |
| WF-309 | Analysis Diagnostics | CORE-012 |
| WF-310 | Incremental Analysis | CORE-012 |

### 7.3 IR 建设要求

IR 应能够表达：

- Constant。
- Variable。
- Operation。
- Branch。
- Jump。
- Phi。
- Method Call。
- Field Access。
- Array Access。
- Object Creation。
- Exception Flow。
- Return。

### 7.4 分析顺序

```mermaid
flowchart TD
    A["Bytecode"] --> B["Instruction Model"]
    B --> C["Control Flow Graph"]
    C --> D["IR Construction"]
    D --> E["Data Flow Analysis"]
    E --> F["Type Inference"]
    F --> G["Semantic Analysis"]
```

### 7.5 验收标准

- [ ] IR 能完整表达目标指令语义。
- [ ] CFG 与 IR 关系明确。
- [ ] SSA 转换正确。
- [ ] Def-Use 链正确。
- [ ] 数据流分析可收敛。
- [ ] 类型推断具备置信度和不确定性表达。
- [ ] 分析错误能够定位到原始指令。
- [ ] 大型方法分析具备资源限制。

### 7.6 里程碑

**M3：静态分析与 IR 能力完成**

系统具备从字节码构建结构化分析模型的能力。

---

## 8. Phase 4：Java Source Recovery

### 8.1 阶段目标

将 JVM 语义和 IR 转换为 Java 高层语言结构，生成可阅读、可验证的 Java 源码。

这是 Classveil 的核心产品里程碑。

### 8.2 工作包

| 工作包 | 建设内容 | 对应规范 |
|---|---|---|
| WF-401 | Java Semantic Model | CORE-009 |
| WF-402 | Variable Recovery | CORE-009 |
| WF-403 | Expression Recovery | CORE-009 |
| WF-404 | Statement Recovery | CORE-009 |
| WF-405 | Loop Recovery | CORE-009 |
| WF-406 | Conditional Recovery | CORE-009 |
| WF-407 | Switch Recovery | CORE-009 |
| WF-408 | Exception Structure Recovery | CORE-009 |
| WF-409 | Java AST | CORE-010 |
| WF-410 | Source Code Generator | CORE-011 |
| WF-411 | Formatting and Import Resolution | CORE-011 |
| WF-412 | Quality Assessment | CORE-012 |

### 8.3 语义恢复能力

应按优先级逐步完成：

**P0：基础语言结构**

- 局部变量。
- 常量。
- 表达式。
- 赋值。
- 方法调用。
- Return。
- If/Else。
- 基本循环。
- Field Access。
- Object Creation。

**P1：复杂控制结构**

- For。
- While。
- Do-While。
- Switch。
- Try/Catch。
- Finally。
- Break。
- Continue。
- 多层嵌套控制流。

**P2：复杂语言特性**

- Lambda。
- Method Reference。
- 泛型信息恢复。
- Enum。
- Record。
- Annotation。
- Inner Class。
- Synthetic Member 识别。

### 8.4 源码生成要求

生成的 Java 源码应具备：

- 语法结构完整。
- 缩进和格式稳定。
- 变量命名合理。
- Import 管理。
- 注释和调试信息的适当利用。
- 不确定语义的明确标识。
- 反编译诊断信息。

### 8.5 质量评估

不能只使用“是否生成源码”衡量反编译质量。

建议建立以下质量维度：

| 维度 | 说明 |
|---|---|
| Syntax Validity | 语法有效性 |
| Structural Fidelity | 结构还原度 |
| Semantic Fidelity | 语义保真度 |
| Control Flow Fidelity | 控制流保真度 |
| Type Recovery | 类型恢复质量 |
| Readability | 可读性 |
| Completeness | 完整性 |
| Uncertainty | 不确定性表达 |

### 8.6 验收标准

- [ ] 能够完成基础 Java 结构恢复。
- [ ] 能够生成 Java AST。
- [ ] 源码生成结果格式稳定。
- [ ] 基础控制流恢复正确。
- [ ] 复杂结构具有明确的降级策略。
- [ ] 不确定语义能够报告。
- [ ] Golden Test 通过。
- [ ] 反编译质量报告生成成功。

### 8.7 里程碑

**M4：自主 Java 反编译引擎 MVP 完成**

这是 V1 最重要的技术里程碑。

MVP 不代表覆盖全部 Java 语言特性，而是意味着已经具备完整可运行的基础反编译链路。

---

## 9. Phase 5：Application Integration

### 9.1 阶段目标

将 Core Engine 转化为稳定的产品应用能力。

### 9.2 工作包

| 工作包 | 建设内容 | 对应规范 |
|---|---|---|
| WF-501 | Application Services | TECH-006 |
| WF-502 | Task Runtime | TECH-007 |
| WF-503 | Pipeline Runtime | TECH-008 |
| WF-504 | Resource Runtime | TECH-009 |
| WF-505 | Cancellation | TECH-009 |
| WF-506 | Cache | TECH-010 |
| WF-507 | SQLite Persistence | TECH-011 |
| WF-508 | Artifact Storage | TECH-012 |
| WF-509 | Analysis Report | CORE-012 |
| WF-510 | Diagnostics Integration | TECH-016 |

### 9.3 应用服务

建议形成以下主要应用服务：

- ProjectApplicationService。
- InputApplicationService。
- AnalysisApplicationService。
- DecompilationApplicationService。
- ArtifactApplicationService。
- ReportApplicationService。
- ConfigurationApplicationService。

具体服务边界应依据实际 Use Case 确定，不应为了服务数量而过度拆分。

### 9.4 Pipeline

标准分析 Pipeline：

```mermaid
flowchart TD
    A["Input Validation"]
    B["Archive Processing"]
    C["Class Parsing"]
    D["Bytecode Decoding"]
    E["JVM Semantic Analysis"]
    F["IR Construction"]
    G["Control/Data Flow Analysis"]
    H["Type Inference"]
    I["Java Semantic Recovery"]
    J["AST Construction"]
    K["Source Generation"]
    L["Quality Assessment"]
    M["Artifact Commit"]

    A --> B
    B --> C
    C --> D
    D --> E
    E --> F
    F --> G
    G --> H
    H --> I
    I --> J
    J --> K
    K --> L
    L --> M
```

### 9.5 验收标准

- [ ] Application Services 可独立调用。
- [ ] Pipeline 能完整运行。
- [ ] 任务生命周期完整。
- [ ] 取消机制生效。
- [ ] 资源限制生效。
- [ ] 失败阶段可诊断。
- [ ] 部分成功能够表达。
- [ ] SQLite 持久化正常。
- [ ] Artifact Commit 一致性通过。
- [ ] 缓存失效和重建正常。

### 9.6 里程碑

**M5：应用服务与完整分析流水线完成**

此时可以通过内部测试入口运行完整分析任务。

---

## 10. Phase 6：Product Experience

### 10.1 阶段目标

将应用服务能力集成到 Desktop、CLI 和 Agent Skill。

### 10.2 工作包

| 工作包 | 建设内容 | 对应规范 |
|---|---|---|
| WF-601 | Desktop Application | TECH-013 |
| WF-602 | Project Workspace | ARCH-002 |
| WF-603 | Input Management UI | ARCH-002 |
| WF-604 | Class Explorer | ARCH-002 |
| WF-605 | Decompilation Viewer | ARCH-002 |
| WF-606 | Analysis Diagnostics UI | TECH-013 |
| WF-607 | CLI Commands | TECH-014 |
| WF-608 | JSON/JSONL Output | TECH-014 |
| WF-609 | Agent Skill | TECH-015 |
| WF-610 | Cross-platform UI Validation | TECH-019 |

### 10.3 Desktop MVP

Desktop 至少应提供：

1. 项目创建与打开。
2. JAR/Class 文件导入。
3. Class 列表。
4. 类结构浏览。
5. 方法和字段浏览。
6. 反编译源码查看。
7. 分析任务状态。
8. 诊断信息展示。
9. 反编译结果导出。
10. 项目和 Artifact 管理。

### 10.4 CLI MVP

建议支持：

```bash
classveil version

classveil --help

classveil inspect path/to/example.class

classveil decompile path/to/example.jar

classveil analyze path/to/example.jar

classveil report --project PROJECT_ID

classveil export --artifact ARTIFACT_ID --output ./output
```

以上为命令能力示意，最终参数、命令层级和退出码必须遵循 JRX-TECH-014。

### 10.5 Agent Skill MVP

Skill 至少支持以下工作流：

- 环境检查。
- Class 文件分析。
- JAR 文件分析。
- 反编译任务执行。
- 分析结果查询。
- 诊断信息解释。
- Artifact 导出。

Skill 仅负责工作流指导，所有实际业务处理由 CLI 和 Core Engine 完成。

### 10.6 验收标准

- [ ] Desktop 能够完成基础项目工作流。
- [ ] Desktop 能够展示反编译源码。
- [ ] Desktop 能够查看分析诊断。
- [ ] CLI 能够独立完成核心工作流。
- [ ] JSON/JSONL 输出稳定。
- [ ] Skill 能正确调用 CLI。
- [ ] 三种使用形态共享 Application Services。
- [ ] 三种使用形态的结果语义一致。

### 10.7 里程碑

**M6：产品功能 MVP 完成**

此时 Classveil 已具备用户可实际使用的基础产品形态。

---

## 11. Phase 7：Release & Stabilization

### 11.1 阶段目标

完成质量稳定性、跨平台、安装、升级和正式发布验证。

### 11.2 工作包

| 工作包 | 建设内容 | 对应规范 |
|---|---|---|
| WF-701 | Unit/Integration Tests | TECH-017 |
| WF-702 | Java Corpus Tests | TECH-017 |
| WF-703 | Golden Tests | TECH-017 |
| WF-704 | Property/Fuzz Tests | TECH-017 |
| WF-705 | Performance Tests | TECH-017 |
| WF-706 | Security Validation | TECH-017 |
| WF-707 | Windows Packaging | TECH-018 |
| WF-708 | macOS Packaging | TECH-018 |
| WF-709 | Linux Packaging | TECH-018 |
| WF-710 | Code Signing | TECH-018 |
| WF-711 | Release Manifest | TECH-018 |
| WF-712 | Release Smoke Tests | TECH-018 |
| WF-713 | Cross-platform Acceptance | TECH-019 |
| WF-714 | Release Documentation | TECH-018 |

### 11.3 稳定性测试

必须重点验证：

- 大型 JAR。
- 大量 Class 文件。
- 超大方法。
- 深层嵌套控制流。
- 异常字节码。
- 损坏 Archive。
- 非法 Class。
- 磁盘空间不足。
- 内存不足。
- 任务取消。
- 数据库锁竞争。
- 长时间运行任务。

### 11.4 发布准备

发布前必须确认：

- 产品版本。
- CLI Contract。
- Skill 兼容性。
- Artifact Format。
- SQLite Schema。
- 支持平台。
- 安装包。
- 签名。
- Checksum。
- Release Manifest。
- 用户文档。

### 11.5 里程碑

**M7：Classveil V1 正式发布**

---

## 12. 里程碑体系

### 12.1 里程碑总表

| 里程碑 | 名称 | 交付结果 |
|---|---|---|
| M0 | Engineering Ready | 工程基础就绪 |
| M1 | Class Foundation | Class 解析完成 |
| M2 | JVM Semantic | JVM 语义分析完成 |
| M3 | IR & Analysis | IR 和静态分析完成 |
| M4 | Decompiler MVP | 自主反编译引擎 MVP |
| M5 | Application Ready | 应用服务和 Pipeline 完成 |
| M6 | Product MVP | Desktop/CLI/Skill 可用 |
| M7 | V1 Release | 正式发布 |

### 12.2 里程碑依赖

```mermaid
flowchart LR
    M0["M0"]
    M1["M1"]
    M2["M2"]
    M3["M3"]
    M4["M4"]
    M5["M5"]
    M6["M6"]
    M7["M7"]

    M0 --> M1 --> M2 --> M3 --> M4 --> M5 --> M6 --> M7
```

### 12.3 里程碑准入

每个里程碑必须同时满足：

- 工作包完成。
- 自动化测试通过。
- 核心功能可运行。
- 已知问题已登记。
- 关键架构约束未被破坏。
- 交付物可追溯。

不能以代码提交数量或开发时间作为里程碑完成依据。

---

## 13. 工程优先级体系

### 13.1 优先级定义

| 优先级 | 含义 | 处理策略 |
|---|---|---|
| P0 | V1 必须具备 | 必须完成 |
| P1 | 显著提升 V1 价值 | 评估后纳入 |
| P2 | 增强能力 | 可延后 |
| P3 | 远期能力 | 不进入 V1 |

### 13.2 P0 核心能力

- Class 文件解析。
- 主流 JVM 指令语义。
- CFG。
- IR。
- 基础数据流分析。
- 基础类型推断。
- 基础 Java 语义恢复。
- Java AST。
- Java 源码生成。
- 基础质量评估。
- 完整分析 Pipeline。
- SQLite 持久化。
- Artifact Storage。
- Desktop 基础工作流。
- CLI 核心命令。
- Agent Skill 基础工作流。
- Windows/macOS/Linux 核心能力。
- 基础安全防护。
- 发布和安装能力。

### 13.3 P1 能力

- 更复杂的控制流恢复。
- 更高质量的变量命名恢复。
- 更丰富的泛型信息恢复。
- 更完整的异常结构恢复。
- 更丰富的质量分析报告。
- 更好的大型 JAR 处理性能。
- 增量分析优化。
- 更丰富的 Desktop 浏览体验。

### 13.4 P2/P3 能力

后续版本再评估：

- 高级跨方法分析。
- 高级调用图分析。
- 高级依赖分析。
- 更丰富的逆向工程辅助功能。
- 高级源码质量对比。
- 更复杂的批量自动化能力。

不得将未完成的高级功能变成 V1 发布阻塞条件，除非它影响基础功能正确性或安全性。

---

## 14. 测试和质量门禁

### 14.1 质量体系

所有工作包均应遵循 JRX-TECH-017。

### 14.2 分层质量门禁

| 阶段 | 最低门禁 |
|---|---|
| Crate 建设 | Build、Unit Test |
| Parser | Golden、Fuzz |
| JVM Semantic | Semantic Test |
| IR | Property、Golden |
| Source Recovery | Golden、Syntax Validation |
| Application | Integration、Failure Test |
| Desktop | UI Smoke Test |
| CLI | Contract Test |
| Skill | Workflow Test |
| Release | Platform、Packaging、Security Test |

### 14.3 核心正确性门禁

反编译结果不能只通过文本快照验证。

应结合：

- 源码语法验证。
- 字节码语义验证。
- 控制流结构验证。
- 数据流一致性验证。
- 编译器辅助验证。
- 已知语义差异报告。

使用 Java 编译器验证生成源码时，编译器只能作为测试工具，不成为 Classveil 运行时依赖。

### 14.4 质量指标

建议持续追踪：

| 指标 | 说明 |
|---|---|
| Parser Success Rate | 合法样本解析成功率 |
| Instruction Coverage | 指令语义测试覆盖情况 |
| Semantic Recovery Rate | 语义恢复成功情况 |
| Source Syntax Validity | 生成源码语法有效率 |
| Pipeline Completion Rate | 分析 Pipeline 完成率 |
| Crash Rate | 非预期崩溃率 |
| Resource Failure Rate | 资源限制失败情况 |
| Artifact Integrity Rate | Artifact 完整性 |
| Cross-platform Pass Rate | 跨平台测试通过率 |

具体目标值应根据基准语料、样本规模和实际测试结果制定，不得通过缺少样本的统计结果宣称质量达标。

---

## 15. 工程风险管理

### 15.1 核心风险

| 风险编号 | 风险 | 影响 | 应对策略 |
|---|---|---|---|
| R-001 | JVM 语义理解不足 | 反编译错误 | 完善语义模型和测试语料 |
| R-002 | IR 设计不适用 | 后续分析返工 | 尽早通过真实样本验证 |
| R-003 | 控制流恢复困难 | 源码质量下降 | 分阶段恢复并保留结构化降级 |
| R-004 | 类型推断不准确 | 源码错误 | 引入置信度和不确定性 |
| R-005 | 超大输入资源耗尽 | 程序不稳定 | Resource Governance |
| R-006 | 跨平台差异 | 发布质量不一致 | 原生平台 CI |
| R-007 | SQLite 数据损坏 | 用户数据丢失 | Migration、Backup、Integrity Check |
| R-008 | Artifact 管理不当 | 产物丢失 | Commit Coordinator 和完整性验证 |
| R-009 | 规范过度扩展 | 工程延期 | 冻结 V1 范围 |
| R-010 | 测试语料不足 | 质量误判 | 建立分层 Java Corpus |

### 15.2 风险处理原则

- 优先处理影响核心正确性的风险。
- 优先处理数据丢失和安全风险。
- 不以增加规范数量代替工程验证。
- 不以引入复杂架构代替实际问题解决。
- 每项重大风险都应关联具体工作包。

---

## 16. V1 版本边界

### 16.1 V1 产品交付目标

Classveil V1 必须完成：

1. 自研 Java Class 文件解析。
2. JVM 字节码语义模型。
3. CFG 和 IR。
4. 基础静态分析。
5. 基础类型推断。
6. Java 语义恢复。
7. Java AST。
8. Java 源码生成。
9. 反编译质量评估。
10. 完整分析 Pipeline。
11. Desktop 工作台。
12. CLI。
13. Agent Skill。
14. SQLite 持久化。
15. Artifact 管理。
16. 日志与诊断。
17. 自动化测试。
18. Windows、macOS、Linux 发布能力。

### 16.2 V1 不包含

- 云端分析服务。
- Web SaaS。
- 后台 Daemon。
- 远程 Worker。
- 分布式执行。
- MCP Server。
- LLM 内嵌分析引擎。
- 自动执行目标 Java 程序。
- 依赖第三方 Decompiler Runtime。
- 自动在线激活。
- 云端自动更新。

### 16.3 V1 成功标准

V1 成功不等于覆盖所有 Java 语言特性。

V1 成功的判断标准是：

- 核心反编译链路完整。
- 结果质量可以测量。
- 失败原因可以诊断。
- 不可信输入可以安全处理。
- Desktop 和 CLI 可实际使用。
- Agent Skill 可以完成基本工作流。
- 用户数据可靠保存。
- 三大目标平台具备经过验证的发布版本。

---

## 17. 工程实施工作流

### 17.1 单个工作包生命周期

```mermaid
flowchart TD
    A["Work Package Definition"]
    B["Architecture Review"]
    C["Implementation"]
    D["Unit Tests"]
    E["Integration Tests"]
    F["Code Review"]
    G["Acceptance"]
    H["Merge"]

    A --> B --> C --> D --> E --> F --> G --> H
    E -->|Failed| C
    F -->|Changes Required| C
    G -->|Rejected| C
```

### 17.2 工作包要求

每个工作包必须具有：

| 字段 | 说明 |
|---|---|
| Work Package ID | 唯一编号 |
| Title | 工作包名称 |
| Objective | 建设目标 |
| Scope | 工作范围 |
| Dependencies | 前置依赖 |
| Deliverables | 交付物 |
| Tests | 测试要求 |
| Acceptance | 验收条件 |
| Risks | 风险 |
| Status | 状态 |

### 17.3 状态管理

统一状态：

- Planned。
- Ready。
- In Progress。
- Blocked。
- In Review。
- Accepted。
- Deferred。

只有满足验收条件的工作包才能进入 Accepted。

### 17.4 工程记录

重要实现决策应记录：

- 决策背景。
- 备选方案。
- 选择理由。
- 影响范围。
- 关联规范。
- 未来调整条件。

避免工程实现过程中出现架构决策无法追溯的问题。

---

## 18. 工程进度管理

### 18.1 进度维度

工程进度不能仅按完成文件数量计算。

应分别跟踪：

- 架构落地率。
- 功能实现率。
- 测试完成率。
- 语义正确性。
- 产品集成度。
- 跨平台验证度。
- 发布准备度。

### 18.2 进度状态

| 状态 | 定义 |
|---|---|
| Not Started | 未开始 |
| In Progress | 正在实施 |
| Implemented | 已完成代码实现 |
| Verified | 已通过测试验证 |
| Accepted | 已满足验收要求 |

必须区分 Implemented、Verified 和 Accepted。

### 18.3 进度报告

每个阶段完成后应形成：

1. 已完成工作包。
2. 未完成工作包。
3. 测试结果。
4. 质量指标。
5. 重大问题。
6. 风险状态。
7. 变更记录。
8. 下一阶段准入结论。

---

## 19. 架构变更与范围治理

### 19.1 架构变更

如果实现过程中发现架构存在问题，应优先确认：

- 是否属于原设计遗漏。
- 是否属于实现错误。
- 是否属于新需求。
- 是否属于平台差异。
- 是否属于性能优化。

不能把所有工程问题都转化为新增架构规范。

### 19.2 变更分类

| 类型 | 处理方式 |
|---|---|
| Bug Fix | 按缺陷流程处理 |
| Implementation Adjustment | 实现层调整 |
| Architecture Change | ADR 评审 |
| Scope Change | 产品范围评审 |
| Future Enhancement | 纳入后续版本 |

### 19.3 规范维护原则

JRX-ARCH、JRX-CORE、JRX-TECH 已形成 Classveil V1 架构基线。

后续优先采用：

- 修订现有规范。
- 更新现有 ADR。
- 更新工作包。
- 更新测试标准。

不应因每次工程实现出现新细节就新增一个规范系列。

---

## 20. 技术决策记录

| 决策编号 | 决策事项 | 结论 |
|---|---|---|
| JRX-TECH-020-ADR-001 | 工程实施阶段 | 八阶段 |
| JRX-TECH-020-ADR-002 | 工程优先级 | 核心 Engine 优先 |
| JRX-TECH-020-ADR-003 | 开发方式 | 架构先行、端到端验证 |
| JRX-TECH-020-ADR-004 | 核心里程碑 | M0-M7 |
| JRX-TECH-020-ADR-005 | 质量管理 | 测试与验收门禁 |
| JRX-TECH-020-ADR-006 | V1 范围 | 明确冻结 |
| JRX-TECH-020-ADR-007 | 工作包管理 | WF 编号 |
| JRX-TECH-020-ADR-008 | 进度状态 | Planned 至 Accepted |
| JRX-TECH-020-ADR-009 | 架构变更 | ADR 管理 |
| JRX-TECH-020-ADR-010 | 规范治理 | 不无限扩展规范系列 |

---

## 21. 最终验收标准

### 工程基础

- [ ] Workspace 建设完成。
- [ ] Crate 依赖治理通过。
- [ ] CI 基础流水线可用。
- [ ] 平台适配基础设施完成。

### Core Engine

- [ ] Class Parser 完成。
- [ ] Bytecode Model 完成。
- [ ] JVM Semantic Model 完成。
- [ ] CFG 完成。
- [ ] IR 完成。
- [ ] Data Flow Analysis 完成。
- [ ] Type Inference 完成。
- [ ] Java Semantic Recovery 完成。
- [ ] Java AST 完成。
- [ ] Java Source Generator 完成。
- [ ] Quality Assessment 完成。

### Application

- [ ] Application Services 完成。
- [ ] Task Runtime 完成。
- [ ] Pipeline Runtime 完成。
- [ ] Resource Governance 完成。
- [ ] Cancellation 完成。
- [ ] SQLite Persistence 完成。
- [ ] Artifact Storage 完成。

### Product

- [ ] Desktop 核心工作流完成。
- [ ] CLI 核心命令完成。
- [ ] Agent Skill 完成。
- [ ] 三种形态使用统一 Application Services。

### Quality

- [ ] Java Corpus 测试通过。
- [ ] Golden Tests 通过。
- [ ] Fuzz 测试达到阶段门禁。
- [ ] 反编译质量指标可测量。
- [ ] 安全测试通过。
- [ ] 大型输入稳定性测试通过。

### Release

- [ ] Windows 发布验证通过。
- [ ] macOS 发布验证通过。
- [ ] Linux 发布验证通过。
- [ ] 安装和卸载验证通过。
- [ ] SQLite Migration 验证通过。
- [ ] Artifact 兼容性验证通过。
- [ ] 签名和完整性验证通过。
- [ ] Release Manifest 完整。

---

## 22. 本规范结论

Classveil V1 采用八阶段工程实施路线：

1. Engineering Foundation。
2. Java Class Foundation。
3. JVM Semantic Foundation。
4. Analysis & IR。
5. Java Source Recovery。
6. Application Integration。
7. Product Experience。
8. Release & Stabilization。

工程实施以自主 Java 反编译引擎为核心，以 Application Services 为统一业务入口，以 Desktop、CLI 和 Agent Skill 为三种产品使用形态。

所有阶段必须通过可运行交付物、自动化测试和明确验收标准确认完成。

V1 重点不是追求功能数量，而是建立一条完整、可信、可验证、可交付的 Java 反编译分析链路。

**Classveil 的工程建设必须保证：核心能力自主可控、架构边界清晰、分析结果可验证、产品形态完整、运行稳定、发布可交付。**

本规范完成后，JRX-TECH 技术架构与工程实现系列正式收官。