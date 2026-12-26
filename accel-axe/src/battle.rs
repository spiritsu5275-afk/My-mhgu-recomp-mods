//! MHXR Accel Axe (we15 / 爆速斧) combat state machine for MHGU Switch 1.4 / Recomp.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
//!
mod lifecycle;
use lifecycle::ActionCursor;

use crate::{
    fx::{self, Route as Fx},
    gauge, media, motion,
};
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, Ordering};
use mhgu_sdk::{
    character::Character,
    combat::{hit::HitContext, hitstop},
    geometry::Angle,
    hunter::{self, ContactSound, Hunter},
    motion::MotionFrame,
    sync::Shared,
    weapon::{
        controller::CameraLens,
        style::{
            Input, PASS,
            action::{self, Actions},
            guard::InPlaceGuard,
            input::{self, Buttons, PadButton},
            movement,
            physical::{Rule as PhysicalRule, Scope as PhysicalScope},
            remote::{self, PeerStates, Roster},
        },
    },
};

/// Local double-push detector with configurable window and explicit reset (self-contained so
/// `accel-axe` builds cleanly against upstream `super-wzk/mhgu-mods` without custom SDK patches).
const STICK_DEADZONE: i16 = 10;
const PUSH_THRESHOLD: i16 = 52;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FlickPhase {
    WaitNeutral,
    ReadyFirst,
    HoldingFirst,
    WaitSecond,
}

#[derive(Clone, Copy)]
struct StickFlick {
    phase: FlickPhase,
    first_dir: u16,
    first_peak: i16,
    elapsed_since_first: f32,
}

impl StickFlick {
    const EMPTY: Self = Self {
        phase: FlickPhase::ReadyFirst,
        first_dir: 0,
        first_peak: 0,
        elapsed_since_first: 0.0,
    };

    fn reset(&mut self) {
        self.phase = FlickPhase::WaitNeutral;
        self.first_dir = 0;
        self.first_peak = 0;
        self.elapsed_since_first = 0.0;
    }

    fn update_with_window(
        &mut self,
        input: &Input,
        raw_elapsed: f32,
        window_frames: f32,
    ) -> bool {
        use FlickPhase::*;
        let strength = input.stick_strength;
        let angle = input.stick_angle;
        let neutral = strength < STICK_DEADZONE;
        let pushed = strength >= PUSH_THRESHOLD;

        match self.phase {
            WaitNeutral => {
                if neutral {
                    self.phase = ReadyFirst;
                }
                false
            }
            ReadyFirst => {
                if pushed {
                    self.phase = HoldingFirst;
                    self.first_dir = angle;
                    self.first_peak = strength;
                    self.elapsed_since_first = 0.0;
                }
                false
            }
            HoldingFirst => {
                self.elapsed_since_first += raw_elapsed;
                if neutral {
                    if self.elapsed_since_first <= window_frames {
                        self.phase = WaitSecond;
                    } else {
                        self.phase = ReadyFirst;
                    }
                    return false;
                }
                let delta = angle.wrapping_sub(self.first_dir);
                let same_dir = delta <= 0x2400 || delta >= 0xDC00;
                if pushed {
                    if !same_dir {
                        self.first_dir = angle;
                        self.first_peak = strength;
                        self.elapsed_since_first = 0.0;
                    } else if strength >= self.first_peak {
                        self.first_peak = strength;
                        self.first_dir = angle;
                    }
                }
                if self.elapsed_since_first > window_frames {
                    self.phase = WaitNeutral;
                }
                false
            }
            WaitSecond => {
                self.elapsed_since_first += raw_elapsed;
                if self.elapsed_since_first > window_frames {
                    self.phase = if neutral { ReadyFirst } else { WaitNeutral };
                    return false;
                }
                if pushed {
                    let delta = angle.wrapping_sub(self.first_dir);
                    let same_dir = delta <= 0x2400 || delta >= 0xDC00;
                    if same_dir {
                        self.reset();
                        return true;
                    } else {
                        self.phase = HoldingFirst;
                        self.first_dir = angle;
                        self.first_peak = strength;
                        self.elapsed_since_first = 0.0;
                    }
                }
                false
            }
        }
    }
}

// Action IDs (0..=29)
pub const ACT_COMBO_1: u8 = 0; // 纵斩踏步斩 (1401)
pub const ACT_COMBO_2: u8 = 1; // 横扫斩 (1402)
pub const ACT_COMBO_3: u8 = 2; // 爆速重斩 (1403)
pub const ACT_DRAW_SLASH: u8 = 3; // 拔刀纵斩 (1440 -> 1401@20)
pub const ACT_BURST_COMBO: u8 = 4; // 爆破连斩 A1 (1404)
pub const ACT_RISING_SLASH: u8 = 5; // 上捞喷射斩 A2 (1405)
pub const ACT_JET_DASH_START: u8 = 6; // 普通喷射起步 (1025)
pub const ACT_JET_DASH_LOOP: u8 = 7; // 喷射冲刺循环 (1026)
pub const ACT_JET_DASH_BRAKE: u8 = 8; // 喷射刹停 (1027)
pub const ACT_DASH_SLASH: u8 = 9; // 喷射突进斩 (1406)
pub const ACT_HYPER_DASH_SLASH: u8 = 10; // 炮击连续回旋斩 (1414)
pub const ACT_BURST_CHARGE: u8 = 11; // 自由态或突进斩后 X+A 蓄力 (1415 -> 1419)
pub const ACT_FULL_BURST: u8 = 12; // 满蓄大爆破解放斩 (1420)
pub const ACT_BACK_AVOID: u8 = 13; // 喷射后空翻回避反击 (1421, 支持左摇杆定向)
pub const ACT_JET_JUMP: u8 = 14; // 喷射腾空起跳 (1021 -> 1022 -> 1023)
pub const ACT_DASH_FALL: u8 = 15; // 空中跳跃纵斩 (1407 -> 落地 1401@40 -> X接X2)
pub const ACT_BURST_FALL_LOOP: u8 = 16; // 空中炮击下落回旋斩 (1409 hover -> 1410 dive)
pub const ACT_BURST_FALL_LAND: u8 = 17; // 爆破俯冲砸地终结 (1411)
pub const ACT_FULL_ACCEL: u8 = 18; // Full Accel 爆发 (1422, Select 键)
pub const ACT_SPINNING_BURST: u8 = 19; // 霸玉大回旋爆破斩 (1452)
pub const ACT_COMBO_2_FROM_DASH: u8 = 20; // 突进斩派生横扫 (1443 -> 1402@24)
pub const ACT_DRAW_BURST: u8 = 21; // 拔刀爆破连斩 (1441 -> 1404@22)
pub const ACT_DRAW_JET_DASH: u8 = 22; // 拔刀喷射突进 (1442 -> 1025@8)
pub const ACT_BURST_CHARGE_COMBO: u8 = 23; // 喷气上捞/X2 衔接加速蓄力 (1418 -> 1419)
pub const ACT_CHARGED_DASH_START: u8 = 24; // 蓄力喷射起步 (1028 -> 蓄力冲刺)
pub const ACT_DASH_PIVOT: u8 = 25; // 普通冲刺重复点按R连续变向 (1412, 0燃料, 两段30°+60°)
pub const ACT_AIR_DASH_SLASH: u8 = 26; // 空中冲刺斩 (1451, 左摇杆+R+X/Y)
pub const ACT_GROUND_DASH_SLASH: u8 = 27; // 地面冲刺斩 (1453, 左摇杆+R+X/Y)

pub const ACT_COMBO_2_FROM_BURST: u8 = 28; // 爆破连斩转身横扫 (1454 -> 1402@24)

pub const ACT_LATE_SLAM: u8 = 29; // 横扫后段接爆速重斩 (1455)

pub const ACTIONS: Actions = Actions::new(30);

fn axe_action(current: (u16, u16)) -> Option<u8> {
    action::custom_id(current.0, current.1).filter(|&id| ACTIONS.contains(id))
}

fn jet_run(id: u8) -> bool {
    matches!(
        id,
        ACT_JET_DASH_START
            | ACT_DRAW_JET_DASH
            | ACT_CHARGED_DASH_START
            | ACT_JET_DASH_LOOP
            | ACT_DASH_PIVOT
    )
}

pub unsafe extern "C" fn run_commands(
    actor: u32,
    table: u32,
) -> *const action::command::CommandSet {
    if axe_action(unsafe { action::current(actor) }).is_some_and(jet_run) {
        movement::climb_commands(table)
    } else {
        core::ptr::null()
    }
}

fn crossing((group, slot): (u16, u16)) -> bool {
    group == 1 && (movement::CLIMBS.contains(&slot) || (122..=140).contains(&slot))
}

/// Exact parabolic Y-lift extracted 1:1 from native MHXR `1421` (Back Avoid) pelvis track (`f16..=68`,
/// baseline `f16` Y = `57.2353 cm`, peak `+201.65 cm` at `f35`, touchdown `0.00 cm` at `f68`).
/// Runtime `ACT_BACK_AVOID` drives world `POSITION.y` by this exact curve while `1421`'s pelvis track
/// has this exact curve subtracted, so visual pose/height/displacement stays 100.000% native while
/// real terrain collision and hurtboxes follow the true 3D parabola!
const BACK_AVOID_LIFT: [f32; 53] = [
    0.00, 28.20, 71.12, 93.86, 114.23, 132.28, 147.87, 160.06,
    170.69, 178.65, 184.61, 188.29, 191.97, 195.03, 197.13, 198.43,
    199.74, 200.69, 201.34, 201.65, 201.54, 200.99, 200.14, 199.29,
    198.17, 196.73, 194.82, 192.34, 189.16, 185.16, 180.45, 175.25,
    169.55, 163.37, 156.70, 149.55, 141.94, 133.87, 125.34, 115.96,
    105.48, 94.14, 82.19, 69.88, 57.43, 45.10, 27.78, 20.27,
    14.32, 9.38, 5.08, 1.97, 0.00,
];

fn back_avoid_lift(frame: f32) -> f32 {
    if frame <= 16.0 || frame >= 68.0 {
        return 0.0;
    }
    let rel = frame - 16.0;
    let i = (rel as usize).min(BACK_AVOID_LIFT.len() - 2);
    let frac = (rel - i as f32).clamp(0.0, 1.0);
    BACK_AVOID_LIFT[i] + (BACK_AVOID_LIFT[i + 1] - BACK_AVOID_LIFT[i]) * frac
}

#[inline]
unsafe fn terrain_between_actor(actor: u32, start: [f32; 3], end: [f32; 3]) -> Option<[f32; 3]> {
    let base = forge::mem::text_addr();
    if actor == 0 || unsafe { *((base + 0x21270e0) as *const u32) } == 0 {
        return None;
    }
    let s = [start[0], start[1], start[2], 0.0f32];
    let e = [end[0], end[1], end[2], 0.0f32];
    let mut point = [0.0f32; 4];
    let area = unsafe { *((actor + 4180) as *const u8) };
    let query: unsafe extern "C" fn(u32, *const f32, *const f32, u32, *mut f32, u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + 0x49c0c) as usize) };
    let hit = unsafe { query(actor, s.as_ptr(), e.as_ptr(), u32::from(area), point.as_mut_ptr(), 0, 0, 0) };
    (hit == 1).then_some([point[0], point[1], point[2]])
}

/// Non-destructive GU ledge-drop probe (`0x2a8458`, same probe used by `movement::step_off_ledge`).
/// Returns `true` when the hunter is on the ground directly at a drop-off edge facing outward!
unsafe fn ledge_ahead(actor: u32) -> bool {
    if actor == 0 || unsafe { *((actor + 9477) as *const u8) } == 2 {
        return false;
    }
    let probe: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute((forge::mem::text_addr() + 0x2a8458) as usize) };
    unsafe { probe(actor) == 1 }
}

unsafe fn drop_edge_ahead(actor: u32, lookahead: f32) -> bool {
    if unsafe { ledge_ahead(actor) } {
        return true;
    }
    if actor == 0 || unsafe { *((actor + 9477) as *const u8) } == 2 {
        return false;
    }
    let [x, y, z] = unsafe { *((actor + 64) as *const [f32; 3]) };
    let yaw = Angle::from_units(unsafe { *((actor + 4076) as *const u16) });
    let (sin, cos) = yaw.sin_cos();
    let fx = x + sin * lookahead;
    let fz = z + cos * lookahead;
    if unsafe { terrain_between_actor(actor, [x, y + 40.0, z], [fx, y + 40.0, fz]) }.is_some() {
        return false;
    }
    let has_floor_ahead =
        unsafe { terrain_between_actor(actor, [fx, y + 40.0, fz], [fx, y - 85.0, fz]) }.is_some();
    !has_floor_ahead
}

struct BackAvoidStep {
    landed: bool,
    pos: [f32; 3],
}

unsafe fn step_back_avoid_airborne(
    actor: u32,
    prev_pos: [f32; 3],
    delta_y: f32,
    allow_land: bool,
) -> BackAvoidStep {
    if actor == 0 {
        return BackAvoidStep {
            landed: false,
            pos: prev_pos,
        };
    }
    let mut cur = unsafe { *((actor + 64) as *const [f32; 3]) };
    let dx = cur[0] - prev_pos[0];
    let dz = cur[2] - prev_pos[2];
    let horiz = libm::hypotf(dx, dz);
    if horiz > 0.05 {
        let ux = dx / horiz;
        let uz = dz / horiz;
        let reach = horiz + 22.0;
        let y_ref = cur[1].max(prev_pos[1]);
        let hit_lo = unsafe {
            terrain_between_actor(
                actor,
                [prev_pos[0], y_ref + 38.0, prev_pos[2]],
                [prev_pos[0] + ux * reach, y_ref + 38.0, prev_pos[2] + uz * reach],
            )
        }
        .is_some();
        let hit_hi = unsafe {
            terrain_between_actor(
                actor,
                [prev_pos[0], y_ref + 115.0, prev_pos[2]],
                [prev_pos[0] + ux * reach, y_ref + 115.0, prev_pos[2] + uz * reach],
            )
        }
        .is_some();
        if hit_lo || hit_hi {
            cur[0] = prev_pos[0];
            cur[2] = prev_pos[2];
        }
    }

    let mut next_y = cur[1] + delta_y;
    if delta_y > 0.0 {
        if let Some(ceil) = unsafe {
            terrain_between_actor(
                actor,
                [cur[0], cur[1] + 120.0, cur[2]],
                [cur[0], next_y + 125.0, cur[2]],
            )
        } {
            next_y = next_y.min(ceil[1] - 125.0).max(cur[1]);
        }
    } else if allow_land {
        if let Some(floor) = unsafe {
            terrain_between_actor(
                actor,
                [cur[0], cur[1] + 38.0, cur[2]],
                [cur[0], next_y - 4.0, cur[2]],
            )
        } {
            let landed_pos = [cur[0], floor[1], cur[2]];
            unsafe {
                *((actor + 64) as *mut [f32; 3]) = landed_pos;
                *((actor + 4096) as *mut [f32; 3]) = landed_pos;
                *((actor + 4336) as *mut f32) = floor[1];
                *((actor + 4112) as *mut [f32; 3]) = [0.; 3];
                *((actor + 4128) as *mut [f32; 3]) = [0.; 3];
            }
            return BackAvoidStep {
                landed: true,
                pos: landed_pos,
            };
        }
    }

    let next_pos = [cur[0], next_y, cur[2]];
    unsafe {
        *((actor + 64) as *mut [f32; 3]) = next_pos;
        *((actor + 4096) as *mut [f32; 3]) = next_pos;
        *((actor + 4112) as *mut [f32; 3]) = [0.; 3];
        *((actor + 4128) as *mut [f32; 3]) = [0.; 3];
    }
    BackAvoidStep {
        landed: false,
        pos: next_pos,
    }
}

/// Item 3: Ledge-crossing horizontal + vertical floor/drop follower for `ACT_HYPER_DASH_SLASH`.
/// Runs in airborne movement mode (`mode = 2`) so GU's native ledge-jump / climb transitions can
/// NEVER interrupt Spinning Combo, while smoothly stepping UP ledges <= 110cm, following slopes,
/// and falling cleanly off drop-off ledges while keeping the full spinning attack uninterrupted!
struct SpinTerrainStep {
    pos: [f32; 3],
    grounded: bool,
}

unsafe fn step_spin_ledge_cross(
    actor: u32,
    prev_pos: [f32; 3],
    half_dist: bool,
    air_vel_y: &mut f32,
    dt: f32,
) -> SpinTerrainStep {
    if actor == 0 {
        return SpinTerrainStep {
            pos: prev_pos,
            grounded: true,
        };
    }
    let mut cur = unsafe { *((actor + 64) as *const [f32; 3]) };
    let mut dx = cur[0] - prev_pos[0];
    let mut dz = cur[2] - prev_pos[2];
    if half_dist {
        dx *= 0.5;
        dz *= 0.5;
        cur[0] = prev_pos[0] + dx;
        cur[2] = prev_pos[2] + dz;
    }
    let horiz = libm::hypotf(dx, dz);
    if horiz > 0.05 {
        let ux = dx / horiz;
        let uz = dz / horiz;
        let reach = horiz + 22.0;
        let y_ref = cur[1].max(prev_pos[1]);
        // Only block against true tall walls / area bounds (> 115cm), allowing <= 110cm ledges!
        let hit_tall = unsafe {
            terrain_between_actor(
                actor,
                [prev_pos[0], y_ref + 118.0, prev_pos[2]],
                [prev_pos[0] + ux * reach, y_ref + 118.0, prev_pos[2] + uz * reach],
            )
        }
        .is_some()
            || unsafe {
                terrain_between_actor(
                    actor,
                    [prev_pos[0], y_ref + 155.0, prev_pos[2]],
                    [prev_pos[0] + ux * reach, y_ref + 155.0, prev_pos[2] + uz * reach],
                )
            }
            .is_some();
        if hit_tall {
            cur[0] = prev_pos[0];
            cur[2] = prev_pos[2];
        }
    }

    // Probe walkable floor from +112cm above down to -28cm below (handles flat ground, slopes,
    // and stepping UP ledges <= 110cm without interruption!).
    if let Some(floor) = unsafe {
        terrain_between_actor(
            actor,
            [cur[0], cur[1] + 112.0, cur[2]],
            [cur[0], cur[1] - 28.0, cur[2]],
        )
    } {
        let step_up = floor[1] - cur[1];
        if step_up <= 112.0 {
            let next_pos = [cur[0], floor[1], cur[2]];
            *air_vel_y = 0.0;
            unsafe {
                *((actor + 64) as *mut [f32; 3]) = next_pos;
                *((actor + 4096) as *mut [f32; 3]) = next_pos;
                *((actor + 4336) as *mut f32) = floor[1];
                *((actor + 4112) as *mut [f32; 3]) = [0.; 3];
                *((actor + 4128) as *mut [f32; 3]) = [0.; 3];
            }
            return SpinTerrainStep {
                pos: next_pos,
                grounded: true,
            };
        }
    }

    // Crossing OFF a drop-off ledge: apply smooth gravity while keeping Spinning Combo active!
    *air_vel_y = (*air_vel_y - 1.15 * dt).max(-16.0);
    let next_y = cur[1] + *air_vel_y * dt;
    if let Some(floor) = unsafe {
        terrain_between_actor(
            actor,
            [cur[0], cur[1] + 38.0, cur[2]],
            [cur[0], next_y - 4.0, cur[2]],
        )
    } {
        let landed_pos = [cur[0], floor[1], cur[2]];
        *air_vel_y = 0.0;
        unsafe {
            *((actor + 64) as *mut [f32; 3]) = landed_pos;
            *((actor + 4096) as *mut [f32; 3]) = landed_pos;
            *((actor + 4336) as *mut f32) = floor[1];
            *((actor + 4112) as *mut [f32; 3]) = [0.; 3];
            *((actor + 4128) as *mut [f32; 3]) = [0.; 3];
        }
        return SpinTerrainStep {
            pos: landed_pos,
            grounded: true,
        };
    }

    let air_pos = [cur[0], next_y, cur[2]];
    unsafe {
        *((actor + 64) as *mut [f32; 3]) = air_pos;
        *((actor + 4096) as *mut [f32; 3]) = air_pos;
        *((actor + 4112) as *mut [f32; 3]) = [0.; 3];
        *((actor + 4128) as *mut [f32; 3]) = [0.; 3];
    }
    SpinTerrainStep {
        pos: air_pos,
        grounded: false,
    }
}

/// Unified wg15 weapon hatch & central 3-rod retraction gimmick slots
const HATCH_CLOSED: u8 = 0; // Flaps closed, lever upright, 3 center rods retracted -24cm inside
const HATCH_OPENING: u8 = 1; // 11f opening transition (flaps + lever + 3 rods extending)
const HATCH_CLOSING: u8 = 2; // 11f closing transition (flaps + lever + 3 rods retracting)
const HATCH_STATIC_OPEN: u8 = 7; // 1f static fully open (zero flapping)

/// Preceding input buffer (22f for 60Hz pad).
#[derive(Clone, Copy, PartialEq, Eq)]
enum BufferedInput {
    None,
    X,
    A,
    XA,
    Roll,
    BackAvoid,
    JetDashNormal,
    JetDashCharged,
    JetJump,
    Dash(DashAttack),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DashAttack {
    Slash,
    Spin,
}

const BUFFER_TTL: f32 = 22.0;
const X1_BLEND_START: f32 = 62.0;
const X2_BLEND_START: f32 = 74.0;
/// Max press-to-release duration for a clean `R` tap inside `ACT_JET_DASH_LOOP`.
const R_DASH_TAP_MAX_FRAMES: f32 = 28.0;
/// Hold durations for X-chain 1.2x charge, A-chain 1.2x auto-chain/charge,
/// Special Charge (X+A / L2+R2 >= 0.4s = 24f), and Draw Charged Dash (Hold R >= 0.4s = 24f).
const X_HOLD_CHARGE_FRAMES: f32 = 12.0;
const A_HOLD_CHAIN_FRAMES: f32 = 12.0;

// ---------------------------------------------------------------------------
// Raw Physical Pad Snapshot (sticky `held` + OR-accumulated `pressed` edges)
// ---------------------------------------------------------------------------

// Wait up to one 30 Hz poll for the other face button. Store only the
// unfinished pair, never the entire pad or an already paid action.
#[derive(Clone, Copy)]
struct PendingPair {
    scope: (u16, u16),
    keys: u16,
    remaining: f32,
}

fn ground_commands(id: u8, phase: u8) -> bool {
    match id {
        ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO | ACT_BURST_FALL_LOOP => false,
        ACT_JET_JUMP => phase == 2,
        ACT_DASH_FALL | ACT_AIR_DASH_SLASH => phase == 1,
        _ => true,
    }
}

#[derive(Clone, Copy, Default)]
struct RawPad {
    actor: u32,
    held: u16,
    pressed: u16,
    valid: bool,
    polled: bool,
    suppressed: bool,
}

impl RawPad {
    const RXA: u16 = PadButton::R as u16 | PadButton::X as u16 | PadButton::A as u16;

    fn record(&mut self, actor: u32, pad: &Buttons) {
        if !self.valid || self.actor != actor {
            self.pressed = 0;
        }
        self.actor = actor;
        self.held = pad.held;
        self.pressed |= pad.pressed;
        self.valid = true;
        self.polled = true;
        self.suppressed = false;
    }

    fn spin_pressed(&self) -> bool {
        !self.held(PadButton::Zl)
            && self.pressed & Self::RXA != 0
            && (self.held | self.pressed) & Self::RXA == Self::RXA
    }

    fn resolve_pair(&mut self, current: (u16, u16), drawn: bool, raw_dt: f32, b: &mut BattleState) {
        use PadButton::*;
        let pending = b.pending_pair.take();
        let free = is_free_drawn(current);
        if !drawn
            || self.suppressed
            || self.held(Zl)
            || self.pressed(B)
            || !axe_action(current).map_or(free || current == (1, 6), |id| {
                ground_commands(id, b.sub_phase)
            })
        {
            return;
        }

        // Standing and walking are the same input context. A roll or a
        // different attack must never inherit a delayed R+X or R+A.
        let scope = if free { (1, 0) } else { current };
        if self.spin_pressed() {
            return;
        }
        if let Some(mut pair) = pending.filter(|p| p.scope == scope) {
            // GU can dispatch more than once for a single pad sample.
            if self.polled {
                pair.remaining -= raw_dt;
            }
            let completed = self.pressed & (Self::RXA ^ pair.keys) != 0;
            if completed || pair.remaining <= 0.0 || self.held & pair.keys != pair.keys {
                self.pressed |= pair.keys;
            } else {
                b.pending_pair = Some(pair);
            }
            return;
        }
        let keys = (self.held | self.pressed) & Self::RXA;
        if self.pressed & keys != 0 && keys & R as u16 != 0 && keys != R as u16 {
            b.pending_pair = Some(PendingPair {
                scope,
                keys,
                remaining: 2.0,
            });
            self.pressed &= !Self::RXA;
            b.cursor.clear_branch();
            b.roll_buf = BufferedInput::None;
        }
    }

    fn dash_slash_pressed(&self) -> bool {
        use PadButton::*;
        !self.held(Zl)
            && (((self.held(R) || self.pressed(R)) && (self.pressed(X) || self.pressed(Y)))
                || ((self.held(X) || self.held(Y)) && self.pressed(R)))
    }

    fn held(&self, btn: PadButton) -> bool {
        self.held & (btn as u16) != 0
    }
    fn pressed(&self, btn: PadButton) -> bool {
        self.pressed & (btn as u16) != 0
    }
}

const PARTY_SLOTS: usize = crate::party::PLAYER_COUNT;

const INIT_RAW_PAD: RawPad = RawPad {
    actor: 0,
    held: 0,
    pressed: 0,
    valid: false,
    polled: false,
    suppressed: false,
};

static RAW_PADS: Shared<[RawPad; PARTY_SLOTS]> = Shared::new([INIT_RAW_PAD; PARTY_SLOTS]);

fn slot_for_raw_pad(pads: &[RawPad; PARTY_SLOTS], actor: u32) -> usize {
    if actor != 0 {
        if let Some(i) = pads.iter().position(|p| p.actor == actor) {
            return i;
        }
    }
    crate::party::slot_of(actor)
}

fn with_raw_pad<R>(actor: u32, f: impl FnOnce(&mut RawPad) -> R) -> R {
    RAW_PADS.with(|pads| {
        let idx = slot_for_raw_pad(pads, actor);
        f(&mut pads[idx])
    })
}

/// True when GU's item bar, supply box / menu UI, cutscene, or forced interaction owns the buttons.
/// NOTE: `input::commands_enabled(actor)` reads `PL_FLAGS & 1` (`isLocal`), which is ALWAYS `0` for
/// `HunterPartyV1` `Role::Simulated` companion hunters (e.g. Taunie Li in Legend Rasta mod), and
/// `item_selector_active` reads the human player's local UI state. Gate those checks to the local
/// player only so simulated Accel Axe hunters execute their full combat moveset normally!
unsafe fn gameplay_input_suppressed(actor: u32) -> bool {
    if !crate::party::is_local_player(actor) {
        return unsafe { action::forced(actor) };
    }
    unsafe {
        !input::commands_enabled(actor)
            || action::forced(actor)
            || input::item_selector_active(actor)
    }
}

fn is_free_drawn(current: (u16, u16)) -> bool {
    movement::ground_idle(current)
        || matches!(
            current,
            (1, 0 | 4 | 5 | 46 | 47 | 48) | (2, 0..=3 | 5 | 16 | 30) | (32, 0 | 1 | 6 | 9)
        )
}

/// True when the hunter is in ANY GU native airborne state (ledge jump/drop `(4, *)`,
/// wall jump, vault, or active GU airborne flag `+10057 & 0x40` / movement mode `2`),
/// excluding hit-reaction (`group == 64`) and wall/ledge climbing (`crossing`).
unsafe fn is_native_airborne(actor: u32, current: (u16, u16)) -> bool {
    if actor == 0 || current.0 == 64 || crossing(current) {
        return false;
    }
    current.0 == 4
        || unsafe { Hunter::from_raw(actor) }.is_some_and(Hunter::airborne)
        || unsafe { *((actor + 9477) as *const u8) } == 2
}

/// Edition 3 Mounting Callback (`HitHooks::on_resolved`):
/// - Air Slash `X` (`ACT_DASH_FALL`, including `R+B` Jet Jump Air X & Air Draw Slash X) tags BOTH
///   its mid-air strike (`f10..32`) AND its early-landing strike (`f40..54` fallback) with
///   `45 / 60 / 75 / 90` mount buildup according to Air Charge level (`0..=3`).
/// - Replicates GU `0x9dbf8` (`add_mount_buildup`):
///   1) Checks GU's 3 mount-eligibility predicates (`0x81558`, `0x813e0`, `0x80ef8`: not already mounted,
///      trapped, or mount-immune) — WITHOUT part-index gating so EVERY hit applies full buildup!
///   2) Adds `ctx.tag` to `*(status + 0x4da)` (`1242`, `i16` saturating).
///   3) Writes `rider_slot` (`0..=3`) to `*(status + 0x4e5)` (`1253`, when `0xFF`) AND `*(uEnemy + 0x1432)`!
///      (Previously `status + 0x4e5` stayed `0xFF`, causing GU `0xc6fa8` to abort mount topple/entry!)
///   4) Spawns GU's native yellow vertical mount-buildup flash VFX (`effect_id = 110`, `proof + 0x68 = 4`,
///      verified at `0x17a2c0..0x17a408`) at the exact hit world position!
pub unsafe extern "C" fn on_hit_resolved(ctx: &HitContext, pos: &[f32; 3], affinity: f32) {
    if ctx.tag == 0 || ctx.target == 0 || ctx.actor == 0 {
        return;
    }
    unsafe extern "C" {
        fn forge_mem_getMainTextAddr() -> u32;
    }
    let base = unsafe { forge_mem_getMainTextAddr() };
    // Match GU `0x9dbf8` eligibility predicates (not already mounted / trapped / mount-immune):
    let pred_a: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute((base + 0x81558) as usize) };
    let pred_b: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute((base + 0x813e0) as usize) };
    let pred_c: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute((base + 0x80ef8) as usize) };
    if unsafe { pred_a(ctx.target) != 0 || pred_b(ctx.target) != 0 || pred_c(ctx.target) != 0 } {
        return;
    }

    // Spawn GU's native yellow vertical mount-buildup flash VFX at the exact hit world position!
    if pos.iter().all(|v| v.is_finite()) {
        let bank = unsafe { *((ctx.actor + 0x2834) as *const u32) };
        if bank != 0 {
            let param = unsafe { *((ctx.actor + 0x2838) as *const u32) };
            #[repr(align(16))]
            struct ProofBuf([u8; 256]);
            let mut proof = ProofBuf([0u8; 256]);
            let p = proof.0.as_mut_ptr();
            unsafe {
                let init_proof: unsafe extern "C" fn(*mut u8) =
                    core::mem::transmute((base + 0x40b10) as usize);
                let emit_hit_vfx: unsafe extern "C" fn(u32, u32, u32, *const u8, u32) -> u32 =
                    core::mem::transmute((base + 0x40978) as usize);
                let fini_proof: unsafe extern "C" fn(*mut u8) =
                    core::mem::transmute((base + 0x40b50) as usize);

                init_proof(p);
                // Match GU 0x17A308..0x17A408 exact proof setup for effect_id 110 (yellow vertical mount slash):
                (p.add(0x08) as *mut u32).write(1);
                let flags = (p.add(0x1c) as *mut u32).read() | 1;
                (p.add(0x1c) as *mut u32).write(flags);
                (p.add(0xc0) as *mut [f32; 3]).write(*pos);
                (p.add(0xcc) as *mut u32).write(0);
                // Set mount-hit yellow vertical flash selector (`proof + 0x14 |= 1<<18`, `proof + 0x68 = 4 | 8?`)
                let p14 = (p.add(0x14) as *mut u32).read() | (1 << 18);
                (p.add(0x14) as *mut u32).write(p14);
                let mask: u32 = if affinity > 1.0 { 4 | 8 } else { 4 };
                (p.add(0x68) as *mut u32).write(mask);

                let vtable = *(ctx.target as *const *const usize);
                if !vtable.is_null() {
                    let get_parent: unsafe extern "C" fn(u32) -> u32 =
                        core::mem::transmute(vtable.add(0x130 / 4).read());
                    let parent = get_parent(ctx.target);
                    let f2 = (p.add(0x1c) as *mut u32).read() | 2;
                    (p.add(0x1c) as *mut u32).write(f2);
                    (p.add(0xd0) as *mut u32).write(parent);
                    let area = *((ctx.target + 0x1054) as *const u8);
                    p.add(0x0c).write(area);
                }

                let _ = emit_hit_vfx(bank, 2, 110, p, param);
                fini_proof(p);
            }
        }
    }
    // Only queue mount buildup on the monster's simulation owner (`uEnemy + 29728 != 0`).
    if unsafe { *((ctx.target + 29728) as *const u8) } == 0 {
        return;
    }
    let status = unsafe { *((ctx.target + 5160) as *const u32) };
    if status == 0 {
        return;
    }
    let rider_slot = mhgu_sdk::hunter::party::member(ctx.actor)
        .map_or_else(|| unsafe { *((ctx.actor + 0x1051) as *const u8) }, |m| m.slot);
    let field = (status + 0x4da) as *mut i16;
    let rider = (status + 0x4e5) as *mut u8;
    unsafe {
        let cur = field.read();
        field.write(cur.saturating_add_unsigned(ctx.tag));
        if rider.read() == 0xff {
            rider.write(rider_slot);
        }
        ((ctx.target + 0x1432) as *mut u8).write(rider_slot);
    }
}

/// Low-level GU input filter (Tonfa / Magnet Spike pattern).
/// Captures ALL raw physical buttons (including `R` and `ZR`/`R2`), keeps `held` sticky so
/// double-`dispatch` ticks NEVER fall back to masked `Pad::sample`, and masks weapon-owned chords
/// from GU's native ground dispatcher. Free movement keeps native roll and sheathe.
pub unsafe extern "C" fn input_filter(actor: u32, pad: &mut Buttons) {
    let _gauge_scope = gauge::scope(actor);
    const X: u16 = PadButton::X as u16;
    const A: u16 = PadButton::A as u16;
    const B: u16 = PadButton::B as u16;
    const Y: u16 = PadButton::Y as u16;
    const R: u16 = PadButton::R as u16;
    const ZL: u16 = PadButton::Zl as u16;
    const ZR: u16 = PadButton::Zr as u16;

    let current = unsafe { action::current(actor) };
    // GU owns the entire damage reaction, including touchdown and get-up.
    if current.0 == 64 {
        with_raw_pad(actor, |p| *p = RawPad::default());
        return;
    }
    let drawn = unsafe { action::weapon_drawn(actor) };
    let custom = axe_action(current);
    let item_sel = crate::party::is_local_player(actor)
        && unsafe { input::item_selector_owns_buttons(actor, pad) };
    let forced = unsafe { action::forced(actor) };
    let raw = unsafe { Buttons::native(actor) };
    let raw_live = raw.held | raw.pressed | raw.released;

    // Ignore secondary empty pad passes when actor has live raw input (matches Tonfa `controls.rs`).
    if (pad.held | pad.pressed | pad.released) == 0 && raw_live != 0 {
        return;
    }

    let free = is_free_drawn(current);
    let in_roll = drawn && current == (1, 6);
    let native_air = custom.is_none() && unsafe { is_native_airborne(actor, current) };
    if item_sel || forced || (!drawn && custom.is_none() && !native_air) {
        with_raw_pad(actor, |p| {
            p.actor = actor;
            p.valid = false;
            p.held = 0;
            p.pressed = 0;
            p.suppressed = item_sel || forced;
        });
        return;
    }

    // Edition 2: Universal Airborne `X` (drawn OR sheathed in ANY GU native airborne state!)
    // Record physical buttons and hide `X` (outside `ZL` Hunter Arts) so GU doesn't eat or reject it!
    if native_air {
        with_raw_pad(actor, |p| p.record(actor, pad));
        let zl_active = (pad.held | pad.pressed) & ZL != 0;
        if !zl_active {
            pad.held &= !X;
            pad.pressed &= !X;
            pad.previous_pressed &= !X;
            pad.released &= !X;
        }
        return;
    }

    // beta3.8 Item 4 (+ beta3.7 Item 4): `0-mhgu-sdk`'s `dispatch` intentionally skips `battle::update`
    // while `routes::climbing` (`1:122..=140`) is active, whereas `filter_pad` (`0x27ebbc`) calls
    // `input_filter` EVERY frame during climbs! Capture climb entry, advance Dash Charge, detect `R`
    // tap / Hold `R`, and mask `R` from GU (so GU never converts `R` into native sheathe on climb exit)!
    if drawn && crossing(current) {
        let climb_dt = unsafe {
            Character::from_raw(actor)
                .map_or(1.0, |c| c.scene_frames().clamp(0.0, 4.0))
        };
        let mask_r = with_state(actor, |b| {
            if b.actor != actor {
                return false;
            }
            if jet_run(b.cursor.id) {
                b.climb_resume_active = true;
                b.climb_resume_charged = b.charged_dash;
                b.climb_resume_pivot = 0;
                b.climb_resume_r_hold = 0.0;
                if b.wake_active != 0 {
                    b.wake_active =
                        unsafe { fx::wake(actor, crate::party::slot_of(actor), b.wake_active, 0) };
                }
                if !b.dash_charge_active {
                    unsafe {
                        fx::stop_for(actor);
                        set_hatch(actor, HATCH_CLOSED, b);
                    }
                }
                b.cursor = ActionCursor::EMPTY;
                b.roll_buf = BufferedInput::None;
                b.r_tap_armed = false;
                sync_local_snap(b);
            }
            if b.climb_resume_active {
                if b.dash_charge_active {
                    unsafe { advance_auto_dash_charge(actor, climb_dt, b) };
                    sync_local_snap(b);
                }
                let r_held = ((pad.held | raw.held) & R) != 0;
                let r_pressed = ((pad.pressed | raw.pressed) & R) != 0;
                if r_held || r_pressed {
                    b.climb_resume_r_hold = (b.climb_resume_r_hold + climb_dt).min(60.0);
                    if b.climb_resume_r_hold >= 12.0 {
                        b.climb_resume_pivot = 2; // Hold R -> FREE Charged Pivot (max 30°)
                    } else if b.climb_resume_pivot == 0 {
                        b.climb_resume_pivot = 1; // Tap R -> FREE Continuous Pivot (max 30°)
                    }
                } else {
                    b.climb_resume_r_hold = 0.0;
                }
                return true;
            }
            false
        });
        if mask_r {
            pad.held &= !R;
            pad.pressed &= !R;
            pad.released &= !R;
            unsafe { input::reserve_dash_shoulder(actor) };
        }
        with_raw_pad(actor, |p| {
            p.actor = actor;
            p.valid = false;
            p.held = 0;
            p.pressed = 0;
            p.suppressed = false;
        });
        return;
    }

    if !free && custom.is_none() && !in_roll {
        with_raw_pad(actor, |p| {
            p.actor = actor;
            p.valid = false;
            p.held = 0;
            p.pressed = 0;
            p.suppressed = false;
        });
        return;
    }

    // Save raw buttons BEFORE masking anything from GU!
    // OR-accumulate `pressed` so 60Hz double-polls before 30Hz `dispatch` NEVER drop an edge!
    with_raw_pad(actor, |p| p.record(actor, pad));

    // Always hide `R` while drawn in free/custom/roll state so GU never triggers native sprint/guard.
    // Priority Item 5: `L2 + X/A/B/Y` ALWAYS keeps face buttons visible to GU (highest priority)!
    // When `ZL` (`L2`) + `ZR` (`R2`) are held WITHOUT `X/A/B/Y` in free/roll/charge, mask `ZL | ZR` for Special Charge!
    let r_active = (pad.held | pad.pressed) & R != 0;
    let zl_active = (pad.held | pad.pressed) & ZL != 0;
    let zr_active = (pad.held | pad.pressed) & ZR != 0;
    let face_active = (pad.held | pad.pressed) & (X | A | B | Y) != 0;
    let l2r2_chord = (free || in_roll) && zl_active && zr_active && !face_active;
    let in_charge = matches!(custom, Some(ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO));
    let mut hide = R;
    if l2r2_chord {
        hide |= ZL | ZR;
    } else if !zl_active {
        // The loop selects moving sheathe itself. Never queue GU's ordinary
        // sheathe behind it or while the hunter is braking.
        if matches!(custom, Some(ACT_JET_DASH_LOOP | ACT_JET_DASH_BRAKE)) {
            hide |= Y;
        }
        if r_active {
            hide |= B | A | X | Y;
        } else if free && (pad.held | pad.pressed) & (X | A) != 0 {
            hide |= X | A;
        }
    }
    if in_charge {
        // Hide `ZR` and `Y` during Charge/Special Charge so holding `Y` for reverse Fuel->Accel
        // conversion NEVER triggers GU's native sheathe or `ZL+Y` Hunter Art!
        hide |= ZR | Y;
        let non_y_face = (pad.held | pad.pressed) & (X | A | B) != 0;
        if zl_active && zr_active && !non_y_face {
            hide |= ZL;
        }
    }
    pad.held &= !hide;
    pad.pressed &= !hide;
    pad.previous_pressed &= !hide;
    pad.released &= !hide;
}

