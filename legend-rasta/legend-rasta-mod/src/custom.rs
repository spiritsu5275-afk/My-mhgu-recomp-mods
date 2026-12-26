//! Dedicated Custom Legend Rasta (`自定义赖狩人`) profile & native 3D editor engine:
//! - Custom UTF-8 name (up to 31 bytes, editable in Forge ImGui; displayed in menus & Quest HUD)
//! - Unrestricted face & body customization (gender, face, hair, features/makeup, innerwear,
//!   voice, eye color, full 24-bit RGB skin/hair/makeup/clothing colors, and 5 RGB armor pigments)
//! - Native MHGU "Manage Equipment" (`管理装备` / `变更装备`) integration: temporarily loads the
//!   Custom Rasta's appearance & gear onto `sPlayer + 124` while inside MHGU's native equipment
//!   screen so the player equips weapon / armor / talisman / jewels / transmog / pigments with
//!   full 3D preview exactly like normal equipment selection, then saves to savedata and restores
//!   the human player's own gear completely untouched.
//! - Live 3D Preview toggle in Forge ImGui for real-time face & color sculpting in Village/House/Hub.
//! - Persisted in MHGU savedata (`<savedata>:/legend_rasta_custom.bin`).

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::offsets::*;
use crate::presets::{BodyAppearance, RastaLoadout, RastaRole};
use crate::styles::{
    StyleChoice, default_hunter_arts, is_art_valid_for_weapon,
};

const CUSTOM_MAGIC: [u8; 4] = *b"LRCP";
const CUSTOM_VERSION: u32 = 1;

/// Binary-persisted Custom Legend Rasta profile (`#[repr(C)]` fixed layout).
#[repr(C)]
#[derive(Copy, Clone)]
pub struct CustomRastaProfile {
    pub magic: [u8; 4],
    pub version: u32,
    pub name: [u8; 32],
    pub gender: u8,         // 0 = Male, 1 = Female
    pub voice: u8,          // 0..=19 (written 1-based 1..=20 to cEquip + 0x4d5)
    pub eye_color: u8,      // 0..=9  (10 MHGU eye colors, 0x162f83c; >=12 crashes at 0xb0e96c!)
    pub innerwear: u8,      // 0..=6  (7 MHGU innerwears, 0x162f830 / 0x16284c4, cEquip + 0x4d7)
    pub face: u8,           // 0..=17 (18 MHGU faces, cEquip + 0x4db / part6)
    pub hair: u8,           // 0..=29 (30 MHGU hairstyles, 0x162f834, cEquip + 0x4da / part5)
    pub features: u8,       // 0..=14 (15 MHGU features/makeup, 0x162f838, cEquip + 0x4dc)
    pub has_equip_snapshot: u8,
    pub use_live_player_gear: u8, // kept at 0 in binary format for compatibility
    pub weapon_type: u8,          // 0..=14
    pub style_choice: u8,         // StyleChoice as u8
    pub sp_mask: u8,              // low 3 bits
    pub hunter_arts: [u16; 3],
    pub ext_weapon_id: u16, // optional 0-mhgu-sdk extended weapon ID (0 = native)
    pub ext_weapon_upgrade: u16,
    pub ext_weapon_jewels: [u16; 3],
    /// SDK weapon class ID (`16` = Magnet Spike, `17` = Tonfa, `18` = Accel Axe, `0` = infer/native).
    /// Reuses the previously zeroed `_pad: u16` slot — 100% binary compatible with existing saves.
    pub ext_weapon_kind: u16,
    /// `[skin, hair, features, clothing]` RGBA (`0xAA_BB_GG_RR`, cEquip color slots 5..=8).
    pub char_colors: [u32; 4],
    /// Armor pigments (cEquip color slots 0..=4: body, arm, waist, leg, head).
    pub armor_pigments: [u32; 5],
    /// Raw 7 `cEquipItem` records (`[weapon, body, arm, waist, leg, head, talisman]`, 44 bytes each).
    pub items: [[u32; 11]; 7],
}

impl CustomRastaProfile {
    pub const fn default_profile() -> Self {
        let mut name = [0u8; 32];
        let src = if crate::LANG_EN {
            b"Custom Hunter".as_slice()
        } else {
            "自定义赖狩人".as_bytes()
        };
        let mut i = 0;
        while i < src.len() && i < 31 {
            name[i] = src[i];
            i += 1;
        }
        Self {
            magic: CUSTOM_MAGIC,
            version: CUSTOM_VERSION,
            name,
            gender: 1, // Female default
            voice: 1,
            eye_color: 0,
            innerwear: 0,
            face: 0,
            hair: 1,
            features: 14, // 14 = None in MHGU Character Creation (`0..=13` = make000..013, `14` = None)
            has_equip_snapshot: 0,
            use_live_player_gear: 0,
            weapon_type: 7, // Long Sword default before first equip selection
            style_choice: StyleChoice::Guild as u8,
            sp_mask: 0,
            hunter_arts: [0; 3],
            ext_weapon_id: 0,
            ext_weapon_upgrade: 0,
            ext_weapon_jewels: [0; 3],
            ext_weapon_kind: 0,
            // Warm fair skin, dark brown hair, subtle blush, slate clothing
            char_colors: [0xFF_B4_CE_EC, 0xFF_2A_22_20, 0xFF_60_40_80, 0xFF_38_38_42],
            armor_pigments: [0xFF_FF_FF_FF; 5],
            items: [[0u32; 11]; 7],
        }
    }

    pub fn name_str(&self) -> &str {
        let mut len = 0usize;
        while len < self.name.len() && self.name[len] != 0 {
            len += 1;
        }
        let s = core::str::from_utf8(&self.name[..len]).unwrap_or("");
        if s.is_empty() {
            if crate::LANG_EN {
                "Custom Hunter"
            } else {
                "自定义赖狩人"
            }
        } else {
            s
        }
    }

    pub fn body_appearance(&self) -> BodyAppearance {
        BodyAppearance {
            // MHGU `cEquip + 0x4d5` voice IDs are 1-based (`1..=20`, matching `vo/01.arc..20.arc`).
            voice: self.voice.min(19) + 1,
            eye_color: self.eye_color.min(9),
            innerwear: self.innerwear.min(6),
            // Verified MHGU `cEquip` layout (`0x2765e0`, `0x287640/68`, `0x2871bc`, Save Slot #3):
            //   part5 (+0x4da) = Hair (0..=29)
            //   part6 (+0x4db) = Face (0..=17)
            part5: self.hair.min(29),
            part6: self.face.min(17),
            features: self.features.min(14),
            colors: self.char_colors,
        }
    }

    /// Returns the effective SDK extended weapon kind (`16` = Magnet Spike, `17` = Tonfa,
    /// `18` = Accel Axe, or `0..=14` for extended native SDK weapons with `ext_weapon_id >= 256`).
    pub fn effective_ext_kind(&self) -> u16 {
        if self.ext_weapon_id == 0 {
            return 0;
        }
        if self.ext_weapon_kind >= 16 {
            return self.ext_weapon_kind;
        }
        // `ext_weapon_kind` in `1..=15` stores `(native_class + 1)` for extended native SDK
        // weapons (`id >= 256`), distinguishing them cleanly from legacy `0` (infer).
        if (1..=15).contains(&self.ext_weapon_kind) {
            return self.ext_weapon_kind - 1;
        }
        match self.ext_weapon_id {
            22013 => 17,
            22014 => 16,
            22015 => 18,
            _ => match self.weapon_type {
                2 => 16,
                11 => 17,
                0 => 18,
                _ => self.weapon_type as u16,
            },
        }
    }

    /// True ONLY when Custom Rasta wields an independent SDK weapon class (Accel Axe / Magnet
    /// Spike / Tonfa), which locks native styles. Extended native SDK weapons (`id >= 256`,
    /// `class 0..=14`) keep all native / Extreme / Hagyoku styles!
    pub fn is_independent_ext(&self) -> bool {
        self.ext_weapon_id != 0 && self.effective_ext_kind() >= 16
    }

