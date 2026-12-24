use anyhow::{Context, Result};
use glam::{Vec2, Vec3};
use mhfz2mhgu::effects::{native, particle_proof};
use mhgu_resource::{
    arc::{self, Asset},
    model::{MeshGroup, Vertex},
    mrl, tex,
};
use std::{collections::BTreeMap, fs, path::Path};

fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp01((x - e0) / (e1 - e0));
    t * t * (3.0 - 2.0 * t)
}

struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next_u32(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 32) as u32
    }
    fn f32(&mut self) -> f32 {
        (self.next_u32() as f32) / (u32::MAX as f32)
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f32()
    }
}

/// Generate a seamlessly tileable (along U) icy-blue radiating feather-ray RGBA8 texture (256x256).
/// V=0 is at the blade root (softly faded in so there is NO hard white bar),
/// V=1 is at the outer ray tips (guaranteed 0 alpha for clean additive falloff).
fn gen_feather_ray_rgba(seed: u64, n_rays: usize, mode: u8) -> Vec<u8> {
    let w = 256usize;
    let h = 256usize;
    let mut rng = Rng::new(seed);

    // (u0, length, width, slant, strength)
    let mut rays: Vec<(f32, f32, f32, f32, f32)> = Vec::new();
    for i in 0..n_rays {
        let u0 = ((i as f32) + rng.range(-0.38, 0.38)) / (n_rays as f32);
        let u0 = u0.rem_euclid(1.0);
        let length = match mode {
            0 => rng.range(0.32, 0.96), // sharp main spikes (varied lengths like Image 1!)
            1 => rng.range(0.38, 0.98), // fine secondary interleaved spikes
            _ => rng.range(0.50, 0.96), // soft outer cyan mist plumes
        };
        let width = match mode {
            0 => rng.range(0.006, 0.019),
            1 => rng.range(0.004, 0.013),
            _ => rng.range(0.032, 0.075),
        };
        let slant = match mode {
            0 => rng.range(-0.055, 0.055),
            1 => rng.range(-0.070, 0.070),
            _ => rng.range(-0.025, 0.025),
        };
        let strength = rng.range(0.40, 0.95);
        rays.push((u0, length, width, slant, strength));
    }
    if mode != 2 {
        // Add 9 dramatic long pale-ice feather spikes
        for i in 0..9 {
            let u0 = ((i as f32) + rng.range(0.0, 0.85)) / 9.0;
            rays.push((
                u0.rem_euclid(1.0),
                rng.range(0.80, 0.99),
                rng.range(0.008, 0.017),
                rng.range(-0.04, 0.04),
                rng.range(0.80, 1.0),
            ));
        }
    }

    // Periodic 2D value noise (periodic along U, smooth along V)
    let nu = 32usize;
    let nv = 32usize;
    let mut grid = vec![0.0f32; nu * (nv + 1)];
    for v in &mut grid {
        *v = rng.f32();
    }
    let noise = |u: f32, v: f32| -> f32 {
        let fu = u.rem_euclid(1.0) * (nu as f32);
        let fv = v.clamp(0.0, 0.999) * (nv as f32);
        let iu = (fu as usize) % nu;
        let iv = (fv as usize).min(nv - 1);
        let mut tu = fu - (iu as f32);
        let mut tv = fv - (iv as f32);
        tu = tu * tu * (3.0 - 2.0 * tu);
        tv = tv * tv * (3.0 - 2.0 * tv);
        let iu1 = (iu + 1) % nu;
        let a = grid[iv * nu + iu] * (1.0 - tu) + grid[iv * nu + iu1] * tu;
        let b = grid[(iv + 1) * nu + iu] * (1.0 - tu) + grid[(iv + 1) * nu + iu1] * tu;
        a * (1.0 - tv) + b * tv
    };

    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let v = (y as f32) / ((h - 1) as f32);
        // Smooth gentle entry from inside the silver blade (NO solid white bar!)
        let root_env = smoothstep(0.0, 0.14, v);
        let outer_env = 1.0 - smoothstep(0.84, 0.985, v);
        // Subtle mist bed right near blade edge (kept very low so rays stay crisp & translucent)
        let base_bed =
            root_env * (1.0 - smoothstep(0.10, 0.42, v)) * if mode == 2 { 0.16 } else { 0.025 };

        for x in 0..w {
            let u = (x as f32) / (w as f32);
            let mut acc = base_bed * (0.65 + 0.55 * noise(u * 2.0, v * 1.5));

            for &(u0, length, width, slant, strength) in &rays {
                if v > length {
                    continue;
                }
                let uc = (u0 + slant * v).rem_euclid(1.0);
                let mut du = (u - uc).abs();
                if du > 0.5 {
                    du = 1.0 - du;
                }
                let t_v = v / length;
                // Slightly wider at root, finely tapered feather tip
                let cur_w = width * (1.05 - 0.65 * t_v);
                if du < cur_w * 3.2 {
                    let t_u = du / cur_w;
                    let g_u = (-t_u * t_u * 2.15).exp();
                    let g_v = root_env * (1.0 - smoothstep(0.16, 1.0, t_v)).powf(1.45);
                    acc += strength * g_u * g_v * 0.58;
                }
            }

            // Organic wispy brush-stroke fiber breakup
            let fib = 0.60
                + 0.48 * noise(u * 3.0, v * 2.0) * (0.75 + 0.50 * noise(u * 6.0, v * 4.0));
            let val = clamp01(acc * fib * outer_env);

            // Cool translucent glacial sky-blue (low Red so multi-layer additive NEVER blows out to solid white!)
            let (r, g, b, a) = if mode == 2 {
                (
                    (val * 50.0).clamp(0.0, 255.0) as u8,
                    (val * 168.0).clamp(0.0, 255.0) as u8,
                    (val * 250.0).clamp(0.0, 255.0) as u8,
                    (val * 108.0).clamp(0.0, 255.0) as u8,
                )
            } else {
                let core = val * val;
                let rf = (38.0 + 98.0 * core) * val;
                let gf = (155.0 + 72.0 * core) * val;
                let bf = 250.0 * val.powf(0.80);
                let af = val.powf(0.90) * 180.0;
                (
                    rf.clamp(0.0, 255.0) as u8,
                    gf.clamp(0.0, 255.0) as u8,
                    bf.clamp(0.0, 255.0) as u8,
                    af.clamp(0.0, 255.0) as u8,
                )
            };

            let o = (y * w + x) * 4;
            rgba[o] = r;
            rgba[o + 1] = g;
            rgba[o + 2] = b;
            rgba[o + 3] = a;
        }
    }
    rgba
}

