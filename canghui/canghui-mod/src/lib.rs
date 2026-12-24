//! Frontier Canghui (蒼輝 / リーチUP シジル) + 6-Tier Weapon Reach plugin for MHGU Recomp.
//!
//! Faithfully ports Monster Hunter Frontier (MHF-G / MHF-ZZ)'s **蒼輝 (Canghui)** Sigil system
//! on top of the complete 6-tier Frontier Reach engine:
//!
//! 1. **Reach UP +1 Tier (`0x1696fc` + `0x16de70`)**:
//!    - Upgrades weapon reach by +1..+3 stages (`VeryShort -> Short -> Medium -> Long -> VeryLong`),
//!      capped at `VeryLong` (極長).
//!    - Authentic MHF-ZZ exclusion rule: weapons already at `VeryLong` (極長) or `Special` (特殊)
//!      are **not** affected by Canghui (no reach shift, no attack penalty, no aura).
//!    - Covers all 6 canonical MHF-ZZ Canghui weapon classes (`[片手]蒼輝剣`, `[槍]蒼輝槍`,
//!      `[大剣]蒼輝大剣`, `[太刀]蒼輝刀`, `[双剣]蒼輝双剣`, `[鎚]蒼輝鎚`), with an optional
//!      `ALLOW_ALL_MELEE_CLASSES` switch to enable Gunlance / Switch Axe / Charge Blade / HH / IG.
//! 2. **Raw Attack Penalty (`0xE1FE4`)**:
//!    - Authentic MHF-G penalty: `-1/14` true raw (`attack * 13 / 14`, ≈ `-7.14%`), OR
//!    - Authentic MHF-Z penalty: flat true raw deduction (e.g. `-25`), OR `None`.
//!    - Non-stacking across multiple Canghui stacks (`stacks = 1..=3` applies the penalty ONCE).
//!    - Updates both live combat true raw (`calc + 826`) and Equipment Status color flag (`calc + 944`).
//! 3. **Drawn Blue Weapon Aura VFX (`0x307c8c` + `0x3267d0`)**:
//!    - Authentic Frontier behavior: physical 3D weapon mesh stays at base length (`stretch_model = false`
//!      by default) while the drawn Canghui blue aura extends hitbox geometry & slash trails by +1 tier!
//!    - Supports BOTH **Additive Aura Draw-Group** (`part + 272` bitmask toggle on draw/sheath, 0 assets
//!      loaded at runtime) AND **Joint-Attached PEL Particle Aura** along blade offsets (`sResource` +
//!      native particle spawner), or `Both` simultaneously.
//! 4. **Equipment UI Indicator (`0x58565c`, Option C — LV Row)**:
//!    - Renders `LV{lv} 极长·苍` / `LV{lv} 长·苍` / `LV{lv} 中·苍` / `LV{lv} 短·苍` on the LV row
//!      (`group=0x11, part=4`, hiding `part=7`) so the player immediately sees Canghui is active
//!      without cluttering the weapon name or Dual Blades' dual-element rows.
//! 5. **Optional Jewel / Skill Trigger (`CANGHUI_SKILL_ID`)**:
//!    - Supports per-weapon registration (`WEAPONS` table) AND optional global skill-ID activation
//!      via MHGU's native `has_skill` (`0x2864C4`) for authors who also add a custom "苍辉珠" via
//!      partial `resident.arc`.
//!
//! **Hook budget**: 6 pure-integer hooks total (`0x1696fc`, `0x16de70`, `0x307c8c`, `0x3267d0`,
//! `0x58565c`, `0xE1FE4`), zero VFP hard-float ABI hooks. Can directly replace `weapon_reach.nro`
//! (net cost: only **+1** hook over `weapon_reach.nro`).
#![no_std]

use core::cell::UnsafeCell;
use core::ffi::c_char;

// ============================================================================
// 1. MHGU 1.4 Constants & Weapon Categories
// ============================================================================

