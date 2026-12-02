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

### Engine / Source Recovery 诊断（M4，CV-RCV-*，JRX-M4-011 §17 阶段分类，M4 计划冻结决策 3）

复用统一双轨体系：结构/不变量违反 → Error；能力边界、信息缺失、保守降级 → Warning（Approximate/Partial 绝不可伪装 Complete，Validator 只报告不静默修复）；状态转译、取消等仅记录 → Info。致命内部一致性错误走 `RecoveryError`（`recovery::error`，经 `From` 到 `EngineError`，映射见本节末段）。诊断定位字段分离：`method`（`Class.name:descriptor`）/ `ast_node` / `bytecode_offset`，另携 `status`（状态审计）与 `source_code`（上游码追溯）。

`RecoveryStage` 十一阶段 tag：`adapt` `expr` `stmt` `ctrl` `exc` `var` `ast` `gen` `qual` `orch` `can`。`CV-RCV-MDL-*` 不属管线阶段（模型一致性，JRX-M4-002 §15），其 stage 按类别归口：Identity/Type/Declaration/Provenance/Uncertainty→`adapt`，Expression→`expr`，Statement→`stmt`，Scope/Control→`ctrl`。

上游（M1 CV-VAL-*、M2 CV-SEM-*、M3 CV-ANL-*）发现经 `translate_diagnostic` 进入恢复轨道时**保留原始编码**于 `code` 与 `source_code`（契约 §8，M4 不得私改上游码语义），因此这些码不在本表重复分配。

`启用` 列标注首个实际产出该码的 M4 提交；`预留` 表示编码位已冻结分配、当前无产出点（M4 后续提交接入，不另起新码）。

