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

/// Queries `mhgu::HunterPartyV1` for the extended weapon kind (`16` = Magnet Spike, `17` = Tonfa,
/// `18` = Accel Axe, `0` = native or unavailable) currently wielded by `actor`.
pub unsafe fn actor_ext_weapon_kind(base: u32, actor: u32) -> u16 {
    if actor == 0 {
        return 0;
    }
    let Some(svc) = (unsafe { find_service(base) }) else {
        return 0;
    };
    let mut member = Member::default();
    if !(svc.member)(actor, &mut member) || member.actor == 0 {
        return 0;
    }
    let mut loadout = Loadout::default();
    if (svc.loadout)(&member, &mut loadout) {
        loadout.weapon
    } else {
        0
    }
}