/// MHGU `equip_category` values (`*(u16*)(record + 4) & 0x1f`, verified at `0x13c208`).
#[allow(dead_code)]
pub mod equip_cat {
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

/// Set `true` to allow Canghui on ALL 11 native MHGU melee classes (including GL/SA/CB/HH/IG).
/// Set `false` to restrict strictly to the 6 canonical MHF-ZZ Canghui Sigil classes:
/// SnS (`蒼輝剣`), Lance (`蒼輝槍`), GS (`蒼輝大剣`), LS (`蒼輝刀`), DB (`蒼輝双剣`), Hammer (`蒼輝鎚`).
const ALLOW_ALL_MELEE_CLASSES: bool = true;

/// Optional MHGU skill ID for a custom "苍辉珠" (Canghui Jewel) added via partial `resident.arc`.
/// - `None` (default): Canghui is controlled per-weapon in `WEAPONS` below.
/// - `Some(skill_id)`: ANY eligible melee weapon gains Canghui (+1 Reach, penalty, blue aura)
///   whenever `has_skill(player, skill_id)` is true!
const CANGHUI_SKILL_ID: Option<u32> = None;

/// Default Canghui config used when triggered globally by `CANGHUI_SKILL_ID`.
const SKILL_TRIGGER_CANGHUI: CanghuiConfig = CanghuiConfig {
    stacks: 1,
    penalty: AttackPenalty::Ratio { num: 13, den: 14 }, // Authentic MHF-G -1/14 (~-7.14%)
    stretch_model: false,                              // Authentic MHF-ZZ: blade stays same size, blue aura extends hit
    verylong_deadzone: true,                           // Gain 極長 hilt dead-zone if upgraded to VeryLong
    aura: AuraVfx::None,                               // Replace with AuraVfx::Particle { ... } once PEL is packed
};

#[inline]
const fn is_canghui_eligible_class(cat: u16) -> bool {
    if ALLOW_ALL_MELEE_CLASSES {
        matches!(
            cat,
            equip_cat::GS
                | equip_cat::SNS
                | equip_cat::HAMMER
                | equip_cat::LANCE
                | equip_cat::LS
                | equip_cat::SA
                | equip_cat::GL
                | equip_cat::DB
                | equip_cat::HH
                | equip_cat::IG
                | equip_cat::CB
        )
    } else {
        // Canonical 6 MHF-ZZ Canghui sigil classes (verified in mhfpac.bin)
        matches!(
            cat,
            equip_cat::SNS
                | equip_cat::LANCE
                | equip_cat::GS
                | equip_cat::LS
                | equip_cat::DB
                | equip_cat::HAMMER
        )
    }
}

/// Reference full blade length (in MHGU cm) per melee class, verified from `pl_weXX_hitsize.hts`.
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

/// MHGU 1.4 verified global & resource offsets.
const GLOBAL_PLAYER_MGR: usize = 0x1885b58;
const GLOBAL_PARTICLE_MGR: usize = 0x188a0d4;
const GLOBAL_PARTICLE_READY: usize = 0x2126f48;
const GLOBAL_RESOURCE_MGR: usize = 0x2126a64;
const DTI_PEL: usize = 0x1889fdc;

/// Hand joint IDs on `f_body001` / `m_body001`.
const JOINT_L_HAND: u16 = 8;
const JOINT_R_HAND: u16 = 12;

/// Non-bone / special HTS joint markers that must NOT be stretched as weapon blades.
const JOINT_HUNTER_ROOT: u16 = 0x00ff;
const JOINT_SPECIAL_3E9: u16 = 0x03e9;
const JOINT_SPECIAL_3F2: u16 = 0x03f2;

// ============================================================================
// 2. Frontier Reach Tiers & Canghui (蒼輝) Configuration Types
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
    /// 特殊 (MHF id 5): Special custom geometry (excluded from Canghui upgrade).
    Special,
}

impl ReachKind {
    /// Apply MHF-ZZ Canghui Reach UP (`+stacks`, capped at `VeryLong`).
    /// Returns `(new_kind, actually_upgraded)`.
    ///
    /// Authentic MHF-ZZ rule: `VeryLong` and `Special` weapons CANNOT be upgraded by Canghui.
    pub const fn apply_canghui(self, stacks: u8) -> (Self, bool) {
        if stacks == 0 {
            return (self, false);
        }
        let start_rank: i32 = match self {
            Self::VeryShort => 0,
            Self::Short => 1,
            Self::Medium => 2,
            Self::Long => 3,
            Self::VeryLong | Self::Special => return (self, false),
        };
        let steps = if stacks > 3 { 3 } else { stacks as i32 };
        let target_rank = if start_rank + steps > 4 {
            4
        } else {
            start_rank + steps
        };
        let upgraded = match target_rank {
            0 => Self::VeryShort,
            1 => Self::Short,
            2 => Self::Medium,
            3 => Self::Long,
            _ => Self::VeryLong,
        };
        (upgraded, target_rank > start_rank)
    }

    /// Compact UTF-8 reach label for Option C LV row (`LV1 长`, `LV1 极长`, etc.).
    const fn ui_label(self) -> &'static [u8] {
        match self {
            Self::Medium => b"\xe4\xb8\xad",             // 中
            Self::Short => b"\xe7\x9f\xad",              // 短
            Self::VeryShort => b"\xe6\x9e\x81\xe7\x9f\xad", // 极短
            Self::Long => b"\xe9\x95\xbf",               // 长
            Self::VeryLong => b"\xe6\x9e\x81\xe9\x95\xbf",  // 极长
            Self::Special => b"\xe7\x89\xb9\xe6\xae\x8a",   // 特殊
        }
    }
}

/// Raw attack trade-off for Canghui Sigils (applied ONCE even if `stacks > 1`).
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AttackPenalty {
    /// No attack penalty (pure buff mode).
    None,
    /// MHF-G classic ratio penalty: e.g. `Ratio { num: 13, den: 14 }` (-1/14 ≈ -7.14%).
    Ratio { num: i32, den: i32 },
    /// MHF-Z flat true-raw deduction: e.g. `Flat(25)` (-25 true raw).
    Flat(i16),
}

impl AttackPenalty {
    #[inline]
    pub const fn apply(self, raw_attack: i16) -> i16 {
        let out = match self {
            Self::None => raw_attack as i32,
            Self::Ratio { num, den } => {
                if den <= 0 {
                    raw_attack as i32
                } else {
                    ((raw_attack as i32) * num) / den
                }
            }
            Self::Flat(delta) => (raw_attack as i32) - (delta as i32),
        };
        if out < 1 {
            1
        } else if out > 1600 {
            1600
        } else {
            out as i16
        }
    }
}