| 编码 | 含义 | 启用 |
|---|---|---|
| CV-RCV-ADAPT-001 | 恢复所需 M3 产物缺失 | M4-A |
| CV-RCV-ADAPT-002 | M3 分析方法失败，拒绝恢复方法体 | M4-A |
| CV-RCV-ADAPT-003 | M3 报告不支持语义，方法体整体降级 | M4-A |
| CV-RCV-ADAPT-004 | 类型结论低于 exact 置信度（输出不确定性注释） | 预留（M4-F/M4-H） |
| CV-RCV-ADAPT-005 | 上游发现/M3 状态已转译进恢复轨道 | M4-A |
| CV-RCV-ADAPT-006 | 泛型签名文本无法静态解析（原文保留） | M4-A |
| CV-RCV-ADAPT-007 | 内部类/nest 成员归属证据不一致 | M4-A |
| CV-RCV-ADAPT-008 | 恢复输入非法或元数据自相矛盾 | M4-A |
| CV-RCV-EXPR-001 | 该值的表达式图无法构建 | M4-B |
| CV-RCV-EXPR-002 | 表达式深度预算耗尽 | M4-B |
| CV-RCV-EXPR-003 | 检测到表达式环，恢复停止 | M4-B |
| CV-RCV-EXPR-004 | 为保持求值语义拒绝内联 | M4-B |
| CV-RCV-EXPR-005 | 保守插入括号 | M4-B |
| CV-RCV-EXPR-006 | 类型转换按近似恢复 | M4-B |
| CV-RCV-EXPR-007 | 字符串拼接模式未识别 | M4-B |
| CV-RCV-EXPR-008 | lambda/方法引用模式未识别 | M4-B |
| CV-RCV-EXPR-009 | 未知 invokedynamic 调用点保留动态表示 | M4-B |
| CV-RCV-EXPR-010 | 存在副作用，拒绝恢复条件表达式 | M4-B |
| CV-RCV-STMT-001 | IR 序列无法转换为语句 | M4-C |
| CV-RCV-STMT-002 | 语句顺序无法确立 | M4-C |
| CV-RCV-STMT-003 | 复合赋值不可证明安全 | M4-C |
| CV-RCV-STMT-004 | 声明放置被推迟或降级 | M4-C |
| CV-RCV-STMT-005 | 按策略保留合成语句 | M4-C |
| CV-RCV-STMT-006 | 语句数量预算耗尽 | M4-C |
| CV-RCV-STMT-007 | 规范化规则前置条件不满足 | M4-C |
| CV-RCV-STMT-008 | 拒绝删除不可达/悬空语句 | M4-C |
| CV-RCV-CTRL-001 | 区域无法结构化 | M4-D |
| CV-RCV-CTRL-002 | 不可归约区域以标签降级 | M4-D |
| CV-RCV-CTRL-003 | 不可归约区域保留非结构形态 | M4-D |
| CV-RCV-CTRL-004 | 循环形态降级为较弱构造 | M4-D |
| CV-RCV-CTRL-005 | switch 分组无法重建 | M4-D |
| CV-RCV-CTRL-006 | break/continue 目标需要标签 | M4-D |
| CV-RCV-CTRL-007 | break/continue 目标无法解析 | M4-D |
| CV-RCV-CTRL-008 | 短路条件模式未识别 | M4-D |
| CV-RCV-CTRL-009 | Edge Coverage 存在未归属 CFG 边 | M4-D |
| CV-RCV-CTRL-010 | Region 深度预算耗尽 | M4-D |
| CV-RCV-CTRL-011 | Region 数量预算耗尽 | M4-D |
| CV-RCV-EXC-001 | 保护区间无法关联 handler | M4-E |
| CV-RCV-EXC-002 | handler 顺序为近似 | M4-E |
| CV-RCV-EXC-003 | finally 清理仅近似合并 | M4-E |
| CV-RCV-EXC-004 | finally 清理保留为显式重复结构 | M4-E |
| CV-RCV-EXC-005 | try-with-resources 模式未识别 | M4-E |
| CV-RCV-EXC-006 | 抑制（addSuppressed）语义不可证 | M4-E |
| CV-RCV-EXC-007 | synchronized 非全退出路径可证 | M4-E |
| CV-RCV-EXC-008 | legacy jsr 型 finally 不支持 | M4-E |
| CV-RCV-EXC-009 | 异常变量绑定未解析 | M4-E |
| CV-RCV-EXC-010 | 重抛与包装抛出不可区分 | M4-E |
| CV-RCV-EXC-011 | handler 区域数量预算耗尽 | M4-E |
| CV-RCV-EXC-012 | 异常结构校验失败 | M4-E |
| CV-RCV-VAR-001 | 变量身份无法确立 | M4-F |
| CV-RCV-VAR-002 | 槽生命周期跨区域歧义 | M4-F |
| CV-RCV-VAR-003 | 变量名确定性合成 | M4-F |
| CV-RCV-VAR-004 | 变量名冲突已消解 | M4-F |
| CV-RCV-VAR-005 | 变量类型保持 Unknown（不猜测） | M4-F |
| CV-RCV-VAR-006 | Scope 边界近似 | M4-F |
| CV-RCV-VAR-007 | 声明放置近似 | M4-F |
| CV-RCV-VAR-008 | definite assignment 不可证 | M4-F |
| CV-RCV-VAR-009 | 参数名恢复降级 | M4-F |
| CV-RCV-VAR-010 | 调试元数据与分析事实冲突 | M4-F |
| CV-RCV-VAR-011 | 变量引用超出任何可恢复 scope | M4-F |
| CV-RCV-AST-001 | 语义节点无法以 AST 表示 | M4-G |
| CV-RCV-AST-002 | AST 引用完整性违反 | M4-G |
| CV-RCV-AST-003 | AST 节点预算耗尽 | M4-G |
| CV-RCV-AST-004 | AST 不变量违反 | M4-A（仅 `RecoveryError`）/ M4-G |
| CV-RCV-AST-005 | 特性对选定目标版本非法 | M4-G |
| CV-RCV-AST-006 | Scope 绑定无法附加到节点 | M4-G |
| CV-RCV-AST-007 | provenance 多对多约束违反 | M4-G |
| CV-RCV-GEN-001 | 单单元源码生成失败 | M4-H |
| CV-RCV-GEN-002 | 输出行数预算耗尽 | M4-H |
| CV-RCV-GEN-003 | import 解析降级（通配或限定名） | M4-H |
| CV-RCV-GEN-004 | 生成源码命名冲突 | M4-H |
| CV-RCV-GEN-005 | Partial 策略应用于失败成员 | M4-H |
| CV-RCV-GEN-006 | 目标版本门禁生效，语法降级 | M4-H |
| CV-RCV-GEN-007 | 生成源码映射条目缺失 | M4-H |
| CV-RCV-QUAL-001 | 质量维度不可评价（记 None，不作 0 分） | M4-I |
| CV-RCV-QUAL-002 | Semantic Gate 违反（已证语义错误） | M4-I |
| CV-RCV-QUAL-003 | 质量证据不完整 | M4-I |
| CV-RCV-QUAL-004 | 结构保真度低于接受阈值 | M4-I |
| CV-RCV-QUAL-005 | 可编译性验证失败或不可用 | M4-I |
| CV-RCV-ORCH-001 | 恢复阶段依赖未满足 | M4-J |
| CV-RCV-ORCH-002 | 结果聚合规则违反 | M4-J |
| CV-RCV-ORCH-003 | 单方法失败已隔离于类结果 | M4-J |
| CV-RCV-ORCH-004 | 请求范围内无可恢复对象 | M4-J |
| CV-RCV-ORCH-005 | 任务状态迁移非法 | M4-J |
| CV-RCV-ORCH-006 | 非 Complete 类结果无阶段级诊断，聚合补充引用近似内容 | M4-J |
| CV-RCV-RES-001 | 恢复资源预算耗尽（保留 Partial） | M4-A（仅 `RecoveryError`）/ M4-B…M4-J |
| CV-RCV-CAN-001 | 阶段边界取消 | M4-A |
| CV-RCV-INT-001 | 内部一致性错误（绝不应触发） | M4-A（仅 `RecoveryError`） |
| CV-RCV-MDL-001 | 模型 Identity 完整性违反 | M4-A |
| CV-RCV-MDL-002 | 模型 Type 完整性违反 | M4-A |
| CV-RCV-MDL-003 | 模型 Declaration 完整性违反 | M4-A |
| CV-RCV-MDL-004 | 模型 Expression 完整性违反 | M4-A |
| CV-RCV-MDL-005 | 模型 Statement 完整性违反 | M4-A |
| CV-RCV-MDL-006 | 模型 Scope 完整性违反 | M4-A |
| CV-RCV-MDL-007 | 模型 Control 完整性违反 | M4-A |
| CV-RCV-MDL-008 | 模型 provenance 信息缺失 | M4-A |
| CV-RCV-MDL-009 | 不确定性未向父节点传播 | M4-A |

