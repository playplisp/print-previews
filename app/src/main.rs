//! P'lisp Model Previews v0.2 — tracer: a GPUI window that follows the OS light/dark
//! setting, shows a grid of rendered previews for one folder, and opens a model in the
//! slicer on click. The plan is docs/DESIGN.md.

mod grid;
mod slicer;
mod theme;

use std::borrow::Cow;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gpui::{
    div, img, linear_color_stop, linear_gradient, prelude::*, px, size, App, Application, Bounds, ClickEvent,
    Context, FontWeight, ObjectFit, RenderImage, SharedString, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
};
use smallvec::SmallVec;
use theme::{Mode, Theme};

const APP_NAME: &str = "P'lisp Model Previews";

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
    path: PathBuf,
    name: SharedString,
    info: SharedString,
    image: Option<Arc<RenderImage>>,
    failed: bool,
}

struct Previews {
    folder: PathBuf,
    tiles: Vec<Tile>,
    easy_read: bool,
    status: SharedString,
}

impl Previews {
    fn new(folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_appearance(window, |_, _, cx| cx.notify()).detach();
        let mut paths: Vec<PathBuf> = std::fs::read_dir(&folder)
            .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && pp_mesh::is_model(p)).collect())
            .unwrap_or_default();
        paths.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
        let tiles = paths
            .iter()
            .map(|p| Tile {
                name: display_name(p).into(),
                path: p.clone(),
                info: "".into(),
                image: None,
                failed: false,
            })
            .collect();
        let mut this = Previews { folder, tiles, easy_read: false, status: "".into() };
        this.start_renders(cx);
        this
    }

    /// Render every tile on a few background workers, in display order.
    fn start_renders(&mut self, cx: &mut Context<Self>) {
        let queue: Arc<Mutex<VecDeque<(usize, PathBuf)>>> =
            Arc::new(Mutex::new(self.tiles.iter().enumerate().map(|(i, t)| (i, t.path.clone())).collect()));
        let workers = std::thread::available_parallelism().map(|n| (n.get() / 2).clamp(2, 6)).unwrap_or(2);
        for _ in 0..workers {
            let queue = queue.clone();
            cx.spawn(async move |this, cx| loop {
                let Some((i, path)) = queue.lock().unwrap().pop_front() else { break };
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        std::panic::catch_unwind(|| render_file(&path)).unwrap_or_else(|_| Err("could not read".into()))
                    })
                    .await;
                let alive = this.update(cx, |view, cx| {
                    if let Some(tile) = view.tiles.get_mut(i) {
                        match result {
                            Ok((image, info)) => {
                                tile.image = Some(image);
                                tile.info = info.into();
                            }
                            Err(e) => {
                                tile.failed = true;
                                tile.info = e.into();
                            }
                        }
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            })
            .detach();
        }
    }

    fn open(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(tile) = self.tiles.get(i) else { return };
        self.status = match slicer::open(&tile.path) {
            Ok(name) => format!("Opening {} in {name}…", tile.name).into(),
            Err(_) => {
                cx.open_with_system(&tile.path);
                format!("Opening {}…", tile.name).into()
            }
        };
        cx.notify();
    }
}

fn display_name(p: &Path) -> String {
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    match p.extension().map(|e| e.to_string_lossy().to_lowercase()) {
        Some(e) if e != "3mf" => format!("{stem} ({e})"),
        _ => stem,
    }
}

/// Load and render on a background thread. Returns a BGRA image for GPUI and the size line.
fn render_file(path: &Path) -> Result<(Arc<RenderImage>, String), String> {
    let mesh = pp_mesh::load(path).map_err(|e| e.to_string())?;
    if mesh.triangles() == 0 {
        return Err("no mesh".into());
    }
    let view = pp_render::View::default();
    let p = gpu()
        .and_then(|g| g.render(&mesh, view, &pp_render::PALETTE))
        .unwrap_or_else(|| pp_render::render(&mesh, view, &pp_render::PALETTE));
    let mut px = p.rgba;
    for c in px.as_chunks_mut::<4>().0 {
        // GPUI wants premultiplied BGRA
        let a = c[3] as u32;
        let (r, g, b) = (c[0] as u32 * a / 255, c[1] as u32 * a / 255, c[2] as u32 * a / 255);
        c[0] = b as u8;
        c[1] = g as u8;
        c[2] = r as u8;
    }
    let buf = image::RgbaImage::from_raw(p.size as u32, p.size as u32, px).ok_or("bad image size")?;
    let frames: SmallVec<[image::Frame; 1]> = SmallVec::from_elem(image::Frame::new(buf), 1);
    Ok((Arc::new(RenderImage::new(frames)), pp_render::info(&mesh)))
}

