#![windows_subsystem = "windows"]
mod adapter;
mod config;
mod direct_probe;
mod guard;
mod http;
mod portal;
mod theme;
mod tray;
mod ui;
mod worker;

fn main() {
    unsafe {
        // Match ttkbootstrap/tcl PerMonitorV2 awareness before creating any window.
        windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    ui::run();
}
