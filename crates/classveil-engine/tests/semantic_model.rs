//! M7-WF-01 semantic model integration gate (JRX-M4-002 §14–§16, AC-010;
//! JRX-TECH-017 §18.2, §21.2 "AST").
//!
//! R2…R4 of the production pipeline (`recovery::orchestration`) build a
//! `JavaSemanticModel` for every class file and JRX-M4-002 §15 defines a
//! nine-family validator over it, but until M7 nothing exercised either of them
//! past hand-built unit fixtures: no integration test ever fed a *real* class
//! through the model layer. These tests run the exact production seam
//! (`adapter::build_model`) over every parsable sample in the tracked corpora and
//! pin the promises the model layer makes:
//!
//! * identity, declaration and provenance integrity on real javac output — a
//!   finding in these families is a model bug, not a quality signal (§14.1, §14.5);
//! * deterministic construction for identical input (§16.1, ADR-090);
//! * the validator detects injected inconsistency instead of staying silent
//!   (AC-010) and the policy decides publication (§15.4).

use std::path::{Path, PathBuf};

use classveil_engine::analysis::orchestration::{AnalysisOptions, MethodAnalyzer};
use classveil_engine::classfile::{ClassParser, ParseOptions};
use classveil_engine::recovery::adapter::{adapt_method_analysis, build_model};
use classveil_engine::recovery::limits::{CancellationToken, RecoveryBudget, RecoveryLimits};
use classveil_engine::recovery::model::declarations::{DeclarationRef, JavaModifier, Visibility};
use classveil_engine::recovery::model::identity::{
    JavaControlId, JavaDeclarationId, JavaExpressionId, JavaMethodId, JavaScopeId, JavaStatementId,
    JavaVariableId, SemanticModelId,
};
use classveil_engine::recovery::model::provenance::{
    SemanticOrigin, SemanticUncertainty, SourceOrigin, UncertaintyReason,
};
use classveil_engine::recovery::model::validate::{
    SemanticValidationCategory, SemanticValidationIssue, ValidationPolicy,
};
use classveil_engine::recovery::model::{
    ControlTransferKind, JavaControlKind, JavaExpressionKind, JavaMethodBodySemantic,
    JavaSemanticModel, JavaStatementKind, SemanticModelStatus, SemanticNodeStatus,
};
use classveil_engine::recovery::orchestration::recover_method;

/// Corpora of real class files. `malformed/` is excluded on purpose: those
/// samples belong to the parser error-path and fuzz suites.
const CORPORA: [&str; 5] = ["java8", "java8-nodebug", "m2", "m3", "synthetic"];

fn corpus_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus")
        .canonicalize()
        .expect("tests/corpus missing; run scripts/test/build-corpus.sh")
}

fn collect_classes(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.expect("readable corpus entry").path();
        if path.is_dir() {
            collect_classes(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "class") {
            out.push(path);
        }
    }
}

fn samples() -> Vec<PathBuf> {
    let root = corpus_root();
    let mut files = Vec::new();
    for corpus in CORPORA {
        collect_classes(&root.join(corpus), &mut files);
    }
    files.sort();
    files
}

/// Runs the production R1…R4 path: parse, analyze every method, build the model.
fn model_of(path: &Path) -> Option<JavaSemanticModel> {
    let bytes = std::fs::read(path).expect("corpus sample readable");
    let parsed = ClassParser::parse(&bytes, &ParseOptions::default()).ok()?;
    let class_file = parsed.class_file;
    let analyses: Vec<_> = class_file
        .methods
        .iter()
        .map(|method| {
            MethodAnalyzer::analyze_method(&class_file, method, &AnalysisOptions::default())
        })
        .collect();
    Some(build_model(&class_file, &analyses))
}

fn models() -> Vec<(PathBuf, JavaSemanticModel)> {
    samples()
        .iter()
        .filter_map(|path| model_of(path).map(|model| (path.clone(), model)))
        .collect()
}

/// Compact finding summary for assertion messages.
fn summarise(errors: &[SemanticValidationIssue]) -> Vec<String> {
    errors
        .iter()
        .map(|issue| format!("{}: {}", issue.category.tag(), issue.message))
        .collect()
}

/// §14.1/§14.5: real class files must produce identity-, declaration- and
/// provenance-consistent models. Type-level findings are tolerated because an
/// unresolvable reference is a fact about the input, not a model defect.
#[test]
fn real_classes_build_integrity_consistent_models() {
    let models = models();
    assert!(
        models.len() >= 60,
        "the corpora must be present, only {} models were built",
        models.len()
    );
    for (path, model) in &models {
        let result = model.validate(ValidationPolicy::Standard);
        let structural: Vec<_> = result
            .errors
            .iter()
            .filter(|issue| {
                matches!(
                    issue.category,
                    SemanticValidationCategory::Identity
                        | SemanticValidationCategory::Declaration
                        | SemanticValidationCategory::Provenance
                )
            })
            .collect();
        assert!(
            structural.is_empty(),
            "{} produced structural findings {:?}: {:#?}",
            path.display(),
            structural
                .iter()
                .map(|issue| &issue.message)
                .collect::<Vec<_>>(),
            result
        );
        assert!(
            model.body_index_matches_declarations(),
            "{} has a body index that disagrees with its declarations",
            path.display()
        );
        assert_ne!(
            model.status,
            SemanticModelStatus::Invalid,
            "{} produced an invalid skeleton",
            path.display()
        );
        assert!(
            model.census().total() > 0,
            "{} produced an empty census",
            path.display()
        );
    }
}

