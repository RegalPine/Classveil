//! Declaration model, modifiers and annotations (JRX-M4-002 §5–§6).
//!
//! JVM access flags and Java source modifiers are *not* a one-to-one
//! mapping: `ACC_SYNTHETIC`, `ACC_BRIDGE` and `ACC_MANDATED` have no
//! source spelling, `ACC_ENUM` on a field means "enum constant", and
//! interface members lose modifiers entirely. The set is therefore
//! derived per declaration kind and legality is checked against the
//! target language version by the validator.

use std::collections::BTreeMap;

use serde::Serialize;

use super::identity::{
    JavaDeclarationId, JavaExpressionId, JavaFieldId, JavaMethodId, JavaTypeId, SemanticIdBuilder,
};
use super::provenance::{SemanticNodeStatus, SemanticOrigin};
use super::semantics::JavaMethodBodySemantic;
use super::types::{JavaTypeRef, PrimitiveType, TypeOrigin};
use crate::classfile::structure::{ClassAccessFlags, field_flags, method_flags};

/// The visibility bits are identical in the class, field and method
/// access-flag tables (JVMS §4.1, §4.5, §4.6); only `ClassAccessFlags`
/// documents the class column, so the member columns provide the bits.
const ACC_PUBLIC: u16 = ClassAccessFlags::PUBLIC;
const ACC_PRIVATE: u16 = field_flags::PRIVATE;
const ACC_PROTECTED: u16 = field_flags::PROTECTED;

/// Splits a JVM binary name into its qualified prefix and simple name.
///
/// `java/util/Map$Entry` becomes `("java.util.Map", "Entry")`: the
/// innermost separator wins, because a nested class is compiled to
/// `Outer$Inner` and `Class.getSimpleName()` reports the tail after the
/// last `$`. The prefix is therefore a *qualified* name — it is a package
/// only when no `$` is involved. Nested ownership is never a conclusion
/// of this function: it needs `InnerClasses`/`EnclosingMethod` evidence,
/// because binary-name string substitution alone is unreliable
/// (JRX-M4-002 §4.4).
pub fn split_binary_name(binary: &str) -> (Option<String>, String) {
    let dotted = binary.replace('/', ".");
    // A `$` introduces a member, local or anonymous type, never a package: only
    // the slashes delimit one (JVMS 4.7, 4.2.1). Treating `$` as a separator
    // turned `Outer$Inner` into a package named `Outer`, so the recovered source
    // declared the member type in a package that does not exist.
    let (package, tail) = match dotted.rfind('.') {
        Some(index) => (
            Some(dotted[..index].to_string()),
            dotted[index + 1..].to_string(),
        ),
        None => (None, dotted),
    };
    let simple = match tail.rfind('$') {
        Some(index) => tail[index + 1..].to_string(),
        None => tail,
    };
    match package {
        Some(name) if !name.is_empty() => (Some(name), simple),
        _ => (None, simple),
    }
}

/// The source-level spelling of a binary class name.
///
/// A member type is written `Outer.Inner` in Java, so each `$` that begins an
/// identifier is turned back into a dot. A `$` followed by a digit is javac's
/// encoding of a local or anonymous class (`Outer$1Foo`, `Outer$1`), which has no
/// source spelling to recover, so it is left alone rather than fabricated
/// (JLS 6.7, JVMS 4.2.1).
pub fn source_type_name(binary: &str) -> String {
    let mut out = String::with_capacity(binary.len());
    let mut chars = binary.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '$'
            && chars
                .peek()
                .is_some_and(|next| next.is_alphabetic() || *next == '_')
        {
            out.push('.');
        } else {
            out.push(ch);
        }
    }
    out
}

/// Renders a JVMS 4.7.9.1 field type signature as the Java type the source
/// wrote, or `None` when anything in it fails to parse.
///
/// The erased descriptor drops type arguments, so `AtomicReference<State>` is
/// only recoverable from the `Signature` attribute. A signature that does not
/// parse completely yields `None` and the caller keeps the erased type: printing
/// a partial generic would be a guess (§4.6, §5.5).
pub fn signature_display(text: &str) -> Option<String> {
    let mut cursor = SignatureCursor::new(text);
    let rendered = cursor.type_signature()?;
    if cursor.exhausted() {
        Some(rendered)
    } else {
        None
    }
}

/// `signature_display` inside the class being restored.
///
/// A member type of the same outermost class is in scope by its simple name
/// (JLS 6.5.5), so the argument of `AtomicReference<LTruthTypeShapes$State;>`
/// is written `State`, not `TruthTypeShapes.State`. `own_tail` is the binary
/// tail of the class being projected (`TruthTypeShapes$Snapshot`); an empty
/// one claims no scope and keeps every spelling qualified.
pub fn signature_display_in(text: &str, own_tail: &str) -> Option<String> {
    let mut cursor = SignatureCursor::with_own(text, own_tail);
    let rendered = cursor.type_signature()?;
    if cursor.exhausted() {
        Some(rendered)
    } else {
        None
    }
}

/// Renders a JVMS 4.7.9.1 method signature as the parameter and return types
/// the source wrote, inside the class being restored.
///
/// The formal header is stepped over (it is spelled separately), the parameter
/// list and the return type are parsed, and any throws signatures after them
/// are left unread. A signature that does not parse completely yields `None`
/// so the caller keeps the erased descriptor types (§4.6).
pub fn method_signature_display_in(text: &str, own_tail: &str) -> Option<(Vec<String>, String)> {
    let mut cursor = SignatureCursor::with_own(text, own_tail);
    if cursor.peek() == Some('<') {
        cursor.index += 1;
        while cursor.peek().is_some_and(|ch| ch != '>') {
            cursor.formal_parameter()?;
        }
        if cursor.take() != Some('>') {
            return None;
        }
    }
    if cursor.take() != Some('(') {
        return None;
    }
    let mut parameters = Vec::new();
    while cursor.peek()? != ')' {
        parameters.push(cursor.type_signature()?);
    }
    cursor.index += 1;
    let returned = cursor.type_signature()?;
    Some((parameters, returned))
}

/// Whether a member type can be written by its innermost simple name inside
/// the class being restored (JLS 6.5.5).
///
/// Both tails are binary (`TruthTypeShapes$Snapshot`). A type is in scope when
/// it is the class itself, one of its members, or a member of one of its
/// enclosing classes - and, since the enclosing scope chain reaches every
/// sibling under one outermost class, when both share that outermost segment.
/// The sibling case only claims a spelling when the innermost segment is an
/// identifier: javac's `Outer$1Local` encodes a class no source can name.
pub fn member_type_in_scope(own_tail: &str, other_tail: &str) -> bool {
    if other_tail == own_tail {
        return true;
    }
    if other_tail
        .strip_prefix(own_tail)
        .is_some_and(|rest| rest.starts_with('$'))
    {
        return true;
    }
    if own_tail
        .strip_prefix(other_tail)
        .is_some_and(|rest| rest.starts_with('$'))
    {
        return true;
    }
    let own_outer = own_tail.split('$').next().unwrap_or(own_tail);
    let other_outer = other_tail.split('$').next().unwrap_or(other_tail);
    own_outer == other_outer
        && other_tail
            .rsplit('$')
            .next()
            .is_some_and(|inner| inner.starts_with(|ch: char| ch.is_alphabetic() || ch == '_'))
}

/// The erased type arguments of a field-form class type signature.
///
/// `Ljava/util/Map<Ljava/lang/String;Ljava/lang/Long;>;` answers
/// `[Some("java/lang/String"), Some("java/lang/Long")]`; a nested generic
/// argument contributes its erasure (`CopyOnWriteArrayList<...>` is
/// `java/util/concurrent/CopyOnWriteArrayList`). A wildcard, a type variable
/// or an array argument proves no class type and answers `None` in its place;
/// a raw type answers an empty list. Anything the grammar walk cannot read
/// completely yields `None` rather than a partial guess (§4.6).
pub fn signature_type_arguments(text: &str) -> Option<Vec<Option<String>>> {
    let bytes = text.as_bytes();
    if bytes.first()? != &b'L' {
        return None;
    }
    let mut index = 1;
    while index < bytes.len() && !matches!(bytes[index], b'<' | b';' | b'.') {
        index += 1;
    }
    if bytes.get(index) != Some(&b'<') {
        return Some(Vec::new());
    }
    index += 1;
    let mut arguments = Vec::new();
    loop {
        match bytes.get(index)? {
            b'>' => {
                // An inner-class suffix spells its own arguments; the ones
                // read here belong to the outer class and prove nothing
                // about the member the receiver actually is.
                if bytes.get(index + 1) == Some(&b'.') {
                    return None;
                }
                return Some(arguments);
            }
            b'*' => {
                arguments.push(None);
                index += 1;
            }
            b'+' | b'-' => {
                arguments.push(None);
                index += 1;
                skip_type_signature(bytes, &mut index)?;
            }
            b'L' => {
                let start = index;
                skip_type_signature(bytes, &mut index)?;
                arguments.push(class_argument_erasure(bytes, start, index));
            }
            _ => {
                arguments.push(None);
                skip_type_signature(bytes, &mut index)?;
            }
        }
    }
}

