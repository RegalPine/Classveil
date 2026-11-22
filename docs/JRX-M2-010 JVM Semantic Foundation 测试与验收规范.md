# JRX-M2-010 JVM Semantic Foundation 测试与验收规范

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-M2-010 |
| 文档名称 | JVM Semantic Foundation 测试与验收规范 |
| 所属阶段 | M2 — JVM Semantic Foundation |
| 所属模块 | Core Engine / JVM Semantic / Testing |
| 前置规范 | JRX-M1-009、JRX-M2-001 至 JRX-M2-009 |
| 后续阶段 | M3 — IR & Analysis |
| 技术语言 | Rust |
| 状态 | 设计规范 |

---

# 1. 建设目标

## 1.1 建设背景

M2 已经建立 JVM 静态语义基础能力，包括：

1. JVM Semantic Foundation 总体架构。
2. JVM Instruction Semantic Model。
3. Operand Stack Model。
4. Local Variable Frame Model。
5. JVM Verification Type System。
6. Instruction Stack Effect。
7. JVM Frame State 与 Method Context。
8. StackMapTable 语义解析与验证。
9. JVM Semantic Validation。

本规范建立覆盖上述能力的统一测试和验收体系，确保 M2 输出具有一致性、正确性、确定性和可供 M3 使用的稳定接口。

## 1.2 建设目标

- 建立 M2 测试分层。
- 建立 Instruction Semantic 测试矩阵。
- 建立 Operand Stack 测试矩阵。
- 建立 Local Variable 测试矩阵。
- 建立 Verification Type 测试矩阵。
- 建立 Stack Effect 测试矩阵。
- 建立 Frame State 测试矩阵。
- 建立 StackMapTable 测试矩阵。
- 建立 Semantic Validation 测试矩阵。
- 建立 JVM Specification 追踪矩阵。
- 建立 Differential Testing。
- 建立 Fuzz Testing。
- 建立 Performance Baseline。
- 建立 Regression Corpus。
- 定义 M2 阶段验收标准。

## 1.3 验收原则

| 原则 | 说明 |
|---|---|
| Specification Driven | JVM Specification 是最终依据 |
| Full Opcode Coverage | 所有支持的 Opcode 均有语义测试 |
| Semantic Correctness | 验证语义而非仅验证解析成功 |
| Deterministic | 相同输入产生相同结果 |
| Regression Protected | 历史缺陷进入回归语料 |
| Failure Isolated | 单项测试失败不污染其他测试 |
| Resource Bounded | 测试和 Fuzz 均受资源预算控制 |
| M3 Ready | 输出模型满足 M3 消费要求 |

---

# 2. 测试范围

## 2.1 M2 测试范围

```text
M2 Test Scope
├── Instruction Semantic
├── Operand Stack
├── Local Variable
├── Verification Type
├── Instruction Stack Effect
├── Frame State
├── StackMapTable
├── Semantic Validation
├── Cross-Component Integration
└── M3 Contract Compatibility
```

## 2.2 不属于 M2 的测试范围

| 内容 | 所属阶段 |
|---|---|
| CFG 完整构建 | M3 |
| IR 生成 | M3 |
| SSA 构建 | M3 |
| 数据流固定点算法 | M3 |
| 全方法变量合并 | M3 |
| Java AST | M4 |
| Java 源码生成 | M4 |

M2 测试可以验证接口是否适合 M3 消费，但不要求实现 M3 的完整分析算法。

---

# 3. 测试总体架构

## 3.1 测试分层

定义八个测试层级。

| 层级 | 名称 | 测试目标 |
|---|---|---|
| T1 | Unit Test | 单一模型和算法 |
| T2 | Component Test | 单个语义组件 |
| T3 | Integration Test | 多组件协同 |
| T4 | Specification Test | JVM 规范符合性 |
| T5 | Differential Test | 与外部实现交叉比较 |
| T6 | Fuzz Test | 异常输入和边界安全 |
| T7 | Performance Test | 性能与资源消耗 |
| T8 | Regression Test | 历史缺陷回归 |

## 3.2 测试架构图

