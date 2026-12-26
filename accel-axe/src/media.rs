//! Accel Axe hit shapes (we15_hit_data00..08 + burst) and converted MHXR sound banks.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use crate::{battle, motion};
use mhgu_sdk::{
    character::Character,
    combat::{
        collision::{CachedHitShape, Contact},
        melee::{BLADE_CONTACT_OFFSETS, DamageKind, MonsterReaction, Strike, StrikePower},
    },
    geometry::Angle,
    hunter::{self, Hunter},
    motion::MotionFrame,
    sound::Bank,
    sync::Shared,
    weapon::style::{action, movement},
};

pub const SHAPE_MELEE_1: usize = 0;
pub const SHAPE_MELEE_2: usize = 1;
pub const SHAPE_MELEE_3: usize = 2;
pub const SHAPE_MELEE_4: usize = 3;
pub const SHAPE_MELEE_5: usize = 4;
pub const SHAPE_MELEE_6: usize = 5;
pub const SHAPE_MELEE_7: usize = 6;
pub const SHAPE_MELEE_8: usize = 7;
pub const SHAPE_MELEE_9: usize = 8;
pub const SHAPE_BURST: usize = 9;
pub const SHAPE_CRESCENT: usize = 10;
pub const SHAPE_SHOT: usize = 11;
pub const SHAPE_RISING_SHOT: usize = 12;
pub const SHAPE_HEAVY_SHOT: usize = 13;
pub const SHAPE_DIVE: usize = 14;
pub const SHAPE_SLAM: usize = 15;
pub const SHAPE_FB_SWING2: usize = 16;
pub const SHAPE_SPIN_BURST_LOOP: usize = 17;
pub const SHAPE_SPIN_BURST_FIN: usize = 18;
pub const SHAPE_FB_SWING1: usize = 19;
pub const SHAPE_FB_SWING3: usize = 20;
pub const SHAPE_RISING_MELEE: usize = 21;
pub const SHAPE_SPIN_CRESCENT: usize = 22;
pub const SHAPE_X3_HEAVY: usize = 23;
pub const SHAPE_AXE_M1_HALF: usize = 24;
pub const SHAPE_X2_SWEEP: usize = 25;
pub const SHAPE_AXE_M3_HALF: usize = 26;
pub const SHAPE_AXE_SHOT_HALF: usize = 27;
pub const SHAPE_AXE_HEAVY_HALF: usize = 28;
pub const SHAPE_AXE_M1_120: usize = 29;
pub const SHAPE_A1_SHOT_135: usize = 30;
pub const SHAPE_AXE_HEAVY_135: usize = 31;
pub const SHAPE_RISING_BALL: usize = 32;

