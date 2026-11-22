# JRX-M4-007：Variable & Scope Recovery 规范

- **规范编号**：JRX-M4-007
- **规范名称**：Variable & Scope Recovery 规范
- **所属系列**：JRX-M4 — Java Source Recovery
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：JRX-M1、JRX-M2、JRX-M3、JRX-M4-001 至 JRX-M4-006

---

## 1. 目的

本规范定义 Classveil Java 变量及作用域恢复能力，规定从 JVM Local Variable、SSA Value、Def-Use Chain、类型分析结果及调试元数据恢复 Java 源码变量的模型、算法、验证机制和测试要求。

核心目标：

1. 恢复方法参数。
2. 恢复局部变量。
3. 恢复变量声明位置。
4. 恢复变量类型。
5. 恢复变量名称。
6. 恢复变量作用域。
7. 恢复变量生命周期。
8. 处理变量重新赋值。
9. 处理变量合并与拆分。
10. 处理捕获变量。
11. 处理资源变量。
12. 处理异常参数。
13. 处理循环变量。
14. 处理合成变量与编译器临时变量。

最终形成 Java Variable Model，为 Java AST 构建和源码生成提供统一变量语义。

## 2. 架构定位

### 2.1 处理链路

```mermaid
flowchart TD
    A["M2 Local Variable Model"] --> G["Variable & Scope Recovery"]
    B["M3 SSA"] --> G
    C["M3 Def-Use"] --> G
    D["M3 Data Flow"] --> G
    E["M3 Type Propagation"] --> G
    F["M1 Debug Attributes"] --> G
    G --> H["Variable Identity Recovery"]
    H --> I["Type Resolution"]
    I --> J["Name Recovery"]
    J --> K["Scope Inference"]
    K --> L["Declaration Placement"]
    L --> M["Variable Model Validation"]
    M --> N["Java Variable Semantic Model"]
```

### 2.2 职责边界

| 模块 | 职责 |
|---|---|
| M1-005/006 | LocalVariableTable、LocalVariableTypeTable 原始属性解析 |
| M2-004 | JVM Local Variable Slot 状态 |
| M3-007 | SSA Value 与 Phi |
| M3-008 | Def-Use / Use-Def |
| M3-009 | 数据流分析框架 |
| M3-010 | 类型传播 |
| M4-003 | 表达式中的变量引用 |
| M4-004 | 变量赋值及声明候选语句 |
| M4-005 | 循环和块结构 |
| M4-006 | Catch Parameter 和 Resource Variable |
| M4-007 | Java Variable Identity、Scope 和 Declaration |
| M4-008 | Java AST 构建 |
| M4-009 | Java 源码生成 |

本规范不重新实现 JVM Local Slot 模型、SSA、Def-Use 或类型传播。

## 3. 核心概念与原则

### 3.1 三种变量概念

必须区分：

| 概念 | 含义 |
|---|---|
| JVM Local Slot | JVM Frame 中的局部变量槽位 |
| SSA Value | SSA 形式下的单次值定义 |
| Java Source Variable | Java 源码层面的变量实体 |

三者之间不存在固定的一对一映射。

例如：

```java
int count = 1;
count = count + 1;
count = count + 1;
```

可能对应多个 SSA Value，但只对应一个 Java Source Variable。

反过来，一个 JVM Local Slot 也可能在不同生命周期内承载多个不同的 Java 源码变量。

### 3.2 Identity First

首先恢复变量身份，再确定变量名称和声明位置。

不得仅依据 Local Slot 编号生成 Java 变量。

### 3.3 SSA-aware

SSA Value 是变量定义和使用关系的重要证据，但不能直接将每个 SSA Value 生成为一个 Java 变量。

### 3.4 Scope-aware

变量声明和使用必须处于合法 Java 作用域内。

### 3.5 Type-safe

变量类型必须满足 Java 类型规则，不能仅凭某一次赋值推断最终类型。

### 3.6 Metadata-aware

优先利用可靠的调试信息，但不能将缺失调试信息视为变量恢复失败。

### 3.7 Semantics-preserving

变量合并、拆分、重命名及声明移动不得改变程序语义。

### 3.8 Confidence-aware

每个变量恢复结果必须保留证据来源和置信度。

## 4. 输入模型

### 4.1 输入实体

