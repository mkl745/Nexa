//! Metrics and diagnostics snapshots.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::config::RuntimeProfile;
use crate::module::ModuleEntry;
use crate::resource::{ResourceSnapshot, lock};
use crate::runtime::RuntimeState;

/// Counters and gauges owned by the runtime and its modules.
///
/// Names are `snake_case` tokens; values are `u64` counters (monotonic) and
/// `i64` gauges (set/get). This is deliberately minimal: no histograms, no
/// labels, no exporter. `nexa-http` adds its own richer metrics for latency.
#[derive(Debug, Default)]
pub struct Metrics {
    counters: Mutex<BTreeMap<String, Arc<AtomicU64>>>,
    gauges: Mutex<BTreeMap<String, Arc<AtomicI64>>>,
}

impl Metrics {
    /// Empty metric set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Increments a counter by `delta`, creating it at zero if needed.
    pub fn incr(&self, name: &str, delta: u64) {
        let counter = {
            let mut counters = lock(&self.counters);
            Arc::clone(
                counters
                    .entry(name.to_string())
                    .or_insert_with(|| Arc::new(AtomicU64::new(0))),
            )
        };
        counter.fetch_add(delta, Ordering::Relaxed);
    }

    /// Reads a counter (0 if unknown).
    pub fn counter(&self, name: &str) -> u64 {
        let counters = lock(&self.counters);
        counters
            .get(name)
            .map(|c| c.load(Ordering::Relaxed))
            .unwrap_or(0)
    }

    /// Sets a gauge.
    pub fn set_gauge(&self, name: &str, value: i64) {
        let gauge = {
            let mut gauges = lock(&self.gauges);
            Arc::clone(
                gauges
                    .entry(name.to_string())
                    .or_insert_with(|| Arc::new(AtomicI64::new(0))),
            )
        };
        gauge.store(value, Ordering::Relaxed);
    }

    /// Reads a gauge (0 if unknown).
    pub fn gauge(&self, name: &str) -> i64 {
        let gauges = lock(&self.gauges);
        gauges
            .get(name)
            .map(|g| g.load(Ordering::Relaxed))
            .unwrap_or(0)
    }

    /// All counters, sorted by name.
    pub fn counters_snapshot(&self) -> Vec<(String, u64)> {
        lock(&self.counters)
            .iter()
            .map(|(k, v)| (k.clone(), v.load(Ordering::Relaxed)))
            .collect()
    }

    /// All gauges, sorted by name.
    pub fn gauges_snapshot(&self) -> Vec<(String, i64)> {
        lock(&self.gauges)
            .iter()
            .map(|(k, v)| (k.clone(), v.load(Ordering::Relaxed)))
            .collect()
    }
}

/// Immutable diagnostics snapshot of a runtime instance.
#[derive(Debug, Clone)]
pub struct Diagnostics {
    /// Runtime instance name.
    pub name: String,
    /// Configured profile.
    pub profile: RuntimeProfile,
    /// Current lifecycle state.
    pub state: RuntimeState,
    /// Time since the runtime was created.
    pub uptime: Duration,
    /// Time since the runtime became ready (`None` if it never did).
    pub ready_for: Option<Duration>,
    /// Resource ledger copy.
    pub resources: ResourceSnapshot,
    /// Module table (empty when diagnostics are disabled).
    pub modules: Vec<ModuleEntry>,
    /// Counters (empty when diagnostics are disabled).
    pub counters: Vec<(String, u64)>,
    /// Gauges (empty when diagnostics are disabled).
    pub gauges: Vec<(String, i64)>,
    /// True when the runtime is stopped and the ledger is clean.
    pub clean_shutdown: bool,
}

impl Diagnostics {
    /// Renders a stable, greppable text block for logs or `/diagnostics`.
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "runtime {} profile={} state={} uptime_ms={} ready_ms={}\n",
            self.name,
            self.profile.as_str(),
            self.state.as_str(),
            self.uptime.as_millis(),
            self.ready_for.map(|d| d.as_millis()).unwrap_or(0),
        ));
        out.push_str(&format!(
            "resources live={} peak={} bytes={} peak_bytes={} acquired={} rejected={}\n",
            self.resources.live,
            self.resources.peak_live,
            self.resources.bytes,
            self.resources.peak_bytes,
            self.resources.total_acquired,
            self.resources.total_rejected,
        ));
        for (class, usage) in &self.resources.classes {
            if usage.total_acquired == 0 {
                continue;
            }
            out.push_str(&format!(
                "  resource {} live={} peak={} bytes={} acquired={} rejected={}\n",
                class.as_str(),
                usage.live,
                usage.peak_live,
                usage.bytes,
                usage.total_acquired,
                usage.total_rejected,
            ));
        }
        for module in &self.modules {
            out.push_str(&format!(
                "module {} state={} deps=[{}]{}",
                module.name,
                module.state.as_str(),
                module.dependencies.join(","),
                match &module.last_error {
                    Some(err) => format!(" error={err}"),
                    None => String::new(),
                }
            ));
            out.push('\n');
        }
        for (name, value) in &self.counters {
            out.push_str(&format!("counter {name}={value}\n"));
        }
        for (name, value) in &self.gauges {
            out.push_str(&format!("gauge {name}={value}\n"));
        }
        out.push_str(&format!("clean_shutdown={}\n", self.clean_shutdown));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_accumulate_and_gauges_overwrite() {
        let metrics = Metrics::new();
        metrics.incr("requests", 3);
        metrics.incr("requests", 2);
        assert_eq!(metrics.counter("requests"), 5);
        assert_eq!(metrics.counter("absent"), 0);
        metrics.set_gauge("tasks", 7);
        metrics.set_gauge("tasks", 4);
        assert_eq!(metrics.gauge("tasks"), 4);
    }

    #[test]
    fn snapshots_are_sorted_by_name() {
        let metrics = Metrics::new();
        metrics.incr("z", 1);
        metrics.incr("a", 1);
        let counters = metrics.counters_snapshot();
        assert_eq!(counters[0].0, "a");
        assert_eq!(counters[1].0, "z");
    }
}
