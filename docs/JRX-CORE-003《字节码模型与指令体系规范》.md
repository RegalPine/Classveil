# JRX-CORE-003《字节码模型与指令体系规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-CORE-003 |
| 规范名称 | 字节码模型与指令体系规范 |
| 产品 | Classveil |
| 系列 | JRX-CORE |
| 版本 | V1.0 |
| 状态 | 正式设计规范 |
| 技术语言 | Rust |
| 前置规范 | JRX-CORE-001、JRX-CORE-002 |

---

## 1. 规范目的

定义 Classveil 对 JVM Bytecode 的指令建模、Opcode 识别、操作数解析、指令长度计算、指令位置映射、异常解码、指令验证及模型组织方式。

本规范建立统一的 Bytecode Model，使后续 JVM Semantic Engine、IR Engine、CFG Engine 和 Decompilation Engine 能够基于稳定的指令结构进行分析。

本规范不定义具体指令的执行语义。

---

## 2. 设计目标

### 2.1 核心目标

- 完整覆盖 JVM 指令体系。
- 建立类型化 Instruction Model。
- 统一 Opcode 表达。
- 正确处理 Operand。
- 支持变长指令。
- 支持 Switch 指令。
- 支持 Wide 指令。
- 正确计算 Instruction Offset。
- 支持指令边界验证。
- 支持错误指令定位。
- 支持不完整及非法字节码诊断。
- 为后续语义分析提供稳定数据。

### 2.2 非目标

Bytecode Engine 不负责：

- 执行 JVM 指令。
- 模拟完整 JVM Runtime。
- 解释操作数栈语义。
- 执行类型推断。
- 构建 CFG。
- 构建 DFG。
- Java 控制结构恢复。
- Java AST 构建。
- Java 源码生成。

---

## 3. Bytecode Engine 定位

Bytecode Engine 将 Code Attribute 中的原始指令字节序列转换为结构化指令列表。

```mermaid
flowchart TD
    A[Class File Model] --> B[Code Attribute]
    B --> C[Raw Code Bytes]
    C --> D[Bytecode Decoder]
    D --> E[Instruction Model]
    E --> F[Instruction Validation]
    F --> G[Instruction Sequence]
    G --> H[JVM Semantic Engine]
```

### 3.1 输入

- Code Bytes。
- Code Length。
- Class File Version。
- Constant Pool。
- Decoding Configuration。
- Resource Constraints。
- Cancellation Context。

### 3.2 输出

- Instruction Sequence。
- Instruction Index。
- Bytecode Offset。
- Instruction Length。
- Opcode。
- Typed Operand。
- Decoding Diagnostics。
- Instruction Boundary Map。

---

## 4. Bytecode 处理架构

### 4.1 内部模块

| 模块 | 职责 |
|---|---|
| Opcode Registry | Opcode 定义与属性查询 |
| Instruction Decoder | 指令解码 |
| Operand Decoder | 操作数解析 |
| Instruction Model | 指令结构建模 |
| Instruction Layout | 指令长度及位置管理 |
| Switch Decoder | Switch 特殊结构处理 |
| Wide Decoder | Wide 指令处理 |
| Constant Pool Resolver | 指令中的常量池引用解析 |
| Instruction Validator | 指令合法性验证 |
| Boundary Map | 指令边界映射 |
| Diagnostics | 解码诊断 |

### 4.2 架构图

```mermaid
flowchart TD
    A[Raw Code Bytes] --> B[Decoder]
    B --> C[Opcode Registry]
    B --> D[Operand Decoder]
    B --> E[Instruction Layout]
    B --> F[Switch Decoder]
    B --> G[Wide Decoder]
    D --> H[Constant Pool Resolver]
    B --> I[Instruction Model]
    I --> J[Boundary Map]
    I --> K[Instruction Validator]
    K --> L[Decoded Bytecode]
    K --> M[Diagnostics]
```

---

## 5. Opcode 体系

### 5.1 Opcode 定义

JVM Opcode 是指令编码的基础标识。

Classveil 必须建立完整 Opcode Catalog，并对每条指令定义：

| 字段 | 说明 |
|---|---|
| Opcode | 操作码数值 |
| Mnemonic | 指令名称 |
| Instruction Category | 指令类别 |
| Operand Format | 操作数格式 |
| Length Strategy | 指令长度计算策略 |
| Version Constraint | 版本适用条件 |
| Decode Support | 解码支持状态 |
| Validation Rules | 验证规则 |

### 5.2 Opcode 范围

JVM Opcode 编码范围为 0x00 至 0xFF。

但不是所有编码值都对应合法 JVM 指令。

