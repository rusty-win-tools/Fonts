extern crate self as pulse_ui;

use std::{
    collections::HashSet,
    fs::File,
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[path = r"..\..\..\src\activation.rs"]
pub mod activation;
#[path = r"..\..\..\src\catalog.rs"]
pub mod catalog;
#[path = r"..\..\..\src\organizer.rs"]
pub mod organizer;
#[path = r"..\..\..\src\render.rs"]
pub mod render;
#[path = r"..\..\..\src\work.rs"]
pub mod work;

pub fn refresh_local_inputs(
    existing: &mut Vec<Arc<catalog::Font>>,
    paths: &[PathBuf],
    control: &work::Control,
) -> anyhow::Result<()> {
    let mut direct = paths
        .iter()
        .map(|p| p.to_string_lossy().to_lowercase())
        .collect::<HashSet<_>>();
    // Recheck known installed files, but don't turn them into activatable local faces.
    for font in existing.iter().filter(|f| f.installed) {
        if control.cancelled() {
            return Ok(());
        }
        if direct.remove(&font.path.to_string_lossy().to_lowercase()) {
            font.verified(&File::open(&font.path)?)?;
        }
    }
    existing.retain(|f| !direct.contains(&f.path.to_string_lossy().to_lowercase()));
    Ok(())
}

// The existing shaper paints white outlines onto a transparent surface. Cache the
// coverage byte on the CPU instead of allocating a window or a GPU texture.
pub mod egui {
    use std::{sync::Arc, thread};

    #[derive(Clone)]
    pub struct Context(thread::Thread);

    impl Default for Context {
        fn default() -> Self {
            Self(thread::current())
        }
    }

    impl Context {
        pub fn request_repaint(&self) {
            self.0.unpark();
        }

        pub fn load_texture(&self, _: &str, image: ColorImage, _: TextureOptions) -> TextureHandle {
            TextureHandle(Arc::new(image))
        }
    }

    pub enum TextureOptions {
        LINEAR,
    }

    pub struct Pixel(u8);

    impl Pixel {
        pub fn a(&self) -> u8 {
            self.0
        }
    }

    pub struct ColorImage {
        pub size: [usize; 2],
        pub pixels: Vec<Pixel>,
    }

    impl ColorImage {
        pub fn from_rgba_premultiplied(size: [usize; 2], rgba: &[u8]) -> Self {
            Self {
                size,
                pixels: rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| Pixel(p[3]))
                    .collect(),
            }
        }
    }

    #[derive(Clone)]
    pub struct TextureHandle(pub Arc<ColorImage>);

    impl TextureHandle {
        pub fn size(&self) -> [usize; 2] {
            self.0.size
        }
    }
}

pub struct Latest<T>(Mutex<Option<T>>);

impl<T> Latest<T> {
    pub fn new(_: &egui::Context) -> Arc<Self> {
        Arc::new(Self(Mutex::new(None)))
    }

    pub fn post(&self, message: T) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(message);
    }

    pub fn take(&self) -> Option<T> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

pub mod glyphs {
    pub const BLOCKS: &[(&str, u32, u32)] = &[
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
        char::from_u32(u32::from_str_radix(hex, 16).ok()?).map(u32::from)
    }
}

#[cfg(test)]
mod tests {
    use super::egui::Context;
    use super::organizer::{Organizer, toggle};
    use super::render::{Request, Sample};
    use anyhow::Result;
    use std::{fs, path::PathBuf};
    include!(r"..\..\..\src\tests.rs");

    #[test]
    fn reselecting_an_installed_file_never_offers_local_activation() -> Result<()> {
        let dir = tempfile::tempdir_in(".")?;
        let installed = write_font(dir.path(), "Installed");
        let local = write_font(dir.path(), "Local");
        let mut indexed = catalog::parse_file(&installed, true)?;
        indexed.extend(catalog::parse_file(&local, false)?);
        let input = [installed.clone(), local];
        super::refresh_local_inputs(&mut indexed, &input, &ctl())?;
        let mut result = catalog::scan(indexed, input.to_vec(), false, &ctl());
        assert_eq!(result.fonts.len(), 2);
        assert!(result.fonts[0].installed && !result.fonts[1].installed);
        fs::write(installed, fixture("Changed", 0))?;
        assert!(super::refresh_local_inputs(&mut result.fonts, &input, &ctl()).is_err());
        assert_eq!(result.fonts.len(), 2);
        Ok(())
    }
}
