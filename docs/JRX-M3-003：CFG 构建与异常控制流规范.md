# JRX-M3-003：CFG 构建与异常控制流规范

## 1. 文档信息

| 属性 | 内容 |
|---|---|
| 文档编号 | JRX-M3-003 |
| 文档名称 | CFG 构建与异常控制流规范 |
| 所属产品 | Classveil |
| 所属阶段 | M3 — IR & Analysis |
| 文档版本 | 1.0 |
| 文档状态 | 设计规范 |
| 前置规范 | JRX-M3-001、JRX-M3-002 |
| 关联规范 | JRX-M1-005、JRX-M1-006、JRX-M1-007、JRX-M1-008、JRX-M2-007、JRX-M2-008、JRX-M2-009 |
| 后续规范 | JRX-M3-004 |

---

## 2. 设计目标

### 2.1 建设目标

定义从 M1 MethodCode、Instruction 和 ExceptionTable 构建 M3 ControlFlowGraph 的完整算法与工程契约。

需要实现：

1. Leader Discovery。
2. Basic Block Partitioning。
3. Branch Edge Construction。
4. Switch Edge Construction。
5. Fall-through Edge Construction。
6. Return 和 Throw 终结处理。
7. ExceptionTable 关联。
8. Exception Handler Edge Construction。
9. CFG 可达性初步计算。
10. Legacy Subroutine 处理。
11. CFG Validation。
12. 不完整输入的安全降级。

### 2.2 设计原则

| 原则 | 说明 |
|---|---|
| Bytecode-driven | 基于 M1 指令边界和偏移构建 |
| Semantic-aware | 复用 M2 指令语义 |
| Range-preserving | 保留异常保护区间 |
| Conservative | 不推断不存在的确定性控制流 |
| Explicit Failure | 非法目标必须明确报告 |
| Stable Construction | 相同输入产生相同 CFG |
| No Execution | 不执行目标字节码 |
| Bounded | 构建和遍历受资源预算控制 |

---

## 3. 输入模型与前置条件

### 3.1 输入

```rust
pub struct CfgBuildInput {
    pub method_id: MethodId,
    pub code: Arc<MethodCode>,
    pub exception_table: Arc<[ExceptionHandler]>,
    pub semantic_context: Arc<MethodSemanticContext>,
    pub validation: Arc<SemanticValidationResult>,
}
```

其中：

| 输入 | 来源 | 用途 |
|---|---|---|
| MethodId | M1 | 方法身份 |
| MethodCode | M1 | 字节码与 Code 元数据 |
| ExceptionTable | M1 | 异常保护区间 |
| MethodSemanticContext | M2 | 指令控制流语义 |
| SemanticValidationResult | M2 | 输入可信度和前置校验状态 |

实际接口应使用项目现有类型，不得为 CFG Builder 复制一套字节码或异常表模型。

### 3.2 前置验证

CFG Builder 开始执行前，必须检查：

1. Code 长度与指令集合一致。
2. Instruction Offset 合法。
3. Instruction 长度大于零。
4. 指令偏移严格递增。
5. 分支目标可映射至有效指令边界。
6. Switch 目标可映射至有效指令边界。
7. ExceptionTable 的范围合法。
8. Handler Offset 可映射至有效指令边界。
9. 语义验证结果可用。

M1/M2 已负责的验证不应在 M3 重复实现完整校验算法。

M3 应检查其消费的前置契约，并针对 CFG 构建要求补充结构一致性检查。

### 3.3 验证状态处理

| 前置状态 | CFG Builder 策略 |
|---|---|
| Passed | 正常构建 |
| Incomplete | 根据缺失内容决定是否继续 |
| Unsupported | 对相关结构标记 Unsupported |
| Failed | 默认拒绝构建 |
| Skipped | 依据输入可信度策略决定 |
| Unknown | 保守构建或拒绝，不得假定完全有效 |

当输入包含已知非法分支目标时，不得将其静默转换为正常 CFG。

---

## 4. CFG 构建总体流程

### 4.1 构建阶段

```mermaid
flowchart TD
    A["MethodCode Input"]
    B["Validate Input Contract"]
    C["Collect Instructions"]
    D["Discover Leaders"]
    E["Partition Basic Blocks"]
    F["Build Instruction Mapping"]
    G["Build Normal Edges"]
    H["Associate Exception Ranges"]
    I["Build Exceptional Edges"]
    J["Build Entry and Exit"]
    K["Validate CFG"]
    L["Compute Reachability"]
    M["Publish CFG Result"]

    A --> B --> C --> D --> E --> F
    F --> G
    F --> H --> I
    G --> J
    I --> J
    J --> K --> L --> M
```

