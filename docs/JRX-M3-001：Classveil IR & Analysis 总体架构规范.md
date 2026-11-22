# JRX-M3-001：Classveil IR & Analysis 总体架构规范

## 1. 文档信息

| 属性 | 内容 |
|---|---|
| 文档编号 | JRX-M3-001 |
| 文档名称 | IR & Analysis 总体架构规范 |
| 所属产品 | Classveil |
| 所属阶段 | M3 — IR & Analysis |
| 文档版本 | 1.0 |
| 文档状态 | 设计规范 |
| 前置规范 | JRX-M1-001 ～ JRX-M1-009 |
| 前置规范 | JRX-M2-001 ～ JRX-M2-010 |
| 后续规范 | JRX-M3-002 ～ JRX-M3-012 |

---

## 2. 设计目标

### 2.1 建设目标

M3 的目标是建立 Classveil 的中间表示与程序分析基础设施，将 JVM 字节码转换为具有明确控制流、数据依赖和类型语义的中间表示。

M3 应当实现以下能力：

1. 从 JVM 方法字节码构建 Control Flow Graph。
2. 将字节码指令组织为 Basic Block。
3. 正确表示正常控制流和异常控制流。
4. 将 JVM Stack-based 指令提升为 Stackless Method IR。
5. 构建 Dominator Tree 和 Post-Dominator Tree。
6. 识别自然循环及循环嵌套关系。
7. 将 Method IR 转换为 SSA。
8. 建立 Phi Node 和 Def-Use Chain。
9. 提供通用数据流分析框架。
10. 执行基于 JVM Verification Type 的类型传播。
11. 提供统一的方法级分析编排和结果模型。
12. 为 M4 Java Source Recovery 提供稳定的分析结果。

### 2.2 设计原则

| 原则 | 说明 |
|---|---|
| Semantic Consistency | 复用 M2 JVM 静态语义 |
| Traceability | 所有 IR 保留字节码来源 |
| Explicit Control Flow | 正常与异常控制流明确区分 |
| Layered IR | 非 SSA IR 与 SSA IR 分层 |
| Deterministic | 相同输入和配置产生确定性结果 |
| Incremental Extensibility | 支持后续扩展分析能力 |
| Failure Isolation | 单项分析失败不破坏其他分析结果 |
| Bounded Analysis | 所有分析具备预算和取消机制 |
| No Execution | 不执行目标 Java 程序 |

---

## 3. M3 在 Classveil 总体架构中的位置

### 3.1 产品架构位置

M3 位于 Core Engine 内部，处于 JVM Semantic Foundation 与 Java Source Recovery 之间。

```mermaid
flowchart TB
    subgraph Input["Class Input"]
        CF["Class File"]
        BC["Bytecode"]
        EX["Exception Table"]
    end

    subgraph M1["M1 - Class Foundation"]
        CM["Class Model"]
        IM["Instruction Model"]
    end

    subgraph M2["M2 - JVM Semantic Foundation"]
        SEM["Instruction Semantics"]
        FS["Frame State"]
        ST["Stack Effect"]
        VT["Verification Type"]
    end

    subgraph M3["M3 - IR & Analysis"]
        CFG["Control Flow Graph"]
        IR["Method IR"]
        SSA["SSA"]
        DF["Data Flow Analysis"]
        TA["Type Analysis"]
        MA["Method Analysis"]
    end

    subgraph M4["M4 - Java Source Recovery"]
        SR["Semantic Recovery"]
        AST["Java AST"]
        SG["Source Generation"]
    end

    CF --> CM
    BC --> IM
    EX --> CM
    CM --> CFG
    IM --> CFG
    SEM --> IR
    FS --> IR
    ST --> IR
    VT --> TA
    CFG --> IR
    IR --> SSA
    SSA --> DF
    SSA --> TA
    CFG --> MA
    IR --> MA
    DF --> MA
    TA --> MA
    MA --> SR
    SR --> AST
    AST --> SG
```

### 3.2 上下游职责

| 阶段 | 核心职责 | M3 关系 |
|---|---|---|
| M1 | Class 文件解析 | 提供结构化字节码 |
| M2 | JVM 指令静态语义 | 提供栈、局部变量和 Frame 语义 |
| M3 | IR 和程序分析 | 建立控制流与数据流 |
| M4 | Java 语义恢复 | 使用 M3 分析结果恢复 Java 结构 |

