//! Pure `no_std` INI parser + savedata squad persistence for Legend Rasta.
//!
//! Config layering order:
//! 1. Built-in defaults (`GlobalConfig::default_config()`).
//! 2. `<romfs>:/nativeNX/legend_rasta.ini` (user-editable base config & custom hunter loadouts).
//! 3. `<savedata>:/legend_rasta_squad.ini` (squad choices saved in-game from the House / Prep Area
//!    Item Box "传奇赖狩人" menu).

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::custom;
use crate::offsets::*;
use crate::presets::*;
use crate::styles::{StyleChoice, default_hunter_arts, is_art_valid_for_weapon};

pub const MAX_RASTA_SLOTS: usize = 3; // sPlayer slots 1, 2, 3
const INI_MAX_BYTES: usize = 8192;

/// Selectable squad entry in the in-game Item Box menu (all 14 MHF-Z Legend Rastas + Custom + Off).
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum SlotChoice {
    Flora,
    Edward,
    Frau,
    Reira,
    Gineru,
    Chilka,
    Taizo,
    Keith,
    Chloe,
    Tiala,
    Yuwel,
    Natasha,
    Leila,
    Graham,
    TaunieLi,
    Utsushi,
    Nero,
    CustomRasta,
    CustomIni,
    Off,
}

impl SlotChoice {
    pub const ALL: [SlotChoice; 20] = [
        SlotChoice::Flora,
        SlotChoice::Edward,
        SlotChoice::Frau,
        SlotChoice::Reira,
        SlotChoice::Gineru,
        SlotChoice::Chilka,
        SlotChoice::Taizo,
        SlotChoice::Keith,
        SlotChoice::Chloe,
        SlotChoice::Tiala,
        SlotChoice::Yuwel,
        SlotChoice::Natasha,
        SlotChoice::Leila,
        SlotChoice::Graham,
        SlotChoice::TaunieLi,
        SlotChoice::Utsushi,
        SlotChoice::Nero,
        SlotChoice::CustomIni,
        SlotChoice::CustomRasta,
        SlotChoice::Off,
    ];

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        let idx = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(idx + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    pub fn key_str(self) -> &'static str {
        match self {
            SlotChoice::Flora => "flora",
            SlotChoice::Edward => "edward",
            SlotChoice::Frau => "frau",
            SlotChoice::Reira => "reira",
            SlotChoice::Gineru => "gineru",
            SlotChoice::Chilka => "chilka",
            SlotChoice::Taizo => "taizo",
            SlotChoice::Keith => "keith",
            SlotChoice::Chloe => "chloe",
            SlotChoice::Tiala => "tiala",
            SlotChoice::Yuwel => "yuwel",
            SlotChoice::Natasha => "natasha",
            SlotChoice::Leila => "leila",
            SlotChoice::Graham => "graham",
            SlotChoice::TaunieLi => "taunie",
            SlotChoice::Utsushi => "utsushi",
            SlotChoice::Nero => "nero",
            SlotChoice::CustomRasta => "custom_rasta",
            SlotChoice::CustomIni => "custom",
            SlotChoice::Off => "off",
        }
    }

    pub const PICKER_ORDER: [SlotChoice; 20] = [
        SlotChoice::Off,
        SlotChoice::Flora,
        SlotChoice::Edward,
        SlotChoice::Frau,
        SlotChoice::Reira,
        SlotChoice::Gineru,
        SlotChoice::Chilka,
        SlotChoice::Taizo,
        SlotChoice::Keith,
        SlotChoice::Chloe,
        SlotChoice::Tiala,
        SlotChoice::Yuwel,
        SlotChoice::Natasha,
        SlotChoice::Leila,
        SlotChoice::Graham,
        SlotChoice::TaunieLi,
        SlotChoice::Utsushi,
        SlotChoice::Nero,
        SlotChoice::CustomIni,
        SlotChoice::CustomRasta,
    ];