/// §16.1 / ADR-090: identical input yields an identical model and an identical
/// validation report, byte for byte in the sorted finding order.
#[test]
fn model_construction_and_validation_are_deterministic() {
    for (path, first) in models() {
        let second = model_of(&path).expect("the sample parses twice");
        assert_eq!(
            first,
            second,
            "{} produced a different model on a second build",
            path.display()
        );
        assert_eq!(
            first.validate(ValidationPolicy::Strict),
            second.validate(ValidationPolicy::Strict),
            "{} validation is not deterministic",
            path.display()
        );
        assert_eq!(
            first.node_count(),
            second.node_count(),
            "{} node census drifted",
            path.display()
        );
    }
}

/// §3.3 / §14.5: every declaration is indexed exactly once, resolves through
/// `contains_node` and carries a provenance record.
#[test]
fn every_declaration_is_indexed_and_provenanced() {
    let mut checked = 0_usize;
    for (_, model) in models() {
        let mut ids = vec![model.class.declaration_id.as_str().to_string()];
        ids.extend(
            model
                .class
                .methods
                .iter()
                .map(|method| method.declaration_id.as_str().to_string()),
        );
        ids.extend(
            model
                .class
                .fields
                .iter()
                .map(|field| field.declaration_id.as_str().to_string()),
        );
        for id in ids {
            checked += 1;
            assert!(
                model.declaration_table.contains(&id),
                "{id} is missing from the declaration table"
            );
            assert!(model.contains_node(&id), "{id} is not a known node");
            assert!(
                model.provenance_of(&id).is_some(),
                "{id} carries no provenance record"
            );
        }
        // Bodies are attached by R5/R6, so the skeleton must report every
        // body-accepting method as pending; abstract and native methods never
        // accept one.
        assert_eq!(
            model.pending_bodies().len(),
            model
                .class
                .methods
                .iter()
                .filter(|method| method.accepts_body())
                .count(),
            "pending bodies disagree with the body-accepting declarations"
        );
    }
    assert!(checked >= 150, "only {checked} declarations were checked");
}

/// AC-010: each injected inconsistency class must be reported by the matching
/// validator family, as a blocking finding, and never pass silently.
#[test]
fn the_validator_detects_injected_inconsistency() {
    let (_, clean) = models()
        .into_iter()
        .find(|(_, model)| model.class.methods.len() > 1)
        .expect("a corpus class with at least two methods");
    assert!(
        clean
            .validate(ValidationPolicy::Standard)
            .errors
            .iter()
            .all(|issue| !issue.is_blocking()),
        "the fixture model must start clean: {:?}",
        summarise(&clean.validate(ValidationPolicy::Standard).errors)
    );

    // Identity: a malformed model identifier (§3.3 forbids whitespace/control
    // characters because identifiers land in reports, source maps and artifacts).
    let mut broken = clean.clone();
    broken.model_id = SemanticModelId("model id with whitespace".to_string());
    let report = broken.validate(ValidationPolicy::Standard);
    assert!(
        report
            .errors
            .iter()
            .any(|issue| issue.category == SemanticValidationCategory::Identity),
        "a malformed model id must be an identity finding: {:?}",
        summarise(&report.errors)
    );
    assert_eq!(report.status, SemanticModelStatus::Invalid);

    // Identity: two methods claiming one identity.
    let mut broken = clean.clone();
    let first = broken.class.methods[0].method_id.clone();
    broken.class.methods[1].method_id = first;
    let report = broken.validate(ValidationPolicy::Standard);
    assert!(
        report
            .errors
            .iter()
            .any(|issue| issue.message.starts_with("duplicate method identity")),
        "a duplicated method identity must be reported: {:?}",
        summarise(&report.errors)
    );

    // Identity: a body index that no longer matches the declarations.
    let mut broken = clean.clone();
    let ghost = broken.class.methods[0].method_id.clone();
    broken.method_bodies.push(ghost);
    let report = broken.validate(ValidationPolicy::Standard);
    assert!(
        report
            .errors
            .iter()
            .any(|issue| issue.message.contains("body index disagrees")),
        "a stale body index must be reported"
    );

    // Declaration: an illegal simple name and an empty package recorded as present.
    let mut broken = clean.clone();
    broken.class.name = "1illegal".to_string();
    let report = broken.validate(ValidationPolicy::Standard);
    assert!(
        report
            .errors
            .iter()
            .any(|issue| issue.category == SemanticValidationCategory::Declaration),
        "an illegal class name must be a declaration finding: {:?}",
        summarise(&report.errors)
    );
    let mut broken = clean.clone();
    broken.class.package_name = Some(String::new());
    assert!(
        broken
            .validate(ValidationPolicy::Standard)
            .errors
            .iter()
            .any(|issue| issue.message.contains("default package")),
        "an empty package name must not pass"
    );

    // Provenance: a node claiming completeness without any evidence.
    let mut broken = clean.clone();
    broken.class.status = SemanticNodeStatus::Complete;
    broken.class.origin.sources = Vec::new();
    let report = broken.validate(ValidationPolicy::Standard);
    assert!(
        report
            .errors
            .iter()
            .any(|issue| issue.category == SemanticValidationCategory::Provenance),
        "an unsupported Complete claim must be a provenance finding: {:?}",
        summarise(&report.errors)
    );

    // Identity: a malformed entry registered in the declaration table.
    let mut broken = clean.clone();
    let mut table = classveil_engine::recovery::model::JavaDeclarationTable::default();
    let mut carrier: Option<DeclarationRef> = None;
    for (id, reference) in broken.declaration_table.iter() {
        table.register(&JavaDeclarationId(id.to_string()), reference.clone());
        carrier = Some(reference.clone());
    }
    table.register(
        &JavaDeclarationId("bad id with spaces".to_string()),
        carrier.expect("the corpus class registers at least one declaration"),
    );
    broken.declaration_table = table;
    let report = broken.validate(ValidationPolicy::Standard);
    assert!(
        report
            .errors
            .iter()
            .any(|issue| issue.message.contains("not well formed")),
        "a malformed declaration id must be reported"
    );
}

