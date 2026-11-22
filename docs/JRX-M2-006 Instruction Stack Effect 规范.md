# JRX-M2-006 Instruction Stack Effect 规范

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M2-006 |
| 文档名称 | Instruction Stack Effect 规范 |
| 所属阶段 | M2 — JVM Semantic Foundation |
| 所属模块 | Core Engine / JVM Semantic / Stack Effect |
| 前置规范 | JRX-M1-007、JRX-M2-002、JRX-M2-003、JRX-M2-004、JRX-M2-005 |
| 后续规范 | JRX-M2-007、JRX-M2-009 |
| 技术语言 | Rust |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

JVM 指令执行过程中，操作数栈会发生变化。

例如：

```text
iconst_1
iconst_2
iadd
istore_0
```

栈变化：

```text
Instruction    Before Stack    After Stack
------------------------------------------------
iconst_1       []               [Integer]
iconst_2       [Integer]        [Integer, Integer]
iadd           [Integer, Integer] [Integer]
istore_0       [Integer]        []
```

M2-002 已经定义 JVM 指令语义分类。

M2-003 已经定义 Operand Stack Model。

M2-005 已经定义 Verification Type System。

本规范负责建立三者之间的统一 Stack Effect 契约。

## 1.2 建设目标

1. 定义 Stack Effect 模型。
2. 定义 Stack Pop / Push 类型契约。
3. 定义 Category 1 / Category 2 约束。
4. 建立 Opcode 与 Stack Effect 映射。
5. 定义常量加载指令 Stack Effect。
6. 定义局部变量指令 Stack Effect。
7. 定义数组操作 Stack Effect。
8. 定义栈操作指令 Stack Effect。
9. 定义算术和类型转换 Stack Effect。
10. 定义比较和分支 Stack Effect。
11. 定义字段访问 Stack Effect。
12. 定义方法调用 Stack Effect。
13. 定义 InvokeDynamic Stack Effect。
14. 定义返回和异常指令 Stack Effect。
15. 建立 Stack Effect Registry。
16. 建立可测试的 Stack Transition API。

## 1.3 设计原则

| 原则 | 说明 |
|---|---|
| Declarative | Stack Effect 尽可能声明式描述 |
| Type Aware | 使用 Verification Type |
| Opcode Complete | 覆盖受支持 Opcode |
| Descriptor Driven | 方法与字段操作由 Descriptor 驱动 |
| Category Aware | 严格处理 Category 1/2 |
| Context Aware | 允许依赖 Method Context |
| Atomic | 状态转换原子化 |
| Deterministic | 相同输入得到相同输出 |
| Specification Driven | 以 JVMS 为最终依据 |

---

# 2. Stack Effect 概念模型

## 2.1 定义

Stack Effect 描述一条 JVM 指令对 Operand Stack 的影响。

主要包括：

- 输入值数量。
- 输入值类型。
- 输入值顺序。
- 输出值数量。
- 输出值类型。
- Category 约束。
- 类型兼容约束。
- 是否允许特定特殊类型。

## 2.2 基础模型

例如：

```text
iadd
```

Stack Effect：

```text
Input:
    Integer
    Integer

Output:
    Integer
```

例如：

```text
ladd
```

Stack Effect：

```text
Input:
    Long
    Long

Output:
    Long
```

注意：

Long 在 Operand Stack 中是一个 Value，但属于 Category 2。

## 2.3 Stack Effect 与 Slot 数量

| 指令 | Pop Values | Pop Slots | Push Values | Push Slots |
|---|---:|---:|---:|---:|
| iadd | 2 | 2 | 1 | 1 |
| ladd | 2 | 4 | 1 | 2 |
| fadd | 2 | 2 | 1 | 1 |
| dadd | 2 | 4 | 1 | 2 |
| dup | 1 | 1 | 2 | 2 |
| dup2 | 1 或 2 | 2 | 2 或 3 | 4 |

