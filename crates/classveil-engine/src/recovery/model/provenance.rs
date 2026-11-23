//! Semantic origin, provenance, node status and uncertainty
//! (JRX-M4-002 §11–§12, JRX-M4-001 §10).
//!
//! Provenance answers "where did this Java-level claim come from", and
//! confidence answers "how far can it be trusted". They are managed
//! separately on purpose: direct metadata can still be incomplete, and
//! inference must never be published as metadata.

use std::collections::BTreeMap;

use serde::Serialize;

/// Where a semantic fact was observed (JRX-M4-001 §10.2).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum SourceOrigin {
    /// A bytecode instruction offset inside the Code attribute.
    BytecodeOffset {
        /// Instruction offset.
        offset: u32,
    },
    /// An IR operation, identified inside its method artifact.
    IrOperation {
        /// Stable operation identifier (method context + value id).
        operation_id: String,
    },
    /// An SSA value.
    SsaValue {
        /// Stable value identifier (method context + value number).
        value_id: String,
    },
    /// A CFG basic block.
    CfgBlock {
        /// Stable block identifier (method context + start offset).
        block_id: String,
    },
    /// Debug or structural metadata (LVT, LineNumberTable, ...).
    DebugMetadata {
        /// Metadata identifier.
        metadata_id: String,
    },
    /// Derived by an explicit inference rule.
    Inferred,
    /// Produced by the recovery itself, not present in the input.
    Synthetic,
}

impl SourceOrigin {
    /// Bytecode offset provenance.
    pub fn bytecode(offset: u32) -> Self {
        Self::BytecodeOffset { offset }
    }

    /// IR operation provenance.
    pub fn ir(method_context: &str, value_id: u32) -> Self {
        Self::IrOperation {
            operation_id: format!("{method_context}#ir{value_id}"),
        }
    }

    /// SSA value provenance.
    pub fn ssa(method_context: &str, value_id: u32) -> Self {
        Self::SsaValue {
            value_id: format!("{method_context}#v{value_id}"),
        }
    }

    /// CFG block provenance.
    pub fn block(method_context: &str, start_offset: u32) -> Self {
        Self::CfgBlock {
            block_id: format!("{method_context}@{start_offset}"),
        }
    }

    /// Debug metadata provenance.
    pub fn metadata(metadata_id: impl Into<String>) -> Self {
        Self::DebugMetadata {
            metadata_id: metadata_id.into(),
        }
    }

    /// Stable kind tag used in reports and source maps.
    pub fn kind_tag(&self) -> &'static str {
        match self {
            Self::BytecodeOffset { .. } => "bytecode",
            Self::IrOperation { .. } => "ir",
            Self::SsaValue { .. } => "ssa",
            Self::CfgBlock { .. } => "block",
            Self::DebugMetadata { .. } => "metadata",
            Self::Inferred => "inferred",
            Self::Synthetic => "synthetic",
        }
    }

    /// The lowest bytecode offset implied by this origin, when any.
    pub fn bytecode_offset(&self) -> Option<u32> {
        match self {
            Self::BytecodeOffset { offset } => Some(*offset),
            _ => None,
        }
    }
}

/// How much a claim can be trusted (JRX-M4-002 §11.1).
///
/// The declaration order is the documentation ladder, not the ordering:
/// comparison is implemented so that the *stronger* claim compares as the
/// greater value, because both `weaker` and `overclaims` read confidence
/// as "how much is being asserted".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum SemanticConfidence {
    /// Direct, self-consistent metadata.
    Certain,
    /// Derived from verified analysis facts.
    High,
    /// Derived from structural inference.
    Medium,
    /// Derived from heuristics.
    Low,
    /// No evidence.
    Unknown,
}

impl SemanticConfidence {
    /// Strength rank: `Certain` is the strongest, `Unknown` the weakest.
    const fn rank(self) -> u8 {
        match self {
            Self::Certain => 4,
            Self::High => 3,
            Self::Medium => 2,
            Self::Low => 1,
            Self::Unknown => 0,
        }
    }

