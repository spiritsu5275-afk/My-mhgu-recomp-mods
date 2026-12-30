//! MHF-Z Legend Rasta 6-state AI controller driving real `uPlayerQuest` actors via
//! MHGU's native virtual gamepad (`sPad`) injection.
//!
//! States (modeled directly on MHF-Z `0x113b7e00..0x113ca000`):
//! - `IdleFollow`: follow the human hunter in formation when no large monster is in the area.
//! - `Approach`: sprint / close distance to the active monster with slot-staggered flanking.
//! - `Combat`: execute weapon-specific draw, combo, charge/spirit/demon, guard, and evade loops.
//! - `Support`: trigger MHF-Z Lifepowder party healing (Flora/Chilka) and self-recovery.
//! - `AreaFollow`: detect when the local player changes zone and follow after a natural delay.
//! - `RecoverDown`: MHF-Z no-cart recovery state after absorbing a lethal hit.

use crate::config::GlobalConfig;
use crate::equip::{
    place_at_area_entry, place_near_local, reset_stuck_action_in_place, settle_airborne_in_place,
};
use crate::offsets::*;
use crate::presets::{RastaLoadout, RastaRole};
use crate::styles::StyleChoice;

/// Full stick tilt required by `getStickTier (0x27e608)` to return tier 2 (`> 109`),
/// which `Idle -> Run (0x2b95d8)` requires (`cmp r0, #1; bgt`).
const STICK_FULL: u32 = 127;

/// Returns true when `(act_grp, act_slt)` is an MHGU Group 64 status-lock action that supports
/// native button/stick mashing (`0x27f590`):
/// - `26`: Stun / Dizzy (`0x2bcfd0`, 4 stages x 750f = 100s without mashing!)
/// - `29`: Sleep (`0x2bd6c8`)
/// - `30..=32 | 113 | 114`: Snowman / Mud / Web / Bones (`0x2bd938`)
/// - `66 | 68 | 73`: Bind / Bubble / Trapped (`0x2bb990`)
/// - `42 | 56 | 105 | 124`: Monster Pin (`0x2bf6dc` / `0x2c0420`)
#[inline]
pub const fn is_mash_status_action(act_grp: u16, act_slt: u16) -> bool {
    act_grp == 64
        && matches!(
            act_slt,
            26 | 29 | 30 | 31 | 32 | 42 | 56 | 66 | 68 | 73 | 105 | 113 | 114 | 124
        )
}

#[derive(Copy, Clone, Eq, PartialEq)]
pub enum AiState {
    IdleFollow,
    Approach,
    Combat,
    Support,
    AreaFollow,
    RecoverDown,
}

/// Records the exact doorway / landing spot where the human player entered the current area so
/// AI teammates arriving across an area transition spawn at the zone entrance and run in naturally
/// instead of teleporting beside the player in mid-room!
#[derive(Copy, Clone)]
pub struct AreaEntryPoint {
    pub area: u8,
    pub pos: [f32; 3],
    pub floor_y: f32,
    pub yaw: u16,
    pub valid: bool,
    pub grounded_locked: bool,
    pub settle_frames: f32,
}

impl AreaEntryPoint {
    pub const fn empty() -> Self {
        Self {
            area: 0xFF,
            pos: [0.0; 3],
            floor_y: 0.0,
            yaw: 0,
            valid: false,
            grounded_locked: false,
            settle_frames: 0.0,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::empty();
    }

    /// Updates the doorway entry point whenever `local_actor` enters a new area.
    /// For normal flat doorways, locks immediately on frame 1; for drop-in arenas (e.g. Ingle
    /// Isle Area 1), waits up to 3s for the player's first grounded touchdown so arriving Rastas
    /// never spawn mid-air.
    pub unsafe fn update(&mut self, local_actor: u32, dt: f32) {
        if local_actor == 0 {
            return;
        }
        let area = unsafe { read_u8(local_actor + PL_AREA) };
        let lx = unsafe { read_f32(local_actor + PL_POS_X) };
        let ly = unsafe { read_f32(local_actor + PL_POS_Y) };
        let lz = unsafe { read_f32(local_actor + PL_POS_Z) };
        if !lx.is_finite() || !ly.is_finite() || !lz.is_finite() {
            return;
        }
        let lfloor = unsafe { read_f32(local_actor + PL_FLOOR_Y) };
        let lyaw = unsafe { read_u16(local_actor + PL_MODEL_YAW) };
        let air_flag = (unsafe { read_u8(local_actor + PL_WEAPON_DRAWN) } & PL_AIRBORNE_BIT) != 0;
        let grounded = (!lfloor.is_finite() || (ly - lfloor).abs() <= 85.0) && !air_flag;

        if !self.valid || self.area != area {
            self.area = area;
            self.pos = [lx, ly, lz];
            self.floor_y = if lfloor.is_finite() { lfloor } else { ly };
            self.yaw = lyaw;
            self.valid = true;
            self.grounded_locked = grounded;
            self.settle_frames = if grounded { 0.0 } else { 90.0 };
        } else if !self.grounded_locked {
            if self.settle_frames > 0.0 {
                self.settle_frames = (self.settle_frames - dt).max(0.0);
            }
            if grounded || self.settle_frames <= 0.0 {
                self.pos = [lx, ly, lz];
                self.floor_y = if lfloor.is_finite() { lfloor } else { ly };
                self.yaw = lyaw;
                self.grounded_locked = true;
            }
        }
    }
}

#[derive(Copy, Clone)]
pub struct VirtualPad {
    pub held: u32,
    pub pressed: u32,
    pub released: u32,
    pub stick_angle: u16,
    pub stick_strength: u32,
}

impl VirtualPad {
    pub const fn neutral() -> Self {
        Self {
            held: 0,
            pressed: 0,
            released: 0,
            stick_angle: 0,
            stick_strength: 0,
        }
    }
}

#[derive(Copy, Clone)]
pub struct TargetInfo {
    pub slot_idx: usize,
    pub pos: [f32; 3],
    pub dist_sq: f32,
    pub dist: f32,
    pub hp: i32,
    pub max_hp: i32,
    pub capture_target: bool,
}

#[derive(Copy, Clone)]
struct EnemyEngageSlot {
    em_ptr: u32,
    area: u8,
    baseline_hp: i32,
    engaged: bool,
    away_frames: f32,
    local_atk_frames: f32,
}

impl EnemyEngageSlot {
    const fn empty() -> Self {
        Self {
            em_ptr: 0,
            area: 0xFF,
            baseline_hp: 0,
            engaged: false,
            away_frames: 0.0,
            local_atk_frames: 0.0,
        }
    }
}

/// Tracks per-monster engagement so Legend Rastas wait until the human player engages
/// (hits the monster, executes weapon attacks near it, or takes damage in the same area)
/// before attacking, and automatically resets when a monster changes zones (preserving sleep-bombing).
pub struct EngagementTracker {
    slots: [EnemyEngageSlot; MAX_ENEMY_SLOTS],
    prev_local_hp: i16,
    local_hurt_frames: f32,
}

impl EngagementTracker {
    pub const fn new() -> Self {
        Self {
            slots: [EnemyEngageSlot::empty(); MAX_ENEMY_SLOTS],
            prev_local_hp: 0,
            local_hurt_frames: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.slots = [EnemyEngageSlot::empty(); MAX_ENEMY_SLOTS];
        self.prev_local_hp = 0;
        self.local_hurt_frames = 0.0;
    }

    #[inline]
    pub fn is_engaged(&self, slot_idx: usize) -> bool {
        slot_idx < MAX_ENEMY_SLOTS && self.slots[slot_idx].engaged
    }

    pub unsafe fn update(&mut self, base: u32, local_actor: u32, dt: f32) {
        if local_actor == 0 {
            return;
        }
        let local_hp = unsafe { read_i16(local_actor + PL_HEALTH) };
        if self.prev_local_hp > 0 && local_hp < self.prev_local_hp {
            self.local_hurt_frames = 30.0;
        }
        self.prev_local_hp = local_hp;
        if self.local_hurt_frames > 0.0 {
            self.local_hurt_frames = (self.local_hurt_frames - dt).max(0.0);
        }

        let roster = unsafe { get_senemy(base) };
        if roster == 0 || (unsafe { read_u8(roster + ENEMY_ROSTER_ACTIVE) } & 1) == 0 {
            return;
        }

        let local_area = unsafe { read_u8(local_actor + PL_AREA) };
        let lx = unsafe { read_f32(local_actor + PL_POS_X) };
        let lz = unsafe { read_f32(local_actor + PL_POS_Z) };
        let local_drawn = unsafe { (read_u8(local_actor + PL_WEAPON_DRAWN) & 1) != 0 };
        let local_act_group = unsafe { read_u16(local_actor + PL_ACTION_GROUP) };
        // Weapon combat actions use action_group >= 3 (groups 1 & 2 are idle/walk/run/sheathe/roll).
        let player_attacking = local_drawn && local_act_group >= 3;

        for idx in 0..MAX_ENEMY_SLOTS {
            let em = unsafe { read_u32(roster + ENEMY_ROSTER_ARR + (idx as u32) * 4) };
            let st = if em != 0 {
                unsafe { read_u32(em + EM_STATUS_PTR) }
            } else {
                0
            };
            let valid = em != 0
                && st != 0
                && unsafe { read_u8(em + EM_INIT_FLAG) } != 0
                && unsafe { read_u8(em + EM_STATE_FLAG) } == 1
                && unsafe { read_u8(st + EM_ST_ALIVE) } != 0
                && unsafe { read_i32(st + EM_ST_HP) } > 0;

            let slot = &mut self.slots[idx];
            if !valid {
                *slot = EnemyEngageSlot::empty();
                continue;
            }

            let em_area = unsafe { read_u8(em + EM_AREA) };
            let cur_hp = unsafe { read_i32(st + EM_ST_HP) };

            if slot.em_ptr != em {
                *slot = EnemyEngageSlot {
                    em_ptr: em,
                    area: em_area,
                    baseline_hp: cur_hp,
                    engaged: false,
                    away_frames: 0.0,
                    local_atk_frames: 0.0,
                };
                continue;
            }

            // Monster fled/moved to a new zone (e.g., limping to sleep): reset engagement so
            // Rastas wait for the player's opening / sleep-bombing in the new zone too!
            if slot.area != em_area {
                slot.area = em_area;
                slot.baseline_hp = cur_hp;
                slot.engaged = false;
                slot.away_frames = 0.0;
                slot.local_atk_frames = 0.0;
                continue;
            }

            if em_area != local_area {
                slot.away_frames += dt;
                if slot.away_frames >= 90.0 {
                    slot.engaged = false;
                    slot.baseline_hp = cur_hp;
                    slot.local_atk_frames = 0.0;
                }
                continue;
            }

            slot.away_frames = 0.0;
            if slot.engaged {
                continue;
            }

            // Track upward HP regen (e.g. sleeping monster) so any player hit drops below baseline.
            if cur_hp > slot.baseline_hp {
                slot.baseline_hp = cur_hp;
            }

            let ex = unsafe { read_f32(st + EM_ST_POS_X) };
            let ez = unsafe { read_f32(st + EM_ST_POS_Z) };
            let dx = ex - lx;
            let dz = ez - lz;
            let local_dist = sqrtf(dx * dx + dz * dz);

            // 1. Player damaged monster (melee, bow/bowgun, bombs, throwing knives, etc.)
            if cur_hp < slot.baseline_hp {
                slot.engaged = true;
                continue;
            }
            // 2. Monster hurt the human player in the same area
            if self.local_hurt_frames > 0.0 && local_dist <= 1600.0 {
                slot.engaged = true;
                continue;
            }
            // 3. Human player actively executed weapon attack swings near the monster
            if player_attacking && local_dist <= 780.0 {
                slot.local_atk_frames += dt;
                if slot.local_atk_frames >= 12.0 {
                    slot.engaged = true;
                }
            } else if slot.local_atk_frames > 0.0 {
                slot.local_atk_frames = (slot.local_atk_frames - dt).max(0.0);
            }
        }
    }
}

pub struct RastaSlotBrain {
    pub actor: u32,
    pub slot: u32, // 1, 2, or 3
    pub loadout: RastaLoadout,
    /// True when spawned & input-driven via `0-mhgu-sdk`'s `mhgu::HunterPartyV1` (`Role::Simulated`).
    pub sdk_simulated: bool,
    /// True when running an SDK extended weapon/style controller (Tonfa `w17`, Magnet Spike `w16`,
    /// Accel Axe `w18`, or custom INI `ext_style_id`) — never acquires `PL_FLAGS |= 1` outside
    /// `0x2e5810` native sheathed locomotion.
    pub sdk_ext_controller: bool,
    pub state: AiState,
    pub pad: VirtualPad,
    pub prev_held: u32,
    /// Absolute world-space movement yaw (GU turns, 0..65536) passed to `HunterPartyV1::Sample`.
    pub world_yaw: u16,
    pub last_cam_yaw: u16,
    /// Optional 3D monster aim target passed to `HunterPartyV1::Sample` (e.g. Magnet Spike pin).
    pub has_target_aim: bool,
    pub target_aim: [f32; 3],
    /// Low 3 bits: Hunter Art I/II/III trigger request passed to `HunterPartyV1::Sample.arts`
    /// and `PL_ARTS_REQ` (`actor + 0x143c`).
    pub pending_arts: u32,
    pub art_hold_frames: u8,
    pub art_cooldown: f32,
    pub art_rotate_idx: usize,

    // Timers (all in 30Hz MHGU scene frames)
    pub state_timer: f32,
    pub combo_timer: f32,
    pub combo_step: u32,
    pub evade_cooldown: f32,
    pub support_cooldown: f32,
    pub self_heal_cooldown: f32,
    pub area_diff_timer: f32,
    pub recover_timer: f32,
    pub charge_hold_frames: f32,
    pub demon_toggled: bool,
    pub support_did_heal: bool,
    pub support_heals_used: u8,
    pub support_item_id: u16,
    pub support_anim_started: bool,
    pub support_anim_timer: f32,
    pub support_local_hp_before: i16,
    pub placed_after_init: bool,
    pub following_active: bool,
    pub airborne_frames: f32,
    pub rescue_cooldown: f32,
    pub cliff_action_frames: f32,
    pub stuck_timer: f32,
    pub stuck_anchor: [f32; 3],
    pub detour_frames: f32,
    pub detour_sign: i8,
    pub detour_attempts: u8,
    pub boundary_steer_frames: f32,
    pub no_cmd_frames: f32,
    pub action_stall_frames: f32,
    pub last_act_key: u32,
    pub last_y: f32,
    pub post_drop_frames: f32,
    pub draw_grace_frames: f32,
    pub was_drawn: bool,
    pub tick_counter: u32,

