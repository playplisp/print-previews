<img src="assets/icon.png" width="96" align="right" alt="">

# P'lisp Model Previews

A small Windows app that shows a big rendered preview of every `.3mf`, `.stl` and `.obj` file in a folder, so you can tell your prints apart at a glance. Click a model to open it in PrusaSlicer (or any slicer you pick).

![P'lisp Model Previews showing a folder of calculator parts](docs/screenshot.png)

With **Include subfolders** on and the size slider turned down, a whole project fits on one screen:

![Smaller tiles, with models from every subfolder](docs/screenshot-subfolders.png)

## Quick start

1. Download `PlispModelPreviews.exe` (below) and double-click it.
2. Pick a folder with **Places ▾**, **Browse…**, the address bar, or by dropping a folder onto the window.
3. Click a model. It opens in PrusaSlicer.
4. If you use another slicer, click **Slicer ▾ → Choose slicer…** once and pick its `.exe`.

## Download

Get `PlispModelPreviews.exe` from the [latest release](../../releases/latest). It is one file with no installer. Put it anywhere and double-click it. It runs on Windows 10 and 11 with nothing else to install.

Windows SmartScreen may warn the first time, because the file is not code-signed. Click **More info**, then **Run anyway**.

## What it does

- **Big previews.** Each model is rendered from its mesh at 640 px, in a three-quarter view with one colour per part. It does not stretch the small thumbnail inside a 3MF file. If a 3MF has no mesh it can read, the app shows the file's own thumbnail.
- **Click to open.** A click opens the model in PrusaSlicer. Use **Slicer ▾** to pick another program, such as Bambu Studio, OrcaSlicer or Cura, or to use whatever Windows opens each file type with.
- **Watches the folder.** New, deleted, renamed and re-saved files show up on their own in about a second.
- **Explorer-style browsing.** Folder tiles, **↑ Up**, an address bar, **Places** (recent folders, Downloads, Desktop, Documents) and drag-and-drop of a folder onto the window.
- **Filter, sort and size.** Filter by name (Ctrl+F), sort by name or newest first, include subfolders, and a size slider from 200 to 640 px.
- **Size at a glance.** Each tile shows the model's width × depth × height and triangle count.
- **Right-click** a model to show it in Explorer, copy its path or render it again.

Previews are cached in `%LOCALAPPDATA%\print-previews\cache`, so a folder opens instantly the second time. Settings live next to the cache in `settings.txt`. Delete that folder to reset everything.

## Build from source

The app is one C# file that builds with the C# compiler that ships with Windows (.NET Framework 4.8). No SDK or Visual Studio is needed.

```
build.cmd
```

The result is `out\PlispModelPreviews.exe`.

The icon is the p'lisp dummy calculator, stood upright and rendered by the app's own renderer. `PlispModelPreviews.exe --icon model.3mf icon.ico icon.png` makes it again.

## What's next

Version 0.1 is the Windows app, and it is feature-complete. Version 0.2 is a rewrite in Rust with GPUI for Windows, macOS and Linux. It follows the system light or dark theme and adds print-time estimates, a "fits your printer" check, and more. The plan is in [docs/DESIGN.md](docs/DESIGN.md).

## Releases

Push a tag like `v0.1.0`. The release workflow builds the exe on a Windows runner and attaches it to a GitHub release.

## License

MIT. See [LICENSE](LICENSE).
