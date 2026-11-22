# JRX-M1-007《Code 与字节码读取规范》

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M1-007 |
| 文档名称 | Code 与字节码读取规范 |
| 所属阶段 | M1 — Java Class Foundation |
| 所属模块 | Core Engine / Class File Processing |
| 技术栈 | Rust |
| 前置规范 | JRX-M1-001 ～ JRX-M1-006 |
| 关联规范 | JRX-CORE-002、JRX-CORE-003、JRX-CORE-004 |
| 后续规范 | JRX-M1-008《Class 文件校验与诊断规范》 |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

Java 方法的实际执行逻辑保存在 Code Attribute 中。

Code Attribute 包含：

- 最大操作数栈深度。
- 最大局部变量表槽位数。
- 字节码指令序列。
- 异常处理表。
- 嵌套 Attribute。

Classveil 必须能够独立读取 Java Class 文件中的原始字节码，并准确识别每条指令的边界和编码结构。

这是后续 JVM 语义分析的基础。

## 1.2 建设目标

本规范定义：

1. Code Attribute 二进制结构。
2. Code 数据模型。
3. Bytecode Reader。
4. Opcode 体系。
5. Instruction 编码模型。
6. 固定长度指令解析。
7. 变长指令解析。
8. `tableswitch` 解析。
9. `lookupswitch` 解析。
10. `wide` 指令解析。
11. Exception Table 解析。
12. Code 嵌套 Attribute 解析。
13. 指令偏移与边界校验。
14. Rust API 和测试规范。

## 1.3 非目标

M1 不负责：

- JVM 操作数栈模拟。
- 局部变量类型推断。
- 指令语义解释。
- 控制流图构建。
- 数据流分析。
- 类型推断。
- 方法调用关系推导。
- Java 源码恢复。

这些能力分别由 M2、M3、M4 负责。

## 1.4 核心设计原则

| 原则 | 说明 |
|---|---|
| Raw Byte Preservation | 保留原始 Code 字节 |
| Exact Instruction Boundary | 准确识别指令边界 |
| Offset Preservation | 保留原始字节码偏移 |
| Variable Length Support | 正确处理变长指令 |
| Version Aware | 指令合法性结合 Class 版本 |
| No Semantic Execution | 不执行指令语义 |
| Bounded Parsing | 所有读取受到 Code 长度约束 |
| Deterministic Parsing | 相同输入产生确定结果 |

---

# 2. Code Attribute 二进制结构

## 2.1 结构定义

```text
Code_attribute {
    u2 attribute_name_index;
    u4 attribute_length;

    u2 max_stack;
    u2 max_locals;

    u4 code_length;
    u1 code[code_length];

    u2 exception_table_length;

    {
        u2 start_pc;
        u2 end_pc;
        u2 handler_pc;
        u2 catch_type;
    } exception_table[exception_table_length];

    u2 attributes_count;
    attribute_info attributes[attributes_count];
}
```

## 2.2 字段说明

| 字段 | 类型 | 说明 |
|---|---|---|
| max_stack | u2 | 最大操作数栈深度 |
| max_locals | u2 | 最大局部变量表槽位数 |
| code_length | u4 | 字节码长度 |
| code | u1[] | 原始字节码 |
| exception_table_length | u2 | 异常处理项数量 |
| exception_table | table | 异常处理表 |
| attributes_count | u2 | 嵌套 Attribute 数量 |
| attributes | attribute_info[] | Code 嵌套属性 |

## 2.3 Code Length 约束

按照 JVM Class 文件格式：

\[
0 < code\_length < 65536
\]

因此：

```rust
pub const MAX_CODE_LENGTH: u32 = 65_535;
```

必须验证：

- `code_length` 不为 0。
- `code_length` 不超过 65535。
- Code 区域完整存在。
- Code 长度不超过父 Attribute 的剩余区域。

不能将 `u4` 直接转换为 `usize` 后分配内存，必须先执行范围和资源预算检查。

## 2.4 Code Attribute 的长度核对

Code Attribute 的内容长度可以根据其内部结构计算：

\[
\begin{aligned}
L ={}& 2 + 2 + 4 + code\_length\\
 &+ 2 + 8 \times exception\_table\_length\\
 &+ 2 + \sum AttributeLength_i
\end{aligned}
\]

