# JRX-M4-012：Java Source Recovery 测试与验收规范

- **规范编号**：JRX-M4-012
- **规范名称**：Java Source Recovery 测试与验收规范
- **所属系列**：JRX-M4 — Java Source Recovery
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：JRX-M1、JRX-M2、JRX-M3、JRX-M4-001 至 JRX-M4-011

---

## 1. 目的

建立 Classveil Java Source Recovery 的统一测试和工程验收体系。

本规范重点解决：

1. 如何验证 Java 源码恢复算法的正确性。
2. 如何验证 Expression、Statement、Control Flow、Exception 和 Variable Recovery。
3. 如何验证 Java AST 的结构完整性。
4. 如何验证生成源码的语法和语义。
5. 如何评价源码保真度和质量。
6. 如何建立独立、可复现的测试样本。
7. 如何通过差分测试发现反编译错误。
8. 如何建立回归测试体系。
9. 如何验证大规模 Class/JAR 输入。
10. 如何确定 M4 的最终工程验收条件。

本规范定义测试和验收要求，不代表相关功能已经完成实现或通过测试。

## 2. 测试体系定位

### 2.1 测试范围

M4 测试覆盖以下规范：

| 编号 | 规范 | 测试重点 |
|---|---|---|
| M4-001 | Source Recovery 总体架构 | 边界与流程 |
| M4-002 | Java Semantic Model | 语义模型 |
| M4-003 | Expression Recovery | 表达式 |
| M4-004 | Statement Recovery | 语句 |
| M4-005 | Structured Control Flow | 控制流 |
| M4-006 | Exception Structure | 异常结构 |
| M4-007 | Variable & Scope | 变量与作用域 |
| M4-008 | Java AST Construction | AST |
| M4-009 | Java Source Generation | 源码生成 |
| M4-010 | Quality Assessment | 质量评价 |
| M4-011 | Recovery Orchestration | 恢复编排 |
| M4-012 | Testing & Acceptance | 测试与验收 |

### 2.2 测试架构

```mermaid
flowchart TD
    A["Test Corpus"] --> B["Class File Inputs"]
    B --> C["M1/M2/M3 Validation"]
    C --> D["M4 Recovery Pipeline"]
    D --> E["Java AST"]
    E --> F["Source Generation"]
    F --> G["Generated Source"]
    G --> H["Validation"]
    H --> I["Quality Assessment"]
    I --> J["Test Report"]
    J --> K["Regression Corpus"]
```

### 2.3 测试目标

M4 测试不仅验证代码是否运行，还必须验证：

- 恢复结果是否符合 Java 语言语义。
- 恢复结果是否保持原始字节码行为。
- 恢复结果是否存在结构遗漏。
- 质量评价是否准确反映实际问题。
- 不支持的场景是否正确标记。
- 错误和不确定性是否能够追踪。

## 3. 测试原则

### 3.1 Specification-driven

测试用例必须关联对应规范和验收要求。

### 3.2 Semantic-first

语义正确性是最高优先级。

### 3.3 Layer-isolated

M4 测试不得重复验证 M1、M2、M3 已有的基础实现细节，但必须验证跨层集成契约。

### 3.4 Evidence-based

测试结论必须有可追踪证据。

### 3.5 Deterministic

相同输入、配置和版本应得到一致结果。

### 3.6 Failure-visible

Unsupported、Unknown、Partial 和 Failed 必须被明确识别。

### 3.7 No False Pass

不能仅凭源码生成成功或编译通过就判定反编译正确。

### 3.8 Reproducible

测试必须保留输入、配置、工具版本和结果摘要。

## 4. 测试分层

### 4.1 测试层次

| 层级 | 测试类型 | 目标 |
|---|---|---|
| T1 | Unit Test | 单个恢复算法和数据结构 |
| T2 | Component Test | 单个 M4 子系统 |
| T3 | Integration Test | M4 子系统之间的集成 |
| T4 | Pipeline Test | 完整恢复流水线 |
| T5 | Differential Test | 不同实现结果对照 |
| T6 | Regression Test | 历史缺陷防复发 |
| T7 | Fuzz Test | 非预期输入与边界 |
| T8 | Property-based Test | 不变量与性质验证 |
| T9 | Performance Test | 性能与资源 |
| T10 | End-to-End Test | Desktop/CLI 完整工作流 |

### 4.2 Unit Test

重点覆盖：

- Semantic Model。
- Expression Node。
- Statement Node。
- Region Model。
- Exception Region。
- Variable Identity。
- Scope。
- AST Node。
- Source Writer。
- Source Map。
- Quality Score。
- Recovery Result。

### 4.3 Component Test

按组件分别测试：

