//! Operand stack model (JRX-M2-003).
//!
//! Values are whole JVM values: Long/Double are one value with two slots.
//! Vec index 0 is the stack bottom, the last element is the top;
//! `peek_nth(0)` is the top. Capacity is measured in slots against the
//! Code attribute `max_stack`, never inferred or enlarged. Every
//! operation is atomic: failure leaves the state untouched.

use serde::Serialize;

use super::error::SemanticError;
use super::types::VerificationType;

/// One complete JVM operand value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StackValue {
    /// Verification type of the value.
    pub value_type: VerificationType,
}

impl StackValue {
    /// Wraps a verification type.
    pub fn new(value_type: VerificationType) -> Self {
        Self { value_type }
    }

    /// Slot width of this value (category 2 = two slots).
    pub fn slots(&self) -> u32 {
        self.value_type.slot_width()
    }
}

impl From<VerificationType> for StackValue {
    fn from(value_type: VerificationType) -> Self {
        Self::new(value_type)
    }
}

/// Immutable operand stack state (JRX-M2-003 §7.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OperandStackSnapshot {
    /// Values from bottom to top.
    pub values: Vec<StackValue>,
    /// Slot usage recorded at snapshot time.
    pub used_slots: u32,
}

/// Abstract operand stack of one method frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperandStack {
    values: Vec<StackValue>,
    max_stack_slots: u16,
}

/// JVM stack manipulation instructions (JRX-M2-003 §8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackOperation {
    /// pop: one category 1 value.
    Pop,
    /// pop2: two category 1 values or one category 2 value.
    Pop2,
    /// dup
    Dup,
    /// dup_x1
    DupX1,
    /// dup_x2 (two legal forms)
    DupX2,
    /// dup2 (two legal forms)
    Dup2,
    /// dup2_x1 (two legal forms)
    Dup2X1,
    /// dup2_x2 (four legal forms)
    Dup2X2,
    /// swap: two category 1 values.
    Swap,
}

impl OperandStack {
    /// Creates an empty stack bounded by the declared `max_stack`.
    pub fn new(max_stack_slots: u16) -> Self {
        Self {
            values: Vec::new(),
            max_stack_slots,
        }
    }

    /// Declared capacity in slots.
    pub fn max_stack_slots(&self) -> u16 {
        self.max_stack_slots
    }

    /// Current slot usage (sum of value widths, always consistent).
    pub fn slot_count(&self) -> u32 {
        self.values.iter().map(StackValue::slots).sum()
    }

    /// Number of values (not slots).
    pub fn value_count(&self) -> usize {
        self.values.len()
    }

    /// Whether the stack holds no values.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Values from bottom to top.
    pub fn values(&self) -> &[StackValue] {
        &self.values
    }

    /// Mutable value access for in-place type replacement (constructor
    /// initialization, JRX-M2-005 §6.4). Slot widths never change here:
    /// uninitialized references are always category 1.
    pub(crate) fn values_mut(&mut self) -> &mut [StackValue] {
        &mut self.values
    }

    /// Pushes one value, checking legality and slot capacity.
    pub fn push(&mut self, value: StackValue) -> Result<(), SemanticError> {
        if !value.value_type.is_stack_value() {
            return Err(SemanticError::StackCategoryMismatch {
                detail: format!(
                    "{} cannot be an operand stack value",
                    value.value_type.describe()
                ),
            });
        }
        let required = self.slot_count() + value.slots();
        if required > u32::from(self.max_stack_slots) {
            return Err(SemanticError::StackOverflow {
                required,
                max_stack: self.max_stack_slots,
            });
        }
        self.values.push(value);
        Ok(())
    }

    /// Removes and returns the top value.
    pub fn pop(&mut self) -> Result<StackValue, SemanticError> {
        self.values.pop().ok_or(SemanticError::StackUnderflow {
            needed: 1,
            available: 0,
        })
    }

    /// Reads the top value without modifying the stack.
    pub fn peek(&self) -> Result<&StackValue, SemanticError> {
        self.peek_nth(0)
    }

    /// Reads the value `depth` positions below the top (0 = top).
    pub fn peek_nth(&self, depth: usize) -> Result<&StackValue, SemanticError> {
        let len = self.values.len();
        if depth >= len {
            return Err(SemanticError::StackUnderflow {
                needed: u32::try_from(depth + 1).unwrap_or(u32::MAX),
                available: u32::try_from(len).unwrap_or(u32::MAX),
            });
        }
        Ok(&self.values[len - 1 - depth])
    }

