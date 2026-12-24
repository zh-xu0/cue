#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use std::io::Write;

/// Tells the user what went wrong when there is no window to do it in.
fn sorry(text: &str) {
    eprintln!("{text}");
    rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("CUE").set_description(text).show();
}

fn main() -> std::process::ExitCode {
    let log = cue::tools::data_dir().join("crash.txt");
    let _ = std::fs::create_dir_all(cue::tools::data_dir());
    let (usual, file) = (std::panic::take_hook(), log.clone());
    std::panic::set_hook(Box::new(move |p| {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&file) {
            let _ = writeln!(f, "CUE {}: {p}\n{}\n", cue::update::label(), std::backtrace::Backtrace::force_capture());
        }
        usual(p);
    }));
    std::thread::spawn(|| {
        cue::tools::clean_up();
        cue::update::clean_up();
    });
    match std::panic::catch_unwind(run) {
        Ok(Ok(())) => {
            if let Some(problem) = cue::update::finish() {
                sorry(&problem);
            }
            return std::process::ExitCode::SUCCESS;
        }
        Ok(Err(e)) => sorry(&format!("CUE could not open its window: {e}\n\nUpdating the graphics driver usually helps.")),
        Err(_) => sorry(&format!("CUE stopped because of a mistake in the program. CUE saves every few seconds, so little or nothing is lost. Open the video again to go on.\n\nDetails: {}", log.display())),
    }
    std::process::ExitCode::FAILURE
}

fn run() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon/icon.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CUE")
            .with_app_id("CUE")
            .with_icon(icon)
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([960.0, 480.0])
            .with_drag_and_drop(true),
        // The window opens where and how it was last closed.
        persist_window: true,
        persistence_path: Some(cue::tools::data_dir().join("window.ron")),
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
