use super::{*, theme::*, icons::{self, Glyph}, music::{self, Action}, create::centered};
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

impl Studio {
    pub(super) fn home_page(&mut self, ui: &mut Ui) {
        self.prepare_home();
        let top = (ui.available_height() * 0.5 - 112.).max(24.);
        ScrollArea::vertical().id_salt("home-dashboard").auto_shrink([false,false]).show(ui, |ui| {
            ui.add_space(top);
            centered(ui, 820., |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("What do you want to create?").size(31.).strong());
                    ui.add(Label::new(RichText::new("Turn your ideas into music.").size(15.).color(DIM)).wrap());
                });
                ui.add_space(14.);
                self.prompt_card(ui, false);
                ui.add_space(29.);
                ui.label(RichText::new("Recent activity").size(23.).strong());
                ui.add_space(7.);
                let mut recent = Vec::new();
                for entry in self.catalog_entries() {
                    for (i, name, stamp) in entry.chats {
                        recent.push((if stamp == 0 { entry.modified } else { stamp }, entry.id.clone(), entry.name.clone(), name, Glyph::Chat, Destination::Chat(Some(i)), stamp > 0, None));
                    }
                    for (i, name, stamp) in entry.songs.into_iter().rev() {
                        let summary = entry.previews.get(&i).cloned().unwrap_or_else(|| music::Summary {
                            name: name.clone(), ..Default::default()
                        });
                        recent.push((if stamp == 0 { entry.modified } else { stamp }, entry.id.clone(), entry.name.clone(), name, Glyph::Music, Destination::Song(i), stamp > 0, Some(summary)));
                    }
                    if entry.modified > 0 {
                        recent.push((entry.modified, entry.id, entry.name.clone(), entry.name, Glyph::Editor, Destination::Editor, true, None));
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
                for (stamp, id, project, name, glyph, target, exact_time, summary) in recent.into_iter().take(limit) {
                    if let Destination::Song(i) = target {
                        ui.push_id(("home-song", &id, i), |ui| {
                            if id == self.managed_id && self.p.assets.get(i).is_some() {
                                self.take_row(ui, i, 0);
                            } else if let Some(summary) = summary {
                                let editable = !self.busy() && self.rec.is_none();
                                let texture = self.song_texture(&summary.id);
                                let mut items = music::song_menu(summary.favorite, editable).to_vec();
                                // Old catalogs did not record favorites; avoid showing a false toggle state.
                                if summary.id.is_empty() { items.retain(|(a, _, _)| *a != Action::Favorite); }
                                items.push((Action::OpenEditor, "Open in editor", editable));
                                if let Some(action) = music::card(ui, &summary, texture, false, false, 0., &items, true)
                                    && editable
                                {
                                    self.open_saved_at(id.clone(), Destination::SongAction(i, action));
                                }
                            }
                        });
                        continue;
                    }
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
