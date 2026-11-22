//! Test-only class file builder for unit and integration fixtures.
//!
//! Assembles syntactically controlled class files byte-by-byte so tests can
//! exercise exact format layouts, including malformed variants. Never used
//! by production code.

#![cfg(test)]
// Builder surface grows with later M1 stages; not every helper is used yet.
#![allow(dead_code)]

/// Constant pool entry description used by [`ClassBuilder`].
#[derive(Debug, Clone)]
pub enum CpEntry {
    Utf8(String),
    Integer(u32),
    Float(u32),
    Long(u64),
    Double(u64),
    Class(u16),
    String(u16),
    Fieldref(u16, u16),
    Methodref(u16, u16),
    InterfaceMethodref(u16, u16),
    NameAndType(u16, u16),
    MethodHandle(u8, u16),
    MethodType(u16),
    Dynamic(u16, u16),
    InvokeDynamic(u16, u16),
    Module(u16),
    Package(u16),
}

/// A field or method description with raw attributes.
#[derive(Debug, Clone)]
pub struct Member {
    pub access_flags: u16,
    pub name: String,
    pub descriptor: String,
    pub attributes: Vec<(String, Vec<u8>)>,
}

/// Byte-level class file builder.
#[derive(Debug, Clone)]
pub struct ClassBuilder {
    pub major: u16,
    pub minor: u16,
    pub entries: Vec<CpEntry>,
    pub access_flags: u16,
    pub this_class: u16,
    pub super_class: u16,
    pub interfaces: Vec<u16>,
    pub fields: Vec<Member>,
    pub methods: Vec<Member>,
    pub attributes: Vec<(String, Vec<u8>)>,
}

impl ClassBuilder {
    /// A minimal class `Test` extending `java/lang/Object` at Java 8.
    pub fn minimal() -> Self {
        let mut builder = Self {
            major: 52,
            minor: 0,
            entries: Vec::new(),
            access_flags: 0x0021, // public super
            this_class: 0,
            super_class: 0,
            interfaces: Vec::new(),
            fields: Vec::new(),
            methods: Vec::new(),
            attributes: Vec::new(),
        };
        builder.this_class = builder.class("Test");
        builder.super_class = builder.class("java/lang/Object");
        builder
    }

    /// Appends a Utf8 entry, returning its 1-based index.
    pub fn utf8(&mut self, text: &str) -> u16 {
        self.push(CpEntry::Utf8(text.to_string()))
    }

    /// Appends a Class entry for the internal name, adding its Utf8 entry.
    pub fn class(&mut self, name: &str) -> u16 {
        let name_index = self.utf8(name);
        self.push(CpEntry::Class(name_index))
    }

    /// Appends a NameAndType entry, adding both Utf8 entries.
    pub fn name_and_type(&mut self, name: &str, descriptor: &str) -> u16 {
        let name_index = self.utf8(name);
        let descriptor_index = self.utf8(descriptor);
        self.push(CpEntry::NameAndType(name_index, descriptor_index))
    }

    /// Appends a Methodref entry.
    pub fn methodref(&mut self, class_index: u16, name_and_type_index: u16) -> u16 {
        self.push(CpEntry::Methodref(class_index, name_and_type_index))
    }

    /// Appends a raw entry, returning its 1-based index (double slots count).
    pub fn push(&mut self, entry: CpEntry) -> u16 {
        let index = self.next_index();
        self.entries.push(entry);
        index
    }

    fn next_index(&self) -> u16 {
        let mut index: u16 = 1;
        for entry in &self.entries {
            index += slot_width(entry);
        }
        index
    }

    /// Adds a field with raw attributes.
    pub fn field(
        &mut self,
        access_flags: u16,
        name: &str,
        descriptor: &str,
        attributes: Vec<(String, Vec<u8>)>,
    ) {
        self.fields.push(Member {
            access_flags,
            name: name.to_string(),
            descriptor: descriptor.to_string(),
            attributes,
        });
    }

    /// Adds a method with raw attributes.
    pub fn method(
        &mut self,
        access_flags: u16,
        name: &str,
        descriptor: &str,
        attributes: Vec<(String, Vec<u8>)>,
    ) {
        self.methods.push(Member {
            access_flags,
            name: name.to_string(),
            descriptor: descriptor.to_string(),
            attributes,
        });
    }

    /// Adds a class-level attribute with a raw payload.
    pub fn attribute(&mut self, name: &str, payload: Vec<u8>) {
        self.attributes.push((name.to_string(), payload));
    }

    /// Serializes the class file bytes.
    pub fn build(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&0xCAFE_BABEu32.to_be_bytes());
        out.extend_from_slice(&self.minor.to_be_bytes());
        out.extend_from_slice(&self.major.to_be_bytes());

