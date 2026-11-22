//! Constant pool model and parsing (JRX-M1-004).
//!
//! All 17 standard tags are supported with strong-typed indices, double-slot
//! accounting for Long/Double, strict Modified UTF-8 decoding and version
//! gates. Cross references stay as indices; reference validity is checked by
//! the post-parse validator. Unknown tags are rejected because their length
//! and internal structure cannot be determined (JRX-M1-001 §7.3).

use serde::Serialize;

use super::binary::ClassReader;
use super::error::ClassParseError;
use super::limits::{AllocationBudget, ParseLimits};
use super::version::constant_tag_minimum_major;

/// Strong-typed constant pool index (1-based; 0 is never valid).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct ConstantPoolIndex(pub u16);

/// One constant pool slot.
///
/// `Unusable` marks index 0 and the phantom second slot of Long/Double
/// entries; such slots must never be referenced (JRX-M1-004 §4).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum ConstantPoolEntry {
    /// CONSTANT_Utf8 (tag 1). Decoded value plus original MUTF-8 bytes.
    Utf8 {
        /// Decoded string value.
        value: String,
        /// Original Modified UTF-8 bytes, preserved losslessly.
        raw: Vec<u8>,
    },
    /// CONSTANT_Integer (tag 3), original bit pattern.
    Integer {
        /// Raw 32-bit pattern.
        bits: u32,
    },
    /// CONSTANT_Float (tag 4), original bit pattern (no NaN normalization).
    Float {
        /// Raw 32-bit pattern.
        bits: u32,
    },
    /// CONSTANT_Long (tag 5), occupies two slots.
    Long {
        /// Raw 64-bit pattern.
        bits: u64,
    },
    /// CONSTANT_Double (tag 6), occupies two slots, original bit pattern.
    Double {
        /// Raw 64-bit pattern.
        bits: u64,
    },
    /// CONSTANT_Class (tag 7).
    Class {
        /// Index of the Utf8 entry holding the internal class name.
        name_index: ConstantPoolIndex,
    },
    /// CONSTANT_String (tag 8).
    String {
        /// Index of the Utf8 entry holding the string content.
        string_index: ConstantPoolIndex,
    },
    /// CONSTANT_Fieldref (tag 9).
    Fieldref {
        /// Index of the Class entry.
        class_index: ConstantPoolIndex,
        /// Index of the NameAndType entry.
        name_and_type_index: ConstantPoolIndex,
    },
    /// CONSTANT_Methodref (tag 10).
    Methodref {
        /// Index of the Class entry.
        class_index: ConstantPoolIndex,
        /// Index of the NameAndType entry.
        name_and_type_index: ConstantPoolIndex,
    },
    /// CONSTANT_InterfaceMethodref (tag 11).
    InterfaceMethodref {
        /// Index of the Class entry.
        class_index: ConstantPoolIndex,
        /// Index of the NameAndType entry.
        name_and_type_index: ConstantPoolIndex,
    },
    /// CONSTANT_NameAndType (tag 12).
    NameAndType {
        /// Index of the Utf8 entry holding the member name.
        name_index: ConstantPoolIndex,
        /// Index of the Utf8 entry holding the descriptor.
        descriptor_index: ConstantPoolIndex,
    },
    /// CONSTANT_MethodHandle (tag 15, Java 7+).
    MethodHandle {
        /// Reference kind (1–9 per JVMS).
        reference_kind: u8,
        /// Index of the referenced member entry.
        reference_index: ConstantPoolIndex,
    },
    /// CONSTANT_MethodType (tag 16, Java 7+).
    MethodType {
        /// Index of the Utf8 entry holding the method descriptor.
        descriptor_index: ConstantPoolIndex,
    },
    /// CONSTANT_Dynamic (tag 17, Java 11+).
    Dynamic {
        /// Index into the BootstrapMethods attribute.
        bootstrap_method_attr_index: u16,
        /// Index of the NameAndType entry.
        name_and_type_index: ConstantPoolIndex,
    },
    /// CONSTANT_InvokeDynamic (tag 18, Java 7+).
    InvokeDynamic {
        /// Index into the BootstrapMethods attribute.
        bootstrap_method_attr_index: u16,
        /// Index of the NameAndType entry.
        name_and_type_index: ConstantPoolIndex,
    },
    /// CONSTANT_Module (tag 19, Java 9+).
    Module {
        /// Index of the Utf8 entry holding the module name.
        name_index: ConstantPoolIndex,
    },
    /// CONSTANT_Package (tag 20, Java 9+).
    Package {
        /// Index of the Utf8 entry holding the package name.
        name_index: ConstantPoolIndex,
    },
    /// Index 0 placeholder or phantom second slot of Long/Double.
    Unusable,
}

