//! Class hierarchy abstraction (JRX-M2-005 §11).
//!
//! Reference compatibility needs inheritance facts. Sources are the
//! current class model plus a curated, documented index of stable JDK
//! core API facts (frozen M2 decision 2). Anything outside the known
//! sources yields `Unknown` — never a guessed relation.

use std::collections::{HashSet, VecDeque};

use crate::classfile::structure::ClassFile;

/// Result of a hierarchy relation query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HierarchyRelation {
    /// The relation holds.
    Yes,
    /// The relation provably does not hold.
    No,
    /// Required metadata is unavailable; no conclusion may be drawn.
    Unknown,
}

/// Read-only class hierarchy metadata source.
///
/// `None` means "not known to this source"; `Some(None)` for
/// `super_class` means "known root without a superclass".
pub trait ClassHierarchy {
    /// Direct superclass of an internal class name.
    fn super_class(&self, name: &str) -> Option<Option<String>>;
    /// Direct superinterfaces of an internal class name.
    fn interfaces(&self, name: &str) -> Option<Vec<String>>;
    /// Whether the name denotes an interface.
    fn is_interface(&self, name: &str) -> Option<bool>;

    /// Whether `source` is assignable to `target` (both internal names).
    ///
    /// The default walks supers and interfaces breadth-first with a
    /// visited set and a step budget; any unknown link on an otherwise
    /// unsuccessful walk makes the answer `Unknown`, not `No`.
    fn is_assignable_from(&self, target: &str, source: &str) -> HierarchyRelation {
        if target == source || target == "java/lang/Object" {
            return HierarchyRelation::Yes;
        }
        // A target unknown to this source can never be ruled out: the
        // index is a minimal fact set, not a closed world.
        if self.super_class(target).is_none() {
            return HierarchyRelation::Unknown;
        }
        let mut queue = VecDeque::from([source.to_string()]);
        let mut visited = HashSet::new();
        let mut unknown_link = false;
        let mut steps = 0u32;
        while let Some(name) = queue.pop_front() {
            steps += 1;
            if steps > 1024 || !visited.insert(name.clone()) {
                continue;
            }
            if name == target {
                return HierarchyRelation::Yes;
            }
            match self.super_class(&name) {
                Some(Some(super_name)) => queue.push_back(super_name),
                Some(None) => {}
                None => unknown_link = true,
            }
            match self.interfaces(&name) {
                Some(interfaces) => queue.extend(interfaces),
                None => unknown_link = true,
            }
        }
        if unknown_link {
            HierarchyRelation::Unknown
        } else {
            HierarchyRelation::No
        }
    }
}

/// One curated hierarchy fact.
struct CoreType {
    name: &'static str,
    super_class: Option<&'static str>,
    interfaces: &'static [&'static str],
    is_interface: bool,
}