static SHAPES: [CachedHitShape; 33] = [
    CachedHitShape::new(cr"player\hit\xr_ax\melee_1"),
    CachedHitShape::new(cr"player\hit\xr_ax\melee_2"),
    CachedHitShape::new(cr"player\hit\xr_ax\melee_3"),
    CachedHitShape::new(cr"player\hit\xr_ax\melee_4"),
    CachedHitShape::new(cr"player\hit\xr_ax\melee_5"),
    CachedHitShape::new(cr"player\hit\xr_ax\melee_6"),
    CachedHitShape::new(cr"player\hit\xr_ax\melee_7"),
    CachedHitShape::new(cr"player\hit\xr_ax\melee_8"),
    CachedHitShape::new(cr"player\hit\xr_ax\melee_9"),
    CachedHitShape::new(cr"player\hit\xr_ax\burst"),
    CachedHitShape::new(cr"player\hit\xr_ax\crescent"),
    CachedHitShape::new(cr"player\hit\xr_ax\shot"),
    CachedHitShape::new(cr"player\hit\xr_ax\rising"),
    CachedHitShape::new(cr"player\hit\xr_ax\heavy"),
    CachedHitShape::new(cr"player\hit\xr_ax\dive"),
    CachedHitShape::new(cr"player\hit\xr_ax\slam"),
    CachedHitShape::new(cr"player\hit\xr_ax\fb_swing2"),
    CachedHitShape::new(cr"player\hit\xr_ax\spin_loop"),
    CachedHitShape::new(cr"player\hit\xr_ax\spin_fin"),
    CachedHitShape::new(cr"player\hit\xr_ax\fb_swing1"),
    CachedHitShape::new(cr"player\hit\xr_ax\fb_swing3"),
    CachedHitShape::new(cr"player\hit\xr_ax\rising_melee"),
    CachedHitShape::new(cr"player\hit\xr_ax\spin_crescent"),
    CachedHitShape::new(cr"player\hit\xr_ax\x3_heavy"),
    CachedHitShape::new(cr"player\hit\xr_ax\axe_m1_half"),
    CachedHitShape::new(cr"player\hit\xr_ax\x2_sweep"),
    CachedHitShape::new(cr"player\hit\xr_ax\axe_m3_half"),
    CachedHitShape::new(cr"player\hit\xr_ax\axe_shot_half"),
    CachedHitShape::new(cr"player\hit\xr_ax\axe_heavy_half"),
    CachedHitShape::new(cr"player\hit\xr_ax\axe_m1_120"),
    CachedHitShape::new(cr"player\hit\xr_ax\a1_shot_135"),
    CachedHitShape::new(cr"player\hit\xr_ax\axe_heavy_135"),
    CachedHitShape::new(cr"player\hit\xr_ax\rising_ball"),
];

static WEAPON_SE: Bank = Bank::new(cr"sound\se\pl\xr_ax\weapon");
static COMMON_SE: Bank = Bank::new(cr"sound\se\pl\xr_ax\common");

/// Common bank SFX cue constants (`sound\se\pl\xr_ax\common`).
pub const SE_HATCH_OPEN: u8 = 5;
pub const SE_HATCH_CLOSE: u8 = 20;
pub const SE_OVERHEAT_STEAM: u8 = 21; // GU Gunlance Wyvern's Fire cooling steam (`gun_overheat`)
pub const SE_OVERHEAT_WARN: u8 = 22; // GU Charge Blade overcharged sword warning (`gaxe_no_reload`)
pub const SE_OVERHEAT_WARN_SOFT: u8 = 23; // Soft warning for 0.5s smooth fade-out!
#[allow(dead_code)]
pub const SE_HATCH_OPEN_FAST: u8 = 25; // Reserved clean hatch-open slot (unmodified)
#[allow(dead_code)]
pub const SE_BACK_AVOID_BLAST: u8 = 26; // Reserved clean Back Avoid blast slot (unmodified)
#[allow(dead_code)]
pub const SE_CHARGED_DASH_BLAST: u8 = 27; // Reserved clean Charged Dash Start blast slot (unmodified)

pub unsafe fn preload() {
    for s in &SHAPES {
        unsafe { s.preload() };
    }
    unsafe {
        WEAPON_SE.preload();
        COMMON_SE.preload();
        crate::fx::preload();
        crate::gauge::ART_FUEL.preload();
        crate::gauge::ART_ACCEL.preload();
    }
}

pub unsafe fn play_weapon_se(actor: u32, cue: u8) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        WEAPON_SE.play_hunter(hunter, cue);
    }
}

pub unsafe fn play_common_se(actor: u32, cue: u8) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        COMMON_SE.play_hunter(hunter, cue);
    }
}

// Only the local battle controller submits strikes. Pair adjustments with the
// GU contact, including when both slots are occupied by the same move.
#[derive(Clone, Copy)]
struct ActiveStrike {
    actor: u32,
    serial: u16,
    shape: usize,
    radius: Option<f32>,
    center: Option<[f32; 3]>,
}

static ACTIVE: Shared<[[Option<ActiveStrike>; 2]; crate::party::PLAYER_COUNT]> =
    Shared::new([[None; 2]; crate::party::PLAYER_COUNT]);

