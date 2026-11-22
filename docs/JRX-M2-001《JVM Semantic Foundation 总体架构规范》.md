# JRX-M2-001《JVM Semantic Foundation 总体架构规范》

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M2-001 |
| 文档名称 | JVM Semantic Foundation 总体架构规范 |
| 所属阶段 | M2 — JVM Semantic Foundation |
| 所属模块 | Core Engine / JVM Semantic |
| 技术栈 | Rust |
| 前置规范 | JRX-M1-001 ～ JRX-M1-009 |
| 关联规范 | JRX-CORE-003、JRX-CORE-004、JRX-CORE-006、JRX-CORE-007、JRX-CORE-008 |
| 后续规范 | JRX-M2-002《JVM Instruction Semantic Model 规范》 |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

M1 已经建立 Java Class 文件的结构化解析能力。

Classveil 能够获得：

- ClassFile。
- Constant Pool。
- MethodInfo。
- CodeAttribute。
- Instruction。
- ExceptionHandler。
- InstructionBoundaryMap。
- ValidationReport。

但这些信息仍然主要属于字节码结构层。

例如，M1 可以识别：

```text
iload_0
iconst_1
iadd
istore_0
```

却不能仅凭原始 Opcode 判断：

- 局部变量 0 中保存的是什么验证类型。
- 操作数栈当前包含什么值。
- `iadd` 的输入是否满足整数运算约束。
- `iadd` 执行后栈状态如何变化。
- `istore_0` 是否满足局部变量槽位约束。

这些问题需要 JVM 语义模型解决。

M2 的核心任务是建立 JVM 指令的静态语义表达体系。

## 1.2 建设目标

建立统一的 JVM Semantic Foundation，覆盖：

1. JVM 指令语义模型。
2. 操作数栈抽象模型。
3. 局部变量抽象模型。
4. JVM Verification Type System。
5. 指令 Stack Effect。
6. Frame State。
7. Method Execution Context。
8. StackMapTable 语义支持。
9. 指令语义校验。
10. 后续 IR 与分析层的语义输入接口。

## 1.3 核心设计原则

| 原则 | 说明 |
|---|---|
| Specification Driven | 以 JVM Specification 为语义依据 |
| Static Analysis | 只分析，不执行目标程序 |
| Explicit Semantics | 每条指令具有明确语义定义 |
| Typed State | 栈和局部变量状态具有验证类型 |
| Deterministic | 相同输入产生确定的语义结果 |
| Version Aware | 语义规则考虑 Class 文件版本 |
| Separation of Concerns | 语义定义、状态模型和分析算法分离 |
| Reusable | 为 M3 的 IR 与分析提供统一基础 |

---

# 2. M2 范围与边界

## 2.1 M2 负责的能力

| 能力域 | 说明 |
|---|---|
| Instruction Semantics | JVM 指令语义定义 |
| Operand Stack | 操作数栈状态 |
| Local Variables | 局部变量槽位状态 |
| Verification Types | JVM 验证类型 |
| Stack Effect | 指令栈状态变化规则 |
| Frame State | 方法执行帧抽象状态 |
| Invocation Semantics | 方法调用状态变化 |
| Exception Semantics | 异常相关语义基础 |
| StackMap Semantics | StackMapTable 类型状态 |
| Semantic Validation | 静态语义约束验证 |

## 2.2 M2 不负责的能力

| 能力 | 所属阶段 |
|---|---|
| Control Flow Graph | M3 |
| Basic Block | M3 |
| SSA | M3 |
| Data Flow Analysis | M3 |
| Reaching Definitions | M3 |
| Type Inference | M3 |
| Variable Recovery | M4 |
| Java AST | M4 |
| Source Code Generation | M4 |
| 目标程序实际执行 | 不属于 Classveil 核心反编译引擎 |

## 2.3 关键区分

M2 可以定义分支指令的控制转移语义，但不负责建立完整 CFG。

M2 可以定义类型状态合并所需要的规则，但不负责实现 M3 的全方法数据流固定点算法。

M2 可以描述方法调用对当前抽象栈状态的影响，但不调用目标方法。

---

# 3. JVM Semantic 总体架构

## 3.1 六个核心组成部分

