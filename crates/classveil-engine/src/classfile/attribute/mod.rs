//! Attribute framework (JRX-M1-006).
//!
//! Every attribute is parsed inside a length-isolated sub-reader so nested
//! parsing can never consume bytes beyond the declared region. Unknown
//! attributes are preserved losslessly (name, length, offset, raw bytes).

use serde::Serialize;

use super::binary::ClassReader;
use super::constant_pool::{ConstantPool, ConstantPoolIndex};
use super::error::ClassParseError;
use super::limits::{AllocationBudget, ParseLimits};

/// Structure that owns an attribute (JRX-M1-006 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AttributeOwner {
    /// Class-level attribute list.
    Class,
    /// Field attribute list.
    Field,
    /// Method attribute list.
    Method,
    /// Code attribute nested list.
    Code,
    /// Record component attribute list.
    RecordComponent,
}

impl AttributeOwner {
    /// Static label used in diagnostics.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Class => "Class",
            Self::Field => "Field",
            Self::Method => "Method",
            Self::Code => "Code",
            Self::RecordComponent => "RecordComponent",
        }
    }

    fn context(self) -> &'static str {
        match self {
            Self::Class => "Class Attributes",
            Self::Field => "Field Attributes",
            Self::Method => "Method Attributes",
            Self::Code => "Code Attributes",
            Self::RecordComponent => "RecordComponent Attributes",
        }
    }
}

/// Owned raw attribute payload with its file offset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RawAttributeData {
    /// Absolute file offset of the payload (after the 6-byte header).
    pub offset: u64,
    /// Original payload bytes.
    pub bytes: Vec<u8>,
}

/// An attribute whose name is not recognized; content is never interpreted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnknownAttribute {
    /// Preserved raw content and offset.
    pub raw_info: RawAttributeData,
}

/// Typed or raw attribute content.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum AttributeKind {
    /// Unrecognized attribute, preserved as raw bytes.
    Unknown(UnknownAttribute),
}

/// One parsed attribute with header metadata.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AttributeInfo {
    /// Constant pool index of the attribute name.
    pub name_index: ConstantPoolIndex,
    /// Resolved attribute name.
    pub name: String,
    /// Declared payload length from the header.
    pub declared_length: u32,
    /// Absolute file offset of the attribute header.
    pub offset: u64,
    /// Typed or raw content.
    pub kind: AttributeKind,
}