M3 不得直接依赖 M4 的 Java AST 或源码生成模型。

---

## 4. M3 总体架构

### 4.1 逻辑组件

M3 由以下逻辑组件组成：

| 组件编号 | 组件 | 职责 |
|---|---|---|
| M3-C01 | CFG Model | 控制流图数据模型 |
| M3-C02 | CFG Builder | 从字节码构建 CFG |
| M3-C03 | Dominance Analyzer | 支配关系分析 |
| M3-C04 | Loop Analyzer | 循环结构分析 |
| M3-C05 | Method IR Model | 非 SSA 中间表示 |
| M3-C06 | IR Lifter | 字节码到 IR 的转换 |
| M3-C07 | SSA Transformer | SSA 转换与 Phi 插入 |
| M3-C08 | Def-Use Analyzer | 定义使用关系分析 |
| M3-C09 | Data Flow Framework | 通用数据流分析框架 |
| M3-C10 | Type Propagation | 类型传播与类型分析 |
| M3-C11 | Analysis Coordinator | 方法分析编排 |
| M3-C12 | Analysis Diagnostics | 分析诊断和结果状态 |

### 4.2 组件架构图

```mermaid
flowchart TB
    INPUT["M1 / M2 Input Models"]

    subgraph CONTROL["Control Flow Layer"]
        CB["CFG Builder"]
        CFG["CFG Model"]
        DOM["Dominance Analyzer"]
        LOOP["Loop Analyzer"]
    end

    subgraph IRL["Intermediate Representation Layer"]
        LIFT["IR Lifter"]
        IR["Method IR"]
        SSA["SSA Transformer"]
        SSAM["SSA IR"]
        DU["Def-Use Analyzer"]
    end

    subgraph ANALYSIS["Analysis Layer"]
        DF["Data Flow Framework"]
        TYPE["Type Propagation"]
    end

    subgraph ORCH["Orchestration Layer"]
        COORD["Analysis Coordinator"]
        DIAG["Diagnostics"]
        RESULT["Method Analysis Result"]
    end

    INPUT --> CB
    INPUT --> LIFT
    CB --> CFG
    CFG --> DOM
    CFG --> LOOP
    CFG --> LIFT
    DOM --> SSA
    LIFT --> IR
    IR --> SSA
    SSA --> SSAM
    SSAM --> DU
    DU --> DF
    DF --> TYPE
    CFG --> COORD
    IR --> COORD
    SSAM --> COORD
    DU --> COORD
    DF --> COORD
    TYPE --> COORD
    COORD --> DIAG
    DIAG --> RESULT
```

### 4.3 组件协作约束

1. CFG Builder 只负责构建控制流结构，不承担 Java 语义恢复。
2. Dominance Analyzer 只负责图论意义上的支配关系。
3. Loop Analyzer 基于 CFG 和 Dominance 结果识别循环。
4. IR Lifter 负责字节码语义到中间表示的转换。
5. SSA Transformer 负责 SSA 形式构建。
6. Def-Use Analyzer 负责建立定义和使用索引。
7. Data Flow Framework 不依赖具体某一种分析算法。
8. Type Propagation 复用 M2 Verification Type 定义。
9. Analysis Coordinator 负责调度和汇总，不重新实现分析算法。
10. Diagnostics 负责统一记录问题和不完整状态。

---

## 5. 核心数据处理流程

### 5.1 方法级分析流程

```mermaid
flowchart TD
    A["Method Input"]
    B["Input Validation"]
    C["CFG Construction"]
    D["CFG Validation"]
    E["Dominance Analysis"]
    F["Loop Analysis"]
    G["Bytecode to Method IR"]
    H["IR Validation"]
    I["SSA Transformation"]
    J["Def-Use Construction"]
    K["Data Flow Analysis"]
    L["Type Propagation"]
    M["Analysis Result Aggregation"]

    A --> B --> C --> D
    D --> E
    D --> G
    E --> F
    E --> I
    F --> M
    G --> H --> I
    I --> J --> K --> L --> M
```

该流程是逻辑依赖关系，不意味着所有步骤必须串行执行。

在满足数据依赖的前提下，Dominance、Loop Analysis 和 IR 构建可以并行执行。