| 组成部分 | 职责 |
|---|---|
| Semantic Registry | 管理 Opcode 语义定义 |
| Verification Type System | 定义 JVM 验证类型 |
| Operand Stack Model | 描述操作数栈状态 |
| Local Variable Model | 描述局部变量状态 |
| Frame State Model | 统一表达方法帧状态 |
| Semantic Validator | 检查指令语义约束 |

## 3.2 总体架构图

```mermaid
flowchart TD
    A["M1 Class Model"] --> B["Semantic Input Adapter"]
    B --> C["JVM Semantic Foundation"]

    C --> D["Instruction Semantic Registry"]
    C --> E["Verification Type System"]
    C --> F["Operand Stack Model"]
    C --> G["Local Variable Model"]
    C --> H["Frame State Model"]

    D --> I["Semantic Evaluator"]
    E --> I
    F --> I
    G --> I
    H --> I

    I --> J["Semantic Validation"]
    J --> K["Semantic Result"]

    K --> L["M3 IR & Analysis"]
```

## 3.3 数据流

输入：

- ClassFile。
- MethodInfo。
- CodeAttribute。
- Instruction Sequence。
- Constant Pool。
- ClassFileVersion。

输出：

- Instruction Semantic Result。
- Abstract Operand Stack State。
- Abstract Local Variable State。
- Frame State。
- Semantic Diagnostics。
- M3 可消费的语义描述。

---

# 4. Semantic Input Adapter

## 4.1 设计目标

M2 不应直接依赖 M1 的内部解析器实现细节。

应建立适配层，将 M1 的结构模型转换为 M2 使用的语义输入。

## 4.2 输入模型

```rust
pub struct SemanticMethodInput<'a> {
    pub class_file: &'a ClassFile,
    pub method: &'a MethodInfo,
    pub code: &'a CodeAttribute,
    pub version: ClassFileVersion,
}
```

## 4.3 输入约束

进入 Semantic Foundation 前，必须确认：

- Class 文件解析成功。
- Method 结构完整。
- Code Attribute 可用。
- Instruction 解码完成。
- 指令边界已经建立。
- Constant Pool 可以安全访问。

M1 结构错误不能被 M2 静默修复。

## 4.4 结构与语义分离

M1 的 Instruction 表达：

- Opcode。
- Offset。
- Length。
- Operands。
- Raw Range。

M2 的 Instruction Semantic Definition 表达：

- 输入验证类型。
- 栈消费规则。
- 栈产生规则。
- 局部变量读写规则。
- 类型约束。
- 控制转移类别。
- 异常行为类别。

两者不能合并成一个模型。

---

# 5. Verification Type System

## 5.1 设计目标

建立 JVM 字节码验证所使用的抽象类型体系。

该体系不是 Java 源码类型系统的简单复制。

JVM Verification Type 主要用于表达：

- 操作数栈上的值。
- 局部变量槽位中的值。
- 方法参数状态。
- 对象初始化状态。
- 类型状态兼容关系。

## 5.2 基础类型

建议定义：

```rust
pub enum VerificationType {
    Top,
    Integer,
    Float,
    Long,
    Double,
    Null,
    Object(ObjectType),
    UninitializedThis,
    Uninitialized(UninitializedObject),
    ReturnAddress,
}
```

注意：

- `Top` 用于表达不可用或无法确定的验证槽位状态。
- `Integer` 对应 JVM 验证类型中的整数类别，并不等于 Java 源码中的单一 `int`。
- `Long` 和 `Double` 在局部变量槽位模型中需要正确处理双槽位规则。
- `Uninitialized` 用于表达尚未完成初始化的对象引用。
- `ReturnAddress` 用于处理历史 `jsr`/`ret` 相关验证类型；实际支持必须结合 Class 版本和指令适用规则。

## 5.3 ObjectType

```rust
pub struct ObjectType {
    pub class_name: String,
}
```

正式实现应明确内部名称与数组描述符的表达方式。

不能将 JVM 内部类名、Java 源码限定名和 Descriptor 字符串混为一谈。

## 5.4 UninitializedObject

```rust
pub struct UninitializedObject {
    pub new_instruction_offset: CodeOffset,
}
```

该偏移用于关联创建未初始化对象的 `new` 指令。

## 5.5 验证类型与 Java 类型的关系