    /// Empties the stack (only for building legal empty states).
    pub fn clear(&mut self) {
        self.values.clear();
    }

    /// Captures the full state.
    pub fn snapshot(&self) -> OperandStackSnapshot {
        OperandStackSnapshot {
            values: self.values.clone(),
            used_slots: self.slot_count(),
        }
    }

    /// Restores from a snapshot, revalidating values, slot accounting
    /// and capacity (JRX-M2-003 §7.3).
    pub fn from_snapshot(
        snapshot: &OperandStackSnapshot,
        max_stack_slots: u16,
    ) -> Result<Self, SemanticError> {
        let mut stack = Self::new(max_stack_slots);
        for value in &snapshot.values {
            stack.push(value.clone())?;
        }
        if stack.slot_count() != snapshot.used_slots {
            return Err(SemanticError::InvalidFrame {
                detail: "snapshot slot accounting mismatch".to_string(),
            });
        }
        Ok(stack)
    }

    fn top(&self, depth: usize) -> Option<&StackValue> {
        self.values
            .len()
            .checked_sub(depth + 1)
            .map(|i| &self.values[i])
    }

    fn is_cat1(&self, depth: usize) -> bool {
        self.top(depth).is_some_and(|v| v.slots() == 1)
    }

    fn is_cat2(&self, depth: usize) -> bool {
        self.top(depth).is_some_and(|v| v.slots() == 2)
    }

    fn underflow(&self, needed: u32) -> SemanticError {
        SemanticError::StackUnderflow {
            needed,
            available: u32::try_from(self.values.len()).unwrap_or(u32::MAX),
        }
    }

    fn category_error(&self, operation: &str) -> SemanticError {
        SemanticError::StackCategoryMismatch {
            detail: format!(
                "{operation}: illegal category combination on top of stack ({} values)",
                self.values.len()
            ),
        }
    }

    /// Commits a new value sequence after a capacity check (atomicity).
    fn commit(&mut self, values: Vec<StackValue>) -> Result<(), SemanticError> {
        let required: u32 = values.iter().map(StackValue::slots).sum();
        if required > u32::from(self.max_stack_slots) {
            return Err(SemanticError::StackOverflow {
                required,
                max_stack: self.max_stack_slots,
            });
        }
        self.values = values;
        Ok(())
    }

