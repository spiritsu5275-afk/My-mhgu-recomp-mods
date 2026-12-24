//! Frontier Composite Element (复合属性) plugin for MHGU Recomp.
//!
//! Supports all 13 Monster Hunter Frontier (MHF-ZZ) composite elements using MHGU's native
//! multi-element hit pipeline (`hit + 0x48` element bitmask + `0x173944` per-component hitzone
//! pass), with Frontier-authentic dominant-component hit VFX selection and UI element name
//! display (`奏`, etc.) across Equipment Detail, Status, Compare, Smithy, and Equipment Box.
//!
//! Coexists cleanly with `cyan_sharpness.nro` and `0-mhgu-sdk` (zero overlapping hook offsets).
#![no_std]

use core::cell::UnsafeCell;

// ============================================================================
// 1. MHGU 1.4 Constants & Element Bitmask Definitions
// ============================================================================

/// Element bit flags in `hit + 0x48`, in the EXACT fixed order evaluated by MHGU's
/// `hit_main` (`0x176f30..0x17708c`) and `hit_alt` (`0x173d8c..0x173ec8`).
const ELEM_BITS: [u32; 5] = [
    0x0010, // 0: Fire    (hitzone + 0x3)
    0x0020, // 1: Water   (hitzone + 0x4)
    0x0200, // 2: Thunder (hitzone + 0x5)
    0x0040, // 3: Ice     (hitzone + 0x6)
    0x0080, // 4: Dragon  (hitzone + 0x7)
];

const ELEM_ALL_MASK: u32 = 0x0010 | 0x0020 | 0x0200 | 0x0040 | 0x0080; // 0x2F0
const ELEM_SKIP_MASK: u32 = 0x0020_8000;

/// MHGU `equip_category` values (`*(u16*)(record + 4) & 0x1f`, verified at `0x13c208`).
/// Matches `weapon_kind + 7` for all 14 native weapon classes.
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

// ============================================================================
// 2. Frontier Composite Element Recipes (All 13 MHF-ZZ Composite Elements)
// ============================================================================

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CompositeKind {
    /// 炎 (MHF id 6): 70% Fire + 70% Dragon
    Flame,
    /// 光 (MHF id 7): 70% Fire + 70% Thunder
    Light,
    /// 雷極 (MHF id 8): 70% Thunder + 70% Dragon
    Thunderpole,
    /// 天翔 (MHF id 9): 30% Fire + 100% Water + 70% Thunder
    Tenshou,
    /// 熾凍 (MHF id 10): 80% Fire + 80% Ice + 40% Dragon
    Okiko,
    /// 黒焔 (MHF id 11): 50% Fire + 150% Dragon
    BlackFlame,
    /// 奏 (MHF id 12): 100% Water + 100% Ice
    Kanade,
    /// 闇 (MHF id 13): 80% Ice + 80% Dragon
    Darkness,
    /// 紅魔 (MHF id 14): 150% Fire + 50% Dragon
    CrimsonDemon,
    /// 風 (MHF id 15): 80% Thunder + 80% Ice
    Wind,
    /// 響 (MHF id 16): 100% Water + 100% Dragon
    Sound,
    /// 灼零 (MHF id 17): 125% Fire + 125% Ice
    BurningZero,
    /// 皇鳴 (MHF id 18): 150% Thunder + 50% Dragon
    EmperorsRoar,
}

impl CompositeKind {
    /// Per-element ratios in percent: `[Fire, Water, Thunder, Ice, Dragon]`.
    const fn ratios(self) -> [u16; 5] {
        match self {
            Self::Flame => [70, 0, 0, 0, 70],
            Self::Light => [70, 0, 70, 0, 0],
            Self::Thunderpole => [0, 0, 70, 0, 70],
            Self::Tenshou => [30, 100, 70, 0, 0],
            Self::Okiko => [80, 0, 0, 80, 40],
            Self::BlackFlame => [50, 0, 0, 0, 150],
            Self::Kanade => [0, 100, 0, 100, 0],
            Self::Darkness => [0, 0, 0, 80, 80],
            Self::CrimsonDemon => [150, 0, 0, 0, 50],
            Self::Wind => [0, 0, 80, 80, 0],
            Self::Sound => [0, 100, 0, 0, 100],
            Self::BurningZero => [125, 0, 0, 125, 0],
            Self::EmperorsRoar => [0, 0, 150, 0, 50],
        }
    }

    /// Combined MHGU `hit + 0x48` bitmask for all active component elements.
    const fn mask(self) -> u32 {
        let r = self.ratios();
        let mut m = 0u32;
        if r[0] > 0 { m |= ELEM_BITS[0]; }
        if r[1] > 0 { m |= ELEM_BITS[1]; }
        if r[2] > 0 { m |= ELEM_BITS[2]; }
        if r[3] > 0 { m |= ELEM_BITS[3]; }
        if r[4] > 0 { m |= ELEM_BITS[4]; }
        m
    }

