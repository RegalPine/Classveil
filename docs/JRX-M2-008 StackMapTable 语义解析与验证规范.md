# JRX-M2-008 StackMapTable 语义解析与验证规范

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M2-008 |
| 文档名称 | StackMapTable 语义解析与验证规范 |
| 所属阶段 | M2 — JVM Semantic Foundation |
| 所属模块 | Core Engine / JVM Semantic / StackMapTable |
| 前置规范 | JRX-M1-006、JRX-M1-008、JRX-M2-005、JRX-M2-007 |
| 后续规范 | JRX-M2-009、JRX-M2-010 |
| 技术语言 | Rust |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

Java Class 文件中的 Code Attribute 可以包含 StackMapTable 属性。

StackMapTable 用于提供方法中指定字节码位置的验证帧信息。

其核心作用包括：

- 描述指定位置的局部变量验证类型。
- 描述指定位置的操作数栈验证类型。
- 提供控制流汇合位置的验证约束。
- 支持 JVM 类型安全验证。
- 降低验证器重新推导全部类型状态的成本。

M1-006 已经定义 StackMapTable 的二进制属性解析入口。

M2-005 已经定义 Verification Type System。

M2-007 已经定义 FrameState 和 FrameSnapshot。

本规范负责将 M1 的原始 StackMapTable 数据转换为统一 FrameSnapshot，并建立验证关系。

## 1.2 建设目标

1. 定义 StackMapTable 语义模型。
2. 定义 Verification Type Info。
3. 定义全部 StackMapFrame 类型。
4. 定义 Offset Delta 计算。
5. 定义初始 Frame。
6. 定义 Frame 重建规则。
7. 定义 Object Verification Type 解析。
8. 定义 Uninitialized Offset 解析。
9. 建立 StackMapFrame 到 FrameSnapshot 的转换。
10. 建立 StackMapTable 与推导 Frame 的比较机制。
11. 定义版本兼容和缺失属性处理。
12. 建立完整测试和验收标准。

## 1.3 设计原则

| 原则 | 说明 |
|---|---|
| JVMS Driven | 以 JVM Specification 为最终依据 |
| Model Reuse | 复用 VerificationType 和 FrameSnapshot |
| Offset Accurate | 严格按照规范计算字节码偏移 |
| Descriptor Aware | 初始 Frame 由方法描述符决定 |
| Type Safe | 类型解析必须经过 Verification Type System |
| Version Aware | 区分不同 Class 文件版本的规则 |
| Non Executable | 不执行目标字节码 |
| Deterministic | 相同输入得到相同结果 |

---

# 2. StackMapTable 概念模型

## 2.1 定义

StackMapTable 是 Code Attribute 的嵌套属性，用于描述方法特定字节码偏移处的验证帧。

其基本结构：

```text
StackMapTable
├── number_of_entries
└── entries[]
    ├── frame_type
    ├── offset_delta
    ├── locals
    └── stack
```

实际二进制布局取决于 frame_type，不是每种 Frame 都包含完整 locals 和 stack 数组。

## 2.2 语义模型

```mermaid
flowchart TD
    A["M1 Parsed StackMapTable"] --> B["StackMapTable Decoder"]
    B --> C["Frame Entry Model"]
    C --> D["Initial Frame Resolver"]
    D --> E["Frame Offset Resolver"]
    E --> F["Verification Type Resolver"]
    F --> G["Frame Snapshot Builder"]
    G --> H["Frame State Validator"]
    H --> I["StackMap Validation Result"]
```

## 2.3 与其他模型的关系

| 模型 | 职责 |
|---|---|
| M1 StackMapTable Attribute | 保存二进制解析结果 |
| StackMapFrame | 描述压缩帧记录 |
| VerificationType | 描述 JVM 验证类型 |
| FrameSnapshot | 描述完整验证帧状态 |
| FrameState | 描述统一抽象 Frame |
| StackMap Validator | 对照和验证帧状态 |

StackMapTable 不得建立另一套独立的 Local Variables 和 Operand Stack 类型体系。

---

# 3. StackMapFrame 类型体系

## 3.1 Frame 类型

JVMS 定义的 StackMapFrame 类型包括：

1. Same Frame。
2. Same Locals 1 Stack Item Frame。
3. Same Locals 1 Stack Item Extended Frame。
4. Chop Frame。
5. Same Frame Extended。
6. Append Frame。
7. Full Frame。

## 3.2 frame_type 范围

