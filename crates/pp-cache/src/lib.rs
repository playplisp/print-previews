//! Preview and mesh cache for P'lisp Model Previews.
//!
//! The work is done once per file **content**: a file's bytes are hashed (BLAKE3) and the
//! rendered preview, its info line and the loaded mesh are stored under that hash. A copy
//! of a file, or a file that is touched without changing, hits the same entry.
//!
//! So that a warm folder does not have to read every file to hash it, a small index maps
//! (path, size, modified time) to the content hash. A file whose size or time changes is
//! hashed again. A file modified in the last few seconds (or in the future) is always
//! hashed and never indexed, because an edit within one tick of a coarse file-system clock
//! (2 s on FAT) can keep both its size and its time.
//!
//! Layout under the cache folder (`<OS cache dir>/print-previews/v1`):
//!
//! - `idx/<hash of path, size, time>`: the content hash, as hex text.
//! - `prev/<content hash>-v<version>`: preview (LZ4-compressed RGBA) and info line, or
//!   the error text for a file that could not be read. The caller's version covers both
//!   the loader and the renderer, so a fix to either invalidates old entries.
//! - `mesh/<content hash>-v<version>`: the mesh (LZ4-compressed triangle soup), for the
//!   spin preview.
//!
//! Every write goes to a temp file and is renamed into place, so a crash or a second
//! process never leaves a half-written entry. A read refreshes the file's modified time,
//! and [`Cache::trim`] deletes the oldest files once the cache is over its size cap.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pp_mesh::Mesh;

/// Bump when the entry layout changes; old entries are then simply never read.
pub const FORMAT: u32 = 1;
/// Meshes larger than this are not stored (the GPU renderer's cap too).
pub const MAX_MESH_TRIANGLES: usize = 4_000_000;
/// Default size cap.
pub const DEFAULT_CAP: u64 = 1 << 30;
/// Trim after this many bytes are written, so one session cannot overshoot the cap by much.
const TRIM_EVERY_BYTES: u64 = 64 << 20;
/// Files modified more recently than this are not indexed (see the module docs).
const FRESH: Duration = Duration::from_secs(3);
const TMP_PREFIX: &str = ".tmp-";

/// Largest preview edge accepted when reading an entry.
const MAX_PREVIEW_SIZE: u32 = 4096;
const MAGIC_PREVIEW: &[u8; 4] = b"PPCp";
const MAGIC_MESH: &[u8; 4] = b"PPCm";
const UNITS: &[&str] = &["mm", "µm", "cm", "in", "ft", "m"];

/// A content hash: the cache key for one version of a file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ContentKey(String);

impl ContentKey {
    pub fn of(bytes: &[u8]) -> Self {
        ContentKey(blake3::hash(bytes).to_hex().to_string())
    }

    pub fn hex(&self) -> &str {
        &self.0
    }
}

/// What the cache remembers about one file content.
#[derive(Clone, Debug, PartialEq)]
pub enum Preview {
    /// `size × size` RGBA8, straight alpha, and the info line.
    Image { size: u32, rgba: Vec<u8>, info: String },
    /// The file could not be read or has no mesh; the text says why.
    Failed(String),
}

pub struct Cache {
    root: PathBuf,
    cap: u64,
    written: AtomicU64,
}

/// The cache folder: `PP_CACHE` when set (tests and screenshots), else the OS cache dir.
pub fn default_dir() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PP_CACHE") {
        return Some(PathBuf::from(p));
    }
    dirs::cache_dir().map(|d| d.join("print-previews"))
}

impl Cache {
    pub fn new(dir: impl Into<PathBuf>, cap: u64) -> Self {
        Cache { root: dir.into().join(format!("v{FORMAT}")), cap, written: AtomicU64::new(0) }
    }

    pub fn dir(&self) -> &Path {
        &self.root
    }

