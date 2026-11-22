# JRX-M4-004：Statement Recovery 规范

- **规范编号**：JRX-M4-004
- **规范名称**：Statement Recovery 规范
- **所属系列**：JRX-M4 — Java Source Recovery
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：JRX-M4-001、JRX-M4-002、JRX-M4-003、JRX-M1、JRX-M2、JRX-M3 全系列

---

## 1. 目的

本规范定义 Classveil Java Statement Recovery 的总体架构、语句模型、恢复规则、变量声明恢复、语句顺序、控制转移和验证机制。

Statement Recovery 的目标是将低层 IR 操作及其表达式依赖转换为符合 Java 语言规则的语句结构。

例如，M3 IR 可能表示：

```text
v1 = Constant(10)
LocalWrite(slot=1, value=v1)
v2 = LocalRead(slot=1)
v3 = Constant(20)
v4 = Add(v2, v3)
Return(v4)
```

恢复后的 Java 语义可能是：

```java
int value = 10;
return value + 20;
```

也可能在不影响语义的情况下表示为：

```java
return 10 + 20;
```

但是否允许内联，必须考虑变量可观察性、调试信息、类型、异常和副作用。

因此，语句恢复不能只依赖 IR Operation 到 Java Statement 的直接映射，而必须结合：

- SSA Definition 和 Use。
- Expression Graph。
- Java Variable Semantic。
- Scope 信息。
- 控制流结构。
- 表达式副作用。
- 变量生命周期。
- Java 语言语法约束。
- Source Provenance。

## 2. 架构定位

### 2.1 处理链路

```mermaid
flowchart TD
    A["M3 Method IR"] --> D["Statement Recovery"]
    B["M3 SSA / Def-Use"] --> D
    C["M4 Expression Graph"] --> D
    E["M4 Java Semantic Model"] --> D
    F["M3 CFG"] --> D
    D --> G["Statement Graph"]
    G --> H["Statement Sequence"]
    H --> I["Java Block Semantic"]
    I --> J["Control Flow Recovery"]
```

### 2.2 职责边界

| 层次 | 职责 |
|---|---|
| M3 | IR、SSA、CFG、数据流分析 |
| M4-002 | Java 语义模型 |
| M4-003 | 表达式恢复 |
| M4-004 | Java 语句恢复 |
| M4-005 | 结构化控制流 |
| M4-006 | 异常结构 |
| M4-007 | 变量与作用域 |
| M4-008 | Java AST |

Statement Recovery 不负责重新构建 CFG、SSA 或表达式语义。

它可以提出变量声明和作用域候选，但最终变量合并、名称和生命周期决策必须与 JRX-M4-007 协作。

## 3. 核心设计原则

### 3.1 Semantic Preservation

语句恢复必须保持原始字节码的可观察语义。

### 3.2 Ordered Statement Model

语句顺序必须显式表示。

### 3.3 Expression Reuse

表达式必须复用 JRX-M4-003 的恢复结果。

### 3.4 Declaration-Use Separation

变量声明与变量引用必须分别建模。

### 3.5 Control Transfer Explicitness

Return、Throw、Break、Continue 等控制转移必须显式建模。

### 3.6 Scope-aware Recovery

语句必须具有明确的作用域归属或待确定状态。

### 3.7 No Unsafe Elimination

不能仅因为某个语句的返回值没有被使用，就认定该语句可以删除。

## 4. 输入模型

### 4.1 输入实体

| 输入 | 来源 | 用途 |
|---|---|---|
| Method IR | M3-006 | 语句来源 |
| CFG | M3-002/003 | 控制流和块边界 |
| SSA Graph | M3-007 | 值定义和使用 |
| Def-Use Chain | M3-008 | 变量依赖 |
| Dataflow Result | M3-009 | 状态分析 |
| Type Analysis | M3-010 | 表达式和变量类型 |
| Expression Graph | M4-003 | 表达式节点 |
| Java Semantic Model | M4-002 | 声明、类型和语义 |
| Debug Metadata | M1 | 参数及局部变量信息 |

### 4.2 输入完整性

```rust
pub enum StatementInputStatus {
    Complete,
    Partial,
    Unsupported,
    Invalid,
}
```

必须检查：

- IR 是否有效。
- CFG 与 IR 是否一致。
- SSA 是否完整。
- Expression Graph 是否通过验证。
- Type Analysis 是否可用。
- Source Provenance 是否保留。

### 4.3 不完整输入

当 SSA 或 Expression Graph 不完整时：

