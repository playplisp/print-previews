// Pass 1 draws the model at 2x size into colour + depth. Pass 2 finds outlines (silhouettes
// and depth jumps), then box-downsamples 2x2 to the final straight-alpha preview.
// Both match pp-render (the CPU reference) closely.

struct View {
    // cos/sin of yaw, cos/sin of elevation
    rot: vec4<f32>,
    // model centre (xyz), unused
    center: vec4<f32>,
    // projected centre x, projected centre y, NDC scale, unused
    fit: vec4<f32>,
    // depth: dmax, 1 / (dmax - dmin), outline threshold, unused
    depth: vec4<f32>,
};

@group(0) @binding(0) var<uniform> view: View;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) vpos: vec3<f32>,
    @location(1) @interpolate(flat) color: vec3<f32>,
};

@vertex
fn vs_main(@location(0) p: vec3<f32>, @location(1) color: vec4<f32>) -> VsOut {
    let q = p - view.center.xyz;
    let cy = view.rot.x; let sy = view.rot.y; let ce = view.rot.z; let se = view.rot.w;
    let rx = q.x * cy - q.y * sy;
    let ry = q.x * sy + q.y * cy;
    let px = rx;
    let py = se * ry + ce * q.z;
    let pd = -ce * ry + se * q.z;
    var o: VsOut;
    let d = (view.depth.x - pd) * view.depth.y; // 0 = nearest
    o.pos = vec4<f32>((px - view.fit.x) * view.fit.z, (py - view.fit.y) * view.fit.z, clamp(d, 0.0, 1.0), 1.0);
    o.vpos = vec3<f32>(px, py, pd);
    o.color = color.rgb;
    return o;
}

@fragment
fn fs_main(i: VsOut) -> @location(0) vec4<f32> {
    // flat normal from the triangle's own plane, turned toward the camera (two-sided)
    var n = normalize(cross(dpdx(i.vpos), dpdy(i.vpos)));
    if (n.z < 0.0) { n = -n; }
    let l = normalize(vec3<f32>(-0.45, 0.55, 0.70));
    let shade = 0.30 + 0.58 * max(dot(n, l), 0.0) + 0.14 * n.z;
    return vec4<f32>(clamp(i.color * shade, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

// ---- pass 2

@group(0) @binding(1) var color_tex: texture_2d<f32>;
@group(0) @binding(2) var depth_tex: texture_depth_2d;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

fn covered(q: vec2<i32>) -> bool {
    return textureLoad(color_tex, q, 0).a > 0.0;
}

@fragment
fn fs_resolve(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(color_tex));
    let base = vec2<i32>(pos.xy) * 2;
    let line = vec3<f32>(52.0, 44.0, 40.0) / 255.0;
    let th = view.depth.z;
    var sum = vec3<f32>(0.0);
    var cnt = 0.0;
    for (var dy = 0; dy < 2; dy++) {
        for (var dx = 0; dx < 2; dx++) {
            let q = base + vec2<i32>(dx, dy);
            let c = textureLoad(color_tex, q, 0);
            if (c.a <= 0.0) { continue; }
            var rgb = c.rgb;
            let inner = q.x > 0 && q.y > 0 && q.x < size.x - 1 && q.y < size.y - 1;
            if (inner) {
                let d = textureLoad(depth_tex, q, 0);
                var edge = false;
                let ns = array<vec2<i32>, 4>(vec2<i32>(-1, 0), vec2<i32>(1, 0), vec2<i32>(0, -1), vec2<i32>(0, 1));
                for (var k = 0; k < 4; k++) {
                    let r = q + ns[k];
                    if (!covered(r) || textureLoad(depth_tex, r, 0) - d > th) { edge = true; }
                }
                if (edge) { rgb = line; }
            }
            sum += rgb;
            cnt += 1.0;
        }
    }
    if (cnt == 0.0) { return vec4<f32>(0.0); }
    return vec4<f32>(sum / cnt, cnt / 4.0);
}