        // Constant pool: resolve member/attribute name indices first.
        let mut entries = self.entries.clone();
        let mut intern = |entries: &mut Vec<CpEntry>, text: &str| -> u16 {
            let mut index: u16 = 1;
            for entry in entries.iter() {
                if let CpEntry::Utf8(existing) = entry
                    && existing == text
                {
                    return index;
                }
                index += slot_width(entry);
            }
            entries.push(CpEntry::Utf8(text.to_string()));
            index
        };
        let mut field_indices = Vec::new();
        for field in &self.fields {
            let name = intern(&mut entries, &field.name);
            let descriptor = intern(&mut entries, &field.descriptor);
            let attrs = Self::attribute_indices(&mut entries, &field.attributes, &mut intern);
            field_indices.push((name, descriptor, attrs));
        }
        let mut method_indices = Vec::new();
        for method in &self.methods {
            let name = intern(&mut entries, &method.name);
            let descriptor = intern(&mut entries, &method.descriptor);
            let attrs = Self::attribute_indices(&mut entries, &method.attributes, &mut intern);
            method_indices.push((name, descriptor, attrs));
        }
        let class_attrs = Self::attribute_indices(&mut entries, &self.attributes, &mut intern);

        // Count slots (Long/Double take two).
        let mut count: u16 = 1;
        for entry in &entries {
            count += slot_width(entry);
        }
        out.extend_from_slice(&count.to_be_bytes());
        for entry in &entries {
            match entry {
                CpEntry::Utf8(text) => {
                    out.push(1);
                    out.extend_from_slice(&(text.len() as u16).to_be_bytes());
                    out.extend_from_slice(text.as_bytes());
                }
                CpEntry::Integer(bits) => {
                    out.push(3);
                    out.extend_from_slice(&bits.to_be_bytes());
                }
                CpEntry::Float(bits) => {
                    out.push(4);
                    out.extend_from_slice(&bits.to_be_bytes());
                }
                CpEntry::Long(bits) => {
                    out.push(5);
                    out.extend_from_slice(&bits.to_be_bytes());
                }
                CpEntry::Double(bits) => {
                    out.push(6);
                    out.extend_from_slice(&bits.to_be_bytes());
                }
                CpEntry::Class(i) => {
                    out.push(7);
                    out.extend_from_slice(&i.to_be_bytes());
                }
                CpEntry::String(i) => {
                    out.push(8);
                    out.extend_from_slice(&i.to_be_bytes());
                }
                CpEntry::Fieldref(c, n) => {
                    out.push(9);
                    out.extend_from_slice(&c.to_be_bytes());
                    out.extend_from_slice(&n.to_be_bytes());
                }
                CpEntry::Methodref(c, n) => {
                    out.push(10);
                    out.extend_from_slice(&c.to_be_bytes());
                    out.extend_from_slice(&n.to_be_bytes());
                }
                CpEntry::InterfaceMethodref(c, n) => {
                    out.push(11);
                    out.extend_from_slice(&c.to_be_bytes());
                    out.extend_from_slice(&n.to_be_bytes());
                }
                CpEntry::NameAndType(n, d) => {
                    out.push(12);
                    out.extend_from_slice(&n.to_be_bytes());
                    out.extend_from_slice(&d.to_be_bytes());
                }
                CpEntry::MethodHandle(kind, i) => {
                    out.push(15);
                    out.push(*kind);
                    out.extend_from_slice(&i.to_be_bytes());
                }
                CpEntry::MethodType(i) => {
                    out.push(16);
                    out.extend_from_slice(&i.to_be_bytes());
                }
                CpEntry::Dynamic(b, n) => {
                    out.push(17);
                    out.extend_from_slice(&b.to_be_bytes());
                    out.extend_from_slice(&n.to_be_bytes());
                }
                CpEntry::InvokeDynamic(b, n) => {
                    out.push(18);
                    out.extend_from_slice(&b.to_be_bytes());
                    out.extend_from_slice(&n.to_be_bytes());
                }
                CpEntry::Module(i) => {
                    out.push(19);
                    out.extend_from_slice(&i.to_be_bytes());
                }
                CpEntry::Package(i) => {
                    out.push(20);
                    out.extend_from_slice(&i.to_be_bytes());
                }
            }
        }

        out.extend_from_slice(&self.access_flags.to_be_bytes());
        out.extend_from_slice(&self.this_class.to_be_bytes());
        out.extend_from_slice(&self.super_class.to_be_bytes());
        out.extend_from_slice(&(self.interfaces.len() as u16).to_be_bytes());
        for interface in &self.interfaces {
            out.extend_from_slice(&interface.to_be_bytes());
        }

