//! Native MHGU Item Box menu ("传奇赖狩人") for both House Item Box (家里箱子)
//! and Gathering Hub Prep Area Item Box (准备区域箱子).
//!
//! Styled directly inside MHGU's native `cUIOItemBox` list panel (`0x5c1fa4`) with native
//! gold cursor bar, highlight colors, and sound effects — zero ugly white Information popups!
//!
//! Two-level Equipment-Set-style navigation:
//! - Level 1 (编队总览, 6 rows):
//!     0..=2 : 1号位 / 2号位 / 3号位 (A -> open scrollable 16-entry roster list; Left/Right -> quick switch)
//!     3     : 防具：边境外观 / 独立数值 (A or Left/Right -> toggle & auto-save)
//!     4     : 一键全部休战 (A -> clear all 3 slots & auto-save)
//!     5     : 返回道具箱 (A or B -> return to Item Box home list)
//! - Level 2 (选人列表, 9 visible rows scrolling over all 16 choices):
//!     ↑/↓ scroll smoothly, ←/→ jump page (Page 1 <-> Page 2), A picks & auto-saves back to Level 1, B cancels.
//!
//! Coexists cleanly with `0-mhgu-sdk`'s "扩展装备箱" row via MHGU-Recomp's chained Forge hooks.

use core::cell::UnsafeCell;
use core::ffi::CStr;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::config::{self, MAX_RASTA_SLOTS, SlotChoice, SquadSelection};
use crate::offsets::*;

const HOME_VISIBLE_ROWS: u32 = 9;
const OVERVIEW_ROWS: u32 = 7;
const SDK_ROW: u32 = 6;
const VANILLA_ITEM_BOX_PROLOGUE: u32 = 0xe92d_4070;

const SDK_TITLE: &CStr = if crate::LANG_EN { c"Extended Equip" } else { c"扩展装备箱" };
const RASTA_TITLE: &CStr = if crate::LANG_EN { c"Legend Rasta" } else { c"传奇赖狩人" };
const SLOT_PREFIXES: [&[u8]; 3] = if crate::LANG_EN {
    [b"1: ", b"2: ", b"3: "]
} else {
    ["1号位：".as_bytes(), "2号位：".as_bytes(), "3号位：".as_bytes()]
};
const TXT_ARMOR_SYNC: &[u8] = if crate::LANG_EN {
    b"Armor: Sync Look"
} else {
    "防具：边境外观(随防御)".as_bytes()
};
const TXT_ARMOR_RAW: &[u8] = if crate::LANG_EN {
    b"Armor: Raw Stats"
} else {
    "防具：独立真实防具".as_bytes()
};
const TXT_AGGRO_ON: &[u8] = if crate::LANG_EN {
    b"Aggro: Draw Aggro"
} else {
    "仇恨：允许吸引怪物".as_bytes()
};
const TXT_AGGRO_OFF: &[u8] = if crate::LANG_EN {
    b"Aggro: No Aggro"
} else {
    "仇恨：不吸引怪物".as_bytes()
};
const TXT_BENCH_ALL: &[u8] = if crate::LANG_EN {
    b"Bench All Rastas"
} else {
    "一键全部休战".as_bytes()
};
const TXT_BACK: &[u8] = if crate::LANG_EN {
    b"Back to Box"
} else {
    "返回道具箱".as_bytes()
};
const TXT_CUR_MARK: &[u8] = if crate::LANG_EN {
    b"* "
} else {
    "★".as_bytes()
};
const TXT_DUP_MARK: &[u8] = if crate::LANG_EN {
    b" [P]"
} else {
    "(队)".as_bytes()
};

const OFF_IS_SYSTEM_DIALOG_OPEN: u32 = 0x65d9e8;

struct SyncCell<T>(UnsafeCell<T>);
unsafe impl<T> Sync for SyncCell<T> {}

impl<T> SyncCell<T> {
    const fn new(val: T) -> Self {
        Self(UnsafeCell::new(val))
    }

    #[inline(always)]
    unsafe fn get_mut(&self) -> &mut T {
        unsafe { &mut *self.0.get() }
    }
}

