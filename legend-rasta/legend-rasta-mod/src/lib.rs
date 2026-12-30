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
mod custom;
mod equip;
mod hud;
mod imgui_ui;
mod offsets;
mod party;
mod presets;
mod styles;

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
    area_entry: ai::AreaEntryPoint,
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
            area_entry: ai::AreaEntryPoint::empty(),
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
        let mut active_count = 0usize;
        let mut no_aggro_mask = 0u8;
        let mut targetable_mask = 0u8;
        for i in 0..MAX_RASTA_SLOTS {
            let a = self.brains[i].actor;
            ACTIVE_RASTA_ACTORS[i].store(a, Ordering::Relaxed);
            if a != 0 {
                active_count += 1;
                let bit = 1u8 << (i + 1);
                let recovering = self.brains[i].state == ai::AiState::RecoverDown;
                if !self.cfg.draw_aggro || recovering {
                    no_aggro_mask |= bit;
                } else {
                    targetable_mask |= bit;
                }
            }
        }
        RASTA_NO_AGGRO_MASK.store(no_aggro_mask, Ordering::Relaxed);
        RASTA_TARGETABLE_MASK.store(targetable_mask, Ordering::Relaxed);
        let dmg_pct = self.cfg.effective_damage_dealt_pct(active_count) as u32;
        ACTIVE_RASTA_DMG_PCT.store(dmg_pct, Ordering::Relaxed);
    }

    unsafe fn reset_quest(&mut self, base: u32) {
        self.quest_local_actor = 0;
        self.quest_frames = 0.0;
        self.preload_frames = 0.0;
        self.spawn_stagger_frames = 0.0;
        self.party_heal_lockout = 0.0;
        self.next_spawn_idx = 0;
        self.spawn_phase = SpawnPhase::Idle;
        for i in 0..MAX_RASTA_SLOTS {
            self.brains[i].clear();
            ACTIVE_RASTA_ACTORS[i].store(0, Ordering::Relaxed);
        }
        self.engagement.reset();
        self.area_entry.reset();
        HAS_ACTIVE_RASTAS.store(false, Ordering::Relaxed);
        ACTIVE_RASTA_DMG_PCT.store(100, Ordering::Relaxed);
        DISPATCH_RASTA_DAMAGE_PCT.store(100, Ordering::Relaxed);
        RASTA_NO_AGGRO_MASK.store(0, Ordering::Relaxed);
        RASTA_TARGETABLE_MASK.store(0, Ordering::Relaxed);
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
            // Ensure any Village/House/Hub Live 3D Preview is restored before quest load!
            unsafe { custom::ensure_player_restored(base) };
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

            let planned_count = (0..core::cmp::min(self.cfg.count, MAX_RASTA_SLOTS))
                .filter(|&i| self.cfg.slots[i].enabled)
                .count();
            self.spawn_phase = SpawnPhase::WaitingDelay;
            forge::log::prelude::error!(
                "[legend_rasta] solo quest started (local={:#x}, ini={}, count={}, power={}, dmg_dealt={}%, dmg_taken={}%, recover={:.0}s, max_heals={}, draw_aggro={}, auto_lvl={})",
                local_actor,
                self.cfg_from_file,
                planned_count,
                self.cfg.power_tier.key_str(),
                self.cfg.effective_damage_dealt_pct(planned_count),
                self.cfg.effective_damage_taken_pct(),
                self.cfg.effective_recover_frames() / 30.0,
                self.cfg.effective_max_heals(),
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
        unsafe {
            self.engagement.update(base, local_actor, dt);
            self.area_entry.update(local_actor, dt);
        }
        if HAS_ACTIVE_RASTAS.load(Ordering::Relaxed) {
            self.sync_no_aggro_mask();
        }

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
                    let mut wt = lo.weapon_type;
                    if lo.is_custom_rasta {
                        let prof = unsafe { custom::get_profile(base) };
                        if prof.has_equip_snapshot != 0 {
                            wt = prof.weapon_type;
                        }
                    }
                    match unsafe {
                        self.archives
                            .preload_weapon_archives(base, wt, lo.style)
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

                    let mut lo = self.cfg.slots[idx];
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
                            &mut lo,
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
/// Lock-free live AI Rasta actor pointers (`slots 1..=3`) for zero-overhead hit attribution.
static ACTIVE_RASTA_ACTORS: [AtomicU32; MAX_RASTA_SLOTS] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
];
/// Active AI Rasta damage multiplier percentage (`1..=200`, dynamically scaled by PowerTier & count).
static ACTIVE_RASTA_DMG_PCT: AtomicU32 = AtomicU32::new(100);
/// Scoped damage percentage active during the current `0x170968` hit-to-monster dispatch (`100` = untouched).
static DISPATCH_RASTA_DAMAGE_PCT: AtomicU32 = AtomicU32::new(100);

#[inline(always)]
fn is_active_rasta_actor(actor: u32) -> bool {
    if actor == 0 {
        return false;
    }
    ACTIVE_RASTA_ACTORS[0].load(Ordering::Relaxed) == actor
        || ACTIVE_RASTA_ACTORS[1].load(Ordering::Relaxed) == actor
        || ACTIVE_RASTA_ACTORS[2].load(Ordering::Relaxed) == actor
}
/// Bitmask of AI Rasta slots (`bit 1..=3`) currently hidden from monster aggro/targeting (`draw_aggro = 0` or `RecoverDown`).
static RASTA_NO_AGGRO_MASK: AtomicU8 = AtomicU8::new(0);
/// Bitmask of active standing AI Rasta slots (`bit 1..=3`) explicitly exposed to monster aggro/targeting (`draw_aggro = 1`).
static RASTA_TARGETABLE_MASK: AtomicU8 = AtomicU8::new(0);

/// Applies a live F10 ImGui toggle of `draw_aggro` immediately during an active quest.
pub fn set_live_draw_aggro(draw_aggro: bool) {
    let mgr = unsafe { MANAGER.get_mut() };
    mgr.cfg.draw_aggro = draw_aggro;
    if HAS_ACTIVE_RASTAS.load(Ordering::Relaxed) {
        mgr.sync_no_aggro_mask();
    }
}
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

/// Private per-slot virtual item pouch entry for real MHGU Lifepowder (`0x1f`) and
/// Dust of Life (`0x20`) usage (`flag == 2`), giving authentic animations, sparkling dust
/// clouds, SFX, and zero consumption of the human player's real item pouch.
static VIRTUAL_ITEM_POUCH: SyncCell<[VirtualPouchSlot; 4]> = SyncCell::new([
    VirtualPouchSlot { item_id: ITEM_LIFEPOWDER, count: 3 }; 4
]);

#[inline]
unsafe fn active_rasta_support_item(actor: u32) -> u16 {
    if actor == 0 || !HAS_ACTIVE_RASTAS.load(Ordering::Relaxed) {
        return 0;
    }
    let mgr = unsafe { MANAGER.get_mut() };
    mgr.find_brain_index(actor)
        .map_or(0, |idx| mgr.brains[idx].support_item_id)
}

#[inline]
unsafe fn play_heal_sparkle_vfx(actor: u32) {
    if actor == 0 {
        return;
    }
    let vtbl = unsafe { read_u32(actor) };
    if vtbl != 0 {
        let fn_addr = unsafe { read_u32(vtbl + 0x5c0) };
        if fn_addr != 0 {
            let vfx_fn: unsafe extern "C" fn(u32, u32) =
                unsafe { core::mem::transmute(fn_addr as usize) };
            unsafe { vfx_fn(actor, VFX_HEAL_SPARKLE) };
        }
    }
}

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
    sample.arts = brain.pending_arts & 7;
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
    // Verified from `uPlayerQuest::move` (`0x29b65c..0x29b6b4`):
    //   1. `uPlayerBase::move (0x27b9c8)` advances `PL_LOAD_STATE` (`0 -> 1 -> 3`) FIRST!
    //      - State 0 calls `loadQuestResources (0x29a330)`, which checks `isLocal == 1` at `0x29a394`
    //        before mounting `com_m`, `wXX_m`, `com_m{style}` (slot 5), and `wXX_m{style}` (slot 6)!
    //      - State 1->3 calls `loadQuestResourcesFinish (0x29a498)`, which checks `isLocal == 1` at
    //        `0x29a61c`/`0x29a6d8` (hitboxes) and `0x29a7bc -> 0x2878a0` (Hunter Arts gauges & cmds)!
    //   2. ONLY AFTER `PL_LOAD_STATE == 3` does `0x29b6a8` call `0x29b7d4` and set `PL_INIT_STATE = 1`!
    // Therefore `LoadingWithLocal` MUST run while `PL_LOAD_STATE < 3` (BEFORE `PL_INIT_STATE` flips to 1!),
    // and immediately clear the harmless `PL_ACTION_LOCK` set by `0x29b7d4 -> 0x2ae510(actor, 1)`.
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
            if splayer == 0 || local_actor == 0 || local_actor != mgr.quest_local_actor {
                (RastaTickMode::NotRasta, 0, 0)
            } else if !load_done {
                // Run the entire `PL_LOAD_STATE: 0 -> 1 -> 3` loading phase with Scoped `isLocal = 1`
                // so ALL Rastas (native & SDK extended) load `com_m{style}`, `wXX_m{style}`, hitboxes,
                // and Hunter Arts (`0x2878a0`) cleanly!
                (RastaTickMode::LoadingWithLocal, 0, 0)
            } else if !init_done {
                (RastaTickMode::NotRasta, 0, 0)
            } else {
                // Re-place near local player & refresh style command tables once right after
                // `0x29a330`/`0x29a498`/`0x29b7d4` finish initializing.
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
                        if !is_sdk_ext {
                            let prev = read_u32(actor + PL_FLAGS);
                            write_u32(actor + PL_FLAGS, prev | 1);
                            let load_cmds: unsafe extern "C" fn(u32) =
                                core::mem::transmute((base + OFF_LOAD_CMD_TABLES) as usize);
                            load_cmds(actor);
                            let now = read_u32(actor + PL_FLAGS);
                            write_u32(actor + PL_FLAGS, now & !1);
                        }
                        let live_style = get_actor_hunting_style(actor);
                        let com_cmd = read_u32(actor + PL_COMMON_CMD_TBL);
                        let wpn_cmd = read_u32(actor + PL_WEAPON_CMD_TBL);
                        let a0 = read_i16(actor + PL_ART_GAUGE_MAX);
                        let a1 = read_i16(actor + PL_ART_GAUGE_MAX + 2);
                        let a2 = read_i16(actor + PL_ART_GAUGE_MAX + 4);
                        forge::log::prelude::error!(
                            "[legend_rasta] slot {} '{}' ready: style={} (cfg={}) com_cmd={:#x} wpn_cmd={:#x} art_max=[{},{},{}]",
                            mgr.brains[idx].slot,
                            mgr.brains[idx].loadout.name_str(),
                            live_style,
                            mgr.brains[idx].loadout.style,
                            com_cmd,
                            wpn_cmd,
                            a0,
                            a1,
                            a2
                        );
                    }
                }
                let cfg_copy = mgr.cfg;
                let mut lockout = mgr.party_heal_lockout;
                let any_mate_supporting = (0..MAX_RASTA_SLOTS).any(|j| {
                    j != idx
                        && mgr.brains[j].actor != 0
                        && mgr.brains[j].state == ai::AiState::Support
                });
                let area_entry = mgr.area_entry;
                let heal = unsafe {
                    mgr.brains[idx].think(
                        base,
                        splayer,
                        local_actor,
                        &cfg_copy,
                        &mut lockout,
                        any_mate_supporting,
                        &mgr.engagement,
                        &area_entry,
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
                let using_sheathed_item = mgr.brains[idx].support_item_id != 0
                    && unsafe { (read_u8(actor + PL_WEAPON_DRAWN) & 1) == 0 };
                let mode = if is_sdk_ext && !using_sheathed_item {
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
        unsafe {
            write_u32(actor + PL_FLAGS, cur_flags & !1);
            // If `0x29a498 -> 0x29b7d4 -> 0x2ae510(actor, 1)` completed on this frame, clear
            // the intro action lock immediately so the Rasta can move on the very next frame.
            if read_u32(actor + PL_LOAD_STATE) == 3 {
                write_u32(actor + PL_ACTION_LOCK, 0);
                write_f32(actor + PL_INPUT_LOCK_TIMER, 0.0);
            }
        }
        return ret;
    }

    if tick_mode == RastaTickMode::ActiveSdkSimulated {
        // Apply any deferred Lifepowder / Dust of Life heal + native green sparkle VFX on local player.
        if heal_local_amount > 0 && heal_local_target != 0 {
            let modify_health_fn: unsafe extern "C" fn(u32, i32, u32) -> u32 =
                unsafe { core::mem::transmute((base + OFF_MODIFY_HEALTH) as usize) };
            unsafe {
                modify_health_fn(heal_local_target, heal_local_amount, 0);
                play_heal_sparkle_vfx(heal_local_target);
            }
        }

        // Keep simulated Rastas free of intro/action/area-exit/command-ban locks and ensure Standing
        // Idle command table (#1000) is bound if still null (`mhgu-sdk`'s `0x27bcd0` hook grants
        // command loading/dispatch to `Role::Simulated` without ever setting `PL_FLAGS |= 1`).
        let mash_status_local = unsafe {
            write_u32(actor + PL_ACTION_LOCK, 0);
            write_f32(actor + PL_INPUT_LOCK_TIMER, 0.0);
            let env = read_u32(actor + PL_ENV_FLAGS);
            if (env & 0x0000_2020) != 0 {
                write_u32(actor + PL_ENV_FLAGS, env & !0x0000_2020);
            }
            let act_hi = read_u32(actor + PL_ACT_FLAGS_HI);
            if (act_hi & 0x0000_0400) != 0 {
                write_u32(actor + PL_ACT_FLAGS_HI, act_hi & !0x0000_0400);
            }
            if read_f32(actor + PL_RESTRICT_CMD_TIMER) > 0.0 {
                write_f32(actor + PL_RESTRICT_CMD_TIMER, 0.0);
            }
            let cmd_lock = read_f32(actor + PL_CMD_LOCK_TIMER);
            if !cmd_lock.is_finite() || cmd_lock > 20.0 {
                write_f32(actor + PL_CMD_LOCK_TIMER, 0.0);
            }
            if read_u32(actor + PL_COMMON_CMD_TBL) == 0 || read_u32(actor + PL_WEAPON_CMD_TBL) == 0 {
                let load_cmds: unsafe extern "C" fn(u32) =
                    core::mem::transmute((base + OFF_LOAD_CMD_TABLES) as usize);
                load_cmds(actor);
            }
            let cur_grp = read_u16(actor + PL_ACTION_GROUP);
            let cur_slt = read_u16(actor + PL_ACTION_SLOT);
            if read_u32(actor + PL_ACTIVE_CMD_TBL) == 0 && cur_grp == 1 && cur_slt == 0 {
                let set_cmd: unsafe extern "C" fn(u32, u32, u32) =
                    core::mem::transmute((base + OFF_SET_CMD_TABLE) as usize);
                set_cmd(actor, 1000, 0);
            }
            // MHGU's native Stun/Sleep/Snowman/Bind mash-out check (`0x27f590`) requires
            // `PL_FLAGS & 1 != 0`. Temporarily enable bit 0 ONLY while trapped in a Group 64
            // mash-out status so SDK extended-weapon/style Rastas break stun cleanly too!
            ai::is_mash_status_action(cur_grp, cur_slt)
        };

        ACTIVE_RASTA_TICK.store(actor, Ordering::Relaxed);
        let prev_flags = unsafe { read_u32(actor + PL_FLAGS) };
        if mash_status_local {
            unsafe { write_u32(actor + PL_FLAGS, prev_flags | 1) };
        }
        unsafe {
            ensure_rasta_stamina_ready(actor);
            ensure_bowgun_ammo_ready(base, actor);
        }
        let ret = original!(actor);
        if mash_status_local {
            let now_flags = unsafe { read_u32(actor + PL_FLAGS) };
            unsafe { write_u32(actor + PL_FLAGS, now_flags & !1) };
        }
        ACTIVE_RASTA_TICK.store(0, Ordering::Relaxed);
        return ret;
    }

    if tick_mode == RastaTickMode::ActiveAi {
        // Apply any deferred Lifepowder / Dust of Life heal + native green sparkle VFX on local player.
        if heal_local_amount > 0 && heal_local_target != 0 {
            let modify_health_fn: unsafe extern "C" fn(u32, i32, u32) -> u32 =
                unsafe { core::mem::transmute((base + OFF_MODIFY_HEALTH) as usize) };
            unsafe {
                modify_health_fn(heal_local_target, heal_local_amount, 0);
                play_heal_sparkle_vfx(heal_local_target);
            }
        }

        // Ensure intro/action/area-exit/command-ban locks never freeze our AI Rasta during its active tick.
        unsafe {
            write_u32(actor + PL_ACTION_LOCK, 0);
            write_f32(actor + PL_INPUT_LOCK_TIMER, 0.0);
            let env = read_u32(actor + PL_ENV_FLAGS);
            if (env & 0x0000_2020) != 0 {
                write_u32(actor + PL_ENV_FLAGS, env & !0x0000_2020);
            }
            let act_hi = read_u32(actor + PL_ACT_FLAGS_HI);
            if (act_hi & 0x0000_0400) != 0 {
                write_u32(actor + PL_ACT_FLAGS_HI, act_hi & !0x0000_0400);
            }
            if read_f32(actor + PL_RESTRICT_CMD_TIMER) > 0.0 {
                write_f32(actor + PL_RESTRICT_CMD_TIMER, 0.0);
            }
            let cmd_lock = read_f32(actor + PL_CMD_LOCK_TIMER);
            if !cmd_lock.is_finite() || cmd_lock > 20.0 {
                write_f32(actor + PL_CMD_LOCK_TIMER, 0.0);
            }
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
            // Maintain full stamina (0x29de60 skips regen when isLocal==0 and AI cannot eat rations)
            // and ensure Bowgun Rastas (LBG/HBG) have valid virtual ammo selected & loaded.
            ensure_rasta_stamina_ready(actor);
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

    let (pad, pending_arts): (VirtualPad, u32) = {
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
                (mgr.brains[idx].pad, mgr.brains[idx].pending_arts & 7)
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

    // Apply Hunter Art trigger request (`PL_ARTS_REQ`) for standalone non-SDK Rastas as well.
    if pending_arts != 0 {
        unsafe { write_u32(actor + PL_ARTS_REQ, pending_arts) };
    }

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
                let dmg_taken_pct = cfg.effective_damage_taken_pct();
                if delta < 0 {
                    if mgr.brains[idx].state == ai::AiState::RecoverDown || dmg_taken_pct <= 0 {
                        HealthDecision::Block
                    } else {
                        let mut adj = (delta * dmg_taken_pct) / 100;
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
///     - `flag == 0`: Redirects Bowgun Rasta ammo pouch lookups to their private virtual ammo pouch.
///     - `flag == 2`: Supplies real `ITEM_LIFEPOWDER` (`0x1f`) / `ITEM_DUST_OF_LIFE` (`0x20`)
///       during `AiState::Support` so Rastas execute the authentic MHGU item-use animation & VFX!
#[forge::hook(offset = 0x287fec)]
unsafe fn u_player_quest_get_pouch_slot(actor: u32, slot: u32, flag: u32) -> u32 {
    let active = ACTIVE_RASTA_TICK.load(Ordering::Relaxed);
    if active != 0 && active == actor {
        if flag == 2 {
            let item_id = unsafe { active_rasta_support_item(actor) };
            if item_id != 0 {
                if slot == 0 {
                    let slot_idx = (unsafe { read_u8(actor + PL_SLOT_INDEX) } as usize).min(3);
                    let vp = unsafe { VIRTUAL_ITEM_POUCH.get_mut() };
                    vp[slot_idx] = VirtualPouchSlot { item_id, count: 3 };
                    return (&mut vp[slot_idx] as *mut VirtualPouchSlot) as u32;
                }
                return 0;
            }
        }
        if flag == 0 && unsafe { actor_is_bowgun(actor) } {
            if slot == 0 {
                let slot_idx = (unsafe { read_u8(actor + PL_SLOT_INDEX) } as usize).min(3);
                let vp = unsafe { VIRTUAL_BOWGUN_POUCH.get_mut() };
                vp[slot_idx].count = 99;
                return (&mut vp[slot_idx] as *mut VirtualPouchSlot) as u32;
            }
            return 0;
        }
    }
    original!(actor, slot, flag)
}

/// 10b. `uPlayerQuest::getPouchItemCount` (`0x28802c`):
///      Returns virtual counts for Bowgun Rasta ammo (`flag == 0`) and Lifepowder/Dust of Life
///      (`flag == 2`) without ever reading or depleting the human player's pouch.
#[forge::hook(offset = 0x28802c)]
unsafe fn u_player_quest_get_pouch_item_count(actor: u32, item_id: u32, flag: u32) -> u32 {
    let active = ACTIVE_RASTA_TICK.load(Ordering::Relaxed);
    if active != 0 && active == actor {
        if flag == 2 {
            let sup_id = unsafe { active_rasta_support_item(actor) };
            if sup_id != 0 {
                return if (item_id as u16) == sup_id { 3 } else { 0 };
            }
        }
        if flag == 0 && unsafe { actor_is_bowgun(actor) } {
            let slot_idx = (unsafe { read_u8(actor + PL_SLOT_INDEX) } as usize).min(3);
            let vp = unsafe { VIRTUAL_BOWGUN_POUCH.get_mut() };
            let id = item_id as u16;
            if id == vp[slot_idx].item_id || id == ITEM_NORMAL_S_LV1 || id == ITEM_NORMAL_S_LV2 {
                return 99;
            }
            return 0;
        }
    }
    original!(actor, item_id, flag)
}

/// 10c. `uPlayerQuest::getItemCount` (`0x28813c`):
///      Supplies virtual Lifepowder (`0x1f`) / Dust of Life (`0x20`) count during `AiState::Support`
///      so `0x2d9a6c` / `0x2d9c44` execute the complete powder animation & effects cleanly.
#[forge::hook(offset = 0x28813c)]
unsafe fn u_player_quest_get_item_count(actor: u32, item_id: u32) -> i32 {
    let active = ACTIVE_RASTA_TICK.load(Ordering::Relaxed);
    if active != 0 && active == actor {
        let sup_id = unsafe { active_rasta_support_item(actor) };
        if sup_id != 0 && (item_id as u16) == sup_id {
            return 3;
        }
    }
    original!(actor, item_id)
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

/// 13a. `sEnemy::updateUntargetableMask` (`0x692ac`):
///      In solo quests (`0x49624() != 1`), MHGU's native routine (`0x69370..0x6938c`) hardcodes
///      `*(u32*)(sEnemy + 0x25ac) = ~(1 << local_slot) = 0xFFFF_FFFE` every frame, marking slots
///      1..3 permanently untargetable! That caused all monster detection (`0xc3780`), hate
///      accumulation (`0xbb000`), and target scoring (`0x7f184`, `0xbb220`, `0xbc2e8`) to ignore
///      AI Rastas even when `draw_aggro = 1`. Clear the active standing Rasta bits here so solo
///      monsters target and switch aggro onto AI Rastas identically to multiplayer hunters.
#[forge::hook(offset = 0x692ac)]
unsafe fn s_enemy_update_untargetable_mask(mgr: u32) -> u32 {
    let ret = original!(mgr);
    if mgr != 0 && HAS_ACTIVE_RASTAS.load(Ordering::Relaxed) {
        let targetable = RASTA_TARGETABLE_MASK.load(Ordering::Relaxed) as u32;
        let no_aggro = RASTA_NO_AGGRO_MASK.load(Ordering::Relaxed) as u32;
        let cur = unsafe { read_u32(mgr + SENEMY_UNTARGETABLE_MASK) };
        let updated = (cur & !targetable) | no_aggro;
        if updated != cur {
            unsafe { write_u32(mgr + SENEMY_UNTARGETABLE_MASK, updated) };
        }
    }
    ret
}

/// 13b. `sEnemy::isPlayerUntargetable` (`0x6946c`, also tail-called by `0x49240`):
///      - When `draw_aggro = 0` or the Rasta is kneeling in `RecoverDown`, returns `1` (untargetable).
///      - When `draw_aggro = 1` and the Rasta is active & standing (and `sPlayer::getPlayerActive`
///        confirms the slot is populated), returns `0` (targetable) even before `0x692ac` ticks.
#[forge::hook(offset = 0x6946c)]
unsafe fn s_enemy_is_player_untargetable(mgr: u32, slot: u32) -> u32 {
    if slot >= 1 && slot < 4 {
        let bit = 1u8 << slot;
        if (RASTA_NO_AGGRO_MASK.load(Ordering::Relaxed) & bit) != 0 {
            return 1;
        }
        if (RASTA_TARGETABLE_MASK.load(Ordering::Relaxed) & bit) != 0 {
            let base = forge::mem::text_addr();
            let splayer = unsafe { get_splayer(base) };
            if splayer != 0 {
                let get_active: unsafe extern "C" fn(u32, u32) -> u32 =
                    unsafe { core::mem::transmute((base + OFF_GET_PLAYER_ACTIVE) as usize) };
                if unsafe { get_active(splayer, slot) } != 0 {
                    return 0;
                }
            }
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

/// Maintains full 150-bar stamina (`900.0`) and resets hunger decay (`21600.0`) for AI Rastas.
///
/// Root cause fixed in v2.2:
/// - `HunterPartyV1` (`ActiveSdkSimulated`) runs `uPlayerQuest::move` with `isLocal == 0`, so GU's
///   per-frame stamina regen (`0x29de60 -> 0x2a3e50`) bails out immediately at `0x2a3e64`, while
///   sheathed sprinting inside `u_player_act_move` (`0x2e5810`) grants Scoped `isLocal` and drains
///   `mStamina` (`actor + 0x13e0`) via `0x2e7358 -> 0x2a5ce4 -> 0x2a3e50` without ever regenerating,
///   causing `0x2e73f4` to immediately drop Rastas into exhausted panting `(1, 26)` as soon as they
///   sprint (and breaking `movement::has_stamina` / `guard.rs` stamina checks).
#[inline]
unsafe fn ensure_rasta_stamina_ready(actor: u32) {
    if actor == 0 {
        return;
    }
    unsafe {
        if read_f32(actor + PL_MAX_STAMINA) < 900.0 {
            write_f32(actor + PL_MAX_STAMINA, 900.0);
        }
        if read_f32(actor + PL_STAMINA) < 900.0 {
            write_f32(actor + PL_STAMINA, 900.0);
        }
        write_f32(actor + PL_HUNGER_TIMER, 21600.0);
    }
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
        unsafe { ensure_rasta_stamina_ready(actor) };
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

/// 17b. `uPlayerQuest::processPendingHit` (`0x2ee508`), `processEnvStatusHit` (`0x2cbb5c`), and
///      `actDamage` (`0x2b99d4`, group 64 damage/knockback/roar/dizzy/get-up dispatcher):
///      Root cause fixed in v2.3:
///      `ActiveSdkSimulated` Rastas (`sdk_ext_controller == true` — Leila Tonfa, Graham Magnet Spike,
///      Taunie Li Accel Axe, Extreme Style, Hagyoku Style, and Custom Rastas with SDK weapons/styles)
///      intentionally keep `PL_FLAGS & 1 == 0` during `uPlayerQuest::move` so `0-mhgu-sdk`'s
///      `HunterPartyV1` drives their weapon controllers cleanly. However, `0x2ee508` checks
///      `isLocal(actor)` (`0x27bcd0`) at `0x2ee56c` and `0x2ee6ec` (jumping straight to `0x2ee698`
///      and skipping ALL damage/guard/knockback when `isLocal == 0`), `0x2cbb5c` checks `isLocal`
///      at `0x2cbb64`, and group-64 damage recovery (`0x2b99d4`) checks `isLocal` 89 times for
///      knockdown landing and standing back up. Granting Scoped `isLocal` strictly inside these
///      three functions fixes damage immunity on ALL SDK-simulated Rastas while keeping `0-mhgu-sdk`'s
///      `guard::settle` (`0x2f0670`) working and never leaking `PL_FLAGS |= 1` to weapon controllers.
#[forge::hook(offset = 0x2ee508)]
unsafe fn u_player_process_pending_hit(actor: u32) -> u32 {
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

#[forge::hook(offset = 0x2cbb5c)]
unsafe fn u_player_process_env_status_hit(actor: u32) -> u32 {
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

#[forge::hook(offset = 0x2b99d4)]
unsafe fn u_player_act_damage(actor: u32) -> u32 {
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

/// 18. `uStage::move` (`0x518c08`, runs once per frame on the main game thread across Village,
///     House, Prep Area, Gathering Hub, and Quest):
///     Services deferred Forge ImGui save/capture requests and keeps the cached Squad & Custom
///     Rasta profile synchronized with MHGU savedata.
static QUEST_AUDIO_TICK: AtomicU32 = AtomicU32::new(0);
static RASTA_VOICE_LAST_TICK: [AtomicU32; 4] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
];
const RASTA_VOICE_COOLDOWN_TICKS: u32 = 45; // ~1.5s minimum gap between AI Rasta voice grunts

#[inline]
unsafe fn allow_rasta_voice_3d(actor: u32, bank_idx: u32) -> bool {
    if !HAS_ACTIVE_RASTAS.load(Ordering::Relaxed) || actor == 0 || bank_idx != 1 {
        return true;
    }
    let local = LOCAL_QUEST_ACTOR.load(Ordering::Relaxed);
    if local == 0 || actor == local {
        return true;
    }
    let slot = unsafe { read_u8(actor + PL_SLOT_INDEX) } as usize;
    if slot == 0 || slot >= 4 {
        return true;
    }
    let now = QUEST_AUDIO_TICK.load(Ordering::Relaxed);
    let prev = RASTA_VOICE_LAST_TICK[slot].load(Ordering::Relaxed);
    if now.wrapping_sub(prev) < RASTA_VOICE_COOLDOWN_TICKS {
        return false;
    }
    RASTA_VOICE_LAST_TICK[slot].store(now, Ordering::Relaxed);
    true
}

/// 18b. `sSound::requestPlayerSound` (`0x4ef6e4`, 2D non-positional local-only player audio):
///      Drops 2D non-positional sound/voice requests emitted by AI Rastas (`slot 1..=3`) while
///      running under Scoped `isLocal`, preventing loud 2D full-volume overlapping/echoing attack
///      voices (remote hunters should only emit 3D positional audio via `0x4ef7a4`/`0x4ef880`).
#[forge::hook(offset = 0x4ef6e4)]
unsafe fn s_sound_req_player_2d(
    ssound: u32,
    bank_idx: u32,
    se_id: u32,
    actor: u32,
    arg4: u32,
    arg5: u32,
) {
    if HAS_ACTIVE_RASTAS.load(Ordering::Relaxed) && actor != 0 {
        let local = LOCAL_QUEST_ACTOR.load(Ordering::Relaxed);
        if local != 0 && actor != local && unsafe { read_u8(actor + PL_SLOT_INDEX) } >= 1 {
            return;
        }
    }
    original!(ssound, bank_idx, se_id, actor, arg4, arg5);
}

/// 18c. `sSound::requestPlayerSound3D` (`0x4ef7a4`):
///      Throttles AI Rasta hunter voice bank (`bank_idx == 1`) requests so rapid attack chains
///      never stack overlapping/repeating voice grunts.
#[forge::hook(offset = 0x4ef7a4)]
unsafe fn s_sound_req_player_3d(
    ssound: u32,
    bank_idx: u32,
    se_id: u32,
    actor: u32,
    arg4: u32,
    arg5: u32,
    arg6: u32,
) {
    if !unsafe { allow_rasta_voice_3d(actor, bank_idx) } {
        return;
    }
    original!(ssound, bank_idx, se_id, actor, arg4, arg5, arg6);
}

/// 18d. `sSound::requestPlayerSoundBone3D` (`0x4ef880`):
///      Same per-slot voice debounce for bone-attached 3D hunter voice triggers.
#[forge::hook(offset = 0x4ef880)]
unsafe fn s_sound_req_player_bone_3d(
    ssound: u32,
    bank_idx: u32,
    se_id: u32,
    actor: u32,
    arg4: u32,
    arg5: u32,
    arg6: u32,
) {
    if !unsafe { allow_rasta_voice_3d(actor, bank_idx) } {
        return;
    }
    original!(ssound, bank_idx, se_id, actor, arg4, arg5, arg6);
}

/// 18e. `sSound::calcSoundCategory` (`0x4edefc`, invoked on `sSound::UpdateThread`):
///      Ensures AI Rasta sounds (`kind == 7 || kind == 9`, `actor != LOCAL_QUEST_ACTOR`, `slot >= 1`)
///      ALWAYS receive MHGU's `+100` remote-hunter attenuation offset even if `sSound::UpdateThread`
///      races with `u_player_quest_move`'s Scoped `PL_FLAGS |= 1` (preventing full-volume local
///      2D voice blasts from AI companions!). Lock-free and 100% thread-safe.
#[forge::hook(offset = 0x4edefc)]
unsafe fn s_sound_calc_category(ssound: u32, req: u32, base_id: i32) -> i32 {
    let out = original!(ssound, req, base_id);
    if HAS_ACTIVE_RASTAS.load(Ordering::Relaxed) && req != 0 && base_id >= 0 && out >= 0 {
        let kind = unsafe { read_u8(req + 2) };
        if kind == 7 || kind == 9 {
            let actor = unsafe { read_u32(req + 0x1c) };
            let local = LOCAL_QUEST_ACTOR.load(Ordering::Relaxed);
            if actor != 0 && local != 0 && actor != local {
                let slot = unsafe { read_u8(actor + PL_SLOT_INDEX) };
                if slot >= 1 && slot < 4 {
                    // `0x4edefc` adds +200 (flag) and +400 (quest bank), both multiples of 200,
                    // and adds +100 ONLY when `isLocal(actor) == 0`. If `(out % 200) == (base % 200)`,
                    // the +100 remote offset was skipped due to Scoped `isLocal` -> add it back!
                    if (out as u32) % 200 == (base_id as u32) % 200 {
                        return out + 100;
                    }
                }
            }
        }
    }
    out
}

/// 19a. `sHit::dispatchHunterToEnemy` (`0x170968`):
///      Scopes AI Rasta damage scaling cleanly per monster hit (covers ALL 14 native weapons,
///      Gunner ammo, Bow, Gunlance shells, CB phials, Hunter Arts, Tonfa, Magnet Spike, Accel Axe,
///      and Custom Rasta builds while leaving the human player's damage 100% untouched!).
#[forge::hook(offset = 0x170968)]
unsafe fn s_hit_dispatch_enemy(
    manager: u32,
    hit: u32,
    target: u32,
    point: u32,
    from: u32,
    to: u32,
    part: u32,
    flags: u32,
) -> u32 {
    if !HAS_ACTIVE_RASTAS.load(Ordering::Relaxed) || hit == 0 {
        return original!(manager, hit, target, point, from, to, part, flags);
    }
    let base = forge::mem::text_addr();
    if !unsafe { is_main_thread(base) } {
        return original!(manager, hit, target, point, from, to, part, flags);
    }
    let pct = ACTIVE_RASTA_DMG_PCT.load(Ordering::Relaxed);
    if pct == 100 {
        return original!(manager, hit, target, point, from, to, part, flags);
    }
    let mut scope_pct = 100u32;
    if unsafe { read_u8(hit + 109) } == 1 {
        let owner = unsafe { read_u32(hit + 12) };
        let local = LOCAL_QUEST_ACTOR.load(Ordering::Relaxed);
        if is_active_rasta_actor(owner) {
            scope_pct = pct;
        } else if owner != 0 && owner != local {
            let parent = unsafe { read_u32(owner + 48) };
            if is_active_rasta_actor(parent) {
                scope_pct = pct;
            }
        }
    }
    let prev = DISPATCH_RASTA_DAMAGE_PCT.swap(scope_pct, Ordering::Relaxed);
    let out = original!(manager, hit, target, point, from, to, part, flags);
    DISPATCH_RASTA_DAMAGE_PCT.store(prev, Ordering::Relaxed);
    out
}

/// 19b. `sHit::resolveAffinity` (`0x17885c`):
///      GU passes the exact resolved hunter `actor` for every melee/ranged/extended hit inside
///      `0x170968`, guaranteeing shell/projectile/bowgun/bow/kinsect hits owned by a Rasta also
///      receive the exact active AI damage multiplier (and human player hits always stay 100%).
#[forge::hook(offset = 0x17885c)]
unsafe fn s_hit_resolve_affinity(
    manager: u32,
    hit: u32,
    target: u32,
    part: u32,
    actor: u32,
    affinity: *mut f32,
) -> u32 {
    if HAS_ACTIVE_RASTAS.load(Ordering::Relaxed) && actor != 0 {
        let pct = ACTIVE_RASTA_DMG_PCT.load(Ordering::Relaxed);
        if pct != 100 {
            if is_active_rasta_actor(actor) {
                DISPATCH_RASTA_DAMAGE_PCT.store(pct, Ordering::Relaxed);
            } else if actor == LOCAL_QUEST_ACTOR.load(Ordering::Relaxed) {
                DISPATCH_RASTA_DAMAGE_PCT.store(100, Ordering::Relaxed);
            }
        }
    }
    original!(manager, hit, target, part, actor, affinity)
}

/// 19c. `uEnemy::queueDamage` (`0x9d6f8`):
///      Applies the active Rasta damage multiplier right before GU accumulates HP & part-flinch
///      damage on the monster — scaling both HP damage and part stagger cleanly together!
#[forge::hook(offset = 0x9d6f8)]
unsafe fn u_enemy_queue_damage(enemy: u32, part: u32, amount: i32, mode: i32) -> i32 {
    let mut adj = amount;
    if amount > 0 && HAS_ACTIVE_RASTAS.load(Ordering::Relaxed) {
        let pct = DISPATCH_RASTA_DAMAGE_PCT.load(Ordering::Relaxed);
        if pct != 100 {
            adj = ((amount.saturating_mul(pct as i32) + 50) / 100).max(1);
        }
    }
    original!(enemy, part, adj, mode)
}

#[forge::hook(offset = 0x518c08)]
unsafe fn u_stage_move(unit: u32) -> u32 {
    let ret = original!(unit);
    let base = forge::mem::text_addr();
    if unsafe { is_main_thread(base) } {
        QUEST_AUDIO_TICK.fetch_add(1, Ordering::Relaxed);
        unsafe {
            custom::process_deferred_requests(base);
            config::process_deferred_squad_save(base);
        }
    }
    ret
}

// ============================================================================
// Plugin Entry Point & Forge ImGui Overlay
// ============================================================================

#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[forge::imgui_render]
fn render_imgui() {
    imgui_ui::render();
}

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
    forge::install_hook!(base, u_player_quest_get_item_count);
    forge::install_hook!(base, u_player_quest_consume_pouch_item);
    forge::install_hook!(base, s_item_modify_item);
    forge::install_hook!(base, s_enemy_update_untargetable_mask);
    forge::install_hook!(base, s_enemy_is_player_untargetable);
    forge::install_hook!(base, s_camera_set_target);
    forge::install_hook!(base, u_quest_camera_update);
    forge::install_hook!(base, s_hit_apply_hunter_hit);
    forge::install_hook!(base, u_player_act_move);
    forge::install_hook!(base, u_player_process_pending_hit);
    forge::install_hook!(base, u_player_process_env_status_hit);
    forge::install_hook!(base, u_player_act_damage);
    forge::install_hook!(base, s_sound_req_player_2d);
    forge::install_hook!(base, s_sound_req_player_3d);
    forge::install_hook!(base, s_sound_req_player_bone_3d);
    forge::install_hook!(base, s_sound_calc_category);
    forge::install_hook!(base, s_hit_dispatch_enemy);
    forge::install_hook!(base, s_hit_resolve_affinity);
    forge::install_hook!(base, u_enemy_queue_damage);
    forge::install_hook!(base, u_stage_move);
    hud::install(base);
    box_menu::install(base);

    let _wm = unsafe { core::ptr::read_volatile(&AUTHOR_WATERMARK[0]) }
        ^ unsafe { core::ptr::read_volatile(&AUTHOR_WATERMARK_OBF[0]) };
    forge::log::prelude::error!(
        "[legend_rasta] v2.7 initialized by zeph (sig={:#x}): MHF-Z Legend Rasta (Capture Quest Fix + Style/Arts Loading Fix + HBG Draw Loop Fix + Stun Auto-Mash Fix)",
        _wm
    );
}
