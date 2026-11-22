# JRX-M2-002 JVM Instruction Semantic Model 规范

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M2-002 |
| 文档名称 | JVM Instruction Semantic Model 规范 |
| 所属阶段 | M2 — JVM Semantic Foundation |
| 所属模块 | Core Engine / JVM Semantic / Instruction |
| 前置规范 | JRX-M1-003、JRX-M1-004、JRX-M1-007、JRX-M2-001 |
| 后续规范 | JRX-M2-003、JRX-M2-006 |
| 技术语言 | Rust |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

M1 已建立字节码指令结构模型，包含：

- Opcode。
- Instruction。
- InstructionOperand。
- InstructionOffset。
- InstructionLength。
- InstructionBoundaryMap。

这些模型主要描述指令的二进制结构。

但同一条指令还具有 JVM 语义。例如：

```text
iadd
```

它不仅是 Opcode `0x60`，还意味着：

1. 从操作数栈弹出两个 Integer 验证类型的值。
2. 对两个值执行整数加法的抽象语义。
3. 将一个 Integer 验证类型的结果压入操作数栈。
4. 不修改局部变量。
5. 正常情况下继续执行下一条指令。

M2 必须建立统一的指令语义定义，使后续分析不再通过分散的 Opcode 判断逻辑理解指令。

## 1.2 建设目标

建立以下能力：

1. JVM Opcode 语义分类。
2. Opcode 与语义定义映射。
3. 指令输入类型约束。
4. 操作数栈消费和产生规则。
5. 局部变量读写规则。
6. 常量池引用语义。
7. 方法调用语义。
8. 对象创建与初始化语义。
9. 分支、返回与异常语义。
10. 指令语义覆盖矩阵。
11. Semantic Registry。
12. 版本感知的语义定义。

## 1.3 设计原则

| 原则 | 说明 |
|---|---|
| Opcode Driven | 以 JVM Opcode 为指令识别基础 |
| Semantic Explicit | 每条指令具有明确语义 |
| Type Safe | 明确指令输入和输出验证类型 |
| Declarative First | 优先使用声明式规则 |
| Custom Rule | 复杂指令允许使用专用语义处理器 |
| Version Aware | 语义定义考虑 Class 文件版本 |
| Specification Based | 以 JVMS 为最终依据 |
| Testable | 每项语义规则均可独立测试 |

---

# 2. 指令语义总体模型

## 2.1 语义定义组成

每条 JVM 指令的语义由以下部分组成：

| 组成 | 说明 |
|---|---|
| Identity | Opcode、Mnemonic |
| Operand Contract | 指令操作数约束 |
| Stack Contract | 操作数栈输入输出约束 |
| Local Contract | 局部变量访问约束 |
| Type Contract | 验证类型约束 |
| Constant Pool Contract | 常量池引用约束 |
| Control Contract | 控制转移行为 |
| Exception Contract | 异常行为 |
| Version Contract | Class 文件版本约束 |

## 2.2 总体结构

```mermaid
flowchart TD
    A["Opcode"] --> B["Semantic Registry"]
    B --> C["Semantic Definition"]
    C --> D["Operand Contract"]
    C --> E["Stack Contract"]
    C --> F["Local Contract"]
    C --> G["Type Contract"]
    C --> H["Constant Pool Contract"]
    C --> I["Control Contract"]
    C --> J["Exception Contract"]
    C --> K["Version Contract"]

    D --> L["Semantic Evaluator"]
    E --> L
    F --> L
    G --> L
    H --> L
    I --> L
    J --> L
    K --> L
```

## 2.3 与 M1 指令模型的关系

M1：

```rust
pub struct Instruction {
    pub opcode: Opcode,
    pub offset: CodeOffset,
    pub length: u32,
    pub operands: InstructionOperands,
}
```

M2：

```rust
pub struct InstructionSemanticDefinition {
    pub opcode: Opcode,
    pub mnemonic: &'static str,
    pub category: InstructionCategory,
    pub operand_contract: OperandContract,
    pub stack_contract: StackContract,
    pub local_contract: LocalContract,
    pub control_contract: ControlContract,
    pub exception_contract: ExceptionContract,
    pub version_contract: VersionContract,
}
```

