# JRX-TECH-010《缓存与持久化架构规范》

- **规范编号**：JRX-TECH-010
- **规范名称**：Cache & Persistence Architecture Specification
- **所属系列**：JRX-TECH
- **版本**：1.0
- **状态**：设计基线（本规范定义的持久化与缓存在当前实现中**未接线**，见 ADR-012）
- **适用产品**：Classveil / Classveil Desktop / classveil CLI
- **技术基线**：Rust
- **前置规范**：
  - JRX-TECH-007《Task Runtime 架构规范》
  - JRX-TECH-008《Pipeline Execution Runtime 规范》
  - JRX-TECH-009《Resource & Cancellation Runtime 规范》
- **后续规范**：
  - JRX-TECH-011《SQLite 数据架构规范》
  - JRX-TECH-012《Artifact Storage Architecture》

> **顶注（2026-12-01，ADR-012）**：本规范关于 **L1 内存缓存**、缓存身份/有效性/淘汰、资源治理
> 的设计仍作为目标基线保留；但关于 **L2 磁盘缓存、元数据持久化（SQLite）、产物对象存储与
> 启动恢复** 的内容均未接线：实现代码与 `rusqlite`/`tracing-appender` 依赖已从仓库删除，
> 组合根装配的全部仓库都是 `classveil-application` 自带的内存适配器。一次运行的项目/任务/
> 结果/产物/诊断随进程结束消失，不创建目录、不打开数据库、不写日志文件。因此本规范正文中
> 关于持久化的章节（§持久化、§启动恢复、§一致性）应读作「待启用时的设计基线」，不代表当前
> 行为。完整决策见本文 §20 ADR-012。

---

## 1. 概述

### 1.1 建设背景

Classveil 是面向 Java 程序逆向分析与源码恢复的本地分析工作台。

一次完整的反编译分析可能产生大量中间数据：

- Class 文件解析结果。
- 常量池与字节码模型。
- JVM 类型模型。
- 控制流图。
- 数据流分析状态。
- 类型推断结果。
- Java 语义恢复结果。
- AST。
- 源码生成结果。
- 分析诊断和质量评估结果。

这些数据具有不同的生命周期和复用价值。

如果所有数据都只保存在内存中，将导致重复分析成本过高；如果所有中间数据都直接持久化，又会造成存储膨胀、版本兼容困难和复杂的恢复逻辑。

因此，需要建立统一的 Cache & Persistence Architecture。

### 1.2 建设目标

| 目标 | 说明 |
|---|---|
| 统一缓存架构 | 建立统一缓存抽象与管理机制 |
| 降低重复计算 | 支持分析结果复用 |
| 增量分析 | 支持基于输入变化的局部重新分析 |
| 数据持久化 | 支持重要分析状态持久保存 |
| 缓存一致性 | 防止错误复用过期分析结果 |
| 版本兼容 | 支持 Engine 和缓存格式版本识别 |
| 崩溃恢复 | 支持分析任务中断后的状态恢复 |
| 资源治理 | 与 Resource Runtime 统一协调 |
| 跨入口复用 | Desktop、CLI 和 Agent 共用缓存服务 |

### 1.3 非目标

本规范不定义：

- SQLite 表结构和索引。
- Artifact 目录和文件组织。
- 最终源码文件格式。
- Pipeline Stage 的具体业务算法。
- 具体缓存淘汰算法的完整实现细节。
- 跨设备缓存同步。
- 云端缓存服务。
- 分布式缓存。
- 用户数据备份和云同步。

相关内容由 TECH-011、TECH-012 及其他既定规范负责。

---

## 2. 核心设计原则

### 2.1 Cache 与 Persistence 分离

Cache 与 Persistence 是不同的概念。

**Cache：**

- 以性能优化为目标。
- 允许被淘汰。
- 可以重新计算。
- 不作为唯一数据来源。
- 不保证永久保存。

**Persistence：**

- 以数据保留和状态恢复为目标。
- 需要明确提交和一致性语义。
- 需要版本兼容策略。
- 不能因为缓存淘汰而丢失。
- 必须具备可恢复性。

两者不能混为一体。

### 2.2 单一事实来源

每类数据必须指定权威来源。

例如：

| 数据 | 权威来源 |
|---|---|
| 原始 Class 文件 | 输入文件或原始归档 |
| 解析结果缓存 | 原始 Class 文件及解析器版本 |
| Pipeline 运行状态 | Task/Pipeline Persistence |
| 最终反编译源码 | Artifact Storage |
| 质量评估结果 | Analysis Result Persistence |
| 缓存命中信息 | Cache Runtime |
| 用户工作区配置 | Application Configuration |

缓存不能成为唯一权威数据来源。

### 2.3 可重建优先

能够低成本重新生成的数据，优先采用缓存。

需要长期保留、恢复或供用户查看的数据，采用持久化。

### 2.4 显式版本化

