//! Mesh loading for P'lisp Model Previews: 3MF (with components, build items and
//! production-extension paths), STL (binary and ASCII) and OBJ.
//!
//! A [`Mesh`] is a flat triangle soup: 9 floats per triangle plus a part index per
//! triangle, which the renderer uses for colour.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use quick_xml::events::{BytesStart, Event};

/// Bump when a loader fix changes the mesh a file gives, so cached meshes and previews
/// made by the old loader are not reused.
pub const VERSION: u32 = 1;
/// Stop adding triangles past this count (about 720 MB of vertices).
pub const MAX_TRIANGLES: usize = 20_000_000;
/// Largest uncompressed .model part read from a 3MF (guards against zip bombs).
const MAX_PART_BYTES: u64 = 1 << 30;
/// Largest embedded thumbnail read from a 3MF.
const MAX_THUMB_BYTES: u64 = 32 << 20;

#[derive(Debug, Default, Clone)]
pub struct Mesh {
    /// x, y, z for each corner: 9 floats per triangle.
    pub v: Vec<f32>,
    /// Part index per triangle.
    pub part: Vec<u8>,
    /// Unit label, for example "mm".
    pub unit: &'static str,
}

impl Mesh {
    pub fn triangles(&self) -> usize {
        self.part.len()
    }