    /// Weaker of two confidences (never an upgrade, §11.3 rule 4).
    pub fn weaker(self, other: Self) -> Self {
        if self >= other { other } else { self }
    }

    /// Whether the confidence is good enough to be published without an
    /// uncertainty annotation.
    pub fn is_exact(self) -> bool {
        matches!(self, Self::Certain | Self::High)
    }

    /// Stable tag for reports and golden files.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Certain => "certain",
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
            Self::Unknown => "unknown",
        }
    }
}

impl Ord for SemanticConfidence {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.rank().cmp(&other.rank())
    }
}

impl PartialOrd for SemanticConfidence {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Which kind of reasoning produced a fact (JRX-M4-002 §11.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum InferenceKind {
    /// Read directly from class-file metadata.
    DirectMetadata,
    /// Derived from M2/M3 analysis facts.
    DerivedFromAnalysis,
    /// Derived from control-flow or SSA structure.
    StructuralInference,
    /// Derived from a heuristic rule.
    Heuristic,
    /// Generated by the recovery, not present in the input.
    Synthetic,
    /// Not determined.
    Unknown,
}

impl InferenceKind {
    /// The less trustworthy of two inference kinds wins.
    pub fn weaker(self, other: Self) -> Self {
        let rank = |kind: Self| match kind {
            Self::DirectMetadata => 0,
            Self::DerivedFromAnalysis => 1,
            Self::StructuralInference => 2,
            Self::Synthetic => 3,
            Self::Heuristic => 4,
            Self::Unknown => 5,
        };
        if rank(self) >= rank(other) {
            self
        } else {
            other
        }
    }

    /// Confidence the inference kind can at most support.
    ///
    /// Freezes the rule "inference never outranks the evidence it is
    /// derived from" (JRX-M4-002 §11.3 rules 1–3).
    pub fn max_confidence(self) -> SemanticConfidence {
        match self {
            Self::DirectMetadata => SemanticConfidence::Certain,
            Self::DerivedFromAnalysis => SemanticConfidence::High,
            Self::StructuralInference => SemanticConfidence::Medium,
            Self::Heuristic => SemanticConfidence::Low,
            Self::Synthetic => SemanticConfidence::Medium,
            Self::Unknown => SemanticConfidence::Unknown,
        }
    }
}

/// Origin of one semantic node: sources, confidence and inference kind
/// (JRX-M4-002 §11.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SemanticOrigin {
    /// Contributing sources, sorted for determinism.
    pub sources: Vec<SourceOrigin>,
    /// Overall confidence.
    pub confidence: SemanticConfidence,
    /// Dominating inference kind.
    pub inference: InferenceKind,
}

impl SemanticOrigin {
    /// A synthetic origin with no input evidence.
    pub fn synthetic() -> Self {
        Self {
            sources: vec![SourceOrigin::Synthetic],
            confidence: SemanticConfidence::Unknown,
            inference: InferenceKind::Synthetic,
        }
    }

    /// An origin backed by direct metadata.
    pub fn from_metadata(sources: Vec<SourceOrigin>) -> Self {
        Self::new(sources, InferenceKind::DirectMetadata)
    }

    /// An origin derived from analysis facts.
    pub fn from_analysis(sources: Vec<SourceOrigin>) -> Self {
        Self::new(sources, InferenceKind::DerivedFromAnalysis)
    }

    /// Builds an origin, capping confidence at what the inference kind
    /// can support (JRX-M4-002 §11.3 rule 4).
    pub fn new(sources: Vec<SourceOrigin>, inference: InferenceKind) -> Self {
        let mut sources = sources;
        sources.sort();
        sources.dedup();
        let confidence = if sources.iter().any(|s| matches!(s, SourceOrigin::Inferred)) {
            InferenceKind::Heuristic.max_confidence()
        } else if sources.is_empty() {
            SemanticConfidence::Unknown
        } else {
            inference.max_confidence()
        };
        Self {
            sources,
            confidence,
            inference,
        }
    }