所有可持久化的缓存数据必须具有：

- 数据 Schema 版本。
- 生产组件版本。
- Engine 版本。
- 相关配置指纹。
- 输入数据指纹。

不得仅依赖文件名或数据库记录 ID 判断缓存是否有效。

---

## 3. 总体架构

### 3.1 架构图

```mermaid
flowchart TB
    subgraph Consumers["Consumers"]
        APP["Application Services"]
        TASK["Task Runtime"]
        PIPE["Pipeline Runtime"]
        ENG["Core Engine"]
    end

    subgraph CP["Cache & Persistence Layer"]
        API["Cache & Persistence API"]
        CO["Cache Orchestrator"]
        KEY["Cache Key Manager"]
        VAL["Cache Validator"]
        EVICT["Eviction Manager"]
        TX["Persistence Coordinator"]
        REC["Recovery Manager"]
    end

    subgraph Cache["Cache Layer"]
        L1["In-Memory Cache"]
        L2["Local Disk Cache"]
    end

    subgraph Persistence["Persistence Layer"]
        META["Metadata Persistence"]
        STATE["Execution State"]
        RESULT["Analysis Result"]
    end

    subgraph Storage["External Storage Boundary"]
        SQLITE["SQLite Adapter"]
        ART["Artifact Storage"]
    end

    APP --> API
    TASK --> API
    PIPE --> API
    ENG --> API

    API --> CO
    CO --> KEY
    CO --> VAL
    CO --> EVICT
    API --> TX
    TX --> REC

    CO --> L1
    CO --> L2

    TX --> META
    TX --> STATE
    TX --> RESULT

    META --> SQLITE
    STATE --> SQLITE
    RESULT --> SQLITE
    RESULT --> ART
```

### 3.2 组件职责

| 组件 | 职责 |
|---|---|
| CachePersistence API | 对外统一接口 |
| Cache Orchestrator | 缓存查询、写入和协调 |
| Cache Key Manager | 缓存键生成 |
| Cache Validator | 缓存有效性校验 |
| Eviction Manager | 缓存淘汰 |
| Persistence Coordinator | 持久化事务协调 |
| Recovery Manager | 启动恢复和状态校验 |
| In-Memory Cache | 进程内缓存 |
| Local Disk Cache | 本地可重建缓存 |
| Metadata Persistence | 元数据持久化 |
| Execution State | 任务和执行状态持久化 |
| Analysis Result | 分析结果持久化 |

### 3.3 依赖原则

1. Cache API 不依赖 Desktop UI。
2. Cache API 不依赖 CLI。
3. Core Engine 不直接访问 SQLite。
4. Core Engine 不直接访问文件系统持久化目录。
5. Application Services 通过统一接口访问缓存和持久化能力。
6. Infrastructure 实现具体存储适配器。
7. Artifact Storage 与 Cache Storage 保持物理和逻辑边界。

---

## 4. 数据生命周期分类

### 4.1 数据生命周期

Classveil 将数据划分为五类。

| 类型 | 生命周期 | 示例 |
|---|---|---|
| Ephemeral Data | 单次操作 | 临时分析变量 |
| Runtime Data | 单次运行 | Pipeline Stage 状态 |
| Memory Cache | 进程生命周期或淘汰 | Class Model |
| Disk Cache | 跨进程可复用 | IR、CFG 等中间结果 |
| Persistent Data | 长期保留 | 项目、任务历史、分析报告 |

### 4.2 数据分类规则

```mermaid
flowchart TD
    A["Generated Data"] --> B{"Required After Process Exit?"}
    B -->|No| C{"Reusable?"}
    B -->|Yes| D["Persistent Data"]
    C -->|No| E["Ephemeral / Runtime Data"]
    C -->|Yes| F{"Recomputable?"}
    F -->|Yes| G["Cache"]
    F -->|No| D
```

### 4.3 数据保存决策

| 数据 | 内存缓存 | 磁盘缓存 | 持久化 |
|---|---:|---:|---:|
| Class 文件解析结果 | 是 | 是 | 按需 |
| 常量池模型 | 是 | 可选 | 否 |
| 字节码模型 | 是 | 是 | 按需 |
| JVM 类型模型 | 是 | 是 | 按需 |
| CFG | 是 | 是 | 按需 |
| 数据流状态 | 是 | 可选 | 否 |
| 类型推断结果 | 是 | 是 | 按需 |
| Java 语义模型 | 是 | 是 | 按需 |
| AST | 是 | 是 | 按需 |
| 最终源码 | 是 | 不作为缓存 | 是 |
| 分析质量报告 | 是 | 不作为缓存 | 是 |
| Task 执行状态 | 是 | 否 | 是 |
| 缓存统计信息 | 是 | 可选 | 按需 |

说明：

- “按需”表示由业务场景和用户配置决定。
- 最终源码与分析报告属于分析产物，不应与普通缓存混淆。
- 具体数据落盘格式由 TECH-012 等规范定义。

