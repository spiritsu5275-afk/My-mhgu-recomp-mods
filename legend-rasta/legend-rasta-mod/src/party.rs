//! Zero-dependency client bindings for `0-mhgu-sdk`'s `mhgu::HunterPartyV1` service
//! (`crates/mhgu-sdk/src/hunter/party.rs` in `super-wzk/mhgu-mods`).
//!
//! Allows Legend Rasta assistant hunters to bind SDK extended weapons (such as Frontier Tonfa
//! `w17` and Magnet Spike `w16`) and party-enabled SDK styles (such as Frontier Extreme Styles)
//! on non-local quest slots (`1..=3`), receiving per-frame AI input via `Simulation::poll`
//! without acquiring the local player's native `isLocal` flag.

use core::sync::atomic::{AtomicPtr, Ordering};

use crate::offsets::{read_u32, read_u8};

pub const PLAYER_COUNT: usize = 4;

const SERVICE_NAME: &[u8] = b"mhgu::HunterPartyV1\0";
const SERVICE_MAGIC: u32 = u32::from_le_bytes(*b"HPT1");

const WPN_SERVICE_NAME: &[u8] = b"mhgu::WeaponRegistryV9\0";
const WPN_SERVICE_MAGIC: u32 = u32::from_le_bytes(*b"WPN9");

const EQM_SERVICE_NAME: &[u8] = b"mhgu::EquipmentManagerV1\0";
const EQM_SERVICE_MAGIC: u32 = u32::from_le_bytes(*b"EQM1");

// MHGU Switch 1.4 engine offsets used by `mhgu-sdk`'s `service::Endpoint::find()`.
const OFF_DTI_FIND_BY_HASH: u32 = 0x7aef68;
const OFF_CRC32_STR: u32 = 0x7cbdb4;

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Role {
    #[default]
    Remote = 0,
    Player = 1,
    Simulated = 2,
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct Member {
    pub actor: u32,
    pub generation: u32,
    pub slot: u8,
    pub role: Role,
}

#[derive(Clone, Copy, Default, Debug)]
#[repr(C)]
pub struct Loadout {
    pub weapon: u16,
    pub equipment: u16,
    pub style: u16,
    pub upgrade: u16,
}

#[repr(C)]
#[derive(Default)]
pub struct Roster {
    pub slots: [Member; PLAYER_COUNT],
    pub player: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Sample {
    pub held: u16,
    /// Absolute world yaw, in GU turns (65536 units per turn).
    pub yaw: u16,
    pub strength: u16,
    pub has_aim: u16,
    pub aim: [f32; 3],
    pub common: [u32; 4],
    pub weapon: [u32; 4],
    /// Low three bits request Hunter Arts I, II, III.
    pub arts: u32,
}

impl Sample {
    #[inline]
    pub fn aim_at(&mut self, target: [f32; 3]) {
        self.aim = target;
        self.has_aim = 1;
    }
}

pub type Poll = unsafe extern "C" fn(&Member, &mut Sample);

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Simulation {
    pub equipment: u16,
    pub upgrade: u16,
    pub jewels: [u16; 3],
    /// Zero keeps the GU style in `cEquip`, or the independent weapon's style.
    pub style: u16,
    pub poll: Option<Poll>,
}

#[repr(C)]
pub struct Service {
    pub snapshot: extern "C" fn(&mut Roster),
    pub member: extern "C" fn(u32, &mut Member) -> bool,
    pub loadout: extern "C" fn(&Member, &mut Loadout) -> bool,
    pub equipment: extern "C" fn(u32) -> u32,
    pub prepare: unsafe extern "C" fn(u32, u32, &Simulation) -> u32,
    pub cancel: extern "C" fn(u32) -> bool,
    pub enable_style: unsafe extern "C" fn(u32) -> bool,
    pub aim: extern "C" fn(&Member, &mut [f32; 3]) -> bool,
    pub style: extern "C" fn(&Member) -> u32,
    pub prepare_from: unsafe extern "C" fn(u32, &Member, &Simulation) -> u32,
    pub spawn: unsafe extern "C" fn(u32, &mut Member) -> bool,
}

static CACHED_SERVICE: AtomicPtr<Service> = AtomicPtr::new(core::ptr::null_mut());

/// Looks up `0-mhgu-sdk`'s published `mhgu::HunterPartyV1` service via MHGU's `cDTI` hash table.
/// Returns `None` gracefully if an older `0-mhgu-sdk` (without `HunterPartyV1`) is installed.
pub unsafe fn find_service(base: u32) -> Option<&'static Service> {
    let cached = CACHED_SERVICE.load(Ordering::Acquire);
    if !cached.is_null() {
        return Some(unsafe { &*cached });
    }

    let crc32_fn: unsafe extern "C" fn(*const u8, i32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_CRC32_STR) as usize) };
    let find_dti_fn: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_DTI_FIND_BY_HASH) as usize) };

    let hash = unsafe { crc32_fn(SERVICE_NAME.as_ptr(), -1) } & 0x7fff_ffff;
    let dti = unsafe { find_dti_fn(hash) };
    if dti == 0 {
        return None;
    }

    let name_ptr = unsafe { read_u32(dti + 0x04) };
    if name_ptr == 0 {
        return None;
    }
    for (i, &want) in SERVICE_NAME.iter().enumerate() {
        if unsafe { read_u8(name_ptr + i as u32) } != want {
            return None;
        }
    }
    if unsafe { read_u32(dti + 0x20) } != SERVICE_MAGIC {
        return None;
    }

    let svc_ptr = unsafe { read_u32(dti + 0x24) } as *mut Service;
    if svc_ptr.is_null() {
        return None;
    }

    CACHED_SERVICE.store(svc_ptr, Ordering::Release);
    Some(unsafe { &*svc_ptr })
}

