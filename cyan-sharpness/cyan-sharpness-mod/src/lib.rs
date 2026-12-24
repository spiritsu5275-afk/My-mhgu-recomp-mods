//! Frontier Cyan Sharpness (空斩 / 空色斩味) plugin for MHGU Recomp.
//!
//! Features:
//! - Tier 7 (Cyan) multipliers: 1.50x Raw, 1.35x Element, Green+ sweetspot row.
//! - True Mind's Eye while in Cyan sharpness: never bounces on any hitzone (native
//!   weapons AND custom SDK weapons such as Tonfa/Magnet Spike) and avoids 2x bounce wear.
//! - Quest HUD (`hud0.gui` `Anm_sharp`): plays white base animation tinted Frontier Cyan
//!   (`#86F4F4`, Option A) while strictly preserving per-child visibility and vertex alpha
//!   so hidden flash masks (`Txt_sharpefx`) stay transparent and the crisp black-outlined
//!   shaded blade renders identically to vanilla Purple sharpness.
//! - Equipment / Smithy / Status sharpness bar (`menu_equipDetail.gui`): renders a
//!   detached, lazily-allocated `cGUIObjPolygon` (NEVER attached to any GUI tree so
//!   teardown `0x5456e4` never overflows `members[]`, yet owning its own 96-byte GPU
//!   vertex buffer at `+0xbc`) behind `Pol_bar6` inside `cGUIObjPolygon::draw` (`0xa4e7b4`).
#![no_std]

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

// ============================================================================
// 1. Extended 8-Tier Sharpness Tables (GOT-redirected in MHGU 1.4 main .data)
// ============================================================================

#[repr(C, align(4))]
struct RawTable([f32; 8]);
#[repr(C, align(4))]
struct ElemTable([f32; 8]);
#[repr(C, align(4))]
struct SweetspotTable([[f32; 6]; 8]);

static RAW_SHARP_8: RawTable = RawTable([
    0.50, 0.75, 1.00, 1.05, 1.20, 1.32, 1.39, 1.50,
]);

static ELEM_SHARP_8: ElemTable = ElemTable([
    0.25, 0.50, 0.75, 1.00, 1.0625, 1.125, 1.20, 1.35,
]);

static SWEETSPOT_8X6: SweetspotTable = SweetspotTable([
    [0.6, 0.6, 0.7, 1.0, 1.05, 0.3], // 0: Red
    [0.6, 0.6, 0.7, 1.0, 1.05, 0.3], // 1: Orange
    [0.6, 0.6, 0.7, 1.0, 1.05, 0.3], // 2: Yellow
    [1.0, 1.0, 1.0, 1.0, 1.05, 0.3], // 3: Green
    [1.0, 1.0, 1.0, 1.0, 1.05, 0.3], // 4: Blue
    [1.0, 1.0, 1.0, 1.0, 1.05, 0.3], // 5: White
    [1.0, 1.0, 1.0, 1.0, 1.05, 0.3], // 6: Purple
    [1.0, 1.0, 1.0, 1.0, 1.05, 0.3], // 7: Cyan (空斩)
]);

// MHGU 1.4 main GOT slots & original .rodata addresses
const GOT_ELEM_SHARP: u32 = 0x183a9f0;
const GOT_RAW_SHARP: u32 = 0x183a9f4;
const GOT_SWEETSPOT: u32 = 0x183aa00;
const ORIG_ELEM_SHARP: u32 = 0x1624b68;
const ORIG_RAW_SHARP: u32 = 0x1624b4c;
const ORIG_SWEETSPOT: u32 = 0x1624a8c;

// Option A: Frontier MHF-ZZ authentic Cyan (#86F4F4, RGB 134, 244, 244)
const CYAN_R: u32 = 0x86;
const CYAN_G: u32 = 0xF4;
const CYAN_B: u32 = 0xF4;

// ============================================================================
// 2. Cyan Sharpness Curve Registry (maps kireajiData row -> purple_end..cyan_end)
// ============================================================================

#[derive(Clone, Copy)]
struct CyanCurve {
    kire_type: u32,
    purple_end: u16,
    cyan_end: u16,
}