/// Drawn blue aura visual mode for a Canghui weapon.
#[allow(dead_code)]
#[derive(Clone, Copy)]
pub enum AuraVfx {
    /// No extra visual layer (hitbox + trail + attack penalty + UI still active).
    None,
    /// Toggle an additive blue-aura mesh draw-group (`0..=255`) on `main_part` when drawn.
    /// Zero runtime asset loading; ideal for ported models with a dedicated aura submesh.
    DrawGroup {
        group: u8,
        show_in_preview: bool,
    },
    /// Emit joint-attached blue aura particles from a loaded `.pel` resource along blade offsets
    /// while the weapon is drawn.
    Particle {
        /// Null-terminated resource path (e.g. `b"effect\\frontier\\canghui_aura\0"`).
        pel_path: &'static [u8],
        /// Selector index inside the PEL.
        selector: u16,
        /// Weapon part joint index (`0` = weapon root).
        joint: i16,
        /// Emitter offsets along blade local coordinates (cm), up to 4 points.
        offsets: &'static [[f32; 3]],
        /// Frames between re-emissions (`> 0.0` for burst PELs; `0.0` for persistent looping PELs).
        interval_frames: f32,
    },
    /// Combine an additive blue blade draw-group AND drifting blue aura particles.
    Both {
        group: u8,
        show_in_preview: bool,
        pel_path: &'static [u8],
        selector: u16,
        joint: i16,
        offsets: &'static [[f32; 3]],
        interval_frames: f32,
    },
}

/// Per-weapon Canghui (蒼輝) sigil settings.
#[allow(dead_code)]
#[derive(Clone, Copy)]
pub struct CanghuiConfig {
    /// Number of Canghui Reach-UP sigils burned (`1..=3`, default `1`).
    /// Reach upgrades by `+stacks` (capped at `VeryLong`); `AttackPenalty` is applied ONCE.
    pub stacks: u8,
    /// Raw attack deduction while Canghui is active.
    pub penalty: AttackPenalty,
    /// `false` (default, MHF-ZZ authentic): 3D physical weapon keeps its base scale while the
    /// blue aura extends hitbox & slash trails.
    /// `true`: also stretches the 3D weapon mesh along its blade axis (`Z`) to the upgraded tier.
    pub stretch_model: bool,
    /// When Canghui upgrades a `Long` weapon to `VeryLong`, whether to apply Frontier's
    /// authentic `VeryLong` hilt dead-zone (`根元無判定`, `0.38`).
    pub verylong_deadzone: bool,
    /// Drawn blue aura visual preset.
    pub aura: AuraVfx,
}

#[allow(dead_code)]
impl CanghuiConfig {
    /// Canonical MHF-G Canghui (+1 tier, -1/14 raw attack, model stays base length).
    pub const fn standard(aura: AuraVfx) -> Self {
        Self {
            stacks: 1,
            penalty: AttackPenalty::Ratio { num: 13, den: 14 },
            stretch_model: false,
            verylong_deadzone: true,
            aura,
        }
    }

    /// MHF-Z Canghui (+1 tier, flat -25 true raw, model stays base length).
    pub const fn mhfz_flat(aura: AuraVfx) -> Self {
        Self {
            stacks: 1,
            penalty: AttackPenalty::Flat(25),
            stretch_model: false,
            verylong_deadzone: true,
            aura,
        }
    }
}

/// Complete 4-dimension Reach tuning profile (identical structure to `weapon_reach`).
#[derive(Clone, Copy)]
pub struct ReachProfile {
    pub kind: ReachKind,
    pub length_mult: f32,
    pub deadzone_frac: f32,
    pub radius_mult: f32,
    pub model_scale_xy: f32,
    pub model_scale_z: f32,
    pub trail_scale_xy: f32,
    pub trail_scale_z: f32,
    pub show_ui_tag: bool,
}

#[allow(dead_code)]
impl ReachProfile {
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
                deadzone_frac: 0.38,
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

    pub const fn scaled_vanilla_model(kind: ReachKind) -> Self {
        let mut p = Self::frontier_model(kind);
        p.model_scale_z = p.length_mult;
        p
    }
}

/// Fully resolved runtime state for one weapon (base Reach + optional Canghui upgrade).
#[derive(Clone, Copy)]
struct ResolvedWeapon {
    profile: ReachProfile,
    canghui_active: bool,
    penalty: AttackPenalty,
    aura: AuraVfx,
}

impl ResolvedWeapon {
    const fn from_base_and_canghui(
        cat: u16,
        base: ReachProfile,
        canghui: Option<CanghuiConfig>,
    ) -> Self {
        let Some(ch) = canghui else {
            return Self {
                profile: base,
                canghui_active: false,
                penalty: AttackPenalty::None,
                aura: AuraVfx::None,
            };
        };
        if !is_canghui_eligible_class(cat) {
            return Self {
                profile: base,
                canghui_active: false,
                penalty: AttackPenalty::None,
                aura: AuraVfx::None,
            };
        }
        let (new_kind, upgraded) = base.kind.apply_canghui(ch.stacks);
        if !upgraded {
            // Already VeryLong or Special -> Canghui does NOT activate (authentic MHF-ZZ rule).
            return Self {
                profile: base,
                canghui_active: false,
                penalty: AttackPenalty::None,
                aura: AuraVfx::None,
            };
        }

        let target = ReachProfile::frontier_model(new_kind);
        let deadzone_frac = if matches!(new_kind, ReachKind::VeryLong) && !ch.verylong_deadzone {
            0.0
        } else {
            target.deadzone_frac
        };
        let model_scale_z = if ch.stretch_model {
            target.length_mult
        } else {
            base.model_scale_z
        };

        Self {
            profile: ReachProfile {
                kind: new_kind,
                length_mult: target.length_mult,
                deadzone_frac,
                radius_mult: target.radius_mult,
                model_scale_xy: base.model_scale_xy,
                model_scale_z,
                trail_scale_xy: target.trail_scale_xy,
                trail_scale_z: target.trail_scale_z,
                show_ui_tag: true,
            },
            canghui_active: true,
            penalty: ch.penalty,
            aura: ch.aura,
        }
    }
}

