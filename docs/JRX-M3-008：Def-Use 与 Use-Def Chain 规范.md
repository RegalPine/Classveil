# JRX-M3-008：Def-Use 与 Use-Def Chain 规范

- **规范编号**：JRX-M3-008
- **规范名称**：Def-Use 与 Use-Def Chain 规范
- **所属系列**：JRX-M3 — IR & Analysis
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：
  - JRX-M3-002《Control Flow Graph 与 Basic Block 模型规范》
  - JRX-M3-003《CFG 构建与异常控制流规范》
  - JRX-M3-004《Dominance 与 Post-Dominance 分析规范》
  - JRX-M3-006《Method IR 与指令提升规范》
  - JRX-M3-007《SSA 与 Phi Node 规范》
- **后续规范**：
  - JRX-M3-009《Data Flow Analysis Framework 规范》
  - JRX-M3-010《JVM 类型传播与类型分析规范》
  - JRX-M3-011《Method Analysis Orchestration 与结果模型规范》

---

## 1. 目的

本规范定义 Classveil 在 SSA 基础上建立 Definition 和 Use 的数据依赖关系模型。

主要目标：

1. 建立统一的 Definition 和 Use 数据模型。
2. 定义 Def-Use Chain。
3. 定义 Use-Def Chain。
4. 建立 SSA Value 与 Definition 的索引关系。
5. 处理普通 Operation、Terminator 和 Phi Node 中的 Value 引用。
6. 支持跨 Basic Block 数据依赖。
7. 保留异常控制流相关的数据依赖。
8. 建立高效、可验证、可增量构建的数据依赖索引。
9. 为 Data Flow Analysis 提供统一查询接口。

本规范只建立数据依赖关系，不执行具体数据流分析。

## 2. 核心概念

### 2.1 Definition

Definition 表示一个 SSA Value 的唯一产生位置。

例如：

```text
%v1 = constant(10)
%v2 = constant(20)
%v3 = add(%v1, %v2)
```

Definition：

| SSA Value | Definition |
|---|---|
| %v1 | constant(10) |
| %v2 | constant(20) |
| %v3 | add(%v1, %v2) |

SSA Definition 的唯一性由 M3-007 保证。

### 2.2 Use

Use 表示一个 SSA Value 被其他 IR 节点引用的位置。

例如：

```text
%v3 = add(%v1, %v2)
%v4 = multiply(%v3, %v2)
return %v4
```

其中：

- `%v1` 被第一次 Operation 使用。
- `%v2` 被两次 Operation 使用。
- `%v3` 被第二次 Operation 使用。
- `%v4` 被 Return 使用。

### 2.3 Def-Use Chain

Def-Use Chain 表示一个 Definition 对应的全部 Use。

```text
Definition(%v2)
    |
    +-- Use(add)
    |
    +-- Use(multiply)
```

### 2.4 Use-Def Chain

Use-Def Chain 表示一个 Use 对应的 Definition。

在严格 SSA 模式下，每个有效 Use 只能关联一个 Definition。

```text
Use(add operand 0)
    |
    v
Definition(%v1)
```

如果 Value 被标记为 Undefined 或 Unknown，则必须保留其特殊状态，不能伪造有效 Definition。

### 2.5 数据依赖关系

本规范中的数据依赖关系仅指显式 SSA Value 引用关系。

以下关系不属于本篇 Def-Use 范围：

- 控制依赖。
- 调用依赖。
- 内存别名依赖。
- 字段写入与读取之间的隐式内存依赖。
- 对象逃逸关系。
- Java 变量生命周期关系。

这些能力由后续分析规范定义。

---

## 3. 总体架构

```mermaid
flowchart TD
    A["Validated SsaMethod"] --> B["SSA Reference Collection"]
    B --> C["Definition Index"]
    B --> D["Use Index"]
    C --> E["Def-Use Builder"]
    D --> F["Use-Def Builder"]
    E --> G["Data Dependency Graph"]
    F --> G
    G --> H["Dependency Validator"]
    H --> I["Validated Dependency Index"]
    I --> J["Data Flow Analysis"]
    I --> K["Type Propagation"]
    I --> L["Source Recovery"]
```

### 3.1 组件职责

