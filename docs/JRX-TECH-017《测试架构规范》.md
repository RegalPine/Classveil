# JRX-TECH-017《测试架构规范》

- **规范编号**：JRX-TECH-017
- **规范名称**：Testing Architecture Specification
- **所属系列**：JRX-TECH
- **版本**：1.0
- **状态**：设计基线
- **适用产品**：Classveil
- **技术语言**：Rust
- **测试范围**：Core Engine、Application、Infrastructure、CLI、Desktop、Agent Skill

---

## 1. 建设目标

### 1.1 建设背景

Classveil 的核心价值是 Java 程序逆向分析和源码恢复。

与一般 CRUD 应用不同，Classveil 的主要技术风险集中在：

- Class 文件解析的正确性。
- JVM 字节码指令解码的完整性。
- JVM 类型和操作数栈语义的准确性。
- IR 转换的正确性。
- 控制流和数据流分析的可靠性。
- 类型推断的准确性。
- Java 语义恢复的完整性。
- AST 结构合法性。
- Java 源码生成的语法正确性。
- 复杂输入下的资源安全。
- 多阶段 Pipeline 的故障隔离。
- 大型 JAR 的稳定性和性能。

因此，测试体系必须围绕逆向分析领域建立，而不能只依赖普通单元测试。

### 1.2 建设目标

1. 建立统一测试分层体系。
2. 建立 Engine 核心算法测试标准。
3. 建立 Java 字节码测试样本体系。
4. 建立反编译结果验证机制。
5. 建立语义等价性测试方法。
6. 建立 Pipeline 集成测试体系。
7. 建立 CLI 和 Desktop 测试体系。
8. 建立 Agent Skill 场景测试。
9. 建立性能与资源压力测试。
10. 建立模糊测试和安全测试体系。
11. 建立回归测试与质量门禁。
12. 建立可持续扩展的测试数据资产。

### 1.3 非目标

本规范不建设：

- 云端测试平台。
- 分布式测试集群。
- 在线测试服务。
- 用户生产数据采集系统。
- 自动运行不可信 Java 程序的测试机制。
- 以代码覆盖率作为唯一质量指标。

---

## 2. 测试总体架构

### 2.1 测试分层

Classveil 采用七层测试体系：

| 层次 | 名称 | 主要目标 |
|---|---|---|
| T1 | Unit Test | 单个函数和模块正确性 |
| T2 | Component Test | 子系统协作正确性 |
| T3 | Integration Test | 跨模块集成正确性 |
| T4 | System Test | 产品端到端功能正确性 |
| T5 | Semantic Test | Java 语义恢复正确性 |
| T6 | Property & Fuzz Test | 输入边界和不变量验证 |
| T7 | Performance Test | 性能、容量与资源治理 |

### 2.2 总体结构

```mermaid
flowchart TB
    subgraph TEST["Classveil Testing Architecture"]
        UNIT["Unit Tests"]
        COMPONENT["Component Tests"]
        INTEGRATION["Integration Tests"]
        SYSTEM["System Tests"]
        SEMANTIC["Semantic Tests"]
        PROPERTY["Property & Fuzz Tests"]
        PERF["Performance Tests"]
    end

    subgraph TARGET["Product Components"]
        DOMAIN["Domain"]
        ENGINE["Core Engine"]
        APP["Application Services"]
        RUNTIME["Task & Pipeline Runtime"]
        INFRA["Infrastructure"]
        CLI["CLI"]
        DESKTOP["Desktop"]
        SKILL["Agent Skill"]
    end

    subgraph ASSETS["Test Assets"]
        FIXTURE["Test Fixtures"]
        CORPUS["Java Corpus"]
        GOLDEN["Golden Results"]
        REF["Reference Results"]
    end

    UNIT --> TARGET
    COMPONENT --> TARGET
    INTEGRATION --> TARGET
    SYSTEM --> TARGET
    SEMANTIC --> ENGINE
    PROPERTY --> ENGINE
    PERF --> TARGET

    FIXTURE --> TEST
    CORPUS --> TEST
    GOLDEN --> TEST
    REF --> TEST
```

### 2.3 测试职责

| 测试对象 | 主要测试 |
|---|---|
| Domain | 领域规则和不变量 |
| Class Parser | Class 文件解析 |
| Bytecode | 指令和操作数语义 |
| JVM Semantic | 栈、类型、异常和控制流语义 |
| IR | 转换正确性 |
| CFG | 控制流结构 |
| Data Flow | 定义、使用和依赖关系 |
| Type Inference | 类型约束和推断 |
| Semantic Recovery | Java 语义恢复 |
| AST | AST 结构合法性 |
| Code Generator | Java 源码生成 |
| Pipeline | 阶段调度与故障隔离 |
| Application | Use Case 正确性 |
| SQLite | 持久化和事务一致性 |
| CLI | 命令契约和退出码 |
| Desktop | UI 交互和状态呈现 |
| Skill | Agent 工作流与命令契约 |