- 允许恢复独立且不依赖缺失节点的语句。
- 受影响语句必须标记 Partial。
- 不得将未知表达式替换为任意常量或空表达式。
- 不得将未识别的控制转移当作普通 FallThrough。

## 5. Statement Recovery 总体架构

### 5.1 组件

```mermaid
flowchart TB
    A["Input Adapter"] --> B["Statement Candidate Builder"]
    B --> C["Operation Classification"]
    C --> D["Expression Binding"]
    D --> E["Declaration Candidate Resolver"]
    E --> F["Statement Sequence Builder"]
    F --> G["Control Transfer Resolver"]
    G --> H["Scope Binding Adapter"]
    H --> I["Statement Normalizer"]
    I --> J["Statement Validator"]
    J --> K["Java Statement Semantic Model"]
```

### 5.2 组件职责

| 组件 | 职责 |
|---|---|
| Input Adapter | 输入模型适配 |
| Candidate Builder | 识别语句候选 |
| Operation Classifier | IR Operation 分类 |
| Expression Binder | 绑定表达式 |
| Declaration Resolver | 生成声明候选 |
| Sequence Builder | 建立语句顺序 |
| Control Transfer Resolver | 解析控制转移 |
| Scope Binding Adapter | 作用域关联 |
| Normalizer | 语句规范化 |
| Validator | 语句验证 |

### 5.3 两阶段模型

采用：

1. Statement Candidate Graph。
2. Ordered Java Statement Structure。

第一阶段识别语句候选及其来源。

第二阶段根据 CFG、IR 顺序和数据依赖形成语句结构。

不得在第一阶段直接生成最终 Java 文本。

## 6. Statement 模型

### 6.1 基础结构

```rust
pub struct JavaStatementSemantic {
    pub statement_id: JavaStatementId,
    pub statement_kind: JavaStatementKind,
    pub expressions: Vec<JavaExpressionId>,
    pub children: Vec<JavaStatementId>,
    pub source_order: StatementOrder,
    pub scope_id: Option<JavaScopeId>,
    pub provenance: SemanticOrigin,
    pub status: SemanticNodeStatus,
}
```

### 6.2 语句种类

```rust
pub enum JavaStatementKind {
    Block,
    Expression,
    VariableDeclaration,
    If,
    Switch,
    While,
    DoWhile,
    For,
    EnhancedFor,
    Return,
    Throw,
    Break,
    Continue,
    Labeled,
    Try,
    Synchronized,
    Assert,
    Empty,
    Unknown,
}
```

### 6.3 语句顺序

```rust
pub struct StatementOrder {
    pub sequence_index: u32,
    pub source_block_id: Option<String>,
    pub bytecode_start: Option<u32>,
    pub bytecode_end: Option<u32>,
}
```

语句顺序是语义属性，不是单纯的格式属性。

对于跨 Basic Block 的结构，最终顺序由控制流恢复阶段确定。

## 7. IR Operation 到 Statement 映射

### 7.1 Operation 分类

| IR Operation | 语句候选 |
|---|---|
| LocalWrite | Variable Declaration / Assignment |
| FieldWrite | Assignment |
| ArrayWrite | Assignment |
| Invoke | Expression Statement |
| ObjectAllocate + Initialize | Variable Declaration / Assignment |
| Return | Return Statement |
| ThrowValue | Throw Statement |
| MonitorEnter/Exit | Synchronized Candidate |
| Unknown | Unknown Statement |

### 7.2 语句映射原则

一条 IR Operation 不一定对应一条 Java Statement。

例如：

- 多条 IR Operation 可能组成一条赋值语句。
- 一条 IR Operation 可能需要多个 Java 语义节点。
- 某些 IR Operation 只是表达式内部计算，不应独立成为语句。
- 某些 JVM 实现细节不应直接暴露为源码语句。

### 7.3 无语句输出的操作

以下操作通常作为表达式内部结构：

- 常量加载。
- 算术计算。
- 类型转换。
- 比较。
- 局部变量读取。
- 表达式中间值计算。

是否能够消除独立临时变量，需要结合 SSA Use、表达式副作用和变量恢复策略。

## 8. Block 与语句序列恢复

### 8.1 Block 模型

```rust
pub struct JavaBlockSemantic {
    pub statement_ids: Vec<JavaStatementId>,
    pub scope_id: Option<JavaScopeId>,
    pub provenance: SemanticOrigin,
    pub status: SemanticNodeStatus,
}
```