| frame_type | 含义 |
|---|---|
| 0–63 | Same Frame |
| 64–127 | Same Locals 1 Stack Item Frame |
| 128–246 | 保留值，不得作为合法帧类型使用 |
| 247 | Same Locals 1 Stack Item Extended |
| 248–250 | Chop Frame |
| 251 | Same Frame Extended |
| 252–254 | Append Frame |
| 255 | Full Frame |

必须拒绝保留范围内的 frame_type。

## 3.3 Rust 模型

```rust
pub enum StackMapFrame {
    SameFrame {
        offset_delta: u16,
    },
    SameLocalsOneStackItem {
        offset_delta: u16,
        stack_item: VerificationTypeInfo,
    },
    SameLocalsOneStackItemExtended {
        offset_delta: u16,
        stack_item: VerificationTypeInfo,
    },
    ChopFrame {
        offset_delta: u16,
        chop_count: u8,
    },
    SameFrameExtended {
        offset_delta: u16,
    },
    AppendFrame {
        offset_delta: u16,
        appended_locals: Vec<VerificationTypeInfo>,
    },
    FullFrame {
        offset_delta: u16,
        locals: Vec<VerificationTypeInfo>,
        stack: Vec<VerificationTypeInfo>,
    },
}
```

注意：SameFrame 和 SameFrameExtended 在语义上相同，但保留不同变体有利于诊断原始编码和规范测试。

---

# 4. Verification Type Info

## 4.1 定义

Verification Type Info 描述 StackMapTable 中的验证类型条目。

JVMS 定义的类型包括：

| Tag | 类型 | 说明 |
|---|---|---|
| 0 | Top | 不可用或顶部类型 |
| 1 | Integer | JVM int 类别 |
| 2 | Float | JVM float |
| 3 | Double | JVM double |
| 4 | Long | JVM long |
| 5 | Null | Null 类型 |
| 6 | UninitializedThis | 未初始化 this |
| 7 | Object | 对象类型 |
| 8 | Uninitialized | 由 new 指令产生的未初始化对象 |

## 4.2 Rust 模型

```rust
pub enum VerificationTypeInfo {
    Top,
    Integer,
    Float,
    Double,
    Long,
    Null,
    UninitializedThis,
    Object {
        class_index: ConstantPoolIndex,
    },
    Uninitialized {
        offset: u16,
    },
}
```

## 4.3 Object 类型

Object 的 class_index 指向 Constant Pool 中的 CONSTANT_Class_info。

该项表示：

- 普通类。
- 接口。
- 数组类型描述符。

解析后转换为统一 VerificationType。

## 4.4 Uninitialized 类型

Uninitialized 的 offset 指向当前 Code 中某个 new 指令的 Opcode 起始偏移。

解析时必须验证：

1. offset 位于 Code 范围内。
2. offset 是合法指令边界。
3. 对应指令为 new。
4. new 指令关联的类型信息有效。

不能将 Uninitialized offset 解释为普通对象引用。

## 4.5 双槽位语义

StackMapTable 的 locals 使用 Verification Type 条目表达。

Long 和 Double 在验证类型数组中各自表现为一个类型条目，但在 JVM 局部变量 Slot 布局中占据两个连续槽位。

因此：

- Frame Entry 中的 locals 数量不是 max_locals。
- Long 和 Double 不能简单拆成两个 VerificationTypeInfo。
- 转换为 LocalVariableState 时必须建立正确的双槽位表示。

---

# 5. 初始 Frame

## 5.1 定义

StackMapTable 中的 Frame 是基于隐式初始 Frame 进行重建的。

隐式初始 Frame 不属于 StackMapTable entries。

初始 Frame 由当前方法定义确定。

## 5.2 初始 Locals

根据：

- ACC_STATIC。
- 当前类类型。
- 构造方法标识。
- Method Descriptor。
- 参数类型。

构造初始 Local Variables。

## 5.3 初始 Stack

方法入口处 Operand Stack 为空。

```text
Initial Stack:
[]
```

## 5.4 构造方法

构造方法的初始 Local Variables：

```text
Local 0 = UninitializedThis
```

其他参数按 Method Descriptor 顺序添加。

## 5.5 静态方法

静态方法不包含 this。

例如：

```java
static void execute(int a, long b)
```

初始验证类型：

```text
locals = [
    Integer,
    Long
]

stack = []
```

转换到 LocalVariableState 时：