| JVM Verification Type | Java 源码类型关系 |
|---|---|
| Integer | boolean、byte、char、short、int 等相关整数类别 |
| Float | float |
| Long | long |
| Double | double |
| Object | 类、接口或数组引用 |
| Null | null 引用状态 |
| Uninitialized | 尚未初始化的对象引用 |
| Top | 不可用或不确定的验证状态 |

不能在 M2 直接将 Integer 映射为 Java `int`，因为源码级精确类型恢复属于后续分析。

---

# 6. Operand Stack Model

## 6.1 设计目标

表达 JVM 方法执行过程中操作数栈的抽象状态。

M2 不执行真实指令，而是根据语义规则对抽象状态进行转换。

## 6.2 栈模型

```rust
pub struct OperandStack {
    pub values: Vec<VerificationType>,
    pub max_stack: u16,
}
```

这里的 `values` 表达验证值序列。

正式实现必须明确 JVM 操作数栈的 value 与 slot 计量关系，不能直接把 Vec 长度当作 max_stack 比较值。

## 6.3 栈状态

```rust
pub struct OperandStackState {
    pub values: Vec<VerificationType>,
}
```

## 6.4 栈操作

```rust
pub trait OperandStackOperations {
    fn push(
        &mut self,
        value: VerificationType,
    ) -> Result<(), SemanticError>;

    fn pop(
        &mut self,
    ) -> Result<VerificationType, SemanticError>;

    fn peek(
        &self,
    ) -> Result<&VerificationType, SemanticError>;
}
```

## 6.5 栈约束

必须验证：

- 不允许栈下溢。
- 不允许超过 max_stack。
- 指令消费的值必须满足类型约束。
- 指令产生的值必须符合语义定义。
- long/double 的 slot 计量必须正确。
- dup、swap 等指令必须遵守 JVM 类型分类约束。

## 6.6 栈变化示例

输入：

```text
iconst_1
iconst_2
iadd
```

抽象状态：

| 指令 | 执行前栈 | 执行后栈 |
|---|---|---|
| iconst_1 | [] | [Integer] |
| iconst_2 | [Integer] | [Integer, Integer] |
| iadd | [Integer, Integer] | [Integer] |

这里的状态变化只是静态抽象转换，不代表执行目标程序。

---

# 7. Local Variable Model

## 7.1 设计目标

表达 JVM 方法局部变量表中的验证状态。

局部变量表是按 Slot 编号访问的。

## 7.2 数据模型

```rust
pub struct LocalVariableState {
    pub slots: Vec<LocalVariableSlot>,
}
```

```rust
pub enum LocalVariableSlot {
    Value(VerificationType),
    SecondSlot,
    Unusable,
}
```

## 7.3 双槽位规则

Long 和 Double 占用两个连续局部变量槽位。

例如：

```text
slot 0: Integer
slot 1: Long
slot 2: SecondSlot
slot 3: Object
```

`SecondSlot` 用于表达双槽位值占据的第二个槽位。

正式实现必须明确写入覆盖、局部变量失效和双槽位关联规则。

## 7.4 局部变量操作

包括：

- iload。
- lload。
- fload。
- dload。
- aload。
- istore。
- lstore。
- fstore。
- dstore。
- astore。
- iinc。

## 7.5 参数初始化

方法初始局部变量状态由以下信息确定：

- 方法是否为 static。
- 方法所属 Class。
- 方法描述符。
- 实例方法的 this。
- 参数顺序。
- long/double 双槽位规则。
- 构造方法的未初始化 this 状态。

构造方法中的 this 在完成初始化前不能简单视为普通已初始化对象引用。

---

# 8. Instruction Semantic Model

## 8.1 设计目标

为每条 JVM 指令建立明确的语义定义。

不能只依靠 Opcode 名称推断指令行为。

## 8.2 定义模型

```rust
pub struct InstructionSemanticDefinition {
    pub opcode: Opcode,
    pub mnemonic: &'static str,
    pub stack_effect: StackEffect,
    pub local_effect: LocalVariableEffect,
    pub control_effect: ControlEffect,
    pub exception_behavior: ExceptionBehavior,
}
```

## 8.3 StackEffect