Opcode Registry 必须区分：

- Defined Opcode。
- Reserved Opcode。
- Invalid Opcode。
- Version-Constrained Opcode。

### 5.3 Opcode Model

逻辑模型：

```rust
pub struct OpcodeDefinition {
    pub code: u8,
    pub mnemonic: &'static str,
    pub category: InstructionCategory,
    pub operand_format: OperandFormat,
}
```

以上为逻辑示意。实际版本约束、解码策略和验证规则通过配套定义关联。

### 5.4 指令分类

| 类别 | 说明 |
|---|---|
| Constant | 常量加载 |
| Load | 局部变量读取 |
| Store | 局部变量写入 |
| Array | 数组操作 |
| Stack | 操作数栈操作 |
| Arithmetic | 数值计算 |
| Conversion | 数值类型转换 |
| Comparison | 比较运算 |
| Branch | 分支指令 |
| Switch | 多分支指令 |
| Return | 方法返回 |
| Field | 字段访问 |
| Invocation | 方法调用 |
| Allocation | 对象及数组分配 |
| Type | 类型检查与转换 |
| Exception | 异常处理相关 |
| Monitor | 监视器操作 |
| Extended | 扩展编码指令 |

---

## 6. Instruction Model

### 6.1 设计原则

Instruction Model 应同时表达：

- 原始编码信息。
- 结构化指令类型。
- 操作数。
- 指令位置。
- 指令长度。
- 解码状态。
- 常量池关联。

不得仅使用字符串存储指令内容。

### 6.2 指令逻辑结构

```text
Instruction
├── Instruction ID
├── Opcode
├── Mnemonic
├── Offset
├── Length
├── Operand
├── Encoding
└── Decode Status
```

### 6.3 Instruction Sequence

```text
Instruction Sequence
├── Method Identity
├── Code Length
├── Instructions
│   ├── Instruction 0
│   ├── Instruction 1
│   ├── Instruction 2
│   └── ...
├── Offset Index
├── Boundary Map
└── Diagnostics
```

### 6.4 Instruction Identity

Instruction ID 在一次方法解码结果中必须唯一。

建议以 Method Identity + Bytecode Offset 建立稳定逻辑标识。

不应使用数组索引作为唯一的永久身份，因为后续转换或分析可能产生不同序列。

---

## 7. Operand 模型

### 7.1 Operand 分类

| 类型 | 说明 |
|---|---|
| No Operand | 无操作数 |
| Immediate | 立即数 |
| Local Variable Index | 局部变量索引 |
| Constant Pool Index | 常量池索引 |
| Branch Offset | 分支偏移 |
| Multi Operand | 多操作数 |
| Switch Table | Switch 分支表 |
| Extended Operand | 扩展编码操作数 |

### 7.2 Operand 结构

```mermaid
flowchart TD
    A[Operand] --> B[Immediate]
    A --> C[Local Variable]
    A --> D[Constant Pool Reference]
    A --> E[Branch Target]
    A --> F[Switch Operand]
    A --> G[Composite Operand]
```

### 7.3 类型化操作数

Operand 必须保留类型。

例如：

```text
bipush
└── Immediate Integer

iload
└── Local Variable Index

ldc
└── Constant Pool Reference

goto
└── Branch Offset

tableswitch
└── Switch Table

invokeinterface
├── Constant Pool Reference
└── Invocation Metadata
```

### 7.4 常量池关联

对引用常量池的指令：

- 保留原始 Index。
- 保留引用类型。
- 支持安全解析关联内容。
- 不将常量池内容提前转换成 Java 源码表达式。
- 引用解析错误必须产生 Diagnostic。

---

## 8. 指令解码机制

### 8.1 解码流程

```mermaid
flowchart TD
    A[Start Offset] --> B[Read Opcode]
    B --> C{Opcode Valid?}
    C -->|No| D[Decode Error]
    C -->|Yes| E[Lookup Definition]
    E --> F[Determine Operand Format]
    F --> G[Decode Operand]
    G --> H[Calculate Instruction Length]
    H --> I[Build Instruction]
    I --> J[Validate]
    J --> K[Advance Cursor]
    K --> L{End of Code?}
    L -->|No| A
    L -->|Yes| M[Decoded Sequence]
```

### 8.2 解码器职责

Decoder 必须：

1. 读取 Opcode。
2. 识别 Opcode Definition。
3. 确定操作数结构。
4. 解析操作数。
5. 计算指令长度。
6. 记录 Offset。
7. 构建 Instruction。
8. 验证解码结果。
9. 生成指令边界。
10. 检查 Code Length 范围。

### 8.3 Decoder 状态