/// Skips a balanced `<...>` run starting at the opening bracket.
fn skip_angle_brackets(bytes: &[u8], index: &mut usize) -> Option<()> {
    let mut depth = 0u32;
    while *index < bytes.len() {
        match bytes[*index] {
            b'<' => depth += 1,
            b'>' => {
                depth -= 1;
                if depth == 0 {
                    *index += 1;
                    return Some(());
                }
            }
            _ => {}
        }
        *index += 1;
    }
    None
}

/// The binary name a class-type argument erases to: package separators stay,
/// inner-class suffixes become `$`, and any type arguments drop (JLS 4.6).
fn class_argument_erasure(bytes: &[u8], start: usize, end: usize) -> Option<String> {
    let mut name = String::new();
    let mut index = start + 1;
    loop {
        let segment_start = index;
        while index < end && !matches!(bytes[index], b'<' | b';' | b'.') {
            index += 1;
        }
        if !name.is_empty() {
            name.push('$');
        }
        name.push_str(std::str::from_utf8(&bytes[segment_start..index]).ok()?);
        if bytes.get(index) == Some(&b'<') {
            skip_angle_brackets(bytes, &mut index)?;
        }
        match bytes.get(index) {
            Some(b'.') => index += 1,
            Some(b';') => return Some(name),
            _ => return None,
        }
    }
}

/// The raw type-argument texts of a field-form class type signature.
///
/// Unlike [`signature_type_arguments`], which answers erasures, this keeps
/// each argument's full signature text: a view signature carries its
/// arguments on intact, so the nested `Map.Entry<K,V>` of an `entrySet`
/// view must not lose its own arguments to erasure. A wildcard or a type
/// variable proves no class type and yields `None` for the whole read;
/// a raw type answers an empty list (§4.6).
pub fn signature_raw_type_arguments(text: &str) -> Option<Vec<String>> {
    let bytes = text.as_bytes();
    if bytes.first()? != &b'L' {
        return None;
    }
    let mut index = 1;
    while index < bytes.len() && !matches!(bytes[index], b'<' | b';' | b'.') {
        index += 1;
    }
    if bytes.get(index) != Some(&b'<') {
        return Some(Vec::new());
    }
    index += 1;
    let mut arguments = Vec::new();
    loop {
        match bytes.get(index)? {
            b'>' => {
                if bytes.get(index + 1) == Some(&b'.') {
                    return None;
                }
                return Some(arguments);
            }
            b'*' | b'+' | b'-' | b'T' => return None,
            _ => {
                let start = index;
                skip_type_signature(bytes, &mut index)?;
                arguments.push(std::str::from_utf8(&bytes[start..index]).ok()?.to_string());
            }
        }
    }
}

/// The signature of the view a standard-library collection method returns.
///
/// `Set<E>.iterator()` hands back `Iterator<E>`, `Map<K,V>.entrySet()` hands
/// back `Set<Map.Entry<K,V>>` (Javadoc contracts, the JDK's class files not
/// being recovery input). The view carries the receiver's arguments on, so
/// the synthetic iterator of an enhanced `for` - a slot the source never
/// named and no `LocalVariableTypeTable` row states - is typed from the
/// collection it walks. A raw receiver, a wildcard or a type-variable
/// argument proves nothing and yields `None` (§9.4).
pub fn collection_view_signature(owner: &str, name: &str, receiver: &str) -> Option<String> {
    let arguments = signature_raw_type_arguments(receiver)?;
    let element = arguments.first()?.clone();
    match (owner, name) {
        (
            "java/util/Collection"
            | "java/util/List"
            | "java/util/Set"
            | "java/util/SortedSet"
            | "java/util/NavigableSet"
            | "java/util/concurrent/CopyOnWriteArrayList"
            | "java/util/concurrent/CopyOnWriteArraySet",
            "iterator" | "listIterator",
        ) => Some(format!("Ljava/util/Iterator<{element}>;")),
        (
            "java/util/Map"
            | "java/util/concurrent/ConcurrentMap"
            | "java/util/concurrent/ConcurrentNavigableMap",
            "entrySet",
        ) => {
            let value = arguments.get(1)?.clone();
            // Each argument's raw text already closes with its own `;`.
            Some(format!(
                "Ljava/util/Set<Ljava/util/Map$Entry<{element}{value}>;>;"
            ))
        }
        (
            "java/util/Map"
            | "java/util/concurrent/ConcurrentMap"
            | "java/util/concurrent/ConcurrentNavigableMap",
            "keySet",
        ) => Some(format!("Ljava/util/Set<{element}>;")),
        (
            "java/util/Map"
            | "java/util/concurrent/ConcurrentMap"
            | "java/util/concurrent/ConcurrentNavigableMap",
            "values",
        ) => {
            let value = arguments.get(1)?.clone();
            Some(format!("Ljava/util/Collection<{value}>;"))
        }
        _ => None,
    }
}

/// Which type argument of the receiver a standard-library generic method
/// hands back, when its erased return is `Object`.
///
/// The JDK's own class files are not recovery input, so the generic return
/// of `Map.get` cannot be read from a `Signature` attribute; it is the
/// documented contract of the standard library (Javadoc: `V get(Object)`,
/// `E next()`, `V put(K, V)`), stated here once and applied only where the
/// receiver's own signature proves the argument at that position. The
/// erased-`Object` return gates the table: a method whose descriptor already
/// returns a concrete type never needed the compiler's cast (§9.4).
pub fn generic_return_argument(owner: &str, name: &str, descriptor: &str) -> Option<usize> {
    if !descriptor.ends_with(")Ljava/lang/Object;") {
        return None;
    }
    match (owner, name) {
        ("java/util/Map", "get" | "getOrDefault" | "put" | "remove") => Some(1),
        (
            "java/util/concurrent/ConcurrentMap",
            "get" | "getOrDefault" | "put" | "remove" | "computeIfAbsent",
        ) => Some(1),
        ("java/util/List", "get") => Some(0),
        ("java/util/Iterator", "next") => Some(0),
        ("java/util/Map$Entry", "getKey") => Some(0),
        ("java/util/Map$Entry", "getValue") => Some(1),
        ("java/util/concurrent/atomic/AtomicReference", "get" | "getAndSet") => Some(0),
        ("java/util/Optional", "get") => Some(0),
        _ => None,
    }
}

/// Renders the leading formal type parameter header of a JVMS 4.7.9.1 signature
/// as the source spelling of each declared parameter, bounds included.
///
/// `<T:Ljava/lang/Comparable<TT;>;>` becomes `T extends Comparable<T>`. The bounds
/// matter: emitting `<T>` for a declared `<T extends Comparable<T>>` would turn a
/// body that calls `compareTo` into a compile error, so a header that fails to
/// parse yields `None` and the caller emits no type parameter list at all
/// (§4.6, JLS 8.1.4).
///
/// Whatever follows the header is not read: a method signature continues with its
/// parameter and return signatures, a class signature with its superclass and
/// superinterface signatures (JVMS 4.7.9.1).
pub fn formal_type_parameter_display(text: &str) -> Option<Vec<String>> {
    let mut cursor = SignatureCursor::new(text);
    if cursor.take() != Some('<') {
        return None;
    }
    let mut names = Vec::new();
    loop {
        match cursor.peek()? {
            '>' => {
                cursor.index += 1;
                return (!names.is_empty()).then_some(names);
            }
            _ => names.push(cursor.formal_parameter()?),
        }
    }
}

/// The qualified class names a JVMS 4.7.9.1 signature mentions.
///
/// `signature_display` renders what the source *wrote* (`Map<String, ?>`), which
/// drops the package a type lives in; import reconstruction cannot work from a
/// simple name. The names are collected while the same grammar walk runs, so a
/// nested type contributes its outermost class (`Ljava/util/Map$Entry;` reaches
/// `java.util.Map`, JVMS 4.2.1) and a type in the default package contributes
/// nothing, because no import statement can name one.
///
/// The walk is grammar-driven rather than a scan for `L`: an `L` inside an
/// identifier (`.../LiteralValue;`) does not open a class type, and a package
/// read from one would import a type that does not exist.
pub fn signature_binary_names(text: &str) -> Vec<String> {
    let mut cursor = SignatureCursor::new(text);
    cursor.signature_binaries();
    cursor.binaries
}