---

## 5. Cache Key 架构

### 5.1 设计目标

缓存键必须能够识别：

1. 输入内容是否变化。
2. 生产组件是否变化。
3. 分析配置是否变化。
4. 上游依赖是否变化。
5. 缓存数据格式是否兼容。

### 5.2 Cache Key 结构

```rust
pub struct CacheKey {
    pub namespace: String,
    pub input_fingerprint: String,
    pub engine_version: String,
    pub schema_version: u32,
    pub config_fingerprint: String,
    pub dependency_fingerprint: Option<String>,
}
```

### 5.3 生成原则

Cache Key 采用规范化字段序列化后计算内容摘要。

\[
K = H(N \parallel I \parallel E \parallel S \parallel C \parallel D)
\]

其中：

- \(N\)：Namespace。
- \(I\)：Input Fingerprint。
- \(E\)：Engine Version。
- \(S\)：Schema Version。
- \(C\)：Configuration Fingerprint。
- \(D\)：Dependency Fingerprint。
- \(H\)：密码学哈希函数。

### 5.4 指纹计算

输入指纹应基于内容，而非仅依赖文件路径、文件大小或修改时间。

推荐采用 SHA-256 或其他经过审查的密码学摘要算法。

对于大型归档文件：

- 支持流式摘要。
- 避免一次性读取整个文件。
- 不允许仅以文件名作为内容身份。
- 必须区分归档整体指纹和单个 Class 条目指纹。

### 5.5 配置指纹

参与结果计算的配置必须进入指纹。

例如：

- 目标 Java 语言版本。
- 反编译兼容策略。
- 类型推断配置。
- 语义恢复配置。
- AST 构建配置。
- 源码生成配置。

与某个 Stage 无关的配置不得无条件进入其缓存键，否则会造成无意义缓存失效。

---

## 6. Cache Namespace

### 6.1 Namespace 定义

不同类型的分析结果必须使用独立 Namespace。

建议定义：

| Namespace | 内容 |
|---|---|
| class-parse | Class 文件解析结果 |
| bytecode-model | 字节码模型 |
| jvm-type-model | JVM 类型模型 |
| control-flow | 控制流分析结果 |
| data-flow | 数据流分析结果 |
| type-inference | 类型推断结果 |
| semantic-recovery | Java 语义恢复结果 |
| java-ast | Java AST |
| source-generation | 源码生成中间结果 |

### 6.2 Namespace 隔离

不同 Namespace 必须具备独立的：

- Schema Version。
- 缓存键规则。
- 序列化格式。
- 有效性校验。
- 淘汰策略。
- 统计信息。

### 6.3 Namespace 注册

新增 Namespace 必须经过：

1. 数据类型定义。
2. 输入依赖定义。
3. 配置依赖定义。
4. 版本定义。
5. 缓存有效性规则。
6. 序列化兼容性验证。
7. 测试覆盖。

禁止在业务代码中随意拼接未注册 Namespace。

---

## 7. 缓存分层

### 7.1 L1：In-Memory Cache

L1 是进程内缓存。

特点：

- 访问速度快。
- 不需要序列化。
- 随进程退出而消失。
- 受内存预算约束。
- 支持快速淘汰。

适用数据：

- 最近访问的 Class Model。
- JVM 类型模型。
- 热点 CFG。
- 近期使用的 AST。
- 分析上下文复用对象。

### 7.2 L2：Local Disk Cache

L2 是本地磁盘缓存。

特点：

- 跨进程复用。
- 需要序列化。
- 必须校验 Schema Version。
- 允许被整体或局部淘汰。
- 不作为用户最终成果的唯一存储位置。

适用数据：

- Class 解析结果。
- 字节码模型。
- CFG。
- 类型推断结果。
- Java 语义恢复结果。
- AST。

### 7.3 L3：Persistent Store

L3 是持久化数据层。

主要承载：

- 项目元数据。
- 分析任务记录。
- Pipeline 执行状态。
- 分析结果索引。
- 用户配置。
- 历史诊断。
- 产物元数据。

底层实现通过 SQLite Adapter 和 Artifact Storage 完成。

L3 不属于普通缓存层。

### 7.4 分层读取流程

```mermaid
sequenceDiagram
    participant C as Consumer
    participant O as Cache Orchestrator
    participant L1 as L1 Memory
    participant L2 as L2 Disk
    participant E as Engine
    participant P as Persistence

    C->>O: Get(CacheKey)
    O->>L1: Lookup
    alt L1 Hit
        L1-->>O: Cached Value
    else L1 Miss
        O->>L2: Lookup
        alt L2 Hit
            L2-->>O: Serialized Value
            O->>O: Validate and Deserialize
            O->>L1: Promote
        else L2 Miss
            O->>E: Compute
            E-->>O: Result
            O->>L1: Put
            O->>L2: Optional Put
        end
    end
    O-->>C: Result
```

