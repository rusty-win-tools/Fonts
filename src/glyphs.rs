use crate::{
    catalog::Font,
    render::{self, COLS, MAX_MAPPINGS, Mapping, PER_PAGE, ROWS, Renderer, Request},
    work::Task,
};
use pulse_ui::{self as p, Palette, egui::*};
use std::sync::Arc;

const BLOCKS: &[(&str, u32, u32)] = &[
    ("All mappings", 0, 0x10ffff),
    ("Basic Latin", 0x20, 0x7e),
    ("Latin supplement", 0xa0, 0xff),
    ("Latin extended", 0x100, 0x24f),
    ("Greek", 0x370, 0x3ff),
    ("Cyrillic", 0x400, 0x52f),
    ("Hebrew", 0x590, 0x5ff),
    ("Arabic", 0x600, 0x6ff),
    ("Devanagari", 0x900, 0x97f),
    ("Thai", 0xe00, 0xe7f),
    ("Punctuation", 0x2000, 0x206f),
    ("Currency", 0x20a0, 0x20cf),
    ("Arrows", 0x2190, 0x21ff),
    ("Math", 0x2200, 0x22ff),
    ("Symbols", 0x2600, 0x27bf),
    ("Kana", 0x3040, 0x30ff),
    ("Han", 0x4e00, 0x9fff),
    ("Hangul", 0xac00, 0xd7af),
    ("Private use", 0xe000, 0xf8ff),
    ("Supplementary", 0x10000, 0x10ffff),
];

#[derive(Default)]
pub struct GlyphBrowser {
    key: String,
    loading: Option<Task<Vec<Mapping>>>,
    mappings: Vec<Mapping>,
    error: Option<String>,
    block: usize,
    query: String,
    page: usize,
    selected: Option<Mapping>,
}

pub fn code(query: &str) -> Option<u32> {
    let text = query.trim();
    if text.chars().count() == 1 {
        return text.chars().next().map(u32::from);
    }
    let hex = text
        .strip_prefix("U+")
        .or_else(|| text.strip_prefix("u+"))
        .or_else(|| text.strip_prefix("0x"))
        .unwrap_or(text);
    let cp = u32::from_str_radix(hex, 16).ok()?;
    char::from_u32(cp).map(u32::from)
}