其中每个嵌套 Attribute 的总长度包括其 6 字节头部。

最终实际消费长度必须与外层 `attribute_length` 一致。

---

# 3. Code 数据模型

## 3.1 CodeAttribute

```rust
#[derive(Debug, Clone)]
pub struct CodeAttribute {
    pub max_stack: u16,
    pub max_locals: u16,

    pub code: CodeBody,

    pub exception_table: Vec<ExceptionHandler>,

    pub attributes: Vec<AttributeInfo>,
}
```

## 3.2 CodeBody

```rust
#[derive(Debug, Clone)]
pub struct CodeBody {
    pub bytes: Vec<u8>,
    pub instructions: Vec<Instruction>,
    pub byte_length: u32,
}
```

说明：

- `bytes` 保存原始 Code 字节。
- `instructions` 保存指令边界和编码信息。
- `byte_length` 保存原始 Code 长度。

实现时可以通过共享不可变字节存储避免重复复制。

## 3.3 ExceptionHandler

```rust
#[derive(Debug, Clone)]
pub struct ExceptionHandler {
    pub start_pc: CodeOffset,
    pub end_pc: CodeOffset,
    pub handler_pc: CodeOffset,
    pub catch_type: Option<CpIndex>,
}
```

## 3.4 CodeOffset

```rust
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord
)]
pub struct CodeOffset(pub u32);
```

使用独立类型区分：

- Class File Byte Offset。
- Code Byte Offset。
- Constant Pool Index。

禁止将三者混用。

---

# 4. Opcode 体系

## 4.1 Opcode 定义