```mermaid
flowchart TD
    A["Test Sources"] --> B["Test Dataset Manager"]
    B --> C["Unit Tests"]
    B --> D["Component Tests"]
    B --> E["Integration Tests"]
    B --> F["Specification Tests"]
    B --> G["Differential Tests"]
    B --> H["Fuzz Tests"]
    B --> I["Performance Tests"]
    B --> J["Regression Tests"]
    C --> K["Test Result Aggregator"]
    D --> K
    E --> K
    F --> K
    G --> K
    H --> K
    I --> K
    J --> K
    K --> L["M2 Quality Report"]
```

## 3.3 测试环境

测试环境可以使用：

- Rust Toolchain。
- Cargo Test。
- cargo-fuzz。
- libFuzzer。
- JVM Specification。
- OpenJDK。
- ASM。
- 独立字节码测试生成器。

OpenJDK 和第三方反编译工具仅作为测试辅助，不得成为 Classveil 运行时依赖。

---

# 4. 测试数据集

## 4.1 数据集分类

| 编号 | 数据集 | 内容 |
|---|---|---|
| DS-001 | Primitive Instructions | 基本常量、算术、转换 |
| DS-002 | Stack Manipulation | pop、dup、swap 系列 |
| DS-003 | Local Variables | load、store、iinc、wide |
| DS-004 | Arrays | 数组读写和创建 |
| DS-005 | Control Instructions | 条件跳转、switch |
| DS-006 | Method Invocation | 五种调用指令 |
| DS-007 | Field Access | get/put static/field |
| DS-008 | Object Lifecycle | new、init、checkcast |
| DS-009 | Exception Handling | athrow、Exception Table |
| DS-010 | StackMapTable | 全部 Frame 类型 |
| DS-011 | Legacy Bytecode | jsr、ret 等历史语义 |
| DS-012 | Invalid Semantic Cases | 类型错误和非法 Frame |

## 4.2 数据集来源

测试数据可以来自：

1. 手工构造的最小 Class 文件。
2. Java Compiler 生成的 Class 文件。
3. Rust 测试辅助程序直接构造模型。
4. JVMS 示例。
5. OpenJDK 测试语料。
6. 历史 Bug Regression Corpus。
7. Fuzz 自动生成数据。

必须记录每条测试数据的来源、版本和预期结果。

## 4.3 数据集元数据

```rust
pub struct SemanticTestCase {
    pub id: String,
    pub name: String,
    pub class_version: ClassVersion,
    pub category: SemanticTestCategory,
    pub expected_status: ValidationStatus,
    pub specification_refs: Vec<SpecificationReference>,
}
```

---

# 5. Instruction Semantic 测试

## 5.1 测试目标

验证每个受支持 Opcode 的语义定义完整、输入约束明确、输出状态正确。

## 5.2 Opcode 分类矩阵

| 分类 | 代表指令 | 重点测试 |
|---|---|---|
| Constants | nop、aconst_null、iconst | 常量类型 |
| LDC | ldc、ldc_w、ldc2_w | 常量池类型和 Category |
| Loads | iload、aload 等 | Local 类型 |
| Stores | istore、astore 等 | Local 更新 |
| Array Loads | iaload、aaload 等 | 数组元素类型 |
| Array Stores | iastore、aastore 等 | 元素和引用兼容 |
| Stack | pop、dup、swap | 合法排列 |
| Arithmetic | iadd、ladd 等 | 类型和溢出语义 |
| Bitwise | iand、lor 等 | 整数类别 |
| Conversion | i2l、d2f 等 | 输入输出类型 |
| Comparison | lcmp、fcmp 等 | 比较结果 |
| Conditional Branch | ifeq、if_icmp 等 | 栈消费 |
| Reference Branch | ifnull、ifnonnull | 引用类型 |
| Switch | tableswitch、lookupswitch | 输入类型 |
| Return | ireturn、areturn 等 | 返回类型 |
| Invocation | invoke* | 参数、Receiver、返回值 |
| Object | new、newarray 等 | 对象初始化 |
| Field | getfield、putstatic 等 | 字段描述符 |
| Type | checkcast、instanceof | 引用类型 |
| Monitor | monitorenter、monitorexit | Receiver |
| Exception | athrow | 异常引用 |
| Legacy | jsr、ret | 旧版语义 |

## 5.3 全 Opcode 覆盖要求

M2 必须建立完整 Opcode Registry 测试清单。

每个 Opcode 至少覆盖：