- Expression Recovery Engine。
- Statement Recovery Engine。
- Control Flow Recovery Engine。
- Exception Recovery Engine。
- Variable & Scope Recovery Engine。
- AST Construction Engine。
- Source Generation Engine。
- Quality Assessment Engine。
- Recovery Orchestrator。

### 4.4 Integration Test

重点验证：

- IR 到 Expression。
- Expression 到 Statement。
- Statement 到 Control Flow。
- CFG 到 Structured Region。
- Exception CFG 到 Try/Catch/Finally。
- SSA 到 Variable。
- Semantic Model 到 AST。
- AST 到 Source。
- Source Map 到 Bytecode。
- Recovery Result 到 Quality Assessment。

### 4.5 Pipeline Test

从 Class 文件输入开始，完整执行：

1. M1 Class Parsing。
2. M2 JVM Semantic Analysis。
3. M3 IR & Analysis。
4. M4 Source Recovery。
5. AST Construction。
6. Source Generation。
7. Quality Assessment。
8. Artifact Publication。

Pipeline Test 必须使用真实 Class 文件，不得仅通过手工构造的 AST 代替。

## 5. Test Corpus

### 5.1 目标

建立稳定、可版本化、可复现的 Java Class 测试样本库。

### 5.2 测试样本来源

| 来源 | 用途 |
|---|---|
| 自建 Java 样本 | 基础语义覆盖 |
| 编译器生成样本 | 编译器模式识别 |
| 开源项目 Class | 真实场景 |
| 历史缺陷样本 | Regression |
| 手工构造 Class | 边界和异常场景 |
| 差分工具输出 | 对照分析 |

### 5.3 样本分类

```text
test-corpus/
├── language-basics/
├── expressions/
├── statements/
├── control-flow/
├── exceptions/
├── variables/
├── types/
├── generics/
├── annotations/
├── lambdas/
├── inner-classes/
├── enums/
├── records/
├── interfaces/
├── constructors/
├── initializers/
├── synthetic-methods/
├── compiler-patterns/
├── malformed-inputs/
├── unsupported-inputs/
├── regression/
└── real-world/
```

### 5.4 样本元数据

```rust
pub struct TestCorpusEntry {
    pub sample_id: String,
    pub source_language_version: Option<JavaLanguageVersion>,
    pub compiler_vendor: Option<String>,
    pub compiler_version: Option<String>,
    pub class_hash: String,
    pub source_hash: Option<String>,
    pub category: String,
    pub expected_features: Vec<String>,
    pub expected_limitations: Vec<String>,
    pub regression_issue: Option<String>,
}
```

### 5.5 样本真实性要求

- 测试源码和 Class 文件必须对应。
- 记录编译器和编译选项。
- 记录 Java 版本。
- 记录 Class 文件 SHA-256。
- 修改样本时生成新版本。
- 不允许静默替换历史样本。
- 商业或第三方项目样本必须满足许可证要求。

### 5.6 原始源码保护

如果样本包含原始源码：

- 原始源码作为测试 Oracle。
- 不得作为正常反编译输入。
- 必须与 Class 文件独立保存。
- 仅测试验证阶段可访问。

## 6. Expression Recovery 测试

### 6.1 测试范围

覆盖：

- Literal。
- Variable Reference。
- Field Access。
- Array Access。
- Method Invocation。
- Constructor Invocation。
- Unary Expression。
- Binary Expression。
- Conditional Expression。
- Assignment。
- Cast。
- Instanceof。
- Lambda。
- Method Reference。
- Array Creation。
- New Object。
- String Concatenation。

### 6.2 运算符测试

必须覆盖：

- 算术运算符。
- 比较运算符。
- 位运算符。
- 移位运算符。
- 逻辑运算符。
- 自增、自减。
- 复合赋值。
- 三元运算符。
- 短路 AND/OR。

### 6.3 语义测试

重点验证：

- 优先级。
- 结合性。
- 操作数顺序。
- 副作用顺序。
- 方法调用次数。
- 短路求值。
- 类型提升。
- 强制类型转换。
- 数值溢出行为。
- Null 相关行为。
- 异常发生顺序。

### 6.4 关键测试用例

| 编号 | 场景 | 预期 |
|---|---|---|
| EX-001 | 嵌套算术 | 优先级正确 |
| EX-002 | 混合整数类型 | 类型提升正确 |
| EX-003 | 前置自增 | 副作用顺序正确 |
| EX-004 | 后置自增 | 返回旧值语义正确 |
| EX-005 | 短路 AND | 右侧条件按需执行 |
| EX-006 | 短路 OR | 右侧条件按需执行 |
| EX-007 | 三元表达式 | 分支结果正确 |
| EX-008 | 复杂方法调用 | 调用次数和顺序正确 |
| EX-009 | 数组访问 | 索引和异常语义正确 |
| EX-010 | Lambda | 参数和捕获关系正确 |
| EX-011 | Method Reference | 引用目标正确 |
| EX-012 | String Concatenation | 拼接语义正确 |

