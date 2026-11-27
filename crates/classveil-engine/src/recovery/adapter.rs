//! M3 → Java Semantic Model adapter (JRX-M4-002 §13, contract §1–§9).
//!
//! This module is the *only* place where recovery touches M1/M2/M3 types:
//! the model in [`super::model`] stays a pure Java language model, so a
//! later bytecode-format change can never leak into the language layer
//! (frozen plan decision 1). The mapping follows §13.2 row by row, and
//! the adapter deliberately produces *inputs*, not recovered structures —
//! expressions, statements and regions belong to M4-B … M4-F.
//!
//! Three rules constrain every function here:
//!
//! * the adapter never changes an M3 conclusion (§13.1), it only
//!   re-labels it, so an `Inferred` type stays `Inferred` and a
//!   `Conservative` one never becomes exact;
//! * M3 status decides what may be consumed at all (frozen plan decision
//!   4, contract §2): `Failed` yields no method body, `Unsupported`
//!   yields method-level degradation, `Partial` yields the available
//!   artifacts plus local uncertainty;
//! * declarations are assembled from metadata alone, so a class whose
//!   methods cannot be analyzed still yields a complete skeleton.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::analysis::AnalysisStatus;
use crate::analysis::dominance::DominanceInfo;
use crate::analysis::loop_::LoopForest;
use crate::analysis::orchestration::MethodAnalysisResult;
use crate::analysis::type_analysis::{TypeConfidence, TypePropagationResult, TypeProvenance};
use crate::classfile::AttributeInfo;
use crate::classfile::attribute::annotation::{Annotation, ElementValue, ElementValuePair};
use crate::classfile::attribute::simple::{
    BootstrapMethodsAttribute, ExceptionsAttribute, LocalVariableEntry, MethodParameter,
    SourceFileAttribute,
};
use crate::classfile::bytecode::InstructionOperands;
use crate::classfile::code::CodeAttribute;
use crate::classfile::constant_pool::{ConstantPool, ConstantPoolEntry, ConstantPoolIndex};
use crate::classfile::descriptor::{
    BaseType, FieldType, MethodDescriptor, ReturnType, parse_field_descriptor,
    parse_method_descriptor,
};
use crate::classfile::structure::{
    ClassAccessFlags, ClassFile, FieldInfo, MethodInfo, field_flags, method_flags,
};
use crate::classfile::{AttributeKind, KnownAttribute};

use super::codes;
use super::model::declarations::{
    AnnotationVisibility, DeclarationKind, JavaAnnotationElement, JavaAnnotationSemantic,
    JavaClassKind, JavaClassSemantic, JavaFieldSemantic, JavaMethodKind, JavaMethodSemantic,
    JavaModifier, JavaModifierSet, JavaParameterSemantic, SignatureFacts, binary_name_of,
    classify_class, source_type_name, split_binary_name,
};
use super::model::identity::{JavaDeclarationId, JavaTypeId, SemanticIdBuilder};
use super::model::provenance::{
    SemanticConfidence, SemanticNodeStatus, SemanticOrigin, SemanticUncertainty, SourceOrigin,
    UncertaintyReason,
};
use super::model::semantics::JavaConstantSemantic;
use super::model::types::{
    JavaArrayType, JavaClassType, JavaTypeKind, JavaTypeRef, JavaTypeSemantic, JavaTypeTable,
    PrimitiveType, TypeOrigin, TypeResolutionStatus,
};
use super::model::{JavaSemanticModel, SemanticModelStatus};
use super::{RecoveryDiagnostic, RecoveryStage, RecoveryStatus, translate_diagnostic};

/// M3 and M2 artifact types the later recovery stages consume *through*
/// this module.
///
/// Re-exporting them here keeps the module-doc rule (frozen plan decision
/// 1: the adapter is the only place recovery touches M1/M2/M3 types)
/// literally true: `expression`, `statement` and the rest name these
/// types through [`super::adapter`], never by reaching into
/// `crate::analysis` or `crate::semantic` on their own.
pub use crate::analysis::cfg::BasicBlockId;
pub use crate::analysis::defuse::{DefSite, DefUseInfo, UseSite};
pub use crate::analysis::ir::{
    ArrayOpKind, BlockParamSource, FieldAccessKind, InvokeKind, IrConstant, IrOperation,
    IrTerminator, IrValue, Lifted, MethodIR, SourceMapping, ValueId,
};
pub use crate::analysis::ssa::{SsaBlock, SsaFunction, SsaKey};
pub use crate::analysis::type_analysis::TypeState;
pub use crate::semantic::effect::{FieldAccess, MethodInvocation};
pub use crate::semantic::types::verification_type::{ReferenceClassType, VerificationType};

/// Parameter access flags (JVMS 4.7.18).
mod param_flags {
    /// `ACC_FINAL`
    pub const FINAL: u16 = 0x0010;
    /// `ACC_SYNTHETIC`
    pub const SYNTHETIC: u16 = 0x1000;
    /// `ACC_MANDATED`
    pub const MANDATED: u16 = 0x8000;
}

/// How the adapter may consume one method's M3 artifacts (frozen plan
/// decision 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum InputConsumption {
    /// Every artifact needed by R2 … R6 is present.
    Full,
    /// Some artifacts are missing; recover from what exists and mark the
    /// gaps as uncertainty.
    PartialArtifacts,
    /// M3 hit a capability boundary: keep the declaration, degrade the
    /// method body as a whole.
    Degraded,
    /// M3 failed: no method body may be produced at all.
    Rejected,
    /// M3 was cancelled or skipped: downstream stages must stop.
    Stopped,
}

impl InputConsumption {
    /// Derives the consumption rule from the translated status.
    pub fn from_status(status: RecoveryStatus) -> Self {
        match status {
            RecoveryStatus::Complete | RecoveryStatus::Approximate => Self::Full,
            RecoveryStatus::Partial => Self::PartialArtifacts,
            RecoveryStatus::Unsupported => Self::Degraded,
            RecoveryStatus::Failed => Self::Rejected,
            RecoveryStatus::Cancelled => Self::Stopped,
        }
    }

    /// Whether the body-producing stages may run at all.
    pub fn accepts_body(self) -> bool {
        matches!(self, Self::Full | Self::PartialArtifacts)
    }

    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::PartialArtifacts => "partial-artifacts",
            Self::Degraded => "degraded",
            Self::Rejected => "rejected",
            Self::Stopped => "stopped",
        }
    }
}

/// One `LocalVariableTable`/`LocalVariableTypeTable` entry, pre-resolved
/// to strings (JRX-M4-007 §7.2 naming input).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DebugVariableFact {
    /// Local slot.
    pub slot: u16,
    /// Declared name.
    pub name: String,
    /// Descriptor or generic-signature text of the slot type.
    pub descriptor: String,
    /// Whether the entry came from `LocalVariableTypeTable`.
    pub from_type_table: bool,
    /// First bytecode offset of the live range.
    pub start_offset: u32,
    /// Length of the live range in bytes.
    pub length: u32,
}

/// One `exception_table` entry, pre-resolved (JRX-M4-006 §6 input).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProtectedRegionFact {
    /// Inclusive start offset.
    pub start_offset: u32,
    /// Exclusive end offset.
    pub end_offset: u32,
    /// Handler entry offset.
    pub handler_offset: u32,
    /// Catch type internal name; `None` means catch-all (`finally`).
    pub catch_type: Option<String>,
}

/// Everything the recovery stages need about one method, adapted from M3
/// (JRX-M4-002 §13.2, `MethodAnalysisResult` → semantic input).
///
/// Artifacts are optional by design: M3 legitimately leaves individual
/// stages out on `Partial`, so a stage must probe availability rather
/// than assume the aggregate status.
#[derive(Debug, Clone, PartialEq)]
pub struct MethodSemanticInput {
    /// `Class.name:descriptor` diagnostic label from M3.
    pub method_label: String,
    /// Identity context for derived identifiers (the same label).
    pub method_context: String,
    /// Raw M3 status, preserved so the mapping stays auditable.
    pub analysis_status: AnalysisStatus,
    /// Translated recovery status.
    pub recovery_status: RecoveryStatus,
    /// Consumption rule derived from the status.
    pub consumption: InputConsumption,
    /// Stackless IR, when lifted.
    pub ir: Option<MethodIR>,
    /// SSA form, when built.
    pub ssa: Option<SsaFunction>,
    /// Def-use chains, when built.
    pub def_use: Option<DefUseInfo>,
    /// Dominance and post-dominance, when computed.
    pub dominance: Option<DominanceInfo>,
    /// Loop forest, when computed.
    pub loops: Option<LoopForest>,
    /// Propagated types, when propagated.
    pub types: Option<TypePropagationResult>,
    /// Protected regions from the `Code` attribute, in file order.
    pub protected_regions: Vec<ProtectedRegionFact>,
    /// Debug metadata entries, in file order per table.
    pub debug_variables: Vec<DebugVariableFact>,
    /// The offsets at which an unnamed local lifetime of one slot begins, per
    /// slot and in offset order (JLS 6.4, read with JRX-M4-007 §7.2).
    pub slot_fragments: BTreeMap<u16, Vec<u32>>,
    /// Generic `Signature` text of the declaring class's own fields, keyed by
    /// field name. A field read's descriptor is erased, so the type arguments
    /// a generic receiver proves are only readable here (JVMS 4.7.9, §9.4).
    pub field_signatures: BTreeMap<String, String>,
    /// Declared thrown types (`Exceptions` attribute).
    pub thrown_types: Vec<String>,
    /// `max_locals` slot count of the code attribute.
    pub max_locals: u16,
    /// Internal name of the class declaring the method (JRX-M4-003 §8.5,
    /// §8.7: telling an own-class call from a cross-class one, and
    /// `this(...)` from `super(...)`, needs the declaring type).
    pub owner_class: String,
    /// Internal name of the super class, `None` for `java/lang/Object`.
    pub super_class: Option<String>,
    /// Method name (`<init>` included).
    pub method_name: String,
    /// Method descriptor text.
    pub method_descriptor: String,
    /// Whether the method is `static` (no `this` slot to reference).
    pub method_is_static: bool,
    /// Loadable constants the method's IR references, keyed by constant
    /// pool index (JRX-M4-003 §8.1). Only the entries the IR actually
    /// materializes are resolved, so the map stays proportional to the
    /// method rather than to the pool.
    pub constants: BTreeMap<u32, JavaConstantSemantic>,
    /// `invokedynamic` call sites of the method, keyed by
    /// `name:descriptor` (JRX-M4-003 §13.2, §14.4).
    ///
    /// Bootstrap methods are *read*, never executed; several constant
    /// pool entries can share one descriptor while pointing at different
    /// bootstraps, hence the value is a list and
    /// [`MethodSemanticInput::dynamic_site`] only answers when that list
    /// agrees on a single fact.
    pub dynamic_sites: BTreeMap<String, Vec<DynamicSiteFact>>,
    /// Decoded instructions of the method in offset order
    /// (JRX-M4-003 §8.9). The IR deliberately does not carry every
    /// operand the JVM bytecode has (`instanceof` loses its tested type,
    /// a conditional branch loses its comparison operator), so recovery
    /// reads those two facts from M1's own decode instead of guessing
    /// them. Empty when the class file was parsed without bytecode
    /// decoding, which only degrades those constructs.
    pub instructions: Vec<InstructionFact>,
    /// Findings translated into the recovery track.
    pub diagnostics: Vec<RecoveryDiagnostic>,
    /// Local uncertainties attached to the method as a whole.
    pub uncertainties: Vec<SemanticUncertainty>,
}

impl MethodSemanticInput {
    /// Whether SSA-based expression recovery can run.
    pub fn has_ssa(&self) -> bool {
        self.ssa.is_some()
    }

    /// Whether IR-based statement recovery can run.
    pub fn has_ir(&self) -> bool {
        self.ir.is_some()
    }

    /// Whether control-flow structuring has the dominance facts it needs.
    pub fn has_control_facts(&self) -> bool {
        self.dominance.is_some()
    }

    /// Whether any body-producing stage may consume this input.
    pub fn body_allowed(&self) -> bool {
        self.consumption.accepts_body() && self.has_ir()
    }

    /// The store offsets where the unnamed lifetimes of one slot begin.
    pub fn slot_fragment_starts(&self, slot: u16) -> &[u32] {
        self.slot_fragments.get(&slot).map_or(&[], Vec::as_slice)
    }

    /// Whether the store at `offset` takes the slot over from the lifetime
    /// before it, which is the write that declares a variable rather than
    /// assigning to one (§9.4).
    pub fn starts_slot_fragment(&self, slot: u16, offset: u32) -> bool {
        self.slot_fragment_starts(slot).contains(&offset)
    }

    /// How many unnamed lifetimes of the slot started at or before `offset`,
    /// less one: the number the slot's synthetic name carries (§8.10). Reads
    /// and declarations derive it from the same table, so they cannot
    /// disagree about which variable an offset belongs to.
    pub fn slot_fragment_index(&self, slot: u16, offset: u32) -> usize {
        self.slot_fragment_starts(slot)
            .partition_point(|start| *start <= offset)
            .saturating_sub(1)
    }

    /// Looks up the debug fact live for one slot at one offset.
    pub fn debug_name_for(&self, slot: u16, offset: u32) -> Option<&DebugVariableFact> {
        self.debug_variables
            .iter()
            .find(|fact| fact.slot == slot && covers(fact, offset))
    }

    /// Looks up the name a *store* to one slot at one offset writes.
    ///
    /// A store that brings a variable into scope sits immediately before the
    /// debug range `javac` emits for it — the range starts at the next
    /// instruction, so [`Self::debug_name_for`] (which needs the offset inside
    /// the range) misses it and the target would render as a marker. This
    /// accepts a range already live at `offset` (a later assignment) or the
    /// first range for the slot beginning within one store instruction of it
    /// (`astore`/`lstore`/`wide` are at most four bytes), which is the variable
    /// the store defines (§8.10).
    pub fn debug_name_for_store(&self, slot: u16, offset: u32) -> Option<&DebugVariableFact> {
        self.debug_variables
            .iter()
            .filter(|fact| fact.names_store(slot, offset))
            .min_by_key(|fact| fact.start_offset)
    }

    /// Type conclusion for one SSA value, when propagation produced one.
    pub fn type_state(&self, value: u32) -> Option<&TypeState> {
        self.types.as_ref()?.per_value.get(&value)
    }

    /// Constant-pool fact materialized by one `ldc` family instruction.
    pub fn constant_at(&self, index: u32) -> Option<&JavaConstantSemantic> {
        self.constants.get(&index)
    }

    /// The decoded instruction starting at one bytecode offset.
    ///
    /// Uses a binary search over the (sorted) instruction starts, so no
    /// second index has to be materialized per method.
    pub fn instruction_at(&self, offset: u32) -> Option<&InstructionFact> {
        self.instructions
            .binary_search_by_key(&offset, |fact| fact.offset)
            .ok()
            .map(|index| &self.instructions[index])
    }

    /// The tested type of an `instanceof` at one offset, when the decode
    /// carries it (JRX-M4-003 §8.9).
    pub fn instanceof_type(&self, offset: u32) -> Option<&str> {
        let fact = self.instruction_at(offset)?;
        if fact.opcode != 0xc1 {
            return None;
        }
        fact.class_name.as_deref()
    }

    /// The target type of a `checkcast` at one offset, when the decode
    /// carries it (JRX-M4-003 §9.4).
    pub fn checkcast_type(&self, offset: u32) -> Option<&str> {
        let fact = self.instruction_at(offset)?;
        if fact.opcode != 0xc0 {
            return None;
        }
        fact.class_name.as_deref()
    }

    /// The single bootstrap fact of one dynamic call site, when the call
    /// site resolves to exactly one interpretation.
    pub fn dynamic_site(&self, name: &str, descriptor: &str) -> Option<&DynamicSiteFact> {
        let facts = self
            .dynamic_sites
            .get(&dynamic_site_key(name, descriptor))?
            .as_slice();
        if facts.len() == 1 {
            Some(&facts[0])
        } else {
            None
        }
    }

    /// Whether one dynamic call site has competing bootstrap facts.
    pub fn dynamic_site_is_ambiguous(&self, name: &str, descriptor: &str) -> bool {
        self.dynamic_sites
            .get(&dynamic_site_key(name, descriptor))
            .is_some_and(|facts| facts.len() > 1)
    }
}

/// Key of the dynamic call-site fact table.
fn dynamic_site_key(name: &str, descriptor: &str) -> String {
    format!("{name}:{descriptor}")
}

/// One decoded instruction, reduced to the facts recovery may consume
/// (JRX-M4-003 §8.9).
///
/// This is *not* a re-decode and not a re-validation: it republishes
/// what M1's decoder already produced for the `Code` attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstructionFact {
    /// Offset of the instruction inside Code.
    pub offset: u32,
    /// Raw opcode.
    pub opcode: u8,
    /// Constant pool index the operand names, when it names one.
    pub cp_index: Option<u32>,
    /// Binary name of the class the operand denotes, when it is a
    /// `CONSTANT_Class` reference (`instanceof`, `checkcast`, `new`).
    pub class_name: Option<String>,
    /// Integer case keys of a `tableswitch`/`lookupswitch`, in exactly the
    /// order JRX-M3-006's `IrTerminator::Switch::cases` uses: `low..=high`
    /// for a `tableswitch` and the pair keys for a `lookupswitch`
    /// (JRX-M4-005 §10.4). Empty for every other instruction, and for a
    /// switch whose operands the M1 decode did not carry.
    pub switch_keys: Vec<i32>,
}

/// Republishes M1's decoded instruction stream for one method.
///
/// Returns an empty vector when the class file was parsed without
/// bytecode decoding; callers then degrade the constructs whose operand
/// only the bytecode carries.
pub fn instruction_facts(
    class_file: &ClassFile,
    code: Option<&CodeAttribute>,
) -> Vec<InstructionFact> {
    let Some(decoded) = code.and_then(|code| code.bytecode.as_ref()) else {
        return Vec::new();
    };
    decoded
        .instructions
        .iter()
        .map(|instruction| {
            let index = match instruction.operands {
                InstructionOperands::ConstantPool(index)
                | InstructionOperands::InvokeInterface { index, .. }
                | InstructionOperands::InvokeDynamic { index, .. }
                | InstructionOperands::Type(index)
                | InstructionOperands::MultiANewArray { index, .. } => Some(index),
                _ => None,
            };
            InstructionFact {
                offset: instruction.offset,
                opcode: instruction.opcode,
                cp_index: index.map(|index| u32::from(index.0)),
                class_name: index
                    .and_then(|index| class_file.constant_pool.class_name(index))
                    .map(str::to_string),
                switch_keys: switch_keys(&instruction.operands),
            }
        })
        .collect()
}

