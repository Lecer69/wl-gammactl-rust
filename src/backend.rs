//! Compositor-specific gamma backends.

use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{bail, Result};

use crate::gamma::Params;
use crate::kde::KdeState;
use crate::wayland::WaylandState;

pub enum Backend {
    Wlr {
        state: WaylandState,
        queue: wayland_client::EventQueue<WaylandState>,
        _connection: wayland_client::Connection,
    },
    Kde(KdeState),
}

impl Backend {
    pub fn connect() -> Result<Self> {
        let wlr_error = match WaylandState::connect() {
            Ok((state, connection, queue)) => {
                return Ok(Self::Wlr {
                    state,
                    queue,
                    _connection: connection,
                });
            }
            Err(error) => error,
        };
        match KdeState::connect() {
            Ok(state) => Ok(Self::Kde(state)),
            Err(kde_error) => bail!(
                "no supported Wayland compositor found\n\
                 wlroots gamma control: {wlr_error:#}\n\
                 KDE Plasma: {kde_error:#}"
            ),
        }
    }

    pub fn apply(&mut self, params: &Params) -> Result<()> {
        match self {
            Self::Wlr { state, queue, .. } => state.apply(params, queue),
            Self::Kde(state) => state.apply(params),
        }
    }

    pub fn restore(&mut self) -> Result<()> {
        match self {
            Self::Wlr { state, queue, .. } => state.apply(&Params::default(), queue),
            Self::Kde(state) => state.restore(),
        }
    }

    /// wlroots drops the gamma ramp when the client disconnects, so the
    /// connection has to stay alive.  KScreen keeps ICC settings itself.
    pub fn needs_keepalive(&self) -> bool {
        matches!(self, Self::Wlr { .. })
    }

    pub fn keepalive(&mut self) -> Result<()> {
        if let Self::Wlr { state, queue, .. } = self {
            loop {
                queue.roundtrip(state)?;
                thread::sleep(Duration::from_secs(1));
            }
        }
        Ok(())
    }
}

/// Applies GUI changes on a worker thread so spawning `kscreen-doctor` never
/// stalls rendering.  Changes are coalesced into the latest value.
pub struct ApplyWorker {
    sender: mpsc::Sender<Option<Params>>,
    join: Option<JoinHandle<()>>,
}

impl ApplyWorker {
    pub fn spawn(backend: Arc<Mutex<Backend>>) -> Self {
        let (sender, receiver) = mpsc::channel::<Option<Params>>();
        let join = thread::spawn(move || {
            let mut pending = match receiver.recv() {
                Ok(Some(params)) => params,
                _ => return,
            };
            loop {
                while let Ok(message) = receiver.recv_timeout(Duration::from_millis(20)) {
                    match message {
                        Some(params) => pending = params,
                        None => return,
                    }
                }
                if let Ok(mut backend) = backend.lock()
                    && let Err(error) = backend.apply(&pending)
                {
                    eprintln!("wl-gammactl-rust: {error:#}");
                }
                match receiver.recv() {
                    Ok(Some(params)) => pending = params,
                    _ => return,
                }
            }
        });
        Self {
            sender,
            join: Some(join),
        }
    }

    pub fn sender(&self) -> mpsc::Sender<Option<Params>> {
        self.sender.clone()
    }

    pub fn shutdown(mut self) {
        let _ = self.sender.send(None);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}
