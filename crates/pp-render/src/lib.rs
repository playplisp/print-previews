//! CPU preview renderer, ported from v0.1: a z-buffer rasteriser with 2× supersampling,
//! flat shading, one colour per part, and dark outlines on silhouettes and depth jumps.
//! Deterministic, so golden-image tests can pin it.

use pp_mesh::Mesh;

/// Edge length of a finished preview, in pixels.
pub const OUT_SIZE: usize = 640;
/// Bump to invalidate cached previews when the look changes.
pub const VERSION: u32 = 1;

const SS: usize = 2;

/// Orange first: previews read the same in light and dark themes.
pub const PALETTE: [[u8; 3]; 8] = [
    [236, 112, 40],
    [46, 150, 170],
    [132, 98, 196],
    [92, 164, 72],
    [214, 72, 96],
    [200, 166, 46],
    [70, 110, 200],
    [150, 120, 90],
];

#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Turn about Z, degrees.
    pub yaw: f64,
    /// Camera height above the horizon, degrees.
    pub elevation: f64,
}

impl Default for View {
    fn default() -> Self {
        View { yaw: -35.0, elevation: 28.0 }
    }
}

/// A rendered preview: `size × size` RGBA8, straight alpha, transparent background.
pub struct Preview {
    pub size: usize,
    pub rgba: Vec<u8>,
}

pub fn render(m: &Mesh, view: View, palette: &[[u8; 3]]) -> Preview {
    let s = OUT_SIZE * SS;
    let n = m.triangles();
    let Some((lo, hi)) = m.bounds() else {
        return Preview { size: OUT_SIZE, rgba: vec![0; OUT_SIZE * OUT_SIZE * 4] };
    };

    let (yaw, el) = (view.yaw.to_radians(), view.elevation.to_radians());
    let (cy, sy, ce, se) = (yaw.cos(), yaw.sin(), el.cos(), el.sin());
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];

    // project: screen x, screen y (up), depth (toward camera)
    let mut p = vec![0f32; m.v.len()];
    let (mut pminx, mut pminy, mut pmaxx, mut pmaxy) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let (mut dmin, mut dmax) = (f32::MAX, f32::MIN);
    for (i, v) in m.v.as_chunks::<3>().0.iter().enumerate() {
        let (x, y, z) = ((v[0] - c[0]) as f64, (v[1] - c[1]) as f64, (v[2] - c[2]) as f64);
        let (rx, ry) = (x * cy - y * sy, x * sy + y * cy);
        let (px, py, pd) = (rx as f32, (se * ry + ce * z) as f32, (-ce * ry + se * z) as f32);
        p[i * 3] = px;
        p[i * 3 + 1] = py;
        p[i * 3 + 2] = pd;
        pminx = pminx.min(px);
        pmaxx = pmaxx.max(px);
        pminy = pminy.min(py);
        pmaxy = pmaxy.max(py);
        dmin = dmin.min(pd);
        dmax = dmax.max(pd);
    }
    let extent = (pmaxx - pminx).max(pmaxy - pminy).max(1e-6);
    let scale = s as f32 * 0.88 / extent;
    let ox = s as f32 / 2.0 - (pminx + pmaxx) / 2.0 * scale;
    let oy = s as f32 / 2.0 + (pminy + pmaxy) / 2.0 * scale;
    for q in p.as_chunks_mut::<3>().0 {
        q[0] = q[0] * scale + ox;
        q[1] = oy - q[1] * scale;
    }

    let mut zb = vec![f32::NEG_INFINITY; s * s];
    let mut col = vec![0u32; s * s];
    let l = {
        let (x, y, z) = (-0.45f64, 0.55, 0.70);
        let len = (x * x + y * y + z * z).sqrt();
        [x / len, y / len, z / len]
    };

    for t in 0..n {
        let b = t * 9;
        let (x0, y0, z0) = (p[b], p[b + 1], p[b + 2]);
        let (x1, y1, z1) = (p[b + 3], p[b + 4], p[b + 5]);
        let (x2, y2, z2) = (p[b + 6], p[b + 7], p[b + 8]);

        // normal in view space (screen y is flipped; depth scaled to match screen units)
        let (ax, ay, az) = ((x1 - x0) as f64, -(y1 - y0) as f64, ((z1 - z0) * scale) as f64);
        let (bx, by, bz) = ((x2 - x0) as f64, -(y2 - y0) as f64, ((z2 - z0) * scale) as f64);
        let (mut nx, mut ny, mut nz) = (ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx);
        let nl = (nx * nx + ny * ny + nz * nz).sqrt();
        if nl < 1e-12 {
            continue;
        }
        nx /= nl;
        ny /= nl;
        nz /= nl;
        if nz < 0.0 {
            nx = -nx;
            ny = -ny;
            nz = -nz;
        }
        let diff = (nx * l[0] + ny * l[1] + nz * l[2]).max(0.0);
        let shade = 0.30 + 0.58 * diff + 0.14 * nz;
        let pc = palette[m.part[t] as usize % palette.len()];
        let ch = |v: u8| ((v as f64 * shade) as i32).clamp(0, 255) as u32;
        let argb = 0xff00_0000 | ch(pc[0]) << 16 | ch(pc[1]) << 8 | ch(pc[2]);

        let area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
        if area.abs() < 1e-9 {
            continue;
        }
        let inv = 1.0 / area;
        let bx0 = (x0.min(x1).min(x2).floor().max(0.0)) as usize;
        let bx1 = (x0.max(x1).max(x2).ceil() as isize).min(s as isize - 1);
        let by0 = (y0.min(y1).min(y2).floor().max(0.0)) as usize;
        let by1 = (y0.max(y1).max(y2).ceil() as isize).min(s as isize - 1);
        if bx1 < 0 || by1 < 0 {
            continue;
        }
        for py in by0..=by1 as usize {
            let fy = py as f32 + 0.5;
            let row = py * s;
            for px in bx0..=bx1 as usize {
                let fx = px as f32 + 0.5;
                let w0 = ((x2 - x1) * (fy - y1) - (y2 - y1) * (fx - x1)) * inv;
                let w1 = ((x0 - x2) * (fy - y2) - (y0 - y2) * (fx - x2)) * inv;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * z0 + w1 * z1 + w2 * z2;
                let idx = row + px;
                if z > zb[idx] {
                    zb[idx] = z;
                    col[idx] = argb;
                }
            }
        }
    }

    // outlines on silhouettes and depth jumps
    let th = (dmax - dmin) * 0.02 + 1e-6;
    let line = 0xff00_0000u32 | 52 << 16 | 44 << 8 | 40;
    let mut out = col.clone();
    for y in 1..s - 1 {
        for x in 1..s - 1 {
            let i = y * s + x;
            if col[i] == 0 {
                continue;
            }
            let z = zb[i];
            let edge = [i - 1, i + 1, i - s, i + s].iter().any(|&j| col[j] == 0 || z - zb[j] > th);
            if edge {
                out[i] = line;
            }
        }
    }

    // 2×2 box downsample to straight-alpha RGBA
    let mut rgba = vec![0u8; OUT_SIZE * OUT_SIZE * 4];
    for y in 0..OUT_SIZE {
        for x in 0..OUT_SIZE {
            let (mut cnt, mut r, mut g, mut b) = (0u32, 0u32, 0u32, 0u32);
            for dy in 0..SS {
                for dx in 0..SS {
                    let c = out[(y * SS + dy) * s + x * SS + dx];
                    if c != 0 {
                        cnt += 1;
                        r += (c >> 16) & 255;
                        g += (c >> 8) & 255;
                        b += c & 255;
                    }
                }
            }
            if let (Some(r), Some(g), Some(b)) = (r.checked_div(cnt), g.checked_div(cnt), b.checked_div(cnt)) {
                let o = (y * OUT_SIZE + x) * 4;
                rgba[o] = r as u8;
                rgba[o + 1] = g as u8;
                rgba[o + 2] = b as u8;
                rgba[o + 3] = (cnt * 255 / (SS * SS) as u32) as u8;
            }
        }
    }
    Preview { size: OUT_SIZE, rgba }
}