/// The case keys of one switch operand, aligned with the jump-table order
/// M3 used for `IrTerminator::Switch::cases` (JRX-M4-005 §10.4).
fn switch_keys(operands: &InstructionOperands) -> Vec<i32> {
    match operands {
        InstructionOperands::TableSwitch { low, high, .. } => {
            let span = i64::from(*high)
                .saturating_sub(i64::from(*low))
                .saturating_add(1);
            if span <= 0 {
                return Vec::new();
            }
            (0..span)
                .map(|step| low.saturating_add(i32::try_from(step).unwrap_or(i32::MAX)))
                .collect()
        }
        InstructionOperands::LookupSwitch { pairs, .. } => {
            pairs.iter().map(|(key, _)| *key).collect()
        }
        _ => Vec::new(),
    }
}

/// One statically read `invokedynamic` call-site fact (JRX-M4-003 §14.4).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DynamicSiteFact {
    /// InvokeDynamic method name.
    pub name: String,
    /// Call-site descriptor.
    pub descriptor: String,
    /// Bootstrap method owner internal name, `None` when unreadable.
    pub bootstrap_owner: Option<String>,
    /// Bootstrap method name.
    pub bootstrap_name: String,
    /// Bootstrap method descriptor.
    pub bootstrap_descriptor: String,
    /// `reference_kind` of the bootstrap method handle (JVMS 4.4.8).
    pub bootstrap_kind: u8,
    /// Static bootstrap arguments in file order.
    pub arguments: Vec<DynamicArgumentFact>,
}

impl DynamicSiteFact {
    /// `java.lang.invoke.StringConcatFactory` bootstrap?
    pub fn is_string_concat(&self) -> bool {
        self.bootstrap_owner.as_deref() == Some("java/lang/invoke/StringConcatFactory")
    }

    /// `java.lang.invoke.LambdaMetafactory` bootstrap?
    pub fn is_lambda_metafactory(&self) -> bool {
        self.bootstrap_owner.as_deref() == Some("java/lang/invoke/LambdaMetafactory")
    }

    /// The `String` recipe argument of a concatenation bootstrap, when
    /// exactly one is present and no argument failed to resolve.
    pub fn concat_recipe(&self) -> Option<&str> {
        if !self.is_string_concat() {
            return None;
        }
        let mut recipe = None;
        for argument in &self.arguments {
            match argument {
                DynamicArgumentFact::String(text) => {
                    if recipe.is_some() {
                        return None;
                    }
                    recipe = Some(text.as_str());
                }
                DynamicArgumentFact::Unresolved => return None,
                _ => {}
            }
        }
        recipe
    }

    /// The implementation method handle among the static arguments
    /// (JRX-M4-003 §14.4). `metafactory` passes the SAM method type
    /// first, so the handle is found by what it is, never by position:
    /// `Lambdas.class` shows `#51 MethodType ()V`, `#52 MethodHandle
    /// invokestatic Lambdas.lambda$task$0`, then the instantiated type.
    pub fn implementation_handle(&self) -> Option<&DynamicArgumentFact> {
        self.arguments
            .iter()
            .find(|argument| matches!(argument, DynamicArgumentFact::MethodHandle { .. }))
    }

    /// The SAM method type of a functional-interface site (§14.4 lists
    /// it as its own piece of evidence, and it is the first argument).
    pub fn sam_method_type(&self) -> Option<&str> {
        match self.arguments.first() {
            Some(DynamicArgumentFact::MethodType(descriptor)) => Some(descriptor.as_str()),
            _ => None,
        }
    }
}

/// One static bootstrap argument, resolved as far as the class file
/// allows without executing anything (JRX-M4-003 §13.2 rule 2).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum DynamicArgumentFact {
    /// `CONSTANT_String`.
    String(String),
    /// `CONSTANT_Integer`.
    Int(i32),
    /// `CONSTANT_Long`.
    Long(i64),
    /// `CONSTANT_Float`.
    Float(f32),
    /// `CONSTANT_Double`.
    Double(f64),
    /// `CONSTANT_Class`: binary name of the referenced type.
    Class(String),
    /// `CONSTANT_MethodHandle`.
    MethodHandle {
        /// `reference_kind` (1–9).
        kind: u8,
        /// Owner internal name, `None` when unreadable.
        owner: Option<String>,
        /// Member name.
        name: String,
        /// Member descriptor.
        descriptor: String,
    },
    /// `CONSTANT_MethodType`: the method descriptor text.
    MethodType(String),
    /// Entry the class file does not resolve; callers must degrade
    /// instead of guessing.
    Unresolved,
}

fn covers(fact: &DebugVariableFact, offset: u32) -> bool {
    let end = fact.start_offset.saturating_add(fact.length);
    offset >= fact.start_offset && offset < end
}

impl DebugVariableFact {
    /// Whether this row is the one a store to `slot` at `offset` brings into
    /// scope: the range covers the write, or begins within one store
    /// instruction of it (`astore`/`lstore`/`wide` are at most four bytes).
    ///
    /// This is the whole of
    /// [`MethodSemanticInput::debug_name_for_store`], kept as one predicate so
    /// the naming of a lifetime and the counting of a slot's lifetimes cannot
    /// disagree about which offsets the metadata already spells (§8.10, §9.4).
    fn names_store(&self, slot: u16, offset: u32) -> bool {
        self.slot == slot
            && (covers(self, offset)
                || (self.start_offset >= offset && self.start_offset <= offset.saturating_add(4)))
    }
}

/// Adapts one M3 method result into the recovery input record.
///
/// The status mapping is the frozen decision-4 matrix; artifact
/// availability is checked separately, because a `Partial` result still
/// has to say *which* artifacts are missing.
pub fn adapt_method_analysis(
    class_file: &ClassFile,
    method: &MethodInfo,
    analysis: &MethodAnalysisResult,
) -> MethodSemanticInput {
    let recovery_status = RecoveryStatus::from_analysis(analysis.status);
    let consumption = InputConsumption::from_status(recovery_status);
    let mut diagnostics: Vec<RecoveryDiagnostic> = analysis
        .diagnostics
        .iter()
        .map(|diagnostic| translate_diagnostic(RecoveryStage::Adapt, diagnostic))
        .collect();
    let mut uncertainties = Vec::new();

    match consumption {
        InputConsumption::Full => {}
        InputConsumption::PartialArtifacts => {
            for missing in missing_artifacts(analysis) {
                uncertainties.push(SemanticUncertainty::new(
                    UncertaintyReason::MissingMetadata,
                    format!(
                        "M3 artifact {missing} is unavailable for {}",
                        analysis.method
                    ),
                    vec![SourceOrigin::Inferred],
                ));
            }
        }
        InputConsumption::Degraded => {
            diagnostics.push(RecoveryDiagnostic::warning(
                RecoveryStage::Adapt,
                codes::RCV_ADAPT_003,
                format!(
                    "M3 reported {} for {}; the method body is degraded",
                    status_tag(analysis.status),
                    analysis.method
                ),
            ));
            uncertainties.push(SemanticUncertainty::new(
                UncertaintyReason::UnsupportedOpcodeSemantics,
                format!(
                    "M3 status {} forbids method-body recovery",
                    status_tag(analysis.status)
                ),
                vec![SourceOrigin::Inferred],
            ));
        }
        InputConsumption::Rejected => diagnostics.push(RecoveryDiagnostic::new(
            RecoveryStage::Adapt,
            codes::RCV_ADAPT_002,
            format!(
                "M3 analysis failed for {}; no method body will be generated",
                analysis.method
            ),
        )),
        InputConsumption::Stopped => diagnostics.push(RecoveryDiagnostic::info(
            RecoveryStage::Adapt,
            codes::RCV_ADAPT_005,
            format!(
                "M3 did not complete the analysis of {}; downstream stages stop",
                analysis.method
            ),
        )),
    }

    // A missing artifact is an adaptation finding, never a new failure:
    // the recovery degrades instead of inventing structure.
    if consumption.accepts_body() && analysis.ir.is_none() {
        diagnostics.push(RecoveryDiagnostic::warning(
            RecoveryStage::Adapt,
            codes::RCV_ADAPT_001,
            format!(
                "no IR artifact for {}; statement recovery is skipped",
                analysis.method
            ),
        ));
    }

    let code = crate::semantic::input::code_attribute(method);
    let protected_regions = code.map_or_else(Vec::new, |code| {
        code.exception_table
            .iter()
            .map(|handler| ProtectedRegionFact {
                start_offset: u32::from(handler.start_pc),
                end_offset: u32::from(handler.end_pc),
                handler_offset: u32::from(handler.handler_pc),
                catch_type: handler
                    .catch_type
                    .and_then(|index| class_file.constant_pool.class_name(index))
                    .map(str::to_string),
            })
            .collect()
    });

    let debug_variables = code.map_or_else(Vec::new, |code| debug_facts(class_file, code));
    let slot_fragments = slot_fragment_starts(
        analysis.ir.as_ref(),
        analysis.ssa.as_ref(),
        analysis.types.as_ref(),
        &debug_variables,
    );

    MethodSemanticInput {
        method_label: analysis.method.clone(),
        method_context: analysis.method.clone(),
        analysis_status: analysis.status,
        recovery_status,
        consumption,
        ir: analysis.ir.clone(),
        ssa: analysis.ssa.clone(),
        def_use: analysis.def_use.clone(),
        dominance: analysis.dominance.clone(),
        loops: analysis.loops.clone(),
        types: analysis.types.clone(),
        protected_regions,
        debug_variables,
        slot_fragments,
        field_signatures: field_signature_texts(class_file),
        thrown_types: exceptions_attribute(&method.attributes)
            .map_or_else(Vec::new, |exceptions| {
                resolved_names(class_file, &exceptions.exception_index_table)
            }),
        max_locals: code.map_or(0, |code| code.max_locals),
        owner_class: class_file.class_name().unwrap_or_default().to_string(),
        super_class: class_file
            .super_class
            .and_then(|index| class_file.constant_pool.class_name(index))
            .map(str::to_string),
        method_name: resolved(class_file, method.name_index, "<unknown>"),
        method_descriptor: resolved(class_file, method.descriptor_index, "<unknown>"),
        method_is_static: method.access_flags & method_flags::STATIC != 0,
        constants: referenced_constants(class_file, analysis.ir.as_ref()),
        dynamic_sites: dynamic_site_facts(
            class_file,
            analysis.ir.as_ref(),
            code.map(|c| c.code.as_slice()),
        ),
        instructions: instruction_facts(class_file, code),
        diagnostics,
        uncertainties,
    }
}

/// Resolves the constant pool entries the method IR materializes
/// (JRX-M4-003 §8.1 input).
///
/// Driving off the IR instead of walking the whole pool keeps the map
/// scoped to this method and keeps the iteration order stable.
pub fn referenced_constants(
    class_file: &ClassFile,
    ir: Option<&MethodIR>,
) -> BTreeMap<u32, JavaConstantSemantic> {
    let mut constants = BTreeMap::new();
    let Some(ir) = ir else {
        return constants;
    };
    for value in &ir.values {
        let IrOperation::Constant(IrConstant::Reference(index)) = &value.operation else {
            continue;
        };
        if let Some(fact) = constant_semantic(&class_file.constant_pool, *index) {
            constants.insert(u32::from(index.0), fact);
        }
    }
    constants
}

/// Reads the bootstrap metadata of every dynamic call site the method IR
/// contains, without ever executing a bootstrap method (JRX-M4-003
/// §13.2, §14.4, §14.6).
pub fn dynamic_site_facts(
    class_file: &ClassFile,
    ir: Option<&MethodIR>,
    code_bytes: Option<&[u8]>,
) -> BTreeMap<String, Vec<DynamicSiteFact>> {
    let mut sites = BTreeMap::new();
    let Some(ir) = ir else {
        return sites;
    };
    let bootstrap_methods = bootstrap_method_table(class_file);
    let descriptors = invoke_dynamic_descriptors(class_file);
    for value in &ir.values {
        let IrOperation::Call {
            kind: InvokeKind::Dynamic,
            site,
            ..
        } = &value.operation
        else {
            continue;
        };
        let Some(site_descriptor) =
            method_descriptor_text(&site.parameters, site.return_type.as_ref())
        else {
            continue;
        };
        let key = dynamic_site_key(&site.name, &site_descriptor);
        // The IR keeps no constant pool index, so the call-site descriptor
        // is the identity: match every InvokeDynamic entry with the same
        // name and descriptor and merge the facts they agree on.
        let mut facts: Vec<DynamicSiteFact> = Vec::new();
        // Fast path: when code bytes are available, use the bytecode offset to
        // identify the exact CP index and avoid false ambiguity.
        if let Some(cp_index) = code_bytes
            .and_then(|bytes| cp_index_at_invokedynamic(bytes, value.source.bytecode_offset))
            && let Some(fact) = dynamic_site_fact(class_file, cp_index, bootstrap_methods)
        {
            facts.push(fact);
        }
        if facts.is_empty() {
            for index in descriptors
                .get(&(site.name.clone(), key.clone()))
                .into_iter()
                .flatten()
            {
                if let Some(fact) = dynamic_site_fact(class_file, *index, bootstrap_methods)
                    .filter(|fact| !facts.contains(fact))
                {
                    facts.push(fact);
                }
            }
        }
        if !facts.is_empty() {
            sites.insert(key, facts);
        }
    }
    sites
}

/// Extracts the constant-pool index from an `invokedynamic` instruction at
/// the given bytecode offset. Returns `None` when the offset is out of
/// bounds or the opcode is not 0xBA.
fn cp_index_at_invokedynamic(bytes: &[u8], offset: u32) -> Option<ConstantPoolIndex> {
    let at = usize::try_from(offset).ok()?;
    // invokedynamic: 0xBA index1 index2 (3 bytes)
    if bytes.get(at) != Some(&0xBA) {
        return None;
    }
    let hi = u16::from(*bytes.get(at + 1)?);
    let lo = u16::from(*bytes.get(at + 2)?);
    let index = (hi << 8) | lo;
    Some(ConstantPoolIndex(index))
}

/// The `BootstrapMethods` table of the class, when present.
fn bootstrap_method_table(class_file: &ClassFile) -> Option<&BootstrapMethodsAttribute> {
    known_attributes(&class_file.attributes).find_map(|attribute| {
        if let KnownAttribute::BootstrapMethods(methods) = attribute {
            Some(methods)
        } else {
            None
        }
    })
}

/// Every InvokeDynamic entry grouped by `(name, "name:descriptor")`.
fn invoke_dynamic_descriptors(
    class_file: &ClassFile,
) -> BTreeMap<(String, String), Vec<ConstantPoolIndex>> {
    let mut grouped: BTreeMap<(String, String), Vec<ConstantPoolIndex>> = BTreeMap::new();
    for (index, entry) in class_file.constant_pool.entries() {
        let ConstantPoolEntry::InvokeDynamic {
            name_and_type_index,
            ..
        } = entry
        else {
            continue;
        };
        let Some(ConstantPoolEntry::NameAndType {
            name_index,
            descriptor_index,
        }) = class_file.constant_pool.get(*name_and_type_index)
        else {
            continue;
        };
        let (Some(name), Some(descriptor)) = (
            class_file.constant_pool.utf8(*name_index),
            class_file.constant_pool.utf8(*descriptor_index),
        ) else {
            continue;
        };
        grouped
            .entry((name.to_string(), dynamic_site_key(name, descriptor)))
            .or_default()
            .push(index);
    }
    grouped
}

/// Rebuilds a method descriptor text from resolved parameter and return
/// types so dynamic sites can be matched against the constant pool
/// (also the source of [`super::model::semantics::JavaMethodReference`]
/// descriptor text).
///
/// `None` when a type has no descriptor spelling (`Top`, `Null`,
/// return-address and uninitialized shapes are never legal in a real
/// descriptor): the call site is then simply left without facts, which
/// makes the downstream recovery degrade instead of mis-matching.
pub fn method_descriptor_text(
    parameters: &[VerificationType],
    return_type: Option<&VerificationType>,
) -> Option<String> {
    let mut text = String::from("(");
    for parameter in parameters {
        text.push_str(&descriptor_of(parameter)?);
    }
    text.push(')');
    match return_type {
        Some(value) => text.push_str(&descriptor_of(value)?),
        None => text.push('V'),
    }
    Some(text)
}

/// Verification type back into its field-descriptor spelling.
fn descriptor_of(value: &VerificationType) -> Option<String> {
    match value {
        VerificationType::Integer => Some("I".to_string()),
        VerificationType::Float => Some("F".to_string()),
        VerificationType::Long => Some("J".to_string()),
        VerificationType::Double => Some("D".to_string()),
        // Arrays, classes and interfaces all carry their own exact
        // descriptor text; re-spelling them here would drift.
        VerificationType::Object(object) => Some(object.to_descriptor()),
        // No Java descriptor exists for these machine states.
        VerificationType::Null
        | VerificationType::Top
        | VerificationType::ReturnAddress
        | VerificationType::UninitializedThis
        | VerificationType::Uninitialized(_) => None,
    }
}

/// Resolves one InvokeDynamic entry into its bootstrap facts.
fn dynamic_site_fact(
    class_file: &ClassFile,
    index: ConstantPoolIndex,
    bootstrap_methods: Option<&BootstrapMethodsAttribute>,
) -> Option<DynamicSiteFact> {
    let ConstantPoolEntry::InvokeDynamic {
        bootstrap_method_attr_index,
        name_and_type_index,
    } = class_file.constant_pool.get(index)?
    else {
        return None;
    };
    let (name, descriptor) = name_and_type_text(class_file, *name_and_type_index)?;
    let methods = bootstrap_methods?;
    let method = methods
        .methods
        .get(usize::from(*bootstrap_method_attr_index))?;
    let ConstantPoolEntry::MethodHandle {
        reference_kind,
        reference_index,
    } = class_file.constant_pool.get(method.bootstrap_method_ref)?
    else {
        return None;
    };
    let (bootstrap_owner, bootstrap_name, bootstrap_descriptor) =
        member_facts(class_file, *reference_index);
    let arguments = method
        .bootstrap_arguments
        .iter()
        .map(|argument| dynamic_argument_fact(class_file, *argument))
        .collect();
    Some(DynamicSiteFact {
        name,
        descriptor,
        bootstrap_owner,
        bootstrap_name,
        bootstrap_descriptor,
        bootstrap_kind: *reference_kind,
        arguments,
    })
}

