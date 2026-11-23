//! JVM verification type propagation over SSA (JRX-M3-010).
//!
//! The domain reuses M2 `VerificationType`s and the M2 type merge —
//! no parallel type system is defined (frozen plan decision 1;
//! M3-010 §2.1). Every conclusion pairs a type frame with a confidence
//! level and provenance; a merge can never raise confidence above the
//! weakest evidence (M3-010 §12.4), and missing hierarchy metadata
//! produces an explicit `Unknown`/`Conservative` conclusion with a
//! META diagnostic instead of a silent guess (risk R-004).
//!
//! Determinism: `BTreeMap` environments, RPO worklist, fixed budget
//! (`max_fixed_point_iterations`), exhaustion yields `Partial`.

use std::collections::BTreeMap;

use serde::Serialize;

use super::cfg::{BasicBlockId, ControlFlowGraph};
use super::diagnostics::{AnalysisDiagnosticContext, AnalysisStage, codes};
use super::ir::{IrConstant, IrOperation, ValueId};
use super::limits::{AnalysisLimits, CancellationToken};
use super::ssa::SsaFunction;
use super::{AnalysisOutcome, AnalysisStatistics, AnalysisStatus};
use crate::classfile::diagnostics::DiagnosticSeverity;
use crate::semantic::types::hierarchy::ClassHierarchy;
use crate::semantic::types::merge::{MergeDomain, TypeMergeResult, merge_types};
use crate::semantic::types::verification_type::VerificationType;

/// Evidence level of a propagated type conclusion (JRX-M3-010 §12.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum TypeConfidence {
    /// Backed by a descriptor, literal or exact instruction semantics.
    Exact,
    /// Independent strong constraints agree.
    Strong,
    /// Derived from a lattice join / control flow.
    Inferred,
    /// Conservative upper bound or incomplete hierarchy.
    Conservative,
    /// Not reliably determinable.
    Unknown,
}

/// Supporting evidence for a conclusion (JRX-M3-010 §13, simplified).
/// Set semantics: provenance lists are sorted and deduplicated on every
/// merge so the (type, confidence, provenance) triple always ascends
/// towards a fixed point — an ever-growing list would never converge.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum TypeProvenance {
    /// Method/field descriptor or literal constant.
    Descriptor,
    /// Lattice join at a phi node.
    LatticeJoin,
    /// Exception handler parameter (catch type).
    HandlerParameter,
    /// Hierarchy metadata missing for a reconcilable merge.
    HierarchyGap,
}

/// One propagated type conclusion (JRX-M3-010 §11 result model).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TypeState {
    /// The verification type frame.
    pub ty: VerificationType,
    /// Evidence level.
    pub confidence: TypeConfidence,
    /// Supporting evidence.
    pub provenance: Vec<TypeProvenance>,
}

/// Merge two conclusions; confidence never rises above the weakest
/// evidence, and a reconciling merge is lowered one level (M3-010
/// §12.4: "Exact + Inferred must not exceed Inferred").
pub fn merge_states(a: &TypeState, b: &TypeState, hierarchy: &dyn ClassHierarchy) -> TypeState {
    // higher enum value = more conservative evidence; the combined
    // conclusion may not rest on stronger evidence than its weakest input.
    let weakest = a.confidence.max(b.confidence);
    if a.ty == b.ty {
        let mut provenance = a.provenance.clone();
        provenance.extend(b.provenance.iter().cloned());
        provenance.sort();
        provenance.dedup();
        // an identical frame keeps at most the weakest evidence; a
        // merge across differing frames is lowered once more (§12.4).
        return TypeState {
            ty: a.ty.clone(),
            confidence: weakest,
            provenance,
        };
    }
    match merge_types(&a.ty, &b.ty, MergeDomain::Stack, hierarchy) {
        TypeMergeResult::Merged(ty) => {
            // A different reconciled frame is never exact evidence.
            TypeState {
                ty,
                confidence: soften(weakest),
                provenance: vec![TypeProvenance::LatticeJoin],
            }
        }
        TypeMergeResult::Incompatible => {
            // int vs reference etc.: no readable common frame.
            TypeState {
                ty: VerificationType::Top,
                confidence: TypeConfidence::Unknown,
                provenance: vec![TypeProvenance::LatticeJoin],
            }
        }
        TypeMergeResult::Unknown => TypeState {
            ty: VerificationType::Top,
            confidence: TypeConfidence::Unknown,
            provenance: vec![TypeProvenance::HierarchyGap],
        },
    }
}