`dup2` 的输入输出取决于 Category 组合，不能仅使用固定 Pop/Push 数量表示。

---

# 3. 核心数据模型

## 3.1 StackEffect

```rust
pub struct StackEffect {
    pub inputs: Vec<StackValueConstraint>,
    pub outputs: Vec<StackOutput>,
    pub control: StackControlEffect,
}
```

## 3.2 StackValueConstraint

```rust
pub enum StackValueConstraint {
    Exact(VerificationType),
    Category1,
    Category2,
    Reference,
    InitializedReference,
    ArrayReference,
    AnyLegalValue,
}
```

说明：

| 约束 | 含义 |
|---|---|
| Exact | 必须匹配指定验证类型 |
| Category1 | 必须为 Category 1 |
| Category2 | 必须为 Category 2 |
| Reference | 必须符合引用类型要求 |
| InitializedReference | 必须为已初始化引用 |
| ArrayReference | 必须为合法数组引用 |
| AnyLegalValue | 允许当前上下文中合法的值 |

实际执行时，AnyLegalValue 仍必须经过指令特定的验证规则，不能理解为不做检查。

## 3.3 StackOutput

```rust
pub enum StackOutput {
    Fixed(VerificationType),
    FromInput {
        input_index: usize,
    },
    Derived(DerivedStackType),
}
```

## 3.4 DerivedStackType

```rust
pub enum DerivedStackType {
    FieldDescriptor,
    MethodReturnDescriptor,
    ArrayComponentType,
    NumericPromotion,
    InitializedReference,
}
```

复杂指令的输出类型由输入类型或 Descriptor 决定。

## 3.5 StackControlEffect

```rust
pub enum StackControlEffect {
    Continue,
    ConditionalBranch,
    UnconditionalBranch,
    SwitchBranch,
    MethodReturn,
    Throw,
    SubroutineReturn,
}
```

该字段描述控制流类别，不负责建立 CFG。

## 3.6 输入顺序

Stack Effect 的 inputs 使用从栈顶向栈底的顺序。

例如：

```text
Stack:
    [Integer, Float]
              ↑ Top
```

Pop 顺序：

```text
Float
Integer
```

定义顺序必须统一，避免不同指令实现产生方向歧义。

---

# 4. Stack Effect 执行模型

## 4.1 执行流程

```mermaid
flowchart TD
    A["Instruction"] --> B["Resolve Stack Effect"]
    B --> C["Read Input Stack"]
    C --> D["Validate Input Count"]
    D --> E["Validate Verification Types"]
    E --> F["Validate Category Constraints"]
    F --> G["Resolve Dynamic Outputs"]
    G --> H["Apply Stack Transition"]
    H --> I["Validate max_stack"]
    I --> J["Commit Result"]
```

## 4.2 执行接口

```rust
pub fn apply_stack_effect(
    stack: &OperandStackState,
    effect: &ResolvedStackEffect,
    max_stack: u16,
) -> Result<OperandStackState, StackEffectError>;
```

输入状态必须保持不可变。

输出状态只有在所有验证完成后才可返回。

## 4.3 ResolvedStackEffect

```rust
pub struct ResolvedStackEffect {
    pub inputs: Vec<ResolvedStackInput>,
    pub outputs: Vec<VerificationType>,
    pub control: StackControlEffect,
}
```

ResolvedStackEffect 是根据 Instruction、Method Context 和 Descriptor 解析后的实际契约。

## 4.4 动态解析

以下指令的 Stack Effect 不能仅依赖 Opcode：

- getfield。
- putfield。
- getstatic。
- putstatic。
- invokevirtual。
- invokespecial。
- invokestatic。
- invokeinterface。
- invokedynamic。
- aaload。
- aastore。

必须结合 Class、Method、Field Descriptor 等信息。

---

# 5. 常量加载指令

## 5.1 常量指令

