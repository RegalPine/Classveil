# JRX-M4-010：Source Fidelity & Quality Assessment 规范

- **规范编号**：JRX-M4-010
- **规范名称**：Source Fidelity & Quality Assessment 规范
- **所属系列**：JRX-M4 — Java Source Recovery
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：JRX-M1、JRX-M2、JRX-M3、JRX-M4-001 至 JRX-M4-009

---

## 1. 目的

定义 Classveil 对 Java 反编译结果进行质量评估的统一模型。

反编译质量不能简单等同于：

- 是否成功输出 Java 文件。
- 是否通过 javac 编译。
- 生成代码是否与原始源码文本相似。
- 生成代码是否易于阅读。
- 是否成功恢复全部变量名称。

Classveil 必须分别评估：

1. **Source Fidelity**：生成源码与原始程序结构和语义的保真程度。
2. **Semantic Correctness**：生成源码是否保持原始字节码所表达的行为。
3. **Structural Completeness**：类、方法、语句、控制流和异常结构是否完整。
4. **Readability**：生成源码是否易于理解。
5. **Compilability**：生成源码是否能够在指定环境下编译。
6. **Recoverability**：原始源码信息有多少能够从字节码及相关元数据中恢复。

核心原则：质量评价必须基于可验证证据，不得将未知信息包装为高置信度结果。

## 2. 评价体系定位

### 2.1 架构位置

```mermaid
flowchart TD
    A["M1 Class Model"] --> E["Recovery Evidence"]
    B["M2 JVM Semantic"] --> E
    C["M3 IR & Analysis"] --> E
    D["M4 Java AST"] --> E
    E --> F["Quality Assessment"]
    G["Generated Source"] --> F
    H["Validation Results"] --> F
    F --> I["Quality Dimensions"]
    I --> J["Quality Report"]
    J --> K["Desktop / CLI / Agent Skill"]
```

### 2.2 职责边界

| 组件 | 职责 |
|---|---|
| M4-008 | 构建 Java AST |
| M4-009 | 生成 Java 源码 |
| M4-010 | 评价源码恢复质量 |
| M4-011 | 编排类和方法恢复 |
| M4-012 | 质量评价测试与验收 |

质量评价模块不得重新执行：

- Class 文件解析。
- JVM Frame 分析。
- CFG 构建。
- SSA 构建。
- Java AST 恢复。
- 源码生成。

上述能力通过既有结果和接口提供。

## 3. 质量评价基本原则

### 3.1 多维度评价

不同质量维度独立计算，不能将其混为一个指标。

### 3.2 Evidence-based

每个评价结论必须能够关联证据。

### 3.3 Uncertainty-aware

对于无法确定的内容，必须记录不确定性。

### 3.4 Semantic-first

语义正确性优先于格式美观和代码简洁。

### 3.5 No False Confidence

缺少验证依据不能被解释为验证通过。

### 3.6 Scope-aware

方法级、类级和项目级评价必须明确评价范围。

### 3.7 Reproducible

相同输入、配置和评价规则版本必须产生一致结果。

### 3.8 Non-destructive

质量评价只读，不得修改 AST、IR 或生成源码。

## 4. 质量维度模型

### 4.1 总体维度

| 编号 | 维度 | 英文名称 | 评价重点 |
|---|---|---|---|
| QD-01 | 语义正确性 | Semantic Correctness | 行为是否保持 |
| QD-02 | 结构完整性 | Structural Completeness | 程序结构是否完整 |
| QD-03 | 源码保真度 | Source Fidelity | 原始源码特征恢复程度 |
| QD-04 | 类型正确性 | Type Correctness | 类型与类型转换是否正确 |
| QD-05 | 控制流正确性 | Control Flow Correctness | 分支、循环和跳转是否正确 |
| QD-06 | 异常语义正确性 | Exception Correctness | 异常处理和传播是否正确 |
| QD-07 | 可读性 | Readability | 生成代码是否易于理解 |
| QD-08 | 可编译性 | Compilability | 是否满足目标编译环境 |
| QD-09 | 来源可追踪性 | Provenance Traceability | 能否追踪到字节码来源 |
| QD-10 | 恢复可信度 | Recovery Confidence | 恢复结论有多少证据支持 |