RecoveryError 变体与诊断码同表映射（InputNotReady→ADAPT-008、ResourceLimitExceeded→RES-001、Cancelled→CAN-001、Unsupported→ADAPT-003、InvariantViolation→AST-004、ArtifactMissing→ADAPT-001、Internal→INT-001）。

## Application（classveil-application）

| 编码 | 变体 | 含义 |
|---|---|---|
| CV-APP-OPS-001 | ApplicationError::OperationFailed | 应用操作失败 |
| CV-APP-OPS-002 | ApplicationError::Cancelled | 用户取消 |
| CV-APP-OPS-003 | ApplicationError::TimedOut | 操作超时 |
| CV-APP-PRT-001 | ApplicationError::PortFailed | 外部能力 Port 失败（保留擦除源链） |
| CV-APP-VAL-001 | ApplicationError::Validation | 请求校验失败 |
| CV-APP-NOT-001 | ApplicationError::NotFound | 实体不存在 |
| CV-APP-CNF-001 | ApplicationError::Conflict | 状态冲突 |
| CV-APP-REPO-001 | ApplicationError::Repository | 仓储 Port 失败（会话内内存存储，无落盘路径） |
| CV-APP-STO-001 | ApplicationError::Storage | Artifact 存储失败 |
| CV-APP-RUN-001 | ApplicationError::Runtime | 运行时不可用/队列满 |
| CV-APP-RES-001 | ApplicationError::ResourceLimited | 资源限制触发 |
| CV-APP-INT-001 | ApplicationError::Internal | 未分类内部错误 |
| CV-APP-PIPE-001 | PlanError::MissingDependency | Pipeline Stage 依赖不存在的 Stage |
| CV-APP-PIPE-002 | PlanError::DuplicateStage | Pipeline Stage 标识重复 |
| CV-APP-PIPE-003 | PlanError::Cycle | Pipeline Stage 依赖存在环 |
| CV-APP-PIPE-004 | PlanError::Empty | Pipeline Definition 未声明任何 Stage |
| CV-APP-TASK-001 | TaskTransitionError | 非法任务状态转换（状态机拒绝） |
| CV-APP-RSLT-001 | ResultMappingError::Invalid | PipelineResult→TaskResultSnapshot 映射失败（缺少可恢复身份或空类结果被伪装为成功，拒绝伪造完整结果） |
| CV-APP-ART-001 | TransitionError | Artifact 非法生命周期转换（§4.2 状态图拒绝，如 Available→Staging） |
| CV-APP-DIA-001 | ApplicationError::Validation（diagnostics normalize） | Diagnostic message 为空被拒绝写入（§15.2，不伪造可用诊断） |
| CV-APP-DIA-002 | ApplicationError::Validation（DisplayName） | Diagnostic 报告导出显示名非法（§17.2） |
| CV-APP-CFG-001 | ConfigError::Io | 配置文件读取失败 |
| CV-APP-CFG-002 | ConfigError::Parse | 配置文件格式非法 |
| CV-APP-CFG-003 | ConfigError::Invalid | 配置校验失败（不静默回退默认） |
| CV-APP-PTH-001 | PathError::RootNotAbsolute | 应用根路径非绝对/为空 |
| CV-APP-PTH-002 | PathError::Outside | 路径越界（穿越防护） |
| （委托） | ApplicationError::Domain / Engine | 保留底层原始编码 |