#[derive(Copy, Clone)]
struct HomeState {
    owner: u32,
    panel: u32,
    row: u32,
    stock_count: u32,
    has_sdk: bool,
    rasta_row: u32,
    total_rows: u32,
}

impl HomeState {
    #[inline]
    fn sdk_row_for(&self, r: u32) -> u32 {
        if r >= self.rasta_row { r - 1 } else { r }
    }
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum SubPage {
    Overview,
    Picker {
        slot_idx: usize, // 0, 1, or 2
        row: usize,      // 0..PICKER_ORDER.len()
        scroll: usize,   // top visible index (0..=len - 9)
    },
}

struct RastaSubMenu {
    squad: SquadSelection,
    overview_row: usize, // 0..OVERVIEW_ROWS
    page: SubPage,
    row_bufs: [[u8; 64]; HOME_VISIBLE_ROWS as usize],
}

impl RastaSubMenu {
    fn new(squad: SquadSelection) -> Self {
        Self {
            squad,
            overview_row: 0,
            page: SubPage::Overview,
            row_bufs: [[0u8; 64]; HOME_VISIBLE_ROWS as usize],
        }
    }

    fn mode_tag(&self) -> u32 {
        match self.page {
            SubPage::Overview => 1,
            SubPage::Picker { .. } => 2,
        }
    }

    fn visible_rows(&self) -> u32 {
        match self.page {
            SubPage::Overview => OVERVIEW_ROWS,
            SubPage::Picker { .. } => HOME_VISIBLE_ROWS,
        }
    }

    fn selected_visible_row(&self) -> u32 {
        match self.page {
            SubPage::Overview => self.overview_row as u32,
            SubPage::Picker { row, scroll, .. } => row.saturating_sub(scroll) as u32,
        }
    }

    fn open_picker(&mut self, slot_idx: usize) {
        let cur = self.squad.choices[slot_idx];
        let row = SlotChoice::PICKER_ORDER
            .iter()
            .position(|&c| c == cur)
            .unwrap_or(0);
        let vis = HOME_VISIBLE_ROWS as usize;
        let max_scroll = SlotChoice::PICKER_ORDER.len().saturating_sub(vis);
        let scroll = if row >= vis {
            core::cmp::min(row - vis + 2, max_scroll)
        } else {
            0
        };
        self.page = SubPage::Picker {
            slot_idx,
            row,
            scroll,
        };
    }

    fn save_now(&mut self, base: u32) {
        self.squad.sync_count();
        let saved = unsafe { config::save_squad_selection(base, &self.squad) };
        forge::log::prelude::error!(
            "[legend_rasta] box menu saved squad (ok={}): count={} clone_armor={} draw_aggro={} slots=[{}, {}, {}]",
            saved,
            self.squad.count,
            self.squad.clone_player_armor,
            self.squad.draw_aggro,
            self.squad.choices[0].key_str(),
            self.squad.choices[1].key_str(),
            self.squad.choices[2].key_str()
        );
    }