pub fn clear_contacts_for(actor: u32) {
    ACTIVE.with(|table| {
        if actor == 0 {
            *table = [[None; 2]; crate::party::PLAYER_COUNT];
            return;
        }
        for group in table.iter_mut() {
            for slot in group.iter_mut() {
                if slot.is_some_and(|s| s.actor == actor) {
                    *slot = None;
                }
            }
        }
    });
}

/// Only touch the live hunter's contacts while GU still owns the same serial.
/// A replacement action may already have reused one of the two blade slots.
pub unsafe fn cancel_contacts(actor: u32) {
    let strikes = ACTIVE.with(|table| {
        for group in table.iter_mut() {
            if group.iter().any(|s| s.is_some_and(|st| st.actor == actor)) {
                return core::mem::take(group);
            }
        }
        let idx = crate::party::slot_of(actor);
        core::mem::take(&mut table[idx])
    });
    for (offset, strike) in BLADE_CONTACT_OFFSETS.into_iter().zip(strikes) {
        let hit = actor + offset;
        if let Some(strike) = strike
            && strike.actor == actor
            && strike.serial == unsafe { serial(hit) }
            && let Some(contact) = unsafe { Contact::from_raw(hit) }
            && contact.owner_address() == actor
        {
            contact.disable();
        }
    }
}

unsafe fn serial(hit: u32) -> u16 {
    // GU 168960 assigns this ID each time a blade contact is constructed.
    unsafe { ((hit + 52) as *const u16).read() }
}

unsafe fn blast_center(actor: u32, shape: usize) -> Option<[f32; 3]> {
    let joint = match shape {
        SHAPE_SHOT => 5,
        SHAPE_RISING_SHOT => {
            // Edition 2: Anchor A2 Hit 2 at the forward rising nozzle/tip (joint 5 + 35cm up)
            // at f28 so it sits close above/ahead of Hit 1 without overlapping it!
            let pose = unsafe { hunter::weapon_joint_pose(actor, 5)? };
            return Some([pose[12], pose[13] + 35.0, pose[14]]);
        }
        SHAPE_HEAVY_SHOT => 4,
        SHAPE_DIVE => return unsafe { Character::from_raw(actor) }?.direct_joint_position(2),
        SHAPE_SLAM => {
            let [x, y, z] = unsafe { Character::from_raw(actor) }?.position();
            let (sin, cos) = Angle::from_units(unsafe { movement::yaw(actor) }).sin_cos();
            return Some([x + 100. * sin, y, z + 100. * cos]);
        }
        _ => return None,
    };
    let pose = unsafe { hunter::weapon_joint_pose(actor, joint)? };
    Some([pose[12], pose[13], pose[14]])
}

