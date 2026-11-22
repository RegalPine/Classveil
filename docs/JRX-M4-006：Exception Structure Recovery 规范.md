# JRX-M4-006：Exception Structure Recovery 规范

- **规范编号**：JRX-M4-006
- **规范名称**：Exception Structure Recovery 规范
- **所属系列**：JRX-M4 — Java Source Recovery
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：JRX-M1、JRX-M2、JRX-M3、JRX-M4-001 至 JRX-M4-005

---

## 1. 目的

本规范定义 Classveil Java 异常处理结构恢复能力，规定从 JVM Exception Table、异常控制流、Frame State、Method IR 和 Statement Structure 恢复 Java 异常处理结构的架构、算法、数据模型、验证机制和测试要求。

主要恢复目标：

- `try`
- `catch`
- 多个 `catch`
- 多异常类型处理
- `finally`
- 嵌套异常处理
- 异常重新抛出
- 异常传播
- `try-with-resources`
- 自动资源关闭
- Suppressed Exception
- 编译器生成的异常清理逻辑

最终输出 Java 异常语义模型，供 Java AST 构建和源码生成使用。

## 2. 架构定位

### 2.1 处理链路

```mermaid
flowchart TD
    A["M1 Exception Table"] --> F["Exception Structure Recovery"]
    B["M2 Handler Frame Semantics"] --> F
    C["M3 Exceptional CFG"] --> F
    D["M3 SSA / Dataflow"] --> F
    E["M4 Statement / Expression"] --> F
    F --> G["Protected Region Discovery"]
    G --> H["Handler Association"]
    H --> I["Catch Structure Recovery"]
    I --> J["Finally Recovery"]
    J --> K["Resource Management Recovery"]
    K --> L["Exception Structure Validation"]
    L --> M["Java Exception Semantic Model"]
```

### 2.2 职责边界

| 模块 | 职责 |
|---|---|
| M1 | Exception Table 二进制解析 |
| M2 | Handler Frame 和异常语义 |
| M3 | Exceptional CFG 和异常边 |
| M4-003 | 异常表达式恢复 |
| M4-004 | Throw Statement |
| M4-005 | 结构化控制流 |
| M4-006 | Java 异常结构恢复 |
| M4-007 | 异常变量作用域协同 |
| M4-008 | Java AST |
| M4-009 | Java 源码生成 |

本规范不得重新实现 Exception Table 解析、Frame 推导或 CFG 构建。

## 3. 核心设计原则

### 3.1 Exception Table Is Not Java Try

JVM Exception Table 是低层异常处理机制，不等价于 Java 源码中的 try/catch 结构。

一个 Java try/catch/finally 结构可能对应多个 Exception Table Entry。

多个 Java 异常结构也可能共享或交叠底层保护区间。

因此，必须通过区域分析恢复源语言结构。

### 3.2 Exception Semantics Preservation

必须保留：

- 异常触发位置。
- 异常类型。
- Handler 选择顺序。
- 异常对象身份。
- 异常传播行为。
- Finally 执行行为。
- Suppressed Exception 行为。
- 资源关闭顺序。

### 3.3 Ordered Handler Semantics

Exception Table Entry 的顺序具有语义意义。

不得为了生成更整洁的源码而任意排序 Catch Handler。

### 3.4 Exception-Aware Region

异常区域必须与 M4-005 的结构化控制流区域协同。

### 3.5 Conservative Recovery

无法证明源语言结构时，应保留底层结构或标记 Partial/Unsupported。

### 3.6 No Exception Elimination

不得因为某个异常路径看起来不可达或重复，就擅自删除异常行为。

## 4. 输入模型

### 4.1 输入实体

| 输入 | 来源 | 用途 |
|---|---|---|
| ExceptionTable | M1-005/006 | 异常处理表 |
| Code Attribute | M1-007 | 指令偏移和保护区间 |
| Semantic Validation | M2-009 | 异常语义验证 |
| Handler Frame | M2-007/008 | Handler 入口状态 |
| Exceptional CFG | M3-003 | 异常控制流 |
| Method IR | M3-006 | 异常相关操作 |
| SSA Graph | M3-007 | 异常值和数据依赖 |
| Def-Use Chain | M3-008 | 异常对象使用 |
| Dataflow | M3-009 | 异常状态传播 |
| Expression Graph | M4-003 | 异常表达式 |
| Statement Structure | M4-004 | Throw 和普通语句 |
| Structured Control Flow | M4-005 | try 区域嵌套约束 |

