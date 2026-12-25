//! Host-enforced resource limits and per-invocation budget tracking (`PLUGIN_SECURITY.md §4`).

use std::time::{Duration, Instant};

use crate::codes::PluginError;
use crate::manifest::PluginLimits;

/// Observed resource consumption for one plugin invocation (`PLUGIN_SECURITY.md §7`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LimitsObserved {
    /// Peak linear memory allocated in bytes during this invocation.
    pub peak_memory_bytes: usize,
    /// Total Wasm instruction fuel consumed during this invocation.
    pub fuel_consumed: u64,
    /// Total host-broker calls attempted during this invocation.
    pub host_calls: u64,
    /// Total output bytes emitted during this invocation.
    pub output_bytes: usize,
    /// Total diagnostics emitted during this invocation.
    pub diagnostics_emitted: usize,
    /// Whether diagnostic count ceiling was reached and truncated.
    pub diagnostics_truncated: bool,
}

/// Mutable host-enforced budget state for a single isolated plugin invocation.
#[derive(Clone, Debug)]
pub struct InvocationBudget {
    /// Hard ceilings active for this invocation.
    pub limits: PluginLimits,
    /// Remaining instruction fuel.
    pub fuel_remaining: u64,
    /// Observed counters collected during this invocation.
    pub observed: LimitsObserved,
    /// Security liveness wall-clock deadline (`PLUGIN_SECURITY.md §4`: excluded from deterministic artifacts).
    pub deadline: Instant,
}

impl InvocationBudget {
    /// Creates a fresh budget from `limits` starting at `now`.
    #[must_use]
    pub fn new(limits: PluginLimits, now: Instant) -> Self {
        let wall_dur = Duration::from_millis(limits.max_wall_ms.max(1));
        Self {
            fuel_remaining: limits.max_fuel,
            observed: LimitsObserved::default(),
            limits,
            deadline: now + wall_dur,
        }
    }

    /// Sets initial linear memory usage in bytes and checks `max_memory_bytes`.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0845`, `PLG_MEMORY_LIMIT`) if `bytes > limits.max_memory_bytes`.
    pub fn set_memory_bytes(&mut self, bytes: usize) -> Result<(), PluginError> {
        if bytes > self.limits.max_memory_bytes {
            return Err(PluginError::limit_exceeded(
                "PLG_MEMORY_LIMIT",
                format!(
                    "plugin linear memory ({bytes} bytes) exceeded ceiling {} bytes",
                    self.limits.max_memory_bytes
                ),
            ));
        }
        if bytes > self.observed.peak_memory_bytes {
            self.observed.peak_memory_bytes = bytes;
        }
        Ok(())
    }

    /// Consumes `units` of instruction fuel.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0845`, `PLG_FUEL_EXCEEDED`) on exhaustion.
    pub fn consume_fuel(&mut self, units: u64) -> Result<(), PluginError> {
        if units > self.fuel_remaining {
            self.observed.fuel_consumed = self
                .observed
                .fuel_consumed
                .saturating_add(self.fuel_remaining);
            self.fuel_remaining = 0;
            return Err(PluginError::limit_exceeded(
                "PLG_FUEL_EXCEEDED",
                format!(
                    "plugin instruction fuel exhausted (ceiling {})",
                    self.limits.max_fuel
                ),
            ));
        }
        self.fuel_remaining -= units;
        self.observed.fuel_consumed = self.observed.fuel_consumed.saturating_add(units);
        Ok(())
    }

    /// Checks the wall-clock liveness deadline against `now`.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0845`, `PLG_TIMEOUT`) if `now >= self.deadline`.
    pub fn check_wall_deadline(&self, now: Instant) -> Result<(), PluginError> {
        if now >= self.deadline {
            return Err(PluginError::limit_exceeded(
                "PLG_TIMEOUT",
                format!(
                    "plugin invocation exceeded wall-clock liveness timeout ({} ms)",
                    self.limits.max_wall_ms
                ),
            ));
        }
        Ok(())
    }

    /// Charges one host-broker call and checks both wall-clock deadline and `max_host_calls`.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0845`, `PLG_TIMEOUT` or `PLG_HOST_CALL_LIMIT`).
    pub fn charge_host_call(&mut self, now: Instant) -> Result<(), PluginError> {
        self.check_wall_deadline(now)?;
        self.observed.host_calls = self.observed.host_calls.saturating_add(1);
        if self.observed.host_calls > self.limits.max_host_calls {
            return Err(PluginError::limit_exceeded(
                "PLG_HOST_CALL_LIMIT",
                format!(
                    "plugin exceeded host-broker call ceiling ({})",
                    self.limits.max_host_calls
                ),
            ));
        }
        Ok(())
    }

    /// Charges emitted output bytes against `max_output_bytes`.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0845`, `PLG_OUTPUT_TOO_LARGE`) if total exceeds ceiling.
    pub fn charge_output_bytes(&mut self, additional: usize) -> Result<(), PluginError> {
        let next = self.observed.output_bytes.saturating_add(additional);
        if next > self.limits.max_output_bytes {
            return Err(PluginError::limit_exceeded(
                "PLG_OUTPUT_TOO_LARGE",
                format!(
                    "plugin output ({next} bytes) exceeded ceiling {} bytes",
                    self.limits.max_output_bytes
                ),
            ));
        }
        self.observed.output_bytes = next;
        Ok(())
    }

    /// Charges one emitted diagnostic against `max_diagnostics`.
    ///
    /// Per `PLUGIN_SECURITY.md §4`: reaching `max_diagnostics` truncates and returns
    /// `E0845` (`PLG_DIAGNOSTIC_LIMIT`).
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0845`, `PLG_DIAGNOSTIC_LIMIT`) when the cap is reached.
    pub fn charge_diagnostic(&mut self) -> Result<(), PluginError> {
        if self.observed.diagnostics_emitted >= self.limits.max_diagnostics {
            self.observed.diagnostics_truncated = true;
            return Err(PluginError::limit_exceeded(
                "PLG_DIAGNOSTIC_LIMIT",
                format!(
                    "plugin diagnostic count exceeded ceiling {} (truncated)",
                    self.limits.max_diagnostics
                ),
            ));
        }
        self.observed.diagnostics_emitted += 1;
        Ok(())
    }
}
