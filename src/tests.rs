use super::*;
use activation::{Backend, Book};
use std::{cell::RefCell, collections::BTreeMap, path::Path, rc::Rc};
use work::Control;

fn words(values: &[i16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

// Synthetic two-glyph TrueType face: empty .notdef plus a triangle at U+0041.
fn fixture(family: &str, base: usize) -> Vec<u8> {
    let mut head = vec![0; 54];
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    let mut hhea = vec![0; 36];
    hhea[4..8].copy_from_slice(&words(&[800, -200]));
    hhea[34..36].copy_from_slice(&2u16.to_be_bytes());
    let mut glyf = words(&[1, 0, 0, 600, 700, 2, 0]);
    glyf.extend([1, 1, 1]);
    glyf.extend(words(&[0, 300, 300, 0, 700, -700]));
    glyf.push(0);
    let family: Vec<_> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let mut name = words(&[0, 1, 18, 3, 1, 0x409, 1, family.len() as i16, 0]);
    name.extend(family);
    let tables = BTreeMap::from([
        (b"cmap", words(&[0, 1, 3, 1, 0, 12, 6, 12, 0, 65, 1, 1])),
        (b"glyf", glyf),
        (b"head", head),
        (b"hhea", hhea),
        (b"hmtx", words(&[500, 0, 650, 0])),
        (b"loca", words(&[0, 0, 15])),
        (b"maxp", words(&[1, 0, 2])),
        (b"name", name),
    ]);
    let mut bytes = words(&[1, 0, tables.len() as i16, 128, 3, 0]);
    let mut offset = base + 12 + 16 * tables.len();
    let mut data = Vec::new();
    for (tag, table) in tables {
        bytes.extend(tag);
        bytes.extend([0; 4]);
        bytes.extend((offset as u32).to_be_bytes());
        bytes.extend((table.len() as u32).to_be_bytes());
        data.extend(table);
        data.resize(data.len().next_multiple_of(4), 0);
        offset = base + 12 + 16 * 8 + data.len();
    }
    bytes.extend(data);
    bytes
}

fn ctl() -> Control {
    Control::new(&Context::default())
}

fn write_font(dir: &Path, name: &str) -> PathBuf {
    let path = std::path::absolute(dir.join(format!("{name}.ttf"))).unwrap();
    fs::write(&path, fixture(name, 0)).unwrap();
    path
}

#[test]
fn reads_collection_faces_deduplicates_and_surfaces_invalid_files() {
    let dir = tempfile::tempdir_in(".").unwrap();
    let path = write_font(dir.path(), "Stone");
    fs::copy(&path, dir.path().join("Copy.otf")).unwrap();
    fs::write(dir.path().join("invalid.ttf"), b"broken").unwrap();
    let first = fixture("North", 20);
    let next = 20 + first.len();
    let mut collection = b"ttcf".to_vec();
    for value in [65536u32, 2, 20, next as u32] {
        collection.extend(value.to_be_bytes());
    }
    collection.extend(first);
    collection.extend(fixture("South", next));
    fs::write(dir.path().join("Siblings.ttc"), collection).unwrap();
    let catalog = catalog::scan(Vec::new(), vec![dir.path().to_owned(), path], false, &ctl());
    assert_eq!(catalog.failures, 1, "{:?}", catalog.issues);
    assert_eq!(catalog.copies, 1);
    assert_eq!(
        catalog
            .fonts
            .iter()
            .map(|f| f.family.as_str())
            .collect::<Vec<_>>(),
        ["North", "South", "Stone"]
    );
    assert_eq!(catalog.fonts[0].file_faces, 2);
    assert_eq!(catalog.fonts[1].index, 1);
    assert_ne!(catalog.fonts[0].key, catalog.fonts[1].key);
    assert!(
        catalog
            .fonts
            .iter()
            .all(|f| f.glyphs == 2 && f.em == 1000 && !f.installed)
    );
    let control = ctl();
    control.stop();
    let stopped = catalog::scan(Vec::new(), vec![dir.path().to_owned()], false, &control);
    assert!(stopped.stopped && stopped.fonts.is_empty());
}

#[test]
fn specimen_and_grid_use_the_actual_outline_without_substituting_missing_text() {
    let data = fixture("Triangle", 0);
    let mapping = render::coverage(&data, 0, &ctl()).unwrap();
    assert_eq!(mapping.len(), 1);
    assert_eq!(
        (mapping[0].character, mapping[0].id, mapping[0].advance),
        ('A', 1, 650)
    );
    let render_sample = |text: &str, width: u32| {
        let sample = Sample {
            text: text.into(),
            size: 60,
            ..Sample::default()
        };
        render::render(
            &data,
            0,
            &Request {
                key: String::new(),
                layout: render::Layout::Text {
                    sample,
                    width,
                    rows: 1,
                    density: 100,
                },
                axes: Vec::new(),
            },
        )
        .unwrap()
    };
    let a = render_sample("AΩ", 160);
    assert!(a.ink);
    assert_eq!(a.missing, ['Ω']);
    let count = a.image.pixels.iter().filter(|p| p.a() > 0).count();
    assert!((620..950).contains(&count), "Triangle area: {count}");
    assert!(!render_sample("Ω", 160).ink);
    assert!(render_sample("AAAA", 60).truncated);
    let grid = render::render(
        &data,
        0,
        &Request {
            key: String::new(),
            layout: render::Layout::Grid(vec![1]),
            axes: Vec::new(),
        },
    )
    .unwrap();
    assert!(grid.ink && grid.image.pixels.iter().any(|p| p.a() == 255));
    assert!(render::coverage(b"bad", 0, &ctl()).is_err());
    assert_eq!(glyphs::code("U+0041"), Some(65));
    assert_eq!(glyphs::code("Ω"), Some(0x3a9));
    assert_eq!(glyphs::code("D800"), None);
}

#[test]
fn organizer_preserves_membership_across_moves_and_rejects_bad_settings() {
    let dir = tempfile::tempdir_in(".").unwrap();
    let path = write_font(dir.path(), "Ink");
    let font = catalog::parse_file(&path, false).unwrap().remove(0);
    let file = dir.path().join("library.json");
    let mut org = Organizer::load(&file).unwrap();
    let i = org.name_collection(None, "  Posters ").unwrap();
    assert!(org.name_collection(None, "posters").is_err());
    toggle(&mut org.collections[i].members, font.key.clone());
    toggle(&mut org.favorites, font.key.clone());
    org.save_sample("A custom specimen").unwrap();
    org.save(&file).unwrap();
    org.name_collection(Some(i), "Signs").unwrap();
    org.save(&file).unwrap();
    let next = path.with_file_name("Moved.ttf");
    fs::rename(path, &next).unwrap();
    let font = catalog::parse_file(&next, false).unwrap().remove(0);
    let restored = Organizer::load(&file).unwrap();
    assert_eq!(restored.collections[i].name, "Signs");
    assert!(
        restored.favorites.contains(&font.key)
            && restored.collections[i].members.contains(&font.key)
    );
    assert_eq!(restored.samples, ["A custom specimen"]);
    assert!(restored.remembered.is_empty());
    fs::write(&file, "invalid").unwrap();
    assert!(Organizer::load(&file).is_err());
    assert_eq!(fs::read_to_string(file).unwrap(), "invalid");
}

#[derive(Default)]
struct Trace {
    added: usize,
    removed: usize,
    notifications: usize,
    fail_remove: bool,
    fail_add: bool,
}
struct Fake(Rc<RefCell<Trace>>);

impl Backend for Fake {
    fn add(&mut self, _: &Path) -> Result<i32> {
        let mut trace = self.0.borrow_mut();
        anyhow::ensure!(!trace.fail_add, "Rejected");
        trace.added += 1;
        Ok(2)
    }
    fn remove(&mut self, _: &Path) -> Result<()> {
        let mut trace = self.0.borrow_mut();
        anyhow::ensure!(!trace.fail_remove, "Still in use");
        trace.removed += 1;
        Ok(())
    }
    fn notify(&mut self) -> bool {
        self.0.borrow_mut().notifications += 1;
        true
    }
}

#[test]
fn lifecycle_balances_file_references_and_retries_failed_removal() {
    let dir = tempfile::tempdir_in(".").unwrap();
    let trace = Rc::new(RefCell::new(Trace::default()));
    let path = write_font(dir.path(), "Unique");
    let local = catalog::parse_file(&path, false).unwrap().remove(0);
    let installed = catalog::parse_file(&path, true).unwrap().remove(0);
    {
        let mut book = Book::new(Fake(trace.clone()));
        assert!(book.activate(installed).is_err());
        assert!(book.remove(&path).is_err());
        trace.borrow_mut().fail_add = true;
        assert!(book.activate(local.clone()).is_err());
        assert!(book.list().is_empty());
        trace.borrow_mut().fail_add = false;
        book.activate(local.clone()).unwrap();
        assert!(book.activate(local.clone()).is_err());
        assert_eq!(book.list()[0].count, 2);
        trace.borrow_mut().fail_remove = true;
        assert!(book.release_all().is_err());
        assert_eq!(book.list().len(), 1);
        trace.borrow_mut().fail_remove = false;
        book.remove(&path).unwrap();
        assert!(book.list().is_empty());
        book.activate(local.clone()).unwrap();
    }
    let state = trace.borrow();
    assert_eq!((state.added, state.removed, state.notifications), (2, 2, 4));
    drop(state);
    fs::write(&path, fixture("Replacement", 0)).unwrap();
    let mut book = Book::new(Fake(trace.clone()));
    assert!(book.activate(local).is_err());
    assert_eq!(trace.borrow().added, 2);
}