    pub fn weapon_display_name(&self) -> &'static str {
        if self.ext_weapon_id != 0 {
            match self.effective_ext_kind() {
                16 => return if crate::LANG_EN { "Magnet" } else { "磁斩锤" },
                17 => return if crate::LANG_EN { "Tonfa" } else { "穿龙棍" },
                18 => return if crate::LANG_EN { "Accel Axe" } else { "爆速斧" },
                c if c <= 14 => return crate::styles::weapon_type_name(c as u8),
                _ => {}
            }
        }
        crate::styles::weapon_type_name(self.weapon_type)
    }

    pub fn role_for_weapon(&self) -> RastaRole {
        if self.ext_weapon_id != 0 {
            match self.effective_ext_kind() {
                16 => return RastaRole::Magnet,
                17 => return RastaRole::Tonfa,
                18 => return RastaRole::AccelAxe,
                _ => {}
            }
        }
        match self.weapon_type {
            0 => RastaRole::Heavy,
            1 => RastaRole::Support,
            2 => RastaRole::Ko,
            3 => RastaRole::Tank,
            4 | 6 => RastaRole::Gunner,
            7 => RastaRole::Vanguard,
            8 => RastaRole::SwitchAxe,
            9 => RastaRole::Gunlance,
            10 => RastaRole::Archer,
            11 => RastaRole::Rush,
            12 => RastaRole::Horn,
            13 => RastaRole::InsectGlaive,
            14 => RastaRole::ChargeBlade,
            _ => RastaRole::Vanguard,
        }
    }

    /// Builds a `RastaLoadout` descriptor for spawning this Custom Rasta.
    pub fn to_loadout(
        &self,
        slot_style_override: StyleChoice,
        slot_arts_override: [u16; 3],
        slot_sp_override: u8,
    ) -> RastaLoadout {
        let is_indep = self.is_independent_ext();
        let raw_style = if !matches!(slot_style_override, StyleChoice::Auto) {
            slot_style_override
        } else {
            StyleChoice::from_u8(self.style_choice)
        };
        let chosen_style = if raw_style.is_compatible(self.weapon_type, is_indep) {
            raw_style
        } else {
            StyleChoice::Auto
        };
        let (native_style, ext_style_id) = chosen_style.resolve(self.weapon_type, 0, 0, is_indep);
        let eff_style = chosen_style.effective(native_style, ext_style_id);
        let (auto_arts, auto_sp) = default_hunter_arts(self.weapon_type, eff_style, is_indep);
        let cap = eff_style.art_slot_count(is_indep);

        let mut arts = [0u16; 3];
        for i in 0..cap {
            let ov = if slot_arts_override[i] != 0 {
                slot_arts_override[i]
            } else {
                self.hunter_arts[i]
            };
            arts[i] = if ov != 0 && is_art_valid_for_weapon(ov, self.weapon_type, is_indep) {
                ov
            } else {
                auto_arts[i]
            };
        }
        let sp_cap_mask: u8 = if cap == 0 { 0 } else { (1u8 << cap) - 1 };
        let sp = (if slot_sp_override != 0 {
            slot_sp_override
        } else if self.sp_mask != 0 {
            self.sp_mask
        } else {
            auto_sp
        }) & sp_cap_mask;

        RastaLoadout {
            enabled: true,
            name: self.name,
            role: self.role_for_weapon(),
            weapon_type: self.weapon_type,
            weapon_id: 1,
            weapon_level: self.ext_weapon_upgrade as u8,
            head_id: 0,
            body_id: 0,
            arm_id: 0,
            waist_id: 0,
            leg_id: 0,
            armor_level: 0,
            gender: self.gender & 1,
            style: native_style,
            face: self.face,
            hair: self.hair,
            body_appearance: Some(self.body_appearance()),
            ext_weapon_id: self.ext_weapon_id,
            ext_style_id,
            style_choice: chosen_style,
            hunter_arts: arts,
            hunter_arts_sp: sp,
            is_custom_rasta: true,
        }
    }
}

struct SyncCell<T>(UnsafeCell<T>);
unsafe impl<T> Sync for SyncCell<T> {}

static PROFILE: SyncCell<CustomRastaProfile> =
    SyncCell(UnsafeCell::new(CustomRastaProfile::default_profile()));
static PROFILE_LOADED: AtomicBool = AtomicBool::new(false);

#[derive(Copy, Clone)]
enum SessionWeaponChoice {
    Unchanged,
    Native,
    Sdk {
        eq_id: u16,
        upgrade: u16,
        jewels: [u16; 3],
        kind: u16,
        carrier_wt: u8,
    },
}

/// Safe backup of the human player's real `cEquip` while inside the Custom Rasta native
/// Equipment Box screen or while Live 3D Face Preview is toggled on in Village/House/Hub.
struct PlayerBackup {
    ctor_done: bool,
    active: bool,
    equip_session: bool,
    session_modified: bool,
    session_weapon: SessionWeaponChoice,
    actor_backref: u32,
    cequip_buf: [u32; 344], // 1376 bytes = sizeof(cEquip)
}

impl PlayerBackup {
    const fn new() -> Self {
        Self {
            ctor_done: false,
            active: false,
            equip_session: false,
            session_modified: false,
            session_weapon: SessionWeaponChoice::Unchanged,
            actor_backref: 0,
            cequip_buf: [0u32; 344],
        }
    }
}

/// Granular edit kind for live 3D Face Sculpting so only Gender ever triggers `recreateHunter`,
/// while Face, Hair, Innerwear, Eye Color, Features, and Colors update in-place via MHGU's native
/// Item Box functions (zero actor destruction, zero freeze on rapid cycling).
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum FaceEditKind {
    Gender,
    Face,
    Hair,
    Features,
    Innerwear,
    EyeColor,
    Color,
    Voice,
}

const SYNC_RECREATE: u32 = 1 << 0;
const SYNC_FACE: u32 = 1 << 1;
const SYNC_HAIR: u32 = 1 << 2;
const SYNC_INNERWEAR: u32 = 1 << 3;
const SYNC_EYE_COLOR: u32 = 1 << 4;
const SYNC_COLORS_VIS: u32 = 1 << 5;
const SYNC_POST_LOAD: u32 = 1 << 6;

struct VoicePreviewState {
    initialized: bool,
    active: bool,
    voice_1_to_20: u8,
    gender: u8,
    loaded_gender: i8,
    clip_idx: u8,
    timeout_frames: u16,
}

impl VoicePreviewState {
    const fn new() -> Self {
        Self {
            initialized: false,
            active: false,
            voice_1_to_20: 1,
            gender: 1,
            loaded_gender: -1,
            clip_idx: 0,
            timeout_frames: 0,
        }
    }
}

static BACKUP: SyncCell<PlayerBackup> = SyncCell(UnsafeCell::new(PlayerBackup::new()));
static VOICE_PREVIEW: SyncCell<VoicePreviewState> =
    SyncCell(UnsafeCell::new(VoicePreviewState::new()));
static BACKUP_ACTIVE_FLAG: AtomicBool = AtomicBool::new(false);
pub(crate) static EQUIP_BOX_SESSION_FLAG: AtomicBool = AtomicBool::new(false);

/// Lock-free check: true while the human player's `sPlayer + 124` temporarily holds Custom Rasta
/// preview data (Face Sculpting, Native Manage Equipment, or Forge ImGui Live 3D Preview).
#[inline(always)]
pub fn is_player_backed_up() -> bool {
    BACKUP_ACTIVE_FLAG.load(Ordering::Acquire)
}

/// Lock-free check: true specifically while inside the native Item Box "Manage Equipment"
/// (`自定义赖狩人：选装备`) screen targeting Custom Rasta.
#[inline(always)]
pub fn is_in_custom_equip_session() -> bool {
    EQUIP_BOX_SESSION_FLAG.load(Ordering::Acquire)
}

/// Returns Custom Rasta's currently active SDK weapon `(eq_id, upgrade)` inside `Custom Rasta: Equip`
/// (reflecting any in-session selection immediately before exiting the screen, or `None` if Custom
/// Rasta currently wields a native weapon).
pub fn session_active_sdk_weapon() -> Option<(u16, u16)> {
    let bk = unsafe { &*BACKUP.0.get() };
    match bk.session_weapon {
        SessionWeaponChoice::Sdk { eq_id, upgrade, .. } if eq_id != 0 => Some((eq_id, upgrade)),
        SessionWeaponChoice::Native => None,
        _ => {
            let p = unsafe { *PROFILE.0.get() };
            (p.ext_weapon_id != 0).then_some((p.ext_weapon_id, p.ext_weapon_upgrade))
        }
    }
}

/// Called by `box_menu.rs` (`0x144768` hook) whenever the player equips any armor/talisman
/// inside `Custom Rasta: Equip`.
pub fn on_session_armor_or_talisman_selected() {
    let bk = unsafe { &mut *BACKUP.0.get() };
    if bk.equip_session {
        bk.session_modified = true;
    }
}

