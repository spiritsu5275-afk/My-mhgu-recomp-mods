//! Native MHXR Accel Axe VFX playback (`effect\xr_ax\particles` PEL and EFLs).
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
#![allow(dead_code)]
use mhgu_sdk::{
    character::Character,
    hunter,
    particle::{Anchor, Bank, TrackedUnits},
};

// Both files come from the same converter pass as the PEL.
include!("../target/assets/routes.rs");
const ROUTES: &[u8] = include_bytes!("../target/assets/routes.bin");
static FX: Bank = Bank::new(cr"effect\xr_ax\particles", ROUTES);
// 8 owners * 4 slots: owners 0..4 for controlled hunters (local + simulated), 4..8 for remote peers.
static UNITS: TrackedUnits<32> = TrackedUnits::new();

extern "C" fn on_unit_released(unit: u32) {
    UNITS.forget(unit);
}

pub fn bind(style_id: u32) -> bool {
    UNITS.bind(style_id, on_unit_released)
}

pub unsafe fn preload() {
    unsafe { FX.preload() };
}

/// Charge flames attach to the weapon root; action effects follow the hunter.
unsafe fn resolve_anchor(actor: u32, route: Route) -> Option<Anchor> {
    let (parent, resolved_joint) = match route {
        Route::BurnerNormal | Route::BurnerFullAccel => (unsafe { hunter::weapon_parent(actor)? }, 0),
        _ => (unsafe { Character::from_raw(actor)?.particle_parent()? }, -1),
    };
    Some(Anchor::JointPose {
        parent,
        joint: resolved_joint,
        offset: None,
    })
}

/// One-shot routes can contain many delayed generators. The fourth
/// slot of this hunter's 4-slot VFX slice belongs to one-shot action bursts.
pub unsafe fn emit(actor: u32, route: Route) {
    let owner = crate::party::slot_of(actor);
    unsafe { tracked(actor, route, 4 * owner + 3) };
}

/// Reuse a tracked slot only after releasing its previous particle.
unsafe fn tracked(actor: u32, route: Route, slot: usize) -> bool {
    let Some(anchor) = (unsafe { resolve_anchor(actor, route) }) else {
        return false;
    };
    unsafe {
        UNITS.stop_slots(slot..slot + 1);
        UNITS.emit_layers(&FX, route as usize, anchor, 1, slot) == 0
    }
}

/// Inner to outer. Retain the age of each surviving generator on slowdown.
/// Owners 0..4 are controlled hunters (local + simulated), 4..8 are remote peers.
pub unsafe fn wake(actor: u32, owner: usize, active: u8, wanted: u8) -> u8 {
    if owner >= 8 {
        return 0;
    }
    let mut live = active;
    for (layer, route) in [Route::JetCoast, Route::JetWake, Route::JetDashLoop]
        .into_iter()
        .enumerate()
    {
        let bit = 1 << layer;
        let slot = 4 * owner + layer;
        if (active ^ wanted) & bit == 0 {
            continue;
        }
        if wanted & bit == 0 {
            unsafe { UNITS.stop_slots(slot..slot + 1) };
            live &= !bit;
        } else if unsafe { tracked(actor, route, slot) } {
            live |= bit;
        }
    }
    live
}

/// Slots 0..3 within this hunter's 4-slot slice hold sustained loops; slot 3 is one-shot.
pub unsafe fn start_loop(actor: u32, route: Route, slot: usize) -> bool {
    let owner = crate::party::slot_of(actor);
    slot < 3 && unsafe { tracked(actor, route, 4 * owner + slot) }
}

pub unsafe fn start_peer(actor: u32, route: Route, peer_index: usize) {
    if peer_index < 4 {
        unsafe { tracked(actor, route, 16 + 4 * peer_index) };
    }
}

pub unsafe fn stop_peer(peer_index: usize) {
    if peer_index < 4 {
        let slot = 16 + 4 * peer_index;
        unsafe { UNITS.stop_slots(slot..slot + 4) };
    }
}

/// Stop only this controlled hunter's VFX slice (slots `4*owner .. 4*owner+4`).
pub unsafe fn stop_for(actor: u32) {
    let owner = crate::party::slot_of(actor);
    let base = 4 * owner;
    unsafe { UNITS.stop_slots(base..base + 4) };
}

/// Stop this controlled hunter's action/flash VFX (slots 0, 2, 3) while keeping slot 1
/// (dorsal charge burner flame) alive across charged attack release until natural fade-out!
pub unsafe fn stop_for_keep_slot1(actor: u32) {
    let owner = crate::party::slot_of(actor);
    let base = 4 * owner;
    unsafe {
        UNITS.stop_slots(base..base + 1);
        UNITS.stop_slots(base + 2..base + 4);
    }
}

/// Stop only this controlled hunter's dorsal charge burner (slot 1) so live particles fade out smoothly.
pub unsafe fn stop_burner(actor: u32) {
    let owner = crate::party::slot_of(actor);
    let base = 4 * owner;
    unsafe { UNITS.stop_slots(base + 1..base + 2) };
}

/// Stop a controlled VFX slice by explicit slot index (`0..4`), safe even after actor retirement.
pub unsafe fn stop_slot(owner: usize) {
    if owner < 4 {
        let base = 4 * owner;
        unsafe { UNITS.stop_slots(base..base + 4) };
    }
}

/// Stop only the local slot 0 action, including deferred emitters.
pub unsafe fn stop_local() {
    unsafe { UNITS.stop_slots(0..4) };
}

/// Release every owner when a new hunt begins.
pub unsafe fn stop_all() {
    unsafe { UNITS.stop() };
}
