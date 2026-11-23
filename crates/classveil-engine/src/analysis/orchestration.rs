//! Method analysis orchestration and result model (JRX-M3-011).
//!
//! A fixed pipeline — input/verdict, CFG, dominance, loops, lifting,
//! SSA, def-use, data-flow, type propagation — with failure isolation:
//! a failed or rejected stage marks downstream stages `Skipped` while
//! upstream artifacts are preserved; cancellation is observed at every
//! stage boundary. Aggregate priority (frozen plan decision):
//! Failed > Unsupported > Partial > Unknown > Complete > Skipped.
//!
//! M2 verdict coupling (frozen plan decision 7): a method whose
//! semantic validation `Failed` is skipped entirely; `Unsupported`
//! keeps the structure-only stages (CFG/dominance/loops) but marks
//! the semantic-dependent stages (lifting/SSA/def-use/data-flow/
//! types) `Unsupported`.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Serialize;

use super::AnalysisStatus;
use super::cfg::{BasicBlockId, ControlFlowGraph};
use super::cfg_builder::build_cfg;
use super::dataflow;
use super::defuse::{DefUseInfo, build_def_use};
use super::diagnostics::{AnalysisStage, codes};
use super::dominance::{DominanceInfo, compute_dominance, compute_post_dominance};
use super::error::AnalysisError;
use super::ir::{IrOperation, MethodIR, ValueId};
use super::lift_method;
use super::limits::{AnalysisLimits, CancellationToken};
use super::loop_::{LoopForest, analyze_loops};
use super::ssa::{SsaFunction, to_ssa};
use super::type_analysis::{TypePropagationResult, TypePropagator};
use crate::classfile::diagnostics::{ClassDiagnostic, DiagnosticSeverity};
use crate::classfile::structure::method_flags;
use crate::classfile::structure::{ClassFile, MethodInfo};
use crate::semantic::input::{adapt_method, method_label};
use crate::semantic::types::hierarchy::{BuiltinHierarchy, ClassHierarchy};
use crate::semantic::validation::{
    SemanticOptions, SemanticValidationReport, SemanticValidator, ValidationStatus,
};

/// Per-stage outcome inside one method analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StageOutcome {
    /// Which stage produced this outcome.
    pub stage: AnalysisStage,
    /// Stage status.
    pub status: AnalysisStatus,
}

/// Reaching-definitions summary carried in the result model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DataFlowFacts {
    /// Reaching definition ids per block exit (sorted dense ids).
    pub per_block: Vec<(u32, Vec<u32>)>,
    /// Worklist pops consumed.
    pub iterations: u32,
}

/// Complete result of analyzing one method (JRX-M3-011 §9).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MethodAnalysisResult {
    /// `Class.name:descriptor` label.
    pub method: String,
    /// Aggregate over all executed stages.
    pub status: AnalysisStatus,
    /// Per-stage outcomes in pipeline order.
    pub stages: Vec<StageOutcome>,
    /// The control flow graph, when built.
    #[serde(skip)]
    pub cfg: Option<ControlFlowGraph>,
    /// Dominance facts, when computed.
    pub dominance: Option<DominanceInfo>,
    /// Post-dominance pass status for the dominance stage.
    pub post_status: AnalysisStatus,
    /// Loop forest, when computed.
    #[serde(skip)]
    pub loops: Option<LoopForest>,
    /// Stackless IR, when lifted.
    #[serde(skip)]
    pub ir: Option<MethodIR>,
    /// SSA form, when built.
    #[serde(skip)]
    pub ssa: Option<SsaFunction>,
    /// Def-use index, when built.
    pub def_use: Option<DefUseInfo>,
    /// Reaching-definitions summary, when solved.
    pub dataflow: Option<DataFlowFacts>,
    /// Type propagation conclusions, when propagated.
    pub types: Option<TypePropagationResult>,
    /// Aggregate diagnostics from all stages.
    pub diagnostics: Vec<ClassDiagnostic>,
}

/// Class-level aggregate report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClassAnalysisReport {
    /// Class internal name.
    pub class: String,
    /// Aggregate over all method results.
    pub status: AnalysisStatus,
    /// Per-method results in declaration order.
    pub methods: Vec<MethodAnalysisResult>,
    /// Flattened diagnostics.
    pub diagnostics: Vec<ClassDiagnostic>,
}

