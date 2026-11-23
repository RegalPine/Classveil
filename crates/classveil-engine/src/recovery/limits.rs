//! Recovery resource limits and budgets (JRX-M4-001 §18, frozen plan
//! decision 5).
//!
//! Every bound is checked with comparison-only arithmetic (no unbounded
//! container is ever grown past its cap), the allocation accounting
//! reuses the M1 [`AllocationBudget`] and cancellation reuses the M3
//! [`CancellationToken`] — recovery never forks a second budget or
//! cancellation mechanism. Exhaustion yields `Partial` (or `Cancelled`)
//! results with a recorded reason, never `Complete`.

use serde::Serialize;

use crate::analysis::error::AnalysisError;
pub use crate::analysis::limits::CancellationToken;
use crate::classfile::limits::AllocationBudget;

use super::RecoveryError;

/// Configurable resource limits for one recovery run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RecoveryLimits {
    /// Maximum expression nesting depth (default 64, JRX-M4-003).
    pub max_expression_depth: u32,
    /// Maximum control-flow region nesting depth (default 32, M4-005).
    pub max_region_depth: u32,
    /// Maximum regions per method (default 4096, JRX-M4-005).
    pub max_region_count: u32,
    /// Maximum statements per method (default 65536, JRX-M4-004).
    pub max_statements_per_method: u32,
    /// Maximum AST nodes per compilation unit (default 262144, M4-008).
    pub max_ast_nodes: u32,
    /// Maximum generated source lines per unit (default 65536, M4-009).
    pub max_source_lines_per_unit: u32,
    /// Total owned allocation budget in bytes (default 128 MiB).
    pub max_total_allocation: u64,
}

impl Default for RecoveryLimits {
    fn default() -> Self {
        Self {
            max_expression_depth: 64,
            max_region_depth: 32,
            max_region_count: 4_096,
            max_statements_per_method: 65_536,
            max_ast_nodes: 262_144,
            max_source_lines_per_unit: 65_536,
            max_total_allocation: 128 * 1024 * 1024,
        }
    }
}

macro_rules! limit_check {
    ($self:expr, $field:ident, $label:literal, $observed:expr) => {{
        let observed = $observed;
        if observed > $self.$field {
            Err(RecoveryError::ResourceLimitExceeded {
                resource: $label.to_string(),
            })
        } else {
            Ok(())
        }
    }};
}

impl RecoveryLimits {
    /// Checks one expression nesting depth against the cap.
    pub fn check_expression_depth(&self, depth: u32) -> Result<(), RecoveryError> {
        limit_check!(
            self,
            max_expression_depth,
            "recovery_expression_depth",
            depth
        )
    }

    /// Checks one region nesting depth against the cap.
    pub fn check_region_depth(&self, depth: u32) -> Result<(), RecoveryError> {
        limit_check!(self, max_region_depth, "recovery_region_depth", depth)
    }

    /// Checks the region count of one method against the cap.
    pub fn check_region_count(&self, count: u32) -> Result<(), RecoveryError> {
        limit_check!(self, max_region_count, "recovery_region_count", count)
    }

    /// Checks the statement count of one method against the cap.
    pub fn check_statement_count(&self, count: u32) -> Result<(), RecoveryError> {
        limit_check!(
            self,
            max_statements_per_method,
            "recovery_statements_per_method",
            count
        )
    }

    /// Checks the AST node count of one compilation unit against the cap.
    pub fn check_ast_nodes(&self, count: u32) -> Result<(), RecoveryError> {
        limit_check!(self, max_ast_nodes, "recovery_ast_nodes", count)
    }

    /// Checks the generated source line count against the cap.
    pub fn check_source_lines(&self, count: u32) -> Result<(), RecoveryError> {
        limit_check!(
            self,
            max_source_lines_per_unit,
            "recovery_source_lines_per_unit",
            count
        )
    }

    /// Checks every observed counter of a stage in one pass, reporting
    /// the first violated bound in declaration order (deterministic).
    /// Expression and region *depths* are per-recursion checks and are
    /// not part of the aggregate statistics.
    pub fn check_statistics(&self, stats: &RecoveryStatistics) -> Result<(), RecoveryError> {
        self.check_region_count(stats.regions)?;
        self.check_statement_count(stats.statements)?;
        self.check_ast_nodes(stats.ast_nodes)?;
        self.check_source_lines(stats.source_lines)?;
        Ok(())
    }

    /// Fails with [`RecoveryError::Cancelled`] when cancellation was
    /// requested (checked at every stage boundary).
    pub fn check_cancelled(&self, token: &CancellationToken) -> Result<(), RecoveryError> {
        check_cancelled(token)
    }
}

/// Cooperative cancellation check for recovery stages.
///
/// Reuses the M3 token, so a caller cancelling an analysis also stops
/// the recovery that follows it.
pub fn check_cancelled(token: &CancellationToken) -> Result<(), RecoveryError> {
    match token.check() {
        Ok(()) => Ok(()),
        Err(AnalysisError::Cancelled) => Err(RecoveryError::Cancelled),
        Err(other) => Err(RecoveryError::Internal {
            detail: other.to_string(),
        }),
    }
}

/// Allocation accounting for recovery stages, reusing the M1 budget.
#[derive(Debug)]
pub struct RecoveryBudget {
    inner: AllocationBudget,
}