    pub fn short_label(self) -> &'static str {
        if crate::LANG_EN {
            match self {
                SlotChoice::Flora => "Flora (SnS)",
                SlotChoice::Edward => "Edward (LS)",
                SlotChoice::Frau => "Frau (DB)",
                SlotChoice::Reira => "Reira (GS)",
                SlotChoice::Gineru => "Gineru (Lan)",
                SlotChoice::Chilka => "Chilka (HH)",
                SlotChoice::Taizo => "Taizo (Ham)",
                SlotChoice::Keith => "Keith (GL)",
                SlotChoice::Chloe => "Chloe (SA)",
                SlotChoice::Tiala => "Tiala (LBG)",
                SlotChoice::Yuwel => "Yuwel (HBG)",
                SlotChoice::Natasha => "Natasha (Bow)",
                SlotChoice::Leila => "Leila (Tonfa)",
                SlotChoice::Graham => "Graham (Mag)",
                SlotChoice::TaunieLi => "Taunie Li (AX)",
                SlotChoice::Utsushi => "Utsushi (CB)",
                SlotChoice::Nero => "Nero (IG)",
                SlotChoice::CustomRasta => "Custom Rasta",
                SlotChoice::CustomIni => "Custom (INI)",
                SlotChoice::Off => "Off",
            }
        } else {
            // Avoid U+00B7 ('·') which is missing in MHGU's native Chinese font (renders as '?').
            match self {
                SlotChoice::Flora => "芙萝拉(片手)",
                SlotChoice::Edward => "爱德华(太刀)",
                SlotChoice::Frau => "芙劳(双剑)",
                SlotChoice::Reira => "蕾拉(大剑)",
                SlotChoice::Gineru => "吉内鲁(长枪)",
                SlotChoice::Chilka => "奇尔卡(笛)",
                SlotChoice::Taizo => "泰藏(大锤)",
                SlotChoice::Keith => "基斯(铳枪)",
                SlotChoice::Chloe => "克洛艾(斩斧)",
                SlotChoice::Tiala => "蒂亚拉(轻弩)",
                SlotChoice::Yuwel => "尤维尔(重弩)",
                SlotChoice::Natasha => "娜塔莎(弓)",
                SlotChoice::Leila => "莱拉(穿龙棍)",
                SlotChoice::Graham => "格拉汉姆(磁锤)",
                SlotChoice::TaunieLi => "李翔(爆速斧)",
                SlotChoice::Utsushi => "倪泰(盾斧)",
                SlotChoice::Nero => "尼禄(虫棍)",
                SlotChoice::CustomRasta => "自定义赖狩人",
                SlotChoice::CustomIni => "自定义(INI)",
                SlotChoice::Off => "休战",
            }
        }
    }

    pub fn picker_label(self) -> &'static str {
        if crate::LANG_EN {
            match self {
                SlotChoice::Off => "Off (Bench)",
                SlotChoice::CustomRasta => "Custom Rasta",
                SlotChoice::Flora => "Flora - SnS/Heal",
                SlotChoice::Edward => "Edward - LS",
                SlotChoice::Frau => "Frau - DB",
                SlotChoice::Reira => "Reira - GS",
                SlotChoice::Gineru => "Gineru - Lance",
                SlotChoice::Chilka => "Chilka - HH/Heal",
                SlotChoice::Taizo => "Taizo - Hammer",
                SlotChoice::Keith => "Keith - Gunlance",
                SlotChoice::Chloe => "Chloe - SwAxe",
                SlotChoice::Tiala => "Tiala - LBG",
                SlotChoice::Yuwel => "Yuwel - HBG",
                SlotChoice::Natasha => "Natasha - Bow",
                SlotChoice::Leila => "Leila - Tonfa",
                SlotChoice::Graham => "Graham - Magnet",
                SlotChoice::TaunieLi => "Taunie Li - Accel Axe",
                SlotChoice::Utsushi => "Utsushi - Charge Blade",
                SlotChoice::Nero => "Nero - Insect Glaive",
                SlotChoice::CustomIni => "Custom (INI)",
            }
        } else {
            // Strictly use MHGU native Chinese font-safe separators (' - ' and parentheses).
            match self {
                SlotChoice::Off => "休战 (不出战)",
                SlotChoice::CustomRasta => "自定义赖狩人",
                SlotChoice::Flora => "芙萝拉 - 片手(治疗)",
                SlotChoice::Edward => "爱德华 - 太刀(前锋)",
                SlotChoice::Frau => "芙劳 - 双剑(突击)",
                SlotChoice::Reira => "蕾拉 - 大剑(重击)",
                SlotChoice::Gineru => "吉内鲁 - 长枪(防御)",
                SlotChoice::Chilka => "奇尔卡 - 笛(治疗)",
                SlotChoice::Taizo => "泰藏 - 大锤(打晕)",
                SlotChoice::Keith => "基斯 - 铳枪(炮击)",
                SlotChoice::Chloe => "克洛艾 - 斩斧(剑击)",
                SlotChoice::Tiala => "蒂亚拉 - 轻弩(游击)",
                SlotChoice::Yuwel => "尤维尔 - 重弩(火力)",
                SlotChoice::Natasha => "娜塔莎 - 弓(连射)",
                SlotChoice::Leila => "莱拉 - 穿龙棍(空战)",
                SlotChoice::Graham => "格拉汉姆 - 磁斩锤",
                SlotChoice::TaunieLi => "李翔 - 爆速斧(喷射)",
                SlotChoice::Utsushi => "倪泰 - 盾斧(超解)",
                SlotChoice::Nero => "尼禄 - 操虫棍(烬灭)",
                SlotChoice::CustomIni => "自定义 - 沿用INI",
            }
        }
    }

    /// Returns `(weapon_type, is_independent_ext)` for UI style/art filtering.
    pub fn weapon_profile(self, custom_prof: &custom::CustomRastaProfile) -> (u8, bool) {
        match self {
            SlotChoice::CustomRasta => (custom_prof.weapon_type, custom_prof.is_independent_ext()),
            SlotChoice::Off | SlotChoice::CustomIni => (0, false),
            _ => {
                if let Some(p) = preset_by_name(self.key_str()) {
                    (p.weapon_type, p.ext_weapon_id != 0)
                } else {
                    (0, false)
                }
            }
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        if eq_ignore_ascii_case(s, "flora") {
            Some(SlotChoice::Flora)
        } else if eq_ignore_ascii_case(s, "edward") {
            Some(SlotChoice::Edward)
        } else if eq_ignore_ascii_case(s, "frau") {
            Some(SlotChoice::Frau)
        } else if eq_ignore_ascii_case(s, "reira") {
            Some(SlotChoice::Reira)
        } else if eq_ignore_ascii_case(s, "gineru") {
            Some(SlotChoice::Gineru)
        } else if eq_ignore_ascii_case(s, "chilka") {
            Some(SlotChoice::Chilka)
        } else if eq_ignore_ascii_case(s, "taizo") {
            Some(SlotChoice::Taizo)
        } else if eq_ignore_ascii_case(s, "keith") {
            Some(SlotChoice::Keith)
        } else if eq_ignore_ascii_case(s, "chloe") {
            Some(SlotChoice::Chloe)
        } else if eq_ignore_ascii_case(s, "tiala") {
            Some(SlotChoice::Tiala)
        } else if eq_ignore_ascii_case(s, "yuwel") {
            Some(SlotChoice::Yuwel)
        } else if eq_ignore_ascii_case(s, "natasha") {
            Some(SlotChoice::Natasha)
        } else if eq_ignore_ascii_case(s, "leila") {
            Some(SlotChoice::Leila)
        } else if eq_ignore_ascii_case(s, "graham") {
            Some(SlotChoice::Graham)
        } else if eq_ignore_ascii_case(s, "taunie")
            || eq_ignore_ascii_case(s, "taunie_li")
            || eq_ignore_ascii_case(s, "lixiang")
        {
            Some(SlotChoice::TaunieLi)
        } else if eq_ignore_ascii_case(s, "utsushi") || eq_ignore_ascii_case(s, "nitai") {
            Some(SlotChoice::Utsushi)
        } else if eq_ignore_ascii_case(s, "nero") || eq_ignore_ascii_case(s, "nilu") {
            Some(SlotChoice::Nero)
        } else if eq_ignore_ascii_case(s, "custom_rasta") || eq_ignore_ascii_case(s, "my_rasta") {
            Some(SlotChoice::CustomRasta)
        } else if eq_ignore_ascii_case(s, "custom") {
            Some(SlotChoice::CustomIni)
        } else if eq_ignore_ascii_case(s, "off") || eq_ignore_ascii_case(s, "none") {
            Some(SlotChoice::Off)
        } else {
            None
        }
    }
}

/// Overall Legend Rasta balance & power preset selectable in the Item Box, Forge ImGui, and INI.
///
/// - `Follower` (default): Sunbreak Follower / MHF-Z balanced feel — dynamic party-scaled AI
///   damage (`45%` for 1 Rasta, `35%` each for 2, `25%` each for 3), `100%` damage taken, `25s`
///   no-cart down recovery, and `3` Lifepowders/Dusts per Rasta per quest.
/// - `Standard`: `55%` AI damage, `85%` damage taken, `20s` down recovery, `5` powders/quest.
/// - `Classic`: Uncapped `100%` AI damage, `75%` damage taken, `15s` recovery, unlimited powders.
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum PowerTier {
    Follower,
    Standard,
    Classic,
}

impl PowerTier {
    pub const ALL: [PowerTier; 3] = [PowerTier::Follower, PowerTier::Standard, PowerTier::Classic];

    pub fn next(self) -> Self {
        match self {
            PowerTier::Follower => PowerTier::Standard,
            PowerTier::Standard => PowerTier::Classic,
            PowerTier::Classic => PowerTier::Follower,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            PowerTier::Follower => PowerTier::Classic,
            PowerTier::Standard => PowerTier::Follower,
            PowerTier::Classic => PowerTier::Standard,
        }
    }

