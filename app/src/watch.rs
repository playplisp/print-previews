//! Watch the open folder so new, deleted, renamed or re-saved files update the view on
//! their own. Events only mark the view dirty; the view refreshes 800 ms after the last
//! one (a save or copy fires many), as v0.1 does.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

pub const DEBOUNCE: Duration = Duration::from_millis(800);

pub struct FolderWatch {
    _watcher: RecommendedWatcher,
    last_event: Arc<Mutex<Option<Instant>>>,
}

impl FolderWatch {
    pub fn new(folder: &Path, recursive: bool) -> Option<Self> {
        let last_event: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
        let sink = last_event.clone();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let relevant = match res {
                // Errors (an overflowed buffer) mean "something changed": refresh.
                Err(_) => true,
                Ok(ev) => !matches!(ev.kind, EventKind::Access(_)) && ev.paths.iter().any(|p| relevant(p)),
            };
            if relevant {
                if let Ok(mut t) = sink.lock() {
                    *t = Some(Instant::now());
                }
            }
        })
        .ok()?;
        let mode = if recursive { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive };
        watcher.watch(folder, mode).ok()?;
        Some(FolderWatch { _watcher: watcher, last_event })
    }

    /// True once, when events have arrived and the last one is older than the debounce.
    pub fn take_due(&self) -> bool {
        let Ok(mut t) = self.last_event.lock() else { return false };
        match *t {
            Some(at) if at.elapsed() >= DEBOUNCE => {
                *t = None;
                true
            }
            _ => false,
        }
    }
}

/// Ignore churn on files the view does not show (G-code exports, temp files), but not
/// folder changes or deletions (a deleted path no longer says what it was).
fn relevant(p: &Path) -> bool {
    pp_mesh::is_model(p) || !p.is_file()
}