/// Weapons whose `kireajiData` row includes a Frontier Cyan segment above Purple.
const CYAN_CURVES: &[CyanCurve] = &[
    // Row 147: 翡电之极棍【青雷】 (wi529 / MHF-ZZ 真・王牙棍【天涯】 original row 39):
    // Red 60, Orange 20, Yellow 30, Green 130, Blue 20, White 50, Purple 50 (to 360), Cyan 40 (to 400).
    // Base sharpness_level=8 (350 = Purple 40); Handicraft+1 (375 = Cyan 15); Handicraft+2 (400 = Cyan 40).
    CyanCurve {
        kire_type: 147,
        purple_end: 360,
        cyan_end: 400,
    },
];

fn find_cyan_curve(kire_type: u32) -> Option<CyanCurve> {
    for &c in CYAN_CURVES {
        if c.kire_type == kire_type {
            return Some(c);
        }
    }
    None
}

// ============================================================================
// 3. Shared State & Low-Level Helpers
// ============================================================================

const NO_KIRE_TYPE: u32 = u32::MAX;
static LAST_KIRE_TYPE: AtomicU32 = AtomicU32::new(NO_KIRE_TYPE);

// Active melee hit tracking for True Mind's Eye 1x sharpness consumption
static ACTIVE_CYAN_ACTOR: AtomicU32 = AtomicU32::new(0);
static ACTIVE_CYAN_HIT: AtomicU32 = AtomicU32::new(0);

// Quest HUD (`hud0.gui`) state
static HUD0_LAYOUT: AtomicU32 = AtomicU32::new(0);
static HUD0_IS_CYAN: AtomicBool = AtomicBool::new(false);
static HUD0_WAS_TINTED: AtomicBool = AtomicBool::new(false);

// Equipment detail (`menu_equipDetail.gui`): detached Cyan bar polygon + per-Pol_bar6 descriptors.
// `DETACHED_CYAN_POLY` is allocated once via `0xa4d0a0` and NEVER linked into any GUI tree,
// so it has its own GPU vertex buffer (`+0xbc`) and can never break `0x5456e4` cleanup.
static DETACHED_CYAN_POLY: AtomicU32 = AtomicU32::new(0);
static IN_DETACHED_DRAW: AtomicBool = AtomicBool::new(false);

const MAX_BAR_SLOTS: usize = 4;
struct CyanBarSlot {
    poly6: AtomicU32,
    owner: AtomicU32,
    purple_px_bits: AtomicU32,
    cyan_end_bits: AtomicU32,
    cyan_color: AtomicU32,
}
impl CyanBarSlot {
    const fn empty() -> Self {
        Self {
            poly6: AtomicU32::new(0),
            owner: AtomicU32::new(0),
            purple_px_bits: AtomicU32::new(0),
            cyan_end_bits: AtomicU32::new(0),
            cyan_color: AtomicU32::new(0),
        }
    }
    fn clear(&self) {
        self.poly6.store(0, Ordering::Relaxed);
        self.owner.store(0, Ordering::Relaxed);
    }
}
static CYAN_BAR_SLOTS: [CyanBarSlot; MAX_BAR_SLOTS] = [
    CyanBarSlot::empty(),
    CyanBarSlot::empty(),
    CyanBarSlot::empty(),
    CyanBarSlot::empty(),
];
static NEXT_BAR_SLOT: AtomicU32 = AtomicU32::new(0);

const VTABLE_POLY_A: u32 = 0x178fc48;
const VTABLE_POLY_B: u32 = 0x176c744;
const VTABLE_TEX: u32 = 0x178fcc8;
const HUD_SHARPNESS_GROUP: u32 = 5;
const DETAIL_SHARPNESS_GROUP: u32 = 2;
const DETAIL_POL_BAR0: u32 = 12;
const DETAIL_POL_BAR6: u32 = 18;
const SKILL_MINDS_EYE: u32 = 87;

#[inline]
unsafe fn read<T: Copy>(ptr: u32, off: u32) -> T {
    unsafe { ((ptr + off) as *const T).read_unaligned() }
}

#[inline]
unsafe fn write<T>(ptr: u32, off: u32, val: T) {
    unsafe { ((ptr + off) as *mut T).write_unaligned(val) };
}

#[inline]
unsafe fn actor_grade(actor: u32) -> u32 {
    if actor == 0 {
        return 0;
    }
    unsafe { read::<u32>(actor, 0x13f0) }
}

#[inline]
unsafe fn local_hunter() -> u32 {
    unsafe {
        let base = forge::mem::text_addr();
        let manager = read::<u32>(base, 0x1885b58);
        if manager == 0 {
            return 0;
        }
        let get_local: unsafe extern "C" fn(u32) -> u32 = core::mem::transmute(base + 0x276278);
        get_local(manager)
    }
}