### 7.5 读取顺序

统一读取顺序：

1. L1 查询。
2. L2 查询。
3. 缓存有效性校验。
4. 缓存反序列化。
5. Engine 重新计算。
6. 写入适用缓存层。
7. 返回结果。

持久化业务数据的读取由 Persistence API 单独负责，不能把 L3 查询简单等同于缓存查询。

---

## 8. 缓存淘汰策略

### 8.1 设计原则

缓存淘汰必须遵循：

- 可重建优先。
- 内存预算优先。
- 避免频繁抖动。
- 不影响正在使用的数据。
- 不影响正式分析产物。
- 不允许淘汰唯一持久化数据。

### 8.2 L1 淘汰

L1 推荐采用可配置的近似 LRU 策略。

可以结合：

- 最近访问时间。
- 访问频率。
- 对象大小。
- 重建成本。
- 当前使用状态。

建议使用加权评分：

\[
Score = w_f F + w_r R + w_c C - w_s S
\]

其中：

- \(F\)：访问频率。
- \(R\)：最近访问程度。
- \(C\)：重新计算成本。
- \(S\)：对象占用大小。
- \(w\)：权重。

评分用于选择淘汰候选项，不构成必须采用的固定算法。

### 8.3 L2 淘汰

L2 可采用：

- LRU。
- 按 Namespace 配额。
- 按总磁盘容量。
- 按最后访问时间。
- 按 Engine 版本清理。
- 按 Schema 兼容性清理。

### 8.4 淘汰保护

以下对象不得在使用期间淘汰：

- 正在被 Stage 使用的缓存对象。
- 已获得有效 Lease 的对象。
- 正在执行序列化或反序列化的对象。
- 正在执行提交操作的对象。

### 8.5 淘汰失败

淘汰失败必须：

- 记录诊断事件。
- 保留失败原因。
- 更新磁盘使用统计。
- 避免无限重复重试。
- 在必要时拒绝新的缓存写入。

缓存淘汰失败不能导致业务分析数据被破坏。

---

## 9. Cache Consistency

### 9.1 一致性目标

Classveil 必须保证缓存命中结果与当前分析输入和分析配置一致。

缓存存在不代表缓存有效。

### 9.2 有效性校验

缓存命中时至少检查：

1. Cache Key 匹配。
2. Input Fingerprint 匹配。
3. Engine Version 兼容。
4. Schema Version 兼容。
5. Configuration Fingerprint 匹配。
6. Dependency Fingerprint 匹配。
7. 缓存对象完整性校验通过。

### 9.3 缓存失效

缓存失效原因：

| 原因 | 处理 |
|---|---|
| 输入内容变化 | 重新计算 |
| Engine 版本不兼容 | 重新计算 |
| Schema 不兼容 | 迁移或重新计算 |
| 配置变化 | 重新计算 |
| 上游依赖变化 | 重新计算 |
| 数据损坏 | 删除或隔离后重新计算 |
| 序列化失败 | 不写入缓存 |

### 9.4 缓存与并发计算

相同 Cache Key 的并发计算必须避免重复产生大量相同结果。

建议采用 Single-flight 机制：

```mermaid
flowchart TD
    A["Request Cache Key"] --> B{"Computation Exists?"}
    B -->|Yes| C["Join Existing Computation"]
    B -->|No| D["Become Computation Owner"]
    D --> E["Execute"]
    E --> F["Publish Result"]
    C --> G["Receive Result"]
    F --> G
```

约束：

- 同一 Key 在同一缓存协调范围内尽可能只执行一次计算。
- 等待者可以独立取消等待。
- 等待者取消不能直接取消其他调用方仍需要的计算。
- 计算所有者取消时，必须按照等待者数量和计算策略决定是否终止计算。
- 计算失败不得缓存为成功结果。
- 缓存协调不能形成永久等待。

---

## 10. 增量分析与依赖失效

### 10.1 设计目标

增量分析用于减少输入变化后的重复计算。

例如：

- JAR 中只有一个 Class 发生变化。
- 单个方法的字节码变化。
- 某个类型依赖发生变化。
- 某个 Stage 的配置发生变化。

### 10.2 依赖指纹

每个可缓存分析结果必须声明依赖集合。

```rust
pub struct CacheDependency {
    pub namespace: String,
    pub cache_key: CacheKey,
    pub fingerprint: String,
}
```

### 10.3 依赖关系

```mermaid
flowchart TD
    A["Class Input"] --> B["Class Parse"]
    B --> C["Bytecode Model"]
    C --> D["Control Flow"]
    C --> E["Data Flow"]
    D --> F["Type Inference"]
    E --> F
    F --> G["Semantic Recovery"]
    G --> H["Java AST"]
    H --> I["Source Generation"]
```

### 10.4 失效传播

当某个上游结果变化时：