/// Control points traced directly from wh133_sub0.bin Bone 2 twin lower serrated blades:
/// (z_root, y_root, x_half, ray_len, sweep_z)
const BLADE_CTRL: &[(f32, f32, f32, f32, f32)] = &[
    (-48.0, -41.0, 15.0, 42.0, -30.0), // rear trailing feather near hunter's knee
    (-18.0, -47.5, 22.5, 58.0, -22.0), // rear lower blade heel
    (15.0, -48.5, 23.5, 66.0, -14.0),
    (50.0, -49.0, 23.5, 72.0, -6.0),  // deepest belly
    (88.0, -46.0, 22.5, 72.0, 1.0),
    (125.0, -41.5, 21.5, 68.0, 8.0),
    (160.0, -33.5, 18.5, 64.0, 15.0),
    (195.0, -23.5, 14.5, 60.0, 24.0),
    (226.0, -13.5, 9.5, 56.0, 34.0),  // near bayonet tip
    (246.0, -4.5, 4.0, 48.0, 46.0),   // bayonet tip outward-forward plume
    (260.0, 3.0, 1.0, 32.0, 52.0),    // soft tip feather fade-out
];

fn sample_blade(s: f32) -> (f32, f32, f32, f32, f32) {
    let n = BLADE_CTRL.len();
    let t = clamp01(s) * ((n - 1) as f32);
    let i = (t as usize).min(n - 2);
    let f = t - (i as f32);
    let a = BLADE_CTRL[i];
    let b = BLADE_CTRL[i + 1];
    (
        a.0 + (b.0 - a.0) * f,
        a.1 + (b.1 - a.1) * f,
        a.2 + (b.2 - a.2) * f,
        a.3 + (b.3 - a.3) * f,
        a.4 + (b.4 - a.4) * f,
    )
}