上述代码用于表达模型边界，实际字段类型以各后续规范冻结结果为准。

---

# 3. JVM 指令分类体系

## 3.1 分类目标

按照指令的主要语义职责建立分类。

分类用于：

- 语义定义组织。
- 测试用例分组。
- 覆盖率统计。
- 诊断分类。
- 后续 IR 转换。

分类不能替代具体指令语义。

## 3.2 一级分类

| 分类编号 | 分类名称 | 主要指令 |
|---|---|---|
| INS-01 | Constant Loading | 常量加载 |
| INS-02 | Local Variable Access | 局部变量读写 |
| INS-03 | Array Access | 数组读写 |
| INS-04 | Stack Manipulation | 栈操作 |
| INS-05 | Arithmetic | 算术运算 |
| INS-06 | Numeric Conversion | 数值转换 |
| INS-07 | Comparison | 比较运算 |
| INS-08 | Conditional Branch | 条件分支 |
| INS-09 | Unconditional Branch | 无条件分支 |
| INS-10 | Subroutine | 子例程指令 |
| INS-11 | Method Invocation | 方法调用 |
| INS-12 | Object Creation | 对象创建 |
| INS-13 | Object Manipulation | 对象操作 |
| INS-14 | Field Access | 字段访问 |
| INS-15 | Type Checking | 类型检查 |
| INS-16 | Monitor | 同步与监视器 |
| INS-17 | Return | 方法返回 |
| INS-18 | Exception | 异常抛出 |
| INS-19 | Extended | 扩展指令及特殊指令 |

## 3.3 分类约束

一条指令可以具有多个语义属性，但必须具有一个主要分类。

例如：

`getfield`：

- 主要分类：Field Access。
- 栈行为：消费对象引用，产生字段值。
- 异常行为：可能抛出异常。
- 类型行为：检查对象引用和字段描述符。

---

# 4. Semantic Definition 数据模型

## 4.1 InstructionCategory

```rust
pub enum InstructionCategory {
    ConstantLoading,
    LocalVariableAccess,
    ArrayAccess,
    StackManipulation,
    Arithmetic,
    NumericConversion,
    Comparison,
    ConditionalBranch,
    UnconditionalBranch,
    Subroutine,
    MethodInvocation,
    ObjectCreation,
    ObjectManipulation,
    FieldAccess,
    TypeChecking,
    Monitor,
    Return,
    Exception,
    Extended,
}
```

## 4.2 OperandContract

操作数约束描述指令自身携带的参数是否合法。

```rust
pub struct OperandContract {
    pub kind: OperandKind,
    pub constraints: Vec<OperandConstraint>,
}
```

操作数约束包括：

- 常量池索引类型。
- 局部变量索引范围。
- 分支偏移范围。
- Switch 键值约束。
- 数值立即数范围。
- InvokeInterface 参数约束。
- InvokeDynamic 保留字段约束。

## 4.3 StackContract

```rust
pub struct StackContract {
    pub inputs: Vec<StackValueConstraint>,
    pub outputs: Vec<StackValueProduction>,
    pub rule: StackRule,
}
```

定义：

```rust
pub enum StackRule {
    Fixed,
    DescriptorDriven,
    TypeDependent,
    Permutation,
    Custom(SemanticRuleId),
}
```

说明：

- Fixed：固定栈输入输出规则。
- DescriptorDriven：根据方法或字段描述符决定类型。
- TypeDependent：根据输入类型决定结果。
- Permutation：对现有栈元素进行重排。
- Custom：由专用语义处理器实现。

## 4.4 LocalContract

```rust
pub struct LocalContract {
    pub access: LocalAccessKind,
    pub index_source: LocalIndexSource,
    pub value_rule: LocalValueRule,
}
```

```rust
pub enum LocalAccessKind {
    None,
    Read,
    Write,
    ReadWrite,
}
```

## 4.5 ControlContract

```rust
pub enum ControlContract {
    FallThrough,
    ConditionalBranch,
    UnconditionalBranch,
    Switch,
    Return,
    Throw,
    Subroutine,
}
```