// ============================================================================
// 3. Registered Weapons Table (Base Reach + Optional Canghui Config)
// ============================================================================

#[derive(Clone, Copy)]
struct WeaponEntry {
    cat: u16,
    id: u16,
    base: ReachProfile,
    canghui: Option<CanghuiConfig>,
}

/// Example blade emitter offsets (in local weapon cm) for a Long Sword blue aura PEL.
#[allow(dead_code)]
const LS_AURA_OFFSETS: &[[f32; 3]] = &[
    [0.0, 0.0, 90.0],
    [0.0, 0.0, 175.0],
    [0.0, 0.0, 260.0],
];

/// Registered weapons with Frontier Reach and/or Canghui (蒼輝) configuration.
///
/// To enable Canghui on any weapon, set `canghui: Some(CanghuiConfig::standard(...))` or
/// `Some(CanghuiConfig::mhfz_flat(...))`.
const WEAPONS: &[WeaponEntry] = &[
    // Example 1: 真寶刀・天叢雲劍 (ls_wk325.json: weapon=7 -> cat=14, id=206)
    // Base reach: リーチ：長 (Long, 1.25x).
    // With `canghui: Some(CanghuiConfig::standard(AuraVfx::None))` enabled, it upgrades:
    //   长 (1.25x) -> 极长·苍 (1.50x + hilt deadzone), attack * 13 / 14, LV row shows `LV1 极长·苍`.
    // Keep `canghui: None` if you want it at pure base Long reach without Canghui.
    WeaponEntry {
        cat: equip_cat::LS,
        id: 206,
        base: ReachProfile::frontier_model(ReachKind::Long),
        canghui: Some(CanghuiConfig::standard(AuraVfx::None)),
    },
    // --- More examples for mod authors ---
    // [片手] 蒼輝剣: Medium (1.00x) -> Long (1.25x) + DrawGroup 2 blue blade overlay + -1/14 raw
    // WeaponEntry {
    //     cat: equip_cat::SNS,
    //     id: 201,
    //     base: ReachProfile::frontier_model(ReachKind::Medium),
    //     canghui: Some(CanghuiConfig::standard(AuraVfx::DrawGroup {
    //         group: 2,
    //         show_in_preview: false,
    //     })),
    // },
    // [太刀] 蒼輝刀 with custom PEL blue aura particles along the blade + MHF-Z flat -25 penalty:
    // WeaponEntry {
    //     cat: equip_cat::LS,
    //     id: 207,
    //     base: ReachProfile::frontier_model(ReachKind::Medium),
    //     canghui: Some(CanghuiConfig::mhfz_flat(AuraVfx::Particle {
    //         pel_path: b"effect\\frontier\\canghui_aura\0",
    //         selector: 0,
    //         joint: 0,
    //         offsets: LS_AURA_OFFSETS,
    //         interval_frames: 12.0,
    //     })),
    // },
    // [双剣] 蒼輝双剣 (VeryShort -> Long with stacks=3, penalty applied ONCE!):
    // WeaponEntry {
    //     cat: equip_cat::DB,
    //     id: 201,
    //     base: ReachProfile::frontier_model(ReachKind::VeryShort),
    //     canghui: Some(CanghuiConfig {
    //         stacks: 3,
    //         penalty: AttackPenalty::Ratio { num: 13, den: 14 },
    //         stretch_model: false,
    //         verylong_deadzone: false,
    //         aura: AuraVfx::None,
    //     }),
    // },
];

#[inline]
fn lookup_static_entry(cat: u16, id: u16) -> Option<WeaponEntry> {
    for &w in WEAPONS {
        if w.cat == cat && w.id == id {
            return Some(w);
        }
    }
    None
}

/// Resolve effective Reach + Canghui state for `(cat, id)` and optional live `actor`.
/// Checks both static `WEAPONS` registration and optional global `CANGHUI_SKILL_ID`.
unsafe fn resolve_weapon(cat: u16, id: u16, actor: u32) -> Option<ResolvedWeapon> {
    let skill_canghui = match CANGHUI_SKILL_ID {
        Some(skill_id) if actor != 0 && unsafe { has_skill(actor, skill_id) } => {
            Some(SKILL_TRIGGER_CANGHUI)
        }
        _ => None,
    };

    if let Some(entry) = lookup_static_entry(cat, id) {
        let ch = entry.canghui.or(skill_canghui);
        return Some(ResolvedWeapon::from_base_and_canghui(cat, entry.base, ch));
    }

    if let Some(ch) = skill_canghui {
        if is_canghui_eligible_class(cat) {
            let base = ReachProfile::frontier_model(ReachKind::Medium);
            return Some(ResolvedWeapon::from_base_and_canghui(cat, base, Some(ch)));
        }
    }

    None
}

// ============================================================================
// 4. Low-Level Math & MHGU 1.4 Helpers (`no_std`)
// ============================================================================

#[inline]
unsafe fn read<T: Copy>(base: u32, off: usize) -> T {
    unsafe { ((base as usize + off) as *const T).read_unaligned() }
}

