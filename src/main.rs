mod backend;
mod cli;
mod gamma;
mod gui;
mod icc;
mod kde;
mod wayland;

use anyhow::Result;
use clap::Parser;
use std::sync::{Arc, Mutex};

fn main() -> Result<()> {
    let args = cli::Args::parse();

    let mut backend = backend::Backend::connect()?;

    if args.reset {
        backend.restore()?;
        return Ok(());
    }

    if args.has_values() && !args.gui {
        // cli mode
        backend.apply(&args.params())?;

        // wlroots compositors drop the ramp when the client disconnects.
        if backend.needs_keepalive() {
            backend.keepalive()?;
        }
        return Ok(());
    }

    let initial = args.params();
    if args.has_values() {
        backend.apply(&initial)?;
    }

    let backend = Arc::new(Mutex::new(backend));
    let worker = backend::ApplyWorker::spawn(Arc::clone(&backend));

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("wl-gammactl-rust")
            .with_inner_size([420.0, 270.0])
            .with_resizable(false),
        ..Default::default()
    };

    let sender = worker.sender();
    let result = eframe::run_native(
        "wl-gammactl-rust",
        options,
        Box::new(move |cc| {
            Ok(Box::new(gui::App::new(cc, initial, move |params| {
                let _ = sender.send(Some(*params));
            })))
        }),
    )
    .map_err(|e| anyhow::anyhow!("eframe: {e}"));

    worker.shutdown();
    if let Ok(mut backend) = backend.lock() {
        backend.restore()?;
    }
    result
}
