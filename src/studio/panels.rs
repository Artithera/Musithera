use super::*;
use egui::{Color32 as C, Frame as BoxFrame, *};

pub(super) const BG: C = C::from_rgb(16, 18, 24);
pub(super) const PANEL: C = C::from_rgb(24, 27, 35);
pub(super) const WELL: C = C::from_rgb(15, 17, 23);
pub(super) const LINE: C = C::from_rgb(47, 52, 66);
pub(super) const MINT: C = C::from_rgb(102, 232, 199);
pub(super) const TEXT: C = C::from_rgb(233, 236, 244);
pub(super) const DIM: C = C::from_rgb(152, 161, 183);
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
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = WELL;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = C::from_rgb(37, 86, 79);
    v.selection.stroke = Stroke::new(1_f32, MINT);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1_f32, DIM);
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(6);
        w.bg_stroke = Stroke::new(1_f32, LINE);
    }
    v.widgets.inactive.weak_bg_fill = C::from_rgb(38, 42, 54);
    v.widgets.hovered.weak_bg_fill = C::from_rgb(55, 62, 76);
    v.widgets.active.weak_bg_fill = C::from_rgb(45, 91, 85);
    v.slider_trailing_fill = true;
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(7., 8.);
        s.spacing.button_padding = vec2(10., 6.);
        s.spacing.interact_size = vec2(36., 26.);
        s.spacing.slider_width = 114.;
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(14.));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(13.));
    });
}
pub(super) fn label(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).size(12.).color(DIM).strong());
}
pub(super) fn primary(ui: &mut Ui, text: &str, size: Vec2) -> bool {
    ui.add_sized(
        size,
        Button::new(RichText::new(text).strong().size(14.).color(BG))
            .fill(MINT)
            .corner_radius(7),
    )
    .clicked()
}
pub(super) fn time(sec: f64) -> String {
    let ms = (sec * 1000.).round() as usize;
    format!("{:02}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000)
}
fn logo(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(30., 30.), Sense::hover());
    for (i, h) in [3., 8., 12., 5., 9., 4.].iter().enumerate() {
        let c = r.left_center() + vec2(i as f32 * 4.7 + 2., 0.);
        ui.painter().line_segment(
            [c - vec2(0., *h), c + vec2(0., *h)],
            Stroke::new(2.8_f32, MINT),
        );
    }
    ui.label(RichText::new("Musithera").strong().size(20.));
}
fn section(ui: &mut Ui, title: &str) {
    ui.add_space(5.);
    ui.label(RichText::new(title).size(15.).strong());
}
fn knob(ui: &mut Ui, name: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [76., 22.],
            Label::new(RichText::new(name).color(DIM).size(13.)),
        );
        ui.add(Slider::new(value, range).max_decimals(2));
    });
}
impl Studio {
    pub(super) fn layout(&mut self, ctx: &Context) {
        TopBottomPanel::top("header")
            .frame(
                BoxFrame::new()
                    .fill(if self.editor { PANEL } else { C::from_rgb(19, 19, 21) })
                    .inner_margin(Margin::symmetric(14, 7)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    logo(ui);
                    ui.add_space(10.);
                    ui.add_enabled_ui(self.rec.is_none(), |ui| {
                        for (editor, text) in [(false, "Create"), (true, "Editor")] {
                            let active = editor == self.editor;
                            if ui
                                .add_sized(
                                    [82., 32.],
                                    Button::new(RichText::new(text).strong().color(if active {
                                        BG
                                    } else {
                                        DIM
                                    }))
                                    .fill(if active { MINT } else { WELL })
                                    .corner_radius(16),
                                )
                                .clicked()
                                && !active
                            {
                                self.workspace(editor);
                            }
                        }
                    })
                    .response
                    .on_hover_text("Stop recording before leaving the editor");
                    ui.separator();
                    ui.add_enabled_ui(!self.busy() && self.rec.is_none(), |ui| {
                        ui.menu_button("File", |ui| {
                            if ui.button("New session").clicked() && self.switch_ok() {
                                self.apply(Output::Opened(Box::default(), None));
                                ui.close_menu()
                            }
                            if ui.button("Open project…").clicked()
                                && self.switch_ok()
                                && let Some(path) = FileDialog::new()
                                    .add_filter("Musithera", &["muse"])
                                    .pick_file()
                            {
                                self.load(path, false);
                                ui.close_menu()
                            }
                            if ui
                                .add_enabled(
                                    recovery_file().is_file(),
                                    Button::new("Recover last session"),
                                )
                                .clicked()
                                && self.switch_ok()
                            {
                                self.load(recovery_file(), true);
                                ui.close_menu()
                            }
                            if ui.button("Save as…").clicked() {
                                self.save(true);
                                ui.close_menu()
                            }
                        });
                        if self.editor
                            && ui
                                .button("Import")
                                .on_hover_text("Import audio   Ctrl I")
                                .clicked()
                        {
                            self.pick_audio()
                        }
                        if ui
                            .button("Save")
                            .on_hover_text("Save project   Ctrl S")
                            .clicked()
                        {
                            self.save(false)
                        }
                    });
                    ui.add_space(8.);
                    ui.add(
                        TextEdit::singleline(&mut self.p.name)
                            .frame(false)
                            .desired_width(130.)
                            .hint_text("Session name")
                            .text_color(TEXT),
                    );
                    if self.dirty {
                        ui.colored_label(MINT, "•");
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.editor {
                            ui.add_enabled_ui(!self.busy(), |ui| {
                                ui.menu_button(
                                    RichText::new("Export").strong().color(MINT),
                                    |ui| {
                                        for (i, title) in
                                            ["Full mix", "Marked range", "Separate tracks"]
                                                .iter()
                                                .enumerate()
                                        {
                                            if ui.button(*title).clicked() {
                                                self.export(i == 1, i == 2);
                                                ui.close_menu()
                                            }
                                        }
                                        label(ui, "WAV    /    24 bit    /    48 kHz");
                                    },
                                );
                            });
                        }
                        if ui
                            .selectable_label(
                                if self.editor {
                                    self.tab == Tab::Engine
                                } else {
                                    self.create.engine
                                },
                                RichText::new(if self.ready {
                                    "ACE Step 1.5   /   Local"
                                } else {
                                    "Set up engine"
                                })
                                .color(if self.ready {
                                    MINT
                                } else {
                                    CORAL
                                }),
                            )
                            .clicked()
                        {
                            if self.editor {
                                self.tab = Tab::Engine
                            } else {
                                self.create.engine = true
                            }
                        }
                    });
                });
            });
        TopBottomPanel::bottom("status")
            .frame(
                BoxFrame::new()
                    .fill(WELL)
                    .inner_margin(Margin::symmetric(14, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if self.editor && let Some((b, _, name, ..)) = &self.preview {
                        ui.colored_label(
                            MINT,
                            format!(
                                "Preview   {}   {}",
                                time(b.position()),
                                name.chars().take(28).collect::<String>()
                            ),
                        );
                        if ui.small_button("Stop").clicked() {
                            self.preview = None;
                        }
                    }
                    if let Some(j) = &self.job {
                        ui.spinner();
                        ui.label(format!("{} s", j.started.elapsed().as_secs()));
                        if j.generating && ui.button("Cancel").clicked() {
                            j.stop.store(true, Relaxed)
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        label(ui, "48 kHz    /    Stereo");
                        if self.editor { self.volume_ui(ui); }
                        ui.add_space(14.);
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(
                                Label::new(
                                    RichText::new(&self.status).size(13.).color(if self.error {
                                        CORAL
                                    } else {
                                        DIM
                                    }),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&self.status);
                        })
                    });
                });
            });
        if !self.editor {
            self.create_ui_main(ctx);
            return;
        }
        SidePanel::left("tools")
            .resizable(true)
            .default_width(316.)
            .width_range(296.0..=420.0)
            .frame(BoxFrame::new().fill(PANEL).inner_margin(15))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for (tab, s) in [
                        (Tab::Create, "Quick AI"),
                        (Tab::Clip, "Inspector"),
                        (Tab::Library, "Library"),
                    ] {
                        if ui
                            .add_sized(
                                [ui.max_rect().width() / 3. - 5., 32.],
                                Button::new(
                                    RichText::new(s)
                                        .color(if self.tab == tab { MINT } else { DIM })
                                        .strong(),
                                )
                                .selected(self.tab == tab),
                            )
                            .clicked()
                        {
                            self.tab = tab
                        }
                    }
                });
                ui.separator();
                if self.tab == Tab::Create {
                    TopBottomPanel::bottom("generate")
                        .frame(BoxFrame::new().inner_margin(Margin::symmetric(0, 8)))
                        .show_inside(ui, |ui| {
                            let busy = self.busy();
                            ui.add_enabled_ui(!busy, |ui| {
                                let title = if !self.ready {
                                    "Set up ACE Step"
                                } else if self.p.recipe.mode == "repaint" {
                                    "Reconstruct range"
                                } else if self.p.recipe.mode == "cover" {
                                    "Generate remix"
                                } else {
                                    "Generate audio"
                                };
                                if primary(ui, title, vec2(ui.available_width(), 42.)) {
                                    if self.ready {
                                        self.generate()
                                    } else {
                                        self.tab = Tab::Engine
                                    }
                                }
                            });
                        });
                }
                ScrollArea::vertical()
                    .id_salt(("panel", self.tab as u8))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        match self.tab {
                            Tab::Create => self.create_ui(ui),
                            Tab::Clip => self.inspect_ui(ui),
                            Tab::Library => self.library_ui(ui),
                            Tab::Engine => self.engine_ui(ui),
                        }
                    });
            });
        CentralPanel::default()
            .frame(BoxFrame::new().fill(BG))
            .show(ctx, |ui| {
                self.transport_ui(ui);
                if self.mixer {
                    TopBottomPanel::bottom("mix")
                        .resizable(true)
                        .height_range(146.0..=300.0)
                        .default_height(185.)
                        .frame(BoxFrame::new().fill(PANEL).inner_margin(12))
                        .show_inside(ui, |ui| self.mixer_ui(ui));
                }
                if self.roll {
                    self.piano_roll(ui)
                } else {
                    self.timeline(ui)
                }
            });
    }
    fn create_ui(&mut self, ui: &mut Ui) {
        section(ui, "Generation");
        ui.horizontal(|ui| {
            for (id, name) in [
                ("text2music", "New"),
                ("cover", "Remix"),
                ("repaint", "Repaint"),
            ] {
                ui.selectable_value(&mut self.p.recipe.mode, id.into(), name);
            }
        });
        if self.p.recipe.mode != "text2music" {
            if let Some(c) = self.clip() {
                ui.colored_label(
                    MINT,
                    format!(
                        "Source    {}   ·   {:.1} s",
                        self.p.assets[c.asset].name, c.len
                    ),
                );
                if self.p.recipe.mode == "repaint" {
                    label(ui, "Drag on the ruler to mark the passage.");
                    self.region_ui(ui)
                }
            } else {
                ui.colored_label(CORAL, "Select a source clip on the timeline.");
            }
        }
        let r = &mut self.p.recipe;
        section(ui, "Sound description");
        ui.add(
            TextEdit::multiline(&mut r.prompt)
                .desired_width(f32::INFINITY)
                .desired_rows(5)
                .hint_text("Describe the style, instruments, mood and how the music should evolve…")
                .margin(10)
                .char_limit(4000),
        );
        ui.horizontal_wrapped(|ui| {
            for s in [
                "Piano",
                "Ambient",
                "Cinematic",
                "Jazz",
                "Electronic",
                "Acoustic",
            ] {
                if ui
                    .small_button(RichText::new(format!("+ {s}")).color(DIM))
                    .clicked()
                {
                    if !r.prompt.is_empty() {
                        r.prompt.push_str(", ")
                    }
                    r.prompt.push_str(s)
                }
            }
        });
        ui.add_space(4.);
        ui.checkbox(&mut r.instrumental, "Instrumental");
        if !r.instrumental {
            ui.add(
                TextEdit::multiline(&mut r.lyrics)
                    .desired_width(f32::INFINITY)
                    .desired_rows(5)
                    .hint_text("[Verse]\nEnter lyrics…")
                    .margin(8)
                    .char_limit(12000),
            );
            ui.horizontal(|ui| {
                label(ui, "Language code");
                ui.add(
                    TextEdit::singleline(&mut r.language)
                        .desired_width(80.)
                        .char_limit(12),
                );
            });
        }
        ui.separator();
        Grid::new("parameters")
            .num_columns(2)
            .spacing([18., 9.])
            .show(ui, |ui| {
                if r.mode == "text2music" {
                    label(ui, "Length");
                    ui.add(Slider::new(&mut r.duration, 10..=240).suffix(" s"));
                    ui.end_row();
                } else {
                    label(ui, "Similarity");
                    ui.add(Slider::new(&mut r.strength, 0.0..=1.0));
                    ui.end_row();
                }
                label(ui, "Tempo");
                ui.add(DragValue::new(&mut r.bpm).range(30..=300).suffix(" BPM"));
                ui.end_row();
                label(ui, "Key");
                ui.add(
                    TextEdit::singleline(&mut r.key)
                        .hint_text("Auto")
                        .desired_width(112.)
                        .char_limit(20),
                );
                ui.end_row();
                label(ui, "Takes");
                ui.horizontal(|ui| {
                    for n in 1..=4 {
                        ui.selectable_value(&mut r.takes, n, n.to_string());
                    }
                });
                ui.end_row();
            });
        ui.separator();
        ui.collapsing("Advanced controls", |ui| {
            ui.checkbox(&mut r.random, "Random seed");
            ui.add_enabled(
                !r.random,
                DragValue::new(&mut r.seed)
                    .range(0..=2147483640)
                    .prefix("Seed  "),
            );
            ui.add(Slider::new(&mut r.steps, 1..=20).text("Steps"));
            ui.add(Slider::new(&mut r.shift, 0.5..=5.0).text("Shift"));
        });
    }
    fn region_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let [a, b] = &mut self.p.region;
            ui.add(
                DragValue::new(a)
                    .range(0.0..=(*b - 0.01).max(0.))
                    .speed(0.05)
                    .prefix("In  ")
                    .suffix(" s"),
            );
            ui.add(
                DragValue::new(b)
                    .range((*a + 0.01)..=MAX_SECONDS)
                    .speed(0.05)
                    .prefix("Out  ")
                    .suffix(" s"),
            );
        });
    }
    fn inspect_ui(&mut self, ui: &mut Ui) {
        section(ui, "Marked range");
        self.region_ui(ui);
        ui.separator();
        if let Some((t, i)) = self.selected {
            let c = &mut self.p.tracks[t].clips[i];
            let a = &self.p.assets[c.asset];
            section(ui, &a.name);
            let max = a.duration();
            ui.horizontal(|ui| {
                ui.add(
                    DragValue::new(&mut c.start)
                        .range(0.0..=MAX_SECONDS - c.len)
                        .speed(0.02)
                        .prefix("At  ")
                        .suffix(" s"),
                );
                ui.add(
                    DragValue::new(&mut c.offset)
                        .range(0.0..=(max - c.len * c.rate).max(0.))
                        .speed(0.02)
                        .prefix("Offset  ")
                        .suffix(" s"),
                );
            });
            let duration = ((max - c.offset) / c.rate).min(MAX_SECONDS - c.start);
            ui.add(
                DragValue::new(&mut c.len)
                    .range(duration.min(0.001)..=duration)
                    .speed(0.02)
                    .prefix("Duration   ")
                    .suffix(" s"),
            );
            knob(ui, "Gain (dB)", &mut c.gain, -48.0..=18.);
            let mut rate = c.rate;
            ui.add(
                Slider::new(&mut rate, 0.25..=4.)
                    .logarithmic(true)
                    .text("Speed")
                    .suffix("×"),
            );
            if rate != c.rate {
                c.len = (c.len * c.rate / rate).min(MAX_SECONDS - c.start);
                c.rate = rate
            }
            ui.add(
                Slider::new(&mut c.pitch, -12.0..=12.)
                    .step_by(1.)
                    .text("Pitch")
                    .suffix(" st"),
            );
            ui.add(
                Slider::new(&mut c.fade_in, 0.0..=c.len)
                    .text("Fade in")
                    .suffix(" s"),
            );
            ui.add(
                Slider::new(&mut c.fade_out, 0.0..=c.len)
                    .text("Fade out")
                    .suffix(" s"),
            );
            ui.checkbox(&mut c.reverse, "Reverse");
            if ui.button("Mark entire clip").clicked() {
                self.p.region = [c.start, c.end()]
            }
            ui.horizontal(|ui| {
                for (k, s) in [
                    (Key::S, "Split"),
                    (Key::D, "Duplicate"),
                    (Key::Delete, "Remove"),
                ] {
                    if ui.button(s).clicked() {
                        self.edit(k)
                    }
                }
            });
            ui.separator();
            section(ui, "Render a new version");
            ui.add_enabled_ui(!self.busy() && self.selected.is_some(), |ui| {
                for (split, s) in [
                    (false, "Repair clicks and normalize"),
                    (true, "Separate center and sides"),
                ] {
                    if ui.button(s).clicked() {
                        let p = self.p.clone();
                        let c = p.tracks[t].clips[i].clone();
                        self.spawn("Processing clip", false, false, move |_, _| {
                            let list = if split {
                                audio::separate(&p, &c)?
                            } else {
                                vec![audio::restore(&p, &c)?]
                            };
                            Ok(Output::Added(list, c.start, false))
                        })
                    }
                }
            });
        } else {
            ui.label("Select a clip to edit its timing and sound.");
        }
        if let Some(t) = self.track {
            ui.separator();
            section(ui, "Channel strip");
            let track = &mut self.p.tracks[t];
            ui.text_edit_singleline(&mut track.name);
            knob(ui, "Level (dB)", &mut track.volume, -60.0..=12.);
            knob(ui, "Pan", &mut track.pan, -1.0..=1.);
            knob(ui, "Bass (dB)", &mut track.bass, -12.0..=12.);
            knob(ui, "Air (dB)", &mut track.treble, -12.0..=12.);
            knob(ui, "Compress", &mut track.compression, 0.0..=1.);
            knob(ui, "Echo", &mut track.echo, 0.0..=1.);
            if ui.button("Remove track").clicked() {
                self.p.tracks.remove(t);
                self.selected = None;
                self.track = None
            }
        }
    }
    fn library_ui(&mut self, ui: &mut Ui) {
        section(ui, "Session audio");
        label(
            ui,
            "Insert at the playhead on a new track or on the selected track.",
        );
        if ui.button("Import files…").clicked() {
            self.pick_audio()
        }
        let mut remove = None;
        for i in 0..self.p.assets.len() {
            ui.separator();
            let a = &self.p.assets[i];
            ui.label(RichText::new(&a.name).strong());
            label(
                ui,
                &format!(
                    "{}    /    {}",
                    time(a.duration()),
                    if a.recipe.is_some() {
                        "ACE Step"
                    } else {
                        "Audio"
                    }
                ),
            );
            if let Some(r) = &a.recipe
                && ui.small_button("Recall generation settings").clicked()
            {
                self.p.recipe = r.clone();
                self.tab = Tab::Create
            }
            ui.horizontal(|ui| {
                if ui.small_button("Preview").clicked() {
                    self.audition(self.p.assets[i].clone());
                }
                for (s, t) in [("New track", None), ("Insert", self.track)] {
                    if ui.small_button(s).clicked() {
                        let pair = self.p.place(i, self.cursor, t);
                        self.select(pair)
                    }
                }
                if ui
                    .add_enabled(!self.busy() && self.p.can_forget(i), Button::new("Forget").small())
                    .on_disabled_hover_text("Audio is in use by the timeline, a draft, a take, or an active task")
                    .clicked()
                {
                    remove = Some(i)
                }
            });
        }
        if let Some(i) = remove
            && self.p.forget(i)
        {
            self.preview = None;
            self.create.clear_details();
            self.info("Removed unused audio from the session");
        }
    }
    pub(super) fn engine_ui(&mut self, ui: &mut Ui) {
        section(ui, "ACE Step 1.5 Turbo");
        ui.label(if self.ready {
            "Local installation detected"
        } else {
            "Select the folder containing checkpoints and .venv."
        });
        ui.add(Label::new(RichText::new(self.root.display().to_string()).color(DIM)).wrap());
        if ui.button("Locate installation…").clicked()
            && let Some(path) = FileDialog::new().pick_folder()
        {
            match engine::configure(&path) {
                Ok(()) => {
                    self.root = path;
                    self.ready = true;
                    self.info("Installation selected")
                }
                Err(e) => self.fail(e.to_string()),
            }
        }
        ui.checkbox(&mut self.cpu, "Use CPU only");
        ui.label("The engine loads when generation starts and releases memory when the job finishes. Only select a trusted local installation.");
        ui.separator();
        section(ui, "Keyboard");
        for s in [
            "Space     Play or pause",
            "Home     Return to start",
            "S     Split at playhead",
            "Ctrl D     Duplicate",
            "Delete     Remove clip",
            "Ctrl Z / Ctrl Y     Undo / redo",
            "Ctrl I     Import",
            "Ctrl S     Save",
        ] {
            label(ui, s)
        }
    }
    fn transport_ui(&mut self, ui: &mut Ui) {
        BoxFrame::new()
            .fill(PANEL)
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("■").on_hover_text("Stop and rewind").clicked() {
                        self.playback = None;
                        self.preview = None;
                        self.seek(0.);
                        self.view = 0.
                    }
                    if primary(
                        ui,
                        if self.playback.is_some() || self.preview.is_some() {
                            "II"
                        } else {
                            "▶"
                        },
                        vec2(46., 31.),
                    ) {
                        self.toggle()
                    }
                    let recording = self.rec.as_ref().map(|r| r.started.elapsed().as_secs());
                    if ui
                        .button(
                            RichText::new(recording.map_or("Rec".into(), |s| format!("■ {s}s")))
                                .color(CORAL),
                        )
                        .on_hover_text("Record the default input")
                        .clicked()
                    {
                        self.record()
                    }
                    ui.toggle_value(&mut self.repeat, "Loop")
                        .on_hover_text("Repeat the marked range");
                    ui.add_space(6.);
                    ui.label(
                        RichText::new(time(self.cursor))
                            .monospace()
                            .size(18.)
                            .color(MINT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.toggle_value(&mut self.mixer, "Mixer");
                        if ui
                            .add_enabled(!self.redo.is_empty(), Button::new("Redo"))
                            .clicked()
                        {
                            self.history(true)
                        }
                        if ui
                            .add_enabled(!self.undo.is_empty(), Button::new("Undo"))
                            .clicked()
                        {
                            self.history(false)
                        }
                    })
                });
            });
    }
    fn mixer_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Mixer").strong().size(15.));
            label(ui, "Select a channel to edit its effects");
        });
        ui.separator();
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(154., 108.), Layout::top_down(Align::Min), |ui| {
                ui.label(RichText::new("Master").color(MINT).strong());
                ui.spacing_mut().slider_width = 88.;
                ui.add(Slider::new(&mut self.p.master, -60.0..=12.).suffix(" dB"));
                let (rect, _) = ui.allocate_exact_size(vec2(144., 9.), Sense::hover());
                for n in 0..36 {
                    let on = n as f32 / 36. < self.meter;
                    let color = if !on {
                        LINE
                    } else if n > 33 {
                        CORAL
                    } else {
                        MINT
                    };
                    ui.painter().rect_filled(
                        Rect::from_min_size(rect.min + vec2(4. * n as f32, 0.), vec2(3., 9.)),
                        1,
                        color,
                    );
                }
                label(
                    ui,
                    &format!(
                        "{} tracks    /    {:.1} s",
                        self.p.tracks.len(),
                        self.p.length()
                    ),
                );
            });
            ui.separator();
            ScrollArea::horizontal().id_salt("channels").show(ui, |ui| {
                for (t, track) in self.p.tracks.iter_mut().enumerate() {
                    ui.push_id(t, |ui| {
                        ui.allocate_ui_with_layout(
                            vec2(157., 105.),
                            Layout::top_down(Align::Min),
                            |ui| {
                                if ui
                                    .add_sized(
                                        [154., 21.],
                                        Button::new(RichText::new(&track.name).color(tint(t)))
                                            .truncate()
                                            .selected(self.track == Some(t)),
                                    )
                                    .clicked()
                                {
                                    self.track = Some(t);
                                    self.selected = None;
                                    self.tab = Tab::Clip
                                }
                                ui.spacing_mut().slider_width = 89.;
                                ui.add(Slider::new(&mut track.volume, -60.0..=12.).suffix(" dB"));
                                ui.horizontal(|ui| {
                                    ui.toggle_value(&mut track.mute, "M");
                                    ui.toggle_value(&mut track.solo, "S");
                                    ui.add(
                                        DragValue::new(&mut track.pan)
                                            .speed(0.01)
                                            .range(-1.0..=1.)
                                            .prefix("Pan "),
                                    );
                                });
                            },
                        )
                    });
                    ui.separator();
                }
                if self.p.tracks.is_empty() {
                    label(ui, "Channels appear here as you add tracks.")
                }
            });
        });
    }
}
