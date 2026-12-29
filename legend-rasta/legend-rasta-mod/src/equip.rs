//! Weapon archive preloading, `cEquip` construction, and `sPlayer::spawnPlayer` wrapper.

use core::sync::atomic::{AtomicU32, Ordering};

use crate::config::GlobalConfig;
use crate::custom;
use crate::offsets::*;
use crate::party;
use crate::presets::RastaLoadout;

const MAX_RETAINED_ARCHIVES: usize = 64;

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

        // 5. Projectile / effect shell archives (`arc\shell\pl\com` & `arc\shell\pl\w{wt:02}`):
        //    Required by `uPlayerQuest::loadQuestResources (0x29a7e0)` so Bowgun (w04/w06),
        //    Bow (w10), Gunlance (w09), Insect Glaive (w13), Charge Blade (w14), and Hunting Horn
        //    (w12) Rastas can spawn real bullets, arrows, shells, and phial/note effects even when
        //    the human player uses a different weapon class!
        let s0 = b"arc\\shell\\pl\\com\0".as_ptr();
        if unsafe { self.request_archive(base, s0) } == ArchiveStatus::Pending {
            any_pending = true;
        }
        let s1 = fmt_shell_weapon_arc(&mut buf, wt);
        if unsafe { self.request_archive(base, s1) } == ArchiveStatus::Pending {
            any_pending = true;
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

fn fmt_shell_weapon_arc(buf: &mut [u8; 40], wt: u8) -> *const u8 {
    // "arc\shell\pl\w00\0"
    let prefix = b"arc\\shell\\pl\\w";
    let n = prefix.len();
    buf[..n].copy_from_slice(prefix);
    buf[n] = b'0' + (wt / 10);
    buf[n + 1] = b'0' + (wt % 10);
    buf[n + 2] = 0;
    buf.as_ptr()
}

/// Builds a valid `cEquip` inside `sPlayer + 0x5dc + 1376 * slot`, spawns the real `uPlayerQuest`
/// actor (preferring `0-mhgu-sdk`'s `mhgu::HunterPartyV1` when `ext_weapon_id` or `ext_style_id`
/// is set and supported, with seamless fallback to native `sPlayer::spawnPlayer`), and places it
/// in formation near the local player.
///
/// Returns `(actor_ptr, sdk_simulated, sdk_ext_controller)`.
pub unsafe fn build_and_spawn_rasta(
    base: u32,
    splayer: u32,
    local_actor: u32,
    slot: u32,
    loadout: &mut RastaLoadout,
    cfg: &GlobalConfig,
) -> (u32, bool, bool) {
    if splayer == 0 || local_actor == 0 || slot == 0 || slot >= 4 {
        return (0, false, false);
    }
    // Never overwrite an already-occupied player slot.
    if unsafe { read_u32(splayer + SPLAYER_PLAYERS_ARR + slot * 4) } != 0 {
        return (0, false, false);
    }

    let local_equip = unsafe { read_u32(local_actor + PL_EQUIP_PTR) };
    if local_equip == 0 {
        return (0, false, false);
    }

    let dest = splayer + SPLAYER_QUEST_EQUIP_ARR + CEQUIP_STRIDE * slot;

    let cequip_copy: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_COPY) as usize) };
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
    let is_rasta_wpn = (254..=255).contains(&loadout.weapon_id);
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

    // 1. Clone local player's `cEquip` as a known-valid baseline (skills/talismans/palettes/etc.),
    //    then IMMEDIATELY clear slot 0 via `item_copy(dest + 24, clean_item)` so `0-mhgu-sdk`'s
    //    `records::COPIES` table NEVER inherits the human player's SDK weapon onto `dest`!
    let mut clean_item = [0u32; 11];
    unsafe {
        item_init(clean_item.as_mut_ptr() as u32);
        cequip_copy(dest, local_equip);
        let _ = item_copy(dest + CEQUIP_ITEMS_BASE, clean_item.as_ptr() as u32);
        // Clear inherited actor back-reference so GU never aliases the local player's actor.
        write_u32(dest + CEQUIP_ACTOR_BACKREF, 0);
    }

    // 2. Apply Weapon, Armor, Appearance, Hunter Arts, and Name.
    //    Branch A: Custom Legend Rasta (`loadout.is_custom_rasta`) ALWAYS uses its own independent
    //              7-slot `cEquipItem` snapshot (or clean starter gear if never equipped yet) —
    //              NEVER copying the human player's live SDK weapon or armor!
    //    Branch B: Built-in Legend Rasta / INI preset uses signature weapon & default armor.
    let mut wt = loadout.weapon_type;
    let mut eff_ext_weapon_id = loadout.ext_weapon_id;
    let mut eff_ext_upgrade = weapon_lvl as u16;
    let mut eff_ext_jewels = [0u16; 3];
    let mut style = core::cmp::min(loadout.style, 5);
    let set_color: unsafe extern "C" fn(u32, u32, *const u32) =
        unsafe { core::mem::transmute((base + OFF_CEQUIP_SET_COLOR) as usize) };

    if loadout.is_custom_rasta {
        let prof = unsafe { custom::get_profile(base) };
        let local_ext_wid = unsafe { party::actor_loadout(base, local_actor) }
            .filter(|lo| lo.equipment >= 256)
            .map_or(0, |lo| lo.equipment);
        forge::log::prelude::error!(
            "[legend_rasta] Custom Rasta '{}' loadout source: has_snap={} prof_wt={} prof_ext_wid={} prof_ext_kind={} prof_ext_upg={} (local_ext_wid={})",
            prof.name_str(),
            prof.has_equip_snapshot,
            prof.weapon_type,
            prof.ext_weapon_id,
            prof.ext_weapon_kind,
            prof.ext_weapon_upgrade,
            local_ext_wid
        );
        unsafe {
            if prof.has_equip_snapshot != 0 {
                wt = prof.weapon_type;
                eff_ext_weapon_id = prof.ext_weapon_id;
                eff_ext_upgrade = prof.ext_weapon_upgrade;
                eff_ext_jewels = prof.ext_weapon_jewels;
                if eff_ext_weapon_id != 0 {
                    // Dynamically resolve SDK weapon class via `WPN9` / `EQM1`:
                    // - `16`=Magnet Spike, `17`=Tonfa, `18`=Accel Axe -> independent moveset/role
                    // - `0..=14` (`id >= 256`) -> extended native weapon (keeps chosen Style!)
                    let kind = party::weapon_kind_for_equipment(base, eff_ext_weapon_id)
                        .unwrap_or_else(|| prof.effective_ext_kind());
                    match kind {
                        16 => {
                            loadout.role = crate::presets::RastaRole::Magnet;
                            wt = 2;
                            loadout.ext_style_id = 0;
                            style = 0;
                        }
                        17 => {
                            loadout.role = crate::presets::RastaRole::Tonfa;
                            wt = 11;
                            loadout.ext_style_id = 0;
                            style = 0;
                        }
                        18 => {
                            loadout.role = crate::presets::RastaRole::AccelAxe;
                            wt = 0;
                            loadout.ext_style_id = 0;
                            style = 0;
                        }
                        c if c <= 14 => {
                            wt = c as u8;
                            let mut tmp = prof;
                            tmp.weapon_type = wt;
                            tmp.ext_weapon_kind = c + 1;
                            loadout.role = tmp.role_for_weapon();
                        }
                        _ => {}
                    }
                    loadout.weapon_type = wt;
                    loadout.ext_weapon_id = eff_ext_weapon_id;
                }
                write_u8(dest + CEQUIP_WEAPON_TYPE, wt);
                for slot_i in 0..7u32 {
                    let rec = dest + CEQUIP_ITEMS_BASE + CEQUIP_ITEM_STRIDE * slot_i;
                    let _ = item_copy(rec, clean_item.as_ptr() as u32);
                    // Copy ONLY the 36-byte item payload (`+0x04..+0x28`, words `1..10`) so
                    // `dest`'s live `cEquipItem` vtable (`w == 0`) & skill buffer (`w == 10`) stay intact!
                    for w in 1..10usize {
                        write_u32(rec + (w as u32) * 4, prof.items[slot_i as usize][w]);
                    }
                    set_box_idx(dest + 4, slot_i, 0xffff);
                }
                if eff_ext_weapon_id != 0 {
                    // Ensure carrier weapon slot 0 has a valid matching carrier category (`7 + wt`)
                    // so `HunterPartyV1::prepare` cleanly binds the SDK extended weapon & model.
                    let w_rec = dest + CEQUIP_ITEMS_BASE;
                    let _ = item_copy(w_rec, clean_item.as_ptr() as u32);
                    item_init(w_rec);
                    write_u16(w_rec + 4, ((wt as u16) + 7) & 0x1f);
                    write_u16(w_rec + 6, 1);
                    set_box_idx(dest + 4, 0, 0xffff);
                }
            } else {
                // Before Custom Rasta has saved its first equipment snapshot in `Custom Rasta: Equip`,
                // spawn with clean starter gear (NEVER mirroring the human player's live armor or SDK weapon!).
                wt = if prof.weapon_type <= 14 && prof.weapon_type != 5 {
                    prof.weapon_type
                } else {
                    7
                };
                eff_ext_weapon_id = 0;
                eff_ext_upgrade = 0;
                eff_ext_jewels = [0; 3];
                loadout.weapon_type = wt;
                loadout.ext_weapon_id = 0;
                write_u8(dest + CEQUIP_WEAPON_TYPE, wt);
                let w_rec = dest + CEQUIP_ITEMS_BASE;
                let _ = item_copy(w_rec, clean_item.as_ptr() as u32);
                item_init(w_rec);
                write_u16(w_rec + 4, ((wt as u16) + 7) & 0x1f);
                write_u16(w_rec + 6, 1);
                set_box_idx(dest + 4, 0, 0xffff);
                for slot_i in 1..=5u32 {
                    let rec = dest + CEQUIP_ITEMS_BASE + CEQUIP_ITEM_STRIDE * slot_i;
                    let _ = item_copy(rec, clean_item.as_ptr() as u32);
                    write_u32(rec + 4, slot_i);
                    write_u16(rec + 8, 0);
                    set_box_idx(dest + 4, slot_i, 0xffff);
                }
                let t_rec = dest + CEQUIP_ITEMS_BASE + CEQUIP_ITEM_STRIDE * 6;
                let _ = item_copy(t_rec, clean_item.as_ptr() as u32);
                set_box_idx(dest + 4, 6, 0xffff);
            }

            write_u8(dest + CEQUIP_GENDER, prof.gender & 1);
            write_u8(dest + CEQUIP_STYLE, style);
            write_u8(dest + CEQUIP_VOICE, prof.voice.min(19) + 1);     // +0x4d5 = Voice 1..20 (1-based!)
            write_u8(dest + CEQUIP_EYE_COLOR, prof.eye_color.min(9));  // +0x4d6 = Eye Color 0..9 (10 colors)
            write_u8(dest + CEQUIP_FACE, prof.innerwear.min(6));       // +0x4d7 = Innerwear 0..6 (7 types)
            write_u8(dest + CEQUIP_MAKEUP, prof.hair.min(29));         // +0x4da = Hair / part 5 (0..29)
            write_u8(dest + CEQUIP_CLOTHING, prof.face.min(17));       // +0x4db = Face / part 6 (0..17)
            write_u8(dest + CEQUIP_HAIR, prof.features.min(14));       // +0x4dc = Features/Makeup 0..14 (15 types)

            // Name
            for i in 0..32usize {
                let b = prof.name[i];
                write_u8(dest + CEQUIP_HUNTER_NAME + i as u32, b);
                write_u8(dest + CEQUIP_PROWLER_NAME + i as u32, b);
            }
            write_u8(dest + CEQUIP_HUNTER_NAME + 31, 0);
            write_u8(dest + CEQUIP_PROWLER_NAME + 31, 0);

            cequip_init(dest, 1);
            cequip_recalc(dest);
            if prof.has_equip_snapshot != 0 {
                for (i, &rgba) in prof.armor_pigments.iter().enumerate() {
                    set_color(dest, i as u32, &rgba as *const u32);
                }
            }
            for (i, &rgba) in prof.char_colors.iter().enumerate() {
                set_color(dest, (5 + i) as u32, &rgba as *const u32);
            }
        }
    } else {
        unsafe {
            item_init(clean_item.as_mut_ptr() as u32);
            write_u8(dest + CEQUIP_WEAPON_TYPE, wt);
            write_u8(dest + CEQUIP_GENDER, loadout.gender & 1);
            write_u8(dest + CEQUIP_STYLE, style);
            if let Some(body) = loadout.body_appearance {
                write_u8(dest + CEQUIP_VOICE, body.voice);
                write_u8(dest + CEQUIP_EYE_COLOR, body.eye_color);
                write_u8(dest + CEQUIP_FACE, body.innerwear);
                write_u8(dest + CEQUIP_MAKEUP, body.part5);
                write_u8(dest + CEQUIP_CLOTHING, body.part6);
                write_u8(dest + CEQUIP_HAIR, body.features);
            } else {
                write_u8(dest + CEQUIP_FACE, loadout.face);
                write_u8(dest + CEQUIP_MAKEUP, 0);
                write_u8(dest + CEQUIP_CLOTHING, 0);
                write_u8(dest + CEQUIP_HAIR, loadout.hair);
            }

            let w_rec = dest + CEQUIP_ITEMS_BASE;
            let _ = item_copy(w_rec, clean_item.as_ptr() as u32);
            item_init(w_rec);
            let w_cat = (wt as u16).wrapping_add(7) & 0x1f;
            let w_hdr = w_cat | (((weapon_lvl as u16) & 0x1f) << 5);
            write_u16(w_rec + 4, w_hdr);
            write_u16(w_rec + 6, loadout.weapon_id);
            if wt == 13 {
                let kinsect_lvl = core::cmp::min(weapon_lvl, 10);
                write_u8(w_rec + 16, 11);
                write_u8(w_rec + 17, kinsect_lvl);
                write_u8(w_rec + 18, 9);
                write_u8(w_rec + 19, 5);
                write_u8(w_rec + 20, 19);
                write_u8(w_rec + 31, 3);
            }
            set_box_idx(dest + 4, 0, 0xffff);
        }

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
                if equip_id > 0 {
                    let _ = item_copy(rec, clean_item.as_ptr() as u32);
                    item_init(rec);
                    let hdr = (cat & 0x1f) | (((armor_lvl as u16) & 0x1f) << 5);
                    write_u16(rec + 4, hdr);
                    write_u16(rec + 6, equip_id);
                    write_u16(rec + 8, 0);
                }
                set_box_idx(dest + 4, item_slot, 0xffff);
            }
            set_box_idx(dest + 4, 6, 0xffff);
        }

        unsafe {
            for i in 0..32usize {
                let b = loadout.name[i];
                write_u8(dest + CEQUIP_HUNTER_NAME + i as u32, b);
                write_u8(dest + CEQUIP_PROWLER_NAME + i as u32, b);
            }
            write_u8(dest + CEQUIP_HUNTER_NAME + 31, 0);
            write_u8(dest + CEQUIP_PROWLER_NAME + 31, 0);
        }

        unsafe {
            cequip_init(dest, 1);
            let mut stripped_any = false;
            for &(item_slot, cat, equip_id) in &armor_ids {
                if equip_id == 0 {
                    continue;
                }
                let rec = dest + CEQUIP_ITEMS_BASE + CEQUIP_ITEM_STRIDE * item_slot;
                let cur_cat = read_u16(rec + 4) & 0x1f;
                let cur_id = read_u16(rec + 6);
                if cur_cat == 0 || cur_id == 0 {
                    let _ = item_copy(rec, clean_item.as_ptr() as u32);
                    item_init(rec);
                    let hdr = (cat & 0x1f) | (((armor_lvl as u16) & 0x1f) << 5);
                    write_u16(rec + 4, hdr);
                    write_u16(rec + 6, equip_id);
                    write_u16(rec + 8, 0);
                    set_box_idx(dest + 4, item_slot, 0xffff);
                    stripped_any = true;
                }
            }
            if stripped_any {
                cequip_init(dest, 1);
            }
            cequip_recalc(dest);
            if let Some(body) = loadout.body_appearance {
                for (i, &rgba) in body.colors.iter().enumerate() {
                    set_color(dest, (5 + i) as u32, &rgba as *const u32);
                }
            }
        }
    }

    // 5b. Equip weapon- & style-matched Hunter Arts I/II/III + SP flags and mark `cEquip` VALID.
    unsafe {
        let set_art: unsafe extern "C" fn(u32, u32, u32) =
            core::mem::transmute((base + OFF_CEQUIP_SET_HUNTER_ART) as usize);
        let set_sp: unsafe extern "C" fn(u32, u32, u32) =
            core::mem::transmute((base + OFF_CEQUIP_SET_HUNTER_ART_SP) as usize);
        for k in 0..3u32 {
            set_art(dest + 4, k, loadout.hunter_arts[k as usize] as u32);
            set_sp(dest + 4, k, ((loadout.hunter_arts_sp >> k) & 1) as u32);
        }
        cequip_set_valid(dest, 1);
        let rasta_atk = read_i16(dest + CEQUIP_FINAL_ATTACK);
        forge::log::prelude::error!(
            "[legend_rasta] equip slot {} '{}': wt={} wid={} style={} ext_st={} arts={:?} sp={:#x} local_atk={} rasta_atk={}",
            slot,
            loadout.name_str(),
            wt,
            loadout.weapon_id,
            style,
            loadout.ext_style_id,
            loadout.hunter_arts,
            loadout.hunter_arts_sp,
            local_atk,
            rasta_atk
        );
    }

    // 6. Spawn the real `uPlayerQuest` actor into `sPlayer->players[slot]`!
    //    Always prefer `0-mhgu-sdk`'s `mhgu::HunterPartyV1` (`Role::Simulated`) for ALL Rastas —
    //    both extended weapons/styles (Tonfa, Magnet Spike, Accel Axe, Extreme Style `10..=15`,
    //    Hagyoku Style `50033..=50036`) AND native weapons/styles (`equipment = 0, style = 0`).
    let mut sdk_simulated = false;
    let mut sdk_ext_controller = false;
    let mut actor = 0u32;

    if eff_ext_weapon_id != 0 || loadout.ext_style_id != 0 {
        let mut sim = party::Simulation {
            equipment: eff_ext_weapon_id,
            upgrade: if eff_ext_weapon_id != 0 {
                eff_ext_upgrade
            } else {
                0
            },
            jewels: if eff_ext_weapon_id != 0 {
                eff_ext_jewels
            } else {
                [0; 3]
            },
            style: loadout.ext_style_id,
            poll: Some(crate::rasta_party_poll),
        };
        crate::set_spawning_rasta_slot(slot);
        let mut spawned = unsafe { party::prepare_and_spawn(base, slot, dest, &sim) };
        if spawned.is_err() && sim.jewels != [0; 3] {
            sim.jewels = [0; 3];
            spawned = unsafe { party::prepare_and_spawn(base, slot, dest, &sim) };
        }
        if spawned.is_err() && sim.upgrade > 0 {
            sim.upgrade = 0;
            sim.jewels = [0; 3];
            spawned = unsafe { party::prepare_and_spawn(base, slot, dest, &sim) };
        }
        crate::set_spawning_rasta_slot(0);

        match spawned {
            Ok(member) => {
                actor = member.actor;
                sdk_simulated = true;
                sdk_ext_controller = true;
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
                    "[legend_rasta] HunterPartyV1 extended skipped ({}) for ext_wid={}/style={} -> trying native HunterPartyV1 wt={}",
                    reason,
                    eff_ext_weapon_id,
                    loadout.ext_style_id,
                    wt
                );
                if loadout.ext_style_id != 0 {
                    loadout.ext_style_id = 0;
                    loadout.style_choice = crate::styles::StyleChoice::Guild;
                }
            }
        }
    }

    if actor == 0 {
        let native_sim = party::Simulation {
            equipment: 0,
            upgrade: 0,
            jewels: [0; 3],
            style: 0,
            poll: Some(crate::rasta_party_poll),
        };
        crate::set_spawning_rasta_slot(slot);
        let spawned = unsafe { party::prepare_and_spawn(base, slot, dest, &native_sim) };
        crate::set_spawning_rasta_slot(0);
        match spawned {
            Ok(member) => {
                actor = member.actor;
                sdk_simulated = true;
                forge::log::prelude::error!(
                    "[legend_rasta] spawned slot {} '{}' via HunterPartyV1 native (wt={} wid={} actor={:#x})",
                    slot,
                    loadout.name_str(),
                    loadout.weapon_type,
                    loadout.weapon_id,
                    actor
                );
            }
            Err(reason) => {
                forge::log::prelude::error!(
                    "[legend_rasta] HunterPartyV1 native unavailable ({}) -> falling back to raw spawnPlayer wt={} wid={}",
                    reason,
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
        return (0, false, false);
    }

    // 7. Place actor in formation near the local player in the same area.
    unsafe {
        place_near_local(base, actor, local_actor, slot, false, sdk_ext_controller);
        // Ensure full HP and full 150-bar stamina (900.0) on spawn.
        let max_hp = read_i16(actor + PL_MAX_HEALTH);
        let init_hp = if max_hp > 0 { max_hp } else { 150 };
        write_i16(actor + PL_HEALTH, init_hp);
        write_i16(actor + PL_RED_HEALTH, init_hp);
        write_f32(actor + PL_MAX_STAMINA, 900.0);
        write_f32(actor + PL_STAMINA, 900.0);
        write_f32(actor + PL_HUNGER_TIMER, 21600.0);
    }

    (actor, sdk_simulated, sdk_ext_controller)
}

/// Performs a clean in-place action & command-table reset (clearing stuck cliff-jump /
/// fall / area-exit-lock / command-ban / zero-cmd-table states) WITHOUT moving the actor.
pub unsafe fn reset_stuck_action_in_place(base: u32, actor: u32) {
    if actor == 0 {
        return;
    }
    unsafe {
        let px = read_f32(actor + PL_POS_X);
        let py = read_f32(actor + PL_POS_Y);
        let pz = read_f32(actor + PL_POS_Z);
        if px.is_finite() && py.is_finite() && pz.is_finite() {
            write_f32(actor + PL_PREV_POS_X, px);
            write_f32(actor + PL_PREV_POS_Y, py);
            write_f32(actor + PL_PREV_POS_Z, pz);
            write_f32(actor + PL_FLOOR_Y, py);
        }
        write_f32(actor + PL_VEL_X, 0.0);
        write_f32(actor + PL_VEL_Y, 0.0);
        write_f32(actor + PL_VEL_Z, 0.0);
        write_f32(actor + PL_ACCEL_X, 0.0);
        write_f32(actor + PL_ACCEL_Y, 0.0);
        write_f32(actor + PL_ACCEL_Z, 0.0);
        write_u32(actor + PL_ACTION_LOCK, 0);
        write_f32(actor + PL_INPUT_LOCK_TIMER, 0.0);
        // Clear all MHGU command/area-exit lockout fields verified from 0x29bd54, 0x2e9d88,
        // 0x2a7df0, 0x282dbc, 0x2ae498, and 0-mhgu-sdk's input.rs (lines 129-133)!
        write_f32(actor + PL_CMD_LOCK_TIMER, 0.0);
        write_f32(actor + PL_RESTRICT_CMD_TIMER, 0.0);
        let env = read_u32(actor + PL_ENV_FLAGS);
        write_u32(actor + PL_ENV_FLAGS, env & !0x0000_2020);
        write_u32(actor + PL_ACT_FLAGS_LO, 0);
        write_u32(actor + PL_ACT_FLAGS_HI, 0);
        write_u8(actor + PL_MOUNT_PULL_FLAG, 0);

        let wflags = read_u8(actor + PL_WEAPON_DRAWN);
        // Clear both airborne (0x40) and drawn (0x01) bits so Standing Idle (1, 0) + cmd #1000
        // stays 100% synchronized with `drawn == false` and the AI immediately resumes moving/drawing.
        write_u8(actor + PL_WEAPON_DRAWN, wflags & !(PL_AIRBORNE_BIT | 0x01));

        // Temporarily grant `isLocal = 1` strictly for `finish_weapon_state` + `change_action(1, 0)`
        // + `set_cmd(1000)` and immediately restore before returning, so both native and SDK
        // simulated actors exit frozen cliff/fall/landing actions reliably.
        let prev_flags = read_u32(actor + PL_FLAGS);
        let had_local = (prev_flags & 1) != 0;
        if !had_local {
            write_u32(actor + PL_FLAGS, prev_flags | 1);
        }
        if read_u32(actor + PL_COMMON_CMD_TBL) == 0 || read_u32(actor + PL_WEAPON_CMD_TBL) == 0 {
            let load_cmds: unsafe extern "C" fn(u32) =
                core::mem::transmute((base + OFF_LOAD_CMD_TABLES) as usize);
            load_cmds(actor);
        }
        let finish: unsafe extern "C" fn(u32) =
            core::mem::transmute((base + OFF_FINISH_WEAPON_STATE) as usize);
        finish(actor);
        let change_act: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
            core::mem::transmute((base + OFF_CHANGE_ACTION) as usize);
        let _ = change_act(actor, 1, 0, 0);
        // Re-clear action lock bits AFTER change_action/finish_weapon_state in case either re-armed one.
        write_u32(actor + PL_ACT_FLAGS_HI, read_u32(actor + PL_ACT_FLAGS_HI) & !0x0000_0400);
        write_f32(actor + PL_CMD_LOCK_TIMER, 0.0);
        let set_cmd: unsafe extern "C" fn(u32, u32, u32) =
            core::mem::transmute((base + OFF_SET_CMD_TABLE) as usize);
        set_cmd(actor, 1000, 0);
        if !had_local {
            let cur_flags = read_u32(actor + PL_FLAGS);
            write_u32(actor + PL_FLAGS, cur_flags & !1);
        }
    }
}

/// Resolves a prolonged mid-air action freeze **in place** without ever changing XZ coordinates:
/// if MHGU cached a valid solid floor (`PL_FLOOR_Y`) directly underneath `(px, pz)`, settles
/// ONLY the vertical Y coordinate onto that floor and resets the frozen airborne action.
pub unsafe fn settle_airborne_in_place(base: u32, actor: u32) {
    if actor == 0 {
        return;
    }
    unsafe {
        let px = read_f32(actor + PL_POS_X);
        let py = read_f32(actor + PL_POS_Y);
        let pz = read_f32(actor + PL_POS_Z);
        let floor_y = read_f32(actor + PL_FLOOR_Y);
        if px.is_finite()
            && py.is_finite()
            && pz.is_finite()
            && floor_y.is_finite()
            && (py - floor_y).abs() <= 700.0
        {
            let ny = floor_y + 2.0;
            write_f32(actor + PL_POS_Y, ny);
            write_f32(actor + PL_PREV_POS_Y, ny);
        }
        reset_stuck_action_in_place(base, actor);
    }
}

/// Spawns a Legend Rasta at the zone doorway (`entry_pos`) when following the local player across
/// an area boundary (e.g. Area 1 -> Area 2), with a small lateral stagger per slot and facing
/// inward toward the player so teammates enter from the zone entrance and run in naturally
/// instead of popping into existence beside the player in the middle of the map!
pub unsafe fn place_at_area_entry(
    base: u32,
    actor: u32,
    local_actor: u32,
    slot: u32,
    entry_area: u8,
    entry_pos: [f32; 3],
    entry_floor_y: f32,
    entry_yaw: u16,
) {
    let ex = entry_pos[0];
    let ey = entry_pos[1];
    let ez = entry_pos[2];
    if !ex.is_finite() || !ey.is_finite() || !ez.is_finite() {
        unsafe { place_near_local(base, actor, local_actor, slot, true, false) };
        return;
    }
    // Small lateral stagger across the doorway (never pushing backward into the exit trigger!).
    let (lat_angle, lat_radius): (u16, f32) = match slot {
        1 => (entry_yaw.wrapping_add(0x4000), 26.0), // +90 deg right
        2 => (entry_yaw.wrapping_sub(0x4000), 26.0), // -90 deg left
        _ => (entry_yaw, 18.0),                      // slightly forward into the area
    };
    let (ls, lc) = sin_cos_yaw(lat_angle);
    let nx = ex + ls * lat_radius;
    let nz = ez + lc * lat_radius;
    let floor_y = if entry_floor_y.is_finite() && (entry_floor_y - ey).abs() < 120.0 {
        entry_floor_y
    } else {
        ey
    };
    let ny = floor_y + 2.0;

    // Face toward the player's current position if they have already moved inward from the doorway.
    let lx = unsafe { read_f32(local_actor + PL_POS_X) };
    let lz = unsafe { read_f32(local_actor + PL_POS_Z) };
    let face_yaw = if lx.is_finite() && lz.is_finite() {
        let dx = lx - nx;
        let dz = lz - nz;
        if dx * dx + dz * dz > 60.0 * 60.0 {
            world_dir_to_yaw(dx, dz)
        } else {
            entry_yaw
        }
    } else {
        entry_yaw
    };

    unsafe {
        write_u8(actor + PL_AREA, entry_area);
        write_f32(actor + PL_POS_X, nx);
        write_f32(actor + PL_POS_Y, ny);
        write_f32(actor + PL_POS_Z, nz);
        write_f32(actor + PL_PREV_POS_X, nx);
        write_f32(actor + PL_PREV_POS_Y, ny);
        write_f32(actor + PL_PREV_POS_Z, nz);
        write_f32(actor + PL_VEL_X, 0.0);
        write_f32(actor + PL_VEL_Y, 0.0);
        write_f32(actor + PL_VEL_Z, 0.0);
        write_f32(actor + PL_ACCEL_X, 0.0);
        write_f32(actor + PL_ACCEL_Y, 0.0);
        write_f32(actor + PL_ACCEL_Z, 0.0);
        write_f32(actor + PL_FLOOR_Y, floor_y);
        write_u16(actor + PL_MODEL_YAW, face_yaw);
        write_u16(actor + PL_TARGET_YAW, face_yaw);
        reset_stuck_action_in_place(base, actor);
    }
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
    _sdk_simulated: bool,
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
    // Rasta 80+ units off a narrow cliff edge or into an area-exit trigger!
    let (angle_offset, radius): (u16, f32) = if reset_airborne {
        match slot {
            1 => (0x3800, 44.0), // ~+78 deg (close right flank)
            2 => (0xC800, 44.0), // ~-78 deg (close left flank)
            _ => (0x6000, 52.0), // ~+135 deg (close rear-right)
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
    let floor_y = if local_floor.is_finite() && (local_floor - ly).abs() < 120.0 {
        local_floor
    } else {
        ly
    };
    let nx = lx + s * radius;
    let ny = if reset_airborne && local_floor.is_finite() && (local_floor - ly).abs() < 85.0 {
        floor_y + 2.0
    } else {
        ly + 2.0
    };
    let nz = lz + c * radius;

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
            reset_stuck_action_in_place(base, actor);
        }
    }
}
