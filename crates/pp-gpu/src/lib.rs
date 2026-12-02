//! GPU preview renderer. Draws off-screen with wgpu and reads the image back, so the app
//! can show it like any other image. It matches `pp_render` (the CPU reference renderer)
//! closely; the app falls back to `pp_render` when no GPU is available or a mesh is too
//! big for one buffer.

use std::sync::Mutex;

use pp_mesh::Mesh;
use pp_render::{Preview, View, OUT_SIZE};
use wgpu::util::DeviceExt;

const SS: u32 = 2;
/// Above this the CPU renders instead: GPU upload needs about 3× the mesh in memory.
pub const MAX_GPU_TRIANGLES: usize = 4_000_000;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

pub struct GpuRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    draw: wgpu::RenderPipeline,
    resolve: wgpu::RenderPipeline,
    draw_layout: wgpu::BindGroupLayout,
    resolve_layout: wgpu::BindGroupLayout,
    max_buffer: u64,
    /// One render at a time: bounds GPU memory when several workers share the renderer.
    lock: Mutex<()>,
    pub adapter_name: String,
}

impl GpuRenderer {
    /// None when there is no usable GPU adapter.
    pub fn new() -> Option<Self> {
        pollster::block_on(Self::new_async())
    }

    async fn new_async() -> Option<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: None,
                ..Default::default()
            })
            .await
            .ok()?;
        if adapter.get_info().device_type == wgpu::DeviceType::Cpu {
            return None; // a software adapter is slower than pp_render
        }
        let limits = wgpu::Limits::default().using_resolution(adapter.limits());
        let limits = wgpu::Limits { max_buffer_size: adapter.limits().max_buffer_size, ..limits };
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("pp-gpu"),
                required_limits: limits.clone(),
                ..Default::default()
            })
            .await
            .ok()?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("preview"),
            source: wgpu::ShaderSource::Wgsl(include_str!("preview.wgsl").into()),
        });

        let uniform_entry = |vis| wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: vis,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("draw"),
            entries: &[uniform_entry(wgpu::ShaderStages::VERTEX)],
        });
        let resolve_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("resolve"),
            entries: &[
                uniform_entry(wgpu::ShaderStages::FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let draw_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("draw"),
            bind_group_layouts: &[Some(&draw_layout)],
            ..Default::default()
        });
        let draw = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("draw"),
            layout: Some(&draw_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4],
                })],
            },
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(COLOR.into())],
            }),
            multiview_mask: None,
            cache: None,
        });

        let resolve_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("resolve"),
            bind_group_layouts: &[Some(&resolve_layout)],
            ..Default::default()
        });
        let resolve = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("resolve"),
            layout: Some(&resolve_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_full"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_resolve"),
                compilation_options: Default::default(),
                targets: &[Some(COLOR.into())],
            }),
            multiview_mask: None,
            cache: None,
        });

        Some(GpuRenderer {
            adapter_name: adapter.get_info().name,
            device,
            queue,
            draw,
            resolve,
            draw_layout,
            resolve_layout,
            max_buffer: limits.max_buffer_size,
            lock: Mutex::new(()),
        })
    }

    /// Render like `pp_render::render`. None when the mesh is too big for one GPU buffer
    /// or the GPU fails; the caller then uses the CPU renderer.
    pub fn render(&self, m: &Mesh, view: View, palette: &[[u8; 3]]) -> Option<Preview> {
        // wgpu reports out-of-memory, device loss and validation errors by panicking.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.render_inner(m, view, palette))).ok().flatten()
    }

    fn render_inner(&self, m: &Mesh, view: View, palette: &[[u8; 3]]) -> Option<Preview> {
        let (lo, hi) = m.bounds()?;
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner()); // holds no state
        let (vbuf, count) = self.upload(m, palette)?;
        // The same projection and fit as pp_render.
        let (yaw, el) = (view.yaw.to_radians(), view.elevation.to_radians());
        let (cy, sy, ce, se) = (yaw.cos(), yaw.sin(), el.cos(), el.sin());
        let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
        let (mut pminx, mut pminy, mut pmaxx, mut pmaxy) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        let (mut dmin, mut dmax) = (f64::MAX, f64::MIN);
        for v in m.v.as_chunks::<3>().0 {
            let (x, y, z) = ((v[0] - c[0]) as f64, (v[1] - c[1]) as f64, (v[2] - c[2]) as f64);
            let (rx, ry) = (x * cy - y * sy, x * sy + y * cy);
            let (py, pd) = (se * ry + ce * z, -ce * ry + se * z);
            pminx = pminx.min(rx);
            pmaxx = pmaxx.max(rx);
            pminy = pminy.min(py);
            pmaxy = pmaxy.max(py);
            dmin = dmin.min(pd);
            dmax = dmax.max(pd);
        }
        let extent = (pmaxx - pminx).max(pmaxy - pminy).max(1e-6);
        let range = (dmax - dmin).max(1e-6);
        let u = uniforms(view, c, [(pminx + pmaxx) / 2.0, (pminy + pmaxy) / 2.0], extent, dmax, range);
        self.draw(&vbuf, count, &u, OUT_SIZE as u32)
    }

    /// Upload a mesh once for a spin preview: frames then only change the view. None when
    /// the mesh is too big or the GPU fails.
    pub fn prepare_spin(&self, m: &Mesh, palette: &[[u8; 3]]) -> Option<Spin> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let (lo, hi) = m.bounds()?;
            // Under the lock, like a still render, so two uploads never sit in memory at once.
            let (vbuf, count) = {
                let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
                self.upload(m, palette)?
            };
            let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
            // A fit that holds at every yaw, so the model does not zoom as it turns: the
            // smallest upright cylinder around the centre (radius in plan, half height).
            let r2 = m
                .v
                .as_chunks::<3>()
                .0
                .iter()
                .map(|v| {
                    let (x, y) = ((v[0] - c[0]) as f64, (v[1] - c[1]) as f64);
                    x * x + y * y
                })
                .fold(0.0f64, f64::max);
            let half_h = ((hi[2] - lo[2]) as f64 / 2.0).max(0.0);
            Some(Spin { vbuf, count, center: c, radius: r2.sqrt().max(1e-6), half_height: half_h })
        }))
        .ok()
        .flatten()
    }

    /// One frame of a spin preview, `size` px square (a multiple of 64).
    pub fn spin_frame(&self, spin: &Spin, view: View, size: u32) -> Option<Preview> {
        let (r, h) = (spin.radius, spin.half_height);
        let el = view.elevation.to_radians();
        let (ce, se) = (el.cos(), el.sin());
        // Projected half sizes of the cylinder: width r, height r·sin(el) + h·cos(el);
        // depth reaches r·cos(el) + h·sin(el) either side.
        let extent = (2.0 * r).max(2.0 * (r * se.abs() + h * ce.abs()));
        let depth = r * ce.abs() + h * se.abs();
        let u = uniforms(view, spin.center, [0.0, 0.0], extent, depth, 2.0 * depth);
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
            self.draw(&spin.vbuf, spin.count, &u, size)
        }))
        .ok()
        .flatten()
    }

    /// Vertices (position + packed part colour) in one GPU buffer.
    fn upload(&self, m: &Mesh, palette: &[[u8; 3]]) -> Option<(wgpu::Buffer, u32)> {
        let n = m.triangles();
        let bytes = n as u64 * 3 * 16;
        if bytes == 0 || bytes > self.max_buffer || n > MAX_GPU_TRIANGLES {
            return None;
        }
        let mut verts: Vec<u8> = Vec::with_capacity(bytes as usize);
        for t in 0..n {
            let pc = palette[m.part[t] as usize % palette.len()];
            let rgba = [pc[0], pc[1], pc[2], 255];
            for k in 0..3 {
                let o = t * 9 + k * 3;
                for f in &m.v[o..o + 3] {
                    verts.extend_from_slice(&f.to_le_bytes());
                }
                verts.extend_from_slice(&rgba);
            }
        }
        let vbuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("verts"),
            contents: &verts,
            usage: wgpu::BufferUsages::VERTEX,
        });
        Some((vbuf, n as u32 * 3))
    }

    /// Draw, outline, downsample and read back one `size` px image.
    fn draw(&self, vbuf: &wgpu::Buffer, count: u32, uniforms: &[f32; 16], size: u32) -> Option<Preview> {
        let d = &self.device;
        let ubytes: Vec<u8> = uniforms.iter().flat_map(|f| f.to_le_bytes()).collect();
        let ubuf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("view"),
            contents: &ubytes,
            usage: wgpu::BufferUsages::UNIFORM,
        });

        let big = size * SS;
        let tex = |label, size: u32, format, usage| {
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let usage_in = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let color = tex("color", big, COLOR, usage_in);
        let depth = tex("depth", big, DEPTH, usage_in);
        let out = tex("out", size, COLOR, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let (color_v, depth_v, out_v) = (
            color.create_view(&Default::default()),
            depth.create_view(&Default::default()),
            out.create_view(&Default::default()),
        );

        let draw_bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("draw"),
            layout: &self.draw_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() }],
        });
        let resolve_bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("resolve"),
            layout: &self.resolve_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&color_v) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&depth_v) },
            ],
        });

        // Rows must be a multiple of 256 bytes, so sizes are multiples of 64 px.
        let row = size * 4;
        #[allow(clippy::manual_is_multiple_of)] // is_multiple_of needs Rust 1.90; MSRV is 1.88
        if row % 256 != 0 {
            return None;
        }
        let readback = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (row * size) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut enc = d.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("draw"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_v,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_v,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.draw);
            pass.set_bind_group(0, &draw_bg, &[]);
            pass.set_vertex_buffer(0, vbuf.slice(..));
            pass.draw(0..count, 0..1);
        }
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("resolve"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out_v,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.resolve);
            pass.set_bind_group(0, &resolve_bg, &[]);
            pass.draw(0..3, 0..1);
        }
        enc.copy_texture_to_buffer(
            out.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            out.size(),
        );
        self.queue.submit([enc.finish()]);

        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        d.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        rx.recv().ok()?.ok()?;
        let rgba = slice.get_mapped_range().ok()?.to_vec();
        readback.unmap();
        Some(Preview { size: size as usize, rgba })
    }
}