/// Auto-detect MHGU's live `MtColor` byte order (ABGR vs ARGB) from a known red color.
fn cyan_color_from_red(red_sample: u32) -> u32 {
    let b0 = red_sample & 0xff;
    let b2 = (red_sample >> 16) & 0xff;
    if b0 > b2 {
        // ABGR: memory bytes [R, G, B, A]
        0xff00_0000 | (CYAN_B << 16) | (CYAN_G << 8) | CYAN_R
    } else {
        // ARGB: memory bytes [B, G, R, A]
        0xff00_0000 | (CYAN_R << 16) | (CYAN_G << 8) | CYAN_B
    }
}

unsafe fn cyan_color_global() -> u32 {
    unsafe {
        let base = forge::mem::text_addr();
        let palette = read::<u32>(base, 0x1899458);
        if palette != 0 {
            let get_col: unsafe extern "C" fn(u32, u32) -> u32 =
                core::mem::transmute(base + 0x560e90);
            let red = get_col(palette, 3);
            if (red & 0xff) != ((red >> 16) & 0xff) {
                return cyan_color_from_red(red);
            }
        }
        0xff00_0000 | (CYAN_R << 16) | (CYAN_G << 8) | CYAN_B
    }
}

unsafe fn gui_group(layout: u32, index: u32) -> u32 {
    unsafe {
        let count = read::<u32>(layout, 664);
        if index < count {
            if read::<u32>(layout, 248) == 0 {
                return 0;
            }
        } else if index - count >= read::<u32>(layout, 648) || read::<u32>(layout, 660) == 0 {
            return 0;
        }
        let get_group: unsafe extern "C" fn(u32, u32) -> u32 =
            core::mem::transmute(forge::mem::text_addr() + 0x544fe8);
        get_group(layout, index)
    }
}

unsafe fn gui_member(group_node: u32, part: u32) -> u32 {
    unsafe {
        if group_node == 0 {
            return 0;
        }
        let member_count: unsafe extern "C" fn(u32) -> u32 =
            core::mem::transmute(forge::mem::text_addr() + 0xa38ffc);
        let count = member_count(group_node);
        if part >= count {
            return 0;
        }
        let members = read::<u32>(group_node, 216);
        if members == 0 {
            return 0;
        }
        read::<u32>(members, part * 4)
    }
}

unsafe fn set_obj_color(obj: u32, color: u32) {
    unsafe {
        let set_col: unsafe extern "C" fn(u32, *const u32) =
            core::mem::transmute(forge::mem::text_addr() + 0xa4e074);
        set_col(obj, &color);
    }
}

unsafe fn set_vertex_color(obj: u32, idx: u32, color: u32) {
    unsafe {
        let set_vcol: unsafe extern "C" fn(u32, *const u32, u32) =
            core::mem::transmute(forge::mem::text_addr() + 0xa4e0b8);
        set_vcol(obj, &color, idx);
    }
}

unsafe fn set_poly_size(poly: u32, size: [f32; 2]) {
    unsafe {
        let set_sz: unsafe extern "C" fn(u32, *const f32) =
            core::mem::transmute(forge::mem::text_addr() + 0xa4e214);
        set_sz(poly, size.as_ptr());
    }
}

// ============================================================================
// 4. Hooks: Sharpness Lookup & Grade Calculation
// ============================================================================

#[forge::hook(offset = 0x12db78)]
unsafe fn kireaji_get_row(table: u32, kire_type: u32) -> u32 {
    LAST_KIRE_TYPE.store(kire_type, Ordering::Relaxed);
    original!(table, kire_type)
}

#[forge::hook(offset = 0x29cdfc)]
unsafe fn sharpness_grade(actor: u32, remaining: u32) -> u32 {
    LAST_KIRE_TYPE.store(NO_KIRE_TYPE, Ordering::Relaxed);
    let grade = original!(actor, remaining);
    let kire_type = LAST_KIRE_TYPE.load(Ordering::Relaxed);
    if let Some(curve) = find_cyan_curve(kire_type) {
        if remaining > u32::from(curve.purple_end) {
            return 7;
        }
    }
    grade
}

// ============================================================================
// 5. Hooks: True Mind's Eye (No Bounce + 1x Sharpness Wear on Cyan)
// ============================================================================