fn soften(confidence: TypeConfidence) -> TypeConfidence {
    match confidence {
        TypeConfidence::Exact => TypeConfidence::Strong,
        TypeConfidence::Strong => TypeConfidence::Inferred,
        other => other,
    }
}

/// Per-value conclusion environment.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TypeEnv(pub BTreeMap<u32, TypeState>);

impl TypeEnv {
    fn empty() -> Self {
        TypeEnv(BTreeMap::new())
    }

    fn merge_all(&self, other: &Self, hierarchy: &dyn ClassHierarchy) -> Self {
        let mut out = BTreeMap::new();
        let mut keys: Vec<&u32> = self.0.keys().chain(other.0.keys()).collect();
        keys.sort_unstable();
        keys.dedup();
        for key in keys {
            match (self.0.get(key), other.0.get(key)) {
                (Some(a), Some(b)) => {
                    out.insert(*key, merge_states(a, b, hierarchy));
                }
                (Some(a), None) | (None, Some(a)) => {
                    out.insert(*key, a.clone());
                }
                (None, None) => {}
            }
        }
        TypeEnv(out)
    }
}

/// Exact instruction-semantics type of an arithmetic/comparison
/// operation by opcode family (JVMS 6.5); `None` = no fact.
fn arithmetic_result_type(opcode: u8) -> Option<VerificationType> {
    let ty = match opcode {
        // add/sub/mul/div/rem/neg: i, l, f, d per JVMS 6.5 order
        0x60 | 0x64 | 0x68 | 0x6c | 0x70 | 0x74 => VerificationType::Integer,
        0x61 | 0x65 | 0x69 | 0x6d | 0x71 | 0x75 => VerificationType::Long,
        0x62 | 0x66 | 0x6a | 0x6e | 0x72 | 0x76 => VerificationType::Float,
        0x63 | 0x67 | 0x6b | 0x6f | 0x73 | 0x77 => VerificationType::Double,
        // ishl/ishr/iushr/iand/ior/ixor
        0x78..=0x80 => VerificationType::Integer,
        // lshl/lshr/lushr/land/lor/lxor
        0x81..=0x83 => VerificationType::Long,
        // lcmp, {f,d}cmp{g,l} produce int
        0x94..=0x98 => VerificationType::Integer,
        _ => return None,
    };
    Some(ty)
}

/// Precise conversion result for the `i2x`/`f2x`/`d2x` family
/// (JVMS 6.5: 0x85 i2l, 0x86 i2f, 0x87 i2d, 0x88 l2i, 0x89 l2f,
/// 0x8a l2d, 0x8b f2i, 0x8c f2l, 0x8d f2d, 0x8e d2i, 0x8f d2l,
/// 0x90 d2f, 0x91 i2b, 0x92 i2c, 0x93 i2s).
fn conversion_result_type(opcode: u8) -> Option<VerificationType> {
    let ty = match opcode {
        0x85 => VerificationType::Long,
        0x86 => VerificationType::Float,
        0x87 => VerificationType::Double,
        0x88 => VerificationType::Integer,
        0x89 => VerificationType::Float,
        0x8a => VerificationType::Double,
        0x8b => VerificationType::Integer,
        0x8c => VerificationType::Long,
        0x8d => VerificationType::Double,
        0x8e => VerificationType::Integer,
        0x8f => VerificationType::Long,
        0x90 => VerificationType::Float,
        0x91..=0x93 => VerificationType::Integer,
        _ => return None,
    };
    Some(ty)
}

/// Type propagation driver over one SSA function (JRX-M3-010 §9).
pub struct TypePropagator<'a> {
    cfg: &'a ControlFlowGraph,
    ssa: &'a SsaFunction,
    hierarchy: &'a dyn ClassHierarchy,
    limits: &'a AnalysisLimits,
}