| 指令 | 输出类型 |
|---|---|
| nop | 无 |
| aconst_null | Null |
| iconst_m1 至 iconst_5 | Integer |
| lconst_0、lconst_1 | Long |
| fconst_0 至 fconst_2 | Float |
| dconst_0、dconst_1 | Double |
| bipush | Integer |
| sipush | Integer |
| ldc | 由 Constant Pool 决定 |
| ldc_w | 由 Constant Pool 决定 |
| ldc2_w | Long 或 Double |

## 5.2 ldc 动态类型

ldc 类型由 Constant Pool 条目决定。

需要覆盖：

- Integer。
- Float。
- String。
- Class。
- MethodType。
- MethodHandle。
- Dynamic。

Dynamic 常量的类型由其字段描述符决定。

## 5.3 ldc2_w

必须验证 Constant Pool 条目对应 Category 2 类型。

不允许将任意 Constant Pool 项目作为 Long 或 Double 压入栈。

---

# 6. Local Variable 指令

## 6.1 Load

| 指令 | 输入 | 输出 |
|---|---|---|
| iload | Local Integer | Integer |
| lload | Local Long | Long |
| fload | Local Float | Float |
| dload | Local Double | Double |
| aload | 合法引用 | 对应引用类型 |

Load 指令不消费原局部变量值。

## 6.2 Store

| 指令 | 输入 | 输出 |
|---|---|---|
| istore | Integer | 无 |
| lstore | Long | 无 |
| fstore | Float | 无 |
| dstore | Double | 无 |
| astore | 合法引用 | 无 |

Store 同时修改 LocalVariableState。

因此实际执行不能只调用 Operand Stack Effect，还必须执行 Frame State 转换。

## 6.3 iinc

iinc：

- 不消费 Operand Stack。
- 不产生 Operand Stack。
- 读取指定 Integer 局部变量。
- 计算 JVM int 增量结果。
- 更新 LocalVariableState。

其栈效应为空。

## 6.4 wide

wide 不产生独立 Stack Effect。

应使用扩展后的 Load、Store 或 iinc 指令语义。

---

# 7. Array 指令

## 7.1 数组读取

| 指令 | 输入（栈顶到栈底） | 输出 |
|---|---|---|
| iaload | Integer index, int[] reference | Integer |
| laload | Integer index, long[] reference | Long |
| faload | Integer index, float[] reference | Float |
| daload | Integer index, double[] reference | Double |
| aaload | Integer index, reference[] | 组件引用类型 |
| baload | Integer index, byte[] / boolean[] | Integer |
| caload | Integer index, char[] | Integer |
| saload | Integer index, short[] | Integer |

数组引用为 Null 时，指令执行可能产生异常。Stack Effect 描述正常完成路径，不负责模拟异常对象的实际抛出过程。

## 7.2 数组写入

| 指令 | 输入（栈顶到栈底） | 输出 |
|---|---|---|
| iastore | Integer value, Integer index, int[] | 无 |
| lastore | Long value, Integer index, long[] | 无 |
| fastore | Float value, Integer index, float[] | 无 |
| dastore | Double value, Integer index, double[] | 无 |
| aastore | Reference value, Integer index, reference[] | 无 |
| bastore | Integer value, Integer index, byte[] / boolean[] | 无 |
| castore | Integer value, Integer index, char[] | 无 |
| sastore | Integer value, Integer index, short[] | 无 |

## 7.3 aaload 动态类型

例如：

```text
String[] -> aaload -> String
```

但若数组组件类型无法确定，必须保留相应的不确定性。

不能一律输出 Object 并丢弃已有数组类型信息。

## 7.4 数组创建

| 指令 | 输入 | 输出 |
|---|---|---|
| newarray | Integer count | 对应基本类型数组引用 |
| anewarray | Integer count | 对应引用数组 |
| multianewarray | 指定数量的 Integer dimensions | 对应多维数组引用 |

newarray 和 anewarray 可能因负数长度产生异常。

multianewarray 必须校验维度数量和数组描述符。