/// Attempts to prepare & spawn a `HunterPartyV1` simulated hunter in `slot` (`1..=3`) using an
/// already-populated `cEquip` record `dest`. Returns `Ok(Member)` on success or `Err(reason)`
/// explaining why `HunterPartyV1` was skipped.
pub unsafe fn prepare_and_spawn(
    base: u32,
    slot: u32,
    dest: u32,
    sim: &Simulation,
) -> Result<Member, &'static str> {
    let Some(svc) = (unsafe { find_service(base) }) else {
        return Err("no_HunterPartyV1_service(update_0-mhgu-sdk)");
    };
    // Ensure SDK agrees this quest slot is ready and matches `dest`.
    let ready_equip = (svc.equipment)(slot);
    if ready_equip == 0 || ready_equip != dest {
        return Err("slot_equipment_mismatch");
    }
    let ticket = unsafe { (svc.prepare)(slot, dest, sim) };
    if ticket == 0 {
        return Err("prepare_rejected(style_not_party_enabled_update_1-frontier-weapons_or_4-xr-weapons)");
    }
    let mut member = Member::default();
    if unsafe { (svc.spawn)(ticket, &mut member) } && member.actor != 0 {
        Ok(member)
    } else {
        let _ = (svc.cancel)(ticket);
        Err("spawn_failed")
    }
}

/// Queries `mhgu::HunterPartyV1` for the full `Loadout` currently wielded by `actor`.
pub unsafe fn actor_loadout(base: u32, actor: u32) -> Option<Loadout> {
    if actor == 0 {
        return None;
    }
    let svc = unsafe { find_service(base) }?;
    let mut member = Member::default();
    if !(svc.member)(actor, &mut member) || member.actor == 0 {
        return None;
    }
    let mut loadout = Loadout::default();
    (svc.loadout)(&member, &mut loadout).then_some(loadout)
}

/// Queries `mhgu::HunterPartyV1` for the extended weapon kind (`16` = Magnet Spike, `17` = Tonfa,
/// `18` = Accel Axe, `0` = native or unavailable) currently wielded by `actor`.
pub unsafe fn actor_ext_weapon_kind(base: u32, actor: u32) -> u16 {
    unsafe { actor_loadout(base, actor) }.map_or(0, |l| l.weapon)
}

// ============================================================================
// `mhgu::WeaponRegistryV9` (`WPN9`) Client (Zero-Dependency ABI)
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct WeaponInstance {
    pub id: u32,
    pub equipment: u16,
    pub upgrade: u16,
}

