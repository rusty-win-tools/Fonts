#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod activation;
mod catalog;
mod glyphs;
mod library;
mod organizer;
mod proof;
mod render;
#[cfg(test)]
mod tests;
mod work;

use activation::{Active, Command, Session};
use anyhow::{Context as _, Result};
use catalog::{Catalog, Font};
use glyphs::GlyphBrowser;
use organizer::{Organizer, toggle};
use pulse_ui::{self as p, Shell, eframe, egui::*};
use render::{Renderer, Request, Sample};
use std::{collections::HashMap, fs, path::PathBuf, sync::Arc};
use work::Task;

fn main() {
    p::run("Fonts", |cc, shell| Fonts::new(&cc.egui_ctx, shell));
}

enum Dialog {
    Activate(Arc<Font>),
    Forget(Arc<Font>),
    DeactivateAll,
    Name(Option<usize>),
    Delete(usize),
    Archive,
    Unsaved,
    Cleanup(String),
}

#[derive(Default)]
struct Filter {
    query: String,
    source: usize,
    kind: usize,
    script: usize,
    sort: usize,
}

struct Fonts {
    shell: Shell,
    page: usize,
    catalog: Catalog,
    indexing: Option<Task<Catalog>>,
    refreshing: bool,
    selected: usize,
    filter: Filter,
    compare: Vec<String>,
    two_columns: bool,
    sample: Sample,
    inverse: bool,
    waterfall: bool,
    axes: HashMap<String, Vec<f32>>,
    renderer: Renderer,
    glyphs: GlyphBrowser,
    org: Organizer,
    collection: usize,
    name_input: String,
    settings_problem: Option<String>,
    protected: bool,
    changed: bool,
    session: Option<Session>,
    dialog: Option<Dialog>,
    show_issues: bool,
    last_error: Option<String>,
    closing: bool,
    exit: bool,
    scroll_to: bool,
}

impl Fonts {
    fn new(ctx: &Context, shell: Shell) -> Self {
        let (org, problem) = match Organizer::load(&shell.dir.join("library.json")) {
            Ok(org) => (org, None),
            Err(e) => (
                Organizer::default(),
                Some(format!("Your existing library is protected. {e:#}")),
            ),
        };
        let protected = problem.is_some();
        let mut app = Self {
            shell,
            page: 0,
            catalog: Catalog::default(),
            indexing: None,
            refreshing: false,
            selected: 0,
            filter: Filter::default(),
            compare: Vec::new(),
            two_columns: false,
            sample: Sample::default(),
            inverse: false,
            waterfall: false,
            axes: HashMap::new(),
            renderer: Renderer::default(),
            glyphs: GlyphBrowser::default(),
            org,
            collection: 0,
            name_input: String::new(),
            settings_problem: problem,
            protected,
            changed: false,
            session: None,
            dialog: None,
            show_issues: protected,
            last_error: None,
            closing: false,
            exit: false,
            scroll_to: false,
        };
        app.scan(ctx, Vec::new(), true);
        app
    }

    fn error(&mut self, message: impl Into<String>) {
        self.last_error = Some(message.into());
        self.show_issues = true;
    }

    fn scan(&mut self, ctx: &Context, mut paths: Vec<PathBuf>, system: bool) {
        if self.indexing.is_some() {
            self.shell
                .notice("Finish or cancel indexing before adding more files.");
            return;
        }
        let existing = if system {
            paths.extend(self.catalog.locals());
            Vec::new()
        } else {
            self.catalog.fonts.clone()
        };
        let remembered = self.org.remembered.clone();
        self.refreshing = system;
        match Task::new(ctx, move |ctl| {
            let mut failures = Vec::new();
            if system {
                for path in remembered {
                    match catalog::check_file(&path) {
                        Ok(()) => paths.push(path),
                        Err(e) => {
                            failures.push(format!("Remembered file {} • {e:#}", path.display()))
                        }
                    }
                }
            }
            let mut result = catalog::scan(existing, paths, system, ctl);
            result.failures += failures.len();
            result.issues.extend(failures.into_iter().take(120));
            Ok(result)
        }) {
            Ok(job) => self.indexing = Some(job),
            Err(e) => self.error(e.to_string()),
        }
    }

