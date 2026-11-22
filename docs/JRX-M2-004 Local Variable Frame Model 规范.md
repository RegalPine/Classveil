# JRX-M2-004 Local Variable Frame Model 规范

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M2-004 |
| 文档名称 | Local Variable Frame Model 规范 |
| 所属阶段 | M2 — JVM Semantic Foundation |
| 所属模块 | Core Engine / JVM Semantic / Local Variables |
| 前置规范 | JRX-M1-005、JRX-M1-007、JRX-M2-001、JRX-M2-002、JRX-M2-003 |
| 后续规范 | JRX-M2-005、JRX-M2-006、JRX-M2-007 |
| 技术语言 | Rust |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

JVM 方法执行时，每个 Frame 包含一个局部变量数组。

局部变量数组用于保存：

- 方法实例接收者引用。
- 方法参数。
- 方法执行期间产生的局部变量值。
- 编译器分配的临时变量。
- 其他由字节码指令访问的局部值。

M1 已经解析 Code Attribute 中的 `max_locals`，并识别局部变量访问指令。

M2 需要进一步建立局部变量的抽象状态模型。

例如：

```text
iload_0
istore_1
lload_2
dstore 4
```

这些指令需要根据当前局部变量状态检查：

- Slot 是否存在。
- Slot 是否已经具有可用值。
- 值的验证类型是否匹配。
- 双槽位值是否完整。
- 写入是否覆盖了其他值。
- 是否发生非法的 Slot 访问。

## 1.2 建设目标

建立以下能力：

1. Local Variable Slot 模型。
2. Value 与 Slot 的分离。
3. Category 1 / Category 2。
4. Long/Double 双槽位。
5. 未初始化与不可用状态。
6. 局部变量读取和写入。
7. 局部变量覆盖规则。
8. iinc 语义支持。
9. wide 指令支持。
10. Initial Local Variables 初始化。
11. Local Variable Snapshot。
12. Frame State 集成。

## 1.3 设计原则

| 原则 | 说明 |
|---|---|
| Slot Based | 按 JVM Slot 编号管理 |
| Type Safe | 局部变量具有验证类型 |
| Width Aware | 双槽位必须显式表示 |
| Explicit State | 区分未初始化、可用和不可用 |
| Atomic Update | 局部变量更新必须原子化 |
| Method Aware | 初始状态由方法描述符决定 |
| Deterministic | 相同输入产生相同状态 |
| Specification Driven | 遵循 JVMS |

---

# 2. JVM Local Variable 基础模型

## 2.1 局部变量表定义

局部变量表是一个按 Slot 编号访问的结构。

每个 Slot 具有固定索引：

```text
0, 1, 2, 3, ... , max_locals - 1
```

局部变量指令通过索引访问对应 Slot。

## 2.2 Slot 与 Value

必须区分：

| 概念 | 说明 |
|---|---|
| Slot | 局部变量表的一个位置 |
| Value | 存储在一个或多个 Slot 中的 JVM 值 |
| Category 1 | 占用一个 Slot |
| Category 2 | 占用两个连续 Slot |

例如：

```text
slot 0 = Integer
slot 1 = Long
slot 2 = Long 的第二个 Slot
slot 3 = Object
```

此时：

- Value 数量为 3。
- Slot 数量为 4。

## 2.3 max_locals

`max_locals` 来自 Code Attribute。

它定义当前方法局部变量数组的最大 Slot 数量。

M2 必须遵守该值，不允许自动扩容。

## 2.4 局部变量与源码变量的区别

JVM Local Variable Slot 不等同于 Java 源码局部变量。

原因：

- 不同源码变量可能复用同一 Slot。
- 编译器可能为临时值分配 Slot。
- Slot 不一定具有可恢复的源码变量名称。
- 同一 Slot 在不同指令位置可能具有不同类型。
- 调试属性可能缺失。

源码级变量恢复属于 M4。

---

# 3. 核心数据模型

## 3.1 LocalVariableState

```rust
pub struct LocalVariableState {
    slots: Vec<LocalVariableSlot>,
    max_locals: u16,
}
```

