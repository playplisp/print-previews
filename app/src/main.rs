//! P'lisp Model Previews v0.2: a GPUI window that follows the OS light/dark setting and
//! shows a self-sizing grid of rendered previews for one folder, with the folder
//! operations of v0.1 (folder tiles, Up, Places, address bar, Browse, drag and drop,
//! subfolders, sort, filter, refresh, watcher, slicer choice, right-click menu).
//! The plan is docs/DESIGN.md.

// Release builds on Windows open without a console window; debug builds keep it for logs.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod grid;
mod input;
mod scan;
mod settings;
mod slicer;
mod theme;
mod watch;
mod wizard;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    actions, anchored, deferred, div, img, linear_color_stop, linear_gradient, point, prelude::*, px, size, App,
    Application, Bounds, ClickEvent, ClipboardItem, Context, Entity, ExternalPaths, FocusHandle, Focusable, FontWeight,
    Hsla, KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, PathPromptOptions, Pixels,
    Point, RenderImage, ScrollHandle, ScrollWheelEvent, SharedString, TitlebarOptions, Window, WindowBounds, WindowOptions,
};
use input::{InputEvent, TextInput};
use scan::Key;
use settings::{Appearance, Level, Settings, Slicer, Sort};
use smallvec::SmallVec;
use theme::{Mode, Theme};

const APP_NAME: &str = "P'lisp Model Previews";
/// A second click on the same model within this time does not open it again.
const DOUBLE_OPEN_GUARD: Duration = Duration::from_secs(3);
/// A press this soon after the window became active is the click that activated it.
const ACTIVATING_CLICK: Duration = Duration::from_millis(400);
/// How long a status-bar message stays before the counts come back.
const NOTICE_TIME: Duration = Duration::from_secs(6);

actions!(previews, [GoUp, Refresh, FocusFilter, FocusAddress, CloseMenu]);

/// The GPU renderer, made once on first use. None when there is no usable GPU.
static GPU: std::sync::OnceLock<Option<pp_gpu::GpuRenderer>> = std::sync::OnceLock::new();

fn gpu() -> Option<&'static pp_gpu::GpuRenderer> {
    GPU.get_or_init(|| {
        if std::env::var_os("PP_NO_GPU").is_some() {
            return None;
        }
        std::panic::catch_unwind(pp_gpu::GpuRenderer::new).ok().flatten()
    })
    .as_ref()
}

struct Tile {
    key: Key,
    title: SharedString,
    date: SharedString,
    info: SharedString,
    image: Option<Arc<RenderImage>>,
    failed: bool,
}

impl Tile {
    fn new(m: scan::Model) -> Self {
        let date = m
            .key
            .modified
            .map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%-d %b %Y").to_string())
            .unwrap_or_default();
        Tile { key: m.key, title: m.title.into(), date: date.into(), info: "".into(), image: None, failed: false }
    }
}

#[derive(Clone)]
enum MenuKind {
    Places,
    Slicer,
    Settings,
    Tile(PathBuf),
}

struct Menu {
    kind: MenuKind,
    at: Point<Pixels>,
}

#[derive(Clone)]
enum MenuAct {
    Go(PathBuf),
    Open(PathBuf),
    Reveal(PathBuf),
    CopyPath(PathBuf),
    RenderAgain(PathBuf),
    ChooseSlicer,
    SetSlicer(Slicer),
    ClearCache,
    RevealCache,
    Setup,
}

enum MenuItem {
    Label(String),
    Separator,
    Act { label: String, checked: bool, act: MenuAct },
}

struct Previews {
    focus: FocusHandle,
    settings: Settings,
    folder: PathBuf,
    folders: Vec<PathBuf>,
    tiles: Vec<Tile>,
    /// A message in the status bar; it goes back to the counts after `status_until`.
    /// A folder-read error has no end time and stays until a read succeeds.
    status: SharedString,
    status_until: Option<Instant>,
    address: Entity<TextInput>,
    filter: Entity<TextInput>,
    menu: Option<Menu>,
    scroll: ScrollHandle,
    watch: Option<watch::FolderWatch>,
    /// Bumped on every navigation; renders started for an older folder are dropped.
    generation: u64,
    /// Only the newest scan is applied.
    scan_seq: u64,
    /// (generation, file, force): force skips the cache lookup ("Render again").
    queue: VecDeque<(u64, Key, bool)>,
    queued: HashSet<Key>,
    workers: usize,
    slicer_name: String,
    /// Bytes in the preview cache, measured when the Settings menu opens.
    cache_size: Option<u64>,
    last_open: Option<(PathBuf, Instant)>,
    window_title: String,
    /// The setup wizard's page, while it is open.
    wizard: Option<usize>,
    /// Slicers found on this machine, listed in the wizard.
    detected: Vec<(String, PathBuf)>,
    /// The tile turning under the pointer (docs/DESIGN.md §6.6).
    spin: Option<SpinState>,
    spin_seq: u64,
    /// `PP_SHOT=spin`: turn the first tile once its still preview is ready.
    spin_when_ready: bool,
    /// While the scrollbar thumb is dragged: (mouse y, scroll position) when the drag began.
    scroll_drag: Option<(Pixels, Pixels)>,
    /// `PP_SHOT=scrolled` / `bottom`: scroll half way / all the way down (a fraction) once the
    /// grid has laid out.
    scroll_when_ready: Option<f32>,
    /// When the window last became the active window.
    activated_at: Option<Instant>,
    /// The current click is the one that brought the window to the front: it only focuses
    /// the window, so it must not open a model or a folder.
    activating_click: bool,
}

struct SpinState {
    key: Key,
    seq: u64,
    frame: Option<Arc<RenderImage>>,
}

/// Spin frames: size in px (a multiple of 64), degrees per frame, time per frame.
const SPIN_SIZE: u32 = 384;
const SPIN_STEP: f64 = 3.0;
const SPIN_FRAME: Duration = Duration::from_millis(33);

