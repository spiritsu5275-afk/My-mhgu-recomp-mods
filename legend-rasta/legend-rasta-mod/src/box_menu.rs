//! Native MHGU Item Box menu ("传奇赖狩人") for both House Item Box (家里箱子)
//! and Gathering Hub Prep Area Item Box (准备区域箱子).
//!
//! Styled directly inside MHGU's native `cUIOItemBox` list panel (`0x5c1fa4`) with native
//! gold cursor bar, highlight colors, and sound effects — zero ugly white Information popups!
//!
//! Two-level Equipment-Set-style navigation:
//! - Level 1 (编队总览, 6 rows):
//!     0..=2 : 1号位 / 2号位 / 3号位 (A -> open scrollable roster list; Left/Right -> quick switch)
//!     3     : 仇恨：允许吸引怪物 / 不吸引怪物 (A or Left/Right -> toggle & auto-save)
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
use crate::custom::{self, CustomRastaProfile};
use crate::offsets::*;
use crate::styles::{StyleChoice, is_art_valid_for_weapon};

const HOME_VISIBLE_ROWS: u32 = 9;
const OVERVIEW_TOTAL_ROWS: usize = 10;
const STYLE_MENU_ROWS: u32 = 4;
const FACE_MENU_ROWS: usize = 13;
const COLOR_RGB_ROWS: u32 = 4;
const SDK_ROW: u32 = 6;
const VANILLA_ITEM_BOX_PROLOGUE: u32 = 0xe92d_4070;

const SDK_TITLE: &CStr = if crate::LANG_EN { c"Extended Equip" } else { c"扩展装备箱" };
const RASTA_TITLE: &CStr = if crate::LANG_EN { c"Legend Rasta" } else { c"传奇赖狩人" };
const SLOT_PREFIXES: [&[u8]; 3] = if crate::LANG_EN {
    [b"1: ", b"2: ", b"3: "]
} else {
    ["1号位：".as_bytes(), "2号位：".as_bytes(), "3号位：".as_bytes()]
};
const TXT_STYLE_MENU: &[u8] = if crate::LANG_EN {
    b"Style Settings >"
} else {
    "风格设置 (1~3号位) >".as_bytes()
};
const TXT_CUSTOM_FACE: &[u8] = if crate::LANG_EN {
    b"Custom Rasta: Face >"
} else {
    "自定义赖狩人：捏脸 >".as_bytes()
};

/// Curated native-font-safe preset names selectable directly in the Item Box without ImGui.
const PRESET_NAMES: [&str; 12] = if crate::LANG_EN {
    [
        "Custom Hunter",
        "Sapphire Star",
        "Kamura Ace",
        "Yukumo Blade",
        "Bherna Scout",
        "Aether",
        "Sakura",
        "Rin",
        "Zero",
        "Shadow",
        "Crimson",
        "Silver",
    ]
} else {
    [
        "自定义赖狩人",
        "苍蓝星",
        "炎火猎人",
        "结云剑士",
        "龙历院新星",
        "岚",
        "樱",
        "凛",
        "零",
        "影",
        "绯红",
        "银狼",
    ]
};

/// Curated RGB color palettes (`0xFF_BB_GG_RR`) for quick `←/→` cycling in the native Face Menu;
/// press `A` on any color row to enter unrestricted 0..255 R/G/B fine tuning!
const SKIN_PRESETS: [(&str, &str, u32); 10] = [
    ("瓷白", "Porcelain", 0xFF_CF_E3_F7),
    ("白皙", "Fair", 0xFF_B4_CE_EC),
    ("自然", "Natural", 0xFF_99_BA_DF),
    ("暖肤", "Warm", 0xFF_7F_A7_D2),
    ("小麦", "Tan", 0xFF_65_8E_BE),
    ("古铜", "Bronze", 0xFF_4C_74_A3),
    ("深褐", "Deep", 0xFF_38_58_82),
    ("苍白", "Pale", 0xFF_DC_DC_E4),
    ("暗紫", "Drow", 0xFF_98_78_88),
    ("翡翠", "Jade", 0xFF_A0_D4_B8),
];

const HAIR_PRESETS: [(&str, &str, u32); 14] = [
    ("乌黑", "Black", 0xFF_22_20_20),
    ("深棕", "DarkBrown", 0xFF_26_34_4E),
    ("栗棕", "Chestnut", 0xFF_32_52_7E),
    ("亚麻", "Blonde", 0xFF_72_B8_DA),
    ("耀金", "Gold", 0xFF_42_C4_EE),
    ("银白", "Silver", 0xFF_E6_E4_E2),
    ("雪白", "White", 0xFF_FA_FA_FA),
    ("绯红", "Crimson", 0xFF_34_2C_C8),
    ("樱粉", "Sakura", 0xFF_C4_A2_F2),
    ("海蓝", "Ocean", 0xFF_D4_74_2E),
    ("冰蓝", "IceBlue", 0xFF_F0_CE_82),
    ("翠绿", "Emerald", 0xFF_64_B8_3C),
    ("幽紫", "Violet", 0xFF_C8_54_8A),
    ("烈橙", "Orange", 0xFF_28_78_E8),
];

const ACCENT_PRESETS: [(&str, &str, u32); 10] = [
    ("玄黑", "Black", 0xFF_24_24_28),
    ("纯白", "White", 0xFF_F0_F0_F0),
    ("绯红", "Red", 0xFF_30_30_D0),
    ("樱粉", "Pink", 0xFF_B4_88_F0),
    ("曜金", "Gold", 0xFF_38_B8_E8),
    ("钴蓝", "Blue", 0xFF_D8_68_28),
    ("翠绿", "Green", 0xFF_58_B0_40),
    ("紫罗兰", "Purple", 0xFF_C8_48_90),
    ("暗红", "Wine", 0xFF_48_28_80),
    ("铁灰", "Slate", 0xFF_68_62_5E),
];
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
const TXT_BACK_OVERVIEW: &[u8] = if crate::LANG_EN {
    b"Back"
} else {
    "返回上一级".as_bytes()
};
const TXT_CUR_MARK: &[u8] = if crate::LANG_EN {
    b"* "
} else {
    b"> "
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
    StyleMenu {
        row: usize, // 0..=2 slots, 3 = Back
    },
    FaceMenu {
        row: usize,    // 0..FACE_MENU_ROWS
        scroll: usize, // top visible index
    },
    ColorRgb {
        color_idx: usize, // 0=skin, 1=hair, 2=makeup, 3=cloth
        row: usize,       // 0=R, 1=G, 2=B, 3=Back
        ret_row: usize,
        ret_scroll: usize,
    },
}

struct RastaSubMenu {
    squad: SquadSelection,
    custom_prof: CustomRastaProfile,
    overview_row: usize,    // 0..OVERVIEW_TOTAL_ROWS
    overview_scroll: usize, // top visible overview row (0..=OVERVIEW_TOTAL_ROWS - 9)
    page: SubPage,
    flash_row: Option<usize>,
    row_bufs: [[u8; 64]; HOME_VISIBLE_ROWS as usize],
}

impl RastaSubMenu {
    fn new(squad: SquadSelection, custom_prof: CustomRastaProfile) -> Self {
        Self::new_at(squad, custom_prof, 0)
    }

    fn new_at(squad: SquadSelection, custom_prof: CustomRastaProfile, overview_row: usize) -> Self {
        let vis = HOME_VISIBLE_ROWS as usize;
        let max_scroll = OVERVIEW_TOTAL_ROWS.saturating_sub(vis);
        let row = core::cmp::min(overview_row, OVERVIEW_TOTAL_ROWS - 1);
        let scroll = if row >= vis {
            core::cmp::min(row + 1 - vis, max_scroll)
        } else {
            0
        };
        Self {
            squad,
            custom_prof,
            overview_row: row,
            overview_scroll: scroll,
            page: SubPage::Overview,
            flash_row: None,
            row_bufs: [[0u8; 64]; HOME_VISIBLE_ROWS as usize],
        }
    }

    fn mode_tag(&self) -> u32 {
        match self.page {
            SubPage::Overview => 1,
            SubPage::Picker { .. } => 2,
            SubPage::StyleMenu { .. } => 3,
            SubPage::FaceMenu { .. } => 4,
            SubPage::ColorRgb { .. } => 5,
        }
    }

    fn visible_rows(&self) -> u32 {
        match self.page {
            SubPage::Overview => HOME_VISIBLE_ROWS,
            SubPage::Picker { .. } => HOME_VISIBLE_ROWS,
            SubPage::StyleMenu { .. } => STYLE_MENU_ROWS,
            SubPage::FaceMenu { .. } => HOME_VISIBLE_ROWS,
            SubPage::ColorRgb { .. } => COLOR_RGB_ROWS,
        }
    }