### 4.2 阶段职责

| 阶段 | 输入 | 输出 |
|---|---|---|
| Validate Input | M1/M2 Models | Validated Input |
| Collect Instructions | MethodCode | Ordered Instructions |
| Discover Leaders | Instructions、ExceptionTable | Leader Set |
| Partition Blocks | Leaders、Instructions | Basic Blocks |
| Build Mapping | Basic Blocks | Instruction/Offset Index |
| Build Normal Edges | Basic Blocks、Terminators | Normal Edges |
| Associate Exception Ranges | ExceptionTable、Basic Blocks | Protected Block Mapping |
| Build Exceptional Edges | Protected Mapping、Handlers | Exceptional Edges |
| Build Entry/Exit | Blocks、Edges | Complete Graph Structure |
| Validate CFG | CFG | Validation Result |
| Reachability | CFG | Reachability Result |
| Publish | Validated CFG | Immutable CFG Result |

---

## 5. Leader Discovery 算法

### 5.1 Leader 集合

定义：

\[
L = L_{entry} \cup L_{branch} \cup L_{switch}
\cup L_{fallthrough} \cup L_{terminal}
\cup L_{handler} \cup L_{range}
\]

所有 Leader 必须对应真实指令的起始偏移。

### 5.2 方法入口

若 Code 中存在指令，第一条指令偏移必须成为 Leader。

通常 JVM Code 的第一条指令偏移为 0。

若 Code 为空，不得创建虚构的指令 Leader。

### 5.3 Branch Target

对于条件和无条件分支：

1. 解析分支目标。
2. 验证目标位于有效指令边界。
3. 将目标加入 Leader 集合。
4. 若分支指令后存在下一条指令，将其加入 Leader 集合。

形式：

\[
L_{branch} = \{target_i\}
\]

\[
L_{fallthrough} = \{next(i)\}
\]

其中 next(i) 必须存在且属于当前 Code 的有效指令。

### 5.4 Switch Target

对于 `tableswitch` 和 `lookupswitch`：

- 所有 Case Target 加入 Leader。
- Default Target 加入 Leader。
- Switch 后继位置作为独立代码边界处理。

Switch 不产生普通 Fall-through 边。

### 5.5 Terminal Boundary

以下指令会终结当前正常控制流：

- 各类 Return。
- `athrow`。
- 无条件 Goto。
- Switch。
- Legacy Subroutine Transfer。

终结指令后的下一条指令若存在，必须成为新的代码边界。

这用于保留后续可能不可达的字节码。

### 5.6 Handler Entry

每个合法 ExceptionTable Handler Offset 必须成为 Leader。

多个异常表条目可以引用同一个 Handler Offset。

同一个 Handler Offset 只需要一个基本块入口，但必须保留全部 Handler 关联关系。

### 5.7 Protected Range Boundary

ExceptionTable 中：

\[
[start\_pc, end\_pc)
\]

是半开保护区间。

必须检查 start_pc 和 end_pc 是否落在有效指令边界。

处理规则：

1. start_pc 必须映射到一条真实指令。
2. end_pc 可以等于 Code 长度。
3. 如果 end_pc 小于 Code 长度，必须映射到有效指令边界。
4. start_pc 加入 Leader。
5. end_pc 对应的下一条指令若存在，加入 Leader。
6. 不得把保护区间内所有指令都加入 Leader。

此处建立的是保护区间的结构边界，不代表区间内每条指令均存在异常控制流。

### 5.8 Leader 去重与排序

```rust
pub struct LeaderSet {
    offsets: BTreeSet<BytecodeOffset>,
}
```

规则：

- 使用集合去重。
- 最终按偏移升序排列。
- 不依赖 HashMap 的迭代顺序。
- 非法偏移必须记录诊断，不得直接丢弃。

### 5.9 Leader Discovery 伪代码