| 组件 | 职责 |
|---|---|
| SsaReferenceCollector | 收集所有 SSA Value 引用 |
| DefinitionCollector | 收集 Definition |
| UseCollector | 收集 Use |
| DefinitionIndex | Definition 查询索引 |
| UseIndex | Use 查询索引 |
| DefUseBuilder | 构建 Definition 到 Use 的关系 |
| UseDefBuilder | 构建 Use 到 Definition 的关系 |
| DependencyGraphBuilder | 构建统一依赖图 |
| DependencyValidator | 检查依赖完整性 |
| DependencyQuery | 提供依赖查询接口 |

---

## 4. 数据模型

### 4.1 DefinitionId

```rust
pub struct DefinitionId(pub u32);
```

每个 Definition 在单个 Method Dependency Index 中唯一。

### 4.2 UseId

```rust
pub struct UseId(pub u32);
```

每个 Use 在单个 Method Dependency Index 中唯一。

### 4.3 Definition

```rust
pub struct Definition {
    pub id: DefinitionId,
    pub value: SsaValueId,
    pub variable: SsaVariableId,
    pub location: DefinitionLocation,
    pub kind: DefinitionKind,
}
```

### 4.4 DefinitionLocation

```rust
pub enum DefinitionLocation {
    Parameter {
        parameter_index: u16,
    },
    Operation {
        block: SsaBlockId,
        operation: SsaOperationId,
    },
    Phi {
        block: SsaBlockId,
        phi_node: PhiNodeId,
    },
    ExceptionEntry {
        block: SsaBlockId,
    },
    Undefined {
        block: Option<SsaBlockId>,
    },
}
```

### 4.5 DefinitionKind

```rust
pub enum DefinitionKind {
    Parameter,
    OperationResult,
    PhiResult,
    ExceptionValue,
    Undefined,
}
```

DefinitionKind 必须与 SsaValue.definition 一致。

### 4.6 Use

```rust
pub struct Use {
    pub id: UseId,
    pub value: SsaValueId,
    pub location: UseLocation,
    pub operand_index: Option<u16>,
    pub role: UseRole,
}
```

### 4.7 UseLocation

```rust
pub enum UseLocation {
    Operation {
        block: SsaBlockId,
        operation: SsaOperationId,
    },
    Terminator {
        block: SsaBlockId,
    },
    PhiIncoming {
        block: SsaBlockId,
        phi_node: PhiNodeId,
        predecessor: SsaBlockId,
        edge: Option<EdgeId>,
    },
    ExceptionSite {
        block: SsaBlockId,
        operation: SsaOperationId,
    },
}
```

### 4.8 UseRole

```rust
pub enum UseRole {
    OperationOperand,
    BranchCondition,
    SwitchSelector,
    ReturnValue,
    ThrowValue,
    PhiIncoming,
    ExceptionOperand,
}
```

UseRole 用于区分 Value 在不同语义位置中的用途。

### 4.9 DataDependency

```rust
pub struct DataDependency {
    pub definition: DefinitionId,
    pub use_id: UseId,
    pub value: SsaValueId,
}
```

该关系必须满足：

```text
Definition.value == Use.value
```

---

## 5. Definition 收集

### 5.1 收集范围

必须收集以下 Definition：

1. 方法参数。
2. 普通 SSA Operation 结果。
3. Phi Node 结果。
4. Exception Entry Value。
5. Undefined Value 的特殊 Definition。

### 5.2 不重复定义

一个 SSA Value 只能建立一个 Definition。

如果同一个 Value 在多个 Operation 中被定义：

- 判定 SSA 输入无效。
- 生成重复 Definition 诊断。
- 不得采用最后一次定义覆盖前一次定义。

### 5.3 Definition Collector

```rust
pub struct DefinitionCollector;

impl DefinitionCollector {
    pub fn collect(
        method: &SsaMethod,
    ) -> Result<Vec<Definition>, DefinitionCollectError>;
}
```

### 5.4 DefinitionIndex

```rust
pub struct DefinitionIndex {
    by_id: HashMap<DefinitionId, Definition>,
    by_value: HashMap<SsaValueId, DefinitionId>,
}
```

核心约束：

