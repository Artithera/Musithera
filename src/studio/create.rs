use super::{panels::*, *};
use egui::{Color32 as C, Frame as Card, *};
use super::icons::{self, Glyph};
use super::music::{self, Action};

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
    art_loading: Option<mpsc::Receiver<Vec<ColorImage>>>,
    warmed_root: Option<PathBuf>,
    focus: bool,
    details: Option<usize>,
    playing: Option<usize>,
    position: f64,
    settings: bool,
    advanced_open: bool,
    songs: bool,
    hide_chat_panel: bool,
    pub(super) manual: bool,
    scroll_top: bool,

}

impl CreateView {
    pub(super) fn scroll_to_latest(&mut self) {
        self.scroll_top = true;
    }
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
            art_loading: self.art_loading.take(),
            warmed_root: self.warmed_root.take(),
            scroll_top: true,
            ..Default::default()
        }
    }
}
fn asset_extension_prompt(asset: &Asset) -> String {
    asset.recipe.as_ref().and_then(Recipe::style_caption)
        .map(str::to_owned)
        .unwrap_or_else(|| "Natural musical continuation preserving the established sound and progression.".into())
}

fn mode_name(mode: &str) -> &'static str {
    match mode {
        "cover" => "Remix",
        "repaint" => "Repaint",
        "extend" => "Extend",
        "lego" => "Generate instrument",
        "extract" => "Extract stem",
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
            SELECTED
        } else {
            C::TRANSPARENT
        })
        .corner_radius(14)
        .min_size(vec2(0., 29.)),
    )
    .clicked()
}
// Legacy lineage regression coverage.
#[cfg(test)]
fn lineage(assets: &[Asset], mut i: usize) -> Vec<usize> {
    let mut chain = Vec::new();
    while let Some(asset) = assets.get(i) {
        if asset.recipe.is_none() { break; }
        chain.push(i);
        let Some(parent) = asset.recipe.as_ref().and_then(|r| r.parent.as_ref()) else { break; };
        // Restrict to earlier takes, including for malformed or self-referential projects.
        let Some(previous) = assets[..i].iter().rposition(|a| a.recipe.is_some() && &a.id == parent) else { break; };
        i = previous;
    }
    chain.reverse();
    chain
}
pub(super) fn centered(ui: &mut Ui, max: f32, content: impl FnOnce(&mut Ui)) {
    let width = ui.available_width().min(max).max(1.);
    let pad = ((ui.available_width() - width) * 0.5).max(0.);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        ui.add_space(pad);
        ui.allocate_ui_with_layout(vec2(width, 0.), Layout::top_down(Align::Min), |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = vec2(8., 9.);
            content(ui);
        });
    });
}
// Measure and wrap before positioning; a right-to-left child can otherwise
// expand its own width and push the beginning of a long message off-screen.
fn request_bubble(ui: &mut Ui, text: &str) -> Option<Rect> {
    if text.trim().is_empty() { return None; }
    let width = ui.available_width().max(1.);
    let limit = (width * 0.82).max(1.);
    let padding = 12_f32.min((limit - 1.).max(0.) / 2.);
    let galley = ui.fonts(|fonts| fonts.layout(
        text.to_owned(), FontId::proportional(15.), TEXT, (limit - 2. * padding).max(1.),
    ));
    let size = vec2((galley.size().x + 2. * padding).min(limit), galley.size().y + 24.);
    let (row, _) = ui.allocate_exact_size(vec2(width, size.y), Sense::hover());
    let bubble = Rect::from_min_size(pos2(row.right() - size.x, row.top()), size);
    let painter = ui.painter().with_clip_rect(bubble.intersect(ui.clip_rect()));
    painter.rect_filled(bubble, 8., SELECTED);
    painter.galley(bubble.min + vec2(padding, 12.), galley, TEXT);
    Some(bubble)
}

fn nav_button(ui: &mut Ui, glyph: Glyph, text: &str, active: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 38.), Sense::click());
    let painter = ui.painter_at(rect);
    if active || response.hovered() {
        painter.rect_filled(rect, 6., if active { SELECTED } else { SURFACE });
    }
    let ink = if active || response.hovered() { TEXT } else { DIM };
    icons::draw(&painter, Rect::from_center_size(rect.left_center() + vec2(17., 0.), Vec2::splat(19.)), glyph, ink);
    painter.text(rect.left_center() + vec2(36., 0.), Align2::LEFT_CENTER, text, FontId::proportional(14.), ink);
    ui.is_enabled() && response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn message_heading(ui: &mut Ui, assistant: bool, stamp: u64) {
    let direction = if assistant { Layout::left_to_right(Align::Center) } else { Layout::right_to_left(Align::Center) };
    ui.with_layout(direction, |ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(31.), Sense::hover());
        ui.painter().rect_filled(r, 7, if assistant { ACCENT } else { ELEVATED });
        icons::draw(ui.painter(), r.shrink(6.), if assistant { Glyph::Wave } else { Glyph::User }, C::WHITE);
        ui.label(RichText::new(if assistant { "Musithera" } else { "You" }).strong().color(TEXT));
        if stamp > 0 { label(ui, &super::home::age(stamp)); }
    });
}

fn info_card() -> Card {
    Card::new().fill(SURFACE).stroke(Stroke::new(1_f32, BORDER)).corner_radius(8).inner_margin(12)
}