/// Sample physical pad buttons (keeps sticky `held` alive across double `dispatch` calls; only clears `pressed`!).
/// Respects GU item-selector, supply-box/menu UI suppression, and forced interaction locks so we NEVER hijack
/// non-combat buttons (item bar, supply box, vine climbing, gathering, carving, menus).
unsafe fn sample_raw_pad(actor: u32) -> RawPad {
    if unsafe { gameplay_input_suppressed(actor) } {
        return RawPad {
            actor,
            suppressed: true,
            ..RawPad::default()
        };
    }
    let from_filter = with_raw_pad(actor, |p| {
        if p.actor == actor && p.suppressed {
            return Some(RawPad {
                actor,
                suppressed: true,
                ..RawPad::default()
            });
        }
        if p.valid && p.actor == actor {
            let snap = *p;
            p.polled = false;
            p.pressed = 0; // Consume edge ONLY; keep `valid` & `held` sticky until next filter pass!
            Some(snap)
        } else {
            None
        }
    });
    if let Some(snap) = from_filter {
        return snap;
    }
    // When `input_filter` did not run (e.g. sheathed state), read GU's FILTERED gameplay buttons (`5108`/`5112`)
    // instead of raw unfiltered `Pad::sample` (`5116`/`5124`) so UI overlays (supply box, menus, item bar) stay clean!
    let Buttons { held, pressed, .. } = unsafe { Buttons::filtered(actor) };
    RawPad {
        actor,
        held,
        pressed,
        valid: true,
        polled: true,
        suppressed: false,
    }
}

// ---------------------------------------------------------------------------
// beta2.2 Blown-Away Touchdown Ukemi Recovery (`group == 64`, excluding butt-sit!)
// Triggers `Left Stick + R + A` -> Back Avoid at 0.5–0.6s after touchdown (`28..=48f` window + pre-input).
// Stored separately from `BattleState` so `lifecycle::interrupt()` cleans up interrupted attacks
// without wiping the touchdown recovery clock.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum UkemiAction {
    None,
    BackAvoid,
    JetJump,
}

#[derive(Clone, Copy)]
struct UkemiRecovery {
    actor: u32,
    active_slot: u16,
    was_airborne: bool,
    touched_down: bool,
    ground_timer: f32,
    queued: UkemiAction,
}

const INIT_UKEMI: UkemiRecovery = UkemiRecovery {
    actor: 0,
    active_slot: u16::MAX,
    was_airborne: false,
    touched_down: false,
    ground_timer: 0.0,
    queued: UkemiAction::None,
};

static UKEMIS: Shared<[UkemiRecovery; PARTY_SLOTS]> = Shared::new([INIT_UKEMI; PARTY_SLOTS]);

fn with_ukemi<R>(actor: u32, f: impl FnOnce(&mut UkemiRecovery) -> R) -> R {
    UKEMIS.with(|ukemis| {
        let idx = if actor != 0 {
            ukemis
                .iter()
                .position(|u| u.actor == actor)
                .unwrap_or_else(|| crate::party::slot_of(actor))
        } else {
            0
        };
        f(&mut ukemis[idx])
    })
}

const HIT_KIND_NONE: u8 = 0;
const HIT_KIND_ROAR: u8 = 1;
const HIT_KIND_WIND_TREMOR: u8 = 2;
const HIT_KIND_OTHER: u8 = 3;

static SNAP_LAST_HIT_KIND: [AtomicU8; PARTY_SLOTS] =
    [const { AtomicU8::new(HIT_KIND_NONE) }; PARTY_SLOTS];
static SNAP_LAST_HIT_TTL: [AtomicU8; PARTY_SLOTS] = [const { AtomicU8::new(0) }; PARTY_SLOTS];
static SNAP_WAKEUP_ROLL_TTL: [AtomicU8; PARTY_SLOTS] = [const { AtomicU8::new(0) }; PARTY_SLOTS];
static SNAP_DASH_CHARGE_STAGE: [AtomicU8; PARTY_SLOTS] = [const { AtomicU8::new(0) }; PARTY_SLOTS];
static SNAP_SPIN_ARMOR_NUM: [AtomicU8; PARTY_SLOTS] = [const { AtomicU8::new(0) }; PARTY_SLOTS];
static SNAP_SPIN_ARMOR_START: [AtomicU8; PARTY_SLOTS] = [const { AtomicU8::new(28) }; PARTY_SLOTS];
static SNAP_LEDGE_JUMP: [AtomicU8; PARTY_SLOTS] = [const { AtomicU8::new(0) }; PARTY_SLOTS];
static SNAP_PANEL_BONUS_PCT: [AtomicU8; PARTY_SLOTS] = [const { AtomicU8::new(0) }; PARTY_SLOTS];
static SNAP_LAST_ORIG_ATK: [AtomicI32; PARTY_SLOTS] = [const { AtomicI32::new(0) }; PARTY_SLOTS];
static SNAP_LAST_BOOSTED_ATK: [AtomicI32; PARTY_SLOTS] = [const { AtomicI32::new(0) }; PARTY_SLOTS];

/// beta3.5 Item 9: Force wakeup roll after knockback/damage (`group == 64`) to use
/// forward Accel Axe roll (`1011`) only — survives a brief 1-frame neutral transition!
pub unsafe fn is_wakeup_roll_window(actor: u32) -> bool {
    if unsafe { action::previous(actor).0 == 64 } {
        return true;
    }
    find_snap_slot(actor).is_some_and(|slot| SNAP_WAKEUP_ROLL_TTL[slot].load(Ordering::Relaxed) > 0)
}

/// Read GU's live motion ID (`0x53a058`) to detect native ear-covering roar reactions (`1011/1012/1085/1086`).
unsafe fn current_gu_motion(actor: u32) -> u32 {
    let addr = forge::mem::text_addr() + 0x53a058;
    let f: unsafe extern "C" fn(u32) -> u32 = unsafe { core::mem::transmute(addr as usize) };
    unsafe { f(actor) }
}

/// Trigger GU's live `cEquip::recalc` (`0x26fc24`) so status-sheet Attack updates immediately.
unsafe fn recalc_actor_stats(actor: u32) {
    if actor == 0 {
        return;
    }
    unsafe {
        let eq = *((actor + 5060) as *const u32);
        if eq != 0 && *((eq + 396) as *const u32) != 0 {
            let recalc: unsafe extern "C" fn(u32) -> u32 =
                core::mem::transmute((forge::mem::text_addr() + 0x26fc24) as usize);
            recalc(eq);
        }
    }
}

impl UkemiRecovery {
    fn reset(&mut self) {
        *self = INIT_UKEMI;
    }

    unsafe fn sample(
        &mut self,
        actor: u32,
        (group, slot): (u16, u16),
        raw_dt: f32,
        ra_or_b_pressed: bool,
        rb_pressed: bool,
    ) -> UkemiAction {
        if group != 64 {
            self.reset();
            return UkemiAction::None;
        }
        // beta3.5 Item 10: NEVER allow Ukemi when dead, restrained (Stun/Paralysis/Sleep/Snowman/Web/etc.),
        // or in a Roar reaction (`1011 | 1012 | 1085 | 1086` or `HIT_KIND_ROAR`)!
        let gu_mot = unsafe { current_gu_motion(actor) };
        let hit_kind = SNAP_LAST_HIT_KIND[snap_slot_for(actor)].load(Ordering::Relaxed);
        let is_roar = matches!(gu_mot, 1011 | 1012 | 1085 | 1086) || hit_kind == HIT_KIND_ROAR;
        if !unsafe { hunter::is_alive(actor) }
            || unsafe { hunter::is_restrained(actor) }
            || is_roar
        {
            self.reset();
            return UkemiAction::None;
        }
        // beta3.5 Item 10: Explicitly ALLOW Ukemi `R+B` (Jet Jump) & `R+A`/`B` (`0.7x` Back Avoid)
        // to interrupt ANY grade of Wind Pressure or Tremor!
        if hit_kind == HIT_KIND_WIND_TREMOR {
            if rb_pressed {
                self.reset();
                return UkemiAction::JetJump;
            }
            if ra_or_b_pressed {
                self.reset();
                return UkemiAction::BackAvoid;
            }
            return UkemiAction::None;
        }
        // Outside Wind/Tremor, ignore standing flinch (0, 1) and butt-sit / 屁股着地 (2, 3).
        if matches!(slot, 0 | 1 | 2 | 3) {
            self.reset();
            return UkemiAction::None;
        }
        if self.actor != actor || self.active_slot != slot {
            self.actor = actor;
            self.active_slot = slot;
            self.was_airborne = false;
            self.touched_down = false;
            self.ground_timer = 0.0;
            self.queued = UkemiAction::None;
        }
        let phase = unsafe { ((actor + 5) as *const u8).read() };
        let floor_y = unsafe { ((actor + 4336) as *const f32).read() };
        let Some(pos) = (unsafe { Character::from_raw(actor) }).map(|c| c.position()) else {
            return UkemiAction::None;
        };
        let height = pos[1] - floor_y;

        if phase == 1 || height > 12.0 {
            self.was_airborne = true;
            if phase == 1 && height > 18.0 {
                self.touched_down = false;
                self.ground_timer = 0.0;
            }
        }

        let on_ground = (self.was_airborne || phase >= 2) && (phase >= 2 || height <= 4.0);
        if on_ground {
            if !self.touched_down {
                self.touched_down = true;
                self.ground_timer = 0.0;
            } else {
                self.ground_timer += raw_dt;
            }
            // Priority Item 22:
            // - Ukemi touchdown window (`28..=48f`, pre-inputtable): `R+B` -> Ukemi Jet Jump; `R+A` or tap `B` -> Ukemi Back Avoid (`0.7x` distance)!
            // - Wakeup after touchdown (`> 48f`): `R+B` -> Wakeup Jet Jump!
            if rb_pressed {
                if self.ground_timer >= 28.0 {
                    self.reset();
                    return UkemiAction::JetJump;
                }
                self.queued = UkemiAction::JetJump;
            } else if ra_or_b_pressed && self.ground_timer <= 48.0 {
                self.queued = UkemiAction::BackAvoid;
            }
            if self.queued != UkemiAction::None && (28.0..=48.0).contains(&self.ground_timer) {
                let act = self.queued;
                self.reset();
                return act;
            }
        } else if self.was_airborne && height < 120.0 {
            if rb_pressed {
                self.queued = UkemiAction::JetJump;
            } else if ra_or_b_pressed {
                self.queued = UkemiAction::BackAvoid;
            }
        }
        UkemiAction::None
    }
}

// ---------------------------------------------------------------------------
// Strong armor uses GU's in-place guard eligibility and damage settlement.
// ---------------------------------------------------------------------------

unsafe extern "C" fn armor_damage_frac<const NUM: i32, const DEN: i32>(
    _actor: u32,
    _angle: u16,
    _power: u32,
    damage: i32,
) -> i32 {
    if damage <= 0 {
        return 0;
    }
    ((damage.saturating_mul(NUM)).saturating_add(DEN / 2) / DEN).max(1)
}

unsafe extern "C" fn zero_guard_damage(
    _actor: u32,
    _angle: u16,
    _power: u32,
    _damage: i32,
) -> i32 {
    0
}

static HALF_DAMAGE: InPlaceGuard = InPlaceGuard {
    half_angle: 0x8000,
    settle: armor_damage_frac::<1, 2>,
};
static ZERO_DAMAGE_GUARD: InPlaceGuard = InPlaceGuard {
    half_angle: 0x8000,
    settle: zero_guard_damage,
};
static SNAP_CHARGE_LEVEL: [AtomicU8; PARTY_SLOTS] = [const { AtomicU8::new(3) }; PARTY_SLOTS];

/// True Unbreakable Brimstone-Slash Hyper Armor (`0x178b00`):
/// - `ACT_FULL_BURST` (`f0..165`: 0.7/0.6/0.3/0.2x)
/// - `ACT_SPINNING_BURST`: Startup (`f0..60`: 0.5x Hyper Armor); Spin-to-end (`f60..=160`): 360° Guard Up zero-stamina guard (`in_place_guard`) + roar/wind/tremor absorption!
/// - `ACT_HYPER_DASH_SLASH`: After base i-frames (`28f` or `36f`) through final hitbox (`102f`): 0.8x (Linked) / 0.7x (Dash Lv0-1) / 0.5x (Dash Lv2+) Hyper Armor!
/// - Dash-Charged A2 `ACT_RISING_SLASH` (`f0..96`, Lv2=0.4x / Lv3=0.2x), and Ledge-Drop `ACT_JET_JUMP` (`0.2x`).
#[forge::hook(offset = 0x178b00)]
unsafe fn hyper_armor_hit(
    manager: u32,
    hit_raw: u32,
    hunter: u32,
    point: u32,
    from: u32,
    to: u32,
) -> u32 {
    let result = original!(manager, hit_raw, hunter, point, from, to);
    let Some(slot) = find_snap_slot(hunter) else {
        return result;
    };
    // Always record incoming hit reaction kind for Item 10 Ukemi filtering (Roar blocked, Wind/Tremor allowed)!
    let kind = unsafe { *((hunter + 12822) as *const u8) };
    if kind != 0 {
        let tracked_kind = match kind {
            0x19..=0x1b => HIT_KIND_ROAR,
            0x1c | 0x1d | 0x3a => HIT_KIND_WIND_TREMOR,
            _ => HIT_KIND_OTHER,
        };
        SNAP_LAST_HIT_KIND[slot].store(tracked_kind, Ordering::Relaxed);
        SNAP_LAST_HIT_TTL[slot].store(8, Ordering::Relaxed);
    }

    if unsafe { movement::evade_invulnerability_remaining(hunter) } > 0.0 {
        return result;
    }
    if !unsafe { hunter::is_alive(hunter) } {
        return result;
    }
    let frame = unsafe { MotionFrame::sample(hunter).frame };
    let num: i32 = match axe_action(unsafe { action::current(hunter) }) {
        Some(ACT_FULL_BURST) if (0.0..165.0).contains(&frame) => {
            match SNAP_CHARGE_LEVEL[slot].load(Ordering::Relaxed) {
                0 => 7,
                1 => 6,
                2 => 3,
                _ => 2,
            }
        }
        // Item 17: Spinning Burst startup (`f < 60`) gets 0.5x Hyper Armor; spin-to-end (`f60..=160`)
        // uses 360° Guard Up zero-stamina guard (`in_place_guard`), and absorbs roar/wind/tremor!
        Some(ACT_SPINNING_BURST) if (0.0..60.0).contains(&frame) => 5,
        Some(ACT_SPINNING_BURST) if (60.0..=160.0).contains(&frame) => {
            if matches!(kind, 0x19..=0x1d | 0x3a | 0x43 | 0x44 | 0x46) {
                unsafe {
                    *((hunter + 12828) as *mut i16) = 0;
                    *((hunter + 12838) as *mut i16) = 0;
                    *((hunter + 12822) as *mut u8) = 1;
                    hunter::grant_super_armor(hunter, 20.0);
                }
            }
            return result;
        }
        // Item 2: Spinning Combo post-iframe Hyper Armor (0.8x Linked / 0.7x Dash Lv0-1 / 0.5x Dash Lv2+)
        // from base i-frame end (`28f` or `36f`) until final hitbox (`f88 + dur 14 = 102f`) expires!
        Some(ACT_HYPER_DASH_SLASH) => {
            let start = f32::from(SNAP_SPIN_ARMOR_START[slot].load(Ordering::Relaxed));
            let armor_num = SNAP_SPIN_ARMOR_NUM[slot].load(Ordering::Relaxed);
            if armor_num > 0 && frame >= start && frame <= 102.0 {
                i32::from(armor_num)
            } else {
                return result;
            }
        }
        Some(ACT_RISING_SLASH) if (0.0..96.0).contains(&frame) => {
            match SNAP_DASH_CHARGE_STAGE[slot].load(Ordering::Relaxed) {
                2 => 4,
                3.. => 2,
                _ => return result,
            }
        }
        Some(ACT_JET_JUMP) if SNAP_LEDGE_JUMP[slot].load(Ordering::Relaxed) != 0 => 2,
        _ => return result,
    };
    unsafe {
        let dmg_ptr = (hunter + 12828) as *mut i16;
        let dmg = dmg_ptr.read();
        if dmg > 0 {
            let scaled = ((i32::from(dmg) * num + 5) / 10).max(1) as i16;
            dmg_ptr.write(scaled);
        }
        // Zero hunter stun accumulation & absorb ANY attack/roar/wind/tremor reaction in-place!
        *((hunter + 12838) as *mut i16) = 0;
        if kind != 0 {
            *((hunter + 12822) as *mut u8) = 1;
            hunter::grant_super_armor(hunter, 20.0);
        }
    }
    result
}

pub fn install_hyper_armor_hook() {
    forge::install_hook!(forge::mem::text_addr(), hyper_armor_hit);
}

/// beta3.5: Display ALL live physical attack panel multipliers (Full Accel +5/15/20/25% + Charged Dash +15%)
/// directly on GU's Character Status Sheet (`0xE1FE4`, `calc + 826` + green color `calc + 944`)!
#[forge::hook(offset = 0xE1FE4)]
unsafe fn stats_panel_hook(calc: u32, player: u32, a3: u32, a4: u32, a5: u32) -> u32 {
    let ret = original!(calc, player, a3, a4, a5);
    if calc == 0 {
        return ret;
    }
    for slot in 0..PARTY_SLOTS {
        let actor = SNAP_ACTOR[slot].load(Ordering::Relaxed);
        let bonus = SNAP_PANEL_BONUS_PCT[slot].load(Ordering::Relaxed);
        if actor == 0 || bonus == 0 {
            continue;
        }
        unsafe {
            let actor_eq = *((actor + 5060) as *const u32);
            let is_actor_calc = actor_eq != 0 && calc == actor_eq + 4;
            if player != actor && !is_actor_calc {
                continue;
            }
            let orig = *((calc + 826) as *const i16);
            if orig <= 0 {
                return ret;
            }
            let boosted =
                ((i32::from(orig) * (100 + i32::from(bonus)) + 50) / 100).clamp(1, 1600) as i16;
            let base = *((calc + 332) as *const i16);
            *((calc + 826) as *mut i16) = boosted;
            *((calc + 944) as *mut u32) = if boosted > base {
                1
            } else if boosted < base {
                2
            } else {
                0
            };
            if is_actor_calc {
                SNAP_LAST_ORIG_ATK[slot].store(i32::from(orig), Ordering::Relaxed);
                SNAP_LAST_BOOSTED_ATK[slot].store(i32::from(boosted), Ordering::Relaxed);
            }
        }
        break;
    }
    ret
}

pub fn install_stats_panel_hook() {
    forge::install_hook!(forge::mem::text_addr(), stats_panel_hook);
}

unsafe extern "C" fn adjust_physical_power(actor: u32, raw: i32) -> i32 {
    let Some(slot) = find_snap_slot(actor) else {
        return raw;
    };
    let bonus = SNAP_PANEL_BONUS_PCT[slot].load(Ordering::Relaxed);
    if raw <= 0 || bonus == 0 {
        return raw;
    }
    let last_boosted = SNAP_LAST_BOOSTED_ATK[slot].load(Ordering::Relaxed);
    let last_orig = SNAP_LAST_ORIG_ATK[slot].load(Ordering::Relaxed);
    // Self-calibrating guard: if GU already propagated `0xE1FE4`'s boosted `calc + 826` into `eq + 800`,
    // return `raw` unchanged so there is ZERO double-dipping!
    if last_boosted > 0 && last_boosted != last_orig && raw == last_boosted {
        return raw;
    }
    ((raw * (100 + i32::from(bonus)) + 50) / 100).clamp(1, 1600)
}

pub static PHYSICAL_POWER: PhysicalRule = PhysicalRule {
    scope: PhysicalScope::WeaponContacts,
    adjust: adjust_physical_power,
};

pub unsafe extern "C" fn in_place_guard(actor: u32) -> *const InPlaceGuard {
    // GU owns the scene-time evade clock. Do not turn an evaded hit into chip damage.
    if unsafe { movement::evade_invulnerability_remaining(actor) } > 0.0 {
        return core::ptr::null();
    }
    let frame = unsafe { MotionFrame::sample(actor).frame };
    let rule = match axe_action(unsafe { action::current(actor) }) {
        // Item 17: Spinning Burst spin (`f60`) through final hitbox expiry (`f160`):
        // 360° full-angle guard with innate Guard Up (clears `0x20` & `0x100` before `guardable()`),
        // zero stamina drain, zero chip damage, zero recoil!
        Some(ACT_SPINNING_BURST) if (60.0..=160.0).contains(&frame) => {
            unsafe {
                let flags = (actor + 12820) as *mut u16;
                flags.write(flags.read() & !(0x20 | 0x100));
            }
            &ZERO_DAMAGE_GUARD
        }
        Some(ACT_BURST_FALL_LAND) if (0.0..20.0).contains(&frame) => &HALF_DAMAGE,
        _ => return core::ptr::null(),
    };
    core::ptr::from_ref(rule)
}

// ---------------------------------------------------------------------------
// Multiplayer Remote Peer Playback & Position State
// (Fixes `hunter::equipped_weapon == Some(18)` bug that wiped PEERS every frame,
//  binds peer banks safely, replays overwritten motion layers, & drives full peer VFX/SFX!)
// ---------------------------------------------------------------------------

struct PeerState {
    charged_dash: bool,
    active_id: u8,
    sub_phase: u8,
    se_mask: u8,
    fx_mask: u8,
    charge_timer: f32,
    packed: Option<u16>,
    banks_bound: bool,
    hatch_slot: u8,
    full_accel: bool,
    combo3_left_hand: bool,
    full_burst_lv3: bool,
    air_dash_landed: bool,
}

impl PeerState {
    fn new() -> Self {
        Self {
            charged_dash: false,
            active_id: u8::MAX,
            sub_phase: 0,
            se_mask: 0,
            fx_mask: 0,
            charge_timer: 0.0,
            packed: None,
            banks_bound: false,
            hatch_slot: HATCH_CLOSED,
            full_accel: false,
            combo3_left_hand: false,
            full_burst_lv3: true,
            air_dash_landed: false,
        }
    }
}

static PEERS: PeerStates<PeerState> = PeerStates::new();

// Lock-free atomic snapshots so GU's synchronous multiplayer callbacks (`pack_action` ->
// `encode_action_state` / `encode_position_state`, `part_motion` -> `hatch_slot`, `socket` ->
// `combo3_from_left_hand`, `gauge::is_full_accel` -> `peer_is_full_accel`) NEVER re-enter
// `CONTROLLED` or `PEERS` spinlocks and can NEVER deadlock!
static SNAP_ACTOR: [AtomicU32; PARTY_SLOTS] =
    [const { AtomicU32::new(0) }; PARTY_SLOTS];
static SNAP_ACTIVE_ID: [AtomicU8; PARTY_SLOTS] = [const { AtomicU8::new(u8::MAX) }; PARTY_SLOTS];
static SNAP_HATCH: [AtomicU8; PARTY_SLOTS] = [const { AtomicU8::new(HATCH_CLOSED) }; PARTY_SLOTS];
static SNAP_COMBO3_LEFT: [AtomicBool; PARTY_SLOTS] = [const { AtomicBool::new(false) }; PARTY_SLOTS];
static SNAP_AIR_DASH_LANDED: [AtomicBool; PARTY_SLOTS] =
    [const { AtomicBool::new(false) }; PARTY_SLOTS];
static SNAP_CHARGED_DASH: [AtomicBool; PARTY_SLOTS] =
    [const { AtomicBool::new(false) }; PARTY_SLOTS];

static SNAP_PEER_ACTOR: [AtomicU32; remote::PLAYER_COUNT] =
    [const { AtomicU32::new(0) }; remote::PLAYER_COUNT];
static SNAP_PEER_ACTIVE_ID: [AtomicU8; remote::PLAYER_COUNT] =
    [const { AtomicU8::new(u8::MAX) }; remote::PLAYER_COUNT];
static SNAP_PEER_HATCH: [AtomicU8; remote::PLAYER_COUNT] =
    [const { AtomicU8::new(HATCH_CLOSED) }; remote::PLAYER_COUNT];
static SNAP_PEER_FULL_ACCEL: [AtomicBool; remote::PLAYER_COUNT] =
    [const { AtomicBool::new(false) }; remote::PLAYER_COUNT];
static SNAP_PEER_COMBO3_LEFT: [AtomicBool; remote::PLAYER_COUNT] =
    [const { AtomicBool::new(false) }; remote::PLAYER_COUNT];

#[inline]
fn find_snap_slot(actor: u32) -> Option<usize> {
    if actor == 0 {
        return None;
    }
    (0..PARTY_SLOTS).find(|&i| SNAP_ACTOR[i].load(Ordering::Relaxed) == actor)
}

#[inline]
fn snap_slot_for(actor: u32) -> usize {
    find_snap_slot(actor).unwrap_or_else(|| crate::party::slot_of(actor))
}

#[inline]
fn clear_snap_slot(slot: usize) {
    if slot >= PARTY_SLOTS {
        return;
    }
    SNAP_ACTOR[slot].store(0, Ordering::Relaxed);
    SNAP_ACTIVE_ID[slot].store(u8::MAX, Ordering::Relaxed);
    SNAP_HATCH[slot].store(HATCH_CLOSED, Ordering::Relaxed);
    SNAP_COMBO3_LEFT[slot].store(false, Ordering::Relaxed);
    SNAP_AIR_DASH_LANDED[slot].store(false, Ordering::Relaxed);
    SNAP_CHARGED_DASH[slot].store(false, Ordering::Relaxed);
    SNAP_CHARGE_LEVEL[slot].store(3, Ordering::Relaxed);
    SNAP_DASH_CHARGE_STAGE[slot].store(0, Ordering::Relaxed);
    SNAP_SPIN_ARMOR_NUM[slot].store(0, Ordering::Relaxed);
    SNAP_SPIN_ARMOR_START[slot].store(28, Ordering::Relaxed);
    SNAP_LEDGE_JUMP[slot].store(0, Ordering::Relaxed);
    SNAP_PANEL_BONUS_PCT[slot].store(0, Ordering::Relaxed);
    SNAP_LAST_ORIG_ATK[slot].store(0, Ordering::Relaxed);
    SNAP_LAST_BOOSTED_ATK[slot].store(0, Ordering::Relaxed);
    SNAP_LAST_HIT_KIND[slot].store(HIT_KIND_NONE, Ordering::Relaxed);
    SNAP_LAST_HIT_TTL[slot].store(0, Ordering::Relaxed);
    SNAP_WAKEUP_ROLL_TTL[slot].store(0, Ordering::Relaxed);
}

#[inline]
fn sync_snap_slot(slot: usize, b: &BattleState) {
    if slot >= PARTY_SLOTS {
        return;
    }
    SNAP_ACTOR[slot].store(b.actor, Ordering::Relaxed);
    SNAP_ACTIVE_ID[slot].store(b.cursor.id, Ordering::Relaxed);
    SNAP_HATCH[slot].store(b.hatch_slot, Ordering::Relaxed);
    SNAP_COMBO3_LEFT[slot].store(b.combo3_left_hand, Ordering::Relaxed);
    SNAP_AIR_DASH_LANDED[slot].store(
        b.cursor.id == ACT_AIR_DASH_SLASH && b.sub_phase == 1,
        Ordering::Relaxed,
    );
    SNAP_CHARGED_DASH[slot].store(b.charged_dash, Ordering::Relaxed);
    SNAP_DASH_CHARGE_STAGE[slot].store(b.dash_charge_release_stage, Ordering::Relaxed);
    SNAP_LEDGE_JUMP[slot].store(
        if b.cursor.id == ACT_JET_JUMP {
            b.ledge_jump_mode
        } else {
            0
        },
        Ordering::Relaxed,
    );
}

#[inline]
fn sync_local_snap(b: &BattleState) {
    if b.actor == 0 {
        return;
    }
    sync_snap_slot(snap_slot_for(b.actor), b);
}

#[inline]
fn sync_peer_snap(index: usize, actor: u32, p: Option<&PeerState>) {
    if index >= remote::PLAYER_COUNT {
        return;
    }
    if actor == 0 {
        SNAP_PEER_ACTOR[index].store(0, Ordering::Relaxed);
        SNAP_PEER_ACTIVE_ID[index].store(u8::MAX, Ordering::Relaxed);
        SNAP_PEER_HATCH[index].store(HATCH_CLOSED, Ordering::Relaxed);
        SNAP_PEER_FULL_ACCEL[index].store(false, Ordering::Relaxed);
        SNAP_PEER_COMBO3_LEFT[index].store(false, Ordering::Relaxed);
    } else if let Some(p) = p {
        SNAP_PEER_ACTOR[index].store(actor, Ordering::Relaxed);
        SNAP_PEER_ACTIVE_ID[index].store(p.active_id, Ordering::Relaxed);
        SNAP_PEER_HATCH[index].store(p.hatch_slot, Ordering::Relaxed);
        SNAP_PEER_FULL_ACCEL[index].store(p.full_accel, Ordering::Relaxed);
        SNAP_PEER_COMBO3_LEFT[index].store(p.combo3_left_hand, Ordering::Relaxed);
    }
}

pub static PLAYBACK: remote::Playback = remote::Playback {
    tick: peer_tick,
    observe: Some(observe_hunters),
    action_state: Some(&remote::ActionState {
        encode: encode_action_state,
        decode: decode_action_state,
    }),
};

pub static POSITION: remote::PositionState = remote::PositionState {
    encode: encode_position_state,
    decode: decode_position_state,
};

unsafe extern "C" fn encode_action_state(actor: u32) -> u8 {
    let Some(slot) = find_snap_slot(actor) else {
        return 0;
    };
    let c3 = u8::from(SNAP_COMBO3_LEFT[slot].load(Ordering::Relaxed));
    let lv3 = u8::from(SNAP_CHARGE_LEVEL[slot].load(Ordering::Relaxed) >= 3) << 1;
    c3 | lv3
}

unsafe extern "C" fn decode_action_state(actor: u32, bits: u8) {
    let Some(index) = (unsafe { Roster::current() }).and_then(|r| r.peer_index(actor)) else {
        return;
    };
    PEERS.update(index, actor, |slot, _| {
        let p = slot.get_or_insert_with(PeerState::new);
        if bits != u8::MAX {
            p.combo3_left_hand = (bits & 1) != 0;
            p.full_burst_lv3 = (bits & 2) != 0;
        }
        sync_peer_snap(index, actor, Some(p));
    });
}

unsafe extern "C" fn encode_position_state(actor: u32) -> remote::PositionSample {
    let fa = u8::from(gauge::is_full_accel(actor));
    let slot = find_snap_slot(actor);
    let hatch_open = u8::from(
        slot.is_some_and(|s| SNAP_HATCH[s].load(Ordering::Relaxed) != HATCH_CLOSED),
    );
    let c3_left = u8::from(slot.is_some_and(|s| SNAP_COMBO3_LEFT[s].load(Ordering::Relaxed)));
    let air_landed =
        u8::from(slot.is_some_and(|s| SNAP_AIR_DASH_LANDED[s].load(Ordering::Relaxed))) << 1;
    let charged =
        u8::from(slot.is_some_and(|s| SNAP_CHARGED_DASH[s].load(Ordering::Relaxed))) << 2;
    remote::PositionSample {
        action: c3_left | air_landed | charged,
        weapon: (fa << 1) | hatch_open,
    }
}

unsafe extern "C" fn decode_position_state(actor: u32, sample: remote::PositionSample) {
    let Some(index) = (unsafe { Roster::current() }).and_then(|r| r.peer_index(actor)) else {
        return;
    };
    PEERS.update(index, actor, |slot, _| {
        let p = slot.get_or_insert_with(PeerState::new);
        if sample.weapon <= 3 {
            p.full_accel = (sample.weapon & 2) != 0;
            if (sample.weapon & 1) != 0 && p.hatch_slot == HATCH_CLOSED {
                p.hatch_slot = HATCH_STATIC_OPEN;
            } else if (sample.weapon & 1) == 0 && p.active_id == u8::MAX {
                p.hatch_slot = HATCH_CLOSED;
            }
        }
        if sample.action <= 7 {
            p.combo3_left_hand = (sample.action & 1) != 0;
            p.air_dash_landed = (sample.action & 2) != 0;
            p.charged_dash = (sample.action & 4) != 0;
        }
        sync_peer_snap(index, actor, Some(p));
    });
}

unsafe extern "C" fn observe_hunters(local: u32) {
    unsafe { lifecycle::observe_controlled() };
    let roster = unsafe { Roster::current() };
    let area = unsafe { hunter::area(local) };
    for index in 0..remote::PLAYER_COUNT {
        let actor = roster
            .as_ref()
            .and_then(|r| r.peer(index))
            .filter(|&a| {
                !crate::party::is_controlled(a)
                    && remote::is_position_event_peer(crate::STYLE_ID, a)
                    && unsafe { hunter::is_quest(a) && hunter::area(a) == area }
            })
            .unwrap_or(0);
        let mut need_bind = false;
        let mut need_stop_fx = false;
        let is_custom = actor != 0
            && unsafe { !action::forced(actor) && axe_action(action::current(actor)).is_some() };
        PEERS.update(index, actor, |slot, changed| {
            // PeerStates clears the previous slot before calling us.
            need_stop_fx = changed;
            if actor == 0 {
                sync_peer_snap(index, 0, None);
                return;
            }
            let p = slot.get_or_insert_with(PeerState::new);
            if !p.banks_bound {
                p.banks_bound = true;
                need_bind = true;
            }
            if !is_custom {
                if p.active_id != u8::MAX {
                    need_stop_fx = true;
                }
                p.active_id = u8::MAX;
                p.sub_phase = 0;
                p.packed = None;
                p.hatch_slot = HATCH_CLOSED;
            }
            sync_peer_snap(index, actor, Some(p));
        });
        // Call GU bank binding, media/sound preload (for non-Accel-Axe teammates!) & peer VFX cleanup strictly OUTSIDE `PEERS` lock!
        if need_stop_fx {
            unsafe { fx::stop_peer(index) };
        }
        if need_bind && actor != 0 {
            unsafe {
                motion::bind_peer_banks(actor);
                media::preload();
            }
        }
    }
}

/// The converted effect and the follow-up animation share one entry frame.
fn attack_followup(id: u8, full_accel: bool) -> Option<(u16, Fx)> {
    match id {
        ACT_DRAW_SLASH => Some((1401, Fx::DrawSlash)),
        ACT_COMBO_2_FROM_DASH | ACT_COMBO_2_FROM_BURST => Some((1402, Fx::DashCombo2)),
        ACT_DRAW_BURST if full_accel => Some((1404, Fx::DrawBurstFullAccel)),
        ACT_DRAW_BURST => Some((1404, Fx::DrawBurstNormal)),
        _ => None,
    }
}

fn combo3_fx(left_hand: bool) -> Fx {
    if left_hand {
        Fx::LateSlashX3
    } else {
        Fx::SlashX3
    }
}

