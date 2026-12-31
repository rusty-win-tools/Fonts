use anyhow::{Context as _, Result, ensure};
use pulse_ui::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use rustybuzz::{Direction, Feature, UnicodeBuffer, Variation};
use std::{
    collections::{BTreeSet, VecDeque},
    sync::{Arc, Mutex},
};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};
use ttf_parser::{Face, GlyphId, OutlineBuilder, Tag, cmap::Format};

use crate::{
    catalog::{FileCache, Font},
    work::{Control, Task},
};

pub const COLS: usize = 8;
pub const ROWS: usize = 6;
pub const PER_PAGE: usize = COLS * ROWS;
pub const MAX_MAPPINGS: usize = 120_000;
const CELL: u32 = 96;

#[derive(Clone, Debug)]
pub struct Mapping {
    pub character: char,
    pub id: u16,
    pub advance: u16,
}

pub fn coverage(data: &[u8], index: u32, ctl: &Control) -> Result<Vec<Mapping>> {
    let face = Face::parse(data, index)?;
    let tables: Vec<_> = face
        .tables()
        .cmap
        .context("Font has no character map")?
        .subtables
        .into_iter()
        .filter(|s| s.is_unicode() && !matches!(s.format, Format::UnicodeVariationSequences(_)))
        .take(6)
        .collect();
    ensure!(
        !tables.is_empty(),
        "No supported Unicode character map. This may be a legacy symbol font."
    );
    let full = tables.iter().any(|s| {
        matches!(
            s.format,
            Format::SegmentedCoverage(_)
                | Format::ManyToOneRangeMappings(_)
                | Format::TrimmedArray(_)
        )
    });
    let mut list = Vec::new();
    // Bound enumeration to Unicode, even when a malformed cmap describes larger ranges.
    for cp in 0..=if full { 0x10ffff } else { 0xffff } {
        if cp % 4096 == 0 {
            ensure!(!ctl.cancelled(), "Cancelled");
            ctl.report(format!("Checking mappings at U+{cp:04X}"));
        }
        let Some(character) = char::from_u32(cp) else {
            continue;
        };
        if let Some(id) = tables.iter().find_map(|s| {
            s.glyph_index(cp)
                .filter(|id| id.0 > 0 && id.0 < face.number_of_glyphs())
        }) {
            list.push(Mapping {
                character,
                id: id.0,
                advance: face.glyph_hor_advance(id).unwrap_or(0),
            });
            if list.len() == MAX_MAPPINGS {
                break;
            }
        }
    }
    Ok(list)
}

#[derive(Clone, PartialEq, Eq)]
pub struct Sample {
    pub text: String,
    pub size: u16,
    pub tracking: i16,
    pub kern: bool,
    pub ligatures: bool,
}

