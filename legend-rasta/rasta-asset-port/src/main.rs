//! Complete MHF-Z Legend Rasta (传奇赖狩人) original 3D armor, signature weapon,
//! HD PC face, and hair-tinted headgear asset porter for MHGU (`z-legend-rasta`).
//!
//! Reads official Capcom Legend Rasta definitions directly from `D:\MHF-ZZ-Local\client\dat\mhfdat.bin`,
//! converts all 7 Legend Rastas' armor sets, faces, hairstyles/headgear, and signature weapons
//! into native MHGU Switch `.arc` (MOD/MRL/TEX) archives and `0-mhgu-sdk` JSON equipment tables.

use anyhow::{Context, Result, bail, ensure};
use glam::{Mat4, Vec2, Vec3};
use mhf_resource::{
    fmod::{Component, FaceGroup, Fmod, TriangleStrip},
    image::{self, Image},
    pac,
    rig::Rig,
};
use mhgu_resource::{
    arc::{self, Asset},
    model::{self, Bone, MeshGroup, Vertex},
    mrl, tex,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const MHFZ_DAT: &str = r"D:\MHF-ZZ-Local\client\dat";
const MHGU_ROMFS: &str = r"D:\MHGU\data\romfs\nativeNX";
const MOD_OUT: &str = r"D:\MHGU\mods\z-legend-rasta\romfs\nativeNX";

/// MHF-Z `editpl` FSKL joints `2..21` -> MHGU logical bone IDs (from `mhfz2mhgu/src/hunter.rs`).
const FZ_TO_GU_BONE: [u8; 19] = [
    0, 14, 15, 16, 17, 18, 19, 1, 2, 5, 6, 7, 8, 9, 10, 11, 12, 3, 4,
];

struct RastaSpec {
    slug: &'static str,
    cn_name: &'static str,
    en_name: &'static str,
    mhfdat_row: usize,
    is_ranged: bool,
    bare_hair_id: u16, // non-zero when mhfdat head armor model_id == 0 (uses {sex}00_head.abn)
    armor_id: u16,
    weapon_type: u8, // MHGU weapon type (0=GS,1=SnS,2=Ham,3=Lan,4=HBG,6=LBG,7=LS,8=SA,9=GL,10=Bow,11=DB,12=HH)
    weapon_id: u16,
    weapon_model_id: u16,
    has_offhand: bool,
    weapon_cn: &'static str,
    weapon_en: &'static str,
    sound_req: u32,
    sound_mat: u32,
    element: u32,
    element2: u32,
    element_val: u32,
}

const RASTAS: &[RastaSpec] = &[
    RastaSpec {
        slug: "flora",
        cn_name: "芙萝拉",
        en_name: "Flora",
        mhfdat_row: 1, // LR=1, Female, SnS (wf573)
        is_ranged: false,
        bare_hair_id: 0,
        armor_id: 30001,
        weapon_type: 1,
        weapon_id: 252,
        weapon_model_id: 30001,
        has_offhand: true,
        weapon_cn: "芙萝拉之剑",
        weapon_en: "Flora's Blade",
        sound_req: 46,
        sound_mat: 0,
        element: 3, // Thunder
        element2: 0,
        element_val: 24,
    },
    RastaSpec {
        slug: "edward",
        cn_name: "爱德华",
        en_name: "Edward",
        mhfdat_row: 25, // LR=9, Male, LS (we825)
        is_ranged: false,
        bare_hair_id: 0,
        armor_id: 30002,
        weapon_type: 7,
        weapon_id: 252,
        weapon_model_id: 30002,
        has_offhand: false,
        weapon_cn: "爱德华太刀",
        weapon_en: "Edward's Katana",
        sound_req: 41,
        sound_mat: 0,
        element: 4, // Ice
        element2: 0,
        element_val: 26,
    },
    RastaSpec {
        slug: "frau",
        cn_name: "芙劳",
        en_name: "Frau",
        mhfdat_row: 16, // LR=6, Female, DB (wf291)
        is_ranged: false,
        bare_hair_id: 0,
        armor_id: 30003,
        weapon_type: 11,
        weapon_id: 252,
        weapon_model_id: 30003,
        has_offhand: true,
        weapon_cn: "芙劳双剑",
        weapon_en: "Frau's Twin Blades",
        sound_req: 39,
        sound_mat: 1,
        element: 5, // Dragon
        element2: 0,
        element_val: 20,
    },
    RastaSpec {
        slug: "reira",
        cn_name: "蕾拉",
        en_name: "Reira",
        mhfdat_row: 22, // LR=8, Female, GS (wf081)
        is_ranged: false,
        bare_hair_id: 0,
        armor_id: 30004,
        weapon_type: 0,
        weapon_id: 252,
        weapon_model_id: 30004,
        has_offhand: false,
        weapon_cn: "蕾拉大剑",
        weapon_en: "Reira's Greatsword",
        sound_req: 34,
        sound_mat: 0,
        element: 1, // Fire
        element2: 0,
        element_val: 32,
    },
    RastaSpec {
        slug: "gineru",
        cn_name: "吉内鲁",
        en_name: "Gineru",
        mhfdat_row: 31, // LR=11, Male, Lance (wf292)
        is_ranged: false,
        bare_hair_id: 0,
        armor_id: 30005,
        weapon_type: 3,
        weapon_id: 252,
        weapon_model_id: 30005,
        has_offhand: true,
        weapon_cn: "吉内鲁长枪",
        weapon_en: "Gineru's Lance",
        sound_req: 34,
        sound_mat: 1,
        element: 2, // Water
        element2: 0,
        element_val: 28,
    },
    RastaSpec {
        slug: "chilka",
        cn_name: "奇尔卡",
        en_name: "Chilka",
        mhfdat_row: 28, // LR=10, Female, HH (wg832)
        is_ranged: false,
        bare_hair_id: 0,
        armor_id: 30006,
        weapon_type: 12,
        weapon_id: 252,
        weapon_model_id: 30006,
        has_offhand: false,
        weapon_cn: "奇尔卡狩猎笛",
        weapon_en: "Chilka's Horn",
        sound_req: 34,
        sound_mat: 1,
        element: 3, // Thunder
        element2: 0,
        element_val: 26,
    },
    RastaSpec {
        slug: "taizo",
        cn_name: "泰藏",
        en_name: "Taizo",
        mhfdat_row: 4, // LR=2, Male, Hammer (wg259)
        is_ranged: false,
        bare_hair_id: 0,
        armor_id: 30007,
        weapon_type: 2,
        weapon_id: 252,
        weapon_model_id: 30007,
        has_offhand: false,
        weapon_cn: "泰藏大锤",
        weapon_en: "Taizo's Hammer",
        sound_req: 34,
        sound_mat: 1,
        element: 1, // Fire
        element2: 0,
        element_val: 28,
    },
    // --- 7 Additional Official MHF-Z Legend Rastas ---
    RastaSpec {
        slug: "keith",
        cn_name: "基斯",
        en_name: "Keith",
        mhfdat_row: 19, // LR=7, Male, Gunlance (wf786)
        is_ranged: false,
        bare_hair_id: 0,
        armor_id: 30008,
        weapon_type: 9,
        weapon_id: 252,
        weapon_model_id: 30008,
        has_offhand: false, // template shield sld001 copied automatically for w09
        weapon_cn: "基斯铳枪",
        weapon_en: "Keith's Gunlance",
        sound_req: 27,
        sound_mat: 1,
        element: 1, // Fire
        element2: 0, // Normal shelling
        element_val: 30,
    },
    RastaSpec {
        slug: "chloe",
        cn_name: "克洛艾",
        en_name: "Chloe",
        mhfdat_row: 152, // LR=15, Female, Switch Axe (wk026)
        is_ranged: false,
        bare_hair_id: 0,
        armor_id: 30009,
        weapon_type: 8,
        weapon_id: 252,
        weapon_model_id: 30009,
        has_offhand: false,
        weapon_cn: "克洛艾斩击斧",
        weapon_en: "Chloe's Switch Axe",
        sound_req: 39,
        sound_mat: 1,
        element: 4, // Ice
        element2: 0, // Power Phial
        element_val: 28,
    },
    RastaSpec {
        slug: "tiala",
        cn_name: "蒂亚拉",
        en_name: "Tiala",
        mhfdat_row: 10, // LR=4, Female, Light Bowgun (wg899)
        is_ranged: true,
        bare_hair_id: 0,
        armor_id: 30010,
        weapon_type: 6,
        weapon_id: 252,
        weapon_model_id: 30010,
        has_offhand: false,
        weapon_cn: "蒂亚拉轻弩",
        weapon_en: "Tiala's Light Bowgun",
        sound_req: 27,
        sound_mat: 1,
        element: 0,
        element2: 0,
        element_val: 0,
    },
    RastaSpec {
        slug: "yuwel",
        cn_name: "尤维尔",
        en_name: "Yuwel",
        mhfdat_row: 13, // LR=5, Female, Heavy Bowgun (wg898)
        is_ranged: true,
        bare_hair_id: 23, // head_mod=0 -> f00_head.abn/f_head023.bin
        armor_id: 30011,
        weapon_type: 4,
        weapon_id: 252,
        weapon_model_id: 30011,
        has_offhand: false,
        weapon_cn: "尤维尔重弩",
        weapon_en: "Yuwel's Heavy Bowgun",
        sound_req: 54,
        sound_mat: 1,
        element: 0,
        element2: 0,
        element_val: 0,
    },
    RastaSpec {
        slug: "natasha",
        cn_name: "娜塔莎",
        en_name: "Natasha",
        mhfdat_row: 8, // LR=3, Female, Bow (wg895)
        is_ranged: true,
        bare_hair_id: 0,
        armor_id: 30012,
        weapon_type: 10,
        weapon_id: 252,
        weapon_model_id: 30012,
        has_offhand: false, // template arrow ya001 copied automatically for w10
        weapon_cn: "娜塔莎之弓",
        weapon_en: "Natasha's Bow",
        sound_req: 206,
        sound_mat: 1,
        element: 4, // Ice
        element2: 0,
        element_val: 26,
    },
    RastaSpec {
        slug: "leila",
        cn_name: "莱拉",
        en_name: "Leila",
        mhfdat_row: 137, // LR=12, Female, Tonfa (wi151, 2 roots -> Aerial DB carrier)
        is_ranged: false,
        bare_hair_id: 0,
        armor_id: 30013,
        weapon_type: 11,
        weapon_id: 253,
        weapon_model_id: 30013,
        has_offhand: true,
        weapon_cn: "莱拉穿龙棍",
        weapon_en: "Leila's Tonfas",
        sound_req: 39,
        sound_mat: 1,
        element: 5, // Dragon
        element2: 0,
        element_val: 24,
    },
    RastaSpec {
        slug: "graham",
        cn_name: "格拉汉姆",
        en_name: "Graham",
        mhfdat_row: 169, // LR=21, Male, Magnet Spike (wk566 -> Hammer carrier)
        is_ranged: false,
        bare_hair_id: 0,
        armor_id: 30014,
        weapon_type: 2,
        weapon_id: 253,
        weapon_model_id: 30014,
        has_offhand: false,
        weapon_cn: "格拉汉姆磁斩锤",
        weapon_en: "Graham's Magnet Spike",
        sound_req: 34,
        sound_mat: 1,
        element: 3, // Thunder
        element2: 0,
        element_val: 30,
    },
];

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
    world_pos_by_tag: BTreeMap<u8, Vec3>,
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
    let mut world_pos_by_tag = BTreeMap::new();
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
        let wp = world.w_axis.truncate();
        idx_by_tag.insert(tag, i);
        world_pos_by_tag.insert(tag, wp);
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
        world_pos_by_tag,
    })
}