    /// Formats visible row `vis_idx` into `self.row_bufs[vis_idx]` as a NUL-terminated UTF-8 CStr
    /// and returns `(ptr, is_available_color)`.
    fn format_row(&mut self, vis_idx: usize) -> (*const u8, u8) {
        let buf = &mut self.row_bufs[vis_idx];
        let mut pos = 0usize;
        let mut push = |s: &[u8]| {
            let avail = buf.len().saturating_sub(pos + 1);
            let n = core::cmp::min(s.len(), avail);
            buf[pos..pos + n].copy_from_slice(&s[..n]);
            pos += n;
        };

        let available: u8 = match self.page {
            SubPage::Overview => match vis_idx {
                0..=2 => {
                    let c = self.squad.choices[vis_idx];
                    push(SLOT_PREFIXES[vis_idx]);
                    push(c.short_label().as_bytes());
                    if c == SlotChoice::Off { 0 } else { 1 }
                }
                3 => {
                    if self.squad.clone_player_armor {
                        push(TXT_ARMOR_SYNC);
                    } else {
                        push(TXT_ARMOR_RAW);
                    }
                    1
                }
                4 => {
                    if self.squad.draw_aggro {
                        push(TXT_AGGRO_ON);
                    } else {
                        push(TXT_AGGRO_OFF);
                    }
                    1
                }
                5 => {
                    let any_active = self.squad.choices.iter().any(|&c| c != SlotChoice::Off);
                    push(TXT_BENCH_ALL);
                    if any_active { 1 } else { 0 }
                }
                _ => {
                    push(TXT_BACK);
                    1
                }
            },
            SubPage::Picker {
                slot_idx, scroll, ..
            } => {
                let item_idx = scroll + vis_idx;
                let choice = SlotChoice::PICKER_ORDER[item_idx];
                let is_current = self.squad.choices[slot_idx] == choice;
                let in_other_slot = choice != SlotChoice::Off
                    && choice != SlotChoice::CustomIni
                    && (0..MAX_RASTA_SLOTS).any(|s| s != slot_idx && self.squad.choices[s] == choice);

                if is_current {
                    push(TXT_CUR_MARK);
                }
                push(choice.picker_label().as_bytes());
                if in_other_slot {
                    push(TXT_DUP_MARK);
                }
                if choice == SlotChoice::Off || in_other_slot {
                    0
                } else {
                    1
                }
            }
        };

        buf[pos] = 0;
        (buf.as_ptr(), available)
    }
}

struct BoxMenuState {
    home: Option<HomeState>,
    sub: Option<RastaSubMenu>,
    last_drawn_rows: u32,
    last_drawn_panel: u32,
    last_drawn_mode: u32, // 0=home, 1=overview, 2=picker
}

impl BoxMenuState {
    const fn new() -> Self {
        Self {
            home: None,
            sub: None,
            last_drawn_rows: 0,
            last_drawn_panel: 0,
            last_drawn_mode: 0,
        }
    }
}

static STATE: SyncCell<BoxMenuState> = SyncCell::new(BoxMenuState::new());
static SDK_HOOKED_BOX: AtomicBool = AtomicBool::new(false);

// ============================================================================
// UI Native Call Helpers
// ============================================================================

#[inline(always)]
unsafe fn ui_get_child(base: u32, owner: u32, idx: u32) -> u32 {
    let f: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_UI_GET_CHILD) as usize) };
    unsafe { f(owner, idx) }
}

#[inline(always)]
unsafe fn ui_play_sfx(base: u32, sfx: u32) {
    let f: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_UI_PLAY_SFX) as usize) };
    unsafe { f(0, sfx) };
}

#[inline(always)]
unsafe fn is_system_dialog_open(base: u32) -> bool {
    let f: unsafe extern "C" fn() -> u32 =
        unsafe { core::mem::transmute((base + OFF_IS_SYSTEM_DIALOG_OPEN) as usize) };
    unsafe { f() != 0 }
}

/// Checks whether the local hunter is currently a Hunter (`weapon_type < 15`) vs Prowler (`15`).
unsafe fn local_is_hunter(base: u32) -> bool {
    let splayer = unsafe { get_splayer(base) };
    let local = unsafe { get_local_player(base, splayer) };
    if local == 0 {
        return true;
    }
    let equip = unsafe { read_u32(local + PL_EQUIP_PTR) };
    if equip == 0 {
        return true;
    }
    unsafe { read_u8(equip + CEQUIP_WEAPON_TYPE) < 15 }
}

