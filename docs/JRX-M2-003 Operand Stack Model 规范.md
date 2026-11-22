# JRX-M2-003 Operand Stack Model 规范

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M2-003 |
| 文档名称 | Operand Stack Model 规范 |
| 所属阶段 | M2 — JVM Semantic Foundation |
| 所属模块 | Core Engine / JVM Semantic / Operand Stack |
| 前置规范 | JRX-M1-007、JRX-M2-001、JRX-M2-002 |
| 后续规范 | JRX-M2-004、JRX-M2-006、JRX-M2-007 |
| 技术语言 | Rust |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

JVM 方法执行期间，每个方法调用都拥有独立的 Frame。

Frame 包含：

- Local Variables。
- Operand Stack。
- Runtime Constant Pool Reference。

Operand Stack 用于保存指令执行过程中的中间值。

例如：

```text
iconst_1
iconst_2
iadd
```

执行过程中：

```text
初始：

[]

iconst_1：

[Integer]

iconst_2：

[Integer, Integer]

iadd：

[Integer]
```

但是 JVM Operand Stack 并不是简单的 `Vec<VerificationType>`。

因为 JVM 对操作数栈容量的定义使用 Slot，而不同类型的值具有不同的 Slot 宽度。

## 1.2 建设目标

建立统一的 Operand Stack Model：

1. 栈元素抽象表示。
2. Value 与 Slot 的区别。
3. Category 1 / Category 2。
4. 栈顶与栈底顺序。
5. 栈容量约束。
6. Push / Pop / Peek 操作。
7. 栈状态快照。
8. 栈操作指令支持。
9. 类型安全约束。
10. 状态转换原子性。
11. 与 Frame State 的集成。
12. 与 Semantic Evaluator 的接口。

## 1.3 设计原则

| 原则 | 说明 |
|---|---|
| Value Oriented | 抽象栈以 JVM Value 为基本元素 |
| Slot Aware | 容量和宽度检查使用 Slot |
| Type Safe | 每个值关联 Verification Type |
| Immutable Transition | 状态转换不破坏输入状态 |
| Explicit Width | Value 宽度必须显式确定 |
| Deterministic | 相同输入产生相同输出 |
| Specification Driven | 遵循 JVMS |
| Allocation Conscious | 避免不必要的状态复制 |

---

# 2. JVM Operand Stack 基础模型

## 2.1 Operand Stack 定义

Operand Stack 是 JVM Frame 的组成部分。

它具有以下特征：

- 后进先出。
- 仅允许在栈顶进行正常 Push / Pop。
- 每个栈元素代表一个 JVM Value。
- Value 具有验证类型。
- 栈容量以 Slot 为单位。
- 不同方法拥有不同的操作数栈。

## 2.2 Stack Value 与 Slot

必须区分：

| 概念 | 含义 |
|---|---|
| Value | 一个 JVM 操作数值 |
| Slot | JVM 操作数栈的容量计量单位 |
| Category 1 | 占用一个 Slot 的 Value |
| Category 2 | 占用两个 Slot 的 Value |

例如：

```text
[Integer, Long, Double, Object]
```

Value 数量：

```text
4
```

Slot 数量：

```text
1 + 2 + 2 + 1 = 6
```

## 2.3 Category 分类

| Verification Type | Category | Slot Width |
|---|---|---:|
| Integer | 1 | 1 |
| Float | 1 | 1 |
| Object | 1 | 1 |
| Null | 1 | 1 |
| Uninitialized | 1 | 1 |
| UninitializedThis | 1 | 1 |
| Long | 2 | 2 |
| Double | 2 | 2 |

`Top` 不作为普通可压入操作数栈的运行时值使用。

`ReturnAddress` 属于历史子例程验证相关类型，必须根据具体指令和 Class 版本处理，不能将其简单等同于普通引用。

---

# 3. 核心数据模型

## 3.1 OperandStack

```rust
pub struct OperandStack {
    values: Vec<StackValue>,
    max_stack_slots: u16,
    current_stack_slots: u32,
}
```