struct FzRefRig {
    world_pos_by_gu_tag: BTreeMap<u8, Vec3>,
    local_pos_by_gu_tag: BTreeMap<u8, Vec3>,
    spine1_pos: Vec3,
}

fn load_fz_ref_rig(dat: &Path, sex: &str) -> Result<FzRefRig> {
    let p = pac::decode(fs::read(dat.join(format!("parts/{sex}00/{sex}_editpl.bin")))?)?;
    let rig = Rig::parse(&pac::member(&p, 1)?)?;
    ensure!(rig.joints.len() == 21, "expected 21 joints in {sex}_editpl.bin");
    let mut world_pos_by_gu_tag = BTreeMap::new();
    let mut local_pos_by_gu_tag = BTreeMap::new();
    for i in 0..19 {
        let tag = FZ_TO_GU_BONE[i];
        world_pos_by_gu_tag.insert(tag, rig.joints[i + 2].world.w_axis.truncate());
        local_pos_by_gu_tag.insert(tag, rig.joints[i + 2].pos);
    }
    let spine1_pos = world_pos_by_gu_tag[&2];
    Ok(FzRefRig {
        world_pos_by_gu_tag,
        local_pos_by_gu_tag,
        spine1_pos,
    })
}

fn load_fz_skins(dat: &Path, sex: &str) -> Result<Vec<Image>> {
    let raw = pac::decode(fs::read(dat.join(format!("parts/{sex}00/{sex}_skin.txb")))?)?;
    let mut out = Vec::new();
    for i in 0..4 {
        let img = image::decode(&pac::member(&raw, i)?)?;
        out.push(img);
    }
    Ok(out)
}

fn avg_rgb(img: &Image) -> [f32; 3] {
    let mut s = [0f64; 3];
    let mut n = 0u64;
    for c in img.rgba.chunks_exact(4) {
        if c[3] > 200 {
            s[0] += c[0] as f64;
            s[1] += c[1] as f64;
            s[2] += c[2] as f64;
            n += 1;
        }
    }
    if n == 0 {
        return [180.0, 120.0, 90.0];
    }
    [(s[0] / n as f64) as f32, (s[1] / n as f64) as f32, (s[2] / n as f64) as f32]
}

fn pick_matching_skin<'a>(face_img: &Image, t320_skin: u8, skins: &'a [Image]) -> (usize, &'a Image) {
    let f_rgb = avg_rgb(face_img);
    let luma = 0.3 * f_rgb[0] + 0.59 * f_rgb[1] + 0.11 * f_rgb[2];
    let idx = if luma < 78.0 {
        3 // Dark-skinned Legend Rastas (Chilka, Gineru)
    } else if luma < 105.0 && t320_skin >= 2 {
        2
    } else {
        (t320_skin as usize).min(1) // Fair-skinned (0 or 1 from table_320)
    };
    (idx, &skins[idx])
}

struct AbnCache {
    dat: PathBuf,
    files: BTreeMap<String, Vec<u8>>,
}

impl AbnCache {
    fn new(dat: &Path) -> Self {
        Self {
            dat: dat.to_path_buf(),
            files: BTreeMap::new(),
        }
    }
    fn read_member(&mut self, abn_name: &str, member: &str) -> Result<Vec<u8>> {
        if !self.files.contains_key(abn_name) {
            let p = self.dat.join("extend").join(abn_name);
            let bytes = fs::read(&p).with_context(|| format!("read {}", p.display()))?;
            self.files.insert(abn_name.to_string(), bytes);
        }
        let abn = &self.files[abn_name];
        let raw = pac::mha_member(abn, member)
            .with_context(|| format!("member {member} in {abn_name}"))?;
        pac::decode(raw.to_vec())
    }
}

fn armor_abn_and_member(sex: &str, part: &str, model_id: u16) -> (String, String) {
    let bank = model_id / 1000;
    let abn = format!("{sex}{bank:02}_{part}.abn");
    let mem = if model_id < 1000 {
        format!("{sex}_{part}{model_id:03}.bin")
    } else {
        format!("{sex}_{part}{model_id:04}.bin")
    };
    (abn, mem)
}

fn weapon_abn_and_member(model_id: u16) -> (String, String) {
    let prefixes = ["we", "wf", "wg", "wh", "wi", "wj", "wk", "wl"];
    let bank = (model_id / 1000) as usize;
    let idx = model_id % 1000;
    let pref = prefixes[bank];
    let abn = if idx < 500 {
        format!("{pref}000.abn")
    } else {
        format!("{pref}500.abn")
    };
    let mem = format!("{pref}{idx:03}.bin");
    (abn, mem)
}

fn decode_m2_images(m2: &[u8]) -> Result<Vec<Image>> {
    if m2.starts_with(b"\x89PNG") {
        return Ok(vec![image::decode(m2)?]);
    }
    let mut imgs = Vec::new();
    for idx in 0..32 {
        match pac::member(m2, idx) {
            Ok(sub) => imgs.push(image::decode(&sub)?),
            Err(_) => break,
        }
    }
    ensure!(!imgs.is_empty(), "no images in member[2]");
    Ok(imgs)
}

fn has_transparency(img: &Image) -> bool {
    img.rgba.chunks_exact(4).any(|p| p[3] < 250)
}