/// Detects whether `ui` (`uUIItemBox`) is currently showing the House / Prep Area home list.
unsafe fn detect_home_state(base: u32, ui: u32, prev: Option<HomeState>) -> Option<HomeState> {
    if unsafe { read_u32(ui + 60) } != 0 || unsafe { read_u32(ui + 52) } == 0 {
        return None;
    }
    let panel = unsafe { ui_get_child(base, ui, 0) };
    if panel == 0 || unsafe { read_u32(panel + 84) } != ui + 300 {
        return None;
    }
    let stock_count = unsafe { read_u8(ui + 314) } as u32;
    if !(SDK_ROW..=HOME_VISIBLE_ROWS).contains(&stock_count)
        || unsafe { read_u8(ui + 300 + 14) } == 0
    {
        return None;
    }

    // Matches `0-mhgu-sdk/weapon/menu.rs` exact criteria for inserting "扩展装备箱".
    let has_sdk = SDK_HOOKED_BOX.load(Ordering::Relaxed)
        && unsafe { ui_get_child(base, ui, 2) } != 0
        && unsafe { local_is_hunter(base) };
    let rasta_row = if has_sdk { SDK_ROW + 1 } else { SDK_ROW };
    let total_rows = stock_count + if has_sdk { 2 } else { 1 };

    let row = prev
        .filter(|h| {
            h.owner == ui
                && h.panel == panel
                && h.stock_count == stock_count
                && h.has_sdk == has_sdk
        })
        .map_or_else(
            || {
                let stock = core::cmp::min(unsafe { read_u32(ui + 112) }, stock_count - 1);
                let mut r = stock;
                if has_sdk && r >= SDK_ROW {
                    r += 1;
                }
                if r >= rasta_row {
                    r += 1;
                }
                r
            },
            |h| core::cmp::min(h.row, total_rows - 1),
        );

    Some(HomeState {
        owner: ui,
        panel,
        row,
        stock_count,
        has_sdk,
        rasta_row,
        total_rows,
    })
}

// ============================================================================
// Native 2-Level Sub-Menu Input Handling
// ============================================================================

#[inline]
fn is_duplicate_for_slot(
    choices: &[SlotChoice; MAX_RASTA_SLOTS],
    slot_idx: usize,
    cand: SlotChoice,
) -> bool {
    cand != SlotChoice::Off
        && cand != SlotChoice::CustomIni
        && (0..MAX_RASTA_SLOTS).any(|s| s != slot_idx && choices[s] == cand)
}

fn cycle_unique_choice(
    choices: &[SlotChoice; MAX_RASTA_SLOTS],
    slot_idx: usize,
    forward: bool,
) -> SlotChoice {
    let mut c = choices[slot_idx];
    for _ in 0..SlotChoice::ALL.len() {
        c = if forward { c.next() } else { c.prev() };
        if !is_duplicate_for_slot(choices, slot_idx, c) {
            return c;
        }
    }
    SlotChoice::Off
}

