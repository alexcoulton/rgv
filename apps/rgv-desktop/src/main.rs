// A windowed application on Windows: optimised builds open no console window behind the viewer.
// Debug builds keep the console for logs.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> anyhow::Result<std::process::ExitCode> {
    // Started by ssh to ask the user a question (a password, a one-time code): answer and exit
    // before any window or GPU work begins.
    if let Some(code) = rgv_desktop::askpass_if_requested() {
        return Ok(code);
    }
    rgv_desktop::run().map(|()| std::process::ExitCode::SUCCESS)
}