1. 计算新的输入指纹。
2. 比较已有缓存键。
3. 确认受影响的下游依赖。
4. 标记相关缓存不可复用。
5. 保留仍然有效的独立缓存。
6. 由 Pipeline Runtime 调度需要重新执行的 Stage。

### 10.5 增量边界

缓存层负责：

- 识别输入变化。
- 维护依赖指纹。
- 判断缓存是否可复用。
- 提供失效信息。

Pipeline Runtime 负责：

- 选择需要执行的 Stage。
- 组织重新执行。
- 管理 Stage 依赖。
- 合并分析结果。

缓存层不得自行构建第二套 Pipeline DAG。

---

## 11. 序列化与反序列化

### 11.1 设计要求

所有进入 L2 的缓存数据必须能够：

- 序列化。
- 反序列化。
- 校验版本。
- 校验完整性。
- 识别损坏。
- 安全拒绝不可信内容。

### 11.2 格式选择原则

缓存序列化格式应优先考虑：

| 指标 | 要求 |
|---|---|
| 性能 | 读写开销可控 |
| 体积 | 避免不必要膨胀 |
| 兼容性 | 支持显式 Schema Version |
| Rust 集成 | 易于定义和验证类型 |
| 安全性 | 不执行反序列化对象中的代码 |
| 可诊断性 | 能够识别格式错误 |

具体序列化技术由工程实现阶段统一选型，不在本规范提前绑定某个库。

### 11.3 反序列化安全

缓存文件可能来自旧版本、异常退出或被外部修改。

必须：

- 限制反序列化输入大小。
- 限制嵌套深度。
- 校验数组长度和对象数量。
- 检查整数溢出。
- 检查引用关系。
- 拒绝未知且不兼容的关键字段。
- 不允许反序列化触发任意代码执行。

### 11.4 完整性校验

缓存写入时应生成内容摘要。

读取时重新计算并比较。

损坏缓存应隔离或删除，并触发重新计算。

---

## 12. Persistence Architecture

### 12.1 持久化职责

Persistence Layer 负责管理需要跨进程保留的数据。

主要包括：

- Project Metadata。
- Task History。
- Pipeline Execution Metadata。
- Analysis Result Metadata。
- 用户工作区信息。
- 诊断和运行记录。
- 缓存索引与管理元数据。

### 12.2 持久化分类

| 数据类别 | 存储责任 |
|---|---|
| 项目元数据 | Metadata Persistence |
| Task 历史 | Execution State |
| Pipeline 历史 | Execution State |
| 分析报告索引 | Analysis Result |
| 最终源码产物 | Artifact Storage |
| 缓存索引 | Cache Metadata |
| 临时运行状态 | Runtime State |
| 用户配置 | Configuration Persistence |

### 12.3 持久化协调器

Persistence Coordinator 负责：

- 接收持久化请求。
- 管理写入事务边界。
- 协调元数据与 Artifact 提交。
- 处理写入失败。
- 提供恢复所需的提交状态。

它不负责定义 SQLite 数据表。

### 12.4 持久化写入流程

```mermaid
sequenceDiagram
    participant A as Application Service
    participant P as Persistence Coordinator
    participant DB as Metadata Store
    participant AR as Artifact Storage

    A->>P: Commit Analysis Result
    P->>DB: Create Pending Metadata
    P->>AR: Write Artifact
    AR-->>P: Artifact Committed
    P->>DB: Mark Result Committed
    DB-->>P: Transaction Committed
    P-->>A: Commit Success
```

### 12.5 跨存储一致性

SQLite 事务与文件系统操作无法构成天然的单一原子事务。

因此采用状态协调方式：

1. 创建 Pending 记录。
2. 写入 Artifact。
3. 校验 Artifact 完整性。
4. 更新 Metadata 为 Committed。
5. 发生异常时保留可恢复状态。
6. 启动恢复阶段识别未完成提交。

最终提交状态必须具有明确语义。

---

## 13. Crash Recovery

### 13.1 恢复目标

Classveil 重新启动时，应能够识别：

- 未完成的 Task。
- 未完成的 Pipeline。
- 未完成的 Artifact 提交。
- 不完整的缓存写入。
- 遗留临时文件。
- 版本不兼容的缓存。
- 需要清理的孤立数据。

### 13.2 恢复流程

```mermaid
flowchart TD
    A["Application Startup"] --> B["Load Persistence Metadata"]
    B --> C["Validate Runtime State"]
    C --> D["Scan Pending Commits"]
    D --> E["Validate Artifacts"]
    E --> F["Inspect Cache Index"]
    F --> G["Identify Orphan Resources"]
    G --> H["Repair or Cleanup"]
    H --> I["Mark Recovery Completed"]
    I --> J["Enable New Tasks"]
```

### 13.3 恢复策略