### 8.2 顺序构建

Statement Sequence Builder 必须：

1. 读取 Basic Block 中的 IR 顺序。
2. 识别可组合的表达式 Operation。
3. 识别需要独立输出的 Statement。
4. 建立语句之间的依赖。
5. 保留不可重排的副作用顺序。
6. 标记控制流终结语句。
7. 生成有序 Statement Sequence。

### 8.3 语句重排约束

默认禁止语句重排。

只有能够证明重排前后：

- 可观察结果一致。
- 异常行为一致。
- 副作用顺序一致。
- volatile 访问顺序一致。

才允许执行语义保持的规范化。

V1 不要求进行激进语句重排优化。

## 9. 局部变量声明恢复

### 9.1 核心问题

JVM Local Slot 和 SSA Value 不是 Java 局部变量声明的直接表示。

例如：

```text
slot 1 = 10
slot 2 = slot 1 + 20
return slot 2
```

可能对应：

```java
int a = 10;
int b = a + 20;
return b;
```

也可能是：

```java
return 30;
```

恢复策略必须依据变量身份、调试信息、可观察性和源码可读性确定。

### 9.2 声明候选

```rust
pub struct VariableDeclarationCandidate {
    pub declaration_id: JavaDeclarationId,
    pub ssa_definitions: Vec<String>,
    pub local_slots: Vec<u16>,
    pub variable_type: JavaTypeRef,
    pub initializer: Option<JavaExpressionId>,
    pub confidence: SemanticConfidence,
    pub status: SemanticNodeStatus,
}
```

### 9.3 声明位置

Java 变量声明必须出现在合法作用域中。

声明位置选择需要考虑：

- 首次定义位置。
- 后续所有 Use。
- 支配关系。
- 变量生命周期。
- 分支定义。
- 循环定义。
- 捕获关系。
- Debug Metadata。
- 目标 Java 语言版本。

### 9.4 声明与赋值

必须区分：

```java
int value = 10;
```

与：

```java
value = 10;
```

前者是声明初始化，后者是赋值。

一个变量可能先声明后赋值，也可能在多个分支中赋值。

### 9.5 Phi 与变量声明

Phi Node 可以提供变量合并候选。

例如：

```java
int result;
if (condition) {
    result = 1;
} else {
    result = 2;
}
```

不得直接把 Phi 生成成 Java 声明。

需要结合：

- 支配关系。
- 所有分支的定义。
- Use 位置。
- 类型。
- 变量生命周期。
- 作用域合法性。

### 9.6 临时变量策略

```rust
pub enum TemporaryVariablePolicy {
    Preserve,
    InlineWhenSafe,
    PreferReadable,
}
```

- Preserve：尽量保留中间变量。
- InlineWhenSafe：安全时内联。
- PreferReadable：在不影响语义的前提下选择可读结构。

默认建议 InlineWhenSafe，但不得内联存在副作用或求值次数变化风险的表达式。

## 10. 表达式语句恢复

### 10.1 合法表达式语句

Java 语言只允许特定表达式作为独立语句。

主要包括：

- Assignment。
- PreIncrement。
- PostIncrement。
- Method Invocation。
- Class Instance Creation。

不能将任意纯计算表达式直接作为 Java Statement。

例如：

```java
a + b;
```

不是合法的普通 Java 表达式语句。

### 10.2 方法调用

IR 中的方法调用如果返回值没有被使用，可以恢复为：

```java
service.execute();
```

但是必须保留：

- 方法调用次数。
- Receiver 求值。
- 参数求值。
- 异常行为。
- 调用顺序。

### 10.3 未使用返回值

方法调用返回值未使用，不代表整个调用可以删除。

必须区分：

- 返回值未使用。
- 调用本身是否有副作用。
- 调用是否可能抛出异常。
- 是否涉及同步和可观察行为。

默认保留方法调用。

## 11. 赋值语句恢复

### 11.1 局部变量赋值

```java
value = expression;
```

必须确认目标变量身份和作用域。

### 11.2 字段赋值

```java
object.field = expression;
```

必须保留 Receiver 的求值次数和顺序。

### 11.3 数组赋值

```java
array[index] = value;
```

必须保留：

1. Array Reference 求值。
2. Index 求值。
3. Value 求值。
4. Null 检查。
5. Bounds 检查。
6. 数组存储类型检查。

### 11.4 复合赋值

```java
value += delta;
```

只有当原始表达式与 Java Compound Assignment 的转换和单次求值语义一致时，才允许生成复合赋值形式。