    fn selected_visible_row(&self) -> u32 {
        match self.page {
            SubPage::Overview => self.overview_row.saturating_sub(self.overview_scroll) as u32,
            SubPage::Picker { row, scroll, .. } => row.saturating_sub(scroll) as u32,
            SubPage::StyleMenu { row } => row as u32,
            SubPage::FaceMenu { row, scroll } => row.saturating_sub(scroll) as u32,
            SubPage::ColorRgb { row, .. } => row as u32,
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
            "[legend_rasta] box menu saved squad (ok={}): count={} draw_aggro={} slots=[{}, {}, {}]",
            saved,
            self.squad.count,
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
            SubPage::Overview => match self.overview_scroll + vis_idx {
                slot_i @ 0..=2 => {
                    let c = self.squad.choices[slot_i];
                    push(SLOT_PREFIXES[slot_i]);
                    if c == SlotChoice::CustomRasta {
                        push(self.custom_prof.name_str().as_bytes());
                    } else {
                        push(c.short_label().as_bytes());
                    }
                    let (wt, is_indep) = c.weapon_profile(&self.custom_prof);
                    let st = self.squad.styles[slot_i];
                    if c != SlotChoice::Off
                        && !is_indep
                        && st.is_compatible(wt, is_indep)
                        && !matches!(st, StyleChoice::Auto)
                    {
                        push(b"[");
                        push(st.short_label().as_bytes());
                        push(b"]");
                    }
                    if c == SlotChoice::Off { 0 } else { 1 }
                }
                3 => {
                    push(TXT_STYLE_MENU);
                    1
                }
                4 => {
                    push(TXT_CUSTOM_FACE);
                    1
                }
                5 => {
                    if crate::LANG_EN {
                        push(b"Custom Rasta: Equip [");
                    } else {
                        push("自定义赖狩人：选装备 [".as_bytes());
                    }
                    push(self.custom_prof.weapon_display_name().as_bytes());
                    if self.custom_prof.ext_weapon_id != 0 {
                        let mut id_buf = [0u8; 8];
                        push(b" #");
                        push(fmt_u32_bytes(self.custom_prof.ext_weapon_id as u32, &mut id_buf));
                    }
                    push(b"] >");
                    1
                }
                6 => {
                    push(self.squad.power_tier.box_label());
                    1
                }
                7 => {
                    if self.squad.draw_aggro {
                        push(TXT_AGGRO_ON);
                    } else {
                        push(TXT_AGGRO_OFF);
                    }
                    1
                }
                8 => {
                    let any_active = self.squad.choices.iter().any(|&c| c != SlotChoice::Off);
                    push(TXT_BENCH_ALL);
                    if any_active { 1 } else { 0 }
                }
                _ => {
                    push(TXT_BACK);
                    1
                }
            },
            SubPage::FaceMenu { scroll, .. } => {
                // Exact MHGU Character Creation (`uUIPlayerCreate`, 0x6879b4..0x688080) order & counts:
                // 0: Name, 1: Gender (2), 2: Face (18), 3: Skin Color, 4: Eye Color (10),
                // 5: Features (15, #15=None), 6: Features Color, 7: Voice (20, A:Test),
                // 8: Hair (30), 9: Hair Color, 10: Innerwear (7), 11: Innerwear Color, 12: Save
                let item = scroll + vis_idx;
                let mut nb = [0u8; 8];
                let mut fmt_color_row = |ci: usize, lbl_cn: &str, lbl_en: &str| {
                    push(if crate::LANG_EN { lbl_en.as_bytes() } else { lbl_cn.as_bytes() });
                    let rgba = self.custom_prof.char_colors[ci];
                    let preset_name = match ci {
                        0 => find_color_name(&SKIN_PRESETS, rgba),
                        1 => find_color_name(&HAIR_PRESETS, rgba),
                        _ => find_color_name(&ACCENT_PRESETS, rgba),
                    };
                    if let Some(n) = preset_name {
                        push(n.as_bytes());
                    } else {
                        push(if crate::LANG_EN { b"Custom RGB" } else { "自定义RGB".as_bytes() });
                    }
                    push(b" [A:RGB]");
                };
                match item {
                    0 => {
                        push(if crate::LANG_EN { b"Name: " } else { "名字：".as_bytes() });
                        push(self.custom_prof.name_str().as_bytes());
                        push(if crate::LANG_EN { b" [A:Edit]" } else { " [A:输入]".as_bytes() });
                    }
                    1 => {
                        push(if crate::LANG_EN { b"Gender: " } else { "性别：".as_bytes() });
                        if self.custom_prof.gender == 0 {
                            push(if crate::LANG_EN { b"Male" } else { "男性".as_bytes() });
                        } else {
                            push(if crate::LANG_EN { b"Female" } else { "女性".as_bytes() });
                        }
                    }
                    2 => {
                        push(if crate::LANG_EN { b"Face: " } else { "脸型：".as_bytes() });
                        push(fmt_u32_bytes(self.custom_prof.face.min(17) as u32 + 1, &mut nb));
                        push(b" / 18");
                    }
                    3 => fmt_color_row(0, "肤色：", "Skin Color: "),
                    4 => {
                        push(if crate::LANG_EN { b"Eye Color: " } else { "眼睛颜色：".as_bytes() });
                        push(fmt_u32_bytes(self.custom_prof.eye_color.min(9) as u32 + 1, &mut nb));
                        push(b" / 10");
                    }
                    5 => {
                        push(if crate::LANG_EN { b"Features: " } else { "面部特征：".as_bytes() });
                        let f = self.custom_prof.features.min(14);
                        if f == 14 {
                            push(if crate::LANG_EN { b"None (15/15)" } else { "无 (15/15)".as_bytes() });
                        } else {
                            push(fmt_u32_bytes(f as u32 + 1, &mut nb));
                            push(b" / 15");
                        }
                    }
                    6 => fmt_color_row(2, "特征颜色：", "Feature Col: "),
                    7 => {
                        push(if crate::LANG_EN { b"Voice: " } else { "声音：".as_bytes() });
                        push(fmt_u32_bytes(self.custom_prof.voice.min(19) as u32 + 1, &mut nb));
                        push(if crate::LANG_EN {
                            b" / 20 [A:Test]"
                        } else {
                            " / 20 [A:试听]".as_bytes()
                        });
                    }
                    8 => {
                        push(if crate::LANG_EN { b"Hairstyle: " } else { "发型：".as_bytes() });
                        push(fmt_u32_bytes(self.custom_prof.hair.min(29) as u32 + 1, &mut nb));
                        push(b" / 30");
                    }
                    9 => fmt_color_row(1, "发色：", "Hair Color: "),
                    10 => {
                        push(if crate::LANG_EN { b"Innerwear: " } else { "内衣款式：".as_bytes() });
                        push(fmt_u32_bytes(self.custom_prof.innerwear.min(6) as u32 + 1, &mut nb));
                        push(b" / 7");
                    }
                    11 => fmt_color_row(3, "内衣颜色：", "Cloth Color: "),
                    _ => {
                        push(if crate::LANG_EN {
                            b"Save & Return"
                        } else {
                            "保存并返回".as_bytes()
                        });
                    }
                }
                1
            }
            SubPage::ColorRgb { color_idx, .. } => {
                let rgba = self.custom_prof.char_colors[color_idx];
                let r = rgba & 0xFF;
                let g = (rgba >> 8) & 0xFF;
                let b = (rgba >> 16) & 0xFF;
                let mut nb = [0u8; 8];
                match vis_idx {
                    0 => {
                        push(if crate::LANG_EN { b"Red (R): " } else { "红 (R)：".as_bytes() });
                        push(fmt_u32_bytes(r, &mut nb));
                        push(b" / 255");
                    }
                    1 => {
                        push(if crate::LANG_EN { b"Green (G): " } else { "绿 (G)：".as_bytes() });
                        push(fmt_u32_bytes(g, &mut nb));
                        push(b" / 255");
                    }
                    2 => {
                        push(if crate::LANG_EN { b"Blue (B): " } else { "蓝 (B)：".as_bytes() });
                        push(fmt_u32_bytes(b, &mut nb));
                        push(b" / 255");
                    }
                    _ => {
                        push(TXT_BACK_OVERVIEW);
                    }
                }
                1
            }
            SubPage::StyleMenu { .. } => match vis_idx {
                0..=2 => {
                    let c = self.squad.choices[vis_idx];
                    push(SLOT_PREFIXES[vis_idx]);
                    if c == SlotChoice::Off {
                        push(c.short_label().as_bytes());
                        0
                    } else {
                        let (wt, is_indep) = c.weapon_profile(&self.custom_prof);
                        let st = if self.squad.styles[vis_idx].is_compatible(wt, is_indep) {
                            self.squad.styles[vis_idx]
                        } else {
                            StyleChoice::Auto
                        };
                        if c == SlotChoice::CustomRasta {
                            push(self.custom_prof.name_str().as_bytes());
                        } else {
                            push(c.short_label().as_bytes());
                        }
                        push(b" [");
                        push(st.short_label().as_bytes());
                        push(b"]");
                        if is_indep { 0 } else { 1 }
                    }
                }
                _ => {
                    push(TXT_BACK_OVERVIEW);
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
                if choice == SlotChoice::CustomRasta {
                    push(self.custom_prof.name_str().as_bytes());
                    if self.custom_prof.has_equip_snapshot != 0 {
                        push(b" - ");
                        push(self.custom_prof.weapon_display_name().as_bytes());
                    }
                } else {
                    push(choice.picker_label().as_bytes());
                }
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
    editing_custom_equip: bool,
    editing_custom_face: bool,
    renaming_custom_rasta: bool,
    last_drawn_rows: u32,
    last_drawn_panel: u32,
    last_drawn_mode: u32, // 0=home, 1=overview, 2=picker, 3=style, 4=face, 5=rgb
}

impl BoxMenuState {
    const fn new() -> Self {
        Self {
            home: None,
            sub: None,
            editing_custom_equip: false,
            editing_custom_face: false,
            renaming_custom_rasta: false,
            last_drawn_rows: 0,
            last_drawn_panel: 0,
            last_drawn_mode: 0,
        }
    }
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum SubAction {
    StayOpen,
    CloseToHome,
    OpenNativeCustomEquip,
    EnterNativeCustomFace,
    ExitNativeCustomFace,
    OpenNativeKeyboard,
}

fn fmt_u32_bytes<'a>(mut v: u32, buf: &'a mut [u8; 8]) -> &'a [u8] {
    if v == 0 {
        buf[0] = b'0';
        return &buf[..1];
    }
    let mut rev = [0u8; 8];
    let mut n = 0usize;
    while v > 0 && n < rev.len() {
        rev[n] = b'0' + (v % 10) as u8;
        v /= 10;
        n += 1;
    }
    for i in 0..n {
        buf[i] = rev[n - 1 - i];
    }
    &buf[..n]
}

fn find_color_name(table: &[(&'static str, &'static str, u32)], rgba: u32) -> Option<&'static str> {
    for &(cn, en, val) in table {
        if val == rgba {
            return Some(if crate::LANG_EN { en } else { cn });
        }
    }
    None
}

fn cycle_color_preset(table: &[(&'static str, &'static str, u32)], cur: u32, forward: bool) -> u32 {
    let idx = table.iter().position(|&(_, _, v)| v == cur);
    let next = match idx {
        Some(i) => {
            if forward {
                (i + 1) % table.len()
            } else {
                (i + table.len() - 1) % table.len()
            }
        }
        None => 0,
    };
    table[next].2
}

fn sanitize_custom_rasta_slots(
    sel: &mut SquadSelection,
    prof: &CustomRastaProfile,
    base: u32,
) {
    let wt = prof.weapon_type;
    let is_indep = prof.is_independent_ext();
    let mut changed = false;
    for s in 0..MAX_RASTA_SLOTS {
        if sel.choices[s] != SlotChoice::CustomRasta {
            continue;
        }
        if !sel.styles[s].is_compatible(wt, is_indep) {
            sel.styles[s] = StyleChoice::Auto;
            changed = true;
        }
        for a in 0..3usize {
            let aid = sel.arts[s][a];
            if aid != 0 && !is_art_valid_for_weapon(aid, wt, is_indep) {
                sel.arts[s][a] = 0;
                changed = true;
            }
        }
    }
    if changed {
        sel.sync_count();
        let _ = unsafe { config::save_squad_selection(base, sel) };
    }
}

fn cycle_preset_name(prof: &mut CustomRastaProfile, forward: bool) {
    let cur = prof.name_str();
    let idx = PRESET_NAMES.iter().position(|&n| n == cur);
    let next = match idx {
        Some(i) => {
            if forward {
                (i + 1) % PRESET_NAMES.len()
            } else {
                (i + PRESET_NAMES.len() - 1) % PRESET_NAMES.len()
            }
        }
        None => 0,
    };
    let s = PRESET_NAMES[next].as_bytes();
    prof.name = [0u8; 32];
    let n = core::cmp::min(s.len(), 31);
    prof.name[..n].copy_from_slice(&s[..n]);
}

static STATE: SyncCell<BoxMenuState> = SyncCell::new(BoxMenuState::new());
static SDK_HOOKED_BOX: AtomicBool = AtomicBool::new(false);

// ============================================================================
// UI Native Call Helpers
// ============================================================================

/// Opens MHGU's real native system software keyboard (`sKeyboard` -> `nn::swkbd::ShowKeyboard`)
/// pre-filled with `initial_name_utf8` (exact sequence used by `uUIItemBox` at `0x729050`).
unsafe fn open_native_keyboard(base: u32, initial_name_utf8: &[u8]) -> bool {
    let skbd = unsafe { read_u32(base + OFF_KEYBOARD_MGR_PTR) };
    if skbd == 0 {
        return false;
    }

    // Prepare null-terminated UTF-8 initial text buffer on stack.
    let mut init_buf = [0u8; 64];
    let mut n = 0usize;
    while n < initial_name_utf8.len() && n < 63 && initial_name_utf8[n] != 0 {
        init_buf[n] = initial_name_utf8[n];
        n += 1;
    }
    init_buf[n] = 0;

    let hide_guide: unsafe extern "C" fn(u32) =
        unsafe { core::mem::transmute((base + OFF_UI_HIDE_GUIDE_BAR) as usize) };
    let kbd_init: unsafe extern "C" fn(u32) =
        unsafe { core::mem::transmute((base + OFF_KBD_INIT) as usize) };
    let kbd_open: unsafe extern "C" fn(u32, *const u8, u32) =
        unsafe { core::mem::transmute((base + OFF_KBD_OPEN) as usize) };

    unsafe {
        hide_guide(0xFFFF_FFFF);
        kbd_init(skbd);
        // Exact field writes from `0x55f208(skbd, mode=0, max_chars=10, pos={0,0}, scale={1,1})`
        // written directly to avoid VFP float-register ABI assumptions.
        write_u8(skbd + 0x20, 1);
        write_u32(skbd + 0x24, 0); // mode 0: full UTF-8 keyboard (CN/JP/EN/symbols)
        write_u32(skbd + 0x28, 10); // max 10 chars (same as MHGU hunter & equip set names -> <= 30 UTF-8 bytes)
        write_f32(skbd + 0x30, 0.0);
        write_f32(skbd + 0x34, 0.0);
        write_f32(skbd + 0x38, 1.0);
        write_f32(skbd + 0x3c, 1.0);
        write_u8(skbd + SKBD_BUSY_FLAG, 1);
        kbd_open(skbd, init_buf.as_ptr(), 0);
    }
    true
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum KbdPollResult {
    StillOpen,
    Cancelled,
    Confirmed,
}

/// Polls MHGU's active `sKeyboard` session (`0x7290e0` / `0x72d660`).
/// When confirmed, writes the sanitized UTF-8 result into `prof.name` (<= 31 bytes on a char boundary).
unsafe fn poll_native_keyboard(base: u32, prof: &mut CustomRastaProfile) -> KbdPollResult {
    let skbd = unsafe { read_u32(base + OFF_KEYBOARD_MGR_PTR) };
    if skbd == 0 {
        return KbdPollResult::Cancelled;
    }

    if unsafe { read_u8(skbd + SKBD_BUSY_FLAG) } == 1 {
        return KbdPollResult::StillOpen;
    }

    let status = unsafe { read_u8(skbd + SKBD_STATUS) };
    let close_kbd: unsafe extern "C" fn(u32) =
        unsafe { core::mem::transmute((base + OFF_KBD_CLOSE) as usize) };

    if status == 2 || status == 3 {
        // Read NUL-terminated UTF-8 string from `skbd + 0x202`.
        let mut raw = [0u8; 64];
        let mut raw_len = 0usize;
        while raw_len < raw.len() {
            let b = unsafe { read_u8(skbd + SKBD_UTF8_RESULT + raw_len as u32) };
            if b == 0 {
                break;
            }
            raw[raw_len] = b;
            raw_len += 1;
        }
        unsafe { close_kbd(skbd) };

        if let Ok(s) = core::str::from_utf8(&raw[..raw_len]) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                // Copy up to 31 UTF-8 bytes without splitting a multi-byte character.
                let mut end = 0usize;
                for (idx, ch) in trimmed.char_indices() {
                    let next = idx + ch.len_utf8();
                    if next > 31 {
                        break;
                    }
                    end = next;
                }
                if end > 0 {
                    prof.name = [0u8; 32];
                    prof.name[..end].copy_from_slice(&trimmed.as_bytes()[..end]);
                    return KbdPollResult::Confirmed;
                }
            }
        }
        return KbdPollResult::Cancelled;
    } else {
        // Match GU `0x7290ec..0x7290f8`: once `SKBD_BUSY_FLAG != 1`, ANY status other than
        // 2/3 (including 0, 1, or error codes) closes the keyboard and returns Cancelled so
        // the Item Box can NEVER softlock waiting for swkbd!
        unsafe { close_kbd(skbd) };
        return KbdPollResult::Cancelled;
    }
}

unsafe fn force_close_native_keyboard(base: u32) {
    let skbd = unsafe { read_u32(base + OFF_KEYBOARD_MGR_PTR) };
    if skbd != 0 {
        let close_kbd: unsafe extern "C" fn(u32) =
            unsafe { core::mem::transmute((base + OFF_KBD_CLOSE) as usize) };
        unsafe { close_kbd(skbd) };
    }
}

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

/// Processes one frame of input inside our native multi-level Rasta menu.
unsafe fn update_rasta_submenu(
    base: u32,
    sub: &mut RastaSubMenu,
    pressed: u32,
    repeat: u32,
) -> SubAction {
    let nav = pressed | repeat;

    match sub.page {
        SubPage::Overview => {
            let total = OVERVIEW_TOTAL_ROWS;
            let vis = HOME_VISIBLE_ROWS as usize;
            let max_scroll = total.saturating_sub(vis);
            if (nav & UI_BTN_UP) != 0 {
                if sub.overview_row == 0 {
                    sub.overview_row = total - 1;
                    sub.overview_scroll = max_scroll;
                } else {
                    sub.overview_row -= 1;
                    if sub.overview_row < sub.overview_scroll {
                        sub.overview_scroll = sub.overview_row;
                    }
                }
                sub.flash_row = None;
                unsafe { ui_play_sfx(base, 4) };
            } else if (nav & UI_BTN_DOWN) != 0 {
                if sub.overview_row + 1 >= total {
                    sub.overview_row = 0;
                    sub.overview_scroll = 0;
                } else {
                    sub.overview_row += 1;
                    if sub.overview_row >= sub.overview_scroll + vis {
                        sub.overview_scroll = sub.overview_row + 1 - vis;
                    }
                }
                sub.flash_row = None;
                unsafe { ui_play_sfx(base, 4) };
            } else if (nav & UI_BTN_LEFT) != 0 {
                sub.flash_row = None;
                match sub.overview_row {
                    0..=2 => {
                        let idx = sub.overview_row;
                        sub.squad.choices[idx] = cycle_unique_choice(&sub.squad.choices, idx, false);
                        sub.squad.styles[idx] = StyleChoice::Auto;
                        sub.squad.arts[idx] = [0; 3];
                        sub.squad.sp_masks[idx] = 0;
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 4) };
                    }
                    6 => {
                        sub.squad.power_tier = sub.squad.power_tier.prev();
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 4) };
                    }
                    7 => {
                        sub.squad.draw_aggro = !sub.squad.draw_aggro;
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 4) };
                    }
                    _ => {}
                }
            } else if (nav & UI_BTN_RIGHT) != 0 {
                sub.flash_row = None;
                match sub.overview_row {
                    0..=2 => {
                        let idx = sub.overview_row;
                        sub.squad.choices[idx] = cycle_unique_choice(&sub.squad.choices, idx, true);
                        sub.squad.styles[idx] = StyleChoice::Auto;
                        sub.squad.arts[idx] = [0; 3];
                        sub.squad.sp_masks[idx] = 0;
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 4) };
                    }
                    6 => {
                        sub.squad.power_tier = sub.squad.power_tier.next();
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 4) };
                    }
                    7 => {
                        sub.squad.draw_aggro = !sub.squad.draw_aggro;
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 4) };
                    }
                    _ => {}
                }
            } else if (pressed & UI_BTN_A) != 0 {
                sub.flash_row = None;
                match sub.overview_row {
                    0..=2 => {
                        sub.open_picker(sub.overview_row);
                        unsafe { ui_play_sfx(base, 1) };
                    }
                    3 => {
                        sub.page = SubPage::StyleMenu { row: 0 };
                        unsafe { ui_play_sfx(base, 1) };
                    }
                    4 => {
                        if unsafe { local_is_hunter(base) } {
                            return SubAction::EnterNativeCustomFace;
                        } else {
                            unsafe { ui_play_sfx(base, 3) };
                        }
                    }
                    5 => {
                        if unsafe { local_is_hunter(base) } {
                            return SubAction::OpenNativeCustomEquip;
                        } else {
                            unsafe { ui_play_sfx(base, 3) };
                        }
                    }
                    6 => {
                        sub.squad.power_tier = sub.squad.power_tier.next();
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 1) };
                    }
                    7 => {
                        sub.squad.draw_aggro = !sub.squad.draw_aggro;
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 1) };
                    }
                    8 => {
                        sub.squad.choices = [SlotChoice::Off; MAX_RASTA_SLOTS];
                        sub.save_now(base);
                        unsafe { ui_play_sfx(base, 1) };
                    }
                    _ => {
                        unsafe { ui_play_sfx(base, 2) };
                        return SubAction::CloseToHome;
                    }
                }
            } else if (pressed & UI_BTN_B) != 0 {
                unsafe { ui_play_sfx(base, 2) };
                return SubAction::CloseToHome;
            }
            SubAction::StayOpen
        }
        SubPage::FaceMenu { mut row, mut scroll } => {
            let total = FACE_MENU_ROWS;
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
                sub.page = SubPage::FaceMenu { row, scroll };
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
                sub.page = SubPage::FaceMenu { row, scroll };
                unsafe { ui_play_sfx(base, 4) };
            } else if (nav & (UI_BTN_LEFT | UI_BTN_RIGHT)) != 0 {
                let fwd = (nav & UI_BTN_RIGHT) != 0;
                let mut edit_kind: Option<custom::FaceEditKind> = None;
                match row {
                    0 => {
                        cycle_preset_name(&mut sub.custom_prof, fwd);
                        custom::set_cached_profile(sub.custom_prof);
                    }
                    1 => {
                        sub.custom_prof.gender ^= 1;
                        edit_kind = Some(custom::FaceEditKind::Gender);
                    }
                    2 => {
                        sub.custom_prof.face = if fwd {
                            (sub.custom_prof.face.min(17) + 1) % 18
                        } else {
                            (sub.custom_prof.face.min(17) + 17) % 18
                        };
                        edit_kind = Some(custom::FaceEditKind::Face);
                    }
                    3 => {
                        sub.custom_prof.char_colors[0] =
                            cycle_color_preset(&SKIN_PRESETS, sub.custom_prof.char_colors[0], fwd);
                        edit_kind = Some(custom::FaceEditKind::Color);
                    }
                    4 => {
                        sub.custom_prof.eye_color = if fwd {
                            (sub.custom_prof.eye_color.min(9) + 1) % 10
                        } else {
                            (sub.custom_prof.eye_color.min(9) + 9) % 10
                        };
                        edit_kind = Some(custom::FaceEditKind::EyeColor);
                    }
                    5 => {
                        sub.custom_prof.features = if fwd {
                            (sub.custom_prof.features.min(14) + 1) % 15
                        } else {
                            (sub.custom_prof.features.min(14) + 14) % 15
                        };
                        edit_kind = Some(custom::FaceEditKind::Features);
                    }
                    6 => {
                        sub.custom_prof.char_colors[2] = cycle_color_preset(
                            &ACCENT_PRESETS,
                            sub.custom_prof.char_colors[2],
                            fwd,
                        );
                        edit_kind = Some(custom::FaceEditKind::Color);
                    }
                    7 => {
                        sub.custom_prof.voice = if fwd {
                            (sub.custom_prof.voice.min(19) + 1) % 20
                        } else {
                            (sub.custom_prof.voice.min(19) + 19) % 20
                        };
                        edit_kind = Some(custom::FaceEditKind::Voice);
                    }
                    8 => {
                        sub.custom_prof.hair = if fwd {
                            (sub.custom_prof.hair.min(29) + 1) % 30
                        } else {
                            (sub.custom_prof.hair.min(29) + 29) % 30
                        };
                        edit_kind = Some(custom::FaceEditKind::Hair);
                    }
                    9 => {
                        sub.custom_prof.char_colors[1] =
                            cycle_color_preset(&HAIR_PRESETS, sub.custom_prof.char_colors[1], fwd);
                        edit_kind = Some(custom::FaceEditKind::Color);
                    }
                    10 => {
                        sub.custom_prof.innerwear = if fwd {
                            (sub.custom_prof.innerwear.min(6) + 1) % 7
                        } else {
                            (sub.custom_prof.innerwear.min(6) + 6) % 7
                        };
                        edit_kind = Some(custom::FaceEditKind::Innerwear);
                    }
                    11 => {
                        sub.custom_prof.char_colors[3] = cycle_color_preset(
                            &ACCENT_PRESETS,
                            sub.custom_prof.char_colors[3],
                            fwd,
                        );
                        edit_kind = Some(custom::FaceEditKind::Color);
                    }
                    _ => {}
                }
                if let Some(kind) = edit_kind {
                    unsafe { custom::live_update_face_preview(base, &sub.custom_prof, kind) };
                }
                if row != 7 {
                    unsafe { ui_play_sfx(base, 4) };
                }
            } else if (pressed & UI_BTN_A) != 0 {
                match row {
                    0 => {
                        return SubAction::OpenNativeKeyboard;
                    }
                    1 => {
                        sub.custom_prof.gender ^= 1;
                        unsafe {
                            custom::live_update_face_preview(
                                base,
                                &sub.custom_prof,
                                custom::FaceEditKind::Gender,
                            );
                        }
                        unsafe { ui_play_sfx(base, 1) };
                    }
                    3 | 6 | 9 | 11 => {
                        let color_idx = match row {
                            3 => 0,  // Skin
                            6 => 2,  // Features
                            9 => 1,  // Hair
                            _ => 3,  // Innerwear
                        };
                        sub.page = SubPage::ColorRgb {
                            color_idx,
                            row: 0,
                            ret_row: row,
                            ret_scroll: scroll,
                        };
                        unsafe { ui_play_sfx(base, 1) };
                    }
                    7 => {
                        // A on Voice auditions the current hunter voice (cycles all 7 clips)!
                        unsafe {
                            custom::live_update_face_preview(
                                base,
                                &sub.custom_prof,
                                custom::FaceEditKind::Voice,
                            );
                        }
                    }
                    12 => {
                        unsafe { ui_play_sfx(base, 1) };
                        return SubAction::ExitNativeCustomFace;
                    }
                    _ => {
                        // A on numeric rows advances by +1 for quick one-hand browsing!
                        match row {
                            2 => {
                                sub.custom_prof.face = (sub.custom_prof.face.min(17) + 1) % 18;
                                unsafe {
                                    custom::live_update_face_preview(
                                        base,
                                        &sub.custom_prof,
                                        custom::FaceEditKind::Face,
                                    );
                                }
                            }
                            4 => {
                                sub.custom_prof.eye_color =
                                    (sub.custom_prof.eye_color.min(9) + 1) % 10;
                                unsafe {
                                    custom::live_update_face_preview(
                                        base,
                                        &sub.custom_prof,
                                        custom::FaceEditKind::EyeColor,
                                    );
                                }
                            }
                            5 => {
                                sub.custom_prof.features =
                                    (sub.custom_prof.features.min(14) + 1) % 15;
                                unsafe {
                                    custom::live_update_face_preview(
                                        base,
                                        &sub.custom_prof,
                                        custom::FaceEditKind::Features,
                                    );
                                }
                            }
                            8 => {
                                sub.custom_prof.hair = (sub.custom_prof.hair.min(29) + 1) % 30;
                                unsafe {
                                    custom::live_update_face_preview(
                                        base,
                                        &sub.custom_prof,
                                        custom::FaceEditKind::Hair,
                                    );
                                }
                            }
                            10 => {
                                sub.custom_prof.innerwear =
                                    (sub.custom_prof.innerwear.min(6) + 1) % 7;
                                unsafe {
                                    custom::live_update_face_preview(
                                        base,
                                        &sub.custom_prof,
                                        custom::FaceEditKind::Innerwear,
                                    );
                                }
                            }
                            _ => {}
                        }
                        unsafe { ui_play_sfx(base, 4) };
                    }
                }
            } else if (pressed & UI_BTN_B) != 0 {
                unsafe { ui_play_sfx(base, 2) };
                return SubAction::ExitNativeCustomFace;
            }
            SubAction::StayOpen
        }
        SubPage::ColorRgb {
            color_idx,
            mut row,
            ret_row,
            ret_scroll,
        } => {
            let total = COLOR_RGB_ROWS as usize;
            if (nav & UI_BTN_UP) != 0 {
                row = (row + total - 1) % total;
                sub.page = SubPage::ColorRgb {
                    color_idx,
                    row,
                    ret_row,
                    ret_scroll,
                };
                unsafe { ui_play_sfx(base, 4) };
            } else if (nav & UI_BTN_DOWN) != 0 {
                row = (row + 1) % total;
                sub.page = SubPage::ColorRgb {
                    color_idx,
                    row,
                    ret_row,
                    ret_scroll,
                };
                unsafe { ui_play_sfx(base, 4) };
            } else if (nav & (UI_BTN_LEFT | UI_BTN_RIGHT)) != 0 && row < 3 {
                let fwd = (nav & UI_BTN_RIGHT) != 0;
                let shift = (row * 8) as u32;
                let mut rgba = sub.custom_prof.char_colors[color_idx];
                let ch = ((rgba >> shift) & 0xFF) as i32;
                let next_ch = (ch + if fwd { 8 } else { -8 }).clamp(0, 255) as u32;
                rgba = (rgba & !(0xFF << shift)) | (next_ch << shift) | 0xFF00_0000;
                sub.custom_prof.char_colors[color_idx] = rgba;
                unsafe {
                    custom::live_update_face_preview(
                        base,
                        &sub.custom_prof,
                        custom::FaceEditKind::Color,
                    );
                }
                unsafe { ui_play_sfx(base, 4) };
            } else if (pressed & UI_BTN_B) != 0 || ((pressed & UI_BTN_A) != 0 && row == 3) {
                sub.page = SubPage::FaceMenu {
                    row: ret_row,
                    scroll: ret_scroll,
                };
                unsafe { ui_play_sfx(base, 2) };
            }
            SubAction::StayOpen
        }
        SubPage::StyleMenu { mut row } => {
            let total = STYLE_MENU_ROWS as usize;
            if (nav & UI_BTN_UP) != 0 {
                row = (row + total - 1) % total;
                sub.page = SubPage::StyleMenu { row };
                unsafe { ui_play_sfx(base, 4) };
            } else if (nav & UI_BTN_DOWN) != 0 {
                row = (row + 1) % total;
                sub.page = SubPage::StyleMenu { row };
                unsafe { ui_play_sfx(base, 4) };
            } else if (nav & UI_BTN_LEFT) != 0 && row < MAX_RASTA_SLOTS {
                let c = sub.squad.choices[row];
                let (wt, is_indep) = c.weapon_profile(&sub.custom_prof);
                if c != SlotChoice::Off && !is_indep {
                    sub.squad.styles[row] = sub.squad.styles[row].prev_compatible(wt, is_indep);
                    sub.save_now(base);
                    unsafe { ui_play_sfx(base, 4) };
                } else {
                    unsafe { ui_play_sfx(base, 3) };
                }
            } else if ((nav & UI_BTN_RIGHT) != 0 || (pressed & UI_BTN_A) != 0) && row < MAX_RASTA_SLOTS {
                let c = sub.squad.choices[row];
                let (wt, is_indep) = c.weapon_profile(&sub.custom_prof);
                if c != SlotChoice::Off && !is_indep {
                    sub.squad.styles[row] = sub.squad.styles[row].next_compatible(wt, is_indep);
                    sub.save_now(base);
                    unsafe { ui_play_sfx(base, if (pressed & UI_BTN_A) != 0 { 1 } else { 4 }) };
                } else {
                    unsafe { ui_play_sfx(base, 3) };
                }
            } else if (pressed & UI_BTN_A) != 0 || (pressed & UI_BTN_B) != 0 {
                sub.page = SubPage::Overview;
                unsafe { ui_play_sfx(base, 2) };
            }
            SubAction::StayOpen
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
                    if sub.squad.choices[slot_idx] != picked {
                        sub.squad.choices[slot_idx] = picked;
                        sub.squad.styles[slot_idx] = StyleChoice::Auto;
                        sub.squad.arts[slot_idx] = [0; 3];
                        sub.squad.sp_masks[slot_idx] = 0;
                    }
                    sub.save_now(base);
                    sub.page = SubPage::Overview;
                    unsafe { ui_play_sfx(base, 1) };
                }
            } else if (pressed & UI_BTN_B) != 0 {
                sub.page = SubPage::Overview;
                unsafe { ui_play_sfx(base, 2) };
            }
            SubAction::StayOpen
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
        if st.renaming_custom_rasta {
            unsafe { force_close_native_keyboard(base) };
            st.renaming_custom_rasta = false;
        }
        if st.editing_custom_equip {
            unsafe { custom::finish_custom_equip_session(base, true) };
            st.editing_custom_equip = false;
        }
        if st.editing_custom_face {
            unsafe { custom::finish_custom_face_session(base) };
            st.editing_custom_face = false;
        }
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
            let was_custom_equip = unsafe { STATE.get_mut() }.editing_custom_equip;
            if was_custom_equip {
                unsafe { custom::finish_custom_equip_session(base, true) };
                let prev = unsafe { STATE.get_mut() }.home;
                let detected = unsafe { detect_home_state(base, ui, prev) };
                let mut sel = unsafe { config::ensure_squad_cached(base) };
                let prof = unsafe { custom::get_profile(base) };
                sanitize_custom_rasta_slots(&mut sel, &prof, base);
                let st = unsafe { STATE.get_mut() };
                st.editing_custom_equip = false;
                st.home = detected;
                st.sub = Some(RastaSubMenu::new_at(sel, prof, 5));
                return out;
            }
            let prev = unsafe { STATE.get_mut() }.home;
            let detected = unsafe { detect_home_state(base, ui, prev) };
            let st = unsafe { STATE.get_mut() };
            st.home = detected;
        }
        return out;
    }

    // Safety fallback if native Manage Equipment returned to phase 1 on a previous frame.
    if unsafe { STATE.get_mut() }.editing_custom_equip {
        unsafe { custom::finish_custom_equip_session(base, true) };
        let mut sel = unsafe { config::ensure_squad_cached(base) };
        let prof = unsafe { custom::get_profile(base) };
        sanitize_custom_rasta_slots(&mut sel, &prof, base);
        let st = unsafe { STATE.get_mut() };
        st.editing_custom_equip = false;
        st.sub = Some(RastaSubMenu::new_at(sel, prof, 5));
    }

    let spad = unsafe { get_spad(base) };
    if spad == 0 {
        return original!(ui);
    }

    // Subcase A: Our native multi-level Rasta menu is currently open inside the Item Box panel.
    let sub_active = unsafe { STATE.get_mut() }.sub.is_some();
    if sub_active {
        let saved_pressed = unsafe { read_u32(spad + PAD_UI_PRESSED) };
        let saved_repeat = unsafe { read_u32(spad + PAD_UI_REPEAT) };

        // If MHGU's native system software keyboard (`nn::swkbd`) is open for renaming,
        // poll it and freeze Item Box menu navigation until it finishes.
        if unsafe { STATE.get_mut() }.renaming_custom_rasta {
            let poll = {
                let st = unsafe { STATE.get_mut() };
                if let Some(ref mut sub) = st.sub {
                    unsafe { poll_native_keyboard(base, &mut sub.custom_prof) }
                } else {
                    unsafe { force_close_native_keyboard(base) };
                    KbdPollResult::Cancelled
                }
            };
            match poll {
                KbdPollResult::StillOpen => {}
                KbdPollResult::Confirmed => {
                    let st = unsafe { STATE.get_mut() };
                    st.renaming_custom_rasta = false;
                    if let Some(ref sub) = st.sub {
                        custom::set_cached_profile(sub.custom_prof);
                        unsafe { custom::save_profile(base) };
                        forge::log::prelude::error!(
                            "[legend_rasta] renamed Custom Rasta via native swkbd -> '{}'",
                            sub.custom_prof.name_str()
                        );
                    }
                    unsafe { ui_play_sfx(base, 1) };
                }
                KbdPollResult::Cancelled => {
                    let st = unsafe { STATE.get_mut() };
                    st.renaming_custom_rasta = false;
                    unsafe { ui_play_sfx(base, 2) };
                }
            }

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

        // Keep Custom Rasta's live name/profile synced if edited externally while box is open.
        if !unsafe { STATE.get_mut() }.editing_custom_face {
            if let Some(ref mut sub) = unsafe { STATE.get_mut() }.sub {
                sub.custom_prof = custom::cached_profile();
            }
        }

        let action = {
            let st = unsafe { STATE.get_mut() };
            if let Some(ref mut sub) = st.sub {
                unsafe { update_rasta_submenu(base, sub, saved_pressed, saved_repeat) }
            } else {
                SubAction::CloseToHome
            }
        };
        match action {
            SubAction::StayOpen => {}
            SubAction::OpenNativeKeyboard => {
                let opened = {
                    let st = unsafe { STATE.get_mut() };
                    if let Some(ref sub) = st.sub {
                        unsafe { open_native_keyboard(base, &sub.custom_prof.name) }
                    } else {
                        false
                    }
                };
                if opened {
                    unsafe { STATE.get_mut() }.renaming_custom_rasta = true;
                    unsafe { ui_play_sfx(base, 1) };
                } else {
                    unsafe { ui_play_sfx(base, 3) };
                }
            }
            SubAction::CloseToHome => {
                let st = unsafe { STATE.get_mut() };
                if st.editing_custom_face {
                    unsafe { custom::finish_custom_face_session(base) };
                    st.editing_custom_face = false;
                }
                st.sub = None;
            }
            SubAction::EnterNativeCustomFace => {
                if unsafe { custom::begin_custom_face_session(base) } {
                    let st = unsafe { STATE.get_mut() };
                    st.editing_custom_face = true;
                    if let Some(ref mut sub) = st.sub {
                        sub.custom_prof = custom::cached_profile();
                        sub.page = SubPage::FaceMenu { row: 0, scroll: 0 };
                    }
                    unsafe { ui_play_sfx(base, 1) };
                } else {
                    unsafe { ui_play_sfx(base, 3) };
                }
            }
            SubAction::ExitNativeCustomFace => {
                unsafe { custom::finish_custom_face_session(base) };
                let st = unsafe { STATE.get_mut() };
                st.editing_custom_face = false;
                if let Some(ref mut sub) = st.sub {
                    sub.custom_prof = custom::cached_profile();
                    sub.page = SubPage::Overview;
                    sub.overview_row = 4;
                    sub.overview_scroll = 0;
                }
            }
            SubAction::OpenNativeCustomEquip => {
                if unsafe { custom::begin_custom_equip_session(base) } {
                    let st = unsafe { STATE.get_mut() };
                    st.sub = None;
                    st.editing_custom_equip = true;
                    st.last_drawn_mode = 0;
                    // Launch MHGU's real native Manage Equipment screen (`case 5`, `0x714b20` -> `0x718084`)!
                    let open_equip: unsafe extern "C" fn(u32) =
                        unsafe { core::mem::transmute((base + OFF_ITEMBOX_OPEN_MANAGE_EQUIP) as usize) };
                    unsafe {
                        write_u32(ui + 0x70, 5);
                        write_u32(ui + 0x74, 5);
                        open_equip(ui);
                        write_u32(ui + 0x40, 3);
                        ui_play_sfx(base, 1);
                    }
                    return 0;
                } else {
                    unsafe { ui_play_sfx(base, 3) };
                }
            }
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
            let sel = SquadSelection::from_config(&cfg);
            config::set_cached_squad(sel);
            let prof = unsafe { custom::get_profile(base) };
            opened_sub = Some(RastaSubMenu::new(sel, prof));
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

/// Resolves an SDK extended weapon row returned by `0x143894` (`0-mhgu-sdk`'s `grid::selection`).
///
/// 1. Primary (100% official public ABI): queries `mhgu::EquipmentManagerV1::record(rec)` (`EQM1`),
///    which resolves `rec` directly through `0-mhgu-sdk`'s own `GRID.by_record(rec)` with ZERO
///    private struct offset assumptions, supporting BOTH independent SDK weapons (`class >= 16`:
///    Accel Axe / Magnet Spike / Tonfa) AND extended native SDK weapons (`id >= 256, class 0..=14`).
/// 2. Strict triple-verified fallback (for older `0-mhgu-sdk` builds without `EQM1`): scans
///    `rec + 44..=120` ONLY accepting an exact 8-byte `#[repr(C)] WeaponInstance` triple match
///    (`cand_id == inst.id && cand_eq == inst.equipment && cand_upg == inst.upgrade`) so a stray
///    small integer (like `levels.len() == 1`) can NEVER false-match weapon instance `#1`!
///
/// Returns `Some((eq_id, upgrade, class, via_eqm))`.
unsafe fn resolve_sdk_box_weapon(base: u32, rec: u32) -> Option<(u16, u16, u16, bool)> {
    // Reject `EMPTY` (`[0u32; 11]`) or non-weapon placeholders before inspecting.
    let cat = unsafe { read_u8(rec + 4) } & 31;
    if !(7..=21).contains(&cat) {
        return None;
    }
    // 1. Official `mhgu::EquipmentManagerV1::record(rec)` path.
    if let Some((eq_id, upg, class)) = unsafe { crate::party::resolve_record_sdk_weapon(base, rec) } {
        return Some((eq_id, upg, class, true));
    }
    // 2. Triple-verified `WeaponInstance` fallback.
    let mut off = 44u32;
    while off <= 120 {
        let cand_id = unsafe { read_u32(rec + off) };
        let cand_eq = unsafe { read_u16(rec + off + 4) };
        let cand_upg = unsafe { read_u16(rec + off + 6) };
        if cand_id != 0 && cand_eq >= 256 {
            if let Some(inst) = unsafe { crate::party::weapon_instance(base, cand_id) } {
                if inst.equipment == cand_eq && inst.upgrade == cand_upg {
                    if let Some(kind) =
                        unsafe { crate::party::weapon_kind_for_equipment(base, inst.equipment) }
                    {
                        return Some((inst.equipment, inst.upgrade, kind, false));
                    }
                }
            }
        }
        off += 4;
    }
    None
}

/// 3z. `sEquipBox::isEquipped` (`0x144590`, `lr`-preserving ARM32 naked trampoline):
///     - Outside `Custom Rasta: Equip`: tail-branches straight into `0-mhgu-sdk`'s `equipped`
///       with `r0`, `r1`, AND `lr` 100% bit-for-bit untouched (preserving `0-mhgu-sdk`'s
///       caller-address UI check!).
///     - Inside `Custom Rasta: Equip`: marks `E` ONLY on Custom Rasta's OWN equipped weapon/armor
///       (NEVER on the human player's currently equipped Accel Axe / SDK weapon!), so clicking
///       any Accel Axe or native weapon in the box behaves cleanly for Custom Rasta!
static mut ORIG_IS_EQUIPPED: *const core::ffi::c_void = core::ptr::null();

#[unsafe(naked)]
unsafe extern "C" fn custom_equip_is_equipped(_save: u32, _slot: u32) -> u32 {
    core::arch::naked_asm!(
        "push {{r0, r1, r4, lr}}",
        "bl {dispatch}",
        "cmp r0, #0",
        "blt 1f",
        "add sp, sp, #8",
        "pop {{r4, pc}}",
        "1:",
        "mov r12, r1",
        "pop {{r0, r1, r4, lr}}",
        "bx r12",
        dispatch = sym custom_equip_is_equipped_dispatch,
    );
}

/// Returns `(val as u32) | ((orig_ptr as u64) << 32)`:
/// - `val == -1` (`0xFFFF_FFFF`): pass through to `ORIG_IS_EQUIPPED` with original `lr`.
/// - `val == 0` or `1`: override return value for `Custom Rasta: Equip`.
extern "C" fn custom_equip_is_equipped_dispatch(save: u32, slot: u32) -> u64 {
    let orig = unsafe { ORIG_IS_EQUIPPED as u32 };
    if !custom::is_in_custom_equip_session() {
        return (u32::MAX as u64) | ((orig as u64) << 32);
    }
    let base = forge::mem::text_addr();
    if !unsafe { is_main_thread(base) } || save == 0 {
        return (u32::MAX as u64) | ((orig as u64) << 32);
    }
    let get_sel: unsafe extern "C" fn(u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_EQUIPBOX_GET_SELECTION) as usize) };
    let rec = unsafe { get_sel(save, 0, slot) };
    if rec == 0 {
        return (0u64) | ((orig as u64) << 32);
    }
    let phys_start = save.wrapping_add(28);
    let phys_end = phys_start.wrapping_add(44 * 2000);
    let is_native_physical =
        rec >= phys_start && rec < phys_end && ((rec - phys_start) % 44) == 0;

    let equipped = if !is_native_physical
        && let Some((eq_id, upg, _, _)) = unsafe { resolve_sdk_box_weapon(base, rec) }
    {
        u32::from(custom::session_active_sdk_weapon() == Some((eq_id, upg)))
    } else {
        let cat = unsafe { read_u8(rec + 4) } & 31;
        if cat == 0 {
            0
        } else if (7..=21).contains(&cat) && custom::session_active_sdk_weapon().is_some() {
            // Custom Rasta currently holds an SDK weapon -> never mark a native weapon `E`.
            0
        } else {
            let eq = unsafe { custom::find_local_hunter_cequip(base) };
            if eq == 0 {
                0
            } else {
                let slot_i: u32 = match cat {
                    7..=21 => 0,
                    1..=5 => cat as u32,
                    6 => 6,
                    _ => 99,
                };
                if slot_i < 7 {
                    let cur = eq + CEQUIP_ITEMS_BASE + CEQUIP_ITEM_STRIDE * slot_i;
                    let w1_a = unsafe { read_u32(rec + 4) };
                    let w1_b = unsafe { read_u32(cur + 4) };
                    let w2_a = unsafe { read_u32(rec + 8) };
                    let w2_b = unsafe { read_u32(cur + 8) };
                    let w3_a = unsafe { read_u32(rec + 12) };
                    let w3_b = unsafe { read_u32(cur + 12) };
                    u32::from(w1_a == w1_b && w2_a == w2_b && w3_a == w3_b)
                } else {
                    0
                }
            }
        }
    };
    (equipped as u64) | ((orig as u64) << 32)
}

/// 3a. `sEquipBox::canEquip` (`0x144c04`, chains OUTERMOST before `0-mhgu-sdk`'s `grid::can_equip`):
///     During `Custom Rasta: Equip`, `0-mhgu-sdk` rejects clicking any SDK weapon (Accel Axe /
///     Magnet Spike / Tonfa / extended native weapon) currently equipped on the HUMAN player.
///     Override `can_equip` to return `1` for every valid SDK weapon row (and native weapons) so the
///     user can freely assign ANY weapon to Custom Rasta — including the exact weapon worn by the
///     human player!
#[forge::hook(offset = 0x144c04)]
unsafe fn custom_equip_can_equip(save: u32, slot: u32) -> u32 {
    if !custom::is_in_custom_equip_session() {
        return original!(save, slot);
    }
    let base = forge::mem::text_addr();
    if !unsafe { is_main_thread(base) } || save == 0 {
        return original!(save, slot);
    }
    let get_sel: unsafe extern "C" fn(u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_EQUIPBOX_GET_SELECTION) as usize) };
    let rec = unsafe { get_sel(save, 0, slot) };
    if rec != 0 {
        let phys_start = save.wrapping_add(28);
        let phys_end = phys_start.wrapping_add(44 * 2000);
        let is_native_physical =
            rec >= phys_start && rec < phys_end && ((rec - phys_start) % 44) == 0;
        if !is_native_physical {
            if unsafe { resolve_sdk_box_weapon(base, rec) }.is_some() {
                return 1;
            }
        } else {
            let orig = original!(save, slot);
            if orig != 0 {
                return orig;
            }
            let cat = unsafe { read_u8(rec + 4) } & 31;
            if (7..=21).contains(&cat) {
                return 1;
            }
            return 0;
        }
    }
    original!(save, slot)
}

