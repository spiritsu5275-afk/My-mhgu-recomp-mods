//! Motion banks, encode/decode routing, weapon socket attachment, directional roll, and wg15 nozzle gimmick.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use mhgu_sdk::{
    character::Character,
    hunter,
    motion::MotionFrame,
    weapon::style::{
        PASS,
        action::{self, NO_MOTION},
        part_motion::{Clip, Motions, Pose, Socket},
    },
};
use mhxr_sdk::motion::{DrawnRoll, MotionBanks, PRIVATE};

static BANKS: MotionBanks = MotionBanks::new([
    cr"player\mot\xr_ax\0",
    cr"player\mot\xr_ax\2",
    cr"player\mot\xr_ax\4",
]);

pub static SHEATHE: mhgu_sdk::weapon::style::remote::Sheathe =
    mhgu_sdk::weapon::style::remote::Sheathe {
        sprints: &[
            crate::battle::ACT_JET_DASH_START,
            crate::battle::ACT_CHARGED_DASH_START,
            crate::battle::ACT_JET_DASH_LOOP,
            crate::battle::ACT_JET_DASH_BRAKE,
            crate::battle::ACT_DASH_PIVOT,
        ],
        ordinary: PRIVATE | 1003,
        sprint: PRIVATE | 1009,
    };

pub static ROLL: DrawnRoll = DrawnRoll::new(1011, 1012, 1013);

// First frame with both grips aligned in the converted sweep.
const SWEEP_CATCH: f32 = 98.0;

const PART_BANKS: &[&core::ffi::CStr] = &[cr"weapon\xr\accel_axe\mot\0"];

pub static PARTS: Motions = Motions {
    banks: PART_BANKS,
    select: part_clip,
    socket: Some(socket),
};

/// Map GU standard locomotion/draw/sheathe/roll requests to MHXR mot_w15_1000 slots.
fn source(actor: u32, request: u32) -> Option<u16> {
    if request >> 16 == 1 {
        return Some(request as u16);
    }
    match request {
        5001 => Some(1001), // Drawn Idle
        5002 => Some(1002), // Draw Weapon
        5003 => Some(1003), // Sheathe Weapon
        5004 => Some(1004), // Drawn Walk
        5009 => Some(1009), // Moving Sheathe
        5012 => {
            if unsafe { crate::battle::is_wakeup_roll_window(actor) } {
                Some(1011) // beta3.5 Item 9: Wakeup roll after hit forces forward Accel Axe roll (`1011`) only!
            } else {
                Some(1012) // Side Roll Left
            }
        }
        5013 => {
            if unsafe { crate::battle::is_wakeup_roll_window(actor) } {
                Some(1011) // beta3.5 Item 9: Wakeup roll after hit forces forward Accel Axe roll (`1011`) only!
            } else {
                Some(1013) // Side Roll Right
            }
        }
        28 if unsafe { action::weapon_drawn(actor) && action::current(actor) == (1, 6) } => {
            if unsafe { crate::battle::is_wakeup_roll_window(actor) } {
                Some(1011) // beta3.5 Item 9: Wakeup roll after hit forces forward Accel Axe roll (`1011`) only!
            } else {
                Some(ROLL.clip(actor))
            }
        }
        _ => None,
    }
}

pub extern "C" fn finish_ground_motion(slot: u16, phase: u8, motion: u32) -> bool {
    matches!(
        (slot, phase, motion),
        (1, 1, 5002) | (2, 1, 5003) | (3, 1, 5009) | (6, 2, 28)
    )
}

pub unsafe fn current_clip(actor: u32) -> Option<u16> {
    unsafe { BANKS.decode(actor, Character::from_raw(actor)?.packed_motion()) }
}

/// wg15 weapon hatch/nozzle clip:
/// - Slot 0: closed idle (1f)
/// - Slot 1: opening transition 0 -> 11 (11f)
/// - Slot 2: closing transition 11 -> 0 (11f)
/// - Slot 6: continuous Full Accel rotor loop (36f)
/// - Slot 7: static FULLY OPEN (1f) — never flaps on looping Jet Dash / Charge!
extern "C" fn part_clip(pose: Pose) -> Clip {
    let hatch = crate::battle::hatch_slot(pose.actor);
    let slot = if !pose.drawn {
        if hatch == 2 { 2 } else { 0 }
    } else if hatch != 0 {
        hatch
    } else if crate::gauge::is_overheated(pose.actor) {
        7
    } else if crate::gauge::is_full_accel(pose.actor) {
        6
    } else {
        0
    };
    Clip { bank: 0, slot }
}