fn settings(ui: &mut Ui, r: &mut Recipe) {
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        label(ui, "Tempo");
        ui.checkbox(&mut r.auto_bpm, "Auto tempo");
        ui.add_enabled(!r.auto_bpm, DragValue::new(&mut r.bpm).range(30..=300).suffix(" BPM"));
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
        let max_seed = 2147483647_u32.saturating_sub(r.takes.saturating_sub(1));
        ui.add_enabled(
            !r.random,
            DragValue::new(&mut r.seed)
                .range(0..=max_seed)
                .prefix("Seed  "),
        );
        ui.add(DragValue::new(&mut r.steps).range(1..=20).prefix("Guide steps  "));
        if matches!(r.mode.as_str(), "lego" | "extract") {
            label(ui, "Stem quality");
            ui.selectable_value(&mut r.stem_mode, "fast".into(), "Fast");
            ui.selectable_value(&mut r.stem_mode, "quality".into(), "Quality");
        }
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
    pub(super) fn navigate(&mut self, target: Destination) {
        if self.rec.is_some() { return; }
        match target {
            Destination::Home => {
                self.workspace(false);
                self.home = true;
                self.create.songs = false;
            }
            Destination::Chat(index) => {
                self.workspace(false);
                self.create.songs = false;
                let index = index.or_else(|| if self.p.active_chat.is_none() {
                    self.p.last_chat.filter(|&i| i < self.p.conversations.len())
                } else { None });
                if !self.busy() && let Some(i) = index {
                    let changed = self.p.active_chat != Some(i);
                    self.p.select_chat(i);
                    if changed { self.mark_changed(); }
                    self.create.manual = self.p.draft_manual;
                }
            }
            Destination::Song(i) => {
                self.workspace(false);
                self.create.songs = true;
                if self.p.assets.get(i).is_some_and(|asset| asset.recipe.is_some()) {
                    self.create.select_new_take(i);
                    self.create.reveal = true;
                }
            }
            Destination::SongAction(i, action) => {
                if !self.p.assets.get(i).is_some_and(|a| a.recipe.is_some()) { return; }
                self.navigate(Destination::Song(i));
                self.apply_music_action(i, action);
                if matches!(action, Action::Favorite | Action::OpenEditor | Action::Reuse |
                    Action::Reference | Action::Remix | Action::Refine | Action::Repaint | Action::Extend) {
                    self.mark_changed();
                }
            }
            Destination::Editor => self.workspace(true),
        }
    }

    pub(super) fn catalog_entries(&self) -> Vec<storage::Entry> {
        let mut entries = self.projects.clone();
        let old = entries.iter().position(|entry| entry.id == self.managed_id);
        let modified = old.map_or(0, |i| entries[i].modified);
        let current = storage::Entry::from_project(self.managed_id.clone(), &self.p, modified);
        if let Some(i) = old { entries[i] = current; } else { entries.push(current); }
        entries
    }

    pub(super) fn workspace(&mut self, editor: bool) {
        if self.rec.is_some() { return; }
        self.home = false;
        if self.editor == editor { return; }
        // Audio transport is application state, not workspace state.
        self.editor = editor;
        self.create.engine = false;
        self.create.advanced_open = false;
        self.create.details = None;
        self.grip = None;
        self.note_start = None;
    }
    pub(super) fn attach(&mut self, i: usize) {
        let c = Clip::whole(i, self.p.assets[i].duration());
        self.attach_clip(c);
    }
    pub(super) fn attach_for_mode(&mut self, index: usize, mode: &'static str) {
        let Some(asset) = self.p.assets.get(index) else { return; };
        let source_caption = asset.recipe.as_ref().and_then(Recipe::style_caption).map(str::to_owned);
        if mode != "text2music" && let Err(error) = engine::validate_source_duration(mode, asset.duration()) {
            self.fail(error.to_string());
            return;
        }
        if mode == "cover" && self.p.draft.mode != "cover" {
            self.p.draft.strength = 0.5;
        }
        if mode != "text2music" { self.p.draft.stem_generation = false; }
        if mode == "lego" && self.p.draft.stem_track.is_none() {
            self.p.draft.stem_track = Some("drums".into());
        }
        if mode == "extract" && self.p.draft.stem_track.is_none() {
            self.p.draft.stem_track = Some("vocals".into());
        }
        self.p.draft.mode = mode.into();
        self.attach(index);
        if mode == "lego" {
            self.p.draft.prompt = source_caption.filter(|caption| !caption.trim().is_empty())
                .unwrap_or_else(|| "Generate a distinct, musically useful instrument performance that complements the source arrangement and follows its timing, groove, harmony and section changes.".into());
            self.p.draft.stem_steps = self.p.draft.stem_steps.max(32);
        } else if mode == "extract" {
            self.p.draft.prompt = "Extract a clean, isolated instrument performance with minimal bleed from other instruments.".into();
            self.p.draft.stem_steps = self.p.draft.stem_steps.max(32);
        }
        if mode == "extend" {
            self.p.draft.duration = 30;
            self.p.draft.extend_beginning = false;
            self.p.draft.title.clear();
            self.p.draft.lyrics.clear();
            if self.p.draft.prompt.trim().is_empty() {
                self.p.draft.prompt = asset_extension_prompt(&self.p.assets[index]);
            }
        }
        self.create.focus = true;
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
        if self.busy() {
            self.fail("Finish the current task before changing the creation draft");
            return;
        }
        if self.rec.is_some() { return; }
        if action == "Extend" && let Err(error) = engine::validate_source_duration("extend", self.p.assets[i].duration()) {
            self.fail(error.to_string());
            return;
        }
        self.workspace(false);
        if let Some(index) = self.p.conversations.iter().rposition(|chat| chat.turns.iter().any(|turn| turn.takes.contains(&i))) {
            if self.p.active_chat != Some(index) { self.p.select_chat(index); }
        } else {
            let index = self.p.new_chat();
            let asset = &self.p.assets[i];
            if let Some(recipe) = &asset.recipe {
                self.p.conversations[index].turns.push(ChatTurn {
                    request: if recipe.request.is_empty() { recipe.prompt.clone() } else { recipe.request.clone() },
                    takes: vec![i], ..Default::default()
                });
            }
            self.p.conversations[index].name = asset.name.clone();
        }
        let a = &self.p.assets[i];
        let source_recipe = a.recipe.clone();
        let source_was_remix = a.recipe.as_ref().is_some_and(|recipe| recipe.mode == "cover");
        let mut r = a.recipe.clone().unwrap_or_default();
        if let Some(rendered) = r.rendered.take() {
            r.auto_bpm = rendered.bpm.is_none();
        }
        r.parent = Some(a.id.clone());
        r.random = action != "Reuse";
        self.p.draft = r;
        match action {
            "Remix" | "Repaint" | "Reference" | "Extend" | "Lego" | "Extract" => {
                self.p.draft.mode = match action {
                    "Remix" => "cover",
                    "Repaint" => "repaint",
                    "Extend" => "extend",
                    "Lego" => "lego",
                    "Extract" => "extract",
                    _ => "text2music",
                }
                .into();
                if action == "Lego" { self.p.draft.stem_generation = false; }
                if action == "Extract" { self.p.draft.stem_generation = false; }
                if action == "Remix" && !source_was_remix {
                    self.p.draft.strength = 0.5;
                }
                self.attach(i);
            }
            _ => {}
        }
        self.create.focus = true;
        self.create.scroll_top = true;
        self.create.settings = matches!(action, "Reuse" | "Repaint" | "Lego" | "Extract");
        self.create.manual = self.create.settings;
        self.p.draft_manual = self.create.manual;
        self.create.advanced_open = self.create.manual;
        self.create.songs = false;
        if action == "Lego" {
            self.p.draft.stem_track = Some(self.p.assets[i].recipe.as_ref()
                .and_then(|r| r.stem_track.clone()).unwrap_or_else(|| "drums".into()));
            self.p.draft.prompt = "Generate a distinct instrument performance that complements the full arrangement, follows its timing and groove, and remains an independent stem.".into();
            self.p.draft.stem_steps = self.p.draft.stem_steps.max(32);
            self.p.draft.instrumental = self.p.draft.stem_track.as_deref() != Some("vocals")
                && self.p.draft.stem_track.as_deref() != Some("backing_vocals");
            self.p.draft.lyrics = if self.p.draft.instrumental { "[Instrumental]".into() } else { String::new() };
        }
        if action == "Extract" {
            self.p.draft.stem_track = Some("vocals".into());
            self.p.draft.prompt = "Extract a clean vocal stem with minimal backing-track bleed.".into();
            self.p.draft.instrumental = false;
            self.p.draft.lyrics.clear();
            self.p.draft.stem_steps = self.p.draft.stem_steps.max(32);
        }
        if action == "Extend" {
            self.p.draft.duration = 30;
            self.p.draft.extend_beginning = false;
            self.p.draft.title.clear();
            self.p.draft.prompt = asset_extension_prompt(&self.p.assets[i]);
            self.p.draft.lyrics.clear();
            self.create.manual = true;
            self.p.draft_manual = true;
            self.create.advanced_open = true;
        }
        if matches!(action, "Remix" | "Reference" | "Repaint") {
            self.p.draft.prompt.clear();
            self.p.draft.title.clear();
            if action != "Repaint" {
                self.p.draft.auto_bpm = true;
                self.p.draft.key.clear();
                self.p.draft.timesignature.clear();
            }
        }
        if action == "Refine" {
            self.p.draft.mode = "text2music".into();
            self.p.draft.input = None;
            self.p.draft.marked = None;
            self.p.draft.auto_bpm = true;
            self.p.draft.key.clear();
            self.p.draft.timesignature.clear();
            self.p.draft.prompt.clear();
            self.p.draft.title.clear();
        }
        if matches!(action, "Lego" | "Extract")
            && let Some(group) = self.p.assets[i].recipe.as_ref().and_then(|r| r.stem_group.clone())
        {
            let mut arrangement = self.p.clone();
            let target_track = if action == "Lego" {
                self.p.assets[i].recipe.as_ref().and_then(|recipe| recipe.stem_track.clone())
            } else { None };
            let asset_groups: Vec<_> = arrangement.assets.iter().map(|asset| {
                asset.recipe.as_ref().map(|recipe| (recipe.stem_group.clone(), recipe.stem_track.clone()))
            }).collect();
            arrangement.tracks.retain(|lane| lane.clips.iter().any(|clip| {
                asset_groups.get(clip.asset).and_then(Option::as_ref).is_some_and(|(g, track)| {
                    g.as_deref() == Some(group.as_str())
                        && target_track.as_deref().is_none_or(|target| track.as_deref() != Some(target))
                })
            }));
            for track in &mut arrangement.tracks { track.solo = false; }
            arrangement.master = 0.0;
            if arrangement.tracks.is_empty() {
                self.fail("The other stems in this arrangement are unavailable");
                return;
            }
            let mode = if action == "Lego" { "lego" } else { "extract" };
            self.spawn("Preparing the complete stem arrangement as model context", false, false, move |_, _| {
                let dir = tempfile::tempdir()?;
                let path = dir.path().join("arrangement.wav");
                audio::export(&arrangement, &path, None)?;
                let mut asset = Asset::decode(&path, source_recipe)?;
                asset.name = "Stem arrangement reference".into();
                Ok(Output::Attached(asset, mode))
            });
            return;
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
    pub(super) fn prepare_artwork(&mut self, ctx: &Context) {
        if self.create.art.is_empty() {
            if let Some(rx) = &self.create.art_loading {
                match rx.try_recv() {
                    Ok(images) => {
                        self.create.art = images.into_iter().enumerate().map(|(i, image)|
                            ctx.load_texture(format!("studio-art-{i}"), image, TextureOptions::LINEAR)
                        ).collect();
                        self.create.art_loading = None;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => { self.create.art_loading = None; }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            } else {
                let (tx, rx) = mpsc::channel();
                self.create.art_loading = Some(rx);
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let started = Instant::now();
                    let _ = tx.send(artwork::images());
                    engine::record_timing("Compose artwork initialization", started.elapsed());
                    ctx.request_repaint();
                });
            }
        }
    }
    pub(super) fn create_ui_main(&mut self, ctx: &Context) {
        if self.ready && !self.busy() && self.create.warmed_root.as_ref() != Some(&self.root) {
            let root = self.root.clone();
            self.create.warmed_root = Some(root.clone());
            std::thread::spawn(move || engine::warm(&root));
        }
        self.navigation_panel(ctx);
        let chat_sidebar = !self.home && !self.create.songs && !self.create.hide_chat_panel
            && ctx.screen_rect().width() >= 1160.;
        if chat_sidebar {
            SidePanel::right("chat-overview").resizable(true).default_width(274.)
                .width_range(230.0..=340.).frame(Card::new().fill(FLOOR).inner_margin(12))
                .show(ctx, |ui| self.chat_overview(ui));
        }
        if !self.home && self.create.songs
            && let Some(i) = self.create.details.filter(|&i| self.p.assets.get(i).is_some_and(|a| a.recipe.is_some()))
        {
            SidePanel::right("creation-details")
                .default_width(254.)
                .width_range(220.0..=310.0)
                .resizable(true)
                .frame(Card::new().fill(FLOOR).inner_margin(14))
                .show(ctx, |ui| self.take_details(ui, i));
        }
        // Both sidebars must claim their full height before the player claims
        // the bottom edge of the remaining central workspace.
        self.now_playing_panel(ctx);
        CentralPanel::default()
            .frame(Card::new().fill(FLOOR).inner_margin(22))
            .show(ctx, |ui| {
                if self.home { self.home_page(ui); }
                else if self.create.songs {
                    self.songs_page(ui);
                } else {
                    self.compose_page(ui);
                }
            });
        self.settings_window(ctx);
        if self.create.advanced_open && !self.editor {
            let mut open = true;
            let was_busy = self.busy();
            Window::new("Creation settings").open(&mut open)
                .collapsible(false).default_width(470.).max_width(560.)
                .vscroll(true)
                .show(ctx, |ui| {
                        ui.add_enabled_ui(!self.busy(), |ui| {
                        if ui.selectable_label(!self.create.manual, "AI creation").clicked() {
                            self.create.manual = false;
                        }
                        if ui.selectable_label(self.create.manual, "Manual").clicked() {
                            self.create.manual = true;
                            self.create.settings = true;
                        }
                    });
                    if self.create.manual {
                        ui.add_enabled_ui(!self.busy(), |ui| self.manual_composer(ui));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.generate_button(ui));
                    } else {
                        ui.colored_label(DIM, if self.p.draft.mode == "text2music" {
                            "AI creation chooses the musical parameters for you. Select Manual to control them yourself."
                        } else {
                            "The source audio and your prompt guide the transformation. Select Manual for detailed controls."
                        });
                        if self.p.draft.mode != "text2music" && self.p.draft.input.is_some() {
                            ui.add_enabled_ui(!self.busy(), |ui| self.source_ui(ui, true));
                        }
                    }
                });
            self.create.advanced_open = open && (was_busy || !self.busy());
        }
    }
    pub(super) fn new_creation(&mut self) {
        if self.busy() || self.rec.is_some() { return; }
        self.workspace(false);
        self.p.new_chat();
        self.create.manual = false;
        self.create.settings = false;
        self.create.advanced_open = false;
        self.create.songs = false;
        self.create.focus = true;
        self.create.scroll_top = true;
        self.info("Ready");
    }
    pub(super) fn navigation_panel(&mut self, ctx: &Context) {
        let width = if ctx.screen_rect().width() < 1200. { 212. } else { 246. };
        SidePanel::left("creation-navigation").exact_width(width)
            .resizable(false).frame(Card::new().fill(NAV).stroke(Stroke::new(1_f32, BORDER)).inner_margin(14))
            .show(ctx, |ui| self.creation_nav(ui));
    }
    pub(super) fn settings_window(&mut self, ctx: &Context) {
        if self.create.engine {
            let mut open = true;
            Window::new("Settings").open(&mut open).collapsible(false).default_width(400.)
                .vscroll(true).resizable(false).anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(RichText::new("Local playback").strong().size(16.));
                    self.volume_ui(ui);
                    ui.separator();
                    ui.add_enabled_ui(!self.busy(), |ui| self.engine_ui(ui));
                });
            self.create.engine = open;
        }
    }
    fn creation_nav(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(34.), Sense::hover());
            icons::draw(ui.painter(), r, Glyph::Wave, LAVENDER);
            ui.label(RichText::new("Musithera").size(23.).strong());
        });
        ui.add_space(18.);
        ui.add_enabled_ui(self.rec.is_none(), |ui| {
            if nav_button(ui, Glyph::Home, "Home", self.home && !self.editor) { self.navigate(Destination::Home); }
            if nav_button(ui, Glyph::Chat, "Chat", !self.editor && !self.home && !self.create.songs) { self.navigate(Destination::Chat(None)); }
            if nav_button(ui, Glyph::Music, "Songs", !self.editor && !self.home && self.create.songs) { self.navigate(Destination::Song(usize::MAX)); }
            if nav_button(ui, Glyph::Editor, "Editor", self.editor) { self.navigate(Destination::Editor); }
        });
        ui.add_space(9.);
        ui.separator();
        TopBottomPanel::bottom("creation-nav-footer").frame(Card::new().fill(NAV).inner_margin(Margin::symmetric(0, 8)))
            .show_inside(ui, |ui| {
                ui.separator();
                if nav_button(ui, Glyph::Settings, "Settings", self.create.engine) { self.create.engine = true; }
                label(ui, if self.dirty || self.recovery.is_some() || self.save_due { "Saving project…" } else { "All changes saved" });
                ui.add(Label::new(RichText::new(&self.status).size(11.).color(if self.error { CORAL } else { DIM })).truncate()).on_hover_text(&self.status);
            });
        ui.add_enabled_ui(!self.busy() && self.rec.is_none(), |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Projects").strong().size(14.));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icons::button(ui, Glyph::Plus, "New project", vec2(28.,28.), C::TRANSPARENT).clicked() { self.new_project(); }
                    ui.menu_button("⋯", |ui| {
                        if ui.button("New chat").clicked() { self.new_creation(); ui.close_menu(); }
                        if ui.button("Open project…").clicked()
                            && let Some(path) = FileDialog::new().add_filter("Musithera", &["muse"]).pick_file()
                        { self.load(path, false); ui.close_menu(); }
                        if ui.add_enabled(recovery_file().is_file(), Button::new("Recover last session")).clicked() { self.load(recovery_file(), true); ui.close_menu(); }
                        if ui.button("Save").clicked() { self.save(false); ui.close_menu(); }
                        if ui.button("Save as…").clicked() { self.save(true); ui.close_menu(); }
                    });
                });
            });
        });
        let entries = self.catalog_entries();
        ScrollArea::vertical().id_salt("creation-sessions").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_enabled_ui(!self.busy() && self.rec.is_none(), |ui| {
                let mut delete = None;
                for entry in entries {
                    ui.push_id(("project-tree", &entry.id), |ui| {
                        let active = entry.id == self.managed_id;
                        let id = ui.id().with("expanded");
                        let mut expanded = ui.ctx().data(|data| data.get_temp::<bool>(id)).unwrap_or(active);
                        ui.horizontal(|ui| {
                            if ui.small_button(if expanded { "▾" } else { "›" }).on_hover_text("Expand or collapse project").clicked() {
                                expanded = !expanded;
                                ui.ctx().data_mut(|data| data.insert_temp(id, expanded));
                            }
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(17.), Sense::hover());
                            icons::draw(ui.painter(), r, Glyph::Folder, if active { LAVENDER } else { DIM });
                            let w = (ui.available_width() - 32.).max(1.);
                            if ui.add_sized([w, 30.], Button::new(short(&entry.name, 22)).truncate().fill(if active { SELECTED } else { NAV }))
                                .on_hover_text(&entry.name).clicked() {
                                self.open_saved_at(entry.id.clone(), Destination::Chat(None));
                            }
                            ui.menu_button("⋯", |ui| {
                                if active {
                                    ui.label("Project name");
                                    ui.text_edit_singleline(&mut self.p.name);
                                    if ui.button("New chat").clicked() { self.new_creation(); ui.close_menu(); }
                                }
                                if ui.add_enabled(!active, Button::new("Move to Trash")).clicked()
                                    && confirm("Delete project?", "Move this saved project to local Trash?")
                                { self.delete_saved(entry.id.clone()); ui.close_menu(); }
                            });
                        });
                        if expanded {
                            ui.indent("chats", |ui| {
                                if entry.chats.is_empty() { label(ui, "No chats yet"); }
                                for (index, name, _) in &entry.chats {
                                    let i = *index;
                                    ui.push_id(i, |ui| {
                                        ui.horizontal(|ui| {
                                            let selected = active && self.p.active_chat == Some(i) && !self.editor && !self.home && !self.create.songs;
                                            let (r, _) = ui.allocate_exact_size(Vec2::splat(16.), Sense::hover());
                                            icons::draw(ui.painter(), r, Glyph::Chat, if selected { LAVENDER } else { DIM });
                                            let w = (ui.available_width() - if active { 32. } else { 0. }).max(1.);
                                            if ui.add_sized([w, 28.], Button::new(short(name, 23)).truncate().fill(if selected { SELECTED } else { NAV }))
                                                .on_hover_text(name).clicked() {
                                                self.open_saved_at(entry.id.clone(), Destination::Chat(Some(i)));
                                            }
                                            if active && i < self.p.conversations.len() {
                                                ui.menu_button("⋯", |ui| {
                                                    ui.label("Rename chat");
                                                    ui.text_edit_singleline(&mut self.p.conversations[i].name);
                                                    if ui.button("Delete chat").clicked() && confirm("Delete chat?", "Generated audio stays in Songs.")
                                                    { delete = Some(i); ui.close_menu(); }
                                                });
                                            }
                                        });
                                    });
                                }
                                if active && ui.small_button("+ New chat").clicked() { self.new_creation(); }
                            });
                        }
                    });
                }
                if let Some(i) = delete {
                    self.p.delete_chat(i);
                    self.create.manual = self.p.draft_manual;
                }
            });
        });
    }
    fn chat_overview(&mut self, ui: &mut Ui) {
        ScrollArea::vertical().id_salt("chat-overview-scroll").show(ui, |ui| {
            info_card().show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new("Session overview").strong().size(16.));
                label(ui, "PROJECT");
                ui.add(Label::new(self.p.name.as_str()).wrap());
                label(ui, "CHAT");
                let chat = self.p.active_chat.and_then(|i| self.p.conversations.get(i));
                ui.add(Label::new(chat.map_or("New chat", |c| c.name.as_str())).wrap());
                let turns = chat.map_or(0, |c| c.turns.len());
                let songs: usize = chat.map_or(0, |c| c.turns.iter().map(|t| t.takes.len()).sum());
                label(ui, &format!("{turns} requests · {songs} takes"));
                if let Some(last) = chat.and_then(|c| c.turns.last()).filter(|t| t.submitted_at > 0) {
                    label(ui, &format!("Last request {}", super::home::age(last.submitted_at)));
                }
            });
            ui.add_space(7.);
            info_card().show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new("Generation").strong().size(16.));
                ui.add(Label::new(if self.ready { "ACE Step 1.5 · Local" } else { "Engine not configured" }).wrap());
                label(ui, if self.create.manual { "Manual creation" } else { "AI creation" });
                if self.create.manual {
                    let tempo = if self.p.draft.auto_bpm { "Auto tempo".into() } else { format!("{} BPM", self.p.draft.bpm) };
                    label(ui, &format!("{tempo} · {} s · {} takes", self.p.draft.duration, self.p.draft.takes));
                }
                if ui.button("Generation settings").clicked() { self.create.advanced_open = true; }
                if let Some(job) = &self.job && job.generating {
                    ui.horizontal(|ui| { ui.spinner(); label(ui, &format!("{} s elapsed", job.started.elapsed().as_secs())); });
                    ui.add(Label::new(self.status.as_str()).wrap());
                    if ui.button("Cancel generation").clicked() { job.stop.store(true, Relaxed); }
                }
            });
            ui.add_space(7.);
            info_card().show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new("Quick actions").strong().size(16.));
                if nav_button(ui, Glyph::Plus, "New chat", false) && !self.busy() { self.new_creation(); }
                if nav_button(ui, Glyph::Music, "Browse songs", false) { self.navigate(Destination::Song(usize::MAX)); }
                if nav_button(ui, Glyph::Editor, "Open editor", false) { self.navigate(Destination::Editor); }
            });
        });
    }
    pub(super) fn prepare_home(&mut self) {
        // A Home draft is independent of the active conversation. Save that
        // conversation's draft before detaching, and create a chat only on submit.
        if self.busy() { return; }
        if self.p.active_chat.is_some() {
            self.p.draft_manual = self.create.manual;
            self.p.leave_chat();
            self.create.manual = self.p.draft_manual;
        }
    }
    fn songs_page(&mut self, ui: &mut Ui) {
        let count = self.p.assets.iter().filter(|a| a.recipe.is_some()).count();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Songs").size(30.).strong());
            label(ui, &format!("{count} tracks"));
        });
        ui.colored_label(DIM, "Listen, organize and refine your generated music.");
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            if pill(ui, "All songs", !self.create.favorites) { self.create.favorites = false; }
            if pill(ui, "Favorites", self.create.favorites) { self.create.favorites = true; }
            ui.add(TextEdit::singleline(&mut self.create.query).desired_width(220.).hint_text("Search music…"));
        });
        ui.separator();
        self.creation_status(ui);
        let mut scroll = ScrollArea::vertical().id_salt("music-library").auto_shrink([false, false]);
        if std::mem::take(&mut self.create.reveal) { scroll = scroll.vertical_scroll_offset(0.); }
        scroll.show(ui, |ui| self.history_ui(ui, count));
    }
    fn creation_status(&self, ui: &mut Ui) {
        if let Some(job) = &self.job {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.colored_label(ACCENT, &self.status);
                label(ui, &format!("{} s", job.started.elapsed().as_secs()));
                if self.create.songs && job.generating && ui.small_button("Cancel").clicked() {
                    job.stop.store(true, Relaxed);
                }
            });
        } else if self.error {
            ui.colored_label(CORAL, &self.status);
        }
    }
    fn compose_page(&mut self, ui: &mut Ui) {
        let active = self.p.active_chat.filter(|&i| i < self.p.conversations.len());
        ui.horizontal(|ui| {
            if ui.button("‹").on_hover_text("Back to Home").clicked() { self.navigate(Destination::Home); }
            let title = active.map(|i| short(&self.p.conversations[i].name, 46)).unwrap_or_else(|| "New chat".into());
            ui.allocate_ui_with_layout(vec2((ui.available_width() - 225.).max(100.), 48.), Layout::top_down(Align::Min), |ui| {
                ui.add(Label::new(RichText::new(&self.p.name).size(12.).color(DIM)).truncate());
                ui.add(Label::new(RichText::new(title).size(22.).strong()).truncate());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(!self.busy(), Button::new(RichText::new("+ New chat").color(C::WHITE).strong()).fill(ACCENT)).clicked() { self.new_creation(); }
                if ui.ctx().screen_rect().width() >= 1160. && ui.small_button("Overview").clicked() { self.create.hide_chat_panel = !self.create.hide_chat_panel; }
                if ui.small_button("Settings").clicked() { self.create.advanced_open = true; }
            });
        });
        ui.separator();
        TopBottomPanel::bottom("conversation-composer")
            .frame(Card::new().fill(FLOOR).inner_margin(Margin::symmetric(0, 9)))
            .show_inside(ui, |ui| {
                centered(ui, 820., |ui| {
                    self.prompt_card(ui, true);
                    ui.vertical_centered(|ui| { ui.colored_label(DIM, RichText::new("Private, local music generation.").size(11.)); });
                });
            });
        let active = self.p.active_chat.filter(|&i| i < self.p.conversations.len());
        let mut scroll = ScrollArea::vertical().id_salt(("creation-conversation", &self.managed_id, active))
            .auto_shrink([false, false]).stick_to_bottom(true);
        if std::mem::take(&mut self.create.scroll_top) || std::mem::take(&mut self.create.reveal) {
            scroll = scroll.vertical_scroll_offset(f32::MAX);
        }
        scroll.show(ui, |ui| centered(ui, 820., |ui| {
            let chats = self.p.conversations.clone();
            let turns = self.p.active_chat.and_then(|i| chats.get(i)).map_or(&[][..], |chat| chat.turns.as_slice());
            if turns.is_empty() {
                ui.add_space(18.);
                message_heading(ui, true, 0);
                info_card().show(ui, |ui| {
                    ui.add(Label::new("What would you like to create? Describe a genre, mood, instruments, lyrics or a musical idea. I can generate a track or refine an existing song.").wrap());
                });
                ui.add_space(12.);
                self.starter_cards(ui);
            }
            for (n, turn) in turns.iter().enumerate() {
                ui.push_id(("chat-turn", n), |ui| {
                    ui.add_space(14.);
                    message_heading(ui, false, turn.submitted_at);
                    request_bubble(ui, &turn.request);
                    ui.add_space(10.);
                    message_heading(ui, true, turn.finished_at);
                    if turn.pending {
                        self.feedback_bubble(ui, turn, active.map(|chat| (chat, n)));
                    } else if let Some(error) = &turn.error {
                        info_card().show(ui, |ui| {
                            ui.add(Label::new(RichText::new(error).color(CORAL)).wrap());
                            if !self.busy() && ui.small_button("Retry prompt").clicked() {
                                self.p.draft.prompt = turn.request.clone();
                                self.create.focus = true;
                            }
                        });
                    } else {
                        let stem_count = turn.takes.iter().filter(|&&index| self.p.assets.get(index)
                            .and_then(|asset| asset.recipe.as_ref()).is_some_and(|recipe| recipe.stem_track.is_some())).count();
                        let summary = if stem_count > 0 {
                            format!("Your multitrack song is ready with {stem_count} independent stems.")
                        } else if turn.takes.len() == 1 { "Your song is ready.".to_owned() }
                        else if turn.takes.is_empty() { "Audio is no longer in this project.".to_owned() }
                        else { format!("Generated {} takes.", turn.takes.len()) };
                        info_card().show(ui, |ui| { ui.add(Label::new(summary).wrap()); });
                        for (j, &i) in turn.takes.iter().enumerate() {
                            if let Some(a) = self.p.assets.get(i) && let Some(recipe) = &a.recipe {
                                let caption = recipe.style_caption().unwrap_or_default().to_owned();
                                let tempo = recipe.target_bpm().map_or(String::new(), |bpm| format!(" · {bpm} BPM target"));
                                ui.add(Label::new(RichText::new(format!("{}{} · {}", &time(a.duration())[..5],
                                    tempo, mode_name(&recipe.mode))).size(12.).color(DIM)).wrap());
                                ui.push_id(("chat-take", j, i), |ui| self.take_row(ui, i, j + 1));
                                if j == 0 && !caption.is_empty() && caption != turn.request {
                                    ui.add(Label::new(RichText::new(caption).size(14.).color(TEXT)).wrap());
                                }
                            }
                        }
                    }
                    if !turn.pending && !turn.stages.is_empty() {
                        ui.collapsing("Generation details", |ui| {
                            for stage in &turn.stages { ui.add(Label::new(stage.as_str()).wrap()); }
                        });
                    }
                    ui.add_space(16.);
                });
            }
            if self.job.as_ref().is_some_and(|job| !job.generating) || (self.error && !self.waiting_for_song()
                && !turns.last().is_some_and(|turn| turn.error.as_deref() == Some(self.status.as_str()))) {
                self.creation_status(ui);
            }
            ui.add_space(16.);
        }));
    }
    fn feedback_bubble(&self, ui: &mut Ui, turn: &ChatTurn, origin: Option<(usize, usize)>) {
        Card::new().fill(SURFACE).stroke(Stroke::new(1_f32, BORDER))
            .corner_radius(12).inner_margin(12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let job = self.job.as_ref().filter(|job| origin.is_some() && job.origin == origin);
                let cancelling = job.is_some_and(|job| job.stop.load(Relaxed));
                ui.horizontal(|ui| {
                    if job.is_some() { ui.spinner(); }
                    ui.label(RichText::new(if cancelling { "Cancelling generation…" } else { "Creating your song" }).strong().color(TEXT));
                    if let Some(job) = job {
                        label(ui, &format!("{} s elapsed", job.started.elapsed().as_secs()));
                    }
                });
                if let Some((latest, previous)) = turn.stages.split_last() {
                    for stage in previous {
                        ui.add(Label::new(RichText::new(stage).size(12.).color(DIM)).wrap());
                    }
                    ui.add(Label::new(RichText::new(latest).color(ACCENT).strong()).wrap());
                } else {
                    label(ui, "Preparing your request");
                }
                ui.add(Label::new(RichText::new("Running locally. Model loading and audio rendering may take a while.").size(12.).color(DIM)).wrap());
            });
    }
    fn starter_cards(&mut self, ui: &mut Ui) {
        label(ui, "Try an idea");
        ui.horizontal_wrapped(|ui| {
            for (title, prompt) in STARTERS {
                if ui.add_enabled(!self.busy(), Button::new(title).fill(SURFACE)).on_hover_text(prompt).clicked() {
                    self.p.draft.prompt = prompt.into();
                    self.create.focus = true;
                }
            }
        });
    }
    pub(super) fn prompt_card(&mut self, ui: &mut Ui, follow_up: bool) {
        let busy = self.busy();
        Card::new().fill(SURFACE).stroke(Stroke::new(1_f32, BORDER)).corner_radius(9)
            .inner_margin(13).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if self.p.draft.input.is_some() {
                    ui.add_enabled_ui(!busy, |ui| self.source_ui(ui, false));
                    ui.add_space(6.);
                }
                let submit = if self.waiting_for_song() {
                    ui.colored_label(DIM, "Creating your song…");
                    false
                } else {
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(!busy, |ui| self.audio_picker(ui));
                        let hint = match self.p.draft.mode.as_str() {
                            "cover" => "Describe the target style, arrangement and production. Say what to preserve or change…",
                            "repaint" => "Describe the change to the passage…",
                            "extend" => "Describe how the music should continue…",
                            _ if follow_up => "Describe your song or ask for a refinement…",
                            _ => "Describe the music you want to make…",
                        };
                        let width = ui.available_width();
                        ui.allocate_ui_with_layout(vec2(width, 42.), Layout::top_down(Align::Min), |ui| {
                            ScrollArea::vertical().id_salt("prompt-editor-scroll").max_height(150.)
                                .auto_shrink([false, true]).show(ui, |ui| {
                                let response = ui.add_enabled(!busy, TextEdit::multiline(&mut self.p.draft.prompt)
                                    .id_salt("conversation-prompt").desired_width(f32::INFINITY).desired_rows(2)
                                    .font(FontId::proportional(16.)).char_limit(4000).margin(6).frame(false).hint_text(hint));
                                if std::mem::take(&mut self.create.focus) { response.request_focus(); }
                                response.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter))
                            }).inner
                        }).inner
                    }).inner
                };
                if self.p.draft.mode == "text2music" {
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(!busy, |ui| {
                            ui.checkbox(&mut self.p.draft.stem_generation, "Generate as stems");
                            if self.p.draft.stem_generation && !engine::base_installed(&self.root) {
                                ui.colored_label(CORAL, "Base checkpoint missing");
                            }
                            if self.p.draft.stem_generation {
                                ui.label(RichText::new("Independent performances").size(11.).color(DIM));
                            }
                        });
                    });
                }
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        if self.p.draft.mode != "text2music" { label(ui, mode_name(&self.p.draft.mode)); }
                        if ui.small_button("Settings").on_hover_text("Advanced generation controls").clicked() {
                            self.create.advanced_open = true;
                        }
                        if self.create.manual { label(ui, "Manual"); }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.generate_button(ui);
                    });
                });
                if submit && !busy { self.submit_creation(); }
            });
        if !self.ready {
            ui.colored_label(DIM, "Set up the local engine to begin.");
        } else if self.p.draft.mode == "text2music" && !self.create.manual && !self.root.join("checkpoints/acestep-5Hz-lm-0.6B/config.json").is_file() {
            ui.colored_label(CORAL, "AI creation requires the local ACE Step 0.6B language model. Manual mode is available in Settings.");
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
            let from_home = self.home;
            self.generate();
            if from_home && self.waiting_for_song() {
                self.home = false;
                self.create.songs = false;
            }
        }
    }
    fn generate_button(&mut self, ui: &mut Ui) {
        if let Some(job) = &self.job && job.generating {
            if ui.button("Cancel").clicked() { job.stop.store(true, Relaxed); }
            return;
        }
        let enabled = !self.busy() && (!self.ready || !self.p.draft.prompt.trim().is_empty());
        if !self.ready {
            if ui.add_enabled(enabled, Button::new("Set up engine").fill(ACCENT)).clicked() { self.submit_creation(); }
        } else {
            ui.add_enabled_ui(enabled, |ui| {
                if icons::button(ui, Glyph::Arrow, "Generate song (Ctrl+Enter)", vec2(40.,38.), ACCENT).clicked() {
                    self.submit_creation();
                }
            });
        }
    }
    fn manual_composer(&mut self, ui: &mut Ui) {
        let r = &mut self.p.draft;
        ui.horizontal_wrapped(|ui| {
            for mode in ["text2music", "cover", "repaint", "extend", "lego", "extract"] {
                if pill(ui, mode_name(mode), r.mode == mode) {
                    if mode == "cover" && r.mode != "cover" { r.strength = 0.5; }
                    r.stem_generation = mode == "text2music" && r.stem_generation;
                    r.mode = mode.into();
                }
            }
        });
        ui.add_space(6.);
        if matches!(r.mode.as_str(), "lego" | "extract") {
            label(ui, "INSTRUMENT");
            egui::ComboBox::from_id_salt("stem-track-type")
                .selected_text(r.stem_track.as_deref().unwrap_or("drums").replace('_', " "))
                .show_ui(ui, |ui| {
                    for track in ["vocals", "backing_vocals", "drums", "bass", "guitar", "keyboard",
                                  "percussion", "strings", "synth", "fx", "brass", "woodwinds"] {
                        ui.selectable_value(&mut r.stem_track, Some(track.into()), track.replace('_', " "));
                    }
                });
        }
        label(ui, if r.mode == "text2music" { "STYLE OF MUSIC" } else if r.mode == "lego" { "INSTRUMENT PERFORMANCE" } else if r.mode == "extract" { "EXTRACTION" } else { "TRANSFORMATION DESCRIPTION" });
        let response = ui.add(
            TextEdit::multiline(&mut r.prompt)
                .id_salt("main prompt")
                .desired_rows(5)
                .desired_width(f32::INFINITY)
                .hint_text(match r.mode.as_str() {
                    "cover" => "Target genre, instrumentation, arrangement, production, and what to preserve or change…",
                    "repaint" => "Describe the change to the passage…",
                            "extend" => "Describe how the music should continue…",
                    "lego" => "Describe the instrument's musical role, performance and sound…",
                    "extract" => "Describe any extraction preferences…",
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
        if r.mode == "text2music" {
            ui.checkbox(&mut r.stem_generation, "Generate the song as independent instrument stems");
            if r.stem_generation {
                ui.add(Label::new(RichText::new("Builds a hidden arrangement guide, then generates each performance independently with ACE Step Base.").size(12.).color(DIM)).wrap());
                if !engine::base_installed(&self.root) {
                    ui.colored_label(CORAL, "ACE Step Base is missing. Install checkpoints/acestep-v15-base/model.safetensors to enable stem generation.");
                }
            }
        }
        ui.checkbox(&mut r.instrumental, "Instrumental");
        if !r.instrumental {
            label(ui, "LYRICS");
            ui.add(TextEdit::multiline(&mut r.lyrics)
                .desired_width(f32::INFINITY).desired_rows(6)
                .margin(8).char_limit(4096)
                .hint_text("[Verse]\nWrite or paste your lyrics…"));
            label(ui, "VOCAL LANGUAGE");
            ui.add(TextEdit::singleline(&mut r.language).desired_width(f32::INFINITY).char_limit(12));
        }
        ui.separator();
        label(ui, "AUDIO INPUT");
        if r.input.is_some() {
            self.source_ui(ui, true);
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
            label(ui, if r.stem_generation && r.mode == "text2music" { "ARRANGEMENTS" } else { "TAKES" });
            for n in 1..=4 {
                ui.selectable_value(&mut r.takes, n, n.to_string());
            }
        });
        if r.mode == "text2music" && r.stem_generation {
            ui.horizontal(|ui| {
                label(ui, "STEM QUALITY");
                ui.selectable_value(&mut r.stem_mode, "fast".into(), "Fast");
                ui.selectable_value(&mut r.stem_mode, "quality".into(), "Quality");
                label(ui, if r.stem_mode == "fast" { "16 steps · CFG off" } else { "32 steps · CFG on" });
            });
        }
        ui.toggle_value(&mut self.create.settings, "Advanced settings");
        if self.create.settings {
            settings(ui, r);
        }
        if submit {
            self.submit_creation();
        }
    }
    fn audio_picker(&mut self, ui: &mut Ui) {
        // The fixed-size trigger and both menu stages share a single anchor.
        let id = ui.id().with("audio-attachment-menu");
        let button = icons::button(ui, Glyph::Plus, "Attach audio", vec2(36.,36.), ELEVATED);
        let ctx = ui.ctx().clone();
        let mut stage = ctx.data(|data| data.get_temp::<u8>(id)).unwrap_or(0);
        if !ui.is_enabled() || self.busy() || self.rec.is_some() { stage = 0; }
        else if button.clicked() { stage = if stage == 0 { 1 } else { 0 }; }
        if stage != 0 {
            let above = button.rect.top() - 8.;
            let room_above = above - ctx.screen_rect().top();
            let upward = room_above >= 145.;
            let height = if upward { room_above.min(350.) } else {
                (ctx.screen_rect().bottom() - button.rect.bottom() - 12.).clamp(100.,350.)
            };
            let mut close = false;
            let popup = Area::new(id.with("tray")).order(Order::Foreground)
                .pivot(if upward { Align2::LEFT_BOTTOM } else { Align2::LEFT_TOP })
                .fixed_pos(if upward { pos2(button.rect.left(), above) } else { button.rect.left_bottom() + vec2(0., 8.) })
                .show(&ctx, |ui| {
                    Card::popup(ui.style()).fill(SURFACE).stroke(Stroke::new(1_f32, BORDER))
                        .corner_radius(8).inner_margin(9).show(ui, |ui| {
                            ui.set_width(250.);
                            if stage == 1 {
                                for (index, title) in [(2, "Remix"), (3, "Style reference"), (4, "Repaint"), (5, "Extend"), (6, "Generate instrument"), (7, "Extract stem")] {
                                    if ui.add_sized([250.,34.], Button::new(title)).clicked() { stage = index; }
                                }
                            } else {
                                let mode = match stage { 2 => "cover", 4 => "repaint", 5 => "extend", 6 => "lego", 7 => "extract", _ => "text2music" };
                                ui.horizontal(|ui| {
                                    if ui.small_button("‹").on_hover_text("Back").clicked() { stage = 1; }
                                    ui.label(RichText::new(if mode == "text2music" { "Style reference" } else { mode_name(mode) }).strong());
                                });
                                if ui.add_sized([250.,36.], Button::new("Import from computer…")).clicked() {
                                    close = true;
                                    if let Some(path) = FileDialog::new().add_filter("Audio",
                                        &["wav", "mp3", "ogg", "flac", "m4a", "aac", "aiff"]).pick_file()
                                    { self.import_attachment(path, mode); }
                                }
                                if let Some(c) = self.clip().cloned()
                                    && ui.button(if mode == "cover" { "Use entire selected clip’s song" } else { "Use selected editor clip" }).clicked()
                                {
                                    if mode == "cover" { self.attach_for_mode(c.asset, mode); }
                                    else if mode == "text2music" || engine::validate_source_duration(mode, c.len).is_ok() {
                                        let range = self.p.region.map(|x| (x - c.start).clamp(0., c.len));
                                        self.p.draft.mode = mode.into();
                                        self.attach_clip(c);
                                        if range[1] - range[0] >= 0.5 { self.p.draft.marked = Some(range); }
                                    } else { self.fail("Choose a source within the selected task's duration limits"); }
                                    close = true;
                                }
                                if !self.p.assets.is_empty() {
                                    ui.separator();
                                    label(ui, "Session audio");
                                    ScrollArea::vertical().max_height((height - 135.).max(45.)).show(ui, |ui| {
                                        for i in (0..self.p.assets.len()).rev() {
                                            let a = &self.p.assets[i];
                                            if ui.add_sized([ui.available_width(),30.], Button::new(format!("{} · {}", short(&a.name, 24), &time(a.duration())[..5])).truncate()).clicked() {
                                                self.attach_for_mode(i, mode);
                                                close = true;
                                                break;
                                            }
                                        }
                                    });
                                }
                            }
                        });
                });
            if close || ctx.input(|i| i.key_pressed(Key::Escape))
                || (!button.clicked() && popup.response.clicked_elsewhere())
            { stage = 0; }
        }
        ctx.data_mut(|data| data.insert_temp(id, stage));
    }
    fn source_ui(&mut self, ui: &mut Ui, advanced: bool) {
        if self.p.draft.input.is_none() { return; }
        let Ok(Some(clip)) = resolve_compose_input(&self.p, &self.p.draft) else {
            ui.horizontal(|ui| {
                ui.colored_label(CORAL, "Source unavailable");
                if ui.button("Remove").clicked() {
                    self.p.draft.input = None;
                    self.p.draft.marked = None;
                    self.p.draft.mode = "text2music".into();
                }
            });
            return;
        };
        let mode = self.p.draft.mode.clone();
        let reference = mode == "text2music";
        let asset = &self.p.assets[clip.asset];
        let whole = clip.offset == 0. && (clip.len - asset.duration()).abs() < 0.001 && clip.rate == 1.
            && !clip.reverse && clip.pitch == 0. && clip.gain == 0. && clip.fade_in == 0. && clip.fade_out == 0.;
        let name = asset.name.clone();
        let mut removed = false;
        Card::new().fill(WELL).inner_margin(9).corner_radius(8).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                label(ui, if reference { "STYLE REFERENCE" } else if mode == "cover" { "REMIX · FULL SONG" } else if mode == "extend" { "EXTEND SONG" } else if mode == "lego" { "GENERATE INSTRUMENT STEM" } else if mode == "extract" { "EXTRACT INSTRUMENT STEM" } else { "REPAINT" });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("×").on_hover_text("Remove audio attachment").clicked() { removed = true; }
                });
            });
            if whole {
                let a = &self.p.assets[clip.asset];
                let summary = music::Summary::from_asset(a);
                let texture = self.song_texture(&a.id);
                let selected = self.create.playing == Some(clip.asset);
                let live = self.preview.as_ref().filter(|(_, _, _, id)| *id == a.id);
                let playing = selected && live.is_some();
                let position = if playing { live.map_or(0., |(b, ..)| b.position()) }
                    else if selected { self.create.position } else { 0. };
                let fraction = (position / clip.len.max(0.001)).clamp(0.,1.) as f32;
                ui.push_id("attached-audio", |ui| {
                    match music::card(ui, &summary, texture, playing, selected, fraction,
                        &[(Action::Forget, "Remove attachment", true)], false) {
                        Some(Action::Play) => self.toggle_take(clip.asset),
                        Some(Action::Seek(fraction)) => self.seek_take(clip.asset, fraction),
                        Some(Action::Forget) => removed = true,
                        _ => {}
                    }
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.label(short(&name, 35));
                    label(ui, &format!("{:.1} s · Edited clip", clip.len));
                    if ui.small_button("Listen").clicked() {
                        match Asset::from_frames(name, audio::source(&self.p, &clip).collect(), None) {
                            Ok(a) => self.audition(a),
                            Err(e) => self.fail(e.to_string()),
                        }
                    }
                });
            }
            if reference {
                ui.add(Label::new(RichText::new("Create a new song inspired by the reference’s musical style. Style conditioning uses up to 30 seconds; choose Remix to transform the entire song.").size(12.).color(DIM)).wrap());
            } else if let Err(error) = engine::validate_source_duration(&mode, clip.len) {
                ui.add(Label::new(RichText::new(error.to_string()).color(CORAL)).wrap());
            } else if mode == "cover" {
                ui.add(Label::new(RichText::new("The full source recording supplies musical context. Describe the target style, arrangement and production changes, plus any melody, vocals or structure to preserve. The local planner expands your direction into a detailed musical caption and guards against common genre substitutions.").size(12.).color(DIM)).wrap());
            } else if matches!(mode.as_str(), "lego" | "extract") {
                ui.add(Label::new(RichText::new(if mode == "lego" {
                    "Base/Lego generates a new independent performance for the selected instrument, conditioned on the complete source recording."
                } else {
                    "Base/Extract isolates the selected instrument from the source recording. Separation quality depends on the original mix."
                }).size(12.).color(DIM)).wrap());
                if !engine::base_installed(&self.root) {
                    ui.colored_label(CORAL, "ACE Step Base is missing. Install checkpoints/acestep-v15-base/model.safetensors.");
                }
                let r = &mut self.p.draft;
                label(ui, "INSTRUMENT");
                egui::ComboBox::from_id_salt("stem-source-track")
                    .selected_text(r.stem_track.as_deref().unwrap_or(if mode == "extract" { "vocals" } else { "drums" }).replace('_', " "))
                    .show_ui(ui, |ui| {
                        for track in ["vocals", "backing_vocals", "drums", "bass", "guitar", "keyboard",
                                      "percussion", "strings", "synth", "fx", "brass", "woodwinds"] {
                            ui.selectable_value(&mut r.stem_track, Some(track.into()), track.replace('_', " "));
                        }
                    });
            }
            if mode == "extend" && engine::validate_source_duration(&mode, clip.len).is_ok() {
                let r = &mut self.p.draft;
                let maximum = ((600. - clip.len).floor() as u32).clamp(10, 240);
                r.duration = r.duration.clamp(10, maximum);
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut r.extend_beginning, false, "After the end");
                    ui.selectable_value(&mut r.extend_beginning, true, "Before the beginning");
                });
                ui.add(Slider::new(&mut r.duration, 10..=maximum).text("Additional length").suffix(" s"));
                label(ui, &format!("New total: {:.1} s · original kept separately", clip.len + r.duration as f64));
                ui.add(Label::new(RichText::new("Uses the existing audio as context; blends a short overlap at the join. Use Manual to provide continuation lyrics. To start at a different position, select a trimmed editor clip as the source.").size(12.).color(DIM)).wrap());
            }
            if !reference && mode != "extend" && (advanced || mode == "repaint" || mode == "cover") && engine::validate_source_duration(&mode, clip.len).is_ok() {
                let r = &mut self.p.draft;
                let response = ui.add(Slider::new(&mut r.strength, 0.0..=1.).text(if mode == "cover" { "Source similarity" } else { "Preservation" }));
                if mode == "cover" {
                    response.on_hover_text("Higher values retain more of the source structure. Lower values allow a stronger transformation. Around 0.5 is a balanced starting point; use lower values for a major re-style.");
                    ui.add(Label::new(RichText::new("Lower similarity allows more substantial changes; higher similarity keeps the original arrangement closer.").size(11.).color(DIM)).wrap());
                } else {
                    response.on_hover_text("Higher values preserve more of the selected source passage.");
                }
                if mode == "repaint" {
                    let [a, b] = r.marked.get_or_insert([0., 10.]);
                    *a = a.clamp(0., clip.len - 0.5);
                    *b = b.clamp(*a + 0.5, clip.len);
                    ui.horizontal_wrapped(|ui| {
                        ui.add(DragValue::new(a).range(0.0..=*b - 0.5).speed(0.1).prefix("In  ").suffix(" s"));
                        ui.add(DragValue::new(b).range(*a + 0.5..=clip.len).speed(0.1).prefix("Out  ").suffix(" s"));
                    });
                }
            }
        });
        if removed {
            self.p.draft.input = None;
            self.p.draft.marked = None;
            self.p.draft.mode = "text2music".into();
        }
    }
    fn history_ui(&mut self, ui: &mut Ui, count: usize) {
        if count == 0 {
            ui.add_space(18.);
            ui.label(RichText::new("Your library is empty").size(18.).strong());
            ui.colored_label(DIM, "Describe your first song in Chat. Generated takes will appear here.");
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
    pub(super) fn song_texture(&self, id: &str) -> Option<TextureId> {
        if id.is_empty() { return None; }
        let art = id.bytes().fold(0usize, |acc, b| acc.wrapping_add(b as usize)) % 4;
        self.create.art.get(1 + art).map(TextureHandle::id)
    }
    pub(super) fn take_row(&mut self, ui: &mut Ui, i: usize, _n: usize) {
        self.music_row(ui, i, false);
    }
    pub(super) fn music_row(&mut self, ui: &mut Ui, i: usize, editor_library: bool) -> bool {
        let Some(a) = self.p.assets.get(i) else { return false; };
        let summary = music::Summary::from_asset(a);
        let generated = a.recipe.is_some();
        let favorite = a.favorite;
        let texture = self.song_texture(&a.id);
        let selected = self.create.playing == Some(i);
        let live = self.preview.as_ref().filter(|(_, _, _, id)| *id == a.id);
        let playing = live.is_some() && selected;
        let seconds = if playing { live.map_or(0., |(b, ..)| b.position()) }
            else if selected { self.create.position } else { 0. };
        let position = (seconds / a.duration().max(0.001)).clamp(0.,1.) as f32;
        let editable = !self.busy() && self.rec.is_none();
        let mut items = Vec::new();
        if generated {
            items.extend(music::song_menu(favorite, editable));
        } else {
            items.extend([
                (Action::AddInstrument, "Generate instrument stem", editable),
                (Action::ExtractInstrument, "Extract instrument stem", editable),
                (Action::Extend, "Extend audio", editable),
            ]);
        }
        if editor_library {
            items.extend([
                (Action::Recall, "Recall generation settings", generated && editable),
                (Action::InsertNew, "Add to new track", editable),
                (Action::InsertSelected, "Insert at playhead", editable),
                (Action::Forget, "Forget unused audio", editable && self.p.can_forget(i)),
            ]);
        } else {
            items.push((Action::OpenEditor, "Open in editor", editable));
        }
        let action = music::card(ui, &summary, texture, playing, selected, position, &items, generated);
        match action {
            Some(Action::Forget) => return true,
            Some(action) => self.apply_music_action(i, action),
            None => {}
        }
        false
    }
    fn apply_music_action(&mut self, i: usize, action: Action) {
        if i >= self.p.assets.len() { return; }
        match action {
            Action::Play => self.toggle_take(i),
            Action::Seek(fraction) => self.seek_take(i, fraction),
            Action::Details => {
                if self.p.assets[i].recipe.is_some() {
                    self.navigate(Destination::Song(i));
                    self.create.details = Some(i);
                }
            }
            Action::Favorite => self.p.assets[i].favorite = !self.p.assets[i].favorite,
            Action::Refine => self.reuse(i, "Refine"),
            Action::Remix => self.reuse(i, "Remix"),
            Action::Repaint => self.reuse(i, "Repaint"),
            Action::Extend => self.reuse(i, "Extend"),
            Action::AddInstrument => self.reuse(i, "Lego"),
            Action::ExtractInstrument => self.reuse(i, "Extract"),
            Action::Reuse => self.reuse(i, "Reuse"),
            Action::Reference => self.reuse(i, "Reference"),
            Action::Export => self.download(i),
            Action::OpenEditor => self.edit_take(i),
            Action::Recall => {
                if let Some(recipe) = self.p.assets[i].recipe.clone() {
                    self.p.recipe = recipe;
                    self.tab = Tab::Create;
                }
            }
            Action::InsertNew | Action::InsertSelected => {
                let target = if action == Action::InsertSelected { self.track } else { None };
                let pair = self.p.place(i, self.cursor, target);
                self.select(pair);
            }
            Action::Forget => {}
        }
    }
    fn seek_take(&mut self, i: usize, fraction: f32) {
        if self.rec.is_some() { return; }
        let Some(asset) = self.p.assets.get(i) else { return; };
        let position = asset.duration() * fraction.clamp(0.,0.999) as f64;
        let live = self.preview.as_ref().is_some_and(|(_, _, _, id)| *id == asset.id)
            && self.create.playing == Some(i);
        if live {
            self.play_take(i, position);
        } else {
            // A paused seek selects the card without starting playback.
            if self.preview.is_some() { self.preview = None; }
            self.create.playing = Some(i);
            self.create.position = position;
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
            let r = self.p.assets[i].recipe.as_ref().unwrap().clone();
            self.take_row(ui, i, 0);
            label(ui, &format!("ACE Step 1.5 · {}", mode_name(&r.mode)));
            ui.separator();
            if !r.request.is_empty() {
                label(ui, "YOUR REQUEST");
                ui.label(&r.request);
                ui.separator();
            }
            if let Some(caption) = r.style_caption().filter(|caption| r.request.trim() != *caption
                || r.rendered.as_ref().is_some_and(|s| s.caption_origin == "request_target")) {
                label(ui, "STYLE OF MUSIC");
                ui.add(Label::new(caption).wrap());
                ui.separator();
            } else if r.mode != "text2music" {
                label(ui, "STYLE OF MUSIC");
                ui.colored_label(DIM, "No separate musical caption recorded.");
                ui.separator();
            }
            label(ui, "GENERATION SETTINGS");
            let tempo = r.target_bpm().map_or_else(|| "Auto tempo".into(), |bpm| format!("{bpm} BPM target"));
            ui.label(format!("{tempo} · {} steps", r.steps));
            if let Some(rendered) = &r.rendered {
                ui.label(format!("Target {:.1} s · Rendered {:.1} s", rendered.target_duration, rendered.actual_duration));
                if !rendered.precision.is_empty() { label(ui, &format!("Inference precision: {}", rendered.precision)); }
                match rendered.stability_profile.as_str() {
                    "lyric-tail" => label(ui, "FP32 lyric projection"),
                    "lyric-full" => label(ui, "FP32 lyric encoder"),
                    _ => (),
                }
                ui.label(format!("{} · {}", rendered.device.to_uppercase(), match rendered.caption_origin.as_str() {
                    "planned" => "AI caption",
                    "formatted" => "AI formatted caption",
                    "request_target" => "Request-derived target",
                    "manual" => "Manual caption",
                    _ => "Unformatted input",
                }));
            }
            ui.label(format!("Seed {} · Shift {}", r.seed, r.shift));
            if r.mode != "text2music" { ui.label(format!("Source strength: {:.0}%", r.strength * 100.)); }
            if r.instrumental { label(ui, "Instrumental conditioning"); }
            else if r.lyrics.trim().is_empty() { label(ui, "No explicit lyrics conditioning"); }
            if !r.timesignature.is_empty() { ui.label(format!("Time signature target: {}", r.timesignature)); }
            if !r.key.is_empty() { ui.label(format!("Key target: {}", r.key)); }
            if !r.instrumental && !r.lyrics.trim().is_empty() {
                ui.separator();
                label(ui, "LYRICS CONDITIONING");
                ui.label(&r.lyrics);
            }
            if let Some(input) = &r.input {
                ui.separator();
                label(ui, "SOURCE AUDIO");
                if let Ok(c) = input.resolve(&self.p.assets) {
                    ui.label(&self.p.assets[c.asset].name);
                    label(ui, "Source recording · Acoustic style not analyzed");
                } else {
                    ui.colored_label(CORAL, "Source unavailable");
                }
            }
            if r.mode == "extend" {
                label(ui, &format!("Added {} s at the {}", r.duration, if r.extend_beginning { "beginning" } else { "end" }));
            } else if let Some(range) = r.marked {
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
        let Some(a) = self.p.assets.get(i).cloned() else { return };
        let position = position.clamp(0., (a.duration() - 0.001).max(0.));
        self.create.playing = Some(i);
        self.create.position = position;
        self.listen(a, position);
    }
    fn toggle_take(&mut self, i: usize) {
        if self.rec.is_some() || i >= self.p.assets.len() { return; }
        if self.p.assets[i].recipe.is_some() { self.create.details = Some(i); }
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
    pub(super) fn pause_song_preview(&mut self) {
        if let Some((b, _, _, id)) = self.preview.take()
            && self.create.playing.and_then(|i| self.p.assets.get(i)).is_some_and(|a| a.id == id)
        { self.create.position = b.position(); }
    }
    pub(super) fn toggle_creation_player(&mut self) {
        if self.preview.is_some() { self.pause_song_preview(); return; }
        if let Some(i) = self.create.playing.or(self.create.details)
            .filter(|&i| self.p.assets.get(i).is_some())
        {
            self.toggle_take(i);
        } else if let Some(i) = self.p.assets.iter().rposition(|a| a.recipe.is_some()) {
            self.toggle_take(i);
        }
    }
    pub(super) fn has_song_player(&self) -> bool {
        self.preview.is_some() || (self.playback.is_none()
            && self.create.playing.is_some_and(|i| i < self.p.assets.len()))
    }

    pub(super) fn now_playing_panel(&mut self, ctx: &Context) {
        now_playing_footer().show(ctx, |ui| self.player_ui(ui));
    }

    fn player_ui(&mut self, ui: &mut Ui) {
        if let Some(b) = &self.playback {
            let position = b.position();
            ui.horizontal_wrapped(|ui| {
                label(ui, &format!("Editor mix · {} / {}", time(position), time(self.p.length())));
                if ui.button("Pause mix").clicked() { self.toggle(); }
                self.volume_ui(ui);
            });
            return;
        }
        if let Some((b, _, name, id)) = &self.preview
            && !self.create.playing.and_then(|i| self.p.assets.get(i)).is_some_and(|a| &a.id == id)
        {
            let description = format!("Source preview · {} · {}", short(name, 35), time(b.position()));
            ui.add(Label::new(description).wrap());
            if ui.button("Stop preview").clicked() { self.pause_song_preview(); }
            self.volume_ui(ui);
            return;
        }
        let Some(i) = self.create.playing.filter(|&i| self.p.assets.get(i).is_some()) else {
            ui.horizontal(|ui| {
                label(ui, "Nothing playing");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.volume_ui(ui));
            });
            return;
        };
        ui.push_id("player-card", |ui| self.take_row(ui, i, 0));
        ui.horizontal_wrapped(|ui| {
            if icons::button(ui, Glyph::SkipBack, "Previous song", vec2(32.,28.), C::TRANSPARENT).clicked()
                && let Some(j) = ((i+1)..self.p.assets.len()).find(|&j| self.p.assets[j].recipe.is_some()) {
                self.play_take(j, 0.);
            }
            if icons::button(ui, Glyph::SkipNext, "Next song", vec2(32.,28.), C::TRANSPARENT).clicked()
                && let Some(j) = (0..i).rev().find(|&j| self.p.assets[j].recipe.is_some()) {
                self.play_take(j, 0.);
            }
            ui.spacing_mut().slider_width = 76.;
            self.volume_ui(ui);
        });
    }
}

// Call only after all side panels and before the central panel. egui then
// allocates this footer entirely inside the unclaimed workspace rectangle.
fn now_playing_footer() -> TopBottomPanel {
    TopBottomPanel::bottom("now-playing")
        .frame(Card::new().fill(NAV).stroke(Stroke::new(1_f32, BORDER))
            .inner_margin(Margin::symmetric(12, 9)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_playing_stays_between_full_height_sidebars() {
        for (width, right_width) in [(1200., 0.), (1440., 274.), (1600., 340.)] {
            let ctx = Context::default();
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, 800.));
            let _ = ctx.run(RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
                let left = SidePanel::left("test-left").exact_width(212.)
                    .resizable(false).show(ctx, |ui| { ui.label("Navigation"); }).response.rect;
                let right = if right_width > 0. {
                    Some(SidePanel::right("test-right").exact_width(right_width)
                        .resizable(false).show(ctx, |ui| { ui.label("Overview"); }).response.rect)
                } else { None };
                let footer = now_playing_footer().show(ctx, |ui| {
                    ui.label("Now playing");
                }).response.rect;
                let center = CentralPanel::default().show(ctx, |_| {}).response.rect;
                assert!((footer.left() - left.right()).abs() <= 2.);
                assert!((footer.right() - right.map_or(screen.right(), |r| r.left())).abs() <= 2.);
                assert!((footer.bottom() - screen.bottom()).abs() <= 2.);
                assert!((left.bottom() - screen.bottom()).abs() <= 2.);
                if let Some(right) = right {
                    assert!((right.bottom() - screen.bottom()).abs() <= 2.);
                }
                assert!(center.bottom() <= footer.top() + 2.);
            });
        }
    }

    #[test]
    fn progress_tracks_real_stages_without_duplicates() {
        let mut p = Project::default();
        p.start_turn("Make a song".into());
        let origin = p.pending_turn().unwrap();
        p.new_chat();
        p.start_turn("Make a song".into());
        let turn = p.pending_turn_mut(origin).unwrap();
        turn.progress("Loading model");
        turn.progress("Loading model");
        turn.progress("");
        turn.progress("Rendering take 1 of 2");
        assert_eq!(turn.stages.len(), 3);
        turn.pending = false;
        turn.error = Some("Generation cancelled".into());
        turn.progress("Finalizing");
        assert_eq!(turn.stages.len(), 3);
        assert!(p.pending_turn_mut(origin).is_none());
        assert_eq!(p.current_turn_mut().unwrap().stages, vec!["Preparing your request"]);
    }

    #[test]
    fn long_request_bubbles_stay_in_the_transcript() {
        let ctx = egui::Context::default();
        let prompt = "A very long music prompt with detailed instructions. ".repeat(65);
        for width in [420., 660.] {
            let _ = ctx.run(RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000., 900.))),
                ..Default::default()
            }, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    centered(ui, width, |ui| {
                        let available = ui.available_rect_before_wrap();
                        let bubble = request_bubble(ui, &prompt).unwrap();
                        assert!(bubble.left() >= available.left() - 0.1);
                        assert!(bubble.right() <= available.right() + 0.1);
                        assert!(bubble.height() > 50.);
                    });
                });
            });
        }
    }

    #[test]
    fn session_lineage_follows_generated_parents_and_ignores_invalid_links() {
        let root = Asset::from_frames("Root".into(), vec![[0.1; 2]; 256], Some(Recipe::default())).unwrap();
        let mut recipe = Recipe::default();
        recipe.parent = Some(root.id.clone());
        let variation = Asset::from_frames("Variation".into(), vec![[0.2; 2]; 256], Some(recipe)).unwrap();
        let imported = Asset::from_frames("Import".into(), vec![[0.3; 2]; 256], None).unwrap();
        let mut assets = vec![root, variation, imported];
        assert_eq!(lineage(&assets, 1), vec![0, 1]);
        assert!(lineage(&assets, 2).is_empty());
        assert!(lineage(&assets, 99).is_empty());
        let own_id = assets[1].id.clone();
        assets[1].recipe.as_mut().unwrap().parent = Some(own_id);
        assert_eq!(lineage(&assets, 1), vec![1]);
    }
}