```text
Decoder State
├── Current Offset
├── Code Length
├── Constant Pool
├── Class File Version
├── Decode Policy
├── Cancellation State
└── Resource Budget
```

---

## 9. 指令长度与 Offset

### 9.1 Offset 定义

Offset 表示指令在当前 Method Code 字节序列中的起始位置。

Offset 从 0 开始，按原始字节序计算。

### 9.2 长度分类

| 类型 | 长度策略 |
|---|---|
| Fixed 1-byte | Opcode |
| Fixed 2-byte | Opcode + Operand |
| Fixed 3-byte | Opcode + 2-byte Operand |
| Fixed 4-byte | Opcode + Multi Operand |
| Fixed 5-byte | Opcode + Extended Operand |
| Variable | 根据结构计算 |

### 9.3 Offset 计算

逻辑关系：

```text
Next Instruction Offset
    = Current Instruction Offset
    + Current Instruction Length
```

Offset 必须基于原始字节位置，不能基于指令序号计算。

### 9.4 Offset Map

Decoder 必须构建 Offset Index：

```text
Offset Index
├── 0  → Instruction 0
├── 1  → Instruction 1
├── 4  → Instruction 2
├── 7  → Instruction 3
└── ...
```

Offset Map 用于：

- 分支目标解析。
- Exception Table 关联。
- CFG 构建。
- Debug 信息映射。
- 反编译错误定位。

---

## 10. Branch Instruction

### 10.1 分支类型

| 类型 | 说明 |
|---|---|
| Conditional Branch | 条件分支 |
| Unconditional Branch | 无条件跳转 |
| Null Branch | Null 条件分支 |
| Comparison Branch | 比较结果分支 |
| Wide Branch | 宽偏移分支 |

### 10.2 Branch Operand

Branch Offset 是相对于当前 Branch Instruction 起始位置计算的有符号偏移。

逻辑计算：

```text
Branch Target
    = Instruction Offset
    + Signed Branch Offset
```

### 10.3 Branch Target 验证

必须验证：

- 目标位置在 Code 范围内。
- 目标位置为合法 Instruction Boundary。
- 目标位置不是操作数中间字节。
- Offset 计算不存在溢出。
- 目标位置可建立索引关联。

Branch Target 的控制流合法性分析由 CFG Engine 进一步完成。

---

## 11. Switch Instruction

### 11.1 Switch 类型

JVM 包含：

- `tableswitch`
- `lookupswitch`

两种指令均为变长指令。

### 11.2 Tableswitch

结构：

```text
tableswitch
├── Padding
├── Default Offset
├── Low
├── High
└── Jump Offsets
```

Tableswitch 使用连续整数键映射分支目标。

### 11.3 Lookupswitch

结构：

```text
lookupswitch
├── Padding
├── Default Offset
├── Pair Count
└── Match Pairs
    ├── Match Key
    └── Offset
```

Lookupswitch 使用匹配键与目标偏移映射。

### 11.4 Padding

Switch 指令需要根据 Opcode 所在位置计算对齐 Padding。

Padding 必须：

- 依据 Code 内 Offset 计算。
- 不依据文件绝对偏移计算。
- 正确跳过。
- 保留原始位置关系。

### 11.5 Switch 解码验证

必须检查：

- Padding 范围。
- Default Offset。
- Low / High 合法关系。
- Pair Count 合法性。
- Jump Table 长度。
- Match Key 顺序约束。
- Branch Target 合法性。
- 指令整体长度。

### 11.6 Switch 处理流程

```mermaid
flowchart TD
    A[Switch Opcode] --> B[Calculate Padding]
    B --> C[Decode Default Offset]
    C --> D{Switch Type}
    D -->|tableswitch| E[Decode Low / High]
    E --> F[Decode Jump Table]
    D -->|lookupswitch| G[Decode Pair Count]
    G --> H[Decode Match Pairs]
    F --> I[Build Switch Operand]
    H --> I
    I --> J[Validate Targets]
    J --> K[Build Instruction]
```

---

## 12. Wide Instruction

### 12.1 定义

Wide 是一种扩展指令编码前缀，用于扩展特定局部变量操作与 IINC 操作的操作数宽度。

### 12.2 处理方式

Decoder 应将 Wide 作为扩展编码处理，而不是独立的普通指令语义。

### 12.3 模型表达

```text
Wide Instruction
├── Prefix
├── Effective Opcode
├── Extended Local Index
├── Extended Increment (if applicable)
└── Encoding Length
```

### 12.4 验证

