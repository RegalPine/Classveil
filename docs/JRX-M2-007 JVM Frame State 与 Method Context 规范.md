# JRX-M2-007 JVM Frame State 与 Method Context 规范

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M2-007 |
| 文档名称 | JVM Frame State 与 Method Context 规范 |
| 所属阶段 | M2 — JVM Semantic Foundation |
| 所属模块 | Core Engine / JVM Semantic / Frame State |
| 前置规范 | JRX-M1-005、JRX-M1-007、JRX-M2-001 至 JRX-M2-006 |
| 后续规范 | JRX-M2-008、JRX-M2-009、JRX-M2-010 |
| 技术语言 | Rust |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

JVM Frame 是方法执行期间的抽象运行状态。

每个 Frame 包含：

- Local Variables。
- Operand Stack。
- 当前方法执行上下文。
- 当前指令执行所需的类型和元数据。

M2 已经分别定义了：

| 规范 | 定义 |
|---|---|
| M2-002 | Instruction Semantic Model |
| M2-003 | Operand Stack Model |
| M2-004 | Local Variable Frame Model |
| M2-005 | Verification Type System |
| M2-006 | Instruction Stack Effect |

但这些模型还需要统一协调。

例如：

```text
aload_0
invokespecial java/lang/Object/<init>()V
```

这不是简单的栈弹出和压入。

它还涉及：

1. 当前方法上下文。
2. 当前 Frame 的局部变量状态。
3. 操作数栈状态。
4. UninitializedThis 身份。
5. 构造方法调用合法性。
6. 初始化后的类型替换。
7. 状态转换原子性。

因此需要统一的 Frame State 和 Method Context。

## 1.2 建设目标

建立：

1. Frame State 统一模型。
2. Method Context。
3. Class Context。
4. Instruction Context。
5. Frame 初始化机制。
6. Frame State Transition。
7. 正常控制流状态。
8. 异常控制流状态。
9. Frame Snapshot。
10. Frame State Merge。
11. Semantic Evaluator 集成。
12. 后续 StackMapTable 和 Semantic Validation 接口。

## 1.3 设计原则

| 原则 | 说明 |
|---|---|
| Unified State | Local 和 Stack 统一管理 |
| Immutable Input | 输入状态不可被原地破坏 |
| Atomic Transition | 转换成功后一次性提交 |
| Context Driven | 指令语义依赖明确上下文 |
| Deterministic | 相同输入产生相同输出 |
| Version Aware | 兼容不同 Class 文件版本 |
| Explicit Control Flow | 正常和异常控制流明确分离 |
| No Execution | 不执行目标 Java 程序 |

---

# 2. JVM Frame 概念模型

## 2.1 Frame 定义

Frame 表示某个方法在特定执行位置的抽象状态。

```text
Frame
├── Local Variables
├── Operand Stack
└── Execution Context
```

在静态分析中，Frame 是抽象状态，不是真正的 JVM 运行时 Frame。

## 2.2 Frame State

```rust
pub struct FrameState {
    pub locals: LocalVariableState,
    pub stack: OperandStackState,
}
```

FrameState 本身不重复存储 Class、Method 和 Instruction 信息。

这些信息通过 MethodContext 和 InstructionContext 提供。

## 2.3 Frame State 不变量

必须满足：

1. locals 长度等于 max_locals。
2. stack Slot 数量不超过 max_stack。
3. Long/Double 双槽位关系合法。
4. Stack 不包含非法 Top。
5. 所有 Verification Type 合法。
6. 不存在孤立 SecondSlot。
7. 不存在非法未初始化类型转换。
8. 不存在超出方法上下文范围的引用。

## 2.4 Frame State 与真实 JVM Frame 的区别

本模型只描述字节码验证所需的抽象状态。

不包含：

- 实际线程状态。
- 操作系统调用栈。
- 实际对象内存地址。
- 真实 JVM Operand Stack 内存布局。
- 真实 GC 引用信息。
- 运行时同步对象。

---

# 3. Method Context

## 3.1 定义

Method Context 表示当前正在分析的方法及其相关静态信息。

```rust
pub struct MethodContext {
    pub class_context: ClassContext,
    pub method: MethodIdentity,
    pub descriptor: MethodDescriptor,
    pub access_flags: MethodAccessFlags,
    pub code: CodeContext,
    pub return_type: MethodReturnType,
}
```

## 3.2 MethodIdentity