---

# 8. Operand Stack 操作指令

## 8.1 指令列表

- pop。
- pop2。
- dup。
- dup_x1。
- dup_x2。
- dup2。
- dup2_x1。
- dup2_x2。
- swap。

## 8.2 Category 约束

必须按照 JVMS 规定处理全部合法 Category 组合。

示例：

```text
dup:
    ..., value1
    ->
    ..., value1, value1
```

要求 value1 为 Category 1。

```text
pop2:
    ..., value1
    ->
    ...
```

允许：

- 一个 Category 2。
- 两个 Category 1。

```text
swap:
    ..., value2, value1
    ->
    ..., value1, value2
```

两个值都必须为 Category 1。

## 8.3 复杂操作

dup_x2、dup2_x1、dup2_x2 必须逐一实现 JVMS 定义的合法形式。

不能只用固定的 Pop 两个、Push 两个等简单计数模型实现。

## 8.4 专用执行器

建议为复杂栈操作提供独立执行函数：

```rust
pub fn execute_stack_manipulation(
    stack: &OperandStackState,
    opcode: StackManipulationOpcode,
) -> Result<OperandStackState, StackEffectError>;
```

该执行器仍然属于 Stack Effect 子系统，不得绕过 OperandStack 的容量、Category 和原子性规则。

---

# 9. 算术指令

## 9.1 二元算术

| 指令 | 输入 | 输出 |
|---|---|---|
| iadd | Integer, Integer | Integer |
| isub | Integer, Integer | Integer |
| imul | Integer, Integer | Integer |
| idiv | Integer, Integer | Integer |
| irem | Integer, Integer | Integer |
| ladd | Long, Long | Long |
| lsub | Long, Long | Long |
| lmul | Long, Long | Long |
| ldiv | Long, Long | Long |
| lrem | Long, Long | Long |
| fadd | Float, Float | Float |
| fsub | Float, Float | Float |
| fmul | Float, Float | Float |
| fdiv | Float, Float | Float |
| frem | Float, Float | Float |
| dadd | Double, Double | Double |
| dsub | Double, Double | Double |
| dmul | Double, Double | Double |
| ddiv | Double, Double | Double |
| drem | Double, Double | Double |

## 9.2 一元运算

| 指令 | 输入 | 输出 |
|---|---|---|
| ineg | Integer | Integer |
| lneg | Long | Long |
| fneg | Float | Float |
| dneg | Double | Double |

## 9.3 位运算

| 指令 | 输入 | 输出 |
|---|---|---|
| iand | Integer, Integer | Integer |
| ior | Integer, Integer | Integer |
| ixor | Integer, Integer | Integer |
| land | Long, Long | Long |
| lor | Long, Long | Long |
| lxor | Long, Long | Long |

## 9.4 位移运算

| 指令 | 输入（栈顶到栈底） | 输出 |
|---|---|---|
| ishl | Integer shift, Integer value | Integer |
| ishr | Integer shift, Integer value | Integer |
| iushr | Integer shift, Integer value | Integer |
| lshl | Integer shift, Long value | Long |
| lshr | Integer shift, Long value | Long |
| lushr | Integer shift, Long value | Long |

## 9.5 JVM 数值语义

Stack Effect 只负责类型和栈状态。

实际数值运算必须遵循 JVM 语义：

- 整数固定宽度。
- 整数溢出规则。
- 浮点运算规则。
- 除零异常规则。
- 位移距离掩码规则。

不得依赖 Rust debug/release 构建模式隐式决定 JVM 运算结果。

---

# 10. 类型转换指令

## 10.1 数值转换

| 指令 | 输入 | 输出 |
|---|---|---|
| i2l | Integer | Long |
| i2f | Integer | Float |
| i2d | Integer | Double |
| l2i | Long | Integer |
| l2f | Long | Float |
| l2d | Long | Double |
| f2i | Float | Integer |
| f2l | Float | Long |
| f2d | Float | Double |
| d2i | Double | Integer |
| d2l | Double | Long |
| d2f | Double | Float |
| i2b | Integer | Integer |
| i2c | Integer | Integer |
| i2s | Integer | Integer |