- Wide 后的 Opcode 必须属于允许范围。
- 扩展操作数长度必须正确。
- Local Index 必须完整解析。
- IINC 扩展值必须保留正确的有符号表示。
- 不允许非法 Opcode 与 Wide 组合。
- Instruction Offset 必须正确。

---

## 13. Constant Pool Operand Resolution

### 13.1 设计原则

Bytecode Decoder 需要解析部分常量池引用，以识别指令结构。

例如：

- LDC。
- Field Access。
- Method Invocation。
- Type Reference。
- InvokeDynamic。

### 13.2 引用解析层次

```mermaid
flowchart TD
    A[Instruction Operand] --> B[Constant Pool Index]
    B --> C[Constant Pool Entry]
    C --> D[Reference Validation]
    D --> E[Resolved Constant Model]
    E --> F[Instruction Annotation]
```

### 13.3 解析约束

- Decoder 仅解析指令结构需要的信息。
- 不执行常量表达式。
- 不执行动态调用。
- 不解析 Java 运行时对象。
- 不将常量转换为完整 Java AST。
- 不将解析失败静默转换成默认值。

---

## 14. Instruction Boundary Map

### 14.1 设计目的

Instruction Boundary Map 用于标记 Code Bytes 中所有合法指令起始位置。

它是后续 CFG、Exception Handler、StackMapTable 关联以及控制流验证的基础。

### 14.2 逻辑结构

```text
Boundary Map
├── Code Offset 0 → Valid
├── Code Offset 1 → Valid
├── Code Offset 2 → Operand
├── Code Offset 3 → Operand
├── Code Offset 4 → Valid
└── ...
```

### 14.3 Boundary 状态

```text
InstructionStart
OperandByte
Invalid
Unknown
```

### 14.4 验证要求

- 每条成功解码指令必须登记起始位置。
- 指令内部字节必须登记为非起始位置。
- 不允许指令重叠。
- 不允许超出 Code Length。
- Branch Target 必须指向合法边界。
- 指令覆盖范围必须连续，除非解码明确失败并标记异常区间。

---

## 15. Instruction Validation

### 15.1 验证体系

| 验证 | 内容 |
|---|---|
| Opcode Validation | Opcode 是否合法 |
| Operand Validation | 操作数结构是否正确 |
| Length Validation | 指令长度是否符合编码 |
| Offset Validation | Offset 是否合法 |
| Boundary Validation | 指令边界是否正确 |
| CP Validation | 常量池引用是否合法 |
| Version Validation | Opcode 与版本是否兼容 |
| Branch Validation | 分支目标合法性 |

### 15.2 验证状态

```text
Valid
ValidWithWarnings
Invalid
Incomplete
Unsupported
```

### 15.3 解码与验证分离

解码成功不等于指令语义合法。

例如：

- 指令可解码，但引用了非法常量池类型。
- 指令可解码，但 Branch Target 非法。
- 指令可解码，但版本不匹配。
- 指令可解码，但组合关系违反规范。

必须分别记录 Decode Status 和 Validation Status。

---

## 16. 异常解码与恢复

### 16.1 异常类型

- Unknown Opcode。
- Reserved Opcode。
- Truncated Operand。
- Invalid Operand。
- Invalid Constant Pool Reference。
- Invalid Branch Target。
- Invalid Switch Structure。
- Invalid Wide Encoding。
- Unsupported Instruction Feature。
- Code Length Overflow。
- Instruction Boundary Error。

### 16.2 恢复策略

| 异常 | 处理 |
|---|---|
| Opcode 不合法 | 标记当前 Offset，停止可信解码 |
| Operand 截断 | 标记当前指令，终止后续可靠解码 |
| Switch 结构异常 | 隔离当前指令，必要时终止 |
| Wide 组合异常 | 标记当前指令 |
| CP 引用异常 | 保留指令结构并标记 Validation Error |
| Branch Target 错误 | 保留指令并标记目标异常 |
| 版本不支持 | 允许结构解码，标记 Feature Unsupported |

### 16.3 不允许的恢复行为

- 随意跳过一个字节继续猜测指令。
- 自动修正非法 Opcode。
- 将未知 Opcode 转换为 NOP。
- 将操作数截断后补零。
- 静默忽略非法 Branch Target。

---

## 17. Decoded Bytecode Model

### 17.1 输出模型

```text
DecodedMethod
├── Method Identity
├── Code Length
├── Instruction Sequence
├── Offset Index
├── Boundary Map
├── Validation Report
├── Diagnostics
└── Decode Status
```

### 17.2 Decode Status

```text
Complete
CompleteWithWarnings
Partial
Unsupported
Failed
```

### 17.3 输出约束