/// One-line size label, for example "85.9 × 120.5 × 14.7 mm · 26,896 tris".
pub fn info(m: &Mesh) -> String {
    let Some((lo, hi)) = m.bounds() else { return "empty".into() };
    let tris = m.triangles().to_string();
    let mut grouped = String::new();
    for (i, ch) in tris.chars().enumerate() {
        if i > 0 && (tris.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let f = |v: f32| {
        let s = format!("{:.1}", v);
        s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
    };
    format!("{} × {} × {} {} · {} tris", f(hi[0] - lo[0]), f(hi[1] - lo[1]), f(hi[2] - lo[2]), m.unit, grouped)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> Mesh {
        let text = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0 0 1\nv 1 0 1\nv 1 1 1\nv 0 1 1\n\
                    f 1 2 3 4\nf 5 6 7 8\nf 1 2 6 5\nf 2 3 7 6\nf 3 4 8 7\nf 4 1 5 8\n";
        pp_mesh::load_obj(text).unwrap()
    }

    #[test]
    fn cube_fills_the_middle_and_leaves_corners_clear() {
        let p = render(&cube(), View::default(), &PALETTE);
        let at = |x: usize, y: usize| p.rgba[(y * p.size + x) * 4 + 3];
        assert_eq!(at(p.size / 2, p.size / 2), 255);
        assert_eq!(at(0, 0), 0);
        assert_eq!(at(p.size - 1, p.size - 1), 0);
    }

    #[test]
    fn render_is_deterministic() {
        let a = render(&cube(), View::default(), &PALETTE);
        let b = render(&cube(), View::default(), &PALETTE);
        assert!(a.rgba == b.rgba);
    }

    #[test]
    fn info_formats_like_v01() {
        assert_eq!(info(&cube()), "1 × 1 × 1 mm · 12 tris");
    }
}