该字段描述控制行为类别，不负责计算 CFG。

## 4.6 ExceptionContract

```rust
pub enum ExceptionContract {
    NoExceptionalTransfer,
    MayTransferToHandler,
    UnconditionalExceptionalTransfer,
    InstructionSpecific,
}
```

异常处理入口的 Frame 状态由 JVM 规则确定，不能简单复用指令正常执行后的操作数栈。

## 4.7 VersionContract

```rust
pub struct VersionContract {
    pub minimum_major: Option<u16>,
    pub maximum_major: Option<u16>,
    pub preview_only: bool,
}
```

版本检查必须考虑具体指令及其适用规则。

实际实现还应区分：

- 指令不存在。
- 当前版本不允许使用。
- 指令存在但某种操作数形式不合法。
- 工具尚未支持该语义。

---

# 5. 常量加载指令语义

## 5.1 指令范围

| Opcode | Mnemonic | 输出验证类型 |
|---|---|---|
| 0x01 | aconst_null | Null |
| 0x02–0x08 | iconst_m1～iconst_5 | Integer |
| 0x09–0x0A | lconst_0～lconst_1 | Long |
| 0x0B–0x0D | fconst_0～fconst_2 | Float |
| 0x0E–0x0F | dconst_0～dconst_1 | Double |
| 0x10 | bipush | Integer |
| 0x11 | sipush | Integer |
| 0x12 | ldc | 常量类型决定 |
| 0x13 | ldc_w | 常量类型决定 |
| 0x14 | ldc2_w | Long 或 Double |

## 5.2 语义规则

常量加载指令不消费操作数栈值。

执行后向栈中压入常量对应的验证类型。

## 5.3 常量池类型映射

| Constant Pool 项 | 验证类型 |
|---|---|
| Integer | Integer |
| Float | Float |
| Long | Long |
| Double | Double |
| String | Object(java/lang/String) |
| Class | Object(java/lang/Class) |
| MethodType | Object(java/lang/invoke/MethodType) |
| MethodHandle | Object(java/lang/invoke/MethodHandle) |
| Dynamic | 由 NameAndType 描述符决定 |

`ldc`、`ldc_w`、`ldc2_w` 的合法常量类型必须严格依据 JVMS 和 Class 文件版本确定。

不得简单根据常量池条目名称推测。

## 5.4 Dynamic Constant

对于 Dynamic Constant：

1. 解析 ConstantDynamic 对应的 NameAndType。
2. 解析字段描述符。
3. 将字段描述符映射为 Verification Type。
4. 根据常量加载指令的约束验证其类型和槽位类别。

Bootstrap Method 的实际执行不属于本阶段。

---

# 6. 局部变量访问指令语义

## 6.1 指令范围

| 类型 | 读取 | 写入 |
|---|---|---|
| Integer | iload、iload_n | istore、istore_n |
| Long | lload、lload_n | lstore、lstore_n |
| Float | fload、fload_n | fstore、fstore_n |
| Double | dload、dload_n | dstore、dstore_n |
| Reference | aload、aload_n | astore、astore_n |

另外：

- iinc。
- wide 前缀及其扩展形式。

## 6.2 Load 语义

Load 指令：

1. 读取指定局部变量槽位。
2. 验证槽位内容满足指令类型要求。
3. 将对应值压入操作数栈。

## 6.3 Store 语义

Store 指令：

1. 从操作数栈弹出一个值。
2. 检查验证类型。
3. 写入目标局部变量槽位。
4. 正确处理 Long/Double 的第二槽位。
5. 正确处理被覆盖的既有双槽位值。

## 6.4 iinc 语义

`iinc`：

- 读取指定局部变量槽位。
- 要求其验证类型为 Integer。
- 对局部变量执行整数增量语义。
- 不改变操作数栈。

`wide iinc` 必须使用扩展后的局部变量索引和有符号增量值。

---

# 7. 数组访问指令语义

## 7.1 数组读取