unsafe extern "C" fn peer_tick(actor: u32, state: u8) {
    if crate::party::is_controlled(actor)
        || !ACTIONS.contains(state)
        || unsafe { action::forced(actor) }
    {
        return;
    }
    let Some(index) = (unsafe { Roster::current() }).and_then(|r| r.peer_index(actor)) else {
        return;
    };
    if !unsafe { hunter::local().is_some_and(|h| hunter::area(h) == hunter::area(actor)) } {
        return;
    }

    enum PeerAction {
        None,
        Level,
        Start {
            combo3_left: bool,
            full_accel: bool,
            full_burst_lv3: bool,
            charged_dash: bool,
        },
        Replay {
            combo3_left: bool,
        },
        AdvancePhase {
            clip: u16,
            start: f32,
            blend: f32,
            emit_fx: Option<Fx>,
            entry_se: Option<(bool, u8)>,
        },
    }

    let waiting = unsafe { action::waiting_to_start(actor) };
    let Some(character) = (unsafe { Character::from_raw(actor) }) else {
        return;
    };
    let cur_packed = character.packed_motion();
    let mf = character.motion_frame();
    let elapsed = character.scene_frames().clamp(0.0, 4.0);
    let mut need_bind = false;
    let mut todo = PeerAction::None;
    let mut run_rate = None;
    let mut peer_wake = None;
    // Item `*`: Collect frame-timed remote peer SFX inside `PEERS` lock and fire strictly OUTSIDE lock!
    let mut frame_se: [Option<(bool, u8)>; 4] = [None; 4];
    let mut frame_se_len: usize = 0;

    PEERS.update(index, actor, |slot, _| {
        let p = slot.get_or_insert_with(PeerState::new);
        if !p.banks_bound {
            p.banks_bound = true;
            need_bind = true;
        }
        let starting = waiting || p.active_id != state;
        if state == ACT_JET_DASH_LOOP {
            let base_rate = if p.charged_dash { 1.20 } else { 0.85 };
            run_rate = Some(base_rate * if p.full_accel { 1.10 } else { 1. });
            if !starting {
                if p.packed != Some(cur_packed) {
                    todo = PeerAction::AdvancePhase {
                        clip: 1026,
                        start: 0.,
                        blend: 4.,
                        emit_fx: None,
                        entry_se: None,
                    };
                }
                return;
            }
            peer_wake = Some((0u8, if p.charged_dash { 0b111u8 } else { 0b011u8 }));
        }
        if starting {
            p.active_id = state;
            p.sub_phase = 0;
            p.se_mask = 0;
            p.fx_mask = 0;
            p.charge_timer = 0.0;
            p.air_dash_landed = false;
            p.packed = None;
            p.hatch_slot = initial_hatch_slot(state);
            sync_peer_snap(index, actor, Some(p));
            todo = PeerAction::Start {
                combo3_left: p.combo3_left_hand,
                full_accel: p.full_accel,
                full_burst_lv3: p.full_burst_lv3,
                charged_dash: p.charged_dash,
            };
            return;
        }
        if let Some(expected) = p.packed {
            if cur_packed != expected {
                if p.sub_phase == 0 {
                    todo = PeerAction::Replay {
                        combo3_left: p.combo3_left_hand,
                    };
                }
                return;
            }
        }
        if state == ACT_AIR_DASH_SLASH && p.air_dash_landed && p.sub_phase != 1 {
            p.sub_phase = 1;
            p.se_mask = 0;
            p.hatch_slot = HATCH_CLOSING;
            todo = PeerAction::AdvancePhase {
                clip: 1023,
                start: 0.0,
                blend: 6.0,
                emit_fx: None,
                entry_se: Some((true, media::SE_HATCH_CLOSE)),
            };
            sync_peer_snap(index, actor, Some(p));
            return;
        }

        // Item `*`: Schedule frame-timed weapon/common SE cues matching local `tick_custom`!
        let f = mf.frame;
        let mut queue_se = |bit: u8, at_frame: f32, common: bool, cue: u8| {
            if (p.se_mask & (1 << bit)) == 0 && f >= at_frame && frame_se_len < 4 {
                p.se_mask |= 1 << bit;
                frame_se[frame_se_len] = Some((common, cue));
                frame_se_len += 1;
            }
        };
        match state {
            ACT_COMBO_1 => queue_se(0, 24.0, false, 0),
            ACT_DRAW_SLASH if p.sub_phase == 1 => queue_se(0, 24.0, false, 0),
            ACT_COMBO_2 => queue_se(0, 32.0, false, 1),
            ACT_COMBO_2_FROM_DASH | ACT_COMBO_2_FROM_BURST if p.sub_phase == 1 => {
                queue_se(0, 32.0, false, 1);
            }
            ACT_COMBO_3 | ACT_LATE_SLAM => {
                queue_se(0, 68.0, false, 2);
                queue_se(1, 74.0, true, 3);
            }
            ACT_BURST_COMBO => {
                queue_se(0, 20.0, false, 3);
                queue_se(1, 34.0, false, 1);
                queue_se(2, 50.0, true, 6);
            }
            ACT_DRAW_BURST if p.sub_phase == 1 => {
                queue_se(0, 20.0, false, 3);
                queue_se(1, 34.0, false, 1);
                queue_se(2, 50.0, true, 6);
            }
            ACT_RISING_SLASH => {
                queue_se(0, 14.0, false, 1);
                queue_se(1, 22.0, true, 6);
            }
            ACT_CHARGED_DASH_START => {
                queue_se(0, 28.0, true, 0);
                queue_se(1, 48.0, true, 6);
            }
            ACT_DASH_SLASH => {
                queue_se(0, 26.0, false, 2);
                queue_se(1, 32.0, true, 3);
            }
            ACT_HYPER_DASH_SLASH => {
                queue_se(0, 16.0, true, 1);
                queue_se(1, 36.0, false, 2);
                queue_se(2, 50.0, true, 6);
                queue_se(3, 86.0, true, 7);
            }
            ACT_FULL_BURST => {
                queue_se(0, 16.0, false, 4);
                queue_se(1, 50.0, true, 14);
                queue_se(2, 98.0, true, 13);
                queue_se(3, 104.0, true, 12);
            }
            ACT_BACK_AVOID => {
                queue_se(2, 2.0, true, 1);
                queue_se(0, 12.0, false, 3);
                queue_se(1, 15.0, true, 6);
            }
            ACT_JET_JUMP if p.sub_phase == 0 => queue_se(0, 12.0, true, 2),
            ACT_DASH_FALL if p.sub_phase == 0 => queue_se(0, 16.0, false, 2),
            ACT_AIR_DASH_SLASH if p.sub_phase == 0 => {
                queue_se(0, 14.0, false, 2);
                queue_se(1, 20.0, true, 6);
            }
            ACT_GROUND_DASH_SLASH => {
                queue_se(0, 14.0, false, 2);
                queue_se(1, 20.0, true, 6);
            }
            ACT_BURST_FALL_LOOP if p.sub_phase == 0 => queue_se(0, 12.0, true, 6),
            ACT_BURST_FALL_LAND => queue_se(0, 3.0, true, 7),
            ACT_FULL_ACCEL => queue_se(0, 20.0, true, 16),
            ACT_SPINNING_BURST => {
                queue_se(0, 20.0, false, 4);
                queue_se(1, 61.0, true, 18);
                queue_se(2, 97.0, true, 18);
                queue_se(3, 142.0, true, 16);
            }
            ACT_BURST_CHARGE if p.sub_phase == 0 => queue_se(0, 52.0, true, media::SE_HATCH_OPEN),
            ACT_BURST_CHARGE_COMBO if p.sub_phase == 0 => {
                queue_se(0, 30.0, true, media::SE_HATCH_OPEN);
            }
            ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO if p.sub_phase == 1 => {
                p.charge_timer += elapsed;
                if (p.se_mask & 1) == 0 && p.charge_timer >= 20.0 && frame_se_len < 4 {
                    p.se_mask |= 1;
                    frame_se[frame_se_len] = Some((true, 8));
                    frame_se_len += 1;
                }
                if (p.se_mask & 2) == 0 && p.charge_timer >= 44.0 && frame_se_len < 4 {
                    p.se_mask |= 2;
                    frame_se[frame_se_len] = Some((true, 9));
                    frame_se_len += 1;
                }
                if (p.se_mask & 4) == 0 && p.charge_timer >= 70.0 && frame_se_len < 4 {
                    p.se_mask |= 4;
                    frame_se[frame_se_len] = Some((true, 10));
                    frame_se_len += 1;
                }
            }
            _ => {}
        }

        if returning_upright(state, p.sub_phase, mf) {
            todo = PeerAction::Level;
        }
        if p.sub_phase == 0 && mf.complete() {
            if let Some((clip, route)) = attack_followup(state, p.full_accel) {
                p.sub_phase = 1;
                p.se_mask = 0;
                todo = PeerAction::AdvancePhase {
                    clip,
                    start: route.start_frame(),
                    blend: 0.0,
                    emit_fx: Some(route),
                    entry_se: None,
                };
                sync_peer_snap(index, actor, Some(p));
                return;
            }
            match state {
                ACT_AIR_DASH_SLASH => {
                    p.sub_phase = 2;
                    p.se_mask = 0;
                    todo = PeerAction::AdvancePhase {
                        clip: 1022,
                        start: 60.0,
                        blend: 4.0,
                        emit_fx: None,
                        entry_se: None,
                    };
                }
                ACT_DRAW_JET_DASH => {
                    p.sub_phase = 1;
                    p.se_mask = 0;
                    todo = PeerAction::AdvancePhase {
                        clip: 1025,
                        start: 8.0,
                        blend: 0.0,
                        emit_fx: None,
                        entry_se: None,
                    };
                }
                ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO => {
                    p.sub_phase = 1;
                    p.se_mask = 0;
                    p.hatch_slot = HATCH_STATIC_OPEN;
                    todo = PeerAction::AdvancePhase {
                        clip: 1419,
                        start: 0.0,
                        blend: 2.0,
                        emit_fx: None,
                        entry_se: None,
                    };
                }
                ACT_JET_JUMP => {
                    p.sub_phase = 1;
                    p.se_mask = 0;
                    p.hatch_slot = HATCH_STATIC_OPEN;
                    todo = PeerAction::AdvancePhase {
                        clip: 1022,
                        start: 0.0,
                        blend: 4.0,
                        emit_fx: None,
                        entry_se: Some((true, 6)),
                    };
                }
                ACT_BURST_FALL_LOOP => {
                    p.sub_phase = 1;
                    p.se_mask = 0;
                    todo = PeerAction::AdvancePhase {
                        clip: 1410,
                        start: 0.0,
                        blend: 2.0,
                        emit_fx: Some(Fx::AirBurstDive),
                        entry_se: Some((true, 1)),
                    };
                }
                _ => {}
            }
            sync_peer_snap(index, actor, Some(p));
        }
    });

    // All GU engine calls happen strictly OUTSIDE the `PEERS` lock!
    if need_bind {
        unsafe {
            motion::bind_peer_banks(actor);
            media::preload();
        }
    }
    if let Some((old, wanted)) = peer_wake {
        unsafe { fx::wake(actor, index + 4, old, wanted) };
    }
    for (common, cue) in frame_se.into_iter().take(frame_se_len).flatten() {
        if common {
            unsafe { media::play_common_se(actor, cue) };
        } else {
            unsafe { media::play_weapon_se(actor, cue) };
        }
    }
    let new_packed = match todo {
        PeerAction::None => None,
        PeerAction::Level => {
            unsafe { movement::keep_upright(actor) };
            None
        }
        PeerAction::Start {
            combo3_left,
            full_accel,
            full_burst_lv3,
            charged_dash,
        } => {
            // Stop any previous looping/sustained VFX (e.g., AirBurstDive / JetDashLoop) on this peer!
            unsafe { fx::stop_peer(index) };
            if matches!(state, ACT_DRAW_SLASH | ACT_DRAW_BURST | ACT_DRAW_JET_DASH) {
                unsafe { action::set_weapon_drawn(actor, true) };
            }
            unsafe { start_movement(actor, state) };
            let (clip, start, blend) = initial_clip_start_blend(state, combo3_left);
            let packed = unsafe { motion::play(actor, clip, start, blend) };
            if packed.is_none() {
                return;
            }
            match state {
                ACT_COMBO_1 => unsafe { fx::start_peer(actor, Fx::SlashX1, index) },
                ACT_COMBO_2 => unsafe { fx::start_peer(actor, Fx::SlashX2, index) },
                ACT_COMBO_3 => unsafe { fx::start_peer(actor, combo3_fx(combo3_left), index) },
                ACT_LATE_SLAM => unsafe { fx::start_peer(actor, Fx::SlashX3, index) },
                ACT_BURST_COMBO => unsafe {
                    fx::start_peer(
                        actor,
                        if full_accel {
                            Fx::BurstA1FullAccel
                        } else {
                            Fx::BurstA1Normal
                        },
                        index,
                    )
                },
                ACT_RISING_SLASH => unsafe { fx::start_peer(actor, Fx::RisingA2, index) },
                ACT_JET_DASH_START => unsafe {
                    media::play_common_se(actor, 0);
                    fx::start_peer(actor, Fx::JetDashStart, index);
                },
                ACT_CHARGED_DASH_START => unsafe {
                    fx::start_peer(actor, Fx::ChargedDashStart, index)
                },
                ACT_DRAW_JET_DASH => unsafe {
                    if !charged_dash {
                        media::play_common_se(actor, 0);
                    }
                    fx::start_peer(actor, Fx::DrawJetDash, index);
                },
                ACT_JET_DASH_LOOP => {
                    if let Some((old, wanted)) = peer_wake.take() {
                        unsafe { fx::wake(actor, index + 4, old, wanted) };
                    }
                }
                ACT_DASH_PIVOT => unsafe {
                    media::play_common_se(actor, 0);
                    fx::start_peer(actor, Fx::DashPivot, index);
                },
                ACT_DASH_SLASH => unsafe { fx::start_peer(actor, Fx::DashSlash, index) },
                ACT_HYPER_DASH_SLASH => unsafe {
                    media::play_common_se(actor, 1);
                    fx::start_peer(actor, Fx::HyperDashSlash, index);
                },
                ACT_BACK_AVOID => unsafe {
                    media::play_common_se(actor, media::SE_HATCH_OPEN);
                    fx::start_peer(actor, Fx::BackAvoid, index);
                },
                ACT_JET_JUMP => unsafe { fx::start_peer(actor, Fx::JetJump, index) },
                ACT_DASH_FALL => unsafe { fx::start_peer(actor, Fx::AirSlashX, index) },
                ACT_AIR_DASH_SLASH | ACT_GROUND_DASH_SLASH => unsafe {
                    media::play_common_se(actor, 0);
                    fx::start_peer(actor, Fx::AirDashSlash, index);
                },
                ACT_BURST_FALL_LOOP => unsafe {
                    media::play_common_se(actor, 2);
                    fx::start_peer(actor, Fx::AirBurstHover, index);
                },
                ACT_BURST_FALL_LAND => unsafe { fx::start_peer(actor, Fx::AirBurstLand, index) },
                ACT_FULL_ACCEL => unsafe {
                    media::play_common_se(actor, 17);
                    fx::start_peer(actor, Fx::FullAccel, index);
                },
                ACT_SPINNING_BURST => unsafe {
                    media::play_common_se(actor, 19);
                    fx::start_peer(actor, Fx::SpinningBurst, index);
                },
                ACT_FULL_BURST => unsafe {
                    media::play_common_se(actor, 11);
                    fx::start_peer(
                        actor,
                        if full_burst_lv3 {
                            Fx::FullBurstFullAccel
                        } else {
                            Fx::FullBurstNormal
                        },
                        index,
                    );
                },
                _ => {}
            }
            packed
        }
        PeerAction::Replay { combo3_left } => {
            let (clip, start, _) = initial_clip_start_blend(state, combo3_left);
            unsafe { motion::play(actor, clip, start, 0.0) }
        }
        PeerAction::AdvancePhase {
            clip,
            start,
            blend,
            emit_fx,
            entry_se,
        } => {
            if state == ACT_AIR_DASH_SLASH && clip == 1023 {
                unsafe { action::start_weapon_state(actor) };
            }
            let packed = unsafe { motion::play(actor, clip, start, blend) };
            if packed.is_some() {
                if let Some((common, cue)) = entry_se {
                    if common {
                        unsafe { media::play_common_se(actor, cue) };
                    } else {
                        unsafe { media::play_weapon_se(actor, cue) };
                    }
                }
                if let Some(route) = emit_fx {
                    unsafe { fx::start_peer(actor, route, index) };
                }
            }
            packed
        }
    };
    if let Some(rate) = run_rate {
        unsafe { action::set_running_layer_rate(actor, rate, 0.05) };
    }
    if let Some(packed) = new_packed {
        PEERS.update(index, actor, |slot, _| {
            if let Some(p) = slot {
                p.packed = Some(packed);
            }
        });
    }
}

pub fn peer_is_full_accel(actor: u32) -> bool {
    if actor == 0 {
        return false;
    }
    for index in 0..remote::PLAYER_COUNT {
        if SNAP_PEER_ACTOR[index].load(Ordering::Relaxed) == actor {
            return SNAP_PEER_FULL_ACCEL[index].load(Ordering::Relaxed);
        }
    }
    false
}

#[derive(Clone, Copy)]
struct BattleState {
    actor: u32,
    cursor: ActionCursor,
    interrupted: bool,
    sub_phase: u8,
    phase_timer: f32,
    fx_mask: u8,
    wake_active: u8,
    loop_fx_timer: f32,
    air_vel_y: f32,
    /// Raw 60Hz timer after Jet Jump liftoff (`< 30.0` = 0.5s air action lockout) + pre-input queue.
    air_lockout_timer: f32,
    hatch_slot: u8,
    resume_dash: bool,
    dash_stick_idle_frames: f32,
    /// Double-tap left-stick detector (0.5s window).
    flick: StickFlick,
    /// Pre-input buffered during drawn Roll `(1, 6)`.
    roll_buf: BufferedInput,
    pending_pair: Option<PendingPair>,
    /// R tap detector during the jet dash loop & charged dash startup.
    r_released_since_entry: bool,
    r_tap_armed: bool,
    r_dash_tap_timer: f32,
    r_consumed: bool,
    /// Hold timers for `X` (1.2x Charge), `A` (1.2x A1/A2/Charge), and neutral `X+A` (0.80x Charge).
    x_hold_frames: f32,
    a_hold_frames: f32,
    xa_hold_frames: f32,
    /// Charged dash, motion-rate, MV multiplier, and charge conversion flags.
    charged_dash: bool,
    auto_charge_from_charged_dash: bool,
    action_speed_mult: f32,
    next_action_speed: f32,
    charge_speed_mult: f32,
    charge_focus_mult: f32,
    next_charge_speed: f32,
    charge_mv_mult: f32,
    next_charge_mv_mult: f32,
    charge_auto_release: bool,
    next_charge_auto_release: bool,
    charge_from_neutral_xa: bool,
    next_charge_from_neutral_xa: bool,
    charge_r_hold_frames: f32,
    charge_hatch_opened: bool,
    charge_stage: u8,
    charge_full_ready: bool,
    charge_loop_timer: f32,
    charge_convert_spinning: bool,
    /// Ground cancels (X2/X3/A2 X+A or R+X+A) use half the normal 1414 travel.
    hyper_half_dist: bool,
    spin_turn: SpinTurn,
    next_spin_entry: SpinEntry,
    prev_pos: [f32; 3],
    mv_mult: f32,
    next_mv_mult: f32,
    current_rate: f32,
    /// Gradual pre-swing turn state (X3 45°/0.25s, A2 90°/0.35s) & Roll 360° override.
    free_360_turn: bool,
    next_free_360_turn: bool,
    gradual_turn_remaining: i32,
    gradual_turn_step: f32,
    gradual_turn_accum: f32,
    /// 2-phase Continuous Pivot (`1412`) tracking (Phase 1 <= 30° gradual, Phase 2 <= 60° snap = 90°).
    pivot_phase1_turned: i32,
    pivot_phase2_done: bool,
    /// Hand-continuity flag when entering X3 (`1403@26`) from A2 or late X2 recovery (`f >= 99`).
    combo3_left_hand: bool,
    next_combo3_left_hand: bool,
    a2_x3_queued: bool,
    a1_back_avoid_queued: bool,
    entered_from_neutral: bool,
    next_from_neutral: bool,
    entered_as_draw_lunge: bool,
    next_draw_lunge: bool,
    draw_r_was_held: bool,
    next_draw_r_was_held: bool,
    next_blend: f32,
    // Energy Loop / Charge / Pivot / Dash Charge / Draw Pre-Input / Blue VFX / Ledge / Ukemi extensions:
    charge_release_level: u8,
    next_charge_release_level: u8,
    special_charge_accel_depleted: bool,
    pivot_charged: bool,
    next_pivot_charged: bool,
    dash_charge_active: bool,
    dash_charge_opened: bool,
    dash_charge_timer: f32,
    dash_charge_fuel_spent: f32,
    dash_charge_stage: u8,
    preserve_dash_charge: bool,
    charged_dash_bonus: u8,
    next_charged_dash_bonus: u8,
    charge_carried_dash_bonus: u8,
    blue_fx: bool,
    next_blue_fx: bool,
    draw_charged_dash: bool,
    next_draw_charged_dash: bool,
    sheathed_r_hold_frames: f32,
    item_draw_buf: u8,
    item_draw_ttl: f32,
    special_charge_hold_frames: f32,
    special_charge_rearm_lock: bool,
    special_charge_reverse_y: bool,
    special_charge_y_drained: bool,
    ledge_jump_mode: u8,
    next_ledge_jump_mode: u8,
    ledge_land_resume: u8,
    climb_resume_active: bool,
    climb_resume_charged: bool,
    climb_resume_pivot: u8,
    climb_resume_r_hold: f32,
    climb_pivot_30deg: bool,
    next_climb_pivot_30deg: bool,
    back_avoid_lift_applied: f32,
    dash_charge_release_stage: u8,
    next_dash_charge_release_stage: u8,
    next_combo3_start_override: f32,
    from_back_avoid_lunge: bool,
    next_from_back_avoid_lunge: bool,
    ukemi_short_back_avoid: bool,
    next_ukemi_short_back_avoid: bool,
    dash_target_yaw: Option<u16>,
    overheat_warn_timer: f32,
    overheat_was_drawn: bool,
    hatch_anim_timer: f32,
    // v1.2 additions (Items 18, 19, 21, 24):
    charge_vfx_tier: u8,
    next_charge_vfx_tier: u8,
    charge_vfx_stopped: bool,
    pivot_dc_queued: u8,
    burst_fall_dash_buf: u8,
    next_burst_fall_dash_buf: u8,
    air_charge_stage: u8,
    next_air_charge_stage: u8,
    spin_grounded: bool,
    // v1.4 Edition 2/3 additions:
    sheathed_no_stick_frames: f32,
    next_init_air_vy: f32,
    dash_fall_mount_val: u16,
}

const INIT: BattleState = BattleState {
    actor: 0,
    cursor: ActionCursor::EMPTY,
    interrupted: false,
    sub_phase: 0,
    phase_timer: 0.0,
    fx_mask: 0,
    wake_active: 0,
    loop_fx_timer: 0.0,
    air_vel_y: 0.0,
    air_lockout_timer: 0.0,
    hatch_slot: HATCH_CLOSED,
    resume_dash: false,
    dash_stick_idle_frames: 0.0,
    flick: StickFlick::EMPTY,
    roll_buf: BufferedInput::None,
    pending_pair: None,
    r_released_since_entry: false,
    r_tap_armed: false,
    r_dash_tap_timer: 0.0,
    r_consumed: false,
    x_hold_frames: 0.0,
    a_hold_frames: 0.0,
    xa_hold_frames: 0.0,
    charged_dash: false,
    auto_charge_from_charged_dash: false,
    action_speed_mult: 1.0,
    next_action_speed: 1.0,
    charge_speed_mult: 1.0,
    charge_focus_mult: 1.0,
    next_charge_speed: 1.0,
    charge_mv_mult: 1.0,
    next_charge_mv_mult: 1.0,
    charge_auto_release: false,
    next_charge_auto_release: false,
    charge_from_neutral_xa: false,
    next_charge_from_neutral_xa: false,
    charge_r_hold_frames: 0.0,
    charge_hatch_opened: false,
    charge_stage: 0,
    charge_full_ready: false,
    charge_loop_timer: 0.0,
    charge_convert_spinning: false,
    hyper_half_dist: false,
    spin_turn: SpinTurn::IDLE,
    next_spin_entry: SpinEntry::Neutral,
    prev_pos: [0.0; 3],
    mv_mult: 1.0,
    next_mv_mult: 1.0,
    current_rate: 1.0,
    free_360_turn: false,
    next_free_360_turn: false,
    gradual_turn_remaining: 0,
    gradual_turn_step: 0.0,
    gradual_turn_accum: 0.0,
    pivot_phase1_turned: 0,
    pivot_phase2_done: false,
    combo3_left_hand: false,
    next_combo3_left_hand: false,
    a2_x3_queued: false,
    a1_back_avoid_queued: false,
    entered_from_neutral: false,
    next_from_neutral: false,
    entered_as_draw_lunge: false,
    next_draw_lunge: false,
    draw_r_was_held: false,
    next_draw_r_was_held: false,
    next_blend: 0.0,
    charge_release_level: 3,
    next_charge_release_level: 3,
    special_charge_accel_depleted: false,
    pivot_charged: false,
    next_pivot_charged: false,
    dash_charge_active: false,
    dash_charge_opened: false,
    dash_charge_timer: 0.0,
    dash_charge_fuel_spent: 0.0,
    dash_charge_stage: 0,
    preserve_dash_charge: false,
    charged_dash_bonus: 0,
    next_charged_dash_bonus: 0,
    charge_carried_dash_bonus: 0,
    blue_fx: false,
    next_blue_fx: false,
    draw_charged_dash: false,
    next_draw_charged_dash: false,
    sheathed_r_hold_frames: 0.0,
    item_draw_buf: 0,
    item_draw_ttl: 0.0,
    special_charge_hold_frames: 0.0,
    special_charge_rearm_lock: false,
    special_charge_reverse_y: false,
    special_charge_y_drained: false,
    ledge_jump_mode: 0,
    next_ledge_jump_mode: 0,
    ledge_land_resume: 0,
    climb_resume_active: false,
    climb_resume_charged: false,
    climb_resume_pivot: 0,
    climb_resume_r_hold: 0.0,
    climb_pivot_30deg: false,
    next_climb_pivot_30deg: false,
    back_avoid_lift_applied: 0.0,
    dash_charge_release_stage: 0,
    next_dash_charge_release_stage: 0,
    next_combo3_start_override: 0.0,
    from_back_avoid_lunge: false,
    next_from_back_avoid_lunge: false,
    ukemi_short_back_avoid: false,
    next_ukemi_short_back_avoid: false,
    dash_target_yaw: None,
    overheat_warn_timer: 0.0,
    overheat_was_drawn: false,
    hatch_anim_timer: 0.0,
    charge_vfx_tier: 0,
    next_charge_vfx_tier: 0,
    charge_vfx_stopped: false,
    pivot_dc_queued: 0,
    burst_fall_dash_buf: 0,
    next_burst_fall_dash_buf: 0,
    air_charge_stage: 0,
    next_air_charge_stage: 0,
    spin_grounded: true,
    sheathed_no_stick_frames: 0.0,
    next_init_air_vy: 0.0,
    dash_fall_mount_val: 45,
};

static CONTROLLED: Shared<[BattleState; PARTY_SLOTS]> = Shared::new([INIT; PARTY_SLOTS]);

fn slot_for_battle(states: &[BattleState; PARTY_SLOTS], actor: u32) -> usize {
    if actor != 0 {
        if let Some(i) = states.iter().position(|b| b.actor == actor) {
            return i;
        }
    }
    crate::party::slot_of(actor)
}

fn with_state<R>(actor: u32, f: impl FnOnce(&mut BattleState) -> R) -> R {
    CONTROLLED.with(|states| {
        let idx = slot_for_battle(states, actor);
        f(&mut states[idx])
    })
}

fn try_with_state<R>(actor: u32, f: impl FnOnce(&mut BattleState) -> R) -> Option<R> {
    CONTROLLED.try_with(|states| {
        let idx = slot_for_battle(states, actor);
        f(&mut states[idx])
    })
}

/// Stabilizes the quest camera vertically during `ACT_BACK_AVOID`'s true-Y parabolic arc:
/// - On flat ground, cancels 100% of the temporary `+201.65 cm` upward jump in `POSITION.y` so
///   the camera NEVER snaps/bobs upward while the hunter's real terrain & hurtbox follow the arc.
/// - On landing atop a higher ledge, glides the camera smoothly up to the new elevation (~0.2s).
/// - On dropping off a higher cliff, follows the hunter downward naturally once below takeoff Y.
#[derive(Clone, Copy)]
struct BackAvoidCamera {
    actor: u32,
    active: bool,
    airborne: bool,
    ref_captured: bool,
    floor_y: f32,
    target_h_ref: f32,
}

const BACK_AVOID_CAM_EMPTY: BackAvoidCamera = BackAvoidCamera {
    actor: 0,
    active: false,
    airborne: false,
    ref_captured: false,
    floor_y: 0.0,
    target_h_ref: 0.0,
};

static BACK_AVOID_CAM: Shared<BackAvoidCamera> = Shared::new(BACK_AVOID_CAM_EMPTY);

pub unsafe extern "C" fn camera_lens(actor: u32, elapsed: f32, lens: &mut CameraLens) {
    if !crate::party::is_local_player(actor) {
        return;
    }
    let hunter_y = unsafe { ((actor + 68) as *const f32).read() };
    if !hunter_y.is_finite() {
        return;
    }
    BACK_AVOID_CAM.with(|cam| {
        if !cam.active || cam.actor != actor {
            return;
        }
        if !cam.ref_captured {
            cam.floor_y = hunter_y;
            cam.target_h_ref = lens.target_height;
            cam.ref_captured = true;
            return;
        }
        if !cam.airborne {
            let dt = elapsed.clamp(0.0, 4.0);
            let step = 10.0 * dt;
            let diff = hunter_y - cam.floor_y;
            if diff.abs() <= step.max(0.5) {
                cam.floor_y = hunter_y;
                cam.active = false;
                return;
            }
            cam.floor_y += diff.signum() * step;
        }
        let ty = hunter_y + lens.target_height;
        let max_ty = cam.floor_y + cam.target_h_ref;
        let excess = (ty - max_ty).max(0.0);
        if excess > 0.0 && excess.is_finite() {
            lens.eye_height -= excess;
            lens.target_height -= excess;
        }
    });
}

pub fn begin_hunt(actor: u32) {
    let is_local = actor == 0 || crate::party::is_local_player(actor);
    let slot = crate::party::slot_of(actor);
    with_raw_pad(actor, |pad| *pad = RawPad::default());
    with_ukemi(actor, |u| u.reset());
    media::clear_contacts_for(actor);
    clear_snap_slot(slot);
    if is_local {
        BACK_AVOID_CAM.with(|c| *c = BACK_AVOID_CAM_EMPTY);
        unsafe { fx::stop_all() };
        for index in 0..remote::PLAYER_COUNT {
            PEERS.update(index, 0, |_, _| {});
            sync_peer_snap(index, 0, None);
        }
    } else {
        unsafe { fx::stop_for(actor) };
    }
    CONTROLLED.with(|states| {
        let idx = slot_for_battle(states, actor);
        states[idx] = BattleState { actor, ..INIT };
        sync_snap_slot(idx, &states[idx]);
    });
}

pub fn hatch_slot(actor: u32) -> u8 {
    if actor == 0 {
        return HATCH_CLOSED;
    }
    if let Some(slot) = find_snap_slot(actor) {
        return SNAP_HATCH[slot].load(Ordering::Relaxed);
    }
    for index in 0..remote::PLAYER_COUNT {
        if SNAP_PEER_ACTOR[index].load(Ordering::Relaxed) == actor {
            return SNAP_PEER_HATCH[index].load(Ordering::Relaxed);
        }
    }
    HATCH_CLOSED
}

pub fn combo3_from_left_hand(actor: u32) -> bool {
    if actor == 0 {
        return false;
    }
    if let Some(slot) = find_snap_slot(actor) {
        return SNAP_ACTIVE_ID[slot].load(Ordering::Relaxed) == ACT_COMBO_3
            && SNAP_COMBO3_LEFT[slot].load(Ordering::Relaxed);
    }
    for index in 0..remote::PLAYER_COUNT {
        if SNAP_PEER_ACTOR[index].load(Ordering::Relaxed) == actor {
            return SNAP_PEER_ACTIVE_ID[index].load(Ordering::Relaxed) == ACT_COMBO_3
                && SNAP_PEER_COMBO3_LEFT[index].load(Ordering::Relaxed);
        }
    }
    false
}

/// Exact MHXR `_WE15_ATTACK_TBL` initial `(clip, start_frame, blend_60hz)` for each action.
fn initial_clip_start_blend(id: u8, combo3_left_hand: bool) -> (u16, f32, f32) {
    match id {
        ACT_COMBO_1 => (1401, 0.0, 8.0),
        ACT_COMBO_2 => (1402, 0.0, 4.0),
        ACT_LATE_SLAM => (1455, 0.0, 6.0),
        ACT_COMBO_3 => (
            1403,
            combo3_fx(combo3_left_hand).start_frame(),
            if combo3_left_hand { 10.0 } else { 4.0 },
        ),
        ACT_DRAW_SLASH => (1440, 0.0, 4.0),
        ACT_BURST_COMBO => (1404, 0.0, 8.0),
        ACT_RISING_SLASH => (1405, 0.0, 4.0),
        ACT_JET_DASH_START => (1025, 0.0, 6.0),
        ACT_CHARGED_DASH_START => (1028, 0.0, 6.0),
        ACT_DASH_PIVOT => (1412, 0.0, 4.0),
        ACT_JET_DASH_LOOP => (1026, 0.0, 2.0),
        ACT_JET_DASH_BRAKE => (1027, 0.0, 4.0),
        ACT_DASH_SLASH => (1406, 0.0, 4.0),
        ACT_HYPER_DASH_SLASH => (1414, 0.0, 4.0),
        ACT_BURST_CHARGE => (1415, 0.0, 8.0),
        ACT_BURST_CHARGE_COMBO => (1418, 0.0, 6.0),
        ACT_FULL_BURST => (1420, 0.0, 2.0),
        ACT_BACK_AVOID => (1421, 0.0, 4.0),
        ACT_JET_JUMP => (1021, 0.0, 6.0),
        ACT_DASH_FALL => (1407, 0.0, 4.0),
        ACT_AIR_DASH_SLASH => (1451, 0.0, 4.0),
        ACT_GROUND_DASH_SLASH => (1453, 0.0, 4.0),
        ACT_BURST_FALL_LOOP => (1409, 0.0, 4.0),
        ACT_BURST_FALL_LAND => (1411, 0.0, 2.0),
        ACT_FULL_ACCEL => (1422, 0.0, 4.0),
        ACT_SPINNING_BURST => (1452, 0.0, 6.0),
        ACT_COMBO_2_FROM_DASH => (1443, 0.0, 4.0),
        ACT_COMBO_2_FROM_BURST => (1454, 0.0, 6.0),
        ACT_DRAW_BURST => (1441, 0.0, 4.0),
        ACT_DRAW_JET_DASH => (1442, 0.0, 4.0),
        _ => (1001, 0.0, 6.0),
    }
}

/// Initial wg15 hatch & 3-rod slot for each action.
/// - X3 (`ACT_COMBO_3`), ALL Jet Dash actions, AND Burst Charge startup (`1415`/`1418` BEFORE crouch frame!)
///   start FULLY CLOSED!
fn initial_hatch_slot(id: u8) -> u8 {
    match id {
        ACT_JET_JUMP | ACT_BACK_AVOID => HATCH_OPENING,
        ACT_FULL_BURST
        | ACT_BURST_COMBO
        | ACT_DRAW_BURST
        | ACT_RISING_SLASH
        | ACT_DASH_SLASH
        | ACT_HYPER_DASH_SLASH
        | ACT_DASH_FALL
        | ACT_AIR_DASH_SLASH
        | ACT_GROUND_DASH_SLASH
        | ACT_BURST_FALL_LOOP
        | ACT_BURST_FALL_LAND
        | ACT_FULL_ACCEL
        | ACT_SPINNING_BURST => HATCH_STATIC_OPEN,
        _ => HATCH_CLOSED,
    }
}

/// Transition wg15 axe hatch state and play DISTINCT MHXR SFX for
/// OPEN (`SE_HATCH_OPEN`, cue 5) vs CLOSE (`SE_HATCH_CLOSE`, cue 20)!
/// While Overheated and weapon is drawn, keep the hatch open (preventing spurious close SFX on combo end/roll).
unsafe fn set_hatch(actor: u32, new_slot: u8, b: &mut BattleState) {
    let target = if gauge::local_overheated()
        && unsafe { action::weapon_drawn(actor) }
        && matches!(new_slot, HATCH_CLOSED | HATCH_CLOSING)
    {
        HATCH_STATIC_OPEN
    } else {
        new_slot
    };
    let prev = b.hatch_slot;
    b.hatch_slot = target;
    SNAP_HATCH[snap_slot_for(actor)].store(target, Ordering::Relaxed);
    let was_open = matches!(prev, HATCH_OPENING | HATCH_STATIC_OPEN);
    let now_opening = matches!(target, HATCH_OPENING | HATCH_STATIC_OPEN);
    let now_closing = target == HATCH_CLOSING || (was_open && target == HATCH_CLOSED);
    if !was_open && now_opening {
        unsafe { media::play_common_se(actor, media::SE_HATCH_OPEN) };
    } else if was_open && now_closing {
        unsafe { media::play_common_se(actor, media::SE_HATCH_CLOSE) };
    }
}

/// Unconditional hatch close used when Overheat ends or weapon is sheathed during Overheat.
unsafe fn force_close_hatch(actor: u32, b: &mut BattleState) {
    let prev = b.hatch_slot;
    b.hatch_slot = HATCH_CLOSING;
    b.hatch_anim_timer = 0.0;
    SNAP_HATCH[snap_slot_for(actor)].store(HATCH_CLOSING, Ordering::Relaxed);
    if matches!(prev, HATCH_OPENING | HATCH_STATIC_OPEN) {
        unsafe { media::play_common_se(actor, media::SE_HATCH_CLOSE) };
    }
}

// Keep GU's terrain alignment through the attack. Allow up to 60 motion
// frames for GU to ease pitch and roll out before drawn idle takes over.
fn returning_upright(id: u8, phase: u8, mf: MotionFrame) -> bool {
    match id {
        ACT_GROUND_DASH_SLASH => mf.frame >= 40.0,
        ACT_AIR_DASH_SLASH => phase == 1, // 1023, after floor contact
        ACT_JET_JUMP => phase == 2,
        ACT_DASH_FALL => phase == 1 && mf.frame >= 54.0,
        ACT_COMBO_1
        | ACT_COMBO_2
        | ACT_COMBO_3
        | ACT_LATE_SLAM
        | ACT_DRAW_SLASH
        | ACT_BURST_COMBO
        | ACT_RISING_SLASH
        | ACT_DASH_SLASH
        | ACT_HYPER_DASH_SLASH
        | ACT_FULL_BURST
        | ACT_BACK_AVOID
        | ACT_BURST_FALL_LAND
        | ACT_FULL_ACCEL
        | ACT_SPINNING_BURST
        | ACT_COMBO_2_FROM_DASH
        | ACT_COMBO_2_FROM_BURST
        | ACT_DRAW_BURST => mf.end > 0.0 && mf.frame >= 48.0 && mf.end - mf.frame <= 60.0,
        _ => false,
    }
}

unsafe fn start_movement(actor: u32, id: u8) {
    if matches!(
        id,
        ACT_DASH_FALL | ACT_AIR_DASH_SLASH | ACT_BURST_FALL_LOOP | ACT_HYPER_DASH_SLASH
    ) {
        unsafe {
            action::start_airborne_weapon_state(actor);
            if id == ACT_HYPER_DASH_SLASH {
                // Item 3: Clear airborne super-armor bit so Spinning Combo keeps its exact
                // authored i-frames + post-iframe Hyper Armor while crossing ledges seamlessly!
                let flags = (actor + 10057) as *mut u8;
                flags.write(flags.read() & !0x40);
            }
        }
        return;
    }
    unsafe { action::start_weapon_state(actor) };
    if matches!(
        id,
        ACT_JET_DASH_START
            | ACT_DRAW_JET_DASH
            | ACT_CHARGED_DASH_START
            | ACT_JET_DASH_LOOP
            | ACT_DASH_PIVOT
            | ACT_JET_DASH_BRAKE
    ) {
        unsafe { movement::keep_upright(actor) };
    }
}

/// Exact per-hit `(fuel_recovery, accel_recovery)` profile for every action (v1.2 energy loop!).
fn hit_profile_for(id: u8, dash_charge_stage: u8) -> (f32, f32) {
    match id {
        ACT_COMBO_1 | ACT_DRAW_SLASH => (25.0, 0.0),
        ACT_COMBO_2 | ACT_COMBO_2_FROM_DASH | ACT_COMBO_2_FROM_BURST => (15.0, 0.0),
        ACT_COMBO_3 | ACT_LATE_SLAM => (40.0, 0.0),
        // v1.4 Edition 2: A1 3 hits -> total (+10 Fuel, +10 Accel)
        ACT_BURST_COMBO | ACT_DRAW_BURST => (10.0 / 3.0, 10.0 / 3.0),
        // v1.4 Edition 2: A2 (all variants) 2 hits -> total (+10 Fuel, +5 Accel)
        ACT_RISING_SLASH => (5.0, 2.5),
        // Item 11: Dash Slash -> +20 Fuel
        ACT_DASH_SLASH => (20.0, 0.0),
        ACT_HYPER_DASH_SLASH => {
            if dash_charge_stage >= 2 {
                (20.0 / 6.0, 20.0 / 6.0) // Dash-Charged Spinning Combo Lv2+: 6 hits -> total (+20, +20)
            } else {
                (10.0 / 6.0, 10.0 / 6.0) // Normal / Linked / Lv0-1: 6 hits -> total (+10, +10)
            }
        }
        ACT_FULL_BURST => (10.0 / 3.0, 20.0 / 3.0), // 3 hits -> total (+10, +20)
        // Item 16: Spinning Burst spin hits (+3.0F, +0.2A); final 2 hits switch to (+5.0F, +2.0A)!
        ACT_SPINNING_BURST => (3.0, 0.2),
        ACT_DASH_FALL => (45.0, 0.0),
        ACT_BURST_FALL_LOOP | ACT_BURST_FALL_LAND => (10.0 / 6.0, 20.0 / 6.0), // 6 hits -> total (+10, +20)
        ACT_AIR_DASH_SLASH | ACT_GROUND_DASH_SLASH => (1.0, 1.0),              // 2 hits -> total (+2, +2)
        _ => (0.0, 0.0),
    }
}