### 6.5 通过条件

不能仅比较生成源码文本。

必须验证表达式语义模型与原始 IR 的对应关系。

## 7. Statement Recovery 测试

### 7.1 覆盖范围

- Block。
- Expression Statement。
- Variable Declaration。
- If。
- Switch。
- While。
- Do-While。
- For。
- Enhanced For。
- Return。
- Throw。
- Break。
- Continue。
- Synchronized。
- Assert。
- Empty Statement。
- Labeled Statement。

### 7.2 关键测试

| 编号 | 场景 | 预期 |
|---|---|---|
| ST-001 | 多语句顺序 | 执行顺序不变 |
| ST-002 | 变量声明 | 声明位置合理 |
| ST-003 | 多分支 If | 分支条件完整 |
| ST-004 | 嵌套 Block | 作用域正确 |
| ST-005 | Return | 返回路径正确 |
| ST-006 | Throw | 异常抛出正确 |
| ST-007 | Break | 目标结构正确 |
| ST-008 | Continue | 目标循环正确 |
| ST-009 | Synchronized | 同步结构保持 |
| ST-010 | Assert | 断言条件正确 |

## 8. Control Flow Recovery 测试

### 8.1 测试范围

- Sequence。
- If/IfElse。
- Nested If。
- Short-circuit Conditions。
- Switch。
- Switch Fall-through。
- Switch Expression。
- While。
- Do-While。
- For。
- Enhanced For。
- Nested Loop。
- Break/Continue。
- Label。
- Irreducible CFG。

### 8.2 结构验证

每个结构化控制流结果必须验证：

1. CFG Block Coverage。
2. Edge Coverage。
3. Branch Condition Mapping。
4. Loop Entry。
5. Loop Exit。
6. Break Target。
7. Continue Target。
8. Nested Region。
9. Exceptional Edge Preservation。
10. Region Consistency。

### 8.3 不可约 CFG

对于 Irreducible CFG：

- 不得强制生成错误的结构化循环。
- 应允许保留标签或部分结构。
- 应正确标记 Unsupported 或 Partial。
- 必须保留原始 CFG 对应关系。

### 8.4 关键测试矩阵

| 编号 | 场景 | 预期 |
|---|---|---|
| CF-001 | 简单 If | 正确恢复 |
| CF-002 | If/Else | 分支完整 |
| CF-003 | 嵌套 If | 层级正确 |
| CF-004 | 短路条件 | 求值顺序正确 |
| CF-005 | Switch | Case 映射正确 |
| CF-006 | Fall-through | 不丢失贯穿语义 |
| CF-007 | While | 循环条件正确 |
| CF-008 | Do-While | 先执行后判断 |
| CF-009 | For | 初始化、条件、更新顺序正确 |
| CF-010 | Nested Loop | 嵌套关系正确 |
| CF-011 | Break | 退出目标正确 |
| CF-012 | Continue | 更新路径正确 |
| CF-013 | Irreducible CFG | 不虚构结构 |
| CF-014 | Switch Expression | 结果合并正确 |

## 9. Exception Recovery 测试

### 9.1 测试范围

- Try/Catch。
- Multi-Catch。
- Nested Try。
- Finally。
- Try-With-Resources。
- Suppressed Exception。
- Rethrow。
- Synchronized Cleanup。
- Multiple Handlers。
- Catch-all Handler。

### 9.2 关键测试场景

| 编号 | 场景 | 预期 |
|---|---|---|
| EXC-001 | 单 Catch | Handler 正确 |
| EXC-002 | 多 Catch | 类型和顺序正确 |
| EXC-003 | 嵌套 Try | Region 正确 |
| EXC-004 | Finally | 正常与异常退出均正确 |
| EXC-005 | TWR | 资源关闭顺序正确 |
| EXC-006 | Suppressed | 主异常和抑制异常正确 |
| EXC-007 | Rethrow | 异常对象语义正确 |
| EXC-008 | Synchronized | Monitor 释放正确 |
| EXC-009 | 多 Handler | Handler 顺序保持 |
| EXC-010 | Catch-all | 不误判为 Finally |

### 9.3 异常路径验证

必须同时验证：

- 正常退出路径。
- 异常退出路径。
- Handler 输入 Frame。
- Locals 传播。
- 异常对象身份。
- 异常重抛。
- 清理逻辑执行顺序。

### 9.4 重点约束

不能只检查生成源码是否包含 try/finally。

必须检查异常语义与 M1/M2/M3 的既有分析结果一致。

## 10. Variable & Scope Recovery 测试

### 10.1 测试范围