| 指令 | 栈输入 | 栈输出 |
|---|---|---|
| iaload | ArrayRef, Integer | Integer |
| laload | ArrayRef, Integer | Long |
| faload | ArrayRef, Integer | Float |
| daload | ArrayRef, Integer | Double |
| aaload | ArrayRef, Integer | Reference |
| baload | ArrayRef, Integer | Integer |
| caload | ArrayRef, Integer | Integer |
| saload | ArrayRef, Integer | Integer |

其中 `aaload` 的输出类型需要根据数组引用的类型信息进行适当处理；当无法静态确定更具体的组件类型时，使用规范允许的保守验证类型。

## 7.2 数组写入

| 指令 | 栈输入 |
|---|---|
| iastore | ArrayRef, Integer, Integer |
| lastore | ArrayRef, Integer, Long |
| fastore | ArrayRef, Integer, Float |
| dastore | ArrayRef, Integer, Double |
| aastore | ArrayRef, Integer, Reference |
| bastore | ArrayRef, Integer, Integer |
| castore | ArrayRef, Integer, Integer |
| sastore | ArrayRef, Integer, Integer |

实际栈弹出顺序必须按照 JVM 操作数栈后进先出的顺序实现。

## 7.3 数组语义约束

- 数组引用必须满足对应的验证类型要求。
- 索引必须是 Integer。
- 存储值必须符合数组操作指令的类型要求。
- Null 和数组边界等运行时异常不应伪装成静态类型错误。

---

# 8. 栈操作指令语义

## 8.1 指令范围

| 指令 | 语义 |
|---|---|
| pop | 弹出一个 category 1 值 |
| pop2 | 弹出一个 category 2 值，或两个 category 1 值 |
| dup | 复制一个 category 1 值 |
| dup_x1 | 重排两个 category 1 值 |
| dup_x2 | 根据 category 组合进行重排 |
| dup2 | 复制一个 category 2 值，或两个 category 1 值 |
| dup2_x1 | 根据 category 组合进行重排 |
| dup2_x2 | 根据 category 组合进行重排 |
| swap | 交换两个 category 1 值 |

## 8.2 Category 定义

| 类别 | 验证类型 |
|---|---|
| Category 1 | Integer、Float、Reference 等 |
| Category 2 | Long、Double |

Category 1/2 是操作数栈值的宽度分类，不是 Java 类型层次。

## 8.3 设计要求

不能将这些指令简单实现成：

```rust
stack.pop();
stack.push(value);
```

必须根据 JVM 规范完整实现所有合法栈形态。

每一种合法输入排列都应有独立测试。

不合法的排列必须产生确定的语义诊断。

---

# 9. 算术与位运算指令语义

## 9.1 算术指令

| 类型 | 指令 |
|---|---|
| Integer | iadd、isub、imul、idiv、irem、ineg |
| Long | ladd、lsub、lmul、ldiv、lrem、lneg |
| Float | fadd、fsub、fmul、fdiv、frem、fneg |
| Double | dadd、dsub、dmul、ddiv、drem、dneg |

## 9.2 二元算术

以 `iadd` 为例：

```text
输入栈：

[..., Integer, Integer]

输出栈：

[..., Integer]
```

其他算术指令遵循对应类型的输入输出规则。

## 9.3 位运算

| 指令 | 类型 |
|---|---|
| ishl、ishr、iushr | Integer |
| lshl、lshr、lushr | Long |
| iand、ior、ixor | Integer |
| land、lor、lxor | Long |

移位操作的右侧操作数验证类型为 Integer。

## 9.4 整数溢出

JVM 整数算术遵循 JVM 规范定义的固定宽度整数语义。

语义模型不能直接采用 Rust 普通整数运算的默认行为。

特别是：

- 不允许因 Rust debug overflow panic 导致反编译失败。
- 不允许依赖宿主 CPU 行为。
- 必须明确模拟 JVM 整数宽度和溢出规则。

## 9.5 除法与余数

整数除法和余数具有特殊边界规则。

语义定义必须覆盖：

- 除数为零。
- 最小负数除以 -1。
- JVM 规定的整数溢出行为。

这些规则不应混入普通算术类型检查。

---

# 10. 数值转换指令语义

## 10.1 指令范围

```text
i2l
i2f
i2d
l2i
l2f
l2d
f2i
f2l
f2d
d2i
d2l
d2f
i2b
i2c
i2s
```