#[forge::hook(offset = 0x2864c4)]
unsafe fn has_skill(actor: u32, skill: u32) -> u32 {
    if skill == SKILL_MINDS_EYE && unsafe { actor_grade(actor) } == 7 {
        return 1;
    }
    original!(actor, skill)
}

#[forge::hook(offset = 0x2ad288)]
unsafe fn consume_sharpness(actor: u32, delta: i32, flag: u32) -> u32 {
    let mut adj_delta = delta;
    if adj_delta < 0
        && actor != 0
        && ACTIVE_CYAN_ACTOR.load(Ordering::Relaxed) == actor
    {
        let hit = ACTIVE_CYAN_HIT.load(Ordering::Relaxed);
        if hit != 0 && unsafe { read::<u8>(hit, 6) } == 0 {
            adj_delta /= 2;
        }
    }
    original!(actor, adj_delta, flag)
}

#[forge::hook(offset = 0x178030)]
unsafe fn hunter_hit(
    manager: u32,
    hit: u32,
    target: u32,
    part: u32,
    point: u32,
    actor: u32,
    factor: *mut f32,
    element: u32,
) -> u32 {
    let is_cyan = actor != 0 && hit != 0 && unsafe { actor_grade(actor) } == 7;
    if is_cyan {
        ACTIVE_CYAN_ACTOR.store(actor, Ordering::Relaxed);
        ACTIVE_CYAN_HIT.store(hit, Ordering::Relaxed);
    }
    let res = original!(manager, hit, target, part, point, actor, factor, element);
    if is_cyan {
        ACTIVE_CYAN_ACTOR.store(0, Ordering::Relaxed);
        ACTIVE_CYAN_HIT.store(0, Ordering::Relaxed);
        unsafe {
            if read::<u8>(hit, 6) == 0 {
                write::<u8>(hit, 6, 2);
            }
        }
    }
    res
}

#[forge::hook(offset = 0x1748a8)]
unsafe fn alternate_hit(
    manager: u32,
    hit: u32,
    target: u32,
    part: u32,
    point: u32,
    actor: u32,
    factor: *mut f32,
    element: u32,
) -> u32 {
    let is_cyan = actor != 0 && hit != 0 && unsafe { actor_grade(actor) } == 7;
    if is_cyan {
        ACTIVE_CYAN_ACTOR.store(actor, Ordering::Relaxed);
        ACTIVE_CYAN_HIT.store(hit, Ordering::Relaxed);
    }
    let res = original!(manager, hit, target, part, point, actor, factor, element);
    if is_cyan {
        ACTIVE_CYAN_ACTOR.store(0, Ordering::Relaxed);
        ACTIVE_CYAN_HIT.store(0, Ordering::Relaxed);
        unsafe {
            if read::<u8>(hit, 6) == 0 {
                write::<u8>(hit, 6, 2);
            }
        }
    }
    res
}

// ============================================================================
// 6. Hooks: Quest HUD Sharpness Sword Icon (`cUIOSlashGauge` + `hud0.gui`)
// ============================================================================

#[forge::hook(offset = 0x62bb0c)]
unsafe fn slash_gauge_update(widget: u32) -> u32 {
    let layout = if widget != 0 {
        unsafe { read::<u32>(widget, 36) }
    } else {
        0
    };
    let actor = unsafe { local_hunter() };
    let is_cyan = actor != 0 && unsafe { actor_grade(actor) } == 7;

    if layout != 0 {
        HUD0_LAYOUT.store(layout, Ordering::Relaxed);
        HUD0_IS_CYAN.store(is_cyan, Ordering::Relaxed);
    }

    if is_cyan {
        // Drive `Anm_sharp` with `sharp_5` / `sharp_5a` (white blade base) for clean Cyan tint.
        unsafe { write::<u32>(actor, 0x13f0, 5) };
        let out = original!(widget);
        unsafe { write::<u32>(actor, 0x13f0, 7) };
        out
    } else {
        original!(widget)
    }
}