- this。
- 参数。
- 局部变量。
- Catch Parameter。
- Resource Variable。
- Loop Variable。
- Lambda Parameter。
- Captured Variable。
- Synthetic Variable。
- Shadowing。
- Variable Scope。
- Variable Lifetime。

### 10.2 测试场景

| 编号 | 场景 | 预期 |
|---|---|---|
| VR-001 | 参数恢复 | 参数类型和顺序正确 |
| VR-002 | LocalVariableTable 存在 | 元数据正确使用 |
| VR-003 | LocalVariableTable 缺失 | 不伪造原始名称 |
| VR-004 | 变量 Shadowing | 作用域区分正确 |
| VR-005 | SSA Phi 合并 | 变量合并正确 |
| VR-006 | 循环变量 | 生命周期正确 |
| VR-007 | Catch Parameter | Handler 绑定正确 |
| VR-008 | Resource Variable | TWR 作用域正确 |
| VR-009 | Lambda Capture | 捕获关系正确 |
| VR-010 | effectively-final | 不错误添加 final |

### 10.3 命名验证

测试必须区分：

- Original。
- Debug Metadata。
- Inferred。
- Synthetic。
- Unknown。

不得将推断名称当作原始源码名称。

## 11. Java AST Construction 测试

### 11.1 节点覆盖

至少覆盖：

- CompilationUnit。
- PackageDeclaration。
- ImportDeclaration。
- TypeDeclaration。
- FieldDeclaration。
- MethodDeclaration。
- ConstructorDeclaration。
- Initializer。
- Parameter。
- Block。
- Statement。
- Expression。
- Annotation。
- TypeReference。

### 11.2 AST 不变量

必须验证：

1. 节点 ID 唯一。
2. 父子关系一致。
3. 节点类型合法。
4. 必需子节点存在。
5. 子节点顺序稳定。
6. 不存在非法循环引用。
7. Source Provenance 合法。
8. Recovery Status 完整。
9. Unknown 节点显式标记。
10. Unsupported 节点不被静默删除。

### 11.3 AST Validation

AST Validator 必须区分：

- Structural Invalid。
- Semantic Inconsistency。
- Incomplete。
- Unsupported。
- Valid。

不能将不完整 AST 标记为完整有效 AST。

## 12. Java Source Generation 测试

### 12.1 测试目标

验证 M4-009 的 AST 到 Java 源码生成能力。

### 12.2 语法覆盖

覆盖目标 Java 版本支持的：

- Type Declaration。
- Generic Type。
- Annotation。
- Enum。
- Record。
- Lambda。
- Method Reference。
- Switch Expression。
- Try-With-Resources。
- Pattern Matching。
- Text Block。
- 各种声明与语句。

### 12.3 输出验证

必须验证：

- UTF-8 编码。
- LF 换行策略。
- 格式一致性。
- 括号完整性。
- Import 正确性。
- 类型引用正确性。
- 声明顺序稳定。
- Source Map 有效。
- Diagnostic Placeholder 正确标记。

### 12.4 编译验证

允许使用外部 Java 编译器验证生成结果。

编译器不是 Classveil Core Engine 运行时依赖。

测试环境应明确记录：

- 编译器名称。
- 编译器版本。
- Java 语言版本。
- Classpath。
- Module Path。
- 编译参数。

编译失败必须分类：

- Generated Syntax Error。
- Type Error。
- Missing Dependency。
- Target Version Mismatch。
- Environment Failure。
- Diagnostic Placeholder。

### 12.5 编译验证约束

编译通过不等于语义正确。

编译失败也不必然代表反编译错误。

## 13. Quality Assessment 测试

### 13.1 测试目标

验证 M4-010 的多维度评价模型。

### 13.2 测试维度

- Semantic Correctness。
- Structural Completeness。
- Source Fidelity。
- Type Correctness。
- Control Flow Correctness。
- Exception Correctness。
- Readability。
- Compilability。
- Provenance Traceability。
- Recovery Confidence。

### 13.3 关键测试

| 编号 | 输入条件 | 预期评价 |
|---|---|---|
| QA-001 | 语义正确、变量名缺失 | 语义通过、命名质量降低 |
| QA-002 | 可编译、控制流错误 | Semantic Gate 不通过 |
| QA-003 | 第三方依赖缺失 | DependencyMissing |
| QA-004 | 原始源码缺失 | Source Text Fidelity 不可验证 |
| QA-005 | Source Map 缺失 | Traceability 降低 |
| QA-006 | 部分 AST | Structural Completeness 降低 |
| QA-007 | Unknown Type | 不得标记 Verified |
| QA-008 | Unsupported Opcode | Unsupported 明确显示 |
| QA-009 | 明确语义错误 | 不允许高分抵消 |
| QA-010 | 规则版本变化 | 评价结果可区分 |
| QA-011 | 不可评价维度 | None 正确处理 |
| QA-012 | 多层级聚合 | 局部问题不被掩盖 |