impl Previews {
    fn new(start: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_appearance(window, |_, _, cx| cx.notify()).detach();
        cx.observe_window_activation(window, |v, window, _| {
            if window.is_window_active() {
                v.activated_at = Some(Instant::now());
            }
        })
        .detach();
        let settings = Settings::load();
        let folder = start
            .or_else(|| settings.folder.clone().filter(|f| f.is_dir()))
            .or_else(dirs::download_dir)
            .unwrap_or_else(|| PathBuf::from("."));

        let address = cx.new(|cx| TextInput::new("Type or paste a folder path, then press Enter", cx));
        let filter = cx.new(|cx| TextInput::new("Filter by name (Ctrl+F)", cx));
        cx.subscribe_in(&address, window, |this, input, ev: &InputEvent, window, cx| match ev {
            InputEvent::Submit => {
                let p = scan::parse_address(input.read(cx).text());
                this.navigate(p, cx);
                window.focus(&this.focus);
            }
            InputEvent::Cancel => {
                let f = this.folder.display().to_string();
                input.update(cx, |i, cx| i.set_text(f, cx));
                window.focus(&this.focus);
            }
            InputEvent::Changed => {}
        })
        .detach();
        cx.subscribe_in(&filter, window, |this, input, ev: &InputEvent, window, cx| match ev {
            InputEvent::Changed => cx.notify(),
            InputEvent::Cancel => {
                input.update(cx, |i, cx| i.set_text("", cx));
                window.focus(&this.focus);
                cx.notify();
            }
            InputEvent::Submit => window.focus(&this.focus),
        })
        .detach();

        // Poll the watcher's debounce on the UI thread.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let alive = this.update(cx, |v, cx| {
                if v.watch.as_ref().is_some_and(|w| w.take_due()) && v.folder.is_dir() {
                    v.reload(cx);
                }
                if v.status_until.is_some_and(|t| Instant::now() >= t) {
                    v.status = "".into();
                    v.status_until = None;
                    cx.notify();
                }
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();

        let slicer_name = slicer::name(&settings.slicer);
        let mut this = Previews {
            focus: cx.focus_handle(),
            settings,
            folder: folder.clone(),
            folders: Vec::new(),
            tiles: Vec::new(),
            status: "".into(),
            status_until: None,
            address,
            filter,
            menu: None,
            scroll: ScrollHandle::new(),
            watch: None,
            generation: 0,
            scan_seq: 0,
            queue: VecDeque::new(),
            queued: HashSet::new(),
            workers: 0,
            slicer_name,
            cache_size: None,
            last_open: None,
            window_title: String::new(),
            wizard: None,
            detected: Vec::new(),
            spin: None,
            spin_seq: 0,
            spin_when_ready: false,
            scroll_drag: None,
            scroll_when_ready: None,
            activated_at: None,
            activating_click: false,
        };
        // Trim once at start, so many short sessions cannot grow the cache past its cap.
        cx.background_executor()
            .spawn(async {
                if let Some(c) = cache() {
                    c.trim();
                }
            })
            .detach();
        this.navigate(folder, cx);
        this.screenshot_setup(cx);
        // First launch: offer the setup wizard (not in screenshot runs, which ask for it).
        if !this.settings.setup_done && std::env::var_os("PP_SHOT").is_none() {
            this.open_wizard(0, cx);
        }
        this
    }

    /// `PP_SHOT` puts the window in a known state for docs screenshots and manual checks:
    /// `places`, `slicer`, `settings`, `tile`, `sub`, `newest`, `spin`, `scrolled`, `bottom`, `filter=<text>` or
    /// `wizard=<page 1-4>`, comma-separated.
    fn screenshot_setup(&mut self, cx: &mut Context<Self>) {
        let Ok(spec) = std::env::var("PP_SHOT") else {
            return;
        };
        for part in spec.split(',') {
            match part.trim() {
                "places" => self.menu = Some(Menu { kind: MenuKind::Places, at: point(px(330.), px(80.)) }),
                "slicer" => self.menu = Some(Menu { kind: MenuKind::Slicer, at: point(px(1000.), px(122.)) }),
                "settings" => self.open_menu(MenuKind::Settings, point(px(1000.), px(122.)), cx),
                "tile" => {
                    let listing = scan::scan(&self.folder, self.settings.subfolders, self.settings.sort);
                    if let Some(m) = listing.models.first() {
                        self.menu =
                            Some(Menu { kind: MenuKind::Tile(m.key.path.clone()), at: point(px(200.), px(400.)) });
                    }
                }
                "sub" => {
                    self.settings.subfolders = true;
                    self.rewatch();
                    self.reload(cx);
                }
                "newest" => {
                    self.settings.sort = Sort::Newest;
                    self.reload(cx);
                }
                // The first tile turns as if hovered, once its still preview is ready.
                "spin" => self.spin_when_ready = true,
                "scrolled" => self.scroll_when_ready = Some(0.5),
                "bottom" => self.scroll_when_ready = Some(1.0),
                p if p.starts_with("wizard=") => {
                    let page = p["wizard=".len()..].parse::<usize>().unwrap_or(1).max(1);
                    self.open_wizard(page - 1, cx);
                }
                p => {
                    if let Some(q) = p.strip_prefix("filter=") {
                        let q = q.to_string();
                        self.filter.update(cx, |i, cx| i.set_text(q, cx));
                    }
                }
            }
        }
    }

    // ---- navigation

    fn navigate(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.stop_spin(cx);
        let path = normalize(&std::path::absolute(&path).unwrap_or(path));
        if path.as_os_str().is_empty() || !path.is_dir() {
            self.notice(format!("There is no folder at {}", path.display()), cx);
            return;
        }
        self.folder = path;
        self.settings.remember(&self.folder);
        self.settings.folder = Some(self.folder.clone());
        self.settings.save();
        let shown = self.folder.display().to_string();
        self.address.update(cx, |i, cx| i.set_text(shown, cx));
        self.filter.update(cx, |i, cx| i.set_text("", cx));
        self.menu = None;
        self.status = "".into();
        self.status_until = None;
        self.generation += 1;
        self.queue.clear();
        self.queued.clear();
        self.tiles.clear();
        self.folders.clear();
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.rewatch();
        self.reload(cx);
    }

    fn go_up(&mut self, cx: &mut Context<Self>) {
        if let Some(parent) = self.folder.parent().map(Path::to_path_buf) {
            self.navigate(parent, cx);
        }
    }

    fn rewatch(&mut self) {
        self.watch = None; // drop the old watcher first
        self.watch = watch::FolderWatch::new(&self.folder, self.settings.subfolders);
    }