```rust
pub enum StackEffect {
    None,
    Push(VerificationTypeRule),
    Pop(VerificationTypeRule),
    Transform(StackTransform),
    Custom(SemanticRuleId),
}
```

该定义是总体结构建议。

具体指令可能具有复杂的输入类型、输出类型及栈元素组合规则，需要在 JRX-M2-002 和 JRX-M2-006 中定义。

## 8.4 LocalVariableEffect

```rust
pub enum LocalVariableEffect {
    None,
    Read(LocalVariableAccess),
    Write(LocalVariableAccess),
    ReadWrite(LocalVariableAccess),
    Custom(SemanticRuleId),
}
```

## 8.5 ControlEffect

```rust
pub enum ControlEffect {
    FallThrough,
    ConditionalBranch,
    UnconditionalBranch,
    Switch,
    Return,
    Throw,
    Subroutine,
}
```

这里仅用于表达指令控制转移类别，不建立 CFG。

## 8.6 ExceptionBehavior

```rust
pub enum ExceptionBehavior {
    CannotThrow,
    MayThrow,
    AlwaysThrows,
    Custom(SemanticRuleId),
}
```

异常行为必须以 JVM 指令规范为依据。

该模型不是异常概率，也不是对具体运行时异常结果的预测。

---

# 9. Frame State

## 9.1 设计目标

Frame State 统一表达某个方法指令位置的抽象验证状态。

## 9.2 数据模型

```rust
pub struct FrameState {
    pub locals: LocalVariableState,
    pub stack: OperandStackState,
}
```

## 9.3 Frame State 快照

建议支持：

- 初始 Frame。
- 指令执行前 Frame。
- 指令执行后 Frame。
- 分支目标 Frame。
- 异常处理入口 Frame。

## 9.4 方法初始状态

根据方法描述符和 Access Flags 建立初始 Frame。

实例方法：

```text
locals:
  0 = this
  1... = parameters

stack:
  empty
```

静态方法：

```text
locals:
  0... = parameters

stack:
  empty
```

构造方法必须考虑 `UninitializedThis`。

## 9.5 Frame 状态边界

M2 负责定义 Frame State 及其局部转换。

M3 负责将这些状态组织到 CFG 中，并实现跨基本块的状态传播与合并算法。

---

# 10. Semantic Evaluator

## 10.1 设计目标

将 Instruction Semantic Definition 应用到 Frame State，得到新的抽象状态。

## 10.2 处理流程

```mermaid
flowchart TD
    A["Instruction"] --> B["Resolve Semantic Definition"]
    B --> C["Load Frame State"]
    C --> D["Check Input Types"]
    D --> E{"Valid?"}
    E -->|No| F["Semantic Diagnostic"]
    E -->|Yes| G["Apply Stack Effect"]
    G --> H["Apply Local Variable Effect"]
    H --> I["Build Output Frame"]
    I --> J["Semantic Result"]
```

## 10.3 Evaluator 接口

```rust
pub trait SemanticEvaluator {
    fn evaluate(
        &self,
        instruction: &Instruction,
        state: &FrameState,
        context: &MethodSemanticContext,
    ) -> Result<FrameState, SemanticError>;
}
```

## 10.4 设计约束

- 不执行目标指令。
- 不读取目标进程状态。
- 不创建真实 JVM 对象。
- 不执行方法调用。
- 不进行网络或文件副作用。
- 不修改原始 Class Model。
- 所有转换均基于显式输入状态。

---

# 11. Method Semantic Context

## 11.1 数据模型

```rust
pub struct MethodSemanticContext<'a> {
    pub class_file: &'a ClassFile,
    pub method: &'a MethodInfo,
    pub code: &'a CodeAttribute,
    pub constant_pool: &'a ConstantPool,
    pub version: ClassFileVersion,
}
```

## 11.2 职责

提供语义求值所需的上下文：

- 方法描述符。
- 方法访问标志。
- 当前 Class。
- Constant Pool。
- Class 文件版本。
- Code 属性。
- 异常处理表。

## 11.3 方法调用

M2 需要定义：

- invokevirtual。
- invokespecial。
- invokestatic。
- invokeinterface。
- invokedynamic。

方法调用语义需要解析调用目标的描述符，确定：