### 13.4 评价确定性

相同输入和评分规则必须产生相同评分。

评价报告必须能够定位到具体方法、AST 节点和字节码来源。

## 14. Recovery Orchestration 测试

### 14.1 测试目标

验证 M4-011 的完整恢复编排机制。

### 14.2 重点测试

| 编号 | 场景 | 预期 |
|---|---|---|
| OR-001 | 单 Method | 恢复流程完整 |
| OR-002 | 单 Class | 成员组织正确 |
| OR-003 | 多 Class | 独立任务正确 |
| OR-004 | 单方法失败 | 其他方法继续 |
| OR-005 | 多方法并行 | 结果确定 |
| OR-006 | 取消任务 | 停止新任务调度 |
| OR-007 | 资源超限 | 状态正确 |
| OR-008 | 增量恢复 | 缓存正确失效 |
| OR-009 | Artifact 写入失败 | 发布状态正确 |
| OR-010 | Quality Assessment 失败 | 恢复结果仍可保留 |
| OR-011 | Class 解析失败 | 其他独立 Class 继续 |
| OR-012 | Compilation Unit 冲突 | 冲突可诊断 |

### 14.3 串行与并行一致性

同一测试集分别执行：

- 串行模式。
- 多任务并行模式。

比较：

- 恢复状态。
- AST 结构。
- Source Artifact 内容。
- 质量评价结果。
- 诊断集合。

允许 Task ID、时间戳和运行时日志不同，不允许语义结果不同。

## 15. Differential Testing

### 15.1 目标

通过独立反编译工具对照，发现 Classveil 的恢复差异。

### 15.2 对照工具

可以在独立测试环境使用：

- CFR。
- Vineflower。
- Procyon。
- JD-Core。
- 其他符合测试许可的反编译工具。

这些工具仅用于测试对照，不成为 Classveil 正式运行时依赖。

### 15.3 对照原则

不同反编译器可能生成不同但语义等价的源码。

因此不能直接使用源码文本相等作为通过标准。

### 15.4 比较层次

| 层次 | 比较内容 |
|---|---|
| D1 | Class 和成员结构 |
| D2 | Method Signature |
| D3 | AST Structure |
| D4 | Control Flow |
| D5 | Expression Semantics |
| D6 | Exception Semantics |
| D7 | Compilation |
| D8 | 可验证的行为一致性 |

### 15.5 差异分类

- Equivalent Difference。
- Structural Difference。
- Semantic Difference。
- Unsupported Difference。
- Unknown Difference。

### 15.6 结果处理

差异必须进入人工复核或自动语义验证流程。

不得将多数工具的输出直接视为正确答案。

## 16. Semantic Equivalence Testing

### 16.1 目标

验证生成源码编译后的行为是否与原始 Class 行为保持一致。

### 16.2 测试边界

语义等价测试属于独立测试环境。

Classveil 正常运行仍保持静态分析，不执行目标程序。

### 16.3 测试流程

```mermaid
flowchart TD
    A["Original Java Source"] --> B["Compile Original"]
    B --> C["Original Class"]
    C --> D["Classveil Decompilation"]
    D --> E["Generated Java Source"]
    E --> F["Compile Generated Source"]
    F --> G["Generated Class"]
    C --> H["Isolated Test Harness"]
    G --> H
    H --> I["Behavior Comparison"]
    I --> J["Equivalence Result"]
```

### 16.4 比较内容

- 返回值。
- 异常类型。
- 异常传播。
- 字段状态。
- 静态状态。
- 可观察副作用。
- 方法调用顺序。
- 资源释放行为。

### 16.5 测试隔离

- 只对专门构造的测试样本执行。
- 不自动执行用户输入的任意 Class。
- 不将该机制放入正常反编译任务。
- 测试样本必须经过安全审查。
- 外部进程和资源使用必须受控。

### 16.6 等价性限制

测试只能证明指定输入和执行路径下的行为一致。

不能仅凭有限测试证明所有输入上的程序完全等价。

因此测试报告必须区分：

- Tested Equivalent。
- Partially Tested。
- Not Tested。
- Difference Detected。

## 17. Property-based Testing

### 17.1 目标

验证恢复模型和算法的不变量。

### 17.2 属性测试

至少包括：

1. AST 节点 ID 唯一。
2. Source Span 不越界。
3. Source Map 映射合法。
4. Region 不存在非法父子循环。
5. Break/Continue 目标存在。
6. Exception Handler 顺序稳定。
7. 变量作用域关系一致。
8. Import 不产生重复冲突。
9. 相同配置生成相同源码。
10. Quality Score 不超出范围。
11. Unknown 不转化为 Verified。
12. Partial 不转化为 Complete。

