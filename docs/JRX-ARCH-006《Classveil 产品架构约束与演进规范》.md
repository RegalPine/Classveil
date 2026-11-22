# JRX-ARCH-006《Classveil 产品架构约束与演进规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-ARCH-006 |
| 规范名称 | Classveil 产品架构约束与演进规范 |
| 产品名称 | Classveil |
| 英文名称 | Java Reverse Engineering & Decompilation Workbench |
| 规范版本 | V1.0 |
| 规范状态 | 正式规范 |
| 所属系列 | JRX-ARCH |
| 上位规范 | JRX-ARCH-001 ～ JRX-ARCH-005 |
| 核心技术 | Rust |
| Desktop | egui / eframe |
| CLI | clap |
| 持久化 | SQLite + Filesystem |
| 编写日期 | 2026-11-22 |

---

# 1. 规范目的

本规范用于冻结 Classveil 的架构约束与长期演进原则，建立架构一致性治理机制，防止产品在后续研发过程中出现：

- 架构层次失控。
- 模块职责混乱。
- 核心引擎外部依赖化。
- UI 与业务逻辑耦合。
- 重复实现核心功能。
- 技术栈无序扩张。
- 产品能力无限延伸。
- 架构规范无限增殖。
- 兼容性破坏。
- 无法维护的技术债。

本规范是 JRX-ARCH 系列的最终约束文件。

后续所有 Classveil 架构、技术设计、模块设计及实现方案，必须符合本规范。

---

# 2. 架构治理目标

Classveil 架构治理围绕六个目标。

| 目标 | 说明 |
|---|---|
| Architecture Integrity | 保持整体架构完整性 |
| Core Autonomy | 保持核心引擎自主性 |
| Dependency Control | 控制模块依赖方向 |
| Capability Cohesion | 保持能力边界清晰 |
| Evolvability | 支持长期演进 |
| Specification Convergence | 控制规范数量并及时收敛 |

## 2.1 核心治理原则

Classveil 的架构演进必须遵循：

> 先明确能力边界，再定义模块职责；先稳定模型与契约，再实现具体技术；优先解决真实架构缺口，不为理论上的可能性无限扩展设计。

---

# 3. 架构约束等级

Classveil 架构约束分为四个等级。

| 等级 | 名称 | 定义 |
|---|---|---|
| C0 | 产品约束 | 产品定位、边界与核心原则 |
| C1 | 架构约束 | 层次结构、模块边界、依赖规则 |
| C2 | 技术约束 | 技术选型、实现模式、运行机制 |
| C3 | 质量约束 | 性能、安全、可测试性、可靠性 |

## 3.1 C0 产品约束

所有研发活动不得违反：

- Classveil 产品定位。
- Java 逆向分析工作台定位。
- 自研反编译引擎定位。
- Desktop + CLI + Skill 产品形态。
- 本地优先原则。
- 离线核心分析能力。
- 不执行不可信 Java 程序的安全原则。

## 3.2 C1 架构约束

所有模块必须遵循：

- 明确职责。
- 明确依赖方向。
- 明确输入输出。
- 明确接口契约。
- 明确生命周期。
- 明确错误处理。
- 明确资源管理。

## 3.3 C2 技术约束

技术实现必须：

- 遵循冻结的技术决策。
- 不引入无必要的技术栈。
- 不绕过架构抽象。
- 不引入重复框架。
- 不通过技术包装掩盖职责混乱。

## 3.4 C3 质量约束

实现必须满足相应的：

- 正确性。
- 可测试性。
- 可维护性。
- 性能要求。
- 安全要求。
- 资源控制要求。
- 可观测性。

---

# 4. 总体架构约束

## 4.1 六层逻辑架构

Classveil 冻结为六个逻辑层：

1. Presentation Layer
2. Application Layer
3. Domain Layer
4. Engine Layer
5. Infrastructure Layer
6. Platform Layer

```mermaid
flowchart TB
    P[Presentation Layer]
    A[Application Layer]
    D[Domain Layer]
    E[Engine Layer]
    I[Infrastructure Layer]
    PL[Platform Layer]

    P --> A
    A --> D
    A --> E
    A --> I
    A --> PL
    I --> PL
```

此图表达逻辑职责及允许的调用关系，并非所有模块之间可以任意互相引用。

## 4.2 Presentation Layer

负责：

- UI。
- CLI 命令。
- 用户输入。
- 展示状态。
- 输入校验。
- 交互流程。

