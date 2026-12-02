//! Settings, in the same `key=value` file v0.1 uses (`<local data>/print-previews/settings.txt`),
//! so both versions remember the same folder, sort, recent places and slicer. Keys this
//! version does not use (v0.1's `size`) are kept as they are.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const MAX_RECENT: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Name,
    Newest,
}

/// The option set picked in the setup wizard (docs/DESIGN.md §7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Beginner,
    Intermediate,
    Advanced,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Beginner, Level::Intermediate, Level::Advanced];

    pub fn name(self) -> &'static str {
        match self {
            Level::Beginner => "Beginner",
            Level::Intermediate => "Intermediate",
            Level::Advanced => "Advanced",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Level::Beginner => "beginner",
            Level::Intermediate => "intermediate",
            Level::Advanced => "advanced",
        }
    }
}

/// Light or dark: follow the OS, or pin one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    System,
    Light,
    Dark,
}

/// Which program opens a model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slicer {
    /// Look for PrusaSlicer, else the OS default app.
    Auto,
    /// The app the OS opens each file type with (v0.1 writes `shell`).
    System,
    /// A program the user chose.
    Program(PathBuf),
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub folder: Option<PathBuf>,
    pub sort: Sort,
    pub subfolders: bool,
    pub slicer: Slicer,
    pub recent: Vec<PathBuf>,
    pub easy_read: bool,
    pub level: Level,
    /// The file names a set (or one was picked). A v0.1 file has none.
    pub level_chosen: bool,
    pub appearance: Appearance,
    /// The setup wizard was finished or skipped.
    pub setup_done: bool,
    /// There was no settings file: a first launch on this machine.
    pub fresh: bool,
    /// Every key read from the file, so unknown ones survive a save.
    other: BTreeMap<String, String>,
    /// The file exists but could not be read: never overwrite it.
    read_only: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            folder: None,
            sort: Sort::Name,
            subfolders: false,
            slicer: Slicer::Auto,
            recent: Vec::new(),
            easy_read: false,
            level: Level::Intermediate,
            level_chosen: false,
            appearance: Appearance::System,
            setup_done: false,
            fresh: false,
            other: BTreeMap::new(),
            read_only: false,
        }
    }
}

/// `PP_SETTINGS` points test runs and screenshots at another file, so they leave the
/// user's settings alone.
pub fn path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PP_SETTINGS") {
        return Some(PathBuf::from(p));
    }
    dirs::data_local_dir().map(|d| d.join("print-previews").join("settings.txt"))
}

impl Settings {
    pub fn load() -> Self {
        let Some(p) = path() else {
            return Settings::default();
        };
        match std::fs::read(&p) {
            // Lossy: a file another tool saved in a legacy code page still loads, and its
            // other keys still survive.
            Ok(bytes) => Self::parse(&String::from_utf8_lossy(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // A first launch starts in the default set, so skipping the wizard changes nothing.
                let mut s = Settings { fresh: true, ..Settings::default() };
                s.apply_level(Level::Intermediate);
                s
            }
            Err(_) => Settings { read_only: true, ..Settings::default() },
        }
    }

    pub fn parse(text: &str) -> Self {
        let mut s = Settings::default();
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            if k.is_empty() {
                continue;
            }
            match k {
                "folder" => s.folder = (!v.is_empty()).then(|| PathBuf::from(v)),
                "sort" => s.sort = if v == "1" { Sort::Newest } else { Sort::Name },
                "sub" => s.subfolders = v == "1",
                "slicer" => {
                    s.slicer = match v {
                        "" => Slicer::Auto,
                        "shell" => Slicer::System,
                        p => Slicer::Program(PathBuf::from(p)),
                    }
                }
                "recent" => s.recent = v.split('|').filter(|x| !x.is_empty()).map(PathBuf::from).collect(),
                "easy_read" => s.easy_read = v == "1",
                "level" => {
                    s.level_chosen = true;
                    s.level = match v {
                        "beginner" => Level::Beginner,
                        "advanced" => Level::Advanced,
                        _ => Level::Intermediate,
                    }
                }
                "appearance" => {
                    s.appearance = match v {
                        "light" => Appearance::Light,
                        "dark" => Appearance::Dark,
                        _ => Appearance::System,
                    }
                }
                "setup" => s.setup_done = v == "1",
                _ => {
                    s.other.insert(k.to_string(), v.to_string());
                }
            }
        }
        s.recent.truncate(MAX_RECENT);
        s
    }