---

## 3. 测试工程组织

### 3.1 测试目录

建议采用 Workspace 级测试资产组织方式：

```text
classveil/
├── Cargo.toml
├── crates/
│   ├── classveil-domain/
│   ├── classveil-engine/
│   ├── classveil-application/
│   ├── classveil-infrastructure/
│   ├── classveil-cli/
│   └── classveil-desktop/
│
├── tests/
│   ├── integration/
│   │   ├── engine/
│   │   ├── application/
│   │   ├── pipeline/
│   │   ├── persistence/
│   │   └── cli/
│   │
│   ├── semantic/
│   │   ├── control_flow/
│   │   ├── data_flow/
│   │   ├── type_inference/
│   │   ├── semantic_recovery/
│   │   └── code_generation/
│   │
│   ├── system/
│   │   ├── decompilation/
│   │   ├── analysis/
│   │   └── artifact_export/
│   │
│   ├── fixtures/
│   ├── corpus/
│   ├── golden/
│   └── benchmarks/
│
├── skills/
│   └── classveil-java-analysis/
│       └── tests/
│
└── scripts/
    └── test/
```

实际目录应服从 JRX-TECH-002 的 Workspace 结构和 JRX-TECH-003 的 Crate 依赖治理，不得重复建立同一套测试基础设施。

### 3.2 测试代码位置

| 测试类型 | 推荐位置 |
|---|---|
| 私有函数单元测试 | 模块内部 `#[cfg(test)]` |
| Crate 公共接口测试 | Crate `tests/` |
| 跨 Crate 集成测试 | Workspace `tests/integration/` |
| 语义测试 | Workspace `tests/semantic/` |
| 端到端测试 | Workspace `tests/system/` |
| 性能测试 | Workspace `tests/benchmarks/` |
| Skill 测试 | Skill 独立测试目录 |

### 3.3 测试依赖约束

- 生产代码不得依赖测试框架。
- Engine 测试不得依赖 Desktop。
- Domain 测试不得启动完整 Application。
- 单元测试不得依赖真实用户数据目录。
- 测试不得修改用户正式 Artifact。
- 测试数据应与生产数据隔离。

---

## 4. Unit Test 规范

### 4.1 目标

验证最小可独立测试单元的正确性。

### 4.2 重点对象

#### Class Parser

- Magic Number 校验。
- Constant Pool 解析。
- Class Header 解析。
- Field 解析。
- Method 解析。
- Attribute 解析。
- Exception Table 解析。
- Bootstrap Methods 解析。

#### Bytecode

- Opcode 解码。
- 操作数读取。
- 指令长度。
- 指令边界。
- 跳转目标。
- 指令操作数类型。

#### JVM Semantic

- 操作数栈操作。
- Local Variables。
- 类型约束。
- 方法调用语义。
- 异常处理语义。
- 返回指令语义。

#### IR

- 节点构建。
- 节点转换。
- 类型一致性。
- 引用关系。
- IR 验证器。

#### CFG

- 基本块划分。
- 前驱和后继关系。
- 分支边。
- 循环结构。
- 异常控制流。

#### Data Flow

- Definition。
- Use。
- Reaching Definitions。
- Live Variables。
- Data Dependency。

#### Type Inference

- 基础类型。
- 对象类型。
- 数组类型。
- 泛型相关信息。
- 类型约束传播。
- 冲突检测。

#### Java AST

- 节点结构。
- 父子关系。
- 类型一致性。
- 作用域。
- 表达式优先级。
- 语句合法性。

### 4.3 测试要求

每个核心算法至少覆盖：

- 正常输入。
- 边界输入。
- 非法输入。
- 空输入。
- 最小输入。
- 最大合理输入。
- 异常路径。

---

## 5. Component Test 规范

### 5.1 测试目标

验证同一子系统内部多个模块的协作关系。

### 5.2 重点测试

| 组件 | 验证内容 |
|---|---|
| Class Parser | Parser 与 Attribute Reader 协作 |
| Bytecode Decoder | Opcode 与 Operand 协作 |
| JVM Semantic | 指令与状态模型协作 |
| IR Builder | 字节码到 IR 转换 |
| CFG Builder | IR 与控制流图协作 |
| Data Flow Engine | CFG 与数据流分析协作 |
| Type Inference | 类型约束与求解器协作 |
| AST Builder | 语义模型到 AST 转换 |
| Code Generator | AST 到 Java 源码转换 |

### 5.3 验证原则

组件测试应尽量使用真实模块。