- by_id 中的 DefinitionId 唯一。
- by_value 中的 SsaValueId 唯一。
- 每个 SsaValue 都必须有且只有一个 Definition。
- Undefined Definition 必须保留其特殊状态。

---

## 6. Use 收集

### 6.1 收集范围

必须收集：

| 来源 | 是否收集 |
|---|---|
| Operation Operand | 是 |
| Branch Condition | 是 |
| Switch Selector | 是 |
| Return Value | 是 |
| Throw Value | 是 |
| Phi Incoming | 是 |
| Exception Operand | 是 |
| Constant Operand | 否 |
| Type Reference | 否 |
| Method Reference | 否 |
| Field Reference | 否 |
| Block Reference | 否 |

只有 SSA Value 引用才构成 Use。

### 6.2 Operation Operand

```text
%v3 = add(%v1, %v2)
```

产生两个 Use：

```text
Use(%v1, OperationOperand, operand_index=0)
Use(%v2, OperationOperand, operand_index=1)
```

同一个 SSA Value 在同一个 Operation 中出现多次，应生成不同 Use。

例如：

```text
%v3 = add(%v1, %v1)
```

必须产生两个独立 Use，不能合并为一个。

### 6.3 Terminator Use

```text
branch %condition, B1, B2
```

产生：

```text
Use(
    value = %condition,
    role = BranchCondition
)
```

Return、Throw、Switch 等也必须建立相应 Use。

### 6.4 Phi Incoming Use

```text
%v3 = phi(B1: %v1, B2: %v2)
```

产生两个 Use：

```text
Use(%v1, PhiIncoming, predecessor=B1)
Use(%v2, PhiIncoming, predecessor=B2)
```

Phi Incoming 是边语义 Use，而不是普通 Block 内部 Use。

其可用性必须按照 M3-007 的 Phi 边支配规则验证。

### 6.5 Use Collector

```rust
pub struct UseCollector;

impl UseCollector {
    pub fn collect(
        method: &SsaMethod,
    ) -> Result<Vec<Use>, UseCollectError>;
}
```

---

## 7. Def-Use Chain

### 7.1 模型

```rust
pub struct DefUseChain {
    pub definition: DefinitionId,
    pub uses: Vec<UseId>,
}
```

每个 Definition 对应零个或多个 Use。

零 Use 的 Definition 仍然必须保留，用于后续 Dead Definition 分析。

### 7.2 构建算法

```text
for each Use u:
    definition = DefinitionIndex.lookup(u.value)

    if definition exists:
        DefUseChain[definition].append(u.id)
    else:
        emit MissingDefinition diagnostic
```

构建完成后：

- 每个 Definition 都有 DefUseChain。
- 每个有效 Use 都出现在一个 DefUseChain 中。
- 一个 Use 不得关联多个 Definition。

### 7.3 DefUseIndex

```rust
pub struct DefUseIndex {
    chains: HashMap<DefinitionId, Vec<UseId>>,
}
```

### 7.4 查询

```rust
impl DefUseIndex {
    pub fn uses_of(
        &self,
        definition: DefinitionId,
    ) -> &[UseId];

    pub fn use_count(
        &self,
        definition: DefinitionId,
    ) -> usize;

    pub fn is_unused(
        &self,
        definition: DefinitionId,
    ) -> bool;
}
```

---

## 8. Use-Def Chain

### 8.1 模型

```rust
pub struct UseDefChain {
    pub use_id: UseId,
    pub definition: DefinitionId,
}
```

严格 SSA 模式下，一个有效 Use 关联唯一 Definition。

### 8.2 UseDefIndex

```rust
pub struct UseDefIndex {
    definitions: HashMap<UseId, DefinitionId>,
}
```

### 8.3 查询

```rust
impl UseDefIndex {
    pub fn definition_of(
        &self,
        use_id: UseId,
    ) -> Option<DefinitionId>;
}
```

### 8.4 Undefined Use

如果 Use 引用 Undefined SSA Value：

- UseDefIndex 可以关联对应的 Undefined Definition。
- 查询结果必须能够识别 Undefined 状态。
- 下游分析不能将其视为正常定义。
- 诊断必须保留。

---

## 9. Phi Node 数据依赖