    pub fn key_str(self) -> &'static str {
        match self {
            PowerTier::Follower => "follower",
            PowerTier::Standard => "standard",
            PowerTier::Classic => "classic",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        if eq_ignore_ascii_case(s, "follower") || eq_ignore_ascii_case(s, "ally") || s == "0" {
            Some(PowerTier::Follower)
        } else if eq_ignore_ascii_case(s, "standard") || eq_ignore_ascii_case(s, "normal") || s == "1" {
            Some(PowerTier::Standard)
        } else if eq_ignore_ascii_case(s, "classic")
            || eq_ignore_ascii_case(s, "unrestricted")
            || eq_ignore_ascii_case(s, "legacy")
            || s == "2"
        {
            Some(PowerTier::Classic)
        } else {
            None
        }
    }

    pub fn box_label(self) -> &'static [u8] {
        if crate::LANG_EN {
            match self {
                PowerTier::Follower => b"Power: Follower (45/35/25%)",
                PowerTier::Standard => b"Power: Standard (55%)",
                PowerTier::Classic => b"Power: Classic (100%)",
            }
        } else {
            match self {
                PowerTier::Follower => "强度：盟友(45/35/25%)".as_bytes(),
                PowerTier::Standard => "强度：标准(55%)".as_bytes(),
                PowerTier::Classic => "强度：无双(100%)".as_bytes(),
            }
        }
    }

    pub fn imgui_label(self) -> &'static str {
        if crate::LANG_EN {
            match self {
                PowerTier::Follower => "Follower (45/35/25% DMG, 100% Taken, 25s Down, 3 Powders)",
                PowerTier::Standard => "Standard (55% DMG, 85% Taken, 20s Down, 5 Powders)",
                PowerTier::Classic => "Classic (100% DMG, 75% Taken, 15s Down, Unlimited Powders)",
            }
        } else {
            match self {
                PowerTier::Follower => "盟友模式 (45/35/25%伤害 / 100%受伤 / 25秒倒地 / 3粉尘)",
                PowerTier::Standard => "标准模式 (55%伤害 / 85%受伤 / 20秒倒地 / 5粉尘)",
                PowerTier::Classic => "无双模式 (100%伤害 / 75%受伤 / 15秒倒地 / 无限粉尘)",
            }
        }
    }

    pub fn damage_dealt_pct(self, active_count: usize) -> i32 {
        match self {
            PowerTier::Follower => match active_count {
                0 | 1 => 45,
                2 => 35,
                _ => 25,
            },
            PowerTier::Standard => 55,
            PowerTier::Classic => 100,
        }
    }

    pub fn damage_taken_pct(self) -> i32 {
        match self {
            PowerTier::Follower => 100,
            PowerTier::Standard => 85,
            PowerTier::Classic => 75,
        }
    }

    pub fn recover_frames(self) -> f32 {
        match self {
            PowerTier::Follower => 750.0, // 25.0 sec @ 30 Hz
            PowerTier::Standard => 600.0, // 20.0 sec @ 30 Hz
            PowerTier::Classic => 450.0,  // 15.0 sec @ 30 Hz
        }
    }

    /// Per-Rasta Lifepowder/Dust of Life cap per quest (`0` = unlimited).
    pub fn max_heals_per_quest(self) -> u8 {
        match self {
            PowerTier::Follower => 3,
            PowerTier::Standard => 5,
            PowerTier::Classic => 0,
        }
    }
}

/// Compact squad selection editable directly in the House & Prep Area Item Box
/// and synchronized with the Forge ImGui panel.
#[derive(Copy, Clone, Eq, PartialEq)]
pub struct SquadSelection {
    pub count: usize,
    pub draw_aggro: bool,
    pub power_tier: PowerTier,
    pub choices: [SlotChoice; MAX_RASTA_SLOTS],
    pub styles: [StyleChoice; MAX_RASTA_SLOTS],
    /// Manual Hunter Art overrides per slot (`0` = auto curated default for weapon + style).
    pub arts: [[u16; 3]; MAX_RASTA_SLOTS],
    /// Optional SP bitmask override (`0` = auto default; Alchemy auto-sets `0b111`).
    pub sp_masks: [u8; MAX_RASTA_SLOTS],
}

impl SquadSelection {
    pub const fn default_off() -> Self {
        Self {
            count: 0,
            draw_aggro: true,
            power_tier: PowerTier::Follower,
            choices: [SlotChoice::Off; MAX_RASTA_SLOTS],
            styles: [StyleChoice::Auto; MAX_RASTA_SLOTS],
            arts: [[0; 3]; MAX_RASTA_SLOTS],
            sp_masks: [0; MAX_RASTA_SLOTS],
        }
    }

    pub fn from_config(cfg: &GlobalConfig) -> Self {
        let mut choices = cfg.slot_choices;
        for i in 0..MAX_RASTA_SLOTS {
            if i >= cfg.count || !cfg.slots[i].enabled {
                choices[i] = SlotChoice::Off;
            }
        }
        let mut sel = Self {
            count: cfg.count,
            draw_aggro: cfg.draw_aggro,
            power_tier: cfg.power_tier,
            choices,
            styles: cfg.slot_styles,
            arts: cfg.slot_arts,
            sp_masks: cfg.slot_sp_masks,
        };
        sel.enforce_unique();
        sel.sync_count();
        sel
    }

    /// Strictly prevents duplicate Legend Rastas (or duplicate CustomRasta) across slots 1..=3.
    pub fn enforce_unique(&mut self) {
        for i in 0..MAX_RASTA_SLOTS {
            let c = self.choices[i];
            if c == SlotChoice::Off || c == SlotChoice::CustomIni {
                continue;
            }
            for j in (i + 1)..MAX_RASTA_SLOTS {
                if self.choices[j] == c {
                    self.choices[j] = SlotChoice::Off;
                }
            }
        }
    }

    pub fn sync_count(&mut self) {
        self.enforce_unique();
        let any_active = self.choices.iter().any(|&c| c != SlotChoice::Off);
        self.count = if any_active { MAX_RASTA_SLOTS } else { 0 };
    }