i2b、i2c、i2s 的输出仍然是 Integer。

## 10.2 比较指令

| 指令 | 输入 | 输出 |
|---|---|---|
| lcmp | Long, Long | Integer |
| fcmpl | Float, Float | Integer |
| fcmpg | Float, Float | Integer |
| dcmpl | Double, Double | Integer |
| dcmpg | Double, Double | Integer |

比较结果是 JVM int 值。

---

# 11. 条件分支指令

## 11.1 整数条件分支

| 指令 | 输入 | 输出 |
|---|---|---|
| ifeq | Integer | 无 |
| ifne | Integer | 无 |
| iflt | Integer | 无 |
| ifge | Integer | 无 |
| ifgt | Integer | 无 |
| ifle | Integer | 无 |

## 11.2 整数比较分支

| 指令 | 输入 | 输出 |
|---|---|---|
| if_icmpeq | Integer, Integer | 无 |
| if_icmpne | Integer, Integer | 无 |
| if_icmplt | Integer, Integer | 无 |
| if_icmpge | Integer, Integer | 无 |
| if_icmpgt | Integer, Integer | 无 |
| if_icmple | Integer, Integer | 无 |

## 11.3 引用比较

| 指令 | 输入 | 输出 |
|---|---|---|
| if_acmpeq | Reference, Reference | 无 |
| if_acmpne | Reference, Reference | 无 |

引用比较必须遵循 JVM 允许的引用类型规则。

## 11.4 Null 判断

| 指令 | 输入 | 输出 |
|---|---|---|
| ifnull | Reference | 无 |
| ifnonnull | Reference | 无 |

## 11.5 Switch

| 指令 | 输入 | 输出 |
|---|---|---|
| tableswitch | Integer | 无 |
| lookupswitch | Integer | 无 |

Switch 消费一个 Integer，产生多个可能控制流出口。

具体分支目标属于 M3 CFG 分析职责。

---

# 12. 字段访问指令

## 12.1 getstatic

输入：

```text
...
```

输出：

```text
..., field_value
```

输出类型由 Field Descriptor 决定。

## 12.2 putstatic

输入：

```text
..., field_value
```

输出：

```text
...
```

必须检查输入类型与字段描述符兼容。

## 12.3 getfield

输入：

```text
..., objectref
```

输出：

```text
..., field_value
```

需要验证：

- 引用类型合法。
- 字段所属类信息可解析。
- 字段描述符可解析。
- 字段值类型正确。

## 12.4 putfield

输入：

```text
..., value, objectref
```

输出：

```text
...
```

注意 inputs 按栈顶到栈底排列，因此 objectref 是栈顶，value 位于其下方。

必须验证字段值类型和接收者引用。

构造方法中对当前类或父类实例字段的特殊使用规则，必须遵循 JVMS，不可简单套用普通已初始化引用规则。

---

# 13. 方法调用指令

## 13.1 方法调用类型

- invokevirtual。
- invokespecial。
- invokestatic。
- invokeinterface。
- invokedynamic。

## 13.2 Descriptor 驱动

方法调用 Stack Effect 由 Method Descriptor 决定。

例如：

```java
int calculate(long a, String b)
```

描述符：

```text
(JLjava/lang/String;)I
```

参数 Stack Effect：

```text
Input:
    Object(String)
    Long
    Receiver（仅实例调用）

Output:
    Integer
```

## 13.3 实例方法调用

实例调用需要：

- 消费参数值。
- 消费接收者引用。
- 验证参数类型。
- 验证接收者类型。
- 根据返回描述符生成结果。

## 13.4 静态方法调用

invokestatic：

- 消费所有参数。
- 不消费 Receiver。
- 根据返回类型生成结果。