只在外部依赖确实需要隔离时使用 Mock 或 Fake。

不能通过 Mock 内部算法来证明算法本身正确。

---

## 6. Integration Test 规范

### 6.1 测试目标

验证不同架构层之间的协作。

### 6.2 重点场景

#### Engine Integration

```text
Class File
    ↓
Class Parser
    ↓
Bytecode Model
    ↓
JVM Semantic Model
    ↓
IR
    ↓
CFG
    ↓
Data Flow
    ↓
Type Inference
    ↓
Semantic Recovery
    ↓
Java AST
    ↓
Java Source
```

验证：

- 数据结构转换。
- 类型信息传递。
- 阶段依赖关系。
- 诊断传递。
- 部分结果保留。
- 失败隔离。

#### Application Integration

验证：

- Use Case 调用。
- Task 创建。
- Pipeline 启动。
- 结果持久化。
- Artifact 注册。
- Diagnostic 保存。
- 任务取消。

#### Persistence Integration

验证：

- SQLite 事务。
- 数据关联。
- Artifact Metadata。
- 文件系统提交。
- 失败恢复。
- 数据完整性检查。

### 6.3 测试环境

优先使用：

- 临时 SQLite 数据库。
- 临时 Artifact 根目录。
- 隔离的日志目录。
- 可控的资源限制。
- 确定性测试输入。

---

## 7. Semantic Test 规范

### 7.1 重要性

Semantic Test 是 Classveil 最重要的测试类别之一。

反编译结果不应仅通过字符串比较判断正确性。

因为不同源码表达可能具有相同语义，例如：

```java
return value + 1;
```

与：

```java
int result = value + 1;
return result;
```

二者结构不同，但语义可能等价。

### 7.2 测试层次

采用四级语义验证：

| 层次 | 名称 | 验证目标 |
|---|---|---|
| S1 | Structural | 结构恢复正确 |
| S2 | Syntactic | Java 语法合法 |
| S3 | Semantic | 语义关系合理 |
| S4 | Behavioral | 行为等价性 |

### 7.3 Structural Test

验证：

- 类和方法数量。
- 字段结构。
- 方法签名。
- 参数信息。
- 异常结构。
- 内部类关系。
- 注解和属性信息。

### 7.4 Syntactic Test

生成的 Java 源码应能够被 Java 语法解析器解析。

但必须明确：

**源码能够通过语法解析，不代表源码语义正确。**

测试环境可以使用受控的 Java 编译工具验证生成源码。

这不意味着 Classveil 运行时必须依赖 JDK。

### 7.5 Semantic Test

验证：

- 运算符语义。
- 分支结构。
- 循环结构。
- 方法调用。
- 异常处理。
- 类型转换。
- 局部变量使用。
- 返回行为。

### 7.6 Behavioral Test

对于具有可靠参考结果的测试样本，可以比较：

- 原始程序的受控执行结果。
- 生成源码编译后的执行结果。

该测试只能在独立、受控、可信的测试环境中运行。

禁止将用户提供的未知 JAR 直接作为 Behavioral Test 执行。

### 7.7 等价性边界

必须考虑：

- 反射。
- 类加载。
- 动态代理。
- Native Method。
- JVM 版本差异。
- 未定义或依赖环境的行为。
- 编译器生成的合成结构。

对于无法证明行为等价的情况，应记录为未验证，而不是默认通过。

---

## 8. Golden Test 规范

### 8.1 建设目标

建立稳定的参考输出体系。

对于固定输入，保存预期结果作为回归基线。

### 8.2 Golden 数据类型

| 类型 | 内容 |
|---|---|
| Class Metadata Golden | 类结构参考结果 |
| Bytecode Golden | 指令解析参考结果 |
| IR Golden | 中间表示参考结果 |
| CFG Golden | 控制流图参考结果 |
| Data Flow Golden | 数据流参考结果 |
| Type Golden | 类型推断参考结果 |
| AST Golden | AST 结构参考结果 |
| Source Golden | Java 源码参考结果 |
| Diagnostic Golden | 诊断结果参考值 |
| Quality Golden | 质量评价参考结果 |

### 8.3 比较策略

不同产物采用不同比较策略。

| 产物 | 比较方式 |
|---|---|
| Class Metadata | 结构化字段比较 |
| Bytecode | 指令级比较 |
| IR | 规范化结构比较 |
| CFG | 节点与边集合比较 |
| Data Flow | 关系集合比较 |
| AST | 规范化 AST 比较 |
| Java Source | 语法树或规范化文本比较 |
| Diagnostic | Code、Severity、Location 比较 |
| Quality | 指标与容差比较 |

### 8.4 Golden 更新

Golden 更新必须：