### 5.2 分析阶段输入输出

| 阶段 | 输入 | 输出 |
|---|---|---|
| Input Validation | M1/M2 Models | Validated Method Input |
| CFG Construction | Instructions、ExceptionTable | CFG |
| CFG Validation | CFG | CFG Validation Result |
| Dominance | CFG | DominatorInfo |
| Loop Analysis | CFG、DominatorInfo | LoopInfo |
| IR Lifting | Instructions、M2 Semantic Context、CFG | MethodIR |
| IR Validation | MethodIR、CFG | IR Validation Result |
| SSA Transformation | MethodIR、DominatorInfo | SSAForm |
| Def-Use | SSAForm | DefUseGraph |
| Data Flow | CFG、SSAForm、Analysis Definition | DataFlowResult |
| Type Propagation | SSAForm、VerificationType | TypePropagationResult |
| Result Aggregation | All Results | MethodAnalysisResult |

---

## 6. M3 核心模型体系

### 6.1 模型分层

M3 使用以下模型层次：

| 层级 | 模型 | 主要职责 |
|---|---|---|
| L0 | M1 Bytecode Model | 原始字节码结构 |
| L1 | M2 Semantic Model | JVM 指令与 Frame 语义 |
| L2 | CFG Model | 控制流结构 |
| L3 | Method IR | 非 SSA 中间表示 |
| L4 | SSA IR | 显式定义使用关系 |
| L5 | Analysis Results | 分析结果和推导信息 |

### 6.2 CFG 核心模型

CFG 是方法级控制流表示。

逻辑结构：

```rust
pub struct ControlFlowGraph {
    pub method_id: MethodId,
    pub entry: BasicBlockId,
    pub blocks: Vec<BasicBlock>,
    pub edges: Vec<ControlFlowEdge>,
    pub exits: Vec<BasicBlockId>,
}
```

基本块：

```rust
pub struct BasicBlock {
    pub id: BasicBlockId,
    pub start_offset: BytecodeOffset,
    pub end_offset: BytecodeOffset,
    pub instructions: Vec<InstructionId>,
    pub predecessors: Vec<EdgeId>,
    pub successors: Vec<EdgeId>,
    pub kind: BasicBlockKind,
}
```

边：

```rust
pub struct ControlFlowEdge {
    pub id: EdgeId,
    pub source: BasicBlockId,
    pub target: BasicBlockId,
    pub kind: ControlFlowEdgeKind,
}
```

边类型：

```rust
pub enum ControlFlowEdgeKind {
    FallThrough,
    ConditionalTrue,
    ConditionalFalse,
    Unconditional,
    SwitchCase { key: i32 },
    SwitchDefault,
    Exception {
        handler_index: u16,
        catch_type: Option<ClassTypeId>,
    },
}
```

具体字段、边界规则、异常边粒度和完整模型由 JRX-M3-002、JRX-M3-003 定义。

### 6.3 Method IR 核心模型

Method IR 是栈无关的中间表示。

逻辑结构：

```rust
pub struct MethodIr {
    pub method_id: MethodId,
    pub blocks: Vec<IrBasicBlock>,
    pub entry: IrBlockId,
    pub source_map: SourceMap,
    pub metadata: MethodIrMetadata,
}
```

IR Basic Block：

```rust
pub struct IrBasicBlock {
    pub id: IrBlockId,
    pub instructions: Vec<IrInstruction>,
    pub terminator: IrTerminator,
}
```

IR 指令：

```rust
pub struct IrInstruction {
    pub id: IrInstructionId,
    pub operation: IrOperation,
    pub operands: Vec<IrValueId>,
    pub result: Option<IrValueId>,
    pub source: InstructionSource,
}
```

来源映射：

```rust
pub struct InstructionSource {
    pub bytecode_offset: BytecodeOffset,
    pub instruction_id: InstructionId,
}
```

此处为架构级逻辑模型，具体操作类型、异常语义、值类型和来源映射策略由 JRX-M3-006 定义。

### 6.4 SSA 模型

SSA 是 Method IR 的派生形式。

```rust
pub struct SsaForm {
    pub method_id: MethodId,
    pub blocks: Vec<SsaBlock>,
    pub values: Vec<SsaValue>,
    pub phi_nodes: Vec<PhiNode>,
}
```