禁止：

- 实现反编译算法。
- 直接访问核心 Engine 内部状态。
- 在 UI 线程执行重型任务。
- 直接编写数据库业务操作。
- 绕过 Application Services。

## 4.3 Application Layer

负责：

- 用例组织。
- 应用服务。
- 任务调度。
- 工作流协调。
- 生命周期管理。
- 跨模块协作。
- 数据访问协调。
- 结果交付。

禁止：

- 重复实现领域规则。
- 侵入核心 Engine 内部算法。
- 将 UI 状态当作业务状态。
- 将具体数据库实现作为业务契约。

## 4.4 Domain Layer

负责：

- 核心领域模型。
- 领域规则。
- 领域约束。
- 状态模型。
- 领域行为。
- 领域概念关系。

禁止：

- 依赖 Desktop。
- 依赖 CLI。
- 依赖 SQLite。
- 依赖具体文件系统实现。
- 依赖操作系统 API。
- 依赖第三方反编译器。
- 依赖具体 Engine 实现。

Domain Layer 必须保持技术无关性。

## 4.5 Engine Layer

负责：

- Class File 解析。
- Bytecode 语义建模。
- JVM 语义恢复。
- IR。
- CFG。
- DFG。
- 类型推断。
- Java 语义恢复。
- Java AST。
- 源码生成。
- 程序关系分析。

Engine 是 Classveil 的核心技术资产。

禁止：

- 依赖 UI。
- 依赖 CLI。
- 依赖 Agent。
- 依赖 SQLite。
- 依赖网络服务。
- 依赖外部反编译器。
- 将业务任务管理逻辑侵入核心语义计算。

## 4.6 Infrastructure Layer

负责：

- 数据库。
- 文件系统适配。
- 存储。
- 索引持久化。
- 外部集成。
- 日志。
- 缓存。
- 系统资源访问。

Infrastructure 必须实现应用层定义的接口，不得反向侵入 Domain 和 Engine。

## 4.7 Platform Layer

负责：

- 操作系统适配。
- 平台文件对话框。
- 系统目录。
- 窗口平台能力。
- 系统通知。
- 平台级资源管理。

平台差异必须通过抽象接口隔离。

---

# 5. 模块依赖约束

## 5.1 依赖方向

Classveil 模块依赖必须遵循：

```mermaid
flowchart TB
    UI[Presentation]
    APP[Application]
    DOMAIN[Domain]
    ENGINE[Engine]
    INFRA[Infrastructure]
    PLATFORM[Platform]

    UI --> APP
    APP --> DOMAIN
    APP --> ENGINE
    APP --> INFRA
    APP --> PLATFORM
    INFRA --> PLATFORM
```

## 5.2 禁止依赖方向

以下依赖禁止出现：

| 依赖关系 | 状态 |
|---|---|
| Domain → Presentation | 禁止 |
| Domain → Application | 禁止 |
| Domain → Infrastructure | 禁止 |
| Domain → Platform | 禁止 |
| Engine → Presentation | 禁止 |
| Engine → Application | 禁止 |
| Engine → Infrastructure | 禁止 |
| Engine → Platform | 禁止 |
| Infrastructure → Presentation | 禁止 |
| Infrastructure → Application | 禁止 |
| Platform → Application | 禁止 |
| Platform → Domain | 禁止 |
| Platform → Engine | 禁止 |

## 5.3 Application 与 Engine 的关系

Application 可以调用 Engine。

Engine 不允许依赖 Application。

Engine 的计算输入必须是明确的数据模型；计算输出必须是明确的结果模型。

```mermaid
flowchart LR
    A[Application Use Case]
    B[Engine Input]
    C[Engine Execution]
    D[Engine Output]
    E[Application Result Processing]

    A --> B --> C --> D --> E
```

## 5.4 Engine 与 Domain 的边界

Engine 与 Domain 是不同职责：

- Domain 表达产品领域概念与业务约束。
- Engine 表达逆向分析计算模型与语义算法。

二者不得因名称或概念相似而混合。

Engine 内部模型不要求全部成为 Domain Entity。

Domain 不得为了适配 Engine 内部数据结构而产生对 Engine 的反向依赖。

跨层模型转换由 Application 层或明确的模型转换模块承担。

---

# 6. 模块职责约束

## 6.1 模块必须具有单一主要职责

模块不得同时承担多个无关职责。