## 10.2 类型映射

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

## 10.3 语义要求

M2 需要区分：

- 验证类型变化。
- JVM 数值转换规则。
- Java 源码类型恢复。

例如 `i2b` 执行后仍然属于 Integer 验证类型，不应创建独立 Byte Verification Type。

---

# 11. 比较指令语义

## 11.1 数值比较

包括：

- lcmp。
- fcmpl。
- fcmpg。
- dcmpl。
- dcmpg。

这些指令消费对应的两个数值，并产生 Integer 验证类型。

## 11.2 条件分支

包括：

```text
ifeq
ifne
iflt
ifle
ifgt
ifge
if_icmpeq
if_icmpne
if_icmplt
if_icmpge
if_icmpgt
if_icmple
if_acmpeq
if_acmpne
ifnull
ifnonnull
```

## 11.3 栈行为

| 指令类别 | 栈消费 |
|---|---|
| 单值条件分支 | 1 个 category 1 值 |
| 双整数比较 | 2 个 Integer |
| 双引用比较 | 2 个引用值 |
| Null 比较 | 1 个引用值 |

条件分支指令不产生新的操作数栈值。

## 11.4 控制语义

分支指令具有两个可能的控制后继：

- 分支目标。
- 顺序后继。

M2 只提供控制转移描述，不建立 Basic Block 或 CFG。

---

# 12. 无条件分支与 Switch

## 12.1 goto 与 goto_w

- 不消费操作数栈。
- 不产生操作数栈值。
- 控制流转向指定目标。
- 不具有正常顺序后继。

## 12.2 tableswitch

- 消费一个 Integer。
- 根据键值选择目标。
- 不产生栈值。

## 12.3 lookupswitch

- 消费一个 Integer。
- 根据匹配键选择目标。
- 不产生栈值。

## 12.4 语义约束

M1 已负责解析 switch 操作数及目标偏移。

M2 负责：

- 验证输入栈类型。
- 描述控制转移类型。
- 保留所有合法目标信息。

目标是否与其他基本块合并属于 M3。

---

# 13. 方法调用指令语义

## 13.1 指令范围

| 指令 | 主要用途 |
|---|---|
| invokevirtual | 实例虚方法调用 |
| invokespecial | 特殊调用语义 |
| invokestatic | 静态方法调用 |
| invokeinterface | 接口方法调用 |
| invokedynamic | 动态调用点 |

## 13.2 Descriptor Driven

方法调用的栈效应必须根据方法描述符动态确定。

例如：

```text
(Ljava/lang/String;J)D
```

表示：

- 第一个参数：Object(java/lang/String)。
- 第二个参数：Long。
- 返回类型：Double。

对于非 static 调用，还需要消费接收者引用。

## 13.3 抽象栈转换

调用前：

```text
[..., receiver, String, Long]
```

调用后：

```text
[..., Double]
```

如果方法返回 void：

```text
[..., receiver, arguments]
```

转换为：

```text
[...]
```

以上示例省略了具体调用指令的接收者差异。

## 13.4 调用语义约束

必须验证：

1. 常量池引用类型合法。
2. 方法描述符可解析。
3. 参数类型和数量符合描述符。
4. 非 static 调用具有接收者。
5. 返回值验证类型正确。
6. 特定调用指令满足 JVMS 的额外约束。

## 13.5 invokedynamic

`invokedynamic` 必须单独建模。

其调用点描述符提供参数和返回类型。

Bootstrap Method 的实际执行不属于 M2。

不得因为无法执行 Bootstrap Method 就将合法的 invokedynamic 判为非法。

---

# 14. 对象创建与对象操作

## 14.1 对象创建

`new`：

- 不消费操作数栈值。
- 根据 Constant Pool 中的 Class 信息确定对象类型。
- 产生 Uninitialized 类型。
- 记录创建指令偏移。

## 14.2 对象初始化

`invokespecial <init>` 具有特殊语义。

成功完成构造方法调用后，必须根据 JVM 验证规则更新对应的未初始化对象状态。

不能只把栈顶值替换为 Object。

需要处理：

