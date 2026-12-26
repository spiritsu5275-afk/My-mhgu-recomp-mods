//! MHF-Z Legend Rasta (传奇赖狩人) built-in presets & generic `RastaLoadout` abstraction.
//!
//! Every assistant hunter slot is driven purely by `RastaLoadout` so the built-in
//! MHF-Z Legend Rastas can be overridden via `legend_rasta.ini` or later swapped
//! directly for main-game hunters without changing the spawning/AI core.

use crate::styles::StyleChoice;

/// Behavioral archetype modeled after MHF-Z Legend Rasta roles.
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum RastaRole {
    /// Flora (SnS): aggressive slashes + proactive Lifepowder party heals.
    Support,
    /// Edward (LS): Spirit blade combos & evasive repositioning.
    Vanguard,
    /// Frau (DB): Demon Mode flurry & dash dodges.
    Rush,
    /// Reira (GS): Draw charges, roll-sheathe hit-and-run.
    Heavy,
    /// Gineru (Lance): Triple pokes, guard & hop.
    Tank,
    /// Chilka (HH): Note chains, recital bursts & party support heals.
    Horn,
    /// Taizo (Hammer): Charge uppercuts & golfswing combos.
    Ko,
    /// Keith (GL): Thrust-shell-slam-full-burst & guard reload.
    Gunlance,
    /// Chloe (SA): Morph Sword combos & Element Discharge.
    SwitchAxe,
    /// Tiala (LBG) / Yuwel (HBG): Mid-range kiting gunfire & periodic reload.
    Gunner,
    /// Natasha (Bow): Charge shots, Power Shot follow-ups & kiting.
    Archer,
    /// Leila (Tonfa / Aerial DB carrier): Aerial Demon vaults & midair flurry.
    Tonfa,
    /// Graham (Magnet Spike / Hammer carrier): Heavy charge slams & KO swings.
    Magnet,
    /// Taunie Li / 李翔 (Accel Axe / SA fallback): Jet slashes, Burst Charge & Spinning Combo.
    AccelAxe,
    /// Master Utsushi / 倪泰 (Charge Blade): Charged Double Slash, Phial Load, Red Shield & AED bursts.
    ChargeBlade,
    /// Nero / 尼禄 (Insect Glaive): Kinsect Harvest/Recall, Vault Aerial Slash & Glaive Tornado Combos.
    InsectGlaive,
}

/// Exact MHGU save-slot body appearance (`cEquip +0x4d5..=+0x4dc` & `cEquip::setColor` slots 5..=8).
#[derive(Copy, Clone)]
pub struct BodyAppearance {
    pub voice: u8,
    pub eye_color: u8,
    pub innerwear: u8,
    pub part5: u8,
    pub part6: u8,
    pub features: u8,
    /// `[skin, hair, features, clothing]` packed as little-endian RGBA (`0xAA_BB_GG_RR`).
    pub colors: [u32; 4],
}