### 4.2 维度独立性

例如：

- 源码可能能够编译，但控制流恢复错误。
- 源码可能语义正确，但变量名称不完整。
- 源码可能结构完整，但泛型信息无法恢复。
- 源码可能高度可读，但与原始字节码存在行为差异。
- 源码可能无法独立编译，但不代表反编译器的语义恢复一定错误，因为第三方依赖可能缺失。

因此，不允许仅凭一个维度判定整体质量。

## 5. 质量评价对象

### 5.1 评价层级

```mermaid
flowchart TD
    A["Project"] --> B["Package"]
    B --> C["Compilation Unit"]
    C --> D["Class / Interface / Enum"]
    D --> E["Field / Method / Constructor"]
    E --> F["Statement / Expression"]
    F --> G["AST Node"]
```

### 5.2 Evaluation Scope

```rust
pub enum EvaluationScope {
    Project,
    Package,
    CompilationUnit,
    Type,
    Member,
    Method,
    AstNode,
}
```

### 5.3 评价粒度

V1 至少支持：

- Method。
- Type。
- Compilation Unit。
- Project。

语句和 AST Node 级评价可作为内部细粒度证据。

### 5.4 聚合原则

上级评价不得简单平均下级得分。

例如，项目级评分必须考虑：

- 方法数量。
- 方法复杂度。
- 未恢复方法。
- 关键方法语义风险。
- Unsupported 结果。
- 各项验证覆盖情况。

必须保留原始明细，避免聚合结果掩盖局部问题。

## 6. Evidence Model

### 6.1 证据定义

Evidence 是支撑某项质量评价的事实、验证结果或分析结果。

### 6.2 证据类别

| 类别 | 来源 | 示例 |
|---|---|---|
| E-01 | Class Evidence | Class 结构、Method Descriptor |
| E-02 | Bytecode Evidence | Opcode、Instruction Offset |
| E-03 | JVM Semantic Evidence | Frame、Stack Effect、Verification Type |
| E-04 | IR Evidence | Operation、Value、Source Mapping |
| E-05 | CFG Evidence | Block、Edge、Loop |
| E-06 | SSA Evidence | Definition、Phi、Def-Use |
| E-07 | AST Evidence | Java AST 节点 |
| E-08 | Generation Evidence | 生成结果、Source Map |
| E-09 | Validation Evidence | Validator 结果 |
| E-10 | Compilation Evidence | 外部编译验证 |
| E-11 | Differential Evidence | 与其他工具的对照结果 |
| E-12 | Regression Evidence | 已知正确性样本 |

### 6.3 Evidence Model

```rust
pub struct QualityEvidence {
    pub evidence_id: EvidenceId,
    pub evidence_type: EvidenceType,
    pub source_ref: EvidenceSourceRef,
    pub scope: EvaluationScope,
    pub reliability: EvidenceReliability,
    pub status: EvidenceStatus,
}
```

### 6.4 证据可靠性

```rust
pub enum EvidenceReliability {
    Verified,
    Strong,
    Moderate,
    Weak,
    Unknown,
}
```

可靠性表示证据自身的可信程度，不等于反编译结果的质量得分。

### 6.5 证据状态

```rust
pub enum EvidenceStatus {
    Available,
    Missing,
    Incomplete,
    Contradictory,
    Unsupported,
}
```

### 6.6 证据约束

- 每个评价结论应关联至少一项证据。
- 证据必须保留来源标识。
- 证据可以支撑多个质量维度。
- 冲突证据不能静默丢弃。
- 缺失证据不得自动视为通过。
- 外部工具输出不得直接作为 Classveil 内部语义事实。

## 7. Semantic Correctness Assessment

### 7.1 评价目标

判断生成源码是否保持原始 Java 程序的可观察语义。

