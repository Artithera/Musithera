use super::{theme::*, icons::{self, Glyph}};
use crate::project::Asset;
use eframe::egui::{Frame as Card, *};

/// Small, derived metadata for cards and the inactive-project catalog.
/// Actual audio is never decoded just to display a saved activity row.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Summary {
    pub id: String,
    pub name: String,
    pub duration: Option<f64>,
    pub bpm: Option<u32>,
    pub key: String,
    #[serde(default)]
    pub favorite: bool,
    pub peaks: Vec<f32>,
}

impl Summary {
    pub(super) fn from_asset(asset: &Asset) -> Self {
        Self {
            id: asset.id.clone(), name: asset.name.clone(), duration: Some(asset.duration()),
            bpm: asset.recipe.as_ref().and_then(|r| r.target_bpm()),
            key: asset.recipe.as_ref().map_or_else(String::new, |r| r.key.clone()),
            favorite: asset.favorite,
            peaks: asset.sound.overview.clone(),
        }
    }

    fn metadata(&self) -> String {
        let mut parts = Vec::new();
        if let Some(duration) = self.duration { parts.push(time(duration)[..5].to_owned()); }
        if let Some(bpm) = self.bpm { parts.push(format!("{bpm} BPM target")); }
        if !self.key.trim().is_empty() { parts.push(format!("{} target", self.key)); }
        if parts.is_empty() { "Saved song".into() } else { parts.join(" · ") }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Play, Seek(f32), Details, Favorite, Reuse, Reference, Remix, Refine, Repaint, Extend,
    AddInstrument, ExtractInstrument, Export,
    OpenEditor, Recall, InsertNew, InsertSelected, Forget,
}

pub(super) type MenuItem = (Action, &'static str, bool);

pub(super) fn song_menu(favorite: bool, editable: bool) -> [MenuItem; 11] {
    [
        (Action::Details, "Song details", true),
        (Action::Favorite, if favorite { "Remove favorite" } else { "Add to favorites" }, editable),
        (Action::Refine, "Refine song", editable),
        (Action::Remix, "Remix song", editable),
        (Action::Repaint, "Repaint a passage", editable),
        (Action::Extend, "Extend song", editable),
        (Action::AddInstrument, "Generate instrument stem", editable),
        (Action::ExtractInstrument, "Extract instrument stem", editable),
        (Action::Reuse, "Reuse prompt and seed", editable),
        (Action::Reference, "Use as style reference", editable),
        (Action::Export, "Download WAV…", editable),
    ]
}

fn play_button(ui: &mut Ui, playing: bool) -> bool {
    let (r, response) = ui.allocate_exact_size(Vec2::splat(36.), Sense::click());
    let p = ui.painter_at(r);
    p.circle_filled(r.center(), 18., if playing { ACCENT } else if response.hovered() { ELEVATED } else { BORDER });
    icons::draw(&p, r.shrink(9.), if playing { Glyph::Pause } else { Glyph::Play }, TEXT);
    response.on_hover_text(if playing { "Pause" } else { "Play" }).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn cover(ui: &mut Ui, texture: Option<TextureId>, size: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if let Some(texture) = texture {
        Image::new((texture, r.size())).uv(Rect::from_min_max(pos2(0.195, 0.), pos2(0.805, 1.)))
            .corner_radius(7).paint_at(ui, r);
    } else {
        ui.painter().rect_filled(r, 7, ELEVATED);
        icons::draw(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(size * 0.42)), Glyph::Music, DIM);
    }
}

fn title(ui: &mut Ui, song: &Summary, width: f32, clickable: bool) -> bool {
    ui.allocate_ui_with_layout(vec2(width.max(1.), 43.), Layout::top_down(Align::Min), |ui| {
        ui.set_width(width.max(1.));
        let mut title = Label::new(RichText::new(&song.name).size(15.).strong().color(TEXT)).truncate();
        if clickable { title = title.sense(Sense::click()); }
        let response = ui.add(title).on_hover_text(&song.name);
        ui.add(Label::new(RichText::new(song.metadata()).size(12.).color(DIM)).truncate());
        clickable && response.on_hover_cursor(CursorIcon::PointingHand).clicked()
    }).inner
}

fn waveform(ui: &mut Ui, peaks: &[f32], width: f32, position: f32) -> Option<f32> {
    let (r, response) = ui.allocate_exact_size(vec2(width.max(1.), 34.), if peaks.is_empty() { Sense::hover() } else { Sense::click() });
    if peaks.is_empty() {
        ui.painter_at(r).text(r.center(), Align2::CENTER_CENTER, "Waveform unavailable", FontId::proportional(11.), DIM);
        return None;
    }
    let p = ui.painter_at(r);
    let bars = ((r.width()/3.).floor() as usize).clamp(1, 192);
    let count = peaks.len().min(bars);
    for j in 0..count {
        let start = j * peaks.len() / count;
        let end = (j + 1) * peaks.len() / count;
        let peak = peaks[start..end].iter().copied().fold(0_f32, f32::max).clamp(0.,1.);
        let fraction = (j as f32 + 0.5) / count as f32;
        let x = r.left() + fraction * r.width();
        let half = (peak * 15.).max(0.6);
        p.line_segment([pos2(x, r.center().y-half), pos2(x, r.center().y+half)],
            Stroke::new(1.15_f32, if fraction <= position { LAVENDER } else { DIM.gamma_multiply(0.7) }));
    }
    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        ui.input(|input| input.pointer.interact_pos()).map(|pt| ((pt.x-r.left())/r.width()).clamp(0.,0.999))
    } else { None }
}

fn menu(ui: &mut Ui, items: &[MenuItem]) -> Option<Action> {
    let mut action = None;
    ui.menu_button("⋯", |ui| {
        for &(item, label, enabled) in items {
            if ui.add_enabled(enabled, Button::new(label)).clicked() {
                action = Some(item);
                ui.close_menu();
            }
        }
    }).response.on_hover_text("Song actions");
    action
}

fn clock(ui: &mut Ui, song: &Summary, position: f32, selected: bool) {
    let text = song.duration.map_or_else(|| "—".into(), |duration| {
        if selected && position > 0. {
            format!("{} / {}", &time(duration * position as f64)[..5], &time(duration)[..5])
        } else { time(duration)[..5].to_owned() }
    });
    ui.add_sized([86., 24.],
        Label::new(RichText::new(text).size(11.).color(DIM)).truncate());
}

/// Shared card for Chat, Songs, Home, Editor library and playback panels.
/// Layout adapts without changing the controls or fabricating waveform data.
pub(super) fn card(ui: &mut Ui, song: &Summary, texture: Option<TextureId>, playing: bool,
    selected: bool, position: f32, items: &[MenuItem], title_click: bool) -> Option<Action>
{
    let mut action = None;
    Card::new().fill(NAV).stroke(Stroke::new(1_f32, if playing { ACCENT.gamma_multiply(0.65) } else { BORDER }))
        .corner_radius(8).inner_margin(9).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let width = ui.available_width();
            let wide = width >= 520.;
            let clock_width = 86.;
            if wide {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 9.;
                    cover(ui, texture, 64.);
                    if title(ui, song, (width*0.26).clamp(120., 250.), title_click) { action = Some(Action::Details); }
                    if play_button(ui, playing) { action = Some(Action::Play); }
                    let wave_width = (ui.available_width()-clock_width-64.).max(1.);
                    if let Some(fraction) = waveform(ui, &song.peaks, wave_width, position) { action = Some(Action::Seek(fraction)); }
                    clock(ui, song, position, selected);
                    if let Some(item) = menu(ui, items) { action = Some(item); }
                });
            } else {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    cover(ui, texture, 46.);
                    if title(ui, song, (ui.available_width()-96.).max(1.), title_click) { action = Some(Action::Details); }
                    if play_button(ui, playing) { action = Some(Action::Play); }
                    if let Some(item) = menu(ui, items) { action = Some(item); }
                });
                ui.horizontal(|ui| {
                    let wave_width = (ui.available_width()-clock_width-12.).max(1.);
                    if let Some(fraction) = waveform(ui, &song.peaks, wave_width, position) { action = Some(Action::Seek(fraction)); }
                    clock(ui, song, position, selected);
                });
            }
        });
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn song_cards_fit_wide_and_compact_panels() {
        let ctx = Context::default();
        let song = Summary { name: "A long song title ".repeat(20), duration: Some(185.), bpm: Some(120),
            key: "F Major".into(), peaks: vec![0.5;192], ..Default::default() };
        for width in [240., 480., 880.] {
            let _ = ctx.run(RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO,vec2(width,400.))), ..Default::default() }, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let right = ui.max_rect().right();
                    card(ui, &song, None, false, true, 0.5, &[(Action::Details,"Details",true)], true);
                    assert!(ui.min_rect().right() <= right + 1., "Card overflow at {width}");
                });
            });
        }
    }
}