| 输入 | 来源 | 用途 |
|---|---|---|
| Method Descriptor | M1 | 参数数量和类型 |
| Access Flags | M1 | Static、Synthetic 等 |
| Local Variable State | M2 | Slot 状态 |
| Frame State | M2 | 类型和初始化状态 |
| LocalVariableTable | M1 | 变量名称和范围 |
| LocalVariableTypeTable | M1 | 泛型签名 |
| SSA Graph | M3 | 定义版本 |
| Phi Node | M3 | 控制流合并 |
| Def-Use Chain | M3 | 变量使用关系 |
| Dataflow Result | M3 | 生命周期与状态 |
| Type Analysis | M3 | 类型候选 |
| Expression Graph | M4-003 | 表达式中的变量引用 |
| Statement Structure | M4-004 | 声明和赋值候选 |
| Structured Control Flow | M4-005 | Block 与 Loop Scope |
| Exception Structure | M4-006 | Catch 和 Resource Variable |

### 4.2 输入完整性

```rust
pub enum VariableInputStatus {
    Complete,
    Partial,
    Unsupported,
    Invalid,
}
```

必须验证：

- Method Descriptor 合法。
- Local Slot 索引有效。
- SSA Value 引用完整。
- Def-Use 关系有效。
- 类型分析结果可用。
- 调试元数据范围有效。
- 表达式和语句引用有效。
- 结构化控制流与变量使用位置一致。

### 4.3 调试属性

重点消费：

- LocalVariableTable。
- LocalVariableTypeTable。
- MethodParameters。
- 其他可用的参数名称和调试元数据。

必须区分：

- JVM LocalVariableTable 的 Slot 和 Code Offset 范围。
- Java 源码变量的词法作用域。
- 泛型 Signature 与擦除后的 Descriptor。
- 参数名称元数据与局部变量名称元数据。

调试信息可能缺失、不完整或经过混淆，不能作为唯一事实来源。

## 5. 总体架构

### 5.1 组件

```mermaid
flowchart TB
    A["Variable Input Adapter"] --> B["Slot Lifetime Analyzer"]
    B --> C["SSA Variable Grouper"]
    C --> D["Variable Identity Resolver"]
    D --> E["Type Resolver"]
    E --> F["Name Resolver"]
    F --> G["Scope Inference Engine"]
    G --> H["Declaration Placement Engine"]
    H --> I["Variable Role Classifier"]
    I --> J["Variable Model Validator"]
    J --> K["Java Variable Semantic Model"]
```

### 5.2 组件职责

| 组件 | 职责 |
|---|---|
| Input Adapter | 接入各层变量信息 |
| Slot Lifetime Analyzer | 分析 Slot 生命周期 |
| SSA Variable Grouper | 将 SSA Value 归组 |
| Identity Resolver | 确定 Java 变量身份 |
| Type Resolver | 恢复变量类型 |
| Name Resolver | 恢复或生成变量名 |
| Scope Inference | 推断词法作用域 |
| Declaration Placement | 确定声明位置 |
| Role Classifier | 区分普通变量和特殊变量 |
| Validator | 验证变量模型 |

### 5.3 处理阶段

| 阶段 | 名称 |
|---|---|
| V0 | Input Validation |
| V1 | Parameter Recovery |
| V2 | Slot Lifetime Analysis |
| V3 | SSA Value Grouping |
| V4 | Variable Identity Resolution |
| V5 | Type Resolution |
| V6 | Name Recovery |
| V7 | Scope Inference |
| V8 | Declaration Placement |
| V9 | Special Variable Classification |
| V10 | Variable Validation |
| V11 | Result Publication |

## 6. Java Variable Identity 模型

### 6.1 核心模型

```rust
pub struct JavaVariable {
    pub variable_id: JavaVariableId,
    pub name: Option<String>,
    pub variable_type: JavaTypeRef,
    pub role: VariableRole,
    pub scope: Option<JavaScopeId>,
    pub declaration: Option<JavaDeclarationSite>,
    pub definitions: Vec<JavaVariableDefinition>,
    pub uses: Vec<JavaVariableUse>,
    pub slot_bindings: Vec<LocalSlotBinding>,
    pub ssa_values: Vec<JavaValueId>,
    pub metadata: VariableMetadata,
    pub confidence: SemanticConfidence,
    pub status: VariableRecoveryStatus,
}
```

### 6.2 变量角色

```rust
pub enum VariableRole {
    InstanceParameter,
    StaticParameter,
    Local,
    LoopVariable,
    CatchParameter,
    ResourceVariable,
    EnhancedForVariable,
    PatternVariable,
    Synthetic,
    CompilerTemporary,
    Unknown,
}
```

角色是恢复结果的分类，不意味着所有角色都具有独立的 JVM Slot。

### 6.3 变量定义