/// Position over a signature text.
struct SignatureCursor {
    chars: Vec<char>,
    index: usize,
    /// Qualified names collected by the walks above.
    binaries: Vec<String>,
    /// Binary tail of the class being projected, when a walk renders types
    /// that class's source would write by simple name.
    own: Option<String>,
}

impl SignatureCursor {
    fn new(text: &str) -> Self {
        Self {
            chars: text.chars().collect(),
            index: 0,
            binaries: Vec::new(),
            own: None,
        }
    }

    fn with_own(text: &str, own_tail: &str) -> Self {
        let mut cursor = Self::new(text);
        if !own_tail.is_empty() {
            cursor.own = Some(own_tail.to_string());
        }
        cursor
    }

    /// Walks a whole class, field or method signature, collecting names.
    ///
    /// `ClassSignature := FormalTypeParameters_opt ClassTypeSignature
    ///                    SuperClassSignature InterfaceSignature*`
    /// `MethodSignature := FormalTypeParameters_opt '(' ParameterType* ')' `
    ///                    `ReturnType ThrowsSignature*` (JVMS 4.7.9.1). Both
    /// shapes reduce to a type signature sequence, so the header and the
    /// parameter list are stepped over and every remaining position is parsed
    /// as a type. A position that fails to parse stops the walk: what was
    /// already collected came from segments that parsed completely.
    fn signature_binaries(&mut self) {
        if self.peek() == Some('<') {
            self.index += 1;
            while self.peek().is_some_and(|ch| ch != '>') {
                if self.formal_parameter().is_none() {
                    return;
                }
            }
            if self.take() != Some('>') {
                return;
            }
        }
        if self.peek() == Some('(') {
            self.index += 1;
            while self.peek().is_some_and(|ch| ch != ')') {
                if self.type_signature().is_none() {
                    return;
                }
            }
            if self.take() != Some(')') {
                return;
            }
        }
        while !self.exhausted() {
            if self.type_signature().is_none() {
                return;
            }
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.index).copied()
    }

    fn take(&mut self) -> Option<char> {
        let ch = self.peek();
        if ch.is_some() {
            self.index += 1;
        }
        ch
    }

    fn exhausted(&self) -> bool {
        self.index >= self.chars.len()
    }

    fn identifier(&mut self) -> Option<String> {
        let start = self.index;
        while self
            .peek()
            .is_some_and(|ch| ch.is_alphanumeric() || ch == '_' || ch == '$')
        {
            self.index += 1;
        }
        if self.index == start {
            return None;
        }
        let raw: String = self.chars[start..self.index].iter().collect();
        // A `$` between identifiers is the binary encoding of a member type;
        // source writes the dot form (§4.4, JLS 6.7).
        Some(source_type_name(&raw))
    }

    /// `FormalTypeParameter := Identifier ClassBound? InterfaceBound*`
    ///
    /// The first `:` introduces the class bound (empty for `<T extends I1 & I2>`
    /// style intersections) and every later one an interface bound (JVMS 4.7.9.1).
    fn formal_parameter(&mut self) -> Option<String> {
        let name = self.identifier()?;
        let mut bounds: Vec<String> = Vec::new();
        let mut class_position = true;
        while self.peek() == Some(':') {
            self.index += 1;
            // An empty bound is legal: `TT::Ljava/lang/Runnable;` declares only an
            // interface bound, so a `:` may introduce nothing (JVMS 4.7.9.1).
            if self.starts_type_signature() {
                let bound = self.type_signature()?;
                // javac writes `:Ljava/lang/Object;` for a formal the source left
                // unbounded, and Object is also the implicit first bound of an
                // intersection (JLS 8.1.4). Repeating it would claim the author
                // typed `extends Object`, so it is dropped in the class position.
                if !(class_position && bound == "Object") {
                    bounds.push(bound);
                }
            }
            class_position = false;
        }
        if bounds.is_empty() {
            return Some(name);
        }
        // Java joins a class bound and interface bounds with `&` (JLS 8.1.4).
        Some(format!("{name} extends {}", bounds.join(" & ")))
    }

    /// Whether the next character can begin a type signature.
    fn starts_type_signature(&self) -> bool {
        matches!(
            self.peek(),
            Some('T')
                | Some('L')
                | Some('[')
                | Some('*')
                | Some('+')
                | Some('-')
                | Some('I')
                | Some('B')
                | Some('C')
                | Some('D')
                | Some('F')
                | Some('J')
                | Some('S')
                | Some('Z')
                | Some('V')
        )
    }
    /// `TypeSignature := ClassTypeSignature | BaseType
    ///                | TypeVariableSignature | ArrayTypeSignature`
    fn type_signature(&mut self) -> Option<String> {
        match self.peek()? {
            'L' => {
                self.index += 1;
                self.class_type()
            }
            'T' => {
                self.index += 1;
                let name = self.identifier()?;
                if self.take() != Some(';') {
                    return None;
                }
                Some(name)
            }
            '[' => {
                self.index += 1;
                let inner = self.type_signature()?;
                Some(format!("{inner}[]"))
            }
            base => {
                let primitive = primitive_from_descriptor_char(base)?;
                self.index += 1;
                Some(primitive.name().to_string())
            }
        }
    }

    /// The part after `L`: package segments, then nested class segments with
    /// optional type arguments, closed by `;`.
    ///
    /// Package segments are dropped from the rendered name: recovered source
    /// writes a type by its simple name. They are not dropped from the model —
    /// the outermost qualified name is collected into `binaries`, which is what
    /// an `import` line has to state (§4.4, JLS 7.5). A `.` between segments is a
    /// nested type and is kept, since that is how the source wrote it (§4.4).
    fn class_type(&mut self) -> Option<String> {
        let mut rendered = String::new();
        let mut package = String::new();
        // The binary tail the scope rule reads: identifiers carry `$` for
        // nesting, which `identifier` already turned into dots for rendering.
        let mut tail = String::new();
        loop {
            let name = self.identifier()?;
            if self.peek() == Some('/') {
                // Still inside the package: nothing collected so far belongs to
                // the rendered name.
                package.push_str(&name);
                package.push('.');
                self.index += 1;
                rendered.clear();
                tail.clear();
                continue;
            }
            if rendered.is_empty() && !package.is_empty() {
                // The first class segment is the outermost type; `Map.Entry` is
                // imported as `java.util.Map` (§4.2.1).
                let outer = name.split('.').next().unwrap_or(name.as_str());
                self.binaries.push(format!("{package}{outer}"));
            }
            if !rendered.is_empty() {
                rendered.push('.');
                tail.push('$');
            }
            rendered.push_str(&name);
            tail.push_str(&name.replace('.', "$"));
            if self.peek() == Some('<') {
                let args = self.type_arguments()?;
                rendered.push('<');
                rendered.push_str(&args);
                rendered.push('>');
            }
            match self.peek()? {
                ';' => {
                    self.index += 1;
                    // A member type in scope is written by its innermost name,
                    // but only when no segment carries type arguments: those
                    // belong to the qualified spelling and cannot move (§4.4).
                    if !rendered.contains('<')
                        && let Some(own) = self.own.as_deref()
                        && member_type_in_scope(own, &tail)
                        && let Some(inner) = tail.rsplit('$').next()
                        && inner.starts_with(|ch: char| ch.is_alphabetic() || ch == '_')
                    {
                        return Some(inner.to_string());
                    }
                    return Some(rendered);
                }
                '.' => self.index += 1,
                _ => return None,
            }
        }
    }

    /// `TypeArguments := < TypeArgument+ >`
    ///
    /// The arguments are adjacent, not comma separated (JVMS 4.7.9.1): `Map<K,V>`
    /// is `Ljava/util/Map<TK;TV;>;`. The comma belongs to Java source, not to the
    /// signature grammar.
    fn type_arguments(&mut self) -> Option<String> {
        if self.take() != Some('<') {
            return None;
        }
        let mut args = Vec::new();
        loop {
            match self.peek()? {
                '>' => {
                    self.index += 1;
                    if args.is_empty() {
                        return None;
                    }
                    return Some(args.join(", "));
                }
                _ => args.push(self.type_argument()?),
            }
        }
    }

    /// `TypeArgument := TypeSignature | WildcardIndicator TypeSignature | *`
    fn type_argument(&mut self) -> Option<String> {
        match self.peek()? {
            '*' => {
                self.index += 1;
                Some("?".to_string())
            }
            '+' => {
                self.index += 1;
                let bound = self.type_signature()?;
                Some(format!("? extends {bound}"))
            }
            '-' => {
                self.index += 1;
                let bound = self.type_signature()?;
                Some(format!("? super {bound}"))
            }
            _ => self.type_signature(),
        }
    }
}