### 9.1 Phi Result

Phi Node 的 Result 是一个 Definition。

### 9.2 Phi Incoming

每个 Phi Incoming 都是独立 Use。

### 9.3 边语义

```text
Block A ----> Block C
                |
                v
          %x3 = phi(A: %x1)
```

`%x1` 的 Use 发生在 A 到 C 的控制流边上。

不得把 Phi Incoming Use 解释为普通 Operation 位于 Block C 开始位置的 Use。

### 9.4 多重边

如果 CFG 中存在多个同源 Block 到目标 Block 的边：

- 若这些边的变量状态相同，可按 SSA Variable 和前驱语义折叠。
- 若不同边的状态具有不同语义，必须保留 EdgeId。
- 不允许丢失异常边与正常边之间的区别。

### 9.5 Phi Use 的支配验证

Phi Incoming Value 必须在其对应前驱路径上可用。

不能只验证 Definition 是否支配 Phi 所在 Block。

---

## 10. Exception-aware Dependency

### 10.1 异常数据依赖

异常控制流可能产生以下依赖：

- Exception Entry Value 到 Handler Operation。
- 前驱 Block 局部变量 Definition 到 Handler Phi Incoming。
- Handler Phi Result 到 Handler 内部 Use。
- 异常操作数到异常处理节点。

### 10.2 ExceptionSite

对于可能抛出异常的 Operation：

```rust
pub struct ExceptionSite {
    pub block: SsaBlockId,
    pub operation: SsaOperationId,
    pub outgoing_edges: Vec<EdgeId>,
}
```

异常来源必须保留原始 Operation 和 CFG Edge 的关联。

### 10.3 异常状态

必须遵守：

1. 异常边 Local Variable 状态取异常发生时的输入状态。
2. 不得默认使用正常执行后的状态。
3. Handler 的异常引用通过 Exception Entry Value 表达。
4. Handler 多前驱状态合并由 Phi Node 表达。
5. Conservative Exception Edge 必须携带可信度信息。

### 10.4 数据依赖与异常概率

Def-Use Chain 只描述静态 Value 引用。

它不表示：

- 某条异常边一定会发生。
- 某个 Operation 一定抛出异常。
- 某个 Handler 一定可达。

相关结论由 CFG 和异常分析结果决定。

---

## 11. Dependency Graph

### 11.1 统一模型

```rust
pub struct DataDependencyGraph {
    pub definitions: DefinitionIndex,
    pub uses: UseIndex,
    pub def_use: DefUseIndex,
    pub use_def: UseDefIndex,
}
```

### 11.2 UseIndex

```rust
pub struct UseIndex {
    by_id: HashMap<UseId, Use>,
    by_value: HashMap<SsaValueId, Vec<UseId>>,
}
```

### 11.3 图关系

```mermaid
flowchart LR
    A["Definition %v1"] --> B["Use 1"]
    A --> C["Use 2"]
    D["Definition %v2"] --> E["Use 3"]
    B --> F["Operation"]
    C --> F
    E --> G["Operation"]
```

### 11.4 关系不变量

必须保证：

```text
Definition -> DefUse -> Use
Use -> UseDef -> Definition
```

两个方向查询必须得到一致结果。

---

## 12. 构建流程

```mermaid
flowchart TD
    A["SsaMethod"] --> B["Validate SSA Input"]
    B --> C["Collect Definitions"]
    C --> D["Build DefinitionIndex"]
    D --> E["Collect Uses"]
    E --> F["Build UseIndex"]
    F --> G["Build Def-Use"]
    G --> H["Build Use-Def"]
    H --> I["Build Dependency Graph"]
    I --> J["Validate Dependency Graph"]
    J --> K["Publish Result"]
```

### 12.1 构建阶段

| 阶段 | 工作 |
|---|---|
| S0 | 输入 SSA 验证 |
| S1 | Definition 收集 |
| S2 | Definition Index |
| S3 | Use 收集 |
| S4 | Use Index |
| S5 | Def-Use 构建 |
| S6 | Use-Def 构建 |
| S7 | Dependency Graph 构建 |
| S8 | 完整性验证 |
| S9 | 结果发布 |

### 12.2 原子性

