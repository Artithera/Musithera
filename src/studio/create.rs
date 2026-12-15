use super::{panels::*, *};
use egui::{Color32 as C, Frame as Card, *};

const SURFACE: C = C::from_rgb(24, 24, 27);
const FLOOR: C = C::from_rgb(10, 10, 12);
const BORDER: C = C::from_rgb(43, 43, 47);
const ACCENT: C = C::from_rgb(233, 89, 139);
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
    playing: Option<usize>,
    position: f64,
    settings: bool,
    pub(super) manual: bool,
    scroll_top: bool,
}
impl CreateView {
    pub(super) fn select_new_take(&mut self, i: usize) {
        self.details = Some(i);
        if self.playing.is_none() {
            self.playing = Some(i);
            self.position = 0.;
        }
    }
    pub(super) fn preview_finished(&mut self) {
        self.position = 0.;
    }
    pub(super) fn clear_details(&mut self) {
        self.details = None;
        self.playing = None;
        self.position = 0.;
    }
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
fn pill(ui: &mut Ui, text: &str, active: bool) -> bool {
    ui.add(
        Button::new(
            RichText::new(text)
                .size(13.)
                .color(if active { TEXT } else { DIM }),
        )
        .fill(if active {
            C::from_rgb(49, 43, 49)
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
        self.create.clear_details();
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
        self.create.settings = matches!(action, "Reuse" | "Remix" | "Repaint");
        self.create.manual = self.create.settings;
        if action == "Refine" {
            self.p.draft.mode = "text2music".into();
            self.p.draft.input = None;
            self.p.draft.marked = None;
            self.p.draft.prompt.clear();
            self.p.draft.title.clear();
        }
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
            self.create.art = artwork::textures(ctx);
        }
        TopBottomPanel::bottom("creation-player")
            .frame(Card::new().fill(SURFACE).inner_margin(Margin::symmetric(14, 9)))
            .show(ctx, |ui| self.player_ui(ui));
        SidePanel::left("creation-composer")
            .default_width(285.)
            .width_range(255.0..=355.0)
            .resizable(true)
            .frame(Card::new().fill(SURFACE).inner_margin(14))
            .show(ctx, |ui| {
                TopBottomPanel::bottom("creation-submit")
                    .frame(Card::new().fill(SURFACE).inner_margin(Margin::symmetric(0, 8)))
                    .show_inside(ui, |ui| self.generate_button(ui));
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Create").size(19.).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Clear").clicked() {
                            self.p.draft = Recipe::default();
                            self.create.settings = false;
                            self.create.manual = false;
                        }
                    });
                });
                ui.separator();
                let mut scroll = ScrollArea::vertical()
                    .id_salt("composer-scroll").auto_shrink([false, false]);
                if std::mem::take(&mut self.create.scroll_top) {
                    scroll = scroll.vertical_scroll_offset(0.);
                }
                scroll.show(ui, |ui| self.composer(ui));
            });
        if let Some(i) = self.create.details.filter(|&i| self.p.assets.get(i).is_some_and(|a| a.recipe.is_some())) {
            SidePanel::right("creation-details")
                .default_width(244.)
                .width_range(220.0..=310.0)
                .resizable(true)
                .frame(Card::new().fill(SURFACE).inner_margin(14))
                .show(ctx, |ui| self.take_details(ui, i));
        }
        CentralPanel::default()
            .frame(Card::new().fill(FLOOR).inner_margin(14))
            .show(ctx, |ui| {
                let count = self.p.assets.iter().filter(|a| a.recipe.is_some()).count();
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Your music").size(21.).strong());
                    label(ui, &format!("{count} tracks"));
                });
                ui.horizontal_wrapped(|ui| {
                    if pill(ui, "All songs", !self.create.favorites) {
                        self.create.favorites = false;
                    }
                    if pill(ui, "Favorites", self.create.favorites) {
                        self.create.favorites = true;
                    }
                    ui.add(TextEdit::singleline(&mut self.create.query)
                        .desired_width(160.).hint_text("Search music…"));
                });
                ui.separator();
                if let Some(job) = &self.job
                    && job.generating
                {
                    ui.horizontal_wrapped(|ui| {
                        ui.spinner();
                        ui.colored_label(ACCENT, &self.status);
                        label(ui, &format!("{} s", job.started.elapsed().as_secs()));
                    });
                }
                let mut scroll = ScrollArea::vertical().id_salt("music-library").auto_shrink([false, false]);
                if std::mem::take(&mut self.create.reveal) {
                    scroll = scroll.vertical_scroll_offset(0.);
                }
                scroll.show(ui, |ui| self.history_ui(ui, count));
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
    fn submit_creation(&mut self) {
        if self.busy() {
            return;
        }
        if !self.ready {
            self.create.engine = true;
        } else if self.p.draft.prompt.trim().is_empty() {
            self.create.focus = true;
            self.fail("Enter a description to generate audio");
        } else {
            self.generate();
        }
    }
    fn generate_button(&mut self, ui: &mut Ui) {
        if let Some(job) = &self.job
            && job.generating
        {
            if ui.add_sized([ui.available_width(), 42.], Button::new("Cancel generation")).clicked() {
                job.stop.store(true, Relaxed);
            }
            return;
        }
        let r = &self.p.draft;
        let title = if !self.ready {
            "Set up engine".to_owned()
        } else {
            if !self.create.manual { "Create song".to_owned() } else { match r.mode.as_str() {
                "cover" => format!("Remix · {} take(s)", r.takes),
                "repaint" => format!("Repaint · {} take(s)", r.takes),
                _ => format!("Create {} {}", r.takes, if r.takes == 1 { "song" } else { "songs" }),
            }}
        };
        ui.add_enabled_ui(!self.busy(), |ui| {
            if ui.add_sized([ui.available_width(), 43.],
                Button::new(RichText::new(title).strong().color(C::WHITE))
                    .fill(ACCENT).corner_radius(8)).clicked()
            {
                self.submit_creation();
            }
        });
    }
    fn composer(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(!self.create.manual, "AI creation").clicked() {
                self.create.manual = false;
                self.p.draft.mode = "text2music".into();
                self.create.settings = false;
            }
            if ui.selectable_label(self.create.manual, "Advanced").clicked() {
                self.create.manual = true;
                self.create.settings = true;
            }
        });
        if !self.create.manual {
            ui.add_space(12.);
            let parent = self.p.draft.parent.as_ref().and_then(|id| self.p.assets.iter().find(|a| &a.id == id));
            if let Some(a) = parent {
                ui.label(RichText::new("Continue creating").size(19.).strong());
                ui.colored_label(DIM, format!("Based on {}", short(&a.name, 40)));
                if let Some(r) = &a.recipe {
                    if !r.request.is_empty() {
                        label(ui, "PREVIOUS REQUEST");
                        ui.label(short(&r.request, 180));
                    }
                    ui.colored_label(ACCENT, "Tell the AI what to change next.");
                }
                if ui.small_button("Start a new song").clicked() {
                    self.p.draft = Recipe::default();
                }
            } else {
                ui.label(RichText::new("What do you want to hear?").size(22.).strong());
            }
            ui.colored_label(DIM, "Describe a song in your own words. The local AI plans the music and generates it for you.");
            let response = ui.add(TextEdit::multiline(&mut self.p.draft.prompt)
                .id_salt("conversation-prompt")
                .desired_width(f32::INFINITY).desired_rows(7)
                .char_limit(4000).margin(10)
                .hint_text(if self.p.draft.parent.is_some() { "Make it more energetic, add a guitar solo, change the mood…" } else { "Make a nostalgic electronic song with a warm melody and a powerful ending…" }));
            if std::mem::take(&mut self.create.focus) {
                response.request_focus();
            }
            let submit = response.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
            if self.p.draft.input.is_some() {
                self.source_ui(ui);
            }
            self.audio_picker(ui);
            if !self.root.join("checkpoints/acestep-5Hz-lm-0.6B/config.json").is_file() {
                ui.colored_label(CORAL, "Install the ACE Step 0.6B language model to use AI creation, or switch to Advanced for direct generation.");
            }
            if submit { self.submit_creation(); }
            return;
        }
        let r = &mut self.p.draft;
        ui.horizontal_wrapped(|ui| {
            for mode in ["text2music", "cover", "repaint"] {
                if pill(ui, mode_name(mode), r.mode == mode) {
                    r.mode = mode.into();
                }
            }
        });
        ui.add_space(6.);
        label(ui, "STYLE OF MUSIC");
        let response = ui.add(
            TextEdit::multiline(&mut r.prompt)
                .id_salt("main prompt")
                .desired_rows(5)
                .desired_width(f32::INFINITY)
                .hint_text(match r.mode.as_str() {
                    "cover" => "Describe how to transform the song…",
                    "repaint" => "Describe the change to the passage…",
                    _ => "Genre, instruments, mood, energy…",
                })
                .char_limit(4000)
                .margin(8),
        );
        if std::mem::take(&mut self.create.focus) {
            response.request_focus();
        }
        let submit = response.has_focus()
            && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        ui.horizontal_wrapped(|ui| {
            for (title, prompt) in STARTERS {
                if ui.small_button(title).on_hover_text(prompt).clicked() {
                    if !r.prompt.trim().is_empty() {
                        r.prompt.push_str(", ");
                    }
                    r.prompt.push_str(prompt);
                }
            }
        });
        ui.add_space(8.);
        label(ui, "TITLE");
        ui.add(TextEdit::singleline(&mut r.title).desired_width(f32::INFINITY)
            .char_limit(80).hint_text("Optional song title"));
        ui.checkbox(&mut r.instrumental, "Instrumental");
        if !r.instrumental {
            label(ui, "LYRICS");
            ui.add(TextEdit::multiline(&mut r.lyrics)
                .desired_width(f32::INFINITY).desired_rows(6)
                .margin(8).char_limit(12000)
                .hint_text("[Verse]\nWrite or paste your lyrics…"));
            label(ui, "VOCAL LANGUAGE");
            ui.add(TextEdit::singleline(&mut r.language).desired_width(f32::INFINITY).char_limit(12));
        }
        ui.separator();
        label(ui, "AUDIO INPUT");
        if r.input.is_some() {
            self.source_ui(ui);
        } else if r.mode != "text2music" {
            ui.colored_label(CORAL, "Choose a source audio file.");
        }
        self.audio_picker(ui);
        let r = &mut self.p.draft;
        ui.separator();
        if r.mode == "text2music" {
            label(ui, "DURATION");
            ui.add(Slider::new(&mut r.duration, 10..=240).suffix(" s"));
        }
        ui.horizontal_wrapped(|ui| {
            label(ui, "TAKES");
            for n in 1..=4 {
                ui.selectable_value(&mut r.takes, n, n.to_string());
            }
        });
        ui.toggle_value(&mut self.create.settings, "Advanced settings");
        if self.create.settings {
            settings(ui, r);
        }
        if submit {
            self.submit_creation();
        }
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
                ui.horizontal_wrapped(|ui| {
                    label(
                        ui,
                        if reference {
                            "Style reference"
                        } else {
                            "Source"
                        },
                    );
                    ui.label(short(&name, 25));
                    label(ui, &format!("{:.1} s", c.len));
                });
                ui.horizontal_wrapped(|ui| {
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
                    ui.horizontal_wrapped(|ui| {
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
        if count == 0 {
            ui.add_space(18.);
            ui.label(RichText::new("Your library is empty").size(18.).strong());
            ui.colored_label(DIM, "Describe your first song in the Create panel. Generated takes will appear here.");
            if recovery_file().is_file()
                && ui.add_enabled(!self.busy(), Button::new("Recover last session")).clicked()
                && self.switch_ok()
            {
                self.load(recovery_file(), true);
            }
            return;
        }
        let query = self.create.query.trim().to_lowercase();
        let mut number = count;
        let mut found = false;
        for i in (0..self.p.assets.len()).rev() {
            let a = &self.p.assets[i];
            let Some(r) = &a.recipe else { continue };
            let n = number;
            number -= 1;
            if self.create.favorites && !a.favorite {
                continue;
            }
            if !query.is_empty()
                && !a.name.to_lowercase().contains(&query)
                && !r.prompt.to_lowercase().contains(&query)
                && !r.seed.to_string().contains(&query)
                && !mode_name(&r.mode).to_lowercase().contains(&query)
            {
                continue;
            }
            found = true;
            ui.push_id(("song", i), |ui| self.take_row(ui, i, n));
        }
        if !found {
            ui.colored_label(DIM, "No matching songs.");
        }
    }
    fn cover_art(&self, ui: &mut Ui, i: usize, side: f32) -> Response {
        let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::click());
        let art = self.p.assets[i].id.bytes().fold(0usize, |acc, b| acc.wrapping_add(b as usize)) % 4;
        let id = self.create.art[1 + art].id();
        // Crop the landscape texture to a square rather than stretching it.
        ui.painter().image(id, rect, Rect::from_min_max(pos2(0.195, 0.), pos2(0.805, 1.)), C::WHITE);
        response.on_hover_cursor(CursorIcon::PointingHand)
    }
    fn take_row(&mut self, ui: &mut Ui, i: usize, n: usize) {
        let a = &self.p.assets[i];
        let r = a.recipe.as_ref().unwrap();
        let title = short(&a.name, 48);
        let prompt = short(&r.prompt, 110);
        let duration = time(a.duration());
        let mode = mode_name(&r.mode);
        let selected = self.create.details == Some(i);
        let active = self.create.playing == Some(i);
        let playing = active && self.preview.as_ref().is_some_and(|(_, _, _, id)| *id == a.id);
        Card::new()
            .fill(if selected { SURFACE } else { FLOOR })
            .stroke(Stroke::new(1_f32, if selected { BORDER } else { C::TRANSPARENT }))
            .corner_radius(6)
            .inner_margin(8)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let cover = self.cover_art(ui, i, 52.);
                    ui.painter().circle_filled(cover.rect.center(), 13., C::from_black_alpha(150));
                    ui.painter().text(cover.rect.center(), Align2::CENTER_CENTER,
                        if playing { "Ⅱ" } else { "▶" }, FontId::proportional(14.), C::WHITE);
                    if cover.clicked() {
                        self.toggle_take(i);
                    }
                    ui.vertical(|ui| {
                        let width = ui.available_width().max(1.);
                        ui.horizontal(|ui| {
                            if ui.add_sized([ (width - 65.).max(1.), 20. ],
                                Label::new(RichText::new(&title).strong().color(if active { ACCENT } else { TEXT }))
                                    .truncate().sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand).clicked()
                            {
                                self.create.select_new_take(i);
                            }
                            label(ui, &duration[..5]);
                        });
                        ui.add(Label::new(RichText::new(&prompt).size(12.).color(DIM)).truncate());
                        ui.horizontal_wrapped(|ui| {
                            label(ui, &format!("#{n:02} · {mode}"));
                            self.favorite_button(ui, i);
                            if ui.small_button("Remix").clicked() {
                                self.reuse(i, "Remix");
                            }
                            if ui.small_button("Refine").clicked() {
                                self.reuse(i, "Refine");
                            }
                            ui.menu_button("More", |ui| self.take_menu(ui, i));
                        });
                    });
                });
            });
    }
    fn favorite_button(&mut self, ui: &mut Ui, i: usize) {
        let favorite = &mut self.p.assets[i].favorite;
        if ui.small_button(RichText::new(if *favorite { "★" } else { "☆" })
            .color(if *favorite { ACCENT } else { DIM })).on_hover_text("Favorite").clicked()
        {
            *favorite = !*favorite;
        }
    }
    fn take_menu(&mut self, ui: &mut Ui, i: usize) {
        for (label, action) in [
            ("Reuse prompt and seed", "Reuse"),
            ("Use as style reference", "Reference"),
            ("Remix song", "Remix"),
            ("Repaint a passage", "Repaint"),
        ] {
            if ui.button(label).clicked() {
                self.reuse(i, action);
                ui.close_menu();
            }
        }
        if ui.button("Add to editor").clicked() {
            self.edit_take(i);
            ui.close_menu();
        }
        if ui.add_enabled(!self.busy(), Button::new("Export WAV…")).clicked() {
            self.download(i);
            ui.close_menu();
        }
    }
    fn take_details(&mut self, ui: &mut Ui, i: usize) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Song details").size(16.).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("×").on_hover_text("Close details").clicked() {
                    self.create.details = None;
                }
            });
        });
        ui.separator();
        ScrollArea::vertical().id_salt("song-details-scroll").auto_shrink([false, false]).show(ui, |ui| {
            let side = ui.available_width().max(1.);
            if self.cover_art(ui, i, side).clicked() {
                self.toggle_take(i);
            }
            let a = &self.p.assets[i];
            let title = a.name.clone();
            let r = a.recipe.as_ref().unwrap().clone();
            let duration = a.duration();
            ui.label(RichText::new(title).size(19.).strong());
            label(ui, &format!("ACE Step 1.5 · {} · {}", mode_name(&r.mode), time(duration)));
            ui.horizontal_wrapped(|ui| {
                if ui.button("Play / pause").clicked() {
                    self.toggle_take(i);
                }
                self.favorite_button(ui, i);
                ui.menu_button("More", |ui| self.take_menu(ui, i));
            });
            ui.horizontal_wrapped(|ui| {
                if ui.button("Remix").clicked() { self.reuse(i, "Remix"); }
                if ui.button("Refine").clicked() { self.reuse(i, "Refine"); }
            });
            if ui.add_sized([ui.available_width(), 34.],
                Button::new(RichText::new("Open in editor").color(ACCENT))).clicked()
            {
                self.edit_take(i);
            }
            ui.separator();
            if !r.request.is_empty() {
                label(ui, "YOUR REQUEST");
                ui.label(&r.request);
                ui.separator();
            }
            label(ui, "STYLE OF MUSIC");
            ui.label(&r.prompt);
            ui.separator();
            label(ui, "GENERATION SETTINGS");
            ui.label(format!("{} BPM · {} steps", r.bpm, r.steps));
            ui.label(format!("Seed {} · Shift {}", r.seed, r.shift));
            if !r.timesignature.is_empty() { ui.label(format!("Time signature: {}", r.timesignature)); }
            if !r.key.is_empty() { ui.label(format!("Key: {}", r.key)); }
            if !r.instrumental {
                ui.separator();
                label(ui, "LYRICS");
                ui.label(&r.lyrics);
            }
            if let Some(input) = &r.input {
                ui.separator();
                label(ui, "SOURCE AUDIO");
                if let Ok(c) = input.resolve(&self.p.assets) {
                    ui.label(&self.p.assets[c.asset].name);
                } else {
                    ui.colored_label(CORAL, "Source unavailable");
                }
            }
            if let Some(range) = r.marked {
                ui.label(format!("Repainted {:.2}–{:.2} s", range[0], range[1]));
            }
            if let Some(parent) = &r.parent
                && let Some(a) = self.p.assets.iter().find(|a| &a.id == parent)
            {
                label(ui, "DERIVED FROM");
                ui.label(&a.name);
            }
        });
    }
    fn play_take(&mut self, i: usize, position: f64) {
        let Some(a) = self.p.assets.get(i).filter(|a| a.recipe.is_some()).cloned() else { return };
        let position = position.clamp(0., (a.duration() - 0.001).max(0.));
        self.create.playing = Some(i);
        self.create.position = position;
        self.listen(a, position);
    }
    fn toggle_take(&mut self, i: usize) {
        self.create.details = Some(i);
        if self.create.playing == Some(i) {
            if let Some((b, _, _, id)) = &self.preview
                && *id == self.p.assets[i].id
            {
                self.create.position = b.position();
                self.preview = None;
                return;
            }
            self.play_take(i, self.create.position);
        } else {
            self.play_take(i, 0.);
        }
    }
    pub(super) fn toggle_creation_player(&mut self) {
        if let Some(i) = self.create.playing.or(self.create.details)
            .filter(|&i| self.p.assets.get(i).is_some_and(|a| a.recipe.is_some()))
        {
            self.toggle_take(i);
        } else if let Some(i) = self.p.assets.iter().rposition(|a| a.recipe.is_some()) {
            self.toggle_take(i);
        }
    }
    fn player_ui(&mut self, ui: &mut Ui) {
        if let Some((b, _, name, id)) = &self.preview
            && !self.create.playing.and_then(|i| self.p.assets.get(i)).is_some_and(|a| &a.id == id)
        {
            let description = format!("Source preview · {} · {}", short(name, 35), time(b.position()));
            ui.horizontal(|ui| {
                ui.label(description);
                if ui.button("Stop").clicked() {
                    self.preview = None;
                }
                self.volume_ui(ui);
            });
            return;
        }
        let Some(i) = self.create.playing.filter(|&i| self.p.assets.get(i).is_some_and(|a| a.recipe.is_some())) else {
            ui.horizontal(|ui| {
                ui.colored_label(DIM, "Nothing playing");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.volume_ui(ui);
                    label(ui, "Local playback");
                });
            });
            return;
        };
        let a = &self.p.assets[i];
        let title = short(&a.name, 30);
        let duration = a.duration();
        let live = self.preview.as_ref().filter(|(_, _, _, id)| *id == a.id);
        let playing = live.is_some();
        let position = live.map_or(self.create.position, |(b, ..)| b.position()).clamp(0., duration);
        ui.horizontal(|ui| {
            if self.cover_art(ui, i, 38.).clicked() {
                self.create.details = Some(i);
            }
            ui.allocate_ui_with_layout(vec2(185., 35.), Layout::top_down(Align::Min), |ui| {
                ui.add(Label::new(RichText::new(title).strong()).truncate());
                label(ui, "ACE Step 1.5");
            });
            self.favorite_button(ui, i);
            if ui.button("|◀").on_hover_text("Previous song").clicked()
                && let Some(j) = ((i + 1)..self.p.assets.len()).find(|&j| self.p.assets[j].recipe.is_some())
            {
                self.play_take(j, 0.);
            }
            if ui.add_sized([40., 32.], Button::new(if playing { "Ⅱ" } else { "▶" }).fill(ACCENT)).clicked() {
                self.toggle_take(i);
            }
            if ui.button("▶|").on_hover_text("Next song").clicked()
                && let Some(j) = (0..i).rev().find(|&j| self.p.assets[j].recipe.is_some())
            {
                self.play_take(j, 0.);
            }
            label(ui, &time(position)[..5]);
            let width = (ui.available_width() - 265.).max(35.);
            let (rect, seek) = ui.allocate_exact_size(vec2(width, 24.), Sense::click());
            let track = Rect::from_center_size(rect.center(), vec2(width, 4.));
            ui.painter().rect_filled(track, 2., BORDER);
            let progress = (position / duration).clamp(0., 1.) as f32;
            let end = track.left() + width * progress;
            ui.painter().rect_filled(Rect::from_min_max(track.min, pos2(end, track.bottom())), 2., ACCENT);
            ui.painter().circle_filled(pos2(end, track.center().y), 5., ACCENT);
            if seek.on_hover_cursor(CursorIcon::PointingHand).clicked()
                && let Some(pt) = ui.input(|inp| inp.pointer.interact_pos())
            {
                let pos = ((pt.x - track.left()) / width).clamp(0., 0.999) as f64 * duration;
                if playing {
                    self.play_take(i, pos);
                } else {
                    self.create.position = pos;
                }
            }
            label(ui, &time(duration)[..5]);
            if ui.small_button("Details").clicked() {
                self.create.details = Some(i);
            }
            self.volume_ui(ui);
        });
    }
}