/// Converts an internal name (`java/lang/String`) to a binary name.
pub fn binary_name_of(internal: &str) -> String {
    internal.replace('/', ".")
}

/// Visibility of a declaration (JRX-M4-002 §6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Visibility {
    /// `public`
    Public,
    /// `protected`
    Protected,
    /// package-private (no keyword)
    PackagePrivate,
    /// `private`
    Private,
}

impl Visibility {
    /// Derived from the access flag bits of any declaration kind.
    ///
    /// A class file cannot express more than one visibility bit, so the
    /// first match wins in source order (`public`, `protected`,
    /// `private`) and a zero mask means package-private.
    pub fn from_flags(flags: u16) -> Self {
        if flags & ACC_PUBLIC != 0 {
            Self::Public
        } else if flags & ACC_PROTECTED != 0 {
            Self::Protected
        } else if flags & ACC_PRIVATE != 0 {
            Self::Private
        } else {
            Self::PackagePrivate
        }
    }

    /// Source keyword, `None` for package-private.
    pub fn keyword(self) -> Option<&'static str> {
        match self {
            Self::Public => Some("public"),
            Self::Protected => Some("protected"),
            Self::Private => Some("private"),
            Self::PackagePrivate => None,
        }
    }
}

/// Java source modifiers recoverable for a declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum JavaModifier {
    /// `static`
    Static,
    /// `final`
    Final,
    /// `abstract`
    Abstract,
    /// `native`
    Native,
    /// `synchronized`
    Synchronized,
    /// `strictfp`
    Strictfp,
    /// `transient`
    Transient,
    /// `volatile`
    Volatile,
    /// `default` (interface method)
    Default,
    /// `sealed`
    Sealed,
    /// `non-sealed`
    NonSealed,
}

impl std::fmt::Display for JavaModifier {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.keyword())
    }
}

impl JavaModifier {
    /// Source keyword.
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Final => "final",
            Self::Abstract => "abstract",
            Self::Native => "native",
            Self::Synchronized => "synchronized",
            Self::Strictfp => "strictfp",
            Self::Transient => "transient",
            Self::Volatile => "volatile",
            Self::Default => "default",
            Self::Sealed => "sealed",
            Self::NonSealed => "non-sealed",
        }
    }

    /// Whether the modifier needs a target language version of at least
    /// the given class-file major version.
    pub fn min_major(self) -> u16 {
        match self {
            Self::Sealed | Self::NonSealed => 60,
            Self::Default => 52,
            Self::Static => 49,
            _ => 45,
        }
    }
}

/// The modifier set of one declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JavaModifierSet {
    /// Visibility, always exactly one.
    pub visibility: Visibility,
    /// Non-visibility modifiers in keyword order.
    pub flags: Vec<JavaModifier>,
}

impl Default for JavaModifierSet {
    fn default() -> Self {
        Self {
            visibility: Visibility::PackagePrivate,
            flags: Vec::new(),
        }
    }
}

impl JavaModifierSet {
    /// Builds a set from class access flags.
    ///
    /// `ACC_SUPER` (legacy, always set by modern javac), `ACC_INTERFACE`,
    /// `ACC_ANNOTATION`, `ACC_ENUM`, `ACC_SYNTHETIC` and `ACC_MODULE` are
    /// deliberately dropped: they are not source modifiers. There is no
    /// `strictfp` bit in the class access-flag table, so a class-level
    /// `strictfp` can only come from a `Signature`/source-level claim the
    /// recovery does not make.
    pub fn from_class_flags(flags: u16) -> Self {
        let mut set = Self {
            visibility: Visibility::from_flags(flags),
            flags: Vec::new(),
        };
        if flags & ClassAccessFlags::ABSTRACT != 0 && flags & ClassAccessFlags::INTERFACE == 0 {
            set.push(JavaModifier::Abstract);
        }
        if flags & ClassAccessFlags::FINAL != 0 {
            set.push(JavaModifier::Final);
        }
        set
    }

    /// Builds a set from field access flags.
    pub fn from_field_flags(flags: u16) -> Self {
        let mut set = Self {
            visibility: Visibility::from_flags(flags),
            flags: Vec::new(),
        };
        if flags & field_flags::STATIC != 0 {
            set.push(JavaModifier::Static);
        }
        if flags & field_flags::FINAL != 0 {
            set.push(JavaModifier::Final);
        }
        if flags & field_flags::VOLATILE != 0 {
            set.push(JavaModifier::Volatile);
        }
        if flags & field_flags::TRANSIENT != 0 {
            set.push(JavaModifier::Transient);
        }
        set
    }

    /// Builds a set from method access flags.
    pub fn from_method_flags(flags: u16) -> Self {
        let mut set = Self {
            visibility: Visibility::from_flags(flags),
            flags: Vec::new(),
        };
        if flags & method_flags::STATIC != 0 {
            set.push(JavaModifier::Static);
        }
        if flags & method_flags::FINAL != 0 {
            set.push(JavaModifier::Final);
        }
        if flags & method_flags::SYNCHRONIZED != 0 {
            set.push(JavaModifier::Synchronized);
        }
        if flags & method_flags::ABSTRACT != 0 {
            set.push(JavaModifier::Abstract);
        }
        if flags & method_flags::NATIVE != 0 {
            set.push(JavaModifier::Native);
        }
        if flags & method_flags::STRICT != 0 {
            set.push(JavaModifier::Strictfp);
        }
        set
    }

    /// Adds a modifier, keeping the set sorted and duplicate-free.
    pub fn push(&mut self, modifier: JavaModifier) {
        if !self.flags.contains(&modifier) {
            self.flags.push(modifier);
            self.flags.sort();
        }
    }

    /// Whether the set contains a modifier.
    pub fn contains(&self, modifier: JavaModifier) -> bool {
        self.flags.contains(&modifier)
    }

    /// Whether no modifier keyword at all is implied.
    pub fn is_empty(&self) -> bool {
        self.flags.is_empty() && self.visibility == Visibility::PackagePrivate
    }

    /// Mutually exclusive modifier pairs (JRX-M4-002 §6.1 legality).
    ///
    /// Visibility is not a `JavaModifier`, so pairs that involve it
    /// (for example `private abstract`) are checked by the validator
    /// that sees the complete set instead of through these pairs.
    /// Legal-but-unusual combinations that the JLS does not forbid —
    /// `static synchronized` (locks the class object) and
    /// `static native` (`System.arraycopy`) — are deliberately absent:
    /// a validator that reports false errors would degrade otherwise
    /// correct recoveries.
    pub fn conflicts(&self) -> Vec<(JavaModifier, JavaModifier)> {
        let pairs = [
            (JavaModifier::Abstract, JavaModifier::Final),
            (JavaModifier::Abstract, JavaModifier::Static),
            (JavaModifier::Abstract, JavaModifier::Synchronized),
            (JavaModifier::Abstract, JavaModifier::Native),
            (JavaModifier::Volatile, JavaModifier::Final),
            (JavaModifier::Transient, JavaModifier::Volatile),
            (JavaModifier::Native, JavaModifier::Synchronized),
            (JavaModifier::Sealed, JavaModifier::NonSealed),
        ];
        pairs
            .into_iter()
            .filter(|(left, right)| self.contains(*left) && self.contains(*right))
            .collect()
    }

    /// Modifiers that require a newer language version than `major`.
    pub fn version_violations(&self, major: u16) -> Vec<JavaModifier> {
        self.flags
            .iter()
            .copied()
            .filter(|modifier| modifier.min_major() > major)
            .collect()
    }

    /// Renders the modifiers in keyword order (visibility first).
    pub fn render(&self) -> Vec<&'static str> {
        let mut parts = Vec::with_capacity(self.flags.len() + 1);
        if let Some(keyword) = self.visibility.keyword() {
            parts.push(keyword);
        }
        parts.extend(self.flags.iter().map(|modifier| modifier.keyword()));
        parts
    }
}

/// A generic `Signature` attribute preserved without full parsing.
///
/// The text is always kept verbatim; the extracted formal type
/// parameter names are a conservative subset (P2 scope, JRX-M4-002
/// §4.6: erased types must never be dressed up as generic ones).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignatureFacts {
    /// Raw JVMS 4.7.9 signature text.
    pub text: String,
    /// Formal type parameter names, when the header could be parsed.
    pub formal_parameters: Vec<String>,
    /// Whether the header could not be parsed statically.
    pub unparsed: bool,
}