/// Focus (`集中`) skill speed factor (`1.2x` for Focus, `0.8x` for Slow, `1.0x` normal).
unsafe fn focus_charge_mult(actor: u32) -> f32 {
    match unsafe { action::ChargeSkill::equipped(actor) } {
        action::ChargeSkill::Focus => 1.2,
        action::ChargeSkill::Slow => 0.8,
        action::ChargeSkill::Normal => 1.0,
    }
}

unsafe fn apply_spend_outcome(
    actor: u32,
    outcome: gauge::SpendOutcome,
    b: &mut BattleState,
) -> bool {
    match outcome {
        gauge::SpendOutcome::Denied => false,
        gauge::SpendOutcome::Normal => true,
        gauge::SpendOutcome::OverheatLoan => {
            b.overheat_warn_timer = 0.0;
            b.overheat_was_drawn = true;
            unsafe {
                media::play_common_se(actor, media::SE_OVERHEAT_STEAM);
                if b.hatch_slot == HATCH_CLOSED || b.hatch_slot == HATCH_CLOSING {
                    set_hatch(actor, HATCH_OPENING, b);
                    b.hatch_anim_timer = 0.0;
                }
            }
            true
        }
    }
}

/// Spend ATTACK fuel (`0.8x` in Full Accel), supporting `贷款释放` (15s Overheat)!
/// Automatically plays GU Gunlance cooling steam (`cue 21`) & opens hatch on Overheat trigger!
unsafe fn spend_attack(actor: u32, cost: f32, b: &mut BattleState) -> bool {
    unsafe { apply_spend_outcome(actor, gauge::spend_attack_fuel(cost), b) }
}

/// Spend Special Charge release fuel (`30F`): allows `贷款释放` (triggers Overheat) even when
/// Fuel was drained below 30 (including 0) by holding `Y` during this Special Charge!
unsafe fn spend_special_charge_attack(actor: u32, cost: f32, b: &mut BattleState) -> bool {
    let outcome = gauge::spend_special_charge_attack_fuel(cost, b.special_charge_y_drained);
    unsafe { apply_spend_outcome(actor, outcome, b) }
}

/// Maintain Overheat hatch & Charge Blade warning SFX across drawn, sheathed, and fade-out states!
unsafe fn sync_overheat_presentation(
    actor: u32,
    drawn: bool,
    raw_dt: f32,
    oh_ev: gauge::OverheatTickEvent,
    b: &mut BattleState,
) {
    if b.hatch_slot == HATCH_OPENING || b.hatch_slot == HATCH_CLOSING {
        b.hatch_anim_timer += raw_dt;
        if b.hatch_anim_timer >= 11.0 {
            b.hatch_anim_timer = 0.0;
            b.hatch_slot = if b.hatch_slot == HATCH_OPENING {
                HATCH_STATIC_OPEN
            } else {
                HATCH_CLOSED
            };
        }
    }

    if oh_ev == gauge::OverheatTickEvent::Ended {
        b.overheat_warn_timer = 0.0;
        if b.overheat_was_drawn || drawn {
            unsafe {
                media::play_common_se(actor, media::SE_OVERHEAT_WARN_SOFT);
                if drawn {
                    force_close_hatch(actor, b);
                }
            }
        }
        b.overheat_was_drawn = false;
        return;
    }

    if gauge::local_overheated() {
        if drawn {
            if !b.overheat_was_drawn {
                b.overheat_was_drawn = true;
                b.overheat_warn_timer = 0.0;
                unsafe {
                    set_hatch(actor, HATCH_OPENING, b);
                    b.hatch_anim_timer = 0.0;
                    media::play_common_se(actor, media::SE_OVERHEAT_WARN);
                }
            } else {
                b.overheat_warn_timer += raw_dt;
                if b.overheat_warn_timer >= 50.0 {
                    b.overheat_warn_timer = 0.0;
                    unsafe { media::play_common_se(actor, media::SE_OVERHEAT_WARN) };
                }
            }
        } else if b.overheat_was_drawn {
            // Sheathed during Overheat: silence warning SFX & close hatch (with close SFX),
            // while Overheat countdown keeps running!
            b.overheat_was_drawn = false;
            b.overheat_warn_timer = 0.0;
            unsafe {
                force_close_hatch(actor, b);
            }
        }
    } else {
        b.overheat_was_drawn = false;
        b.overheat_warn_timer = 0.0;
    }
}

/// Scale forward ground root-motion displacement to `keep_scale` (`< 1.0` damps, `> 1.0` boosts)
/// using GU's collision-safe integrator.
unsafe fn damp_ground_forward_travel(actor: u32, keep_scale: f32, prev_pos: &mut [f32; 3]) {
    let Some(character) = (unsafe { Character::from_raw(actor) }) else {
        return;
    };
    let pos = character.position();
    let dx = pos[0] - prev_pos[0];
    let dz = pos[2] - prev_pos[2];
    let dist_sq = dx * dx + dz * dz;
    if dist_sq > 0.0004 && dist_sq < 6400.0 {
        let yaw_rad =
            (f32::from(unsafe { movement::yaw(actor) }) / 65536.0) * core::f32::consts::TAU;
        let sin = libm::sinf(yaw_rad);
        let cos = libm::cosf(yaw_rad);
        let fwd = dx * sin + dz * cos;
        if fwd.abs() > 0.01 {
            unsafe { movement::displace_forward(actor, fwd * (keep_scale - 1.0)) };
        }
    }
    *prev_pos = character.position();
}

/// Detect Switch Select (`-`) / MHGU Special Attack button without conflicting with Start menu.
unsafe fn select_pressed(actor: u32, input: &Input) -> bool {
    if input.command(8) {
        return true;
    }
    unsafe { Buttons::native(actor).pressed & input::special_attack_mask() != 0 }
}

/// Instant 1-frame turn toward left stick, clamped to `±max_turn_units` (updates BOTH `+4076` and `+5280`).
unsafe fn snap_turn_clamped(actor: u32, max_turn_units: i32) {
    let Some(rel) = (unsafe { movement::attack_turn_yaw(actor) }) else {
        return;
    };
    let delta = -(rel as i16 as i32);
    let step = delta.clamp(-max_turn_units, max_turn_units);
    let next = unsafe { movement::yaw(actor) }.wrapping_add(step as u16);
    unsafe { movement::set_facing(actor, next) };
}

/// Camera-relative (Type 1 override!) instant clamped turn toward left stick — fixes Type 2 dash/pivot spinning!
unsafe fn snap_turn_clamped_camera(actor: u32, max_turn_units: i32) {
    let Some(rel) = (unsafe { movement::live_relative_stick_yaw(actor) }) else {
        return;
    };
    let delta = -(rel as i16 as i32);
    let step = delta.clamp(-max_turn_units, max_turn_units);
    let next = unsafe { movement::yaw(actor) }.wrapping_add(step as u16);
    unsafe { movement::set_facing(actor, next) };
}

/// Schedule a smooth camera-relative (Type 1 override!) turn toward `target_world_yaw` (or live stick) over `duration_frames`!
unsafe fn begin_gradual_turn_camera(
    actor: u32,
    target_world_yaw: Option<u16>,
    max_turn_units: i32,
    duration_frames: f32,
    b: &mut BattleState,
) {
    b.gradual_turn_remaining = 0;
    b.gradual_turn_step = 0.0;
    b.gradual_turn_accum = 0.0;
    let cur_yaw = unsafe { movement::yaw(actor) };
    let delta = if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
        // ALWAYS prefer live latest left-stick camera direction!
        -(rel as i16 as i32)
    } else if let Some(saved) = target_world_yaw {
        saved.wrapping_sub(cur_yaw) as i16 as i32
    } else {
        return;
    };
    let total = delta.clamp(-max_turn_units, max_turn_units);
    if total == 0 || duration_frames <= 1.0 {
        unsafe { movement::set_facing(actor, cur_yaw.wrapping_add(total as u16)) };
        return;
    }
    b.gradual_turn_remaining = total;
    b.gradual_turn_step = (total as f32) / duration_frames;
    b.gradual_turn_accum = 0.0;
}

/// Ankle-pinned 1026 dash playback rate (Normal 0.85x, Charged locked at 120% native speed = 1.20x!).
fn dash_rate(charged: bool) -> f32 {
    if charged { 1.20 } else { 0.85 }
}

/// 3-layer wake mask: Normal Dash uses 2 refined layers (`0b011`), Charged Dash ignites all 3 (`0b111`).
fn dash_wake_mask(charged: bool) -> u8 {
    if charged { 0b111 } else { 0b011 }
}

unsafe fn steer_towards_stick(actor: u32, max_turn_units: i32) {
    unsafe { snap_turn_clamped(actor, max_turn_units) };
}

/// GU scene frames. Only the evade clock scales with Evasion. Keep the
/// original push protection independent of the attack's animation speed.
unsafe fn grant_entry_protection(
    actor: u32,
    id: u8,
    pivot_charged: bool,
    from_back_avoid_lunge: bool,
    spin_entry: SpinEntry,
    dash_charge_stage: u8,
) {
    let eva = unsafe { hunter::evasion_level(actor) };
    let (frames, push) = match id {
        ACT_DASH_PIVOT if pivot_charged => {
            // beta3.5: Charged Pivot: 18f base / 23f Eva+1 / 28f Eva+2!
            let f = match eva {
                2.. => 28.0,
                1 => 23.0,
                _ => 18.0,
            };
            (f, 32.0)
        }
        ACT_DASH_PIVOT => {
            // Continuous Pivot: 18f base / 23f Eva+1 / 28f Eva+2!
            let f = match eva {
                2.. => 28.0,
                1 => 23.0,
                _ => 18.0,
            };
            (f, 25.0)
        }
        ACT_JET_JUMP => {
            // beta3.5: Jet Jump: 24f base / 28f Eva+1 / 36f Eva+2!
            let f = match eva {
                2.. => 36.0,
                1 => 28.0,
                _ => 24.0,
            };
            (f, 18.0)
        }
        ACT_DASH_SLASH if from_back_avoid_lunge => {
            // Back Avoid -> Stick + X lunge slash gets 18/23/28f entry i-frames!
            let f = match eva {
                2.. => 28.0,
                1 => 23.0,
                _ => 18.0,
            };
            (f, 22.0)
        }
        ACT_HYPER_DASH_SLASH => {
            // Item 2: Standardized Spinning Combo i-frames (60fps) + post-iframe Hyper Armor:
            // - Linked Spinning Combo (`!Dash`): 28 / 32 / 36f (base / Eva+1 / Eva+2), then 0.8x Hyper Armor
            // - Dash Spinning Combo Lv0-1:       28 / 32 / 36f (base / Eva+1 / Eva+2), then 0.7x Hyper Armor
            // - Dash Spinning Combo Lv2+:        36 / 42 / 48f (base / Eva+1 / Eva+2), then 0.5x Hyper Armor
            let f = if matches!(spin_entry, SpinEntry::Dash) && dash_charge_stage >= 2 {
                match eva {
                    2.. => 48.0,
                    1 => 42.0,
                    _ => 36.0,
                }
            } else {
                match eva {
                    2.. => 36.0,
                    1 => 32.0,
                    _ => 28.0,
                }
            };
            (f, 72.0)
        }
        ACT_BACK_AVOID => {
            // Item 8: Back Avoid: 36f base / 40f Eva+1 / 44f Eva+2!
            let f = match eva {
                2.. => 44.0,
                1 => 40.0,
                _ => 36.0,
            };
            (f, 37.0)
        }
        ACT_GROUND_DASH_SLASH | ACT_AIR_DASH_SLASH => {
            let bonus = match eva {
                2.. => 20.0,
                1 => 10.0,
                _ => 0.0,
            };
            (18.0 + bonus, 22.0)
        }
        ACT_BURST_FALL_LOOP => {
            let bonus = match eva {
                2.. => 20.0,
                1 => 10.0,
                _ => 0.0,
            };
            (18.0 + bonus, 0.0)
        }
        ACT_FULL_ACCEL => return unsafe { movement::grant_evade_invulnerability(actor, 30.0) },
        ACT_SPINNING_BURST => return unsafe { movement::grant_body_push_ignore(actor, 145.0) },
        _ => return,
    };
    unsafe {
        let step = movement::DrawnEvade::Step;
        // Item 3 + Priority Item 11: Back Avoid, Ground Dash Slash & Spinning Combo MUST NOT set
        // `ground_evade_terrain` ledge-drop flags (prevents native ledge-jump interruption)!
        if matches!(
            id,
            ACT_AIR_DASH_SLASH
                | ACT_BURST_FALL_LOOP
                | ACT_BACK_AVOID
                | ACT_GROUND_DASH_SLASH
                | ACT_HYPER_DASH_SLASH
        ) {
            movement::record_airborne_evade(actor, step);
        } else {
            movement::record_drawn_evade(actor, step);
        }
        movement::grant_evade_invulnerability(actor, frames);
        if push > 0.0 {
            movement::grant_body_push_ignore(actor, push);
        }
    }
}

/// Scale a base motion value by `mult` (rounded, min 1).
fn scale_mv(base_mv: u16, mult: f32) -> u16 {
    ((f32::from(base_mv) * mult) + 0.5).max(1.0) as u16
}

/// Whether `id` sustains Super Armor continuously throughout the action (exact MHXR `super_armor_set(2)`).
fn sustains_super_armor(id: u8) -> bool {
    matches!(
        id,
        ACT_RISING_SLASH
            | ACT_JET_DASH_START
            | ACT_DRAW_JET_DASH
            | ACT_CHARGED_DASH_START
            | ACT_JET_DASH_LOOP
            | ACT_DASH_PIVOT
            | ACT_HYPER_DASH_SLASH
            | ACT_BURST_CHARGE
            | ACT_BURST_CHARGE_COMBO
            | ACT_FULL_BURST
            | ACT_DASH_FALL
            | ACT_AIR_DASH_SLASH
            | ACT_GROUND_DASH_SLASH
            | ACT_BURST_FALL_LOOP
            | ACT_BURST_FALL_LAND
            | ACT_FULL_ACCEL
            | ACT_SPINNING_BURST
    )
}

/// Select normal vs Full Accel extended hit shape (exact MHXR `we15_setAtk` `0x8d & 0x10` rule!).
fn shape_for_accel(actor: u32, normal: usize, accel: usize) -> usize {
    if gauge::is_full_accel(actor) {
        accel
    } else {
        normal
    }
}

/// One stick sample per spin. Use the motion playhead so hitstop and
/// duplicate dispatches cannot spend a second turn on the same frame.
#[derive(Clone, Copy)]
struct SpinTurn {
    start: f32,
    delta: i32,
    applied: i32,
}

impl SpinTurn {
    const IDLE: Self = Self {
        start: 0.,
        delta: 0,
        applied: 0,
    };

    fn sample(rel: Option<u16>, start: f32, limit: i32) -> Self {
        let rel = rel.unwrap_or(0);
        let delta = -(rel as i16 as i32);
        Self {
            start,
            delta: delta.clamp(-limit, limit),
            applied: 0,
        }
    }

    unsafe fn advance(&mut self, actor: u32, frame: f32) {
        let t = ((frame - self.start) / 6.).clamp(0., 1.);
        let total = (self.delta as f32 * (t * t * (3. - 2. * t))) as i32;
        if total != self.applied {
            unsafe { movement::turn(actor, (total - self.applied) as u16) };
            self.applied = total;
        }
    }

    unsafe fn update(&mut self, actor: u32, frame: f32) {
        unsafe { self.advance(actor, frame) };
        for at in [18., 38.] {
            if self.start < at && frame >= at {
                *self = Self::sample(
                    unsafe { movement::live_relative_stick_yaw(actor) },
                    at,
                    0x0aab,
                );
                unsafe { self.advance(actor, frame) };
            }
        }
    }
}

/// Schedule a smooth pre-swing gradual turn toward left stick over `duration_frames`,
/// clamped to `±max_turn_units` (or 360° when `max_turn_units >= 0x8000`).
unsafe fn begin_gradual_turn(
    actor: u32,
    max_turn_units: i32,
    duration_frames: f32,
    b: &mut BattleState,
) {
    b.gradual_turn_remaining = 0;
    b.gradual_turn_step = 0.0;
    b.gradual_turn_accum = 0.0;
    let Some(rel) = (unsafe { movement::attack_turn_yaw(actor) }) else {
        return;
    };
    let delta = -(rel as i16 as i32);
    let total = delta.clamp(-max_turn_units, max_turn_units);
    if total == 0 || duration_frames <= 1.0 {
        let next = unsafe { movement::yaw(actor) }.wrapping_add(total as u16);
        unsafe { movement::set_facing(actor, next) };
        return;
    }
    b.gradual_turn_remaining = total;
    b.gradual_turn_step = (total as f32) / duration_frames;
    b.gradual_turn_accum = 0.0;
}

/// Advance any active pre-swing gradual turn (X3 `45° / 0.5s`, A2 `90° / 0.35s`) smoothly!
unsafe fn tick_gradual_turn(actor: u32, raw_dt: f32, b: &mut BattleState) {
    if b.gradual_turn_remaining == 0 || raw_dt <= 0.0 {
        return;
    }
    b.gradual_turn_accum += b.gradual_turn_step * raw_dt;
    let whole = b.gradual_turn_accum as i32;
    if whole == 0 {
        return;
    }
    b.gradual_turn_accum -= whole as f32;
    let step = if b.gradual_turn_remaining > 0 {
        whole.min(b.gradual_turn_remaining)
    } else {
        whole.max(b.gradual_turn_remaining)
    };
    b.gradual_turn_remaining -= step;
    let next = unsafe { movement::yaw(actor) }.wrapping_add(step as u16);
    unsafe { movement::set_facing(actor, next) };
}

/// Enforce the hunter's base animation speed (`actor + 5296`) AND live motion layer play rate (`actor + 1292`
/// whenever not frozen in hitstop!), keeping `b.current_rate` synchronized so `0.80x`/`1.20x`/`1.25x`/`1.42x`/`2.0x`
/// ALL visibly and physically apply from frame 0!
unsafe fn apply_motion_rate(actor: u32, rate: f32, b: &mut BattleState) {
    b.current_rate = rate;
    unsafe {
        action::set_motion_rate(actor, rate);
        action::set_running_layer_rate(actor, rate, 0.05);
    }
}

// Allow a longer transition as the axe starts to turn back during recovery.
fn chain_blend(frame: f32, start: f32) -> f32 {
    4.0 + (frame - start).clamp(0.0, 8.0) * 0.5
}

/// Enter a custom action with an optional custom blend.
unsafe fn enter_next(actor: u32, id: u8, blend_override: f32, b: &mut BattleState) -> bool {
    b.next_blend = blend_override;
    b.cursor.clear_branch();
    // Publish upcoming action flags lock-free BEFORE `action::enter` triggers GU's synchronous
    // multiplayer `pack_action` serializer!
    let snap_actor = if b.actor != 0 { b.actor } else { actor };
    let slot = snap_slot_for(snap_actor);
    SNAP_ACTOR[slot].store(snap_actor, Ordering::Relaxed);
    SNAP_ACTIVE_ID[slot].store(id, Ordering::Relaxed);
    SNAP_COMBO3_LEFT[slot].store(id == ACT_COMBO_3 && b.next_combo3_left_hand, Ordering::Relaxed);
    SNAP_AIR_DASH_LANDED[slot].store(false, Ordering::Relaxed);
    SNAP_HATCH[slot].store(initial_hatch_slot(id), Ordering::Relaxed);
    SNAP_CHARGED_DASH[slot].store(
        id == ACT_CHARGED_DASH_START || (id == ACT_JET_DASH_LOOP && b.charged_dash),
        Ordering::Relaxed,
    );
    SNAP_CHARGE_LEVEL[slot].store(
        if id == ACT_FULL_BURST {
            b.next_charge_release_level
        } else {
            3
        },
        Ordering::Relaxed,
    );
    let entered = unsafe { action::enter(actor, id) };
    if entered {
        // Item 18: Keep slot 1 dorsal burner alive across charged attack release & dash charge carry!
        if b.next_charge_vfx_tier != 0 || b.preserve_dash_charge {
            unsafe { fx::stop_for_keep_slot1(actor) };
        } else {
            unsafe { fx::stop_for(actor) };
        }
    }
    entered
}

/// Helper to schedule and enter Burst Charge with exact speed, MV, auto-release, and neutral-XA tags!
#[allow(clippy::too_many_arguments)]
unsafe fn enter_charge(
    actor: u32,
    use_combo_clip: bool,
    charge_speed: f32,
    mv_mult: f32,
    auto_release: bool,
    from_neutral_xa: bool,
    blend: f32,
    b: &mut BattleState,
) -> bool {
    b.next_charge_speed = charge_speed;
    b.next_charge_mv_mult = mv_mult;
    b.next_charge_auto_release = auto_release;
    b.next_charge_from_neutral_xa = from_neutral_xa;
    let id = if use_combo_clip {
        ACT_BURST_CHARGE_COMBO
    } else {
        ACT_BURST_CHARGE
    };
    unsafe { enter_next(actor, id, blend, b) }
}

// Jet jumps and GU ledge drops share the same attacks and fuel rules.
// Item 24: Inherited Dash Air Charge persists across ALL mid-air attacks until landing
// with 1.00 / 1.05 / 1.15 / 1.25x MV, royal-blue VFX, and carried dorsal charge flame (Item 18)!
unsafe fn enter_air_attack(actor: u32, id: u8, b: &mut BattleState) -> bool {
    let cost = match id {
        ACT_DASH_FALL => 0.0,
        ACT_BURST_FALL_LOOP => 25.0,
        ACT_AIR_DASH_SLASH => 10.0,
        _ => return false,
    };
    if !unsafe { spend_attack(actor, cost, b) } {
        return false;
    }
    let stage = if b.dash_charge_active {
        let s = b.dash_charge_stage;
        b.dash_charge_active = false;
        b.dash_charge_opened = false;
        s
    } else {
        b.air_charge_stage
    };
    if stage >= 1 {
        // Edition 2: Air Charge MV multipliers 1.0 / 1.10 / 1.25 / 1.40x (persists across ALL air attacks until landing!)
        let mult = match stage {
            1 => 1.10,
            2 => 1.25,
            3.. => 1.40,
            _ => 1.00,
        };
        b.next_mv_mult = mult;
        b.next_blue_fx = true;
        b.next_dash_charge_release_stage = stage;
        b.next_air_charge_stage = stage;
        b.next_charge_vfx_tier = if stage >= 2 { 2 } else { 1 };
    }
    if b.charged_dash_bonus > 0 {
        b.next_charged_dash_bonus = b.charged_dash_bonus;
    }
    unsafe { enter_next(actor, id, 4.0, b) }
}

/// A ground cancel uses the same window for both dash attacks. Neutral
/// and active jet dashes enter the full-distance spin separately.
unsafe fn chain_dash(actor: u32, attack: DashAttack, b: &mut BattleState) -> bool {
    match attack {
        DashAttack::Slash if b.cursor.id != ACT_GROUND_DASH_SLASH => unsafe {
            spend_attack(actor, 10.0, b) && enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b)
        },
        DashAttack::Spin if b.cursor.id != ACT_HYPER_DASH_SLASH => unsafe {
            let entry = if action::current(actor) == (1, 6) {
                SpinEntry::Roll
            } else {
                SpinEntry::Chain
            };
            enter_spin(actor, entry, b)
        },
        _ => false,
    }
}

#[derive(Clone, Copy)]
enum SpinEntry {
    Neutral,
    Dash,
    Roll,
    Chain,
}

impl SpinEntry {
    unsafe fn spin_opening(self, actor: u32) -> SpinTurn {
        let limit = match self {
            Self::Neutral => 0x8000, // shortest path to any heading
            Self::Dash => 0x2aab,    // 60 degrees
            Self::Roll => 0x4000,    // 90 degrees
            Self::Chain => {
                return SpinTurn::sample(unsafe { movement::attack_turn_yaw(actor) }, 0., 0x2000);
            }
        };
        SpinTurn::sample(
            unsafe { movement::live_relative_stick_yaw(actor) },
            0.,
            limit,
        )
    }
}

unsafe fn enter_spin(actor: u32, entry: SpinEntry, b: &mut BattleState) -> bool {
    if !unsafe { spend_attack(actor, 25.0, b) } {
        return false;
    }
    // Priority Item 6: Spinning Combo entered from OUTSIDE Normal/Charged Dash has 0.5x travel AND 0.8x MV!
    if !matches!(entry, SpinEntry::Dash) {
        b.next_mv_mult *= 0.80;
    }
    b.next_spin_entry = entry;
    let blend = if matches!(entry, SpinEntry::Neutral | SpinEntry::Dash) {
        4.0
    } else {
        6.0
    };
    unsafe { enter_next(actor, ACT_HYPER_DASH_SLASH, blend, b) }
}

/// Release the private action only after GU accepts the roll or moving sheathe.
unsafe fn leave_for_ground_action(actor: u32, b: &mut BattleState) {
    unsafe {
        fx::stop_for(actor);
        set_hatch(actor, HATCH_CLOSED, b);
    }
    b.cursor = ActionCursor::EMPTY;
    b.roll_buf = BufferedInput::None;
    b.r_tap_armed = false;
    b.dash_charge_active = false;
    b.dash_charge_opened = false;
}

/// Enter GU native directional drawn roll (`1011`/`1012`/`1013`) if player has evade stamina.
unsafe fn try_roll_cancel(actor: u32, b: &mut BattleState) -> bool {
    if !unsafe { movement::has_evade_stamina(actor, 25.0) } {
        return false;
    }
    let rel_yaw = unsafe { movement::attack_turn_yaw(actor) }.unwrap_or(0);
    if unsafe { motion::ROLL.enter(actor, rel_yaw) } {
        unsafe { leave_for_ground_action(actor, b) };
        return true;
    }
    false
}

/// Update continuous button-hold durations for X-chain 1.2x charge, A-chain 1.2x auto-chain/A1 hold,
/// and Special Charge (`L2 + R2` ONLY, Item 5!).
fn update_hold_timers(pad: &RawPad, raw_dt: f32, b: &mut BattleState) {
    use PadButton::*;
    let face_any = pad.held(X) || pad.held(A) || pad.held(B) || pad.held(Y);
    if pad.held(Zl) && pad.held(Zr) && !face_any {
        b.special_charge_hold_frames = (b.special_charge_hold_frames + raw_dt).min(120.0);
    } else {
        b.special_charge_hold_frames = 0.0;
        if !pad.held(Zl) || !pad.held(Zr) {
            b.special_charge_rearm_lock = false;
        }
    }
    if pad.held(Zl) || pad.held(R) {
        b.x_hold_frames = 0.0;
        b.a_hold_frames = 0.0;
        b.xa_hold_frames = 0.0;
        return;
    }
    if pad.held(X) && !pad.held(A) {
        b.x_hold_frames = (b.x_hold_frames + raw_dt).min(120.0);
    } else {
        b.x_hold_frames = 0.0;
    }
    if pad.held(A) && !pad.held(X) {
        b.a_hold_frames = (b.a_hold_frames + raw_dt).min(120.0);
    } else {
        b.a_hold_frames = 0.0;
    }
    if pad.held(X) && pad.held(A) {
        b.xa_hold_frames = (b.xa_hold_frames + raw_dt).min(120.0);
    } else {
        b.xa_hold_frames = 0.0;
    }
}

/// Capture new button edges & double-tap stick flicks into our preceding input buffer.
/// - Global Swap: `R + A` = `Buf::BackAvoid`, `R + B` = `Buf::JetJump`!
/// - `Select` (Full Accel) is NEVER buffered inside attacks (cannot cancel recovery!).
fn latch_input(pad: &RawPad, dt: f32, stick_double_tapped: bool, b: &mut BattleState) {
    use BufferedInput as Buf;
    use PadButton::*;

    b.cursor.buf_ttl = (b.cursor.buf_ttl - dt).max(0.0);
    if b.cursor.buf_ttl == 0.0 {
        b.cursor.buf_cmd = Buf::None;
    }

    // While `ZL` (`L2`) is held (Hunter Art chord `ZL + Y/X/A`), never buffer face-button attacks!
    if pad.held(Zl) {
        return;
    }

    let r = pad.held(R);
    let r_p = pad.pressed(R);
    let r_any = r || r_p;
    let x = pad.pressed(X);
    let a = pad.pressed(A);
    let b_btn = pad.pressed(B);
    let xa = (pad.held(X) && a) || (pad.held(A) && x);

    let next = if pad.spin_pressed() && ground_commands(b.cursor.id, b.sub_phase) {
        Some(Buf::Dash(DashAttack::Spin))
    } else if (r_any && a) || (pad.held(A) && r_p) {
        Some(Buf::BackAvoid)
    } else if (r_any && b_btn) || (pad.held(B) && r_p) {
        Some(Buf::JetJump)
    } else if pad.dash_slash_pressed() {
        Some(Buf::Dash(DashAttack::Slash))
    } else if stick_double_tapped {
        if r {
            Some(Buf::JetDashCharged)
        } else {
            Some(Buf::JetDashNormal)
        }
    } else if xa && !r_any {
        Some(Buf::XA)
    } else if a && !r_any {
        Some(Buf::A)
    } else if x && !r_any {
        Some(Buf::X)
    } else if b_btn && !r_any {
        Some(Buf::Roll)
    } else {
        None
    };

    if let Some(cmd) = next {
        b.cursor.buf_cmd = cmd;
        b.cursor.buf_ttl = BUFFER_TTL;
    }
}

/// Shared automatic Dash Charge progression helper (used during Jet Jump inheritance,
/// ledge climb continuation, and climb-resumed Dash Start!).
/// Strictly follows unified Stage 0-1 Orange / Stage 2-3 Blue flame rules!
unsafe fn advance_auto_dash_charge(actor: u32, raw_dt: f32, b: &mut BattleState) {
    if !b.dash_charge_opened {
        b.dash_charge_opened = true;
        unsafe {
            set_hatch(actor, HATCH_OPENING, b);
            let flame = if b.dash_charge_stage >= 2 {
                Fx::BurnerFullAccel
            } else {
                Fx::BurnerNormal
            };
            let _ = fx::start_loop(actor, flame, 1);
        }
    } else {
        b.hatch_slot = HATCH_STATIC_OPEN;
    }
    let focus_on = matches!(
        unsafe { action::ChargeSkill::equipped(actor) },
        action::ChargeSkill::Focus
    );
    let drained = gauge::tick_dash_charge(raw_dt, focus_on, b.dash_charge_fuel_spent);
    b.dash_charge_fuel_spent += drained;
    let next_stage = if b.dash_charge_fuel_spent >= 14.95 {
        3
    } else if b.dash_charge_fuel_spent >= 9.95 {
        2
    } else if b.dash_charge_fuel_spent >= 4.95 {
        1
    } else {
        0
    };
    if next_stage > b.dash_charge_stage {
        b.dash_charge_stage = next_stage;
        unsafe {
            let cue = match next_stage {
                1 => 8,
                2 => 9,
                _ => 10,
            };
            media::play_common_se(actor, cue);
            let flash = if next_stage >= 3 {
                Fx::ChargeFullFlash
            } else {
                Fx::ChargeStageFlash
            };
            let _ = fx::start_loop(actor, flash, 2);
            if next_stage >= 2 {
                let _ = fx::start_loop(actor, Fx::BurnerFullAccel, 1);
            }
        }
    }
}

