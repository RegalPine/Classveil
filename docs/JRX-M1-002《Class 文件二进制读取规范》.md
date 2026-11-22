# JRX-M1-002《Class 文件二进制读取规范》

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M1-002 |
| 文档名称 | Class 文件二进制读取规范 |
| 所属阶段 | M1 — Java Class Foundation |
| 所属模块 | Core Engine / Class File Processing |
| 核心技术 | Rust |
| 前置规范 | JRX-M1-001 |
| 关联规范 | JRX-TECH-004、JRX-TECH-005、JRX-TECH-009 |
| 后续规范 | JRX-M1-003 ～ JRX-M1-009 |
| 状态 | 设计规范 |

---

# 1. 目标与范围

## 1.1 建设目标

建立统一的 Java Class 文件二进制读取能力，为所有上层 Parser 提供安全、确定性、可定位的字节读取接口。

Binary Reader 必须解决：

1. 如何读取 Class 文件字节。
2. 如何维护当前读取位置。
3. 如何读取 Big-Endian 整数。
4. 如何读取定长和变长数据。
5. 如何限制读取范围。
6. 如何防止越界访问。
7. 如何防止长度字段导致整数溢出。
8. 如何限制内存分配。
9. 如何支持子区域解析。
10. 如何定位读取错误。
11. 如何支持后续并行及增量分析需求。

## 1.2 职责边界

Binary Reader 负责：

- 字节读取。
- 读取位置管理。
- 字节序转换。
- 边界检查。
- 长度检查。
- 子区域管理。
- 原始字节范围记录。
- 读取错误生成。

Binary Reader 不负责：

- Constant Pool 语义。
- Class 结构解析。
- Attribute 类型判断。
- JVM 指令语义。
- Java 类型推断。
- Java 源码生成。

## 1.3 设计原则

| 原则 | 说明 |
|---|---|
| Bounded Reading | 所有读取操作必须受输入边界限制 |
| Big-Endian | 严格采用 Class 文件大端字节序 |
| Checked Arithmetic | 所有长度和偏移计算必须检查溢出 |
| No Unbounded Allocation | 不允许根据不可信长度直接无限分配 |
| Explicit Position | 读取位置必须明确 |
| Structured Errors | 读取错误必须结构化 |
| Deterministic | 相同输入和操作序列产生相同结果 |
| Minimal Copy | 尽量减少不必要的数据复制 |
| Safe Rust | 优先使用安全 Rust 实现 |

---

# 2. 输入数据模型

## 2.1 输入形式

Binary Reader 应支持以下输入：

| 输入形式 | 说明 |
|---|---|
| Byte Slice | 已经位于内存中的 Class 文件 |
| Shared Buffer | 多个解析阶段共享的字节缓冲区 |
| Bounded Input | 具有明确长度边界的输入对象 |
| File-backed Input | 由上层 Infrastructure 提供的文件数据 |

M1 的首个实现版本优先使用内存字节切片。

文件读取和缓冲区管理由 Infrastructure 或 Application 负责，不能将文件系统访问逻辑直接放入 Binary Reader。

## 2.2 基础类型

建议使用：

```rust
pub type ByteOffset = u64;
pub type ByteLength = u64;
```

原因：

- 文件长度和偏移量具有明确语义。
- 避免将文件位置与普通整数混用。
- 便于后续统一错误定位。

对于实际切片索引，必须在经过边界检查后再安全转换为 `usize`。

## 2.3 Reader 结构

建议定义：

```rust
pub struct BinaryReader<'a> {
    data: &'a [u8],
    position: usize,
    base_offset: u64,
}
```

字段含义：

| 字段 | 说明 |
|---|---|
| data | 当前 Reader 可访问的字节区域 |
| position | 当前区域内的读取位置 |
| base_offset | 当前区域相对于原始 Class 文件的起始偏移 |

`base_offset` 用于支持子区域解析时保留全局偏移量。

例如：

```text
Original Class File
       |
       +-- Attribute starts at offset 120
                |
                +-- Sub Reader
                     base_offset = 120
```