    /// Merges two origins for the same fact: sources are unioned, the
    /// weaker confidence and the weaker inference kind win, and a
    /// conflict is recorded rather than silently resolved (§11.3 rule 6).
    pub fn merge(&self, other: &SemanticOrigin) -> (SemanticOrigin, bool) {
        let mut sources = self.sources.clone();
        sources.extend(other.sources.iter().cloned());
        sources.sort();
        sources.dedup();
        let inference = self.inference.weaker(other.inference);
        let confidence = self.confidence.weaker(other.confidence);
        let conflict = self.inference != other.inference
            && self.confidence != other.confidence
            && !self.sources.is_empty()
            && !other.sources.is_empty();
        (
            SemanticOrigin {
                sources,
                confidence,
                inference,
            },
            conflict,
        )
    }

    /// Whether the node has any recorded provenance.
    pub fn has_sources(&self) -> bool {
        !self.sources.is_empty()
    }

    /// The highest confidence this evidence combination can support
    /// (JRX-M4-002 §11.3 rules 4–5).
    ///
    /// Without sources nothing is certain. An inferred source caps the
    /// claim at the heuristic level even when the dominating inference
    /// kind is stronger, because the inference ladder cannot outrank the
    /// weakest evidence it rests on.
    pub fn upper_bound(&self) -> SemanticConfidence {
        if self.sources.is_empty() {
            return SemanticConfidence::Unknown;
        }
        if self
            .sources
            .iter()
            .any(|source| matches!(source, SourceOrigin::Inferred))
        {
            return InferenceKind::Heuristic.max_confidence();
        }
        self.inference.max_confidence()
    }

    /// Whether the recorded confidence exceeds what the evidence allows.
    ///
    /// A validator reports this as a provenance violation instead of
    /// lowering the value silently (§15.4).
    pub fn overclaims(&self) -> bool {
        self.confidence > self.upper_bound()
    }
}

/// Status of one semantic node (JRX-M4-002 §12.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum SemanticNodeStatus {
    /// Fully recovered within the declared scope.
    Complete,
    /// Some parts of the node are missing.
    Partial,
    /// Recovered through inference; not an exact restoration.
    Approximate,
    /// The construct is not supported.
    Unsupported,
    /// The node contradicts its input facts.
    Invalid,
}

impl SemanticNodeStatus {
    /// Whether the node may be published without an annotation.
    pub fn is_clean(self) -> bool {
        matches!(self, Self::Complete)
    }

    /// Whether downstream stages may consume the node.
    pub fn is_consumable(self) -> bool {
        matches!(self, Self::Complete | Self::Partial | Self::Approximate)
    }

    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Partial => "partial",
            Self::Approximate => "approximate",
            Self::Unsupported => "unsupported",
            Self::Invalid => "invalid",
        }
    }
}

/// Why a node is uncertain (JRX-M4-002 §12.2).
///
/// The ordering is the declaration order, which the report layer uses as
/// a deterministic tie-breaker after the node identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum UncertaintyReason {
    /// Required metadata is absent.
    MissingMetadata,
    /// Control flow admits more than one reading.
    AmbiguousControlFlow,
    /// Type cannot be pinned down.
    AmbiguousType,
    /// Variable identity or binding is ambiguous.
    AmbiguousVariable,
    /// Opcode semantics are not supported.
    UnsupportedOpcodeSemantics,
    /// Language feature is not supported.
    UnsupportedLanguageFeature,
    /// Two evidence sources disagree.
    ConflictingEvidence,
    /// Information is provably lost in compilation.
    LostSourceInformation,
}

impl UncertaintyReason {
    /// Whether the reason must block a `Complete` method result.
    ///
    /// Ambiguity and missing metadata keep the result at `Partial`;
    /// unsupported constructs degrade it to `Unsupported` (frozen plan
    /// decision 2).
    pub fn blocks_completeness(self) -> bool {
        true
    }