- 语义定义存在性。
- 输入类型。
- 输入数量。
- 输出类型。
- Stack Effect。
- Local Variable Effect。
- Control Effect。
- Exception Effect。
- Version Constraint。
- 非法输入测试。

对于未实现的 Opcode，必须明确标记 Unsupported，不得伪造通过结果。

## 5.4 特殊指令测试

重点测试：

- wide。
- tableswitch。
- lookupswitch。
- invokedynamic。
- dup_x2。
- dup2_x2。
- invokespecial。
- new。
- multianewarray。

wide 是 M1 已经解码后的完整指令语义，不得在 M2 重新解释原始字节流。

---

# 6. Operand Stack 测试

## 6.1 基础操作

- [ ] Push。
- [ ] Pop。
- [ ] Peek。
- [ ] PeekNth。
- [ ] Snapshot。
- [ ] Restore。
- [ ] Clear。
- [ ] Slot Count。
- [ ] Category 查询。
- [ ] 容量检查。

## 6.2 Category 测试

| 类型 | Value 数量 | Slot 数量 |
|---|---:|---:|
| Integer | 1 | 1 |
| Float | 1 | 1 |
| Reference | 1 | 1 |
| Long | 1 | 2 |
| Double | 1 | 2 |

必须确保 Stack Value 数量和 Slot 数量没有混淆。

## 6.3 dup 系列完整测试

| 指令 | 测试要求 |
|---|---|
| dup | Category 1 |
| dup_x1 | 两个 Category 1 |
| dup_x2 | 两种合法形式 |
| dup2 | 两种合法形式 |
| dup2_x1 | 两种合法形式 |
| dup2_x2 | 四种合法形式 |
| swap | 两个 Category 1 |

每种合法形式必须至少包含：

- 正常测试。
- Category 不匹配测试。
- Stack Underflow 测试。
- 状态原子性测试。

## 6.4 原子性测试

对每种复合栈操作：

1. 保存输入状态快照。
2. 执行非法操作。
3. 验证操作失败。
4. 验证原始状态完全不变。

---

# 7. Local Variable 测试

## 7.1 基础测试

- [ ] Local Load。
- [ ] Local Store。
- [ ] iinc。
- [ ] wide Load。
- [ ] wide Store。
- [ ] Local Index 边界。
- [ ] max_locals。
- [ ] 未初始化状态。

## 7.2 双槽位测试

重点验证 Long 和 Double：

```text
slot 0 = Long
slot 1 = SecondSlot
```

测试场景：

- [ ] Long 写入两个空槽。
- [ ] Double 写入两个空槽。
- [ ] 覆盖 Long 首槽。
- [ ] 覆盖 Long 第二槽。
- [ ] 覆盖 Double 首槽。
- [ ] 覆盖 Double 第二槽。
- [ ] 双槽位连续性。
- [ ] 非法越界写入。
- [ ] 快照和恢复。

## 7.3 Local State 一致性

必须保证：

- 每个 SecondSlot 都关联有效的 Category 2 首槽。
- 不存在孤立 SecondSlot。
- 不存在非法重叠。
- Slot Count 不超过 max_locals。

---

# 8. Verification Type System 测试

## 8.1 类型覆盖

- [ ] Top。
- [ ] Integer。
- [ ] Float。
- [ ] Long。
- [ ] Double。
- [ ] Null。
- [ ] Object。
- [ ] Uninitialized。
- [ ] UninitializedThis。

## 8.2 类型兼容矩阵

建立 Primitive、Reference、Null、Top、Uninitialized 的兼容性测试矩阵。

特别验证：

- Primitive 类型不能错误地视为可互换。
- Null 只按引用类型规则兼容。
- Reference 必须依据继承关系判断。
- Uninitialized 必须保留 Allocation Site 身份。
- UninitializedThis 必须遵循构造方法规则。
- Top 不得作为普通值类型。

## 8.3 类型合并测试

验证单次类型合并：

- 相同类型。
- 不同 Primitive 类型。
- 父子类引用。
- 接口引用。
- 数组类型。
- Null 与 Reference。
- 不兼容类型。
- Metadata 缺失。

M2 只测试类型合并规则，不测试 M3 的全方法固定点收敛。

## 8.4 Unknown 测试