例如：

禁止将以下功能合并为一个无边界的模块：

- 工件管理。
- 字节码解析。
- 数据库操作。
- UI 渲染。
- 反编译任务管理。
- 报告生成。

## 6.2 模块边界定义

每个正式模块必须定义：

| 项目 | 必需 |
|---|---|
| Module ID | 是 |
| Module Name | 是 |
| Module Responsibility | 是 |
| Scope | 是 |
| Public Interface | 是 |
| Input Model | 是 |
| Output Model | 是 |
| Dependency | 是 |
| Error Model | 是 |
| Lifecycle | 适用时 |
| Resource Constraints | 适用时 |
| Test Strategy | 是 |

## 6.3 模块内部结构

模块内部允许采用：

- 模型。
- 服务。
- 算法。
- 规则。
- 转换器。
- 接口。
- 实现。
- 测试。

不得强制所有模块使用同样的目录结构。

结构应服从模块职责，而非为了形式统一而制造空层。

---

# 7. 核心 Engine 自主性约束

## 7.1 自研核心原则

Classveil 的反编译引擎必须自主实现。

自主实现的能力包括：

- Class File Parser。
- Constant Pool Model。
- Bytecode Instruction Model。
- JVM Semantic Model。
- IR。
- CFG。
- DFG。
- Type Inference。
- Semantic Recovery。
- Java AST。
- Source Generator。

## 7.2 外部反编译器限制

CFR、Vineflower、Procyon 等工具：

- 不允许作为正式运行时后端。
- 不允许作为核心输出来源。
- 不允许核心失败时自动替代。
- 允许研发阶段对照。
- 允许测试阶段结果比较。
- 允许性能与正确性评估。

## 7.3 自主核心验收

核心引擎必须能够在：

- 无 JDK 环境。
- 无 JVM 环境。
- 无 Maven 环境。
- 无 Gradle 环境。
- 无网络环境。
- 无外部反编译器环境。

完成其定义范围内的核心分析与反编译能力。

---

# 8. 产品入口统一约束

## 8.1 统一 Application Services

Desktop、CLI 和 Skill 必须共享统一 Application Services。

```mermaid
flowchart TB
    D[Desktop]
    C[CLI]
    S[Agent Skill]

    A[Application Services]
    E[Core Engine]

    D --> A
    C --> A
    S --> C
    A --> E
```

## 8.2 禁止重复实现

禁止：

- Desktop 独立实现反编译流程。
- CLI 独立实现分析算法。
- Skill 重新实现程序分析。
- 不同入口产生不同语义。
- 不同入口维护各自的任务模型。

## 8.3 入口差异允许范围

不同入口可以有：

- 不同交互模式。
- 不同参数。
- 不同展示布局。
- 不同操作体验。
- 不同输出格式。

但不能有不同的核心算法和领域规则。

---

# 9. 数据与存储约束

## 9.1 数据存储职责

Classveil 采用：

**SQLite + Filesystem**

数据库负责结构化元数据和关系索引。

文件系统负责大型原始工件、源码及文件型输出。

## 9.2 存储边界

- Engine 不直接读写 SQLite。
- Engine 不直接管理 Workspace。
- Engine 不依赖文件路径作为唯一计算输入契约。
- Application 负责组织持久化生命周期。
- Infrastructure 负责具体存储实现。
- Domain 不依赖具体数据库 Schema。

## 9.3 数据模型约束

必须区分：

- Domain Model。
- Application DTO。
- Engine Model。
- Persistence Model。
- Presentation Model。

不得将单一数据库 Entity 作为所有层的统一数据结构。

## 9.4 数据迁移

数据库 Schema 必须具备版本管理。

迁移必须：

- 可追踪。
- 可测试。
- 可验证。
- 具备失败处理。
- 保护用户数据。

---

# 10. 任务执行约束

## 10.1 统一任务管理

所有重型分析任务必须通过 Task Coordinator。

任务包括：

- 工件导入。
- Class 解析。
- 反编译。
- CFG 构建。
- DFG 构建。
- 类型推断。
- 项目分析。
- 索引构建。
- 报告生成。

## 10.2 任务隔离

任务执行必须：

- 具有独立上下文。
- 具有资源预算。
- 具有取消机制。
- 具有错误隔离。
- 具有结果交付机制。

## 10.3 并发约束

不得：