```rust
fn discover_leaders(
    instructions: &[Instruction],
    handlers: &[ExceptionHandler],
) -> Result<LeaderSet, CfgBuildError> {
    let mut leaders = BTreeSet::new();

    if let Some(first) = instructions.first() {
        leaders.insert(first.offset());
    }

    for (index, instruction) in instructions.iter().enumerate() {
        match instruction.control_flow_kind()? {
            ControlFlowKind::ConditionalBranch { target } => {
                leaders.insert(target);

                if let Some(next) = instructions.get(index + 1) {
                    leaders.insert(next.offset());
                }
            }

            ControlFlowKind::UnconditionalBranch { target } => {
                leaders.insert(target);

                if let Some(next) = instructions.get(index + 1) {
                    leaders.insert(next.offset());
                }
            }

            ControlFlowKind::Switch { targets } => {
                leaders.extend(targets);

                if let Some(next) = instructions.get(index + 1) {
                    leaders.insert(next.offset());
                }
            }

            ControlFlowKind::Terminal => {
                if let Some(next) = instructions.get(index + 1) {
                    leaders.insert(next.offset());
                }
            }

            ControlFlowKind::FallThrough => {}
            ControlFlowKind::LegacySubroutine => {
                // 具体策略由 Legacy Subroutine Policy 决定
            }
        }
    }

    for handler in handlers {
        leaders.insert(handler.handler_pc);
        leaders.insert(handler.start_pc);

        if handler.end_pc_is_instruction_boundary() {
            leaders.insert(handler.end_pc);
        }
    }

    Ok(LeaderSet { offsets: leaders })
}
```

以上为逻辑示例。实际实现必须使用 M1/M2 已有的类型与校验 API，不得引入示例中未定义的替代语义。

---

## 6. Basic Block Partitioning

### 6.1 输入

- 已排序的 Instruction。
- 已排序且验证完成的 Leader Set。
- Code 长度。
- 构建状态和诊断上下文。

### 6.2 划分规则

按照指令偏移顺序遍历。

当遇到 Leader 时：

1. 结束当前 Block。
2. 创建新 Block。
3. 将当前指令加入新 Block。
4. 持续添加连续指令，直到下一个 Leader 或方法 Code 结束。

### 6.3 指令连续性

对于相邻指令：

\[
instruction_i.end\_offset
=
instruction_{i+1}.offset
\]

若不成立，说明输入模型存在间隔或不一致。

CFG Builder 不得将不连续指令静默合并。

应记录输入不完整或结构异常诊断。

### 6.4 Block 终结指令

每个实际字节码 Block 的 Terminator 必须由最后一条指令的控制流语义决定。

例如：

| 最后一条指令 | Terminator |
|---|---|
| 普通运算指令 | FallThrough |
| 条件分支 | ConditionalBranch |
| Goto | UnconditionalBranch |
| Switch | Switch |
| Return | Return |
| athrow | Throw |
| jsr/jsr_w | LegacySubroutine |
| ret | LegacySubroutine |
| 未知控制流语义 | Unknown |

### 6.5 Block Partitioning 伪代码

```rust
fn partition_blocks(
    instructions: &[Instruction],
    leaders: &LeaderSet,
) -> Result<Vec<BasicBlock>, CfgBuildError> {
    let mut blocks = Vec::new();
    let mut current = Vec::new();

    for instruction in instructions {
        if leaders.contains(instruction.offset())
            && !current.is_empty()
        {
            blocks.push(build_block(std::mem::take(&mut current))?);
        }

        current.push(instruction.id());
    }

    if !current.is_empty() {
        blocks.push(build_block(current)?);
    }

    Ok(blocks)
}
```

实际实现必须验证：

- 所有 Leader 均为合法指令起始位置。
- 所有真实指令均被分配。
- 不存在重复分配。
- 每个 Block 内指令连续。
- Block 终结语义合法。

---

## 7. Normal Edge Construction

### 7.1 总体规则

Normal Edge 只表达正常执行路径。

不得将异常转移混入 Normal Edge。

边构建必须根据 Block Terminator 执行。

### 7.2 FallThrough

对于普通顺序执行 Block：

```text
Block A
  |
  v
Block B
```

当 Block 最后一条指令正常执行后可以顺序执行下一条指令时，建立 FallThrough Edge。

若下一条指令不存在，则不能伪造 FallThrough。

### 7.3 Conditional Branch

对于条件分支：

```text
        Condition
        /      \
      True     False
       /         \
      B1         B2
```

必须建立：

- ConditionalTrue。
- ConditionalFalse。

即使两个分支目标相同，也应保留两条语义不同的边。

### 7.4 Unconditional Branch

Goto 只建立目标边，不建立 FallThrough。

### 7.5 Switch

Switch 必须保留：

- 每个 Case 的 key。
- 每个 Case 的目标。
- Default 目标。

多个 Case 指向相同目标时，必须保留各自的 Case Key。

### 7.6 Return

正常 Return 建立到虚拟 Exit 的边。

边的退出语义标记为 NormalReturn。

