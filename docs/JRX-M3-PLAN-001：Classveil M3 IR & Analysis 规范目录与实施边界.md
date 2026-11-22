# JRX-M3-PLAN-001：Classveil M3 IR & Analysis 规范目录与实施边界

## 1. 文档信息

| 属性 | 内容 |
|---|---|
| 文档编号 | JRX-M3-PLAN-001 |
| 文档名称 | Classveil M3 IR & Analysis 规范目录与实施边界 |
| 所属阶段 | M3 — IR & Analysis |
| 产品 | Classveil |
| 状态 | 规划基线 |
| 前置阶段 | M1、M2 |
| 后续阶段 | M4 — Java Source Recovery |

## 2. 阶段目标

M3 建立 Classveil 的中间表示与程序分析基础设施，将 JVM 方法字节码转换为结构化的控制流图和中间表示，并提供 SSA、数据流、类型传播及方法级分析能力。

核心目标：

1. 建立方法级 Control Flow Graph（CFG）。
2. 建立 Basic Block 与 Control Flow Edge 模型。
3. 支持正常控制流和异常控制流。
4. 建立可追溯的非 SSA Method IR。
5. 实现 JVM Stack-based Bytecode 到 Stackless IR 的提升。
6. 建立 Dominator、Post-Dominator 和 Loop Analysis。
7. 建立 SSA、Phi Node 和 Def-Use Chain。
8. 建立可复用的数据流分析框架。
9. 建立基于 JVM Verification Type 的类型传播能力。
10. 建立方法分析编排和统一结果模型。
11. 为 M4 提供稳定的 IR、CFG、SSA 和分析结果接口。

## 3. 架构边界

### 3.1 M3 输入

| 输入 | 来源 | 用途 |
|---|---|---|
| ClassModel | M1 | 类与方法结构 |
| MethodCode | M1 | 方法字节码 |
| Instruction | M1 | 字节码指令 |
| ExceptionTable | M1 | 异常处理表 |
| InstructionSemantic | M2 | 指令静态语义 |
| StackEffect | M2 | 操作数栈变化 |
| FrameState | M2 | 局部变量与操作数栈状态 |
| VerificationType | M2 | JVM 验证类型 |
| SemanticValidationResult | M2 | 语义验证结果 |

### 3.2 M3 输出

| 输出 | 使用方 | 用途 |
|---|---|---|
| ControlFlowGraph | M3/M4 | 控制流结构 |
| BasicBlock | M3/M4 | 基本块结构 |
| ControlFlowEdge | M3/M4 | 控制流关系 |
| MethodIR | M3/M4 | 非 SSA 中间表示 |
| SSAForm | M3/M4 | SSA 中间表示 |
| DefUseGraph | M3/M4 | 定义与使用关系 |
| DominatorTree | M3/M4 | 支配关系 |
| LoopInfo | M3/M4 | 循环结构 |
| DataFlowResult | M3/M4 | 数据流分析结果 |
| TypePropagationResult | M3/M4 | 类型传播结果 |
| MethodAnalysisResult | M4 | 方法分析汇总 |

### 3.3 明确禁止的职责

M3 不负责：

- Java AST 构建。
- Java 变量名恢复。
- Java 表达式和语句结构恢复。
- Java 语法结构重建。
- Java 源码格式化和生成。
- 目标 Java 程序执行。
- 目标方法调用。
- Bootstrap Method 执行。
- 基于 LLM 的代码生成或语义推断。

以上职责属于 M4 或更高层产品能力。

## 4. M3 规范目录

| 编号 | 文档名称 | 核心范围 |
|---|---|---|
| JRX-M3-001 | IR & Analysis 总体架构规范 | 总体架构、依赖关系、输入输出契约 |
| JRX-M3-002 | Control Flow Graph 与 Basic Block 模型规范 | CFG、BasicBlock、Edge、入口出口 |
| JRX-M3-003 | CFG 构建与异常控制流规范 | 分支解析、Switch、异常边、Handler |
| JRX-M3-004 | Dominance 与 Post-Dominance 分析规范 | Dominator、Immediate Dominator、支配树 |
| JRX-M3-005 | Loop Analysis 与自然循环规范 | Back Edge、Natural Loop、循环嵌套 |
| JRX-M3-006 | Method IR 与指令提升规范 | Stackless IR、Bytecode Lifting、来源映射 |
| JRX-M3-007 | SSA 与 Phi Node 规范 | SSA Value、Phi、变量重命名 |
| JRX-M3-008 | Def-Use 与 Use-Def Chain 规范 | 定义使用关系、索引与一致性 |
| JRX-M3-009 | Data Flow Analysis Framework 规范 | Lattice、Transfer、Worklist、固定点 |
| JRX-M3-010 | JVM 类型传播与类型分析规范 | 类型传播、类型合并、未知类型 |
| JRX-M3-011 | Method Analysis Orchestration 与结果模型规范 | 分析流水线、结果、缓存、取消、诊断 |
| JRX-M3-012 | M3 测试与验收规范 | 测试体系、差分、Fuzz、性能和验收 |

**总计：12 篇。**

## 5. 规范依赖顺序