    /// Fallback VFX bit when all component hitzones are 0 (first active element).
    const fn primary_bit(self) -> u32 {
        let r = self.ratios();
        if r[0] > 0 { return ELEM_BITS[0]; }
        if r[1] > 0 { return ELEM_BITS[1]; }
        if r[2] > 0 { return ELEM_BITS[2]; }
        if r[3] > 0 { return ELEM_BITS[3]; }
        ELEM_BITS[4]
    }

    /// Null-terminated UTF-8 element display label for MHGU UI (`0x56e808`).
    const fn name_cstr(self) -> *const u8 {
        match self {
            Self::Flame => b"\xe7\x82\x8e\0".as_ptr(),               // 炎
            Self::Light => b"\xe5\x85\x89\0".as_ptr(),               // 光
            Self::Thunderpole => b"\xe9\x9b\xb7\xe6\xa5\xb5\0".as_ptr(), // 雷極
            Self::Tenshou => b"\xe5\xa4\xa9\xe7\xbf\x94\0".as_ptr(), // 天翔
            Self::Okiko => b"\xe7\x86\xbe\xe5\x87\x8d\0".as_ptr(),   // 熾凍
            Self::BlackFlame => b"\xe9\xbb\x92\xe7\x84\x94\0".as_ptr(), // 黒焔
            Self::Kanade => b"\xe5\xa5\x8f\0".as_ptr(),              // 奏
            Self::Darkness => b"\xe9\x97\x87\0".as_ptr(),            // 闇
            Self::CrimsonDemon => b"\xe7\xb4\x85\xe9\xad\x94\0".as_ptr(), // 紅魔
            Self::Wind => b"\xe9\xa2\xa8\0".as_ptr(),                // 風
            Self::Sound => b"\xe9\x9f\xbf\0".as_ptr(),               // 響
            Self::BurningZero => b"\xe7\x81\xbc\xe9\x9b\xb6\0".as_ptr(), // 灼零
            Self::EmperorsRoar => b"\xe7\x9a\x87\xe9\xb3\xb4\0".as_ptr(), // 皇鳴
        }
    }
}

// ============================================================================
// 3. Composite-Element Weapon Registry
// ============================================================================

#[derive(Clone, Copy)]
struct CompositeWeapon {
    cat: u16,
    id: u16,
    kind: CompositeKind,
}

/// Registered composite-element weapons.
/// To add more Frontier weapons later, append a `CompositeWeapon { cat, id, kind }` entry
/// and give the weapon JSON a valid base `"element"` (e.g. primary component) + `"element_value"`.
const COMPOSITE_WEAPONS: &[CompositeWeapon] = &[
    // 真寶刀・天叢雲劍 (ls_wk325.json: weapon=7 -> cat=14, id=206)
    // MHF-ZZ original: 奏 (Kanade = 100% Water + 100% Ice) 1500 -> MHGU 150.
    CompositeWeapon {
        cat: equip_cat::LS,
        id: 206,
        kind: CompositeKind::Kanade,
    },
];

#[inline]
fn lookup_weapon(cat: u16, id: u16) -> Option<CompositeKind> {
    for &w in COMPOSITE_WEAPONS {
        if w.cat == cat && w.id == id {
            return Some(w.kind);
        }
    }
    None
}

// ============================================================================
// 4. Low-Level Memory & Game Helpers
// ============================================================================

#[inline]
unsafe fn read<T: Copy>(base: u32, off: usize) -> T {
    unsafe { *((base as usize + off) as *const T) }
}

#[inline]
unsafe fn write<T: Copy>(base: u32, off: usize, val: T) {
    unsafe { *((base as usize + off) as *mut T) = val }
}

/// Inspect a `cEquipRecord` (`cat = *(u16*)(rec + 4) & 0x1f`, `id = *(u16*)(rec + 6)`).
#[inline]
unsafe fn lookup_record(record: u32) -> Option<CompositeKind> {
    if record == 0 {
        return None;
    }
    let cat = unsafe { read::<u16>(record, 4) } & 0x1f;
    let id = unsafe { read::<u16>(record, 6) };
    lookup_weapon(cat, id)
}

/// Returns true iff `actor` is a `uPlayer` (`vtable[0x1b4](actor, 0x300) == 1`, verified at `0x176c0c`).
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