```rust
pub struct JavaVariableDefinition {
    pub definition_id: VariableDefinitionId,
    pub value_id: JavaValueId,
    pub statement_id: Option<JavaStatementId>,
    pub bytecode_offset: Option<u32>,
    pub slot_binding: Option<LocalSlotBinding>,
    pub definition_kind: VariableDefinitionKind,
}
```

```rust
pub enum VariableDefinitionKind {
    Parameter,
    Initialization,
    Assignment,
    PhiMerge,
    CatchBinding,
    ResourceInitialization,
    Synthetic,
    Unknown,
}
```

### 6.4 变量使用

```rust
pub struct JavaVariableUse {
    pub value_id: JavaValueId,
    pub expression_id: JavaExpressionId,
    pub bytecode_offset: Option<u32>,
    pub scope_id: Option<JavaScopeId>,
}
```

### 6.5 Slot Binding

```rust
pub struct LocalSlotBinding {
    pub slot_index: u16,
    pub start_offset: u32,
    pub end_offset: u32,
    pub category: ValueCategory,
    pub confidence: SemanticConfidence,
}
```

一个 Java Variable 可以绑定多个 Slot 生命周期片段。

同一个 Slot 也可以在不相交的生命周期内绑定不同 Java Variable。

## 7. 参数恢复

### 7.1 参数来源

参数恢复优先级：

1. Method Descriptor。
2. Access Flags。
3. MethodParameters。
4. LocalVariableTable。
5. Frame 初始状态。
6. 类型和使用关系。

### 7.2 Instance Method

非 Static 方法的第一个 Local Slot 用于 `this`。

```java
public void execute(int count) {
}
```

概念上的 Slot 分配：

| Slot | 含义 |
|---|---|
| 0 | this |
| 1 | count |

### 7.3 Static Method

Static 方法没有 `this`。

```java
public static void execute(int count) {
}
```

参数从 Slot 0 开始。

### 7.4 Category 2 参数

Long 和 Double 占用两个 JVM Local Slot。

例如：

```java
void execute(int count, long total) {
}
```

参数 Slot 分配必须遵守 Descriptor 和 JVM Slot 规则。

不能把第二个 Slot 解释为另一个 Java 参数。

### 7.5 构造方法

构造方法中的 `this` 必须与 M2 UninitializedThis 语义一致。

参数恢复不得将构造方法的未初始化接收者误认为普通局部变量。

### 7.6 参数名称

如果没有可靠名称：

- 生成稳定的合成名称。
- 避免关键字和冲突。
- 不伪造原始名称。
- 保留 NameOrigin。

## 8. Slot Lifetime Analysis

### 8.1 目标

确定 JVM Local Slot 在方法不同区域内承载的值和生命周期。

### 8.2 生命周期依据

- Local Variable Frame。
- Store 和 Load。
- SSA Def-Use。
- 控制流可达性。
- 类型变化。
- 调试变量范围。
- 变量初始化与覆盖关系。

### 8.3 生命周期模型

```rust
pub struct SlotLifetime {
    pub slot_index: u16,
    pub start_offset: u32,
    pub end_offset: u32,
    pub definitions: Vec<JavaValueId>,
    pub uses: Vec<JavaValueId>,
    pub value_category: ValueCategory,
    pub status: SlotLifetimeStatus,
}
```

```rust
pub enum SlotLifetimeStatus {
    Complete,
    Partial,
    Ambiguous,
    Unsupported,
}
```

### 8.4 Slot 复用

例如：

```java
void execute() {
    {
        int count = 10;
        consume(count);
    }

    {
        String name = "classveil";
        consume(name);
    }
}
```

编译器可能复用同一个 Slot。

不能因为 Slot 相同就把 `count` 和 `name` 合并为一个 Java Variable。

### 8.5 生命周期重叠

如果两个值的活跃区间重叠，则不能仅依据相同 Slot 将其归并为同一个 Java 变量。

Category 2 双槽值必须同时考虑相邻 Slot 的占用关系。

### 8.6 分支路径

变量在互斥分支中的生命周期可能存在交叉或合并。

必须结合 SSA Phi、Def-Use 和 Region 关系判断，不能只使用线性 Bytecode Offset 区间。

## 9. SSA Value Grouping

### 9.1 基本原则

SSA Value 表示单次定义。

Java Variable 表示源码层面的变量身份。

例如：

```java
int result = 0;

if (condition) {
    result = 10;
} else {
    result = 20;
}

consume(result);
```

SSA 中可能包含：

- 初始化 Value。
- Then 分支定义。
- Else 分支定义。
- Phi Merge Value。

这些 Value 可能共同属于一个 Java Variable。