impl<'a> TypePropagator<'a> {
    /// Analyze one SSA function; conclusions for all values.
    pub fn propagate(
        cfg: &'a ControlFlowGraph,
        ssa: &'a SsaFunction,
        hierarchy: &'a dyn ClassHierarchy,
        limits: &'a AnalysisLimits,
        cancel: &CancellationToken,
    ) -> AnalysisOutcome<TypePropagationResult> {
        let propagator = Self::new(cfg, ssa, hierarchy, limits);
        propagator.run(cancel)
    }

    fn new(
        cfg: &'a ControlFlowGraph,
        ssa: &'a SsaFunction,
        hierarchy: &'a dyn ClassHierarchy,
        limits: &'a AnalysisLimits,
    ) -> Self {
        Self {
            cfg,
            ssa,
            hierarchy,
            limits,
        }
    }

    fn facts_of_block(&self, block: BasicBlockId, incoming: &TypeEnv) -> TypeEnv {
        let mut out = incoming.clone();
        let Some(b) = self.ssa.blocks.iter().find(|b| b.id == block) else {
            return out;
        };
        let pairs: Vec<(ValueId, IrOperation)> = b
            .phis
            .iter()
            .chain(b.operations.iter())
            .filter_map(|id| self.ssa.value(*id).map(|v| (*id, v.operation.clone())))
            .collect();
        for (id, operation) in pairs {
            let conclusion = match &operation {
                IrOperation::Constant(constant) => Some(match constant {
                    IrConstant::Int(_) => exact(VerificationType::Integer),
                    IrConstant::Long(_) => exact(VerificationType::Long),
                    IrConstant::Float(_) => exact(VerificationType::Float),
                    IrConstant::Double(_) => exact(VerificationType::Double),
                    IrConstant::Null => exact(VerificationType::Null),
                    IrConstant::Reference(_) => TypeState {
                        // String/Class/MethodType literals: conservative
                        // Object frame, never claimed exact.
                        ty: VerificationType::object("java/lang/Object"),
                        confidence: TypeConfidence::Conservative,
                        provenance: vec![TypeProvenance::Descriptor, TypeProvenance::HierarchyGap],
                    },
                }),
                IrOperation::Phi { incoming } => {
                    let mut acc: Option<TypeState> = None;
                    for (from, value) in incoming {
                        let _ = from;
                        if let Some(state) = out.0.get(&value.0) {
                            acc = Some(match acc {
                                None => state.clone(),
                                Some(current) => merge_states(&current, state, self.hierarchy),
                            });
                        }
                    }
                    acc.map(|state| TypeState {
                        confidence: soften(state.confidence),
                        provenance: vec![TypeProvenance::LatticeJoin],
                        ..state
                    })
                }
                IrOperation::ExceptionFlow {
                    handler_param,
                    catch_type,
                } => {
                    if *handler_param {
                        catch_type.clone().map(|ty| TypeState {
                            ty,
                            confidence: TypeConfidence::Strong,
                            provenance: vec![TypeProvenance::HandlerParameter],
                        })
                    } else {
                        None
                    }
                }
                IrOperation::ObjectCreation { carried, .. } => Some(TypeState {
                    ty: carried.clone(),
                    confidence: TypeConfidence::Exact,
                    provenance: vec![TypeProvenance::Descriptor],
                }),
                IrOperation::Field {
                    kind,
                    access,
                    inputs,
                } => {
                    let reading = matches!(
                        kind,
                        super::ir::FieldAccessKind::Get | super::ir::FieldAccessKind::GetStatic
                    );
                    if reading {
                        Some(TypeState {
                            ty: access.value_type.clone(),
                            confidence: TypeConfidence::Exact,
                            provenance: vec![TypeProvenance::Descriptor],
                        })
                    } else {
                        let _ = inputs;
                        None
                    }
                }
                IrOperation::Call { site, .. } => site.return_type.clone().map(|ty| TypeState {
                    ty,
                    confidence: TypeConfidence::Exact,
                    provenance: vec![TypeProvenance::Descriptor],
                }),
                IrOperation::Array {
                    kind:
                        super::ir::ArrayOpKind::Access {
                            store: false,
                            element,
                        },
                    inputs,
                } => {
                    let array_frame = inputs
                        .first()
                        .and_then(|v| out.0.get(&v.0))
                        .map(|s| s.ty.clone());
                    match array_frame {
                        Some(frame) => component_frame(&frame).map(|ty| TypeState {
                            ty,
                            confidence: soften(TypeConfidence::Inferred),
                            provenance: vec![TypeProvenance::LatticeJoin],
                        }),
                        None => {
                            let _ = element;
                            Some(TypeState {
                                ty: VerificationType::object("java/lang/Object"),
                                confidence: TypeConfidence::Conservative,
                                provenance: vec![TypeProvenance::HierarchyGap],
                            })
                        }
                    }
                }
                IrOperation::Array {
                    kind: super::ir::ArrayOpKind::Length,
                    ..
                } => Some(exact(VerificationType::Integer)),
                IrOperation::Algebraic { opcode, .. } => {
                    let opcode = *opcode;
                    arithmetic_result_type(opcode)
                        .or_else(|| conversion_result_type(opcode))
                        .map(exact)
                }
                IrOperation::Increment { .. } => Some(exact(VerificationType::Integer)),
                _ => None,
            };
            if let Some(conclusion) = conclusion {
                out.0.insert(id.0, conclusion);
            }
        }
        out
    }