字段说明：

| 字段 | 类型 | 说明 |
|---|---|---|
| values | Vec<StackValue> | 从栈底到栈顶的值序列 |
| max_stack_slots | u16 | Code Attribute 的最大栈容量 |
| current_stack_slots | u32 | 当前使用的 Slot 数量 |

`current_stack_slots` 可以作为缓存，但必须保证与 `values` 始终一致。

也可以通过遍历 `values` 动态计算。最终实现应基于性能测试决定，不能允许两种状态出现不一致。

## 3.2 StackValue

```rust
pub struct StackValue {
    pub value_type: VerificationType,
}
```

StackValue 表示一个完整的 JVM 验证值。

不应将 Long 或 Double 拆成两个独立的 StackValue。

## 3.3 StackValueWidth

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackValueWidth {
    Category1,
    Category2,
}
```

```rust
impl StackValueWidth {
    pub const fn slots(self) -> u32 {
        match self {
            Self::Category1 => 1,
            Self::Category2 => 2,
        }
    }
}
```

## 3.4 栈状态

```rust
pub struct OperandStackState {
    pub values: Vec<StackValue>,
}
```

状态不应包含可变的外部执行资源。

状态本身只描述某一指令位置的抽象操作数栈。

---

# 4. 栈顺序与索引约定

## 4.1 顺序约定

统一规定：

**Vec 索引 0 表示栈底，最后一个元素表示栈顶。**

例如：

```text
values = [
    Integer,
    Long,
    Object
]
```

表示：

```text
栈顶
  |
Object
Long
Integer
  |
栈底
```

## 4.2 索引约定

| 操作 | 对应位置 |
|---|---|
| Peek | 最后一个元素 |
| Pop | 删除最后一个元素 |
| Push | 添加到末尾 |
| PeekNth(0) | 栈顶 |
| PeekNth(1) | 栈顶下方第二个 Value |

所有 API 都必须遵循这一约定。

## 4.3 禁止事项

不得在不同模块中混用：

- 栈底到栈顶。
- 栈顶到栈底。
- Slot 索引。
- Value 索引。

尤其在实现 `dup_x2`、`dup2_x2` 时，必须统一索引方向。

---

# 5. Slot 计量

## 5.1 Slot 计算

```rust
impl StackValue {
    pub fn width(&self) -> StackValueWidth {
        match self.value_type {
            VerificationType::Long
            | VerificationType::Double => StackValueWidth::Category2,

            _ => StackValueWidth::Category1,
        }
    }
}
```

以上是概念示例。正式实现需要根据 Verification Type 的完整定义处理所有合法类型及非法状态。

## 5.2 当前容量计算

```rust
pub fn used_slots(
    values: &[StackValue],
) -> u32 {
    values.iter()
        .map(|value| value.width().slots())
        .sum()
}
```

正式实现应避免无检查的整数累加。

建议：

```rust
pub fn checked_used_slots(
    values: &[StackValue],
) -> Result<u32, StackError> {
    values.iter().try_fold(0u32, |total, value| {
        total.checked_add(value.width().slots())
            .ok_or(StackError::CapacityOverflow)
    })
}
```

## 5.3 容量约束

必须满足：

```text
current_stack_slots <= max_stack_slots
```

例如：

```text
max_stack = 4
```

当前栈：

```text
[Integer, Long]
```

Slot 使用量：

```text
1 + 2 = 3
```

再压入 Double：

```text
1 + 2 + 2 = 5
```

超过最大容量，应拒绝该状态转换。

## 5.4 最大容量来源

M1 的 Code Attribute 提供：

```text
max_stack
```

M2 使用该值建立 OperandStack。

M2 不得自行推断或扩大 Class 文件声明的最大栈容量。

---

# 6. 基础栈操作

## 6.1 Push

```rust
pub fn push(
    &mut self,
    value: StackValue,
) -> Result<(), StackError>
```

约束：

1. 验证值类型是否合法。
2. 计算 Slot 宽度。
3. 检查容量。
4. 执行插入。
5. 更新 Slot 计量。

Push 失败时不得修改原状态。

## 6.2 Pop

```rust
pub fn pop(
    &mut self,
) -> Result<StackValue, StackError>
```

约束：

- 空栈时产生 StackUnderflow。
- 成功时移除栈顶 Value。
- 更新 Slot 计量。
- 不允许部分修改。

## 6.3 Peek

```rust
pub fn peek(
    &self,
) -> Result<&StackValue, StackError>
```

不修改栈状态。

## 6.4 PeekNth

```rust
pub fn peek_nth(
    &self,
    depth: usize,
) -> Result<&StackValue, StackError>
```

其中：

```text
depth = 0
```

表示栈顶。

## 6.5 Clear

```rust
pub fn clear(&mut self)
```

仅用于建立合法的空栈状态。

不能将 Clear 作为绕过验证错误的通用手段。

---

# 7. 栈状态快照

## 7.1 设计目标

支持记录某个指令位置的抽象操作数栈状态。

快照用于：

- 指令语义求值。
- Frame State。
- 分支状态分析。
- StackMapTable 对照。
- 诊断信息。
- M3 数据流分析。

## 7.2 Snapshot 模型

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperandStackSnapshot {
    pub values: Vec<StackValue>,
    pub used_slots: u32,
}
```