### 7.2 评价内容

| 项目 | 检查内容 |
|---|---|
| SC-01 | 方法调用目标 |
| SC-02 | 参数顺序 |
| SC-03 | 调用次数 |
| SC-04 | 表达式求值顺序 |
| SC-05 | 算术语义 |
| SC-06 | 类型转换 |
| SC-07 | 对象初始化 |
| SC-08 | 字段读写 |
| SC-09 | 数组访问 |
| SC-10 | 返回值 |
| SC-11 | 异常传播 |
| SC-12 | 同步语义 |
| SC-13 | 资源释放 |
| SC-14 | 副作用顺序 |

### 7.3 语义验证方式

采用多种证据组合：

1. M2 JVM Semantic Validation。
2. M3 IR 与 SSA 一致性。
3. M4 AST 结构验证。
4. Bytecode-to-IR 来源追踪。
5. 源码表达式与 IR 语义对应检查。
6. 必要时进行受控测试样本的差分执行。

### 7.4 重要限制

Classveil 默认不执行目标程序。

对照执行只能作为独立测试环境中的验证手段，必须使用隔离的测试样本，不能在正常反编译流程中执行目标 Class。

### 7.5 语义状态

```rust
pub enum SemanticCorrectnessStatus {
    Verified,
    StronglySupported,
    PartiallyVerified,
    Unknown,
    Incorrect,
    Unsupported,
}
```

### 7.6 语义错误处理

发现语义不一致时：

- 记录具体差异。
- 定位相关 AST Node。
- 关联 IR Operation。
- 关联 Bytecode Offset。
- 标记受影响的方法和类。
- 阻止该方法被评为语义验证通过。

不能通过其他维度的高分抵消明确的语义错误。

## 8. Structural Completeness Assessment

### 8.1 评价目标

判断原始字节码中可识别的结构是否被合理恢复。

### 8.2 评价内容

| 项目 | 检查内容 |
|---|---|
| ST-01 | Class Declaration |
| ST-02 | Field Declaration |
| ST-03 | Method Declaration |
| ST-04 | Constructor |
| ST-05 | Initializer |
| ST-06 | Statement Coverage |
| ST-07 | Branch Coverage |
| ST-08 | Loop Coverage |
| ST-09 | Exception Structure |
| ST-10 | Variable Scope |
| ST-11 | Nested Type |
| ST-12 | Lambda / Synthetic Structure |

### 8.3 Coverage Model

定义：

- Expected Elements：依据输入证据应当处理的结构元素。
- Recovered Elements：已成功恢复的元素。
- Unsupported Elements：明确不支持的元素。
- Unknown Elements：无法判断的元素。
- Failed Elements：恢复失败的元素。

基础覆盖率：

\[
Coverage =
\frac{RecoveredElements}
{ExpectedElements}
\]

该指标必须注明 Expected Elements 的构建依据。

### 8.4 Coverage 约束

- 不支持的元素不能算作已恢复。
- 未知元素不能自动算作已恢复。
- 重复生成的节点不能重复计数。
- 无法建立可靠预期集合时，不输出伪精确覆盖率。
- 结构覆盖率不能直接代表语义正确率。

## 9. Source Fidelity Assessment

### 9.1 定义

Source Fidelity 评价生成源码与原始源码特征之间的可恢复程度。

必须区分两种含义：

1. **Source Text Fidelity**：与原始源码文本的相似程度。
2. **Program Structure Fidelity**：与原始程序结构的对应程度。

对于没有原始源码的场景，Source Text Fidelity 通常不可验证。

### 9.2 可恢复信息

| 信息 | 恢复可能性 |
|---|---|
| 类名 | 通常可恢复 |
| 方法名 | 通常可恢复 |
| 字段名 | 通常可恢复 |
| Descriptor 类型 | 可恢复 |
| 参数名称 | 依赖调试元数据 |
| 局部变量名称 | 依赖调试元数据 |
| 泛型信息 | 依赖 Signature |
| Annotation | 依赖属性 |
| 行号 | 依赖 LineNumberTable |
| 局部变量范围 | 依赖 LocalVariableTable |
| 表达式原始写法 | 通常不可精确恢复 |
| 注释 | 通常不可恢复 |
| 空白与格式 | 通常不可恢复 |
| 原始变量命名风格 | 通常不可恢复 |