### 4.2 输入完整性

```rust
pub enum ExceptionRecoveryInputStatus {
    Complete,
    Partial,
    Unsupported,
    Invalid,
}
```

输入验证包括：

1. Exception Table Entry 合法性。
2. Protected Range 与 Code Offset 一致性。
3. Handler Entry 合法性。
4. Exception Edge 来源可追踪。
5. Handler Frame 状态有效。
6. SSA 和 IR 引用完整。
7. Statement 结构有效。
8. 控制流图视图一致。

### 4.3 Exception Table 语义

JVM Exception Table Entry 的核心结构：

```rust
pub struct ExceptionTableEntry {
    pub start_pc: u16,
    pub end_pc: u16,
    pub handler_pc: u16,
    pub catch_type: Option<ClassConstantRef>,
}
```

保护区间为：

```text
[start_pc, end_pc)
```

其中：

- `start_pc` 为保护范围起点。
- `end_pc` 为保护范围结束位置，不包含该位置。
- `handler_pc` 为异常处理入口。
- `catch_type = None` 表示 catch-all 处理入口。

本规范只消费 M1 已解析的结构，不重新定义二进制解析逻辑。

## 5. 总体架构

### 5.1 组件

```mermaid
flowchart TB
    A["Exception Input Adapter"] --> B["Exception Table Mapper"]
    B --> C["Protected Region Analyzer"]
    C --> D["Handler Association Resolver"]
    D --> E["Catch Structure Resolver"]
    E --> F["Finally Structure Resolver"]
    F --> G["Resource Management Resolver"]
    G --> H["Exception Variable Binder"]
    H --> I["Exception Region Builder"]
    I --> J["Exception Structure Validator"]
    J --> K["Java Exception Semantic Model"]
```

### 5.2 组件职责

| 组件 | 职责 |
|---|---|
| Input Adapter | 输入适配 |
| Table Mapper | Exception Table 与 CFG 映射 |
| Protected Region Analyzer | 保护区域识别 |
| Handler Resolver | Handler 关联 |
| Catch Resolver | Catch 结构恢复 |
| Finally Resolver | Finally 结构恢复 |
| Resource Resolver | 资源关闭模式识别 |
| Variable Binder | 异常变量绑定 |
| Region Builder | 构建异常结构树 |
| Validator | 结构和语义验证 |

### 5.3 处理阶段

| 阶段 | 名称 |
|---|---|
| E0 | Input Validation |
| E1 | Exception Table Mapping |
| E2 | Protected Region Discovery |
| E3 | Handler Association |
| E4 | Catch Recovery |
| E5 | Finally Recovery |
| E6 | Resource Management Recovery |
| E7 | Nested Exception Region Resolution |
| E8 | Exception Variable Binding |
| E9 | Structure Validation |
| E10 | Result Publication |

## 6. Exception Region 模型

### 6.1 保护区域

```rust
pub struct ProtectedRegion {
    pub region_id: ExceptionRegionId,
    pub start_offset: u32,
    pub end_offset: u32,
    pub source_blocks: Vec<BasicBlockId>,
    pub table_entries: Vec<ExceptionTableEntryId>,
    pub handlers: Vec<ExceptionHandlerRef>,
    pub parent: Option<ExceptionRegionId>,
    pub children: Vec<ExceptionRegionId>,
    pub status: ExceptionRegionStatus,
}
```

### 6.2 Handler 模型

```rust
pub struct ExceptionHandler {
    pub handler_id: ExceptionHandlerId,
    pub handler_block: BasicBlockId,
    pub handler_offset: u32,
    pub catch_type: Option<JavaTypeRef>,
    pub exception_table_order: u32,
    pub protected_regions: Vec<ExceptionRegionId>,
    pub exception_value: Option<JavaValueId>,
    pub status: ExceptionHandlerStatus,
}
```