快照不包含可变栈容器。

## 7.3 Snapshot API

```rust
pub fn snapshot(
    &self,
) -> OperandStackSnapshot;
```

```rust
pub fn from_snapshot(
    snapshot: &OperandStackSnapshot,
    max_stack_slots: u16,
) -> Result<Self, StackError>;
```

从快照恢复时必须重新验证：

- Slot 使用量。
- 最大容量。
- StackValue 合法性。
- 缓存字段一致性。

---

# 8. 栈操作指令支持

本节定义 Operand Stack 对 JVM 栈操作指令的底层支持。

具体 Opcode 与完整语义映射仍由 JRX-M2-002 负责。

## 8.1 pop

要求：

- 栈非空。
- 栈顶为 Category 1。
- 弹出一个 Value。

Category 2 不允许使用 pop。

## 8.2 pop2

存在两种合法形式：

形式 A：

```text
..., value2, value1
```

其中两个值均为 Category 1。

执行后：

```text
...
```

形式 B：

```text
..., value1
```

其中 value1 为 Category 2。

执行后：

```text
...
```

其他形式均非法。

## 8.3 dup

输入：

```text
..., value1
```

要求：

```text
value1 = Category 1
```

输出：

```text
..., value1, value1
```

## 8.4 dup_x1

输入：

```text
..., value2, value1
```

要求两个值均为 Category 1。

输出：

```text
..., value1, value2, value1
```

## 8.5 dup_x2

合法形式一：

```text
..., value3, value2, value1
```

三个值均为 Category 1。

输出：

```text
..., value1, value3, value2, value1
```

合法形式二：

```text
..., value2, value1
```

其中：

- value2 为 Category 2。
- value1 为 Category 1。

输出：

```text
..., value1, value2, value1
```

## 8.6 dup2

合法形式一：

```text
..., value2, value1
```

两个值均为 Category 1。

输出：

```text
..., value2, value1, value2, value1
```

合法形式二：

```text
..., value1
```

其中 value1 为 Category 2。

输出：

```text
..., value1, value1
```

## 8.7 dup2_x1

合法形式一：

```text
..., value3, value2, value1
```

三个值均为 Category 1。

输出：

```text
..., value2, value1, value3, value2, value1
```

合法形式二：

```text
..., value2, value1
```

其中：

- value2 为 Category 1。
- value1 为 Category 2。

输出：

```text
..., value1, value2, value1
```

## 8.8 dup2_x2

必须支持 JVMS 定义的全部四种合法形式：

