//! Semantic resource budgets (JRX-M2-001 §16, JRX-M2-009 §20).
//!
//! Validation modes never disable resource safety: frame counts,
//! propagation iterations and allocations are bounded in every mode.

use serde::Serialize;

use crate::classfile::limits::AllocationBudget;

use super::error::SemanticError;

/// Configurable resource limits for semantic analysis of one class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SemanticLimits {
    /// Maximum methods analyzed per class (default 65535, the u2 maximum).
    pub max_methods_per_class: u32,
    /// Maximum instructions per method (default 65535).
    pub max_instructions_per_method: u32,
    /// Maximum derived frames per method (default 4096).
    pub max_frames_per_method: u32,
    /// Maximum worklist propagation iterations per method (default 64).
    pub max_propagation_iterations: u32,
    /// Maximum pending merge worklist entries (default 16384).
    pub max_merge_worklist: u32,
    /// Total owned allocation budget in bytes (default 256 MiB).
    pub max_total_allocation: u64,
}

impl Default for SemanticLimits {
    fn default() -> Self {
        Self {
            max_methods_per_class: 65_535,
            max_instructions_per_method: 65_535,
            max_frames_per_method: 4_096,
            max_propagation_iterations: 64,
            max_merge_worklist: 16_384,
            max_total_allocation: 256 * 1024 * 1024,
        }
    }
}

/// Allocation counter for semantic analysis, reusing the M1 budget
/// accounting with semantic-stage error reporting.
#[derive(Debug)]
pub struct SemanticBudget {
    inner: AllocationBudget,
}

impl SemanticBudget {
    /// Creates a budget with the given byte limit.
    pub fn new(limit: u64) -> Self {
        Self {
            inner: AllocationBudget::new(limit),
        }
    }

    /// Bytes charged so far.
    pub fn used(&self) -> u64 {
        self.inner.used()
    }

    /// Reserves `bytes` of allocation, failing when the budget is exceeded.
    pub fn charge(&mut self, bytes: u64) -> Result<(), SemanticError> {
        self.inner
            .charge(bytes)
            .map_err(|_| SemanticError::ResourceLimitExceeded {
                resource: "semantic_total_allocation".to_string(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_frozen_budgets() {
        let limits = SemanticLimits::default();
        assert_eq!(limits.max_methods_per_class, 65_535);
        assert_eq!(limits.max_instructions_per_method, 65_535);
        assert_eq!(limits.max_frames_per_method, 4_096);
        assert_eq!(limits.max_propagation_iterations, 64);
        assert_eq!(limits.max_merge_worklist, 16_384);
        assert_eq!(limits.max_total_allocation, 256 * 1024 * 1024);
    }

    #[test]
    fn budget_charge_failure_is_semantic_resource_error() {
        let mut budget = SemanticBudget::new(64);
        budget.charge(64).unwrap();
        let error = budget.charge(1).unwrap_err();
        assert_eq!(error.code(), "CV-SEM-ENG-002");
        // Failed charge must not corrupt the counter.
        assert_eq!(budget.used(), 64);
    }
}