## 2.4 Reader 状态

Reader 至少需要提供：

- 当前局部位置。
- 当前全局偏移。
- 当前区域总长度。
- 剩余可读取长度。
- 是否到达区域末尾。

不应通过公开可变字段让外部 Parser 随意修改 Reader 内部状态。

---

# 3. 字节序规范

## 3.1 Class 文件字节序

Java Class 文件统一采用 Big-Endian。

例如：

```text
u2 = 0x1234

Byte 0 = 0x12
Byte 1 = 0x34
```

对于 u4：

```text
u4 = 0x12345678

Byte 0 = 0x12
Byte 1 = 0x34
Byte 2 = 0x56
Byte 3 = 0x78
```

## 3.2 读取接口

必须提供：

| 类型 | 长度 | 说明 |
|---|---:|---|
| u1 | 1 byte | 无符号 8 位 |
| u2 | 2 bytes | 无符号 16 位 |
| u4 | 4 bytes | 无符号 32 位 |
| u8 | 8 bytes | 无符号 64 位 |

建议接口：

```rust
pub fn read_u1(&mut self) -> Result<u8, ReadError>;

pub fn read_u2(&mut self) -> Result<u16, ReadError>;

pub fn read_u4(&mut self) -> Result<u32, ReadError>;

pub fn read_u8(&mut self) -> Result<u64, ReadError>;
```

## 3.3 实现要求

使用标准库的 Big-Endian 转换能力。

示意：

```rust
let value = u16::from_be_bytes([bytes[0], bytes[1]]);
```

禁止依赖当前 CPU 的本机字节序。

禁止使用不安全的指针转换来读取普通整数。

## 3.4 有符号整数

Class 文件定义了部分有符号数据或以位模式表达的数值。

建议在基础读取层提供无符号原始读取，再由上层按 JVM 规范解释。

例如：

```rust
let raw = reader.read_u4()?;
let signed = raw as i32;
```

该转换必须明确符合目标字段的位模式语义，不能将所有字段统一解释为有符号整数。

---

# 4. 边界检查

## 4.1 基本原则

任何读取操作执行前，必须确认当前区域具有足够的剩余字节。

定义：

\[
remaining = length - position
\]

只有当：

\[
requested \le remaining
\]

读取才允许执行。

## 4.2 剩余长度

建议接口：

```rust
pub fn remaining(&self) -> usize {
    self.data.len() - self.position
}
```

前提是 Reader 内部始终保证：

\[
position \le data.len()
\]

该不变量必须由构造函数和所有状态变更方法共同维护。

## 4.3 读取前检查

建议内部方法：

```rust
fn ensure_available(&self, count: usize) -> Result<(), ReadError> {
    if count > self.remaining() {
        return Err(ReadError::UnexpectedEof {
            offset: self.absolute_position(),
            requested: count as u64,
            remaining: self.remaining() as u64,
        });
    }

    Ok(())
}
```

所有读取方法必须经过统一检查逻辑。

## 4.4 禁止的实现

禁止：

```rust
let bytes = &self.data[self.position..self.position + count];
```

直接使用未检查的加法和切片操作。

原因：

- `position + count` 可能溢出。
- 切片边界可能越界。
- 非可信输入可能触发 Panic。

应采用经过检查的边界计算。

---

# 5. 读取位置管理

## 5.1 读取位置

Reader 的 position 表示当前区域内下一个待读取字节的位置。

每次成功读取后：

\[
position_{new}=position_{old}+length
\]

读取失败时：

**position 不得发生部分推进。**

这是 Binary Reader 必须保证的重要不变量。

## 5.2 位置查询

建议提供：

```rust
pub fn position(&self) -> usize;

pub fn absolute_position(&self) -> u64;

pub fn total_length(&self) -> usize;

pub fn remaining(&self) -> usize;

pub fn is_empty(&self) -> bool;
```

## 5.3 跳过数据

提供：

```rust
pub fn skip(&mut self, count: usize) -> Result<(), ReadError>;
```

跳过操作必须执行边界检查。

