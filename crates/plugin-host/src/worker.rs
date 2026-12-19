use std::panic::{AssertUnwindSafe, catch_unwind};
use std::thread;
use std::time::Duration;

use crossbeam_channel::{RecvTimeoutError, Sender, bounded, unbounded};
use plugin_api::{PluginEvent, PluginManifest, PluginResponse};

use crate::runtime::{PluginRuntime, PluginRuntimeError};

pub(crate) enum WorkerError {
    Timeout,
    Runtime(String),
    Disconnected,
}

enum WorkerCommand {
    Load {
        manifest: PluginManifest,
        reply: Sender<Result<PluginResponse, PluginRuntimeError>>,
    },
    Event {
        event: PluginEvent,
        reply: Sender<Result<PluginResponse, PluginRuntimeError>>,
    },
}

/// Isolated OS worker thread executing calls for a single plugin.
/// Dropping the handle closes its channel without blocking on a hung plugin.
pub(crate) struct PluginWorker {
    tx: Sender<WorkerCommand>,
}

impl PluginWorker {
    pub(crate) fn spawn(plugin_id: &str, mut runtime: Box<dyn PluginRuntime>) -> Result<Self, std::io::Error> {
        let (tx, rx) = unbounded::<WorkerCommand>();
        let thread_name = format!("grimr-plugin-{plugin_id}");

        thread::Builder::new().name(thread_name).spawn(move || {
            while let Ok(cmd) = rx.recv() {
                match cmd {
                    WorkerCommand::Load { manifest, reply } => {
                        let res = run_guarded(|| runtime.on_load(&manifest));
                        let _ = reply.send(res);
                    }
                    WorkerCommand::Event { event, reply } => {
                        let res = run_guarded(|| runtime.handle_event(event));
                        let _ = reply.send(res);
                    }
                }
            }
            let _ = catch_unwind(AssertUnwindSafe(|| runtime.on_unload()));
        })?;

        Ok(Self { tx })
    }

    pub(crate) fn load(
        &self,
        manifest: PluginManifest,
        timeout: Duration,
    ) -> Result<PluginResponse, WorkerError> {
        let (reply_tx, reply_rx) = bounded(1);
        self.tx
            .send(WorkerCommand::Load {
                manifest,
                reply: reply_tx,
            })
            .map_err(|_| WorkerError::Disconnected)?;
        await_reply(reply_rx, timeout)
    }

    pub(crate) fn dispatch(
        &self,
        event: PluginEvent,
        timeout: Duration,
    ) -> Result<PluginResponse, WorkerError> {
        let (reply_tx, reply_rx) = bounded(1);
        self.tx
            .send(WorkerCommand::Event {
                event,
                reply: reply_tx,
            })
            .map_err(|_| WorkerError::Disconnected)?;
        await_reply(reply_rx, timeout)
    }
}

fn await_reply(
    reply_rx: crossbeam_channel::Receiver<Result<PluginResponse, PluginRuntimeError>>,
    timeout: Duration,
) -> Result<PluginResponse, WorkerError> {
    match reply_rx.recv_timeout(timeout) {
        Ok(Ok(resp)) => Ok(resp),
        Ok(Err(err)) => Err(WorkerError::Runtime(err.to_string())),
        Err(RecvTimeoutError::Timeout) => Err(WorkerError::Timeout),
        Err(RecvTimeoutError::Disconnected) => Err(WorkerError::Disconnected),
    }
}

fn run_guarded<F>(f: F) -> Result<PluginResponse, PluginRuntimeError>
where
    F: FnOnce() -> Result<PluginResponse, PluginRuntimeError>,
{
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(res) => res,
        Err(payload) => {
            let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "unknown panic".to_string()
            };
            Err(PluginRuntimeError::Execution(format!("plugin panicked: {msg}")))
        }
    }
}