impl Render for Previews {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::new(Mode::from_appearance(window.appearance()), self.easy_read);
        let done = self.tiles.iter().filter(|t| t.image.is_some() || t.failed).count();
        let total = self.tiles.len();

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(t.line)
            .bg(t.surface)
            .child(
                div()
                    .font_family(t.font_display)
                    .text_size(px(t.text_size * 1.6))
                    .text_color(t.accent)
                    .child(APP_NAME),
            )
            .child(
                div()
                    .flex_1()
                    .font_family(t.font_lcd)
                    .text_size(px(t.text_size * (if self.easy_read { 1.0 } else { 1.4 })))
                    .text_color(t.text_muted)
                    .overflow_hidden()
                    .child(self.folder.display().to_string()),
            )
            .child(
                div()
                    .id("easy-read")
                    .px_3()
                    .py_1()
                    .rounded(px(t.radius))
                    .border_1()
                    .border_color(if self.easy_read { t.hot } else { t.line_strong })
                    .text_color(if self.easy_read { t.hot } else { t.text })
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_2))
                    .child("Easy Read")
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                        view.easy_read = !view.easy_read;
                        cx.notify();
                    })),
            );

        // Content width: the window less the grid's padding (16 px each side) and a scrollbar.
        let (_, tile_w) = grid::layout(f32::from(window.viewport_size().width) - 32.0 - 12.0);
        let well_w = (tile_w - 16.0).max(0.0);
        let tiles = self.tiles.iter().enumerate().map(|(i, tile)| {
            let well = div()
                .size(px(well_w))
                .rounded(px(t.radius))
                .bg(linear_gradient(180.0, linear_color_stop(t.well_top, 0.0), linear_color_stop(t.well_bottom, 1.0)))
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden();
            let well = match &tile.image {
                Some(image) => well.child(img(image.clone()).size(px(well_w)).object_fit(ObjectFit::Contain)),
                None => well.text_color(t.text_muted).child(if tile.failed { "No preview" } else { "Rendering…" }),
            };
            div()
                .id(("tile", i))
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
                        .child(tile.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(t.text_size * 0.86))
                        .text_color(t.text_muted)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(tile.info.clone()),
                )
                .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| view.open(i, cx)))
        });

        let grid = div()
            .id("grid")
            .flex_1()
            .overflow_y_scroll()
            .p_4()
            .child(div().flex().flex_row().flex_wrap().gap(px(grid::GAP)).children(tiles));

        let status = if self.status.is_empty() {
            let engine = match GPU.get() {
                Some(Some(g)) => format!(" on {}", g.adapter_name),
                Some(None) => " on the CPU".to_string(),
                None => String::new(),
            };
            format!("{total} models · {done} rendered{engine} · click a model to open it")
        } else {
            self.status.to_string()
        };

        div()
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
                    .child(status),
            )
    }
}

fn main() {
    let folder = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .map(|p| std::path::absolute(&p).unwrap_or(p))
        .or_else(dirs::download_dir)
        .unwrap_or_else(|| PathBuf::from("."));

    Application::new().run(move |cx: &mut App| {
        cx.text_system()
            .add_fonts(theme::FONTS.iter().map(|f| Cow::Borrowed(*f)).collect())
            .expect("bundled fonts load");
        let bounds = Bounds::centered(None, size(px(1320.), px(880.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions { title: Some(APP_NAME.into()), ..Default::default() }),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| Previews::new(folder.clone(), window, cx)),
        )
        .expect("open window");
        cx.activate(true);
    });
}
