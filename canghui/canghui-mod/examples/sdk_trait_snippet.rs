//! Optional 0-Hook `0-mhgu-sdk` Integration Snippet (`frontier:canghui` TraitTemplate).
//!
//! If the upstream mod plugin ALREADY links against the `mhgu-sdk` crate, you can register
//! the Canghui raw-attack penalty through `mhgu::EquipmentTraitV1` instead of installing the
//! `0xE1FE4` hook directly — reducing total Canghui hooks from 6 to 5 (0 extra hooks over
//! `weapon_reach.nro`) for newly added/extended weapons!
//!
//! Then in any weapon JSON (e.g. `ls_wk325.json`), attach:
//! ```json
//! "traits": [
//!   {
//!     "template": "frontier:canghui",
//!     "params": { "mode": "ratio", "num": 13, "den": 14 }
//!   }
//! ]
//! ```
//! (Or `"mode": "flat", "flat_penalty": 25` for MHF-Z flat deduction.)

use alloc::collections::BTreeMap;
use mhgu_sdk::{
    equipment_trait::{
        EquipmentTarget, EquipmentTraitRegistry, InstanceHandle, ParamField, ParamType, ParamView,
        TraitStatsContext, TraitTemplate, when_ready,
    },
    sync::Shared,
};

#[derive(Clone, Copy)]
struct SdkCanghuiCfg {
    is_flat: bool,
    num: i32,
    den: i32,
    flat_penalty: i16,
}

static CONFIGS: Shared<BTreeMap<InstanceHandle, SdkCanghuiCfg>> = Shared::new(BTreeMap::new());
static mut NEXT_HANDLE: InstanceHandle = 1;

const SCHEMA: &[ParamField] = &[
    ParamField::optional(c"mode", ParamType::Str).with_default_str(c"ratio"),
    ParamField::optional(c"num", ParamType::Int)
        .with_int_range(1, 100)
        .with_default_int(13),
    ParamField::optional(c"den", ParamType::Int)
        .with_int_range(1, 100)
        .with_default_int(14),
    ParamField::optional(c"flat_penalty", ParamType::Int)
        .with_int_range(0, 500)
        .with_default_int(25),
];

unsafe extern "C" fn instantiate(
    _target: EquipmentTarget,
    raw_params: *const ParamView,
) -> InstanceHandle {
    let params = unsafe { &*raw_params };
    let is_flat = params
        .get_cstr(c"mode")
        .and_then(|s| s.to_str().ok())
        .is_some_and(|m| m == "flat");
    let cfg = SdkCanghuiCfg {
        is_flat,
        num: params.get_int(c"num").unwrap_or(13) as i32,
        den: params.get_int(c"den").unwrap_or(14) as i32,
        flat_penalty: params.get_int(c"flat_penalty").unwrap_or(25) as i16,
    };
    let handle = unsafe {
        let h = NEXT_HANDLE;
        NEXT_HANDLE = NEXT_HANDLE.wrapping_add(1).max(1);
        h
    };
    CONFIGS.with(|m| m.insert(handle, cfg));
    handle
}

unsafe extern "C" fn on_stats(handle: InstanceHandle, raw_ctx: *mut TraitStatsContext) {
    let Some(ctx) = (unsafe { raw_ctx.as_mut() }) else {
        return;
    };
    let Some(cfg) = CONFIGS.with(|m| m.get(&handle).copied()) else {
        return;
    };
    let next = if cfg.is_flat {
        (ctx.attack as i32) - (cfg.flat_penalty as i32)
    } else {
        ((ctx.attack as i32) * cfg.num) / cfg.den
    };
    ctx.attack = next.clamp(1, 1600) as i16;
}

static TPL_CANGHUI: TraitTemplate = TraitTemplate {
    on_stats: Some(on_stats),
    ..TraitTemplate::new(c"frontier:canghui", SCHEMA, instantiate)
};

extern "C" fn register_canghui_trait() {
    if let Some(reg) = EquipmentTraitRegistry::current() {
        let _ = reg.register_template(&TPL_CANGHUI);
    }
}

/// Call once from your plugin's `#[forge::entry]` function.
pub fn install_sdk_canghui_trait() {
    when_ready(register_canghui_trait);
}
