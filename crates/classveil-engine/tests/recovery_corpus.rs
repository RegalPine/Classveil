//! M4 recovery test corpus, golden, property and semantic-equivalence sweeps
//! (JRX-M4-012 §5–17, §20–21).
//!
//! These integration tests drive the frozen M4-J orchestrator over the shared
//! `.class` corpus, exercising the whole bytecode → model → AST → source link.
//! Design rules that keep this honest (JRX-M4-ADR-111/112/113/114):
//!
//! - Recovery of any well-formed class file must terminate without panicking
//!   and produce a result; unsupported or partial methods are permitted, but a
//!   hard failure is only allowed for genuinely malformed input.
//! - Every sweep is deterministic (no external tool, no RNG, no proptest
//!   dependency): the same bytes must yield a byte-identical compilation unit
//!   and identical statuses across runs (§21).
//! - Differential/semantic-equivalence is *structural* here (balanced braces,
//!   preserved class/method identity), never raw text equality against a
//!   decompiler (ADR-114); recompiling with `javac` belongs to the M4-L gate.
//! - Golden snapshots are blessed explicitly via `CV_BLESS_GOLDEN=1` so a
//!   silent regeneration can never mask a regression.

use std::path::{Path, PathBuf};

use classveil_engine::recovery::RecoveryOutcome;
use classveil_engine::recovery::RecoveryStatus;
use classveil_engine::recovery::limits::CancellationToken;
use classveil_engine::recovery::orchestration::{
    RecoveryInput, RecoveryOptions, RecoveryRequest, RecoveryResult, RecoveryScopeDescriptor,
    recover_with_cancellation,
};

fn corpus_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus")
        .canonicalize()
        .expect("corpus missing; run scripts/test/build-corpus.sh")
}

fn golden_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/recovery")
}

fn class_files(dir: &str) -> Vec<PathBuf> {
    let root = corpus_root().join(dir);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap_or_else(|error| panic!("corpus dir {dir:?} unreadable: {error}"))
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "class"))
        .collect();
    files.sort();
    files
}

fn recover_bytes(bytes: Vec<u8>) -> RecoveryOutcome<RecoveryResult> {
    let request = RecoveryRequest {
        request_id: classveil_engine::recovery::orchestration::RecoveryRequestId(
            "corpus".to_string(),
        ),
        inputs: vec![RecoveryInput::ClassBytes(bytes)],
        scope: RecoveryScopeDescriptor::Class,
        options: RecoveryOptions::default(),
    };
    recover_with_cancellation(&request, CancellationToken::new())
}

/// Reads the source of the first compilation unit, if any.
fn first_source(result: &RecoveryResult) -> Option<String> {
    result
        .compilation_units
        .first()
        .map(|unit| unit.source.clone())
}

fn rank(status: RecoveryStatus) -> u8 {
    match status {
        RecoveryStatus::Complete => 0,
        RecoveryStatus::Approximate => 1,
        RecoveryStatus::Partial => 2,
        RecoveryStatus::Unsupported => 3,
        RecoveryStatus::Cancelled => 4,
        RecoveryStatus::Failed => 5,
    }
}