| 对象 | 恢复策略 |
|---|---|
| 未完成 Task | 标记为 Interrupted |
| 未完成 Pipeline | 标记为 Interrupted |
| 未完成 Stage | 不直接恢复运行状态 |
| Pending Artifact | 校验后提交或回滚 |
| 不完整缓存 | 删除并重新计算 |
| 损坏缓存 | 隔离后删除 |
| 孤立临时文件 | 按所有权和安全规则清理 |
| 版本不兼容缓存 | 淘汰或迁移 |

### 13.4 任务恢复边界

V1 不保证从任意 Stage 的中间指令状态恢复计算。

恢复采用：

- 恢复已提交的历史结果。
- 识别中断任务。
- 对未完成部分重新执行。
- 复用经过验证的缓存。

这样可以避免引入复杂的任意执行状态快照机制。

---

## 14. Persistence Transaction

### 14.1 事务原则

所有持久化操作必须定义提交语义。

至少区分：

- Pending。
- Committing。
- Committed。
- Failed。
- RecoveryRequired。

### 14.2 提交状态

```mermaid
stateDiagram-v2
    [*] --> Pending
    Pending --> Committing
    Committing --> Committed
    Committing --> Failed
    Committing --> RecoveryRequired
    Failed --> [*]
    Committed --> [*]
    RecoveryRequired --> Committed
    RecoveryRequired --> Failed
```

### 14.3 幂等性

同一个持久化提交请求应具有稳定的提交 ID。

重复提交时：

- 已提交则返回既有结果。
- 正在提交则返回当前状态或等待结果。
- 失败则按照错误类型决定是否允许重试。
- 不得重复创建不可追踪的 Artifact。

### 14.4 写入一致性

必须防止：

- Metadata 指向不存在的 Artifact。
- Artifact 存在但 Metadata 永久处于 Pending。
- 重复提交导致重复产物。
- 缓存写入失败影响正式结果提交。
- 缓存淘汰误删正式分析结果。

---

## 15. Cache 与 Resource Runtime 集成

### 15.1 资源预算约束

缓存使用必须受到 TECH-009 的 Resource Budget 约束。

| 资源 | 管理方式 |
|---|---|
| L1 内存缓存 | Memory Budget |
| L2 磁盘缓存 | Temporary / Cache Storage Budget |
| 序列化缓冲区 | Memory Lease |
| 反序列化缓冲区 | Memory Lease |
| 缓存并发计算 | CPU Permit |
| 缓存读写线程 | Execution Permit |

### 15.2 缓存淘汰与资源释放

缓存淘汰必须同步释放相应资源记账。

内存缓存对象只有在不再被有效引用时才能释放其实际占用对应的预算。

不得仅因为缓存条目被逻辑删除，就立即假定内存已经释放。

### 15.3 缓存写入背压

当磁盘缓存容量不足时：

1. 尝试淘汰可重建缓存。
2. 检查是否存在正在使用的缓存对象。
3. 如果空间仍不足，拒绝缓存写入。
4. 保留当前分析结果。
5. 继续正常业务流程，除非业务本身依赖持久化提交。

缓存写入失败不应默认导致反编译任务失败。

---

## 16. 安全与数据保护

### 16.1 本地缓存安全

缓存数据属于本地程序数据，但仍可能受到外部修改。

必须：

- 校验缓存完整性。
- 验证缓存格式。
- 限制文件大小。
- 限制反序列化资源消耗。
- 不执行缓存中的可执行内容。
- 对文件路径进行规范化。
- 防止路径穿越。
- 避免将不可信输入直接作为缓存文件路径。

### 16.2 数据隔离

不同 Project、不同输入和不同分析配置必须具有明确的缓存身份。

不能仅凭相同 Class 名称复用缓存。

### 16.3 清理与删除

删除项目时应明确区分：

- 项目元数据。
- 项目关联的分析结果。
- 可重建缓存。
- 用户明确要求保留的产物。

删除操作必须具有清晰的范围和确认语义。

---

## 17. API 设计

### 17.1 统一接口

```rust
pub trait CacheStore<K, V> {
    fn get(
        &self,
        key: &K,
    ) -> Result<Option<V>, CacheError>;

    fn put(
        &self,
        key: &K,
        value: &V,
    ) -> Result<(), CacheError>;

    fn invalidate(
        &self,
        key: &K,
    ) -> Result<(), CacheError>;
}
```

### 17.2 缓存协调接口

```rust
pub trait CacheCoordinator {
    fn lookup(
        &self,
        key: &CacheKey,
    ) -> Result<CacheLookupResult, CacheError>;

    fn store(
        &self,
        key: &CacheKey,
        value: CacheValue,
    ) -> Result<(), CacheError>;

    fn invalidate_namespace(
        &self,
        namespace: &str,
    ) -> Result<(), CacheError>;
}
```

### 17.3 查询结果

```rust
pub enum CacheLookupResult {
    Hit {
        value: CacheValue,
        tier: CacheTier,
    },
    Miss,
    Invalidated {
        reason: CacheInvalidationReason,
    },
}
```

