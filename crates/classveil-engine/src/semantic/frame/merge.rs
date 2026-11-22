//! Single frame merge at a join point (JRX-M2-007 §12).
//!
//! M2 merges one pair of frames; multi-predecessor collection and
//! fixed-point iteration belong to M3. Local merges are pair-aware
//! (category 2 heads consume their SecondSlot); stack merges require
//! equal value counts and compatible categories at every position.

use super::super::locals::{LocalVariableSlot, LocalVariableState};
use super::super::stack::{OperandStack, StackValue};
use super::super::types::merge::{MergeDomain, TypeMergeResult, merge_types};
use super::super::types::{ClassHierarchy, VerificationType};
use super::state::FrameState;

/// Outcome of merging two frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameMergeResult {
    /// The merged join-point frame.
    Merged(FrameState),
    /// The paths cannot be reconciled.
    Incompatible,
    /// Hierarchy metadata is missing; no conclusion may be drawn.
    Unknown,
}

/// Merges two frames arriving at the same instruction offset.
pub fn merge_frames(
    left: &FrameState,
    right: &FrameState,
    hierarchy: &dyn ClassHierarchy,
) -> FrameMergeResult {
    if left.locals.max_locals() != right.locals.max_locals()
        || left.stack.max_stack_slots() != right.stack.max_stack_slots()
    {
        return FrameMergeResult::Incompatible;
    }
    let locals = match merge_locals(&left.locals, &right.locals, hierarchy) {
        Ok(locals) => locals,
        Err(result) => return result,
    };
    let stack = match merge_stacks(&left.stack, &right.stack, hierarchy) {
        Ok(stack) => stack,
        Err(result) => return result,
    };
    FrameMergeResult::Merged(FrameState { locals, stack })
}

/// `Err` carries the non-merged outcome; `Ok` the merged state.
fn merge_locals(
    left: &LocalVariableState,
    right: &LocalVariableState,
    hierarchy: &dyn ClassHierarchy,
) -> Result<LocalVariableState, FrameMergeResult> {
    let len = left.slots().len();
    let mut merged = LocalVariableState::new(left.max_locals());
    let mut index = 0usize;
    while index < len {
        let l = &left.slots()[index];
        let r = &right.slots()[index];
        let l_cat2 = matches!(l, LocalVariableSlot::Value(v) if v.is_category2());
        let r_cat2 = matches!(r, LocalVariableSlot::Value(v) if v.is_category2());
        if l_cat2 || r_cat2 {
            // A category 2 head on either side consumes two slots.
            if index + 1 >= len {
                return Err(FrameMergeResult::Incompatible);
            }
            if l_cat2 && r_cat2 {
                let LocalVariableSlot::Value(a) = l else {
                    return Err(FrameMergeResult::Incompatible);
                };
                let LocalVariableSlot::Value(b) = r else {
                    return Err(FrameMergeResult::Incompatible);
                };
                if left.slots()[index + 1] != LocalVariableSlot::SecondSlot
                    || right.slots()[index + 1] != LocalVariableSlot::SecondSlot
                {
                    return Err(FrameMergeResult::Incompatible);
                }
                match merge_types(a, b, MergeDomain::Locals, hierarchy) {
                    TypeMergeResult::Merged(value) if value.is_category2() => {
                        merged
                            .write(u16::try_from(index).unwrap_or(u16::MAX), value)
                            .map_err(|_| FrameMergeResult::Incompatible)?;
                    }
                    TypeMergeResult::Unknown => return Err(FrameMergeResult::Unknown),
                    _ => return Err(FrameMergeResult::Incompatible),
                }
            } else if matches!(l, LocalVariableSlot::Value(_))
                && matches!(r, LocalVariableSlot::Value(_))
            {
                // Category 2 vs category 1 value: irreconcilable.
                return Err(FrameMergeResult::Incompatible);
            } else if matches!(l, LocalVariableSlot::SecondSlot)
                || matches!(r, LocalVariableSlot::SecondSlot)
            {
                return Err(FrameMergeResult::Incompatible);
            } else {
                // One path has no usable pair here: both slots unusable.
                invalidate(&mut merged, index);
                invalidate(&mut merged, index + 1);
            }
            index += 2;
            continue;
        }
        let slot = match (l, r) {
            (LocalVariableSlot::Value(a), LocalVariableSlot::Value(b)) => {
                match merge_types(a, b, MergeDomain::Locals, hierarchy) {
                    TypeMergeResult::Merged(value) => LocalVariableSlot::Value(value),
                    TypeMergeResult::Unknown => return Err(FrameMergeResult::Unknown),
                    TypeMergeResult::Incompatible => return Err(FrameMergeResult::Incompatible),
                }
            }
            (LocalVariableSlot::Uninitialized, LocalVariableSlot::Uninitialized) => {
                LocalVariableSlot::Uninitialized
            }
            (LocalVariableSlot::Unusable, LocalVariableSlot::Unusable) => {
                LocalVariableSlot::Unusable
            }
            // Orphan SecondSlot states break the pair invariant.
            (LocalVariableSlot::SecondSlot, _) | (_, LocalVariableSlot::SecondSlot) => {
                return Err(FrameMergeResult::Incompatible);
            }
            // Written on one path only: not reliably usable at the join.
            // (SecondSlot combinations were rejected above.)
            (
                LocalVariableSlot::Value(_)
                | LocalVariableSlot::Uninitialized
                | LocalVariableSlot::Unusable,
                _,
            ) => LocalVariableSlot::Unusable,
        };
        set_slot(&mut merged, index, slot);
        index += 1;
    }
    merged
        .check_invariants()
        .map_err(|_| FrameMergeResult::Incompatible)?;
    Ok(merged)
}