SSA Value：

```rust
pub struct SsaValue {
    pub id: SsaValueId,
    pub origin: SsaValueOrigin,
    pub version: u32,
}
```

Phi Node：

```rust
pub struct PhiNode {
    pub result: SsaValueId,
    pub incoming: Vec<PhiIncoming>,
}
```

```rust
pub struct PhiIncoming {
    pub predecessor: IrBlockId,
    pub value: SsaValueId,
}
```

SSA 模型必须保持与 CFG 和异常控制流的一致性。

具体规则由 JRX-M3-007 定义。

---

## 7. JVM Bytecode 与 IR 的语义衔接

### 7.1 转换原则

JVM 使用 Stack-based Execution Model，而 M3 的 Method IR 采用显式值引用模型。

转换过程必须处理：

- Operand Stack 的值产生。
- Operand Stack 的值消费。
- Local Variable 的读取和写入。
- Category 1 与 Category 2。
- 方法调用参数。
- 字段读写。
- 数组操作。
- 分支操作。
- 异常路径。
- 未初始化对象。
- 构造方法调用。
- 多路径 Frame 合并。

### 7.2 M2 模型复用

| M2 模型 | M3 用途 |
|---|---|
| InstructionSemantic | 确定指令操作语义 |
| StackEffect | 确定栈输入输出 |
| OperandStackState | 确定栈状态 |
| LocalVariableState | 确定局部变量状态 |
| FrameState | 确定指令执行前后的抽象状态 |
| VerificationType | 约束值类型 |
| StackMapTable | 提供验证 Frame 参考 |
| SemanticValidationResult | 决定后续分析可信度 |

### 7.3 禁止的转换方式

禁止：

1. 根据 Opcode 名称直接猜测完整操作数语义。
2. 忽略 StackEffect 而直接拼接 IR 操作数。
3. 将 JVM Slot 数量直接当作 IR Value 数量。
4. 将 Category 2 值拆分成两个独立 IR 值。
5. 将所有引用统一转换为无约束 Object 类型。
6. 忽略构造方法中的 Uninitialized Reference。
7. 将异常 Handler 当作普通分支处理。
8. 丢弃 Bytecode Offset。
9. 对未知指令静默生成貌似有效的 IR。

### 7.4 提升失败策略

当指令无法安全提升时：

- 保留原始指令来源。
- 记录具体诊断。
- 标记对应 Block 或 Method IR 的完整性状态。
- 不允许生成伪造的确定性语义。
- 根据失败范围决定是否继续其他独立分析。

---

## 8. 异常控制流架构约束

异常控制流是 M3 的一等架构概念。

### 8.1 设计要求

CFG 必须明确区分：

- 正常控制流边。
- 异常控制流边。

异常边必须保留：

- 异常处理表条目关联。
- Handler 目标。
- Catch Type。
- Protected Range 关联。
- Handler Entry 的异常状态。

### 8.2 Frame State 复用

异常 Handler Entry 的状态必须遵循 M2 的异常 Frame 语义：

1. Handler Operand Stack 包含异常引用。
2. Handler Local Variables 取异常边对应的输入 Frame 状态。
3. 不得使用正常执行后的 Operand Stack。
4. 不得将异常引用与普通控制流值混为一谈。

### 8.3 异常语义的分析边界

M3 不执行异常，也不预测目标程序在运行时一定会抛出何种异常。

M3 只建立基于字节码结构和静态语义的异常控制流表示。

---

## 9. 分析结果与可信度模型

### 9.1 分析状态

统一状态定义：

```rust
pub enum AnalysisStatus {
    Complete,
    Partial,
    Unsupported,
    Unknown,
    Failed,
    Skipped,
}
```

状态含义：

| 状态 | 含义 |
|---|---|
| Complete | 分析在声明范围内完整完成 |
| Partial | 部分结果可用，但存在未完成部分 |
| Unsupported | 输入包含当前实现不支持的语义 |
| Unknown | 当前证据不足以得出结论 |
| Failed | 分析执行发生错误 |
| Skipped | 根据策略未执行分析 |

### 9.2 状态约束

