use eframe::egui::{Color32 as C, Frame as BoxFrame, *};

// Shared visual tokens for Compose, Songs and the editor.
pub(super) const NAV: C = C::from_rgb(18, 20, 24);
pub(super) const FLOOR: C = C::from_rgb(13, 13, 17);
pub(super) const SURFACE: C = C::from_rgb(25, 26, 32);
pub(super) const BORDER: C = C::from_rgb(48, 49, 56);
pub(super) const ACCENT: C = C::from_rgb(137, 89, 223);
pub(super) const WELL: C = C::from_rgb(16, 17, 21);
pub(super) const LINE: C = BORDER;
pub(super) const MINT: C = C::from_rgb(88, 201, 154);
pub(super) const SELECTED: C = C::from_rgb(48, 35, 66);
pub(super) const ELEVATED: C = C::from_rgb(35, 36, 42);
pub(super) const LAVENDER: C = C::from_rgb(185, 151, 246);
pub(super) const TEXT: C = C::from_rgb(242, 242, 245);
pub(super) const DIM: C = C::from_rgb(161, 161, 172);
pub(super) const CORAL: C = C::from_rgb(255, 126, 126);
pub(super) fn tint(t: usize) -> C {
    [
        MINT,
        C::from_rgb(168, 158, 255),
        C::from_rgb(247, 161, 119),
        C::from_rgb(105, 186, 255),
        C::from_rgb(240, 138, 193),
        C::from_rgb(211, 218, 116),
    ][t % 6]
}
pub(super) fn style(ctx: &Context) {
    let mut v = Visuals::dark();
    v.panel_fill = FLOOR;
    v.window_fill = FLOOR;
    v.extreme_bg_color = NAV;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = SELECTED;
    v.selection.stroke = Stroke::new(1_f32, ACCENT);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1_f32, DIM);
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(7);
        w.bg_stroke = Stroke::NONE;
    }
    v.widgets.inactive.weak_bg_fill = SURFACE;
    v.widgets.inactive.bg_fill = ELEVATED;
    v.widgets.hovered.bg_fill = ELEVATED;
    v.widgets.active.bg_fill = ACCENT;
    v.widgets.open.bg_fill = SELECTED;
    v.widgets.hovered.weak_bg_fill = ELEVATED;
    v.widgets.active.weak_bg_fill = SELECTED;
    v.widgets.open.weak_bg_fill = SURFACE;
    v.slider_trailing_fill = true;
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(8., 8.);
        s.spacing.button_padding = vec2(10., 6.);
        s.spacing.interact_size = vec2(36., 26.);
        s.spacing.slider_width = 114.;
        s.text_styles.insert(TextStyle::Body, FontId::proportional(14.));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(13.));
    });
}
pub(super) fn card() -> BoxFrame {
    BoxFrame::new().fill(FLOOR).inner_margin(12)
}
pub(super) fn label(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).size(12.).color(DIM).strong());
}
pub(super) fn primary(ui: &mut Ui, text: &str, size: Vec2) -> bool {
    ui.add_sized(
        size,
        Button::new(RichText::new(text).strong().size(14.).color(C::WHITE))
            .fill(ACCENT)
            .stroke(Stroke::NONE)
            .corner_radius(8),
    )
    .clicked()
}
pub(super) fn time(sec: f64) -> String {
    let ms = (sec * 1000.).round() as usize;
    format!("{:02}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000)
}