/// Complete equipment, appearance, and AI profile for one assistant hunter slot.
#[derive(Copy, Clone)]
pub struct RastaLoadout {
    pub enabled: bool,
    pub name: [u8; 32],
    pub role: RastaRole,
    /// MHGU `cEquip + 0x4d4` weapon type ID:
    /// 0=GS, 1=SnS, 2=Hammer, 3=Lance, 4=HBG, 6=LBG, 7=LS, 8=SA, 9=GL, 10=Bow, 11=DB, 12=HH, 13=IG, 14=CB
    pub weapon_type: u8,
    pub weapon_id: u16,
    /// 0-based upgrade level (`0..=15`); overridden when `auto_scale_level = true`.
    pub weapon_level: u8,
    pub head_id: u16,
    pub body_id: u16,
    pub arm_id: u16,
    pub waist_id: u16,
    pub leg_id: u16,
    pub armor_level: u8,
    /// 0 = Male, 1 = Female
    pub gender: u8,
    /// 0 = Guild, 1 = Striker, 2 = Aerial, 3 = Adept, 4 = Valor, 5 = Alchemy
    pub style: u8,
    pub face: u8,
    pub hair: u8,
    /// Optional exact MHGU hunter body appearance & custom RGBA colors (from save slot).
    pub body_appearance: Option<BodyAppearance>,
    /// Optional `0-mhgu-sdk` extended weapon ID (bound via `mhgu::HunterPartyV1` when available,
    /// e.g. `22013` for Leila's Tonfa `w17`, `22014` for Graham's Magnet Spike `w16`).
    /// Falls back automatically to `(weapon_type, weapon_id, style)` if the extended weapon
    /// plugin or `HunterPartyV1` is not installed.
    pub ext_weapon_id: u16,
    /// Optional `0-mhgu-sdk` registered style ID (`0` = native style or independent weapon's style).
    pub ext_style_id: u16,
    /// Selected Hunting Style override (`Auto` = preset default, or Guild..Hagyoku).
    pub style_choice: StyleChoice,
    /// Equipped MHGU Hunter Art IDs (`1..=190`, `0` = empty/unused slot).
    pub hunter_arts: [u16; 3],
    /// Low 3 bits mark Hunter Art slots I/II/III as SP Arts.
    pub hunter_arts_sp: u8,
    /// True when this slot spawns the player's Custom Legend Rasta (`custom::CustomRastaProfile`).
    pub is_custom_rasta: bool,
}

impl RastaLoadout {
    pub const fn empty() -> Self {
        Self {
            enabled: false,
            name: [0u8; 32],
            role: RastaRole::Support,
            weapon_type: 1,
            weapon_id: 1,
            weapon_level: 0,
            head_id: 1,
            body_id: 1,
            arm_id: 1,
            waist_id: 1,
            leg_id: 1,
            armor_level: 0,
            gender: 1,
            style: 0,
            face: 0,
            hair: 0,
            body_appearance: None,
            ext_weapon_id: 0,
            ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
        }
    }

    pub fn set_name_bytes(&mut self, src: &[u8]) {
        self.name = [0u8; 32];
        let n = core::cmp::min(src.len(), 31);
        self.name[..n].copy_from_slice(&src[..n]);
    }

    pub fn name_str(&self) -> &str {
        let len = self.name.iter().position(|&b| b == 0).unwrap_or(self.name.len());
        core::str::from_utf8(&self.name[..len]).unwrap_or("Rasta")
    }
}

const fn make_name(s: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    let mut i = 0;
    while i < s.len() && i < 31 {
        out[i] = s[i];
        i += 1;
    }
    out
}

const fn preset_name(cn: &[u8], en: &[u8]) -> [u8; 32] {
    if crate::LANG_EN {
        make_name(en)
    } else {
        make_name(cn)
    }
}