### 17.3 随机生成策略

可以生成：

- Java 表达式。
- 控制流结构。
- 嵌套异常结构。
- 变量作用域。
- 方法调用关系。
- 类型组合。

通过 Java 编译器生成合法 Class 文件，再进入 Classveil 测试流水线。

## 18. Fuzz Testing

### 18.1 测试目标

发现异常输入下的崩溃、死循环、资源失控和错误状态。

### 18.2 Fuzz 输入

- Class 文件。
- Method Code。
- ExceptionTable。
- Attribute。
- Signature。
- Annotation。
- Method Descriptor。
- 泛型结构。
- 不完整的 Class 输入。

### 18.3 Fuzz 重点

- AST 构建深度。
- 递归表达式。
- 极端控制流。
- 极端异常嵌套。
- 大量变量和作用域。
- 超长方法。
- 超大常量池。
- 超大字符串。
- 非法类型结构。

### 18.4 安全要求

- 不执行目标程序。
- 不允许无限内存增长。
- 必须支持超时和取消。
- 发现崩溃必须保留最小复现样本。
- Fuzz 失败必须能够转换为 Regression Case。

## 19. Performance Testing

### 19.1 性能目标

验证 M4 在不同规模输入下的处理能力。

### 19.2 测试场景

| 场景 | 测试重点 |
|---|---|
| 小型 Class | 单方法延迟 |
| 中型 Class | 多方法调度 |
| 大型 Class | 长方法和复杂控制流 |
| 小型 JAR | 基本批量处理 |
| 大型 JAR | 吞吐量 |
| 深度嵌套结构 | 栈深度和内存 |
| 大量异常 Handler | CFG 和异常恢复 |
| 大量 Lambda | 语义恢复与 AST |
| 并行任务 | CPU 和内存利用率 |
| 增量任务 | 缓存命中和失效 |

### 19.3 性能指标

- Class Parse Time。
- Method Analysis Time。
- Method Recovery Time。
- AST Construction Time。
- Source Generation Time。
- Quality Assessment Time。
- Total Recovery Time。
- Peak Memory。
- Artifact Size。
- Parallel Throughput。

### 19.4 性能验收

性能阈值应在工程实施阶段根据目标硬件和测试集确定。

本规范不预设未经基准测试的固定耗时承诺。

## 20. Regression Testing

### 20.1 目标

确保历史缺陷不会在后续引擎演进中重新出现。

### 20.2 缺陷记录

每个修复必须关联：

- Issue ID。
- 缺陷描述。
- 原始 Class 样本。
- 复现配置。
- 预期结果。
- 修复版本。
- Regression Test ID。

### 20.3 回归测试集

```text
regression/
├── expression/
├── statement/
├── control-flow/
├── exception/
├── variable/
├── ast/
├── source-generation/
├── quality/
├── orchestration/
└── cross-layer/
```

### 20.4 回归约束

- 修复缺陷必须新增回归用例。
- 历史样本不可随意删除。
- 测试预期变化必须有明确原因。
- 引擎升级必须运行完整回归集。
- 关键语义错误必须保留长期回归测试。

## 21. Cross-Version Compatibility Testing

### 21.1 目标

验证不同 Java Class 文件版本和 Java Language Version 的支持能力。

### 21.2 测试范围

覆盖项目实际支持的：

- Class File Version。
- Java Language Version。
- 新增语法。
- 新增 Bytecode。
- 新增 Attribute。
- 新增类型和控制流结构。

### 21.3 版本矩阵

每个测试样本必须记录：

- Class File Major Version。
- Java Language Version。
- 编译器版本。
- 编译器参数。
- Classveil Engine Version。

### 21.4 不支持版本

对于不支持的 Class File Version：

- 明确拒绝或限制处理。
- 输出可理解的诊断。
- 不得静默按旧版本解释。
- 不得输出伪造的完整源码。

## 22. Test Automation 与 CI

### 22.1 自动化层次

| 流水线 | 内容 |
|---|---|
| PR | Unit、Component、基础 Integration |
| Main | 全量 Integration、Regression |
| Nightly | Differential、Fuzz、Performance |
| Release Candidate | 完整 Pipeline、Compatibility、E2E |

### 22.2 CI 门禁

必须满足：

- Rust 编译成功。
- 静态检查通过。
- Unit Test 通过。
- Component Test 通过。
- 关键 Integration Test 通过。
- 核心 Regression Test 通过。
- 无未处理的 Critical Issue。
- 无已知阻断性语义错误。

### 22.3 测试结果保存

每次 CI 必须保存：