    /// List the folder again on a background thread. Tiles whose file is unchanged keep
    /// their preview; new and changed files are queued for rendering.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.scan_seq += 1;
        let seq = self.scan_seq;
        let (folder, sub, sort) = (self.folder.clone(), self.settings.subfolders, self.settings.sort);
        cx.spawn(async move |this, cx| {
            let listing = cx.background_executor().spawn(async move { scan::scan(&folder, sub, sort) }).await;
            this.update(cx, |v, cx| {
                if v.scan_seq == seq {
                    v.apply(listing, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn apply(&mut self, listing: scan::Listing, cx: &mut Context<Self>) {
        let mut old: HashMap<Key, Tile> = self.tiles.drain(..).map(|t| (t.key.clone(), t)).collect();
        self.folders = listing.folders;
        self.tiles = listing
            .models
            .into_iter()
            .map(|m| match old.remove(&m.key) {
                Some(mut t) => {
                    t.title = m.title.into(); // the subfolder setting changes titles
                    t
                }
                None => Tile::new(m),
            })
            .collect();
        match listing.error {
            Some(e) => {
                self.status = e.into();
                self.status_until = None;
            }
            None if self.status_until.is_none() => self.status = "".into(),
            None => {}
        }
        // Drop queued renders for files that are gone, and forget them, so they queue
        // again if they come back unchanged.
        let present: HashSet<&Key> = self.tiles.iter().map(|t| &t.key).collect();
        let queued = &mut self.queued;
        self.queue.retain(|(_, k, _)| {
            let keep = present.contains(k);
            if !keep {
                queued.remove(k);
            }
            keep
        });
        let generation = self.generation;
        for t in &self.tiles {
            if t.image.is_none() && !t.failed && self.queued.insert(t.key.clone()) {
                self.queue.push_back((generation, t.key.clone(), false));
            }
        }
        self.spawn_workers(cx);
        cx.notify();
    }

    // ---- spin preview

    /// Turn the hovered tile's model, drawn live on the GPU from a mesh kept there. No spin
    /// without a GPU, or with Easy Read on (it turns on reduced motion).
    fn start_spin(&mut self, key: Key, cx: &mut Context<Self>) {
        if self.settings.easy_read || matches!(GPU.get(), Some(None)) || self.wizard.is_some() {
            return;
        }
        if self.spin.as_ref().is_some_and(|s| s.key == key) {
            return;
        }
        // Only a tile with a still preview: a file that failed to load fails again.
        if !self.tiles.iter().any(|t| t.key == key && t.image.is_some()) {
            return;
        }
        self.stop_spin(cx);
        self.spin_seq += 1;
        let seq = self.spin_seq;
        self.spin = Some(SpinState { key: key.clone(), seq, frame: None });
        let path = key.path.clone();
        cx.spawn(async move |this, cx| {
            let prepared = cx
                .background_executor()
                .spawn(async move {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let mesh = load_mesh(&path)?;
                        gpu()?.prepare_spin(&mesh, &pp_render::PALETTE)
                    }))
                    .ok()
                    .flatten()
                })
                .await;
            let Some(prepared) = prepared else { return };
            // Hover may have ended while the mesh loaded.
            if !this.update(cx, |v, cx| v.spin_wanted(seq, cx)).unwrap_or(false) {
                return;
            }
            let prepared = Arc::new(prepared);
            let mut yaw = pp_render::View::default().yaw;
            loop {
                yaw = (yaw + SPIN_STEP) % 360.0;
                let p = prepared.clone();
                let frame = cx
                    .background_executor()
                    .spawn(async move {
                        let view = pp_render::View { yaw, ..pp_render::View::default() };
                        let f = gpu()?.spin_frame(&p, view, SPIN_SIZE)?;
                        let image = pp_cache::Preview::Image { size: f.size as u32, rgba: f.rgba, info: String::new() };
                        to_gpui(image).ok().map(|(i, _)| i)
                    })
                    .await;
                let Some(frame) = frame else { break };
                let alive = this.update(cx, |v, cx| {
                    let ours = v.spin.as_ref().is_some_and(|s| s.seq == seq);
                    if ours && !v.spin_wanted(seq, cx) {
                        v.stop_spin(cx); // only our own spin, never a newer one
                    }
                    match &mut v.spin {
                        Some(s) if s.seq == seq => {
                            if let Some(old) = s.frame.replace(frame) {
                                cx.drop_image(old, None);
                            }
                            cx.notify();
                            true
                        }
                        _ => {
                            cx.drop_image(frame, None);
                            false
                        }
                    }
                });
                if !alive.unwrap_or(false) {
                    break;
                }
                cx.background_executor().timer(SPIN_FRAME).await;
            }
        })
        .detach();
    }

    /// The spin `seq` should keep going: it is current, its tile is still listed and
    /// shown by the filter, and nothing has turned motion off.
    fn spin_wanted(&self, seq: u64, cx: &App) -> bool {
        let Some(s) = &self.spin else { return false };
        if s.seq != seq || self.settings.easy_read || self.wizard.is_some() {
            return false;
        }
        let query = self.filter.read(cx).text();
        self.tiles.iter().any(|t| t.key == s.key && scan::matches(&t.title, query))
    }

    // ---- the grid's scrollbar

    fn drag_scroll(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((start_y, start_off)) = self.scroll_drag else { return };
        if e.pressed_button != Some(MouseButton::Left) {
            // The button came up outside the window.
            self.end_scroll_drag(cx);
            return;
        }
        if let Some(bar) = scrollbar(&self.scroll) {
            let off = f32::from(start_off) + f32::from(e.position.y - start_y) / bar.travel() * bar.max;
            self.scroll.set_offset(point(px(0.), px(-off.clamp(0.0, bar.max))));
            cx.notify();
        }
    }

    fn end_scroll_drag(&mut self, cx: &mut Context<Self>) {
        if self.scroll_drag.take().is_some() {
            cx.notify();
        }
    }

    fn stop_spin(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.spin.take() {
            if let Some(f) = s.frame {
                cx.drop_image(f, None);
            }
            cx.notify();
        }
    }

    // ---- rendering previews

    fn spawn_workers(&mut self, cx: &mut Context<Self>) {
        let max = std::thread::available_parallelism().map(|n| (n.get() / 2).clamp(2, 6)).unwrap_or(2);
        while self.workers < max && self.workers < self.queue.len() {
            self.workers += 1;
            cx.spawn(async move |this, cx| loop {
                // Pop and retire in one update, so an enqueue never sees a worker that is leaving.
                let job = this
                    .update(cx, |v, _| {
                        let job = v.queue.pop_front();
                        if job.is_none() {
                            v.workers -= 1;
                        }
                        job
                    })
                    .ok()
                    .flatten();
                let Some((generation, key, force)) = job else {
                    break;
                };
                let path = key.path.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        std::panic::catch_unwind(|| preview_file(&path, force))
                            .unwrap_or_else(|_| Err("could not read".into()))
                    })
                    .await;
                if this.update(cx, |v, cx| v.finish(generation, &key, result, cx)).is_err() {
                    break;
                }
            })
            .detach();
        }
    }

    fn finish(
        &mut self,
        generation: u64,
        key: &Key,
        result: Result<(Arc<RenderImage>, String), String>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.generation {
            return;
        }
        self.queued.remove(key);
        if let Some(tile) = self.tiles.iter_mut().find(|t| &t.key == key) {
            match result {
                Ok((image, info)) => {
                    tile.image = Some(image);
                    tile.info = info.into();
                    if self.spin_when_ready && self.tiles.first().is_some_and(|t| &t.key == key) {
                        self.spin_when_ready = false;
                        self.start_spin(key.clone(), cx);
                    }
                }
                Err(e) => {
                    tile.failed = true;
                    tile.info = e.into();
                }
            }
            cx.notify();
        }
    }

    fn render_again(&mut self, path: &Path, cx: &mut Context<Self>) {
        let generation = self.generation;
        if let Some(t) = self.tiles.iter_mut().find(|t| t.key.path == path) {
            if self.queued.insert(t.key.clone()) {
                t.image = None;
                t.failed = false;
                t.info = "".into();
                self.queue.push_front((generation, t.key.clone(), true));
            }
        }
        self.spawn_workers(cx);
        cx.notify();
    }

    // ---- opening

    fn open(&mut self, path: PathBuf, force: bool, cx: &mut Context<Self>) {
        if !force && matches!(&self.last_open, Some((p, at)) if *p == path && at.elapsed() < DOUBLE_OPEN_GUARD) {
            return;
        }
        self.last_open = Some((path.clone(), Instant::now()));
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let msg = match slicer::open(&self.settings.slicer, &path) {
            Ok(Some(program)) => format!("Opening {name} in {program}…"),
            Ok(None) => {
                cx.open_with_system(&path);
                format!("Opening {name}…")
            }
            Err(e) => format!("Could not start the slicer: {e}"),
        };
        self.notice(msg, cx);
    }

    /// Show a message in the status bar for a few seconds.
    fn notice(&mut self, msg: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = msg.into();
        self.status_until = Some(Instant::now() + NOTICE_TIME);
        cx.notify();
    }

    fn set_slicer(&mut self, choice: Slicer, cx: &mut Context<Self>) {
        self.settings.slicer = choice;
        self.slicer_name = slicer::name(&self.settings.slicer);
        self.settings.save();
        cx.notify();
    }

    fn browse(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open folder".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(p) = paths.into_iter().next() {
                    this.update(cx, |v, cx| v.navigate(p, cx)).ok();
                }
            }
        })
        .detach();
    }

    fn choose_slicer(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: cfg!(target_os = "macos"), // a macOS app is a folder
            multiple: false,
            prompt: Some("Use this slicer".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(p) = paths.into_iter().next() {
                    this.update(cx, |v, cx| v.set_slicer(Slicer::Program(p), cx)).ok();
                }
            }
        })
        .detach();
    }

    fn run(&mut self, act: MenuAct, cx: &mut Context<Self>) {
        self.menu = None;
        match act {
            MenuAct::Go(p) => self.navigate(p, cx),
            MenuAct::Open(p) => self.open(p, true, cx),
            MenuAct::Reveal(p) => cx.reveal_path(&p),
            MenuAct::CopyPath(p) => {
                cx.write_to_clipboard(ClipboardItem::new_string(p.display().to_string()));
                self.notice("Path copied.", cx);
            }
            MenuAct::RenderAgain(p) => self.render_again(&p, cx),
            MenuAct::ChooseSlicer => self.choose_slicer(cx),
            MenuAct::SetSlicer(s) => self.set_slicer(s, cx),
            MenuAct::ClearCache => self.clear_cache(cx),
            MenuAct::Setup => self.open_wizard(0, cx),
            MenuAct::RevealCache => {
                if let Some(c) = cache() {
                    let _ = std::fs::create_dir_all(c.dir());
                    cx.reveal_path(c.dir());
                }
            }
        }
        cx.notify();
    }

    fn menu_items(&self, kind: &MenuKind) -> Vec<MenuItem> {
        let act = |label: String, act: MenuAct| MenuItem::Act { label, checked: false, act };
        match kind {
            MenuKind::Places => {
                let mut items: Vec<MenuItem> = self
                    .settings
                    .recent
                    .iter()
                    .filter(|r| r.is_dir())
                    .map(|r| act(r.display().to_string(), MenuAct::Go(r.clone())))
                    .collect();
                if !items.is_empty() {
                    items.push(MenuItem::Separator);
                }
                let home = dirs::home_dir();
                let places = [
                    ("Downloads", dirs::download_dir()),
                    ("Desktop", dirs::desktop_dir()),
                    ("Documents", dirs::document_dir()),
                    ("OneDrive", home.map(|h| h.join("OneDrive"))),
                ];
                for (label, dir) in places {
                    if let Some(d) = dir.filter(|d| d.is_dir()) {
                        items.push(act(label.into(), MenuAct::Go(d)));
                    }
                }
                items
            }
            MenuKind::Slicer => {
                let s = &self.settings.slicer;
                vec![
                    MenuItem::Label(format!("Opens in: {}", self.slicer_name)),
                    MenuItem::Separator,
                    MenuItem::Act {
                        label: "Choose slicer…".into(),
                        checked: matches!(s, Slicer::Program(_)),
                        act: MenuAct::ChooseSlicer,
                    },
                    MenuItem::Act {
                        label: "Auto-detect PrusaSlicer".into(),
                        checked: *s == Slicer::Auto,
                        act: MenuAct::SetSlicer(Slicer::Auto),
                    },
                    MenuItem::Act {
                        label: format!("Use {}", slicer::system_app_label()),
                        checked: *s == Slicer::System,
                        act: MenuAct::SetSlicer(Slicer::System),
                    },
                ]
            }
            MenuKind::Settings => {
                let size = match (cache(), self.cache_size) {
                    (None, _) => "Preview cache: off (no cache folder)".to_string(),
                    (Some(_), None) => "Preview cache: measuring…".to_string(),
                    (Some(_), Some(n)) => format!("Preview cache: {}", human_size(n)),
                };
                let mut items = vec![act("Run setup again…".into(), MenuAct::Setup), MenuItem::Separator];
                items.push(MenuItem::Label(size));
                if cache().is_some() {
                    items.push(act("Clear cache".into(), MenuAct::ClearCache));
                    items.push(act("Show cache folder".into(), MenuAct::RevealCache));
                }
                items
            }
            MenuKind::Tile(p) => vec![
                act(format!("Open in {}", self.slicer_name), MenuAct::Open(p.clone())),
                act(reveal_label().into(), MenuAct::Reveal(p.clone())),
                act("Copy path".into(), MenuAct::CopyPath(p.clone())),
                MenuItem::Separator,
                act("Render again".into(), MenuAct::RenderAgain(p.clone())),
            ],
        }
    }

    fn open_menu(&mut self, kind: MenuKind, at: Point<Pixels>, cx: &mut Context<Self>) {
        if matches!(kind, MenuKind::Settings) {
            self.measure_cache(cx);
        }
        self.menu = Some(Menu { kind, at });
        cx.notify();
    }

    /// Walk the cache folder on a background thread and show its size.
    fn measure_cache(&mut self, cx: &mut Context<Self>) {
        if cache().is_none() {
            return;
        }
        self.cache_size = None;
        cx.spawn(async move |this, cx| {
            let n = cx.background_executor().spawn(async { cache().map(|c| c.size()).unwrap_or(0) }).await;
            this.update(cx, |v, cx| {
                v.cache_size = Some(n);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Delete the cache. Previews on screen stay; they are rendered again when next needed.
    fn clear_cache(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async { cache().map(|c| c.clear()) }).await;
            this.update(cx, |v, cx| match result {
                Some(Err(e)) => {
                    v.notice(format!("Could not clear the cache: {e}"), cx);
                    v.measure_cache(cx);
                }
                _ => {
                    v.cache_size = Some(0);
                    v.notice("Preview cache cleared.", cx);
                }
            })
            .ok();
        })
        .detach();
    }
}

/// Resolve `.` and `..` without touching the disk (`std::path::absolute` keeps `..` on Unix).
fn normalize(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                // `..` at the root stays at the root.
                if out.parent().is_some() {
                    out.pop();
                } else if !out.has_root() {
                    out.push(c);
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn reveal_label() -> &'static str {
    if cfg!(windows) {
        "Show in Explorer"
    } else if cfg!(target_os = "macos") {
        "Show in Finder"
    } else {
        "Show in folder"
    }
}

fn human_size(n: u64) -> String {
    match n {
        n if n >= 1 << 30 => format!("{:.1} GB", n as f64 / (1u64 << 30) as f64),
        n if n >= 1 << 20 => format!("{:.0} MB", n as f64 / (1u64 << 20) as f64),
        n if n >= 1 << 10 => format!("{:.0} KB", n as f64 / 1024.0),
        n => format!("{n} bytes"),
    }
}

/// The preview cache, opened once. None when the OS has no cache folder.
static CACHE: std::sync::OnceLock<Option<pp_cache::Cache>> = std::sync::OnceLock::new();

fn cache() -> Option<&'static pp_cache::Cache> {
    CACHE.get_or_init(|| pp_cache::default_dir().map(|d| pp_cache::Cache::new(d, pp_cache::DEFAULT_CAP))).as_ref()
}

/// The preview for one file, on a background thread: from the cache when this content
/// was seen before, else loaded, rendered and stored. Returns a BGRA image for GPUI and
/// the size line, or why there is no preview.
fn preview_file(path: &Path, force: bool) -> Result<(Arc<RenderImage>, String), String> {
    let Some(c) = cache() else {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        return to_gpui(load_and_render(path, &bytes).0);
    };
    let (key, bytes) = if force {
        c.rehash(path).map_err(|e| e.to_string())?
    } else {
        let (key, bytes) = c.key_for(path).map_err(|e| e.to_string())?;
        if let Some(p) = c.preview(&key, PREVIEW_VERSION) {
            return to_gpui(p);
        }
        match bytes {
            Some(bytes) => (key, bytes),
            // An index hit whose preview is gone: read the file again, so the entry is
            // stored under the key of what is on disk now, not what the index says.
            None => c.rehash(path).map_err(|e| e.to_string())?,
        }
    };
    let (preview, mesh) = load_and_render(path, &bytes);
    let len = bytes.len() as u64;
    drop(bytes);
    // A failure while the file is still being written is not a fact about its content.
    let changed = std::fs::metadata(path).map(|m| m.len() != len).unwrap_or(true);
    if !(changed && matches!(preview, pp_cache::Preview::Failed(_))) {
        let _ = c.store_preview(&key, PREVIEW_VERSION, &preview);
        if let Some(m) = &mesh {
            let _ = c.store_mesh(&key, pp_mesh::VERSION, m);
        }
    }
    to_gpui(preview)
}

/// A cached preview depends on both the loader and the renderer.
const PREVIEW_VERSION: u32 = (pp_render::VERSION << 16) | pp_mesh::VERSION;

/// The mesh for one file, from the cache when this content was loaded before.
/// A stable element id for a tile: a hash of its path.
fn key_id(key: &Key) -> usize {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    key.path.hash(&mut h);
    h.finish() as usize
}

fn load_mesh(path: &Path) -> Option<pp_mesh::Mesh> {
    if let Some(c) = cache() {
        let (key, bytes) = c.key_for(path).ok()?;
        if let Some(m) = c.mesh(&key, pp_mesh::VERSION) {
            return Some(m);
        }
        let bytes = match bytes {
            Some(b) => b,
            None => std::fs::read(path).ok()?,
        };
        return pp_mesh::load_bytes(path, &bytes).ok().filter(|m| m.triangles() > 0);
    }
    let bytes = std::fs::read(path).ok()?;
    pp_mesh::load_bytes(path, &bytes).ok().filter(|m| m.triangles() > 0)
}

fn load_and_render(path: &Path, bytes: &[u8]) -> (pp_cache::Preview, Option<pp_mesh::Mesh>) {
    let mesh = match pp_mesh::load_bytes(path, bytes) {
        Ok(m) if m.triangles() > 0 => m,
        Ok(_) => return (pp_cache::Preview::Failed("no mesh".into()), None),
        Err(e) => return (pp_cache::Preview::Failed(e.to_string()), None),
    };
    let view = pp_render::View::default();
    let p = gpu()
        .and_then(|g| g.render(&mesh, view, &pp_render::PALETTE))
        .unwrap_or_else(|| pp_render::render(&mesh, view, &pp_render::PALETTE));
    let preview = pp_cache::Preview::Image { size: p.size as u32, rgba: p.rgba, info: pp_render::info(&mesh) };
    (preview, Some(mesh))
}

/// Straight RGBA to the premultiplied BGRA image GPUI draws.
fn to_gpui(p: pp_cache::Preview) -> Result<(Arc<RenderImage>, String), String> {
    let (size, mut px, info) = match p {
        pp_cache::Preview::Image { size, rgba, info } => (size, rgba, info),
        pp_cache::Preview::Failed(msg) => return Err(msg),
    };
    for c in px.as_chunks_mut::<4>().0 {
        // GPUI wants premultiplied BGRA
        let a = c[3] as u32;
        let (r, g, b) = (c[0] as u32 * a / 255, c[1] as u32 * a / 255, c[2] as u32 * a / 255);
        c[0] = b as u8;
        c[1] = g as u8;
        c[2] = r as u8;
    }
    let buf = image::RgbaImage::from_raw(size, size, px).ok_or("bad image size")?;
    let frames: SmallVec<[image::Frame; 1]> = SmallVec::from_elem(image::Frame::new(buf), 1);
    Ok((Arc::new(RenderImage::new(frames)), info))
}

/// Where the grid's scrollbar thumb sits, in px. GPUI 0.2 draws no scrollbar of its own.
#[derive(Clone, Copy)]
struct Bar {
    /// Window y of the top of the track.
    top: f32,
    /// How far the grid can scroll, and how far it has.
    max: f32,
    off: f32,
    height: f32,
    thumb_h: f32,
    thumb_top: f32,
}

impl Bar {
    /// How far the thumb can move.
    fn travel(&self) -> f32 {
        (self.height - self.thumb_h).max(1.0)
    }
}

/// The scrollbar for a scroll area, or None when everything fits.
fn scrollbar(scroll: &ScrollHandle) -> Option<Bar> {
    let bounds = scroll.bounds();
    let height = f32::from(bounds.size.height);
    let max = f32::from(scroll.max_offset().height);
    if max < 1.0 || height < 1.0 {
        return None;
    }
    let off = (-f32::from(scroll.offset().y)).clamp(0.0, max);
    let thumb_h = (height * height / (height + max)).clamp(32.0_f32.min(height), height);
    let thumb_top = (height - thumb_h) * off / max;
    Some(Bar { top: f32::from(bounds.origin.y), max, off, height, thumb_h, thumb_top })
}

/// A toolbar button.
fn button(id: &'static str, label: impl Into<SharedString>, on: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .px_3()
        .py_1()
        .rounded(px(t.radius))
        .border_1()
        .border_color(if on { t.hot } else { t.line_strong })
        .text_color(if on { t.hot } else { t.text })
        .cursor_pointer()
        .hover(|s| s.bg(t.surface_2))
        .whitespace_nowrap()
        .child(label.into())
}

/// The box a text input sits in.
fn field(input: &Entity<TextInput>, t: &Theme) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .h(px(t.text_size * 2.0))
        .px_2()
        .rounded(px(t.radius))
        .border_1()
        .border_color(t.line_strong)
        .bg(t.bg)
        .text_color(t.text)
        .overflow_hidden()
        .child(input.clone())
}

