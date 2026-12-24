//! Frontier Weapon Reach (リーチ / 武器长度) plugin for MHGU Recomp.
//!
//! Implements ALL 6 Monster Hunter Frontier (MHF-ZZ) weapon reach tiers across ALL 4 dimensions:
//! 1. **Hitbox Geometry (`0x1696fc` + `0x16de70`)**:
//!    - Axial blade stretching/shortening for all 11 native MHGU melee weapon classes
//!      (`kind=1/2` capsules/cylinders, `kind=3` Lance/GL/IG/CB rotated cylinders, `kind=5`
//!      swept blade envelopes), preserving sweetspot continuity and ignoring `j0=255` non-blade
//!      shockwaves/AOEs.
//!    - Frontier-authentic **hilt dead-zone (`根元無判定`)** for `VeryLong` (極長) and custom
//!      `Special` (特殊) weapons: shapes inside the dead-zone are clipped or discarded cleanly.
//! 2. **3D Weapon Model Scaling (`0x307c8c`)**:
//!    - Optional per-weapon 3D model scale (`part + 0x60`) for vanilla MHGU meshes (defaults to
//!      `1.0` for Frontier-ported models whose mesh is already authored at target length).
//! 3. **Slash Trail / Weapon VFX Length Sync (`0x3267d0`)**:
//!    - Automatically scales hand-attached / weapon-attached slash particles & trails via MHGU's
//!      native Property-30 particle scale multiplier (`proof + 0x30`, `proof + 0x04 |= 1 << 30`).
//! 4. **Equipment UI Reach Tag (`0x58565c`, Option C — LV Row)**:
//!    - Renders `LV{lv} 极短/短/长/极长/特殊` on the left-aligned `LV` row (`group=0x11, part=4`,
//!      hiding `part=7`) across Equipment Detail, Smithy, Forge/Upgrade, Equip Box, Status, and
//!      Compare headers — keeping the weapon name clean and never conflicting with Dual Blades'
//!      second element row.
//!
//! Coexists with `0-mhgu-sdk`, `cyan_sharpness.nro`, and `composite_element.nro` with **zero**
//! overlapping hook offsets and **zero** VFP hard-float ABI hooks.
#![no_std]

use core::cell::UnsafeCell;

// ============================================================================
// 1. MHGU 1.4 Constants & Weapon Categories
// ============================================================================

/// MHGU `equip_category` values (`*(u16*)(record + 4) & 0x1f`, verified at `0x13c208`).
#[allow(dead_code)]
mod equip_cat {
    pub const GS: u16 = 7;
    pub const SNS: u16 = 8;
    pub const HAMMER: u16 = 9;
    pub const LANCE: u16 = 10;
    pub const HBG: u16 = 11;
    pub const LBG: u16 = 13;
    pub const LS: u16 = 14;
    pub const SA: u16 = 15;
    pub const GL: u16 = 16;
    pub const BOW: u16 = 17;
    pub const DB: u16 = 18;
    pub const HH: u16 = 19;
    pub const IG: u16 = 20;
    pub const CB: u16 = 21;
}

/// Reference full blade length (in MHGU cm) per melee class, verified from `pl_weXX_hitsize.hts`.
/// Used to compute proportional `VeryLong` / `Special` hilt dead-zone distances across classes.
#[inline]
const fn base_blade_cm(cat: u16) -> f32 {
    match cat {
        equip_cat::GS => 260.0,
        equip_cat::SNS => 80.0,
        equip_cat::HAMMER => 160.0,
        equip_cat::LANCE => 240.0,
        equip_cat::LS => 260.0,
        equip_cat::SA => 260.0,
        equip_cat::GL => 240.0,
        equip_cat::DB => 80.0,
        equip_cat::HH => 190.0,
        equip_cat::IG => 200.0,
        equip_cat::CB => 270.0,
        _ => 200.0,
    }
}

/// MHGU 1.4 global offsets.
const GLOBAL_PLAYER_MGR: usize = 0x1885b58;