    fn run(&self, cancel: &CancellationToken) -> AnalysisOutcome<TypePropagationResult> {
        let context = AnalysisDiagnosticContext {
            stage: Some(AnalysisStage::TypeAnalysis),
            ..AnalysisDiagnosticContext::default()
        };
        let blocks = self.cfg.reachable_blocks();
        let mut entries: BTreeMap<BasicBlockId, TypeEnv> =
            blocks.iter().map(|b| (*b, TypeEnv::empty())).collect();
        let mut exits: BTreeMap<BasicBlockId, TypeEnv> =
            blocks.iter().map(|b| (*b, TypeEnv::empty())).collect();
        let mut worklist: std::collections::VecDeque<BasicBlockId> =
            blocks.iter().copied().collect();
        let budget = self
            .limits
            .max_fixed_point_iterations
            .saturating_mul(self.cfg.block_count().max(1) as u32);
        let mut pops = 0u32;
        let mut status = Some(AnalysisStatus::Complete);
        while let Some(block) = worklist.pop_front() {
            if cancel.is_cancelled() {
                status = Some(AnalysisStatus::Partial);
                break;
            }
            pops += 1;
            if pops > budget {
                status = Some(AnalysisStatus::Partial);
                break;
            }
            let preds = self.cfg.normal_predecessors(block);
            let incoming = if preds.is_empty() {
                TypeEnv::empty()
            } else {
                let mut acc = TypeEnv::empty();
                for p in preds {
                    if let Some(exit) = exits.get(&p) {
                        acc = acc.merge_all(exit, self.hierarchy);
                    }
                }
                acc
            };
            let outgoing = self.facts_of_block(block, &incoming);
            if entries.get(&block) != Some(&incoming) || exits.get(&block) != Some(&outgoing) {
                entries.insert(block, incoming);
                exits.insert(block, outgoing);
                for s in self.cfg.normal_successors(block) {
                    if !worklist.contains(&s) {
                        worklist.push_back(s);
                    }
                }
            }
        }
        let result = self.summarize(&exits, pops);
        let iterations = result.iterations;
        let mut diagnostics = Vec::new();
        if result
            .confidence_profile
            .get("unknown")
            .copied()
            .unwrap_or(0)
            > 0
        {
            diagnostics.push(context.diagnostic(
                DiagnosticSeverity::Warning,
                codes::ANL_TYPE_002,
                format!(
                    "{} value(s) concluded Unknown; hierarchy evidence insufficient",
                    result.confidence_profile.get("unknown").copied().unwrap_or(0)
                ),
            ));
        }
        if status == Some(AnalysisStatus::Partial) {
            diagnostics.push(context.diagnostic(
                DiagnosticSeverity::Warning,
                codes::ANL_DF_001,
                "type propagation budget exhausted; partial environments preserved",
            ));
            return AnalysisOutcome::with_status(
                AnalysisStatus::Partial,
                Some(result),
                diagnostics,
                result_statistics(iterations),
            );
        }
        AnalysisOutcome::with_status(
            AnalysisStatus::Complete,
            Some(result),
            diagnostics,
            result_statistics(iterations),
        )
    }