    /// (min, max) corners of the bounding box, or None for an empty mesh.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        if self.v.is_empty() {
            return None;
        }
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for p in self.v.as_chunks::<3>().0 {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        Some((lo, hi))
    }
}

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Zip(zip::result::ZipError),
    Xml(String),
    Format(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Zip(e) => write!(f, "{e}"),
            Error::Xml(e) => write!(f, "bad XML: {e}"),
            Error::Format(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<zip::result::ZipError> for Error {
    fn from(e: zip::result::ZipError) -> Self {
        Error::Zip(e)
    }
}

/// File extensions this crate can load, lower case, without the dot.
pub const EXTENSIONS: &[&str] = &["3mf", "stl", "obj"];

pub fn is_model(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

fn extension(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

pub fn load(path: &Path) -> Result<Mesh, Error> {
    match extension(path).as_str() {
        "stl" => load_stl(&std::fs::read(path)?),
        "obj" => load_obj(&std::fs::read_to_string(path)?),
        "3mf" => load_3mf(std::fs::File::open(path)?),
        other => Err(Error::Format(format!("unsupported file type: .{other}"))),
    }
}

/// Load a file already read into memory; `path` only picks the format. The cache uses
/// this so a file is read once for both its hash and its mesh.
pub fn load_bytes(path: &Path, data: &[u8]) -> Result<Mesh, Error> {
    match extension(path).as_str() {
        "stl" => load_stl(data),
        "obj" => load_obj(std::str::from_utf8(data).map_err(|e| Error::Format(format!("OBJ is not UTF-8: {e}")))?),
        "3mf" => load_3mf(std::io::Cursor::new(data)),
        other => Err(Error::Format(format!("unsupported file type: .{other}"))),
    }
}

/// The largest PNG under Metadata/ in a 3MF, as encoded bytes.
pub fn embedded_thumbnail(path: &Path) -> Option<Vec<u8>> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
    let mut best: Option<(String, u64)> = None;
    for i in 0..zip.len() {
        let f = zip.by_index(i).ok()?;
        let name = f.name().to_ascii_lowercase();
        if name.starts_with("metadata/") && name.ends_with(".png") && best.as_ref().is_none_or(|b| f.size() > b.1) {
            best = Some((f.name().to_string(), f.size()));
        }
    }
    let (name, _) = best?;
    let mut out = Vec::new();
    zip.by_name(&name).ok()?.take(MAX_THUMB_BYTES + 1).read_to_end(&mut out).ok()?;
    (out.len() as u64 <= MAX_THUMB_BYTES).then_some(out)
}

// ---------------------------------------------------------------- STL

pub fn load_stl(data: &[u8]) -> Result<Mesh, Error> {
    let mut m = Mesh { unit: "mm", ..Default::default() };
    // Binary when the triangle count matches the length exactly, or when the file is long
    // enough for it and does not look like ASCII (some exporters pad binary files).
    let binary = data.len() >= 84 && {
        let n = u32::from_le_bytes(data[80..84].try_into().unwrap()) as u64;
        let need = 84 + n * 50;
        need == data.len() as u64 || (need <= data.len() as u64 && !data.starts_with(b"solid"))
    };
    if binary {
        let n = u32::from_le_bytes(data[80..84].try_into().unwrap()) as usize;
        m.v.reserve(n * 9);
        for i in 0..n {
            let o = 84 + i * 50 + 12;
            for k in 0..9 {
                let b = &data[o + k * 4..o + k * 4 + 4];
                m.v.push(f32::from_le_bytes(b.try_into().unwrap()));
            }
            m.part.push(0);
        }
    } else {
        let text = String::from_utf8_lossy(data);
        let mut corners = 0usize;
        for line in text.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("vertex") {
                let p: Vec<f32> = rest.split_whitespace().filter_map(|s| s.parse().ok()).collect();
                if p.len() >= 3 {
                    m.v.extend_from_slice(&p[..3]);
                    corners += 1;
                    if corners.is_multiple_of(3) {
                        m.part.push(0);
                    }
                }
            }
        }
        m.v.truncate(m.part.len() * 9);
    }
    Ok(m)
}

// ---------------------------------------------------------------- OBJ

/// `v x y z` and `f a b c ...` (a may be a, a/t, a//n or a/t/n; negative counts from
/// the end). Faces are fan-triangulated. Axes are kept as-is, as slicers do.
pub fn load_obj(text: &str) -> Result<Mesh, Error> {
    let mut m = Mesh { unit: "mm", ..Default::default() };
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut idx: Vec<usize> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("v ") {
            let p: Vec<f32> = rest.split_whitespace().filter_map(|s| s.parse().ok()).collect();
            if p.len() >= 3 {
                verts.push([p[0], p[1], p[2]]);
            }
        } else if let Some(rest) = line.strip_prefix("f ") {
            idx.clear();
            let count = verts.len() as i64;
            for tok in rest.split_whitespace() {
                let first = tok.split('/').next().unwrap_or("");
                if let Ok(k) = first.parse::<i64>() {
                    let k = if k < 0 { count + k } else { k - 1 };
                    if (0..count).contains(&k) {
                        idx.push(k as usize);
                    }
                }
            }
            for i in 1..idx.len().saturating_sub(1) {
                for k in [idx[0], idx[i], idx[i + 1]] {
                    m.v.extend_from_slice(&verts[k]);
                }
                m.part.push(0);
            }
        }
    }
    Ok(m)
}

// ---------------------------------------------------------------- 3MF

type Transform = [f64; 12];
const IDENTITY: Transform = [1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.];

#[derive(Default)]
struct Component {
    file: Option<String>,
    object: String,
    transform: Option<Transform>,
}

#[derive(Default)]
struct Object {
    verts: Vec<f32>,
    tris: Vec<u32>,
    components: Vec<Component>,
}

#[derive(Default)]
struct ModelFile {
    objects: HashMap<String, Object>,
    build: Vec<Component>,
    unit: String,
}

pub fn load_3mf<R: Read + std::io::Seek>(reader: R) -> Result<Mesh, Error> {
    let mut zip = zip::ZipArchive::new(reader)?;
    let mut files: HashMap<String, ModelFile> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i)?;
        if !f.name().to_ascii_lowercase().ends_with(".model") {
            continue;
        }
        let key = format!("/{}", f.name().trim_start_matches('/')).to_ascii_lowercase();
        let mut xml = Vec::new();
        (&mut f).take(MAX_PART_BYTES + 1).read_to_end(&mut xml)?;
        if xml.len() as u64 > MAX_PART_BYTES {
            return Err(Error::Format("a model part is larger than 1 GB".into()));
        }
        files.insert(key.clone(), parse_model(&xml)?);
        order.push(key);
    }
    let root = if files.contains_key("/3d/3dmodel.model") {
        "/3d/3dmodel.model".to_string()
    } else {
        order.first().cloned().ok_or_else(|| Error::Format("no .model part in the 3MF".into()))?
    };
    let mut mesh = Mesh { unit: unit_short(&files[&root].unit), ..Default::default() };
    let build: Vec<(String, String, Transform)> = files[&root]
        .build
        .iter()
        .map(|c| (c.file.clone().unwrap_or_else(|| root.clone()), c.object.clone(), c.transform.unwrap_or(IDENTITY)))
        .collect();
    if build.is_empty() {
        // No build items: show every object that no other object uses as a component,
        // in a stable order.
        let used: std::collections::HashSet<(String, String)> = files
            .iter()
            .flat_map(|(key, mf)| {
                mf.objects.values().flat_map(move |o| {
                    o.components.iter().map(move |c| (c.file.clone().unwrap_or_else(|| key.clone()), c.object.clone()))
                })
            })
            .collect();
        let mut part = 0u8;
        for key in &order {
            let mut ids: Vec<String> =
                files[key].objects.keys().filter(|id| !used.contains(&(key.clone(), (*id).clone()))).cloned().collect();
            ids.sort_by(|a, b| a.parse::<u64>().ok().cmp(&b.parse::<u64>().ok()).then_with(|| a.cmp(b)));
            for id in ids {
                emit(&files, key, &id, &IDENTITY, &mut mesh, part, 0);
                part = part.wrapping_add(1);
            }
        }
    } else {
        for (i, (file, id, t)) in build.iter().enumerate() {
            emit(&files, file, id, t, &mut mesh, (i % 250) as u8, 0);
        }
    }
    Ok(mesh)
}