/// Processes one frame of input inside our native 2-level Rasta menu.
/// Returns `true` to stay open, `false` to return to the Item Box home list.
unsafe fn update_rasta_submenu(base: u32, sub: &mut RastaSubMenu, pressed: u32, repeat: u32) -> bool {
    let nav = pressed | repeat;

    match sub.page {
        SubPage::Overview => {
            let total = OVERVIEW_ROWS as usize;
            if (nav & UI_BTN_UP) != 0 {
                sub.overview_row = (sub.overview_row + total - 1) % total;
                unsafe { ui_play_sfx(base, 4) };
            } else if (nav & UI_BTN_DOWN) != 0 {
                sub.overview_row = (sub.overview_row + 1) % total;
                unsafe { ui_play_sfx(base, 4) };
            } else if (nav & UI_BTN_LEFT) != 0 {
                match sub.overview_row {
                    0..=2 => {
                        let idx = sub.overview_row;
                        sub.squad.choices[idx] = cycle_unique_choice(&sub.squad.choices, idx, false);
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 4) };
                    }
                    3 => {
                        sub.squad.clone_player_armor = !sub.squad.clone_player_armor;
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 4) };
                    }
                    4 => {
                        sub.squad.draw_aggro = !sub.squad.draw_aggro;
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 4) };
                    }
                    _ => {}
                }
            } else if (nav & UI_BTN_RIGHT) != 0 {
                match sub.overview_row {
                    0..=2 => {
                        let idx = sub.overview_row;
                        sub.squad.choices[idx] = cycle_unique_choice(&sub.squad.choices, idx, true);
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 4) };
                    }
                    3 => {
                        sub.squad.clone_player_armor = !sub.squad.clone_player_armor;
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 4) };
                    }
                    4 => {
                        sub.squad.draw_aggro = !sub.squad.draw_aggro;
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 4) };
                    }
                    _ => {}
                }
            } else if (pressed & UI_BTN_A) != 0 {
                match sub.overview_row {
                    0..=2 => {
                        sub.open_picker(sub.overview_row);
                        unsafe { ui_play_sfx(base, 1) };
                    }
                    3 => {
                        sub.squad.clone_player_armor = !sub.squad.clone_player_armor;
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 1) };
                    }
                    4 => {
                        sub.squad.draw_aggro = !sub.squad.draw_aggro;
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 1) };
                    }
                    5 => {
                        sub.squad.choices = [SlotChoice::Off; MAX_RASTA_SLOTS];
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 1) };
                    }
                    _ => {
                        unsafe { ui_play_sfx(base, 2) };
                        return false;
                    }
                }
            } else if (pressed & UI_BTN_B) != 0 {
                unsafe { ui_play_sfx(base, 2) };
                return false;
            }
            true
        }
        SubPage::Picker {
            slot_idx,
            mut row,
            mut scroll,
        } => {
            let total = SlotChoice::PICKER_ORDER.len();
            let vis = HOME_VISIBLE_ROWS as usize;
            let max_scroll = total.saturating_sub(vis);

            if (nav & UI_BTN_UP) != 0 {
                if row == 0 {
                    row = total - 1;
                    scroll = max_scroll;
                } else {
                    row -= 1;
                    if row < scroll {
                        scroll = row;
                    }
                }
                sub.page = SubPage::Picker {
                    slot_idx,
                    row,
                    scroll,
                };
                unsafe { ui_play_sfx(base, 4) };
            } else if (nav & UI_BTN_DOWN) != 0 {
                if row + 1 >= total {
                    row = 0;
                    scroll = 0;
                } else {
                    row += 1;
                    if row >= scroll + vis {
                        scroll = row + 1 - vis;
                    }
                }
                sub.page = SubPage::Picker {
                    slot_idx,
                    row,
                    scroll,
                };
                unsafe { ui_play_sfx(base, 4) };
            } else if (nav & UI_BTN_RIGHT) != 0 {
                // Fast page-flip to bottom half / next page
                if scroll < max_scroll {
                    let delta = max_scroll - scroll;
                    scroll = max_scroll;
                    row = core::cmp::min(row + delta, total - 1);
                } else {
                    scroll = 0;
                    row = row.saturating_sub(max_scroll);
                }
                sub.page = SubPage::Picker {
                    slot_idx,
                    row,
                    scroll,
                };
                unsafe { ui_play_sfx(base, 4) };
            } else if (nav & UI_BTN_LEFT) != 0 {
                // Fast page-flip to top half / prev page
                if scroll > 0 {
                    let delta = scroll;
                    scroll = 0;
                    row = row.saturating_sub(delta);
                } else {
                    scroll = max_scroll;
                    row = core::cmp::min(row + max_scroll, total - 1);
                }
                sub.page = SubPage::Picker {
                    slot_idx,
                    row,
                    scroll,
                };
                unsafe { ui_play_sfx(base, 4) };
            } else if (pressed & UI_BTN_A) != 0 {
                let picked = SlotChoice::PICKER_ORDER[row];
                if is_duplicate_for_slot(&sub.squad.choices, slot_idx, picked) {
                    // Reject duplicate companion selection with native error buzzer SFX.
                    unsafe { ui_play_sfx(base, 3) };
                } else {
                    sub.squad.choices[slot_idx] = picked;
                    sub.save_now(base);
                    sub.page = SubPage::Overview;
                    unsafe { ui_play_sfx(base, 1) };
                }
            } else if (pressed & UI_BTN_B) != 0 {
                sub.page = SubPage::Overview;
                unsafe { ui_play_sfx(base, 2) };
            }
            true
        }
    }
}

// ============================================================================
// Hooks (Chained Cleanly Around 0-mhgu-sdk via MHGU-Recomp Forge 2.0)
// ============================================================================