    /// Whether the reason is a capability boundary rather than a gap.
    pub fn is_capability_boundary(self) -> bool {
        matches!(
            self,
            Self::UnsupportedOpcodeSemantics | Self::UnsupportedLanguageFeature
        )
    }

    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::MissingMetadata => "missing-metadata",
            Self::AmbiguousControlFlow => "ambiguous-control-flow",
            Self::AmbiguousType => "ambiguous-type",
            Self::AmbiguousVariable => "ambiguous-variable",
            Self::UnsupportedOpcodeSemantics => "unsupported-opcode",
            Self::UnsupportedLanguageFeature => "unsupported-feature",
            Self::ConflictingEvidence => "conflicting-evidence",
            Self::LostSourceInformation => "lost-source-information",
        }
    }
}

/// One recorded uncertainty (JRX-M4-002 §12.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SemanticUncertainty {
    /// Why the node is uncertain.
    pub reason: UncertaintyReason,
    /// Human-readable detail (never a bare code).
    pub description: String,
    /// Sources whose reliability the uncertainty covers.
    pub affected_sources: Vec<SourceOrigin>,
}

impl SemanticUncertainty {
    /// Builds an uncertainty affecting the given sources.
    pub fn new(
        reason: UncertaintyReason,
        description: impl Into<String>,
        affected_sources: Vec<SourceOrigin>,
    ) -> Self {
        let mut affected_sources = affected_sources;
        affected_sources.sort();
        affected_sources.dedup();
        Self {
            reason,
            description: description.into(),
            affected_sources,
        }
    }

    /// Whether this uncertainty reaches the given source.
    ///
    /// Propagation is local: an uncertainty about one name does not
    /// taint an unrelated sub-expression (JRX-M4-002 §12.3).
    pub fn affects(&self, source: &SourceOrigin) -> bool {
        self.affected_sources.contains(source)
    }
}

/// Node provenance table (JRX-M4-002 §3.1 provenance table).
///
/// Keyed by the node's stable identifier; iteration is by key order, so
/// reports and serializations are deterministic.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ProvenanceTable {
    /// Provenance record per node identifier.
    entries: BTreeMap<String, ProvenanceRecord>,
}

/// One provenance record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProvenanceRecord {
    /// Where the node came from.
    pub origin: SemanticOrigin,
    /// Node status at recording time.
    pub status: SemanticNodeStatus,
    /// Uncertainties attached to the node.
    pub uncertainties: Vec<SemanticUncertainty>,
}

impl ProvenanceTable {
    /// Creates an empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of records.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the table is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Records (or replaces) the provenance of one node.
    pub fn record(
        &mut self,
        node_id: impl Into<String>,
        origin: SemanticOrigin,
        status: SemanticNodeStatus,
        uncertainties: Vec<SemanticUncertainty>,
    ) {
        self.entries.insert(
            node_id.into(),
            ProvenanceRecord {
                origin,
                status,
                uncertainties,
            },
        );
    }

    /// Looks up one record.
    pub fn get(&self, node_id: &str) -> Option<&ProvenanceRecord> {
        self.entries.get(node_id)
    }