| 形式 | 输入栈顶组合 | 输出栈顶组合 |
|---|---|---|
| Form 1 | 四个 Category 1 | `v2,v1,v4,v3,v2,v1` |
| Form 2 | 两个 Category 2 | `v1,v2,v1` |
| Form 3 | 两个 Category 1，底部一个 Category 2 | `v2,v1,v3,v2,v1` |
| Form 4 | 底部两个 Category 1，栈顶一个 Category 2 | `v1,v3,v2,v1` |

其中 `v1` 表示原栈顶元素，其他编号按照从栈顶向下的顺序定义。

正式实现必须逐项对照 JVMS 的 Figure 2.11.2-B，避免仅凭表格顺序实现。

## 8.9 swap

输入：

```text
..., value2, value1
```

两个值都必须是 Category 1。

输出：

```text
..., value1, value2
```

Category 2 不允许参与 swap。

---

# 9. 栈操作原子性

## 9.1 设计要求

复杂栈操作必须具有原子性。

例如 `dup2_x2`：

1. 读取当前栈。
2. 识别输入组合。
3. 验证组合合法。
4. 构建新栈序列。
5. 验证新栈容量。
6. 提交状态。

任何步骤失败，都不得修改输入状态。

## 9.2 推荐实现

```rust
pub fn apply_stack_operation(
    state: &OperandStackState,
    operation: StackOperation,
    max_stack: u16,
) -> Result<OperandStackState, StackError> {
    let mut next = state.clone();

    apply_operation_mut(&mut next, operation)?;

    validate_capacity(&next, max_stack)?;

    Ok(next)
}
```

对于性能敏感实现，可以优化为只复制受影响的栈顶元素，但必须保持同样的原子性语义。

## 9.3 StackOperation

```rust
pub enum StackOperation {
    Pop,
    Pop2,
    Dup,
    DupX1,
    DupX2,
    Dup2,
    Dup2X1,
    Dup2X2,
    Swap,
}
```

---

# 10. 栈类型约束

## 10.1 可入栈类型

操作数栈中允许出现的值必须遵循 JVM Verification Type System。

一般包括：

- Integer。
- Float。
- Long。
- Double。
- Null。
- Object。
- Uninitialized。
- UninitializedThis。
- 适用场景中的 ReturnAddress。

`Top` 不能作为普通操作数值压入栈中。

## 10.2 类型检查

栈模型负责：

- Value 存在性。
- Value 宽度。
- Category。
- 容量。
- 栈操作排列。

栈模型不负责：

- 对象继承关系。
- 接口赋值兼容。
- 数组组件类型兼容。
- 引用类型合并。
- 方法参数兼容。

这些属于 Verification Type System 与 Semantic Validator。

## 10.3 职责边界

| 检查 | 负责模块 |
|---|---|
| 栈是否为空 | Operand Stack |
| Category 是否符合指令要求 | Operand Stack / Semantic |
| Slot 容量是否超限 | Operand Stack |
| Integer 与 Float 是否匹配 | Semantic |
| 对象引用兼容性 | Verification Type System |
| Uninitialized 合法性 | Verification Type System |
| 控制流合并类型 | M3 |

---

# 11. Stack Error

## 11.1 错误模型

```rust
pub enum StackError {
    StackUnderflow,
    StackOverflow {
        required_slots: u32,
        max_slots: u16,
    },
    InvalidValueType,
    InvalidCategory,
    InvalidStackShape,
    CapacityOverflow,
    InvalidSnapshot,
}
```

## 11.2 错误上下文

错误应附带：

- Method 标识。
- Instruction Offset。
- Opcode。
- 当前栈状态。
- 预期栈形态。
- 实际栈形态。

具体诊断结构复用 JRX-M1-008 与 JRX-TECH-005 已冻结的错误与诊断约定。

---

# 12. 与 Semantic Evaluator 集成

## 12.1 交互关系

