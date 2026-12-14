#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod audio;
mod engine;
mod notes;
mod project;
mod record;
mod studio;
#[cfg(test)]
mod tests;

fn icon() -> eframe::egui::IconData {
    let mut rgba = Vec::with_capacity(64 * 64 * 4);
    for y in 0i32..64 {
        for x in 0i32..64 {
            let height = [8, 17, 25, 11, 19, 7][(x * 6 / 64) as usize];
            let bar = (x % 11 - 4).abs() <= 2 && (y - 32).abs() < height;
            rgba.extend_from_slice(if bar {
                &[102, 232, 199, 255]
            } else {
                &[16, 18, 24, 255]
            });
        }
    }
    eframe::egui::IconData {
        rgba,
        width: 64,
        height: 64,
    }
}
fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Musithera")
            .with_icon(icon())
            .with_inner_size([1360., 860.])
            .with_min_inner_size([1040., 700.]),
        ..Default::default()
    };
    eframe::run_native(
        "Musithera",
        options,
        Box::new(|cc| Ok(Box::new(studio::Studio::new(cc)))),
    )
}