/// Resolve the attacker `uPlayer`'s equipped weapon composite element from a hit object.
unsafe fn composite_for_hit(hit: u32) -> Option<CompositeKind> {
    if hit == 0 {
        return None;
    }
    // Skip early-exit / non-damage hits (verified at 0x176af4..0x176b50 & 0x173a4c..0x173aac).
    if unsafe { read::<u8>(hit, 0x3a) } == 0x42 {
        return None;
    }
    if unsafe { read::<u8>(hit, 0x6d) } != 1 {
        return None;
    }
    if unsafe { read::<u16>(hit, 0x50) } == 0 {
        return None;
    }
    let orig_mask = unsafe { read::<u32>(hit, 0x48) };
    if (orig_mask & ELEM_SKIP_MASK) != 0 || (orig_mask & ELEM_ALL_MASK) == 0 {
        return None;
    }

    // Attacker actor pointer (verified at 0x176b58..0x176b98 & 0x173ab4..0x173adc).
    let actor = if unsafe { read::<u8>(hit, 0x10) } == 0 {
        unsafe { read::<u32>(hit, 0x0c) }
    } else if unsafe { read::<u8>(hit, 0x6e) } == 0 {
        unsafe { read::<u32>(hit, 0x70) }
    } else {
        0
    };
    if !unsafe { is_player(actor) } {
        return None;
    }

    // Player equipment manager at `*(u32*)(actor + 0x13c4) + 4`, slot 0 via `0xdf814`.
    let equip_holder = unsafe { read::<u32>(actor, 0x13c4) };
    if equip_holder == 0 {
        return None;
    }
    let get_equip_slot: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0xdf814) };
    let record = unsafe { get_equip_slot(equip_holder + 4, 0) };
    unsafe { lookup_record(record) }
}

/// Set UTF-8 text on a GUI panel text part (`0x56e808(panel, group, part, cstr)`).
#[inline]
unsafe fn gui_set_text(panel: u32, group: u32, part: u32, cstr: *const u8) {
    let f: unsafe extern "C" fn(u32, u32, u32, *const u8) =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x56e808) };
    unsafe { f(panel, group, part, cstr) };
}

// ============================================================================
// 5. Active Hit State Machine (Multi-Element Damage + Dominant-Element VFX)
// ============================================================================

#[derive(Clone, Copy)]
struct ActiveHit {
    active: bool,
    hit: u32,
    orig_mask: u32,
    ratios: [u16; 5],
    next_idx: usize,
    best_bit: u32,
    best_score: u32,
}

impl ActiveHit {
    const fn empty() -> Self {
        Self {
            active: false,
            hit: 0,
            orig_mask: 0,
            ratios: [0; 5],
            next_idx: 0,
            best_bit: 0,
            best_score: 0,
        }
    }
}

struct SyncCell<T>(UnsafeCell<T>);
unsafe impl<T> Sync for SyncCell<T> {}

static ACTIVE_HIT: SyncCell<ActiveHit> = SyncCell(UnsafeCell::new(ActiveHit::empty()));

struct HitGuard {
    prev: ActiveHit,
    hit: u32,
    orig_mask: u32,
    armed: bool,
}

impl HitGuard {
    #[inline]
    unsafe fn enter(hit: u32) -> Self {
        let prev = unsafe { *ACTIVE_HIT.0.get() };
        if let Some(kind) = unsafe { composite_for_hit(hit) } {
            let orig_mask = unsafe { read::<u32>(hit, 0x48) };
            let comp_mask = (orig_mask & !ELEM_ALL_MASK) | kind.mask();
            unsafe {
                write::<u32>(hit, 0x48, comp_mask);
                *ACTIVE_HIT.0.get() = ActiveHit {
                    active: true,
                    hit,
                    orig_mask,
                    ratios: kind.ratios(),
                    next_idx: 0,
                    best_bit: kind.primary_bit(),
                    best_score: 0,
                };
            }
            Self {
                prev,
                hit,
                orig_mask,
                armed: true,
            }
        } else {
            Self {
                prev,
                hit: 0,
                orig_mask: 0,
                armed: false,
            }
        }
    }
}

impl Drop for HitGuard {
    #[inline]
    fn drop(&mut self) {
        if self.armed {
            unsafe {
                write::<u32>(self.hit, 0x48, self.orig_mask);
                *ACTIVE_HIT.0.get() = self.prev;
            }
        }
    }
}

// ============================================================================
// 6. Combat Hooks (`hit_main`, `hit_alt`, `hitzone_elem_pass`)
// ============================================================================

/// Primary melee/weapon hit resolution (`0x176ad0`, 8 integer args: `r0..r3` + 4 stack u32s).
#[forge::hook(offset = 0x176ad0)]
unsafe fn hit_main(
    a0: u32,
    hit: u32,
    a2: u32,
    a3: u32,
    a4: u32,
    a5: u32,
    a6: u32,
    a7: u32,
) {
    let _guard = unsafe { HitGuard::enter(hit) };
    original!(a0, hit, a2, a3, a4, a5, a6, a7);
}