### 9.3 Fidelity Status

```rust
pub enum SourceFidelityStatus {
    High,
    Moderate,
    Low,
    Unverifiable,
    Unsupported,
}
```

### 9.4 原始源码不可得时的评价策略

不得声称生成源码与原始源码完全一致。

可以评价：

- 可恢复元数据保留率。
- AST 与字节码映射完整度。
- 结构恢复程度。
- 语义验证程度。
- 不确定信息占比。

### 9.5 文本相似度限制

只有同时拥有原始源码和生成源码时，才可计算文本相似度。

文本相似度仅作为辅助指标，不得直接作为反编译质量主指标。

## 10. Type Correctness Assessment

### 10.1 评价内容

- Primitive Type。
- Reference Type。
- Array Type。
- Generic Type。
- Type Variable。
- Wildcard。
- Method Descriptor。
- Return Type。
- Cast。
- Numeric Promotion。
- Method Invocation Compatibility。
- Field Access Compatibility。

### 10.2 类型来源

优先使用：

1. M2 Verification Type。
2. M3 Type Propagation。
3. Method Descriptor。
4. Field Descriptor。
5. Generic Signature。
6. M4 Java Semantic Model。

不得在质量评价阶段重新执行完整类型推断。

### 10.3 类型状态

```rust
pub enum TypeCorrectnessStatus {
    Verified,
    Consistent,
    PartiallyKnown,
    Unknown,
    Inconsistent,
    Unsupported,
}
```

### 10.4 评价约束

未知类型不等于错误类型。

但是未知类型不能被标记为 Verified。

## 11. Control Flow Correctness Assessment

### 11.1 评价目标

判断 Java 结构化控制流是否保持原始 CFG 的控制转移关系。

### 11.2 评价内容

- Branch Target。
- Conditional Branch。
- Switch Case。
- Switch Default。
- Fall-through。
- Loop Entry。
- Loop Exit。
- Break。
- Continue。
- Return。
- Throw。
- Reachability。
- Irreducible CFG。
- Exception Control Flow。

### 11.3 CFG Correspondence

通过 M3 CFG 和 M4 Control Flow Region 建立对应关系。

检查：

- 每个可恢复 CFG Block 是否被结构化覆盖。
- 每条控制流边是否有对应结构。
- 每个 Break/Continue 是否指向正确目标。
- 每个 Loop 是否保持入口和退出条件。
- 不可约控制流是否被明确标记。

### 11.4 状态

```rust
pub enum ControlFlowCorrectnessStatus {
    Verified,
    Consistent,
    Partial,
    Incorrect,
    Unsupported,
}
```

## 12. Exception Correctness Assessment

### 12.1 评价内容

- Try Region。
- Catch Handler。
- Handler Order。
- Multi-Catch。
- Finally。
- Try-With-Resources。
- Suppressed Exception。
- Rethrow。
- Synchronized Cleanup。
- Exception Propagation。

### 12.2 证据来源

复用：

- M1 ExceptionTable。
- M2 Handler Frame。
- M3 Exceptional CFG。
- M3 Exception-aware IR。
- M4-006 Exception Structure Recovery。

### 12.3 约束

不能仅凭生成了 try/catch 结构就认为异常语义正确。

必须验证异常处理范围、顺序和退出路径。

## 13. Readability Assessment

### 13.1 评价目标

衡量生成源码是否适合开发者阅读和进一步分析。

### 13.2 评价维度