```text
slot 0 = Integer
slot 1 = Long
slot 2 = SecondSlot
```

## 5.6 初始 Frame 与 max_locals

必须检查参数占用 Slot 数量不超过 max_locals。

不能因 StackMapTable 提供的 locals 较短而修改方法初始 Frame。

---

# 6. Offset Delta 计算

## 6.1 计算规则

StackMapFrame 的偏移计算必须严格遵循 JVMS。

设：

- 第一个显式 Frame 的前置偏移为 -1。
- 后续 Frame 的前置偏移为上一条显式 Frame 的偏移。

则：

```text
frame_offset = previous_frame_offset + offset_delta + 1
```

## 6.2 示例

```text
Frame 1:
    offset_delta = 10

offset = -1 + 10 + 1
       = 10

Frame 2:
    offset_delta = 5

offset = 10 + 5 + 1
       = 16

Frame 3:
    offset_delta = 3

offset = 16 + 3 + 1
       = 20
```

## 6.3 Rust 接口

```rust
pub fn resolve_frame_offsets(
    frames: &[StackMapFrame],
) -> Result<Vec<InstructionOffset>, StackMapError>;
```

## 6.4 偏移校验

必须检查：

- 计算过程中不发生整数溢出。
- Frame Offset 不超过 Code 范围。
- Frame Offset 位于合法指令边界。
- Frame Offset 不重复。
- Frame Offset 严格递增。

StackMapTable 中的显式 Frame 不能指向非法指令位置。

---

# 7. Frame 重建

## 7.1 重建原则

StackMapTable 使用压缩帧表示。

重建器必须从初始 Frame 开始，按顺序逐条恢复完整 Frame。

```mermaid
flowchart TD
    A["Initial Frame"] --> B["Read Next Frame Entry"]
    B --> C["Resolve Offset"]
    C --> D{"Frame Type"}
    D --> E["Same Frame"]
    D --> F["Same Locals One Stack Item"]
    D --> G["Chop Frame"]
    D --> H["Append Frame"]
    D --> I["Full Frame"]
    E --> J["Build Complete Frame"]
    F --> J
    G --> J
    H --> J
    I --> J
    J --> K["Validate Frame"]
    K --> L{"More Entries?"}
    L -->|Yes| B
    L -->|No| M["Completed StackMapTable"]
```

## 7.2 Same Frame

语义：

- Locals 与前一个 Frame 相同。
- Stack 为空。

```text
locals = previous.locals
stack = []
```

注意，第一条显式 Frame 的前一个 Frame 是隐式初始 Frame。

## 7.3 Same Locals 1 Stack Item Frame

语义：

- Locals 与前一个 Frame 相同。
- Stack 恰好包含一个 Verification Type。

```text
locals = previous.locals
stack = [stack_item]
```

## 7.4 Chop Frame

语义：

从前一个 Frame 的 locals 尾部移除指定数量的 Verification Type 条目。

```text
locals = previous.locals[0 .. len - chop_count]
stack = []
```

要求：

- chop_count 范围为 1 到 3。
- 不得删除超过现有条目数量。
- 不得破坏双槽位表示。
- 不得破坏验证类型数组结构。

Chop 操作按 Verification Type 条目数量计算，不是直接按 Slot 数量计算。

## 7.5 Append Frame

语义：

在前一个 Frame 的 locals 尾部追加 1 到 3 个 Verification Type 条目。

```text
locals = previous.locals + appended_locals
stack = []
```

必须在转换到 LocalVariableState 时计算 Category 2 Slot 占用。

## 7.6 Same Frame Extended

语义与 Same Frame 相同，只是使用扩展编码保存 offset_delta。

```text
locals = previous.locals
stack = []
```

## 7.7 Full Frame

Full Frame 完整提供：

- locals。
- stack。

```text
locals = encoded_locals
stack = encoded_stack
```

这是最完整的 Frame 表达形式。

## 7.8 重建器接口

```rust
pub fn reconstruct_stack_map(
    table: &StackMapTable,
    initial: &FrameSnapshot,
    context: &StackMapContext,
) -> Result<Vec<ResolvedStackMapFrame>, StackMapError>;
```

---

# 8. Verification Type 解析

## 8.1 Object 解析

Object 条目必须：

1. 检查 Constant Pool Index。
2. 确认引用类型为 CONSTANT_Class_info。
3. 解析类名或数组描述符。
4. 验证名称和描述符格式。
5. 转换为统一 VerificationType。

