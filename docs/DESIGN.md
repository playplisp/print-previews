# P'lisp Model Previews: design

This file is the single source of truth for where P'lisp Model Previews is going. Update it in the same change as any decision.

## 1. Where it stands

| Version | State |
|---|---|
| **v0.1** | Windows only. C# WinForms on .NET Framework 4.8, built with the compiler that ships with Windows. **Frozen**: bug fixes only, no new features. |
| **v0.2** | Rewrite in Rust with [GPUI](https://www.gpui.rs/). Windows, macOS and Linux. Every new feature lands here. |

## 2. Decisions

| Date | Decision |
|---|---|
| 2026-12-01 | Name: **P'lisp Model Previews** (window title, shortcut, README, release files `PlispModelPreviews*`). Repo `playplisp/print-previews`, MIT license. |
| 2026-12-01 | Formats in v0.1: `.3mf`, `.stl`, `.obj`. Click opens the model in PrusaSlicer, or in a slicer the user picks. |
| 2026-12-01 | Previews are rendered from the mesh at 640 px. A 3MF's embedded thumbnail is a fallback only, because it is small. |
| 2026-12-01 | The folder is watched. Adds, deletes, renames and re-saves update the grid without a manual refresh. |
| 2026-12-01 | App icon: the p'lisp dummy calculator, **standing upright**, in **p'lisp purple** (violet body, dark keys, hot-pink `=` key, pale screen), rendered by the app's own renderer (`--icon`). Preview tiles stay orange. |
| 2026-12-01 | v0.1 is frozen. All new features wait for v0.2 (section 6). |
| 2026-12-01 | v0.2 uses **Rust + GPUI**, follows the OS **light/dark** theme, and has feature parity with v0.1 before anything new. |
| 2026-12-01 | **GitHub-hosted runners only.** This repo is public, and self-hosted runners never go on a public repo. Hosted runners are free for public repos. |
| 2026-12-01 | Packages: Windows (x64, arm64), macOS **universal** (signed and notarized), Linux **.deb and .rpm for x86_64 and arm64**. |
| 2026-12-01 | Printer data comes from the user's **installed** slicer profiles. Do not bundle the slicers' vendor profile bundles (they are AGPL). |
| 2026-12-01 | Commits in this public repo use the project identity. No personal names in code, docs, commits or screenshots. Screenshots use neutral folders (for example `C:\Users\Public\Documents`). |
| 2026-12-01 | v0.2 looks like playplisp.com's default **Neon Arcade** theme (section 7), with its fonts bundled (OFL). It has an **Easy Read** option (Atkinson Hyperlegible, bigger, higher contrast, no glow). |
| 2026-12-01 | v0.2 has a skippable **setup wizard** (slicer, appearance, defaults) with **Beginner / Intermediate / Advanced** option sets. Skipping gives Intermediate. |
| 2026-12-02 | Previews are drawn on the **GPU** (`pp-gpu`, wgpu), so the spin preview is fast. The CPU renderer stays as the test reference and the fallback. |
| 2026-12-02 | The grid **sizes itself** like playplisp.com's apps list (YouTube-style rich grid: min 250 px, max 3 columns). The **size slider is removed**, and so are Ctrl/Cmd+plus and minus. |
| 2026-12-02 | Max 3 columns was too few on an ultrawide screen: the grid now goes up to **6 columns**, and the grid and toolbar are **capped at 2560 px and centred**. |
| 2026-12-02 | The grid has a **visible scrollbar** on the right (click the track to jump, drag the thumb), and a **↑ Top button** appears at the top of the grid once it is scrolled down. GPUI 0.2 draws no scrollbar, so the app draws its own from the `ScrollHandle`. |
| 2026-12-02 | v0.2 **shares** v0.1's `settings.txt` (same path, same keys, both ways) instead of migrating it once, so both versions can run side by side. Keys one version does not know are kept on save. `PP_SETTINGS` points test runs at another file. |
| 2026-12-02 | Folder operations are ported to GPUI (section 5). A missing folder in the address bar shows a message in the status bar instead of v0.1's beep. |
| 2026-12-02 | **Send to printer** covers OctoPrint and Mainsail (Moonraker): headless slice with the installed slicer, upload, and an optional start that always asks "Is the bed clear?" (6.9). |
| 2026-12-02 | The **setup wizard** is built: it opens on first launch and from Settings ▸ Run setup again. Every choice applies at once, so the window behind it is the live preview. On a first launch "Skip, use defaults" puts every wizard choice back to its default (Intermediate, follow system, Easy Read off, auto-detect slicer); run again later, the link reads "Close" and keeps what the user has. Escape always closes without a reset. Keyboard input and drops do not reach the window behind it. A v0.1 settings file has no set, so no set card shows as picked until the user picks one. Appearance can pin Light or Dark. |
| 2026-12-02 | Load and render work is cached by **content hash** (`pp-cache`), with a **Clear cache** button in the Settings menu. |
| 2026-12-01 | Cargo builds put `target/` on another drive through `CARGO_TARGET_DIR` set in the environment, never in the repo config, because CI has no such drive. |

## 3. v0.2 goals

1. **Feature parity with v0.1** (section 5), on all three platforms.
2. **Beautiful and native-feeling.** It follows the OS light/dark setting live, has smooth scrolling over thousands of tiles, and opens in under a second when the cache is warm.
3. **The deferred features** (section 6), in the order of section 9.

Non-goals: editing models, slicing UI, a plugin system.

## 4. Architecture

One Cargo workspace:

| Crate | Job | Notes |
|---|---|---|
| `pp-mesh` | Load `.3mf` (with components, build items and production-extension paths), `.stl` (binary and ASCII), `.obj` (fan-triangulated, negative indices), and later `.zip` and STEP. Bounding box, volume, triangle count. | Pure Rust, no UI. Port of the v0.1 loaders. Golden tests on the v0.1 sample set. |
| `pp-render` | Turn a mesh into a 640 px RGBA preview on the CPU. | Port of the v0.1 z-buffer (2× supersampled, one colour per part, outline on silhouettes and depth jumps). Deterministic: the **reference** for tests and the **fallback** when there is no usable GPU. |
| `pp-gpu` | The same preview on the GPU. | wgpu off-screen: pass 1 draws at 2× into colour and depth; pass 2 finds outlines and box-downsamples. Read back as RGBA. Matches `pp-render` (a test checks coverage and mean colour). Measured 2026-12-02 on an RTX 3080: 2.5–14 ms per model against 50–150 ms on the CPU. The spin preview (6.6) uses it. Returns None (so the app uses `pp-render`) when there is no adapter, the adapter is software, or the mesh is too big for one buffer. `PP_NO_GPU=1` forces the CPU. |
| `pp-cache` | Preview and mesh cache keyed by **file content** (BLAKE3), so each file is loaded and rendered once. | Built 2026-12-02. `<OS cache dir>/print-previews/v1`: `idx/` maps path + size + time to the content hash (a warm folder reads no model files; a file changed in the last 3 s is always hashed, for coarse file-system clocks), `prev/<hash>-v<loader+renderer version>` holds the LZ4 preview and info line (or why it failed), `mesh/<hash>-v<loader version>` the LZ4 triangle soup for the spin preview (up to 4M triangles). Atomic writes, 1 GB cap, least-recently-used trim at start and every 64 MB written. **Render again** re-reads the file and replaces the entry. Measured on the demo set: a 151k-triangle 3MF loads in 158 ms cold and 4 ms from the cached mesh; a cached preview reads in about 1 ms. `PP_CACHE` points test runs elsewhere. |
| `pp-watch` | Folder watching. | Lives in the app for now (`app/src/watch.rs`): `notify` crate, 800 ms debounce, keep unchanged tiles and the scroll position (as in v0.1). |
| `pp-slicer` | Find installed slicers, open files in them, read printer profiles, run background slices. | Section 6.1 and 6.3. |
| `print-previews` | The GPUI app. | Section 7. |

The render work runs on a thread pool sized to half the cores. Visible tiles go first, the same as in v0.1.

## 5. Feature parity with v0.1

- A grid of big tiles: preview, name, date, W × D × H in mm, triangle count.
- Folder tiles, Up, address bar, Places (recent folders plus standard folders), Browse, drag a folder onto the window.
- Filter by name (Ctrl/Cmd+F), sort by name or newest, include subfolders. v0.1's size slider is **removed**: the grid sizes itself (section 7, Layout).
- Click opens the model in the slicer. Slicer menu: auto-detect, choose a program, or use the OS default app.
- Right-click: open, show in file manager, copy path, render again.
- Folder watcher. Preview cache. Settings persist (read v0.1's `settings.txt` once to migrate).
- Test modes kept as CLI flags: `--render`, `--shot`, `--icon`.

State on 2026-12-02: everything above is in v0.2 except the test-mode flags. The preview cache has a **Settings** menu with its size, **Clear cache** and **Show cache folder**. `PP_SHOT` (`places`, `slicer`, `settings`, `tile`, `sub`, `newest`, `filter=<text>`, `wizard=<1-4>`, `spin`) opens the window in a known state for screenshots. Previews render in display order; visible-first ordering is still to do.

## 6. Deferred features (v0.2)

### 6.1 Print time

Three layers. Each one replaces the one before it when it is available.

1. **Rough estimate, instant.** From mesh volume and surface area, with typical settings (0.2 mm layers, 2 perimeters, 15 % infill). Always labelled `≈`.
2. **Embedded time, when present.** G-code and binary G-code (`; estimated printing time (normal mode) = …`) and sliced 3MF/G-code-3MF files. Exact for that slice.
3. **Background slicing, opt-in.** The user picks a printer and print profile. The app runs the slicer CLI (for example `prusa-slicer --export-gcode --load <profile.ini> <model> -o <tmp>`) at low priority, one job at a time, and reads the estimate from the G-code. Results are cached by model content hash plus profile hash. Tiles update as each job ends. The setting is off by default.

### 6.2 Filament estimate

Grams and metres. A rough value from layer 1 of 6.1. The exact value comes from the slice (`; filament used [g]`).

### 6.3 "Fits your printer"

- Read the user's installed slicer profiles. PrusaSlicer stores INI files with `bed_shape` and `max_print_height`. OrcaSlicer and Bambu Studio store JSON with `printable_area` and `printable_height`.
- The user picks the active printer once.
- A tile badge shows **Fits**, **Fits if rotated** (a 90° turn or the bed diagonal) or **Too big**, from the model's bounding box.

### 6.4 Mesh health badge

Count open edges, non-manifold edges, flipped normals and degenerate triangles while the mesh loads. Show a small badge when a mesh has problems, and the details on hover.

### 6.5 Search, sort and filter

Sort by name, date, size, triangle count, print time, or fit. Filter by format, by fit, and by health. Search matches the name and the subfolder path.

### 6.6 Spin preview

On hover, the model turns, drawn live by `pp-gpu` (a few ms per frame). Keep the mesh's vertex buffer on the GPU while it spins, so each frame only changes the view. Without a GPU, pre-render about 24 frames at 256 px with `pp-render` instead.

Built 2026-12-02 (`screenshot-v0.2-spin.png`): `GpuRenderer::prepare_spin` uploads the mesh once (from the mesh cache when it is there), and `spin_frame` draws one 384 px frame per 33 ms, 3° a frame (about 9 s a turn). The fit is the upright cylinder around the model, so it does not zoom as it turns. The pointer leaving the tile stops it, and so do a folder change, a filter that hides it, the file changing, Easy Read and the wizard. Each old frame is freed from GPUI's sprite atlas. No spin while Easy Read is on (reduced motion) or while the wizard is open. **Not yet:** the CPU fallback frames; without a GPU the tile stays still. `PP_SHOT=spin` turns the first tile.

### 6.7 Version grouping

Group files whose names differ only in a version suffix (`v1`, `v2`, ` (1)`, `_final`, dates) into one stacked tile. The newest version is on top, and a click opens the stack.

### 6.8 Overhang heatmap

Toggle a colouring by face angle to the build plate: neutral below 45°, warm above it, red above 60°. Use the GPU path or a second CPU render.

### 6.9 Send to printer (OctoPrint and Mainsail)

Requested 2026-12-02. Send a model straight to an OctoPrint or a Mainsail (Moonraker) printer. PrusaLink comes later through the same interface. It runs only on an explicit user action, never automatically. The connect, retry and stop rules match the project's one-tap printing pipeline, so both behave the same.

1. **Printers.** Settings has a list of printers: name, kind (OctoPrint or Moonraker/Mainsail), host URL, and a default slicing profile for files with no saved settings. API keys go in the OS keychain (`keyring` crate). They never go in `settings.txt`, the log or the status bar.
   - **Import** (asked 2026-12-02): read the printer connections the installed slicers already have, where possible. PrusaSlicer and SuperSlicer keep them as physical printers (`physical_printer/*.ini`: `host_type`, `print_host`, `printhost_apikey`, preset names). OrcaSlicer keeps `print_host` in its machine presets. Cura keeps them in its OctoPrint plugin settings. The user sees the list and ticks which to import. An imported key is copied into the keychain. The slicer's own files are only read, never changed.
   - **Own printers**: the user can add, edit and remove printers (host, type, API key, default profile), with a **Test connection** button.
   - The setup wizard's slicer step (section 7) offers the import and the editor.
2. **Action.** Right-click a model, then **Send to printer ▸ <name>**.
3. **Slice.** Slice headless with the installed PrusaSlicer CLI, using the settings saved in the 3MF project (no profile override). An STL or OBJ has no settings, so the user picks a printer profile from the installed slicer (6.3) first. The G-code goes to a temp folder. The tile shows the progress.
4. **Connect.** Check the printer first:
   - OctoPrint: `GET /api/connection`. If it is closed, `POST /api/connection` with `connect`.
   - Moonraker: `GET /printer/info` must say `ready`.
   - If the printer still does not answer, show "Turn the printer on and check its USB cable", with one **Retry** button. There are no automatic retry loops.
5. **Upload.** OctoPrint: `POST /api/files/local`. Moonraker: `POST /server/files/upload`. Upload only is the default.
6. **Start (optional).** Every start asks "Is the bed clear?" and shows a webcam snapshot when the printer has a webcam. The answer is never remembered.
7. **Stop.** A print that this app started has a **Stop** button:
   - Cancel the job (OctoPrint `POST /api/job` with `cancel`, Moonraker `POST /printer/print/cancel`).
   - When the cancel is done, raise Z by 200 mm with a relative move. Clamp the move to the printer's maximum Z less the current Z.
8. **Errors** show on the tile and in the status bar. The network timeout is 10 s.

Milestone: M6 (section 9), after parity (M2) and the preview cache.

### 6.10 Zip and STEP

- **Zip** (for example Thingiverse downloads): show the models inside a `.zip` as tiles, with no extraction to disk. Opening one extracts it to a temp folder and passes that file to the slicer.
- **STEP**: research item. Option A: convert through an installed PrusaSlicer, which reads STEP. Option B: show a placeholder tile marked "STEP, no preview". Do not ship OpenCascade.

## 7. Interface

**Family look.** The app belongs to the same family as playplisp.com's default theme, **"Vaporwave: Neon Arcade"** (`theme-vapor-arcade` in the site's `themes.css`). Dark mode uses that theme's tokens exactly. Light mode is its daylight sibling: the same hues, deeper so they pass contrast on a pale background. Follow the OS appearance and react live when it changes (GPUI `window.appearance()` and `observe_window_appearance`). The user can pin Light or Dark in settings.

| Token | Light (daylight sibling) | Dark (Neon Arcade) |
|---|---|---|
| Background | `#F4F1FB` | `#0A0614` |
| Surface (tile, bars) | `#FFFFFF` | `#160D2B` |
| Surface 2 (hover) | `#EDE7FA` | `#1C1136` |
| Tile preview well | gradient `#FBFAFE → #E6E0F3` | gradient `#241645 → #110A21` |
| Line / strong line | `#DCD3F0` / `#B9A9E0` | `#2C1B52` / `#3E2670` |
| Text / muted | `#150B2E` / `#5D5480` | `#F0FBFF` / `#8FA6C9` |
| Accent (cyan) | `#007C8F` | `#00E5FF` |
| Hot (pink: selection, toggles on) | `#D1166E` | `#FF2E97` |
| Radius | 6 px (tiles 8 px) | 6 px (tiles 8 px) |

**Fonts.** Bundled in the binary, all SIL Open Font License 1.1, with their licence files in `app/assets/fonts/`:

| Role | Font | Used for |
|---|---|---|
| UI | Rubik (variable) | everything by default |
| Display | Righteous | the app title, wizard headings |
| LCD | VT323 | the folder path and counters, like the calculator's screen |
| Easy Read | Atkinson Hyperlegible (Regular, Bold) | every role, when Easy Read is on |

**Easy Read.** One switch, in the toolbar and in the wizard. It swaps every font for Atkinson Hyperlegible, raises the base size from 14 px to 17 px, raises the muted-text contrast, makes every line the strong line, removes glow effects, and turns on reduced motion. The tracer has the toggle; the setting persists from M2.

Previews stay orange, so models read the same in both themes. Rendered previews have transparent backgrounds, so they sit on the theme's preview well.

**Setup wizard.** On first launch a short wizard offers to set the app up. **"Skip, use defaults"** is on every page and closes it at once; it can be run again from the menu. Four pages:

1. **Your slicer.** Detected slicers are listed (PrusaSlicer, Bambu Studio, OrcaSlicer, Cura, "system default app"). Pick one or browse to an exe/app. Then **Your printers**: import the printer connections those slicers already have, or add your own (6.9). This part can be skipped.
2. **Appearance.** Follow system / Light / Dark and Easy Read on or off, each with a live preview tile.
3. **Your defaults.** Start folder, include subfolders, sort order, and the features from section 6 on or off.
4. **Pick a set.** Three bundles, which fill pages 2 and 3 in one click and can still be changed:

| Setting | Beginner | Intermediate | Advanced |
|---|---|---|---|
| Tile details | name only | name, size | name, size, tris, date, print time, fit badge |
| Subfolders | off | on, grouped | on, flat |
| Sort | name | newest first | newest first, with versions grouped (6.7) |
| Print time / filament (6.1, 6.2) | off | on | on |
| Fits your printer (6.3) | off | on | on, with the printer picker in the toolbar |
| Health badge, overhang view (6.4, 6.8) | off | off | on |
| Keyboard hints in the status bar | on | on | off |

The default when the wizard is skipped is **Intermediate**.

Built 2026-12-02 (`app/src/wizard.rs`, screenshot `docs/screenshot-v0.2-wizard.png`). The sets drive what exists today: tile details, subfolders, sort and keyboard hints. Subfolders are always flat for now (grouped comes with the virtualised grid). The rows for print time, fit, health and the overhang view join each set when those features land. The **Your printers** part of page 1 comes with send to printer (6.9). Settings keys: `level` (`beginner`, `intermediate`, `advanced`), `appearance` (`system`, `light`, `dark`), `setup` (1 once the wizard was closed).

**Layout.**

- A slim title-bar toolbar: back/up, a breadcrumb path (click a crumb to jump, click empty space to type a path), search, sort and a slicer menu. No size slider.
- **The grid sizes itself**, the same way as the apps list on playplisp.com (`web/public/css/app-grid.css`, `.grid-rich`, modelled on YouTube's home-page grid): tiles are at least 250 px wide, the gap is 20 px, there are never more than 6 columns, and the columns stretch to fill the row. So 1 column below 520 px of content, then one more every 270 px: 2 from 520 px, 3 from 790, 4 from 1060, 5 from 1330, 6 from 1600. The grid content and the toolbar rows are never wider than 2560 px and sit centred, so a full-screen ultrawide window keeps six tiles of about 410 px with empty space at the sides. `PP_WINDOW=<w>x<h>` opens the window at a set size for layout checks. Code: `app/src/grid.rs`.
- A left sidebar that can be hidden: Recent, Favourites (pin any folder), Downloads, Desktop, Documents.
- A virtualised grid (GPUI `uniform_list` by rows) so 10,000 tiles scroll smoothly. Keep decoded images only for tiles near the view, at tile size, and read the rest from the disk cache. (The tracer holds every 640 px image in memory, about 1.6 MB per model.)
- A tile shows the preview, the name, and one line with date, size, print time and fit badge.
- A status bar shows the model count, the render queue and the active printer.

**Motion.** Previews fade in when they finish. Tiles move to their new places on add or remove, with a short animation (150 ms ease-out). Respect the OS reduced-motion setting.

**Keyboard.** Arrow keys move the selection, Enter opens, Backspace goes up, Ctrl/Cmd+F searches, F5 refreshes, and Space shows a big preview.

## 8. Platforms and packaging

All builds run on **GitHub-hosted runners**, from tags only, except the cheap Linux checks.

| Platform | Runner | Output |
|---|---|---|
| Windows x64 | `windows-latest` | `PlispModelPreviews-x64.exe` (and a zip) |
| Windows arm64 | `windows-latest` (cross-compile `aarch64-pc-windows-msvc`) | `PlispModelPreviews-arm64.exe` |
| macOS universal | `macos-latest` | `P'lisp Model Previews.app` in a `.dmg`, built for `x86_64` and `aarch64` and joined with `lipo` |
| Linux x86_64 | `ubuntu-latest` | `.deb` (cargo-deb), `.rpm` (cargo-generate-rpm) |
| Linux arm64 | `ubuntu-24.04-arm` | `.deb`, `.rpm` |

**CI cost rule.** Pull requests run `cargo test` and `clippy` on Linux only. The full matrix runs on version tags. Mac jobs run only at release time.

**macOS signing.** Sign with the existing **Developer ID Application** certificate, using the hardened runtime. Notarize with `notarytool` (App Store Connect API key) and staple the ticket. Ship the whole `.app` in a DMG. Any future updater must replace the **whole app bundle**, never the inner binary, because a bare-binary swap breaks the signature and Gatekeeper refuses the app.

The repo owner adds these as **repository secrets** in GitHub settings, never in chat or in the repo:

| Secret | Holds |
|---|---|
| `APPLE_CERT_P12_BASE64` | Developer ID Application certificate and key, `.p12`, base64 |
| `APPLE_CERT_PASSWORD` | Password of that `.p12` |
| `APPLE_TEAM_ID` | Team ID |
| `APPLE_API_KEY_P8_BASE64` | App Store Connect API key for notarization, base64 |
| `APPLE_API_KEY_ID` | Key ID |
| `APPLE_API_ISSUER_ID` | Issuer ID |

**Windows signing.** None for now (SmartScreen warns once). Revisit if users report trouble.

**Identifiers.** Bundle ID `com.playplisp.printpreviews`. Linux package name `print-previews`, with a `.desktop` file and the icon at 16 to 512 px.

**Settings and cache paths** come from the `directories` crate: `%LOCALAPPDATA%\print-previews` on Windows, `~/Library/Caches/com.playplisp.printpreviews` on macOS, `$XDG_CACHE_HOME/print-previews` on Linux.

## 9. Milestones

1. **M1, core.** `pp-mesh` and `pp-render` with golden image tests against v0.1 output. A CLI `--render` matches v0.1.
2. **M2, parity.** The GPUI app with every item in section 5, light and dark, Neon Arcade look, Easy Read, and the setup wizard with its three option sets. (Tracer done first: one window, theme-aware grid of rendered tiles, click to open.)
3. **M3, packages.** The release workflow for all five targets. Signed and notarized Mac build.
4. **M4, print planning.** Print time (6.1), filament (6.2), fits your printer (6.3).
5. **M5, polish.** Health badge, sort/filter, spin preview, version grouping, overhang heatmap.
6. **M6, reach.** Send to printer (OctoPrint and Mainsail, 6.9), zip, STEP research.

## 10. Open questions

1. GPUI on Windows and Linux is newer than on macOS. Spike M2 early and confirm text rendering, IME and HiDPI on all three.
2. ~~CPU or GPU previews?~~ Answered 2026-12-02: GPU for tiles and spin, CPU as the reference and fallback (section 2).
3. Windows arm64: is a cross-compiled build enough, or does it need a test on real hardware before release?
4. The site screenshot shared on 2026-12-01 showed pink accents and a wide display face, which is closer to the site's "Sunset Grid" theme. The request named Neon Arcade (the site's default), so section 7 uses Neon Arcade. A theme picker that offers the site's other themes is a later option.
