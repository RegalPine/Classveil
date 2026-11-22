# JRX-M2-009 JVM Semantic Validation 规范

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M2-009 |
| 文档名称 | JVM Semantic Validation 规范 |
| 所属阶段 | M2 — JVM Semantic Foundation |
| 所属模块 | Core Engine / JVM Semantic / Validation |
| 前置规范 | JRX-M1-008、JRX-M2-001 至 JRX-M2-008 |
| 后续规范 | JRX-M2-010 |
| 技术语言 | Rust |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

M2 已经建立以下基础能力：

- JVM Instruction Semantic Model。
- Operand Stack Model。
- Local Variable Frame Model。
- Verification Type System。
- Instruction Stack Effect。
- Frame State 与 Method Context。
- StackMapTable 语义重建与验证。

这些能力分别负责不同层面的语义建模，但尚需统一验证入口、执行顺序、错误分类、诊断输出和验证结果。

本规范建立 JVM Semantic Validation 统一体系。

## 1.2 建设目标

1. 建立统一 Semantic Validator。
2. 定义验证阶段与执行顺序。
3. 定义 Instruction Validation。
4. 定义 Operand Stack Validation。
5. 定义 Local Variable Validation。
6. 定义 Frame State Validation。
7. 定义 Verification Type Compatibility Validation。
8. 定义 Constructor Validation。
9. 定义 Method Invocation Validation。
10. 定义 Exception Handler Validation。
11. 定义 StackMapTable Validation。
12. 定义验证结果和诊断模型。
13. 建立与 M3 Control Flow Analysis 的边界。

## 1.3 核心原则

| 原则 | 说明 |
|---|---|
| Specification Driven | 以 JVMS 为最终依据 |
| Layered Validation | 分层执行验证 |
| Model Reuse | 复用 M2 已定义模型 |
| Deterministic | 验证过程可重复 |
| Non Executable | 不执行目标程序 |
| Explicit Failure | 不支持的语义不能静默通过 |
| Uncertainty Aware | 支持 Unknown 和 Unsupported |
| Diagnostic Traceable | 验证结果可追溯到 Class、Method 和 Instruction |

---

# 2. 验证范围与边界

## 2.1 M2 验证范围

M2 Semantic Validation 负责：

- 指令语义定义完整性。
- 指令操作数合法性。
- Operand Stack 类型和容量约束。
- Local Variables 类型和槽位约束。
- Frame State 合法性。
- Verification Type 兼容性。
- 构造方法初始化规则。
- 方法调用描述符约束。
- 字段访问类型约束。
- 异常处理入口 Frame 约束。
- StackMapTable 一致性。
- 指令级正常和异常状态转换合法性。

## 2.2 不属于 M2 的验证范围

以下能力由后续阶段负责：

| 能力 | 所属阶段 |
|---|---|
| CFG 完整构建 | M3 |
| 多前驱固定点迭代 | M3 |
| 全方法数据流收敛 | M3 |
| SSA 构建 | M3 |
| 高级路径敏感分析 | 后续分析阶段 |
| Java 源码语义验证 | M4 |
| 源码恢复质量评估 | M4 |

M2 可以验证单条指令和已知 Frame Transition，不得将 M3 的完整控制流分析提前纳入本规范。

## 2.3 验证对象

```text
ClassFile
  └── Method
      └── Code
          ├── Instructions
          ├── Exception Table
          ├── StackMapTable
          └── Semantic Context
```

---

# 3. 总体架构

## 3.1 架构图

```mermaid
flowchart TD
    A["Class Model / Code Model"] --> B["Semantic Context Builder"]
    B --> C["Semantic Validator"]
    C --> D["Instruction Validator"]
    C --> E["Stack Validator"]
    C --> F["Local Variable Validator"]
    C --> G["Frame Validator"]
    C --> H["Type Compatibility Validator"]
    C --> I["Constructor Validator"]
    C --> J["Invocation Validator"]
    C --> K["Exception Handler Validator"]
    C --> L["StackMapTable Validator"]
    D --> M["Validation Coordinator"]
    E --> M
    F --> M
    G --> M
    H --> M
    I --> M
    J --> M
    K --> M
    L --> M
    M --> N["Validation Report"]
```

