//! The setup wizard (docs/DESIGN.md §7): four short pages over the main window. Every
//! choice applies at once, so the window behind it is the live preview. "Skip, use
//! defaults" is on every page. It opens on first launch and from Settings ▸ Run setup again.

use gpui::{
    div, img, linear_color_stop, linear_gradient, prelude::*, px, AnyElement, ClickEvent, Context, FontWeight,
    ObjectFit, SharedString,
};

use crate::settings::{Appearance, Level, Slicer, Sort};
use crate::theme::Theme;
use crate::{button, slicer, Previews};

pub const PAGES: usize = 4;
const TITLES: [&str; PAGES] = ["Your slicer", "Appearance", "Your defaults", "Pick a set"];

/// What each option set does, as the cards on the last page say it.
fn level_lines(level: Level) -> [&'static str; 3] {
    match level {
        Level::Beginner => {
            ["Each tile shows its name only", "This folder only, sorted by name", "Keyboard hints in the status bar"]
        }
        Level::Intermediate => [
            "Each tile shows its name and size",
            "Subfolders included, newest first",
            "Keyboard hints in the status bar",
        ],
        Level::Advanced => {
            ["Each tile shows size, triangles and date", "Subfolders included, newest first", "No keyboard hints"]
        }
    }
}

impl Previews {
    pub(crate) fn open_wizard(&mut self, page: usize, cx: &mut Context<Self>) {
        self.menu = None;
        self.stop_spin(cx);
        self.detected = slicer::detect();
        self.wizard = Some(page.min(PAGES - 1));
        cx.notify();
    }

    /// Close the wizard. On a first launch, "Skip, use defaults" puts every wizard choice
    /// back to its default (the start folder stays). Run again later, the wizard only
    /// offers "Close", and Escape always closes, both keeping what the user has.
    pub(crate) fn close_wizard(&mut self, skip: bool, cx: &mut Context<Self>) {
        if skip && self.first_run() {
            self.settings.appearance = Appearance::System;
            self.settings.easy_read = false;
            self.set_slicer(Slicer::Auto, cx);
            self.set_level(Level::Intermediate, cx);
        }
        self.wizard = None;
        self.settings.setup_done = true;
        self.settings.save();
        cx.notify();
    }

    fn first_run(&self) -> bool {
        self.settings.fresh && !self.settings.setup_done
    }

    fn set_level(&mut self, level: Level, cx: &mut Context<Self>) {
        self.settings.apply_level(level);
        self.settings.save();
        self.rewatch();
        self.reload(cx);
    }

    fn set_view(&mut self, subfolders: bool, sort: Sort, cx: &mut Context<Self>) {
        let rewatch = subfolders != self.settings.subfolders;
        self.settings.subfolders = subfolders;
        self.settings.sort = sort;
        self.settings.save();
        if rewatch {
            self.rewatch();
        }
        self.reload(cx);
    }

