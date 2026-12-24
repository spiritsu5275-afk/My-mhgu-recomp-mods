//! Packs MHRise Sunbreak Master Utsushi (倪泰教官) Follower model (`m/pl604` + `npc103_00_face`)
//! and Zinogre Charge Blade (`C_Axe079`, 真・王牙盾斧【轰天】) into native MHGU Switch `.arc`
//! archives (`arc\rasta\utsushi\{helm,body,arm,wst,leg,w14}.arc`) and registers them in
//! `0-mhgu-sdk` JSON equipment tables (`armor/legend_rasta.json` ID 30016 + `weapon/w14/legend_rasta.json` ID 252).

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
const STAGE_MANIFEST: &str = r"D:\MHGU\mhrise_extract\utsushi_follower\mhgu_stage\manifest.json";

#[derive(Deserialize)]
struct Manifest {
    parts: BTreeMap<String, PartMeta>,
}

#[derive(Deserialize)]
struct PartMeta {
    part: String,
    mesh_bin: String,
    materials: Vec<MatMeta>,
}

#[derive(Deserialize)]
struct MatMeta {
    name: String,
    tex_key: String,
    rgba_file: String,
    width: u32,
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

            // Accumulate MikkTSpace-style vertex tangents/bitangents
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

fn build_charge_blade_arc(
    main_meta: &PartMeta,
    sub_meta: &PartMeta,
    main_skel: &GuSkeleton,
    sub_skel: &GuSkeleton,
    mrl_template: &[u8],
    base_key: &str,
) -> Result<Vec<u8>> {
    let main_group = load_staged_mesh(&main_meta.mesh_bin, main_skel)?;
    let sub_group = load_staged_mesh(&sub_meta.mesh_bin, sub_skel)?;

    let mut assets = Vec::new();
    let mut tex_paths = Vec::new();
    let mut by_tex_bytes: BTreeMap<Vec<u8>, usize> = BTreeMap::new();

    let mut register_tex = |tag: &str, rgba_file: &str| -> Result<usize> {
        let (w, h, rgba) = load_rgba_tex(rgba_file)?;
        if let Some(&existing) = by_tex_bytes.get(&rgba) {
            return Ok(existing);
        }
        let tpath = format!("{base_key}\\{tag}");
        let idx = tex_paths.len();
        assets.push(Asset {
            name: tpath.clone(),
            kind: arc::TEXTURE,
            data: tex::rgba8(w, h, &rgba)?,
        });
        tex_paths.push(tpath);
        by_tex_bytes.insert(rgba, idx);
        Ok(idx)
    };

    let mut main_mats = Vec::new();
    let mut main_mnames = Vec::new();
    for (mi, m) in main_meta.materials.iter().enumerate() {
        let tidx = register_tex(&format!("T{mi:02}"), &m.rgba_file)?;
        main_mnames.push(m.name.clone());
        main_mats.push(mrl::Material {
            name: m.name.clone(),
            albedo: tidx,
            cutout: m.cutout,
        });
    }
    let mut sub_mats = Vec::new();
    let mut sub_mnames = Vec::new();
    for (mi, m) in sub_meta.materials.iter().enumerate() {
        let tidx = register_tex(&format!("S{mi:02}"), &m.rgba_file)?;
        sub_mnames.push(m.name.clone());
        sub_mats.push(mrl::Material {
            name: m.name.clone(),
            albedo: tidx,
            cutout: m.cutout,
        });
    }
    let spec_idx = tex_paths.len();
    let spec_path = format!("{base_key}\\SP");
    tex_paths.push(spec_path.clone());
    assets.push(Asset {
        name: spec_path,
        kind: arc::TEXTURE,
        data: tex::rgba8(4, 4, &[24u8, 24, 24, 255].repeat(16))?,
    });
    let mut main_mrl = mrl::encode(mrl_template, &tex_paths, &main_mats, spec_idx)?;
    mrl::show_backfaces(&mut main_mrl)?;
    let mut sub_mrl = mrl::encode(mrl_template, &tex_paths, &sub_mats, spec_idx)?;
    mrl::show_backfaces(&mut sub_mrl)?;

    let main_key = format!("{base_key}\\main");
    let sub_key = format!("{base_key}\\sub");

    assets.push(Asset {
        name: main_key.clone(),
        kind: arc::MATERIAL,
        data: main_mrl,
    });
    assets.push(Asset {
        name: main_key,
        kind: arc::MODEL,
        data: model::encode_with_ids(&main_skel.bones, &[main_group], &main_mnames, &main_skel.tags)?,
    });
    assets.push(Asset {
        name: sub_key.clone(),
        kind: arc::MATERIAL,
        data: sub_mrl,
    });
    assets.push(Asset {
        name: sub_key,
        kind: arc::MODEL,
        data: model::encode_with_ids(&sub_skel.bones, &[sub_group], &sub_mnames, &sub_skel.tags)?,
    });

    arc::encode(&assets)
}

fn armor_levels_json() -> Value {
    let defs = [40, 52, 66, 80, 96, 112, 128, 144, 156, 168];
    Value::Array(defs.iter().map(|&d| json!({ "defense": d })).collect())
}

fn cb_levels_json() -> Value {
    let atks = [110, 140, 170, 200, 230, 260, 290, 320, 345, 370, 395, 420];
    let elem_base = 34usize;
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
    let cb_main_skel = load_gu_skeleton(&romfs.join("arc/weapon/w14/001.arc"), 0)?;
    let cb_sub_skel = load_gu_skeleton(&romfs.join("arc/weapon/w14/001.arc"), 1)?;

    let mrl_src = fs::read(romfs.join("arc/weapon/w00/005.arc"))?;
    let mrl_template = arc::entries(&mrl_src)?
        .into_iter()
        .find(|e| e.kind == arc::MATERIAL && e.name == r"weapon\w00\two005\two005")
        .context("missing MRL template")?
        .unpack()?;

    let arc_dir = out.join("arc").join("rasta").join("utsushi");
    fs::create_dir_all(&arc_dir)?;

    for part in ["helm", "body", "arm", "wst", "leg"] {
        let meta = &manifest.parts[part];
        let key = format!("rasta\\utsushi\\{part}");
        let bytes = build_armor_arc(meta, &gu_m, &mrl_template, &key)?;
        let dst = arc_dir.join(format!("{part}.arc"));
        fs::write(&dst, &bytes)?;
        println!("Wrote {} ({} B)", dst.display(), bytes.len());
    }

    let w14_bytes = build_charge_blade_arc(
        &manifest.parts["w14_main"],
        &manifest.parts["w14_sub"],
        &cb_main_skel,
        &cb_sub_skel,
        &mrl_template,
        r"rasta\utsushi\w14",
    )?;
    let w14_dst = arc_dir.join("w14.arc");
    fs::write(&w14_dst, &w14_bytes)?;
    println!("Wrote {} ({} B)", w14_dst.display(), w14_bytes.len());

    // Update armor/legend_rasta.json (idempotently replace/append ID 30016)
    let armor_json_path = out.join(r"table\equipment\armor\legend_rasta.json");
    let mut armor_doc: Value = serde_json::from_str(&fs::read_to_string(&armor_json_path)?)?;
    let eqs = armor_doc["equipments"]
        .as_array_mut()
        .context("equipments array")?;
    eqs.retain(|e| e["id"].as_u64() != Some(30016));

    let part_defs = [
        (0u32, "helm", "倪泰・面具头饰", "倪泰・面具頭飾", "Utsushi Mask & Hair"),
        (1u32, "body", "倪泰・教官装束", "倪泰・教官裝束", "Utsushi Chest"),
        (2u32, "arm",  "倪泰・雷狼护臂", "倪泰・雷狼護臂", "Utsushi Braces"),
        (3u32, "wst",  "倪泰・面具腰带", "倪泰・面具腰帶", "Utsushi Tassets"),
        (4u32, "leg",  "倪泰・忍具足",   "倪泰・忍具足",   "Utsushi Greaves"),
    ];
    for (part_id, slug, cn_s, cn_t, en_n) in part_defs {
        eqs.push(json!({
            "id": 30016,
            "sort_id": 30016,
            "model_id": 30016,
            "part": part_id,
            "rarity": 10,
            "price": 15000,
            "slots": 2,
            "resistances": [0, 0, 4, -2, 0],
            "skills": [],
            "male_wearable": true,
            "female_wearable": true,
            "blade_wearable": true,
            "gunner_wearable": true,
            "name": { "chS": cn_s, "chT": cn_t, "eng": en_n },
            "details": {
                "chS": "炎火村教官倪泰（盟友规格）专属装束。",
                "chT": "炎火村教官倪泰（盟友規格）專屬裝束。",
                "eng": "Signature Kamura Master Utsushi Follower armor."
            },
            "archive": {
                "male": format!("arc\\rasta\\utsushi\\{slug}"),
                "female": format!("arc\\rasta\\utsushi\\{slug}")
            },
            "model": {
                "male": format!("rasta\\utsushi\\{slug}"),
                "female": format!("rasta\\utsushi\\{slug}")
            },
            "levels": armor_levels_json()
        }));
    }
    fs::write(&armor_json_path, serde_json::to_string_pretty(&armor_doc)?)?;
    println!("Updated {}", armor_json_path.display());

    // Write weapon/w14/legend_rasta.json (ID 252, model_id 30016, Zinogre CB 真・王牙盾斧【轰天】)
    let w14_dir = out.join(r"table\equipment\weapon\w14");
    fs::create_dir_all(&w14_dir)?;
    let w14_json_path = w14_dir.join("legend_rasta.json");
    let w14_doc = json!({
        "equipments": [
            {
                "id": 252,
                "sort_id": 30016,
                "model_id": 30016,
                "sound_request": 18,
                "sound_material": 1,
                "limit_level": 0,
                "rarity": 10,
                "price": 45000,
                "price_change_level": 0,
                "element": 3,
                "element2": 0,
                "name": {
                    "chS": "真・王牙盾斧【轰天】",
                    "chT": "真・王牙盾斧【轟天】",
                    "eng": "Oppressor's Thunderclap"
                },
                "details": {
                    "chS": "倪泰教官所携的雷狼龙盾斧。寄宿着雷霆之威，剑斧合一斩断一切。",
                    "chT": "倪泰教官所攜的雷狼龍盾斧。寄宿著雷霆之威，劍斧合一斬斷一切。",
                    "eng": "Zinogre Charge Blade wielded by Master Utsushi, pulsing with thunder."
                },
                "final_name": {
                    "chS": "真・王牙盾斧【轰天】",
                    "chT": "真・王牙盾斧【轟天】",
                    "eng": "Oppressor's Thunderclap"
                },
                "final_details": {
                    "chS": "倪泰教官所携的雷狼龙盾斧。寄宿着雷霆之威，剑斧合一斩断一切。",
                    "chT": "倪泰教官所攜的雷狼龍盾斧。寄宿著雷霆之威，劍斧合一斬斷一切。",
                    "eng": "Zinogre Charge Blade wielded by Master Utsushi, pulsing with thunder."
                },
                "limit_name": {
                    "chS": "真・王牙盾斧【轰天】",
                    "chT": "真・王牙盾斧【轟天】",
                    "eng": "Oppressor's Thunderclap"
                },
                "limit_details": {
                    "chS": "倪泰教官所携的雷狼龙盾斧。寄宿着雷霆之威，剑斧合一斩断一切。",
                    "chT": "倪泰教官所攜的雷狼龍盾斧。寄宿著雷霆之威，劍斧合一斬斷一切。",
                    "eng": "Zinogre Charge Blade wielded by Master Utsushi, pulsing with thunder."
                },
                "archive": "arc\\rasta\\utsushi\\w14",
                "model": "rasta\\utsushi\\w14\\main",
                "offhand_model": "rasta\\utsushi\\w14\\sub",
                "pwl": {
                    "gmk_mot_no": 1,
                    "disp_type": 0,
                    "carry_type": 0,
                    "sub_param": [0, 0, 0, 0]
                },
                "levels": cb_levels_json()
            }
        ]
    });
    fs::write(&w14_json_path, serde_json::to_string_pretty(&w14_doc)?)?;
    println!("Wrote {}", w14_json_path.display());

    Ok(())
}