/// `(name, descriptor)` of a NameAndType entry.
fn name_and_type_text(
    class_file: &ClassFile,
    index: ConstantPoolIndex,
) -> Option<(String, String)> {
    let ConstantPoolEntry::NameAndType {
        name_index,
        descriptor_index,
    } = class_file.constant_pool.get(index)?
    else {
        return None;
    };
    Some((
        class_file.constant_pool.utf8(*name_index)?.to_string(),
        class_file
            .constant_pool
            .utf8(*descriptor_index)?
            .to_string(),
    ))
}

/// Owner, name and descriptor behind a method-handle reference index.
fn member_facts(
    class_file: &ClassFile,
    index: ConstantPoolIndex,
) -> (Option<String>, String, String) {
    let pool = &class_file.constant_pool;
    let (class_index, name_and_type_index) = match pool.get(index) {
        Some(
            ConstantPoolEntry::Methodref {
                class_index,
                name_and_type_index,
            }
            | ConstantPoolEntry::InterfaceMethodref {
                class_index,
                name_and_type_index,
            },
        ) => (*class_index, *name_and_type_index),
        _ => return (None, String::new(), String::new()),
    };
    let owner = pool.class_name(class_index).map(str::to_string);
    let (name, descriptor) =
        name_and_type_text(class_file, name_and_type_index).unwrap_or_default();
    (owner, name, descriptor)
}

/// Resolves one bootstrap static argument (JRX-M4-003 §14.6: metadata
/// analysis only).
fn dynamic_argument_fact(class_file: &ClassFile, index: ConstantPoolIndex) -> DynamicArgumentFact {
    let pool = &class_file.constant_pool;
    match pool.get(index) {
        Some(ConstantPoolEntry::Integer { bits }) => DynamicArgumentFact::Int(*bits as i32),
        Some(ConstantPoolEntry::Float { bits }) => {
            DynamicArgumentFact::Float(f32::from_bits(*bits))
        }
        Some(ConstantPoolEntry::Long { bits }) => DynamicArgumentFact::Long(*bits as i64),
        Some(ConstantPoolEntry::Double { bits }) => {
            DynamicArgumentFact::Double(f64::from_bits(*bits))
        }
        Some(ConstantPoolEntry::String { string_index }) => {
            DynamicArgumentFact::String(pool.utf8(*string_index).unwrap_or_default().to_string())
        }
        Some(ConstantPoolEntry::Class { name_index }) => pool
            .utf8(*name_index)
            .map(|name| DynamicArgumentFact::Class(binary_name_of(name)))
            .unwrap_or(DynamicArgumentFact::Unresolved),
        Some(ConstantPoolEntry::MethodType { descriptor_index }) => {
            DynamicArgumentFact::MethodType(
                pool.utf8(*descriptor_index).unwrap_or_default().to_string(),
            )
        }
        Some(ConstantPoolEntry::MethodHandle {
            reference_kind,
            reference_index,
        }) => {
            let (owner, name, descriptor) = member_facts(class_file, *reference_index);
            if name.is_empty() {
                return DynamicArgumentFact::Unresolved;
            }
            DynamicArgumentFact::MethodHandle {
                kind: *reference_kind,
                owner,
                name,
                descriptor,
            }
        }
        _ => DynamicArgumentFact::Unresolved,
    }
}

/// Which mandatory artifacts an analysis result does not carry.
fn missing_artifacts(analysis: &MethodAnalysisResult) -> Vec<&'static str> {
    let mut missing = Vec::new();
    for (name, present) in [
        ("ir", analysis.ir.is_some()),
        ("ssa", analysis.ssa.is_some()),
        ("dominance", analysis.dominance.is_some()),
        ("def_use", analysis.def_use.is_some()),
        ("types", analysis.types.is_some()),
    ] {
        if !present {
            missing.push(name);
        }
    }
    missing
}

fn status_tag(status: AnalysisStatus) -> &'static str {
    match status {
        AnalysisStatus::Complete => "complete",
        AnalysisStatus::Partial => "partial",
        AnalysisStatus::Unsupported => "unsupported",
        AnalysisStatus::Unknown => "unknown",
        AnalysisStatus::Failed => "failed",
        AnalysisStatus::Skipped => "skipped",
    }
}

/// The unnamed local lifetimes of one method: per slot, the store offsets
/// where a variable the debug metadata never names takes the slot over.
///
/// `javac` hands a finished local's slot to the next one (JLS 6.4), and its own
/// desugaring temporaries - the array, the length and the counter of
/// `for (T x : arr)` - live in slots no `LocalVariableTable` row mentions (JVMS
/// 4.7.13 records live ranges, not identities). One slot therefore carries
/// several variables, none of them named anywhere. Spelling every lifetime
/// `local{slot}` left the later ones no way to be declared at all: the name was
/// taken, so `local7 = chunks` was printed for a slot that had held an `int`
/// and now held a `byte[][]` - source that does not compile. Splitting the slot
/// into lifetimes here is what lets the declaration stage declare and the
/// naming stage distinguish, from one table both stages read.
///
/// A lifetime ends where the value written occupies a different slot category
/// (JVMS 2.6.1): primitives are not interchangeable with references, and an
/// `int` slot going on to hold an array cannot be the same local. Two
/// references do not split it - `List<String> l = new ArrayList<>(); l =
/// new LinkedList<>();` is one variable, and §11.1 of JRX-M4-007 forbids
/// inventing a narrower identity out of a type the source never declared. A
/// store the type analysis did not settle neither begins nor ends a lifetime.
/// Ranges the metadata does name are left out of the table: those variables
/// carry their own name, and counting them would shift the numbers of the
/// temporaries that share their slot.
fn slot_fragment_starts(
    ir: Option<&MethodIR>,
    ssa: Option<&SsaFunction>,
    types: Option<&TypePropagationResult>,
    debug_variables: &[DebugVariableFact],
) -> BTreeMap<u16, Vec<u32>> {
    let (Some(ir), Some(ssa)) = (ir, ssa) else {
        return BTreeMap::new();
    };
    // Every write of a local, as (offset, written value) per slot.
    let mut writes: BTreeMap<u16, Vec<(u32, u32)>> = BTreeMap::new();
    for block in &ssa.blocks {
        let Some(ir_block) = ir.block(block.id) else {
            continue;
        };
        if !matches!(ir_block.lifted, Lifted::Lifted) {
            continue;
        }
        for value in block.operations.iter().chain(block.phis.iter()) {
            let Some(producer) = ssa.value(*value) else {
                continue;
            };
            let offset = producer.source.bytecode_offset;
            match &producer.operation {
                IrOperation::LocalStore { index, value } => {
                    writes.entry(*index).or_default().push((offset, value.0));
                }
                // `iinc` has no stored operand; its own result is the slot's
                // new value, and that is an `int` (JVMS 6.12).
                IrOperation::Increment { index, current, .. } => {
                    writes.entry(*index).or_default().push((offset, current.0));
                }
                _ => {}
            }
        }
    }
    let mut fragments: BTreeMap<u16, Vec<u32>> = BTreeMap::new();
    for (slot, mut writes) in writes {
        writes.sort_by_key(|(offset, _)| *offset);
        // The slot category the running lifetime holds.
        let mut holding: Option<u8> = None;
        let mut starts: Vec<u32> = Vec::new();
        for (offset, value) in writes {
            let Some(category) = slot_category(types, ssa, value) else {
                continue;
            };
            let begins = holding != Some(category);
            holding = Some(category);
            if !begins
                || debug_variables
                    .iter()
                    .any(|fact| fact.names_store(slot, offset))
            {
                continue;
            }
            starts.push(offset);
        }
        if !starts.is_empty() {
            fragments.insert(slot, starts);
        }
    }
    fragments
}

/// The JVM slot category one stored value occupies (JVMS 2.6.1), `None` when
/// the analysis has no conclusion for it.
fn slot_category(
    types: Option<&TypePropagationResult>,
    ssa: &SsaFunction,
    value: u32,
) -> Option<u8> {
    let ty = types
        .and_then(|types| types.per_value.get(&value))
        .map(|state| state.ty.clone())
        .or_else(|| {
            ssa.value(ValueId(value))
                .and_then(|node| node.result_type.clone())
        })?;
    Some(match ty {
        VerificationType::Integer => 1,
        VerificationType::Float => 2,
        VerificationType::Long => 3,
        VerificationType::Double => 4,
        // Every reference form shares one slot and one assignment compatibility
        // class, `null` included (JVMS 2.4.3.5).
        VerificationType::Null
        | VerificationType::Object(_)
        | VerificationType::UninitializedThis
        | VerificationType::Uninitialized(_) => 5,
        VerificationType::Top | VerificationType::ReturnAddress => return None,
    })
}

/// Extracts debug metadata from a code attribute (JRX-M4-007 §7.2).
///
/// Entries keep file order: M4-F resolves overlapping ranges by first
/// match, so a sorted-by-slot re-ordering would silently change which
/// name wins.
pub fn debug_facts(class_file: &ClassFile, code: &CodeAttribute) -> Vec<DebugVariableFact> {
    let mut facts = Vec::new();
    for table in local_variable_tables(code) {
        let (entries, from_type_table) = match table {
            Table::Descriptor(entries) => (entries, false),
            Table::Generic(entries) => (entries, true),
        };
        for entry in entries {
            let name = class_file.constant_pool.utf8(entry.name_index);
            let descriptor = class_file.constant_pool.utf8(entry.descriptor_index);
            let (Some(name), Some(descriptor)) = (name, descriptor) else {
                continue;
            };
            facts.push(DebugVariableFact {
                slot: entry.index,
                name: name.to_string(),
                descriptor: descriptor.to_string(),
                from_type_table,
                start_offset: u32::from(entry.start_pc),
                length: u32::from(entry.length),
            });
        }
    }
    disambiguate_shared_names(&mut facts);
    facts
}

/// Splits one `LocalVariableTable` name that javac handed to two slots.
///
/// Sibling blocks may each declare a local of the same name - two
/// enhanced-`for` variables both called `c`, one in slot 9 and one in slot 10.
/// The metadata is legal because the scopes never meet, but the recovered body
/// keeps those blocks flat under the method, so declaring the name twice is a
/// `variable c is already defined` error in the exported source.
///
/// The group that starts first keeps the source name and every later group is
/// spelled `name_<n>`. Rows of one `(name, slot)` group are the same variable
/// re-entering scope (a loop body, an `if` branch) and are never split, and the
/// entry order of the table is left alone (§7.2 resolves overlaps by first
/// match).
fn disambiguate_shared_names(facts: &mut [DebugVariableFact]) {
    // When each name first reached the slot that carries it.
    let mut starts: BTreeMap<(String, u16), u32> = BTreeMap::new();
    for fact in facts.iter() {
        let at = starts
            .entry((fact.name.clone(), fact.slot))
            .or_insert(u32::MAX);
        *at = (*at).min(fact.start_offset);
    }
    let mut renames: BTreeMap<(String, u16), String> = BTreeMap::new();
    let mut by_name: BTreeMap<String, Vec<(u32, u16)>> = BTreeMap::new();
    for ((name, slot), start) in &starts {
        by_name
            .entry(name.clone())
            .or_default()
            .push((*start, *slot));
    }
    for (name, mut group) in by_name {
        if group.len() < 2 {
            continue;
        }
        group.sort();
        for (index, (_, slot)) in group.iter().enumerate().skip(1) {
            renames.insert((name.clone(), *slot), format!("{name}_{}", index + 1));
        }
    }
    for fact in facts.iter_mut() {
        if let Some(name) = renames.get(&(fact.name.clone(), fact.slot)) {
            fact.name = name.clone();
        }
    }
}

/// Which local-variable table an entry came from.
enum Table<'a> {
    /// `LocalVariableTable`.
    Descriptor(&'a [LocalVariableEntry]),
    /// `LocalVariableTypeTable`.
    Generic(&'a [LocalVariableEntry]),
}

/// Both local-variable tables of one code attribute, descriptor first.
fn local_variable_tables(code: &CodeAttribute) -> Vec<Table<'_>> {
    let mut tables = Vec::new();
    for table in known_attributes(&code.attributes).filter_map(|known| match known {
        KnownAttribute::LocalVariableTable(table) => Some(Table::Descriptor(&table.entries)),
        KnownAttribute::LocalVariableTypeTable(table) => Some(Table::Generic(&table.entries)),
        _ => None,
    }) {
        tables.push(table);
    }
    tables
}

/// The `LineNumberTable` of one code attribute, `(offset, line)` in offset order.
///
/// JVMS 4.7.12 states the entries in ascending `start_pc`, but the order is what
/// the lookup relies on and a hand-written or re-packed class file is not owed
/// trust, so the table is sorted rather than assumed. An absent table - every
/// method of a `-g:none` class file - yields nothing, and the folds that read it
/// decline.
fn line_numbers(code: &CodeAttribute) -> Vec<(u32, u16)> {
    let mut entries = known_attributes(&code.attributes)
        .filter_map(|known| match known {
            KnownAttribute::LineNumberTable(table) => Some(&table.entries),
            _ => None,
        })
        .flatten()
        .map(|entry| (u32::from(entry.start_pc), entry.line_number))
        .collect::<Vec<_>>();
    entries.sort_unstable();
    entries
}

/// Findings produced while assembling declarations from M1 metadata.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeclarationFacts {
    /// The class declaration, members included, bodies excluded.
    pub class: JavaClassSemantic,
    /// Every type entity referenced by the declarations.
    pub type_table: JavaTypeTable,
    /// Metadata problems, already in the recovery track.
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