    pub fn to_text(&self) -> String {
        let flag = |b: bool| if b { "1" } else { "0" };
        let slicer = match &self.slicer {
            Slicer::Auto => String::new(),
            Slicer::System => "shell".into(),
            Slicer::Program(p) => p.display().to_string(),
        };
        let recent: Vec<String> = self.recent.iter().map(|p| p.display().to_string()).collect();
        let mut out = vec![
            format!("folder={}", self.folder.as_ref().map(|p| p.display().to_string()).unwrap_or_default()),
            format!("sort={}", if self.sort == Sort::Newest { 1 } else { 0 }),
            format!("sub={}", flag(self.subfolders)),
            format!("slicer={slicer}"),
            format!("recent={}", recent.join("|")),
            format!("easy_read={}", flag(self.easy_read)),
            format!(
                "appearance={}",
                match self.appearance {
                    Appearance::System => "system",
                    Appearance::Light => "light",
                    Appearance::Dark => "dark",
                }
            ),
            format!("setup={}", flag(self.setup_done)),
        ];
        if self.level_chosen {
            out.push(format!("level={}", self.level.key()));
        }
        out.extend(self.other.iter().map(|(k, v)| format!("{k}={v}")));
        out.join("\n") + "\n"
    }

    /// Best effort: a settings file that cannot be written is not worth an error box.
    pub fn save(&self) {
        if self.read_only {
            return;
        }
        let Some(p) = path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, self.to_text());
    }

    /// Pick an option set: its level, and the folder defaults it comes with. They can
    /// still be changed one by one afterwards.
    pub fn apply_level(&mut self, level: Level) {
        self.level = level;
        self.level_chosen = true;
        (self.subfolders, self.sort) = match level {
            Level::Beginner => (false, Sort::Name),
            Level::Intermediate | Level::Advanced => (true, Sort::Newest),
        };
    }

    /// Put `folder` first in the recent list, without duplicates (case-insensitive on
    /// Windows and macOS, as their file systems are), and keep at most eight.
    pub fn remember(&mut self, folder: &Path) {
        self.recent.retain(|r| !same_path(r, folder));
        self.recent.insert(0, folder.to_path_buf());
        self.recent.truncate(MAX_RECENT);
    }
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(any(windows, target_os = "macos")) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_v01_file_and_keeps_unknown_keys() {
        let s = Settings::parse(
            "folder=C:\\prints\r\nsize=320\r\nsort=1\r\nsub=1\r\nslicer=shell\r\nrecent=C:\\a|C:\\b|\r\n",
        );
        assert_eq!(s.folder, Some(PathBuf::from("C:\\prints")));
        assert_eq!(s.sort, Sort::Newest);
        assert!(s.subfolders);
        assert_eq!(s.slicer, Slicer::System);
        assert_eq!(s.recent, vec![PathBuf::from("C:\\a"), PathBuf::from("C:\\b")]);
        let text = s.to_text();
        assert!(text.contains("size=320\n"), "{text}");
        assert!(text.contains("slicer=shell\n"));
        assert!(text.contains("recent=C:\\a|C:\\b\n"));
        let again = Settings::parse(&text);
        assert_eq!(again.recent, s.recent);
        assert_eq!(again.slicer, s.slicer);
    }

    #[test]
    fn byte_order_mark_is_ignored() {
        let s = Settings::parse("\u{feff}folder=C:\\prints\r\nsub=1\r\n");
        assert_eq!(s.folder, Some(PathBuf::from("C:\\prints")));
        assert!(s.subfolders);
        assert!(!s.to_text().contains('\u{feff}'));
    }

    #[test]
    fn program_and_auto_slicer_round_trip() {
        let s = Settings::parse("slicer=D:\\Tools\\orca.exe\n");
        assert_eq!(s.slicer, Slicer::Program(PathBuf::from("D:\\Tools\\orca.exe")));
        assert_eq!(Settings::parse("slicer=\n").slicer, Slicer::Auto);
        assert_eq!(Settings::parse(&Settings::default().to_text()).slicer, Slicer::Auto);
    }

    #[test]
    fn wizard_keys_round_trip_and_default_to_intermediate() {
        let s = Settings::parse("folder=C:\\x\n");
        assert_eq!(s.level, Level::Intermediate);
        assert!(!s.level_chosen, "a v0.1 file has no set");
        assert!(!s.to_text().contains("level="));
        assert_eq!(s.appearance, Appearance::System);
        assert!(!s.setup_done, "a v0.1 file has not seen the wizard");
        let mut s = s;
        s.apply_level(Level::Beginner);
        s.appearance = Appearance::Dark;
        s.setup_done = true;
        let again = Settings::parse(&s.to_text());
        assert_eq!(again.level, Level::Beginner);
        assert_eq!(again.appearance, Appearance::Dark);
        assert!(again.setup_done);
        assert!(!again.subfolders);
        assert_eq!(again.sort, Sort::Name);
        let mut a = Settings::default();
        a.apply_level(Level::Advanced);
        assert!(a.subfolders);
        assert_eq!(a.sort, Sort::Newest);
    }

    #[test]
    fn recent_is_most_recent_first_deduplicated_and_capped() {
        let mut s = Settings::default();
        for i in 0..10 {
            s.remember(Path::new(&format!("/f{i}")));
        }
        s.remember(Path::new("/f5"));
        assert_eq!(s.recent.len(), MAX_RECENT);
        assert_eq!(s.recent[0], PathBuf::from("/f5"));
        assert_eq!(s.recent.iter().filter(|p| p.as_path() == Path::new("/f5")).count(), 1);
    }
}
