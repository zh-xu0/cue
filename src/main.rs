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
    cue::update::repair();
    std::thread::spawn(|| {
        cue::tools::clean_up();
        cue::update::clean_up();
    });
    match std::panic::catch_unwind(run) {
        Ok(Ok(())) => {
            cue::update::finish(sorry);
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
            .with_inner_size(cue::ui::USUAL)
            .with_min_inner_size(cue::ui::LEAST)
            .with_drag_and_drop(true),
        // The window opens where and how it was last closed.
        persist_window: true,
        persistence_path: Some(cue::tools::data_dir().join("window.ron")),
        ..Default::default()
    };
    let first = !cue::tools::data_dir().join("window.ron").exists();
    let files: Vec<_> = std::env::args_os().skip(1).map(std::path::PathBuf::from).collect();
    let new = move |cc: &eframe::CreationContext<'_>| {
        let mut app = cue::app::App::new(&cc.egui_ctx);
        app.new_window = Some(first);
        if cfg!(windows) {
            // The windows for choosing a file belong to this one, so they
            // cannot get lost behind it.
            app.files = app.files.set_parent(cc);
        }
        for f in files {
            app.open_path(&f);
        }
        app
    };
    #[cfg(target_os = "linux")]
    if !cue::app::can_drop() {
        return cue::wayland::run("CUE", options, new);
    }
    eframe::run_native("CUE", options, Box::new(|cc| Ok(Box::new(new(cc)))))
}