### 6.3 区域状态

```rust
pub enum ExceptionRegionStatus {
    Valid,
    Nested,
    Overlapping,
    Partial,
    Unsupported,
    Invalid,
}
```

### 6.4 区域关系

可能存在：

- Disjoint：互不重叠。
- Nested：完全嵌套。
- Overlapping：部分交叠。
- Shared Handler：多个保护区间共享 Handler。
- Shared Protected Range：多个 Handler 对应同一保护区间。

不得将部分交叠直接解释为嵌套 try。

## 7. Protected Region Discovery

### 7.1 识别目标

将 Exception Table Entry 映射到：

- Bytecode Range。
- CFG Basic Block。
- Exceptional Edge。
- Handler Entry。
- Statement Sequence。

### 7.2 映射规则

对于每个 Exception Table Entry：

1. 获取保护区间。
2. 获取覆盖的指令。
3. 获取覆盖指令所属 Basic Block。
4. 获取对应 ProtectedBlockMapping。
5. 获取相关 Exception Edge。
6. 获取 Handler Entry。
7. 保留原始 Exception Table 顺序。
8. 形成 Protected Region Candidate。

### 7.3 Block 部分覆盖

如果一个 Basic Block 的指令范围与保护区间边界不完全一致，必须使用指令级来源信息确定实际覆盖关系。

不得仅根据 Basic Block 起始偏移判断整个 Block 是否属于保护区域。

### 7.4 Region Grouping

多个 Exception Table Entry 可以合并为一个 Java try 候选，需要考虑：

- 保护区间是否相同。
- Handler 是否共享。
- Handler 顺序是否一致。
- 语句范围是否兼容。
- 是否存在嵌套关系。
- 是否存在不同异常清理逻辑。

不得仅依据 start_pc/end_pc 相同就无条件合并。

## 8. Handler Association

### 8.1 Handler 关联关系

一个 Protected Region 可以关联多个 Handler。

一个 Handler 也可能关联多个保护区域。

因此采用多对多关系模型。

### 8.2 Handler 分类

```rust
pub enum ExceptionHandlerKind {
    TypedCatch,
    CatchAll,
    FinallyCandidate,
    ResourceCleanupCandidate,
    Unknown,
}
```

### 8.3 Typed Catch

当 `catch_type` 存在时，形成 Typed Catch Candidate。

例如：

```java
catch (IOException exception) {
    handle(exception);
}
```

### 8.4 Catch-all

当 `catch_type` 为空时，形成 Catch-all Candidate。

但 Catch-all 不必然等于 Java finally。

它也可能用于：

- 编译器生成的异常清理。
- synchronized 退出处理。
- 资源关闭。
- 其他低层控制结构。

必须结合 Handler 内容和正常退出路径判断。

### 8.5 Handler Frame

Handler 的初始状态必须复用 M2 Handler Frame 语义：

- Operand Stack 只有异常对象引用。
- Local Variables 来自异常边输入 Frame。
- 不使用正常执行后的 Block Exit Frame。
- 异常对象身份通过 SSA 和 IR 来源映射追踪。

不得在 M4 重新推导 JVM Handler Frame。

## 9. Catch Structure Recovery

### 9.1 目标模型

```java
try {
    execute();
} catch (IOException exception) {
    handle(exception);
} catch (RuntimeException exception) {
    recover(exception);
}
```

### 9.2 Catch Candidate

```rust
pub struct CatchCandidate {
    pub handler_id: ExceptionHandlerId,
    pub catch_types: Vec<JavaTypeRef>,
    pub exception_variable: Option<JavaVariableId>,
    pub body: Vec<JavaStatementId>,
    pub table_order: u32,
    pub status: SemanticNodeStatus,
}
```

### 9.3 Catch 顺序

Catch Handler 必须按照原始异常处理顺序恢复。

不得任意排序。

### 9.4 Multi-Catch

目标形式：

```java
try {
    execute();
} catch (IOException | SQLException exception) {
    handle(exception);
}
```

恢复要求：

