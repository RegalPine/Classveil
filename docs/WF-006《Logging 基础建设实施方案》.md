# WF-006《Logging 基础建设实施方案》

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：本方案的文件部分已删除：`tracing-appender` 不在依赖树
> 中，无 File Appender、无轮转与归档、无日志目录创建，`init_logging` 不再返回 `LoggingGuard`；
> 日志只输出到控制台（stderr）。“日志保存在应用数据目录”、§9.2 轮转策略与相应验收项均已
> 未接线；级别过滤、Span 关联、stderr/stdout 隔离仍有效（当前基线见 `docs/engineering/logging.md`）。

| 属性 | 内容 |
|---|---|
| 产品 | Classveil |
| 工作包 | WF-006 |
| 所属阶段 | M0 — Engineering Foundation |
| 文档编号 | JRX-M0-WF-006 |
| 优先级 | P0 |
| 前置依赖 | WF-002、WF-004、WF-005 |
| 交付目标 | 建立统一结构化日志与诊断基础 |
| 状态 | Ready |

---

## 1. 实施目标

为 Classveil 建立跨 Crate、跨运行入口的统一日志体系。

需要实现：

1. 统一日志初始化和配置。
2. 统一日志级别和事件分类。
3. 支持结构化日志。
4. 支持 Task ID、Operation ID 和 Pipeline Stage 关联。
5. 支持错误链与日志关联。
6. 支持 CLI 和 Desktop 日志输出。
7. 支持文件日志和控制台日志。
8. 支持日志轮转和容量控制。
9. 建立敏感信息过滤机制。
10. 支持离线环境下的本地诊断。
11. 为后续 Agent Skill 提供可定位的诊断信息。

本工作包只建设日志基础，不实现完整的可观测性平台、分布式追踪平台或远程日志服务。

## 2. 架构原则

### 2.1 基本原则

| 原则 | 要求 |
|---|---|
| Structured Logging | 使用结构化字段，不依赖纯文本解析 |
| Local-first | 日志默认保存在本地 |
| Offline-first | 不依赖远程日志服务 |
| Unified | CLI 和 Desktop 共用日志体系 |
| Context-aware | 日志携带任务和操作上下文 |
| Privacy-aware | 不记录敏感输入内容 |
| Configurable | 支持日志级别与输出目标配置 |
| Low overhead | 不显著影响反编译性能 |
| Non-intrusive | 日志失败不应随意导致核心分析失败 |

### 2.2 技术选型

| 组件 | 技术 | 职责 |
|---|---|---|
| Logging API | `tracing` | 结构化日志事件 |
| Subscriber | `tracing-subscriber` | 日志订阅和过滤 |
| File Appender | `tracing-appender` | 本地日志文件输出 |
| Error Integration | `thiserror` | 错误类型与日志关联 |
| Context | tracing Span | 操作上下文传播 |

依赖必须遵循 WF-004 的 Cargo 依赖治理要求。

### 2.3 总体架构

```mermaid
flowchart TD
    CLI[CLI]
    GUI[Desktop]
    APP[Application Services]
    ENGINE[Core Engine]
    INFRA[Infrastructure]
    PLATFORM[Platform]

    CLI --> APP
    GUI --> APP
    APP --> ENGINE
    APP --> INFRA
    INFRA --> PLATFORM

    CLI --> INIT[Logging Bootstrap]
    GUI --> INIT

    INIT --> FILTER[Level and Filter]
    FILTER --> SUB[Tracing Subscriber]

    APP --> TRACE[Tracing Events]
    ENGINE --> TRACE
    INFRA --> TRACE
    PLATFORM --> TRACE

    TRACE --> SUB
    SUB --> CONSOLE[Console Output]
    SUB --> FILE[File Output]
```

## 3. 日志架构分层

### 3.1 Logging Bootstrap

负责：

- 日志系统初始化。
- Subscriber 创建。
- 日志级别配置。
- 输出目标配置。
- 日志目录准备。
- 日志文件生命周期管理。

初始化由应用入口负责，不由 Core Engine 自行初始化全局 Subscriber。

### 3.2 Logging API

业务 Crate 通过 `tracing` 提供的宏记录事件：

```rust
tracing::info!("analysis started");
tracing::warn!("class metadata incomplete");
tracing::error!("source generation failed");
```

推荐使用结构化字段：

