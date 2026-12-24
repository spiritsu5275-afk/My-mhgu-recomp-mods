//! Weapon archive preloading, `cEquip` construction, and `sPlayer::spawnPlayer` wrapper.

use core::sync::atomic::{AtomicU32, Ordering};

use crate::config::GlobalConfig;
use crate::offsets::*;
use crate::party;
use crate::presets::RastaLoadout;

const MAX_RETAINED_ARCHIVES: usize = 32;

#[derive(Copy, Clone, Eq, PartialEq)]
pub enum ArchiveStatus {
    Pending,
    Ready,
    Failed,
}

/// Retains loaded quest weapon archives for the duration of a quest so GU never unloads them
/// while Legend Rasta actors are alive, and releases them cleanly when the quest ends.
pub struct ArchiveCache {
    ptrs: [u32; MAX_RETAINED_ARCHIVES],
    count: usize,
}

impl ArchiveCache {
    pub const fn new() -> Self {
        Self {
            ptrs: [0; MAX_RETAINED_ARCHIVES],
            count: 0,
        }
    }

    pub unsafe fn release_all(&mut self, base: u32) {
        if self.count == 0 {
            return;
        }
        let release_fn: unsafe extern "C" fn(u32) =
            unsafe { core::mem::transmute((base + OFF_RESOURCE_RELEASE) as usize) };
        for i in 0..self.count {
            let ptr = self.ptrs[i];
            if ptr != 0 {
                unsafe { release_fn(ptr) };
                self.ptrs[i] = 0;
            }
        }
        self.count = 0;
    }

    /// Requests one archive path (`arc\player\quest\...`) via `sResource` (`rArchive` DTI)
    /// and retains a reference if not already tracked in this quest.
    pub unsafe fn request_archive(&mut self, base: u32, path_cstr: *const u8) -> ArchiveStatus {
        let mgr = unsafe { read_u32(base + OFF_RESOURCE_MGR_PTR) };
        if mgr == 0 {
            return ArchiveStatus::Failed;
        }
        let vtbl = unsafe { read_u32(mgr) };
        if vtbl == 0 {
            return ArchiveStatus::Failed;
        }
        let load_fn: unsafe extern "C" fn(u32, u32, *const u8, u32) -> u32 =
            unsafe { core::mem::transmute(read_u32(vtbl + 48) as usize) };

        // mode = 1 (synchronous/high-priority quest load)
        let ptr = unsafe { load_fn(mgr, base + OFF_RARCHIVE_DTI, path_cstr, 1) };
        if ptr == 0 {
            return ArchiveStatus::Failed;
        }

        // Deduplicate retained handle; if already held in our cache, drop the extra ref.
        let mut already_held = false;
        for i in 0..self.count {
            if self.ptrs[i] == ptr {
                already_held = true;
                break;
            }
        }
        if already_held {
            let release_fn: unsafe extern "C" fn(u32) =
                unsafe { core::mem::transmute((base + OFF_RESOURCE_RELEASE) as usize) };
            unsafe { release_fn(ptr) };
        } else if self.count < MAX_RETAINED_ARCHIVES {
            self.ptrs[self.count] = ptr;
            self.count += 1;
        }

        // Check resource ready flags (`*(ptr + 80) & 0x51`): 0=Pending, 1=Ready, else=Missing
        let flags = unsafe { AtomicU32::from_ptr((ptr + 80) as *mut u32) }.load(Ordering::Acquire);
        match flags & 0x51 {
            0 => ArchiveStatus::Pending,
            1 => ArchiveStatus::Ready,
            _ => ArchiveStatus::Failed,
        }
    }