## 12. Return Statement

### 12.1 分类

```rust
pub enum ReturnKind {
    Void,
    Value,
}
```

### 12.2 模型

```rust
pub struct JavaReturnSemantic {
    pub return_kind: ReturnKind,
    pub expression: Option<JavaExpressionId>,
    pub provenance: SemanticOrigin,
}
```

### 12.3 恢复规则

- `return` 对应 void 方法返回。
- `ireturn`、`lreturn`、`freturn`、`dreturn`、`areturn` 必须与方法返回类型匹配。
- 返回表达式必须保留类型转换语义。
- 返回前的副作用不得被丢弃。
- 不得将不同控制流出口错误合并。

### 12.4 隐式 Return

方法末尾的隐式 void 返回可以根据 Java 语法和恢复策略省略。

但必须确保生成方法在所有路径上合法结束。

## 13. Throw Statement

### 13.1 模型

```rust
pub struct JavaThrowSemantic {
    pub expression: JavaExpressionId,
    pub exception_type: JavaTypeRef,
    pub provenance: SemanticOrigin,
}
```

### 13.2 恢复规则

```java
throw new IllegalStateException();
```

必须保留：

- 异常对象创建。
- 异常类型。
- Throw 发生位置。
- 表达式求值顺序。
- 异常传播路径。

### 13.3 异常与普通返回

Throw 是终止当前正常执行路径的语句，不得被误认为普通 Return。

具体 try/catch/finally 结构由 JRX-M4-006 恢复。

## 14. Break、Continue 与标签

### 14.1 模型

```rust
pub struct JavaBreakSemantic {
    pub target_control_id: Option<String>,
    pub label: Option<String>,
}
```

```rust
pub struct JavaContinueSemantic {
    pub target_control_id: Option<String>,
    pub label: Option<String>,
}
```

### 14.2 恢复要求

Break 和 Continue 必须绑定到明确控制目标。

例如：

```java
outer:
for (...) {
    for (...) {
        if (condition) {
            break outer;
        }
    }
}
```

不能仅依据 Goto 指令生成 break。

必须结合控制结构嵌套关系和 CFG 路径。

### 14.3 无法识别目标

如果目标控制结构尚未恢复：

- 暂存 Control Transfer Candidate。
- 不生成猜测性的标签。
- 交由 JRX-M4-005 进行联合解析。

## 15. Synchronized Statement

### 15.1 JVM 表示

同步结构可能涉及：

- monitorenter。
- monitorexit。
- 异常处理路径。
- 编译器生成的释放逻辑。

### 15.2 Java 形式

```java
synchronized (lock) {
    execute();
}
```

### 15.3 恢复约束

只有在能够识别：

- 锁对象。
- 进入同步区的位置。
- 所有退出路径。
- 异常退出清理逻辑。

时，才生成 synchronized Statement。

不得将单独的 monitorenter/monitorexit 直接转化为任意同步代码块。

## 16. Assert Statement

### 16.1 目标形式

```java
assert condition;
assert condition : message;
```

### 16.2 恢复要求

需要识别编译器生成的断言启用检查和异常构造模式。

只有证据充分时才能恢复为 Assert Statement。

否则保留普通条件与异常结构。

## 17. 合成语句与编译器生成结构

### 17.1 合成结构识别

可能包括：

- Synthetic Variable。
- 编译器临时变量。
- Bridge Method 相关调用。
- 枚举辅助结构。
- 内部类捕获字段。
- Lambda 捕获辅助结构。
- 资源释放辅助逻辑。

### 17.2 处理策略

```rust
pub enum SyntheticStatementPolicy {
    Preserve,
    HideWhenSemanticsPreserved,
    TransformToHighLevel,
}
```

### 17.3 约束

隐藏合成结构必须满足：

1. 不改变可观察行为。
2. 不丢失必要的异常行为。
3. 不丢失同步行为。
4. 不破坏变量捕获。
5. 不破坏类初始化语义。

无法证明时保留结构。

## 18. Statement Normalization

### 18.1 规范化目标

- 合并可安全合并的表达式计算。
- 去除不必要的临时变量。
- 识别声明初始化。
- 识别合法复合赋值。
- 规范化 Return。
- 保留副作用。
- 保留异常行为。

### 18.2 Transformation Rule

```rust
pub struct StatementTransformation {
    pub rule_id: String,
    pub input_statements: Vec<JavaStatementId>,
    pub output_statements: Vec<JavaStatementId>,
    pub preconditions: Vec<String>,
    pub provenance: SemanticOrigin,
}
```