impl SignatureFacts {
    /// Builds signature facts from raw text.
    pub fn parse(text: &str) -> Self {
        let formal_parameters = parse_formal_type_parameters(text);
        let unparsed = !text.is_empty() && formal_parameters.is_none();
        Self {
            text: text.to_string(),
            formal_parameters: formal_parameters.unwrap_or_default(),
            unparsed,
        }
    }

    /// Whether the signature declares formal type parameters.
    pub fn has_formals(&self) -> bool {
        !self.formal_parameters.is_empty()
    }
}

/// Extracts the formal type parameter names from a signature header.
///
/// Follows the JVMS §4.7.9 grammar iteratively:
/// `FormalTypeParameter: Identifier [ClassBound] {InterfaceBound}`, where
/// a bound is a `:` introduced type signature. Only the names are
/// claimed — bounds, superclasses and type arguments stay in the raw text
/// (P2 scope).
///
/// Returns `None` when the header is malformed or contains a construct
/// this walker refuses to guess at (type annotations inside a signature),
/// so callers keep the raw text and record that no structural claim about
/// generics was made.
pub fn parse_formal_type_parameters(text: &str) -> Option<Vec<String>> {
    let bytes = text.as_bytes();
    if bytes.first() != Some(&b'<') {
        return Some(Vec::new());
    }
    let mut names = Vec::new();
    let mut index = 1usize;
    loop {
        if bytes.get(index) == Some(&b'>') {
            // The header must be followed by the erased remainder; a
            // truncated signature is not a parseable one.
            return if index + 1 < bytes.len() {
                Some(names)
            } else {
                None
            };
        }
        let start = index;
        while index < bytes.len() && is_formal_name_byte(bytes[index]) {
            index += 1;
        }
        if index == start {
            return None;
        }
        names.push(String::from_utf8_lossy(&bytes[start..index]).into_owned());
        if bytes.get(index) == Some(&b':') {
            index += 1;
            if bytes.get(index) == Some(&b':') {
                // Empty class bound: the second `:` already introduces the
                // first interface bound.
                index += 1;
                skip_type_signature(bytes, &mut index)?;
            } else {
                skip_type_signature(bytes, &mut index)?;
            }
        }
        while bytes.get(index) == Some(&b':') {
            index += 1;
            skip_type_signature(bytes, &mut index)?;
        }
    }
}

/// Skips one `FieldTypeSignature`/`ReferenceTypeSignature` at `*index`,
/// advancing past its final `;`.
///
/// Array dimensions (`[`) repeat, type variables are `TName;`, and class
/// signatures run from `L` to the `;` taken at angle-bracket depth zero,
/// which is what makes `Ljava/util/List<Ljava/lang/Class<TT;>;>;` one
/// signature rather than three truncated ones.
fn skip_type_signature(bytes: &[u8], index: &mut usize) -> Option<()> {
    while bytes.get(*index) == Some(&b'[') {
        *index += 1;
    }
    match bytes.get(*index)? {
        b'T' => {
            *index += 1;
            let start = *index;
            while *index < bytes.len() && is_formal_name_byte(bytes[*index]) {
                *index += 1;
            }
            if *index == start || bytes.get(*index) != Some(&b';') {
                return None;
            }
            *index += 1;
            Some(())
        }
        b'L' => {
            *index += 1;
            let mut depth = 0usize;
            while let Some(byte) = bytes.get(*index) {
                *index += 1;
                match byte {
                    b'@' => {
                        // A type annotation reference: the local bound it
                        // decorates cannot be named without the
                        // TypeAnnotations attribute, so nothing is guessed.
                        return None;
                    }
                    b'<' => depth += 1,
                    b'>' => {
                        depth = depth.checked_sub(1)?;
                    }
                    b';' if depth == 0 => return Some(()),
                    _ => {}
                }
            }
            None
        }
        _ => None,
    }
}

fn is_formal_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte == b'$'
}

/// Annotation classification source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AnnotationVisibility {
    /// `RuntimeVisibleAnnotations`
    RuntimeVisible,
    /// `RuntimeInvisibleAnnotations`
    RuntimeInvisible,
    /// `RuntimeVisibleTypeAnnotations` family
    RuntimeVisibleType,
    /// `RuntimeInvisibleTypeAnnotations` family
    RuntimeInvisibleType,
    /// Origin not recorded.
    Unknown,
}

/// An annotation element value.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum JavaAnnotationElement {
    /// A constant value.
    Constant(super::semantics::JavaConstantSemantic),
    /// An enum constant reference.
    EnumConstant {
        /// Enum type.
        enum_type: JavaTypeRef,
        /// Constant name.
        constant_name: String,
    },
    /// A class literal.
    ClassLiteral(JavaTypeRef),
    /// A nested annotation.
    NestedAnnotation(JavaAnnotationSemantic),
    /// An array of element values.
    Array(Vec<JavaAnnotationElement>),
    /// Value the recovery could not interpret.
    Unknown,
}

/// One annotation occurrence (JRX-M4-002 §6.2).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaAnnotationSemantic {
    /// Annotation type.
    pub annotation_type: JavaTypeRef,
    /// Element-value pairs, in file order (`(name, value)`).
    pub elements: Vec<(String, JavaAnnotationElement)>,
    /// Which metadata attribute carried it.
    pub visibility: AnnotationVisibility,
    /// Evidence.
    pub origin: SemanticOrigin,
}

/// Declaration classification (JRX-M4-002 §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DeclarationKind {
    /// Class declaration.
    Class,
    /// Interface declaration.
    Interface,
    /// Enum declaration.
    Enum,
    /// Record declaration.
    Record,
    /// Annotation type declaration.
    Annotation,
    /// Field declaration.
    Field,
    /// Method declaration.
    Method,
    /// Constructor declaration.
    Constructor,
    /// Parameter declaration.
    Parameter,
    /// Local variable declaration.
    LocalVariable,
    /// Type parameter declaration.
    TypeParameter,
}

impl DeclarationKind {
    /// Stable tag used inside identifiers.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Class => "class",
            Self::Interface => "interface",
            Self::Enum => "enum",
            Self::Record => "record",
            Self::Annotation => "annotation",
            Self::Field => "field",
            Self::Method => "method",
            Self::Constructor => "constructor",
            Self::Parameter => "parameter",
            Self::LocalVariable => "local",
            Self::TypeParameter => "type-parameter",
        }
    }

    /// Whether the kind declares a type.
    pub fn is_type(self) -> bool {
        matches!(
            self,
            Self::Class | Self::Interface | Self::Enum | Self::Record | Self::Annotation
        )
    }
}

/// The common head of every declaration (JRX-M4-002 §5.2).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaDeclaration {
    /// Stable identity.
    pub declaration_id: JavaDeclarationId,
    /// Name as recovered, `None` when not yet resolved.
    pub name: Option<String>,
    /// Classification.
    pub declaration_kind: DeclarationKind,
    /// Modifiers.
    pub modifiers: JavaModifierSet,
    /// Annotations in file order.
    pub annotations: Vec<JavaAnnotationSemantic>,
    /// Evidence.
    pub origin: SemanticOrigin,
    /// Node status.
    pub status: SemanticNodeStatus,
}

/// Class type classification (JRX-M4-002 §5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum JavaClassKind {
    /// `class`
    Class,
    /// `interface`
    Interface,
    /// `@interface`
    Annotation,
    /// `enum`
    Enum,
    /// `record`
    Record,
    /// Classification could not be established.
    Unknown,
}

/// A field declaration (JRX-M4-002 §5.4).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaFieldSemantic {
    /// Declaration identity.
    pub declaration_id: JavaDeclarationId,
    /// Field identity (constant-pool level).
    pub field_id: JavaFieldId,
    /// Name.
    pub name: String,
    /// Declared type.
    pub field_type: JavaTypeRef,
    /// Modifiers.
    pub modifiers: JavaModifierSet,
    /// Annotations.
    pub annotations: Vec<JavaAnnotationSemantic>,
    /// `ConstantValue` attribute, when the field is a compile-time
    /// constant.
    pub constant_value: Option<super::semantics::JavaConstantSemantic>,
    /// Initializer expression for `static`/instance field initializers.
    pub initializer: Option<JavaExpressionId>,
    /// Generic signature text, when present.
    pub signature: Option<SignatureFacts>,
    /// Whether the field is an enum constant.
    pub is_enum_constant: bool,
    /// Compiler-synthesized field (`this$0`, `$VALUES`, ...).
    pub is_synthetic: bool,
    /// Evidence.
    pub origin: SemanticOrigin,
    /// Node status.
    pub status: SemanticNodeStatus,
}