/// A mesh kept on the GPU while its tile spins.
pub struct Spin {
    vbuf: wgpu::Buffer,
    count: u32,
    center: [f32; 3],
    radius: f64,
    half_height: f64,
}

/// The shader's view block: rotation, centre, fit (projected centre and NDC scale), depth.
fn uniforms(view: View, c: [f32; 3], mid: [f64; 2], extent: f64, dmax: f64, range: f64) -> [f32; 16] {
    let (yaw, el) = (view.yaw.to_radians(), view.elevation.to_radians());
    let (cy, sy, ce, se) = (yaw.cos(), yaw.sin(), el.cos(), el.sin());
    [
        cy as f32,
        sy as f32,
        ce as f32,
        se as f32,
        c[0],
        c[1],
        c[2],
        0.0,
        mid[0] as f32,
        mid[1] as f32,
        (2.0 * 0.88 / extent.max(1e-6)) as f32,
        0.0,
        dmax as f32,
        (1.0 / range.max(1e-6)) as f32,
        0.02,
        0.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> Mesh {
        let text = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0 0 1\nv 1 0 1\nv 1 1 1\nv 0 1 1\n\
                    f 1 2 3 4\nf 5 6 7 8\nf 1 2 6 5\nf 2 3 7 6\nf 3 4 8 7\nf 4 1 5 8\n";
        pp_mesh::load_obj(text).unwrap()
    }

    /// Skipped (passes) on machines with no GPU, such as CI.
    #[test]
    fn gpu_matches_cpu_closely() {
        let Some(g) = std::panic::catch_unwind(GpuRenderer::new).ok().flatten() else {
            eprintln!("no GPU adapter; skipped");
            return;
        };
        let m = cube();
        let a = g.render(&m, View::default(), &pp_render::PALETTE).unwrap();
        let b = pp_render::render(&m, View::default(), &pp_render::PALETTE);
        let px = a.size * a.size;
        let (mut cover_diff, mut color_err, mut both) = (0usize, 0u64, 0u64);
        for i in 0..px {
            let (ga, ca) = (a.rgba[i * 4 + 3], b.rgba[i * 4 + 3]);
            if (ga > 0) != (ca > 0) {
                cover_diff += 1;
            }
            if ga == 255 && ca == 255 {
                both += 1;
                for k in 0..3 {
                    color_err += (a.rgba[i * 4 + k] as i64 - b.rgba[i * 4 + k] as i64).unsigned_abs();
                }
            }
        }
        let mean = color_err as f64 / (both as f64 * 3.0);
        assert!(cover_diff < px / 200, "coverage differs on {cover_diff} pixels");
        assert!(mean < 4.0, "mean colour error {mean}");
    }

    /// Skipped (passes) on machines with no GPU, such as CI.
    #[test]
    fn spin_frames_keep_the_same_scale() {
        let Some(g) = std::panic::catch_unwind(GpuRenderer::new).ok().flatten() else {
            eprintln!("no GPU adapter; skipped");
            return;
        };
        let spin = g.prepare_spin(&cube(), &pp_render::PALETTE).unwrap();
        let cover = |yaw: f64| {
            let p = g.spin_frame(&spin, View { yaw, ..View::default() }, 256).unwrap();
            assert_eq!(p.size, 256);
            p.rgba.chunks(4).filter(|px| px[3] > 0).count()
        };
        let (a, b) = (cover(0.0), cover(45.0));
        assert!(a > 1000 && b > a, "a cube seen corner-on covers more: {a} vs {b}");
        assert!(g.spin_frame(&spin, View::default(), 100).is_none(), "rows must be 256-byte aligned");
    }
}
