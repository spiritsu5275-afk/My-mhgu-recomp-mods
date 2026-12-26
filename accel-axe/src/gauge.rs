//! Fuel Gauge (燃料槽: 0..100, 0.5-unit HD) + Accel Gauge (爆速槽: 0..100, 4-zone W/Y/O/R 0.5-unit HD)
//! + Overheat (贷款释放 15s) + Overburn (过燃释放 10s) + 4-Tier Full Accel scaling.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use mhgu_sdk::{
    combat::{collision::hurt::MonsterSpawn, melee::StrikePower},
    sync::Shared,
    weapon::style::hud::{
        GaugePlate, METER_SPRITES, Meter, MeterOverlay, MeterPanel, MeterSprite, MeterTrack, Signal,
    },
};

/// 1.5x HD Fuel Gauge + Icons + 12-step Overheat Glow (`GUI\xr_ax\gauge`, 5760x1024 = 24x10 cells of 240x96).
pub static ART_FUEL: GaugePlate =
    GaugePlate::new(0x4D48_5852, cr"GUI\xr_ax\gauge", [0.; 4]).with_cells(24, [240, 96]);

/// 2.0x HD 4-Zone Accel Gauge (`GUI\xr_ax\gauge_sub`, 2240x1024 = 7x32 cells of 320x32).
/// Zones: 0..40 White, 40..70 Yellow, 70..90 Orange, 90..100 Red (0.5-unit precision!).
pub static ART_ACCEL: GaugePlate =
    GaugePlate::new(0x4D48_5853, cr"GUI\xr_ax\gauge_sub", [0.; 4]).with_cells(7, [320, 32]);

pub const FUEL_SEGMENT: u16 = 20;
pub const FUEL_SEGMENTS: u8 = 5;
pub const FUEL_MAX: f32 = 100.0;
pub const ACCEL_MAX: f32 = 100.0;

// 60 Hz frame basis rates:
const FUEL_REGEN_PER_FRAME: f32 = 2.0 / 60.0;
const CHARGED_DASH_FUEL_DRAIN_PER_FRAME: f32 = 2.0 / 60.0;
const CHARGED_DASH_ACCEL_GAIN_PER_FRAME: f32 = 1.0 / 60.0;
const ACCEL_DECAY_NORMAL_PER_FRAME: f32 = 1.65 / 60.0;
const ACCEL_HOLD_FRAMES: f32 = 10.0 * 60.0;
const FA_DECAY_PAUSE_FRAMES: f32 = 1.0 * 60.0;
const ACCEL_FULL_GRACE_FRAMES: f32 = 6.0 * 60.0;

// Overheat (贷款释放): 15s lock, early clear at Fuel >= 30, 0.5s smooth fade-out!
const OVERHEAT_DURATION_FRAMES: f32 = 15.0 * 60.0;
const OVERHEAT_EARLY_CLEAR_FUEL: f32 = 30.0;
const OVERHEAT_FADE_FRAMES: f32 = 30.0; // 0.5s