fn tint_hair_image(src: &Image, rgb: [u8; 3]) -> Image {
    let mut rgba = Vec::with_capacity(src.rgba.len());
    // Direct3D9 MODULATE2X-style tinting (~1.85x) so midtone grayscale hair (~135)
    // reaches the authentic MHF-Z hair RGB while preserving sheen highlights & shadows.
    let fr = (rgb[0] as f32 / 255.0) * 1.85;
    let fg = (rgb[1] as f32 / 255.0) * 1.85;
    let fb = (rgb[2] as f32 / 255.0) * 1.85;
    for c in src.rgba.chunks_exact(4) {
        let r = ((c[0] as f32) * fr).clamp(0.0, 255.0).round() as u8;
        let g = ((c[1] as f32) * fg).clamp(0.0, 255.0).round() as u8;
        let b = ((c[2] as f32) * fb).clamp(0.0, 255.0).round() as u8;
        rgba.extend_from_slice(&[r, g, b, c[3]]);
    }
    Image {
        width: src.width,
        height: src.height,
        rgba,
    }
}

/// Maps every joint of an MHF-Z armor part `Rig` to `(gu_logical_tag, fz_anchor_world_mat)`.
/// Uses UNROTATED cumulative translations for matching so A-posed armor parts (like Chilka's
/// `f_arm425.bin` with +-72° shoulder rotations) match their exact core bones AND un-rotate cleanly!
fn map_armor_rig_to_gu(
    part: &str,
    rig: &Rig,
    fz_ref: &FzRefRig,
) -> Result<Vec<(u8, Mat4)>> {
    let n = rig.joints.len();
    // Compute unrotated (pure translation) cumulative world position for each joint
    let mut unrot_pos = vec![Vec3::ZERO; n];
    for (i, j) in rig.joints.iter().enumerate() {
        unrot_pos[i] = j.parent.map_or(j.pos, |p| unrot_pos[p] + j.pos);
    }

    // Case 1: Full 21-joint hunter skeleton (e.g. leg parts)
    if n == 21 && (unrot_pos[3] - fz_ref.world_pos_by_gu_tag[&14]).length() < 2.0 {
        let mut out = Vec::with_capacity(21);
        for i in 0..21 {
            let tag = if i < 2 { 0 } else { FZ_TO_GU_BONE[i - 2] };
            out.push((tag, rig.joints[i].world));
        }
        return Ok(out);
    }

    // Detect Spine1-relative origin on `arm` parts (when `j[1]` is at (0,0,0) instead of (0,14.4,0))
    let y_shift = if part == "arm" {
        let max_y = unrot_pos.iter().map(|v| v.y).fold(f32::NEG_INFINITY, f32::max);
        if max_y < 28.0 {
            fz_ref.spine1_pos
        } else {
            Vec3::ZERO
        }
    } else {
        Vec3::ZERO
    };

    // Match each joint's shifted UNROTATED position to the nearest core bone in `fz_ref`
    let mut direct: Vec<Option<(u8, Mat4)>> = vec![None; n];
    for (i, j) in rig.joints.iter().enumerate() {
        let shifted = unrot_pos[i] + y_shift;
        let mut best_tag = None;
        let mut best_dist = 2.5f32;
        for (&tag, &ref_pos) in &fz_ref.world_pos_by_gu_tag {
            let d = (shifted - ref_pos).length();
            if d < best_dist {
                best_dist = d;
                best_tag = Some(tag);
            }
        }
        // Disambiguate (0,0,0): Pelvis(0) vs Spine(1)
        if best_tag == Some(0) && (part == "body" || part == "wst") && i >= 2 && j.parent == Some(1) {
            if unrot_pos[i].length() < 0.5 && y_shift == Vec3::ZERO {
                best_tag = Some(1); // Spine
            }
        }
        if let Some(tag) = best_tag {
            direct[i] = Some((tag, j.world));
        }
    }

    let _ = &fz_ref.local_pos_by_gu_tag;
    // Resolve unmatched physics/dangle joints by inheriting their nearest matched ancestor
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if let Some(m) = direct[i] {
            out.push(m);
            continue;
        }
        let mut cur = rig.joints[i].parent;
        let mut found = None;
        while let Some(p) = cur {
            if let Some(m) = direct[p] {
                found = Some(m);
                break;
            }
            cur = rig.joints[p].parent;
        }
        let fallback = found.unwrap_or_else(|| {
            let tag = match part {
                "hair" => 4,
                "arm" | "body" => 2,
                _ => 0,
            };
            (tag, rig.joints[0].world)
        });
        out.push(fallback);
    }
    Ok(out)
}

fn append_strip_with_tangents(indices: &mut Vec<u16>, strip: &TriangleStrip, vertices: &mut [Vertex]) {
    if !indices.is_empty() {
        indices.push(u16::MAX);
    }
    if strip.reversed() {
        indices.push(strip.indices[0] as u16);
    }
    indices.extend(strip.indices.iter().map(|&i| i as u16));
    for w in strip.indices.windows(3) {
        let [a, b, c] = [w[0] as usize, w[1] as usize, w[2] as usize];
        let p0 = vertices[b].position - vertices[a].position;
        let p1 = vertices[c].position - vertices[a].position;
        let uv0 = vertices[b].uv - vertices[a].uv;
        let uv1 = vertices[c].uv - vertices[a].uv;
        let det = uv0.perp_dot(uv1);
        if det != 0.0 {
            let t = (p0 * uv1.y - p1 * uv0.y) / det;
            let bt = (p1 * uv0.x - p0 * uv1.x) / det;
            for v in [a, b, c] {
                vertices[v].tangent += t;
                vertices[v].bitangent += bt;
            }
        }
    }
}

fn extract_armor_mesh_groups(
    fmod: &Fmod<'_>,
    rig: &Rig,
    joint_map: &[(u8, Mat4)],
    gu_skel: &GuSkeleton,
    mat_offset: u32,
) -> Result<Vec<MeshGroup>> {
    let mut groups = Vec::new();
    for (oi, o) in fmod.objects().enumerate() {
        o.validate_geometry()
            .with_context(|| format!("FMOD object {oi}"))?;
        let positions = &o.positions().context("missing positions")?.values;
        let normals = &o.normals().context("missing normals")?.values;
        let uvs = &o.uvs().context("missing UVs")?.values;
        let mut palette = None;
        let mut mats = None;
        let mut map = None;
        for c in &o.components {
            match c {
                Component::BoneMap(b) => palette = Some(&b.values),
                Component::MaterialList(b) => mats = Some(&b.values),
                Component::MaterialMap(b) => map = Some(&b.values),
                _ => {}
            }
        }
        let resolve_fz_joint = |local: u32| -> Result<usize> {
            let id = match palette {
                Some(table) => *table
                    .get(local as usize)
                    .with_context(|| format!("missing palette entry {local}"))?,
                None => local,
            };
            rig.by_id
                .get(&(id as u16))
                .copied()
                .with_context(|| format!("unknown FSKL id {id}"))
        };

        let skin = o.weights();
        let mut vertices = Vec::with_capacity(positions.len());
        for (i, &raw_p) in positions.iter().enumerate() {
            let p_fz = Vec3::from_array(raw_p);
            let mut raw_inf: Vec<(usize, f32)> = Vec::new();
            if let Some(w) = skin {
                for inf in &w.vertices[i].influences {
                    if inf.weight > 0.0 && inf.weight.is_finite() {
                        raw_inf.push((resolve_fz_joint(inf.bone_index)?, inf.weight));
                    }
                }
            }
            if raw_inf.is_empty() {
                raw_inf.push((resolve_fz_joint(0).unwrap_or(0), 1.0));
            }
            let total_w: f32 = raw_inf.iter().map(|x| x.1).sum();
            let mut gu_pos = Vec3::ZERO;
            let mut gu_norm = Vec3::ZERO;
            let n_fz = Vec3::from_array(normals[i]);
            let mut gu_weights: BTreeMap<u8, f32> = BTreeMap::new();
            for (fz_j, w) in raw_inf {
                let wn = w / total_w;
                let (gu_tag, fz_world_mat) = joint_map[fz_j];
                let gu_idx = *gu_skel
                    .idx_by_tag
                    .get(&gu_tag)
                    .with_context(|| format!("missing GU bone tag {gu_tag}"))?;
                let xform = gu_skel.bones[gu_idx].world * fz_world_mat.inverse();
                gu_pos += wn * xform.transform_point3(p_fz);
                gu_norm += wn * xform.transform_vector3(n_fz);
                *gu_weights.entry(gu_idx as u8).or_default() += wn;
            }
            let mut sorted: Vec<_> = gu_weights.into_iter().collect();
            sorted.sort_by(|a, b| b.1.total_cmp(&a.1));
            sorted.truncate(4);
            let wsum: f32 = sorted.iter().map(|x| x.1).sum();
            let mut bones = [sorted[0].0; 4];
            let mut weights = [0.0f32; 4];
            for (k, (b, w)) in sorted.into_iter().enumerate() {
                bones[k] = b;
                weights[k] = w / wsum;
            }
            let n = gu_norm.normalize_or_zero();
            let [u, v] = uvs[i];
            vertices.push(Vertex {
                position: gu_pos,
                normal: n,
                uv: Vec2::new(u, v), // TextureV::Source verified on MHF-Z armor/face/hair!
                tangent: Vec3::ZERO,
                bitangent: Vec3::ZERO,
                bones,
                weights,
            });
        }

        let faces = o.faces().context("missing faces")?;
        let mut strips: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
        let mut ordinal = 0usize;
        for g in &faces.groups {
            let FaceGroup::Strips(sg) = g else {
                bail!("unsupported face group");
            };
            for strip in &sg.strips {
                let slot = map.and_then(|t| t.get(ordinal).copied()).unwrap_or(0);
                let mat = mats
                    .and_then(|t| t.get(slot as usize).copied())
                    .unwrap_or(slot);
                ordinal += 1;
                if strip.indices.len() < 3 {
                    continue;
                }
                let entry = strips.entry(mat + mat_offset).or_default();
                append_strip_with_tangents(entry, strip, &mut vertices);
            }
        }
        if !strips.is_empty() {
            groups.push(MeshGroup { vertices, strips });
        }
    }
    Ok(groups)
}