### 9.2 分组依据

- Def-Use 关系。
- Phi Incoming Values。
- Local Slot 关联。
- 变量类型。
- 作用域兼容性。
- 赋值语句关系。
- 控制流结构。
- 调试信息。

### 9.3 Phi 处理

Phi Node 通常表示多个控制流定义汇入一个 SSA Value。

但不能简单认定所有 Phi Incoming Value 都对应同一个 Java 变量。

必须判断：

- Incoming Values 是否具有一致变量身份。
- 是否存在表达式合并而非变量赋值。
- 是否属于循环迭代变量。
- 是否跨越不兼容的 Scope。
- 是否涉及异常边。

### 9.4 Value Group

```rust
pub struct VariableValueGroup {
    pub group_id: VariableValueGroupId,
    pub values: Vec<JavaValueId>,
    pub phi_nodes: Vec<PhiNodeId>,
    pub slot_bindings: Vec<LocalSlotBinding>,
    pub confidence: SemanticConfidence,
}
```

### 9.5 合并与拆分

允许：

- 多个 SSA Value 合并为一个 Java Variable。
- 一个 Slot 的不同生命周期拆分为多个 Java Variable。
- 一个 Phi Value 被恢复为表达式而非独立 Java Variable。

禁止：

- 未经验证合并不同变量。
- 将所有 SSA Value 直接声明为 Java 变量。
- 仅依据 Slot 编号合并。

## 10. Type Resolution

### 10.1 类型来源

类型优先级应结合证据可信度：

1. Method Descriptor 中的参数和返回类型。
2. 字段或方法调用描述符。
3. M2 Verification Type。
4. M3 Type Analysis。
5. 常量类型。
6. 运算符约束。
7. LocalVariableTable Signature。
8. LocalVariableTypeTable Signature。

不同来源可能描述不同层次的类型，必须区分 JVM Verification Type、Descriptor Type、Generic Signature Type 和 Java Source Type。

### 10.2 类型模型

```rust
pub struct VariableTypeResolution {
    pub variable_id: JavaVariableId,
    pub resolved_type: Option<JavaTypeRef>,
    pub candidates: Vec<JavaTypeCandidate>,
    pub status: TypeResolutionStatus,
}
```

```rust
pub enum TypeResolutionStatus {
    Resolved,
    Erased,
    Inferred,
    Ambiguous,
    Unknown,
    Unsupported,
}
```

### 10.3 Primitive 类型

必须区分：

- boolean
- byte
- char
- short
- int
- long
- float
- double

不能仅根据 JVM int-like Verification Type 推断 Java 源码一定为 int。

### 10.4 Reference 类型

引用类型需要结合：

- Descriptor。
- Verification Type。
- Class Hierarchy。
- Method Invocation。
- Field Access。
- Cast。
- Array Element。
- Generic Signature。

缺失类定义时不得虚构继承关系。

### 10.5 Generic Type

LocalVariableTypeTable 可提供泛型签名。

例如：

```java
List<String> names;
```

如果只掌握擦除类型 `List`，必须标记 Generic Type Unknown，而不是擅自补充 `String`。

### 10.6 Null 与多态类型

Null 不是独立 Java 声明类型。

变量的 Java 类型应通过所有定义和使用约束确定。

多个引用类型的合并必须遵循 Java 类型兼容规则。

### 10.7 类型冲突

发生冲突时：

- 保留候选类型。
- 输出诊断。
- 优先使用可证明的上层类型约束。
- 必要时采用合法且保守的声明类型。
- 不得以不安全的类型转换掩盖冲突。

## 11. Variable Name Recovery

### 11.1 名称来源

| 来源 | 优先级 |
|---|---|
| LocalVariableTable | 高 |
| MethodParameters | 高 |
| LocalVariableTypeTable 关联信息 | 辅助 |
| 可用调试符号 | 视可信度 |
| 编译器生成模式 | 中 |
| 类型和使用语义 | 中低 |
| Slot 编号 | 仅作为合成名称依据 |

### 11.2 Name Origin

```rust
pub enum VariableNameOrigin {
    DebugMetadata,
    ParameterMetadata,
    CompilerPattern,
    SemanticInference,
    Synthetic,
    Unknown,
}
```

### 11.3 合成命名

缺少原始名称时使用稳定命名策略。

例如：

```java
int local0;
String local1;
```

也可以依据可靠语义生成：

```java
int count;
String name;
```

语义命名必须与原始名称恢复严格区分。

### 11.4 命名约束

必须满足：