/// 1. Flora (芙萝拉) — Iconic MHF-Z SnS Legend Rasta (Support / Lifepowder)
/// Authentic MHF-Z set + HD PC Face + Hair + Signature SnS (`wf573`) ported to ID 1401 / w01 ID 270
pub const PRESET_FLORA: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("芙萝拉".as_bytes(), b"Flora"),
    role: RastaRole::Support,
    weapon_type: 1, // Sword & Shield
    weapon_id: 254,
    weapon_level: 8,
    head_id: 30001,
    body_id: 30001,
    arm_id: 30001,
    waist_id: 30001,
    leg_id: 30001,
    armor_level: 8,
    gender: 1, // Female
    style: 0,  // Guild
    face: 2,
    hair: 5,
    body_appearance: None,
    ext_weapon_id: 0,
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 2. Edward (爱德华) — Iconic MHF-Z LS Legend Rasta (Vanguard / Spirit Combos)
/// Authentic MHF-Z set + HD PC Face + Hair + Signature LS (`we825`) ported to ID 30002 / w07 ID 252
pub const PRESET_EDWARD: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("爱德华".as_bytes(), b"Edward"),
    role: RastaRole::Vanguard,
    weapon_type: 7, // Long Sword
    weapon_id: 254,
    weapon_level: 8,
    head_id: 30002,
    body_id: 30002,
    arm_id: 30002,
    waist_id: 30002,
    leg_id: 30002,
    armor_level: 8,
    gender: 0, // Male
    style: 0,  // Guild
    face: 1,
    hair: 3,
    body_appearance: None,
    ext_weapon_id: 0,
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 3. Frau (芙劳) — Iconic MHF-Z DB Legend Rasta (Rush / Demon Flurry)
/// Authentic MHF-Z set + HD PC Face + Hair + Signature DB (`wf291`) ported to ID 30003 / w11 ID 252
pub const PRESET_FRAU: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("芙劳".as_bytes(), b"Frau"),
    role: RastaRole::Rush,
    weapon_type: 11, // Dual Blades
    weapon_id: 254,
    weapon_level: 8,
    head_id: 30003,
    body_id: 30003,
    arm_id: 30003,
    waist_id: 30003,
    leg_id: 30003,
    armor_level: 8,
    gender: 1, // Female
    style: 0,  // Guild
    face: 3,
    hair: 8,
    body_appearance: None,
    ext_weapon_id: 0,
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 4. Reira (蕾拉) — Iconic MHF-Z GS Legend Rasta (Heavy / Draw Charge)
/// Authentic MHF-Z set + HD PC Face + Hair + Signature GS (`wf081`) ported to ID 30004 / w00 ID 252
pub const PRESET_REIRA: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("蕾拉".as_bytes(), b"Reira"),
    role: RastaRole::Heavy,
    weapon_type: 0, // Great Sword
    weapon_id: 254,
    weapon_level: 8,
    head_id: 30004,
    body_id: 30004,
    arm_id: 30004,
    waist_id: 30004,
    leg_id: 30004,
    armor_level: 8,
    gender: 1, // Female
    style: 0,  // Guild
    face: 4,
    hair: 10,
    body_appearance: None,
    ext_weapon_id: 0,
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 5. Gineru (吉内鲁) — Iconic MHF-Z Lance Legend Rasta (Tank / Guard Poke)
/// Authentic MHF-Z set + HD PC Face + Hair + Signature Lance (`wf292`) ported to ID 30005 / w03 ID 252
pub const PRESET_GINERU: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("吉内鲁".as_bytes(), b"Gineru"),
    role: RastaRole::Tank,
    weapon_type: 3, // Lance
    weapon_id: 254,
    weapon_level: 8,
    head_id: 30005,
    body_id: 30005,
    arm_id: 30005,
    waist_id: 30005,
    leg_id: 30005,
    armor_level: 8,
    gender: 0, // Male
    style: 0,  // Guild
    face: 5,
    hair: 2,
    body_appearance: None,
    ext_weapon_id: 0,
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 6. Chilka (奇尔卡) — Iconic MHF-Z HH Legend Rasta (Horn / Buff + Support)
/// Authentic MHF-Z set + HD PC Face + Hair + Signature HH (`wg832`) ported to ID 30006 / w12 ID 252
pub const PRESET_CHILKA: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("奇尔卡".as_bytes(), b"Chilka"),
    role: RastaRole::Horn,
    weapon_type: 12, // Hunting Horn
    weapon_id: 254,
    weapon_level: 8,
    head_id: 30006,
    body_id: 30006,
    arm_id: 30006,
    waist_id: 30006,
    leg_id: 30006,
    armor_level: 8,
    gender: 1, // Female
    style: 0,  // Guild
    face: 1,
    hair: 12,
    body_appearance: None,
    ext_weapon_id: 0,
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 7. Taizo (泰藏) — Iconic MHF-Z Hammer Legend Rasta (KO / Charge Uppercut)
/// Authentic MHF-Z set + HD PC Face + Hair + Signature Hammer (`wg259`) ported to ID 30007 / w02 ID 252
pub const PRESET_TAIZO: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("泰藏".as_bytes(), b"Taizo"),
    role: RastaRole::Ko,
    weapon_type: 2, // Hammer
    weapon_id: 254,
    weapon_level: 8,
    head_id: 30007,
    body_id: 30007,
    arm_id: 30007,
    waist_id: 30007,
    leg_id: 30007,
    armor_level: 8,
    gender: 0, // Male
    style: 0,  // Guild
    face: 6,
    hair: 1,
    body_appearance: None,
    ext_weapon_id: 0,
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 8. Keith (基斯) — Official MHF-Z Gunlance Legend Rasta (Gunlance / Shelling & Full Burst)
/// Authentic MHF-Z set + HD PC Face + Hair + Signature Gunlance (`wf786`) ported to ID 30008 / w09 ID 252
pub const PRESET_KEITH: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("基斯".as_bytes(), b"Keith"),
    role: RastaRole::Gunlance,
    weapon_type: 9, // Gunlance
    weapon_id: 254,
    weapon_level: 8,
    head_id: 30008,
    body_id: 30008,
    arm_id: 30008,
    waist_id: 30008,
    leg_id: 30008,
    armor_level: 8,
    gender: 0, // Male
    style: 0,  // Guild
    face: 1,
    hair: 1,
    body_appearance: None,
    ext_weapon_id: 0,
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 9. Chloe (克洛艾) — Official MHF-Z Switch Axe Legend Rasta (Switch Axe / Sword Morph)
/// Authentic MHF-Z set + HD PC Face + Hair + Signature Switch Axe (`wk026`) ported to ID 30009 / w08 ID 252
pub const PRESET_CHLOE: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("克洛艾".as_bytes(), b"Chloe"),
    role: RastaRole::SwitchAxe,
    weapon_type: 8, // Switch Axe
    weapon_id: 254,
    weapon_level: 8,
    head_id: 30009,
    body_id: 30009,
    arm_id: 30009,
    waist_id: 30009,
    leg_id: 30009,
    armor_level: 8,
    gender: 1, // Female
    style: 0,  // Guild
    face: 2,
    hair: 4,
    body_appearance: None,
    ext_weapon_id: 0,
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 10. Tiala (蒂亚拉) — Official MHF-Z Light Bowgun Legend Rasta (Gunner / Mobile Rapid Fire)
/// Authentic MHF-Z set + HD PC Face + Hat + Signature LBG (`wg899`) ported to ID 30010 / w06 ID 252
pub const PRESET_TIALA: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("蒂亚拉".as_bytes(), b"Tiala"),
    role: RastaRole::Gunner,
    weapon_type: 6, // Light Bowgun
    weapon_id: 254,
    weapon_level: 8,
    head_id: 30010,
    body_id: 30010,
    arm_id: 30010,
    waist_id: 30010,
    leg_id: 30010,
    armor_level: 8,
    gender: 1, // Female
    style: 0,  // Guild
    face: 3,
    hair: 5,
    body_appearance: None,
    ext_weapon_id: 0,
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 11. Yuwel (尤维尔) — Official MHF-Z Heavy Bowgun Legend Rasta (Gunner / Heavy Firepower)
/// Authentic MHF-Z set + HD PC Face + Hair + Signature HBG (`wg898`) ported to ID 30011 / w04 ID 252
pub const PRESET_YUWEL: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("尤维尔".as_bytes(), b"Yuwel"),
    role: RastaRole::Gunner,
    weapon_type: 4, // Heavy Bowgun
    weapon_id: 254,
    weapon_level: 8,
    head_id: 30011,
    body_id: 30011,
    arm_id: 30011,
    waist_id: 30011,
    leg_id: 30011,
    armor_level: 8,
    gender: 1, // Female
    style: 0,  // Guild
    face: 3,
    hair: 6,
    body_appearance: None,
    ext_weapon_id: 0,
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 12. Natasha (娜塔莎) — Official MHF-Z Bow Legend Rasta (Archer / Rapid Charge & Power Shot)
/// Authentic MHF-Z set + HD PC Face + Hair + Signature Bow (`wg895`) ported to ID 30012 / w10 ID 252
pub const PRESET_NATASHA: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("娜塔莎".as_bytes(), b"Natasha"),
    role: RastaRole::Archer,
    weapon_type: 10, // Bow
    weapon_id: 254,
    weapon_level: 8,
    head_id: 30012,
    body_id: 30012,
    arm_id: 30012,
    waist_id: 30012,
    leg_id: 30012,
    armor_level: 8,
    gender: 1, // Female
    style: 0,  // Guild
    face: 2,
    hair: 7,
    body_appearance: None,
    ext_weapon_id: 0,
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 13. Leila (莱拉) — Official MHF-Z Tonfa Legend Rasta (Aerial Tonfa / Dual-Hand Vault Flurry)
/// Authentic MHF-Z set + HD PC Face + Hair + Paired Tonfas (`wi151`) ported to ID 30013 / w11 ID 253
pub const PRESET_LEILA: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("莱拉".as_bytes(), b"Leila"),
    role: RastaRole::Tonfa,
    weapon_type: 11, // Aerial Dual Blades carrier (paired Tonfa models)
    weapon_id: 255,
    weapon_level: 8,
    head_id: 30013,
    body_id: 30013,
    arm_id: 30013,
    waist_id: 30013,
    leg_id: 30013,
    armor_level: 8,
    gender: 1, // Female
    style: 2,  // Aerial Style (vaulting mid-air Tonfa strikes!)
    face: 4,
    hair: 8,
    body_appearance: None,
    ext_weapon_id: 22013, // w17 Leila's signature Tonfa (via HunterPartyV1 + 1-frontier-weapons)
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 14. Graham (格拉汉姆) — Official MHF-Z Magnet Spike Legend Rasta (Heavy Magnet Slams & KO)
/// Authentic MHF-Z set + HD PC Face + Hair + Signature Magnet Spike (`wk566`) ported to ID 30014 / w02 ID 253
pub const PRESET_GRAHAM: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("格拉汉姆".as_bytes(), b"Graham"),
    role: RastaRole::Magnet,
    weapon_type: 2, // Hammer carrier (authentic Magnet Spike model)
    weapon_id: 255,
    weapon_level: 8,
    head_id: 30014,
    body_id: 30014,
    arm_id: 30014,
    waist_id: 30014,
    leg_id: 30014,
    armor_level: 8,
    gender: 0, // Male
    style: 0,  // Guild
    face: 5,
    hair: 2,
    body_appearance: None,
    ext_weapon_id: 22014, // w16 Graham's signature Magnet Spike (via HunterPartyV1 + 1-frontier-weapons)
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 15. Taunie Li (李翔) — MHXR Accel Axe Companion Hunter (Jet Slashes, Burst Charge & Full Burst)
/// Exact Save Slot #3 body/face/hair/voice/RGBA colors + Shadow Ops armor (30015) + Expedition Special Accel Axe (w18 22015).
pub const PRESET_TAUNIE_LI: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("李翔".as_bytes(), b"Taunie Li"),
    role: RastaRole::AccelAxe,
    weapon_type: 8, // Switch Axe native fallback if `4-xr-weapons` is not installed
    weapon_id: 254,
    weapon_level: 8,
    head_id: 30015,
    body_id: 30015,
    arm_id: 30015,
    waist_id: 30015,
    leg_id: 30015,
    armor_level: 8,
    gender: 0, // Male (Save Slot #3)
    style: 0,  // Guild
    face: 12,
    hair: 20,
    body_appearance: Some(BodyAppearance {
        voice: 0x14,     // Voice 20
        eye_color: 0x02, // Eye color 2
        innerwear: 0x00, // Innerwear 0
        part5: 0x14,     // Hair 20 (Save +0x23b4d)
        part6: 0x0c,     // Face 12 (Save +0x23b4e)
        features: 0x01,  // Feature 1 (Save +0x23b4f)
        // [skin #e9d6cc, hair #e93c6b, features #bb1536, clothing #8ba150]
        colors: [0xffcc_d6e9, 0xff6b_3ce9, 0xff36_15bb, 0xff50_a18b],
    }),
    ext_weapon_id: 22015, // w18 Expedition Special Accel Axe (via HunterPartyV1 + 4-xr-weapons)
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 16. Master Utsushi (倪泰) — MHRise Sunbreak Follower Charge Blade Hunter
/// Ported MHRise Follower model (`m/pl604` + `npc103_00_face`, ID 30016) + Zinogre Charge Blade (`C_Axe079`, w14 ID 252).
pub const PRESET_UTSUSHI: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("倪泰".as_bytes(), b"Utsushi"),
    role: RastaRole::ChargeBlade,
    weapon_type: 14, // Charge Blade
    weapon_id: 254,  // Ported MHRise Zinogre CB (真・王牙盾斧【轰天】 / Oppressor's Thunderclap)
    weapon_level: 8,
    head_id: 30016,
    body_id: 30016,
    arm_id: 30016,
    waist_id: 30016,
    leg_id: 30016,
    armor_level: 8,
    gender: 0, // Male
    style: 0,  // Guild
    face: 1,
    hair: 1,
    body_appearance: None,
    ext_weapon_id: 0,
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