    /// Ensures all required quest archives (`com_m{style}`, `wXX`, `wXX_m`, `wXX_m{style}`)
    /// for `(weapon_type, style)` are loaded and ready.
    pub unsafe fn preload_weapon_archives(
        &mut self,
        base: u32,
        weapon_type: u8,
        style: u8,
    ) -> ArchiveStatus {
        let wt = weapon_type;
        let st = core::cmp::min(style, 5);
        let mut buf = [0u8; 40];
        let mut any_pending = false;

        // 1. arc\player\quest\com_m{style}
        let p0 = fmt_com_style(&mut buf, st);
        match unsafe { self.request_archive(base, p0) } {
            ArchiveStatus::Pending => any_pending = true,
            ArchiveStatus::Failed => return ArchiveStatus::Failed,
            ArchiveStatus::Ready => {}
        }

        // 2. arc\player\quest\w{wt:02}
        let p1 = fmt_weapon_arc(&mut buf, wt, None);
        match unsafe { self.request_archive(base, p1) } {
            ArchiveStatus::Pending => any_pending = true,
            ArchiveStatus::Failed => return ArchiveStatus::Failed,
            ArchiveStatus::Ready => {}
        }

        // 3. arc\player\quest\w{wt:02}_m
        let p2 = fmt_weapon_arc(&mut buf, wt, Some(b'm'));
        match unsafe { self.request_archive(base, p2) } {
            ArchiveStatus::Pending => any_pending = true,
            ArchiveStatus::Failed => return ArchiveStatus::Failed,
            ArchiveStatus::Ready => {}
        }

        // 4. arc\player\quest\w{wt:02}_m{style}
        let p3 = fmt_weapon_style_arc(&mut buf, wt, st);
        match unsafe { self.request_archive(base, p3) } {
            ArchiveStatus::Pending => any_pending = true,
            ArchiveStatus::Failed => return ArchiveStatus::Failed,
            ArchiveStatus::Ready => {}
        }

        if any_pending {
            ArchiveStatus::Pending
        } else {
            ArchiveStatus::Ready
        }
    }
}

fn fmt_com_style(buf: &mut [u8; 40], style: u8) -> *const u8 {
    // "arc\player\quest\com_m0\0"
    let prefix = b"arc\\player\\quest\\com_m";
    let n = prefix.len();
    buf[..n].copy_from_slice(prefix);
    buf[n] = b'0' + (style % 10);
    buf[n + 1] = 0;
    buf.as_ptr()
}

fn fmt_weapon_arc(buf: &mut [u8; 40], wt: u8, suffix: Option<u8>) -> *const u8 {
    // "arc\player\quest\w00\0" or "arc\player\quest\w00_m\0"
    let prefix = b"arc\\player\\quest\\w";
    let n = prefix.len();
    buf[..n].copy_from_slice(prefix);
    buf[n] = b'0' + (wt / 10);
    buf[n + 1] = b'0' + (wt % 10);
    if let Some(ch) = suffix {
        buf[n + 2] = b'_';
        buf[n + 3] = ch;
        buf[n + 4] = 0;
    } else {
        buf[n + 2] = 0;
    }
    buf.as_ptr()
}

fn fmt_weapon_style_arc(buf: &mut [u8; 40], wt: u8, style: u8) -> *const u8 {
    // "arc\player\quest\w00_m0\0"
    let prefix = b"arc\\player\\quest\\w";
    let n = prefix.len();
    buf[..n].copy_from_slice(prefix);
    buf[n] = b'0' + (wt / 10);
    buf[n + 1] = b'0' + (wt % 10);
    buf[n + 2] = b'_';
    buf[n + 3] = b'm';
    buf[n + 4] = b'0' + (style % 10);
    buf[n + 5] = 0;
    buf.as_ptr()
}

