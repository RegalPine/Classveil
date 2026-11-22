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

### Engine / Class 文件解析（M1，classfile::error::ClassParseError）

| 编码 | 变体 | 含义 |
|---|---|---|
| CV-ENG-FMT-001 | ClassParseError::InvalidMagic | Magic Number 非 0xCAFEBABE（与 EngineError::InvalidClassFile 同码） |
| CV-ENG-BIN-001 | ClassParseError::TruncatedInput | 输入提前结束（携带 offset/expected/remaining/context） |
| CV-ENG-BIN-002 | ClassParseError::OffsetOverflow | 偏移计算溢出 |
| CV-ENG-VER-001 | ClassParseError::UnsupportedVersion | 版本超出支持范围（识别 45–70，支持 45–69） |
| CV-ENG-VER-002 | ClassParseError::InvalidMinorVersion | major ≥ 56 时 minor 非 0/65535 |
| CV-ENG-CP-001 | ClassParseError::InvalidConstantPoolTag | 未知/保留常量池 Tag |
| CV-ENG-CP-002 | ClassParseError::InvalidModifiedUtf8 | 非法 Modified UTF-8 |
| CV-ENG-CP-003 | ClassParseError::ConstantPoolVersionGate | 常量 Tag 违反版本门 |
| CV-ENG-CLS-008 | ClassParseError::InvalidDescriptor | 字段/方法描述符语法非法（JRX-M1-005） |
| CV-ENG-ATT-001 | ClassParseError::AttributeParseFailed | 已知 Attribute 解析失败/区域未完整消费/名称索引非法 |
| CV-ENG-CODE-001 | ClassParseError::CodeParseFailed | Code 结构非法（长度/异常表边界） |
| CV-ENG-INS-001 | ClassParseError::InstructionDecodeFailed | 指令解码失败（未定义 opcode/截断/非法 wide/版本门） |
| CV-ENG-RES-001 | ClassParseError::ResourceLimitExceeded | 解析预算超限（与 EngineError 同码） |
| CV-ENG-PAR-001 | ClassParseError::InvalidStructure | 一般结构失败/strict 模式拒绝 |

### Engine / 结构校验诊断（M1，CV-VAL-*，JRX-M1-008 §14.2 冻结表）

诊断为非致命结构化发现（ClassDiagnostic），与致命错误双轨并行。

| 编码 | 含义 |
|---|---|
| CV-VAL-BIN-001 | 非法二进制区域（含结构后 trailing bytes） |
| CV-VAL-BIN-002 | 长度不一致 |
| CV-VAL-BIN-003 | 偏移溢出 |
| CV-VAL-CP-001 | 常量池索引越界/不可用槽位 |
| CV-VAL-CP-002 | 常量池 Entry 类型不符合引用角色/ConstantValue 类型不匹配 |
| CV-VAL-CP-003 | 常量池交叉引用无效 |
| CV-VAL-CP-004 | Bootstrap Method 引用无效 |
| CV-VAL-CLS-001 | this_class 非法 |
| CV-VAL-CLS-002 | super_class 非法 |
| CV-VAL-CLS-003 | 接口引用非法 |
| CV-VAL-CLS-004 | 访问标志非法（类/字段/方法组合约束） |
| CV-VAL-FLD-001 | 字段名非法 |
| CV-VAL-FLD-002 | 字段描述符非法 |
| CV-VAL-MTH-001 | 方法描述符非法 |
| CV-VAL-MTH-002 | Code Attribute 存在性非法 |
| CV-VAL-ATT-001 | Attribute Owner 不匹配 |
| CV-VAL-ATT-002 | Attribute 重复 |
| CV-VAL-ATT-003 | Attribute 版本不适用 |
| CV-VAL-CODE-001 | Code 结构非法 |
| CV-VAL-CODE-002 | 指令边界非法（含 StackMapTable/调试表 pc 越界） |
| CV-VAL-CODE-003 | 分支目标非法 |
| CV-VAL-CODE-004 | 异常表非法 |
| CV-VAL-VER-001 | 不支持的 Class 版本 |
| CV-VAL-VER-002 | 版本/特性组合非法（含 Preview 警告） |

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