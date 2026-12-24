//! Pure `no_std` INI parser + savedata squad persistence for Legend Rasta.
//!
//! Config layering order:
//! 1. Built-in defaults (`GlobalConfig::default_config()`).
//! 2. `<romfs>:/nativeNX/legend_rasta.ini` (user-editable base config & custom hunter loadouts).
//! 3. `<savedata>:/legend_rasta_squad.ini` (squad choices saved in-game from the House / Prep Area
//!    Item Box "传奇赖狩人" menu).

use crate::offsets::*;
use crate::presets::*;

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
    CustomIni,
    Off,
}

impl SlotChoice {
    pub const ALL: [SlotChoice; 19] = [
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
            SlotChoice::CustomIni => "custom",
            SlotChoice::Off => "off",
        }
    }

    pub const PICKER_ORDER: [SlotChoice; 19] = [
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
                SlotChoice::CustomIni => "Custom (INI)",
                SlotChoice::Off => "Off",
            }
        } else {
            match self {
                SlotChoice::Flora => "芙萝拉·片手",
                SlotChoice::Edward => "爱德华·太刀",
                SlotChoice::Frau => "芙劳·双剑",
                SlotChoice::Reira => "蕾拉·大剑",
                SlotChoice::Gineru => "吉内鲁·长枪",
                SlotChoice::Chilka => "奇尔卡·笛",
                SlotChoice::Taizo => "泰藏·大锤",
                SlotChoice::Keith => "基斯·铳枪",
                SlotChoice::Chloe => "克洛艾·斩斧",
                SlotChoice::Tiala => "蒂亚拉·轻弩",
                SlotChoice::Yuwel => "尤维尔·重弩",
                SlotChoice::Natasha => "娜塔莎·弓",
                SlotChoice::Leila => "莱拉·穿龙棍",
                SlotChoice::Graham => "格拉汉姆·磁锤",
                SlotChoice::TaunieLi => "李翔·爆速斧",
                SlotChoice::Utsushi => "倪泰·盾斧",
                SlotChoice::Nero => "尼禄·虫棍",
                SlotChoice::CustomIni => "自定义(INI)",
                SlotChoice::Off => "休战",
            }
        }
    }

    pub fn picker_label(self) -> &'static str {
        if crate::LANG_EN {
            match self {
                SlotChoice::Off => "Off (Bench)",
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
            match self {
                SlotChoice::Off => "休战 (不出战)",
                SlotChoice::Flora => "芙萝拉 · 片手(治疗)",
                SlotChoice::Edward => "爱德华 · 太刀(前锋)",
                SlotChoice::Frau => "芙劳 · 双剑(突击)",
                SlotChoice::Reira => "蕾拉 · 大剑(重击)",
                SlotChoice::Gineru => "吉内鲁 · 长枪(防御)",
                SlotChoice::Chilka => "奇尔卡 · 笛(治疗)",
                SlotChoice::Taizo => "泰藏 · 大锤(打晕)",
                SlotChoice::Keith => "基斯 · 铳枪(炮击)",
                SlotChoice::Chloe => "克洛艾 · 斩斧(剑击)",
                SlotChoice::Tiala => "蒂亚拉 · 轻弩(游击)",
                SlotChoice::Yuwel => "尤维尔 · 重弩(火力)",
                SlotChoice::Natasha => "娜塔莎 · 弓(连射)",
                SlotChoice::Leila => "莱拉 · 穿龙棍(空战)",
                SlotChoice::Graham => "格拉汉姆 · 磁斩锤",
                SlotChoice::TaunieLi => "李翔 · 爆速斧(喷射)",
                SlotChoice::Utsushi => "倪泰 · 盾斧(超解)",
                SlotChoice::Nero => "尼禄 · 操虫棍(烬灭)",
                SlotChoice::CustomIni => "自定义 · 沿用INI",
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
        } else if eq_ignore_ascii_case(s, "custom") {
            Some(SlotChoice::CustomIni)
        } else if eq_ignore_ascii_case(s, "off") || eq_ignore_ascii_case(s, "none") {
            Some(SlotChoice::Off)
        } else {
            None
        }
    }
}

/// Compact squad selection editable directly in the House & Prep Area Item Box.
#[derive(Copy, Clone, Eq, PartialEq)]
pub struct SquadSelection {
    pub count: usize,
    pub clone_player_armor: bool,
    pub draw_aggro: bool,
    pub choices: [SlotChoice; MAX_RASTA_SLOTS],
}