## 3.2 组件职责

| 组件 | 职责 |
|---|---|
| SemanticContextBuilder | 构造验证上下文 |
| SemanticValidator | 统一验证入口 |
| InstructionValidator | 指令语义和操作数检查 |
| StackValidator | 操作数栈检查 |
| LocalVariableValidator | 局部变量检查 |
| FrameValidator | Frame 状态检查 |
| TypeCompatibilityValidator | 类型兼容性检查 |
| ConstructorValidator | 构造方法验证 |
| InvocationValidator | 方法调用验证 |
| ExceptionHandlerValidator | 异常处理入口检查 |
| StackMapTableValidator | StackMapTable 对照检查 |
| ValidationCoordinator | 统一调度与结果汇总 |

---

# 4. 验证模式

## 4.1 模式定义

```rust
pub enum SemanticValidationMode {
    Strict,
    Standard,
    BestEffort,
}
```

## 4.2 Strict

严格模式：

- 执行所有已支持的语义检查。
- 对无法确认的关键验证条件报告 Unknown。
- 不允许将 Unknown 当作 Passed。
- 对不支持的语义报告 Unsupported。
- 不跳过安全约束。

适用于规范符合性测试和严格审计。

## 4.3 Standard

标准模式：

- 执行当前实现支持的完整检查。
- 允许非关键元数据缺失。
- 必须记录不完整验证项。
- 不得将不完整结果报告为完整通过。

适用于常规 Class 分析。

## 4.4 BestEffort

尽力分析模式：

- 尽可能完成可执行的语义检查。
- 遇到不支持的语义时记录诊断。
- 允许保留部分 Frame State。
- 不得忽略结构性错误和资源安全限制。

适用于问题定位和兼容性调查。

## 4.5 安全约束

所有模式必须遵守：

- ParseBudget。
- 内存预算。
- 最大指令数量限制。
- 最大方法复杂度限制。
- checked arithmetic。
- 循环和递归资源限制。

验证模式不能关闭资源安全机制。

---

# 5. 验证上下文

## 5.1 SemanticValidationContext

```rust
pub struct SemanticValidationContext<'a> {
    pub class_file: &'a ClassFile,
    pub method: &'a MethodContext,
    pub code: &'a CodeAttribute,
    pub instructions: &'a InstructionIndex,
    pub stack_map: Option<&'a ResolvedStackMapTable>,
    pub hierarchy: &'a dyn ClassHierarchy,
    pub options: &'a SemanticValidationOptions,
}
```

## 5.2 SemanticValidationOptions

```rust
pub struct SemanticValidationOptions {
    pub mode: SemanticValidationMode,
    pub validate_stack: bool,
    pub validate_locals: bool,
    pub validate_frames: bool,
    pub validate_constructors: bool,
    pub validate_invocations: bool,
    pub validate_exceptions: bool,
    pub validate_stack_map: bool,
}
```

选项只允许控制功能范围，不得关闭强制安全检查。

## 5.3 Context Builder

```rust
pub fn build_semantic_context(
    class_file: &ClassFile,
    method: &MethodInfo,
    options: &SemanticValidationOptions,
) -> Result<SemanticValidationContext, SemanticValidationError>;
```

具体生命周期和所有权实现遵循 Rust Workspace 与 Crate 边界规范。

---

# 6. 验证执行流程

## 6.1 总体流程

```mermaid
flowchart TD
    A["Start"] --> B["Validate Method Metadata"]
    B --> C["Validate Instruction Definitions"]
    C --> D["Validate Instruction Operands"]
    D --> E["Build Initial Frame"]
    E --> F["Evaluate Instruction Semantics"]
    F --> G["Validate Stack State"]
    G --> H["Validate Local Variables"]
    H --> I["Validate Frame Transition"]
    I --> J["Validate Constructor / Invocation"]
    J --> K["Validate Exception State"]
    K --> L["Validate StackMapTable"]
    L --> M["Aggregate Diagnostics"]
    M --> N["Build Validation Report"]
```