/// Hand joint IDs on `f_body001` / `m_body001`.
const JOINT_L_HAND: u16 = 8;
const JOINT_R_HAND: u16 = 12;

/// Non-bone / special HTS joint markers that must NOT be stretched as weapon blades.
const JOINT_HUNTER_ROOT: u16 = 0x00ff;
const JOINT_SPECIAL_3E9: u16 = 0x03e9;
const JOINT_SPECIAL_3F2: u16 = 0x03f2;

// ============================================================================
// 2. Frontier Reach Tiers (All 6 MHF-ZZ Reach Types: `mhfdat +0x1c = 0..5`)
// ============================================================================

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReachKind {
    /// 中 (MHF id 0): Standard length (1.00x).
    Medium,
    /// 短 (MHF id 1): Short reach (~0.80x).
    Short,
    /// 極短 (MHF id 2): Very Short reach (~0.62x, point-blank).
    VeryShort,
    /// 長 (MHF id 3): Long reach (~1.25x, no hilt dead-zone).
    Long,
    /// 極長 (MHF id 4): Very Long reach (~1.50x + authentic Frontier hilt dead-zone).
    VeryLong,
    /// 特殊 (MHF id 5): Special custom geometry (disjointed / oversized / custom).
    Special,
}

impl ReachKind {
    /// Compact UTF-8 reach label shown on the LV row (`LV1 极短/短/长/极长/特殊`).
    /// Kept concise (<= 2 CJK chars) so even `LV10 极长` fits cleanly before `属性`.
    const fn ui_label(self) -> &'static [u8] {
        match self {
            Self::Medium => b"",
            Self::Short => b"\xe7\x9f\xad",             // 短
            Self::VeryShort => b"\xe6\x9e\x81\xe7\x9f\xad", // 极短
            Self::Long => b"\xe9\x95\xbf",              // 长
            Self::VeryLong => b"\xe6\x9e\x81\xe9\x95\xbf",  // 极长
            Self::Special => b"\xe7\x89\xb9\xe6\xae\x8a",   // 特殊
        }
    }
}

/// Complete 4-dimension tuning profile for one weapon.
#[derive(Clone, Copy)]
pub struct ReachProfile {
    pub kind: ReachKind,
    /// Dimension 1: Blade axial length multiplier (`p0`, `p1`, `kind=3 z_start/z_end`, `kind=5 len`).
    pub length_mult: f32,
    /// Dimension 1: Hilt dead-zone as a fraction (`0.0..0.85`) of the *scaled* blade length.
    /// `0.0` = full hilt-to-tip coverage; `0.38` = Frontier `極長` hilt dead-zone (`根元無判定`).
    pub deadzone_frac: f32,
    /// Dimension 1: Capsule/cylinder radius multiplier (keep `1.0` for crisp Long/VeryLong blades).
    pub radius_mult: f32,
    /// Dimension 2: 3D weapon model transverse scale (`X/Y`). Keep `1.0` if mesh is already ported.
    pub model_scale_xy: f32,
    /// Dimension 2: 3D weapon model blade-axis scale (`Z`). Set `1.0` for Frontier-ported models
    /// (already sculpted to target length), or `length_mult` to stretch/shrink a vanilla GU mesh.
    pub model_scale_z: f32,
    /// Dimension 3: Weapon slash trail / VFX transverse scale (`X/Y`).
    pub trail_scale_xy: f32,
    /// Dimension 3: Weapon slash trail / VFX axial length scale (`Z`).
    pub trail_scale_z: f32,
    /// Dimension 4: Append `[短/极短/长/极长/特殊]` tag in Equipment UI headers.
    pub show_ui_tag: bool,
}