        out.extend_from_slice(&(self.fields.len() as u16).to_be_bytes());
        for (field, (name, descriptor, attrs)) in self.fields.iter().zip(&field_indices) {
            out.extend_from_slice(&field.access_flags.to_be_bytes());
            out.extend_from_slice(&name.to_be_bytes());
            out.extend_from_slice(&descriptor.to_be_bytes());
            Self::write_attributes(&mut out, &field.attributes, attrs);
        }
        out.extend_from_slice(&(self.methods.len() as u16).to_be_bytes());
        for (method, (name, descriptor, attrs)) in self.methods.iter().zip(&method_indices) {
            out.extend_from_slice(&method.access_flags.to_be_bytes());
            out.extend_from_slice(&name.to_be_bytes());
            out.extend_from_slice(&descriptor.to_be_bytes());
            Self::write_attributes(&mut out, &method.attributes, attrs);
        }
        Self::write_attributes(&mut out, &self.attributes, &class_attrs);
        out
    }

    fn attribute_indices(
        entries: &mut Vec<CpEntry>,
        attributes: &[(String, Vec<u8>)],
        intern: &mut impl FnMut(&mut Vec<CpEntry>, &str) -> u16,
    ) -> Vec<u16> {
        attributes
            .iter()
            .map(|(name, _)| intern(entries, name))
            .collect()
    }

    fn write_attributes(out: &mut Vec<u8>, attributes: &[(String, Vec<u8>)], indices: &[u16]) {
        out.extend_from_slice(&(attributes.len() as u16).to_be_bytes());
        for ((_, payload), name_index) in attributes.iter().zip(indices) {
            out.extend_from_slice(&name_index.to_be_bytes());
            out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            out.extend_from_slice(payload);
        }
    }
}

/// Slot width of a builder entry (Long/Double occupy two slots).
fn slot_width(entry: &CpEntry) -> u16 {
    if matches!(entry, CpEntry::Long(_) | CpEntry::Double(_)) {
        2
    } else {
        1
    }
}

/// Builds a Code attribute payload.
pub fn code_payload(
    max_stack: u16,
    max_locals: u16,
    code: &[u8],
    exception_table: &[(u16, u16, u16, u16)],
    attributes: &[(u16, Vec<u8>)],
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&max_stack.to_be_bytes());
    out.extend_from_slice(&max_locals.to_be_bytes());
    out.extend_from_slice(&(code.len() as u32).to_be_bytes());
    out.extend_from_slice(code);
    out.extend_from_slice(&(exception_table.len() as u16).to_be_bytes());
    for (start, end, handler, catch_type) in exception_table {
        out.extend_from_slice(&start.to_be_bytes());
        out.extend_from_slice(&end.to_be_bytes());
        out.extend_from_slice(&handler.to_be_bytes());
        out.extend_from_slice(&catch_type.to_be_bytes());
    }
    out.extend_from_slice(&(attributes.len() as u16).to_be_bytes());
    for (name_index, payload) in attributes {
        out.extend_from_slice(&name_index.to_be_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(payload);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::binary::ClassReader;
    use crate::classfile::constant_pool::parse_constant_pool;
    use crate::classfile::header::parse_header;
    use crate::classfile::limits::{AllocationBudget, ParseLimits};

    #[test]
    fn minimal_builder_produces_parseable_header_and_pool() {
        let bytes = ClassBuilder::minimal().build();
        let mut reader = ClassReader::new(&bytes);
        let header = parse_header(&mut reader).unwrap();
        assert_eq!(header.version.major, 52);
        let mut budget = AllocationBudget::new(1024 * 1024);
        let pool =
            parse_constant_pool(&mut reader, 52, &ParseLimits::default(), &mut budget).unwrap();
        assert_eq!(
            pool.class_name(crate::classfile::ConstantPoolIndex(2)),
            Some("Test")
        );
    }

    #[test]
    fn double_slot_indices_are_accounted() {
        let mut builder = ClassBuilder::minimal();
        let long_index = builder.push(CpEntry::Long(1));
        let after = builder.utf8("after");
        assert_eq!(after, long_index + 2);
        let bytes = builder.build();
        let mut reader = ClassReader::new(&bytes);
        parse_header(&mut reader).unwrap();
        let mut budget = AllocationBudget::new(1024 * 1024);
        let pool =
            parse_constant_pool(&mut reader, 52, &ParseLimits::default(), &mut budget).unwrap();
        assert!(
            pool.get(crate::classfile::ConstantPoolIndex(long_index))
                .is_some()
        );
        assert!(!pool.is_usable(crate::classfile::ConstantPoolIndex(long_index + 1)));
        assert_eq!(
            pool.utf8(crate::classfile::ConstantPoolIndex(after)),
            Some("after")
        );
    }
}