    /// The content key for `path`: from the index when its size and time are unchanged,
    /// else by hashing the bytes. Returns the bytes too when it had to read them, so the
    /// caller can load the mesh without reading the file a second time.
    pub fn key_for(&self, path: &Path) -> io::Result<(ContentKey, Option<Vec<u8>>)> {
        let meta = fs::metadata(path)?;
        if indexable(&meta) {
            let idx = self.root.join("idx").join(index_name(path, &meta));
            if let Ok(hex) = fs::read_to_string(&idx) {
                let hex = hex.trim();
                if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    touch(&idx);
                    return Ok((ContentKey(hex.to_string()), None));
                }
            }
        }
        let (key, bytes) = self.rehash(path)?;
        Ok((key, Some(bytes)))
    }

    /// Read and hash `path` now, ignoring the index, and index the result when the file
    /// did not change while it was read. For a forced re-render, and for an index hit
    /// whose entry is gone (so the stored entry gets the true key).
    pub fn rehash(&self, path: &Path) -> io::Result<(ContentKey, Vec<u8>)> {
        let before = fs::metadata(path)?;
        let bytes = fs::read(path)?;
        let key = ContentKey::of(&bytes);
        if let Ok(after) = fs::metadata(path) {
            let same = after.len() == before.len() && after.modified().ok() == before.modified().ok();
            if same && after.len() == bytes.len() as u64 && indexable(&after) {
                let idx = self.root.join("idx").join(index_name(path, &after));
                self.write_atomic(&idx, key.hex().as_bytes()).ok();
            }
        }
        Ok((key, bytes))
    }

    pub fn preview(&self, key: &ContentKey, version: u32) -> Option<Preview> {
        let p = self.preview_path(key, version);
        let data = fs::read(&p).ok()?;
        let preview = decode_preview(&data)?;
        touch(&p);
        Some(preview)
    }

    pub fn store_preview(&self, key: &ContentKey, version: u32, preview: &Preview) -> io::Result<()> {
        self.write_atomic(&self.preview_path(key, version), &encode_preview(preview))
    }

    pub fn mesh(&self, key: &ContentKey, version: u32) -> Option<Mesh> {
        let p = self.mesh_path(key, version);
        let data = fs::read(&p).ok()?;
        let mesh = decode_mesh(&data)?;
        touch(&p);
        Some(mesh)
    }

    /// Store `mesh` unless it is too big to be worth it. Returns whether it was stored.
    pub fn store_mesh(&self, key: &ContentKey, version: u32, mesh: &Mesh) -> io::Result<bool> {
        if mesh.triangles() > MAX_MESH_TRIANGLES {
            return Ok(false);
        }
        self.write_atomic(&self.mesh_path(key, version), &encode_mesh(mesh))?;
        Ok(true)
    }

    /// Total bytes on disk.
    pub fn size(&self) -> u64 {
        files(&self.root).iter().map(|(_, len, _)| len).sum()
    }

    /// Delete everything. When a worker is writing at the same moment the folder may not
    /// go at once, so whatever is left is deleted file by file; an error means files
    /// remain (for example ones another program holds open).
    pub fn clear(&self) -> io::Result<()> {
        match fs::remove_dir_all(&self.root) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) => {}
        }
        for (p, _, _) in files(&self.root) {
            let _ = fs::remove_file(p);
        }
        let _ = fs::remove_dir_all(&self.root);
        match self.size() {
            0 => Ok(()),
            n => Err(io::Error::other(format!("{n} bytes could not be deleted"))),
        }
    }

    /// When over the cap, delete the least recently used files until the cache is at
    /// 80 % of it. Returns the bytes freed.
    pub fn trim(&self) -> u64 {
        let mut all = files(&self.root);
        let total: u64 = all.iter().map(|(_, len, _)| len).sum();
        if total <= self.cap {
            return 0;
        }
        all.sort_by_key(|(_, _, t)| *t);
        let target = self.cap / 10 * 8;
        let mut now = total;
        for (p, len, _) in all {
            if now <= target {
                break;
            }
            // A temp file is a write in progress; deleting it would lose that entry.
            if p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(TMP_PREFIX)) {
                continue;
            }
            if fs::remove_file(&p).is_ok() {
                now -= len;
            }
        }
        total - now
    }

    /// Trim after every [`TRIM_EVERY_BYTES`] written, so a long session stays near the
    /// cap without walking the folder after every file. Callers also trim once at start,
    /// so short sessions cannot grow the cache past the cap over days.
    fn note_written(&self, n: u64) {
        let before = self.written.fetch_add(n, Ordering::Relaxed);
        if (before + n) / TRIM_EVERY_BYTES != before / TRIM_EVERY_BYTES {
            self.trim();
        }
    }

    fn preview_path(&self, key: &ContentKey, version: u32) -> PathBuf {
        self.root.join("prev").join(format!("{}-v{version}", key.hex()))
    }

    fn mesh_path(&self, key: &ContentKey, version: u32) -> PathBuf {
        self.root.join("mesh").join(format!("{}-v{version}", key.hex()))
    }

    fn write_atomic(&self, dest: &Path, data: &[u8]) -> io::Result<()> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = dest.parent().ok_or_else(|| io::Error::other("no parent"))?;
        fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{TMP_PREFIX}{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(data)?;
        }
        fs::rename(&tmp, dest).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })?;
        self.note_written(data.len() as u64);
        Ok(())
    }
}