## 6.2 执行阶段

| 阶段 | 内容 | 前置条件 |
|---|---|---|
| V0 | Method Metadata Validation | M1 Class Model |
| V1 | Instruction Validation | M1 Bytecode Model |
| V2 | Initial Frame Validation | M2 Frame Model |
| V3 | Instruction Semantic Validation | M2 Instruction Model |
| V4 | Frame Transition Validation | M2 Evaluator |
| V5 | Type Compatibility Validation | M2 Type System |
| V6 | Constructor and Invocation Validation | Method Context |
| V7 | Exception State Validation | Exception Table |
| V8 | StackMapTable Validation | M2-008 |
| V9 | Result Aggregation | Diagnostics |

如果前置阶段发生不可恢复错误，后续依赖阶段应跳过，并明确标记 Skipped。

---

# 7. Instruction Validation

## 7.1 验证目标

验证每条指令是否具备有效的静态语义定义，以及其操作数是否符合 JVM 规则。

## 7.2 检查内容

- Opcode 是否受支持。
- Opcode 是否在当前 Class 版本允许使用。
- 指令操作数是否完整。
- Constant Pool 引用类型是否正确。
- Local Variable Index 是否在范围内。
- Branch Target 是否有效。
- Switch 结构是否有效。
- Descriptor 是否符合 JVM 语法。
- 指令与当前 Method Context 是否兼容。

## 7.3 Opcode Registry 检查

每个受支持 Opcode 必须具备：

- Semantic Definition。
- Operand Contract。
- Stack Effect。
- Control Contract。
- Exception Contract。
- Version Contract。

不能使用默认 Stack Effect 填充未实现的 Opcode。

## 7.4 失败处理

无法识别的 Opcode 不允许猜测其语义。

必须区分：

- M1 已拒绝的非法字节码。
- M2 尚未实现的合法语义。
- 版本不兼容的指令。
- 引擎内部错误。

---

# 8. Operand Stack Validation

## 8.1 验证目标

确保指令执行前后的 Operand Stack 符合 JVM 抽象栈约束。

## 8.2 检查规则

1. Pop 时栈中必须存在足够 Value。
2. Pop 类型必须兼容指令要求。
3. Category 必须符合操作要求。
4. Stack Slot 数量不得超过 max_stack。
5. Stack 操作必须符合合法排列。
6. 返回指令的栈状态必须符合返回描述符。
7. 方法调用的参数和接收者必须正确消费。
8. 异常路径 Stack 必须按照异常 Handler 规则构造。

## 8.3 Stack Effect 验证

使用 M2-006 ResolvedStackEffect。

```rust
pub fn validate_stack_effect(
    input: &OperandStackState,
    effect: &ResolvedStackEffect,
    max_stack: u16,
) -> Result<OperandStackValidation, SemanticValidationError>;
```

## 8.4 Category 验证

Long 和 Double：

- 一个 Stack Value。
- 两个 Stack Slots。

所有 dup 系列指令必须按照 JVMS 定义的合法排列验证。

不得仅通过栈元素数量推断操作合法性。

## 8.5 返回指令验证

返回指令必须与 Method Descriptor 的返回类型一致。

| 返回指令 | 返回类型 |
|---|---|
| ireturn | int 类别 |
| lreturn | long |
| freturn | float |
| dreturn | double |
| areturn | 引用类型 |
| return | void |

还必须验证返回指令前的 Operand Stack 状态和构造方法初始化约束。

---

# 9. Local Variable Validation

## 9.1 验证目标

确保局部变量访问、更新和双槽位关系合法。

## 9.2 检查规则