## 13.5 返回类型

| 返回 Descriptor | Stack 输出 |
|---|---|
| V | 无 |
| Z/B/C/S/I | Integer |
| F | Float |
| J | Long |
| D | Double |
| L...; | Object |
| [...] | Object(Array) |

## 13.6 invokespecial

必须考虑：

- 构造方法调用。
- 父类方法调用。
- 私有实例方法调用。
- 未初始化对象引用的特殊规则。

对象初始化不能仅由普通 Stack Effect 完成。

必须由完整 Frame State 转换协调处理。

## 13.7 invokeinterface

除普通实例调用语义外，还必须验证接口方法和调用参数约束。

## 13.8 invokedynamic

invokedynamic 的 Stack Effect 由其调用点 Method Descriptor 决定。

不得执行 Bootstrap Method。

BootstrapMethods 的读取和验证属于 Class 文件元数据分析。

---

# 14. 对象创建与类型指令

## 14.1 new

输入：

```text
...
```

输出：

```text
..., Uninitialized(class, allocation_site)
```

new 产生的是未初始化引用，而不是普通 Object。

## 14.2 newarray / anewarray

消费 Integer 数组长度，产生数组 Object 类型。

## 14.3 arraylength

输入：

```text
..., ArrayReference
```

输出：

```text
..., Integer
```

## 14.4 checkcast

输入：

```text
..., Reference
```

输出：

```text
..., TargetReference
```

正常完成路径中输出为目标引用类型。

Null 输入仍然保持 Null 的实际值语义；验证模型必须遵循 JVMS 对 checkcast 的类型规则。

## 14.5 instanceof

输入：

```text
..., Reference
```

输出：

```text
..., Integer
```

## 14.6 monitorenter / monitorexit

输入：

```text
..., Reference
```

输出：

```text
...
```

对象监视器的实际运行行为不在本规范的 Stack Effect 模型中执行。

---

# 15. 返回与异常指令

## 15.1 返回指令

| 指令 | 输入 | 输出 | 控制 |
|---|---|---|---|
| return | 无 | 无 | MethodReturn |
| ireturn | Integer | 无 | MethodReturn |
| lreturn | Long | 无 | MethodReturn |
| freturn | Float | 无 | MethodReturn |
| dreturn | Double | 无 | MethodReturn |
| areturn | Reference | 无 | MethodReturn |

返回指令还必须校验方法返回 Descriptor。

## 15.2 athrow

输入：

```text
..., ThrowableReference
```

输出：

```text
...
```

控制效果：

```text
Throw
```

异常处理路径中的异常对象栈状态由异常控制流模型定义。

本规范不负责构建异常处理 CFG。

---

# 16. Stack Effect Registry

## 16.1 设计目标

为所有受支持 Opcode 建立唯一 Stack Effect 定义来源。

## 16.2 Registry

```rust
pub trait StackEffectRegistry {
    fn resolve(
        &self,
        instruction: &Instruction,
        context: &StackEffectContext,
    ) -> Result<ResolvedStackEffect, StackEffectError>;
}
```

## 16.3 StackEffectContext

```rust
pub struct StackEffectContext<'a> {
    pub method: &'a MethodContext,
    pub class_file: &'a ClassFile,
    pub hierarchy: &'a dyn ClassHierarchy,
}
```

## 16.4 Registry 分类

```text
stack_effect/
├── mod.rs
├── registry.rs
├── context.rs
├── model.rs
├── resolver.rs
├── constants.rs
├── locals.rs
├── arrays.rs
├── stack_ops.rs
├── arithmetic.rs
├── conversions.rs
├── comparisons.rs
├── branches.rs
├── fields.rs
├── invocations.rs
├── objects.rs
├── returns.rs
├── exceptions.rs
├── transition.rs
└── error.rs
```

## 16.5 覆盖要求

所有受支持 Opcode 必须具备：