#[allow(dead_code)]
impl ReachProfile {
    /// Preset for Frontier-ported models whose 3D mesh is ALREADY sculpted at the target length
    /// (`model_scale = 1.0`, hitbox + trail + UI synced to `kind`).
    pub const fn frontier_model(kind: ReachKind) -> Self {
        match kind {
            ReachKind::Medium => Self {
                kind,
                length_mult: 1.00,
                deadzone_frac: 0.00,
                radius_mult: 1.00,
                model_scale_xy: 1.00,
                model_scale_z: 1.00,
                trail_scale_xy: 1.00,
                trail_scale_z: 1.00,
                show_ui_tag: false,
            },
            ReachKind::Short => Self {
                kind,
                length_mult: 0.80,
                deadzone_frac: 0.00,
                radius_mult: 0.95,
                model_scale_xy: 1.00,
                model_scale_z: 1.00,
                trail_scale_xy: 0.95,
                trail_scale_z: 0.80,
                show_ui_tag: true,
            },
            ReachKind::VeryShort => Self {
                kind,
                length_mult: 0.62,
                deadzone_frac: 0.00,
                radius_mult: 0.88,
                model_scale_xy: 1.00,
                model_scale_z: 1.00,
                trail_scale_xy: 0.88,
                trail_scale_z: 0.62,
                show_ui_tag: true,
            },
            ReachKind::Long => Self {
                kind,
                length_mult: 1.25,
                deadzone_frac: 0.00,
                radius_mult: 1.00,
                model_scale_xy: 1.00,
                model_scale_z: 1.00,
                trail_scale_xy: 1.00,
                trail_scale_z: 1.25,
                show_ui_tag: true,
            },
            ReachKind::VeryLong => Self {
                kind,
                length_mult: 1.50,
                deadzone_frac: 0.38, // Authentic Frontier 極長 hilt dead-zone (根元無判定)
                radius_mult: 1.00,
                model_scale_xy: 1.00,
                model_scale_z: 1.00,
                trail_scale_xy: 1.00,
                trail_scale_z: 1.50,
                show_ui_tag: true,
            },
            ReachKind::Special => Self {
                kind,
                length_mult: 1.35,
                deadzone_frac: 0.25,
                radius_mult: 1.15,
                model_scale_xy: 1.00,
                model_scale_z: 1.00,
                trail_scale_xy: 1.10,
                trail_scale_z: 1.35,
                show_ui_tag: true,
            },
        }
    }

    /// Preset that ALSO stretches/shortens a vanilla MHGU 3D weapon model along its blade axis (`Z`)
    /// in addition to hitbox, trail VFX, and UI tag.
    pub const fn scaled_vanilla_model(kind: ReachKind) -> Self {
        let mut p = Self::frontier_model(kind);
        p.model_scale_z = p.length_mult;
        p
    }

    /// Fully custom `特殊` (Special) reach constructor for unique Frontier weapons.
    pub const fn special(
        length_mult: f32,
        deadzone_frac: f32,
        radius_mult: f32,
        model_scale_xy: f32,
        model_scale_z: f32,
        trail_scale_xy: f32,
        trail_scale_z: f32,
    ) -> Self {
        Self {
            kind: ReachKind::Special,
            length_mult,
            deadzone_frac,
            radius_mult,
            model_scale_xy,
            model_scale_z,
            trail_scale_xy,
            trail_scale_z,
            show_ui_tag: true,
        }
    }
}

// ============================================================================
// 3. Registered Reach Weapons Table
// ============================================================================

#[derive(Clone, Copy)]
struct ReachWeapon {
    cat: u16,
    id: u16,
    profile: ReachProfile,
}

/// Registered weapons with Frontier Reach behavior.
/// Add any Frontier or vanilla weapon here using `frontier_model(...)`, `scaled_vanilla_model(...)`,
/// or `special(...)`.
const REACH_WEAPONS: &[ReachWeapon] = &[
    // 真寶刀・天叢雲劍 (ls_wk325.json: weapon=7 -> cat=14, id=206)
    // MHF-ZZ mhfdat.bin id=16365: reach_byte = 3 -> リーチ：長 (Long, 1.25x).
    // Model `wk325` is already ported at Frontier Long dimensions -> `model_scale_z = 1.0`.
    ReachWeapon {
        cat: equip_cat::LS,
        id: 206,
        profile: ReachProfile::frontier_model(ReachKind::Long),
    },
    // --- Examples for all other 5 Frontier Reach tiers ---
    // ReachWeapon { cat: equip_cat::LS, id: 207, profile: ReachProfile::frontier_model(ReachKind::VeryLong) },
    // ReachWeapon { cat: equip_cat::GS, id: 201, profile: ReachProfile::scaled_vanilla_model(ReachKind::Short) },
    // ReachWeapon { cat: equip_cat::SNS, id: 201, profile: ReachProfile::scaled_vanilla_model(ReachKind::VeryShort) },
    // ReachWeapon { cat: equip_cat::HAMMER, id: 201, profile: ReachProfile::special(1.30, 0.30, 1.20, 1.0, 1.0, 1.15, 1.30) },
];

