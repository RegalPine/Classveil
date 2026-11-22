# Classveil Logging 规范（WF-006）

依据：WF-006《Logging 基础建设实施方案》、JRX-TECH-016。

## 架构约束

- 技术体系：`tracing`（API）+ `tracing-subscriber`（过滤/输出）+ `tracing-appender`（文件轮转）。
- Subscriber 只在应用启动边界（CLI/Desktop main）经 `classveil_infrastructure::init_logging` 初始化一次；重复初始化返回 `AlreadyInitialized`。
- 业务 Crate 只使用 `tracing` 宏与 Span，不依赖 Subscriber/Appender，不配置输出位置。
- Engine 不承担日志初始化职责；日志失败不得导致分析任务失败。
- CLI：业务结果写 stdout；日志写 stderr 或日志文件；JSON 结果不混入日志。

## 初始化接口

```rust
let guard = classveil_infrastructure::init_logging(
    &classveil_infrastructure::LoggingConfig::default(),
)?;
// guard 必须存活至进程结束；drop 时刷新文件缓冲。
```

`LoggingConfig`：`level`（EnvFilter 指令，默认 `info`）、`console_enabled`（默认 true，stderr）、`file_enabled`（默认 false）、`directory`（启用文件输出时必填，由组合根经 Platform 目录解析提供）。

降级策略：日志目录不可写时向 stderr 输出一次简短诊断并继续（仅控制台），不终止应用、不无限重试、不覆盖已有日志。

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

## 文件日志

- 目录：应用数据目录下 `logs/`（经 Platform 目录解析，不硬编码用户主目录）。
- 轮转：按日（`classveil.log.YYYY-MM-DD`）；保留策略初始 7 天起步，后续按负载评估。
- 文件输出使用 non-blocking writer；`LoggingGuard` 管理句柄生命周期。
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