```rust
pub struct MethodIdentity {
    pub owner: ClassName,
    pub name: String,
    pub descriptor: String,
}
```

方法身份必须包含：

- 所属类。
- 方法名称。
- 方法描述符。

不能只使用方法名称标识方法。

## 3.3 MethodAccessFlags

需要识别：

- ACC_STATIC。
- ACC_PRIVATE。
- ACC_FINAL。
- ACC_SYNCHRONIZED。
- ACC_NATIVE。
- ACC_ABSTRACT。

M2 对具有 Code Attribute 的普通方法进行 Frame 分析。

Native 和 Abstract 方法没有普通 Code 执行体，不创建指令级 Frame 状态。

## 3.4 CodeContext

```rust
pub struct CodeContext {
    pub max_stack: u16,
    pub max_locals: u16,
    pub code_length: u32,
}
```

CodeContext 的值来自 M1 解析后的 Code Attribute。

## 3.5 Method Return Type

```rust
pub enum MethodReturnType {
    Void,
    Value(VerificationType),
}
```

Return Type 由 Method Descriptor 转换得到。

---

# 4. Class Context

## 4.1 定义

Class Context 描述当前方法所属类及其静态类型信息。

```rust
pub struct ClassContext {
    pub class_name: ClassName,
    pub super_class: Option<ClassName>,
    pub interfaces: Vec<ClassName>,
    pub class_version: ClassVersion,
    pub access_flags: ClassAccessFlags,
}
```

## 4.2 职责

Class Context 为以下操作提供信息：

- 方法调用验证。
- 字段访问验证。
- 对象初始化验证。
- 引用类型兼容。
- 父类和接口关系查询。
- StackMapTable 类型解析。

## 4.3 数据来源

Class Context 可以从：

- 当前 ClassFile。
- 用户提供的依赖 Class。
- 用户提供的 JAR。
- 离线 Class Metadata。
- 配置的 JDK API 元数据。

获取信息。

不得通过加载目标类到 JVM 获取信息。

---

# 5. Instruction Context

## 5.1 定义

Instruction Context 描述当前指令及其所在位置。

```rust
pub struct InstructionContext<'a> {
    pub instruction: &'a Instruction,
    pub offset: InstructionOffset,
    pub method: &'a MethodContext,
}
```

## 5.2 上下文用途

Instruction Context 用于：

- 确定当前 Opcode。
- 获取操作数。
- 获取当前指令偏移。
- 识别对象分配位置。
- 生成诊断。
- 关联 Exception Table。
- 判断方法调用和返回类型。

## 5.3 指令身份

每条指令使用方法内 Instruction Offset 标识。

Uninitialized 对象的分配身份必须关联具体 `new` 指令位置。

---

# 6. Frame 初始化

## 6.1 初始化目标

根据方法定义生成初始 Frame State。

```rust
pub fn initialize_frame(
    method: &MethodContext,
) -> Result<FrameState, FrameError>;
```

## 6.2 Local Variables 初始化

依据：

- ACC_STATIC。
- 方法描述符。
- 构造方法标识。
- 参数类型。
- max_locals。

生成初始局部变量状态。

## 6.3 Operand Stack 初始化

方法入口处 Operand Stack 为空。

```text
Stack = []
```

## 6.4 Static Method

例如：

```java
static void execute(int a, long b)
```

初始状态：

```text
Locals:
  0 = Integer
  1 = Long
  2 = SecondSlot

Stack:
  []
```

## 6.5 Instance Method

例如：

```java
void execute(int a)
```

初始状态：

```text
Locals:
  0 = Object(this)
  1 = Integer

Stack:
  []
```

## 6.6 Constructor

构造方法入口：

```java
Example(int value)
```

初始状态：

```text
Locals:
  0 = UninitializedThis
  1 = Integer

Stack:
  []
```

## 6.7 max_locals 校验

所有初始参数 Slot 总数必须不超过 max_locals。

超出时不能截断或自动扩容。

必须产生明确错误。

---

# 7. Frame State Transition

## 7.1 定义

Frame State Transition 描述一条指令执行后，抽象 Frame 状态发生的变化。

```rust
pub struct FrameTransition {
    pub before: FrameSnapshot,
    pub after: FrameSnapshot,
    pub effects: Vec<FrameEffect>,
}
```

## 7.2 FrameEffect

```rust
pub enum FrameEffect {
    StackPush,
    StackPop,
    LocalRead,
    LocalWrite,
    LocalInvalidate,
    TypeInitialize,
    ControlTransfer,
    ExceptionTransfer,
}
```