```rust
tracing::info!(
    task_id = %task_id,
    class_count = class_count,
    "class analysis started"
);
```

### 3.3 Logging Output

输出目标分为：

- Console Output
- File Output

GUI 内部日志查看器不属于 M0 必须实现的功能，可以在后续 Product Experience 阶段评估。

## 4. 日志级别规范

统一使用以下级别：

| 级别 | 使用场景 | 示例 |
|---|---|---|
| ERROR | 操作失败或重要异常 | Artifact 写入失败 |
| WARN | 可恢复异常或降级 | 某方法源码恢复失败 |
| INFO | 重要业务操作 | 开始分析 JAR |
| DEBUG | 执行过程诊断 | Pipeline Stage 开始 |
| TRACE | 细粒度内部追踪 | 字节码指令处理 |

### 4.1 ERROR

适用于：

- 当前操作失败。
- 无法继续的分析阶段。
- 持久化失败。
- 应用启动关键组件初始化失败。

不能因为一个错误已经返回，就机械地在每一层重复记录 ERROR。

建议在能够决定操作结果的边界记录一次主要失败事件，底层可以使用 DEBUG 或 TRACE 补充上下文。

### 4.2 WARN

适用于：

- 部分反编译失败。
- 非标准 Class 文件结构。
- 分析能力降级。
- 资源接近限制。
- 非关键配置缺失。

### 4.3 INFO

适用于：

- 应用启动。
- 用户发起分析。
- 分析任务结束。
- 导出任务完成。
- 重要配置变更。

### 4.4 DEBUG

适用于：

- Pipeline 阶段切换。
- Class 解析过程。
- 类型推断过程。
- Artifact 生成过程。
- 缓存命中情况。

### 4.5 TRACE

适用于：

- 字节码指令处理。
- 控制流节点遍历。
- 数据流状态变化。
- IR 转换过程。

TRACE 默认关闭，避免产生大量日志和性能开销。

## 5. 日志事件分类

建议建立统一事件分类。

| 事件类别 | 说明 |
|---|---|
| application | 应用生命周期 |
| operation | 用户操作 |
| task | 后台任务 |
| pipeline | Pipeline 执行 |
| engine | 反编译引擎 |
| classfile | Class 文件处理 |
| analysis | 静态分析 |
| artifact | 结果产物 |
| storage | 数据持久化 |
| platform | 平台操作 |
| diagnostics | 诊断事件 |

事件分类使用结构化字段，不要求创建一个全局巨型枚举。

示例：

```rust
tracing::info!(
    event_category = "task",
    task_id = %task_id,
    operation = "decompile",
    "task started"
);
```

## 6. Trace Context

### 6.1 设计目标

Classveil 的日志必须能够回答：

- 哪个用户操作触发了日志？
- 哪个 Task 产生了问题？
- 哪个 Pipeline 阶段失败？
- 哪个 Class 文件正在处理？
- 哪个方法或字节码位置出现异常？

### 6.2 统一关联字段

| 字段 | 类型 | 说明 |
|---|---|---|
| operation_id | String | 操作标识 |
| task_id | String | 任务标识 |
| pipeline_id | String | Pipeline 标识 |
| stage | String | 执行阶段 |
| artifact_id | String | 产物标识 |
| component | String | 组件名称 |
| error_code | String | 错误编码 |
| duration_ms | u64 | 操作耗时 |

并非所有日志都必须具有全部字段。

### 6.3 Span 设计

推荐使用 Span 表达持续操作。

```rust
use tracing::{info_span, Instrument};

let span = info_span!(
    "decompile_task",
    task_id = %task_id,
    operation_id = %operation_id,
);

async_operation()
    .instrument(span)
    .await?;
```

如果当前任务是同步函数，可以直接使用 `tracing::info_span!` 和 `span.in_scope(...)`。

对于异步任务，必须使用正确的 Instrument 方式传播 Span，不能假设普通线程局部上下文会自动跨异步调度传播。

### 6.4 Pipeline Span

```mermaid
flowchart TD
    T[Decompile Task]
    T --> S1[Class Loading]
    S1 --> S2[Bytecode Parsing]
    S2 --> S3[IR Construction]
    S3 --> S4[Control Flow Analysis]
    S4 --> S5[Semantic Recovery]
    S5 --> S6[Source Generation]
```