### 7.7 Throw

`athrow` 不建立普通 FallThrough。

其后继路径由异常控制流模型决定：

- 存在适用 Handler 时，可以存在 Exceptional Edge。
- 异常未被当前方法处理时，可以到达 Exceptional Exit。
- 无法确定完整异常行为时，标记分析结果不完整。

### 7.8 Normal Edge 构建算法

```rust
fn build_normal_edges(
    blocks: &[BasicBlock],
    instruction_index: &InstructionIndex,
) -> Result<Vec<ControlFlowEdge>, CfgBuildError> {
    let mut edges = Vec::new();

    for block in blocks {
        match block.terminator {
            BasicBlockTerminator::FallThrough => {
                // 建立顺序后继边
            }

            BasicBlockTerminator::ConditionalBranch { .. } => {
                // 建立 True / False 两条逻辑边
            }

            BasicBlockTerminator::UnconditionalBranch => {
                // 建立 Goto 目标边
            }

            BasicBlockTerminator::Switch => {
                // 建立所有 Case 和 Default 边
            }

            BasicBlockTerminator::Return => {
                // 建立 NormalReturn Exit Edge
            }

            BasicBlockTerminator::Throw => {
                // 不建立普通 FallThrough
            }

            BasicBlockTerminator::LegacySubroutine => {
                // 按专门策略处理
            }

            BasicBlockTerminator::Unknown => {
                // 记录不完整状态
            }
        }
    }

    Ok(edges)
}
```

---

## 8. ExceptionTable 模型与保护区间

### 8.1 ExceptionTable 语义

M1 已定义 ExceptionTable 的二进制结构。

M3 只消费其结构化结果。

每条异常表记录至少包含：

| 字段 | 语义 |
|---|---|
| start_pc | 保护区间起点 |
| end_pc | 保护区间终点 |
| handler_pc | Handler 入口 |
| catch_type | 捕获类型，0 表示 catch-all |

保护区间：

\[
[start\_pc, end\_pc)
\]

### 8.2 保护区间与 Basic Block

由于 Leader Discovery 会将有效的 start_pc 和 end_pc 边界纳入基本块划分，基本块不会跨越有效保护区间边界。

因此，对每个 Basic Block 可以确定：

- 是否完全位于某个保护区间内。
- 是否属于多个重叠保护区间。
- 对应哪些 ExceptionTable 条目。

### 8.3 Protected Block Mapping

推荐建立独立索引：

```rust
pub struct ProtectedBlockMapping {
    pub block_id: BasicBlockId,
    pub exception_table_indices: Vec<u16>,
}
```

该映射表示基本块处于哪些异常保护范围内。

它不代表该块一定会抛出异常。

### 8.4 保护区间与指令粒度

CFG 不得在每条受保护指令上建立无条件异常边。

原因：

1. 并非每条指令都可能产生 JVM 异常。
2. 异常类型和抛出行为与指令语义有关。
3. 同一块可能包含多条指令，但只部分指令具有相关异常行为。
4. 异常边的过度生成会污染 Dominance、SSA 和 Data Flow。

因此需要区分：

- Protected Range Membership：保护区间成员关系。
- Potential Exceptional Transfer：潜在异常转移关系。
- Proven Exceptional Transfer：有静态语义依据的异常转移关系。

M3-003 默认建立 Protected Range Membership，并基于可用的静态语义建立保守异常边。

更精细的异常点位和 IR 级异常语义由 JRX-M3-006 进一步处理。

---

## 9. Exceptional Edge Construction

### 9.1 设计目标

异常边用于表达：

某个可能产生异常的执行位置，在对应保护区间和 Handler 规则下，可能将控制流转移至 Handler。

### 9.2 重要约束

必须区分两个问题：

1. 当前 Block 是否处于异常保护区间内？
2. 当前 Block 中是否存在可能向 Handler 转移的异常操作？

前者由 ExceptionTable 确定。

后者必须依据 M2 InstructionSemantic 或后续 IR 语义确定。

不得仅因为 Block 位于保护区间内，就将其标记为必然异常。

### 9.3 异常边粒度

M3-003 采用 BasicBlock-to-Handler Edge 表示异常控制流。

但是必须附带异常来源信息。

推荐：

```rust
pub struct ExceptionalEdgeMetadata {
    pub source_block: BasicBlockId,
    pub handler_block: BasicBlockId,

    pub exception_table_index: u16,

    pub protected_start: BytecodeOffset,
    pub protected_end: BytecodeOffset,

    pub handler_offset: BytecodeOffset,

    pub catch_type: Option<ClassTypeId>,

    pub source_instructions: Vec<InstructionId>,
}
```

