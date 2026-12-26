#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod theme;
mod worker;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([900.0, 700.0])
            .with_min_inner_size([820.0, 660.0])
            .with_title("lsxctl - KEF LSX")
            .with_app_id("lsxctl"),
        ..Default::default()
    };
    eframe::run_native(
        "lsxctl",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
