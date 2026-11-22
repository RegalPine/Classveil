//! Analysis resource budgets and cancellation (JRX-M3-001 §10).
//!
//! Every analysis honours these bounds regardless of options: block,
//! edge, SSA value and iteration counts are capped, allocations are
//! charged to a byte budget and long stages check the cooperative
//! cancellation token. Exhaustion yields Partial results with a
//! recorded reason, never Complete (frozen plan decision 8).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

use crate::classfile::limits::AllocationBudget;

use super::error::AnalysisError;

/// Configurable resource limits for one method analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AnalysisLimits {
    /// Maximum basic blocks per method (default 4096).
    pub max_blocks_per_method: u32,
    /// Maximum CFG edges per method (default 16384).
    pub max_edges_per_method: u32,
    /// Maximum SSA values per method (default 65535).
    pub max_ssa_values_per_method: u32,
    /// Maximum fixed-point iterations per analysis (default 256).
    pub max_fixed_point_iterations: u32,
    /// Maximum pending dominance/loop worklist entries (default 16384).
    pub max_dominance_worklist: u32,
    /// Total owned allocation budget in bytes (default 256 MiB).
    pub max_total_allocation: u64,
}

impl Default for AnalysisLimits {
    fn default() -> Self {
        Self {
            max_blocks_per_method: 4_096,
            max_edges_per_method: 16_384,
            max_ssa_values_per_method: 65_535,
            max_fixed_point_iterations: 256,
            max_dominance_worklist: 16_384,
            max_total_allocation: 256 * 1024 * 1024,
        }
    }
}

/// Allocation counter for analysis stages, reusing the M1 budget
/// accounting with analysis-stage error reporting.
#[derive(Debug)]
pub struct AnalysisBudget {
    inner: AllocationBudget,
}

impl AnalysisBudget {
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
    pub fn charge(&mut self, bytes: u64) -> Result<(), AnalysisError> {
        self.inner
            .charge(bytes)
            .map_err(|_| AnalysisError::ResourceLimitExceeded {
                resource: "analysis_total_allocation".to_string(),
            })
    }
}

/// Cooperative cancellation flag checked at stage boundaries
/// (simplified precursor of the JRX-TECH-009 runtime cancellation).
///
/// Cloning shares the same flag: cancelling one clone cancels every
/// holder of the same token.
#[derive(Debug, Clone, Default)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
}

impl CancellationToken {
    /// A fresh, not-yet-cancelled token.
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation; safe to call from any holder.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Whether cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Fails with [`AnalysisError::Cancelled`] when the token is set.
    pub fn check(&self) -> Result<(), AnalysisError> {
        if self.is_cancelled() {
            Err(AnalysisError::Cancelled)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_frozen_budgets() {
        let limits = AnalysisLimits::default();
        assert_eq!(limits.max_blocks_per_method, 4_096);
        assert_eq!(limits.max_edges_per_method, 16_384);
        assert_eq!(limits.max_ssa_values_per_method, 65_535);
        assert_eq!(limits.max_fixed_point_iterations, 256);
        assert_eq!(limits.max_dominance_worklist, 16_384);
        assert_eq!(limits.max_total_allocation, 256 * 1024 * 1024);
    }

    #[test]
    fn budget_charge_failure_is_analysis_resource_error() {
        let mut budget = AnalysisBudget::new(64);
        budget.charge(64).unwrap();
        let error = budget.charge(1).unwrap_err();
        assert_eq!(error.code(), "CV-ANL-RES-001");
        assert_eq!(budget.used(), 64);
    }

    #[test]
    fn cancellation_is_shared_across_clones() {
        let token = CancellationToken::new();
        let clone = token.clone();
        assert!(!clone.is_cancelled());
        token.cancel();
        assert!(clone.is_cancelled());
        assert_eq!(clone.check().unwrap_err(), AnalysisError::Cancelled);
    }
}