- Java Identifier 规则。
- 不使用 Java 关键字。
- 不与同作用域变量冲突。
- 不与参数冲突。
- 不与捕获变量冲突。
- 不破坏变量绑定关系。
- 生成结果稳定可复现。

### 11.5 保留原始名称

对于存在可靠调试名称的变量，应保留其原始名称。

但如果名称在恢复后的 Java Scope 中冲突，必须采用确定性冲突解决策略，并记录重命名诊断。

## 12. Scope Inference

### 12.1 Scope 定义

Java Variable 的 Scope 是其在 Java 语法结构中合法可见的词法区域。

不能直接将 JVM LocalVariableTable 的 offset 区间视为 Java Scope。

### 12.2 Scope 类型

```rust
pub enum JavaScopeKind {
    Method,
    Block,
    Conditional,
    Loop,
    Switch,
    Catch,
    Finally,
    Resource,
    Lambda,
    Pattern,
    Unknown,
}
```

### 12.3 Scope 模型

```rust
pub struct JavaScope {
    pub scope_id: JavaScopeId,
    pub kind: JavaScopeKind,
    pub parent: Option<JavaScopeId>,
    pub children: Vec<JavaScopeId>,
    pub statements: Vec<JavaStatementId>,
    pub variables: Vec<JavaVariableId>,
    pub status: ScopeInferenceStatus,
}
```

### 12.4 Scope 来源

- Structured Control Flow Region。
- Statement Block。
- Loop Region。
- Switch Case。
- Catch Body。
- Finally Body。
- Resource Region。
- Lambda Region。
- Pattern Matching Region。

### 12.5 作用域约束

1. 变量声明必须位于其合法可见范围内。
2. 变量使用必须可解析到唯一合法变量。
3. 不同 Block 的同名局部变量必须符合 Java 语言规则。
4. Catch Parameter 只能在 Catch Scope 内使用。
5. Resource Variable 遵循资源声明和使用范围规则。
6. Loop Variable 不得错误泄漏到循环外部。
7. Lambda 捕获变量必须满足对应语言版本的语义规则。
8. Pattern Variable 只有在控制流证明其作用域时才能恢复。

### 12.6 交叉控制流

如果一个变量的定义和使用分布在多个控制流区域，必须选择能够覆盖全部合法使用点的最小兼容词法作用域。

若不存在合法的单一 Scope，应考虑拆分变量、调整声明位置或保留 Partial 结果。

不得通过扩大作用域掩盖错误变量归属。

## 13. Declaration Placement

### 13.1 目标

确定 Java 变量声明应出现的位置。

### 13.2 常见形式

声明并初始化：

```java
int count = 10;
```

先声明后赋值：

```java
int count;
count = calculate();
```

循环初始化：

```java
for (int i = 0; i < limit; i++) {
}
```

增强 For：

```java
for (String item : items) {
}
```

Catch Parameter：

```java
catch (IOException exception) {
}
```

Resource Variable：

```java
try (InputStream input = open()) {
}
```

### 13.3 声明位置模型

```rust
pub struct JavaDeclarationSite {
    pub scope_id: JavaScopeId,
    pub statement_id: Option<JavaStatementId>,
    pub placement_kind: DeclarationPlacementKind,
    pub source_offset: Option<u32>,
}
```

```rust
pub enum DeclarationPlacementKind {
    InlineInitialization,
    StandaloneDeclaration,
    ForInitializer,
    EnhancedForBinding,
    CatchParameter,
    ResourceDeclaration,
    PatternBinding,
    Unknown,
}
```

### 13.4 声明位置算法

```text
1. 获取变量所有定义和使用。
2. 获取变量 Scope 候选。
3. 计算定义与使用的控制流关系。
4. 检查所有路径上的初始化状态。
5. 确定最小合法声明 Scope。
6. 识别是否可以与首次赋值合并。
7. 检查是否满足 Java definite assignment。
8. 检查变量捕获和特殊语法约束。
9. 生成 Declaration Placement。
10. 执行 Java 语义验证。
```

### 13.5 Definite Assignment

必须遵守 Java definite assignment 规则。

不能在可能未初始化的路径上生成变量读取。

例如：

```java
int result;

if (condition) {
    result = 10;
} else {
    result = 20;
}

consume(result);
```

此结构可以合法恢复。

如果某条可达路径没有初始化，则不能直接生成同样的声明和使用结构。

### 13.6 声明移动

允许在不改变语义的情况下将声明移动到更合理的 Scope。

必须保证：

- 初始化执行时机不变。
- 初始化副作用不变。
- 变量使用可见性不变。
- 异常行为不变。
- 变量捕获语义不变。