`source_instructions` 用于记录当前异常边所依据的指令来源。

对于尚不能准确确定异常来源指令的保守关联，应明确标记为保守边，不能伪装成精确指令级结果。

### 9.4 异常边可信度

```rust
pub enum ExceptionalEdgeConfidence {
    ProvenByInstructionSemantics,
    ConservativeProtectedRegion,
}
```

解释：

| 状态 | 说明 |
|---|---|
| ProvenByInstructionSemantics | 根据指令静态语义确认存在相应异常转移可能 |
| ConservativeProtectedRegion | 基于保护区间建立保守关系，尚未精确到具体异常指令 |

该可信度不是运行时异常发生概率，也不代表异常一定发生。

### 9.5 异常边模型

```rust
pub struct ExceptionalEdgeRecord {
    pub edge_id: EdgeId,
    pub metadata: ExceptionalEdgeMetadata,
    pub confidence: ExceptionalEdgeConfidence,
}
```

如果项目采用统一 ControlFlowEdge 存储，则上述结构作为 Exceptional Edge 的附加元数据，不得建立重复的第二套边身份体系。

### 9.6 Handler 优先级

ExceptionTable 条目的顺序具有语义意义。

对于某个潜在异常：

1. 按 ExceptionTable 原始顺序处理适用条目。
2. 根据 Catch Type 判断是否可能匹配。
3. 保留后续可能匹配的 Handler。
4. Catch-all 条目可能终止后续 Handler 的可达匹配路径。
5. 如果类型层次信息不足，保留 Unknown 状态，不得假定某个 Catch Type 必然匹配或不匹配。

不得对 ExceptionTable 排序后重新解释其优先级。

### 9.7 同一 Handler 的多重关联

不同异常表条目可以指向相同 Handler。

必须保留不同条目的来源信息。

即使 Source Block 和 Handler Block 相同，也不得因为端点相同而合并掉不同异常表语义。

### 9.8 ExceptionTable 与异常指令

M3 不要求仅凭保护区间就断言异常一定会发生。

对具有明确异常语义的指令，可以建立对应 Handler 转移关系。

对语义不完整的指令：

- 可以保留保守保护关系。
- 必须标记异常边可信度。
- 必须记录分析完整性。
- 不得宣称已完成精确异常传播分析。

---

## 10. Handler Entry Frame State

### 10.1 Handler 输入状态

Handler Entry 的抽象状态必须遵循 M2-007 和 M2-008。

异常路径进入 Handler 时：

- Operand Stack 包含异常引用。
- Local Variables 取异常边输入 Frame 的状态。
- 不使用正常路径执行完成后的 Operand Stack。
- 不得将普通正常分支状态直接替代异常入口状态。

### 10.2 多异常边汇合

同一个 Handler 可能接收多个异常边。

不同异常边的 Local Variables 状态可能不同。

需要通过 M2 Frame Merge 规则形成适用的 Handler 输入状态。

具体单次状态合并复用 M2。

多个前驱的固定点迭代由 M3 Data Flow Framework 负责。

### 10.3 Handler 类型

Catch Type 与实际 Handler 异常引用的验证类型必须保持一致。

Catch-all Handler 需要依据 JVM 规范和方法上下文确定相应异常引用类型。

不得把所有 Handler Stack 值直接设置为无约束 Object 而丢失已有类型信息。

---

## 11. Legacy Subroutine 策略

### 11.1 范围

涉及：

- `jsr`
- `jsr_w`
- `ret`

### 11.2 设计决策

V1 默认采用：

**Preserve and Mark Unsupported。**

理由：

1. 现代 Java 编译器基本不再生成传统 jsr/ret 子程序结构。
2. 正确支持需要处理返回地址与子程序上下文。
3. 直接按普通 Goto 解释会产生错误 CFG。
4. 完整子程序展开会增加不必要的实现复杂度。

### 11.3 处理规则

当检测到 jsr/ret：

1. 保留原始指令。
2. 记录 LegacySubroutine 存在。
3. 不将其直接转换为普通 Goto。
4. 对相关控制流标记 Unsupported。
5. 如果可以安全构建其余独立图结构，保留 Partial CFG。
6. 不允许将整体 CFG 标记为 Complete。

### 11.4 扩展接口

```rust
pub enum LegacySubroutinePolicy {
    Reject,
    PreserveUnsupported,
}
```

