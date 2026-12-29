//! Forge ImGui plugin panel (`#[forge::imgui_render]`) for Legend Rasta v2.0:
//! - Squad, Hunting Style (Native 6 + Extreme + Hagyoku) & Hunter Arts I-III / SP editor
//! - Unrestricted Custom Legend Rasta Studio: live UTF-8 hunter naming, unrestricted gender /
//!   face / hairstyle / features / innerwear / voice / eye color sliders, full 24-bit RGB color
//!   pickers (skin / hair / makeup / clothing + 5-piece armor pigments), Live 3D Preview toggle
//!   on your character in Village/House/Hub, and optional SDK extended weapon selector.
//! - Equipment selection uses MHGU's real native Item Box "Manage Equipment" (`管理装备`) screen
//!   directly via `Item Box -> Legend Rasta -> Custom Rasta: Equip >`.

use core::ffi::CStr;
use core::sync::atomic::Ordering;

use forge::imgui::{self, Id};
use forge::sys::imgui::{
    ImGuiColorEditFlags, ImGuiComboFlags, ImGuiInputTextFlags, ImGuiSelectableFlags,
    ImGuiSliderFlags, ImGuiTreeNodeFlags, ImVec2,
};

use crate::config::{self, MAX_RASTA_SLOTS, SlotChoice, SquadSelection};
use crate::custom::{self, CustomRastaProfile};
use crate::styles::{
    StyleChoice, default_hunter_arts, hunter_art_name, selectable_arts_for_weapon,
    weapon_type_name,
};

struct CStrBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> CStrBuf<N> {
    fn new() -> Self {
        Self {
            buf: [0u8; N],
            len: 0,
        }
    }

    fn push_bytes(&mut self, bytes: &[u8]) {
        let avail = N.saturating_sub(self.len + 1);
        let n = core::cmp::min(bytes.len(), avail);
        self.buf[self.len..self.len + n].copy_from_slice(&bytes[..n]);
        self.len += n;
        self.buf[self.len] = 0;
    }

    fn push_str(&mut self, s: &str) {
        self.push_bytes(s.as_bytes());
    }

    fn push_u32(&mut self, mut v: u32) {
        let mut tmp = [0u8; 12];
        let mut n = 0usize;
        if v == 0 {
            self.push_bytes(b"0");
            return;
        }
        while v > 0 && n < tmp.len() {
            tmp[n] = b'0' + (v % 10) as u8;
            v /= 10;
            n += 1;
        }
        while n > 0 {
            n -= 1;
            self.push_bytes(&[tmp[n]]);
        }
    }

    fn as_cstr(&self) -> &CStr {
        CStr::from_bytes_until_nul(&self.buf).unwrap_or(c"")
    }
}

#[inline]
fn rgba_u32_to_rgb_f32(c: u32) -> [f32; 3] {
    let r = (c & 0xFF) as f32 / 255.0;
    let g = ((c >> 8) & 0xFF) as f32 / 255.0;
    let b = ((c >> 16) & 0xFF) as f32 / 255.0;
    [r, g, b]
}