impl Default for Sample {
    fn default() -> Self {
        Self {
            text: "Bright ideas, bold letters. 0123456789".into(),
            size: 44,
            tracking: 0,
            kern: true,
            ligatures: true,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Layout {
    Text {
        sample: Sample,
        width: u32,
        rows: u32,
        density: u32,
    },
    Grid(Vec<u16>),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub key: String,
    pub layout: Layout,
    pub axes: Vec<(u32, u32)>,
}

impl Request {
    pub fn new(font: &Font, layout: Layout, values: Option<&Vec<f32>>) -> Self {
        let axes = font
            .axes
            .iter()
            .enumerate()
            .map(|(i, axis)| {
                (
                    axis.tag.0,
                    values
                        .and_then(|v| v.get(i))
                        .copied()
                        .unwrap_or(axis.default)
                        .to_bits(),
                )
            })
            .collect();
        Self {
            key: font.key.clone(),
            layout,
            axes,
        }
    }
}

struct Outline {
    path: PathBuilder,
    count: usize,
}

impl Outline {
    fn room(&mut self) -> bool {
        self.count += 1;
        self.count <= 20000
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        if self.room() {
            self.path.move_to(x, y);
        }
    }
    fn line_to(&mut self, x: f32, y: f32) {
        if self.room() {
            self.path.line_to(x, y);
        }
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        if self.room() {
            self.path.quad_to(x1, y1, x, y);
        }
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        if self.room() {
            self.path.cubic_to(x1, y1, x2, y2, x, y);
        }
    }
    fn close(&mut self) {
        if self.room() {
            self.path.close();
        }
    }
}

fn glyph(
    canvas: &mut Pixmap,
    face: &Face<'_>,
    id: u16,
    scale: f32,
    x: f32,
    baseline: f32,
) -> Result<bool> {
    let mut outline = Outline {
        path: PathBuilder::new(),
        count: 0,
    };
    face.outline_glyph(GlyphId(id), &mut outline);
    ensure!(outline.count <= 20000, "Outline too complex to preview");
    let Some(path) = outline.path.finish() else {
        return Ok(false);
    };
    let mut paint = Paint::default();
    paint.set_color_rgba8(255, 255, 255, 255);
    canvas.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::from_row(scale, 0., 0., -scale, x, baseline),
        None,
    );
    Ok(true)
}

pub struct Raster {
    pub image: ColorImage,
    pub missing: Vec<char>,
    pub truncated: bool,
    pub ink: bool,
}

fn raster(canvas: Pixmap, missing: Vec<char>, truncated: bool, ink: bool) -> Raster {
    Raster {
        image: ColorImage::from_rgba_premultiplied(
            [canvas.width() as usize, canvas.height() as usize],
            canvas.data(),
        ),
        missing,
        truncated,
        ink,
    }
}

fn atlas(face: &Face<'_>, ids: &[u16]) -> Result<Raster> {
    ensure!(ids.len() <= PER_PAGE, "Too many glyphs in a preview");
    let mut canvas = Pixmap::new(CELL * COLS as u32, CELL * ROWS as u32)
        .context("Cannot allocate glyph preview")?;
    let mut ink = false;
    for (n, &id) in ids.iter().enumerate() {
        let Some(bounds) = face.glyph_bounding_box(GlyphId(id)) else {
            continue;
        };
        let (x0, y0, x1, y1) = (
            bounds.x_min as f32,
            bounds.y_min as f32,
            bounds.x_max as f32,
            bounds.y_max as f32,
        );
        let span = (x1 - x0).max(y1 - y0).max(face.units_per_em() as f32 * 0.8);
        let scale = CELL as f32 * 0.82 / span;
        let x = (n % COLS) as f32 * CELL as f32 + (CELL as f32 - (x1 + x0) * scale) / 2.;
        let y = (n / COLS) as f32 * CELL as f32 + (CELL as f32 + (y1 + y0) * scale) / 2.;
        ink |= glyph(&mut canvas, face, id, scale, x, y)?;
    }
    Ok(raster(canvas, Vec::new(), false, ink))
}

fn shape(
    face: &rustybuzz::Face<'_>,
    sample: &Sample,
    width: u32,
    rows: u32,
    density: u32,
) -> Result<Raster> {
    ensure!(
        sample.text.chars().count() <= 600,
        "Specimen exceeds 600 characters"
    );
    let density = density.clamp(100, 200) as f32 / 100.;
    let size = sample.size.clamp(12, 120) as f32 * density;
    let line = (size * 1.42).ceil();
    let rows = rows.clamp(1, 12).min((1450. / line) as u32);
    let w = ((width.clamp(32, 2400) as f32 * density).round() as u32).min(3456);
    let mut canvas = Pixmap::new(w, line as u32 * rows).context("Cannot allocate preview")?;
    let features = [
        Feature::new(Tag::from_bytes(b"kern"), sample.kern as u32, ..),
        Feature::new(Tag::from_bytes(b"liga"), sample.ligatures as u32, ..),
        Feature::new(Tag::from_bytes(b"clig"), sample.ligatures as u32, ..),
    ];
    let missing = sample
        .text
        .chars()
        .filter(|c| !c.is_control() && face.glyph_index(*c).is_none_or(|id| id.0 == 0))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let scale = size / face.units_per_em() as f32;
    let baseline =
        ((face.ascender() as f32 - face.descender() as f32) * scale).clamp(size * 0.9, size * 1.3);
    let baseline =
        (line - baseline) * 0.5 + (face.ascender() as f32 * scale).clamp(size * 0.66, size * 1.12);
    let tracking = sample.tracking as f32 * size / 1000.;
    let mut row = 0;
    let mut truncated = false;
    let mut ink = false;
    'paragraph: for paragraph in sample.text.split('\n') {
        if row >= rows {
            truncated = true;
            break;
        }
        if paragraph.is_empty() {
            row += 1;
            continue;
        }
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(paragraph);
        buffer.guess_segment_properties();
        let rtl = buffer.direction() == Direction::RightToLeft;
        let shaped = rustybuzz::shape(face, &features, buffer);
        let info = shaped.glyph_infos();
        let positions = shaped.glyph_positions();
        ensure!(info.len() <= 4096, "Too many shaped glyphs");
        let advance = |i: usize| {
            positions[i].x_advance as f32 * scale
                + if positions[i].x_advance != 0 {
                    tracking
                } else {
                    0.
                }
        };
        let is_space = |i: usize| {
            paragraph
                .get(info[i].cluster as usize..)
                .and_then(|s| s.chars().next())
                .is_some_and(char::is_whitespace)
        };
        let mut start = 0;
        while start < info.len() {
            if row >= rows {
                truncated = true;
                break 'paragraph;
            }
            let mut end = start;
            let mut gap = None;
            let mut used = 0.;
            while end < info.len() {
                let dx = advance(end);
                if end > start && used + dx > w as f32 - 6. * density {
                    if row + 1 < rows
                        && let Some(after_space) = gap
                    {
                        end = after_space;
                    }
                    break;
                }
                if is_space(end) {
                    gap = Some(end + 1);
                }
                used += dx;
                end += 1;
            }
            let mut x = if rtl {
                w as f32 - 3. * density - (start..end).map(advance).sum::<f32>()
            } else {
                3. * density
            };
            for i in start..end {
                let p = positions[i];
                let y = baseline + line * row as f32 - p.y_offset as f32 * scale;
                ink |= glyph(
                    &mut canvas,
                    face,
                    info[i].glyph_id as u16,
                    scale,
                    x + p.x_offset as f32 * scale,
                    y,
                )?;
                x += advance(i);
            }
            row += 1;
            start = end;
            while start < info.len() && is_space(start) {
                start += 1;
            }
        }
    }
    Ok(raster(canvas, missing, truncated, ink))
}

pub fn render(data: &[u8], index: u32, request: &Request) -> Result<Raster> {
    let mut face =
        rustybuzz::Face::from_slice(data, index).context("Could not read font outlines")?;
    let variations = request
        .axes
        .iter()
        .map(|&(tag, value)| Variation {
            tag: Tag(tag),
            value: f32::from_bits(value),
        })
        .collect::<Vec<_>>();
    face.set_variations(&variations);
    match &request.layout {
        Layout::Text {
            sample,
            width,
            rows,
            density,
        } => shape(&face, sample, *width, *rows, *density),
        Layout::Grid(ids) => atlas(&face, ids),
    }
}

#[derive(Clone)]
pub struct Stamp {
    pub texture: TextureHandle,
    pub missing: Vec<char>,
    pub truncated: bool,
    pub ink: bool,
}

type TextureResult = Result<Stamp, String>;

#[derive(Default)]
pub struct Renderer {
    pub files: Arc<Mutex<FileCache>>,
    active: Option<(Request, Task<Raster>)>,
    cache: VecDeque<(Request, TextureResult)>,
    pixels: usize,
}

impl Renderer {
    pub fn tick(&mut self, ctx: &Context) {
        if let Some((key, task)) = &mut self.active
            && let Some(done) = task.poll()
        {
            let stamp = done
                .map(|raster| {
                    self.pixels += raster.image.pixels.len();
                    Stamp {
                        texture: ctx.load_texture(
                            "font preview",
                            raster.image,
                            TextureOptions::LINEAR,
                        ),
                        missing: raster.missing,
                        truncated: raster.truncated,
                        ink: raster.ink,
                    }
                })
                .map_err(|e| format!("{e:#}"));
            while self.cache.len() >= 44 || self.pixels > 24_000_000 {
                if let Some((_, Ok(entry))) = self.cache.pop_front() {
                    self.pixels -= entry.texture.size().iter().product::<usize>();
                }
            }
            self.cache.push_back((key.clone(), stamp));
            self.active = None;
        }
    }

    pub fn request(
        &mut self,
        ctx: &Context,
        font: &Arc<Font>,
        request: Request,
    ) -> Option<TextureResult> {
        if let Some((_, entry)) = self.cache.iter().find(|(key, _)| *key == request) {
            return Some(entry.clone());
        }
        if self.active.is_some() {
            return None;
        }
        let files = self.files.clone();
        let font = font.clone();
        let key = request.clone();
        match Task::new(ctx, move |_| {
            let data = files
                .lock()
                .map_err(|_| anyhow::anyhow!("Font cache unavailable"))?
                .get(&font)?;
            render(&data, font.index, &key)
        }) {
            Ok(task) => {
                self.active = Some((request, task));
                None
            }
            Err(e) => Some(Err(e.to_string())),
        }
    }
}