/// Exact 20-byte C ABI of `mhgu_sdk::weapon::WeaponEquipment` (verified in `weapon/mod.rs`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WeaponEquipment {
    pub id: u16,
    pub weapon: u16,
    pub rarity: u8,
    pub elements: [u8; 2],
    pub special_skill: u8,
    pub sound_material: u8,
    pub sound_request: u16,
    pub price: u32,
    pub price_change_level: u8,
    pub limit_level: u8,
}

#[repr(C)]
pub struct WeaponService {
    pub register: usize,
    pub equipped: extern "C" fn() -> u32,
    pub grant: extern "C" fn(u16) -> u32,
    pub upgrade: extern "C" fn(u32) -> bool,
    pub instance: unsafe extern "C" fn(u32, *mut WeaponInstance) -> bool,
    pub register_equipment: usize,
    pub base: extern "C" fn(u16) -> *const WeaponEquipment,
    pub level: usize,
    pub model_path: extern "C" fn(u16, bool) -> *const u8,
    pub register_icon: usize,
}

static CACHED_WPN_SERVICE: AtomicPtr<WeaponService> = AtomicPtr::new(core::ptr::null_mut());

pub unsafe fn find_weapon_service(base: u32) -> Option<&'static WeaponService> {
    let cached = CACHED_WPN_SERVICE.load(Ordering::Acquire);
    if !cached.is_null() {
        return Some(unsafe { &*cached });
    }

    let crc32_fn: unsafe extern "C" fn(*const u8, i32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_CRC32_STR) as usize) };
    let find_dti_fn: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_DTI_FIND_BY_HASH) as usize) };

    let hash = unsafe { crc32_fn(WPN_SERVICE_NAME.as_ptr(), -1) } & 0x7fff_ffff;
    let dti = unsafe { find_dti_fn(hash) };
    if dti == 0 {
        return None;
    }

    let name_ptr = unsafe { read_u32(dti + 0x04) };
    if name_ptr == 0 {
        return None;
    }
    for (i, &want) in WPN_SERVICE_NAME.iter().enumerate() {
        if unsafe { read_u8(name_ptr + i as u32) } != want {
            return None;
        }
    }
    if unsafe { read_u32(dti + 0x20) } != WPN_SERVICE_MAGIC {
        return None;
    }

    let svc_ptr = unsafe { read_u32(dti + 0x24) } as *mut WeaponService;
    if svc_ptr.is_null() {
        return None;
    }

    CACHED_WPN_SERVICE.store(svc_ptr, Ordering::Release);
    Some(unsafe { &*svc_ptr })
}

/// Resolves an owned SDK weapon instance by its box instance ID (`id != 0`) via `WPN9`.
pub unsafe fn weapon_instance(base: u32, id: u32) -> Option<WeaponInstance> {
    if id == 0 {
        return None;
    }
    let svc = unsafe { find_weapon_service(base) }?;
    let mut out = WeaponInstance::default();
    if unsafe { (svc.instance)(id, &mut out as *mut WeaponInstance) } && out.id == id && out.equipment != 0 {
        Some(out)
    } else {
        None
    }
}

/// Queries `WPN9.base(eq_id)` for the custom weapon class ID (`16` = Magnet Spike, `17` = Tonfa,
/// `18` = Accel Axe, etc.), falling back to `EQM1.wpn_definition(eq_id)` for extended native
/// weapons (`id >= 256`, `class 0..=14`). Returns `None` if unregistered.
pub unsafe fn weapon_kind_for_equipment(base: u32, eq_id: u16) -> Option<u16> {
    if eq_id < 256 {
        return None;
    }
    if let Some(svc) = unsafe { find_weapon_service(base) } {
        let ptr = (svc.base)(eq_id);
        if !ptr.is_null() {
            let eq = unsafe { *ptr };
            if eq.weapon >= 16 {
                return Some(eq.weapon);
            }
        }
    }
    if let Some(eqm) = unsafe { find_equip_mgr_service(base) } {
        let ptr = (eqm.wpn_definition)(eq_id);
        if !ptr.is_null() {
            let eq = unsafe { *ptr };
            if eq.weapon <= 14 || eq.weapon >= 16 {
                return Some(eq.weapon);
            }
        }
    }
    None
}