/// Minimal JDK core metadata index (frozen M2 decision 2).
///
/// Facts are stable public JDK API inheritance relations (JVMS/JDK
/// documentation), not guesses. Deliberately small: types outside this
/// index resolve to Unknown and surface as Metadata diagnostics.
static CORE_TYPES: &[CoreType] = &[
    // java.lang classes
    core("java/lang/Object", None, &[], false),
    core(
        "java/lang/String",
        Some("java/lang/Object"),
        &[
            "java/io/Serializable",
            "java/lang/CharSequence",
            "java/lang/Comparable",
        ],
        false,
    ),
    core(
        "java/lang/Number",
        Some("java/lang/Object"),
        &["java/io/Serializable"],
        false,
    ),
    core(
        "java/lang/Integer",
        Some("java/lang/Number"),
        &["java/lang/Comparable", "java/io/Serializable"],
        false,
    ),
    core(
        "java/lang/Long",
        Some("java/lang/Number"),
        &["java/lang/Comparable", "java/io/Serializable"],
        false,
    ),
    core(
        "java/lang/Float",
        Some("java/lang/Number"),
        &["java/lang/Comparable", "java/io/Serializable"],
        false,
    ),
    core(
        "java/lang/Double",
        Some("java/lang/Number"),
        &["java/lang/Comparable", "java/io/Serializable"],
        false,
    ),
    core(
        "java/lang/Byte",
        Some("java/lang/Number"),
        &["java/lang/Comparable", "java/io/Serializable"],
        false,
    ),
    core(
        "java/lang/Short",
        Some("java/lang/Number"),
        &["java/lang/Comparable", "java/io/Serializable"],
        false,
    ),
    core(
        "java/lang/Boolean",
        Some("java/lang/Object"),
        &["java/lang/Comparable", "java/io/Serializable"],
        false,
    ),
    core(
        "java/lang/Character",
        Some("java/lang/Object"),
        &["java/lang/Comparable", "java/io/Serializable"],
        false,
    ),
    core(
        "java/lang/Throwable",
        Some("java/lang/Object"),
        &["java/io/Serializable"],
        false,
    ),
    core(
        "java/lang/Exception",
        Some("java/lang/Throwable"),
        &[],
        false,
    ),
    core(
        "java/lang/RuntimeException",
        Some("java/lang/Exception"),
        &[],
        false,
    ),
    core("java/lang/Error", Some("java/lang/Throwable"), &[], false),
    core(
        "java/lang/ReflectiveOperationException",
        Some("java/lang/Exception"),
        &[],
        false,
    ),
    core(
        "java/lang/ClassNotFoundException",
        Some("java/lang/ReflectiveOperationException"),
        &[],
        false,
    ),
    core(
        "java/lang/Thread",
        Some("java/lang/Object"),
        &["java/lang/Runnable"],
        false,
    ),
    core(
        "java/lang/AbstractStringBuilder",
        Some("java/lang/Object"),
        &["java/lang/CharSequence", "java/lang/Comparable"],
        false,
    ),
    core(
        "java/lang/StringBuilder",
        Some("java/lang/AbstractStringBuilder"),
        &["java/io/Serializable", "java/lang/CharSequence"],
        false,
    ),
    // java.lang interfaces
    core("java/lang/CharSequence", None, &[], true),
    core("java/lang/Comparable", None, &[], true),
    core("java/lang/Cloneable", None, &[], true),
    core("java/lang/Runnable", None, &[], true),
    core("java/lang/AutoCloseable", None, &[], true),
    core("java/lang/Iterable", None, &[], true),
    // java.io
    core("java/io/Serializable", None, &[], true),
    // java.util
    core("java/util/Iterator", None, &[], true),
    core("java/util/Collection", None, &["java/lang/Iterable"], true),
    core("java/util/List", None, &["java/util/Collection"], true),
    core("java/util/Map", None, &[], true),
    core("java/util/RandomAccess", None, &[], true),
    core(
        "java/util/AbstractCollection",
        Some("java/lang/Object"),
        &["java/util/Collection"],
        false,
    ),
    core(
        "java/util/AbstractList",
        Some("java/util/AbstractCollection"),
        &["java/util/List"],
        false,
    ),
    core(
        "java/util/AbstractMap",
        Some("java/lang/Object"),
        &["java/util/Map"],
        false,
    ),
    core(
        "java/util/ArrayList",
        Some("java/util/AbstractList"),
        &[
            "java/util/List",
            "java/lang/Cloneable",
            "java/io/Serializable",
            "java/util/RandomAccess",
        ],
        false,
    ),
    core(
        "java/util/HashMap",
        Some("java/util/AbstractMap"),
        &[
            "java/util/Map",
            "java/lang/Cloneable",
            "java/io/Serializable",
        ],
        false,
    ),
    core("java/util/Objects", Some("java/lang/Object"), &[], false),
    core("java/util/Optional", Some("java/lang/Object"), &[], false),
    // java.util.function
    core("java/util/function/Function", None, &[], true),
    core("java/util/function/Supplier", None, &[], true),
    core("java/util/function/Consumer", None, &[], true),
    core("java/util/function/BiFunction", None, &[], true),
    core("java/util/function/BiConsumer", None, &[], true),
    core("java/util/function/Predicate", None, &[], true),
];

const fn core(
    name: &'static str,
    super_class: Option<&'static str>,
    interfaces: &'static [&'static str],
    is_interface: bool,
) -> CoreType {
    CoreType {
        name,
        super_class,
        interfaces,
        is_interface,
    }
}

/// Owned overlay entry (current class under analysis).
#[derive(Debug)]
struct OverlayType {
    name: String,
    super_class: Option<String>,
    interfaces: Vec<String>,
    is_interface: bool,
}

/// Default hierarchy: curated JDK core index plus optional overlays for
/// classes present in the analysis input (frozen M2 decision 2).
#[derive(Debug, Default)]
pub struct BuiltinHierarchy {
    overlay: Vec<OverlayType>,
}

impl BuiltinHierarchy {
    /// Core index only.
    pub fn new() -> Self {
        Self::default()
    }

    /// Core index plus the current class facts from a parsed model.
    pub fn with_class_file(class_file: &ClassFile) -> Self {
        let mut hierarchy = Self::new();
        if let Some(name) = class_file.class_name() {
            let super_class = class_file
                .super_class
                .and_then(|index| class_file.constant_pool.class_name(index))
                .map(str::to_string);
            let interfaces = class_file
                .interfaces
                .iter()
                .filter_map(|index| class_file.constant_pool.class_name(*index))
                .map(str::to_string)
                .collect();
            hierarchy.overlay.push(OverlayType {
                name: name.to_string(),
                super_class,
                interfaces,
                is_interface: class_file.access_flags.is_interface(),
            });
        }
        hierarchy
    }