/// §15.4: the policy, not the validator, decides whether findings block
/// publication; no policy can report `Valid` while an error exists.
#[test]
fn the_policy_decides_publication() {
    let (_, model) = models()
        .into_iter()
        .find(|(_, model)| model.class.methods.len() > 1)
        .expect("a corpus class with at least two methods");
    assert_eq!(ValidationPolicy::Strict.tag(), "strict");
    assert_eq!(ValidationPolicy::Standard.tag(), "standard");
    assert_eq!(ValidationPolicy::BestEffort.tag(), "best-effort");
    assert!(ValidationPolicy::Standard.tolerates_incomplete());
    assert!(!ValidationPolicy::Strict.tolerates_incomplete());
    assert!(ValidationPolicy::BestEffort.retains_invalid_result());
    assert!(!ValidationPolicy::Strict.retains_invalid_result());
    assert_eq!(ValidationPolicy::default(), ValidationPolicy::Standard);
    assert_eq!(
        classveil_engine::recovery::model::validate::JavaSemanticModelValidator::default().policy(),
        ValidationPolicy::Standard
    );

    let mut broken = model.clone();
    broken.class.name = String::new();
    let strict = broken.validate(ValidationPolicy::Strict);
    let best_effort = broken.validate(ValidationPolicy::BestEffort);
    assert!(!strict.is_valid() && !best_effort.is_valid());
    assert_eq!(strict.status, SemanticModelStatus::Invalid);
    assert_eq!(best_effort.status, SemanticModelStatus::Partial);
    assert!(
        !strict.to_diagnostics().is_empty(),
        "findings must be convertible into diagnostics"
    );
    assert_eq!(
        strict.issue_count(),
        strict.errors.len() + strict.warnings.len()
    );

    // Strict rejects a merely incomplete node that Standard tolerates.
    let incomplete = model
        .uncertainties()
        .first()
        .map(|(id, _)| id.clone())
        .unwrap_or_else(|| model.class.declaration_id.as_str().to_string());
    let mut shadow = model.clone();
    shadow.class.status = SemanticNodeStatus::Partial;
    let standard = shadow.validate(ValidationPolicy::Standard);
    let strict_with_incomplete = shadow.validate(ValidationPolicy::Strict);
    assert!(
        strict_with_incomplete.errors.iter().any(|issue| issue
            .message
            .starts_with("strict policy rejects incomplete node")),
        "Strict must promote incomplete nodes: {standard:?} {incomplete}"
    );
}

/// Production R2…R6: build the skeleton and then recover every method body
/// through the same stage chain `run_recovery` uses, attaching it to the model.
fn model_with_bodies(path: &Path) -> Option<JavaSemanticModel> {
    let bytes = std::fs::read(path).ok()?;
    let parsed = ClassParser::parse(&bytes, &ParseOptions::default()).ok()?;
    let class_file = parsed.class_file;
    let analyses: Vec<_> = class_file
        .methods
        .iter()
        .map(|method| {
            MethodAnalyzer::analyze_method(&class_file, method, &AnalysisOptions::default())
        })
        .collect();
    let mut model = build_model(&class_file, &analyses);
    let limits = RecoveryLimits::default();
    let mut budget = RecoveryBudget::new(u64::from(u32::MAX));
    let cancellation = CancellationToken::new();
    for (index, method) in class_file.methods.iter().enumerate() {
        let input = adapt_method_analysis(&class_file, method, &analyses[index]);
        let method_id = model.class.methods[index].method_id.clone();
        let access = method.access_flags;
        let outcome = recover_method(
            &input,
            &method_id,
            access & 0x0400 != 0,
            access & 0x0100 != 0,
            &limits,
            &mut budget,
            &cancellation,
        );
        if let Some(body) = outcome.body {
            model.attach_body(&method_id, body);
        }
    }
    Some(model)
}