- 无限创建线程。
- 无限提交任务。
- 无限制并行解析。
- 无限制内存分配。
- 在 UI 线程执行重型计算。

并发策略必须可配置、可测量并根据任务资源特性调整。

---

# 11. 安全架构约束

## 11.1 输入安全

所有 Java 工件、Class 文件、Archive 和项目文件均视为不可信输入。

必须实施：

- 文件验证。
- Archive 安全检查。
- 路径安全检查。
- 文件大小限制。
- 解压限制。
- 内存预算。
- 递归深度限制。
- 分析超时。
- 异常隔离。

## 11.2 禁止默认执行

禁止默认执行：

- Java 程序。
- 静态初始化器。
- Maven 构建脚本。
- Gradle 构建脚本。
- 外部插件。
- 未授权的外部程序。

## 11.3 安全失败原则

安全检查失败时：

- 必须阻止危险操作。
- 必须给出明确错误。
- 不得静默绕过。
- 不得自动降级至不安全行为。

---

# 12. 技术栈演进约束

## 12.1 核心技术栈

V1 技术方向：

| 领域 | 技术 |
|---|---|
| Core Language | Rust |
| Desktop GUI | egui / eframe |
| CLI | clap |
| Persistence | SQLite |
| Storage | Filesystem |
| Agent Interface | CLI + Markdown Skill |
| Serialization | Rust Serialization Ecosystem |
| Testing | Rust Native Testing Ecosystem |

具体依赖版本、库选择与实现方式由后续技术架构规范确定。

## 12.2 技术选型原则

技术选型必须考虑：

- 产品目标。
- 功能需求。
- 性能。
- 安全性。
- 维护性。
- 跨平台能力。
- 许可证。
- 社区成熟度。
- 替换成本。
- 长期兼容性。

## 12.3 技术栈变更

任何核心技术替换必须进行评估。

评估内容：

1. 变更原因。
2. 现有技术缺陷。
3. 新技术优势。
4. 迁移成本。
5. 兼容性影响。
6. 性能影响。
7. 安全影响。
8. 维护成本。
9. 对核心自主性的影响。

禁止仅因为某技术流行而更换现有技术栈。

---

# 13. 架构演进约束

## 13.1 演进原则

Classveil 采用渐进式架构演进。

```mermaid
flowchart LR
    A[Stable Architecture]
    B[Identified Gap]
    C[Architecture Evaluation]
    D[Approved Change]
    E[Implementation]
    F[Verification]
    G[Updated Architecture]

    A --> B --> C --> D --> E --> F --> G
```

## 13.2 演进触发条件

架构变更必须由实际问题触发：

- 当前架构无法满足需求。
- 模块边界不合理。
- 存在严重性能瓶颈。
- 存在安全风险。
- 维护成本显著增加。
- 可测试性不足。
- 跨平台实现存在系统性问题。
- 需要引入新的产品能力域。

## 13.3 不允许的演进方式

禁止：

- 为尚未确定的需求提前建设复杂架构。
- 为单一功能引入大规模基础设施。
- 为理论扩展性制造抽象层。
- 无明确需求增加服务进程。
- 无明确需求引入网络通信。
- 重复创建规范系列。
- 无终止条件地扩展能力目录。

---

# 14. 架构变更治理

## 14.1 架构变更分类

| 类型 | 示例 | 治理方式 |
|---|---|---|
| A0 | 文档修正 | 直接修订 |
| A1 | 局部模块实现调整 | 模块评审 |
| A2 | 模块接口变化 | 架构评审 |
| A3 | 层级或依赖方向变化 | ADR |
| A4 | 产品定位或核心原则变化 | 产品架构决策 |

## 14.2 架构决策记录

重大架构变化必须创建 ADR。

ADR 必须包含：

- Decision ID。
- Title。
- Status。
- Context。
- Problem。
- Options。
- Decision。
- Rationale。
- Consequences。
- Impact。
- Migration Strategy。
- Related Decisions。

## 14.3 架构决策状态

```mermaid
stateDiagram-v2
    [*] --> Proposed
    Proposed --> Accepted
    Proposed --> Rejected
    Accepted --> Superseded
    Accepted --> Deprecated
    Rejected --> [*]
    Superseded --> [*]
    Deprecated --> [*]
```

已接受的决策不得通过实现代码悄然改变。

---

# 15. 架构质量约束

## 15.1 质量属性

Classveil 必须持续评估：