1. 多个异常类型映射到同一个 Handler。
2. Handler Body 具有一致的异常变量语义。
3. 不同异常类型的处理行为一致。
4. 目标 Java 版本支持 Multi-Catch。
5. 生成结构符合 Java 类型规则。

无法证明时保留多个 Catch 或低层结构。

### 9.5 Catch Type Hierarchy

Catch 类型需要结合 Java Type Hierarchy 验证。

例如：

```java
catch (Exception exception) {
}
```

与：

```java
catch (IOException exception) {
}
```

不能随意交换顺序。

对于缺失类或不可解析的继承关系，标记 Type Relationship Unknown。

不得根据类名字符串猜测继承关系。

### 9.6 Catch Body 边界

Handler Body 的范围必须根据：

- Handler CFG。
- Handler 终结点。
- Post-Dominator。
- 异常传播。
- Return/Throw。
- 外层控制流结构。

共同确定。

不得把 Handler 后所有代码都纳入 Catch Body。

## 10. Finally Recovery

### 10.1 Java 语义

```java
try {
    execute();
} finally {
    cleanup();
}
```

Finally 的核心语义是：

无论正常退出还是异常退出，只要进入受保护结构并到达相应退出点，都必须按语言规定执行 finally 行为。

### 10.2 编译器生成模式

传统字节码可能表现为：

```text
Protected Region
    ├── Normal Exit → Cleanup → Continue
    └── Exceptional Exit → Store Exception
                           Cleanup
                           Reload Exception
                           Throw
```

因此 Finally 恢复需要识别：

- 正常路径清理逻辑。
- 异常路径清理逻辑。
- 多个出口中的重复清理代码。
- 清理完成后的控制转移。
- 异常对象保存与重新抛出。

### 10.3 Finally Candidate

```rust
pub struct FinallyCandidate {
    pub protected_region: ExceptionRegionId,
    pub normal_cleanup_paths: Vec<CleanupPath>,
    pub exceptional_cleanup_paths: Vec<CleanupPath>,
    pub cleanup_body: Vec<JavaStatementId>,
    pub rethrow_behavior: RethrowBehavior,
    pub confidence: SemanticConfidence,
    pub status: SemanticNodeStatus,
}
```

### 10.4 Cleanup Path

```rust
pub struct CleanupPath {
    pub entry: BasicBlockId,
    pub blocks: Vec<BasicBlockId>,
    pub exit: Option<BasicBlockId>,
    pub exit_kind: RegionExitKind,
    pub provenance: SemanticOrigin,
}
```

### 10.5 识别算法

```text
1. 获取 Protected Region。
2. 识别正常退出路径。
3. 识别异常 Handler 路径。
4. 分析各退出路径中的清理代码。
5. 建立清理语句候选。
6. 比较不同路径的清理语义。
7. 检查执行顺序和异常行为。
8. 检查异常对象重新抛出。
9. 构建 Finally Candidate。
10. 进行控制流和语义验证。
```

### 10.6 重复代码比较

不能只比较字节码偏移或操作码序列。

应结合：

- IR Operation。
- SSA Value。
- Expression Graph。
- Statement Structure。
- 类型。
- 副作用。
- 异常行为。

确定不同路径中的清理代码是否具有相同语义。

### 10.7 Finally 优先级

只有当：

- 正常退出路径存在相应清理。
- 异常退出路径存在对应清理。
- 清理执行顺序一致。
- 清理后的控制转移一致。
- 原始异常对象能够正确重新抛出。

才允许将相关结构恢复为 Java finally。

### 10.8 Finally 中的控制转移

必须特别处理 finally 内的：

- Return。
- Throw。
- Break。
- Continue。

Finally 中的控制转移可能覆盖此前待执行的 Return 或 Throw。

不得简单地将所有清理代码放在方法末尾。

## 11. Nested Try/Catch/Finally

### 11.1 嵌套形式

```java
try {
    try {
        execute();
    } catch (IOException exception) {
        handle(exception);
    }
} finally {
    cleanup();
}
```

### 11.2 嵌套识别

需要结合：