/// Parameter classification of a method (JRX-M4-002 §5.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum JavaMethodKind {
    /// Ordinary method.
    Ordinary,
    /// `<init>`
    Constructor,
    /// `<clinit>`
    StaticInitializer,
    /// Abstract method (no body in the class file).
    Abstract,
    /// Native method (no body in the class file).
    Native,
    /// `ACC_BRIDGE`
    Bridge,
    /// `ACC_SYNTHETIC`
    Synthetic,
}

impl JavaMethodKind {
    /// Stable tag for reports and diagnostics.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Ordinary => "method",
            Self::Constructor => "constructor",
            Self::StaticInitializer => "static-initializer",
            Self::Abstract => "abstract-method",
            Self::Native => "native-method",
            Self::Bridge => "bridge",
            Self::Synthetic => "synthetic",
        }
    }

    /// Whether the class file legitimately carries no Code attribute.
    pub fn has_no_body(self) -> bool {
        matches!(self, Self::Abstract | Self::Native)
    }

    /// Whether the method is a compiler artifact rather than a source
    /// declaration (JRX-M4-002 §5.6).
    pub fn is_compiler_artifact(self) -> bool {
        matches!(self, Self::Bridge | Self::Synthetic)
    }
}

/// A parameter declaration (JRX-M4-002 §5.7).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaParameterSemantic {
    /// Declaration identity.
    pub declaration_id: JavaDeclarationId,
    /// Name as recovered (`None` before M4-F or when absent).
    pub name: Option<String>,
    /// Declared type.
    pub parameter_type: JavaTypeRef,
    /// Position in the parameter list, counting from zero.
    pub position: u16,
    /// Modifiers (`final`).
    pub modifiers: JavaModifierSet,
    /// `ACC_SYNTHETIC` parameter (outer `this`, captured values).
    pub is_synthetic: bool,
    /// `ACC_MANDATED` parameter (receiver, resource variable).
    pub is_mandated: bool,
    /// Evidence for the name, kept separate from the type evidence: the
    /// naming precedence of JRX-M4-007 §7 can pick a different source for
    /// the identifier than for the type (`None` before M4-F names it).
    pub name_origin: Option<SemanticOrigin>,
    /// Node status.
    pub status: SemanticNodeStatus,
}

/// A method declaration (JRX-M4-002 §5.5).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaMethodSemantic {
    /// Declaration identity.
    pub declaration_id: JavaDeclarationId,
    /// Method identity.
    pub method_id: JavaMethodId,
    /// Name (`<init>` kept as the class-file name for traceability).
    pub name: String,
    /// Declared return type; `Void` for constructors is not implied.
    pub return_type: JavaTypeRef,
    /// Parameters in declaration order.
    pub parameters: Vec<JavaParameterSemantic>,
    /// Formal type parameters.
    pub type_parameters: Vec<JavaTypeId>,
    /// Declared thrown types (`Exceptions` attribute).
    pub thrown_types: Vec<JavaTypeRef>,
    /// Modifiers.
    pub modifiers: JavaModifierSet,
    /// Annotations.
    pub annotations: Vec<JavaAnnotationSemantic>,
    /// Recovery classification.
    pub method_kind: JavaMethodKind,
    /// Recovered body; `None` when not recovered or not possible.
    pub body: Option<JavaMethodBodySemantic>,
    /// Generic signature text, when present.
    pub signature: Option<SignatureFacts>,
    /// Whether the method is varargs in source.
    pub is_varargs: bool,
    /// `ACC_SYNTHETIC`: the compiler emitted this method and no source
    /// declaration exists (JVMS 4.6 table 4.6-A, 4.7.8).
    ///
    /// Methods have no `ACC_MANDATED` bit, so a language-mandated member such as
    /// an enum's `values()` is recognised by its exact descriptor instead
    /// (JLS 8.9.3).
    pub is_synthetic: bool,
    /// `LineNumberTable`: the first bytecode offset of each source line this
    /// method's code attributes to it, in offset order (JVMS 4.7.12).
    ///
    /// Empty when the class file carries no table, which is the state of every
    /// method compiled with `-g:none`; a fold that needs line evidence then has
    /// none and must not happen.
    pub line_table: Vec<(u32, u16)>,
    /// Evidence.
    pub origin: SemanticOrigin,
    /// Node status.
    pub status: SemanticNodeStatus,
}

impl JavaMethodSemantic {
    /// Builds a declaration, deriving identities from the class context.
    ///
    /// One argument per field the declaration layer can prove on its
    /// own; the remaining fields (`signature`, annotations, thrown
    /// types, body) are attached by the adapter as their evidence
    /// arrives.
    #[allow(clippy::too_many_arguments)] // flat declaration constructor
    pub fn new(
        class_context: &str,
        name: &str,
        descriptor: &str,
        return_type: JavaTypeRef,
        parameters: Vec<JavaParameterSemantic>,
        method_kind: JavaMethodKind,
        modifiers: JavaModifierSet,
        origin: SemanticOrigin,
        status: SemanticNodeStatus,
    ) -> Self {
        let method_id = SemanticIdBuilder::method_id(class_context, name, descriptor);
        let declaration_id =
            SemanticIdBuilder::declaration_id(class_context, "method", name, descriptor);
        Self {
            declaration_id,
            method_id,
            name: name.to_string(),
            return_type,
            parameters,
            type_parameters: Vec::new(),
            thrown_types: Vec::new(),
            modifiers,
            annotations: Vec::new(),
            method_kind,
            body: None,
            signature: None,
            is_varargs: false,
            is_synthetic: false,
            line_table: Vec::new(),
            origin,
            status,
        }
    }

    /// The source line one bytecode offset belongs to (JVMS 4.7.12: the last
    /// entry whose offset does not exceed it).
    pub fn line_at(&self, offset: u32) -> Option<u16> {
        let mut line = None;
        for (start, candidate) in &self.line_table {
            if *start > offset {
                break;
            }
            line = Some(*candidate);
        }
        line
    }

    /// JVM descriptor parameter count (excludes a synthetic receiver).
    pub fn descriptor_parameter_count(&self) -> usize {
        self.parameters.len()
    }

    /// Whether a body may be generated for this method.
    pub fn accepts_body(&self) -> bool {
        !self.method_kind.has_no_body()
    }
}

/// A class declaration (JRX-M4-002 §5.3).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaClassSemantic {
    /// Declaration identity.
    pub declaration_id: JavaDeclarationId,
    /// Simple name as recovered.
    pub name: String,
    /// Binary name (`com.example.Foo.Bar`).
    pub binary_name: String,
    /// Internal name (`com/example/Foo$Bar`).
    pub internal_name: String,
    /// Package name, `None` for the default package.
    pub package_name: Option<String>,
    /// Classification.
    pub class_kind: JavaClassKind,
    /// Modifiers.
    pub modifiers: JavaModifierSet,
    /// Superclass reference, `None` for `Object` and interfaces.
    pub superclass: Option<JavaTypeRef>,
    /// Direct superinterfaces.
    pub interfaces: Vec<JavaTypeRef>,
    /// Fields in class-file order.
    pub fields: Vec<JavaFieldSemantic>,
    /// Methods in class-file order.
    pub methods: Vec<JavaMethodSemantic>,
    /// Nested types proven by metadata (never guessed from `$`).
    pub nested_types: Vec<JavaTypeId>,
    /// Formal type parameters.
    pub type_parameters: Vec<JavaTypeId>,
    /// Annotations.
    pub annotations: Vec<JavaAnnotationSemantic>,
    /// Generic signature text, when present.
    pub signature: Option<SignatureFacts>,
    /// `SourceFile` attribute value.
    pub source_file: Option<String>,
    /// Class-file major version of the artifact.
    pub major_version: u16,
    /// Evidence.
    pub origin: SemanticOrigin,
    /// Node status.
    pub status: SemanticNodeStatus,
}

/// Declaration identity index (JRX-M4-002 §3.1 declaration table).
///
/// Stores only identity plus kind, so every reference in the model can
/// be resolved without duplicating declaration content.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct JavaDeclarationTable {
    entries: BTreeMap<String, DeclarationRef>,
}

/// A declaration table entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeclarationRef {
    /// Declaration kind.
    pub kind: DeclarationKind,
    /// Owning declaration identity, when nested.
    pub owner: Option<String>,
    /// Name as recorded.
    pub name: Option<String>,
}

impl JavaDeclarationTable {
    /// Registers (or refreshes) one declaration.
    pub fn register(&mut self, id: &JavaDeclarationId, reference: DeclarationRef) {
        self.entries.insert(id.as_str().to_string(), reference);
    }

    /// Looks up one declaration.
    pub fn lookup(&self, id: &JavaDeclarationId) -> Option<&DeclarationRef> {
        self.entries.get(id.as_str())
    }

