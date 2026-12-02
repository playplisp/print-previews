//! Render every model in a folder on the GPU and the CPU, print timings, and write
//! side-by-side PNGs (GPU left, CPU right) to an output folder.
//! `cargo run --release -p pp-gpu --example compare -- <models> <out>`

use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("usage: compare <models> <out>");
    let out = args.next().expect("usage: compare <models> <out>");
    std::fs::create_dir_all(&out).unwrap();
    let t = Instant::now();
    let gpu = pp_gpu::GpuRenderer::new().expect("no GPU adapter");
    println!("adapter: {} (init {:.0} ms)", gpu.adapter_name, t.elapsed().as_secs_f64() * 1e3);
    let mut paths: Vec<_> =
        std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| pp_mesh::is_model(p)).collect();
    paths.sort();
    for p in &paths {
        let m = pp_mesh::load(p).unwrap();
        let t0 = Instant::now();
        let g = gpu.render(&m, pp_render::View::default(), &pp_render::PALETTE).expect("gpu render");
        let t1 = Instant::now();
        let c = pp_render::render(&m, pp_render::View::default(), &pp_render::PALETTE);
        let t2 = Instant::now();
        let s = g.size as u32;
        let mut img = image::RgbaImage::new(s * 2, s);
        for y in 0..s {
            for x in 0..s {
                let i = ((y * s + x) * 4) as usize;
                img.put_pixel(x, y, image::Rgba(g.rgba[i..i + 4].try_into().unwrap()));
                img.put_pixel(x + s, y, image::Rgba(c.rgba[i..i + 4].try_into().unwrap()));
            }
        }
        let name = p.file_stem().unwrap().to_string_lossy();
        img.save(format!("{out}/{name}.png")).unwrap();
        println!(
            "{:<20} {:>8} tris  gpu {:>6.1} ms  cpu {:>6.1} ms",
            name,
            m.triangles(),
            (t1 - t0).as_secs_f64() * 1e3,
            (t2 - t1).as_secs_f64() * 1e3
        );
    }
}