V1 默认：

```rust
LegacySubroutinePolicy::PreserveUnsupported
```

完整支持如未来确有需求，应通过明确 ADR 扩展，而不是改变现有语义。

---

## 12. CFG Builder API

### 12.1 Builder 接口

```rust
pub trait CfgBuilder {
    fn build(
        &self,
        input: CfgBuildInput,
        options: CfgBuildOptions,
        context: &AnalysisContext,
    ) -> Result<CfgBuildOutcome, CfgBuildError>;
}
```

### 12.2 构建选项

```rust
pub struct CfgBuildOptions {
    pub exception_policy: ExceptionEdgePolicy,
    pub legacy_subroutine_policy: LegacySubroutinePolicy,
    pub include_unreachable_blocks: bool,
    pub validate_after_build: bool,
}
```

### 12.3 异常边策略

```rust
pub enum ExceptionEdgePolicy {
    Disabled,
    Conservative,
    SemanticAware,
}
```

V1 默认建议：

`SemanticAware`

具体行为：

- 优先使用 M2 已有指令异常语义。
- 对缺失的异常语义记录不完整信息。
- 根据配置保留保守保护区间关联。
- 不执行目标程序。

### 12.4 构建结果

```rust
pub struct CfgBuildOutcome {
    pub cfg: Option<Arc<ControlFlowGraph>>,
    pub status: AnalysisStatus,
    pub diagnostics: Vec<AnalysisDiagnostic>,
    pub statistics: CfgBuildStatistics,
}
```

### 12.5 构建统计

```rust
pub struct CfgBuildStatistics {
    pub instruction_count: usize,
    pub leader_count: usize,
    pub block_count: usize,
    pub normal_edge_count: usize,
    pub exceptional_edge_count: usize,
    pub unreachable_block_count: usize,
    pub handler_count: usize,
}
```

### 12.6 错误类型

```rust
pub enum CfgBuildError {
    InvalidInput,
    InvalidInstructionBoundary,
    InvalidBranchTarget,
    InvalidSwitchTarget,
    InvalidExceptionRange,
    InvalidHandlerTarget,
    InconsistentInstructionSequence,
    UnsupportedControlFlow,
    ResourceLimitExceeded,
    Cancelled,
    InternalInvariantViolation,
}
```

错误类型应映射至项目统一错误体系。

---

## 13. CFG Validator

### 13.1 验证阶段

CFG Builder 生成结果后必须执行结构验证。

验证范围：

1. Block ID 唯一。
2. Edge ID 唯一。
3. 指令唯一归属。
4. Block 范围连续。
5. Branch Target 合法。
6. Switch Target 合法。
7. Handler Target 合法。
8. Exception Range 与 Block 映射一致。
9. Normal Edge 语义合法。
10. Exceptional Edge 来源可追溯。
11. Predecessor/Successor 一致。
12. Entry/Exit 存在。
13. 不完整语义状态得到保留。

### 13.2 验证结果

```rust
pub struct CfgValidationResult {
    pub status: AnalysisStatus,
    pub violations: Vec<CfgInvariantViolation>,
}
```

### 13.3 违规等级

| 等级 | 处理 |
|---|---|
| Fatal | 不发布 CFG |
| Error | 标记 Failed 或拒绝对应分析 |
| Warning | 保留结果并记录诊断 |
| Information | 记录分析信息 |

### 13.4 发布条件

只有满足 CFG 不变量的结果才能发布为有效 CFG。

如果某个局部异常语义不完整，但图结构本身合法，可以发布 Partial CFG。

如果图结构本身违反核心不变量，不得将其作为有效 CFG 提供给 SSA 或 Dominance 分析。

---

## 14. 可达性计算

### 14.1 起点

可达性从 Entry 节点开始。

### 14.2 边集合

支持：

- Normal Only。
- Exceptional Only。
- Combined。

完整方法控制流分析默认使用 Combined。

### 14.3 算法

采用 BFS 或 DFS 均可。

要求：

- 时间复杂度为 O(V + E)。
- 使用确定性邻接顺序。
- 避免重复访问。
- 支持取消。
- 支持预算限制。

### 14.4 结果

```rust
pub struct CfgReachabilityResult {
    pub reachable: Vec<BasicBlockId>,
    pub unreachable: Vec<BasicBlockId>,
    pub edge_filter: EdgeFilter,
    pub status: AnalysisStatus,
}
```

### 14.5 注意事项

异常边被保守过度近似时，Combined Reachability 也可能保守地将某些块判为可达。

