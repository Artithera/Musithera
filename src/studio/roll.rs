use super::{panels::*, *};
use crate::notes::Note;
use egui::{Frame as BoxFrame, *};

impl Studio {
    pub(super) fn piano_roll(&mut self, ui: &mut Ui) {
        BoxFrame::new().fill(WELL).corner_radius(8).inner_margin(10).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    DragValue::new(&mut self.octave)
                        .range(1..=7)
                        .prefix("Octave "),
                );
                ui.add(
                    DragValue::new(&mut self.velocity)
                        .range(1..=127)
                        .prefix("Velocity "),
                );
                ui.checkbox(&mut self.p.sketch.bright, "Bright");
                if ui.button("Preview").clicked() {
                    match self.p.sketch.render(self.p.recipe.bpm) {
                        Ok(a) => self.audition(a),
                        Err(e) => self.fail(e.to_string()),
                    }
                }
                if ui.button("MIDI").clicked() {
                    match self.p.sketch.midi(self.p.recipe.bpm) {
                        Ok(data) => {
                            if let Some(file) = FileDialog::new()
                                .add_filter("MIDI", &["mid"])
                                .set_file_name("Sketch.mid")
                                .save_file()
                            {
                                if let Err(e) = std::fs::write(file.with_extension("mid"), data) {
                                    self.fail(e.to_string())
                                } else {
                                    self.info("MIDI saved")
                                }
                            }
                        }
                        Err(e) => self.fail(e.to_string()),
                    }
                }
                if primary(ui, "Add to timeline", vec2(132., 30.)) {
                    match self.p.sketch.render(self.p.recipe.bpm) {
                        Ok(asset) => {
                            self.apply(Output::Added(vec![asset], self.cursor, false));
                            self.roll = false
                        }
                        Err(e) => self.fail(e.to_string()),
                    }
                }
            });
            label(
                ui,
                "Drag to draw notes. Click a note to remove it. Each cell is a sixteenth note.",
            );
        });
        let height = ((ui.available_height() - 48.) / 24.).max(11.);
        let width = 18.;
        let key_width = 47.;
        let base = 12 * (self.octave + 1);
        ScrollArea::both()
            .id_salt("piano")
            .drag_to_scroll(false)
            .show(ui, |ui| {
                let (rect, r) = ui.allocate_exact_size(
                    vec2(key_width + width * 256., height * 24. + 23.),
                    Sense::click_and_drag(),
                );
                let p = ui.painter_at(rect);
                p.rect_filled(rect, 8, WELL);
                let origin = rect.min + vec2(key_width, 23.);
                let x = |step: u16| origin.x + step as f32 * width;
                let y = |key: u8| origin.y + (base + 23 - key) as f32 * height;
                for k in base..base + 24 {
                    let b = matches!(k % 12, 1 | 3 | 6 | 8 | 10);
                    let row = Rect::from_min_size(
                        pos2(rect.left(), y(k)),
                        vec2(rect.width(), height - 1.),
                    );
                    p.rect_filled(row, 0, if b { WELL } else { FLOOR });
                    p.rect_filled(row.with_max_x(row.left() + key_width - 2.), 3, if b { NAV } else { SURFACE });
                    let name = [
                        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
                    ][(k % 12) as usize];
                    p.text(
                        row.left_center() + vec2(7., 0.),
                        Align2::LEFT_CENTER,
                        format!("{}{}", name, k / 12 - 1),
                        FontId::monospace(10.),
                        if k % 12 == 0 { LAVENDER } else { DIM },
                    );
                }
                for step in 0..=256 {
                    if step % 16 == 0 {
                        p.text(
                            pos2(x(step) + 4., rect.top()),
                            Align2::LEFT_TOP,
                            (1 + step / 16).to_string(),
                            FontId::proportional(12.),
                            TEXT,
                        );
                    }
                    p.vline(
                        x(step),
                        origin.y..=rect.bottom(),
                        Stroke::new(
                            1_f32,
                            if step % 16 == 0 {
                                BORDER
                            } else if step % 4 == 0 {
                                LINE
                            } else {
                                LINE.gamma_multiply(0.4)
                            },
                        ),
                    );
                }
                let cell = |pt: Pos2| {
                    (
                        ((pt.x - origin.x) / width).clamp(0., 255.) as u16,
                        base + 23 - ((pt.y - origin.y) / height).clamp(0., 23.) as u8,
                    )
                };
                for n in &self.p.sketch.notes {
                    if (base..base + 24).contains(&n.key) {
                        p.rect_filled(
                            Rect::from_min_size(
                                pos2(x(n.start), y(n.key)),
                                vec2(x(n.end) - x(n.start) - 1., height - 1.),
                            ),
                            5,
                            LAVENDER.gamma_multiply(0.5 + n.velocity as f32 / 254.),
                        );
                    }
                }
                if let Some(pt) = r.interact_pointer_pos() {
                    let (step, key) = cell(pt);
                    if r.clicked() && pt.x >= origin.x && pt.y >= origin.y {
                        if let Some(i) = self
                            .p
                            .sketch
                            .notes
                            .iter()
                            .position(|n| n.key == key && n.start <= step && n.end > step)
                        {
                            self.p.sketch.notes.remove(i);
                        } else {
                            self.p.sketch.put(Note {
                                start: step,
                                end: step + 1,
                                key,
                                velocity: self.velocity,
                            })
                        }
                    }
                    if r.drag_started()
                        && let Some(from) = ui.input(|i| i.pointer.press_origin())
                    {
                        self.note_start = Some(cell(from))
                    }
                    if let Some((a, k)) = self.note_start
                        && (base..base + 24).contains(&k)
                    {
                        let (start, end) = (a.min(step), a.max(step) + 1);
                        p.rect_filled(
                            Rect::from_min_size(
                                pos2(x(start), y(k)),
                                vec2(x(end) - x(start), height - 1.),
                            ),
                            5,
                            ACCENT,
                        );
                        if r.drag_stopped() {
                            self.p.sketch.put(Note {
                                start,
                                end,
                                key: k,
                                velocity: self.velocity,
                            });
                            self.note_start = None
                        }
                    }
                }
            });
    }
}
