use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env,
    fs::{self, File},
    io::Read,
    os::windows::fs::MetadataExt,
    path::{Component, Path, PathBuf, Prefix},
    sync::Arc,
};
use ttf_parser::{Face, Tag, name_id as name};
use walkdir::WalkDir;
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW};

use crate::work::Control;

pub const EXTENSIONS: &[&str] = &["ttf", "otf", "ttc", "otc"];
pub const MAX_FILE: u64 = 64 << 20;
pub const MAX_FACES: usize = 6000;
pub const SCRIPTS: [(&str, &str); 13] = [
    ("Latin", "AaÉñ"),
    ("Greek", "ΔαβΩ"),
    ("Cyrillic", "ДабЯ"),
    ("Arabic", "ابتع"),
    ("Hebrew", "אבגד"),
    ("Devanagari", "अइकष"),
    ("Thai", "กขคง"),
    ("Han", "中文天地"),
    ("Kana", "あいアイ"),
    ("Hangul", "가나다라"),
    ("Math", "∫∑√∞"),
    ("Currency", "€£¥$"),
    ("Symbols", "←→★✓"),
];

#[derive(Clone, Debug)]
pub struct Axis {
    pub tag: Tag,
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

#[derive(Debug)]
pub struct Font {
    pub key: String,
    pub path: PathBuf,
    pub index: u32,
    pub file_faces: u32,
    pub installed: bool,
    pub bytes: usize,
    pub hash: blake3::Hash,
    pub family: String,
    pub style: String,
    pub full: String,
    pub postscript: String,
    pub version: String,
    pub designer: String,
    pub maker: String,
    pub license: String,
    pub embedding: String,
    pub glyphs: u16,
    pub weight: u16,
    pub width: String,
    pub italic: bool,
    pub mono: bool,
    pub outline: &'static str,
    pub em: u16,
    pub ascender: i16,
    pub descender: i16,
    pub axes: Vec<Axis>,
    pub scripts: u16,
    pub search: String,
}

impl Font {
    pub fn supports(&self, script: usize) -> bool {
        script < SCRIPTS.len() && self.scripts & (1 << script) != 0
    }

    pub fn source(&self) -> &'static str {
        if self.installed {
            "Installed"
        } else {
            "Local file"
        }
    }
    pub fn title(&self) -> String {
        format!("{}  •  {}", self.family, self.style)
    }

    pub fn verified(&self, file: &File) -> Result<Vec<u8>> {
        let bytes = read_limited(file, MAX_FILE)?;
        ensure!(
            blake3::hash(&bytes) == self.hash,
            "This font changed. Refresh the library and inspect it again."
        );
        Ok(bytes)
    }
}

pub fn read_limited(mut file: &File, limit: u64) -> Result<Vec<u8>> {
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() <= limit,
        "Not a regular file or over {} MiB",
        limit >> 20
    );
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    (&mut file).take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "File grew while reading");
    Ok(bytes)
}