- 原始 Offset 不得丢失。
- Instruction Sequence 顺序必须保持原始字节序。
- Operand 类型明确。
- 指令长度正确。
- Diagnostic 与 Offset 关联。
- 不包含 Java 源码语义推断结果。
- 不包含 JVM 执行结果。

---

## 18. Rust 工程模块建议

```text
classveil-bytecode/
├── src/
│   ├── lib.rs
│   ├── opcode/
│   │   ├── mod.rs
│   │   ├── catalog.rs
│   │   ├── definition.rs
│   │   └── category.rs
│   ├── model/
│   │   ├── mod.rs
│   │   ├── instruction.rs
│   │   ├── operand.rs
│   │   ├── sequence.rs
│   │   ├── offset.rs
│   │   └── boundary_map.rs
│   ├── decoder/
│   │   ├── mod.rs
│   │   ├── decoder.rs
│   │   ├── operand_decoder.rs
│   │   ├── switch_decoder.rs
│   │   └── wide_decoder.rs
│   ├── resolver/
│   │   ├── mod.rs
│   │   └── constant_pool.rs
│   ├── validation/
│   │   ├── mod.rs
│   │   ├── opcode.rs
│   │   ├── operand.rs
│   │   ├── branch.rs
│   │   └── boundary.rs
│   ├── diagnostics/
│   │   └── mod.rs
│   └── tests/
```

---

## 19. 测试体系

### 19.1 Opcode Tests

覆盖：

- Opcode 全量定义。
- Mnemonic 映射。
- Opcode 分类。
- Reserved Opcode。
- 版本约束。

### 19.2 Decoder Tests

覆盖：

- 固定长度指令。
- 立即数。
- Local Variable。
- Constant Pool Index。
- Branch Offset。
- Switch。
- Wide。
- 多操作数指令。

### 19.3 Boundary Tests

覆盖：

- Code 起始位置。
- Code 末尾。
- 指令连续性。
- Operand Boundary。
- Branch Target。
- 非法目标位置。

### 19.4 Recovery Tests

覆盖：

- 未知 Opcode。
- 截断字节。
- 非法操作数。
- 非法 Switch。
- 非法 Wide。
- 常量池引用错误。
- 不完整 Code Bytes。

### 19.5 Regression Tests

每个已修复解码问题必须形成 Regression Fixture，避免后续重构引入重复错误。

---

## 20. 架构决策记录

| ADR | 决策 | 状态 |
|---|---|---|
| BC-ADR-001 | 全量 Opcode Catalog | Accepted |
| BC-ADR-002 | 类型化 Instruction Model | Accepted |
| BC-ADR-003 | 类型化 Operand Model | Accepted |
| BC-ADR-004 | Decoder 与 JVM Semantic Engine 分离 | Accepted |
| BC-ADR-005 | Offset 基于原始 Code Bytes | Accepted |
| BC-ADR-006 | Switch 独立解码机制 | Accepted |
| BC-ADR-007 | Wide 扩展编码机制 | Accepted |
| BC-ADR-008 | Instruction Boundary Map | Accepted |
| BC-ADR-009 | Decode 与 Validation 分离 | Accepted |
| BC-ADR-010 | 不进行猜测式解码恢复 | Accepted |
| BC-ADR-011 | 保留 Constant Pool Index | Accepted |
| BC-ADR-012 | 结构化诊断及部分解码结果 | Accepted |

---

## 21. 验收标准

- [x] Opcode 体系明确。
- [x] 指令分类明确。
- [x] Instruction Model 明确。
- [x] Operand Model 明确。
- [x] Decoder 架构明确。
- [x] 指令长度计算明确。
- [x] Offset 计算明确。
- [x] Branch 结构明确。
- [x] Switch 结构明确。
- [x] Wide 结构明确。
- [x] Constant Pool 引用明确。
- [x] Instruction Boundary Map 明确。
- [x] 指令验证体系明确。
- [x] 解码异常处理明确。
- [x] Recovery 边界明确。
- [x] Rust 模块组织明确。
- [x] 测试体系明确。

---

## 22. 后续规范

下一规范：

**JRX-CORE-004《JVM 语义模型架构规范》**

重点设计：

1. JVM 语义模型定位。
2. Frame 与执行状态抽象。
3. Operand Stack 模型。
4. Local Variable Slot 模型。
5. JVM 类型与计算类型。
6. 指令语义分类。
7. Stack Effect。
8. Control Transfer Semantics。
9. Exception Semantics。
10. Field 与 Method 操作语义。
11. Object 与 Array 操作语义。
12. Bytecode Model 到 Semantic Model 的转换契约。
13. 语义分析与 JVM 执行的边界。