## 7.3 Transition API

```rust
pub fn transition(
    frame: &FrameState,
    context: &InstructionContext,
    environment: &SemanticEnvironment,
) -> Result<TransitionResult, FrameError>;
```

## 7.4 TransitionResult

```rust
pub struct TransitionResult {
    pub normal: Option<FrameState>,
    pub exceptional: Vec<ExceptionalFrameState>,
}
```

不同指令可能产生：

- 一个正常后继状态。
- 一个或多个异常后继状态。
- 只有异常后继状态。
- 没有后继状态，例如方法正常返回。

## 7.5 原子性

Transition 必须满足：

1. 输入 Frame 不可修改。
2. 在临时状态上执行。
3. 完成所有检查。
4. 验证输出 Frame。
5. 成功后返回新状态。
6. 失败时不返回部分状态。

---

# 8. Semantic Environment

## 8.1 定义

Semantic Environment 提供状态转换需要的外部静态信息。

```rust
pub struct SemanticEnvironment<'a> {
    pub stack_effects: &'a dyn StackEffectRegistry,
    pub hierarchy: &'a dyn ClassHierarchy,
    pub metadata: &'a dyn ClassMetadataProvider,
}
```

## 8.2 ClassMetadataProvider

```rust
pub trait ClassMetadataProvider {
    fn find_class(
        &self,
        name: &ClassName,
    ) -> Result<Option<ClassMetadata>, MetadataError>;

    fn find_method(
        &self,
        owner: &ClassName,
        name: &str,
        descriptor: &str,
    ) -> Result<Option<MethodMetadata>, MetadataError>;

    fn find_field(
        &self,
        owner: &ClassName,
        name: &str,
        descriptor: &str,
    ) -> Result<Option<FieldMetadata>, MetadataError>;
}
```

## 8.3 数据缺失

Metadata 缺失时：

- 可以返回 Unknown。
- 可以产生 Unsupported。
- 可以产生必要诊断。
- 不得自行假设方法、字段或继承关系存在。

---

# 9. 正常控制流 Frame State

## 9.1 正常后继

对于普通指令，正常后继通常是下一条指令。

但不同指令可能产生不同控制效果。

| 指令类型 | 正常后继 |
|---|---|
| 普通运算 | 下一条指令 |
| 条件分支 | 分支目标与顺序后继 |
| Switch | 多个分支目标 |
| Goto | 指定目标 |
| Return | 无 |
| Athrow | 无正常后继 |

## 9.2 Frame State 与 CFG

M2 只提供指令状态转换。

M3 负责：

- 建立基本块。
- 建立控制流边。
- 管理后继节点。
- 管理汇合点。
- 执行数据流固定点算法。

M2 不重复实现 CFG。

## 9.3 状态传播

建议接口：

```rust
pub struct NormalSuccessorState {
    pub target: InstructionOffset,
    pub frame: FrameState,
}
```

该结构用于向 M3 提供正常路径的状态结果。

---

# 10. 异常控制流 Frame State

## 10.1 异常状态

JVM 指令可能产生异常。

例如：

- idiv：ArithmeticException。
- getfield：NullPointerException。
- arraylength：NullPointerException。
- checkcast：ClassCastException。
- athrow：显式异常。
- invokespecial：构造方法或被调用方法可能产生异常。

## 10.2 异常处理入口

异常处理器入口处的 Operand Stack 具有专门规则：

- 栈中只有一个异常引用。
- 其类型由异常处理器捕获类型决定。
- Catch Type 为 0 时，使用 Throwable 对应的类型。

Local Variables 状态则根据 JVM 验证规则从指令异常边的输入 Frame 状态确定，不能直接使用指令正常完成后的 Local Variables 状态。

## 10.3 ExceptionalFrameState

```rust
pub struct ExceptionalFrameState {
    pub source_offset: InstructionOffset,
    pub handler_offset: InstructionOffset,
    pub locals: LocalVariableState,
    pub stack: OperandStackState,
    pub exception_type: VerificationType,
}
```

## 10.4 异常状态构造

```rust
pub fn build_exceptional_frame(
    input: &FrameState,
    handler: &ExceptionHandler,
    hierarchy: &dyn ClassHierarchy,
) -> Result<ExceptionalFrameState, FrameError>;
```

处理流程：

