//! Find PrusaSlicer and open a model in it. Falls back to the OS default app (caller).

use std::path::{Path, PathBuf};
use std::process::Command;

/// Open `model` in PrusaSlicer. Returns the slicer's name, or an error when none is found.
pub fn open(model: &Path) -> Result<&'static str, String> {
    let exe = find_prusa().ok_or("PrusaSlicer not found")?;
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg("-a").arg(&exe).arg(model).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(not(target_os = "macos"))]
    {
        Command::new(&exe).arg(model).spawn().map_err(|e| e.to_string())?;
    }
    Ok("PrusaSlicer")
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