#[inline]
fn lookup_weapon(cat: u16, id: u16) -> Option<ReachProfile> {
    for &w in REACH_WEAPONS {
        if w.cat == cat && w.id == id {
            return Some(w.profile);
        }
    }
    None
}

// ============================================================================
// 4. Low-Level Math & Game Helpers (`no_std`)
// ============================================================================

#[inline]
unsafe fn read<T: Copy>(base: u32, off: usize) -> T {
    unsafe { *((base as usize + off) as *const T) }
}

#[inline]
unsafe fn write<T: Copy>(base: u32, off: usize, val: T) {
    unsafe { *((base as usize + off) as *mut T) = val }
}

/// Fast, dependency-free `sqrtf` for `#![no_std]` ARMv7-A soft-float.
#[inline]
fn sqrtf(x: f32) -> f32 {
    if x <= 0.0 || !x.is_finite() {
        return 0.0;
    }
    // Initial guess via IEEE-754 exponent halving
    let mut y = f32::from_bits((x.to_bits() >> 1) + 0x1fc0_0000);
    // 4 Newton-Raphson iterations -> full 24-bit f32 precision
    y = 0.5 * (y + x / y);
    y = 0.5 * (y + x / y);
    y = 0.5 * (y + x / y);
    y = 0.5 * (y + x / y);
    y
}

#[inline]
fn vec3_len(v: [f32; 3]) -> f32 {
    sqrtf(v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
}

#[inline]
unsafe fn lookup_record(record: u32) -> Option<(u16, u16, ReachProfile)> {
    if record == 0 {
        return None;
    }
    let cat = unsafe { read::<u16>(record, 4) } & 0x1f;
    let id = unsafe { read::<u16>(record, 6) };
    lookup_weapon(cat, id).map(|p| (cat, id, p))
}

/// True iff `actor` is a `uPlayer` (`vtable[0x1b4](actor, 0x300) == 1`, verified at `0x176c0c`).
#[inline]
unsafe fn is_player(actor: u32) -> bool {
    if actor == 0 {
        return false;
    }
    let vtbl = unsafe { read::<u32>(actor, 0) };
    if vtbl == 0 {
        return false;
    }
    let fn_ptr = unsafe { read::<u32>(vtbl, 0x1b4) };
    if fn_ptr == 0 {
        return false;
    }
    let f: unsafe extern "C" fn(u32, u32) -> u32 = unsafe { core::mem::transmute(fn_ptr) };
    unsafe { f(actor, 0x300) == 1 }
}

/// Resolve a `uPlayer`'s equipped weapon reach profile (and its `equip_category`).
#[inline]
unsafe fn lookup_player_reach(actor: u32) -> Option<(u16, ReachProfile)> {
    if !unsafe { is_player(actor) } {
        return None;
    }
    let equip_holder = unsafe { read::<u32>(actor, 0x13c4) };
    if equip_holder == 0 {
        return None;
    }
    let get_equip_slot: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0xdf814) };
    let record = unsafe { get_equip_slot(equip_holder + 4, 0) };
    unsafe { lookup_record(record) }.map(|(cat, _id, p)| (cat, p))
}

/// Return the live local quest hunter via `sPlayerManager` (`0x1885b58` -> `0x276278`), or 0.
#[inline]
unsafe fn local_hunter() -> u32 {
    let base = forge::mem::text_addr() as u32;
    let mgr = unsafe { read::<u32>(base, GLOBAL_PLAYER_MGR) };
    if mgr == 0 {
        return 0;
    }
    let get_local: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x276278) };
    unsafe { get_local(mgr) }
}