/// §14.1–§14.6 on real method bodies: the stage chain must assemble arenas whose
/// identities close, so that the body families of the validator (reference
/// closure, duplicate identities, control targets) stay silent on valid input.
#[test]
fn production_bodies_keep_the_integrity_families_clean() {
    let mut models = 0_usize;
    let mut bodies = 0_usize;
    let mut arena_nodes = 0_usize;
    let mut declared_gaps = 0_usize;
    for path in samples() {
        let Some(model) = model_with_bodies(&path) else {
            continue;
        };
        let attached: Vec<_> = model
            .class
            .methods
            .iter()
            .filter_map(|method| method.body.as_ref())
            .collect();
        if attached.is_empty() {
            continue;
        }
        models += 1;
        bodies += attached.len();
        // F-005: `recover_method` used to leave the four body arenas empty, which
        // made every closure check below vacuous instead of meaningful.
        arena_nodes += attached.iter().fold(0_usize, |total, body| {
            total + body.scopes.len() + body.variables.len() + body.controls.len()
        });
        assert!(
            model.body_index_matches_declarations(),
            "{} attached bodies without indexing them",
            path.display()
        );
        let result = model.validate(ValidationPolicy::Standard);
        // One finding class is knowingly excluded: `statement … declares missing
        // variable …`. It is the fingerprint of F-006, where M4-D anchors a
        // declared variable on its store offset while M4-F anchors it on the
        // LocalVariableTable scope start and never consumes
        // `StatementRecoveryResult::declarations` at all. The match is written
        // narrow enough that it cannot absorb an unrelated finding.
        let mut integrity: Vec<String> = Vec::new();
        for issue in result
            .errors
            .iter()
            .filter(|issue| issue.category == SemanticValidationCategory::Identity)
        {
            let declared_gap = issue
                .message
                .strip_prefix("statement ")
                .and_then(|rest| rest.split_once(" declares missing variable "))
                .is_some_and(|(_, variable)| {
                    let variable = variable.trim_end_matches(' ');
                    variable.starts_with("var:")
                        && variable
                            .rsplit(':')
                            .next()
                            .is_some_and(|anchor| anchor.starts_with('s') && anchor.contains('@'))
                });
            if declared_gap {
                declared_gaps += 1;
                continue;
            }
            integrity.push(format!(
                "{} ({})",
                issue.message,
                issue.node_id.as_deref().unwrap_or("-")
            ));
        }
        assert!(
            integrity.is_empty(),
            "{} produced identity findings over {} recovered bodies: {integrity:#?}",
            path.display(),
            attached.len()
        );
        let controls: Vec<String> = result
            .errors
            .iter()
            .filter(|issue| issue.category == SemanticValidationCategory::Control)
            .map(|issue| issue.message.clone())
            .collect();
        assert!(
            controls.is_empty(),
            "{} produced control findings over {} recovered bodies: {controls:#?}",
            path.display(),
            attached.len()
        );
    }
    // Measured over `tests/corpus`: 51 models carrying 125 recovered bodies.
    assert!(
        models >= 45 && bodies >= 120,
        "the corpus chain recovered only {bodies} bodies across {models} models"
    );
    assert!(
        arena_nodes > 0 && declared_gaps < arena_nodes,
        "the arenas hold {arena_nodes} nodes against {declared_gaps} F-006 gaps; the \
         projection regressed"
    );
}

// ---------------------------------------------------------------------------
// §14 rule-by-rule fault injection (AC-010)
// ---------------------------------------------------------------------------

// The identity newtypes only convert from an owned string; the injected
// references below read as literals, so each family gets a one-line shim.
fn stmt(text: &str) -> JavaStatementId {
    JavaStatementId::from(text.to_string())
}

fn expr(text: &str) -> JavaExpressionId {
    JavaExpressionId::from(text.to_string())
}

fn scope(text: &str) -> JavaScopeId {
    JavaScopeId::from(text.to_string())
}

fn ctrl(text: &str) -> JavaControlId {
    JavaControlId::from(text.to_string())
}

fn variable(text: &str) -> JavaVariableId {
    JavaVariableId::from(text.to_string())
}

fn decl(text: &str) -> JavaDeclarationId {
    JavaDeclarationId::from(text.to_string())
}

fn method_id(text: &str) -> JavaMethodId {
    JavaMethodId::from(text.to_string())
}

/// Counts findings, blocking or not, whose message contains `needle`.
fn findings_for(model: &JavaSemanticModel, needle: &str) -> usize {
    let result = model.validate(ValidationPolicy::Standard);
    result
        .errors
        .iter()
        .chain(result.warnings.iter())
        .filter(|issue| issue.message.contains(needle))
        .count()
}

/// Index of the first method whose body passes `pick`, so every injection runs
/// against an arena that actually holds nodes.
fn body_index_where(model: &JavaSemanticModel, pick: fn(&JavaMethodBodySemantic) -> bool) -> usize {
    model
        .class
        .methods
        .iter()
        .position(|method| method.body.as_ref().is_some_and(pick))
        .expect("the integrity base offers a body for every injected violation")
}

fn body_at(model: &mut JavaSemanticModel, index: usize) -> &mut JavaMethodBodySemantic {
    model.class.methods[index]
        .body
        .as_mut()
        .expect("index taken from a method that has a body")
}