- Protected Range 包含关系。
- Handler 关联。
- CFG 区域嵌套。
- Cleanup Path。
- Statement Region。
- 异常传播目标。

### 11.3 约束

1. 内层 Handler 不得错误归属外层 Try。
2. 内层 Finally 不得错误归并到外层 Finally。
3. Handler 入口必须明确。
4. 异常传播必须保持。
5. 不允许丢失跨层异常处理路径。

## 12. Try-With-Resources Recovery

### 12.1 目标形式

```java
try (InputStream input = open()) {
    read(input);
}
```

### 12.2 编译器生成模式

Try-With-Resources 可能包含：

- 资源初始化。
- 资源非空判断。
- close 调用。
- 主异常保存。
- Suppressed Exception 处理。
- Throwable.addSuppressed 调用。
- 资源关闭异常传播。

### 12.3 资源候选

```rust
pub struct ResourceCandidate {
    pub variable: JavaVariableId,
    pub resource_type: JavaTypeRef,
    pub initializer: JavaExpressionId,
    pub close_call: JavaOperationId,
    pub null_check: Option<JavaExpressionId>,
    pub suppression_logic: Option<SuppressionLogic>,
    pub acquisition_order: u32,
    pub status: SemanticNodeStatus,
}
```

### 12.4 Suppression Logic

```rust
pub struct SuppressionLogic {
    pub primary_exception: Option<JavaValueId>,
    pub close_exception: Option<JavaValueId>,
    pub add_suppressed_call: Option<JavaOperationId>,
    pub status: SemanticNodeStatus,
}
```

### 12.5 恢复条件

需要证明：

1. 资源初始化成功后才进入资源使用区。
2. 资源按 Java 规定的逆序关闭。
3. 正常退出会执行关闭。
4. 异常退出会执行关闭。
5. 主异常与关闭异常关系正确。
6. Suppressed Exception 行为一致。
7. 多资源初始化失败时，已成功初始化资源的关闭行为正确。

### 12.6 多资源

例如：

```java
try (
    InputStream input = openInput();
    OutputStream output = openOutput()
) {
    copy(input, output);
}
```

关闭顺序必须与资源声明顺序相反。

### 12.7 目标版本约束

Try-With-Resources 的恢复必须考虑：

- Java 7 及以上的基础语法支持。
- 不同编译器生成的资源管理模式。
- 不同 Java 版本的资源声明语法差异。

对于 Java 9 及以上支持的既有变量资源引用，需要确认目标语言版本及其原始变量身份。

### 12.8 识别失败

如果只能确认 close 调用和异常清理，但无法确认完整 Suppressed Exception 语义，应保留显式清理代码，不得强行生成 try-with-resources。

## 13. 异常重新抛出与传播

### 13.1 Rethrow

```java
catch (IOException exception) {
    log(exception);
    throw exception;
}
```

必须保留原始异常对象身份。

### 13.2 Exception Wrapping

```java
catch (IOException exception) {
    throw new ServiceException(exception);
}
```

必须区分：

- 原始异常重新抛出。
- 新异常创建。
- Cause 关系。
- Suppressed Exception 关系。

### 13.3 Exception Propagation

没有匹配 Handler 的异常沿异常传播路径离开当前方法。

不得自动生成不必要的 Catch。

### 13.4 Throws Clause

方法的 `throws` 声明恢复与异常结构恢复分离。

异常传播分析可以提供候选类型，但方法声明最终由 Java Semantic Model 和 AST Construction 协同确定。

不得因为方法调用可能抛出某类型异常，就无条件添加 throws 声明。

## 14. Synchronized 与异常清理协同

### 14.1 典型模式

```java
synchronized (lock) {
    execute();
}
```

字节码可能包含：

- monitorenter。
- monitorexit。
- catch-all Handler。
- 异常重新抛出。

### 14.2 恢复要求

必须识别：

1. 锁对象。
2. 同步进入。
3. 正常退出。
4. 异常退出。
5. 所有 monitorexit 路径。
6. 异常传播行为。

### 14.3 约束

只有在能够验证锁对象及所有退出路径时，才允许恢复 synchronized Statement。