/// Smoothstep `0..1` ramp (`no_std`-safe).
fn smoothstep01(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Shortest-arc normalized quaternion lerp (`no_std`-safe Newton-Raphson sqrt).
fn nlerp4(a: [f32; 4], mut b: [f32; 4], t: f32) -> [f32; 4] {
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    if dot < 0.0 {
        b = [-b[0], -b[1], -b[2], -b[3]];
    }
    let q = [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ];
    let len_sq = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
    if len_sq <= 1e-10 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let mut g = len_sq;
    for _ in 0..6 {
        g = 0.5 * (g + len_sq / g);
    }
    [q[0] / g, q[1] / g, q[2] / g, q[3] / g]
}

/// The visual socket and live HTS must change hands on the same body frame.
pub fn right_hand(clip: u16, mf: MotionFrame) -> bool {
    mf.blend <= 0.0
        && match clip {
            1402 => (36.0..SWEEP_CATCH).contains(&mf.frame),
            1405 | 1439 => (12.0..28.0).contains(&mf.frame),
            _ => false,
        }
}

/// Exact MHXR Accel Axe (`wid = 23`, `cPlayerBase::move_MDL_ACAXE` + `getWeaponDispData`) sockets:
/// - State 1 (default drawn -> Left Hand, `joint 8`):  pos `[3.0, -2.0, -4.0]`,  rot `ZYX(-35°, 0°, +90°)`
/// - State 0 (right-hand switch -> Right Hand, `joint 12`): pos `[-3.0, -2.0, -7.0]`, rot `ZYX(-35°, 0°, -90°)`
/// - State 2 (sheathed on back -> Spine1/Waist, `joint 1`): pos `[-35.0, 26.0, -33.0]`, rot `ZYX(+13°, +90°, 0°)`, scale `0.8`
///
/// IMPORTANT: `mhgu-sdk-runtime` calls `socket` a SECOND time with `frame` clamped to
/// `wg15.lmt`'s 1-frame length (`0.0`) and attaches THAT result! So we MUST always sample
/// the live hunter body `MotionFrame` (`actor + 1280` frame, `actor + 1268` blend) directly,
/// and gate thresholds with `mf.blend <= 0.0` to prevent stale-frame snaps during clip blends.
extern "C" fn socket(pose: Pose, _part_frame: f32, _part_blend: f32) -> Socket {
    const STATE_RIGHT_HAND: u8 = 0;
    const STATE_LEFT_HAND: u8 = 1;
    const STATE_BACK: u8 = 2;

    const O_LEFT: [f32; 3] = [3.0, -2.0, -4.0];
    const Q_LEFT: [f32; 4] = [-0.212631, -0.212631, 0.674380, 0.674380];
    const O_RIGHT: [f32; 3] = [-3.0, -2.0, -7.0];
    const Q_RIGHT: [f32; 4] = [-0.212631, 0.212631, -0.674380, 0.674380];

    let mf = unsafe { MotionFrame::sample(pose.actor) };
    // Always sample the EXACT rendered body playhead (`mf.frame`, actor + 1280) that GU uses to pose
    // the hunter skeleton — using `mf.next` jumped 2 frames early before the hands actually met on `1402`!
    let live_frame = mf.frame;
    let reached = |threshold: f32| mf.blend <= 0.0 && live_frame >= threshold;
    let clip = if pose.motion >> 16 == 1 {
        Some(pose.motion as u16)
    } else {
        unsafe { current_clip(pose.actor) }.or(match pose.motion {
            5002 => Some(1002),
            5003 => Some(1003),
            5009 => Some(1009),
            _ => None,
        })
    };

    // Ease onto the right grip for the swing. The return handoff at 98
    // is aligned in the body tracks, before the right wrist turns away.
    if clip == Some(1402) && right_hand(1402, mf) && live_frame < 41.0 {
        const Q_R_F36_MATCH: [f32; 4] = [-0.128231, -0.018139, -0.730210, 0.670837];
        const O_R_F36_START: [f32; 3] = [0.5, -2.0, -5.5];
        let s = smoothstep01((live_frame - 36.0) / 5.0);
        return Socket {
            joint: 12,
            offset: lerp3(O_R_F36_START, O_RIGHT, s),
            rotation: nlerp4(Q_R_F36_MATCH, Q_RIGHT, s),
            scale: 1.0,
            blend_motion: true,
        };
    }

    // At the catch, express the right-hand socket in the receiving wrist's
    // coordinates. Both rigs share rotations but have different shoulder widths.
    if mf.blend <= 0.0
        && let Some(clip @ (1402 | 1403 | 1455)) = clip
    {
        let catch = if clip == 1402 { SWEEP_CATCH } else { 17.0 };
        if (catch..catch + 6.).contains(&live_frame) {
            let female = unsafe { hunter::is_female(pose.actor) };
            let origin = match (clip, female) {
                (1402, true) => [2.639, -2.089, -4.345],
                (1402, false) => [1.620, -2.685, -0.617],
                (1403, true) => [-2.122, -2.884, -9.065],
                (1403, false) => [-4.485, -5.455, -7.589],
                (_, true) => [-1.767, -3.831, -6.820],
                (_, false) => [-3.580, -6.193, -4.473],
            };
            return Socket {
                joint: 8,
                offset: lerp3(origin, O_LEFT, smoothstep01((live_frame - catch) / 6.)),
                rotation: Q_LEFT,
                scale: 1.0,
                blend_motion: true,
            };
        }
    }

    let state = match clip {
        // Draw / Sheathe (mot_w15_1000) — exact MHXR move_MDL_ACAXE thresholds
        Some(1002) => {
            if reached(14.0) {
                STATE_LEFT_HAND
            } else {
                STATE_BACK
            }
        }
        Some(1003) => {
            if reached(32.0) {
                STATE_BACK
            } else {
                STATE_LEFT_HAND
            }
        }
        Some(1009) => {
            if reached(52.0) {
                STATE_BACK
            } else {
                STATE_LEFT_HAND
            }
        }
        // Exact 3D FK peak alignment on smoothed MHXR clips:
        // `1402` switches `8 -> 12` at `f36.0` and `12 -> 8` at `f98.0`;
        // Both slam entries pass the grip before the right hand turns away.
        Some(id @ (1402 | 1405 | 1439)) => {
            if right_hand(id, mf) {
                STATE_RIGHT_HAND
            } else {
                STATE_LEFT_HAND
            }
        }
        Some(1403 | 1455) => {
            if crate::battle::combo3_from_left_hand(pose.actor) || reached(17.0) {
                STATE_LEFT_HAND
            } else {
                STATE_RIGHT_HAND
            }
        }
        Some(1440) => {
            if reached(8.0) {
                STATE_LEFT_HAND
            } else {
                STATE_BACK
            }
        }
        Some(1441 | 1442) => {
            if reached(10.0) {
                STATE_LEFT_HAND
            } else {
                STATE_BACK
            }
        }
        _ => {
            if !pose.drawn || matches!(pose.motion, 1011 | 1012 | 1085 | 1086) {
                STATE_BACK
            } else {
                STATE_LEFT_HAND
            }
        }
    };

    let is_draw_clip = matches!(clip, Some(1002 | 1440 | 1441 | 1442));

    match state {
        STATE_BACK => Socket {
            joint: 1,
            offset: [-35.0, 26.0, -33.0],
            rotation: [0.080047, 0.702561, -0.080047, 0.702561],
            scale: 0.8,
            blend_motion: false,
        },
        STATE_RIGHT_HAND => Socket {
            joint: 12,
            offset: O_RIGHT,
            rotation: Q_RIGHT,
            scale: 1.0,
            blend_motion: true,
        },
        _ => Socket {
            joint: 8,
            offset: O_LEFT,
            rotation: Q_LEFT,
            scale: 1.0,
            blend_motion: !is_draw_clip,
        },
    }
}

pub unsafe extern "C" fn encode(actor: u32, request: u32) -> u32 {
    source(actor, request)
        .and_then(|id| unsafe { BANKS.encode(actor, id) })
        .map_or(if request >> 16 == 1 { NO_MOTION } else { PASS }, u32::from)
}

pub unsafe extern "C" fn decode(actor: u32, packed: u32) -> u32 {
    unsafe { BANKS.decode(actor, packed as u16) }.map_or(PASS, |id| match id {
        1001..=1004 | 1009 | 1012 | 1013 => 4000 + u32::from(id),
        1011 => 28,
        _ => PRIVATE | u32::from(id),
    })
}

pub unsafe fn play(actor: u32, clip: u16, start: f32, blend: f32) -> Option<u16> {
    unsafe { action::play_motion(actor, PRIVATE | u32::from(clip), start, blend) }
}

pub unsafe fn bind_peer_banks(actor: u32) {
    unsafe { BANKS.bind_for_hunt(actor, [1001, 1201, 1401]) };
}

pub unsafe extern "C" fn preload(actor: u32) {
    if crate::party::is_controlled(actor) && unsafe { hunter::is_quest(actor) } {
        ROLL.clear_for(actor);
        crate::battle::begin_hunt(actor);
        crate::gauge::reset(actor);
    }
    unsafe {
        // Bind all 3 motion banks for this hunt using representative existing slots
        BANKS.bind_for_hunt(actor, [1001, 1201, 1401]);
        crate::media::preload();
    }
}
