//! Local variable frame model (JRX-M2-004).
//!
//! Slots are addressed by index; Long/Double occupy two consecutive
//! slots (`Value` + `SecondSlot`). Overwrites invalidate broken pair
//! associations per JVMS 2.6.1. `Uninitialized` (never written on this
//! path) and `Unusable` (invalidated by an overwrite) stay distinct.
//!
//! Note: the M2-004 §5.5 example marks untouched slots 3/4 as Unusable
//! after `lstore_1`; JVMS 2.6.1 only invalidates the written range and
//! broken pair links, so this implementation follows JVMS (registered
//! as a spec-example correction in the M2 acceptance report).

use serde::Serialize;

use super::error::SemanticError;
use super::types::VerificationType;

/// One local variable slot state (JRX-M2-004 §3.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum LocalVariableSlot {
    /// Not yet written on the current path.
    Uninitialized,
    /// Holds a verification value.
    Value(VerificationType),
    /// Second slot of a category 2 value in the previous slot.
    SecondSlot,
    /// Invalidated by an overwrite or pair break; not readable.
    Unusable,
}

/// Immutable local variable state (snapshot form).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalVariableSnapshot {
    /// Slot states, index 0..max_locals.
    pub slots: Vec<LocalVariableSlot>,
}

/// Abstract local variable table of one method frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalVariableState {
    slots: Vec<LocalVariableSlot>,
    max_locals: u16,
}

impl LocalVariableState {
    /// Creates a table with all slots uninitialized (JRX-M2-004 §6.1).
    pub fn new(max_locals: u16) -> Self {
        Self {
            slots: vec![LocalVariableSlot::Uninitialized; usize::from(max_locals)],
            max_locals,
        }
    }

    /// Declared slot capacity.
    pub fn max_locals(&self) -> u16 {
        self.max_locals
    }

    /// Slot states in index order.
    pub fn slots(&self) -> &[LocalVariableSlot] {
        &self.slots
    }

    /// Direct slot placement for frame construction (merge, StackMap
    /// restoration). Bypasses overwrite invalidation, which applies to
    /// instruction writes only; callers must keep pair invariants.
    pub(crate) fn set_slot_raw(&mut self, index: u16, slot: LocalVariableSlot) {
        if let Ok(position) = self.check_index(index) {
            self.slots[position] = slot;
        }
    }

    fn check_index(&self, index: u16) -> Result<usize, SemanticError> {
        if index >= self.max_locals {
            return Err(SemanticError::LocalIndexOutOfRange {
                index: u32::from(index),
                max_locals: self.max_locals,
            });
        }
        Ok(usize::from(index))
    }

    /// Reads a category 1 value slot; SecondSlot/Unusable/Uninitialized
    /// are not readable (JRX-M2-004 §6.2).
    pub fn read(&self, index: u16) -> Result<&VerificationType, SemanticError> {
        let slot_index = self.check_index(index)?;
        match &self.slots[slot_index] {
            LocalVariableSlot::Value(value) => Ok(value),
            _ => Err(SemanticError::UnusableLocal {
                index: u32::from(index),
            }),
        }
    }

    /// Reads a category 2 value, verifying both slots (JRX-M2-004 §4.4).
    pub fn read_category2(&self, index: u16) -> Result<&VerificationType, SemanticError> {
        let slot_index = self.check_index(index)?;
        let second = slot_index + 1;
        if second >= self.slots.len() {
            return Err(SemanticError::LocalIndexOutOfRange {
                index: u32::try_from(second).unwrap_or(u32::MAX),
                max_locals: self.max_locals,
            });
        }
        match (&self.slots[slot_index], &self.slots[second]) {
            (LocalVariableSlot::Value(value), LocalVariableSlot::SecondSlot)
                if value.is_category2() =>
            {
                Ok(value)
            }
            (LocalVariableSlot::Value(value), _) => Err(SemanticError::LocalTypeMismatch {
                index: u32::from(index),
                expected: "category 2 value with SecondSlot".to_string(),
                found: value.describe(),
            }),
            _ => Err(SemanticError::UnusableLocal {
                index: u32::from(index),
            }),
        }
    }

    /// Writes a value, handling all overwrite associations
    /// (JRX-M2-004 §5–6, JVMS 2.6.1). Atomic on failure.
    pub fn write(&mut self, index: u16, value: VerificationType) -> Result<(), SemanticError> {
        let slot_index = self.check_index(index)?;
        let width = value.slot_width();
        let end = slot_index + width as usize; // exclusive
        if end > self.slots.len() {
            return Err(SemanticError::LocalIndexOutOfRange {
                index: u32::try_from(end - 1).unwrap_or(u32::MAX),
                max_locals: self.max_locals,
            });
        }
        // Work on a copy so any failure leaves the state untouched.
        let mut slots = self.slots.clone();
        // Invalidate pair links of every overwritten slot.
        for overwritten in slot_index..end {
            match &slots[overwritten] {
                LocalVariableSlot::SecondSlot
                    if overwritten > 0
                        && matches!(
                            slots[overwritten - 1],
                            LocalVariableSlot::Value(ref v) if v.is_category2()
                        ) =>
                {
                    // The head of the broken pair becomes unusable.
                    slots[overwritten - 1] = LocalVariableSlot::Unusable;
                }
                LocalVariableSlot::Value(old)
                    if old.is_category2()
                        && overwritten + 1 < slots.len()
                        && slots[overwritten + 1] == LocalVariableSlot::SecondSlot =>
                {
                    // The second slot of the overwritten pair becomes unusable.
                    slots[overwritten + 1] = LocalVariableSlot::Unusable;
                }
                _ => {}
            }
        }
        slots[slot_index] = LocalVariableSlot::Value(value);
        if width == 2 {
            slots[slot_index + 1] = LocalVariableSlot::SecondSlot;
        }
        self.slots = slots;
        Ok(())
    }