    /// Applies a JVM stack manipulation instruction atomically
    /// (JRX-M2-003 §8–9; dup2_x2 forms per JVMS figure 2.11.2-B).
    pub fn apply(&mut self, operation: StackOperation) -> Result<(), SemanticError> {
        // v1 = top, v2 = below top, ... (value indices, not slots).
        let v: Vec<StackValue> = self.values.clone();
        let len = v.len();
        let at = |depth: usize| v[len - 1 - depth].clone();
        let base = |count: usize| v[..len - count].to_vec();
        let mut out: Vec<StackValue>;
        match operation {
            StackOperation::Pop => {
                if !self.is_cat1(0) {
                    return Err(if len == 0 {
                        self.underflow(1)
                    } else {
                        self.category_error("pop")
                    });
                }
                out = base(1);
            }
            StackOperation::Pop2 => {
                if self.is_cat2(0) {
                    out = base(1);
                } else if self.is_cat1(0) && self.is_cat1(1) {
                    out = base(2);
                } else {
                    return Err(if len == 0 {
                        self.underflow(1)
                    } else {
                        self.category_error("pop2")
                    });
                }
            }
            StackOperation::Dup => {
                if !self.is_cat1(0) {
                    return Err(if len == 0 {
                        self.underflow(1)
                    } else {
                        self.category_error("dup")
                    });
                }
                out = v.clone();
                out.push(at(0));
            }
            StackOperation::DupX1 => {
                if !(self.is_cat1(0) && self.is_cat1(1)) {
                    return Err(if len < 2 {
                        self.underflow(2)
                    } else {
                        self.category_error("dup_x1")
                    });
                }
                out = base(2);
                out.extend([at(0), at(1), at(0)]);
            }
            StackOperation::DupX2 => {
                if self.is_cat1(0) && self.is_cat1(1) && self.is_cat1(2) {
                    // Form 1: three category 1 values.
                    out = base(3);
                    out.extend([at(0), at(2), at(1), at(0)]);
                } else if self.is_cat1(0) && self.is_cat2(1) {
                    // Form 2: category 1 over category 2.
                    out = base(2);
                    out.extend([at(0), at(1), at(0)]);
                } else {
                    return Err(if len < 2 {
                        self.underflow(2)
                    } else {
                        self.category_error("dup_x2")
                    });
                }
            }
            StackOperation::Dup2 => {
                if self.is_cat1(0) && self.is_cat1(1) {
                    out = v.clone();
                    out.extend([at(1), at(0)]);
                } else if self.is_cat2(0) {
                    out = v.clone();
                    out.push(at(0));
                } else {
                    return Err(if len == 0 {
                        self.underflow(1)
                    } else {
                        self.category_error("dup2")
                    });
                }
            }
            StackOperation::Dup2X1 => {
                if self.is_cat1(0) && self.is_cat1(1) && self.is_cat1(2) {
                    // Form 1: three category 1 values.
                    out = base(3);
                    out.extend([at(1), at(0), at(2), at(1), at(0)]);
                } else if self.is_cat2(0) && self.is_cat1(1) {
                    // Form 2: category 2 over category 1.
                    out = base(2);
                    out.extend([at(0), at(1), at(0)]);
                } else {
                    return Err(if len < 2 {
                        self.underflow(2)
                    } else {
                        self.category_error("dup2_x1")
                    });
                }
            }
            StackOperation::Dup2X2 => {
                if self.is_cat1(0) && self.is_cat1(1) {
                    if self.is_cat1(2) && self.is_cat1(3) {
                        // Form 1: four category 1 values.
                        out = base(4);
                        out.extend([at(1), at(0), at(3), at(2), at(1), at(0)]);
                    } else if self.is_cat2(2) {
                        // Form 3: two category 1 over one category 2.
                        out = base(3);
                        out.extend([at(1), at(0), at(2), at(1), at(0)]);
                    } else {
                        return Err(self.category_error("dup2_x2"));
                    }
                } else if self.is_cat2(0) {
                    if self.is_cat2(1) {
                        // Form 2: two category 2 values.
                        out = base(2);
                        out.extend([at(0), at(1), at(0)]);
                    } else if self.is_cat1(1) && self.is_cat1(2) {
                        // Form 4: category 2 over two category 1.
                        out = base(3);
                        out.extend([at(0), at(2), at(1), at(0)]);
                    } else {
                        return Err(self.category_error("dup2_x2"));
                    }
                } else {
                    return Err(if len == 0 {
                        self.underflow(1)
                    } else {
                        self.category_error("dup2_x2")
                    });
                }
            }
            StackOperation::Swap => {
                if !(self.is_cat1(0) && self.is_cat1(1)) {
                    return Err(if len < 2 {
                        self.underflow(2)
                    } else {
                        self.category_error("swap")
                    });
                }
                out = base(2);
                out.extend([at(0), at(1)]);
            }
        }
        self.commit(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_stack(max: u16, types: &[VerificationType]) -> OperandStack {
        let mut stack = OperandStack::new(max);
        for value_type in types {
            stack.push(StackValue::new(value_type.clone())).unwrap();
        }
        stack
    }

    fn types(stack: &OperandStack) -> Vec<VerificationType> {
        stack
            .values()
            .iter()
            .map(|v| v.value_type.clone())
            .collect()
    }

    use VerificationType::{Double, Float, Integer, Long, Null, Top};

    fn object() -> VerificationType {
        VerificationType::object("java/lang/Object")
    }

    #[test]
    fn value_and_slot_counts_are_distinct() {
        let stack = make_stack(16, &[Integer, Long, Double, object()]);
        assert_eq!(stack.value_count(), 4);
        assert_eq!(stack.slot_count(), 6);
    }

    #[test]
    fn push_enforces_capacity_in_slots() {
        let mut stack = make_stack(3, &[Integer]);
        assert!(stack.push(StackValue::new(Long)).is_ok()); // 1 + 2 = 3
        let error = stack.push(StackValue::new(Integer)).unwrap_err();
        assert_eq!(error.code(), "CV-SEM-STACK-002");
        // Failed push leaves state untouched.
        assert_eq!(stack.slot_count(), 3);
        assert_eq!(stack.value_count(), 2);
    }

    #[test]
    fn top_is_not_pushable() {
        let mut stack = OperandStack::new(8);
        let error = stack.push(StackValue::new(Top)).unwrap_err();
        assert_eq!(error.code(), "CV-SEM-STACK-003");
        assert!(stack.is_empty());
    }

    #[test]
    fn pop_and_peek_conventions() {
        let mut stack = make_stack(8, &[Integer, Float]);
        assert_eq!(stack.peek().unwrap().value_type, Float);
        assert_eq!(stack.peek_nth(1).unwrap().value_type, Integer);
        assert!(stack.peek_nth(2).is_err());
        assert_eq!(stack.pop().unwrap().value_type, Float);
        assert_eq!(stack.pop().unwrap().value_type, Integer);
        let error = stack.pop().unwrap_err();
        assert_eq!(error.code(), "CV-SEM-STACK-001");
    }

    #[test]
    fn snapshot_round_trip_revalidates() {
        let stack = make_stack(8, &[Integer, Long, object()]);
        let snapshot = stack.snapshot();
        let restored = OperandStack::from_snapshot(&snapshot, 8).unwrap();
        assert_eq!(restored, stack);
        // Capacity is rechecked on restore.
        assert!(OperandStack::from_snapshot(&snapshot, 3).is_err());
        // Corrupted accounting is rejected.
        let mut bad = snapshot.clone();
        bad.used_slots += 1;
        assert!(OperandStack::from_snapshot(&bad, 8).is_err());
        // Illegal values are rejected.
        let mut bad = snapshot;
        bad.values.push(StackValue::new(Top));
        assert!(OperandStack::from_snapshot(&bad, 16).is_err());
    }

    #[test]
    fn clear_empties() {
        let mut stack = make_stack(8, &[Integer, Long]);
        stack.clear();
        assert!(stack.is_empty());
        assert_eq!(stack.slot_count(), 0);
    }

    fn assert_atomic(mut stack: OperandStack, operation: StackOperation) {
        let before = stack.snapshot();
        assert!(stack.apply(operation).is_err());
        assert_eq!(stack.snapshot(), before, "{operation:?} must be atomic");
    }

    #[test]
    fn pop_forms() {
        let mut stack = make_stack(8, &[Integer, Float]);
        stack.apply(StackOperation::Pop).unwrap();
        assert_eq!(types(&stack), vec![Integer]);
        // pop rejects category 2.
        let stack2 = make_stack(8, &[Long]);
        assert_atomic(stack2, StackOperation::Pop);
        // pop2 form A: two category 1.
        let mut stack3 = make_stack(8, &[Integer, Float, Null]);
        stack3.apply(StackOperation::Pop2).unwrap();
        assert_eq!(types(&stack3), vec![Integer]);
        // pop2 form B: one category 2.
        let mut stack4 = make_stack(8, &[Integer, Double]);
        stack4.apply(StackOperation::Pop2).unwrap();
        assert_eq!(types(&stack4), vec![Integer]);
        // pop2 illegal: category 1 over category 2.
        assert_atomic(make_stack(8, &[Long, Integer]), StackOperation::Pop2);
        assert_atomic(OperandStack::new(8), StackOperation::Pop2);
    }

    #[test]
    fn dup_and_dup_x1() {
        let mut stack = make_stack(8, &[Integer]);
        stack.apply(StackOperation::Dup).unwrap();
        assert_eq!(types(&stack), vec![Integer, Integer]);
        assert_atomic(make_stack(8, &[Long]), StackOperation::Dup);
        assert_atomic(OperandStack::new(8), StackOperation::Dup);

        let mut stack = make_stack(8, &[Float, Integer]);
        stack.apply(StackOperation::DupX1).unwrap();
        assert_eq!(types(&stack), vec![Integer, Float, Integer]);
        assert_atomic(make_stack(8, &[Long, Integer]), StackOperation::DupX1);
        assert_atomic(make_stack(8, &[Integer]), StackOperation::DupX1);
    }

    #[test]
    fn dup_x2_both_forms() {
        // Form 1: three category 1.
        let mut stack = make_stack(8, &[Null, Float, Integer]);
        stack.apply(StackOperation::DupX2).unwrap();
        assert_eq!(types(&stack), vec![Integer, Null, Float, Integer]);
        // Form 2: category 1 over category 2.
        let mut stack = make_stack(8, &[Long, Integer]);
        stack.apply(StackOperation::DupX2).unwrap();
        assert_eq!(types(&stack), vec![Integer, Long, Integer]);
        // Illegal: category 2 on top.
        assert_atomic(make_stack(8, &[Integer, Long]), StackOperation::DupX2);
        assert_atomic(make_stack(8, &[Integer]), StackOperation::DupX2);
    }

    #[test]
    fn dup2_both_forms() {
        let mut stack = make_stack(8, &[Float, Integer]);
        stack.apply(StackOperation::Dup2).unwrap();
        assert_eq!(types(&stack), vec![Float, Integer, Float, Integer]);
        let mut stack = make_stack(8, &[Double]);
        stack.apply(StackOperation::Dup2).unwrap();
        assert_eq!(types(&stack), vec![Double, Double]);
        // Illegal: category 1 over category 2 (neither form applies).
        assert_atomic(make_stack(8, &[Long, Integer]), StackOperation::Dup2);
        assert_atomic(OperandStack::new(8), StackOperation::Dup2);
    }

    #[test]
    fn dup2_x1_both_forms() {
        // Form 1: three category 1.
        let mut stack = make_stack(8, &[Null, Float, Integer]);
        stack.apply(StackOperation::Dup2X1).unwrap();
        assert_eq!(types(&stack), vec![Float, Integer, Null, Float, Integer]);
        // Form 2: category 2 over category 1.
        let mut stack = make_stack(8, &[Float, Long]);
        stack.apply(StackOperation::Dup2X1).unwrap();
        assert_eq!(types(&stack), vec![Long, Float, Long]);
        assert_atomic(make_stack(8, &[Long, Integer]), StackOperation::Dup2X1);
        assert_atomic(make_stack(8, &[Integer]), StackOperation::Dup2X1);
    }

    #[test]
    fn dup2_x2_all_four_forms() {
        // Form 1: v4 v3 v2 v1 all category 1 -> v2 v1 v4 v3 v2 v1.
        let mut stack = make_stack(16, &[Null, object(), Float, Integer]);
        stack.apply(StackOperation::Dup2X2).unwrap();
        assert_eq!(
            types(&stack),
            vec![Float, Integer, Null, object(), Float, Integer]
        );
        // Form 2: v2 v1 both category 2 -> v1 v2 v1.
        let mut stack = make_stack(16, &[Long, Double]);
        stack.apply(StackOperation::Dup2X2).unwrap();
        assert_eq!(types(&stack), vec![Double, Long, Double]);
        // Form 3: v3 category 2, v2 v1 category 1 -> v2 v1 v3 v2 v1.
        let mut stack = make_stack(16, &[Long, Float, Integer]);
        stack.apply(StackOperation::Dup2X2).unwrap();
        assert_eq!(types(&stack), vec![Float, Integer, Long, Float, Integer]);
        // Form 4: v3 v2 category 1, v1 category 2 -> v1 v3 v2 v1.
        let mut stack = make_stack(16, &[Null, Float, Double]);
        stack.apply(StackOperation::Dup2X2).unwrap();
        assert_eq!(types(&stack), vec![Double, Null, Float, Double]);
        // Illegal combinations stay atomic.
        assert_atomic(make_stack(16, &[Integer, Long]), StackOperation::Dup2X2);
        assert_atomic(
            make_stack(16, &[Integer, Long, Float]),
            StackOperation::Dup2X2,
        );
        assert_atomic(OperandStack::new(16), StackOperation::Dup2X2);
    }

    #[test]
    fn swap_requires_two_category1() {
        let mut stack = make_stack(8, &[Float, Integer]);
        stack.apply(StackOperation::Swap).unwrap();
        assert_eq!(types(&stack), vec![Integer, Float]);
        assert_atomic(make_stack(8, &[Long, Integer]), StackOperation::Swap);
        assert_atomic(make_stack(8, &[Integer]), StackOperation::Swap);
    }

    #[test]
    fn dup_operations_check_capacity_atomically() {
        let mut stack = make_stack(2, &[Integer, Float]);
        let error = stack.apply(StackOperation::Dup).unwrap_err();
        assert_eq!(error.code(), "CV-SEM-STACK-002");
        assert_eq!(stack.slot_count(), 2);
        assert_eq!(types(&stack), vec![Integer, Float]);
    }
}