fn parse_face(
    bytes: &[u8],
    path: &Path,
    installed: bool,
    index: u32,
    count: u32,
    hash: blake3::Hash,
) -> Result<Font> {
    let face = Face::parse(bytes, index).context("Invalid OpenType tables")?;
    ensure!(face.number_of_glyphs() > 0, "Empty face");
    let mut names = BTreeMap::new();
    for record in face.names().into_iter().take(4096) {
        if record.name.len() > 8192 || !record.is_unicode() {
            continue;
        }
        if record.language_id != 0x409 && names.contains_key(&record.name_id) {
            continue;
        }
        let Some(value) = record.to_string() else {
            continue;
        };
        let cleaned = value.split_whitespace().collect::<Vec<_>>().join(" ");
        let max = if record.name_id == name::LICENSE {
            1536
        } else {
            200
        };
        if !cleaned.is_empty() {
            names.insert(
                record.name_id,
                cleaned
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(max)
                    .collect::<String>(),
            );
        }
    }
    let label = |id| names.get(&id).cloned().unwrap_or_default();
    let family = names
        .get(&name::TYPOGRAPHIC_FAMILY)
        .or_else(|| names.get(&name::FAMILY))
        .cloned()
        .unwrap_or_else(|| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
    let style = names
        .get(&name::TYPOGRAPHIC_SUBFAMILY)
        .or_else(|| names.get(&name::SUBFAMILY))
        .cloned()
        .unwrap_or_else(|| format!("{:?}", face.style()));
    let full = names
        .get(&name::FULL_NAME)
        .cloned()
        .unwrap_or_else(|| format!("{family} {style}"));
    let postscript = label(name::POST_SCRIPT_NAME);
    let designer = label(name::DESIGNER);
    let maker = label(name::MANUFACTURER);
    let axes = face
        .variation_axes()
        .into_iter()
        .filter(|a| !a.hidden && a.min_value < a.max_value)
        .take(24)
        .map(|a| Axis {
            tag: a.tag,
            name: names
                .get(&a.name_id)
                .cloned()
                .unwrap_or_else(|| a.tag.to_string()),
            default: a.def_value,
            min: a.min_value,
            max: a.max_value,
        })
        .collect::<Vec<_>>();
    let mut scripts = 0;
    for (i, (_, sample)) in SCRIPTS.iter().enumerate() {
        if sample
            .chars()
            .all(|c| face.glyph_index(c).is_some_and(|id| id.0 > 0))
        {
            scripts |= 1 << i;
        }
    }
    let outline = if face.tables().glyf.is_some() {
        "TrueType"
    } else if face.tables().cff.is_some() {
        "CFF"
    } else if face.tables().cff2.is_some() {
        "CFF2"
    } else {
        "Bitmap / other"
    };
    let weight = face.weight().to_number();
    let search = format!(
        "{family} {style} {full} {postscript} {designer} {maker} {weight} {outline} {}",
        path.display()
    )
    .to_lowercase();
    let key = format!("{hash}:{index}");
    let license = [label(name::LICENSE), label(name::LICENSE_URL)]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("  ");
    Ok(Font {
        key,
        path: path.to_owned(),
        index,
        file_faces: count,
        bytes: bytes.len(),
        hash,
        installed,
        family,
        style,
        full,
        postscript,
        version: label(name::VERSION),
        designer,
        maker,
        license,
        embedding: face
            .permissions()
            .map_or_else(|| "Unspecified".into(), |v| format!("{v:?}")),
        glyphs: face.number_of_glyphs(),
        weight,
        width: format!("{:?}", face.width()),
        italic: face.is_italic() || face.is_oblique(),
        mono: face.is_monospaced(),
        outline,
        em: face.units_per_em(),
        ascender: face.ascender(),
        descender: face.descender(),
        axes,
        scripts,
        search,
    })
}

pub fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(ext)))
}

pub fn local_path(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return false;
    };
    if !path.is_absolute() || path.to_string_lossy().contains('|') {
        return false;
    }
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 5 | 6)
}

pub fn check_file(path: &Path) -> Result<()> {
    ensure!(
        supported(path) && local_path(path),
        "Select a local TTF, OTF, TTC or OTC file"
    );
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "Select a regular local file, not a link or cloud placeholder"
    );
    Ok(())
}

pub fn parse_file(path: &Path, installed: bool) -> Result<Vec<Arc<Font>>> {
    check_file(path)?;
    let file = File::open(path)?;
    let bytes = read_limited(&file, MAX_FILE)?;
    let count = ttf_parser::fonts_in_collection(&bytes).unwrap_or(1);
    ensure!(
        (1..=128).contains(&count),
        "Unsupported collection size ({count} faces)"
    );
    let hash = blake3::hash(&bytes);
    (0..count)
        .map(|i| parse_face(&bytes, path, installed, i, count, hash).map(Arc::new))
        .collect()
}