不得因为调用方提供了一个长度字段就直接跳过未经验证的数据。

## 5.4 位置回退

是否允许回退应谨慎处理。

M1 默认不需要提供任意位置回退能力。

如某个 Parser 确实需要回退，应使用明确的 Checkpoint 机制，避免任意修改 Reader 状态。

---

# 6. 原始字节读取

## 6.1 定长字节读取

建议：

```rust
pub fn read_bytes(
    &mut self,
    length: usize,
) -> Result<&'a [u8], ReadError>;
```

该方法应：

1. 验证长度。
2. 获取对应切片。
3. 推进读取位置。
4. 返回原始字节引用。

优先返回借用切片，避免无意义复制。

## 6.2 复制读取

如果调用方需要独立拥有数据，可以提供：

```rust
pub fn read_bytes_owned(
    &mut self,
    length: usize,
    budget: &mut ParseBudget,
) -> Result<Vec<u8>, ReadError>;
```

复制之前必须：

- 检查输入剩余长度。
- 检查资源预算。
- 检查长度转换。
- 确保分配行为受到限制。

不允许普通读取接口默认复制所有内容。

## 6.3 零拷贝策略

M1 采用务实的零拷贝策略：

- 基础字节读取返回借用切片。
- 需要独立生命周期时再复制。
- 对大型 Attribute 可以保留原始范围。
- 对短小结构字段优先解析为值类型。

不以零拷贝为目标引入复杂生命周期和自引用结构。

---

# 7. 子区域解析

## 7.1 设计目的

Class 文件中存在大量带有长度字段的结构。

例如：

- Attribute。
- Code Attribute。
- BootstrapMethods。
- StackMapTable。
- 其他嵌套结构。

解析这些结构时必须限制读取范围。

## 7.2 子 Reader

建议提供：

```rust
pub fn sub_reader(
    &mut self,
    length: usize,
) -> Result<BinaryReader<'a>, ReadError>;
```

执行过程：

1. 验证父 Reader 剩余长度。
2. 计算子区域边界。
3. 创建子 Reader。
4. 设置子 Reader 的全局起始偏移。
5. 推进父 Reader 到子区域结束位置。

示意：

```mermaid
flowchart TD
    A[Parent Reader] --> B[Read Attribute Length]
    B --> C[Validate Length]
    C --> D[Create Bounded Sub Reader]
    D --> E[Parse Attribute]
    E --> F[Check Sub Reader Exhaustion]
    F --> G[Return to Parent Parser]
```

## 7.3 子区域隔离

子 Reader 不得读取其区域之外的字节。

例如：

```text
Parent Region:
|------------------------------|

Attribute Region:
       |----------|

Sub Reader:
       |----------|
```

即使父 Reader 后面还有数据，子 Reader 也不能越界读取。

## 7.4 子区域完整消费

解析 Attribute 时，必须检查子 Reader 是否按格式要求完整消费了声明长度。

如果解析结束后仍有剩余字节：

- 如果该 Attribute 规范允许保留尾部数据，则按对应规则处理。
- 如果格式要求精确消费，则产生结构错误。
- 如果解析器不理解该 Attribute，则保留原始数据，而不是将其错误解释。

禁止无条件忽略剩余字节。

## 7.5 偏移量继承

子 Reader 必须继承正确的全局偏移量。

例如：

```text
Parent absolute offset = 100
Sub Reader local offset = 0
Sub Reader absolute offset = 100
```

当子 Reader 读取 12 字节后：

```text
absolute offset = 112
```

所有诊断统一使用原始 Class 文件偏移量。

---

# 8. Checkpoint 机制

## 8.1 设计目标

某些复杂结构解析可能需要临时保存读取位置。

建议提供轻量级 Checkpoint。

```rust
#[derive(Debug, Clone, Copy)]
pub struct ReaderCheckpoint {
    position: usize,
}
```

建议接口：

```rust
pub fn checkpoint(&self) -> ReaderCheckpoint;

pub fn restore(
    &mut self,
    checkpoint: ReaderCheckpoint,
) -> Result<(), ReadError>;
```