异常清理 Handler 不得错误恢复成用户显式编写的 catch-all。

## 15. 异常变量绑定

### 15.1 异常变量

```java
catch (IOException exception) {
    handle(exception);
}
```

异常变量必须关联：

- Handler Entry。
- Handler Frame。
- SSA Exception Value。
- Local Variable。
- Catch Type。
- Handler Body。

### 15.2 变量身份

不得仅依据 Local Slot 相同就认定两个 Handler 使用同一 Java 变量。

必须考虑：

- SSA 定义。
- Handler 范围。
- 生命周期。
- 变量类型。
- Debug Metadata。
- 捕获关系。

### 15.3 变量作用域

Catch Parameter 的作用域仅限于对应 Catch Body。

变量名称和完整作用域规则由 JRX-M4-007 负责。

## 16. 异常结构语义模型

### 16.1 总体模型

```rust
pub struct JavaExceptionStructure {
    pub structure_id: JavaExceptionStructureId,
    pub protected_region: ExceptionRegionId,
    pub try_body: Vec<JavaStatementId>,
    pub catches: Vec<CatchCandidate>,
    pub finally_body: Option<Vec<JavaStatementId>>,
    pub resources: Vec<ResourceCandidate>,
    pub parent: Option<JavaExceptionStructureId>,
    pub children: Vec<JavaExceptionStructureId>,
    pub status: SemanticNodeStatus,
    pub provenance: SemanticOrigin,
}
```

### 16.2 结构类型

```rust
pub enum JavaExceptionStructureKind {
    TryCatch,
    TryFinally,
    TryCatchFinally,
    TryWithResources,
    NestedTry,
    SynchronizedCleanup,
    UnstructuredException,
    Unknown,
}
```

### 16.3 恢复状态

```rust
pub enum ExceptionRecoveryStatus {
    Complete,
    Partial,
    Approximate,
    Unsupported,
    Failed,
}
```

### 16.4 Unknown 与 Unsupported

必须区分：

- Unknown：当前信息不足以判断。
- Unsupported：该模式暂不支持。
- Partial：部分结构已经恢复。
- Approximate：存在明确记录的近似结果。
- Failed：恢复过程发生不可继续的错误。

不得将 Approximate 或 Partial 当作 Complete。

## 17. Exception Structure Validator

### 17.1 验证类别

| Validator | 验证内容 |
|---|---|
| ProtectedRegionValidator | 保护区间 |
| HandlerAssociationValidator | Handler 关联 |
| HandlerOrderValidator | Handler 顺序 |
| CatchTypeValidator | Catch 类型 |
| CatchBodyValidator | Catch Body 边界 |
| FinallyValidator | Finally 语义 |
| CleanupPathValidator | 清理路径 |
| ResourceValidator | 资源管理 |
| SuppressionValidator | Suppressed Exception |
| RethrowValidator | 异常重新抛出 |
| NestedRegionValidator | 嵌套区域 |
| ExceptionVariableValidator | 异常变量 |
| ProvenanceValidator | 来源追踪 |

### 17.2 必须验证的语义不变量

1. 每个恢复的 Catch 都有明确 Handler 来源。
2. Catch 顺序与 JVM Handler 顺序一致。
3. Protected Region 范围完整。
4. Catch Body 不吞并无关语句。
5. Finally 在相应退出路径上执行。
6. Finally 中的异常行为一致。
7. Suppressed Exception 行为保持。
8. 资源关闭顺序一致。
9. 异常对象身份正确。
10. 未处理异常传播路径完整。

### 17.3 验证结果

```rust
pub struct ExceptionValidationResult {
    pub status: ExceptionValidationStatus,
    pub errors: Vec<ExceptionValidationIssue>,
    pub warnings: Vec<ExceptionValidationIssue>,
    pub incomplete_regions: Vec<ExceptionRegionId>,
}
```

```rust
pub enum ExceptionValidationStatus {
    Valid,
    ValidWithWarnings,
    Partial,
    Invalid,
}
```

## 18. Rust API 设计

### 18.1 Request