- 参数数量。
- 参数验证类型。
- 接收者要求。
- 返回类型。
- 操作数栈变化。

但不执行目标方法，也不要求解析完整调用图。

---

# 12. StackMapTable 集成

## 12.1 设计目标

StackMapTable 提供 JVM 字节码验证所需的类型状态信息。

M2 应能够将其转换为统一的 Frame State 表达。

## 12.2 核心模型

```rust
pub struct StackMapFrame {
    pub offset: CodeOffset,
    pub locals: Vec<VerificationType>,
    pub stack: Vec<VerificationType>,
}
```

实际解析时还需要遵循 JVM 规范的压缩 Frame 格式及相对偏移计算规则。

## 12.3 集成关系

```mermaid
flowchart TD
    A["StackMapTable Attribute"] --> B["StackMap Parser"]
    B --> C["Verification Type Resolver"]
    C --> D["Frame State"]
    E["Initial Method Frame"] --> D
    F["Semantic Evaluator"] --> G["Inferred Frame State"]
    D --> H["Frame Consistency Check"]
    G --> H
```

## 12.4 M2 范围

M2 负责：

- Verification Type 模型。
- StackMapFrame 结构。
- StackMapFrame 到 FrameState 的转换。
- 单个 Frame 的结构和类型约束检查。
- 与语义推导状态进行必要的一致性比较。

M3 负责：

- CFG 上的状态传播。
- 控制流合并。
- 完整的数据流固定点分析。

---

# 13. 与 M1、M3 的接口

## 13.1 M1 输入

| M1 输出 | M2 使用方式 |
|---|---|
| ClassFile | 类上下文 |
| ConstantPool | 引用解析 |
| MethodInfo | 方法上下文 |
| CodeAttribute | 方法代码 |
| Instruction | 语义输入 |
| ExceptionHandler | 异常处理上下文 |
| StackMapTable | 类型状态信息 |
| ClassFileVersion | 版本语义约束 |

## 13.2 M2 输出

| 输出 | M3 用途 |
|---|---|
| InstructionSemanticDefinition | 指令语义 |
| VerificationType | 类型状态 |
| OperandStackState | 栈状态 |
| LocalVariableState | 局部变量状态 |
| FrameState | 基本块状态 |
| StackEffect | 指令转换 |
| ControlEffect | 控制流类别 |
| SemanticDiagnostic | 分析诊断 |

## 13.3 接口原则

M3 不应重新实现 JVM 指令语义。

M3 应复用 M2 的语义定义与验证类型模型。

M2 也不应依赖 M3 的 CFG 或 SSA 实现。

---

# 14. Rust Workspace 模块建议

```text
crates/
├── classveil-semantic/
│   └── src/
│       ├── lib.rs
│       ├── input/
│       │   ├── mod.rs
│       │   └── adapter.rs
│       ├── instruction/
│       │   ├── mod.rs
│       │   ├── definition.rs
│       │   ├── registry.rs
│       │   └── evaluator.rs
│       ├── types/
│       │   ├── mod.rs
│       │   ├── verification_type.rs
│       │   ├── object_type.rs
│       │   └── compatibility.rs
│       ├── stack/
│       │   ├── mod.rs
│       │   └── model.rs
│       ├── locals/
│       │   ├── mod.rs
│       │   └── model.rs
│       ├── frame/
│       │   ├── mod.rs
│       │   ├── state.rs
│       │   └── method_context.rs
│       ├── stack_map/
│       │   ├── mod.rs
│       │   └── resolver.rs
│       ├── validation/
│       │   ├── mod.rs
│       │   └── validator.rs
│       └── diagnostics/
│           └── mod.rs
```

以上为逻辑模块建议。最终 Crate 拆分必须遵守 JRX-TECH-003 的依赖治理原则，不能仅为目录完整性而过度拆分 Crate。

---

# 15. 依赖约束

## 15.1 允许依赖

- M1 Class Model。
- M1 Instruction Model。
- M1 Constant Pool Model。
- M1 Attribute Model。
- M1 Diagnostic 基础设施。

## 15.2 禁止依赖

- Desktop UI。
- CLI Presentation。
- Agent Skill。
- 目标 JVM。
- 目标 Java 程序运行环境。
- M3 CFG 实现。
- M4 Java AST 实现。
- 外部反编译器运行时。