// ============================================================================
// 5. Dimension 1: Attack Hitbox Geometry & VeryLong Hilt Dead-Zone
//    Hooks: `0x1696fc` (`attack_expand`) + `0x16de70` (`eval_shape_world`)
// ============================================================================

#[derive(Clone, Copy)]
struct ActiveAttackReach {
    active: bool,
    actor: u32,
    cat: u16,
    profile: ReachProfile,
}

impl ActiveAttackReach {
    const fn empty() -> Self {
        Self {
            active: false,
            actor: 0,
            cat: 0,
            profile: ReachProfile::frontier_model(ReachKind::Medium),
        }
    }
}

struct SyncCell<T>(UnsafeCell<T>);
unsafe impl<T> Sync for SyncCell<T> {}

static ACTIVE_REACH: SyncCell<ActiveAttackReach> =
    SyncCell(UnsafeCell::new(ActiveAttackReach::empty()));

struct ReachGuard {
    prev: ActiveAttackReach,
}

impl ReachGuard {
    #[inline]
    unsafe fn enter(contact: u32) -> Self {
        let prev = unsafe { *ACTIVE_REACH.0.get() };
        // Only player attack contacts (`owner_type == 0`); never touch monsters/projectiles/hurtboxes.
        if contact != 0 && unsafe { read::<u8>(contact, 0x10) } == 0 {
            let actor = unsafe { read::<u32>(contact, 0x0c) };
            if let Some((cat, profile)) = unsafe { lookup_player_reach(actor) } {
                if profile.length_mult != 1.0
                    || profile.deadzone_frac > 0.0
                    || profile.radius_mult != 1.0
                {
                    unsafe {
                        *ACTIVE_REACH.0.get() = ActiveAttackReach {
                            active: true,
                            actor,
                            cat,
                            profile,
                        };
                    }
                }
            }
        }
        Self { prev }
    }
}

impl Drop for ReachGuard {
    #[inline]
    fn drop(&mut self) {
        unsafe { *ACTIVE_REACH.0.get() = self.prev };
    }
}

/// Attack contact expansion (`0x1696fc`, 1 integer arg: `contact: u32`).
/// Does NOT run on hurtboxes (`0x169c3c`), so player hurtboxes are never affected.
#[forge::hook(offset = 0x1696fc)]
unsafe fn attack_expand(contact: u32) -> u32 {
    let _guard = unsafe { ReachGuard::enter(contact) };
    original!(contact)
}