/// Options controlling one method analysis (JRX-M3-011).
#[derive(Clone)]
pub struct AnalysisOptions<'a> {
    /// Resource budgets observed by every stage.
    pub limits: AnalysisLimits,
    /// Hierarchy used by type propagation; `None` uses the built-in
    /// core hierarchy.
    pub hierarchy: Option<Arc<dyn ClassHierarchy>>,
    /// Cooperative cancellation observed at stage boundaries.
    pub cancel: CancellationToken,
    /// Semantic options forwarded to the M2 verdict lookup.
    pub semantic: Option<SemanticOptions<'a>>,
}

impl Default for AnalysisOptions<'_> {
    fn default() -> Self {
        Self {
            limits: AnalysisLimits::default(),
            hierarchy: None,
            cancel: CancellationToken::new(),
            semantic: None,
        }
    }
}

/// The pipeline stages in execution order.
const STAGES: [AnalysisStage; 9] = [
    AnalysisStage::Input,
    AnalysisStage::Cfg,
    AnalysisStage::Dominance,
    AnalysisStage::Loop,
    AnalysisStage::Lifting,
    AnalysisStage::Ssa,
    AnalysisStage::DefUse,
    AnalysisStage::Dataflow,
    AnalysisStage::TypeAnalysis,
];

/// M2 verdict mapped into the M3 status space.
fn map_verdict(verdict: ValidationStatus) -> AnalysisStatus {
    match verdict {
        ValidationStatus::Passed => AnalysisStatus::Complete,
        ValidationStatus::Failed => AnalysisStatus::Failed,
        ValidationStatus::Incomplete => AnalysisStatus::Partial,
        ValidationStatus::Unsupported => AnalysisStatus::Unsupported,
        ValidationStatus::Skipped => AnalysisStatus::Skipped,
    }
}

/// Downstream status when the verdict blocks semantic stages only.
fn downstream_status(semantic_unsupported: bool) -> AnalysisStatus {
    if semantic_unsupported {
        AnalysisStatus::Unsupported
    } else {
        AnalysisStatus::Skipped
    }
}

/// Downstream status after a hard stage failure.
fn downstream_failure(status: AnalysisStatus) -> AnalysisStatus {
    match status {
        AnalysisStatus::Failed => AnalysisStatus::Skipped,
        other => other,
    }
}

/// The single public analysis entry point (JRX-M3-001 §12 facade).
pub struct MethodAnalyzer;

impl MethodAnalyzer {
    /// Analyze one method through the fixed pipeline.
    pub fn analyze_method(
        class_file: &ClassFile,
        method: &MethodInfo,
        options: &AnalysisOptions<'_>,
    ) -> MethodAnalysisResult {
        let label = method_label(class_file, method);
        let mut runner = Runner {
            label,
            options,
            stages: Vec::new(),
            diagnostics: Vec::new(),
            cfg: None,
            dominance: None,
            post_status: AnalysisStatus::Skipped,
            loops: None,
            ir: None,
            ssa: None,
            def_use: None,
            dataflow: None,
            types: None,
        };
        runner.run(class_file, method);
        runner.finish()
    }

    /// Analyze every concrete method of a class.
    pub fn analyze_class(
        class_file: &ClassFile,
        options: &AnalysisOptions<'_>,
    ) -> ClassAnalysisReport {
        let methods: Vec<MethodAnalysisResult> = class_file
            .methods
            .iter()
            .filter(|m| m.access_flags & method_flags::ABSTRACT == 0)
            .filter(|m| m.access_flags & method_flags::NATIVE == 0)
            .map(|m| Self::analyze_method(class_file, m, options))
            .collect();
        let status =
            AnalysisStatus::aggregate(methods.iter().map(|m| m.status).collect::<Vec<_>>());
        let diagnostics = methods.iter().flat_map(|m| m.diagnostics.clone()).collect();
        ClassAnalysisReport {
            class: class_file.class_name().unwrap_or("<unknown>").to_string(),
            status,
            methods,
            diagnostics,
        }
    }
}