    pub(crate) fn render_wizard(&self, page: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let body = match page {
            0 => self.page_slicer(t, cx),
            1 => self.page_appearance(t, cx),
            2 => self.page_defaults(t, cx),
            _ => self.page_set(t, cx),
        };
        let last = page + 1 == PAGES;
        let mut nav = div().flex().flex_row().items_center().gap_2().child(
            div()
                .id("wiz-skip")
                .text_color(t.text_muted)
                .cursor_pointer()
                .hover(|s| s.text_color(t.text))
                .child(if self.first_run() { "Skip, use defaults" } else { "Close" })
                .on_click(cx.listener(|v, _: &ClickEvent, _, cx| v.close_wizard(true, cx))),
        );
        nav = nav.child(div().flex_1());
        if page > 0 {
            nav = nav.child(button("wiz-back", "Back", false, t).on_click(cx.listener(
                move |v, _: &ClickEvent, _, cx| {
                    v.wizard = Some(page - 1);
                    cx.notify();
                },
            )));
        }
        nav = nav.child(button("wiz-next", if last { "Finish" } else { "Next" }, true, t).on_click(cx.listener(
            move |v, _: &ClickEvent, _, cx| {
                if last {
                    v.close_wizard(false, cx);
                } else {
                    v.wizard = Some(page + 1);
                    cx.notify();
                }
            },
        )));

        let dots =
            div().flex().flex_row().gap_1().children((0..PAGES).map(|i| {
                div().w(px(22.)).h(px(4.)).rounded(px(2.)).bg(if i <= page { t.accent } else { t.line_strong })
            }));

        let card = div()
            .id("wizard")
            .occlude()
            .w(px(t.text_size * 46.0))
            .max_w_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_6()
            .bg(t.surface)
            .border_1()
            .border_color(t.line_strong)
            .rounded(px(t.radius + 4.0))
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .font_family(t.font_display)
                            .text_size(px(t.text_size * 1.7))
                            .text_color(t.accent)
                            .child("Set up Model Previews"),
                    )
                    .child(dots)
                    .child(div().text_color(t.text_muted).child(format!(
                        "Step {} of {PAGES}: {}",
                        page + 1,
                        TITLES[page]
                    ))),
            )
            .child(body)
            .child(div().h(px(1.)).bg(t.line))
            .child(nav);

        div()
            .id("wizard-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.bg.opacity(0.72))
            .child(card)
            .into_any_element()
    }

    fn page_slicer(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let current = &self.settings.slicer;
        let mut rows: Vec<(String, String, Slicer)> = self
            .detected
            .iter()
            .map(|(name, p)| (name.clone(), p.display().to_string(), Slicer::Program(p.clone())))
            .collect();
        rows.push(("The system's default app".into(), slicer::system_app_label().into(), Slicer::System));
        if let Slicer::Program(p) = current {
            if !self.detected.iter().any(|(_, d)| d == p) {
                rows.insert(0, ("Your choice".into(), p.display().to_string(), current.clone()));
            }
        }
        // Auto picks the first detected PrusaSlicer; show it as that row being chosen.
        let auto = slicer::detect_auto();
        let chosen = |s: &Slicer| match (current, s) {
            (Slicer::Auto, Slicer::Program(p)) => auto.as_ref() == Some(p),
            (Slicer::Auto, Slicer::System) => auto.is_none(),
            (a, b) => a == b,
        };
        let mut list = div().flex().flex_col().gap_1();
        if self.detected.is_empty() {
            list = list.child(
                div().text_color(t.text_muted).child("No PrusaSlicer, Bambu Studio, OrcaSlicer or Cura was found."),
            );
        }
        for (i, (name, detail, choice)) in rows.into_iter().enumerate() {
            let on = chosen(&choice);
            list = list.child(
                choice_row(("wiz-slicer", i), on, t)
                    .child(div().font_weight(FontWeight::BOLD).child(name))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(t.text_size * 0.86))
                            .text_color(t.text_muted)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(detail),
                    )
                    .on_click(cx.listener(move |v, _: &ClickEvent, _, cx| v.set_slicer(choice.clone(), cx))),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child("A click on a model opens it in this program.")
            .child(list)
            .child(
                div().flex().flex_row().child(
                    button("wiz-choose", "Choose another program…", false, t)
                        .on_click(cx.listener(|v, _: &ClickEvent, _, cx| v.choose_slicer(cx))),
                ),
            )
            .into_any_element()
    }

    fn page_appearance(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let a = self.settings.appearance;
        let mut modes = div().flex().flex_row().gap_2();
        for (id, label, value) in [
            ("wiz-system", "Follow system", Appearance::System),
            ("wiz-light", "Light", Appearance::Light),
            ("wiz-dark", "Dark", Appearance::Dark),
        ] {
            modes =
                modes.child(button(id, label, a == value, t).on_click(cx.listener(move |v, _: &ClickEvent, _, cx| {
                    v.settings.appearance = value;
                    v.settings.save();
                    cx.notify();
                })));
        }
        let easy = self.settings.easy_read;
        let left = div()
            .flex()
            .flex_col()
            .gap_3()
            .flex_1()
            .min_w_0()
            .child(div().font_weight(FontWeight::BOLD).child("Light or dark"))
            .child(modes)
            .child(div().pt_2().font_weight(FontWeight::BOLD).child("Easy Read"))
            .child(
                div()
                    .text_color(t.text_muted)
                    .child("A very clear typeface, larger text and stronger contrast, with no glow."),
            )
            .child(div().flex().flex_row().child(
                button("wiz-easy", if easy { "☑ Easy Read on" } else { "☐ Easy Read off" }, easy, t).on_click(
                    cx.listener(|v, _: &ClickEvent, _, cx| {
                        v.settings.easy_read = !v.settings.easy_read;
                        v.settings.save();
                        cx.notify();
                    }),
                ),
            ));
        div().flex().flex_row().gap_6().child(left).child(self.sample_tile(t)).into_any_element()
    }

    /// One tile as the grid shows it, so the look can be judged here.
    fn sample_tile(&self, t: &Theme) -> AnyElement {
        let w = t.text_size * 14.0;
        let sample = self.tiles.iter().find(|tile| tile.image.is_some());
        let well = div()
            .size(px(w - 16.0))
            .rounded(px(t.radius))
            .bg(linear_gradient(180.0, linear_color_stop(t.well_top, 0.0), linear_color_stop(t.well_bottom, 1.0)))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden();
        let (well, title): (_, SharedString) = match sample {
            Some(tile) => (
                well.child(img(tile.image.clone().unwrap()).size(px(w - 16.0)).object_fit(ObjectFit::Contain)),
                tile.title.clone(),
            ),
            None => (well.text_color(t.text_muted).child("Preview"), "Sample".into()),
        };
        div()
            .flex_none()
            .w(px(w))
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .rounded(px(t.radius + 2.0))
            .bg(t.bg)
            .border_1()
            .border_color(t.line)
            .child(well)
            .child(
                div()
                    .pt_1()
                    .font_weight(FontWeight::BOLD)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(title),
            )
            .into_any_element()
    }

    fn page_defaults(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (sub, sort) = (self.settings.subfolders, self.settings.sort);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().font_weight(FontWeight::BOLD).child("Start folder"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .px_2()
                            .py_1()
                            .rounded(px(t.radius))
                            .border_1()
                            .border_color(t.line_strong)
                            .bg(t.bg)
                            .font_family(t.font_lcd)
                            .text_size(px(t.text_size * 1.25))
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(self.folder.display().to_string()),
                    )
                    .child(
                        button("wiz-browse", "Browse…", false, t)
                            .on_click(cx.listener(|v, _: &ClickEvent, _, cx| v.browse(cx))),
                    ),
            )
            .child(div().text_color(t.text_muted).child("The app opens the last folder you looked at."))
            .child(div().pt_2().font_weight(FontWeight::BOLD).child("Folder view"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(
                        button("wiz-sub", if sub { "☑ Include subfolders" } else { "☐ Include subfolders" }, sub, t)
                            .on_click(cx.listener(move |v, _: &ClickEvent, _, cx| v.set_view(!sub, sort, cx))),
                    )
                    .child(
                        button("wiz-name", "Sort by name", sort == Sort::Name, t)
                            .on_click(cx.listener(move |v, _: &ClickEvent, _, cx| v.set_view(sub, Sort::Name, cx))),
                    )
                    .child(
                        button("wiz-newest", "Newest first", sort == Sort::Newest, t)
                            .on_click(cx.listener(move |v, _: &ClickEvent, _, cx| v.set_view(sub, Sort::Newest, cx))),
                    ),
            )
            .into_any_element()
    }

    fn page_set(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let current = self.settings.level;
        let cards = Level::ALL.into_iter().map(|level| {
            // A v0.1 file has no set yet: show none picked rather than claim one.
            let on = self.settings.level_chosen && level == current;
            div()
                .id(SharedString::from(format!("wiz-level-{}", level.name())))
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded(px(t.radius + 2.0))
                .border_2()
                .border_color(if on { t.hot } else { t.line })
                .bg(if on { t.surface_2 } else { t.bg })
                .cursor_pointer()
                .hover(|s| s.border_color(if on { t.hot } else { t.accent }))
                .child(
                    div()
                        .font_family(t.font_display)
                        .text_size(px(t.text_size * 1.25))
                        .text_color(if on { t.hot } else { t.text })
                        .child(level.name()),
                )
                .children(
                    level_lines(level)
                        .into_iter()
                        .map(|l| div().text_size(px(t.text_size * 0.93)).text_color(t.text_muted).child(l)),
                )
                .on_click(cx.listener(move |v, _: &ClickEvent, _, cx| v.set_level(level, cx)))
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child("Each set fills in the folder view. You can still change anything afterwards.")
            .child(div().flex().flex_row().gap_3().children(cards))
            .child(
                div()
                    .text_size(px(t.text_size * 0.93))
                    .text_color(t.text_muted)
                    .child("Print time, fit checks and health badges join these sets as they arrive."),
            )
            .into_any_element()
    }
}

/// A selectable row with a round marker, as in a radio list.
fn choice_row(id: (&'static str, usize), on: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .rounded(px(t.radius))
        .border_1()
        .border_color(if on { t.hot } else { t.line })
        .bg(if on { t.surface_2 } else { t.bg })
        .cursor_pointer()
        .hover(|s| s.border_color(if on { t.hot } else { t.accent }))
        .child(div().w(px(t.text_size)).text_color(t.hot).child(if on { "●" } else { "○" }))
}