字段说明：

| 字段 | 类型 | 说明 |
|---|---|---|
| slots | Vec<LocalVariableSlot> | Slot 状态数组 |
| max_locals | u16 | 最大 Slot 数量 |

必须满足：

```text
slots.len() == max_locals
```

## 3.2 LocalVariableSlot

```rust
pub enum LocalVariableSlot {
    Uninitialized,
    Value(VerificationType),
    SecondSlot,
    Unusable,
}
```

定义：

| 状态 | 含义 |
|---|---|
| Uninitialized | 当前路径上尚未初始化 |
| Value | 当前 Slot 保存一个验证值 |
| SecondSlot | 当前 Slot 是双槽位值的第二部分 |
| Unusable | 当前 Slot 不可作为普通局部变量读取 |

## 3.3 状态区别

Uninitialized 与 Unusable 不能合并。

- Uninitialized：尚未获得有效值。
- Unusable：由于覆盖、双槽位破坏或其他状态变化，当前 Slot 不可按普通值使用。

实现必须保留这两个状态的区别，以支持更精确的验证和诊断。

## 3.4 LocalVariableValue

为便于管理双槽位关系，可以引入：

```rust
pub struct LocalVariableValue {
    pub value_type: VerificationType,
    pub width: LocalVariableWidth,
}
```

```rust
pub enum LocalVariableWidth {
    Category1,
    Category2,
}
```

该模型可用于辅助计算，但不得与 Slot 数组产生相互矛盾的状态。

---

# 4. 双槽位模型

## 4.1 Long 和 Double

以下类型占用两个连续 Slot：

- Long。
- Double。

例如：

```text
slot 0 = Integer
slot 1 = Long
slot 2 = SecondSlot
slot 3 = Object
```

## 4.2 双槽位关联

SecondSlot 必须对应前一个 Slot 中的 Category 2 Value。

禁止出现：

```text
slot 0 = Integer
slot 1 = SecondSlot
```

也禁止出现：

```text
slot 0 = Long
slot 1 = Uninitialized
```

如果 Long 已经写入，第二个 Slot 必须正确标记。

## 4.3 双槽位写入

例如：

```text
lstore_1
```

写入结果：

```text
slot 1 = Long
slot 2 = SecondSlot
```

执行前必须检查：

```text
1 < max_locals
2 < max_locals
```

任何边界不满足，都必须拒绝该操作。

## 4.4 双槽位读取

例如：

```text
lload_1
```

必须检查：

- Slot 1 存在。
- Slot 1 为 Long。
- Slot 2 存在。
- Slot 2 为 SecondSlot。

不允许只检查第一个 Slot。

---

# 5. 局部变量覆盖规则

## 5.1 设计目标

局部变量写入可能覆盖此前的值。

尤其是双槽位值，需要处理相邻 Slot 的关联关系。

## 5.2 覆盖场景一：覆盖普通值

初始：

```text
slot 0 = Integer
slot 1 = Integer
slot 2 = Object
```

写入：

```text
astore_1
```

结果：

```text
slot 0 = Integer
slot 1 = Object
slot 2 = Object
```

## 5.3 覆盖场景二：覆盖双槽位首 Slot

初始：

```text
slot 0 = Integer
slot 1 = Long
slot 2 = SecondSlot
slot 3 = Object
```

写入一个 Category 1 值到 Slot 1。

结果：

```text
slot 0 = Integer
slot 1 = Object
slot 2 = Unusable
slot 3 = Object
```

原 Long 已失效，第二 Slot 不再具有有效的双槽位关联。

## 5.4 覆盖场景三：覆盖双槽位第二 Slot

初始：

```text
slot 0 = Integer
slot 1 = Long
slot 2 = SecondSlot
slot 3 = Object
```

写入一个 Category 1 值到 Slot 2。

结果：

```text
slot 0 = Integer
slot 1 = Unusable
slot 2 = Object
slot 3 = Object
```

原 Long 的首 Slot 也必须失效。

## 5.5 覆盖场景四：写入 Category 2