/// World-space shape evaluator (`0x16de70`, 4 pure integer args: `mgr, actor, desc, out_shape`).
///
/// `desc` layout (temporary stack struct built by `0x16dddc`, safe to adjust before `original!`):
/// - `+0x00`: `joint0: u16`
/// - `+0x02`: `joint1: u16`
/// - `+0x04`: `shape_kind: u16` (`0`=Sphere, `1/2`=Capsule/Cylinder, `3`=Rotated Cylinder, `5`=Swept Blade)
/// - `+0x08`: `radius: f32`
/// - `+0x10..0x18`: `p0: [f32; 3]` (for `kind=1/2`: start offset; for `kind=3`: Euler angles!)
/// - `+0x20..0x28`: `p1: [f32; 3]` (for `kind=1/2`: end offset; for `kind=3`: `[z_start, 0, z_end]`; for `kind=5`: `[blade_len, 0, 0]`)
/// - `+0x30`: `owner_type: u8` (`0` = Player)
#[forge::hook(offset = 0x16de70)]
unsafe fn eval_shape_world(mgr: u32, actor: u32, desc: u32, out_shape: u32) -> u32 {
    let state = unsafe { *ACTIVE_REACH.0.get() };
    if !state.active || actor == 0 || actor != state.actor || desc == 0 {
        return original!(mgr, actor, desc, out_shape);
    }
    if unsafe { read::<u8>(desc, 0x30) } != 0 {
        return original!(mgr, actor, desc, out_shape);
    }

    let j0 = unsafe { read::<u16>(desc, 0x00) };
    // Never stretch non-blade hunter-root shockwaves, kicks, or special world markers.
    if j0 == JOINT_HUNTER_ROOT || j0 == JOINT_SPECIAL_3E9 || j0 == JOINT_SPECIAL_3F2 {
        return original!(mgr, actor, desc, out_shape);
    }

    let kind = unsafe { read::<u16>(desc, 0x04) };
    let p = state.profile;
    let deadzone_cm = if p.deadzone_frac > 0.0 {
        base_blade_cm(state.cat) * p.length_mult * p.deadzone_frac
    } else {
        0.0
    };

    match kind {
        // Capsule / Cylinder (GS, SnS, Hammer, LS, SA, DB, HH)
        1 | 2 => {
            let p0 = unsafe { read::<[f32; 3]>(desc, 0x10) };
            let p1 = unsafe { read::<[f32; 3]>(desc, 0x20) };
            let mut s0 = [p0[0] * p.length_mult, p0[1] * p.length_mult, p0[2] * p.length_mult];
            let s1 = [p1[0] * p.length_mult, p1[1] * p.length_mult, p1[2] * p.length_mult];

            if deadzone_cm > 0.0 {
                let d0 = vec3_len(s0);
                let d1 = vec3_len(s1);
                if d0 <= deadzone_cm && d1 <= deadzone_cm {
                    // Entire segment lies inside the VeryLong/Special hilt dead-zone -> discard!
                    return 0;
                }
                if d0 < deadzone_cm && d1 > deadzone_cm {
                    // Clip the hilt end forward to the exact dead-zone boundary.
                    let t = (deadzone_cm - d0) / (d1 - d0);
                    s0 = [
                        s0[0] + (s1[0] - s0[0]) * t,
                        s0[1] + (s1[1] - s0[1]) * t,
                        s0[2] + (s1[2] - s0[2]) * t,
                    ];
                }
            }

            unsafe {
                write::<[f32; 3]>(desc, 0x10, s0);
                write::<[f32; 3]>(desc, 0x20, s1);
                if p.radius_mult != 1.0 {
                    let r = read::<f32>(desc, 0x08);
                    write::<f32>(desc, 0x08, r * p.radius_mult);
                }
            }
        }
        // Rotated Shaft Cylinder (Lance, Gunlance, Insect Glaive, Charge Blade)
        // desc+0x10..0x18 = Euler orientation (untouched); desc+0x20 = z_start; desc+0x28 = z_end.
        3 => {
            let mut z_start = unsafe { read::<f32>(desc, 0x20) } * p.length_mult;
            let z_end = unsafe { read::<f32>(desc, 0x28) } * p.length_mult;

            if deadzone_cm > 0.0 {
                if z_end <= deadzone_cm {
                    return 0;
                }
                if z_start < deadzone_cm {
                    z_start = deadzone_cm;
                }
            }

            unsafe {
                write::<f32>(desc, 0x20, z_start);
                write::<f32>(desc, 0x28, z_end);
                if p.radius_mult != 1.0 {
                    let r = read::<f32>(desc, 0x08);
                    write::<f32>(desc, 0x08, r * p.radius_mult);
                }
            }
        }
        // Swept Blade Length Envelope (Long Sword, Dual Blades, Insect Glaive)
        // desc+0x20 (p1.x) = full blade length.
        5 => {
            let len = unsafe { read::<f32>(desc, 0x20) } * p.length_mult;
            unsafe {
                write::<f32>(desc, 0x20, len);
                if p.radius_mult != 1.0 {
                    let r = read::<f32>(desc, 0x08);
                    write::<f32>(desc, 0x08, r * p.radius_mult);
                }
            }
        }
        // Joint-attached Sphere (e.g. Shield bash / GL shelling / special point hit)
        0 => {
            let p0 = unsafe { read::<[f32; 3]>(desc, 0x10) };
            let s0 = [p0[0] * p.length_mult, p0[1] * p.length_mult, p0[2] * p.length_mult];
            unsafe {
                write::<[f32; 3]>(desc, 0x10, s0);
                if p.radius_mult != 1.0 {
                    let r = read::<f32>(desc, 0x08);
                    write::<f32>(desc, 0x08, r * p.radius_mult);
                }
            }
        }
        _ => {}
    }

    original!(mgr, actor, desc, out_shape)
}