    /// Iterates records in identifier order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &ProvenanceRecord)> {
        self.entries
            .iter()
            .map(|(id, record)| (id.as_str(), record))
    }

    /// Collects every distinct uncertainty reason recorded in the table,
    /// in deterministic order.
    pub fn uncertainty_reasons(&self) -> Vec<UncertaintyReason> {
        let mut reasons: Vec<UncertaintyReason> = self
            .entries
            .values()
            .flat_map(|record| record.uncertainties.iter().map(|u| u.reason))
            .collect();
        reasons.sort_by_key(|reason| reason.tag());
        reasons.dedup();
        reasons
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(id: &str) -> SourceOrigin {
        SourceOrigin::metadata(id)
    }

    #[test]
    fn origin_confidence_is_capped_by_inference() {
        let direct = SemanticOrigin::from_metadata(vec![meta("LVT")]);
        assert_eq!(direct.confidence, SemanticConfidence::Certain);
        let analysis = SemanticOrigin::from_analysis(vec![SourceOrigin::ssa("Test.m:()I", 3)]);
        assert_eq!(analysis.confidence, SemanticConfidence::High);
        let inferred = SemanticOrigin::new(vec![SourceOrigin::Inferred], InferenceKind::Heuristic);
        assert_eq!(inferred.confidence, SemanticConfidence::Low);
        let empty = SemanticOrigin::synthetic();
        assert_eq!(empty.confidence, SemanticConfidence::Unknown);
    }

    #[test]
    fn merge_never_upgrades_confidence_or_inference() {
        let strong = SemanticOrigin::from_metadata(vec![meta("LVT")]);
        let weak = SemanticOrigin::new(vec![SourceOrigin::Inferred], InferenceKind::Heuristic);
        let (merged, conflict) = strong.merge(&weak);
        assert_eq!(merged.confidence, SemanticConfidence::Low);
        assert_eq!(merged.inference, InferenceKind::Heuristic);
        assert!(conflict, "disagreeing evidence must be reported");
        assert_eq!(merged.sources.len(), 2);
        // Merging identical origins is idempotent and conflict-free.
        let (again, conflict) = strong.merge(&strong);
        assert_eq!(again.confidence, SemanticConfidence::Certain);
        assert!(!conflict);
        assert_eq!(again.sources.len(), 1);
    }

    #[test]
    fn unknown_never_becomes_certain() {
        let unknown = SemanticOrigin::synthetic();
        let merged = unknown.merge(&SemanticOrigin::from_metadata(vec![meta("X")]));
        assert_ne!(merged.0.confidence, SemanticConfidence::Certain);
    }

    #[test]
    fn sources_are_sorted_and_deduplicated() {
        let origin = SemanticOrigin::new(
            vec![meta("b"), meta("a"), meta("b")],
            InferenceKind::DirectMetadata,
        );
        let tags: Vec<String> = origin
            .sources
            .iter()
            .map(|source| source.kind_tag().to_string())
            .collect();
        assert_eq!(tags, vec!["metadata", "metadata"]);
        assert_eq!(origin.sources[0], meta("a"));
    }

    #[test]
    fn uncertainty_propagation_is_local() {
        let named = SourceOrigin::ssa("Test.m:()I", 1);
        let other = SourceOrigin::ssa("Test.m:()I", 2);
        let uncertainty = SemanticUncertainty::new(
            UncertaintyReason::AmbiguousVariable,
            "name not recoverable",
            vec![named.clone()],
        );
        assert!(uncertainty.affects(&named));
        assert!(!uncertainty.affects(&other));
    }

    #[test]
    fn status_rules() {
        assert!(SemanticNodeStatus::Complete.is_clean());
        assert!(!SemanticNodeStatus::Approximate.is_clean());
        assert!(SemanticNodeStatus::Partial.is_consumable());
        assert!(!SemanticNodeStatus::Invalid.is_consumable());
        assert!(!SemanticNodeStatus::Unsupported.is_consumable());
        assert!(UncertaintyReason::AmbiguousType.blocks_completeness());
        assert!(UncertaintyReason::UnsupportedLanguageFeature.is_capability_boundary());
        assert!(!UncertaintyReason::MissingMetadata.is_capability_boundary());
    }

    #[test]
    fn provenance_table_iteration_is_deterministic() {
        let mut table = ProvenanceTable::new();
        let origin = SemanticOrigin::from_analysis(vec![SourceOrigin::bytecode(4)]);
        table.record(
            "stmt:b",
            origin.clone(),
            SemanticNodeStatus::Partial,
            vec![SemanticUncertainty::new(
                UncertaintyReason::AmbiguousType,
                "type unknown",
                vec![SourceOrigin::bytecode(4)],
            )],
        );
        table.record("stmt:a", origin, SemanticNodeStatus::Complete, Vec::new());
        let ids: Vec<&str> = table.iter().map(|(id, _)| id).collect();
        assert_eq!(ids, vec!["stmt:a", "stmt:b"]);
        assert_eq!(table.len(), 2);
        assert_eq!(
            table.uncertainty_reasons(),
            vec![UncertaintyReason::AmbiguousType]
        );
        assert!(table.get("stmt:a").unwrap().uncertainties.is_empty());
    }
}