/// Initialize a newly entered custom action on its first start tick.
unsafe fn start_custom(actor: u32, id: u8, pad: &RawPad, b: &mut BattleState) {
    let blend_override = b.next_blend;
    let action_speed = b.next_action_speed;
    let charge_speed = b.next_charge_speed;
    let charge_mv = b.next_charge_mv_mult;
    let charge_auto = b.next_charge_auto_release;
    let charge_neutral_xa = b.next_charge_from_neutral_xa;
    let mv_mult = b.next_mv_mult;
    let combo3_left = b.next_combo3_left_hand;
    let from_neutral = b.next_from_neutral;
    let draw_lunge = b.next_draw_lunge;
    let draw_r_held = b.next_draw_r_was_held;
    let free_360 = b.next_free_360_turn;
    let spin_entry = b.next_spin_entry;
    let release_lvl = b.next_charge_release_level;
    let pivot_charged = b.next_pivot_charged;
    let cd_bonus = b.next_charged_dash_bonus;
    let blue_fx = b.next_blue_fx;
    let draw_charged = b.next_draw_charged_dash;
    let ledge_mode = b.next_ledge_jump_mode;
    let climb_pivot_30 = b.next_climb_pivot_30deg;
    let dc_release_stage = b.next_dash_charge_release_stage;
    let combo3_start_override = b.next_combo3_start_override;
    let from_ba_lunge = b.next_from_back_avoid_lunge;
    let ukemi_short = b.next_ukemi_short_back_avoid;
    let charge_vfx_tier = b.next_charge_vfx_tier;
    let init_air_vy = b.next_init_air_vy;
    let bf_dash_buf = b.next_burst_fall_dash_buf;
    let air_charge_stage = b.next_air_charge_stage;
    let keep_dc = b.preserve_dash_charge
        && matches!(
            id,
            ACT_DASH_PIVOT
                | ACT_JET_DASH_LOOP
                | ACT_JET_JUMP
                | ACT_JET_DASH_START
                | ACT_CHARGED_DASH_START
        );

    b.next_blend = 0.0;
    b.next_action_speed = 1.0;
    b.next_charge_speed = 1.0;
    b.next_charge_mv_mult = 1.0;
    b.next_charge_auto_release = false;
    b.next_charge_from_neutral_xa = false;
    b.next_mv_mult = 1.0;
    b.next_combo3_left_hand = false;
    b.next_from_neutral = false;
    b.next_draw_lunge = false;
    b.next_draw_r_was_held = false;
    b.next_free_360_turn = false;
    b.next_spin_entry = SpinEntry::Neutral;
    b.next_charge_release_level = 3;
    b.next_pivot_charged = false;
    b.next_charged_dash_bonus = 0;
    b.next_blue_fx = false;
    b.next_draw_charged_dash = false;
    b.next_ledge_jump_mode = 0;
    b.next_climb_pivot_30deg = false;
    b.next_dash_charge_release_stage = 0;
    b.next_combo3_start_override = 0.0;
    b.next_from_back_avoid_lunge = false;
    b.next_ukemi_short_back_avoid = false;
    b.next_charge_vfx_tier = 0;
    b.next_init_air_vy = 0.0;
    b.next_burst_fall_dash_buf = 0;
    b.next_air_charge_stage = 0;
    b.preserve_dash_charge = false;

    b.resume_dash = false;
    b.actor = actor;
    b.cursor = ActionCursor::begin(id);
    b.combo3_left_hand = id == ACT_COMBO_3 && combo3_left;
    b.entered_from_neutral = from_neutral;
    b.entered_as_draw_lunge = id == ACT_DASH_SLASH && draw_lunge;
    b.draw_r_was_held = matches!(id, ACT_DRAW_SLASH | ACT_DASH_SLASH) && draw_r_held;
    b.free_360_turn = free_360;
    b.charge_release_level = if id == ACT_FULL_BURST { release_lvl } else { 3 };
    let slot = snap_slot_for(actor);
    SNAP_CHARGE_LEVEL[slot].store(b.charge_release_level, Ordering::Relaxed);
    b.pivot_charged = id == ACT_DASH_PIVOT && pivot_charged;
    b.pivot_dc_queued = 0;
    b.climb_pivot_30deg = id == ACT_DASH_PIVOT && climb_pivot_30;
    b.charged_dash_bonus = cd_bonus;
    b.blue_fx = blue_fx;
    b.draw_charged_dash = id == ACT_DRAW_JET_DASH && draw_charged;
    b.ledge_jump_mode = if id == ACT_JET_JUMP { ledge_mode } else { 0 };
    b.ledge_land_resume = 0;
    b.dash_charge_release_stage = dc_release_stage;
    b.charge_vfx_tier = charge_vfx_tier;
    b.charge_vfx_stopped = false;
    b.burst_fall_dash_buf = if id == ACT_BURST_FALL_LAND {
        bf_dash_buf
    } else {
        0
    };
    b.air_charge_stage = if matches!(
        id,
        ACT_DASH_FALL | ACT_AIR_DASH_SLASH | ACT_BURST_FALL_LOOP | ACT_BURST_FALL_LAND
    ) {
        air_charge_stage
    } else {
        0
    };
    b.dash_fall_mount_val = if id == ACT_DASH_FALL {
        match b.air_charge_stage {
            1 => 60,
            2 => 75,
            3.. => 90,
            _ => 45,
        }
    } else {
        45
    };
    b.spin_grounded = true;
    SNAP_DASH_CHARGE_STAGE[slot].store(dc_release_stage, Ordering::Relaxed);
    // Item 2: Spinning Combo post-iframe Hyper Armor snapshot (Linked 0.8x @28f, Dash Lv0-1 0.7x @28f, Dash Lv2+ 0.5x @36f)!
    if id == ACT_HYPER_DASH_SLASH {
        let (armor_num, armor_start) = if !matches!(spin_entry, SpinEntry::Dash) {
            (8u8, 28u8)
        } else if dc_release_stage >= 2 {
            (5u8, 36u8)
        } else {
            (7u8, 28u8)
        };
        SNAP_SPIN_ARMOR_NUM[slot].store(armor_num, Ordering::Relaxed);
        SNAP_SPIN_ARMOR_START[slot].store(armor_start, Ordering::Relaxed);
    } else {
        SNAP_SPIN_ARMOR_NUM[slot].store(0, Ordering::Relaxed);
        SNAP_SPIN_ARMOR_START[slot].store(28, Ordering::Relaxed);
    }
    SNAP_LEDGE_JUMP[slot].store(b.ledge_jump_mode, Ordering::Relaxed);
    b.from_back_avoid_lunge = id == ACT_DASH_SLASH && from_ba_lunge;
    b.ukemi_short_back_avoid = id == ACT_BACK_AVOID && ukemi_short;
    if !keep_dc {
        b.dash_charge_active = false;
        b.dash_charge_opened = false;
        b.dash_charge_timer = 0.0;
        b.dash_charge_fuel_spent = 0.0;
        b.dash_charge_stage = 0;
    }
    b.special_charge_accel_depleted = false;
    b.special_charge_reverse_y = false;
    b.special_charge_y_drained = false;
    b.a2_x3_queued = false;
    b.a1_back_avoid_queued = false;
    // Priority Item 4: ALL non-dash Spinning Combos (Linked Spinning Combo) get 0.5x travel distance & speed!
    b.hyper_half_dist = id == ACT_HYPER_DASH_SLASH && !matches!(spin_entry, SpinEntry::Dash);
    b.prev_pos = unsafe { Character::from_raw(actor).expect("live hunter").position() };
    b.gradual_turn_remaining = 0;
    b.gradual_turn_step = 0.0;
    b.gradual_turn_accum = 0.0;
    b.pivot_phase1_turned = 0;
    b.pivot_phase2_done = false;
    b.sub_phase = 0;
    b.phase_timer = 0.0;
    b.fx_mask = 0;
    b.wake_active = 0;
    b.loop_fx_timer = 0.0;
    // Item 18: Keep dorsal charge flame (slot 1) intact when carrying Dash Charge OR releasing a Charged Attack!
    if keep_dc || b.charge_vfx_tier != 0 {
        unsafe { fx::stop_for_keep_slot1(actor) };
    } else {
        unsafe { fx::stop_for(actor) };
    }
    b.dash_stick_idle_frames = 0.0;
    b.r_released_since_entry = !pad.held(PadButton::R);
    b.r_tap_armed = false;
    b.r_dash_tap_timer = 0.0;
    b.r_consumed = false;
    b.air_lockout_timer = 0.0;
    b.roll_buf = BufferedInput::None;
    b.charge_r_hold_frames = 0.0;
    b.charge_hatch_opened = false;
    b.charge_stage = 0;
    b.charge_full_ready = false;
    b.charge_loop_timer = 0.0;
    b.charge_convert_spinning = false;
    let init_hatch = if keep_dc && b.dash_charge_opened {
        HATCH_STATIC_OPEN
    } else {
        initial_hatch_slot(id)
    };
    if id == ACT_BACK_AVOID {
        // beta3.6 Item 1: Open hatch silently at f0 and play `SE_HATCH_OPEN` cleanly at `f = 2.0`
        // so it NEVER collides on the same tick with `cue 1` (`acaxe_com_bom_land`) on `COMMON_SE`!
        b.hatch_slot = HATCH_OPENING;
        SNAP_HATCH[slot].store(HATCH_OPENING, Ordering::Relaxed);
    } else {
        unsafe { set_hatch(actor, init_hatch, b) };
    }
    b.action_speed_mult = action_speed;
    b.mv_mult = mv_mult;
    if id == ACT_CHARGED_DASH_START
        || (id == ACT_DASH_PIVOT && b.pivot_charged)
        || (id == ACT_DRAW_JET_DASH && b.draw_charged_dash)
    {
        b.charged_dash = true;
    } else if matches!(id, ACT_JET_DASH_START | ACT_DRAW_JET_DASH | ACT_DASH_PIVOT) {
        b.charged_dash = false;
    } else if id != ACT_JET_DASH_LOOP {
        b.charged_dash = false;
    }
    if jet_run(id) {
        // Priority Item 3: Clear double-tap stick buffer on Dash entry so old directions NEVER repeat!
        b.flick.reset();
    }
    if matches!(id, ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO) {
        // Item 5: Focus (`集中`) gives 1.2x ONLY during charging (`sub_phase == 1`) on Normal Charge &
        // Charged-Dash Auto-Charge — NEVER on startup (`sub_phase == 0`) and NEVER on Special Charge!
        b.charge_speed_mult = charge_speed;
        b.charge_focus_mult = if charge_neutral_xa {
            1.0
        } else {
            unsafe { focus_charge_mult(actor) }
        };
        b.charge_mv_mult = charge_mv;
        b.charge_auto_release = charge_auto;
        b.charge_from_neutral_xa = charge_neutral_xa;
        b.charge_carried_dash_bonus = cd_bonus;
    } else {
        b.charge_speed_mult = 1.0;
        b.charge_focus_mult = 1.0;
        b.charge_mv_mult = 1.0;
        b.charge_auto_release = false;
        b.charge_from_neutral_xa = false;
        b.charge_carried_dash_bonus = 0;
    }
    if id != ACT_DASH_SLASH {
        b.auto_charge_from_charged_dash = false;
    }
    let (hit_fuel, hit_accel) = hit_profile_for(id, b.dash_charge_release_stage);
    gauge::set_hit_profile(hit_fuel, hit_accel);
    gauge::set_charge_primed_spin(false);
    sync_local_snap(b);

    if matches!(
        id,
        ACT_DRAW_SLASH | ACT_DRAW_BURST | ACT_DRAW_JET_DASH | ACT_CHARGED_DASH_START
    ) || b.entered_as_draw_lunge
    {
        unsafe { action::set_weapon_drawn(actor, true) };
    }

    unsafe { start_movement(actor, id) };
    if jet_run(id) {
        unsafe { movement::bind_drawn_ground(actor) };
    }
    if crate::party::is_local_player(actor) {
        if id == ACT_BACK_AVOID {
            let pos_y = unsafe {
                Character::from_raw(actor)
                    .map_or(0.0, |c| c.position()[1])
            };
            BACK_AVOID_CAM.with(|c| {
                *c = BackAvoidCamera {
                    actor,
                    active: true,
                    airborne: true,
                    ref_captured: false,
                    floor_y: pos_y,
                    target_h_ref: 0.0,
                };
            });
        } else {
            BACK_AVOID_CAM.with(|c| {
                if c.actor == actor {
                    c.airborne = false;
                }
            });
        }
    }
    b.air_vel_y = if id == ACT_DASH_FALL { init_air_vy } else { 0.0 };
    b.back_avoid_lift_applied = 0.0;

    match id {
        ACT_BURST_CHARGE
        | ACT_BURST_CHARGE_COMBO
        | ACT_JET_DASH_LOOP
        | ACT_JET_DASH_BRAKE
        | ACT_DASH_PIVOT => {}
        ACT_DASH_SLASH if b.from_back_avoid_lunge => {
            // Priority Item 20: Back Avoid -> Stick + X lunge slash max angle strictly 60° (`0x2AAB`)!
            unsafe { snap_turn_clamped(actor, 0x2AAB) };
        }
        ACT_DASH_SLASH if !b.entered_as_draw_lunge => {
            if !b.auto_charge_from_charged_dash {
                unsafe { begin_gradual_turn(actor, 0x2aab, 6.0, b) };
            }
        }
        ACT_JET_JUMP if b.ledge_jump_mode != 0 => {
            // Priority Item 11: Ledge drop-off Jet Jump faces live left-stick camera direction immediately!
            if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
                unsafe { movement::turn(actor, rel.wrapping_neg()) };
            }
        }
        // Priority Items 3 & 17: Dash startups have NO angle limit (360°) with a smooth 0.2s (12f)
        // camera-relative buffered turn toward the LATEST left-stick direction!
        ACT_JET_DASH_START | ACT_DRAW_JET_DASH | ACT_CHARGED_DASH_START => {
            let saved = b.dash_target_yaw.take();
            unsafe { begin_gradual_turn_camera(actor, saved, 0x8000, 12.0, b) };
        }
        // 1421 already retreats along local -Z. Aim the counter on every entry.
        ACT_BACK_AVOID
        | ACT_DASH_SLASH
        | ACT_AIR_DASH_SLASH
        | ACT_GROUND_DASH_SLASH
        | ACT_DRAW_SLASH
        | ACT_DRAW_BURST => {
            if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
                unsafe { movement::turn(actor, rel.wrapping_neg()) };
            }
        }
        ACT_FULL_BURST | ACT_SPINNING_BURST => {
            unsafe { snap_turn_clamped(actor, 0x2AAB) };
        }
        ACT_HYPER_DASH_SLASH => b.spin_turn = unsafe { spin_entry.spin_opening(actor) },
        ACT_COMBO_2_FROM_BURST => {} // Keep the planted pivot in the authored facing.
        ACT_COMBO_2 | ACT_COMBO_2_FROM_DASH => {
            if b.free_360_turn {
                // Roll -> X2 has 360° range WITH smooth 0.2s (`12f`) pre-swing turn cushion!
                unsafe { begin_gradual_turn(actor, 0x8000, 12.0, b) };
            } else {
                // Max 45° (`0x2000`) for any action chaining into X2!
                unsafe { snap_turn_clamped(actor, 0x2000) };
            }
        }
        ACT_COMBO_3 | ACT_LATE_SLAM => {
            // Max 45° (`0x2000`) smoothly transitioning over ~0.25s (`15f`) before swing!
            unsafe { begin_gradual_turn(actor, 0x2000, 15.0, b) };
        }
        ACT_RISING_SLASH => {
            // Max 90° (`0x4000`, or 360° from Roll!) smoothly transitioning over ~0.35s (`21f`)!
            let limit = if b.free_360_turn { 0x8000 } else { 0x4000 };
            unsafe { begin_gradual_turn(actor, limit, 21.0, b) };
        }
        ACT_COMBO_1 => {
            unsafe { snap_turn_clamped(actor, 0x1800) };
        }
        _ => {
            unsafe { snap_turn_clamped(actor, 0x1800) };
        }
    }

    // Set the rate before and after starting the clip.
    // Item 5 & 14: Full Accel speed tiers (`1.02 / 1.05 / 1.10x`) apply to ALL actions including Normal
    // Charge & Charged-Dash Auto-Charge startup, EXCEPT Special Charge startup (`b.charge_from_neutral_xa`)!
    // Focus (`b.charge_focus_mult`) is NOT applied during startup (`sub_phase == 0`); only in `sub_phase == 1`!
    let base_rate = match id {
        ACT_JET_DASH_LOOP => dash_rate(b.charged_dash),
        ACT_DASH_PIVOT if b.pivot_charged => 1.10,
        ACT_JET_JUMP if b.ledge_jump_mode == 1 => 1.10,
        ACT_JET_JUMP if b.ledge_jump_mode == 2 => 1.20,
        ACT_BURST_FALL_LOOP => 1.45,
        ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO => b.charge_speed_mult,
        ACT_COMBO_3 | ACT_RISING_SLASH => b.action_speed_mult,
        _ => 1.0,
    };
    let final_rate =
        if matches!(id, ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO) && b.charge_from_neutral_xa {
            base_rate
        } else {
            base_rate * gauge::speed_rate()
        };
    unsafe { apply_motion_rate(actor, final_rate, b) };

    let (clip, start_frame, default_blend) = if id == ACT_DASH_PIVOT && b.pivot_charged {
        // Priority Item 17: Charged Pivot uses Charged Dash startup (`1028`) for Phase 1 (`0..0.35s`) -> `1412` blast!
        (1028, 0.0, 4.0)
    } else if id == ACT_COMBO_3 && combo3_start_override > 0.0 {
        // beta3.5 `*2`: Special Charge `X` interrupt plays X3 (`1403`) starting at `0.4s` (`24.0f`)!
        (1403, combo3_start_override, 6.0)
    } else {
        initial_clip_start_blend(id, b.combo3_left_hand)
    };
    let blend = if blend_override > 0.0 {
        blend_override
    } else {
        default_blend
    };
    if unsafe { b.cursor.play(actor, clip, start_frame, blend) }.is_none() {
        unsafe { action::abort_weapon_motion(actor) };
        return;
    }
    unsafe { apply_motion_rate(actor, final_rate, b) };
    match id {
        ACT_COMBO_1
        | ACT_COMBO_2
        | ACT_COMBO_2_FROM_DASH
        | ACT_COMBO_2_FROM_BURST
        | ACT_DRAW_SLASH
        | ACT_BURST_COMBO
        | ACT_DRAW_BURST
        | ACT_DASH_SLASH => unsafe {
            hunter::grant_super_armor(actor, 70.0);
        },
        ACT_COMBO_3 | ACT_LATE_SLAM => unsafe {
            hunter::grant_super_armor(actor, 95.0);
        },
        ACT_JET_JUMP => unsafe {
            hunter::grant_super_armor(actor, 32.0);
        },
        _ if sustains_super_armor(id) => unsafe {
            hunter::grant_super_armor(actor, 16.0);
        },
        _ => {}
    }

    let full_accel = gauge::is_full_accel(actor);
    unsafe {
        grant_entry_protection(
            actor,
            id,
            b.pivot_charged,
            b.from_back_avoid_lunge,
            spin_entry,
            b.dash_charge_release_stage,
        );
    }
    match id {
        ACT_COMBO_1 => unsafe {
            fx::emit(actor, Fx::SlashX1);
        },
        ACT_COMBO_2 => unsafe {
            fx::emit(actor, Fx::SlashX2);
        },
        ACT_COMBO_3 => unsafe {
            let route = if combo3_start_override > 0.0 {
                Fx::LateSlashX3
            } else {
                combo3_fx(b.combo3_left_hand)
            };
            fx::emit(actor, route);
        },
        ACT_LATE_SLAM => unsafe {
            fx::emit(actor, Fx::SlashX3);
        },
        ACT_BURST_COMBO => unsafe {
            fx::emit(
                actor,
                if full_accel {
                    Fx::BurstA1FullAccel
                } else {
                    Fx::BurstA1Normal
                },
            );
        },
        ACT_RISING_SLASH => unsafe {
            fx::emit(
                actor,
                if b.blue_fx {
                    Fx::RisingA2Blue
                } else {
                    Fx::RisingA2
                },
            );
        },
        ACT_JET_DASH_START => unsafe {
            media::play_common_se(actor, 0);
            fx::emit(actor, Fx::JetDashStart);
            if keep_dc && b.dash_charge_opened {
                let flame = if b.dash_charge_stage >= 2 {
                    Fx::BurnerFullAccel
                } else {
                    Fx::BurnerNormal
                };
                let _ = fx::start_loop(actor, flame, 1);
            }
        },
        ACT_CHARGED_DASH_START => unsafe {
            // beta3.10 Plan A: Blast SFX fires via native `cue 0` (`f = 28`, 0.47s) + `cue 6` (`f = 30`, 0.50s)
            // inside `tick_custom`, locked dead-on `1028`'s visual ignition & launch!
            fx::emit(actor, Fx::ChargedDashStart);
            if keep_dc && b.dash_charge_opened {
                let flame = if b.dash_charge_stage >= 2 {
                    Fx::BurnerFullAccel
                } else {
                    Fx::BurnerNormal
                };
                let _ = fx::start_loop(actor, flame, 1);
            }
        },
        ACT_DRAW_JET_DASH => unsafe {
            if !b.draw_charged_dash {
                media::play_common_se(actor, 0);
            }
            if b.draw_charged_dash {
                fx::emit(actor, Fx::ChargedDashStart);
            } else {
                fx::emit(actor, Fx::DrawJetDash);
            }
        },
        ACT_DASH_PIVOT => unsafe {
            if !b.pivot_charged {
                media::play_common_se(actor, 0);
                fx::emit(actor, Fx::DashPivot);
            }
            if keep_dc && b.dash_charge_opened {
                // beta3.5 `*3`: Unified charge flame color strictly follows charge stage (NEVER overridden by Full Accel!).
                let flame = if b.dash_charge_stage >= 2 {
                    Fx::BurnerFullAccel
                } else {
                    Fx::BurnerNormal
                };
                let _ = fx::start_loop(actor, flame, 1);
            }
        },
        ACT_JET_DASH_LOOP => unsafe {
            b.wake_active =
                fx::wake(actor, crate::party::slot_of(actor), 0, dash_wake_mask(b.charged_dash));
            if keep_dc && b.dash_charge_opened {
                let flame = if b.dash_charge_stage >= 2 {
                    Fx::BurnerFullAccel
                } else {
                    Fx::BurnerNormal
                };
                let _ = fx::start_loop(actor, flame, 1);
            }
        },
        ACT_DASH_SLASH => unsafe {
            fx::emit(actor, Fx::DashSlash);
        },
        ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO => {
            // ZERO jet sound & ZERO hatch/flame VFX at f0!
        }
        ACT_FULL_BURST => unsafe {
            // Restored reference good-VFX build: single native FullBurstNormal (Lv0-2) / FullBurstFullAccel (Lv3)!
            let route = if b.charge_release_level >= 3 {
                Fx::FullBurstFullAccel
            } else {
                Fx::FullBurstNormal
            };
            media::play_common_se(actor, 11);
            fx::emit(actor, Fx::ChargeReleaseFlash);
            let _ = fx::start_loop(actor, route, 0);
        },
        ACT_FULL_ACCEL => unsafe {
            media::play_common_se(actor, 17);
            fx::emit(actor, Fx::FullAccel);
        },
        ACT_SPINNING_BURST => unsafe {
            media::play_common_se(actor, 19);
            fx::emit(actor, Fx::ChargeReleaseFlash);
            let _ = fx::start_loop(actor, Fx::SpinningBurst, 0);
        },
        ACT_HYPER_DASH_SLASH => unsafe {
            media::play_common_se(actor, 1);
            let route = if b.blue_fx {
                Fx::HyperDashSlashBlue
            } else {
                Fx::HyperDashSlash
            };
            let _ = fx::start_loop(actor, route, 0);
        },
        ACT_BACK_AVOID => unsafe {
            // beta3.11 Clean Audio: Play unmodified native hatch-open (`SE_HATCH_OPEN`, cue 5) at f0
            // and stagger clean native blast (`cue 1`, `acaxe_com_bom_land`) at `f = 2` (zero clipping!).
            media::play_common_se(actor, media::SE_HATCH_OPEN);
            fx::emit(actor, Fx::BackAvoid);
        },
        ACT_JET_JUMP => unsafe {
            fx::emit(actor, Fx::JetJump);
            if keep_dc && b.dash_charge_opened {
                let flame = if b.dash_charge_stage >= 2 {
                    Fx::BurnerFullAccel
                } else {
                    Fx::BurnerNormal
                };
                let _ = fx::start_loop(actor, flame, 1);
            }
        },
        ACT_DASH_FALL => unsafe {
            fx::emit(
                actor,
                if b.blue_fx {
                    Fx::AirSlashXBlue
                } else {
                    Fx::AirSlashX
                },
            );
        },
        ACT_AIR_DASH_SLASH => unsafe {
            media::play_common_se(actor, 0);
            fx::emit(
                actor,
                if b.blue_fx {
                    Fx::AirDashSlashBlue
                } else {
                    Fx::AirDashSlash
                },
            );
        },
        ACT_GROUND_DASH_SLASH => unsafe {
            media::play_common_se(actor, 0);
            fx::emit(actor, Fx::AirDashSlash);
        },
        ACT_BURST_FALL_LOOP => unsafe {
            media::play_common_se(actor, 2);
            // Use slot 2 for AirBurstHover so slot 1 stays dedicated to persistent dorsal charge flame (Item 18)!
            let _ = fx::start_loop(
                actor,
                if b.blue_fx {
                    Fx::AirBurstHoverBlue
                } else {
                    Fx::AirBurstHover
                },
                2,
            );
        },
        ACT_BURST_FALL_LAND => unsafe {
            fx::emit(
                actor,
                if b.blue_fx {
                    Fx::AirBurstLandBlue
                } else {
                    Fx::AirBurstLand
                },
            );
        },
        _ => {}
    }
    // Item 18: Ensure carried dorsal flame (slot 1) stays attached!
    if b.charge_vfx_tier != 0 && !keep_dc {
        let flame = if b.charge_vfx_tier >= 2 {
            Fx::BurnerFullAccel
        } else {
            Fx::BurnerNormal
        };
        unsafe {
            let _ = fx::start_loop(actor, flame, 1);
        }
    }
}

/// Try to enter a custom action from neutral/drawn idle or sheathed state.
unsafe fn try_neutral_entry(
    actor: u32,
    input: &Input,
    pad: &RawPad,
    drawn: bool,
    stick_double_tapped: bool,
    b: &mut BattleState,
) -> bool {
    use PadButton::*;
    // Priority Item 5: `L2 + X/A/B/Y` (Hunter Arts) ALWAYS highest priority!
    let face_any = pad.held(X)
        || pad.held(A)
        || pad.held(B)
        || pad.held(Y)
        || pad.pressed(X)
        || pad.pressed(A)
        || pad.pressed(B)
        || pad.pressed(Y);
    let l2r2_active = pad.held(Zl) && pad.held(Zr) && !face_any;
    if (!l2r2_active || face_any) && unsafe { action::activate_hunter_art(actor) } {
        return true;
    }
    if pad.held(Zl) && (!pad.held(Zr) || face_any) {
        return false;
    }
    let sel = unsafe { select_pressed(actor, input) };
    let x = pad.pressed(X);
    let a = pad.pressed(A);
    let b_btn = pad.pressed(B);
    let r = pad.held(R);
    let r_p = pad.pressed(R);
    let r_any = r || r_p;
    let xa_pressed = (pad.held(X) && a) || (pad.held(A) && x);

    if !drawn {
        // Item 1: Strict Sheathed Draw Priority (STRICTLY NEVER intercept plain `A` or `R+A`!):
        // Read raw physical buttons directly when `!pad.suppressed` so sheathed sprint/walk NEVER drops `R/X/A`!
        // 1. Highest priority: Hold R (`sheathed_r_hold_frames >= 8f`) + X + A (with or without left stick) -> Charged Dash Start!
        // 2. Second priority: R + X + A (with or without left stick) -> Draw Normal Jet Dash!
        // 3. R + X -> Draw Lunge Slash (`ACT_DASH_SLASH`)
        // 4. X + A -> Draw A1 (`ACT_DRAW_BURST`, 20F!)
        // 5. Any Stick input + X -> Draw Vertical Slash (`ACT_DRAW_SLASH`)
        // 6. Lowest priority: Strictly NO left-stick input + X ONLY -> In-place Unsheathe `(1, 1)` (NO attack!)
        let (raw_h, raw_p) = if !pad.suppressed {
            let nb = unsafe { Buttons::native(actor) };
            (nb.held, nb.pressed)
        } else {
            (0u16, 0u16)
        };
        let raw_held = |btn: PadButton| (raw_h & (btn as u16)) != 0;
        let raw_pressed = |btn: PadButton| (raw_p & (btn as u16)) != 0;
        let r_draw_held = r || raw_held(R);
        let r_draw_pressed = r_p || raw_pressed(R);
        let r_draw_any = r_draw_held || r_draw_pressed;
        let x_draw_held = pad.held(X) || raw_held(X);
        let x_draw_pressed = x || raw_pressed(X);
        let a_draw_held = pad.held(A) || raw_held(A);
        let a_draw_pressed = a || raw_pressed(A);
        let xa_draw_pressed = (x_draw_held && a_draw_pressed)
            || (a_draw_held && x_draw_pressed)
            || (x_draw_pressed && a_draw_pressed);
        let rxa_draw_pressed = !pad.held(Zl)
            && !raw_held(Zl)
            && (pad.spin_pressed()
                || (r_draw_any && xa_draw_pressed)
                || (r_draw_pressed && x_draw_held && a_draw_held));
        let item_cmd = b.item_draw_buf;
        b.item_draw_buf = 0;
        b.item_draw_ttl = 0.0;
        if (rxa_draw_pressed && b.sheathed_r_hold_frames >= 8.0) || item_cmd == 6 {
            if gauge::spend_mobility_fuel(4.0) {
                if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
                    b.dash_target_yaw = Some(unsafe { movement::yaw(actor) }.wrapping_sub(rel));
                }
                return unsafe { action::enter_draw_attack(actor, ACT_CHARGED_DASH_START) };
            }
            return false;
        }
        if rxa_draw_pressed || item_cmd == 5 {
            if gauge::spend_mobility_fuel(4.0) {
                if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
                    b.dash_target_yaw = Some(unsafe { movement::yaw(actor) }.wrapping_sub(rel));
                }
                return unsafe { action::enter_draw_attack(actor, ACT_DRAW_JET_DASH) };
            }
            return false;
        }
        if (!a_draw_held && !a_draw_pressed && ((r_draw_any && x_draw_pressed) || (x_draw_held && r_draw_pressed)))
            || item_cmd == 4
        {
            b.next_draw_lunge = true;
            b.next_draw_r_was_held = b.sheathed_r_hold_frames >= 8.0;
            return unsafe { action::enter_draw_attack(actor, ACT_DASH_SLASH) };
        }
        if ((!r_draw_any && xa_draw_pressed) || item_cmd == 3) && unsafe { spend_attack(actor, 20.0, b) } {
            return unsafe { action::enter_draw_attack(actor, ACT_DRAW_BURST) };
        }
        if (x_draw_pressed && !r_draw_any && !a_draw_held && !a_draw_pressed) || matches!(item_cmd, 1 | 2) {
            let cur_act = unsafe { action::current(actor) };
            // Edition 2: In-place draw `(1, 1)` ONLY allowed after >= 0.5s (30f) continuous zero stick input!
            let strictly_no_stick = b.sheathed_no_stick_frames >= 30.0
                && input.stick_strength <= 2
                && unsafe { movement::live_relative_stick_yaw(actor) }.is_none()
                && matches!(cur_act, (1, 0 | 46) | (2, 0 | 30));
            if item_cmd == 1 || (item_cmd == 0 && strictly_no_stick) {
                return unsafe { action::transition_to(actor, 1, 1) };
            }
            b.next_draw_r_was_held = b.sheathed_r_hold_frames >= 8.0;
            return unsafe { action::enter_draw_attack(actor, ACT_DRAW_SLASH) };
        }
        return false;
    }

    if r_any {
        unsafe { input::reserve_dash_shoulder(actor) };
    }

    let stick_active = input.stick_strength >= STICK_DEADZONE;
    let special_charge_ready = l2r2_active
        && !b.special_charge_rearm_lock
        && (pad.pressed(Zl) || pad.pressed(Zr) || b.special_charge_hold_frames >= 2.0);

    // Priority Item 5 (No Left Stick): `L2+X/A/B` > `L2+R2` (Special Charge) > `X/A/B`!
    if !stick_active && special_charge_ready {
        b.special_charge_hold_frames = 0.0;
        return unsafe { enter_charge(actor, false, 0.70, 1.0, false, true, 4.0, b) };
    }

    // Select (`-`) -> Full Accel Activation OR Manual Exit (beta3.5 `*1`: replays 1422 & preserves Accel gauge!)
    if sel {
        if gauge::is_full_accel(actor) && gauge::deactivate_full_accel_keep_gauge() {
            return unsafe { action::enter(actor, ACT_FULL_ACCEL) };
        } else if gauge::activate_full_accel() {
            return unsafe { action::enter(actor, ACT_FULL_ACCEL) };
        }
    }
    // Priority Item 4: `R+X+A` OR plain `X+A` -> Linked Spinning Combo (`连携炮击连续回旋斩`, 0.5x dist, 0.8x MV, 36/40/45f i-frames)!
    if pad.spin_pressed() || (xa_pressed && !r_any) {
        return unsafe { enter_spin(actor, SpinEntry::Neutral, b) };
    }
    // Left Stick + R + A -> Directional Back Avoid (4 Fuel, 0 in Full Accel)!
    if ((r_any && a) || (pad.held(A) && r_p)) && gauge::spend_mobility_fuel(4.0) {
        return unsafe { action::enter(actor, ACT_BACK_AVOID) };
    }
    // Left Stick + R + B -> Jet Jump (4 Fuel, 0 in Full Accel)!
    if ((r_any && b_btn) || (pad.held(B) && r_p)) && gauge::spend_mobility_fuel(4.0) {
        return unsafe { action::enter(actor, ACT_JET_JUMP) };
    }
    // Ground `R + X` or `R + Y` -> Ground Dash Slash (`1453`, 10 Fuel, 360° stick)!
    if pad.dash_slash_pressed() && unsafe { spend_attack(actor, 10.0, b) } {
        return unsafe { action::enter(actor, ACT_GROUND_DASH_SLASH) };
    }
    // Double-tap Left Stick (0.4s Normal / 0.5s Charged with R held):
    if stick_double_tapped && gauge::spend_mobility_fuel(4.0) {
        if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
            b.dash_target_yaw = Some(unsafe { movement::yaw(actor) }.wrapping_sub(rel));
        }
        let id = if r {
            ACT_CHARGED_DASH_START
        } else {
            ACT_JET_DASH_START
        };
        return unsafe { action::enter(actor, id) };
    }
    // A (without R or X chord) -> Burst Combo A1 (20 Fuel, Item 9; supports Overheat loan!)
    if a && !r_any && !pad.held(X) {
        if unsafe { spend_attack(actor, 20.0, b) } {
            b.next_from_neutral = true;
            return unsafe { action::enter(actor, ACT_BURST_COMBO) };
        }
        return false;
    }
    // X (without R or A chord) -> Standard Combo 1 (`1401`, 0 Fuel)
    if x && !r_any && !pad.held(A) {
        b.next_from_neutral = true;
        return unsafe { action::enter(actor, ACT_COMBO_1) };
    }
    // Priority Item 5 (With Left Stick): `L2+X/A/B` > `X/A/B` > `L2+R2` (Special Charge)!
    if stick_active && special_charge_ready && !b_btn {
        b.special_charge_hold_frames = 0.0;
        return unsafe { enter_charge(actor, false, 0.70, 1.0, false, true, 4.0, b) };
    }
    false
}