- Local Index 不得越过 max_locals。
- Long/Double 必须占据两个连续 Slot。
- 双槽位关系必须一致。
- Load 类型必须与局部变量类型兼容。
- Store 必须遵循类型和覆盖规则。
- iinc 只能作用于符合要求的 int 类别局部变量。
- wide 访问索引必须经过完整范围检查。
- 未初始化 Local 不得作为普通已初始化值使用。

## 9.3 覆盖规则

当新值写入某个 Slot 时，必须正确处理原有双槽位值。

例如：

```text
Before:
slot 0 = Long
slot 1 = SecondSlot

Write Integer to slot 1:

After:
slot 0 = Invalidated
slot 1 = Integer
```

不能留下悬空的 Long 关联。

## 9.4 接口

```rust
pub fn validate_local_access(
    locals: &LocalVariableState,
    access: &LocalAccess,
    max_locals: u16,
) -> Result<LocalValidationResult, SemanticValidationError>;
```

---

# 10. Frame State Validation

## 10.1 验证目标

验证完整 Frame State 是否符合 JVM 语义。

FrameState 包含：

- LocalVariableState。
- OperandStackState。

## 10.2 检查内容

| 检查项 | 说明 |
|---|---|
| Local Slot Layout | Local 双槽位一致 |
| Stack Layout | Stack Value 与 Slot 一致 |
| max_locals | 局部变量容量 |
| max_stack | 操作数栈容量 |
| Verification Type | 类型合法 |
| Initialization State | 初始化状态合法 |
| Frame Transition | 输入输出状态合法 |
| Return State | 方法退出状态合法 |

## 10.3 Transition 原子性

Frame Transition 必须满足：

1. 输入状态不可变。
2. 使用临时状态执行。
3. 所有语义检查成功后提交。
4. 失败时不产生部分修改。

```rust
pub fn validate_frame_transition(
    input: &FrameState,
    output: &FrameState,
    instruction: &Instruction,
    context: &InstructionContext,
) -> Result<FrameValidationResult, SemanticValidationError>;
```

## 10.4 Frame Merge 边界

M2 可以执行单次 Frame Merge 和兼容性检查。

M2 不负责：

- 全部前驱收集。
- CFG 工作队列。
- 多轮状态传播。
- 固定点收敛。

这些工作属于 M3。

---

# 11. Verification Type Compatibility Validation

## 11.1 验证目标

确保 Verification Type 的使用符合 JVM 类型规则。

## 11.2 类型兼容关系

包括：

- Primitive Verification Type。
- Reference Verification Type。
- Null。
- Top。
- Uninitialized。
- UninitializedThis。
- Category 2。
- 数组类型。
- 类和接口类型。

## 11.3 Reference 类型兼容

引用类型判断必须通过 ClassHierarchy 接口。

```rust
pub trait ClassHierarchy {
    fn is_assignable(
        &self,
        source: &ReferenceType,
        target: &ReferenceType,
    ) -> TypeRelation;
}
```

```rust
pub enum TypeRelation {
    Compatible,
    Incompatible,
    Unknown,
}
```

禁止在缺少继承关系数据时直接假设所有引用类型兼容。

## 11.4 Null

Null 可以根据 JVM 验证规则与适当的引用类型兼容。

但 Null 不可与 primitive 类型混用。

## 11.5 Top

Top 不是普通值类型。

它只能在符合 JVM Frame 规则的上下文中出现。

## 11.6 Uninitialized

Uninitialized 对象必须具有明确 Allocation Site 身份。

不同 new 指令产生的 Uninitialized 值不能随意视为同一类型。

---

# 12. Constructor Validation

## 12.1 验证目标

验证构造方法及对象初始化语义。

## 12.2 初始状态

构造方法入口：

```text
locals[0] = UninitializedThis
```

参数根据 Descriptor 初始化。

## 12.3 invokespecial <init>

调用构造方法时：

- 必须解析调用目标。
- 必须验证调用描述符。
- 必须检查接收者是否属于合法 Uninitialized 状态。
- 必须验证初始化类型约束。
- 必须在成功初始化后更新相关 Uninitialized 引用。