| 项目 | 指标 |
|---|---|
| RD-01 | 命名可理解性 |
| RD-02 | 表达式复杂度 |
| RD-03 | 控制流结构化程度 |
| RD-04 | 嵌套深度 |
| RD-05 | 方法长度 |
| RD-06 | 无意义临时变量数量 |
| RD-07 | 重复表达式数量 |
| RD-08 | 格式一致性 |
| RD-09 | 未恢复节点数量 |
| RD-10 | Unsupported 结构数量 |

### 13.3 命名评价

必须区分：

- 原始名称。
- 调试元数据名称。
- 编译器合成名称。
- Classveil 推断名称。

推断名称不能被当作原始名称恢复成功。

### 13.4 可读性约束

可读性优化不得改变程序语义。

不允许为了提高可读性而：

- 合并具有不同执行顺序的表达式。
- 删除副作用。
- 改变短路逻辑。
- 修改异常边界。
- 改变变量生命周期。

### 13.5 可读性评价状态

```rust
pub enum ReadabilityStatus {
    Excellent,
    Good,
    Acceptable,
    Poor,
    Unavailable,
}
```

## 14. Compilability Assessment

### 14.1 评价目标

判断生成源码能否在明确的 Java 编译环境中通过编译。

### 14.2 编译条件

编译验证必须记录：

- Java Language Version。
- Compiler Vendor。
- Compiler Version。
- Classpath。
- Module Path。
- 编译参数。
- 源码文件集合。
- 验证时间。
- 验证结果。

### 14.3 状态

```rust
pub enum CompilabilityStatus {
    Compiled,
    SyntaxValid,
    CompilationFailed,
    DependencyMissing,
    VersionMismatch,
    NotChecked,
    NotApplicable,
}
```

### 14.4 编译失败分类

至少区分：

1. 语法错误。
2. 类型错误。
3. 符号缺失。
4. 依赖缺失。
5. 目标版本不匹配。
6. 模块配置错误。
7. 部分恢复占位文本。
8. 编译环境错误。

### 14.5 约束

Classveil 核心不依赖 JDK。

编译验证是可选外部能力。

缺失第三方依赖不能直接认定反编译器语义恢复错误。

编译通过也不能证明程序行为与原始字节码完全一致。

## 15. Provenance Traceability Assessment

### 15.1 目标

判断生成源码是否能够追踪到原始字节码和分析结果。

### 15.2 评价内容

- AST Node → IR Operation。
- AST Node → SSA Value。
- AST Node → CFG Block。
- AST Node → Bytecode Offset。
- Source Span → AST Node。
- Generated Method → Original Method。
- Generated Class → Original Class。

### 15.3 指标

\[
Traceability =
\frac{MappedGeneratedNodes}
{MappableGeneratedNodes}
\]

对于无法建立映射的节点必须保留原因。

### 15.4 状态

```rust
pub enum TraceabilityStatus {
    Complete,
    High,
    Partial,
    Low,
    Unavailable,
}
```

## 16. Recovery Confidence

### 16.1 定义

Recovery Confidence 衡量某项恢复结论被现有证据支持的程度。

它不等同于机器学习模型概率，也不是语义正确率。

### 16.2 置信度等级

```rust
pub enum RecoveryConfidence {
    Certain,
    High,
    Medium,
    Low,
    Unknown,
}
```

### 16.3 置信度来源

- 字节码结构是否明确。
- JVM 语义是否验证通过。
- CFG 是否完整。
- IR 是否完整。
- 类型是否明确。
- AST 是否验证通过。
- 来源映射是否存在。
- 是否存在相互矛盾的证据。

### 16.4 置信度规则

以下情况必须降低置信度：

- M1 输入不完整。
- M2 验证结果为 Incomplete。
- M3 IR 为 Partial。
- CFG 存在 Unsupported。
- SSA 存在未知定义。
- AST 存在 Approximate 节点。
- 类型推断不确定。
- Exception Recovery 不完整。
- Source Map 缺失。

### 16.5 禁止行为

不得仅因源码能够编译就将 Recovery Confidence 设置为 Certain。

不得将多个弱证据简单相乘或平均后声称得到统计概率。

## 17. Quality Score Model

### 17.1 评分原则