/// Process active custom action frame: hitboxes, SFX, hatch state, movement, cancels, recovery.
/// Note: Pure left-stick movement NEVER cancels any attack's recovery!
unsafe fn tick_custom(
    actor: u32,
    id: u8,
    input: &Input,
    pad: &RawPad,
    dt: f32,
    raw_dt: f32,
    stick_double_tapped: bool,
    b: &mut BattleState,
) {
    use BufferedInput as Buf;
    use PadButton::*;

    let starting = unsafe { action::waiting_to_start(actor) };
    if starting {
        unsafe { start_custom(actor, id, pad, b) };
        if !unsafe { b.cursor.owns(actor, id) } {
            unsafe { b.interrupt(actor) };
            return;
        }
    }
    // beta3.9 Items 1, 2, 3: Mandatory edge protection when Dash / Charged Dash reaches a drop-off edge!
    // - Clamps horizontal travel strictly onto the safe ledge lip BEFORE stepping off (preventing ANY
    //   native platform/ledge jump animation from ever firing!).
    // - Immediately auto-triggers a directional `ACT_JET_JUMP` (`1.1x/1.2x` speed, `0.2x` unbreakable
    //   Hyper Armor, `0.7x/0.6x` height, `0.8x/0.7x` fall, `1.5x/1.7x` horiz, inheriting Dash Charge!).
    if !starting && jet_run(id) {
        let lookahead = if b.charged_dash { 66.0 } else { 48.0 };
        if unsafe { drop_edge_ahead(actor, lookahead) } {
            unsafe { damp_ground_forward_travel(actor, 0.0, &mut b.prev_pos) };
            b.next_ledge_jump_mode = if b.charged_dash { 2 } else { 1 };
            b.next_charged_dash_bonus = if b.charged_dash { 15 } else { 0 };
            b.preserve_dash_charge = b.dash_charge_active;
            unsafe { enter_next(actor, ACT_JET_JUMP, 4.0, b) };
            return;
        }
        b.prev_pos = unsafe { Character::from_raw(actor).expect("live hunter").position() };
    }
    if starting {
        // A fresh Y on the first poll of the loop has no later buffered edge.
        if id != ACT_JET_DASH_LOOP || !pad.pressed(Y) {
            return;
        }
    }

    if pad.held(R) {
        unsafe { input::reserve_dash_shoulder(actor) };
    }

    // Re-assert desired motion rate every tick (both +5296 and hitstop-safe +1292) & advance gradual turn!
    unsafe {
        apply_motion_rate(actor, b.current_rate, b);
        tick_gradual_turn(actor, raw_dt, b);
    }
    // Sustain Super Armor (`actor + 10288`) for actions that refresh `super_armor_set(2)` in MHXR!
    if sustains_super_armor(id) {
        unsafe { hunter::grant_super_armor(actor, 8.0) };
    }

    b.phase_timer += dt;
    let mf = unsafe { MotionFrame::sample(actor) };
    let frame = mf.frame;
    if returning_upright(id, b.sub_phase, mf) {
        unsafe { movement::keep_upright(actor) };
    }
    // Attack panel multipliers (Full Accel +5/15/20/25% + Charged Dash +15%) are applied live
    // via `0xE1FE4` + `PHYSICAL_POWER`, so per-strike `bonus` stays `0` (ZERO double-dip!).
    let bonus: u8 = 0;
    let mv_mult = b.mv_mult;
    let l_std = shape_for_accel(actor, media::SHAPE_MELEE_1, media::SHAPE_MELEE_4);
    let _r_std = shape_for_accel(actor, media::SHAPE_MELEE_2, media::SHAPE_MELEE_5);
    let _l_heavy = shape_for_accel(actor, media::SHAPE_MELEE_3, media::SHAPE_MELEE_6);
    let l_fin = shape_for_accel(actor, media::SHAPE_MELEE_3, media::SHAPE_MELEE_9);

    // Transition hatch OPENING (11f) -> STATIC_OPEN (slot 7) (outside Burst Charge which manages its own crouch hatch!)
    if !matches!(id, ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO)
        && b.hatch_slot == HATCH_OPENING
        && b.phase_timer >= 11.0
    {
        b.hatch_slot = HATCH_STATIC_OPEN;
    }

    // Only run generic latch_input outside ACT_JET_DASH_LOOP (which has dedicated R tap & stick-release logic)
    if id != ACT_JET_DASH_LOOP {
        latch_input(pad, dt, stick_double_tapped, b);
    }

    let mut once_hit = |bit: u8,
                        at_frame: f32,
                        shape: usize,
                        base_mv: u16,
                        dur: f32,
                        stun: u8,
                        hitstop: u8,
                        blast: bool| {
        let mask = 1u32 << bit;
        if (b.cursor.hit_mask & mask) == 0 && frame >= at_frame {
            b.cursor.hit_mask |= mask;
            let mv = scale_mv(base_mv, mv_mult);
            unsafe {
                media::submit_strike(actor, shape, mv, bonus, 0.0, dur, stun, hitstop, blast);
            }
        }
    };
    let mut once_se = |bit: u8, at_frame: f32, common: bool, cue: u8| {
        if (b.cursor.se_mask & (1 << bit)) == 0 && frame >= at_frame {
            b.cursor.se_mask |= 1 << bit;
            if common {
                unsafe { media::play_common_se(actor, cue) };
            } else {
                unsafe { media::play_weapon_se(actor, cue) };
            }
        }
    };
    let full_accel = gauge::is_full_accel(actor);

    let cmd = b.cursor.buf_cmd;
    let x_still_holding = pad.held(X) && !pad.held(A) && !pad.held(R);
    let x_hold_ready = x_still_holding && b.x_hold_frames >= X_HOLD_CHARGE_FRAMES;
    let a_still_holding = pad.held(A) && !pad.held(X) && !pad.held(R);
    let a_hold_ready = a_still_holding && b.a_hold_frames >= A_HOLD_CHAIN_FRAMES;
    let try_art = |min_frame: f32| -> bool {
        if frame >= min_frame && unsafe { action::activate_hunter_art(actor) } {
            unsafe { fx::stop_for(actor) };
            return true;
        }
        false
    };

    if b.sub_phase == 0
        && mf.complete()
        && let Some((clip, route)) = attack_followup(id, full_accel)
    {
        b.sub_phase = 1;
        b.cursor.hit_mask = 0;
        b.cursor.se_mask = 0;
        if unsafe { b.cursor.play(actor, clip, route.start_frame(), 0.0) }.is_some() {
            unsafe { fx::emit(actor, route) };
        } else {
            unsafe { action::finish_weapon_state_with_blend(actor, 8) };
        }
        return;
    }

    match id {
        ACT_COMBO_1 => {
            // v1.4 Edition 2: X1 (`SHAPE_AXE_M1_HALF`, 0.5x axe-tracking), f26..37 (`dur = 11.0`)!
            once_se(0, 24.0, false, 0);
            once_hit(0, 26.0, media::SHAPE_AXE_M1_HALF, 26, 11.0, 0, 2, false);
            // Grace window for slightly staggered neutral `X+A` -> Linked Spinning Combo!
            if b.entered_from_neutral
                && frame < 6.0
                && !pad.held(R)
                && !pad.held(Zl)
                && pad.held(X)
                && pad.held(A)
                && unsafe { enter_spin(actor, SpinEntry::Neutral, b) }
            {
                return;
            }
            if frame >= 48.0 {
                if try_art(48.0) {
                    return;
                }
                if x_hold_ready && unsafe { spend_attack(actor, 30.0, b) } {
                    unsafe { enter_charge(actor, false, 1.2, 1.0, false, false, 8.0, b) };
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::A if unsafe { spend_attack(actor, 20.0, b) } => {
                        unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                        return;
                    }
                    Buf::X if !x_still_holding => {
                        let blend = chain_blend(frame, X1_BLEND_START);
                        unsafe { enter_next(actor, ACT_COMBO_2, blend, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_COMBO_2 | ACT_COMBO_2_FROM_DASH | ACT_COMBO_2_FROM_BURST => {
            if id != ACT_COMBO_2 && b.sub_phase == 0 {
                return;
            }
            // v1.4 Edition 3: X2 (`SHAPE_X2_SWEEP`, 1.2x of demo axe-tracking L->R handoff),
            // f32..50 (`dur = 18.0`), hitstop 3, MV 40!
            once_se(0, 32.0, false, 1);
            once_hit(0, 32.0, media::SHAPE_X2_SWEEP, 40, 18.0, 0, 3, false);
            // beta2.2: Accelerate X2 recovery by 1.18x once active swing ends (`f >= 56.0`)!
            if frame >= 56.0 {
                let rec_rate = 1.18 * gauge::speed_rate();
                if (b.current_rate - rec_rate).abs() > 0.01 {
                    unsafe { apply_motion_rate(actor, rec_rate, b) };
                }
            }
            if frame >= 50.0 && frame < 99.0 {
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack)
                        if frame >= 58.0 && unsafe { chain_dash(actor, attack, b) } =>
                    {
                        return;
                    }
                    // Priority Item 6: Removed X2 -> X+A Spinning Combo!
                    Buf::X if frame >= 58.0 && !x_still_holding => {
                        let blend = chain_blend(frame, X2_BLEND_START);
                        // Use super-wzk's seamless 1455 late-slam bridge from f74..99!
                        let slam = if frame >= X2_BLEND_START {
                            ACT_LATE_SLAM
                        } else {
                            b.next_combo3_left_hand = false;
                            ACT_COMBO_3
                        };
                        unsafe { enter_next(actor, slam, blend, b) };
                        return;
                    }
                    Buf::JetDashCharged if frame >= 64.0 && gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if frame >= 64.0 && gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if frame >= 64.0 && unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            } else if frame >= 99.0 {
                if try_art(99.0) {
                    return;
                }
                if frame >= 136.0 && x_hold_ready && unsafe { spend_attack(actor, 30.0, b) } {
                    unsafe { enter_charge(actor, true, 1.2, 1.0, false, false, 10.0, b) };
                    return;
                }
                // Priority Item 13: X2 recovery (`f >= 116.0`, ~0.3s after both hands catch axe at f98)
                // allows tap A OR hold A (priority!) -> A1 (`ACT_BURST_COMBO`, 20F, Item 9)!
                if frame >= 116.0 && (a_hold_ready || cmd == Buf::A) && unsafe { spend_attack(actor, 20.0, b) } {
                    unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::X if !x_still_holding => {
                        b.next_combo3_left_hand = true;
                        unsafe { enter_next(actor, ACT_COMBO_3, 10.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_COMBO_3 | ACT_LATE_SLAM => {
            // v1.4 Edition 3: X3 Heavy (`SHAPE_X3_HEAVY`, unchanged 0.5x size repositioned along axe blade),
            // f60..79 (`dur = 19.0`), hitstop 4, MV 58!
            once_se(0, 68.0, false, 2);
            once_se(1, 74.0, true, 3);
            once_hit(0, 60.0, media::SHAPE_X3_HEAVY, 58, 19.0, 15, 4, false);
            if frame >= 88.0 {
                if try_art(88.0) {
                    return;
                }
                if x_hold_ready && unsafe { spend_attack(actor, 30.0, b) } {
                    unsafe { enter_charge(actor, false, 1.2, 1.0, false, false, 8.0, b) };
                    return;
                }
                // Hold A (priority!) -> A1 (`20F`, Item 9), Tap A -> A2 (`15F`)!
                if a_hold_ready && unsafe { spend_attack(actor, 20.0, b) } {
                    unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::XA
                        if frame >= 96.0
                            && unsafe { enter_spin(actor, SpinEntry::Chain, b) } =>
                    {
                        return;
                    }
                    Buf::A if !a_still_holding && unsafe { spend_attack(actor, 15.0, b) } => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 8.0, b) };
                        return;
                    }
                    // Priority Item 13: X3 -> X1 earliest window at 0.3-0.4s into recovery (`f >= 106.0`)!
                    Buf::X if frame >= 106.0 && !x_still_holding => {
                        unsafe { enter_next(actor, ACT_COMBO_1, 8.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_DRAW_SLASH => {
            if b.sub_phase == 0 {
                let raw_b = unsafe { Buttons::native(actor) };
                let r_now = pad.held(R)
                    || pad.pressed(R)
                    || ((raw_b.held | raw_b.pressed) & (R as u16)) != 0;
                let a_now = pad.held(A)
                    || pad.pressed(A)
                    || ((raw_b.held | raw_b.pressed) & (A as u16)) != 0;
                if frame < 10.0 && a_now {
                    if r_now && gauge::spend_mobility_fuel(4.0) {
                        if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
                            b.dash_target_yaw =
                                Some(unsafe { movement::yaw(actor) }.wrapping_sub(rel));
                        }
                        let next_dash = if b.draw_r_was_held || b.sheathed_r_hold_frames >= 8.0 {
                            ACT_CHARGED_DASH_START
                        } else {
                            ACT_DRAW_JET_DASH
                        };
                        unsafe { enter_next(actor, next_dash, 4.0, b) };
                        return;
                    }
                    if !r_now && unsafe { spend_attack(actor, 20.0, b) } {
                        unsafe { enter_next(actor, ACT_DRAW_BURST, 4.0, b) };
                        return;
                    }
                }
                return;
            }
            // v1.4 Edition 2: Draw X1 (`SHAPE_AXE_M1_HALF`, 0.5x axe-tracking), f26..37 (`dur = 11.0`)!
            once_se(0, 24.0, false, 0);
            once_hit(0, 26.0, media::SHAPE_AXE_M1_HALF, 28, 11.0, 0, 2, false);
            if frame >= 48.0 {
                if try_art(48.0) {
                    return;
                }
                if x_hold_ready && unsafe { spend_attack(actor, 30.0, b) } {
                    unsafe { enter_charge(actor, false, 1.2, 1.0, false, false, 8.0, b) };
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::A if unsafe { spend_attack(actor, 20.0, b) } => {
                        unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                        return;
                    }
                    Buf::X if !x_still_holding => {
                        let blend = chain_blend(frame, X1_BLEND_START);
                        unsafe { enter_next(actor, ACT_COMBO_2, blend, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_BURST_COMBO | ACT_DRAW_BURST => {
            if id == ACT_DRAW_BURST && b.sub_phase == 0 {
                return;
            }
            // v1.4 Edition 3: A1 (`20F`, total +10F/+10A):
            // - Hit 1 (`a1_shot_135`, 1.35x axe-tracking): f26..34 (`dur=8.0`), hitstop 0, MV 19
            // - Hit 2 (`axe_m1_120`,  1.2x axe-tracking):  f31..47 (`dur=16.0`), hitstop 7 (heavy), MV 66
            // - Hit 3 (`axe_m3_half`, unchanged 0.5x):     f48..63 (`dur=15.0`), hitstop 3, MV 15
            once_se(0, 20.0, false, 3);
            once_se(1, 34.0, false, 1);
            once_se(2, 50.0, true, 6);
            once_hit(0, 26.0, media::SHAPE_A1_SHOT_135, 19, 8.0, 15, 0, true);
            once_hit(1, 31.0, media::SHAPE_AXE_M1_120, 66, 16.0, 10, 7, false);
            once_hit(2, 48.0, media::SHAPE_AXE_M3_HALF, 15, 15.0, 15, 3, false);
            // v1.4: Pre-inputting Back Avoid during A1 active attack or recovery accelerates
            // recovery (`f60..148`) to 2.0x speed so it chains smoothly & rapidly into Back Avoid!
            let direct_back_avoid = !pad.held(Zl)
                && (((pad.held(R) || pad.pressed(R)) && pad.pressed(A))
                    || (pad.held(A) && pad.pressed(R)));
            if frame < 148.0 && (cmd == Buf::BackAvoid || direct_back_avoid) {
                b.a1_back_avoid_queued = true;
                if cmd == Buf::BackAvoid {
                    b.cursor.clear_branch();
                }
            }
            if b.a1_back_avoid_queued && frame >= 60.0 && frame < 148.0 {
                let target_rate = 2.0 * gauge::speed_rate();
                if (b.current_rate - target_rate).abs() > 0.01 {
                    unsafe { apply_motion_rate(actor, target_rate, b) };
                }
            } else if a_hold_ready {
                let target_rate = 1.2 * gauge::speed_rate();
                if (b.current_rate - target_rate).abs() > 0.01 {
                    unsafe { apply_motion_rate(actor, target_rate, b) };
                }
            }
            if frame >= 60.0 {
                if try_art(60.0) {
                    return;
                }
                if b.a1_back_avoid_queued && frame >= 148.0 {
                    b.a1_back_avoid_queued = false;
                    if gauge::spend_mobility_fuel(4.0) {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                }
                let soft_blend = if frame >= 88.0 { 8.0 } else { 4.0 };
                // Hold A automatically chains into 1.2x A2 (15 Fuel)!
                if !b.a1_back_avoid_queued && a_hold_ready && unsafe { spend_attack(actor, 15.0, b) } {
                    b.next_action_speed = 1.2;
                    unsafe { enter_next(actor, ACT_RISING_SLASH, soft_blend, b) };
                    return;
                }
                match cmd {
                    Buf::BackAvoid if frame >= 148.0 && gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    // R+B Jet Jump cancels A1 recovery cleanly (`f >= 60.0`)!
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    // Keep super-wzk's silky 1454 turn-sweep bridge (`70..92`) for A1 -> X -> X2!
                    Buf::X if (70.0..92.0).contains(&frame) && !x_still_holding => {
                        unsafe { enter_next(actor, ACT_COMBO_2_FROM_BURST, 6.0, b) };
                        return;
                    }
                    Buf::X if frame > 120.0 && !x_still_holding => {
                        unsafe { enter_next(actor, ACT_COMBO_1, 8.0, b) };
                        return;
                    }
                    Buf::A if !a_still_holding && unsafe { spend_attack(actor, 15.0, b) } => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, soft_blend, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_RISING_SLASH => {
            // Item 6, 10 & 22:
            // - Exact formula: old base (27, 19) * 1.20 * dash_charge_mult (1.0 / 1.5 / 2.4 / 3.5)!
            // - ONLY at Full Charge (`dc_stage >= 3`), Hit 2 (`bit 1`) gets Full Burst heavy hitstop (`7`)!
            // - Stun: Lv0 `(8,10)`, Lv1 `(20,10)`, Lv2 `(25,15)`, Lv3 `(40,30)`!
            // - Item 10: Hit 2 fires at `f23.0` (closer to Hit 1 `f16.0`, non-overlapping, before axe whips behind head)!
            // v1.4 Edition 2: A2 (`15F`, total +10F/+5A):
            // - Hit 1 (`rising_melee`, 0.6x axe-tracking, f20..32): hitstop 3, base MV 42 (x mv_mult)
            // - Hit 2 (`rising`, gentle drift, f28..41): normal hitstop 0 (Dash Charge unchanged: Lv1-2=3, Lv3=7), base MV 13 (x mv_mult)
            let dc_stage = b.dash_charge_release_stage;
            let hit1_hitstop = if dc_stage >= 3 {
                7
            } else if dc_stage >= 1 {
                3
            } else {
                0
            };
            let (hit0_stun, hit1_stun) = match dc_stage {
                1 => (20, 10),
                2 => (25, 15),
                3.. => (40, 30),
                _ => (8, 10),
            };
            once_se(0, 14.0, false, 1);
            once_se(1, 22.0, true, 6);
            // v1.4 Edition 3: A2 (`15F`, total +10F/+5A):
            // - Hit 1 (`rising_melee`, 0.6x axe-tracking R->L, f25..33, dur=8.0): hitstop 3, base MV 42
            // - Hit 2 (`rising_ball`, axe-tracking R->L with zero drift, f27..35, dur=8.0):
            //   normal hitstop 0 (Dash Charge Lv1-2=3, Lv3=7), base MV 13
            if (b.cursor.hit_mask & 1) == 0 && frame >= 25.0 {
                b.cursor.hit_mask |= 1;
                let mv = scale_mv(42, mv_mult);
                unsafe {
                    media::submit_strike(
                        actor,
                        media::SHAPE_RISING_MELEE,
                        mv,
                        bonus,
                        0.0,
                        8.0,
                        hit0_stun,
                        3,
                        false,
                    );
                }
            }
            if (b.cursor.hit_mask & 2) == 0 && frame >= 27.0 {
                b.cursor.hit_mask |= 2;
                let mv = scale_mv(13, mv_mult);
                unsafe {
                    media::submit_strike(
                        actor,
                        media::SHAPE_RISING_BALL,
                        mv,
                        bonus,
                        0.0,
                        8.0,
                        hit1_stun,
                        hit1_hitstop,
                        true,
                    );
                }
            }
            // Item 18: Stop carried dorsal burner once the attack finishes so particles fade out!
            if b.charge_vfx_tier != 0 && !b.charge_vfx_stopped && frame >= 56.0 {
                b.charge_vfx_stopped = true;
                unsafe { fx::stop_burner(actor) };
            }
            if frame >= 56.0 && cmd == Buf::X {
                b.a2_x3_queued = true;
                b.cursor.clear_branch();
            }
            if frame >= 64.0 {
                if try_art(64.0) {
                    return;
                }
                if b.a2_x3_queued && frame >= 88.0 {
                    b.a2_x3_queued = false;
                    b.next_combo3_left_hand = true;
                    b.next_action_speed = 1.2;
                    unsafe { enter_next(actor, ACT_COMBO_3, 10.0, b) };
                    return;
                }
                if a_hold_ready && unsafe { spend_attack(actor, 30.0, b) } {
                    unsafe { enter_charge(actor, true, 1.2, 1.0, false, false, 6.0, b) };
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::XA
                        if frame >= 76.0
                            && unsafe { enter_spin(actor, SpinEntry::Chain, b) } =>
                    {
                        return;
                    }
                    Buf::A
                        if frame >= 146.0
                            && !a_still_holding
                            && unsafe { spend_attack(actor, 20.0, b) } =>
                    {
                        unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_JET_DASH_START | ACT_DRAW_JET_DASH => {
            if b.dash_charge_active {
                unsafe { advance_auto_dash_charge(actor, raw_dt, b) };
            }
            if id == ACT_DRAW_JET_DASH && b.sub_phase == 0 {
                if mf.complete() {
                    if b.draw_charged_dash {
                        // Draw Charged Jet Dash (`Hold R >= 0.4s + X + A`): seamlessly enter Charged Dash!
                        b.charged_dash = true;
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 2.0, b) };
                        return;
                    }
                    b.sub_phase = 1;
                    if unsafe { b.cursor.play(actor, 1025, 8.0, 0.0) }.is_none() {
                        unsafe { action::finish_weapon_state_with_blend(actor, 8) };
                        return;
                    }
                    unsafe {
                        apply_motion_rate(actor, gauge::speed_rate(), b);
                    }
                }
                return;
            }
            if b.gradual_turn_remaining == 0 {
                unsafe { snap_turn_clamped_camera(actor, 0x00B0) };
            }
            if frame >= 20.0 {
                if try_art(20.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 4.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 4.0, b) };
                        return;
                    }
                    // Priority Item 5: Pre-inputted `X+A` (Spinning Combo) has highest priority!
                    Buf::XA | Buf::Dash(DashAttack::Spin)
                        if unsafe { enter_spin(actor, SpinEntry::Dash, b) } =>
                    {
                        return;
                    }
                    Buf::A if !a_still_holding && unsafe { spend_attack(actor, 15.0, b) } => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::X => {
                        b.auto_charge_from_charged_dash = false;
                        unsafe { enter_next(actor, ACT_DASH_SLASH, 4.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
            if mf.complete() {
                if input.stick_strength >= STICK_DEADZONE {
                    b.preserve_dash_charge = b.dash_charge_active;
                    unsafe { enter_next(actor, ACT_JET_DASH_LOOP, 2.0, b) };
                } else {
                    unsafe { enter_next(actor, ACT_JET_DASH_BRAKE, 4.0, b) };
                }
                return;
            }
        }
        ACT_DASH_PIVOT => {
            // Item 19: Dash Charge attacks CANNOT interrupt Continuous or Charged Pivot!
            // Releasing `A` or pressing `X` during Pivot pre-inputs into `b.pivot_dc_queued` and
            // auto-fires immediately on Pivot completion (`mf.complete()`); holding `A` keeps charging!
            let raw_phys = unsafe { Buttons::native(actor) };
            let a_phys_held =
                pad.held(A) || (pad.suppressed && (raw_phys.held & (PadButton::A as u16)) != 0);
            if b.dash_charge_active {
                if !pad.held(Zl) && pad.pressed(X) {
                    b.pivot_dc_queued = 2; // Pre-input Dash-Charged Spinning Combo
                } else if !a_phys_held && b.pivot_dc_queued == 0 {
                    b.pivot_dc_queued = 1; // Pre-input Dash-Charged A2
                }
            }
            if b.dash_charge_active && a_phys_held && b.pivot_dc_queued == 0 && !pad.held(Zl) {
                if !b.dash_charge_opened {
                    b.dash_charge_opened = true;
                    unsafe {
                        set_hatch(actor, HATCH_OPENING, b);
                        let flame = if b.dash_charge_stage >= 2 {
                            Fx::BurnerFullAccel
                        } else {
                            Fx::BurnerNormal
                        };
                        let _ = fx::start_loop(actor, flame, 1);
                    }
                } else {
                    b.hatch_slot = HATCH_STATIC_OPEN;
                }
                let focus_on = matches!(
                    unsafe { action::ChargeSkill::equipped(actor) },
                    action::ChargeSkill::Focus
                );
                let drained = gauge::tick_dash_charge(raw_dt, focus_on, b.dash_charge_fuel_spent);
                b.dash_charge_fuel_spent += drained;
                let next_stage = if b.dash_charge_fuel_spent >= 14.95 {
                    3
                } else if b.dash_charge_fuel_spent >= 9.95 {
                    2
                } else if b.dash_charge_fuel_spent >= 4.95 {
                    1
                } else {
                    0
                };
                if next_stage > b.dash_charge_stage {
                    b.dash_charge_stage = next_stage;
                    unsafe {
                        let cue = match next_stage {
                            1 => 8,
                            2 => 9,
                            _ => 10,
                        };
                        media::play_common_se(actor, cue);
                        let flash = if next_stage >= 3 {
                            Fx::ChargeFullFlash
                        } else {
                            Fx::ChargeStageFlash
                        };
                        let _ = fx::start_loop(actor, flash, 2);
                        if next_stage >= 2 {
                            let _ = fx::start_loop(actor, Fx::BurnerFullAccel, 1);
                        }
                    }
                }
            } else if !b.dash_charge_opened {
                b.hatch_slot = HATCH_CLOSED;
            }
            let cd_bonus = if b.pivot_charged { 15 } else { 0 };
            if b.pivot_charged && b.sub_phase == 0 {
                // Charged Pivot Phase 1: `1028` startup (`f0..22` @ 1.1x = ~0.33s), max 30° camera-relative gradual turn!
                if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
                    let delta = -(rel as i16 as i32);
                    let remaining_budget = 0x1555 - b.pivot_phase1_turned.abs();
                    if remaining_budget > 0 {
                        let step = delta
                            .clamp(-0x0140, 0x0140)
                            .clamp(-remaining_budget, remaining_budget);
                        if step != 0 {
                            b.pivot_phase1_turned += step;
                            let next = unsafe { movement::yaw(actor) }.wrapping_add(step as u16);
                            unsafe { movement::set_facing(actor, next) };
                        }
                    }
                }
                if frame >= 22.0 || mf.complete() {
                    b.sub_phase = 1;
                    b.pivot_phase2_done = true;
                    unsafe {
                        // beta3.7 Item 5: Climb-triggered Charged Pivot strictly caps total turn at 30°!
                        if !b.climb_pivot_30deg {
                            snap_turn_clamped_camera(actor, 0x4000); // Phase 2: up to 90° snap -> 120° total!
                        }
                        media::play_common_se(actor, 0);
                        fx::emit(actor, Fx::DashPivot);
                    }
                    let rate = 1.10 * gauge::speed_rate();
                    if unsafe { b.cursor.play(actor, 1412, 12.0, 3.0) }.is_none() {
                        b.preserve_dash_charge = b.dash_charge_active;
                        unsafe { enter_next(actor, ACT_JET_DASH_LOOP, 2.0, b) };
                        return;
                    }
                    unsafe { apply_motion_rate(actor, rate, b) };
                }
                return;
            }
            if b.pivot_charged && (b.cursor.se_mask & 1) == 0 && frame >= 32.0 {
                b.cursor.se_mask |= 1;
                unsafe { media::play_common_se(actor, 6) };
            }

            if !b.pivot_charged {
                if frame < 12.0 {
                    // Continuous Pivot Phase 1 (`0..0.2s`): smooth camera-relative turn capped at `30°` (`0x1555`)!
                    if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
                        let delta = -(rel as i16 as i32);
                        let remaining_budget = 0x1555 - b.pivot_phase1_turned.abs();
                        if remaining_budget > 0 {
                            let step = delta
                                .clamp(-0x01D0, 0x01D0)
                                .clamp(-remaining_budget, remaining_budget);
                            if step != 0 {
                                b.pivot_phase1_turned += step;
                                let next = unsafe { movement::yaw(actor) }.wrapping_add(step as u16);
                                unsafe { movement::set_facing(actor, next) };
                            }
                        }
                    }
                } else if !b.pivot_phase2_done {
                    b.pivot_phase2_done = true;
                    // beta3.7 Item 5: Climb-triggered Continuous Pivot strictly caps total turn at 30°!
                    if !b.climb_pivot_30deg {
                        unsafe { snap_turn_clamped_camera(actor, 0x4000) }; // Phase 2: up to 90° snap -> 120° total!
                    }
                }
            }

            if frame >= 24.0 {
                if try_art(24.0) {
                    return;
                }
                // Item 19: Dash Charge release/X CANNOT interrupt Pivot; only non-DC cancels run here!
                match cmd {
                    // Priority Item 6: Forbid BackAvoid during Dash Charge!
                    Buf::BackAvoid if !b.dash_charge_active && gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 4.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        // beta3.5 Item 4: Inherit Dash Charge & Charged Dash +15% bonus into Jet Jump!
                        b.preserve_dash_charge = b.dash_charge_active;
                        b.next_charged_dash_bonus = cd_bonus;
                        unsafe { enter_next(actor, ACT_JET_JUMP, 4.0, b) };
                        return;
                    }
                    Buf::XA | Buf::Dash(DashAttack::Spin) if !b.dash_charge_active => {
                        b.next_charged_dash_bonus = cd_bonus;
                        if unsafe { enter_spin(actor, SpinEntry::Dash, b) } {
                            return;
                        }
                        b.next_charged_dash_bonus = 0;
                    }
                    Buf::A
                        if !b.dash_charge_active
                            && !a_still_holding
                            && unsafe { spend_attack(actor, 15.0, b) } =>
                    {
                        b.next_charged_dash_bonus = cd_bonus;
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::X if !b.dash_charge_active => {
                        b.auto_charge_from_charged_dash = false;
                        b.next_charged_dash_bonus = cd_bonus;
                        unsafe { enter_next(actor, ACT_DASH_SLASH, 4.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
                // Charged Pivot CANNOT repeat! After Continuous Pivot, ONLY cancels Phase 2 recovery (`frame >= 44.0`)!
                if !b.pivot_charged {
                    let allow_r = !pad.held(B) && !pad.held(X) && (b.dash_charge_active || !pad.held(A));
                    if frame >= 38.0 && pad.held(R) && allow_r {
                        b.r_dash_tap_timer = (b.r_dash_tap_timer + raw_dt).min(60.0);
                        if frame >= 44.0 && b.r_dash_tap_timer >= 18.0 && gauge::spend_mobility_fuel(4.0) {
                            b.next_pivot_charged = true;
                            b.preserve_dash_charge = b.dash_charge_active;
                            unsafe { enter_next(actor, ACT_DASH_PIVOT, 4.0, b) };
                            return;
                        }
                    } else {
                        b.r_dash_tap_timer = 0.0;
                    }
                    if frame >= 44.0 && pad.pressed(R) && allow_r && gauge::spend_mobility_fuel(2.0) {
                        b.next_pivot_charged = false;
                        b.preserve_dash_charge = b.dash_charge_active;
                        unsafe { enter_next(actor, ACT_DASH_PIVOT, 4.0, b) };
                        return;
                    }
                }
            }
            // Edition 2: Dash-Charge attacks (`A2` / `Spinning Combo`) may cancel ONLY the recovery phase
            // of Continuous Pivot & Charged Pivot (`frame >= 44.0` on `1412`), or auto-fire on `mf.complete()`!
            // Pre-inputs made during active pivot (`frame < 44.0`) wait in `b.pivot_dc_queued` until recovery!
            if (frame >= 44.0 || mf.complete())
                && b.dash_charge_active
                && (b.pivot_dc_queued != 0 || !a_phys_held)
            {
                let stage = b.dash_charge_stage;
                let want_spin = b.pivot_dc_queued == 2;
                let vfx_tier = if stage >= 2 {
                    2
                } else if stage >= 1 {
                    1
                } else {
                    0
                };
                b.dash_charge_active = false;
                b.dash_charge_opened = false;
                b.pivot_dc_queued = 0;
                if want_spin {
                    let mult = match stage {
                        1 => 1.30,
                        2 => 1.60,
                        3.. => 2.40,
                        _ => 1.00,
                    };
                    b.next_mv_mult = mult;
                    b.next_charged_dash_bonus = cd_bonus;
                    b.next_blue_fx = stage >= 1;
                    b.next_dash_charge_release_stage = stage;
                    b.next_charge_vfx_tier = vfx_tier;
                    if unsafe { enter_spin(actor, SpinEntry::Dash, b) } {
                        return;
                    }
                    b.next_mv_mult = 1.0;
                    b.next_charged_dash_bonus = 0;
                    b.next_blue_fx = false;
                    b.next_dash_charge_release_stage = 0;
                    b.next_charge_vfx_tier = 0;
                } else if unsafe { spend_attack(actor, 15.0, b) } {
                    let mult = match stage {
                        1 => 1.50,
                        2 => 2.40,
                        3.. => 3.50,
                        _ => 1.00,
                    };
                    b.next_mv_mult = mult;
                    b.next_charged_dash_bonus = cd_bonus;
                    b.next_blue_fx = stage >= 1;
                    b.next_dash_charge_release_stage = stage;
                    b.next_charge_vfx_tier = vfx_tier;
                    b.next_action_speed = 1.0;
                    unsafe { enter_next(actor, ACT_RISING_SLASH, 6.0, b) };
                    return;
                }
            }
            if mf.complete() {
                if input.stick_strength >= STICK_DEADZONE {
                    b.preserve_dash_charge = b.dash_charge_active;
                    unsafe { enter_next(actor, ACT_JET_DASH_LOOP, 2.0, b) };
                } else {
                    unsafe { enter_next(actor, ACT_JET_DASH_BRAKE, 4.0, b) };
                }
                return;
            }
        }
        ACT_CHARGED_DASH_START => {
            // beta3.11 Clean Audio: Fire unmodified native jet-blast (`cue 0`, `acaxe_com_bom_dash`) at `f = 28`
            // (`0.47s`, exact `1028` ignition & VFX peak) + exhaust (`cue 6`) cleanly staggered at `f = 48` (`0.80s`)
            // so the two transients NEVER stack and clip in GU's mixer!
            once_se(0, 28.0, true, 0);
            once_se(1, 48.0, true, 6);
            if b.dash_charge_active {
                unsafe { advance_auto_dash_charge(actor, raw_dt, b) };
            }
            if b.gradual_turn_remaining == 0 {
                unsafe { snap_turn_clamped_camera(actor, 0x0078) };
            }
            if !pad.held(R) && !pad.pressed(R) {
                b.r_released_since_entry = true;
            }
            if frame >= 36.0
                && b.r_released_since_entry
                && pad.pressed(R)
                && !pad.held(A)
                && !pad.held(B)
                && !pad.held(X)
            {
                b.auto_charge_from_charged_dash = true;
                b.next_charged_dash_bonus = 15;
                unsafe { enter_next(actor, ACT_DASH_SLASH, 4.0, b) };
                return;
            }
            match cmd {
                Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                    unsafe { enter_next(actor, ACT_BACK_AVOID, 4.0, b) };
                    return;
                }
                Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                    b.next_charged_dash_bonus = 15;
                    unsafe { enter_next(actor, ACT_JET_JUMP, 4.0, b) };
                    return;
                }
                Buf::Dash(DashAttack::Slash) if unsafe { spend_attack(actor, 10.0, b) } => {
                    b.next_charged_dash_bonus = 15;
                    unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 4.0, b) };
                    return;
                }
                Buf::XA | Buf::Dash(DashAttack::Spin) => {
                    b.next_charged_dash_bonus = 15;
                    if unsafe { enter_spin(actor, SpinEntry::Dash, b) } {
                        return;
                    }
                    b.next_charged_dash_bonus = 0;
                }
                Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                _ => {}
            }
            if mf.complete() {
                b.charged_dash = true;
                if input.stick_strength >= STICK_DEADZONE {
                    b.preserve_dash_charge = b.dash_charge_active;
                    unsafe { enter_next(actor, ACT_JET_DASH_LOOP, 2.0, b) };
                } else {
                    unsafe { enter_next(actor, ACT_JET_DASH_BRAKE, 4.0, b) };
                }
                return;
            }
        }
        ACT_JET_DASH_LOOP => {
            // beta3.4 Jet Dash + Dash Charge (`5/7/s`, max `15F`, L1 safe, Pivot preserves charge, Blue blade VFX):
            if !b.dash_charge_opened {
                b.hatch_slot = HATCH_CLOSED;
            } else if b.hatch_slot == HATCH_OPENING && b.dash_charge_timer >= 17.0 {
                b.hatch_slot = HATCH_STATIC_OPEN;
            }
            let wanted = dash_wake_mask(b.charged_dash);
            if b.wake_active != wanted {
                b.loop_fx_timer += raw_dt;
                if b.loop_fx_timer >= 6.0 {
                    b.loop_fx_timer = 0.0;
                    b.wake_active = unsafe {
                        fx::wake(actor, crate::party::slot_of(actor), b.wake_active, wanted)
                    };
                }
            }
            let turn = if b.charged_dash { 0x0078 } else { 0x00B0 };
            unsafe { snap_turn_clamped_camera(actor, turn) };
            let target_rate = dash_rate(b.charged_dash) * gauge::speed_rate();
            if (b.current_rate - target_rate).abs() > 0.01 {
                unsafe { apply_motion_rate(actor, target_rate, b) };
            }
            if b.charged_dash && !gauge::tick_charged_dash(raw_dt) {
                unsafe { enter_next(actor, ACT_JET_DASH_BRAKE, 4.0, b) };
                return;
            }

            let zl = pad.held(Zl);
            let r = pad.held(R);
            let r_p = pad.pressed(R);
            let r_any = r || r_p;
            let a_p = !zl && pad.pressed(A);
            let b_p = !zl && pad.pressed(B);
            let x_p = !zl && pad.pressed(X);
            let y_p = !zl && !pad.pressed(Zl) && pad.pressed(Y);
            let xa = !zl && ((pad.held(X) && a_p) || (pad.held(A) && x_p));
            let cd_bonus = if b.charged_dash { 15 } else { 0 };

            if unsafe { action::activate_hunter_art(actor) } {
                unsafe { fx::stop_for(actor) };
                b.r_tap_armed = false;
                b.dash_charge_active = false;
                b.dash_charge_opened = false;
                return;
            }
            if pad.spin_pressed() {
                b.r_tap_armed = false;
                b.dash_charge_active = false;
                b.dash_charge_opened = false;
                b.next_charged_dash_bonus = cd_bonus;
                if unsafe { enter_spin(actor, SpinEntry::Dash, b) } {
                    return;
                }
                b.next_charged_dash_bonus = 0;
            }
            // Priority Item 6: Forbid BackAvoid during Dash Charge (`!b.dash_charge_active`)!
            if !b.dash_charge_active
                && ((r_any && a_p) || (pad.held(A) && r_p))
                && gauge::spend_mobility_fuel(4.0)
            {
                b.r_tap_armed = false;
                b.r_consumed = true;
                unsafe { enter_next(actor, ACT_BACK_AVOID, 4.0, b) };
                return;
            }
            if ((r_any && b_p) || (pad.held(B) && r_p)) && gauge::spend_mobility_fuel(4.0) {
                // beta3.5 Item 4: Inherit Dash Charge progress/stage & Charged Dash +15% bonus into Jet Jump!
                b.r_tap_armed = false;
                b.r_consumed = true;
                b.preserve_dash_charge = b.dash_charge_active;
                b.next_charged_dash_bonus = cd_bonus;
                unsafe { enter_next(actor, ACT_JET_JUMP, 4.0, b) };
                return;
            }
            if !b.dash_charge_active && pad.dash_slash_pressed() && unsafe { spend_attack(actor, 10.0, b) } {
                b.r_tap_armed = false;
                b.r_consumed = true;
                b.next_charged_dash_bonus = cd_bonus;
                unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 4.0, b) };
                return;
            }
            if b_p && !r_any && unsafe { try_roll_cancel(actor, b) } {
                return;
            }

            if !r && !r_p {
                b.r_released_since_entry = true;
                b.r_consumed = false;
            }
            let mut fire_r_tap = false;
            let mut fire_charged_pivot = false;
            // Priority Item 6 & 10: During Dash Charge, `R` tap/hold prioritizes Continuous/Charged Pivot!
            let r_pivot_clean = !pad.held(B) && !pad.held(X) && !pad.held(Y) && (b.dash_charge_active || !pad.held(A));
            if b.r_released_since_entry && !b.r_consumed && !pad.suppressed {
                if r_p && r_pivot_clean {
                    if !r {
                        fire_r_tap = true;
                    } else {
                        b.r_tap_armed = true;
                        b.r_dash_tap_timer = 0.0;
                    }
                } else if b.r_tap_armed {
                    if !r {
                        if b.r_dash_tap_timer <= R_DASH_TAP_MAX_FRAMES {
                            fire_r_tap = true;
                        }
                        b.r_tap_armed = false;
                        b.r_dash_tap_timer = 0.0;
                    } else {
                        b.r_dash_tap_timer = (b.r_dash_tap_timer + raw_dt).min(60.0);
                        if b.charged_dash && b.r_dash_tap_timer >= 6.0 && r_pivot_clean {
                            fire_r_tap = true;
                            b.r_tap_armed = false;
                            b.r_consumed = true;
                        } else if !b.charged_dash && b.r_dash_tap_timer >= 18.0 && r_pivot_clean {
                            // Priority Item 10: Hold R (priority detected!) -> 1.1x Charged Pivot (4F, 1028->1412)!
                            fire_charged_pivot = true;
                            b.r_tap_armed = false;
                            b.r_consumed = true;
                        }
                    }
                }
            }

            if fire_charged_pivot {
                if gauge::spend_mobility_fuel(4.0) {
                    b.next_pivot_charged = true;
                    b.preserve_dash_charge = b.dash_charge_active;
                    unsafe { enter_next(actor, ACT_DASH_PIVOT, 4.0, b) };
                    return;
                }
            } else if fire_r_tap {
                if b.charged_dash {
                    b.auto_charge_from_charged_dash = true;
                    b.next_charged_dash_bonus = 15;
                    unsafe { enter_next(actor, ACT_DASH_SLASH, 4.0, b) };
                    return;
                } else if gauge::spend_mobility_fuel(2.0) {
                    b.next_pivot_charged = false;
                    b.preserve_dash_charge = b.dash_charge_active;
                    unsafe { enter_next(actor, ACT_DASH_PIVOT, 4.0, b) };
                    return;
                }
            }

            // beta3.5 Items 5, 6 & `*3`: Dash Charge (`短按 X+A > 长按 A > 点按 A`, L1 NEVER interrupts `A`!):
            let raw_phys = unsafe { Buttons::native(actor) };
            let a_phys_held =
                pad.held(A) || (pad.suppressed && (raw_phys.held & (PadButton::A as u16)) != 0);
            if b.dash_charge_active {
                b.dash_charge_timer = (b.dash_charge_timer + raw_dt).min(300.0);
                // Wait 6f before opening hatch & draining so short `X+A` or crisp tap `A` stays Lv0!
                if b.dash_charge_timer >= 6.0 && a_phys_held && !x_p {
                    if !b.dash_charge_opened {
                        b.dash_charge_opened = true;
                        unsafe {
                            set_hatch(actor, HATCH_OPENING, b);
                            let flame = if b.dash_charge_stage >= 2 {
                                Fx::BurnerFullAccel
                            } else {
                                Fx::BurnerNormal
                            };
                            let _ = fx::start_loop(actor, flame, 1);
                        }
                    }
                    let focus_on = matches!(
                        unsafe { action::ChargeSkill::equipped(actor) },
                        action::ChargeSkill::Focus
                    );
                    let drained = gauge::tick_dash_charge(raw_dt, focus_on, b.dash_charge_fuel_spent);
                    b.dash_charge_fuel_spent += drained;
                    let next_stage = if b.dash_charge_fuel_spent >= 14.95 {
                        3
                    } else if b.dash_charge_fuel_spent >= 9.95 {
                        2
                    } else if b.dash_charge_fuel_spent >= 4.95 {
                        1
                    } else {
                        0
                    };
                    if next_stage > b.dash_charge_stage {
                        b.dash_charge_stage = next_stage;
                        unsafe {
                            let cue = match next_stage {
                                1 => 8,
                                2 => 9,
                                _ => 10,
                            };
                            media::play_common_se(actor, cue);
                            let flash = if next_stage >= 3 {
                                Fx::ChargeFullFlash
                            } else {
                                Fx::ChargeStageFlash
                            };
                            let _ = fx::start_loop(actor, flash, 2);
                            if next_stage >= 2 {
                                let _ = fx::start_loop(actor, Fx::BurnerFullAccel, 1);
                            }
                        }
                    }
                }
                if x_p {
                    // Item 7 & 18: Dash Charge Spinning Combo MV = 1.0 / 1.3 / 1.6 / 2.4x (+ persistent charge VFX)!
                    let stage = b.dash_charge_stage;
                    let mult = match stage {
                        1 => 1.30,
                        2 => 1.60,
                        3.. => 2.40,
                        _ => 1.00,
                    };
                    let vfx_tier = if stage >= 2 {
                        2
                    } else if stage >= 1 {
                        1
                    } else {
                        0
                    };
                    b.dash_charge_active = false;
                    b.dash_charge_opened = false;
                    b.next_mv_mult = mult;
                    b.next_charged_dash_bonus = cd_bonus;
                    b.next_blue_fx = stage >= 1;
                    b.next_dash_charge_release_stage = stage;
                    b.next_charge_vfx_tier = vfx_tier;
                    if unsafe { enter_spin(actor, SpinEntry::Dash, b) } {
                        return;
                    }
                    b.next_mv_mult = 1.0;
                    b.next_charged_dash_bonus = 0;
                    b.next_blue_fx = false;
                    b.next_dash_charge_release_stage = 0;
                    b.next_charge_vfx_tier = 0;
                } else if !a_phys_held {
                    // Item 6, 18 & 22: Dash Charge A2 MV = 1.2 * (1.0 / 1.5 / 2.4 / 3.5x) + Lv3 Hit 2 hitstop 7 + persistent charge VFX!
                    let stage = b.dash_charge_stage;
                    let mult = match stage {
                        1 => 1.50,
                        2 => 2.40,
                        3.. => 3.50,
                        _ => 1.00,
                    };
                    let vfx_tier = if stage >= 2 {
                        2
                    } else if stage >= 1 {
                        1
                    } else {
                        0
                    };
                    b.dash_charge_active = false;
                    b.dash_charge_opened = false;
                    if unsafe { spend_attack(actor, 15.0, b) } {
                        b.next_mv_mult = mult;
                        b.next_charged_dash_bonus = cd_bonus;
                        b.next_blue_fx = stage >= 1;
                        b.next_dash_charge_release_stage = stage;
                        b.next_charge_vfx_tier = vfx_tier;
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 6.0, b) };
                        return;
                    }
                }
            } else if !r_any {
                // Priority 1: Short X+A -> Spinning Combo Slash (`25F`, Lv0)!
                if xa {
                    b.next_charged_dash_bonus = cd_bonus;
                    if unsafe { enter_spin(actor, SpinEntry::Dash, b) } {
                        return;
                    }
                    b.next_charged_dash_bonus = 0;
                }
                // Priority 2/3: A press (or A held from Dash Start) -> Dash Charge (`Hold A > Tap A`)!
                if !xa
                    && (a_p || (b.phase_timer < 6.0 && pad.held(A) && !pad.held(X)))
                    && gauge::can_afford_attack(15.0)
                {
                    b.dash_charge_active = true;
                    b.dash_charge_opened = false;
                    b.dash_charge_timer = 0.0;
                    b.dash_charge_fuel_spent = 0.0;
                    b.dash_charge_stage = 0;
                }
                if !xa && x_p {
                    b.auto_charge_from_charged_dash = false;
                    b.next_charged_dash_bonus = cd_bonus;
                    unsafe { enter_next(actor, ACT_DASH_SLASH, 4.0, b) };
                    return;
                }
                // Keep super-wzk's moving sheathe (`1009`) on `Y` during dash!
                if y_p && unsafe { action::transition_to(actor, 1, 3) } {
                    unsafe { leave_for_ground_action(actor, b) };
                    return;
                }
            }

            if input.stick_strength < STICK_DEADZONE {
                b.dash_stick_idle_frames += raw_dt;
                if b.dash_stick_idle_frames >= 6.0 {
                    unsafe { enter_next(actor, ACT_JET_DASH_BRAKE, 4.0, b) };
                    return;
                }
            } else {
                b.dash_stick_idle_frames = 0.0;
            }
            return;
        }
        ACT_JET_DASH_BRAKE => {
            if b.phase_timer >= 12.0 {
                unsafe { set_hatch(actor, HATCH_CLOSED, b) };
            }
            if frame >= 24.0 {
                if try_art(24.0) {
                    return;
                }
                match cmd {
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_1, 6.0, b) };
                        return;
                    }
                    Buf::A if unsafe { spend_attack(actor, 20.0, b) } => {
                        unsafe { enter_next(actor, ACT_BURST_COMBO, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_DASH_SLASH => {
            // Priority Item 20: Back Avoid -> Stick + X lunge slash boosts forward travel to 1.2x!
            if b.from_back_avoid_lunge && frame < 46.0 {
                unsafe { damp_ground_forward_travel(actor, 1.20, &mut b.prev_pos) };
            } else {
                b.prev_pos = unsafe { Character::from_raw(actor).expect("live hunter").position() };
            }
            if b.entered_as_draw_lunge && frame < 10.0 {
                let raw_b = unsafe { Buttons::native(actor) };
                let r_now = pad.held(R)
                    || pad.pressed(R)
                    || ((raw_b.held | raw_b.pressed) & (R as u16)) != 0;
                let a_now = pad.held(A)
                    || pad.pressed(A)
                    || ((raw_b.held | raw_b.pressed) & (A as u16)) != 0;
                if r_now && a_now && gauge::spend_mobility_fuel(4.0) {
                    b.entered_as_draw_lunge = false;
                    if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
                        b.dash_target_yaw = Some(unsafe { movement::yaw(actor) }.wrapping_sub(rel));
                    }
                    let next_dash = if b.draw_r_was_held || b.sheathed_r_hold_frames >= 8.0 {
                        ACT_CHARGED_DASH_START
                    } else {
                        ACT_DRAW_JET_DASH
                    };
                    unsafe { enter_next(actor, next_dash, 4.0, b) };
                    return;
                }
            }
            once_se(0, 26.0, false, 2);
            once_se(1, 32.0, true, 3);
            // MV 36 * 0.8 = 29!
            once_hit(0, 30.0, l_std, 29, 16.0, 0, 3, false);
            if frame >= 54.0 {
                b.hatch_slot = HATCH_CLOSED;
            } else if frame >= 42.0 {
                unsafe { set_hatch(actor, HATCH_CLOSING, b) };
            }
            if b.auto_charge_from_charged_dash && frame >= 54.0 {
                b.auto_charge_from_charged_dash = false;
                if unsafe { spend_attack(actor, 30.0, b) } {
                    // Charged-Dash Auto-Charge: 1.6x (1.8x Focus), carries additive +15% attack bonus!
                    b.next_charged_dash_bonus = 15;
                    unsafe { enter_charge(actor, false, 1.60, 1.0, true, false, 8.0, b) };
                    return;
                }
            }
            if frame >= 54.0 {
                if try_art(54.0) {
                    return;
                }
                let soft_blend = if frame >= 76.0 { 8.0 } else { 4.0 };
                if x_hold_ready && unsafe { spend_attack(actor, 30.0, b) } {
                    unsafe { enter_charge(actor, false, 1.2, 1.0, false, false, 6.0, b) };
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::A if unsafe { spend_attack(actor, 20.0, b) } => {
                        unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                        return;
                    }
                    Buf::X if !x_still_holding => {
                        if frame <= 98.0 {
                            unsafe { enter_next(actor, ACT_COMBO_2_FROM_DASH, soft_blend, b) };
                        } else {
                            unsafe { enter_next(actor, ACT_COMBO_1, 8.0, b) };
                        }
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_HYPER_DASH_SLASH => {
            if mf.blend <= 0.0 {
                unsafe { b.spin_turn.update(actor, frame) };
                // Priority Item 4: Allow gentle continuous left-stick curve steering throughout Spinning Combo!
                if frame < 96.0 {
                    unsafe { snap_turn_clamped_camera(actor, 0x00C0) };
                }
            }
            // Item 3: Ledge-crossing airborne floor/drop follower — crosses ledges up & down smoothly
            // and NEVER triggers GU's native ledge-jump animation or interruption!
            let spin_step = unsafe {
                step_spin_ledge_cross(
                    actor,
                    b.prev_pos,
                    b.hyper_half_dist && frame <= 105.0,
                    &mut b.air_vel_y,
                    dt,
                )
            };
            b.prev_pos = spin_step.pos;
            b.spin_grounded = spin_step.grounded;
            once_se(0, 16.0, true, 1);
            once_se(1, 36.0, false, 2);
            once_se(2, 50.0, true, 6);
            once_se(3, 86.0, true, 7);
            // v1.4 Edition 3: Spinning Combo (`1414`) 6-hit axe-tracking cadence:
            // - Hit 1 (`axe_m1_120`,    1.2x):  f18..29 (`dur=11.0`), hitstop 4, MV 33
            // - Hit 2 (`axe_heavy_135`, 1.35x): f18..25 (`dur=7.0`),  hitstop 0, MV 12
            // - Hit 3 (`axe_m1_120`,    1.2x):  f50..63 (`dur=13.0`), hitstop exact_frames(2), MV 25
            // - Hit 4 (`axe_heavy_135`, 1.35x): f50..58 (`dur=8.0`),  hitstop 0, MV 8
            // - Hit 5 (`axe_m1_120`,    1.2x):  f69..78 (`dur=9.0`),  hitstop 7 (heavy), MV 52
            // - Hit 6 (`axe_m3_half`,   0.5x):  f78..90 (`dur=12.0`), hitstop 3, MV 10
            once_hit(0, 18.0, media::SHAPE_AXE_M1_120, 33, 11.0, 0, 4, false);
            once_hit(1, 18.0, media::SHAPE_AXE_HEAVY_135, 12, 7.0, 8, 0, true);
            once_hit(
                2,
                50.0,
                media::SHAPE_AXE_M1_120,
                25,
                13.0,
                0,
                hitstop::exact_frames(2),
                false,
            );
            once_hit(3, 50.0, media::SHAPE_AXE_HEAVY_135, 8, 8.0, 10, 0, true);
            once_hit(4, 69.0, media::SHAPE_AXE_M1_120, 52, 9.0, 0, 7, false);
            once_hit(5, 78.0, media::SHAPE_AXE_M3_HALF, 10, 12.0, 18, 3, false);
            if frame < 95.0 {
                b.hatch_slot = HATCH_STATIC_OPEN;
            } else if frame < 107.0 {
                unsafe { set_hatch(actor, HATCH_CLOSING, b) };
            } else {
                b.hatch_slot = HATCH_CLOSED;
            }
            // Item 18: Stop carried dorsal burner once Spinning Combo finishes so particles fade out!
            if b.charge_vfx_tier != 0 && !b.charge_vfx_stopped && frame >= 104.0 {
                b.charge_vfx_stopped = true;
                unsafe { fx::stop_burner(actor) };
            }

            if frame >= 104.0 && b.spin_grounded {
                if try_art(104.0) {
                    return;
                }
                // Hold A (priority!) -> A1 (`20F`, Item 9), Tap A -> A2 (`15F`)!
                if a_hold_ready && unsafe { spend_attack(actor, 20.0, b) } {
                    unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::A if !a_still_holding && unsafe { spend_attack(actor, 15.0, b) } => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 8.0, b) };
                        return;
                    }
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_2, 8.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll => {
                        unsafe { action::start_weapon_state(actor) };
                        if unsafe { try_roll_cancel(actor, b) } {
                            return;
                        }
                    }
                    _ => {}
                }
            }
        }
        ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO => {
            // beta3.4 Charge & Special Charge:
            // - Special Charge (`b.charge_from_neutral_xa`): CANNOT be interrupted during startup (`sub_phase == 0`)!
            //   Once charging (`sub_phase == 1`), ONLY 4 interrupts: `X`->X1, `A`->A1, `B`->Roll (locks re-arm!), `R1`->Spinning Burst!
            // - Regular Charge: `B` roll cancel anytime; at Full Charge (or Auto-Charge) tap `R1` OR `R2` -> Spinning Burst!
            if !b.charge_from_neutral_xa
                && (cmd == Buf::Roll || (pad.pressed(B) && !pad.held(R)))
                && unsafe { try_roll_cancel(actor, b) }
            {
                gauge::set_charge_primed_spin(false);
                return;
            }
            if b.charge_from_neutral_xa && b.sub_phase == 1 && !pad.suppressed {
                // Priority Item 5: 4 explicit interrupts after Special Charge stance completes!
                if pad.pressed(B) && !pad.held(R) {
                    b.special_charge_rearm_lock = true;
                    gauge::set_charge_primed_spin(false);
                    if unsafe { try_roll_cancel(actor, b) } {
                        return;
                    }
                }
                if pad.pressed(X) && !pad.held(R) {
                    // Item 20: Special Charge `X` interrupt -> X3 (`1403`) starting at `0.4s` (`24.0f`)
                    // with `next_combo3_left_hand = true` + 8f blend so the axe stays locked to Left Hand (`joint 8`)
                    // with ZERO hand-swap teleportation!
                    b.special_charge_rearm_lock = true;
                    gauge::set_charge_primed_spin(false);
                    b.next_combo3_left_hand = true;
                    b.next_combo3_start_override = 24.0;
                    unsafe { enter_next(actor, ACT_COMBO_3, 8.0, b) };
                    return;
                }
                if pad.pressed(A) && !pad.held(R) && unsafe { spend_attack(actor, 20.0, b) } {
                    b.special_charge_rearm_lock = true;
                    gauge::set_charge_primed_spin(false);
                    unsafe { enter_next(actor, ACT_BURST_COMBO, 6.0, b) };
                    return;
                }
            }

            // beta3.9 Special Charge (`charge_from_neutral_xa`):
            // - Default: Fuel +5/+10/+15/s (Lv1/2/3, max 100), Accel -3.2/-8/-12/s (Lv1/2/3, min 0).
            // - Reverse (`Y` pre-held during startup OR held during charge):
            //   Fuel -5/-10/-15/s (Lv1/2/3, min 0), Accel +3.2/+8/+12/s (Lv1/2/3, max 100)!
            if b.charge_from_neutral_xa {
                let raw_y_held =
                    ((unsafe { Buttons::native(actor) }.held) & (PadButton::Y as u16)) != 0
                        || pad.held(Y);
                if b.sub_phase == 0 && raw_y_held {
                    b.special_charge_reverse_y = true;
                }
                if b.charge_hatch_opened {
                    let reverse_y = b.special_charge_reverse_y || raw_y_held;
                    let (depleted, oh_ended, y_drained) =
                        gauge::tick_special_charge(raw_dt, b.charge_stage, reverse_y);
                    if y_drained {
                        b.special_charge_y_drained = true;
                    }
                    if depleted {
                        b.special_charge_accel_depleted = true;
                    }
                    if oh_ended {
                        unsafe {
                            media::play_common_se(actor, media::SE_OVERHEAT_WARN_SOFT);
                        }
                        b.overheat_was_drawn = false;
                    }
                }
            }

            // Unified Spinning Burst conversion: tap `R1` or `R2` during Full Charge (or Charged-Dash Auto-Charge)!
            // (For Special Charge entered via `L2+R2`, `R1` tap converts; `R2` tap also works if released/re-tapped.)
            let fa_eligible = gauge::can_activate_full_accel() || gauge::is_full_accel(actor);
            let r12_convert_press = if b.charge_from_neutral_xa {
                pad.pressed(R)
            } else {
                pad.pressed(R) || pad.pressed(Zr)
            };
            if fa_eligible && !pad.suppressed && !b.charge_convert_spinning && r12_convert_press {
                if b.charge_full_ready || b.charge_auto_release {
                    b.charge_convert_spinning = true;
                    gauge::set_charge_primed_spin(true);
                    unsafe {
                        media::play_common_se(actor, 17);
                        let _ = fx::start_loop(actor, Fx::ChargeFullFlash, 2);
                        if b.charge_hatch_opened {
                            let _ = fx::start_loop(actor, Fx::BurnerFullAccel, 1);
                        }
                    }
                }
            }

            let c_mult = b.charge_speed_mult;
            let crouch_frame = if id == ACT_BURST_CHARGE_COMBO {
                30.0
            } else {
                52.0
            };

            if b.sub_phase == 0 {
                if !b.charge_hatch_opened && frame >= crouch_frame {
                    b.charge_hatch_opened = true;
                    b.charge_stage = 0;
                    unsafe {
                        // beta3.5 `*3`: Unified Charge VFX across Normal & Full Accel (NEVER override Stage 0/1 with blue!)
                        set_hatch(actor, HATCH_OPENING, b);
                        let _ = fx::start_loop(actor, Fx::ChargeNormal, 0);
                        let flame = if b.charge_convert_spinning {
                            Fx::BurnerFullAccel
                        } else {
                            Fx::BurnerNormal
                        };
                        let _ = fx::start_loop(actor, flame, 1);
                    }
                }
                if b.charge_hatch_opened
                    && b.hatch_slot == HATCH_OPENING
                    && frame >= crouch_frame + 11.0
                {
                    b.hatch_slot = HATCH_STATIC_OPEN;
                }
                if mf.complete() {
                    b.sub_phase = 1;
                    b.phase_timer = 0.0;
                    b.charge_loop_timer = 0.0;
                    if !b.charge_hatch_opened {
                        b.charge_hatch_opened = true;
                        b.charge_stage = 0;
                        unsafe {
                            set_hatch(actor, HATCH_STATIC_OPEN, b);
                            let _ = fx::start_loop(actor, Fx::ChargeNormal, 0);
                            let flame = if b.charge_convert_spinning {
                                Fx::BurnerFullAccel
                            } else {
                                Fx::BurnerNormal
                            };
                            let _ = fx::start_loop(actor, flame, 1);
                        }
                    } else {
                        b.hatch_slot = HATCH_STATIC_OPEN;
                    }
                    // Item 5: Focus (`b.charge_focus_mult`) applies ONLY once charging begins (`sub_phase == 1`),
                    // NEVER during startup (`sub_phase == 0`) and NEVER on Special Charge (`charge_focus_mult == 1.0`)!
                    let rate = c_mult * b.charge_focus_mult * gauge::speed_rate();
                    unsafe { apply_motion_rate(actor, rate, b) };
                    if unsafe { b.cursor.play(actor, 1419, 0.0, 2.0) }.is_none() {
                        b.next_charge_release_level = 0;
                        b.next_mv_mult = b.charge_mv_mult;
                        unsafe { enter_next(actor, ACT_FULL_BURST, 2.0, b) };
                        return;
                    }
                    unsafe { apply_motion_rate(actor, rate, b) };
                }
                return;
            }

            b.hatch_slot = HATCH_STATIC_OPEN;
            b.charge_loop_timer += raw_dt * b.current_rate;
            // 4-stage Charge timings (`0 -> 1 @ 20f -> 2 @ 44f -> 3 @ 70f`, scaled by c_mult + Focus + FA!)
            if b.charge_stage < 1 && b.charge_loop_timer >= 20.0 {
                b.charge_stage = 1;
                unsafe {
                    media::play_common_se(actor, 8);
                    let _ = fx::start_loop(actor, Fx::ChargeStageFlash, 2);
                    let _ = fx::start_loop(actor, Fx::BurnerNormal, 1);
                }
            }
            if b.charge_stage < 2 && b.charge_loop_timer >= 44.0 {
                b.charge_stage = 2;
                unsafe {
                    media::play_common_se(actor, 9);
                    let _ = fx::start_loop(actor, Fx::ChargeStageFlash, 2);
                    let _ = fx::start_loop(actor, Fx::BurnerFullAccel, 1);
                }
            }
            if !b.charge_full_ready && b.charge_loop_timer >= 70.0 {
                b.charge_full_ready = true;
                b.charge_stage = 3;
                unsafe {
                    media::play_common_se(actor, 10);
                    let _ = fx::start_loop(actor, Fx::ChargeFullFlash, 2);
                    let _ = fx::start_loop(actor, Fx::BurnerFullAccel, 1);
                }
            }

            let holding_special = b.charge_from_neutral_xa && pad.held(Zl) && pad.held(Zr);
            let button_released = if b.charge_from_neutral_xa {
                !pad.suppressed && !holding_special
            } else {
                !pad.suppressed && !pad.held(X) && !pad.held(A)
            };
            let should_unleash = if b.charge_auto_release {
                b.charge_full_ready
                    || (!pad.suppressed
                        && b.charge_loop_timer >= 14.0
                        && (pad.pressed(X) || pad.pressed(A)))
            } else {
                // Special Charge: tapping R1 at Full Charge immediately interrupts into Spinning Burst (Item 5);
                // Regular Charge: tapping R1/R2 primes Spinning Burst and unleashes on release!
                (b.charge_from_neutral_xa
                    && b.charge_full_ready
                    && b.charge_convert_spinning
                    && pad.pressed(R))
                    || (b.charge_loop_timer >= 6.0 && button_released)
            };

            if should_unleash {
                gauge::set_charge_primed_spin(false);
                if b.charge_convert_spinning && b.charge_full_ready {
                    let outcome = gauge::spend_spinning_burst_accel(true);
                    if outcome != gauge::SpinSpendOutcome::Denied {
                        // Item 15: Spinning Burst NEVER receives charge MV bonus (1.00x normal, 0.70x Overburn);
                        // ONLY benefits from Charged Dash +15% panel & Full Accel buffs!
                        b.next_mv_mult = if outcome == gauge::SpinSpendOutcome::Overburn {
                            0.70
                        } else {
                            1.00
                        };
                        b.next_charged_dash_bonus = b.charge_carried_dash_bonus;
                        // Item 18: Keep dorsal blue flame through Spinning Burst until end!
                        b.next_charge_vfx_tier = 2;
                        unsafe { enter_next(actor, ACT_SPINNING_BURST, 4.0, b) };
                        return;
                    }
                }
                // Special Charge release costs 30 Fuel (CANNOT bypass Overheat!).
                // If Fuel was lowered below 30 (even to 0) by holding `Y`, releasing STILL fires
                // `ACT_FULL_BURST` as an Overheat Loan (`贷款发动` -> enters 15s Overheat penalty)!
                if b.charge_from_neutral_xa
                    && !unsafe { spend_special_charge_attack(actor, 30.0, b) }
                {
                    unsafe {
                        fx::stop_for(actor);
                        if !gauge::local_overheated() {
                            set_hatch(actor, HATCH_CLOSING, b);
                        }
                    }
                    b.cursor = ActionCursor::EMPTY;
                    sync_local_snap(b);
                    unsafe { action::finish_weapon_state_with_blend(actor, 8) };
                    return;
                }
                let stage = b.charge_stage.min(3);
                // Item 23: Charge & Special Charge MV mults: 0->1.00, 1->1.05, 2->1.10, 3->1.20!
                let stage_mult = if b.charge_from_neutral_xa && b.special_charge_accel_depleted {
                    0.50 // Special Charge depleted Accel -> 0.5x of Lv0!
                } else {
                    match stage {
                        0 => 1.00,
                        1 => 1.05,
                        2 => 1.10,
                        _ => 1.20,
                    }
                };
                b.next_charge_release_level = stage;
                b.next_mv_mult = b.charge_mv_mult * stage_mult;
                b.next_charged_dash_bonus = b.charge_carried_dash_bonus;
                // Item 18: Preserve dorsal flame through Full Burst release!
                b.next_charge_vfx_tier = if b.charge_hatch_opened {
                    if stage >= 2 { 2 } else { 1 }
                } else {
                    0
                };
                unsafe { enter_next(actor, ACT_FULL_BURST, 2.0, b) };
                return;
            }
            return;
        }
        ACT_FULL_BURST => {
            if (45.0..=112.0).contains(&frame) {
                unsafe { movement::grant_evade_invulnerability(actor, 6.0) };
            }
            // Edition 2:
            // - Hit 0 (`f18`): almost zero hitstop (`hitstop::exact_frames(2)`).
            // - Hit 1 (`f48`): matches old Hit 0 (`hitstop = 3`).
            // - Hit 2 (`f104`): keeps heavy finisher hitstop (`7`).
            // - Hitstop-synced VFX: S2 fires at `frame >= 48.0`, S3 fires at `frame >= 100.0`, so
            //   hitstop NEVER desyncs Swing 2 / Swing 3 VFX from the axe!
            once_se(0, 16.0, false, 4);
            once_se(1, 50.0, true, 14);
            once_se(2, 98.0, true, 13);
            once_se(3, 104.0, true, 12);
            // v1.4 Balance & Hitboxes:
            // - Hit 0 (`f18..32`): MV 29 -> 19, `SHAPE_FB_SWING1` (0.6x), almost no hitstop (`exact_frames(2)`).
            // - Hit 1 (`f48..62`): MV 58 -> 28, `SHAPE_FB_SWING2` (0.6x), hitstop `3` (matches old Hit 0).
            // - Hit 2 (`f103..117`): MV 76 -> 120, `SHAPE_FB_SWING3` (0.75x on joint 8, tracks axe head!), hitstop `7`.
            once_hit(0, 18.0, media::SHAPE_FB_SWING1, 19, 14.0, 10, hitstop::exact_frames(2), false);
            once_hit(1, 48.0, media::SHAPE_FB_SWING2, 28, 14.0, 25, 3, false);
            once_hit(2, 103.0, media::SHAPE_FB_SWING3, 120, 14.0, 35, 7, true);
            // v1.4 Edition 2: Give 3rd slash (`f96..118`) weighty pacing (`0.85x`) so the flip-slam
            // never rushes past too fast (especially under Full Accel), returning to 1.0x afterwards!
            let target_fb_rate = if (96.0..118.0).contains(&frame) {
                0.85 * gauge::speed_rate()
            } else {
                gauge::speed_rate()
            };
            if (b.current_rate - target_fb_rate).abs() > 0.01 {
                unsafe { apply_motion_rate(actor, target_fb_rate, b) };
            }
            if frame < 130.0 {
                b.hatch_slot = HATCH_STATIC_OPEN;
            } else if frame < 142.0 {
                // Item 18: Stop dorsal burner as hatch closes so particles fade smoothly!
                if b.charge_vfx_tier != 0 && !b.charge_vfx_stopped {
                    b.charge_vfx_stopped = true;
                    unsafe { fx::stop_burner(actor) };
                }
                if !gauge::local_overheated() {
                    unsafe { set_hatch(actor, HATCH_CLOSING, b) };
                }
            } else if !gauge::local_overheated() {
                b.hatch_slot = HATCH_CLOSED;
            }
            if frame >= 152.0 && cmd == Buf::Roll && unsafe { try_roll_cancel(actor, b) } {
                return;
            }
            if frame >= 172.0 {
                if try_art(172.0) {
                    return;
                }
                // Hold A (priority!) -> A1 (`20F`, Item 9), Tap A -> A2 (`15F`)!
                if a_hold_ready && unsafe { spend_attack(actor, 20.0, b) } {
                    unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    // Post-Full-Burst `X` -> X2, Tap `A` -> A2 (15 Fuel)!
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_2, 8.0, b) };
                        return;
                    }
                    Buf::A if !a_still_holding && unsafe { spend_attack(actor, 15.0, b) } => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 8.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_BACK_AVOID => {
            // beta3.8 Item 3: True 1:1 physical Y-axis collision (terrain + hurtbox) following `1421`'s exact
            // parabolic arc (`f16..68`, peak `+201.65 cm`), with 100.000% untouched visual pose/height/travel!
            // - `sub_phase == 0`: Grounded takeoff windup (`f < 16.0`).
            // - `sub_phase == 1`: True airborne parabolic arc (`f16..68`) + seamless gravity fall off high
            //   cliffs (`f >= 68`) via `movement::step_back_avoid_airborne` (NEVER triggers any ledge jump!).
            // - `sub_phase == 2`: Grounded recovery after touching flat ground or a high ledge top.
            if b.sub_phase == 0 {
                if b.ukemi_short_back_avoid && frame < 45.0 {
                    unsafe { damp_ground_forward_travel(actor, 0.70, &mut b.prev_pos) };
                } else {
                    b.prev_pos = unsafe { Character::from_raw(actor).expect("live hunter").position() };
                }
                if frame >= 16.0 {
                    b.sub_phase = 1;
                    b.back_avoid_lift_applied = 0.0;
                    b.air_vel_y = 0.0;
                    unsafe {
                        action::start_airborne_weapon_state(actor);
                        // Clear persistent airborne super-armor bit (matches Tonfa) so Back Avoid keeps its
                        // exact authored i-frames (`0..45f`) and super-armor (`f >= 24.0`).
                        let flags = (actor + 10057) as *mut u8;
                        flags.write(flags.read() & !0x40);
                    }
                }
            }
            if b.sub_phase == 1 {
                if b.ukemi_short_back_avoid && frame < 45.0 {
                    let mut p = b.prev_pos;
                    unsafe { damp_ground_forward_travel(actor, 0.70, &mut p) };
                }
                let delta_y = if frame < 68.0 {
                    let target_lift = back_avoid_lift(frame);
                    let dy = target_lift - b.back_avoid_lift_applied;
                    b.back_avoid_lift_applied = target_lift;
                    if dt > 0.001 {
                        b.air_vel_y = (dy / dt).clamp(-13.5, 24.0);
                    }
                    dy
                } else {
                    b.air_vel_y = (b.air_vel_y - 0.85 * dt).max(-13.5);
                    b.air_vel_y * dt
                };
                let step = unsafe {
                    step_back_avoid_airborne(actor, b.prev_pos, delta_y, frame >= 42.0)
                };
                b.prev_pos = step.pos;
                if step.landed {
                    b.sub_phase = 2;
                    b.air_vel_y = 0.0;
                    if crate::party::is_local_player(actor) {
                        BACK_AVOID_CAM.with(|c| {
                            if c.actor == actor {
                                c.airborne = false;
                            }
                        });
                    }
                    unsafe { action::start_weapon_state(actor) };
                }
            } else if b.sub_phase == 2 {
                if b.ukemi_short_back_avoid && frame < 45.0 {
                    unsafe { damp_ground_forward_travel(actor, 0.70, &mut b.prev_pos) };
                } else {
                    b.prev_pos = unsafe { Character::from_raw(actor).expect("live hunter").position() };
                }
                let h_above = unsafe { movement::height_above_floor(actor) };
                if h_above > 6.0 {
                    unsafe { movement::displace_vertical(actor, -(10.0 * dt).min(h_above)) };
                }
            }
            if frame >= 24.0 {
                unsafe { hunter::grant_super_armor(actor, 8.0) };
            }
            // Aligned to 1421 peak f15; MVs (32, 26)*0.8 = (26, 21)!
            // Stagger clean native Back Avoid blast (`cue 1`) at `f = 2` away from `f = 0` hatch-open!
            once_se(2, 2.0, true, 1);
            once_se(0, 12.0, false, 3);
            once_se(1, 15.0, true, 6);
            once_hit(0, 14.0, l_std, 26, 12.0, 10, 3, false);
            once_hit(1, 16.0, media::SHAPE_HEAVY_SHOT, 21, 12.0, 10, 3, true);
            if frame >= 76.0 && b.sub_phase != 1 {
                if try_art(76.0) {
                    return;
                }
                // Hold A (priority!) -> A1 (`20F`, Item 9), Tap A -> A2 (`15F`)!
                if a_hold_ready && unsafe { spend_attack(actor, 20.0, b) } {
                    unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                    return;
                }
                match cmd {
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    // Priority Item 20: Back Avoid -> Stick + X forward lunge slash (1.2x distance, 60° max, 18/23/28f i-frames)!
                    Buf::X => {
                        b.auto_charge_from_charged_dash = false;
                        b.next_from_back_avoid_lunge = true;
                        unsafe { enter_next(actor, ACT_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::A if !a_still_holding && unsafe { spend_attack(actor, 15.0, b) } => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 8.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_JET_JUMP => {
            // beta3.5 Item 4: Inherited Dash Charge automatically continues mid-air WITHOUT holding `A`!
            if b.dash_charge_active && b.sub_phase < 2 {
                unsafe { advance_auto_dash_charge(actor, raw_dt, b) };
            }
            // beta3.5 Item 8: Ledge-drop Jet Jump sustains unbreakable super armor throughout the jump!
            if b.ledge_jump_mode != 0 {
                unsafe { hunter::grant_super_armor(actor, 16.0) };
            }
            match b.sub_phase {
                0 => {
                    // beta3.9 Items 1 & 3: Force strict edge protection throughout `1021` windup on
                    // ledge-drop Jet Jumps so GU can NEVER interrupt `ACT_JET_JUMP` with a platform jump!
                    if b.ledge_jump_mode != 0 {
                        unsafe {
                            damp_ground_forward_travel(actor, 0.0, &mut b.prev_pos);
                            movement::keep_upright(actor);
                        }
                    }
                    if (b.cursor.se_mask & 1) == 0 && frame >= 12.0 {
                        b.cursor.se_mask |= 1;
                        unsafe { media::play_common_se(actor, 2) }; // `acaxe_com_bomjamp`
                    }
                    if mf.complete() {
                        b.sub_phase = 1;
                        b.phase_timer = 0.0;
                        b.air_lockout_timer = 0.0;
                        b.cursor.air_queued_cmd = 0;
                        b.cursor.clear_branch();
                        b.hatch_slot = HATCH_STATIC_OPEN;
                        // beta3.5 4-tier Full Accel Jump Height: 1.00 / 1.02 / 1.05 / 1.10 / 1.20x (vy ~ sqrt(h))!
                        let base_vy = 31.305 * libm::sqrtf(gauge::jump_height_mult());
                        // Ledge drop-off height: 0.7x (normal dash) / 0.6x (charged dash)!
                        b.air_vel_y = match b.ledge_jump_mode {
                            1 => base_vy * 0.8367,
                            2 => base_vy * 0.7746,
                            _ => base_vy,
                        };
                        unsafe {
                            action::start_airborne_weapon_state(actor);
                            media::play_common_se(actor, 6);
                        }
                        if unsafe { b.cursor.play(actor, 1022, 0.0, 4.0) }.is_none() {
                            unsafe { action::finish_weapon_state_with_blend(actor, 8) };
                        }
                    }
                    return;
                }
                1 => {
                    b.hatch_slot = HATCH_STATIC_OPEN;
                    b.air_lockout_timer += raw_dt;
                    unsafe { steer_towards_stick(actor, 0x0034) };
                    // beta3.5 Item 8: Ledge-drop fall speed 0.8x/0.7x, horizontal speed 1.5x/1.7x!
                    let (fall_mult, fwd_mult) = match b.ledge_jump_mode {
                        1 => (0.80, 1.50),
                        2 => (0.70, 1.70),
                        _ => (1.00, 1.00),
                    };
                    let gravity = if b.air_vel_y > 0.0 {
                        -0.95
                    } else {
                        -0.58 * fall_mult
                    };
                    let step = unsafe {
                        movement::advance_airborne(
                            actor,
                            [0.0, b.air_vel_y, 0.0],
                            [0.0, gravity, 0.0],
                            [10.5 * fwd_mult * dt, 0.0],
                            (b.phase_timer > 18.0 && b.air_vel_y < 0.0).then_some(22.0),
                        )
                    };
                    b.air_vel_y = if step.velocity[1] < 0.0 {
                        step.velocity[1].max(-11.0 * fall_mult)
                    } else {
                        step.velocity[1]
                    };

                    if pad.dash_slash_pressed() || cmd == Buf::Dash(DashAttack::Slash) {
                        b.cursor.air_queued_cmd = 3; // Air Dash Slash (`Stick + R + X`, 10 Fuel)
                        b.cursor.clear_branch();
                    } else if matches!(cmd, Buf::A | Buf::BackAvoid) || pad.pressed(A) {
                        b.cursor.air_queued_cmd = 2; // Air A (`A` / `R+A`, 25 Fuel)
                        b.cursor.clear_branch();
                    } else if cmd == Buf::X || (pad.pressed(X) && !pad.held(R)) {
                        b.cursor.air_queued_cmd = 1; // Air X (`X`, 0 Fuel)
                        b.cursor.clear_branch();
                    }

                    if b.air_lockout_timer >= 30.0 && b.cursor.air_queued_cmd != 0 {
                        let queued = b.cursor.air_queued_cmd;
                        b.cursor.air_queued_cmd = 0;
                        let attack = match queued {
                            3 => ACT_AIR_DASH_SLASH,
                            2 => ACT_BURST_FALL_LOOP,
                            _ => ACT_DASH_FALL,
                        };
                        if unsafe { enter_air_attack(actor, attack, b) } {
                            return;
                        }
                    }

                    let max_air_time = if b.ledge_jump_mode != 0 { 240.0 } else { 130.0 };
                    if step.landed || b.phase_timer >= max_air_time {
                        // beta3.5: Landing ALWAYS interrupts any unspent Dash Charge, plays GU native
                        // hunter landing SFX (`ContactSound::Footstep(3)`), and enters normal landing `1023`!
                        b.dash_charge_active = false;
                        b.dash_charge_opened = false;
                        b.dash_charge_stage = 0;
                        b.dash_charge_fuel_spent = 0.0;
                        b.ledge_land_resume = if b.ledge_jump_mode != 0
                            && input.stick_strength >= STICK_DEADZONE
                        {
                            b.ledge_jump_mode
                        } else {
                            0
                        };
                        b.ledge_jump_mode = 0;
                        SNAP_LEDGE_JUMP[snap_slot_for(actor)].store(0, Ordering::Relaxed);
                        b.sub_phase = 2;
                        b.phase_timer = 0.0;
                        b.air_vel_y = 0.0;
                        b.cursor.air_queued_cmd = 0;
                        unsafe {
                            fx::stop_for(actor);
                            if let Some(h) = Hunter::from_raw(actor) {
                                h.play_contact_sound(ContactSound::Footstep(3));
                            }
                            set_hatch(actor, HATCH_CLOSING, b);
                            action::start_weapon_state(actor);
                        }
                        if unsafe { b.cursor.play(actor, 1023, 0.0, 4.0) }.is_none() {
                            unsafe { action::finish_weapon_state_with_blend(actor, 8) };
                        }
                    }
                    return;
                }
                _ => {
                    if b.phase_timer >= 12.0 {
                        b.hatch_slot = HATCH_CLOSED;
                    }
                    // beta3.5 Item 8: Ledge-drop Jet Jump landing recovery cancel into FREE (0F) Dash Start!
                    // - Normal Dash (`1`): cancels `1023` immediately (`phase_timer >= 0.0`)!
                    // - Charged Dash (`2`): cancels `1023` at `0.2s` (`phase_timer >= 12.0`)!
                    if b.ledge_land_resume != 0 {
                        if input.stick_strength < STICK_DEADZONE {
                            b.ledge_land_resume = 0;
                        } else if (b.ledge_land_resume == 1)
                            || (b.ledge_land_resume == 2 && b.phase_timer >= 12.0)
                        {
                            let mode = b.ledge_land_resume;
                            b.ledge_land_resume = 0;
                            if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
                                b.dash_target_yaw =
                                    Some(unsafe { movement::yaw(actor) }.wrapping_sub(rel));
                            }
                            let next_dash = if mode == 2 {
                                ACT_CHARGED_DASH_START
                            } else {
                                ACT_JET_DASH_START
                            };
                            unsafe { enter_next(actor, next_dash, 4.0, b) };
                            return;
                        }
                    }
                    if frame >= 20.0 {
                        match cmd {
                            Buf::X => {
                                unsafe { enter_next(actor, ACT_COMBO_1, 6.0, b) };
                                return;
                            }
                            Buf::A if unsafe { spend_attack(actor, 20.0, b) } => {
                                unsafe { enter_next(actor, ACT_BURST_COMBO, 6.0, b) };
                                return;
                            }
                            Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                            Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                                unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                                return;
                            }
                            Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                                unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                                return;
                            }
                            Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                                unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                                return;
                            }
                            Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                                unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                                return;
                            }
                            Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                            _ => {}
                        }
                    }
                }
            }
        }
        ACT_DASH_FALL => {
            if b.sub_phase == 0 {
                unsafe { steer_towards_stick(actor, 0x0034) };
                // Edition 3: Air Slash X (`R+B` Jet Jump Air X, ledge Air X, & Air Draw Slash X) ALWAYS deals
                // `45 / 60 / 75 / 90` mount buildup + GU native yellow vertical mount flash (`f10..32` mid-air
                // AND `f40..54` early-landing fallback if the hunter lands before f10)!
                once_se(0, 16.0, false, 2);
                if (b.cursor.hit_mask & 1) == 0 && frame >= 10.0 {
                    b.cursor.hit_mask |= 1;
                    let mv = scale_mv(34, mv_mult);
                    unsafe {
                        media::submit_strike_tagged(
                            actor,
                            l_std,
                            mv,
                            bonus,
                            0.0,
                            22.0,
                            12,
                            4,
                            false,
                            b.dash_fall_mount_val,
                        );
                    }
                }
                let step = unsafe {
                    movement::advance_airborne(
                        actor,
                        [0.0, b.air_vel_y, 0.0],
                        [0.0, -0.73, 0.0],
                        [7.5 * dt, 0.0],
                        Some(22.0),
                    )
                };
                b.air_vel_y = step.velocity[1];
                if step.landed || b.phase_timer >= 120.0 {
                    b.sub_phase = 1;
                    b.phase_timer = 0.0;
                    b.air_vel_y = 0.0;
                    b.air_charge_stage = 0;
                    if b.charge_vfx_tier != 0 && !b.charge_vfx_stopped {
                        b.charge_vfx_stopped = true;
                        unsafe { fx::stop_burner(actor) };
                    }
                    unsafe {
                        set_hatch(actor, HATCH_CLOSING, b);
                        action::start_weapon_state(actor);
                    }
                    if unsafe { b.cursor.play(actor, 1401, 40.0, 6.0) }.is_none() {
                        unsafe { action::finish_weapon_state_with_blend(actor, 8) };
                    }
                }
                return;
            }
            if b.phase_timer >= 12.0 {
                b.hatch_slot = HATCH_CLOSED;
            }
            if (b.cursor.hit_mask & 1) == 0 && frame >= 40.0 {
                b.cursor.hit_mask |= 1;
                let mv = scale_mv(34, mv_mult);
                unsafe {
                    media::submit_strike_tagged(
                        actor,
                        l_std,
                        mv,
                        bonus,
                        0.0,
                        14.0,
                        12,
                        4,
                        false,
                        b.dash_fall_mount_val,
                    );
                }
            }
            if frame >= 48.0 {
                if try_art(48.0) {
                    return;
                }
                let soft_blend = if frame >= 74.0 { 8.0 } else { 4.0 };
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::A if unsafe { spend_attack(actor, 20.0, b) } => {
                        unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                        return;
                    }
                    Buf::X if !x_still_holding => {
                        unsafe { enter_next(actor, ACT_COMBO_2, soft_blend, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_AIR_DASH_SLASH => {
            // Finish the spin while starting the descent, then use the
            // airborne loop's settled pose until GU detects actual contact.
            if b.sub_phase == 0 || b.sub_phase == 2 {
                b.hatch_slot = HATCH_STATIC_OPEN;
                if b.sub_phase == 0 {
                    // v1.4 Edition 2: Air Dash Slash (`1451`) axe-tracking 0.5x hitboxes:
                    // - Hit 1 (`axe_m1_half`):   f24..38 (`dur=14.0`), hitstop 3, MV 36
                    // - Hit 2 (`axe_shot_half`): f24..34 (`dur=10.0`), hitstop 0, MV 15
                    once_se(0, 14.0, false, 2);
                    once_se(1, 20.0, true, 6);
                    once_hit(0, 24.0, media::SHAPE_AXE_M1_HALF, 36, 14.0, 10, 3, false);
                    once_hit(1, 24.0, media::SHAPE_AXE_SHOT_HALF, 15, 10.0, 12, 0, true);
                }
                let fwd_speed = if b.sub_phase == 0 && frame < 46.0 {
                    9.0 * dt
                } else {
                    4.78 * dt
                };
                let descending = b.sub_phase == 2 || frame >= 68.0 || mf.complete();
                let (vel_y, grav_y, land_probe) = if descending {
                    (b.air_vel_y, -0.58, Some(0.0))
                } else {
                    (0.0, 0.0, None)
                };
                let step = unsafe {
                    movement::advance_airborne(
                        actor,
                        [0.0, vel_y, 0.0],
                        [0.0, grav_y, 0.0],
                        [fwd_speed, 0.0],
                        land_probe,
                    )
                };
                b.air_vel_y = step.velocity[1].max(-10.5);
                if step.landed {
                    // An airborne repeat must not become a ground attack on touchdown.
                    if b.cursor.buf_cmd == Buf::Dash(DashAttack::Slash) {
                        b.cursor.clear_branch();
                    }
                    b.sub_phase = 1;
                    b.phase_timer = 0.0;
                    b.air_vel_y = 0.0;
                    b.air_charge_stage = 0;
                    b.cursor.air_queued_cmd = 0;
                    if b.charge_vfx_tier != 0 && !b.charge_vfx_stopped {
                        b.charge_vfx_stopped = true;
                        unsafe { fx::stop_burner(actor) };
                    }
                    unsafe {
                        set_hatch(actor, HATCH_CLOSING, b);
                        action::start_weapon_state(actor);
                        if b.cursor.play(actor, 1023, 0.0, 6.0).is_none() {
                            action::finish_weapon_state_with_blend(actor, 8);
                        } else {
                            apply_motion_rate(actor, gauge::speed_rate(), b);
                        }
                    }
                    return;
                }

                if matches!(cmd, Buf::A | Buf::BackAvoid) || pad.pressed(A) {
                    b.cursor.air_queued_cmd = 2;
                    b.cursor.clear_branch();
                }
                let can_air_a = b.sub_phase == 2 || frame >= 38.0;
                let can_repeat = b.sub_phase == 2 || b.phase_timer >= 54.0;
                if can_repeat
                    && (pad.dash_slash_pressed() || cmd == Buf::Dash(DashAttack::Slash))
                    && unsafe { enter_air_attack(actor, ACT_AIR_DASH_SLASH, b) }
                {
                    return;
                }
                if can_air_a
                    && b.cursor.air_queued_cmd == 2
                    && unsafe { enter_air_attack(actor, ACT_BURST_FALL_LOOP, b) }
                {
                    b.cursor.air_queued_cmd = 0;
                    return;
                }
                if b.phase_timer >= 145.0 {
                    // A ledge drop must go to GU's falling state, never a midair landing.
                    unsafe { action::abort_weapon_motion(actor) };
                } else if b.sub_phase == 0 && mf.complete() {
                    b.sub_phase = 2;
                    if unsafe { b.cursor.play(actor, 1022, 60.0, 4.0) }.is_none() {
                        unsafe { action::abort_weapon_motion(actor) };
                    }
                }
                return;
            }
            if b.phase_timer >= 12.0 {
                b.hatch_slot = HATCH_CLOSED;
            }
            if b.phase_timer >= 10.0 {
                if try_art(0.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::A if unsafe { spend_attack(actor, 20.0, b) } => {
                        unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                        return;
                    }
                    // After Air Dash Slash lands, `X` chains into X2 (`ACT_COMBO_2`)!
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_2, 6.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_GROUND_DASH_SLASH => {
            // Priority Item 11: Ledge edge-protection — never jump off a cliff during Ground Dash Slash!
            if frame < 56.0 && unsafe { ledge_ahead(actor) } {
                unsafe { damp_ground_forward_travel(actor, 0.0, &mut b.prev_pos) };
            } else {
                b.prev_pos = unsafe { Character::from_raw(actor).expect("live hunter").position() };
            }
            // v1.4 Edition 2: Ground Dash Slash (`1453`) axe-tracking 0.5x hitboxes:
            // - Hit 1 (`axe_m1_half`):   f24..38 (`dur=14.0`), hitstop 3, MV 36
            // - Hit 2 (`axe_shot_half`): f24..34 (`dur=10.0`), hitstop 0, MV 15
            once_se(0, 14.0, false, 2);
            once_se(1, 20.0, true, 6);
            once_hit(0, 24.0, media::SHAPE_AXE_M1_HALF, 36, 14.0, 10, 3, false);
            once_hit(1, 24.0, media::SHAPE_AXE_SHOT_HALF, 15, 10.0, 12, 0, true);
            if frame < 52.0 {
                b.hatch_slot = HATCH_STATIC_OPEN;
            } else if frame < 64.0 {
                if !gauge::local_overheated() {
                    unsafe { set_hatch(actor, HATCH_CLOSING, b) };
                }
            } else if !gauge::local_overheated() {
                b.hatch_slot = HATCH_CLOSED;
            }
            if frame >= 38.0 {
                if try_art(38.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(DashAttack::Slash)
                        if frame >= 48.0 && unsafe { spend_attack(actor, 10.0, b) } =>
                    {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_2, 6.0, b) };
                        return;
                    }
                    Buf::A if unsafe { spend_attack(actor, 15.0, b) } => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_BURST_FALL_LOOP => {
            // Item 21: Pre-input Jet Dash (double-flick) & Charged Dash (`Hold R` + double-flick) in mid-air!
            if stick_double_tapped {
                b.burst_fall_dash_buf = if pad.held(R) { 2 } else { 1 };
            }
            // Hover startup `1409` @ `1.45x` (~0.12s faster while maintaining zero-gravity hover!),
            // then smooth `1410` corkscrew dive @ `1.0x` -> `1411` slam!
            b.hatch_slot = HATCH_STATIC_OPEN;
            if b.sub_phase == 0 {
                unsafe { steer_towards_stick(actor, 0x0280) };
                // MV 18 * 0.8 = 14!
                once_hit(0, 14.0, media::SHAPE_HEAVY_SHOT, 14, 8.0, 8, 1, true);
                if (b.cursor.se_mask & 1) == 0 && frame >= 12.0 {
                    b.cursor.se_mask |= 1;
                    unsafe { media::play_common_se(actor, 6) };
                }
                let _ = unsafe {
                    movement::advance_airborne(
                        actor,
                        [0.0, 0.0, 0.0],
                        [0.0, 0.0, 0.0],
                        [0.0, 0.0],
                        None,
                    )
                };
                if mf.complete() {
                    b.sub_phase = 1;
                    b.phase_timer = 0.0;
                    b.cursor.hit_mask = 0;
                    b.air_vel_y = -22.0;
                    let rate = gauge::speed_rate();
                    unsafe {
                        media::play_common_se(actor, 1);
                        let _ = fx::start_loop(
                            actor,
                            if b.blue_fx {
                                Fx::AirBurstDiveBlue
                            } else {
                                Fx::AirBurstDive
                            },
                            0,
                        );
                        apply_motion_rate(actor, rate, b);
                    }
                    if unsafe { b.cursor.play(actor, 1410, 0.0, 2.0) }.is_some() {
                        unsafe { apply_motion_rate(actor, rate, b) };
                    }
                }
                return;
            }
            unsafe { steer_towards_stick(actor, 0x0100) };
            // Up to 3 dive hits (MV 24 * 0.8 = 19 each) so hover(1) + dive(3) + land(2) = 6 hits total!
            let dive_tick = ((b.phase_timer / 12.0) as u8).min(2);
            let dive_mask = 1u32 << dive_tick;
            if (b.cursor.hit_mask & dive_mask) == 0 {
                b.cursor.hit_mask |= dive_mask;
                let mv = scale_mv(19, mv_mult);
                unsafe {
                    media::submit_strike(
                        actor,
                        media::SHAPE_DIVE,
                        mv,
                        bonus,
                        0.0,
                        11.0,
                        10,
                        2,
                        true,
                    );
                }
            }
            let step = unsafe {
                movement::advance_airborne(
                    actor,
                    [0.0, b.air_vel_y, 0.0],
                    [0.0, -1.0, 0.0],
                    [11.5 * dt, 0.0],
                    Some(28.0),
                )
            };
            b.air_vel_y = step.velocity[1];
            if step.landed || b.phase_timer >= 90.0 {
                // Carry inherited Air Dash-Charge MV, blue VFX, dorsal flame (Item 18), Charged Dash +15%,
                // and mid-air pre-inputted Dash / Charged Dash (Item 21) into the slam!
                b.next_mv_mult = b.mv_mult;
                b.next_blue_fx = b.blue_fx;
                b.next_charged_dash_bonus = b.charged_dash_bonus;
                b.next_charge_vfx_tier = b.charge_vfx_tier;
                b.next_burst_fall_dash_buf = b.burst_fall_dash_buf;
                unsafe { enter_next(actor, ACT_BURST_FALL_LAND, 2.0, b) };
                return;
            }
            return;
        }
        ACT_BURST_FALL_LAND => {
            if stick_double_tapped {
                b.burst_fall_dash_buf = if pad.held(R) { 2 } else { 1 };
            }
            // Aligned to 1411 slam peaks f3..f13; MVs (54, 72)*0.8 = (43, 58)!
            once_se(0, 3.0, true, 7);
            once_hit(0, 4.0, l_fin, 43, 14.0, 20, 5, false);
            once_hit(1, 6.0, media::SHAPE_SLAM, 58, 14.0, 30, 6, true);
            if frame < 45.0 {
                b.hatch_slot = HATCH_STATIC_OPEN;
            } else if frame < 57.0 {
                // Item 18: Stop carried dorsal burner as hatch closes so particles fade smoothly!
                if b.charge_vfx_tier != 0 && !b.charge_vfx_stopped {
                    b.charge_vfx_stopped = true;
                    unsafe { fx::stop_burner(actor) };
                }
                if !gauge::local_overheated() {
                    unsafe { set_hatch(actor, HATCH_CLOSING, b) };
                }
            } else if !gauge::local_overheated() {
                b.hatch_slot = HATCH_CLOSED;
            }
            // Air A Land -> Hold A (priority!) -> A1 (`20F`, Item 9), Tap A -> A2 (`15F`) (`f >= 58.0`)!
            if frame >= 58.0 {
                if try_art(58.0) {
                    return;
                }
                if a_hold_ready && unsafe { spend_attack(actor, 20.0, b) } {
                    unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                    return;
                }
                if cmd == Buf::A && !a_still_holding && unsafe { spend_attack(actor, 15.0, b) } {
                    b.next_action_speed = 1.0;
                    unsafe { enter_next(actor, ACT_RISING_SLASH, 8.0, b) };
                    return;
                }
            }
            if frame >= 74.0 {
                // Item 21: Execute mid-air pre-inputted Dash / Charged Dash right at the recovery cancel window!
                if b.burst_fall_dash_buf != 0 {
                    let mode = b.burst_fall_dash_buf;
                    b.burst_fall_dash_buf = 0;
                    if gauge::spend_mobility_fuel(4.0) {
                        let next_dash = if mode == 2 {
                            ACT_CHARGED_DASH_START
                        } else {
                            ACT_JET_DASH_START
                        };
                        unsafe { enter_next(actor, next_dash, 6.0, b) };
                        return;
                    }
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_2, 8.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_FULL_ACCEL => {
            // MV 24 * 0.8 = 19!
            once_se(0, 20.0, true, 16);
            once_hit(0, 24.0, media::SHAPE_BURST, 19, 12.0, 15, 2, true);
            if frame >= 64.0 {
                match cmd {
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_1, 8.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_SPINNING_BURST => {
            // Item 15 & 16: Tightened hitboxes (`SHAPE_MELEE_1` / `SHAPE_SPIN_BURST_LOOP` / `SHAPE_SPIN_BURST_FIN` / `SHAPE_CRESCENT`),
            // split hit recovery: spin hits (+3.0F, +0.2A) -> final 2 heavy hits (+5.0F, +2.0A)!
            if frame >= 136.0 {
                gauge::set_hit_profile(5.0, 2.0);
            } else {
                gauge::set_hit_profile(3.0, 0.2);
            }
            once_se(0, 20.0, false, 4);
            once_se(1, 61.0, true, 18);
            once_se(2, 97.0, true, 18);
            once_se(3, 142.0, true, 16);
            once_hit(0, 22.0, media::SHAPE_MELEE_1, 19, 8.0, 10, 3, false);
            const SPIN_FRAMES: [f32; 12] = [
                61.0, 66.0, 72.0, 78.0, 85.0, 91.0, 97.0, 105.0, 111.0, 114.0, 120.0, 125.0,
            ];
            for (i, &sf) in SPIN_FRAMES.iter().enumerate() {
                once_hit(
                    (i + 1) as u8,
                    sf,
                    media::SHAPE_SPIN_BURST_LOOP,
                    9,
                    5.5,
                    4,
                    1,
                    false,
                );
            }
            once_hit(13, 140.0, media::SHAPE_SPIN_BURST_FIN, 42, 15.0, 25, 5, false);
            once_hit(14, 143.0, media::SHAPE_SPIN_CRESCENT, 69, 16.0, 40, 8, true);
            if frame >= 158.0 && frame < 170.0 {
                // Item 18: Stop carried dorsal burner as hatch closes so particles fade smoothly!
                if b.charge_vfx_tier != 0 && !b.charge_vfx_stopped {
                    b.charge_vfx_stopped = true;
                    unsafe { fx::stop_burner(actor) };
                }
                if !gauge::local_overheated() {
                    unsafe { set_hatch(actor, HATCH_CLOSING, b) };
                }
            } else if frame >= 170.0 && !gauge::local_overheated() {
                b.hatch_slot = HATCH_CLOSED;
            }
            if frame >= 200.0 {
                if try_art(200.0) {
                    return;
                }
                // Hold A (priority!) -> A1 (`20F`, Item 9), Tap A -> A2 (`15F`)!
                if a_hold_ready && unsafe { spend_attack(actor, 20.0, b) } {
                    unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    // Post-Spinning-Burst `X` -> X2, Tap `A` -> A2 (15 Fuel)!
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_2, 8.0, b) };
                        return;
                    }
                    Buf::A if !a_still_holding && unsafe { spend_attack(actor, 15.0, b) } => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 8.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        _ => {}
    }

    if mf.complete() {
        let still_airborne =
            (id == ACT_BACK_AVOID && b.sub_phase == 1)
                || (id == ACT_HYPER_DASH_SLASH && !b.spin_grounded);
        if id == ACT_BACK_AVOID && crate::party::is_local_player(actor) {
            BACK_AVOID_CAM.with(|c| {
                if c.actor == actor {
                    c.airborne = false;
                }
            });
        }
        unsafe {
            fx::stop_for(actor);
            set_hatch(actor, HATCH_CLOSED, b);
        }
        b.cursor = ActionCursor::EMPTY;
        b.xa_hold_frames = 0.0;
        sync_local_snap(b);
        if still_airborne {
            unsafe { action::abort_weapon_motion(actor) };
        } else {
            if id == ACT_HYPER_DASH_SLASH {
                unsafe { action::start_weapon_state(actor) };
            }
            unsafe { action::finish_weapon_state_with_blend(actor, 8) };
        }
    }
}

/// A controller takeover cancels the action but preserves both gauges.
pub unsafe extern "C" fn suspend(actor: u32) {
    let _gauge_scope = gauge::scope(actor);
    media::clear_contacts_for(actor);
    motion::ROLL.clear_for(actor);
    BACK_AVOID_CAM.with(|c| {
        if c.actor == actor {
            *c = BACK_AVOID_CAM_EMPTY;
        }
    });
    RAW_PADS.with(|pads| {
        if let Some(pad) = pads.iter_mut().find(|p| p.actor == actor) {
            *pad = RawPad::default();
        }
    });
    UKEMIS.with(|ukemis| {
        if let Some(u) = ukemis.iter_mut().find(|u| u.actor == actor) {
            u.reset();
        }
    });
    let mut cleared_slot = find_snap_slot(actor);
    CONTROLLED.try_with(|states| {
        if let Some(idx) = states.iter().position(|s| s.actor == actor) {
            states[idx] = INIT;
            cleared_slot = Some(idx);
        }
    });
    if let Some(slot) = cleared_slot {
        clear_snap_slot(slot);
        unsafe { fx::stop_slot(slot) };
    } else if actor != 0 && crate::party::member(actor).is_some() {
        unsafe { fx::stop_for(actor) };
    }
    gauge::set_hit_profile(0., 0.);
    gauge::set_charge_primed_spin(false);
}

pub unsafe extern "C" fn exit(actor: u32, _: mhgu_sdk::weapon::controller::ExitReason) {
    let _gauge_scope = gauge::scope(actor);
    // The actor may already have retired. Use its address only as a key.
    unsafe { suspend(actor) };
    gauge::clear_for(actor);
}

pub unsafe extern "C" fn update(actor: u32, input_ref: &Input) -> u32 {
    let _gauge_scope = gauge::scope(actor);
    let slot = snap_slot_for(actor);
    let raw_dt = unsafe {
        Character::from_raw(actor)
            .expect("live hunter")
            .scene_frames()
    }
    .clamp(0.0, 4.0);
    let dt = unsafe { movement::motion_frames(actor) }.clamp(0.0, 4.0);
    let current = unsafe { action::current(actor) };
    let drawn = unsafe { action::weapon_drawn(actor) };
    let custom = axe_action(current);

    if current != (1, 6) {
        motion::ROLL.clear_for(actor);
    }

    // v1.4 Edition 2: Pause passive Fuel regen during Jet Dash AND ALL Burst Charge types
    // (Normal Charge, Special Charge, Charged-Dash Auto-Charge); resumes automatically upon attack release!
    // Item 13: Pause Accel decay during the 5 behaviors: Charge, Special Charge, Dash, Charged Dash, Jet Jump!
    let in_climb_resume = with_state(actor, |b| b.actor == actor && b.climb_resume_active);
    let pause_fuel_regen = matches!(
        custom,
        Some(ACT_JET_DASH_LOOP | ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO)
    );
    let pause_accel_decay = in_climb_resume
        || matches!(
            custom,
            Some(
                ACT_JET_DASH_LOOP
                    | ACT_JET_DASH_START
                    | ACT_CHARGED_DASH_START
                    | ACT_DRAW_JET_DASH
                    | ACT_DASH_PIVOT
                    | ACT_BURST_CHARGE
                    | ACT_BURST_CHARGE_COMBO
                    | ACT_JET_JUMP
            )
        );
    let oh_ev = gauge::tick(actor, raw_dt, pause_fuel_regen, pause_accel_decay);
    with_state(actor, |b| {
        if b.actor == 0 || b.actor == actor {
            unsafe { sync_overheat_presentation(actor, drawn, raw_dt, oh_ev, b) };
        }
    });

    // beta3.5: Live Character Status Panel attack bonus sync (`Full Accel +5/15/20/25%` + `Charged Dash +15%`)!
    let live_cd_bonus: u8 = with_state(actor, |b| {
        if b.actor != actor {
            return 0;
        }
        let in_cd_motion = matches!(
            custom,
            Some(ACT_CHARGED_DASH_START)
        ) || (matches!(custom, Some(ACT_JET_DASH_LOOP)) && b.charged_dash)
            || (matches!(custom, Some(ACT_DASH_PIVOT)) && b.pivot_charged)
            || (matches!(custom, Some(ACT_DRAW_JET_DASH)) && b.draw_charged_dash);
        if in_cd_motion {
            15
        } else {
            b.charged_dash_bonus.max(b.charge_carried_dash_bonus)
        }
    });
    let live_panel_bonus = gauge::attack_bonus_pct().saturating_add(live_cd_bonus);
    if SNAP_PANEL_BONUS_PCT[slot].swap(live_panel_bonus, Ordering::Relaxed) != live_panel_bonus {
        SNAP_LAST_ORIG_ATK[slot].store(0, Ordering::Relaxed);
        SNAP_LAST_BOOSTED_ATK[slot].store(0, Ordering::Relaxed);
        unsafe { recalc_actor_stats(actor) };
    }

    if current.0 == 64 {
        if crate::party::is_local_player(actor) {
            BACK_AVOID_CAM.with(|c| {
                if c.actor == actor {
                    c.airborne = false;
                }
            });
        }
        SNAP_WAKEUP_ROLL_TTL[slot].store(24, Ordering::Relaxed);
        with_state(actor, |b| {
            if b.actor == 0 || b.actor == actor {
                unsafe { b.interrupt(actor) };
            }
        });
        // Priority Item 22: Blown-Away Touchdown Ukemi (`group == 64`, excluding flinch/butt-sit 0..=3):
        // - `R+B` (Ukemi & Wakeup) -> Jet Jump (full height, 4F mobility)
        // - `R+A` OR tap `B` (Ukemi window `28..=48f`, pre-input allowed) -> Ukemi Back Avoid (`0.7x` distance, 4F mobility)
        if !crate::party::is_local_player(actor) || !unsafe { input::item_selector_active(actor) } {
            let raw = unsafe { Buttons::native(actor) };
            let r_m = PadButton::R as u16;
            let a_m = PadButton::A as u16;
            let b_m = PadButton::B as u16;
            let zl_m = PadButton::Zl as u16;
            let no_zl = (raw.held & zl_m) == 0;
            let rb_pressed = no_zl
                && ((((raw.held | raw.pressed) & r_m) != 0 && (raw.pressed & b_m) != 0)
                    || ((raw.held & b_m) != 0 && (raw.pressed & r_m) != 0));
            let ra_or_b_pressed = no_zl
                && !rb_pressed
                && ((((raw.held | raw.pressed) & r_m) != 0 && (raw.pressed & a_m) != 0)
                    || ((raw.held & a_m) != 0 && (raw.pressed & r_m) != 0)
                    || ((raw.held & r_m) != 0 && (raw.held & a_m) != 0)
                    || ((raw.held & r_m) == 0 && (raw.pressed & b_m) != 0));
            let ukemi = with_ukemi(actor, |u| unsafe {
                u.sample(actor, current, raw_dt, ra_or_b_pressed, rb_pressed)
            });
            match ukemi {
                UkemiAction::JetJump if gauge::spend_mobility_fuel(4.0) => {
                    unsafe { action::set_weapon_drawn(actor, true) };
                    let entered = with_state(actor, |b| {
                        b.interrupted = false;
                        unsafe { enter_next(actor, ACT_JET_JUMP, 4.0, b) }
                    });
                    if entered {
                        return 0;
                    }
                }
                UkemiAction::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                    unsafe { action::set_weapon_drawn(actor, true) };
                    let entered = with_state(actor, |b| {
                        b.interrupted = false;
                        b.next_ukemi_short_back_avoid = true;
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 4.0, b) }
                    });
                    if entered {
                        return 0;
                    }
                }
                _ => {}
            }
        }
        return PASS;
    } else {
        let h_ttl = SNAP_LAST_HIT_TTL[slot].load(Ordering::Relaxed);
        if h_ttl > 0 {
            let next = h_ttl - 1;
            SNAP_LAST_HIT_TTL[slot].store(next, Ordering::Relaxed);
            if next == 0 {
                SNAP_LAST_HIT_KIND[slot].store(HIT_KIND_NONE, Ordering::Relaxed);
            }
        } else {
            SNAP_LAST_HIT_KIND[slot].store(HIT_KIND_NONE, Ordering::Relaxed);
        }
        if current != (1, 6) {
            let ttl = SNAP_WAKEUP_ROLL_TTL[slot].load(Ordering::Relaxed);
            if ttl > 0 {
                SNAP_WAKEUP_ROLL_TTL[slot].store(ttl.saturating_sub(1), Ordering::Relaxed);
            }
        }
        with_ukemi(actor, |u| {
            if u.actor == actor {
                u.reset();
            }
        });
    }

    // Reject a stale dispatch before it can advance even the hold timers.
    if !with_state(actor, |b| unsafe { b.accepts(actor, custom) }) {
        unsafe { action::abort_weapon_motion(actor) };
        return 0;
    }
    let mut pad = unsafe { sample_raw_pad(actor) };
    let stick_double_tapped = with_state(actor, |b| {
        if b.actor == 0 || b.actor == actor {
            pad.resolve_pair(current, drawn, raw_dt, b);
            update_hold_timers(&pad, raw_dt, b);
            // Item 1: Track sheathed `R` hold AND continuous zero-stick idle duration (`>= 30f` = 0.5s
            // required before plain `X` is allowed to trigger in-place draw `(1, 1)`!).
            let raw_r_held = (unsafe { Buttons::native(actor) }.held & (PadButton::R as u16)) != 0;
            if (!drawn || current == (1, 1)) && (pad.held(PadButton::R) || raw_r_held) && !pad.suppressed {
                b.sheathed_r_hold_frames = (b.sheathed_r_hold_frames + raw_dt).min(120.0);
            } else if current != (1, 1) {
                b.sheathed_r_hold_frames = 0.0;
            }
            if !drawn
                && input_ref.stick_strength <= 2
                && unsafe { movement::live_relative_stick_yaw(actor) }.is_none()
                && matches!(current, (1, 0 | 46) | (2, 0 | 30))
            {
                b.sheathed_no_stick_frames = (b.sheathed_no_stick_frames + raw_dt).min(120.0);
            } else if current != (1, 1) {
                b.sheathed_no_stick_frames = 0.0;
            }
            // Priority Items 3 & 17: 0.4s (24f) normal / 0.5s (30f) charged double-tap window;
            // ALWAYS capture the latest camera-relative stick heading when double-tap triggers or updates!
            let flick_window = if pad.held(PadButton::R) { 30.0 } else { 24.0 };
            let tapped = b.flick.update_with_window(input_ref, raw_dt, flick_window);
            if tapped {
                if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
                    b.dash_target_yaw = Some(unsafe { movement::yaw(actor) }.wrapping_sub(rel));
                }
            } else if matches!(
                b.cursor.buf_cmd,
                BufferedInput::JetDashNormal | BufferedInput::JetDashCharged
            ) || matches!(
                b.roll_buf,
                BufferedInput::JetDashNormal | BufferedInput::JetDashCharged
            ) {
                // Keep dash target heading refreshed with the LATEST live stick direction while buffered!
                if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
                    b.dash_target_yaw = Some(unsafe { movement::yaw(actor) }.wrapping_sub(rel));
                }
            }
            tapped
        } else {
            false
        }
    });

    if let Some(id) = custom {
        with_state(actor, |b| unsafe {
            tick_custom(
                actor,
                id,
                input_ref,
                &pad,
                dt,
                raw_dt,
                stick_double_tapped,
                b,
            );
            sync_local_snap(b);
        });
        return 0;
    }

    // beta3.8 Item 4 (+ beta3.7 Item 4): Climb exit handoff (entry, Dash Charge continuation, and
    // `R` / Hold `R` capture all run EVERY climb frame inside `input_filter` since `0-mhgu-sdk`'s
    // `dispatch` skips `update` during `routes::climbing`!).
    let free_drawn_now = drawn && is_free_drawn(current);
    let climb_resume_mode: u8 = with_state(actor, |b| {
        if b.actor != actor {
            return 0;
        }
        // Fallback if a 1-frame climb transitioned straight to drawn free state before `input_filter` saw it.
        if !b.climb_resume_active
            && free_drawn_now
            && jet_run(b.cursor.id)
            && crossing(unsafe { action::previous(actor) })
        {
            b.climb_resume_active = true;
            b.climb_resume_charged = b.charged_dash;
            b.climb_resume_pivot = 0;
            b.climb_resume_r_hold = 0.0;
        }
        if b.climb_resume_active {
            let mode = if free_drawn_now {
                match b.climb_resume_pivot {
                    1 => 3, // R tap during climb -> FREE Continuous Pivot (max 30° toward stick)!
                    2 => 4, // Hold R during climb -> FREE Charged Pivot (max 30° toward stick)!
                    _ if input_ref.stick_strength >= STICK_DEADZONE => {
                        if b.climb_resume_charged {
                            2 // FREE Charged Dash Start
                        } else {
                            1 // FREE Normal Dash Start
                        }
                    }
                    _ => 0,
                }
            } else {
                0
            };
            b.climb_resume_active = false;
            b.climb_resume_pivot = 0;
            b.climb_resume_r_hold = 0.0;
            if mode == 0 && b.dash_charge_active {
                b.dash_charge_active = false;
                b.dash_charge_opened = false;
                unsafe {
                    fx::stop_for(actor);
                    set_hatch(actor, HATCH_CLOSED, b);
                }
                sync_local_snap(b);
            }
            return mode;
        }
        0
    });

    // Item 1: Early-frame chord grace upgrade out of native in-place draw `(1, 1)`!
    // If the player tapped `X` 1–4 frames before `R+A` / `Hold R+A` / `A` / `R` / stick,
    // immediately upgrade `(1, 1)` so in-place draw strictly remains the LOWEST priority!
    if current == (1, 1) && !pad.suppressed {
        let draw_f = unsafe { MotionFrame::sample(actor).frame };
        if draw_f < 8.0 {
            let upgraded = with_state(actor, |b| {
                use PadButton::*;
                let raw_b = unsafe { Buttons::native(actor) };
                if (raw_b.held & (Zl as u16)) != 0 {
                    return false;
                }
                let r_now = pad.held(R)
                    || pad.pressed(R)
                    || ((raw_b.held | raw_b.pressed) & (R as u16)) != 0;
                let a_now = pad.held(A)
                    || pad.pressed(A)
                    || ((raw_b.held | raw_b.pressed) & (A as u16)) != 0;
                if r_now && a_now && gauge::spend_mobility_fuel(4.0) {
                    if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
                        b.dash_target_yaw = Some(unsafe { movement::yaw(actor) }.wrapping_sub(rel));
                    }
                    let next_dash = if b.sheathed_r_hold_frames >= 8.0 {
                        ACT_CHARGED_DASH_START
                    } else {
                        ACT_DRAW_JET_DASH
                    };
                    return unsafe { action::enter_draw_attack(actor, next_dash) };
                }
                if !r_now && a_now && unsafe { spend_attack(actor, 20.0, b) } {
                    return unsafe { action::enter_draw_attack(actor, ACT_DRAW_BURST) };
                }
                if r_now && !a_now {
                    b.next_draw_lunge = true;
                    b.next_draw_r_was_held = b.sheathed_r_hold_frames >= 8.0;
                    return unsafe { action::enter_draw_attack(actor, ACT_DASH_SLASH) };
                }
                if draw_f < 4.0
                    && (b.sheathed_no_stick_frames < 30.0
                        || input_ref.stick_strength > 2
                        || unsafe { movement::live_relative_stick_yaw(actor) }.is_some())
                {
                    b.next_draw_r_was_held = b.sheathed_r_hold_frames >= 8.0;
                    return unsafe { action::enter_draw_attack(actor, ACT_DRAW_SLASH) };
                }
                false
            });
            if upgraded {
                return 0;
            }
        }
    }

    // Drawn Roll (`(1, 6)`) recovery cancels with full pre-input during roll!
    // - `Stick + R + A` (Back Avoid) & `Stick + R + B` (Jet Jump): faster cancel (`r_frame >= 22.0`).
    // - Double-tap the stick with or without R to dash from frame 26.
    // - `R + X` (Ground Dash Slash), `X` -> X2 (`360°` WITH 0.2s turn cushion!), `A` -> A2 (`360°`, 20 Fuel): `r_frame >= 28.0`!
    if drawn && current == (1, 6) && !pad.suppressed {
        let entered_from_roll = with_state(actor, |b| {
            use BufferedInput as Buf;
            use PadButton::*;
            b.actor = actor;
            if b.cursor.id != u8::MAX {
                unsafe { fx::stop_for(actor) };
                b.cursor = ActionCursor::EMPTY;
            }
            if !pad.held(Zl) {
                let r_any = pad.held(R) || pad.pressed(R);
                if pad.spin_pressed() {
                    b.roll_buf = Buf::Dash(DashAttack::Spin);
                } else if (r_any && pad.pressed(A)) || (pad.held(A) && pad.pressed(R)) {
                    b.roll_buf = Buf::BackAvoid;
                } else if (r_any && pad.pressed(B)) || (pad.held(B) && pad.pressed(R)) {
                    b.roll_buf = Buf::JetJump;
                } else if pad.dash_slash_pressed() {
                    b.roll_buf = Buf::Dash(DashAttack::Slash);
                } else if stick_double_tapped {
                    b.roll_buf = if pad.held(R) {
                        Buf::JetDashCharged
                    } else {
                        Buf::JetDashNormal
                    };
                } else if !r_any && pad.pressed(A) {
                    b.roll_buf = Buf::A;
                } else if !r_any && pad.pressed(X) {
                    b.roll_buf = Buf::X;
                }
            }
            let r_frame = unsafe { MotionFrame::sample(actor).frame };
            let choice = b.roll_buf;
            if r_frame >= 22.0 {
                match choice {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        b.roll_buf = Buf::None;
                        return unsafe { enter_next(actor, ACT_BACK_AVOID, 4.0, b) };
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        b.roll_buf = Buf::None;
                        return unsafe { enter_next(actor, ACT_JET_JUMP, 4.0, b) };
                    }
                    _ => {}
                }
            }
            if r_frame >= 26.0
                && matches!(choice, Buf::JetDashNormal | Buf::JetDashCharged)
                && gauge::spend_mobility_fuel(4.0)
            {
                b.roll_buf = Buf::None;
                let id = if choice == Buf::JetDashCharged {
                    ACT_CHARGED_DASH_START
                } else {
                    ACT_JET_DASH_START
                };
                return unsafe { enter_next(actor, id, 4.0, b) };
            }
            if r_frame >= 28.0 {
                // Roll recovery Hold A (priority!) -> A1 (`20F`, Item 9), Tap A -> A2 (`15F`, 360°)!
                let a_hold_roll =
                    pad.held(A) && !pad.held(X) && !pad.held(R) && !pad.held(Zl) && b.a_hold_frames >= A_HOLD_CHAIN_FRAMES;
                if a_hold_roll && unsafe { spend_attack(actor, 20.0, b) } {
                    b.roll_buf = Buf::None;
                    return unsafe { enter_next(actor, ACT_BURST_COMBO, 6.0, b) };
                }
                match choice {
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => {
                        b.roll_buf = Buf::None;
                        return true;
                    }
                    Buf::X => {
                        b.roll_buf = Buf::None;
                        b.next_free_360_turn = true;
                        return unsafe { enter_next(actor, ACT_COMBO_2, 6.0, b) };
                    }
                    Buf::A if !pad.held(A) && unsafe { spend_attack(actor, 15.0, b) } => {
                        b.roll_buf = Buf::None;
                        b.next_free_360_turn = true;
                        b.next_action_speed = 1.0;
                        return unsafe { enter_next(actor, ACT_RISING_SLASH, 6.0, b) };
                    }
                    _ => {
                        // Priority Item 5: Roll recovery `L2+R2` ONLY (when not rearm-locked after B cancel!) -> Special Charge!
                        let face_any = pad.held(X) || pad.held(A) || pad.held(B) || pad.held(Y);
                        if pad.held(Zl)
                            && pad.held(Zr)
                            && !face_any
                            && !b.special_charge_rearm_lock
                            && b.special_charge_hold_frames >= 2.0
                        {
                            b.roll_buf = Buf::None;
                            b.special_charge_hold_frames = 0.0;
                            return unsafe { enter_charge(actor, false, 0.70, 1.0, false, true, 6.0, b) };
                        }
                    }
                }
            }
            false
        });
        if entered_from_roll {
            return 0;
        }
        return PASS;
    }

    // Edition 2: Universal Airborne `X` -> Air Slash (`ACT_DASH_FALL`) in ANY GU native airborne state
    // (ledge drop/jump, wall jump, aerial vault, etc.) — works BOTH drawn AND sheathed (air draw slash)!
    if custom.is_none() && !pad.suppressed && unsafe { is_native_airborne(actor, current) } {
        use PadButton::*;
        let raw_b = unsafe { Buttons::native(actor) };
        let zl_held = pad.held(Zl) || (raw_b.held & (Zl as u16)) != 0;
        let x_press = !zl_held && (pad.pressed(X) || (raw_b.pressed & (X as u16)) != 0);
        if x_press {
            let cur_vy = unsafe { *((actor + 4116) as *const f32) };
            let init_vy = if cur_vy.is_finite() {
                cur_vy.clamp(-14.0, 8.0)
            } else {
                0.0
            };
            let entered_air = with_state(actor, |b| {
                b.actor = actor;
                b.next_init_air_vy = init_vy;
                if !drawn {
                    b.next_air_charge_stage = 0;
                    unsafe { action::set_weapon_drawn(actor, true) };
                    unsafe { action::enter_draw_attack(actor, ACT_DASH_FALL) }
                } else {
                    unsafe { enter_air_attack(actor, ACT_DASH_FALL, b) }
                }
            });
            if entered_air {
                return 0;
            }
        }
    }

    let free = (drawn && is_free_drawn(current))
        || (!drawn && (movement::ground_idle(current) || movement::sheathed_movement(current)));
    let entered = with_state(actor, |b| {
        if b.actor == actor {
            if b.cursor.id != u8::MAX {
                unsafe { fx::stop_for(actor) };
            }
            if !gauge::local_overheated()
                && !((b.climb_resume_active || climb_resume_mode != 0) && b.dash_charge_active)
                && b.hatch_slot != HATCH_CLOSING
                && b.hatch_slot != HATCH_OPENING
            {
                b.hatch_slot = HATCH_CLOSED;
            }
            b.cursor = ActionCursor::EMPTY;
            b.roll_buf = BufferedInput::None;
        } else {
            b.actor = actor;
        }
        sync_local_snap(b);
        if b.item_draw_ttl > 0.0 {
            b.item_draw_ttl = (b.item_draw_ttl - raw_dt).max(0.0);
            if b.item_draw_ttl == 0.0 {
                b.item_draw_buf = 0;
            }
        }
        // Priority Item 2 + Item 1: Pre-input draw attacks during sheathed item-use recovery
        // (reads physical `R` directly so `Hold R+X+A` / `R+X+A` never miss!).
        if !drawn && !free && !pad.suppressed && matches!(current.0, 1 | 2) && current != (1, 1) && current != (1, 6) {
            use PadButton::*;
            let raw_btns = unsafe { Buttons::native(actor) };
            let r_phys_held = (raw_btns.held & (R as u16)) != 0;
            let r_phys_pressed = (raw_btns.pressed & (R as u16)) != 0;
            let r_any = pad.held(R) || pad.pressed(R) || r_phys_held || r_phys_pressed;
            let x = pad.pressed(X);
            let a = pad.pressed(A);
            let xa_p = (pad.held(X) && a) || (pad.held(A) && x);
            let rxa_p = !pad.held(Zl)
                && (pad.spin_pressed()
                    || (r_any && xa_p)
                    || (r_phys_pressed && pad.held(X) && pad.held(A)));
            let code = if rxa_p && b.sheathed_r_hold_frames >= 8.0 {
                6
            } else if rxa_p {
                5
            } else if !pad.held(A) && !a && ((r_any && x) || (pad.held(X) && (pad.pressed(R) || r_phys_pressed))) {
                4
            } else if !r_any && xa_p {
                3
            } else if x && !r_any && !pad.held(A) {
                if b.sheathed_no_stick_frames >= 30.0
                    && input_ref.stick_strength <= 2
                    && unsafe { movement::live_relative_stick_yaw(actor) }.is_none()
                {
                    1
                } else {
                    2
                }
            } else {
                0
            };
            if code != 0 {
                b.item_draw_buf = code;
                b.item_draw_ttl = 24.0;
            }
        }
        if free && (!pad.suppressed || climb_resume_mode != 0) {
            if climb_resume_mode != 0
                && (!crate::party::is_local_player(actor) || !unsafe { input::item_selector_active(actor) })
                && !pad.held(PadButton::Zl)
            {
                b.preserve_dash_charge = b.dash_charge_active;
                match climb_resume_mode {
                    3 => {
                        // beta3.7 Item 5: Climb + tap R -> FREE Continuous Pivot (max 30° toward stick)!
                        b.next_pivot_charged = false;
                        b.next_climb_pivot_30deg = true;
                        unsafe { enter_next(actor, ACT_DASH_PIVOT, 4.0, b) }
                    }
                    4 => {
                        // beta3.7 Item 5: Climb + hold R -> FREE Charged Pivot (max 30° toward stick)!
                        b.next_pivot_charged = true;
                        b.next_climb_pivot_30deg = true;
                        unsafe { enter_next(actor, ACT_DASH_PIVOT, 4.0, b) }
                    }
                    mode => {
                        if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
                            b.dash_target_yaw =
                                Some(unsafe { movement::yaw(actor) }.wrapping_sub(rel));
                        }
                        let next_dash = if mode == 2 {
                            ACT_CHARGED_DASH_START
                        } else {
                            ACT_JET_DASH_START
                        };
                        unsafe { enter_next(actor, next_dash, 4.0, b) }
                    }
                }
            } else {
                unsafe { try_neutral_entry(actor, input_ref, &pad, drawn, stick_double_tapped, b) }
            }
        } else {
            false
        }
    });
    gauge::set_charge_primed_spin(false);

    if entered {
        return 0;
    }

    PASS
}