初始：

```text
slot 0 = Integer
slot 1 = Object
slot 2 = Integer
slot 3 = Long
slot 4 = SecondSlot
```

在 Slot 1 写入 Long。

结果：

```text
slot 0 = Integer
slot 1 = Long
slot 2 = SecondSlot
slot 3 = Unusable
slot 4 = Unusable
```

原来被覆盖的对象和整数值失效。

## 5.6 覆盖原则

写入必须处理所有受影响的原始值：

1. 新值的目标 Slot。
2. Category 2 的第二 Slot。
3. 被覆盖值原有的关联 Slot。
4. 可能与新写入范围重叠的旧双槽位值。

不能只更新目标 Slot 而忽略其关联关系。

---

# 6. Local Variable API

## 6.1 初始化

```rust
pub fn new(
    max_locals: u16,
) -> Self;
```

初始情况下所有 Slot 为 Uninitialized。

## 6.2 Read

```rust
pub fn read(
    &self,
    index: u16,
) -> Result<&VerificationType, LocalVariableError>;
```

读取约束：

- 索引合法。
- Slot 必须为 Value。
- 不允许读取 SecondSlot。
- 不允许读取 Uninitialized。
- 不允许读取 Unusable。

## 6.3 Write

```rust
pub fn write(
    &mut self,
    index: u16,
    value: VerificationType,
) -> Result<(), LocalVariableError>;
```

写入约束：

- 检查目标 Slot。
- 计算宽度。
- 检查容量。
- 处理覆盖。
- 建立双槽位关联。
- 更新状态。

写入失败不得修改原状态。

## 6.4 Read Category 2

```rust
pub fn read_category2(
    &self,
    index: u16,
) -> Result<&VerificationType, LocalVariableError>;
```

必须同时检查首 Slot 和第二 Slot。

## 6.5 Write Category 2

```rust
pub fn write_category2(
    &mut self,
    index: u16,
    value: VerificationType,
) -> Result<(), LocalVariableError>;
```

只允许 Long 或 Double。

## 6.6 Clear

```rust
pub fn clear(
    &mut self,
    index: u16,
) -> Result<(), LocalVariableError>;
```

Clear 必须正确处理双槽位关联。

---

# 7. Load 指令语义

## 7.1 指令分类

| 指令 | 要求的验证类型 |
|---|---|
| iload | Integer |
| lload | Long |
| fload | Float |
| dload | Double |
| aload | Reference / 合法未初始化引用场景 |

## 7.2 Load 处理流程

```mermaid
flowchart TD
    A["Load Instruction"] --> B["Resolve Local Index"]
    B --> C["Check Index Range"]
    C --> D["Read Local Slot"]
    D --> E["Check Verification Type"]
    E --> F["Check Width"]
    F --> G["Push Operand Stack"]
    G --> H["New Frame State"]
```

## 7.3 iload

要求：

```text
Local[index] = Integer
```

结果：

```text
Stack.push(Integer)
```

## 7.4 lload

要求：

```text
Local[index] = Long
Local[index + 1] = SecondSlot
```

结果：

```text
Stack.push(Long)
```

## 7.5 aload

用于读取引用类型值。

需要支持 JVM 验证规则允许的引用状态，包括适用场景中的：

- Object。
- Null。
- Uninitialized。
- UninitializedThis。

不能将 aload 的输入限制为普通 Object。

---

# 8. Store 指令语义

## 8.1 指令分类

| 指令 | 输入验证类型 |
|---|---|
| istore | Integer |
| lstore | Long |
| fstore | Float |
| dstore | Double |
| astore | 合法引用类型 |

## 8.2 Store 处理流程

```mermaid
flowchart TD
    A["Store Instruction"] --> B["Read Operand Stack"]
    B --> C["Validate Input Type"]
    C --> D["Resolve Local Index"]
    D --> E["Check Slot Range"]
    E --> F["Prepare Local Update"]
    F --> G["Apply Overwrite Rules"]
    G --> H["Commit New Frame State"]
```

## 8.3 Store 原子性

Store 同时涉及：