impl ConstantPoolEntry {
    /// The JVMS tag byte, or `None` for unusable slots.
    pub fn tag(&self) -> Option<u8> {
        match self {
            Self::Utf8 { .. } => Some(1),
            Self::Integer { .. } => Some(3),
            Self::Float { .. } => Some(4),
            Self::Long { .. } => Some(5),
            Self::Double { .. } => Some(6),
            Self::Class { .. } => Some(7),
            Self::String { .. } => Some(8),
            Self::Fieldref { .. } => Some(9),
            Self::Methodref { .. } => Some(10),
            Self::InterfaceMethodref { .. } => Some(11),
            Self::NameAndType { .. } => Some(12),
            Self::MethodHandle { .. } => Some(15),
            Self::MethodType { .. } => Some(16),
            Self::Dynamic { .. } => Some(17),
            Self::InvokeDynamic { .. } => Some(18),
            Self::Module { .. } => Some(19),
            Self::Package { .. } => Some(20),
            Self::Unusable => None,
        }
    }

    /// Whether this entry occupies two constant pool slots.
    pub fn is_double_slot(&self) -> bool {
        matches!(self, Self::Long { .. } | Self::Double { .. })
    }

    /// Whether this slot can be referenced.
    pub fn is_usable(&self) -> bool {
        !matches!(self, Self::Unusable)
    }
}

/// Parsed constant pool with 1-based slot addressing.
#[derive(Debug, Clone, Serialize)]
pub struct ConstantPool {
    /// Slot storage; `slots[i]` corresponds to constant pool index `i`.
    slots: Vec<ConstantPoolEntry>,
}

impl ConstantPool {
    /// The `constant_pool_count` value (one past the highest valid index).
    pub fn count(&self) -> u16 {
        self.slots.len() as u16
    }

    /// Raw slot access, including unusable slots.
    pub fn slot(&self, index: ConstantPoolIndex) -> Option<&ConstantPoolEntry> {
        self.slots.get(index.0 as usize)
    }

    /// Usable entry access; `None` for out-of-range or unusable slots.
    pub fn get(&self, index: ConstantPoolIndex) -> Option<&ConstantPoolEntry> {
        self.slot(index).filter(|entry| entry.is_usable())
    }

    /// Whether the index addresses a usable entry.
    pub fn is_usable(&self, index: ConstantPoolIndex) -> bool {
        self.get(index).is_some()
    }

    /// Resolves a Utf8 entry to its string value.
    pub fn utf8(&self, index: ConstantPoolIndex) -> Option<&str> {
        match self.get(index)? {
            ConstantPoolEntry::Utf8 { value, .. } => Some(value),
            _ => None,
        }
    }

    /// Resolves a Class entry to its internal class name.
    pub fn class_name(&self, index: ConstantPoolIndex) -> Option<&str> {
        match self.get(index)? {
            ConstantPoolEntry::Class { name_index } => self.utf8(*name_index),
            _ => None,
        }
    }

    /// Iterates over usable entries with their indices, in pool order.
    pub fn entries(&self) -> impl Iterator<Item = (ConstantPoolIndex, &ConstantPoolEntry)> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.is_usable())
            .map(|(i, entry)| (ConstantPoolIndex(i as u16), entry))
    }
}

/// Parses the constant pool following the class header.
pub fn parse_constant_pool(
    reader: &mut ClassReader<'_>,
    major: u16,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
) -> Result<ConstantPool, ClassParseError> {
    let pool_reader = reader;
    pool_reader.set_context("ConstantPool");
    let count = pool_reader.read_u2()?;
    if count == 0 {
        return Err(ClassParseError::InvalidStructure {
            reason: "constant_pool_count must be at least 1".to_string(),
        });
    }
    if u32::from(count) > limits.max_constant_pool_entries {
        return Err(ClassParseError::ResourceLimitExceeded {
            resource: "constant_pool_entries".to_string(),
        });
    }

    budget.charge(u64::from(count) * std::mem::size_of::<ConstantPoolEntry>() as u64)?;
    let mut slots = Vec::with_capacity(count as usize);
    slots.push(ConstantPoolEntry::Unusable); // index 0 is never valid

    let mut index: u16 = 1;
    while index < count {
        let entry_offset = pool_reader.offset();
        let tag = pool_reader.read_u1()?;
        if let Some(required_major) = constant_tag_minimum_major(tag)
            && major < required_major
        {
            return Err(ClassParseError::ConstantPoolVersionGate {
                index,
                tag,
                required_major,
                major,
            });
        }
        let entry = parse_entry(pool_reader, tag, index, entry_offset, budget)?;
        let double_slot = entry.is_double_slot();
        slots.push(entry);
        index += 1;
        if double_slot {
            if index >= count {
                return Err(ClassParseError::InvalidStructure {
                    reason: format!(
                        "double-slot entry at index {} exceeds constant_pool_count {count}",
                        index - 1
                    ),
                });
            }
            slots.push(ConstantPoolEntry::Unusable);
            index += 1;
        }
    }

    Ok(ConstantPool { slots })
}