struct Runner<'o> {
    label: String,
    options: &'o AnalysisOptions<'o>,
    stages: Vec<StageOutcome>,
    diagnostics: Vec<ClassDiagnostic>,
    cfg: Option<ControlFlowGraph>,
    dominance: Option<DominanceInfo>,
    post_status: AnalysisStatus,
    loops: Option<LoopForest>,
    ir: Option<MethodIR>,
    ssa: Option<SsaFunction>,
    def_use: Option<DefUseInfo>,
    dataflow: Option<DataFlowFacts>,
    types: Option<TypePropagationResult>,
}

impl<'o> Runner<'o> {
    fn record(&mut self, stage: AnalysisStage, status: AnalysisStatus) {
        self.stages.push(StageOutcome { stage, status });
    }

    fn skip_from(&mut self, from: usize, status: AnalysisStatus) {
        for stage in &STAGES[from..] {
            self.record(*stage, status);
        }
    }

    fn failure_note(&mut self, stage: AnalysisStage, error: &AnalysisError) {
        self.diagnostics.push(ClassDiagnostic::new(
            DiagnosticSeverity::Error,
            error.code(),
            format!("{}: {}", stage.name(), error),
        ));
    }

    fn cancelled_from(&mut self, from: usize) {
        self.skip_from(from, AnalysisStatus::Partial);
        self.diagnostics.push(ClassDiagnostic::new(
            DiagnosticSeverity::Warning,
            codes::ANL_CAN_001,
            "analysis cancelled at stage boundary; partial results preserved",
        ));
    }

    fn run(&mut self, class_file: &ClassFile, method: &MethodInfo) {
        let limits = &self.options.limits;

        // -- Stage 0: input adaptation + M2 verdict --
        let input = match adapt_method(class_file, method) {
            Ok(input) => input,
            Err(rejection) => {
                self.record(AnalysisStage::Input, AnalysisStatus::Skipped);
                self.diagnostics.push(ClassDiagnostic::new(
                    DiagnosticSeverity::Info,
                    codes::ANL_ORCH_001,
                    format!("input not ready for analysis: {}", rejection.reason()),
                ));
                self.skip_from(1, AnalysisStatus::Skipped);
                return;
            }
        };
        let verdict: SemanticValidationReport = SemanticValidator::validate_method(
            class_file,
            method,
            &self.options.semantic.clone().unwrap_or_default(),
        );
        let verdict_status = map_verdict(verdict.status);
        self.record(AnalysisStage::Input, verdict_status);
        self.diagnostics.extend(verdict.diagnostics.clone());
        if verdict_status == AnalysisStatus::Failed {
            // analysis never fabricates over an invalid method
            self.skip_from(1, AnalysisStatus::Skipped);
            return;
        }
        let semantic_unsupported = verdict_status == AnalysisStatus::Unsupported;

        // -- Stage 1: CFG (structure only; survives unsupported) --
        if self.options.cancel.is_cancelled() {
            self.cancelled_from(1);
            return;
        }
        let built = build_cfg(&input, limits);
        self.diagnostics.extend(built.diagnostics.clone());
        match built.status {
            AnalysisStatus::Complete | AnalysisStatus::Partial => {
                self.record(AnalysisStage::Cfg, built.status);
                self.cfg = built.result.clone();
            }
            other => {
                self.record(AnalysisStage::Cfg, other);
                self.skip_from(2, downstream_status(semantic_unsupported));
                return;
            }
        }
        let Some(cfg) = self.cfg.clone() else {
            self.skip_from(2, downstream_status(semantic_unsupported));
            return;
        };

        // -- Stage 2: dominance (structure only) --
        let dom = match compute_dominance(&cfg) {
            Ok(info) => {
                self.record(AnalysisStage::Dominance, AnalysisStatus::Complete);
                info
            }
            Err(error) => {
                self.failure_note(AnalysisStage::Dominance, &error);
                self.record(AnalysisStage::Dominance, AnalysisStatus::Failed);
                self.skip_from(3, downstream_status(semantic_unsupported));
                return;
            }
        };
        let post = compute_post_dominance(&cfg);
        self.post_status = post.status;
        self.diagnostics.extend(post.diagnostics.clone());
        if self.post_status == AnalysisStatus::Unknown
            && let Some(last) = self.stages.last_mut()
        {
            last.status = AnalysisStatus::Partial;
        }
        self.dominance = Some(dom);

        // -- Stage 3: loops (structure only) --
        if self.options.cancel.is_cancelled() {
            self.cancelled_from(3);
            self.skip_from(4, downstream_status(semantic_unsupported));
            return;
        }
        let loops_outcome = analyze_loops(&cfg, &self.dominance.as_ref().unwrap().dominators);
        self.record(AnalysisStage::Loop, loops_outcome.status);
        self.diagnostics.extend(loops_outcome.diagnostics.clone());
        self.loops = loops_outcome.result.clone();
        if loops_outcome.status == AnalysisStatus::Failed {
            self.skip_from(4, downstream_status(semantic_unsupported));
            return;
        }

        // -- Stage 4: lifting (semantic dependent) --
        if semantic_unsupported {
            self.skip_from(4, AnalysisStatus::Unsupported);
            return;
        }
        let lifted = lift_method(&input, &cfg, limits);
        self.record(AnalysisStage::Lifting, lifted.status);
        self.diagnostics.extend(lifted.diagnostics.clone());
        let Some(ir) = lifted.result.clone() else {
            self.skip_from(5, downstream_failure(lifted.status));
            return;
        };
        self.ir = Some(ir.clone());

        // -- Stage 5: SSA --
        let ssa_outcome = to_ssa(&ir, &self.dominance.as_ref().unwrap().dominators);
        self.record(AnalysisStage::Ssa, ssa_outcome.status);
        self.diagnostics.extend(ssa_outcome.diagnostics.clone());
        let Some(ssa) = ssa_outcome.result.clone() else {
            self.skip_from(6, downstream_failure(ssa_outcome.status));
            return;
        };
        self.ssa = Some(ssa.clone());

        // -- Stage 6: def-use --
        match build_def_use(&ssa) {
            Ok(info) => {
                self.def_use = Some(info);
                self.record(AnalysisStage::DefUse, AnalysisStatus::Complete);
            }
            Err(error) => {
                self.failure_note(AnalysisStage::DefUse, &error);
                self.record(AnalysisStage::DefUse, AnalysisStatus::Failed);
                self.skip_from(7, AnalysisStatus::Skipped);
                return;
            }
        }

        // -- Stage 7: data-flow (reaching definitions) --
        if self.options.cancel.is_cancelled() {
            self.cancelled_from(7);
            self.skip_from(8, AnalysisStatus::Skipped);
            return;
        }
        let (df_status, df_facts) = self.run_reaching(&cfg, &ssa);
        self.record(AnalysisStage::Dataflow, df_status);
        self.dataflow = df_facts;

        // -- Stage 8: type propagation --
        let empty = BuiltinHierarchy::new();
        let hierarchy_ref: &dyn ClassHierarchy = match &self.options.hierarchy {
            Some(h) => &**h,
            None => &empty,
        };
        let propagated =
            TypePropagator::propagate(&cfg, &ssa, hierarchy_ref, limits, &self.options.cancel);
        self.record(AnalysisStage::TypeAnalysis, propagated.status);
        self.diagnostics.extend(propagated.diagnostics.clone());
        self.types = propagated.result.clone();
    }

