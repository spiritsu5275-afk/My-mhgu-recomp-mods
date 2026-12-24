//! Native Quest Party HUD integration (left-side party HP bars + overhead nameplates).
//!
//! MHGU's quest HUD (`uUIQuestHud`) shares a single 4-entry `party_list` (`hud + 0x38`) for:
//! 1. Left-side party gauges (`widget[3]` -> `cUIOQuestOtherGauge`, weapon icon + name + live HP bar)
//! 2. Overhead head nameplates (`widget[8]` -> `cUIOQuestHeadName`, name floating above each hunter)
//!
//! By default, `0x66728c` populates local Palicoes BEFORE remote hunters, and `0x563c68` only
//! hides/reorders existing gauges (for multiplayer disconnects) without re-initializing rows
//! for mid-quest spawned hunters.
//!
//! These two minimal, prologue-safe hooks:
//! - Prioritize loaded Legend Rastas (`slot 1..=3`, `kind = 0`) ahead of Palicoes (`kind = 1`)
//!   in `party_list` (filling any remaining slots up to 4 with local Palicoes) and only trigger
//!   a refresh when `party_list` actually changes (zero per-frame churn or nameplate flicker).
//! - Rebind & initialize rows `1..=3` in `widget[3]` via native `cUIOQuestOtherGauge` methods
//!   (`0x633d14` / `0x633d08` / `0x633d1c`) when dirty, so all spawned Legend Rastas immediately
//!   display their weapon icon, real name (`cEquip + 0x514`), and live green HP bar on the left HUD.

use crate::offsets::*;

const PARTY_KIND_HUNTER: u32 = 0;
const PARTY_KIND_PALICO: u32 = 1;
const PARTY_EMPTY: u32 = 0xFFFF_FFFF;

#[derive(Copy, Clone, Eq, PartialEq)]
struct PartySnapshot {
    count: u32,
    slots: [u32; 4],
    kinds: [u32; 4],
}

impl PartySnapshot {
    const fn empty() -> Self {
        Self {
            count: 0,
            slots: [PARTY_EMPTY; 4],
            kinds: [PARTY_EMPTY; 4],
        }
    }

    fn push(&mut self, slot: u32, kind: u32) {
        if (self.count as usize) < 4 {
            let i = self.count as usize;
            self.slots[i] = slot;
            self.kinds[i] = kind;
            self.count += 1;
        }
    }
}

/// Builds the desired 4-entry Hunter-first party list:
/// `[Local Hunter (slot 0), Loaded Rastas (slots 1..=3), Local Palicoes (remaining slots)]`.
unsafe fn build_desired_party(base: u32) -> PartySnapshot {
    let mut snap = PartySnapshot::empty();
    let splayer = unsafe { get_splayer(base) };
    if splayer == 0 {
        return snap;
    }

    let get_player_active: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_GET_PLAYER_ACTIVE) as usize) };

    // 1. Local hunter (always entry 0).
    let local = unsafe { get_local_player(base, splayer) };
    if local != 0 {
        let local_slot = unsafe { read_u8(local + PL_SLOT_INDEX) } as u32;
        if local_slot < 4 {
            snap.push(local_slot, PARTY_KIND_HUNTER);
        }
    }

    // 2. All active & loaded non-local hunters (Legend Rastas in slots 1..=3).
    for slot in 0..4u32 {
        if snap.count >= 4 {
            break;
        }
        let actor = unsafe { get_player_active(splayer, slot) };
        if actor == 0 || actor == local {
            continue;
        }
        // Wait until models/equip are fully loaded (PL_LOAD_STATE == 3) so icon, name,
        // and overhead nameplate initialize cleanly on the very first pass.
        if unsafe { read_u32(actor + PL_LOAD_STATE) } == 3 {
            snap.push(slot, PARTY_KIND_HUNTER);
        }
    }

    // 3. Fill any remaining slots (up to 4) with local Palicoes so players who only bring
    //    1 or 2 Rastas still see their Palicoes on the HUD.
    if snap.count < 4 {
        let sotomo = unsafe { read_u32(base + OFF_OTOMO_MGR_PTR) };
        if sotomo != 0 {
            let get_otomo: unsafe extern "C" fn(u32, u32) -> u32 =
                unsafe { core::mem::transmute((base + OFF_GET_OTOMO_SLOT) as usize) };
            for slot in 0..4u32 {
                if snap.count >= 4 {
                    break;
                }
                let otomo = unsafe { get_otomo(sotomo, slot) };
                if otomo == 0 {
                    continue;
                }
                let vtbl = unsafe { read_u32(otomo) };
                if vtbl == 0 {
                    continue;
                }
                let is_local_otomo: unsafe extern "C" fn(u32) -> u32 =
                    unsafe { core::mem::transmute(read_u32(vtbl + 0x158) as usize) };
                if unsafe { is_local_otomo(otomo) } == 1 {
                    snap.push(slot, PARTY_KIND_PALICO);
                }
            }
        }
    }

    snap
}

unsafe fn read_party_list(party_list: u32) -> PartySnapshot {
    let mut snap = PartySnapshot::empty();
    let count = unsafe { read_u32(party_list + 0x24) }.min(4);
    snap.count = count;
    for i in 0..count as usize {
        snap.slots[i] = unsafe { read_u32(party_list + 0x04 + (i as u32) * 4) };
        snap.kinds[i] = unsafe { read_u32(party_list + 0x14 + (i as u32) * 4) };
    }
    snap
}

