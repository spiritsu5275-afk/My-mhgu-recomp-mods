//! MHXR Accel Axe (爆速斧) by knivesphere (Bilibili), adapted to the local GU SDK.
#![no_std]

extern crate alloc;

mod battle;
mod fx;
mod gauge;
mod media;
mod motion;
mod party;

use mhgu_sdk::weapon::{
    Weapon, WeaponId,
    controller::HunterController,
    registry::{self, WeaponRegistry},
    style::{RegisterError, Style, guard, hud, part_motion, remote, rules},
};
use mhgu_sdk::{archive, combat::hit};

#[cfg(any(feature = "class19", accel_axe_c19))]
const TYPE: WeaponId = WeaponId::new(19).unwrap();
#[cfg(not(any(feature = "class19", accel_axe_c19)))]
const TYPE: WeaponId = WeaponId::new(18).unwrap();

#[cfg(any(feature = "class19", accel_axe_c19))]
const STYLE_ID: u32 = 19;
#[cfg(not(any(feature = "class19", accel_axe_c19)))]
const STYLE_ID: u32 = 18;

#[cfg(any(feature = "class19", accel_axe_c19))]
const ICON_ID: u8 = 252;
#[cfg(not(any(feature = "class19", accel_axe_c19)))]
const ICON_ID: u8 = 253;

const ARCHIVE: &core::ffi::CStr = cr"arc\xr\accel_axe";

static CONTROLS: HunterController = HunterController {
    filter_input: Some(battle::input_filter),
    camera_lens: Some(battle::camera_lens),
    ..mhxr_sdk::weapon::controller(STYLE_ID, battle::update, battle::suspend, battle::exit)
};

extern "C" fn skill_applicable(skill: u32) -> i8 {
    // Highlight Focus (集中) and its compound skills as applicable on Accel Axe!
    if matches!(skill, 152 | 266 | 284 | 293) {
        1
    } else {
        -1
    }
}

static RULES: rules::Rules = rules::Rules {
    ground_motion: Some(motion::finish_ground_motion),
    skill_applicable: Some(skill_applicable),
    ..rules::Rules::EMPTY
};

static STYLE: Style = Style {
    id: STYLE_ID,
    weapon: TYPE.style_key(),
    independent: true,
    art_slots: 3,
    encode: Some(motion::encode),
    decode: Some(motion::decode),
    controls: Some(&CONTROLS),
    request: None,
    actions: battle::ACTIONS,
    guard: None,
    commands: Some(battle::run_commands),
};

#[allow(clippy::not_unsafe_ptr_arg_deref)]
mod entry {
    #[forge::entry]
    fn main() {
        super::battle::install_hyper_armor_hook();
        super::battle::install_stats_panel_hook();
        super::registry::when_ready(register);
    }

    extern "C" fn register() {
        if let Err(error) = super::register() {
            forge::log::prelude::warn!("Accel Axe registration failed: {error:?}");
        }
    }
}

#[cfg(any(feature = "english", accel_axe_en))]
const WEAPON_NAME: &core::ffi::CStr = c"Accel Axe";
#[cfg(not(any(feature = "english", accel_axe_en)))]
const WEAPON_NAME: &core::ffi::CStr = c"爆速斧";

#[cfg(any(feature = "english", accel_axe_en))]
const WEAPON_SHORT_NAME: &core::ffi::CStr = c"Accel Axe";
#[cfg(not(any(feature = "english", accel_axe_en)))]
const WEAPON_SHORT_NAME: &core::ffi::CStr = c"爆速斧";

#[cfg(any(feature = "english", accel_axe_en))]
const WEAPON_DESC: &core::ffi::CStr =
    c"Spend Fuel for jet dashes, aerial leaps, and blast charges. Fill the Accel Gauge to unleash Full Accel.";
#[cfg(not(any(feature = "english", accel_axe_en)))]
const WEAPON_DESC: &core::ffi::CStr =
    c"消耗燃料喷射突进、跃击与蓄力爆破。积满爆速槽可发动 Full Accel。";

#[cfg(any(feature = "english", accel_axe_en))]
const WEAPON_MANUAL: &str = include_str!("manual_en.txt");
#[cfg(not(any(feature = "english", accel_axe_en)))]
const WEAPON_MANUAL: &str = include_str!("manual.txt");

fn register() -> Result<(), RegisterError> {
    let registry = WeaponRegistry::current().ok_or(RegisterError::Invalid)?;
    registry.register_icon(ICON_ID, cr"GUI\xr_accel_axe\icon")?;
    registry.register(
        &Weapon {
            id: TYPE,
            ranged: false,
            icon: ICON_ID,
        },
        &STYLE,
        WEAPON_NAME,
        WEAPON_SHORT_NAME,
        WEAPON_DESC,
    )?;
    let components = mhxr_sdk::weapon::Components {
        archive: archive::Route {
            namespace: c"xr_ax",
            archive: ARCHIVE,
            dependency: None,
        },
        rules: &RULES,
        preload: motion::preload,
        playback: &battle::PLAYBACK,
        sheathe: Some(&motion::SHEATHE),
        manual: WEAPON_MANUAL,
    };
    if !unsafe { components.bind(&STYLE) }
        || !archive::bind(archive::Route {
            namespace: c"accel_axe",
            archive: ARCHIVE,
            dependency: None,
        })
        || !hit::bind(
            STYLE_ID,
            &hit::HitHooks {
                expand: Some(media::expand),
                on_resolved: Some(battle::on_hit_resolved),
                on_strike: Some(gauge::on_hit),
                physical: Some(&battle::PHYSICAL_POWER),
                ..Default::default()
            },
        )
        || !part_motion::bind(STYLE_ID, &motion::PARTS)
        || !hud::bind_meter(STYLE_ID, gauge::meter)
        || !guard::bind_in_place(STYLE_ID, battle::in_place_guard)
        || !remote::bind_position_state(STYLE_ID, &battle::POSITION)
        || !fx::bind(STYLE_ID)
    {
        return Err(RegisterError::Invalid);
    }
    // Opt into `0-mhgu-sdk`'s `mhgu::HunterPartyV1` simultaneous multi-hunter support
    // (returns `false` harmlessly on older SDK builds without `HunterPartyV1`).
    let _ = unsafe { party::enable_style(STYLE_ID) };
    Ok(())
}