impl SquadSelection {
    pub fn from_config(cfg: &GlobalConfig) -> Self {
        let mut choices = cfg.slot_choices;
        for i in 0..MAX_RASTA_SLOTS {
            if i >= cfg.count || !cfg.slots[i].enabled {
                choices[i] = SlotChoice::Off;
            }
        }
        let mut sel = Self {
            count: cfg.count,
            clone_player_armor: cfg.clone_player_armor,
            draw_aggro: cfg.draw_aggro,
            choices,
        };
        sel.enforce_unique();
        sel.sync_count();
        sel
    }

    /// Strictly prevents duplicate Legend Rastas across slots 1..=3 (earlier slot wins).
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

    pub fn apply_to(&self, cfg: &mut GlobalConfig) {
        let mut dedup = *self;
        dedup.enforce_unique();
        let any_active = dedup.choices.iter().any(|&c| c != SlotChoice::Off);
        cfg.count = if any_active && dedup.count > 0 {
            core::cmp::min(dedup.count, MAX_RASTA_SLOTS)
        } else {
            0
        };
        cfg.clone_player_armor = dedup.clone_player_armor;
        cfg.draw_aggro = dedup.draw_aggro;
        cfg.slot_choices = dedup.choices;
        for i in 0..MAX_RASTA_SLOTS {
            if i >= cfg.count {
                cfg.slots[i].enabled = false;
                continue;
            }
            match dedup.choices[i] {
                SlotChoice::Off => {
                    cfg.slots[i].enabled = false;
                }
                SlotChoice::CustomIni => {
                    // Keep the loadout loaded from `legend_rasta.ini` as-is.
                    cfg.slots[i].enabled = true;
                }
                choice => {
                    if let Some(p) = preset_by_name(choice.key_str()) {
                        cfg.slots[i] = p;
                    }
                }
            }
        }
    }
}

#[derive(Copy, Clone)]
pub struct GlobalConfig {
    pub enabled: bool,
    pub count: usize,
    pub spawn_delay_frames: f32,
    pub clone_player_armor: bool,
    pub auto_scale_level: bool,
    pub damage_taken_pct: i32,
    pub no_cart: bool,
    pub recover_frames: f32,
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
}