- 操作数栈弹出。
- 局部变量表写入。

因此必须作为一个完整 Frame State 转换执行。

不能出现：

- 已经从栈弹出，但局部变量写入失败。
- 局部变量已写入，但栈状态未更新。

推荐在临时 Frame State 上执行，成功后一次性提交。

---

# 9. iinc 指令

## 9.1 基础语义

`iinc` 对指定局部变量执行整数增量操作。

操作数：

- Local Variable Index。
- Signed Increment。

## 9.2 类型约束

目标 Slot 必须为 Integer。

## 9.3 状态变化

例如：

```text
slot 1 = Integer
```

执行：

```text
iinc 1, 5
```

执行后：

```text
slot 1 = Integer
```

验证类型不发生变化。

## 9.4 操作数栈

iinc 不读取或修改操作数栈。

## 9.5 wide iinc

必须正确使用：

- 扩展后的局部变量索引。
- 扩展后的有符号增量值。

不得将宽度扩展错误地处理成普通 iinc。

---

# 10. wide 指令集成

## 10.1 指令范围

wide 是字节码解码中的特殊前缀。

它可扩展：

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

## 10.2 M1/M2 职责

M1：

- 识别 wide。
- 解析扩展 Opcode。
- 解析扩展局部变量索引。
- 解析扩展增量值。
- 将完整组合表示为一条 Instruction。

M2：

- 根据扩展后的操作数执行对应语义。
- 不重新解析字节码。
- 不把 wide 和后续 Opcode 错误地当作两条独立指令。

---

# 11. 初始 Local Variable State

## 11.1 初始化依据

方法初始局部变量状态由以下信息决定：

- 方法 Access Flags。
- 方法描述符。
- 所属 Class。
- 当前方法是否为构造方法。
- 参数顺序。
- 参数验证类型。

## 11.2 Static Method

例如：

```java
static void execute(int a, long b, Object c)
```

局部变量：

```text
slot 0 = Integer
slot 1 = Long
slot 2 = SecondSlot
slot 3 = Object
```

## 11.3 Instance Method

例如：

```java
void execute(int a, long b)
```

局部变量：

```text
slot 0 = Object(this)
slot 1 = Integer
slot 2 = Long
slot 3 = SecondSlot
```

## 11.4 Constructor

构造方法初始状态：

```text
slot 0 = UninitializedThis
```

参数从后续 Slot 开始分配。

不能将构造方法的 this 初始化为普通 Object。

## 11.5 参数初始化算法

```mermaid
flowchart TD
    A["Method Context"] --> B["Check ACC_STATIC"]
    B --> C{"Instance Method?"}
    C -->|Yes| D["Initialize this"]
    C -->|No| E["Skip this"]
    D --> F["Initialize Parameters"]
    E --> F
    F --> G["Apply Slot Width"]
    G --> H["Check max_locals"]
    H --> I["Initial Local State"]
```

## 11.6 参数 Slot 计算

参数类型对应 Slot 宽度：

| 参数类型 | Slot 数量 |
|---|---:|
| boolean | 1 |
| byte | 1 |
| char | 1 |
| short | 1 |
| int | 1 |
| float | 1 |
| reference | 1 |
| long | 2 |
| double | 2 |

参数 Slot 总数不能超过 `max_locals`。

---

# 12. Snapshot 模型