    /// Reaching definitions over SSA facts (M3-009 default instance).
    fn run_reaching(
        &mut self,
        cfg: &ControlFlowGraph,
        ssa: &SsaFunction,
    ) -> (AnalysisStatus, Option<DataFlowFacts>) {
        let mut slot_of: BTreeMap<u32, u16> = BTreeMap::new();
        let mut ops: BTreeMap<BasicBlockId, Vec<(ValueId, IrOperation)>> = BTreeMap::new();
        for value in &ssa.values {
            match &value.operation {
                IrOperation::LocalStore { index, .. } | IrOperation::Increment { index, .. } => {
                    slot_of.insert(value.id.0, *index);
                }
                _ => {}
            }
        }
        for block in &ssa.blocks {
            let pairs = block
                .phis
                .iter()
                .chain(block.operations.iter())
                .filter_map(|id| ssa.value(*id).map(|v| (*id, v.operation.clone())))
                .collect();
            ops.insert(block.id, pairs);
        }
        let instance = ReachingInstance { slot_of, ops };
        let solved = dataflow::solve(cfg, &instance, &self.options.limits, &self.options.cancel);
        self.diagnostics.extend(solved.diagnostics.clone());
        let facts = solved.result.as_ref().map(|r| {
            let per_block = r
                .exits
                .iter()
                .map(|(b, state)| {
                    let mut ids: Vec<u32> = state.0.keys().copied().collect();
                    ids.sort_unstable();
                    (b.0, ids)
                })
                .collect();
            DataFlowFacts {
                per_block,
                iterations: r.iterations,
            }
        });
        (solved.status, facts)
    }

