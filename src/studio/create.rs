use super::{panels::*, *};
use egui::{Color32 as C, Frame as Card, *};

const SURFACE: C = C::from_rgb(26, 29, 39);
const FLOOR: C = C::from_rgb(14, 16, 23);
const BORDER: C = C::from_rgb(58, 63, 80);
const STARTERS: [(&str, &str); 4] = [
    (
        "Cinematic",
        "Cinematic strings, intimate piano and a gradual orchestral swell",
    ),
    (
        "Ambient",
        "Airy textures, glassy synth pads and a slow, spacious pulse",
    ),
    (
        "Synthwave",
        "Retro analog synths, driving bass and bright electronic drums",
    ),
    (
        "Acoustic",
        "Warm acoustic guitar, soft brushed percussion and a close room sound",
    ),
];

#[derive(Default)]
pub(super) struct CreateView {
    pub(super) engine: bool,
    pub(super) query: String,
    pub(super) favorites: bool,
    pub(super) reveal: bool,
    art: Vec<TextureHandle>,
    focus: bool,
    details: Option<usize>,
    settings: bool,
    scroll_top: bool,
}
impl CreateView {
    pub(super) fn reset(&mut self) {
        *self = Self {
            art: std::mem::take(&mut self.art),
            scroll_top: true,
            ..Default::default()
        }
    }
}
fn mode_name(mode: &str) -> &'static str {
    match mode {
        "cover" => "Remix",
        "repaint" => "Repaint",
        _ => "New track",
    }
}
fn short(s: &str, n: usize) -> String {
    let s = s.lines().next().unwrap_or_default();
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n).collect::<String>())
    } else {
        s.to_owned()
    }
}
fn box_frame() -> Card {
    Card::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1_f32, BORDER))
        .corner_radius(19)
        .inner_margin(18)
}
fn centered(ui: &mut Ui, max: f32, show: impl FnOnce(&mut Ui)) {
    let width = ui.available_width().min(max);
    let margin = (ui.available_width() - width) / 2.;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        ui.add_space(margin);
        ui.allocate_ui_with_layout(vec2(width, 0.), Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing = vec2(8., 10.);
            ui.set_width(width);
            show(ui);
        });
    });
}
fn pill(ui: &mut Ui, text: &str, active: bool) -> bool {
    ui.add(
        Button::new(
            RichText::new(text)
                .size(13.)
                .color(if active { TEXT } else { DIM }),
        )
        .fill(if active {
            C::from_rgb(52, 58, 74)
        } else {
            C::TRANSPARENT
        })
        .corner_radius(14)
        .min_size(vec2(0., 29.)),
    )
    .clicked()
}
fn settings(ui: &mut Ui, r: &mut Recipe) {
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        label(ui, "Tempo");
        ui.add(DragValue::new(&mut r.bpm).range(30..=300).suffix(" BPM"));
        label(ui, "Key");
        ui.add(
            TextEdit::singleline(&mut r.key)
                .desired_width(100.)
                .char_limit(20)
                .hint_text("Auto"),
        );
        ui.separator();
        label(ui, "Takes");
        for n in 1..=4 {
            ui.selectable_value(&mut r.takes, n, n.to_string());
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut r.random, "Random seed");
        ui.add_enabled(
            !r.random,
            DragValue::new(&mut r.seed)
                .range(0..=2147483640)
                .prefix("Seed  "),
        );
        ui.add(DragValue::new(&mut r.steps).range(1..=20).prefix("Steps  "));
        ui.add(
            DragValue::new(&mut r.shift)
                .range(0.5..=5.)
                .speed(0.05)
                .prefix("Shift  "),
        );
        if !r.instrumental {
            label(ui, "Language");
            ui.add(
                TextEdit::singleline(&mut r.language)
                    .desired_width(84.)
                    .char_limit(12),
            );
        }
    });
}
impl Studio {
    pub(super) fn workspace(&mut self, editor: bool) {
        self.playback = None;
        self.preview = None;
        self.editor = editor;
        self.create.engine = false;
        self.grip = None;
        self.note_start = None;
    }
    pub(super) fn attach(&mut self, i: usize) {
        let c = Clip::whole(i, self.p.assets[i].duration());
        self.attach_clip(c);
    }
    fn attach_clip(&mut self, mut clip: Clip) {
        let len = clip.len;
        clip.start = 0.;
        self.p.draft.input = Some(Box::new(AudioInput {
            id: self.p.assets[clip.asset].id.clone(),
            clip,
        }));
        self.p.draft.marked = Some([0., len.min(10.)]);
    }
    fn edit_take(&mut self, i: usize) {
        self.workspace(true);
        let at = self.cursor;
        let pair = self.p.place(i, at, None);
        self.select(pair);
        self.roll = false;
        self.tab = Tab::Clip;
        self.view = self.p.tracks[pair.0].clips[pair.1].start;
        self.info("Added to a new track at the playhead");
    }
    fn reuse(&mut self, i: usize, action: &str) {
        let a = &self.p.assets[i];
        let mut r = a.recipe.clone().unwrap_or_default();
        r.parent = Some(a.id.clone());
        r.random = action != "Reuse";
        self.p.draft = r;
        match action {
            "Remix" | "Repaint" | "Reference" => {
                self.p.draft.mode = match action {
                    "Remix" => "cover",
                    "Repaint" => "repaint",
                    _ => "text2music",
                }
                .into();
                self.attach(i);
            }
            _ => {}
        }
        self.create.focus = true;
        self.create.scroll_top = true;
        self.create.settings = action == "Reuse";
        self.info(if action == "Reuse" {
            "Settings and seed restored"
        } else {
            "Draft ready. Refine the prompt before generating."
        });
    }
    fn download(&mut self, i: usize) {
        let a = &self.p.assets[i];
        let filename = format!("Take {}.wav", a.recipe.as_ref().map_or(0, |r| r.seed));
        if let Some(file) = FileDialog::new()
            .add_filter("Wave", &["wav"])
            .set_file_name(&filename)
            .save_file()
        {
            let sound = a.sound.clone();
            self.spawn("Saving take", false, false, move |_, _| {
                audio::write_wav(&file.with_extension("wav"), sound.data.iter().copied())?;
                Ok(Output::Done("Take exported".into()))
            });
        }
    }
    pub(super) fn create_ui_main(&mut self, ctx: &Context) {
        if self.create.art.is_empty() {
            self.create.art = artwork::textures(ctx)
        }
        CentralPanel::default()
            .frame(Card::new().fill(FLOOR))
            .show(ctx, |ui| {
                let mut scroll = ScrollArea::vertical()
                    .id_salt("creation")
                    .auto_shrink([false, false])
                    .drag_to_scroll(false);
                if std::mem::take(&mut self.create.scroll_top) {
                    scroll = scroll.vertical_scroll_offset(0.)
                }
                scroll.show(ui, |ui| {
                    let w = ui.available_width();
                    let hero = Rect::from_min_size(ui.cursor().min, vec2(w, 415.));
                    ui.painter().image(
                        self.create.art[0].id(),
                        hero,
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        C::WHITE,
                    );
                    ui.add_space(if ctx.screen_rect().height() < 770. {
                        20.
                    } else {
                        42.
                    });
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("What do you want to hear?")
                                .size(34.)
                                .strong()
                                .color(TEXT),
                        );
                    });
                    ui.add_space(17.);
                    centered(ui, 814., |ui| {
                        box_frame().show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            self.composer(ui)
                        });
                        if let Some(job) = &self.job
                            && job.generating
                        {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(RichText::new(&self.status).color(MINT));
                                label(ui, &format!("{} s", job.started.elapsed().as_secs()));
                            });
                        }
                    });
                    ui.add_space(27.);
                    centered(ui, (w - 96.).min(1090.), |ui| {
                        let count = self.p.assets.iter().filter(|a| a.recipe.is_some()).count();
                        if count == 0 {
                            self.starters(ui);
                            ui.add_space(12.);
                        }
                        self.history_ui(ui, count);
                        if count > 0 && self.create.query.is_empty() && !self.create.favorites {
                            ui.add_space(12.);
                            self.starters(ui);
                        }
                        ui.add_space(32.);
                    });
                });
            });
        if self.create.engine {
            let mut open = true;
            Window::new("Local engine")
                .open(&mut open)
                .collapsible(false)
                .default_width(370.)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| self.engine_ui(ui));
            self.create.engine = open;
        }
    }
    fn composer(&mut self, ui: &mut Ui) {
        let r = &mut self.p.draft;
        ui.horizontal(|ui| {
            for mode in ["text2music", "cover", "repaint"] {
                if pill(ui, mode_name(mode), r.mode == mode) {
                    r.mode = mode.into()
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if pill(ui, "Lyrics", !r.instrumental) {
                    r.instrumental = false
                }
                if pill(ui, "Instrumental", r.instrumental) {
                    r.instrumental = true
                }
            });
        });
        ui.add_space(3.);
        let response = ui.add(
            TextEdit::multiline(&mut r.prompt)
                .id_salt("main prompt")
                .font(FontId::proportional(19.))
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text(match r.mode.as_str() {
                    "cover" => "Describe how you want to transform the track…",
                    "repaint" => "Describe what should change in the selected passage…",
                    _ => "Describe a sound, mood, or story…",
                })
                .char_limit(4000)
                .frame(false)
                .margin(6),
        );
        if std::mem::take(&mut self.create.focus) {
            response.request_focus()
        }
        let submit =
            response.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        if !r.instrumental {
            ui.add(
                TextEdit::multiline(&mut r.lyrics)
                    .desired_width(f32::INFINITY)
                    .desired_rows(4)
                    .margin(10)
                    .char_limit(12000)
                    .hint_text(
                        "Write or paste lyrics here. Use [Verse] and [Chorus] for sections.",
                    ),
            );
        }
        if self.create.settings {
            settings(ui, r)
        }
        if r.input.is_some() {
            self.source_ui(ui)
        } else if r.mode != "text2music" {
            ui.colored_label(DIM, "Choose a source below or drop an audio file here.");
        }
        ui.separator();
        ui.horizontal(|ui| {
            self.audio_picker(ui);
            let r = &mut self.p.draft;
            if r.mode == "text2music" {
                ui.menu_button(format!("{} s", r.duration), |ui| {
                    ui.add(Slider::new(&mut r.duration, 10..=240).suffix(" s"));
                    ui.horizontal(|ui| {
                        for d in [10, 30, 60, 120, 240] {
                            if ui.button(format!("{d}s")).clicked() {
                                r.duration = d;
                                ui.close_menu()
                            }
                        }
                    });
                });
            }
            ui.toggle_value(&mut self.create.settings, "Settings");
            if r.takes > 1 {
                label(ui, &format!("{} takes", r.takes))
            }
            if !r.prompt.is_empty() || r.input.is_some() {
                if ui
                    .small_button("Clear")
                    .on_hover_text("Clear this draft. Undo with Ctrl Z.")
                    .clicked()
                {
                    *r = Recipe::default();
                    self.create.settings = false;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.job.as_ref().is_some_and(|j| j.generating) {
                    if ui
                        .button(RichText::new("Cancel generation").color(CORAL))
                        .clicked()
                        && let Some(job) = &self.job
                    {
                        job.stop.store(true, Relaxed)
                    }
                } else {
                    let title = if !self.ready {
                        "Set up engine"
                    } else {
                        match self.p.draft.mode.as_str() {
                            "cover" => "Generate remix",
                            "repaint" => "Repaint range",
                            _ => "Generate",
                        }
                    };
                    let busy = self.busy();
                    ui.add_enabled_ui(!busy, |ui| {
                        if !busy && (primary(ui, title, vec2(145., 39.)) || submit) {
                            if !self.ready {
                                self.create.engine = true
                            } else if self.p.draft.prompt.trim().is_empty() {
                                self.create.focus = true;
                                self.fail("Enter a description to generate audio")
                            } else {
                                self.generate()
                            }
                        }
                    });
                }
            });
        });
    }
    fn audio_picker(&mut self, ui: &mut Ui) {
        let title = if self.p.draft.input.is_some() {
            "Change audio"
        } else if self.p.draft.mode == "text2music" {
            "+ Reference audio"
        } else {
            "+ Source audio"
        };
        ui.menu_button(title, |ui| {
            ui.set_min_width(238.);
            if ui
                .add_enabled(!self.busy(), Button::new("Import from computer…"))
                .clicked()
            {
                ui.close_menu();
                self.pick_audio()
            }
            if let Some(c) = self.clip().cloned()
                && ui.button("Use selected editor clip").clicked()
            {
                let range = self.p.region.map(|x| (x - c.start).clamp(0., c.len));
                self.attach_clip(c);
                if range[1] - range[0] >= 0.5 {
                    self.p.draft.marked = Some(range)
                }
                ui.close_menu()
            }
            if !self.p.assets.is_empty() {
                ui.separator();
                label(ui, "Session audio");
                ScrollArea::vertical().max_height(205.).show(ui, |ui| {
                    for i in (0..self.p.assets.len()).rev() {
                        let a = &self.p.assets[i];
                        if ui
                            .button(format!("{}    {:.1} s", short(&a.name, 38), a.duration()))
                            .clicked()
                        {
                            self.attach(i);
                            ui.close_menu()
                        }
                    }
                });
            }
        })
        .response
        .on_hover_text("Use a take, an editor clip or a local audio file");
    }
    fn source_ui(&mut self, ui: &mut Ui) {
        let Some(input) = &self.p.draft.input else {
            return;
        };
        let Ok(c) = input.resolve(&self.p.assets) else {
            ui.horizontal(|ui| {
                ui.colored_label(CORAL, "Source unavailable");
                if ui.button("Remove").clicked() {
                    self.p.draft.input = None
                }
            });
            return;
        };
        let reference = self.p.draft.mode == "text2music";
        let name = self.p.assets[c.asset].name.clone();
        Card::new()
            .fill(WELL)
            .inner_margin(10)
            .corner_radius(10)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    label(
                        ui,
                        if reference {
                            "Style reference"
                        } else {
                            "Source"
                        },
                    );
                    ui.label(short(&name, 42));
                    label(ui, &format!("{:.1} s", c.len));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Remove").clicked() {
                            self.p.draft.input = None;
                            self.p.draft.marked = None
                        }
                        if ui.small_button("Listen").clicked() {
                            let p = self.p.clone();
                            let mut clip = c.clone();
                            if reference {
                                clip.trim(0., clip.len.min(30.))
                            }
                            match Asset::from_frames(name, audio::source(&p, &clip).collect(), None)
                            {
                                Ok(a) => self.audition(a),
                                Err(e) => self.fail(e.to_string()),
                            }
                        }
                    });
                });
                if reference {
                    label(
                        ui,
                        "The first 30 seconds guide the style. The prompt sets the new track.",
                    );
                } else if !(10.0..=240.).contains(&c.len) {
                    ui.colored_label(
                        CORAL,
                        "Choose 10 to 240 seconds. Trim longer audio in the editor.",
                    );
                } else {
                    let r = &mut self.p.draft;
                    ui.horizontal(|ui| {
                        ui.add(
                            Slider::new(&mut r.strength, 0.0..=1.).text(if r.mode == "cover" {
                                "Similarity"
                            } else {
                                "Preservation"
                            }),
                        );
                        if r.mode == "repaint" {
                            let [a, b] = r.marked.get_or_insert([0., 10.]);
                            *a = a.clamp(0., c.len - 0.5);
                            *b = b.clamp(*a + 0.5, c.len);
                            ui.add(
                                DragValue::new(a)
                                    .range(0.0..=*b - 0.5)
                                    .speed(0.1)
                                    .prefix("In  ")
                                    .suffix(" s"),
                            );
                            ui.add(
                                DragValue::new(b)
                                    .range(*a + 0.5..=c.len)
                                    .speed(0.1)
                                    .prefix("Out  ")
                                    .suffix(" s"),
                            );
                        }
                    });
                }
            });
    }
    fn history_ui(&mut self, ui: &mut Ui, count: usize) {
        let title = ui
            .horizontal(|ui| {
                ui.label(RichText::new("Generation history").size(20.).strong());
                label(ui, &count.to_string());
                if count > 0 {
                    ui.add_space(9.);
                    if pill(ui, "All", !self.create.favorites) {
                        self.create.favorites = false
                    }
                    if pill(ui, "Favorites", self.create.favorites) {
                        self.create.favorites = true
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add(
                            TextEdit::singleline(&mut self.create.query)
                                .desired_width(210.)
                                .margin(7)
                                .hint_text("Search prompts and seeds"),
                        );
                    });
                }
            })
            .response;
        if std::mem::take(&mut self.create.reveal) {
            title.scroll_to_me(Some(Align::Center))
        }
        if count == 0 {
            Card::new()
                .fill(SURFACE)
                .corner_radius(12)
                .inner_margin(16)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.colored_label(
                            DIM,
                            "Your takes will appear here. Save the session to keep its history.",
                        );
                        if recovery_file().is_file() {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add_enabled(!self.busy(), Button::new("Recover last session"))
                                    .clicked()
                                    && self.switch_ok()
                                {
                                    self.load(recovery_file(), true)
                                }
                            });
                        }
                    });
                });
            return;
        }
        let query = self.create.query.trim().to_lowercase();
        let mut found = false;
        let mut number = count;
        for i in (0..self.p.assets.len()).rev() {
            let a = &self.p.assets[i];
            let Some(r) = &a.recipe else { continue };
            let n = number;
            number -= 1;
            if self.create.favorites && !a.favorite {
                continue;
            }
            if !query.is_empty()
                && !r.prompt.to_lowercase().contains(&query)
                && !r.seed.to_string().contains(&query)
                && !mode_name(&r.mode).to_lowercase().contains(&query)
            {
                continue;
            }
            found = true;
            ui.push_id(("take", i), |ui| self.take_row(ui, i, n));
        }
        if !found {
            ui.colored_label(DIM, "No matching takes in this session.");
        }
    }
    fn take_row(&mut self, ui: &mut Ui, i: usize, n: usize) {
        let a = &self.p.assets[i];
        let playing = self
            .preview
            .as_ref()
            .filter(|(_, _, _, id)| *id == a.id)
            .map(|(b, ..)| b.position());
        let dur = a.duration();
        let r = a.recipe.as_ref().unwrap();
        let mode = if r.input.is_some() && r.mode == "text2music" {
            "Reference"
        } else {
            mode_name(&r.mode)
        };
        let prompt = r.prompt.clone();
        let meta = format!(
            "Take {n:02}    /    {mode}    /    {} BPM    /    {:.1} s",
            r.bpm, dur
        );
        let selected = self.create.details == Some(i);
        let border = if playing.is_some() {
            MINT
        } else if selected {
            BORDER
        } else {
            LINE
        };
        Card::new()
            .fill(SURFACE)
            .stroke(Stroke::new(1_f32, border))
            .inner_margin(13)
            .corner_radius(14)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (rect, response) = ui.allocate_exact_size(vec2(55., 55.), Sense::click());
                    let art = 1 + (n - 1) % 4;
                    egui::Image::new((self.create.art[art].id(), rect.size()))
                        .corner_radius(10)
                        .paint_at(ui, rect);
                    ui.painter()
                        .circle_filled(rect.center(), 16., C::from_black_alpha(170));
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        if playing.is_some() { "■" } else { "▶" },
                        FontId::proportional(16.),
                        TEXT,
                    );
                    if response
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Preview take")
                        .clicked()
                    {
                        if playing.is_some() {
                            self.preview = None
                        } else {
                            self.audition(self.p.assets[i].clone())
                        }
                    }
                    let text_width = (ui.available_width() - 505.).clamp(205., 450.);
                    let (rect, info) =
                        ui.allocate_exact_size(vec2(text_width, 52.), Sense::click());
                    let painter = ui.painter_at(rect);
                    painter.text(
                        rect.min + vec2(4., 4.),
                        Align2::LEFT_TOP,
                        short(&prompt, (text_width / 8.) as usize),
                        FontId::proportional(15.),
                        if info.hovered() { MINT } else { TEXT },
                    );
                    painter.text(
                        rect.min + vec2(4., 30.),
                        Align2::LEFT_TOP,
                        meta,
                        FontId::proportional(12.),
                        DIM,
                    );
                    if info
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(&prompt)
                        .clicked()
                    {
                        self.create.details = (!selected).then_some(i)
                    }
                    let width = (ui.available_width() - 354.).max(92.);
                    let (wave, seek) = ui.allocate_exact_size(vec2(width, 43.), Sense::click());
                    if ui.is_rect_visible(wave) {
                        let peaks = &self.p.assets[i].sound.peaks;
                        let bars = (width / 3.) as usize;
                        let progress = (playing.unwrap_or(0.) / dur) as f32;
                        for j in 0..bars {
                            let start = j * peaks.len() / bars;
                            let end = ((j + 1) * peaks.len() / bars).max(start + 1);
                            let h = 1.
                                + 18.
                                    * peaks[start..end].iter().copied().fold(0., f32::max).min(1.);
                            let color = if j as f32 / (bars as f32) < progress {
                                MINT
                            } else {
                                DIM
                            };
                            let x = wave.left() + j as f32 * 3.;
                            ui.painter().vline(
                                x,
                                wave.center().y - h..=wave.center().y + h,
                                Stroke::new(1.7_f32, color),
                            );
                        }
                    }
                    if seek.on_hover_cursor(CursorIcon::PointingHand).clicked()
                        && let Some(pt) = ui.input(|inp| inp.pointer.interact_pos())
                    {
                        let start = ((pt.x - wave.left()) / width).clamp(0., 0.999) as f64 * dur;
                        self.listen(self.p.assets[i].clone(), start)
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.menu_button("More", |ui| {
                            if ui.button("Reuse prompt and seed").clicked() {
                                self.reuse(i, "Reuse");
                                ui.close_menu()
                            }
                            if ui.button("Use as reference").clicked() {
                                self.reuse(i, "Reference");
                                ui.close_menu()
                            }
                            if ui.button("Repaint a passage").clicked() {
                                self.reuse(i, "Repaint");
                                ui.close_menu()
                            }
                            if ui
                                .add_enabled(!self.busy(), Button::new("Save WAV…"))
                                .clicked()
                            {
                                ui.close_menu();
                                self.download(i)
                            }
                        });
                        if ui
                            .button(RichText::new("Add to editor").color(MINT))
                            .clicked()
                        {
                            self.edit_take(i)
                        }
                        if ui.button("Remix").clicked() {
                            self.reuse(i, "Remix")
                        }
                        if ui
                            .button("Refine")
                            .on_hover_text("Reuse this prompt and source with a new seed")
                            .clicked()
                        {
                            self.reuse(i, "Refine")
                        }
                        let favorite = &mut self.p.assets[i].favorite;
                        if ui
                            .selectable_label(
                                *favorite,
                                RichText::new("★").size(18.).color(if *favorite {
                                    MINT
                                } else {
                                    DIM
                                }),
                            )
                            .on_hover_text("Favorite")
                            .clicked()
                        {
                            *favorite = !*favorite
                        }
                    });
                });
                if selected {
                    let r = self.p.assets[i].recipe.as_ref().unwrap();
                    ui.separator();
                    ui.label(&prompt);
                    label(
                        ui,
                        &format!(
                            "Seed {}     /     {} steps     /     Shift {}     /     {}",
                            r.seed,
                            r.steps,
                            r.shift,
                            if r.instrumental {
                                "Instrumental"
                            } else {
                                "Vocals"
                            }
                        ),
                    );
                    if !r.instrumental {
                        ui.label(&r.lyrics);
                    }
                    if let Some(input) = &r.input
                        && let Ok(c) = input.resolve(&self.p.assets)
                    {
                        label(ui, &format!("Source    {}", self.p.assets[c.asset].name));
                    }
                    if let Some(range) = r.marked {
                        label(
                            ui,
                            &format!("Repainted    {:.2} to {:.2} seconds", range[0], range[1]),
                        )
                    }
                    if let Some(parent) = &r.parent
                        && let Some(a) = self.p.assets[..i].iter().rev().find(|a| a.id == *parent)
                    {
                        label(ui, &format!("From    {}", a.name));
                    }
                }
            });
    }
    fn starters(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Explore sounds").size(19.).strong());
            label(ui, "Select a style to add it to your prompt");
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.;
            let width = (ui.available_width() - 42.) / 4.;
            for (i, (title, prompt)) in STARTERS.iter().enumerate() {
                let (rect, res) =
                    ui.allocate_exact_size(vec2(width, (width * 0.55).min(148.)), Sense::click());
                egui::Image::new((self.create.art[i + 1].id(), rect.size()))
                    .corner_radius(14)
                    .paint_at(ui, rect);
                let ink = if res.hovered() { MINT } else { TEXT };
                ui.painter().text(
                    rect.left_bottom() + vec2(16., -15.),
                    Align2::LEFT_BOTTOM,
                    *title,
                    FontId::proportional(18.),
                    ink,
                );
                ui.painter().text(
                    rect.right_bottom() - vec2(15., 14.),
                    Align2::RIGHT_BOTTOM,
                    "+",
                    FontId::proportional(21.),
                    ink,
                );
                if res
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(*prompt)
                    .clicked()
                {
                    let r = &mut self.p.draft;
                    if !r.prompt.trim().is_empty() {
                        r.prompt.push_str(", ")
                    }
                    r.prompt.push_str(prompt);
                    self.create.focus = true;
                    self.create.scroll_top = true;
                }
            }
        });
    }
}