```mermaid
flowchart TD
    A["Instruction"] --> B["Semantic Definition"]
    C["Frame State"] --> D["Operand Stack"]
    B --> E["Semantic Evaluator"]
    D --> E
    E --> F["Stack Operation"]
    F --> G["New Operand Stack State"]
    G --> H["New Frame State"]
```

## 12.2 接口建议

```rust
pub trait OperandStackModel {
    fn push(
        &mut self,
        value: StackValue,
    ) -> Result<(), StackError>;

    fn pop(
        &mut self,
    ) -> Result<StackValue, StackError>;

    fn peek(
        &self,
    ) -> Result<&StackValue, StackError>;

    fn used_slots(&self) -> u32;

    fn snapshot(&self) -> OperandStackSnapshot;
}
```

## 12.3 Semantic Evaluator 不应直接修改底层 Vec

推荐通过 OperandStack API 操作栈。

不允许各 Opcode Handler 自行实现 Slot 计量、容量判断和栈序列操作。

这样可以避免不同指令组出现不同的容量和栈顺序规则。

---

# 13. 与 Frame State 的集成

## 13.1 Frame State

```rust
pub struct FrameState {
    pub locals: LocalVariableState,
    pub stack: OperandStackState,
}
```

OperandStackState 应保持独立。

Frame State 不应将局部变量与操作数栈合并为一个通用数组。

## 13.2 Frame Snapshot

```rust
pub struct FrameSnapshot {
    pub locals: LocalVariableSnapshot,
    pub stack: OperandStackSnapshot,
}
```

## 13.3 状态转换

```mermaid
flowchart LR
    A["Frame State N"] --> B["Instruction Evaluation"]
    B --> C["Frame State N+1"]

    A1["Local Variables"] --> A
    A2["Operand Stack"] --> A

    C1["Local Variables"] --> C
    C2["Operand Stack"] --> C
```

---

# 14. 与 M3 的接口

M3 需要基于 M2 的栈模型进行：

- 基本块入口状态表达。
- 基本块出口状态表达。
- 控制流路径状态传播。
- 栈状态一致性检查。
- Frame State 合并。
- IR 操作数来源分析。

M2 必须提供稳定的状态表示。

M3 不应重新实现 JVM Operand Stack。

## 14.1 M3 输入

- OperandStackState。
- StackValue。
- VerificationType。
- StackValueWidth。
- StackSnapshot。

## 14.2 M3 责任

- 跨基本块传播。
- 分支路径状态合并。
- 循环状态固定点。
- SSA 转换。
- 数据流分析。

---

# 15. 性能设计

## 15.1 数据结构选择

初期建议：

```rust
Vec<StackValue>
```

原因：

- 栈访问主要集中在末尾。
- Push/Pop 为摊销 O(1)。
- 栈状态复制简单。
- 容易实现确定性序列化。
- 便于单元测试。

不建议初期引入：

- LinkedList。
- 自定义 Arena。
- 复杂持久化数据结构。
- 多层动态分配容器。

## 15.2 状态复制优化

后续可评估：

- SmallVec。
- Arc 共享快照。
- Copy-on-write。
- 栈顶局部复制。
- 不可变状态结构。

这些优化必须以性能基准为依据，不能提前增加不必要的依赖。

## 15.3 性能指标

建立以下基准：

| 指标 | 目标 |
|---|---|
| Push/Pop | 建立基准 |
| Peek | 建立基准 |
| Stack Snapshot | 建立基准 |
| dup 系列 | 建立基准 |
| Slot 计算 | 建立基准 |
| Frame State 转换 | 建立基准 |
| 内存分配次数 | 建立基准 |

M2 初期不设没有实际测量依据的绝对性能指标。

---

# 16. 测试规范

## 16.1 基础操作测试

- [ ] 空栈 Push。
- [ ] 单值 Push。
- [ ] 多值 Push。
- [ ] Pop。
- [ ] Peek。
- [ ] PeekNth。
- [ ] StackUnderflow。
- [ ] Slot 容量检查。
- [ ] Long Push。
- [ ] Double Push。
- [ ] Snapshot。
- [ ] Snapshot Restore。

