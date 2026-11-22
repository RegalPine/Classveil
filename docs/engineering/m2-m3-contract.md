# M2 → M3 Contract（冻结接口）

本文件冻结 M2 语义基础向 M3（控制流/数据流分析）暴露的稳定领域接口与数据契约
（JRX-M2-010 §19）。冻结不代表不可演进，但任何变更必须附带兼容性评估。

M3 **应依赖**下列稳定接口；**不得依赖**实现细节（OperandStack 内部 Vec 布局、
LocalVariableState 内部容器、StackMapFrame 原始压缩编码、SemanticValidator 私有
实现、具体缓存结构）。

## 1. Verification Type API（`semantic::types`）

```rust
pub enum VerificationType {
    Top, Integer, Float, Long, Double, Null,
    Object(ObjectType),
    UninitializedThis,
    Uninitialized(UninitializedObject),
    ReturnAddress,
}
impl VerificationType {
    pub fn object(name: impl Into<String>) -> Self;
    pub fn slot_width(&self) -> u32;        // Long/Double = 2，其余 = 1
    pub fn is_category2(&self) -> bool;
    pub fn is_reference(&self) -> bool;     // Object | Null
    pub fn is_stack_value(&self) -> bool;   // Top 不可入栈
    pub fn from_field_type(field: &FieldType) -> Self;
    pub fn describe(&self) -> String;
}
pub struct ObjectType { pub class_type: ReferenceClassType }
pub enum ReferenceClassType { Class(String), Array(ArrayType) }
pub struct ArrayType { pub component: Box<VerificationType> }
pub struct UninitializedObject { pub allocation_site: u32, pub allocated_type: ObjectType }
```

类型关系查询（open-world：缺失元数据 → Unknown，绝不猜测）：

```rust
pub enum CompatibilityResult { Compatible, Incompatible, Unknown }
pub fn is_assignable(source: &VerificationType, target: &VerificationType,
                     hierarchy: &dyn ClassHierarchy) -> CompatibilityResult;

pub trait ClassHierarchy {
    fn super_class(&self, name: &str) -> Option<Option<String>>;
    fn interfaces(&self, name: &str) -> Option<Vec<String>>;
    fn is_interface(&self, name: &str) -> Option<bool>;
    fn is_assignable_from(&self, target: &str, source: &str) -> HierarchyRelation;
}
pub enum HierarchyRelation { Yes, No, Unknown }
```

## 2. Frame State / Snapshot API（`semantic::frame`）

```rust
pub struct FrameState { pub locals: LocalVariableState, pub stack: OperandStack }
impl FrameState {
    pub fn new(max_locals: u16, max_stack: u16) -> Self;
    pub fn snapshot(&self) -> FrameSnapshot;
    pub fn restore(snapshot: &FrameSnapshot, max_locals: u16, max_stack: u16)
        -> Result<Self, SemanticError>;
}
#[derive(Serialize)] pub struct FrameSnapshot {
    pub locals: LocalVariableSnapshot,
    pub stack: OperandStackSnapshot,
}
pub fn initialize_frame(context: &MethodContext) -> Result<FrameState, SemanticError>;
```

`FrameSnapshot` 可序列化（serde JSON），作为 M3 传递帧状态的约定载体。

## 3. Instruction Semantic Query API（`semantic::instruction::registry`）

```rust
pub fn semantic_definition(opcode: u8) -> Option<&'static InstructionSemanticDefinition>;
pub struct InstructionSemanticDefinition {
    pub opcode: u8, pub mnemonic: &'static str,
    pub category: InstructionCategory, pub operand: OperandKind,
    pub stack_rule: StackRule, pub local_access: LocalAccessKind,
    pub control: ControlContract, pub exception: ExceptionContract,
    pub version: VersionContract, pub legacy_unsupported: bool,
}
pub enum ControlContract { FallThrough, ConditionalBranch, UnconditionalBranch,
                           Switch, Return, Throw, Subroutine }
```

M3 通过 `control` 契约构建后继，无需重新解码 M1 字节码（消费 `DecodedCode`）。

## 4. Stack Effect API（`semantic::effect`）