// ============================================================================
// 6. Dimension 2: 3D Weapon Model Length Scaling (`0x307c8c`)
// ============================================================================

/// Per-frame weapon model part update (`0x307c8c`, called by `0x28ebb8` for both `actor+0x23a0`
/// main-hand and `actor+0x23a4` off-hand parts).
///
/// Only touches `part + 0x60` (`mScale: [f32; 3]`) when the weapon's profile explicitly requests
/// `model_scale_xy != 1.0 || model_scale_z != 1.0` (so Frontier-ported models already sculpted
/// to their true reach length remain at native `1.0` scale).
#[forge::hook(offset = 0x307c8c)]
unsafe fn weapon_part_update(part: u32) {
    original!(part);
    if part == 0 {
        return;
    }
    let actor = unsafe { read::<u32>(part, 0x30) };
    if actor == 0 || !unsafe { is_player(actor) } {
        return;
    }
    let main_part = unsafe { read::<u32>(actor, 0x23a0) };
    let off_part = unsafe { read::<u32>(actor, 0x23a4) };
    if part != main_part && part != off_part {
        return;
    }
    if let Some((_cat, profile)) = unsafe { lookup_player_reach(actor) } {
        if profile.model_scale_xy != 1.0 || profile.model_scale_z != 1.0 {
            unsafe {
                write::<[f32; 3]>(
                    part,
                    0x60,
                    [profile.model_scale_xy, profile.model_scale_xy, profile.model_scale_z],
                );
            }
        }
    }
}

// ============================================================================
// 7. Dimension 3: Weapon Slash Trail & VFX Length Synchronization (`0x3267d0`)
// ============================================================================

/// Particle / slash-trail unit spawner (`0x3267d0`, 6 pure integer args).
///
/// When spawning a joint-attached (`proof + 12 == 2`) effect bound to the local hunter's hand
/// (`joint 8` or `12`) or directly to the hunter's weapon part (`actor+0x23a0` / `0x23a4`),
/// applies `[trail_scale_xy, trail_scale_xy, trail_scale_z]` via MHGU's native Property-30
/// scale multiplier (`proof + 0x04 |= 1 << 30`, `proof + 0x30 = [sx, sy, sz]`).
#[forge::hook(offset = 0x3267d0)]
unsafe fn particle_spawn(
    mgr: u32,
    unit: u32,
    id: u32,
    a3: u32,
    selector: u32,
    a5: u32,
) -> u32 {
    if unit != 0 {
        let proof = unit + 0x80;
        if unsafe { read::<u32>(proof, 12) } == 2 {
            let parent = unsafe { read::<u32>(proof, 192) };
            let actor = unsafe { local_hunter() };
            if actor != 0 && parent != 0 {
                let main_part = unsafe { read::<u32>(actor, 0x23a0) };
                let off_part = unsafe { read::<u32>(actor, 0x23a4) };
                let joint = unsafe { read::<u16>(proof, 66) };

                let is_weapon_vfx = (parent == actor && (joint == JOINT_L_HAND || joint == JOINT_R_HAND))
                    || (main_part != 0 && parent == main_part)
                    || (off_part != 0 && parent == off_part);

                if is_weapon_vfx {
                    if let Some((_cat, profile)) = unsafe { lookup_player_reach(actor) } {
                        if profile.trail_scale_xy != 1.0 || profile.trail_scale_z != 1.0 {
                            let props = unsafe { read::<u32>(proof, 4) };
                            let new_scale = if (props & (1 << 30)) != 0 {
                                let cur = unsafe { read::<[f32; 3]>(proof, 48) };
                                [
                                    cur[0] * profile.trail_scale_xy,
                                    cur[1] * profile.trail_scale_xy,
                                    cur[2] * profile.trail_scale_z,
                                ]
                            } else {
                                [
                                    profile.trail_scale_xy,
                                    profile.trail_scale_xy,
                                    profile.trail_scale_z,
                                ]
                            };
                            unsafe {
                                write::<[f32; 3]>(proof, 48, new_scale);
                                write::<u32>(proof, 4, props | (1 << 30));
                            }
                        }
                    }
                }
            }
        }
    }
    original!(mgr, unit, id, a3, selector, a5)
}

