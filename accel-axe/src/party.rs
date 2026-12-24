//! Lightweight client bindings for `0-mhgu-sdk`'s `mhgu::HunterPartyV1` service.
//!
//! Enables Accel Axe (`STYLE_ID = 18` / `19`) to opt into multi-hunter party simulation
//! (e.g., Legend Rasta AI companions wielding Accel Axes simultaneously with the human player)
//! while remaining 100% backward-compatible with older `0-mhgu-sdk` builds that do not yet
//! publish `mhgu::HunterPartyV1`.

use core::sync::atomic::{AtomicPtr, Ordering};
use mhgu_sdk::hunter;

pub const PLAYER_COUNT: usize = 4;

const SERVICE_NAME: &[u8] = b"mhgu::HunterPartyV1\0";
const SERVICE_MAGIC: u32 = u32::from_le_bytes(*b"HPT1");

const OFF_DTI_FIND_BY_HASH: u32 = 0x7aef68;
const OFF_CRC32_STR: u32 = 0x7cbdb4;

#[allow(dead_code)]
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Role {
    #[default]
    Remote = 0,
    Player = 1,
    Simulated = 2,
}

impl Role {
    #[inline]
    pub fn controlled(self) -> bool {
        self != Self::Remote
    }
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
    pub yaw: u16,
    pub strength: u16,
    pub has_aim: u16,
    pub aim: [f32; 3],
    pub common: [u32; 4],
    pub weapon: [u32; 4],
    pub arts: u32,
}

pub type Poll = unsafe extern "C" fn(&Member, &mut Sample);

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Simulation {
    pub equipment: u16,
    pub upgrade: u16,
    pub jewels: [u16; 3],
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

static CACHED: AtomicPtr<Service> = AtomicPtr::new(core::ptr::null_mut());

unsafe fn find_service() -> Option<&'static Service> {
    let cached = CACHED.load(Ordering::Acquire);
    if !cached.is_null() {
        return Some(unsafe { &*cached });
    }

    let base = forge::mem::text_addr();
    let crc32_fn: unsafe extern "C" fn(*const u8, i32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_CRC32_STR) as usize) };
    let find_dti_fn: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_DTI_FIND_BY_HASH) as usize) };

    let hash = unsafe { crc32_fn(SERVICE_NAME.as_ptr(), -1) } & 0x7fff_ffff;
    let dti = unsafe { find_dti_fn(hash) };
    if dti == 0 {
        return None;
    }

    let name_ptr = unsafe { *((dti + 0x04) as *const u32) };
    if name_ptr == 0 {
        return None;
    }
    for (i, &want) in SERVICE_NAME.iter().enumerate() {
        if unsafe { *((name_ptr + i as u32) as *const u8) } != want {
            return None;
        }
    }
    if unsafe { *((dti + 0x20) as *const u32) } != SERVICE_MAGIC {
        return None;
    }

    let svc = unsafe { *((dti + 0x24) as *const u32) } as *mut Service;
    if svc.is_null() {
        return None;
    }
    CACHED.store(svc, Ordering::Release);
    Some(unsafe { &*svc })
}

/// Opt this style ID into `mhgu::HunterPartyV1` simultaneous multi-hunter support.
pub unsafe fn enable_style(style_id: u32) -> bool {
    unsafe { find_service() }.is_some_and(|svc| unsafe { (svc.enable_style)(style_id) })
}

/// Resolve the live `HunterPartyV1` member record for `actor`.
pub fn member(actor: u32) -> Option<Member> {
    if actor == 0 {
        return None;
    }
    let svc = unsafe { find_service() }?;
    let mut m = Member::default();
    (svc.member)(actor, &mut m).then_some(m)
}

/// Returns the GU quest slot index (`0..4`) for `actor`.
/// Falls back to `0` on older `0-mhgu-sdk` builds where only the single local hunter runs.
#[inline]
pub fn slot_of(actor: u32) -> usize {
    if let Some(m) = member(actor) {
        return usize::from(m.slot).min(PLAYER_COUNT - 1);
    }
    // Fallback: read GU `uPlayer::mSlotIndex` (`actor + 0x2708`? No, safer to check `sPlayer`).
    if actor != 0 {
        if let Some(local) = unsafe { hunter::local() } {
            if local == actor {
                return 0;
            }
        }
    }
    0
}

/// True when `actor` is locally controlled (either the human `Role::Player` or an SDK
/// `Role::Simulated` party hunter such as a Legend Rasta).
#[inline]
pub fn is_controlled(actor: u32) -> bool {
    if actor == 0 {
        return false;
    }
    if let Some(m) = member(actor) {
        return m.role.controlled();
    }
    unsafe { hunter::local() == Some(actor) }
}

/// True ONLY for the human local player (`Role::Player`), used for camera/HUD/peer-reset ownership.
#[inline]
pub fn is_local_player(actor: u32) -> bool {
    if actor == 0 {
        return false;
    }
    if let Some(m) = member(actor) {
        return m.role == Role::Player;
    }
    unsafe { hunter::local() == Some(actor) }
}