/// Assembles the declaration layer of a class from M1 metadata only.
///
/// No analysis artifact is consulted, so an unanalyzable method still
/// yields its signature, its modifiers and its declared exceptions
/// (frozen plan decision 4).
pub fn assemble_declarations(class_file: &ClassFile) -> DeclarationFacts {
    let mut diagnostics = Vec::new();
    let mut type_table = JavaTypeTable::default();
    let internal_name = class_file.class_name().unwrap_or("<unknown>").to_string();
    let context = internal_name.clone();
    let major = class_file.version.major;
    let flags = class_file.access_flags.raw();

    let super_name = class_file
        .super_class
        .and_then(|index| class_file.constant_pool.class_name(index))
        .map(str::to_string);
    let has_record = known_attributes(&class_file.attributes)
        .any(|known| matches!(known, KnownAttribute::Record(_)));
    let class_kind = classify_class(flags, super_name.as_deref(), has_record);
    if class_kind == JavaClassKind::Unknown {
        diagnostics.push(RecoveryDiagnostic::warning(
            RecoveryStage::Adapt,
            codes::RCV_ADAPT_008,
            format!("class {internal_name} has contradictory type-identification evidence"),
        ));
    }

    let signature = signature_facts(class_file, &class_file.attributes, &mut diagnostics);
    let (package_name, binary_tail) = split_binary_name(&internal_name);
    // javac encodes a local class as `Outer$1Name` and an anonymous class as
    // `Outer$1`, so the binary tail is a JVM identity rather than a Java simple
    // name. The class file records the source-level name in `InnerClasses`
    // whenever one exists, and evidence outranks derivation (§5.3, JVMS §4.7.8).
    let simple_name = declared_inner_name(class_file).unwrap_or(binary_tail);
    let superclass = match &super_name {
        // `java/lang/Object` is implicit in source, interfaces have none.
        Some(name) if name != "java/lang/Object" && !class_file.access_flags.is_interface() => {
            Some(register_kind(
                &mut type_table,
                &context,
                reference_class(&context, name),
                TypeOrigin::ClassDescriptor,
            ))
        }
        _ => None,
    };
    let interfaces: Vec<JavaTypeRef> = class_file
        .interfaces
        .iter()
        .filter_map(|index| class_file.constant_pool.class_name(*index))
        .map(|name| {
            register_kind(
                &mut type_table,
                &context,
                reference_class(&context, name),
                TypeOrigin::ClassDescriptor,
            )
        })
        .collect();
    let type_parameters =
        formal_type_parameter_ids(&mut type_table, &context, None, signature.as_ref());
    let nested_types = nested_type_ids(class_file, &context, &mut type_table, &mut diagnostics);
    let fields: Vec<JavaFieldSemantic> = class_file
        .fields
        .iter()
        .map(|field| {
            field_semantic(
                class_file,
                &context,
                field,
                &mut type_table,
                &mut diagnostics,
            )
        })
        .collect();
    let methods: Vec<JavaMethodSemantic> = class_file
        .methods
        .iter()
        .map(|method| {
            method_semantic(
                class_file,
                &context,
                method,
                &mut type_table,
                &mut diagnostics,
                class_file.access_flags.is_interface(),
            )
        })
        .collect();
    let source_file = known_attributes(&class_file.attributes)
        .find_map(|known| match known {
            KnownAttribute::SourceFile(source) => Some(source),
            _ => None,
        })
        .and_then(|source: &SourceFileAttribute| {
            class_file.constant_pool.utf8(source.sourcefile_index)
        })
        .map(str::to_string);

    let modifiers = JavaModifierSet::from_class_flags(flags);
    let violations = modifiers.version_violations(major);
    if !violations.is_empty() {
        diagnostics.push(RecoveryDiagnostic::warning(
            RecoveryStage::Adapt,
            codes::RCV_ADAPT_008,
            format!(
                "class {internal_name} implies modifiers illegal at major {major}: {}",
                violations
                    .iter()
                    .map(|modifier| modifier.keyword())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ));
    }

    let class = JavaClassSemantic {
        declaration_id: SemanticIdBuilder::declaration_id(&context, "class", &simple_name, ""),
        name: simple_name,
        binary_name: binary_name_of(&internal_name),
        internal_name,
        package_name,
        class_kind,
        modifiers,
        superclass,
        interfaces,
        fields,
        methods,
        nested_types,
        type_parameters,
        annotations: class_annotations(class_file, &class_file.attributes),
        signature,
        source_file,
        major_version: major,
        origin: metadata_origin(&context, "class"),
        status: SemanticNodeStatus::Complete,
    };
    DeclarationFacts {
        class,
        type_table,
        diagnostics,
    }
}

/// Assembles a whole semantic model from M1 metadata plus M3 results.
///
/// Method bodies stay empty: filling them is R2 … R6's job. The model
/// status therefore reflects only what the adapter could prove about the
/// declarations and about the availability of the analysis artifacts.
pub fn build_model(class_file: &ClassFile, analyses: &[MethodAnalysisResult]) -> JavaSemanticModel {
    let DeclarationFacts {
        class,
        type_table,
        diagnostics,
    } = assemble_declarations(class_file);
    let mut model = JavaSemanticModel::new(class);
    model.type_table = type_table;
    for diagnostic in diagnostics {
        model.push_diagnostic(diagnostic);
    }
    for analysis in analyses {
        let status = RecoveryStatus::from_analysis(analysis.status);
        model.push_diagnostic(RecoveryDiagnostic::informational(
            status,
            RecoveryStage::Adapt,
            codes::RCV_ADAPT_005,
            format!(
                "adapted M3 status {} for {}",
                status_tag(analysis.status),
                analysis.method
            ),
        ));
    }
    // The declaration identities are snapshotted first: the model owns
    // the declarations it annotates, so a live iterator would conflict
    // with the mutable provenance borrow.
    let mut records: Vec<(String, SemanticOrigin, SemanticNodeStatus)> = model
        .class
        .fields
        .iter()
        .map(|field| {
            (
                field.declaration_id.as_str().to_string(),
                field.origin.clone(),
                field.status,
            )
        })
        .chain(model.class.methods.iter().map(|method| {
            (
                method.declaration_id.as_str().to_string(),
                method.origin.clone(),
                method.status,
            )
        }))
        .collect();
    records.push((
        model.class.declaration_id.as_str().to_string(),
        model.class.origin.clone(),
        model.class.status,
    ));
    for (id, origin, status) in records {
        model.record_provenance(&id, origin, status, Vec::new());
    }
    debug_assert!(
        !matches!(model.status, SemanticModelStatus::Invalid),
        "declaration assembly alone cannot break model integrity"
    );
    model
}

/// Builds one method declaration from M1 metadata.
fn method_semantic(
    class_file: &ClassFile,
    context: &str,
    method: &MethodInfo,
    type_table: &mut JavaTypeTable,
    diagnostics: &mut Vec<RecoveryDiagnostic>,
    class_is_interface: bool,
) -> JavaMethodSemantic {
    let name = resolved(class_file, method.name_index, "<unknown>");
    let descriptor = resolved(class_file, method.descriptor_index, "<unknown>");
    let flags = method.access_flags;
    let parsed = parse_method_descriptor(&descriptor);
    let mut status = SemanticNodeStatus::Complete;
    if parsed.is_err() {
        diagnostics.push(RecoveryDiagnostic::warning(
            RecoveryStage::Adapt,
            codes::RCV_ADAPT_008,
            format!("method descriptor {descriptor} could not be parsed"),
        ));
        status = SemanticNodeStatus::Partial;
    }
    let method_kind = classify_method(&name, flags);
    let signature = signature_facts(class_file, &method.attributes, diagnostics);
    // JVMS 4.7.9: a constructor's signature has no class formals of its
    // own, so any parsed list there is not a declaration-level fact.
    let signature = adjust_constructor_signature(signature, &name);

    let (return_type, parameters) = match &parsed {
        Ok(parsed) => (
            return_type_ref(type_table, context, &parsed.return_type),
            parameter_semantics(
                class_file,
                context,
                &name,
                method,
                parsed,
                type_table,
                diagnostics,
            ),
        ),
        Err(_) => (JavaTypeRef::unknown(), Vec::new()),
    };

    let mut modifiers = JavaModifierSet::from_method_flags(flags);
    // JVMS 4.6: an abstract method declares no `Code` attribute, and a
    // `default` interface method always does. The presence test is what
    // separates the two spellings, so a `default` method can never be
    // relabelled `abstract` here. The model records the language fact,
    // not the flag spelling: javac omits `abstract` on old-style
    // interface methods.
    if class_is_interface
        && crate::semantic::input::code_attribute(method).is_none()
        && flags & (ClassAccessFlags::ABSTRACT | method_flags::STATIC | method_flags::PRIVATE) == 0
    {
        modifiers.push(JavaModifier::Abstract);
    }
    // `synchronized`, `static`, `native` and `strictfp` are spelled only
    // by the access flags: no standard attribute carries them, so no
    // attribute lookup can add or remove a modifier here.

    let mut semantic = JavaMethodSemantic::new(
        context,
        &name,
        &descriptor,
        return_type,
        parameters,
        method_kind,
        modifiers,
        metadata_origin(context, "method"),
        status,
    );
    semantic.signature = signature.clone();
    semantic.is_varargs = flags & method_flags::VARARGS != 0;
    // `ACC_SYNTHETIC` (JVMS 4.6 table 4.6-A) is the only evidence that a method
    // has no source declaration, so it must survive into the model or projection
    // has nothing to filter a compiler-generated member against.
    semantic.is_synthetic = flags & method_flags::SYNTHETIC != 0;
    // Which source line a store belongs to is the only record of whether the
    // statement sat on a field declaration or in the constructor body (JLS 8.7),
    // so the table rides with the method rather than staying in the class file.
    semantic.line_table =
        crate::semantic::input::code_attribute(method).map_or_else(Vec::new, line_numbers);
    semantic.thrown_types =
        exceptions_attribute(&method.attributes).map_or_else(Vec::new, |list| {
            resolved_names(class_file, &list.exception_index_table)
                .iter()
                .map(|internal| {
                    register_kind(
                        type_table,
                        context,
                        reference_class(context, internal),
                        TypeOrigin::ClassDescriptor,
                    )
                })
                .collect()
        });
    semantic.annotations = method_annotations(class_file, &method.attributes);
    semantic.type_parameters = formal_type_parameter_ids(
        type_table,
        context,
        Some(&semantic.declaration_id),
        signature.as_ref(),
    );
    if let Some(facts) = &signature
        && facts.unparsed
    {
        diagnostics.push(RecoveryDiagnostic::warning(
            RecoveryStage::Adapt,
            codes::RCV_ADAPT_006,
            format!("generic signature of {name} is preserved verbatim but not parsed"),
        ));
        semantic.status = SemanticNodeStatus::Approximate;
    }
    semantic
}

/// Drops parsed formals from a constructor signature (§5.5).
fn adjust_constructor_signature(
    facts: Option<SignatureFacts>,
    name: &str,
) -> Option<SignatureFacts> {
    if name != "<init>" {
        return facts;
    }
    facts.map(|facts| SignatureFacts {
        formal_parameters: Vec::new(),
        ..facts
    })
}

/// Builds one field declaration from M1 metadata.
fn field_semantic(
    class_file: &ClassFile,
    context: &str,
    field: &FieldInfo,
    type_table: &mut JavaTypeTable,
    diagnostics: &mut Vec<RecoveryDiagnostic>,
) -> JavaFieldSemantic {
    let name = resolved(class_file, field.name_index, "<unknown>");
    let descriptor = resolved(class_file, field.descriptor_index, "<unknown>");
    let flags = field.access_flags;
    let (field_type, mut status) = match parse_field_descriptor(&descriptor) {
        Ok(parsed) => (
            field_type_ref(&parsed, type_table, context, TypeOrigin::ClassDescriptor),
            SemanticNodeStatus::Complete,
        ),
        Err(_) => {
            diagnostics.push(RecoveryDiagnostic::warning(
                RecoveryStage::Adapt,
                codes::RCV_ADAPT_008,
                format!("field descriptor {descriptor} could not be parsed"),
            ));
            (JavaTypeRef::unknown(), SemanticNodeStatus::Partial)
        }
    };
    let constant_value = known_attributes(&field.attributes)
        .find_map(|known| match known {
            KnownAttribute::ConstantValue(value) => Some(value.constantvalue_index),
            _ => None,
        })
        .and_then(|index| constant_semantic(&class_file.constant_pool, index));
    if constant_value
        .as_ref()
        .is_some_and(JavaConstantSemantic::is_unknown)
    {
        // The metadata itself is contradictory (a reference where Java
        // needs a literal), which is an input problem: ADAPT-008 is the
        // input-code, while ADAPT-004 stays reserved for the
        // below-exact type confidence annotation.
        diagnostics.push(RecoveryDiagnostic::warning(
            RecoveryStage::Adapt,
            codes::RCV_ADAPT_008,
            format!("constant value of {name} is not readable as a Java constant"),
        ));
        status = SemanticNodeStatus::Approximate;
    }
    JavaFieldSemantic {
        declaration_id: SemanticIdBuilder::declaration_id(context, "field", &name, &descriptor),
        field_id: SemanticIdBuilder::field_id(context, &name, &descriptor),
        name,
        field_type,
        modifiers: JavaModifierSet::from_field_flags(flags),
        annotations: field_annotations(class_file, &field.attributes),
        constant_value,
        initializer: None,
        signature: signature_facts(class_file, &field.attributes, diagnostics),
        is_enum_constant: flags & field_flags::ENUM != 0,
        is_synthetic: flags & field_flags::SYNTHETIC != 0,
        origin: metadata_origin(context, "field"),
        status,
    }
}

/// Builds parameter declarations (JRX-M4-002 §5.7).
///
/// Types are descriptor facts and therefore certain; names are *not*
/// fully resolved here, because M4-F owns the naming precedence
/// (`MethodParameters` > `LocalVariableTable` > semantics > synthesis).
/// Only the strongest evidence available at declaration level is
/// attached, and the field stays `None` when even that is absent.
#[allow(clippy::too_many_arguments)]
fn parameter_semantics(
    class_file: &ClassFile,
    context: &str,
    method_name: &str,
    method: &MethodInfo,
    descriptor: &MethodDescriptor,
    type_table: &mut JavaTypeTable,
    diagnostics: &mut Vec<RecoveryDiagnostic>,
) -> Vec<JavaParameterSemantic> {
    let declared = method_parameters_attribute(&method.attributes);
    // JVMS 4.7.18/4.7.21: both the `MethodParameters` count and the
    // `*_ParameterAnnotations` count must match the descriptor. A
    // mismatch is malformed input, never something to paper over.
    if parameter_annotations(&method.attributes)
        .is_some_and(|list| list.len() != descriptor.parameters.len())
    {
        diagnostics.push(RecoveryDiagnostic::warning(
            RecoveryStage::Adapt,
            codes::RCV_ADAPT_008,
            format!("parameter annotation table of {method_name} disagrees with its descriptor"),
        ));
    }
    // `MethodParameters` (JVMS 4.7.24) only exists when the project was built
    // with `-parameters`, which shipped jars rarely are. The Code attribute's
    // `LocalVariableTable` still names every parameter, live from offset 0, and
    // M4-F reads exactly that row to name the parameter *inside* the body
    // (`variable.rs::recover_parameters`). Naming the declaration from a
    // different source - or leaving it anonymous - is what makes
    // `this.tenant = tenant` a self-assignment that still compiles, so both
    // sides must resolve through the same table (§8.10, AC-010).
    let debug_names = crate::semantic::input::code_attribute(method)
        .map_or_else(Vec::new, |code| debug_facts(class_file, code));
    // Slot 0 holds `this` for every instance method, so the first declared
    // parameter starts at 1 there and at 0 in a static method (JVMS 2.6.1).
    let mut slot = u16::from(method.access_flags & method_flags::STATIC == 0);
    let mut parameters = Vec::with_capacity(descriptor.parameters.len());
    for (index, parameter) in descriptor.parameters.iter().enumerate() {
        let position = u16::try_from(index).unwrap_or(u16::MAX);
        let entry = declared.and_then(|list| list.get(index));
        let mut modifiers = JavaModifierSet::default();
        if entry.is_some_and(|entry| entry.access_flags & param_flags::FINAL != 0) {
            modifiers.push(JavaModifier::Final);
        }
        let mut name = entry
            .and_then(|entry| entry.name_index)
            .and_then(|index| class_file.constant_pool.utf8(index))
            .map(str::to_string);
        // Only a name that actually exists has evidence behind it, and the
        // origin records which of the two tables supplied it; when neither does
        // the origin stays `None` so M4-F can attribute what it eventually picks.
        let mut name_origin = None;
        if name.is_some() {
            name_origin = Some(metadata_origin(context, "method-parameters"));
        } else if let Some(fact) = debug_names
            .iter()
            .find(|fact| fact.slot == slot && fact.start_offset == 0)
            && !is_internal_debug_name(&fact.name)
        {
            name = Some(fact.name.clone());
            name_origin = Some(metadata_origin(context, "local-variable-table"));
        }
        parameters.push(JavaParameterSemantic {
            declaration_id: SemanticIdBuilder::declaration_id(
                context,
                DeclarationKind::Parameter.tag(),
                method_name,
                &position.to_string(),
            ),
            name,
            parameter_type: field_type_ref(
                parameter,
                type_table,
                context,
                TypeOrigin::ClassDescriptor,
            ),
            position,
            modifiers,
            is_synthetic: entry
                .is_some_and(|entry| entry.access_flags & param_flags::SYNTHETIC != 0),
            is_mandated: entry.is_some_and(|entry| entry.access_flags & param_flags::MANDATED != 0),
            name_origin,
            // The type is a descriptor fact; a missing name is M4-F
            // work and must not degrade the declaration itself.
            status: SemanticNodeStatus::Complete,
        });
        // A `long` or `double` parameter occupies two slots (JVMS 2.6.1), which
        // is what the M4-F slot walk does too; skipping it here would name the
        // wrong row for every following parameter.
        slot += if matches!(
            parameter,
            FieldType::Base(BaseType::Long | BaseType::Double)
        ) {
            2
        } else {
            1
        };
    }
    parameters
}

/// Whether a `LocalVariableTable` name exposes compiler internals rather than a
/// source-level parameter: an outer-instance link (`this$0`), a captured local
/// (`val$x`) or a javac-forced temporary (`arg$1`). Those rows are real, but
/// putting them in recovered source would present machine detail as if the
/// author had written it, so the parameter stays unnamed instead.
fn is_internal_debug_name(name: &str) -> bool {
    name.starts_with("this$") || name.starts_with("val$") || name.starts_with("arg$")
}

/// Classifies a method per JRX-M4-002 §5.6 precedence.
///
/// The name test comes first: `<init>`/`<clinit>` are special regardless
/// of any flag, and a synthetic default constructor is still a
/// constructor (its synthetic-ness lives in the modifier set).
pub fn classify_method(name: &str, access_flags: u16) -> JavaMethodKind {
    match name {
        "<init>" => return JavaMethodKind::Constructor,
        "<clinit>" => return JavaMethodKind::StaticInitializer,
        _ => {}
    }
    if access_flags & method_flags::NATIVE != 0 {
        return JavaMethodKind::Native;
    }
    if access_flags & method_flags::ABSTRACT != 0 {
        return JavaMethodKind::Abstract;
    }
    if access_flags & method_flags::BRIDGE != 0 {
        return JavaMethodKind::Bridge;
    }
    if access_flags & method_flags::SYNTHETIC != 0 {
        return JavaMethodKind::Synthetic;
    }
    JavaMethodKind::Ordinary
}

/// Maps an M3 `TypeConfidence` onto the model confidence ladder.
///
/// The mapping is monotone and never raises confidence: `TypeConfidence`
/// is the only basis for type restoration (frozen plan decision 4).
pub fn confidence_for_type(confidence: TypeConfidence) -> SemanticConfidence {
    match confidence {
        TypeConfidence::Exact => SemanticConfidence::Certain,
        TypeConfidence::Strong => SemanticConfidence::High,
        TypeConfidence::Inferred => SemanticConfidence::Medium,
        TypeConfidence::Conservative => SemanticConfidence::Low,
        TypeConfidence::Unknown => SemanticConfidence::Unknown,
    }
}

/// Type origin implied by an M3 conclusion.
///
/// Only an exact or strongly agreed conclusion may claim verification
/// evidence; a lattice join, a conservative bound or nothing at all stays
/// at the analysis level.
pub fn origin_for_type(confidence: TypeConfidence) -> TypeOrigin {
    match confidence {
        TypeConfidence::Exact | TypeConfidence::Strong => TypeOrigin::M2VerificationType,
        TypeConfidence::Inferred | TypeConfidence::Conservative | TypeConfidence::Unknown => {
            TypeOrigin::M3TypeAnalysis
        }
    }
}

/// Provenance sources implied by an M3 conclusion.
///
/// `TypeProvenance` carries no payload, so the metadata identifiers are
/// the fixed evidence names of the corresponding class-file structures;
/// lattice joins and hierarchy-gap reconciliations are inference rules
/// and therefore map to `Inferred`, never to a fabricated offset.
pub fn sources_for_type(provenance: &[TypeProvenance]) -> Vec<SourceOrigin> {
    provenance
        .iter()
        .map(|kind| match kind {
            TypeProvenance::Descriptor => SourceOrigin::DebugMetadata {
                metadata_id: "descriptor".to_string(),
            },
            TypeProvenance::HandlerParameter => SourceOrigin::DebugMetadata {
                metadata_id: "exception-table".to_string(),
            },
            TypeProvenance::LatticeJoin | TypeProvenance::HierarchyGap => SourceOrigin::Inferred,
        })
        .collect()
}

/// Builds the type reference for one verification type.
///
/// `Top` and `ReturnAddress` have no Java spelling and stay `Unknown`
/// instead of being dressed up as `Object`.
pub fn verification_type_ref(
    type_table: &mut JavaTypeTable,
    context: &str,
    value: &VerificationType,
    origin: TypeOrigin,
) -> JavaTypeRef {
    match value {
        VerificationType::Integer => register_kind(
            type_table,
            context,
            JavaTypeKind::Primitive(PrimitiveType::Int),
            origin,
        ),
        VerificationType::Float => register_kind(
            type_table,
            context,
            JavaTypeKind::Primitive(PrimitiveType::Float),
            origin,
        ),
        VerificationType::Long => register_kind(
            type_table,
            context,
            JavaTypeKind::Primitive(PrimitiveType::Long),
            origin,
        ),
        VerificationType::Double => register_kind(
            type_table,
            context,
            JavaTypeKind::Primitive(PrimitiveType::Double),
            origin,
        ),
        VerificationType::Null => register_kind(type_table, context, JavaTypeKind::Null, origin),
        VerificationType::Object(object) => {
            reference_type_ref(type_table, context, &object.class_type, origin)
        }
        // `uninitializedThis` is the receiver before its own `<init>`
        // finishes: a JVM state, not a declared type. The receiver is a
        // *use* in Java, so a synthetic fallback records the state
        // without pretending some class was declared here.
        VerificationType::UninitializedThis => JavaTypeRef::raw_fallback("this"),
        // `uninitialized(o)` is the object one `new` allocated, so its
        // Java type is the allocated class. Spelling it `this` would
        // attribute a freshly allocated value to the receiver; the
        // pre-initialization *state* has no source syntax and is simply
        // not restored — the type is.
        VerificationType::Uninitialized(object) => reference_type_ref(
            type_table,
            context,
            &object.allocated_type.class_type,
            origin,
        ),
        VerificationType::Top | VerificationType::ReturnAddress => JavaTypeRef::unknown(),
    }
}

/// Builds the reference for one reference-class verification shape.
fn reference_type_ref(
    type_table: &mut JavaTypeTable,
    context: &str,
    class_type: &ReferenceClassType,
    origin: TypeOrigin,
) -> JavaTypeRef {
    match class_type {
        ReferenceClassType::Class(name) => {
            // A `CONSTANT_Class` name that begins with `[` is a field
            // descriptor, not a class whose simple name contains brackets
            // (JVMS 4.4.8): `anewarray #19 // class "[B"` creates an array of
            // `byte[]`, so reading the name as a class leaks `[B` into the
            // source. The descriptor is the oracle for the dimension count.
            let kind = match parse_field_descriptor(name) {
                Ok(field) if name.starts_with('[') => {
                    descriptor_kind(&field, type_table, context, origin)
                }
                _ => reference_class(context, name),
            };
            register_kind(type_table, context, kind, origin)
        }
        ReferenceClassType::Array(array) => {
            let component = verification_type_ref(type_table, context, &array.component, origin);
            register_kind(
                type_table,
                context,
                JavaTypeKind::Array(JavaArrayType {
                    component_type: component,
                    dimensions: 1,
                }),
                origin,
            )
        }
    }
}

/// Builds the reference for one descriptor field type.
pub fn field_type_ref(
    field: &FieldType,
    type_table: &mut JavaTypeTable,
    context: &str,
    origin: TypeOrigin,
) -> JavaTypeRef {
    let kind = descriptor_kind(field, type_table, context, origin);
    register_kind(type_table, context, kind, origin)
}

/// Maps a descriptor field type onto a type kind, sharing entities.
///
/// Arrays are counted iteratively: a descriptor may legally carry 255
/// dimensions and recursion would put that limit on the call stack.
fn descriptor_kind(
    field: &FieldType,
    type_table: &mut JavaTypeTable,
    context: &str,
    origin: TypeOrigin,
) -> JavaTypeKind {
    match field {
        FieldType::Base(base) => JavaTypeKind::Primitive(primitive_for_base(*base)),
        FieldType::Object(name) => reference_class(context, name),
        FieldType::Array(_) => {
            // M1's `array_dimensions` is the dimension count of record.
            // Counting a leading `dimensions = 1` and then adding one per
            // `Array` level re-counts the outermost dimension and makes
            // every array one dimension too wide, so the descriptor stays
            // the oracle here.
            let dimensions = u16::try_from(field.array_dimensions()).unwrap_or(u16::MAX);
            let mut current = field;
            while let FieldType::Array(inner) = current {
                current = inner;
            }
            // `current` is now the innermost non-array type.
            let component_kind = descriptor_kind(current, type_table, context, origin);
            let component = register_kind(type_table, context, component_kind, origin);
            JavaTypeKind::Array(JavaArrayType {
                component_type: component,
                dimensions,
            })
        }
    }
}

fn primitive_for_base(base: crate::classfile::descriptor::BaseType) -> PrimitiveType {
    match base {
        crate::classfile::descriptor::BaseType::Byte => PrimitiveType::Byte,
        crate::classfile::descriptor::BaseType::Char => PrimitiveType::Char,
        crate::classfile::descriptor::BaseType::Double => PrimitiveType::Double,
        crate::classfile::descriptor::BaseType::Float => PrimitiveType::Float,
        crate::classfile::descriptor::BaseType::Int => PrimitiveType::Int,
        crate::classfile::descriptor::BaseType::Long => PrimitiveType::Long,
        crate::classfile::descriptor::BaseType::Short => PrimitiveType::Short,
        crate::classfile::descriptor::BaseType::Boolean => PrimitiveType::Boolean,
    }
}

/// Builds the reference for one descriptor return type.
pub fn return_type_ref(
    type_table: &mut JavaTypeTable,
    context: &str,
    return_type: &ReturnType,
) -> JavaTypeRef {
    match return_type {
        ReturnType::Void => {
            register_kind(type_table, context, JavaTypeKind::Void, DESCRIPTOR_ORIGIN)
        }
        ReturnType::Field(field) => field_type_ref(field, type_table, context, DESCRIPTOR_ORIGIN),
    }
}

/// The origin used for every descriptor-derived type fact.
const DESCRIPTOR_ORIGIN: TypeOrigin = TypeOrigin::ClassDescriptor;

/// Registers one type entity and returns the reference the model may
/// publish.
///
/// Descriptor-derived reference types are only ever *erased* facts:
/// whether the name denotes a class or an interface, and what its
/// generic parameters were, is not in a descriptor. Such references are
/// downgraded to `PartiallyResolved` (§4.6: erased types must never be
/// dressed up as generic ones).
pub fn register_kind(
    type_table: &mut JavaTypeTable,
    context: &str,
    kind: JavaTypeKind,
    origin: TypeOrigin,
) -> JavaTypeRef {
    let erased = matches!(&kind, JavaTypeKind::Class(_) | JavaTypeKind::Interface(_));
    let entity = JavaTypeSemantic::new(context, kind, origin);
    let mut reference = type_table.register(entity);
    if erased && reference.resolution == TypeResolutionStatus::Resolved {
        reference.resolution = TypeResolutionStatus::PartiallyResolved;
    }
    reference
}

/// Builds a class-type kind from an internal name.
///
/// A descriptor does not tell class from interface, so every reference
/// becomes a `Class` entity; the distinction is recovered only where the
/// class file itself states it (the class being assembled here).
///
/// `context` is the class being recovered, and it decides how a member type is
/// spelled. A type the source can name directly - the class itself, its own
/// members and any class enclosing it - keeps the short form, because writing
/// `TruthTypeShapes.State current()` where the source wrote `State current()`
/// is noise. A member of an unrelated class is *not* in scope: the bare inner
/// name resolves to nothing and no member import is emitted for it either, so
/// `ListenConfigRequest$ListenEntry` has to keep its outer chain (§4.4,
/// JLS 6.5.5). javac's local and anonymous encodings (`Outer$1`) keep their
/// `$`: no source ever wrote them, and a dotted guess would be a lie.
pub fn reference_class(context: &str, internal_name: &str) -> JavaTypeKind {
    let binary = binary_name_of(internal_name);
    let (package_name, innermost) = split_binary_name(&binary);
    let tail = binary.rsplit('.').next().unwrap_or(&binary);
    // `context` is either the class internal name (`io/github/x/Foo`) or a
    // method label built from one (`io/github/x/Foo.bar:(...)V`), so the class
    // is the last path segment minus any method name glued on with a dot. A
    // context that carries no slash is already dotted, and there the last
    // segment is the class.
    let head = context.split(':').next().unwrap_or(context);
    let own = match head.rsplit_once('/') {
        Some((_, last)) => last.split('.').next().unwrap_or(last),
        None => head.rsplit('.').next().unwrap_or(head),
    };
    let in_scope = super::model::member_type_in_scope(own, tail);
    let simple_name = if in_scope {
        innermost
    } else {
        source_type_name(tail)
    };
    JavaTypeKind::Class(JavaClassType {
        binary_name: binary,
        package_name,
        simple_name,
        enclosing_type: None,
        generic_parameters: Vec::new(),
    })
}

/// Registers one internal class name and returns a reference to it.
pub fn register_internal_name(
    type_table: &mut JavaTypeTable,
    context: &str,
    internal_name: &str,
    origin: TypeOrigin,
) -> JavaTypeRef {
    register_kind(
        type_table,
        context,
        reference_class(context, internal_name),
        origin,
    )
}

/// Registers one CP `CONSTANT_Class` name for use as a `checkcast`/`instanceof`
/// target, handling both ordinary class names and array descriptors (`[B`,
/// `[[I`, `[Ljava/lang/String;` etc.) as the Java source would spell them
/// (JVMS 4.4.8, §10.3).
pub fn register_class_or_array_ref(
    type_table: &mut JavaTypeTable,
    context: &str,
    internal_name: &str,
    origin: TypeOrigin,
) -> JavaTypeRef {
    let kind = match parse_field_descriptor(internal_name) {
        Ok(field) if internal_name.starts_with('[') => {
            descriptor_kind(&field, type_table, context, origin)
        }
        _ => reference_class(context, internal_name),
    };
    register_kind(type_table, context, kind, origin)
}

/// Registers the exact Java type one field descriptor names.
///
/// A value's verification type cannot carry the descriptor's precision: the
/// verifier folds `boolean`/`byte`/`char`/`short` into `int` (JVMS 2.3.6), so a
/// `[[B` field reads back as an `int[][]` and every source it feeds then fails
/// to assign. Where the constant pool recorded a descriptor, the descriptor is
/// the oracle (§4.4). `None` when the text does not parse, so the caller falls
/// back to the type analysis instead of inventing one.
pub fn register_descriptor_ref(
    type_table: &mut JavaTypeTable,
    context: &str,
    descriptor: &str,
    origin: TypeOrigin,
) -> Option<JavaTypeRef> {
    let field = parse_field_descriptor(descriptor).ok()?;
    let kind = descriptor_kind(&field, type_table, context, origin);
    Some(register_kind(type_table, context, kind, origin))
}

/// Maps M3 type conclusions onto model references.
///
/// Confidence is capped at the M3 level and never raised (frozen plan
/// decision 4).
pub fn type_ref_from_state(
    type_table: &mut JavaTypeTable,
    context: &str,
    state: &TypeState,
) -> JavaTypeRef {
    let origin = origin_for_type(state.confidence);
    let mut reference = verification_type_ref(type_table, context, &state.ty, origin);
    if reference.is_unknown() {
        return reference;
    }
    let cap = confidence_for_type(state.confidence);
    if reference.confidence > cap {
        reference.confidence = cap;
    }
    reference
}

/// Converts a constant pool entry into a Java constant semantic.
pub fn constant_semantic(
    pool: &ConstantPool,
    index: ConstantPoolIndex,
) -> Option<JavaConstantSemantic> {
    let entry = pool.get(index)?;
    Some(match entry {
        ConstantPoolEntry::Integer { bits } => JavaConstantSemantic::Int(*bits as i32),
        ConstantPoolEntry::Float { bits } => JavaConstantSemantic::Float(f32::from_bits(*bits)),
        ConstantPoolEntry::Long { bits } => JavaConstantSemantic::Long(*bits as i64),
        ConstantPoolEntry::Double { bits } => JavaConstantSemantic::Double(f64::from_bits(*bits)),
        ConstantPoolEntry::String { string_index } => {
            JavaConstantSemantic::String(pool.utf8(*string_index).unwrap_or_default().to_string())
        }
        ConstantPoolEntry::Class { name_index } => match pool.utf8(*name_index) {
            // The pool carries the JVM binary name; a class literal is written
            // with the source name, so a member type reads `Outer.Inner.class`
            // rather than `Outer$Inner.class` (§5.4, JLS 15.8.2).
            Some(name) => JavaConstantSemantic::Class(JavaTypeRef::raw_fallback(source_type_name(
                &binary_name_of(name),
            ))),
            None => JavaConstantSemantic::Unknown,
        },
        // Everything else is not a value: a descriptor, a reference or
        // a name-and-type pair must never be rendered as a literal.
        _ => JavaConstantSemantic::Unknown,
    })
}

/// Class-level annotations, in file order.
///
/// The three declaration levels read the *same* attribute encodings; the
/// wrappers exist so callers cannot mix up which attribute list they
/// passed in, and the attribute name (not the call site) decides the
/// runtime visibility recorded on each annotation.
pub fn class_annotations(
    class_file: &ClassFile,
    attributes: &[AttributeInfo],
) -> Vec<JavaAnnotationSemantic> {
    annotations_from(class_file, attributes)
}

/// Method-level annotations, in file order.
pub fn method_annotations(
    class_file: &ClassFile,
    attributes: &[AttributeInfo],
) -> Vec<JavaAnnotationSemantic> {
    annotations_from(class_file, attributes)
}

/// Field-level annotations, in file order.
pub fn field_annotations(
    class_file: &ClassFile,
    attributes: &[AttributeInfo],
) -> Vec<JavaAnnotationSemantic> {
    annotations_from(class_file, attributes)
}

fn annotations_from(
    class_file: &ClassFile,
    attributes: &[AttributeInfo],
) -> Vec<JavaAnnotationSemantic> {
    attributes
        .iter()
        .filter_map(|attribute| match &attribute.kind {
            AttributeKind::Known(KnownAttribute::Annotations(list)) => {
                Some((list, annotation_visibility(&attribute.name)))
            }
            _ => None,
        })
        .flat_map(|(list, visibility)| {
            list.annotations.iter().map(move |annotation| {
                convert_annotation(&class_file.constant_pool, annotation, visibility)
            })
        })
        .collect()
}

/// Runtime visibility of one annotation attribute (JRX-M4-002 §6.2).
fn annotation_visibility(name: &str) -> AnnotationVisibility {
    match name {
        "RuntimeVisibleAnnotations" | "RuntimeVisibleTypeAnnotations" => {
            AnnotationVisibility::RuntimeVisible
        }
        "RuntimeInvisibleAnnotations" | "RuntimeInvisibleTypeAnnotations" => {
            AnnotationVisibility::RuntimeInvisible
        }
        // An unrecognized name must not be dressed up as visible: the
        // generator decides separately whether the annotation is
        // printable in source.
        _ => AnnotationVisibility::Unknown,
    }
}

/// Per-parameter annotation lists, in file order.
pub fn parameter_annotations(attributes: &[AttributeInfo]) -> Option<&[Vec<Annotation>]> {
    known_attributes(attributes).find_map(|known| match known {
        KnownAttribute::ParameterAnnotations(list) => Some(list.parameters.as_slice()),
        _ => None,
    })
}

fn convert_annotation(
    pool: &ConstantPool,
    annotation: &Annotation,
    visibility: AnnotationVisibility,
) -> JavaAnnotationSemantic {
    let annotation_type = descriptor_type_ref(pool, annotation.type_index);
    let metadata_id = annotation_type
        .display_name
        .clone()
        .unwrap_or_else(|| "<unresolved-annotation-type>".to_string());
    JavaAnnotationSemantic {
        annotation_type,
        elements: annotation
            .element_value_pairs
            .iter()
            .map(|pair| {
                (
                    pool.utf8(pair.element_name_index)
                        .unwrap_or("<unknown>")
                        .to_string(),
                    convert_element(pool, pair),
                )
            })
            .collect(),
        visibility,
        origin: SemanticOrigin::from_metadata(vec![SourceOrigin::DebugMetadata { metadata_id }]),
    }
}

/// Resolves an annotation or class descriptor (`Lcom/example/Foo;`).
fn descriptor_type_ref(pool: &ConstantPool, index: ConstantPoolIndex) -> JavaTypeRef {
    let text = pool.utf8(index).unwrap_or("<unknown>");
    let internal = strip_descriptor_object(text);
    let binary = binary_name_of(internal);
    // The spelling kept here is already qualified, so import reconstruction has
    // nothing to add for it (§4.4).
    JavaTypeRef::resolved(
        None,
        binary.clone(),
        TypeOrigin::ClassDescriptor,
        TypeResolutionStatus::PartiallyResolved,
    )
    .with_binary(binary)
}

/// Strips the `L`/`;` wrapper of an object descriptor.
pub fn strip_descriptor_object(descriptor: &str) -> &str {
    descriptor
        .strip_prefix('L')
        .and_then(|rest| rest.strip_suffix(';'))
        .unwrap_or(descriptor)
}

fn convert_element(pool: &ConstantPool, pair: &ElementValuePair) -> JavaAnnotationElement {
    convert_value(pool, &pair.value)
}

/// Converts one annotation element value.
///
/// Array elements are converted directly: synthesising a fake name index
/// for them would invent a class-file fact that is not there.
fn convert_value(pool: &ConstantPool, value: &ElementValue) -> JavaAnnotationElement {
    match value {
        ElementValue::Const {
            const_value_index, ..
        } => constant_semantic(pool, *const_value_index).map_or(
            JavaAnnotationElement::Unknown,
            JavaAnnotationElement::Constant,
        ),
        ElementValue::EnumConst {
            type_name_index,
            const_name_index,
        } => JavaAnnotationElement::EnumConstant {
            enum_type: descriptor_type_ref(pool, *type_name_index),
            constant_name: pool
                .utf8(*const_name_index)
                .unwrap_or("<unknown>")
                .to_string(),
        },
        ElementValue::Class { class_info_index } => {
            JavaAnnotationElement::ClassLiteral(descriptor_type_ref(pool, *class_info_index))
        }
        ElementValue::Annotation(nested) => JavaAnnotationElement::NestedAnnotation(
            convert_annotation(pool, nested, AnnotationVisibility::Unknown),
        ),
        ElementValue::Array(values) => JavaAnnotationElement::Array(
            values
                .iter()
                .map(|element| convert_value(pool, element))
                .collect(),
        ),
    }
}

/// Generic `Signature` text of the class's own fields, keyed by field name.
///
/// The descriptor a field read carries is erased; the type arguments of
/// `ConcurrentMap<String, ServiceSnapshot>` survive only in the attribute,
/// and a cast after a generic call off that field is the compiler's text
/// exactly when the argument proves the target (JVMS 4.7.9, §9.4).
fn field_signature_texts(class_file: &ClassFile) -> BTreeMap<String, String> {
    let mut texts = BTreeMap::new();
    for field in &class_file.fields {
        let Some(name) = class_file.constant_pool.utf8(field.name_index) else {
            continue;
        };
        let Some(signature) = known_attributes(&field.attributes).find_map(|known| match known {
            KnownAttribute::Signature(signature) => Some(signature),
            _ => None,
        }) else {
            continue;
        };
        if let Some(text) = class_file.constant_pool.utf8(signature.signature_index) {
            texts.insert(name.to_string(), text.to_string());
        }
    }
    texts
}

/// Reads a `Signature` attribute and records unparsed text (§4.6, P2).
fn signature_facts(
    class_file: &ClassFile,
    attributes: &[AttributeInfo],
    diagnostics: &mut Vec<RecoveryDiagnostic>,
) -> Option<SignatureFacts> {
    let signature = known_attributes(attributes).find_map(|known| match known {
        KnownAttribute::Signature(signature) => Some(signature),
        _ => None,
    })?;
    let text = class_file.constant_pool.utf8(signature.signature_index)?;
    let facts = SignatureFacts::parse(text);
    if facts.unparsed {
        diagnostics.push(RecoveryDiagnostic::warning(
            RecoveryStage::Adapt,
            codes::RCV_ADAPT_006,
            "generic signature is preserved verbatim but not parsed".to_string(),
        ));
    }
    Some(facts)
}

/// Registers the formal type parameters parsed out of a signature.
///
/// Every parameter becomes a `TypeVariable` entity in the shared type
/// table, so a later stage that meets the same name inside the same
/// declaration resolves to the same identity (§4.6, P2).
fn formal_type_parameter_ids(
    type_table: &mut JavaTypeTable,
    context: &str,
    owner: Option<&JavaDeclarationId>,
    facts: Option<&SignatureFacts>,
) -> Vec<JavaTypeId> {
    let Some(facts) = facts else {
        return Vec::new();
    };
    facts
        .formal_parameters
        .iter()
        .map(|name| {
            let entity = JavaTypeSemantic::new(
                context,
                JavaTypeKind::TypeVariable(super::model::types::JavaTypeVariable {
                    name: name.clone(),
                    owner: owner.cloned(),
                    bounds: Vec::new(),
                }),
                TypeOrigin::GenericSignature,
            );
            let reference = type_table.register(entity);
            reference
                .type_id
                .unwrap_or_else(|| SemanticIdBuilder::type_id(context, name))
        })
        .collect()
}

/// The source-level simple name this class file claims for itself in its own
/// `InnerClasses` attribute.
///
/// Local classes carry a numeric javac discriminator in the binary name
/// (`Outer$1Local`) while the attribute records the declared name (`Local`), and
/// anonymous classes have no name in either place, which is why the caller keeps
/// the binary tail as the fallback (JVMS §4.7.8).
fn declared_inner_name(class_file: &ClassFile) -> Option<String> {
    let entries = known_attributes(&class_file.attributes).find_map(|known| match known {
        KnownAttribute::InnerClasses(classes) => Some(classes),
        _ => None,
    })?;
    entries.classes.iter().find_map(|entry| {
        if entry.inner_class_info_index != class_file.this_class {
            return None;
        }
        entry
            .inner_name_index
            .and_then(|index| class_file.constant_pool.utf8(index))
            .map(str::to_string)
    })
}

/// Collects the nested-type entities proven by `InnerClasses`.
///
/// Only entries whose outer class is this class count; nesting is never
/// guessed from `$` (JRX-M4-002 §5.3).
fn nested_type_ids(
    class_file: &ClassFile,
    context: &str,
    type_table: &mut JavaTypeTable,
    diagnostics: &mut Vec<RecoveryDiagnostic>,
) -> Vec<JavaTypeId> {
    let Some(entries) = known_attributes(&class_file.attributes).find_map(|known| match known {
        KnownAttribute::InnerClasses(classes) => Some(classes),
        _ => None,
    }) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for entry in &entries.classes {
        if entry.outer_class_info_index != Some(class_file.this_class) {
            continue;
        }
        let Some(name) = class_file
            .constant_pool
            .class_name(entry.inner_class_info_index)
        else {
            diagnostics.push(RecoveryDiagnostic::warning(
                RecoveryStage::Adapt,
                codes::RCV_ADAPT_007,
                "InnerClasses entry has an unresolvable inner class index",
            ));
            continue;
        };
        if name == context {
            // The entry describing this class belongs to its outer class.
            continue;
        }
        let reference =
            register_internal_name(type_table, context, name, TypeOrigin::ClassDescriptor);
        ids.push(
            reference
                .type_id
                .unwrap_or_else(|| SemanticIdBuilder::type_id(context, name)),
        );
    }
    if let Some(enclosing) =
        known_attributes(&class_file.attributes).find_map(|known| match known {
            KnownAttribute::EnclosingMethod(enclosing) => Some(enclosing),
            _ => None,
        })
    {
        let enclosing_name = class_file.constant_pool.class_name(enclosing.class_index);
        if enclosing_name.is_some_and(|name| name != context) {
            diagnostics.push(RecoveryDiagnostic::warning(
                RecoveryStage::Adapt,
                codes::RCV_ADAPT_007,
                "EnclosingMethod names a class that is not this class's outer entry",
            ));
        }
    }
    ids
}

/// The simple name this class file carries as a *named* member of `outer`.
///
/// A nested class is compiled into a class file of its own, so recovering one
/// Java declaration out of `Outer.class` plus `Outer$Inner.class` first needs to
/// know which side owns the other. `InnerClasses` is that evidence: an entry
/// whose inner class is this file, that names an outer class, and that carries
/// an `inner_name_index` (JVMS 4.7.3). The last test is what separates a member
/// type from the two shapes that must not be pulled into the outer body: an
/// anonymous class has no name at all, and a local class is declared inside a
/// method, where the outer class body is the wrong place for it.
pub fn member_type_name(class_file: &ClassFile, outer_internal_name: &str) -> Option<String> {
    let entries = known_attributes(&class_file.attributes).find_map(|known| match known {
        KnownAttribute::InnerClasses(classes) => Some(classes),
        _ => None,
    })?;
    let entry = entries.classes.iter().find(|entry| {
        entry.inner_class_info_index == class_file.this_class
            && entry.inner_name_index.is_some()
            && entry
                .outer_class_info_index
                .and_then(|index| class_file.constant_pool.class_name(index))
                == Some(outer_internal_name)
    })?;
    let name = class_file
        .constant_pool
        .utf8(entry.inner_name_index?)
        .unwrap_or_default();
    (!name.is_empty()).then(|| name.to_string())
}

/// Internal name of a parsed class file, which is what a member test compares.
pub fn class_internal_name(class_file: &ClassFile) -> Option<&str> {
    class_file.constant_pool.class_name(class_file.this_class)
}

/// Whether this class file holds an **anonymous** class.
///
/// The evidence is its own `InnerClasses` entry stating no `inner_name_index`, which
/// JVMS 4.7.8 reserves for exactly this case: an anonymous class has no name in the
/// source, so javac cannot record one. `module-info` and an array class carry no
/// self-entry at all and stay out.
///
/// The distinction decides where the recovered declaration goes. A named member moves
/// into the outer body, and a local class stays a file of its own because its
/// declaration sits inside a method; an anonymous class is neither, because JLS 15.9.5
/// writes it as the `new T(...) { ... }` expression that created it (JRX-M4-011 §5.2).
pub fn is_anonymous_class(class_file: &ClassFile) -> bool {
    known_attributes(&class_file.attributes)
        .find_map(|known| match known {
            KnownAttribute::InnerClasses(classes) => Some(classes),
            _ => None,
        })
        .is_some_and(|entries| {
            entries.classes.iter().any(|entry| {
                entry.inner_class_info_index == class_file.this_class
                    && entry.inner_name_index.is_none()
            })
        })
}

/// ACC_STATIC as it appears on an `InnerClasses` entry (JVMS 4.7.8). Distinct
/// from the field/method `ACC_STATIC` bit and never set on the class-file
/// header, whose flag table (JVMS 4.1) has no static entry for a class.
pub const INNER_CLASS_STATIC: u16 = 0x0008;
/// ACC_PRIVATE as it appears on an `InnerClasses` entry (JVMS 4.7.8).
pub const INNER_CLASS_PRIVATE: u16 = 0x0002;
/// ACC_PROTECTED as it appears on an `InnerClasses` entry (JVMS 4.7.8).
pub const INNER_CLASS_PROTECTED: u16 = 0x0004;

/// The `inner_class_access_flags` this class file carries as a *named* member of
/// `outer`, which is where javac records that a static nested class is `static`.
///
/// The class-file header's own `access_flags` cannot see this bit: JVMS 4.1
/// reserves 0x0008 for `ACC_STATIC` only on fields and methods, and the class
/// access-flag table has no `static` entry at all. For a member type the source
/// `static` modifier lives in the *outer's* `InnerClasses` entry (JVMS 4.7.8),
/// so a recovery that reads only the class header renders `class Snapshot` and
/// silently changes a static nested class into an inner one - which then fails
/// to compile against `new TruthTypeShapes.Snapshot(state, when)` because an
/// inner class needs the outer instance as a hidden argument (JLS 8.1.3, 8.5.1).
pub fn member_type_access_flags(class_file: &ClassFile, outer_internal_name: &str) -> Option<u16> {
    let entries = known_attributes(&class_file.attributes).find_map(|known| match known {
        KnownAttribute::InnerClasses(classes) => Some(classes),
        _ => None,
    })?;
    entries
        .classes
        .iter()
        .find(|entry| {
            entry.inner_class_info_index == class_file.this_class
                && entry.inner_name_index.is_some()
                && entry
                    .outer_class_info_index
                    .and_then(|index| class_file.constant_pool.class_name(index))
                    == Some(outer_internal_name)
        })
        .map(|entry| entry.inner_class_access_flags)
}

/// Internal names declared by an `Exceptions` attribute.
pub fn thrown_internal_names(class_file: &ClassFile, method: &MethodInfo) -> Vec<String> {
    exceptions_attribute(&method.attributes).map_or_else(Vec::new, |list| {
        resolved_names(class_file, &list.exception_index_table)
    })
}

fn exceptions_attribute(attributes: &[AttributeInfo]) -> Option<&ExceptionsAttribute> {
    known_attributes(attributes).find_map(|known| match known {
        KnownAttribute::Exceptions(list) => Some(list),
        _ => None,
    })
}

fn method_parameters_attribute(attributes: &[AttributeInfo]) -> Option<&[MethodParameter]> {
    known_attributes(attributes).find_map(|known| match known {
        KnownAttribute::MethodParameters(list) => Some(list.parameters.as_slice()),
        _ => None,
    })
}

fn resolved_names(class_file: &ClassFile, indices: &[ConstantPoolIndex]) -> Vec<String> {
    indices
        .iter()
        .filter_map(|index| class_file.constant_pool.class_name(*index))
        .map(str::to_string)
        .collect()
}

fn known_attributes(attributes: &[AttributeInfo]) -> impl Iterator<Item = &KnownAttribute> {
    attributes.iter().filter_map(|attribute| {
        if let AttributeKind::Known(known) = &attribute.kind {
            Some(known)
        } else {
            None
        }
    })
}

/// Resolves a UTF-8 entry, falling back for an unreadable index.
///
/// The fallback is a placeholder, never a name: callers keep the node
/// `Partial`/`Approximate` when it is used, so an unreadable constant
/// pool entry cannot masquerade as recovered source.
fn resolved(class_file: &ClassFile, index: ConstantPoolIndex, fallback: &str) -> String {
    class_file
        .constant_pool
        .utf8(index)
        .unwrap_or(fallback)
        .to_string()
}

/// Origin for a fact read straight out of the class-file attributes.
fn metadata_origin(context: &str, part: &str) -> SemanticOrigin {
    SemanticOrigin::from_metadata(vec![SourceOrigin::DebugMetadata {
        metadata_id: format!("{context}#{part}"),
    }])
}

/// Aggregated per-method adaptation of one class.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassAdaptation {
    /// Per-method inputs, in class-file method order.
    pub methods: Vec<MethodSemanticInput>,
    /// Aggregate recovery status of the adapted input set.
    pub status: RecoveryStatus,
}

