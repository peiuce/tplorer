#![windows_subsystem = "windows"]

mod app;
mod config;
mod fs;
mod power;
mod shell;
mod ui;

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let dir = config::AppConfig::resolve_data_dir();
        let _ = std::fs::create_dir_all(&dir);
        let msg = format!("tplorer panic: {}\n", info);
        let _ = std::fs::write(dir.join("crash.log"), msg);
    }));
    if let Err(e) = ui::window::run_app() {
        eprintln!("tplorer fatal error: {:?}", e);
    }
}