impl RecoveryBudget {
    /// Creates a budget with the given byte limit.
    pub fn new(limit: u64) -> Self {
        Self {
            inner: AllocationBudget::new(limit),
        }
    }

    /// Creates a budget from the frozen recovery defaults.
    pub fn from_limits(limits: &RecoveryLimits) -> Self {
        Self::new(limits.max_total_allocation)
    }

    /// Bytes charged so far.
    pub fn used(&self) -> u64 {
        self.inner.used()
    }

    /// Reserves `bytes` of allocation, failing when the budget is exceeded.
    pub fn charge(&mut self, bytes: u64) -> Result<(), RecoveryError> {
        self.inner
            .charge(bytes)
            .map_err(|_| RecoveryError::ResourceLimitExceeded {
                resource: "recovery_total_allocation".to_string(),
            })
    }
}

/// Counters observed by the limit checks (JRX-M4-001 §19 statistics).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct RecoveryStatistics {
    /// Expressions produced.
    pub expressions: u32,
    /// Statements produced.
    pub statements: u32,
    /// Control-flow regions produced (also carries the maximum depth seen).
    pub regions: u32,
    /// AST nodes produced.
    pub ast_nodes: u32,
    /// Generated source lines.
    pub source_lines: u32,
    /// Bytes charged to the recovery allocation budget.
    pub charged_bytes: u64,
}

impl RecoveryStatistics {
    /// Adds another stage's counters (checked arithmetic, saturating at
    /// the limits so a runaway stage cannot wrap a counter).
    pub fn saturating_add(&self, other: &Self) -> Self {
        Self {
            expressions: self.expressions.saturating_add(other.expressions),
            statements: self.statements.saturating_add(other.statements),
            regions: self.regions.saturating_add(other.regions),
            ast_nodes: self.ast_nodes.saturating_add(other.ast_nodes),
            source_lines: self.source_lines.saturating_add(other.source_lines),
            charged_bytes: self.charged_bytes.saturating_add(other.charged_bytes),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_frozen_decision() {
        let limits = RecoveryLimits::default();
        assert_eq!(limits.max_expression_depth, 64);
        assert_eq!(limits.max_region_depth, 32);
        assert_eq!(limits.max_region_count, 4_096);
        assert_eq!(limits.max_statements_per_method, 65_536);
        assert_eq!(limits.max_ast_nodes, 262_144);
        assert_eq!(limits.max_source_lines_per_unit, 65_536);
        assert_eq!(limits.max_total_allocation, 128 * 1024 * 1024);
    }

    #[test]
    fn boundary_values_are_accepted() {
        let limits = RecoveryLimits {
            max_expression_depth: 4,
            max_region_depth: 2,
            max_region_count: 3,
            max_statements_per_method: 5,
            max_ast_nodes: 6,
            max_source_lines_per_unit: 7,
            max_total_allocation: 1024,
        };
        assert!(limits.check_expression_depth(4).is_ok());
        assert!(limits.check_region_depth(2).is_ok());
        assert!(limits.check_region_count(3).is_ok());
        assert!(limits.check_statement_count(5).is_ok());
        assert!(limits.check_ast_nodes(6).is_ok());
        assert!(limits.check_source_lines(7).is_ok());
        assert!(limits.check_expression_depth(5).is_err());
    }

    #[test]
    fn violations_name_the_exhausted_budget() {
        let limits = RecoveryLimits::default();
        let error = limits
            .check_ast_nodes(limits.max_ast_nodes + 1)
            .unwrap_err();
        assert_eq!(error.code(), "CV-RCV-RES-001");
        assert_eq!(
            error,
            RecoveryError::ResourceLimitExceeded {
                resource: "recovery_ast_nodes".to_string(),
            }
        );
    }

    #[test]
    fn no_overflow_at_u32_max() {
        let limits = RecoveryLimits::default();
        assert!(limits.check_expression_depth(u32::MAX).is_err());
        assert!(limits.check_ast_nodes(u32::MAX).is_err());
    }

    #[test]
    fn statistics_aggregation_saturates() {
        let a = RecoveryStatistics {
            expressions: 3,
            statements: 4,
            regions: 5,
            ast_nodes: 6,
            source_lines: 7,
            charged_bytes: 8,
        };
        let b = RecoveryStatistics {
            expressions: u32::MAX,
            ..RecoveryStatistics::default()
        };
        let sum = a.saturating_add(&b);
        assert_eq!(sum.expressions, u32::MAX);
        assert_eq!(sum.statements, 4);
        assert_eq!(sum.charged_bytes, 8);
    }

    #[test]
    fn budget_charge_failure_is_recovery_resource_error() {
        let mut budget = RecoveryBudget::new(64);
        budget.charge(64).unwrap();
        let error = budget.charge(1).unwrap_err();
        assert_eq!(error.code(), "CV-RCV-RES-001");
        assert_eq!(budget.used(), 64);
    }

    #[test]
    fn cancellation_is_shared_and_maps_to_recovery_error() {
        let token = CancellationToken::new();
        let clone = token.clone();
        assert!(check_cancelled(&token).is_ok());
        clone.cancel();
        assert_eq!(
            check_cancelled(&token).unwrap_err(),
            RecoveryError::Cancelled
        );
        assert_eq!(
            RecoveryLimits::default()
                .check_cancelled(&token)
                .unwrap_err(),
            RecoveryError::Cancelled
        );
    }
}