/// 17. Nero (尼禄) — DMC4 Special Edition Insect Glaive Hunter
/// Ported DMC4SE Standard Nero (`plmod_pl000.arc`, ID 30017) + Hellblade Glavenus IG (`arc\weapon\w13\095`, w13 ID 252).
pub const PRESET_NERO: RastaLoadout = RastaLoadout {
    enabled: true,
    name: preset_name("尼禄".as_bytes(), b"Nero"),
    role: RastaRole::InsectGlaive,
    weapon_type: 13, // Insect Glaive
    weapon_id: 254,  // Hellblade Glavenus IG (烬灭旋棍 / Ashen Helldait)
    weapon_level: 8,
    head_id: 30017,
    body_id: 30017,
    arm_id: 30017,
    waist_id: 30017,
    leg_id: 30017,
    armor_level: 8,
    gender: 0, // Male
    style: 0,  // Guild
    face: 1,
    hair: 1,
    body_appearance: None,
    ext_weapon_id: 0,
    ext_style_id: 0,
    style_choice: StyleChoice::Auto,
    hunter_arts: [0; 3],
    hunter_arts_sp: 0,
    is_custom_rasta: false,
};

pub fn preset_by_name(name: &str) -> Option<RastaLoadout> {
    if eq_ignore_ascii_case(name, "flora") {
        Some(PRESET_FLORA)
    } else if eq_ignore_ascii_case(name, "edward") {
        Some(PRESET_EDWARD)
    } else if eq_ignore_ascii_case(name, "frau") {
        Some(PRESET_FRAU)
    } else if eq_ignore_ascii_case(name, "reira") {
        Some(PRESET_REIRA)
    } else if eq_ignore_ascii_case(name, "gineru") {
        Some(PRESET_GINERU)
    } else if eq_ignore_ascii_case(name, "chilka") {
        Some(PRESET_CHILKA)
    } else if eq_ignore_ascii_case(name, "taizo") {
        Some(PRESET_TAIZO)
    } else if eq_ignore_ascii_case(name, "keith") {
        Some(PRESET_KEITH)
    } else if eq_ignore_ascii_case(name, "chloe") {
        Some(PRESET_CHLOE)
    } else if eq_ignore_ascii_case(name, "tiala") {
        Some(PRESET_TIALA)
    } else if eq_ignore_ascii_case(name, "yuwel") {
        Some(PRESET_YUWEL)
    } else if eq_ignore_ascii_case(name, "natasha") {
        Some(PRESET_NATASHA)
    } else if eq_ignore_ascii_case(name, "leila") {
        Some(PRESET_LEILA)
    } else if eq_ignore_ascii_case(name, "graham") {
        Some(PRESET_GRAHAM)
    } else if eq_ignore_ascii_case(name, "taunie")
        || eq_ignore_ascii_case(name, "taunie_li")
        || eq_ignore_ascii_case(name, "lixiang")
    {
        Some(PRESET_TAUNIE_LI)
    } else if eq_ignore_ascii_case(name, "utsushi") || eq_ignore_ascii_case(name, "nitai") {
        Some(PRESET_UTSUSHI)
    } else if eq_ignore_ascii_case(name, "nero") || eq_ignore_ascii_case(name, "nilu") {
        Some(PRESET_NERO)
    } else {
        None
    }
}

