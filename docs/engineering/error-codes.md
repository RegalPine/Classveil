# Classveil 错误编码登记目录（Error Code Registry）

依据：WF-005 §4、JRX-M0-ACCEPT-001 §5.1。编码格式 `CV-{LAYER}-{CATEGORY}-{NUMBER}`。
编码一经发布不得因 Rust 类型重命名而变化；新增编码必须在本目录登记，避免重复分配。

落点约定：各层错误类型在所属 Crate 的 `error.rs` 中定义并暴露 `code()`；
因 Engine 与 Domain 互相独立（JRX-TECH-003），不设跨层共享错误 Crate，本目录为唯一集中登记表。
包装型变体（如 `ApplicationError::Engine`）保留底层原始编码。

## Domain（classveil-domain）

| 编码 | 变体 | 含义 |
|---|---|---|
| CV-DOM-VAL-001 | DomainError::ValidationFailed | 领域输入/不变量校验失败 |
| CV-DOM-STA-001 | DomainError::InvalidState | 领域对象状态非法 |

## Engine（classveil-engine）

| 编码 | 变体 | 含义 |
|---|---|---|
| CV-ENG-FMT-001 | EngineError::InvalidClassFile | 非法 Java Class 文件 |
| CV-ENG-PAR-001 | EngineError::ClassFileParseFailed | Class 结构解析失败 |
| CV-ENG-PAR-002 | EngineError::BytecodeParseFailed | 字节码解码失败 |
| CV-ENG-SEM-001 | EngineError::SemanticRecoveryFailed | JVM 语义/源码恢复失败 |
| CV-ENG-RES-001 | EngineError::ResourceLimitExceeded | 资源预算超限 |
| CV-ENG-CAN-001 | EngineError::Cancelled | 引擎操作被取消 |

## Application（classveil-application）

| 编码 | 变体 | 含义 |
|---|---|---|
| CV-APP-OPS-001 | ApplicationError::OperationFailed | 应用操作失败 |
| CV-APP-OPS-002 | ApplicationError::Cancelled | 用户取消 |
| CV-APP-OPS-003 | ApplicationError::TimedOut | 操作超时 |
| CV-APP-PRT-001 | ApplicationError::PortFailed | 外部能力 Port 失败（保留擦除源链） |
| （委托） | ApplicationError::Domain / Engine | 保留底层原始编码 |

## Infrastructure（classveil-infrastructure）

| 编码 | 变体 | 含义 |
|---|---|---|
| CV-INF-STO-001 | InfrastructureError::StorageFailed | 存储操作失败 |
| CV-INF-STO-002 | InfrastructureError::PersistenceFailed | 持久化操作失败 |
| CV-INF-RES-001 | InfrastructureError::ResourceUnavailable | 外部资源不可用 |
| CV-INF-LOG-001 | LoggingInitError::InvalidFilter | 日志过滤指令非法 |
| CV-INF-LOG-002 | LoggingInitError::AlreadyInitialized | 日志重复初始化 |
| CV-INF-LOG-003 | LoggingInitError::DirectoryMissing | 文件日志缺少目录配置 |
| （委托） | InfrastructureError::Platform | 保留 Platform 原始编码 |

## Platform（classveil-platform）

| 编码 | 变体 | 含义 |
|---|---|---|
| CV-PLT-DIR-001 | PlatformError::DirectoryUnavailable | 应用目录不可解析 |
| CV-PLT-DIR-002 | PlatformError::DirectoryCreationFailed | 目录创建失败（保留 io source） |
| CV-PLT-FS-001 | PlatformError::MetadataFailed | 文件元数据访问失败 |
| CV-PLT-FS-002 | PlatformError::FileSystemFailed | 文件系统操作失败 |
| CV-PLT-SYS-001 | PlatformError::UnsupportedCapability | 平台能力不支持 |

## Presentation（预留，M5 CLI/Desktop 集成时登记）

| 编码 | 含义 |
|---|---|
| CV-CLI-ARG-001 | CLI 参数错误（预留） |

## 传播与呈现规则

- 传播方向：Platform → Infrastructure → Application → Presentation；Domain/Engine → Application。
- 跨层转换必须保留 `#[source]` 错误链；禁止字符串化丢失类型。
- 取消（Cancelled）与超时（TimedOut）独立语义，不作为 Internal 错误。
- 用户呈现经 `ApplicationError::to_user_facing()` 统一映射；内部细节只进结构化诊断日志。
- 不可信输入失败必须返回结构化错误，禁止 panic/unwrap 路径。