impl Render for Previews {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let easy = self.settings.easy_read;
        let mode = match self.settings.appearance {
            Appearance::System => Mode::from_appearance(window.appearance()),
            Appearance::Light => Mode::Light,
            Appearance::Dark => Mode::Dark,
        };
        let t = Theme::new(mode, easy);
        let level = self.settings.level;

        let name = self.folder.file_name().map(|n| n.to_string_lossy().into_owned());
        let title = format!("{APP_NAME} — {}", name.unwrap_or_else(|| self.folder.display().to_string()));
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title;
        }
        let selection: Hsla = t.accent.opacity(0.35);
        for input in [&self.address, &self.filter] {
            if input.read(cx).selection != selection {
                input.update(cx, |i, _| i.selection = selection);
            }
        }

        let query = self.filter.read(cx).text().to_string();
        let done = self.tiles.iter().filter(|t| t.image.is_some() || t.failed).count();
        let total = self.tiles.len();

        // ---- toolbar
        let row1 = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_none()
                    .mr_2()
                    .font_family(t.font_display)
                    .text_size(px(t.text_size * 1.6))
                    .text_color(t.accent)
                    .child(APP_NAME),
            )
            .child(button("up", "Up", false, &t).on_click(cx.listener(|v, _: &ClickEvent, _, cx| v.go_up(cx))))
            .child(
                button("places", "Places ▾", false, &t)
                    .on_click(cx.listener(|v, e: &ClickEvent, _, cx| v.open_menu(MenuKind::Places, e.position(), cx))),
            )
            .child(field(&self.address, &t).flex_1().font_family(t.font_ui))
            .child(
                button("browse", "Browse…", false, &t).on_click(cx.listener(|v, _: &ClickEvent, _, cx| v.browse(cx))),
            );

        let sort_label = match self.settings.sort {
            Sort::Name => "Sort: Name",
            Sort::Newest => "Sort: Newest first",
        };
        let row2 = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(field(&self.filter, &t).w(px(t.text_size * 18.0)))
            .child(button("sort", sort_label, false, &t).on_click(cx.listener(|v, _: &ClickEvent, _, cx| {
                v.settings.sort = if v.settings.sort == Sort::Name { Sort::Newest } else { Sort::Name };
                v.settings.save();
                v.reload(cx);
            })))
            .child(
                button(
                    "subfolders",
                    if self.settings.subfolders { "☑ Include subfolders" } else { "☐ Include subfolders" },
                    self.settings.subfolders,
                    &t,
                )
                .on_click(cx.listener(|v, _: &ClickEvent, _, cx| {
                    v.settings.subfolders = !v.settings.subfolders;
                    v.settings.save();
                    v.rewatch();
                    v.reload(cx);
                })),
            )
            .child(div().flex_1())
            .child(
                button("slicer", format!("Opens in: {} ▾", self.slicer_name), false, &t)
                    .max_w(px(t.text_size * 26.0))
                    .overflow_hidden()
                    .text_ellipsis()
                    .on_click(cx.listener(|v, e: &ClickEvent, _, cx| v.open_menu(MenuKind::Slicer, e.position(), cx))),
            )
            .child(
                button("settings", "Settings ▾", false, &t).on_click(
                    cx.listener(|v, e: &ClickEvent, _, cx| v.open_menu(MenuKind::Settings, e.position(), cx)),
                ),
            )
            .child(button("easy-read", "Easy Read", easy, &t).on_click(cx.listener(|v, _: &ClickEvent, _, cx| {
                v.settings.easy_read = !v.settings.easy_read;
                v.settings.save();
                cx.notify();
            })));

        let header = div()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(t.line)
            .bg(t.surface)
            // The rows line up with the grid content, which is capped and centred.
            .items_center()
            .child(row1.w_full().max_w(px(grid::MAX_CONTENT)))
            .child(row2.w_full().max_w(px(grid::MAX_CONTENT)));

        // ---- grid. Content width: the window less the grid's padding (16 px each side) and a scrollbar.
        let (_, tile_w) = grid::layout(f32::from(window.viewport_size().width) - 32.0 - 12.0);
        let well_w = (tile_w - 16.0).max(0.0);

        let folder_tiles: Vec<_> = self
            .folders
            .iter()
            .enumerate()
            .filter_map(|(i, f)| {
                let name = f.file_name()?.to_string_lossy().into_owned();
                if !scan::matches(&name, &query) {
                    return None;
                }
                let target = f.clone();
                Some(
                    div()
                        .id(("folder", i))
                        .w(px(tile_w))
                        .px_3()
                        .py_2()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .rounded(px(t.radius + 2.0))
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.line)
                        .cursor_pointer()
                        .hover(|s| s.border_color(t.accent))
                        .child(folder_icon(&t))
                        .child(
                            div()
                                .flex_1()
                                .font_weight(FontWeight::BOLD)
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(name),
                        )
                        .on_click(cx.listener(move |v, _: &ClickEvent, _, cx| {
                            if !v.activating_click {
                                v.navigate(target.clone(), cx)
                            }
                        })),
                )
            })
            .collect();

        let mut shown = 0;
        let model_tiles: Vec<_> = self
            .tiles
            .iter()
            .filter(|tile| scan::matches(&tile.title, &query))
            .map(|tile| {
                shown += 1;
                let well = div()
                    .size(px(well_w))
                    .rounded(px(t.radius))
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(t.well_top, 0.0),
                        linear_color_stop(t.well_bottom, 1.0),
                    ))
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden();
                let spinning = self.spin.as_ref().filter(|s| s.key == tile.key).and_then(|s| s.frame.as_ref());
                let well = match spinning.or(tile.image.as_ref()) {
                    Some(image) => well.child(img(image.clone()).size(px(well_w)).object_fit(ObjectFit::Contain)),
                    None => {
                        well.text_color(t.text_muted).child(if tile.failed { "No preview" } else { "Rendering…" })
                    }
                };
                let meta = tile_meta(level, tile);
                let open_path = tile.key.path.clone();
                let menu_path = tile.key.path.clone();
                div()
                    // Keyed by the file, so hover state follows it when tiles shift.
                    .id(("tile", key_id(&tile.key)))
                    .on_hover({
                        let key = tile.key.clone();
                        cx.listener(move |v, hovered: &bool, _, cx| {
                            if *hovered {
                                v.start_spin(key.clone(), cx);
                            } else if v.spin.as_ref().is_some_and(|s| s.key == key) {
                                v.stop_spin(cx);
                            }
                        })
                    })
                    .w(px(tile_w))
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .rounded(px(t.radius + 2.0))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.accent))
                    .child(well)
                    .child(
                        div()
                            .pt_1()
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.text)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(tile.title.clone()),
                    )
                    .when_some(meta, |d, meta| {
                        d.child(
                            div()
                                .text_size(px(t.text_size * 0.86))
                                .text_color(t.text_muted)
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(meta),
                        )
                    })
                    .on_click(cx.listener(move |v, _: &ClickEvent, _, cx| {
                        // The click that brings the window to the front only focuses it.
                        if !v.activating_click {
                            v.open(open_path.clone(), false, cx)
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                            v.open_menu(MenuKind::Tile(menu_path.clone()), e.position, cx)
                        }),
                    )
            })
            .collect();

        let empty = folder_tiles.is_empty() && model_tiles.is_empty();
        let mut content = div().flex().flex_col().gap(px(grid::GAP)).w_full().max_w(px(grid::MAX_CONTENT));
        if !folder_tiles.is_empty() {
            content = content.child(div().flex().flex_row().flex_wrap().gap(px(grid::GAP)).children(folder_tiles));
        }
        if !model_tiles.is_empty() {
            content = content.child(div().flex().flex_row().flex_wrap().gap(px(grid::GAP)).children(model_tiles));
        }
        if empty {
            let msg = if query.trim().is_empty() {
                "No 3MF, STL or OBJ files here. Drop a folder on this window, or pick one from Places."
            } else {
                "Nothing here matches the filter."
            };
            content = content.child(div().p_4().text_color(t.text_muted).child(msg));
        }

        let scroller = div()
            .id("grid")
            .absolute()
            .inset_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p_4()
            .on_mouse_down(MouseButton::Left, cx.listener(|v, _: &MouseDownEvent, window, _| window.focus(&v.focus)))
            // The scrollbar and the Top button read the scroll position, so redraw on every scroll.
            .on_scroll_wheel(cx.listener(|_, _: &ScrollWheelEvent, _, cx| cx.notify()))
            // Centred horizontally only: a column flex here would clip the top of a tall grid.
            .child(div().flex().flex_row().justify_center().child(content));

        let mut grid = div().flex_1().min_h_0().relative().child(scroller);
        if let Some((bar, at)) = scrollbar(&self.scroll).zip(self.scroll_when_ready) {
            self.scroll_when_ready = None;
            self.scroll.set_offset(point(px(0.), px(-(bar.max * at))));
            cx.notify();
        }
        if let Some(bar) = scrollbar(&self.scroll) {
            let dragging = self.scroll_drag.is_some();
            let thumb = div()
                .absolute()
                .top(px(bar.thumb_top))
                .right(px(2.))
                .w(px(8.))
                .h(px(bar.thumb_h))
                .rounded(px(4.))
                .bg(if dragging { t.accent } else { t.line_strong });
            grid = grid.child(
                div()
                    .id("scrollbar")
                    .absolute()
                    .top_0()
                    .right_0()
                    .bottom_0()
                    .w(px(12.))
                    .bg(t.line.opacity(0.35))
                    .occlude()
                    // The track occludes the root, so it forwards drag moves itself.
                    .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| v.drag_scroll(e, cx)))
                    .on_mouse_up(MouseButton::Left, cx.listener(|v, _: &MouseUpEvent, _, cx| v.end_scroll_drag(cx)))
                    // It hides the scroller from the wheel too, so it scrolls the grid itself.
                    .on_scroll_wheel(cx.listener(move |v, e: &ScrollWheelEvent, window, cx| {
                        let dy = f32::from(e.delta.pixel_delta(window.line_height()).y);
                        let off = (-f32::from(v.scroll.offset().y) - dy).clamp(0.0, bar.max);
                        v.scroll.set_offset(point(px(0.), px(-off)));
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                            let y = f32::from(e.position.y) - bar.top;
                            if y < bar.thumb_top || y > bar.thumb_top + bar.thumb_h {
                                // A click on the track jumps so the thumb centres on the pointer.
                                let off = (y - bar.thumb_h / 2.0) / bar.travel() * bar.max;
                                v.scroll.set_offset(point(px(0.), px(-off.clamp(0.0, bar.max))));
                            }
                            v.scroll_drag = Some((e.position.y, -v.scroll.offset().y));
                            cx.notify();
                        }),
                    )
                    .child(thumb),
            );
            if bar.off > 0.0 {
                grid = grid.child(
                    div().absolute().top_3().left_0().right_0().flex().justify_center().child(
                        button("to-top", "↑ Top", false, &t).occlude().shadow_md().on_click(cx.listener(
                            |v, _: &ClickEvent, _, cx| {
                                v.scroll.set_offset(point(px(0.), px(0.)));
                                cx.notify();
                            },
                        )),
                    ),
                );
            }
        }

        let status = if self.status.is_empty() {
            let engine = match GPU.get() {
                Some(Some(g)) => format!(" on {}", g.adapter_name),
                Some(None) => " on the CPU".to_string(),
                None => " from the cache".to_string(),
            };
            let models = if shown == total { format!("{total} models") } else { format!("{shown} of {total} models") };
            let folders = match self.folders.len() {
                0 => String::new(),
                1 => "1 folder · ".into(),
                n => format!("{n} folders · "),
            };
            let hints = match level {
                Level::Advanced => "",
                _ => " · click a model to open it, right-click for more · Backspace goes up",
            };
            format!("{folders}{models} · {done} rendered{engine}{hints}")
        } else {
            self.status.to_string()
        };

        let accent = t.accent;
        let mut root = div()
            .key_context("Previews")
            .track_focus(&self.focus)
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| v.drag_scroll(e, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|v, _: &MouseUpEvent, _, cx| v.end_scroll_drag(cx)))
            // Runs before any tile sees the press. The window may report the activation just
            // before the press or not yet, so both cases count.
            .capture_any_mouse_down(cx.listener(|v, _: &MouseDownEvent, window, _| {
                let recent = v.activated_at.take().is_some_and(|t| t.elapsed() < ACTIVATING_CLICK);
                v.activating_click = recent || !window.is_window_active();
            }))
            .on_action(cx.listener(|v, _: &GoUp, _, cx| {
                if v.wizard.is_none() {
                    v.go_up(cx)
                }
            }))
            .on_action(cx.listener(|v, _: &Refresh, _, cx| {
                if v.wizard.is_none() {
                    v.reload(cx)
                }
            }))
            .on_action(cx.listener(|v, _: &FocusFilter, window, cx| {
                if v.wizard.is_none() {
                    let h = v.filter.read(cx).focus_handle(cx);
                    window.focus(&h);
                }
            }))
            .on_action(cx.listener(|v, _: &FocusAddress, window, cx| {
                if v.wizard.is_none() {
                    let h = v.address.read(cx).focus_handle(cx);
                    window.focus(&h);
                }
            }))
            .on_action(cx.listener(|v, _: &CloseMenu, _, cx| {
                if v.menu.is_some() {
                    v.menu = None;
                    cx.notify();
                } else if v.wizard.is_some() {
                    v.close_wizard(false, cx);
                }
            }))
            .on_drop(cx.listener(|v, paths: &ExternalPaths, _, cx| {
                if v.wizard.is_some() {
                    return;
                }
                if let Some(p) = paths.paths().first() {
                    let dir = if p.is_dir() { Some(p.clone()) } else { p.parent().map(Path::to_path_buf) };
                    if let Some(d) = dir {
                        v.navigate(d, cx);
                    }
                }
            }))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_2().border_color(accent))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .text_color(t.text)
            .font_family(t.font_ui)
            .text_size(px(t.text_size))
            .child(header)
            .child(grid)
            .child(
                div()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(t.line)
                    .bg(t.surface)
                    .text_color(t.text_muted)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(status),
            );

        if let Some(page) = self.wizard {
            root = root.child(self.render_wizard(page, &t, cx));
        }
        if let Some(menu) = &self.menu {
            // A see-through layer catches the click that closes the menu.
            root = root.child(
                div()
                    .id("menu-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|v, _: &MouseDownEvent, _, cx| {
                            v.menu = None;
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|v, _: &MouseDownEvent, _, cx| {
                            v.menu = None;
                            cx.notify();
                        }),
                    ),
            );
            let items = self.menu_items(&menu.kind).into_iter().enumerate().map(|(i, item)| match item {
                MenuItem::Label(s) => div().px_3().py_1().text_color(t.text_muted).child(s).into_any_element(),
                MenuItem::Separator => div().my_1().h(px(1.)).bg(t.line).into_any_element(),
                MenuItem::Act { label, checked, act } => div()
                    .id(("menu-item", i))
                    .flex()
                    .flex_row()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_2))
                    .child(div().w(px(t.text_size)).text_color(t.accent).child(if checked { "✓" } else { "" }))
                    .child(label)
                    .on_click(cx.listener(move |v, _: &ClickEvent, _, cx| v.run(act.clone(), cx)))
                    .into_any_element(),
            });
            root = root.child(
                deferred(
                    anchored().position(menu.at).snap_to_window().child(
                        div()
                            .id("menu")
                            .occlude()
                            .min_w(px(240.))
                            .max_w(px(640.))
                            .py_1()
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.line_strong)
                            .rounded(px(t.radius))
                            .shadow_lg()
                            .children(items),
                    ),
                )
                .with_priority(1),
            );
        }
        root
    }
}

