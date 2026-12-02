//! List a folder: its visible subfolders and its model files (optionally from every
//! subfolder too), sorted the way v0.1 sorts them. Runs on a background thread.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::settings::Sort;

/// What identifies one version of a file: a tile whose key is unchanged keeps its preview.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
    pub len: u64,
}

#[derive(Clone, Debug)]
pub struct Model {
    pub key: Key,
    /// Shown under the preview: the file stem, the relative folder when listing
    /// subfolders, and the extension when it is not 3MF.
    pub title: String,
}

#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub folders: Vec<PathBuf>,
    pub models: Vec<Model>,
    pub error: Option<String>,
}

pub fn scan(root: &Path, subfolders: bool, sort: Sort) -> Listing {
    let mut out = Listing::default();
    match std::fs::read_dir(root) {
        Ok(rd) => {
            for e in rd.flatten() {
                let Some(k) = kind(&e) else { continue };
                let p = e.path();
                if k.dir && !is_hidden(&e) {
                    out.folders.push(p);
                } else if k.file && pp_mesh::is_model(&p) {
                    out.models.push(model(root, &p, std::fs::metadata(&p).ok()));
                }
            }
        }
        Err(e) => out.error = Some(e.to_string()),
    }
    if subfolders {
        // Walk the tree. Hidden folders are skipped, as in the flat listing. Linked folders
        // below the top level are not followed (a link can make a loop); linked files are
        // listed. Unreadable folders are skipped.
        let mut stack = std::mem::take(&mut out.folders);
        while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let Some(k) = kind(&e) else { continue };
                let p = e.path();
                if k.dir && !k.link && !is_hidden(&e) {
                    stack.push(p);
                } else if k.file && pp_mesh::is_model(&p) {
                    out.models.push(model(root, &p, std::fs::metadata(&p).ok()));
                }
            }
        }
    }
    out.folders.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    match sort {
        Sort::Name => out.models.sort_by_key(|m| m.title.to_lowercase()),
        Sort::Newest => out.models.sort_by_key(|m| std::cmp::Reverse(m.key.modified)),
    }
    out
}

struct Kind {
    dir: bool,
    file: bool,
    link: bool,
}

/// What an entry is, looking through symbolic links (and junctions) so linked folders and
/// files are shown. None for a broken link or an unreadable entry.
fn kind(e: &std::fs::DirEntry) -> Option<Kind> {
    let ft = e.file_type().ok()?;
    if ft.is_symlink() {
        let m = std::fs::metadata(e.path()).ok()?;
        Some(Kind { dir: m.is_dir(), file: m.is_file(), link: true })
    } else {
        Some(Kind { dir: ft.is_dir(), file: ft.is_file(), link: false })
    }
}

fn model(root: &Path, p: &Path, meta: Option<std::fs::Metadata>) -> Model {
    let mut title = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if let Some(rel) = p.parent().and_then(|d| d.strip_prefix(root).ok()) {
        if !rel.as_os_str().is_empty() {
            title = format!("{}{}{title}", rel.display(), std::path::MAIN_SEPARATOR);
        }
    }
    if let Some(ext) = p.extension().map(|e| e.to_string_lossy().to_lowercase()) {
        if ext != "3mf" {
            title = format!("{title} ({ext})");
        }
    }
    Model {
        key: Key {
            path: p.to_path_buf(),
            modified: meta.as_ref().and_then(|m| m.modified().ok()),
            len: meta.map(|m| m.len()).unwrap_or(0),
        },
        title,
    }
}

#[cfg(windows)]
fn is_hidden(e: &std::fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    e.metadata().map(|m| m.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0).unwrap_or(false)
}

#[cfg(not(windows))]
fn is_hidden(e: &std::fs::DirEntry) -> bool {
    e.file_name().to_string_lossy().starts_with('.')
}

/// Case-insensitive substring match for the name filter.
pub fn matches(title: &str, query: &str) -> bool {
    let q = query.trim();
    q.is_empty() || title.to_lowercase().contains(&q.to_lowercase())
}

/// Address-bar text to a path: surrounding spaces and quotes go (a path pasted from
/// Explorer's "Copy as path" has quotes).
pub fn parse_address(text: &str) -> PathBuf {
    PathBuf::from(text.trim().trim_matches('"').trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_tree() -> PathBuf {
        let root = std::env::temp_dir().join(format!("pp-scan-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Sub").join("Deep")).unwrap();
        std::fs::create_dir_all(root.join("alpha")).unwrap();
        std::fs::write(root.join("b.3mf"), b"x").unwrap();
        std::fs::write(root.join("A.stl"), b"x").unwrap();
        std::fs::write(root.join("notes.txt"), b"x").unwrap();
        std::fs::write(root.join("Sub").join("c.obj"), b"x").unwrap();
        std::fs::write(root.join("Sub").join("Deep").join("d.3mf"), b"x").unwrap();
        #[cfg(not(windows))]
        {
            std::fs::create_dir_all(root.join(".hidden")).unwrap();
            std::fs::create_dir_all(root.join("Sub").join(".git")).unwrap();
            std::fs::write(root.join("Sub").join(".git").join("x.stl"), b"x").unwrap();
        }
        root
    }

    #[test]
    fn flat_listing_has_folders_and_models_sorted_by_name() {
        let root = temp_tree();
        let l = scan(&root, false, Sort::Name);
        let folders: Vec<_> = l.folders.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(folders, ["alpha", "Sub"]);
        let titles: Vec<_> = l.models.iter().map(|m| m.title.as_str()).collect();
        assert_eq!(titles, ["A (stl)", "b"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn subfolders_lists_every_model_with_relative_titles() {
        let root = temp_tree();
        let l = scan(&root, true, Sort::Name);
        let sep = std::path::MAIN_SEPARATOR;
        let titles: Vec<_> = l.models.iter().map(|m| m.title.clone()).collect();
        assert_eq!(titles, ["A (stl)".to_string(), "b".to_string(), format!("Sub{sep}c (obj)"), format!("Sub{sep}Deep{sep}d")]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn filter_and_address() {
        assert!(matches("Calculator Case", "case"));
        assert!(matches("x", "  "));
        assert!(!matches("lid", "case"));
        assert_eq!(parse_address("  \"C:\\prints\"  "), PathBuf::from("C:\\prints"));
    }

    #[test]
    fn missing_folder_reports_an_error() {
        let l = scan(Path::new("/definitely/not/here/pp"), false, Sort::Name);
        assert!(l.error.is_some());
        assert!(l.models.is_empty());
    }
}
