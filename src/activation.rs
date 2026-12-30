use anyhow::{Context, Result, bail, ensure};
use pulse_ui::egui::Context as UiContext;
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    ptr::null,
    sync::{Arc, mpsc},
    thread,
};
use windows_sys::Win32::{
    Graphics::Gdi::{AddFontResourceExW, RemoveFontResourceExW},
    Storage::FileSystem::FILE_SHARE_READ,
    UI::WindowsAndMessaging::{HWND_BROADCAST, SendNotifyMessageW, WM_FONTCHANGE},
};

use crate::catalog::{Font, check_file};

pub trait Backend {
    fn add(&mut self, path: &Path) -> Result<i32>;
    fn remove(&mut self, path: &Path) -> Result<()>;
    fn notify(&mut self) -> bool;
}

struct Gdi;

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

impl Backend for Gdi {
    fn add(&mut self, path: &Path) -> Result<i32> {
        // Zero flags makes the resource visible to other apps in this Windows session.
        let n = unsafe { AddFontResourceExW(wide(path).as_ptr(), 0, null()) };
        ensure!(
            n > 0,
            "Windows rejected the font. Check its format, permissions and source."
        );
        Ok(n)
    }
    fn remove(&mut self, path: &Path) -> Result<()> {
        let ok = unsafe { RemoveFontResourceExW(wide(path).as_ptr(), 0, null()) };
        ensure!(
            ok != 0,
            "Windows did not release {}. Close apps using the font and retry.",
            path.display()
        );
        Ok(())
    }
    fn notify(&mut self) -> bool {
        unsafe { SendNotifyMessageW(HWND_BROADCAST, WM_FONTCHANGE, 0, 0) != 0 }
    }
}

#[derive(Clone)]
pub struct Active {
    pub font: Arc<Font>,
    pub count: i32,
}

struct Lease {
    info: Active,
    _file: File,
}

pub struct Book<B: Backend> {
    backend: B,
    leases: BTreeMap<PathBuf, Lease>,
}

impl<B: Backend> Book<B> {
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            leases: BTreeMap::new(),
        }
    }
    pub fn list(&self) -> Vec<Active> {
        self.leases.values().map(|v| v.info.clone()).collect()
    }
    pub fn activate(&mut self, font: Arc<Font>) -> Result<()> {
        ensure!(!font.installed, "Installed fonts do not need activation");
        ensure!(
            self.leases.len() < 64,
            "Deactivate an active file first (64-file limit)"
        );
        ensure!(
            !self.leases.contains_key(&font.path)
                && !self.leases.values().any(|v| v.info.font.hash == font.hash),
            "This file is already active"
        );
        check_file(&font.path)?;
        // Retain a read handle through removal so the verified source cannot be
        // overwritten or renamed while this app owns its resource reference.
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&font.path)?;
        font.verified(&file)?;
        let count = self.backend.add(&font.path)?;
        self.leases.insert(
            font.path.clone(),
            Lease {
                info: Active { font, count },
                _file: file,
            },
        );
        ensure!(
            self.backend.notify(),
            "Activated, but some apps may not refresh. Reopen the target app."
        );
        Ok(())
    }
    pub fn remove(&mut self, path: &Path) -> Result<()> {
        ensure!(
            self.leases.contains_key(path),
            "This app did not activate that file"
        );
        self.backend.remove(path)?;
        self.leases.remove(path);
        ensure!(
            self.backend.notify(),
            "Deactivated, but some apps may not refresh. Reopen the target app."
        );
        Ok(())
    }
    pub fn release_all(&mut self) -> Result<()> {
        let mut errors = Vec::new();
        let before = self.leases.len();
        self.leases
            .retain(|path, _| match self.backend.remove(path) {
                Ok(()) => false,
                Err(error) => {
                    errors.push(error.to_string());
                    true
                }
            });
        if self.leases.len() != before && !self.backend.notify() {
            errors.push("Some applications may need to be reopened.".into());
        }
        if !errors.is_empty() {
            bail!("{}", errors.join("\n"));
        }
        Ok(())
    }
}

impl<B: Backend> Drop for Book<B> {
    fn drop(&mut self) {
        let _ = self.release_all();
    }
}

pub enum Command {
    Activate(Arc<Font>),
    Remove(PathBuf),
    Clear,
}

struct Reply {
    active: Vec<Active>,
    result: Result<&'static str>,
}

pub struct Session {
    tx: Option<mpsc::SyncSender<Command>>,
    rx: mpsc::Receiver<Reply>,
    worker: Option<thread::JoinHandle<()>>,
    pub active: Vec<Active>,
    pub busy: bool,
}

impl Session {
    pub fn new(ctx: &UiContext) -> Result<Self> {
        let (tx, commands) = mpsc::sync_channel(1);
        let (out, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let worker = thread::Builder::new()
            .name("Font resources".into())
            .spawn(move || {
                let mut book = Book::new(Gdi);
                while let Ok(command) = commands.recv() {
                    let result = match command {
                        Command::Activate(font) => book
                            .activate(font)
                            .map(|_| "Active until you deactivate or close Fonts."),
                        Command::Remove(path) => book.remove(&path).map(|_| "Font deactivated."),
                        Command::Clear => {
                            book.release_all().map(|_| "All session fonts deactivated.")
                        }
                    };
                    if out
                        .send(Reply {
                            active: book.list(),
                            result,
                        })
                        .is_err()
                    {
                        break;
                    }
                    ctx.request_repaint();
                }
            })?;
        Ok(Self {
            tx: Some(tx),
            rx,
            worker: Some(worker),
            active: Vec::new(),
            busy: false,
        })
    }
    pub fn request(&mut self, command: Command) -> Result<()> {
        ensure!(!self.busy, "A font change is already in progress");
        self.tx
            .as_ref()
            .context("Session has closed")?
            .try_send(command)
            .map_err(|_| anyhow::anyhow!("Cannot reach font worker. Restart Fonts."))?;
        self.busy = true;
        Ok(())
    }
    pub fn poll(&mut self) -> Option<Result<&'static str>> {
        if !self.busy {
            return None;
        }
        match self.rx.try_recv() {
            Ok(reply) => {
                self.busy = false;
                self.active = reply.active;
                Some(reply.result)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.busy = false;
                Some(Err(anyhow::anyhow!(
                    "Font worker stopped. Check the Windows font list; sign out to clear any remaining temporary fonts."
                )))
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        drop(self.tx.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