```mermaid
flowchart TD
    M1["M1 Class Foundation"]
    M2["M2 JVM Semantic Foundation"]
    A1["M3-001 总体架构"]
    A2["M3-002 CFG 模型"]
    A3["M3-003 CFG 构建"]
    A4["M3-004 Dominance"]
    A5["M3-005 Loop Analysis"]
    A6["M3-006 Method IR 与 Lifting"]
    A7["M3-007 SSA 与 Phi"]
    A8["M3-008 Def-Use"]
    A9["M3-009 Data Flow"]
    A10["M3-010 Type Propagation"]
    A11["M3-011 Analysis Orchestration"]
    A12["M3-012 Testing & Acceptance"]
    M4["M4 Java Source Recovery"]

    M1 --> A1
    M2 --> A1
    A1 --> A2 --> A3
    A3 --> A4 --> A5
    A3 --> A6
    A4 --> A7
    A6 --> A7 --> A8
    A8 --> A9 --> A10
    A5 --> A11
    A9 --> A11
    A10 --> A11
    A11 --> A12 --> M4
```

## 6. 核心架构约束

### 6.1 复用 M1/M2 模型

M3 必须复用 M1 的字节码模型和 M2 的 JVM 语义模型。

禁止在 M3 中重新定义：

- Class 文件二进制结构。
- Constant Pool。
- Bytecode Instruction。
- JVM Verification Type System。
- Operand Stack。
- Local Variable Frame。
- JVM Frame State。
- Instruction Stack Effect。

M3 可以定义面向分析的适配模型，但不得改变上述模型的语义。

### 6.2 CFG 约束

CFG 以单个 Method 为边界。

必须明确区分：

- Normal Edge。
- Exceptional Edge。
- Entry。
- Exit。
- Basic Block。
- Handler Entry。

异常控制流必须保留异常表与 Handler 关系，不得将异常边简单等同于普通分支。

### 6.3 IR 约束

M3 采用分阶段 IR 设计：

1. Bytecode Source Mapping：保留原始字节码来源。
2. Non-SSA Method IR：建立可追溯的栈无关中间表示。
3. SSA IR：基于 CFG 和支配关系构建 SSA。

所有 IR 节点必须保留原始字节码偏移及来源信息。

字节码提升必须使用 M2 的 StackEffect 和 FrameState，不得依靠简单 Opcode 模式猜测操作数栈行为。

### 6.4 SSA 约束

SSA 必须正确处理：

- Local Variable 定义与使用。
- Operand Stack Value 提升后的数据依赖。
- Phi Node。
- 多前驱合并。
- 异常控制流。
- Handler Entry。
- 不可达代码。
- 未知或不完整语义。

不得将异常路径排除在 SSA 一致性设计之外。

### 6.5 分析结果约束

所有分析结果必须显式区分：

- Complete：完整。
- Partial：部分完成。
- Unsupported：不支持。
- Unknown：无法确定。
- Failed：分析失败。

不允许将部分分析结果标记为 Complete，也不允许将 Unsupported 错误报告为 Invalid。

## 7. 推荐 Crate 边界

以下为逻辑模块建议，最终依照 JRX-TECH-003 的 Crate 依赖治理规则确定实际拆分。

| 模块 | 职责 |
|---|---|
| cfg | CFG、BasicBlock、Edge |
| cfg-builder | 控制流图构建 |
| dominance | Dominator 与 Post-Dominator |
| loop-analysis | Loop Analysis |
| ir | Method IR 与 IR 数据模型 |
| ir-lifting | Bytecode-to-IR |
| ssa | SSA 与 Phi |
| def-use | Def-Use Chain |
| dataflow | 通用数据流框架 |
| type-analysis | 类型传播 |
| method-analysis | 方法分析编排 |

不得为了模块数量而过度拆分 Crate。

## 8. M3 交付物

| 交付物 | 最低要求 |
|---|---|
| CFG Model | 完整定义方法级 CFG |
| CFG Builder | 支持分支、Switch 和异常控制流 |
| Dominance Analysis | 支配关系和支配树 |
| Loop Analysis | 自然循环识别 |
| Method IR | 可追溯的非 SSA IR |
| IR Lifting | 使用 M2 语义完成字节码提升 |
| SSA | 支持变量重命名和 Phi |
| Def-Use | 双向定义使用索引 |
| Data Flow Framework | 通用固定点分析框架 |
| Type Propagation | 类型传播与合并 |
| Analysis Orchestration | 统一分析入口和结果 |
| Test Suite | 完整测试与验收记录 |

## 9. M3 验收原则

M3 规范完成不等于代码实现完成。

M3 工程验收必须满足：

1. CFG 能够正确表达目标方法的正常控制流。
2. 异常控制流能够正确关联 Exception Handler。
3. 所有支持的分支目标均可映射至有效基本块。
4. Method IR 能够追溯至原始字节码。
5. Bytecode Lifting 与 M2 Frame State 保持语义一致。
6. Dominator 和 Loop Analysis 通过基准测试。
7. SSA 的 Phi Node 和 Def-Use 关系保持一致。
8. 数据流分析具备确定的收敛与预算控制机制。
9. 类型传播不覆盖或篡改 M2 Verification Type 的定义。
10. Unsupported、Partial 和 Unknown 能够正确表达。
11. 全部规范要求具备自动化测试覆盖。
12. M4 所需的接口契约稳定。

## 10. 规范范围冻结

M3 规范系列固定为 12 篇。

后续发现的局部问题优先通过对应规范的补充章节或 ADR 处理，不随意增加新规范编号。

只有出现跨越多个既定模块、无法归属现有规范的重大架构变化时，才允许重新评估目录。

本规划作为 M3 规范编制基线。