/// Called just before GU expands the current pose. Switching an HTS group
/// leaves the original strike's serial, remaining time and hit history intact.
pub unsafe extern "C" fn expand(actor: u32, hit: u32) -> u32 {
    let Some(index) = BLADE_CONTACT_OFFSETS
        .iter()
        .position(|&off| actor + off == hit)
    else {
        return 0;
    };
    let Some(contact) = (unsafe { Contact::from_raw(hit) }) else {
        return 0;
    };
    let owner = crate::party::slot_of(actor);
    let Some(mut strike) = ACTIVE.with(|table| table[owner][index]) else {
        return 0;
    };
    if strike.actor != actor || strike.serial != unsafe { serial(hit) } {
        return 0;
    }
    if let Some(radius) = strike.radius {
        // Sample after animation, then leave the explosion at that world point —
        // EXCEPT `SHAPE_RISING_SHOT` (v1.4: drifts very slowly toward axe body joint 4 across f28..41!).
        if strike.center.is_none() {
            strike.center = unsafe { blast_center(actor, strike.shape) }
                .filter(|point| point.iter().all(|v| v.is_finite()));
            ACTIVE.with(|table| table[owner][index] = Some(strike));
        } else if strike.shape == SHAPE_RISING_SHOT
            && let Some(mut cur) = strike.center
            && let Some(pose) = unsafe { hunter::weapon_joint_pose(actor, 4) }
        {
            let target = [pose[12], pose[13], pose[14]];
            if target.iter().all(|v| v.is_finite()) {
                const DRIFT: f32 = 0.025;
                cur[0] += (target[0] - cur[0]) * DRIFT;
                cur[1] += (target[1] - cur[1]) * DRIFT;
                cur[2] += (target[2] - cur[2]) * DRIFT;
                strike.center = Some(cur);
                ACTIVE.with(|table| table[owner][index] = Some(strike));
            }
        }
        return u32::from(
            strike
                .center
                .is_some_and(|point| unsafe { contact.submit_world_sphere(point, radius) }),
        );
    }
    let (group, slot) = unsafe { action::current(actor) };
    let (clip, starts_right) = match (action::custom_id(group, slot), strike.shape) {
        (
            Some(
                battle::ACT_COMBO_2
                | battle::ACT_COMBO_2_FROM_DASH
                | battle::ACT_COMBO_2_FROM_BURST,
            ),
            SHAPE_MELEE_1 | SHAPE_MELEE_4 | SHAPE_X2_SWEEP,
        ) => (1402, false),
        (
            Some(battle::ACT_RISING_SLASH),
            SHAPE_MELEE_2 | SHAPE_MELEE_5 | SHAPE_RISING_MELEE | SHAPE_RISING_BALL,
        ) => (1405, true),
        _ => return 0,
    };
    let right = motion::right_hand(clip, unsafe { MotionFrame::sample(actor) });
    if let Some(groups) = contact.shape_groups()
        && let Some(hand) = groups.get(u8::from(right != starts_right))
    {
        contact.set_shape_group(hand);
    }
    0
}

#[allow(clippy::too_many_arguments)]
pub unsafe fn submit_strike(
    actor: u32,
    shape_idx: usize,
    motion_value: u16,
    bonus_pct: u8,
    delay: f32,
    duration: f32,
    stun: u8,
    hitstop: u8,
    is_blast: bool,
) {
    unsafe {
        submit_strike_tagged(
            actor,
            shape_idx,
            motion_value,
            bonus_pct,
            delay,
            duration,
            stun,
            hitstop,
            is_blast,
            0,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub unsafe fn submit_strike_tagged(
    actor: u32,
    shape_idx: usize,
    motion_value: u16,
    bonus_pct: u8,
    delay: f32,
    duration: f32,
    stun: u8,
    hitstop: u8,
    is_blast: bool,
    tag: u16,
) {
    let Some(shape) = SHAPES.get(shape_idx).and_then(|s| unsafe { s.load() }) else {
        return;
    };
    let strike = Strike {
        delay,
        duration,
        power: StrikePower {
            motion: motion_value,
            bonus: bonus_pct,
        },
        damage: if is_blast {
            DamageKind::Impact
        } else {
            DamageKind::Slash
        },
        stun,
        hitstop,
        deflectable: !is_blast,
        reaction: MonsterReaction::Native,
    };
    let blades = BLADE_CONTACT_OFFSETS.map(|off| actor + off);
    let previous = blades.map(|hit| unsafe { serial(hit) });
    let policy = mhgu_sdk::combat::hit::HitPolicy {
        tag,
        ..mhgu_sdk::combat::hit::HitPolicy::DEFAULT
    };
    if !policy.strike(actor, &strike, &shape) {
        return;
    }
    // GU chooses a free slot and may reuse either one for the next segment.
    for (i, hit) in blades.into_iter().enumerate() {
        let id = unsafe { serial(hit) };
        if id != previous[i] {
            let radius = match shape_idx {
                SHAPE_SHOT | SHAPE_RISING_SHOT | SHAPE_HEAVY_SHOT | SHAPE_DIVE | SHAPE_SLAM => {
                    shape.single_sphere_radius()
                }
                _ => None,
            };
            let active = ActiveStrike {
                actor,
                serial: id,
                shape: shape_idx,
                radius,
                center: None,
            };
            let owner = crate::party::slot_of(actor);
            ACTIVE.with(|table| table[owner][i] = Some(active));
            break;
        }
    }
}