- 操作数栈中的对应引用。
- 局部变量中的对应引用。
- UninitializedThis。
- 构造方法调用的合法性。
- 初始化前后类型状态的一致性。

## 14.3 对象操作指令

包括：

- arraylength。
- athrow。
- checkcast。
- instanceof。
- monitorenter。
- monitorexit。

## 14.4 类型检查

`checkcast`：

- 消费一个引用值。
- 正常执行时产生满足目标类型约束的引用值。
- Null 引用仍需符合 JVM 类型规则。

`instanceof`：

- 消费一个引用值。
- 产生 Integer 验证类型。

---

# 15. 字段访问语义

## 15.1 指令范围

- getstatic。
- putstatic。
- getfield。
- putfield。

## 15.2 描述符驱动

字段类型必须根据 Field Descriptor 解析。

| 指令 | 栈输入 | 栈输出 |
|---|---|---|
| getstatic | 无 | 字段值 |
| putstatic | 字段值 | 无 |
| getfield | 对象引用 | 字段值 |
| putfield | 对象引用、字段值 | 无 |

## 15.3 语义检查

- 字段引用类型合法。
- 字段描述符可解析。
- 操作数栈类型符合字段要求。
- 对象引用满足接收者约束。
- 特殊初始化阶段的 putfield 规则必须单独处理。

---

# 16. 返回与异常语义

## 16.1 返回指令

包括：

- ireturn。
- lreturn。
- freturn。
- dreturn。
- areturn。
- return。

返回指令必须与当前方法描述符相匹配。

例如：

| 返回指令 | 返回描述符 |
|---|---|
| ireturn | Integer 验证类别对应的返回类型 |
| lreturn | J |
| freturn | F |
| dreturn | D |
| areturn | 引用类型 |
| return | V |

具体返回约束必须遵守 JVM 验证规则，不能仅凭表格中的宽泛类型映射进行最终判定。

## 16.2 athrow

`athrow`：

- 消费一个引用值。
- 要求其满足异常引用验证约束。
- 产生异常控制转移。
- 不产生正常执行后的栈状态。

## 16.3 异常处理

异常处理器入口需要特殊 Frame：

- 局部变量状态遵循异常边的 JVM 规则。
- 操作数栈包含异常对象引用。
- 栈中不保留正常路径的其他操作数。

M2 定义这一语义约束；具体异常边和 CFG 组织由 M3 负责。

---

# 17. Semantic Registry

## 17.1 设计目标

建立 Opcode 到 Semantic Definition 的统一映射。

所有语义求值都必须通过 Registry 获取指令语义定义。

## 17.2 接口

```rust
pub trait SemanticRegistry {
    fn get(
        &self,
        opcode: Opcode,
    ) -> Option<&InstructionSemanticDefinition>;

    fn contains(
        &self,
        opcode: Opcode,
    ) -> bool;
}
```

## 17.3 静态 Registry

建议优先采用静态、不可变的语义定义集合。

理由：

- 不需要运行时插件加载。
- 不需要动态代码执行。
- 可进行完整覆盖率检查。
- 可建立稳定的测试基线。
- 避免运行期间语义定义被修改。

## 17.4 Registry 完整性

启动测试或构建检查必须确认：

- 每个受支持 Opcode 都有语义定义。
- 不存在重复 Opcode 注册。
- 版本约束合法。
- Semantic Rule ID 可以解析。
- 每个 Custom Rule 都有实现和测试。
- 不支持的 Opcode 不得被伪装为已支持。

---

# 18. Semantic Evaluator 接口

## 18.1 输入

```rust
pub struct SemanticEvaluationInput<'a> {
    pub instruction: &'a Instruction,
    pub definition: &'a InstructionSemanticDefinition,
    pub frame: &'a FrameState,
    pub context: &'a MethodSemanticContext<'a>,
}
```

## 18.2 输出

```rust
pub struct SemanticEvaluationResult {
    pub frame: FrameState,
    pub control: ControlEffect,
    pub exception: ExceptionContract,
}
```

## 18.3 错误