/// Tint ONLY currently visible `Anm_sharp` children, preserving every vertex's alpha so
/// hidden flash/edge masks (`Txt_sharpefx`, `Txt_sharpEdge`) remain completely transparent.
unsafe fn tint_sharpness_group_preserve_alpha(layout: u32, tint_color: u32, restore_white: bool) {
    unsafe {
        let base = forge::mem::text_addr();
        let node = gui_group(layout, HUD_SHARPNESS_GROUP);
        if node == 0 {
            return;
        }
        let member_count: unsafe extern "C" fn(u32) -> u32 = core::mem::transmute(base + 0xa38ffc);
        let count = member_count(node);
        let members = read::<u32>(node, 216);
        if members == 0 || count == 0 || count > 32 {
            return;
        }
        let m0 = tint_color & 0xff;
        let m1 = (tint_color >> 8) & 0xff;
        let m2 = (tint_color >> 16) & 0xff;

        for i in 0..count {
            let child = read::<u32>(members, i * 4);
            if child == 0 {
                continue;
            }
            let vt = read::<u32>(child, 0).wrapping_sub(base);
            if !matches!(vt, VTABLE_POLY_A | VTABLE_POLY_B | VTABLE_TEX) {
                continue;
            }
            // Skip hidden nodes (bit 0 = visible) or completely transparent masks (`Txt_sharpefx`)
            if read::<u32>(child, 84) & 1 == 0 {
                continue;
            }
            let orig = read::<[u32; 4]>(child, 0xa4);
            if orig.iter().all(|&c| (c >> 24) == 0) {
                continue;
            }
            for (k, &c) in orig.iter().enumerate() {
                let a = c & 0xff00_0000;
                if a == 0 {
                    continue;
                }
                let out_col = if restore_white {
                    a | 0x00ff_ffff
                } else {
                    let c0 = ((c & 0xff) * m0) / 255;
                    let c1 = (((c >> 8) & 0xff) * m1) / 255;
                    let c2 = (((c >> 16) & 0xff) * m2) / 255;
                    a | c0 | (c1 << 8) | (c2 << 16)
                };
                set_vertex_color(child, k as u32, out_col);
            }
        }
    }
}

#[forge::hook(offset = 0x544cc8)]
unsafe fn gui_layout_update(layout: u32) -> u32 {
    let out = original!(layout);
    if layout != 0 && layout == HUD0_LAYOUT.load(Ordering::Relaxed) {
        if HUD0_IS_CYAN.load(Ordering::Relaxed) {
            unsafe {
                let col = cyan_color_global();
                tint_sharpness_group_preserve_alpha(layout, col, false);
            }
            HUD0_WAS_TINTED.store(true, Ordering::Relaxed);
        } else if HUD0_WAS_TINTED.swap(false, Ordering::Relaxed) {
            unsafe { tint_sharpness_group_preserve_alpha(layout, 0xffff_ffff, true) };
        }
    }
    out
}

// ============================================================================
// 7. Hooks: Equipment Detail / Smithy / Status Cyan Bar (Detached Polygon)
// ============================================================================

fn clear_bar_slot(poly6: u32) {
    for slot in &CYAN_BAR_SLOTS {
        if slot.poly6.load(Ordering::Relaxed) == poly6 {
            slot.clear();
        }
    }
}

fn set_bar_slot(poly6: u32, owner: u32, purple_px: f32, cyan_end_px: f32, cyan_color: u32) {
    for slot in &CYAN_BAR_SLOTS {
        let cur = slot.poly6.load(Ordering::Relaxed);
        if cur == poly6 || cur == 0 {
            slot.owner.store(owner, Ordering::Relaxed);
            slot.purple_px_bits.store(purple_px.to_bits(), Ordering::Relaxed);
            slot.cyan_end_bits.store(cyan_end_px.to_bits(), Ordering::Relaxed);
            slot.cyan_color.store(cyan_color, Ordering::Relaxed);
            slot.poly6.store(poly6, Ordering::Release);
            return;
        }
    }
    let idx = (NEXT_BAR_SLOT.fetch_add(1, Ordering::Relaxed) as usize) % MAX_BAR_SLOTS;
    let slot = &CYAN_BAR_SLOTS[idx];
    slot.owner.store(owner, Ordering::Relaxed);
    slot.purple_px_bits.store(purple_px.to_bits(), Ordering::Relaxed);
    slot.cyan_end_bits.store(cyan_end_px.to_bits(), Ordering::Relaxed);
    slot.cyan_color.store(cyan_color, Ordering::Relaxed);
    slot.poly6.store(poly6, Ordering::Release);
}

