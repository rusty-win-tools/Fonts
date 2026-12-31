use super::*;
use catalog::SCRIPTS;

const SOURCES: [&str; 6] = [
    "All faces",
    "Installed",
    "Local files",
    "Favorites",
    "Active",
    "Collection",
];
const KINDS: [&str; 6] = [
    "Any style",
    "Monospace",
    "Variable",
    "Italic",
    "Bold",
    "Light",
];
const SORTS: [&str; 4] = ["Family", "Weight", "Glyph count", "File size"];

impl Fonts {
    pub(super) fn visible(&self) -> Vec<usize> {
        let filter = &self.filter;
        let query = filter.query.to_lowercase();
        let tokens: Vec<_> = query.split_whitespace().collect();
        let collection = self.org.collections.get(self.collection);
        let mut ids: Vec<_> = self
            .catalog
            .fonts
            .iter()
            .enumerate()
            .filter(|(_, font)| {
                let source = match filter.source {
                    1 => font.installed,
                    2 => !font.installed,
                    3 => self.org.favorites.contains(&font.key),
                    4 => self.is_active(font),
                    5 => collection.is_some_and(|g| g.members.contains(&font.key)),
                    _ => true,
                };
                let style = match filter.kind {
                    1 => font.mono,
                    2 => !font.axes.is_empty(),
                    3 => font.italic,
                    4 => font.weight >= 700,
                    5 => font.weight <= 350,
                    _ => true,
                };
                source
                    && style
                    && (filter.script == 0 || font.supports(filter.script - 1))
                    && tokens.iter().all(|s| font.search.contains(s))
            })
            .map(|(i, _)| i)
            .collect();
        match filter.sort {
            1 => ids.sort_by_key(|&i| self.catalog.fonts[i].weight),
            2 => ids.sort_by_key(|&i| std::cmp::Reverse(self.catalog.fonts[i].glyphs)),
            3 => ids.sort_by_key(|&i| std::cmp::Reverse(self.catalog.fonts[i].bytes)),
            _ => {}
        }
        ids
    }

    pub(super) fn add_controls(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        ui.add_enabled_ui(self.indexing.is_none(), |ui| {
            if p::primary(ui, t, "Add fonts")
                .on_hover_text("Open local files without installing (Ctrl+O)")
                .clicked()
            {
                self.browse(ui.ctx(), false);
            }
            if ui
                .button("Folder")
                .on_hover_text("Read a local folder and subfolders (Ctrl+Shift+O)")
                .clicked()
            {
                self.browse(ui.ctx(), true);
            }
            if p::glyph_button(ui, "\u{e72c}", "Refresh installed and local files").clicked() {
                self.scan(ui.ctx(), Vec::new(), true);
            }
        });
    }