pub fn role_by_name(name: &str) -> Option<RastaRole> {
    if eq_ignore_ascii_case(name, "support") {
        Some(RastaRole::Support)
    } else if eq_ignore_ascii_case(name, "vanguard") {
        Some(RastaRole::Vanguard)
    } else if eq_ignore_ascii_case(name, "rush") {
        Some(RastaRole::Rush)
    } else if eq_ignore_ascii_case(name, "heavy") {
        Some(RastaRole::Heavy)
    } else if eq_ignore_ascii_case(name, "tank") {
        Some(RastaRole::Tank)
    } else if eq_ignore_ascii_case(name, "horn") {
        Some(RastaRole::Horn)
    } else if eq_ignore_ascii_case(name, "ko") {
        Some(RastaRole::Ko)
    } else if eq_ignore_ascii_case(name, "gunlance") {
        Some(RastaRole::Gunlance)
    } else if eq_ignore_ascii_case(name, "switchaxe") {
        Some(RastaRole::SwitchAxe)
    } else if eq_ignore_ascii_case(name, "gunner") {
        Some(RastaRole::Gunner)
    } else if eq_ignore_ascii_case(name, "archer") {
        Some(RastaRole::Archer)
    } else if eq_ignore_ascii_case(name, "tonfa") {
        Some(RastaRole::Tonfa)
    } else if eq_ignore_ascii_case(name, "magnet") {
        Some(RastaRole::Magnet)
    } else if eq_ignore_ascii_case(name, "accelaxe") || eq_ignore_ascii_case(name, "accel") {
        Some(RastaRole::AccelAxe)
    } else if eq_ignore_ascii_case(name, "chargeblade") || eq_ignore_ascii_case(name, "cb") {
        Some(RastaRole::ChargeBlade)
    } else if eq_ignore_ascii_case(name, "insectglaive")
        || eq_ignore_ascii_case(name, "ig")
        || eq_ignore_ascii_case(name, "glaive")
    {
        Some(RastaRole::InsectGlaive)
    } else {
        None
    }
}