- Commit Hash。
- Toolchain Version。
- Dependency Lock。
- Test Corpus Version。
- Test Configuration。
- Test Result。
- Failure Logs。
- Performance Metrics。

### 22.4 不允许

- 通过跳过测试掩盖失败。
- 将 Flaky Test 当作通过。
- 修改历史预期值而不记录原因。
- 将测试编译成功等同于源码语义正确。

## 23. Test Report

### 23.1 报告结构

```markdown
# Classveil M4 Test Report

## Environment

- Engine Version:
- Rust Toolchain:
- Java Test Version:
- Test Corpus Version:

## Test Summary

- Total:
- Passed:
- Failed:
- Skipped:
- Unsupported:

## Functional Coverage

- Expression:
- Statement:
- Control Flow:
- Exception:
- Variable & Scope:
- AST:
- Source Generation:
- Quality Assessment:
- Orchestration:

## Semantic Validation

- Verified:
- Partial:
- Unknown:
- Incorrect:

## Regression

- Passed:
- Failed:
- New Issues:

## Performance

- Total Duration:
- Peak Memory:
- Throughput:

## Known Limitations

- ...
```

### 23.2 报告约束

测试报告必须保留失败用例。

Unsupported 和 Skipped 必须分别统计。

不能将跳过的测试计入通过率。

## 24. M4 工程验收

### 24.1 验收层次

M4 工程验收分为五个阶段：

1. Architecture Conformance。
2. Functional Acceptance。
3. Semantic Acceptance。
4. Quality Acceptance。
5. Release Readiness。

### 24.2 Architecture Conformance

验证：

- M4 边界清晰。
- 复用 M1/M2/M3。
- 不重复实现底层分析算法。
- AST 和源码生成职责分离。
- Quality Assessment 只读。
- Recovery Orchestrator 位于 Application 层。
- Desktop、CLI、Agent Skill 共用 Application Services。

### 24.3 Functional Acceptance

验证：

- 表达式恢复。
- 语句恢复。
- 控制流恢复。
- 异常恢复。
- 变量与作用域恢复。
- AST 构建。
- 源码生成。
- 质量评价。
- 恢复编排。

### 24.4 Semantic Acceptance

关键语义测试必须通过：

- 操作数顺序。
- 方法调用次数。
- 副作用顺序。
- 短路行为。
- 数值转换。
- 对象初始化。
- 异常路径。
- 循环和分支。
- 资源释放。
- 同步语义。

### 24.5 Quality Acceptance

必须满足：

- 质量评价维度完整。
- 语义错误不会被总分掩盖。
- Unknown 与 Incorrect 分离。
- Partial 和 Unsupported 可见。
- Source Map 可追踪。
- 质量报告可复现。
- 编译验证结果准确。

### 24.6 Release Readiness

必须满足：

- 无已知阻断性缺陷。
- 关键回归测试通过。
- 核心工作流完整。
- 资源限制有效。
- 任务取消有效。
- Artifact 发布可靠。
- 诊断可定位。
- 文档与实现一致。

## 25. M4 验收矩阵

| 验收域 | 关键验收项 | 门槛 |
|---|---|---|
| Architecture | 分层和依赖边界 | 必须通过 |
| Semantic Model | 语义模型一致性 | 必须通过 |
| Expression | 表达式语义 | 关键用例必须通过 |
| Statement | 语句恢复 | 关键用例必须通过 |
| Control Flow | CFG 对应和结构化 | 关键用例必须通过 |
| Exception | 异常路径和清理 | 关键用例必须通过 |
| Variable | 变量身份和作用域 | 关键用例必须通过 |
| AST | AST 不变量 | 必须通过 |
| Source Generation | 语法和映射 | 必须通过 |
| Quality | 多维度评价 | 必须通过 |
| Orchestration | 任务和失败隔离 | 必须通过 |
| Regression | 历史缺陷 | 不得存在未处理阻断项 |
| Performance | 资源和吞吐 | 满足已批准目标 |
| Security | 静态分析边界 | 不执行目标程序 |

## 26. M4 完成定义

### 26.1 规范完成

满足：

- JRX-M4-001 至 JRX-M4-012 全部生成。
- 规范之间没有未解决的重大职责冲突。
- 输入输出契约完整。
- 测试和验收标准明确。

### 26.2 工程实现完成

必须满足：

- 所有计划组件已经实现。
- 核心 API 已集成。
- Desktop/CLI 共用 Application Services。
- 核心恢复流水线可运行。
- 质量报告可生成。
- Artifact 可持久化。

### 26.3 测试完成

必须满足：

- 关键 Unit Test 通过。
- Component Test 通过。
- Integration Test 通过。
- Regression Test 通过。
- 关键 Semantic Test 通过。
- Fuzz 和性能测试达到批准门槛。

### 26.4 工程验收完成

必须满足：