fn unit_short(u: &str) -> &'static str {
    match u.to_ascii_lowercase().as_str() {
        "micron" => "µm",
        "centimeter" => "cm",
        "inch" => "in",
        "foot" => "ft",
        "meter" => "m",
        _ => "mm",
    }
}

/// Apply `a`, then `b` (row-vector convention, as 3MF uses).
fn mul(a: &Transform, b: &Transform) -> Transform {
    let mut r = [0.0; 12];
    for row in 0..4 {
        let (x, y, z) = (a[row * 3], a[row * 3 + 1], a[row * 3 + 2]);
        for c in 0..3 {
            let mut v = x * b[c] + y * b[3 + c] + z * b[6 + c];
            if row == 3 {
                v += b[9 + c];
            }
            r[row * 3 + c] = v;
        }
    }
    r
}

fn emit(files: &HashMap<String, ModelFile>, file: &str, id: &str, t: &Transform, mesh: &mut Mesh, part: u8, depth: u32) {
    let mut stack = Vec::new();
    emit_inner(files, file, id, t, mesh, part, depth, &mut stack);
}

#[allow(clippy::too_many_arguments)]
fn emit_inner(
    files: &HashMap<String, ModelFile>,
    file: &str,
    id: &str,
    t: &Transform,
    mesh: &mut Mesh,
    part: u8,
    depth: u32,
    stack: &mut Vec<(String, String)>,
) {
    // Depth, cycle and size limits: a hostile file can reference itself or fan out
    // components exponentially.
    if depth > 16 || mesh.part.len() >= MAX_TRIANGLES || stack.iter().any(|(f, i)| f == file && i == id) {
        return;
    }
    let Some(obj) = files.get(file).and_then(|f| f.objects.get(id)) else { return };
    let v = &obj.verts;
    for tri in obj.tris.as_chunks::<3>().0 {
        if mesh.part.len() >= MAX_TRIANGLES {
            return;
        }
        // Drop a triangle with any out-of-range index rather than invent a vertex.
        if tri.iter().any(|&vi| vi as usize * 3 + 2 >= v.len()) {
            continue;
        }
        for &vi in tri {
            let vi = vi as usize * 3;
            let (x, y, z) = (v[vi] as f64, v[vi + 1] as f64, v[vi + 2] as f64);
            mesh.v.push((x * t[0] + y * t[3] + z * t[6] + t[9]) as f32);
            mesh.v.push((x * t[1] + y * t[4] + z * t[7] + t[10]) as f32);
            mesh.v.push((x * t[2] + y * t[5] + z * t[8] + t[11]) as f32);
        }
        mesh.part.push(part);
    }
    stack.push((file.to_string(), id.to_string()));
    for c in &obj.components {
        let f = c.file.clone().unwrap_or_else(|| file.to_string());
        emit_inner(files, &f, &c.object, &mul(&c.transform.unwrap_or(IDENTITY), t), mesh, part, depth + 1, stack);
    }
    stack.pop();
}