pub fn weapon_type_by_name(name: &str) -> Option<u8> {
    if eq_ignore_ascii_case(name, "gs") || eq_ignore_ascii_case(name, "greatsword") {
        Some(0)
    } else if eq_ignore_ascii_case(name, "sns") || eq_ignore_ascii_case(name, "swordandshield") {
        Some(1)
    } else if eq_ignore_ascii_case(name, "hammer") || eq_ignore_ascii_case(name, "ham") {
        Some(2)
    } else if eq_ignore_ascii_case(name, "lance") || eq_ignore_ascii_case(name, "lan") {
        Some(3)
    } else if eq_ignore_ascii_case(name, "hbg") || eq_ignore_ascii_case(name, "heavybowgun") {
        Some(4)
    } else if eq_ignore_ascii_case(name, "lbg") || eq_ignore_ascii_case(name, "lightbowgun") {
        Some(6)
    } else if eq_ignore_ascii_case(name, "ls") || eq_ignore_ascii_case(name, "longsword") {
        Some(7)
    } else if eq_ignore_ascii_case(name, "sa") || eq_ignore_ascii_case(name, "switchaxe") {
        Some(8)
    } else if eq_ignore_ascii_case(name, "gl") || eq_ignore_ascii_case(name, "gunlance") {
        Some(9)
    } else if eq_ignore_ascii_case(name, "bow") {
        Some(10)
    } else if eq_ignore_ascii_case(name, "db") || eq_ignore_ascii_case(name, "dualblades") {
        Some(11)
    } else if eq_ignore_ascii_case(name, "hh") || eq_ignore_ascii_case(name, "huntinghorn") {
        Some(12)
    } else if eq_ignore_ascii_case(name, "ig") || eq_ignore_ascii_case(name, "insectglaive") {
        Some(13)
    } else if eq_ignore_ascii_case(name, "cb") || eq_ignore_ascii_case(name, "chargeblade") {
        Some(14)
    } else {
        None
    }
}

/// Returns true for supported weapon types (0,1,2,3,4,6,7,8,9,10,11,12,13,14).
pub fn is_supported_weapon_type(wt: u8) -> bool {
    matches!(wt, 0 | 1 | 2 | 3 | 4 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 13 | 14)
}

#[inline]
pub fn eq_ignore_ascii_case(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .all(|(x, y)| x.to_ascii_lowercase() == y.to_ascii_lowercase())
}