/// 3b. `sEquipBox::equipItem` (`0x144768`, chains OUTERMOST before `0-mhgu-sdk`'s `equip_native`):
///     During `Custom Rasta: Equip`:
///     - Native weapons/armor/talismans are equipped directly onto `sPlayer + 124` using their
///       true physical save index `(rec - phys_start) / 44` WITHOUT calling `0-mhgu-sdk`'s
///       `equip_native`, keeping the human player's SDK weapon & Hunter Arts 100% untouched.
///     - SDK extended weapons (ANY Accel Axe `w18`, Magnet Spike `w16`, Tonfa `w17`, or extended
///       native weapon `id >= 256`) are decoded via `mhgu::EquipmentManagerV1::record` (`EQM1`)
///       (with strict triple-verified `WPN9` fallback), bound directly onto `CustomRastaProfile`
///       WITHOUT calling `inventory::select(Some(id))` (ZERO leakage onto the human player!),
///       and return `1` (success) matching `0-mhgu-sdk`'s `equip_native`.
#[forge::hook(offset = 0x144768)]
unsafe fn custom_equip_box_item(save: u32, index: u32, refresh: u32) -> u32 {
    if !custom::is_in_custom_equip_session() {
        return original!(save, index, refresh);
    }
    let base = forge::mem::text_addr();
    if !unsafe { is_main_thread(base) } || save == 0 {
        return 0;
    }

    // Resolve `index` through `0x143894` (`grid::selection` if 0-mhgu-sdk virtual grid is active).
    // Native physical items lie inside `save + 28 .. save + 28 + 44 * 2000`; SDK extended weapons
    // point to 0-mhgu-sdk's `Row.record`.
    let get_sel: unsafe extern "C" fn(u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_EQUIPBOX_GET_SELECTION) as usize) };
    let rec = unsafe { get_sel(save, 0, index) };
    if rec == 0 {
        return 0;
    }
    let phys_start = save.wrapping_add(28);
    let phys_end = phys_start.wrapping_add(44 * 2000);
    let is_native_physical =
        rec >= phys_start && rec < phys_end && ((rec - phys_start) % 44) == 0;

    let eq = unsafe { custom::find_local_hunter_cequip(base) };
    if eq == 0 {
        return 0;
    }

    if !is_native_physical {
        // SDK extended weapon (Accel Axe / Magnet Spike / Tonfa / extended native `id >= 256`):
        if let Some((eq_id, upgrade, kind, via_eqm)) = unsafe { resolve_sdk_box_weapon(base, rec) } {
            let jewels = unsafe {
                [
                    read_u16(rec + 10),
                    read_u16(rec + 12),
                    read_u16(rec + 14),
                ]
            };
            let carrier_wt: u8 = match kind {
                16 => 2,  // Magnet Spike -> Hammer carrier
                17 => 11, // Tonfa -> Dual Blades carrier
                18 => 0,  // Accel Axe -> Great Sword carrier
                c if c <= 14 => c as u8,
                _ => 0,
            };
            custom::on_session_sdk_weapon_selected(
                eq_id,
                upgrade,
                jewels,
                kind,
                carrier_wt,
            );
            // Install a clean matching carrier record in `eq` slot 0 so armor class
            // compatibility stays valid for the rest of the Manage Equipment session.
            unsafe {
                let item_init: unsafe extern "C" fn(u32) =
                    core::mem::transmute((base + OFF_EQUIP_ITEM_INIT) as usize);
                let item_copy: unsafe extern "C" fn(u32, u32) -> u32 =
                    core::mem::transmute((base + OFF_EQUIP_ITEM_COPY) as usize);
                let set_box_idx: unsafe extern "C" fn(u32, u32, u32) =
                    core::mem::transmute((base + OFF_EQUIP_SET_BOX_IDX) as usize);
                let cequip_init: unsafe extern "C" fn(u32, u32) -> u32 =
                    core::mem::transmute((base + OFF_CEQUIP_INIT) as usize);
                let cequip_recalc: unsafe extern "C" fn(u32) -> u32 =
                    core::mem::transmute((base + OFF_CEQUIP_RECALC) as usize);
                let mut clean = [0u32; 11];
                item_init(clean.as_mut_ptr() as u32);
                write_u8(eq + CEQUIP_WEAPON_TYPE, carrier_wt);
                let w_rec = eq + CEQUIP_ITEMS_BASE;
                let _ = item_copy(w_rec, clean.as_ptr() as u32);
                item_init(w_rec);
                write_u16(w_rec + 4, ((carrier_wt as u16) + 7) & 0x1f);
                write_u16(w_rec + 6, 1);
                set_box_idx(eq + 4, 0, 0xffff);
                let _ = cequip_init(eq, 1);
                let _ = cequip_recalc(eq);
                custom::sync_hub_room_cequip(base, eq);
                ui_play_sfx(base, 1);
            }
            forge::log::prelude::error!(
                "[legend_rasta] Custom Rasta picked SDK weapon in box (via_eqm={}): slot={} eq_id={} upg={} kind={} carrier_wt={} jewels={:?}",
                via_eqm,
                index,
                eq_id,
                upgrade,
                kind,
                carrier_wt,
                jewels
            );
            return 1;
        }
        let cand44 = unsafe { read_u32(rec + 44) };
        let cat_reserve = unsafe { read_u8(rec + 4) } & 31;
        if !(1..=21).contains(&cat_reserve) {
            forge::log::prelude::error!(
                "[legend_rasta] Custom Rasta failed to resolve SDK box row: index={} rec={:#x} cand44={} cat={}",
                index,
                rec,
                cand44,
                cat_reserve
            );
            unsafe { ui_play_sfx(base, 3) };
            return 0;
        }
        // Native weapon/armor/talisman stored in `0-mhgu-sdk`'s Expanded Box (`reserve` Row.record):
        // falls through to the native equip path below using the virtual `index`.
    }

    let cat = unsafe { read_u8(rec + 4) } & 31;
    let eq_id = unsafe { read_u16(rec + 6) };
    if cat == 0 {
        return 0;
    }
    if (7..=21).contains(&cat) {
        custom::on_session_native_weapon_selected();
    } else {
        custom::on_session_armor_or_talisman_selected();
    }

    // CRITICAL FIX (v2.4): Pass the virtual `index` (NOT `(rec - phys_start) / 44`!) to
    // `OFF_CEQUIP_EQUIP_FROM_BOX` (`0x26eaa8`). Inside `0x26eaa8` at `0x26eb00`, GU calls
    // `0x143894(save, 0, box_idx)` which is hooked by `0-mhgu-sdk`'s `grid::selection` virtual
    // box mapper! Previously passing `phys_idx` caused `0x143894` to remap `phys_idx` a SECOND
    // time through the virtual grid, equipping whatever completely random item happened to sit at
    // virtual slot `phys_idx`! Passing `index` resolves through `grid::selection` exactly once
    // (working cleanly for both physical slots 0..1999 AND Expanded Box reserve items).
    unsafe {
        if refresh == 1 {
            let prep: unsafe extern "C" fn(u32, u32) =
                core::mem::transmute((base + OFF_CEQUIP_PREP_EQUIP) as usize);
            prep(eq, 1);
        }
        let equip_from_box: unsafe extern "C" fn(u32, u32, u32) =
            core::mem::transmute((base + OFF_CEQUIP_EQUIP_FROM_BOX) as usize);
        let cequip_init: unsafe extern "C" fn(u32, u32) -> u32 =
            core::mem::transmute((base + OFF_CEQUIP_INIT) as usize);
        let cequip_recalc: unsafe extern "C" fn(u32) -> u32 =
            core::mem::transmute((base + OFF_CEQUIP_RECALC) as usize);
        equip_from_box(eq, index & 0xffff, 1);
        let _ = cequip_init(eq, 1);
        let _ = cequip_recalc(eq);
        custom::sync_hub_room_cequip(base, eq);
    }
    forge::log::prelude::error!(
        "[legend_rasta] Custom Rasta picked native item in box: index={} cat={} id={} physical={}",
        index,
        cat,
        eq_id,
        is_native_physical
    );
    1
}