fn attr(e: &BytesStart, local: &[u8]) -> Option<String> {
    e.attributes().flatten().find(|a| a.key.local_name().as_ref() == local).map(|a| {
        a.unescape_value().map(|v| v.into_owned()).unwrap_or_else(|_| String::from_utf8_lossy(&a.value).into_owned())
    })
}

fn num<T: std::str::FromStr + Default>(e: &BytesStart, local: &[u8]) -> T {
    attr(e, local).and_then(|s| s.trim().parse().ok()).unwrap_or_default()
}

fn parse_transform(s: Option<String>) -> Option<Transform> {
    let s = s?;
    let p: Vec<f64> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    (p.len() == 12).then(|| p.try_into().unwrap())
}

fn read_component(e: &BytesStart) -> Component {
    Component {
        file: attr(e, b"path").map(|p| format!("/{}", p.trim_start_matches('/')).to_ascii_lowercase()),
        object: attr(e, b"objectid").unwrap_or_default(),
        transform: parse_transform(attr(e, b"transform")),
    }
}

fn parse_model(xml: &[u8]) -> Result<ModelFile, Error> {
    let mut mf = ModelFile { unit: "millimeter".into(), ..Default::default() };
    let mut reader = quick_xml::Reader::from_reader(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut current: Option<String> = None;
    let mut in_build = false;
    loop {
        let ev = reader.read_event_into(&mut buf).map_err(|e| Error::Xml(e.to_string()))?;
        match ev {
            Event::Eof => break,
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(ev, Event::Empty(_));
                match e.local_name().as_ref() {
                    b"model" => {
                        if let Some(u) = attr(e, b"unit") {
                            mf.unit = u;
                        }
                    }
                    b"object" => {
                        let id = attr(e, b"id").unwrap_or_default();
                        mf.objects.insert(id.clone(), Object::default());
                        current = (!empty).then_some(id);
                    }
                    b"vertex" => {
                        if let Some(o) = current.as_ref().and_then(|id| mf.objects.get_mut(id)) {
                            o.verts.push(num(e, b"x"));
                            o.verts.push(num(e, b"y"));
                            o.verts.push(num(e, b"z"));
                        }
                    }
                    b"triangle" => {
                        if let Some(o) = current.as_ref().and_then(|id| mf.objects.get_mut(id)) {
                            o.tris.push(num(e, b"v1"));
                            o.tris.push(num(e, b"v2"));
                            o.tris.push(num(e, b"v3"));
                        }
                    }
                    b"component" => {
                        if let Some(o) = current.as_ref().and_then(|id| mf.objects.get_mut(id)) {
                            o.components.push(read_component(e));
                        }
                    }
                    b"build" => in_build = !empty,
                    b"item" if in_build => mf.build.push(read_component(e)),
                    _ => {}
                }
            }
            Event::End(ref e) => match e.local_name().as_ref() {
                b"object" => current = None,
                b"build" => in_build = false,
                _ => {}
            },
            _ => {}
        }
        buf.clear();
    }
    Ok(mf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obj_quad_is_two_triangles() {
        let m = load_obj("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n").unwrap();
        assert_eq!(m.triangles(), 2);
        assert_eq!(m.bounds().unwrap(), ([0., 0., 0.], [1., 1., 0.]));
    }

    #[test]
    fn obj_negative_indices_and_slashes() {
        let m = load_obj("v 0 0 0\nv 2 0 0\nv 0 3 0\nf -3/1/1 -2//2 -1/3\n").unwrap();
        assert_eq!(m.triangles(), 1);
        assert_eq!(m.bounds().unwrap().1, [2., 3., 0.]);
    }

    #[test]
    fn ascii_stl() {
        let s = "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n";
        let m = load_stl(s.as_bytes()).unwrap();
        assert_eq!(m.triangles(), 1);
    }

    #[test]
    fn binary_stl() {
        let mut d = vec![0u8; 80];
        d.extend_from_slice(&1u32.to_le_bytes());
        d.extend_from_slice(&[0u8; 12]);
        for f in [0f32, 0., 0., 4., 0., 0., 0., 5., 6.] {
            d.extend_from_slice(&f.to_le_bytes());
        }
        d.extend_from_slice(&[0u8; 2]);
        let m = load_stl(&d).unwrap();
        assert_eq!(m.triangles(), 1);
        assert_eq!(m.bounds().unwrap().1, [4., 5., 6.]);
    }

    #[test]
    fn threemf_build_item_transform_and_component() {
        let xml = br#"<?xml version="1.0"?>
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
 <resources>
  <object id="1" type="model"><mesh>
   <vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="1" z="0"/></vertices>
   <triangles><triangle v1="0" v2="1" v3="2"/></triangles>
  </mesh></object>
  <object id="2" type="model"><components><component objectid="1" transform="1 0 0 0 1 0 0 0 1 10 0 0"/></components></object>
 </resources>
 <build><item objectid="2" transform="1 0 0 0 1 0 0 0 1 0 0 5"/></build>
</model>"#;
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            w.start_file("3D/3dmodel.model", zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut w, xml).unwrap();
            w.finish().unwrap();
        }
        buf.set_position(0);
        let m = load_3mf(buf).unwrap();
        assert_eq!(m.triangles(), 1);
        assert_eq!(m.bounds().unwrap(), ([10., 0., 5.], [11., 1., 5.]));
    }

    fn zip_model(xml: &[u8]) -> std::io::Cursor<Vec<u8>> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            w.start_file("3D/3dmodel.model", zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut w, xml).unwrap();
            w.finish().unwrap();
        }
        buf.set_position(0);
        buf
    }

    #[test]
    fn threemf_self_referencing_component_terminates() {
        let xml = br#"<model unit="millimeter"><resources>
  <object id="1"><mesh>
   <vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="1" z="0"/></vertices>
   <triangles><triangle v1="0" v2="1" v3="2"/></triangles></mesh>
   <components><component objectid="1"/><component objectid="1"/></components></object>
 </resources><build><item objectid="1"/></build></model>"#;
        let m = load_3mf(zip_model(xml)).unwrap();
        assert_eq!(m.triangles(), 1);
    }

    #[test]
    fn threemf_bad_index_drops_the_triangle() {
        let xml = br#"<model unit="millimeter"><resources>
  <object id="1"><mesh>
   <vertices><vertex x="5" y="5" z="5"/><vertex x="6" y="5" z="5"/><vertex x="5" y="6" z="5"/></vertices>
   <triangles><triangle v1="0" v2="1" v3="2"/><triangle v1="0" v2="1" v3="99"/></triangles></mesh></object>
 </resources><build/></model>"#;
        let m = load_3mf(zip_model(xml)).unwrap();
        assert_eq!(m.triangles(), 1);
        assert_eq!(m.bounds().unwrap().0, [5., 5., 5.]);
    }

    #[test]
    fn padded_binary_stl_is_still_binary() {
        let mut d = vec![b'x'; 80];
        d.extend_from_slice(&1u32.to_le_bytes());
        d.extend_from_slice(&[0u8; 12]);
        for f in [0f32, 0., 0., 4., 0., 0., 0., 5., 6.] {
            d.extend_from_slice(&f.to_le_bytes());
        }
        d.extend_from_slice(&[0u8; 2 + 16]);
        assert_eq!(load_stl(&d).unwrap().triangles(), 1);
    }
}
