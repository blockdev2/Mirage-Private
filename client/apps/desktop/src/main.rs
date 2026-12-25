//! Mirage native desktop client.
//!
//! A Windows window built with egui. It talks to the local `ts6-bridge`
//! WebSocket service, which owns the TeamSpeak 6 session.

// Hide the console window in release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod bridge;
mod clock;
mod instance;
mod protocol;
mod store;
mod strings;
mod theme;
mod tray;
mod updater;

use eframe::egui;

fn main() -> eframe::Result {
    // First of all: when the installer or the updater starts this program it
    // runs its hook here and may end the process. It also installs a downloaded
    // update on start-up, which closes every running window: not while one is
    // open, or clicking the shortcut would cut a call in the tray short.
    velopack::VelopackApp::build()
        .set_auto_apply_on_startup(!instance::another_running())
        .run();
    let new_instance = std::env::args().any(|arg| arg == instance::NEW_INSTANCE_FLAG);
    let instance = match instance::acquire(new_instance) {
        instance::Outcome::Run(instance) => instance,
        instance::Outcome::AlreadyRunning => {
            instance::focus_existing();
            return Ok(());
        }
        instance::Outcome::TooMany => {
            rfd::MessageDialog::new()
                .set_title("Mirage")
                .set_description("Já há janelas demais do Mirage abertas. Feche uma delas.")
                .show();
            return Ok(());
        }
    };
    log_crashes();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(instance::window_title(instance.slot))
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([1000.0, 640.0])
            .with_drag_and_drop(true)
            .with_icon(
                // Window and taskbar; the file icon comes from build.rs.
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
                    .unwrap_or_default(),
            ),
        ..Default::default()
    };
    eframe::run_native(
        "Mirage",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
    // Held until here: the lock belongs to the window's whole life.
    .inspect(|_| drop(instance))
}

/// Writes where a crash happened to the log: the window has no console, so it
/// would otherwise just vanish. The message is left out, as it can quote what
/// the program was handling.
fn log_crashes() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let at = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()));
        let thread = std::thread::current();
        tracing::error!(thread = thread.name(), ?at, "Mirage crashed");
        previous(info);
    }));
}