每个 Pipeline Stage 可以建立独立 Span。

建议字段：

```text
task_id
pipeline_id
stage
input_id
class_name
method_name
duration_ms
```

`class_name` 和 `method_name` 只在确实有诊断价值时记录，避免产生不必要的高基数日志字段。

## 7. Rust Workspace 依赖配置

在 Workspace 根目录统一声明：

```toml
[workspace.dependencies]
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = [
    "env-filter",
    "fmt",
] }
tracing-appender = "0.2"
```

以上是候选依赖版本范围，实际锁定版本由 Cargo.lock 和依赖治理流程决定。

需要使用文件轮转时，按实际输出策略启用 `tracing-appender`。

业务 Crate：

```toml
[dependencies]
tracing.workspace = true
```

负责初始化的应用入口：

```toml
[dependencies]
tracing-subscriber.workspace = true
tracing-appender.workspace = true
```

原则：

- Core Engine 只需要 Logging API。
- Domain 不应为了记录日志引入复杂的日志配置。
- Subscriber 只允许由应用入口初始化。
- 不允许每个 Crate 自行创建全局 Subscriber。

## 8. 日志初始化模块

### 8.1 建议目录

```text
crates/
├── application/
│   └── src/
│       └── ...
│
├── infrastructure/
│   └── src/
│       └── ...
│
├── platform/
│   └── src/
│       └── ...
│
└── bootstrap/
    └── src/
        └── logging/
            ├── mod.rs
            ├── config.rs
            ├── init.rs
            └── output.rs
```

上述 `bootstrap` 仅为结构示例，正式 Crate 归属必须与 JRX-TECH-002、JRX-TECH-003 已确定的 Workspace 结构一致。不要为了日志模块随意新增 Crate。

### 8.2 配置模型

```rust
#[derive(Debug, Clone)]
pub struct LoggingConfig {
    pub level: String,
    pub console_enabled: bool,
    pub file_enabled: bool,
    pub directory: Option<std::path::PathBuf>,
}
```

后续可增加：

- 文件大小限制。
- 保留文件数量。
- JSON 格式输出。
- 时间格式。
- ANSI 颜色。
- 模块级过滤规则。

M0 不需要实现过度复杂的动态配置系统。

### 8.3 初始化接口

```rust
pub fn init_logging(
    config: &LoggingConfig,
) -> Result<(), LoggingInitError> {
    use tracing_subscriber::{
        fmt,
        layer::SubscriberExt,
        util::SubscriberInitExt,
        EnvFilter,
    };

    let filter = EnvFilter::try_new(&config.level)
        .map_err(|source| LoggingInitError::InvalidFilter {
            source,
        })?;

    let subscriber = tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer());

    subscriber
        .try_init()
        .map_err(|_| LoggingInitError::AlreadyInitialized)?;

    Ok(())
}
```

此代码展示初始化接口和错误处理方向。

正式实现时应根据 Console/File 输出组合选择对应的 Layer，不能在已有 Subscriber 上重复初始化。

## 9. 文件日志设计

### 9.1 日志目录

日志默认写入应用本地数据目录。

目录建议：

```text
Classveil/
└── logs/
    ├── classveil.log
    ├── classveil.2026-11-22.log
    └── diagnostics/
```

实际目录应使用操作系统提供的应用数据目录解析能力，不应直接硬编码用户主目录路径。

### 9.2 轮转策略

建议采用按日期或按大小轮转。

| 配置 | 初始建议 |
|---|---|
| 轮转方式 | Daily |
| 单文件大小 | 后续按实际负载评估 |
| 保留天数 | 7 天起步 |
| 默认级别 | INFO |
| 调试级别 | DEBUG |
| 细粒度级别 | TRACE |

以上是默认策略建议，不是不可变的产品规格。

### 9.3 日志写入失败

日志文件不可写时：

- 不应导致 Core Engine 自动退出。
- 应向 stderr 输出简短诊断。
- 应记录初始化失败状态。
- 不应无限重试。
- 不应覆盖原有日志。

如果日志是某项明确要求的审计交付物，则该操作可以另行定义失败策略；普通诊断日志不应与业务持久化混为一谈。

## 10. CLI 与 Desktop 日志策略

### 10.1 CLI

CLI 支持：

```bash
classveil --log-level info
classveil --log-level debug
classveil --log-level trace
```