// Overburn (过燃释放): 10s no-accel-gain penalty + force-exit Full Accel!
const OVERBURN_DURATION_FRAMES: f32 = 10.0 * 60.0;
pub const SPINNING_BURST_ACCEL_COST: f32 = 30.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SpendOutcome {
    Denied,
    Normal,
    OverheatLoan,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OverheatTickEvent {
    None,
    Ended,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SpinSpendOutcome {
    Denied,
    Normal,
    ActivatedFree,
    Overburn,
}

#[derive(Clone, Copy)]
pub struct HitProfile {
    pub fuel_per_hit: f32,
    pub accel_per_hit: f32,
}

impl HitProfile {
    pub const ZERO: Self = Self {
        fuel_per_hit: 0.0,
        accel_per_hit: 0.0,
    };
}

#[derive(Clone, Copy)]
struct GaugeState {
    actor: u32,
    fuel: f32,
    accel: f32,
    full_accel: bool,
    accel_decay_hold: f32,
    fa_decay_pause: f32,
    full_grace_frames: f32,
    overheat_frames: f32,
    overheat_fade_frames: f32,
    overburn_frames: f32,
    hit_profile: HitProfile,
    charge_primed_spin: bool,
    anim_ticks: f32,
}

const EMPTY: GaugeState = GaugeState {
    actor: 0,
    fuel: FUEL_MAX,
    accel: 0.0,
    full_accel: false,
    accel_decay_hold: 0.0,
    fa_decay_pause: 0.0,
    full_grace_frames: 0.0,
    overheat_frames: 0.0,
    overheat_fade_frames: 0.0,
    overburn_frames: 0.0,
    hit_profile: HitProfile::ZERO,
    charge_primed_spin: false,
    anim_ticks: 0.0,
};

static GAUGES: Shared<[GaugeState; crate::party::PLAYER_COUNT]> =
    Shared::new([EMPTY; crate::party::PLAYER_COUNT]);
static ACTIVE_ACTOR: AtomicU32 = AtomicU32::new(0);
static SNAP_ACTOR: [AtomicU32; crate::party::PLAYER_COUNT] =
    [const { AtomicU32::new(0) }; crate::party::PLAYER_COUNT];
static SNAP_FULL_ACCEL: [AtomicBool; crate::party::PLAYER_COUNT] =
    [const { AtomicBool::new(false) }; crate::party::PLAYER_COUNT];
static SNAP_OVERHEAT: [AtomicBool; crate::party::PLAYER_COUNT] =
    [const { AtomicBool::new(false) }; crate::party::PLAYER_COUNT];

/// RAII scope selecting which controlled hunter slot zero-arg gauge helpers target.
pub struct ActiveScope(u32);

impl Drop for ActiveScope {
    fn drop(&mut self) {
        ACTIVE_ACTOR.store(self.0, Ordering::Relaxed);
    }
}

#[inline]
pub fn scope(actor: u32) -> ActiveScope {
    let prev = ACTIVE_ACTOR.swap(actor, Ordering::Relaxed);
    ActiveScope(prev)
}

#[inline]
fn find_snap_slot(actor: u32) -> Option<usize> {
    if actor == 0 {
        return None;
    }
    for i in 0..crate::party::PLAYER_COUNT {
        if SNAP_ACTOR[i].load(Ordering::Relaxed) == actor {
            return Some(i);
        }
    }
    None
}

#[inline]
fn sync_snap(slot: usize, g: &GaugeState) {
    if slot < crate::party::PLAYER_COUNT {
        SNAP_ACTOR[slot].store(g.actor, Ordering::Relaxed);
        SNAP_FULL_ACCEL[slot].store(g.full_accel, Ordering::Relaxed);
        SNAP_OVERHEAT[slot].store(g.overheat_frames > 0.0, Ordering::Relaxed);
    }
}

#[inline]
fn with_active<R>(f: impl FnOnce(usize, &mut GaugeState) -> R) -> R {
    let actor = ACTIVE_ACTOR.load(Ordering::Relaxed);
    GAUGES.with(|table| {
        let slot = if actor != 0 {
            table
                .iter()
                .position(|g| g.actor == actor)
                .unwrap_or_else(|| crate::party::slot_of(actor))
        } else {
            0
        };
        f(slot, &mut table[slot])
    })
}

pub fn reset(actor: u32) {
    GAUGES.with(|table| {
        if actor == 0 {
            for (slot, g) in table.iter_mut().enumerate() {
                *g = EMPTY;
                sync_snap(slot, g);
            }
            return;
        }
        let slot = table
            .iter()
            .position(|g| g.actor == actor)
            .unwrap_or_else(|| crate::party::slot_of(actor));
        table[slot] = GaugeState { actor, ..EMPTY };
        sync_snap(slot, &table[slot]);
    });
}

pub fn clear_for(actor: u32) {
    if actor == 0 {
        return;
    }
    GAUGES.with(|table| {
        for (slot, g) in table.iter_mut().enumerate() {
            if g.actor == actor {
                *g = EMPTY;
                sync_snap(slot, g);
            }
        }
    });
}

pub fn set_hit_profile(fuel_per_hit: f32, accel_per_hit: f32) {
    with_active(|_, g| {
        g.hit_profile = HitProfile {
            fuel_per_hit,
            accel_per_hit,
        };
    });
}

pub fn set_charge_primed_spin(primed: bool) {
    with_active(|_, g| g.charge_primed_spin = primed);
}

pub fn is_overheated(actor: u32) -> bool {
    find_snap_slot(actor).is_some_and(|i| SNAP_OVERHEAT[i].load(Ordering::Relaxed))
}

pub fn local_overheated() -> bool {
    let actor = ACTIVE_ACTOR.load(Ordering::Relaxed);
    if actor != 0 {
        is_overheated(actor)
    } else {
        SNAP_OVERHEAT[0].load(Ordering::Relaxed)
    }
}

/// Check if an attack with `cost` can be launched (allows Overheat loan when `!overheated && fuel > 0`).
pub fn can_afford_attack(cost: f32) -> bool {
    if cost <= 0.0 {
        return true;
    }
    with_active(|_, g| g.overheat_frames <= 0.0 && g.fuel > 0.001)
}

/// Spend ATTACK fuel cost (`0.8x` in Full Accel). Supports `贷款释放` (Overheat 15s):
/// - Blocked during Overheat (EVEN in Full Accel!).
/// - If `fuel >= eff_cost`: normal spend.
/// - If `0 < fuel < eff_cost`: sets `fuel = 0`, starts 15s Overheat, returns `OverheatLoan`.
pub fn spend_attack_fuel(cost: f32) -> SpendOutcome {
    if cost <= 0.0 {
        return SpendOutcome::Normal;
    }
    with_active(|slot, g| {
        if g.overheat_frames > 0.0 {
            return SpendOutcome::Denied;
        }
        let eff_cost = if g.full_accel { cost * 0.8 } else { cost };
        if g.fuel + 0.001 >= eff_cost {
            g.fuel = (g.fuel - eff_cost).max(0.0);
            SpendOutcome::Normal
        } else if g.fuel > 0.001 {
            g.fuel = 0.0;
            g.overheat_frames = OVERHEAT_DURATION_FRAMES;
            g.overheat_fade_frames = 0.0;
            sync_snap(slot, g);
            SpendOutcome::OverheatLoan
        } else {
            SpendOutcome::Denied
        }
    })
}

/// Spend ATTACK fuel for Special Charge release (`30F`):
/// - Cannot bypass active Overheat (`overheat_frames > 0.0`).
/// - If `y_drained_fuel` is true (Fuel was lowered by holding `Y` during this Special Charge)
///   and current Fuel is below `30.0` (including `0.0`!), still allows firing `ACT_FULL_BURST`
///   as an `OverheatLoan` (clamps Fuel to `0`, triggers 15s Overheat penalty)!
/// - Otherwise uses standard `spend_attack_fuel(cost)`.
pub fn spend_special_charge_attack_fuel(cost: f32, y_drained_fuel: bool) -> SpendOutcome {
    if !y_drained_fuel {
        return spend_attack_fuel(cost);
    }
    with_active(|slot, g| {
        if g.overheat_frames > 0.0 {
            return SpendOutcome::Denied;
        }
        if g.fuel + 0.001 < 30.0 {
            g.fuel = 0.0;
            g.overheat_frames = OVERHEAT_DURATION_FRAMES;
            g.overheat_fade_frames = 0.0;
            sync_snap(slot, g);
            SpendOutcome::OverheatLoan
        } else {
            let eff_cost = if g.full_accel { cost * 0.8 } else { cost };
            g.fuel = (g.fuel - eff_cost).max(0.0);
            SpendOutcome::Normal
        }
    })
}

/// Spend MOBILITY fuel cost (Dash start, Charged Dash start, Pivot, Charged Pivot, Back Avoid, Jet Jump):
/// - Strictly requires fuel (NO Overheat loan!).
/// - Blocked during Overheat (EVEN in Full Accel!).
/// - Outside Overheat, costs 0 during Full Accel!
pub fn spend_mobility_fuel(cost: f32) -> bool {
    if cost <= 0.0 {
        return true;
    }
    with_active(|_, g| {
        if g.overheat_frames > 0.0 {
            return false;
        }
        if g.full_accel {
            return true;
        }
        if g.fuel + 0.001 >= cost {
            g.fuel = (g.fuel - cost).max(0.0);
            true
        } else {
            false
        }
    })
}

/// Charged Dash continuous loop tick: drains 2.0/s Fuel (EVEN during Full Accel!),
/// pauses passive Fuel regen, and recovers +1.0/s Accel Gauge (unless Overburned)!
pub fn tick_charged_dash(raw_dt: f32) -> bool {
    with_active(|_, g| {
        if g.overheat_frames > 0.0 {
            return false;
        }
        let drain = raw_dt * CHARGED_DASH_FUEL_DRAIN_PER_FRAME;
        g.fuel = (g.fuel - drain).max(0.0);
        if g.overburn_frames <= 0.0 {
            let gain = raw_dt * CHARGED_DASH_ACCEL_GAIN_PER_FRAME;
            let prev = g.accel;
            g.accel = (g.accel + gain).min(ACCEL_MAX);
            if g.accel >= 99.5 {
                g.accel = ACCEL_MAX;
                if prev < 99.5 {
                    g.full_grace_frames = ACCEL_FULL_GRACE_FRAMES;
                }
            }
            if g.full_accel {
                // v1.4 Edition 2: During Full Accel, recovering Accel pauses decay for 2s (NON-refreshable!).
                if g.fa_decay_pause <= 0.0 {
                    g.fa_decay_pause = FA_DECAY_PAUSE_FRAMES;
                }
            } else {
                g.accel_decay_hold = ACCEL_HOLD_FRAMES;
            }
        }
        g.fuel > 0.01
    })
}

/// Dash Charge (`冲刺蓄力派生`) continuous Fuel drain (Item 6):
/// - `5.0/s` normal, `7.0/s` with Focus (`集中`), capped at `15.0` total consumed per charge!
/// - Leaves at least `0.2` Fuel so releasing A2/Spinning Combo can still fire via `贷款释放` if low.
/// Returns the actual Fuel consumed this tick (`0.0` once capped or depleted).
pub fn tick_dash_charge(raw_dt: f32, focus_equipped: bool, already_consumed: f32) -> f32 {
    const MAX_CONSUME: f32 = 15.0;
    let remaining_cap = (MAX_CONSUME - already_consumed).max(0.0);
    if remaining_cap <= 0.001 {
        return 0.0;
    }
    with_active(|_, g| {
        if g.overheat_frames > 0.0 {
            return 0.0;
        }
        let rate = if focus_equipped { 7.0 / 60.0 } else { 5.0 / 60.0 };
        let want = (raw_dt * rate).min(remaining_cap);
        let avail = (g.fuel - 0.20).max(0.0);
        let take = want.min(avail);
        g.fuel = (g.fuel - take).max(0.0);
        take
    })
}

/// beta3.12 Special Charge continuous Fuel/Accel conversion tick:
/// - Default mode (`!reverse_y`):
///   - Fuel recovery: Lv1 `+5/s`, Lv2 `+10/s`, Lv3 `+15/s` (stops at 100; early-clears Overheat at >= 30!).
///   - Accel drain: Lv1 `-3.2/s`, Lv2 `-8/s`, Lv3 `-12/s` (pauses once Fuel == 100; stops at 0!).
/// - Reverse mode (`reverse_y`, pre-holding `Y` during startup or holding `Y` during charge):
///   - Fuel drain: Lv1 `-5/s`, Lv2 `-10/s`, Lv3 `-15/s` (pauses once Accel == 100; stops at 0!).
///   - Accel recovery: Lv1 `+3.2/s`, Lv2 `+8/s`, Lv3 `+12/s` (stops at 100; STOPS IMMEDIATELY once Fuel == 0; blocked during Overburn!).
/// Returns `(accel_hit_zero, overheat_ended, fuel_drained_by_y)`.
pub fn tick_special_charge(raw_dt: f32, stage: u8, reverse_y: bool) -> (bool, bool, bool) {
    with_active(|slot, g| {
        let fuel_rate = match stage {
            1 => 5.0 / 60.0,
            2 => 10.0 / 60.0,
            3.. => 15.0 / 60.0,
            _ => 0.0,
        };
        let accel_rate = match stage {
            1 => 3.2 / 60.0,
            2 => 8.0 / 60.0,
            3.. => 12.0 / 60.0,
            _ => 0.0,
        };
        if fuel_rate <= 0.0 && accel_rate <= 0.0 {
            return (false, false, false);
        }

        if reverse_y {
            // Reverse Fuel -> Accel conversion (`Y` held):
            // Once Fuel hits 0, Accel recovery stops immediately!
            let mut drained_fuel = false;
            if g.fuel > 0.001 {
                if g.accel < ACCEL_MAX - 0.01 {
                    let prev_fuel = g.fuel;
                    g.fuel = (g.fuel - raw_dt * fuel_rate).max(0.0);
                    if g.fuel <= 0.001 {
                        g.fuel = 0.0;
                    }
                    drained_fuel = g.fuel < prev_fuel;
                    if g.overburn_frames <= 0.0 {
                        let prev = g.accel;
                        g.accel = (g.accel + raw_dt * accel_rate).min(ACCEL_MAX);
                        if g.full_accel {
                            if g.fa_decay_pause <= 0.0 {
                                g.fa_decay_pause = FA_DECAY_PAUSE_FRAMES;
                            }
                        } else {
                            g.accel_decay_hold = ACCEL_HOLD_FRAMES;
                            if prev < 99.5 && g.accel >= 99.5 {
                                g.full_grace_frames = ACCEL_FULL_GRACE_FRAMES;
                            }
                        }
                    }
                }
            } else {
                g.fuel = 0.0;
            }
            sync_snap(slot, g);
            return (false, false, drained_fuel);
        }

        // Default Accel -> Fuel conversion:
        let mut overheat_ended = false;
        if fuel_rate > 0.0 && g.fuel < FUEL_MAX {
            g.fuel = (g.fuel + raw_dt * fuel_rate).min(FUEL_MAX);
            if g.overheat_frames > 0.0 && g.fuel + 0.001 >= OVERHEAT_EARLY_CLEAR_FUEL {
                g.overheat_frames = 0.0;
                g.overheat_fade_frames = OVERHEAT_FADE_FRAMES;
                overheat_ended = true;
            }
        }

        let mut depleted = false;
        // Pause Accel high-speed drain once Fuel is full (100)!
        if g.fuel < FUEL_MAX - 0.01 {
            if g.accel > 0.0 {
                g.accel = (g.accel - raw_dt * accel_rate).max(0.0);
                if g.accel <= 0.001 {
                    g.accel = 0.0;
                    depleted = true;
                    if g.full_accel {
                        g.full_accel = false;
                        g.full_grace_frames = 0.0;
                    }
                }
            } else {
                depleted = true;
            }
        }
        sync_snap(slot, g);
        (depleted, overheat_ended, false)
    })
}

pub fn can_activate_full_accel() -> bool {
    with_active(|_, g| !g.full_accel && g.accel >= 99.5)
}

pub fn activate_full_accel() -> bool {
    with_active(|slot, g| {
        let ok = if !g.full_accel && g.accel >= 99.5 {
            g.full_accel = true;
            g.accel = ACCEL_MAX;
            g.accel_decay_hold = 0.0;
            g.fa_decay_pause = 0.0;
            g.full_grace_frames = 0.0;
            true
        } else {
            false
        };
        sync_snap(slot, g);
        ok
    })
}

/// beta3.5 `*1`: Manually exit Full Accel via neutral `Select` while preserving current Accel gauge progress!
pub fn deactivate_full_accel_keep_gauge() -> bool {
    with_active(|slot, g| {
        let ok = if g.full_accel {
            g.full_accel = false;
            g.accel_decay_hold = 0.0;
            g.fa_decay_pause = 0.0;
            g.full_grace_frames = 0.0;
            true
        } else {
            false
        };
        sync_snap(slot, g);
        ok
    })
}

/// Spend 30 Accel for Spinning Burst (`霸玉大回旋爆破斩`):
/// - If NOT yet in Full Accel (called from Full Charge `R1` with `accel == 100`):
///   activates Full Accel with **ZERO Accel cost** (`accel` stays `100`, returns `ActivatedFree`)!
/// - If in Full Accel with `accel >= 30`: deducts 30, stays in Full Accel (`Normal`).
/// - If in Full Accel with `0 < accel < 30`: **过燃释放** -> `accel = 0`, force-exits FA (no anim), 10s Overburn!
pub fn spend_spinning_burst_accel(allow_activate_from_full: bool) -> SpinSpendOutcome {
    with_active(|slot, g| {
        if !g.full_accel {
            if allow_activate_from_full && g.accel >= 99.5 {
                g.full_accel = true;
                g.accel = ACCEL_MAX;
                g.accel_decay_hold = 0.0;
                g.fa_decay_pause = 0.0;
                g.full_grace_frames = 0.0;
                sync_snap(slot, g);
                return SpinSpendOutcome::ActivatedFree;
            }
            return SpinSpendOutcome::Denied;
        }
        if g.accel + 0.001 >= SPINNING_BURST_ACCEL_COST {
            g.accel = (g.accel - SPINNING_BURST_ACCEL_COST).max(0.0);
            if g.accel <= 0.001 {
                g.accel = 0.0;
                g.full_accel = false;
                g.fa_decay_pause = 0.0;
            }
            sync_snap(slot, g);
            SpinSpendOutcome::Normal
        } else if g.accel > 0.001 {
            // 过燃释放: Accel -> 0, force-exit Full Accel with NO animation, 10s Overburn penalty!
            g.accel = 0.0;
            g.full_accel = false;
            g.accel_decay_hold = 0.0;
            g.fa_decay_pause = 0.0;
            g.full_grace_frames = 0.0;
            g.overburn_frames = OVERBURN_DURATION_FRAMES;
            sync_snap(slot, g);
            SpinSpendOutcome::Overburn
        } else {
            SpinSpendOutcome::Denied
        }
    })
}

pub fn is_full_accel(actor: u32) -> bool {
    if let Some(slot) = find_snap_slot(actor) {
        return SNAP_FULL_ACCEL[slot].load(Ordering::Relaxed);
    }
    crate::battle::peer_is_full_accel(actor)
}

/// beta3.5 Full Accel 4-tier physical attack bonus (additive with Charged Dash +15%!):
/// - `< 40`: +5% (`1.05x`)
/// - `40..70`: +15% (`1.15x`)
/// - `70..90`: +20% (`1.20x`)
/// - `>= 90`: +25% (`1.25x`)
pub fn attack_bonus_pct() -> u8 {
    with_active(|_, g| {
        if !g.full_accel {
            0
        } else if g.accel >= 90.0 {
            25
        } else if g.accel >= 70.0 {
            20
        } else if g.accel >= 40.0 {
            15
        } else {
            5
        }
    })
}

/// beta3.5 Full Accel 4-tier Jet Jump height multiplier:
/// - Normal: `1.00x`
/// - `< 40`: `1.02x`
/// - `40..70`: `1.05x`
/// - `70..90`: `1.10x`
/// - `>= 90`: `1.20x`
pub fn jump_height_mult() -> f32 {
    with_active(|_, g| {
        if !g.full_accel {
            1.0
        } else if g.accel >= 90.0 {
            1.20
        } else if g.accel >= 70.0 {
            1.10
        } else if g.accel >= 40.0 {
            1.05
        } else {
            1.02
        }
    })
}

/// Full Accel 4-tier global action speed multiplier (excluded on Charge / Special Charge startup!):
/// - `< 70`: `1.02x`
/// - `70..90`: `1.05x`
/// - `>= 90`: `1.10x`
pub fn speed_rate() -> f32 {
    with_active(|_, g| {
        if !g.full_accel {
            1.0
        } else if g.accel >= 90.0 {
            1.10
        } else if g.accel >= 70.0 {
            1.05
        } else {
            1.02
        }
    })
}

/// Full Accel 4-tier Accel decay rate (per 60 Hz frame, Item 14):
/// - `>= 90`: `-6.6/s`
/// - `70..90`: `-4.95/s`
/// - `40..70`: `-3.3/s`
/// - `< 40`: `-1.65/s`
fn fa_decay_per_frame(accel: f32) -> f32 {
    if accel >= 90.0 {
        6.6 / 60.0
    } else if accel >= 70.0 {
        4.95 / 60.0
    } else if accel >= 40.0 {
        3.3 / 60.0
    } else {
        1.65 / 60.0
    }
}

/// Per-frame gauge tick (60 Hz `raw_dt`):
/// - `pause_fuel_regen`: `true` during Jet Dash / Charged Dash / Special Charge.
/// - `pause_accel_decay`: `true` during ANY Charge or Dash (even in Full Accel!).
pub fn tick(
    actor: u32,
    raw_dt: f32,
    pause_fuel_regen: bool,
    pause_accel_decay: bool,
) -> OverheatTickEvent {
    GAUGES.with(|table| {
        let slot = table
            .iter()
            .position(|g| g.actor == actor)
            .unwrap_or_else(|| crate::party::slot_of(actor));
        let g = &mut table[slot];
        if g.actor != actor {
            *g = GaugeState { actor, ..EMPTY };
        }
        g.anim_ticks = (g.anim_ticks + raw_dt) % 6000.0;

        let mut oh_ev = OverheatTickEvent::None;

        // Overheat timer (continues even while sheathed / neutral!)
        if g.overheat_frames > 0.0 {
            g.overheat_frames = (g.overheat_frames - raw_dt).max(0.0);
            if g.overheat_frames <= 0.0 || g.fuel + 0.001 >= OVERHEAT_EARLY_CLEAR_FUEL {
                g.overheat_frames = 0.0;
                g.overheat_fade_frames = OVERHEAT_FADE_FRAMES;
                oh_ev = OverheatTickEvent::Ended;
            }
        } else if g.overheat_fade_frames > 0.0 {
            g.overheat_fade_frames = (g.overheat_fade_frames - raw_dt).max(0.0);
        }

        // Overburn 10s timer
        if g.overburn_frames > 0.0 {
            g.overburn_frames = (g.overburn_frames - raw_dt).max(0.0);
        }

        // Fuel passive regen (+2.0/s, paused during Overheat, Dash, or Special Charge!)
        if g.overheat_frames <= 0.0 && !pause_fuel_regen && g.fuel < FUEL_MAX {
            g.fuel = (g.fuel + raw_dt * FUEL_REGEN_PER_FRAME).min(FUEL_MAX);
        }

        // Accel Gauge decay rules (paused completely during Charge, Special Charge, Dash, Charged Dash, Jet Jump!):
        // - Non-FA: 1.65/s decay once 10s refreshable post-recovery hold expires (cleared on FA entry).
        // - Full Accel: 2s non-refreshable decay pause triggered on ANY Accel recovery!
        if !pause_accel_decay {
            if g.full_accel {
                if g.fa_decay_pause > 0.0 {
                    g.fa_decay_pause = (g.fa_decay_pause - raw_dt).max(0.0);
                } else {
                    let decay = fa_decay_per_frame(g.accel);
                    g.accel = (g.accel - raw_dt * decay).max(0.0);
                    if g.accel <= 0.001 {
                        g.accel = 0.0;
                        g.full_accel = false;
                        g.accel_decay_hold = 0.0;
                        g.fa_decay_pause = 0.0;
                        g.full_grace_frames = 0.0;
                    }
                }
            } else if g.accel > 0.0 {
                if g.accel_decay_hold > 0.0 {
                    g.accel_decay_hold = (g.accel_decay_hold - raw_dt).max(0.0);
                } else {
                    g.accel = (g.accel - raw_dt * ACCEL_DECAY_NORMAL_PER_FRAME).max(0.0);
                }
            }
        }

        sync_snap(slot, g);
        oh_ev
    })
}

/// Strike contact callback: applies exact per-hit Fuel & Accel recovery!
/// Also checks Overheat early-clear when Fuel hits `>= 30.0`, and blocks Accel gain during Overburn!
pub extern "C" fn on_hit(
    actor: u32,
    _power: StrikePower,
    _affinity: f32,
    _target: Option<&MonsterSpawn>,
) {
    if actor == 0 {
        return;
    }
    GAUGES.with(|table| {
        let Some(slot) = table.iter().position(|g| g.actor == actor) else {
            return;
        };
        let g = &mut table[slot];
        let prof = g.hit_profile;
        if prof.fuel_per_hit > 0.0 {
            g.fuel = (g.fuel + prof.fuel_per_hit).min(FUEL_MAX);
            // Note: Overheat early-clear when `fuel >= 30.0` is detected cleanly on next `tick`
            // so `battle.rs` gets `OverheatTickEvent::Ended` and plays hatch-close + fade-out SFX!
        }
        if prof.accel_per_hit > 0.0 && g.overburn_frames <= 0.0 {
            if g.full_accel {
                // beta3.5: Full Accel grants 1.5x Accel recovery on attacks that recover Accel!
                g.accel = (g.accel + prof.accel_per_hit * 1.5).min(ACCEL_MAX);
                // v1.4 Edition 2: 2s non-refreshable Full Accel decay pause on Accel recovery!
                if g.fa_decay_pause <= 0.0 {
                    g.fa_decay_pause = FA_DECAY_PAUSE_FRAMES;
                }
            } else {
                g.accel = (g.accel + prof.accel_per_hit).min(ACCEL_MAX);
                if g.accel >= 99.5 {
                    g.accel = ACCEL_MAX;
                }
                g.accel_decay_hold = ACCEL_HOLD_FRAMES;
            }
        }
        sync_snap(slot, g);
    });
}

/// Compose the HD 0.5-unit-precision Plan D MHXR HUD:
/// - `ART_FUEL` (`GUI\xr_ax\gauge`, `240x96` @ `scale=0.5867`): Fuel `0..=200` (gray backing, zero gap)
///   + Icons + FA rim + 12-step crimson Overheat pulse/fade border!
/// - `ART_ACCEL` (`GUI\xr_ax\gauge_sub`, `320x32` @ `scale=0.44`): 4-zone W/Y/O/R Accel `0..=200`
///   + FA rim + Overburn warning border!
fn artwork(g: &GaugeState, active: bool) -> [MeterSprite; METER_SPRITES] {
    let mut sprites = [MeterSprite::default(); METER_SPRITES];
    let fuel_scale = [0.5866667, 0.5866667]; // 240x96 * 0.5867 = 140.8x56.3 (matches 160x64 @ 0.88)
    let accel_scale = [0.44, 0.44];          // 320x32 * 0.44   = 140.8x14.1 (matches 160x16 @ 0.88)

    let sp_fuel = |frame: u16, x: f32, y: f32| MeterSprite {
        atlas: Some(&ART_FUEL),
        frame,
        centered: false,
        offset: [x, y],
        scale: fuel_scale,
    };
    let sp_accel = |frame: u16, x: f32, y: f32| MeterSprite {
        atlas: Some(&ART_ACCEL),
        frame,
        centered: false,
        offset: [x, y],
        scale: accel_scale,
    };

    let fuel = if active { g.fuel } else { 0.0 };
    let accel = if active { g.accel } else { 0.0 };
    let full_accel = active && g.full_accel;
    let accel_ready = active && !full_accel && accel + 0.001 >= ACCEL_MAX;
    let overheated = active && g.overheat_frames > 0.0;
    let overburned = active && g.overburn_frames > 0.0;
    let pulse = ((g.anim_ticks as u32) / 14) & 1 == 0;

    // 0: Curved 5-segment Fuel Gauge (`0.0..=100.0` at exact 0.5-unit precision -> cells `0..=200`!)
    let fuel_half = (fuel * 2.0 + 0.5).clamp(0.0, 200.0) as u16;
    sprites[0] = sp_fuel(fuel_half, 136.0, -4.0);

    // 1: Left MHXR Hagyoku Hex Core (Silver-Blue -> Ready Gold Halo -> Crimson FA pulse)
    let hex_frame = if full_accel {
        if pulse { 217 } else { 216 }
    } else if accel_ready {
        if pulse { 215 } else { 214 }
    } else {
        214
    };
    sprites[1] = sp_fuel(hex_frame, 112.0, 4.0);

    // 2: Right Inner Cyan Arc (lit when Fuel >= 30 and not Overheated)
    let cyan_frame = if fuel >= 30.0 && !overheated { 219 } else { 218 };
    sprites[2] = sp_fuel(cyan_frame, 269.0, 6.0);

    // 3: Right Outer Orange Arc (lit when Full Accel ready/active or Spinning Burst primed)
    let orange_frame = if full_accel || accel_ready || (active && g.charge_primed_spin) {
        if pulse { 222 } else { 221 }
    } else {
        220
    };
    sprites[3] = sp_fuel(orange_frame, 287.0, 6.0);

    // 4: Lower 4-Zone Accel Gauge (`0.0..=100.0` at exact 0.5-unit precision -> cells `0..=200`!)
    // White (0..30) -> Yellow (30..50) -> Orange (50..80) -> Red (80..100)!
    let accel_half = (accel * 2.0 + 0.5).clamp(0.0, 200.0) as u16;
    sprites[4] = sp_accel(accel_half, 152.0, 41.0);

    // 5: Fuel Bar Overlay — Overheat slow crimson pulse / 0.5s smooth fade-out OR Full Accel rim!
    if overheated {
        // Slow smooth crimson breathing (`~0.8s` half-period -> frames 202..=213)
        let wave = 0.5 + 0.5 * libm::sinf(g.anim_ticks * 0.068);
        let lvl = (3.0 + wave * 8.99).clamp(0.0, 11.0) as u16;
        sprites[5] = sp_fuel(202 + lvl, 136.0, -4.0);
    } else if active && g.overheat_fade_frames > 0.0 {
        // Smooth 0.5s fade-out across 12 alpha steps (`213 -> 202 -> hidden`)
        let frac = (g.overheat_fade_frames / OVERHEAT_FADE_FRAMES).clamp(0.0, 1.0);
        let lvl = (frac * 11.99).clamp(0.0, 11.0) as u16;
        sprites[5] = sp_fuel(202 + lvl, 136.0, -4.0);
    } else if full_accel {
        sprites[5] = sp_fuel(201, 136.0, -4.0);
    }

    // 6: Accel Bar Overlay — Overburn pulsing warning border OR Full Accel bright rim!
    if overburned {
        let wave = 0.5 + 0.5 * libm::sinf(g.anim_ticks * 0.14);
        let lvl = (wave * 3.99).clamp(0.0, 3.0) as u16;
        sprites[6] = sp_accel(202 + lvl, 152.0, 41.0);
    } else if full_accel {
        sprites[6] = sp_accel(201, 152.0, 41.0);
    }

    sprites
}

/// Native HUD meter (HD 0.5-unit Plan D MHXR artwork sprites + numeric fallback metadata).
pub extern "C" fn meter(actor: u32) -> Meter {
    GAUGES.with(|table| {
        let slot = table
            .iter()
            .position(|g| g.actor == actor)
            .unwrap_or_else(|| crate::party::slot_of(actor));
        let g = &table[slot];
        let active = g.actor != 0 && g.actor == actor;
        let charge = if active {
            (g.fuel + 0.5).clamp(0.0, FUEL_MAX) as u16
        } else {
            0
        };
        let accel_pct = if active {
            (((g.accel / ACCEL_MAX) * 100.0) + 0.5).clamp(0.0, 100.0) as u8
        } else {
            0
        };
        let accel_color = if g.accel >= 90.0 {
            0xFF_2A_2A_FF // Red (90..100)
        } else if g.accel >= 70.0 {
            0xFF_8C_1A_FF // Orange (70..90)
        } else if g.accel >= 40.0 {
            0xFF_EE_38_FF // Yellow (40..70)
        } else if accel_pct > 0 {
            0xF0_F4_FF_FF // White (0..40)
        } else {
            0x44_48_50_FF
        };
        let signal = if active && (g.full_accel || g.accel + 0.001 >= ACCEL_MAX) {
            Signal::Near
        } else {
            Signal::None
        };
        Meter {
            charge,
            units_per_segment: FUEL_SEGMENT,
            segments: FUEL_SEGMENTS,
            signal,
            tracks: [
                MeterTrack {
                    percent: accel_pct,
                    color: accel_color,
                },
                MeterTrack {
                    percent: 0,
                    color: 0,
                },
            ],
            overlay: MeterOverlay::default(),
            panel: MeterPanel::default(),
            sprites: artwork(g, active),
        }
    })
}