```rust
pub struct ExceptionRecoveryRequest {
    pub method_id: JavaMethodId,
    pub exception_table: ExceptionTableRef,
    pub cfg: ControlFlowGraphRef,
    pub ir: MethodIrRef,
    pub frames: FrameAnalysisResultRef,
    pub ssa: SsaGraphRef,
    pub statements: StatementRecoveryResultRef,
    pub control_flow: StructuredControlFlowRef,
    pub expressions: ExpressionGraphRef,
    pub options: ExceptionRecoveryOptions,
}
```

### 18.2 Options

```rust
pub struct ExceptionRecoveryOptions {
    pub enable_finally_recovery: bool,
    pub enable_multi_catch_recovery: bool,
    pub enable_try_with_resources: bool,
    pub enable_synchronized_recovery: bool,
    pub preserve_unknown_handlers: bool,
    pub target_java_version: JavaLanguageVersion,
    pub max_region_depth: usize,
    pub max_handler_count: usize,
}
```

### 18.3 Result

```rust
pub struct ExceptionRecoveryResult {
    pub method_id: JavaMethodId,
    pub structures: Vec<JavaExceptionStructure>,
    pub status: ExceptionRecoveryStatus,
    pub validation: ExceptionValidationResult,
    pub diagnostics: Vec<RecoveryDiagnostic>,
}
```

### 18.4 Trait

```rust
pub trait ExceptionStructureRecoveryEngine {
    fn recover(
        &self,
        request: ExceptionRecoveryRequest,
    ) -> Result<ExceptionRecoveryResult, ExceptionRecoveryError>;
}
```

### 18.5 API 约束

- 所有输入不可变。
- 支持 Cancellation。
- 支持 Resource Budget。
- 保留 Exception Table 原始顺序。
- 保留 Handler 和 CFG Provenance。
- 支持局部恢复。
- 不执行目标 Java 程序。
- 不直接生成源码文本。

## 19. 性能与资源管理

必须考虑：

- 大型 Exception Table。
- 多层嵌套 Try。
- 大量共享 Handler。
- 多个交叠 Protected Region。
- 复杂 Finally 重复代码。
- 大型资源关闭结构。
- 深层异常传播关系。

建议：

- Protected Region Index。
- Handler Association Index。
- Interval 查询结构。
- Cleanup Signature Cache。
- SSA Value Index。
- Region Nesting Index。
- 有界模式匹配。
- 增量 Validator。
- Cancellation Token。
- Resource Budget。

不得因模式匹配复杂度导致无界搜索。

## 20. 测试与验收

### 20.1 单元测试

| 测试域 | 内容 |
|---|---|
| Protected Region | 保护区域 |
| Handler Association | Handler 关联 |
| Catch | 单一 Catch |
| Multi Catch | 多异常类型 |
| Catch Order | Catch 顺序 |
| Catch All | Catch-all |
| Finally | Finally |
| Nested Try | 嵌套 Try |
| Rethrow | 原异常重新抛出 |
| Wrapping | 异常包装 |
| Try With Resources | 资源关闭 |
| Suppressed | Suppressed Exception |
| Synchronized | 同步退出 |
| Unknown | 未知模式 |
| Partial | 部分恢复 |

### 20.2 集成测试

必须覆盖：

1. Exception Table 到 CFG Region。
2. Handler Frame 到异常变量。
3. Catch Body 边界。
4. 多 Handler 顺序。
5. Finally 正常退出。
6. Finally 异常退出。
7. Finally 覆盖 Return。
8. Finally 覆盖 Throw。
9. Nested Try/Catch/Finally。
10. Try-With-Resources。
11. 多资源关闭。
12. Suppressed Exception。
13. Synchronized 异常退出。
14. 不完整 Exception Table 输入。

### 20.3 语义回归

必须验证：

- 异常类型。
- 异常对象身份。
- Handler 选择。
- Catch 顺序。
- Finally 执行次数。
- Finally 执行顺序。
- 原异常传播。
- 异常包装。
- Suppressed Exception。
- 资源关闭顺序。
- 锁释放行为。

### 20.4 编译验证

生成的 Java 异常结构必须能够通过目标 Java 版本的编译验证。