- Stack Effect 定义。
- 类型约束。
- Category 约束。
- 正常路径输出。
- 异常路径说明。
- 控制效果。

不能使用未定义的默认 Stack Effect。

---

# 17. 与 Semantic Evaluator 集成

## 17.1 分层职责

| 模块 | 职责 |
|---|---|
| Instruction Semantic Model | 描述指令语义类别 |
| Stack Effect Registry | 提供栈转换契约 |
| Operand Stack | 管理 Value 和 Slot |
| Local Variable Model | 管理局部变量 |
| Verification Type System | 提供类型兼容和合并 |
| Semantic Evaluator | 协调完整状态转换 |

## 17.2 完整执行流程

```mermaid
flowchart TD
    A["Instruction"] --> B["Semantic Evaluator"]
    B --> C["Resolve Stack Effect"]
    C --> D["Validate Stack Inputs"]
    D --> E["Validate Local State"]
    E --> F["Resolve Dynamic Types"]
    F --> G["Build New Frame State"]
    G --> H["Validate Result"]
    H --> I["Commit Transition"]
```

## 17.3 特别约束

Stack Effect 不是完整 JVM 指令模拟器。

例如 invokespecial：

- Stack Effect 负责输入和输出契约。
- Semantic Evaluator 负责构造方法初始化状态转换。
- Verification Type System 负责初始化后的类型替换。
- Frame State 负责原子状态提交。

---

# 18. 错误模型

## 18.1 StackEffectError

```rust
pub enum StackEffectError {
    StackUnderflow,
    TypeMismatch,
    CategoryMismatch,
    InvalidReference,
    InvalidArrayReference,
    InvalidDescriptor,
    InvalidMethodContext,
    InvalidFieldContext,
    InvalidInvocation,
    InvalidReturn,
    StackOverflow,
    UnsupportedOpcode,
    UnknownType,
    InvalidTransition,
}
```

## 18.2 诊断上下文

每个错误应记录：

- Class。
- Method。
- Instruction Offset。
- Opcode。
- Stack Snapshot。
- Expected Types。
- Actual Types。
- max_stack。
- 关联 Descriptor。

## 18.3 错误分类

必须区分：

- Invalid：违反 JVM 规则。
- Unsupported：当前版本不支持。
- Unknown：缺少必要信息。
- Internal Error：实现错误。

---

# 19. 测试规范

## 19.1 常量测试

- [ ] 常量加载。
- [ ] ldc 类型映射。
- [ ] ldc2_w Category 2。
- [ ] Dynamic Constant Descriptor。

## 19.2 Local Variable 测试

- [ ] 全部 Load。
- [ ] 全部 Store。
- [ ] iinc。
- [ ] wide Load/Store。
- [ ] wide iinc。

## 19.3 Stack Manipulation 测试

- [ ] pop。
- [ ] pop2 两种形式。
- [ ] dup。
- [ ] dup_x1。
- [ ] dup_x2 全部形式。
- [ ] dup2 全部形式。
- [ ] dup2_x1 全部形式。
- [ ] dup2_x2 全部形式。
- [ ] swap。
- [ ] 非法 Category 组合。

## 19.4 算术测试

- [ ] 整数算术。
- [ ] Long 算术。
- [ ] Float 算术。
- [ ] Double 算术。
- [ ] 位运算。
- [ ] 位移运算。
- [ ] 类型转换。
- [ ] 数值比较。

## 19.5 数组测试

- [ ] 全部数组 Load。
- [ ] 全部数组 Store。
- [ ] aaload 动态类型。
- [ ] newarray。
- [ ] anewarray。
- [ ] multianewarray。
- [ ] arraylength。

## 19.6 方法和字段测试

- [ ] getstatic。
- [ ] putstatic。
- [ ] getfield。
- [ ] putfield。
- [ ] invokevirtual。
- [ ] invokespecial。
- [ ] invokestatic。
- [ ] invokeinterface。
- [ ] invokedynamic。
- [ ] 不同返回类型。
- [ ] 不同参数宽度。
- [ ] 构造方法初始化。