/// The line under a tile's name, by option set: none for Beginner, the size for
/// Intermediate, everything for Advanced. Why a file has no preview always shows.
fn tile_meta(level: Level, tile: &Tile) -> Option<String> {
    if tile.failed {
        return (!tile.info.is_empty()).then(|| tile.info.to_string());
    }
    match level {
        Level::Beginner => None,
        // Until the render is done, a blank line keeps the tile from growing later.
        Level::Intermediate => Some(tile.info.split(" · ").next().filter(|s| !s.is_empty()).unwrap_or("\u{a0}").to_string()),
        Level::Advanced => Some(match (tile.date.is_empty(), tile.info.is_empty()) {
            (_, true) => tile.date.to_string(),
            (true, false) => tile.info.to_string(),
            (false, false) => format!("{} · {}", tile.date, tile.info),
        })
        .filter(|s| !s.is_empty()),
    }
}

/// Small folder glyph drawn with two boxes, so it needs no icon font.
fn folder_icon(t: &Theme) -> gpui::Div {
    div()
        .flex_none()
        .flex()
        .flex_col()
        .child(div().w(px(9.)).h(px(4.)).rounded_t(px(2.)).bg(t.accent))
        .child(div().w(px(22.)).h(px(15.)).rounded(px(2.)).rounded_tl(px(0.)).bg(t.accent))
}