/// Called by `box_menu.rs` (`0x144768` hook) whenever the player explicitly picks a native weapon
/// (`cat 7..=21`) inside `Custom Rasta: Equip`.
pub fn on_session_native_weapon_selected() {
    let bk = unsafe { &mut *BACKUP.0.get() };
    if bk.equip_session {
        bk.session_modified = true;
        bk.session_weapon = SessionWeaponChoice::Native;
    }
}

/// Called by `box_menu.rs` (`0x144768` hook) whenever the player picks an SDK extended weapon
/// (Accel Axe / Magnet Spike / Tonfa) inside `Custom Rasta: Equip` without mutating the human player.
pub fn on_session_sdk_weapon_selected(
    eq_id: u16,
    upgrade: u16,
    jewels: [u16; 3],
    kind: u16,
    carrier_wt: u8,
) {
    let bk = unsafe { &mut *BACKUP.0.get() };
    if bk.equip_session {
        bk.session_modified = true;
        bk.session_weapon = SessionWeaponChoice::Sdk {
            eq_id,
            upgrade,
            jewels,
            kind,
            carrier_wt,
        };
    }
}

/// Mirrors `src_eq` into the local Gathering Hub / LDN room record (`sPlayer + 7004 + 1376 * slot`)
/// if currently inside a Hub room, preserving the room record's own actor back-reference (`+0x50c/+0x510`).
pub unsafe fn sync_hub_room_cequip(base: u32, src_eq: u32) {
    let splayer = unsafe { get_splayer(base) };
    let session = unsafe { read_u32(base + OFF_SESSION_MGR_PTR) };
    if splayer == 0 || session == 0 || src_eq == 0 {
        return;
    }
    let get_slot: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_NET_GET_MY_SLOT) as usize) };
    let my_slot = unsafe { get_slot(session) };
    if my_slot >= 4 {
        return;
    }
    let room_eq = splayer + SPLAYER_ROOM_EQUIP_ARR + CEQUIP_STRIDE * my_slot;
    let room_valid = unsafe { read_u16(room_eq + CEQUIP_VALID_FLAGS) };
    if (room_valid & 8) == 0 || room_eq == src_eq {
        return;
    }
    let cequip_copy: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_COPY) as usize) };
    let cequip_init: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_INIT) as usize) };
    let cequip_recalc: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_RECALC) as usize) };
    unsafe {
        let r_backref = read_u32(room_eq + CEQUIP_ACTOR_BACKREF);
        let r_stage = read_u32(room_eq + CEQUIP_ACTOR_BACKREF + 4);
        let _ = cequip_copy(room_eq, src_eq);
        write_u32(room_eq + CEQUIP_ACTOR_BACKREF, r_backref);
        write_u32(room_eq + CEQUIP_ACTOR_BACKREF + 4, r_stage);
        let _ = cequip_init(room_eq, 1);
        let _ = cequip_recalc(room_eq);
    }
}

/// Pending main-thread requests queued by the Forge ImGui overlay or rapid Face Menu edits.
pub static REQ_SAVE_PROFILE: AtomicBool = AtomicBool::new(false);
pub static LIVE_PREVIEW_WANTED: AtomicBool = AtomicBool::new(false);
pub static REQ_REFRESH_PREVIEW: AtomicBool = AtomicBool::new(false);
pub static REQ_VOICE_PREVIEW: AtomicBool = AtomicBool::new(false);
static PENDING_FACE_SYNC: AtomicU32 = AtomicU32::new(0);

pub unsafe fn get_profile(base: u32) -> CustomRastaProfile {
    if !PROFILE_LOADED.load(Ordering::Acquire) {
        unsafe { reload_from_save(base) };
    }
    unsafe { *PROFILE.0.get() }
}

pub fn cached_profile() -> CustomRastaProfile {
    unsafe { *PROFILE.0.get() }
}

pub fn set_cached_profile(mut p: CustomRastaProfile) {
    p.use_live_player_gear = 0;
    unsafe { *PROFILE.0.get() = p };
    PROFILE_LOADED.store(true, Ordering::Release);
}

/// Locates the local human hunter's persistent `cEquip*` (`sPlayer + 124`).
/// Returns `0` when the player is currently in Prowler mode or `sPlayer` is uninitialized.
pub unsafe fn find_local_hunter_cequip(base: u32) -> u32 {
    let splayer = unsafe { get_splayer(base) };
    if splayer == 0 {
        return 0;
    }
    if unsafe { read_u8(splayer + 40028) } == 0 {
        return splayer + 124;
    }
    0
}

#[inline]
unsafe fn is_local_player_ready(local: u32) -> bool {
    let vtbl = unsafe { read_u32(local) };
    if vtbl == 0 {
        return false;
    }
    let is_ready_fn = unsafe { read_u32(vtbl + 0x88) };
    if is_ready_fn == 0 {
        return true;
    }
    let ready: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute(is_ready_fn as usize) };
    unsafe { ready(local) == 1 }
}

/// Refreshes the 3D appearance & equipment of the live local hunter (House/Village/Hub)
/// by calling `uPlayer::vtable[0x160]` (`0x27c718` -> `sPlayer::recreateHunter`).
/// Used ONLY when entering/exiting a session or toggling Gender (`0 <-> 1`).
///
/// CRITICAL:
/// - `sPlayer::recreateHunter` (`0x27697c`) DESTROYS `local` and synchronously spawns a brand-new
///   `uPlayer` in `splayer->players[mySlot]`. NEVER dereference `local` after calling `vtbl[0x160]`.
/// - Checks `uPlayer::isReady()` (`vtbl[0x88] = 0x27c664`, matching GU's own `uUIItemBox` check at
///   `0x717e08`): if parts from a previous refresh are still loading, defers to the next ready frame.
unsafe fn refresh_actor_visuals(base: u32, eq: u32) {
    let splayer = unsafe { get_splayer(base) };
    if splayer == 0 || eq == 0 {
        PENDING_FACE_SYNC.fetch_and(!SYNC_RECREATE, Ordering::AcqRel);
        return;
    }
    let local = unsafe { get_local_player(base, splayer) };
    if local == 0 {
        return;
    }
    if unsafe { is_uplayer_quest(base, local) } {
        PENDING_FACE_SYNC.store(0, Ordering::Release);
        return;
    }
    if !unsafe { is_local_player_ready(local) } {
        PENDING_FACE_SYNC.fetch_or(SYNC_RECREATE, Ordering::AcqRel);
        return;
    }
    let vtbl = unsafe { read_u32(local) };
    let apply_equip_fn = if vtbl != 0 {
        unsafe { read_u32(vtbl + 0x160) }
    } else {
        0
    };
    if apply_equip_fn != 0 {
        let apply_fn: unsafe extern "C" fn(u32, u32) =
            unsafe { core::mem::transmute(apply_equip_fn as usize) };
        PENDING_FACE_SYNC.store(0, Ordering::Release);
        unsafe { apply_fn(local, eq) };
    }
}