## Infrastructure（classveil-infrastructure）

下表 `撤销` 行是已删除的持久化实现留下的编码（ADR-012：状态层改为会话级内存存储，
SQLite / 产物文件库 / 文件日志的实现代码已从 `classveil-infrastructure` 移除）。
按本目录首节的分配规则，编码保留登记、不再重新分配，也不会被任何代码返回。

| 编码 | 变体 | 含义 |
|---|---|---|
| CV-INF-STO-001 | InfrastructureError::StorageFailed | 存储操作失败 |
| ~~CV-INF-STO-002~~ | ~~InfrastructureError::PersistenceFailed~~ | 撤销：无持久化实现（ADR-012） |
| CV-INF-RES-001 | InfrastructureError::ResourceUnavailable | 外部资源不可用 |
| CV-INF-LOG-001 | LoggingInitError::InvalidFilter | 日志过滤指令非法 |
| CV-INF-LOG-002 | LoggingInitError::AlreadyInitialized | 日志重复初始化 |
| ~~CV-INF-LOG-003~~ | ~~LoggingInitError::DirectoryMissing~~ | 撤销：无文件日志汇（ADR-012） |
| ~~CV-INF-DB-001~~ | ~~DatabaseError::Open~~ | 撤销：不打开数据库（ADR-012） |
| ~~CV-INF-DB-002~~ | ~~DatabaseError::Migrate~~ | 撤销：无数据库迁移（ADR-012） |
| ~~CV-INF-ART-001~~ | ~~ArtifactError::Prepare~~ | 撤销：无 staging/objects 目录布局（ADR-012） |
| ~~CV-INF-ART-002~~ | ~~ArtifactError::Io~~ | 撤销：产物字节只在进程内存中（ADR-012） |
| ~~CV-INF-ART-003~~ | ~~ArtifactError::StagingMissing~~ | 撤销：无 staging 文件（ADR-012） |
| ~~CV-INF-ART-004~~ | ~~ArtifactError::Rename~~ | 撤销：无原子 rename（ADR-012） |
| ~~CV-INF-ART-005~~ | ~~SqliteArtifactError::VersionConflict~~ | 撤销：无 Artifact 行与乐观锁（ADR-012） |
| ~~CV-INF-ART-006~~ | ~~SqliteArtifactError::Decode~~ | 撤销：无 Artifact 列解码（ADR-012） |
| ~~CV-INF-ART-007~~ | ~~SqliteArtifactError::Missing~~ | 撤销：无 Artifact 行（ADR-012） |
| ~~CV-INF-DIA-002~~ | ~~SqliteDiagnosticError::VersionConflict~~ | 撤销：无 Diagnostic 行与乐观锁（ADR-012） |
| ~~CV-INF-DIA-003~~ | ~~SqliteDiagnosticError::Decode~~ | 撤销：无 Diagnostic 列解码（ADR-012） |
| CV-INF-RUN-001 | RuntimeError::NotRunning | 任务运行时未启动/已关闭 |
| ~~CV-INF-TASK-001~~ | ~~TaskError::Encode~~ | 撤销：任务字段不再编码入库（ADR-012） |
| ~~CV-INF-TASK-002~~ | ~~TaskError::Decode~~ | 撤销：任务字段不再从库解码（ADR-012） |
| ~~CV-INF-TASK-003~~ | ~~启动恢复中断标记~~ | 撤销：无跨进程陈旧状态可恢复（ADR-012） |
| ~~CV-INF-RSLT-001~~ | ~~ResultError::Encode~~ | 撤销：结果表不存在（ADR-012） |
| ~~CV-INF-RSLT-002~~ | ~~ResultError::Decode~~ | 撤销：结果表不存在（ADR-012） |
| ~~CV-INF-RSLT-003~~ | ~~ResultError::Association~~ | 撤销：结果关联写入即内存引用（ADR-012） |
| CV-INF-BOOT-001 | BootstrapError::ServiceAssembly | 应用服务装配失败（未达 Ready） |
| CV-INF-INP-DETECT | InputDiagnostic（输入类型识别） | 内容与扩展名不符/无法识别（警告） |
| CV-INF-INP-MAGIC | InputDiagnostic（Class 魔数） | 目录扫描中非 CAFEBABE 文件（警告，拒收） |
| CV-INF-INP-SEC | InputDiagnostic（容器安全） | ZIP Slip/加密/符号链接/超大小/压缩比超限（拒收） |
| CV-INF-INP-DUP | InputDiagnostic（重复 Entry） | 归档内重复名称，保留独立身份（警告） |
| CV-INF-INP-DIR | InputDiagnostic（目录扫描） | 目录/条目读取错误，单文件错误不中断扫描（警告） |
| CV-INF-INP-SIZE | InputDiagnostic（文件大小） | 单个 Class 超过上限（警告，拒收） |
| （委托） | BootstrapError::{Configuration,PathResolution,Platform,Logging,Runtime} | 保留各阶段底层编码（`Database`/`ArtifactStorage`/`Recovery` 三变体随 ADR-012 撤销） |
| （委托） | InfrastructureError::Platform | 保留 Platform 原始编码 |

