use super::*;
use egui::{Color32 as C, Frame as BoxFrame, *};
use super::icons::{self, Glyph};

pub(super) use super::theme::*;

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
        self.prepare_artwork(ctx);
        if !self.editor {
            self.create_ui_main(ctx);
            return;
        }
        // Same application navigation as Compose; only the workspace content changes.
        self.navigation_panel(ctx);
        if self.editor_inspector {
        SidePanel::right("editor-inspector")
            .resizable(true)
            .default_width(300.)
            .width_range(270.0..=400.0)
            .frame(card())
            .show(ctx, |ui| {
                ui.label(RichText::new(match self.tab {
                    Tab::Create => "Generation",
                    Tab::Clip => "Inspector",
                    Tab::Library => "Session audio",
                    Tab::Engine => "Local engine",
                }).size(20.).strong());
                ui.horizontal_wrapped(|ui| {
                    for (tab, title) in [
                        (Tab::Clip, "Inspector"),
                        (Tab::Library, "Library"),
                        (Tab::Create, "Quick AI"),
                        (Tab::Engine, "Engine"),
                    ] {
                        if ui.selectable_label(self.tab == tab, title).clicked() {
                            self.tab = tab;
                        }
                    }
                });
                ui.separator();
                if self.tab == Tab::Create {
                    TopBottomPanel::bottom("editor-generate")
                        .frame(BoxFrame::new().fill(FLOOR).inner_margin(Margin::symmetric(0, 8)))
                        .show_inside(ui, |ui| {
                            ui.add_enabled_ui(!self.busy(), |ui| {
                                let title = if !self.ready {
                                    "Set up ACE Step"
                                } else if self.p.recipe.mode == "repaint" {
                                    "Reconstruct range"
                                } else if self.p.recipe.mode == "cover" {
                                    "Generate remix"
                                } else if self.p.recipe.mode == "extend" {
                                    "Extend audio"
                                } else if self.p.recipe.mode == "lego" {
                                    "Generate instrument stem"
                                } else if self.p.recipe.mode == "extract" {
                                    "Extract instrument stem"
                                } else if self.p.recipe.stem_generation {
                                    "Generate multitrack song"
                                } else {
                                    "Generate audio"
                                };
                                if primary(ui, title, vec2(ui.available_width(), 40.)) {
                                    if self.ready { self.generate(); } else { self.tab = Tab::Engine; }
                                }
                            });
                        });
                }
                ScrollArea::vertical().id_salt(("editor-panel", self.tab as u8))
                    .auto_shrink([false, false]).show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        match self.tab {
                            Tab::Create => self.create_ui(ui),
                            Tab::Clip => self.inspect_ui(ui),
                            Tab::Library => self.library_ui(ui),
                            Tab::Engine => self.engine_ui(ui),
                        }
                    });
            });
        }
        // Reserve the inspector first, just as Chat reserves its overview.
        // The song player is the bottommost central panel; the arrangement
        // transport remains immediately above it and is mix-specific.
        let song_player = self.has_song_player();
        if song_player {
            self.now_playing_panel(ctx);
        }
        TopBottomPanel::bottom("editor-player")
            .frame(BoxFrame::new().fill(FLOOR).stroke(Stroke::new(1_f32, BORDER))
                .corner_radius(9).outer_margin(Margin::symmetric(4, 4))
                .inner_margin(Margin::symmetric(12, 8)))
            .show(ctx, |ui| {
                self.transport_ui(ui, !song_player);
                self.editor_status(ui);
            });
        CentralPanel::default().frame(card()).show(ctx, |ui| {
            self.editor_header(ui);
            if self.master_view {
                TopBottomPanel::bottom("editor-master").frame(BoxFrame::new().fill(SURFACE).inner_margin(14))
                    .show_inside(ui, |ui| {
                        ui.label(RichText::new("Master output").strong().size(17.));
                        ui.horizontal_wrapped(|ui| {
                            ui.add(Slider::new(&mut self.p.master, -60.0..=12.).suffix(" dB").text("Gain"));
                            ui.add(ProgressBar::new(self.meter.clamp(0., 1.)).desired_width(150.).fill(MINT));
                            label(ui, "48 kHz · Stereo");
                        });
                    });
            } else if self.mixer {
                TopBottomPanel::bottom("mix").resizable(true)
                    .height_range(156.0..=300.0).default_height(190.)
                    .frame(BoxFrame::new().fill(WELL).corner_radius(10)
                        .outer_margin(Margin::symmetric(0, 5)).inner_margin(10))
                    .show_inside(ui, |ui| self.mixer_ui(ui));
            }
            if self.roll {
                self.piano_roll(ui);
            } else {
                self.timeline(ui);
            }
        });
        self.settings_window(ctx);
    }
    fn editor_header(&mut self, ui: &mut Ui) {
        ui.add_space(4.);
        label(ui, "PROJECTS / EDITOR");
        ui.horizontal_wrapped(|ui| {
            ui.add(TextEdit::singleline(&mut self.p.name).font(FontId::proportional(25.))
                .frame(false).desired_width((ui.available_width()*0.43).clamp(110., 350.)));
            if !self.dirty && !self.save_due && self.recovery.is_none() {
                ui.colored_label(MINT, "✓ All changes saved");
            } else { label(ui, "Saving project…"); }
            ui.add_enabled_ui(!self.busy(), |ui| {
                ui.menu_button(RichText::new("Export").strong().color(LAVENDER), |ui| {
                    for (i, title) in ["Full mix", "Marked range", "Separate tracks"].iter().enumerate() {
                        if ui.button(*title).clicked() { self.export(i == 1, i == 2); ui.close_menu(); }
                    }
                    label(ui, "WAV · 24 bit · 48 kHz");
                });
            });
            if primary(ui, if self.playback.is_some() { "Pause mix" } else { "Play mix" }, vec2(96.,32.)) { self.toggle_mix(); }
        });
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            for (i, name) in ["Arrangement", "Piano roll", "Mixer", "Master"].iter().enumerate() {
                let active = match i {
                    0 => !self.roll && !self.mixer && !self.master_view,
                    1 => self.roll,
                    2 => self.mixer && !self.master_view && !self.roll,
                    _ => self.master_view,
                };
                if ui.add(Button::new(RichText::new(*name).color(if active { LAVENDER } else { DIM }).strong())
                    .fill(if active { SELECTED } else { FLOOR }).min_size(vec2(82.,33.))).clicked() {
                    self.roll = i == 1;
                    self.mixer = i == 2;
                    self.master_view = i == 3;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.toggle_value(&mut self.editor_inspector, "Inspector");
            });
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!self.busy() && self.rec.is_none(), |ui| {
                if ui.button("Import audio").on_hover_text("Ctrl I").clicked() { self.pick_audio(); }
                if ui.button("Save as…").clicked() { self.save(true); }
            });
            ui.separator();
            ui.add_enabled_ui(self.selected.is_some() && !self.busy(), |ui| {
                if icons::button(ui, Glyph::Scissors, "Split at playhead (S)", vec2(33.,30.), C::TRANSPARENT).clicked() { self.edit(Key::S); }
                if icons::button(ui, Glyph::Copy, "Duplicate clip (Ctrl+D)", vec2(33.,30.), C::TRANSPARENT).clicked() { self.edit(Key::D); }
                if icons::button(ui, Glyph::Trash, "Remove clip (Delete)", vec2(33.,30.), C::TRANSPARENT).clicked() { self.edit(Key::Delete); }
            });
            ui.separator();
            if ui.button("Quick AI").clicked() { self.tab = Tab::Create; self.editor_inspector = true; }
            if ui.button("Library").clicked() { self.tab = Tab::Library; self.editor_inspector = true; }
        });
        ui.add_space(4.);
        ui.separator();
    }
    fn editor_status(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if let Some(job) = &self.job {
                ui.spinner();
                label(ui, &format!("{} s", job.started.elapsed().as_secs()));
                if job.generating && ui.small_button("Cancel").clicked() {
                    job.stop.store(true, Relaxed);
                }
            }
            ui.add(Label::new(RichText::new(&self.status).size(12.)
                .color(if self.error { CORAL } else { DIM })).truncate())
                .on_hover_text(&self.status);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                label(ui, "48 kHz · Stereo");
            });
        });
    }
    fn create_ui(&mut self, ui: &mut Ui) {
        section(ui, "Generation");
        ui.horizontal(|ui| {
            for (id, name) in [
                ("text2music", "New"),
                ("cover", "Remix"),
                ("repaint", "Repaint"),
                ("extend", "Extend"),
                ("lego", "Instrument"),
                ("extract", "Extract"),
            ] {
                ui.selectable_value(&mut self.p.recipe.mode, id.into(), name);
            }
            if self.p.recipe.mode != "text2music" {
                self.p.recipe.stem_generation = false;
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
        if r.mode == "text2music" {
            ui.checkbox(&mut r.stem_generation, "Generate as independent instrument stems");
            if r.stem_generation && !engine::base_installed(&self.root) {
                ui.colored_label(CORAL, "ACE Step Base checkpoint missing. Disable stem generation to use stereo Turbo generation.");
            }
        } else if matches!(r.mode.as_str(), "lego" | "extract") {
            label(ui, "Instrument");
            egui::ComboBox::from_id_salt("editor-stem-track")
                .selected_text(r.stem_track.as_deref().unwrap_or(if r.mode == "extract" { "vocals" } else { "drums" }).replace('_', " "))
                .show_ui(ui, |ui| {
                    for track in ["vocals", "backing_vocals", "drums", "bass", "guitar", "keyboard",
                                  "percussion", "strings", "synth", "fx", "brass", "woodwinds"] {
                        ui.selectable_value(&mut r.stem_track, Some(track.into()), track.replace('_', " "));
                    }
                });
            if !engine::base_installed(&self.root) {
                ui.colored_label(CORAL, "ACE Step Base checkpoint missing. Lego and Extract require checkpoints/acestep-v15-base.");
            }
        }
        section(ui, "Sound description");
        ui.add(
            TextEdit::multiline(&mut r.prompt)
                .desired_width(f32::INFINITY)
                .desired_rows(5)
                .hint_text(match r.mode.as_str() {
                    "lego" => "Describe the musical role, performance and sound of this instrument…",
                    "extract" => "Describe the instrument stem to isolate…",
                    _ => "Describe the style, instruments, mood and how the music should evolve…",
                })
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
                    .char_limit(4096),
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
                if r.mode == "extend" {
                    label(ui, "Additional length");
                    ui.add(Slider::new(&mut r.duration, 10..=240).suffix(" s"));
                    ui.end_row();
                    label(ui, "Direction");
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut r.extend_beginning, false, "End");
                        ui.selectable_value(&mut r.extend_beginning, true, "Beginning");
                    });
                    ui.end_row();
                } else if r.mode == "text2music" {
                    label(ui, "Length");
                    ui.add(Slider::new(&mut r.duration, 10..=240).suffix(" s"));
                    ui.end_row();
                    label(ui, "Generation");
                    ui.label(if r.stem_generation { "Independent instrument stems" } else { "Single stereo mix" });
                    ui.end_row();
                } else {
                    label(ui, "Similarity");
                    ui.add(Slider::new(&mut r.strength, 0.0..=1.0));
                    ui.end_row();
                }
                label(ui, "Tempo");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut r.auto_bpm, "Auto");
                    ui.add_enabled(!r.auto_bpm, DragValue::new(&mut r.bpm).range(30..=300).suffix(" BPM"));
                });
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
            let max_seed = 2147483647_u32.saturating_sub(r.takes.saturating_sub(1));
            ui.add_enabled(
                !r.random,
                DragValue::new(&mut r.seed)
                    .range(0..=max_seed)
                    .prefix("Seed  "),
            );
            ui.add(Slider::new(&mut r.steps, 1..=20).text("Guide steps"));
            if r.stem_generation || matches!(r.mode.as_str(), "lego" | "extract") {
                label(ui, "Stem quality");
                ui.selectable_value(&mut r.stem_mode, "fast".into(), "Fast");
                ui.selectable_value(&mut r.stem_mode, "quality".into(), "Quality");
            }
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
            ui.horizontal_wrapped(|ui| {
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
            if ui.push_id(("editor-audio-card", i), |ui| self.music_row(ui, i, true)).inner {
                remove = Some(i);
                break;
            }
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
        let old = self.precision;
        ui.add_enabled_ui(!self.busy(), |ui| {
            ComboBox::from_id_salt("inference-precision").selected_text(self.precision.label()).show_ui(ui, |ui| {
                for mode in engine::Precision::ALL {
                    ui.selectable_value(&mut self.precision, mode, mode.label());
                }
            });
        });
        if self.precision != old {
            if let Err(error) = preferences::save_precision(&engine::home(), self.precision) {
                self.precision = old;
                self.fail(error.to_string());
            }
        }
        ui.add(Label::new("Automatic protects legacy CUDA lyric encoding and tries a wider GPU precision guard before CPU recovery. CUDA FP32 requires more VRAM; CPU FP32 can be very slow.").wrap());
        ui.label("The local runtime can reuse warm models between requests. Models are released under memory pressure or after inactivity. Only select a trusted installation.");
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
    fn transport_ui(&mut self, ui: &mut Ui, show_volume: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!self.undo.is_empty() && !self.busy(), |ui| {
                if icons::button(ui, Glyph::Undo, "Undo", vec2(33.,32.), C::TRANSPARENT).clicked() { self.history(false); }
            });
            ui.add_enabled_ui(!self.redo.is_empty() && !self.busy(), |ui| {
                if icons::button(ui, Glyph::Redo, "Redo", vec2(33.,32.), C::TRANSPARENT).clicked() { self.history(true); }
            });
            ui.separator();
            if icons::button(ui, Glyph::SkipBack, "Return to start", vec2(33.,32.), C::TRANSPARENT).clicked() {
                self.seek(0.); self.view = 0.;
            }
            if icons::button(ui, Glyph::Stop, "Stop mix and rewind", vec2(33.,32.), C::TRANSPARENT).clicked() {
                self.playback = None; self.seek(0.); self.view = 0.;
            }
            if icons::button(ui, if self.playback.is_some() { Glyph::Pause } else { Glyph::Play },
                "Play / pause arrangement", vec2(45.,40.), ACCENT).clicked() { self.toggle_mix(); }
            if icons::button(ui, Glyph::SkipNext, "Seek to end", vec2(33.,32.), C::TRANSPARENT).clicked() {
                self.seek(self.p.length()); self.view = (self.cursor - 3.).max(0.);
            }
            ui.label(RichText::new(time(self.cursor)).monospace().size(16.).color(TEXT));
            label(ui, &format!("/ {}", time(self.p.length())));
            ui.separator();
            let recording = self.rec.as_ref().map(|r| r.started.elapsed().as_secs());
            if ui.button(RichText::new(recording.map_or("● Rec".into(), |s| format!("■ {s}s"))).color(CORAL))
                .on_hover_text("Record the default input").clicked() { self.record(); }
            ui.toggle_value(&mut self.repeat, "Loop").on_hover_text("Repeat the marked range");
            if show_volume {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(17.), Sense::hover());
                    icons::draw(ui.painter(), r, Glyph::Volume, DIM);
                    ui.spacing_mut().slider_width = 82.;
                    self.volume_ui(ui);
                });
            }
        });
    }
    fn mixer_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Mixer").strong().size(17.));
            label(ui, "Select a channel to edit its effects");
        });
        ui.separator();
        ui.horizontal_top(|ui| {
            BoxFrame::new().fill(FLOOR).corner_radius(8).inner_margin(8).show(ui, |ui| {
                ui.set_width(150.);
                ui.label(RichText::new("Master").color(ACCENT).strong());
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
                        BoxFrame::new()
                            .fill(if self.track == Some(t) { SURFACE } else { FLOOR })
                            .corner_radius(8).inner_margin(8)
                            .show(ui, |ui| {
                                ui.set_width(157.);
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
                            });
                    });
                }
                if self.p.tracks.is_empty() {
                    label(ui, "Channels appear here as you add tracks.")
                }
            });
        });
    }
}