可以进一步支持：

```bash
classveil --log-file /path/to/classveil.log
```

路径参数仅作为示例，实际 CLI 参数应遵循 JRX-TECH-014。

CLI 输出要求：

- 正常业务结果写 stdout。
- 日志和诊断写 stderr 或日志文件。
- 不将日志混入机器可读 JSON 输出。
- 错误结果使用稳定错误编码。

### 10.2 Desktop

Desktop：

- 默认记录 INFO。
- 用户可以在设置中调整日志级别。
- 日志文件保存在应用数据目录。
- GUI 交互反馈与后台日志分离。
- 不在 UI 主线程执行高开销日志文件操作。

M0 只需提供日志基础，不要求实现完整日志浏览器。

### 10.3 Agent Skill

Agent Skill 通过 CLI 执行任务。

建议支持：

```bash
classveil --log-level warn
```

Agent 自动化执行时：

- 优先使用稳定的机器可读结果。
- 日志默认写 stderr 或本地文件。
- stdout 只保留约定的结果数据。
- 错误编码应稳定。
- 不向 Agent 输出不必要的环境敏感信息。

## 11. 结构化日志格式

### 11.1 推荐字段

```json
{
  "timestamp": "2026-11-22T10:30:00Z",
  "level": "INFO",
  "target": "classveil_application",
  "event_category": "task",
  "operation_id": "op-example",
  "task_id": "task-example",
  "stage": "bytecode_parsing",
  "message": "class analysis started"
}
```

这是格式示例，不代表必须使用固定字段全集。

### 11.2 JSON 输出

建议将 JSON 日志作为机器诊断模式，而不是强制所有开发输出使用 JSON。

可支持：

- Human-readable Console。
- Structured JSON File。

两种格式应具有一致的核心字段语义。

## 12. 错误体系集成

承接 WF-005。

发生错误时建议记录：

```rust
tracing::error!(
    error_code = "CV-ENG-PAR-001",
    task_id = %task_id,
    stage = "bytecode_parsing",
    class_name = %class_name,
    "class parsing failed"
);
```

要求：

1. 使用错误编码而不是依赖错误字符串。
2. 错误链由诊断边界负责记录。
3. 不在每一层重复记录相同 ERROR。
4. 可恢复错误优先使用 WARN。
5. 用户取消任务不作为 ERROR 记录。
6. 内部错误记录必要上下文，但不泄漏源码。

## 13. 性能与容量治理

### 13.1 性能原则

反编译引擎可能执行大量字节码和数据流分析。

因此：

- TRACE 默认关闭。
- 高频循环不记录 INFO。
- 不在每条指令上构造昂贵字符串。
- 避免不必要的同步文件写入。
- 合理控制 Span 数量。
- 使用结构化字段，减少重复字符串拼接。

### 13.2 高频事件

以下场景默认不产生 INFO：

- 每条字节码指令。
- 每个 CFG 节点访问。
- 每次局部变量更新。
- 每次类型推断迭代。

需要时使用 DEBUG 或 TRACE，并通过模块过滤控制范围。

### 13.3 容量控制

需要具备：

- 日志轮转。
- 历史日志清理。
- 最大保留量。
- 初始化失败降级。
- 文件句柄生命周期管理。

日志保留策略不得清理用户显式保存的诊断包。

## 14. 隐私与安全

### 14.1 默认禁止记录

- Java 源码全文。
- Class 文件二进制内容。
- 用户文件完整内容。
- 环境变量完整集合。
- 数据库凭证。
- 访问令牌。
- 用户主动设置的敏感配置值。

### 14.2 路径处理

日志中的路径应根据场景决定是否展示：

- 普通日志优先使用输入标识。
- 详细诊断可以记录经过策略控制的路径。
- 生成对外诊断包时应支持路径脱敏。
- 不应通过文件名推断或输出不必要的个人信息。

### 14.3 日志注入

对于来自不可信输入的字符串：

- 避免直接作为日志模板。
- 控制换行符和控制字符。
- 使用结构化字段。
- 限制超长字段。
- 不将输入内容拼接成新的日志事件。

## 15. 测试策略

### 15.1 单元测试