## 12.4 初始化状态转换

```mermaid
stateDiagram-v2
    [*] --> UninitializedThis
    UninitializedThis --> InitializedThis: Valid constructor initialization
    UninitializedThis --> Error: Invalid initialization
    InitializedThis --> InitializedThis: Normal operation
```

对于通过 this() 或 super() 调用完成初始化的构造方法，必须按 JVM 规范处理当前对象的初始化转换。

## 12.5 Alias 更新

当一个 Uninitialized 对象通过合法构造方法调用完成初始化后，Frame 中所有代表同一 Allocation Site 的对应引用必须按 JVM 规则更新。

不得只更新 Operand Stack 顶部的单个值而遗漏 Local Variables 中的别名。

## 12.6 非法行为

需要检查：

- 对 UninitializedThis 的非法操作。
- 对 Uninitialized 对象的非法方法调用。
- 对未初始化引用执行不允许的字段访问。
- 对未初始化对象执行非法返回。
- 构造方法退出时 this 尚未完成必要初始化。

具体允许和禁止的操作必须逐项对照 JVMS，不得使用简单的“所有操作都禁止”规则替代。

---

# 13. Method Invocation Validation

## 13.1 验证目标

验证方法调用指令与方法描述符、接收者和调用约定之间的一致性。

## 13.2 调用指令

| 指令 | 调用类型 |
|---|---|
| invokevirtual | 虚方法调用 |
| invokespecial | 特殊调用 |
| invokestatic | 静态调用 |
| invokeinterface | 接口调用 |
| invokedynamic | 动态调用点 |

## 13.3 Descriptor 验证

根据方法 Descriptor 计算：

- 参数数量。
- 参数 Verification Type。
- 参数 Slot 占用。
- 返回 Verification Type。
- 返回 Slot 语义。

## 13.4 Receiver 验证

实例调用必须验证接收者：

- 是合法引用类型。
- 满足调用目标的类型约束。
- 不违反 Uninitialized 状态限制。

静态调用不得消费实例 Receiver。

## 13.5 invokeinterface

还需验证：

- Constant Pool 引用类型。
- 接口方法描述符。
- 调用计数操作数。
- 保留字节要求。
- 参数 Slot 计算。

## 13.6 invokedynamic

M2 只解析：

- InvokeDynamic Constant Pool Entry。
- NameAndType。
- Call Site Descriptor。
- 参数和返回类型。

不得执行 Bootstrap Method。

不得因为 Bootstrap Method 未执行就认定调用点语义已经完全解析。

必要时应返回 Unsupported 或 Unknown。

## 13.7 接口

```rust
pub fn validate_method_invocation(
    instruction: &Instruction,
    frame: &FrameState,
    context: &MethodInvocationContext,
) -> Result<InvocationValidationResult, SemanticValidationError>;
```

---

# 14. Field Access Validation

## 14.1 验证目标

验证字段读写指令与字段类型、Receiver 和访问形式的一致性。

## 14.2 指令范围

- getstatic。
- putstatic。
- getfield。
- putfield。

## 14.3 检查内容

- Field Reference 类型。
- Field Descriptor。
- 静态或实例访问形式。
- Receiver 类型。
- 写入值类型。
- Operand Stack 消费与产生。
- Uninitialized 对象限制。

## 14.4 Stack Effect

getstatic：

```text
[] -> [field_type]
```

putstatic：

```text
[field_type] -> []
```

getfield：

```text
[receiver] -> [field_type]
```

putfield：

```text
[receiver, field_type] -> []
```

以上为栈底到栈顶的概念表示，实际输入弹出顺序必须遵循 M2-006 定义。

---

# 15. Exception Handler Validation

## 15.1 验证目标

验证异常处理表及其入口 Frame State。

## 15.2 Exception Table 检查

需要验证：

- start_pc。
- end_pc。
- handler_pc。
- catch_type。
- Code 边界。
- 指令边界。
- 保护范围。
- Catch Type 合法性。