/// Alternate hit resolution (`0x173a24`, 7 integer args: `r0..r3` + 3 stack u32s).
#[forge::hook(offset = 0x173a24)]
unsafe fn hit_alt(
    a0: u32,
    hit: u32,
    a2: u32,
    a3: u32,
    a4: u32,
    a5: u32,
    a6: u32,
) {
    let _guard = unsafe { HitGuard::enter(hit) };
    original!(a0, hit, a2, a3, a4, a5, a6);
}

/// Per-element hitzone passthrough (`0x173944`: `mov r0, r2; bx lr`).
///
/// Called by MHGU in exact fixed order (Fire -> Water -> Thunder -> Ice -> Dragon) for every
/// set bit in `hit + 0x48`. Scales each active component's hitzone by its Frontier percentage
/// (`(hz * ratio + 50) / 100`) and tracks the dominant component (`max(hz * ratio)`).
///
/// On the LAST active component of the hit, disarms the state machine (leaving the 6th post-hit
/// call at `0x177f34`/`0x174834` untouched) and updates `hit + 0x48` to ONLY `best_bit` so that
/// MHGU's subsequent `hit_vfx` (`0x1798cc`) automatically plays the dominant element's hit VFX.
#[forge::hook(offset = 0x173944)]
unsafe fn hitzone_elem_pass(mgr: u32, target: u32, hz: u32) -> u32 {
    let state = unsafe { &mut *ACTIVE_HIT.0.get() };
    if !state.active {
        return original!(mgr, target, hz);
    }

    let mut idx = state.next_idx;
    while idx < 5 && state.ratios[idx] == 0 {
        idx += 1;
    }
    if idx >= 5 {
        state.active = false;
        return original!(mgr, target, hz);
    }

    let ratio = state.ratios[idx] as u32;
    let score = hz.saturating_mul(ratio);
    let eff_hz = (score + 50) / 100;

    if score > state.best_score {
        state.best_score = score;
        state.best_bit = ELEM_BITS[idx];
    }

    state.next_idx = idx + 1;

    // Check whether another active component remains in this hit's element loop.
    let mut has_more = false;
    let mut j = state.next_idx;
    while j < 5 {
        if state.ratios[j] > 0 {
            has_more = true;
            break;
        }
        j += 1;
    }

    if !has_more {
        state.active = false;
        let vfx_mask = (state.orig_mask & !ELEM_ALL_MASK) | state.best_bit;
        unsafe { write::<u32>(state.hit, 0x48, vfx_mask) };
    }

    eff_hz
}

// ============================================================================
// 7. UI Hooks (Display Composite Element Name: `奏`, etc.)
// ============================================================================

/// Equip Detail / Status / Compare element renderer (`0x586574`).
/// `slot0_desc`: `{ group: u32 (+0), label_part: u16 (+4), name_part: u16 (+6), val_part: u16 (+8) }`.
#[forge::hook(offset = 0x586574)]
unsafe fn equip_elem_ui(
    panel: u32,
    record: u32,
    cmp_record: u32,
    slot0_desc: u32,
    slot1_desc: u32,
) {
    original!(panel, record, cmp_record, slot0_desc, slot1_desc);
    if panel == 0 || slot0_desc == 0 {
        return;
    }
    if let Some(kind) = unsafe { lookup_record(record) } {
        let group = unsafe { read::<u32>(slot0_desc, 0) };
        let name_part = unsafe { read::<u16>(slot0_desc, 6) } as u32;
        unsafe { gui_set_text(panel, group, name_part, kind.name_cstr()) };
    }
}

/// Equip Box / Smithy / Forge single-slot element renderer (`0x58801c`).
#[forge::hook(offset = 0x58801c)]
unsafe fn equip_elem_single_ui(
    panel: u32,
    record: u32,
    cmp_record: u32,
    desc: u32,
    slot: u32,
) {
    original!(panel, record, cmp_record, desc, slot);
    if panel == 0 || desc == 0 || slot != 0 {
        return;
    }
    if let Some(kind) = unsafe { lookup_record(record) } {
        let group = unsafe { read::<u32>(desc, 0) };
        let name_part = unsafe { read::<u16>(desc, 6) } as u32;
        unsafe { gui_set_text(panel, group, name_part, kind.name_cstr()) };
    }
}

// ============================================================================
// 8. Plugin Entrypoint
// ============================================================================

#[forge::entry]
fn start() {
    let base = forge::mem::text_addr();
    forge::install_hook!(base, hit_main);
    forge::install_hook!(base, hit_alt);
    forge::install_hook!(base, hitzone_elem_pass);
    forge::install_hook!(base, equip_elem_ui);
    forge::install_hook!(base, equip_elem_single_ui);
    forge::log::prelude::error!(
        "[composite_element] initialized: weapons={} (ls_wk325 id=206 -> 奏 Water 100% + Ice 100%)",
        COMPOSITE_WEAPONS.len()
    );
}
