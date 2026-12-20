//! Deterministic resource budgets (PREVIEW_ARCHITECTURE §5.2, ADR-0033 D-2).
//!
//! Limits are logical and deterministic — never wall-clock timers. A limit
//! violation stops evaluation and labels the output `incomplete` with an
//! explicit category/budget/consumed triple.

/// Initial default budgets (adjustable only by documented revision — they
/// fold into output identity via the determinism key).
pub const DEFAULT_BUDGETS: Budgets = Budgets {
    steps: 10_000_000,
    heap_bytes: 67_108_864,
    frames: 1_000,
    events: 10_000,
    mock_calls: 10_000,
    depth: 64,
    value_size: 1_000_000,
    output_bytes: 67_108_864,
};

/// A budget category (the diagnostic category of a limit hit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitCategory {
    /// MIR interpreter steps.
    Steps,
    /// Interpreter heap bytes.
    Heap,
    /// Render frames (schedule-compute/execute cycles).
    Frames,
    /// Event dispatches.
    Events,
    /// Mock calls.
    MockCalls,
    /// Expression/call recursion depth.
    Depth,
    /// Single string/collection element cap.
    ValueSize,
    /// Total output bytes.
    Output,
}

impl LimitCategory {
    /// Stable category name (matches the provenance `limits_profile` keys).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Steps => "steps",
            Self::Heap => "heap",
            Self::Frames => "frames",
            Self::Events => "events",
            Self::MockCalls => "mock-calls",
            Self::Depth => "depth",
            Self::ValueSize => "value-size",
            Self::Output => "output",
        }
    }
}

/// Deterministic budget profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budgets {
    /// MIR interpreter steps per preview run.
    pub steps: u64,
    /// Interpreter heap bytes.
    pub heap_bytes: u64,
    /// Render frames.
    pub frames: u64,
    /// Event dispatches.
    pub events: u64,
    /// Mock calls.
    pub mock_calls: u64,
    /// Recursion depth.
    pub depth: u64,
    /// Single string/collection element cap.
    pub value_size: u64,
    /// Total output bytes.
    pub output_bytes: u64,
}

impl Budgets {
    /// The limits profile as provenance pairs (fixed order).
    #[must_use]
    pub fn profile(self) -> Vec<(String, u64)> {
        [
            (LimitCategory::Steps, self.steps),
            (LimitCategory::Heap, self.heap_bytes),
            (LimitCategory::Frames, self.frames),
            (LimitCategory::Events, self.events),
            (LimitCategory::MockCalls, self.mock_calls),
            (LimitCategory::Depth, self.depth),
            (LimitCategory::ValueSize, self.value_size),
            (LimitCategory::Output, self.output_bytes),
        ]
        .iter()
        .map(|(c, v)| (c.as_str().to_string(), *v))
        .collect()
    }
}

/// A deterministic limit violation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitExceeded {
    /// Violated budget category.
    pub category: LimitCategory,
    /// Configured budget.
    pub budget: u64,
    /// Consumed amount at the violation (budget + 1 for incremental
    /// counters, or the attempted size for size caps).
    pub consumed: u64,
}

/// Live counters against a [`Budgets`] profile.
#[derive(Clone, Debug)]
pub struct LimitCounters {
    /// Active budgets.
    pub budgets: Budgets,
    steps: u64,
    heap_bytes: u64,
    frames: u64,
    events: u64,
    mock_calls: u64,
    depth: u64,
}

impl LimitCounters {
    /// New counters for `budgets`.
    #[must_use]
    pub fn new(budgets: Budgets) -> Self {
        Self {
            budgets,
            steps: 0,
            heap_bytes: 0,
            frames: 0,
            events: 0,
            mock_calls: 0,
            depth: 0,
        }
    }

    /// Consume `n` interpreter steps.
    pub fn step(&mut self, n: u64) -> Result<(), LimitExceeded> {
        self.steps += n;
        if self.steps > self.budgets.steps {
            return Err(LimitExceeded {
                category: LimitCategory::Steps,
                budget: self.budgets.steps,
                consumed: self.steps,
            });
        }
        Ok(())
    }

    /// Consume `n` heap bytes.
    pub fn alloc(&mut self, n: u64) -> Result<(), LimitExceeded> {
        self.heap_bytes += n;
        if self.heap_bytes > self.budgets.heap_bytes {
            return Err(LimitExceeded {
                category: LimitCategory::Heap,
                budget: self.budgets.heap_bytes,
                consumed: self.heap_bytes,
            });
        }
        Ok(())
    }