```rust
pub enum StackInput { Exact(VerificationType), Category1, Category2, Reference }
pub struct ResolvedStackEffect { pub inputs: Vec<StackInput>, pub outputs: Vec<VerificationType> }
impl ResolvedStackEffect { pub fn slot_delta(&self) -> i64; }
pub fn resolve_fixed(opcode: u8) -> Option<ResolvedStackEffect>;
```

描述符驱动效果（field/invoke/array/ldc）经 `Evaluator` 在常量池上下文中解析。

## 5. Frame Merge API（`semantic::frame::merge`）

```rust
pub enum FrameMergeResult { Merged(FrameState), Incompatible, Unknown }
pub fn merge_frames(left: &FrameState, right: &FrameState,
                    hierarchy: &dyn ClassHierarchy) -> FrameMergeResult;
```

M2 提供单对 merge；多前驱收集与固定点迭代属于 M3。

## 6. Semantic Evaluation API（`semantic::evaluator`）

```rust
pub struct TransitionResult {
    pub fall_through: Option<FrameState>,
    pub branch_successors: Vec<NormalSuccessorState>,
    pub exceptional: Vec<ExceptionalFrameState>,
}
pub struct Evaluator<'a> { /* 绑定 MethodContext + ClassHierarchy + ConstantPool + 异常表 */ }
impl Evaluator<'_> {
    pub fn evaluate(&self, instruction: &RawInstruction, frame: &FrameState)
        -> Result<TransitionResult, SemanticError>;
}
```

失败原子性（不变量 A）：求值在副本上进行，错误不污染输入帧。

## 7. StackMapTable API（`semantic::stackmap`）

```rust
pub struct ResolvedStackMapFrame { pub offset: u32, pub encoding: FrameEncoding,
                                   pub locals: Vec<VerificationType>, pub stack: Vec<VerificationType> }
pub fn rebuild_frames(table: &StackMapTableAttribute, context: &MethodContext,
                      pool: &ConstantPool, decoded: &DecodedCode, limits: &SemanticLimits)
    -> Result<Vec<ResolvedStackMapFrame>, SemanticError>;
pub enum FrameCompatibility { Compatible, Incompatible, Unknown }
pub fn compare_frame(declared: &ResolvedStackMapFrame, derived: &FrameState,
                     hierarchy: &dyn ClassHierarchy) -> FrameCompatibility;
pub enum StackMapPolicy { Required, Optional, Legacy }
pub fn policy_for_version(major: u16) -> StackMapPolicy;
```

## 8. Validation Result API（`semantic::validation`）

```rust
pub enum ValidationStatus { Passed, Failed, Incomplete, Unsupported, Skipped }
impl ValidationStatus {
    pub fn aggregate(statuses: impl IntoIterator<Item = Self>) -> Self;
    // 优先级 Failed > Unsupported > Incomplete > Passed > Skipped；空集 → Skipped
}
pub struct SemanticValidationReport { pub class_name, pub method_name, pub status,
                                      pub checks, pub diagnostics, pub statistics }
pub struct ClassSemanticReport { pub class_name, pub status, pub methods, pub diagnostics }
pub struct SemanticValidator;
impl SemanticValidator {
    pub fn validate_class(class_file: &ClassFile, options: &SemanticOptions) -> ClassSemanticReport;
    pub fn validate_method(class_file: &ClassFile, method: &MethodInfo, options: &SemanticOptions)
        -> SemanticValidationReport;
}
```

## 9. Unknown / Unsupported 保留契约

`SemanticError::is_uncertainty()` 区分“工具无法判定”（Unsupported / MetadataMissing）
与“规范违反”。二者映射为 Warning 诊断，**绝不**伪装成非法或自动 Passed。
`ValidationStatus::Incomplete` / `Unsupported` 在聚合中保留，不被 Passed 覆盖。

## 10. 边界声明

- M2 不构建公共 CFG/基本块/SSA/固定点框架（M3 职责）。
- M2 不执行目标代码，不做源码恢复（M4）。
- M3 复用 `VerificationType`，不复制类型系统；复用 `DecodedCode`，不重新解析字节码。