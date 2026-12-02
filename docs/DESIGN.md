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
| `pp-render` | Turn a mesh into a 640 px RGBA preview. | Start with a port of the v0.1 CPU z-buffer (2× supersampled, one colour per part, outline on silhouettes and depth jumps). It is deterministic and testable. Move to GPU (wgpu offscreen) only for the spin preview. |
| `pp-cache` | Preview and metadata cache keyed by path, size, mtime and renderer version (content hash for slice results). | Platform cache dir through the `directories` crate. PNG files plus one small SQLite index. |
| `pp-watch` | Folder watching. | `notify` crate, 800 ms debounce, keep unchanged tiles and the scroll position (as in v0.1). |
| `pp-slicer` | Find installed slicers, open files in them, read printer profiles, run background slices. | Section 6.1 and 6.3. |
| `print-previews` | The GPUI app. | Section 7. |

The render work runs on a thread pool sized to half the cores. Visible tiles go first, the same as in v0.1.

## 5. Feature parity with v0.1

- A grid of big tiles: preview, name, date, W × D × H in mm, triangle count.
- Folder tiles, Up, address bar, Places (recent folders plus standard folders), Browse, drag a folder onto the window.
- Filter by name (Ctrl/Cmd+F), sort by name or newest, include subfolders, size slider from 200 to 640 px.
- Click opens the model in the slicer. Slicer menu: auto-detect, choose a program, or use the OS default app.
- Right-click: open, show in file manager, copy path, render again.
- Folder watcher. Preview cache. Settings persist (read v0.1's `settings.txt` once to migrate).
- Test modes kept as CLI flags: `--render`, `--shot`, `--icon`.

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

On hover, the model turns. Pre-render about 24 frames at 256 px on the GPU, cache them, and play them at 24 fps.

### 6.7 Version grouping

Group files whose names differ only in a version suffix (`v1`, `v2`, ` (1)`, `_final`, dates) into one stacked tile. The newest version is on top, and a click opens the stack.

### 6.8 Overhang heatmap

Toggle a colouring by face angle to the build plate: neutral below 45°, warm above it, red above 60°. Use the GPU path or a second CPU render.

### 6.9 Send to printer

Send a sliced file to PrusaLink or OctoPrint. Only by explicit user action, never automatic. API keys go in the OS keychain (`keyring` crate) and never in `settings`.

### 6.10 Zip and STEP

- **Zip** (for example Thingiverse downloads): show the models inside a `.zip` as tiles, with no extraction to disk. Opening one extracts it to a temp folder and passes that file to the slicer.
- **STEP**: research item. Option A: convert through an installed PrusaSlicer, which reads STEP. Option B: show a placeholder tile marked "STEP, no preview". Do not ship OpenCascade.

## 7. Interface

**Theme.** Follow the OS appearance and react live when it changes. GPUI reports the window appearance and change events, so map them to two token sets:

| Token | Light | Dark |
|---|---|---|
| Background | `#f4f3f8` | `#0f0d1c` |
| Surface (tile) | `#ffffff` | `#1b1830` |
| Tile preview well | gradient `#fafafc → #e4e2ec` | gradient `#24203d → #17142a` |
| Text | `#1a1726` | `#ece9f6` |
| Secondary text | `#6b6680` | `#9c96b5` |
| Accent (p'lisp purple) | `#4b2a99` | `#9b7bff` |
| Highlight (hot pink) | `#ff4fd8` | `#ff4fd8` |
| Hover border | accent | accent |

Previews stay orange, so models read the same in both themes. Rendered previews have transparent backgrounds, so they sit on the theme's preview well.

**Layout.**

- A slim title-bar toolbar: back/up, a breadcrumb path (click a crumb to jump, click empty space to type a path), search, sort, a size slider and a slicer menu.
- A left sidebar that can be hidden: Recent, Favourites (pin any folder), Downloads, Desktop, Documents.
- A virtualised grid (GPUI `uniform_list` by rows) so 10,000 tiles scroll smoothly.
- A tile shows the preview, the name, and one line with date, size, print time and fit badge.
- A status bar shows the model count, the render queue and the active printer.

**Motion.** Previews fade in when they finish. Tiles move to their new places on add or remove, with a short animation (150 ms ease-out). Respect the OS reduced-motion setting.

**Keyboard.** Arrow keys move the selection, Enter opens, Backspace goes up, Ctrl/Cmd+F searches, Ctrl/Cmd+plus and minus change the size, F5 refreshes, and Space shows a big preview.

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
2. **M2, parity.** The GPUI app with every item in section 5, light and dark.
3. **M3, packages.** The release workflow for all five targets. Signed and notarized Mac build.
4. **M4, print planning.** Print time (6.1), filament (6.2), fits your printer (6.3).
5. **M5, polish.** Health badge, sort/filter, spin preview, version grouping, overhang heatmap.
6. **M6, reach.** Send to printer, zip, STEP research.

## 10. Open questions

1. GPUI on Windows and Linux is newer than on macOS. Spike M2 early and confirm text rendering, IME and HiDPI on all three.
2. CPU or GPU previews for M1? The plan is CPU first (deterministic, already proven) and GPU for the spin preview only.
3. Windows arm64: is a cross-compiled build enough, or does it need a test on real hardware before release?