因此可达性结果必须记录所采用的 EdgeFilter 和异常边策略。

不得将保守图上的不可达结论解释为运行时绝对不可执行。

---

## 15. 特殊控制流处理

### 15.1 空方法

如果 Code 长度为零：

- 不创建伪造字节码 Block。
- 依据 M1/M2 校验结果确定其是否合法。
- 可以创建纯虚拟 Entry/Exit 结构用于统一图接口。
- 结果状态必须反映输入合法性。

### 15.2 无条件循环

例如：

```java
while (true) {
    work();
}
```

CFG 可以存在没有正常返回路径的循环。

不得为了满足单一出口模型而伪造正常返回边。

### 15.3 多 Return

多个 Return 均可连接至同一个虚拟 Exit。

### 15.4 多 Handler

多个 Handler 可以共享同一保护区间，也可以具有不同保护区间。

必须保留原始异常表条目顺序。

### 15.5 重叠保护区间

重叠保护区间应分别建立关联。

不得将其简单合并为一个范围并丢失 Handler 优先级。

### 15.6 不可达 Handler

Handler Entry 如果没有从当前 CFG 的 Entry 可达：

- 保留对应 Block。
- 保留 ExceptionTable 关联。
- 标记不可达状态。
- 不删除 Handler。

### 15.7 不支持的控制流指令

对于未知或不支持的控制流语义：

- 保留原始指令。
- 记录诊断。
- 不猜测目标。
- 将相关 CFG 结果标记 Partial 或 Unsupported。

---

## 16. 确定性与性能

### 16.1 确定性

相同 MethodCode、ExceptionTable、Semantic Context 和构建配置必须得到一致的规范化 CFG。

确定性要求：

- Leader 按偏移排序。
- Block 按起始偏移分配。
- Edge 按确定的构建顺序分配。
- Switch Case 按明确顺序保存。
- ExceptionTable 保持原始顺序。
- 诊断排序规则稳定。

### 16.2 复杂度

设：

- N：指令数量。
- H：异常表条目数量。
- V：Block 数量。
- E：Edge 数量。

基本构建目标：

\[
O(N + H + V + E)
\]

异常边构建不得采用无约束的全量指令与异常表笛卡尔积。

应利用：

- 有序指令偏移。
- Protected Block Mapping。
- ExceptionTable 区间索引。
- 指令异常语义索引。

对于异常边候选过多的极端方法，必须受到资源预算限制。

### 16.3 资源限制

必须支持：

- 最大指令数量。
- 最大 Leader 数量。
- 最大 Block 数量。
- 最大 Edge 数量。
- 最大异常关联数量。
- 最大构建时间。
- 任务取消。

预算耗尽时返回 Partial 或 Failed，具体取决于已发布结果是否满足不变量。

---

## 17. 测试规范

### 17.1 Leader 测试

| 编号 | 场景 |
|---|---|
| CFG-B-001 | 方法入口 Leader |
| CFG-B-002 | 条件分支目标 |
| CFG-B-003 | 条件分支 Fall-through |
| CFG-B-004 | Goto 目标 |
| CFG-B-005 | Goto 后不可达代码边界 |
| CFG-B-006 | Switch Case Targets |
| CFG-B-007 | Switch Default Target |
| CFG-B-008 | Return 后代码边界 |
| CFG-B-009 | Throw 后代码边界 |
| CFG-B-010 | Handler Entry |
| CFG-B-011 | Protected Range Start |
| CFG-B-012 | Protected Range End |
| CFG-B-013 | 重叠 Protected Ranges |

### 17.2 Normal Edge 测试

| 编号 | 场景 |
|---|---|
| CFG-E-001 | Fall-through |
| CFG-E-002 | Conditional True |
| CFG-E-003 | Conditional False |
| CFG-E-004 | 相同目标的双分支 |
| CFG-E-005 | Goto |
| CFG-E-006 | Switch 多 Case |
| CFG-E-007 | Switch Case 共享目标 |
| CFG-E-008 | Return Exit |
| CFG-E-009 | 无条件循环 |
| CFG-E-010 | 多 Return |

### 17.3 Exception Edge 测试

| 编号 | 场景 |
|---|---|
| CFG-X-001 | 单保护区间单 Handler |
| CFG-X-002 | 单保护区间多 Handler |
| CFG-X-003 | 多保护区间共享 Handler |
| CFG-X-004 | 重叠保护区间 |
| CFG-X-005 | Catch Type |
| CFG-X-006 | Catch-all |
| CFG-X-007 | Handler 优先级 |
| CFG-X-008 | 无法确定 Catch Type |
| CFG-X-009 | Handler 不可达 |
| CFG-X-010 | 保守异常边 |
| CFG-X-011 | 指令语义驱动异常边 |
| CFG-X-012 | Handler Frame State 关联 |

