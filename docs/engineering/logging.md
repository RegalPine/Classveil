# Classveil Logging 规范（WF-006）

依据：WF-006《Logging 基础建设实施方案》、JRX-TECH-016。

> 顶注（2026-12-01）：本规范的**控制台部分仍有效**；文件日志部分（`tracing-appender`、
> 按日轮转、`LoggingGuard`）已随 JRX-TECH-010 ADR-012 下线：组合根不再创建 `logs/`
> 目录，运行痕迹不落盘。下文将文件日志标为未接线，保留作为日后启用时的设计基线。

## 架构约束

- 技术体系：`tracing`（API）+ `tracing-subscriber`（过滤/输出）。`tracing-appender`（文件轮转）已移除。
- Subscriber 只在应用启动边界（CLI/Desktop main）经 `classveil_infrastructure::init_logging` 初始化一次；重复初始化返回 `AlreadyInitialized`。
- 业务 Crate 只使用 `tracing` 宏与 Span，不依赖 Subscriber/Appender，不配置输出位置。
- Engine 不承担日志初始化职责；日志失败不得导致分析任务失败。
- CLI：业务结果写 stdout；日志只写 stderr；JSON 结果不混入日志。

## 初始化接口

```rust
classveil_infrastructure::init_logging(
    &classveil_infrastructure::LoggingConfig::default(),
)?;
// 无 guard 需要存活：唯一的输出汇直写 stderr，没有需要 drop 时刷新的缓冲 worker。
```

`LoggingConfig`：`level`（EnvFilter 指令，默认 `info`）、`console_enabled`（默认 true，stderr）。
配置文件里的 `logging.file_enabled` 仍能被解析（仅为向后兼容），但不产生任何效果，也没有
`directory` 字段可填。

降级策略：过滤指令非法时 `init_logging` 返回 `InvalidFilter`（CV-INF-LOG-001），由启动边界作为
配置错误上报；重复初始化返回 `AlreadyInitialized`，组合根将其视为无害。日志失败不得终止应用。

## 日志级别

| 级别 | 用途 | 示例 |
|---|---|---|
| ERROR | 操作失败/重要异常（在决定操作结果的边界记录一次） | Artifact 写入失败 |
| WARN | 可恢复异常/降级 | 某方法源码恢复失败 |
| INFO | 重要业务事件 | 应用启动、任务开始/结束 |
| DEBUG | 执行过程诊断 | Pipeline 阶段切换、缓存命中 |
| TRACE | 细粒度追踪（默认关闭） | 字节码指令处理 |

禁止：每层重复记录同一 ERROR；高频循环（每条指令/每个 CFG 节点/每次类型迭代）记录 INFO；用户取消记录为 ERROR。

## 结构化字段与 Trace Context

统一关联字段（按需出现，不强制全集）：

| 字段 | 说明 |
|---|---|
| event_category | application/operation/task/pipeline/engine/classfile/analysis/artifact/storage/platform/diagnostics |
| operation_id / task_id / pipeline_id | 操作/任务/Pipeline 关联 |
| stage | Pipeline 阶段 |
| artifact_id / component | 产物/组件 |
| error_code | 稳定错误编码（CV-*，不用错误字符串替代） |
| duration_ms | 操作耗时 |

持续操作用 Span 表达：`info_span!("decompile_task", task_id = %id)`；异步任务必须 `.instrument(span)` 传播，同步用 `span.in_scope(...)`。`class_name`/`method_name` 仅在有诊断价值时记录，避免高基数。

## 文件日志（未接线）

以下条目属于未接线的设计基线（ADR-012）：实现代码与 `tracing-appender` 依赖已删除，
运行时不创建 `logs/` 目录、不写日志文件。日后启用时本节仍是目标形态。

- 目录：应用数据目录下 `logs/`（经 Platform 目录解析，不硬编码用户主目录）。
- 轮转：按日（`classveil.log.YYYY-MM-DD`）；保留策略初始 7 天起步，后续按负载评估。
- 文件输出使用 non-blocking writer；句柄生命周期由一个 `LoggingGuard` 类型的返回值管理（已删除）。
- 保留策略不得清理用户显式保存的诊断包。

## 隐私与安全（默认禁止记录）

- Java 源码全文、Class 文件二进制内容、用户文件完整内容。
- 环境变量完整集合、数据库凭证、访问令牌、敏感配置值。
- 未脱敏的个人路径；普通日志优先使用输入标识。
- 不可信输入字符串不得作为日志模板；使用结构化字段，控制换行/控制字符，限制超长字段。

## 错误集成（承接 WF-005）

```rust
tracing::error!(
    error_code = error.code(),
    task_id = %task_id,
    stage = "bytecode_parsing",
    "class parsing failed"
);
```

错误链由诊断边界记录一次；可恢复错误优先 WARN；取消不作为 ERROR。