    fn finish(self) -> MethodAnalysisResult {
        let stage_status: Vec<AnalysisStatus> = self.stages.iter().map(|s| s.status).collect();
        let status = if stage_status.is_empty() {
            AnalysisStatus::Skipped
        } else {
            AnalysisStatus::aggregate(stage_status)
        };
        MethodAnalysisResult {
            method: self.label,
            status,
            stages: self.stages,
            cfg: self.cfg,
            dominance: self.dominance,
            post_status: self.post_status,
            loops: self.loops,
            ir: self.ir,
            ssa: self.ssa,
            def_use: self.def_use,
            dataflow: self.dataflow,
            types: self.types,
            diagnostics: self.diagnostics,
        }
    }
}

/// Reaching-definitions instance wiring the generic solver (M3-011).
struct ReachingInstance {
    slot_of: BTreeMap<u32, u16>,
    ops: BTreeMap<BasicBlockId, Vec<(ValueId, IrOperation)>>,
}

/// Solver state: definition ids visible at a block boundary.
#[derive(Clone, PartialEq, Eq, Debug)]
struct DefinitionSet(BTreeMap<u32, ()>);

impl dataflow::Lattice for DefinitionSet {
    fn bottom() -> Self {
        DefinitionSet(BTreeMap::new())
    }
    fn top() -> Self {
        DefinitionSet(BTreeMap::new())
    }
    fn meet(&self, other: &Self) -> Self {
        // may-analysis union
        let mut union = self.0.clone();
        union.extend(other.0.keys().copied().map(|k| (k, ())));
        DefinitionSet(union)
    }
}