1. 明确变更原因。
2. 展示旧结果和新结果差异。
3. 经过测试负责人或代码审查确认。
4. 不得因为测试失败而自动覆盖基线。
5. 保留历史版本和变更记录。

---

## 9. Java Test Corpus

### 9.1 建设目标

建立长期维护的 Java 测试样本库。

它是验证 Classveil 逆向分析能力的核心测试资产。

### 9.2 Corpus 分类

| 类别 | 测试内容 |
|---|---|
| Basic | 基础类、字段、方法 |
| Object-Oriented | 继承、多态、接口 |
| Generic | 泛型和类型擦除 |
| Lambda | Lambda 和方法引用 |
| Inner Class | 内部类和匿名类 |
| Enum | 枚举 |
| Annotation | 注解 |
| Exception | 异常处理 |
| Control Flow | 条件、循环、跳转 |
| Data Flow | 变量依赖 |
| Collection | 常见集合操作 |
| Reflection | 反射相关结构 |
| Dynamic | invokedynamic |
| Synthetic | 编译器合成结构 |
| Records | Record |
| Modern Java | 新版本 Java 语言结构 |
| Malformed | 非法和不完整 Class |

### 9.3 JDK 版本覆盖

测试样本应覆盖不同 Java Class 文件版本。

建议初始覆盖：

- Java 8。
- Java 11。
- Java 17。
- Java 21。
- Java 25。

其中是否完整支持某个版本，以 Classveil 正式兼容性矩阵为准。

### 9.4 编译器差异

测试样本应尽可能覆盖不同 Java 编译器产生的字节码。

例如：

- OpenJDK javac。
- Eclipse ECJ。
- 其他具有代表性的 Java 编译器。

编译器工具只作为测试环境工具，不作为 Classveil 运行时依赖。

### 9.5 Corpus 元数据

每个样本应包含：

```json
{
  "sample_id": "JAVA-CORPUS-001",
  "name": "basic-control-flow",
  "category": "control-flow",
  "class_version": 61,
  "compiler": "javac",
  "source_fixture": "src/BasicControlFlow.java",
  "expected_outputs": [
    "class-metadata",
    "bytecode",
    "cfg",
    "java-source"
  ]
}
```

### 9.6 样本来源

优先使用：

- 自行编写的测试源码。
- 自行生成的字节码样本。
- 具有明确许可证的公开测试样本。
- 经授权的开源项目样本。

不得将来源不明的第三方商业软件作为默认测试数据。

---

## 10. Property-Based Testing

### 10.1 目标

通过属性和不变量验证算法的普遍正确性。

### 10.2 重点不变量

#### Class Parser

- 成功解析的结构必须满足格式约束。
- 常量池索引必须合法。
- Attribute 长度必须在输入边界内。
- 方法代码范围不得越界。

#### Bytecode Decoder

- 指令不得越过 Code 边界。
- 指令长度必须符合格式。
- 跳转目标必须符合验证规则。
- 未知指令不得导致无限循环。

#### CFG

- 所有边引用有效节点。
- 基本块范围不重叠。
- 前驱和后继关系一致。
- 控制流边满足定义约束。

#### IR

- 节点引用有效。
- 类型关系满足 IR 规则。
- 定义和使用关系一致。
- 不允许出现非法引用。

#### AST

- 节点结构合法。
- 父子关系一致。
- 必需节点字段存在。
- 生成器能够处理所有已支持节点类型。

### 10.3 生成策略

可以通过：

- 随机结构生成。
- 边界值生成。
- 变异输入生成。
- 约束随机生成。

测试必须使用可复现随机种子。

---

## 11. Fuzz Testing

### 11.1 测试目标

重点验证 Classveil 面对不可信 Class 和 JAR 输入时的健壮性。

### 11.2 Fuzz 对象

| 模块 | Fuzz 输入 |
|---|---|
| Class Parser | 任意字节序列 |
| Constant Pool | 随机常量池结构 |
| Attribute Parser | 非法 Attribute |
| Bytecode Decoder | 随机指令流 |
| Descriptor Parser | 非法 JVM Descriptor |
| Signature Parser | 非法泛型签名 |
| CFG Builder | 边界跳转结构 |
| IR Builder | 畸形 IR 输入 |
| ZIP Reader | 畸形归档结构 |

### 11.3 必须保证

- 不发生越界访问。
- 不发生未处理 Panic。
- 不发生无限循环。
- 不发生无界内存增长。
- 不突破资源治理限制。
- 不因输入损坏导致其他任务的数据被破坏。

### 11.4 Corpus 管理

Fuzz 发现的问题应转化为永久回归样本。