## 15.3 依赖方向

```mermaid
flowchart TD
    A["M1 Class Foundation"] --> B["M2 JVM Semantic Foundation"]
    B --> C["M3 IR & Analysis"]
    C --> D["M4 Source Recovery"]

    E["Application Services"] --> A
    E --> B
    E --> C
    E --> D
```

Application Services 负责编排，不得将业务逻辑复制到各 Presentation 层。

---

# 16. 安全与确定性

## 16.1 安全要求

- 不执行目标字节码。
- 不调用目标方法。
- 不创建目标 JVM 对象。
- 不加载目标 Class 到 JVM。
- 不访问目标程序外部资源。
- 不允许恶意输入导致无界内存分配。
- 所有递归和集合增长受资源预算控制。

## 16.2 确定性

相同 Class Model、Method Context、初始 Frame State 和语义版本必须产生相同结果。

## 16.3 错误隔离

区分：

- 输入结构错误。
- Verification Type 错误。
- 栈状态错误。
- 局部变量状态错误。
- 指令语义错误。
- 工具不支持的语义。

工具不支持某项语义不能伪装成 Class 文件非法。

---

# 17. 测试与验收

## 17.1 单元测试

覆盖：

- VerificationType。
- OperandStack。
- LocalVariableState。
- FrameState。
- InstructionSemanticDefinition。
- StackEffect。
- MethodSemanticContext。

## 17.2 语义测试

必须覆盖：

- 常量加载。
- 局部变量读取。
- 局部变量写入。
- 算术运算。
- 类型转换。
- 比较运算。
- 条件分支。
- 无条件分支。
- 方法调用。
- 对象创建。
- 对象初始化。
- 数组操作。
- 异常抛出。
- 返回指令。
- Switch。
- Stack manipulation 指令。

## 17.3 验收标准

- [ ] M1 输入适配层完成。
- [ ] Verification Type 模型完成。
- [ ] Operand Stack 模型完成。
- [ ] Local Variable 模型完成。
- [ ] Frame State 模型完成。
- [ ] Semantic Registry 架构完成。
- [ ] Semantic Evaluator 架构完成。
- [ ] Method Context 完成。
- [ ] StackMapTable 语义接口完成。
- [ ] M3 输入输出接口明确。
- [ ] 不执行目标 Java 程序。
- [ ] 测试结果可重复。

---

# 18. 架构决策总结

| 决策编号 | 决策内容 |
|---|---|
| M2-ADR-001 | M2 建立独立 JVM Semantic Foundation |
| M2-ADR-002 | JVM 指令语义与 M1 原始指令结构分离 |
| M2-ADR-003 | 使用统一 Verification Type System |
| M2-ADR-004 | Operand Stack 使用独立抽象模型 |
| M2-ADR-005 | Local Variable 使用独立 Slot 模型 |
| M2-ADR-006 | Long/Double 双槽位规则必须显式建模 |
| M2-ADR-007 | Frame State 统一表达局部变量与操作数栈 |
| M2-ADR-008 | Instruction Semantic Registry 作为指令语义定义来源 |
| M2-ADR-009 | Semantic Evaluator 只进行静态抽象状态转换 |
| M2-ADR-010 | Method Semantic Context 提供方法语义上下文 |
| M2-ADR-011 | StackMapTable 转换为统一 Frame State |
| M2-ADR-012 | M2 不实现完整 CFG 和数据流固定点算法 |
| M2-ADR-013 | M3 必须复用 M2 的语义模型 |
| M2-ADR-014 | Semantic Foundation 不执行目标 Java 程序 |

---

# 19. 下一篇规范

**JRX-M2-002《JVM Instruction Semantic Model 规范》**

重点定义：

1. JVM 指令语义分类。
2. Opcode 与 Semantic Definition 的映射。
3. 指令输入和输出类型。
4. 操作数栈消费与产生规则。
5. 局部变量读写语义。
6. 分支、返回与异常语义。
7. 方法调用语义。
8. 对象创建和初始化语义。
9. 全部受支持 Opcode 的语义覆盖矩阵。
10. Rust Semantic Registry 实现接口。

本篇完成后，M2 将从总体架构进入具体指令语义定义。