/// An index entry is safe only for a file whose time is settled: not in the last few
/// seconds and not in the future.
fn indexable(meta: &fs::Metadata) -> bool {
    meta.modified()
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age >= FRESH)
}

fn index_name(path: &Path, meta: &fs::Metadata) -> String {
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut h = blake3::Hasher::new();
    h.update(path.as_os_str().as_encoded_bytes());
    h.update(&meta.len().to_le_bytes());
    h.update(&mtime.to_le_bytes());
    h.finalize().to_hex()[..32].to_string()
}

/// Refresh the modified time so LRU trimming keeps entries that are in use.
fn touch(p: &Path) {
    if let Ok(f) = fs::File::options().append(true).open(p) {
        let _ = f.set_modified(SystemTime::now());
    }
}

/// (path, length, modified) of every file under `root`.
fn files(root: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                stack.push(e.path());
            } else {
                out.push((e.path(), m.len(), m.modified().unwrap_or(UNIX_EPOCH)));
            }
        }
    }
    out
}

// ---- encoding

fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(&(b.len() as u64).to_le_bytes());
    out.extend_from_slice(b);
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = u64::from_le_bytes(self.take(8)?.try_into().ok()?);
        self.take(usize::try_from(n).ok()?)
    }
}

fn encode_preview(p: &Preview) -> Vec<u8> {
    let mut out = MAGIC_PREVIEW.to_vec();
    match p {
        Preview::Image { size, rgba, info } => {
            out.push(0);
            out.extend_from_slice(&size.to_le_bytes());
            put_bytes(&mut out, info.as_bytes());
            put_bytes(&mut out, &lz4_flex::compress_prepend_size(rgba));
        }
        Preview::Failed(msg) => {
            out.push(1);
            put_bytes(&mut out, msg.as_bytes());
        }
    }
    out
}

fn decode_preview(data: &[u8]) -> Option<Preview> {
    let mut r = Reader(data);
    if r.take(4)? != MAGIC_PREVIEW {
        return None;
    }
    match r.take(1)?[0] {
        0 => {
            let size = r.u32()?;
            let info = String::from_utf8(r.bytes()?.to_vec()).ok()?;
            if size == 0 || size > MAX_PREVIEW_SIZE {
                return None;
            }
            let rgba = decompress_exact(r.bytes()?, size as usize * size as usize * 4)?;
            Some(Preview::Image { size, rgba, info })
        }
        1 => Some(Preview::Failed(String::from_utf8(r.bytes()?.to_vec()).ok()?)),
        _ => None,
    }
}