    // Natural out-of-combat random roaming state
    pub rng_state: u32,
    pub wander_anchor: [f32; 2],
    pub wander_active: bool,
    pub wander_timer: f32,
}

impl RastaSlotBrain {
    pub const fn empty(slot: u32) -> Self {
        Self {
            actor: 0,
            slot,
            loadout: RastaLoadout::empty(),
            sdk_simulated: false,
            sdk_ext_controller: false,
            state: AiState::IdleFollow,
            pad: VirtualPad::neutral(),
            prev_held: 0,
            world_yaw: 0,
            last_cam_yaw: 0,
            has_target_aim: false,
            target_aim: [0.0; 3],
            pending_arts: 0,
            art_hold_frames: 0,
            art_cooldown: 0.0,
            art_rotate_idx: 0,
            state_timer: 0.0,
            combo_timer: 0.0,
            combo_step: 0,
            evade_cooldown: 0.0,
            support_cooldown: 0.0,
            self_heal_cooldown: 0.0,
            area_diff_timer: 0.0,
            recover_timer: 0.0,
            charge_hold_frames: 0.0,
            demon_toggled: false,
            support_did_heal: false,
            support_heals_used: 0,
            support_item_id: 0,
            support_anim_started: false,
            support_anim_timer: 0.0,
            support_local_hp_before: 0,
            placed_after_init: false,
            following_active: false,
            airborne_frames: 0.0,
            rescue_cooldown: 0.0,
            cliff_action_frames: 0.0,
            stuck_timer: 0.0,
            stuck_anchor: [0.0; 3],
            detour_frames: 0.0,
            detour_sign: if (slot & 1) == 0 { -1 } else { 1 },
            detour_attempts: 0,
            boundary_steer_frames: 0.0,
            no_cmd_frames: 0.0,
            action_stall_frames: 0.0,
            last_act_key: 0,
            last_y: 0.0,
            post_drop_frames: 0.0,
            draw_grace_frames: 0.0,
            was_drawn: false,
            tick_counter: 0,
            rng_state: 0x1357_9BDFu32.wrapping_add(slot.wrapping_mul(0x9E37_79B9)),
            wander_anchor: [0.0, 0.0],
            wander_active: false,
            wander_timer: 30.0,
        }
    }

    pub fn bind(
        &mut self,
        actor: u32,
        loadout: RastaLoadout,
        sdk_simulated: bool,
        sdk_ext_controller: bool,
    ) {
        self.actor = actor;
        self.loadout = loadout;
        self.sdk_simulated = sdk_simulated;
        self.sdk_ext_controller = sdk_ext_controller;
        self.state = AiState::IdleFollow;
        self.pad = VirtualPad::neutral();
        self.prev_held = 0;
        self.world_yaw = 0;
        self.last_cam_yaw = 0;
        self.has_target_aim = false;
        self.target_aim = [0.0; 3];
        self.pending_arts = 0;
        self.art_hold_frames = 0;
        self.art_cooldown = 45.0;
        self.art_rotate_idx = (self.slot as usize) % 3;
        self.state_timer = 0.0;
        self.combo_timer = 0.0;
        self.combo_step = 0;
        self.evade_cooldown = 0.0;
        self.support_cooldown = 360.0; // wait 12s after quest start before first Lifepowder
        self.self_heal_cooldown = 180.0;
        self.area_diff_timer = 0.0;
        self.recover_timer = 0.0;
        self.charge_hold_frames = 0.0;
        self.demon_toggled = false;
        self.support_did_heal = false;
        self.support_heals_used = 0;
        self.support_item_id = 0;
        self.support_anim_started = false;
        self.support_anim_timer = 0.0;
        self.support_local_hp_before = 0;
        self.placed_after_init = false;
        self.following_active = false;
        self.airborne_frames = 0.0;
        self.rescue_cooldown = 0.0;
        self.cliff_action_frames = 0.0;
        self.stuck_timer = 0.0;
        self.stuck_anchor = [0.0; 3];
        self.detour_frames = 0.0;
        self.detour_sign = if (self.slot & 1) == 0 { -1 } else { 1 };
        self.detour_attempts = 0;
        self.boundary_steer_frames = 0.0;
        self.no_cmd_frames = 0.0;
        self.action_stall_frames = 0.0;
        self.last_act_key = 0;
        self.last_y = 0.0;
        self.post_drop_frames = 0.0;
        self.draw_grace_frames = 0.0;
        self.was_drawn = false;
        self.tick_counter = 0;
        self.rng_state = (0x9E37_79B9u32.wrapping_mul(self.slot + 1) ^ actor) | 1;
        self.wander_anchor = [0.0, 0.0];
        self.wander_active = false;
        self.wander_timer = 20.0 + (self.slot as f32) * 28.0;
    }

    #[inline]
    fn next_rand(&mut self) -> u32 {
        let mut x = self.rng_state;
        if x == 0 {
            x = 0x6D2B_79F5;
        }
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng_state = x;
        x
    }

    pub fn clear(&mut self) {
        self.actor = 0;
        self.sdk_simulated = false;
        self.sdk_ext_controller = false;
        self.state = AiState::IdleFollow;
        self.pad = VirtualPad::neutral();
        self.prev_held = 0;
        self.has_target_aim = false;
        self.target_aim = [0.0; 3];
        self.pending_arts = 0;
        self.art_hold_frames = 0;
        self.art_cooldown = 0.0;
        self.recover_timer = 0.0;
        self.area_diff_timer = 0.0;
        self.airborne_frames = 0.0;
        self.rescue_cooldown = 0.0;
        self.cliff_action_frames = 0.0;
        self.stuck_timer = 0.0;
        self.stuck_anchor = [0.0; 3];
        self.detour_frames = 0.0;
        self.detour_attempts = 0;
        self.boundary_steer_frames = 0.0;
        self.no_cmd_frames = 0.0;
        self.action_stall_frames = 0.0;
        self.last_act_key = 0;
        self.last_y = 0.0;
        self.post_drop_frames = 0.0;
        self.draw_grace_frames = 0.0;
        self.was_drawn = false;
        self.support_item_id = 0;
        self.support_anim_started = false;
        self.support_anim_timer = 0.0;
    }

    pub fn enter_recover_down(&mut self, cfg: &GlobalConfig) {
        self.state = AiState::RecoverDown;
        self.recover_timer = cfg.effective_recover_frames();
        self.state_timer = 0.0;
        self.combo_timer = 0.0;
        self.charge_hold_frames = 0.0;
        self.pad = VirtualPad::neutral();
    }