## 14. Special Variable Recovery

### 14.1 Loop Variable

恢复循环变量时必须协同 JRX-M4-005。

例如：

```java
for (int i = 0; i < count; i++) {
}
```

必须验证：

- 初始化位置。
- 条件使用。
- 更新语句。
- 循环体使用。
- Loop Scope。

### 14.2 Enhanced For Variable

必须由 M4-005 的增强 For 模式识别结果提供语义依据。

本规范负责：

- 变量身份。
- 元素类型。
- 声明作用域。
- 变量名称。
- Body 内变量引用。

### 14.3 Catch Parameter

复用 M4-006 的 Catch Candidate。

不得重新推导异常 Handler 的变量身份。

必须绑定 Catch Type、Handler Exception Value 和 Catch Scope。

### 14.4 Resource Variable

复用 M4-006 的 Resource Candidate。

必须保持：

- 初始化顺序。
- 声明顺序。
- 关闭顺序。
- 资源作用域。
- Suppressed Exception 语义。

### 14.5 Lambda Captured Variable

Lambda 捕获变量需要分析：

- Lambda 边界。
- 捕获对象。
- 外部变量定义。
- Lambda 内部引用。
- Effectively Final 约束。
- 合成字段和合成方法。

不能将 Lambda 捕获实现细节直接当作源码局部变量。

### 14.6 Synthetic Variable

编译器可能生成：

- 临时局部变量。
- 外部实例引用。
- Lambda 捕获字段。
- Switch 辅助变量。
- 断言辅助变量。
- 枚举辅助映射变量。

必须区分真实源码变量与编译器合成变量。

不能因为字段或局部变量具有 Synthetic 标志就直接删除；需要先确认其语义是否已由更高层结构吸收。

### 14.7 Pattern Variable

Java Pattern Variable 可能出现在：

```java
if (value instanceof String text) {
    consume(text);
}
```

恢复要求：

1. 识别 instanceof 类型判断。
2. 识别成功分支。
3. 识别变量绑定值。
4. 识别 Pattern Scope。
5. 确认目标 Java 版本支持该语法。
6. 确认所有使用都位于合法作用域。

无法证明时恢复为普通 instanceof 和显式类型转换结构。

## 15. Variable Semantic Model

### 15.1 总体结果

```rust
pub struct VariableRecoveryResult {
    pub method_id: JavaMethodId,
    pub variables: Vec<JavaVariable>,
    pub scopes: Vec<JavaScope>,
    pub bindings: Vec<VariableBinding>,
    pub status: VariableRecoveryStatus,
    pub diagnostics: Vec<RecoveryDiagnostic>,
}
```

### 15.2 Binding

```rust
pub struct VariableBinding {
    pub expression_id: JavaExpressionId,
    pub variable_id: JavaVariableId,
    pub binding_kind: VariableBindingKind,
    pub confidence: SemanticConfidence,
}
```

```rust
pub enum VariableBindingKind {
    Read,
    Write,
    ReadWrite,
    Capture,
    Parameter,
    CatchBinding,
    ResourceBinding,
    PatternBinding,
}
```

### 15.3 恢复状态

```rust
pub enum VariableRecoveryStatus {
    Complete,
    Partial,
    Approximate,
    Unsupported,
    Failed,
}
```

### 15.4 置信度

```rust
pub enum SemanticConfidence {
    Proven,
    High,
    Medium,
    Low,
    Unknown,
}
```

置信度必须由证据支持。

不得仅根据算法执行成功就标记为 Proven。

## 16. Variable Model Validator

### 16.1 验证类别

| Validator | 验证内容 |
|---|---|
| ParameterValidator | 参数和 Descriptor |
| SlotBindingValidator | Slot 生命周期 |
| IdentityValidator | 变量身份 |
| SSAGroupingValidator | SSA Value 归组 |
| TypeValidator | 变量类型 |
| NameValidator | 变量名称 |
| ScopeValidator | 作用域 |
| DeclarationValidator | 声明位置 |
| DefiniteAssignmentValidator | 确定赋值 |
| CaptureValidator | Lambda 捕获 |
| SpecialVariableValidator | 特殊变量 |
| BindingValidator | 读写绑定 |
| ProvenanceValidator | 来源追踪 |

### 16.2 必须验证的语义不变量