### 17.4 持久化接口

```rust
pub trait PersistenceStore<T> {
    fn load(
        &self,
        id: &str,
    ) -> Result<Option<T>, PersistenceError>;

    fn save(
        &self,
        value: &T,
    ) -> Result<(), PersistenceError>;

    fn delete(
        &self,
        id: &str,
    ) -> Result<(), PersistenceError>;
}
```

### 17.5 接口约束

- API 不暴露 SQLite 连接对象。
- API 不暴露具体磁盘缓存路径。
- Engine 不直接依赖具体存储实现。
- Cache 与 Persistence 必须使用不同的错误类型。
- 正式分析产物提交必须走 Artifact Storage。
- 缓存写入和正式结果提交不得混为同一事务。

---

## 18. 工程模块结构建议

```text
crates/
├── classveil-cache/
│   └── src/
│       ├── lib.rs
│       ├── coordinator.rs
│       ├── key/
│       │   ├── mod.rs
│       │   ├── fingerprint.rs
│       │   └── namespace.rs
│       ├── tier/
│       │   ├── mod.rs
│       │   ├── memory.rs
│       │   └── disk.rs
│       ├── validation/
│       │   ├── mod.rs
│       │   └── validator.rs
│       ├── eviction/
│       │   ├── mod.rs
│       │   └── policy.rs
│       ├── dependency/
│       │   ├── mod.rs
│       │   └── invalidation.rs
│       ├── serialization/
│       │   ├── mod.rs
│       │   └── codec.rs
│       └── error.rs
│
├── classveil-persistence/
│   └── src/
│       ├── lib.rs
│       ├── coordinator.rs
│       ├── transaction.rs
│       ├── recovery.rs
│       ├── metadata/
│       ├── execution_state/
│       ├── analysis_result/
│       └── error.rs
```

说明：

以上是逻辑模块结构建议，不代表必须拆成两个独立 Crate。最终 Crate 边界遵循 TECH-002 和 TECH-003。

---

## 19. 测试与验收标准

### 19.1 Cache 测试

| 测试项 | 验收要求 |
|---|---|
| L1 查询 | 正确命中 |
| L2 查询 | 正确读取 |
| L1 晋升 | L2 命中后正确晋升 |
| Cache Key | 相同输入生成稳定键 |
| 输入变化 | 缓存正确失效 |
| 配置变化 | 缓存正确失效 |
| 版本变化 | 不兼容缓存被拒绝 |
| 数据损坏 | 能识别并隔离 |
| 淘汰 | 不删除正在使用的对象 |
| 并发计算 | 相同 Key 避免重复计算 |

### 19.2 Persistence 测试

| 测试项 | 验收要求 |
|---|---|
| 正常提交 | 状态为 Committed |
| 重复提交 | 保持幂等 |
| 提交失败 | 状态明确 |
| Artifact 写入失败 | 不产生虚假成功记录 |
| 崩溃恢复 | 能识别未完成提交 |
| 元数据校验 | 不产生悬空引用 |
| 版本升级 | 能识别兼容性 |
| 数据删除 | 范围明确 |

### 19.3 增量分析测试

必须覆盖：

1. 单个 Class 内容变化。
2. 多个 Class 内容变化。
3. 输入归档新增 Class。
4. 输入归档删除 Class。
5. 上游 Stage 结果变化。
6. 分析配置变化。
7. Engine 版本变化。
8. 依赖关系变化。

验证未受影响的缓存可以继续复用，受影响的缓存能够正确失效。

### 19.4 故障注入

至少覆盖：

- 缓存写入时进程退出。
- 缓存反序列化时发生异常。
- Artifact 写入后 Metadata 提交失败。
- Metadata Pending 状态下进程退出。
- 磁盘空间不足。
- 缓存淘汰失败。
- 并发缓存写入。
- 缓存文件被外部修改。

### 19.5 最终验收

- [ ] Cache 与 Persistence 明确分离。
- [ ] 建立 L1/L2 缓存架构。
- [ ] 建立独立 Persistent Store 抽象。
- [ ] Cache Key 包含输入、版本和配置指纹。
- [ ] Namespace 具有独立 Schema Version。
- [ ] 缓存读取具备有效性校验。
- [ ] 支持缓存淘汰。
- [ ] 支持 Single-flight。
- [ ] 支持依赖指纹与增量失效。
- [ ] 支持持久化提交状态管理。
- [ ] 支持崩溃恢复。
- [ ] 与 Resource Runtime 集成。
- [ ] 不允许缓存写入失败破坏正式分析结果。
- [ ] 不允许 Cache 取代 Artifact Storage。
- [ ] 通过并发、故障注入和增量分析测试。

---

## 20. 技术决策记录