M1-008 已负责基础结构校验；M2 负责与验证帧和类型语义的关系。

## 15.3 Handler Frame

异常 Handler 入口的 Operand Stack 应包含一个异常引用。

```text
handler_frame.stack = [
    exception_reference
]
```

Local Variables 状态必须来自对应异常控制转移的输入 Frame，而不是正常执行完指令后的输出 Frame。

## 15.4 Catch Type

Catch Type 应解析为合法引用类型，并按 JVM 规范验证异常类型约束。

ClassHierarchy 信息不足时返回 Unknown。

## 15.5 异常语义边界

M2 验证异常指令语义和已知 Handler Frame 约束。

M3 负责建立完整异常 CFG 边和全方法状态传播。

---

# 16. StackMapTable Validation

## 16.1 验证目标

对 M2-008 重建的 StackMapTable Frame 进行语义验证。

## 16.2 检查内容

- Frame Offset。
- Frame 顺序。
- Frame 类型。
- Local Variables。
- Operand Stack。
- Verification Type。
- Uninitialized Allocation Site。
- max_locals。
- max_stack。
- 与可推导 Frame 的兼容性。

## 16.3 对照机制

```mermaid
flowchart TD
    A["StackMapTable Frames"] --> C["Frame Compatibility Validator"]
    B["Derived Semantic Frames"] --> C
    C --> D["Local Compatibility"]
    C --> E["Stack Compatibility"]
    C --> F["Initialization Compatibility"]
    D --> G["Validation Result"]
    E --> G
    F --> G
```

## 16.4 不完整推导

如果当前方法状态无法被完整推导：

- 不得伪造 Derived Frame。
- 不得将缺失状态视为兼容。
- 应输出 Incomplete 或 Unknown。
- 保留已完成的局部验证结果。

## 16.5 结果分类

| 结果 | 说明 |
|---|---|
| Compatible | 帧兼容 |
| Incompatible | 帧不兼容 |
| Unknown | 缺少必要语义信息 |
| Unsupported | 当前实现不支持对应语义 |

---

# 17. Validation Result

## 17.1 统一结果模型

```rust
pub struct SemanticValidationReport {
    pub class_name: String,
    pub method_name: String,
    pub status: ValidationStatus,
    pub checks: Vec<ValidationCheckResult>,
    pub diagnostics: Vec<SemanticDiagnostic>,
    pub statistics: ValidationStatistics,
}
```

## 17.2 状态定义

```rust
pub enum ValidationStatus {
    Passed,
    Failed,
    Incomplete,
    Unsupported,
    Skipped,
}
```

## 17.3 状态语义

| 状态 | 含义 |
|---|---|
| Passed | 所要求的验证项均通过 |
| Failed | 发现明确违反规范的情况 |
| Incomplete | 部分检查无法确定 |
| Unsupported | 关键验证能力当前不支持 |
| Skipped | 前置条件不满足，未执行 |

## 17.4 状态聚合优先级

推荐聚合规则：

1. 存在明确规范错误，整体 Failed。
2. 无明确错误，但存在关键 Unsupported，整体 Unsupported。
3. 无明确错误，但存在未完成检查，整体 Incomplete。
4. 所有要求检查通过，整体 Passed。
5. 无可执行检查且全部跳过，整体 Skipped。

不得将 Warning 自动等同于 Failed，也不得将 Incomplete 自动提升为 Passed。

## 17.5 ValidationCheckResult

```rust
pub struct ValidationCheckResult {
    pub check_id: String,
    pub status: ValidationStatus,
    pub checked_items: u64,
    pub passed_items: u64,
    pub failed_items: u64,
    pub skipped_items: u64,
    pub unsupported_items: u64,
}
```

---

# 18. Diagnostic Model

## 18.1 设计原则

复用 JRX-M1-008 统一 Diagnostic 体系。

M2 可以扩展诊断上下文，但不能创建冲突的全局诊断模型。

## 18.2 诊断分类