/// Flushes any queued in-place appearance updates (Face, Hair, Innerwear, Eye Color, Features,
/// Colors) onto the live local hunter using MHGU's own `uUIItemBox` functions — ZERO actor
/// destruction, ZERO `recreateHunter` spam, completely safe under rapid button repeat!
unsafe fn flush_pending_face_sync(base: u32) {
    let mask = PENDING_FACE_SYNC.load(Ordering::Acquire);
    if mask == 0 {
        return;
    }
    let eq = unsafe { find_local_hunter_cequip(base) };
    let splayer = unsafe { get_splayer(base) };
    if eq == 0 || splayer == 0 {
        PENDING_FACE_SYNC.store(0, Ordering::Release);
        return;
    }
    let local = unsafe { get_local_player(base, splayer) };
    if local == 0 || unsafe { is_uplayer_quest(base, local) } {
        PENDING_FACE_SYNC.store(0, Ordering::Release);
        return;
    }
    if !unsafe { is_local_player_ready(local) } {
        return;
    }

    if (mask & SYNC_RECREATE) != 0 {
        unsafe { refresh_actor_visuals(base, eq) };
        return;
    }

    let prof = unsafe { *PROFILE.0.get() };
    let mut next_mask = 0u32;

    if (mask & SYNC_FACE) != 0 {
        let req_part: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute((base + OFF_REQUEST_LOAD_PART_MODEL) as usize) };
        unsafe {
            let _ = req_part(local, 6, prof.face.min(17) as u32);
        }
        next_mask |= SYNC_POST_LOAD;
    }
    if (mask & SYNC_HAIR) != 0 {
        let req_part: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute((base + OFF_REQUEST_LOAD_PART_MODEL) as usize) };
        unsafe {
            let _ = req_part(local, 5, prof.hair.min(29) as u32);
        }
        next_mask |= SYNC_POST_LOAD;
    }
    if (mask & SYNC_INNERWEAR) != 0 {
        let upd_inner: unsafe extern "C" fn(u32) =
            unsafe { core::mem::transmute((base + OFF_UPDATE_INNERWEAR) as usize) };
        unsafe { upd_inner(local) };
        next_mask |= SYNC_POST_LOAD;
    }

    // If we just kicked off an async model load (Face/Hair/Innerwear), defer eye/color re-apply
    // until `is_local_player_ready(local)` returns true again once the new mesh finishes streaming.
    if next_mask != 0 {
        PENDING_FACE_SYNC.store(
            next_mask | (mask & (SYNC_EYE_COLOR | SYNC_COLORS_VIS)),
            Ordering::Release,
        );
        return;
    }

    let need_eye = (mask & (SYNC_EYE_COLOR | SYNC_POST_LOAD)) != 0;
    let need_vis = (mask & (SYNC_EYE_COLOR | SYNC_COLORS_VIS | SYNC_POST_LOAD)) != 0;
    let need_col = (mask & (SYNC_COLORS_VIS | SYNC_POST_LOAD)) != 0;

    if need_eye {
        let set_eye: unsafe extern "C" fn(u32, u32) =
            unsafe { core::mem::transmute((base + OFF_SET_EYE_COLOR) as usize) };
        unsafe { set_eye(local, prof.eye_color.min(9) as u32) };
    }
    if need_vis {
        let refresh_vis: unsafe extern "C" fn(u32) =
            unsafe { core::mem::transmute((base + OFF_REFRESH_HAIR_FACE_VIS) as usize) };
        unsafe { refresh_vis(local) };
    }
    if need_col {
        let apply_col: unsafe extern "C" fn(u32) =
            unsafe { core::mem::transmute((base + OFF_APPLY_PART_COLORS) as usize) };
        unsafe { apply_col(local) };
    }

    PENDING_FACE_SYNC.store(0, Ordering::Release);
}

/// Initializes MHGU's native `sSound` Hunter Voice Preview slot (`mode = 0`, verified at `0x4ee444`).
/// Always stops any already-open voice preview session (`0x4ee810`, `r2 = 7`) first so `0x4ee444`'s
/// `0xbf1364(..., 6)` sound mode trigger is NEVER stacked/double-fired without a matching restore!
pub unsafe fn begin_voice_preview_session(base: u32) {
    let ssound = unsafe { read_u32(base + OFF_SOUND_MGR_PTR) };
    if ssound == 0 {
        return;
    }
    let st = unsafe { &mut *VOICE_PREVIEW.0.get() };
    if st.initialized {
        unsafe { stop_voice_preview(base) };
    }
    let voice_begin: unsafe extern "C" fn(u32) =
        unsafe { core::mem::transmute((base + OFF_SOUND_VOICE_BEGIN) as usize) };
    unsafe { voice_begin(ssound) };
    let st = unsafe { &mut *VOICE_PREVIEW.0.get() };
    st.initialized = true;
    st.active = false;
    st.loaded_gender = -1;
    st.timeout_frames = 0;
}

/// Arms & plays an authentic MHGU hunter voice sample (`vo/01.arc..20.arc`) for `prof`'s
/// current `(gender, voice)` using `sSound` (`0x4ee8ac` + `0x4ee55c`). Cycles through all 7
/// native Character Creation voice clips (`0..=6`) on repeated auditions.
pub unsafe fn trigger_voice_preview(base: u32, prof: &CustomRastaProfile) {
    let ssound = unsafe { read_u32(base + OFF_SOUND_MGR_PTR) };
    if ssound == 0 {
        return;
    }
    let gender = prof.gender & 1;
    let voice_1_to_20 = prof.voice.min(19) + 1;

    // `0x4ee55c` only detects voice-ID changes (`+0x1a10`), NOT gender-only changes!
    // Reset cleanly via `stop` (`0x4ee810`) + `begin` (`0x4ee444`) whenever uninitialized
    // or switching Male <-> Female (never stacking `0x4ee444` twice!).
    let need_reinit = {
        let st = unsafe { &mut *VOICE_PREVIEW.0.get() };
        !st.initialized || (st.loaded_gender >= 0 && st.loaded_gender != gender as i8)
    };
    if need_reinit {
        unsafe { begin_voice_preview_session(base) };
    }

    let st = unsafe { &mut *VOICE_PREVIEW.0.get() };
    if st.loaded_gender != gender as i8 || st.voice_1_to_20 != voice_1_to_20 {
        // Match MHGU Character Creation (`0x68708c`): start at clip 0 on a newly selected voice/gender.
        st.clip_idx = 0;
        st.loaded_gender = gender as i8;
    }

    // Match MHGU Character Creation (`0x686ce8..0x686d0c`): cycle all 7 hunter voice clips (0..=6).
    let clip = st.clip_idx % 7;
    st.clip_idx = (clip + 1) % 7;
    st.voice_1_to_20 = voice_1_to_20;
    st.gender = gender;
    st.active = true;
    st.timeout_frames = 180; // ~3 seconds of async load + playback polling

    let voice_play: unsafe extern "C" fn(u32, u32) =
        unsafe { core::mem::transmute((base + OFF_SOUND_VOICE_PLAY) as usize) };
    let voice_tick: unsafe extern "C" fn(u32, u32, i32) =
        unsafe { core::mem::transmute((base + OFF_SOUND_VOICE_TICK) as usize) };
    unsafe {
        voice_play(ssound, clip as u32);
        voice_tick(ssound, voice_1_to_20 as u32, gender as i32);
    }
}

/// Polls MHGU's native voice preview loader (`0x4ee55c`) each frame while a preview is loading.
/// When triggered outside `FaceMenu` (e.g. Forge ImGui), automatically calls `stop_voice_preview`
/// (`0x4ee810`, `r2 = 7`) once the preview finishes so Character Creation sound mode `6` never leaks!
unsafe fn tick_voice_preview(base: u32) {
    if REQ_VOICE_PREVIEW.swap(false, Ordering::AcqRel) {
        let prof = unsafe { *PROFILE.0.get() };
        unsafe { trigger_voice_preview(base, &prof) };
        return;
    }
    let (active, voice_id, gender, expired) = {
        let st = unsafe { &mut *VOICE_PREVIEW.0.get() };
        if !st.active {
            return;
        }
        let mut exp = false;
        if st.timeout_frames > 0 {
            st.timeout_frames -= 1;
            if st.timeout_frames == 0 {
                st.active = false;
                exp = true;
            }
        }
        (true, st.voice_1_to_20, st.gender, exp)
    };
    if !active {
        return;
    }
    let ssound = unsafe { read_u32(base + OFF_SOUND_MGR_PTR) };
    if ssound == 0 {
        let st = unsafe { &mut *VOICE_PREVIEW.0.get() };
        st.active = false;
        st.timeout_frames = 0;
        return;
    }
    let voice_tick: unsafe extern "C" fn(u32, u32, i32) =
        unsafe { core::mem::transmute((base + OFF_SOUND_VOICE_TICK) as usize) };
    unsafe { voice_tick(ssound, voice_id as u32, gender as i32) };

    if expired {
        let in_face_or_equip = unsafe { (*BACKUP.0.get()).equip_session };
        if !in_face_or_equip {
            unsafe { stop_voice_preview(base) };
        }
    }
}

/// Cleanly stops any active voice preview and releases its temporary voice `.arc` (`0x4ee810`).
pub unsafe fn stop_voice_preview(base: u32) {
    REQ_VOICE_PREVIEW.store(false, Ordering::Release);
    let st = unsafe { &mut *VOICE_PREVIEW.0.get() };
    if !st.initialized && !st.active {
        return;
    }
    let ssound = unsafe { read_u32(base + OFF_SOUND_MGR_PTR) };
    if ssound != 0 {
        let voice_end: unsafe extern "C" fn(u32) =
            unsafe { core::mem::transmute((base + OFF_SOUND_VOICE_END) as usize) };
        unsafe { voice_end(ssound) };
    }
    st.initialized = false;
    st.active = false;
    st.loaded_gender = -1;
    st.timeout_frames = 0;
}