/// 1. `uUIItemBox::update` (`0x713db8`):
///    Coordinates home list navigation + our native 2-level "传奇赖狩人" sub-menu.
#[forge::hook(offset = 0x713db8)]
unsafe fn item_box_update(ui: u32) -> u32 {
    let base = forge::mem::text_addr();
    if !unsafe { is_main_thread(base) } || ui == 0 {
        return original!(ui);
    }

    let phase = unsafe { read_u32(ui + 64) };
    if phase == 0 || phase == 2 {
        let st = unsafe { STATE.get_mut() };
        st.home = None;
        st.sub = None;
        st.last_drawn_panel = 0;
        st.last_drawn_mode = 0;
        let out = original!(ui);
        if phase == 0 && unsafe { read_u32(ui + 64) } == 1 {
            let detected = unsafe { detect_home_state(base, ui, None) };
            let st = unsafe { STATE.get_mut() };
            st.home = detected;
        }
        return out;
    }

    if phase != 1 {
        let out = original!(ui);
        if matches!(phase, 3 | 4) && unsafe { read_u32(ui + 64) } == 1 {
            let prev = unsafe { STATE.get_mut() }.home;
            let detected = unsafe { detect_home_state(base, ui, prev) };
            let st = unsafe { STATE.get_mut() };
            st.home = detected;
        }
        return out;
    }

    let spad = unsafe { get_spad(base) };
    if spad == 0 {
        return original!(ui);
    }

    // Subcase A: Our native 2-level Rasta menu is currently open inside the Item Box panel.
    let sub_active = unsafe { STATE.get_mut() }.sub.is_some();
    if sub_active {
        let saved_pressed = unsafe { read_u32(spad + PAD_UI_PRESSED) };
        let saved_repeat = unsafe { read_u32(spad + PAD_UI_REPEAT) };

        let keep_open = {
            let st = unsafe { STATE.get_mut() };
            if let Some(ref mut sub) = st.sub {
                unsafe { update_rasta_submenu(base, sub, saved_pressed, saved_repeat) }
            } else {
                false
            }
        };
        if !keep_open {
            unsafe { STATE.get_mut() }.sub = None;
        }

        // Mask UI buttons while our sub-menu owns the panel so stock/SDK home stays stationary.
        unsafe {
            write_u32(spad + PAD_UI_PRESSED, 0);
            write_u32(spad + PAD_UI_REPEAT, 0);
        }
        let out = original!(ui);
        unsafe {
            write_u32(spad + PAD_UI_PRESSED, saved_pressed);
            write_u32(spad + PAD_UI_REPEAT, saved_repeat);
        }
        return out;
    }

    // Subcase B: Standard Item Box home list navigation.
    let prev = unsafe { STATE.get_mut() }.home;
    let Some(mut home) = (unsafe { detect_home_state(base, ui, prev) }) else {
        unsafe { STATE.get_mut() }.home = None;
        return original!(ui);
    };

    if unsafe { is_system_dialog_open(base) } {
        unsafe { STATE.get_mut() }.home = Some(home);
        return original!(ui);
    }

    let saved_pressed = unsafe { read_u32(spad + PAD_UI_PRESSED) };
    let saved_repeat = unsafe { read_u32(spad + PAD_UI_REPEAT) };
    let nav = saved_pressed | saved_repeat;

    let mut mask_pressed = 0u32;
    let mut mask_repeat = 0u32;
    let mut opened_sub: Option<RastaSubMenu> = None;

    let going_up = (nav & UI_BTN_UP) != 0;
    let going_down = (nav & UI_BTN_DOWN) != 0;
    let confirm = (saved_pressed & UI_BTN_A) != 0;
    let cancel = (saved_pressed & UI_BTN_B) != 0;

    if !cancel {
        if confirm && home.row == home.rasta_row {
            // Confirm on "传奇赖狩人" -> seamlessly switch the native list panel to our 2-level editor!
            mask_pressed |= UI_BTN_A | UI_BTN_UP | UI_BTN_DOWN;
            mask_repeat |= UI_BTN_UP | UI_BTN_DOWN;
            unsafe { ui_play_sfx(base, 1) };
            let (cfg, _) = unsafe { config::load_config(base) };
            opened_sub = Some(RastaSubMenu::new(SquadSelection::from_config(&cfg)));
        } else if going_down && !going_up {
            let old_row = home.row;
            let new_row = (old_row + 1) % home.total_rows;
            home.row = new_row;
            if home.sdk_row_for(old_row) == home.sdk_row_for(new_row) {
                mask_pressed |= UI_BTN_DOWN;
                mask_repeat |= UI_BTN_DOWN;
                unsafe { ui_play_sfx(base, 4) };
            }
        } else if going_up && !going_down {
            let old_row = home.row;
            let new_row = (old_row + home.total_rows - 1) % home.total_rows;
            home.row = new_row;
            if home.sdk_row_for(old_row) == home.sdk_row_for(new_row) {
                mask_pressed |= UI_BTN_UP;
                mask_repeat |= UI_BTN_UP;
                unsafe { ui_play_sfx(base, 4) };
            }
        }
    }

    {
        let st = unsafe { STATE.get_mut() };
        st.home = Some(home);
        if opened_sub.is_some() {
            st.sub = opened_sub;
        }
    }

    if mask_pressed != 0 || mask_repeat != 0 {
        unsafe {
            write_u32(spad + PAD_UI_PRESSED, saved_pressed & !mask_pressed);
            write_u32(spad + PAD_UI_REPEAT, saved_repeat & !mask_repeat);
        }
    }

    let out = original!(ui);

    if mask_pressed != 0 || mask_repeat != 0 {
        unsafe {
            write_u32(spad + PAD_UI_PRESSED, saved_pressed);
            write_u32(spad + PAD_UI_REPEAT, saved_repeat);
        }
    }

    out
}