质量评分是辅助排序和定位问题的工具，不是语义正确性的替代品。

### 17.2 评分结构

```rust
pub struct QualityScore {
    pub semantic_correctness: Option<f64>,
    pub structural_completeness: Option<f64>,
    pub source_fidelity: Option<f64>,
    pub type_correctness: Option<f64>,
    pub control_flow_correctness: Option<f64>,
    pub exception_correctness: Option<f64>,
    pub readability: Option<f64>,
    pub compilability: Option<f64>,
    pub provenance_traceability: Option<f64>,
    pub recovery_confidence: Option<f64>,
}
```

各项取值范围为 0–100。

### 17.3 不可评价项

使用 None 表示不可评价。

不能使用 0 代表未知。

不能将不可评价项自动转换为满分。

### 17.4 综合评分

V1 不定义具有普遍意义的统一质量总分。

可以提供可配置的综合评分视图，但必须：

- 显示权重。
- 显示参与评分的维度。
- 显示缺失维度。
- 显示评价范围。
- 显示质量规则版本。
- 保留各维度原始得分。

### 17.5 Semantic Gate

综合评分不能覆盖明确语义错误。

如果发现已验证的 Semantic Incorrect：

- 该方法的语义正确性不得标记通过。
- 综合评价必须显示语义风险。
- 不允许通过高可读性分数抵消语义错误。

## 18. Quality Assessment Result

### 18.1 数据模型

```rust
pub struct QualityAssessmentResult {
    pub assessment_id: AssessmentId,
    pub target: EvaluationTarget,
    pub dimensions: QualityDimensionResults,
    pub score: QualityScore,
    pub overall_status: OverallQualityStatus,
    pub evidence: Vec<QualityEvidence>,
    pub issues: Vec<QualityIssue>,
    pub metadata: AssessmentMetadata,
}
```

### 18.2 总体状态

```rust
pub enum OverallQualityStatus {
    Verified,
    HighQuality,
    Acceptable,
    LowQuality,
    Incomplete,
    Unsupported,
    Failed,
}
```

### 18.3 质量问题

```rust
pub struct QualityIssue {
    pub issue_id: QualityIssueId,
    pub code: QualityIssueCode,
    pub severity: QualityIssueSeverity,
    pub scope: EvaluationScope,
    pub description: String,
    pub evidence_refs: Vec<EvidenceId>,
    pub affected_nodes: Vec<AstNodeId>,
    pub bytecode_offsets: Vec<u32>,
    pub remediation: Option<String>,
}
```

### 18.4 严重程度

```rust
pub enum QualityIssueSeverity {
    Critical,
    High,
    Medium,
    Low,
    Info,
}
```

### 18.5 评价元数据

```rust
pub struct AssessmentMetadata {
    pub ruleset_version: String,
    pub engine_version: String,
    pub assessment_time: Timestamp,
    pub target_language_version: JavaLanguageVersion,
    pub configuration_hash: String,
}
```

## 19. Assessment Pipeline

### 19.1 流程

```mermaid
flowchart TD
    A["Assessment Request"] --> B["Input Validation"]
    B --> C["Evidence Collection"]
    C --> D["Scope Resolution"]
    D --> E["Dimension Evaluation"]
    E --> F["Cross-Dimension Consistency"]
    F --> G["Score Calculation"]
    G --> H["Issue Aggregation"]
    H --> I["Result Validation"]
    I --> J["Quality Report"]
```

### 19.2 阶段说明

| 阶段 | 名称 | 职责 |
|---|---|---|
| A0 | Input Validation | 验证评价输入 |
| A1 | Evidence Collection | 收集已有证据 |
| A2 | Scope Resolution | 确定评价范围 |
| A3 | Dimension Evaluation | 执行各维度评价 |
| A4 | Consistency Check | 检查评价冲突 |
| A5 | Score Calculation | 计算评分 |
| A6 | Issue Aggregation | 汇总质量问题 |
| A7 | Result Validation | 验证结果 |
| A8 | Publish | 输出评价结果 |