    pub fn apply_to(&self, cfg: &mut GlobalConfig, custom_prof: &custom::CustomRastaProfile) {
        let mut dedup = *self;
        dedup.enforce_unique();
        let any_active = dedup.choices.iter().any(|&c| c != SlotChoice::Off);
        cfg.count = if any_active && dedup.count > 0 {
            core::cmp::min(dedup.count, MAX_RASTA_SLOTS)
        } else {
            0
        };
        cfg.draw_aggro = dedup.draw_aggro;
        cfg.power_tier = dedup.power_tier;
        cfg.slot_choices = dedup.choices;
        cfg.slot_styles = dedup.styles;
        cfg.slot_arts = dedup.arts;
        cfg.slot_sp_masks = dedup.sp_masks;

        for i in 0..MAX_RASTA_SLOTS {
            if i >= cfg.count {
                cfg.slots[i].enabled = false;
                continue;
            }
            match dedup.choices[i] {
                SlotChoice::Off => {
                    cfg.slots[i].enabled = false;
                    continue;
                }
                SlotChoice::CustomRasta => {
                    cfg.slots[i] = custom_prof.to_loadout(
                        dedup.styles[i],
                        dedup.arts[i],
                        dedup.sp_masks[i],
                    );
                    continue;
                }
                SlotChoice::CustomIni => {
                    cfg.slots[i].enabled = true;
                }
                choice => {
                    if let Some(p) = preset_by_name(choice.key_str()) {
                        cfg.slots[i] = p;
                    }
                }
            }

            // Apply per-slot Hunting Style override & Hunter Arts to preset/INI loadouts.
            let lo = &mut cfg.slots[i];
            let is_indep = lo.ext_weapon_id != 0;
            let style_choice = if dedup.styles[i].is_compatible(lo.weapon_type, is_indep) {
                dedup.styles[i]
            } else {
                StyleChoice::Auto
            };
            let (native_style, ext_style_id) =
                style_choice.resolve(lo.weapon_type, lo.style, lo.ext_style_id, is_indep);
            lo.style = native_style;
            lo.ext_style_id = ext_style_id;
            lo.style_choice = style_choice;

            let eff_style = style_choice.effective(native_style, ext_style_id);
            let cap = eff_style.art_slot_count(is_indep);
            let (auto_arts, auto_sp) = default_hunter_arts(lo.weapon_type, eff_style, is_indep);
            let mut arts = [0u16; 3];
            for k in 0..cap {
                let ov = dedup.arts[i][k];
                arts[k] = if ov != 0 && is_art_valid_for_weapon(ov, lo.weapon_type, is_indep) {
                    ov
                } else {
                    auto_arts[k]
                };
            }
            lo.hunter_arts = arts;
            lo.hunter_arts_sp = if dedup.sp_masks[i] != 0 {
                dedup.sp_masks[i] & 7
            } else {
                auto_sp
            };
        }
    }
}

struct ConfigCell<T>(UnsafeCell<T>);
unsafe impl<T> Sync for ConfigCell<T> {}

static CACHED_SQUAD: ConfigCell<SquadSelection> =
    ConfigCell(UnsafeCell::new(SquadSelection::default_off()));
static SQUAD_LOADED: AtomicBool = AtomicBool::new(false);
pub static REQ_SAVE_SQUAD: AtomicBool = AtomicBool::new(false);

pub fn cached_squad() -> SquadSelection {
    unsafe { *CACHED_SQUAD.0.get() }
}

pub fn set_cached_squad(sel: SquadSelection) {
    unsafe { *CACHED_SQUAD.0.get() = sel };
    SQUAD_LOADED.store(true, Ordering::Release);
}

pub unsafe fn ensure_squad_cached(base: u32) -> SquadSelection {
    if !SQUAD_LOADED.load(Ordering::Acquire) {
        let (cfg, _) = unsafe { load_config(base) };
        let sel = SquadSelection::from_config(&cfg);
        set_cached_squad(sel);
        return sel;
    }
    cached_squad()
}

pub unsafe fn process_deferred_squad_save(base: u32) {
    if !SQUAD_LOADED.load(Ordering::Acquire) {
        let _ = unsafe { ensure_squad_cached(base) };
    }
    if REQ_SAVE_SQUAD.swap(false, Ordering::AcqRel) {
        let sel = cached_squad();
        let _ = unsafe { save_squad_selection(base, &sel) };
    }
}

#[derive(Copy, Clone)]
pub struct GlobalConfig {
    pub enabled: bool,
    pub count: usize,
    pub spawn_delay_frames: f32,
    pub auto_scale_level: bool,
    pub power_tier: PowerTier,
    /// `0` = use `power_tier` (45/35/25%, 55%, or 100%); `1..=200` = explicit INI override.
    pub damage_dealt_pct_override: i32,
    /// `-1` = use `power_tier` (100/85/75%); `0..=200` = explicit INI override.
    pub damage_taken_pct_override: i32,
    pub no_cart: bool,
    /// `0.0` = use `power_tier` (25s/20s/15s); `>= 90.0` = explicit INI override.
    pub recover_frames_override: f32,
    /// `-1` = use `power_tier` (3/5/0); `0` = unlimited; `1..=99` = explicit per-Rasta cap.
    pub max_heals_override: i32,
    pub support_heal_pct: i32,
    pub support_heal_amount: i32,
    pub support_heal_cooldown_frames: f32,
    pub party_heal_stagger_frames: f32,
    pub auto_sharpness: bool,
    pub area_follow_delay_frames: f32,
    pub wait_player_engage: bool,
    pub draw_aggro: bool,
    pub slots: [RastaLoadout; MAX_RASTA_SLOTS],
    pub slot_choices: [SlotChoice; MAX_RASTA_SLOTS],
    pub slot_styles: [StyleChoice; MAX_RASTA_SLOTS],
    pub slot_arts: [[u16; 3]; MAX_RASTA_SLOTS],
    pub slot_sp_masks: [u8; MAX_RASTA_SLOTS],
}

impl GlobalConfig {
    pub const fn default_config() -> Self {
        Self {
            enabled: true,
            count: 0, // Off by default; enable in House/Prep Item Box ("传奇赖狩人") or legend_rasta.ini
            spawn_delay_frames: 60.0, // 2.0 sec @ 30 Hz
            auto_scale_level: true,
            power_tier: PowerTier::Follower,
            damage_dealt_pct_override: 0,
            damage_taken_pct_override: -1,
            no_cart: true,
            recover_frames_override: 0.0,
            max_heals_override: -1,
            support_heal_pct: 50,
            support_heal_amount: 50, // Authentic MHGU Lifepowder (+50 HP); Dust of Life heals +80 HP
            support_heal_cooldown_frames: 1500.0, // 50.0 sec per-healer cooldown (authentic item heal)
            party_heal_stagger_frames: 660.0, // 22.0 sec team-wide stagger
            auto_sharpness: true,
            area_follow_delay_frames: 75.0, // 2.5 sec @ 30 Hz
            wait_player_engage: true, // Wait until the player engages/hits the monster first
            draw_aggro: true, // Allow AI Rastas to draw monster aggro by default
            slots: [PRESET_FLORA, PRESET_EDWARD, PRESET_FRAU],
            slot_choices: [SlotChoice::Flora, SlotChoice::Edward, SlotChoice::Frau],
            slot_styles: [StyleChoice::Auto; MAX_RASTA_SLOTS],
            slot_arts: [[0; 3]; MAX_RASTA_SLOTS],
            slot_sp_masks: [0; MAX_RASTA_SLOTS],
        }
    }

    pub fn effective_damage_dealt_pct(&self, active_count: usize) -> i32 {
        if self.damage_dealt_pct_override > 0 {
            self.damage_dealt_pct_override.clamp(1, 200)
        } else {
            self.power_tier.damage_dealt_pct(active_count)
        }
    }