- [ ] LoggingConfig 默认值正确。
- [ ] 日志级别解析正确。
- [ ] 非法过滤配置能够返回错误。
- [ ] 错误编码可以写入结构化日志。
- [ ] Trace Context 能够传播。
- [ ] 用户取消任务不会产生 ERROR。
- [ ] 日志字段不包含禁止记录的敏感内容。

### 15.2 集成测试

- [ ] CLI 能够初始化日志。
- [ ] Desktop 启动入口能够初始化日志。
- [ ] 多入口不会重复初始化 Subscriber。
- [ ] 文件日志能够正常写入。
- [ ] 日志输出失败不会导致普通分析任务失败。
- [ ] JSON 日志可被标准 JSON 解析器解析。
- [ ] 日志轮转行为符合配置。

### 15.3 性能测试

重点观察：

- DEBUG 关闭时的开销。
- TRACE 关闭时的开销。
- 高频事件下的吞吐。
- 大型 JAR 分析时的日志体积。
- 文件轮转期间的性能影响。

M0 不需要建立完整性能基准平台，但必须避免明显的日志性能问题。

## 16. 实施顺序

| 顺序 | 任务 | 结果 |
|---|---|---|
| 1 | 确认 Workspace 依赖 | Cargo 配置 |
| 2 | 定义 LoggingConfig | 配置模型 |
| 3 | 建立 Logging Bootstrap | 初始化入口 |
| 4 | 建立 Console Layer | 控制台输出 |
| 5 | 建立 File Layer | 文件日志 |
| 6 | 建立 Trace Context | 操作关联 |
| 7 | 接入 WF-005 错误体系 | 错误诊断 |
| 8 | 接入 CLI | CLI 日志 |
| 9 | 接入 Desktop | Desktop 日志 |
| 10 | 完成测试与安全检查 | 验收报告 |

## 17. 验收标准

### 17.1 架构验收

- [ ] Subscriber 只在应用启动边界初始化。
- [ ] Engine 不承担日志初始化职责。
- [ ] CLI 和 Desktop 使用同一 Logging Bootstrap。
- [ ] 业务 Crate 只依赖必要的日志 API。
- [ ] 不存在各 Crate 独立初始化全局 Subscriber 的情况。

### 17.2 功能验收

- [ ] 支持五级日志。
- [ ] 支持结构化字段。
- [ ] 支持 Console 输出。
- [ ] 支持 File 输出。
- [ ] 支持日志轮转。
- [ ] 支持 Task ID 关联。
- [ ] 支持 Pipeline Stage 关联。
- [ ] 支持错误编码关联。

### 17.3 安全验收

- [ ] 不记录源码全文。
- [ ] 不记录 Class 文件内容。
- [ ] 不记录凭证和令牌。
- [ ] 不可信字符串不会破坏日志格式。
- [ ] 日志失败不会无条件终止分析任务。

### 17.4 工程验收

```bash
cargo check --workspace --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets -- -D warnings
```

## 18. 交付物

| 编号 | 交付物 | 内容 |
|---|---|---|
| D-001 | Logging Architecture | 日志架构 |
| D-002 | Logging Configuration | 日志配置 |
| D-003 | Logging Bootstrap | 日志初始化 |
| D-004 | Console Output | 控制台输出 |
| D-005 | File Output | 文件日志 |
| D-006 | Trace Context | 关联上下文 |
| D-007 | Error Integration | 错误集成 |
| D-008 | Security Policy | 日志安全策略 |
| D-009 | Logging Tests | 日志测试 |

## 19. 完成条件

WF-006 完成后：

1. Classveil 已具备统一日志初始化能力。
2. CLI 与 Desktop 使用一致的日志基础。
3. 日志能够关联任务、操作和执行阶段。
4. 错误编码能够与日志事件关联。
5. 本地日志文件具备基本生命周期管理。
6. 敏感信息保护规则已建立。
7. 日志相关测试通过。

**完成判定：** Classveil 已经具备支持 M1 Java Class Foundation 的基础诊断能力。

---

## 20. 后续工作

下一工作包：

**WF-007《CI 基础流水线实施方案》**

主要内容：

- GitHub Actions 基础流水线。
- Rust Toolchain 安装与固定。
- Workspace 编译检查。
- 单元测试和集成测试。
- Clippy。
- Rustfmt。
- Cargo.lock 一致性检查。
- 依赖安全检查。
- 多平台构建检查。
- CI 失败诊断与质量门禁。