Java JVM 指令使用一个字节表示 Opcode。

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opcode(pub u8);
```

Opcode 是原始编码标识，不代表其语义已经解析。

## 4.2 指令分类

建议按编码形式分类，而不是仅按业务语义分类。

| 分类 | 说明 | 示例 |
|---|---|---|
| No Operand | 无操作数 | nop、return |
| Immediate | 立即数 | bipush、sipush |
| Constant Pool | 常量池索引 | ldc、getfield |
| Local Variable | 局部变量索引 | iload、astore |
| Branch | 分支偏移 | ifeq、goto |
| Invoke | 方法调用 | invokevirtual、invokestatic |
| Type | 类型相关 | new、checkcast |
| Switch | 多分支 | tableswitch、lookupswitch |
| Wide | 指令扩展 | wide |
| Reserved | 保留编码 | breakpoint、impdep |

## 4.3 Opcode Registry

建议建立统一 Opcode 描述表：

```rust
pub struct OpcodeDefinition {
    pub opcode: Opcode,
    pub mnemonic: &'static str,
    pub encoding: InstructionEncoding,
    pub introduced_version: Option<ClassFileVersion>,
}
```

其中 `InstructionEncoding` 描述操作数的二进制编码形式。

不建议将全部解析逻辑分散在多个无关联的 `match` 中。

Opcode Registry 应作为唯一的指令编码元数据来源。

## 4.4 未定义 Opcode

遇到未定义 Opcode 时：

- 不得猜测指令长度。
- 不得继续按随机字节解释后续指令。
- 返回明确的非法 Opcode 诊断。
- 保留原始 Code 字节供诊断使用。

必须区分未定义 Opcode 和 JVM 规范中具有特殊用途的保留 Opcode。

---

# 5. Instruction 模型

## 5.1 通用模型

```rust
#[derive(Debug, Clone)]
pub struct Instruction {
    pub offset: CodeOffset,
    pub opcode: Opcode,
    pub length: u32,
    pub operands: InstructionOperands,
}
```

## 5.2 InstructionOperands

```rust
#[derive(Debug, Clone)]
pub enum InstructionOperands {
    None,
    Immediate(ImmediateOperand),
    ConstantPool(ConstantPoolOperand),
    LocalVariable(LocalVariableOperand),
    Branch(BranchOperand),
    Invoke(InvokeOperand),
    Type(TypeOperand),
    Switch(SwitchOperand),
    Wide(WideOperand),
}
```

## 5.3 原始编码保留

建议在 Instruction 中提供原始编码区间：

```rust
pub struct Instruction {
    pub offset: CodeOffset,
    pub opcode: Opcode,
    pub length: u32,
    pub operands: InstructionOperands,
    pub raw_range: CodeRange,
}
```

```rust
pub struct CodeRange {
    pub start: CodeOffset,
    pub end: CodeOffset,
}
```

这样可以：

- 重新读取原始操作数。
- 输出指令十六进制编码。
- 生成反汇编列表。
- 支持后续语义分析。
- 保留原始编码证据。

---

# 6. 固定长度指令解析

## 6.1 解析模型

固定长度指令的操作数长度由 Opcode 决定。

例如：

| 指令 | 操作数长度 |
|---|---:|
| nop | 0 |
| iconst_0 | 0 |
| bipush | 1 |
| sipush | 2 |
| ldc | 1 |
| ldc_w | 2 |
| iload | 1 |
| iinc | 2 |
| goto | 2 |
| getfield | 2 |
| invokeinterface | 4 |
| invokedynamic | 4 |
| multianewarray | 3 |
| goto_w | 4 |

表格只列举部分常见指令。

## 6.2 Immediate Operand

```rust
pub enum ImmediateOperand {
    SignedByte(i8),
    SignedShort(i16),
}
```

必须保留有符号语义。

不能将 `bipush` 的操作数错误解释为无符号整数。

## 6.3 Constant Pool Operand

```rust
pub struct ConstantPoolOperand {
    pub index: CpIndex,
}
```

具体引用类型检查可以在字节码校验阶段完成。

## 6.4 Local Variable Operand

```rust
pub struct LocalVariableOperand {
    pub index: u16,
}
```

对于隐式局部变量指令，例如 `iload_0`，可以在解析时提取其隐式索引。

但原始 Opcode 必须保留。

## 6.5 Branch Operand

```rust
pub struct BranchOperand {
    pub relative_offset: i32,
    pub target: CodeOffset,
}
```

分支偏移相对于当前指令 Opcode 的起始位置计算。

目标位置必须经过边界检查。

目标位置必须落在 Code 区域内，并在后续指令边界校验中确认其为合法指令起始位置。

---

# 7. tableswitch 解析

## 7.1 指令结构

```text
tableswitch {
    u1 opcode;
    u1 padding[0..3];
    s4 default;
    s4 low;
    s4 high;
    s4 jump_offsets[high - low + 1];
}
```

## 7.2 对齐规则

`tableswitch` 的第一个操作数字节必须位于 Code 起始位置之后的 4 字节边界。

Padding 数量：

\[
padding = (4 - ((offset + 1) \bmod 4)) \bmod 4
\]

其中 `offset` 为当前指令 Opcode 的 Code 偏移。

## 7.3 数据模型

```rust
pub struct TableSwitchOperand {
    pub default_target: CodeOffset,
    pub low: i32,
    pub high: i32,
    pub targets: Vec<CodeOffset>,
}
```

## 7.4 校验规则

必须验证：

- Padding 长度正确。
- `high >= low`。
- Case 数量计算不溢出。
- 操作数区域完整。
- 跳转目标计算不溢出。
- 所有目标位于 Code 区域内。

Case 数量：

\[
count = high - low + 1
\]

计算必须采用受检查的整数运算。

不得先使用有符号整数计算，再无检查转换为 `usize`。

---

# 8. lookupswitch 解析

## 8.1 指令结构

```text
lookupswitch {
    u1 opcode;
    u1 padding[0..3];
    s4 default;
    s4 npairs;
    {
        s4 match;
        s4 offset;
    } pairs[npairs];
}
```

## 8.2 数据模型

```rust
pub struct LookupSwitchOperand {
    pub default_target: CodeOffset,
    pub pairs: Vec<LookupSwitchPair>,
}

