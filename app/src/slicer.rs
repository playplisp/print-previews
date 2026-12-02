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
    let key = stem.to_ascii_lowercase().replace(['-', ' ', '_'], "");
    match key.as_str() {
        "prusaslicer" => "PrusaSlicer".into(),
        "bambustudio" => "Bambu Studio".into(),
        "orcaslicer" => "OrcaSlicer".into(),
        "ultimakercura" | "cura" => "UltiMaker Cura".into(),
        _ => stem,
    }
}

/// The program the Auto choice opens, if any.
pub fn detect_auto() -> Option<PathBuf> {
    find_prusa()
}

/// The slicers installed on this machine, by name, for the setup wizard.
pub fn detect() -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    if let Some(p) = find_prusa() {
        found.push(("PrusaSlicer".to_string(), p));
    }
    for (name, p) in [
        ("Bambu Studio", find(&["Bambu Studio/bambu-studio.exe"], &["BambuStudio.app"], &["bambu-studio"])),
        ("OrcaSlicer", find(&["OrcaSlicer/orca-slicer.exe"], &["OrcaSlicer.app"], &["orca-slicer"])),
        ("UltiMaker Cura", find_cura()),
    ] {
        if let Some(p) = p {
            found.push((name.to_string(), p));
        }
    }
    found
}

/// Look for a program in Program Files (Windows), /Applications (macOS) or PATH (Linux).
#[allow(unused_variables)]
fn find(windows: &[&str], mac: &[&str], linux: &[&str]) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    {
        for var in ["ProgramFiles", "ProgramW6432"] {
            if let Ok(pf) = std::env::var(var) {
                candidates.extend(windows.iter().map(|w| Path::new(&pf).join(w)));
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        candidates.extend(mac.iter().map(|m| Path::new("/Applications").join(m)));
        if let Some(home) = dirs::home_dir() {
            candidates.extend(mac.iter().map(|m| home.join("Applications").join(m)));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // PATH, then where AppImages are usually kept.
        let mut dirs_to_try: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).filter(|d| d.is_absolute()).collect())
            .unwrap_or_default();
        if let Some(home) = dirs::home_dir() {
            dirs_to_try.push(home.join("Applications"));
            dirs_to_try.push(home.join(".local/bin"));
        }
        dirs_to_try.push(PathBuf::from("/opt"));
        for dir in dirs_to_try {
            candidates.extend(linux.iter().map(|l| dir.join(l)));
        }
    }
    candidates.into_iter().find(|p| if cfg!(target_os = "macos") { p.exists() } else { p.is_file() })
}

/// Cura installs into a folder named for its version ("UltiMaker Cura 5.8.1"); take the newest.
#[cfg(target_os = "windows")]
fn find_cura() -> Option<PathBuf> {
    let mut best: Option<(String, PathBuf)> = None;
    for var in ["ProgramFiles", "ProgramW6432"] {
        let Ok(pf) = std::env::var(var) else { continue };
        let Ok(rd) = std::fs::read_dir(&pf) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            // "UltiMaker Cura 5.x" since 5.3; "Ultimaker Cura 4.x/5.x" before, with Cura.exe.
            if !name.to_ascii_lowercase().starts_with("ultimaker cura") {
                continue;
            }
            let Some(exe) = ["UltiMaker-Cura.exe", "Cura.exe"].map(|x| e.path().join(x)).into_iter().find(|p| p.is_file())
            else {
                continue;
            };
            if best.as_ref().is_none_or(|(n, _)| version_key(&name) > version_key(n)) {
                best = Some((name, exe));
            }
        }
    }
    best.map(|(_, p)| p)
}

#[cfg(not(target_os = "windows"))]
fn find_cura() -> Option<PathBuf> {
    find(&[], &["UltiMaker Cura.app"], &["cura", "UltiMaker-Cura"])
}

/// "UltiMaker Cura 5.10.0" sorts after "UltiMaker Cura 5.9.2".
#[cfg_attr(not(windows), allow(dead_code))]
fn version_key(name: &str) -> Vec<u32> {
    name.rsplit(' ').next().unwrap_or("").split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

/// Start the program on `model`. `Ok(None)` means the caller should hand the file to the OS.
pub fn open(choice: &Slicer, model: &Path) -> Result<Option<String>, String> {
    let Opener::Program(exe) = resolve(choice) else {
        return Ok(None);
    };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_names_are_the_products() {
        assert_eq!(program_name(Path::new("C:/x/prusa-slicer.exe")), "PrusaSlicer");
        assert_eq!(program_name(Path::new("C:/x/bambu-studio.exe")), "Bambu Studio");
        assert_eq!(program_name(Path::new("/Applications/OrcaSlicer.app")), "OrcaSlicer");
        assert_eq!(program_name(Path::new("C:/x/UltiMaker-Cura.exe")), "UltiMaker Cura");
        assert_eq!(program_name(Path::new("D:/tools/myslicer.exe")), "myslicer");
    }

    #[test]
    fn newer_cura_folder_wins() {
        assert!(version_key("UltiMaker Cura 5.10.0") > version_key("UltiMaker Cura 5.9.2"));
    }
}