```rust
pub enum SemanticError {
    UnsupportedOpcode(Opcode),
    InvalidOperand,
    InvalidConstantPoolReference,
    StackUnderflow,
    StackTypeMismatch,
    LocalVariableOutOfRange,
    LocalVariableTypeMismatch,
    InvalidMethodDescriptor,
    InvalidFieldDescriptor,
    InvalidInvocation,
    InvalidObjectInitialization,
    InvalidControlTransfer,
    VersionConstraintViolation,
    ResourceLimitExceeded,
}
```

正式实现应接入统一错误体系，不得为本模块重新创造与 JRX-TECH-005 冲突的全局错误协议。

## 18.4 原子性

一次语义求值必须具有原子性：

- 成功：返回完整的新 Frame。
- 失败：不修改输入 Frame。
- 不允许部分修改后返回错误。

推荐使用不可变输入和新状态输出的方式实现。

---

# 19. Opcode 语义覆盖要求

## 19.1 覆盖原则

不能仅通过 Opcode 数量衡量语义完整性。

每条指令必须具有：

- 结构解析覆盖。
- 语义定义覆盖。
- 求值实现覆盖。
- 正常输入测试。
- 非法输入测试。
- 版本适用性测试。

## 19.2 重点覆盖矩阵

| 指令组 | 语义定义 | 求值测试 | 特殊要求 |
|---|---|---|---|
| 常量加载 | 必须 | 必须 | Constant Pool 类型 |
| 局部变量 | 必须 | 必须 | 双槽位、wide |
| 数组操作 | 必须 | 必须 | 数组组件类型 |
| 栈操作 | 必须 | 必须 | 所有合法排列 |
| 算术 | 必须 | 必须 | 整数溢出规则 |
| 类型转换 | 必须 | 必须 | 浮点转换 |
| 比较 | 必须 | 必须 | NaN 规则 |
| 条件分支 | 必须 | 必须 | 输入栈约束 |
| Switch | 必须 | 必须 | 所有目标 |
| 方法调用 | 必须 | 必须 | Descriptor |
| 对象创建 | 必须 | 必须 | Uninitialized |
| 字段访问 | 必须 | 必须 | Field Descriptor |
| 类型检查 | 必须 | 必须 | 引用类型 |
| 同步指令 | 必须 | 必须 | Monitor |
| 返回 | 必须 | 必须 | 方法返回类型 |
| 异常 | 必须 | 必须 | 异常控制转移 |

## 19.3 未定义指令处理

对于 M1 已识别但 M2 尚未支持的指令：

- 必须返回明确的 UnsupportedSemantic。
- 不允许默认采用零栈效应。
- 不允许假设 FallThrough。
- 不允许继续传播未经验证的 Frame State。

---

# 20. 性能与安全要求

## 20.1 性能

- Registry 查询应避免不必要的动态分配。
- 常用指令规则优先静态化。
- 不应在每次求值时重新解析不变的描述符。
- 对象类型名称尽量使用共享不可变表示。
- Frame 状态复制应避免不必要的深拷贝。

## 20.2 安全

- 不执行字节码。
- 不执行 Bootstrap Method。
- 不调用目标方法。
- 不加载目标 Class。
- 不触发目标类初始化。
- 所有数组和集合增长受资源预算控制。
- Constant Pool 引用必须进行边界和类型检查。

---

# 21. 测试规范

## 21.1 测试层次

| 层次 | 测试内容 |
|---|---|
| Unit | 单条指令语义 |
| Group | 同类指令语义 |
| Integration | 指令序列状态转换 |
| Specification | JVMS 规则符合性 |
| Differential | 与 JVM 验证行为对照 |
| Fuzz | 非法输入与边界情况 |
| Regression | 已修复语义问题 |

## 21.2 必测场景

1. 所有常量加载指令。
2. 所有局部变量读写指令。
3. Long/Double 双槽位操作。
4. 所有 dup 系列合法栈排列。
5. 整数与浮点运算。
6. 整数和浮点类型转换。
7. 所有比较指令。
8. 条件分支。
9. Switch。
10. 五种方法调用。
11. 对象创建和初始化。
12. 字段访问。
13. 数组操作。
14. Monitor。
15. 方法返回。
16. 异常抛出。