impl GlyphBrowser {
    fn load(&mut self, ctx: &Context, font: &Arc<Font>, renderer: &Renderer) {
        if self.key != font.key {
            if let Some(job) = &self.loading {
                job.ctl.stop();
                self.loading = None;
            }
            *self = Self {
                key: font.key.clone(),
                ..Self::default()
            };
            let files = renderer.files.clone();
            let font = font.clone();
            match Task::new(ctx, move |ctl| {
                let data = files
                    .lock()
                    .map_err(|_| anyhow::anyhow!("Font cache unavailable"))?
                    .get(&font)?;
                render::coverage(&data, font.index, ctl)
            }) {
                Ok(job) => self.loading = Some(job),
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        if let Some(job) = &mut self.loading
            && let Some(result) = job.poll()
        {
            self.loading = None;
            match result {
                Ok(mapping) => self.mappings = mapping,
                Err(e) => self.error = Some(format!("{e:#}")),
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        t: Palette,
        font: &Arc<Font>,
        renderer: &mut Renderer,
        axes: Option<&Vec<f32>>,
    ) -> Option<char> {
        self.load(ui.ctx(), font, renderer);
        if let Some(job) = &self.loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(&job.status);
                if ui.button("Cancel").clicked() {
                    job.ctl.stop();
                }
            });
            return None;
        }
        if let Some(error) = &self.error {
            ui.colored_label(t.warning, error);
            if ui.button("Retry").clicked() {
                self.key.clear();
            }
            return None;
        }
        let old = self.block;
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("block")
                .width(152.)
                .selected_text(BLOCKS[self.block].0)
                .show_ui(ui, |ui| {
                    for (i, (name, _, _)) in BLOCKS.iter().enumerate() {
                        ui.selectable_value(&mut self.block, i, *name);
                    }
                });
            if self.block != old {
                self.page = 0;
                self.query.clear();
                self.selected = None;
            }
            if p::search(ui, &mut self.query, "U+0041 or letter", 144.).changed() {
                self.page = 0;
                self.selected = None;
                self.block = 0;
            }
            if p::glyph_button(ui, "\u{e711}", "Clear lookup").clicked() {
                self.query.clear();
                self.selected = None;
            }
            let suffix = if self.mappings.len() == MAX_MAPPINGS {
                "+"
            } else {
                ""
            };
            ui.label(p::small(
                t,
                format!(
                    "{}{suffix} Unicode mappings  /  {} glyphs",
                    self.mappings.len(),
                    font.glyphs
                ),
            ));
        });
        let (_, mut lo, mut hi) = BLOCKS[self.block];
        if !self.query.trim().is_empty() {
            let Some(cp) = code(&self.query) else {
                ui.label(p::small(
                    t,
                    "Enter a single character or a hexadecimal code point.",
                ));
                return None;
            };
            lo = cp;
            hi = cp;
        }
        let first = self.mappings.partition_point(|m| (m.character as u32) < lo);
        let last = self
            .mappings
            .partition_point(|m| (m.character as u32) <= hi);
        let entries = &self.mappings[first..last];
        if entries.is_empty() {
            p::empty(
                ui,
                t,
                "\u{e8d2}",
                "Not mapped",
                "This font does not map the requested Unicode character or block. Try another face.",
            );
            return None;
        }
        let pages = entries.len().div_ceil(PER_PAGE);
        self.page = self.page.min(pages - 1);
        let mut append = None;
        ui.horizontal_wrapped(|ui| {
            if p::glyph_button(ui, "\u{e76b}", "Previous glyph page").clicked() {
                self.page = self.page.saturating_sub(1);
            }
            let mut number = self.page + 1;
            ui.add(DragValue::new(&mut number).range(1..=pages));
            self.page = number - 1;
            ui.label(p::small(t, format!("/ {pages}")));
            if p::glyph_button(ui, "\u{e76c}", "Next glyph page").clicked() {
                self.page = (self.page + 1).min(pages - 1);
            }
            if let Some(m) = &self.selected {
                let code = format!("U+{:04X}", m.character as u32);
                ui.label(p::small(
                    t,
                    format!("{code}  •  ID {}  •  {} units", m.id, m.advance),
                ));
                if ui.button("Copy").on_hover_text("Copy character").clicked() {
                    ui.ctx().copy_text(m.character.to_string());
                }
                if ui.button("Code").on_hover_text("Copy code point").clicked() {
                    ui.ctx().copy_text(code);
                }
                if ui.button("Append").clicked() {
                    append = Some(m.character);
                }
            } else {
                ui.label(p::small(t, "Select a glyph to inspect or copy it."));
            }
        });
        let start = self.page * PER_PAGE;
        let visible = &entries[start..(start + PER_PAGE).min(entries.len())];
        let req = Request::new(
            font,
            render::Layout::Grid(visible.iter().map(|m| m.id).collect()),
            axes,
        );
        let stamp = match renderer.request(ui.ctx(), font, req) {
            Some(Ok(stamp)) => Some(stamp),
            Some(Err(e)) => {
                ui.colored_label(t.danger, e);
                None
            }
            None => None,
        };
        ScrollArea::vertical().id_salt("glyph-grid").show(ui, |ui| {
            let width = (ui.available_width() - 8. * (COLS - 1) as f32) / COLS as f32;
            let height = (width * 0.94).clamp(66., 116.);
            for (row, cells) in visible.chunks(COLS).enumerate() {
                ui.horizontal(|ui| {
                    for (col, m) in cells.iter().enumerate() {
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(width, height), Sense::click());
                        let code = format!("U+{:04X}", m.character as u32);
                        let selected = self
                            .selected
                            .as_ref()
                            .is_some_and(|x| x.character == m.character);
                        let stroke = if selected || response.hovered() || response.has_focus() {
                            t.accent
                        } else {
                            t.line
                        };
                        ui.painter().rect(
                            rect,
                            8,
                            if selected { t.hover } else { t.panel },
                            (1., stroke),
                            StrokeKind::Inside,
                        );
                        response.widget_info(|| {
                            WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, &code)
                        });
                        let box_size = (height - 25.).min(width - 8.);
                        let target = Rect::from_center_size(
                            rect.center() - vec2(0., 9.),
                            Vec2::splat(box_size),
                        );
                        if let Some(stamp) = &stamp {
                            let unit = vec2(1. / COLS as f32, 1. / ROWS as f32);
                            let uv = Rect::from_min_size(
                                pos2(col as f32 * unit.x, row as f32 * unit.y),
                                unit,
                            );
                            ui.painter().image(
                                stamp.texture.id(),
                                target,
                                uv,
                                if selected { t.accent } else { t.ink },
                            );
                        } else {
                            ui.painter().circle_filled(target.center(), 2., t.sub);
                        }
                        ui.painter().text(
                            rect.center_bottom() - vec2(0., 12.),
                            Align2::CENTER_CENTER,
                            &code,
                            p::bold(12.),
                            t.sub,
                        );
                        if response
                            .on_hover_text(format!("Glyph {} • Advance {} units", m.id, m.advance))
                            .clicked()
                        {
                            self.selected = Some(m.clone());
                        }
                    }
                });
            }
        });
        append
    }
}