fn parse_entry(
    reader: &mut ClassReader<'_>,
    tag: u8,
    index: u16,
    entry_offset: u64,
    budget: &mut AllocationBudget,
) -> Result<ConstantPoolEntry, ClassParseError> {
    let entry = match tag {
        1 => {
            let length = reader.read_u2()? as usize;
            let raw = reader.read_bytes(length)?;
            let value = decode_modified_utf8(raw).ok_or(ClassParseError::InvalidModifiedUtf8 {
                index,
                offset: entry_offset,
            })?;
            budget.charge(raw.len() as u64 + value.len() as u64)?;
            ConstantPoolEntry::Utf8 {
                value,
                raw: raw.to_vec(),
            }
        }
        3 => ConstantPoolEntry::Integer {
            bits: reader.read_u4()?,
        },
        4 => ConstantPoolEntry::Float {
            bits: reader.read_u4()?,
        },
        5 => ConstantPoolEntry::Long {
            bits: reader.read_u8()?,
        },
        6 => ConstantPoolEntry::Double {
            bits: reader.read_u8()?,
        },
        7 => ConstantPoolEntry::Class {
            name_index: ConstantPoolIndex(reader.read_u2()?),
        },
        8 => ConstantPoolEntry::String {
            string_index: ConstantPoolIndex(reader.read_u2()?),
        },
        9 => ConstantPoolEntry::Fieldref {
            class_index: ConstantPoolIndex(reader.read_u2()?),
            name_and_type_index: ConstantPoolIndex(reader.read_u2()?),
        },
        10 => ConstantPoolEntry::Methodref {
            class_index: ConstantPoolIndex(reader.read_u2()?),
            name_and_type_index: ConstantPoolIndex(reader.read_u2()?),
        },
        11 => ConstantPoolEntry::InterfaceMethodref {
            class_index: ConstantPoolIndex(reader.read_u2()?),
            name_and_type_index: ConstantPoolIndex(reader.read_u2()?),
        },
        12 => ConstantPoolEntry::NameAndType {
            name_index: ConstantPoolIndex(reader.read_u2()?),
            descriptor_index: ConstantPoolIndex(reader.read_u2()?),
        },
        15 => ConstantPoolEntry::MethodHandle {
            reference_kind: reader.read_u1()?,
            reference_index: ConstantPoolIndex(reader.read_u2()?),
        },
        16 => ConstantPoolEntry::MethodType {
            descriptor_index: ConstantPoolIndex(reader.read_u2()?),
        },
        17 => ConstantPoolEntry::Dynamic {
            bootstrap_method_attr_index: reader.read_u2()?,
            name_and_type_index: ConstantPoolIndex(reader.read_u2()?),
        },
        18 => ConstantPoolEntry::InvokeDynamic {
            bootstrap_method_attr_index: reader.read_u2()?,
            name_and_type_index: ConstantPoolIndex(reader.read_u2()?),
        },
        19 => ConstantPoolEntry::Module {
            name_index: ConstantPoolIndex(reader.read_u2()?),
        },
        20 => ConstantPoolEntry::Package {
            name_index: ConstantPoolIndex(reader.read_u2()?),
        },
        _ => {
            return Err(ClassParseError::InvalidConstantPoolTag { index, tag });
        }
    };
    Ok(entry)
}

