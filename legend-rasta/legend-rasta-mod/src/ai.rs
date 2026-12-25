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
use crate::equip::place_near_local;
use crate::offsets::*;
use crate::presets::{RastaLoadout, RastaRole};

/// Full stick tilt required by `getStickTier (0x27e608)` to return tier 2 (`> 109`),
/// which `Idle -> Run (0x2b95d8)` requires (`cmp r0, #1; bgt`).
const STICK_FULL: u32 = 127;

#[derive(Copy, Clone, Eq, PartialEq)]
pub enum AiState {
    IdleFollow,
    Approach,
    Combat,
    Support,
    AreaFollow,
    RecoverDown,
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
    pub placed_after_init: bool,
    pub following_active: bool,
    pub far_idle_timer: f32,
    pub far_leash_timer: f32,
    pub airborne_frames: f32,
    pub vert_sep_frames: f32,
    pub blocked_edge_hits: u8,
    pub rescue_cooldown: f32,
    pub cliff_action_frames: f32,
    pub stuck_timer: f32,
    pub stuck_anchor: [f32; 3],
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
            placed_after_init: false,
            following_active: false,
            far_idle_timer: 0.0,
            far_leash_timer: 0.0,
            airborne_frames: 0.0,
            vert_sep_frames: 0.0,
            blocked_edge_hits: 0,
            rescue_cooldown: 0.0,
            cliff_action_frames: 0.0,
            stuck_timer: 0.0,
            stuck_anchor: [0.0; 3],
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
        self.state_timer = 0.0;
        self.combo_timer = 0.0;
        self.combo_step = 0;
        self.evade_cooldown = 0.0;
        self.support_cooldown = 180.0; // wait 6s after quest start before first Lifepowder
        self.self_heal_cooldown = 120.0;
        self.area_diff_timer = 0.0;
        self.recover_timer = 0.0;
        self.charge_hold_frames = 0.0;
        self.demon_toggled = false;
        self.support_did_heal = false;
        self.placed_after_init = false;
        self.following_active = false;
        self.far_idle_timer = 0.0;
        self.far_leash_timer = 0.0;
        self.airborne_frames = 0.0;
        self.vert_sep_frames = 0.0;
        self.blocked_edge_hits = 0;
        self.rescue_cooldown = 0.0;
        self.cliff_action_frames = 0.0;
        self.stuck_timer = 0.0;
        self.stuck_anchor = [0.0; 3];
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
        self.recover_timer = 0.0;
        self.area_diff_timer = 0.0;
        self.far_leash_timer = 0.0;
        self.airborne_frames = 0.0;
        self.vert_sep_frames = 0.0;
        self.blocked_edge_hits = 0;
        self.rescue_cooldown = 0.0;
        self.cliff_action_frames = 0.0;
        self.stuck_timer = 0.0;
        self.stuck_anchor = [0.0; 3];
    }

    pub fn enter_recover_down(&mut self, cfg: &GlobalConfig) {
        self.state = AiState::RecoverDown;
        self.recover_timer = cfg.recover_frames;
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
        engagement: &EngagementTracker,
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
                }
                self.state = AiState::IdleFollow;
                self.state_timer = 0.0;
            }
            return 0;
        }

        // 2. Area-change synchronization with local player.
        let my_area = unsafe { read_u8(actor + PL_AREA) };
        let local_area = unsafe { read_u8(local_actor + PL_AREA) };
        if my_area != local_area {
            self.state = AiState::AreaFollow;
            self.area_diff_timer += dt;
            self.far_leash_timer = 0.0;
            self.airborne_frames = 0.0;
            self.vert_sep_frames = 0.0;
            self.blocked_edge_hits = 0;
            self.cliff_action_frames = 0.0;
            self.stuck_timer = 0.0;
            self.commit_pad(0, 0, 0);
            if self.area_diff_timer >= cfg.area_follow_delay_frames {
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
                self.area_diff_timer = 0.0;
                self.rescue_cooldown = 60.0;
                self.state = AiState::IdleFollow;
                self.state_timer = 0.0;
                self.combo_step = 0;
                self.combo_timer = 0.0;
            }
            return 0;
        } else {
            self.area_diff_timer = 0.0;
        }

        // 2b. Universal Out-of-Bounds, NaN, Blocked-Zone-Exit, Cliff-Freeze & Anti-Flicker
        //     Watchdog (protects Volcanic Hollow / Ingle Isle cliff exits & prevents rapid pop-in/out).
        let cur_x = unsafe { read_f32(actor + PL_POS_X) };
        let cur_y = unsafe { read_f32(actor + PL_POS_Y) };
        let cur_z = unsafe { read_f32(actor + PL_POS_Z) };
        let lx = unsafe { read_f32(local_actor + PL_POS_X) };
        let local_y = unsafe { read_f32(local_actor + PL_POS_Y) };
        let lz = unsafe { read_f32(local_actor + PL_POS_Z) };

        let pos_invalid = !cur_x.is_finite() || !cur_y.is_finite() || !cur_z.is_finite();
        let floor_y = unsafe { read_f32(actor + PL_FLOOR_Y) };
        let airborne_flag = (unsafe { read_u8(actor + PL_WEAPON_DRAWN) } & PL_AIRBORNE_BIT) != 0;
        let above_floor = if !pos_invalid && floor_y.is_finite() {
            cur_y - floor_y
        } else {
            0.0
        };
        // Require real vertical displacement off the cached floor (`above_floor.abs() > 45.0`)
        // for `airborne_flag` (`0x2749 & 0x40`), because grounded Hunting Horn swings/recitals
        // set bit `0x40` while standing flat on the ground (`above_floor == 0`).
        let is_in_air = above_floor > 120.0
            || above_floor < -140.0
            || (airborne_flag && above_floor.abs() > 45.0);
        let hit_blocked_drop = crate::take_blocked_transition(self.slot);
        let act_grp = unsafe { read_u16(actor + PL_ACTION_GROUP) };
        let act_slt = unsafe { read_u16(actor + PL_ACTION_SLOT) };

        let player_dist = if !pos_invalid && lx.is_finite() && lz.is_finite() {
            let pdx = lx - cur_x;
            let pdz = lz - cur_z;
            sqrtf(pdx * pdx + pdz * pdz)
        } else {
            0.0
        };
        let y_sep = if !pos_invalid && local_y.is_finite() {
            (cur_y - local_y).abs()
        } else {
            0.0
        };

        if hit_blocked_drop {
            self.blocked_edge_hits = self.blocked_edge_hits.saturating_add(1);
        } else if (self.tick_counter % 30) == 0 && self.blocked_edge_hits > 0 {
            self.blocked_edge_hits -= 1;
        }

        if is_in_air {
            self.airborne_frames += dt;
        } else {
            self.airborne_frames = 0.0;
        }

        // Detect stuck climb / cliff-jump / jump-zone-exit actions (`group == 1, slot >= 80`,
        // e.g. Volcanic Hollow ledges) that hang when the Rasta cannot cross an area boundary.
        if act_grp == 1 && act_slt >= 80 && player_dist > 180.0 {
            self.cliff_action_frames += dt;
        } else {
            self.cliff_action_frames = 0.0;
        }

        // General stuck-motion watchdog: if trying to move (`stick_strength > 0`) outside an
        // attack (`act_grp < 3`) and barely moving (< 25 units) for 3.5s, rescue cleanly.
        if !pos_invalid && self.pad.stick_strength > 0 && act_grp < 3 && player_dist > 220.0 {
            let sdx = cur_x - self.stuck_anchor[0];
            let sdy = cur_y - self.stuck_anchor[1];
            let sdz = cur_z - self.stuck_anchor[2];
            if sdx * sdx + sdy * sdy + sdz * sdz < 25.0 * 25.0 {
                self.stuck_timer += dt;
            } else {
                self.stuck_anchor = [cur_x, cur_y, cur_z];
                self.stuck_timer = 0.0;
            }
        } else if !pos_invalid {
            self.stuck_anchor = [cur_x, cur_y, cur_z];
            self.stuck_timer = 0.0;
        }

        // Allow high-mobility SDK aerial attacks (Accel Axe Jet Jump / Tonfa Air Dance) up to 5s
        // during active Combat, while rescuing cliff-drop air-locks outside Combat in 2.5s.
        let air_limit = if self.state == AiState::Combat && self.sdk_ext_controller {
            150.0
        } else {
            75.0
        };

        // Generous vertical separation thresholds (5s @ >450..520 units) prevent false pop-in/out
        // teleports on hilly terrain like Ancestral Steppe & Volcanic Hollow.
        let y_limit_dist = if self.state == AiState::Combat { 520.0 } else { 450.0 };
        let y_limit_frames = 150.0;
        if y_sep > y_limit_dist {
            self.vert_sep_frames += dt;
        } else {
            self.vert_sep_frames = 0.0;
        }

        // Universal XZ distance leash (generous 3400-unit radius during active Combat so fighting
        // mobile monsters across large arenas like Sanctuary/Arena doesn't yank Rastas mid-combo).
        if (self.state == AiState::Combat && player_dist > 3400.0)
            || (self.state != AiState::Combat && player_dist > 2400.0)
        {
            self.far_leash_timer += dt * 1.5;
        } else if player_dist > 1700.0 && self.state != AiState::Combat {
            self.far_leash_timer += dt;
        } else {
            self.far_leash_timer = 0.0;
        }

        // Blocking `sStage::triggerAreaTransition (0x50491c)` even ONCE during a jump-to-zone-exit
        // freezes MHGU's transition action permanently -> always rescue immediately on `hit_blocked_drop`!
        let need_immediate_rescue = pos_invalid || hit_blocked_drop;
        let need_soft_rescue = self.rescue_cooldown <= 0.0
            && (self.airborne_frames >= air_limit
                || self.vert_sep_frames >= y_limit_frames
                || self.far_leash_timer >= 120.0
                || self.cliff_action_frames >= 90.0
                || self.stuck_timer >= 105.0);
        if need_immediate_rescue || need_soft_rescue {
            forge::log::prelude::error!(
                "[legend_rasta] rescued slot {} '{}' (nan={} edge={} air={:.0} cliff={:.0} stuck={:.0} dist={:.0} y_sep={:.0} act=({},{}) sdk_sim={})",
                self.slot,
                self.loadout.name_str(),
                pos_invalid,
                hit_blocked_drop,
                self.airborne_frames,
                self.cliff_action_frames,
                self.stuck_timer,
                player_dist,
                y_sep,
                act_grp,
                act_slt,
                self.sdk_simulated
            );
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
            self.vert_sep_frames = 0.0;
            self.far_leash_timer = 0.0;
            self.far_idle_timer = 0.0;
            self.blocked_edge_hits = 0;
            self.cliff_action_frames = 0.0;
            self.stuck_timer = 0.0;
            self.stuck_anchor = [lx, local_y, lz];
            self.rescue_cooldown = 90.0; // 3s cooldown eliminates flickering / pop-in-out
            self.following_active = false;
            self.wander_active = false;
            self.combo_step = 0;
            self.combo_timer = 0.0;
            self.commit_pad(0, 0, 0);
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

        // 4. Support / Lifepowder party heal (Flora & Chilka primarily; staggered team-wide so
        //    two healers take turns instead of double-healing on the exact same frame).
        let is_healer = matches!(self.loadout.role, RastaRole::Support | RastaRole::Horn);
        if self.state == AiState::Support {
            return unsafe {
                self.tick_support(base, splayer, local_actor, cfg, party_heal_lockout)
            };
        }
        if self.support_cooldown <= 0.0
            && *party_heal_lockout <= 0.0
            && (is_healer || self.slot == 1)
        {
            let threshold = if is_healer {
                cfg.support_heal_pct
            } else {
                // Non-healer slot 1 fallback only triggers at emergency <= 38%
                core::cmp::min(cfg.support_heal_pct, 38)
            };
            if unsafe { needs_party_heal(base, splayer, local_actor, my_area, threshold) } {
                // Reserve team-wide Lifepowder slot immediately so no sibling healer triggers too!
                *party_heal_lockout = cfg.party_heal_stagger_frames;
                self.state = AiState::Support;
                self.state_timer = 0.0;
                self.support_did_heal = false;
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

        // Capture Quest protection: when this monster is an active Capture objective (`sQuest`
        // bit `0x40000`) and its HP drops to <= 26% (capturable threshold), immediately hold fire,
        // sheathe weapons, and back off so Legend Rastas NEVER accidentally slay a capture target!
        let hold_for_capture =
            target.capture_target && target.max_hp > 0 && target.hp * 100 <= target.max_hp * 26;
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
        self.far_idle_timer = 0.0;

        // 6. Combat vs Approach decision (tight melee reach vs gunner critical distance).
        let (engage_dist, leave_combat_dist) = match self.loadout.weapon_type {
            4 | 6 => (650.0, 960.0),           // HBG / LBG critical distance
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
        party_heal_lockout: &mut f32,
    ) -> i32 {
        let actor = self.actor;
        let drawn = unsafe { (read_u8(actor + PL_WEAPON_DRAWN) & 1) != 0 };
        let mut held = 0u32;
        let mut heal_local = 0i32;

        // Brief sheathe / Lifepowder animation pause (~0.5s) then apply party heal.
        if self.state_timer < 12.0 && drawn {
            if (self.tick_counter % 8) == 0 {
                held = BTN_Y;
            }
        } else if !self.support_did_heal && self.state_timer >= 14.0 {
            self.support_did_heal = true;
            *party_heal_lockout = cfg.party_heal_stagger_frames;
            let my_area = unsafe { read_u8(actor + PL_AREA) };
            let heal = cfg.support_heal_amount;

            // Request deferred native `modifyHealth` on local player (plays HUD green bar gain!).
            if unsafe { read_u8(local_actor + PL_AREA) } == my_area {
                let lhp = unsafe { read_i16(local_actor + PL_HEALTH) } as i32;
                let lmax = unsafe { read_i16(local_actor + PL_MAX_HEALTH) } as i32;
                if lhp > 0 && lhp < lmax {
                    heal_local = heal;
                }
            }

            // Heal all same-area AI teammates.
            for s in 1..4u32 {
                let mate = unsafe { get_player_slot(base, splayer, s) };
                if mate != 0 && unsafe { read_u8(mate + PL_AREA) } == my_area {
                    let hp = unsafe { read_i16(mate + PL_HEALTH) } as i32;
                    let max_hp = unsafe { read_i16(mate + PL_MAX_HEALTH) } as i32;
                    if hp > 0 && hp < max_hp {
                        let next = core::cmp::min(hp + heal, max_hp) as i16;
                        unsafe {
                            write_i16(mate + PL_HEALTH, next);
                            write_i16(mate + PL_RED_HEALTH, next);
                        }
                    }
                }
            }

            self.support_cooldown = cfg.support_heal_cooldown_frames;
        }

        self.commit_pad(held, 0, 0);

        if self.state_timer >= 26.0 {
            self.state = AiState::IdleFollow;
            self.state_timer = 0.0;
        }
        heal_local
    }

    fn tick_idle_follow(
        &mut self,
        base: u32,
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

        // Anti-cliff-stuck catch-up: if separated very far away in the same area (e.g. stuck behind
        // a Base Camp ledge), warp smoothly back behind the player after ~3.5 seconds.
        if player_dist > 1500.0 {
            self.far_idle_timer += dt;
            if self.far_idle_timer >= 105.0 {
                unsafe {
                    place_near_local(
                        base,
                        self.actor,
                        local_actor,
                        self.slot,
                        true,
                        self.sdk_ext_controller,
                    )
                };
                self.far_idle_timer = 0.0;
                self.following_active = false;
                self.wander_active = false;
                self.wander_timer = 45.0;
                self.commit_pad(0, 0, 0);
                return;
            }
        } else {
            self.far_idle_timer = 0.0;
        }

        // Always sheathe weapon out of combat so Rastas can roam & travel freely.
        if drawn && (self.tick_counter % 12) < 3 {
            self.commit_pad(BTN_Y, 0, 0);
            return;
        }

        // 1. Loose catch-up leash when the player travels across the zone:
        //    Only start chasing once > 480 units away, stop once comfortably within 280 units.
        if self.following_active {
            if player_dist < 280.0 {
                self.following_active = false;
                self.wander_active = false;
                self.wander_timer = 35.0 + (self.next_rand() % 55) as f32;
                self.commit_pad(0, 0, 0);
                return;
            }
        } else if player_dist > 480.0 {
            self.following_active = true;
            self.wander_active = false;
        }

        if self.following_active {
            // Aim for a loose offset behind/flanking the player rather than crowding their exact heels.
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
            let stick = stick_angle_for_dir(dx, dz, cam_yaw);
            let held = if !drawn && player_dist > 560.0 {
                r_btn
            } else {
                0
            };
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
        let flank_yaw: u16 = match self.slot {
            1 => base_yaw.wrapping_add(0x0A00), // slight right flank
            2 => base_yaw.wrapping_sub(0x0A00), // slight left flank
            _ => base_yaw,                      // straight center
        };
        let (sx, sz) = sin_cos_yaw(flank_yaw);
        let stick = stick_angle_for_dir(sx, sz, cam_yaw);

        // If far away with weapon drawn, sheathe first so we can sprint!
        let sheathe_dist = if matches!(self.loadout.weapon_type, 4 | 6 | 10) {
            1080.0
        } else {
            720.0
        };
        if drawn && target.dist > sheathe_dist {
            let held = if (self.tick_counter % 14) < 3 { BTN_Y } else { 0 };
            self.commit_pad(held, stick, STICK_FULL);
            return;
        }

        // Sprint when sheathed and chasing.
        if !drawn {
            let held = if target.dist > 390.0 { r_btn } else { 0 };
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
        let dx = target.pos[0] - my_pos[0];
        let dz = target.pos[2] - my_pos[2];
        let stick_to_monster = stick_angle_for_dir(dx, dz, cam_yaw);

        // If weapon is sheathed, perform a draw attack straight toward the monster.
        if !drawn {
            self.demon_toggled = false;
            self.charge_hold_frames = 0.0;
            let press = if (self.tick_counter % 10) < 3 { BTN_X } else { 0 };
            self.commit_pad(press, stick_to_monster, STICK_FULL);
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

        // Dedicated extended weapon AI when running via `HunterPartyV1`!
        if self.sdk_ext_controller {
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
        // Real MHXR Accel Axe (`w18`, `accel_axe.nro` via `HunterPartyV1` — Taunie Li / 李翔):
        // X-X-X slash combos (builds Fuel & Accel), A Burst/Rising slashes, R+X Ground Dash Slash
        // gap-closer, R+X+A Spinning Burst, Hold X+A Burst Charge -> Full Burst release, and
        // controlled R+B Jet Jump -> mid-air A Burst Fall Dive Slam (avoiding stray back-flips)!
        let beat = (self.combo_timer as u32) % 14;
        if beat == 0 {
            self.combo_step = self.combo_step.wrapping_add(1);
        }
        let held = match self.combo_step % 11 {
            0 | 1 | 2 => if beat < 3 { BTN_X } else { 0 },              // X-X-X slash chain (builds Fuel + Accel)
            3 => if beat < 4 { BTN_A } else { 0 },                      // Burst Combo / Rising Slash
            4 => {
                if dist > 175.0 && beat < 4 {
                    BTN_R | BTN_X                                       // Ground Dash Slash gap-closer
                } else if beat < 3 {
                    BTN_X
                } else {
                    0
                }
            }
            5 => if beat < 4 { BTN_R | BTN_X | BTN_A } else { 0 },      // Spinning Burst Combo!
            6 => if beat < 11 { BTN_X | BTN_A } else { 0 },             // Hold X+A Burst Charge!
            7 => if beat < 10 { BTN_X | BTN_A } else { 0 },             // Release -> Full Burst!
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