fn invalidate(state: &mut LocalVariableState, index: usize) {
    set_slot(state, index, LocalVariableSlot::Unusable);
}

fn set_slot(state: &mut LocalVariableState, index: usize, slot: LocalVariableSlot) {
    // Direct slot placement: merge builds a fresh state, bypassing
    // overwrite invalidation (which applies to instruction writes).
    let index = u16::try_from(index).unwrap_or(u16::MAX);
    if matches!(slot, LocalVariableSlot::Value(ref v) if v.is_category2()) {
        let _ = state.write(index, slot_value(&slot));
    } else {
        state.set_slot_raw(index, slot);
    }
}

fn slot_value(slot: &LocalVariableSlot) -> VerificationType {
    match slot {
        LocalVariableSlot::Value(v) => v.clone(),
        _ => VerificationType::Top,
    }
}

fn merge_stacks(
    left: &OperandStack,
    right: &OperandStack,
    hierarchy: &dyn ClassHierarchy,
) -> Result<OperandStack, FrameMergeResult> {
    if left.value_count() != right.value_count() {
        return Err(FrameMergeResult::Incompatible);
    }
    let mut merged = OperandStack::new(left.max_stack_slots());
    for (a, b) in left.values().iter().zip(right.values()) {
        if a.slots() != b.slots() {
            return Err(FrameMergeResult::Incompatible);
        }
        match merge_types(&a.value_type, &b.value_type, MergeDomain::Stack, hierarchy) {
            TypeMergeResult::Merged(value) => merged
                .push(StackValue::new(value))
                .map_err(|_| FrameMergeResult::Incompatible)?,
            TypeMergeResult::Unknown => return Err(FrameMergeResult::Unknown),
            TypeMergeResult::Incompatible => return Err(FrameMergeResult::Incompatible),
        }
    }
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::types::ObjectType;
    use crate::semantic::types::hierarchy::BuiltinHierarchy;
    use crate::semantic::types::verification_type::UninitializedObject;
    use VerificationType::{Double, Integer, Long, Null};

    fn h() -> BuiltinHierarchy {
        BuiltinHierarchy::new()
    }

    fn frame(max_locals: u16, max_stack: u16) -> FrameState {
        FrameState::new(max_locals, max_stack)
    }

    fn object(name: &str) -> VerificationType {
        VerificationType::object(name)
    }

    #[test]
    fn identical_frames_merge_unchanged() {
        let mut a = frame(4, 4);
        a.locals.write(0, Integer).unwrap();
        a.locals.write(1, Long).unwrap();
        a.stack.push(StackValue::new(Integer)).unwrap();
        let result = merge_frames(&a, &a.clone(), &h());
        assert_eq!(result, FrameMergeResult::Merged(a));
    }

    #[test]
    fn locals_merge_type_wise_with_pairs() {
        let mut a = frame(4, 4);
        a.locals.write(0, object("java/lang/String")).unwrap();
        a.locals.write(1, Long).unwrap();
        let mut b = frame(4, 4);
        b.locals.write(0, object("java/lang/Integer")).unwrap();
        b.locals.write(1, Long).unwrap();
        let FrameMergeResult::Merged(merged) = merge_frames(&a, &b, &h()) else {
            panic!("expected merge");
        };
        assert_eq!(merged.locals.read(0).unwrap(), &object("java/lang/Object"));
        assert_eq!(merged.locals.read_category2(1).unwrap(), &Long);
    }

    #[test]
    fn category_mismatch_in_locals_is_incompatible() {
        let mut a = frame(4, 4);
        a.locals.write(0, Long).unwrap();
        let mut b = frame(4, 4);
        b.locals.write(0, Integer).unwrap();
        assert_eq!(merge_frames(&a, &b, &h()), FrameMergeResult::Incompatible);
    }

    #[test]
    fn one_path_written_local_becomes_unusable() {
        let mut a = frame(4, 4);
        a.locals.write(0, Integer).unwrap();
        let b = frame(4, 4); // slot 0 uninitialized on this path
        let FrameMergeResult::Merged(merged) = merge_frames(&a, &b, &h()) else {
            panic!("expected merge");
        };
        assert_eq!(merged.locals.slots()[0], LocalVariableSlot::Unusable);
        // Category 2 on one path only: both slots unusable.
        let mut c = frame(4, 4);
        c.locals.write(1, Double).unwrap();
        let d = frame(4, 4);
        let FrameMergeResult::Merged(merged) = merge_frames(&c, &d, &h()) else {
            panic!("expected merge");
        };
        assert_eq!(merged.locals.slots()[1], LocalVariableSlot::Unusable);
        assert_eq!(merged.locals.slots()[2], LocalVariableSlot::Unusable);
    }

    #[test]
    fn stack_merge_requires_equal_counts_and_categories() {
        let mut a = frame(2, 8);
        a.stack.push(StackValue::new(Integer)).unwrap();
        let mut b = frame(2, 8);
        b.stack.push(StackValue::new(Integer)).unwrap();
        b.stack.push(StackValue::new(Null)).unwrap();
        assert_eq!(merge_frames(&a, &b, &h()), FrameMergeResult::Incompatible);
        // Category mismatch at one position.
        let mut c = frame(2, 8);
        c.stack.push(StackValue::new(Long)).unwrap();
        assert_eq!(merge_frames(&a, &c, &h()), FrameMergeResult::Incompatible);
        // Compatible reference merge.
        let mut d = frame(2, 8);
        d.stack
            .push(StackValue::new(object("java/lang/String")))
            .unwrap();
        let mut e = frame(2, 8);
        e.stack
            .push(StackValue::new(object("java/lang/Integer")))
            .unwrap();
        let FrameMergeResult::Merged(merged) = merge_frames(&d, &e, &h()) else {
            panic!("expected merge");
        };
        assert_eq!(
            merged.stack.peek().unwrap().value_type,
            object("java/lang/Object")
        );
    }

    #[test]
    fn uninitialized_identity_is_preserved() {
        let site = VerificationType::Uninitialized(UninitializedObject {
            allocation_site: 4,
            allocated_type: ObjectType::class("Test"),
        });
        let other = VerificationType::Uninitialized(UninitializedObject {
            allocation_site: 8,
            allocated_type: ObjectType::class("Test"),
        });
        let mut a = frame(2, 8);
        a.stack.push(StackValue::new(site.clone())).unwrap();
        let mut b = frame(2, 8);
        b.stack.push(StackValue::new(site)).unwrap();
        assert!(matches!(
            merge_frames(&a, &b, &h()),
            FrameMergeResult::Merged(_)
        ));
        let mut c = frame(2, 8);
        c.stack.push(StackValue::new(other)).unwrap();
        assert_eq!(merge_frames(&a, &c, &h()), FrameMergeResult::Incompatible);
        // Initialized vs uninitialized never merges unconditionally.
        let mut d = frame(2, 8);
        d.stack.push(StackValue::new(object("Test"))).unwrap();
        assert_eq!(merge_frames(&a, &d, &h()), FrameMergeResult::Incompatible);
    }

    #[test]
    fn missing_metadata_yields_unknown() {
        let mut a = frame(2, 8);
        a.stack
            .push(StackValue::new(object("com/example/A")))
            .unwrap();
        let mut b = frame(2, 8);
        b.stack
            .push(StackValue::new(object("com/example/B")))
            .unwrap();
        assert_eq!(merge_frames(&a, &b, &h()), FrameMergeResult::Unknown);
    }

    #[test]
    fn capacity_mismatch_is_incompatible() {
        let a = frame(2, 4);
        let b = frame(3, 4);
        assert_eq!(merge_frames(&a, &b, &h()), FrameMergeResult::Incompatible);
    }
}