| 决策编号 | 决策 | 结论 |
|---|---|---|
| JRX-TECH-010-ADR-001 | Cache 与 Persistence | 明确分离 |
| JRX-TECH-010-ADR-002 | 缓存分层 | L1 Memory + L2 Disk |
| JRX-TECH-010-ADR-003 | 持久化后端 | 通过 Adapter 接入 |
| JRX-TECH-010-ADR-004 | 缓存身份 | 内容指纹与配置指纹 |
| JRX-TECH-010-ADR-005 | 缓存有效性 | 多维版本校验 |
| JRX-TECH-010-ADR-006 | 缓存淘汰 | 基于预算和可重建性 |
| JRX-TECH-010-ADR-007 | 并发计算 | Single-flight |
| JRX-TECH-010-ADR-008 | 增量分析 | 依赖指纹与失效传播 |
| JRX-TECH-010-ADR-009 | 持久化一致性 | 显式提交状态 |
| JRX-TECH-010-ADR-010 | 崩溃恢复 | 启动恢复协调 |
| JRX-TECH-010-ADR-011 | 资源治理 | 集成 Resource Runtime |
| JRX-TECH-010-ADR-012 | 状态层形态 | 会话级内存存储取代持久化（改判 ADR-002/003/009/010） |

### ADR-012：会话级内存存储取代持久化状态层

**背景**：实现曾在 `classveil-infrastructure` 内提供完整的 SQLite 状态层（项目/任务/结果/
Artifact/Diagnostic 行）、staging+objects 产物文件库与按日轮转的文件日志。它带来两类用户
可见的偏差：桌面端冷启动会读回上一轮的反编译结果并当成当前状态展示；任意一条 CLI 命令
都会在数据目录留下 `classveil.sqlite`、产物目录与日志目录。

**结论**：产品不对外承诺跨会话历史，因此删除该层的实现代码，而不是仅断开调用。当前基线：

1. 组合根 `ApplicationBootstrap::build` 只装配内存适配器（`Memory*` 系列），
   CLI 与 Desktop 共用同一个 `ApplicationContext`，它不持有 store 句柄。
2. 启动过程序零磁盘足迹：不创建目录、不打开数据库、不写日志文件；日志仅控制台（stderr）。
3. 启动恢复步骤取消：无跨进程陈旧状态（Running/Dispatching/Cancelling）可调和，因此不再有
   中断任务标记与恢复决策表。
4. 配置向后兼容：`DatabaseSettings`、`StorageSettings`、`LoggingSettings.file_enabled` 等字段
   仍可被解析（`deny_unknown_fields` 不报错）但不产生效果；`ApplicationPaths.database`/`artifacts`
   仍作为推导路径上报，仅用于诊断与手动导出定位。
5. 不删用户数据：磁盘上已有的 `classveil.sqlite` 与产物对象既不读也不删。
6. 对外契约同步收紧：`doctor` 上报 `store=memory`、`persistent=false`；`config path` 只报
   `data_root`/`config_dir`/`logs`。

**代价**：重启即失忆，无法分页翻历史、无法跨进程引用 artifact_id、无法做增量缓存。ADR-002
（L1+L2 分层）、ADR-003（Adapter 接入持久化后端）、ADR-009（显式提交一致性）、ADR-010（启动
恢复协调）在接线前不再生效。

**重新启用路径**：本规范与 JRX-TECH-011/012 保留为完整设计基线；恢复时按原 Adapter 边界接回，
并必须先解决“界面上哪些数据属于历史、哪些属于本次会话”的展示约束（JRX-TECH-013 §无数据不
画段）与各入口的契约回归测试（`cross_entry_consistency.rs` CE-002 族）。

**证据**：`crates/classveil-infrastructure/tests/bootstrap_tests.rs` BOOT-001（启动不产生任何
文件/目录）、`apps/classveil-cli/tests/cross_entry_consistency.rs` CE-002（重启不携带任务也不
声称携带）、`apps/classveil-cli/tests/cli_integration.rs` CLI-018（任何命令都不留下 store）、
`apps/classveil-desktop/src/bootstrap.rs`（startup 不写数据目录）。

---

## 21. 本规范结论

JRX-TECH-010 建立 Classveil 的缓存与持久化总体架构。

其核心边界如下：

1. Cache 负责提升分析效率。
2. Persistence 负责保存需要长期保留的数据。
3. Artifact Storage 负责管理正式分析产物。
4. Resource Runtime 负责约束缓存和持久化操作的资源消耗。
5. Pipeline Runtime 负责根据缓存有效性决定执行范围。
6. SQLite Adapter 负责实现元数据持久化（未接线：见 ADR-012，当前无数据库后端）。

Classveil 采用 **内容指纹 + 版本校验 + 分层缓存 + 显式持久化提交 + 启动恢复** 的总体策略。

V1 不引入分布式缓存、云端存储或复杂的任意执行状态快照。

**本规范完成后，Classveil 缓存与持久化架构进入技术设计基线。**