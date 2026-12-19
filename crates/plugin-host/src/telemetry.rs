use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Execution latency and error metrics collected per plugin.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginTelemetry {
    pub startup_ms: f64,
    pub calls: u64,
    pub avg_call_ms: f64,
    pub timeouts: u64,
    pub last_error: Option<String>,
    #[serde(skip)]
    total_call_ms: f64,
}

impl PluginTelemetry {
    pub(crate) fn record_startup(&mut self, elapsed: Duration) {
        self.startup_ms = elapsed.as_secs_f64() * 1_000.0;
    }

    pub(crate) fn record_call(&mut self, elapsed: Duration) {
        let ms = elapsed.as_secs_f64() * 1_000.0;
        self.calls += 1;
        self.total_call_ms += ms;
        self.avg_call_ms = self.total_call_ms / (self.calls as f64);
    }

    pub(crate) fn record_timeout(&mut self, message: String) {
        self.timeouts += 1;
        self.last_error = Some(message);
    }

    pub(crate) fn record_error(&mut self, message: String) {
        self.last_error = Some(message);
    }
}