    pub fn effective_damage_taken_pct(&self) -> i32 {
        if self.damage_taken_pct_override >= 0 {
            self.damage_taken_pct_override.clamp(0, 200)
        } else {
            self.power_tier.damage_taken_pct()
        }
    }

    pub fn effective_recover_frames(&self) -> f32 {
        if self.recover_frames_override >= 90.0 {
            self.recover_frames_override
        } else {
            self.power_tier.recover_frames()
        }
    }

    /// Maximum Lifepowder / Dust of Life throws per Rasta per quest (`0` = unlimited).
    pub fn effective_max_heals(&self) -> u8 {
        if self.max_heals_override >= 0 {
            self.max_heals_override.clamp(0, 99) as u8
        } else {
            self.power_tier.max_heals_per_quest()
        }
    }
}

/// Loads base `legend_rasta.ini` from RomFS and overlays any in-game Item Box squad selection
/// persisted in `savedata:/legend_rasta_squad.ini`.
pub unsafe fn load_config(base: u32) -> (GlobalConfig, bool) {
    let mut cfg = GlobalConfig::default_config();
    let mut from_file = false;

    // 1. Base RomFS INI
    let mount = forge::fs::romfs::mount_point();
    let mount_bytes = if mount.is_empty() {
        b"app"
    } else {
        mount.as_bytes()
    };
    let suffix = b":/nativeNX/legend_rasta.ini\0";
    let mut path_buf = [0u8; 96];
    let mlen = core::cmp::min(mount_bytes.len(), path_buf.len() - suffix.len());
    path_buf[..mlen].copy_from_slice(&mount_bytes[..mlen]);
    path_buf[mlen..mlen + suffix.len()].copy_from_slice(suffix);

    let mut buf = [0u8; INI_MAX_BYTES];
    if let Some(len) = unsafe { read_fs_file(base, path_buf.as_ptr(), &mut buf) } {
        if let Ok(text) = core::str::from_utf8(&buf[..len]) {
            parse_ini(text, &mut cfg);
            from_file = true;
        }
    }

    // 2. Load Custom Rasta profile and overlay in-game saved squad selection if present in savedata
    let custom_prof = unsafe { custom::get_profile(base) };
    if let Some(saved) = unsafe { load_saved_squad(base, cfg.draw_aggro, cfg.power_tier) } {
        set_cached_squad(saved);
        saved.apply_to(&mut cfg, &custom_prof);
        from_file = true;
    } else {
        // Deduplicate INI presets as well so duplicate Rastas can never spawn.
        let sel = SquadSelection::from_config(&cfg);
        set_cached_squad(sel);
        sel.apply_to(&mut cfg, &custom_prof);
    }

    (cfg, from_file)
}

/// Reads `<savedata>:/legend_rasta_squad.ini` if present.
pub unsafe fn load_saved_squad(
    base: u32,
    default_draw_aggro: bool,
    default_power_tier: PowerTier,
) -> Option<SquadSelection> {
    if !forge::fs::savedata::mount() {
        return None;
    }
    let res = {
        let mut path_buf = [0u8; 96];
        build_save_path(&mut path_buf);
        let mut buf = [0u8; 1024];
        unsafe { read_fs_file(base, path_buf.as_ptr(), &mut buf) }
            .and_then(|len| core::str::from_utf8(&buf[..len]).ok())
            .and_then(|txt| parse_saved_squad(txt, default_draw_aggro, default_power_tier))
    };
    forge::fs::savedata::unmount();
    res
}

/// Persists the player's Item Box / ImGui squad selection into `<savedata>:/legend_rasta_squad.ini`.
pub unsafe fn save_squad_selection(base: u32, sel: &SquadSelection) -> bool {
    set_cached_squad(*sel);
    if !forge::fs::savedata::mount() {
        return false;
    }
    let ok = {
        let mut path_buf = [0u8; 96];
        let mut mount_cstr = [0u8; 40];
        build_save_path(&mut path_buf);
        build_save_mount_cstr(&mut mount_cstr);

        let mut text_buf = [0u8; 768];
        let len = format_saved_squad(sel, &mut text_buf);
        let written = unsafe { write_fs_file(base, path_buf.as_ptr(), &text_buf[..len]) };
        if written {
            let commit_fn: unsafe extern "C" fn(*const u8) -> u32 =
                unsafe { core::mem::transmute((base + OFF_FS_COMMIT_SAVEDATA) as usize) };
            let _ = unsafe { commit_fn(mount_cstr.as_ptr()) };
        }
        written
    };
    forge::fs::savedata::unmount();
    ok
}

fn build_save_path(dst: &mut [u8; 96]) {
    let mount = forge::fs::savedata::mount_point();
    let mbytes = if mount.is_empty() {
        b"savedata"
    } else {
        mount.as_bytes()
    };
    let suffix = b":/legend_rasta_squad.ini\0";
    let mlen = core::cmp::min(mbytes.len(), dst.len() - suffix.len());
    dst[..mlen].copy_from_slice(&mbytes[..mlen]);
    dst[mlen..mlen + suffix.len()].copy_from_slice(suffix);
}

fn build_save_mount_cstr(dst: &mut [u8; 40]) {
    let mount = forge::fs::savedata::mount_point();
    let mbytes = if mount.is_empty() {
        b"savedata"
    } else {
        mount.as_bytes()
    };
    let mlen = core::cmp::min(mbytes.len(), dst.len() - 1);
    dst[..mlen].copy_from_slice(&mbytes[..mlen]);
    dst[mlen] = 0;
}

fn push_u16_dec(dst: &mut [u8], pos: &mut usize, mut val: u16) {
    let mut tmp = [0u8; 6];
    let mut n = 0usize;
    if val == 0 {
        tmp[0] = b'0';
        n = 1;
    } else {
        while val > 0 && n < tmp.len() {
            tmp[n] = b'0' + (val % 10) as u8;
            val /= 10;
            n += 1;
        }
    }
    while n > 0 && *pos < dst.len() {
        n -= 1;
        dst[*pos] = tmp[n];
        *pos += 1;
    }
}