fn main() {
    let start = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .map(|p| if p.is_file() { p.parent().map(Path::to_path_buf).unwrap_or(p) } else { p })
        .filter(|p| p.is_dir())
        .map(|p| std::path::absolute(&p).unwrap_or(p));

    Application::new().run(move |cx: &mut App| {
        cx.text_system()
            .add_fonts(theme::FONTS.iter().map(|f| Cow::Borrowed(*f)).collect())
            .expect("bundled fonts load");
        input::bind_keys(cx);
        let c = Some("Previews");
        cx.bind_keys([
            KeyBinding::new("backspace", GoUp, c),
            KeyBinding::new("alt-up", GoUp, c),
            KeyBinding::new("f5", Refresh, c),
            KeyBinding::new("secondary-f", FocusFilter, c),
            KeyBinding::new("secondary-l", FocusAddress, c),
            KeyBinding::new("escape", CloseMenu, c),
        ]);
        // `PP_WINDOW=3440x1440` opens at another size, for layout checks (an ultrawide, say).
        let (w, h) = std::env::var("PP_WINDOW")
            .ok()
            .and_then(|s| {
                let (w, h) = s.split_once('x')?;
                Some((w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?))
            })
            .filter(|&(w, h)| w.is_finite() && h.is_finite() && w >= 200. && h >= 200.)
            .unwrap_or((1320., 880.));
        let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions { title: Some(APP_NAME.into()), ..Default::default() }),
                    ..Default::default()
                },
                |window, cx| cx.new(|cx| Previews::new(start.clone(), window, cx)),
            )
            .expect("open window");
        window
            .update(cx, |view, window, _| {
                window.focus(&view.focus);
            })
            .ok();
        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_resolves_dot_dot_and_stops_at_the_root() {
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        let p = Path::new(root).join("a").join("b").join("..").join(".").join("c");
        assert_eq!(normalize(&p), Path::new(root).join("a").join("c"));
        assert_eq!(normalize(&Path::new(root).join("..").join("x")), Path::new(root).join("x"));
    }
}