每次转换必须：

- 有明确规则 ID。
- 有前置条件。
- 有来源记录。
- 能够诊断失败。
- 不得静默丢弃原始节点。

### 18.3 规范化策略

V1 优先实现语义安全的局部规范化。

复杂的跨 Basic Block 优化交由控制流恢复阶段，不在本篇引入新的优化框架。

## 19. Statement Validator

### 19.1 验证类别

| Validator | 检查内容 |
|---|---|
| StatementIdentityValidator | ID 唯一性 |
| StatementOrderValidator | 顺序一致性 |
| ExpressionReferenceValidator | 表达式引用 |
| DeclarationValidator | 声明合法性 |
| AssignmentValidator | 赋值合法性 |
| ReturnValidator | 返回类型 |
| ThrowValidator | 异常表达式 |
| ControlTransferValidator | Break/Continue 目标 |
| ScopeValidator | 作用域 |
| SideEffectValidator | 副作用保持 |
| ProvenanceValidator | 来源映射 |

### 19.2 验证结果

```rust
pub struct StatementValidationResult {
    pub status: StatementValidationStatus,
    pub errors: Vec<StatementValidationIssue>,
    pub warnings: Vec<StatementValidationIssue>,
    pub incomplete_statements: Vec<JavaStatementId>,
}
```

```rust
pub enum StatementValidationStatus {
    Valid,
    ValidWithWarnings,
    Partial,
    Invalid,
}
```

### 19.3 验证原则

Validator 只负责检查，不得通过静默重写来消除错误。

## 20. Rust API 设计

```rust
pub struct StatementRecoveryRequest {
    pub method_id: JavaMethodId,
    pub ir: MethodIrRef,
    pub cfg: ControlFlowGraphRef,
    pub ssa: SsaGraphRef,
    pub expressions: ExpressionGraphRef,
    pub variables: VariableRecoveryInputRef,
    pub options: StatementRecoveryOptions,
}
```

```rust
pub struct StatementRecoveryOptions {
    pub temporary_variable_policy: TemporaryVariablePolicy,
    pub synthetic_statement_policy: SyntheticStatementPolicy,
    pub allow_statement_normalization: bool,
    pub preserve_debug_variables: bool,
    pub max_statement_count: usize,
}
```

```rust
pub struct StatementRecoveryResult {
    pub method_id: JavaMethodId,
    pub body: Option<JavaBlockSemantic>,
    pub statements: Vec<JavaStatementSemantic>,
    pub status: StatementRecoveryStatus,
    pub diagnostics: Vec<RecoveryDiagnostic>,
}
```

```rust
pub trait StatementRecoveryEngine {
    fn recover(
        &self,
        request: StatementRecoveryRequest,
    ) -> Result<StatementRecoveryResult, StatementRecoveryError>;
}
```

### 20.1 API 约束

- 输入不可变。
- 支持取消。
- 支持资源预算。
- 支持局部恢复。
- 保留来源信息。
- 不执行目标程序。
- 不负责最终源码文本生成。

## 21. 性能与资源管理

必须控制：

- 超大方法中的语句数量。
- SSA 依赖遍历。
- 表达式递归深度。
- 复杂控制转移。
- 变量候选数量。
- 规范化重复执行。
- 合成结构识别开销。

采用：

- 有界遍历。
- Memoization。
- 语句候选索引。
- 增量验证。
- Cancellation。
- Resource Budget。

超限必须产生明确状态，不得将不完整结果标记 Complete。

## 22. 测试与验收

### 22.1 单元测试

| 测试域 | 内容 |
|---|---|
| Block | Block 与语句顺序 |
| Declaration | 变量声明 |
| Assignment | 局部、字段和数组赋值 |
| Expression Statement | 方法调用等 |
| Return | void 和 value return |
| Throw | 异常抛出 |
| Break | Break 目标 |
| Continue | Continue 目标 |
| Synchronized | 同步结构候选 |
| Assert | 断言结构候选 |
| Synthetic | 合成语句处理 |
| Normalization | 安全规范化 |

### 22.2 集成测试

必须覆盖：

1. IR 到 Statement Candidate。
2. Expression Graph 到 Statement。
3. SSA 到变量声明候选。
4. Phi 与分支赋值。
5. 多 Basic Block 语句顺序。
6. Return 和 Throw。
7. Break/Continue 目标。
8. 同步结构和异常退出。
9. Synthetic Structure。
10. Partial 输入。