- Complete 不能包含未处理且影响正确性的未知语义。
- Partial 必须记录不完整原因。
- Unsupported 必须记录具体能力边界。
- Unknown 不等同于 Failed。
- Skipped 不等同于 Unsupported。
- Failed 不得伪装成空结果。
- 下游分析必须能够识别上游结果的完整性。

### 9.3 结果模型

```rust
pub struct AnalysisOutcome<T> {
    pub status: AnalysisStatus,
    pub result: Option<T>,
    pub diagnostics: Vec<AnalysisDiagnostic>,
    pub statistics: AnalysisStatistics,
}
```

统一结果模型必须支持：

- 可用结果。
- 分析状态。
- 诊断集合。
- 分析统计信息。
- 结果完整性说明。

---

## 10. 分析预算与资源控制

M3 分析必须遵循 JRX-TECH-007、JRX-TECH-008、JRX-TECH-009 的任务和运行时规范。

### 10.1 预算维度

| 预算 | 控制目标 |
|---|---|
| Instruction Budget | 指令处理数量 |
| Block Budget | 基本块数量 |
| Edge Budget | CFG 边数量 |
| SSA Value Budget | SSA Value 数量 |
| Iteration Budget | 固定点迭代次数 |
| Memory Budget | 分析内存占用 |
| Time Budget | 分析时间 |
| Cancellation | 用户或上层任务取消 |

### 10.2 预算耗尽

预算耗尽时：

1. 停止对应分析任务。
2. 保留已完成且一致的部分结果。
3. 标记 Partial 或相应状态。
4. 记录预算耗尽诊断。
5. 不得将部分结果标记为 Complete。
6. 不得破坏已经发布的不可变分析结果。

### 10.3 确定性

相同输入、相同版本、相同配置及相同预算条件下，分析结果必须保持确定性。

涉及 HashMap、HashSet 等无序结构时，最终对外结果应使用稳定排序或确定性序列化。

---

## 11. Rust Workspace 模块设计

### 11.1 推荐模块

| Crate / Module | 职责 |
|---|---|
| classveil-analysis-cfg | CFG 数据模型 |
| classveil-analysis-cfg-builder | CFG 构建 |
| classveil-analysis-dominance | 支配分析 |
| classveil-analysis-loop | 循环分析 |
| classveil-analysis-ir | Method IR |
| classveil-analysis-lifting | 字节码提升 |
| classveil-analysis-ssa | SSA 转换 |
| classveil-analysis-def-use | Def-Use |
| classveil-analysis-dataflow | 数据流框架 |
| classveil-analysis-types | 类型传播 |
| classveil-analysis-runtime | 方法分析编排与结果 |

以上为逻辑拆分建议，不要求每项独立建立 Crate。

### 11.2 依赖方向

```mermaid
flowchart BT
    BYTECODE["classveil-bytecode"]
    SEMANTIC["classveil-jvm-semantic"]
    CFG["analysis-cfg"]
    IR["analysis-ir"]
    DOM["analysis-dominance"]
    SSA["analysis-ssa"]
    DF["analysis-dataflow"]
    TYPES["analysis-types"]
    RUNTIME["analysis-runtime"]

    CFG --> BYTECODE
    CFG --> SEMANTIC
    IR --> BYTECODE
    IR --> SEMANTIC
    SSA --> CFG
    SSA --> IR
    DOM --> CFG
    DF --> CFG
    DF --> SSA
    TYPES --> SSA
    TYPES --> SEMANTIC
    RUNTIME --> CFG
    RUNTIME --> IR
    RUNTIME --> DOM
    RUNTIME --> SSA
    RUNTIME --> DF
    RUNTIME --> TYPES
```

依赖图中的箭头表示依赖方向：箭头起点依赖箭头终点。

### 11.3 依赖治理要求

1. 所有 M3 模块不得反向依赖 M4。
2. M3 不得直接依赖 Desktop UI。
3. M3 不得直接依赖 CLI。
4. M3 不得直接依赖 SQLite。
5. M3 不得直接依赖文件系统存储实现。
6. M3 不得直接调用外部反编译器。
7. M3 的公共 API 通过受控 Facade 暴露。
8. Crate 拆分必须符合 JRX-TECH-003。

---

## 12. 核心公共 API

### 12.1 方法分析入口

