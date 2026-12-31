use super::*;

const PRESETS: [(&str, &str); 6] = [
    ("Sentence", "Bright ideas, bold letters. 0123456789"),
    (
        "Alphabet",
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ\nabcdefghijklmnopqrstuvwxyz",
    ),
    ("Numerals", "0123456789  $8,420.15  −12.5%  09:45"),
    ("Spacing", "AVATAR  To  Wa  Yo  fi  ffi  office  affable"),
    ("Code", "fn scale(px: f32) -> f32 { px * 1.25 }"),
    (
        "Languages",
        "Café · Straße · Łódź\nΑθήνα · Москва\nمرحبا بالعالم\n東京 · 서울",
    ),
];

impl Fonts {
    pub(super) fn sample_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("Samples", |ui| {
            for (name, text) in PRESETS {
                if ui.button(name).clicked() {
                    self.sample.text = text.into();
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Save current specimen").clicked() {
                match self.org.save_sample(&self.sample.text) {
                    Ok(()) => self.mark_changed(),
                    Err(e) => self.shell.notice(e.to_string()),
                }
                ui.close();
            }
            let mut remove = None;
            for (i, s) in self.org.samples.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui
                        .small_button("−")
                        .on_hover_text("Remove saved specimen")
                        .clicked()
                    {
                        remove = Some(i);
                    }
                    let text = s
                        .lines()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(24)
                        .collect::<String>();
                    if ui.button(text).clicked() {
                        self.sample.text = s.clone();
                        ui.close();
                    }
                });
            }
            if let Some(i) = remove {
                self.org.samples.remove(i);
                self.mark_changed();
            }
        });
    }

    fn sample_bar(&mut self, ui: &mut Ui) {
        ui.horizontal_top(|ui| {
            let width = (ui.available_width() - 138.).max(150.);
            ScrollArea::vertical()
                .max_width(width)
                .max_height(62.)
                .id_salt("sample-input")
                .show(ui, |ui| {
                    ui.add(
                        TextEdit::multiline(&mut self.sample.text)
                            .char_limit(600)
                            .desired_width(width - 18.)
                            .desired_rows(2)
                            .hint_text("Your specimen, up to 600 characters")
                            .margin(Margin::symmetric(8, 7)),
                    );
                });
            self.sample_menu(ui);
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().slider_width = 92.;
            ui.add(Slider::new(&mut self.sample.size, 12..=120).suffix(" px"))
                .on_hover_text("Specimen size");
            ui.add(Slider::new(&mut self.sample.tracking, -80..=200).text("Track"))
                .on_hover_text("Letter spacing in thousandths of an em");
            ui.checkbox(&mut self.sample.kern, "Kern");
            ui.checkbox(&mut self.sample.ligatures, "Ligatures");
            ui.checkbox(&mut self.inverse, "Reverse");
        });
    }

    pub(super) fn draw_text(
        &mut self,
        ui: &Ui,
        rect: Rect,
        font: &Arc<Font>,
        size: u16,
        rows: u32,
        ink: Color32,
    ) -> Option<render::Stamp> {
        if !ui.is_rect_visible(rect) {
            return None;
        }
        if self.sample.text.trim().is_empty() {
            p::text(
                ui,
                rect,
                "Enter a specimen above",
                p::bold(14.),
                ink,
                Align::Min,
            );
            return None;
        }
        let mut sample = self.sample.clone();
        sample.size = size;
        let layout = render::Layout::Text {
            sample,
            width: rect.width().round() as u32,
            rows,
            density: (ui.ctx().pixels_per_point() * 100.).round() as u32,
        };
        let request = Request::new(font, layout, self.axes.get(&font.key));
        match self.renderer.request(ui.ctx(), font, request) {
            None => {
                let y = rect.center().y;
                ui.painter().hline(
                    rect.left()..=rect.left() + rect.width() * 0.33,
                    y,
                    (3., ink.gamma_multiply(0.18)),
                );
                None
            }
            Some(Err(e)) => {
                p::text(ui, rect, &e, p::bold(14.), ink, Align::Min);
                None
            }
            Some(Ok(stamp)) => {
                if stamp.ink {
                    let dimensions = stamp.texture.size_vec2();
                    let scale = 1. / ui.ctx().pixels_per_point().clamp(1., 2.);
                    let size = dimensions * scale;
                    let display =
                        Rect::from_min_size(rect.left_center() - vec2(0., size.y * 0.5), size);
                    ui.painter().with_clip_rect(rect).image(
                        stamp.texture.id(),
                        display,
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        ink,
                    );
                    if stamp.truncated {
                        ui.painter().text(
                            rect.right_bottom(),
                            Align2::RIGHT_BOTTOM,
                            "…",
                            p::bold(14.),
                            ink,
                        );
                    }
                } else {
                    p::text(
                        ui,
                        rect,
                        "No outlines for this text • try another sample or inspect Glyphs",
                        p::bold(13.),
                        ink,
                        Align::Min,
                    );
                }
                Some(stamp)
            }
        }
    }

    fn swatch(&mut self, ui: &mut Ui, font: &Arc<Font>, size: u16, rows: u32, details: bool) {
        let t = self.shell.t;
        let bg = if self.inverse { t.ink } else { t.panel };
        let ink = if self.inverse { t.panel } else { t.ink };
        let h = (size as f32 * 1.42).ceil() * rows as f32 + 20.;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        ui.painter()
            .rect(rect, 10, bg, (1., t.line), StrokeKind::Inside);
        let stamp = self.draw_text(ui, rect.shrink(10.), font, size, rows, ink);
        if details && let Some(stamp) = stamp {
            let note = if stamp.truncated {
                "  •  Preview clipped; reduce size for more text."
            } else {
                ""
            };
            if stamp.missing.is_empty() {
                ui.label(p::small(t, format!("All specimen characters mapped{note}")));
            } else {
                let list = stamp
                    .missing
                    .iter()
                    .take(8)
                    .map(|&c| format!("U+{:04X}", c as u32))
                    .collect::<Vec<_>>()
                    .join("  ");
                ui.add(
                    Label::new(
                        RichText::new(format!("{} unmapped: {list}{note}", stamp.missing.len()))
                            .size(13.)
                            .color(t.warning),
                    )
                    .truncate(),
                )
                .on_hover_text("No fallback font is substituted");
            }
        }
    }

    fn heading(&mut self, ui: &mut Ui, font: &Arc<Font>) {
        let t = self.shell.t;
        ui.horizontal(|ui| {
            if p::glyph_button(ui, "\u{e76b}", "Previous filtered face (Alt+Left)").clicked() {
                self.step(-1);
            }
            if p::glyph_button(ui, "\u{e76c}", "Next filtered face (Alt+Right)").clicked() {
                self.step(1);
            }
            let width = (ui.available_width() - 250.).max(110.);
            ui.add_sized(
                [width, 32.],
                Label::new(p::section(font.title()))
                    .halign(Align::Min)
                    .truncate(),
            )
            .on_hover_text(font.title());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.activate_button(ui, font);
                if self.page == 3 {
                    if ui.button("Specimen").clicked() {
                        self.page = 1;
                    }
                } else if ui.button("Glyphs").clicked() {
                    self.page = 3;
                }
                if self.is_active(font) {
                    ui.label(p::small(t, "Active"));
                }
            });
        });
    }

    fn face_header(&mut self, ui: &mut Ui, title: &str) -> Option<Arc<Font>> {
        let t = self.shell.t;
        let font = self.font();
        p::header(ui, title, |ui| {
            if let Some(font) = &font {
                self.compare_button(ui, font);
                self.favorite_button(ui, font);
                ui.menu_button("Collect", |ui| {
                    if ui.button("Manage collections").clicked() {
                        self.page = 4;
                        ui.close();
                    }
                    let mut changed = false;
                    for c in &mut self.org.collections {
                        if ui
                            .selectable_label(c.members.contains(&font.key), &c.name)
                            .clicked()
                        {
                            toggle(&mut c.members, font.key.clone());
                            changed = true;
                        }
                    }
                    if changed {
                        self.mark_changed();
                    }
                });
            } else {
                self.add_controls(ui);
            }
        });
        if self.busy() || self.indexing.is_some() || self.settings_problem.is_some() {
            self.status(ui);
        }
        if let Some(font) = &font {
            self.heading(ui, font);
        } else {
            p::empty(
                ui,
                t,
                "\u{e8d2}",
                "Choose a face",
                "Select a font from Library or add a local font to inspect it.",
            );
        }
        font
    }

    fn variables(&mut self, ui: &mut Ui, font: &Font) {
        if font.axes.is_empty() {
            return;
        }
        let t = self.shell.t;
        let values = self
            .axes
            .entry(font.key.clone())
            .or_insert_with(|| font.axes.iter().map(|axis| axis.default).collect());
        p::panel(ui, t, |ui| {
            ui.horizontal(|ui| {
                ui.label(p::section("Variable axes"));
                if ui.small_button("Reset").clicked() {
                    *values = font.axes.iter().map(|axis| axis.default).collect();
                }
            });
            ui.label(p::small(
                t,
                "Affects previews only. Other apps receive the original variable font.",
            ));
            for (axis, value) in font.axes.iter().zip(values) {
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [145., 28.],
                        Label::new(format!("{} ({})", axis.name, axis.tag))
                            .halign(Align::Min)
                            .truncate(),
                    );
                    ui.spacing_mut().slider_width = (ui.available_width() - 115.).clamp(80., 360.);
                    ui.add(Slider::new(value, axis.min..=axis.max).max_decimals(2));
                });
            }
        });
    }

    fn metadata(&mut self, ui: &mut Ui, font: &Arc<Font>) {
        let t = self.shell.t;
        p::panel(ui, t, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(p::section("Face details"));
                p::badge(ui, t, font.outline);
                if font.mono {
                    p::badge(ui, t, "Monospace");
                }
                if font.italic {
                    p::badge(ui, t, "Italic");
                }
                if ui.small_button("Copy family").clicked() {
                    ui.ctx().copy_text(font.family.clone());
                    self.shell.notice("Family name copied.");
                }
            });
            ui.columns(2, |cols| {
                for (name, value) in [
                    ("Full name", font.full.as_str()),
                    ("PostScript", &font.postscript),
                    ("Designer", &font.designer),
                    ("Maker", &font.maker),
                    ("Version", &font.version),
                    ("Embedding", &font.embedding),
                ] {
                    p::property(
                        &mut cols[0],
                        t,
                        name,
                        if value.is_empty() { "—" } else { value },
                    );
                }
                for (name, value) in [
                    ("Weight", font.weight.to_string()),
                    ("Width", font.width.clone()),
                    ("Glyphs", font.glyphs.to_string()),
                    ("Units / em", font.em.to_string()),
                    (
                        "Asc / desc",
                        format!("{} / {}", font.ascender, font.descender),
                    ),
                    (
                        "File face",
                        format!("{} of {}", font.index + 1, font.file_faces),
                    ),
                ] {
                    p::property(&mut cols[1], t, name, &value);
                }
            });
            let probes = catalog::SCRIPTS
                .iter()
                .enumerate()
                .filter(|(i, _)| font.supports(*i))
                .map(|(_, pair)| pair.0)
                .collect::<Vec<_>>()
                .join(", ");
            ui.label(p::small(
                t,
                format!(
                    "Representative samples matched: {}",
                    if probes.is_empty() { "None" } else { &probes }
                ),
            ));
            if !font.license.is_empty() {
                ui.collapsing("License metadata (excerpt)", |ui| {
                    ui.add(Label::new(&font.license).wrap());
                });
            }
            ui.label(p::small(t,"Embedding flags and metadata are not a license. Check the rights supplied with this font."));
            ui.separator();
            ui.add(
                Label::new(format!(
                    "{}   •   {}   •   {}",
                    font.source(),
                    p::bytes(font.bytes as u64),
                    font.path.display()
                ))
                .wrap(),
            );
            ui.horizontal_wrapped(|ui| {
                if ui.button("Copy path").clicked() {
                    ui.ctx().copy_text(font.path.display().to_string());
                    self.shell.notice("Path copied.");
                }
                if !font.installed {
                    let mut remember = self.org.remembered.contains(&font.path);
                    if ui
                        .checkbox(&mut remember, "Reopen at launch")
                        .on_hover_text("Remember the file path, never its activation")
                        .changed()
                    {
                        toggle(&mut self.org.remembered, font.path.clone());
                        self.mark_changed();
                    }
                    if ui
                        .add_enabled(
                            !self.is_active(font) && !self.busy() && self.indexing.is_none(),
                            Button::new("Remove file…"),
                        )
                        .on_hover_text("Forget from library only. Deactivate first.")
                        .clicked()
                    {
                        self.dialog = Some(Dialog::Forget(font.clone()));
                    }
                }
            });
        });
    }

    pub(super) fn specimen(&mut self, ui: &mut Ui) {
        let Some(font) = self.face_header(ui, "Specimen") else {
            return;
        };
        self.sample_bar(ui);
        ScrollArea::vertical()
            .id_salt(("proof", &font.key))
            .show(ui, |ui| {
                let rows = if self.sample.text.chars().count() > 90 {
                    5
                } else {
                    3
                };
                self.swatch(ui, &font, self.sample.size, rows, true);
                self.variables(ui, &font);
                ui.checkbox(&mut self.waterfall, "Size waterfall");
                if self.waterfall {
                    for size in [16, 24, 36, 54, 72] {
                        ui.label(p::small(self.shell.t, format!("{size} px")));
                        self.swatch(ui, &font, size, 1, false);
                    }
                }
                self.metadata(ui, &font);
            });
    }

    pub(super) fn characters(&mut self, ui: &mut Ui) {
        let Some(font) = self.face_header(ui, "Glyphs") else {
            return;
        };
        if let Some(c) = self.glyphs.show(
            ui,
            self.shell.t,
            &font,
            &mut self.renderer,
            self.axes.get(&font.key),
        ) {
            if self.sample.text.chars().count() < 600 {
                self.sample.text.push(c);
                self.shell.notice("Added to specimen.");
            } else {
                self.shell.notice("Specimen has reached 600 characters.");
            }
        }
    }

    fn comparison_face(
        &mut self,
        ui: &mut Ui,
        font: &Arc<Font>,
        index: usize,
        remove: &mut Option<usize>,
    ) {
        let t = self.shell.t;
        ui.horizontal(|ui| {
            if p::glyph_button(ui, "\u{e711}", "Remove comparison").clicked() {
                *remove = Some(index);
            }
            if index > 0 && p::glyph_button(ui, "\u{e70e}", "Move up").clicked() {
                self.compare.swap(index, index - 1);
            }
            if ui
                .add(
                    Label::new(
                        RichText::new(font.title())
                            .font(p::bold(16.))
                            .color(t.accent),
                    )
                    .truncate()
                    .sense(Sense::click()),
                )
                .on_hover_text("Open specimen")
                .clicked()
            {
                self.open(&font.key, 1);
            }
        });
        let details = format!(
            "{}   /   {}   /   {} glyphs",
            font.source(),
            font.weight,
            font.glyphs
        );
        ui.add(Label::new(p::small(t, &details)).truncate())
            .on_hover_text(details);
        self.swatch(
            ui,
            font,
            self.sample.size,
            if self.two_columns { 3 } else { 2 },
            true,
        );
    }

    pub(super) fn comparison(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        p::header(ui, "Compare", |ui| {
            if p::primary(ui, t, "Choose faces").clicked() {
                self.page = 0;
            }
            if !self.compare.is_empty() && ui.button("Clear").clicked() {
                self.compare.clear();
            }
            ui.checkbox(&mut self.two_columns, "Side by side");
        });
        if self.compare.is_empty() {
            p::empty(
                ui,
                t,
                "\u{e7c4}",
                "Compare up to eight faces",
                "Use Compare + on any library card. Shape the same text at the same size with no fallback substitutions.",
            );
            if let Some(font) = self.font()
                && ui.button("Add selected face").clicked()
            {
                self.toggle_compare(&font);
            }
            return;
        }
        self.sample_bar(ui);
        let fonts = self
            .compare
            .iter()
            .filter_map(|key| self.catalog.lookup(key).cloned())
            .collect::<Vec<_>>();
        let mut remove = None;
        ScrollArea::vertical()
            .id_salt("compare-proofs")
            .show(ui, |ui| {
                if self.two_columns {
                    for (row, pair) in fonts.chunks(2).enumerate() {
                        ui.columns(2, |cols| {
                            for (col, font) in pair.iter().enumerate() {
                                self.comparison_face(
                                    &mut cols[col],
                                    font,
                                    row * 2 + col,
                                    &mut remove,
                                );
                            }
                        });
                    }
                } else {
                    for (i, font) in fonts.iter().enumerate() {
                        self.comparison_face(ui, font, i, &mut remove);
                    }
                }
            });
        if let Some(i) = remove {
            self.compare.remove(i);
        }
    }
}
