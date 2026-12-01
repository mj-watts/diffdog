mod git;
mod process;
mod structural;
mod ui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([860.0, 500.0]),
        ..Default::default()
    };
    let directory = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    eframe::run_native(
        "Diffdog",
        options,
        Box::new(|cc| Ok(Box::new(ui::App::new(cc, directory)))),
    )
}
