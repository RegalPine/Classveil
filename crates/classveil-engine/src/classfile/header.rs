//! Class file header parsing (JRX-M1-003).
//!
//! The header is a fixed 8-byte big-endian structure. Magic validation must
//! succeed before any other structure is read (M1-ADR-023/024).

use serde::Serialize;

use super::binary::ClassReader;
use super::error::ClassParseError;
use super::version::ClassFileVersion;

/// The fixed class file magic number.
pub const CLASS_FILE_MAGIC: u32 = 0xCAFE_BABE;

/// Parsed class file header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ClassHeader {
    /// Magic number (always `0xCAFEBABE` on success).
    pub magic: u32,
    /// Raw version fields, preserved losslessly.
    pub version: ClassFileVersion,
}

/// Reads and validates the 8-byte class file header.
///
/// On magic mismatch no version fields are consumed and parsing must stop.
pub fn parse_header(reader: &mut ClassReader<'_>) -> Result<ClassHeader, ClassParseError> {
    let mut header_reader = reader.sub_reader_with_context(8, "ClassHeader")?;
    let magic = header_reader.read_u4()?;
    if magic != CLASS_FILE_MAGIC {
        return Err(ClassParseError::InvalidMagic { found: magic });
    }
    let minor = header_reader.read_u2()?;
    let major = header_reader.read_u2()?;
    Ok(ClassHeader {
        magic,
        version: ClassFileVersion::new(major, minor),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header_bytes(major: u16, minor: u16) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&CLASS_FILE_MAGIC.to_be_bytes());
        bytes.extend_from_slice(&minor.to_be_bytes());
        bytes.extend_from_slice(&major.to_be_bytes());
        bytes
    }

    #[test]
    fn parses_valid_header_big_endian() {
        let bytes = header_bytes(52, 0);
        let mut reader = ClassReader::new(&bytes);
        let header = parse_header(&mut reader).unwrap();
        assert_eq!(header.magic, CLASS_FILE_MAGIC);
        assert_eq!(header.version, ClassFileVersion::new(52, 0));
        assert!(reader.is_empty());
    }

    #[test]
    fn preserves_nonzero_minor() {
        let bytes = header_bytes(45, 3);
        let header = parse_header(&mut ClassReader::new(&bytes)).unwrap();
        assert_eq!(header.version.minor, 3);
        assert_eq!(header.version.major, 45);
    }

    #[test]
    fn wrong_magic_stops_before_version() {
        let mut bytes = header_bytes(52, 0);
        bytes[0] = 0x00;
        let mut reader = ClassReader::new(&bytes);
        let error = parse_header(&mut reader).unwrap_err();
        match error {
            ClassParseError::InvalidMagic { found } => {
                assert_eq!(found, 0x00FE_BABE);
            }
            other => panic!("unexpected error: {other:?}"),
        }
        // The header region was consumed but nothing beyond it.
        assert_eq!(reader.remaining(), 0);
    }

    #[test]
    fn reversed_endian_fails_magic() {
        let mut bytes = header_bytes(52, 0);
        bytes[..4].reverse();
        let error = parse_header(&mut ClassReader::new(&bytes)).unwrap_err();
        assert!(matches!(error, ClassParseError::InvalidMagic { .. }));
    }

    #[test]
    fn truncated_header_reports_context() {
        for length in 0..8 {
            let bytes = header_bytes(52, 0);
            let mut reader = ClassReader::new(&bytes[..length]);
            let error = parse_header(&mut reader).unwrap_err();
            match error {
                ClassParseError::TruncatedInput {
                    expected,
                    remaining,
                    context,
                    ..
                } => {
                    assert_eq!(expected, 8);
                    assert_eq!(remaining, length as u64);
                    assert_eq!(context, "ClassHeader");
                }
                other => panic!("unexpected error at length {length}: {other:?}"),
            }
        }
    }

    #[test]
    fn header_leaves_remaining_input_for_later_stages() {
        let mut bytes = header_bytes(61, 0);
        bytes.extend_from_slice(&[0x00, 0x05]);
        let mut reader = ClassReader::new(&bytes);
        parse_header(&mut reader).unwrap();
        assert_eq!(reader.offset(), 8);
        assert_eq!(reader.read_u2().unwrap(), 5);
    }
}