    /// Whether the identifier is declared.
    pub fn contains(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    /// Number of declarations.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the table is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Iterates entries in identifier order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &DeclarationRef)> {
        self.entries.iter().map(|(id, entry)| (id.as_str(), entry))
    }

    /// Identifier duplicates cannot happen (map keyed by identifier);
    /// this reports identifiers that are not well-formed (§3.3 rule 1).
    pub fn malformed_ids(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|(id, _)| !super::identity::is_well_formed_id(id))
            .map(|(id, _)| id.clone())
            .collect()
    }
}

/// Classifies a class from its access flags and super type.
///
/// Flags alone are not enough (JRX-M4-002 §5.3): an `enum` requires the
/// `java/lang/Enum` supertype, a `record` the `java/lang/Record`
/// supertype plus a `Record` attribute.
pub fn classify_class(
    access_flags: u16,
    super_name: Option<&str>,
    has_record_attribute: bool,
) -> JavaClassKind {
    if access_flags & ClassAccessFlags::INTERFACE != 0 {
        return if access_flags & ClassAccessFlags::ANNOTATION != 0 {
            JavaClassKind::Annotation
        } else {
            JavaClassKind::Interface
        };
    }
    if access_flags & ClassAccessFlags::ENUM != 0 {
        return if super_name == Some("java/lang/Enum") {
            JavaClassKind::Enum
        } else {
            JavaClassKind::Unknown
        };
    }
    if has_record_attribute {
        return if super_name == Some("java/lang/Record") {
            JavaClassKind::Record
        } else {
            JavaClassKind::Unknown
        };
    }
    if access_flags & ClassAccessFlags::ANNOTATION != 0 {
        // `ACC_ANNOTATION` without `ACC_INTERFACE` cannot be proven.
        return JavaClassKind::Unknown;
    }
    JavaClassKind::Class
}

/// Primitive type from a single descriptor character.
pub fn primitive_from_descriptor_char(byte: char) -> Option<PrimitiveType> {
    match byte {
        'Z' => Some(PrimitiveType::Boolean),
        'B' => Some(PrimitiveType::Byte),
        'S' => Some(PrimitiveType::Short),
        'C' => Some(PrimitiveType::Char),
        'I' => Some(PrimitiveType::Int),
        'J' => Some(PrimitiveType::Long),
        'F' => Some(PrimitiveType::Float),
        'D' => Some(PrimitiveType::Double),
        _ => None,
    }
}

/// Type origin used for descriptor-derived types.
pub const DESCRIPTOR_ORIGIN: TypeOrigin = TypeOrigin::ClassDescriptor;

#[cfg(test)]
mod tests {
    use super::super::types::TypeResolutionStatus;
    use super::*;

    /// Class-level bits, spelled through `ClassAccessFlags`.
    const CLASS_PUBLIC: u16 = ClassAccessFlags::PUBLIC;
    const CLASS_FINAL: u16 = ClassAccessFlags::FINAL;
    const CLASS_INTERFACE: u16 = ClassAccessFlags::INTERFACE;
    const CLASS_ABSTRACT: u16 = ClassAccessFlags::ABSTRACT;
    const CLASS_ANNOTATION: u16 = ClassAccessFlags::ANNOTATION;
    const CLASS_ENUM: u16 = ClassAccessFlags::ENUM;

    #[test]
    fn binary_names_split_package_and_simple_names() {
        // The package is the slash-delimited prefix; `Map` is an enclosing type,
        // not part of any package name.
        assert_eq!(
            split_binary_name("java/util/Map$Entry"),
            (Some("java.util".into()), "Entry".into())
        );
        assert_eq!(split_binary_name("Foo"), (None, "Foo".into()));
        // A member type in the default package has no package at all.
        assert_eq!(
            split_binary_name("TruthTypeShapes$State"),
            (None, "State".into())
        );
        assert_eq!(binary_name_of("java/lang/String"), "java.lang.String");
        assert_eq!(source_type_name("Outer$Inner"), "Outer.Inner");
        // javac's local/anonymous encodings have no source spelling.
        assert_eq!(source_type_name("Outer$1Foo"), "Outer$1Foo");
        assert_eq!(source_type_name("Outer$1"), "Outer$1");
    }

    #[test]
    fn formal_type_parameter_headers_keep_their_bounds() {
        assert_eq!(
            formal_type_parameter_display("<T:Ljava/lang/Comparable<TT;>;>"),
            Some(vec!["T extends Comparable<T>".to_string()])
        );
        // An unbounded formal keeps only its name.
        assert_eq!(
            formal_type_parameter_display("<V:Ljava/lang/Object;>"),
            Some(vec!["V".to_string()])
        );
        // A method signature continues past the header, and a class signature may
        // carry a superclass signature: only the leading header is read.
        assert_eq!(
            formal_type_parameter_display("<V:Ljava/lang/Object;>(Ljava/util/List<TV;>;TV;)TV;"),
            Some(vec!["V".to_string()])
        );
        // Two formals, the second with an interface bound.
        assert_eq!(
            formal_type_parameter_display("<K:Ljava/lang/Object;V:Ljava/lang/Comparable;>"),
            Some(vec!["K".to_string(), "V extends Comparable".to_string()])
        );
        assert_eq!(formal_type_parameter_display("Ljava/lang/String;"), None);
        assert_eq!(formal_type_parameter_display("<>"), None);
    }

    #[test]
    fn signature_display_recovers_generic_types() {
        // The erased descriptor of this field is AtomicReference; only the
        // signature carries the type argument.
        assert_eq!(
            signature_display("Ljava/util/concurrent/atomic/AtomicReference<Lio/x/State;>;"),
            Some("AtomicReference<State>".to_string())
        );
        assert_eq!(
            signature_display("Ljava/util/List<+Ljava/lang/CharSequence;>;"),
            Some("List<? extends CharSequence>".to_string())
        );
        assert_eq!(
            signature_display("Ljava/util/Map<Ljava/lang/String;*>;"),
            Some("Map<String, ?>".to_string())
        );
        // Two class arguments, adjacent with no separator as the grammar requires.
        assert_eq!(
            signature_display("Ljava/util/Map<TK;TV;>;"),
            Some("Map<K, V>".to_string())
        );
        assert_eq!(
            signature_display("[Ljava/util/List<TT;>;"),
            Some("List<T>[]".to_string())
        );
        // A nested type keeps its qualifying outer name.
        assert_eq!(
            signature_display("Ljava/util/Map<TOuter$Inner;>;"),
            Some("Map<Outer.Inner>".to_string())
        );
        assert_eq!(signature_display("I"), Some("int".to_string()));
        // A truncated or malformed signature must not produce a partial type.
        assert_eq!(signature_display("Ljava/util/List<T"), None);
        assert_eq!(signature_display("Ljava/util/List<;>"), None);
        assert_eq!(signature_display(""), None);
    }

    #[test]
    fn signature_binaries_keep_the_packages_display_drops() {
        assert_eq!(
            signature_binary_names("Ljava/util/concurrent/atomic/AtomicReference<Lio/x/State;>;"),
            vec![
                "java.util.concurrent.atomic.AtomicReference".to_string(),
                "io.x.State".to_string()
            ]
        );
        // A method signature: the formal's class bound and every parameter and
        // return type are read, the type variable itself names nothing.
        assert_eq!(
            signature_binary_names("<V:Ljava/lang/Object;>(Ljava/util/List<TV;>;TV;)TV;"),
            vec!["java.lang.Object".to_string(), "java.util.List".to_string()]
        );
        // A nested type contributes the outermost class, twice over: once for the
        // raw type and once for the member (`java.util.Map` reaches `Map.Entry`).
        assert_eq!(
            signature_binary_names("Ljava/util/Map<Ljava/util/Map$Entry;Ljava/lang/String;>;"),
            vec![
                "java.util.Map".to_string(),
                "java.util.Map".to_string(),
                "java.lang.String".to_string()
            ]
        );
        // An `L` inside an identifier is not a class-type start: reading one as
        // such would import a package the class file never named.
        assert_eq!(
            signature_binary_names("Lcom/x/LiteralValue;"),
            vec!["com.x.LiteralValue".to_string()]
        );
        // A base type, `void` and a type variable have no package to import, and
        // neither has a class of the default package.
        assert_eq!(signature_binary_names("I"), Vec::<String>::new());
        assert_eq!(signature_binary_names("TV;"), Vec::<String>::new());
        assert_eq!(signature_binary_names("LFoo;"), Vec::<String>::new());
        // A name is only claimed once its package and outer class are read, so a
        // truncated signature still reports the class that was fully parsed.
        assert_eq!(
            signature_binary_names("Ljava/util/List<T"),
            vec!["java.util.List".to_string()]
        );
        assert_eq!(signature_binary_names(""), Vec::<String>::new());
    }