    fn lookup(&self, name: &str) -> Option<&OverlayType> {
        self.overlay.iter().find(|entry| entry.name == name)
    }

    fn core_lookup(name: &str) -> Option<&'static CoreType> {
        CORE_TYPES.iter().find(|entry| entry.name == name)
    }
}

impl ClassHierarchy for BuiltinHierarchy {
    fn super_class(&self, name: &str) -> Option<Option<String>> {
        if let Some(entry) = self.lookup(name) {
            return Some(entry.super_class.clone());
        }
        Self::core_lookup(name).map(|entry| entry.super_class.map(str::to_string))
    }

    fn interfaces(&self, name: &str) -> Option<Vec<String>> {
        if let Some(entry) = self.lookup(name) {
            return Some(entry.interfaces.clone());
        }
        Self::core_lookup(name)
            .map(|entry| entry.interfaces.iter().map(|s| (*s).to_string()).collect())
    }

    fn is_interface(&self, name: &str) -> Option<bool> {
        if let Some(entry) = self.lookup(name) {
            return Some(entry.is_interface);
        }
        Self::core_lookup(name).map(|entry| entry.is_interface)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::ClassBuilder;

    #[test]
    fn core_relations_are_known() {
        let hierarchy = BuiltinHierarchy::new();
        assert_eq!(
            hierarchy.is_assignable_from("java/lang/Object", "java/lang/String"),
            HierarchyRelation::Yes
        );
        assert_eq!(
            hierarchy.is_assignable_from("java/lang/CharSequence", "java/lang/String"),
            HierarchyRelation::Yes
        );
        assert_eq!(
            hierarchy.is_assignable_from("java/util/List", "java/util/ArrayList"),
            HierarchyRelation::Yes
        );
        assert_eq!(
            hierarchy.is_assignable_from("java/lang/Throwable", "java/lang/RuntimeException"),
            HierarchyRelation::Yes
        );
        assert_eq!(
            hierarchy.is_assignable_from("java/lang/String", "java/lang/Integer"),
            HierarchyRelation::No
        );
        assert_eq!(
            hierarchy.is_assignable_from("java/lang/String", "java/lang/String"),
            HierarchyRelation::Yes
        );
    }

    #[test]
    fn unknown_types_stay_unknown() {
        let hierarchy = BuiltinHierarchy::new();
        assert_eq!(
            hierarchy.is_assignable_from("java/lang/Object", "com/example/Mystery"),
            HierarchyRelation::Yes // everything is assignable to Object
        );
        assert_eq!(
            hierarchy.is_assignable_from("com/example/Mystery", "java/lang/String"),
            HierarchyRelation::Unknown
        );
        assert_eq!(
            hierarchy.is_assignable_from("com/example/A", "com/example/B"),
            HierarchyRelation::Unknown
        );
        assert_eq!(hierarchy.super_class("com/example/Mystery"), None);
        assert_eq!(hierarchy.is_interface("com/example/Mystery"), None);
    }

    #[test]
    fn current_class_overlay_participates() {
        let mut builder = ClassBuilder::minimal();
        let interface = builder.class("java/lang/Runnable");
        builder.interfaces.push(interface);
        let class = ClassParser::parse(&builder.build(), &ParseOptions::default())
            .unwrap()
            .class_file;
        let hierarchy = BuiltinHierarchy::with_class_file(&class);
        assert_eq!(
            hierarchy.is_assignable_from("java/lang/Runnable", "Test"),
            HierarchyRelation::Yes
        );
        assert_eq!(
            hierarchy.is_assignable_from("java/lang/Object", "Test"),
            HierarchyRelation::Yes
        );
        assert_eq!(hierarchy.is_interface("Test"), Some(false));
    }

    #[test]
    fn cyclic_overlay_terminates() {
        let mut hierarchy = BuiltinHierarchy::new();
        hierarchy.overlay.push(OverlayType {
            name: "A".to_string(),
            super_class: Some("B".to_string()),
            interfaces: Vec::new(),
            is_interface: false,
        });
        hierarchy.overlay.push(OverlayType {
            name: "B".to_string(),
            super_class: Some("A".to_string()),
            interfaces: Vec::new(),
            is_interface: false,
        });
        assert_eq!(
            hierarchy.is_assignable_from("java/lang/String", "A"),
            HierarchyRelation::No
        );
    }

    #[test]
    fn interface_flags_are_factual() {
        let hierarchy = BuiltinHierarchy::new();
        assert_eq!(hierarchy.is_interface("java/util/List"), Some(true));
        assert_eq!(hierarchy.is_interface("java/util/ArrayList"), Some(false));
        assert_eq!(hierarchy.is_interface("java/lang/Object"), Some(false));
    }
}