    /// iinc: the slot must hold Integer; the type is unchanged
    /// (JRX-M2-004 §7, JVMS iinc).
    pub fn increment(&mut self, index: u16) -> Result<(), SemanticError> {
        let value = self.read(index)?.clone();
        if value != VerificationType::Integer {
            return Err(SemanticError::LocalTypeMismatch {
                index: u32::from(index),
                expected: VerificationType::Integer.describe(),
                found: value.describe(),
            });
        }
        self.write(index, VerificationType::Integer)
    }

    /// Captures the full state.
    pub fn snapshot(&self) -> LocalVariableSnapshot {
        LocalVariableSnapshot {
            slots: self.slots.clone(),
        }
    }

    /// Restores from a snapshot, revalidating length and pair invariants.
    pub fn from_snapshot(
        snapshot: &LocalVariableSnapshot,
        max_locals: u16,
    ) -> Result<Self, SemanticError> {
        if snapshot.slots.len() != usize::from(max_locals) {
            return Err(SemanticError::InvalidFrame {
                detail: format!(
                    "local snapshot length {} != max_locals {max_locals}",
                    snapshot.slots.len()
                ),
            });
        }
        let state = Self {
            slots: snapshot.slots.clone(),
            max_locals,
        };
        state.check_invariants()?;
        Ok(state)
    }