/// Saves a full copy of the human player's real `sPlayer + 124` (`cEquip`) if not already backed up.
unsafe fn ensure_player_backed_up(base: u32) -> bool {
    let eq = unsafe { find_local_hunter_cequip(base) };
    if eq == 0 {
        return false;
    }
    let bk = unsafe { &mut *BACKUP.0.get() };
    if bk.active {
        return true;
    }
    let cequip_ctor: unsafe extern "C" fn(u32) =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_CTOR) as usize) };
    let cequip_copy: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_COPY) as usize) };

    let dst = bk.cequip_buf.as_mut_ptr() as u32;
    if !bk.ctor_done {
        unsafe { cequip_ctor(dst) };
        bk.ctor_done = true;
    }
    bk.actor_backref = unsafe { read_u32(eq + CEQUIP_ACTOR_BACKREF) };
    unsafe {
        let _ = cequip_copy(dst, eq);
    }
    bk.active = true;
    BACKUP_ACTIVE_FLAG.store(true, Ordering::Release);
    true
}

/// Writes `prof`'s appearance (gender/face/hair/makeup/innerwear/voice/eye/colors) and either
/// bare innerwear (`bare_innerwear == true`, used by Face Sculpting so armor/helmets never hide
/// Face, Hair, or Innerwear 1..8) or saved 7-slot equipment (`bare_innerwear == false`) onto `eq`.
unsafe fn apply_profile_to_live_cequip(
    base: u32,
    eq: u32,
    prof: &CustomRastaProfile,
    bare_innerwear: bool,
) {
    let item_init: unsafe extern "C" fn(u32) =
        unsafe { core::mem::transmute((base + OFF_EQUIP_ITEM_INIT) as usize) };
    let item_copy: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_EQUIP_ITEM_COPY) as usize) };
    let set_box_idx: unsafe extern "C" fn(u32, u32, u32) =
        unsafe { core::mem::transmute((base + OFF_EQUIP_SET_BOX_IDX) as usize) };
    let cequip_init: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_INIT) as usize) };
    let cequip_recalc: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_RECALC) as usize) };
    let set_color: unsafe extern "C" fn(u32, u32, *const u32) =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_SET_COLOR) as usize) };

    unsafe {
        let mut clean_item = [0u32; 11];
        item_init(clean_item.as_mut_ptr() as u32);
        if prof.has_equip_snapshot != 0 {
            write_u8(eq + CEQUIP_WEAPON_TYPE, prof.weapon_type);
            for slot_i in 0..7u32 {
                let rec = eq + CEQUIP_ITEMS_BASE + CEQUIP_ITEM_STRIDE * slot_i;
                let _ = item_copy(rec, clean_item.as_ptr() as u32);
                // Copy ONLY the 36-byte item payload (`+0x04..+0x28`, words `1..10`) so the
                // live `cEquipItem`'s C++ vtable (`w == 0`) and skill buffer (`w == 10`) are
                // NEVER overwritten with stale pointers across game restarts!
                for w in 1..10usize {
                    write_u32(rec + (w as u32) * 4, prof.items[slot_i as usize][w]);
                }
                set_box_idx(eq + 4, slot_i, 0xffff);
            }
        } else {
            // Before Custom Rasta has any saved equipment snapshot, start with a clean starter
            // weapon of `prof.weapon_type` and bare innerwear (slots 1..=5 unequipped) so the
            // Custom Rasta preview NEVER appears dressed in the human player's helmet & armor!
            let wt = if prof.weapon_type <= 14 && prof.weapon_type != 5 {
                prof.weapon_type
            } else {
                7
            };
            write_u8(eq + CEQUIP_WEAPON_TYPE, wt);
            let w_rec = eq + CEQUIP_ITEMS_BASE;
            let _ = item_copy(w_rec, clean_item.as_ptr() as u32);
            item_init(w_rec);
            write_u16(w_rec + 4, ((wt as u16) + 7) & 0x1f);
            write_u16(w_rec + 6, 1);
            set_box_idx(eq + 4, 0, 0xffff);
            for slot_i in 1..=5u32 {
                let rec = eq + CEQUIP_ITEMS_BASE + CEQUIP_ITEM_STRIDE * slot_i;
                let _ = item_copy(rec, clean_item.as_ptr() as u32);
                write_u32(rec + 4, slot_i); // cat = 1..5, equip_id = 0 (unequipped -> innerwear)
                write_u16(rec + 8, 0);
                set_box_idx(eq + 4, slot_i, 0xffff);
            }
            let t_rec = eq + CEQUIP_ITEMS_BASE + CEQUIP_ITEM_STRIDE * 6;
            let _ = item_copy(t_rec, clean_item.as_ptr() as u32);
            set_box_idx(eq + 4, 6, 0xffff);
        }

        // During Face & Appearance Sculpting (`Custom Rasta: Face`), temporarily unequip armor
        // slots 1..=5 (Body/Arm/Waist/Leg/Head -> row 0 = bare innerwear) on the live preview
        // `cEquip` only (never modifying `prof.items`), matching MHGU's Character Creation preview!
        if bare_innerwear {
            for slot_i in 1..=5u32 {
                let rec = eq + CEQUIP_ITEMS_BASE + CEQUIP_ITEM_STRIDE * slot_i;
                let _ = item_copy(rec, clean_item.as_ptr() as u32);
                write_u32(rec + 4, slot_i); // cat = 1..5, equip_id = 0 (unequipped -> innerwear)
                write_u16(rec + 8, 0);
                set_box_idx(eq + 4, slot_i, 0xffff);
            }
        }

        write_u8(eq + CEQUIP_GENDER, prof.gender & 1);
        write_u8(eq + CEQUIP_VOICE, prof.voice.min(19) + 1);     // +0x4d5 = Voice 1..20 (1-based!)
        write_u8(eq + CEQUIP_EYE_COLOR, prof.eye_color.min(9));  // +0x4d6 = Eye Color 0..9 (10 colors, 0x162f83c)
        write_u8(eq + CEQUIP_FACE, prof.innerwear.min(6));       // +0x4d7 = Innerwear 0..6 (7 types, 0x162f830)
        write_u8(eq + CEQUIP_MAKEUP, prof.hair.min(29));         // +0x4da = Hair / part 5 (0..29)
        write_u8(eq + CEQUIP_CLOTHING, prof.face.min(17));       // +0x4db = Face / part 6 (0..17)
        write_u8(eq + CEQUIP_HAIR, prof.features.min(14));       // +0x4dc = Features/Makeup 0..14 (15 types, 0x162f838)

        for i in 0..32usize {
            let b = prof.name[i];
            write_u8(eq + CEQUIP_HUNTER_NAME + i as u32, b);
            write_u8(eq + CEQUIP_PROWLER_NAME + i as u32, b);
        }
        write_u8(eq + CEQUIP_HUNTER_NAME + 31, 0);
        write_u8(eq + CEQUIP_PROWLER_NAME + 31, 0);

        let _ = cequip_init(eq, 1);
        let _ = cequip_recalc(eq);

        if prof.has_equip_snapshot != 0 && !bare_innerwear {
            for (i, &rgba) in prof.armor_pigments.iter().enumerate() {
                set_color(eq, i as u32, &rgba as *const u32);
            }
        }
        for (i, &rgba) in prof.char_colors.iter().enumerate() {
            set_color(eq, (5 + i) as u32, &rgba as *const u32);
        }

        // Mirror Custom Rasta's temporary preview onto the Hub room slot as well so Gathering Hub
        // Prep Area displays Custom Rasta (not the human player) while sculpting/equipping!
        sync_hub_room_cequip(base, eq);
        refresh_actor_visuals(base, eq);
    }
}