/// Builds a valid `cEquip` inside `sPlayer + 0x5dc + 1376 * slot`, spawns the real `uPlayerQuest`
/// actor (preferring `0-mhgu-sdk`'s `mhgu::HunterPartyV1` when `ext_weapon_id` or `ext_style_id`
/// is set and supported, with seamless fallback to native `sPlayer::spawnPlayer`), and places it
/// in formation near the local player.
///
/// Returns `(actor_ptr, sdk_simulated)`.
pub unsafe fn build_and_spawn_rasta(
    base: u32,
    splayer: u32,
    local_actor: u32,
    slot: u32,
    loadout: &RastaLoadout,
    cfg: &GlobalConfig,
) -> (u32, bool) {
    if splayer == 0 || local_actor == 0 || slot == 0 || slot >= 4 {
        return (0, false);
    }
    // Never overwrite an already-occupied player slot.
    if unsafe { read_u32(splayer + SPLAYER_PLAYERS_ARR + slot * 4) } != 0 {
        return (0, false);
    }

    let local_equip = unsafe { read_u32(local_actor + PL_EQUIP_PTR) };
    if local_equip == 0 {
        return (0, false);
    }

    let dest = splayer + SPLAYER_QUEST_EQUIP_ARR + CEQUIP_STRIDE * slot;

    let cequip_copy: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_COPY) as usize) };
    let cequip_is_incompatible: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_IS_INCOMPATIBLE) as usize) };
    let cequip_init: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_INIT) as usize) };
    let cequip_recalc: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_RECALC) as usize) };
    let cequip_set_valid: unsafe extern "C" fn(u32, u32) =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_SET_VALID) as usize) };
    let item_init: unsafe extern "C" fn(u32) =
        unsafe { core::mem::transmute((base + OFF_EQUIP_ITEM_INIT) as usize) };
    let item_copy: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_EQUIP_ITEM_COPY) as usize) };
    let set_box_idx: unsafe extern "C" fn(u32, u32, u32) =
        unsafe { core::mem::transmute((base + OFF_EQUIP_SET_BOX_IDX) as usize) };
    let spawn_player: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_SPAWN_PLAYER) as usize) };

    // Scale weapon & armor upgrade levels to match the local player's REAL progression!
    // IMPORTANT: Many G-Rank / endgame / custom weapons have only 1-3 upgrade levels (`lvl = 0..2`),
    // so reading the raw upgrade index would give Rastas Low-Rank 110 raw! Instead, for our ported
    // MHF-Z Legend Rasta weapons (`240..=253`), read the local player's actual computed attack power
    // (`cEquip + 0x33e`) and pick the tier matching ~92% of the player's true raw.
    let local_atk = unsafe { read_i16(local_equip + CEQUIP_FINAL_ATTACK) } as i32;
    let is_rasta_wpn = (252..=253).contains(&loadout.weapon_id);
    let (mut weapon_lvl, mut armor_lvl) = if cfg.auto_scale_level {
        let local_b_hdr = unsafe { read_u16(local_equip + CEQUIP_ITEMS_BASE + CEQUIP_ITEM_STRIDE + 4) };
        let al = core::cmp::min(((local_b_hdr >> 5) & 0x1f) as u8, 15);
        let wl = if is_rasta_wpn && local_atk >= 80 {
            const RASTA_ATKS: [i32; 12] = [110, 140, 170, 200, 230, 260, 290, 320, 345, 370, 395, 420];
            let target_atk = (local_atk * 92) / 100;
            let mut best_lvl = 0u8;
            let mut best_diff = i32::MAX;
            for (lvl, &atk) in RASTA_ATKS.iter().enumerate() {
                let d = (atk - target_atk).abs();
                if d <= best_diff {
                    best_diff = d;
                    best_lvl = lvl as u8;
                }
            }
            best_lvl
        } else {
            let local_w_hdr = unsafe { read_u16(local_equip + CEQUIP_ITEMS_BASE + 4) };
            let raw_wl = ((local_w_hdr >> 5) & 0x1f) as u8;
            core::cmp::min(raw_wl, 15)
        };
        (wl, al)
    } else {
        (loadout.weapon_level, loadout.armor_level)
    };
    // Ported MHF-Z Legend Rasta signature weapons have 12 levels (0..=11), armor sets have 10 (0..=9).
    if is_rasta_wpn {
        weapon_lvl = core::cmp::min(weapon_lvl, 11);
    }
    if (30001..=30017).contains(&loadout.body_id) {
        if cfg.auto_scale_level && local_atk >= 80 {
            // Map player's real progression tier (LR ~100 -> HR ~200 -> GR ~330+) cleanly onto
            // our 10-level Legend Rasta armor defense curve (200..840 total defense across 5 pcs)
            // so Gunner/cross-gender fallback pieces never stay stuck at Lv0 (200 def) in G-Rank!
            let tier = ((local_atk - 80) * 9) / 290;
            armor_lvl = tier.clamp(0, 9) as u8;
        } else {
            armor_lvl = core::cmp::min(armor_lvl, 9);
        }
    }

    // 1. Clone local player's `cEquip` as a known-valid baseline (skills/talismans/palettes/etc.).
    unsafe {
        cequip_copy(dest, local_equip);
        // Clear inherited actor back-reference so GU never aliases the local player's actor.
        write_u32(dest + CEQUIP_ACTOR_BACKREF, 0);
    }

    // 2. Apply Legend Rasta weapon, style, appearance, and identity.
    let wt = loadout.weapon_type;
    let style = core::cmp::min(loadout.style, 5);
    unsafe {
        write_u8(dest + CEQUIP_WEAPON_TYPE, wt);
        write_u8(dest + CEQUIP_GENDER, loadout.gender & 1);
        write_u8(dest + CEQUIP_STYLE, style);
        if let Some(body) = loadout.body_appearance {
            // Exact MHGU Save Slot character appearance bytes (`+0x4d5..=+0x4dc`)
            write_u8(dest + CEQUIP_VOICE, body.voice);
            write_u8(dest + CEQUIP_EYE_COLOR, body.eye_color);
            write_u8(dest + CEQUIP_FACE, body.innerwear);
            write_u8(dest + CEQUIP_MAKEUP, body.part5);
            write_u8(dest + CEQUIP_CLOTHING, body.part6);
            write_u8(dest + CEQUIP_HAIR, body.features);
        } else {
            write_u8(dest + CEQUIP_FACE, loadout.face);
            write_u8(dest + CEQUIP_MAKEUP, 0); // clear facepaint/features so face renders cleanly
            write_u8(dest + CEQUIP_CLOTHING, 0);
            write_u8(dest + CEQUIP_HAIR, loadout.hair);
        }

        // Slot 0: Weapon (category = weapon_type + 7)
        // CRITICAL: `cequip_copy(dest, local_equip)` above invoked `0-mhgu-sdk`'s `records::copy_stats`
        // (`0xe175c`), which copies the host's extended weapon provenance (e.g. Black Crown Accel Axe)
        // into `COPIES[dest + 24]`! Calling native `cEquipItem::operator=` (`0xdadf0`, hooked by
        // `0-mhgu-sdk`'s `records::replace_part`) with a fresh stack record erases that stale entry
        // so native-fallback or non-SDK Rastas NEVER inherit the host's extended weapon as a Great Sword!
        let w_rec = dest + CEQUIP_ITEMS_BASE;
        let mut clean_item = [0u32; 11];
        item_init(clean_item.as_mut_ptr() as u32);
        let _ = item_copy(w_rec, clean_item.as_ptr() as u32);
        item_init(w_rec);
        let w_cat = (wt as u16).wrapping_add(7) & 0x1f;
        let w_hdr = w_cat | (((weapon_lvl as u16) & 0x1f) << 5);
        write_u16(w_rec + 4, w_hdr);
        write_u16(w_rec + 6, loadout.weapon_id);
        if wt == 13 {
            // Initialize a real Cutting Kinsect (`cEquipItem` +0x10..+0x1f = save +12..+27) so
            // MHGU loads `arc\weapon\bug\002.arc` (Elscarad Balanced Cutting Kinsect) and Nero
            // can harvest & recall extracts at full speed.
            let kinsect_lvl = core::cmp::min(weapon_lvl, 10);
            write_u8(w_rec + 16, 11);          // kinsect_id: 11 (Balanced Cutting)
            write_u8(w_rec + 17, kinsect_lvl); // kinsect_level (scales 0..=10)
            write_u8(w_rec + 18, 9);           // power
            write_u8(w_rec + 19, 5);           // weight
            write_u8(w_rec + 20, 19);          // speed
            write_u8(w_rec + 31, 3);           // evolved cutting kinsect flag
        }
        set_box_idx(dest + 4, 0, 0xffff);
    }

    // 3. Armor pieces:
    //    - When `clone_player_armor = true` (default): keeps the player's real armor defense &
    //      skills so survivability tracks progression automatically, AND writes each Legend Rasta's
    //      signature armor ID into MHGU's native transmog/synthesis field (`cEquipItem + 8`,
    //      verified at `0xdb09c`) so they wear their distinct signature outfit!
    //    - When `clone_player_armor = false`: equips the preset/INI armor pieces directly.
    let use_clone_armor = loadout.clone_player_armor.unwrap_or(cfg.clone_player_armor);
    let armor_ids: [(u32, u16, u16); 5] = [
        (1, 1, loadout.body_id),
        (2, 2, loadout.arm_id),
        (3, 3, loadout.waist_id),
        (4, 4, loadout.leg_id),
        (5, 5, loadout.head_id),
    ];
    unsafe {
        for &(item_slot, cat, equip_id) in &armor_ids {
            let rec = dest + CEQUIP_ITEMS_BASE + CEQUIP_ITEM_STRIDE * item_slot;
            if use_clone_armor {
                // Check whether the host's cloned armor piece is empty OR incompatible with this
                // Rasta's weapon class (Blademaster <-> Gunner, e.g. Yuwel HBG / Tiala LBG /
                // Natasha Bow) or gender (Male <-> Female). Otherwise `cEquip::equipItem (0x26e964)`
                // calls `0x26ec84` and wipes the entire slot (including transmog!) leaving the
                // Rasta naked! When incompatible, equip the Rasta's universally-wearable signature
                // piece (`30001..=30017`) directly at progression-scaled defense.
                let cur_cat = read_u16(rec + 4) & 0x1f;
                let cur_id = read_u16(rec + 6);
                let incompatible = cur_cat == 0
                    || cur_id == 0
                    || cequip_is_incompatible(dest, rec) == 1;
                if incompatible && equip_id > 0 {
                    item_init(rec);
                    let hdr = (cat & 0x1f) | (((armor_lvl as u16) & 0x1f) << 5);
                    write_u16(rec + 4, hdr);
                    write_u16(rec + 6, equip_id);
                    write_u16(rec + 8, 0);
                } else if equip_id > 0 {
                    // Compatible host piece: preserve host defense/skills & apply Rasta transmog.
                    write_u16(rec + 8, equip_id);
                }
            } else if equip_id > 0 {
                item_init(rec);
                let hdr = (cat & 0x1f) | (((armor_lvl as u16) & 0x1f) << 5);
                write_u16(rec + 4, hdr);
                write_u16(rec + 6, equip_id);
                write_u16(rec + 8, 0); // clear transmog so real piece model renders
            }
            // Detach all slots from the local player's equipment box.
            set_box_idx(dest + 4, item_slot, 0xffff);
        }
        set_box_idx(dest + 4, 6, 0xffff);
    }

    // 4. Write hunter name into BOTH Hunter (+0x514, used by left HUD & overhead nameplates)
    //    and Prowler (+0x534) UTF-8 name buffers so the Rasta's real name appears everywhere.
    unsafe {
        for i in 0..32usize {
            let b = loadout.name[i];
            write_u8(dest + CEQUIP_HUNTER_NAME + i as u32, b);
            write_u8(dest + CEQUIP_PROWLER_NAME + i as u32, b);
        }
        write_u8(dest + CEQUIP_HUNTER_NAME + 31, 0);
        write_u8(dest + CEQUIP_PROWLER_NAME + 31, 0);
    }

    // 5. Recalculate derived stats/skills/models and mark remote quest equipment slot VALID (bit 3).
    unsafe {
        cequip_init(dest, 1);
        cequip_recalc(dest);
        if let Some(body) = loadout.body_appearance {
            let set_color: unsafe extern "C" fn(u32, u32, *const u32) =
                core::mem::transmute((base + OFF_CEQUIP_SET_COLOR) as usize);
            for (i, &rgba) in body.colors.iter().enumerate() {
                set_color(dest, (5 + i) as u32, &rgba as *const u32);
            }
        }
        cequip_set_valid(dest, 1);
        let rasta_atk = read_i16(dest + CEQUIP_FINAL_ATTACK);
        forge::log::prelude::error!(
            "[legend_rasta] equip slot {} '{}': wid={} wlvl={} local_atk={} rasta_atk={}",
            slot,
            loadout.name_str(),
            loadout.weapon_id,
            weapon_lvl,
            local_atk,
            rasta_atk
        );
    }

    // 6. Spawn the real `uPlayerQuest` actor into `sPlayer->players[slot]`!
    //    If this loadout requests an SDK extended weapon (e.g. Leila Tonfa `30013`, Graham Magnet
    //    Spike `30014`) or party-enabled SDK style, attempt `mhgu::HunterPartyV1` first so the
    //    Rasta uses the real Frontier moveset & style controller while keeping its Legend Rasta
    //    weapon & armor appearance! Automatically falls back to native `spawnPlayer` if
    //    `HunterPartyV1` or `1-frontier-weapons` is not installed.
    let mut sdk_simulated = false;
    let mut actor = 0u32;

    if loadout.ext_weapon_id != 0 || loadout.ext_style_id != 0 {
        let mut sim = party::Simulation {
            equipment: loadout.ext_weapon_id,
            upgrade: weapon_lvl as u16,
            jewels: [0; 3],
            style: loadout.ext_style_id,
            poll: Some(crate::rasta_party_poll),
        };
        crate::set_spawning_rasta_slot(slot);
        let mut spawned = unsafe { party::prepare_and_spawn(base, slot, dest, &sim) };
        if spawned.is_err() && sim.upgrade > 0 && !(30013..=30015).contains(&sim.equipment) {
            // Custom INI extended weapon may have fewer upgrade tiers; retry at level 0.
            sim.upgrade = 0;
            spawned = unsafe { party::prepare_and_spawn(base, slot, dest, &sim) };
        }
        crate::set_spawning_rasta_slot(0);

        match spawned {
            Ok(member) => {
                actor = member.actor;
                sdk_simulated = true;
                forge::log::prelude::error!(
                    "[legend_rasta] spawned slot {} '{}' via HunterPartyV1 (ext_wid={} lvl={} ext_style={} actor={:#x})",
                    slot,
                    loadout.name_str(),
                    sim.equipment,
                    sim.upgrade,
                    sim.style,
                    actor
                );
            }
            Err(reason) => {
                forge::log::prelude::error!(
                    "[legend_rasta] HunterPartyV1 skipped ({}) for ext_wid={}/style={} -> falling back to native wt={} wid={}",
                    reason,
                    loadout.ext_weapon_id,
                    loadout.ext_style_id,
                    loadout.weapon_type,
                    loadout.weapon_id
                );
            }
        }
    }

    if actor == 0 {
        crate::set_spawning_rasta_slot(slot);
        actor = unsafe { spawn_player(splayer, slot, 0, dest) };
        crate::set_spawning_rasta_slot(0);
    }

    if actor == 0 {
        return (0, false);
    }

    // 7. Place actor in formation near the local player in the same area.
    unsafe {
        place_near_local(base, actor, local_actor, slot, false, sdk_simulated);
        // Ensure full HP on spawn.
        let max_hp = read_i16(actor + PL_MAX_HEALTH);
        let init_hp = if max_hp > 0 { max_hp } else { 150 };
        write_i16(actor + PL_HEALTH, init_hp);
        write_i16(actor + PL_RED_HEALTH, init_hp);
    }

    (actor, sdk_simulated)
}