```rust
pub trait MethodAnalyzer {
    fn analyze(
        &self,
        input: MethodAnalysisInput,
        options: AnalysisOptions,
        context: &AnalysisContext,
    ) -> Result<MethodAnalysisResult, AnalysisError>;
}
```

### 12.2 输入模型

```rust
pub struct MethodAnalysisInput {
    pub class_model: Arc<ClassModel>,
    pub method_id: MethodId,
    pub semantic_context: Arc<MethodSemanticContext>,
}
```

输入应引用已有 M1/M2 模型，避免复制完整 Class 和 Semantic 数据。

### 12.3 分析配置

```rust
pub struct AnalysisOptions {
    pub build_cfg: bool,
    pub build_ir: bool,
    pub build_ssa: bool,
    pub analyze_dominance: bool,
    pub analyze_loops: bool,
    pub analyze_def_use: bool,
    pub run_dataflow: bool,
    pub propagate_types: bool,
    pub budget: AnalysisBudget,
}
```

配置项必须经过依赖检查。

例如：

- SSA 依赖 CFG、Method IR 和 Dominance。
- Def-Use 依赖 SSA 或等价的明确数据依赖模型。
- Type Propagation 依赖 IR/SSA 和 M2 类型语义。
- Loop Analysis 依赖 CFG 和 Dominance。

不满足依赖时，应返回明确配置错误或根据策略跳过，不得静默产生空结果。

### 12.4 分析上下文

```rust
pub struct AnalysisContext {
    pub cancellation: CancellationToken,
    pub diagnostics: DiagnosticSink,
    pub budget: AnalysisBudgetTracker,
}
```

具体资源接口复用现有 Task Runtime 和 Resource Runtime，不在 M3 重建取消与预算基础设施。

### 12.5 方法分析结果

```rust
pub struct MethodAnalysisResult {
    pub method_id: MethodId,

    pub cfg: Option<Arc<ControlFlowGraph>>,
    pub ir: Option<Arc<MethodIr>>,
    pub ssa: Option<Arc<SsaForm>>,

    pub dominance: Option<Arc<DominatorInfo>>,
    pub loops: Option<Arc<LoopInfo>>,
    pub def_use: Option<Arc<DefUseGraph>>,

    pub dataflow: Vec<DataFlowResult>,
    pub type_analysis: Option<TypePropagationResult>,

    pub status: AnalysisStatus,
    pub diagnostics: Vec<AnalysisDiagnostic>,
}
```

此为总体接口示意，具体字段、生命周期、错误类型和共享策略由对应规范细化。

---

## 13. 错误与诊断体系

### 13.1 错误分类

| 分类 | 示例 |
|---|---|
| InputError | 方法输入不完整 |
| CFGError | 非法控制流目标 |
| IRLiftingError | 指令无法安全提升 |
| SSAError | SSA 转换失败 |
| DataFlowError | 分析不收敛或预算耗尽 |
| TypeAnalysisError | 类型信息无法可靠传播 |
| ResourceError | 内存或时间预算耗尽 |
| CancellationError | 任务取消 |
| InternalError | 内部一致性错误 |

### 13.2 诊断字段

```rust
pub struct AnalysisDiagnostic {
    pub code: DiagnosticCode,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub method_id: Option<MethodId>,
    pub block_id: Option<BasicBlockId>,
    pub bytecode_offset: Option<BytecodeOffset>,
    pub analysis_stage: AnalysisStage,
}
```

诊断模型应复用项目统一错误和诊断规范，不另行建立平行错误体系。

---

## 14. 与 M4 的接口边界

M3 向 M4 提供：

| M3 输出 | M4 用途 |
|---|---|
| CFG | 分支与循环结构恢复 |
| BasicBlock | Java 语句块分析 |
| DominatorInfo | 控制结构分析 |
| LoopInfo | 循环语义恢复 |
| MethodIR | 表达式与操作语义恢复 |
| SSAForm | 变量和表达式依赖分析 |
| DefUseGraph | 变量读写关系恢复 |
| DataFlowResult | 常量、值和状态分析 |
| TypePropagationResult | 类型推断辅助 |
| SourceMap | 字节码与 IR 来源映射 |

M4 不应重新执行 M3 已经完成的基础分析。

M3 也不得因为 M4 的某种源码结构需求而提前引入 Java AST。

---

## 15. 测试策略