fn encode_mesh(m: &Mesh) -> Vec<u8> {
    let mut raw = Vec::with_capacity(m.v.len() * 4 + m.part.len());
    for f in &m.v {
        raw.extend_from_slice(&f.to_le_bytes());
    }
    raw.extend_from_slice(&m.part);
    let mut out = MAGIC_MESH.to_vec();
    put_bytes(&mut out, m.unit.as_bytes());
    out.extend_from_slice(&(m.part.len() as u64).to_le_bytes());
    put_bytes(&mut out, &lz4_flex::compress_prepend_size(&raw));
    out
}

fn decode_mesh(data: &[u8]) -> Option<Mesh> {
    let mut r = Reader(data);
    if r.take(4)? != MAGIC_MESH {
        return None;
    }
    let unit = std::str::from_utf8(r.bytes()?).ok()?;
    let unit = UNITS.iter().find(|u| **u == unit).copied().unwrap_or("mm");
    let tris = usize::try_from(u64::from_le_bytes(r.take(8)?.try_into().ok()?)).ok()?;
    if tris > MAX_MESH_TRIANGLES {
        return None;
    }
    let raw = decompress_exact(r.bytes()?, tris * 37)?;
    let (vb, part) = raw.split_at(tris * 36);
    let v = vb.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
    Some(Mesh { v, part: part.to_vec(), unit })
}