```mermaid
flowchart TD
    A["Input Frame"] --> B["Resolve Applicable Handler"]
    B --> C["Preserve Input Locals"]
    C --> D["Create Handler Operand Stack"]
    D --> E["Push Catch Type"]
    E --> F["Validate Handler Frame"]
    F --> G["Exceptional Successor"]
```

## 10.5 异常路径边界

M2 不执行真实异常。

它只根据指令语义和 Exception Table 建立静态异常状态。

异常边的覆盖范围和基本块组织由 M3 负责。

---

# 11. Frame Snapshot

## 11.1 定义

Snapshot 用于保存 Frame 的完整验证状态。

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameSnapshot {
    pub locals: LocalVariableSnapshot,
    pub stack: OperandStackSnapshot,
}
```

## 11.2 用途

- StackMapTable 对照。
- 状态传播。
- 状态缓存。
- 诊断。
- 回归测试。
- 固定点计算。
- 分析结果持久化。

## 11.3 Snapshot 不变量

恢复时必须验证：

- Local Slot 数量。
- Stack Value 数量。
- Stack Slot 总数。
- Category 2 布局。
- Verification Type 合法性。
- Uninitialized 身份。
- max_locals 和 max_stack。

## 11.4 Snapshot API

```rust
pub fn snapshot(
    frame: &FrameState,
) -> FrameSnapshot;

pub fn restore(
    snapshot: &FrameSnapshot,
    method: &MethodContext,
) -> Result<FrameState, FrameError>;
```

---

# 12. Frame State Merge

## 12.1 建设目标

控制流汇合点可能有多个输入 Frame。

例如：

```text
Branch A:
  Locals[0] = Integer
  Stack = []

Branch B:
  Locals[0] = Integer
  Stack = []
```

如果两个状态完全一致，可以直接合并。

如果类型不同，需要执行验证类型合并。

## 12.2 Merge API

```rust
pub fn merge_frames(
    left: &FrameState,
    right: &FrameState,
    context: &FrameMergeContext,
) -> Result<FrameMergeResult, FrameError>;
```

## 12.3 FrameMergeContext

```rust
pub struct FrameMergeContext<'a> {
    pub method: &'a MethodContext,
    pub hierarchy: &'a dyn ClassHierarchy,
}
```

## 12.4 FrameMergeResult

```rust
pub enum FrameMergeResult {
    Merged(FrameState),
    Incompatible,
    Unknown,
}
```

## 12.5 Local Variables Merge

逐 Slot 合并。

必须考虑：

- Integer。
- Float。
- Long。
- Double。
- Object。
- Null。
- Top。
- Uninitialized。
- UninitializedThis。
- 双槽位关系。

不能简单按 Vec 元素逐项调用 merge_types 后忽略第二槽位约束。

## 12.6 Operand Stack Merge

必须首先检查：

1. 两边 Operand Stack 的 Value 数量一致。
2. 两边 Stack Slot 总数符合验证要求。
3. 对应位置具有合法 Category 组合。
4. 对应值可以进行类型合并。

然后逐项合并类型。

## 12.7 Uninitialized Merge

不同分配位置产生的 Uninitialized 类型不得直接合并为普通 Object。

如果某个路径已经初始化，另一个路径仍然保持未初始化状态，也不能无条件合并。

## 12.8 Merge 与 M3

M2 提供单次 Frame Merge 能力。

M3 负责：

- 多个前驱状态收集。
- 反复合并。
- 固定点迭代。
- 状态变化检测。
- 工作队列调度。

---

# 13. StackMapTable 集成

## 13.1 职责

StackMapTable 提供特定字节码位置的验证帧信息。

M2-008 将定义：

- StackMapFrame。
- Verification Type Info。
- Offset Delta。
- Chop Frame。
- Append Frame。
- Full Frame。
- 初始 Frame。
- 帧状态重建。

## 13.2 Frame State 关系

StackMapTable 中的 Frame 必须转换为统一的 FrameSnapshot。

然后通过统一的验证接口与分析产生的 Frame State 对照。

## 13.3 禁止重复模型

StackMapTable 不得重新定义一套独立的 Operand Stack 和 Local Variables 模型。

它必须复用：

- VerificationType。
- LocalVariableState。
- OperandStackState。
- FrameSnapshot。

---

# 14. Semantic Evaluator

## 14.1 统一职责

Semantic Evaluator 负责协调：

1. Instruction Semantic Model。
2. Stack Effect Registry。
3. Operand Stack。
4. Local Variable Model。
5. Verification Type System。
6. Class Metadata。
7. Frame State Transition。

## 14.2 Evaluator API

```rust
pub trait SemanticEvaluator {
    fn evaluate(
        &self,
        frame: &FrameState,
        context: &InstructionContext,
        environment: &SemanticEnvironment,
    ) -> Result<TransitionResult, FrameError>;
}
```

## 14.3 指令执行流程

```mermaid
flowchart TD
    A["Instruction"] --> B["Build Instruction Context"]
    B --> C["Load Frame State"]
    C --> D["Resolve Semantic Definition"]
    D --> E["Resolve Stack Effect"]
    E --> F["Validate Inputs"]
    F --> G["Evaluate Local Operations"]
    G --> H["Apply Stack Operations"]
    H --> I["Apply Type Transitions"]
    I --> J["Build Normal and Exceptional States"]
    J --> K["Validate Output Frames"]
    K --> L["Return Transition Result"]