impl ClassAdaptation {
    /// Adapts every analysis result against the class-file method order.
    ///
    /// Results are matched by the M3 label; a method without a result and
    /// a result without a method are both reported instead of being
    /// quietly dropped, because either one means the caller fed the
    /// adapter the wrong artifact set.
    pub fn adapt(
        class_file: &ClassFile,
        analyses: &[MethodAnalysisResult],
    ) -> Result<Self, AdapterMismatch> {
        let by_label: BTreeMap<String, &MethodAnalysisResult> = analyses
            .iter()
            .map(|analysis| (analysis.method.clone(), analysis))
            .collect();
        let mut methods = Vec::with_capacity(class_file.methods.len());
        let mut unmatched = Vec::new();
        for method in &class_file.methods {
            let label = crate::semantic::input::method_label(class_file, method);
            match by_label.get(&label) {
                Some(analysis) => methods.push(adapt_method_analysis(class_file, method, analysis)),
                None => unmatched.push(label),
            }
        }
        let stale: Vec<String> = by_label
            .keys()
            .filter(|label| !methods.iter().any(|input| &input.method_label == *label))
            .cloned()
            .collect();
        if !unmatched.is_empty() || !stale.is_empty() {
            return Err(AdapterMismatch { unmatched, stale });
        }
        let status = RecoveryStatus::aggregate(
            methods
                .iter()
                .map(|input| input.recovery_status)
                .collect::<Vec<_>>(),
        );
        Ok(Self { methods, status })
    }