pub struct LookupSwitchPair {
    pub match_value: i32,
    pub target: CodeOffset,
}
```

## 8.3 校验规则

- Padding 长度正确。
- `npairs` 不得为负。
- Pair 数量不超过剩余 Code 区域允许的上限。
- Pair 数量计算不得溢出。
- Match 值必须严格递增。
- 跳转目标必须在 Code 区域内。

---

# 9. wide 指令解析

## 9.1 指令结构

`wide` 用于扩展部分局部变量访问指令和 `iinc` 指令的操作数宽度。

支持：

- iload。
- fload。
- aload。
- lload。
- dload。
- istore。
- fstore。
- astore。
- lstore。
- dstore。
- ret。
- iinc。

结构：

```text
wide {
    u1 opcode;
    u1 modified_opcode;

    if modified_opcode == iinc {
        u2 index;
        s2 const;
    } else {
        u2 index;
    }
}
```

## 9.2 数据模型

```rust
pub struct WideOperand {
    pub modified_opcode: Opcode,
    pub index: u16,
    pub increment: Option<i16>,
}
```

## 9.3 校验规则

- modified_opcode 必须属于允许集合。
- 非 iinc 指令不能读取 increment。
- iinc 必须读取完整的有符号 16 位增量。
- 操作数区域不能越界。

`wide` 与后续被修饰的指令共同构成一条完整指令。

不能将 modified_opcode 识别为独立指令。

---

# 10. 指令读取器

## 10.1 BytecodeReader

建议：

```rust
pub struct BytecodeReader<'a> {
    code: &'a [u8],
    position: u32,
}
```

核心接口：

```rust
impl<'a> BytecodeReader<'a> {
    pub fn read_u1(&mut self) -> Result<u8, BytecodeReadError>;

    pub fn read_u2(&mut self) -> Result<u16, BytecodeReadError>;

    pub fn read_u4(&mut self) -> Result<u32, BytecodeReadError>;

    pub fn read_i2(&mut self) -> Result<i16, BytecodeReadError>;

    pub fn read_i4(&mut self) -> Result<i32, BytecodeReadError>;

    pub fn position(&self) -> CodeOffset;

    pub fn remaining(&self) -> u32;
}
```

所有多字节操作数均采用 Big-Endian。

## 10.2 指令读取流程

```mermaid
flowchart TD
    A[Start Code] --> B{Remaining Bytes?}
    B -->|No| H[Finish]
    B -->|Yes| C[Read Opcode]
    C --> D[Lookup Opcode Definition]
    D --> E{Encoding Type}
    E -->|Fixed| F[Read Fixed Operands]
    E -->|Switch| G[Read Switch Operands]
    E -->|Wide| I[Read Modified Instruction]
    F --> J[Build Instruction]
    G --> J
    I --> J
    J --> K[Record Offset and Length]
    K --> B