| Category | 说明 |
|---|---|
| InstructionSemantic | 指令语义错误 |
| OperandStack | 操作数栈错误 |
| LocalVariable | 局部变量错误 |
| FrameState | Frame 错误 |
| VerificationType | 验证类型错误 |
| Constructor | 构造方法错误 |
| MethodInvocation | 方法调用错误 |
| FieldAccess | 字段访问错误 |
| ExceptionHandler | 异常处理错误 |
| StackMapTable | StackMapTable 错误 |
| Metadata | 元数据缺失 |
| Unsupported | 不支持的语义 |

## 18.3 Diagnostic Context

建议扩展：

```rust
pub struct SemanticDiagnosticContext {
    pub method: MethodIdentifier,
    pub instruction_offset: Option<InstructionOffset>,
    pub frame_offset: Option<InstructionOffset>,
    pub opcode: Option<Opcode>,
    pub frame_index: Option<usize>,
    pub verification_type: Option<VerificationType>,
}
```

---

# 19. Rust API 建议

```rust
pub trait SemanticValidator {
    fn validate(
        &self,
        context: &SemanticValidationContext,
    ) -> SemanticValidationReport;
}
```

协调器：

```rust
pub struct SemanticValidationCoordinator {
    instruction_validator: InstructionValidator,
    stack_validator: StackValidator,
    local_validator: LocalVariableValidator,
    frame_validator: FrameValidator,
    type_validator: TypeCompatibilityValidator,
    constructor_validator: ConstructorValidator,
    invocation_validator: InvocationValidator,
    exception_validator: ExceptionHandlerValidator,
    stack_map_validator: StackMapTableValidator,
}
```

统一入口：

```rust
pub fn validate_method_semantics(
    class_file: &ClassFile,
    method: &MethodInfo,
    options: &SemanticValidationOptions,
) -> SemanticValidationReport;
```

API 应根据实际错误处理约定接入 JRX-TECH-005，不应重复创建全局错误协议。

---

# 20. 性能与资源约束

## 20.1 基本原则

- 不复制完整 Class 数据。
- 复用 InstructionIndex。
- 复用 Constant Pool 解析结果。
- 复用 Verification Type。
- 避免重复解析 Descriptor。
- Frame Snapshot 采用合理的共享或快照策略。
- 所有动态容器受预算约束。

## 20.2 复杂度控制

需要重点控制：

- 大量指令的逐条验证。
- 大量 StackMapFrame 的重建。
- 深层类型继承查询。
- 大量异常处理表项。
- 复杂方法调用描述符。
- 重复 Frame Snapshot 比较。

## 20.3 Cache

可缓存：

- Method Descriptor 解析结果。
- Field Descriptor 解析结果。
- Constant Pool 符号解析结果。
- Verification Type 解析结果。
- 类型关系查询结果。

缓存必须受限且可失效，不得改变验证语义。

---

# 21. 测试规范

## 21.1 Unit Tests

- [ ] Instruction Validator。
- [ ] Stack Validator。
- [ ] Local Variable Validator。
- [ ] Frame Validator。
- [ ] Type Compatibility Validator。
- [ ] Constructor Validator。
- [ ] Invocation Validator。
- [ ] Exception Handler Validator。
- [ ] StackMapTable Validator。
- [ ] Validation Status Aggregator。

## 21.2 Integration Tests

- [ ] 简单静态方法。
- [ ] 实例方法。
- [ ] 构造方法。
- [ ] 方法参数和返回值。
- [ ] 字段访问。
- [ ] 条件分支。
- [ ] Switch。
- [ ] 异常处理。
- [ ] StackMapTable 多帧。
- [ ] Long/Double。
- [ ] 数组。
- [ ] 接口调用。
- [ ] invokedynamic。
- [ ] Legacy Subroutine。

## 21.3 Negative Tests