缺少 ClassHierarchy 时：

- 不得猜测继承关系。
- 不得默认 Compatible。
- 不得默认 Incompatible。
- 必须返回 Unknown。

---

# 9. Stack Effect 测试

## 9.1 测试目标

验证 ResolvedStackEffect 与具体 Opcode、Descriptor、Method Context 一致。

## 9.2 测试范围

- 固定 Stack Effect。
- Descriptor 驱动 Stack Effect。
- Category 2。
- 动态调用。
- 字段访问。
- 方法返回。
- iinc。
- wide。
- dup 系列。

## 9.3 Descriptor 测试

方法参数：

```java
void execute(int a, long b, double c, Object d)
```

必须正确计算：

- 参数 Value 数量。
- 参数 Slot 数量。
- 参数 Verification Type。
- Receiver 是否存在。
- 返回类型。
- 调用前 Stack 消费量。

## 9.4 Stack Effect 与实际状态一致性

对每条指令：

1. 构造合法输入 Frame。
2. 解析 ResolvedStackEffect。
3. 执行 Semantic Evaluator。
4. 比较预期 Stack 状态。
5. 比较实际 Stack 状态。
6. 比较 Slot 数量。

不能只验证 Stack Delta 数量。

---

# 10. Frame State 测试

## 10.1 Initial Frame

测试：

- Static 方法。
- Instance 方法。
- 构造方法。
- 无参数方法。
- 多参数方法。
- Category 2 参数。
- 参数数量接近 max_locals。

## 10.2 Frame Transition

覆盖：

- 常量加载。
- Local Load/Store。
- 算术。
- 类型转换。
- 字段访问。
- 方法调用。
- 对象创建。
- 构造方法初始化。
- 条件分支。
- 返回。
- 异常转移。

## 10.3 正常与异常状态

必须验证：

- 正常路径使用指令执行后的 Frame。
- 异常路径使用异常发生位置对应的输入 Local State。
- Handler Stack 只包含异常引用。
- 异常状态不会继承正常路径 Operand Stack。

## 10.4 Snapshot 测试

- [ ] 快照内容完整。
- [ ] 快照可恢复。
- [ ] Category 2 不丢失。
- [ ] Uninitialized 身份不丢失。
- [ ] Local 与 Stack 状态一致。
- [ ] 快照比较具有确定性。

## 10.5 Frame Transition 原子性

任何指令执行失败时，不得部分修改原始 Frame State。

---

# 11. StackMapTable 测试

## 11.1 Frame Type 覆盖

| 类型 | 必测内容 |
|---|---|
| Same Frame | 继承 Locals，Stack 为空 |
| Same Locals 1 Stack Item | 单个 Stack 类型 |
| Extended Same Locals | 扩展偏移 |
| Chop Frame | 1–3 条目删除 |
| Same Frame Extended | 扩展 Same |
| Append Frame | 1–3 条目追加 |
| Full Frame | 完整 Locals 和 Stack |

## 11.2 Offset 测试

验证：

```text
offset = previous_offset + offset_delta + 1
```

覆盖：

- 第一帧。
- 连续帧。
- 零 offset_delta。
- 最大 offset_delta。
- 累加溢出。
- 非法指令边界。
- 重复偏移。
- 超出 Code 范围。

## 11.3 Verification Type Info 测试

覆盖全部类型标签，以及：

- 非法 Constant Pool Index。
- 非法 CONSTANT_Class_info。
- 非法 Uninitialized Offset。
- Uninitialized 指向非 new。
- UninitializedThis 出现在非法上下文。

## 11.4 Locals 转换测试

必须分别验证：

- Verification Type 条目数量。
- Local Slot 数量。
- Long 双槽位。
- Double 双槽位。
- Top 处理。
- Chop/Append 条目计数。

## 11.5 Frame Compatibility 测试

覆盖：

- Compatible。
- Incompatible。
- Unknown。
- Unsupported。
- Derived Frame 不完整。
- Stack 数量不一致。
- Local 类型不兼容。
- Uninitialized Allocation Site 不一致。

---

# 12. Semantic Validation 测试

## 12.1 验证组件