    /// Consume one frame.
    pub fn frame(&mut self) -> Result<(), LimitExceeded> {
        self.frames += 1;
        if self.frames > self.budgets.frames {
            return Err(LimitExceeded {
                category: LimitCategory::Frames,
                budget: self.budgets.frames,
                consumed: self.frames,
            });
        }
        Ok(())
    }

    /// Consume one event dispatch.
    pub fn event(&mut self) -> Result<(), LimitExceeded> {
        self.events += 1;
        if self.events > self.budgets.events {
            return Err(LimitExceeded {
                category: LimitCategory::Events,
                budget: self.budgets.events,
                consumed: self.events,
            });
        }
        Ok(())
    }

    /// Consume one mock call.
    pub fn mock_call(&mut self) -> Result<(), LimitExceeded> {
        self.mock_calls += 1;
        if self.mock_calls > self.budgets.mock_calls {
            return Err(LimitExceeded {
                category: LimitCategory::MockCalls,
                budget: self.budgets.mock_calls,
                consumed: self.mock_calls,
            });
        }
        Ok(())
    }

    /// Enter one recursion level (returns the exit guard result via
    /// [`DepthGuard::leave`]).
    pub fn enter(&mut self) -> Result<(), LimitExceeded> {
        self.depth += 1;
        if self.depth > self.budgets.depth {
            return Err(LimitExceeded {
                category: LimitCategory::Depth,
                budget: self.budgets.depth,
                consumed: self.depth,
            });
        }
        Ok(())
    }

    /// Leave one recursion level.
    pub fn leave(&mut self) {
        self.depth -= 1;
    }

    /// Check a single value size (string bytes / collection elements).
    pub fn check_value_size(&self, size: u64) -> Result<(), LimitExceeded> {
        if size > self.budgets.value_size {
            return Err(LimitExceeded {
                category: LimitCategory::ValueSize,
                budget: self.budgets.value_size,
                consumed: size,
            });
        }
        Ok(())
    }

    /// Check a produced output size.
    pub fn check_output_size(&self, size: u64) -> Result<(), LimitExceeded> {
        if size > self.budgets.output_bytes {
            return Err(LimitExceeded {
                category: LimitCategory::Output,
                budget: self.budgets.output_bytes,
                consumed: size,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_budget_trips_deterministically_with_explicit_detail() {
        let small = Budgets {
            steps: 3,
            heap_bytes: 8,
            frames: 1,
            events: 1,
            mock_calls: 1,
            depth: 1,
            value_size: 4,
            output_bytes: 4,
        };
        let mut c = LimitCounters::new(small);
        assert!(c.step(1).is_ok());
        assert!(c.step(1).is_ok());
        let err = c.step(2).unwrap_err();
        assert_eq!(
            err,
            LimitExceeded {
                category: LimitCategory::Steps,
                budget: 3,
                consumed: 4
            }
        );

        let mut c = LimitCounters::new(small);
        assert_eq!(
            c.alloc(9).unwrap_err(),
            LimitExceeded {
                category: LimitCategory::Heap,
                budget: 8,
                consumed: 9
            }
        );
        let mut c = LimitCounters::new(small);
        assert!(c.frame().is_ok());
        assert_eq!(c.frame().unwrap_err().category, LimitCategory::Frames);
        let mut c = LimitCounters::new(small);
        assert!(c.event().is_ok());
        assert_eq!(c.event().unwrap_err().category, LimitCategory::Events);
        let mut c = LimitCounters::new(small);
        assert!(c.mock_call().is_ok());
        assert_eq!(
            c.mock_call().unwrap_err().category,
            LimitCategory::MockCalls
        );
        let mut c = LimitCounters::new(small);
        assert!(c.enter().is_ok());
        assert_eq!(c.enter().unwrap_err().category, LimitCategory::Depth);
        let c = LimitCounters::new(small);
        assert_eq!(
            c.check_value_size(5).unwrap_err().category,
            LimitCategory::ValueSize
        );
        assert_eq!(
            c.check_output_size(5).unwrap_err().category,
            LimitCategory::Output
        );
    }

    #[test]
    fn repeated_runs_trip_at_the_same_point() {
        let run = || {
            let mut c = LimitCounters::new(DEFAULT_BUDGETS);
            let mut consumed = 0;
            for _ in 0..10 {
                if c.step(1).is_err() {
                    break;
                }
                consumed += 1;
            }
            consumed
        };
        assert_eq!(run(), 10);
        assert_eq!(run(), 10);
    }

    #[test]
    fn the_profile_is_fixed_order_and_named() {
        let profile = DEFAULT_BUDGETS.profile();
        assert_eq!(profile[0].0, "steps");
        assert_eq!(profile[5].0, "depth");
        assert_eq!(profile.len(), 8);
    }
}