构建失败时：

- 不发布不完整索引为 Complete。
- 不修改输入 SsaMethod。
- 保留可用诊断。
- 返回明确失败状态。

---

## 13. Rust API

### 13.1 构建配置

```rust
pub struct DependencyBuildOptions {
    pub include_phi_uses: bool,
    pub include_terminator_uses: bool,
    pub include_exception_uses: bool,
    pub validate_result: bool,
    pub max_definitions: usize,
    pub max_uses: usize,
}
```

正式产品默认：

- include_phi_uses = true
- include_terminator_uses = true
- include_exception_uses = true
- validate_result = true

不得通过关闭必要 Use 收集来获得表面上的 Complete 状态。

### 13.2 Builder

```rust
pub struct DependencyGraphBuilder;

impl DependencyGraphBuilder {
    pub fn build(
        method: &SsaMethod,
        options: &DependencyBuildOptions,
    ) -> Result<DependencyBuildOutcome, DependencyBuildError>;
}
```

### 13.3 Result

```rust
pub struct DependencyBuildOutcome {
    pub graph: DataDependencyGraph,
    pub diagnostics: Vec<DependencyDiagnostic>,
    pub status: DependencyBuildStatus,
}
```

```rust
pub enum DependencyBuildStatus {
    Complete,
    Partial,
    Unsupported,
    Failed,
}
```

### 13.4 Query API

```rust
pub trait DependencyQuery {
    fn definition_of(
        &self,
        value: SsaValueId,
    ) -> Option<&Definition>;

    fn uses_of(
        &self,
        value: SsaValueId,
    ) -> &[UseId];

    fn uses_of_definition(
        &self,
        definition: DefinitionId,
    ) -> &[UseId];

    fn definition_of_use(
        &self,
        use_id: UseId,
    ) -> Option<DefinitionId>;
}
```

---

## 14. 结果一致性验证

### 14.1 Definition 完整性

- 每个 SSA Value 有且只有一个 Definition。
- Definition 的类型和变量身份一致。
- Definition Location 有效。
- 不存在重复 Definition。

### 14.2 Use 完整性

- 每个 Use 引用有效 SSA Value。
- Use Location 存在。
- Operand Index 合法。
- Use Role 与引用位置一致。

### 14.3 双向索引一致性

对每一个有效 Use：

```text
UseDef[Use] = Definition
```

同时：

```text
Use ∈ DefUse[Definition]
```

反向也必须成立。

### 14.4 Phi 完整性

- Phi Result 有唯一 Definition。
- 每个 Phi Incoming 都产生 Use。
- Phi Incoming 的前驱身份有效。
- Phi Incoming 满足边语义支配约束。

### 14.5 异常完整性

- Exception Entry Value 有唯一 Definition。
- ExceptionSite 来源可追溯。
- Handler Phi Incoming 有效。
- 异常来源可信度没有丢失。

---

## 15. 复杂度与性能

设：

- V 为 SSA Value 数量。
- O 为 Operation 数量。
- U 为 Use 数量。
- P 为 Phi Incoming 数量。

典型构建复杂度：

| 阶段 | 预期复杂度 |
|---|---|
| Definition Collection | O(V + O) |
| Use Collection | O(U + P) |
| Definition Index | O(V) 期望 |
| Use Index | O(U + P) 期望 |
| Def-Use Build | O(U + P) 期望 |
| Use-Def Build | O(U + P) 期望 |
| Validation | O(V + U + P) 期望 |

使用 HashMap 时，以上为期望复杂度，不能将其视为严格最坏情况保证。

### 15.1 内存策略

- Definition 和 Use 使用紧凑 ID。
- 索引只保存必要引用。
- 避免复制完整 Operation。
- 大型方法允许使用连续 Vec 存储主数据。
- 是否使用 SmallVec 等容器由 Benchmark 决定。

### 15.2 确定性

虽然内部可以使用 HashMap，但对外输出必须稳定。

建议：

- Definition 按 SSA Value 稳定顺序生成。
- Use 按 Block、Operation、Operand Index 顺序生成。
- Phi Incoming 按稳定前驱和 Edge 身份排序。
- Diagnostics 按稳定位置排序。

---

