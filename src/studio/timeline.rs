use super::{panels::*, *};
use egui::{Color32 as C, Frame as BoxFrame, *};

const HEADER: f32 = 204.;
const HEIGHT: f32 = 76.;
fn quantize(sec: f64, grid: f64) -> f64 {
    if grid == 0. {
        sec
    } else {
        (sec / grid).round() * grid
    }
}
fn waveform(painter: &Painter, rect: Rect, c: &Clip, a: &Asset, color: C) {
    let bounds = rect.intersect(painter.clip_rect());
    if !bounds.is_positive() {
        return;
    }
    let sec_per_px = c.len / rect.width() as f64;
    let block = sec_per_px * c.rate * RATE as f64 / 256.;
    let peaks = &a.sound.peaks;
    let scale = 10_f32.powf(c.gain / 20.);
    let center = rect.center().y + 7.;
    let mut x = bounds.left();
    while x < bounds.right() {
        let t = (x - rect.left()) as f64 * sec_per_px;
        let offset = c.offset
            + if c.reverse {
                (c.len - t - 2. * sec_per_px).max(0.)
            } else {
                t
            } * c.rate;
        let start = frames(offset) / 256;
        let end = (start + (2. * block).ceil() as usize).min(peaks.len());
        if start < end {
            let peak = peaks[start..end].iter().copied().fold(0., f32::max);
            let fade =
                (t / c.fade_in.max(1e-9)).min(1.) * ((c.len - t) / c.fade_out.max(1e-9)).min(1.);
            let h = 1. + (peak * scale * fade as f32).clamp(0., 1.) * (rect.height() * 0.31).max(1.);
            painter.line_segment(
                [pos2(x, center - h), pos2(x, center + h)],
                Stroke::new(1.45_f32, color),
            );
        }
        x += 2.;
    }
}
impl Studio {
    pub(super) fn timeline(&mut self, ui: &mut Ui) {
        BoxFrame::new()
            .fill(WELL).corner_radius(8)
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if primary(ui, "+ Add track", vec2(105., 30.)) {
                        self.track = Some(self.p.tracks.len());
                        self.selected = None;
                        self.p
                            .tracks
                            .push(Track::new(format!("Track {}", self.p.tracks.len() + 1)))
                    }
                    ui.separator();
                    if ui.button("Fit").clicked() {
                            self.zoom = ((ui.max_rect().width() - HEADER)
                                / self.p.length().max(10.) as f32)
                                .clamp(0.02, 300.);
                            self.view = 0.
                        }
                        ui.spacing_mut().slider_width = 75.;
                        ui.add(
                            Slider::new(&mut self.zoom, 0.02..=300.)
                                .logarithmic(true)
                                .show_value(false),
                        )
                        .on_hover_text("Zoom timeline");
                        ui.toggle_value(&mut self.snap, "Snap")
                            .on_hover_text("Snap to beats");
                        ui.add(
                            DragValue::new(&mut self.p.recipe.bpm)
                                .range(30..=300)
                                .suffix(" BPM"),
                        );
                });
            });
        let zoom = self.zoom;
        let beat = 60. / self.p.recipe.bpm as f64;
        let grid = if self.snap && !ui.input(|i| i.modifiers.alt) {
            beat
        } else {
            0.
        };
        let w = ui.available_width();
        let visible = (w - HEADER).max(1.) as f64 / zoom as f64;
        if self.playback.is_some() && (self.cursor < self.view || self.cursor > self.view + visible)
        {
            self.view = self.cursor
        }
        let start = self.view;
        let (r, response) = ui.allocate_exact_size(vec2(w, 32.), Sense::click_and_drag());
        let origin = r.left() + HEADER;
        let x = |t: f64| origin + ((t - start) * zoom as f64) as f32;
        let at = |v: f32| {
            quantize(start + (v - origin) as f64 / zoom as f64, grid).clamp(0., MAX_SECONDS)
        };
        let step = beat * 2_f64.powf((65. / (beat * zoom as f64)).log2().ceil().max(0.));
        let ticks = (start / step).floor() as i32..=((start + visible) / step).ceil() as i32;
        let paint = ui.painter();
        paint.rect_filled(r, 6, SURFACE);
        paint.text(
            r.left_center() + vec2(13., 0.),
            Align2::LEFT_CENTER,
            "TRACKS",
            FontId::proportional(11.),
            DIM,
        );
        let ruler = paint.with_clip_rect(r.with_min_x(origin).intersect(ui.clip_rect()));
        let [a, b] = self.p.region.map(x);
        ruler.rect_filled(
            Rect::from_x_y_ranges(a..=b, r.y_range()),
            0,
            SELECTED,
        );
        ruler.line_segment(
            [pos2(a, r.top()), pos2(b, r.top())],
            Stroke::new(2_f32, LAVENDER),
        );
        for i in ticks.clone() {
            let sec = i as f64 * step;
            let left = x(sec);
            ruler.text(
                pos2(left + 5., r.center().y),
                Align2::LEFT_CENTER,
                if step < 1. {
                    format!("{sec:.1}")
                } else {
                    time(sec)[..5].to_owned()
                },
                FontId::monospace(11.),
                DIM,
            );
            ruler.vline(left, r.bottom() - 7.0..=r.bottom(), Stroke::new(1_f32, DIM));
        }
        if let Some(pt) = response.interact_pointer_pos()
            && pt.x >= origin
        {
            if response.clicked() {
                self.seek(at(pt.x))
            }
            if response.dragged()
                && let Some(from) = ui.input(|i| i.pointer.press_origin())
            {
                let (s, e) = (at(from.x), at(pt.x));
                if (s - e).abs() > 0.01 {
                    self.p.region = [s.min(e), s.max(e)]
                }
            }
        }
        response
            .on_hover_text("Click to seek. Drag to mark a range. Hold Alt for free positioning.");
        let h = (ui.available_height() - 32.).max(60.);
        let top = ui.cursor().min.y;
        let body = Rect::from_min_size(pos2(r.left(), top), vec2(w, h));
        let lanes = body.with_min_x(origin);
        let bg = ui.painter_at(lanes);
        bg.rect_filled(lanes, 6, WELL);
        for i in ticks.clone() {
            bg.vline(
                x(i as f64 * step),
                lanes.y_range(),
                Stroke::new(1_f32, LINE.gamma_multiply(0.6)),
            );
        }
        bg.rect_filled(
            Rect::from_x_y_ranges(a..=b, lanes.y_range()),
            0,
            ACCENT.gamma_multiply(0.035),
        );
        if self.p.tracks.is_empty() {
            let (area, _) = ui.allocate_exact_size(body.size(), Sense::hover());
            let center = area.center() - vec2(0., 6.);
            let p = ui.painter_at(area);
            for j in -55i32..=55 {
                let u = j as f32 / 55.;
                let h = (1. - u * u).powi(3)
                    * (7. + (u * 12.).sin().abs() * 23. + (u * 52.).cos() * 7.);
                let c = center + vec2(j as f32 * 3.6, -44.);
                p.line_segment(
                    [c - vec2(0., h), c + vec2(0., h)],
                    Stroke::new(1.8_f32, MINT.gamma_multiply(1. - u.abs() * 0.9)),
                );
            }
            p.text(
                center + vec2(0., 11.),
                Align2::CENTER_CENTER,
                "Start your first track",
                FontId::proportional(22.),
                TEXT,
            );
            p.text(
                center + vec2(0., 40.),
                Align2::CENTER_CENTER,
                "Generate a take, record, or drop audio here.",
                FontId::proportional(14.),
                DIM,
            );
            if ui
                .new_child(UiBuilder::new().max_rect(area))
                .put(
                    Rect::from_center_size(center + vec2(0., 83.), vec2(125., 34.)),
                    Button::new("Import audio"),
                )
                .clicked()
            {
                self.pick_audio()
            }
        } else {
            ScrollArea::vertical()
                .id_salt("tracks")
                .drag_to_scroll(false)
                .auto_shrink([false, false])
                .max_height(h)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    let mut move_to = None;
                    for t in 0..self.p.tracks.len() {
                        let (row, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), HEIGHT),
                            Sense::hover(),
                        );
                        let color = tint(t);
                        let header = row.with_max_x(origin - 1.).shrink2(vec2(3., 2.));
                        let painter = ui.painter_at(header);
                        painter.rect_filled(
                            header,
                            7,
                            if self.track == Some(t) { SURFACE } else { FLOOR },
                        );
                        painter.rect_filled(header.shrink2(vec2(0., 9.)).with_max_x(header.left() + 3.), 2, color);
                        painter.text(
                            header.min + vec2(12., 12.),
                            Align2::LEFT_TOP,
                            format!("{:02}   {}", t + 1, self.p.tracks[t].name.chars().take(22).collect::<String>()),
                            FontId::proportional(14.),
                            TEXT,
                        );
                        if ui
                            .interact(
                                header.with_max_y(header.top() + 34.),
                                ui.id().with(("track", t)),
                                Sense::click(),
                            )
                            .clicked()
                        {
                            self.selected = None;
                            self.track = Some(t);
                            self.tab = Tab::Clip
                        }
                        ui.push_id(("trackcontrols", t), |ui| {
                            for (j, s) in ["M", "S"].iter().enumerate() {
                                let toggle = if j == 0 {
                                    &mut self.p.tracks[t].mute
                                } else {
                                    &mut self.p.tracks[t].solo
                                };
                                let rect = Rect::from_min_size(
                                    header.min + vec2(12. + j as f32 * 29., 38.),
                                    vec2(25., 24.),
                                );
                                if ui.put(rect, Button::new(*s).selected(*toggle)).clicked() {
                                    *toggle = !*toggle
                                }
                            }
                            let rect = Rect::from_min_size(header.min + vec2(76., 40.), vec2(112., 21.));
                            ui.spacing_mut().slider_width = 104.;
                            ui.put(rect, Slider::new(&mut self.p.tracks[t].volume, -60.0..=12.).show_value(false))
                                .on_hover_text("Track volume (dB)");
                        });
                        let lane = row.with_min_x(origin);
                        let painter = ui.painter_at(lane);
                        painter.hline(lane.x_range(), row.bottom(), Stroke::new(1_f32, LINE));
                        if ui
                            .interact(lane, ui.id().with(("lane", t)), Sense::click())
                            .clicked()
                            && let Some(pt) = ui.input(|i| i.pointer.interact_pos())
                        {
                            self.seek(at(pt.x));
                            self.selected = None;
                            self.track = Some(t)
                        }
                        for i in 0..self.p.tracks[t].clips.len() {
                            let c = &self.p.tracks[t].clips[i];
                            let rect = Rect::from_x_y_ranges(
                                x(c.start)..=x(c.end()).max(x(c.start) + 3.),
                                row.top() + 5.0..=row.bottom() - 5.,
                            );
                            let shown = rect.intersect(lane);
                            let id = ui.id().with(("clip", t, i));
                            if !shown.is_positive() && !ui.ctx().is_being_dragged(id) {
                                continue;
                            }
                            let selected = self.selected == Some((t, i));
                            let a = &self.p.assets[c.asset];
                            let ink = if self.p.tracks[t].mute { DIM } else { color };
                            painter.rect_filled(rect, 5, ink.gamma_multiply(0.19));
                            painter.rect_stroke(
                                rect,
                                5,
                                Stroke::new(
                                    if selected { 2_f32 } else { 1_f32 },
                                    if selected { ACCENT } else { ink.gamma_multiply(0.55) },
                                ),
                                StrokeKind::Inside,
                            );
                            waveform(&painter, rect, c, a, ink);
                            painter
                                .with_clip_rect(shown.shrink(2.).intersect(painter.clip_rect()))
                                .text(
                                    shown.min + vec2(8., 6.),
                                    Align2::LEFT_TOP,
                                    &a.name,
                                    FontId::proportional(12.),
                                    TEXT,
                                );
                            let r = ui.interact(shown, id, Sense::click_and_drag());
                            let kind = |pt: Pos2| {
                                if rect.width() > 22. && (pt.x - rect.left()).abs() < 8. {
                                    Drag::Left
                                } else if rect.width() > 22. && (pt.x - rect.right()).abs() < 8. {
                                    Drag::Right
                                } else {
                                    Drag::Move
                                }
                            };
                            if let Some(pt) = r.hover_pos() {
                                ui.ctx().set_cursor_icon(if matches!(kind(pt), Drag::Move) {
                                    CursorIcon::Grab
                                } else {
                                    CursorIcon::ResizeHorizontal
                                })
                            }
                            if r.drag_started()
                                && let Some(pt) = ui.input(|i| i.pointer.press_origin())
                            {
                                self.grip = Some(Grip {
                                    clip: c.clone(),
                                    x: pt.x,
                                    kind: kind(pt),
                                })
                            }
                            if r.clicked() || r.drag_started() {
                                self.select((t, i));
                                if self.tab != Tab::Create || self.p.recipe.mode == "text2music" {
                                    self.tab = Tab::Clip
                                }
                            }
                            if r.double_clicked() {
                                self.tab = Tab::Clip;
                                self.editor_inspector = true;
                                self.seek(self.p.tracks[t].clips[i].start)
                            }
                            if (r.dragged() || r.drag_stopped())
                                && let (Some(pt), Some(g)) = (r.interact_pointer_pos(), &self.grip)
                            {
                                let mut c = g.clip.clone();
                                let delta = (pt.x - g.x) as f64 / zoom as f64;
                                let min = c.len.min(0.01);
                                match g.kind {
                                    Drag::Move => {
                                        c.start = quantize(c.start + delta, grid)
                                            .clamp(0., MAX_SECONDS - c.len);
                                        if r.drag_stopped() {
                                            let dest = (t as isize
                                                + ((pt.y - row.top()) / HEIGHT).floor() as isize)
                                                .clamp(0, self.p.tracks.len() as isize - 1)
                                                as usize;
                                            if dest != t {
                                                move_to = Some((t, i, dest))
                                            }
                                        }
                                    }
                                    Drag::Left => c.trim(
                                        quantize(c.start + delta, grid)
                                            .clamp(c.start, (c.end() - min).max(c.start)),
                                        c.end(),
                                    ),
                                    Drag::Right => c.trim(
                                        c.start,
                                        quantize(c.end() + delta, grid)
                                            .clamp((c.start + min).min(c.end()), c.end()),
                                    ),
                                }
                                self.p.tracks[t].clips[i] = c;
                                if r.drag_stopped() {
                                    self.grip = None
                                }
                            }
                        }
                    }
                    if let Some((t, i, dest)) = move_to {
                        let clip = self.p.tracks[t].clips.remove(i);
                        self.p.tracks[dest].clips.push(clip);
                        self.select((dest, self.p.tracks[dest].clips.len() - 1))
                    }
                    ui.set_min_height(h);
                });
        }
        if !self.p.tracks.is_empty() {
            let px = x(self.cursor);
            let play = ui.painter_at(Rect::from_min_max(pos2(origin, r.top()), lanes.max));
            play.vline(px, r.top()..=lanes.bottom(), Stroke::new(1.4_f32, LAVENDER));
            play.add(Shape::convex_polygon(
                vec![
                    pos2(px - 5., r.top()),
                    pos2(px + 5., r.top()),
                    pos2(px, r.top() + 9.),
                ],
                LAVENDER,
                Stroke::NONE,
            ));
        }
        ui.horizontal(|ui| {
            label(ui, "Timeline");
            let max_view = (self.p.length() + visible * 0.5)
                .max(visible)
                .min(MAX_SECONDS);
            ui.spacing_mut().slider_width = (ui.available_width() - 165.).max(60.);
            ui.add(Slider::new(&mut self.view, 0.0..=max_view).show_value(false));
            label(
                ui,
                &format!("{}  /  {}", time(self.view), time(self.p.length())),
            );
        });
    }
}