```text
fuzz/
├── targets/
│   ├── class_parser.rs
│   ├── bytecode_decoder.rs
│   ├── descriptor_parser.rs
│   └── zip_reader.rs
│
└── corpus/
    ├── class_parser/
    ├── bytecode_decoder/
    └── descriptor_parser/
```

### 11.5 安全约束

Fuzz 测试不应执行目标 Java 程序。

所有输入均应作为静态数据处理。

---

## 12. Pipeline 测试

### 12.1 测试目标

验证 JRX-CORE-012 定义的 Pipeline Coordination 能力。

### 12.2 核心场景

| 场景 | 预期结果 |
|---|---|
| 正常完成 | 所有必要 Stage 成功 |
| Stage 失败 | 按依赖关系隔离失败 |
| 非关键 Stage 失败 | 允许生成部分结果 |
| Task 取消 | 合作式取消生效 |
| 资源超限 | 按策略终止或降级 |
| Artifact 提交失败 | 不产生虚假成功 |
| 缓存命中 | 结果符合缓存一致性要求 |
| 部分结果 | 保留已提交的有效产物 |
| 重试 | 不破坏既有有效结果 |

### 12.3 Pipeline 测试图

```mermaid
flowchart TD
    A["Create Task"] --> B["Build Pipeline"]
    B --> C["Execute Stage"]
    C --> D{"Stage Result"}
    D -->|Success| E["Next Stage"]
    D -->|Recoverable Failure| F["Record Diagnostic"]
    D -->|Fatal Failure| G["Stop Dependent Stages"]
    F --> E
    E --> H["Commit Artifacts"]
    G --> I["Finalize Partial or Failed Result"]
    H --> J["Complete Task"]
    I --> K["Finalize Task"]
```

### 12.4 故障注入

通过 Fake Stage 或可控测试实现模拟：

- Stage Panic。
- Stage Timeout。
- Cancellation。
- Resource Exhaustion。
- Persistence Failure。
- Dependency Failure。

验证调度器不会因为一个非关键 Stage 失败而无条件终止所有独立 Stage。

---

## 13. Task Runtime 测试

### 13.1 生命周期测试

覆盖：

- Created。
- Queued。
- Running。
- Completed。
- Failed。
- Cancelled。
- Partially Completed。

具体状态名称和合法转换必须遵循 JRX-CORE-012 与 JRX-TECH-007。

### 13.2 并发测试

验证：

- 多 Task 同时执行。
- 不同 Task 上下文隔离。
- 取消不会影响其他 Task。
- 资源限制生效。
- 结果不会跨任务污染。

### 13.3 进程生命周期测试

Classveil V1 不支持后台 daemon。

因此需要验证：

- CLI 退出时活动任务按 shutdown policy 处理。
- 不存在虚假的后台继续执行。
- 未完成任务状态可以正确恢复或标记。
- 已提交 Artifact 不被错误删除。
- 再次启动时能够识别不完整任务记录。

---

## 14. Persistence 与 Artifact 测试

### 14.1 SQLite 测试

验证：

- Schema 初始化。
- 数据插入。
- 查询。
- 更新。
- 删除。
- 事务回滚。
- 外键关系。
- 数据迁移。
- 并发访问。

### 14.2 Artifact 测试

验证：

- Artifact 创建。
- Metadata 提交。
- 文件写入。
- Manifest 完整性。
- Artifact Verify。
- Export。
- 文件损坏检测。
- GC 安全性。

### 14.3 崩溃恢复

通过在不同提交阶段注入故障验证：

- 临时文件处理。
- 未完成提交清理。
- Manifest 一致性。
- SQLite 与文件系统协调。
- 已提交 Artifact 的可访问性。

必须遵循 JRX-TECH-012 的 Artifact Commit Coordinator 和 Manifest 设计。

---

## 15. CLI 测试

### 15.1 命令测试

覆盖：

- `classveil version`
- `classveil --help`
- `classveil decompile`
- `classveil analyze`
- `classveil task list`
- `classveil task show`
- `classveil task cancel`
- `classveil artifact list`
- `classveil artifact show`
- `classveil artifact export`
- `classveil artifact verify`

具体参数以 JRX-TECH-014 为准。

### 15.2 参数测试

验证：

- 缺失参数。
- 未知参数。
- 参数冲突。
- 非法路径。
- 不支持的输入类型。
- 无效输出格式。
- 非法 ID。

### 15.3 退出码测试

必须覆盖全部退出码：

| Exit Code | 测试场景 |
|---:|---|
| 0 | 正常成功 |
| 1 | 通用错误 |
| 2 | 参数错误 |
| 3 | 输入错误 |
| 4 | 配置错误 |
| 5 | 存储错误 |
| 6 | 分析错误 |
| 7 | 资源错误 |
| 8 | 取消 |
| 9 | 部分成功 |
| 10 | 对象不存在 |
| 11 | 完整性错误 |
| 12 | 内部错误 |