/// 4. `sEquipBox::applySet` (`0x146560`, chains OUTERMOST before `0-mhgu-sdk`'s `sets::apply_set`):
///    Blocks `My Sets` (`装备组合`) during `Custom Rasta: Equip` so applying a set can NEVER
///    move jewels off the human player's physical armor or mutate the human player's SDK weapon/style.
#[forge::hook(offset = 0x146560)]
unsafe fn custom_equip_apply_set(save: u32, slot: u32) -> u32 {
    if custom::is_in_custom_equip_session() {
        let base = forge::mem::text_addr();
        if unsafe { is_main_thread(base) } {
            unsafe { ui_play_sfx(base, 3) };
            return 0;
        }
    }
    original!(save, slot)
}

/// 5. `sNetwork::markEquipDirty` (`0x22e474`):
///    Suppresses Gathering Hub / LDN room equipment sync while the human player's `sPlayer + 124`
///    is temporarily holding Custom Rasta preview data (`Face Sculpting` or `Custom Rasta: Equip`),
///    so Custom Rasta's temporary gear is NEVER written into the Hub room buffer!
#[forge::hook(offset = 0x22e474)]
unsafe fn custom_net_mark_equip_dirty(snet: u32) {
    if custom::is_player_backed_up() {
        return;
    }
    original!(snet);
}

pub fn install(base: u32) {
    // Detect whether `0-mhgu-sdk` already hooked `0x713db8` BEFORE installing our chained hook.
    let prologue = unsafe { read_u32(base + 0x713db8) };
    let sdk_active = prologue != VANILLA_ITEM_BOX_PROLOGUE;
    SDK_HOOKED_BOX.store(sdk_active, Ordering::Relaxed);

    forge::install_hook!(base, item_box_update);
    forge::install_hook!(base, item_box_draw_home);
    unsafe {
        forge::sys::hook::forge_hook_create(
            (base + OFF_EQUIPBOX_IS_EQUIPPED) as *const _,
            custom_equip_is_equipped as *const _,
            &raw mut ORIG_IS_EQUIPPED,
        );
    }
    forge::install_hook!(base, custom_equip_can_equip);
    forge::install_hook!(base, custom_equip_box_item);
    forge::install_hook!(base, custom_equip_apply_set);
    forge::install_hook!(base, custom_net_mark_equip_dirty);

    forge::log::prelude::error!(
        "[legend_rasta] Item Box native 2-level menu installed ('传奇赖狩人', coexist_with_sdk={})",
        sdk_active
    );
}