## 8.2 使用限制

- Checkpoint 只能用于同一个 Reader。
- 不得跨 Reader 恢复。
- 恢复位置必须处于当前有效区域。
- 默认不用于掩盖格式错误。
- 不鼓励复杂的多层回退解析。

如果解析流程已经可以通过显式状态机表达，应优先使用状态机而不是频繁回退。

---

# 9. 长度与资源预算

## 9.1 风险来源

Class 文件包含多个由外部输入决定的长度字段。

攻击者可以构造：

- 极大的 Attribute 长度。
- 超大的数据复制请求。
- 异常的嵌套结构。
- 大量小型结构造成对象数量膨胀。
- 需要大量内存的解析路径。

因此 Binary Reader 必须与统一 Parse Budget 配合。

## 9.2 ParseBudget

建议定义：

```rust
pub struct ParseBudget {
    max_total_allocation: u64,
    allocated_bytes: u64,
    max_total_read: u64,
    read_bytes: u64,
}
```

正式实现可根据资源控制需要增加：

- 最大 Attribute 数量。
- 最大 Constant Pool Entry 数量。
- 最大嵌套深度。
- 最大解析节点数。

这些限制应由 Parser 或 ParseLimits 统一管理，不应让 Binary Reader 自行决定 Class 文件业务限制。

## 9.3 预算消耗

每次复制分配前：

\[
allocated\_bytes + requested
\le max\_total\_allocation
\]

每次读取前：

\[
read\_bytes + requested
\le max\_total\_read
\]

加法必须使用 checked arithmetic。

## 9.4 资源预算边界

需要区分：

| 资源 | 管理位置 |
|---|---|
| 当前输入边界 | BinaryReader |
| 总读取预算 | ParseBudget |
| 总分配预算 | ParseBudget |
| Constant Pool 数量 | Constant Pool Parser |
| Attribute 数量 | Attribute Parser |
| 嵌套深度 | 对应 Parser |
| Code 长度 | Code Parser |
| Task 超时 | Application Runtime |

Binary Reader 不应承担所有资源管理职责。

---

# 10. 错误体系

## 10.1 ReadError

建议：

```rust
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("unexpected end of input")]
    UnexpectedEof {
        offset: u64,
        requested: u64,
        remaining: u64,
    },

    #[error("integer overflow")]
    IntegerOverflow {
        offset: u64,
    },

    #[error("resource limit exceeded")]
    ResourceLimitExceeded {
        offset: u64,
        requested: u64,
        limit: u64,
    },

    #[error("invalid reader position")]
    InvalidPosition {
        offset: u64,
    },

    #[error("invalid sub-region length")]
    InvalidRegionLength {
        offset: u64,
        length: u64,
    },
}
```

这是类型设计示例，最终错误编码需要与 JRX-M0-WF-005 对齐。

## 10.2 错误编码

建议映射：

| 错误 | 错误编码示例 |
|---|---|
| Unexpected EOF | CV-ENG-READ-001 |
| Integer Overflow | CV-ENG-READ-002 |
| Resource Limit | CV-ENG-READ-003 |
| Invalid Position | CV-ENG-READ-004 |
| Invalid Region | CV-ENG-READ-005 |

错误编码应进入统一错误登记表。

## 10.3 错误上下文

每个读取错误至少包含：

- 当前全局偏移量。
- 请求长度。
- 剩余长度。
- 当前解析上下文（由上层补充）。

示例：

```text
CV-ENG-READ-001

Unexpected end of input.

Offset: 0x00000128
Requested: 4 bytes
Remaining: 2 bytes
Context: ConstantPool / CONSTANT_Class
```

Binary Reader 只负责提供读取错误本身。

Constant Pool Parser 负责补充具体解析上下文。

---

# 11. Rust API 设计

## 11.1 最小接口

建议初期实现以下接口：

