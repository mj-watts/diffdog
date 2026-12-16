mod git;
mod image_preview;
mod navigation;
mod process;
mod structural;
mod summary;
mod syntax;
mod ui;
#[cfg(target_os = "macos")]
mod window_display;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: main_viewport(),
        ..Default::default()
    };
    let directory = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    eframe::run_native(
        "Diffdog",
        options,
        Box::new(|cc| Ok(Box::new(ui::App::new(cc, directory)))),
    )
}

fn main_viewport() -> eframe::egui::ViewportBuilder {
    // eframe sets the running Dock icon. Its inset tile matches other Dock
    // icons; Finder continues to use the separate, full-bleed bundle icon.
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../macos/Diffdog.png"))
        .expect("The embedded Diffdog icon must be a valid PNG");
    eframe::egui::ViewportBuilder::default()
        .with_inner_size([1360.0, 860.0])
        .with_min_inner_size([860.0, 500.0])
        .with_icon(icon)
}

#[cfg(test)]
mod tests {
    #[test]
    fn runtime_supplies_the_diffdog_icon_instead_of_the_eframe_default() {
        let icon = super::main_viewport().icon.expect("runtime app icon");
        assert_eq!((icon.width, icon.height), (1024, 1024));
        assert_eq!(icon.rgba.len(), 1024 * 1024 * 4);
        let alpha = |x: usize, y: usize| icon.rgba[(y * 1024 + x) * 4 + 3];
        assert_eq!(alpha(95, 512), 0);
        assert_eq!(alpha(110, 110), 0);
        assert_eq!(alpha(512, 110), 255);
        assert_eq!(alpha(512, 512), 255);
    }
}
