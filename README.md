<img src="assets/icon.png" width="96" align="right" alt="">

# P'lisp Model Previews

A small app that shows a big rendered preview of every `.3mf`, `.stl` and `.obj` file in a folder, so you can tell your prints apart at a glance. Click a model to open it in PrusaSlicer (or any slicer you pick).

![P'lisp Model Previews showing a folder of calculator parts](docs/screenshot-v0.2.png)

With **Include subfolders** on, every model below the folder shows in one list, newest first:

![Models from every subfolder in one list](docs/screenshot-v0.2-subfolders.png)

## Download

Get it from the [releases page](../../releases/latest). Each release has one file per system:

| System | File | Notes |
|---|---|---|
| Windows 10 and 11 (64-bit) | `PlispModelPreviews-<version>-windows-x64.exe` | One file, no installer. Double-click it. |
| macOS 11 or later, Apple silicon (M1 and later) | `PlispModelPreviews-<version>-macos-arm64.zip` | Unzip, then drag the app to Applications. |
| Linux, 64-bit (X11 or Wayland) | `PlispModelPreviews-<version>-linux-x64.tar.gz` | Unpack and run `plisp-model-previews`. Needs a desktop with Vulkan or Mesa drivers and glibc 2.35 or later (Ubuntu 22.04 and newer). |

The builds are not code-signed yet, so each system warns the first time:

- **Windows:** SmartScreen may say "Windows protected your PC". Click **More info**, then **Run anyway**.
- **macOS:** open the app once and close the warning. Then open **System Settings ▸ Privacy & Security**, click **Open Anyway**, and confirm. (On macOS 14 and earlier, right-click the app and choose **Open** also works.)

## Quick start

1. Open the app. A short setup asks for your slicer, your look and how much detail you want. **Skip** gives sensible defaults.
2. Pick a folder with **Places ▾**, **Browse…**, the address bar, or by dropping a folder onto the window.
3. Click a model. It opens in your slicer.

## What it does

- **Big previews, drawn on the GPU.** Each model is rendered from its mesh in a three-quarter view, with one colour per part. Without a usable GPU it renders on the CPU instead.
- **Spin on hover.** Rest the pointer on a model and it turns, so you can see the back. This needs a GPU, and it is off while Easy Read is on (less motion).
- **Click to open.** **Opens in ▾** picks PrusaSlicer, Bambu Studio, OrcaSlicer, Cura or any other program, or the system's default app.
- **Watches the folder.** New, deleted, renamed and re-saved files show up on their own.
- **File-manager browsing.** Folder tiles, **Up** (or Backspace), an address bar, **Places** (recent folders, Downloads, Desktop, Documents) and drag-and-drop of a folder onto the window.
- **Filter and sort.** Filter by name (Ctrl+F, ⌘F on a Mac), sort by name or newest first, and include subfolders.
- **A grid that fits the window.** One to six columns, centred on wide screens, with a scrollbar and a **↑ Top** button.
- **Size at a glance.** Each tile shows the model's width × depth × height.
- **Right-click** a model to show it in Explorer, Finder or the file manager, copy its path, or render it again.
- **Light, dark and Easy Read.** It follows the system theme. **Easy Read** switches to the Atkinson Hyperlegible font, larger text and stronger contrast.

Previews are cached, so a folder opens instantly the second time. **Settings ▾ ▸ Clear cache** empties it.

| | Settings | Preview cache |
|---|---|---|
| Windows | `%LOCALAPPDATA%\print-previews\settings.txt` | `%LOCALAPPDATA%\print-previews` |
| macOS | `~/Library/Application Support/print-previews/settings.txt` | `~/Library/Caches/print-previews` |
| Linux | `~/.local/share/print-previews/settings.txt` | `~/.cache/print-previews` |

## Build from source

You need Rust 1.88 or later. On Linux, also install the GPUI system libraries (the list is in `.github/workflows/ci.yml`).

```
cargo build --release -p plisp-model-previews
```

The result is `target/release/plisp-model-previews` (`.exe` on Windows). Windows release builds open without a console window.

The plan and the design decisions are in [docs/DESIGN.md](docs/DESIGN.md).

## Version 0.1

Version 0.1 was a Windows-only C# app. Its source is still in `src/`, and `build.cmd` builds it. Its download is the [v0.1.0 release](../../releases/tag/v0.1.0).

## Releases

Push a tag like `v0.2.0`. The release workflow builds the app on Windows, macOS and Linux runners and attaches all three files to one GitHub release.

## License

MIT. See [LICENSE](LICENSE).