```rust
pub struct BinaryReader<'a> {
    data: &'a [u8],
    position: usize,
    base_offset: u64,
}

impl<'a> BinaryReader<'a> {
    pub fn new(data: &'a [u8]) -> Self;

    pub fn with_base_offset(
        data: &'a [u8],
        base_offset: u64,
    ) -> Self;

    pub fn position(&self) -> usize;

    pub fn absolute_position(&self) -> u64;

    pub fn remaining(&self) -> usize;

    pub fn total_length(&self) -> usize;

    pub fn is_empty(&self) -> bool;

    pub fn read_u1(&mut self) -> Result<u8, ReadError>;

    pub fn read_u2(&mut self) -> Result<u16, ReadError>;

    pub fn read_u4(&mut self) -> Result<u32, ReadError>;

    pub fn read_u8(&mut self) -> Result<u64, ReadError>;

    pub fn read_bytes(
        &mut self,
        length: usize,
    ) -> Result<&'a [u8], ReadError>;

    pub fn skip(
        &mut self,
        length: usize,
    ) -> Result<(), ReadError>;

    pub fn sub_reader(
        &mut self,
        length: usize,
    ) -> Result<BinaryReader<'a>, ReadError>;

    pub fn checkpoint(&self) -> ReaderCheckpoint;

    pub fn restore(
        &mut self,
        checkpoint: ReaderCheckpoint,
    ) -> Result<(), ReadError>;
}
```

上述 API 是建议基线，实际实现时需要根据 Rust 借用规则和 ParseBudget 的接口进一步调整。

## 11.2 内部辅助方法

建议实现：

```rust
fn ensure_available(
    &self,
    length: usize,
) -> Result<(), ReadError>;

fn checked_end(
    &self,
    length: usize,
) -> Result<usize, ReadError>;
```

所有读取接口复用相同的边界检查逻辑。

## 11.3 不建议的接口

不建议：

```rust
pub fn read_any<T>(&mut self) -> T;
```

不建议通过泛型和不安全内存转换读取任意结构。

原因：

- Class 文件结构不是 Rust 原生内存布局。
- 存在 Big-Endian 转换。
- 存在不同长度的字段。
- 存在变长数据。
- 存在版本相关结构。

应该根据 Class 文件格式逐字段读取。

---

# 12. 与 Parser 的协作方式

## 12.1 Header Parser

读取：

```text
magic
minor_version
major_version
```

## 12.2 Constant Pool Parser

读取：

- Tag。
- 数值。
- UTF-8 数据。
- 索引引用。
- 双槽 Entry。

## 12.3 Attribute Parser

读取：

```text
attribute_name_index
attribute_length
info
```

使用子 Reader 限制 Attribute 数据边界。

## 12.4 Code Parser

读取：

```text
max_stack
max_locals
code_length
code
exception_table_length
exception_table
attributes_count
attributes
```

Code 的读取和 Attribute 的读取必须分别使用各自的长度边界。

## 12.5 Bytecode Reader

使用 Code 字节切片构建独立的字节码读取上下文。

字节码指令解析不得直接操作 Class 文件顶层 Reader。

---

# 13. 测试规范

## 13.1 单元测试

| 测试项 | 输入 | 预期 |
|---|---|---|
| read_u1 | 1 字节 | 正确读取 |
| read_u2 | 2 字节 | Big-Endian |
| read_u4 | 4 字节 | Big-Endian |
| read_u8 | 8 字节 | Big-Endian |
| read_bytes | 合法长度 | 正确切片 |
| skip | 合法长度 | 正确推进 |
| sub_reader | 合法长度 | 子区域隔离 |
| checkpoint | 合法位置 | 正确恢复 |
| empty input | 空数据 | 安全错误 |
| truncated input | 不完整数据 | UnexpectedEof |

## 13.2 边界测试

必须测试：

- 0 字节读取。
- 剩余长度恰好相等。
- 请求长度超过剩余长度。
- Reader 已到末尾。
- 子 Reader 恰好消费完毕。
- 子 Reader 长度超过父 Reader 剩余长度。
- 多层子 Reader。
- 全局偏移量继承。
- 位置恢复。
- 超大长度转换。
- 整数溢出保护。