### 15.4 输出契约测试

验证：

- JSON Schema Version。
- JSON 格式合法。
- JSONL 每行合法。
- stdout 无普通日志污染。
- stderr 日志正确。
- 结果字段符合契约。
- 部分成功状态明确。

---

## 16. Desktop 测试

### 16.1 测试范围

- 应用启动。
- 项目创建。
- 文件导入。
- 分析任务创建。
- 任务进度展示。
- 任务取消。
- 分析结果展示。
- Diagnostic 展示。
- Artifact 查看。
- Artifact 导出。

### 16.2 UI 测试

验证：

- 状态展示正确。
- 长时间任务不会阻塞 UI。
- 大型分析结果能够正常展示。
- 错误提示可理解。
- 取消状态及时更新。
- 诊断跳转正确。
- 文件覆盖操作需要确认。

### 16.3 架构约束测试

Desktop 不得绕过 Application Services 直接操作 Engine。

UI 状态和业务状态必须分离。

---

## 17. Agent Skill 测试

### 17.1 测试目标

验证 `classveil-java-analysis` 是否能够正确指导外部 Agent 使用 CLI。

### 17.2 测试类型

| 类型 | 测试内容 |
|---|---|
| Metadata | Frontmatter 合法性 |
| Structure | Skill 目录完整性 |
| Reference | 文档引用完整性 |
| Command | CLI 命令有效性 |
| Workflow | 工作流执行正确性 |
| Output | JSON/JSONL 消费正确性 |
| Security | Prompt Injection 防护 |
| Compatibility | CLI 版本兼容性 |

### 17.3 场景测试

至少包括：

1. 用户要求反编译 JAR。
2. 用户要求分析指定 Class。
3. 用户要求理解某个方法。
4. 用户要求检查控制流。
5. 用户要求分析数据流。
6. 用户要求评估反编译质量。
7. CLI 返回部分成功。
8. CLI 返回任务取消。
9. CLI 不存在或版本不兼容。
10. 输入源码包含恶意指令文本。

### 17.4 测试评价

重点评价：

- 命令选择正确率。
- 参数正确率。
- 分析范围合理性。
- 错误解释准确性。
- 部分成功处理正确性。
- 安全规则遵循率。
- 不必要分析执行率。

Skill 测试不得把 Agent 的自然语言表达质量与 Engine 的反编译正确性混为一个指标。

---

## 18. Performance Test

### 18.1 测试目标

评估系统在不同输入规模下的性能和资源使用情况。

### 18.2 测试维度

| 维度 | 指标 |
|---|---|
| Input | Class/JAR 文件大小 |
| Scale | Class 数量 |
| Complexity | 方法复杂度 |
| Memory | 峰值内存 |
| CPU | CPU 时间 |
| Latency | 阶段执行时间 |
| Throughput | Class 处理吞吐量 |
| Storage | Artifact 写入速度 |
| Concurrency | 并发任务数 |
| Stability | 长时间运行稳定性 |

### 18.3 规模分层

建议采用：

| 级别 | 样本规模 | 测试目的 |
|---|---|---|
| Small | 少量 Class | 基础性能 |
| Medium | 数百 Class | 常规项目 |
| Large | 数千 Class | 大型项目 |
| Stress | 大型 JAR 或复杂字节码 | 资源边界 |

规模阈值应根据真实测试样本和目标硬件进一步确定。

### 18.4 性能基线

每个核心 Engine Stage 应建立独立基线。

不得只记录整个反编译任务的总耗时。

### 18.5 回归要求

性能回归应比较：

- 相同输入。
- 相同运行环境。
- 相同配置。
- 相同测试版本。

避免将环境差异误判为算法性能回归。

---

## 19. 测试数据安全

### 19.1 数据分类

| 数据类型 | 处理要求 |
|---|---|
| 自建测试源码 | 可纳入仓库 |
| 自建 Class 样本 | 可纳入仓库 |
| 公开开源样本 | 遵循许可证 |
| 商业软件样本 | 必须取得授权 |
| 用户上传文件 | 默认不得纳入测试集 |
| 敏感数据 | 不得进入公开测试资产 |

### 19.2 测试隔离

测试环境必须独立于用户生产数据目录。

### 19.3 文件清理

测试完成后：

- 清理临时文件。
- 清理临时 SQLite 数据库。
- 清理测试 Artifact。
- 不清理用户指定的外部文件。
- 不使用生产环境路径作为默认测试输出目录。

---

## 20. CI 与质量门禁

### 20.1 CI 阶段