#[inline]
unsafe fn write<T: Copy>(base: u32, off: usize, val: T) {
    unsafe { ((base as usize + off) as *mut T).write_unaligned(val) }
}

/// Fast dependency-free `sqrtf` for `#![no_std]` ARMv7-A soft-float.
#[inline]
fn sqrtf(x: f32) -> f32 {
    if x <= 0.0 || !x.is_finite() {
        return 0.0;
    }
    let mut y = f32::from_bits((x.to_bits() >> 1) + 0x1fc0_0000);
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

/// Query whether MHGU skill ID is active on `actor` (`0x2864C4`).
#[inline]
unsafe fn has_skill(actor: u32, skill_id: u32) -> bool {
    if actor == 0 {
        return false;
    }
    let f: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x2864c4) };
    unsafe { f(actor, skill_id) != 0 }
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

/// True iff the hunter's weapon is currently drawn (`vtable[376](actor) == 1`).
#[inline]
unsafe fn is_weapon_drawn(actor: u32) -> bool {
    if actor == 0 {
        return false;
    }
    let vtbl = unsafe { read::<u32>(actor, 0) };
    if vtbl == 0 {
        return false;
    }
    let fn_ptr = unsafe { read::<u32>(vtbl, 376) };
    if fn_ptr == 0 {
        return false;
    }
    let f: unsafe extern "C" fn(u32) -> u32 = unsafe { core::mem::transmute(fn_ptr) };
    unsafe { f(actor) == 1 }
}

/// Toggle visibility bit of a model draw group (`0..=255`) in `part + 272`.
#[inline]
unsafe fn set_draw_group(part: u32, group: u8, visible: bool) {
    if part == 0 {
        return;
    }
    let off = 272 + 4 * usize::from(group >> 5);
    let bit = 1u32 << (group & 31);
    let prev = unsafe { read::<u32>(part, off) };
    let next = if visible { prev | bit } else { prev & !bit };
    unsafe { write::<u32>(part, off, next) };
}

/// Resolve equipped weapon `(cat, id)` from an equipment record pointer.
#[inline]
unsafe fn record_weapon_key(record: u32) -> Option<(u16, u16)> {
    if record == 0 {
        return None;
    }
    let cat = unsafe { read::<u16>(record, 4) } & 0x1f;
    let id = unsafe { read::<u16>(record, 6) };
    Some((cat, id))
}

