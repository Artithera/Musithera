use super::{*, theme::*, icons::{self, Glyph}};
use eframe::egui::{Frame as Card, *};

pub(super) fn age(stamp: u64) -> String {
    if stamp == 0 { return "Earlier".into(); }
    let seconds = unix_seconds().saturating_sub(stamp);
    match seconds {
        0..=59 => "Just now".into(),
        60..=3599 => format!("{} min ago", seconds / 60),
        3600..=86399 => format!("{} h ago", seconds / 3600),
        _ => format!("{} d ago", seconds / 86400),
    }
}

fn action_card(ui: &mut Ui, glyph: Glyph, title: &str, description: &str, width: f32) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(width, 152.), Sense::click());
    let p = ui.painter_at(r);
    p.rect_filled(r, 8, if response.hovered() { ELEVATED } else { SURFACE });
    p.rect_stroke(r, 8, Stroke::new(1_f32, BORDER), StrokeKind::Inside);
    icons::draw(&p, Rect::from_min_size(r.min + vec2(17.,18.), Vec2::splat(34.)), glyph, LAVENDER);
    p.text(r.min + vec2(18.,68.), Align2::LEFT_TOP, title, FontId::proportional(20.), TEXT);
    let galley = ui.fonts(|f| f.layout(description.to_owned(), FontId::proportional(14.), DIM, (r.width()-42.).max(1.)));
    p.galley(r.min + vec2(18.,98.), galley, DIM);
    icons::draw(&p, Rect::from_center_size(r.right_center()-vec2(17.,0.),Vec2::splat(15.)), Glyph::Chevron, DIM);
    ui.is_enabled() && response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

impl Studio {
    pub(super) fn home_page(&mut self, ui: &mut Ui) {
        ScrollArea::vertical().id_salt("home-dashboard").auto_shrink([false,false]).show(ui, |ui| {
            ui.add_space(26.);
            ui.label(RichText::new("Welcome to Musithera").size(34.).strong());
            ui.add(Label::new(RichText::new("Imagine, create, refine and arrange your music.").size(17.).color(DIM)).wrap());
            ui.add_space(27.);
            let actions = [
                (Glyph::Chat, "Start a chat", "Create and refine music with local AI.", 0),
                (Glyph::Music, "Browse songs", "Listen to and manage your creations.", 1),
                (Glyph::Editor, "Open editor", "Arrange, mix and edit your audio.", 2),
            ];
            let available = ui.available_width();
            let columns = if available >= 690. { 3 } else if available >= 440. { 2 } else { 1 };
            let width = ((available - (columns-1) as f32 * 12.) / columns as f32).max(1.);
            for group in actions.chunks(columns) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.;
                    for &(glyph, title, description, action) in group {
                        ui.add_enabled_ui(self.rec.is_none() && (action != 0 || !self.busy()), |ui| {
                            if action_card(ui,glyph,title,description,width) {
                                match action {
                                    0 => self.new_creation(),
                                    1 => self.navigate(Destination::Song(usize::MAX)),
                                    _ => self.navigate(Destination::Editor),
                                }
                            }
                        });
                    }
                });
            }
            ui.add_space(26.);
            ui.label(RichText::new("Recent activity").size(23.).strong());
            ui.add_space(7.);
            let mut recent = Vec::new();
            for entry in self.catalog_entries() {
                for (i, name, stamp) in entry.chats {
                    recent.push((if stamp == 0 { entry.modified } else { stamp }, entry.id.clone(), entry.name.clone(), name, Glyph::Chat, Destination::Chat(Some(i)), stamp > 0));
                }
                for (i, name, stamp) in entry.songs.into_iter().rev() {
                    recent.push((if stamp == 0 { entry.modified } else { stamp }, entry.id.clone(), entry.name.clone(), name, Glyph::Music, Destination::Song(i), stamp > 0));
                }
                if entry.modified > 0 {
                    recent.push((entry.modified, entry.id, entry.name.clone(), entry.name, Glyph::Editor, Destination::Editor, true));
                }
            }
            recent.sort_by(|a,b| b.0.cmp(&a.0));
            if recent.is_empty() {
                Card::new().fill(SURFACE).corner_radius(8).inner_margin(18).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.colored_label(DIM, "Your projects, chats and songs will appear here as you create.");
                });
            }
            let all_id = ui.id().with("recent-all");
            let all = ui.ctx().data(|data| data.get_temp::<bool>(all_id)).unwrap_or(false);
            if recent.len() > 8 && ui.button(if all { "Show less" } else { "View all activity" }).clicked() {
                ui.ctx().data_mut(|data| data.insert_temp(all_id, !all));
            }
            let limit = if all { recent.len() } else { 8 };
            for (stamp, id, project, name, glyph, target, exact_time) in recent.into_iter().take(limit) {
                let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 66.), Sense::click());
                let p = ui.painter_at(r);
                p.rect_filled(r, 7, if response.hovered() { ELEVATED } else { SURFACE });
                icons::draw(&p, Rect::from_center_size(r.left_center()+vec2(30.,0.),Vec2::splat(24.)), glyph, LAVENDER);
                let kind = match target { Destination::Chat(_) => "Chat", Destination::Song(_) => "Song", _ => "Project" };
                let body = p.with_clip_rect(Rect::from_min_size(r.min+vec2(58.,0.),vec2((r.width()-205.).max(1.),r.height())));
                body.text(r.min+vec2(60.,12.),Align2::LEFT_TOP,&name,FontId::proportional(16.),TEXT);
                body.text(r.min+vec2(60.,36.),Align2::LEFT_TOP,format!("{project} · {kind}"),FontId::proportional(13.),DIM);
                p.text(r.right_center()-vec2(32.,0.),Align2::RIGHT_CENTER,
                    if exact_time { age(stamp) } else { "Saved".into() },FontId::proportional(12.),DIM);
                icons::draw(&p,Rect::from_center_size(r.right_center()-vec2(15.,0.),Vec2::splat(14.)),Glyph::Chevron,DIM);
                if response.on_hover_text(name).clicked() && !self.busy() && self.rec.is_none() { self.open_saved_at(id, target); }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_timestamp_is_not_presented_as_current() {
        assert_eq!(age(0), "Earlier");
    }
}