- [ ] Stack Underflow。
- [ ] Stack Overflow。
- [ ] 类型不兼容。
- [ ] Local Index 越界。
- [ ] 双槽位错误。
- [ ] 非法返回类型。
- [ ] 非法构造方法状态。
- [ ] 非法方法 Receiver。
- [ ] 非法 Field Reference。
- [ ] 异常 Handler 类型错误。
- [ ] StackMapTable 不兼容。
- [ ] 未初始化对象非法使用。

## 21.4 Uncertainty Tests

- [ ] 缺少 ClassHierarchy。
- [ ] 缺少外部类型定义。
- [ ] Bootstrap Method 未解析。
- [ ] 不支持的旧版语义。
- [ ] 未实现 Opcode。
- [ ] 不完整 Frame 推导。

必须验证 Unknown、Unsupported、Incomplete 不会被误判为 Passed。

---

# 22. 验收标准

## 22.1 架构验收

- [ ] Semantic Validator 统一入口。
- [ ] 各 Validator 职责清晰。
- [ ] 验证流程定义完成。
- [ ] 与 M1 错误和诊断体系一致。
- [ ] 与 M2-001 至 M2-008 模型一致。

## 22.2 功能验收

- [ ] 指令语义验证。
- [ ] Operand Stack 验证。
- [ ] Local Variables 验证。
- [ ] Frame State 验证。
- [ ] Verification Type 验证。
- [ ] Constructor 验证。
- [ ] Method Invocation 验证。
- [ ] Field Access 验证。
- [ ] Exception Handler 验证。
- [ ] StackMapTable 验证。

## 22.3 结果验收

- [ ] Passed 定义明确。
- [ ] Failed 定义明确。
- [ ] Incomplete 定义明确。
- [ ] Unsupported 定义明确。
- [ ] Skipped 定义明确。
- [ ] Diagnostic 可定位。
- [ ] 结果可以追溯到具体方法和指令。

## 22.4 边界验收

- [ ] 不执行目标程序。
- [ ] 不建立完整 CFG。
- [ ] 不执行全方法固定点分析。
- [ ] 不实现 SSA。
- [ ] 不承担 Java 源码恢复。

---

# 23. 架构决策记录

| 编号 | 决策 |
|---|---|
| M2-ADR-106 | 建立统一 Semantic Validation Coordinator |
| M2-ADR-107 | 验证器复用现有模型 |
| M2-ADR-108 | Strict、Standard、BestEffort 三种验证模式 |
| M2-ADR-109 | 安全约束不受验证模式影响 |
| M2-ADR-110 | 验证过程分层执行 |
| M2-ADR-111 | Instruction Validation 与 Frame Validation 分离 |
| M2-ADR-112 | Verification Type 兼容由统一 Type System 处理 |
| M2-ADR-113 | Constructor Validation 独立组织 |
| M2-ADR-114 | Method Invocation Validation 独立组织 |
| M2-ADR-115 | Exception Handler 验证复用 Frame Model |
| M2-ADR-116 | StackMapTable 验证复用 M2-008 |
| M2-ADR-117 | Unknown 不得视为 Passed |
| M2-ADR-118 | Unsupported 不得误报为 Invalid |
| M2-ADR-119 | 完整 CFG 和固定点分析归属 M3 |
| M2-ADR-120 | Diagnostic 复用 M1 统一体系 |

---

# 24. 下一篇规范

**JRX-M2-010《JVM Semantic Foundation 测试与验收规范》**

这是 M2 最后一篇规范，主要完成：

1. M2 测试总体架构。
2. Instruction Semantic 全覆盖测试。
3. Operand Stack 测试。
4. Local Variable 测试。
5. Verification Type 测试。
6. Stack Effect 测试。
7. Frame State 测试。
8. StackMapTable 测试。
9. Semantic Validation 测试。
10. JVM Specification 追踪矩阵。
11. Differential Testing。
12. Fuzz Testing。
13. 性能基线。
14. Regression Corpus。
15. M2 阶段验收和交付标准。

完成 M2-010 后，M2 规范系列正式收敛，进入 M3：IR & Analysis。