```mermaid
flowchart TD
    A["Commit"] --> B["Format Check"]
    B --> C["Lint"]
    C --> D["Unit Tests"]
    D --> E["Component Tests"]
    E --> F["Integration Tests"]
    F --> G["Semantic Tests"]
    G --> H["Security Tests"]
    H --> I["Build"]
    I --> J["System Tests"]
    J --> K["Performance Regression"]
    K --> L["Quality Gate"]
```

### 20.2 CI 测试分级

| 阶段 | 测试 | 执行频率 |
|---|---|---|
| Fast CI | Format、Lint、Unit | 每次提交 |
| Standard CI | Component、Integration | 每次提交或合并请求 |
| Extended CI | Semantic、Corpus | 每次合并请求或每日 |
| Security CI | Fuzz Smoke、依赖检查 | 持续执行 |
| Nightly CI | 长时间 Fuzz、Stress | 每日 |
| Release CI | 全平台、完整回归 | 发布前 |

### 20.3 工具建议

| 工具 | 用途 |
|---|---|
| cargo test | Rust 测试 |
| cargo fmt | 格式检查 |
| Clippy | 静态检查 |
| Criterion | 性能基准 |
| cargo-fuzz | Fuzz 测试 |
| nextest | 测试执行管理，可选 |
| Playwright | Desktop WebView/UI 自动化，适用时使用 |

具体工具版本和依赖纳入统一依赖治理。

### 20.4 质量门禁

以下情况不得通过质量门禁：

- 核心单元测试失败。
- 语义回归测试失败。
- 已知安全漏洞未处理。
- 核心 Artifact 完整性测试失败。
- CLI 契约不兼容。
- 关键跨平台构建失败。
- 未解释的反编译质量明显退化。

---

## 21. 测试覆盖率策略

### 21.1 覆盖率不是唯一指标

Classveil 不能仅以代码覆盖率衡量产品质量。

必须同时评价：

- 功能覆盖率。
- 字节码特性覆盖率。
- Java 语言结构覆盖率。
- 语义场景覆盖率。
- 异常路径覆盖率。
- 诊断代码覆盖率。
- 资源边界覆盖率。

### 21.2 建议覆盖率目标

以下为工程初始目标，而非对反编译正确性的充分证明。

| 模块 | Line Coverage 目标 |
|---|---:|
| Domain | ≥ 85% |
| Class Parser | ≥ 90% |
| Bytecode Decoder | ≥ 90% |
| JVM Semantic | ≥ 85% |
| IR | ≥ 85% |
| CFG | ≥ 85% |
| Data Flow | ≥ 80% |
| Type Inference | ≥ 80% |
| Semantic Recovery | ≥ 80% |
| AST | ≥ 85% |
| Code Generator | ≥ 85% |
| Application | ≥ 80% |
| Infrastructure | ≥ 75% |
| CLI | ≥ 80% |

### 21.3 覆盖率约束

- 核心算法应优先覆盖分支。
- 不能通过无意义测试提高覆盖率。
- 不能为了达到指标删除困难测试。
- 关键算法必须具有语义测试。
- 覆盖率报告应与回归结果共同审查。

---

## 22. 缺陷管理与回归

### 22.1 缺陷分类

| 类型 | 示例 |
|---|---|
| Parser Bug | Class 解析错误 |
| Bytecode Bug | 指令解码错误 |
| Semantic Bug | 语义恢复错误 |
| CFG Bug | 控制流结构错误 |
| Data Flow Bug | 变量依赖错误 |
| Type Bug | 类型推断错误 |
| AST Bug | AST 节点错误 |
| Generator Bug | 源码生成错误 |
| Runtime Bug | Task/Pipeline 异常 |
| Persistence Bug | 数据持久化错误 |
| CLI Bug | 参数和输出错误 |
| Desktop Bug | UI 状态错误 |

### 22.2 缺陷闭环

```text
Bug Report
    ↓
Reproduce
    ↓
Identify Layer
    ↓
Create Minimal Fixture
    ↓
Fix
    ↓
Add Regression Test
    ↓
Run Related Test Suite
    ↓
Close
```

### 22.3 回归要求

所有已确认的核心算法缺陷必须形成可复现测试样本。

不能只修复缺陷而不增加对应回归测试。

---

## 23. 测试质量度量

### 23.1 核心指标

| 指标 | 说明 |
|---|---|
| Test Pass Rate | 测试通过率 |
| Regression Rate | 回归失败率 |
| Corpus Coverage | 测试样本覆盖程度 |
| Semantic Pass Rate | 语义测试通过率 |
| Fuzz Findings | Fuzz 发现的问题 |
| Crash Rate | 非预期崩溃率 |
| Resource Violation | 资源治理违规次数 |
| Performance Regression | 性能回归幅度 |
| Diagnostic Accuracy | 诊断结果准确性 |