## Platform（classveil-platform）

| 编码 | 变体 | 含义 |
|---|---|---|
| CV-PLT-DIR-001 | PlatformError::DirectoryUnavailable | 应用目录不可解析 |
| CV-PLT-DIR-002 | PlatformError::DirectoryCreationFailed | 目录创建失败（保留 io source） |
| CV-PLT-FS-001 | PlatformError::MetadataFailed | 文件元数据访问失败 |
| CV-PLT-FS-002 | PlatformError::FileSystemFailed | 文件系统操作失败 |
| CV-PLT-SYS-001 | PlatformError::UnsupportedCapability | 平台能力不支持 |

## Presentation（classveil-cli / classveil-desktop）

CLI 不伪造业务编码：`ApplicationError` 经 `CliError::from_app` 保留原始 `CV-APP-*`/`CV-INF-*` 编码，仅额外解析出进程 Exit Code（§15.1）。参数缺失/非法枚举由 clap 解析器直接拒绝（Exit Code 2，无业务编码）。

| 编码 | 含义 |
|---|---|
| CV-CLI-ARG-001 | CLI 参数错误（保留：仅当需要 CLI 专有业务码时启用；当前解析期错误由 clap 直接返回 Exit 2） |
| CV-CLI-SKL-001 | `skill` 载荷不可用：`--source` 指向的目录或搜索到的候选根不含 `SKILL.md`（Exit 3） |
| CV-CLI-SKL-002 | `skill` 写入或 provenance 记录失败：目录创建、复制、删除、marker 落盘出错（Exit 5） |
| CV-CLI-SKL-003 | `skill` 目标被拒：安装遇到用户自定义文件差异（JRX-TECH-015 §16.4），或卸载无 marker 可证明（Exit 1） |
| CV-CLI-SKL-004 | `skill` 无目标：`--agent`/`--scope` 推不出任何目录，且未给 `--dir`（Exit 2） |