    /// Runs one AI decision frame BEFORE `uPlayerQuest::move` executes for this actor.
    /// Returns a positive heal amount if the local player should receive a Lifepowder heal
    /// after the `MANAGER` borrow is dropped.
    pub unsafe fn think(
        &mut self,
        base: u32,
        splayer: u32,
        local_actor: u32,
        cfg: &GlobalConfig,
        party_heal_lockout: &mut f32,
        any_mate_supporting: bool,
        engagement: &EngagementTracker,
        area_entry: &AreaEntryPoint,
    ) -> i32 {
        let actor = self.actor;
        if actor == 0 || local_actor == 0 {
            self.pad = VirtualPad::neutral();
            return 0;
        }

        let mut dt = unsafe { read_f32(actor + PL_DELTA_FRAMES) };
        if !dt.is_finite() || dt <= 0.0 || dt > 4.0 {
            dt = 1.0;
        }
        self.tick_counter = self.tick_counter.wrapping_add(1);
        self.state_timer += dt;
        self.combo_timer += dt;
        if self.evade_cooldown > 0.0 {
            self.evade_cooldown -= dt;
        }
        if self.support_cooldown > 0.0 {
            self.support_cooldown -= dt;
        }
        if self.self_heal_cooldown > 0.0 {
            self.self_heal_cooldown -= dt;
        }
        if self.rescue_cooldown > 0.0 {
            self.rescue_cooldown = (self.rescue_cooldown - dt).max(0.0);
        }
        if self.detour_frames > 0.0 {
            self.detour_frames = (self.detour_frames - dt).max(0.0);
        }
        if self.boundary_steer_frames > 0.0 {
            self.boundary_steer_frames = (self.boundary_steer_frames - dt).max(0.0);
        }
        if self.draw_grace_frames > 0.0 {
            self.draw_grace_frames = (self.draw_grace_frames - dt).max(0.0);
        }
        if self.art_cooldown > 0.0 {
            self.art_cooldown = (self.art_cooldown - dt).max(0.0);
        }
        if self.art_hold_frames > 0 {
            self.art_hold_frames -= 1;
            if self.art_hold_frames == 0 {
                self.pending_arts = 0;
            }
        } else {
            self.pending_arts = 0;
        }

        // Read live Switch control bindings so sprinting, guard, Spirit/Demon/Hammer charge,
        // and Bow Type 1 vs Type 2 work identically across all player Control Types!
        let r_btn = unsafe { get_primary_r_btn(base) };
        let bow_ctrl = unsafe { get_bow_control_type(base) };
        let host_uses_magnet_spike =
            self.sdk_ext_controller && self.loadout.role == RastaRole::Magnet
                && unsafe { crate::party::actor_ext_weapon_kind(base, local_actor) == 16 };

        // Maintain weapon sharpness for melee weapons so Legend Rastas never bounce indefinitely.
        let is_ranged = matches!(self.loadout.weapon_type, 4 | 6 | 10);
        if cfg.auto_sharpness && !is_ranged {
            let max_sharp = unsafe { read_i32(actor + PL_SHARPNESS_MAX) };
            let cur_sharp = unsafe { read_i32(actor + PL_SHARPNESS) };
            if max_sharp > 30 && cur_sharp < max_sharp / 3 {
                unsafe { write_i32(actor + PL_SHARPNESS, max_sharp) };
            }
        }

        // 1. RecoverDown state (MHF-Z no-cart recovery).
        if self.state == AiState::RecoverDown {
            self.recover_timer -= dt;
            // Keep brief invulnerability while kneeling/recovering.
            unsafe { write_f32(actor + PL_EVADE_INVULN, 15.0) };
            let drawn = unsafe { (read_u8(actor + PL_WEAPON_DRAWN) & 1) != 0 };
            let desired_held = if drawn && (self.tick_counter % 20 == 0) {
                BTN_Y
            } else {
                0
            };
            self.commit_pad(desired_held, 0, 0);

            if self.recover_timer <= 0.0 {
                let max_hp = unsafe { read_i16(actor + PL_MAX_HEALTH) };
                let full = if max_hp > 0 { max_hp } else { 150 };
                unsafe {
                    write_i16(actor + PL_HEALTH, full);
                    write_i16(actor + PL_RED_HEALTH, full);
                    write_f32(actor + PL_MAX_STAMINA, 900.0);
                    write_f32(actor + PL_STAMINA, 900.0);
                    write_f32(actor + PL_HUNGER_TIMER, 21600.0);
                }
                self.state = AiState::IdleFollow;
                self.state_timer = 0.0;
            }
            return 0;
        }

        // 2. Cross-area synchronization ONLY (`my_area != local_area`):
        //    Stagger each slot's arrival (~1.8s / ~2.5s / ~3.2s) and spawn them at the zone
        //    doorway (`area_entry`) where the player entered so they jog/sprint into the zone
        //    naturally like real multiplayer teammates (never popping in right beside you!).
        let my_area = unsafe { read_u8(actor + PL_AREA) };
        let local_area = unsafe { read_u8(local_actor + PL_AREA) };
        if my_area != local_area {
            self.state = AiState::AreaFollow;
            self.area_diff_timer += dt;
            self.airborne_frames = 0.0;
            self.cliff_action_frames = 0.0;
            self.stuck_timer = 0.0;
            self.detour_frames = 0.0;
            self.detour_attempts = 0;
            self.boundary_steer_frames = 0.0;
            self.commit_pad(0, 0, 0);
            let slot_delay = match self.slot {
                1 => (cfg.area_follow_delay_frames * 0.72).max(36.0),
                2 => cfg.area_follow_delay_frames.max(45.0),
                _ => (cfg.area_follow_delay_frames * 1.28).max(54.0),
            };
            let entry_ready = area_entry.valid
                && area_entry.area == local_area
                && (area_entry.grounded_locked || self.area_diff_timer >= slot_delay + 45.0);
            if self.area_diff_timer >= slot_delay && (entry_ready || !area_entry.valid) {
                if area_entry.valid && area_entry.area == local_area {
                    unsafe {
                        place_at_area_entry(
                            base,
                            actor,
                            local_actor,
                            self.slot,
                            local_area,
                            area_entry.pos,
                            area_entry.floor_y,
                            area_entry.yaw,
                        )
                    };
                } else {
                    unsafe {
                        place_near_local(
                            base,
                            actor,
                            local_actor,
                            self.slot,
                            true,
                            self.sdk_ext_controller,
                        )
                    };
                }
                self.area_diff_timer = 0.0;
                self.rescue_cooldown = 60.0;
                self.following_active = true;
                self.wander_active = false;
                self.state = AiState::IdleFollow;
                self.state_timer = 0.0;
                self.combo_step = 0;
                self.combo_timer = 0.0;
            }
            return 0;
        } else {
            self.area_diff_timer = 0.0;
        }

        // 2b. Same-area Zero-Teleport Watchdog & Obstacle-Detour Controller (v2.5):
        //     HARD RULE: While in the SAME area (`my_area == local_area`), NEVER teleport the
        //     Rasta to the player (only corrupted NaN/Inf floats may ever recover coordinates so
        //     the engine cannot crash). Obstacles, ledges, zone-edge touches, and stuck actions
        //     are resolved purely via natural steering detours and in-place action resets!
        let cur_x = unsafe { read_f32(actor + PL_POS_X) };
        let cur_y = unsafe { read_f32(actor + PL_POS_Y) };
        let cur_z = unsafe { read_f32(actor + PL_POS_Z) };
        let lx = unsafe { read_f32(local_actor + PL_POS_X) };
        let local_y = unsafe { read_f32(local_actor + PL_POS_Y) };
        let lz = unsafe { read_f32(local_actor + PL_POS_Z) };

        let pos_invalid = !cur_x.is_finite() || !cur_y.is_finite() || !cur_z.is_finite();
        if pos_invalid {
            unsafe {
                place_near_local(
                    base,
                    actor,
                    local_actor,
                    self.slot,
                    true,
                    self.sdk_ext_controller,
                )
            };
            self.airborne_frames = 0.0;
            self.stuck_timer = 0.0;
            self.detour_frames = 0.0;
            self.detour_attempts = 0;
            self.rescue_cooldown = 60.0;
            self.commit_pad(0, 0, 0);
            return 0;
        }

        let floor_y = unsafe { read_f32(actor + PL_FLOOR_Y) };
        let airborne_flag = (unsafe { read_u8(actor + PL_WEAPON_DRAWN) } & PL_AIRBORNE_BIT) != 0;
        let above_floor = if floor_y.is_finite() {
            cur_y - floor_y
        } else {
            0.0
        };
        let is_in_air = above_floor > 120.0
            || above_floor < -140.0
            || (airborne_flag && above_floor.abs() > 45.0);
        let hit_blocked_drop = crate::take_blocked_transition(self.slot);
        let act_grp = unsafe { read_u16(actor + PL_ACTION_GROUP) };
        let act_slt = unsafe { read_u16(actor + PL_ACTION_SLOT) };
        let active_cmd_tbl = unsafe { read_u32(actor + PL_ACTIVE_CMD_TBL) };

        let player_dist = if lx.is_finite() && lz.is_finite() {
            let pdx = lx - cur_x;
            let pdz = lz - cur_z;
            sqrtf(pdx * pdx + pdz * pdz)
        } else {
            0.0
        };

        // Zone boundary touched (`0x50491c` blocked): NEVER teleport! Clear exit lockouts in place
        // and steer briskly back inward away from the zone exit for ~1.2s.
        if hit_blocked_drop {
            unsafe {
                let env = read_u32(actor + PL_ENV_FLAGS);
                write_u32(actor + PL_ENV_FLAGS, env & !0x0000_2020);
                let act_hi = read_u32(actor + PL_ACT_FLAGS_HI);
                write_u32(actor + PL_ACT_FLAGS_HI, act_hi & !0x0000_0400);
                write_f32(actor + PL_RESTRICT_CMD_TIMER, 0.0);
                if act_grp >= 4 || active_cmd_tbl == 0 {
                    settle_airborne_in_place(base, actor);
                }
            }
            self.boundary_steer_frames = 36.0;
            self.detour_frames = 0.0;
            self.wander_active = false;
        }

        if is_in_air {
            self.airborne_frames += dt;
        } else {
            self.airborne_frames = 0.0;
        }

        if self.last_y.is_finite() && (self.last_y - cur_y) > 40.0 {
            self.post_drop_frames = 120.0;
        }
        self.last_y = cur_y;
        if self.post_drop_frames > 0.0 {
            self.post_drop_frames = (self.post_drop_frames - dt).max(0.0);
        }

        let act_key = ((act_grp as u32) << 16) | (act_slt as u32);
        if active_cmd_tbl == 0 && act_grp <= 2 {
            self.no_cmd_frames += dt;
        } else {
            self.no_cmd_frames = 0.0;
        }

        // Obstacle-avoidance & action-stall monitor (no teleporting — steers around rocks/pillars!).
        let trying_to_move = self.pad.stick_strength > 0;
        let trying_to_act = trying_to_move
            || self.pad.held != 0
            || matches!(self.state, AiState::Combat | AiState::Approach);
        let mut barely_moved = false;
        if trying_to_act && act_grp != 64 {
            let sdx = cur_x - self.stuck_anchor[0];
            let sdy = cur_y - self.stuck_anchor[1];
            let sdz = cur_z - self.stuck_anchor[2];
            let moved_sq = sdx * sdx + sdy * sdy + sdz * sdz;
            barely_moved = moved_sq < 22.0 * 22.0;
            if barely_moved && act_key == self.last_act_key {
                self.action_stall_frames += dt;
            } else {
                self.action_stall_frames = 0.0;
            }
            if barely_moved && trying_to_move && act_grp <= 2 {
                self.stuck_timer += dt;
                // Trigger smart Wall-Slide / Obstacle Detour after ~0.65s of pushing an obstacle!
                if self.stuck_timer >= 20.0 && self.detour_frames <= 0.0 {
                    self.detour_sign = -self.detour_sign;
                    self.detour_attempts = (self.detour_attempts % 4) + 1;
                    self.detour_frames = 38.0; // ~1.27s detour arc
                    self.stuck_timer = 0.0;
                }
            } else if moved_sq >= 45.0 * 45.0 {
                self.stuck_anchor = [cur_x, cur_y, cur_z];
                self.stuck_timer = 0.0;
                self.detour_attempts = 0;
            }
        } else {
            self.stuck_anchor = [cur_x, cur_y, cur_z];
            self.stuck_timer = 0.0;
            self.action_stall_frames = 0.0;
        }
        self.last_act_key = act_key;

        if barely_moved && act_grp == 1 && act_slt >= 35 && act_slt != 161 && act_slt != 162 {
            self.cliff_action_frames += dt;
        } else {
            self.cliff_action_frames = 0.0;
        }

        // In-place action unlock ONLY (ZERO XZ teleportation!):
        // Clears frozen zero-command-table states, post-cliff landing locks, or stuck mid-air
        // falling loops right where the Rasta currently is.
        let stall_limit = if act_grp == 16 {
            150.0
        } else if self.post_drop_frames > 0.0 || (act_grp == 1 && act_slt == 0) {
            42.0
        } else {
            90.0
        };
        let air_in_place_limit = if self.state == AiState::Combat && self.sdk_ext_controller {
            180.0
        } else {
            135.0 // 4.5s allows full tall cliff drops before settling in place
        };
        let cliff_in_place_limit = if self.post_drop_frames > 0.0 { 42.0 } else { 75.0 };
        let need_air_settle = self.airborne_frames >= air_in_place_limit;
        let need_in_place_unstick = act_grp != 64
            && self.rescue_cooldown <= 0.0
            && (need_air_settle
                || self.no_cmd_frames >= 24.0
                || self.action_stall_frames >= stall_limit
                || self.cliff_action_frames >= cliff_in_place_limit);
        if need_in_place_unstick {
            if need_air_settle {
                unsafe { settle_airborne_in_place(base, actor) };
            } else {
                unsafe { reset_stuck_action_in_place(base, actor) };
            }
            self.no_cmd_frames = 0.0;
            self.action_stall_frames = 0.0;
            self.cliff_action_frames = 0.0;
            self.airborne_frames = 0.0;
            self.post_drop_frames = 0.0;
            self.rescue_cooldown = 45.0;
            self.demon_toggled = false;
            self.combo_step = 0;
            self.combo_timer = 0.0;
            self.pending_arts = 0;
            self.art_hold_frames = 0;
            self.commit_pad(0, 0, 0);
            let _ = (local_y, player_dist);
            return 0;
        }

        // 2c. Active Stun / Sleep / Snowman / Mud / Web / Pin mash-out (`0x27f590`):
        //     MHGU Stun (`act_grp=64, act_slt=26`, `0x2bcfd0`) defaults to 4 stages x 750f = 100s
        //     if no button/stick mash occurs! Alternate face buttons every other frame and rotate
        //     the stick rapidly so `0x27f590` triggers naturally and breaks stun in ~3.5-4.5s.
        if is_mash_status_action(act_grp, act_slt) {
            let mash_held = if (self.tick_counter & 1) == 0 {
                BTN_B | BTN_A | BTN_X
            } else {
                0
            };
            let wiggle_angle = (self.tick_counter.wrapping_mul(0x4000) & 0xffff) as u16;
            self.pending_arts = 0;
            self.art_hold_frames = 0;
            self.commit_pad(mash_held, wiggle_angle, STICK_FULL);
            return 0;
        }

        // 3. Self-heal (MHF-Z Rasta potion) when own HP drops below 40%.
        let my_hp = unsafe { read_i16(actor + PL_HEALTH) } as i32;
        let my_max = core::cmp::max(unsafe { read_i16(actor + PL_MAX_HEALTH) } as i32, 100);
        if my_hp > 0 && my_hp * 100 < my_max * 40 && self.self_heal_cooldown <= 0.0 {
            let heal = core::cmp::min(my_max - my_hp, 50);
            if heal > 0 {
                let new_hp = core::cmp::min(my_hp + heal, my_max) as i16;
                unsafe {
                    write_i16(actor + PL_HEALTH, new_hp);
                    write_i16(actor + PL_RED_HEALTH, new_hp);
                }
                self.self_heal_cooldown = 720.0; // 24s cooldown
            }
        }

        // 4. Support / REAL MHGU Lifepowder (0x1f) & Dust of Life (0x20) item use:
        //    - Hard mutual exclusion (`!any_mate_supporting` + `*party_heal_lockout <= 0.0`) so
        //      two or three Rastas can NEVER throw Lifepowder together and waste charges!
        //    - Respects per-Rasta quest pouch cap (`cfg.effective_max_heals()`, default 3/quest).
        let is_healer = matches!(self.loadout.role, RastaRole::Support | RastaRole::Horn);
        if self.state == AiState::Support {
            return unsafe {
                self.tick_support(base, splayer, local_actor, cfg, dt, party_heal_lockout)
            };
        }
        let max_heals = cfg.effective_max_heals();
        let has_powder_left = max_heals == 0 || self.support_heals_used < max_heals;
        if has_powder_left
            && !any_mate_supporting
            && self.support_cooldown <= 0.0
            && *party_heal_lockout <= 0.0
        {
            let threshold = if is_healer {
                cfg.support_heal_pct
            } else {
                // Non-healer teammates only throw powder on critical emergency <= 34% HP
                // (still strictly one-at-a-time via `any_mate_supporting` & `party_heal_lockout`).
                core::cmp::min(cfg.support_heal_pct, 34)
            };
            if unsafe { needs_party_heal(base, splayer, local_actor, my_area, threshold) } {
                let critical = unsafe { needs_party_heal(base, splayer, local_actor, my_area, 32) };
                *party_heal_lockout = cfg.party_heal_stagger_frames;
                self.state = AiState::Support;
                self.state_timer = 0.0;
                self.support_did_heal = false;
                self.support_anim_started = false;
                self.support_anim_timer = 0.0;
                self.support_item_id = if critical {
                    ITEM_DUST_OF_LIFE
                } else {
                    ITEM_LIFEPOWDER
                };
                self.support_local_hp_before = unsafe { read_i16(local_actor + PL_HEALTH) };
                self.commit_pad(0, 0, 0);
                return 0;
            }
        }

        // 5. Find closest living large monster in the same area.
        let my_pos = [
            unsafe { read_f32(actor + PL_POS_X) },
            unsafe { read_f32(actor + PL_POS_Y) },
            unsafe { read_f32(actor + PL_POS_Z) },
        ];
        let cam_yaw = unsafe { get_cam_yaw(base, actor) };
        self.last_cam_yaw = cam_yaw;
        let target = unsafe { find_nearest_monster(base, my_area, my_pos) };

        let Some(target) = target else {
            self.has_target_aim = false;
            self.state = AiState::IdleFollow;
            self.tick_idle_follow(base, local_actor, my_pos, cam_yaw, dt, r_btn, None);
            return 0;
        };

        // Capture Quest protection: when this monster is an active Capture-Only objective
        // (`sQuest` flag `0x0089` verified at `0x3a7948..0x3a7994`) and its HP drops to <= 34%
        // (covers all MHGU monster limp/nest-sleep thresholds of 20%-33%), immediately hold fire,
        // sheathe weapons, and stand down so AI teammates NEVER attack or wake a capture target!
        let hold_for_capture =
            target.capture_target && target.max_hp > 0 && target.hp * 100 <= target.max_hp * 34;
        if hold_for_capture {
            self.has_target_aim = false;
            self.state = AiState::IdleFollow;
            self.tick_idle_follow(
                base,
                local_actor,
                my_pos,
                cam_yaw,
                dt,
                r_btn,
                Some(target.pos),
            );
            return 0;
        }

        // Respect player-first engagement: until the human player hits/attacks the monster or
        // takes damage in this zone, stay out of combat and roam naturally behind/around the player.
        if cfg.wait_player_engage && !engagement.is_engaged(target.slot_idx) {
            self.has_target_aim = false;
            self.state = AiState::IdleFollow;
            self.tick_idle_follow(
                base,
                local_actor,
                my_pos,
                cam_yaw,
                dt,
                r_btn,
                Some(target.pos),
            );
            return 0;
        }

        self.has_target_aim = true;
        self.target_aim = [target.pos[0], target.pos[1] + 90.0, target.pos[2]];

        self.following_active = false;
        self.wander_active = false;

        // 6. Combat vs Approach decision (tight melee reach vs gunner critical distance).
        let (engage_dist, leave_combat_dist) = match self.loadout.weapon_type {
            4 | 6 => (680.0, 1040.0),          // HBG / LBG critical distance (wide hysteresis prevents draw/sheathe ping-pong)
            10 => (560.0, 860.0),              // Bow critical distance
            0 | 3 | 7 | 8 | 9 | 12 | 13 => (290.0, 420.0), // GS, Lance, LS, SA, GL, HH, IG reach
            _ => (230.0, 360.0),               // SnS, DB, Hammer, Aerial Tonfa, Magnet Spike
        };

        if self.state != AiState::Combat && target.dist <= engage_dist {
            self.state = AiState::Combat;
            self.state_timer = 0.0;
            self.combo_timer = 0.0;
            self.combo_step = 0;
        } else if self.state == AiState::Combat && target.dist > leave_combat_dist {
            self.state = AiState::Approach;
            self.state_timer = 0.0;
        } else if self.state == AiState::IdleFollow || self.state == AiState::AreaFollow {
            self.state = AiState::Approach;
            self.state_timer = 0.0;
        }

        match self.state {
            AiState::Approach => self.tick_approach(actor, my_pos, cam_yaw, r_btn, target),
            AiState::Combat => self.tick_combat(
                actor,
                my_pos,
                cam_yaw,
                r_btn,
                bow_ctrl,
                host_uses_magnet_spike,
                target,
            ),
            _ => self.tick_idle_follow(base, local_actor, my_pos, cam_yaw, dt, r_btn, None),
        }
        0
    }

    unsafe fn tick_support(
        &mut self,
        base: u32,
        splayer: u32,
        local_actor: u32,
        cfg: &GlobalConfig,
        dt: f32,
        party_heal_lockout: &mut f32,
    ) -> i32 {
        let actor = self.actor;
        let drawn = unsafe { (read_u8(actor + PL_WEAPON_DRAWN) & 1) != 0 };
        let act_grp = unsafe { read_u16(actor + PL_ACTION_GROUP) };
        let act_slt = unsafe { read_u16(actor + PL_ACTION_SLOT) };
        let using_item = unsafe { read_u16(actor + PL_ITEM_USE_ID) };
        let mut held = 0u32;
        let mut heal_local = 0i32;

        // Stage 1: Sheathe weapon first so MHGU's native item-use command (`Y`) triggers cleanly
        // for all weapon classes (including Bowgun/Bow/CB/IG/Extended weapons).
        if drawn && !self.support_anim_started {
            if (self.tick_counter % 8) < 3 {
                held = BTN_Y;
            }
            self.commit_pad(held, 0, 0);
            if self.state_timer >= 60.0 {
                // Aborted sheathing before throwing: release party lockout so a teammate can heal
                // and do NOT consume a Lifepowder charge!
                *party_heal_lockout = 0.0;
                self.support_item_id = 0;
                self.state = AiState::IdleFollow;
                self.state_timer = 0.0;
            }
            return 0;
        }

        // Stage 2: Point the Rasta's item bar (`actor + 0x3298`) at virtual pouch slot 0
        // (returning real `ITEM_LIFEPOWDER` 0x1f or `ITEM_DUST_OF_LIFE` 0x20) and press `BTN_Y`
        // to trigger the authentic MHGU raise-and-crush powder animation + sparkling cloud VFX!
        if !self.support_anim_started {
            unsafe { write_u16(actor + PL_ITEM_POUCH_SLOT, 0) };
            let entered_item_act = using_item == self.support_item_id
                || (act_grp == 1 && act_slt != 0 && self.state_timer >= 6.0);
            if entered_item_act {
                self.support_anim_started = true;
                self.support_anim_timer = 0.0;
                self.support_local_hp_before = unsafe { read_i16(local_actor + PL_HEALTH) };
            } else {
                // Tap Y cleanly from Standing Idle to invoke MHGU's native `0x2eb424` Use Item!
                if (self.tick_counter % 6) < 2 {
                    held = BTN_Y;
                }
            }
            self.commit_pad(held, 0, 0);
            if self.state_timer >= 55.0 {
                // Fallback if interrupted by monster roar/knockback before animation could start
                self.support_anim_started = true;
                self.support_anim_timer = 20.0;
            }
            return 0;
        }

        // Stage 3: Let the real Lifepowder / Dust of Life animation play out; at the exact
        // dust-cloud crush peak (~frame 22), ensure the local player and same-area AI teammates
        // receive the heal + native green healing sparkle VFX (`vtable[0x5c0](actor, 11)`) in
        // offline solo quests (where network item broadcasts have no remote peers).
        self.support_anim_timer += dt;
        if !self.support_did_heal && self.support_anim_timer >= 22.0 {
            self.support_did_heal = true;
            self.support_heals_used = self.support_heals_used.saturating_add(1);
            *party_heal_lockout = cfg.party_heal_stagger_frames;
            let my_area = unsafe { read_u8(actor + PL_AREA) };
            let heal = if self.support_item_id == ITEM_DUST_OF_LIFE {
                core::cmp::max(cfg.support_heal_amount, 80)
            } else {
                cfg.support_heal_amount
            };

            // Only apply local player heal if GU's own native item effect didn't already heal them.
            if unsafe { read_u8(local_actor + PL_AREA) } == my_area {
                let lhp = unsafe { read_i16(local_actor + PL_HEALTH) };
                let lmax = unsafe { read_i16(local_actor + PL_MAX_HEALTH) };
                if lhp > 0 && lhp < lmax && lhp <= self.support_local_hp_before {
                    heal_local = heal;
                }
            }

            // Heal all other same-area AI teammates and trigger native green sparkle VFX on each!
            for s in 1..4u32 {
                let mate = unsafe { get_player_slot(base, splayer, s) };
                if mate != 0 && mate != actor && unsafe { read_u8(mate + PL_AREA) } == my_area {
                    let hp = unsafe { read_i16(mate + PL_HEALTH) } as i32;
                    let max_hp = unsafe { read_i16(mate + PL_MAX_HEALTH) } as i32;
                    if hp > 0 && hp < max_hp {
                        let next = core::cmp::min(hp + heal, max_hp) as i16;
                        unsafe {
                            write_i16(mate + PL_HEALTH, next);
                            write_i16(mate + PL_RED_HEALTH, next);
                            let vtbl = read_u32(mate);
                            if vtbl != 0 {
                                let vfx_fn_addr = read_u32(vtbl + 0x5c0);
                                if vfx_fn_addr != 0 {
                                    let vfx_fn: unsafe extern "C" fn(u32, u32) =
                                        core::mem::transmute(vfx_fn_addr as usize);
                                    vfx_fn(mate, VFX_HEAL_SPARKLE);
                                }
                            }
                        }
                    }
                }
            }

            self.support_cooldown = cfg.support_heal_cooldown_frames;
        }

        self.commit_pad(0, 0, 0);

        let anim_done = self.support_did_heal
            && ((act_grp == 1 && act_slt == 0 && self.support_anim_timer >= 34.0)
                || self.support_anim_timer >= 68.0);
        if anim_done || self.state_timer >= 115.0 {
            self.support_item_id = 0;
            self.support_anim_started = false;
            self.state = AiState::IdleFollow;
            self.state_timer = 0.0;
        }
        heal_local
    }