/// Decompress a blob only when its stated size is the one expected, so a corrupt entry
/// cannot ask for a huge allocation.
fn decompress_exact(blob: &[u8], expected: usize) -> Option<Vec<u8>> {
    let stated = u32::from_le_bytes(blob.get(..4)?.try_into().ok()?) as usize;
    if stated != expected {
        return None;
    }
    let out = lz4_flex::decompress_size_prepended(blob).ok()?;
    (out.len() == expected).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pp-cache-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn mesh() -> Mesh {
        Mesh { v: (0..18).map(|i| i as f32 * 0.5).collect(), part: vec![0, 3], unit: "in" }
    }

    #[test]
    fn preview_and_mesh_round_trip() {
        let d = temp("rt");
        let c = Cache::new(&d, DEFAULT_CAP);
        let k = ContentKey::of(b"hello");
        let img = Preview::Image { size: 2, rgba: (0..16).collect(), info: "1 × 2 × 3 mm".into() };
        c.store_preview(&k, 1, &img).unwrap();
        assert_eq!(c.preview(&k, 1), Some(img));
        assert_eq!(c.preview(&k, 2), None, "another version is a miss");
        c.store_preview(&k, 3, &Preview::Failed("no mesh".into())).unwrap();
        assert_eq!(c.preview(&k, 3), Some(Preview::Failed("no mesh".into())));
        assert!(c.store_mesh(&k, 1, &mesh()).unwrap());
        assert!(c.mesh(&k, 2).is_none(), "another loader version is a miss");
        let back = c.mesh(&k, 1).unwrap();
        assert_eq!(back.v, mesh().v);
        assert_eq!(back.part, mesh().part);
        assert_eq!(back.unit, "in");
        let _ = fs::remove_dir_all(&d);
    }

    /// Back-date a file so the index trusts it.
    fn settle(p: &Path) {
        let f = fs::File::options().append(true).open(p).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(60)).unwrap();
    }

    #[test]
    fn index_skips_rehash_and_tracks_changes() {
        let d = temp("idx");
        let c = Cache::new(d.join("cache"), DEFAULT_CAP);
        let f = d.join("part.stl");
        fs::write(&f, b"first").unwrap();
        settle(&f);
        let (k1, bytes) = c.key_for(&f).unwrap();
        assert_eq!(bytes.as_deref(), Some(&b"first"[..]), "first look reads the file");
        let (k2, bytes) = c.key_for(&f).unwrap();
        assert_eq!(k1, k2);
        assert!(bytes.is_none(), "second look uses the index");
        fs::write(&f, b"second, longer").unwrap();
        settle(&f);
        let (k3, bytes) = c.key_for(&f).unwrap();
        assert_ne!(k1, k3);
        assert!(bytes.is_some());
        let copy = d.join("copy.stl");
        fs::write(&copy, b"second, longer").unwrap();
        assert_eq!(c.key_for(&copy).unwrap().0, k3, "same content, same key");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn fresh_files_are_never_indexed() {
        let d = temp("fresh");
        let c = Cache::new(d.join("cache"), DEFAULT_CAP);
        let f = d.join("new.stl");
        fs::write(&f, b"aaaa").unwrap();
        let (k1, b1) = c.key_for(&f).unwrap();
        assert!(b1.is_some());
        // Same size, same (fresh) time: an index would have returned the old key.
        fs::write(&f, b"bbbb").unwrap();
        let (k2, b2) = c.key_for(&f).unwrap();
        assert!(b2.is_some(), "a fresh file is always read");
        assert_ne!(k1, k2);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn rehash_replaces_a_stale_index_entry() {
        let d = temp("stale");
        let c = Cache::new(d.join("cache"), DEFAULT_CAP);
        let f = d.join("a.stl");
        fs::write(&f, b"abc").unwrap();
        settle(&f);
        let (k1, _) = c.key_for(&f).unwrap();
        assert_eq!(k1, ContentKey::of(b"abc"));
        // Same size, back-dated to the same time: the index still says "abc".
        let t = fs::metadata(&f).unwrap().modified().unwrap();
        fs::write(&f, b"xyz").unwrap();
        fs::File::options().append(true).open(&f).unwrap().set_modified(t).unwrap();
        assert_eq!(c.key_for(&f).unwrap().0, k1, "the coarse-clock case this guards");
        let (k2, bytes) = c.rehash(&f).unwrap();
        assert_eq!(k2, ContentKey::of(b"xyz"));
        assert_eq!(bytes, b"xyz");
        assert_eq!(c.key_for(&f).unwrap().0, k2, "rehash fixed the index");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn clear_and_size() {
        let d = temp("clear");
        let c = Cache::new(d.join("cache"), DEFAULT_CAP);
        let k = ContentKey::of(b"abc");
        c.store_preview(&k, 1, &Preview::Failed("x".into())).unwrap();
        c.store_mesh(&k, 1, &mesh()).unwrap();
        assert!(c.size() > 0);
        c.clear().unwrap();
        assert_eq!(c.size(), 0);
        c.clear().unwrap();
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn trim_drops_least_recently_used_first() {
        let d = temp("trim");
        let c = Cache::new(&d, 3000);
        for i in 0..4u8 {
            let k = ContentKey::of(&[i]);
            c.store_preview(&k, 1, &Preview::Failed("x".repeat(1000))).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // Use the oldest one, so it becomes the newest.
        assert!(c.preview(&ContentKey::of(&[0]), 1).is_some());
        let freed = c.trim();
        assert!(freed > 0);
        assert!(c.size() <= 2400);
        assert!(c.preview(&ContentKey::of(&[0]), 1).is_some(), "recently used entry kept");
        assert!(c.preview(&ContentKey::of(&[1]), 1).is_none(), "oldest unused entry dropped");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn corrupt_entries_are_misses() {
        let d = temp("bad");
        let c = Cache::new(&d, DEFAULT_CAP);
        let k = ContentKey::of(b"z");
        let p = c.preview_path(&k, 1);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, b"PPCp\0garbage").unwrap();
        assert!(c.preview(&k, 1).is_none());
        fs::create_dir_all(c.mesh_path(&k, 1).parent().unwrap()).unwrap();
        fs::write(c.mesh_path(&k, 1), b"nope").unwrap();
        assert!(c.mesh(&k, 1).is_none());
        let _ = fs::remove_dir_all(&d);
    }
}