## 16. 与后续模块的关系

### 16.1 M3-009 Data Flow Analysis

M3-009 复用本规范提供的：

- DefinitionIndex。
- UseIndex。
- DefUseIndex。
- UseDefIndex。
- DataDependencyGraph。

本篇不定义 Dataflow Worklist、Transfer Function 或 Lattice。

### 16.2 M3-010 Type Propagation

类型传播可以通过 Def-Use 查询：

```text
Definition Type
    |
    v
Def-Use Chain
    |
    v
Use Context
```

但类型传播算法属于 M3-010。

### 16.3 M4 Java Source Recovery

源码恢复可利用：

- Value Definition。
- Value Use。
- Operation Operand。
- Phi Incoming。
- 原始 Bytecode Source Mapping。

Def-Use Chain 不直接等同于 Java 源码变量引用关系。

---

## 17. 测试规范

### 17.1 Unit Tests

| 编号 | 场景 | 验证目标 |
|---|---|---|
| UT-001 | 单 Definition | Definition 收集 |
| UT-002 | 多 Use | Def-Use Chain |
| UT-003 | 单 Use | Use-Def Chain |
| UT-004 | 无 Use Definition | 零 Use 保留 |
| UT-005 | 同值多次使用 | Use 独立性 |
| UT-006 | Operation Operand | Operand Index |
| UT-007 | Branch Condition | Terminator Use |
| UT-008 | Return Value | 返回值 Use |
| UT-009 | Throw Value | 异常值 Use |
| UT-010 | Phi Incoming | 边语义 Use |
| UT-011 | Undefined Value | 特殊 Definition |
| UT-012 | 重复 Definition | 错误检测 |
| UT-013 | Missing Definition | 错误检测 |
| UT-014 | 双向索引 | 一致性 |
| UT-015 | Exception Entry | 异常 Definition |
| UT-016 | 多重边 | Edge 身份 |

### 17.2 Integration Tests

必须覆盖：

- 简单算术。
- 连续变量赋值。
- Diamond CFG。
- Nested Branch。
- Loop Phi。
- Nested Loop。
- Switch。
- Return。
- Throw。
- Try/Catch。
- 多 Handler。
- Handler Local Variable Merge。
- Conservative Exception Edge。
- 不可约 CFG。
- 不可达 Block。
- Undefined Local。
- Long/Double。

### 17.3 Property Tests

验证：

1. 每个 SSA Value 恰有一个 Definition。
2. 每个 Use 只关联一个 Definition 或一个明确的特殊状态。
3. Def-Use 和 Use-Def 双向一致。
4. Use 数量等于所有有效 Value 引用数量。
5. Phi Incoming Use 数量等于 Phi 输入数量。
6. Terminator 引用均被收集。
7. Exception Entry Value 均被收集。
8. 不存在悬空 ID。
9. 同一输入产生确定性索引。
10. 构建不修改原始 SsaMethod。

### 17.4 Fuzz Tests

Fuzz 输入：

- 随机 SSA Value。
- 随机 Operation Operand。
- 随机 Phi Node。
- 随机 Terminator。
- 随机异常来源。
- 非法重复 Definition。
- 非法 Use。
- 超大 Use Chain。
- 不完整 SSA Graph。

必须保证：

- 不 panic。
- 不死循环。
- 不产生悬空索引。
- 不发生越界。
- 资源超限返回明确错误。

---

## 18. 安全与可靠性

1. 不执行目标程序。
2. 不加载目标 Class 到 JVM。
3. 不依赖外部反编译器。
4. 输入必须通过 SSA 结构验证。
5. 每个索引必须具备方法级作用域。
6. 不允许跨 Method 使用 DefinitionId 或 UseId。
7. 不允许忽略 Phi Incoming。
8. 不允许忽略 Terminator Use。
9. 不允许丢失异常来源。
10. 不允许把 Undefined Definition 伪装成正常 Definition。
11. 支持 Cancellation 和 Resource Budget。
12. 构建失败不得破坏输入数据。

---

## 19. 交付物