struct RibbonSpec {
    side: f32,          // -1.0 (right blade), 0.0 (center), +1.0 (left blade)
    x_scale: f32,       // multiplier on x_half for root position
    y_root_bias: f32,   // +y tucks slightly inside silver blade edge
    out_x_ratio: f32,   // outward X flare (signed by side, or explicit tilt when side==0)
    out_y_ratio: f32,   // downward -Y component (positive = downward)
    len_scale: f32,     // multiplier on ray_len
    u_repeat: f32,      // UV tiling count along blade length
    u_offset: f32,      // phase offset so each sheet's spikes don't overlap identically
    alpha_scale: f32,   // peak vertex alpha
}

/// Build a multi-ribbon double-sided 3D static mesh + per-vertex RGBA colors.
fn build_blade_ray_mesh(specs: &[RibbonSpec]) -> (MeshGroup, Vec<[f32; 4]>) {
    let segs_u = 36usize;
    let segs_v = 5usize; // 6 rows across radial distance -> smooth curvature & vertex alpha taper!

    let mut vertices: Vec<Vertex> = Vec::new();
    let mut colors: Vec<[f32; 4]> = Vec::new();
    let mut strip: Vec<u16> = Vec::new();

    for spec in specs {
        // Compute grid of positions, UVs, and vertex RGBA
        let cols = segs_u + 1;
        let rows = segs_v + 1;
        let mut grid_pos = vec![Vec3::ZERO; rows * cols];
        let mut grid_uv = vec![Vec2::ZERO; rows * cols];
        let mut grid_col = vec![[1.0f32; 4]; rows * cols];

        for iu in 0..cols {
            let s = (iu as f32) / (segs_u as f32);
            let (z0, y0, xh, rlen, swz) = sample_blade(s);
            // Smooth fade-out at both ends (rear knee tail & front bayonet tip — softer tip taper!)
            let end_a = smoothstep(0.0, 0.16, s) * (1.0 - smoothstep(0.80, 1.0, s));
            let u = s * spec.u_repeat + spec.u_offset;

            let root_x = if spec.side == 0.0 {
                0.0
            } else {
                spec.side * xh * spec.x_scale
            };
            let root_y = y0 + spec.y_root_bias;
            let root_z = z0;

            let dir_x = if spec.side == 0.0 {
                spec.out_x_ratio
            } else {
                spec.side * spec.out_x_ratio
            };
            let dir_y = -spec.out_y_ratio;
            let len = rlen * spec.len_scale;

            for iv in 0..rows {
                let v = (iv as f32) / (segs_v as f32);
                // Slight outward bow along the ray for graceful organic flow
                let bow = (v * std::f32::consts::PI).sin() * 3.0;
                let px = root_x + dir_x * len * v + if spec.side != 0.0 { spec.side * bow * 0.4 } else { 0.0 };
                let py = root_y + dir_y * len * v;
                let pz = root_z + swz * v * spec.len_scale;

                let idx = iv * cols + iu;
                grid_pos[idx] = Vec3::new(px, py, pz);
                grid_uv[idx] = Vec2::new(u, 0.015 + v * 0.965);
                // Taper alpha to 0 at v=1.0 outer tip & gently at v=0.0 root
                let v_a = smoothstep(0.0, 0.18, v) * (1.0 - smoothstep(0.72, 1.0, v));
                let a = (end_a * v_a * spec.alpha_scale).clamp(0.0, 1.0);
                grid_col[idx] = [1.0, 1.0, 1.0, a];
            }
        }

        // Emit BOTH front-facing and back-facing copies so it is 100% double-sided from any angle!
        for flip in [false, true] {
            let base = vertices.len() as u16;
            for iv in 0..rows {
                for iu in 0..cols {
                    let idx = iv * cols + iu;
                    let p = grid_pos[idx];
                    let iu0 = iu.saturating_sub(1);
                    let iu1 = (iu + 1).min(cols - 1);
                    let iv0 = iv.saturating_sub(1);
                    let iv1 = (iv + 1).min(rows - 1);
                    let du = grid_pos[iv * cols + iu1] - grid_pos[iv * cols + iu0];
                    let dv = grid_pos[iv1 * cols + iu] - grid_pos[iv0 * cols + iu];
                    let mut n = du.cross(dv).normalize_or_zero();
                    if n == Vec3::ZERO {
                        n = Vec3::X;
                    }
                    if flip {
                        n = -n;
                    }
                    let t = du.normalize_or_zero();
                    let b = dv.normalize_or_zero();
                    vertices.push(Vertex {
                        position: p,
                        normal: n,
                        uv: grid_uv[idx],
                        tangent: t,
                        bitangent: b,
                        bones: [0; 4],
                        weights: [1.0, 0.0, 0.0, 0.0],
                    });
                    colors.push(grid_col[idx]);
                }
            }
            for iv in 0..segs_v {
                if !strip.is_empty() {
                    strip.push(u16::MAX);
                }
                for iu in 0..cols {
                    let top = base + (iv * cols + iu) as u16;
                    let bot = base + ((iv + 1) * cols + iu) as u16;
                    if !flip {
                        strip.push(top);
                        strip.push(bot);
                    } else {
                        strip.push(bot);
                        strip.push(top);
                    }
                }
            }
        }
    }

    let mut strips = BTreeMap::new();
    strips.insert(0, strip);
    (MeshGroup { vertices, strips }, colors)
}