/// Restores the human player's original `cEquip` (both `sPlayer + 124` and Gathering Hub room
/// record `sPlayer + 7004 + 1376 * my_slot`), triggers Hub network sync, and refreshes their live
/// 3D model. Safe to call anytime (no-op if no backup is active).
pub unsafe fn ensure_player_restored(base: u32) {
    unsafe { stop_voice_preview(base) };
    PENDING_FACE_SYNC.store(0, Ordering::Release);
    EQUIP_BOX_SESSION_FLAG.store(false, Ordering::Release);
    let bk = unsafe { &mut *BACKUP.0.get() };
    if !bk.active {
        bk.equip_session = false;
        BACKUP_ACTIVE_FLAG.store(false, Ordering::Release);
        return;
    }
    let eq = unsafe { find_local_hunter_cequip(base) };
    if eq != 0 {
        let cequip_copy: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute((base + OFF_CEQUIP_COPY) as usize) };
        let cequip_init: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute((base + OFF_CEQUIP_INIT) as usize) };
        let cequip_recalc: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute((base + OFF_CEQUIP_RECALC) as usize) };
        let src = bk.cequip_buf.as_ptr() as u32;
        unsafe {
            // CRITICAL: Preserve the CURRENT live actor back-reference (`+0x50c`) and stage ptr
            // (`+0x510`) across `cequip_copy`! Previous `recreateHunter` calls destroyed the old
            // actor saved in `bk.actor_backref`, so restoring `bk.actor_backref` would hand a
            // dangling freed pointer straight to `cequip_recalc` (`0x26fc3c`)!
            let cur_backref = read_u32(eq + CEQUIP_ACTOR_BACKREF);
            let cur_stage = read_u32(eq + CEQUIP_ACTOR_BACKREF + 4);
            let _ = cequip_copy(eq, src);
            write_u32(eq + CEQUIP_ACTOR_BACKREF, cur_backref);
            write_u32(eq + CEQUIP_ACTOR_BACKREF + 4, cur_stage);
            let _ = cequip_init(eq, 1);
            let _ = cequip_recalc(eq);

            // Also restore the Gathering Hub / LDN room equipment slot (`sPlayer + 7004 + 1376*slot`)
            // which `sPlayer::recreateHunter` (`0x276e98`) mirrors during Hub preview edits!
            let splayer = get_splayer(base);
            let session = read_u32(base + OFF_SESSION_MGR_PTR);
            if splayer != 0 && session != 0 {
                let get_slot: unsafe extern "C" fn(u32) -> u32 =
                    core::mem::transmute((base + OFF_NET_GET_MY_SLOT) as usize);
                let my_slot = get_slot(session);
                if my_slot < 4 {
                    let room_eq = splayer + SPLAYER_ROOM_EQUIP_ARR + CEQUIP_STRIDE * my_slot;
                    let room_valid = read_u16(room_eq + CEQUIP_VALID_FLAGS);
                    if (room_valid & 8) != 0 {
                        let r_backref = read_u32(room_eq + CEQUIP_ACTOR_BACKREF);
                        let r_stage = read_u32(room_eq + CEQUIP_ACTOR_BACKREF + 4);
                        let _ = cequip_copy(room_eq, src);
                        write_u32(room_eq + CEQUIP_ACTOR_BACKREF, r_backref);
                        write_u32(room_eq + CEQUIP_ACTOR_BACKREF + 4, r_stage);
                        let _ = cequip_init(room_eq, 1);
                        let _ = cequip_recalc(room_eq);
                    }
                }
            }

            refresh_actor_visuals(base, eq);
        }
    }
    bk.active = false;
    bk.equip_session = false;
    BACKUP_ACTIVE_FLAG.store(false, Ordering::Release);
    LIVE_PREVIEW_WANTED.store(false, Ordering::Release);

    // Now that `BACKUP_ACTIVE_FLAG == false`, push the restored human player equipment back to
    // the Online/LDN Gathering Hub room sync (`0x720930` -> `0x22e474`)!
    unsafe {
        let snet = read_u32(base + OFF_NET_MGR_PTR);
        if snet != 0 {
            let in_room: unsafe extern "C" fn(u32) -> u32 =
                core::mem::transmute((base + OFF_NET_IS_IN_ROOM) as usize);
            if in_room(snet) == 1 {
                let mark_dirty: unsafe extern "C" fn(u32) =
                    core::mem::transmute((base + OFF_NET_MARK_EQUIP_DIRTY) as usize);
                mark_dirty(snet);
            }
        }
    }
}

/// Starts a native Item Box "Face & Appearance Sculpting" (`自定义赖狩人：捏脸`) session:
/// backs up the player's own `cEquip`, applies the Custom Rasta's face & bare innerwear onto
/// `sPlayer + 124`, and refreshes the live 3D hunter right beside the Item Box menu!
pub unsafe fn begin_custom_face_session(base: u32) -> bool {
    if !PROFILE_LOADED.load(Ordering::Acquire) {
        unsafe { reload_from_save(base) };
    }
    let eq = unsafe { find_local_hunter_cequip(base) };
    if eq == 0 {
        return false;
    }
    if !unsafe { ensure_player_backed_up(base) } {
        return false;
    }
    let prof = unsafe { *PROFILE.0.get() };
    unsafe {
        apply_profile_to_live_cequip(base, eq, &prof, true);
        begin_voice_preview_session(base);
    }
    let bk = unsafe { &mut *BACKUP.0.get() };
    bk.equip_session = true;
    true
}

/// Immediately updates the live 3D preview hunter (or auditions the hunter's real voice) while
/// sculpting in the native Item Box menu.
///
/// Uses MHGU's native in-place functions (`0x2873f0`, `0x2899fc`, `0x289fb0`, `0x2886e4`,
/// `0x289ae0`) for all face/hair/innerwear/eye/feature/color changes — ONLY Gender ever calls
/// `recreateHunter` (`vtbl[0x160]`).
pub unsafe fn live_update_face_preview(base: u32, prof: &CustomRastaProfile, kind: FaceEditKind) {
    set_cached_profile(*prof);
    let eq = unsafe { find_local_hunter_cequip(base) };
    if eq == 0 {
        return;
    }
    let set_color: unsafe extern "C" fn(u32, u32, *const u32) =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_SET_COLOR) as usize) };

    unsafe {
        write_u8(eq + CEQUIP_GENDER, prof.gender & 1);
        write_u8(eq + CEQUIP_VOICE, prof.voice.min(19) + 1);     // +0x4d5 = Voice 1..20 (1-based!)
        write_u8(eq + CEQUIP_EYE_COLOR, prof.eye_color.min(9));  // +0x4d6 = Eye Color 0..9 (10 colors, 0x162f83c)
        write_u8(eq + CEQUIP_FACE, prof.innerwear.min(6));       // +0x4d7 = Innerwear 0..6 (7 types, 0x162f830)
        write_u8(eq + CEQUIP_MAKEUP, prof.hair.min(29));         // +0x4da = Hair / part 5 (0..29)
        write_u8(eq + CEQUIP_CLOTHING, prof.face.min(17));       // +0x4db = Face / part 6 (0..17)
        write_u8(eq + CEQUIP_HAIR, prof.features.min(14));       // +0x4dc = Features/Makeup 0..14 (15 types, 0x162f838)

        for (i, &rgba) in prof.char_colors.iter().enumerate() {
            set_color(eq, (5 + i) as u32, &rgba as *const u32);
        }

        match kind {
            FaceEditKind::Gender => {
                // Switching Male <-> Female requires skeleton/rig recreation and resets voice bank.
                begin_voice_preview_session(base);
                PENDING_FACE_SYNC.fetch_or(SYNC_RECREATE, Ordering::AcqRel);
                flush_pending_face_sync(base);
            }
            FaceEditKind::Face => {
                PENDING_FACE_SYNC.fetch_or(SYNC_FACE, Ordering::AcqRel);
                flush_pending_face_sync(base);
            }
            FaceEditKind::Hair => {
                PENDING_FACE_SYNC.fetch_or(SYNC_HAIR, Ordering::AcqRel);
                flush_pending_face_sync(base);
            }
            FaceEditKind::Innerwear => {
                PENDING_FACE_SYNC.fetch_or(SYNC_INNERWEAR, Ordering::AcqRel);
                flush_pending_face_sync(base);
            }
            FaceEditKind::EyeColor => {
                PENDING_FACE_SYNC.fetch_or(SYNC_EYE_COLOR, Ordering::AcqRel);
                flush_pending_face_sync(base);
            }
            FaceEditKind::Features | FaceEditKind::Color => {
                PENDING_FACE_SYNC.fetch_or(SYNC_COLORS_VIS, Ordering::AcqRel);
                flush_pending_face_sync(base);
            }
            FaceEditKind::Voice => {
                trigger_voice_preview(base, prof);
            }
        }
    }
}

/// Saves the sculpted Custom Rasta profile to savedata and restores the human player's real look.
pub unsafe fn finish_custom_face_session(base: u32) {
    let ok = unsafe { save_profile(base) };
    let p = cached_profile();
    forge::log::prelude::error!(
        "[legend_rasta] saved Custom Rasta '{}' face from native Item Box (gender={} face={} hair={} inner={} saved={})",
        p.name_str(),
        p.gender,
        p.face,
        p.hair,
        p.innerwear,
        ok
    );
    unsafe { ensure_player_restored(base) };
}