fn format_saved_squad(sel: &SquadSelection, dst: &mut [u8; 768]) -> usize {
    let mut pos = 0usize;
    macro_rules! push_bytes {
        ($s:expr) => {{
            let s: &[u8] = $s;
            let n = core::cmp::min(s.len(), dst.len() - pos);
            dst[pos..pos + n].copy_from_slice(&s[..n]);
            pos += n;
        }};
    }
    push_bytes!(b"# z-legend-rasta v2.1 by zeph\n");
    push_bytes!(b"count=");
    let c = b'0' + (core::cmp::min(sel.count, MAX_RASTA_SLOTS) as u8);
    push_bytes!(&[c, b'\n']);
    push_bytes!(b"draw_aggro=");
    push_bytes!(if sel.draw_aggro { b"1\n" } else { b"0\n" });
    push_bytes!(b"power_tier=");
    push_bytes!(sel.power_tier.key_str().as_bytes());
    push_bytes!(b"\n");

    for i in 0..MAX_RASTA_SLOTS {
        let d = b'1' + (i as u8);
        push_bytes!(&[b's', b'l', b'o', b't', d, b'=']);
        push_bytes!(sel.choices[i].key_str().as_bytes());
        push_bytes!(b"\n");

        push_bytes!(&[b's', b'l', b'o', b't', d, b'_', b's', b't', b'y', b'l', b'e', b'=']);
        push_bytes!(sel.styles[i].key_str().as_bytes());
        push_bytes!(b"\n");

        push_bytes!(&[b's', b'l', b'o', b't', d, b'_', b'a', b'r', b't', b's', b'=']);
        push_u16_dec(dst, &mut pos, sel.arts[i][0]);
        push_bytes!(b",");
        push_u16_dec(dst, &mut pos, sel.arts[i][1]);
        push_bytes!(b",");
        push_u16_dec(dst, &mut pos, sel.arts[i][2]);
        push_bytes!(b"\n");

        push_bytes!(&[b's', b'l', b'o', b't', d, b'_', b's', b'p', b'=']);
        push_u16_dec(dst, &mut pos, sel.sp_masks[i] as u16);
        push_bytes!(b"\n");
    }
    pos
}

fn parse_arts_csv(v: &str) -> [u16; 3] {
    let mut out = [0u16; 3];
    for (idx, part) in v.split(',').take(3).enumerate() {
        if let Some(n) = parse_u32(part.trim()) {
            if n <= 190 {
                out[idx] = n as u16;
            }
        }
    }
    out
}

fn parse_saved_squad(
    text: &str,
    default_draw_aggro: bool,
    default_power_tier: PowerTier,
) -> Option<SquadSelection> {
    let mut sel = SquadSelection {
        count: 0,
        draw_aggro: default_draw_aggro,
        power_tier: default_power_tier,
        choices: [SlotChoice::Off, SlotChoice::Off, SlotChoice::Off],
        styles: [StyleChoice::Auto; MAX_RASTA_SLOTS],
        arts: [[0; 3]; MAX_RASTA_SLOTS],
        sp_masks: [0; MAX_RASTA_SLOTS],
    };
    let mut any = false;
    for raw in text.lines() {
        let line = raw.trim();
        let Some(eq) = line.find('=') else { continue };
        let k = line[..eq].trim();
        let v = line[eq + 1..].trim();
        if eq_ignore_ascii_case(k, "count") {
            if let Some(n) = parse_u32(v) {
                sel.count = core::cmp::min(n as usize, MAX_RASTA_SLOTS);
                any = true;
            }
        } else if eq_ignore_ascii_case(k, "clone_player_armor") {
            // Legacy key ignored
        } else if eq_ignore_ascii_case(k, "draw_aggro") {
            if let Some(b) = parse_bool(v) {
                sel.draw_aggro = b;
                any = true;
            }
        } else if eq_ignore_ascii_case(k, "power_tier") {
            if let Some(pt) = PowerTier::from_key(v) {
                sel.power_tier = pt;
                any = true;
            }
        } else if eq_ignore_ascii_case(k, "slot1") {
            if let Some(c) = SlotChoice::from_key(v) { sel.choices[0] = c; any = true; }
        } else if eq_ignore_ascii_case(k, "slot2") {
            if let Some(c) = SlotChoice::from_key(v) { sel.choices[1] = c; any = true; }
        } else if eq_ignore_ascii_case(k, "slot3") {
            if let Some(c) = SlotChoice::from_key(v) { sel.choices[2] = c; any = true; }
        } else if eq_ignore_ascii_case(k, "slot1_style") {
            if let Some(s) = StyleChoice::from_key(v) { sel.styles[0] = s; any = true; }
        } else if eq_ignore_ascii_case(k, "slot2_style") {
            if let Some(s) = StyleChoice::from_key(v) { sel.styles[1] = s; any = true; }
        } else if eq_ignore_ascii_case(k, "slot3_style") {
            if let Some(s) = StyleChoice::from_key(v) { sel.styles[2] = s; any = true; }
        } else if eq_ignore_ascii_case(k, "slot1_arts") {
            sel.arts[0] = parse_arts_csv(v); any = true;
        } else if eq_ignore_ascii_case(k, "slot2_arts") {
            sel.arts[1] = parse_arts_csv(v); any = true;
        } else if eq_ignore_ascii_case(k, "slot3_arts") {
            sel.arts[2] = parse_arts_csv(v); any = true;
        } else if eq_ignore_ascii_case(k, "slot1_sp") {
            if let Some(n) = parse_u32(v) { sel.sp_masks[0] = (n & 7) as u8; any = true; }
        } else if eq_ignore_ascii_case(k, "slot2_sp") {
            if let Some(n) = parse_u32(v) { sel.sp_masks[1] = (n & 7) as u8; any = true; }
        } else if eq_ignore_ascii_case(k, "slot3_sp") {
            if let Some(n) = parse_u32(v) { sel.sp_masks[2] = (n & 7) as u8; any = true; }
        }
    }
    if any {
        for i in sel.count..MAX_RASTA_SLOTS {
            sel.choices[i] = SlotChoice::Off;
        }
        sel.sync_count();
        Some(sel)
    } else {
        None
    }
}

unsafe fn read_fs_file(base: u32, path_cstr: *const u8, dst: &mut [u8]) -> Option<usize> {
    let open_fn: unsafe extern "C" fn(&mut u32, *const u8, i32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_FS_OPEN_FILE) as usize) };
    let size_fn: unsafe extern "C" fn(&mut i64, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_FS_GET_FILE_SIZE) as usize) };
    let read_fn: unsafe extern "C" fn(&mut usize, u32, i64, *mut u8, usize) -> u32 =
        unsafe { core::mem::transmute((base + OFF_FS_READ_FILE) as usize) };
    let close_fn: unsafe extern "C" fn(u32) =
        unsafe { core::mem::transmute((base + OFF_FS_CLOSE_FILE) as usize) };

    let mut handle: u32 = 0;
    if unsafe { open_fn(&mut handle, path_cstr, 1) } != 0 {
        return None;
    }

    let mut fsize: i64 = 0;
    if unsafe { size_fn(&mut fsize, handle) } != 0 || fsize <= 0 {
        unsafe { close_fn(handle) };
        return None;
    }

    let to_read = core::cmp::min(fsize as usize, dst.len());
    let mut actual: usize = 0;
    let rc = unsafe { read_fn(&mut actual, handle, 0, dst.as_mut_ptr(), to_read) };
    unsafe { close_fn(handle) };
    if rc != 0 || actual == 0 {
        return None;
    }
    Some(actual)
}