/// Build a synthetic Frontier eff[18] bank containing 3 smooth UV-scrolling additive layers:
///   sel 0 -> 3 emitters:
///     def 0 -> mesh 1 (primary twin blade feather curtains, U-scroll period=+110)
///     def 1 -> mesh 2 (3D cross-angled fine rays, U-scroll period=-140)
///     def 2 -> mesh 3 (soft outer icy-cyan mist halo, U-scroll period=+180)
fn build_synthetic_frontier_bank() -> Vec<u8> {
    let emitters_cnt: u16 = 3;
    let vectors_cnt: u16 = 0;
    let colors_cnt: u16 = 12; // 3 color keys x 4 keyframes each
    let mkeys_cnt: u16 = 0;
    let short_cnt: u16 = 3;
    let wide_cnt: u16 = 0;

    let mut buf = Vec::new();
    // 28-byte bank header (version=4)
    buf.extend_from_slice(&4u16.to_le_bytes());
    buf.extend_from_slice(&emitters_cnt.to_le_bytes());
    buf.extend_from_slice(&vectors_cnt.to_le_bytes());
    buf.extend_from_slice(&colors_cnt.to_le_bytes());
    buf.extend_from_slice(&mkeys_cnt.to_le_bytes());
    buf.extend_from_slice(&short_cnt.to_le_bytes());
    buf.extend_from_slice(&wide_cnt.to_le_bytes());
    buf.resize(28, 0);

    // 1. Emitters (3 x 112 bytes): all on sel=0, pos=0, rot=0, scl=[1,1,1], flags=0x6 (attached, inherit)
    for def_id in 0u16..3 {
        let mut row = [0u8; 112];
        // scale at 48..60 = [1.0, 1.0, 1.0]
        for k in 0..3 {
            row[48 + k * 4..52 + k * 4].copy_from_slice(&1.0f32.to_le_bytes());
        }
        row[76..78].copy_from_slice(&def_id.to_le_bytes()); // def_id
        row[78..80].copy_from_slice(&0u16.to_le_bytes());   // delay = 0
        row[80..82].copy_from_slice(&0u16.to_le_bytes());   // sel = 0
        row[84..88].copy_from_slice(&0x0006u32.to_le_bytes()); // flags (short def, live attach)
        row[88..90].copy_from_slice(&1u16.to_le_bytes());   // count = 1
        row[92..96].copy_from_slice(&1.0f32.to_le_bytes()); // rate = 1.0
        buf.extend_from_slice(&row);
    }

    // 2. Vectors (0)

    // 3. Colors (12 x 16 bytes): smooth 96-frame breathing envelope (overlap=48 -> seamless!)
    // ck=1 (m1 main sharp rays): bright icy sky-blue
    // ck=2 (m2 secondary cross rays): crisp cyan-blue
    // ck=3 (m3 soft mist halo): subtle translucent glacial cyan
    let palettes: &[(u8, &[(u32, [u8; 4])])] = &[
        (
            1,
            &[
                (0, [105, 198, 255, 0]),
                (18, [132, 218, 255, 165]),
                (76, [120, 210, 255, 152]),
                (96, [95, 190, 255, 0]),
            ],
        ),
        (
            2,
            &[
                (0, [85, 182, 255, 0]),
                (20, [110, 202, 255, 128]),
                (76, [98, 194, 255, 118]),
                (96, [75, 175, 255, 0]),
            ],
        ),
        (
            3,
            &[
                (0, [48, 155, 250, 0]),
                (22, [64, 178, 255, 68]),
                (74, [56, 168, 252, 60]),
                (96, [40, 145, 245, 0]),
            ],
        ),
    ];
    for &(ck, keys) in palettes {
        for &(t, rgba) in keys {
            let mut k = [0u8; 16];
            k[0..4].copy_from_slice(&t.to_le_bytes());
            k[6] = ck;
            k[8..12].copy_from_slice(&rgba);
            buf.extend_from_slice(&k);
        }
    }

    // 4. Mesh keys (0)

    // 5. Short defs (3 x 56 bytes):
    //   id=0 -> mesh=1, life=96, blend=1(Add), uv_mode=2(U scroll), uv_p1=+110, ck=1
    //   id=1 -> mesh=2, life=96, blend=1(Add), uv_mode=2(U scroll), uv_p1=-140, ck=2
    //   id=2 -> mesh=3, life=96, blend=1(Add), uv_mode=2(U scroll), uv_p1=+180, ck=3
    let defs: &[(u16, u16, i32, u16)] = &[
        (0, 1, 110, 1),
        (1, 2, -140, 2),
        (2, 3, 180, 3),
    ];
    for &(id, mesh, period, ck) in defs {
        let mut d = [0u8; 56];
        d[0..4].copy_from_slice(&0u32.to_le_bytes()); // flags = 0 -> Facing::World!
        d[4..6].copy_from_slice(&id.to_le_bytes());
        d[6..8].copy_from_slice(&0u16.to_le_bytes()); // source_bank = 0
        d[8..10].copy_from_slice(&mesh.to_le_bytes());
        d[10..12].copy_from_slice(&0u16.to_le_bytes()); // mkey = 0
        d[12..14].copy_from_slice(&96u16.to_le_bytes()); // life = 96 frames
        d[21] = 1; // blend = 1 (Additive)
        d[22] = 2; // uv_mode = 2 (continuous U scroll!)
        d[24..28].copy_from_slice(&period.to_le_bytes()); // U scroll period
        d[28..32].copy_from_slice(&0i32.to_le_bytes());
        d[32..34].copy_from_slice(&ck.to_le_bytes()); // color key
        d[34..36].copy_from_slice(&0u16.to_le_bytes()); // depth test on
        buf.extend_from_slice(&d);
    }

    buf
}