## 13.3 不变量测试

所有读取失败时必须满足：

```text
position_after == position_before
```

所有成功读取必须满足：

```text
position_after
    ==
position_before + consumed_length
```

任何情况下：

```text
position <= total_length
```

## 13.4 Fuzz Testing

Binary Reader 应使用随机输入执行 Fuzz Testing。

重点检查：

- 不发生 Panic。
- 不发生越界。
- 不发生整数溢出。
- 不发生无界分配。
- 错误发生时位置状态一致。
- 子 Reader 不突破自身边界。

---

# 14. 性能要求

M1 阶段以正确性为优先。

性能要求：

1. 基础整数读取不产生堆分配。
2. `read_bytes` 默认不复制数据。
3. 子 Reader 创建不复制底层数据。
4. 边界检查具有可预测的执行成本。
5. 不使用不必要的动态分派。
6. 不为每次读取创建复杂错误上下文对象。
7. 资源预算检查保持轻量。

后续通过真实 Class 样本建立性能基线，不提前设定未经测试的绝对吞吐量指标。

---

# 15. 验收标准

## 15.1 功能验收

- [ ] 支持 u1/u2/u4/u8。
- [ ] 正确使用 Big-Endian。
- [ ] 支持原始字节切片读取。
- [ ] 支持跳过数据。
- [ ] 支持子 Reader。
- [ ] 支持读取位置查询。
- [ ] 支持全局偏移量。
- [ ] 支持 Checkpoint。
- [ ] 支持统一错误体系。

## 15.2 安全验收

- [ ] 所有读取操作执行边界检查。
- [ ] 所有长度运算检查溢出。
- [ ] 失败读取不推进位置。
- [ ] 子 Reader 不越界。
- [ ] 数据复制受资源预算限制。
- [ ] 不使用不必要的 unsafe。
- [ ] Fuzz 测试无 Panic。

## 15.3 集成验收

- [ ] Header Parser 可以使用 Binary Reader。
- [ ] Constant Pool Parser 可以使用 Binary Reader。
- [ ] Attribute Parser 可以创建子 Reader。
- [ ] Code Parser 可以使用独立区域。
- [ ] 诊断可以定位到原始 Class 文件偏移量。

---

# 16. 交付物

本规范对应的实施交付物：

1. BinaryReader。
2. ReaderCheckpoint。
3. ReadError。
4. ByteOffset 和 ByteLength。
5. ParseBudget 集成接口。
6. 子区域读取能力。
7. Binary Reader 单元测试。
8. Binary Reader Fuzz 测试。
9. Parser 集成测试。
10. 性能基线测试。

上述为待实现交付物，不代表代码已经创建或验收。

---

# 17. 架构决策总结

| 决策编号 | 决策内容 |
|---|---|
| M1-ADR-013 | Binary Reader 采用受边界限制的读取模型 |
| M1-ADR-014 | Class 文件统一采用 Big-Endian 读取 |
| M1-ADR-015 | 所有位置与长度计算执行安全检查 |
| M1-ADR-016 | 读取失败不得部分推进位置 |
| M1-ADR-017 | 变长结构通过子 Reader 隔离 |
| M1-ADR-018 | 子 Reader 继承全局偏移量 |
| M1-ADR-019 | 默认使用借用切片，避免不必要复制 |
| M1-ADR-020 | 数据复制必须受 Parse Budget 控制 |
| M1-ADR-021 | 读取错误使用结构化类型 |
| M1-ADR-022 | Binary Reader 不承担 Class 语义解析 |

---

# 18. 下一篇规范

**JRX-M1-003《Class 文件头与版本解析规范》**

下一篇重点定义：

- Class 文件 Magic Number。
- Minor Version 与 Major Version。
- JVM Class 文件版本映射。
- Java 版本兼容关系。
- Preview Feature 版本处理。
- 不支持版本的诊断策略。
- Class 文件头解析 API。
- 版本能力模型。
- 版本解析测试样本。

M1-002 完成后，Binary Reader 成为后续所有 Class 文件解析模块的基础读取组件。