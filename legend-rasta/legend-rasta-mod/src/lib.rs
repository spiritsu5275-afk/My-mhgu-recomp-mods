//! MHF-Z Legend Rasta (传奇赖狩人) Assistant Hunter Plugin for MHGU-Recomp.
//!
//! Spawns up to 3 real `uPlayerQuest` assistant hunters (default: Flora / Edward / Frau)
//! into empty quest slots `1..=3` during solo quests, driven by a 6-state MHF-Z-style AI
//! through MHGU's native action/combat/hitbox engine via Scoped `isLocal` + Virtual Gamepad
//! (`sPad`) injection.
//!
//! All slots are backed by a generic `RastaLoadout` + `legend_rasta.ini` configuration so
//! built-in Legend Rasta presets can be customized or replaced with main-game hunters later
//! without modifying plugin code.

#![no_std]

/// Compile-time UI & preset display language toggle (`false` = Simplified Chinese, `true` = English).
pub const LANG_EN: bool = false;

/// Embedded immutable author watermark retained in `.rodata` for anti-theft verification.
#[used]
static AUTHOR_WATERMARK: [u8; 64] = *b"MHGU-Recomp Legend Rasta Mod | Original Author: zeph | AntiTheft";

/// Secondary XOR-0x5A obfuscated watermark (`"author=zeph;mod=z-legend-rasta"`).
#[used]
static AUTHOR_WATERMARK_OBF: [u8; 30] = [
    b'a' ^ 0x5A, b'u' ^ 0x5A, b't' ^ 0x5A, b'h' ^ 0x5A, b'o' ^ 0x5A, b'r' ^ 0x5A,
    b'=' ^ 0x5A, b'z' ^ 0x5A, b'e' ^ 0x5A, b'p' ^ 0x5A, b'h' ^ 0x5A, b';' ^ 0x5A,
    b'm' ^ 0x5A, b'o' ^ 0x5A, b'd' ^ 0x5A, b'=' ^ 0x5A, b'z' ^ 0x5A, b'-' ^ 0x5A,
    b'l' ^ 0x5A, b'e' ^ 0x5A, b'g' ^ 0x5A, b'e' ^ 0x5A, b'n' ^ 0x5A, b'd' ^ 0x5A,
    b'-' ^ 0x5A, b'r' ^ 0x5A, b'a' ^ 0x5A, b's' ^ 0x5A, b't' ^ 0x5A, b'a' ^ 0x5A,
];

mod ai;
mod box_menu;
mod config;
mod equip;
mod hud;
mod offsets;
mod party;
mod presets;

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

use ai::{EngagementTracker, RastaSlotBrain, VirtualPad};
use config::{GlobalConfig, MAX_RASTA_SLOTS};
use equip::{ArchiveCache, ArchiveStatus};
use offsets::*;

/// Simple single-threaded (main game thread only) global state cell.
struct SyncCell<T>(UnsafeCell<T>);
unsafe impl<T> Sync for SyncCell<T> {}

impl<T> SyncCell<T> {
    const fn new(val: T) -> Self {
        Self(UnsafeCell::new(val))
    }

    #[inline(always)]
    unsafe fn get_mut(&self) -> &mut T {
        unsafe { &mut *self.0.get() }
    }
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum SpawnPhase {
    Idle,
    WaitingDelay,
    Preloading,
    Spawning,
    Done,
}

struct RastaManager {
    quest_local_actor: u32,
    quest_frames: f32,
    preload_frames: f32,
    spawn_stagger_frames: f32,
    party_heal_lockout: f32,
    next_spawn_idx: usize,
    spawn_phase: SpawnPhase,
    cfg: GlobalConfig,
    cfg_from_file: bool,
    archives: ArchiveCache,
    engagement: EngagementTracker,
    brains: [RastaSlotBrain; MAX_RASTA_SLOTS],
}

impl RastaManager {
    const fn new() -> Self {
        Self {
            quest_local_actor: 0,
            quest_frames: 0.0,
            preload_frames: 0.0,
            spawn_stagger_frames: 0.0,
            party_heal_lockout: 0.0,
            next_spawn_idx: 0,
            spawn_phase: SpawnPhase::Idle,
            cfg: GlobalConfig::default_config(),
            cfg_from_file: false,
            archives: ArchiveCache::new(),
            engagement: EngagementTracker::new(),
            brains: [
                RastaSlotBrain::empty(1),
                RastaSlotBrain::empty(2),
                RastaSlotBrain::empty(3),
            ],
        }
    }

    fn find_brain_index(&self, actor: u32) -> Option<usize> {
        if actor == 0 {
            return None;
        }
        for i in 0..MAX_RASTA_SLOTS {
            if self.brains[i].actor == actor {
                return Some(i);
            }
        }
        None
    }

    fn sync_no_aggro_mask(&self) {
        if self.cfg.draw_aggro {
            RASTA_NO_AGGRO_MASK.store(0, Ordering::Relaxed);
            return;
        }
        let mut mask = 0u8;
        for i in 0..MAX_RASTA_SLOTS {
            if self.brains[i].actor != 0 {
                mask |= 1u8 << (i + 1);
            }
        }
        RASTA_NO_AGGRO_MASK.store(mask, Ordering::Relaxed);
    }

    unsafe fn reset_quest(&mut self, base: u32) {
        self.quest_local_actor = 0;
        self.quest_frames = 0.0;
        self.preload_frames = 0.0;
        self.spawn_stagger_frames = 0.0;
        self.party_heal_lockout = 0.0;
        self.next_spawn_idx = 0;
        self.spawn_phase = SpawnPhase::Idle;
        for b in &mut self.brains {
            b.clear();
        }
        self.engagement.reset();
        HAS_ACTIVE_RASTAS.store(false, Ordering::Relaxed);
        RASTA_NO_AGGRO_MASK.store(0, Ordering::Relaxed);
        RASTA_BLOCKED_TRANSITION_MASK.store(0, Ordering::Relaxed);
        LOCAL_QUEST_ACTOR.store(0, Ordering::Relaxed);
        unsafe { self.archives.release_all(base) };
        LOGGED_FIRST_POLL.store(false, Ordering::Relaxed);
        LOGGED_FIRST_MOVE.store(false, Ordering::Relaxed);
        LOGGED_MOVE_VERIFY.store(false, Ordering::Relaxed);
        LOGGED_COMBAT_MASK.store(0, Ordering::Relaxed);
        LOGGED_CMD_READY.store(false, Ordering::Relaxed);
        LOGGED_BOWGUN_READY.store(false, Ordering::Relaxed);
    }

