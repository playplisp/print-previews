//! Time loading against CPU rendering for every model in a folder.
//! `cargo run --release -p pp-render --example bench -- <folder>`

use std::time::Instant;

fn main() {
    let dir = std::env::args().nth(1).expect("usage: bench <folder>");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .expect("read folder")
        .flatten()
        .map(|e| e.path())
        .filter(|p| pp_mesh::is_model(p))
        .collect();
    paths.sort();
    let (mut tl, mut tr) = (0.0, 0.0);
    for p in &paths {
        let t0 = Instant::now();
        let m = pp_mesh::load(p).expect("load");
        let t1 = Instant::now();
        let _ = pp_render::render(&m, pp_render::View::default(), &pp_render::PALETTE);
        let t2 = Instant::now();
        let (l, r) = ((t1 - t0).as_secs_f64() * 1e3, (t2 - t1).as_secs_f64() * 1e3);
        tl += l;
        tr += r;
        println!("{:<28} {:>9} tris  load {:>7.1} ms  render {:>7.1} ms", p.file_name().unwrap().to_string_lossy(), m.triangles(), l, r);
    }
    println!("total load {tl:.1} ms, render {tr:.1} ms");
}
