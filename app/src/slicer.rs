//! Which program opens a model, and opening it. Same three choices as v0.1: find
//! PrusaSlicer, use the OS default app, or a program the user picked.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::settings::Slicer;

/// How a model will open under `choice`.
pub enum Opener {
    Program(PathBuf),
    System,
}

pub fn resolve(choice: &Slicer) -> Opener {
    match choice {
        Slicer::System => Opener::System,
        Slicer::Program(p) if p.exists() => Opener::Program(p.clone()),
        // A chosen program that has gone falls back to auto-detect, then the OS.
        _ => find_prusa().map(Opener::Program).unwrap_or(Opener::System),
    }
}

/// The name shown in the menu and status bar.
pub fn name(choice: &Slicer) -> String {
    match resolve(choice) {
        Opener::System => system_app_label().to_string(),
        Opener::Program(p) => program_name(&p),
    }
}

pub fn system_app_label() -> &'static str {
    if cfg!(windows) {
        "the app Windows opens each file type with"
    } else if cfg!(target_os = "macos") {
        "the app macOS opens each file type with"
    } else {
        "the default app for each file type"
    }
}

fn program_name(p: &Path) -> String {
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if stem.eq_ignore_ascii_case("prusa-slicer") || stem.eq_ignore_ascii_case("prusaslicer") {
        "PrusaSlicer".into()
    } else {
        stem
    }
}

/// Start the program on `model`. `Ok(None)` means the caller should hand the file to the OS.
pub fn open(choice: &Slicer, model: &Path) -> Result<Option<String>, String> {
    let Opener::Program(exe) = resolve(choice) else { return Ok(None) };
    #[cfg(target_os = "macos")]
    let result = if exe.extension().is_some_and(|e| e == "app") {
        Command::new("open").arg("-a").arg(&exe).arg(model).spawn()
    } else {
        Command::new(&exe).arg(model).spawn()
    };
    #[cfg(not(target_os = "macos"))]
    let result = Command::new(&exe).arg(model).spawn();
    let mut child = result.map_err(|e| e.to_string())?;
    // Reap the child when it exits, so it does not stay a zombie on Linux and macOS.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(Some(program_name(&exe)))
}

fn find_prusa() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    {
        for var in ["ProgramFiles", "ProgramW6432"] {
            if let Ok(pf) = std::env::var(var) {
                candidates.push(Path::new(&pf).join("Prusa3D").join("PrusaSlicer").join("prusa-slicer.exe"));
            }
        }
        if let Some(local) = dirs::data_local_dir() {
            candidates.push(local.join("Programs").join("PrusaSlicer").join("prusa-slicer.exe"));
        }
        // The installer registers its path here.
        let hklm = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE);
        if let Ok(k) = hklm.open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\prusa-slicer.exe") {
            if let Ok(v) = k.get_value::<String, _>("") {
                candidates.push(PathBuf::from(v.trim_matches('"')));
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        candidates.push(PathBuf::from("/Applications/Original Prusa Drivers/PrusaSlicer.app"));
        candidates.push(PathBuf::from("/Applications/PrusaSlicer.app"));
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join("Applications/PrusaSlicer.app"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(path) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path).filter(|d| d.is_absolute()) {
                candidates.push(dir.join("prusa-slicer"));
                candidates.push(dir.join("PrusaSlicer"));
            }
        }
    }
    // A macOS .app is a directory; everything else must be a file.
    candidates.into_iter().find(|p| if cfg!(target_os = "macos") { p.exists() } else { p.is_file() })
}