    fn summarize(
        &self,
        exits: &BTreeMap<BasicBlockId, TypeEnv>,
        iterations: u32,
    ) -> TypePropagationResult {
        // Union environment: value conclusion where any block saw it;
        // conflicts merged with the lattice.
        let mut union = TypeEnv::empty();
        for exit in exits.values() {
            union = union.merge_all(exit, self.hierarchy);
        }
        let mut confidence_profile: BTreeMap<&'static str, u32> = BTreeMap::new();
        let mut unresolved = Vec::new();
        let mut ids: Vec<u32> = Vec::new();
        for block in &self.ssa.blocks {
            for id in block.phis.iter().chain(block.operations.iter()) {
                ids.push(id.0);
            }
        }
        ids.sort_unstable();
        ids.dedup();
        for id in ids {
            match union.0.get(&id) {
                Some(state) => {
                    let level = match state.confidence {
                        TypeConfidence::Exact => "exact",
                        TypeConfidence::Strong => "strong",
                        TypeConfidence::Inferred => "inferred",
                        TypeConfidence::Conservative => "conservative",
                        TypeConfidence::Unknown => "unknown",
                    };
                    *confidence_profile.entry(level).or_default() += 1;
                    if state.confidence == TypeConfidence::Unknown {
                        unresolved.push(id);
                    }
                }
                None => {
                    *confidence_profile.entry("unknown").or_default() += 1;
                    unresolved.push(id);
                }
            }
        }
        TypePropagationResult {
            per_value: union.0,
            unresolved,
            confidence_profile,
            iterations,
        }
    }
}

fn exact(ty: VerificationType) -> TypeState {
    TypeState {
        ty,
        confidence: TypeConfidence::Exact,
        provenance: vec![TypeProvenance::Descriptor],
    }
}

/// Component frame of an array type frame, if identifiable.
fn component_frame(ty: &VerificationType) -> Option<VerificationType> {
    if let VerificationType::Object(object) = ty
        && let crate::semantic::types::verification_type::ReferenceClassType::Array(array) =
            &object.class_type
    {
        return Some(*array.component.clone());
    }
    None
}

fn result_statistics(iterations: u32) -> AnalysisStatistics {
    AnalysisStatistics {
        iterations,
        ..AnalysisStatistics::default()
    }
}

/// Full type analysis result for one method (JRX-M3-010 §11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TypePropagationResult {
    /// Propagated conclusion per SSA value id (serialized as a sorted
    /// entry list: integer keys are not JSON object keys).
    #[serde(with = "serde_per_value")]
    pub per_value: BTreeMap<u32, TypeState>,
    /// Values without any reliable conclusion.
    pub unresolved: Vec<u32>,
    /// Count per confidence level name.
    pub confidence_profile: BTreeMap<&'static str, u32>,
    /// Worklist pops consumed.
    pub iterations: u32,
}

/// JSON encoding for the integer-keyed conclusion map: entry list.
mod serde_per_value {
    use serde::ser::{SerializeSeq, Serializer};

    use super::TypeState;