/// Parses an attribute list within the current reader region.
///
/// This generic stage preserves every attribute as raw data; typed dispatch
/// for standard attributes layers on top of the same length isolation.
pub fn parse_attributes(
    reader: &mut ClassReader<'_>,
    owner: AttributeOwner,
    pool: &ConstantPool,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
) -> Result<Vec<AttributeInfo>, ClassParseError> {
    reader.set_context(owner.context());
    let count = reader.read_u2()?;
    if u32::from(count) > limits.max_attributes {
        return Err(ClassParseError::ResourceLimitExceeded {
            resource: "attributes".to_string(),
        });
    }
    budget.charge(u64::from(count) * std::mem::size_of::<AttributeInfo>() as u64)?;
    let mut attributes = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let offset = reader.offset();
        let name_index = ConstantPoolIndex(reader.read_u2()?);
        let declared_length = reader.read_u4()?;
        let name = pool
            .utf8(name_index)
            .ok_or_else(|| ClassParseError::AttributeParseFailed {
                name: format!("#{}", name_index.0),
                offset,
                reason: "attribute name index does not resolve to a Utf8 entry".to_string(),
            })?
            .to_string();
        let mut region =
            reader.sub_reader_with_context(declared_length as usize, owner.context())?;
        budget.charge(u64::from(declared_length))?;
        let payload_offset = region.offset();
        let bytes = region.read_bytes(declared_length as usize)?.to_vec();
        attributes.push(AttributeInfo {
            name_index,
            name,
            declared_length,
            offset,
            kind: AttributeKind::Unknown(UnknownAttribute {
                raw_info: RawAttributeData {
                    offset: payload_offset,
                    bytes,
                },
            }),
        });
    }
    Ok(attributes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::testutil::ClassBuilder;

    fn pool_with(names: &[&str]) -> ConstantPool {
        let mut builder = ClassBuilder::minimal();
        for name in names {
            builder.utf8(name);
        }
        let bytes = builder.build();
        let mut reader = ClassReader::new(&bytes);
        crate::classfile::header::parse_header(&mut reader).unwrap();
        let mut budget = AllocationBudget::new(1024 * 1024);
        crate::classfile::constant_pool::parse_constant_pool(
            &mut reader,
            52,
            &ParseLimits::default(),
            &mut budget,
        )
        .unwrap()
    }

    fn index_of(pool: &ConstantPool, text: &str) -> u16 {
        pool.entries()
            .find(|(_, e)| {
                matches!(e, crate::classfile::ConstantPoolEntry::Utf8 { value, .. } if value == text)
            })
            .map(|(i, _)| i.0)
            .unwrap()
    }

    fn attribute_list(entries: &[(u16, &[u8])]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(entries.len() as u16).to_be_bytes());
        for (name_index, payload) in entries {
            bytes.extend_from_slice(&name_index.to_be_bytes());
            bytes.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            bytes.extend_from_slice(payload);
        }
        bytes
    }

    #[test]
    fn preserves_unknown_attributes_losslessly() {
        let pool = pool_with(&["CustomAttr"]);
        let name_index = index_of(&pool, "CustomAttr");
        let bytes = attribute_list(&[(name_index, &[1, 2, 3])]);
        let mut reader = ClassReader::new(&bytes);
        let mut budget = AllocationBudget::new(1024 * 1024);
        let attributes = parse_attributes(
            &mut reader,
            AttributeOwner::Class,
            &pool,
            &ParseLimits::default(),
            &mut budget,
        )
        .unwrap();
        assert_eq!(attributes.len(), 1);
        let attribute = &attributes[0];
        assert_eq!(attribute.name, "CustomAttr");
        assert_eq!(attribute.declared_length, 3);
        assert_eq!(attribute.offset, 2);
        match &attribute.kind {
            AttributeKind::Unknown(unknown) => {
                assert_eq!(unknown.raw_info.bytes, vec![1, 2, 3]);
                assert_eq!(unknown.raw_info.offset, 8);
            }
        }
        assert!(reader.is_empty());
    }

    #[test]
    fn zero_length_attribute_is_preserved() {
        let pool = pool_with(&["Synthetic"]);
        let name_index = index_of(&pool, "Synthetic");
        let bytes = attribute_list(&[(name_index, &[])]);
        let mut reader = ClassReader::new(&bytes);
        let mut budget = AllocationBudget::new(1024 * 1024);
        let attributes = parse_attributes(
            &mut reader,
            AttributeOwner::Method,
            &pool,
            &ParseLimits::default(),
            &mut budget,
        )
        .unwrap();
        assert_eq!(attributes[0].declared_length, 0);
    }

    #[test]
    fn invalid_name_index_is_fatal() {
        let pool = pool_with(&[]);
        let bytes = attribute_list(&[(999, &[0])]);
        let mut reader = ClassReader::new(&bytes);
        let mut budget = AllocationBudget::new(1024 * 1024);
        let error = parse_attributes(
            &mut reader,
            AttributeOwner::Class,
            &pool,
            &ParseLimits::default(),
            &mut budget,
        )
        .unwrap_err();
        assert_eq!(error.code(), "CV-ENG-ATT-001");
    }

    #[test]
    fn length_beyond_input_is_truncation() {
        let pool = pool_with(&["X"]);
        let name_index = index_of(&pool, "X");
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&1u16.to_be_bytes());
        bytes.extend_from_slice(&name_index.to_be_bytes());
        bytes.extend_from_slice(&100u32.to_be_bytes());
        bytes.extend_from_slice(&[0u8; 4]);
        let mut reader = ClassReader::new(&bytes);
        let mut budget = AllocationBudget::new(1024 * 1024);
        let error = parse_attributes(
            &mut reader,
            AttributeOwner::Field,
            &pool,
            &ParseLimits::default(),
            &mut budget,
        )
        .unwrap_err();
        assert!(matches!(error, ClassParseError::TruncatedInput { .. }));
    }
}