### 22.3 语义回归

必须验证：

- 语句执行顺序。
- 方法调用次数。
- 赋值次数。
- 异常传播。
- 返回值。
- 控制转移。
- volatile 访问。
- 同步行为。

### 22.4 编译验证

生成的语句必须能够进入合法 Java Block 并通过目标 Java 版本的编译检查。

编译通过不等于语义正确，必须结合独立测试。

## 23. 验收标准

| 编号 | 验收项目 | 通过条件 |
|---|---|---|
| AC-001 | Statement Model | 基础语句模型完整 |
| AC-002 | Block Recovery | 语句顺序正确 |
| AC-003 | Declaration Recovery | 支持声明候选 |
| AC-004 | Assignment Recovery | 赋值语义正确 |
| AC-005 | Expression Statement | 符合 Java 语法 |
| AC-006 | Return Recovery | 返回语义一致 |
| AC-007 | Throw Recovery | 异常语义一致 |
| AC-008 | Control Transfer | 目标可追踪 |
| AC-009 | Synchronized Candidate | 同步语义不丢失 |
| AC-010 | Synthetic Handling | 合成结构可控 |
| AC-011 | Normalization | 转换具有明确规则 |
| AC-012 | Provenance | 来源可追踪 |
| AC-013 | Partial Recovery | 局部失败可恢复 |
| AC-014 | Resource Budget | 资源限制有效 |
| AC-015 | Regression | 固定语义测试通过 |

## 24. 架构决策记录

### JRX-M4-ADR-029：Statement Candidate 与最终语句结构分离

先识别语句候选，再建立有序 Java Statement Structure。

### JRX-M4-ADR-030：变量声明与赋值分离

LocalWrite 不直接等于变量声明，必须结合声明和作用域分析。

### JRX-M4-ADR-031：语句顺序作为语义属性

语句顺序不能仅作为源码格式属性处理。

### JRX-M4-ADR-032：表达式语句遵循 Java 语法限制

不能将任意表达式生成为独立语句。

### JRX-M4-ADR-033：未使用返回值不代表调用可以删除

必须保留方法调用的副作用和异常行为。

### JRX-M4-ADR-034：Break/Continue 必须具有明确目标

不得仅依据 Goto 推断控制转移语句。

### JRX-M4-ADR-035：同步结构采用语义确认策略

只有同步进入和所有退出路径可验证时才生成 synchronized Statement。

### JRX-M4-ADR-036：规范化采用显式转换规则

所有语句转换必须记录 Rule ID、前置条件和来源。

### JRX-M4-ADR-037：变量和作用域由独立规范负责

Statement Recovery 只提出声明候选，不重复实现完整变量生命周期分析。

### JRX-M4-ADR-038：V1 优先保证语义，不追求激进简化

保留安全但不够简洁的语句结构，优先于生成错误的简洁源码。

---

## 25. 本规范交付物

1. Statement Recovery Architecture。
2. Statement Candidate Model。
3. Java Statement Semantic Model。
4. Statement Sequence Model。
5. Variable Declaration Candidate Contract。
6. Assignment Recovery Contract。
7. Return/Throw Recovery Contract。
8. Break/Continue Recovery Contract。
9. Synchronized Recovery Contract。
10. Synthetic Statement Policy。
11. Statement Normalization Rules。
12. Statement Validator。
13. Statement Recovery API。
14. Statement Recovery Test Matrix。

## 26. 后续规范衔接

| 后续规范 | 依赖内容 |
|---|---|
| JRX-M4-005 | Statement Sequence、Control Transfer、Expression |
| JRX-M4-006 | Throw、Exception Provenance、Statement |
| JRX-M4-007 | Variable Declaration Candidate、Scope |
| JRX-M4-008 | Java Statement Semantic Model |
| JRX-M4-009 | Statement Rendering Contract |
| JRX-M4-010 | Statement Status、Provenance |
| JRX-M4-011 | Statement Recovery Result |
| JRX-M4-012 | Statement Test Matrix |

---

**规范状态：JRX-M4-004 已完成规范编制。**

M4 当前进度：4/12。

下一篇：**JRX-M4-005《Structured Control Flow Recovery 规范》**，重点定义从 CFG、Dominance、Post-Dominance、Loop Analysis、SSA 和 Statement Sequence 恢复 Java if/else、switch、while、do-while、for、增强 for、嵌套循环、标签和复杂控制流结构的算法与验证规则。