unsafe fn write_fs_file(base: u32, path_cstr: *const u8, bytes: &[u8]) -> bool {
    let open_fn: unsafe extern "C" fn(&mut u32, *const u8, i32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_FS_OPEN_FILE) as usize) };
    let create_fn: unsafe extern "C" fn(*const u8, i64) -> u32 =
        unsafe { core::mem::transmute((base + OFF_FS_CREATE_FILE) as usize) };
    let set_size_fn: unsafe extern "C" fn(u32, i64) -> u32 =
        unsafe { core::mem::transmute((base + OFF_FS_SET_FILE_SIZE) as usize) };
    let write_fn: unsafe extern "C" fn(u32, i64, *const u8, usize, &u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_FS_WRITE_FILE) as usize) };
    let close_fn: unsafe extern "C" fn(u32) =
        unsafe { core::mem::transmute((base + OFF_FS_CLOSE_FILE) as usize) };

    let mut handle: u32 = 0;
    let rc = unsafe { open_fn(&mut handle, path_cstr, 2) };
    if rc != 0 {
        if unsafe { create_fn(path_cstr, bytes.len() as i64) } != 0 {
            return false;
        }
        if unsafe { open_fn(&mut handle, path_cstr, 2) } != 0 {
            return false;
        }
    } else if unsafe { set_size_fn(handle, bytes.len() as i64) } != 0 {
        unsafe { close_fn(handle) };
        return false;
    }

    let flush_opt: u32 = 1;
    let wrc = unsafe { write_fn(handle, 0, bytes.as_ptr(), bytes.len(), &flush_opt) };
    unsafe { close_fn(handle) };
    wrc == 0
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum Section {
    General,
    Slot(usize),
    Other,
}

fn parse_ini(text: &str, cfg: &mut GlobalConfig) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut section = Section::General;

    for raw_line in text.lines() {
        let line = match raw_line.find(['#', ';']) {
            Some(idx) => &raw_line[..idx],
            None => raw_line,
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
            let name = line[1..line.len() - 1].trim();
            section = if eq_ignore_ascii_case(name, "general") {
                Section::General
            } else if eq_ignore_ascii_case(name, "slot1") {
                Section::Slot(0)
            } else if eq_ignore_ascii_case(name, "slot2") {
                Section::Slot(1)
            } else if eq_ignore_ascii_case(name, "slot3") {
                Section::Slot(2)
            } else {
                Section::Other
            };
            continue;
        }

        let Some(eq_idx) = line.find('=') else {
            continue;
        };
        let key = line[..eq_idx].trim();
        let val = line[eq_idx + 1..].trim();
        if key.is_empty() || val.is_empty() {
            continue;
        }

        match section {
            Section::General => apply_general_kv(key, val, cfg),
            Section::Slot(idx) => apply_slot_kv(key, val, &mut cfg.slots[idx], &mut cfg.slot_choices[idx]),
            Section::Other => {}
        }
    }

    if cfg.count > MAX_RASTA_SLOTS {
        cfg.count = MAX_RASTA_SLOTS;
    }
    if cfg.damage_dealt_pct_override > 0 {
        cfg.damage_dealt_pct_override = cfg.damage_dealt_pct_override.clamp(1, 200);
    }
    if cfg.damage_taken_pct_override >= 0 {
        cfg.damage_taken_pct_override = cfg.damage_taken_pct_override.clamp(0, 200);
    }
    if cfg.recover_frames_override > 0.0 && cfg.recover_frames_override < 90.0 {
        cfg.recover_frames_override = 90.0;
    }
    if cfg.max_heals_override >= 0 {
        cfg.max_heals_override = cfg.max_heals_override.clamp(0, 99);
    }
    cfg.support_heal_pct = cfg.support_heal_pct.clamp(10, 95);
    cfg.support_heal_amount = cfg.support_heal_amount.clamp(10, 150);
    if cfg.spawn_delay_frames < 15.0 {
        cfg.spawn_delay_frames = 15.0;
    }
    if cfg.support_heal_cooldown_frames < 150.0 {
        cfg.support_heal_cooldown_frames = 150.0;
    }
    if cfg.party_heal_stagger_frames < 60.0 {
        cfg.party_heal_stagger_frames = 60.0;
    }
    if cfg.area_follow_delay_frames < 30.0 {
        cfg.area_follow_delay_frames = 30.0;
    }
}

fn apply_general_kv(key: &str, val: &str, cfg: &mut GlobalConfig) {
    if eq_ignore_ascii_case(key, "enabled") {
        if let Some(b) = parse_bool(val) {
            cfg.enabled = b;
        }
    } else if eq_ignore_ascii_case(key, "count") {
        if let Some(n) = parse_u32(val) {
            cfg.count = n as usize;
        }
    } else if eq_ignore_ascii_case(key, "spawn_delay_sec") {
        if let Some(s) = parse_f32(val) {
            cfg.spawn_delay_frames = s * 30.0;
        }
    } else if eq_ignore_ascii_case(key, "clone_player_armor") {
        // Legacy INI key ignored: Legend Rastas always equip their default signature armor.
    } else if eq_ignore_ascii_case(key, "auto_scale_level") {
        if let Some(b) = parse_bool(val) {
            cfg.auto_scale_level = b;
        }
    } else if eq_ignore_ascii_case(key, "power_tier") {
        if let Some(pt) = PowerTier::from_key(val) {
            cfg.power_tier = pt;
        }
    } else if eq_ignore_ascii_case(key, "damage_dealt_pct") {
        if eq_ignore_ascii_case(val, "auto") {
            cfg.damage_dealt_pct_override = 0;
        } else if let Some(n) = parse_u32(val) {
            cfg.damage_dealt_pct_override = n as i32;
        }
    } else if eq_ignore_ascii_case(key, "damage_taken_pct") {
        if eq_ignore_ascii_case(val, "auto") || val == "-1" {
            cfg.damage_taken_pct_override = -1;
        } else if let Some(n) = parse_u32(val) {
            cfg.damage_taken_pct_override = n as i32;
        }
    } else if eq_ignore_ascii_case(key, "no_cart") {
        if let Some(b) = parse_bool(val) {
            cfg.no_cart = b;
        }
    } else if eq_ignore_ascii_case(key, "recover_sec") {
        if eq_ignore_ascii_case(val, "auto") {
            cfg.recover_frames_override = 0.0;
        } else if let Some(s) = parse_f32(val) {
            cfg.recover_frames_override = s * 30.0;
        }
    } else if eq_ignore_ascii_case(key, "max_heals_per_quest") {
        if val == "-1" || eq_ignore_ascii_case(val, "auto") {
            cfg.max_heals_override = -1;
        } else if let Some(n) = parse_u32(val) {
            cfg.max_heals_override = n as i32;
        }
    } else if eq_ignore_ascii_case(key, "support_heal_pct") {
        if let Some(n) = parse_u32(val) {
            cfg.support_heal_pct = n as i32;
        }
    } else if eq_ignore_ascii_case(key, "support_heal_amount") {
        if let Some(n) = parse_u32(val) {
            cfg.support_heal_amount = n as i32;
        }
    } else if eq_ignore_ascii_case(key, "support_heal_cooldown_sec") {
        if let Some(s) = parse_f32(val) {
            cfg.support_heal_cooldown_frames = s * 30.0;
        }
    } else if eq_ignore_ascii_case(key, "party_heal_stagger_sec") {
        if let Some(s) = parse_f32(val) {
            cfg.party_heal_stagger_frames = s * 30.0;
        }
    } else if eq_ignore_ascii_case(key, "auto_sharpness") {
        if let Some(b) = parse_bool(val) {
            cfg.auto_sharpness = b;
        }
    } else if eq_ignore_ascii_case(key, "area_follow_delay_sec") {
        if let Some(s) = parse_f32(val) {
            cfg.area_follow_delay_frames = s * 30.0;
        }
    } else if eq_ignore_ascii_case(key, "wait_player_engage") {
        if let Some(b) = parse_bool(val) {
            cfg.wait_player_engage = b;
        }
    } else if eq_ignore_ascii_case(key, "draw_aggro") {
        if let Some(b) = parse_bool(val) {
            cfg.draw_aggro = b;
        }
    }
}