`skill` 是 context-free 命令（不启动 ApplicationBootstrap、不创建数据根），因此 `CV-CLI-SKL-*` 由 CLI 自身产生，不映射任何 `ApplicationError` 变体；失败信封的 `data` 为 `null`，原因写在 `error.code`/`error.message`。

### CLI Exit Code 契约（`contracts/cli-contract-v1.md` §5 冻结，发布后语义稳定）

下表按契约 v1 的编号列出。JRX-M5-WF-109 §15.1 早期草案曾把 3/4 命名为
Configuration/Input、把 5–11 记为 Task 语义，`error.rs::exit` 与契约 v1 均已冻结为
下列名称，实现基线以代码为准（`apps/classveil-cli/src/error.rs`）。

| Code | 名称 | 触发条件 |
|---|---|---|
| 0 | SUCCESS | 命令成功，或流程完整且用户接受部分结果（JSON `status=partial`） |
| 1 | GENERAL_ERROR | `Conflict` / `OperationFailed` / `PortFailed` 等通用错误；`CV-CLI-SKL-003`（§16.4 冲突、卸载拒收） |
| 2 | ARGUMENT_ERROR | `Validation`；clap 参数解析失败、非法枚举值；`CV-CLI-SKL-004` |
| 3 | INPUT_ERROR | `Domain`；输入路径不存在（`CV-APP-NOT-001`）；`CV-CLI-SKL-001`（Skill 载荷缺失） |
| 4 | CONFIGURATION_ERROR | BootstrapError 含 `CFG` 编码（`CV-APP-CFG-*`/`CV-INF-CFG`） |
| 5 | STORAGE_ERROR | `Storage`；`CV-CLI-SKL-002`（目标目录/marker 写入失败）。一次性分析运行不碰存储 |
| 6 | ANALYSIS_ERROR | Task 终态 Failed；`Engine`；`TimedOut` |
| 7 | RESOURCE_ERROR | `ResourceLimited`；Task 终态 ResourceLimited |
| 8 | CANCELLED | `Cancelled`；Task 真正进入 Cancelled 终态 |
| 9 | PARTIAL_SUCCESS | 用户使用 `--require-complete` 且出现 Partial；信封照常返回真实 `data` |
| 10 | NOT_FOUND | 对象不存在；一次性命令面无 id 查询，保留给存储型命令 |
| 11 | INTEGRITY_ERROR | `Repository`（持久化/完整性问题） |
| 12 | INTERNAL_ERROR | `Internal`；非 CFG 类 BootstrapError |

> Exit Code 与 JSON `status` 必须一致（§15.2）：`success`↔0、`partial`↔0 或 9、`error`↔非零。

### Desktop 错误呈现（JRX-M5-WF-110 §9.1，无新增业务编码）

Desktop 的 `view::ViewError` 不定义新的业务编码，直接复用 `ApplicationError::to_user_facing()` 的 `code`/`message`，因此与 CLI 呈现同一份用户可读文本（DT-020）。仅进程级启动/窗口失败在 `main` 以非零 Exit Code（1）退出。涉及的既有编码语义与 CLI 一致：

| 编码 | Desktop 触发点 |
|---|---|
| CV-APP-NOT-001 | Artifact/任务结果不存在（预览/读取缺失，DT-015） |
| CV-APP-ART-001 | 源码/导出读取失败（`present_source`/`export_artifact`，DT-011/DT-014） |
| CV-APP-STO-001 | 导出写入目标文件失败（DT-014） |
| CV-APP-OPS-003 | 后台任务超时（TaskRunner 有界等待） |

## 传播与呈现规则

- 传播方向：Platform → Infrastructure → Application → Presentation；Domain/Engine → Application。
- 跨层转换必须保留 `#[source]` 错误链；禁止字符串化丢失类型。
- 取消（Cancelled）与超时（TimedOut）独立语义，不作为 Internal 错误。
- 用户呈现经 `ApplicationError::to_user_facing()` 统一映射；内部细节只进结构化诊断日志。
- 不可信输入失败必须返回结构化错误，禁止 panic/unwrap 路径。