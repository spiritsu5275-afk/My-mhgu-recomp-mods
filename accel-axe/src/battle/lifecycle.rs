//! One local action owns its event masks, pending branch and primary motion.
//! GU can take control without ever calling the private weapon dispatcher.
use super::{
    BattleState, BufferedInput, INIT, Ordering, PARTY_SLOTS, RawPad, SNAP_ACTOR, action, fx, gauge,
    hunter, media, motion, sync_local_snap, try_with_state, with_raw_pad,
};
use mhgu_sdk::character::Character;

#[derive(Clone, Copy)]
pub(super) struct ActionCursor {
    pub id: u8,
    packed: Option<u16>,
    pub hit_mask: u32,
    pub se_mask: u8,
    pub buf_cmd: BufferedInput,
    pub buf_ttl: f32,
    pub air_queued_cmd: u8,
}

impl ActionCursor {
    pub const EMPTY: Self = Self {
        id: u8::MAX,
        packed: None,
        hit_mask: 0,
        se_mask: 0,
        buf_cmd: BufferedInput::None,
        buf_ttl: 0.,
        air_queued_cmd: 0,
    };

    pub fn begin(id: u8) -> Self {
        Self { id, ..Self::EMPTY }
    }

    pub unsafe fn play(&mut self, actor: u32, clip: u16, start: f32, blend: f32) -> Option<u16> {
        self.packed = unsafe { motion::play(actor, clip, start, blend) };
        self.packed
    }

    pub fn clear_branch(&mut self) {
        self.buf_cmd = BufferedInput::None;
        self.buf_ttl = 0.;
    }

    pub unsafe fn owns(&self, actor: u32, id: u8) -> bool {
        self.id == id
            && unsafe { Character::from_raw(actor) }
                .is_some_and(|c| self.packed == Some(c.packed_motion()))
    }
}

impl BattleState {
    /// Only a fresh GU entry may start a new cursor. A previously interrupted
    /// slot stays invalid until GU returns control.
    pub(super) unsafe fn accepts(&mut self, actor: u32, custom: Option<u8>) -> bool {
        let Some(id) = custom else {
            self.interrupted = false;
            return true;
        };
        if !self.interrupted
            && (unsafe { action::waiting_to_start(actor) }
                || (self.actor == actor && unsafe { self.cursor.owns(actor, id) }))
        {
            return true;
        }
        unsafe { self.interrupt(actor) };
        false
    }

    /// Drop all action-local state together. Gauges live outside BattleState.
    pub(super) unsafe fn interrupt(&mut self, actor: u32) {
        if self.interrupted {
            return;
        }
        let _gauge_scope = gauge::scope(actor);
        *self = BattleState {
            actor,
            interrupted: true,
            ..INIT
        };
        sync_local_snap(self);
        with_raw_pad(actor, |pad| *pad = RawPad::default());
        motion::ROLL.clear_for(actor);
        gauge::set_hit_profile(0., 0.);
        gauge::set_charge_primed_spin(false);
        unsafe {
            media::cancel_contacts(actor);
            fx::stop_for(actor);
        }
    }
}

/// Playback.observe runs before GU 282DA8 checks the priority bit, even when
/// the input filter and normal equipment update are both bypassed.
pub(super) unsafe fn observe_controlled() {
    for slot in 0..PARTY_SLOTS {
        let actor = SNAP_ACTOR[slot].load(Ordering::Relaxed);
        if actor == 0 || !unsafe { hunter::is_quest(actor) } {
            continue;
        }
        if unsafe {
            action::forced(actor)
                || action::current(actor).0 == 64
                || !hunter::is_alive(actor)
                || hunter::is_restrained(actor)
        } {
            try_with_state(actor, |b| {
                if b.actor == actor {
                    unsafe { b.interrupt(actor) };
                }
            });
        }
    }
}