/// Detects which materials in a head-armor FMOD sample pure grayscale hair pixels (`avgSat <= 1`).
fn detect_hair_materials(fmod: &Fmod<'_>, img: &Image) -> Vec<bool> {
    let mat_count = fmod.materials().count();
    let mut sat = vec![0u64; mat_count];
    let mut cnt = vec![0u64; mat_count];
    for o in fmod.objects() {
        let Some(uvs) = o.uvs() else { continue };
        let Some(faces) = o.faces() else { continue };
        let mut mat_map = None;
        let mut mat_list = None;
        for c in &o.components {
            match c {
                Component::MaterialMap(b) => mat_map = Some(&b.values),
                Component::MaterialList(b) => mat_list = Some(&b.values),
                _ => {}
            }
        }
        let mut ord = 0usize;
        for g in &faces.groups {
            if let FaceGroup::Strips(sg) = g {
                for s in &sg.strips {
                    let slot = mat_map.and_then(|t| t.get(ord).copied()).unwrap_or(0);
                    let m = mat_list
                        .and_then(|t| t.get(slot as usize).copied())
                        .unwrap_or(slot) as usize;
                    ord += 1;
                    if m < mat_count {
                        for &idx in &s.indices {
                            let [u, v] = uvs.values[idx as usize];
                            let x = ((u.rem_euclid(1.0) * img.width as f32) as usize)
                                .min(img.width as usize - 1);
                            let y = ((v.rem_euclid(1.0) * img.height as f32) as usize)
                                .min(img.height as usize - 1);
                            let off = (y * img.width as usize + x) * 4;
                            let px = &img.rgba[off..off + 4];
                            let mx = px[0].max(px[1]).max(px[2]);
                            let mn = px[0].min(px[1]).min(px[2]);
                            sat[m] += (mx - mn) as u64;
                            cnt[m] += 1;
                        }
                    }
                }
            }
        }
    }
    (0..mat_count)
        .map(|m| cnt[m] >= 10 && (sat[m] / cnt[m]) <= 1)
        .collect()
}

