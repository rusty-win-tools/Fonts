use anyhow::{Context as _, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use fonts_core::{
    catalog::{Font, SCRIPTS},
    egui::{ColorImage, Context},
    glyphs,
    render::{
        COLS, Layout, MAX_MAPPINGS, Mapping, PER_PAGE, ROWS, Renderer, Request, Sample, Stamp,
    },
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{sync::Arc, thread, time::Duration};

#[derive(Deserialize)]
pub struct Proof {
    pub key: String,
    text: String,
    size: u16,
    tracking: i16,
    kern: bool,
    ligatures: bool,
    width: u32,
    rows: u32,
    density: u32,
    reverse: bool,
    axes: Option<Vec<f32>>,
}

#[derive(Deserialize)]
pub struct Browse {
    pub key: String,
    block: usize,
    query: String,
    page: usize,
    axes: Option<Vec<f32>>,
}

pub fn details(f: &Font) -> Value {
    let axes: Vec<_> = f.axes.iter().map(|axis| json!({
        "name":axis.name, "tag":axis.tag.to_string(), "min":axis.min, "max":axis.max, "default":axis.default
    })).collect();
    let scripts: Vec<_> = SCRIPTS
        .iter()
        .enumerate()
        .filter(|(i, _)| f.supports(*i))
        .map(|(_, (name, _))| name)
        .collect();
    json!({
        "key":f.key,"title":f.title(),"family":f.family,"style":f.style,"full":f.full,"postscript":f.postscript,
        "source":f.source(),"installed":f.installed,"path":f.path,"index":f.index,"fileFaces":f.file_faces,
        "bytes":f.bytes,"version":f.version,"maker":f.maker,"designer":f.designer,"license":f.license,
        "embedding":f.embedding,"weight":f.weight,"width":f.width,"mono":f.mono,"italic":f.italic,"outline":f.outline,
        "em":f.em,"ascender":f.ascender,"descender":f.descender,"glyphs":f.glyphs,"axes":axes,"scripts":scripts
    })
}

fn stamp(
    renderer: &mut Renderer,
    font: &Arc<Font>,
    layout: Layout,
    axes: Option<Vec<f32>>,
) -> Result<Stamp> {
    if let Some(values) = &axes {
        ensure!(
            values.len() == font.axes.len()
                && values
                    .iter()
                    .zip(&font.axes)
                    .all(|(v, a)| (a.min..=a.max).contains(v)),
            "Variable axis values no longer match this face. Reset them and try again."
        );
    }
    let request = Request::new(font, layout, axes.as_ref());
    let context = Context::default();
    loop {
        renderer.tick(&context);
        if let Some(done) = renderer.request(&context, font, request.clone()) {
            return done.map_err(anyhow::Error::msg);
        }
        // The original renderer signals this thread after publishing its result.
        thread::park_timeout(Duration::from_millis(250));
    }
}

fn png(
    image: &ColorImage,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    reverse: bool,
) -> Result<String> {
    let mut luminance = Vec::with_capacity(width * height);
    for row in image
        .pixels
        .chunks_exact(image.size[0])
        .skip(y)
        .take(height)
    {
        luminance.extend(
            row[x..x + width]
                .iter()
                .map(|p| if reverse { p.a() } else { 255 - p.a() }),
        );
    }
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width as u32, height as u32);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&luminance)?;
    writer.finish()?;
    Ok(STANDARD.encode(bytes))
}

pub fn specimen(renderer: &mut Renderer, font: &Arc<Font>, options: Proof) -> Result<Value> {
    ensure!(
        (12..=120).contains(&options.size) && (-80..=200).contains(&options.tracking),
        "Use a size of 12–120 px and tracking from −80 to 200."
    );
    ensure!(
        !options.text.trim().is_empty() && options.text.chars().count() <= 600,
        "Enter 1–600 characters of specimen text."
    );
    let layout = Layout::Text {
        sample: Sample {
            text: options.text,
            size: options.size,
            tracking: options.tracking,
            kern: options.kern,
            ligatures: options.ligatures,
        },
        width: options.width,
        rows: options.rows,
        density: options.density,
    };
    let result = stamp(renderer, font, layout, options.axes)?;
    let missing = result
        .missing
        .iter()
        .take(12)
        .map(|c| format!("U+{:04X}", *c as u32))
        .collect::<Vec<_>>();
    let [w, h] = result.texture.size();
    Ok(json!({
        "image":png(&result.texture.0,0,0,w,h,options.reverse)?, "width":w,"height":h,
        "ink":result.ink, "missing":missing, "count":result.missing.len(), "clipped":result.truncated
    }))
}

fn filter<'a>(all: &'a [Mapping], options: &Browse) -> Result<&'a [Mapping]> {
    let (_, mut lo, mut hi) = *glyphs::BLOCKS
        .get(options.block)
        .context("Choose a Unicode block.")?;
    if !options.query.trim().is_empty() {
        lo = glyphs::code(&options.query).context("Enter a character or a code such as U+00E9.")?;
        hi = lo;
    }
    let start = all.partition_point(|m| (m.character as u32) < lo);
    let end = all.partition_point(|m| (m.character as u32) <= hi);
    Ok(&all[start..end])
}

pub fn grid(
    renderer: &mut Renderer,
    font: &Arc<Font>,
    all: &[Mapping],
    options: Browse,
) -> Result<Value> {
    let filtered = filter(all, &options)?;
    let pages = filtered.len().div_ceil(PER_PAGE);
    let page = options.page.min(pages.saturating_sub(1));
    let start = page * PER_PAGE;
    let visible = &filtered[start..(start + PER_PAGE).min(filtered.len())];
    let mut entries = Vec::new();
    if !visible.is_empty() {
        let layout = Layout::Grid(visible.iter().map(|m| m.id).collect());
        let result = stamp(renderer, font, layout, options.axes)?;
        let [w, h] = result.texture.size();
        let (cw, ch) = (w / COLS, h / ROWS);
        for (i, m) in visible.iter().enumerate() {
            entries.push(json!({
                "character":m.character,"code":format!("U+{:04X}",m.character as u32),"id":m.id,"advance":m.advance,
                "image":png(&result.texture.0,i%COLS*cw,i/COLS*ch,cw,ch,false)?
            }));
        }
    }
    Ok(json!({
        "page":page,"pages":pages,"count":filtered.len(),"total":all.len(),"capped":all.len()==MAX_MAPPINGS,"entries":entries
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_queries_preserve_many_to_one_mappings_and_unicode_boundaries() -> Result<()> {
        let glyphs = ['A', 'Ω', '℧', '𐐀'].map(|character| Mapping {
            character,
            id: 42,
            advance: 610,
        });
        let mut request = Browse {
            key: String::new(),
            query: "U+10400".into(),
            page: 0,
            axes: None,
            block: 0,
        };
        assert_eq!(filter(&glyphs, &request)?[0].character, '𐐀');
        request.query = "U+D800".into();
        assert!(filter(&glyphs, &request).is_err());
        request.query.clear();
        request.block = 4;
        assert_eq!(filter(&glyphs, &request)?[0].character, 'Ω');
        request.block = 0;
        assert_eq!(filter(&glyphs, &request)?.len(), 4);
        Ok(())
    }
}