## 21.3 Differential Testing

允许使用：

- OpenJDK JVM 验证器。
- ASM。
- CFR。
- Vineflower。
- Procyon。
- FernFlower。

这些工具仅用于测试、规范对照或结果比较，不作为 Classveil 正式运行时依赖。

必须注意：不同工具的反编译结果并不能直接作为 JVM 语义正确性的最终标准。

---

# 22. 验收标准

## 22.1 模型验收

- [ ] 指令分类体系建立。
- [ ] Semantic Definition 数据模型完成。
- [ ] Operand Contract 完成。
- [ ] Stack Contract 完成。
- [ ] Local Contract 完成。
- [ ] Control Contract 完成。
- [ ] Exception Contract 完成。
- [ ] Version Contract 完成。

## 22.2 指令语义验收

- [ ] 全部受支持 Opcode 建立语义定义。
- [ ] 常量加载语义正确。
- [ ] 局部变量读写语义正确。
- [ ] 栈操作指令全部合法排列得到覆盖。
- [ ] 算术与转换语义正确。
- [ ] 分支语义正确。
- [ ] 方法调用描述符驱动语义正确。
- [ ] 对象初始化语义正确。
- [ ] 字段和数组语义正确。
- [ ] 返回和异常语义正确。

## 22.3 工程验收

- [ ] Registry 完整性检查通过。
- [ ] Semantic Evaluator 原子性测试通过。
- [ ] Unsupported Semantic 处理正确。
- [ ] 不修改 M1 原始模型。
- [ ] 不执行目标程序。
- [ ] 测试结果可重复。
- [ ] 语义规则具备 JVMS 追踪关系。

---

# 23. 架构决策记录

| 编号 | 决策 |
|---|---|
| M2-ADR-015 | 使用统一 Instruction Semantic Definition |
| M2-ADR-016 | Opcode 与 Semantic Definition 分离 |
| M2-ADR-017 | 采用 Semantic Registry 管理语义定义 |
| M2-ADR-018 | 指令语义采用声明式规则与专用处理器结合 |
| M2-ADR-019 | 方法和字段语义由 Descriptor 驱动 |
| M2-ADR-020 | Long/Double 使用 Category 2 语义 |
| M2-ADR-021 | dup 系列采用完整栈排列规则 |
| M2-ADR-022 | 整数语义必须符合 JVM 固定宽度规则 |
| M2-ADR-023 | 对象初始化必须显式处理 Uninitialized 类型 |
| M2-ADR-024 | invokedynamic 不执行 Bootstrap Method |
| M2-ADR-025 | Semantic Evaluator 使用原子状态转换 |
| M2-ADR-026 | 不支持的指令不得假定默认栈效应 |
| M2-ADR-027 | Semantic Definition 必须支持版本约束 |

---

# 24. 规范追踪关系

| 规范 | 负责内容 |
|---|---|
| JRX-M1-004 | Constant Pool 结构 |
| JRX-M1-006 | Attribute 结构 |
| JRX-M1-007 | Opcode 和操作数解码 |
| JRX-M1-008 | 结构与格式验证 |
| JRX-M2-001 | JVM Semantic 总体架构 |
| JRX-M2-002 | 指令语义定义 |
| JRX-M2-003 | 操作数栈模型 |
| JRX-M2-004 | 局部变量模型 |
| JRX-M2-005 | 验证类型系统 |
| JRX-M2-006 | Stack Effect |
| JRX-M2-007 | Frame State |
| JRX-M2-009 | 语义验证 |

---

# 25. 下一篇规范

**JRX-M2-003《Operand Stack Model 规范》**

重点内容：

1. JVM Operand Stack 抽象模型。
2. Value 与 Slot 的区别。
3. Category 1 / Category 2。
4. 栈顶与栈底表示。
5. 栈容量与 max_stack。
6. 栈状态不可变转换。
7. dup、swap、pop 系列操作。
8. Stack Snapshot。
9. Stack Underflow 与类型错误。
10. Rust 实现接口及测试规范。

本篇完成后，继续建立独立的操作数栈模型，避免将指令语义规则和栈底层数据结构混合。