/// Resolve a `uPlayer`'s equipped weapon `(cat, ResolvedWeapon)`.
#[inline]
unsafe fn resolve_player(actor: u32) -> Option<(u16, ResolvedWeapon)> {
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
    let (cat, id) = unsafe { record_weapon_key(record) }?;
    unsafe { resolve_weapon(cat, id, actor) }.map(|r| (cat, r))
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
        if contact != 0 && unsafe { read::<u8>(contact, 0x10) } == 0 {
            let actor = unsafe { read::<u32>(contact, 0x0c) };
            if let Some((cat, resolved)) = unsafe { resolve_player(actor) } {
                let p = resolved.profile;
                if p.length_mult != 1.0 || p.deadzone_frac > 0.0 || p.radius_mult != 1.0 {
                    unsafe {
                        *ACTIVE_REACH.0.get() = ActiveAttackReach {
                            active: true,
                            actor,
                            cat,
                            profile: p,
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

/// Attack contact expansion (`0x1696fc`, 1 pure integer arg).
#[forge::hook(offset = 0x1696fc)]
unsafe fn attack_expand(contact: u32) -> u32 {
    let _guard = unsafe { ReachGuard::enter(contact) };
    original!(contact)
}

/// World-space shape evaluator (`0x16de70`, 4 pure integer args).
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
        1 | 2 => {
            let p0 = unsafe { read::<[f32; 3]>(desc, 0x10) };
            let p1 = unsafe { read::<[f32; 3]>(desc, 0x20) };
            let mut s0 = [p0[0] * p.length_mult, p0[1] * p.length_mult, p0[2] * p.length_mult];
            let s1 = [p1[0] * p.length_mult, p1[1] * p.length_mult, p1[2] * p.length_mult];

            if deadzone_cm > 0.0 {
                let d0 = vec3_len(s0);
                let d1 = vec3_len(s1);
                if d0 <= deadzone_cm && d1 <= deadzone_cm {
                    return 0;
                }
                if d0 < deadzone_cm && d1 > deadzone_cm {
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
// 6. Dimension 2: Raw Attack Penalty (`0xE1FE4` — GU Stat Calculation)
// ============================================================================

#[inline]
const fn stat_color_flag(cur: i16, base: i16) -> u32 {
    if cur > base {
        1
    } else if cur < base {
        2
    } else {
        0
    }
}

/// Equipment stat calculator (`0xE1FE4`, 5 pure integer args).
///
/// Updates BOTH live combat true raw (`calc + 826`) and the Equipment Status color highlight
/// (`calc + 944`, red/orange debuff color when reduced below base raw at `calc + 332`).
/// Works identically for newly added Frontier weapons AND vanilla MHGU weapons.
#[forge::hook(offset = 0xE1FE4)]
unsafe fn equip_stat_calc(calc: u32, player: u32, a3: u32, a4: u32, a5: u32) -> u32 {
    let ret = original!(calc, player, a3, a4, a5);
    if calc == 0 {
        return ret;
    }
    // Skip Prowler (`weapon_kind == 15`).
    if unsafe { read::<u32>(calc, 328) } == 15 {
        return ret;
    }
    let Some((cat, id)) = (unsafe { record_weapon_key(calc + 20) }) else {
        return ret;
    };
    let Some(resolved) = (unsafe { resolve_weapon(cat, id, player) }) else {
        return ret;
    };
    if !resolved.canghui_active || resolved.penalty == AttackPenalty::None {
        return ret;
    }

    let orig_atk = unsafe { read::<i16>(calc, 826) };
    let new_atk = resolved.penalty.apply(orig_atk);
    if new_atk != orig_atk {
        let base_atk = unsafe { read::<i16>(calc, 332) };
        unsafe {
            write::<i16>(calc, 826, new_atk);
            write::<u32>(calc, 944, stat_color_flag(new_atk, base_atk));
        }
    }
    ret
}

// ============================================================================
// 7. Dimension 3: Drawn Blue Aura VFX + Optional Model Scale (`0x307c8c`)
// ============================================================================

/// Native `rEffectList` (`.pel`) resource cache entry (fixed-size `#![no_std]` cache).
#[derive(Clone, Copy)]
struct PelCacheEntry {
    path_ptr: usize,
    res_ptr: u32,
}

const MAX_PEL_CACHE: usize = 8;
static PEL_CACHE: SyncCell<[PelCacheEntry; MAX_PEL_CACHE]> = SyncCell(UnsafeCell::new(
    [PelCacheEntry {
        path_ptr: 0,
        res_ptr: 0,
    }; MAX_PEL_CACHE],
));

/// Request & cache a `.pel` resource through MHGU's native `sResource` (`0x2126a64`).
/// Returns `Some(res_ptr)` once the resource is ready (`(flags & 0x51) == 1`).
unsafe fn load_pel_ready(pel_path: &'static [u8]) -> Option<u32> {
    if pel_path.is_empty() || pel_path[pel_path.len() - 1] != 0 {
        return None;
    }
    let key = pel_path.as_ptr() as usize;
    let cache = unsafe { &mut *PEL_CACHE.0.get() };

    let mut ptr = 0u32;
    for entry in cache.iter() {
        if entry.path_ptr == key {
            ptr = entry.res_ptr;
            break;
        }
    }

    if ptr == 0 {
        let base = forge::mem::text_addr() as u32;
        let mgr = unsafe { read::<u32>(base, GLOBAL_RESOURCE_MGR) };
        if mgr == 0 {
            return None;
        }
        let vtbl = unsafe { read::<u32>(mgr, 0) };
        if vtbl == 0 {
            return None;
        }
        let load_fn: unsafe extern "C" fn(u32, u32, *const c_char, u32) -> u32 =
            unsafe { core::mem::transmute(read::<u32>(vtbl, 48)) };
        ptr = unsafe { load_fn(mgr, base + DTI_PEL as u32, pel_path.as_ptr() as *const c_char, 1) };
        if ptr == 0 {
            return None;
        }
        for entry in cache.iter_mut() {
            if entry.path_ptr == 0 {
                entry.path_ptr = key;
                entry.res_ptr = ptr;
                break;
            }
        }
    }

    let flags = unsafe { read::<u32>(ptr, 80) };
    ((flags & 0x51) == 1).then_some(ptr)
}

/// Active drawn aura particle runtime state (fixed-size `#![no_std]` tracker for local player).
const MAX_AURA_UNITS: usize = 4;

#[derive(Clone, Copy)]
struct AuraParticleRuntime {
    actor: u32,
    part: u32,
    was_active: bool,
    cooldown: f32,
    persistent_units: [u32; MAX_AURA_UNITS],
}

impl AuraParticleRuntime {
    const fn empty() -> Self {
        Self {
            actor: 0,
            part: 0,
            was_active: false,
            cooldown: 0.0,
            persistent_units: [0; MAX_AURA_UNITS],
        }
    }
}

static AURA_RT: SyncCell<AuraParticleRuntime> =
    SyncCell(UnsafeCell::new(AuraParticleRuntime::empty()));

/// Re-entrancy guard so our own Canghui aura particle emissions are NOT stretched by `0x3267d0`.
static IN_AURA_EMIT: SyncCell<bool> = SyncCell(UnsafeCell::new(false));

#[inline]
unsafe fn stop_particle_unit(unit: u32) {
    if unit == 0 {
        return;
    }
    let stop: unsafe extern "C" fn(u32, u32) =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x32a400) };
    unsafe { stop(unit, 1) };
}

/// Resolve MHGU's true particle-attachment parent handle from a `uPlParts` / `uPlayer`
/// (`part + 1172 != 0 && part + 1176 != 0` -> `part->vtable[+304](part)`), matching
/// `mhgu_sdk::weapon::style::particle::parent`.
///
/// Passing raw `part` directly into `proof + 192` breaks joint attachment!
#[inline]
unsafe fn particle_parent(obj: u32) -> u32 {
    if obj == 0 {
        return 0;
    }
    if unsafe { read::<u32>(obj, 1172) } == 0 || unsafe { read::<u32>(obj, 1176) } == 0 {
        return 0;
    }
    let vtbl = unsafe { read::<u32>(obj, 0) };
    if vtbl == 0 {
        return 0;
    }
    let fn_ptr = unsafe { read::<u32>(vtbl, 304) };
    if fn_ptr == 0 {
        return 0;
    }
    let get_parent: unsafe extern "C" fn(u32) -> u32 = unsafe { core::mem::transmute(fn_ptr) };
    unsafe { get_parent(obj) }
}

/// Emit joint-attached aura particles on `part` at each blade offset via MHGU's native spawner.
unsafe fn emit_aura_particles(
    pel_res: u32,
    selector: u16,
    part: u32,
    joint: i16,
    offsets: &[[f32; 3]],
    out_units: Option<&mut [u32; MAX_AURA_UNITS]>,
) {
    let base = forge::mem::text_addr() as u32;
    let mgr = unsafe { read::<u32>(base, GLOBAL_PARTICLE_MGR) };
    let ready = unsafe { read::<u32>(base, GLOBAL_PARTICLE_READY) };
    let parent = unsafe { particle_parent(part) };
    if mgr == 0 || ready == 0 || pel_res == 0 || parent == 0 {
        return;
    }

    let acquire: unsafe extern "C" fn(u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x3268d8) };
    let handle = unsafe { acquire(mgr, pel_res, 0) };
    if handle == 0 {
        return;
    }
    let id = unsafe { read::<u32>(handle, 4) };
    if id == u32::MAX {
        return;
    }

    let allocate: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x3288c4) };
    let init: unsafe extern "C" fn(u32) =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x328900) };
    let spawn: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x3267d0) };
    let release: unsafe extern "C" fn(u32, u32, u32) =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x326c78) };

    let mut out_units = out_units;
    let mut slot_idx = 0usize;

    unsafe { *IN_AURA_EMIT.0.get() = true };

    let emit_count = if offsets.is_empty() { 1 } else { offsets.len().min(MAX_AURA_UNITS) };
    for i in 0..emit_count {
        let unit = unsafe { allocate(416, 16) };
        if unit == 0 {
            continue;
        }
        unsafe { init(unit) };
        let proof = unit + 128;

        let (has_off, off_vec) = if offsets.is_empty() {
            (false, [0.0f32; 3])
        } else {
            (true, offsets[i])
        };

        if has_off {
            unsafe { write::<[f32; 3]>(proof, 16, off_vec) };
        }
        // JointPose attachment (follow weapon blade orientation & position)
        let props: u32 = 0x28 | (1 << 7) | u32::from(has_off);
        unsafe {
            write::<u32>(proof, 4, props);
            write::<u32>(proof, 12, 2); // joint-attached
            write::<i16>(proof, 66, joint);
            write::<u8>(proof, 70, 0);
            write::<u8>(proof, 72, 0);
            write::<u32>(proof, 192, parent);
        }

        if unsafe { spawn(mgr, unit, id, 1, u32::from(selector), 0) } == 0 {
            let vtbl = unsafe { read::<u32>(unit, 0) };
            if vtbl != 0 {
                let destroy: unsafe extern "C" fn(u32) =
                    unsafe { core::mem::transmute(read::<u32>(vtbl, 4)) };
                unsafe { destroy(unit) };
            }
        } else if let Some(ref mut arr) = out_units {
            if slot_idx < MAX_AURA_UNITS {
                arr[slot_idx] = unit;
                slot_idx += 1;
            }
        }
    }

    unsafe { *IN_AURA_EMIT.0.get() = false };
    unsafe { release(mgr, handle, 0) };
}