unsafe fn write_party_list(party_list: u32, snap: &PartySnapshot) {
    for i in 0..4usize {
        unsafe {
            write_u32(party_list + 0x04 + (i as u32) * 4, snap.slots[i]);
            write_u32(party_list + 0x14 + (i as u32) * 4, snap.kinds[i]);
        }
    }
    unsafe { write_u32(party_list + 0x24, snap.count) };
}

/// 1. `uUIQuestHud::updatePartyList` (`0x666324`, prologue-safe: `push/mov/add/mov`):
///    Syncs `hud + 0x38` (`party_list`) in Hunter-first order once per roster change, then
///    triggers left-side HP bar refresh (`widget[3]->dirty = 1`) and overhead nameplate
///    reset (`0x614008(widget[8])`).
#[forge::hook(offset = 0x666324)]
unsafe fn u_ui_quest_hud_update_party(hud: u32) -> u32 {
    if hud == 0 || !crate::has_active_rastas() {
        return original!(hud);
    }
    let base = forge::mem::text_addr();
    if !unsafe { is_main_thread(base) } {
        return original!(hud);
    }

    let party_list = hud + 0x38;
    let desired = unsafe { build_desired_party(base) };
    if desired.count == 0 {
        return original!(hud);
    }

    let current = unsafe { read_party_list(party_list) };
    if current == desired {
        return 0;
    }

    unsafe { write_party_list(party_list, &desired) };

    let get_child: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_UI_GET_CHILD) as usize) };

    // Mark left-side party gauge container (`widget[3]`) dirty so `0x563c68` rebinds rows 1..=3.
    let widget3 = unsafe { get_child(hud, 3) };
    if widget3 != 0 {
        unsafe { write_u8(widget3 + 0x58, 1) };
    }

    // Reset overhead head nameplate widget (`widget[8]`) so all Rastas display their real names.
    let widget8 = unsafe { get_child(hud, 8) };
    if widget8 != 0 {
        let reset_headname: unsafe extern "C" fn(u32) =
            unsafe { core::mem::transmute((base + OFF_HUD_HEADNAME_RESET) as usize) };
        unsafe { reset_headname(widget8) };
    }

    forge::log::prelude::error!(
        "[legend_rasta] synced Quest HUD party list (count={}, entries=[({},{}) ({},{}) ({},{}) ({},{})])",
        desired.count,
        desired.slots[0], desired.kinds[0],
        desired.slots[1], desired.kinds[1],
        desired.slots[2], desired.kinds[2],
        desired.slots[3], desired.kinds[3],
    );
    0
}

/// 2. `uUIOQuestOtherGaugeList::refresh` (`0x563c68`, prologue-safe: `push/sub/mov`):
///    When `dirty != 0` and Legend Rastas are active, rebinds rows `1..=3` to the updated
///    `party_list` entries and calls native `cUIOQuestOtherGauge::init` (`0x633d1c`) so each
///    Rasta displays their weapon icon, real hunter name, and live green HP bar on the left HUD.
#[forge::hook(offset = 0x563c68)]
unsafe fn u_ui_other_gauge_refresh(widget3: u32) -> u32 {
    if widget3 == 0 || !crate::has_active_rastas() || unsafe { read_u8(widget3 + 0x58) } == 0 {
        return original!(widget3);
    }
    let base = forge::mem::text_addr();
    if !unsafe { is_main_thread(base) } {
        return original!(widget3);
    }

    let get_party_list: unsafe extern "C" fn() -> u32 =
        unsafe { core::mem::transmute((base + OFF_HUD_GET_PARTY_LIST) as usize) };
    let gauge_prep: unsafe extern "C" fn() =
        unsafe { core::mem::transmute((base + OFF_HUD_GAUGE_PREP) as usize) };
    let set_row: unsafe extern "C" fn(u32, u32) =
        unsafe { core::mem::transmute((base + OFF_HUD_GAUGE_SET_ROW) as usize) };
    let set_target: unsafe extern "C" fn(u32, u32, u32) =
        unsafe { core::mem::transmute((base + OFF_HUD_GAUGE_SET_TARGET) as usize) };
    let gauge_init: unsafe extern "C" fn(u32) =
        unsafe { core::mem::transmute((base + OFF_HUD_GAUGE_INIT) as usize) };
    let gauge_hide: unsafe extern "C" fn(u32) =
        unsafe { core::mem::transmute((base + OFF_HUD_GAUGE_HIDE) as usize) };

    let party_list = unsafe { get_party_list() };
    unsafe { gauge_prep() };
    if party_list == 0 {
        return original!(widget3);
    }

    let gauges_arr = unsafe { read_u32(widget3 + 0x50) };
    if gauges_arr == 0 {
        return original!(widget3);
    }

    let count = unsafe { read_u32(party_list + 0x24) }.min(4);

    // Leave row 0 (local human hunter) untouched; rebind & activate rows 1..=3 cleanly.
    for row in 1..4u32 {
        let gauge = unsafe { read_u32(gauges_arr + row * 4) };
        if gauge == 0 {
            continue;
        }
        if row < count {
            let slot = unsafe { read_u32(party_list + 0x04 + row * 4) };
            let kind = unsafe { read_u32(party_list + 0x14 + row * 4) };
            unsafe {
                set_row(gauge, row);
                set_target(gauge, slot, kind);
                gauge_init(gauge);
            }
        } else {
            unsafe { gauge_hide(gauge) };
        }
    }

    0
}

pub fn install(base: u32) {
    forge::install_hook!(base, u_ui_quest_hud_update_party);
    forge::install_hook!(base, u_ui_other_gauge_refresh);
}