- 所有强制验收项通过。
- 阻断性缺陷关闭。
- 已知限制明确。
- 测试报告归档。
- 版本与实现状态可追踪。

规范生成完成不等于工程实现完成。

## 27. 架构决策记录

### JRX-M4-ADR-111：建立分层测试体系

采用 Unit、Component、Integration、Pipeline、Differential、Regression、Fuzz、Property、Performance 和 E2E 测试。

### JRX-M4-ADR-112：建立独立 Test Corpus

所有关键测试必须基于可复现样本。

### JRX-M4-ADR-113：保留原始源码作为测试 Oracle

原始源码只用于测试验证，不参与正常反编译输入。

### JRX-M4-ADR-114：差分测试不采用文本相等判定

不同反编译结果需要基于结构和语义比较。

### JRX-M4-ADR-115：语义等价测试仅用于隔离测试环境

正常反编译工作流不得执行目标程序。

### JRX-M4-ADR-116：关键语义错误必须建立长期回归用例

防止核心语义缺陷重复出现。

### JRX-M4-ADR-117：编译成功不代表语义正确

编译验证与语义验证分别评价。

### JRX-M4-ADR-118：测试报告必须保留失败和未知状态

不得通过忽略 Unsupported 或 Skipped 提高通过率。

### JRX-M4-ADR-119：性能目标由实测确定

不预设未经验证的性能承诺。

### JRX-M4-ADR-120：规范完成与工程验收分离

架构文档完成不能替代代码实现和测试验收。

---

## 28. 本规范交付物

1. M4 Test Architecture。
2. M4 Test Corpus。
3. Expression Recovery Test Suite。
4. Statement Recovery Test Suite。
5. Control Flow Recovery Test Suite。
6. Exception Recovery Test Suite。
7. Variable & Scope Test Suite。
8. AST Test Suite。
9. Source Generation Test Suite。
10. Quality Assessment Test Suite。
11. Recovery Orchestration Test Suite。
12. Differential Testing Framework。
13. Semantic Equivalence Test Harness。
14. Property-based Test Suite。
15. Fuzz Test Suite。
16. Regression Corpus。
17. Performance Benchmark Suite。
18. CI Quality Gates。
19. M4 Acceptance Matrix。
20. M4 Test Report Template。

---

## 29. M4 系列正式收敛

JRX-M4 Java Source Recovery 规范系列共 12 篇，全部完成规范编制。

| 编号 | 规范名称 | 状态 |
|---|---|---|
| JRX-M4-001 | Java Source Recovery 总体架构规范 | 已完成 |
| JRX-M4-002 | Java Semantic Model 规范 | 已完成 |
| JRX-M4-003 | Expression Recovery 规范 | 已完成 |
| JRX-M4-004 | Statement Recovery 规范 | 已完成 |
| JRX-M4-005 | Structured Control Flow Recovery 规范 | 已完成 |
| JRX-M4-006 | Exception Structure Recovery 规范 | 已完成 |
| JRX-M4-007 | Variable & Scope Recovery 规范 | 已完成 |
| JRX-M4-008 | Java AST Construction 规范 | 已完成 |
| JRX-M4-009 | Java Source Generation 规范 | 已完成 |
| JRX-M4-010 | Source Fidelity & Quality Assessment 规范 | 已完成 |
| JRX-M4-011 | Method/Class Recovery Orchestration 规范 | 已完成 |
| JRX-M4-012 | Java Source Recovery 测试与验收规范 | 已完成 |

**M4 规范编制进度：12/12。**

### 29.1 M4 整体交付能力

完成规范定义的能力包括：

- Java Semantic Model。
- Expression Recovery。
- Statement Recovery。
- Structured Control Flow Recovery。
- Exception Structure Recovery。
- Variable & Scope Recovery。
- Java AST Construction。
- Java Source Generation。
- Source Fidelity Assessment。
- Quality Assessment。
- Method/Class Recovery Orchestration。
- Testing & Acceptance。

### 29.2 M4 与前序系列关系

```mermaid
flowchart TD
    A["M1 Class Foundation"] --> E["M4 Java Source Recovery"]
    B["M2 JVM Semantic Foundation"] --> E
    C["M3 IR & Analysis"] --> E
    E --> F["Java AST"]
    F --> G["Java Source"]
    G --> H["Quality Assessment"]
    H --> I["Recovery Result"]
```

### 29.3 后续工作边界

M4 规范系列到此结束。

不再增加 M4-013 或其他平行架构规范。

后续进入工程实施时，按 JRX-TECH-020 已定义的工程阶段推进，并根据实际实施反馈修订已有规范。

**最终状态说明：本系列 12 篇规范均已完成编制；代码实现、测试执行结果和工程验收状态仍需通过实际工程工作确认。**