### 17.4 特殊情况测试

| 编号 | 场景 |
|---|---|
| CFG-S-001 | 空 Code |
| CFG-S-002 | 非法 Branch Target |
| CFG-S-003 | 非法 Switch Target |
| CFG-S-004 | 非法 Handler Offset |
| CFG-S-005 | 非法 Exception Range |
| CFG-S-006 | jsr/ret |
| CFG-S-007 | 大型 Switch |
| CFG-S-008 | 大量异常表 |
| CFG-S-009 | 构建取消 |
| CFG-S-010 | 构建预算耗尽 |

### 17.5 Fuzz 测试

重点测试：

- 随机合法分支结构。
- 随机 ExceptionTable。
- 重叠区间组合。
- 极端 Switch。
- 非法指令偏移。
- 指令间隔异常。
- 多重边。
- Handler 共享。
- Legacy Subroutine。
- 极端大方法。

不得因 Fuzz 输入导致 Panic、越界或无限循环。

---

## 18. 验收标准

### 18.1 功能验收

- [ ] Leader Discovery 实现完成。
- [ ] Basic Block Partitioning 实现完成。
- [ ] Normal Edge Construction 实现完成。
- [ ] Switch Edge Construction 实现完成。
- [ ] Return/Throw 处理完成。
- [ ] ExceptionTable 区间关联完成。
- [ ] Exceptional Edge 构建完成。
- [ ] Handler Entry 关联完成。
- [ ] Legacy Subroutine 策略实现完成。
- [ ] Reachability 实现完成。
- [ ] CFG Validator 实现完成。

### 18.2 语义验收

- [ ] 不将保护区间中每条指令强制拆块。
- [ ] 不将所有受保护指令视为必然抛出异常。
- [ ] 不丢失 ExceptionTable 顺序。
- [ ] 不错误合并同一目标的多重边。
- [ ] 不将 jsr/ret 当作普通 Goto。
- [ ] 不删除不可达代码。
- [ ] 不将不完整 CFG 标记为 Complete。
- [ ] Handler Frame State 符合 M2 规则。

### 18.3 工程验收

- [ ] CFG Builder 单元测试通过。
- [ ] CFG Validator 测试通过。
- [ ] Exception Edge 测试通过。
- [ ] Fuzz 测试通过。
- [ ] 性能符合预算。
- [ ] 分析结果具有稳定性。
- [ ] M3-004 所需接口可用。

---

## 19. 架构决策记录

| ADR | 决策 |
|---|---|
| JRX-M3-ADR-027 | Leader 基于真实指令边界识别 |
| JRX-M3-ADR-028 | Protected Range 边界参与基本块划分 |
| JRX-M3-ADR-029 | 不为每条受保护指令强制拆块 |
| JRX-M3-ADR-030 | Normal Edge 与 Exceptional Edge 分开构建 |
| JRX-M3-ADR-031 | 异常边保留 ExceptionTable 来源 |
| JRX-M3-ADR-032 | 异常边可信度显式表达 |
| JRX-M3-ADR-033 | 异常边优先依据 M2 指令语义建立 |
| JRX-M3-ADR-034 | 不完整异常语义采用保守降级 |
| JRX-M3-ADR-035 | ExceptionTable 顺序必须保留 |
| JRX-M3-ADR-036 | Handler Entry Frame 复用 M2 Frame 语义 |
| JRX-M3-ADR-037 | V1 保留 jsr/ret 并标记 Unsupported |
| JRX-M3-ADR-038 | CFG 构建失败不得发布违反核心不变量的图 |

---

## 20. 后续规范

下一篇：

**JRX-M3-004《Dominance 与 Post-Dominance 分析规范》**

重点定义：

1. Dominator 与 Immediate Dominator。
2. Dominator Tree。
3. Post-Dominator 与 Post-Dominator Tree。
4. 多出口方法处理。
5. 正常边与异常边的分析策略。
6. 不可达 Block 的处理。
7. Lengauer-Tarjan 等算法的选型与实现边界。
8. Dominance Frontier 的后续 SSA 接口。
9. Rust API、测试与验收。

本规范完成仅表示 CFG 构建和异常控制流设计完成，不代表实际 CFG Builder 已经实现。