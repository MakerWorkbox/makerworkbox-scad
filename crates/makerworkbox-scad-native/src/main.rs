#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(not(target_arch = "wasm32"))]
mod app;
#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    app::run()
}
#[cfg(target_arch = "wasm32")]
fn main() {}