fn patch_pel_inherit_joint_rotation(pel: &mut [u8]) -> Result<usize> {
    anyhow::ensure!(pel.starts_with(b"PEL\0\x0f\0\0\0"), "unexpected PEL header");
    let mut pos = 8usize;
    let mut patched = 0usize;
    for _group in 0..3 {
        let count = u32::from_le_bytes(pel[pos..pos + 4].try_into()?);
        pos += 4;
        for _ in 0..count {
            let name_len = usize::from(pel[pos]);
            pos += 1 + name_len;
            let script_len = usize::from(pel[pos]);
            pos += 1 + script_len;
            pel[pos + 56] = 0; // live 3D joint rotation
            pos += 160;
            patched += 1;
        }
    }
    Ok(patched)
}

fn main() -> Result<()> {
    let gu_w00_arc = Path::new(r"D:\MHGU\data\romfs\nativeNX\arc\player\quest\w00.arc");
    let out_dir = Path::new(r"D:\MHGU\wh133_blue_aura_devkit\compiled_mhgu_aura");
    fs::create_dir_all(out_dir)?;

    let namespace = "frontier_wh133";

    let gu_bytes = fs::read(gu_w00_arc)?;
    let weapon_entries = arc::entries(&gu_bytes)?;
    let proof = particle_proof(&weapon_entries)?;
    let mrl_tpl = weapon_entries
        .iter()
        .find(|e| e.kind == arc::MATERIAL && e.name == r"effect\base\cm153_000")
        .context("missing GU effect material effect\\base\\cm153_000")?
        .unpack()?;

    // 1. Build 3 custom icy-blue feather-ray textures (256x256 RGBA8)
    let rgba1 = gen_feather_ray_rgba(13301, 26, 0);
    let rgba2 = gen_feather_ray_rgba(13302, 34, 1);
    let rgba3 = gen_feather_ray_rgba(13303, 14, 2);

    // 2. Build 3 custom 3D multi-plane double-sided blade-edge feather meshes (m1, m2, m3)
    // m1: Primary Twin Lower-Blade Feather Curtains (emerging cleanly from outer silver serrated teeth)
    let (mesh1, col1) = build_blade_ray_mesh(&[
        RibbonSpec {
            side: 1.0,
            x_scale: 0.94,
            y_root_bias: 2.0,
            out_x_ratio: 0.34,
            out_y_ratio: 0.94,
            len_scale: 0.95,
            u_repeat: 2.3,
            u_offset: 0.0,
            alpha_scale: 0.78,
        },
        RibbonSpec {
            side: -1.0,
            x_scale: 0.94,
            y_root_bias: 2.0,
            out_x_ratio: 0.34,
            out_y_ratio: 0.94,
            len_scale: 0.95,
            u_repeat: 2.3,
            u_offset: 0.43,
            alpha_scale: 0.78,
        },
    ]);

    // m2: Volumetric Interleaved Cross-Fan Curtains (center + wider outer flare ±46 deg)
    let (mesh2, col2) = build_blade_ray_mesh(&[
        RibbonSpec {
            side: 0.0,
            x_scale: 0.0,
            y_root_bias: 1.0,
            out_x_ratio: 0.0,
            out_y_ratio: 1.0,
            len_scale: 1.06,
            u_repeat: 2.7,
            u_offset: 0.19,
            alpha_scale: 0.66,
        },
        RibbonSpec {
            side: 1.0,
            x_scale: 1.0,
            y_root_bias: 0.0,
            out_x_ratio: 0.66,
            out_y_ratio: 0.75,
            len_scale: 0.88,
            u_repeat: 2.5,
            u_offset: 0.61,
            alpha_scale: 0.58,
        },
        RibbonSpec {
            side: -1.0,
            x_scale: 1.0,
            y_root_bias: 0.0,
            out_x_ratio: 0.66,
            out_y_ratio: 0.75,
            len_scale: 0.88,
            u_repeat: 2.5,
            u_offset: 0.87,
            alpha_scale: 0.58,
        },
    ]);

    // m3: Soft Translucent Glacial Cyan Mist Halo wrapping outer feather tips
    let (mesh3, col3) = build_blade_ray_mesh(&[
        RibbonSpec {
            side: 1.0,
            x_scale: 0.90,
            y_root_bias: 4.0,
            out_x_ratio: 0.44,
            out_y_ratio: 0.90,
            len_scale: 1.12,
            u_repeat: 1.5,
            u_offset: 0.11,
            alpha_scale: 0.45,
        },
        RibbonSpec {
            side: -1.0,
            x_scale: 0.90,
            y_root_bias: 4.0,
            out_x_ratio: 0.44,
            out_y_ratio: 0.90,
            len_scale: 1.12,
            u_repeat: 1.5,
            u_offset: 0.57,
            alpha_scale: 0.45,
        },
    ]);

    let mut mesh_assets: Vec<Asset> = Vec::new();
    for (id, rgba, mesh, col) in [
        (1usize, &rgba1, &mesh1, &col1),
        (2usize, &rgba2, &mesh2, &col2),
        (3usize, &rgba3, &mesh3, &col3),
    ] {
        let tex_path = format!(r"effect\{namespace}\t{id}");
        let mod_path = format!(r"effect\{namespace}\m{id}");
        let mat_name = format!("mat_{id}");
        mesh_assets.push(Asset {
            name: tex_path.clone(),
            kind: arc::TEXTURE,
            data: tex::rgba8_unmipped(256, 256, rgba)?,
        });
        mesh_assets.push(Asset {
            name: mod_path.clone(),
            kind: arc::MATERIAL,
            data: mrl::effect_set(&mrl_tpl, &[mat_name.clone()], &[tex_path], true)?,
        });
        mesh_assets.push(Asset {
            name: mod_path,
            kind: arc::MODEL,
            data: mhgu_resource::model::static_colored(mesh, &[mat_name], Some(col))?,
        });
    }

    // 3. Compile EFL + PEL via native::Compiler using synthetic Frontier bank
    let synth_bank = build_synthetic_frontier_bank();
    let mut playback = native::Compiler::new(&weapon_entries, proof, namespace)?;
    playback.configured_bank(
        &synth_bank,
        4099,
        0,
        native::BankOptions {
            native_delay: false,
            absolute_ground: false,
            ceiling_mesh_keys: false,
            stepped_uv_keys: false,
            isolated_uv_tiles: false,
            native_depth_test: false,
            repeat_interval: Some(48), // 96-frame life, 48-frame overlap -> seamless shimmer!
        },
    )?;

    let (mut aura_effects, routes) = playback.finish();
    for asset in &mut aura_effects {
        if asset.kind == 0x5a525c16 {
            let n = patch_pel_inherit_joint_rotation(&mut asset.data)?;
            println!("Patched PEL {} ({n} rows -> proof[56]=0)", asset.name);
        }
    }

    let mut standalone: Vec<Asset> = Vec::new();
    standalone.extend(mesh_assets);
    standalone.extend(aura_effects);

    let encoded = arc::encode(&standalone)?;
    let out_arc = out_dir.join("wh133_blue_aura.arc");
    fs::write(&out_arc, &encoded)?;
    fs::write(out_dir.join("routes.bin"), &routes)?;
    fs::write(
        out_dir.join("routes_summary.txt"),
        "route[0] Trag Vulcan Kai Lower-Blade Radiating Icy-Blue Feather Rays -> selectors: [0, 1, 2]\n  0 = m1 主双刃放射羽光\n  1 = m2 3D交错立体羽光\n  2 = m3 淡青柔雾外晕\n",
    )?;

    // Save raw RGBA previews so Python can write PNGs for visual inspection
    let prev_dir = Path::new(r"C:\Users\Administrator\.gemini\antigravity\brain\c28fa5a6-9c55-449b-8304-a3c0e2d8f3a8\scratch\wh133_custom_vfx");
    fs::create_dir_all(prev_dir)?;
    fs::write(prev_dir.join("final_t1.rgba"), &rgba1)?;
    fs::write(prev_dir.join("final_t2.rgba"), &rgba2)?;
    fs::write(prev_dir.join("final_t3.rgba"), &rgba3)?;

    // Strict integrity verification
    let verified = arc::entries(&encoded)?;
    assert_eq!(verified.len(), standalone.len());
    for (idx, e) in verified.iter().enumerate() {
        let u = e.unpack()?;
        assert_eq!(u, standalone[idx].data);
        if let Some(rest) = e.name.strip_prefix(r"effect\frontier_") {
            let n = rest
                .bytes()
                .take_while(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                .count();
            assert!(n > 0 && rest.as_bytes().get(n) == Some(&b'\\'));
        }
    }
    println!(
        "VERIFIED: {} ({} entries, {} bytes, routes={:?})",
        out_arc.display(),
        verified.len(),
        encoded.len(),
        routes
    );
    Ok(())
}
