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

### Engine / JVM 语义诊断（M2，CV-SEM-*，JRX-M2-009 §18.2 十二分类，M2 计划冻结决策 6）

复用 M1 ClassDiagnostic 双轨体系：规范违反 → Error；Unsupported/Metadata 缺失 → Warning（不得伪装成非法，不得自动判 Passed/Failed）；致命内部错误 → SemanticError（CV-SEM-ENG-*，From 到 EngineError）。

| 编码 | 含义 |
|---|---|
| CV-SEM-INST-001 | 指令操作数不符合语义约束 |
| CV-SEM-INST-002 | 指令在当前 Class 版本不允许 |
| CV-SEM-INST-003 | 未定义/保留 opcode 进入语义求值 |
| CV-SEM-STACK-001 | 操作数栈下溢 |
| CV-SEM-STACK-002 | 操作数栈溢出（max_stack，按 slot 计量） |
| CV-SEM-STACK-003 | 栈操作 Category 不匹配（dup/swap/pop2） |
| CV-SEM-STACK-004 | 栈值类型不满足指令输入约束 |
| CV-SEM-LOCAL-001 | 局部变量索引越界（max_locals） |
| CV-SEM-LOCAL-002 | 局部变量 load/store 类型不匹配 |
| CV-SEM-LOCAL-003 | 访问不可用/第二槽位局部变量 |
| CV-SEM-LOCAL-004 | 局部变量状态不变量违反（孤立 SecondSlot 等） |
| CV-SEM-FRAME-001 | 初始帧非法（参数 vs max_locals） |
| CV-SEM-FRAME-002 | 帧转换失败 |
| CV-SEM-FRAME-003 | 汇合点帧合并不兼容 |
| CV-SEM-FRAME-004 | 传播预算耗尽，推导不完整（Incomplete） |
| CV-SEM-TYPE-001 | 验证类型不匹配 |
| CV-SEM-TYPE-002 | 合并类型不兼容 |
| CV-SEM-TYPE-003 | Uninitialized 对象分配点身份误用 |
| CV-SEM-CTOR-001 | 未初始化 this 误用 |
| CV-SEM-CTOR-002 | 构造方法调用非法（super/this 规则） |
| CV-SEM-CTOR-003 | 未初始化对象被传递/返回/使用 |
| CV-SEM-INVOKE-001 | 调用 receiver 类型非法 |
| CV-SEM-INVOKE-002 | 调用参数类型/数量不匹配 |
| CV-SEM-INVOKE-003 | invokeinterface 操作数非法（count/zero） |
| CV-SEM-INVOKE-004 | invokedynamic 调用点非法 |
| CV-SEM-FIELD-001 | 字段引用/描述符非法 |
| CV-SEM-FIELD-002 | 字段访问 receiver/值类型不匹配 |
| CV-SEM-HANDLER-001 | 异常处理器入口帧非法 |
| CV-SEM-HANDLER-002 | catch_type 非法 |
| CV-SEM-STACKMAP-001 | StackMap 帧偏移非法（边界/顺序/范围） |
| CV-SEM-STACKMAP-002 | StackMap 帧结构非法（chop/append/容量） |
| CV-SEM-STACKMAP-003 | verification_type_info 非法（CP 索引/Uninitialized 指向非 new） |
| CV-SEM-STACKMAP-004 | 声明帧与推导帧不兼容 |
| CV-SEM-STACKMAP-005 | 版本规则要求的 StackMap 帧缺失 |
| CV-SEM-META-001 | 类层次元数据缺失，关系 Unknown |
| CV-SEM-META-002 | 语义所需常量池引用无法解析 |
| CV-SEM-UNS-001 | 不支持的语义（jsr/ret、旧式类型推断验证） |
| CV-SEM-ENG-001 | SemanticError::InputNotReady（语义输入前置不满足） |
| CV-SEM-ENG-002 | SemanticError::ResourceLimitExceeded（语义资源预算耗尽） |

SemanticError 其余变体与诊断码同表映射（StackUnderflow→STACK-001、StackOverflow→STACK-002、StackCategoryMismatch→STACK-003、StackTypeMismatch→STACK-004、LocalIndexOutOfRange→LOCAL-001、LocalTypeMismatch→LOCAL-002、UnusableLocal→LOCAL-003、LocalInvariantViolation→LOCAL-004、TypeMismatch→TYPE-001、InvalidOperand→INST-001、VersionConstraint→INST-002、UndefinedOpcode→INST-003、InvalidFrame→FRAME-001、StackMapOffset→STACKMAP-001、StackMapStructure→STACKMAP-002、StackMapType→STACKMAP-003、StackMapMismatch→STACKMAP-004、StackMapMissing→STACKMAP-005、Unsupported→UNS-001、MetadataMissing→META-001）。

### Engine / IR & Analysis 诊断（M3，CV-ANL-*，JRX-M3-001 §13 分类，M3 计划冻结决策 3）

复用统一 ClassDiagnostic 双轨体系：结构/不变量违反 → Error；能力边界/元数据缺失 → Warning（不得伪装成非法或自动 Complete）；致命内部错误 → AnalysisError（CV-ANL-INT-*，From 到 EngineError）。诊断定位经 code_offset（字节码偏移）+ context（stage/method/block）。

| 编码 | 含义 |
|---|---|
| CV-ANL-CFG-001 | 非法控制流目标（非指令边界/越界） |
| CV-ANL-CFG-002 | 块划分不变量违反 |
| CV-ANL-CFG-003 | handler 保护区间不变量违反 |
| CV-ANL-CFG-004 | 异常边构建失败 |
| CV-ANL-DOM-001 | 支配关系不变量违反 |
| CV-ANL-DOM-002 | Post-Dominance 不可判定（无正常出口） |
| CV-ANL-LOOP-001 | 检测到不可归约控制流 |
| CV-ANL-LOOP-002 | 循环结构不变量违反 |
| CV-ANL-IR-001 | IR 结构非法（悬空引用/坏形态） |
| CV-ANL-LIFT-001 | 指令无法安全提升 |
| CV-ANL-LIFT-002 | 不支持的提升语义（jsr/ret） |
| CV-ANL-SSA-001 | SSA 构建失败 |
| CV-ANL-SSA-002 | Phi 放置不变量违反 |
| CV-ANL-DEFUSE-001 | Def-Use 链不变量违反 |
| CV-ANL-DF-001 | 定点分析未在预算内收敛 |
| CV-ANL-DF-002 | 格运算约束违反 |
| CV-ANL-TYPE-001 | 类型信息无法可靠传播 |
| CV-ANL-TYPE-002 | 类型结论置信度不足 |
| CV-ANL-ORCH-001 | 阶段失败，下游隔离 |
| CV-ANL-ORCH-002 | 阶段依赖顺序错误 |
| CV-ANL-RES-001 | 分析资源预算耗尽（保留 Partial） |
| CV-ANL-CANCEL-001 | 阶段边界取消 |
| CV-ANL-INT-001 | 内部一致性错误（绝不应触发） |

AnalysisError 变体与诊断码同表映射（InputNotReady→ORCH-002、ResourceLimitExceeded→RES-001、Cancelled→CANCEL-001、Unsupported→LIFT-002、MetadataMissing→TYPE-001、InvalidControlFlowTarget→CFG-001、InvariantViolation→CFG-002、NonConvergence→DF-001、Internal→INT-001）。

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