### 15.1 测试层次

| 测试类型 | 目标 |
|---|---|
| Unit Test | 单组件算法正确性 |
| Component Test | 组件之间的数据契约 |
| Integration Test | 完整方法分析流程 |
| Specification Test | JVM 规范语义符合性 |
| Differential Test | 与成熟工具的结构结果对照 |
| Fuzz Test | 非法及边界输入鲁棒性 |
| Regression Test | 历史问题防回归 |
| Performance Test | 性能与资源预算 |

### 15.2 关键测试场景

- 简单顺序方法。
- 条件分支。
- 多分支 Switch。
- 多出口方法。
- 无法到达的代码。
- 循环和嵌套循环。
- 不可约控制流图。
- try-catch。
- 多 Catch Handler。
- finally 相关字节码结构。
- 构造方法。
- Category 2 值。
- Stack 操作复杂指令。
- 方法调用和返回。
- invokedynamic。
- jsr/ret 遗留子程序。
- StackMapTable 不完整或不一致。
- 分析预算耗尽。
- 分析取消。

### 15.3 差分测试原则

CFR、Vineflower、Procyon、ASM、BCEL 等工具可用于测试参考。

这些工具不得成为 Classveil 的正式运行时依赖。

差分测试应比较可验证的结构和语义，不应简单要求 IR 与外部工具内部表示完全一致。

---

## 16. 架构决策记录

| ADR | 决策 |
|---|---|
| JRX-M3-ADR-001 | M3 采用独立的 IR & Analysis 架构层 |
| JRX-M3-ADR-002 | M3 复用 M1/M2 核心语义模型 |
| JRX-M3-ADR-003 | CFG 以 Method 为基本分析边界 |
| JRX-M3-ADR-004 | 正常控制流与异常控制流显式区分 |
| JRX-M3-ADR-005 | 先建立非 SSA Method IR，再构建 SSA |
| JRX-M3-ADR-006 | 所有 IR 必须保留字节码来源映射 |
| JRX-M3-ADR-007 | Bytecode Lifting 必须依赖 M2 StackEffect 和 FrameState |
| JRX-M3-ADR-008 | Dominance 与 Loop Analysis 独立建模 |
| JRX-M3-ADR-009 | SSA 和 Def-Use 独立建模 |
| JRX-M3-ADR-010 | Data Flow 使用可复用的通用分析框架 |
| JRX-M3-ADR-011 | M3 类型传播复用 M2 Verification Type |
| JRX-M3-ADR-012 | 分析状态显式支持 Partial、Unsupported 和 Unknown |
| JRX-M3-ADR-013 | 分析预算复用统一 Task Runtime |
| JRX-M3-ADR-014 | M3 不引入 Java AST 和源码生成职责 |
| JRX-M3-ADR-015 | M3 规范系列固定为 12 篇 |

---

## 17. 验收标准

本规范验收需要满足：

- [ ] M3 组件边界明确。
- [ ] M1/M2 模型复用关系明确。
- [ ] CFG、IR、SSA 分层明确。
- [ ] 正常控制流和异常控制流的职责明确。
- [ ] Bytecode Lifting 语义约束明确。
- [ ] Dominance 和 Loop Analysis 的依赖明确。
- [ ] SSA 和 Def-Use 的依赖明确。
- [ ] Data Flow Framework 的职责明确。
- [ ] 类型传播与 M2 Verification Type 的关系明确。
- [ ] 分析结果状态模型明确。
- [ ] 分析预算与取消机制明确。
- [ ] M4 接口边界明确。
- [ ] 测试和验收原则明确。
- [ ] Rust API 具备后续详细规范化基础。

## 18. 后续规范

下一篇：

**JRX-M3-002《Control Flow Graph 与 Basic Block 模型规范》**

重点定义：

1. ControlFlowGraph 的完整数据模型。
2. BasicBlock 的边界与生命周期。
3. Leader 识别规则。
4. Normal Edge 与 Exceptional Edge。
5. Entry、Exit 和虚拟节点策略。
6. Block、Edge 与 Instruction 的关联。
7. CFG 不变量及 Rust 类型定义。
8. CFG 模型测试与验收。

本规范完成仅表示总体架构设计文档完成，不代表 M3 代码已经实现或工程验收通过。