1. 每个参数具有唯一身份。
2. 每个变量定义具有明确归属。
3. 每个变量引用具有唯一合法绑定。
4. 不同变量不能因为 Slot 复用而误合并。
5. SSA Phi 关系保持。
6. 变量类型与所有定义使用兼容。
7. 变量声明位于合法 Scope。
8. 变量使用符合 Java 作用域规则。
9. 变量读取满足 definite assignment。
10. Catch Parameter 绑定正确。
11. Resource Variable 生命周期正确。
12. Lambda 捕获语义正确。
13. Synthetic Variable 不被无依据删除。
14. 变量来源可以追踪。

### 16.3 验证结果

```rust
pub struct VariableValidationResult {
    pub status: VariableValidationStatus,
    pub errors: Vec<VariableValidationIssue>,
    pub warnings: Vec<VariableValidationIssue>,
}
```

```rust
pub enum VariableValidationStatus {
    Valid,
    ValidWithWarnings,
    Partial,
    Invalid,
}
```

## 17. Rust API 设计

### 17.1 Request

```rust
pub struct VariableRecoveryRequest {
    pub method_id: JavaMethodId,
    pub method_descriptor: MethodDescriptorRef,
    pub local_variables: LocalVariableModelRef,
    pub debug_metadata: DebugMetadataRef,
    pub ssa: SsaGraphRef,
    pub def_use: DefUseResultRef,
    pub dataflow: DataFlowResultRef,
    pub type_analysis: TypeAnalysisResultRef,
    pub expressions: ExpressionGraphRef,
    pub statements: StatementRecoveryResultRef,
    pub control_flow: StructuredControlFlowRef,
    pub exception_structure: ExceptionRecoveryResultRef,
    pub options: VariableRecoveryOptions,
}
```

### 17.2 Options

```rust
pub struct VariableRecoveryOptions {
    pub use_debug_names: bool,
    pub enable_semantic_naming: bool,
    pub enable_scope_inference: bool,
    pub enable_declaration_placement: bool,
    pub enable_lambda_capture_recovery: bool,
    pub enable_pattern_variable_recovery: bool,
    pub target_java_version: JavaLanguageVersion,
    pub max_variable_count: usize,
    pub max_scope_depth: usize,
}
```

### 17.3 Engine

```rust
pub trait VariableScopeRecoveryEngine {
    fn recover(
        &self,
        request: VariableRecoveryRequest,
    ) -> Result<VariableRecoveryResult, VariableRecoveryError>;
}
```

### 17.4 API 约束

- 复用 M2/M3 已有分析结果。
- 所有输入不可变。
- 支持 Cancellation。
- 支持 Resource Budget。
- 变量身份必须稳定。
- 输出必须保留 Provenance。
- 支持局部恢复失败。
- 不直接生成 Java 源码。
- 不执行目标程序。

## 18. 性能与资源管理

必须考虑：

- 超大方法。
- 大量 SSA Value。
- 大量 Phi Node。
- 高度复用的 Local Slot。
- 深层嵌套 Scope。
- 复杂 Lambda 捕获。
- 大量变量候选。
- 缺失或冲突的调试信息。

建议：

- Slot Lifetime Index。
- SSA Value Reverse Index。
- Def-Use Index。
- Scope Tree Index。
- Variable Binding Index。
- Type Candidate Cache。
- Name Conflict Index。
- Incremental Validation。
- Cancellation Token。
- Resource Budget。

变量分组必须避免无界两两比较。

## 19. 测试与验收

### 19.1 单元测试

| 测试域 | 内容 |
|---|---|
| Parameters | Static/Instance 参数 |
| Category 2 | Long/Double |
| Slot Reuse | Slot 复用 |
| SSA Grouping | 多 Value 合并 |
| Phi | Phi 变量识别 |
| Type | 类型恢复 |
| Debug Name | 调试名称 |
| Synthetic Name | 合成名称 |
| Scope | 块作用域 |
| Declaration | 声明位置 |
| Definite Assignment | 确定赋值 |
| Loop Variable | 循环变量 |
| Catch Variable | 异常参数 |
| Resource Variable | 资源变量 |
| Lambda Capture | Lambda 捕获 |
| Pattern Variable | 模式变量 |

### 19.2 集成测试

必须覆盖：

1. 无调试信息的参数恢复。
2. 有调试信息的参数恢复。
3. 同一 Slot 多次复用。
4. 不同分支变量合并。
5. Loop Phi 变量。
6. 多定义变量。
7. 泛型签名恢复。
8. 变量名称冲突。
9. 嵌套 Block Scope。
10. Catch Parameter。
11. Try-With-Resources Variable。
12. Lambda Capture。
13. Pattern Variable。
14. 不确定变量类型。
15. 不完整 SSA 输入。

### 19.3 编译验证

恢复后的变量声明必须满足目标 Java 版本的：