## 12.1 Snapshot

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalVariableSnapshot {
    pub slots: Vec<LocalVariableSlot>,
}
```

## 12.2 Snapshot 约束

必须保持：

- Slot 顺序。
- 双槽位关联。
- Verification Type。
- Uninitialized 状态。
- Unusable 状态。

## 12.3 恢复

```rust
pub fn from_snapshot(
    snapshot: &LocalVariableSnapshot,
    max_locals: u16,
) -> Result<Self, LocalVariableError>;
```

恢复时必须验证：

- 数组长度符合 max_locals。
- Category 2 值具有合法第二 Slot。
- 不存在孤立 SecondSlot。
- 所有状态均符合模型约束。

---

# 13. 与 Verification Type System 集成

## 13.1 类型检查

Local Variable Model 不负责定义类型兼容规则。

它只保存并读取 Verification Type。

例如：

```text
slot 0 = Integer
```

执行：

```text
fload_0
```

应由语义层根据指令要求拒绝。

## 13.2 未初始化对象

Uninitialized 和 UninitializedThis 必须被正确保存。

对象构造完成后，初始化状态的替换由 Verification Type System 和 Semantic Evaluator 协同完成。

不能只修改操作数栈中的对象引用，而忽略局部变量中的同一未初始化对象引用。

## 13.3 类型替换接口

建议提供：

```rust
pub fn replace_uninitialized(
    &mut self,
    target: &UninitializedObject,
    initialized: ObjectType,
) -> Result<(), LocalVariableError>;
```

该接口用于更新局部变量中所有符合目标未初始化对象身份的值。

具体对象身份和替换范围必须由 JRX-M2-005 冻结。

---

# 14. 与 Frame State 集成

## 14.1 Frame State

```rust
pub struct FrameState {
    pub locals: LocalVariableState,
    pub stack: OperandStackState,
}
```

## 14.2 原子状态转换

```mermaid
flowchart TD
    A["Input Frame"] --> B["Instruction Evaluation"]
    B --> C["Validate Stack"]
    C --> D["Validate Local Variables"]
    D --> E["Apply State Transition"]
    E --> F["Validate Result"]
    F --> G["Output Frame"]