### 19.3 评价隔离

每个维度应独立执行。

某维度失败不应导致所有其他维度无法输出。

但总结果必须反映该失败。

### 19.4 增量评价

允许针对发生变化的方法重新评价。

增量评价必须检查依赖证据是否变化。

不能在上游 AST 或 IR 已变化时继续使用旧评价结果。

## 20. Quality Report

### 20.1 报告内容

质量报告至少包含：

1. 项目基本信息。
2. 反编译任务信息。
3. 输入 Class 统计。
4. 恢复结果统计。
5. 总体状态。
6. 各维度评分。
7. 方法级评价。
8. 类级评价。
9. 关键问题。
10. Unsupported 清单。
11. Unknown 清单。
12. 证据和来源。
13. 编译验证信息。
14. 质量规则版本。

### 20.2 报告格式

V1 支持：

- JSON。
- Markdown。
- Desktop 内部报告视图。

HTML 可以作为后续扩展，不作为 V1 必需能力。

### 20.3 示例

```markdown
# Classveil Quality Assessment

## Overall

- Status: Incomplete
- Scope: CompilationUnit
- Target Java: 17
- Methods: 25
- Recovered: 23
- Partial: 1
- Unsupported: 1

## Quality Dimensions

| Dimension | Status |
|---|---|
| Semantic Correctness | Partially Verified |
| Structural Completeness | High |
| Source Fidelity | Unverifiable |
| Type Correctness | Consistent |
| Control Flow Correctness | Verified |
| Exception Correctness | Partial |
| Readability | Good |
| Compilability | Not Checked |
| Provenance Traceability | High |

## Issues

- QI-001: Incomplete exception recovery
- QI-002: Missing local variable names
- QI-003: Unsupported legacy subroutine
```

示例中的状态仅用于说明报告结构，不构成评分标准。

## 21. Rust API 设计

### 21.1 Assessment Service

```rust
pub trait QualityAssessmentService {
    fn assess(
        &self,
        request: QualityAssessmentRequest,
    ) -> Result<QualityAssessmentResult, AssessmentError>;
}
```

### 21.2 Evaluator

```rust
pub trait QualityDimensionEvaluator {
    fn evaluate(
        &self,
        context: &QualityAssessmentContext,
    ) -> Result<QualityDimensionResult, AssessmentError>;
}
```

### 21.3 Evidence Provider

```rust
pub trait QualityEvidenceProvider {
    fn collect(
        &self,
        target: &EvaluationTarget,
    ) -> Result<Vec<QualityEvidence>, EvidenceCollectionError>;
}
```

### 21.4 Score Calculator

```rust
pub trait QualityScoreCalculator {
    fn calculate(
        &self,
        dimensions: &QualityDimensionResults,
        policy: &QualityScoringPolicy,
    ) -> Result<QualityScore, ScoringError>;
}
```

### 21.5 API 约束

- 评价过程只读。
- 支持 Cancellation。
- 支持 Resource Budget。
- 支持增量评价。
- 支持确定性结果。
- 保留原始证据。
- 支持规则版本化。
- 不执行目标程序。

## 22. Testing

### 22.1 测试层次

| 层级 | 测试目标 |
|---|---|
| Unit | 评价规则 |
| Component | 各维度 Evaluator |
| Integration | 完整评价流程 |
| Specification | 规范追踪 |
| Differential | 对照分析 |
| Fuzz | 输入边界 |
| Regression | 历史问题 |
| Performance | 大型项目评价 |

### 22.2 核心测试场景

必须覆盖：

- 语义正确但变量名称缺失。
- 可编译但控制流错误。
- 不可编译但第三方依赖缺失。
- 泛型信息缺失。
- Exception Recovery 不完整。
- Source Map 缺失。
- Partial AST。
- Unsupported Bytecode。
- 不可约 CFG。
- 构造方法恢复不完整。
- Lambda 恢复不完整。
- 同步结构恢复。
- Try-With-Resources 恢复。
- 多方法部分失败。
- 增量评价缓存失效。
- 证据冲突。