编译成功不代表异常语义等价。

必须结合专门的异常行为测试。

## 21. 验收标准

| 编号 | 验收项目 | 通过条件 |
|---|---|---|
| AC-001 | Exception Table Mapping | 映射正确 |
| AC-002 | Protected Region | 保护区域识别正确 |
| AC-003 | Handler Association | 关联关系完整 |
| AC-004 | Catch Recovery | 单 Catch 正确 |
| AC-005 | Multi-Catch | 类型和语义正确 |
| AC-006 | Handler Order | 顺序保持 |
| AC-007 | Catch-all | 不误判为 Finally |
| AC-008 | Finally | 正常和异常退出一致 |
| AC-009 | Nested Try | 嵌套关系正确 |
| AC-010 | Rethrow | 异常对象身份正确 |
| AC-011 | Exception Wrapping | Cause 关系正确 |
| AC-012 | Try-With-Resources | 资源关闭语义一致 |
| AC-013 | Suppressed Exception | Suppression 行为一致 |
| AC-014 | Synchronized | 锁释放语义一致 |
| AC-015 | Variable Binding | 异常变量关联正确 |
| AC-016 | Provenance | 来源可追踪 |
| AC-017 | Partial Recovery | 不完整结果正确标记 |
| AC-018 | Resource Budget | 资源限制有效 |
| AC-019 | Regression | 异常回归测试通过 |

## 22. 架构决策记录

### JRX-M4-ADR-051：Exception Table 不等价于 Java Try

必须结合 CFG 和语义分析恢复异常结构。

### JRX-M4-ADR-052：Handler 顺序不可改变

必须保留 JVM Exception Table 原始顺序。

### JRX-M4-ADR-053：Catch-all 不直接等于 Finally

必须分析正常和异常退出路径。

### JRX-M4-ADR-054：Finally 采用多路径语义匹配

通过正常与异常清理路径恢复 Finally。

### JRX-M4-ADR-055：Try-With-Resources 需要完整资源语义证据

必须验证关闭顺序、异常传播和 Suppressed Exception。

### JRX-M4-ADR-056：异常变量独立绑定

Catch Parameter 必须关联 Handler Frame、SSA 和局部变量身份。

### JRX-M4-ADR-057：嵌套异常结构采用 Region Tree

不得将交叠保护区间简单处理为嵌套 Try。

### JRX-M4-ADR-058：Synchronized 异常清理独立识别

不得将同步退出 Handler 错误恢复为用户 Catch-all。

### JRX-M4-ADR-059：异常恢复失败允许局部降级

一个异常区域失败不得阻断其他独立区域恢复。

### JRX-M4-ADR-060：异常结构恢复与源码生成分离

本规范只生成异常语义模型。

---

## 23. 本规范交付物

1. Exception Structure Recovery Architecture。
2. Protected Region Model。
3. Handler Association Model。
4. Catch Recovery Algorithm。
5. Finally Recovery Algorithm。
6. Try-With-Resources Recovery Model。
7. Suppressed Exception Model。
8. Synchronized Cleanup Recognition。
9. Exception Variable Binding Contract。
10. Exception Structure Semantic Model。
11. Exception Structure Validator。
12. Exception Recovery API。
13. Exception Test Matrix。

## 24. 后续规范衔接

| 后续规范 | 依赖内容 |
|---|---|
| JRX-M4-007 | Catch Variable、Resource Variable、Scope |
| JRX-M4-008 | Java Exception AST |
| JRX-M4-009 | Try/Catch/Finally/Resource Rendering |
| JRX-M4-010 | Exception Recovery Confidence |
| JRX-M4-011 | Exception Recovery Orchestration |
| JRX-M4-012 | Exception Regression Suite |

---

**规范状态：JRX-M4-006 已完成规范编制。**

M4 当前进度：6/12。

下一篇：**JRX-M4-007《Variable & Scope Recovery 规范》**，定义 Java 局部变量、参数、实例变量引用、变量身份、SSA Value 到 Java Variable 的映射、变量声明位置、作用域、变量生命周期、变量名恢复以及捕获变量的恢复策略。