    #[inline]
    fn apply_obstacle_detour(&self, desired_yaw: u16) -> u16 {
        if self.detour_frames <= 0.0 {
            return desired_yaw;
        }
        // Attempts 1-2: ~67.5 deg wall-slide; attempts 3-4: ~112.5 deg wide back-out around deep corners.
        let offset: u16 = if self.detour_attempts >= 3 { 0x5000 } else { 0x3000 };
        if self.detour_sign >= 0 {
            desired_yaw.wrapping_add(offset)
        } else {
            desired_yaw.wrapping_sub(offset)
        }
    }

    fn tick_idle_follow(
        &mut self,
        _base: u32,
        local_actor: u32,
        my_pos: [f32; 3],
        cam_yaw: u16,
        dt: f32,
        r_btn: u32,
        avoid_monster: Option<[f32; 3]>,
    ) {
        let lx = unsafe { read_f32(local_actor + PL_POS_X) };
        let lz = unsafe { read_f32(local_actor + PL_POS_Z) };
        let lyaw = unsafe { read_u16(local_actor + PL_MODEL_YAW) };
        let drawn = unsafe { (read_u8(self.actor + PL_WEAPON_DRAWN) & 1) != 0 };

        let pdx = lx - my_pos[0];
        let pdz = lz - my_pos[2];
        let player_dist = sqrtf(pdx * pdx + pdz * pdz);

        // Always sheathe weapon out of combat so Rastas can roam, sprint & auto-climb ledges freely.
        if drawn && (self.tick_counter % 12) < 3 {
            self.commit_pad(BTN_Y, 0, 0);
            return;
        }

        // If we just brushed a zone boundary, briskly turn inward toward the player (never teleport!).
        if self.boundary_steer_frames > 0.0 && player_dist > 60.0 {
            let yaw = self.apply_obstacle_detour(world_dir_to_yaw(pdx, pdz));
            let (sx, sz) = sin_cos_yaw(yaw);
            let stick = stick_angle_for_dir(sx, sz, cam_yaw);
            self.commit_pad(if !drawn { r_btn } else { 0 }, stick, STICK_FULL);
            return;
        }

        // 1. Natural on-foot catch-up leash (ZERO same-area teleportation — sprints all the way!):
        //    Start chasing once > 460 units away, stop once comfortably within 260 units.
        if self.following_active {
            if player_dist < 260.0 {
                self.following_active = false;
                self.wander_active = false;
                self.wander_timer = 35.0 + (self.next_rand() % 55) as f32;
                self.commit_pad(0, 0, 0);
                return;
            }
        } else if player_dist > 460.0 {
            self.following_active = true;
            self.wander_active = false;
        }

        if self.following_active {
            let (angle_offset, form_radius): (u16, f32) = match self.slot {
                1 => (0x4C00, 210.0),
                2 => (0xB400, 210.0),
                _ => (0x8000, 245.0),
            };
            let (fs, fc) = sin_cos_yaw(lyaw.wrapping_add(angle_offset));
            let goal_x = lx + fs * form_radius;
            let goal_z = lz + fc * form_radius;
            let dx = goal_x - my_pos[0];
            let dz = goal_z - my_pos[2];
            let yaw = self.apply_obstacle_detour(world_dir_to_yaw(dx, dz));
            let (sx, sz) = sin_cos_yaw(yaw);
            let stick = stick_angle_for_dir(sx, sz, cam_yaw);
            // Sprint (`r_btn`) when chasing or detouring (also auto-climbs ledges in MHGU!).
            let mut held = if !drawn && (player_dist > 420.0 || self.detour_frames > 0.0) {
                r_btn
            } else {
                0
            };
            if self.detour_frames > 16.0 && self.detour_frames < 20.0 && self.detour_attempts >= 2 {
                held |= BTN_B;
            }
            self.commit_pad(held, stick, STICK_FULL);
            return;
        }

        // 2. Relaxed random roaming around the player (radius 195..410, independent per slot).
        self.wander_timer -= dt;

        // If an unengaged monster wanders too close to this Rasta, back off toward the safe side!
        let too_close_to_monster = avoid_monster.map_or(false, |mpos| {
            let mdx = my_pos[0] - mpos[0];
            let mdz = my_pos[2] - mpos[2];
            mdx * mdx + mdz * mdz < 360.0 * 360.0
        });
        if too_close_to_monster && !self.wander_active {
            self.wander_timer = 0.0;
        }

        if self.wander_active {
            let wdx = self.wander_anchor[0] - my_pos[0];
            let wdz = self.wander_anchor[1] - my_pos[2];
            let wdist = sqrtf(wdx * wdx + wdz * wdz);
            let adx = self.wander_anchor[0] - lx;
            let adz = self.wander_anchor[1] - lz;
            let anchor_from_player = sqrtf(adx * adx + adz * adz);

            if wdist < 55.0 || self.wander_timer <= 0.0 || anchor_from_player > 520.0 {
                self.wander_active = false;
                self.wander_timer = 50.0 + (self.next_rand() % 85) as f32; // 1.7s ~ 4.5s pause
                self.commit_pad(0, 0, 0);
                return;
            }

            // Casual jog (no sprinting) to the chosen world-space roam point.
            let stick = stick_angle_for_dir(wdx, wdz, cam_yaw);
            self.commit_pad(0, stick, STICK_FULL);
            return;
        }

        // Currently paused: if the player walks right up next to this Rasta, stroll aside soon.
        if player_dist < 125.0 && self.wander_timer > 18.0 {
            self.wander_timer = 18.0;
        }

        if self.wander_timer <= 0.0 {
            let r1 = self.next_rand();
            let r2 = self.next_rand();
            let radius = 195.0 + (r1 % 215) as f32; // 195..410 units around the player

            // If an unengaged large monster is nearby, bias random roam points behind/away from it
            // so Rastas wander naturally without bumping into or aggroing the monster.
            let angle: u16 = if let Some(mpos) = avoid_monster {
                let mdx = lx - mpos[0];
                let mdz = lz - mpos[2];
                if mdx * mdx + mdz * mdz < 1250.0 * 1250.0 {
                    let away_yaw = world_dir_to_yaw(mdx, mdz);
                    let spread = ((r2 & 0xFFFF) as i32 % 0x9000) - 0x4800; // +-101 deg away fan
                    away_yaw.wrapping_add(spread as u16)
                } else {
                    (r2 & 0xFFFF) as u16
                }
            } else {
                (r2 & 0xFFFF) as u16
            };

            let (rs, rc) = sin_cos_yaw(angle);
            self.wander_anchor = [lx + rs * radius, lz + rc * radius];
            self.wander_active = true;
            self.wander_timer = 50.0 + (self.next_rand() % 75) as f32; // 1.7s ~ 4.2s stroll cap

            let wdx = self.wander_anchor[0] - my_pos[0];
            let wdz = self.wander_anchor[1] - my_pos[2];
            let stick = stick_angle_for_dir(wdx, wdz, cam_yaw);
            self.commit_pad(0, stick, STICK_FULL);
        } else {
            self.commit_pad(0, 0, 0);
        }
    }

    fn tick_approach(
        &mut self,
        actor: u32,
        my_pos: [f32; 3],
        cam_yaw: u16,
        r_btn: u32,
        target: TargetInfo,
    ) {
        let drawn = unsafe { (read_u8(actor + PL_WEAPON_DRAWN) & 1) != 0 };

        // Slight flanking offset per slot so 3 Rastas surround the monster naturally.
        let to_x = target.pos[0] - my_pos[0];
        let to_z = target.pos[2] - my_pos[2];
        let base_yaw = world_dir_to_yaw(to_x, to_z);
        let raw_yaw: u16 = match self.slot {
            1 => base_yaw.wrapping_add(0x0A00), // slight right flank
            2 => base_yaw.wrapping_sub(0x0A00), // slight left flank
            _ => base_yaw,                      // straight center
        };
        let flank_yaw = self.apply_obstacle_detour(raw_yaw);
        let (sx, sz) = sin_cos_yaw(flank_yaw);
        let stick = stick_angle_for_dir(sx, sz, cam_yaw);

        // If far away or stuck on terrain with weapon drawn, sheathe first so we can sprint & climb ledges!
        let sheathe_dist = if self.detour_frames > 0.0 {
            480.0
        } else if matches!(self.loadout.weapon_type, 4 | 6) {
            1320.0
        } else if self.loadout.weapon_type == 10 {
            1080.0
        } else {
            720.0
        };
        if drawn && target.dist > sheathe_dist {
            let held = if (self.tick_counter % 14) < 3 { BTN_Y } else { 0 };
            self.commit_pad(held, stick, STICK_FULL);
            return;
        }

        // Sprint when sheathed and chasing (or detouring around rocks/ledges).
        if !drawn {
            let mut held = if target.dist > 390.0 || self.detour_frames > 0.0 || self.boundary_steer_frames > 0.0 {
                r_btn
            } else {
                0
            };
            if self.detour_frames > 16.0 && self.detour_frames < 20.0 && self.detour_attempts >= 2 {
                held |= BTN_B;
            }
            self.commit_pad(held, stick, STICK_FULL);
            return;
        }

        // Drawn and mid-range: walk/roll forward toward monster.
        let mut held = 0u32;
        if target.dist > 460.0 && self.evade_cooldown <= 0.0 && (self.tick_counter % 25) == 0 {
            held = BTN_B;
            self.evade_cooldown = 36.0;
        }
        self.commit_pad(held, stick, STICK_FULL);
    }