| 质量属性 | 目标 |
|---|---|
| Correctness | 分析语义正确 |
| Performance | 分析效率合理 |
| Reliability | 稳定运行 |
| Security | 不可信输入安全处理 |
| Maintainability | 模块可维护 |
| Testability | 核心可独立测试 |
| Portability | 多平台运行 |
| Offline Capability | 核心离线运行 |
| Extensibility | 能力可扩展 |
| Usability | 逆向工作流易用 |

## 15.2 质量验证机制

必须建立：

- Unit Tests。
- Integration Tests。
- Engine Regression Tests。
- Cross-platform Tests。
- Resource Stress Tests。
- Security Tests。
- Artifact Compatibility Tests。
- Decompilation Quality Evaluation。

## 15.3 Engine 回归测试

Engine 作为核心技术资产，必须建立持续回归体系。

回归测试样本覆盖：

- 不同 Java Class 版本。
- 不同字节码特征。
- 不同控制流结构。
- 异常处理。
- 泛型。
- Lambda。
- Inner Class。
- Enum。
- Annotation。
- Synthetic Methods。
- Bridge Methods。
- 混淆代码。
- 非标准及边界输入。

每次核心语义算法变化，都必须执行适当范围的回归测试。

---

# 16. 架构债务治理

## 16.1 技术债定义

以下情况视为架构债务：

- 层间依赖违规。
- 重复算法。
- 职责混乱。
- 过度耦合。
- 无法测试的模块。
- 临时接口长期存在。
- 安全限制缺失。
- 不合理的技术依赖。
- 过度复杂的抽象。
- 文档与实现不一致。

## 16.2 技术债记录

技术债必须记录：

| 属性 | 内容 |
|---|---|
| Debt ID | 唯一编号 |
| Description | 问题描述 |
| Category | 类型 |
| Impact | 影响 |
| Risk | 风险等级 |
| Workaround | 临时方案 |
| Resolution | 解决策略 |
| Status | 状态 |

## 16.3 技术债处理原则

- 高风险技术债优先处理。
- 安全相关债务不得长期搁置。
- 不允许将临时方案默认视为正式架构。
- 不要求为了消除所有技术债而停止产品研发。

---

# 17. 架构规范管理与收敛

## 17.1 规范管理原则

Classveil 采用有限规范体系。

规范必须具有：

- 明确目标。
- 明确范围。
- 明确编号。
- 明确上位规范。
- 明确状态。
- 明确完成条件。

## 17.2 新增规范条件

仅在以下情况创建新规范：

1. 存在独立的架构主题。
2. 需要明确多个模块共同遵循的约束。
3. 内容规模无法合理纳入现有规范。
4. 具有独立评审或实施价值。
5. 不属于已有规范的重复内容。

## 17.3 禁止规范扩张

禁止：

- 将每个功能点都创建为架构规范。
- 将实现细节全部提前定义。
- 将同一概念重复写入多份文档。
- 因目录完整性而制造无意义规范。
- 未完成既定系列就随意新增系列。
- 将架构设计无限细化到无实施价值的程度。

## 17.4 规范收敛机制

每个规范系列必须具有：

- 系列目标。
- 固定目录。
- 完成状态。
- 最终文档。
- 系列结束条件。

满足系列结束条件后，应明确结束，不再继续扩张。

---

# 18. 架构实施约束

## 18.1 规范与实现关系

规范用于指导实现，不代替实际工程验证。

架构实施流程：

```mermaid
flowchart TD
    A[Architecture Specification]
    B[Technical Design]
    C[Module Design]
    D[Implementation]
    E[Testing]
    F[Verification]
    G[Architecture Feedback]

    A --> B --> C --> D --> E --> F --> G
    G -. Improvement .-> A
```

## 18.2 实施偏差

当实际实施与架构规范存在偏差时，必须：

1. 识别偏差。
2. 说明原因。
3. 评估影响。
4. 评估是否属于合理优化。
5. 评估是否需要架构变更。
6. 更新相应决策或规范。
7. 保持文档与实现一致。

不得长期存在未记录的重大架构偏差。

---

# 19. Classveil 架构冻结决策

以下决策在 JRX-ARCH 系列完成时正式冻结。