- [ ] Instruction Validator。
- [ ] Stack Validator。
- [ ] Local Variable Validator。
- [ ] Frame Validator。
- [ ] Type Compatibility Validator。
- [ ] Constructor Validator。
- [ ] Invocation Validator。
- [ ] Field Access Validator。
- [ ] Exception Handler Validator。
- [ ] StackMapTable Validator。
- [ ] Validation Coordinator。

## 12.2 状态聚合

必须覆盖：

| 输入情况 | 预期结果 |
|---|---|
| 全部通过 | Passed |
| 存在规范错误 | Failed |
| 无错误但关键元数据缺失 | Incomplete |
| 关键能力未实现 | Unsupported |
| 前置条件不满足 | Skipped |

同时验证：

- Warning 不自动导致 Failed。
- Unknown 不自动导致 Passed。
- Unsupported 不自动导致 Invalid。
- Failed 优先于 Incomplete。
- 空验证结果不能自动视为 Passed。

## 12.3 验证模式

测试 Strict、Standard、BestEffort：

- 三种模式均遵守安全限制。
- 三种模式对同一确定性错误不能产生相互矛盾的有效性判断。
- 模式差异只能影响允许执行的检查范围和诊断处理。
- 不支持的语义不能因 BestEffort 而被伪造为通过。

---

# 13. JVM Specification 追踪矩阵

## 13.1 规范追踪要求

所有关键语义规则必须能够追溯到 JVM Specification。

以 JVMS 为最终规范依据，第三方工具仅作为辅助参考。

## 13.2 追踪矩阵

| 测试域 | JVMS 主要章节 | 对应规范 |
|---|---|---|
| Class 文件版本 | Chapter 4 | M1-003 |
| Constant Pool | Chapter 4.4 | M1-004 |
| Code Attribute | Chapter 4.7.3 | M1-006 |
| StackMapTable | Chapter 4.7.4 | M2-008 |
| Bytecode Instructions | Chapter 6 | M1-007、M2-002 |
| Verification Types | Chapter 4.10 | M2-005 |
| Verification Rules | Chapter 4.10 | M2-008、M2-009 |
| Operand Stack | Chapter 2.6.2 | M2-003 |
| Local Variables | Chapter 2.6.1 | M2-004 |
| Method Invocation | Chapter 6 | M2-009 |
| Object Initialization | Chapter 4.10、6 | M2-009 |
| Exception Handling | Chapter 4.7.3、6 | M2-009 |

实际测试用例必须进一步记录具体规则和章节条款，不能仅记录章节标题。

## 13.3 Traceability ID

建议格式：

```text
JVM-SEM-<DOMAIN>-<NUMBER>
```

示例：

```text
JVM-SEM-STACK-001
JVM-SEM-LOCAL-001
JVM-SEM-TYPE-001
JVM-SEM-FRAME-001
JVM-SEM-STACKMAP-001
JVM-SEM-VALIDATION-001
```

每条 Traceability ID 必须关联：

- 规范条款。
- 测试用例。
- 测试数据。
- 预期结果。
- 实际测试结果。

---

# 14. Differential Testing

## 14.1 目标

通过独立实现交叉验证，发现 Classveil 对 JVM 语义理解中的缺陷。

## 14.2 参考对象

可使用：

- OpenJDK JVM 验证器。
- ASM。
- BCEL。
- Byte Buddy。
- 其他符合规范的 Class 文件分析工具。

这些工具只用于测试和研究，不成为正式 Engine 运行时依赖。

## 14.3 比较原则

不同工具的错误信息和验证策略可能存在差异。

因此不能简单要求诊断文本完全一致。

应比较：

- 是否接受或拒绝合法测试样本。
- 对非法样本的判断。
- Verification Type 兼容关系。
- Frame 状态。
- StackMapTable 语义。
- 版本规则。

## 14.4 分歧处理

发现差异时：

1. 保留原始测试样本。
2. 记录 Class 文件版本。
3. 记录各工具版本。
4. 定位具体指令和 Frame。
5. 查阅 JVMS。
6. 确认规范行为。
7. 创建 Regression Case。

JVMS 优先级高于参考工具行为。

---

# 15. Fuzz Testing

## 15.1 测试目标

发现异常语义输入导致的：

- Panic。
- 越界访问。
- 整数溢出。
- 内存失控。
- 死循环。
- 状态污染。
- 错误恢复异常。

## 15.2 Fuzz 目标