```

## 10.3 读取失败

读取失败时必须返回：

- 当前 Code 偏移。
- 当前 Opcode。
- 期望读取长度。
- 实际剩余长度。

不能使用默认值填充缺失操作数。

---

# 11. Instruction Boundary Map

## 11.1 设计目标

指令边界映射用于记录：

- 指令起始位置。
- 指令结束位置。
- 指令长度。
- Opcode。

建议：

```rust
pub struct InstructionBoundaryMap {
    pub starts: Vec<CodeOffset>,
    pub ends: Vec<CodeOffset>,
}
```

## 11.2 边界约束

所有指令必须满足：

\[
InstructionEnd = InstructionStart + InstructionLength
\]

相邻指令必须满足：

\[
InstructionEnd_i = InstructionStart_{i+1}
\]

最后一条指令必须满足：

\[
InstructionEnd_{last} = code\_length
\]

## 11.3 分支目标验证

指令解析结束后，建立完整指令边界集合。

再检查所有分支目标：

- 必须位于 Code 范围内。
- 必须指向一条指令的起始位置。
- 不能指向操作数中间。
- 不能指向 Code 末尾。

该步骤属于结构级字节码校验，不涉及控制流图构建。

---

# 12. Exception Table

## 12.1 二进制结构

```text
exception_table {
    u2 start_pc;
    u2 end_pc;
    u2 handler_pc;
    u2 catch_type;
}
```

## 12.2 语义

| 字段 | 说明 |
|---|---|
| start_pc | 受保护区域起始位置 |
| end_pc | 受保护区域结束位置，不包含该位置 |
| handler_pc | 异常处理入口 |
| catch_type | 捕获异常类型，0 表示匹配任意异常 |

## 12.3 校验规则

必须满足：

\[
0 \le start\_pc < end\_pc \le code\_length
\]

同时：

- `start_pc` 必须是指令起始位置。
- `end_pc` 必须是指令起始位置，或者等于 `code_length`。
- `handler_pc` 必须是指令起始位置。
- `catch_type` 非零时必须指向 Class Entry。

## 12.4 数据模型

```rust
pub struct ExceptionHandler {
    pub start_pc: CodeOffset,
    pub end_pc: CodeOffset,
    pub handler_pc: CodeOffset,
    pub catch_type: Option<CpIndex>,
}
```

注意：Exception Table 只是方法异常处理结构，不等同于 Java 源码中的 try/catch 语法树。

源码级结构恢复留给 M4。

---

# 13. Code 嵌套 Attribute

## 13.1 支持属性

主要包括：

| Attribute | 用途 |
|---|---|
| StackMapTable | 验证帧 |
| LineNumberTable | 行号映射 |
| LocalVariableTable | 局部变量元数据 |
| LocalVariableTypeTable | 泛型局部变量签名 |
| RuntimeVisibleTypeAnnotations | 可见类型注解 |
| RuntimeInvisibleTypeAnnotations | 不可见类型注解 |

## 13.2 Code Owner

Code 内部属性统一使用：

```rust
AttributeOwner::Code
```

## 13.3 解析顺序

Code Attribute 的解析顺序：

1. max_stack。
2. max_locals。
3. code_length。
4. code[]。
5. exception_table_length。
6. exception_table[]。
7. attributes_count。
8. 嵌套 attributes[]。

## 13.4 Code 解析与 Attribute 解析分离

Code Parser 负责：

- Code 固定字段。
- 原始字节码。
- 指令边界。
- Exception Table。

Attribute Parser 负责：

- 嵌套 Attribute 通用结构。
- 标准嵌套属性分发。
- 未知属性保留。

二者通过 CodeParseContext 协作。

---

# 14. Code 与 Method 约束

## 14.1 Code 属性存在性

对于普通方法：

- 具备可执行方法体的方法通常必须有 Code。
- Abstract 方法不能有 Code。
- Native 方法不能有 Code。

构造方法和类初始化方法还需要满足各自的特殊约束。

具体校验必须结合 Method Access Flags 和 Class 文件版本。

## 14.2 max_stack

M1 只读取 `max_stack`，不计算实际最大栈深度。

后续 M2 可以通过 JVM 指令语义分析计算栈状态，并与声明值对照。

## 14.3 max_locals

M1 只读取 `max_locals`。

后续 M2 根据：

- 方法静态属性。
- 参数描述符。
- long/double 双槽位规则。
- 局部变量指令。

检查局部变量槽位访问是否合法。

---

# 15. 版本和指令兼容性

## 15.1 版本约束

字节码解析器必须使用 ClassFileVersion。

部分指令或指令语义与 Class 文件版本有关。

例如：

- `invokedynamic` 与 Java 7 引入的动态调用机制相关。
- `jsr`、`jsr_w`、`ret` 属于历史子程序机制，现代 Class 文件中受到版本限制。
- `invokespecial`、`invokestatic` 对 Interface Method Reference 的支持存在版本演进。

## 15.2 解析与合法性分离

必须区分：

1. 能识别 Opcode。
2. 能读取 Opcode 编码。
3. Opcode 在当前版本中是否合法。
4. Opcode 的操作数引用是否满足规范。
5. Opcode 的执行语义是否正确。

M1 负责前三项的结构基础和必要校验，不负责第五项。

---

# 16. Rust 模块建议

```text
classfile/
├── code/
│   ├── mod.rs
│   ├── model.rs
│   ├── code_parser.rs
│   ├── bytecode_reader.rs
│   ├── opcode.rs
│   ├── opcode_registry.rs
│   ├── instruction.rs
│   ├── instruction_decoder.rs
│   ├── switch.rs
│   ├── wide.rs
│   ├── exception_table.rs
│   ├── boundary_map.rs
│   └── validator.rs
```

以上是逻辑模块划分建议，不代表已经冻结具体 Crate 名称。

模块依赖：

```mermaid
flowchart TD
    A[Code Parser] --> B[Bytecode Reader]
    A --> C[Exception Table Parser]
    A --> D[Attribute Parser]
    B --> E[Opcode Registry]
    B --> F[Instruction Decoder]
    F --> G[Instruction Model]
    G --> H[Boundary Map]
    H --> I[Code Validator]