## 8.2 Uninitialized 解析

```rust
pub fn resolve_uninitialized_type(
    offset: u16,
    instructions: &InstructionIndex,
) -> Result<VerificationType, StackMapError>;
```

分配位置必须唯一对应一个 new 指令。

建议使用：

```rust
pub struct AllocationSite {
    pub instruction_offset: InstructionOffset,
    pub allocated_type: ClassName,
}
```

## 8.3 UninitializedThis

UninitializedThis 只能在符合 JVM 构造方法验证规则的上下文中出现。

不能在普通方法中任意创建该类型。

## 8.4 Top

Top 必须转换为 M2-005 定义的统一 Top 类型。

不得将 Top 当作普通 JVM 值压入 Operand Stack。

## 8.5 类型映射

```rust
pub fn resolve_verification_type(
    info: &VerificationTypeInfo,
    context: &StackMapContext,
) -> Result<VerificationType, StackMapError>;
```

所有类型映射必须复用 M2-005。

---

# 9. StackMapFrame 到 FrameSnapshot 转换

## 9.1 转换目标

将完整重建后的验证帧转换为统一 FrameSnapshot。

```rust
pub struct ResolvedStackMapFrame {
    pub offset: InstructionOffset,
    pub snapshot: FrameSnapshot,
}
```

## 9.2 Locals 转换

Verification Type 条目必须转换为 LocalVariableState。

转换时：

- Integer 占一个 Slot。
- Float 占一个 Slot。
- Reference 占一个 Slot。
- Long 占两个 Slot。
- Double 占两个 Slot。
- Top 按 M2-005 的 Local State 规则处理。

## 9.3 Stack 转换

Operand Stack 按 Value 模型表示。

- Long 一个 Value、两个 Slots。
- Double 一个 Value、两个 Slots。
- 其他基本类型和引用按各自 Category 处理。

不能把 Stack 中的 Long/Double 拆成两个 Value。

## 9.4 容量检查

必须验证：

```text
locals_slots <= max_locals
stack_slots <= max_stack
```

对于 StackMapTable locals 的编码条目，还必须保留其尾部省略语义。

## 9.5 接口

```rust
pub fn to_frame_snapshot(
    frame: &ResolvedStackMapFrame,
    method: &MethodContext,
) -> Result<FrameSnapshot, StackMapError>;
```

---

# 10. StackMapTable 与推导 Frame 对照

## 10.1 设计目标

StackMapTable 提供声明的验证帧约束。

Semantic Evaluator 根据指令语义推导状态。

两者必须进行一致性检查。

## 10.2 对照流程

```mermaid
flowchart TD
    A["Derived Frame State"] --> C["Frame Compatibility Checker"]
    B["StackMap Frame"] --> C
    C --> D{"Compatible?"}
    D -->|Yes| E["Validation Passed"]
    D -->|No| F["Verification Diagnostic"]
    D -->|Unknown| G["Incomplete Validation"]
```

## 10.3 对照规则

对照时必须考虑：

- Locals 对应关系。
- Stack Value 数量。
- Stack Slot 数量。
- Verification Type 兼容关系。
- Uninitialized 对象身份。
- 构造方法初始化状态。
- 数组和引用类型关系。

不能简单要求两个 Frame 的所有类型完全相等。

## 10.4 类型兼容

StackMapTable 中声明的类型与推导类型之间，必须按照 JVM 验证规则判断可赋值性和类型约束。

例如：

```text
Derived: String
Declared: Object
```

在适当的类型关系下可能兼容。

但：

```text
Derived: Object
Declared: String
```

不能仅因为两者都是引用类型就认定兼容。

## 10.5 Unknown 处理

如果缺少父类或接口信息，导致类型兼容无法确定：

- 返回 Unknown。
- 记录 Metadata Missing。
- 不得直接判定验证通过。
- 不得直接判定 Class 非法。

## 10.6 比较接口

```rust
pub fn compare_frame(
    derived: &FrameSnapshot,
    declared: &FrameSnapshot,
    context: &FrameCompatibilityContext,
) -> Result<FrameCompatibility, StackMapError>;
```

```rust
pub enum FrameCompatibility {
    Compatible,
    Incompatible,
    Unknown,
}
```

---

# 11. StackMapTable 缺失与版本兼容

## 11.1 属性缺失

不能将 StackMapTable 缺失一律判为非法。

必须根据 Class 文件版本和适用的 JVM 规范规则处理。