```

Frame State 的一次转换必须同时保证：

- 操作数栈状态合法。
- 局部变量状态合法。
- 类型约束满足。
- Slot 容量约束满足。

## 14.3 不允许部分提交

任何一项失败，都不得修改输入 Frame。

---

# 15. 与 M3 的接口

M3 需要使用局部变量状态开展：

- 基本块入口状态分析。
- 局部变量定义追踪。
- 变量读取与写入分析。
- 变量存活分析。
- 数据流分析。
- SSA 转换。
- 局部变量与源码变量恢复之间的关联分析。

M3 不应重新实现 JVM 局部变量 Slot 规则。

## 15.1 M3 可消费模型

- LocalVariableState。
- LocalVariableSlot。
- LocalVariableSnapshot。
- VerificationType。
- LocalVariableWidth。

## 15.2 M3 不负责

- 重新解析局部变量指令。
- 重新实现双槽位规则。
- 修改 M2 类型体系。
- 将 Slot 直接视为 Java 源码变量。

---

# 16. Rust 模块建议

```text
local_variables/
├── mod.rs
├── state.rs
├── slot.rs
├── value.rs
├── width.rs
├── operations.rs
├── initialization.rs
├── snapshot.rs
├── overwrite.rs
├── uninitialized.rs
└── error.rs
```

最终目录归属必须遵守 JRX-TECH-002 和 JRX-TECH-003 已冻结的 Workspace 与 Crate 依赖定义。

---

# 17. 错误模型

## 17.1 LocalVariableError

```rust
pub enum LocalVariableError {
    IndexOutOfRange {
        index: u16,
        max_locals: u16,
    },
    UninitializedRead {
        index: u16,
    },
    UnusableRead {
        index: u16,
    },
    SecondSlotRead {
        index: u16,
    },
    InvalidSecondSlot,
    InvalidCategory2Layout,
    InvalidValueType,
    CapacityExceeded,
    InvalidSnapshot,
    InitializationFailed,
}
```

## 17.2 诊断上下文

诊断应包含：

- Class 标识。
- Method 标识。
- Instruction Offset。
- Opcode。
- Local Variable Index。
- 期望类型。
- 实际状态。

全局错误编码和诊断结构复用既有统一错误体系。

---

# 18. 测试规范

## 18.1 基础测试

- [ ] LocalVariableState 创建。
- [ ] Slot 初始化。
- [ ] Value 写入。
- [ ] Value 读取。
- [ ] Uninitialized 读取失败。
- [ ] Unusable 读取失败。
- [ ] SecondSlot 读取失败。
- [ ] Index 越界。

## 18.2 双槽位测试

- [ ] Long 写入。
- [ ] Double 写入。
- [ ] Long 读取。
- [ ] Double 读取。
- [ ] 第二 Slot 正确建立。
- [ ] 第二 Slot 不允许独立读取。
- [ ] 双槽位边界检查。
- [ ] 覆盖双槽位首 Slot。
- [ ] 覆盖双槽位第二 Slot。
- [ ] 新双槽位覆盖旧值。
- [ ] Snapshot 双槽位恢复。

## 18.3 指令测试

- [ ] iload。
- [ ] lload。
- [ ] fload。
- [ ] dload。
- [ ] aload。
- [ ] istore。
- [ ] lstore。
- [ ] fstore。
- [ ] dstore。
- [ ] astore。
- [ ] iinc。
- [ ] wide load/store。
- [ ] wide iinc。

## 18.4 初始状态测试

- [ ] Static Method。
- [ ] Instance Method。
- [ ] Constructor。
- [ ] Integer 参数。
- [ ] Long 参数。
- [ ] Double 参数。
- [ ] Reference 参数。
- [ ] 参数总 Slot 超过 max_locals。
- [ ] 参数边界。

## 18.5 原子性测试

验证：

- 写入失败时状态不变。
- 双槽位更新失败时状态不变。
- Store 失败时输入 Frame 不变。
- Snapshot Restore 失败时不产生部分状态。

---

# 19. 验收标准

## 19.1 模型验收

- [ ] Slot 模型完成。
- [ ] Value 与 Slot 分离。
- [ ] Category 1/2 完成。
- [ ] Uninitialized 与 Unusable 分离。
- [ ] SecondSlot 关联规则完成。

## 19.2 操作验收

- [ ] Read / Write 完成。
- [ ] 双槽位读写完成。
- [ ] 覆盖规则完成。
- [ ] iinc 完成。
- [ ] wide 集成完成。
- [ ] Snapshot 完成。
- [ ] 原子更新完成。

## 19.3 集成验收

- [ ] 方法初始局部变量状态生成完成。
- [ ] Semantic Evaluator 集成完成。
- [ ] Frame State 集成完成。
- [ ] Verification Type System 接口明确。
- [ ] M3 消费接口明确。
- [ ] 测试全部通过。
- [ ] 不执行目标 Java 程序。

---

# 20. 架构决策记录

| 编号 | 决策 |
|---|---|
| M2-ADR-039 | Local Variable 采用 Slot 数组模型 |
| M2-ADR-040 | Long/Double 使用两个连续 Slot |
| M2-ADR-041 | SecondSlot 显式标记双槽位第二部分 |
| M2-ADR-042 | Uninitialized 与 Unusable 分离 |
| M2-ADR-043 | Local Variable 数组长度固定为 max_locals |
| M2-ADR-044 | 覆盖操作必须维护双槽位完整性 |
| M2-ADR-045 | Store 与 Operand Stack Pop 构成原子状态转换 |
| M2-ADR-046 | 方法初始状态由 Access Flags 和 Descriptor 生成 |
| M2-ADR-047 | Constructor 的 this 使用 UninitializedThis |
| M2-ADR-048 | iinc 不改变 Operand Stack |
| M2-ADR-049 | wide 由 M1 解码，M2 使用扩展操作数 |
| M2-ADR-050 | 未初始化对象替换必须覆盖局部变量中的相关引用 |

---

# 21. 下一篇规范

**JRX-M2-005《JVM Verification Type System 规范》**

重点内容：

1. Verification Type 完整分类。
2. Primitive Verification Types。
3. Reference Verification Types。
4. Null Type。
5. Uninitialized Type。
6. UninitializedThis。
7. ReturnAddress。
8. Object Type 与 Array Type。
9. 类型兼容性。
10. 类型替换。
11. 类型合并基础规则。
12. Class Hierarchy 解析边界。
13. Rust 类型模型。
14. 测试与验收。

本篇完成后，继续冻结 JVM 类型系统，为 Stack Effect、Frame State 和 Semantic Validation 提供统一类型基础。