    unsafe fn on_local_player_tick(&mut self, base: u32, splayer: u32, local_actor: u32) {
        // Detect transition into a brand-new quest actor.
        if self.quest_local_actor != local_actor {
            unsafe { self.reset_quest(base) };
            let (cfg, from_file) = unsafe { config::load_config(base) };
            self.cfg = cfg;
            self.cfg_from_file = from_file;
            self.quest_local_actor = local_actor;
            LOCAL_QUEST_ACTOR.store(local_actor, Ordering::Relaxed);
            HAD_RASTAS_THIS_QUEST.store(false, Ordering::Relaxed);
            self.quest_frames = 0.0;
            self.preload_frames = 0.0;
            self.spawn_stagger_frames = 0.0;
            self.next_spawn_idx = 0;

            if !self.cfg.enabled || self.cfg.count == 0 {
                self.spawn_phase = SpawnPhase::Done;
                forge::log::prelude::error!(
                    "[legend_rasta] disabled by config (enabled={} count={} ini={})",
                    self.cfg.enabled,
                    self.cfg.count,
                    self.cfg_from_file
                );
                return;
            }

            if unsafe { is_multiplayer_session(splayer, local_actor) } {
                self.spawn_phase = SpawnPhase::Done;
                let my_slot = unsafe { read_u8(local_actor + PL_SLOT_INDEX) };
                let p1 = unsafe { read_u32(splayer + SPLAYER_PLAYERS_ARR + 4) };
                let p2 = unsafe { read_u32(splayer + SPLAYER_PLAYERS_ARR + 8) };
                let p3 = unsafe { read_u32(splayer + SPLAYER_PLAYERS_ARR + 12) };
                forge::log::prelude::error!(
                    "[legend_rasta] multiplayer session detected (my_slot={} p1={:#x} p2={:#x} p3={:#x}) -> skipping",
                    my_slot, p1, p2, p3
                );
                return;
            }

            self.spawn_phase = SpawnPhase::WaitingDelay;
            forge::log::prelude::error!(
                "[legend_rasta] solo quest started (local={:#x}, ini={}, count={}, draw_aggro={}, auto_lvl={})",
                local_actor,
                self.cfg_from_file,
                self.cfg.count,
                self.cfg.draw_aggro,
                self.cfg.auto_scale_level
            );
            return;
        }

        // Abort only during WaitingDelay/Preloading if another human joined before we started spawning.
        if matches!(self.spawn_phase, SpawnPhase::WaitingDelay | SpawnPhase::Preloading)
            && unsafe { is_multiplayer_session(splayer, local_actor) }
        {
            self.spawn_phase = SpawnPhase::Done;
            forge::log::prelude::error!(
                "[legend_rasta] another hunter occupied slot 1..3 before spawn -> skipping Legend Rasta spawn"
            );
            return;
        }

        let mut dt = unsafe { read_f32(local_actor + PL_DELTA_FRAMES) };
        if !dt.is_finite() || dt <= 0.0 || dt > 4.0 {
            dt = 1.0;
        }
        self.quest_frames += dt;
        if self.party_heal_lockout > 0.0 {
            self.party_heal_lockout = (self.party_heal_lockout - dt).max(0.0);
        }
        unsafe { self.engagement.update(base, local_actor, dt) };

        match self.spawn_phase {
            SpawnPhase::WaitingDelay => {
                if self.quest_frames >= self.cfg.spawn_delay_frames {
                    self.spawn_phase = SpawnPhase::Preloading;
                    self.preload_frames = 0.0;
                }
            }
            SpawnPhase::Preloading => {
                self.preload_frames += dt;
                let mut all_ready = true;
                let count = core::cmp::min(self.cfg.count, MAX_RASTA_SLOTS);
                for i in 0..count {
                    let lo = &self.cfg.slots[i];
                    if !lo.enabled {
                        continue;
                    }
                    match unsafe {
                        self.archives
                            .preload_weapon_archives(base, lo.weapon_type, lo.style)
                    } {
                        ArchiveStatus::Pending => {
                            all_ready = false;
                        }
                        ArchiveStatus::Ready => {}
                        ArchiveStatus::Failed => {
                            forge::log::prelude::error!(
                                "[legend_rasta] archive preload failed for slot {} ({} wt={} style={})",
                                i + 1,
                                lo.name_str(),
                                lo.weapon_type,
                                lo.style
                            );
                        }
                    }
                }

                // Proceed once archives are ready (or after 12s timeout fallback).
                if all_ready || self.preload_frames >= 360.0 {
                    self.spawn_phase = SpawnPhase::Spawning;
                    self.next_spawn_idx = 0;
                    self.spawn_stagger_frames = 0.0;
                }
            }
            SpawnPhase::Spawning => {
                self.spawn_stagger_frames += dt;
                // Spawn 1 Rasta every 6 frames (~0.2s) to avoid frame hitching.
                if self.spawn_stagger_frames < 6.0 {
                    return;
                }
                self.spawn_stagger_frames = 0.0;

                let count = core::cmp::min(self.cfg.count, MAX_RASTA_SLOTS);
                while self.next_spawn_idx < count {
                    let idx = self.next_spawn_idx;
                    self.next_spawn_idx += 1;

                    let lo = self.cfg.slots[idx];
                    if !lo.enabled {
                        continue;
                    }
                    let slot = (idx as u32) + 1;
                    let (actor, sdk_simulated, sdk_ext_controller) = unsafe {
                        equip::build_and_spawn_rasta(
                            base,
                            splayer,
                            local_actor,
                            slot,
                            &lo,
                            &self.cfg,
                        )
                    };
                    if actor != 0 {
                        self.brains[idx].bind(actor, lo, sdk_simulated, sdk_ext_controller);
                        HAS_ACTIVE_RASTAS.store(true, Ordering::Relaxed);
                        HAD_RASTAS_THIS_QUEST.store(true, Ordering::Relaxed);
                        self.sync_no_aggro_mask();
                        forge::log::prelude::error!(
                            "[legend_rasta] spawned slot {} '{}' (wt={} wid={} ext_wid={} style={} sdk_sim={} sdk_ext={} actor={:#x})",
                            slot,
                            lo.name_str(),
                            lo.weapon_type,
                            lo.weapon_id,
                            lo.ext_weapon_id,
                            lo.style,
                            sdk_simulated,
                            sdk_ext_controller,
                            actor
                        );
                    } else {
                        forge::log::prelude::error!(
                            "[legend_rasta] failed to spawn slot {} '{}' (wt={} wid={})",
                            slot,
                            lo.name_str(),
                            lo.weapon_type,
                            lo.weapon_id
                        );
                    }
                    return;
                }

                self.spawn_phase = SpawnPhase::Done;
            }
            SpawnPhase::Idle | SpawnPhase::Done => {}
        }
    }
}

static MANAGER: SyncCell<RastaManager> = SyncCell::new(RastaManager::new());

/// Non-zero (holds the AI `uPlayerQuest*`) strictly while an AI Rasta is executing its
/// Scoped `isLocal` tick inside `uPlayerQuest::move` (`0x29b65c`).
static ACTIVE_RASTA_TICK: AtomicU32 = AtomicU32::new(0);
/// Non-zero (`1..=3`) strictly while `sPlayer::spawnPlayer` is creating a Legend Rasta slot.
static SPAWNING_RASTA_SLOT: AtomicU32 = AtomicU32::new(0);
static HAS_ACTIVE_RASTAS: AtomicBool = AtomicBool::new(false);
/// Stays true through quest-exit teardown after Rastas spawned in a solo quest, so the quest
/// camera never snaps to P2/P3/P4 even after `local_actor` begins despawning on quest exit.
static HAD_RASTAS_THIS_QUEST: AtomicBool = AtomicBool::new(false);
/// Live local quest player pointer (cleared on quest reset).
static LOCAL_QUEST_ACTOR: AtomicU32 = AtomicU32::new(0);
/// Bitmask of AI Rasta slots (`bit 1..=3`) currently hidden from monster aggro/targeting (`draw_aggro = 0`).
static RASTA_NO_AGGRO_MASK: AtomicU8 = AtomicU8::new(0);
/// Bitmask of AI Rasta slots (`bit 1..=3`) that hit a blocked area/drop-off trigger (`0x50491c`).
static RASTA_BLOCKED_TRANSITION_MASK: AtomicU8 = AtomicU8::new(0);
static LOGGED_FIRST_POLL: AtomicBool = AtomicBool::new(false);
static LOGGED_FIRST_MOVE: AtomicBool = AtomicBool::new(false);
static LOGGED_MOVE_VERIFY: AtomicBool = AtomicBool::new(false);
static LOGGED_COMBAT_MASK: AtomicU8 = AtomicU8::new(0);
static LOGGED_CMD_READY: AtomicBool = AtomicBool::new(false);
static LOGGED_BOWGUN_READY: AtomicBool = AtomicBool::new(false);

/// Private per-slot virtual pouch entry (`{ item_id: u16, count: u16 }`) returned by our
/// `0x287fec` hook for Bowgun Legend Rastas (Tiala LBG / Yuwel HBG / custom INI bowguns),
/// ensuring they always have full reserve ammo without ever reading or consuming the human
/// player's real item pouch.
#[repr(C)]
#[derive(Copy, Clone)]
struct VirtualPouchSlot {
    item_id: u16,
    count: u16,
}

static VIRTUAL_BOWGUN_POUCH: SyncCell<[VirtualPouchSlot; 4]> = SyncCell::new([
    VirtualPouchSlot { item_id: ITEM_NORMAL_S_LV2, count: 99 }; 4
]);

#[inline]
unsafe fn actor_is_bowgun(actor: u32) -> bool {
    if actor == 0 {
        return false;
    }
    let equip = unsafe { read_u32(actor + PL_EQUIP_PTR) };
    if equip == 0 {
        return false;
    }
    matches!(unsafe { read_u8(equip + CEQUIP_WEAPON_TYPE) }, 4 | 6)
}

/// Initializes and validates a Bowgun Rasta's active bullet selection (`+0x2b78..+0x2b86`)
/// against its private virtual pouch (`slot 0`), loading a full initial clip on first tick
/// so LBG/HBG Rastas immediately fire real rounds instead of dry-firing empty clicks.
unsafe fn ensure_bowgun_ammo_ready(base: u32, actor: u32) {
    if !unsafe { actor_is_bowgun(actor) } {
        return;
    }
    let sel_bullet = unsafe { read_u32(actor + PL_BOWGUN_SEL_BULLET) };
    let pouch_slot = unsafe { read_u8(actor + PL_BOWGUN_POUCH_SLOT) };
    let max_clip = unsafe { read_u8(actor + PL_BOWGUN_MAX_CLIP) };

    if sel_bullet != BULLET_NONE && pouch_slot == 0 && max_clip > 0 {
        return;
    }

    let slot_idx = (unsafe { read_u8(actor + PL_SLOT_INDEX) } as usize).min(3);
    let update_bullet: unsafe extern "C" fn(u32) =
        unsafe { core::mem::transmute((base + OFF_UPDATE_SELECTED_BULLET) as usize) };

    // Try Normal S Lv2 first (higher damage, supported by both Tiala w06 & Yuwel w04);
    // fall back to Normal S Lv1 if a custom INI bowgun cannot load Lv2.
    let candidates: [(u16, u32); 2] = [
        (ITEM_NORMAL_S_LV2, BULLET_NORMAL_LV2),
        (ITEM_NORMAL_S_LV1, BULLET_NORMAL_LV1),
    ];

    for &(item_id, bullet_type) in &candidates {
        unsafe {
            let vp = VIRTUAL_BOWGUN_POUCH.get_mut();
            vp[slot_idx] = VirtualPouchSlot { item_id, count: 99 };

            write_u8(actor + PL_BOWGUN_POUCH_SLOT, 0);
            write_u8(actor + PL_BOWGUN_PREV_SLOT, 0);
            write_u32(actor + PL_BOWGUN_SEL_BULLET, bullet_type);
            write_u32(actor + PL_BOWGUN_PREV_BULLET, bullet_type);
            write_u8(actor + PL_BOWGUN_CLIP_ARR + bullet_type, 9);
            write_u8(actor + PL_BOWGUN_LOADED, 9);
            write_u8(actor + PL_BOWGUN_PREV_LOADED, 9);
            write_u8(actor + PL_BOWGUN_MAX_CLIP, 9);
            write_u8(actor + PL_BOWGUN_PREV_MAX_CLIP, 9);

            update_bullet(actor);

            let synced_max = read_u8(actor + PL_BOWGUN_MAX_CLIP);
            if synced_max > 0 {
                // Clamp & fill the initial clip cleanly to the weapon's exact clip capacity.
                write_u8(actor + PL_BOWGUN_CLIP_ARR + bullet_type, synced_max);
                write_u8(actor + PL_BOWGUN_LOADED, synced_max);
                write_u8(actor + PL_BOWGUN_PREV_LOADED, synced_max);
                write_u8(actor + PL_BOWGUN_PREV_MAX_CLIP, synced_max);
                write_u32(actor + PL_BOWGUN_SEL_BULLET, bullet_type);
                write_u32(actor + PL_BOWGUN_PREV_BULLET, bullet_type);

                if !LOGGED_BOWGUN_READY.swap(true, Ordering::Relaxed) {
                    let shell_wpn = read_u32(actor + PL_SHELL_WPN_ARC);
                    forge::log::prelude::error!(
                        "[legend_rasta] bowgun ammo initialized on slot {}: item={:#x} bullet={} clip={}/{} shell_arc={:#x}",
                        slot_idx,
                        item_id,
                        bullet_type,
                        synced_max,
                        synced_max,
                        shell_wpn
                    );
                }
                return;
            }
        }
    }
}

/// Per-frame input provider callback registered with `0-mhgu-sdk`'s `mhgu::HunterPartyV1`
/// for `Role::Simulated` Legend Rastas (e.g. Leila Tonfa `w17`, Graham Magnet Spike `w16`,
/// and any INI-configured SDK extended weapon / Extreme Style).
pub unsafe extern "C" fn rasta_party_poll(member: &party::Member, sample: &mut party::Sample) {
    if member.actor == 0 || !HAS_ACTIVE_RASTAS.load(Ordering::Relaxed) {
        return;
    }
    let mgr = unsafe { MANAGER.get_mut() };
    let Some(idx) = mgr.find_brain_index(member.actor) else {
        return;
    };
    let brain = &mgr.brains[idx];
    sample.held = (brain.pad.held & 0xffff) as u16;
    sample.yaw = brain.world_yaw;
    sample.strength = core::cmp::min(brain.pad.stick_strength, 128) as u16;
    if brain.has_target_aim {
        sample.aim_at(brain.target_aim);
    }
}

/// Lock-free check used by `hud.rs` hooks without borrowing `MANAGER`.
#[inline(always)]
pub fn has_active_rastas() -> bool {
    HAS_ACTIVE_RASTAS.load(Ordering::Relaxed)
}

#[inline(always)]
pub fn set_spawning_rasta_slot(slot: u32) {
    SPAWNING_RASTA_SLOT.store(slot, Ordering::Relaxed);
}

#[inline]
pub fn take_blocked_transition(slot: u32) -> bool {
    if slot == 0 || slot >= 4 {
        return false;
    }
    let bit = 1u8 << slot;
    (RASTA_BLOCKED_TRANSITION_MASK.fetch_and(!bit, Ordering::Relaxed) & bit) != 0
}

#[inline]
unsafe fn is_managed_rasta_actor(actor: u32) -> bool {
    if actor == 0 {
        return false;
    }
    let slot = unsafe { read_u8(actor + PL_SLOT_INDEX) } as u32;
    if slot == 0 || slot >= 4 {
        return false;
    }
    if SPAWNING_RASTA_SLOT.load(Ordering::Relaxed) == slot {
        return true;
    }
    if !HAS_ACTIVE_RASTAS.load(Ordering::Relaxed) {
        return false;
    }
    let mgr = unsafe { MANAGER.get_mut() };
    mgr.find_brain_index(actor).is_some()
}

#[inline]
unsafe fn cequip_has_mhfz_helm(cequip: u32) -> bool {
    if cequip == 0 {
        return false;
    }
    for slot in [1u32, 5u32] {
        let rec = cequip + CEQUIP_ITEMS_BASE + CEQUIP_ITEM_STRIDE * slot;
        let tm = unsafe { read_u16(rec + 8) };
        let id = if tm != 0 { tm } else { unsafe { read_u16(rec + 6) } };
        if (30001..=30014).contains(&id) || (30016..=30017).contains(&id) {
            return true;
        }
    }
    false
}

// ============================================================================
// Hooks (Verified Prologue-Safe ARM32, Zero Overlap with 0-mhgu-sdk)
// ============================================================================

/// 1. `uPlayerQuest::move` (`0x29b65c`, vtable +0x24):
///    - Drives quest lifecycle & spawning on the local player's tick.
///    - Executes AI brain + Scoped `isLocal` simulation on each spawned Legend Rasta's tick,
///      enabling `0x27c97c` -> `pollInput (0x2a79cc)` and the full weapon action state machine.
///    (Strictly drops `&mut RastaManager` BEFORE any `original!` or game call to avoid aliasing.)
#[forge::hook(offset = 0x29b65c)]
unsafe fn u_player_quest_move(actor: u32) -> u32 {
    let base = forge::mem::text_addr();
    if !unsafe { is_main_thread(base) } || actor == 0 {
        return original!(actor);
    }

    // Check if `actor` is one of our active Legend Rastas and run its AI brain.
    // IMPORTANT: Keep `isLocal = 0` ONLY while `PL_INIT_STATE == 0` so `0x29b7d4` does NOT
    // call `0x2ae510(actor, 1)` (quest intro fade-in lock). Once `PL_INIT_STATE >= 1`:
    //   - During `PL_LOAD_STATE < 3`, run with Scoped `isLocal = 1` so `0x27bb44` natively calls
    //     `loadQuestResources (0x29a498)` and `loadCommandTables (0x29b514)` with `isLocal == 1`,
    //     loading all weapon hitbox tables (`+0x26f4/+0x2708/+0x2710`) and command tables!
    //   - Once `PL_LOAD_STATE == 3`, run the AI brain + Scoped `isLocal = 1` + VirtualPad.
    #[derive(Copy, Clone, Eq, PartialEq)]
    enum RastaTickMode {
        NotRasta,
        LoadingWithLocal,
        ActiveAi,
        ActiveSdkSimulated,
    }

    let (tick_mode, heal_local_target, heal_local_amount) = {
        let mgr = unsafe { MANAGER.get_mut() };
        if let Some(idx) = mgr.find_brain_index(actor) {
            let splayer = unsafe { get_splayer(base) };
            let local_actor = unsafe { get_local_player(base, splayer) };
            let init_done = unsafe { read_u8(actor + PL_INIT_STATE) } >= 1;
            let load_done = unsafe { read_u32(actor + PL_LOAD_STATE) } == 3;
            let is_sdk_ext = mgr.brains[idx].sdk_ext_controller;
            if splayer == 0 || local_actor == 0 || local_actor != mgr.quest_local_actor || !init_done
            {
                (RastaTickMode::NotRasta, 0, 0)
            } else if !load_done {
                if is_sdk_ext {
                    // SDK extended weapon controllers stay on SDK's own loading path without acquiring `isLocal`.
                    (RastaTickMode::NotRasta, 0, 0)
                } else {
                    (RastaTickMode::LoadingWithLocal, 0, 0)
                }
            } else {
                // Re-place near local player once right after `0x29b7d4` finishes initializing.
                if !mgr.brains[idx].placed_after_init {
                    mgr.brains[idx].placed_after_init = true;
                    unsafe {
                        equip::place_near_local(
                            base,
                            actor,
                            local_actor,
                            mgr.brains[idx].slot,
                            false,
                            is_sdk_ext,
                        );
                        write_u32(actor + PL_ACTION_LOCK, 0);
                        write_f32(actor + PL_INPUT_LOCK_TIMER, 0.0);
                    }
                }
                let cfg_copy = mgr.cfg;
                let mut lockout = mgr.party_heal_lockout;
                let heal = unsafe {
                    mgr.brains[idx].think(
                        base,
                        splayer,
                        local_actor,
                        &cfg_copy,
                        &mut lockout,
                        &mgr.engagement,
                    )
                };
                mgr.party_heal_lockout = lockout;
                let slot_bit = 1u8 << (mgr.brains[idx].slot & 3);
                if mgr.brains[idx].state == ai::AiState::Combat
                    && (LOGGED_COMBAT_MASK.fetch_or(slot_bit, Ordering::Relaxed) & slot_bit) == 0
                {
                    forge::log::prelude::error!(
                        "[legend_rasta] first AI combat engaged: slot {} '{}' (held={:#x} stick_str={} sdk_sim={} sdk_ext={})",
                        mgr.brains[idx].slot,
                        mgr.brains[idx].loadout.name_str(),
                        mgr.brains[idx].pad.held,
                        mgr.brains[idx].pad.stick_strength,
                        mgr.brains[idx].sdk_simulated,
                        is_sdk_ext
                    );
                }
                let mode = if is_sdk_ext {
                    RastaTickMode::ActiveSdkSimulated
                } else {
                    RastaTickMode::ActiveAi
                };
                (mode, local_actor, heal)
            }
        } else {
            (RastaTickMode::NotRasta, 0, 0)
        }
    };

    if tick_mode == RastaTickMode::LoadingWithLocal {
        let orig_flags = unsafe { read_u32(actor + PL_FLAGS) };
        unsafe { write_u32(actor + PL_FLAGS, orig_flags | 1) };
        let ret = original!(actor);
        let cur_flags = unsafe { read_u32(actor + PL_FLAGS) };
        unsafe { write_u32(actor + PL_FLAGS, cur_flags & !1) };
        return ret;
    }

    if tick_mode == RastaTickMode::ActiveSdkSimulated {
        // Apply any deferred Lifepowder heal on the local player outside the MANAGER borrow.
        if heal_local_amount > 0 && heal_local_target != 0 {
            let modify_health_fn: unsafe extern "C" fn(u32, i32, u32) -> u32 =
                unsafe { core::mem::transmute((base + OFF_MODIFY_HEALTH) as usize) };
            unsafe { modify_health_fn(heal_local_target, heal_local_amount, 0) };
        }

        // Keep simulated Rastas free of intro/action locks and ensure Standing Idle command
        // table (#1000) is bound if still null (`mhgu-sdk`'s `0x27bcd0` hook grants command
        // loading/dispatch to `Role::Simulated` without ever setting `PL_FLAGS |= 1`).
        unsafe {
            write_u32(actor + PL_ACTION_LOCK, 0);
            write_f32(actor + PL_INPUT_LOCK_TIMER, 0.0);
            if read_u32(actor + PL_COMMON_CMD_TBL) == 0 || read_u32(actor + PL_WEAPON_CMD_TBL) == 0 {
                let load_cmds: unsafe extern "C" fn(u32) =
                    core::mem::transmute((base + OFF_LOAD_CMD_TABLES) as usize);
                load_cmds(actor);
            }
            if read_u32(actor + PL_ACTIVE_CMD_TBL) == 0
                && read_u16(actor + PL_ACTION_GROUP) == 1
                && read_u16(actor + PL_ACTION_SLOT) == 0
            {
                let set_cmd: unsafe extern "C" fn(u32, u32, u32) =
                    core::mem::transmute((base + OFF_SET_CMD_TABLE) as usize);
                set_cmd(actor, 1000, 0);
            }
        }

        ACTIVE_RASTA_TICK.store(actor, Ordering::Relaxed);
        unsafe { ensure_bowgun_ammo_ready(base, actor) };
        let ret = original!(actor);
        ACTIVE_RASTA_TICK.store(0, Ordering::Relaxed);
        return ret;
    }

    if tick_mode == RastaTickMode::ActiveAi {
        // Apply any deferred Lifepowder heal on the local player outside the MANAGER borrow.
        if heal_local_amount > 0 && heal_local_target != 0 {
            let modify_health_fn: unsafe extern "C" fn(u32, i32, u32) -> u32 =
                unsafe { core::mem::transmute((base + OFF_MODIFY_HEALTH) as usize) };
            unsafe { modify_health_fn(heal_local_target, heal_local_amount, 0) };
        }

        // Ensure intro/action lock never freezes our AI Rasta during its active tick.
        unsafe {
            write_u32(actor + PL_ACTION_LOCK, 0);
            write_f32(actor + PL_INPUT_LOCK_TIMER, 0.0);
        }

        // Scoped `isLocal`: set bit 0 strictly for the duration of `original!(actor)`.
        let orig_flags = unsafe { read_u32(actor + PL_FLAGS) };
        unsafe { write_u32(actor + PL_FLAGS, orig_flags | 1) };
        ACTIVE_RASTA_TICK.store(actor, Ordering::Relaxed);

        // Ensure command tables (`rPlCmdTbl`) and Standing Idle command set (#1000) are bound!
        // Remote quest slots spawn with `isLocal=0`, so `0x29b514` and `0x2cd7a4`'s substate-0
        // `setCommandTable(1000)` originally bailed out, leaving `PL_ACTIVE_CMD_TBL == 0`.
        unsafe {
            if read_u32(actor + PL_COMMON_CMD_TBL) == 0 || read_u32(actor + PL_WEAPON_CMD_TBL) == 0 {
                let load_cmds: unsafe extern "C" fn(u32) =
                    core::mem::transmute((base + OFF_LOAD_CMD_TABLES) as usize);
                load_cmds(actor);
            }
            if read_u32(actor + PL_ACTIVE_CMD_TBL) == 0
                && read_u16(actor + PL_ACTION_GROUP) == 1
                && read_u16(actor + PL_ACTION_SLOT) == 0
            {
                let set_cmd: unsafe extern "C" fn(u32, u32, u32) =
                    core::mem::transmute((base + OFF_SET_CMD_TABLE) as usize);
                set_cmd(actor, 1000, 0);
                if !LOGGED_CMD_READY.swap(true, Ordering::Relaxed) {
                    let com = read_u32(actor + PL_COMMON_CMD_TBL);
                    let wpn = read_u32(actor + PL_WEAPON_CMD_TBL);
                    let act_cmd = read_u32(actor + PL_ACTIVE_CMD_TBL);
                    let slot = read_u8(actor + PL_SLOT_INDEX);
                    forge::log::prelude::error!(
                        "[legend_rasta] activated command tables on slot {}: com={:#x} wpn={:#x} active={:#x}",
                        slot, com, wpn, act_cmd
                    );
                }
            }
            // Ensure Bowgun Rastas (LBG/HBG) have valid virtual ammo selected & loaded.
            ensure_bowgun_ammo_ready(base, actor);
        }

        let ret = original!(actor);

        ACTIVE_RASTA_TICK.store(0, Ordering::Relaxed);
        // Always restore bit 0 = 0 so HUD/camera/menus/quest-fail never mistake AI for human.
        let cur_flags = unsafe { read_u32(actor + PL_FLAGS) };
        unsafe { write_u32(actor + PL_FLAGS, cur_flags & !1) };

        return ret;
    }

    // Normal actor (possibly the human local quest hunter).
    let ret = original!(actor);

    let splayer = unsafe { get_splayer(base) };
    if splayer != 0 {
        let local_actor = unsafe { get_local_player(base, splayer) };
        if actor == local_actor
            && unsafe { read_u32(actor + PL_SPAWN_MODE) } == 0
            && unsafe { is_uplayer_quest(base, actor) }
        {
            let mgr = unsafe { MANAGER.get_mut() };
            unsafe { mgr.on_local_player_tick(base, splayer, actor) };
        }
    }

    ret
}

/// 2. `uPlayerQuest::pollInput` (`0x2a79cc`):
///    Swaps `sPad` raw fields with the active AI Rasta's `VirtualPad` for the exact duration
///    of `pollInput`, then immediately restores the human player's real `sPad`.
#[forge::hook(offset = 0x2a79cc)]
unsafe fn u_player_quest_poll_input(actor: u32) -> u32 {
    let active = ACTIVE_RASTA_TICK.load(Ordering::Relaxed);
    if active == 0 || active != actor {
        return original!(actor);
    }

    let base = forge::mem::text_addr();
    let spad = unsafe { get_spad(base) };
    if spad == 0 {
        return original!(actor);
    }

    let pad: VirtualPad = {
        let mgr = unsafe { MANAGER.get_mut() };
        match mgr.find_brain_index(actor) {
            Some(idx) => {
                if !LOGGED_FIRST_POLL.swap(true, Ordering::Relaxed) {
                    forge::log::prelude::error!(
                        "[legend_rasta] first AI pollInput active: slot {} '{}' (held={:#x} ang={:#x} str={})",
                        mgr.brains[idx].slot,
                        mgr.brains[idx].loadout.name_str(),
                        mgr.brains[idx].pad.held,
                        mgr.brains[idx].pad.stick_angle,
                        mgr.brains[idx].pad.stick_strength
                    );
                }
                if mgr.brains[idx].pad.stick_strength > 0
                    && !LOGGED_FIRST_MOVE.swap(true, Ordering::Relaxed)
                {
                    let px = unsafe { read_f32(actor + PL_POS_X) };
                    let pz = unsafe { read_f32(actor + PL_POS_Z) };
                    let grp = unsafe { read_u16(actor + PL_ACTION_GROUP) };
                    let slt = unsafe { read_u16(actor + PL_ACTION_SLOT) };
                    forge::log::prelude::error!(
                        "[legend_rasta] first AI stick move: slot {} '{}' (held={:#x} ang={:#x} str={} act=({},{}) pos=({:.1},{:.1}))",
                        mgr.brains[idx].slot,
                        mgr.brains[idx].loadout.name_str(),
                        mgr.brains[idx].pad.held,
                        mgr.brains[idx].pad.stick_angle,
                        mgr.brains[idx].pad.stick_strength,
                        grp,
                        slt,
                        px,
                        pz
                    );
                } else if mgr.brains[idx].tick_counter == 120
                    && !LOGGED_MOVE_VERIFY.swap(true, Ordering::Relaxed)
                {
                    let px = unsafe { read_f32(actor + PL_POS_X) };
                    let pz = unsafe { read_f32(actor + PL_POS_Z) };
                    let grp = unsafe { read_u16(actor + PL_ACTION_GROUP) };
                    let slt = unsafe { read_u16(actor + PL_ACTION_SLOT) };
                    let a_str = unsafe { read_i16(actor + 0x1410) };
                    let a_sub = unsafe { read_u32(actor + PL_INIT_STATE) };
                    let a_cmd = unsafe { read_u32(actor + PL_ACTIVE_CMD_TBL) };
                    forge::log::prelude::error!(
                        "[legend_rasta] tick 120 check: slot {} '{}' (pad_str={} actor_str={} act=({},{}) sub={:#x} cmd={:#x} pos=({:.1},{:.1}))",
                        mgr.brains[idx].slot,
                        mgr.brains[idx].loadout.name_str(),
                        mgr.brains[idx].pad.stick_strength,
                        a_str,
                        grp,
                        slt,
                        a_sub,
                        a_cmd,
                        px,
                        pz
                    );
                }
                mgr.brains[idx].pad
            }
            None => return original!(actor),
        }
    };

    // Save real human controller state.
    let saved_held = unsafe { read_u32(spad + PAD_HELD) };
    let saved_rel = unsafe { read_u32(spad + PAD_RELEASED) };
    let saved_prs = unsafe { read_u32(spad + PAD_PRESSED) };
    let saved_ang = unsafe { read_u16(spad + PAD_STICK_ANGLE) };
    let saved_rang = unsafe { read_u16(spad + PAD_RSTICK_ANGLE) };
    let saved_str = unsafe { read_u32(spad + PAD_STICK_STRENGTH) };
    let saved_rstr = unsafe { read_u32(spad + PAD_RSTICK_STRENGTH) };

    // Inject AI virtual gamepad.
    unsafe {
        write_u32(spad + PAD_HELD, pad.held);
        write_u32(spad + PAD_RELEASED, pad.released);
        write_u32(spad + PAD_PRESSED, pad.pressed);
        write_u16(spad + PAD_STICK_ANGLE, pad.stick_angle);
        write_u16(spad + PAD_RSTICK_ANGLE, 0);
        write_u32(spad + PAD_STICK_STRENGTH, pad.stick_strength);
        write_u32(spad + PAD_RSTICK_STRENGTH, 0);
    }

    let ret = original!(actor);

    // Restore real human controller state immediately.
    unsafe {
        write_u32(spad + PAD_HELD, saved_held);
        write_u32(spad + PAD_RELEASED, saved_rel);
        write_u32(spad + PAD_PRESSED, saved_prs);
        write_u16(spad + PAD_STICK_ANGLE, saved_ang);
        write_u16(spad + PAD_RSTICK_ANGLE, saved_rang);
        write_u32(spad + PAD_STICK_STRENGTH, saved_str);
        write_u32(spad + PAD_RSTICK_STRENGTH, saved_rstr);
    }

    ret
}

/// 3. `uPlayerQuest::modifyHealth` (`0x2a451c`):
///    - Applies `damage_taken_pct` scaling for Legend Rastas.
///    - Intercepts lethal hits when `no_cart = 1` and transitions the Rasta to MHF-Z's
///      15-second no-cart `RecoverDown` state instead of carting.
///    - Temporarily sets `isLocal = 1` so MHGU actually processes damage/heals on AI slots.
#[forge::hook(offset = 0x2a451c)]
unsafe fn u_player_quest_modify_health(actor: u32, delta: i32, flags: u32) -> u32 {
    let base = forge::mem::text_addr();
    if !unsafe { is_main_thread(base) } || actor == 0 {
        return original!(actor, delta, flags);
    }

    enum HealthDecision {
        PassThrough,
        Block,
        ApplyRasta(i32),
    }

    let decision = {
        let mgr = unsafe { MANAGER.get_mut() };
        match mgr.find_brain_index(actor) {
            None => HealthDecision::PassThrough,
            Some(idx) => {
                let cfg = mgr.cfg;
                if delta < 0 {
                    if mgr.brains[idx].state == ai::AiState::RecoverDown || cfg.damage_taken_pct <= 0 {
                        HealthDecision::Block
                    } else {
                        let mut adj = (delta * cfg.damage_taken_pct) / 100;
                        if adj == 0 {
                            adj = -1;
                        }
                        let cur_hp = unsafe { read_i16(actor + PL_HEALTH) } as i32;
                        if cfg.no_cart && cur_hp + adj <= 0 {
                            unsafe {
                                write_i16(actor + PL_HEALTH, 1);
                                write_i16(actor + PL_RED_HEALTH, 1);
                            }
                            mgr.brains[idx].enter_recover_down(&cfg);
                            forge::log::prelude::error!(
                                "[legend_rasta] slot {} '{}' absorbed lethal hit -> recovering (no cart)",
                                mgr.brains[idx].slot,
                                mgr.brains[idx].loadout.name_str()
                            );
                            HealthDecision::Block
                        } else {
                            HealthDecision::ApplyRasta(adj)
                        }
                    }
                } else {
                    HealthDecision::ApplyRasta(delta)
                }
            }
        }
    };

    match decision {
        HealthDecision::PassThrough => original!(actor, delta, flags),
        HealthDecision::Block => 0,
        HealthDecision::ApplyRasta(adj_delta) => {
            // Native `modifyHealth` returns 0 immediately unless `isLocal() == 1`.
            let prev_flags = unsafe { read_u32(actor + PL_FLAGS) };
            let had_local = (prev_flags & 1) != 0;
            if !had_local {
                unsafe { write_u32(actor + PL_FLAGS, prev_flags | 1) };
            }

            let ret = original!(actor, adj_delta, flags);

            if !had_local {
                let now_flags = unsafe { read_u32(actor + PL_FLAGS) };
                unsafe { write_u32(actor + PL_FLAGS, now_flags & !1) };
            }
            ret
        }
    }
}

/// 4. `uPlayerQuest::triggerFaint` (`0x2c22f0`):
///    Hard safety net guaranteeing an AI Legend Rasta can NEVER consume a quest cart.
#[forge::hook(offset = 0x2c22f0)]
unsafe fn u_player_quest_trigger_faint(actor: u32, arg1: u32, arg2: u32) -> u32 {
    let base = forge::mem::text_addr();
    if unsafe { is_main_thread(base) } && actor != 0 {
        let intercepted = {
            let mgr = unsafe { MANAGER.get_mut() };
            if let Some(idx) = mgr.find_brain_index(actor) {
                let cfg = mgr.cfg;
                unsafe {
                    write_i16(actor + PL_HEALTH, 1);
                    write_i16(actor + PL_RED_HEALTH, 1);
                }
                mgr.brains[idx].enter_recover_down(&cfg);
                forge::log::prelude::error!(
                    "[legend_rasta] intercepted faint on slot {} '{}' -> recovering (no cart)",
                    mgr.brains[idx].slot,
                    mgr.brains[idx].loadout.name_str()
                );
                true
            } else {
                false
            }
        };
        if intercepted {
            return 0;
        }
    }
    original!(actor, arg1, arg2)
}

/// 5. `sStage::triggerAreaTransition` (`0x50491c`):
///    Prevents an AI Rasta walking or jumping across an area/drop-off boundary from pulling the
///    human player into a loading screen, and flags the slot so airborne cliff drop-offs (e.g.
///    Ingle Isle Base Camp) recover immediately onto solid ground near the player.
#[forge::hook(offset = 0x50491c)]
unsafe fn s_stage_trigger_area_transition(stage: u32) -> u32 {
    let active = ACTIVE_RASTA_TICK.load(Ordering::Relaxed);
    if active != 0 {
        let slot = unsafe { read_u8(active + PL_SLOT_INDEX) } as u32;
        if (1..4).contains(&slot) {
            RASTA_BLOCKED_TRANSITION_MASK.fetch_or(1u8 << slot, Ordering::Relaxed);
        }
        return 0;
    }
    original!(stage)
}

/// 6. `uPlayerQuest::~uPlayerQuest` (`0x299f60`):
///    Cleans up brain bindings and releases retained weapon archives when a quest ends.
#[forge::hook(offset = 0x299f60)]
unsafe fn u_player_quest_dtor(actor: u32) -> u32 {
    let base = forge::mem::text_addr();
    if unsafe { is_main_thread(base) } && actor != 0 {
        let mgr = unsafe { MANAGER.get_mut() };
        if let Some(idx) = mgr.find_brain_index(actor) {
            mgr.brains[idx].clear();
            let any_left = mgr.brains.iter().any(|b| b.actor != 0);
            HAS_ACTIVE_RASTAS.store(any_left, Ordering::Relaxed);
            mgr.sync_no_aggro_mask();
        } else if actor == mgr.quest_local_actor {
            unsafe { mgr.reset_quest(base) };
            forge::log::prelude::error!("[legend_rasta] quest ended -> state & archives cleaned up");
        }
    }
    original!(actor)
}

/// 7. `cEquip::getPartModelId` (`0x26f228`):
///    Belt-and-suspenders redirect for Hair (`part_idx == 7`) and Face (`part_idx == 8`)
///    material/color lookups when wearing ported MHF-Z Legend Rasta helms (`1401..=1407`).
#[forge::hook(offset = 0x26f228)]
unsafe fn cequip_get_part_model(out: u32, cequip: u32, part_idx: u32) -> u32 {
    if (part_idx == 7 || part_idx == 8) && unsafe { cequip_has_mhfz_helm(cequip) } {
        return original!(out, cequip, 9);
    }
    original!(out, cequip, part_idx)
}

/// 8. `uPlayer::requestLoadPartModel` (`0x2899fc`):
///    Skips loading MHGU's built-in Face (`part_slot == 5`) and Hair (`part_slot == 6`) meshes
///    when the actor wears a ported MHF-Z Legend Rasta helm (`1401..=1407`), since our custom
///    `helm.arc` already embeds the authentic MHF-Z HD PC face + hair + headgear. Eliminates
///    all double-face Z-fighting / "layered skin mask" artifacts cleanly!
#[forge::hook(offset = 0x2899fc)]
unsafe fn u_player_request_load_part_model(actor: u32, part_slot: u32, model_id: u32) -> u32 {
    if (part_slot == 5 || part_slot == 6) && actor != 0 {
        let cequip = unsafe { read_u32(actor + PL_EQUIP_PTR) };
        if unsafe { cequip_has_mhfz_helm(cequip) } {
            return 1;
        }
    }
    original!(actor, part_slot, model_id)
}

/// 9. `uPlayerQuest::loadCommandTables` (`0x29b514`, vtable +0x154):
///    Temporarily enables `isLocal = 1` for our AI Legend Rastas so MHGU loads both their
///    common (`+0x24ec`) and weapon-specific (`+0x24f0`) `rPlCmdTbl` command tables.
#[forge::hook(offset = 0x29b514)]
unsafe fn u_player_quest_load_command_tables(actor: u32) {
    let base = forge::mem::text_addr();
    if unsafe { is_main_thread(base) } && unsafe { is_managed_rasta_actor(actor) } {
        // `HunterPartyV1` simulated members already receive `isLocal() == 1` inside `0x29b514`
        // via `mhgu-sdk`'s `0x27bcd0` hook without setting `PL_FLAGS |= 1`.
        let is_sdk_sim = {
            let mgr = unsafe { MANAGER.get_mut() };
            mgr.find_brain_index(actor)
                .map_or(false, |idx| mgr.brains[idx].sdk_simulated)
        };
        if is_sdk_sim {
            original!(actor);
            return;
        }
        let orig_flags = unsafe { read_u32(actor + PL_FLAGS) };
        let had_local = (orig_flags & 1) != 0;
        if !had_local {
            unsafe { write_u32(actor + PL_FLAGS, orig_flags | 1) };
        }
        original!(actor);
        if !had_local {
            let cur_flags = unsafe { read_u32(actor + PL_FLAGS) };
            unsafe { write_u32(actor + PL_FLAGS, cur_flags & !1) };
        }
        return;
    }
    original!(actor);
}

/// 10. `uPlayerQuest::getPouchSlotPtr` (`0x287fec`):
///     Redirects Bowgun Rasta ammo pouch lookups to their own private virtual pouch (`slot 0`)
///     so LBG/HBG Rastas have full reserve ammo even when the human player is a Blademaster,
///     and never read or modify the human player's real item pouch.
#[forge::hook(offset = 0x287fec)]
unsafe fn u_player_quest_get_pouch_slot(actor: u32, slot: u32, flag: u32) -> u32 {
    let active = ACTIVE_RASTA_TICK.load(Ordering::Relaxed);
    if active != 0 && active == actor && unsafe { actor_is_bowgun(actor) } {
        if slot == 0 {
            let slot_idx = (unsafe { read_u8(actor + PL_SLOT_INDEX) } as usize).min(3);
            let vp = unsafe { VIRTUAL_BOWGUN_POUCH.get_mut() };
            vp[slot_idx].count = 99;
            return (&mut vp[slot_idx] as *mut VirtualPouchSlot) as u32;
        }
        return 0;
    }
    original!(actor, slot, flag)
}

/// 10b. `uPlayerQuest::getPouchItemCount` (`0x28802c`):
///      Returns virtual reserve count (99) for Bowgun Rasta Normal S Lv1/Lv2 ammo queries so
///      reload & shot availability checks never return 0 when the host is a Blademaster.
#[forge::hook(offset = 0x28802c)]
unsafe fn u_player_quest_get_pouch_item_count(actor: u32, item_id: u32, flag: u32) -> u32 {
    let active = ACTIVE_RASTA_TICK.load(Ordering::Relaxed);
    if active != 0 && active == actor && unsafe { actor_is_bowgun(actor) } {
        let slot_idx = (unsafe { read_u8(actor + PL_SLOT_INDEX) } as usize).min(3);
        let vp = unsafe { VIRTUAL_BOWGUN_POUCH.get_mut() };
        let id = item_id as u16;
        if id == vp[slot_idx].item_id || id == ITEM_NORMAL_S_LV1 || id == ITEM_NORMAL_S_LV2 {
            return 99;
        }
        return 0;
    }
    original!(actor, item_id, flag)
}

/// 11. `uPlayerQuest::consumePouchItem` (`0x28806c`):
///     No-op during an AI Rasta tick so Rasta actions/reloads never deduct items from the
///     human player's real pouch.
#[forge::hook(offset = 0x28806c)]
unsafe fn u_player_quest_consume_pouch_item(actor: u32, item_id: u32, delta: i32, flag: u32) -> u32 {
    let active = ACTIVE_RASTA_TICK.load(Ordering::Relaxed);
    if active != 0 && active == actor {
        return 0;
    }
    original!(actor, item_id, delta, flag)
}

/// 12. `sItem::modifyItem` (`0x19b7fc`):
///     Belt-and-suspenders guard preventing any direct `sItem` pouch mutation during an AI Rasta tick.
#[forge::hook(offset = 0x19b7fc)]
unsafe fn s_item_modify_item(sitem: u32, item_id: u32, delta: i32, flag: u32) -> u32 {
    if ACTIVE_RASTA_TICK.load(Ordering::Relaxed) != 0 {
        return 0;
    }
    original!(sitem, item_id, delta, flag)
}

/// 13. `sEnemy::isPlayerUntargetable` (`0x6946c`, also tail-called by `0x49240`):
///     When `draw_aggro = 0`, marks active AI Legend Rasta slots (`1..=3`) as untargetable so
///     monsters never detect, accumulate hate on, or target AI hunters (keeping 100% monster
///     focus on the human player while Rasta attacks, heals, and HUD continue working normally).
#[forge::hook(offset = 0x6946c)]
unsafe fn s_enemy_is_player_untargetable(mgr: u32, slot: u32) -> u32 {
    if slot >= 1 && slot < 4 {
        if (RASTA_NO_AGGRO_MASK.load(Ordering::Relaxed) & (1u8 << slot)) != 0 {
            return 1;
        }
    }
    original!(mgr, slot)
}

/// Helper: returns true if `actor` is a non-slot-0 `uPlayerQuest` spawned during a solo Legend
/// Rasta quest (works even during quest-exit teardown after `mgr.brains` is cleared).
#[inline]
unsafe fn is_rasta_slot_actor(base: u32, actor: u32) -> bool {
    if actor == 0 || !HAD_RASTAS_THIS_QUEST.load(Ordering::Relaxed) {
        return false;
    }
    unsafe { is_uplayer_quest(base, actor) && read_u8(actor + PL_SLOT_INDEX) >= 1 }
}

/// 14. `sCamera::setTarget` (`0x1891c`):
///     Prevents the quest camera from ever switching onto an AI Legend Rasta (P2/P3/P4),
///     especially during quest exit / abandon / clear teardown when slot 0 despawns first.
#[forge::hook(offset = 0x1891c)]
unsafe fn s_camera_set_target(scam: u32, actor: u32) -> u32 {
    if HAD_RASTAS_THIS_QUEST.load(Ordering::Relaxed) && actor != 0 {
        let base = forge::mem::text_addr();
        if unsafe { is_main_thread(base) && is_rasta_slot_actor(base, actor) } {
            return 0;
        }
    }
    original!(scam, actor)
}

/// 15. `uQuestCamera::update` (`0x21a90`, chains cleanly with `0-mhgu-sdk`):
///     Belt-and-suspenders guard ensuring `uQuestCamera`'s target pointer (`+0x85c` / `+0x498`)
///     never latches onto P2/P3/P4 during quest exit or gameplay.
#[forge::hook(offset = 0x21a90)]
unsafe fn u_quest_camera_update(camera: u32) -> u32 {
    if HAD_RASTAS_THIS_QUEST.load(Ordering::Relaxed) && camera != 0 {
        let base = forge::mem::text_addr();
        if unsafe { is_main_thread(base) && read_u32(camera) == base + OFF_UQUEST_CAMERA_VTABLE } {
            let tgt = unsafe { read_u32(camera + CAM_TARGET_ACTOR) };
            if unsafe { is_rasta_slot_actor(base, tgt) } {
                let splayer = unsafe { get_splayer(base) };
                let p0 = if splayer != 0 {
                    unsafe { read_u32(splayer + SPLAYER_PLAYERS_ARR) }
                } else {
                    0
                };
                unsafe {
                    write_u32(camera + CAM_TARGET_ACTOR, p0);
                    write_u32(camera + CAM_ALT_TARGET_ACTOR, p0);
                }
            }
        }
    }
    original!(camera)
}

/// 16. `sHit::applyHunterHit` (`0x178b00`, chains cleanly with `0-mhgu-sdk`):
///     Suppresses friendly fire (trips, flinches, upswings, launches, shelling knockback) dealt by
///     AI Legend Rastas (`attacker_kind == 0`) to the human player or fellow Rastas, while leaving
///     monster attacks (`attacker_kind == 1`) and the player's own barrel bombs 100% untouched.
#[forge::hook(offset = 0x178b00)]
unsafe fn s_hit_apply_hunter_hit(
    manager: u32,
    hit_raw: u32,
    hunter: u32,
    point: u32,
    from: u32,
    to: u32,
) -> u32 {
    if HAS_ACTIVE_RASTAS.load(Ordering::Relaxed) && hit_raw != 0 && hunter != 0 {
        let base = forge::mem::text_addr();
        if unsafe { is_main_thread(base) } {
            let attacker_kind = unsafe { read_u8(hit_raw + 16) };
            if attacker_kind == 0 {
                let attacker = unsafe { read_u32(hit_raw + 12) };
                if attacker != hunter {
                    let local = LOCAL_QUEST_ACTOR.load(Ordering::Relaxed);
                    let attacker_is_rasta = unsafe { is_managed_rasta_actor(attacker) };
                    // Also catch Rasta-owned projectiles/shells/phials hitting the local player
                    // (`attacker_kind == 0`, `hunter == local`, `attacker != local`).
                    let rasta_hit_local = local != 0 && hunter == local && attacker != local;
                    if attacker_is_rasta || rasta_hit_local {
                        return 0;
                    }
                }
            }
        }
    }
    original!(manager, hit_raw, hunter, point, from, to)
}

/// 17. `uPlayer::actMove` (`0x2e5810`, GU's native sheathed walk/jog/sprint/stop dispatcher):
///     GU's native sheathed locomotion checks `isLocal` (`0x27bcd0`) at `0x2e5ac0`, `0x2e61ac`,
///     `0x2e63fc`, `0x2e6444`, and `0x2e77c4` to steer and exit sprint `(2, 2)`. `0-mhgu-sdk`'s
///     `HunterPartyV1` only overrides `0x27bcd0` at 4 command-table call sites, so `ActiveSdkSimulated`
///     Rastas (Leila/Graham/Taunie Li) previously locked heading and sprinted straight into walls.
///     Granting Scoped `isLocal` strictly inside `0x2e5810` fixes steering & sprint-stop without
///     ever setting `PL_FLAGS |= 1` during custom weapon controllers, HUD, camera, or packets.
#[forge::hook(offset = 0x2e5810)]
unsafe fn u_player_act_move(actor: u32) -> u32 {
    let active = ACTIVE_RASTA_TICK.load(Ordering::Relaxed);
    if active != 0 && active == actor {
        let prev_flags = unsafe { read_u32(actor + PL_FLAGS) };
        if (prev_flags & 1) == 0 {
            unsafe { write_u32(actor + PL_FLAGS, prev_flags | 1) };
            let ret = original!(actor);
            let cur_flags = unsafe { read_u32(actor + PL_FLAGS) };
            unsafe { write_u32(actor + PL_FLAGS, cur_flags & !1) };
            return ret;
        }
    }
    original!(actor)
}

// ============================================================================
// Plugin Entry Point
// ============================================================================

#[forge::entry]
fn start() {
    let base = forge::mem::text_addr();
    forge::install_hook!(base, u_player_quest_move);
    forge::install_hook!(base, u_player_quest_poll_input);
    forge::install_hook!(base, u_player_quest_modify_health);
    forge::install_hook!(base, u_player_quest_trigger_faint);
    forge::install_hook!(base, s_stage_trigger_area_transition);
    forge::install_hook!(base, u_player_quest_dtor);
    forge::install_hook!(base, cequip_get_part_model);
    forge::install_hook!(base, u_player_request_load_part_model);
    forge::install_hook!(base, u_player_quest_load_command_tables);
    forge::install_hook!(base, u_player_quest_get_pouch_slot);
    forge::install_hook!(base, u_player_quest_get_pouch_item_count);
    forge::install_hook!(base, u_player_quest_consume_pouch_item);
    forge::install_hook!(base, s_item_modify_item);
    forge::install_hook!(base, s_enemy_is_player_untargetable);
    forge::install_hook!(base, s_camera_set_target);
    forge::install_hook!(base, u_quest_camera_update);
    forge::install_hook!(base, s_hit_apply_hunter_hit);
    forge::install_hook!(base, u_player_act_move);
    hud::install(base);
    box_menu::install(base);

    let _wm = unsafe { core::ptr::read_volatile(&AUTHOR_WATERMARK[0]) }
        ^ unsafe { core::ptr::read_volatile(&AUTHOR_WATERMARK_OBF[0]) };
    forge::log::prelude::error!(
        "[legend_rasta] v1.4 initialized by zeph (sig={:#x}): MHF-Z Legend Rasta assistant hunter plugin active (solo quests + House/Prep Item Box menu)",
        _wm
    );
}