```

## 14.4 不允许的职责混合

Semantic Evaluator 不负责：

- Java AST 构建。
- Java 源码生成。
- CFG 完整构建。
- SSA 转换。
- 目标代码执行。
- Bootstrap Method 执行。
- 运行时对象分配。

---

# 15. Frame State Validation

## 15.1 基础校验

```rust
pub fn validate_frame(
    frame: &FrameState,
    method: &MethodContext,
) -> Result<(), FrameError>;
```

## 15.2 校验内容

| 检查项 | 说明 |
|---|---|
| Local Length | 等于 max_locals |
| Stack Capacity | 不超过 max_stack |
| Slot Layout | 双槽位关系合法 |
| Verification Type | 类型有效 |
| Uninitialized | 身份与状态合法 |
| Top | 不出现在非法位置 |
| ReturnAddress | 满足适用版本与指令规则 |
| Method Context | 与当前方法一致 |

## 15.3 校验阶段

Frame Validation 应支持：

- 初始化校验。
- 指令转换前校验。
- 指令转换后校验。
- Merge 后校验。
- StackMapTable 对照校验。

---

# 16. Rust 模块建议

```text
frame/
├── mod.rs
├── state.rs
├── snapshot.rs
├── transition.rs
├── initialization.rs
├── merge.rs
├── validation.rs
├── normal_flow.rs
├── exceptional_flow.rs
├── context/
│   ├── mod.rs
│   ├── class.rs
│   ├── method.rs
│   ├── instruction.rs
│   └── environment.rs
├── evaluator/
│   ├── mod.rs
│   ├── evaluator.rs
│   └── instruction_dispatch.rs
└── error.rs
```

具体 Crate 归属服从 JRX-TECH-002 和 JRX-TECH-003。

---

# 17. 错误模型

## 17.1 FrameError

```rust
pub enum FrameError {
    InvalidInitialFrame,
    InvalidLocalVariables,
    InvalidOperandStack,
    InvalidFrameState,
    InvalidTransition,
    InvalidMethodContext,
    InvalidClassContext,
    InvalidInstructionContext,
    StackEffectFailure,
    VerificationFailure,
    MergeFailure,
    SnapshotFailure,
    MetadataUnavailable,
    UnsupportedSemantic,
}
```

## 17.2 诊断上下文

每个错误应能够关联：

- Class。
- Method。
- Instruction Offset。
- Opcode。
- Frame Snapshot。
- Local Variables。
- Operand Stack。
- Expected State。
- Actual State。
- 关联 Exception Handler。

## 17.3 错误分类

必须区分：

- Invalid。
- Unsupported。
- Unknown。
- Internal Error。

不能因为 Metadata 不完整就直接判定 Class 非法。

---

# 18. 测试规范

## 18.1 Context 测试

- [ ] Class Context 创建。
- [ ] Method Context 创建。
- [ ] Instruction Context 创建。
- [ ] Method Identity 唯一性。
- [ ] CodeContext 边界。
- [ ] Metadata 查询缺失。

## 18.2 Frame 初始化测试

- [ ] Static Method。
- [ ] Instance Method。
- [ ] Constructor。
- [ ] Primitive 参数。
- [ ] Reference 参数。
- [ ] Category 2 参数。
- [ ] 参数超过 max_locals。
- [ ] 初始 Stack 为空。

## 18.3 Transition 测试

- [ ] 普通常量指令。
- [ ] Load。
- [ ] Store。
- [ ] 算术。
- [ ] 类型转换。
- [ ] 字段访问。
- [ ] 方法调用。
- [ ] 对象创建。
- [ ] 构造方法初始化。
- [ ] 分支。
- [ ] 返回。
- [ ] 异常。

## 18.4 Exceptional Frame 测试

- [ ] Catch Type。
- [ ] Catch All。
- [ ] Handler Stack。
- [ ] Handler Local Variables。
- [ ] 多个适用 Handler。
- [ ] 输入状态与正常输出状态区分。
- [ ] 异常状态容量约束。

## 18.5 Merge 测试

- [ ] 完全相同 Frame。
- [ ] Integer 合并。
- [ ] Object 合并。
- [ ] Null 合并。
- [ ] Top 合并。
- [ ] Long/Double 合并。
- [ ] Stack 长度不一致。
- [ ] Category 不一致。
- [ ] Uninitialized 身份不同。
- [ ] Hierarchy Unknown。

## 18.6 Snapshot 测试

- [ ] Snapshot。
- [ ] Restore。
- [ ] 非法 Snapshot。
- [ ] 双槽位恢复。
- [ ] Uninitialized 恢复。
- [ ] Frame 不变量验证。

## 18.7 原子性测试

- [ ] 转换失败输入不变。
- [ ] Merge 失败输入不变。
- [ ] 构造方法初始化失败输入不变。
- [ ] 异常状态构造失败不产生部分状态。

---

# 19. 验收标准

## 19.1 模型验收

- [ ] FrameState 完成。
- [ ] ClassContext 完成。
- [ ] MethodContext 完成。
- [ ] InstructionContext 完成。
- [ ] SemanticEnvironment 完成。
- [ ] FrameSnapshot 完成。

## 19.2 状态转换验收

- [ ] Frame 初始化完成。
- [ ] Frame Transition 完成。
- [ ] 正常控制流状态完成。
- [ ] 异常控制流状态完成。
- [ ] Frame Merge 完成。
- [ ] Frame Validation 完成。
- [ ] 原子性得到测试验证。

## 19.3 集成验收

- [ ] M2-003 Operand Stack 集成。
- [ ] M2-004 Local Variables 集成。
- [ ] M2-005 Verification Type System 集成。
- [ ] M2-006 Stack Effect 集成。
- [ ] Semantic Evaluator 集成。
- [ ] M2-008 StackMapTable 接口明确。
- [ ] M2-009 Semantic Validation 接口明确。
- [ ] M3 状态传播接口明确。

---

# 20. 架构决策记录

| 编号 | 决策 |
|---|---|
| M2-ADR-079 | 使用统一 FrameState 管理 Local 和 Operand Stack |
| M2-ADR-080 | Class、Method、Instruction Context 独立定义 |
| M2-ADR-081 | Frame State 不重复保存方法元数据 |
| M2-ADR-082 | Frame Transition 使用不可变输入 |
| M2-ADR-083 | 状态转换采用原子提交 |
| M2-ADR-084 | 正常和异常控制流状态分离 |
| M2-ADR-085 | 异常 Handler Stack 只包含异常引用 |
| M2-ADR-086 | 异常状态依据输入 Frame 构造 |
| M2-ADR-087 | Frame Snapshot 作为状态交换模型 |
| M2-ADR-088 | 单次 Frame Merge 属于 M2 |
| M2-ADR-089 | 多前驱固定点分析属于 M3 |
| M2-ADR-090 | StackMapTable 复用统一 Frame 模型 |
| M2-ADR-091 | Semantic Evaluator 统一协调指令状态转换 |

---

# 21. 下一篇规范

**JRX-M2-008《StackMapTable 语义解析与验证规范》**

重点内容：

1. StackMapTable 的 JVM 语义。
2. Verification Type Info。
3. Same Frame。
4. Same Locals 1 Stack Item Frame。
5. Chop Frame。
6. Append Frame。
7. Full Frame。
8. Offset Delta。
9. 初始 Frame。
10. StackMapFrame 到 FrameSnapshot 转换。
11. StackMapTable 与推导 Frame 对照。
12. Uninitialized Offset 解析。
13. 版本兼容。
14. Rust API。
15. 测试与验收。

M2-008 完成后，M2-009 将统一定义 JVM Semantic Validation，M2-010 完成测试与验收。届时 M2 的 10 篇规范全部收敛，不再继续增加 M2 文档。