/// Strict JVMS Modified UTF-8 decoder.
///
/// Differences from standard UTF-8: U+0000 is encoded as `C0 80`, raw 0x00
/// is forbidden, supplementary characters use CESU-8 surrogate pairs, and
/// 4-byte sequences are invalid. Returns `None` on any malformed sequence.
pub fn decode_modified_utf8(bytes: &[u8]) -> Option<String> {
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            0x01..=0x7F => {
                out.push(char::from(b));
                i += 1;
            }
            0xC0 => {
                // Only the two-byte null encoding is legal with lead 0xC0.
                if bytes.get(i + 1) != Some(&0x80) {
                    return None;
                }
                out.push('\0');
                i += 2;
            }
            0xC2..=0xDF => {
                let b2 = *bytes.get(i + 1)?;
                if !is_continuation(b2) {
                    return None;
                }
                let cp = ((u32::from(b) & 0x1F) << 6) | (u32::from(b2) & 0x3F);
                out.push(char::from_u32(cp)?);
                i += 2;
            }
            0xE0..=0xEF => {
                let b2 = *bytes.get(i + 1)?;
                let b3 = *bytes.get(i + 2)?;
                if !is_continuation(b2) || !is_continuation(b3) {
                    return None;
                }
                let cp = ((u32::from(b) & 0x0F) << 12)
                    | ((u32::from(b2) & 0x3F) << 6)
                    | (u32::from(b3) & 0x3F);
                if cp < 0x800 {
                    return None; // overlong
                }
                if (0xD800..=0xDBFF).contains(&cp) {
                    // High surrogate: must be followed by a low surrogate
                    // three-byte sequence (CESU-8 supplementary encoding).
                    let l1 = *bytes.get(i + 3)?;
                    let l2 = *bytes.get(i + 4)?;
                    let l3 = *bytes.get(i + 5)?;
                    if l1 != 0xED || !(0xB0..=0xBF).contains(&l2) || !is_continuation(l3) {
                        return None;
                    }
                    let low = 0xDC00 | ((u32::from(l2) & 0x0F) << 6) | (u32::from(l3) & 0x3F);
                    let combined = 0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
                    out.push(char::from_u32(combined)?);
                    i += 6;
                } else if (0xDC00..=0xDFFF).contains(&cp) {
                    return None; // unpaired low surrogate
                } else {
                    out.push(char::from_u32(cp)?);
                    i += 3;
                }
            }
            // 0xC1 (overlong), stray continuations, 4-byte leads, 0xFE/0xFF.
            _ => return None,
        }
    }
    Some(out)
}

