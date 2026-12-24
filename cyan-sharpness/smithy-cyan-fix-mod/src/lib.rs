//! Universal Smithy / Shop / Equip Box / Equip Detail Cyan Sharpness UI Fix for MHGU Recomp.
//!
//! **Root cause fixed**:
//! In `0-mhgu-sdk` (`weapon/menu.rs` + `weapon/trade/menu.rs`), extended weapons (e.g. Tonfa 4355,
//! Magnet Spike 4099) in the Smithy / Weapon Shop / Extended Equip Box / Status bypass MHGU's
//! native `0x5859f4` (`equip_detail_sharpness`) and draw the sharpness bar directly via
//! `menu::details -> stat_page -> sharpness_bar`, which calls:
//!   1. `0x13f290 -> 0x12db78` (`kireaji_get_row(table, kire_type)`)
//!   2. `0x546afc` (`set_polygon_width` for `Pol_bar0..Pol_bar6`, `group = 2, part = 12..18`)
//!   3. `0x56e530(panel, 2, 20, bonus != 0)` (Handicraft `+1/+2` label visibility)
//!
//! Native MHGU `0x5859f4` (used for native weapons such as `ls_wk325` id 206 in Smithy and Equip
//! Detail) ALSO executes the exact same `0x12db78` -> `0x546afc` -> `0x56e530(panel, 2, 20, ...)`
//! sequence — and `group == 2 && part == 20` is unique to sharpness bar rendering across the
//! entire MHGU 1.4 binary.
//!
//! Hooking `0x56e530` (pure 4-integer ABI, zero float registers) instead of `0x5859f4` fixes
//! Smithy Forge, Smithy Upgrade, Weapon Shop, Extended Equip Box, Equipment Detail, and Status
//! simultaneously with only **3 hooks** total (`0x12db78`, `0x56e530`, `0xa4e7b4`) and coexists
//! cleanly with the upstream `cyan_sharpness.nro` (zero double-draw, zero conflict).
#![no_std]

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

// ============================================================================
// 1. Cyan Sharpness Curve Table (matching 边境极怪扩展武器测试版)
// ============================================================================

const CYAN_R: u32 = 0x86;
const CYAN_G: u32 = 0xF4;
const CYAN_B: u32 = 0xF4;

#[derive(Clone, Copy)]
struct CyanCurve {
    kire_type: u32,
    purple_end: u16,
    cyan_end: u16,
}

const CYAN_CURVES: &[CyanCurve] = &[
    // Row 147: 翡电之极棍【青雷】 (Tonfa id=4355, sharpness_level=10, purple->300, cyan->400)
    CyanCurve {
        kire_type: 147,
        purple_end: 300,
        cyan_end: 400,
    },
    // Row 149: 棘贯斩锤蔷薇容颜 (Magnet Spike id=4099, sharpness_level=8, purple->330, cyan->400)
    CyanCurve {
        kire_type: 149,
        purple_end: 330,
        cyan_end: 400,
    },
    // Row 153: 真寶刀・天叢雲劍 (Long Sword id=206, sharpness_level=8, purple->300, cyan->400)
    CyanCurve {
        kire_type: 153,
        purple_end: 300,
        cyan_end: 400,
    },
];

#[inline]
fn find_cyan_curve(kire_type: u32) -> Option<CyanCurve> {
    for &c in CYAN_CURVES {
        if c.kire_type == kire_type {
            return Some(c);
        }
    }
    None
}

// ============================================================================
// 2. State & MHGU 1.4 GUI Helpers
// ============================================================================

const NO_KIRE_TYPE: u32 = u32::MAX;
static LAST_KIRE_TYPE: AtomicU32 = AtomicU32::new(NO_KIRE_TYPE);

static DETACHED_CYAN_POLY: AtomicU32 = AtomicU32::new(0);
static IN_DETACHED_DRAW: AtomicBool = AtomicBool::new(false);

const MAX_BAR_SLOTS: usize = 8;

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
    CyanBarSlot::empty(),
    CyanBarSlot::empty(),
    CyanBarSlot::empty(),
    CyanBarSlot::empty(),
];
static NEXT_BAR_SLOT: AtomicU32 = AtomicU32::new(0);

const VTABLE_POLY_A: u32 = 0x178fc48;
const VTABLE_POLY_B: u32 = 0x176c744;
const DETAIL_SHARPNESS_GROUP: u32 = 2;
const DETAIL_POL_BAR0: u32 = 12;
const DETAIL_POL_BAR6: u32 = 18;
const DETAIL_HANDICRAFT_TEXT: u32 = 20;

#[inline]
unsafe fn read<T: Copy>(ptr: u32, off: u32) -> T {
    unsafe { ((ptr + off) as *const T).read_unaligned() }
}

#[inline]
unsafe fn write<T>(ptr: u32, off: u32, val: T) {
    unsafe { ((ptr + off) as *mut T).write_unaligned(val) };
}

#[inline]
unsafe fn is_gui_polygon(obj: u32) -> bool {
    if obj == 0 {
        return false;
    }
    let base = forge::mem::text_addr();
    let vtbl = unsafe { read::<u32>(obj, 0) };
    vtbl == base.wrapping_add(VTABLE_POLY_A) || vtbl == base.wrapping_add(VTABLE_POLY_B)
}

