//! Time a cold load (read, hash, parse) against a warm cache hit for every model in a
//! folder: `cargo run --release -p pp-cache --example warm -- <folder> <cache dir>`.

use std::path::PathBuf;
use std::time::Instant;

use pp_cache::{Cache, Preview, DEFAULT_CAP};

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().expect("folder"));
    let cache_dir = PathBuf::from(args.next().expect("cache dir"));
    let cache = Cache::new(&cache_dir, DEFAULT_CAP);
    cache.clear().unwrap();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| pp_mesh::is_model(p))
        .collect();
    files.sort();
    for f in &files {
        let t = Instant::now();
        let (key, bytes) = cache.key_for(f).unwrap();
        let mesh = pp_mesh::load_bytes(f, &bytes.unwrap()).unwrap();
        let cold = t.elapsed();
        // A stand-in preview of the real size, so the warm read moves the real bytes.
        let rgba = vec![0u8; 640 * 640 * 4];
        cache.store_preview(&key, 1, &Preview::Image { size: 640, rgba, info: "x".into() }).unwrap();
        cache.store_mesh(&key, &mesh).unwrap();
        let t = Instant::now();
        let (key2, bytes2) = cache.key_for(f).unwrap();
        assert!(bytes2.is_none());
        assert!(cache.preview(&key2, 1).is_some());
        let warm = t.elapsed();
        let t = Instant::now();
        let m2 = cache.mesh(&key2).unwrap();
        let mesh_hit = t.elapsed();
        assert_eq!(m2.triangles(), mesh.triangles());
        println!(
            "{:<20} {:>9} tris  cold {:>7.1} ms  warm preview {:>5.1} ms  cached mesh {:>6.1} ms",
            f.file_name().unwrap().to_string_lossy(),
            mesh.triangles(),
            cold.as_secs_f64() * 1e3,
            warm.as_secs_f64() * 1e3,
            mesh_hit.as_secs_f64() * 1e3
        );
    }
    println!("cache size: {} bytes", cache.size());
}