    #[test]
    fn visibility_from_flags() {
        assert_eq!(
            Visibility::from_flags(method_flags::PUBLIC),
            Visibility::Public
        );
        assert_eq!(
            Visibility::from_flags(method_flags::PROTECTED),
            Visibility::Protected
        );
        assert_eq!(
            Visibility::from_flags(method_flags::PRIVATE),
            Visibility::Private
        );
        assert_eq!(Visibility::from_flags(0), Visibility::PackagePrivate);
        assert_eq!(Visibility::PackagePrivate.keyword(), None);
    }

    #[test]
    fn method_flags_map_to_source_modifiers() {
        let flags = method_flags::PUBLIC
            | method_flags::STATIC
            | method_flags::FINAL
            | method_flags::SYNCHRONIZED
            | method_flags::STRICT;
        let set = JavaModifierSet::from_method_flags(flags);
        assert_eq!(set.visibility, Visibility::Public);
        assert!(set.contains(JavaModifier::Static));
        assert!(set.contains(JavaModifier::Final));
        assert!(set.contains(JavaModifier::Synchronized));
        assert!(set.contains(JavaModifier::Strictfp));
        assert!(!set.contains(JavaModifier::Abstract));
        assert_eq!(set.render()[..2], ["public", "static"][..]);
    }

    #[test]
    fn interface_and_abstract_class_flags_differ() {
        let interface = JavaModifierSet::from_class_flags(CLASS_INTERFACE | CLASS_ABSTRACT);
        assert!(!interface.contains(JavaModifier::Abstract));
        let class = JavaModifierSet::from_class_flags(CLASS_ABSTRACT);
        assert!(class.contains(JavaModifier::Abstract));
        assert!(
            JavaModifierSet::from_class_flags(CLASS_PUBLIC | CLASS_FINAL)
                .contains(JavaModifier::Final)
        );
    }

    #[test]
    fn field_flags_map_to_source_modifiers() {
        let set = JavaModifierSet::from_field_flags(
            field_flags::PRIVATE | field_flags::VOLATILE | field_flags::STATIC,
        );
        assert_eq!(set.visibility, Visibility::Private);
        assert!(set.contains(JavaModifier::Volatile));
        assert!(set.contains(JavaModifier::Static));
        assert!(!set.contains(JavaModifier::Transient));
        assert!(!set.is_empty());
    }

    #[test]
    fn modifier_conflicts_are_detected() {
        let mut set = JavaModifierSet::default();
        set.push(JavaModifier::Abstract);
        set.push(JavaModifier::Final);
        set.push(JavaModifier::Abstract);
        assert_eq!(set.flags.len(), 2);
        let conflicts = set.conflicts();
        assert!(conflicts.contains(&(JavaModifier::Abstract, JavaModifier::Final)));
        let clean = JavaModifierSet::from_method_flags(method_flags::PUBLIC | method_flags::FINAL);
        assert!(clean.conflicts().is_empty());
    }

    #[test]
    fn version_gates_for_modifiers() {
        let mut set = JavaModifierSet::default();
        set.push(JavaModifier::Sealed);
        set.push(JavaModifier::Final);
        assert_eq!(set.version_violations(52), vec![JavaModifier::Sealed]);
        assert!(set.version_violations(60).is_empty());
        assert_eq!(JavaModifier::Default.min_major(), 52);
    }

    #[test]
    fn formal_type_parameters_are_extracted() {
        assert_eq!(
            parse_formal_type_parameters("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
            Some(vec!["T".into()])
        );
        assert_eq!(
            parse_formal_type_parameters(
                "<K:Ljava/lang/Object;V:Ljava/lang/Object;>Ljava/lang/Object;"
            ),
            Some(vec!["K".into(), "V".into()])
        );
        assert_eq!(
            parse_formal_type_parameters("<T::Ljava/lang/Comparable<TT;>;>Ljava/lang/Object;"),
            Some(vec!["T".into()])
        );
        assert_eq!(
            parse_formal_type_parameters("Ljava/lang/Object;"),
            Some(Vec::new())
        );
        assert_eq!(parse_formal_type_parameters("<T:Ljava/lang/Object;"), None);
        assert_eq!(parse_formal_type_parameters("<:Ljava/lang/Object;>"), None);
    }

    #[test]
    fn signature_facts_keep_raw_text_and_flag_unparsed() {
        let good = SignatureFacts::parse("<E:Ljava/lang/Object;>Ljava/lang/Object;");
        assert!(good.has_formals());
        assert!(!good.unparsed);
        assert_eq!(good.formal_parameters, vec!["E"]);
        let bad = SignatureFacts::parse("<T:");
        assert!(bad.unparsed);
        assert!(bad.formal_parameters.is_empty());
        assert_eq!(bad.text, "<T:");
    }

    #[test]
    fn class_classification_needs_flags_and_supertype() {
        assert_eq!(
            classify_class(CLASS_ENUM, Some("java/lang/Enum"), false),
            JavaClassKind::Enum
        );
        assert_eq!(
            classify_class(CLASS_INTERFACE | CLASS_ANNOTATION, None, false),
            JavaClassKind::Annotation
        );
        assert_eq!(
            classify_class(CLASS_INTERFACE, None, false),
            JavaClassKind::Interface
        );
        assert_eq!(
            classify_class(CLASS_FINAL, Some("java/lang/Record"), true),
            JavaClassKind::Record
        );
        // ENUM flag without the Enum supertype is not provable.
        assert_eq!(
            classify_class(CLASS_ENUM, Some("java/lang/Object"), false),
            JavaClassKind::Unknown
        );
        // Record attribute without the Record supertype is not provable.
        assert_eq!(
            classify_class(CLASS_FINAL, Some("java/lang/Object"), true),
            JavaClassKind::Unknown
        );
        assert_eq!(
            classify_class(0, Some("java/lang/Object"), false),
            JavaClassKind::Class
        );
    }

    #[test]
    fn method_identities_are_content_derived() {
        let method = JavaMethodSemantic::new(
            "Test",
            "run",
            "()V",
            JavaTypeRef::resolved(
                None,
                "void",
                TypeOrigin::ClassDescriptor,
                TypeResolutionStatus::Resolved,
            ),
            Vec::new(),
            JavaMethodKind::Ordinary,
            JavaModifierSet::from_method_flags(method_flags::PUBLIC),
            SemanticOrigin::from_metadata(Vec::new()),
            SemanticNodeStatus::Complete,
        );
        assert_eq!(method.method_id.as_str(), "method:Test:run:()V");
        assert_eq!(method.declaration_id.as_str(), "decl:Test:method:run:()V");
        assert!(method.accepts_body());
        assert!(JavaMethodKind::Native.has_no_body());
        assert!(!JavaMethodKind::Ordinary.has_no_body());
        assert_eq!(method.descriptor_parameter_count(), 0);
    }

    #[test]
    fn declaration_table_indexes_by_identifier() {
        let mut table = JavaDeclarationTable::default();
        let id = SemanticIdBuilder::declaration_id("Test", "field", "count", "I");
        table.register(
            &id,
            DeclarationRef {
                kind: DeclarationKind::Field,
                owner: Some("Test".into()),
                name: Some("count".into()),
            },
        );
        assert_eq!(table.len(), 1);
        assert!(table.contains(id.as_str()));
        assert_eq!(
            table.lookup(&id).map(|entry| entry.kind),
            Some(DeclarationKind::Field)
        );
        assert!(table.malformed_ids().is_empty());
        table.register(
            &JavaDeclarationId("bad id".into()),
            DeclarationRef {
                kind: DeclarationKind::Class,
                owner: None,
                name: None,
            },
        );
        assert_eq!(table.malformed_ids(), vec!["bad id"]);
    }

    #[test]
    fn declaration_kind_predicates() {
        assert!(DeclarationKind::Enum.is_type());
        assert!(!DeclarationKind::Field.is_type());
        assert_eq!(DeclarationKind::LocalVariable.tag(), "local");
        assert!(JavaMethodKind::Bridge.is_compiler_artifact());
        assert!(JavaMethodKind::Abstract.has_no_body());
    }

    #[test]
    fn primitive_descriptor_chars_map_to_types() {
        assert_eq!(
            primitive_from_descriptor_char('V'),
            None,
            "void is only legal as a return type"
        );
        assert_eq!(
            primitive_from_descriptor_char('J'),
            Some(PrimitiveType::Long)
        );
        assert_eq!(DESCRIPTOR_ORIGIN, TypeOrigin::ClassDescriptor);
    }
}