impl GlobalConfig {
    pub const fn default_config() -> Self {
        Self {
            enabled: true,
            count: 0, // Off by default; enable in House/Prep Item Box ("传奇赖狩人") or legend_rasta.ini
            spawn_delay_frames: 60.0, // 2.0 sec @ 30 Hz
            clone_player_armor: true, // Defense & skills follow player + preset transmog appearance!
            auto_scale_level: true,
            damage_taken_pct: 75, // Balanced durability (tanky enough for G-Rank, still killable)
            no_cart: true,
            recover_frames: 450.0, // 15.0 sec @ 30 Hz
            support_heal_pct: 60,
            support_heal_amount: 35, // Matches authentic Lifepowder heal
            support_heal_cooldown_frames: 840.0, // 28.0 sec per-healer cooldown
            party_heal_stagger_frames: 360.0, // 12.0 sec team-wide Lifepowder stagger
            auto_sharpness: true,
            area_follow_delay_frames: 75.0, // 2.5 sec @ 30 Hz
            wait_player_engage: true, // Wait until the player engages/hits the monster first
            draw_aggro: true, // Allow AI Rastas to draw monster aggro by default
            slots: [PRESET_FLORA, PRESET_EDWARD, PRESET_FRAU],
            slot_choices: [SlotChoice::Flora, SlotChoice::Edward, SlotChoice::Frau],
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

    // 2. Overlay in-game saved squad selection if present in savedata
    if let Some(saved) = unsafe { load_saved_squad(base, cfg.draw_aggro) } {
        saved.apply_to(&mut cfg);
        from_file = true;
    } else {
        // Deduplicate INI presets as well so duplicate Rastas can never spawn.
        let sel = SquadSelection::from_config(&cfg);
        sel.apply_to(&mut cfg);
    }

    (cfg, from_file)
}

/// Reads `<savedata>:/legend_rasta_squad.ini` if present.
pub unsafe fn load_saved_squad(base: u32, default_draw_aggro: bool) -> Option<SquadSelection> {
    if !forge::fs::savedata::mount() {
        return None;
    }
    let res = {
        let mut path_buf = [0u8; 96];
        build_save_path(&mut path_buf);
        let mut buf = [0u8; 512];
        unsafe { read_fs_file(base, path_buf.as_ptr(), &mut buf) }
            .and_then(|len| core::str::from_utf8(&buf[..len]).ok())
            .and_then(|txt| parse_saved_squad(txt, default_draw_aggro))
    };
    forge::fs::savedata::unmount();
    res
}

/// Persists the player's Item Box squad selection into `<savedata>:/legend_rasta_squad.ini`.
pub unsafe fn save_squad_selection(base: u32, sel: &SquadSelection) -> bool {
    if !forge::fs::savedata::mount() {
        return false;
    }
    let ok = {
        let mut path_buf = [0u8; 96];
        let mut mount_cstr = [0u8; 40];
        build_save_path(&mut path_buf);
        build_save_mount_cstr(&mut mount_cstr);

        let mut text_buf = [0u8; 256];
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

fn format_saved_squad(sel: &SquadSelection, dst: &mut [u8; 256]) -> usize {
    let mut pos = 0usize;
    let mut push = |s: &[u8]| {
        let n = core::cmp::min(s.len(), dst.len() - pos);
        dst[pos..pos + n].copy_from_slice(&s[..n]);
        pos += n;
    };
    push(b"# z-legend-rasta by zeph\n");
    push(b"count=");
    let c = (b'0' + (core::cmp::min(sel.count, MAX_RASTA_SLOTS) as u8)) as u8;
    push(&[c, b'\n']);
    push(b"clone_player_armor=");
    push(if sel.clone_player_armor { b"1\n" } else { b"0\n" });
    push(b"draw_aggro=");
    push(if sel.draw_aggro { b"1\n" } else { b"0\n" });
    push(b"slot1=");
    push(sel.choices[0].key_str().as_bytes());
    push(b"\nslot2=");
    push(sel.choices[1].key_str().as_bytes());
    push(b"\nslot3=");
    push(sel.choices[2].key_str().as_bytes());
    push(b"\n");
    pos
}

fn parse_saved_squad(text: &str, default_draw_aggro: bool) -> Option<SquadSelection> {
    let mut sel = SquadSelection {
        count: 0,
        clone_player_armor: true,
        draw_aggro: default_draw_aggro,
        choices: [SlotChoice::Off, SlotChoice::Off, SlotChoice::Off],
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
            if let Some(b) = parse_bool(v) {
                sel.clone_player_armor = b;
                any = true;
            }
        } else if eq_ignore_ascii_case(k, "draw_aggro") {
            if let Some(b) = parse_bool(v) {
                sel.draw_aggro = b;
                any = true;
            }
        } else if eq_ignore_ascii_case(k, "slot1") {
            if let Some(c) = SlotChoice::from_key(v) {
                sel.choices[0] = c;
                any = true;
            }
        } else if eq_ignore_ascii_case(k, "slot2") {
            if let Some(c) = SlotChoice::from_key(v) {
                sel.choices[1] = c;
                any = true;
            }
        } else if eq_ignore_ascii_case(k, "slot3") {
            if let Some(c) = SlotChoice::from_key(v) {
                sel.choices[2] = c;
                any = true;
            }
        }
    }
    if any {
        // Backward-compat: old saves used `count < 3` with populated `slotN` entries.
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
    cfg.damage_taken_pct = cfg.damage_taken_pct.clamp(0, 200);
    cfg.support_heal_pct = cfg.support_heal_pct.clamp(10, 95);
    cfg.support_heal_amount = cfg.support_heal_amount.clamp(10, 150);
    if cfg.spawn_delay_frames < 15.0 {
        cfg.spawn_delay_frames = 15.0;
    }
    if cfg.recover_frames < 90.0 {
        cfg.recover_frames = 90.0;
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
        if let Some(b) = parse_bool(val) {
            cfg.clone_player_armor = b;
        }
    } else if eq_ignore_ascii_case(key, "auto_scale_level") {
        if let Some(b) = parse_bool(val) {
            cfg.auto_scale_level = b;
        }
    } else if eq_ignore_ascii_case(key, "damage_taken_pct") {
        if let Some(n) = parse_u32(val) {
            cfg.damage_taken_pct = n as i32;
        }
    } else if eq_ignore_ascii_case(key, "no_cart") {
        if let Some(b) = parse_bool(val) {
            cfg.no_cart = b;
        }
    } else if eq_ignore_ascii_case(key, "recover_sec") {
        if let Some(s) = parse_f32(val) {
            cfg.recover_frames = s * 30.0;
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
        if let Some(b) = parse_bool(val) {
            slot.clone_player_armor = Some(b);
        }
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