## 16.2 Category 测试

- [ ] Integer 为 Category 1。
- [ ] Float 为 Category 1。
- [ ] Object 为 Category 1。
- [ ] Null 为 Category 1。
- [ ] Long 为 Category 2。
- [ ] Double 为 Category 2。
- [ ] Top 不可作为普通 StackValue。

## 16.3 Stack Manipulation 测试

- [ ] pop 合法形式。
- [ ] pop 非法 Category 2。
- [ ] pop2 两个 Category 1。
- [ ] pop2 一个 Category 2。
- [ ] dup。
- [ ] dup_x1。
- [ ] dup_x2 两种形式。
- [ ] dup2 两种形式。
- [ ] dup2_x1 两种形式。
- [ ] dup2_x2 四种形式。
- [ ] swap。
- [ ] 所有非法组合。

## 16.4 原子性测试

对所有失败操作验证：

- 输入状态未变化。
- Slot 计数未变化。
- 栈元素顺序未变化。
- 错误类型稳定。

## 16.5 Property-Based Testing

建议使用 proptest。

属性：

1. Slot 使用量等于所有 StackValue 宽度之和。
2. Push 后 Slot 数量增加对应宽度。
3. Pop 后 Slot 数量减少对应宽度。
4. Snapshot Restore 保持状态相等。
5. 失败的操作不会修改输入。
6. 任何合法状态都不超过 max_stack。
7. Category 规则始终一致。

---

# 17. 验收标准

## 17.1 模型验收

- [ ] Value 与 Slot 分离。
- [ ] Category 1/2 模型完成。
- [ ] 栈顺序约定冻结。
- [ ] StackValue 模型完成。
- [ ] OperandStackState 完成。
- [ ] Snapshot 模型完成。

## 17.2 操作验收

- [ ] Push/Pop/Peek 完成。
- [ ] Slot 计量完成。
- [ ] 容量检查完成。
- [ ] 全部栈操作指令排列完成。
- [ ] 原子性得到验证。
- [ ] 错误模型完成。

## 17.3 集成验收

- [ ] Semantic Evaluator 可消费栈模型。
- [ ] Frame State 可集成栈状态。
- [ ] M3 接口明确。
- [ ] 不重复实现 M1 指令解析。
- [ ] 不执行目标 Java 程序。

---

# 18. 架构决策记录

| 编号 | 决策 |
|---|---|
| M2-ADR-028 | Operand Stack 以 Value 为基本元素 |
| M2-ADR-029 | Stack Capacity 以 Slot 为计量单位 |
| M2-ADR-030 | Long/Double 作为单个 Category 2 Value |
| M2-ADR-031 | Vec 顺序固定为栈底到栈顶 |
| M2-ADR-032 | PeekNth 使用从栈顶开始的深度 |
| M2-ADR-033 | 栈状态快照独立于可变栈容器 |
| M2-ADR-034 | 栈操作失败不得修改输入状态 |
| M2-ADR-035 | dup 系列必须完整实现 JVMS 合法排列 |
| M2-ADR-036 | Operand Stack 不负责对象类型兼容性 |
| M2-ADR-037 | Semantic Evaluator 通过栈 API 操作栈 |
| M2-ADR-038 | 初期使用 Vec 作为栈容器 |

---

# 19. 下一篇规范

**JRX-M2-004《Local Variable Frame Model 规范》**

重点内容：

1. Local Variable Table 抽象模型。
2. Slot 与 Value 的区别。
3. Long/Double 双槽位。
4. 局部变量初始化状态。
5. Load / Store 语义。
6. iinc 语义。
7. wide 指令支持。
8. 双槽位覆盖和失效规则。
9. 局部变量状态快照。
10. Frame State 集成。
11. Rust 实现接口。
12. 测试和验收规范。

本篇完成后，继续建立 Local Variable Model，与 Operand Stack 共同构成 JVM Frame 的基础状态模型。