#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CUE")
            .with_app_id("cue")
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([960.0, 620.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    let files: Vec<_> = std::env::args_os().skip(1).map(std::path::PathBuf::from).collect();
    eframe::run_native(
        "CUE",
        options,
        Box::new(|cc| {
            let mut app = cue::app::App::new(&cc.egui_ctx);
            for f in files {
                app.open_path(&f);
            }
            Ok(Box::new(app))
        }),
    )
}