unsafe fn get_or_create_detached_poly() -> u32 {
    let existing = DETACHED_CYAN_POLY.load(Ordering::Acquire);
    if existing != 0 {
        return existing;
    }
    unsafe {
        let create_poly: unsafe extern "C" fn() -> u32 =
            core::mem::transmute(forge::mem::text_addr() + 0xa4d0a0);
        let poly = create_poly();
        if poly != 0 {
            DETACHED_CYAN_POLY.store(poly, Ordering::Release);
        }
        poly
    }
}

#[forge::hook(offset = 0x5859f4)]
unsafe fn equip_detail_sharpness(panel: u32, record: u32) -> u32 {
    LAST_KIRE_TYPE.store(NO_KIRE_TYPE, Ordering::Relaxed);
    let out = original!(panel, record);
    if panel == 0 {
        return out;
    }
    unsafe {
        let layout = read::<u32>(panel, 36);
        if layout == 0 {
            return out;
        }
        let group_node = gui_group(layout, DETAIL_SHARPNESS_GROUP);
        if group_node == 0 {
            return out;
        }
        let poly0 = gui_member(group_node, DETAIL_POL_BAR0);
        let poly6 = gui_member(group_node, DETAIL_POL_BAR6);
        if poly0 == 0 || poly6 == 0 {
            return out;
        }

        let kire_type = LAST_KIRE_TYPE.load(Ordering::Relaxed);
        let Some(curve) = find_cyan_curve(kire_type) else {
            clear_bar_slot(poly6);
            return out;
        };

        let bar_full_w = read::<f32>(panel, 192);
        let pol6_w = read::<f32>(poly6, 0xb4);
        let pol6_h = read::<f32>(poly6, 0xb8);
        if !bar_full_w.is_finite() || bar_full_w <= 0.0 || !pol6_w.is_finite() || !pol6_h.is_finite()
        {
            clear_bar_slot(poly6);
            return out;
        }
        let scale = bar_full_w / 450.0;
        let purple_px = (f32::from(curve.purple_end) * scale) as u32 as f32;
        let cyan_cap_px = (f32::from(curve.cyan_end) * scale) as u32 as f32;
        let cyan_end_px = pol6_w.min(cyan_cap_px);

        if cyan_end_px > purple_px + 0.5 {
            let red_col = read::<u32>(poly0, 0xa4);
            // Prefer the live byte order from poly0; fall back to global palette.
            let cyan_col = if (red_col & 0xff) != ((red_col >> 16) & 0xff) {
                cyan_color_from_red(red_col)
            } else {
                cyan_color_global()
            };
            let owner = read::<u32>(poly6, 116);
            set_poly_size(poly6, [purple_px, pol6_h]);
            set_bar_slot(poly6, owner, purple_px, cyan_end_px, cyan_col);
        } else {
            clear_bar_slot(poly6);
        }
    }
    out
}

