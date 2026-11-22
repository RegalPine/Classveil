//! Safe big-endian binary reader (JRX-M1-002).
//!
//! Every read is bounds-checked against the remaining input. Sub-readers
//! isolate attribute and code regions so a nested parser can never consume
//! bytes beyond its declared length. The reader borrows the input slice and
//! never allocates based on external length fields.

use super::error::ClassParseError;

/// Big-endian cursor over a borrowed byte region.
///
/// `base_offset` records where the region starts in the original class file
/// so diagnostics can report absolute file offsets even inside sub-readers.
#[derive(Debug)]
pub struct ClassReader<'a> {
    data: &'a [u8],
    position: usize,
    base_offset: u64,
    context: &'static str,
}

impl<'a> ClassReader<'a> {
    /// Creates a reader over the whole input, positioned at offset zero.
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            position: 0,
            base_offset: 0,
            context: "ClassFile",
        }
    }

    /// Labels the structure being parsed for truncation diagnostics.
    #[must_use]
    pub fn with_context(mut self, context: &'static str) -> Self {
        self.context = context;
        self
    }

    /// Updates the structure label in place.
    pub fn set_context(&mut self, context: &'static str) {
        self.context = context;
    }

    /// Number of bytes not yet consumed.
    pub fn remaining(&self) -> usize {
        self.data.len() - self.position
    }

    /// Whether the region has been fully consumed.
    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    /// Absolute file offset of the next unread byte.
    pub fn offset(&self) -> u64 {
        self.base_offset + self.position as u64
    }

    /// Current structure label used in diagnostics.
    pub fn context(&self) -> &'static str {
        self.context
    }

    fn ensure(&self, length: usize) -> Result<(), ClassParseError> {
        if length > self.remaining() {
            return Err(ClassParseError::TruncatedInput {
                offset: self.offset(),
                expected: length as u64,
                remaining: self.remaining() as u64,
                context: self.context.to_string(),
            });
        }
        Ok(())
    }

    /// Reads one unsigned byte.
    pub fn read_u1(&mut self) -> Result<u8, ClassParseError> {
        self.ensure(1)?;
        let value = self.data[self.position];
        self.position += 1;
        Ok(value)
    }

    /// Reads a big-endian unsigned 16-bit integer.
    pub fn read_u2(&mut self) -> Result<u16, ClassParseError> {
        self.ensure(2)?;
        let bytes = &self.data[self.position..self.position + 2];
        self.position += 2;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    /// Reads a big-endian unsigned 32-bit integer.
    pub fn read_u4(&mut self) -> Result<u32, ClassParseError> {
        self.ensure(4)?;
        let bytes = &self.data[self.position..self.position + 4];
        self.position += 4;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// Reads a big-endian unsigned 64-bit integer.
    pub fn read_u8(&mut self) -> Result<u64, ClassParseError> {
        self.ensure(8)?;
        let bytes = &self.data[self.position..self.position + 8];
        self.position += 8;
        Ok(u64::from_be_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    /// Borrows `length` bytes without copying and advances the cursor.
    pub fn read_bytes(&mut self, length: usize) -> Result<&'a [u8], ClassParseError> {
        self.ensure(length)?;
        let bytes = &self.data[self.position..self.position + length];
        self.position += length;
        Ok(bytes)
    }

    /// Returns the next byte without consuming it.
    pub fn peek_u1(&self) -> Result<u8, ClassParseError> {
        self.ensure(1)?;
        Ok(self.data[self.position])
    }

    /// Creates an isolated reader over the next `length` bytes and advances
    /// this reader past the region. The sub-reader cannot read beyond it.
    pub fn sub_reader(&mut self, length: usize) -> Result<ClassReader<'a>, ClassParseError> {
        self.sub_reader_with_context(length, self.context)
    }

    /// Like [`Self::sub_reader`] but labels the region for diagnostics,
    /// including truncation of the region itself.
    pub fn sub_reader_with_context(
        &mut self,
        length: usize,
        context: &'static str,
    ) -> Result<ClassReader<'a>, ClassParseError> {
        if length > self.remaining() {
            return Err(ClassParseError::TruncatedInput {
                offset: self.offset(),
                expected: length as u64,
                remaining: self.remaining() as u64,
                context: context.to_string(),
            });
        }
        let sub = ClassReader {
            data: &self.data[self.position..self.position + length],
            position: 0,
            base_offset: self.offset(),
            context,
        };
        self.position += length;
        Ok(sub)
    }

    /// Skips `length` bytes after a bounds check.
    pub fn skip(&mut self, length: usize) -> Result<(), ClassParseError> {
        self.ensure(length)?;
        self.position += length;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_big_endian_primitives() {
        let data = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09];
        let mut reader = ClassReader::new(&data);
        assert_eq!(reader.read_u1().unwrap(), 0x01);
        assert_eq!(reader.read_u2().unwrap(), 0x0203);
        assert_eq!(reader.read_u4().unwrap(), 0x04050607);
        assert_eq!(reader.read_u1().unwrap(), 0x08);
        assert_eq!(reader.remaining(), 1);
    }

    #[test]
    fn reads_u8_big_endian() {
        let data = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00];
        let mut reader = ClassReader::new(&data);
        assert_eq!(reader.read_u8().unwrap(), 256);
        assert!(reader.is_empty());
    }

    #[test]
    fn truncation_reports_offset_expectation_and_context() {
        let data = [0xCA, 0xFE];
        let mut reader = ClassReader::new(&data).with_context("ConstantPool");
        let error = reader.read_u4().unwrap_err();
        match error {
            ClassParseError::TruncatedInput {
                offset,
                expected,
                remaining,
                context,
            } => {
                assert_eq!(offset, 0);
                assert_eq!(expected, 4);
                assert_eq!(remaining, 2);
                assert_eq!(context, "ConstantPool");
            }
            other => panic!("unexpected error: {other:?}"),
        }
        // Failed reads must not advance the cursor.
        assert_eq!(reader.offset(), 0);
    }

    #[test]
    fn empty_input_is_truncated_not_panicking() {
        let mut reader = ClassReader::new(&[]);
        assert!(reader.read_u1().is_err());
        assert!(reader.peek_u1().is_err());
        assert!(reader.read_bytes(0).unwrap().is_empty());
    }

    #[test]
    fn sub_reader_isolates_region_and_tracks_absolute_offset() {
        let data = [0xAA, 0xBB, 0x01, 0x02, 0x03, 0xCC];
        let mut reader = ClassReader::new(&data);
        reader.read_u2().unwrap();
        let mut sub = reader.sub_reader(3).unwrap();
        assert_eq!(sub.offset(), 2);
        assert_eq!(sub.remaining(), 3);
        assert_eq!(sub.read_u1().unwrap(), 0x01);
        // The sub-reader cannot see past its declared region.
        assert!(sub.read_u4().is_err());
        assert_eq!(sub.read_u2().unwrap(), 0x0203);
        assert!(sub.is_empty());
        // The parent advanced past the whole region.
        assert_eq!(reader.offset(), 5);
        assert_eq!(reader.read_u1().unwrap(), 0xCC);
    }

    #[test]
    fn sub_reader_length_beyond_input_fails_without_advancing() {
        let data = [0x01, 0x02];
        let mut reader = ClassReader::new(&data);
        assert!(reader.sub_reader(3).is_err());
        assert_eq!(reader.offset(), 0);
    }

    #[test]
    fn sub_reader_context_labels_region_truncation() {
        let data = [0x01];
        let mut reader = ClassReader::new(&data);
        let error = reader.sub_reader_with_context(4, "Code").unwrap_err();
        match error {
            ClassParseError::TruncatedInput { context, .. } => assert_eq!(context, "Code"),
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn nested_sub_readers_accumulate_offsets() {
        let data = [0x00, 0x01, 0x02, 0x03, 0x04, 0x05];
        let mut reader = ClassReader::new(&data);
        reader.read_u1().unwrap();
        let mut outer = reader.sub_reader(5).unwrap();
        outer.read_u1().unwrap();
        let inner = outer.sub_reader(2).unwrap();
        assert_eq!(inner.offset(), 2);
        assert_eq!(outer.offset(), 4);
    }

    #[test]
    fn read_bytes_borrows_without_copying() {
        let data = [0x01, 0x02, 0x03];
        let mut reader = ClassReader::new(&data);
        let bytes = reader.read_bytes(3).unwrap();
        assert_eq!(bytes.as_ptr(), data.as_ptr());
        assert!(reader.is_empty());
    }

    #[test]
    fn skip_is_bounds_checked() {
        let data = [0x01, 0x02];
        let mut reader = ClassReader::new(&data);
        reader.skip(2).unwrap();
        assert!(reader.skip(1).is_err());
    }

    #[test]
    fn peek_does_not_consume() {
        let data = [0x42];
        let mut reader = ClassReader::new(&data);
        assert_eq!(reader.peek_u1().unwrap(), 0x42);
        assert_eq!(reader.offset(), 0);
        assert_eq!(reader.read_u1().unwrap(), 0x42);
    }
}