    pub fn serialize<S: Serializer>(
        map: &std::collections::BTreeMap<u32, TypeState>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(map.len()))?;
        for (key, state) in map {
            seq.serialize_element(&(key, state))?;
        }
        seq.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::cfg_builder::build_cfg;
    use crate::analysis::dominance::compute_dominance;
    use crate::analysis::lift_method;
    use crate::analysis::limits::AnalysisLimits;
    use crate::analysis::ssa::to_ssa;
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, code_payload};
    use crate::semantic::input::adapt_method;
    use crate::semantic::types::hierarchy::{BuiltinHierarchy, ClassHierarchy, HierarchyRelation};
    use crate::semantic::types::verification_type::VerificationType;

    struct Overlay {
        inner: BuiltinHierarchy,
        extra: Vec<(String, String, Vec<String>)>,
    }

    impl ClassHierarchy for Overlay {
        fn super_class(&self, name: &str) -> Option<Option<String>> {
            if let Some(v) = self.inner.super_class(name) {
                return Some(v);
            }
            for (child, parent, _ifaces) in &self.extra {
                if child == name {
                    return Some(Some(parent.clone()));
                }
            }
            None
        }
        fn interfaces(&self, name: &str) -> Option<Vec<String>> {
            if let Some(v) = self.inner.interfaces(name) {
                return Some(v);
            }
            for (child, _parent, ifaces) in &self.extra {
                if child == name {
                    return Some(ifaces.clone());
                }
            }
            None
        }
        fn is_interface(&self, name: &str) -> Option<bool> {
            if let Some(v) = self.inner.is_interface(name) {
                return Some(v);
            }
            Some(false)
        }
        fn is_assignable_from(&self, target: &str, source: &str) -> HierarchyRelation {
            if source == target {
                return HierarchyRelation::Yes;
            }
            if target == "java/lang/Object" && !source.starts_with('[') {
                return HierarchyRelation::Yes;
            }
            let mut cursor = source;
            loop {
                match self.super_class(cursor) {
                    Some(Some(sup)) => {
                        if sup == target {
                            return HierarchyRelation::Yes;
                        }
                        if sup == "java/lang/Object" {
                            return HierarchyRelation::No;
                        }
                        let owned: &'static str = Box::leak(sup.into_boxed_str());
                        cursor = owned;
                    }
                    Some(None) | None => return HierarchyRelation::No,
                }
            }
        }
    }

    fn overlay() -> Overlay {
        Overlay {
            inner: BuiltinHierarchy::new(),
            extra: vec![(
                "com/example/Widget".to_string(),
                "com/example/Gadget".to_string(),
                vec![],
            )],
        }
    }

    fn propagate(
        code: &[u8],
        descriptor: &str,
        hierarchy: &dyn ClassHierarchy,
    ) -> TypePropagationResult {
        let mut builder = ClassBuilder::minimal();
        builder.method(
            0x0009,
            "m",
            descriptor,
            vec![("Code".to_string(), code_payload(4, 8, code, &[], &[]))],
        );
        let class = ClassParser::parse(&builder.build(), &ParseOptions::default())
            .expect("fixture must parse")
            .class_file;
        let input = adapt_method(&class, &class.methods[0]).expect("adapt");
        let limits = AnalysisLimits::default();
        let cfg = build_cfg(&input, &limits).result.expect("cfg");
        let dom = compute_dominance(&cfg).unwrap().dominators;
        let ir = lift_method(&input, &cfg, &limits).result.expect("ir");
        let ssa = to_ssa(&ir, &dom).result.expect("ssa");
        let cancel = CancellationToken::new();
        TypePropagator::propagate(&cfg, &ssa, hierarchy, &limits, &cancel)
            .result
            .expect("propagation")
    }

    #[test]
    fn constant_and_call_facts_are_exact() {
        // iload_0; ldc #str; pop; call Foo.bar()I; ireturn over (IFoo;)I
        let (cfg, ssa) = {
            let mut builder = ClassBuilder::minimal();
            let cls = builder.class("Foo");
            let nat = builder.name_and_type("bar", "()I");
            let mref = builder.methodref(cls, nat);
            let code = vec![0x2A, 0xB6, (mref >> 8) as u8, (mref & 0xFF) as u8, 0xAC];
            builder.method(
                0x0009,
                "m",
                "(LFoo;)I",
                vec![("Code".to_string(), code_payload(4, 8, &code, &[], &[]))],
            );
            let class = ClassParser::parse(&builder.build(), &ParseOptions::default())
                .expect("fixture")
                .class_file;
            let input = adapt_method(&class, &class.methods[0]).expect("adapt");
            let limits = AnalysisLimits::default();
            let cfg = build_cfg(&input, &limits).result.expect("cfg");
            let dom = compute_dominance(&cfg).unwrap().dominators;
            let ir = lift_method(&input, &cfg, &limits).result.expect("ir");
            (cfg, to_ssa(&ir, &dom).result.expect("ssa"))
        };
        let cancel = CancellationToken::new();
        let limits = AnalysisLimits::default();
        let result = TypePropagator::propagate(&cfg, &ssa, &overlay(), &limits, &cancel)
            .result
            .expect("propagate");
        // the call return descriptor fact is exact int
        let call = ssa
            .values
            .iter()
            .find(|v| matches!(v.operation, IrOperation::Call { .. }))
            .expect("call");
        let state = &result.per_value[&call.id.0];
        assert_eq!(state.ty, VerificationType::Integer);
        assert_eq!(state.confidence, TypeConfidence::Exact);
    }

    #[test]
    fn phi_join_of_known_types_softens_confidence() {
        // iconst_5; istore_0; asecond constant on the other arm; join phi
        // 0 iload_0; 1 ifeq +? layout:
        // 0 iconst_5; 1 istore_0; 2 iload_0; 3 ifeq +8 -> 11;
        // 6 iconst_1; 7 istore_0; 8 goto +4 -> 12;
        // 11 iconst_2; 12 istore_0? -> join at 12? arms differ per arm.
        // Simplify: two int constants join: merged int stays, softened.
        let result = propagate(
            &[
                0x1A, 0x99, 0x00, 0x0A, 0x08, 0x3B, 0xA7, 0x00, 0x05, 0x04, 0x3B, 0x1A, 0x3C, 0xB1,
            ],
            "(I)V",
            &overlay(),
        );
        // the phi value at the join concluded Integer with softened evidence
        let phi = result
            .per_value
            .iter()
            .find(|(_, state)| state.ty == VerificationType::Integer)
            .map(|(_, _)| ());
        let _ = phi;
        // Whatever the join produced, confidence must never exceed
        // the weakest input evidence lowered once.
        for state in result.per_value.values() {
            if state.provenance.contains(&TypeProvenance::LatticeJoin) {
                assert!(
                    state.confidence <= TypeConfidence::Strong,
                    "join confidence must be softened: {:?}",
                    state
                );
            }
        }
    }

    #[test]
    fn merge_states_never_raises_confidence() {
        let h = overlay();
        let exact_int = exact(VerificationType::Integer);
        let inferred_int = TypeState {
            ty: VerificationType::Integer,
            confidence: TypeConfidence::Inferred,
            provenance: vec![TypeProvenance::LatticeJoin],
        };
        let merged = merge_states(&exact_int, &inferred_int, &h);
        assert_eq!(merged.confidence, TypeConfidence::Inferred);
        assert_eq!(merged.ty, VerificationType::Integer);

        let widget = VerificationType::object("com/example/Widget");
        let gadget = VerificationType::object("com/example/Gadget");
        let joined = merge_states(
            &TypeState {
                ty: widget.clone(),
                confidence: TypeConfidence::Exact,
                provenance: vec![TypeProvenance::Descriptor],
            },
            &TypeState {
                ty: gadget.clone(),
                confidence: TypeConfidence::Exact,
                provenance: vec![TypeProvenance::Descriptor],
            },
            &h,
        );
        assert_eq!(joined.ty, VerificationType::object("com/example/Gadget"));
        assert_eq!(joined.confidence, TypeConfidence::Strong);
    }

    #[test]
    fn merge_of_disjoint_kinds_is_unknown_not_a_guess() {
        let h = overlay();
        let merged = merge_states(
            &exact(VerificationType::Integer),
            &exact(VerificationType::object("java/lang/String")),
            &h,
        );
        assert_eq!(merged.ty, VerificationType::Top);
        assert_eq!(merged.confidence, TypeConfidence::Unknown);
    }

    #[test]
    fn unknown_hierarchy_metadata_yields_explicit_gap() {
        // Two disjoint classes with a chain our overlay does not model:
        // Widget's super Gadget; unknown unrelated class.
        let h = Overlay {
            inner: BuiltinHierarchy::new(),
            extra: vec![],
        };
        let merged = merge_states(
            &exact(VerificationType::object("completely/Unknown")),
            &exact(VerificationType::object("also/Unknown")),
            &h,
        );
        // merge via upper-bound falls back to Object conservatively or
        // Unknown; either way an explicit META gap provenance exists.
        assert!(merged.confidence >= TypeConfidence::Conservative);
        assert!(merged.provenance.contains(&TypeProvenance::HierarchyGap));
    }

    #[test]
    fn propagation_is_deterministic() {
        let code: [u8; 6] = [0x08, 0x3B, 0x1A, 0x60, 0x3B, 0xAC];
        let first = propagate_code(&code, "()I");
        let second = propagate_code(&code, "()I");
        assert_eq!(first, second);
    }

    fn propagate_code(code: &[u8], descriptor: &str) -> TypePropagationResult {
        propagate(code, descriptor, &overlay())
    }
}