#[inline]
fn cyan_color_from_red(red_sample: u32) -> u32 {
    let b0 = red_sample & 0xff;
    let b2 = (red_sample >> 16) & 0xff;
    if b0 > b2 {
        0xff00_0000 | (CYAN_B << 16) | (CYAN_G << 8) | CYAN_R
    } else {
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

#[inline]
unsafe fn set_obj_color(obj: u32, color: u32) {
    unsafe {
        let set_col: unsafe extern "C" fn(u32, *const u32) =
            core::mem::transmute(forge::mem::text_addr() + 0xa4e074);
        set_col(obj, &color);
    }
}

#[inline]
unsafe fn set_poly_size(poly: u32, size: [f32; 2]) {
    unsafe {
        let set_sz: unsafe extern "C" fn(u32, *const f32) =
            core::mem::transmute(forge::mem::text_addr() + 0xa4e214);
        set_sz(poly, size.as_ptr());
    }
}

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

/// Synchronize Cyan overlay for `panel`'s sharpness bar (`group=2, Pol_bar0=12, Pol_bar6=18`).
unsafe fn sync_panel_cyan_bar(panel: u32) {
    if panel == 0 {
        return;
    }
    let kire_type = LAST_KIRE_TYPE.swap(NO_KIRE_TYPE, Ordering::Relaxed);
    if kire_type == NO_KIRE_TYPE {
        return;
    }

    unsafe {
        let layout = read::<u32>(panel, 36);
        if layout == 0 {
            return;
        }
        let group_node = gui_group(layout, DETAIL_SHARPNESS_GROUP);
        if group_node == 0 {
            return;
        }
        let poly0 = gui_member(group_node, DETAIL_POL_BAR0);
        let poly6 = gui_member(group_node, DETAIL_POL_BAR6);
        if !is_gui_polygon(poly0) || !is_gui_polygon(poly6) {
            return;
        }

        let Some(curve) = find_cyan_curve(kire_type) else {
            clear_bar_slot(poly6);
            return;
        };

        let bar_full_w = read::<f32>(panel, 192);
        let pol6_w = read::<f32>(poly6, 0xb4);
        let pol6_h = read::<f32>(poly6, 0xb8);
        if !bar_full_w.is_finite()
            || bar_full_w <= 0.0
            || !pol6_w.is_finite()
            || !pol6_h.is_finite()
        {
            clear_bar_slot(poly6);
            return;
        }

        let scale = bar_full_w / 450.0;
        let purple_px = (f32::from(curve.purple_end) * scale) as u32 as f32;
        let cyan_cap_px = (f32::from(curve.cyan_end) * scale) as u32 as f32;
        let cyan_end_px = pol6_w.min(cyan_cap_px);

        if cyan_end_px > purple_px + 0.5 {
            let red_col = read::<u32>(poly0, 0xa4);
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
}

// ============================================================================
// 3. Hooks (Only 3 pure-integer hooks)
// ============================================================================

/// Captures `kire_type` from BOTH native `0x5859f4` (`0xf4724 -> 0x13f290 -> 0x12db78`)
/// AND `0-mhgu-sdk` `menu::sharpness_bar` (`stats::sharpness_curve -> 0x13f290 -> 0x12db78`).
#[forge::hook(offset = 0x12db78)]
unsafe fn kireaji_get_row(table: u32, kire_type: u32) -> u32 {
    LAST_KIRE_TYPE.store(kire_type, Ordering::Relaxed);
    original!(table, kire_type)
}

/// Captures completion of EVERY sharpness bar update in MHGU (Smithy Forge/Upgrade, Shop,
/// Extended Equip Box, Equipment Detail, Status, Compare) via the unique `(group=2, part=20)` call.
#[forge::hook(offset = 0x56e530)]
unsafe fn gui_set_visible(panel: u32, group: u32, part: u32, visible: u32) -> u32 {
    let out = original!(panel, group, part, visible);
    if group == DETAIL_SHARPNESS_GROUP {
        if part == DETAIL_HANDICRAFT_TEXT {
            unsafe { sync_panel_cyan_bar(panel) };
        } else if part == DETAIL_POL_BAR6 && visible == 0 && panel != 0 {
            unsafe {
                let layout = read::<u32>(panel, 36);
                if layout != 0 {
                    let group_node = gui_group(layout, DETAIL_SHARPNESS_GROUP);
                    let poly6 = gui_member(group_node, DETAIL_POL_BAR6);
                    if poly6 != 0 {
                        clear_bar_slot(poly6);
                    }
                }
            }
        }
    }
    out
}

/// Renders the detached Cyan strip `[purple_px .. cyan_end_px]` right beside `Pol_bar6`.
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

                    let cur_w = read::<f32>(poly, 0xb4);
                    if (cur_w - purple_px).abs() > 0.25 {
                        set_poly_size(poly, [purple_px, orig_h]);
                    }

                    let align = read::<u32>(poly, 0xa0);
                    let cyan_col = slot.cyan_color.load(Ordering::Relaxed);
                    let cyan_poly = get_or_create_detached_poly();

                    if (align & 3) == 0 && cyan_poly != 0 {
                        let res = original!(poly, ctx);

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
                        let mat = read::<[f32; 16]>(poly, 0x10);
                        write::<[f32; 16]>(cyan_poly, 0x10, mat);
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

#[forge::entry]
fn start() {
    let base = forge::mem::text_addr();
    forge::install_hook!(base, kireaji_get_row);
    forge::install_hook!(base, gui_set_visible);
    forge::install_hook!(base, polygon_draw);
    forge::log::prelude::error!(
        "[smithy_cyan_fix] initialized: curves=147(300..400),149(330..400),153(300..400) via 0x56e530"
    );
}