/// Warps a Legend Rasta actor into a clean staggered formation on solid ground next to the local
/// player, resetting sweep history (`+0x1000`), velocity/acceleration (`+0x1010/+0x1020`), cached
/// floor height (`+0x10f0`), and (when `reset_airborne` is true) any stuck airborne/falling action
/// so cliff-drop maps like Ingle Isle never leave a Rasta struggling in mid-air.
pub unsafe fn place_near_local(
    base: u32,
    actor: u32,
    local_actor: u32,
    slot: u32,
    reset_airborne: bool,
    sdk_simulated: bool,
) {
    let lx = unsafe { read_f32(local_actor + PL_POS_X) };
    let ly = unsafe { read_f32(local_actor + PL_POS_Y) };
    let lz = unsafe { read_f32(local_actor + PL_POS_Z) };
    if !lx.is_finite() || !ly.is_finite() || !lz.is_finite() {
        return;
    }
    let local_floor = unsafe { read_f32(local_actor + PL_FLOOR_Y) };
    let lyaw = unsafe { read_u16(local_actor + PL_MODEL_YAW) };
    let larea = unsafe { read_u8(local_actor + PL_AREA) };

    // Tight flanking formation close to the local player so rescues & area-follow never drop a
    // Rasta 140+ units behind the player straight into an area-exit trigger or off a cliff edge!
    let (angle_offset, radius): (u16, f32) = if reset_airborne {
        match slot {
            1 => (0x3800, 68.0), // ~+78 deg (right flank)
            2 => (0xC800, 68.0), // ~-78 deg (left flank)
            _ => (0x5800, 82.0), // ~+124 deg (close rear-right)
        }
    } else {
        match slot {
            1 => (0x4C00, 95.0),  // ~+107 deg (back-right)
            2 => (0xB400, 95.0),  // ~-107 deg (back-left)
            _ => (0x8000, 110.0), // 180 deg center-rear
        }
    };
    let form_yaw = lyaw.wrapping_add(angle_offset);
    let (s, c) = sin_cos_yaw(form_yaw);
    let nx = lx + s * radius;
    let ny = ly + 2.0;
    let nz = lz + c * radius;
    let floor_y = if local_floor.is_finite() && (local_floor - ly).abs() < 120.0 {
        local_floor
    } else {
        ly
    };

    unsafe {
        write_u8(actor + PL_AREA, larea);
        write_f32(actor + PL_POS_X, nx);
        write_f32(actor + PL_POS_Y, ny);
        write_f32(actor + PL_POS_Z, nz);
        // Sync GU's collision sweep origin (`+0x1000`) so warping across elevation doesn't drag
        // the actor through cliff collision or re-trigger mid-air falling states.
        write_f32(actor + PL_PREV_POS_X, nx);
        write_f32(actor + PL_PREV_POS_Y, ny);
        write_f32(actor + PL_PREV_POS_Z, nz);
        // Zero velocity & acceleration.
        write_f32(actor + PL_VEL_X, 0.0);
        write_f32(actor + PL_VEL_Y, 0.0);
        write_f32(actor + PL_VEL_Z, 0.0);
        write_f32(actor + PL_ACCEL_X, 0.0);
        write_f32(actor + PL_ACCEL_Y, 0.0);
        write_f32(actor + PL_ACCEL_Z, 0.0);
        write_f32(actor + PL_FLOOR_Y, floor_y);
        write_u16(actor + PL_MODEL_YAW, lyaw);
        write_u16(actor + PL_TARGET_YAW, lyaw);

        if reset_airborne {
            let wflags = read_u8(actor + PL_WEAPON_DRAWN);
            let was_airborne = (wflags & PL_AIRBORNE_BIT) != 0;
            let grp = read_u16(actor + PL_ACTION_GROUP);
            write_u8(actor + PL_WEAPON_DRAWN, wflags & !PL_AIRBORNE_BIT);
            if was_airborne || grp != 1 {
                // Non-SDK Rastas need temporary `isLocal = 1` so `set_cmd(1000)` is honored
                // when `place_near_local` runs inside `think()` before `ActiveAi` sets bit 0.
                // `HunterPartyV1` simulated actors NEVER acquire `PL_FLAGS |= 1`.
                let prev_flags = read_u32(actor + PL_FLAGS);
                let need_temp_local = !sdk_simulated && (prev_flags & 1) == 0;
                if need_temp_local {
                    write_u32(actor + PL_FLAGS, prev_flags | 1);
                }
                let finish: unsafe extern "C" fn(u32) =
                    core::mem::transmute((base + OFF_FINISH_WEAPON_STATE) as usize);
                finish(actor);
                let set_cmd: unsafe extern "C" fn(u32, u32, u32) =
                    core::mem::transmute((base + OFF_SET_CMD_TABLE) as usize);
                set_cmd(actor, 1000, 0);
                if need_temp_local {
                    let cur_flags = read_u32(actor + PL_FLAGS);
                    write_u32(actor + PL_FLAGS, cur_flags & !1);
                }
            }
        }
    }
}