    fn tick_combat(
        &mut self,
        actor: u32,
        my_pos: [f32; 3],
        cam_yaw: u16,
        r_btn: u32,
        bow_ctrl: u8,
        host_uses_magnet_spike: bool,
        target: TargetInfo,
    ) {
        let drawn = unsafe { (read_u8(actor + PL_WEAPON_DRAWN) & 1) != 0 };
        let act_grp = unsafe { read_u16(actor + PL_ACTION_GROUP) };
        let act_slt = unsafe { read_u16(actor + PL_ACTION_SLOT) };
        let dx = target.pos[0] - my_pos[0];
        let dz = target.pos[2] - my_pos[2];
        let stick_to_monster = stick_angle_for_dir(dx, dz, cam_yaw);
        let is_bowgun = matches!(self.loadout.weapon_type, 4 | 6);

        // If weapon is sheathed, perform a clean draw attack toward the monster.
        // CRITICAL for HBG/LBG: never spam `BTN_X` mid-draw animation (HBG draw takes ~36f!)
        // and draw from a clean stop (`strength = 0`) with a cooldown so HBG never loops drawing.
        if !drawn {
            self.was_drawn = false;
            self.demon_toggled = false;
            self.charge_hold_frames = 0.0;
            self.pending_arts = 0;
            self.art_hold_frames = 0;
            if is_bowgun {
                let in_neutral_loco = (act_grp == 1 && act_slt == 0) || act_grp == 2;
                if in_neutral_loco && self.draw_grace_frames <= 0.0 {
                    self.draw_grace_frames = if self.loadout.weapon_type == 4 { 34.0 } else { 20.0 };
                    self.commit_pad(BTN_X, stick_to_monster, 0);
                } else {
                    self.commit_pad(0, stick_to_monster, 0);
                }
                return;
            }
            let press = if (self.tick_counter % 10) < 3 {
                if self.sdk_ext_controller
                    && self.loadout.role == RastaRole::AccelAxe
                    && target.dist > 195.0
                {
                    BTN_R | BTN_X // Draw Lunge Slash (`ACT_DASH_SLASH`) gap-closer!
                } else {
                    BTN_X
                }
            } else {
                0
            };
            self.commit_pad(press, stick_to_monster, STICK_FULL);
            return;
        }

        // Freshly finished drawing weapon: reset combo phase and give HBG/LBG a brief settle
        // grace so style scripts (especially Valor Sheathe `BTN_Y`) never interrupt the end of
        // the draw animation and cause an infinite Draw -> Sheathe -> Draw loop!
        if !self.was_drawn {
            self.was_drawn = true;
            self.combo_timer = 0.0;
            self.combo_step = 0;
            if is_bowgun {
                self.draw_grace_frames = if self.loadout.weapon_type == 4 { 18.0 } else { 10.0 };
            }
        }
        if is_bowgun && self.draw_grace_frames > 0.0 {
            self.commit_pad(0, stick_to_monster, 0);
            return;
        }

        // Trigger a ready Hunter Art (slot 0..2) whenever its gauge is full (`cur >= max`).
        // Works across ALL styles (Guild / Striker / Aerial / Adept / Valor / Alchemy / Extreme / Hagyoku).
        if self.try_trigger_ready_hunter_art(actor, stick_to_monster) {
            return;
        }

        // Periodic side-evade weave for melee when very close so AI doesn't stand statically in hitboxes.
        let is_ranged = matches!(self.loadout.weapon_type, 4 | 6 | 10);
        if !is_ranged && target.dist < 130.0 && self.evade_cooldown <= 0.0 && self.combo_step >= 5 {
            let side_yaw = world_dir_to_yaw(dx, dz).wrapping_add(if (self.slot & 1) == 0 {
                0x3800
            } else {
                0xC800
            });
            let (sx, sz) = sin_cos_yaw(side_yaw);
            let side_stick = stick_angle_for_dir(sx, sz, cam_yaw);
            self.combo_step = 0;
            self.combo_timer = 0.0;
            self.evade_cooldown = 55.0;
            self.commit_pad(BTN_B, side_stick, STICK_FULL);
            return;
        }

        // Dedicated extended weapon AI when running an independent extended weapon (`w16/w17/w18`).
        if self.sdk_ext_controller && self.loadout.ext_weapon_id != 0 {
            match self.loadout.role {
                RastaRole::Tonfa => {
                    self.combat_tonfa_sdk(stick_to_monster, target.dist);
                    return;
                }
                RastaRole::Magnet => {
                    self.combat_magnet_spike_sdk(
                        stick_to_monster,
                        target.dist,
                        host_uses_magnet_spike,
                    );
                    return;
                }
                RastaRole::AccelAxe => {
                    self.combat_accel_axe_sdk(stick_to_monster, target.dist);
                    return;
                }
                _ => {}
            }
        }

        // Style-specific AI dispatch (Native 6 Styles + Frontier Extreme + Hagyoku Style).
        let eff_style = self
            .loadout
            .style_choice
            .effective(self.loadout.style, self.loadout.ext_style_id);
        match eff_style {
            StyleChoice::Extreme if self.sdk_ext_controller => {
                self.combat_extreme_style(stick_to_monster, target.dist, r_btn);
                return;
            }
            StyleChoice::Hagyoku if self.sdk_ext_controller => {
                self.combat_hagyoku_style(
                    actor,
                    dx,
                    dz,
                    cam_yaw,
                    target.dist,
                    r_btn,
                    bow_ctrl,
                );
                return;
            }
            StyleChoice::Extreme | StyleChoice::Hagyoku => {}
            StyleChoice::Aerial => {
                self.combat_aerial_style(
                    actor,
                    dx,
                    dz,
                    cam_yaw,
                    target.dist,
                    r_btn,
                    bow_ctrl,
                );
                return;
            }
            StyleChoice::Adept => {
                self.combat_adept_style(
                    actor,
                    dx,
                    dz,
                    cam_yaw,
                    target.dist,
                    r_btn,
                    bow_ctrl,
                );
                return;
            }
            StyleChoice::Valor => {
                self.combat_valor_style(
                    actor,
                    dx,
                    dz,
                    cam_yaw,
                    target.dist,
                    r_btn,
                    bow_ctrl,
                );
                return;
            }
            StyleChoice::Striker => {
                // Striker Style: aggressive art-building pace (~20% faster combo cycling -> rapid 3-Art rotation).
                self.combo_timer += 0.22;
            }
            StyleChoice::Alchemy => {
                // Alchemy Style: steady SP-charging combat rhythm; slightly quicker team heal cadence.
                if self.support_cooldown > 120.0 {
                    self.support_cooldown -= 0.18;
                }
            }
            StyleChoice::Guild | StyleChoice::Auto => {}
        }

        // Weapon-specific combat rhythm (30Hz frame-based input scripts).
        match self.loadout.weapon_type {
            // 0 = Great Sword (Reira): Charge X -> release -> roll -> sheathe hit-and-run
            0 => self.combat_greatsword(stick_to_monster),
            // 1 = Sword & Shield (Flora): Fast X-X-X-A-A combos + guard weave
            1 => self.combat_sns(stick_to_monster),
            // 2 = Hammer (Taizo) & Magnet Spike fallback (Graham): Charge R -> uppercut -> X-X-X golfswing
            2 => self.combat_hammer(stick_to_monster, r_btn),
            // 3 = Lance (Gineru): Triple poke (X/A) -> hop (B) + brief guard (R)
            3 => self.combat_lance(stick_to_monster, r_btn),
            // 4 = Heavy Bowgun (Yuwel) / 6 = Light Bowgun (Tiala): Kite, aim, fire bursts & reload
            4 | 6 => self.combat_bowgun(dx, dz, cam_yaw, target.dist),
            // 7 = Long Sword (Edward): X-X-A gauge build -> R-R-R-R Spirit combo
            7 => self.combat_longsword(stick_to_monster, r_btn),
            // 8 = Switch Axe (Chloe): Morph to Sword (R) -> X-A Sword combos + X+A Discharge
            8 => self.combat_switch_axe(stick_to_monster, r_btn),
            // 9 = Gunlance (Keith): Thrust-thrust-shell-slam-Full Burst + guard/reload
            9 => self.combat_gunlance(stick_to_monster, r_btn),
            // 10 = Bow (Natasha): Kite, Charge (Type 1 X / Type 2 R) -> release -> conditional Power Shot
            10 => self.combat_bow(actor, dx, dz, cam_yaw, target.dist, r_btn, bow_ctrl),
            // 11 = Aerial Tonfa (Leila, style=2) vs Dual Blades (Frau)
            11 if self.loadout.style == 2 => self.combat_tonfa_aerial(stick_to_monster, target.dist, r_btn),
            11 => self.combat_dual_blades(stick_to_monster, target.dist, r_btn),
            // 12 = Hunting Horn (Chilka): X -> A -> X+A notes -> R recital burst
            12 => self.combat_hunting_horn(stick_to_monster, r_btn),
            // 13 = Insect Glaive (Nero): Kinsect Harvest/Recall -> Vault Aerial Slash -> X-X-A Tornado Combos!
            13 => self.combat_insect_glaive(stick_to_monster, target.dist, r_btn),
            // 14 = Charge Blade (Master Utsushi): Charged Double Slash -> Phial Load -> Morph Axe -> ED/AED & Red Shield!
            14 => self.combat_charge_blade(stick_to_monster, r_btn),
            // Generic melee fallback for custom INI loadouts
            _ => self.combat_generic_melee(stick_to_monster),
        }
    }

    fn combat_sns(&mut self, stick: u16) {
        let beat = (self.combo_timer as u32) % 10;
        let mut held = 0u32;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        if beat < 3 {
            held = match self.combo_step % 7 {
                0 | 1 | 2 => BTN_X,
                3 | 4 | 5 => BTN_A,
                _ => BTN_B,
            };
        }
        self.commit_pad(held, stick, STICK_FULL);
    }

    fn combat_longsword(&mut self, stick: u16, r_btn: u32) {
        let beat = (self.combo_timer as u32) % 14;
        let mut held = 0u32;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        if beat < 3 {
            held = match self.combo_step % 9 {
                0 | 1 => BTN_X,
                2 => BTN_A,
                3 => BTN_X,
                4 | 5 | 6 | 7 => r_btn, // Spirit combo!
                _ => BTN_B,
            };
        }
        self.commit_pad(held, stick, STICK_FULL);
    }

    fn combat_dual_blades(&mut self, stick: u16, dist: f32, r_btn: u32) {
        // Enter Demon Mode once after drawing.
        if !self.demon_toggled {
            self.demon_toggled = true;
            self.commit_pad(r_btn, stick, STICK_FULL);
            return;
        }
        let beat = (self.combo_timer as u32) % 9;
        let mut held = 0u32;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        if beat < 3 {
            held = match self.combo_step % 6 {
                0 | 1 => BTN_X,
                2 => BTN_A,
                3 => {
                    if dist < 190.0 {
                        BTN_X | BTN_A // Demon Dance when close!
                    } else {
                        BTN_X
                    }
                }
                4 => BTN_X,
                _ => BTN_B, // Demon dash
            };
        }
        self.commit_pad(held, stick, STICK_FULL);
    }

    fn combat_greatsword(&mut self, stick: u16) {
        // Hold X for ~24 frames (Level 2-3 charge), release, follow-through, roll & sheathe.
        let phase = (self.combo_timer as u32) % 58;
        let (held, strength) = if phase < 24 {
            (BTN_X, 0) // Hold X to charge in place
        } else if phase < 38 {
            (0, 0) // Swing & follow-through
        } else if phase < 42 {
            (BTN_B, STICK_FULL) // Roll cancel recovery
        } else if phase < 48 {
            (0, STICK_FULL)
        } else if phase < 52 {
            (BTN_Y, STICK_FULL) // Sheathe for hit-and-run
        } else {
            (0, STICK_FULL)
        };
        if phase == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        self.commit_pad(held, stick, strength);
    }