| Target | 内容 |
|---|---|
| FZ-001 | Instruction Semantic Definition |
| FZ-002 | Operand Stack Operations |
| FZ-003 | Local Variable Operations |
| FZ-004 | Verification Type Compatibility |
| FZ-005 | Stack Effect Resolution |
| FZ-006 | Frame Transition |
| FZ-007 | StackMapFrame Reconstruction |
| FZ-008 | Frame Compatibility |
| FZ-009 | Semantic Validation |
| FZ-010 | Descriptor Driven Semantic Evaluation |

## 15.3 Fuzz 输入

包括：

- 随机 VerificationType。
- 随机 Operand Stack。
- 随机 Local State。
- 随机 Descriptor。
- 随机 Frame Transition。
- 随机 StackMapFrame 序列。
- 随机 Constant Pool 引用。
- 边界 max_stack 和 max_locals。
- 不合法 Uninitialized Offset。

## 15.4 安全要求

Fuzz 必须使用受限资源配置。

禁止：

- 无界内存分配。
- 无界递归。
- 无界 Frame 数量。
- 无界类型关系查询。
- 不受控的输入规模增长。

## 15.5 属性测试

重点验证以下不变量：

**不变量 A：失败不改变原始状态**

```text
evaluate(input, invalid_instruction)
    => error

input_after == input_before
```

**不变量 B：Slot Count 一致**

```text
slot_count(values)
    == sum(value.category_slots)
```

**不变量 C：Frame Snapshot 可往返**

```text
restore(snapshot(frame))
    == frame
```

**不变量 D：StackMap Offset 单调递增**

```text
offset[i] < offset[i + 1]
```

**不变量 E：确定性**

```text
validate(input) == validate(input)
```

---

# 16. Performance Baseline

## 16.1 测试目标

建立 M2 语义计算的性能基线。

不在缺乏实际测量数据时设置虚假的绝对性能指标。

## 16.2 性能场景

| 编号 | 场景 |
|---|---|
| PERF-001 | 单条指令语义解析 |
| PERF-002 | Stack Push/Pop |
| PERF-003 | dup 系列操作 |
| PERF-004 | Local Load/Store |
| PERF-005 | Verification Type 比较 |
| PERF-006 | Stack Effect Resolution |
| PERF-007 | Frame Transition |
| PERF-008 | StackMapTable 重建 |
| PERF-009 | Frame Compatibility |
| PERF-010 | Method Semantic Validation |

## 16.3 指标

记录：

- 执行时间。
- 吞吐量。
- 内存分配次数。
- 峰值内存。
- Frame 数量。
- 指令数量。
- 类型查询次数。
- Cache 命中率。

## 16.4 基线建立

每个性能测试必须记录：

- CPU。
- 操作系统。
- Rust 版本。
- 编译模式。
- 数据集版本。
- 测试样本数量。
- 重复执行次数。

性能优化必须通过基线比较证明收益。

---

# 17. Regression Corpus

## 17.1 目标

建立长期维护的 JVM Semantic Regression Corpus。

## 17.2 样本来源

- 规范测试失败样本。
- Fuzz 发现样本。
- Differential 分歧样本。
- 用户授权提供的 Class 文件测试样本。
- 历史缺陷样本。
- 极端边界样本。

## 17.3 样本目录

```text
testdata/
└── m2/
    ├── instruction/
    ├── operand-stack/
    ├── local-variable/
    ├── verification-type/
    ├── stack-effect/
    ├── frame-state/
    ├── stack-map/
    ├── validation/
    ├── invalid/
    └── regression/
```

## 17.4 样本元数据

每个样本至少包含：

```text
case_id
description
class_version
test_category
expected_status
specification_reference
introduced_by
regression_issue
```

## 17.5 回归要求

- 已修复缺陷必须保留回归测试。
- 不得删除失败样本来使测试通过。
- 样本变更必须有明确理由。
- Regression Corpus 必须纳入 CI。

---

# 18. CI 测试门禁

## 18.1 Pull Request 门禁