// ============================================================================
// `mhgu::EquipmentManagerV1` (`EQM1`) Client (Zero-Dependency Official ABI)
// ============================================================================

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ArmorPart {
    Head = 0,
    Body = 1,
    Arm = 2,
    Waist = 3,
    Leg = 4,
}

/// Exact ABI mirror of `mhgu_sdk::equipment::EquipmentView`.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum EquipmentView {
    Weapon {
        class: u16,
        id: u16,
        model_id: u16,
        level: u16,
    },
    Armor {
        part: ArmorPart,
        series: u16,
        model_id: u16,
        level: u16,
    },
    Amulet {
        tier: u8,
    },
}

/// Prefix of `mhgu_sdk::equipment::ServiceV1` (`#[repr(C)]`) up through `record`.
#[repr(C)]
pub struct EquipMgrService {
    pub wpn_inventory: usize,
    pub wpn_native: usize,
    pub wpn_definition: extern "C" fn(u16) -> *const WeaponEquipment,
    pub wpn_target: usize,
    pub armor: usize,
    pub amulets: usize,
    pub slot: usize,
    pub record: unsafe extern "C" fn(u32, *mut EquipmentView) -> bool,
}

static CACHED_EQM_SERVICE: AtomicPtr<EquipMgrService> = AtomicPtr::new(core::ptr::null_mut());

pub unsafe fn find_equip_mgr_service(base: u32) -> Option<&'static EquipMgrService> {
    let cached = CACHED_EQM_SERVICE.load(Ordering::Acquire);
    if !cached.is_null() {
        return Some(unsafe { &*cached });
    }

    let crc32_fn: unsafe extern "C" fn(*const u8, i32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_CRC32_STR) as usize) };
    let find_dti_fn: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_DTI_FIND_BY_HASH) as usize) };

    let hash = unsafe { crc32_fn(EQM_SERVICE_NAME.as_ptr(), -1) } & 0x7fff_ffff;
    let dti = unsafe { find_dti_fn(hash) };
    if dti == 0 {
        return None;
    }

    let name_ptr = unsafe { read_u32(dti + 0x04) };
    if name_ptr == 0 {
        return None;
    }
    for (i, &want) in EQM_SERVICE_NAME.iter().enumerate() {
        if unsafe { read_u8(name_ptr + i as u32) } != want {
            return None;
        }
    }
    if unsafe { read_u32(dti + 0x20) } != EQM_SERVICE_MAGIC {
        return None;
    }

    let svc_ptr = unsafe { read_u32(dti + 0x24) } as *mut EquipMgrService;
    if svc_ptr.is_null() {
        return None;
    }

    CACHED_EQM_SERVICE.store(svc_ptr, Ordering::Release);
    Some(unsafe { &*svc_ptr })
}

/// Resolves ANY live 44-byte GU/SDK equipment box record via `0-mhgu-sdk`'s official
/// `mhgu::EquipmentManagerV1::record(rec)` API (calls `grid::projected(rec)` -> `grid.by_record(rec)`
/// internally with ZERO private struct layout assumptions!).
///
/// Returns `Some((eq_id, upgrade, class))` when `rec` resolves to a custom/extended weapon
/// (`eq_id >= 256`, either independent `class >= 16` or extended native `class 0..=14`).
pub unsafe fn resolve_record_sdk_weapon(base: u32, rec: u32) -> Option<(u16, u16, u16)> {
    if rec == 0 {
        return None;
    }
    let svc = unsafe { find_equip_mgr_service(base) }?;
    let mut view = core::mem::MaybeUninit::<EquipmentView>::uninit();
    if !unsafe { (svc.record)(rec, view.as_mut_ptr()) } {
        return None;
    }
    match unsafe { view.assume_init() } {
        EquipmentView::Weapon {
            class,
            id,
            level,
            ..
        } if id >= 256 && level >= 1 && (class <= 14 || class >= 16) => {
            // Cross-verify against the registered definition to guard against any ABI drift.
            let def_ptr = (svc.wpn_definition)(id);
            if def_ptr.is_null() {
                return None;
            }
            let def = unsafe { *def_ptr };
            if def.id != id || def.weapon != class {
                return None;
            }
            Some((id, level.saturating_sub(1), class))
        }
        _ => None,
    }
}