fn is_continuation(byte: u8) -> bool {
    (0x80..=0xBF).contains(&byte)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool_bytes(entries: &[u8]) -> Vec<u8> {
        // entries: raw tag+payload stream; count computed by caller wrapper.
        entries.to_vec()
    }

    fn parse(entries: &[u8], count: u16, major: u16) -> Result<ConstantPool, ClassParseError> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&count.to_be_bytes());
        bytes.extend_from_slice(entries);
        let mut reader = ClassReader::new(&bytes);
        let mut budget = AllocationBudget::new(ParseLimits::default().max_total_allocation);
        parse_constant_pool(&mut reader, major, &ParseLimits::default(), &mut budget)
    }

    fn utf8_entry(text: &str) -> Vec<u8> {
        let mut bytes = vec![1];
        bytes.extend_from_slice(&(text.len() as u16).to_be_bytes());
        bytes.extend_from_slice(text.as_bytes());
        bytes
    }

    #[test]
    fn parses_all_single_slot_tags() {
        let mut entries = Vec::new();
        entries.extend(utf8_entry("Hello")); // 1
        entries.extend([3, 0, 0, 0, 42]); // 2 Integer
        entries.extend([4, 0x3F, 0x80, 0, 0]); // 3 Float 1.0
        entries.extend([7, 0, 1]); // 4 Class -> #1
        entries.extend([8, 0, 1]); // 5 String -> #1
        entries.extend([9, 0, 4, 0, 7]); // 6 Fieldref
        entries.extend([10, 0, 4, 0, 7]); // 7 Methodref
        entries.extend([11, 0, 4, 0, 7]); // 8 InterfaceMethodref
        entries.extend([12, 0, 1, 0, 1]); // 9 NameAndType
        entries.extend([15, 6, 0, 7]); // 10 MethodHandle
        entries.extend([16, 0, 1]); // 11 MethodType
        entries.extend([18, 0, 0, 0, 9]); // 12 InvokeDynamic
        entries.extend([19, 0, 1]); // 13 Module
        entries.extend([20, 0, 1]); // 14 Package
        entries.extend([17, 0, 0, 0, 9]); // 15 Dynamic
        let pool = parse(&entries, 16, 69).unwrap();
        assert_eq!(pool.count(), 16);
        assert_eq!(pool.utf8(ConstantPoolIndex(1)), Some("Hello"));
        assert_eq!(
            pool.get(ConstantPoolIndex(2)),
            Some(&ConstantPoolEntry::Integer { bits: 42 })
        );
        assert_eq!(
            pool.get(ConstantPoolIndex(3)),
            Some(&ConstantPoolEntry::Float { bits: 0x3F80_0000 })
        );
        assert_eq!(pool.class_name(ConstantPoolIndex(4)), Some("Hello"));
        assert_eq!(pool.get(ConstantPoolIndex(10)).unwrap().tag(), Some(15));
        assert_eq!(pool.get(ConstantPoolIndex(15)).unwrap().tag(), Some(17));
    }

    #[test]
    fn long_and_double_take_two_slots() {
        let mut entries = Vec::new();
        entries.extend([5, 0, 0, 0, 0, 0, 0, 0, 1]); // 1 Long, phantom 2
        entries.extend([6, 0x3F, 0xF0, 0, 0, 0, 0, 0, 0]); // 3 Double, phantom 4
        entries.extend(utf8_entry("x")); // 5
        let pool = parse(&entries, 6, 52).unwrap();
        assert!(pool.get(ConstantPoolIndex(1)).unwrap().is_double_slot());
        assert!(!pool.is_usable(ConstantPoolIndex(2)));
        assert!(!pool.is_usable(ConstantPoolIndex(4)));
        assert_eq!(pool.utf8(ConstantPoolIndex(5)), Some("x"));
        assert!(!pool.is_usable(ConstantPoolIndex(0)));
        assert!(!pool.is_usable(ConstantPoolIndex(6)));
    }

    #[test]
    fn double_slot_at_last_index_is_rejected() {
        let entries = [5, 0, 0, 0, 0, 0, 0, 0, 1];
        let error = parse(&entries, 2, 52).unwrap_err();
        assert!(matches!(error, ClassParseError::InvalidStructure { .. }));
    }

    #[test]
    fn zero_count_is_rejected() {
        let error = parse(&[], 0, 52).unwrap_err();
        assert!(matches!(error, ClassParseError::InvalidStructure { .. }));
    }

    #[test]
    fn unknown_tags_are_rejected() {
        for tag in [2u8, 13, 14, 21, 255] {
            let error = parse(&[tag, 0, 0], 2, 69).unwrap_err();
            match error {
                ClassParseError::InvalidConstantPoolTag { index, tag: t } => {
                    assert_eq!(index, 1);
                    assert_eq!(t, tag);
                }
                other => panic!("unexpected error for tag {tag}: {other:?}"),
            }
        }
    }

    #[test]
    fn tag_version_gates_are_enforced() {
        // InvokeDynamic requires Java 7 (51).
        let error = parse(&[18, 0, 0, 0, 1], 2, 50).unwrap_err();
        assert_eq!(error.code(), "CV-ENG-CP-003");
        // Module requires Java 9 (53).
        assert!(parse(&[19, 0, 1], 2, 52).is_err());
        // Dynamic requires Java 11 (55).
        assert!(parse(&[17, 0, 0, 0, 1], 2, 54).is_err());
        assert!(parse(&[17, 0, 0, 0, 1], 2, 55).is_ok());
    }

    #[test]
    fn truncated_entry_reports_error() {
        let error = parse(&[1, 0, 10, b'a'], 2, 52).unwrap_err();
        assert!(matches!(error, ClassParseError::TruncatedInput { .. }));
    }

    #[test]
    fn utf8_preserves_raw_bytes() {
        let pool = parse(&utf8_entry("abc"), 2, 52).unwrap();
        match pool.get(ConstantPoolIndex(1)).unwrap() {
            ConstantPoolEntry::Utf8 { value, raw } => {
                assert_eq!(value, "abc");
                assert_eq!(raw, b"abc");
            }
            other => panic!("unexpected entry: {other:?}"),
        }
    }

    #[test]
    fn float_and_double_keep_bit_patterns() {
        let mut entries = Vec::new();
        entries.extend([4, 0x7F, 0xC0, 0x00, 0x00]); // signaling NaN pattern
        entries.extend([6, 0x7F, 0xF8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01]);
        let pool = parse(&entries, 4, 52).unwrap();
        assert_eq!(
            pool.get(ConstantPoolIndex(1)),
            Some(&ConstantPoolEntry::Float { bits: 0x7FC0_0000 })
        );
        assert_eq!(
            pool.get(ConstantPoolIndex(2)),
            Some(&ConstantPoolEntry::Double {
                bits: 0x7FF8_0000_0000_0001
            })
        );
    }

    #[test]
    fn entries_iterator_skips_unusable_slots() {
        let mut entries = Vec::new();
        entries.extend([5, 0, 0, 0, 0, 0, 0, 0, 1]);
        entries.extend(utf8_entry("y"));
        let pool = parse(&entries, 4, 52).unwrap();
        let indices: Vec<u16> = pool.entries().map(|(i, _)| i.0).collect();
        assert_eq!(indices, vec![1, 3]);
    }

    #[test]
    fn budget_exhaustion_is_resource_error() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&2u16.to_be_bytes());
        bytes.extend(utf8_entry("abc"));
        let mut reader = ClassReader::new(&bytes);
        let mut budget = AllocationBudget::new(1);
        let error =
            parse_constant_pool(&mut reader, 52, &ParseLimits::default(), &mut budget).unwrap_err();
        assert_eq!(error.code(), "CV-ENG-RES-001");
    }

    #[test]
    fn mutf8_accepts_ascii_and_null_encoding() {
        assert_eq!(decode_modified_utf8(b"hello"), Some("hello".into()));
        assert_eq!(decode_modified_utf8(&[0xC0, 0x80]), Some("\0".into()));
        assert_eq!(decode_modified_utf8(b""), Some(String::new()));
    }

    #[test]
    fn mutf8_accepts_two_and_three_byte_forms() {
        // U+00A9 (copyright): C2 A9
        assert_eq!(decode_modified_utf8(&[0xC2, 0xA9]), Some("©".into()));
        // U+4E2D (中): E4 B8 AD
        assert_eq!(decode_modified_utf8(&[0xE4, 0xB8, 0xAD]), Some("中".into()));
    }

    #[test]
    fn mutf8_accepts_cesu8_supplementary_pairs() {
        // U+1F600 = D83D DE00 -> ED A0 BD ED B8 80
        let bytes = [0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80];
        assert_eq!(decode_modified_utf8(&bytes), Some("😀".into()));
    }

    #[test]
    fn mutf8_rejects_malformed_sequences() {
        let invalid: Vec<Vec<u8>> = vec![
            vec![0x00],                   // raw null
            vec![0xC0, 0x81],             // invalid null encoding
            vec![0xC1, 0xBF],             // overlong two-byte
            vec![0xC2],                   // truncated two-byte
            vec![0xC2, 0x41],             // bad continuation
            vec![0xE0, 0x80, 0x80],       // overlong three-byte
            vec![0xE4, 0xB8],             // truncated three-byte
            vec![0xED, 0xA0, 0x80],       // unpaired high surrogate
            vec![0xED, 0xB0, 0x80],       // unpaired low surrogate
            vec![0xED, 0xA0, 0xBD, 0x41], // high surrogate not followed by low
            vec![0xF0, 0x9F, 0x98, 0x80], // standard 4-byte UTF-8 forbidden
            vec![0x80],                   // stray continuation
            vec![0xFF],                   // invalid lead
            vec![0xFE],                   // invalid lead
        ];
        for bytes in invalid {
            assert!(
                decode_modified_utf8(&bytes).is_none(),
                "expected rejection for {bytes:?}"
            );
        }
    }

    #[test]
    fn invalid_mutf8_in_pool_is_fatal_with_index() {
        let entries = [1, 0, 1, 0x00];
        let error = parse(&entries, 2, 52).unwrap_err();
        match error {
            ClassParseError::InvalidModifiedUtf8 { index, .. } => assert_eq!(index, 1),
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn pool_leaves_reader_positioned_after_entries() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&2u16.to_be_bytes());
        bytes.extend(utf8_entry("ab"));
        bytes.extend([0xAA, 0xBB]);
        let mut reader = ClassReader::new(&bytes);
        let mut budget = AllocationBudget::new(1024 * 1024);
        parse_constant_pool(&mut reader, 52, &ParseLimits::default(), &mut budget).unwrap();
        assert_eq!(reader.read_u2().unwrap(), 0xAABB);
    }

    #[test]
    fn large_pool_within_limits_parses() {
        let mut entries = Vec::new();
        for _ in 0..1000 {
            entries.extend(utf8_entry("s"));
        }
        let pool = parse(&pool_bytes(&entries), 1001, 52).unwrap();
        assert_eq!(pool.count(), 1001);
        assert_eq!(pool.entries().count(), 1000);
    }
}