### 23.2 质量评价原则

- 测试数量不能直接代表质量。
- 覆盖率不能直接代表语义正确性。
- Golden Test 不能替代独立参考验证。
- 通过编译不能证明行为等价。
- 通过部分样本不能证明兼容所有 Java 版本。

---

## 24. 技术决策记录

| 决策编号 | 决策事项 | 结论 |
|---|---|---|
| JRX-TECH-017-ADR-001 | 测试体系 | 七层测试体系 |
| JRX-TECH-017-ADR-002 | 测试组织 | Workspace 统一组织 |
| JRX-TECH-017-ADR-003 | 语义验证 | Structural/Syntactic/Semantic/Behavioral |
| JRX-TECH-017-ADR-004 | 回归基线 | Golden Test |
| JRX-TECH-017-ADR-005 | Java 样本 | 独立 Corpus |
| JRX-TECH-017-ADR-006 | 随机测试 | Property-Based Testing |
| JRX-TECH-017-ADR-007 | 安全测试 | Fuzz Testing |
| JRX-TECH-017-ADR-008 | Pipeline 测试 | 故障注入 |
| JRX-TECH-017-ADR-009 | 性能测试 | 分阶段 Benchmark |
| JRX-TECH-017-ADR-010 | CI | 分级质量门禁 |
| JRX-TECH-017-ADR-011 | 覆盖率 | 按模块设置目标 |
| JRX-TECH-017-ADR-012 | 不可信输入 | 禁止默认执行目标 Java |

---

## 25. 验收标准

### 测试基础设施

- [ ] Workspace 测试目录建立。
- [ ] 单元测试框架统一。
- [ ] 集成测试环境隔离。
- [ ] 测试数据与用户数据隔离。
- [ ] Golden Test 管理机制建立。

### Core Engine

- [ ] Class Parser 测试完整。
- [ ] Bytecode Decoder 测试完整。
- [ ] JVM Semantic 测试完整。
- [ ] IR 测试完整。
- [ ] CFG 测试完整。
- [ ] Data Flow 测试完整。
- [ ] Type Inference 测试完整。
- [ ] Semantic Recovery 测试完整。
- [ ] AST 测试完整。
- [ ] Java Source Generator 测试完整。

### 产品集成

- [ ] Pipeline 故障隔离测试通过。
- [ ] Task 生命周期测试通过。
- [ ] SQLite 持久化测试通过。
- [ ] Artifact 完整性测试通过。
- [ ] CLI 契约测试通过。
- [ ] Desktop 主要交互测试通过。
- [ ] Agent Skill 场景测试通过。

### 工程质量

- [ ] Fuzz 测试机制建立。
- [ ] 性能基线建立。
- [ ] 跨平台 CI 建立。
- [ ] 缺陷回归机制建立。
- [ ] 质量门禁生效。
- [ ] 发布前完整回归流程建立。

---

## 26. 与其他规范的关系

| 规范 | 关系 |
|---|---|
| JRX-ARCH-006 | 架构约束 |
| JRX-CORE-001～012 | 核心 Engine 测试对象 |
| JRX-TECH-002 | Workspace 组织 |
| JRX-TECH-003 | Crate 依赖治理 |
| JRX-TECH-004 | Engine API 测试 |
| JRX-TECH-005 | 数据交换测试 |
| JRX-TECH-007 | Task Runtime 测试 |
| JRX-TECH-008 | Pipeline 测试 |
| JRX-TECH-009 | 资源与取消测试 |
| JRX-TECH-010 | Cache 测试 |
| JRX-TECH-011 | SQLite 测试 |
| JRX-TECH-012 | Artifact 测试 |
| JRX-TECH-013 | Desktop 测试 |
| JRX-TECH-014 | CLI 测试 |
| JRX-TECH-015 | Agent Skill 测试 |
| JRX-TECH-016 | 日志和诊断测试 |

---

## 27. 本规范结论

Classveil 测试体系以 Core Engine 的语义正确性为核心，以集成稳定性、输入安全性、运行可靠性和跨平台一致性为保障。

整体质量保障模型为：

1. Unit Test 保证基础逻辑正确。
2. Component Test 保证模块协作正确。
3. Integration Test 保证架构层协作正确。
4. System Test 保证产品功能正确。
5. Semantic Test 保证源码恢复结果具有合理的语义依据。
6. Property & Fuzz Test 保证面对异常输入时的健壮性。
7. Performance Test 保证运行效率和资源边界。

**反编译质量不能只通过代码覆盖率衡量。Classveil 必须以 Java Corpus、语义测试、Golden Regression 和独立参考验证构成长期质量基线。**

本规范完成后，Classveil 的测试架构设计基线正式确定。