#[inline]
fn rgb_f32_to_rgba_u32(rgb: [f32; 3]) -> u32 {
    let r = ((rgb[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u32) & 0xFF;
    let g = ((rgb[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u32) & 0xFF;
    let b = ((rgb[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u32) & 0xFF;
    0xFF00_0000 | (b << 16) | (g << 8) | r
}

fn is_duplicate(squad: &SquadSelection, slot_idx: usize, cand: SlotChoice) -> bool {
    cand != SlotChoice::Off
        && cand != SlotChoice::CustomIni
        && (0..MAX_RASTA_SLOTS).any(|s| s != slot_idx && squad.choices[s] == cand)
}

pub fn render() {
    let root_label = if crate::LANG_EN {
        c"Legend Rasta v2.6"
    } else {
        c"传奇赖狩人 v2.6"
    };
    if !imgui::tree_node_ex(root_label, ImGuiTreeNodeFlags::Framed) {
        return;
    }

    let mut squad = config::cached_squad();
    let mut prof = custom::cached_profile();
    let mut squad_dirty = false;
    let mut prof_dirty = false;
    let mut visual_dirty = false;

    render_squad_section(&mut squad, &prof, &mut squad_dirty);
    imgui::separator();
    render_custom_rasta_section(&mut prof, &mut prof_dirty, &mut visual_dirty);

    if prof_dirty {
        // Keep Custom Rasta squad slots compatible if weapon/ext_weapon_id changed in ImGui.
        let wt = prof.weapon_type;
        let is_indep = prof.is_independent_ext();
        for s in 0..MAX_RASTA_SLOTS {
            if squad.choices[s] == SlotChoice::CustomRasta {
                if !squad.styles[s].is_compatible(wt, is_indep) {
                    squad.styles[s] = StyleChoice::Auto;
                    squad_dirty = true;
                }
                for a in 0..3usize {
                    let aid = squad.arts[s][a];
                    if aid != 0
                        && !crate::styles::is_art_valid_for_weapon(aid, wt, is_indep)
                    {
                        squad.arts[s][a] = 0;
                        squad_dirty = true;
                    }
                }
            }
        }
        custom::set_cached_profile(prof);
        custom::REQ_SAVE_PROFILE.store(true, Ordering::Release);
        if visual_dirty {
            custom::REQ_REFRESH_PREVIEW.store(true, Ordering::Release);
        }
    }
    if squad_dirty {
        squad.sync_count();
        config::set_cached_squad(squad);
        config::REQ_SAVE_SQUAD.store(true, Ordering::Release);
    }

    imgui::tree_pop();
}

fn render_squad_section(
    squad: &mut SquadSelection,
    prof: &CustomRastaProfile,
    dirty: &mut bool,
) {
    let hdr = if crate::LANG_EN {
        c"Squad, Styles & Hunter Arts"
    } else {
        c"编队、狩猎风格与狩技配置"
    };
    if !imgui::collapsing_header(hdr, ImGuiTreeNodeFlags::DefaultOpen) {
        return;
    }

    let power_lbl = if crate::LANG_EN {
        c"Power Tier"
    } else {
        c"强度档位"
    };
    let mut power_preview = CStrBuf::<96>::new();
    power_preview.push_str(squad.power_tier.imgui_label());
    imgui::set_next_item_width(340.0);
    if imgui::begin_combo(power_lbl, power_preview.as_cstr(), ImGuiComboFlags::None) {
        for &tier in &crate::config::PowerTier::ALL {
            let mut opt = CStrBuf::<96>::new();
            opt.push_str(tier.imgui_label());
            if imgui::selectable(
                opt.as_cstr(),
                squad.power_tier == tier,
                ImGuiSelectableFlags::None,
                ImVec2::new(0.0, 0.0),
            ) {
                squad.power_tier = tier;
                *dirty = true;
            }
        }
        imgui::end_combo();
    }

    let aggro_lbl = if crate::LANG_EN {
        c"Allow Rastas to Draw Monster Aggro"
    } else {
        c"允许赖狩人吸引怪物仇恨"
    };
    if imgui::checkbox(aggro_lbl, &mut squad.draw_aggro) {
        crate::set_live_draw_aggro(squad.draw_aggro);
        *dirty = true;
    }
    imgui::same_line(0.0, 12.0);
    let bench_lbl = if crate::LANG_EN {
        c"Bench All"
    } else {
        c"一键全部休战"
    };
    if imgui::small_button(bench_lbl) {
        squad.choices = [SlotChoice::Off; MAX_RASTA_SLOTS];
        *dirty = true;
    }

    let mut arts_buf = [0u16; 16];

    for slot_idx in 0..MAX_RASTA_SLOTS {
        imgui::push_id(Id::Int(100 + slot_idx as u32));
        imgui::separator();

        let mut slot_hdr = CStrBuf::<48>::new();
        if crate::LANG_EN {
            slot_hdr.push_str("Slot ");
            slot_hdr.push_u32((slot_idx + 1) as u32);
        } else {
            slot_hdr.push_u32((slot_idx + 1) as u32);
            slot_hdr.push_str("号位");
        }
        let mut preview = CStrBuf::<64>::new();
        let cur_choice = squad.choices[slot_idx];
        if cur_choice == SlotChoice::CustomRasta {
            preview.push_str(prof.name_str());
            preview.push_str(" - ");
            preview.push_str(weapon_type_name(prof.weapon_type));
        } else {
            preview.push_str(cur_choice.picker_label());
        }

        imgui::set_next_item_width(240.0);
        if imgui::begin_combo(slot_hdr.as_cstr(), preview.as_cstr(), ImGuiComboFlags::None) {
            for &cand in &SlotChoice::PICKER_ORDER {
                let dup = is_duplicate(squad, slot_idx, cand);
                let mut item_lbl = CStrBuf::<72>::new();
                if cand == SlotChoice::CustomRasta {
                    item_lbl.push_str(prof.name_str());
                    item_lbl.push_str(" - ");
                    item_lbl.push_str(weapon_type_name(prof.weapon_type));
                } else {
                    item_lbl.push_str(cand.picker_label());
                }
                if dup {
                    item_lbl.push_str(if crate::LANG_EN { " [In Squad]" } else { " (已在队中)" });
                }
                let selected = cur_choice == cand;
                if imgui::selectable(
                    item_lbl.as_cstr(),
                    selected,
                    ImGuiSelectableFlags::None,
                    ImVec2::new(0.0, 0.0),
                ) && !dup
                {
                    if squad.choices[slot_idx] != cand {
                        squad.choices[slot_idx] = cand;
                        squad.styles[slot_idx] = StyleChoice::Auto;
                        squad.arts[slot_idx] = [0; 3];
                        squad.sp_masks[slot_idx] = 0;
                        *dirty = true;
                    }
                }
            }
            imgui::end_combo();
        }

        let active_choice = squad.choices[slot_idx];
        if active_choice != SlotChoice::Off {
            let (wt, is_indep) = active_choice.weapon_profile(prof);

            let cur_style = if squad.styles[slot_idx].is_compatible(wt, is_indep) {
                squad.styles[slot_idx]
            } else {
                StyleChoice::Auto
            };
            let style_lbl = if crate::LANG_EN { c"Style" } else { c"风格" };
            let mut style_prev = CStrBuf::<48>::new();
            if is_indep {
                style_prev.push_str(if crate::LANG_EN {
                    "Exclusive Weapon Style"
                } else {
                    "扩展武器专属风格"
                });
            } else {
                style_prev.push_str(cur_style.full_label());
            }

            imgui::same_line(0.0, 8.0);
            imgui::set_next_item_width(185.0);
            if imgui::begin_combo(style_lbl, style_prev.as_cstr(), ImGuiComboFlags::None) {
                for &st in &StyleChoice::ALL {
                    if !st.is_compatible(wt, is_indep) {
                        continue;
                    }
                    let mut st_lbl = CStrBuf::<48>::new();
                    st_lbl.push_str(st.full_label());
                    if imgui::selectable(
                        st_lbl.as_cstr(),
                        cur_style == st,
                        ImGuiSelectableFlags::None,
                        ImVec2::new(0.0, 0.0),
                    ) {
                        squad.styles[slot_idx] = st;
                        *dirty = true;
                    }
                }
                imgui::end_combo();
            }

            let (def_nat, def_ext) = if active_choice == SlotChoice::CustomRasta {
                StyleChoice::from_u8(prof.style_choice).resolve(wt, 0, 0, is_indep)
            } else if let Some(p) = crate::presets::preset_by_name(active_choice.key_str()) {
                (p.style, p.ext_style_id)
            } else {
                (0, 0)
            };
            let (nat_s, ext_s) = cur_style.resolve(wt, def_nat, def_ext, is_indep);
            let eff_style = cur_style.effective(nat_s, ext_s);
            let art_slots = eff_style.art_slot_count(is_indep);
            let (auto_arts, auto_sp) = default_hunter_arts(wt, eff_style, is_indep);

            if art_slots > 0 {
                let arts_node = if crate::LANG_EN {
                    c"Hunter Arts & SP"
                } else {
                    c"狩技与SP配置"
                };
                if imgui::tree_node(arts_node) {
                    let count = selectable_arts_for_weapon(wt, is_indep, &mut arts_buf);
                    for a_idx in 0..art_slots {
                        imgui::push_id(Id::Int(a_idx as u32));
                        let mut a_lbl = CStrBuf::<24>::new();
                        if crate::LANG_EN {
                            a_lbl.push_str("Art ");
                            a_lbl.push_u32((a_idx + 1) as u32);
                        } else {
                            a_lbl.push_str("狩技 ");
                            a_lbl.push_u32((a_idx + 1) as u32);
                        }

                        let cur_id = squad.arts[slot_idx][a_idx];
                        let mut prev_art = CStrBuf::<64>::new();
                        if cur_id == 0 {
                            prev_art.push_str(if crate::LANG_EN { "Auto: " } else { "自动: " });
                            prev_art.push_str(hunter_art_name(auto_arts[a_idx]));
                        } else {
                            prev_art.push_str(hunter_art_name(cur_id));
                        }

                        imgui::set_next_item_width(220.0);
                        if imgui::begin_combo(
                            a_lbl.as_cstr(),
                            prev_art.as_cstr(),
                            ImGuiComboFlags::None,
                        ) {
                            let mut auto_lbl = CStrBuf::<64>::new();
                            auto_lbl.push_str(if crate::LANG_EN {
                                "Auto (Recommended): "
                            } else {
                                "自动推荐: "
                            });
                            auto_lbl.push_str(hunter_art_name(auto_arts[a_idx]));
                            if imgui::selectable(
                                auto_lbl.as_cstr(),
                                cur_id == 0,
                                ImGuiSelectableFlags::None,
                                ImVec2::new(0.0, 0.0),
                            ) {
                                squad.arts[slot_idx][a_idx] = 0;
                                *dirty = true;
                            }
                            for &aid in &arts_buf[..count] {
                                let mut opt = CStrBuf::<64>::new();
                                opt.push_str(hunter_art_name(aid));
                                if imgui::selectable(
                                    opt.as_cstr(),
                                    cur_id == aid,
                                    ImGuiSelectableFlags::None,
                                    ImVec2::new(0.0, 0.0),
                                ) {
                                    squad.arts[slot_idx][a_idx] = aid;
                                    *dirty = true;
                                }
                            }
                            imgui::end_combo();
                        }

                        imgui::same_line(0.0, 8.0);
                        let eff_sp = if squad.sp_masks[slot_idx] != 0 {
                            squad.sp_masks[slot_idx]
                        } else {
                            auto_sp
                        };
                        let mut sp_on = (eff_sp & (1u8 << a_idx)) != 0;
                        if imgui::checkbox(c"SP", &mut sp_on) {
                            let mut next_mask = eff_sp;
                            if sp_on {
                                next_mask |= 1u8 << a_idx;
                            } else {
                                next_mask &= !(1u8 << a_idx);
                            }
                            squad.sp_masks[slot_idx] = next_mask;
                            *dirty = true;
                        }
                        imgui::pop_id();
                    }
                    imgui::tree_pop();
                }
            }
        }

        imgui::pop_id();
    }
}

fn render_custom_rasta_section(
    prof: &mut CustomRastaProfile,
    dirty: &mut bool,
    visual_dirty: &mut bool,
) {
    let hdr = if crate::LANG_EN {
        c"Custom Rasta Studio (Free Sculpting / Name / Gear)"
    } else {
        c"自定义赖狩人工作室 (自由捏脸 / 命名 / 配装)"
    };
    if !imgui::collapsing_header(hdr, ImGuiTreeNodeFlags::DefaultOpen) {
        return;
    }

    // 1. Live UTF-8 Hunter Name editor
    let name_lbl = if crate::LANG_EN {
        c"Hunter Name"
    } else {
        c"赖狩人名称"
    };
    imgui::set_next_item_width(220.0);
    if imgui::input_text(name_lbl, &mut prof.name, ImGuiInputTextFlags::None) {
        prof.name[31] = 0;
        *dirty = true;
    }

    // 2. Live 3D Preview Toggle (Village/House/Hub)
    let mut preview_on = custom::LIVE_PREVIEW_WANTED.load(Ordering::Acquire);
    let prev_lbl = if crate::LANG_EN {
        c"Live 3D Preview on My Hunter (Village/House/Hub)"
    } else {
        c"在当前角色上实时 3D 预览捏脸与配装 (村/家/集会所)"
    };
    if imgui::checkbox(prev_lbl, &mut preview_on) {
        custom::LIVE_PREVIEW_WANTED.store(preview_on, Ordering::Release);
        custom::REQ_REFRESH_PREVIEW.store(true, Ordering::Release);
    }

    // 3. Equipment Info & Native Equip Box Guide
    imgui::separator_text(if crate::LANG_EN {
        c"Equipment (via Native Item Box)"
    } else {
        c"自定义配装 (原生更换装备界面)"
    });
    let mut info = CStrBuf::<96>::new();
    if prof.has_equip_snapshot != 0 {
        info.push_str(if crate::LANG_EN {
            "Equipped Weapon: "
        } else {
            "当前已配装武器："
        });
        info.push_str(weapon_type_name(prof.weapon_type));
        if prof.ext_weapon_id != 0 {
            info.push_str(" [EXT #");
            info.push_u32(prof.ext_weapon_id as u32);
            info.push_str("]");
        }
    } else {
        info.push_str(if crate::LANG_EN {
            "Not equipped yet: Open Item Box -> Legend Rasta -> Custom Rasta: Equip"
        } else {
            "尚未配装：请在道具箱 -> 传奇赖狩人 -> 自定义赖狩人：选装备 中选择"
        });
    }
    imgui::text_wrapped(info.as_cstr());

    // Optional SDK extended weapon quick override
    let ext_lbl = if crate::LANG_EN {
        c"SDK Extended Weapon"
    } else {
        c"扩展武器覆盖(可选)"
    };
    let ext_prev = match prof.ext_weapon_id {
        22013 => if crate::LANG_EN { c"Tonfa (22013)" } else { c"穿龙棍 (22013)" },
        22014 => if crate::LANG_EN { c"Magnet Spike (22014)" } else { c"磁斩锤 (22014)" },
        22015 => if crate::LANG_EN { c"Accel Axe (22015)" } else { c"爆速斧 (22015)" },
        _ => if crate::LANG_EN { c"None (Use Equipped Box Weapon)" } else { c"无 (使用装备箱选定武器)" },
    };
    imgui::set_next_item_width(220.0);
    if imgui::begin_combo(ext_lbl, ext_prev, ImGuiComboFlags::None) {
        let choices: [(u16, u8, &CStr); 4] = [
            (
                0,
                prof.weapon_type,
                if crate::LANG_EN {
                    c"None (Use Equipped Box Weapon)"
                } else {
                    c"无 (使用装备箱选定武器)"
                },
            ),
            (
                22013,
                11,
                if crate::LANG_EN { c"Tonfa (22013)" } else { c"穿龙棍 (22013)" },
            ),
            (
                22014,
                2,
                if crate::LANG_EN { c"Magnet Spike (22014)" } else { c"磁斩锤 (22014)" },
            ),
            (
                22015,
                0,
                if crate::LANG_EN { c"Accel Axe (22015)" } else { c"爆速斧 (22015)" },
            ),
        ];
        for &(id, wt, lbl) in &choices {
            if imgui::selectable(
                lbl,
                prof.ext_weapon_id == id,
                ImGuiSelectableFlags::None,
                ImVec2::new(0.0, 0.0),
            ) {
                prof.ext_weapon_id = id;
                if id != 0 {
                    prof.weapon_type = wt;
                }
                *dirty = true;
            }
        }
        imgui::end_combo();
    }

    // 4. Unrestricted Face, Body, Colors & Armor Pigments
    imgui::separator_text(if crate::LANG_EN {
        c"Unrestricted Face & Appearance Sculptor"
    } else {
        c"无限制自由捏脸与配色"
    });

    let male_lbl = if crate::LANG_EN { c"Male" } else { c"男性" };
    let female_lbl = if crate::LANG_EN { c"Female" } else { c"女性" };
    if imgui::radio_button(male_lbl, prof.gender == 0) {
        prof.gender = 0;
        *dirty = true;
        *visual_dirty = true;
    }
    imgui::same_line(0.0, 12.0);
    if imgui::radio_button(female_lbl, prof.gender == 1) {
        prof.gender = 1;
        *dirty = true;
        *visual_dirty = true;
    }

    // Exact MHGU Character Creation (`uUIPlayerCreate`) order & 1-based display ranges:
    let mut face_1 = (prof.face.min(17) + 1) as i32;
    let mut eye_1 = (prof.eye_color.min(9) + 1) as i32;
    let mut feat_1 = (prof.features.min(14) + 1) as i32;
    let mut voice_1 = (prof.voice.min(19) + 1) as i32;
    let mut hair_1 = (prof.hair.min(29) + 1) as i32;
    let mut inner_1 = (prof.innerwear.min(6) + 1) as i32;

    imgui::set_next_item_width(190.0);
    if imgui::slider_int(
        if crate::LANG_EN { c"Face (1~18)" } else { c"脸型 (1~18)" },
        &mut face_1,
        1,
        18,
        ImGuiSliderFlags::AlwaysClamp,
    ) {
        prof.face = (face_1 - 1) as u8;
        *dirty = true;
        *visual_dirty = true;
    }

    {
        let mut rgb = rgba_u32_to_rgb_f32(prof.char_colors[0]);
        imgui::set_next_item_width(190.0);
        if imgui::color_edit3(
            if crate::LANG_EN { c"Skin Color RGB" } else { c"肤色 RGB" },
            &mut rgb,
            ImGuiColorEditFlags::None,
        ) {
            prof.char_colors[0] = rgb_f32_to_rgba_u32(rgb);
            *dirty = true;
            *visual_dirty = true;
        }
    }

    imgui::set_next_item_width(190.0);
    if imgui::slider_int(
        if crate::LANG_EN { c"Eye Color (1~10)" } else { c"眼睛颜色 (1~10)" },
        &mut eye_1,
        1,
        10,
        ImGuiSliderFlags::AlwaysClamp,
    ) {
        prof.eye_color = (eye_1 - 1) as u8;
        *dirty = true;
        *visual_dirty = true;
    }

    imgui::set_next_item_width(190.0);
    if imgui::slider_int(
        if crate::LANG_EN { c"Features (1~15, 15=None)" } else { c"面部特征 (1~15, 15=无)" },
        &mut feat_1,
        1,
        15,
        ImGuiSliderFlags::AlwaysClamp,
    ) {
        prof.features = (feat_1 - 1) as u8;
        *dirty = true;
        *visual_dirty = true;
    }

    {
        let mut rgb = rgba_u32_to_rgb_f32(prof.char_colors[2]);
        imgui::set_next_item_width(190.0);
        if imgui::color_edit3(
            if crate::LANG_EN { c"Features Color RGB" } else { c"特征颜色 RGB" },
            &mut rgb,
            ImGuiColorEditFlags::None,
        ) {
            prof.char_colors[2] = rgb_f32_to_rgba_u32(rgb);
            *dirty = true;
            *visual_dirty = true;
        }
    }

    imgui::set_next_item_width(140.0);
    if imgui::slider_int(
        if crate::LANG_EN { c"Voice (1~20)" } else { c"声音 (1~20)" },
        &mut voice_1,
        1,
        20,
        ImGuiSliderFlags::AlwaysClamp,
    ) {
        prof.voice = (voice_1 - 1) as u8;
        *dirty = true;
        custom::REQ_VOICE_PREVIEW.store(true, Ordering::Release);
    }
    imgui::same_line(0.0, 6.0);
    if imgui::button(
        if crate::LANG_EN { c"Test" } else { c"试听" },
        ImVec2::new(0.0, 0.0),
    ) {
        custom::REQ_VOICE_PREVIEW.store(true, Ordering::Release);
    }

    imgui::set_next_item_width(190.0);
    if imgui::slider_int(
        if crate::LANG_EN { c"Hairstyle (1~30)" } else { c"发型 (1~30)" },
        &mut hair_1,
        1,
        30,
        ImGuiSliderFlags::AlwaysClamp,
    ) {
        prof.hair = (hair_1 - 1) as u8;
        *dirty = true;
        *visual_dirty = true;
    }

    {
        let mut rgb = rgba_u32_to_rgb_f32(prof.char_colors[1]);
        imgui::set_next_item_width(190.0);
        if imgui::color_edit3(
            if crate::LANG_EN { c"Hair Color RGB" } else { c"发色 RGB" },
            &mut rgb,
            ImGuiColorEditFlags::None,
        ) {
            prof.char_colors[1] = rgb_f32_to_rgba_u32(rgb);
            *dirty = true;
            *visual_dirty = true;
        }
    }

    imgui::set_next_item_width(190.0);
    if imgui::slider_int(
        if crate::LANG_EN { c"Innerwear (1~7)" } else { c"内衣款式 (1~7)" },
        &mut inner_1,
        1,
        7,
        ImGuiSliderFlags::AlwaysClamp,
    ) {
        prof.innerwear = (inner_1 - 1) as u8;
        *dirty = true;
        *visual_dirty = true;
    }

    {
        let mut rgb = rgba_u32_to_rgb_f32(prof.char_colors[3]);
        imgui::set_next_item_width(190.0);
        if imgui::color_edit3(
            if crate::LANG_EN { c"Innerwear Color RGB" } else { c"内衣颜色 RGB" },
            &mut rgb,
            ImGuiColorEditFlags::None,
        ) {
            prof.char_colors[3] = rgb_f32_to_rgba_u32(rgb);
            *dirty = true;
            *visual_dirty = true;
        }
    }

    // 5-Piece Unrestricted Armor Pigment RGB Editor
    let pig_node = if crate::LANG_EN {
        c"Armor Pigments (Unrestricted RGB)"
    } else {
        c"防具五部位自由染色 (全RGB)"
    };
    if imgui::tree_node(pig_node) {
        let pig_labels: [&CStr; 5] = if crate::LANG_EN {
            [c"Chest Pigment", c"Arms Pigment", c"Waist Pigment", c"Legs Pigment", c"Head Pigment"]
        } else {
            [c"身体染色", c"腕部染色", c"腰部染色", c"腿部染色", c"头部染色"]
        };
        for i in 0..5usize {
            let mut rgb = rgba_u32_to_rgb_f32(prof.armor_pigments[i]);
            imgui::set_next_item_width(190.0);
            if imgui::color_edit3(pig_labels[i], &mut rgb, ImGuiColorEditFlags::None) {
                prof.armor_pigments[i] = rgb_f32_to_rgba_u32(rgb);
                *dirty = true;
                *visual_dirty = true;
            }
        }
        imgui::tree_pop();
    }
}