| ADR | 决策内容 |
|---|---|
| ADR-JRX-006-01 | Classveil 采用六层逻辑架构 |
| ADR-JRX-006-02 | Presentation 不包含核心分析算法 |
| ADR-JRX-006-03 | Application 负责用例协调 |
| ADR-JRX-006-04 | Domain 保持技术无关性 |
| ADR-JRX-006-05 | Engine 作为自主逆向分析核心 |
| ADR-JRX-006-06 | Infrastructure 负责外部技术实现适配 |
| ADR-JRX-006-07 | Platform 负责操作系统差异隔离 |
| ADR-JRX-006-08 | 模块依赖遵循明确方向 |
| ADR-JRX-006-09 | Engine 不依赖 SQLite 或具体平台实现 |
| ADR-JRX-006-10 | Desktop、CLI、Skill 共用应用服务 |
| ADR-JRX-006-11 | 核心反编译能力完全自主实现 |
| ADR-JRX-006-12 | 外部反编译工具仅限研发对照 |
| ADR-JRX-006-13 | 不执行不可信 Java 程序 |
| ADR-JRX-006-14 | 本地优先、离线优先 |
| ADR-JRX-006-15 | 采用渐进式架构演进 |
| ADR-JRX-006-16 | 重大架构变化通过 ADR 管理 |
| ADR-JRX-006-17 | 建立核心 Engine 回归测试体系 |
| ADR-JRX-006-18 | 架构规范体系必须及时收敛 |

---

# 20. JRX-ARCH 系列最终目录

| 编号 | 规范名称 | 版本 | 状态 |
|---|---|---|---|
| JRX-ARCH-001 | Classveil 产品定义与定位规范 | V1.0 | 已完成 |
| JRX-ARCH-002 | Classveil 产品能力体系与功能域划分规范 | V1.0 | 已完成 |
| JRX-ARCH-003 | Classveil 产品总体架构规范 | V1.0 | 已完成 |
| JRX-ARCH-004 | Classveil 产品边界与外部系统关系规范 | V1.0 | 已完成 |
| JRX-ARCH-005 | Classveil 产品运行形态与部署规范 | V1.0 | 已完成 |
| JRX-ARCH-006 | Classveil 产品架构约束与演进规范 | V1.0 | 已完成 |

---

# 21. JRX-ARCH 系列完成声明

JRX-ARCH 系列至此正式完成。

本系列已经建立 Classveil 的：

- 产品定位。
- 产品目标。
- 用户与价值。
- 产品能力体系。
- 功能域划分。
- 总体架构。
- 系统边界。
- 外部系统关系。
- 运行形态。
- 部署模式。
- 架构约束。
- 演进原则。
- 变更治理。
- 规范收敛机制。

以上六份规范共同构成 Classveil 产品架构基线（Product Architecture Baseline）。

后续架构设计必须基于该基线开展，不再重复定义产品定位、总体能力和已冻结架构原则。

---

# 22. 下一阶段规划

JRX-ARCH 完成后，建议进入 **JRX-CORE《Classveil 核心引擎架构设计系列》**。

下一阶段重点从产品级架构进入逆向分析核心技术架构。

建议规划如下：

| 编号 | 规范名称 | 核心内容 |
|---|---|---|
| JRX-CORE-001 | 核心引擎总体架构规范 | 核心引擎整体结构、计算边界、模块依赖 |
| JRX-CORE-002 | Java Class 文件处理架构规范 | Class File 处理体系、版本兼容 |
| JRX-CORE-003 | 字节码模型与指令体系规范 | Instruction Model、Opcode、Operand |
| JRX-CORE-004 | JVM 语义模型架构规范 | JVM 语义建模与指令语义 |
| JRX-CORE-005 | 中间表示 IR 架构规范 | IR 定义、转换、验证 |
| JRX-CORE-006 | 控制流分析架构规范 | CFG、Basic Block、Branch |
| JRX-CORE-007 | 数据流分析架构规范 | DFG、变量、表达式、数据依赖 |
| JRX-CORE-008 | 类型推断架构规范 | 类型体系、约束、推断算法 |
| JRX-CORE-009 | Java 语义恢复架构规范 | 语义结构恢复与转换 |
| JRX-CORE-010 | Java AST 架构规范 | Java 语法树与语义节点 |
| JRX-CORE-011 | Java 源码生成架构规范 | AST 输出、格式化、代码生成 |
| JRX-CORE-012 | 反编译协调与质量评估规范 | 流程协调、质量评估、结果校验 |

以上规划控制在 12 份核心规范内。系列结束后转入具体模块技术设计，不继续追加同级核心架构规范。

