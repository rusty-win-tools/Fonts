use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::File,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

use crate::catalog::{MAX_FACES, read_limited, supported};

const MAX_SETTINGS: u64 = 4 << 20;

#[derive(Serialize, Deserialize)]
pub struct Collection {
    pub name: String,
    pub members: BTreeSet<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Organizer {
    version: u8,
    pub favorites: BTreeSet<String>,
    pub collections: Vec<Collection>,
    pub remembered: BTreeSet<PathBuf>,
    pub samples: Vec<String>,
}

impl Default for Organizer {
    fn default() -> Self {
        Self {
            version: 1,
            favorites: BTreeSet::new(),
            collections: Vec::new(),
            remembered: BTreeSet::new(),
            samples: Vec::new(),
        }
    }
}

impl Organizer {
    pub fn load(path: &Path) -> Result<Self> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let org: Self = serde_json::from_slice(&read_limited(&file, MAX_SETTINGS)?)
            .context("Cannot read collections")?;
        ensure!(org.version == 1, "This settings version is not supported");
        ensure!(
            org.collections.len() <= 64
                && org.remembered.len() <= MAX_FACES
                && org.samples.len() <= 24,
            "Organizer limits exceeded"
        );
        ensure!(
            org.remembered
                .iter()
                .all(|path| path.is_absolute() && supported(path)),
            "Invalid saved font path"
        );
        Ok(org)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let bytes = serde_json::to_vec(self)?;
        ensure!(
            bytes.len() as u64 <= MAX_SETTINGS,
            "Organizer exceeds 4 MiB. Remove some unused collections."
        );
        let mut tmp =
            NamedTempFile::new_in(path.parent().context("Missing configuration folder")?)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        tmp.persist(path).map_err(|e| e.error)?;
        Ok(())
    }

    pub fn name_collection(&mut self, index: Option<usize>, input: &str) -> Result<usize> {
        let name = input.trim();
        ensure!(
            !name.is_empty() && name.chars().count() <= 48 && !name.chars().any(char::is_control),
            "Choose a name of 1–48 characters"
        );
        ensure!(
            !self
                .collections
                .iter()
                .enumerate()
                .any(|(i, c)| Some(i) != index && c.name.to_lowercase() == name.to_lowercase()),
            "That collection name is already in use"
        );
        match index {
            Some(i) => {
                self.collections
                    .get_mut(i)
                    .context("Collection not found")?
                    .name = name.into();
                Ok(i)
            }
            None => {
                ensure!(self.collections.len() < 64, "Up to 64 collections");
                self.collections.push(Collection {
                    name: name.into(),
                    members: BTreeSet::new(),
                });
                Ok(self.collections.len() - 1)
            }
        }
    }

    pub fn save_sample(&mut self, text: &str) -> Result<()> {
        ensure!(
            !text.trim().is_empty() && text.chars().count() <= 600,
            "Use a specimen of 1–600 characters"
        );
        ensure!(self.samples.len() < 24, "Up to 24 saved specimens");
        ensure!(
            !self.samples.iter().any(|s| s == text),
            "Specimen is already saved"
        );
        self.samples.push(text.into());
        Ok(())
    }
}

pub fn toggle<T: Ord>(set: &mut BTreeSet<T>, item: T) {
    if !set.remove(&item) {
        set.insert(item);
    }
}