fn installed_paths() -> Vec<PathBuf> {
    let system =
        PathBuf::from(env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    let mut paths = vec![system.clone()];
    for key in ["LOCALAPPDATA", "APPDATA"] {
        if let Some(root) = env::var_os(key) {
            let path = PathBuf::from(root).join(r"Microsoft\Windows\Fonts");
            if local_path(&path) && path.is_dir() {
                paths.push(path);
            }
        }
    }
    for hive in [
        windows_registry::LOCAL_MACHINE,
        windows_registry::CURRENT_USER,
    ] {
        if let Ok(key) = hive.open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts")
            && let Ok(values) = key.values()
        {
            for (_, value) in values.take(MAX_FACES) {
                let Ok(name) = String::try_from(value) else {
                    continue;
                };
                let path = PathBuf::from(name);
                if !supported(&path) {
                    continue;
                }
                if path.is_absolute() && local_path(&path) {
                    paths.push(path);
                } else if path.components().count() == 1 {
                    paths.push(system.join(path));
                }
            }
        }
    }
    paths
}

#[derive(Default)]
pub struct Catalog {
    pub fonts: Vec<Arc<Font>>,
    pub issues: Vec<String>,
    pub failures: usize,
    pub copies: usize,
    pub stopped: bool,
}

impl Catalog {
    fn issue(&mut self, message: String) {
        self.failures += 1;
        if self.issues.len() < 120 {
            self.issues.push(message);
        }
    }
    pub fn lookup(&self, key: &str) -> Option<&Arc<Font>> {
        self.fonts.iter().find(|f| f.key == key)
    }
    pub fn locals(&self) -> Vec<PathBuf> {
        let paths: HashSet<_> = self
            .fonts
            .iter()
            .filter(|f| !f.installed)
            .map(|f| f.path.clone())
            .collect();
        paths.into_iter().collect()
    }
}

pub fn scan(existing: Vec<Arc<Font>>, roots: Vec<PathBuf>, system: bool, ctl: &Control) -> Catalog {
    let mut catalog = Catalog {
        fonts: existing,
        ..Catalog::default()
    };
    let mut seen: HashSet<_> = catalog
        .fonts
        .iter()
        .map(|font| font.path.to_string_lossy().to_lowercase())
        .collect();
    let mut ids: HashSet<_> = catalog.fonts.iter().map(|f| f.key.clone()).collect();
    let mut paths = Vec::new();
    let mut entries = 0;
    ctl.report("Finding font files…");
    let installed = if system {
        installed_paths()
    } else {
        Vec::new()
    };
    'roots: for (installed, root) in installed
        .into_iter()
        .map(|p| (true, p))
        .chain(roots.into_iter().map(|p| (false, p)))
    {
        let Ok(root) = std::path::absolute(&root) else {
            continue;
        };
        if !local_path(&root) {
            catalog.issue(format!("{} • Local drives only", root.display()));
            continue;
        }
        for entry in WalkDir::new(&root)
            .follow_root_links(false)
            .max_depth(if installed { 1 } else { 12 })
        {
            if ctl.cancelled() {
                break 'roots;
            }
            entries += 1;
            if entries > 60_000 || paths.len() >= MAX_FACES {
                catalog.issue("Reached the file or folder limit. Add a smaller selection.".into());
                break 'roots;
            }
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    catalog.issue(e.to_string());
                    continue;
                }
            };
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if !supported(path) {
                if entry.depth() == 0 {
                    catalog.issue(format!("{} • Unsupported format", path.display()));
                }
                continue;
            }
            if seen.insert(path.to_string_lossy().to_lowercase()) {
                paths.push((installed, entry.into_path()));
            }
        }
    }
    let total = paths.len();
    for (i, (installed, path)) in paths.into_iter().enumerate() {
        if ctl.cancelled() {
            break;
        }
        ctl.report(format!(
            "Reading font {} of {total}  •  {}",
            i + 1,
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
        let result = std::panic::catch_unwind(|| parse_file(&path, installed))
            .unwrap_or_else(|_| Err(anyhow::anyhow!("Font parser rejected this file")));
        match result {
            Ok(fonts) => {
                if catalog.fonts.len() + fonts.len() > MAX_FACES {
                    catalog.issue("Reached 6,000 faces. Work with fewer font files.".into());
                    break;
                }
                for font in fonts {
                    if ids.insert(font.key.clone()) {
                        catalog.fonts.push(font);
                    } else {
                        catalog.copies += 1;
                    }
                }
            }
            Err(e) => catalog.issue(format!("{} • {e:#}", path.display())),
        }
    }
    catalog.fonts.sort_by_cached_key(|f| {
        (
            f.family.to_lowercase(),
            f.weight,
            f.italic,
            f.style.to_lowercase(),
        )
    });
    catalog.stopped = ctl.cancelled();
    catalog
}

#[derive(Default)]
pub struct FileCache {
    data: HashMap<blake3::Hash, Arc<Vec<u8>>>,
    size: usize,
}

impl FileCache {
    pub fn get(&mut self, font: &Font) -> Result<Arc<Vec<u8>>> {
        if let Some(data) = self.data.get(&font.hash) {
            return Ok(data.clone());
        }
        let data = Arc::new(font.verified(
            &File::open(&font.path).context("Cannot reopen font. Refresh the library.")?,
        )?);
        if self.size + data.len() > MAX_FILE as usize || self.data.len() >= 12 {
            self.data.clear();
            self.size = 0;
        }
        self.size += data.len();
        self.data.insert(font.hash, data.clone());
        Ok(data)
    }
}
