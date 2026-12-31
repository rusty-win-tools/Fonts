#[path = "faces.rs"]
mod faces;

use anyhow::{Context as _, Result, bail, ensure};
use fonts_core::{
    activation::{Active, Command as Resource, Session},
    catalog::{self, Catalog, Font, SCRIPTS},
    egui::Context,
    glyphs,
    organizer::{Organizer, toggle},
    render::{self, Mapping, Renderer},
    work::Task,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::HashSet,
    fs,
    io::{self, Read},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

const REOPEN_FILE: &str = "reopen-at-launch.txt";
const REOPEN_LIMIT: usize = 64;

#[derive(Default)]
pub struct Engine {
    profile: Option<PathBuf>,
    org: Organizer,
    protected: Option<String>,
    reopen: bool,
    catalog: Catalog,
    renderer: Renderer,
    mappings: Option<(String, Vec<Mapping>)>,
    job: Option<Job>,
    session: Option<Session>,
    prompt: Option<(u64, Resource)>,
    prompt_id: u64,
}

enum Job {
    Index(Task<Catalog>, bool),
    Coverage(Task<Vec<Mapping>>, faces::Browse),
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Input {
    Local,
    Installed,
    Remembered,
}

#[derive(Deserialize)]
struct Filter {
    query: String,
    source: usize,
    style: usize,
    script: usize,
    sort: usize,
    page: usize,
    focus: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Command {
    Overview,
    Selection {
        paths: Vec<PathBuf>,
    },
    Index {
        source: Input,
        paths: Vec<PathBuf>,
        #[serde(default)]
        folders: bool,
    },
    ReopenAtLaunch {
        enabled: bool,
    },
    Progress,
    Cancel,
    Find(Filter),
    Details {
        key: String,
    },
    Proof(faces::Proof),
    Glyphs(faces::Browse),
    Organize {
        change: Change,
    },
    Unload {
        key: String,
    },
    Archive,
    Prepare {
        action: String,
        key: Option<String>,
    },
    Confirm {
        prompt: u64,
    },
    Decline,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Change {
    Favorite {
        key: String,
    },
    Remember {
        key: String,
    },
    Forget {
        path: PathBuf,
    },
    Name {
        index: Option<usize>,
        name: String,
    },
    Delete {
        index: usize,
    },
    Membership {
        index: usize,
        keys: Vec<String>,
        remove: bool,
    },
    SaveSample {
        text: String,
    },
    RemoveSample {
        index: usize,
    },
}

fn selection(paths: &[PathBuf]) -> Result<Vec<&Path>> {
    ensure!(
        (1..=256).contains(&paths.len()),
        "Choose 1–256 local font files or folders."
    );
    let mut folders = vec![];
    for path in paths {
        ensure!(
            crate::store::local(path) && catalog::local_path(path) && path.file_name().is_some(),
            "Choose a file or folder on a local drive, not a drive root."
        );
        let info = fs::symlink_metadata(path)
            .with_context(|| format!("Cannot read {}", path.display()))?;
        ensure!(
            info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "Links and cloud placeholders cannot be indexed: {}",
            path.display()
        );
        if info.is_dir() {
            folders.push(path.as_path());
            continue;
        }
        ensure!(
            info.is_file()
                && (1..=catalog::MAX_FILE).contains(&info.len())
                && catalog::supported(path),
            "Choose a TTF, OTF, TTC or OTC file up to 64 MiB: {}",
            path.display()
        );
        let mut magic = [0; 4];
        fs::File::open(path)?.read_exact(&mut magic)?;
        let collection = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ttc") || e.eq_ignore_ascii_case("otc"));
        ensure!(
            if collection {
                &magic == b"ttcf"
            } else {
                matches!(&magic, b"\0\x01\0\0" | b"OTTO" | b"true")
            },
            "Font data does not match the filename: {}",
            path.display()
        );
    }
    Ok(folders)
}

impl Engine {
    fn profile(&mut self) -> Result<()> {
        if self.profile.is_none() {
            let path = crate::data_dir()?.join("library.json");
            match Organizer::load(&path) {
                Ok(data) => {
                    let mut option = Vec::new();
                    if let Ok(file) = fs::File::open(path.with_file_name(REOPEN_FILE)) {
                        self.reopen =
                            file.take(3).read_to_end(&mut option).is_ok() && option == b"on";
                    }
                    self.org = data;
                }
                Err(e) => self.protected = Some(format!("Your library is protected. {e:#}")),
            }
            self.profile = Some(path);
        }
        Ok(())
    }

    fn set_reopen(&mut self, enabled: bool) -> Result<()> {
        ensure!(
            !enabled
                || (self.protected.is_none()
                    && (1..=REOPEN_LIMIT).contains(&self.org.remembered.len())),
            "Remember 1–{REOPEN_LIMIT} individual local files before enabling startup indexing."
        );
        let path = self
            .profile
            .as_ref()
            .context("Organizer unavailable.")?
            .with_file_name(REOPEN_FILE);
        crate::store::save(&path, if enabled { "on" } else { "off" })?;
        self.reopen = enabled;
        Ok(())
    }

    fn active(&self) -> &[Active] {
        self.session.as_ref().map_or(&[], |s| &s.active)
    }

    fn face(&self, key: &str) -> Result<Arc<Font>> {
        self.catalog
            .lookup(key)
            .cloned()
            .context("Choose a face in the current library first.")
    }

    fn overview(&self) -> Value {
        let active: Vec<_> = self
            .active()
            .iter()
            .map(|a| {
                json!({
                    "key":a.font.key, "title":a.font.title(), "path":a.font.path,"count":a.count
                })
            })
            .collect();
        let blocks: Vec<_> = glyphs::BLOCKS.iter().map(|b| b.0).collect();
        let scripts: Vec<_> = SCRIPTS
            .iter()
            .map(|(label, example)| format!("{label} · {example}"))
            .collect();
        let loaded: Vec<_> = self.catalog.fonts.iter().map(|f| &f.key).collect();
        json!({
            "organizer":self.org, "protected":self.protected, "active":active, "loaded":loaded,
            "reopen":self.reopen, "reopenLimit":REOPEN_LIMIT,
            "blocks":blocks, "scripts":scripts, "issues":self.catalog.issues,
            "failures":self.catalog.failures, "copies":self.catalog.copies
        })
    }

    fn index(&mut self, source: Input, mut paths: Vec<PathBuf>, folders: bool) -> Result<Value> {
        let system = matches!(source, Input::Installed);
        let reopen = !matches!(source, Input::Local);
        if reopen {
            ensure!(paths.is_empty(), "Use Add fonts to select a local file.");
        } else {
            ensure!(
                selection(&paths)?.is_empty() || folders,
                "Confirm recursive folder indexing before continuing."
            );
        }
        if matches!(source, Input::Remembered) {
            ensure!(!self.org.remembered.is_empty(), "No saved paths to reopen.");
        }
        let remembered = self.org.remembered.clone();
        let mut existing = if system {
            paths.extend(self.catalog.locals());
            vec![]
        } else {
            self.catalog.fonts.clone()
        };
        let task = Task::new(&Context::default(), move |ctl| {
            let mut failures = vec![];
            if reopen {
                for path in remembered {
                    if ctl.cancelled() {
                        break;
                    }
                    if !crate::store::local(&path) {
                        failures.push("A saved path is not local.".into());
                        continue;
                    }
                    match catalog::check_file(&path) {
                        Ok(()) => paths.push(path),
                        Err(e) => failures.push(format!("{} • {e:#}", path.display())),
                    }
                }
            } else {
                fonts_core::refresh_local_inputs(&mut existing, &paths, ctl)?;
            }
            let mut result = catalog::scan(existing, paths, system, ctl);
            if !reopen && !ctl.cancelled() && result.failures > 0 {
                bail!(
                    "No fonts were added. {} issue(s): {}",
                    result.failures,
                    result
                        .issues
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("\n")
                );
            }
            result.failures += failures.len();
            result.issues.extend(failures.into_iter().take(120));
            Ok(result)
        })?;
        self.job = Some(Job::Index(task, system));
        Ok(json!({"busy":true}))
    }

    fn finish_index(&mut self, result: Catalog, system: bool) -> Value {
        if result.stopped {
            return json!({"busy":false,"state":self.overview(),"focus":null,"added":0,"stopped":true});
        }
        let known: HashSet<_> = self.catalog.fonts.iter().map(|f| f.key.as_str()).collect();
        let mut added = result
            .fonts
            .iter()
            .filter(|f| !known.contains(f.key.as_str()));
        let focus = added.next().map(|f| f.key.clone());
        let count = added.count() + usize::from(focus.is_some());
        self.catalog = result;
        self.renderer = Renderer::default();
        self.mappings = None;
        let focus = if system { None } else { focus };
        json!({"busy":false,"state":self.overview(),"focus":focus,"added":count,"stopped":false})
    }

    fn browse(&mut self, options: faces::Browse) -> Result<Value> {
        let font = self.face(&options.key)?;
        if let Some((key, mappings)) = &self.mappings
            && key == &options.key
        {
            let data = faces::grid(&mut self.renderer, &font, mappings, options)?;
            return Ok(json!({"busy":false,"grid":data}));
        }
        let cache = self.renderer.files.clone();
        let task = Task::new(&Context::default(), move |ctl| {
            let bytes = cache
                .lock()
                .map_err(|_| anyhow::anyhow!("Cannot read the font cache."))?
                .get(&font)?;
            render::coverage(&bytes, font.index, ctl)
        })?;
        self.job = Some(Job::Coverage(task, options));
        Ok(json!({"busy":true}))
    }

    fn progress(&mut self) -> Result<Value> {
        let mut work = self.job.take().context("No task in progress.")?;
        let message = match &mut work {
            Job::Index(task, system) => {
                if let Some(complete) = task.poll() {
                    let mut result = complete?;
                    result.stopped |= task.ctl.cancelled();
                    return Ok(self.finish_index(result, *system));
                }
                task.status.clone()
            }
            Job::Coverage(task, options) => {
                if let Some(complete) = task.poll() {
                    if task.ctl.cancelled() {
                        return Ok(json!({"busy":false,"stopped":true}));
                    }
                    self.mappings = Some((options.key.clone(), complete?));
                    let Job::Coverage(_, options) = work else {
                        unreachable!()
                    };
                    return self.browse(options);
                }
                task.status.clone()
            }
        };
        self.job = Some(work);
        Ok(json!({"busy":true,"message":message}))
    }

    fn find(&self, filter: Filter) -> Result<Value> {
        const PAGE_SIZE: usize = 80;
        ensure!(
            filter.query.len() <= 512
                && filter.style <= 5
                && filter.sort <= 3
                && filter.script <= SCRIPTS.len(),
            "Check the search and filters."
        );
        let search = filter.query.to_lowercase();
        let terms: Vec<_> = search.split_whitespace().collect();
        let active: HashSet<_> = self.active().iter().map(|a| a.font.hash).collect();
        let mut matches: Vec<_> = self
            .catalog
            .fonts
            .iter()
            .filter(|f| {
                let source = match filter.source {
                    0 => true,
                    1 => f.installed,
                    2 => !f.installed,
                    3 => self.org.favorites.contains(&f.key),
                    4 => active.contains(&f.hash),
                    i => self
                        .org
                        .collections
                        .get(i - 5)
                        .is_some_and(|c| c.members.contains(&f.key)),
                };
                let style = match filter.style {
                    1 => f.mono,
                    2 => !f.axes.is_empty(),
                    3 => f.italic,
                    4 => f.weight >= 700,
                    5 => f.weight <= 350,
                    _ => true,
                };
                source
                    && style
                    && (filter.script == 0 || f.supports(filter.script - 1))
                    && terms.iter().all(|word| f.search.contains(word))
            })
            .collect();
        match filter.sort {
            1 => matches.sort_by_key(|f| f.weight),
            2 => matches.sort_by_key(|f| Reverse(f.glyphs)),
            3 => matches.sort_by_key(|f| Reverse(f.bytes)),
            _ => {}
        }
        let pages = matches.len().div_ceil(PAGE_SIZE);
        let focus = filter
            .focus
            .and_then(|key| matches.iter().position(|f| f.key == key));
        let page = focus.map_or_else(
            || filter.page.min(pages.saturating_sub(1)),
            |i| i / PAGE_SIZE,
        );
        let items: Vec<_> = matches.iter().skip(page*PAGE_SIZE).take(PAGE_SIZE).map(|f| json!({
            "key":f.key,"title":f.title(),"family":f.family,"style":f.style,"source":f.source(),
            "active":active.contains(&f.hash),"favorite":self.org.favorites.contains(&f.key),
            "weight":f.weight,"glyphs":f.glyphs,"outline":f.outline,"variable":!f.axes.is_empty(),
            "mono":f.mono,"installed":f.installed,"path":f.path
        })).collect();
        Ok(
            json!({"page":page, "pages":pages, "count":matches.len(),"items":items,"index":focus.unwrap_or(0)%PAGE_SIZE}),
        )
    }

    fn organize(&mut self, change: Change) -> Result<()> {
        ensure!(
            self.protected.is_none(),
            "The organizer is protected. See Collections for recovery."
        );
        let path = self
            .profile
            .as_ref()
            .context("Library directory unavailable.")?;
        let mut updated = Organizer::load(path)?;
        ensure!(
            serde_json::to_vec(&updated)? == serde_json::to_vec(&self.org)?,
            "The organizer changed in another window. Reopen Fonts to reload it."
        );
        match change {
            Change::Favorite { key } => {
                self.face(&key)?;
                toggle(&mut updated.favorites, key);
            }
            Change::Remember { key } => {
                let font = self.face(&key)?;
                ensure!(!font.installed, "Only remember locally added fonts.");
                ensure!(
                    updated.remembered.len() < catalog::MAX_FACES,
                    "Too many saved paths."
                );
                ensure!(
                    !self.reopen || updated.remembered.len() < REOPEN_LIMIT,
                    "Disable reopening at launch to remember more than {REOPEN_LIMIT} files."
                );
                updated.remembered.insert(font.path.clone());
            }
            Change::Forget { path } => {
                ensure!(
                    updated.remembered.remove(&path),
                    "This file is not remembered."
                );
            }
            Change::Name { index, name } => {
                updated.name_collection(index, &name)?;
            }
            Change::Delete { index } => {
                ensure!(index < updated.collections.len(), "Choose a collection.");
                updated.collections.remove(index);
            }
            Change::Membership {
                index,
                keys,
                remove,
            } => {
                ensure!((1..=8).contains(&keys.len()), "Choose 1–8 faces.");
                let collection = updated
                    .collections
                    .get_mut(index)
                    .context("Choose a collection.")?;
                for key in keys {
                    if remove {
                        ensure!(
                            collection.members.remove(&key),
                            "This face is not in the collection."
                        );
                    } else {
                        self.face(&key)?;
                        collection.members.insert(key);
                    }
                }
            }
            Change::SaveSample { text } => updated.save_sample(&text)?,
            Change::RemoveSample { index } => {
                ensure!(index < updated.samples.len(), "Select a saved specimen.");
                updated.samples.remove(index);
            }
        }
        updated.save(path)?;
        self.org = updated;
        Ok(())
    }

    fn archive(&mut self) -> Result<Value> {
        let path = self
            .profile
            .as_ref()
            .context("Library directory unavailable.")?
            .clone();
        ensure!(
            self.protected.is_some() && Organizer::load(&path).is_err(),
            "Only an unreadable organizer can be archived here."
        );
        for n in 1..=100 {
            let backup = path.with_file_name(format!("library.backup-{n}.json"));
            match fs::hard_link(&path, &backup) {
                Ok(()) => {
                    let empty = Organizer::default();
                    self.set_reopen(false)?;
                    empty.save(&path)?;
                    self.org = empty;
                    self.protected = None;
                    return Ok(json!({"state":self.overview(),"backup":backup}));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        bail!("The organizer backup limit has been reached.")
    }

    fn unload(&mut self, key: &str) -> Result<()> {
        let font = self.face(key)?;
        ensure!(
            !font.installed && !self.active().iter().any(|a| a.font.hash == font.hash),
            "Only inactive local files can be removed."
        );
        if self.org.remembered.contains(&font.path) {
            self.organize(Change::Forget {
                path: font.path.clone(),
            })?;
        }
        self.catalog.fonts.retain(|f| f.path != font.path);
        self.mappings = None;
        self.renderer = Renderer::default();
        Ok(())
    }

    fn prepare(&mut self, action: &str, key: Option<String>) -> Result<Value> {
        let (resource, title, details, accept) = match action {
            "activate" => {
                let font = self.face(&key.context("Choose a local face.")?)?;
                ensure!(!font.installed, "Installed fonts do not need activation.");
                ensure!(
                    !self.active().iter().any(|a| a.font.hash == font.hash),
                    "That file is already active."
                );
                let description = format!(
                    "{}\n{}\n\nOnly activate a trusted font you have permission to use. All {} face(s) in this file will be available to other apps in your Windows session until you deactivate or close Fonts. No permanent install.",
                    font.title(),
                    font.path.display(),
                    font.file_faces
                );
                (
                    Resource::Activate(font),
                    "Activate this file?",
                    description,
                    "Activate temporarily",
                )
            }
            "deactivate" => {
                let key = key.context("Choose an active file.")?;
                let entry = self
                    .active()
                    .iter()
                    .find(|entry| entry.font.key == key)
                    .context("This app does not own that resource.")?;
                (
                    Resource::Remove(entry.font.path.clone()),
                    "Deactivate this file?",
                    format!(
                        "{}\n{}\n\nClose any documents that use these faces first.",
                        entry.font.title(),
                        entry.font.path.display()
                    ),
                    "Deactivate",
                )
            }
            "release" => {
                ensure!(!self.active().is_empty(), "There are no active resources.");
                (
                    Resource::Clear,
                    "Deactivate all fonts?",
                    format!(
                        "Release {} active file(s) from this session. Close documents that depend on these fonts first.",
                        self.active().len()
                    ),
                    "Deactivate all",
                )
            }
            _ => bail!("Choose a font resource command."),
        };
        self.prompt_id += 1;
        self.prompt = Some((self.prompt_id, resource));
        Ok(json!({"prompt":self.prompt_id,"title":title,"details":details,"accept":accept}))
    }

    fn confirm(&mut self, prompt: u64) -> Result<Value> {
        let (_, resource) = self
            .prompt
            .take()
            .filter(|(id, _)| *id == prompt)
            .context("Confirmation expired. Review again.")?;
        if self.session.is_none() {
            self.session = Some(Session::new(&Context::default())?);
        }
        let session = self.session.as_mut().context("No Windows font session.")?;
        session.request(resource)?;
        let reply = loop {
            if let Some(reply) = session.poll() {
                break reply;
            }
            thread::park_timeout(Duration::from_millis(250));
        };
        // A notification can fail after a resource changed. Report actual ownership even then.
        let (ok, message) = match reply {
            Ok(message) => (true, message.to_owned()),
            Err(e) => (false, format!("{e:#}")),
        };
        Ok(json!({"state":self.overview(),"ok":ok,"message":message}))
    }

    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        let command: Command = serde_json::from_value(request.clone())?;
        self.profile()?;
        if !matches!(command, Command::Confirm { .. }) {
            self.prompt = None;
        }
        if let Some(work) = &self.job {
            return match command {
                Command::Progress => self.progress(),
                Command::Cancel => {
                    match work {
                        Job::Index(task, _) => task.ctl.stop(),
                        Job::Coverage(task, _) => task.ctl.stop(),
                    }
                    Ok(json!(true))
                }
                _ => bail!("Wait for the current task or cancel first."),
            };
        }
        match command {
            Command::Overview => Ok(self.overview()),
            Command::Selection { paths } => Ok(json!({"folders":selection(&paths)?})),
            Command::Index {
                source,
                paths,
                folders,
            } => self.index(source, paths, folders),
            Command::ReopenAtLaunch { enabled } => {
                self.set_reopen(enabled)?;
                Ok(self.overview())
            }
            Command::Progress | Command::Cancel => bail!("No active task."),
            Command::Find(filter) => self.find(filter),
            Command::Details { key } => Ok(faces::details(self.face(&key)?.as_ref())),
            Command::Proof(options) => {
                let font = self.face(&options.key)?;
                faces::specimen(&mut self.renderer, &font, options)
            }
            Command::Glyphs(options) => self.browse(options),
            Command::Organize { change } => {
                self.organize(change)?;
                Ok(self.overview())
            }
            Command::Unload { key } => {
                self.unload(&key)?;
                Ok(self.overview())
            }
            Command::Archive => self.archive(),
            Command::Prepare { action, key } => self.prepare(&action, key),
            Command::Confirm { prompt } => self.confirm(prompt),
            Command::Decline => Ok(json!(true)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_membership_update_and_concurrent_changes_preserve_library() -> Result<()> {
        let dir = tempfile::tempdir_in(".")?;
        let path = dir.path().join("library.json");
        let mut engine = Engine {
            profile: Some(path.clone()),
            ..Engine::default()
        };
        engine.handle(&json!({"op":"organize","change":{"kind":"name","name":"Signs"}}))?;
        let original = fs::read(&path)?;
        assert!(
            engine
                .handle(&json!({"op":"organize","change":{
                    "kind":"membership","index":0,"keys":["missing"],"remove":false
                }}))
                .is_err()
        );
        assert_eq!(original, fs::read(&path)?);
        let mut concurrent = Organizer::load(&path)?;
        concurrent.save_sample("New sample")?;
        concurrent.save(&path)?;
        assert!(
            engine
                .handle(&json!({"op":"organize","change":{"kind":"delete","index":0}}))
                .is_err()
        );
        assert_eq!(Organizer::load(&path)?.samples, ["New sample"]);
        Ok(())
    }

    #[test]
    fn missing_font_or_stale_confirmation_cannot_start_a_session() -> Result<()> {
        let dir = tempfile::tempdir_in(".")?;
        let mut engine = Engine {
            profile: Some(dir.path().join("library.json")),
            ..Engine::default()
        };
        assert!(
            engine
                .handle(&json!({"op":"prepare","action":"activate","key":"missing"}))
                .is_err()
        );
        assert!(engine.handle(&json!({"op":"confirm","prompt":1})).is_err());
        assert!(
            engine
                .handle(&json!({"op":"prepare","action":"release"}))
                .is_err()
        );
        assert!(engine.session.is_none());
        Ok(())
    }

    #[test]
    fn mixed_inputs_are_checked_before_folder_indexing() -> Result<()> {
        let dir = tempfile::tempdir_in(".")?;
        let root = std::path::absolute(dir.path())?;
        let path = root.join("invalid.ttc");
        fs::write(&path, b"not a collection")?;
        let mut engine = Engine {
            profile: Some(root.join("library.json")),
            ..Engine::default()
        };
        assert!(
            engine
                .handle(&json!({"op":"selection","paths":[root,path]}))
                .is_err()
        );
        let info = engine.handle(&json!({"op":"selection","paths":[root]}))?;
        assert_eq!(info["folders"], json!([root]));
        assert!(
            engine
                .handle(&json!({"op":"index","source":"local","paths":[root]}))
                .is_err()
        );
        assert!(engine.job.is_none() && engine.session.is_none());
        Ok(())
    }

    #[test]
    fn cancelled_scan_keeps_catalog_and_startup_indexing_is_opt_in() -> Result<()> {
        let dir = tempfile::tempdir_in(".")?;
        let path = dir.path().join("library.json");
        let mut engine = Engine {
            profile: Some(path),
            ..Engine::default()
        };
        engine.catalog.copies = 7;
        let stopped = engine.finish_index(
            Catalog {
                stopped: true,
                ..Catalog::default()
            },
            false,
        );
        assert_eq!(stopped["state"]["copies"], 7);
        assert!(
            engine
                .handle(&json!({"op":"reopen_at_launch","enabled":true}))
                .is_err()
        );
        engine
            .org
            .remembered
            .insert(std::path::absolute(dir.path().join("Example.ttf"))?);
        let preference = json!({"op":"reopen_at_launch","enabled":true});
        assert_eq!(engine.handle(&preference)?["reopen"], true);
        assert_eq!(fs::read(dir.path().join(REOPEN_FILE))?, b"on");
        assert!(engine.job.is_none() && engine.session.is_none());
        Ok(())
    }
}