    /// Inputs whose body may be recovered.
    pub fn recoverable(&self) -> Vec<&MethodSemanticInput> {
        self.methods
            .iter()
            .filter(|input| input.body_allowed())
            .collect()
    }
}

/// The analysis results do not line up with the class file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterMismatch {
    /// Methods with no analysis result at all.
    pub unmatched: Vec<String>,
    /// Results whose method is not in the class file.
    pub stale: Vec<String>,
}

impl std::fmt::Display for AdapterMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} method(s) without analysis result, {} stale result(s)",
            self.unmatched.len(),
            self.stale.len()
        )
    }
}

impl std::error::Error for AdapterMismatch {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::orchestration::{AnalysisOptions, MethodAnalyzer};
    use crate::classfile::diagnostics::DiagnosticSeverity;
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, CpEntry, code_payload};
    use crate::recovery::model::declarations::Visibility;
    use crate::semantic::types::verification_type::{ObjectType, UninitializedObject};

    /// `iconst_1; istore_0; iload_0; ireturn`: the smallest body M3
    /// completes every stage on.
    const LINEAR: &[u8] = &[0x04, 0x3B, 0x1A, 0xAC];
    /// `goto` past the end of the code: the M2 structural verdict fails.
    const BROKEN: &[u8] = &[0xA7, 0x7F, 0xFF, 0xB1];
    /// `jsr` + `ret` under major 50: M2's verdict is `Unsupported`.
    const SUBROUTINE: &[u8] = &[0xA8, 0x00, 0x03, 0x00, 0xA9, 0x00, 0xB1];

    /// Big-endian u2 sequence, the payload shape of the index tables.
    fn u2s(values: &[u16]) -> Vec<u8> {
        let mut out = Vec::with_capacity(values.len() * 2);
        for value in values {
            out.extend_from_slice(&value.to_be_bytes());
        }
        out
    }

    /// A `LocalVariableTable`/`LocalVariableTypeTable` payload.
    fn variable_table(entries: &[(u16, u16, u16, u16, u16)]) -> Vec<u8> {
        let mut out = u2s(&[u16::try_from(entries.len()).unwrap_or(u16::MAX)]);
        for (start, length, name, descriptor, slot) in entries {
            out.extend_from_slice(&u2s(&[*start, *length, *name, *descriptor, *slot]));
        }
        out
    }

    /// One `*Annotations` payload carrying a single annotation.
    fn annotation_table(type_index: u16, pairs: &[(u16, u8, u16)]) -> Vec<u8> {
        let mut out = u2s(&[
            1,
            type_index,
            u16::try_from(pairs.len()).unwrap_or(u16::MAX),
        ]);
        for (name_index, tag, value_index) in pairs {
            out.extend_from_slice(&u2s(&[*name_index]));
            out.push(*tag);
            out.extend_from_slice(&u2s(&[*value_index]));
        }
        out
    }

    fn parse(bytes: &[u8]) -> ClassFile {
        ClassParser::parse(bytes, &ParseOptions::default())
            .expect("fixture must parse")
            .class_file
    }

    fn code(body: &[u8]) -> Vec<(String, Vec<u8>)> {
        vec![("Code".to_string(), code_payload(2, 4, body, &[], &[]))]
    }

    /// A public static method `Test.m` and the real M3 result for it.
    fn analyzed(body: &[u8], descriptor: &str) -> (ClassFile, MethodAnalysisResult) {
        let mut builder = ClassBuilder::minimal();
        builder.method(0x0009, "m", descriptor, code(body));
        let class = parse(&builder.build());
        let analysis =
            MethodAnalyzer::analyze_method(&class, &class.methods[0], &AnalysisOptions::default());
        (class, analysis)
    }

    /// The recovery input for one genuinely analyzed method.
    fn adapted(body: &[u8], descriptor: &str) -> MethodSemanticInput {
        let (class, analysis) = analyzed(body, descriptor);
        adapt_method_analysis(&class, &class.methods[0], &analysis)
    }

    /// An analysis result carrying a verdict only: the artifacts are
    /// exactly the ones the caller wants to probe.
    fn bare(status: AnalysisStatus) -> MethodAnalysisResult {
        MethodAnalysisResult {
            method: "Test.m:()V".to_string(),
            status,
            stages: Vec::new(),
            cfg: None,
            dominance: None,
            post_status: status,
            loops: None,
            ir: None,
            ssa: None,
            def_use: None,
            dataflow: None,
            types: None,
            diagnostics: Vec::new(),
        }
    }

    fn has_code(input: &MethodSemanticInput, code: &str, severity: DiagnosticSeverity) -> bool {
        input
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == code && diagnostic.severity == severity)
    }

    #[test]
    fn consumption_matrix_follows_frozen_decision() {
        let matrix = [
            (RecoveryStatus::Complete, InputConsumption::Full),
            (RecoveryStatus::Approximate, InputConsumption::Full),
            (RecoveryStatus::Partial, InputConsumption::PartialArtifacts),
            (RecoveryStatus::Unsupported, InputConsumption::Degraded),
            (RecoveryStatus::Failed, InputConsumption::Rejected),
            (RecoveryStatus::Cancelled, InputConsumption::Stopped),
        ];
        for (status, expected) in matrix {
            assert_eq!(
                InputConsumption::from_status(status),
                expected,
                "{status:?}"
            );
        }
        // Only the two consuming rules may produce a method body.
        for consumption in [
            InputConsumption::Full,
            InputConsumption::PartialArtifacts,
            InputConsumption::Degraded,
            InputConsumption::Rejected,
            InputConsumption::Stopped,
        ] {
            assert_eq!(
                consumption.accepts_body(),
                matches!(
                    consumption,
                    InputConsumption::Full | InputConsumption::PartialArtifacts
                ),
                "{consumption:?}"
            );
        }
        let tags: Vec<&str> = [
            InputConsumption::Full,
            InputConsumption::PartialArtifacts,
            InputConsumption::Degraded,
            InputConsumption::Rejected,
            InputConsumption::Stopped,
        ]
        .iter()
        .map(|consumption| consumption.tag())
        .collect();
        let unique: std::collections::BTreeSet<&str> = tags.iter().copied().collect();
        assert_eq!(
            unique.len(),
            tags.len(),
            "report tags must be distinct: {tags:?}"
        );
    }

    #[test]
    fn adaptation_never_invents_a_cancellation() {
        // Cancellation is a recovery-side decision; no M3 verdict can
        // imply it, so the adapter must not launder a skipped run into a
        // cancelled one (M4-001 §8.4 keeps the two apart).
        for status in [
            AnalysisStatus::Complete,
            AnalysisStatus::Partial,
            AnalysisStatus::Unsupported,
            AnalysisStatus::Unknown,
            AnalysisStatus::Failed,
            AnalysisStatus::Skipped,
        ] {
            assert_ne!(
                RecoveryStatus::from_analysis(status),
                RecoveryStatus::Cancelled
            );
        }
        assert_eq!(
            RecoveryStatus::from_analysis(AnalysisStatus::Skipped),
            RecoveryStatus::Unsupported,
            "a stage that never ran proves no capability"
        );
        let class = {
            let mut builder = ClassBuilder::minimal();
            builder.method(0x0009, "m", "()V", code(LINEAR));
            parse(&builder.build())
        };
        let input =
            adapt_method_analysis(&class, &class.methods[0], &bare(AnalysisStatus::Skipped));
        assert_eq!(input.consumption, InputConsumption::Degraded);
        assert!(has_code(
            &input,
            codes::RCV_ADAPT_003,
            DiagnosticSeverity::Warning
        ));
    }

    #[test]
    fn complete_analysis_is_consumed_in_full() {
        let input = adapted(LINEAR, "()I");
        assert_eq!(input.analysis_status, AnalysisStatus::Complete);
        assert_eq!(input.recovery_status, RecoveryStatus::Complete);
        assert_eq!(input.consumption, InputConsumption::Full);
        assert_eq!(input.method_label, "Test.m:()I");
        assert_eq!(
            input.method_context, input.method_label,
            "identity context is the label"
        );
        assert!(input.has_ir() && input.has_ssa() && input.has_control_facts());
        assert!(input.body_allowed());
        assert_eq!(input.max_locals, 4);
        assert!(
            !input
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.is_blocking()),
            "{:?}",
            input.diagnostics
        );
        assert!(
            input.uncertainties.is_empty(),
            "a full consumption has no gaps"
        );
    }

    #[test]
    fn failed_analysis_produces_no_method_body() {
        let input = adapted(BROKEN, "()V");
        assert_eq!(input.recovery_status, RecoveryStatus::Failed);
        assert_eq!(input.consumption, InputConsumption::Rejected);
        assert!(!input.body_allowed());
        assert!(input.ir.is_none(), "a failed analysis carries no IR");
        assert!(has_code(
            &input,
            codes::RCV_ADAPT_002,
            DiagnosticSeverity::Error
        ));
        // Rejection is a fact about the input, not an uncertainty: no
        // downstream stage may read a gap into it.
        assert!(input.uncertainties.is_empty());
    }

    #[test]
    fn unsupported_analysis_degrades_the_whole_body() {
        let mut builder = ClassBuilder::minimal();
        builder.major = 50;
        builder.method(0x0009, "m", "()V", code(SUBROUTINE));
        let class = parse(&builder.build());
        let analysis =
            MethodAnalyzer::analyze_method(&class, &class.methods[0], &AnalysisOptions::default());
        assert_eq!(
            analysis.status,
            AnalysisStatus::Unsupported,
            "{:?}",
            analysis.diagnostics
        );
        let input = adapt_method_analysis(&class, &class.methods[0], &analysis);
        assert_eq!(input.recovery_status, RecoveryStatus::Unsupported);
        assert_eq!(input.consumption, InputConsumption::Degraded);
        assert!(!input.body_allowed(), "the degradation is method-wide");
        assert!(has_code(
            &input,
            codes::RCV_ADAPT_003,
            DiagnosticSeverity::Warning
        ));
        assert!(
            input.uncertainties.iter().any(|uncertainty| {
                uncertainty.reason == UncertaintyReason::UnsupportedOpcodeSemantics
                    && uncertainty.reason.is_capability_boundary()
            }),
            "{:?}",
            input.uncertainties
        );
    }

    #[test]
    fn partial_analysis_names_every_missing_artifact() {
        let (class, full) = analyzed(LINEAR, "()I");
        let mut partial = full.clone();
        partial.status = AnalysisStatus::Partial;
        partial.ssa = None;
        partial.def_use = None;
        partial.dominance = None;
        partial.types = None;
        let input = adapt_method_analysis(&class, &class.methods[0], &partial);
        assert_eq!(input.recovery_status, RecoveryStatus::Partial);
        assert_eq!(input.consumption, InputConsumption::PartialArtifacts);
        // What survived is still usable: partiality is not rejection.
        assert!(input.body_allowed());
        assert!(!input.has_ssa() && !input.has_control_facts());
        let reasons: Vec<UncertaintyReason> = input
            .uncertainties
            .iter()
            .map(|uncertainty| uncertainty.reason)
            .collect();
        assert_eq!(reasons, vec![UncertaintyReason::MissingMetadata; 4]);
        assert!(
            input
                .uncertainties
                .iter()
                .all(|uncertainty| !uncertainty.reason.is_capability_boundary()),
            "a missing artifact is a gap, not a capability boundary"
        );
        for name in ["ssa", "dominance", "def_use", "types"] {
            assert!(
                input
                    .uncertainties
                    .iter()
                    .any(|uncertainty| uncertainty.description.contains(name)),
                "{name} must be named as missing: {:?}",
                input.uncertainties
            );
        }
        assert!(
            !input
                .uncertainties
                .iter()
                .any(|uncertainty| uncertainty.description.contains(" ir ")),
            "the surviving IR must not be reported as missing"
        );
        // The uncertainty covers the inferred evidence only: it may not
        // reach out to metadata the adapter actually read.
        assert!(
            input
                .uncertainties
                .iter()
                .all(|uncertainty| uncertainty.affected_sources == vec![SourceOrigin::Inferred])
        );
    }

    #[test]
    fn missing_ir_is_a_finding_not_a_new_failure() {
        let (class, full) = analyzed(LINEAR, "()I");
        let mut no_ir = full.clone();
        no_ir.status = AnalysisStatus::Partial;
        no_ir.ir = None;
        let input = adapt_method_analysis(&class, &class.methods[0], &no_ir);
        // The adapter degrades instead of inventing structure: the status
        // stays Partial, and statement recovery is what gets skipped.
        assert_eq!(input.consumption, InputConsumption::PartialArtifacts);
        assert!(!input.body_allowed());
        assert!(has_code(
            &input,
            codes::RCV_ADAPT_001,
            DiagnosticSeverity::Warning
        ));
        assert!(
            input
                .uncertainties
                .iter()
                .any(|uncertainty| uncertainty.description.contains(" ir "))
        );
    }

    #[test]
    fn exception_table_entries_keep_first_match_order() {
        let mut builder = ClassBuilder::minimal();
        let io = builder.class("java/io/IOException");
        let runtime = builder.class("java/lang/RuntimeException");
        // Eight `nop` bytes give the handlers legal in-range offsets.
        let handlers = [(0, 2, 3, io), (0, 2, 5, runtime), (0, 2, 7, 0)];
        builder.method(
            0x0009,
            "m",
            "()V",
            vec![(
                "Code".to_string(),
                code_payload(2, 4, &[0x00; 8], &handlers, &[]),
            )],
        );
        let class = parse(&builder.build());
        let input =
            adapt_method_analysis(&class, &class.methods[0], &bare(AnalysisStatus::Complete));
        let catches: Vec<Option<String>> = input
            .protected_regions
            .iter()
            .map(|region| region.catch_type.clone())
            .collect();
        // Sorting by type or by handler would change which handler wins,
        // so the file order is preserved verbatim (M4-006 §6).
        assert_eq!(
            catches,
            vec![
                Some("java/io/IOException".to_string()),
                Some("java/lang/RuntimeException".to_string()),
                None,
            ]
        );
        assert_eq!(
            input.protected_regions[2].handler_offset, 7,
            "catch-all stays last"
        );
        assert_eq!(
            input.protected_regions[0].end_offset, 2,
            "end_pc is exclusive"
        );
    }

    #[test]
    fn debug_tables_are_read_in_file_order_with_descriptor_first() {
        let mut builder = ClassBuilder::minimal();
        let name_x = builder.utf8("x");
        let desc_i = builder.utf8("I");
        let desc_generic = builder.utf8("Ljava/util/List<Ljava/lang/String;>;");
        let payload = vec![
            (
                builder.utf8("LocalVariableTable"),
                variable_table(&[(0, 3, name_x, desc_i, 0)]),
            ),
            (
                builder.utf8("LocalVariableTypeTable"),
                variable_table(&[(0, 3, name_x, desc_generic, 0)]),
            ),
        ];
        builder.method(
            0x0009,
            "m",
            "()I",
            vec![(
                "Code".to_string(),
                code_payload(2, 4, LINEAR, &[], &payload),
            )],
        );
        let class = parse(&builder.build());
        let code =
            crate::semantic::input::code_attribute(&class.methods[0]).expect("code attribute");
        let facts = debug_facts(&class, code);
        assert_eq!(facts.len(), 2, "both tables are read");
        assert_eq!(facts[0].descriptor, "I");
        assert!(!facts[0].from_type_table);
        assert_eq!(facts[1].descriptor, "Ljava/util/List<Ljava/lang/String;>;");
        assert!(facts[1].from_type_table);
        assert_eq!(facts[0].start_offset, 0);
        assert_eq!(facts[0].length, 3);

        let input =
            adapt_method_analysis(&class, &class.methods[0], &bare(AnalysisStatus::Complete));
        assert_eq!(
            input.debug_variables, facts,
            "the adapter keeps the table order"
        );
        // First match wins inside one slot, so the descriptor entry names
        // the slot and the generic entry stays available as evidence.
        assert_eq!(
            input
                .debug_name_for(0, 2)
                .map(|fact| fact.descriptor.as_str()),
            Some("I")
        );
        assert_eq!(
            input.debug_name_for(0, 3),
            None,
            "the live range ends at start+length"
        );
        assert_eq!(
            input.debug_name_for(1, 0),
            None,
            "other slots are not covered"
        );
    }

    #[test]
    fn declarations_are_assembled_without_any_analysis() {
        let mut builder = ClassBuilder::minimal();
        let constant = builder.push(CpEntry::Integer(42));
        builder.field(
            0x001A,
            "MAX",
            "I",
            vec![("ConstantValue".to_string(), u2s(&[constant]))],
        );
        builder.field(0x0002, "count", "I", Vec::new());
        let ioobe = builder.class("java/lang/IndexOutOfBoundsException");
        builder.method(
            0x0001,
            "m",
            "(ILjava/lang/String;)V",
            vec![("Exceptions".to_string(), u2s(&[1, ioobe]))],
        );
        builder.method(0x0001, "<init>", "()V", Vec::new());
        let class = parse(&builder.build());
        let facts = assemble_declarations(&class);
        assert!(facts.diagnostics.is_empty(), "{:?}", facts.diagnostics);
        assert_eq!(facts.class.class_kind, JavaClassKind::Class);
        assert_eq!(facts.class.name, "Test");
        assert_eq!(
            facts.class.package_name, None,
            "a default-package class has no prefix"
        );
        assert!(
            facts.class.superclass.is_none(),
            "java/lang/Object is implicit in source"
        );
        assert_eq!(facts.class.modifiers.visibility, Visibility::Public);
        assert_eq!(facts.class.major_version, 52);

        let max = &facts.class.fields[0];
        assert_eq!(max.constant_value, Some(JavaConstantSemantic::Int(42)));
        assert!(max.modifiers.flags.contains(&JavaModifier::Static));
        assert!(max.modifiers.flags.contains(&JavaModifier::Final));
        assert_eq!(max.field_type.display_name.as_deref(), Some("int"));
        assert_eq!(
            max.field_type.confidence,
            SemanticConfidence::Certain,
            "a descriptor proves it"
        );
        assert_eq!(max.status, SemanticNodeStatus::Complete);
        assert_eq!(facts.class.fields[1].constant_value, None);
        assert_eq!(
            facts.class.fields[1].modifiers.visibility,
            Visibility::Private
        );

        let method = &facts.class.methods[0];
        assert_eq!(method.method_kind, JavaMethodKind::Ordinary);
        assert_eq!(
            method
                .thrown_types
                .iter()
                .map(|reference| reference.display_name.clone())
                .collect::<Vec<_>>(),
            vec![Some("IndexOutOfBoundsException".to_string())]
        );
        assert_eq!(method.parameters.len(), 2);
        assert_eq!(method.return_type.display_name.as_deref(), Some("void"));
        // Types are descriptor facts; names are M4-F's decision, so the
        // adapter must stay silent about them.
        assert!(
            method
                .parameters
                .iter()
                .all(|parameter| parameter.name.is_none())
        );
        assert_eq!(
            method.parameters[1].parameter_type.display_name.as_deref(),
            Some("String")
        );
        assert_eq!(
            method.parameters[1].parameter_type.confidence,
            SemanticConfidence::Certain
        );
        assert_eq!(method.parameters[0].position, 0);
        assert_eq!(
            facts.class.methods[1].method_kind,
            JavaMethodKind::Constructor
        );
        assert_eq!(
            facts.class.methods[1].name, "<init>",
            "traceability keeps the file name"
        );
        assert_ne!(method.declaration_id, facts.class.methods[1].declaration_id);
    }

    #[test]
    fn method_kind_precedence_follows_the_spec() {
        // The name test comes first: a synthetic default constructor is
        // still a constructor (§5.6).
        assert_eq!(
            classify_method("<init>", method_flags::SYNTHETIC),
            JavaMethodKind::Constructor
        );
        assert_eq!(
            classify_method("<clinit>", method_flags::STATIC),
            JavaMethodKind::StaticInitializer
        );
        assert_eq!(
            classify_method("n", method_flags::NATIVE | method_flags::SYNCHRONIZED),
            JavaMethodKind::Native
        );
        assert_eq!(
            classify_method("a", method_flags::ABSTRACT),
            JavaMethodKind::Abstract
        );
        assert_eq!(
            classify_method("b", method_flags::BRIDGE | method_flags::SYNTHETIC),
            JavaMethodKind::Bridge
        );
        assert_eq!(
            classify_method("s", method_flags::SYNTHETIC),
            JavaMethodKind::Synthetic
        );
        assert_eq!(
            classify_method("o", method_flags::FINAL),
            JavaMethodKind::Ordinary
        );
    }

    #[test]
    fn interface_methods_are_abstract_unless_they_have_code() {
        let mut builder = ClassBuilder::minimal();
        // public abstract interface
        builder.access_flags = 0x0201 | 0x0400;
        builder.method(0x0000, "legacy", "()V", Vec::new());
        builder.method(0x0400, "flagged", "()V", Vec::new());
        builder.method(0x0001, "defaultBar", "()V", code(&[0xB1]));
        builder.method(0x0008, "staticBaz", "()V", code(&[0xB1]));
        builder.method(0x0002, "privateQux", "()V", code(&[0xB1]));
        let class = parse(&builder.build());
        let facts = assemble_declarations(&class);
        assert_eq!(facts.class.class_kind, JavaClassKind::Interface);
        assert!(
            facts.class.superclass.is_none(),
            "an interface declares no superclass"
        );
        let is_abstract = |name: &str| {
            facts
                .class
                .methods
                .iter()
                .find(|method| method.name == name)
                .unwrap_or_else(|| panic!("{name} is missing"))
                .modifiers
                .flags
                .contains(&JavaModifier::Abstract)
        };
        // javac omits `abstract` on old-style interface methods, so the
        // language fact has to be recorded from the evidence.
        assert!(is_abstract("legacy"));
        assert!(is_abstract("flagged"));
        // A `default` method has a Code attribute: calling it abstract
        // would be a semantic error, not a simplification.
        assert!(!is_abstract("defaultBar"));
        assert!(!is_abstract("staticBaz"));
        assert!(!is_abstract("privateQux"));
    }

    #[test]
    fn generic_signatures_are_parsed_and_constructors_drop_class_formals() {
        let mut builder = ClassBuilder::minimal();
        let generic =
            builder.utf8("<TE::Ljava/lang/Comparable<TE>;>(Ljava/lang/Object;)Ljava/lang/Object;");
        let ctor = builder.utf8("<T:Ljava/lang/Object;>(TT;)V");
        builder.method(
            0x0001,
            "m",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            vec![("Signature".to_string(), u2s(&[generic]))],
        );
        builder.method(
            0x0001,
            "<init>",
            "(Ljava/lang/Object;)V",
            vec![("Signature".to_string(), u2s(&[ctor]))],
        );
        let class = parse(&builder.build());
        let facts = assemble_declarations(&class);
        let method = &facts.class.methods[0];
        let signature = method.signature.as_ref().expect("signature facts");
        assert!(!signature.unparsed, "the header is legal JVMS 4.7.9 text");
        assert_eq!(signature.formal_parameters, vec!["TE".to_string()]);
        assert_eq!(method.type_parameters.len(), 1);
        let entity = facts
            .type_table
            .lookup(&method.type_parameters[0])
            .expect("the formal is a table entity");
        let JavaTypeKind::TypeVariable(variable) = &entity.kind else {
            panic!("expected a type variable, got {:?}", entity.kind);
        };
        assert_eq!(variable.name, "TE");
        assert_eq!(variable.owner.as_ref(), Some(&method.declaration_id));
        assert_eq!(entity.origin, TypeOrigin::GenericSignature);

        // JVMS 4.7.9: an `<init>` signature never declares its own class
        // formals, so a parsed list there is not a declaration fact.
        let init = &facts.class.methods[1];
        assert!(
            init.type_parameters.is_empty(),
            "{:?}",
            init.type_parameters
        );
        let init_signature = init.signature.as_ref().expect("kept verbatim");
        assert!(init_signature.formal_parameters.is_empty());
        assert_eq!(init_signature.text, "<T:Ljava/lang/Object;>(TT;)V");
    }

    #[test]
    fn unparsed_signature_degrades_only_that_method() {
        let mut builder = ClassBuilder::minimal();
        let broken = builder.utf8("<T:Ljava/lang/Object;");
        builder.method(
            0x0001,
            "broken",
            "()V",
            vec![("Signature".to_string(), u2s(&[broken]))],
        );
        builder.method(0x0009, "fine", "()I", code(LINEAR));
        let class = parse(&builder.build());
        let facts = assemble_declarations(&class);
        assert!(
            facts.class.methods[0]
                .signature
                .as_ref()
                .expect("kept")
                .unparsed
        );
        assert_eq!(
            facts.class.methods[0].status,
            SemanticNodeStatus::Approximate,
            "verbatim text is usable, just not parsed"
        );
        assert_eq!(facts.class.methods[1].status, SemanticNodeStatus::Complete);
        assert!(
            facts
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == codes::RCV_ADAPT_006
                    && diagnostic.severity == DiagnosticSeverity::Warning)
        );
    }

    #[test]
    fn confidence_mapping_is_monotone_and_never_raises() {
        let ladder = [
            (TypeConfidence::Exact, SemanticConfidence::Certain),
            (TypeConfidence::Strong, SemanticConfidence::High),
            (TypeConfidence::Inferred, SemanticConfidence::Medium),
            (TypeConfidence::Conservative, SemanticConfidence::Low),
            (TypeConfidence::Unknown, SemanticConfidence::Unknown),
        ];
        for (index, (m3, model)) in ladder.iter().enumerate() {
            assert_eq!(&confidence_for_type(*m3), model, "{:?}", m3);
            // The ladder is monotone: a stronger M3 conclusion never
            // maps to a weaker model claim, and never to a stronger one
            // than the model ladder itself can express.
            if index > 0 {
                assert!(confidence_for_type(*m3) < ladder[index - 1].1, "{:?}", m3);
            }
        }
        for m3 in [TypeConfidence::Exact, TypeConfidence::Strong] {
            assert_eq!(origin_for_type(m3), TypeOrigin::M2VerificationType);
        }
        for m3 in [
            TypeConfidence::Inferred,
            TypeConfidence::Conservative,
            TypeConfidence::Unknown,
        ] {
            assert_eq!(origin_for_type(m3), TypeOrigin::M3TypeAnalysis);
        }
        assert_eq!(
            sources_for_type(&[
                TypeProvenance::Descriptor,
                TypeProvenance::HandlerParameter,
                TypeProvenance::LatticeJoin,
                TypeProvenance::HierarchyGap,
            ]),
            vec![
                SourceOrigin::DebugMetadata {
                    metadata_id: "descriptor".to_string()
                },
                SourceOrigin::DebugMetadata {
                    metadata_id: "exception-table".to_string()
                },
                SourceOrigin::Inferred,
                SourceOrigin::Inferred,
            ],
            "a lattice join is an inference rule, never a fabricated offset"
        );

        let mut table = JavaTypeTable::default();
        let conservative = TypeState {
            ty: VerificationType::Object(ObjectType::class("java/lang/String")),
            confidence: TypeConfidence::Conservative,
            provenance: vec![TypeProvenance::LatticeJoin],
        };
        let reference = type_ref_from_state(&mut table, "Test", &conservative);
        assert_eq!(reference.confidence, SemanticConfidence::Low);
        assert_eq!(reference.resolution, TypeResolutionStatus::Inferred);
        // An exact conclusion still cannot out-claim its own origin:
        // verification types top out at `High` (§4.7).
        let exact = TypeState {
            ty: VerificationType::Integer,
            confidence: TypeConfidence::Exact,
            provenance: vec![TypeProvenance::Descriptor],
        };
        let exact = type_ref_from_state(&mut table, "Test", &exact);
        assert_eq!(exact.confidence, SemanticConfidence::High);
        assert!(
            exact.confidence <= exact.origin.max_confidence(),
            "a claim may never outrank its own evidence: {exact:?}"
        );
        let unknown = TypeState {
            ty: VerificationType::Top,
            confidence: TypeConfidence::Unknown,
            provenance: Vec::new(),
        };
        assert!(type_ref_from_state(&mut table, "Test", &unknown).is_unknown());
    }

    #[test]
    fn jvm_only_states_have_no_java_spelling() {
        let mut table = JavaTypeTable::default();
        for state in [VerificationType::Top, VerificationType::ReturnAddress] {
            let reference =
                verification_type_ref(&mut table, "Test", &state, TypeOrigin::M2VerificationType);
            assert!(reference.is_unknown(), "{state:?} must stay unknown");
            assert!(
                reference.type_id.is_none(),
                "{state:?} must not enter the table"
            );
        }
        // The receiver before its own `<init>` is a state, not a type.
        let receiver = verification_type_ref(
            &mut table,
            "Test",
            &VerificationType::UninitializedThis,
            TypeOrigin::M2VerificationType,
        );
        assert_eq!(receiver.display_name.as_deref(), Some("this"));
        assert_eq!(receiver.origin, TypeOrigin::Synthetic);
        assert!(receiver.type_id.is_none());
        // An uninitialized value is the object one `new` allocated, so
        // its Java type is the allocated class - not the receiver.
        let allocated = VerificationType::Uninitialized(UninitializedObject {
            allocation_site: 4,
            allocated_type: ObjectType::class("java/util/List"),
        });
        let reference = verification_type_ref(
            &mut table,
            "Test",
            &allocated,
            TypeOrigin::M2VerificationType,
        );
        assert_eq!(reference.display_name.as_deref(), Some("List"));
        assert_ne!(reference.display_name.as_deref(), Some("this"));
        let null = verification_type_ref(
            &mut table,
            "Test",
            &VerificationType::Null,
            TypeOrigin::InferredFromContext,
        );
        assert!(matches!(
            table
                .lookup(null.type_id.as_ref().expect("registered"))
                .expect("entity")
                .kind,
            JavaTypeKind::Null
        ));
    }

    #[test]
    fn array_dimensions_come_from_the_descriptor() {
        let parsed = parse_field_descriptor("[[[I").expect("valid descriptor");
        let mut table = JavaTypeTable::default();
        let reference = field_type_ref(&parsed, &mut table, "Test", TypeOrigin::ClassDescriptor);
        assert_eq!(reference.display_name.as_deref(), Some("int[][][]"));
        let entity = table
            .lookup(reference.type_id.as_ref().expect("registered"))
            .expect("entity");
        let JavaTypeKind::Array(array) = &entity.kind else {
            panic!("expected an array, got {:?}", entity.kind);
        };
        // One `Array` level per `[`: re-counting the outermost dimension
        // would widen every restored array by one.
        assert_eq!(array.dimensions, 3);
        assert_eq!(array.component_type.display_name.as_deref(), Some("int"));
        let one = parse_field_descriptor("[[Ljava/lang/String;").expect("valid descriptor");
        let one = field_type_ref(&one, &mut table, "Test", TypeOrigin::ClassDescriptor);
        assert_eq!(one.display_name.as_deref(), Some("String[][]"));
    }

    #[test]
    fn erased_descriptor_references_are_never_generic() {
        let mut table = JavaTypeTable::default();
        let object = parse_field_descriptor("Ljava/util/List;").expect("valid descriptor");
        let erased = field_type_ref(&object, &mut table, "Test", TypeOrigin::ClassDescriptor);
        assert_eq!(
            erased.resolution,
            TypeResolutionStatus::PartiallyResolved,
            "a descriptor erases class-vs-interface and the generics"
        );
        let primitive = parse_field_descriptor("I").expect("valid descriptor");
        let primitive = field_type_ref(&primitive, &mut table, "Test", TypeOrigin::ClassDescriptor);
        assert_eq!(primitive.resolution, TypeResolutionStatus::Resolved);
    }

    #[test]
    fn constant_that_is_not_a_java_constant_degrades_the_field() {
        let mut builder = ClassBuilder::minimal();
        let owner = builder.class("Test");
        let pair = builder.name_and_type("other", "I");
        // A Fieldref is not a value: it must never be rendered as a
        // literal, so the constant stays Unknown and the field degrades.
        let broken = builder.push(CpEntry::Fieldref(owner, pair));
        builder.field(
            0x001A,
            "MAX",
            "I",
            vec![("ConstantValue".to_string(), u2s(&[broken]))],
        );
        let class = parse(&builder.build());
        let facts = assemble_declarations(&class);
        assert!(
            facts.class.fields[0]
                .constant_value
                .as_ref()
                .is_some_and(JavaConstantSemantic::is_unknown),
            "a reference is recorded as no constant, never as a literal"
        );
        assert_eq!(
            facts.class.fields[0].status,
            SemanticNodeStatus::Approximate
        );
        assert!(
            facts
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == codes::RCV_ADAPT_008
                    && diagnostic.severity == DiagnosticSeverity::Warning),
            "{:?}",
            facts.diagnostics
        );
        assert_eq!(
            facts
                .diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.code == codes::RCV_ADAPT_008)
                .count(),
            1,
            "only the unreadable constant is reported: {:?}",
            facts.diagnostics
        );
    }

    #[test]
    fn annotations_take_visibility_from_the_attribute_name() {
        let mut builder = ClassBuilder::minimal();
        let deprecated = builder.utf8("Ljava/lang/Deprecated;");
        let value = builder.utf8("value");
        let seven = builder.push(CpEntry::Integer(7));
        let payload = annotation_table(deprecated, &[(value, b'I', seven)]);
        builder.attribute("RuntimeVisibleAnnotations", payload.clone());
        builder.attribute("RuntimeInvisibleAnnotations", payload);
        let class = parse(&builder.build());
        let annotations = class_annotations(&class, &class.attributes);
        assert_eq!(annotations.len(), 2);
        assert_eq!(
            annotations[0].visibility,
            AnnotationVisibility::RuntimeVisible
        );
        assert_eq!(
            annotations[1].visibility,
            AnnotationVisibility::RuntimeInvisible
        );
        for annotation in &annotations {
            assert_eq!(
                annotation.annotation_type.display_name.as_deref(),
                Some("java.lang.Deprecated")
            );
            let element = annotation
                .elements
                .iter()
                .find(|entry| entry.0 == "value")
                .expect("value element")
                .1
                .clone();
            assert_eq!(
                element,
                JavaAnnotationElement::Constant(JavaConstantSemantic::Int(7))
            );
        }
        // A descriptor-only annotation type is erased evidence: it can
        // never be published as a resolved class reference.
        assert_eq!(
            annotations[0].annotation_type.resolution,
            TypeResolutionStatus::PartiallyResolved
        );
    }

    #[test]
    fn parameter_annotation_table_must_match_the_descriptor() {
        let mut builder = ClassBuilder::minimal();
        // Two parameter lists for a one-parameter method: malformed
        // input (JVMS 4.7.18/4.7.21), never something to paper over.
        builder.method(
            0x0001,
            "m",
            "(I)V",
            vec![(
                "RuntimeVisibleParameterAnnotations".to_string(),
                vec![0x02, 0x00, 0x00, 0x00, 0x00],
            )],
        );
        let class = parse(&builder.build());
        let facts = assemble_declarations(&class);
        assert!(
            facts
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == codes::RCV_ADAPT_008
                    && diagnostic.severity == DiagnosticSeverity::Warning),
            "{:?}",
            facts.diagnostics
        );
    }

    #[test]
    fn unparsable_descriptors_degrade_only_their_own_declaration() {
        // M1 rejects a malformed descriptor before the adapter can see
        // one, so the defensive branch is exercised against a hand-built
        // member: whatever the caller, an unparsable descriptor must
        // degrade exactly one declaration and never guess a type.
        let mut builder = ClassBuilder::minimal();
        let broken = builder.utf8("not-a-descriptor");
        builder.method(0x0009, "fine", "()I", code(LINEAR));
        let class = parse(&builder.build());
        let name_index = class.methods[0].name_index;
        let mut diagnostics = Vec::new();
        let mut table = JavaTypeTable::default();
        let method = method_semantic(
            &class,
            "Test",
            &MethodInfo {
                access_flags: 0x0001,
                name_index,
                descriptor_index: ConstantPoolIndex(broken),
                attributes: Vec::new(),
            },
            &mut table,
            &mut diagnostics,
            false,
        );
        assert_eq!(method.status, SemanticNodeStatus::Partial);
        assert!(
            method.return_type.is_unknown(),
            "never a guessed return type"
        );
        assert!(method.parameters.is_empty());
        let field = field_semantic(
            &class,
            "Test",
            &FieldInfo {
                access_flags: 0x0001,
                name_index,
                descriptor_index: ConstantPoolIndex(broken),
                attributes: Vec::new(),
            },
            &mut table,
            &mut diagnostics,
        );
        assert_eq!(field.status, SemanticNodeStatus::Partial);
        assert!(field.field_type.is_unknown());
        assert_eq!(
            diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.code == codes::RCV_ADAPT_008
                    && diagnostic.severity == DiagnosticSeverity::Warning)
                .count(),
            2,
            "{diagnostics:?}"
        );
        // A healthy sibling is untouched, and the model reports the
        // degraded census instead of hiding it.
        let mut facts = assemble_declarations(&class);
        assert_eq!(facts.class.methods[0].status, SemanticNodeStatus::Complete);
        assert_eq!(facts.class.status, SemanticNodeStatus::Complete);
        facts.class.methods[0].status = SemanticNodeStatus::Partial;
        let model = JavaSemanticModel::new(facts.class);
        assert_eq!(model.status, SemanticModelStatus::Partial);
        assert_eq!(model.census().partial, 1, "{:?}", model.census());
    }

    #[test]
    fn build_model_is_deterministic_and_leaves_bodies_to_later_stages() {
        let (class, analysis) = analyzed(LINEAR, "()I");
        let first = build_model(&class, std::slice::from_ref(&analysis));
        let second = build_model(&class, std::slice::from_ref(&analysis));
        assert_eq!(first, second, "the same input must build the same model");
        assert!(first.method_bodies.is_empty(), "R2 … R6 fill the bodies");
        assert_eq!(first.pending_bodies().len(), 1);
        assert!(first.body_index_matches_declarations());
        assert_eq!(first.status, SemanticModelStatus::Valid);
        // Every declaration the adapter proved carries provenance.
        assert!(
            first
                .provenance_of(first.class.declaration_id.as_str())
                .is_some()
        );
        for method in &first.class.methods {
            assert!(
                first
                    .provenance_of(method.declaration_id.as_str())
                    .is_some(),
                "{}",
                method.declaration_id.as_str()
            );
        }
        assert!(
            first
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic.stage == RecoveryStage::Adapt)
        );
        assert!(first.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == codes::RCV_ADAPT_005
                && diagnostic.status == Some(RecoveryStatus::Complete)
        }));
        // An unanalyzable class still yields a complete declaration
        // skeleton: the adaptation info is separate from the artifact.
        let skeleton = build_model(&class, &[]);
        assert!(skeleton.diagnostics.is_empty());
        assert_eq!(skeleton.class.methods.len(), 1);
        assert_eq!(skeleton.status, SemanticModelStatus::Valid);
    }

    #[test]
    fn class_adaptation_matches_analysis_results_by_label() {
        let (class, analysis) = analyzed(LINEAR, "()I");
        let adaptation = ClassAdaptation::adapt(&class, std::slice::from_ref(&analysis))
            .expect("the labels line up");
        assert_eq!(adaptation.methods.len(), 1);
        assert_eq!(adaptation.methods[0].method_label, "Test.m:()I");
        assert_eq!(adaptation.status, RecoveryStatus::Complete);
        assert_eq!(adaptation.recoverable().len(), 1);

        let mut degraded = analysis.clone();
        degraded.status = AnalysisStatus::Unsupported;
        let aggregate = ClassAdaptation::adapt(&class, &[degraded]).expect("label still matches");
        assert_eq!(aggregate.status, RecoveryStatus::Unsupported);
        assert!(
            aggregate.recoverable().is_empty(),
            "a degraded body is not recoverable"
        );

        // A stale result and a missing result are both reported: either
        // one means the caller fed the adapter the wrong artifact set.
        let mut stale = analysis.clone();
        stale.method = "Gone.m:()I".to_string();
        let mismatch = ClassAdaptation::adapt(&class, &[stale]).expect_err("stale result");
        assert_eq!(mismatch.unmatched, vec!["Test.m:()I".to_string()]);
        assert_eq!(mismatch.stale, vec!["Gone.m:()I".to_string()]);
        assert_eq!(
            mismatch.to_string(),
            "1 method(s) without analysis result, 1 stale result(s)"
        );
        assert!(
            ClassAdaptation::adapt(&class, &[]).is_err(),
            "no results is a mismatch"
        );
    }
}