    fn browse(&mut self, ctx: &Context, folder: bool) {
        let result = if folder {
            rfd::FileDialog::new().pick_folder().map(|p| vec![p])
        } else {
            rfd::FileDialog::new()
                .add_filter("Font files", catalog::EXTENSIONS)
                .pick_files()
        };
        if let Some(paths) = result {
            self.scan(ctx, paths, false);
        }
    }

    fn complete_scan(&mut self, result: Catalog) {
        if result.stopped && self.refreshing && !self.catalog.fonts.is_empty() {
            self.shell
                .notice("Refresh cancelled. Kept the current library.");
            return;
        }
        let current = self.font().map(|f| f.key.clone());
        let new = if self.refreshing {
            None
        } else {
            let known: std::collections::HashSet<_> =
                self.catalog.fonts.iter().map(|f| &f.key).collect();
            result
                .fonts
                .iter()
                .find(|f| !known.contains(&f.key))
                .map(|f| f.key.clone())
        };
        if new.is_some() {
            self.filter = Filter {
                source: 2,
                ..Filter::default()
            };
            self.page = 0;
        }
        let added = result.fonts.len().saturating_sub(self.catalog.fonts.len());
        let key = new.or(current);
        self.catalog = result;
        self.selected = self
            .catalog
            .fonts
            .iter()
            .position(|f| Some(&f.key) == key.as_ref())
            .unwrap_or_default();
        self.compare
            .retain(|key| self.catalog.lookup(key).is_some());
        self.axes
            .retain(|key, _| self.catalog.lookup(key).is_some());
        if self.refreshing {
            self.renderer = Renderer::default();
            self.glyphs = GlyphBrowser::default();
        }
        self.scroll_to = true;
        if !self.refreshing || self.catalog.stopped {
            self.shell.notice(format!(
                "{}{} faces added  •  {} duplicate faces skipped",
                if self.catalog.stopped {
                    "Stopped  •  "
                } else {
                    ""
                },
                added,
                self.catalog.copies
            ));
        }
    }

    fn save(&mut self) {
        if !self.changed || self.protected {
            return;
        }
        match self.org.save(&self.shell.dir.join("library.json")) {
            Ok(()) => {
                self.changed = false;
                self.settings_problem = None;
            }
            Err(e) => {
                self.settings_problem = Some(format!("Changes are in memory only. {e:#}"));
                self.show_issues = true;
            }
        }
    }

