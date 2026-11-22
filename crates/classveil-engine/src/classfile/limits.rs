//! Parse resource budgets (JRX-M1-001 §10, JRX-M1-002 §9).
//!
//! External length fields are never trusted for allocation. Every owned
//! buffer built from untrusted input is charged against a shared allocation
//! budget before it is created.

use serde::Serialize;

use super::error::ClassParseError;

/// Configurable resource limits for a single class file parse.
///
/// Defaults are conservative engineering budgets, not JVM format maxima:
/// a format field being able to express a size does not justify allocating
/// it (JRX-M1-001 §10.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ParseLimits {
    /// Maximum accepted input size in bytes (default 32 MiB).
    pub max_class_file_size: u64,
    /// Maximum constant pool slots including unusable slots (default 65535).
    pub max_constant_pool_entries: u32,
    /// Maximum attributes per owner (default 65535, the u2 format maximum).
    pub max_attributes: u32,
    /// Maximum Code attribute byte array length (default 65535).
    pub max_code_length: u32,
    /// Total owned allocation budget in bytes (default 256 MiB).
    pub max_total_allocation: u64,
    /// Maximum annotation element_value recursion depth (default 64).
    pub max_annotation_depth: u32,
    /// Maximum tableswitch/lookupswitch case count (default 65536).
    pub max_switch_cases: u32,
}

impl Default for ParseLimits {
    fn default() -> Self {
        Self {
            max_class_file_size: 32 * 1024 * 1024,
            max_constant_pool_entries: 65_535,
            max_attributes: 65_535,
            max_code_length: 65_535,
            max_total_allocation: 256 * 1024 * 1024,
            max_annotation_depth: 64,
            max_switch_cases: 65_536,
        }
    }
}

/// Running allocation counter shared by all stages of one parse.
#[derive(Debug)]
pub struct AllocationBudget {
    limit: u64,
    used: u64,
}

impl AllocationBudget {
    /// Creates a budget with the given byte limit.
    pub fn new(limit: u64) -> Self {
        Self { limit, used: 0 }
    }

    /// Bytes charged so far.
    pub fn used(&self) -> u64 {
        self.used
    }

    /// Reserves `bytes` of allocation, failing when the budget is exceeded.
    pub fn charge(&mut self, bytes: u64) -> Result<(), ClassParseError> {
        let total =
            self.used
                .checked_add(bytes)
                .ok_or_else(|| ClassParseError::ResourceLimitExceeded {
                    resource: "total_allocation".to_string(),
                })?;
        if total > self.limit {
            return Err(ClassParseError::ResourceLimitExceeded {
                resource: "total_allocation".to_string(),
            });
        }
        self.used = total;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_conservative() {
        let limits = ParseLimits::default();
        assert_eq!(limits.max_class_file_size, 32 * 1024 * 1024);
        assert_eq!(limits.max_constant_pool_entries, 65_535);
        assert_eq!(limits.max_code_length, 65_535);
        assert_eq!(limits.max_total_allocation, 256 * 1024 * 1024);
        assert_eq!(limits.max_annotation_depth, 64);
    }

    #[test]
    fn budget_charges_accumulate() {
        let mut budget = AllocationBudget::new(100);
        budget.charge(40).unwrap();
        budget.charge(60).unwrap();
        assert_eq!(budget.used(), 100);
        assert!(budget.charge(1).is_err());
        // A failed charge must not corrupt the counter.
        assert_eq!(budget.used(), 100);
    }

    #[test]
    fn budget_overflow_is_a_resource_error() {
        let mut budget = AllocationBudget::new(u64::MAX);
        budget.charge(u64::MAX).unwrap();
        let error = budget.charge(1).unwrap_err();
        assert_eq!(error.code(), "CV-ENG-RES-001");
    }

    #[test]
    fn zero_limit_rejects_any_allocation() {
        let mut budget = AllocationBudget::new(0);
        assert!(budget.charge(0).is_ok());
        assert!(budget.charge(1).is_err());
    }
}