    fn filters(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            p::search(
                ui,
                &mut self.filter.query,
                "Family, style, maker, file…",
                (ui.available_width() - 515.).max(124.),
            );
            let name = if self.filter.source == 5 {
                self.org
                    .collections
                    .get(self.collection)
                    .map_or("Collection", |g| g.name.as_str())
            } else {
                SOURCES[self.filter.source]
            };
            ComboBox::from_id_salt("source")
                .width(111.)
                .truncate()
                .selected_text(name)
                .show_ui(ui, |ui| {
                    for (i, label) in SOURCES.iter().take(5).enumerate() {
                        ui.selectable_value(&mut self.filter.source, i, *label);
                    }
                    if !self.org.collections.is_empty() {
                        ui.separator();
                    }
                    for (i, c) in self.org.collections.iter().enumerate() {
                        if ui
                            .selectable_label(
                                self.filter.source == 5 && self.collection == i,
                                &c.name,
                            )
                            .clicked()
                        {
                            self.filter.source = 5;
                            self.collection = i;
                        }
                    }
                });
            ComboBox::from_id_salt("kind")
                .width(104.)
                .selected_text(KINDS[self.filter.kind])
                .show_ui(ui, |ui| {
                    for (i, name) in KINDS.iter().enumerate() {
                        ui.selectable_value(&mut self.filter.kind, i, *name);
                    }
                });
            let script = if self.filter.script == 0 {
                "Any script"
            } else {
                SCRIPTS[self.filter.script - 1].0
            };
            ComboBox::from_id_salt("script")
                .width(109.)
                .selected_text(script)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.filter.script, 0, "Any script");
                    for (i, (name, sample)) in SCRIPTS.iter().enumerate() {
                        ui.selectable_value(&mut self.filter.script, i + 1, *name)
                            .on_hover_text(format!("Contains {sample}"));
                    }
                })
                .response
                .on_hover_text("Checks a representative character sample, not the whole script");
            ComboBox::from_id_salt("sort")
                .width(106.)
                .selected_text(SORTS[self.filter.sort])
                .show_ui(ui, |ui| {
                    for (i, name) in SORTS.iter().enumerate() {
                        ui.selectable_value(&mut self.filter.sort, i, *name);
                    }
                });
            if p::glyph_button(ui, "\u{e711}", "Clear all filters").clicked() {
                self.filter = Filter::default();
            }
        });
    }

    pub(super) fn favorite_button(&mut self, ui: &mut Ui, font: &Font) {
        let selected = self.org.favorites.contains(&font.key);
        let (symbol, label) = if selected {
            ("\u{e735}", "Remove favorite (Ctrl+D)")
        } else {
            ("\u{e734}", "Favorite (Ctrl+D)")
        };
        if p::glyph_button(ui, symbol, label).clicked() {
            self.star(font);
        }
    }

    pub(super) fn compare_button(&mut self, ui: &mut Ui, font: &Font) {
        let compared = self.compare.contains(&font.key);
        if ui
            .selectable_label(compared, if compared { "Compared" } else { "Compare +" })
            .on_hover_text("Toggle comparison (Ctrl+E)")
            .clicked()
        {
            self.toggle_compare(font);
        }
    }

    fn card(&mut self, ui: &mut Ui, i: usize, size: u16, height: f32) {
        let t = self.shell.t;
        let font = self.catalog.fonts[i].clone();
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let selected = self.selected == i;
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, font.title())
        });
        let stroke = if selected || response.has_focus() {
            t.accent
        } else {
            t.line
        };
        let bg = if self.inverse {
            t.ink
        } else if selected {
            t.hover
        } else if response.hovered() {
            t.surface
        } else {
            t.panel
        };
        ui.painter()
            .rect(rect, 10, bg, (1., stroke), StrokeKind::Inside);
        if selected {
            ui.painter().rect_filled(
                Rect::from_min_size(rect.min + vec2(0., 15.), vec2(3., height - 30.)),
                3,
                t.accent,
            );
        }
        let ink = if self.inverse { t.panel } else { t.ink };
        let sub = if self.inverse { t.base } else { t.sub };
        let line =
            |dy| Rect::from_min_size(rect.min + vec2(15., dy), vec2(rect.width() - 197., 21.));
        p::text(ui, line(7.), &font.title(), p::bold(16.), ink, Align::Min);
        let origin = if self.is_active(&font) {
            "Active"
        } else {
            font.source()
        };
        let mut details = format!(
            "{origin}   /   {}   /   {} glyphs   /   {}",
            font.weight, font.glyphs, font.outline
        );
        if font.mono {
            details.push_str("   /   Mono");
        }
        if !font.axes.is_empty() {
            details.push_str("   /   Variable");
        }
        p::text(
            ui,
            line(29.),
            &details,
            FontId::proportional(13.),
            sub,
            Align::Min,
        );
        let star = Rect::from_min_size(pos2(rect.right() - 159., rect.top() + 9.), vec2(36., 36.));
        let favorite = self.org.favorites.contains(&font.key);
        if ui
            .place(
                star,
                Button::new(
                    RichText::new(if favorite { "\u{e735}" } else { "\u{e734}" })
                        .font(p::symbol(16.))
                        .color(if favorite { t.accent } else { t.sub }),
                ),
            )
            .on_hover_text("Toggle favorite")
            .clicked()
        {
            self.star(&font);
        }
        let compare =
            Rect::from_min_size(pos2(rect.right() - 115., rect.top() + 9.), vec2(104., 36.));
        let compared = self.compare.contains(&font.key);
        if ui
            .place(
                compare,
                Button::new(if compared { "Compared" } else { "Compare +" }).selected(compared),
            )
            .on_hover_text("Toggle comparison")
            .clicked()
        {
            self.toggle_compare(&font);
        }
        let proof = Rect::from_min_max(rect.min + vec2(12., 51.), rect.max - vec2(12., 6.));
        self.draw_text(ui, proof, &font, size, 1, ink);
        let response = response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!(
                "{}\nOpen specimen • right-click for more",
                font.path.display()
            ));
        if response.clicked() {
            self.selected = i;
            self.page = 1;
        }
        response.context_menu(|ui| {
            if ui.button("Inspect specimen").clicked() {
                self.selected = i;
                self.page = 1;
                ui.close();
            }
            if ui.button("Browse glyphs").clicked() {
                self.selected = i;
                self.page = 3;
                ui.close();
            }
            if ui.button("Copy family name").clicked() {
                ui.ctx().copy_text(font.family.clone());
                ui.close();
            }
            if ui.button("Add to collection…").clicked() {
                self.selected = i;
                self.page = 4;
                ui.close();
            }
            self.activate_button(ui, &font);
        });
    }

    pub(super) fn library(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        p::header(ui, "Library", |ui| self.add_controls(ui));
        self.status(ui);
        if self.catalog.fonts.is_empty() {
            if self.indexing.is_some() {
                p::empty(
                    ui,
                    t,
                    "\u{e8d2}",
                    "Reading installed fonts",
                    "Building the library on this device. No fonts are being activated.",
                );
            } else {
                p::empty(
                    ui,
                    t,
                    "\u{e8d2}",
                    "Drop local fonts or a folder here",
                    "Preview TTF, OTF, TTC and OTC files without installing. Refresh to rebuild the installed list.",
                );
            }
            return;
        }
        self.filters(ui);
        let visible = self.visible();
        ui.horizontal_wrapped(|ui| {
            let single = !self.sample.text.contains('\n');
            let width = (ui.available_width() - 305.).max(140.);
            if single {
                ui.add(
                    TextEdit::singleline(&mut self.sample.text)
                        .desired_width(width)
                        .char_limit(600)
                        .hint_text("Type a specimen"),
                );
            } else if ui
                .add_sized([width, 36.], Button::new("Edit multiline specimen…"))
                .clicked()
            {
                self.page = 1;
            }
            self.sample_menu(ui);
            ui.add(Slider::new(&mut self.sample.size, 12..=120).suffix(" px"));
            p::badge(ui, t, &format!("{}", visible.len()));
        });
        if visible.is_empty() {
            p::empty(
                ui,
                t,
                "\u{e721}",
                "No matching faces",
                "Try fewer keywords, a different script or a broader source.",
            );
            if ui.button("Show all").clicked() {
                self.filter = Filter::default();
            }
            return;
        }
        let size = self.sample.size;
        let h = 57. + (size as f32 * 1.42).ceil();
        let mut scroll = ScrollArea::vertical().id_salt((
            "library",
            self.filter.source,
            self.filter.kind,
            self.filter.script,
            self.collection,
            self.filter.sort,
        ));
        if self.scroll_to {
            if let Some(i) = visible.iter().position(|&i| i == self.selected) {
                scroll = scroll.vertical_scroll_offset(
                    ((h + 7.) * i as f32 + h / 2. - ui.available_height() / 2.).max(0.),
                );
            }
            self.scroll_to = false;
        }
        scroll.show_rows(ui, h, visible.len(), |ui, range| {
            for row in range {
                self.card(ui, visible[row], size, h);
            }
        });
    }

    pub(super) fn collections(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        p::header(ui, "Collections", |ui| {
            if p::primary(ui, t, "New collection").clicked() {
                self.name_input.clear();
                self.dialog = Some(Dialog::Name(None));
            }
            if ui.button("Favorites").clicked() {
                self.filter = Filter {
                    source: 3,
                    ..Filter::default()
                };
                self.page = 0;
            }
        });
        self.status(ui);
        ScrollArea::vertical().id_salt("organize").show(ui,|ui|{
            if self.org.collections.is_empty(){
                p::empty(ui,t,"\u{e8b7}","Build a type library","Create a collection for a project or client. Membership follows the same file contents, even when a font is moved.");
            } else {
                let i=self.collection;
                ui.horizontal_wrapped(|ui| {
                    ComboBox::from_id_salt("group").width(200.).truncate().selected_text(&self.org.collections[i].name).show_ui(ui,|ui| {
                        for (i,group) in self.org.collections.iter().enumerate(){ui.selectable_value(&mut self.collection,i,&group.name);}
                    });
                    let i=self.collection;
                    if ui.button("Rename").clicked(){self.name_input=self.org.collections[i].name.clone();self.dialog=Some(Dialog::Name(Some(i)));}
                    if ui.button("Delete…").clicked(){self.dialog=Some(Dialog::Delete(i));}
                    if ui.button("View in library").clicked(){self.filter=Filter{source:5,..Filter::default()};self.page=0;}
                });
                let i=self.collection;
                let current=self.font();
                p::panel(ui,t,|ui|{
                    if let Some(font)=&current {
                        ui.add(Label::new(p::section(font.title())).truncate());
                        ui.horizontal_wrapped(|ui| {
                            let added=self.org.collections[i].members.contains(&font.key);
                            if ui.button(if added{"Remove selected"}else{"Add selected"}).clicked(){
                                toggle(&mut self.org.collections[i].members,font.key.clone());
                                self.mark_changed();
                            }
                            if ui.add_enabled(!self.compare.is_empty(),Button::new("Add compared faces")).clicked(){
                                self.org.collections[i].members.extend(self.compare.iter().cloned());
                                self.mark_changed();
                            }
                            if ui.button("Choose in library").clicked(){self.filter=Filter::default();self.page=0;}
                        });
                    }
                    let members=&self.org.collections[i].members;
                    let available=self.catalog.fonts.iter().filter(|f|members.contains(&f.key)).count();
                    ui.label(p::small(t,format!("{available} available   /   {} not loaded. Re-add local files to reconnect.",members.len()-available)));
                });
                let members=self.org.collections[i].members.clone();
                for i in 0..self.catalog.fonts.len() {
                    let font=self.catalog.fonts[i].clone();
                    if members.contains(&font.key) && p::item(ui,t,&font.title(),&format!("{}   •   {} glyphs",font.source(),font.glyphs),self.selected==i).clicked(){self.selected=i;}
                }
            }
            ui.add_space(6.);
            p::panel(ui,t,|ui| {
                ui.label(p::section("Reopen at launch"));
                ui.label(p::small(t,"Choose this option on a local specimen to remember its path. Reopening never activates a font."));
                let mut remove=None;
                for path in &self.org.remembered {
                    ui.horizontal(|ui| {
                        if ui.small_button("Forget path").clicked(){remove=Some(path.clone());}
                        ui.add(Label::new(path.display().to_string()).truncate()).on_hover_text(path.display().to_string());
                    });
                }
                if let Some(path)=remove{self.org.remembered.remove(&path);self.mark_changed();}
            });
        });
    }

    pub(super) fn active_tab(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        p::header(ui, "Active fonts", |ui| {
            if ui
                .add_enabled(
                    !self.busy() && !self.active().is_empty(),
                    Button::new("Deactivate all…"),
                )
                .clicked()
            {
                self.dialog = Some(Dialog::DeactivateAll);
            }
            if ui.button("Local files").clicked() {
                self.page = 0;
                self.filter = Filter {
                    source: 2,
                    ..Filter::default()
                };
            }
        });
        self.status(ui);
        ScrollArea::vertical().id_salt("session").show(ui,|ui|{
            p::panel(ui,t,|ui| {
                ui.label(p::section("This Windows session only"));
                ui.label(p::small(t,"Activation makes an entire trusted local file available to other apps. Nothing is installed permanently. Keep Fonts open while you work. Close documents that use these fonts before deactivating."));
                ui.label(p::small(t,"Some apps cache their font list or use a private catalog. Reopen them to refresh. After a crash, sign out of Windows if a temporary font remains."));
                if let Some(font)=self.font().filter(|f|!f.installed) {
                    ui.horizontal(|ui| {
                        self.activate_button(ui,&font);
                        ui.add(Label::new(font.title()).truncate());
                    });
                }
            });
            if self.active().is_empty() {
                p::empty(ui,t,"\u{e945}","No temporary fonts","Previewing and comparing are private to Fonts. Open a local file in Specimen and choose Activate to share it temporarily.");
            }
            for entry in self.active().to_vec() {
                p::panel(ui,t,|ui| {
                    ui.horizontal(|ui|{
                        if ui.add_enabled(!self.busy(),Button::new("Deactivate")).clicked(){self.request(ui.ctx(),Command::Remove(entry.font.path.clone()));}
                        if ui.button("Inspect").clicked(){self.open(&entry.font.key,1);}
                        ui.add(Label::new(p::section(&entry.font.family)).truncate());
                        p::badge(ui,t,&format!("{} faces",entry.count));
                    });
                    ui.add(Label::new(p::small(t,entry.font.path.display().to_string())).wrap());
                });
            }
        });
    }
}