    fn archive(&mut self) -> Result<()> {
        let path = self.shell.dir.join("library.json");
        for n in 1..=100 {
            let backup = self.shell.dir.join(format!("library.backup-{n}.json"));
            match fs::hard_link(&path, &backup) {
                Ok(()) => {
                    self.protected = false;
                    self.changed = true;
                    self.settings_problem = None;
                    self.save();
                    self.shell
                        .notice(format!("Preserved the old file as {}", backup.display()));
                    return Ok(());
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        anyhow::bail!("Too many library backups. Check the app data folder.")
    }

    fn mark_changed(&mut self) {
        self.changed = true;
        if self.protected {
            self.show_issues = true;
        } else {
            self.save();
        }
    }

    fn font(&self) -> Option<Arc<Font>> {
        self.catalog.fonts.get(self.selected).cloned()
    }

    fn active(&self) -> &[Active] {
        self.session.as_ref().map_or(&[], |s| s.active.as_slice())
    }
    fn is_active(&self, font: &Font) -> bool {
        self.active().iter().any(|a| a.font.hash == font.hash)
    }
    fn busy(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.busy)
    }

    fn request(&mut self, ctx: &Context, command: Command) {
        let submit = || -> Result<()> {
            if self.session.is_none() {
                self.session = Some(Session::new(ctx)?);
            }
            self.session
                .as_mut()
                .context("No font session")?
                .request(command)?;
            Ok(())
        };
        if let Err(e) = submit() {
            self.closing = false;
            self.error(e.to_string());
        }
    }

    fn activate_button(&mut self, ui: &mut Ui, font: &Arc<Font>) {
        if font.installed {
            p::badge(ui, self.shell.t, "Installed");
            return;
        }
        let active = self
            .active()
            .iter()
            .find(|a| a.font.hash == font.hash)
            .map(|a| a.font.path.clone());
        let label = if active.is_some() {
            "Deactivate"
        } else {
            "Activate…"
        };
        if ui.add_enabled(!self.busy(), Button::new(label)).clicked() {
            if let Some(path) = active {
                self.request(ui.ctx(), Command::Remove(path));
            } else {
                self.dialog = Some(Dialog::Activate(font.clone()));
            }
        }
    }

    fn poll(&mut self, ctx: &Context) {
        self.renderer.tick(ctx);
        if let Some(task) = &mut self.indexing
            && let Some(result) = task.poll()
        {
            self.indexing = None;
            match result {
                Ok(catalog) => self.complete_scan(catalog),
                Err(e) => self.error(format!("Could not build the library. {e:#}")),
            }
        }
        if let Some(session) = &mut self.session
            && let Some(result) = session.poll()
        {
            match result {
                Ok(message) => self.shell.notice(message),
                Err(e) if self.closing && !session.active.is_empty() => {
                    self.closing = false;
                    self.dialog = Some(Dialog::Cleanup(e.to_string()));
                }
                Err(e) => self.error(format!("{e:#}")),
            }
        }
    }

    fn toggle_compare(&mut self, font: &Font) {
        if let Some(i) = self.compare.iter().position(|key| *key == font.key) {
            self.compare.remove(i);
        } else if self.compare.len() >= 8 {
            self.shell
                .notice("Compare up to eight faces. Remove one first.");
        } else {
            self.compare.push(font.key.clone());
        }
    }

    fn star(&mut self, font: &Font) {
        toggle(&mut self.org.favorites, font.key.clone());
        self.mark_changed();
    }

    fn open(&mut self, key: &str, page: usize) {
        if let Some(i) = self.catalog.fonts.iter().position(|f| f.key == key) {
            self.selected = i;
            self.page = page;
            self.scroll_to = true;
        }
    }

    fn step(&mut self, delta: isize) {
        let visible = self.visible();
        if visible.is_empty() {
            return;
        }
        let next = visible
            .iter()
            .position(|&i| i == self.selected)
            .map(|i| i.saturating_add_signed(delta).min(visible.len() - 1))
            .unwrap_or(0);
        self.selected = visible[next];
        self.scroll_to = true;
    }

    fn keys(&mut self, ctx: &Context) {
        let pressed = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        if self.indexing.is_none() {
            if pressed(Modifiers::CTRL | Modifiers::SHIFT, Key::O) {
                self.browse(ctx, true);
            } else if pressed(Modifiers::CTRL, Key::O) {
                self.browse(ctx, false);
            }
        }
        if pressed(Modifiers::CTRL, Key::L) {
            self.page = 0;
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::F)) && self.page != 3 {
            self.page = 0;
        }
        if pressed(Modifiers::ALT, Key::ArrowLeft) {
            self.step(-1);
        }
        if pressed(Modifiers::ALT, Key::ArrowRight) {
            self.step(1);
        }
        if let Some(font) = self.font() {
            if pressed(Modifiers::CTRL, Key::D) {
                self.star(&font);
            }
            if pressed(Modifiers::CTRL, Key::E) {
                self.toggle_compare(&font);
            }
            if pressed(Modifiers::CTRL, Key::G) {
                self.page = 3;
            }
            if pressed(Modifiers::CTRL, Key::Enter) {
                self.page = 1;
            }
        }
    }

    fn status(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        ui.horizontal(|ui| {
            if let Some(task) = &self.indexing {
                ui.spinner();
                if ui.small_button("Cancel").clicked() {
                    task.ctl.stop();
                }
                ui.add(Label::new(p::small(t, &task.status)).truncate());
                return;
            }
            if self.busy() {
                ui.spinner();
                ui.label(p::small(t, "Updating Windows font resources…"));
                return;
            }
            let problems = self.catalog.failures
                + usize::from(self.settings_problem.is_some())
                + usize::from(self.last_error.is_some());
            if problems > 0
                && ui
                    .small_button(RichText::new(format!("{problems} issues")).color(t.warning))
                    .clicked()
            {
                self.show_issues = true;
            }
            if ui
                .small_button(format!("{} active", self.active().len()))
                .clicked()
            {
                self.page = 5;
            }
            if ui
                .small_button(format!("Compare  {}", self.compare.len()))
                .clicked()
            {
                self.page = 2;
            }
            ui.add(
                Label::new(p::small(
                    t,
                    format!(
                        "{} faces   /   {} favorites   /   {} duplicates skipped",
                        self.catalog.fonts.len(),
                        self.org.favorites.len(),
                        self.catalog.copies
                    ),
                ))
                .truncate(),
            );
        });
    }

    fn issue_dialog(&mut self, ctx: &Context) {
        if !self.show_issues {
            return;
        }
        let mut open = true;
        Window::new("Library • Details").open(&mut open).default_width(498.).collapsible(false).show(ctx,|ui|{
            ScrollArea::vertical().max_height(310.).show(ui,|ui| {
                if let Some(e)=&self.settings_problem {
                    ui.label(p::section("Organizer"));
                    ui.add(Label::new(e).wrap());
                    if self.protected {
                        if ui.button("Preserve old file and reset…").clicked(){self.dialog=Some(Dialog::Archive);}
                    } else if ui.button("Retry save").clicked(){self.save();}
                }
                if let Some(e)=&self.last_error {
                    ui.label(p::section("Last action"));
                    ui.add(Label::new(e).wrap());
                    if ui.button("Dismiss error").clicked(){self.last_error=None;}
                }
                if !self.catalog.issues.is_empty(){
                    ui.label(p::section(format!("{} indexing issues",self.catalog.failures)));
                    ui.label("Check file permissions or use a supported local font. Refresh to retry.");
                    for e in &self.catalog.issues {ui.add(Label::new(e).wrap());}
                }
            });
        });
        self.show_issues = open;
    }

    fn dialogs(&mut self, ctx: &Context) {
        let t = self.shell.t;
        if ctx.input(|i| i.viewport().close_requested())
            && !self.exit
            && (self.changed || self.busy() || !self.active().is_empty())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if self.changed {
                self.dialog = Some(Dialog::Unsaved);
            } else {
                self.closing = true;
            }
        }
        if self.closing && !self.busy() {
            if self.active().is_empty() {
                self.exit = true;
            } else {
                self.request(ctx, Command::Clear);
            }
        }
        if self.exit {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        let (title,description,go)=match &dialog {
            Dialog::Activate(font)=>("Activate this file?",format!("Only activate a trusted font you have permission to use. Windows will make all {} face(s) in this file available to other apps until you deactivate or close Fonts. No permanent install.\n\n{}\n{}",font.file_faces,font.title(),font.path.display()),"Activate temporarily"),
            Dialog::Forget(font)=>("Remove local file?",format!("Remove all faces from {} from this library and stop reopening it. This does not delete the file or collection membership.",font.path.display()),"Remove"),
            Dialog::DeactivateAll=>("Deactivate all?",format!("Release all {} files added in this session. Apps using them may switch typefaces.",self.active().len()),"Deactivate all"),
            Dialog::Name(index)=>(if index.is_some(){"Rename collection"}else{"New collection"},"Choose a unique name. Collections reference faces, not copies of font files.".into(),"Save"),
            Dialog::Delete(_)=>("Delete collection?","The membership list will be removed. Fonts and other collections are not affected.".into(),"Delete"),
            Dialog::Archive=>("Reset organizer?","Keep an archived copy of the unreadable library file and save the current in-memory organizer as a new library.".into(),"Archive and reset"),
            Dialog::Unsaved=>("Unsaved organizer changes","The library could not be saved. Cancel to retry from Details or close without saving these changes.".into(),"Close without saving"),
            Dialog::Cleanup(reason)=>("Windows could not release fonts",format!("{reason}\n\nClose apps using the fonts and retry. If you close anyway, you may need to sign out of Windows."),"Retry"),
        };
        let mut yes = false;
        let mut force = false;
        let closed = p::dialog(ctx, t, title, |ui| {
            ScrollArea::vertical()
                .id_salt("explanation")
                .max_height(205.)
                .show(ui, |ui| {
                    ui.add(Label::new(description).wrap());
                });
            if matches!(dialog, Dialog::Name(_)) {
                let field = ui.add(
                    TextEdit::singleline(&mut self.name_input)
                        .char_limit(48)
                        .desired_width(400.)
                        .hint_text("Collection name"),
                );
                if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    yes = true;
                }
            }
            ui.horizontal_wrapped(|ui| {
                yes |= p::primary(ui, t, go).clicked();
                if matches!(dialog, Dialog::Cleanup(_)) && ui.button("Close anyway").clicked() {
                    force = true;
                }
                ui.button("Cancel").clicked() || yes || force
            })
            .inner
        });
        if force {
            self.exit = true;
            ctx.request_repaint();
            return;
        }
        if !closed {
            self.dialog = Some(dialog);
            return;
        }
        if !yes {
            return;
        }
        match dialog {
            Dialog::Activate(font) => self.request(ctx, Command::Activate(font)),
            Dialog::Forget(font) => {
                if self.is_active(&font) {
                    self.shell.notice("Deactivate this file first.");
                    return;
                }
                self.catalog.fonts.retain(|f| f.path != font.path);
                self.compare
                    .retain(|key| self.catalog.lookup(key).is_some());
                self.selected = self
                    .selected
                    .min(self.catalog.fonts.len().saturating_sub(1));
                self.renderer = Renderer::default();
                self.glyphs = GlyphBrowser::default();
                if self.org.remembered.remove(&font.path) {
                    self.mark_changed();
                }
                self.page = 0;
            }
            Dialog::DeactivateAll => self.request(ctx, Command::Clear),
            Dialog::Name(index) => match self.org.name_collection(index, &self.name_input) {
                Ok(i) => {
                    self.collection = i;
                    self.mark_changed();
                }
                Err(e) => {
                    self.shell.notice(e.to_string());
                    self.dialog = Some(Dialog::Name(index));
                }
            },
            Dialog::Delete(i) => {
                if i < self.org.collections.len() {
                    self.org.collections.remove(i);
                }
                self.collection = self
                    .collection
                    .min(self.org.collections.len().saturating_sub(1));
                self.filter.source = 0;
                self.mark_changed();
            }
            Dialog::Archive => {
                if let Err(e) = self.archive() {
                    self.error(e.to_string());
                }
            }
            Dialog::Unsaved | Dialog::Cleanup(_) => {
                self.closing = true;
                ctx.request_repaint();
            }
        }
    }
}