建议执行：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
```

实际命令应与 JRX-TECH-007、JRX-TECH-017 的工程约定保持一致。

## 18.2 Nightly 门禁

执行：

- 完整 Specification Tests。
- Differential Tests。
- Fuzz Smoke Tests。
- Performance Baseline。
- Regression Corpus。

## 18.3 Release 门禁

必须完成：

- 全部受支持 Opcode 测试。
- 全部 M2 组件测试。
- Integration Tests。
- 关键 Fuzz 测试。
- Regression Tests。
- M3 Contract Tests。

## 18.4 门禁原则

任何测试失败必须明确分类：

- 规范错误。
- 实现缺陷。
- 测试数据缺陷。
- 参考工具差异。
- 环境问题。

不得通过跳过测试或弱化断言掩盖缺陷。

---

# 19. M2 与 M3 接口验收

## 19.1 M3 消费目标

M3 需要消费 M2 的：

- Instruction Semantic Definition。
- Verification Type。
- Operand Stack Model。
- Local Variable Model。
- Frame State。
- Frame Snapshot。
- Stack Effect。
- Semantic Validation Result。

## 19.2 M3 Contract Test

必须验证：

1. 指令语义可以稳定查询。
2. Frame State 可以创建和复制。
3. Frame Snapshot 可以序列化或以约定方式传递。
4. 类型关系可以查询。
5. 单次 Frame Merge 可执行。
6. Stack Effect 可被 M3 消费。
7. Validation Result 可被 M3 识别。
8. Unknown 和 Unsupported 不会丢失。
9. M3 不需要重新解析 M1 的字节码。
10. M3 不需要复制 M2 的类型系统。

## 19.3 M3 不应依赖的实现细节

M3 不得依赖：

- OperandStack 内部 Vec 索引布局。
- LocalVariableState 内部具体容器。
- StackMapFrame 原始压缩编码。
- Semantic Validator 私有实现。
- 具体缓存结构。

M3 应依赖稳定的领域接口和数据契约。

## 19.4 接口稳定性

进入 M3 前，应冻结：

- 核心 VerificationType API。
- FrameState API。
- FrameSnapshot API。
- Instruction Semantic Query API。
- Stack Effect API。
- Frame Merge API。
- Semantic Validation Result API。

冻结不代表以后不能演进，但变更必须有兼容性评估。

---

# 20. M2 阶段验收

## 20.1 架构验收

- [ ] M2 总体架构建立。
- [ ] 各模型职责清晰。
- [ ] Engine 内部依赖方向符合架构。
- [ ] Verification Type 统一。
- [ ] Frame State 统一。
- [ ] Semantic Evaluator 与 Validator 分离。
- [ ] StackMapTable 与 Frame State 正确集成。
- [ ] M3 接口边界明确。

## 20.2 功能验收

- [ ] 受支持 Opcode 全覆盖。
- [ ] Stack 操作完整覆盖。
- [ ] Local Variable 双槽位正确。
- [ ] Verification Type 完整覆盖。
- [ ] Stack Effect 完整覆盖。
- [ ] Frame Transition 正确。
- [ ] 构造方法语义正确。
- [ ] 方法调用语义正确。
- [ ] 字段访问语义正确。
- [ ] 异常状态语义正确。
- [ ] StackMapTable 完整重建。
- [ ] Semantic Validation 完整运行。

## 20.3 质量验收

- [ ] Unit Tests 通过。
- [ ] Component Tests 通过。
- [ ] Integration Tests 通过。
- [ ] Specification Tests 通过。
- [ ] Differential Tests 完成。
- [ ] Fuzz 测试达到项目约定门槛。
- [ ] Performance Baseline 建立。
- [ ] Regression Corpus 建立。
- [ ] CI 门禁配置完成。

## 20.4 安全验收

- [ ] 不执行目标 Java 程序。
- [ ] 不加载目标 Class 到 JVM。
- [ ] 不调用 Bootstrap Method。
- [ ] 不存在已知未受控内存增长。
- [ ] 不存在已知整数溢出路径。
- [ ] Frame Transition 失败原子性通过测试。
- [ ] Unknown 和 Unsupported 状态保留。

## 20.5 阶段验收结论

M2 的设计规范完成、代码实现完成、测试通过和阶段验收通过是不同状态。

只有在代码实现、测试执行和验收记录均有证据时，才能标记 M2 Engineering Complete。

---

# 21. M2 交付物

| 编号 | 交付物 | 类型 |
|---|---|---|
| M2-DEL-001 | JVM Semantic Model | Core Model |
| M2-DEL-002 | Instruction Semantic Registry | Engine |
| M2-DEL-003 | Operand Stack Model | Engine |
| M2-DEL-004 | Local Variable Model | Engine |
| M2-DEL-005 | Verification Type System | Engine |
| M2-DEL-006 | Stack Effect Resolver | Engine |
| M2-DEL-007 | Frame State Model | Engine |
| M2-DEL-008 | StackMapTable Resolver | Engine |
| M2-DEL-009 | Semantic Validator | Engine |
| M2-DEL-010 | M2 Test Suite | Testing |
| M2-DEL-011 | JVM Specification Traceability Matrix | Documentation |
| M2-DEL-012 | Semantic Regression Corpus | Testing |
| M2-DEL-013 | M2 Performance Baseline | Report |
| M2-DEL-014 | M3 Contract Definition | Architecture |

---

# 22. 架构决策记录

| 编号 | 决策 |
|---|---|
| M2-ADR-121 | M2 使用八层测试体系 |
| M2-ADR-122 | JVM Specification 是最终语义依据 |
| M2-ADR-123 | 全部受支持 Opcode 必须建立测试 |
| M2-ADR-124 | dup 系列必须覆盖全部合法排列 |
| M2-ADR-125 | Category 2 必须验证 Value 与 Slot 双重语义 |
| M2-ADR-126 | Frame Transition 必须测试原子性 |
| M2-ADR-127 | StackMapTable 必须测试全部 Frame 类型 |
| M2-ADR-128 | Differential Testing 仅用于辅助验证 |
| M2-ADR-129 | Fuzz Testing 必须受资源预算控制 |
| M2-ADR-130 | Performance Baseline 以实测数据建立 |
| M2-ADR-131 | 历史缺陷必须进入 Regression Corpus |
| M2-ADR-132 | M3 必须通过 Contract Tests 消费 M2 |
| M2-ADR-133 | M2 不承担完整 CFG 和固定点分析 |
| M2-ADR-134 | 规范完成不等于工程实现完成 |

---

# 23. M2 规范系列完成声明

JRX-M2 JVM Semantic Foundation 规范系列共十篇：

| 编号 | 规范名称 | 状态 |
|---|---|---|
| JRX-M2-001 | JVM Semantic Foundation 总体架构规范 | 已生成 |
| JRX-M2-002 | JVM Instruction Semantic Model 规范 | 已生成 |
| JRX-M2-003 | Operand Stack Model 规范 | 已生成 |
| JRX-M2-004 | Local Variable Frame Model 规范 | 已生成 |
| JRX-M2-005 | JVM Verification Type System 规范 | 已生成 |
| JRX-M2-006 | Instruction Stack Effect 规范 | 已生成 |
| JRX-M2-007 | JVM Frame State 与 Method Context 规范 | 已生成 |
| JRX-M2-008 | StackMapTable 语义解析与验证规范 | 已生成 |
| JRX-M2-009 | JVM Semantic Validation 规范 | 已生成 |
| JRX-M2-010 | JVM Semantic Foundation 测试与验收规范 | 已生成 |

**规范编制状态：10/10，全部完成。**

本声明仅表示 M2 规范文档系列完成，不代表 M2 代码已经实现、测试已经通过或工程验收已经完成。

---

# 24. 下一阶段：M3 IR & Analysis

M3 的目标是将 M1 的结构化字节码和 M2 的 JVM 静态语义模型转化为可供分析、优化和源码恢复使用的中间表示。

建议 M3 聚焦以下核心能力：

1. Control Flow Graph。
2. Basic Block。
3. Edge Model。
4. Exception Control Flow。
5. Intermediate Representation。
6. Instruction Lifting。
7. Data Flow Analysis。
8. SSA。
9. Phi Node。
10. Def-Use Chain。
11. Dominator Analysis。
12. Loop Analysis。
13. Type Propagation。
14. Method Analysis Coordination。
15. M3 测试与验收。

M3 必须复用 M1/M2 已定义的模型，不得重新建立重复的 Bytecode Model、Verification Type System 或 Frame State。

M3 完成后，Classveil 才具备从 JVM 字节码结构到高层程序分析表示的基础能力，为 M4 Java AST 与源码恢复提供输入。