```

---

# 17. 错误与诊断

## 17.1 错误类型

```rust
pub enum CodeParseError {
    InvalidCodeLength,
    TruncatedCode,
    InvalidOpcode,
    InvalidInstructionEncoding,
    InvalidSwitchPadding,
    InvalidSwitchRange,
    InvalidWideOpcode,
    InvalidBranchTarget,
    InvalidExceptionTable,
    InvalidCatchType,
    InvalidNestedAttribute,
    InstructionBoundaryMismatch,
    ResourceLimitExceeded,
}
```

## 17.2 错误编码建议

| 编码 | 说明 |
|---|---|
| CV-ENG-CODE-001 | Invalid Code Length |
| CV-ENG-CODE-002 | Truncated Code |
| CV-ENG-CODE-003 | Invalid Opcode |
| CV-ENG-CODE-004 | Invalid Instruction Encoding |
| CV-ENG-CODE-005 | Invalid Switch Padding |
| CV-ENG-CODE-006 | Invalid Switch Range |
| CV-ENG-CODE-007 | Invalid Wide Opcode |
| CV-ENG-CODE-008 | Invalid Branch Target |
| CV-ENG-CODE-009 | Invalid Exception Table |
| CV-ENG-CODE-010 | Invalid Catch Type |
| CV-ENG-CODE-011 | Instruction Boundary Mismatch |
| CV-ENG-CODE-012 | Resource Limit Exceeded |

错误编码最终登记到统一错误体系。

## 17.3 诊断定位

每条诊断尽可能包含：

- Class File Offset。
- Code Offset。
- Opcode。
- Instruction Index。
- Method Index。
- Exception Table Index。
- Attribute Offset。
- 原始字节片段。

---

# 18. 测试规范

## 18.1 Code Attribute 测试

覆盖：

- 正常 Code。
- 最小 Code。
- 最大合法 Code。
- 空 Code。
- 超长 Code。
- 截断 Code。
- Attribute Length 不匹配。

## 18.2 固定长度指令测试

覆盖所有定义的 Opcode：

- 零操作数。
- 单字节操作数。
- 双字节操作数。
- 四字节操作数。
- Constant Pool 索引。
- Local Variable 索引。
- Branch 偏移。

测试必须使用权威指令表生成测试向量，不能仅测试常见指令。

## 18.3 Switch 测试

`tableswitch`：

- 四种 Padding 结果。
- 最小 Case 数量。
- 大量 Case。
- high 小于 low。
- 负数 low/high。
- 越界操作数。
- 跳转目标非法。

`lookupswitch`：

- 零 Pair。
- 一个 Pair。
- 多 Pair。
- 负数 Pair 数量。
- Match 非递增。
- 操作数截断。
- 非法目标。

## 18.4 Wide 测试

覆盖：

- Wide ILOAD。
- Wide FLOAD。
- Wide ALOAD。
- Wide LLOAD。
- Wide DLOAD。
- Wide ISTORE。
- Wide FSTORE。
- Wide ASTORE。
- Wide LSTORE。
- Wide DSTORE。
- Wide RET。
- Wide IINC。
- 非法 modified_opcode。
- 截断操作数。

## 18.5 Exception Table 测试

覆盖：

- 合法范围。
- 空范围。
- 起始偏移越界。
- 结束偏移越界。
- Handler 越界。
- 非指令边界。
- catch_type 为 0。
- catch_type 非法。
- 多个重叠异常处理区间。

## 18.6 Fuzz 测试

重点对以下模块执行 Fuzz：

- BytecodeReader。
- InstructionDecoder。
- SwitchDecoder。
- WideDecoder。
- ExceptionTableParser。
- CodeAttributeParser。

必须保证：

- 不发生 Panic。
- 不发生越界读取。
- 不发生整数溢出。
- 不出现无限循环。
- 不进行无预算分配。
- 任意输入均能确定性终止。

---

# 19. 实施任务

| 任务 | 内容 | 交付物 |
|---|---|---|
| WF-M1-007-01 | Code Model | CodeAttribute 模型 |
| WF-M1-007-02 | Code Parser | Code Attribute 解析器 |
| WF-M1-007-03 | Opcode Registry | Opcode 定义表 |
| WF-M1-007-04 | Bytecode Reader | 字节码读取器 |
| WF-M1-007-05 | Instruction Decoder | 指令解码器 |
| WF-M1-007-06 | Switch Decoder | Switch 解码器 |
| WF-M1-007-07 | Wide Decoder | Wide 解码器 |
| WF-M1-007-08 | Exception Table | 异常处理表解析器 |
| WF-M1-007-09 | Boundary Map | 指令边界映射 |
| WF-M1-007-10 | Code Validator | Code 结构校验 |
| WF-M1-007-11 | Tests & Fuzz | 测试与 Fuzz |

---

# 20. 验收标准

## 20.1 功能验收

- [ ] 正确解析 Code Attribute。
- [ ] 正确读取 max_stack 和 max_locals。
- [ ] 正确读取原始字节码。
- [ ] 能够识别全部已定义 Opcode。
- [ ] 能够解析所有固定长度指令。
- [ ] 能够解析 tableswitch。
- [ ] 能够解析 lookupswitch。
- [ ] 能够解析 wide。
- [ ] 能够解析 Exception Table。
- [ ] 能够建立 Instruction Boundary Map。
- [ ] 能够解析 Code 嵌套 Attribute。
- [ ] 能够定位非法分支目标。

## 20.2 安全验收

- [ ] Code 长度严格受限。
- [ ] 所有指令读取均受 Code 区域约束。
- [ ] Switch 数量计算不会溢出。
- [ ] Branch Target 计算不会溢出。
- [ ] Wide 操作数读取不会越界。
- [ ] Exception Table 不会引用非法边界。
- [ ] Fuzz 测试无 Panic。
- [ ] 不执行任何目标 Java 字节码。

## 20.3 集成验收

- [ ] 与 Attribute Parser 集成。
- [ ] 与 Constant Pool 集成。
- [ ] 与 MethodInfo 集成。
- [ ] 与 ClassFileVersion 集成。
- [ ] 与 Diagnostic 集成。
- [ ] 能够为 M2 提供原始指令序列。

---

# 21. 架构决策总结

| 决策编号 | 决策内容 |
|---|---|
| M1-ADR-067 | Code Attribute 使用独立 Code 模型 |
| M1-ADR-068 | Code 长度必须满足 JVM 格式限制 |
| M1-ADR-069 | 原始字节码必须保留 |
| M1-ADR-070 | Opcode 使用统一 Registry |
| M1-ADR-071 | Instruction 必须保留原始偏移和长度 |
| M1-ADR-072 | Switch 指令使用专用解析器 |
| M1-ADR-073 | Wide 与修饰指令构成一条完整指令 |
| M1-ADR-074 | Branch 偏移相对于 Opcode 起始位置计算 |
| M1-ADR-075 | 建立独立 Instruction Boundary Map |
| M1-ADR-076 | Exception Table 与指令边界进行关联校验 |
| M1-ADR-077 | Code 嵌套 Attribute 复用统一 Attribute Parser |
| M1-ADR-078 | M1 不执行 JVM 指令语义分析 |
| M1-ADR-079 | 所有字节码读取必须受到 Code 长度和资源预算限制 |

---

# 22. M1 进度

| 编号 | 规范 | 状态 |
|---|---|---|
| JRX-M1-001 | Java Class 文件处理总体架构规范 | 已生成 |
| JRX-M1-002 | Class 文件二进制读取规范 | 已生成 |
| JRX-M1-003 | Class 文件头与版本解析规范 | 已生成 |
| JRX-M1-004 | Constant Pool 解析规范 | 已生成 |
| JRX-M1-005 | Class 结构解析规范 | 已生成 |
| JRX-M1-006 | Class Attributes 解析规范 | 已生成 |
| JRX-M1-007 | Code 与字节码读取规范 | 本篇完成 |
| JRX-M1-008 | Class 文件校验与诊断规范 | 待生成 |
| JRX-M1-009 | Class Foundation 测试与验收规范 | 待生成 |

**下一篇：JRX-M1-008《Class 文件校验与诊断规范》。**

重点建立统一 Class Validator、Constant Pool 引用验证、结构约束验证、版本兼容验证、字节码结构验证、诊断等级、错误定位和校验报告模型。

完成 M1-008 后，只剩 M1-009《Class Foundation 测试与验收规范》，即可完成 M1 的九篇规范文档。