//! Image preloading: `kulisa.preload` decodes images on worker threads ahead of use, so
//! showing them later does not stall a frame. The GPU upload stays on the main thread.
//! Browsers have no threads here: preloading there does nothing and images decode on use.

use std::collections::{HashMap, HashSet};

use kulisa_platform::Assets;
use kulisa_render::Image;

type Decoded = (String, Result<Image, String>);

#[derive(Default)]
pub(crate) struct Preloader {
    #[cfg(not(target_arch = "wasm32"))]
    workers: Option<Workers>,
    /// Paths sent to a worker and not back yet.
    pending: HashSet<String>,
    /// Paths changed on disk while they decoded (live reload): their results are stale.
    stale: HashSet<String>,
    /// Results that arrived while waiting for another one.
    arrived: HashMap<String, Result<Image, String>>,
}

#[cfg(not(target_arch = "wasm32"))]
struct Workers {
    jobs: std::sync::mpsc::Sender<(String, Assets)>,
    done: std::sync::mpsc::Receiver<Decoded>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Workers {
    fn new() -> Workers {
        use std::sync::{Arc, Mutex, mpsc};
        let (jobs, job_rx) = mpsc::channel::<(String, Assets)>();
        let (done_tx, done) = mpsc::channel();
        let job_rx = Arc::new(Mutex::new(job_rx));
        // Two threads keep a scene's images coming without competing with the game for cores.
        let threads =
            std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).clamp(1, 2));
        for i in 0..threads {
            let (job_rx, done_tx) = (job_rx.clone(), done_tx.clone());
            let spawned = std::thread::Builder::new().name(format!("kulisa-preload-{i}")).spawn(move || {
                loop {
                    let job = job_rx.lock().map(|rx| rx.recv());
                    let Ok(Ok((path, assets))) = job else { return };
                    let image = assets
                        .read(&path)
                        .and_then(|b| Image::decode(&b).map_err(|e| format!("{path}: {e}")));
                    if done_tx.send((path, image)).is_err() {
                        return;
                    }
                }
            });
            if let Err(e) = spawned {
                log::warn!("preloading: no worker thread: {e}");
            }
        }
        Workers { jobs, done }
    }
}

impl Preloader {
    /// Starts decoding `path` unless it is decoding already.
    pub(crate) fn request(&mut self, path: &str, assets: &Assets) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.pending.contains(path) || self.arrived.contains_key(path) {
                return;
            }
            let workers = self.workers.get_or_insert_with(Workers::new);
            if workers.jobs.send((path.to_string(), assets.clone())).is_ok() {
                self.pending.insert(path.to_string());
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (path, assets);
    }

    /// The decoded `path` if it was requested: waits for it when it is still decoding.
    /// `None` when it was never requested (decode it now instead).
    pub(crate) fn take(&mut self, path: &str) -> Option<Result<Image, String>> {
        if let Some(r) = self.arrived.remove(path) {
            return Some(r);
        }
        #[cfg(not(target_arch = "wasm32"))]
        while self.pending.contains(path) {
            let Some((p, image)) = self.workers.as_ref().and_then(|w| w.done.recv().ok()) else {
                self.pending.clear();
                return None;
            };
            self.receive(p, image);
            if let Some(r) = self.arrived.remove(path) {
                return Some(r);
            }
        }
        None
    }

    /// Results that are ready, without waiting: about `pixels` worth (at least one), so a
    /// frame never uploads a whole scene's images at once. The rest wait for later frames.
    pub(crate) fn finished(&mut self, pixels: u64) -> Vec<Decoded> {
        #[cfg(not(target_arch = "wasm32"))]
        while let Some((p, image)) = self.workers.as_ref().and_then(|w| w.done.try_recv().ok()) {
            self.receive(p, image);
        }
        let mut out = Vec::new();
        let mut budget = pixels;
        while budget > 0 {
            let Some(path) = self.arrived.keys().next().cloned() else { break };
            let image = self.arrived.remove(&path).expect("the key was just read");
            let size = image.as_ref().map_or(0, |i| u64::from(i.width) * u64::from(i.height));
            budget = budget.saturating_sub(size.max(1));
            out.push((path, image));
        }
        out
    }

    /// The file at `path` changed: a decode under way or done is out of date.
    pub(crate) fn forget(&mut self, path: &str) {
        self.arrived.remove(path);
        if self.pending.contains(path) {
            self.stale.insert(path.to_string());
        }
    }

    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    fn receive(&mut self, path: String, image: Result<Image, String>) {
        self.pending.remove(&path);
        if !self.stale.remove(&path) {
            self.arrived.insert(path, image);
        }
    }
}