impl eframe::App for Fonts {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.poll(ctx);
        if self.dialog.is_none() && !self.closing {
            self.keys(ctx);
            if self.indexing.is_none() {
                let paths = p::dropped(ctx);
                if !paths.is_empty() {
                    self.scan(ctx, paths, false);
                }
            } else if ctx.input(|i| !i.raw.dropped_files.is_empty()) {
                self.shell
                    .notice("Finish or cancel indexing before adding more files.");
            }
        }
        let old = self.page;
        self.shell.nav(
            ctx,
            &mut self.page,
            &[
                ("\u{e8d2}", "Library"),
                ("\u{e8d3}", "Specimen"),
                ("\u{e7c4}", "Compare"),
                ("\u{e80a}", "Glyphs"),
                ("\u{e8b7}", "Collections"),
                ("\u{e945}", "Active fonts"),
            ],
            "Ctrl+O  Open fonts\nCtrl+D  Favorite\nCtrl+E  Compare",
        );
        if old != self.page {
            self.scroll_to = true;
        }
        p::body(self.shell.t).show(ctx, |ui| {
            if self.closing {
                ui.disable();
            }
            ui.spacing_mut().item_spacing.y = 7.;
            match self.page {
                0 => self.library(ui),
                1 => self.specimen(ui),
                2 => self.comparison(ui),
                3 => self.characters(ui),
                4 => self.collections(ui),
                _ => self.active_tab(ui),
            }
        });
        self.issue_dialog(ctx);
        self.dialogs(ctx);
        self.shell.finish(ctx);
    }
}