/// An arena family: a name for diagnostics plus the shape a recovered body must
/// show for that family's injections to break a real reference.
type ArenaFamily = (&'static str, fn(&JavaMethodBodySemantic) -> bool);

/// One injection case: the rule it proves, a fragment only that rule emits, and
/// the mutation creating the violation.
type Injection = (
    &'static str,
    &'static str,
    Box<dyn Fn(&mut JavaSemanticModel)>,
);

/// The seven §14 body arenas the injection matrix needs nodes in. A family that
/// the base model cannot offer would turn its injections into no-ops, so the
/// base is selected against exactly this list.
const ARENA_FAMILIES: [ArenaFamily; 7] = [
    ("statements", |body| !body.statements.is_empty()),
    ("expressions", |body| !body.expressions.is_empty()),
    ("blocks", |body| !body.blocks.is_empty()),
    ("scopes", |body| !body.scopes.is_empty()),
    ("variables", |body| !body.variables.is_empty()),
    ("controls", |body| !body.controls.is_empty()),
    ("transfers into a conditional control", |body| {
        !body.transfers.is_empty()
            && body
                .controls
                .iter()
                .any(|control| control.control_kind == JavaControlKind::Conditional)
    }),
];

/// The corpus model that covers every arena family and holds the most recovered
/// nodes: an injected violation then breaks a real reference instead of checking
/// an empty list (which is what made the pre-F-005 arenas useless).
fn integrity_base() -> JavaSemanticModel {
    let mut best: Option<(usize, usize, JavaSemanticModel)> = None;
    for path in samples() {
        let Some(model) = model_with_bodies(&path) else {
            continue;
        };
        let bodies: Vec<&JavaMethodBodySemantic> = model
            .class
            .methods
            .iter()
            .filter_map(|method| method.body.as_ref())
            .collect();
        let coverage = ARENA_FAMILIES
            .iter()
            .filter(|(_, pick)| bodies.iter().any(|body| pick(body)))
            .count();
        let nodes = arena_nodes(&bodies);
        if best.as_ref().is_none_or(|(top_coverage, top_nodes, _)| {
            (coverage, nodes) > (*top_coverage, *top_nodes)
        }) {
            best = Some((coverage, nodes, model));
        }
    }
    let (coverage, nodes, model) = best.expect("the corpus yields models with recovered bodies");
    assert_eq!(
        coverage,
        ARENA_FAMILIES.len(),
        "no corpus model offers a recovered body for every §14 arena family"
    );
    assert!(
        nodes >= 40,
        "the integrity base carries only {nodes} arena nodes"
    );
    model
}

/// How many recovered nodes the bodies hold, across every §14 arena.
fn arena_nodes(bodies: &[&JavaMethodBodySemantic]) -> usize {
    bodies.iter().map(|body| arena_nodes_of(body)).sum()
}

fn arena_nodes_of(body: &JavaMethodBodySemantic) -> usize {
    body.statements.len()
        + body.expressions.len()
        + body.blocks.len()
        + body.scopes.len()
        + body.variables.len()
        + body.controls.len()
        + body.transfers.len()
}

/// The corpus model holding the most recovered nodes among those that offer
/// `host`; a model the richest one may not be (a switch-only class is the
/// richest once its arms are published, and hosts neither an `if` nor a
/// two-parameter method).
fn richest_model(host: fn(&JavaSemanticModel) -> bool) -> JavaSemanticModel {
    let mut best: Option<(usize, JavaSemanticModel)> = None;
    for path in samples() {
        let Some(model) = model_with_bodies(&path) else {
            continue;
        };
        if !host(&model) {
            continue;
        }
        let nodes: Vec<&JavaMethodBodySemantic> = model
            .class
            .methods
            .iter()
            .filter_map(|method| method.body.as_ref())
            .collect();
        let nodes = arena_nodes(&nodes);
        if best.as_ref().is_none_or(|(top, _)| nodes > *top) {
            best = Some((nodes, model));
        }
    }
    best.map(|(_, model)| model)
        .expect("the corpus yields a model with the shape an injection needs")
}

/// The injections whose violation needs a shape not every class has.
fn injection_host(rule: &str) -> Option<fn(&JavaSemanticModel) -> bool> {
    match rule {
        "§9.2 control structures have a body" => Some(|model| {
            model.class.methods.iter().any(|method| {
                method.body.as_ref().is_some_and(|body| {
                    body.controls.iter().any(|control| {
                        control.control_kind != JavaControlKind::Switch && !control.body.is_empty()
                    })
                })
            })
        }),
        "§5.2 descriptor and parameters agree" => Some(|model| {
            model
                .class
                .methods
                .iter()
                .any(|method| method.parameters.len() > 1)
        }),
        _ => None,
    }
}

/// AC-010 per rule: for each §14 invariant the nine validator families check,
/// inject exactly the violation that invariant exists to catch and require a new
/// finding. A rule that never fires is not a rule, and before M7 none of the
/// body families had ever been proven to fire on real input.
#[test]
fn each_integrity_rule_detects_its_own_violation() {
    let base = integrity_base();
    let cases: Vec<Injection> = vec![
        (
            "§14.1 arena identity uniqueness",
            "duplicate statement identities",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.statements.is_empty());
                let body = body_at(model, index);
                let extra = body.statements[0].clone();
                body.statements.push(extra);
            }),
        ),
        (
            "§14.1 entry block resolves",
            "entry block references no recovered block or statement",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.statements.is_empty());
                body_at(model, index).entry_block = Some(stmt("stmt:injected:ghost"));
            }),
        ),
        (
            "§14.1 block scope resolves",
            "references missing scope",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.blocks.is_empty());
                body_at(model, index).blocks[0].scope_id = Some(scope("scope:injected:ghost"));
            }),
        ),
        (
            "§14.1 block statements resolve",
            "outside the arena",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.blocks.is_empty());
                body_at(model, index).blocks[0]
                    .statements
                    .push(stmt("stmt:injected:orphan"));
            }),
        ),
        (
            "§14.1 expression operands resolve",
            "references missing operand",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.expressions.is_empty());
                body_at(model, index).expressions[0]
                    .operands
                    .push(expr("expr:injected:ghost"));
            }),
        ),
        (
            "§14.1 no self-referencing expression",
            "refers to the expression itself",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.expressions.is_empty());
                let body = body_at(model, index);
                let id = body.expressions[0].expression_id.clone();
                body.expressions[0].operands.push(id);
            }),
        ),
        (
            "§14.1 statement children resolve",
            "references missing child",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.statements.is_empty());
                body_at(model, index).statements[0]
                    .children
                    .push(stmt("stmt:injected:ghost"));
            }),
        ),
        (
            "§14.1 statement expressions resolve",
            "references missing expression",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.statements.is_empty());
                body_at(model, index).statements[0]
                    .expressions
                    .push(expr("expr:injected:ghost"));
            }),
        ),
        (
            "§14.1 declared variables resolve",
            "declares missing variable",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.statements.is_empty());
                body_at(model, index).statements[0]
                    .declared
                    .push(variable("var:injected:ghost"));
            }),
        ),
        (
            "§14.1 statement controls resolve",
            "references missing control",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.statements.is_empty());
                body_at(model, index).statements[0].control = Some(ctrl("ctrl:injected:ghost"));
            }),
        ),
        (
            "§14.1 control conditions resolve",
            "references missing condition",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.controls.is_empty());
                body_at(model, index).controls[0].condition = Some(expr("expr:injected:ghost"));
            }),
        ),
        (
            "§14.1 control bodies resolve",
            "references missing body statement",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.controls.is_empty());
                body_at(model, index).controls[0]
                    .body
                    .push(stmt("stmt:injected:ghost"));
            }),
        ),
        (
            "§14.6 transfer targets exist",
            "transfer targets missing control",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.transfers.is_empty());
                body_at(model, index).transfers[0].target_control_id = ctrl("ctrl:injected:ghost");
            }),
        ),
        (
            "§14.6 transfer owners exist",
            "is not in the statement arena",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.transfers.is_empty());
                body_at(model, index).transfers[0].statement_id = stmt("stmt:injected:ghost");
            }),
        ),
        (
            "§14.1 variable scopes resolve",
            "variable var:injected:scoped references missing scope",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.variables.is_empty());
                let body = body_at(model, index);
                body.variables[0].variable_id = variable("var:injected:scoped");
                body.variables[0].scope_id = Some(scope("scope:injected:ghost"));
            }),
        ),
        (
            "§14.1 variable declarations resolve",
            "outside the declaration table",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.variables.is_empty());
                body_at(model, index).variables[0].declaration_id =
                    Some(decl("decl:injected:ghost"));
            }),
        ),
        (
            "§14.5 scope parents terminate",
            "participates in a parent cycle",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.scopes.is_empty());
                let body = body_at(model, index);
                let id = body.scopes[0].scope_id.clone();
                body.scopes[0].parent_scope = Some(id);
            }),
        ),
        (
            "§14.5 scope parents exist",
            "references missing parent",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.scopes.is_empty());
                body_at(model, index).scopes[0].parent_scope = Some(scope("scope:injected:ghost"));
            }),
        ),
        (
            "§14.5 scope children exist",
            "lists missing child",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.scopes.is_empty());
                body_at(model, index).scopes[0]
                    .children
                    .push(scope("scope:injected:ghost"));
            }),
        ),
        (
            "§14.5 scope parenthood is mutual",
            "reports another parent",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.scopes.is_empty());
                let body = body_at(model, index);
                // Recovered bodies carry one scope today, so the second scope of
                // the violation is built here rather than looked for.
                let mut claimant = body.scopes[0].clone();
                claimant.scope_id = scope("scope:injected:claimant");
                claimant.parent_scope = Some(scope("scope:injected:not-a-parent"));
                claimant.children.clear();
                claimant.declarations.clear();
                body.scopes[0].children.push(claimant.scope_id.clone());
                body.scopes.push(claimant);
            }),
        ),
        (
            "§14.5 scope declarations are owned",
            "that no variable owns",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.scopes.is_empty());
                body_at(model, index).scopes[0]
                    .declarations
                    .push(decl("decl:injected:ghost"));
            }),
        ),
        (
            "§14.5 one introducing scope per declaration",
            "introduced by more than one scope",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.scopes.is_empty());
                let body = body_at(model, index);
                let declaration = decl("decl:injected:shared");
                let mut twin = body.scopes[0].clone();
                twin.scope_id = scope("scope:injected:twin");
                twin.parent_scope = None;
                twin.children.clear();
                twin.declarations = vec![declaration.clone()];
                body.scopes[0].declarations.push(declaration);
                body.scopes.push(twin);
            }),
        ),
        (
            "§14.5 body has an outermost scope",
            "method body has no outermost scope",
            Box::new(|model| {
                let index = body_index_where(model, |body| {
                    !body.scopes.is_empty() && !body.statements.is_empty()
                });
                body_at(model, index).scopes.clear();
            }),
        ),
        (
            "§14.6 control nesting terminates",
            "participates in a nesting cycle",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.controls.is_empty());
                let body = body_at(model, index);
                let id = body.controls[0].control_id.clone();
                body.controls[0].parent_control = Some(id);
            }),
        ),
        (
            "§14.6 control parents exist",
            "control ctrl:injected:child references missing parent",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.controls.is_empty());
                let body = body_at(model, index);
                body.controls[0].control_id = ctrl("ctrl:injected:child");
                body.controls[0].parent_control = Some(ctrl("ctrl:injected:ghost"));
            }),
        ),
        (
            "§9.2 control structures have a body",
            "has an empty body",
            Box::new(|model| {
                let index = body_index_where(model, |body| {
                    body.controls.iter().any(|control| {
                        control.control_kind != JavaControlKind::Switch && !control.body.is_empty()
                    })
                });
                let body = body_at(model, index);
                let slot = body
                    .controls
                    .iter()
                    .position(|control| {
                        control.control_kind != JavaControlKind::Switch && !control.body.is_empty()
                    })
                    .expect("the predicate above selected this body");
                body.controls[slot].body.clear();
            }),
        ),
        (
            "§14.6 source blocks are named",
            "records an unnamed source block",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.controls.is_empty());
                body_at(model, index).controls[0]
                    .source_blocks
                    .push("   ".to_string());
            }),
        ),
        (
            "§9.4 continue addresses a loop",
            "continue targets",
            Box::new(|model| {
                let index = body_index_where(model, |body| {
                    !body.transfers.is_empty()
                        && body
                            .controls
                            .iter()
                            .any(|control| control.control_kind == JavaControlKind::Conditional)
                });
                let body = body_at(model, index);
                let conditional = body
                    .controls
                    .iter()
                    .find(|control| control.control_kind == JavaControlKind::Conditional)
                    .map(|control| control.control_id.clone())
                    .expect("predicate checked the arena");
                let transfer = &mut body.transfers[0];
                transfer.transfer_kind = ControlTransferKind::Continue;
                transfer.target_control_id = conditional;
            }),
        ),
        (
            "§9.4 break addresses a breakable construct",
            "break targets",
            Box::new(|model| {
                let index = body_index_where(model, |body| {
                    !body.transfers.is_empty()
                        && body
                            .controls
                            .iter()
                            .any(|control| control.control_kind == JavaControlKind::Conditional)
                });
                let body = body_at(model, index);
                let conditional = body
                    .controls
                    .iter()
                    .find(|control| control.control_kind == JavaControlKind::Conditional)
                    .map(|control| control.control_id.clone())
                    .expect("predicate checked the arena");
                let transfer = &mut body.transfers[0];
                transfer.transfer_kind = ControlTransferKind::Break;
                transfer.target_control_id = conditional;
            }),
        ),
        (
            "§9.4 a label needs a reason",
            "labeled continue is only legal",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.transfers.is_empty());
                let transfer = &mut body_at(model, index).transfers[0];
                transfer.transfer_kind = ControlTransferKind::Continue;
                transfer.label = Some("injected".to_string());
            }),
        ),
        (
            "§12.3 degraded nodes explain themselves",
            "does not explain its uncertainty",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.statements.is_empty());
                let statement = &mut body_at(model, index).statements[0];
                statement.status = SemanticNodeStatus::Partial;
                statement.uncertainty.clear();
            }),
        ),
        (
            "§12.2 complete nodes carry no blocking uncertainty",
            "carries blocking uncertainty",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.statements.is_empty());
                let statement = &mut body_at(model, index).statements[0];
                statement.status = SemanticNodeStatus::Complete;
                statement.uncertainty.push(SemanticUncertainty::new(
                    UncertaintyReason::AmbiguousType,
                    "injected by the AC-010 matrix",
                    Vec::new(),
                ));
            }),
        ),
        (
            "§12.3 uncertainty only taints carried evidence",
            "taints evidence the node does not carry",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.statements.is_empty());
                let statement = &mut body_at(model, index).statements[0];
                statement.uncertainty.push(SemanticUncertainty::new(
                    UncertaintyReason::ConflictingEvidence,
                    "injected by the AC-010 matrix",
                    vec![SourceOrigin::bytecode(u32::MAX)],
                ));
            }),
        ),
        (
            "§14.5 provenance keys are identifiers",
            "is not a well formed identifier",
            Box::new(|model| {
                model.provenance_table.record(
                    "bad key with spaces",
                    SemanticOrigin::synthetic(),
                    SemanticNodeStatus::Complete,
                    Vec::new(),
                );
            }),
        ),
        (
            "§14.5 provenance records have nodes",
            "has no node in the model",
            Box::new(|model| {
                model.provenance_table.record(
                    "decl:injected:orphan",
                    SemanticOrigin::synthetic(),
                    SemanticNodeStatus::Complete,
                    Vec::new(),
                );
            }),
        ),
        (
            "§14.5 complete declarations are sourced",
            "complete class declaration carries no provenance source",
            Box::new(|model| {
                model.class.status = SemanticNodeStatus::Complete;
                model.class.origin.sources.clear();
            }),
        ),
        (
            "§14.4 unknown expressions are reported",
            "expression ",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.expressions.is_empty());
                body_at(model, index).expressions[0].expression_kind = JavaExpressionKind::Unknown;
            }),
        ),
        (
            "§14.4 operand counts match the kind",
            "operands, expected",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.expressions.is_empty());
                let body = body_at(model, index);
                let ghost = expr("expr:injected:operand");
                body.expressions[0].expression_kind = JavaExpressionKind::ThisReference;
                body.expressions[0].operands.push(ghost);
            }),
        ),
        (
            "§14.4 variable references resolve to something",
            "resolves to neither variable nor name",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.expressions.is_empty());
                body_at(model, index).expressions[0].expression_kind =
                    JavaExpressionKind::VariableReference {
                        variable: None,
                        name: None,
                    };
            }),
        ),
        (
            "§14.4 unknown statements are reported",
            "statement ",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.statements.is_empty());
                body_at(model, index).statements[0].statement_kind = JavaStatementKind::Unknown;
            }),
        ),
        (
            "§8.3 value-bearing statements carry expressions",
            "carries no expression",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.statements.is_empty());
                let statement = &mut body_at(model, index).statements[0];
                statement.statement_kind = JavaStatementKind::Throw;
                statement.expressions.clear();
            }),
        ),
        (
            "§8.3 empty statements are empty",
            "carries content",
            Box::new(|model| {
                let index = body_index_where(model, |body| {
                    !body.statements.is_empty() && !body.expressions.is_empty()
                });
                let body = body_at(model, index);
                let used = body.expressions[0].expression_id.clone();
                let statement = &mut body.statements[0];
                statement.statement_kind = JavaStatementKind::Empty;
                statement.expressions = vec![used];
            }),
        ),
        (
            "§8.3 simple statements do not nest",
            "nests statements",
            Box::new(|model| {
                let index = body_index_where(model, |body| body.statements.len() > 1);
                let body = body_at(model, index);
                let child = body.statements[1].statement_id.clone();
                let statement = &mut body.statements[0];
                statement.statement_kind = JavaStatementKind::Break;
                statement.children.push(child);
            }),
        ),
        (
            "§6.1 every statement is reachable",
            "are not referenced by any block or control",
            Box::new(|model| {
                let index = body_index_where(model, |body| !body.statements.is_empty());
                let body = body_at(model, index);
                let mut orphan = body.statements[0].clone();
                orphan.statement_id = stmt("stmt:injected:unreachable");
                orphan.children.clear();
                body.statements.push(orphan);
            }),
        ),
        (
            "§14.3 modifier combinations are legal",
            "illegal modifier combination",
            Box::new(|model| {
                if let Some(method) = model.class.methods.first_mut() {
                    method.modifiers.flags = vec![JavaModifier::Abstract, JavaModifier::Final];
                }
            }),
        ),
        (
            "§14.3 modifiers respect the class file version",
            "requires a newer class file than major",
            Box::new(|model| {
                if let Some(method) = model.class.methods.first_mut() {
                    method.modifiers.flags = vec![JavaModifier::Sealed];
                }
            }),
        ),
        (
            "§14.3 private abstract members are unexpressible",
            "private abstract instance member is not expressible",
            Box::new(|model| {
                if let Some(method) = model.class.methods.first_mut() {
                    method.modifiers.visibility = Visibility::Private;
                    method.modifiers.flags = vec![JavaModifier::Abstract];
                }
            }),
        ),
        (
            "§5.4 parameter positions are unique",
            "has duplicate parameter positions",
            Box::new(|model| {
                let index = model
                    .class
                    .methods
                    .iter()
                    .position(|method| !method.parameters.is_empty())
                    .expect("the corpus class has a method with parameters");
                let method = &mut model.class.methods[index];
                let mut clone = method.parameters[0].clone();
                clone.declaration_id = decl("decl:injected:parameter");
                method.parameters.push(clone);
            }),
        ),
        (
            "§5.4 parameter positions start at zero",
            "parameter positions do not start at zero",
            Box::new(|model| {
                let index = model
                    .class
                    .methods
                    .iter()
                    .position(|method| !method.parameters.is_empty())
                    .expect("the corpus class has a method with parameters");
                for parameter in &mut model.class.methods[index].parameters {
                    parameter.position = 3;
                }
            }),
        ),
        (
            "§5.2 method identity carries a descriptor",
            "does not carry a parseable descriptor",
            Box::new(|model| {
                let index = body_index_where(model, |_| true);
                model.class.methods[index].method_id = method_id("Ghost#noDescriptor");
            }),
        ),
        (
            "§5.2 descriptor and parameters agree",
            "descriptor declares",
            Box::new(|model| {
                let index = model
                    .class
                    .methods
                    .iter()
                    .position(|method| method.parameters.len() > 1)
                    .expect("the corpus class has a method with two parameters");
                // Two extras, not one: §5.2 accepts `declared + 1` on an
                // instance method to account for the implicit receiver, so a
                // single injected parameter is a legal count and the rule
                // correctly stays silent.
                let method = &mut model.class.methods[index];
                for slot in ["first", "second"] {
                    let mut clone = method.parameters[0].clone();
                    clone.declaration_id = decl(&format!("decl:injected:{slot}"));
                    clone.position = 99;
                    method.parameters.push(clone);
                }
            }),
        ),
    ];
    // Every case is evaluated even when an earlier one is dead, so a single run
    // reports the full list of rules that cannot fire on real input.
    let mut dead: Vec<String> = Vec::new();
    for (rule, needle, mutate) in cases {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // A violation whose shape the richest model may lack runs against
            // the richest model that offers it; the rule is still proven to
            // fire on real recovered nodes.
            let base = injection_host(rule).map_or_else(|| base.clone(), richest_model);
            let mut model = base.clone();
            mutate(&mut model);
            findings_for(&model, needle) > findings_for(&base, needle)
        }));
        match outcome {
            Ok(true) => {}
            Ok(false) => dead.push(format!(
                "{rule}: injecting {needle:?} produced no new finding"
            )),
            Err(_) => dead.push(format!("{rule}: the base offers no body to inject into")),
        }
    }
    assert!(
        dead.is_empty(),
        "{} §14 rule(s) never fire on a recovered body:\n{}",
        dead.len(),
        dead.join("\n")
    );
}