/// Starts a native MHGU "Manage Equipment" (`管理装备` / `变更装备`) editing session targeting
/// the Custom Rasta: backs up the player's own gear, loads the Custom Rasta onto `sPlayer + 124`,
/// and refreshes the 3D preview hunter.
pub unsafe fn begin_custom_equip_session(base: u32) -> bool {
    if !PROFILE_LOADED.load(Ordering::Acquire) {
        unsafe { reload_from_save(base) };
    }
    let eq = unsafe { find_local_hunter_cequip(base) };
    if eq == 0 {
        return false;
    }
    if !unsafe { ensure_player_backed_up(base) } {
        return false;
    }
    let prof = unsafe { *PROFILE.0.get() };
    unsafe { apply_profile_to_live_cequip(base, eq, &prof, false) };
    let bk = unsafe { &mut *BACKUP.0.get() };
    bk.equip_session = true;
    bk.session_modified = false;
    bk.session_weapon = SessionWeaponChoice::Unchanged;
    EQUIP_BOX_SESSION_FLAG.store(true, Ordering::Release);
    forge::log::prelude::error!(
        "[legend_rasta] entered native Manage Equipment session for Custom Rasta '{}'",
        prof.name_str()
    );
    true
}

/// Ends the native "Manage Equipment" session: saves all edited weapon (native OR SDK extended
/// Accel Axe / Magnet Spike / Tonfa) / 5 armor pieces / talisman / transmog / decorations / armor
/// pigments into `CustomRastaProfile` & savedata, then restores the human player's original `cEquip`.
pub unsafe fn finish_custom_equip_session(base: u32, save_changes: bool) {
    let (active_session, session_modified, session_weapon) = {
        let bk = unsafe { &mut *BACKUP.0.get() };
        let res = (bk.equip_session, bk.session_modified, bk.session_weapon);
        bk.session_modified = false;
        bk.session_weapon = SessionWeaponChoice::Unchanged;
        res
    };
    if !active_session {
        return;
    }
    if save_changes {
        let eq = unsafe { find_local_hunter_cequip(base) };
        if eq != 0 {
            let mut p = unsafe { *PROFILE.0.get() };
            let mut pigments_changed = false;
            for c in 0..5usize {
                let col = unsafe { read_u32(eq + CEQUIP_COLORS_BASE + (c as u32) * 4) };
                if p.armor_pigments[c] != col {
                    p.armor_pigments[c] = col;
                    pigments_changed = true;
                }
            }
            if session_modified || pigments_changed || p.has_equip_snapshot != 0 {
                let wt = unsafe { read_u8(eq + CEQUIP_WEAPON_TYPE) };
                if wt <= 14 && wt != 5 {
                    p.weapon_type = wt;
                }
                for slot in 0..7u32 {
                    let rec = eq + CEQUIP_ITEMS_BASE + CEQUIP_ITEM_STRIDE * slot;
                    // Store ONLY the 36-byte item payload (`words 1..10`) and clear `word 0`
                    // (vtable ptr) & `word 10` (runtime buffer ptr) so no raw pointers are persisted.
                    p.items[slot as usize][0] = 0;
                    for w in 1..10usize {
                        p.items[slot as usize][w] = unsafe { read_u32(rec + (w as u32) * 4) };
                    }
                    p.items[slot as usize][10] = 0;
                }
                match session_weapon {
                    SessionWeaponChoice::Unchanged => {
                        // Preserve any previously equipped SDK extended weapon (Accel Axe / Magnet
                        // Spike / Tonfa) when the user only changed armor, talisman, or pigments!
                    }
                    SessionWeaponChoice::Native => {
                        p.ext_weapon_id = 0;
                        p.ext_weapon_upgrade = 0;
                        p.ext_weapon_jewels = [0; 3];
                        p.ext_weapon_kind = 0;
                    }
                    SessionWeaponChoice::Sdk {
                        eq_id,
                        upgrade,
                        jewels,
                        kind,
                        carrier_wt,
                    } => {
                        p.ext_weapon_id = eq_id;
                        p.ext_weapon_upgrade = upgrade;
                        p.ext_weapon_jewels = jewels;
                        // Store independent class (`>= 16`) directly, or `(native_class + 1)` in `1..=15`
                        // so `0` remains reserved for legacy/untagged profiles!
                        p.ext_weapon_kind = if kind >= 16 { kind } else { (kind & 0x0f) + 1 };
                        p.weapon_type = carrier_wt;
                    }
                }
                p.has_equip_snapshot = 1;
                p.use_live_player_gear = 0;
                unsafe { *PROFILE.0.get() = p };
                let ok = unsafe { save_profile(base) };
                forge::log::prelude::error!(
                    "[legend_rasta] saved Custom Rasta '{}' equipment from native box (wt={} ext_wid={} ext_kind={} upg={} saved={})",
                    p.name_str(),
                    p.weapon_type,
                    p.ext_weapon_id,
                    p.ext_weapon_kind,
                    p.ext_weapon_upgrade,
                    ok
                );
            }
        }
    }
    unsafe { ensure_player_restored(base) };
}

/// Executes any deferred main-thread save & Live 3D Face Preview requests from Forge ImGui.
pub unsafe fn process_deferred_requests(base: u32) {
    if !PROFILE_LOADED.load(Ordering::Acquire) {
        unsafe { reload_from_save(base) };
    }
    if REQ_SAVE_PROFILE.swap(false, Ordering::AcqRel) {
        let _ = unsafe { save_profile(base) };
    }

    // Poll native Hunter Voice Preview async archive loader (`sSound 0x4ee55c`).
    unsafe { tick_voice_preview(base) };

    // Drain any deferred in-place 3D updates (or Gender recreate) queued while `isReady() != 1`.
    if PENDING_FACE_SYNC.load(Ordering::Acquire) != 0 {
        unsafe { flush_pending_face_sync(base) };
    }

    // Never interfere while inside the native Item Box Manage Equipment session.
    let bk = unsafe { &mut *BACKUP.0.get() };
    if bk.equip_session {
        // Still allow live face/color edits from ImGui while inside Manage Equipment!
        if REQ_REFRESH_PREVIEW.swap(false, Ordering::AcqRel) {
            let eq = unsafe { find_local_hunter_cequip(base) };
            if eq != 0 {
                let prof = unsafe { *PROFILE.0.get() };
                unsafe { apply_appearance_only_to_live(base, eq, &prof) };
            }
        }
        return;
    }

    // Auto-disable Live 3D Preview & Voice Preview if the player is inside a Quest!
    let splayer = unsafe { get_splayer(base) };
    let local = unsafe { get_local_player(base, splayer) };
    let in_quest = local != 0 && unsafe { is_uplayer_quest(base, local) };
    if in_quest {
        unsafe { stop_voice_preview(base) };
    }
    let want_preview = LIVE_PREVIEW_WANTED.load(Ordering::Acquire) && !in_quest;

    if want_preview {
        let just_enabled = !bk.active;
        let need_refresh = REQ_REFRESH_PREVIEW.swap(false, Ordering::AcqRel);
        if just_enabled {
            if unsafe { ensure_player_backed_up(base) } {
                let eq = unsafe { find_local_hunter_cequip(base) };
                if eq != 0 {
                    let prof = unsafe { *PROFILE.0.get() };
                    unsafe { apply_profile_to_live_cequip(base, eq, &prof, false) };
                }
            }
        } else if need_refresh {
            let eq = unsafe { find_local_hunter_cequip(base) };
            if eq != 0 {
                let prof = unsafe { *PROFILE.0.get() };
                unsafe { apply_appearance_only_to_live(base, eq, &prof) };
            }
        }
    } else if bk.active {
        unsafe { ensure_player_restored(base) };
    }
}