对于需要 StackMapTable 的类文件版本，应区分：

- 显式 StackMapTable。
- 隐式空 StackMapTable。
- 验证模式与版本适用规则。

## 11.2 版本规则

StackMapTable 是版本相关的验证机制。

实现必须根据 Class Major Version 选择相应规范行为。

不得仅根据当前 JDK 的行为推断所有历史版本的规则。

## 11.3 Legacy Subroutine

jsr、jsr_w、ret 及相关 ReturnAddress 类型涉及旧版子程序验证规则。

必须与 M2-005 的类型模型协调。

对于不支持的旧版验证语义，应返回 Unsupported，而不是错误地套用现代 Frame 规则。

## 11.4 Preview 与未来版本

未知或未来 Class 版本不能使用当前已知版本规则盲目推断。

必须遵循 M1-003 的版本策略。

---

# 12. StackMapTable Context

## 12.1 数据模型

```rust
pub struct StackMapContext<'a> {
    pub method: &'a MethodContext,
    pub class_file: &'a ClassFile,
    pub instructions: &'a InstructionIndex,
    pub hierarchy: &'a dyn ClassHierarchy,
}
```

## 12.2 InstructionIndex

```rust
pub struct InstructionIndex {
    pub instructions: Vec<InstructionLocation>,
}
```

```rust
pub struct InstructionLocation {
    pub offset: InstructionOffset,
    pub opcode: Opcode,
    pub length: u32,
}
```

InstructionIndex 必须能够：

- 按 Offset 查找指令。
- 判断 Offset 是否为指令边界。
- 判断指令是否为 new。
- 获取 new 指令分配类型。

## 12.3 FrameCompatibilityContext

```rust
pub struct FrameCompatibilityContext<'a> {
    pub hierarchy: &'a dyn ClassHierarchy,
    pub method: &'a MethodContext,
}
```

---

# 13. Rust 模块建议

```text
stack_map/
├── mod.rs
├── model.rs
├── decoder.rs
├── offset.rs
├── initial_frame.rs
├── reconstruction.rs
├── verification_type.rs
├── allocation_site.rs
├── snapshot.rs
├── compatibility.rs
├── validator.rs
├── context.rs
└── error.rs
```

具体 Crate 归属遵循 JRX-TECH-002、JRX-TECH-003。

---

# 14. 错误模型

## 14.1 StackMapError

```rust
pub enum StackMapError {
    InvalidFrameType,
    InvalidOffsetDelta,
    InvalidFrameOffset,
    DuplicateFrameOffset,
    NonInstructionBoundary,
    InvalidVerificationType,
    InvalidConstantPoolReference,
    InvalidUninitializedOffset,
    InvalidAllocationSite,
    InvalidFrameTransition,
    InvalidChopFrame,
    InvalidAppendFrame,
    InvalidFullFrame,
    InvalidLocalLayout,
    InvalidStackLayout,
    FrameCapacityExceeded,
    IncompatibleFrame,
    MetadataUnavailable,
    UnsupportedVersion,
    UnsupportedLegacySubroutine,
}
```

## 14.2 错误分类

必须区分：

| 分类 | 说明 |
|---|---|
| Invalid | 违反 JVMS 规则 |
| Unsupported | 当前实现不支持 |
| Unknown | 缺少必要信息 |
| Internal Error | 引擎内部故障 |

## 14.3 诊断信息

每条诊断应包含：

- Class。
- Method。
- StackMapTable 属性位置。
- Frame Entry Index。
- Frame Type。
- Instruction Offset。
- Verification Type。
- Expected State。
- Actual State。
- 关联 Constant Pool Index。

---

# 15. 测试规范

## 15.1 Frame Type 测试

- [ ] Same Frame。
- [ ] Same Locals 1 Stack Item Frame。
- [ ] Same Locals 1 Stack Item Extended。
- [ ] Chop Frame。
- [ ] Same Frame Extended。
- [ ] Append Frame。
- [ ] Full Frame。
- [ ] 保留 frame_type 拒绝。

## 15.2 Offset 测试

- [ ] 第一条显式 Frame。
- [ ] 连续 Frame。
- [ ] Offset Delta 为 0。
- [ ] 最大 Offset Delta。
- [ ] 累加溢出。
- [ ] 超出 Code 范围。
- [ ] 非指令边界。
- [ ] 重复 Offset。
- [ ] 非递增 Offset。

