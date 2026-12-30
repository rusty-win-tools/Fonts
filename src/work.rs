use anyhow::{Result, anyhow};
use pulse_ui::{Latest, egui::Context};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

pub struct Control {
    pub stopped: AtomicBool,
    message: Arc<Latest<String>>,
}

impl Control {
    pub fn new(ctx: &Context) -> Self {
        Self {
            stopped: AtomicBool::new(false),
            message: Latest::new(ctx),
        }
    }
    pub fn cancelled(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
    pub fn report(&self, message: impl Into<String>) {
        self.message.post(message.into());
    }
}

pub struct Task<T> {
    pub ctl: Arc<Control>,
    pub status: String,
    rx: mpsc::Receiver<Result<T>>,
}

impl<T: Send + 'static> Task<T> {
    pub fn new(
        ctx: &Context,
        work: impl FnOnce(&Control) -> Result<T> + Send + 'static,
    ) -> Result<Self> {
        let ctl = Arc::new(Control::new(ctx));
        let other = ctl.clone();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("Fonts worker".into())
            .spawn(move || {
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&other)))
                        .unwrap_or_else(|_| {
                            Err(anyhow!(
                                "Processing stopped unexpectedly. Try another font."
                            ))
                        });
                let _ = tx.send(result);
                ctx.request_repaint();
            })?;
        Ok(Self {
            ctl,
            status: "Preparing…".into(),
            rx,
        })
    }
    pub fn poll(&mut self) -> Option<Result<T>> {
        if let Some(message) = self.ctl.message.take() {
            self.status = message;
        }
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(anyhow!("Worker stopped"))),
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.ctl.stop();
    }
}