fn apply_slot_kv(key: &str, val: &str, slot: &mut RastaLoadout, choice: &mut SlotChoice) {
    if eq_ignore_ascii_case(key, "preset") {
        if eq_ignore_ascii_case(val, "none") || eq_ignore_ascii_case(val, "off") {
            slot.enabled = false;
            *choice = SlotChoice::Off;
        } else if let Some(p) = preset_by_name(val) {
            *slot = p;
            *choice = SlotChoice::from_key(val).unwrap_or(SlotChoice::CustomIni);
        }
    } else if eq_ignore_ascii_case(key, "enabled") {
        if let Some(b) = parse_bool(val) {
            slot.enabled = b;
            if !b {
                *choice = SlotChoice::Off;
            }
        }
    } else if eq_ignore_ascii_case(key, "name") {
        slot.set_name_bytes(val.as_bytes());
        *choice = SlotChoice::CustomIni;
    } else if eq_ignore_ascii_case(key, "role") {
        if let Some(r) = role_by_name(val) {
            slot.role = r;
        }
    } else if eq_ignore_ascii_case(key, "weapon_type") {
        if let Some(wt) = weapon_type_by_name(val) {
            slot.weapon_type = wt;
            *choice = SlotChoice::CustomIni;
        } else if let Some(n) = parse_u32(val) {
            let wt = n as u8;
            if is_supported_weapon_type(wt) {
                slot.weapon_type = wt;
                *choice = SlotChoice::CustomIni;
            }
        }
    } else if eq_ignore_ascii_case(key, "weapon_id") {
        if let Some(n) = parse_u32(val) {
            if n >= 1 && n <= 0xFFFF {
                slot.weapon_id = n as u16;
                *choice = SlotChoice::CustomIni;
            }
        }
    } else if eq_ignore_ascii_case(key, "weapon_level") {
        if let Some(n) = parse_u32(val) {
            slot.weapon_level = core::cmp::min(n, 15) as u8;
        }
    } else if eq_ignore_ascii_case(key, "head_id") {
        if let Some(n) = parse_u32(val) {
            slot.head_id = n as u16;
            *choice = SlotChoice::CustomIni;
        }
    } else if eq_ignore_ascii_case(key, "body_id") {
        if let Some(n) = parse_u32(val) {
            slot.body_id = n as u16;
            *choice = SlotChoice::CustomIni;
        }
    } else if eq_ignore_ascii_case(key, "arm_id") {
        if let Some(n) = parse_u32(val) {
            slot.arm_id = n as u16;
            *choice = SlotChoice::CustomIni;
        }
    } else if eq_ignore_ascii_case(key, "waist_id") {
        if let Some(n) = parse_u32(val) {
            slot.waist_id = n as u16;
            *choice = SlotChoice::CustomIni;
        }
    } else if eq_ignore_ascii_case(key, "leg_id") {
        if let Some(n) = parse_u32(val) {
            slot.leg_id = n as u16;
            *choice = SlotChoice::CustomIni;
        }
    } else if eq_ignore_ascii_case(key, "armor_level") {
        if let Some(n) = parse_u32(val) {
            slot.armor_level = core::cmp::min(n, 15) as u8;
        }
    } else if eq_ignore_ascii_case(key, "gender") {
        if eq_ignore_ascii_case(val, "male") || val == "0" {
            slot.gender = 0;
        } else if eq_ignore_ascii_case(val, "female") || val == "1" {
            slot.gender = 1;
        }
    } else if eq_ignore_ascii_case(key, "style") {
        if let Some(n) = parse_u32(val) {
            slot.style = core::cmp::min(n, 5) as u8;
        }
    } else if eq_ignore_ascii_case(key, "face") {
        if let Some(n) = parse_u32(val) {
            slot.face = n as u8;
        }
    } else if eq_ignore_ascii_case(key, "hair") {
        if let Some(n) = parse_u32(val) {
            slot.hair = n as u8;
        }
    } else if eq_ignore_ascii_case(key, "clone_player_armor") {
        // Legacy slot INI key ignored: Legend Rastas always equip their default signature armor.
    } else if eq_ignore_ascii_case(key, "ext_weapon_id") {
        if let Some(n) = parse_u32(val) {
            if n <= 0xFFFF {
                slot.ext_weapon_id = n as u16;
                *choice = SlotChoice::CustomIni;
            }
        }
    } else if eq_ignore_ascii_case(key, "ext_style_id") {
        if let Some(n) = parse_u32(val) {
            if n <= 0xFFFF {
                slot.ext_style_id = n as u16;
                *choice = SlotChoice::CustomIni;
            }
        }
    }
}

fn parse_bool(s: &str) -> Option<bool> {
    if s == "1" || eq_ignore_ascii_case(s, "true") || eq_ignore_ascii_case(s, "yes") || eq_ignore_ascii_case(s, "on") {
        Some(true)
    } else if s == "0" || eq_ignore_ascii_case(s, "false") || eq_ignore_ascii_case(s, "no") || eq_ignore_ascii_case(s, "off") {
        Some(false)
    } else {
        None
    }
}

fn parse_u32(s: &str) -> Option<u32> {
    let mut acc: u32 = 0;
    let mut any = false;
    for b in s.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        any = true;
        acc = acc.checked_mul(10)?.checked_add((b - b'0') as u32)?;
    }
    if any { Some(acc) } else { None }
}

fn parse_f32(s: &str) -> Option<f32> {
    let mut int_part: u32 = 0;
    let mut frac_part: u32 = 0;
    let mut frac_div: f32 = 1.0;
    let mut seen_dot = false;
    let mut any = false;
    for b in s.bytes() {
        if b == b'.' && !seen_dot {
            seen_dot = true;
            continue;
        }
        if !b.is_ascii_digit() {
            return None;
        }
        any = true;
        let d = (b - b'0') as u32;
        if !seen_dot {
            int_part = int_part.checked_mul(10)?.checked_add(d)?;
        } else if frac_div < 10_000.0 {
            frac_part = frac_part * 10 + d;
            frac_div *= 10.0;
        }
    }
    if any {
        Some(int_part as f32 + (frac_part as f32) / frac_div)
    } else {
        None
    }
}