| 编号 | 交付物 |
|---|---|
| DEL-001 | Definition Data Model |
| DEL-002 | Use Data Model |
| DEL-003 | Definition Collector |
| DEL-004 | Use Collector |
| DEL-005 | Definition Index |
| DEL-006 | Use Index |
| DEL-007 | Def-Use Chain Builder |
| DEL-008 | Use-Def Chain Builder |
| DEL-009 | Phi Use Integration |
| DEL-010 | Exception Dependency Integration |
| DEL-011 | Dependency Graph |
| DEL-012 | Dependency Validator |
| DEL-013 | Dependency Query API |
| DEL-014 | Unit Tests |
| DEL-015 | Integration Tests |
| DEL-016 | Property Tests |
| DEL-017 | Fuzz Tests |
| DEL-018 | Performance Benchmarks |
| DEL-019 | M3-009 Integration Contract |

---

## 20. 验收标准

- [ ] Definition 数据模型完成。
- [ ] Use 数据模型完成。
- [ ] Definition 收集覆盖全部 SSA Definition。
- [ ] Use 收集覆盖全部 Operation Operand。
- [ ] Use 收集覆盖全部 Terminator。
- [ ] Use 收集覆盖全部 Phi Incoming。
- [ ] Exception Entry Value 正确处理。
- [ ] Def-Use Chain 构建完成。
- [ ] Use-Def Chain 构建完成。
- [ ] DefinitionIndex 完成。
- [ ] UseIndex 完成。
- [ ] 双向索引一致性验证完成。
- [ ] Phi 边语义验证完成。
- [ ] Undefined 状态正确保留。
- [ ] Exception 来源完整。
- [ ] 支持确定性构建。
- [ ] 支持 Cancellation。
- [ ] 支持 Resource Budget。
- [ ] 通过 Unit Tests。
- [ ] 通过 Integration Tests。
- [ ] 通过 Property Tests。
- [ ] 通过 Fuzz Tests。
- [ ] 不执行目标程序。

本规范完成仅表示架构规范编制完成，不代表代码实现、测试执行或工程验收已经完成。

---

## 21. 架构决策记录

### JRX-M3-ADR-075：Definition 和 Use 采用独立身份

**决策**：Definition 和 Use 使用独立 ID，不直接将 SsaValueId 作为 Use 身份。

**原因**：同一个 SSA Value 可以在多个位置被引用，每个引用具有独立语义。

### JRX-M3-ADR-076：Def-Use 和 Use-Def 双向索引

**决策**：同时维护 Definition 到 Use 和 Use 到 Definition 两个索引。

**原因**：支持正向依赖查询和反向来源查询。

### JRX-M3-ADR-077：Phi Incoming 作为独立 Use

**决策**：每个 Phi Incoming 都产生独立 Use。

**原因**：Phi 输入属于控制流边语义，必须可追踪。

### JRX-M3-ADR-078：Terminator 参与 Use 收集

**决策**：Branch、Switch、Return、Throw 中的 SSA Value 均建立 Use。

**原因**：控制流终结指令也会消费数据值。

### JRX-M3-ADR-079：Undefined Definition 显式化

**决策**：Undefined SSA Value 仍具有可识别的特殊 Definition。

**原因**：避免将不完整输入伪装成正常 SSA 数据依赖。

### JRX-M3-ADR-080：异常依赖保留来源

**决策**：异常数据依赖必须保留 ExceptionSite、CFG Edge 和 Handler 来源。

**原因**：支持准确的异常数据流分析。

### JRX-M3-ADR-081：依赖图采用派生索引

**决策**：DataDependencyGraph 从 SsaMethod 构建，不作为独立权威数据源。

**原因**：避免 SSA 与依赖图发生双重事实源冲突。

---

## 22. 后续工作

下一篇：

**JRX-M3-009《Data Flow Analysis Framework 规范》**

主要内容：

1. Data Flow Analysis 总体模型。
2. Forward / Backward Analysis。
3. May / Must Analysis。
4. Dataflow Lattice。
5. Transfer Function。
6. Meet Operator。
7. Worklist Algorithm。
8. Fixed-point Computation。
9. CFG Edge Transfer。
10. Exception-aware Dataflow。
11. Cancellation 和 Resource Budget。
12. 分析结果与诊断模型。
13. 与 Def-Use Chain、SSA 的集成。