/// §5 Corpus + §21 Determinism: recovering every Java 8 / M3 corpus class must
/// terminate, and running it twice must yield a byte-identical source and
/// identical statuses.
#[test]
fn corpus_recovery_terminates_and_is_deterministic() {
    let files = class_files("m3/java8");
    assert!(!files.is_empty(), "m3/java8 corpus must exist");
    for path in files {
        let bytes = std::fs::read(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let outcome = recover_bytes(bytes.clone());
        assert!(
            matches!(
                outcome.status,
                RecoveryStatus::Complete | RecoveryStatus::Partial | RecoveryStatus::Approximate
            ),
            "well-formed corpus class {name} must publish a consistent result (got {:?})",
            outcome.status
        );
        let result = outcome
            .result
            .unwrap_or_else(|| panic!("{name} produced no result"));

        let second = recover_bytes(bytes);
        let second_result = second.result.expect("second run must publish");
        assert_eq!(
            first_source(&result),
            first_source(&second_result),
            "{name}: recovery source must be deterministic"
        );
        assert_eq!(
            result.classes, second_result.classes,
            "{name}: class results must be deterministic"
        );
    }
}

/// §5 Corpus + §16 structural equivalence: every published class keeps its
/// type identity and emits brace-balanced source.
#[test]
fn corpus_source_preserves_identity_and_is_structurally_balanced() {
    for path in class_files("m3/java8") {
        let bytes = std::fs::read(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let result = recover_bytes(bytes)
            .result
            .expect("corpus class must recover");
        let source = first_source(&result).expect("published source present");
        let opens = source.matches('{').count();
        let closes = source.matches('}').count();
        assert_eq!(opens, closes, "{name}: braces must balance");
        assert!(
            source.contains("class") || source.contains("interface"),
            "{name}: a type declaration must survive"
        );
        for class in &result.classes {
            let simple = class.class_id.rsplit('/').next().unwrap_or(&class.class_id);
            assert!(
                source.contains(simple),
                "{name}: recovered source must name {simple}"
            );
        }
    }
}

/// §17 Property: the summary must be computed from the actual per-method
/// results, and the class aggregate must be the worst method status.
#[test]
fn corpus_summary_and_aggregate_follow_results() {
    for path in class_files("m3/java8") {
        let bytes = std::fs::read(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let result = recover_bytes(bytes)
            .result
            .expect("corpus class must recover");
        for class in &result.classes {
            let counted = class.methods.len();
            assert_eq!(
                result.summary.total_methods, counted,
                "{name}: total_methods must equal the method results"
            );
            let accounted = result.summary.completed_methods
                + result.summary.partial_methods
                + result.summary.failed_methods
                + result.summary.unsupported_methods;
            assert_eq!(
                accounted, counted,
                "{name}: every method must be counted exactly once"
            );
            let worst = class
                .methods
                .iter()
                .map(|method| rank(method.status))
                .max()
                .unwrap_or(0);
            assert!(
                rank(class.status) >= worst || class.methods.is_empty(),
                "{name}: aggregate must be at least the worst method"
            );
        }
    }
}

/// §8.4 Cancelled is never Failed: a pre-cancelled token stops every class.
#[test]
fn cancellation_never_reports_failure() {
    for path in class_files("m3/java8") {
        let bytes = std::fs::read(&path).unwrap();
        let request = RecoveryRequest {
            request_id: classveil_engine::recovery::orchestration::RecoveryRequestId(
                "cancel".to_string(),
            ),
            inputs: vec![RecoveryInput::ClassBytes(bytes)],
            scope: RecoveryScopeDescriptor::Class,
            options: RecoveryOptions::default(),
        };
        let token = CancellationToken::new();
        token.cancel();
        let outcome = recover_with_cancellation(&request, token);
        assert_eq!(outcome.status, RecoveryStatus::Cancelled);
        assert_ne!(outcome.status, RecoveryStatus::Failed);
        assert!(outcome.result.is_none(), "cancelled work publishes nothing");
    }
}

/// §20 Regression + §4.3 No false pass: malformed and regression inputs must
/// never panic; they may fail, but a hard failure must keep its diagnostics.
#[test]
fn malformed_and_regression_inputs_never_panic() {
    let mut scanned = 0usize;
    for dir in ["malformed", "regression"] {
        for path in class_files(dir) {
            let bytes = std::fs::read(&path).unwrap();
            let outcome = recover_bytes(bytes);
            scanned += 1;
            if outcome.status == RecoveryStatus::Failed {
                assert!(
                    !outcome.diagnostics.is_empty(),
                    "{}: a failed recovery must keep diagnostics",
                    path.display()
                );
            }
        }
    }
    assert!(scanned > 0, "malformed/regression corpus must exist");
}

/// A counted loop has to keep the two locals it carries: the initialization
/// declares them, the loop head reads them and the latch writes them. When the
/// merge node reported offset 0 (no debug range covers it) and pointed at itself
/// as an incoming value, every one of those uses degraded: the initialization
/// became a self-assignment `acc = acc`, the condition and the body reads became
/// `unrecovered expression`, and the loop still compiled - silently computing
/// nothing. This asserts the shape instead of a placeholder count, because a
/// placeholder is at least honest and a self-assignment is not.
#[test]
fn loop_carried_locals_keep_their_variable() {
    let bytes = std::fs::read(corpus_root().join("m3/java8/LoopFor.class")).unwrap();
    let source = first_source(&recover_bytes(bytes).result.expect("LoopFor result"))
        .expect("LoopFor source");
    for expected in [
        "int acc = 0;",
        "int i = 1;",
        "while (i <= n)",
        "acc = (acc + i * i) % mod;",
        "++i;",
        "return acc;",
    ] {
        assert!(source.contains(expected), "lost `{expected}` in:\n{source}");
    }
    assert!(
        !source.contains("classveil:"),
        "a counted loop still reports placeholders:\n{source}"
    );
}

/// §5.6 Golden snapshot: pins the recovered source for a representative
/// corpus class. Regenerate deliberately with `CV_BLESS_GOLDEN=1`.
#[test]
fn golden_recovery_snapshot_matches() {
    let path = corpus_root().join("m3/java8/LoopFor.class");
    let bytes = std::fs::read(&path).expect("LoopFor.class present in corpus");
    let result = recover_bytes(bytes)
        .result
        .expect("LoopFor must recover to a result");
    let source = first_source(&result).expect("LoopFor must publish source");

    let golden_path = golden_root().join("LoopFor.java");
    let blessed = std::env::var("CV_BLESS_GOLDEN").is_ok_and(|value| value == "1");
    if blessed || !golden_path.exists() {
        if !blessed {
            panic!(
                "golden {} missing; regenerate with CV_BLESS_GOLDEN=1",
                golden_path.display()
            );
        }
        write_golden(&golden_path, &source);
        return;
    }
    let expected = std::fs::read_to_string(&golden_path).expect("golden readable");
    assert_eq!(
        normalize(&source),
        normalize(&expected),
        "recovered source diverged from the golden snapshot"
    );
}

fn write_golden(path: &Path, source: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).expect("golden dir creatable");
    std::fs::write(path, source).expect("golden writable");
}

fn normalize(text: &str) -> String {
    text.lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Collapse every run of whitespace to a single space, so an assertion can pin
/// the recovered tokens without depending on how the layout renderer broke the
/// lines. A nested block now expands over indented lines (JRX-CORE-011 §9.3)
/// instead of one inline `{ ... }`; the statements it carries are unchanged.
fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---------------------------------------------------------------------------
// Ground-truth fixtures (decompile quality roadmap, phase 0)
//
// `tests/corpus/truth` holds classes compiled with `javac -g` and deliberately
// without `-parameters`, which is how the majority of shipped jars are built:
// the LocalVariableTable is then the only name evidence, and a decompiler that
// names parameters from anywhere else emits `this.x = x` against a declaration
// of `arg0` - code that compiles and is silently wrong.
//
// Each roadmap phase adds the assertion it turns green, so this file is a
// ratchet: a later phase can see exactly which spelling promise it broke.
// ---------------------------------------------------------------------------

/// Recovers one `tests/corpus/truth` class and returns every published unit's
/// source concatenated. Member types come out as separate compilation units, so
/// a per-family assertion usually needs them all, not just the first.
fn truth_sources(class: &str) -> String {
    let path = corpus_root().join("truth").join(format!("{class}.class"));
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|error| panic!("truth fixture {path:?} unreadable: {error}"));
    let result = recover_bytes(bytes)
        .result
        .unwrap_or_else(|| panic!("{class}: truth fixture must publish a result"));
    result
        .compilation_units
        .iter()
        .map(|unit| unit.source.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Recovers one truth class and returns each published compilation unit on its
/// own. A member type reaches the generator as a unit of its own (§5.2), and each
/// file needs the import list *it* writes, so a per-file promise cannot be read
/// off the joined text [`truth_sources`] returns.
fn truth_units(class: &str) -> Vec<String> {
    let path = corpus_root().join("truth").join(format!("{class}.class"));
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|error| panic!("truth fixture {path:?} unreadable: {error}"));
    let result = recover_bytes(bytes)
        .result
        .unwrap_or_else(|| panic!("{class}: truth fixture must publish a result"));
    result
        .compilation_units
        .iter()
        .map(|unit| unit.source.clone())
        .collect()
}

/// Recovers a member type together with the class that declares it, which is how
/// the two reach the generator as one program: read in isolation, `TruthInner$Link`
/// becomes a file of its own and the outer class loses the declaration the calls in
/// it refer to (§5.2, JLS 7.6).
fn truth_group_sources(class: &str, members: &[&str]) -> String {
    let dir = corpus_root().join("truth");
    let mut inputs = vec![RecoveryInput::ClassBytes(
        std::fs::read(dir.join(format!("{class}.class"))).unwrap(),
    )];
    for member in members {
        inputs.push(RecoveryInput::ClassBytes(
            std::fs::read(dir.join(format!("{class}${member}.class"))).unwrap(),
        ));
    }
    let request = RecoveryRequest {
        request_id: classveil_engine::recovery::orchestration::RecoveryRequestId(
            "group".to_string(),
        ),
        inputs,
        scope: RecoveryScopeDescriptor::Class,
        options: RecoveryOptions::default(),
    };
    let result = recover_with_cancellation(&request, CancellationToken::new())
        .result
        .expect("a grouped recovery must publish a result");
    result
        .compilation_units
        .iter()
        .map(|unit| unit.source.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Removes string/char literal bodies and block comments, so a brace tally
/// measures code structure only. A rendered `toString` may legitimately contain
/// `{` inside its literal, which is content rather than structure.
fn code_only(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        match chars[index] {
            quote @ ('"' | '\'') => {
                index += 1;
                while index < chars.len() && chars[index] != quote {
                    if chars[index] == '\\' {
                        index += 1;
                    }
                    index += 1;
                }
                index += 1;
                out.push(quote);
                out.push(quote);
            }
            '/' if chars.get(index + 1) == Some(&'*') => {
                index += 2;
                while index + 1 < chars.len() && !(chars[index] == '*' && chars[index + 1] == '/') {
                    index += 1;
                }
                index += 2;
            }
            other => {
                out.push(other);
                index += 1;
            }
        }
    }
    out
}

/// Phase 0 baseline: every truth class publishes a usable source, stays
/// brace-balanced and reproduces byte-identically. This holds today and must
/// keep holding while the later phases change the spelled output.
///
/// The aggregate status is asserted by
/// [`truth_well_formed_input_never_hard_fails`], not here: a placeholder inside a
/// body is a quality gap, while a status that turns a readable method into a
/// failure is a defect.
#[test]
fn truth_corpus_recovers_and_is_deterministic() {
    let files = class_files("truth");
    assert!(
        !files.is_empty(),
        "truth corpus missing; run scripts/test/build-corpus.sh"
    );
    for path in files {
        let bytes = std::fs::read(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let outcome = recover_bytes(bytes.clone());
        let result = outcome.result.expect("truth fixture must recover");
        let source = first_source(&result).expect("truth fixture must emit source");
        let structure = code_only(&source);
        assert_eq!(
            structure.matches('{').count(),
            structure.matches('}').count(),
            "{name}: braces must balance"
        );
        let again = recover_bytes(bytes)
            .result
            .expect("second run must publish");
        assert_eq!(
            first_source(&result),
            first_source(&again),
            "{name}: truth source must be deterministic"
        );
    }
}

/// Every truth fixture must still name its own type in the published source.
/// The per-family spelling promises this roadmap works toward are asserted one
/// at a time as each phase turns them green; this one only guards identity.
#[test]
fn truth_corpus_keeps_type_identity() {
    for class in [
        "TruthNaming",
        "TruthConditionValues",
        "TruthCallSite",
        "TruthTypeShapes",
    ] {
        let source = truth_sources(class);
        assert!(
            source.contains(class),
            "{class}: the recovered source must still name its own type"
        );
    }
}

/// Locked in from the previous round: a value a real local store binds is
/// already spelled by that assignment, so §9.6 must not also mint a synthetic
/// temporary for it. Doing so used to leak `var:...:s65535@N` identifiers - the
/// synthetic slot marker - straight into the source.
#[test]
fn truth_corpus_has_no_synthetic_slot_leaks() {
    for class in [
        "TruthNaming",
        "TruthConditionValues",
        "TruthCallSite",
        "TruthTypeShapes",
    ] {
        let source = truth_sources(class);
        assert!(
            !source.contains("s65535"),
            "{class}: a synthetic-slot temporary leaked into the source:\n{source}"
        );
    }
}

/// Phase 1 ratchet: a parameter declaration and its body must be spelled from
/// the same `LocalVariableTable` row.
///
/// Before this, `MethodParameters` was the only declaration-name source, so a
/// jar built with `-g` but without `-parameters` rendered
/// `TruthNaming(String arg0, int arg1, long[] arg2) { this.tenant = tenant; }`
/// The body name resolves to the *field*, so every assignment became a
/// self-assignment - valid Java, permanently wrong, and invisible to a
/// compile check. The two sides now read the same table.
#[test]
fn truth_parameters_are_declared_with_their_debug_names() {
    let source = truth_sources("TruthNaming");
    assert!(
        source.contains("TruthNaming(String tenant, int limit, long[] weights)"),
        "the constructor must declare its parameters by their source names:\n{source}"
    );
    assert!(
        !source.contains("arg0"),
        "a synthetic parameter name must not survive where the table has a real one:\n{source}"
    );
    // A parameter deliberately named like its field shadows it, which is the
    // source's own meaning and must not be "corrected" into a different name.
    assert!(
        source.contains("boolean matches(String tenant)"),
        "matches must keep the shadowing parameter name:\n{source}"
    );
}

/// Phase 3 ratchet: the first store of a `LocalVariableTable` slot becomes a
/// typed declaration, and no statement is spelled with a variable identity.
///
/// Two defects met here. The debug range begins at the instruction *after* the
/// store, so the equality test in `declaration_plan` never matched and every
/// first write degraded to a bare assignment (`builder = ...`, which does not
/// compile). And `build_statement` spelled a declarator with `format!("{var}")`,
/// leaking `var:Class.method:(..)V:s2@9` into the source while M4-F had already
/// settled both the name and the type.
#[test]
fn truth_locals_are_declared_with_name_and_type() {
    let source = truth_sources("TruthTypeShapes");
    assert!(
        source.contains("StringBuilder builder = new StringBuilder(head);"),
        "the first store of `builder` must read as a typed declaration:\n{source}"
    );
    assert!(
        !source.contains("builder = builder ="),
        "a declaration must not repeat the assignment it declares:\n{source}"
    );
    for class in [
        "TruthNaming",
        "TruthConditionValues",
        "TruthCallSite",
        "TruthTypeShapes",
        "TruthArrays",
    ] {
        let source = truth_sources(class);
        assert!(
            !source.contains("var:"),
            "{class}: a variable identity leaked into the source:\n{source}"
        );
    }
}

/// Loading an element of a `long`/`float`/`double`/reference array must keep its
/// method body.
///
/// `loaded_element_type` listed the `*aload` family one opcode off: `laload`
/// reported an int, `faload` a long, `daload` a float and `aaload` a double. The
/// following `lreturn`/`freturn`/`dreturn`/`areturn` then popped a type the stack
/// did not have, the block failed to lift, and the entire method collapsed to one
/// `unknown statement` with no diagnostic saying why (§15, JVMS 6.5).
#[test]
fn truth_array_element_loads_keep_their_bodies() {
    let source = truth_sources("TruthArrays");
    for expected in [
        "return values[0];",
        "return counters[0] + counters[1];",
        "return names[0];",
        "values[0] = update;",
    ] {
        assert!(
            source.contains(expected),
            "missing {expected:?}; recovered source was:\n{source}"
        );
    }
    assert!(
        !source.contains("classveil:"),
        "an array element load still lost its body:\n{source}"
    );
}

/// Array *creation* keeps every dimension in the source position Java requires.
///
/// `new byte[rows][]` is emitted as `anewarray "[B"`: the created type has two
/// dimensions and only the first one is sized. Reading the constant-pool name as
/// a class spelled it `new [B[rows]` - not legal Java - and dropping the second
/// dimension of a `byte[][]` declaration spelled the field `byte[]`, which
/// compiles and silently changes the type (JLS 15.10, JVMS 4.4.8, 6.5).
#[test]
fn truth_array_creations_keep_their_dimensions() {
    let source = truth_sources("TruthArrays");
    for expected in [
        "byte[][] table = new byte[rows][];",
        "return new int[rows][columns];",
    ] {
        assert!(
            source.contains(expected),
            "missing {expected:?}; recovered source was:\n{source}"
        );
    }
    assert!(
        !source.contains("[B"),
        "an array descriptor leaked into the source spelling:\n{source}"
    );
    // `filled()` builds its array with `new int[2]; dup; iconst_0; ...`, and the
    // stores used to repeat the creation at every index. They now fold into the
    // array the method returns; the bracket rule an indexed creation leaned on is
    // kept where the shape can still be built, in the generator's own tests.
    assert!(
        source.contains("return new int[] { 1, 2 };"),
        "the seeded array has to reach its reader with its elements:\n{source}"
    );
}

/// A call that passes an array has one operand, not one per `[`.
///
/// `Arrays.asList(values)` is compiled against `([Ljava/lang/Object;)`, and
/// counting the array's leading bracket as a parameter of its own made that call
/// look short by one argument. §8.7 answers a short call with an error, an error
/// fails the method, and a failed method publishes no body - so the fixture used
/// to reach javac only as `void asList(String values);` plus
/// `missing method body, or declare abstract` (JVMS 4.3.3, 6.5).
///
/// A varargs *parameter* is spelled with `...`, which the descriptor says only as
/// `[`, and an indexed array creation needs its own brackets: `new int[2][0]` is
/// an element of a two-dimensional array type, not an access (JLS 15.10).
#[test]
fn truth_array_arguments_count_as_one_operand() {
    let source = truth_sources("TruthArrayArgs");
    for expected in [
        "public static List<String> asList(String... values) {",
        "return Arrays.asList(values);",
        "return String.join(",
        "return rows(grid);",
        "return cells.length;",
    ] {
        assert!(
            source.contains(expected),
            "missing {expected:?}; recovered source was:\n{source}"
        );
    }
    assert!(
        !source.contains("missing method body") && !source.contains("asList(String values);"),
        "a body was thrown away over an operand count:\n{source}"
    );
    assert!(
        !source.contains("classveil:"),
        "an array argument still lost its body:\n{source}"
    );
    assert!(
        !source.contains("new CharSequence[3]["),
        "an indexed array creation was spelled without its own brackets:\n{source}"
    );
}

/// Phase 2 ratchet: a static call on another class keeps its owner, a static
/// call on the own class does not, and a `char` argument stays a character.
///
/// Dropping the owner left `currentTimeMillis()` - which compiles only if the
/// class happens to define that method, and here it does not. The character
/// needed two fixes: the AST had nowhere to put an owner, and the verifier type
/// of `char` is `int` (JVMS 2.3.6), so `append('\'')` and `append(39)` are
/// indistinguishable in the IR unless the constant pool's descriptor text is
/// carried through (§8.8, §8.9).
#[test]
fn truth_static_calls_keep_their_owner_and_char_types() {
    let source = truth_sources("TruthCallSite");
    for expected in [
        "System.currentTimeMillis()",
        "Integer.parseInt(text)",
        "Math.max(value, 0)",
        "String.valueOf(value)",
    ] {
        assert!(
            source.contains(expected),
            "missing {expected:?}; recovered source was:\n{source}"
        );
    }
    // Same-class calls are what Java wrote: unqualified.
    assert!(
        source.contains("return clamped(value) * 2;"),
        "a same-class static call must not gain a qualifier:\n{source}"
    );
    assert!(
        !source.contains("TruthCallSite.clamped"),
        "qualifying an own-class call is a lie about the source:\n{source}"
    );
    // Characters survive both spellings: a call argument and a folded
    // concatenation part.
    assert!(
        source.contains("append(']')"),
        "a char argument must render as a character literal:\n{source}"
    );
    assert!(
        source.contains("append('\\'')"),
        "the escaped quote must keep its escape:\n{source}"
    );
    assert!(
        source.contains("+ '}'"),
        "a folded concatenation part lost its character type:\n{source}"
    );
    assert!(
        !source.contains("append(39)") && !source.contains("+ 125"),
        "a character still rendered as its code point:\n{source}"
    );
}

/// Phase 4a ratchet: a boolean-valued diamond reads as Java booleans, not as the
/// ints the JVM stores, and a conditional whose arms are the two constants
/// collapses into its condition.
///
/// `iconst_0`/`iconst_1` have no boolean marker in the IR (JVMS 2.3.6 folds
/// boolean into int), so a folded diamond rendered `return text != null ? 0 : 1;`
/// - which does not compile - and `return 0;` inside a `boolean` method.
#[test]
fn truth_boolean_values_are_spelled_as_booleans() {
    let source = truth_sources("TruthConditionValues");
    assert!(
        source.contains("return text == null;"),
        "isNull must collapse to the comparison the source wrote:\n{source}"
    );
    assert!(
        source.contains("return text != null;"),
        "isPresent must collapse to the comparison the source wrote:\n{source}"
    );
    // The promise belongs to the `boolean` methods, and the fixture now also
    // holds a ternary an `int` context asked for, so the absence cannot be read
    // off the whole file: it is one check per method that returns a `boolean`.
    let mut checked = 0usize;
    let mut rest = source.as_str();
    while let Some(at) = rest.find("public static boolean ") {
        let body = &rest[at..];
        let end = body.find("\n    }").unwrap_or(body.len());
        let slice = &body[..end];
        checked += 1;
        assert!(
            !slice.contains("? 0 : 1") && !slice.contains("? 1 : 0"),
            "an int-shaped boolean survived:\n{slice}"
        );
        rest = &body[end..];
    }
    assert!(
        checked >= 5,
        "the fixture stopped exercising boolean-returning methods: {checked}"
    );
    let shapes = truth_sources("TruthTypeShapes");
    assert!(
        shapes.contains("return false;") && shapes.contains("return true;"),
        "a boolean method still returns 0/1:\n{shapes}"
    );
}

/// Phase 4c ratchet: a chain of branches that all merge into the same
/// `iconst_0`/`iconst_1` pair is one `&&`/`||` expression, and the branches it
/// explains are not statements any more.
///
/// javac compiles `a && b` to two conditional jumps into one shared constant
/// block, so the merge `Phi` has one arm per *chain*, not one per branch: the
/// existing diamond premise saw only the innermost test and either reported an
/// unrecovered value or returned `b` alone - which compiles and is silently
/// wrong. The empty `if (...) { } else { }` residue is the same fact seen from
/// the statement side: once a test is a value, the branch that tested it
/// carries nothing.
#[test]
fn truth_short_circuit_chains_fold_into_one_condition() {
    let source = truth_sources("TruthConditionValues");
    for expected in [
        "return primary && secondary;",
        "return text == null || text.isEmpty();",
        "return versionId != null && !versionId.equals(stableVersionId);",
        "return pending.isEmpty() || pending.size() >= limit;",
        // Condition position: the merge is a real block, not a constant pair.
        "if (tenant != null && !tenant.isEmpty()) {",
        "if (text == null || length <= 0) {",
        // A chain that follows other statements keeps them: only the absorbed
        // test blocks may not carry anything.
        "if (tag != null && !tag.isEmpty()) {",
        // An `ifne` header keeps the `!` the source wrote; dropping it inverts
        // the branch, which compiles and reads wrong.
        "if (!closed) {",
    ] {
        assert!(
            source.contains(expected),
            "missing {expected:?}; recovered source was:\n{source}"
        );
    }
    assert!(
        !source.contains("{  }") && !source.contains("{ }"),
        "a branch folded into a value is still emitted as a statement:\n{source}"
    );
}

/// Phase 4c soundness premise: absorbing a test block may not absorb a statement.
///
/// `drop` looks like an `&&` chain - both tests leave to the same block - but the
/// second block also calls `list.remove(item)` and throws the result away. A
/// value nobody reads is not a value nobody evaluated, and folding it away
/// prints a condition that compiles and removes nothing.
#[test]
fn truth_chain_folding_keeps_a_statement_that_discards_its_value() {
    let source = truth_sources("TruthConditionValues");
    assert!(
        source.contains("list.remove(item);"),
        "an absorbed test block deleted a statement:\n{source}"
    );
    assert!(
        !source.contains("list != null && list.isEmpty()"),
        "a chain folded over a block that carries a statement:\n{source}"
    );
}

/// A folded guard reads the local the source named, not the expression the SSA
/// pass stepped over.
///
/// `int left = permits.decrementAndGet(); return left >= 0;` compiles to a store
/// followed by a load the branch consumes, and copy-propagation replaces that
/// load with the call (JRX-M2-004 local frame, JRX-CORE-007 §12.1), so the branch
/// operand names an expression the source never wrote at that point. Spelling the
/// guard from it either states the call twice - source that compiles and takes a
/// second permit - or fails the purity premise and leaves the diamond as an empty
/// `if` plus an unrecovered merge.
#[test]
fn truth_a_folded_guard_reads_the_named_local() {
    let source = truth_sources("TruthConditionValues");
    assert!(
        source.contains("int left = permits.decrementAndGet();"),
        "the store lost its declaration:\n{source}"
    );
    assert!(
        source.contains("return left >= 0;"),
        "acquired must fold to the test the source named:\n{source}"
    );
    assert!(
        source.contains("return left >= 0 && right >= 0;"),
        "bothAcquired must fold both named tests into one chain:\n{source}"
    );
    let acquired = source
        .split("boolean acquired(")
        .nth(1)
        .and_then(|rest| rest.split("boolean bothAcquired(").next())
        .unwrap_or_default();
    assert!(
        acquired.matches("decrementAndGet()").count() <= 1,
        "one call was evaluated twice in the recovered source:\n{source}"
    );
}

/// §12.1 read with §9.6: a guard may fold through a call the source named, as
/// long as it reads the name.
///
/// `String[] parts = split(csv); record(parts); return parts.length == 16 ? 6 :
/// 4;` stores a call and reads it twice, so copy-propagation leaves the branch
/// operand standing on the call itself. The fold that inlines the call text runs
/// `split` a second time - source that compiles and does something else - while
/// the value already has a local name that no later write takes away.
#[test]
fn truth_a_folded_guard_reads_the_local_a_stored_call_was_named_in() {
    let source = truth_sources("TruthConditionValues");
    let family = source
        .split("int family(")
        .nth(1)
        .and_then(|rest| rest.split("boolean decoded(").next())
        .unwrap_or_default();
    assert!(
        !family.contains("classveil:"),
        "the ternary over a stored call stayed a merge placeholder:\n{source}"
    );
    assert!(
        family.contains("parts.length"),
        "the guard must read the local the call was named in:\n{family}"
    );
    assert_eq!(
        family.matches("split(").count(),
        1,
        "the fold evaluated the stored call a second time:\n{family}"
    );
}

/// §9.2 ratchet: a short-circuit chain folds even when the value it reads has
/// more than one reader, because the readers all print the local's name.
///
/// `parts != null && parts.length > 1` tests the stored call result twice, so
/// `use_count` is 2 and the "the fold moves the expression" argument no longer
/// applies on its own. The name is what does: the source bound the call to a
/// slot it writes once, so the fold writes `parts` twice and `split` once.
///
/// The count is taken over `decoded`'s own body. Cutting at the next method
/// declaration instead reached into `guarded`, which really does call `split`
/// once and made the ratchet count two for a reason unrelated to the fold.
#[test]
fn truth_a_condition_chain_folds_over_a_local_two_operands_read() {
    let source = truth_sources("TruthConditionValues");
    assert!(
        source.contains("return parts != null && parts.length > 1;"),
        "decoded must mint one `&&` header over the named local:\n{source}"
    );
    assert_eq!(
        source
            .split("boolean decoded(")
            .nth(1)
            .and_then(|rest| rest.split("\n    }").next())
            .unwrap_or_default()
            .matches("split(")
            .count(),
        1,
        "the folded chain evaluated the stored call a second time:\n{source}"
    );
}

/// §8.3 ratchet: a branch that tests a three-way comparison result carries the
/// source operator only as a pair of opcodes, and the reading has to be the one
/// that survives `NaN`.
///
/// `rate > limit ? 2 : 1` compiles to `dcmpl` + `ifle`: the jump target is the
/// `else` arm, so the branch's own edge reads `>`. `rate < limit ? 2 : 1` is
/// spelled with `dcmpg`, where `NaN` becomes `+1` and the same edge would state
/// `>=` - true for a `NaN` rate, which JLS 15.20.1 says is false. Only the other
/// edge of that branch is `NaN`-consistent, and taking it also swaps which arm
/// the merge names, so a fold that reads one edge for both spellings prints a
/// comparison that compiles and is wrong exactly where the JVM says it is.
#[test]
fn truth_a_three_way_comparison_spells_the_source_operator() {
    let source = truth_sources("TruthConditionValues");
    assert!(
        source.contains("return rate > limit ? 2 : 1;"),
        "overRate (dcmpl) must read the edge its branch jumps to:\n{source}"
    );
    assert!(
        source.contains("return rate < limit ? 2 : 1;"),
        "underRate (dcmpg) must read the edge it falls through to:\n{source}"
    );
    assert!(
        !source.contains("rate >= limit") && !source.contains("rate <= limit"),
        "a three-way comparison leaked its `NaN` ordering into the source:\n{source}"
    );
    // A long has no `NaN`, so the branch's own edge is enough and no arm swap
    // is owed: `expired` is the shape that must stay where it is.
    assert!(
        source.contains("return now - created > timeout;"),
        "expired (lcmp) must fold to the ordering the source wrote:\n{source}"
    );
}

/// §8.3 ratchet, statement position: an `if` header that tests a three-way
/// comparison result has to get its operator from the minted guard.
///
/// Nothing merges an `iconst_0`/`iconst_1` pair here, so no value-side fold runs,
/// and the comparison result is deliberately published as nothing - the operator
/// belongs to the branch. A premise that asks whether the branch operand
/// recovered therefore rejects the very shape the minted header exists to spell,
/// and the method rendered `if (/* unknown expression */)`, which does not parse.
/// Two tests that both leave to the same block then join as the `&&` the source
/// reads as, each carrying the operator its own variant encodes.
#[test]
fn truth_a_statement_test_over_a_comparison_gets_an_operator() {
    let source = truth_sources("TruthConditionValues");
    assert!(
        source.contains("if (total >= minimum && rate > threshold) {"),
        "trip must mint both comparison headers and join them:\n{source}"
    );
    assert!(
        !source.contains("total < minimum") && !source.contains("rate <= threshold"),
        "a minted header kept the relation its branch tests instead of the one it skips:\n{source}"
    );
}

/// Phase 5a ratchet: a member type is spelled the way Java writes it, and its
/// package is the slash-delimited one - never the enclosing class.
///
/// `split_binary_name` treated `$` as a package separator, so
/// `TruthTypeShapes$State` was reported as package `TruthTypeShapes` with simple
/// name `State`, and the emitted unit began with `package TruthTypeShapes;` - a
/// package that does not exist, for a class in the default package. Class
/// literals and descriptor-derived variable types also printed the raw binary
/// name. Only the slashes delimit a package (JVMS 4.2.1, 4.7).
#[test]
fn truth_member_types_are_spelled_in_source_form() {
    let shapes = truth_sources("TruthTypeShapes");
    assert!(
        !shapes.contains("TruthTypeShapes$State"),
        "a JVM binary name leaked into recovered source:\n{shapes}"
    );
    assert!(
        shapes.contains("TruthTypeShapes.State.class"),
        "the class literal must use the source name:\n{shapes}"
    );
    let state = truth_sources("TruthTypeShapes$State");
    assert!(
        !state.contains("package TruthTypeShapes;"),
        "the enclosing class must not be reported as a package:\n{state}"
    );
}

/// The `Signature` attribute is the only place a field's type arguments survive,
/// and here the argument names a member of the class being restored. The source
/// writes `AtomicReference<State>`: a member type is in scope inside its own
/// outermost class, so qualifying it claims a spelling the author never wrote
/// (JLS 6.5.5, §4.6).
#[test]
fn truth_a_generic_field_names_its_member_argument_simply() {
    let shapes = truth_sources("TruthTypeShapes");
    assert!(
        shapes.contains("AtomicReference<State>"),
        "the field's type argument lost its simple member spelling:\n{shapes}"
    );
    assert!(
        !shapes.contains("AtomicReference<TruthTypeShapes.State>"),
        "the type argument was over-qualified with the class being restored:\n{shapes}"
    );
}

/// A generic method states its parameter and result types only in the signature;
/// the erased descriptor reduces `V` to `Object` and `List<V>` to `List`. The
/// formal header already survives, so a body written against the variables must
/// not be handed erased types to compile against (§4.6, JLS 8.4.4).
#[test]
fn truth_a_generic_method_keeps_its_type_variables() {
    let shapes = truth_sources("TruthTypeShapes");
    assert!(
        shapes.contains("V pickFirst(List<V> values, V fallback)"),
        "the method signature's type variables were erased to Object/List:\n{shapes}"
    );
}

/// A nested class reaches the members of its enclosing class by simple name:
/// `Snapshot` declares `State state`, not `TruthTypeShapes.State state`. The
/// two are siblings under one outermost class, and the enclosing scope chain
/// puts `State` in reach without a qualifier (JLS 6.5.5).
#[test]
fn truth_a_nested_class_writes_a_sibling_member_by_simple_name() {
    let root = corpus_root().join("truth");
    let mut inputs = vec![RecoveryInput::ClassBytes(
        std::fs::read(root.join("TruthTypeShapes.class")).unwrap(),
    )];
    for member in [
        "TruthTypeShapes$State.class",
        "TruthTypeShapes$Snapshot.class",
    ] {
        inputs.push(RecoveryInput::ClassBytes(
            std::fs::read(root.join(member)).unwrap(),
        ));
    }
    let request = RecoveryRequest {
        request_id: classveil_engine::recovery::orchestration::RecoveryRequestId(
            "siblings".to_string(),
        ),
        inputs,
        scope: RecoveryScopeDescriptor::Class,
        options: RecoveryOptions::default(),
    };
    let result = recover_with_cancellation(&request, CancellationToken::new())
        .result
        .expect("a grouped recovery must publish a result");
    let shapes = first_source(&result).expect("a grouped recovery must emit source");
    let snapshot = shapes
        .split("class Snapshot")
        .nth(1)
        .and_then(|rest| rest.split("public enum State").next())
        .unwrap_or_default();
    assert!(
        snapshot.contains("State state"),
        "the nested class lost its sibling member's simple name:\n{snapshot}"
    );
    assert!(
        !snapshot.contains("TruthTypeShapes.State"),
        "a sibling member was over-qualified inside the same outermost class:\n{snapshot}"
    );
}

/// Phase 5d ratchet: a member type is declared inside the class that declares it.
///
/// `TruthTypeShapes$State.class` is a file of its own on disk, and recovering each
/// class file in isolation published it as a top-level `enum State` in a sibling
/// compilation unit. Java has no top-level type named `State` inside
/// `TruthTypeShapes`, so the outer class's own `State current()` became
/// `cannot find symbol`, and reading the export back gives a program that was
/// never written (JLS 7.6, 8.5, JVMS 4.7.3).
#[test]
fn truth_member_types_are_nested_in_their_outer_class() {
    let root = corpus_root().join("truth");
    let mut inputs = vec![RecoveryInput::ClassBytes(
        std::fs::read(root.join("TruthTypeShapes.class")).unwrap(),
    )];
    for member in [
        "TruthTypeShapes$State.class",
        "TruthTypeShapes$Snapshot.class",
    ] {
        inputs.push(RecoveryInput::ClassBytes(
            std::fs::read(root.join(member)).unwrap(),
        ));
    }
    let request = RecoveryRequest {
        request_id: classveil_engine::recovery::orchestration::RecoveryRequestId(
            "nesting".to_string(),
        ),
        inputs,
        scope: RecoveryScopeDescriptor::Class,
        options: RecoveryOptions::default(),
    };
    let result = recover_with_cancellation(&request, CancellationToken::new())
        .result
        .expect("a grouped recovery must publish a result");
    let files: Vec<String> = result
        .compilation_units
        .iter()
        .map(|unit| unit.file_name.clone())
        .collect();
    assert_eq!(
        files,
        ["TruthTypeShapes.java".to_string()],
        "both member types belong in the outer compilation unit"
    );
    let source = first_source(&result).expect("a grouped recovery must emit source");
    // Indentation is the visible half of ownership: a member declaration sits
    // inside the outer braces, which the generator only does for `nested_types`.
    assert!(
        source.contains("    enum State {") || source.contains("    public enum State {"),
        "the member enum was not rendered inside the outer class:\n{source}"
    );
    assert!(
        source.contains("    static class Snapshot {")
            || source.contains("    public static class Snapshot {"),
        "the member class was not rendered inside the outer class:\n{source}"
    );
    assert!(
        source.contains("public State current()"),
        "the outer class lost its use of the member type:\n{source}"
    );
    assert!(
        !source.contains("TruthTypeShapes$"),
        "a binary name leaked into the nested spelling:\n{source}"
    );
}

/// Phase 5b ratchet: an enum is rendered as an enum.
///
/// The recovered unit used to read
///
///     public final enum State extends Enum {
///         public static final State CLOSED;
///         private static final State[] $VALUES;
///         public static State[] values();
///         private State(String arg0, int arg1) { super(?, ?); }
///         static void <clinit>() { ... }
///
/// - `final` and `extends Enum` are implicit and illegal to write (JLS 8.9.1);
/// - the constants are fields marked ACC_ENUM and belong in the body header;
/// - `$VALUES` and `$values()` carry ACC_SYNTHETIC, so no source declared them;
/// - `values()`/`valueOf(String)` are implicit per JLS 8.9.3 (methods have no
///   ACC_MANDATED bit, so their exact descriptor is the evidence);
/// - `<clinit>` is the compiler's bootstrap, and `static void <clinit>()` is not
///   even a Java method name;
/// - the constructor's leading `(String name, int ordinal)` pair and its
///   `super(name, ordinal)` call are both added by javac (JLS 8.9.2, 8.9.3).
#[test]
fn truth_enum_renders_as_an_enum() {
    let source = truth_sources("TruthTypeShapes$State");
    assert!(
        source.contains("public enum State {") && source.contains("CLOSED, OPEN, HALF_OPEN;"),
        "the constants must open the enum body:\n{source}"
    );
    for forbidden in [
        "final enum",
        "extends Enum",
        "$VALUES",
        "values();",
        "valueOf(",
        "<clinit>",
        "super(",
        "arg0",
    ] {
        assert!(
            !source.contains(forbidden),
            "an enum still carried {forbidden:?}:\n{source}"
        );
    }
}

/// Phase 5c ratchet: generic declarations survive erasure.
///
/// The descriptor of `AtomicReference<State> state` is
/// `Ljava/util/concurrent/atomic/AtomicReference;` - the type argument exists
/// only in the `Signature` attribute - and ACC_VARARGS marks a `T...` formal that
/// the descriptor shows only as an array. Neither was read: fields lost their
/// arguments, a varargs parameter rendered as `String[]`, and a generic class or
/// method printed no type parameter list at all, which turns a body that uses a
/// bound into a compile error (§4.6, §5.5, JLS 8.1.4, 8.4.1, 8.9.9).
#[test]
fn truth_generics_survive_erasure() {
    let source = truth_sources("TruthTypeShapes");
    for expected in [
        "public class TruthTypeShapes<T extends Comparable<T>> {",
        "private final List<String> notes;",
        "String... rest",
        "public static <V> V pickFirst(List<V> values, V fallback)",
    ] {
        assert!(
            source.contains(expected),
            "missing {expected:?}; recovered source was:\n{source}"
        );
    }
    assert!(
        !source.contains("String[] rest"),
        "a varargs formal still rendered as an array:\n{source}"
    );
}

/// Phase 5d ratchet: a published file imports the types it names.
///
/// Every assertion above reads bodies, so an output that spelled `List`,
/// `AtomicReference` and `LoggerFactory` as bare simple names still looked
/// finished here while `javac` called each of them an unknown symbol: the export
/// was a readable note about the class rather than a compilable file. The
/// qualified names come out of three places the class file records them
/// differently - a field or parameter descriptor, the owner of a static call, and
/// a generic `Signature` whose rendered text has already dropped the package - so
/// one fixture per route is pinned here, and the expectation is the import list of
/// the source that was compiled (§8, JRX-M4-009 P2-P4).
#[test]
fn truth_source_carries_its_own_imports() {
    let cases: [(&str, &[&str]); 4] = [
        (
            "TruthNaming",
            &["import java.util.ArrayList;", "import java.util.List;"],
        ),
        (
            "TruthConditionValues",
            &[
                "import java.util.List;",
                "import java.util.concurrent.atomic.AtomicInteger;",
            ],
        ),
        (
            "TruthArrayArgs",
            &["import java.util.Arrays;", "import java.util.List;"],
        ),
        (
            "TruthTypeShapes",
            &[
                "import java.util.ArrayList;",
                "import java.util.List;",
                "import java.util.concurrent.atomic.AtomicReference;",
            ],
        ),
    ];
    for (class, expected) in cases {
        let source = truth_sources(class);
        for line in expected {
            assert!(
                source.contains(line),
                "{class}: the file names the type but never imports `{line}`:\n{source}"
            );
        }
    }
}

/// The other half of the promise: an `import` that is not legal Java, or that the
/// class file never earned, is worse than a missing one, because it claims a
/// structure the author's source did not have. These hold for every unit of every
/// truth fixture, including the ones that correctly publish no import at all.
#[test]
fn truth_imports_are_legal_and_ordered() {
    for class in [
        "TruthNaming",
        "TruthConditionValues",
        "TruthCallSite",
        "TruthTypeShapes",
        "TruthTypeShapes$State",
        "TruthTypeShapes$Snapshot",
        "TruthArrays",
        "TruthArrayArgs",
        "TruthStaticBlock",
        "TruthSwitch",
    ] {
        // A member type is a separate class file, and its own unit has to carry
        // what *it* names rather than inherit the outer class's plan (§8).
        for (index, unit) in truth_units(class).into_iter().enumerate() {
            let lines: Vec<&str> = unit.lines().map(str::trim).collect();
            let declares_type = |line: &str| {
                !line.starts_with("//")
                    && line
                        .split_whitespace()
                        .any(|token| matches!(token, "class" | "interface" | "enum" | "record"))
            };
            let declared = lines
                .iter()
                .position(|line| declares_type(line))
                .unwrap_or_else(|| panic!("{class} unit {index}: no type declaration:\n{unit}"));
            let mut imports: Vec<&str> = Vec::new();
            for (number, line) in lines.iter().enumerate() {
                let name = match line.strip_prefix("import ") {
                    Some(rest) => rest.trim_end_matches(';').trim(),
                    None => continue,
                };
                assert!(
                    number < declared,
                    "{class} unit {index}: `{line}` sits below the declaration, which is not Java:\n{unit}"
                );
                assert!(
                    name.contains('.'),
                    "{class} unit {index}: `{line}` imports a class of the default package, which cannot be imported at all"
                );
                assert!(
                    !name.contains('$'),
                    "{class} unit {index}: `{line}` imports a member type by its binary name; the importable name is the outermost class (§4.2.1)"
                );
                assert!(
                    !name.starts_with("java.lang."),
                    "{class} unit {index}: `{line}` is imported although java.lang is in scope by default"
                );
                imports.push(line);
            }
            let mut sorted = imports.clone();
            sorted.sort();
            assert_eq!(
                imports, sorted,
                "{class} unit {index}: imports must be emitted in a deterministic order:\n{unit}"
            );
            for pair in imports.windows(2) {
                assert_ne!(
                    pair[0], pair[1],
                    "{class} unit {index}: an import line was written twice"
                );
            }
        }
    }
}

/// Phase 3 ratchet: a well-formed class must never report `Failed`.
///
/// `JRX-M4-012` allows a hard failure only for genuinely malformed input. It used
/// to fail on `TruthNaming`, where the folded builder chain published one
/// concatenation under five statements (`CV-RCV-INT-001`, "would evaluate it
/// twice"), and on `TruthArrays.filled`, where an array store target hid the
/// `newarray` effect its own operand declared. Both escalated a readable, partly
/// recovered method to a hard failure and deleted its body, which is the worst
/// outcome a decompiler can produce silently.
#[test]
fn truth_well_formed_input_never_hard_fails() {
    for class in [
        "TruthNaming",
        "TruthConditionValues",
        "TruthCallSite",
        "TruthTypeShapes",
    ] {
        let path = corpus_root().join("truth").join(format!("{class}.class"));
        let outcome = recover_bytes(std::fs::read(&path).unwrap());
        assert!(
            !matches!(outcome.status, RecoveryStatus::Failed),
            "{class}: well-formed input must degrade, not fail: {:?}",
            outcome.diagnostics
        );
    }
}

/// §10.3 ratchet: a node the recovery adds is a parent like any other, so it
/// owes the parenthesis record for the operands it spells around.
///
/// `added_node` publishes a guard, a store target and the literal a branch opcode
/// implies, and it originally did so without the record the normal publish path
/// writes, so a minted chain whose operand the recovery never shaped (`unknown ==
/// null`) asked the validator for a pair nobody had written down. The answer was
/// `CV-RCV-INT-001`, and a failed integrity check deletes the whole method body -
/// the worst thing a decompiler can do to a method it had mostly recovered. On
/// the real jar that cost `HmmpPushFrameDispatcher.handleConfigChanged` and
/// `handleShutdownPrepare`. No truth class carries an unshaped branch operand
/// today, so this locks the invariant rather than a reproduced failure: no
/// published unit of any truth class may end with a missing parenthesis record.
#[test]
fn truth_no_published_node_lacks_its_parenthesis_record() {
    for file in class_files("truth") {
        let bytes = std::fs::read(&file)
            .unwrap_or_else(|error| panic!("truth fixture {file:?} unreadable: {error}"));
        let outcome = recover_bytes(bytes);
        let missing: Vec<&str> = outcome
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.message.contains("does not record them"))
            .map(|diagnostic| diagnostic.message.as_str())
            .collect();
        assert!(
            missing.is_empty(),
            "{file:?}: a published node needed parentheses nobody recorded: {missing:?}"
        );
    }
}

/// Phase 4b ratchet: a boolean value whose guard reads a field must still fold.
///
/// `chain_is_pure` treated every `IrOperation::Field` as an effect, so a guard
/// like `tenant == null` could never enter a diamond fold and the method lost
/// its return value entirely. §7.5 rows 4-6 mark a field read as
/// shared-and-possibly-throwing to forbid *duplication*, not to claim it executes
/// user code; a read of a field runs no code (JVMS 6.5 getfield/getstatic). The
/// fold is now allowed, and the synthesized guard inherits its operand's
/// summary so the integrity checker never sees a pure node over an impure one.
#[test]
fn truth_field_guard_values_still_fold() {
    let source = truth_sources("TruthNaming");
    assert!(
        source.contains("return tenant == null;"),
        "a field-read guard lost its boolean value:\n{source}"
    );
    assert!(
        !source.contains("? 0 : 1") && !source.contains("return 0;"),
        "an int-shaped boolean came back:\n{source}"
    );
}

/// Phase 4b follow-up ratchet: a guard that compares against zero keeps its
/// comparison when it is folded into a value.
///
/// `guard_condition` only spelled an `iflt/ifge/ifgt/ifle` branch as a relation
/// against zero when `boolean_evidence` proved the operand was not a `boolean`,
/// and that proof was reported as missing for any field read or call. It is not
/// missing: only the *verification type* collapses `boolean` into `int` (JVMS
/// 2.3.6), while the constant pool descriptor keeps `Z` distinct from `I` (JVMS
/// 4.3.2). `FieldAccess` now carries that descriptor, as `MethodInvocation`
/// already did, so the evidence is decided rather than deferred.
///
/// Before this, `return limit > 0;` printed `if (this.limit)` plus an unrecovered
/// return - a truth test on an `int`, which does not compile.
#[test]
fn truth_zero_guard_values_keep_their_comparison() {
    let source = truth_sources("TruthNaming");
    assert!(
        source.contains("return limit > 0;"),
        "a zero guard folded into a value lost its comparison:\n{source}"
    );
    assert!(
        !source.contains("if (limit)"),
        "an int was tested for truthiness:\n{source}"
    );
}

/// javac collects the static field initializers into `<clinit>` (JLS 8.7). The
/// real jar emitted `static void <clinit>() { log = LoggerFactory.getLogger(..); }`
/// That is a name no source can contain, and the javac error it caused cascaded
/// over every member after it. When the method holds nothing but assignments to this
/// class's own static fields, each one is the declaration's initializer.
#[test]
fn truth_static_initializers_fold_back_onto_their_fields() {
    let source = truth_sources("TruthStaticInit");
    assert!(
        source.contains(
            "private static final String prefix = System.getProperty(\"cv.key\") + \":\";"
        ),
        "a static field initializer stayed in <clinit>:\n{source}"
    );
    assert!(
        source.contains("private static int created = 16;"),
        "a ConstantValue-backed initializer changed:\n{source}"
    );
    assert!(
        !source.contains("<clinit>"),
        "a <clinit> name leaked:\n{source}"
    );
    // A static block has no declaration to fold onto, so it stays a block -
    // spelled as one, never as a method.
    let block = truth_sources("TruthStaticBlock");
    assert!(
        block.contains("static {") && block.contains("reset();"),
        "a real static block was lost:\n{block}"
    );
    assert!(
        !block.contains("<clinit>"),
        "a <clinit> name leaked:\n{block}"
    );
}

/// javac copies every instance variable initializer into each constructor that
/// does not delegate to another, ahead of that constructor's own statements
/// (JLS 8.7, JVMS 2.9.2). The recovered class therefore states a bare field and
/// shows the assignment in the body - `this.tags = new HashMap();` where the
/// source wrote it onto the declaration.
///
/// The copy has the same shape as a statement the author spelled, so the shape
/// decides nothing. The `LineNumberTable` does: javac attributes a copied store
/// to the line of the declaration, which precedes the constructor's first
/// statement, while a store written in the body carries its own line (JRX-M4-011
/// §6.5: 字段声明与初始化表达式的对应必须有明确证据).
#[test]
fn truth_an_instance_initializer_the_compiler_copied_returns_to_its_declaration() {
    let source = truth_sources("TruthFieldInit");
    let init = source
        .split("TruthFieldInit(String name)")
        .nth(1)
        .and_then(|rest| rest.split("TruthFieldInit(boolean").next())
        .unwrap_or_default();

    assert!(
        source.contains("private final Map<String, String> tags = new HashMap"),
        "the copy of an initializer never reached its declaration:\n{source}"
    );
    assert!(
        source.contains("private int retries = 3;"),
        "a copied initializer sharing its field with a later body write did not reach the declaration:\n{source}"
    );
    assert!(
        init.contains("this.retries = 9;"),
        "the statement the constructor does state folded away with the copy:\n{init}"
    );
    assert!(
        !init.contains("this.tags") && !init.contains("this.retries = 3"),
        "the constructor still states what its declaration now does:\n{init}"
    );
    assert!(
        !source.contains("this.retries = 3;"),
        "a copied initializer was left in the body as well as the declaration:\n{source}"
    );
}

/// `this.quiet = true` opens its constructor exactly as a copied initializer
/// opens the others - same shape, same position, no parameter in it - and both
/// of the class's copying constructors state it, so nothing but the line says
/// which it was. The `LineNumberTable` does: this store carries the body's own
/// line, a copied one carries the declaration's, which precedes the constructor.
/// Reading the twin as a copy would publish a field initializer no source
/// contains, and one value for a field the two constructors fill differently
/// (JLS 8.7, JRX-M4-011 §6.5).
#[test]
fn truth_an_assignment_the_author_spelled_stays_in_the_constructor() {
    let source = truth_sources("TruthFieldInit");
    let spelled = source
        .split("TruthFieldInit(boolean quiet)")
        .nth(1)
        .and_then(|rest| rest.split("TruthFieldInit()").next())
        .unwrap_or_default();

    assert!(
        spelled.contains("this.quiet = true;"),
        "a statement the constructor states was read as a copied initializer:\n{spelled}"
    );
    assert!(
        source.contains("private boolean quiet;"),
        "a write both constructors state was folded into one declaration:\n{source}"
    );
    assert!(
        !source.contains("boolean quiet = "),
        "an author's assignment became a declaration nobody wrote:\n{source}"
    );
    // `TruthCallSite` states the same shape as its only constructor's body, and
    // an earlier round's finding stays the guard: the store carries line 22 of a
    // constructor opening on line 21.
    let call = truth_sources("TruthCallSite");
    assert!(
        !call.contains("long createdAt = "),
        "a constructor's own statement was hoisted onto the field:\n{call}"
    );
}

/// A `lookupswitch` over a parameter (JLS 14.11). The structure stage found the
/// switch but the orchestration never published its case groups, so every arm
/// rendered as `default: break;` and the selector as unknown - three real
/// methods of the user's jar lost their bodies that way.
#[test]
fn truth_switch_keeps_its_selector_labels_and_case_bodies() {
    let source = truth_sources("TruthSwitch");
    assert!(
        source.contains("switch (code) {"),
        "the switch selector was not recovered:\n{source}"
    );
    for (label, body) in [
        ("case 403:", "return \"denied\";"),
        ("case 503:", "return \"unavailable\";"),
        ("default:", "return \"unknown\";"),
    ] {
        let arm = format!("{label}\n                {body}");
        assert!(source.contains(&arm), "missing `{arm}` in:\n{source}");
    }
    assert!(
        !source.contains("default: break;"),
        "a case body was lost:\n{source}"
    );
}

/// A `tableswitch` with a shared label group and `break`-terminated arms.
#[test]
fn truth_dense_switch_keeps_shared_labels_and_breaks() {
    let source = truth_sources("TruthSwitchDense");
    assert!(
        source.contains("switch (kind) {"),
        "the switch selector was not recovered:\n{source}"
    );
    assert!(
        source.contains("case 2: case 3:"),
        "a shared label group was split:\n{source}"
    );
    assert!(
        source.matches("break;").count() == 2,
        "the arms' breaks were lost:\n{source}"
    );
}

/// Phase 4 ratchet: an IR operation whose value was folded into another
/// value's node opens no statement of its own.
///
/// javac spells `tenant + separator + limit` as `new StringBuilder()`, three
/// `append` calls and a `toString` - six SSA values that JRX-M4-003 §13.1
/// folds into one concatenation. The fold gives the six values the *same* node
/// id, and statement recovery published that anchor once per bytecode operation
/// it explained, so §7.5's "one expression, one owner" check reported
/// `CV-RCV-INT-001` five times, escalated the method to `Failed` and the body
/// vanished: the export read `public String describe(String separator);` - a
/// concrete class declaring an abstract-looking method, which does not compile
/// and which no placeholder comment ever marks.
#[test]
fn truth_folded_operations_open_one_statement() {
    let source = truth_sources("TruthNaming");
    assert!(
        source.contains("String key = tenant + separator + limit;"),
        "the folded concatenation lost the one statement it should spell:\n{source}"
    );
    assert!(
        source.matches("tenant + separator + limit").count() == 1,
        "one concatenation was spelled once per bytecode operation it explains:\n{source}"
    );
    assert!(
        !source.contains("describe(String separator);"),
        "a duplicate publication dropped the whole method body:\n{source}"
    );
}

/// §9.5's boundary read against the source it describes: a named local whose
/// initializer is a merge still gets its declaration, because the merge is a `?:`
/// the author wrote.
///
/// `int value = ready ? 1 : 2;` stores an SSA phi - the two branch arms join at
/// that store - and the rule that forbids spelling a phi as a declaration pushed
/// the statement onto the `Deferred` path, which renders the bare assignment
/// `value = ...;` for a name no statement ever declared. The rule is about a
/// *bare* phi: once the expression stage has recovered a printable ternary, the
/// store opens the scope exactly as the source did.
///
/// `ternaryArrayLocal` shows what the repeat cost. A merge with no declaration
/// re-inlines its initializer at every read, so the recovered source called
/// `content.getBytes()` three times where the author called it once.
#[test]
fn truth_a_local_opened_by_a_printable_merge_keeps_its_declaration() {
    let source = truth_sources("TruthDeclarationScope");

    let ternary = source
        .split("int ternaryLocal(")
        .nth(1)
        .and_then(|rest| rest.split("byte[] ternaryArrayLocal(").next())
        .unwrap_or_default();
    assert!(
        ternary.contains("int value = "),
        "the store that opened a named local rendered as a bare assignment:\n{source}"
    );
    assert!(
        ternary.contains("return value * 3;"),
        "the read repeated the merge instead of naming the local:\n{ternary}"
    );

    let array = source
        .split("byte[] ternaryArrayLocal(")
        .nth(1)
        .and_then(|rest| rest.split("int copyEntries(").next())
        .unwrap_or_default();
    assert!(
        array.contains("byte[] encoded = "),
        "the store that opened a named local rendered as a bare assignment:\n{source}"
    );
    assert!(
        array.contains("return encoded;"),
        "the read repeated the merge instead of naming the local:\n{array}"
    );
    assert_eq!(
        array.matches("getBytes(").count(),
        1,
        "a stored call was re-inlined at every read:\n{array}"
    );

    let chain = source
        .split("boolean chainLocal(")
        .nth(1)
        .and_then(|rest| rest.split("int assemble()").next())
        .unwrap_or_default();
    assert!(
        chain.contains("boolean present = "),
        "the `&&` chain that opened a named local rendered as a bare assignment:\n{source}"
    );
    assert!(
        chain.contains("return present;"),
        "the read repeated the chain instead of naming the local:\n{chain}"
    );
    assert_eq!(
        chain.matches("isEmpty(").count(),
        1,
        "a stored short-circuit test was re-inlined at every read:\n{chain}"
    );
}

/// §8.3 read the branch operand's producer to decide whether `ifeq`/`ifne` mean
/// `!flag` or `x == 0`, and every numeric producer it knew about was an
/// `Algebraic` operation. `arraylength` is not one: the lifting files it under
/// `Array { kind: Length }` (JVMS 6.5), so the evidence came back `Unknown`, the
/// guard was abandoned, and the source printed the bare int the JVM tests.
///
/// `if (encoded.length == 0)` therefore arrived as `if (encoded.length)`, which
/// is not Java (`int cannot be converted to boolean`).
#[test]
fn truth_an_array_length_test_against_zero_keeps_its_comparison() {
    let source = truth_sources("TruthDeclarationScope");
    let array = source
        .split("byte[] ternaryArrayLocal(")
        .nth(1)
        .and_then(|rest| rest.split("int copyEntries(").next())
        .unwrap_or_default();

    assert!(
        array.contains("if (encoded.length == 0) {"),
        "the branch on an `arraylength` result lost its comparison against zero:\n{array}"
    );
    assert!(
        !array.contains("if (encoded.length)"),
        "an int reached the source where a condition belongs:\n{array}"
    );
}

/// §9.3 was asking about the wrong subject: it collected the accesses of a
/// *slot*, but javac hands a slot to the next local as soon as the first one's
/// scope ends (JLS 6.4), so the later lifetime's blocks were never the first
/// write's to dominate.
///
/// `copyEntries` binds the enhanced `for`'s iterator in a slot the array below it
/// reuses. Read as slot accesses, the store at the loop header failed dominance,
/// the plan answered "the declaration belongs in a wider scope" and published no
/// declaration at all - leaving `local2 = ...iterator();` plus a loop test and a
/// `next()` that each re-evaluated `metadata.entrySet().iterator()`.
///
/// Asked of the *value* the store defines, every use sits in a block the store
/// dominates, and the declaration lands where the source had it.
///
/// Once the fold retires the iterator the reading moves one level earlier: the
/// loop header has to carry the collection the source walked, stated once, with
/// nothing left of the traversal the compiler spelled out.
#[test]
fn truth_a_slot_reused_by_a_later_local_still_declares_the_first_one() {
    let source = truth_sources("TruthDeclarationScope");
    let body = source
        .split("int copyEntries(")
        .nth(1)
        .and_then(|rest| rest.split("boolean chainLocal(").next())
        .unwrap_or_default();

    assert!(
        body.contains("for (Map.Entry<String, String> entry : metadata.entrySet())"),
        "the value the loop header reads was never carried into it:\n{body}"
    );
    assert_eq!(
        body.matches("entrySet()").count(),
        1,
        "the collection was re-evaluated at every read instead of named:\n{body}"
    );
    assert!(
        !body.contains(".iterator(") && !body.contains("hasNext("),
        "the compiler's iterator outlived the fold:\n{body}"
    );
}

/// javac writes `new Object[] {metadata, copied}` as an allocation, one
/// `dup`/`iconst_k`/`aastore` triple per element, and the `astore` that names the
/// reference only at the end (JVMS 6.5, JLS 10.6). A scope opens at the store, so
/// the two element writes were published *above* the declaration of the array
/// they write into - `replay[0] = metadata;` before `Object[] replay = ...;`,
/// which is a `cannot find symbol` rather than a fidelity loss.
///
/// Read back, the triples are the element list the author wrote, so the creation
/// carries them and the statements disappear.
#[test]
fn truth_an_array_initializer_folds_its_seed_stores() {
    let source = truth_sources("TruthDeclarationScope");
    let body = source
        .split("int copyEntries(")
        .nth(1)
        .and_then(|rest| rest.split("boolean chainLocal(").next())
        .unwrap_or_default();

    assert!(
        body.contains("Object[] replay = new Object[] { metadata, copied };"),
        "the seed stores were not folded into the creation they initialize:\n{body}"
    );
    assert!(
        !body.contains("replay["),
        "a folded seed still spelled its element write:\n{body}"
    );
}

/// `javac` hands one slot to the next variable as soon as the first one's scope
/// ends (JLS 6.4), and the temporaries of a desugared `for (T x : arr)` - the
/// array, its length, its counter - sit in slots no
/// <em>`LocalVariableTable`</em> row mentions. Two loops over the same array,
/// with a local declared between them, therefore put the second loop's array in
/// the slot that held the first loop's `int` length.
///
/// Spelling every anonymous lifetime `local{slot}` left that store no name to
/// declare: `local2 = tables` assigned to an `int` local, which is source javac
/// rejects - `byte[][] cannot be converted to int`, what
/// DefaultHmmpConfigService's `assembleChunks` cost.
///
/// Numbering the lifetimes instead gives the second loop a variable of its own,
/// and the reads inside it name that one rather than reading the field again.
///
/// The fold of JLS 14.14.2 now retires those three temporaries, so what this level
/// can still read is the loop they were numbered for: two folds, each naming the
/// array the source iterated, and no temporary left standing.
#[test]
fn truth_a_slot_two_loops_share_declares_each_lifetime_once() {
    let source = truth_sources("TruthDeclarationScope");
    let body = source
        .split("int assemble()")
        .nth(1)
        .and_then(|rest| rest.split("int assembleInto(").next())
        .unwrap_or_default();

    assert!(
        body.contains("for (byte[] row : tables)"),
        "the first loop did not fold onto the array it walks:\n{body}"
    );
    assert!(
        body.contains("for (byte[] row_2 : tables)"),
        "the second lifetime of the reused slot did not reach a loop of its own:\n{body}"
    );
    assert!(
        !body.contains("local"),
        "an indexing temporary survived the fold:\n{body}"
    );
}

/// A loop temporary fed by a *parameter* instead of a field broke in two other
/// places, both of which read the wrong subject.
///
/// The declared type came from the operand stack, where a `byte[][]` local is an
/// `int[][]` (JVMS 2.3.6) - the debug row of the parameter is the only place
/// `[[B` survives, and a temporary copying that parameter has to be declared from
/// it.
///
/// The declaration itself was then suppressed for the second lifetime: asked
/// whether the write dominates the uses of *the value it stores*, the answer
/// covered every loop that reads the parameter, none of which belong to the
/// variable being opened - so §9.3 concluded the scope had to be wider and
/// published nothing, leaving `local2_2 = chunks;` assigned to a name nothing
/// declared (`cannot find symbol`).
///
/// The fold of JLS 14.14.2 retires those temporaries, so the type evidence this
/// level can still show is the element the loop header declares.
#[test]
fn truth_a_slot_lifetime_fed_by_a_parameter_declares_its_own_type() {
    let source = truth_sources("TruthDeclarationScope");
    let body = source
        .split("int assembleInto(")
        .nth(1)
        .and_then(|rest| rest.split("int rewritten(").next())
        .unwrap_or_default();

    assert!(
        body.contains("for (byte[] row : chunks)"),
        "a loop over a parameter array read its element type off the operand \
         stack instead of the debug row:\n{body}"
    );
    assert!(
        !body.contains("int[][]") && !body.contains("int[] row"),
        "the verification type of a `byte[][]` local leaked into the source:\n{body}"
    );
    assert!(
        !body.contains("local"),
        "a temporary of an unnumbered lifetime survived the fold:\n{body}"
    );
}

/// A comparison the source <em>stored</em> instead of returned reaches the
/// decompiler as a branch diamond over `iconst_1`/`iconst_0`. That merge is how
/// the JVM materialises a test used as a value, so the declaration has to read
/// back as the test: `now - created <= timeout ? 0 : 1` is not a conversion Java
/// writes at a `boolean` local, and javac says so - the shape cost
/// DefaultHmmpConfigService's chunk-assembly eviction a
/// `int cannot be converted to boolean`.
#[test]
fn truth_a_stored_comparison_spells_the_test_and_not_a_ternary() {
    let source = truth_sources("TruthConditionValues");
    let body = source
        .split("boolean evict(")
        .nth(1)
        .and_then(|rest| rest.split("int mark(").next())
        .unwrap_or_default();

    assert!(
        body.contains("boolean stale = now - created > timeout;"),
        "the stored test must read as the comparison the source wrote:\n{body}"
    );
    assert!(
        !body.contains("? 0 : 1") && !body.contains("? 1 : 0"),
        "a merge of the two boolean constants is the test, not a ternary:\n{body}"
    );
    assert!(
        body.contains("if (stale) {") && body.contains("return stale;"),
        "the reads of the stored test must keep its name:\n{body}"
    );
}

/// The premise the collapse above needs is the type of the local that receives
/// the merge, because `iconst_1` is how both `true` and `1` reach the stack (JVMS
/// 2.3.6). An `int` local carries no such promise, and neither does a value
/// handed straight to a call: there the author did write `? 1 : 0`, and printing
/// the bare test hands a `boolean` to a place Java wants an `int` - which is what
/// `new AdminDeleteTenantRequest(tenant, force ? 1 : 0)` in
/// DefaultHmmpAdminService would have lost.
#[test]
fn truth_a_ternary_an_int_context_asked_for_keeps_its_arms() {
    let source = truth_sources("TruthConditionValues");
    let marked = source
        .split("int mark(")
        .nth(1)
        .and_then(|rest| rest.split("int penalty(").next())
        .unwrap_or_default();
    let penalty = source
        .split("int penalty(")
        .nth(1)
        .and_then(|rest| rest.split("boolean trip(").next())
        .unwrap_or_default();

    assert!(
        marked.contains("int flag = ") && marked.contains("? 1 : 0"),
        "an int local must keep the ternary the source wrote:\n{marked}"
    );
    assert!(
        penalty.contains("new String[") && penalty.contains("? 0 : 1"),
        "a merge no boolean local receives must keep its ternary:\n{penalty}"
    );
}

/// The arm of a diamond is read back the same way its guard is: copy-propagation
/// hands the merge the definition a store wrote, and the arm block holds the
/// `aload` the source actually made. Spelling the arm from the definition repeats
/// the call the statement already ran - `LOOKUP.get(key)` twice asks the map
/// twice - and leaves the merge unspelled, which is the
/// `if (cached != null) { } else { load(key); } return /* unknown */;` shape
/// DefaultHmmpConfigService's three `return cached != null ? cached :
/// loadFromSnapshot(key);` sites cost.
#[test]
fn truth_a_merge_arm_named_by_its_local_read_folds_into_one_ternary() {
    let source = truth_sources("TruthConditionValues");
    let body = source
        .split("String cachedOrSnapshot(")
        .nth(1)
        .and_then(|rest| rest.split("String cachedInside(").next())
        .unwrap_or_default();

    assert!(
        body.contains("? load(key) : cached") || body.contains("? cached : load(key)"),
        "the diamond has to fold into the ternary the source wrote:\n{body}"
    );
    assert!(
        !body.contains("classveil:"),
        "a folded diamond leaves no placeholder behind:\n{body}"
    );
    assert!(
        !body.contains("if (cached"),
        "the absorbed branch must not survive as an empty header:\n{body}"
    );
    assert_eq!(
        body.matches("LOOKUP.get(").count(),
        1,
        "the stored call belongs to the declaration, not to both it and the arm:\n{body}"
    );
}

/// The same arm inside a branch, where the diamond is not the whole method body.
/// Nothing about the fold changes with the depth, and a premise that only rescues
/// the top-level shape would leave the nested one unspelled.
#[test]
fn truth_a_nested_diamond_arm_also_reads_the_local_the_source_named() {
    let source = truth_sources("TruthConditionValues");
    let body = source
        .split("String cachedInside(")
        .nth(1)
        .and_then(|rest| rest.split("String load(").next())
        .unwrap_or_default();

    assert!(
        body.contains("? load(key) : cached") || body.contains("? cached : load(key)"),
        "the ternary inside the branch must fold as the top-level one does:\n{body}"
    );
    assert!(
        !body.contains("classveil:"),
        "a folded diamond leaves no placeholder behind:\n{body}"
    );
    assert_eq!(
        body.matches("LOOKUP.get(").count(),
        1,
        "one lookup in the source is one lookup in the recovered method:\n{body}"
    );
}

/// A branch whose arm leaves on some paths only still has a continuation.
///
/// `if (list != null) { list.remove(item); if (list.isEmpty()) return true; }
/// return false;` - the arm returns early on one edge and falls through to the
/// block the branch skipped on the other, so that block is reached by both edges
/// and follows the `if`. Reading the join as the post-dominator of the branch
/// alone misses it (the early `return` breaks post-dominance, leaving only the
/// end of the method) and puts the shared block in an `else` arm, which is a body
/// that cannot return on the path the source ran it from - `missing return
/// statement`, and where the method has another error in it javac reports only
/// that one, so the shape hides behind the file's other findings.
///
/// A `&&`/`||` chain head is the exception the rule may not cross: the chain
/// carries one condition spelled for the edge its walk reached first, not for the
/// head's own fall-through (§9.1, §8.6), so moving that join prints the body
/// under the reading the guard skips.
#[test]
fn truth_a_branch_that_returns_on_one_path_keeps_its_continuation() {
    let source = truth_sources("TruthConditionValues");
    let drop = squash(
        source
            .split("boolean drop(")
            .nth(1)
            .and_then(|rest| rest.split("boolean acquired(").next())
            .unwrap_or_default(),
    );

    assert!(
        !drop.contains("else"),
        "the block both edges of the branch reach is not an `else` arm:\n{drop}"
    );
    assert!(
        drop.contains(
            "if (list != null) { list.remove(item); if (list.isEmpty()) { return true; } }"
        ),
        "the guarded `if` has to close before the continuation it falls through to:\n{drop}"
    );

    let skip = squash(
        source
            .split("boolean skip(")
            .nth(1)
            .and_then(|rest| rest.split("int drain(").next())
            .unwrap_or_default(),
    );
    assert!(
        skip.contains("if (text == null || length <= 0) { return true; }"),
        "a chain head's body may not be swapped with the path its own guard takes:\n{skip}"
    );
}

/// A widening the operands owe has to stay a cast, and one the context supplies
/// has to stay unwritten.
///
/// §9.4 prefers omitting a conversion Java performs implicitly, and the
/// recovery did so for every `i2d`/`l2d`/`i2l` it met. That is right where the
/// surrounding expression asks for the wider type on its own - `(long) count +
/// rest` is `count + rest`, because binary numeric promotion widens `count` the
/// moment `rest` appears as a `long` (JLS 15.17.1). It is wrong for an operation
/// whose type Java takes from its operands: `(double) failures / total` divides
/// in `double`, while the printed `failures / total` divides in `long` and
/// assigns zero. Nothing javac can see - both sides are numeric, the statement
/// compiles - and HmmpCircuitBreaker's trip ratio was silently 0 for every
/// request count below its denominator. The same arithmetic decides `lshl`, whose
/// shift distance stays an `int`, and `dcmp*`, whose operands reach the branch.
#[test]
fn truth_a_widening_the_operands_owe_stays_a_cast() {
    let source = truth_sources("TruthTypeShapes");
    let body = |start: &str, stop: &str| -> String {
        source
            .split(start)
            .nth(1)
            .and_then(|rest| rest.split(stop).next())
            .unwrap_or_default()
            .to_string()
    };

    let rate = body("double rate(", "long merged(");
    assert!(
        rate.contains("(double) failures /"),
        "the operand that brings `double` to a division has to keep its cast:\n{rate}"
    );
    assert!(
        !rate.contains("return failures / total;"),
        "`failures / total` is a long division assigning zero to a double:\n{rate}"
    );

    let merged = body("long merged(", "long spans(");
    assert!(
        merged.contains("return count + rest;"),
        "the `long` operand promotes the other one, so no cast belongs here:\n{merged}"
    );

    let spans = body("long spans(", "boolean over(");
    assert!(
        spans.contains("(long) from *"),
        "two `int` operands multiply in `int` unless one is written as a `long`:\n{spans}"
    );

    let over = body("boolean over(", "long moved(");
    assert!(
        over.contains("(double) share >"),
        "a comparison takes its type from its operands just like an operation:\n{over}"
    );

    let moved = body("long moved(", "}\n");
    assert!(
        moved.contains("(long) amount << 3"),
        "the shifted value carries the `long`, the shift distance stays an `int`:\n{moved}"
    );
}

/// JRX-M4-006 §16.1 与 M4-011 §5.1：exception 阶段已经恢复出保护区与 handler
/// 的语句 id，但 M4-005 只按正常边结构化，这些 id 从没被翻译回源码。handler 块
/// 根没有正常前驱，于是要么整段结构消失、要么把它的存储渲染成一句 `return e;`：
/// `guarded` 把受保护语句平铺进主流程，catch 的失败语义全丢。
#[test]
fn truth_a_guarded_region_is_projected_as_try_catch() {
    let source = truth_sources("TruthConditionValues");
    let guarded = squash(
        source
            .split("boolean guarded(")
            .nth(1)
            .and_then(|rest| rest.split("\n    }").next())
            .unwrap_or_default(),
    );

    assert!(
        guarded.contains("try { String[] result = split(csv);"),
        "a guarded region has to be spelled as a `try` over its own statements:\n{guarded}"
    );

    assert!(
        guarded.contains("catch (Exception e) { return false; }"),
        "the handler belongs in a `catch` whose header declares its parameter:\n{guarded}"
    );
}

/// JRX-M4-005 §9.1、§7.5：`guarded` 的链与 `decoded` 逐条指令相同，只多了包住它
/// 的异常区。区里的 handler 把同一个槽位再写一次（catch 形参复用 slot），于是
/// 「这个名字没被后续写夺走」的前提按整个方法的写次数提问，把链拒掉——留下的
/// 不只是占位符，还有逃出 try 区的 `return`，即异常语义也被改写。
#[test]
fn truth_a_chain_inside_a_guarded_region_folds_and_stays_guarded() {
    let source = truth_sources("TruthConditionValues");
    let guarded = squash(
        source
            .split("boolean guarded(")
            .nth(1)
            .and_then(|rest| rest.split("\n    }").next())
            .unwrap_or_default(),
    );

    assert!(
        guarded.contains("return result != null && result.length > 1;"),
        "the two tests of a chain have to join into one condition:\n{guarded}"
    );

    assert!(
        guarded.contains("try { String[] result = split(csv); return result != null"),
        "a `return` reading the guarded local has to stay inside the region that protects it:\n{guarded}"
    );

    assert!(
        !guarded.contains("classveil:"),
        "a folded chain must not leave a placeholder behind:\n{guarded}"
    );
}

/// JRX-M4-003 §9、JRX-M4-004 §9：varargs 与内联字面量把数组建在表达式里，JVMS 6.5
/// 脱糖成 `anewarray` 加一串 `dup`/`iconst_k`/`xastore`，随后整个数组作为一次操作数
/// 交给调用或返回。数组没有名字，`fold_array_seeds` 的「声明在写之后」前提看不见它，
/// 于是每个 `xastore` 各自成语句。而承载它的表达式节点在同一层被复用，渲染时逐处
/// 重印 `new Object[4]`——四条语句写进四个不同的数组，消费点读到空数组。`String.join
/// ("/", tenant, group, dataId)` 恢复成拼三个 null，编译通过、javac 一声不响。
#[test]
fn truth_an_array_seed_without_a_name_folds_into_the_expression_that_carries_it() {
    let args = truth_sources("TruthArrayArgs");
    let joined = args
        .split("String path(")
        .nth(1)
        .and_then(|rest| rest.split("\n    }").next())
        .unwrap_or_default();
    assert!(
        joined.contains("String.join(\"/\", new CharSequence[] { tenant, group, dataId })"),
        "the elements the stores wrote belong in the array the call passes:\n{joined}"
    );
    assert!(
        !joined.contains("(new CharSequence[3])"),
        "a seeded array must not be reallocated at every element write:\n{joined}"
    );

    let arrays = truth_sources("TruthArrays");
    let filled = arrays
        .split("int[] filled(")
        .nth(1)
        .and_then(|rest| rest.split("\n    }").next())
        .unwrap_or_default();
    assert!(
        filled.contains("return new int[] { 1, 2 };"),
        "the returned array has to carry the elements the source wrote:\n{filled}"
    );

    let scope = truth_sources("TruthDeclarationScope");
    let ternary = scope
        .split("byte[] ternaryArrayLocal(")
        .nth(1)
        .and_then(|rest| rest.split("\n    }").next())
        .unwrap_or_default();
    assert!(
        ternary.contains("return new byte[] { 0 };"),
        "a one-element seed is the literal the source spelled:\n{ternary}"
    );
}

/// JRX-CORE-009 §7.5、JLS 6.5.2 / 6.5.6.1：javac 把 `tenant` 编译成 `aload_0` 加
/// `getfield`，字节码里接收者从不省略，恢复层因此给每个字段读都留一个显式
/// `this`。Java 解析简单名先看作用域里的变量（形参、局部、catch、resource、lambda
/// 形参、`instanceof` 模式变量），只在它们都没有这个名字时才落到字段——所以限定符只在被遮蔽时
/// 是必需的，其余每一处都是源码没有写的噪声。Hmmp 语料 259 处 `this.` 对真值 59。
///
/// 写入那一侧除外：`count = 0;` 让浏览方法的人读成一次局部赋值，而 JLS 8.5.1
/// 自己举的字段赋值例就是 `this.x = x`。
#[test]
fn truth_a_field_the_method_cannot_obscure_loses_its_qualifier() {
    let naming = truth_sources("TruthNaming");

    let describe = naming
        .split("String describe(")
        .nth(1)
        .and_then(|rest| rest.split("\n    }").next())
        .unwrap_or_default();
    assert!(
        describe.contains("String key = tenant + separator + limit;"),
        "no local of this method is named `tenant` or `limit`, so the qualifier is noise:\n{describe}"
    );
    assert!(
        describe.contains("index < weights.length"),
        "the array field reads bare as well:\n{describe}"
    );

    let unnamed = naming
        .split("boolean isUnnamed(")
        .nth(1)
        .and_then(|rest| rest.split("\n    }").next())
        .unwrap_or_default();
    assert!(
        unnamed.contains("return tenant == null;"),
        "a guard on an unobscured field is the simplest shape of all:\n{unnamed}"
    );

    let limited = naming
        .split("boolean isLimited(")
        .nth(1)
        .and_then(|rest| rest.split("\n    }").next())
        .unwrap_or_default();
    assert!(
        limited.contains("return limit > 0;"),
        "an int field read bare:\n{limited}"
    );

    // The other half of the rule: a formal of the same name obscures the field,
    // and dropping the qualifier there would rebind the read to the parameter.
    let matches = naming
        .split("boolean matches(")
        .nth(1)
        .and_then(|rest| rest.split("\n    }").next())
        .unwrap_or_default();
    assert!(
        matches.contains("return this.tenant.equals(tenant);"),
        "the parameter named `tenant` hides the field, so the qualifier carries meaning:\n{matches}"
    );

    let ctor = naming
        .split("TruthNaming(String tenant")
        .nth(1)
        .and_then(|rest| rest.split("\n    }").next())
        .unwrap_or_default();
    assert!(
        ctor.contains("this.tenant = tenant;"),
        "a self-assigning constructor stays qualified:\n{ctor}"
    );

    // A write keeps the qualifier even with nothing shadowing it, while the same
    // field read further down the class does not.
    let site = truth_sources("TruthCallSite");
    let init = site
        .split("TruthCallSite() {")
        .nth(1)
        .and_then(|rest| rest.split("\n    }").next())
        .unwrap_or_default();
    assert!(
        init.contains("this.createdAt = System.currentTimeMillis();"),
        "the only name evidence a bare field write leaves is where it is written:\n{init}"
    );
    let shown = site
        .split("String toString() {")
        .nth(1)
        .and_then(|rest| rest.split("\n    }").next())
        .unwrap_or_default();
    assert!(
        shown.contains("+ createdAt + '}"),
        "the same field read in a concatenation needs no qualifier:\n{shown}"
    );
}

/// JRX-M4-005 §9、JLS 14.21：一个以 `return` 收尾的 then 臂永不落到续块，它的
/// `else` 在字节码里只是一个标签不同的后继地址。区域结构化器分不出源码写的是
/// `if (c) { return a; } return b;` 还是 `if (c) { return a; } else { return b; }`，
/// 就按字节码给出的后一种写——而守卫子句才是真实代码里的写法（Hmmp 语料 42 处
/// `} else` 对真值 15）。拆只在 then 臂确实离开时进行，并且 else 臂顶层的声明
/// 不得撞上同层已有的名字：重声明局部变量是编译错误（JLS 6.4）。
#[test]
fn truth_an_else_behind_an_arm_that_never_falls_through_is_spliced_out() {
    let values = truth_sources("TruthConditionValues");
    let keyed = squash(
        values
            .split("String keyed(")
            .nth(1)
            .and_then(|rest| rest.split("\n    }").next())
            .unwrap_or_default(),
    );
    assert!(
        keyed.contains(
            "if (tenant != null && !tenant.isEmpty()) { return tenant + \"/\" + dataId; }"
        ),
        "the guard keeps its arm:\n{keyed}"
    );
    assert!(
        !keyed.contains("else"),
        "a return ends the then arm, so nothing is left for an else to guard:\n{keyed}"
    );
    assert!(
        keyed.contains("return dataId;"),
        "the else arm's statement has to follow the test, not vanish with it:\n{keyed}"
    );

    let shapes = truth_sources("TruthTypeShapes");
    let transition = shapes
        .split("boolean transition(")
        .nth(1)
        .and_then(|rest| rest.split("\n    }").next())
        .unwrap_or_default();
    assert!(
        !transition.contains("else") && transition.contains("state.set(next);"),
        "the three statements the else arm held are the body the source wrote:\n{transition}"
    );

    let scope = truth_sources("TruthDeclarationScope");
    let ternary = scope
        .split("byte[] ternaryArrayLocal(")
        .nth(1)
        .and_then(|rest| rest.split("\n    }").next())
        .unwrap_or_default();
    assert!(
        !ternary.contains("else") && ternary.contains("return encoded;"),
        "the fall-through return belongs after the guard:\n{ternary}"
    );
}

/// JLS 8.8.7.1: a constructor body that states no explicit call opens with one
/// anyway, so the bytecode always carries `invokespecial <init>` whether or not
/// the author wrote it. Nothing about a bare `super()` is evidence of source
/// text, and every fixture's constructors spell theirs as the empty call the
/// compiler inserted.
#[test]
fn truth_a_constructor_that_names_no_delegate_leaves_the_inserted_call_out() {
    let site = truth_sources("TruthCallSite");
    let ctor = site
        .split("public TruthCallSite(")
        .nth(1)
        .and_then(|rest| rest.split("\n    }").next())
        .unwrap_or_default();
    assert!(
        !ctor.contains("super()"),
        "the source opens with the assignment, not with a call:\n{ctor}"
    );
    assert!(
        ctor.contains("this.createdAt = System.currentTimeMillis();"),
        "the body the constructor does state has to survive:\n{ctor}"
    );

    for name in [
        "TruthNaming",
        "TruthArrays",
        "TruthSwitch",
        "TruthStaticInit",
        "TruthTypeShapes",
        "TruthDeclarationScope",
    ] {
        let source = truth_sources(name);
        assert!(
            !source.contains("super();"),
            "`{name}` states no explicit constructor call anywhere:\n{source}"
        );
    }
}

/// A local's type arguments live only in the `LocalVariableTypeTable`: the
/// `LocalVariableTable` descriptor of `copy` is the erased `Ljava/util/List;`.
/// Reading the descriptor alone declares a raw `List`, and the source's
/// `List<String> copy` is a different type to javac - every `get` off the raw
/// one hands back `Object` (JVMS 4.7.14, §4.6).
#[test]
fn truth_a_local_declaration_keeps_the_type_the_lvt_erased() {
    let scope = truth_sources("TruthDeclarationScope");
    let body = scope
        .split("String firstOrEmpty(")
        .nth(1)
        .unwrap_or_default();
    assert!(
        body.contains("List<String> copy ="),
        "the local was declared with its erased descriptor type:\n{body}"
    );
}

/// javac inserts a `checkcast` after a generic call whose erased return is
/// `Object`: `LOOKUP.get(key)` on a `Map<String, String>` field compiles to
/// `invokeinterface Map.get` plus `checkcast String`, and the source never
/// spelled that cast. Where the receiver's own signature proves the type
/// argument, the cast is the compiler's text and recovery must drop it
/// (JLS 5.5, §9.4); the erased descriptor alone cannot tell it from a cast
/// the author wrote.
#[test]
fn truth_a_cast_the_generic_receiver_proves_is_not_spelled() {
    let values = truth_sources("TruthConditionValues");
    assert!(
        values.contains("String cached = LOOKUP.get(key);"),
        "the compiler's checkcast survived a provably generic receiver:\n{values}"
    );
    assert!(
        values.contains("return LOOKUP.get(\"fallback:\" + key);"),
        "the return-position lookup kept the inserted cast:\n{values}"
    );
    assert!(
        !values.contains("(String) LOOKUP.get"),
        "a cast the field's type argument already proves must not print:\n{values}"
    );

    let scope = truth_sources("TruthDeclarationScope");
    assert!(
        scope.contains("return copy.get(0);"),
        "the local's List<String> signature proves the element type:\n{scope}"
    );

    let shapes = truth_sources("TruthTypeShapes");
    assert!(
        shapes.contains("return state.get();"),
        "AtomicReference<State> proves what get() hands back:\n{shapes}"
    );
}

/// The same bytecode shape without the evidence: a raw `Map` parameter has
/// no type argument, so `Object` only becomes `String` through the cast the
/// author wrote. Dropping it would not compile (§9.4: omission needs proof).
#[test]
fn truth_a_cast_a_raw_receiver_needs_stays_spelled() {
    let values = truth_sources("TruthConditionValues");
    let body = values.split("String fromRaw(").nth(1).unwrap_or_default();
    assert!(
        body.contains("(String) raw.get(key)"),
        "the cast a raw receiver needs was dropped:\n{body}"
    );
}

/// The iterator of an enhanced `for` is a slot the source never named, so it
/// has no `LocalVariableTypeTable` row of its own. Its producer is
/// `coll.iterator()`, and the collection's signature states the element type
/// the view carries (JLS 4.5.1, `Iterable<E>.iterator()` returns
/// `Iterator<E>`): the `checkcast` after `next()` is the compiler's text
/// exactly when that element's erasure is the target. The chain
/// `metadata.entrySet().iterator()` reads one view further - `Map<K,V>`'
/// `entrySet()` is `Set<Map.Entry<K,V>>`.
#[test]
fn truth_a_cast_the_iterator_view_proves_is_not_spelled() {
    let scope = truth_sources("TruthDeclarationScope");
    let twice = scope
        .split("int twice(")
        .nth(1)
        .and_then(|rest| rest.split("String firstOrEmpty(").next())
        .unwrap_or_default();
    assert!(
        !twice.contains("(String)"),
        "the List<String> parameters prove what next() hands back:\n{twice}"
    );

    let copy = scope
        .split("int copyEntries(")
        .nth(1)
        .and_then(|rest| rest.split("boolean chainLocal(").next())
        .unwrap_or_default();
    assert!(
        !copy.contains("(Map.Entry)"),
        "the field's Map<String, String> proves the entrySet element:\n{copy}"
    );

    let shapes = truth_sources("TruthTypeShapes");
    assert!(
        shapes.contains("return state.getAndSet(next);"),
        "AtomicReference<State> proves what getAndSet hands back:\n{shapes}"
    );
}

/// A raw `Iterator` parameter states no element type: the erased `Object`
/// only becomes a `String` through the cast the author wrote, and recovery
/// must keep it (§9.4: omission needs proof).
#[test]
fn truth_a_cast_a_raw_iterator_needs_stays_spelled() {
    let scope = truth_sources("TruthDeclarationScope");
    let body = scope.split("String rawFirst(").nth(1).unwrap_or_default();
    assert!(
        body.contains("(String)"),
        "the cast a raw iterator needs was dropped:\n{body}"
    );
}

/// javac hands the iterator slot of the first enhanced `for` to the second
/// (JLS 6.4). When the two lifetimes walk differently-typed collections, one
/// declaration cannot answer to both: the iterator stays raw and both element
/// casts are the source's own text. Typing the declaration from the first
/// lifetime alone would print an assignment the second store cannot take.
#[test]
fn truth_a_slot_two_element_types_keeps_the_iterator_raw() {
    let scope = truth_sources("TruthDeclarationScope");
    let body = scope
        .split("int mixed(")
        .nth(1)
        .and_then(|rest| rest.split("int spelledLoop(").next())
        .unwrap_or_default();
    assert!(
        body.contains("(String)") && body.contains("(Integer)"),
        "a disagreed slot lost the casts its raw declaration needs:\n{body}"
    );
    assert!(
        !body.contains("Iterator<"),
        "one lifetime's element type was claimed for the shared slot:\n{body}"
    );
    // And the loop has to stay spelled out. The cast is this recovery's own
    // statement that it cannot prove what the iterator yields, and folding on
    // that evidence gap would assert an enhanced `for` it has no ground for -
    // which is what JRX-M4-005 §11.7 forbids.
    assert_eq!(
        body.matches("hasNext(").count(),
        2,
        "an iterator loop whose element type is unproven was folded away:\n{body}"
    );
}

/// javac lowers `for (String value : first)` into the iterator loop of JLS
/// 14.14.2 over a slot the author never declared, so no debug row names it. Once
/// the collection view types that slot - `Iterator<String>` from
/// `List<String>.iterator()` - the element arrives with no cast, and the two
/// statements are the compiler's text: they fold back onto the collection the
/// source walked (JLS 14.14.2, §11.7).
#[test]
fn truth_an_iterable_loop_the_source_never_named_reads_as_an_enhanced_for() {
    let scope = truth_sources("TruthDeclarationScope");
    let entries = scope
        .split("int copyEntries(")
        .nth(1)
        .and_then(|rest| rest.split("boolean chainLocal(").next())
        .unwrap_or_default();
    assert!(
        entries.contains("for (Map.Entry<String, String> entry : metadata.entrySet())"),
        "the view of a map's entries stayed a spelled iterator loop:\n{entries}"
    );
    let twice = scope
        .split("int twice(")
        .nth(1)
        .and_then(|rest| rest.split("String firstOrEmpty(").next())
        .unwrap_or_default();
    assert!(
        twice.contains("for (String value : first)")
            && twice.contains("for (String other : second)"),
        "two loops sharing one iterator slot did not fold onto their collections:\n{twice}"
    );
    assert!(
        !twice.contains("hasNext(") && !twice.contains(".iterator("),
        "the compiler's iterator survived the fold:\n{twice}"
    );
}

/// JRX-M4-005 §11.7: an arbitrary iterator loop must not be simplified. An author
/// can spell the very shape javac writes, and then the bytecode says the same
/// thing while the source does not - what tells them apart is that the debug
/// metadata names this iterator. Folding it would publish a loop nobody wrote.
#[test]
fn truth_an_iterator_loop_the_author_named_stays_a_while() {
    let scope = truth_sources("TruthDeclarationScope");
    let body = scope.split("int spelledLoop(").nth(1).unwrap_or_default();
    assert!(
        body.contains("while (it.hasNext())") && body.contains("String value = it.next();"),
        "a loop the author spelled was folded away:\n{body}"
    );
    assert!(
        !body.contains("for ("),
        "the fold read a name the LocalVariableTable states as the compiler's:\n{body}"
    );
}

/// A second write into a local names its value with the variable the method
/// already declared. SSA makes that stored expression and every later read of
/// the slot one node, and only a declaration left a record of the name, so the
/// reads of a reassigned value re-rendered the expression: `drain(buffer,
/// buffer.size())` came back as two further allocations, and the buffer handed
/// over was not the one the method went on to measure (§9.3, JRX-M4-007 §7).
#[test]
fn truth_a_local_written_twice_keeps_its_name_for_the_second_value() {
    let scope = truth_sources("TruthDeclarationScope");
    let rewritten = scope
        .split("int rewritten(boolean stale) {")
        .nth(1)
        .and_then(|rest| rest.split("\n    }").next())
        .unwrap_or_default();
    assert!(
        rewritten.contains("buffer = new ByteArrayOutputStream();"),
        "the write the source states has to survive:\n{rewritten}"
    );
    assert!(
        rewritten.contains("drain(buffer, buffer.size())"),
        "both reads name the buffer the write filled:\n{rewritten}"
    );
    assert_eq!(
        rewritten.matches("new ByteArrayOutputStream(").count(),
        2,
        "the method allocates once per write, not once per read:\n{rewritten}"
    );
}

/// javac lowers `for (byte[] row : tables)` into an index loop over a copy of the
/// array the source never wrote (JLS 14.14.2): `#arr = tables; #len = #arr.length;
/// #i = 0; while (#i < #len) { byte[] row = #arr[#i]; ... #i++; }`, and the region
/// stage publishes the `while` the bytecode carries. Two loops in a row share the
/// three slots, so the second opens on plain stores, and a body that can return
/// early leaves its `iinc` on the branch that falls out of the `if` rather than in
/// last place. `assemble` walks a field, `assembleInto` the same shape through a
/// parameter - whose own name is what every read of the copy prints.
#[test]
fn truth_an_array_loop_the_source_never_wrote_reads_as_an_enhanced_for() {
    let scope = truth_sources("TruthDeclarationScope");
    let assemble = squash(
        scope
            .split("int assemble() {")
            .nth(1)
            .and_then(|rest| rest.split("int assembleInto(").next())
            .unwrap_or_default(),
    );
    assert!(
        assemble.contains("for (byte[] row : tables) { if (row == null) { return -1; } }"),
        "the loop has to read as the loop the source wrote:\n{assemble}"
    );
    assert!(
        assemble.contains("for (byte[] row_2 : tables) { out.write(row_2, 0, row_2.length); }"),
        "the second loop seeds its temporaries through stores:\n{assemble}"
    );
    assert!(
        !assemble.contains("while (") && !assemble.contains(".length;"),
        "no indexing temporary may survive the fold:\n{assemble}"
    );

    let into = scope
        .split("int assembleInto(byte[][] chunks) {")
        .nth(1)
        .and_then(|rest| rest.split("int rewritten(").next())
        .unwrap_or_default();
    assert_eq!(
        into.matches("for (byte[] row").count(),
        2,
        "both loops over the parameter have to fold:\n{into}"
    );
    assert!(
        into.contains("for (byte[] row : chunks)"),
        "the header names the array the source iterated:\n{into}"
    );
}

/// JLS 8.8.1 gives every constructor of an inner class a leading parameter naming the
/// immediately enclosing instance, and JLS 8.1.3 adds one per captured local. javac keeps
/// those values in `ACC_SYNTHETIC` fields (`this$0`, `val$x`) that §5.4 never prints, so
/// each half is the compiler's text rather than the author's: the declared formal, the
/// store filling the field, the argument a delegating constructor passes on instead of
/// storing, and the instance a creation site hands over. Printing the declaration but not
/// the field - or dropping the formal and keeping the argument - names a symbol the output
/// does not declare, which is code javac rejects. `Link` states both body shapes; `Box` is
/// the control a static nested class supplies (JLS 8.5.1, JRX-M4-011 §6.5).
#[test]
fn truth_an_inner_class_keeps_neither_the_link_nor_the_argument_that_feeds_it() {
    let inner = truth_group_sources("TruthInner", &["Link", "Box"]);
    let link = inner
        .split("public class Link {")
        .nth(1)
        .unwrap_or_default();
    assert!(
        link.contains("public Link(int span) {"),
        "the enclosing instance is not a parameter the source wrote:\n{link}"
    );
    assert!(
        link.contains("public Link() {"),
        "a constructor that delegates takes the link the same way:\n{link}"
    );
    assert!(
        link.contains("this(7);"),
        "the delegation survives, minus the argument the compiler added:\n{link}"
    );
    assert!(
        !inner.contains("this$") && !inner.contains("val$"),
        "a synthetic link field leaked into a class that never declares one:\n{inner}"
    );
    assert!(
        !inner.contains("arg0"),
        "a link formal the recovery counted is still being declared:\n{inner}"
    );
    assert!(
        inner.contains("new TruthInner.Link(1)"),
        "the creation site has to drop the instance the declaration dropped:\n{inner}"
    );

    let box_class = inner
        .split("public static class Box {")
        .nth(1)
        .unwrap_or_default();
    assert!(
        box_class.contains("public Box(int size) {"),
        "a static nested class takes no enclosing instance, so nothing may go:\n{box_class}"
    );
    assert!(
        inner.contains("new TruthInner.Box(2)"),
        "and its creation site keeps every argument the author wrote:\n{inner}"
    );
}

/// The link rule reads one constructor at a time, so the guard belongs to the whole
/// corpus: a synthetic field is never printed, therefore no recovered artifact may name
/// one, whatever shape the constructor that carries it turned out to have.
///
/// One exemption, stated rather than quietly carried: a file read on its own cannot see the
/// class hosting a bridge, so `access$000(this$0, value)` stays exactly as the compiler wrote
/// it and takes the link along as its argument. Such a unit is left to
/// [`truth_corpus_prints_no_compiler_text`], which uses the grouped request the delivery
/// paths build; every other unit of the corpus has no excuse.
#[test]
fn truth_corpus_prints_no_compiler_link() {
    for path in class_files("truth") {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).unwrap();
        let result = recover_bytes(bytes)
            .result
            .unwrap_or_else(|| panic!("{name}: truth fixture must publish a result"));
        for unit in &result.compilation_units {
            if unit.source.contains("access$") {
                continue;
            }
            assert!(
                !unit.source.contains("this$") && !unit.source.contains("val$"),
                "{name}: a compiler link reached the source:\n{}",
                unit.source
            );
        }
    }
}

/// Both halves of the compiler's text, over the request shape the CLI and the desktop
/// actually build: a directory's class files arrive as one program, which is what lets the
/// host of a bridge be read alongside the call that names it. Recovered this way the corpus
/// may not spell a synthetic accessor, the link field a call passes to one, or a captured
/// local - none of them is declared anywhere in the output, so every one is a symbol javac
/// cannot find.
#[test]
fn truth_corpus_prints_no_compiler_text() {
    let inputs = class_files("truth")
        .into_iter()
        .map(|path| RecoveryInput::ClassBytes(std::fs::read(path).unwrap()))
        .collect::<Vec<_>>();
    let request = RecoveryRequest {
        request_id: classveil_engine::recovery::orchestration::RecoveryRequestId(
            "truth:program".to_string(),
        ),
        inputs,
        scope: RecoveryScopeDescriptor::Class,
        options: RecoveryOptions::default(),
    };
    let result = recover_with_cancellation(&request, CancellationToken::new())
        .result
        .expect("the whole truth corpus must publish a result");
    for unit in &result.compilation_units {
        assert!(
            !unit.source.contains("access$")
                && !unit.source.contains("this$")
                && !unit.source.contains("val$"),
            "compiler text reached a source that cannot declare it:\n{}",
            unit.source
        );
    }
}

/// JLS 6.6.1 makes a private member reachable only from the class that declares it, so a
/// nested class - a class file of its own - gets its reads and writes rewritten into calls
/// to a static `access$NNN` bridge javac writes in the owner. The bridge is `ACC_SYNTHETIC`,
/// which §5.4 never prints, so the call names a method the output does not declare. Worse,
/// the receiver it passes is the `this$0` link, which JLS 8.5.1 says the author never named.
/// Inlining has to restore both halves of the author's expression: the member, and the
/// statement shape a write or a call was written as. A *static* member keeps its owner as
/// qualifier, since a bare `stat` resolves to nothing in the nested class (JLS 8.5.2).
///
/// `readSecret`, `privOf` and `shoutOf` are the controls: the first needs no bridge at all,
/// the other two carry a receiver the source spelled out, which must survive.
#[test]
fn truth_an_inner_class_reads_a_private_member_back_from_its_bridge() {
    let bridge = truth_group_sources("TruthBridge", &["Inner", "Sister"]);
    let inner = bridge
        .split("public class Inner {")
        .nth(1)
        .unwrap_or_default();
    for spelling in [
        "return priv;",
        "priv = value;",
        "return TruthBridge.stat;",
        "TruthBridge.stat = value;",
        "return shout(tail);",
        "return TruthBridge.twice(n);",
        "return pkg;",
        "return TruthBridge.Sister.marked;",
    ] {
        assert!(
            inner.contains(spelling),
            "the bridge for `{spelling}` was left standing in the source:\n{inner}"
        );
    }
    assert!(
        !inner.contains("access$"),
        "a synthetic bridge is never declared, so it may not be named:\n{inner}"
    );
    assert!(
        inner.contains("return other.priv;") && inner.contains("return other.shout(tail);"),
        "the receiver the author named is not the link the compiler added:\n{inner}"
    );
    assert!(
        inner.contains("return other.secret + secret;"),
        "a private member of the same class was never bridged, so nothing may move:\n{inner}"
    );
    // The two namespaces stay separate (JLS 6.5.6.1): `Inner` declares a method spelled
    // `priv` and a variable spelled `shout`, and neither of them wins the other's name, so
    // both bridges still have to fold. Consult the method namespace when dropping a field
    // receiver and the first of these two leaks the call the compiler wrote.
    assert!(
        inner.contains("public String priv() {") && inner.contains("return priv;"),
        "a method of the same name does not obscure the enclosing field:\n{inner}"
    );
    assert!(
        inner.contains("int shout = this.shout;") && inner.contains("return shout(tail + shout);"),
        "a variable of the same name does not obscure the enclosing method:\n{inner}"
    );
    assert!(
        bridge.contains("System.out.println(priv + stat + shout(\"l\") + twice(n));"),
        "a lambda body desugars into the declaring class, which needs no bridge:\n{bridge}"
    );
}

/// Where the accessing class declares a member of the same name, the bare spelling answers to
/// that one, so the author had to name the enclosing instance and the recovery owes the reader
/// that name back (JLS 6.5.2, 15.8.4). Neither of the two wrong answers is harmless: keeping
/// `access$000(this$0)` names a synthetic member §5.4 never prints, and dropping the receiver to
/// a bare `hidden` silently returns a different field than the source did.
#[test]
fn truth_an_obscured_name_keeps_the_instance_the_source_named() {
    let bridge = truth_group_sources("TruthBridge", &["Inner", "Sister"]);
    let inner = bridge
        .split("public class Inner {")
        .nth(1)
        .unwrap_or_default();
    for spelling in [
        "return TruthBridge.this.hidden;",
        "TruthBridge.this.hidden = value;",
        "return TruthBridge.this.shared;",
        "TruthBridge.this.shared = value;",
        "return TruthBridge.this.reveal(tail);",
    ] {
        assert!(
            inner.contains(spelling),
            "the obscured member was not spelled the way the source reached it: `{spelling}`\n{inner}"
        );
    }
    assert!(
        !inner.contains("this$0") && !inner.contains("access$"),
        "neither the link nor its bridge may be left standing where the name is obscured:\n{inner}"
    );
    assert!(
        inner.contains("return hidden + shared + reveal(1);"),
        "this class's own members are obscured by nothing and have to stay bare:\n{inner}"
    );
}

/// An anonymous class is the body of a `new` expression, not a type (JLS 15.9.5). Its class
/// file carries no `inner_name` (JVMS 4.7.8), so the only name the recovery can write for it
/// is the one the expression stated - and neither of the two wrong answers is survivable:
/// publishing the file renders `class 4 { 4() { ... } }`, a declaration Java cannot contain,
/// while referencing it renders the illegal `TruthAnonymous.4`.
///
/// The compiler's own text has to leave with it. The constructor JLS 15.9.5.1 forbids in
/// source is where javac puts the link stores, the delegation and the copies of the field
/// declarations, so dropping it is only faithful when the third of those lands back on its
/// field, and the link arguments have to leave the site by position rather than as a leading
/// run (JLS 8.1.3).
#[test]
fn truth_an_anonymous_class_returns_to_the_expression_that_created_it() {
    let group = truth_group_sources("TruthAnonymous", &["1", "2", "3", "4", "5", "6", "6$1"]);
    for stray in [
        "class 1", "class 2", "class 3", "class 4", "class 5", "class 6",
    ] {
        assert!(
            !group.contains(stray),
            "an anonymous class was published as a type of its own: `{stray}`\n{group}"
        );
    }
    for digit in 0..=9 {
        assert!(
            !group.contains(&format!("TruthAnonymous.{digit}")),
            "the binary separator of the class file name reached the source, which is not a \
             name: `TruthAnonymous.{digit}`\n{group}"
        );
    }
    assert!(
        !group.contains("new TruthAnonymous"),
        "a `new` of the host is the one creation this file states no body for:\n{group}"
    );
    for spelling in [
        "new Runnable() {",
        "private int seen = 1;",
        "new Thread(tag + name) {",
        "new Object() {",
        "return \"outer\" + new Object() {",
        "new StringBuilder(capacity)",
    ] {
        assert!(
            group.contains(spelling),
            "the expression the author wrote was not put back together: `{spelling}`\n{group}"
        );
    }
    // A leading count would drop the enclosing instance and the argument together here and
    // leave `new Thread(name)`, which compiles, runs and says something else than the source
    // did: no metric but this one can see it.
    assert!(
        !group.contains("new Thread(name)"),
        "the site dropped a leading run of arguments instead of the compiler's positions:\n{group}"
    );
    assert!(
        !group.contains("this$") && !group.contains("val$") && !group.contains("access$"),
        "a synthetic link or bridge is never declared, so none may be named:\n{group}"
    );
    // One of these two reads is written in a sibling anonymous class, the other one walks
    // `this$1.this$0` through the anonymous class enclosing it (JLS 8.5.1): a chain that
    // stops half way leaves `this$0.tag` where the source wrote `tag`.
    assert_eq!(
        group.matches("return tag + n;").count(),
        2,
        "both anonymous classes reading the host's field through a link have to say so bare:\n{group}"
    );
    assert!(
        group.contains("return \"outer\" + n;") && group.contains("System.out.println(name);"),
        "a captured local is spelled by the name the enclosing method gave it (JLS 8.1.3):\n{group}"
    );
}