### 22.3 评分测试

必须验证：

1. None 不被当作 0。
2. None 不被当作 100。
3. 缺失维度不被静默忽略。
4. 语义错误触发 Semantic Gate。
5. 权重配置可复现。
6. 聚合结果不掩盖 Critical Issue。
7. 相同输入产生相同评价结果。

## 23. 验收标准

| 编号 | 验收项目 | 通过条件 |
|---|---|---|
| AC-001 | Evaluation Scope | 范围明确 |
| AC-002 | Evidence Model | 证据可追踪 |
| AC-003 | Semantic Assessment | 语义状态正确 |
| AC-004 | Structural Assessment | 结构覆盖有效 |
| AC-005 | Source Fidelity | 不虚构源码保真度 |
| AC-006 | Type Assessment | 类型评价正确 |
| AC-007 | Control Flow | 控制流评价正确 |
| AC-008 | Exception Assessment | 异常评价正确 |
| AC-009 | Readability | 可读性指标有效 |
| AC-010 | Compilability | 编译状态准确 |
| AC-011 | Traceability | 来源映射有效 |
| AC-012 | Recovery Confidence | 置信度规则正确 |
| AC-013 | Quality Score | 评分计算可复现 |
| AC-014 | Semantic Gate | 语义错误不可被掩盖 |
| AC-015 | Quality Issues | 问题可定位 |
| AC-016 | Report | 报告完整 |
| AC-017 | Incremental Assessment | 增量评价有效 |
| AC-018 | Determinism | 结果确定 |
| AC-019 | Resource Control | 资源限制有效 |
| AC-020 | Regression | 回归测试通过 |

## 24. 架构决策记录

### JRX-M4-ADR-091：采用多维度质量评价体系

不采用单一指标定义反编译质量。

### JRX-M4-ADR-092：证据是评价结果的基础

评价结论必须保留来源证据。

### JRX-M4-ADR-093：语义正确性具有最高优先级

可读性和格式不能抵消语义错误。

### JRX-M4-ADR-094：源码文本保真度与程序结构保真度分离

没有原始源码时不虚构文本相似度。

### JRX-M4-ADR-095：未知与错误分离

Unknown 不等于 Incorrect，但 Unknown 不能作为 Verified。

### JRX-M4-ADR-096：可编译性与语义正确性分离

编译通过不是语义正确的充分证明。

### JRX-M4-ADR-097：质量评分支持不可评价项

不可评价项使用 None，不强行赋分。

### JRX-M4-ADR-098：不定义固定的通用总分

综合评分由明确的策略配置驱动。

### JRX-M4-ADR-099：质量评价不执行目标程序

正常反编译工作流保持静态分析。

### JRX-M4-ADR-100：质量规则必须版本化

评价结果必须能够复现。

---

## 25. 本规范交付物

1. Quality Assessment Domain Model。
2. Evidence Model。
3. Quality Dimension Evaluators。
4. Semantic Correctness Evaluator。
5. Structural Completeness Evaluator。
6. Source Fidelity Evaluator。
7. Type Correctness Evaluator。
8. Control Flow Evaluator。
9. Exception Correctness Evaluator。
10. Readability Evaluator。
11. Compilability Evaluator。
12. Provenance Traceability Evaluator。
13. Recovery Confidence Evaluator。
14. Quality Score Calculator。
15. Quality Report Generator。
16. Quality Assessment Test Matrix。

## 26. 后续规范衔接

| 后续规范 | 主要职责 |
|---|---|
| JRX-M4-011 | Method/Class Recovery Orchestration |
| JRX-M4-012 | M4 测试与验收 |

**规范状态：JRX-M4-010 已完成规范编制。**

M4 当前进度：10/12。

下一篇：**JRX-M4-011《Method/Class Recovery Orchestration 规范》**，定义从 Class 输入到 Java 源码及质量报告的完整恢复编排流程，统一调度 M1、M2、M3 和 M4 各层能力。