/// Render `Pol_bar6` strictly capped to `purple_px`, then render our detached `DETACHED_CYAN_POLY`
/// directly on top for the exact Cyan strip `[purple_px .. cyan_end_px]` in Frontier Cyan `#86F4F4`.
/// Drawing the Cyan strip AFTER `Pol_bar6` guarantees `Pol_bar6` can never paint over it.
#[forge::hook(offset = 0xa4e7b4)]
unsafe fn polygon_draw(poly: u32, ctx: u32) -> u32 {
    if poly != 0 && !IN_DETACHED_DRAW.load(Ordering::Relaxed) {
        for slot in &CYAN_BAR_SLOTS {
            if slot.poly6.load(Ordering::Acquire) == poly {
                unsafe {
                    if read::<u32>(poly, 116) != slot.owner.load(Ordering::Relaxed) {
                        slot.clear();
                        break;
                    }
                    let purple_px = f32::from_bits(slot.purple_px_bits.load(Ordering::Relaxed));
                    let cyan_end_px = f32::from_bits(slot.cyan_end_bits.load(Ordering::Relaxed));
                    let orig_h = read::<f32>(poly, 0xb8);
                    let cyan_w = cyan_end_px - purple_px;
                    if !purple_px.is_finite()
                        || !cyan_end_px.is_finite()
                        || !orig_h.is_finite()
                        || cyan_w <= 0.5
                    {
                        break;
                    }

                    // Always enforce Pol_bar6 width == purple_px at draw time so Purple never
                    // bleeds into [purple_px .. cyan_end_px].
                    let cur_w = read::<f32>(poly, 0xb4);
                    if (cur_w - purple_px).abs() > 0.25 {
                        set_poly_size(poly, [purple_px, orig_h]);
                    }

                    let align = read::<u32>(poly, 0xa0);
                    let cyan_col = slot.cyan_color.load(Ordering::Relaxed);
                    let cyan_poly = get_or_create_detached_poly();

                    if (align & 3) == 0 && cyan_poly != 0 {
                        // Draw Purple [0 .. purple_px] first
                        let res = original!(poly, ctx);

                        // Then draw Cyan strip [purple_px .. cyan_end_px] right beside/on top of it
                        let mut mat = read::<[f32; 16]>(poly, 0x10);
                        mat[12] += purple_px * mat[0];
                        mat[13] += purple_px * mat[1];
                        mat[14] += purple_px * mat[2];
                        write::<[f32; 16]>(cyan_poly, 0x10, mat);
                        write::<u32>(cyan_poly, 0x54, read::<u32>(poly, 0x54));
                        write::<u32>(cyan_poly, 0xa0, align);
                        let tail_state = read::<[u32; 13]>(poly, 0xcc);
                        write::<[u32; 13]>(cyan_poly, 0xcc, tail_state);

                        set_obj_color(cyan_poly, cyan_col);
                        set_poly_size(cyan_poly, [cyan_w, orig_h]);

                        IN_DETACHED_DRAW.store(true, Ordering::Relaxed);
                        original!(cyan_poly, ctx);
                        IN_DETACHED_DRAW.store(false, Ordering::Relaxed);
                        return res;
                    } else if cyan_poly != 0 {
                        // Fallback for non-left-aligned polygons: draw full Cyan behind Purple
                        let mat = read::<[u32; 16]>(poly, 0x10);
                        write::<[u32; 16]>(cyan_poly, 0x10, mat);
                        write::<u32>(cyan_poly, 0x54, read::<u32>(poly, 0x54));
                        write::<u32>(cyan_poly, 0xa0, align);
                        let tail_state = read::<[u32; 13]>(poly, 0xcc);
                        write::<[u32; 13]>(cyan_poly, 0xcc, tail_state);

                        set_obj_color(cyan_poly, cyan_col);
                        set_poly_size(cyan_poly, [cyan_end_px, orig_h]);

                        IN_DETACHED_DRAW.store(true, Ordering::Relaxed);
                        original!(cyan_poly, ctx);
                        IN_DETACHED_DRAW.store(false, Ordering::Relaxed);
                    }
                }
                break;
            }
        }
    }
    original!(poly, ctx)
}

// ============================================================================
// 8. Entry Point & GOT Redirection
// ============================================================================

unsafe fn patch_got(base: u32) {
    unsafe {
        let patch = |got_off: u32, expected_orig_off: u32, new_ptr: u32, label: &str| {
            let slot = (base + got_off) as *mut u32;
            let cur = slot.read();
            let expected = base.wrapping_add(expected_orig_off);
            if cur == expected {
                slot.write(new_ptr);
            } else {
                forge::log::prelude::error!(
                    "[cyan_sharpness] unexpected GOT {label}: got {cur:#x}, expected {expected:#x}"
                );
            }
        };
        patch(GOT_RAW_SHARP, ORIG_RAW_SHARP, RAW_SHARP_8.0.as_ptr() as u32, "raw");
        patch(GOT_ELEM_SHARP, ORIG_ELEM_SHARP, ELEM_SHARP_8.0.as_ptr() as u32, "elem");
        patch(GOT_SWEETSPOT, ORIG_SWEETSPOT, SWEETSPOT_8X6.0.as_ptr() as u32, "sweetspot");
    }
}

#[forge::entry]
fn start() {
    let base = forge::mem::text_addr();
    unsafe { patch_got(base) };
    forge::install_hook!(base, kireaji_get_row);
    forge::install_hook!(base, sharpness_grade);
    forge::install_hook!(base, has_skill);
    forge::install_hook!(base, consume_sharpness);
    forge::install_hook!(base, hunter_hit);
    forge::install_hook!(base, alternate_hit);
    forge::install_hook!(base, slash_gauge_update);
    forge::install_hook!(base, gui_layout_update);
    forge::install_hook!(base, equip_detail_sharpness);
    forge::install_hook!(base, polygon_draw);
    forge::log::prelude::error!(
        "[cyan_sharpness] initialized: raw=1.50x elem=1.35x true_minds_eye=on color=#86F4F4 curves={}",
        CYAN_CURVES.len()
    );
}
