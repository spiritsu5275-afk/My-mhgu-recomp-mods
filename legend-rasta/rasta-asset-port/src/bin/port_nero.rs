//! Packs DMC4 Special Edition Standard Nero (`plmod_pl000.arc`: `pl000` + `pl000_01` + `pl000_02`
//! + `pl000_03`) into native MHGU Switch `.arc` archives (`arc\rasta\nero\{helm,body,arm,wst,leg}.arc`)
//! and registers Nero's armor (ID `30017`) in `table\equipment\armor\legend_rasta.json` plus Nero's
//! Hellblade Glavenus Insect Glaive (`w13`, ID `252`, `arc\weapon\w13\095` / `weapon\w13\rod095\rod095`)
//! in `table\equipment\weapon\w13\legend_rasta.json`.

use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec2, Vec3};
use mhgu_resource::{
    arc::{self, Asset},
    model::{self, Bone, MeshGroup, Vertex},
    mrl, tex,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const MHGU_ROMFS: &str = r"D:\MHGU\data\romfs\nativeNX";
const MOD_OUT: &str = r"D:\MHGU\mods\z-legend-rasta\romfs\nativeNX";
const STAGE_MANIFEST: &str = r"D:\MHGU\dmc4se_extract\nero\mhgu_stage\manifest.json";

#[derive(Deserialize)]
struct Manifest {
    parts: BTreeMap<String, PartMeta>,
}

#[derive(Deserialize)]
struct PartMeta {
    #[allow(dead_code)]
    part: String,
    mesh_bin: String,
    materials: Vec<MatMeta>,
}

#[derive(Deserialize)]
struct MatMeta {
    name: String,
    #[allow(dead_code)]
    tex_key: String,
    rgba_file: String,
    #[allow(dead_code)]
    width: u32,
    #[allow(dead_code)]
    height: u32,
    cutout: bool,
}

fn u16_le(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}
fn u32_le(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn f32_le(b: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

struct GuSkeleton {
    bones: Vec<Bone>,
    tags: Vec<u8>,
    idx_by_tag: BTreeMap<u8, usize>,
}

fn load_gu_skeleton(arc_path: &Path, sub_index: usize) -> Result<GuSkeleton> {
    let bytes = fs::read(arc_path).with_context(|| format!("read {}", arc_path.display()))?;
    let mods: Vec<_> = arc::entries(&bytes)?
        .into_iter()
        .filter(|e| e.kind == arc::MODEL)
        .collect();
    let m = mods
        .get(sub_index)
        .with_context(|| format!("missing MOD[{sub_index}] in {}", arc_path.display()))?
        .unpack()?;
    let n = u16_le(&m, 6) as usize;
    let start = u32_le(&m, 36) as usize;
    let mut bones: Vec<Bone> = Vec::with_capacity(n);
    let mut tags = Vec::with_capacity(n);
    let mut idx_by_tag = BTreeMap::new();
    for i in 0..n {
        let tag = m[start + 24 * i];
        let parent_raw = m[start + 24 * i + 1];
        let parent = (parent_raw != 255).then_some(parent_raw);
        let mat_off = start + 24 * n + 64 * i;
        let mut cols = [0f32; 16];
        for k in 0..16 {
            cols[k] = f32_le(&m, mat_off + k * 4);
        }
        let local = Mat4::from_cols_array(&cols);
        let world = parent.map_or(local, |p| bones[p as usize].world * local);
        idx_by_tag.insert(tag, i);
        bones.push(Bone {
            parent,
            local,
            world,
        });
        tags.push(tag);
    }
    Ok(GuSkeleton {
        bones,
        tags,
        idx_by_tag,
    })
}

fn load_staged_mesh(bin_path: &str, skel: &GuSkeleton) -> Result<MeshGroup> {
    let data = fs::read(bin_path).with_context(|| format!("read {bin_path}"))?;
    let nv = u32_le(&data, 0) as usize;
    let n_mats = u32_le(&data, 4) as usize;
    let mut off = 8usize;
    let mut vertices = Vec::with_capacity(nv);
    for _ in 0..nv {
        let pos = Vec3::new(
            f32_le(&data, off),
            f32_le(&data, off + 4),
            f32_le(&data, off + 8),
        );
        let norm = Vec3::new(
            f32_le(&data, off + 12),
            f32_le(&data, off + 16),
            f32_le(&data, off + 20),
        )
        .normalize_or_zero();
        let uv = Vec2::new(f32_le(&data, off + 24), f32_le(&data, off + 28));
        let mut bones = [0u8; 4];
        for k in 0..4 {
            let tag = data[off + 32 + k];
            let idx = *skel
                .idx_by_tag
                .get(&tag)
                .with_context(|| format!("missing GU bone tag {tag} in {bin_path}"))?;
            bones[k] = idx as u8;
        }
        let weights = [
            f32_le(&data, off + 36),
            f32_le(&data, off + 40),
            f32_le(&data, off + 44),
            f32_le(&data, off + 48),
        ];
        off += 52;
        vertices.push(Vertex {
            position: pos,
            normal: norm,
            uv,
            tangent: Vec3::ZERO,
            bitangent: Vec3::ZERO,
            bones,
            weights,
        });
    }

    let mut strips: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
    for _ in 0..n_mats {
        let midx = u32_le(&data, off);
        let n_tris = u32_le(&data, off + 4) as usize;
        off += 8;
        let entry = strips.entry(midx).or_default();
        for _ in 0..n_tris {
            let a = u32_le(&data, off) as usize;
            let b = u32_le(&data, off + 4) as usize;
            let c = u32_le(&data, off + 8) as usize;
            off += 12;
            if !entry.is_empty() {
                entry.push(u16::MAX);
            }
            entry.push(a as u16);
            entry.push(b as u16);
            entry.push(c as u16);

            let p0 = vertices[b].position - vertices[a].position;
            let p1 = vertices[c].position - vertices[a].position;
            let uv0 = vertices[b].uv - vertices[a].uv;
            let uv1 = vertices[c].uv - vertices[a].uv;
            let det = uv0.perp_dot(uv1);
            if det.abs() > 1e-10 {
                let t = (p0 * uv1.y - p1 * uv0.y) / det;
                let bt = (p1 * uv0.x - p0 * uv1.x) / det;
                for v in [a, b, c] {
                    vertices[v].tangent += t;
                    vertices[v].bitangent += bt;
                }
            }
        }
    }
    Ok(MeshGroup { vertices, strips })
}

fn load_rgba_tex(path: &str) -> Result<(u32, u32, Vec<u8>)> {
    let data = fs::read(path).with_context(|| format!("read {path}"))?;
    let w = u32_le(&data, 0);
    let h = u32_le(&data, 4);
    let rgba = data[8..].to_vec();
    ensure!(rgba.len() == (w * h * 4) as usize, "RGBA length mismatch {path}");
    Ok((w, h, rgba))
}

fn build_armor_arc(
    meta: &PartMeta,
    skel: &GuSkeleton,
    mrl_template: &[u8],
    model_key: &str,
) -> Result<Vec<u8>> {
    let group = load_staged_mesh(&meta.mesh_bin, skel)?;
    let mut assets = Vec::new();
    let mut tex_paths = Vec::new();
    let mut by_tex_bytes: BTreeMap<Vec<u8>, usize> = BTreeMap::new();
    let mut materials = Vec::new();
    let mut mat_names = Vec::new();

    for (mi, m) in meta.materials.iter().enumerate() {
        let (w, h, rgba) = load_rgba_tex(&m.rgba_file)?;
        let tidx = if let Some(&existing) = by_tex_bytes.get(&rgba) {
            existing
        } else {
            let tpath = format!("{model_key}_T{mi:02}");
            let idx = tex_paths.len();
            assets.push(Asset {
                name: tpath.clone(),
                kind: arc::TEXTURE,
                data: tex::rgba8(w, h, &rgba)?,
            });
            tex_paths.push(tpath);
            by_tex_bytes.insert(rgba, idx);
            idx
        };
        mat_names.push(m.name.clone());
        materials.push(mrl::Material {
            name: m.name.clone(),
            albedo: tidx,
            cutout: m.cutout,
        });
    }

    let spec_idx = tex_paths.len();
    let spec_path = format!("{model_key}_SP");
    tex_paths.push(spec_path.clone());
    assets.push(Asset {
        name: spec_path,
        kind: arc::TEXTURE,
        data: tex::rgba8(4, 4, &[14u8, 14, 14, 255].repeat(16))?,
    });

    let mut mrl_data = mrl::encode(mrl_template, &tex_paths, &materials, spec_idx)?;
    mrl::show_backfaces(&mut mrl_data)?;
    let mod_data = model::encode_with_ids(&skel.bones, &[group], &mat_names, &skel.tags)?;

    assets.push(Asset {
        name: model_key.to_string(),
        kind: arc::MATERIAL,
        data: mrl_data,
    });
    assets.push(Asset {
        name: model_key.to_string(),
        kind: arc::MODEL,
        data: mod_data,
    });

    arc::encode(&assets)
}

fn armor_levels_json() -> Value {
    let defs = [40, 52, 66, 80, 96, 112, 128, 144, 156, 168];
    Value::Array(defs.iter().map(|&d| json!({ "defense": d })).collect())
}

fn ig_levels_json() -> Value {
    // 12 progressive Legend Rasta tiers matching RASTA_ATKS in equip.rs
    let atks = [110, 140, 170, 200, 230, 260, 290, 320, 345, 370, 395, 420];
    let elem_base = 34usize; // Hellblade Blast scales smoothly from 20 -> 46
    let mut levels = Vec::new();
    for i in 0..atks.len() {
        let affinity = match i {
            0..=4 => 5,
            5..=7 => 10,
            8..=9 => 15,
            _ => 20,
        };
        let slots = if i >= 7 { 2 } else { 1 };
        let (sharp_type, sharp_lvl, sharp_bar): (u32, u32, [u32; 7]) = match i {
            0..=1 => (0, 4, [40, 80, 180, 450, 450, 450, 450]),
            2..=4 => (1, 6, [40, 80, 140, 240, 450, 450, 450]),
            5..=7 => (8, 8, [40, 80, 140, 210, 290, 450, 450]),
            _ => (8, 10, [40, 80, 130, 190, 260, 340, 450]),
        };
        levels.push(json!({
            "attack": atks[i],
            "defense": 0,
            "affinity": affinity,
            "slots": slots,
            "element_value": (elem_base * (60 + i * 7) / 100),
            "element_value2": 0,
            "sharpness_type": sharp_type,
            "sharpness_level": sharp_lvl,
            "sharpness": sharp_bar
        }));
    }
    Value::Array(levels)
}

fn main() -> Result<()> {
    let manifest: Manifest = serde_json::from_str(&fs::read_to_string(STAGE_MANIFEST)?)?;
    let romfs = Path::new(MHGU_ROMFS);
    let out = Path::new(MOD_OUT);

    let gu_m = load_gu_skeleton(&romfs.join("arc/player/com/m/001/body.arc"), 0)?;

    let mrl_src = fs::read(romfs.join("arc/weapon/w00/005.arc"))?;
    let mrl_template = arc::entries(&mrl_src)?
        .into_iter()
        .find(|e| e.kind == arc::MATERIAL && e.name == r"weapon\w00\two005\two005")
        .context("missing MRL template")?
        .unpack()?;

    let arc_dir = out.join("arc").join("rasta").join("nero");
    fs::create_dir_all(&arc_dir)?;

    for part in ["helm", "body", "arm", "wst", "leg"] {
        let meta = &manifest.parts[part];
        let key = format!("rasta\\nero\\{part}");
        let bytes = build_armor_arc(meta, &gu_m, &mrl_template, &key)?;
        let dst = arc_dir.join(format!("{part}.arc"));
        fs::write(&dst, &bytes)?;
        println!("Wrote {} ({} B)", dst.display(), bytes.len());
    }

    // Update armor/legend_rasta.json (idempotently replace/append ID 30017)
    let armor_json_path = out.join(r"table\equipment\armor\legend_rasta.json");
    let mut armor_doc: Value = serde_json::from_str(&fs::read_to_string(&armor_json_path)?)?;
    let eqs = armor_doc["equipments"]
        .as_array_mut()
        .context("equipments array")?;
    eqs.retain(|e| e["id"].as_u64() != Some(30017));

    let part_defs = [
        (0u32, "helm", "尼禄・银发面容",   "尼祿・銀髮面容",   "Nero Face & Hair"),
        (1u32, "body", "尼禄・魔剑教团风衣", "尼祿・魔劍教團風衣", "Nero Order Coat"),
        (2u32, "arm",  "尼禄・恶魔右腕",   "尼祿・惡魔右腕",   "Nero Devil Bringer"),
        (3u32, "wst",  "尼禄・风衣下摆",   "尼祿・風衣下擺",   "Nero Coat Skirt"),
        (4u32, "leg",  "尼禄・作战长靴",   "尼祿・作戰長靴",   "Nero Combat Boots"),
    ];
    for (part_id, slug, cn_s, cn_t, en_n) in part_defs {
        eqs.push(json!({
            "id": 30017,
            "sort_id": 30017,
            "model_id": 30017,
            "part": part_id,
            "rarity": 10,
            "price": 15000,
            "slots": 2,
            "resistances": [3, 0, 2, 0, 2],
            "skills": [],
            "male_wearable": true,
            "female_wearable": true,
            "blade_wearable": true,
            "gunner_wearable": true,
            "name": { "chS": cn_s, "chT": cn_t, "eng": en_n },
            "details": {
                "chS": "魔剑教团青年骑士尼禄（原版标准外观）专属装束。",
                "chT": "魔劍教團青年騎士尼祿（原版標準外觀）專屬裝束。",
                "eng": "Signature Order of the Sword attire of Nero with the Devil Bringer."
            },
            "archive": {
                "male": format!("arc\\rasta\\nero\\{slug}"),
                "female": format!("arc\\rasta\\nero\\{slug}")
            },
            "model": {
                "male": format!("rasta\\nero\\{slug}"),
                "female": format!("rasta\\nero\\{slug}")
            },
            "levels": armor_levels_json()
        }));
    }
    fs::write(&armor_json_path, serde_json::to_string_pretty(&armor_doc)?)?;
    println!("Updated {}", armor_json_path.display());

    // Write weapon/w13/legend_rasta.json (ID 252, model_id 30017, Hellblade Glavenus IG 烬灭旋棍 / Ashen Helldait)
    let w13_dir = out.join(r"table\equipment\weapon\w13");
    fs::create_dir_all(&w13_dir)?;
    let w13_json_path = w13_dir.join("legend_rasta.json");
    let w13_doc = json!({
        "equipments": [
            {
                "id": 252,
                "sort_id": 30017,
                "model_id": 30017,
                "sound_request": 6,
                "sound_material": 1,
                "limit_level": 0,
                "rarity": 10,
                "price": 45000,
                "price_change_level": 0,
                "element": 9,
                "element2": 1,
                "name": {
                    "chS": "烬灭旋棍",
                    "chT": "燼滅旋棍",
                    "eng": "Ashen Helldait"
                },
                "details": {
                    "chS": "尼禄所携的烬灭刃操虫棍。炽烈爆破与迅捷空战交织，斩碎一切邪魔。",
                    "chT": "尼祿所攜的燼滅刃操蟲棍。熾烈爆破與迅捷空戰交織，斬碎一切邪魔。",
                    "eng": "Hellblade Glavenus Insect Glaive wielded by Nero, blazing with Blast power."
                },
                "final_name": {
                    "chS": "烬灭旋棍",
                    "chT": "燼滅旋棍",
                    "eng": "Ashen Helldait"
                },
                "final_details": {
                    "chS": "尼禄所携的烬灭刃操虫棍。炽烈爆破与迅捷空战交织，斩碎一切邪魔。",
                    "chT": "尼祿所攜的燼滅刃操蟲棍。熾烈爆破與迅捷空戰交織，斬碎一切邪魔。",
                    "eng": "Hellblade Glavenus Insect Glaive wielded by Nero, blazing with Blast power."
                },
                "limit_name": {
                    "chS": "烬灭旋棍",
                    "chT": "燼滅旋棍",
                    "eng": "Ashen Helldait"
                },
                "limit_details": {
                    "chS": "尼禄所携的烬灭刃操虫棍。炽烈爆破与迅捷空战交织，斩碎一切邪魔。",
                    "chT": "尼祿所攜的燼滅刃操蟲棍。熾烈爆破與迅捷空戰交織，斬碎一切邪魔。",
                    "eng": "Hellblade Glavenus Insect Glaive wielded by Nero, blazing with Blast power."
                },
                "archive": "arc\\weapon\\w13\\095",
                "model": "weapon\\w13\\rod095\\rod095",
                "pwl": {
                    "gmk_mot_no": 4,
                    "disp_type": 3,
                    "carry_type": 0,
                    "sub_param": [2, 5, 0, 0]
                },
                "levels": ig_levels_json()
            }
        ]
    });
    fs::write(&w13_json_path, serde_json::to_string_pretty(&w13_doc)?)?;
    println!("Wrote {}", w13_json_path.display());

    Ok(())
}