// ============================================================================
// 8. Dimension 4: Equipment Panel LV Row Reach Label (`0x58565c`, Option C)
// ============================================================================

/// Format an unsigned integer into `buf[pos..]` in base-10, returning new `pos`.
#[inline]
fn push_u32(buf: &mut [u8], mut pos: usize, mut v: u32) -> usize {
    let mut digits = [0u8; 10];
    let mut n = 0usize;
    loop {
        digits[n] = b'0' + (v % 10) as u8;
        v /= 10;
        n += 1;
        if v == 0 {
            break;
        }
    }
    while n > 0 && pos < buf.len() {
        n -= 1;
        buf[pos] = digits[n];
        pos += 1;
    }
    pos
}

/// Equipment header renderer (`0x58565c`, called from all 8 Equip Detail, Smithy, Forge,
/// Equip Box, Compare, and Status header paths; zero overlap with `cyan_sharpness` / `composite_element`).
///
/// Option C: hides the separate right-aligned level number (`group=0x11, part=7`) and renders
/// `LV{lv} 极短/短/长/极长/特殊` into the left-aligned LV label (`group=0x11, part=4`).
/// Keeps the weapon title clean and works seamlessly even on dual-element Dual Blades.
#[forge::hook(offset = 0x58565c)]
unsafe fn equip_detail_header(panel: u32, record: u32) {
    original!(panel, record);
    if panel == 0 || record == 0 {
        return;
    }
    let Some((_cat, _id, profile)) = (unsafe { lookup_record(record) }) else {
        return;
    };
    if !profile.show_ui_tag {
        return;
    }
    let label = profile.kind.ui_label();
    if label.is_empty() {
        return;
    }

    // Fetch display level via native `0xdb028(record)` (same call as `0x5857e8`).
    let get_lv: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0xdb028) };
    let lv = unsafe { get_lv(record) };

    // Build `"LV{lv} {label}\0"` (compact width <= 4.1 CJK chars so it never overlaps `属性`).
    let mut buf = [0u8; 48];
    let mut pos = 0usize;
    for &b in b"LV" {
        buf[pos] = b;
        pos += 1;
    }
    pos = push_u32(&mut buf, pos, lv);
    buf[pos] = b' ';
    pos += 1;
    for &b in label {
        if pos + 1 >= buf.len() {
            break;
        }
        buf[pos] = b;
        pos += 1;
    }
    buf[pos] = 0;

    // Hide separate level number part (0x11, 7) and write combined text to left-aligned LV part (0x11, 4).
    let gui_set_visible: unsafe extern "C" fn(u32, u32, u32, u32) =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x56e530) };
    let gui_set_text: unsafe extern "C" fn(u32, u32, u32, *const u8) =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x56e808) };
    unsafe {
        gui_set_visible(panel, 0x11, 7, 0);
        gui_set_visible(panel, 0x11, 4, 1);
        gui_set_text(panel, 0x11, 4, buf.as_ptr());
    }
}

// ============================================================================
// 9. Plugin Entrypoint
// ============================================================================

#[forge::entry]
fn start() {
    let base = forge::mem::text_addr();
    forge::install_hook!(base, attack_expand);
    forge::install_hook!(base, eval_shape_world);
    forge::install_hook!(base, weapon_part_update);
    forge::install_hook!(base, particle_spawn);
    forge::install_hook!(base, equip_detail_header);
    forge::log::prelude::error!(
        "[weapon_reach] initialized: weapons={} (all 6 tiers + 4 dimensions active)",
        REACH_WEAPONS.len()
    );
}