/// 2. `cUIOItemBox::draw_home` (`0x5c1fa4`):
///    Paints either:
///    - The Item Box home list with "传奇赖狩人" inserted (coexisting cleanly with "扩展装备箱"), or
///    - Our native 2-level Equipment-Set-style squad overview / scrollable 16-entry Rasta picker.
#[forge::hook(offset = 0x5c1fa4)]
unsafe fn item_box_draw_home(panel: u32) -> u32 {
    let out = original!(panel);

    let base = forge::mem::text_addr();
    if !unsafe { is_main_thread(base) } || panel == 0 {
        return out;
    }

    let set_rows_fn: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_UI_HOME_SET_ROWS) as usize) };
    let pos_cursor_fn: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_UI_HOME_POS_CURSOR) as usize) };
    let set_label_fn: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_UI_SET_LABEL) as usize) };
    let set_msg_fn: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_UI_SET_MSG) as usize) };
    let color_pick_fn: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_UI_COLOR_PICK) as usize) };
    let set_color_fn: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_UI_SET_COLOR) as usize) };

    let st = unsafe { STATE.get_mut() };
    let Some(home) = st.home else {
        return out;
    };
    if home.panel != panel
        || unsafe { read_u32(panel + 84) } != home.owner + 300
        || !matches!(unsafe { read_u32(home.owner + 64) }, 1 | 3)
        || unsafe { read_u32(panel + 152) } != 0
    {
        return out;
    }

    let cursor = home.owner + 300;

    // Mode 1 / 2: Native 2-level Rasta Overview or Scrollable Roster Picker!
    if let Some(ref mut sub) = st.sub {
        let rows = sub.visible_rows();
        let mode = sub.mode_tag();
        let selected = sub.selected_visible_row();

        let need_resize =
            st.last_drawn_panel != panel || st.last_drawn_rows != rows || st.last_drawn_mode != mode;
        st.last_drawn_panel = panel;
        st.last_drawn_rows = rows;
        st.last_drawn_mode = mode;

        if need_resize {
            let capacity = unsafe { read_u32(panel + 92) };
            if capacity < rows {
                unsafe { write_u32(panel + 92, rows) };
            }
            unsafe { set_rows_fn(panel, rows) };
            if capacity < rows {
                unsafe { write_u32(panel + 92, capacity) };
            }
        }

        // Move the real MHGU gold cursor bar onto `selected`.
        let stock_vis = unsafe { read_u8(cursor + 13) };
        unsafe {
            write_u8(cursor + 13, selected as u8);
            pos_cursor_fn(panel);
            write_u8(cursor + 13, stock_vis);
        }

        // Paint each visible row label + native MHGU highlight color.
        for visible in 0..rows {
            let widget = unsafe { read_u32(base + OFF_UI_HOME_WIDGETS + 4 * visible) };
            let (text_ptr, available) = sub.format_row(visible as usize);
            unsafe { set_label_fn(panel, widget, 1, text_ptr as u32) };
            let color = unsafe {
                color_pick_fn(
                    u32::from(available),
                    u32::from(selected == visible),
                    0,
                    0,
                )
            };
            unsafe { set_color_fn(panel, widget, 1, color) };
        }
        return out;
    }

    // Mode 0: Standard Item Box home list with "传奇赖狩人" inserted.
    let rows = core::cmp::min(home.total_rows, HOME_VISIBLE_ROWS);
    let need_rows_refresh =
        st.last_drawn_panel != panel || st.last_drawn_rows != rows || st.last_drawn_mode != 0;
    st.last_drawn_panel = panel;
    st.last_drawn_rows = rows;
    st.last_drawn_mode = 0;

    let first = home.row.saturating_sub(HOME_VISIBLE_ROWS - 1);
    let selected = home.row - first;

    if need_rows_refresh {
        let capacity = unsafe { read_u32(panel + 92) };
        if capacity < rows {
            unsafe { write_u32(panel + 92, rows) };
        }
        unsafe { set_rows_fn(panel, rows) };
        if capacity < rows {
            unsafe { write_u32(panel + 92, capacity) };
        }
    }

    let stock_vis = unsafe { read_u8(cursor + 13) };
    unsafe {
        write_u8(cursor + 13, selected as u8);
        pos_cursor_fn(panel);
        write_u8(cursor + 13, stock_vis);
    }

    for visible in 0..rows {
        let r = first + visible;
        let widget = unsafe { read_u32(base + OFF_UI_HOME_WIDGETS + 4 * visible) };

        let available: u8 = if home.has_sdk && r == SDK_ROW {
            unsafe { set_label_fn(panel, widget, 1, SDK_TITLE.as_ptr() as u32) };
            1
        } else if r == home.rasta_row {
            unsafe { set_label_fn(panel, widget, 1, RASTA_TITLE.as_ptr() as u32) };
            1
        } else {
            let native = r
                - u32::from(home.has_sdk && r > SDK_ROW)
                - u32::from(r > home.rasta_row);
            let msg = unsafe { read_u8(base + OFF_UI_HOME_MSG_IDS + native) };
            unsafe { set_msg_fn(panel, widget, 1, 1, 22, msg as u32) };
            if native < 9 {
                unsafe { read_u8(panel + 164 + native) }
            } else {
                1
            }
        };

        let color = unsafe {
            color_pick_fn(
                u32::from(available),
                u32::from(selected == visible),
                0,
                0,
            )
        };
        unsafe { set_color_fn(panel, widget, 1, color) };
    }

    out
}

pub fn install(base: u32) {
    // Detect whether `0-mhgu-sdk` already hooked `0x713db8` BEFORE installing our chained hook.
    let prologue = unsafe { read_u32(base + 0x713db8) };
    let sdk_active = prologue != VANILLA_ITEM_BOX_PROLOGUE;
    SDK_HOOKED_BOX.store(sdk_active, Ordering::Relaxed);

    forge::install_hook!(base, item_box_update);
    forge::install_hook!(base, item_box_draw_home);

    forge::log::prelude::error!(
        "[legend_rasta] Item Box native 2-level menu installed ('传奇赖狩人', coexist_with_sdk={})",
        sdk_active
    );
}
