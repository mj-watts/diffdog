use eframe::egui;

pub(super) fn collect_text<'a>(
    shape: &'a egui::Shape,
    texts: &mut Vec<&'a egui::epaint::TextShape>,
) {
    match shape {
        egui::Shape::Text(text) => texts.push(text),
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect_text(shape, texts)),
        _ => {}
    }
}