    /// Verifies pair consistency: every SecondSlot follows a category 2
    /// value, and every category 2 value is followed by SecondSlot
    /// (JRX-M2-010 §7.3).
    pub fn check_invariants(&self) -> Result<(), SemanticError> {
        for (index, slot) in self.slots.iter().enumerate() {
            match slot {
                LocalVariableSlot::SecondSlot => {
                    let head_ok = index > 0
                        && matches!(
                            self.slots[index - 1],
                            LocalVariableSlot::Value(ref v) if v.is_category2()
                        );
                    if !head_ok {
                        return Err(SemanticError::LocalInvariantViolation {
                            detail: format!("orphan SecondSlot at {index}"),
                        });
                    }
                }
                LocalVariableSlot::Value(value) if value.is_category2() => {
                    let tail_ok = self.slots.get(index + 1) == Some(&LocalVariableSlot::SecondSlot);
                    if !tail_ok {
                        return Err(SemanticError::LocalInvariantViolation {
                            detail: format!("category 2 value at {index} without SecondSlot"),
                        });
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use VerificationType::{Double, Float, Integer, Long};

    fn object() -> VerificationType {
        VerificationType::object("java/lang/Object")
    }

    fn state(max: u16) -> LocalVariableState {
        LocalVariableState::new(max)
    }

    #[test]
    fn initial_slots_are_uninitialized_not_top() {
        let state = state(4);
        assert_eq!(state.slots().len(), 4);
        assert!(
            state
                .slots()
                .iter()
                .all(|s| *s == LocalVariableSlot::Uninitialized)
        );
        assert_eq!(state.read(0).unwrap_err().code(), "CV-SEM-LOCAL-003");
    }

    #[test]
    fn index_bounds_are_enforced() {
        let mut state = state(2);
        assert_eq!(state.read(2).unwrap_err().code(), "CV-SEM-LOCAL-001");
        assert_eq!(
            state.write(2, Integer).unwrap_err().code(),
            "CV-SEM-LOCAL-001"
        );
        // Category 2 needs both slots inside max_locals.
        assert_eq!(state.write(1, Long).unwrap_err().code(), "CV-SEM-LOCAL-001");
        assert!(state.write(0, Long).is_ok());
    }

    #[test]
    fn double_slot_write_and_read() {
        let mut state = state(4);
        state.write(1, Long).unwrap();
        assert_eq!(state.slots()[1], LocalVariableSlot::Value(Long));
        assert_eq!(state.slots()[2], LocalVariableSlot::SecondSlot);
        assert_eq!(state.read_category2(1).unwrap(), &Long);
        // Reading the second slot directly is illegal.
        assert_eq!(state.read(2).unwrap_err().code(), "CV-SEM-LOCAL-003");
        // Reading a category 1 slot as category 2 fails.
        state.write(3, Integer).unwrap();
        assert!(state.read_category2(3).is_err());
        state.check_invariants().unwrap();
    }

    #[test]
    fn overwrite_scenario_1_plain_value() {
        let mut state = state(3);
        state.write(0, Integer).unwrap();
        state.write(1, Integer).unwrap();
        state.write(2, object()).unwrap();
        state.write(1, object()).unwrap();
        assert_eq!(state.slots()[1], LocalVariableSlot::Value(object()));
        assert_eq!(state.slots()[2], LocalVariableSlot::Value(object()));
    }

    #[test]
    fn overwrite_scenario_2_category2_head() {
        let mut state = state(4);
        state.write(0, Integer).unwrap();
        state.write(1, Long).unwrap();
        state.write(3, object()).unwrap();
        // Category 1 over the Long head breaks the pair.
        state.write(1, object()).unwrap();
        assert_eq!(state.slots()[1], LocalVariableSlot::Value(object()));
        assert_eq!(state.slots()[2], LocalVariableSlot::Unusable);
        assert_eq!(state.slots()[3], LocalVariableSlot::Value(object()));
        state.check_invariants().unwrap();
    }

    #[test]
    fn overwrite_scenario_3_category2_second_slot() {
        let mut state = state(4);
        state.write(0, Integer).unwrap();
        state.write(1, Long).unwrap();
        state.write(3, object()).unwrap();
        // Category 1 over the SecondSlot invalidates the head.
        state.write(2, object()).unwrap();
        assert_eq!(state.slots()[1], LocalVariableSlot::Unusable);
        assert_eq!(state.slots()[2], LocalVariableSlot::Value(object()));
        state.check_invariants().unwrap();
    }

    #[test]
    fn overwrite_scenario_4_category2_write_follows_jvms() {
        let mut state = state(5);
        state.write(0, Integer).unwrap();
        state.write(1, object()).unwrap();
        state.write(2, Integer).unwrap();
        state.write(3, Long).unwrap();
        // lstore_1: only slots 1/2 are written; the untouched Long pair
        // at 3/4 stays valid (JVMS 2.6.1; M2-004 §5.5 example corrected).
        state.write(1, Long).unwrap();
        assert_eq!(state.slots()[0], LocalVariableSlot::Value(Integer));
        assert_eq!(state.slots()[1], LocalVariableSlot::Value(Long));
        assert_eq!(state.slots()[2], LocalVariableSlot::SecondSlot);
        assert_eq!(state.slots()[3], LocalVariableSlot::Value(Long));
        assert_eq!(state.slots()[4], LocalVariableSlot::SecondSlot);
        state.check_invariants().unwrap();
    }

    #[test]
    fn category2_over_existing_category2_invalidates_old_tail() {
        let mut state = state(4);
        state.write(1, Long).unwrap(); // slots 1,2
        // New Long at 0 covers slot 0 and the old head at 1; the old
        // SecondSlot at 2 is overwritten by the new SecondSlot.
        state.write(0, Double).unwrap();
        assert_eq!(state.slots()[0], LocalVariableSlot::Value(Double));
        assert_eq!(state.slots()[1], LocalVariableSlot::SecondSlot);
        assert_eq!(state.slots()[2], LocalVariableSlot::Unusable);
        state.check_invariants().unwrap();
    }

    #[test]
    fn iinc_requires_integer() {
        let mut state = state(2);
        state.write(0, Integer).unwrap();
        state.increment(0).unwrap();
        assert_eq!(state.read(0).unwrap(), &Integer);
        state.write(1, Float).unwrap();
        assert_eq!(state.increment(1).unwrap_err().code(), "CV-SEM-LOCAL-002");
        assert_eq!(state.increment(0).unwrap(), ());
    }

    #[test]
    fn wide_indices_use_full_u16_range() {
        let mut state = state(300);
        state.write(299, Integer).unwrap();
        assert_eq!(state.read(299).unwrap(), &Integer);
        assert!(state.write(299, Long).is_err());
        state.write(298, Long).unwrap();
        assert_eq!(state.read_category2(298).unwrap(), &Long);
    }

    #[test]
    fn snapshot_round_trip_and_invariant_rejection() {
        let mut state = state(4);
        state.write(0, Integer).unwrap();
        state.write(1, Long).unwrap();
        let snapshot = state.snapshot();
        let restored = LocalVariableState::from_snapshot(&snapshot, 4).unwrap();
        assert_eq!(restored, state);
        // Wrong length rejected.
        assert!(LocalVariableState::from_snapshot(&snapshot, 5).is_err());
        // Orphan SecondSlot rejected.
        let mut bad = snapshot.clone();
        bad.slots[0] = LocalVariableSlot::SecondSlot;
        let error = LocalVariableState::from_snapshot(&bad, 4).unwrap_err();
        assert_eq!(error.code(), "CV-SEM-LOCAL-004");
        // Category 2 without tail rejected.
        let mut bad = snapshot;
        bad.slots[2] = LocalVariableSlot::Unusable;
        assert!(LocalVariableState::from_snapshot(&bad, 4).is_err());
    }

    #[test]
    fn failed_write_is_atomic() {
        let mut state = state(2);
        state.write(0, Long).unwrap();
        let before = state.snapshot();
        assert!(state.write(1, Long).is_err());
        assert_eq!(state.snapshot(), before);
    }
}