/// Updates face/gender/hair/makeup/innerwear/eye/colors on `eq` in-place (only recreating the
/// actor if Gender actually changed!), preventing freeze when dragging ImGui sliders rapidly.
unsafe fn apply_appearance_only_to_live(base: u32, eq: u32, prof: &CustomRastaProfile) {
    let set_color: unsafe extern "C" fn(u32, u32, *const u32) =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_SET_COLOR) as usize) };
    unsafe {
        let old_gender = read_u8(eq + CEQUIP_GENDER) & 1;
        let old_inner = read_u8(eq + CEQUIP_FACE);
        let old_hair = read_u8(eq + CEQUIP_MAKEUP);
        let old_face = read_u8(eq + CEQUIP_CLOTHING);
        let old_eye = read_u8(eq + CEQUIP_EYE_COLOR);

        let new_gender = prof.gender & 1;
        let new_inner = prof.innerwear.min(6);
        let new_hair = prof.hair.min(29);
        let new_face = prof.face.min(17);
        let new_eye = prof.eye_color.min(9);

        write_u8(eq + CEQUIP_GENDER, new_gender);
        write_u8(eq + CEQUIP_VOICE, prof.voice.min(19) + 1);
        write_u8(eq + CEQUIP_EYE_COLOR, new_eye);
        write_u8(eq + CEQUIP_FACE, new_inner);
        write_u8(eq + CEQUIP_MAKEUP, new_hair);
        write_u8(eq + CEQUIP_CLOTHING, new_face);
        write_u8(eq + CEQUIP_HAIR, prof.features.min(14));
        for (i, &rgba) in prof.armor_pigments.iter().enumerate() {
            set_color(eq, i as u32, &rgba as *const u32);
        }
        for (i, &rgba) in prof.char_colors.iter().enumerate() {
            set_color(eq, (5 + i) as u32, &rgba as *const u32);
        }

        if old_gender != new_gender {
            PENDING_FACE_SYNC.fetch_or(SYNC_RECREATE, Ordering::AcqRel);
        } else {
            let mut mask = SYNC_COLORS_VIS;
            if old_face != new_face {
                mask |= SYNC_FACE;
            }
            if old_hair != new_hair {
                mask |= SYNC_HAIR;
            }
            if old_inner != new_inner {
                mask |= SYNC_INNERWEAR;
            }
            if old_eye != new_eye {
                mask |= SYNC_EYE_COLOR;
            }
            PENDING_FACE_SYNC.fetch_or(mask, Ordering::AcqRel);
        }
        flush_pending_face_sync(base);
    }
}

/// Reads `<savedata>:/legend_rasta_custom.bin` into memory on the main game thread.
pub unsafe fn reload_from_save(base: u32) -> bool {
    if !forge::fs::savedata::mount() {
        PROFILE_LOADED.store(true, Ordering::Release);
        return false;
    }
    let mut path_buf = [0u8; 96];
    build_custom_save_path(&mut path_buf);
    let mut raw = [0u8; core::mem::size_of::<CustomRastaProfile>()];
    let size = core::mem::size_of::<CustomRastaProfile>();
    let loaded = if let Some(n) = unsafe { read_save_bytes(base, &path_buf, &mut raw) } {
        if n == size {
            let mut candidate: CustomRastaProfile =
                unsafe { core::ptr::read_unaligned(raw.as_ptr() as *const CustomRastaProfile) };
            if candidate.magic == CUSTOM_MAGIC && candidate.version == CUSTOM_VERSION {
                candidate.use_live_player_gear = 0;
                candidate.gender &= 1;
                candidate.voice = candidate.voice.min(19);
                candidate.eye_color = candidate.eye_color.min(9);
                candidate.innerwear = candidate.innerwear.min(6);
                candidate.face = candidate.face.min(17);
                candidate.hair = candidate.hair.min(29);
                candidate.features = candidate.features.min(14);
                unsafe { *PROFILE.0.get() = candidate };
                true
            } else {
                false
            }
        } else {
            false
        }
    } else {
        false
    };
    forge::fs::savedata::unmount();
    PROFILE_LOADED.store(true, Ordering::Release);
    loaded
}

/// Writes the current `PROFILE` to `<savedata>:/legend_rasta_custom.bin` and commits savedata.
pub unsafe fn save_profile(base: u32) -> bool {
    if !forge::fs::savedata::mount() {
        return false;
    }
    let mut p = unsafe { *PROFILE.0.get() };
    p.magic = CUSTOM_MAGIC;
    p.version = CUSTOM_VERSION;
    p.use_live_player_gear = 0;
    let bytes = unsafe {
        core::slice::from_raw_parts(
            (&p as *const CustomRastaProfile) as *const u8,
            core::mem::size_of::<CustomRastaProfile>(),
        )
    };
    let mut path_buf = [0u8; 96];
    let mut mount_cstr = [0u8; 40];
    build_custom_save_path(&mut path_buf);
    build_custom_mount_cstr(&mut mount_cstr);
    let ok = unsafe { write_save_bytes(base, &path_buf, &mount_cstr, bytes) };
    forge::fs::savedata::unmount();
    ok
}

fn build_custom_save_path(dst: &mut [u8; 96]) {
    let mount = forge::fs::savedata::mount_point();
    let mbytes = if mount.is_empty() { b"savedata" } else { mount.as_bytes() };
    let suffix = b":/legend_rasta_custom.bin\0";
    let mlen = core::cmp::min(mbytes.len(), dst.len() - suffix.len());
    dst[..mlen].copy_from_slice(&mbytes[..mlen]);
    dst[mlen..mlen + suffix.len()].copy_from_slice(suffix);
}

fn build_custom_mount_cstr(dst: &mut [u8; 40]) {
    let mount = forge::fs::savedata::mount_point();
    let mbytes = if mount.is_empty() { b"savedata" } else { mount.as_bytes() };
    let mlen = core::cmp::min(mbytes.len(), dst.len() - 1);
    dst[..mlen].copy_from_slice(&mbytes[..mlen]);
    dst[mlen] = 0;
}

unsafe fn read_save_bytes(base: u32, path_cstr: &[u8], buf: &mut [u8]) -> Option<usize> {
    let open_fn: unsafe extern "C" fn(*mut u32, *const u8, i32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_FS_OPEN_FILE) as usize) };
    let size_fn: unsafe extern "C" fn(*mut i64, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_FS_GET_FILE_SIZE) as usize) };
    let read_fn: unsafe extern "C" fn(*mut usize, u32, i64, *mut u8, usize) -> u32 =
        unsafe { core::mem::transmute((base + OFF_FS_READ_FILE) as usize) };
    let close_fn: unsafe extern "C" fn(u32) =
        unsafe { core::mem::transmute((base + OFF_FS_CLOSE_FILE) as usize) };

    let mut handle = 0u32;
    if unsafe { open_fn(&mut handle, path_cstr.as_ptr(), 1) } != 0 {
        return None;
    }
    let mut fsize = 0i64;
    let res = if unsafe { size_fn(&mut fsize, handle) } == 0 && fsize > 0 {
        let to_read = core::cmp::min(fsize as usize, buf.len());
        let mut out_read = 0usize;
        if unsafe { read_fn(&mut out_read, handle, 0, buf.as_mut_ptr(), to_read) } == 0 {
            Some(out_read)
        } else {
            None
        }
    } else {
        None
    };
    unsafe { close_fn(handle) };
    res
}

unsafe fn write_save_bytes(base: u32, path_cstr: &[u8], mount_cstr: &[u8], data: &[u8]) -> bool {
    let create_fn: unsafe extern "C" fn(*const u8, i64) -> u32 =
        unsafe { core::mem::transmute((base + OFF_FS_CREATE_FILE) as usize) };
    let open_fn: unsafe extern "C" fn(*mut u32, *const u8, i32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_FS_OPEN_FILE) as usize) };
    let set_size_fn: unsafe extern "C" fn(u32, i64) -> u32 =
        unsafe { core::mem::transmute((base + OFF_FS_SET_FILE_SIZE) as usize) };
    let write_fn: unsafe extern "C" fn(u32, i64, *const u8, usize, *const u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_FS_WRITE_FILE) as usize) };
    let close_fn: unsafe extern "C" fn(u32) =
        unsafe { core::mem::transmute((base + OFF_FS_CLOSE_FILE) as usize) };
    let commit_fn: unsafe extern "C" fn(*const u8) -> u32 =
        unsafe { core::mem::transmute((base + OFF_FS_COMMIT_SAVEDATA) as usize) };

    let mut handle = 0u32;
    if unsafe { open_fn(&mut handle, path_cstr.as_ptr(), 2) } != 0 {
        let _ = unsafe { create_fn(path_cstr.as_ptr(), data.len() as i64) };
        if unsafe { open_fn(&mut handle, path_cstr.as_ptr(), 2) } != 0 {
            return false;
        }
    }

    let _ = unsafe { set_size_fn(handle, data.len() as i64) };
    let opt = 1u32;
    let ok = unsafe { write_fn(handle, 0, data.as_ptr(), data.len(), &opt) } == 0;
    unsafe { close_fn(handle) };
    if ok {
        let _ = unsafe { commit_fn(mount_cstr.as_ptr()) };
    }
    ok
}