- 变量声明规则。
- 变量作用域规则。
- 类型兼容规则。
- Definite Assignment。
- Lambda 捕获规则。
- Pattern Variable 规则。

### 19.4 回归验证

每个变量恢复回归样本必须保存：

- 原始 Class。
- Method Descriptor。
- Local Slot 结果。
- SSA 结果。
- 变量模型。
- Java AST。
- 生成源码。
- 编译验证结果。

## 20. 验收标准

| 编号 | 验收项目 | 通过条件 |
|---|---|---|
| AC-001 | Parameter Recovery | 参数正确 |
| AC-002 | Static/Instance | this 处理正确 |
| AC-003 | Category 2 | 双槽正确 |
| AC-004 | Slot Lifetime | 生命周期正确 |
| AC-005 | Slot Reuse | 不误合并 |
| AC-006 | SSA Grouping | Value 归组正确 |
| AC-007 | Phi Handling | 合并关系正确 |
| AC-008 | Type Recovery | 类型兼容 |
| AC-009 | Generic Type | 保留可靠签名 |
| AC-010 | Name Recovery | 名称来源可追踪 |
| AC-011 | Name Conflict | 命名冲突解决 |
| AC-012 | Scope Inference | 作用域合法 |
| AC-013 | Declaration Placement | 声明位置合法 |
| AC-014 | Definite Assignment | 确定赋值成立 |
| AC-015 | Loop Variable | 循环变量正确 |
| AC-016 | Catch Variable | 异常变量正确 |
| AC-017 | Resource Variable | 资源变量正确 |
| AC-018 | Lambda Capture | 捕获关系正确 |
| AC-019 | Pattern Variable | 模式变量正确 |
| AC-020 | Provenance | 来源可追踪 |
| AC-021 | Partial Recovery | 不确定性正确表达 |
| AC-022 | Regression | 回归测试通过 |

## 21. 架构决策记录

### JRX-M4-ADR-061：区分 Slot、SSA Value 和 Java Variable

三种实体分别建模，禁止直接一一映射。

### JRX-M4-ADR-062：变量身份优先于变量命名

先确定变量身份，再恢复名称。

### JRX-M4-ADR-063：Slot 生命周期支持拆分和复用

同一 Slot 可以承载多个 Java Variable。

### JRX-M4-ADR-064：SSA Value 归组必须结合 Phi 和 Def-Use

不得把 SSA Value 直接作为 Java Variable。

### JRX-M4-ADR-065：变量作用域由 Java 结构推导

不能将 LocalVariableTable Offset 区间直接当作 Java Scope。

### JRX-M4-ADR-066：变量声明位置必须满足 Definite Assignment

不能通过源码格式优化破坏 Java 确定赋值规则。

### JRX-M4-ADR-067：调试元数据优先但不作为唯一依据

缺少调试信息时仍应支持变量恢复。

### JRX-M4-ADR-068：泛型信息必须区分 Signature 与 Descriptor

不能从擦除类型虚构泛型参数。

### JRX-M4-ADR-069：特殊变量由专用结构协同恢复

Loop、Catch、Resource、Lambda 和 Pattern Variable 必须复用对应恢复结果。

### JRX-M4-ADR-070：变量合并和拆分必须保留 Provenance

每次身份归并和拆分都应有可追踪证据。

---

## 22. 本规范交付物

1. Java Variable Semantic Model。
2. Slot Lifetime Analysis。
3. SSA Variable Grouping。
4. Variable Identity Resolver。
5. Variable Type Resolver。
6. Variable Name Resolver。
7. Java Scope Model。
8. Declaration Placement Engine。
9. Special Variable Recovery。
10. Variable Model Validator。
11. Variable Recovery API。
12. Variable Test Matrix。

## 23. 后续规范衔接

| 后续规范 | 依赖内容 |
|---|---|
| JRX-M4-008 | Java AST Variable Declaration、Variable Reference、Scope |
| JRX-M4-009 | Variable Declaration 和 Name Rendering |
| JRX-M4-010 | Variable Recovery Quality |
| JRX-M4-011 | Variable Recovery Orchestration |
| JRX-M4-012 | Variable Regression Suite |

---

**规范状态：JRX-M4-007 已完成规范编制。**

M4 当前进度：7/12。

下一篇：**JRX-M4-008《Java AST Construction 规范》**，定义 Classveil 自研 Java AST 的节点体系、类型系统、表达式与语句节点、声明节点、作用域、异常结构、注解、泛型、来源映射、AST Validator 以及与 Java 源码生成器之间的接口契约。