unsafe fn update_aura_particles(
    actor: u32,
    part: u32,
    active: bool,
    pel_path: &'static [u8],
    selector: u16,
    joint: i16,
    offsets: &'static [[f32; 3]],
    interval_frames: f32,
) {
    let rt = unsafe { &mut *AURA_RT.0.get() };

    // If switched to a different actor/part (e.g. new quest or equip change), reset cleanly
    // without touching potentially freed unit pointers from a prior scene.
    if rt.actor != actor || rt.part != part {
        *rt = AuraParticleRuntime {
            actor,
            part,
            was_active: false,
            cooldown: 0.0,
            persistent_units: [0; MAX_AURA_UNITS],
        };
    }

    if !active {
        if rt.was_active {
            for u in rt.persistent_units.iter_mut() {
                let handle = *u;
                *u = 0;
                if handle != 0 {
                    unsafe { stop_particle_unit(handle) };
                }
            }
        }
        rt.was_active = false;
        rt.cooldown = 0.0;
        return;
    }

    let delta_frames = unsafe { f32::from_bits(read::<u32>(part, 28)) }.max(0.0);
    let should_emit = if !rt.was_active {
        true
    } else if interval_frames > 0.0 {
        rt.cooldown -= delta_frames;
        rt.cooldown <= 0.0
    } else {
        false
    };

    if !should_emit {
        return;
    }

    let Some(pel_res) = (unsafe { load_pel_ready(pel_path) }) else {
        return;
    };

    if interval_frames > 0.0 {
        // Burst PEL: emit and let each burst expire naturally; no persistent handles retained.
        unsafe { emit_aura_particles(pel_res, selector, part, joint, offsets, None) };
        rt.was_active = true;
        rt.cooldown = interval_frames;
    } else {
        // Persistent looping PEL: track units so sheathing stops them cleanly.
        let mut units = [0u32; MAX_AURA_UNITS];
        unsafe { emit_aura_particles(pel_res, selector, part, joint, offsets, Some(&mut units)) };
        rt.persistent_units = units;
        rt.was_active = true;
        rt.cooldown = 0.0;
    }
}