fn build_armor_part_arc(
    abn_cache: &mut AbnCache,
    sex: &str,
    part: &str, // "body", "arm", "wst", "leg"
    model_id: u16,
    fz_ref: &FzRefRig,
    gu_skel: &GuSkeleton,
    skin_img: &Image,
    mrl_template: &[u8],
    model_key: &str, // e.g. "rasta\\flora\\body"
) -> Result<(Vec<u8>, usize, Vec3, Vec3)> {
    let (abn, mem) = armor_abn_and_member(sex, part, model_id);
    let p = abn_cache.read_member(&abn, &mem)?;
    let m0 = pac::member(&p, 0)?;
    let m1 = pac::member(&p, 1)?;
    let m2 = pac::member(&p, 2)?;
    let fmod = Fmod::parse(&m0)?;
    let rig = Rig::parse(&m1)?;
    let imgs = decode_m2_images(&m2)?;

    let joint_map = map_armor_rig_to_gu(part, &rig, fz_ref)?;
    let groups = extract_armor_mesh_groups(&fmod, &rig, &joint_map, gu_skel, 0)?;
    ensure!(!groups.is_empty(), "empty armor mesh {abn}/{mem}");

    let textures: Vec<_> = fmod.textures().collect();
    let mut assets = Vec::new();
    let mut tex_paths = Vec::new();
    let mut by_img_slot: BTreeMap<u32, (usize, bool)> = BTreeMap::new();
    let mut materials = Vec::new();
    let mut mat_names = Vec::new();

    for (mi, mat) in fmod.materials().enumerate() {
        let ordinal = mat.texture_indices.first().copied().unwrap_or(0);
        let binding = textures.get(ordinal as usize);
        let img_id = binding.map(|b| b.image_id).unwrap_or(0);
        let (tex_idx, cutout) = if let Some(&rec) = by_img_slot.get(&img_id) {
            rec
        } else {
            let img: &Image = if (img_id as usize) < imgs.len() {
                &imgs[img_id as usize]
            } else {
                // image_id >= embedded count (typically 1, 64x64) -> Hunter skin texture!
                skin_img
            };
            let cutout = has_transparency(img);
            let path = format!("{model_key}_T{img_id:02}");
            let idx = tex_paths.len();
            assets.push(Asset {
                name: path.clone(),
                kind: arc::TEXTURE,
                data: tex::rgba8(img.width, img.height, &img.rgba)?,
            });
            tex_paths.push(path);
            by_img_slot.insert(img_id, (idx, cutout));
            (idx, cutout)
        };
        let mname = format!("rasta_m{mi:02}");
        mat_names.push(mname.clone());
        materials.push(mrl::Material {
            name: mname,
            albedo: tex_idx,
            cutout,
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
    let mod_data = model::encode_with_ids(&gu_skel.bones, &groups, &mat_names, &gu_skel.tags)?;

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

    let (vcount, vmin, vmax) = mesh_stats(&groups);
    Ok((arc::encode(&assets)?, vcount, vmin, vmax))
}

/// Builds combined `helm.arc` containing BOTH:
///   1) MHF-Z HD PC Face (`pc_{sex}_face{face_id:03}.bin`, skinned to Head tag 4)
///   2) MHF-Z Headgear + Hairstyle (`{sex}_hair{head_mod:03}.bin`, with grayscale hair tinted by official hair RGB!)
fn build_combined_helm_arc(
    abn_cache: &mut AbnCache,
    sex: &str,
    face_id: u8,
    head_mod: u16,
    bare_hair_id: u16,
    hair_rgb: [u8; 3],
    fz_ref: &FzRefRig,
    gu_skel: &GuSkeleton,
    skin_img: &Image,
    mrl_template: &[u8],
    model_key: &str,
) -> Result<(Vec<u8>, usize, Vec3, Vec3, Image)> {
    // 1. Load MHF-Z HD PC Face (`face_id >= 50` lives in `{sex}01_face-pc.abn`)
    let face_bank = face_id / 50;
    let face_abn = format!("{sex}{face_bank:02}_face-pc.abn");
    let face_mem = format!("pc_{sex}_face{face_id:03}.bin");
    let face_pac = abn_cache.read_member(&face_abn, &face_mem)?;
    let face_m0 = pac::member(&face_pac, 0)?;
    let face_m1 = pac::member(&face_pac, 1)?;
    let face_m2 = pac::member(&face_pac, 2)?;
    let face_fmod = Fmod::parse(&face_m0)?;
    let face_rig = Rig::parse(&face_m1)?;
    let face_imgs = decode_m2_images(&face_m2)?;
    let face_img = face_imgs.into_iter().next().context("missing face image")?;

    // All joints of `pc_face` live in Head-local space (origin = Head joint) -> map all to GU Head tag 4!
    let face_joint_map = vec![(4u8, Mat4::IDENTITY); face_rig.joints.len()];
    let mut all_groups = extract_armor_mesh_groups(&face_fmod, &face_rig, &face_joint_map, gu_skel, 0)?;
    let face_mat_count = face_fmod.materials().count() as u32;

    // 2. Load MHF-Z Head Armor + Hair (`{sex}XX_hair.abn`), or bare hairstyle (`{sex}00_head.abn`) if head_mod == 0
    let (head_abn, head_mem) = if head_mod == 0 {
        armor_abn_and_member(sex, "head", bare_hair_id)
    } else {
        armor_abn_and_member(sex, "hair", head_mod)
    };
    let head_pac = abn_cache.read_member(&head_abn, &head_mem)?;
    let head_m0 = pac::member(&head_pac, 0)?;
    let head_m1 = pac::member(&head_pac, 1)?;
    let head_m2 = pac::member(&head_pac, 2)?;
    let head_fmod = Fmod::parse(&head_m0)?;
    let head_rig = Rig::parse(&head_m1)?;
    let head_imgs = decode_m2_images(&head_m2)?;

    let head_joint_map = map_armor_rig_to_gu("hair", &head_rig, fz_ref)?;
    let head_groups = extract_armor_mesh_groups(&head_fmod, &head_rig, &head_joint_map, gu_skel, face_mat_count)?;
    all_groups.extend(head_groups);

    // 3. Build textures & materials (Face + Untinted Headgear + Hair-Tinted Headgear)
    let mut assets = Vec::new();
    let mut tex_paths = Vec::new();
    let mut materials = Vec::new();
    let mut mat_names = Vec::new();

    // Face texture (index 0)
    let face_tex_path = format!("{model_key}_FACE");
    assets.push(Asset {
        name: face_tex_path.clone(),
        kind: arc::TEXTURE,
        data: tex::rgba8(face_img.width, face_img.height, &face_img.rgba)?,
    });
    tex_paths.push(face_tex_path);
    for fi in 0..face_mat_count {
        let mname = format!("rasta_f{fi:02}");
        mat_names.push(mname.clone());
        materials.push(mrl::Material {
            name: mname,
            albedo: 0,
            cutout: false,
        });
    }

    // Headgear/Hair textures
    let mut is_hair_mat = detect_hair_materials(&head_fmod, &head_imgs[0]);
    if head_mod == 0 && !is_hair_mat.iter().any(|&b| b) {
        for flag in &mut is_hair_mat {
            *flag = true;
        }
    }
    let head_textures: Vec<_> = head_fmod.textures().collect();
    let mut head_tex_map: BTreeMap<(u32, bool), (usize, bool)> = BTreeMap::new();

    for (hi, mat) in head_fmod.materials().enumerate() {
        let ordinal = mat.texture_indices.first().copied().unwrap_or(0);
        let img_id = head_textures
            .get(ordinal as usize)
            .map(|b| b.image_id)
            .unwrap_or(0);
        let tint_this = is_hair_mat.get(hi).copied().unwrap_or(false) && img_id == 0;
        let (tex_idx, cutout) = if let Some(&rec) = head_tex_map.get(&(img_id, tint_this)) {
            rec
        } else {
            let base_img: &Image = if (img_id as usize) < head_imgs.len() {
                &head_imgs[img_id as usize]
            } else {
                skin_img
            };
            let owned;
            let final_img: &Image = if tint_this {
                owned = tint_hair_image(base_img, hair_rgb);
                &owned
            } else {
                base_img
            };
            let cutout = has_transparency(final_img);
            let suffix = if tint_this { "HAIR" } else { "HELM" };
            let path = format!("{model_key}_{suffix}{img_id:02}");
            let idx = tex_paths.len();
            assets.push(Asset {
                name: path.clone(),
                kind: arc::TEXTURE,
                data: tex::rgba8(final_img.width, final_img.height, &final_img.rgba)?,
            });
            tex_paths.push(path);
            head_tex_map.insert((img_id, tint_this), (idx, cutout));
            (idx, cutout)
        };
        let mname = format!("rasta_h{hi:02}");
        mat_names.push(mname.clone());
        materials.push(mrl::Material {
            name: mname,
            albedo: tex_idx,
            cutout,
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
    let mod_data = model::encode_with_ids(&gu_skel.bones, &all_groups, &mat_names, &gu_skel.tags)?;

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

    let (vcount, vmin, vmax) = mesh_stats(&all_groups);
    Ok((arc::encode(&assets)?, vcount, vmin, vmax, face_img))
}

fn extract_weapon_root_mesh(
    fmod: &Fmod<'_>,
    rig: &Rig,
    target_root: Option<usize>,
) -> Result<Vec<MeshGroup>> {
    let mut roots_of = Vec::with_capacity(rig.joints.len());
    for i in 0..rig.joints.len() {
        let mut cur = i;
        while let Some(p) = rig.joints[cur].parent {
            cur = p;
        }
        roots_of.push(cur);
    }

    let mut groups = Vec::new();
    for (oi, o) in fmod.objects().enumerate() {
        o.validate_geometry()
            .with_context(|| format!("weapon FMOD obj {oi}"))?;
        let positions = &o.positions().context("missing pos")?.values;
        let normals = &o.normals().context("missing norm")?.values;
        let uvs = &o.uvs().context("missing uvs")?.values;
        let mut palette = None;
        let mut mats = None;
        let mut map = None;
        for c in &o.components {
            match c {
                Component::BoneMap(b) => palette = Some(&b.values),
                Component::MaterialList(b) => mats = Some(&b.values),
                Component::MaterialMap(b) => map = Some(&b.values),
                _ => {}
            }
        }
        let skin = o.weights();
        let mut vertices = Vec::new();
        let mut remap = Vec::with_capacity(positions.len());

        for (i, &p) in positions.iter().enumerate() {
            let keep = if let Some(tr) = target_root {
                let local_b = skin
                    .and_then(|w| w.vertices[i].influences.first().map(|inf| inf.bone_index))
                    .unwrap_or(0);
                let fid = palette
                    .and_then(|t| t.get(local_b as usize).copied())
                    .unwrap_or(local_b);
                let jidx = rig.by_id.get(&(fid as u16)).copied().unwrap_or(0);
                roots_of[jidx] == tr
            } else {
                true
            };
            if keep {
                remap.push(vertices.len() as u16);
                let n = Vec3::from_array(normals[i]).normalize_or_zero();
                let [u, v] = uvs[i];
                // Bind weapon rigidly to MHGU weapon root bone 0 (tag 0) so animations never stretch it
                vertices.push(Vertex {
                    position: Vec3::from_array(p),
                    normal: n,
                    uv: Vec2::new(u, v), // TextureV::Source
                    tangent: Vec3::ZERO,
                    bitangent: Vec3::ZERO,
                    bones: [0, 0, 0, 0],
                    weights: [1.0, 0.0, 0.0, 0.0],
                });
            } else {
                remap.push(u16::MAX);
            }
        }
        if vertices.is_empty() {
            continue;
        }
        let faces = o.faces().context("missing faces")?;
        let mut strips: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
        let mut ordinal = 0usize;
        for g in &faces.groups {
            let FaceGroup::Strips(sg) = g else {
                bail!("unsupported weapon face group");
            };
            for strip in &sg.strips {
                let slot = map.and_then(|t| t.get(ordinal).copied()).unwrap_or(0);
                let mat = mats
                    .and_then(|t| t.get(slot as usize).copied())
                    .unwrap_or(slot);
                ordinal += 1;
                if strip.indices.len() < 3 {
                    continue;
                }
                let keep = remap[strip.indices[0] as usize] != u16::MAX;
                if !keep || !strip.indices.iter().all(|&idx| remap[idx as usize] != u16::MAX) {
                    continue;
                }
                let remapped = TriangleStrip {
                    offset: strip.offset,
                    packed_count: strip.packed_count,
                    indices: strip
                        .indices
                        .iter()
                        .map(|&idx| remap[idx as usize] as u32)
                        .collect(),
                };
                let entry = strips.entry(mat).or_default();
                append_strip_with_tangents(entry, &remapped, &mut vertices);
            }
        }
        if !strips.is_empty() {
            groups.push(MeshGroup { vertices, strips });
        }
    }
    Ok(groups)
}

fn build_weapon_arc(
    abn_cache: &mut AbnCache,
    weapon_model_id: u16,
    wt: u8,
    has_offhand: bool,
    mrl_template: &[u8],
    base_key: &str, // e.g. "rasta\\flora\\w01"
) -> Result<(Vec<u8>, usize, Vec3, Vec3, Option<String>)> {
    let (abn, mem) = weapon_abn_and_member(weapon_model_id);
    let p = abn_cache.read_member(&abn, &mem)?;
    let m0 = pac::member(&p, 0)?;
    let m1 = pac::member(&p, 1)?;
    let m2 = pac::member(&p, 2)?;
    let fmod = Fmod::parse(&m0)?;
    let rig = Rig::parse(&m1)?;
    let imgs = decode_m2_images(&m2)?;

    let template_arc = Path::new(MHGU_ROMFS).join(format!("arc/weapon/w{wt:02}/001.arc"));
    let main_skel = load_gu_skeleton(&template_arc, 0)?;

    let textures: Vec<_> = fmod.textures().collect();
    let mut assets = Vec::new();
    let mut tex_paths = Vec::new();
    let mut by_img_slot: BTreeMap<u32, (usize, bool)> = BTreeMap::new();
    let mut materials = Vec::new();
    let mut mat_names = Vec::new();

    for (mi, mat) in fmod.materials().enumerate() {
        let ordinal = mat.texture_indices.first().copied().unwrap_or(0);
        let img_id = textures
            .get(ordinal as usize)
            .map(|b| b.image_id)
            .unwrap_or(0);
        let (tex_idx, cutout) = if let Some(&rec) = by_img_slot.get(&img_id) {
            rec
        } else {
            let img = imgs
                .get(img_id as usize)
                .unwrap_or(&imgs[0]);
            let cutout = has_transparency(img);
            let path = format!("{base_key}\\T{img_id:02}");
            let idx = tex_paths.len();
            assets.push(Asset {
                name: path.clone(),
                kind: arc::TEXTURE,
                data: tex::rgba8(img.width, img.height, &img.rgba)?,
            });
            tex_paths.push(path);
            by_img_slot.insert(img_id, (idx, cutout));
            (idx, cutout)
        };
        let mname = format!("rasta_w{mi:02}");
        mat_names.push(mname.clone());
        materials.push(mrl::Material {
            name: mname,
            albedo: tex_idx,
            cutout,
        });
    }

    let spec_idx = tex_paths.len();
    let spec_path = format!("{base_key}\\SP");
    tex_paths.push(spec_path.clone());
    assets.push(Asset {
        name: spec_path,
        kind: arc::TEXTURE,
        data: tex::rgba8(4, 4, &[18u8, 18, 18, 255].repeat(16))?,
    });

    let mut mrl_data = mrl::encode(mrl_template, &tex_paths, &materials, spec_idx)?;
    mrl::show_backfaces(&mut mrl_data)?;

    let main_key = format!("{base_key}\\main");
    let main_root = if has_offhand && rig.roots.len() >= 2 {
        Some(rig.roots[0])
    } else {
        None
    };
    let main_groups = extract_weapon_root_mesh(&fmod, &rig, main_root)?;
    ensure!(!main_groups.is_empty(), "empty main weapon mesh {abn}/{mem}");
    let (mut total_v, mut vmin, mut vmax) = mesh_stats(&main_groups);

    assets.push(Asset {
        name: main_key.clone(),
        kind: arc::MATERIAL,
        data: mrl_data.clone(),
    });
    assets.push(Asset {
        name: main_key,
        kind: arc::MODEL,
        data: model::encode_with_ids(&main_skel.bones, &main_groups, &mat_names, &main_skel.tags)?,
    });

    let mut offhand_model_path = None;
    if has_offhand && rig.roots.len() >= 2 {
        let sub_skel = load_gu_skeleton(&template_arc, 1)?;
        let sub_groups = extract_weapon_root_mesh(&fmod, &rig, Some(rig.roots[1]))?;
        ensure!(!sub_groups.is_empty(), "empty offhand weapon mesh {abn}/{mem}");
        let (sv, smin, smax) = mesh_stats(&sub_groups);
        total_v += sv;
        vmin = vmin.min(smin);
        vmax = vmax.max(smax);
        let sub_key = format!("{base_key}\\sub");
        assets.push(Asset {
            name: sub_key.clone(),
            kind: arc::MATERIAL,
            data: mrl_data,
        });
        assets.push(Asset {
            name: sub_key.clone(),
            kind: arc::MODEL,
            data: model::encode_with_ids(&sub_skel.bones, &sub_groups, &mat_names, &sub_skel.tags)?,
        });
        offhand_model_path = Some(sub_key);
    } else if wt == 9 || wt == 10 {
        // Gunlance (`sld001`) and Bow (`ya001` arrow) require an offhand model in MHGU.
        // Embed the vanilla sub-model (MOD + MRL + TEX) directly from `wXX/001.arc`.
        let sub_tag = if wt == 9 { "sld001" } else { "ya001" };
        let tpl_bytes = fs::read(&template_arc)?;
        let tpl_entries = arc::entries(&tpl_bytes)?;
        for e in tpl_entries {
            let keep = e.kind == arc::TEXTURE
                || ((e.kind == arc::MODEL || e.kind == arc::MATERIAL) && e.name.contains(sub_tag));
            if keep {
                if e.kind == arc::MODEL && e.name.contains(sub_tag) {
                    offhand_model_path = Some(e.name.to_string());
                }
                assets.push(Asset {
                    name: e.name.to_string(),
                    kind: e.kind,
                    data: e.unpack()?,
                });
            }
        }
    }

    Ok((arc::encode(&assets)?, total_v, vmin, vmax, offhand_model_path))
}

fn mesh_stats(groups: &[MeshGroup]) -> (usize, Vec3, Vec3) {
    let mut n = 0usize;
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for g in groups {
        n += g.vertices.len();
        for v in &g.vertices {
            lo = lo.min(v.position);
            hi = hi.max(v.position);
        }
    }
    (n, lo, hi)
}

fn armor_levels_json() -> Value {
    // 10 progressive defense levels (LR -> HR -> G-rank) if clone_player_armor is disabled
    let defs = [40, 52, 66, 80, 96, 112, 128, 144, 156, 168];
    Value::Array(defs.iter().map(|&d| json!({ "defense": d })).collect())
}

fn weapon_levels_json(spec: &RastaSpec) -> Value {
    // 12 progressive levels (0..=11) matching Low Rank -> High Rank -> G-Rank -> Endgame G-Rank.
    // `equip.rs` selects the exact tier matching the local player's actual computed attack power!
    let atks = [110, 140, 170, 200, 230, 260, 290, 320, 345, 370, 395, 420];
    let mut levels = Vec::new();
    for i in 0..atks.len() {
        let affinity = match i {
            0..=4 => 0,
            5..=7 => 10,
            8..=9 => 15,
            _ => 20,
        };
        let slots = if i >= 7 { 2 } else { 1 };

        if spec.weapon_type == 4 || spec.weapon_type == 6 {
            // Heavy Bowgun (4) / Light Bowgun (6)
            let is_hbg = spec.weapon_type == 4;
            let special_shots = if is_hbg {
                [2, 3, 5, 6, 0]
            } else {
                [13, 2, 10, 0, 0]
            };
            let unique_shell = if is_hbg {
                [33, 74, 74, 74, 74]
            } else {
                [38, 74, 74, 74, 74]
            };
            let load_shell_count: &[u32] = &[
                9, 9, 9, 5, 5, 5, 4, 4, 4, 2, 2, 2, 1, 1, 1, 4, 4, 4, 4, 4, 3, 2, 0, 0, 0, 0, 3, 2,
                2, 0, 2, 2, 3,
            ];
            let load_enable_shell: &[u32] = &[
                1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 1, 1,
                1, 0, 1, 1, 1,
            ];
            levels.push(json!({
                "attack": atks[i],
                "defense": 0,
                "affinity": affinity,
                "slots": slots,
                "deviation": 0,
                "reload_speed": 6,
                "recoil": 6,
                "special_shots": special_shots,
                "unique_shell": unique_shell,
                "unique_have_shell_count": [10, 0, 0, 0, 0],
                "unique_shell_count": [2, 0, 0, 0, 0],
                "load_shell_count": load_shell_count,
                "load_enable_shell": load_enable_shell
            }));
        } else if spec.weapon_type == 10 {
            // Bow (10)
            levels.push(json!({
                "attack": atks[i],
                "defense": 0,
                "affinity": affinity,
                "element_value": (spec.element_val as usize * (60 + i * 7) / 100),
                "slots": slots,
                "arc_shot": 2,
                "charge_levels": 3,
                "charge_shots": [11, 12, 13, 14],
                "coatings": [1, 1, 1, 0, 0, 0, 0, 0, 1, 0, 1, 1]
            }));
        } else {
            // Blademaster melee weapons (0, 1, 2, 3, 7, 8, 9, 11, 12)
            // IMPORTANT: `0-mhgu-sdk/manifest.rs:1402` requires `sharpness[6] == 450` and monotonic non-decreasing!
            let (sharp_type, sharp_lvl, sharp_bar): (u32, u32, [u32; 7]) = match i {
                0..=1 => (0, 4, [40, 80, 180, 450, 450, 450, 450]),   // Green
                2..=4 => (1, 6, [40, 80, 140, 240, 450, 450, 450]),   // Blue
                5..=7 => (8, 8, [40, 80, 140, 210, 290, 450, 450]),   // Long White
                _ => (8, 10, [40, 80, 130, 190, 260, 340, 450]),      // Long Purple
            };
            let elem_val2 = if spec.weapon_type == 9 {
                // Gunlance shelling level (0=Lv1 .. 4=Lv5)
                match i {
                    0..=2 => 1,
                    3..=5 => 2,
                    6..=8 => 3,
                    _ => 4,
                }
            } else if spec.weapon_type == 12 {
                // Hunting Horn: music_type 46 (alias of element_value2; NEVER emit both keys!)
                46
            } else {
                0
            };
            levels.push(json!({
                "attack": atks[i],
                "defense": 0,
                "affinity": affinity,
                "slots": slots,
                "element_value": (spec.element_val as usize * (60 + i * 7) / 100),
                "element_value2": elem_val2,
                "sharpness_type": sharp_type,
                "sharpness_level": sharp_lvl,
                "sharpness": sharp_bar
            }));
        }
    }
    Value::Array(levels)
}

fn run_diag(dat: &Path) -> Result<()> {
    let mut cache = AbnCache::new(dat);
    let romfs = Path::new(MHGU_ROMFS);
    for wt in [2u8, 4, 6, 8, 9, 10, 11] {
        let p = romfs.join(format!("arc/weapon/w{wt:02}/001.arc"));
        let bytes = fs::read(&p)?;
        let mods: Vec<_> = arc::entries(&bytes)?.into_iter().filter(|e| e.kind == arc::MODEL).collect();
        print!("GU w{wt:02}/001.arc: {} MODs:", mods.len());
        for (i, e) in mods.iter().enumerate() {
            let sk = load_gu_skeleton(&p, i)?;
            print!(" [{i}]={}({}b)", e.name, sk.bones.len());
        }
        println!();
    }
    for (label, wmod) in [
        ("keith_gl", 1786u16),
        ("chloe_sa", 6026),
        ("tiala_lbg", 2899),
        ("yuwel_hbg", 2898),
        ("natasha_bow", 2895),
        ("leila_tonfa", 4151),
        ("graham_ms", 6566),
    ] {
        let (abn, mem) = weapon_abn_and_member(wmod);
        let p = cache.read_member(&abn, &mem)?;
        let m0 = pac::member(&p, 0)?;
        let m1 = pac::member(&p, 1)?;
        let f = Fmod::parse(&m0)?;
        let rig = Rig::parse(&m1)?;
        let mut counts = vec![0usize; rig.joints.len()];
        let mut los = vec![Vec3::splat(f32::INFINITY); rig.joints.len()];
        let mut his = vec![Vec3::splat(f32::NEG_INFINITY); rig.joints.len()];
        for o in f.objects() {
            let Some(pos) = o.positions() else { continue };
            let mut palette = None;
            for c in &o.components {
                if let Component::BoneMap(b) = c { palette = Some(&b.values); }
            }
            let skin = o.weights();
            for (i, &pv) in pos.values.iter().enumerate() {
                let lb = skin.and_then(|w| w.vertices[i].influences.first().map(|x| x.bone_index)).unwrap_or(0);
                let fid = palette.and_then(|t| t.get(lb as usize).copied()).unwrap_or(lb);
                let j = rig.by_id.get(&(fid as u16)).copied().unwrap_or(0);
                counts[j] += 1;
                let v = Vec3::from_array(pv);
                los[j] = los[j].min(v);
                his[j] = his[j].max(v);
            }
        }
        println!("\n=== {label} ({abn}/{mem}) roots={:?} joints={} ===", rig.roots, rig.joints.len());
        for (i, j) in rig.joints.iter().enumerate() {
            if counts[i] > 0 || i < 4 {
                println!(
                    "  j[{i}] id={} p={:?} pos=({:.1},{:.1},{:.1}) verts={} bb=({:.1},{:.1},{:.1})..({:.1},{:.1},{:.1})",
                    j.tag, j.parent, j.pos.x, j.pos.y, j.pos.z, counts[i],
                    los[i].x, los[i].y, los[i].z, his[i].x, his[i].y, his[i].z
                );
            }
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let dat = Path::new(MHFZ_DAT);
    if std::env::args().nth(1).as_deref() == Some("diag") {
        return run_diag(dat);
    }
    let romfs = Path::new(MHGU_ROMFS);
    let out = Path::new(MOD_OUT);

    // Load MHF-Z master tables
    let mhfdat = pac::decode(fs::read(dat.join("mhfdat.bin"))?)?;
    let lr_off = u32_le(&mhfdat, 0x35c) as usize;
    let t320_off = u32_le(&mhfdat, 0x320) as usize;
    let head_off = u32_le(&mhfdat, 0x50) as usize;
    let body_off = u32_le(&mhfdat, 0x54) as usize;
    let arm_off = u32_le(&mhfdat, 0x58) as usize;
    let wst_off = u32_le(&mhfdat, 0x5c) as usize;
    let leg_off = u32_le(&mhfdat, 0x60) as usize;
    let melee_off = u32_le(&mhfdat, 0x7c) as usize;
    let ranged_off = u32_le(&mhfdat, 0x80) as usize;

    // Load reference skeletons & MRL template
    let gu_f = load_gu_skeleton(&romfs.join("arc/player/com/f/001/body.arc"), 0)?;
    let gu_m = load_gu_skeleton(&romfs.join("arc/player/com/m/001/body.arc"), 0)?;
    let fz_f = load_fz_ref_rig(dat, "f")?;
    let fz_m = load_fz_ref_rig(dat, "m")?;
    let f_skins = load_fz_skins(dat, "f")?;
    let m_skins = load_fz_skins(dat, "m")?;

    let mrl_src = fs::read(romfs.join("arc/weapon/w00/005.arc"))?;
    let mrl_template = arc::entries(&mrl_src)?
        .into_iter()
        .find(|e| e.kind == arc::MATERIAL && e.name == r"weapon\w00\two005\two005")
        .context("missing MRL template")?
        .unpack()?;

    let mut abn_cache = AbnCache::new(dat);
    let mut armor_json_entries: Vec<Value> = Vec::new();
    let mut weapons_by_type: BTreeMap<u8, Vec<Value>> = BTreeMap::new();

    for spec in RASTAS {
        let rec = &mhfdat[lr_off + spec.mhfdat_row * 0x70..lr_off + (spec.mhfdat_row + 1) * 0x70];
        let is_female = rec[1] == 1;
        let sex = if is_female { "f" } else { "m" };
        let t320_entry = t320_off + (rec[2] as usize).saturating_sub(1) * 6;
        let face_id = mhfdat[t320_entry];
        let t320_skin = mhfdat[t320_entry + 2];
        // D3DCOLOR little-endian BGRA at +0x44 -> [R, G, B]
        let hair_rgb = [rec[0x46], rec[0x45], rec[0x44]];

        let aids = [
            u16_le(rec, 0xa),
            u16_le(rec, 0xc),
            u16_le(rec, 0xe),
            u16_le(rec, 0x10),
            u16_le(rec, 0x12),
        ];
        let part_offs = [head_off, body_off, arm_off, wst_off, leg_off];
        let mut mods = [0u16; 5];
        for p in 0..5 {
            let r = part_offs[p] + (aids[p] as usize) * 0x48;
            mods[p] = if is_female {
                u16_le(&mhfdat, r + 2)
            } else {
                u16_le(&mhfdat, r)
            };
        }
        // For Flora (row 1), use row 0's iconic SnS wf573
        let w_row = if spec.slug == "flora" { 0 } else { spec.mhfdat_row };
        let wrec_r = &mhfdat[lr_off + w_row * 0x70..lr_off + (w_row + 1) * 0x70];
        let wid = u16_le(wrec_r, 8) as usize;
        let wmod = if spec.is_ranged {
            u16_le(&mhfdat, ranged_off + wid * 0x3c)
        } else {
            u16_le(&mhfdat, melee_off + wid * 0x34)
        };

        let gu_skel = if is_female { &gu_f } else { &gu_m };
        let fz_ref = if is_female { &fz_f } else { &fz_m };
        let skins = if is_female { &f_skins } else { &m_skins };

        println!(
            "\n=== Porting {} ({}) sex={sex} face={face_id} hairRGB={hair_rgb:?} armorMods={mods:?} wmod={wmod} ===",
            spec.en_name, spec.cn_name
        );

        let rasta_arc_dir = out.join("arc").join("rasta").join(spec.slug);
        fs::create_dir_all(&rasta_arc_dir)?;

        // 1. Combined Helm (HD PC Face + Hair-Tinted Headgear / Bare Hairstyle)
        let helm_key = format!("rasta\\{}\\helm", spec.slug);
        let (helm_arc, hv, hmin, hmax, face_img) = build_combined_helm_arc(
            &mut abn_cache,
            sex,
            face_id,
            mods[0],
            spec.bare_hair_id,
            hair_rgb,
            fz_ref,
            gu_skel,
            &skins[0],
            &mrl_template,
            &helm_key,
        )?;
        let (skin_idx, skin_img) = pick_matching_skin(&face_img, t320_skin, skins);
        fs::write(rasta_arc_dir.join("helm.arc"), &helm_arc)?;
        println!(
            "  helm.arc: {:6} B | {hv:4} verts | bbox=({:.1},{:.1},{:.1})..({:.1},{:.1},{:.1}) | matched skin[{skin_idx}]",
            helm_arc.len(), hmin.x, hmin.y, hmin.z, hmax.x, hmax.y, hmax.z
        );

        // 2. Body, Arm, Waist, Leg
        for (p_idx, (fz_part, gu_part)) in [
            ("body", "body"),
            ("arm", "arm"),
            ("wst", "wst"),
            ("leg", "leg"),
        ]
        .into_iter()
        .enumerate()
        {
            let key = format!("rasta\\{}\\{gu_part}", spec.slug);
            let (arc_bytes, vc, vmin, vmax) = build_armor_part_arc(
                &mut abn_cache,
                sex,
                fz_part,
                mods[p_idx + 1],
                fz_ref,
                gu_skel,
                skin_img,
                &mrl_template,
                &key,
            )?;
            fs::write(rasta_arc_dir.join(format!("{gu_part}.arc")), &arc_bytes)?;
            println!(
                "  {gu_part:4}.arc: {:6} B | {vc:4} verts | bbox=({:.1},{:.1},{:.1})..({:.1},{:.1},{:.1})",
                arc_bytes.len(), vmin.x, vmin.y, vmin.z, vmax.x, vmax.y, vmax.z
            );
        }

        // 3. Signature Weapon
        let w_arc_name = format!("w{:02}", spec.weapon_type);
        let w_base_key = format!("rasta\\{}\\{w_arc_name}", spec.slug);
        let (w_arc, wv, wmin, wmax, offhand_model) = build_weapon_arc(
            &mut abn_cache,
            wmod,
            spec.weapon_type,
            spec.has_offhand,
            &mrl_template,
            &w_base_key,
        )?;
        fs::write(rasta_arc_dir.join(format!("{w_arc_name}.arc")), &w_arc)?;
        println!(
            "  {w_arc_name:4}.arc: {:6} B | {wv:4} verts | bbox=({:.1},{:.1},{:.1})..({:.1},{:.1},{:.1}) | offhand={:?}",
            w_arc.len(), wmin.x, wmin.y, wmin.z, wmax.x, wmax.y, wmax.z, offhand_model
        );

        // 4. Armor JSON entries (parts 0..=4)
        let part_names_cn = ["头饰", "铠甲", "腕甲", "腰甲", "腿甲"];
        let part_names_en = ["Helm", "Mail", "Vambraces", "Faulds", "Greaves"];
        let part_files = ["helm", "body", "arm", "wst", "leg"];
        for part in 0..5usize {
            let arc_p = format!("arc\\rasta\\{}\\{}", spec.slug, part_files[part]);
            let mod_p = format!("rasta\\{}\\{}", spec.slug, part_files[part]);
            let cn = format!("{}・{}", spec.cn_name, part_names_cn[part]);
            let en = format!("{} {}", spec.en_name, part_names_en[part]);
            armor_json_entries.push(json!({
                "id": spec.armor_id,
                "part": part,
                "sort_id": spec.armor_id,
                "model_id": spec.armor_id,
                "name": { "chS": cn, "chT": cn, "eng": en },
                "details": {
                    "chS": format!("来自梅杰波尔坦的传奇赖狩人{}专属装备。", spec.cn_name),
                    "chT": format!("來自梅傑波爾坦的傳奇賴狩人{}專屬裝備。", spec.cn_name),
                    "eng": format!("Signature MHF-Z Legend Rasta armor worn by {}.", spec.en_name)
                },
                "male_wearable": true,
                "female_wearable": true,
                "blade_wearable": true,
                "gunner_wearable": true,
                "price": 15000,
                "rarity": 9,
                "slots": 2,
                "skills": [],
                "resistances": [2, 2, 2, 2, 2],
                "archive": { "male": arc_p, "female": arc_p },
                "model": { "male": mod_p, "female": mod_p },
                "levels": armor_levels_json()
            }));
        }

        // 5. Collect weapon JSON entry grouped by weapon_type (so w02 & w11 hold multiple Rastas!)
        let mut w_entry = json!({
            "id": spec.weapon_id,
            "model_id": spec.weapon_model_id,
            "sort_id": spec.weapon_id,
            "sound_request": spec.sound_req,
            "sound_material": spec.sound_mat,
            "limit_level": 0,
            "rarity": 9,
            "price": 24000,
            "price_change_level": 0,
            "element": spec.element,
            "element2": spec.element2,
            "name": { "chS": spec.weapon_cn, "chT": spec.weapon_cn, "eng": spec.weapon_en },
            "final_name": { "chS": spec.weapon_cn, "chT": spec.weapon_cn, "eng": spec.weapon_en },
            "limit_name": { "chS": spec.weapon_cn, "chT": spec.weapon_cn, "eng": spec.weapon_en },
            "details": {
                "chS": format!("传奇赖狩人{}的招牌武器。", spec.cn_name),
                "chT": format!("傳奇賴狩人{}的招牌武器。", spec.cn_name),
                "eng": format!("Signature MHF-Z weapon wielded by Legend Rasta {}.", spec.en_name)
            },
            "final_details": {
                "chS": format!("传奇赖狩人{}的招牌武器。", spec.cn_name),
                "chT": format!("傳奇賴狩人{}的招牌武器。", spec.cn_name),
                "eng": format!("Signature MHF-Z weapon wielded by Legend Rasta {}.", spec.en_name)
            },
            "limit_details": {
                "chS": format!("传奇赖狩人{}的招牌武器。", spec.cn_name),
                "chT": format!("傳奇賴狩人{}的招牌武器。", spec.cn_name),
                "eng": format!("Signature MHF-Z weapon wielded by Legend Rasta {}.", spec.en_name)
            },
            "levels": weapon_levels_json(spec),
            "archive": format!("arc\\rasta\\{}\\{w_arc_name}", spec.slug),
            "model": format!("{w_base_key}\\main"),
            "pwl": {
                "gmk_mot_no": 0,
                "disp_type": 0,
                "carry_type": 0,
                "sub_param": [0, 0, 0, 0]
            }
        });
        if let Some(offhand) = offhand_model {
            w_entry["offhand_model"] = json!(offhand);
        }
        weapons_by_type
            .entry(spec.weapon_type)
            .or_default()
            .push(w_entry);
    }

    // Write per-weapon-type JSON files (`table/equipment/weapon/wXX/legend_rasta.json`)
    for (wt, entries) in &weapons_by_type {
        let w_json_dir = out.join(format!("table/equipment/weapon/w{:02}", wt));
        fs::create_dir_all(&w_json_dir)?;
        let w_doc = json!({
            "weapon": wt,
            "equipments": entries
        });
        fs::write(
            w_json_dir.join("legend_rasta.json"),
            serde_json::to_string_pretty(&w_doc)?,
        )?;
    }

    // Write unified armor JSON (`table/equipment/armor/legend_rasta.json`)
    let a_json_dir = out.join("table/equipment/armor");
    fs::create_dir_all(&a_json_dir)?;
    let a_doc = json!({ "equipments": armor_json_entries });
    fs::write(
        a_json_dir.join("legend_rasta.json"),
        serde_json::to_string_pretty(&a_doc)?,
    )?;

    println!(
        "\nSUCCESS: Ported all {} Legend Rastas ({} armor .arcs + {} weapon .arcs + {} weapon JSONs + 1 armor JSON)!",
        RASTAS.len(),
        RASTAS.len() * 5,
        RASTAS.len(),
        weapons_by_type.len()
    );
    Ok(())
}
