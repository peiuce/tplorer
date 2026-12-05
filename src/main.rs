#![windows_subsystem = "windows"]

mod app;
mod config;
mod fs;
mod power;
mod shell;
mod ui;

fn main() {
    if let Err(e) = ui::window::run_app() {
        eprintln!("tplorer fatal error: {:?}", e);
    }
}