/// Per-frame weapon model part update (`0x307c8c`, 1 pure integer arg).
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

    let Some((_cat, resolved)) = (unsafe { resolve_player(actor) }) else {
        return;
    };

    // Optional 3D weapon model scaling (Canghui defaults to stretch_model = false).
    let p = resolved.profile;
    if p.model_scale_xy != 1.0 || p.model_scale_z != 1.0 {
        unsafe {
            write::<[f32; 3]>(part, 0x60, [p.model_scale_xy, p.model_scale_xy, p.model_scale_z]);
        }
    }

    // Drawn blue aura VFX (main weapon part only).
    if resolved.canghui_active && part == main_part {
        let role = unsafe { read::<u8>(actor, 5064) };
        let is_preview = role == 3;
        let drawn = unsafe { is_weapon_drawn(actor) };

        match resolved.aura {
            AuraVfx::None => {}
            AuraVfx::DrawGroup {
                group,
                show_in_preview,
            } => {
                let visible = if is_preview { show_in_preview } else { drawn };
                unsafe { set_draw_group(part, group, visible) };
            }
            AuraVfx::Particle {
                pel_path,
                selector,
                joint,
                offsets,
                interval_frames,
            } => {
                let active = !is_preview && drawn;
                unsafe {
                    update_aura_particles(
                        actor,
                        part,
                        active,
                        pel_path,
                        selector,
                        joint,
                        offsets,
                        interval_frames,
                    );
                }
            }
            AuraVfx::Both {
                group,
                show_in_preview,
                pel_path,
                selector,
                joint,
                offsets,
                interval_frames,
            } => {
                let visible = if is_preview { show_in_preview } else { drawn };
                unsafe { set_draw_group(part, group, visible) };
                let active = !is_preview && drawn;
                unsafe {
                    update_aura_particles(
                        actor,
                        part,
                        active,
                        pel_path,
                        selector,
                        joint,
                        offsets,
                        interval_frames,
                    );
                }
            }
        }
    }
}

/// Particle / slash-trail unit spawner (`0x3267d0`, 6 pure integer args).
/// Syncs weapon slash ribbons & trails to the upgraded Canghui reach length.
#[forge::hook(offset = 0x3267d0)]
unsafe fn particle_spawn(
    mgr: u32,
    unit: u32,
    id: u32,
    a3: u32,
    selector: u32,
    a5: u32,
) -> u32 {
    if unit != 0 && !unsafe { *IN_AURA_EMIT.0.get() } {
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
                    if let Some((_cat, resolved)) = unsafe { resolve_player(actor) } {
                        let p = resolved.profile;
                        if p.trail_scale_xy != 1.0 || p.trail_scale_z != 1.0 {
                            let props = unsafe { read::<u32>(proof, 4) };
                            let new_scale = if (props & (1 << 30)) != 0 {
                                let cur = unsafe { read::<[f32; 3]>(proof, 48) };
                                [
                                    cur[0] * p.trail_scale_xy,
                                    cur[1] * p.trail_scale_xy,
                                    cur[2] * p.trail_scale_z,
                                ]
                            } else {
                                [p.trail_scale_xy, p.trail_scale_xy, p.trail_scale_z]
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
// 8. Dimension 4: Equipment Panel LV Row Label (`0x58565c`, Option C)
// ============================================================================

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

#[inline]
fn push_bytes(buf: &mut [u8], mut pos: usize, src: &[u8]) -> usize {
    for &b in src {
        if pos + 1 >= buf.len() {
            break;
        }
        buf[pos] = b;
        pos += 1;
    }
    pos
}

/// Equipment header renderer (`0x58565c`, Option C — LV Row).
///
/// Renders:
/// - Standard Reach weapon: `LV{lv} 极短/短/长/极长/特殊`
/// - Canghui-upgraded weapon: `LV{lv} 短·苍` / `LV{lv} 中·苍` / `LV{lv} 长·苍` / `LV{lv} 极长·苍`
#[forge::hook(offset = 0x58565c)]
unsafe fn equip_detail_header(panel: u32, record: u32) {
    original!(panel, record);
    if panel == 0 || record == 0 {
        return;
    }
    let Some((cat, id)) = (unsafe { record_weapon_key(record) }) else {
        return;
    };
    let actor = if CANGHUI_SKILL_ID.is_some() {
        unsafe { local_hunter() }
    } else {
        0
    };
    let Some(resolved) = (unsafe { resolve_weapon(cat, id, actor) }) else {
        return;
    };
    if !resolved.profile.show_ui_tag && !resolved.canghui_active {
        return;
    }

    let get_lv: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0xdb028) };
    let lv = unsafe { get_lv(record) };

    let mut buf = [0u8; 48];
    let mut pos = 0usize;
    pos = push_bytes(&mut buf, pos, b"LV");
    pos = push_u32(&mut buf, pos, lv);
    pos = push_bytes(&mut buf, pos, b" ");
    pos = push_bytes(&mut buf, pos, resolved.profile.kind.ui_label());
    if resolved.canghui_active {
        // UTF-8 "·苍"
        pos = push_bytes(&mut buf, pos, b"\xc2\xb7\xe8\x8b\x8d");
    }
    buf[pos] = 0;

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
    forge::install_hook!(base, equip_stat_calc);
    forge::install_hook!(base, weapon_part_update);
    forge::install_hook!(base, particle_spawn);
    forge::install_hook!(base, equip_detail_header);
    forge::log::prelude::error!(
        "[canghui] initialized: entries={} (Reach UP +1 + Attack Penalty + Blue Aura + UI)",
        WEAPONS.len()
    );
}