## 15.3 Verification Type 测试

- [ ] Top。
- [ ] Integer。
- [ ] Float。
- [ ] Double。
- [ ] Long。
- [ ] Null。
- [ ] UninitializedThis。
- [ ] Object。
- [ ] Uninitialized。
- [ ] 非法 Constant Pool Index。
- [ ] 非法 Object 类型引用。
- [ ] 非法 Uninitialized Offset。
- [ ] Uninitialized 指向非 new 指令。

## 15.4 重建测试

- [ ] 初始 Frame。
- [ ] Same Frame 连续重建。
- [ ] Same Locals 1 Stack Item。
- [ ] Chop Frame。
- [ ] Append Frame。
- [ ] Full Frame。
- [ ] Category 2 locals。
- [ ] Category 2 stack。
- [ ] 非法 Chop。
- [ ] 非法 Append。
- [ ] 多 Frame 连续重建。

## 15.5 Frame 对照测试

- [ ] 完全兼容。
- [ ] Reference 向上兼容。
- [ ] Reference 不兼容。
- [ ] Stack 数量不一致。
- [ ] Local 类型不一致。
- [ ] Uninitialized 身份不一致。
- [ ] Metadata 缺失。
- [ ] Unknown 结果。

## 15.6 版本测试

- [ ] 旧版本 Class。
- [ ] 现代 Class。
- [ ] 缺失 StackMapTable。
- [ ] 空 StackMapTable。
- [ ] Legacy Subroutine。
- [ ] 不支持版本。
- [ ] Preview 版本。

---

# 16. 验收标准

## 16.1 模型验收

- [ ] StackMapFrame 模型完成。
- [ ] VerificationTypeInfo 模型完成。
- [ ] Frame Offset 模型完成。
- [ ] Initial Frame Resolver 完成。
- [ ] Frame Reconstruction 完成。
- [ ] Verification Type Resolver 完成。
- [ ] FrameSnapshot 转换完成。

## 16.2 语义验收

- [ ] 全部 Frame 类型正确重建。
- [ ] Offset Delta 正确计算。
- [ ] Object 类型正确解析。
- [ ] Uninitialized 类型正确解析。
- [ ] Category 2 正确转换。
- [ ] Local Variables 双槽位正确处理。
- [ ] Operand Stack Value 模型正确复用。

## 16.3 验证验收

- [ ] 推导 Frame 对照完成。
- [ ] Type Compatibility 完成。
- [ ] Metadata Unknown 处理完成。
- [ ] 版本兼容策略完成。
- [ ] 异常输入安全拒绝。
- [ ] 测试通过。

---

# 17. 架构决策记录

| 编号 | 决策 |
|---|---|
| M2-ADR-092 | StackMapTable 作为验证帧约束输入 |
| M2-ADR-093 | 复用统一 VerificationType |
| M2-ADR-094 | 复用统一 FrameSnapshot |
| M2-ADR-095 | 隐式初始 Frame 不计入 entries |
| M2-ADR-096 | Offset 使用规范公式计算 |
| M2-ADR-097 | 保留 frame_type 编码形式 |
| M2-ADR-098 | Chop 和 Append 按 Verification Type 条目计数 |
| M2-ADR-099 | Long 和 Double 在 Slot 层体现双槽位 |
| M2-ADR-100 | Uninitialized Offset 必须定位 new 指令 |
| M2-ADR-101 | Frame Compatibility 不要求简单的类型相等 |
| M2-ADR-102 | Metadata 缺失必须支持 Unknown |
| M2-ADR-103 | StackMapTable 缺失按 Class 版本规则处理 |
| M2-ADR-104 | Legacy Subroutine 单独处理 |
| M2-ADR-105 | StackMapTable 不建立独立 Frame 模型 |

---

# 18. 下一篇规范

**JRX-M2-009《JVM Semantic Validation 规范》**

重点内容：

1. Semantic Validation 总体架构。
2. Instruction Validation。
3. Operand Stack Validation。
4. Local Variable Validation。
5. Frame State Validation。
6. Type Compatibility Validation。
7. Constructor Validation。
8. Method Invocation Validation。
9. Exception Handler Validation。
10. StackMapTable Validation。
11. Control Flow Validation 接口。
12. Validation Result。
13. Diagnostic Model。
14. Rust API。
15. 测试和验收。

M2-009 将统一组织前述各项语义检查，M2-010 则完成 M2 全系列测试与验收规范。