impl dataflow::BlockTransfer for ReachingInstance {
    type State = DefinitionSet;
    fn direction() -> dataflow::Direction {
        dataflow::Direction::Forward
    }
    fn follow_exceptional_edges() -> bool {
        true
    }
    fn transfer(
        &self,
        _cfg: &ControlFlowGraph,
        block: BasicBlockId,
        input: &Self::State,
    ) -> Self::State {
        let mut out = input.clone();
        if let Some(pairs) = self.ops.get(&block) {
            let mut gen_slots: BTreeMap<u16, ValueId> = BTreeMap::new();
            for (id, operation) in pairs {
                let slot = match operation {
                    IrOperation::LocalStore { index, .. } => Some(*index),
                    IrOperation::Increment { index, .. } => Some(*index),
                    _ => None,
                };
                if let Some(slot) = slot {
                    gen_slots.insert(slot, *id);
                }
            }
            for (slot, newest) in &gen_slots {
                let _ = slot;
                let doomed: Vec<u32> = out
                    .0
                    .keys()
                    .copied()
                    .filter(|id| {
                        self.slot_of.get(id).is_some_and(|s| *s == *slot) && *id != newest.0
                    })
                    .collect();
                for doomed_id in doomed {
                    out.0.remove(&doomed_id);
                }
                out.0.insert(newest.0, ());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, code_payload};

    fn fixture(code: &[u8], descriptor: &str) -> ClassFile {
        let mut builder = ClassBuilder::minimal();
        builder.method(
            0x0009,
            "m",
            descriptor,
            vec![("Code".to_string(), code_payload(2, 4, code, &[], &[]))],
        );
        ClassParser::parse(&builder.build(), &ParseOptions::default())
            .expect("fixture must parse")
            .class_file
    }

    #[test]
    fn valid_linear_method_completes_all_stages() {
        // iconst_1; istore_0; iload_0; ireturn
        let class = fixture(&[0x04, 0x3B, 0x1A, 0xAC], "()I");
        let options = AnalysisOptions::default();
        let result = MethodAnalyzer::analyze_method(&class, &class.methods[0], &options);
        assert_eq!(
            result.status,
            AnalysisStatus::Complete,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(result.stages.len(), STAGES.len());
        assert!(result.cfg.is_some());
        assert!(result.dominance.is_some());
        assert!(result.loops.is_some());
        assert!(result.ir.is_some());
        assert!(result.ssa.is_some());
        assert!(result.def_use.is_some());
        assert!(result.dataflow.is_some());
        assert!(result.types.is_some());
        assert_eq!(result.method, "Test.m:()I");
    }

    #[test]
    fn invalid_method_skips_all_downstream_stages() {
        // goto target outside the code: M2 structural verdict Failed
        let class = fixture(&[0xA7, 0x7F, 0xFF, 0xB1], "()V");
        let options = AnalysisOptions::default();
        let result = MethodAnalyzer::analyze_method(&class, &class.methods[0], &options);
        assert_eq!(result.status, AnalysisStatus::Failed);
        // every stage after the verdict is skipped
        for stage in &result.stages[2..] {
            assert_eq!(stage.status, AnalysisStatus::Skipped, "{:?}", stage);
        }
        assert!(result.cfg.is_none());
    }

    #[test]
    fn subroutine_method_is_unsupported_down_semantic_stages() {
        // jsr + ret under major 50 (no forced StackMapTable): M2 verdict
        // is Unsupported while the structure stages survive
        let mut builder = ClassBuilder::minimal();
        builder.major = 50;
        builder.method(
            0x0009,
            "m",
            "()V",
            vec![(
                "Code".to_string(),
                code_payload(2, 4, &[0xA8, 0x00, 0x03, 0x00, 0xA9, 0x00, 0xB1], &[], &[]),
            )],
        );
        let class = ClassParser::parse(&builder.build(), &ParseOptions::default())
            .map(|parsed| parsed.class_file)
            .map_err(|_| ())
            .unwrap();
        let options = AnalysisOptions::default();
        let result = MethodAnalyzer::analyze_method(&class, &class.methods[0], &options);
        assert_eq!(
            result.status,
            AnalysisStatus::Unsupported,
            "{:?}",
            result.diagnostics
        );
        // input verdict + structure-only stages ran; semantic stages did not
        let by_stage: Vec<(AnalysisStage, AnalysisStatus)> =
            result.stages.iter().map(|s| (s.stage, s.status)).collect();
        let lookup = |stage: AnalysisStage| by_stage.iter().find(|(s, _)| *s == stage).unwrap().1;
        assert_eq!(lookup(AnalysisStage::Cfg), AnalysisStatus::Unsupported);
        assert_eq!(lookup(AnalysisStage::Lifting), AnalysisStatus::Unsupported);
        assert_eq!(
            lookup(AnalysisStage::TypeAnalysis),
            AnalysisStatus::Unsupported
        );
    }

    #[test]
    fn cancellation_mid_pipeline_yields_partial() {
        let class = fixture(&[0x04, 0x3B, 0x1A, 0xAC], "()I");
        let options = AnalysisOptions::default();
        options.cancel.cancel();
        let result = MethodAnalyzer::analyze_method(&class, &class.methods[0], &options);
        assert_eq!(result.status, AnalysisStatus::Partial);
        assert!(
            diagnostics_contain(&result, codes::ANL_CAN_001),
            "cancelled run must record the cancel diagnostic"
        );
    }

    #[test]
    fn type_propagation_stage_reaches_conclusions() {
        // iconst_5 propagates as an exact Integer conclusion
        let class = fixture(&[0x08, 0xAC], "()I");
        let options = AnalysisOptions::default();
        let result = MethodAnalyzer::analyze_method(&class, &class.methods[0], &options);
        assert_eq!(
            result.status,
            AnalysisStatus::Complete,
            "{:?}",
            result.diagnostics
        );
        let types = result.types.expect("type results");
        assert!(
            types.confidence_profile.get("exact").copied().unwrap_or(0) >= 1,
            "the constant must yield an exact conclusion"
        );
    }

    #[test]
    fn analysis_is_deterministic_and_class_aggregates() {
        let class = fixture(&[0x04, 0x3B, 0x1A, 0xAC], "()I");
        let options = AnalysisOptions::default();
        let first = MethodAnalyzer::analyze_class(&class, &options);
        let second = MethodAnalyzer::analyze_class(&class, &options);
        assert_eq!(first, second);
        assert_eq!(first.class, "Test");
        assert_eq!(first.methods.len(), 1);
        assert_eq!(first.status, AnalysisStatus::Complete);
    }

    fn diagnostics_contain(result: &MethodAnalysisResult, code: &str) -> bool {
        result.diagnostics.iter().any(|d| d.code == code)
    }
}