## 19.7 控制流测试

- [ ] 条件分支。
- [ ] 整数比较分支。
- [ ] 引用比较分支。
- [ ] Null 分支。
- [ ] tableswitch。
- [ ] lookupswitch。
- [ ] 全部返回指令。
- [ ] athrow。

## 19.8 原子性测试

- [ ] Stack Underflow 不修改输入。
- [ ] Type Mismatch 不修改输入。
- [ ] Category Mismatch 不修改输入。
- [ ] Stack Overflow 不修改输入。
- [ ] Frame State 转换失败不提交部分状态。

---

# 20. 验收标准

## 20.1 模型验收

- [ ] StackEffect 模型完成。
- [ ] ResolvedStackEffect 模型完成。
- [ ] 输入顺序统一。
- [ ] Category 约束完整。
- [ ] 动态输出类型模型完成。
- [ ] 控制效果模型完成。

## 20.2 指令覆盖

- [ ] 常量加载覆盖。
- [ ] Local Variable 覆盖。
- [ ] Array 覆盖。
- [ ] Stack Manipulation 覆盖。
- [ ] Arithmetic 覆盖。
- [ ] Conversion 覆盖。
- [ ] Comparison 覆盖。
- [ ] Branch 覆盖。
- [ ] Field 覆盖。
- [ ] Invocation 覆盖。
- [ ] Object 操作覆盖。
- [ ] Return / Exception 覆盖。

## 20.3 集成验收

- [ ] Stack Effect Registry 完成。
- [ ] Semantic Evaluator 集成。
- [ ] Verification Type System 集成。
- [ ] Operand Stack 集成。
- [ ] Local Variable 集成。
- [ ] Frame State 转换接口明确。
- [ ] 全部受支持 Opcode 有定义。
- [ ] 测试通过。

---

# 21. 架构决策记录

| 编号 | 决策 |
|---|---|
| M2-ADR-065 | 使用统一 StackEffect 描述栈转换 |
| M2-ADR-066 | Stack Effect 输入顺序采用栈顶到栈底 |
| M2-ADR-067 | Stack Effect 输出由底到顶提交 |
| M2-ADR-068 | 动态类型通过 Descriptor 和 Method Context 解析 |
| M2-ADR-069 | Category 约束必须显式表达 |
| M2-ADR-070 | Stack Manipulation 使用专用执行逻辑 |
| M2-ADR-071 | Store 与 Stack Pop 属于统一 Frame 转换 |
| M2-ADR-072 | iinc 不产生 Operand Stack 变化 |
| M2-ADR-073 | wide 复用扩展后的原指令语义 |
| M2-ADR-074 | invokespecial 初始化由完整 Frame State 协调 |
| M2-ADR-075 | InvokeDynamic 只解析调用点 Descriptor |
| M2-ADR-076 | Stack Effect 只定义正常路径栈变化 |
| M2-ADR-077 | 异常控制流由后续 Frame/CFG 模型处理 |
| M2-ADR-078 | 所有受支持 Opcode 必须有显式 Stack Effect |

---

# 22. 下一篇规范

**JRX-M2-007《JVM Frame State 与 Method Context 规范》**

重点内容：

1. JVM Frame State 总体模型。
2. LocalVariableState 与 OperandStackState 统一。
3. Method Context。
4. Class Context。
5. Instruction Context。
6. Frame State 初始化。
7. Frame State Transition。
8. 正常控制流状态。
9. 异常控制流状态。
10. Frame Snapshot。
11. State Merge。
12. Semantic Evaluator 集成。
13. Rust API。
14. 测试与验收。

M2-007 将把目前分别定义的 Operand Stack、Local Variables、Verification Types 和 Stack Effect 汇聚为统一的 JVM Frame State 模型，为 StackMapTable 和 Semantic Validation 提供统一的状态基础。