    fn combat_lance(&mut self, stick: u16, r_btn: u32) {
        let beat = (self.combo_timer as u32) % 15;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let held = match self.combo_step % 6 {
            0 | 1 | 2 => {
                if beat < 3 {
                    BTN_A // High thrust
                } else {
                    0
                }
            }
            3 => {
                if beat < 3 {
                    BTN_B // Backstep / sidehop reset
                } else {
                    0
                }
            }
            4 => r_btn, // Brief shield guard
            _ => {
                if beat < 3 {
                    BTN_X
                } else {
                    0
                }
            }
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    fn combat_hunting_horn(&mut self, stick: u16, r_btn: u32) {
        let beat = (self.combo_timer as u32) % 22;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let held = if beat < 3 {
            match self.combo_step % 6 {
                0 => BTN_X,
                1 => BTN_A,
                2 => BTN_X | BTN_A,
                3 => BTN_X,
                4 => r_btn, // Recital!
                _ => BTN_B,
            }
        } else {
            0
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    fn combat_hammer(&mut self, stick: u16, r_btn: u32) {
        let phase = (self.combo_timer as u32) % 64;
        if phase == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let held = if phase < 22 {
            r_btn // Charge while walking toward monster
        } else if phase < 36 {
            0 // Release charge uppercut/superpound
        } else if phase >= 38 && phase < 41 {
            BTN_X
        } else if phase >= 48 && phase < 51 {
            BTN_X
        } else if phase >= 58 && phase < 61 {
            BTN_B // Roll reset
        } else {
            0
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    fn combat_switch_axe(&mut self, stick: u16, r_btn: u32) {
        // Chloe (w08 Switch Axe): Axe slash -> Morph to Sword (R) -> Sword X-A-X-A + X+A Discharge -> sidestep
        let beat = (self.combo_timer as u32) % 14;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let held = if beat < 3 {
            match self.combo_step % 9 {
                0 => BTN_X,           // Forward Axe slash
                1 => r_btn,           // Morph into Sword Mode!
                2 | 4 | 6 => BTN_X,   // Sword downward/double slash
                3 | 5 => BTN_A,       // Sword horizontal/double slash
                7 => BTN_X | BTN_A,   // Element Discharge thrust!
                _ => BTN_B,           // Sidestep reposition
            }
        } else {
            0
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    fn combat_gunlance(&mut self, stick: u16, r_btn: u32) {
        // Keith (w09 Gunlance): X-X thrust -> A shell -> X slam -> A Full Burst -> R+A quick reload -> B hop
        let beat = (self.combo_timer as u32) % 16;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let held = match self.combo_step % 8 {
            0 | 1 => if beat < 3 { BTN_X } else { 0 },         // Thrust -> Thrust
            2 => if beat < 3 { BTN_A } else { 0 },             // Shelling blast!
            3 => if beat < 3 { BTN_X | BTN_A } else { 0 },     // Rising slash
            4 => if beat < 3 { BTN_X } else { 0 },             // Overhead Slam
            5 => if beat < 3 { BTN_A } else { 0 },             // Full Burst!
            6 => if beat < 4 { r_btn | BTN_A } else { 0 },     // Guard Quick Reload
            _ => if beat < 3 { BTN_B } else { r_btn },         // Hop + brief shield guard
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    fn combat_bowgun(&mut self, dx: f32, dz: f32, cam_yaw: u16, dist: f32) {
        // Tiala (w06 LBG) & Yuwel (w04 HBG):
        // 1. If monster closes in (< 220), roll away/diagonally to maintain critical distance.
        if dist < 220.0 && self.evade_cooldown <= 0.0 {
            let away_yaw = world_dir_to_yaw(-dx, -dz).wrapping_add(if (self.slot & 1) == 0 {
                0x1800
            } else {
                0xE800
            });
            let (ax, az) = sin_cos_yaw(away_yaw);
            let away_stick = stick_angle_for_dir(ax, az, cam_yaw);
            self.evade_cooldown = 42.0;
            self.combo_timer = 0.0;
            self.commit_pad(BTN_B, away_stick, STICK_FULL);
            return;
        }

        // 2. Check live chambered rounds (`PL_BOWGUN_LOADED`): reload immediately on empty clip
        //    so Bowgun Rastas NEVER play the dry-fire out-of-ammo click animation.
        let stick_to_monster = stick_angle_for_dir(dx, dz, cam_yaw);
        let loaded = unsafe { read_u8(self.actor + PL_BOWGUN_LOADED) };
        let fire_period: u32 = if self.loadout.weapon_type == 6 { 14 } else { 18 };
        let beat = (self.combo_timer as u32) % fire_period;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let (held, strength) = if loaded == 0 {
            // Press X cleanly to reload from the Rasta's private virtual pouch!
            if beat < 4 {
                (BTN_X, 0)
            } else {
                (0, 0)
            }
        } else if beat < 5 {
            // Turn & walk slightly toward monster to lock aim yaw
            (0, STICK_FULL)
        } else if beat < 8 {
            // Fire loaded round!
            (BTN_A, 0)
        } else {
            (0, 0)
        };
        self.commit_pad(held, stick_to_monster, strength);
    }

    fn combat_bow(
        &mut self,
        actor: u32,
        dx: f32,
        dz: f32,
        cam_yaw: u16,
        dist: f32,
        r_btn: u32,
        bow_ctrl: u8,
    ) {
        // Natasha (w10 Bow):
        // 1. Kite back if monster gets too close (< 200).
        if dist < 200.0 && self.evade_cooldown <= 0.0 {
            let away_yaw = world_dir_to_yaw(-dx, -dz).wrapping_add(0x2000);
            let (ax, az) = sin_cos_yaw(away_yaw);
            let away_stick = stick_angle_for_dir(ax, az, cam_yaw);
            self.evade_cooldown = 40.0;
            self.combo_timer = 0.0;
            self.commit_pad(BTN_B, away_stick, STICK_FULL);
            return;
        }

        // 2. Respect MHGU Bow Control Type (`settings + 0x446d`, verified at `0x27cf84`):
        //    - Type 1 (`bow_ctrl == 0`): Hold `BTN_X` to charge -> Release to fire!
        //    - Type 2 (`bow_ctrl == 1`): Hold `r_btn` (`R`/`ZR`) to charge -> Release to fire!
        //    CRITICAL: NEVER tap `BTN_A` from neutral (`act_grp < 3`), because neutral `A` is
        //    the Bow melee arrow slash! Only allow Power Shot (`BTN_A`) when actively mid-shot
        //    (`act_grp >= 3`).
        let charge_btn = if bow_ctrl == 1 { r_btn } else { BTN_X };
        let stick_to_monster = stick_angle_for_dir(dx, dz, cam_yaw);
        let phase = (self.combo_timer as u32) % 42;
        if phase == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let act_grp = unsafe { read_u16(actor + PL_ACTION_GROUP) };
        let (held, strength) = if phase < 4 {
            // Brief turn to face monster before drawing bow
            (0, STICK_FULL)
        } else if phase < 26 {
            // Hold charge button to draw to Charge Lv3 while aiming toward monster
            (charge_btn, STICK_FULL)
        } else if phase < 30 {
            // Release charge button -> fire Rapid volley!
            (0, 0)
        } else if phase < 34 && act_grp >= 3 {
            // Conditional Power Shot follow-up ONLY when mid-bow-shot (never neutral melee!)
            (BTN_A, 0)
        } else {
            (0, STICK_FULL)
        };
        self.commit_pad(held, stick_to_monster, strength);
    }

    fn combat_tonfa_aerial(&mut self, stick: u16, dist: f32, r_btn: u32) {
        // Leila (w11 Aerial Dual Blades carrier with authentic MHF-Z Tonfas):
        // Enter Demon Mode (R), then chain forward Aerial Vaults (B) + mid-air spinning strikes (X)
        // with fast ground Demon flurries!
        if !self.demon_toggled {
            self.demon_toggled = true;
            self.commit_pad(r_btn, stick, STICK_FULL);
            return;
        }
        let beat = (self.combo_timer as u32) % 10;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let held = if beat < 3 {
            match self.combo_step % 7 {
                0 => BTN_B, // Aerial Vault leap off the monster!
                1 => BTN_X, // Mid-air Demon Spin Strike!
                2 => BTN_X, // Landing combo follow-up
                3 => BTN_A, // Spinning slash
                4 => if dist < 185.0 { BTN_X | BTN_A } else { BTN_X },
                5 => BTN_B, // Second Aerial Vault!
                _ => BTN_X, // Mid-air follow-up!
            }
        } else {
            0
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    fn combat_tonfa_sdk(&mut self, stick: u16, dist: f32) {
        // Real Frontier Extreme Tonfa (`w17`, `tonfa.nro` via `HunterPartyV1`):
        // Authentic controls: X/A rapid combos, Hold X Charged Thrust, R+B Jump Evade launch ->
        // aerial X flurry -> aerial A vertical spin kick, X+A Ryuki Senkeki (Dragon Spirit Burst),
        // and R+X Long <-> Short mode switch!
        let beat = (self.combo_timer as u32) % 10;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let held = match self.combo_step % 11 {
            0 | 1 => if beat < 3 { BTN_X } else { 0 },                  // Basic Tonfa combo
            2 => if beat < 8 { BTN_X } else { 0 },                      // Hold X: Charged Thrust!
            3 => if beat < 3 { BTN_A } else { 0 },                      // Impact follow-up
            4 => if beat < 4 { BTN_R | BTN_B } else { 0 },              // Jump Evade launch into air!
            5 | 6 => if beat < 3 { BTN_X } else { 0 },                  // Mid-air Tonfa combo chain!
            7 => if dist < 220.0 && beat < 3 { BTN_A } else if beat < 3 { BTN_B } else { 0 }, // Vertical Spin / Air Dash
            8 => if beat < 4 { BTN_X | BTN_A } else { 0 },              // Ryuki Senkeki (Dragon Spirit Burst)!
            9 => if beat < 4 { BTN_R | BTN_X } else { 0 },              // Switch Long <-> Short mode!
            _ => if beat < 3 { BTN_B } else { 0 },                      // Step evade reset
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    fn combat_magnet_spike_sdk(
        &mut self,
        stick: u16,
        dist: f32,
        host_uses_magnet_spike: bool,
    ) {
        // Real Frontier Magnet Spike (`w16`, `magnet_spike.nro` via `HunterPartyV1`):
        // Authentic Slash & Impact combos, R+X Magnet Double Slash/Swing, ZR Guard Counter,
        // and (when host is NOT also wielding Magnet Spike) ZL+A Magnet Gun -> ZL+X Approach.
        // Intentionally NEVER presses `BTN_R | BTN_X | BTN_A` (Magnetic Bind / Pin), and also
        // skips `ZL+A`/`ZL+X` when the host is using Magnet Spike so Graham never interferes with
        // the host's Magnetic Mark or Magnetic Bind.
        let beat = (self.combo_timer as u32) % 15;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let held = match self.combo_step % 10 {
            0 | 1 => if beat < 3 { BTN_X } else { 0 },                  // Slash / Impact chain
            2 => if beat < 3 { BTN_A } else { 0 },                      // Heavy sweep / smash
            3 => if beat < 4 { BTN_R | BTN_X } else { 0 },              // Magnet Double Slash/Swing!
            4 => if beat < 4 { BTN_X | BTN_A } else { 0 },              // Heavy magnetic attack
            5 => {
                // Aim & fire Magnet Gun (ZL + A) only when host is NOT using Magnet Spike!
                if !host_uses_magnet_spike && dist > 165.0 {
                    if beat >= 3 && beat < 8 { BTN_ZL | BTN_A } else if beat < 10 { BTN_ZL } else { 0 }
                } else if beat < 3 {
                    BTN_X
                } else {
                    0
                }
            }
            6 => {
                // Magnet Approach (ZL + X) only when host is NOT using Magnet Spike!
                if !host_uses_magnet_spike && dist > 165.0 && beat < 5 {
                    BTN_ZL | BTN_X
                } else if beat < 3 {
                    BTN_A
                } else {
                    0
                }
            }
            7 => if beat < 4 { BTN_X } else { 0 },                      // Vertical Drop Slash/Smash!
            8 => if beat < 6 { BTN_ZR } else { 0 },                     // Guard Counter / Perfect Guard!
            _ => if beat < 3 { BTN_B } else { 0 },                      // Reposition evade
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    fn combat_accel_axe_sdk(&mut self, stick: u16, dist: f32) {
        // Real MHXR Accel Axe v1.4 (`w18`, `accel_axe.nro` via `HunterPartyV1` — Taunie Li / Custom Rasta):
        // - X -> X -> X slash combos (builds Fuel & Accel, works even during Overheat!)
        // - A Burst Combo A1 / Rising Slash A2 (20F / 15F)
        // - R + X Ground Dash Slash (`1453`, 10F) gap-closer
        // - R + X + A Linked Spinning Combo (`ACT_HYPER_DASH_SLASH`, 36f i-frames!)
        // - ZL + ZR Special Charge -> Full Burst (`ACT_FULL_BURST`) release!
        // - R + B Jet Jump -> mid-air A Burst Fall Dive Slam (controlled when closing in)
        let beat = (self.combo_timer as u32) % 14;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let held = match self.combo_step % 11 {
            0 | 1 | 2 => if beat < 3 { BTN_X } else { 0 },              // X-X-X slash chain (builds Fuel + Accel)
            3 => if beat < 4 { BTN_A } else { 0 },                      // Burst Combo A1 / Rising Slash A2
            4 => {
                if dist > 175.0 && beat < 4 {
                    BTN_R | BTN_X                                       // Ground Dash Slash gap-closer
                } else if beat < 3 {
                    BTN_X
                } else {
                    0
                }
            }
            5 => if beat < 4 { BTN_R | BTN_X | BTN_A } else { 0 },      // Linked Spinning Combo!
            6 => if beat < 10 { BTN_ZL | BTN_ZR } else { 0 },           // Special Charge (`L2+R2`) startup!
            7 => if beat < 4 { BTN_X } else { 0 },                      // Release / follow-up slash!
            8 => if beat < 4 { BTN_A } else { 0 },                      // Follow-up burst slash
            9 => {
                // Only Jet Jump when closing in; never spam Back Avoid out of the arena!
                if dist > 160.0 && beat < 4 {
                    BTN_R | BTN_B                                       // Jet Jump!
                } else if beat < 3 {
                    BTN_X
                } else {
                    0
                }
            }
            _ => if beat < 4 { BTN_A } else { 0 },                      // Mid-air Burst Fall Dive / follow-up!
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    fn combat_insect_glaive(&mut self, stick: u16, dist: f32, r_btn: u32) {
        // Nero (w13 Insect Glaive, Guild style):
        // Periodic Kinsect Harvest (R+X) -> Recall (R+A) to maintain Red/White/Orange extracts,
        // interspersed with rapid X-X-A infinite glaive combos and signature Pole Vault (R+B)
        // + mid-air Spinning Slash (X) mounting pressure!
        let beat = (self.combo_timer as u32) % 13;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let cycle = self.combo_step / 12;
        let step = self.combo_step % 12;
        let held = match step {
            // Every other cycle starts with a Kinsect extract harvest & recall!
            0 if (cycle & 1) == 0 => if beat < 4 { r_btn | BTN_X } else { 0 }, // Launch Kinsect!
            1 if (cycle & 1) == 0 => if beat < 4 { r_btn | BTN_A } else { 0 }, // Recall Kinsect (absorb extract)!
            0 | 1 | 2 => if beat < 3 { BTN_X } else { 0 },                     // Rising / Double Slash
            3 => if beat < 3 { BTN_A } else { 0 },                             // Wide Sweep / Tornado Slash!
            4 | 5 => if beat < 3 { BTN_X } else { 0 },                         // Infinite loop continuation
            6 => if beat < 3 { BTN_A } else { 0 },                             // Heavy Sweeping Finisher
            7 => {
                if dist < 270.0 && beat < 4 {
                    r_btn | BTN_B // Pole Vault leap!
                } else if beat < 3 {
                    BTN_X
                } else {
                    0
                }
            }
            8 => if beat < 4 { BTN_X } else { 0 },                             // Mid-air Spinning Slash (mount build!)
            9 => if beat < 3 { BTN_X } else { 0 },                             // Landing follow-up slash
            10 => if beat < 3 { BTN_A } else { 0 },                            // Follow-up sweep
            _ => if beat < 3 { BTN_B } else { 0 },                             // Evasive roll reset
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    fn combat_charge_blade(&mut self, stick: u16, r_btn: u32) {
        // Master Utsushi (w14 Charge Blade, Guild style):
        // Sword combo (X -> X -> Hold A Charged Double Slash -> X Roundslash GP)
        // -> Load Phials (R+A) -> Morph to Axe (R+X GP)
        // -> Element Discharge I (A) -> ED II (A) -> AED/SAED (X+A, alternating Red Shield cancel R!)
        // -> Morph back to Sword (R GP) -> Evade reposition (B).
        let beat = (self.combo_timer as u32) % 16;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let cycle = self.combo_step / 11;
        let held = match self.combo_step % 11 {
            0 | 1 => if beat < 3 { BTN_X } else { 0 },         // Sword Weak -> Return Slash
            2 => if beat < 11 { BTN_A } else { 0 },            // Hold A: Charged Double Slash (fast phial charge!)
            3 => if beat < 3 { BTN_X } else { 0 },             // Sword Spinning Roundslash (Guard Point!)
            4 => if beat < 5 { r_btn | BTN_A } else { 0 },     // Charge Phials!
            5 => if beat < 4 { r_btn | BTN_X } else { 0 },     // Morph Slash into Axe Mode (Guard Point!)
            6 => if beat < 3 { BTN_A } else { 0 },             // Axe Element Discharge I
            7 => if beat < 3 { BTN_A } else { 0 },             // Axe Element Discharge II (double phial burst)
            8 => {
                if beat < 4 {
                    BTN_X | BTN_A // AED / SAED startup!
                } else if (cycle & 1) == 0 && (8..12).contains(&beat) {
                    r_btn // Even cycles: cancel AED into Elemental Roundslash -> Red Shield Boost!
                } else {
                    0 // Odd cycles: unleash full AED/SAED KO burst!
                }
            }
            9 => if beat < 4 { r_btn } else { 0 },             // Morph back to Sword Mode (Guard Point!)
            _ => if beat < 3 { BTN_B } else { 0 },             // Sidestep / evade reset
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    fn combat_generic_melee(&mut self, stick: u16) {
        let beat = (self.combo_timer as u32) % 15;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let held = if beat < 3 {
            match self.combo_step % 5 {
                0 | 1 => BTN_X,
                2 => BTN_A,
                3 => BTN_X,
                _ => BTN_B,
            }
        } else {
            0
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    // ========================================================================
    // Hunter Arts Triggering & Style-Specific AI (Aerial / Adept / Valor /
    // Frontier Extreme / Hagyoku Style)
    // ========================================================================

    /// Checks live Hunter Art gauges (`PL_ART_GAUGE_CUR` vs `PL_ART_GAUGE_MAX`) and requests
    /// the next ready Hunter Art (rotating across slots 0..=2) through `HunterPartyV1::Sample.arts`
    /// and `PL_ARTS_REQ`.
    fn try_trigger_ready_hunter_art(&mut self, actor: u32, stick: u16) -> bool {
        if self.art_hold_frames > 0 {
            self.commit_pad(0, stick, STICK_FULL);
            return true;
        }
        if self.art_cooldown > 0.0 {
            return false;
        }
        let queued = unsafe { read_u8(actor + PL_ART_QUEUED) };
        if queued != 3 {
            return false;
        }
        for offset in 0..3usize {
            let slot = (self.art_rotate_idx + offset) % 3;
            let cur = unsafe { read_i16(actor + PL_ART_GAUGE_CUR + (slot as u32) * 2) };
            let max = unsafe { read_i16(actor + PL_ART_GAUGE_MAX + (slot as u32) * 2) };
            if max > 0 && cur >= max {
                self.pending_arts = 1u32 << (slot as u32);
                self.art_hold_frames = 4;
                self.art_cooldown = 54.0;
                self.art_rotate_idx = (slot + 1) % 3;
                self.commit_pad(0, stick, STICK_FULL);
                return true;
            }
        }
        false
    }

    /// Aerial Style AI: chains forward Aerial Vaults (`B`) into mid-air weapon slams/volleys,
    /// tailored per weapon (GS aerial charge, Hammer/CB aerial smash, SA aerial morph, Gunner/Bow
    /// aerial volley, DB Demon vault, IG long vault).
    fn combat_aerial_style(
        &mut self,
        actor: u32,
        dx: f32,
        dz: f32,
        cam_yaw: u16,
        dist: f32,
        r_btn: u32,
        bow_ctrl: u8,
    ) {
        let stick = stick_angle_for_dir(dx, dz, cam_yaw);
        let wt = self.loadout.weapon_type;

        // Aerial Bowgun: reload on empty, otherwise mix forward Aerial Vault (B -> A air shot) with bursts.
        if matches!(wt, 4 | 6) {
            let loaded = unsafe { read_u8(actor + PL_BOWGUN_LOADED) };
            if loaded == 0 {
                self.combat_bowgun(dx, dz, cam_yaw, dist);
                return;
            }
            let beat = (self.combo_timer as u32) % 14;
            if beat == 0 {
                self.combo_step = self.combo_step.wrapping_add(1);
            }
            let (held, strength) = match self.combo_step % 6 {
                0 if dist < 340.0 => if beat < 4 { (BTN_B, STICK_FULL) } else { (0, STICK_FULL) },
                1 if dist < 380.0 => if beat < 5 { (BTN_A, 0) } else { (0, 0) }, // Mid-air downward volley!
                2 | 3 | 4 => if beat >= 4 && beat < 7 { (BTN_A, 0) } else { (0, STICK_FULL) },
                _ => if beat < 3 { (BTN_X, 0) } else { (0, 0) },
            };
            self.commit_pad(held, stick, strength);
            return;
        }

        // Aerial Bow: respects bow control type; mixes Aerial Vault + mid-air downwards shot with Lv3 charges.
        if wt == 10 {
            let charge_btn = if bow_ctrl == 1 { r_btn } else { BTN_X };
            let phase = (self.combo_timer as u32) % 36;
            if phase == 0 {
                self.combo_step = self.combo_step.wrapping_add(1);
            }
            if (self.combo_step % 3) == 0 && dist < 310.0 {
                let held = if phase < 4 {
                    BTN_B // Aerial Vault off monster!
                } else if (12..18).contains(&phase) {
                    charge_btn // Mid-air downward arrow volley!
                } else {
                    0
                };
                self.commit_pad(held, stick, STICK_FULL);
                return;
            }
            self.combat_bow(actor, dx, dz, cam_yaw, dist, r_btn, bow_ctrl);
            return;
        }

        // Aerial Dual Blades: Demon Mode + nonstop Aerial Vault spin slashes.
        if wt == 11 {
            self.combat_tonfa_aerial(stick, dist, r_btn);
            return;
        }

        // Aerial Great Sword: Vault (B) -> Hold X mid-air Charge Slash -> landing follow-up!
        if wt == 0 {
            let phase = (self.combo_timer as u32) % 44;
            if phase == 0 {
                self.combo_step = self.combo_step.wrapping_add(1);
            }
            let held = if phase < 4 {
                BTN_B // Aerial Vault!
            } else if (10..28).contains(&phase) {
                BTN_X // Mid-air Aerial Charge Slash!
            } else if (34..37).contains(&phase) {
                BTN_A // Landing Wide Sweep
            } else {
                0
            };
            self.commit_pad(held, stick, STICK_FULL);
            return;
        }

        // General Aerial Melee (SnS / Hammer / Lance / LS / SA / GL / HH / IG / CB):
        // Vault (B) -> Air Attack (X / A / R) -> Landing combo chain -> repeat!
        let beat = (self.combo_timer as u32) % 12;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let held = if beat < 4 {
            match self.combo_step % 7 {
                0 => BTN_B, // Aerial Vault!
                1 => match wt {
                    8 => r_btn,        // Aerial SA mid-air Sword Morph Slash!
                    14 => BTN_X | BTN_A, // Aerial CB mid-air AED burst!
                    9 => BTN_A,        // Aerial GL mid-air Full Burst slam!
                    7 => r_btn,        // Aerial LS mid-air Spirit Slash!
                    _ => BTN_X,        // Mid-air mounting slash/slam!
                },
                2 | 3 => BTN_X, // Landing combo
                4 => match wt {
                    7 | 8 | 12 => r_btn,
                    14 => r_btn | BTN_A, // Phial load
                    _ => BTN_A,
                },
                5 => BTN_B, // Second Aerial Vault!
                _ => BTN_X, // Mid-air finisher!
            }
        } else {
            0
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    /// Adept (Bushido) Style AI: weaves aggressive Adept Evades (`B`) or Adept Guards (`R` for
    /// Lance/GL/CB) directly into monster proximity followed immediately by counter bursts!
    fn combat_adept_style(
        &mut self,
        actor: u32,
        dx: f32,
        dz: f32,
        cam_yaw: u16,
        dist: f32,
        r_btn: u32,
        bow_ctrl: u8,
    ) {
        let stick = stick_angle_for_dir(dx, dz, cam_yaw);
        let wt = self.loadout.weapon_type;

        // Adept Bow: quick Adept Evade -> instant Lv3 charge shot + Power Shot!
        if wt == 10 {
            let charge_btn = if bow_ctrl == 1 { r_btn } else { BTN_X };
            let phase = (self.combo_timer as u32) % 36;
            if phase == 0 {
                self.combo_step = self.combo_step.wrapping_add(1);
            }
            if (self.combo_step % 3) == 0 {
                let act_grp = unsafe { read_u16(actor + PL_ACTION_GROUP) };
                let held = if phase < 4 {
                    BTN_B // Adept Evade trigger!
                } else if (12..22).contains(&phase) {
                    charge_btn // Instant Adept Lv3 charge!
                } else if (25..29).contains(&phase) && act_grp >= 3 {
                    BTN_A // Power Shot follow-up!
                } else {
                    0
                };
                self.commit_pad(held, stick, STICK_FULL);
                return;
            }
            self.combat_bow(actor, dx, dz, cam_yaw, dist, r_btn, bow_ctrl);
            return;
        }

        // Adept Bowgun: Adept Evade -> Power Reload (X) -> Rapid/Power Dash shots!
        if matches!(wt, 4 | 6) {
            let loaded = unsafe { read_u8(actor + PL_BOWGUN_LOADED) };
            if loaded == 0 {
                self.combat_bowgun(dx, dz, cam_yaw, dist);
                return;
            }
            let beat = (self.combo_timer as u32) % 13;
            if beat == 0 {
                self.combo_step = self.combo_step.wrapping_add(1);
            }
            let held = match self.combo_step % 7 {
                0 => if beat < 4 { BTN_B } else { 0 }, // Adept Evade!
                1 => if beat < 4 { BTN_X } else { 0 }, // Adept Power Reload!
                2 | 3 | 4 | 5 => if beat >= 3 && beat < 6 { BTN_A } else { 0 },
                _ => 0,
            };
            self.commit_pad(held, stick, if (self.combo_step % 7) == 0 { STICK_FULL } else { 0 });
            return;
        }

        // Adept Guard weapons (Lance, Gunlance, Charge Blade): timed Guard (R) -> instant Counter (X)!
        if matches!(wt, 3 | 9 | 14) {
            let beat = (self.combo_timer as u32) % 13;
            if beat == 0 {
                self.combo_step = self.combo_step.wrapping_add(1);
            }
            let held = match self.combo_step % 7 {
                0 => if beat < 6 { r_btn } else { 0 },         // Timed Adept Guard window!
                1 => if beat < 4 { BTN_X } else { 0 },         // Instant Adept Cross-Sweep / Full Reload / Counter!
                2 | 3 => if beat < 3 { BTN_A } else { 0 },     // High thrust / Shell / ED follow-up
                4 => if beat < 4 { BTN_X | BTN_A } else { 0 }, // Slam / AED
                5 => if beat < 5 { r_btn } else { 0 },         // Second Adept Guard weave!
                _ => if beat < 3 { BTN_X } else { 0 },
            };
            self.commit_pad(held, stick, STICK_FULL);
            return;
        }

        // Adept Evade melee (GS, SnS, Hammer, LS, SA, DB, HH, IG):
        // Weave Adept Evade (B) -> run-in counter (X / R Spirit / Charge X / Adept Demon Dash)!
        let beat = (self.combo_timer as u32) % 13;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        if wt == 11 && !self.demon_toggled {
            self.demon_toggled = true;
            self.commit_pad(r_btn, stick, STICK_FULL);
            return;
        }
        let held = match self.combo_step % 7 {
            0 => if beat < 4 { BTN_B } else { 0 }, // Adept Evade!
            1 => match wt {
                0 => if beat < 11 { BTN_X } else { 0 },       // Adept Running Charge Slash!
                2 => if beat < 10 { r_btn } else { 0 },       // Adept Hammer Strong Charge!
                7 => if beat < 4 { BTN_X } else { 0 },        // Adept Rising Slash ->
                _ => if beat < 4 { BTN_X } else { 0 },        // Adept Counter Rush!
            },
            2 => match wt {
                7 => if beat < 4 { r_btn } else { 0 },        // Adept Spirit Finisher (instant gauge level up)!
                8 => if beat < 4 { r_btn } else { 0 },        // Adept Morph Double Slash!
                12 => if beat < 4 { r_btn } else { 0 },       // Adept Fast Recital!
                _ => if beat < 3 { BTN_A } else { 0 },
            },
            3 | 4 => if beat < 3 { BTN_X } else { 0 },
            5 => if beat < 3 { BTN_A } else { 0 },
            _ => if beat < 4 { BTN_B } else { 0 },
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    /// Valor (Brave) Style AI: weaves authentic Valor Sheathe (`Y` hold >= 11f -> `Y+X`/`Y+A`
    /// Valor Sheathe Cancel — NEVER releasing `Y` prematurely to avoid accidental sheathing!) to
    /// charge Valor State rapidly, then switches into relentless Valor State offense once active.
    fn combat_valor_style(
        &mut self,
        actor: u32,
        dx: f32,
        dz: f32,
        cam_yaw: u16,
        dist: f32,
        r_btn: u32,
        bow_ctrl: u8,
    ) {
        let stick = stick_angle_for_dir(dx, dz, cam_yaw);
        let wt = self.loadout.weapon_type;
        let in_valor = unsafe { is_valor_state_active(actor) };

        // Valor Bowgun (HBG w04 / LBG w06):
        // - NEVER press `BTN_Y` right after drawing or with a short 4-frame pulse (releasing `Y`
        //   before HBG Valor Sheathe cancel opens triggers `0x2e2808` -> sheaths HBG in a loop!).
        // - Hold `BTN_Y` cleanly for 12-13f before tapping `Y+X` (Valor Reload) / `Y+A` (Valor Shot)
        //   while building Valor Gauge; once in Valor State, focus on Siege (`X+A` -> `A` bursts)
        //   and Valor Sprint/Slide (`B`) without ever sheathing!
        if matches!(wt, 4 | 6) {
            if dist < 210.0 && self.evade_cooldown <= 0.0 {
                let away_yaw = world_dir_to_yaw(-dx, -dz).wrapping_add(if (self.slot & 1) == 0 {
                    0x1800
                } else {
                    0xE800
                });
                let (ax, az) = sin_cos_yaw(away_yaw);
                let away_stick = stick_angle_for_dir(ax, az, cam_yaw);
                self.evade_cooldown = 44.0;
                self.combo_timer = 0.0;
                self.commit_pad(BTN_B, away_stick, STICK_FULL);
                return;
            }
            let loaded = unsafe { read_u8(actor + PL_BOWGUN_LOADED) };
            if loaded == 0 {
                if !in_valor {
                    // Authentic Valor Reload: hold Y cleanly (12f) into Valor Sheathe, then Y+X!
                    let beat = (self.combo_timer as u32) % 28;
                    let held = if beat < 12 {
                        BTN_Y
                    } else if beat < 20 {
                        BTN_Y | BTN_X
                    } else {
                        0
                    };
                    self.commit_pad(held, stick, 0);
                } else {
                    // Already in Valor State: fast standard reload (`BTN_X`) with zero sheathe risk!
                    let beat = (self.combo_timer as u32) % 18;
                    let held = if beat < 4 { BTN_X } else { 0 };
                    self.commit_pad(held, stick, 0);
                }
                return;
            }
            if in_valor {
                // Valor State Active: HBG Valor Siege (`X+A` -> rapid `A` stream) / LBG Valor Step-Shot!
                let beat = (self.combo_timer as u32) % 12;
                if beat == 0 {
                    self.combo_step = self.combo_step.wrapping_add(1);
                }
                let step = self.combo_step % 8;
                let (held, strength) = match step {
                    0 if wt == 4 => if beat < 4 { (BTN_X | BTN_A, 0) } else { (0, 0) }, // Enter Valor Siege!
                    0..=5 => if beat < 4 { (BTN_A, 0) } else { (0, 0) },                // Rapid Valor Fire!
                    6 => if beat < 4 { (BTN_B, STICK_FULL) } else { (0, STICK_FULL) },  // Valor Slide/Step!
                    _ => (0, STICK_FULL),                                               // Re-aim toward monster
                };
                self.commit_pad(held, stick, strength);
            } else {
                // Building Valor Gauge: fire 4 normal shots first, then one clean Valor Sheathe Shot!
                let beat = (self.combo_timer as u32) % 26;
                if beat == 0 {
                    self.combo_step = self.combo_step.wrapping_add(1);
                }
                let step = self.combo_step % 6;
                let (held, strength) = match step {
                    0..=3 => {
                        if beat < 5 {
                            (0, STICK_FULL) // Lock aim toward monster
                        } else if beat < 9 || (beat >= 15 && beat < 19) {
                            (BTN_A, 0) // Fire two shots per beat
                        } else {
                            (0, 0)
                        }
                    }
                    4 => {
                        // Clean Valor Sheathe Shot: hold Y 13f -> Y+A 8f (never early-release sheathe!)
                        if beat < 13 {
                            (BTN_Y, 0)
                        } else if beat < 21 {
                            (BTN_Y | BTN_A, 0)
                        } else {
                            (0, 0)
                        }
                    }
                    _ => if beat < 4 { (BTN_B, STICK_FULL) } else { (0, STICK_FULL) },
                };
                self.commit_pad(held, stick, strength);
            }
            return;
        }

        // Valor Bow: fast charge + double Power Shot (never neutral A melee!).
        if wt == 10 {
            let charge_btn = if bow_ctrl == 1 { r_btn } else { BTN_X };
            let phase = (self.combo_timer as u32) % 46;
            if phase == 0 {
                self.combo_step = self.combo_step.wrapping_add(1);
            }
            let act_grp = unsafe { read_u16(actor + PL_ACTION_GROUP) };
            let held = if !in_valor && (self.combo_step % 3) == 2 {
                // Every 3rd cycle while charging Valor Gauge: hold Y into Valor Sheathe -> Y+Charge!
                if phase < 12 {
                    BTN_Y
                } else if phase < 26 {
                    BTN_Y | charge_btn
                } else {
                    0
                }
            } else if phase < 4 {
                0
            } else if phase < 22 {
                charge_btn // Fast Valor Charge!
            } else if phase < 26 {
                0 // Release Volley!
            } else if phase < 30 && act_grp >= 3 {
                BTN_A // Power Shot 1!
            } else if phase >= 34 && phase < 38 && act_grp >= 3 {
                BTN_A // Valor Double Power Shot 2!
            } else {
                0
            };
            self.commit_pad(held, stick, STICK_FULL);
            return;
        }

        // Valor Melee:
        // - While building Valor Gauge (`!in_valor`): weave proper 11f `Y` -> `Y+X`/`Y+A` Valor
        //   Sheathe Cancels (period 22f) to fill Valor Gauge cleanly without accidental sheathing!
        // - Once Valor State is active (`in_valor`): unleash nonstop Valor State aggression!
        if !in_valor {
            let beat = (self.combo_timer as u32) % 22;
            if beat == 0 {
                self.combo_step = self.combo_step.wrapping_add(1);
            }
            let held = match self.combo_step % 6 {
                0 => if beat < 11 { BTN_Y } else if beat < 18 { BTN_Y | BTN_X } else { 0 }, // Valor Sheathe Cancel X!
                1 => if beat < 4 { BTN_X } else if beat >= 11 && beat < 15 { BTN_A } else { 0 },
                2 => if beat < 11 { BTN_Y } else if beat < 18 { BTN_Y | BTN_A } else { 0 }, // Valor Sheathe Cancel A!
                3 => match wt {
                    7 => if beat < 4 || (beat >= 11 && beat < 15) { r_btn } else { 0 },
                    0 => if beat < 14 { BTN_X } else { 0 },
                    2 => if beat < 14 { r_btn } else { 0 },
                    _ => if beat < 4 || (beat >= 11 && beat < 15) { BTN_X } else { 0 },
                },
                4 => if beat < 11 { BTN_Y } else if beat < 18 { BTN_Y | r_btn } else { 0 }, // Valor Sheathe Cancel R!
                _ => if beat < 4 { BTN_B } else { 0 },
            };
            self.commit_pad(held, stick, STICK_FULL);
            return;
        }

        let beat = (self.combo_timer as u32) % 13;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let held = match self.combo_step % 8 {
            0 | 1 => match wt {
                0 => if beat < 11 { BTN_X } else { 0 },          // Valor GS Fast Strong Charge!
                2 => if beat < 10 { r_btn } else { 0 },          // Valor Hammer Charge Chain!
                7 => if beat < 4 { r_btn } else { 0 },           // Valor LS Guard-Point Counter / Spirit I!
                11 => if beat < 5 { r_btn } else { 0 },          // Valor DB Guard-Point Dash!
                8 => if beat < 4 { r_btn } else { 0 },           // Valor SA Double Morph!
                14 => if beat < 4 { r_btn | BTN_A } else { 0 },  // Valor CB Phial Load!
                _ => if beat < 3 { BTN_X } else { 0 },
            },
            2 | 3 => match wt {
                7 => if beat < 3 { r_btn } else { 0 },           // Valor LS Spirit II/III!
                14 => if beat < 3 { BTN_A } else { 0 },          // Valor CB ED II/III loop!
                _ => if beat < 3 { BTN_X } else { 0 },
            },
            4 | 5 => if beat < 4 { BTN_A } else { 0 },
            6 => if dist < 210.0 && beat < 4 { BTN_X | BTN_A } else if beat < 3 { BTN_X } else { 0 },
            _ => if beat < 3 { BTN_B } else { 0 },               // Valor Step!
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    /// Frontier Extreme Style (`极之型`, `1-frontier-weapons` SDK Style IDs `10..=15`) AI:
    /// Tailored for all 6 Extreme Style weapons (GS/SnS/LS/SA/GL/DB) using Extreme Run (`R`),
    /// Extreme Guard/Counter (`R`/`ZR`), Light Blade / Burst finishers (`X+A`), and rapid chains.
    fn combat_extreme_style(&mut self, stick: u16, dist: f32, r_btn: u32) {
        let wt = self.loadout.weapon_type;
        let beat = (self.combo_timer as u32) % 13;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let held = match wt {
            // Extreme Great Sword (10): Extreme Dash -> Guard Slash -> Heavy Charge X -> Upward Finisher!
            0 => match self.combo_step % 8 {
                0 => if dist > 160.0 && beat < 8 { r_btn } else if beat < 4 { BTN_X } else { 0 },
                1 | 2 => if beat < 11 { BTN_X } else { 0 },      // Hold X Extreme Charge!
                3 => if beat < 4 { BTN_A } else { 0 },           // Wide Guard/Side Slash
                4 => if beat < 4 { BTN_X | BTN_A } else { 0 },   // Extreme Rising/Heavy Finisher
                5 => if beat < 6 { r_btn } else { 0 },           // Guard Slash parry stance
                6 => if beat < 3 { BTN_X } else { 0 },
                _ => if beat < 3 { BTN_B } else { 0 },
            },
            // Extreme Sword & Shield (14): Rapid X-X-A + Extreme Dash Rush + Shield Thrust + X+A Finisher!
            1 => match self.combo_step % 8 {
                0 | 1 => if beat < 3 { BTN_X } else { 0 },
                2 | 3 => if beat < 3 { BTN_A } else { 0 },
                4 => if beat < 4 { BTN_X | BTN_A } else { 0 },   // Extreme Lunging/Sliding Slash!
                5 => if beat < 5 { r_btn | BTN_X } else { 0 },   // Extreme Guard Slash!
                6 => if beat < 3 { BTN_A } else { 0 },
                _ => if beat < 3 { BTN_B } else { 0 },
            },
            // Extreme Long Sword (12): Spirit Build -> Extreme Counter (`R`/`X+A`) -> Extreme Spirit Release!
            7 => match self.combo_step % 9 {
                0 | 1 => if beat < 3 { BTN_X } else { 0 },
                2 => if beat < 3 { BTN_A } else { 0 },
                3 => if beat < 4 { BTN_X | BTN_A } else { 0 },   // Extreme Fade/Counter!
                4 | 5 | 6 | 7 => if beat < 4 { r_btn } else { 0 }, // Extreme Spirit Combo chain!
                _ => if beat < 3 { BTN_B } else { 0 },
            },
            // Extreme Switch Axe (13): Sword Mode Guard + Double Slash + Light Blade Discharge (`X+A`)!
            8 => match self.combo_step % 9 {
                0 => if beat < 4 { r_btn } else { 0 },           // Morph / Guard Parry!
                1 | 2 => if beat < 3 { BTN_X } else { 0 },
                3 | 4 => if beat < 3 { BTN_A } else { 0 },
                5 => if beat < 5 { BTN_X | BTN_A } else { 0 },   // Extreme Light Blade Discharge!
                6 => if beat < 4 { r_btn } else { 0 },           // Morph Slash!
                7 => if beat < 3 { BTN_X } else { 0 },
                _ => if beat < 3 { BTN_B } else { 0 },
            },
            // Extreme Gunlance (15): Extreme Dash -> Thrust + Blast Shelling + Wyvern / Full Burst!
            9 => match self.combo_step % 8 {
                0 | 1 => if beat < 3 { BTN_X } else { 0 },
                2 => if beat < 4 { BTN_A } else { 0 },           // Blast Shelling!
                3 => if beat < 4 { BTN_X | BTN_A } else { 0 },   // Extreme Slam / Wyvern!
                4 => if beat < 4 { BTN_A } else { 0 },           // Full Burst!
                5 => if beat < 5 { r_btn | BTN_A } else { 0 },   // Quick Reload!
                6 => if beat < 5 { r_btn } else { 0 },           // Extreme Guard!
                _ => if beat < 3 { BTN_B } else { 0 },
            },
            // Extreme Dual Blades (11): True Demon Mode -> Extreme Dash Spin + Aerial/Demon Flurry!
            11 => {
                if !self.demon_toggled {
                    self.demon_toggled = true;
                    self.commit_pad(r_btn, stick, STICK_FULL);
                    return;
                }
                match self.combo_step % 7 {
                    0 | 1 => if beat < 3 { BTN_X } else { 0 },
                    2 => if beat < 3 { BTN_A } else { 0 },
                    3 => if beat < 4 { BTN_X | BTN_A } else { 0 }, // Extreme Demon Flurry!
                    4 => if beat < 4 { r_btn | BTN_X } else { 0 }, // Extreme Dash Spin!
                    5 => if beat < 3 { BTN_X } else { 0 },
                    _ => if beat < 3 { BTN_B } else { 0 },
                }
            }
            _ => if beat < 3 { BTN_X } else { 0 },
        };
        self.commit_pad(held, stick, STICK_FULL);
    }

    /// Hagyoku Style (`霸玉风格`, `mods/霸玉风格` SDK Style IDs `50033..=50036`) AI:
    /// Dedicated combat routines for all 4 Hagyoku weapons:
    /// - Lance (`50033`): Aggressive Guard-Advance + High-Thrust + Shield-Rush Counter loop
    /// - HBG (`50034`): Mobile Power Shot / Siege bursts + clean virtual-pouch reload
    /// - Charge Blade (`50035`): Rapid Charged Double Slash -> Phials -> Morph Axe -> AED/SAED
    /// - Bow (`50036`): Kite + Hagyoku Fast Charge Volley + Power Shot (zero neutral melee)
    fn combat_hagyoku_style(
        &mut self,
        actor: u32,
        dx: f32,
        dz: f32,
        cam_yaw: u16,
        dist: f32,
        r_btn: u32,
        bow_ctrl: u8,
    ) {
        let stick = stick_angle_for_dir(dx, dz, cam_yaw);
        match self.loadout.weapon_type {
            // Hagyoku Lance (50033)
            3 => {
                let beat = (self.combo_timer as u32) % 13;
                if beat == 0 {
                    self.combo_step = self.combo_step.wrapping_add(1);
                }
                let held = match self.combo_step % 8 {
                    0 => if beat < 5 { r_btn | BTN_X } else { 0 }, // Guard Advance / Shield Rush!
                    1 | 2 => if beat < 3 { BTN_A } else { 0 },     // High Thrust I-II
                    3 => if beat < 4 { BTN_X | BTN_A } else { 0 }, // Hagyoku Charge / Wide Sweep!
                    4 => if beat < 5 { r_btn | BTN_A } else { 0 }, // Counter-Thrust Guard!
                    5 | 6 => if beat < 3 { BTN_X } else { 0 },
                    _ => if beat < 3 { BTN_B } else { 0 },         // Side/Back Step
                };
                self.commit_pad(held, stick, STICK_FULL);
            }
            // Hagyoku Heavy Bowgun (50034)
            4 => {
                let loaded = unsafe { read_u8(actor + PL_BOWGUN_LOADED) };
                if loaded == 0 {
                    self.combat_bowgun(dx, dz, cam_yaw, dist);
                    return;
                }
                if dist < 210.0 && self.evade_cooldown <= 0.0 {
                    let away_yaw = world_dir_to_yaw(-dx, -dz).wrapping_add(0x1800);
                    let (ax, az) = sin_cos_yaw(away_yaw);
                    let away_stick = stick_angle_for_dir(ax, az, cam_yaw);
                    self.evade_cooldown = 36.0;
                    self.commit_pad(BTN_B, away_stick, STICK_FULL);
                    return;
                }
                let beat = (self.combo_timer as u32) % 13;
                if beat == 0 {
                    self.combo_step = self.combo_step.wrapping_add(1);
                }
                let (held, strength) = match self.combo_step % 7 {
                    0 => if beat < 4 { (BTN_X | BTN_A, 0) } else { (0, STICK_FULL) }, // Hagyoku Stance / Siege burst
                    1 | 2 | 3 | 4 => if beat >= 3 && beat < 6 { (BTN_A, 0) } else { (0, STICK_FULL) }, // Fire bursts!
                    5 => if beat < 4 { (r_btn, 0) } else { (0, 0) },                  // Aim / Hagyoku special
                    _ => if beat < 3 { (BTN_B, STICK_FULL) } else { (0, 0) },         // Evade slide
                };
                self.commit_pad(held, stick, strength);
            }
            // Hagyoku Charge Blade (50035)
            14 => {
                let beat = (self.combo_timer as u32) % 14;
                if beat == 0 {
                    self.combo_step = self.combo_step.wrapping_add(1);
                }
                let cycle = self.combo_step / 10;
                let held = match self.combo_step % 10 {
                    0 => if beat < 3 { BTN_X } else { 0 },
                    1 => if beat < 10 { BTN_A } else { 0 },            // Fast Charged Double Slash
                    2 => if beat < 5 { r_btn | BTN_A } else { 0 },     // Load Phials
                    3 => if beat < 4 { r_btn | BTN_X } else { 0 },     // Morph to Axe
                    4 | 5 => if beat < 3 { BTN_A } else { 0 },         // ED I / ED II
                    6 => {
                        if beat < 4 {
                            BTN_X | BTN_A                              // Hagyoku AED / SAED!
                        } else if (cycle & 1) == 0 && (7..11).contains(&beat) {
                            r_btn                                      // Shield Boost cancel
                        } else {
                            0
                        }
                    }
                    7 => if beat < 4 { BTN_X } else { 0 },             // Follow-up Axe chop
                    8 => if beat < 4 { r_btn } else { 0 },             // Morph back to Sword GP
                    _ => if beat < 3 { BTN_B } else { 0 },
                };
                self.commit_pad(held, stick, STICK_FULL);
            }
            // Hagyoku Bow (50036)
            10 => {
                let charge_btn = if bow_ctrl == 1 { r_btn } else { BTN_X };
                if dist < 190.0 && self.evade_cooldown <= 0.0 {
                    let away_yaw = world_dir_to_yaw(-dx, -dz).wrapping_add(0x2000);
                    let (ax, az) = sin_cos_yaw(away_yaw);
                    let away_stick = stick_angle_for_dir(ax, az, cam_yaw);
                    self.evade_cooldown = 36.0;
                    self.commit_pad(BTN_B, away_stick, STICK_FULL);
                    return;
                }
                let phase = (self.combo_timer as u32) % 38;
                if phase == 0 {
                    self.combo_step = self.combo_step.wrapping_add(1);
                }
                let act_grp = unsafe { read_u16(actor + PL_ACTION_GROUP) };
                let (held, strength) = if phase < 3 {
                    (0, STICK_FULL)
                } else if phase < 22 {
                    (charge_btn, STICK_FULL) // Hagyoku Rapid Charge!
                } else if phase < 26 {
                    (0, 0) // Release Volley!
                } else if phase < 30 && act_grp >= 3 {
                    (BTN_A, 0) // Power Shot follow-up!
                } else if phase >= 32 && phase < 35 && act_grp >= 3 {
                    (BTN_B, STICK_FULL) // Charge-step evade!
                } else {
                    (0, STICK_FULL)
                };
                self.commit_pad(held, stick, strength);
            }
            _ => self.combat_generic_melee(stick),
        }
    }

    #[inline]
    fn commit_pad(&mut self, held: u32, stick_angle: u16, stick_strength: u32) {
        let prev = self.prev_held;
        self.pad = VirtualPad {
            held,
            pressed: held & !prev,
            released: prev & !held,
            stick_angle,
            stick_strength,
        };
        self.world_yaw = self
            .last_cam_yaw
            .wrapping_add(stick_angle)
            .wrapping_add(0xC000);
        self.prev_held = held;
    }
}

/// Converts a world direction `(dx, dz)` into MHGU's exact camera-relative `stick_angle`
/// (`0x27f5d0`: `world_yaw = (cam_yaw + stick_angle + 0xC000) & 0xFFFF`).
#[inline]
fn stick_angle_for_dir(dx: f32, dz: f32, cam_yaw: u16) -> u16 {
    let desired_world_yaw = world_dir_to_yaw(dx, dz);
    desired_world_yaw.wrapping_sub(cam_yaw).wrapping_add(0x4000)
}

unsafe fn needs_party_heal(
    base: u32,
    splayer: u32,
    local_actor: u32,
    area: u8,
    threshold_pct: i32,
) -> bool {
    // Check local player first.
    if unsafe { read_u8(local_actor + PL_AREA) } == area {
        let hp = unsafe { read_i16(local_actor + PL_HEALTH) } as i32;
        let max_hp = unsafe { read_i16(local_actor + PL_MAX_HEALTH) } as i32;
        if hp > 0 && max_hp > 0 && hp * 100 < max_hp * threshold_pct {
            return true;
        }
    }
    // Check AI teammates.
    for slot in 1..4u32 {
        let p = unsafe { get_player_slot(base, splayer, slot) };
        if p != 0 && unsafe { read_u8(p + PL_AREA) } == area {
            let hp = unsafe { read_i16(p + PL_HEALTH) } as i32;
            let max_hp = unsafe { read_i16(p + PL_MAX_HEALTH) } as i32;
            if hp > 0 && max_hp > 0 && hp * 100 < max_hp * threshold_pct {
                return true;
            }
        }
    }
    false
}

/// Scans `sEnemy` roster (`0x1851fe0`, slots `0..10`) for the nearest living large monster
/// in `area`.
unsafe fn find_nearest_monster(base: u32, area: u8, from_pos: [f32; 3]) -> Option<TargetInfo> {
    let roster = unsafe { get_senemy(base) };
    if roster == 0 {
        return None;
    }
    if (unsafe { read_u8(roster + ENEMY_ROSTER_ACTIVE) } & 1) == 0 {
        return None;
    }

    let mut best: Option<TargetInfo> = None;

    for slot in 0..MAX_ENEMY_SLOTS {
        let em = unsafe { read_u32(roster + ENEMY_ROSTER_ARR + (slot as u32) * 4) };
        if em == 0 {
            continue;
        }
        if unsafe { read_u8(em + EM_INIT_FLAG) } == 0 || unsafe { read_u8(em + EM_STATE_FLAG) } != 1 {
            continue;
        }
        if unsafe { read_u8(em + EM_AREA) } != area {
            continue;
        }
        let st = unsafe { read_u32(em + EM_STATUS_PTR) };
        if st == 0 {
            continue;
        }
        if unsafe { read_u8(st + EM_ST_ALIVE) } == 0 {
            continue;
        }
        let hp = unsafe { read_i32(st + EM_ST_HP) };
        if hp <= 0 {
            continue;
        }
        let max_hp = unsafe { read_i32(st + EM_ST_MAX_HP) };

        let px = unsafe { read_f32(st + EM_ST_POS_X) };
        let py = unsafe { read_f32(st + EM_ST_POS_Y) };
        let pz = unsafe { read_f32(st + EM_ST_POS_Z) };
        if !px.is_finite() || !py.is_finite() || !pz.is_finite() {
            continue;
        }

        let dx = px - from_pos[0];
        let dz = pz - from_pos[2];
        let dist_sq = dx * dx + dz * dz;

        if best.map_or(true, |b| dist_sq < b.dist_sq) {
            best = Some(TargetInfo {
                slot_idx: slot,
                pos: [px, py, pz],
                dist_sq,
                dist: sqrtf(dist_sq),
                hp,
                max_hp,
                capture_target: unsafe { is_monster_capture_target(base, em) },
            });
        }
    }

    best
}
