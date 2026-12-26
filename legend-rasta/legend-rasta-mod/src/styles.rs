//! Hunting Style registry (Native 6 Styles + 0-mhgu-sdk Frontier Extreme & Hagyoku Styles)
//! and verified MHGU Switch 1.4 Hunter Arts catalog (IDs 1..=190).
//!
//! Every Hunter Art ID below was extracted directly from MHGU 1.4 `resident_chS.arc` /
//! `resident_eng.arc` (`hunterArtsData`) and cross-checked against `0x277848` (`(art - 11) / 12`).

#![allow(dead_code)]

/// Selectable Hunting Style override for any Legend Rasta or Custom Rasta slot.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
#[repr(u8)]
pub enum StyleChoice {
    /// Keep the preset's / custom loadout's default style (required for independent extended
    /// weapons such as Tonfa w17, Magnet Spike w16, and Accel Axe w18).
    Auto = 0,
    /// Native MHGU Guild Style (0) — 2 Hunter Arts
    Guild = 1,
    /// Native MHGU Striker Style (1) — 3 Hunter Arts, aggressive art-building cadence
    Striker = 2,
    /// Native MHGU Aerial Style (2) — 1 Hunter Art, frequent Aerial Vault + mid-air strikes
    Aerial = 3,
    /// Native MHGU Adept Style (3) — 1 Hunter Art, timed Adept Evade / Guard + counter follow-ups
    Adept = 4,
    /// Native MHGU Valor Style (4) — 1 Hunter Art, Valor Sheathe cancels + Valor State bursts
    Valor = 5,
    /// Native MHGU Alchemy Style (5) — 3 SP Hunter Arts + team support rhythm
    Alchemy = 6,
    /// `1-frontier-weapons` Frontier Extreme Style (SDK Style IDs 10..=15 for GS/DB/LS/SA/SnS/GL)
    Extreme = 7,
    /// `霸玉风格` Hagyoku Style (SDK Style IDs 50033..=50036 for Lance/HBG/CB/Bow)
    Hagyoku = 8,
}

impl StyleChoice {
    pub const ALL: [StyleChoice; 9] = [
        StyleChoice::Auto,
        StyleChoice::Guild,
        StyleChoice::Striker,
        StyleChoice::Aerial,
        StyleChoice::Adept,
        StyleChoice::Valor,
        StyleChoice::Alchemy,
        StyleChoice::Extreme,
        StyleChoice::Hagyoku,
    ];

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => StyleChoice::Guild,
            2 => StyleChoice::Striker,
            3 => StyleChoice::Aerial,
            4 => StyleChoice::Adept,
            5 => StyleChoice::Valor,
            6 => StyleChoice::Alchemy,
            7 => StyleChoice::Extreme,
            8 => StyleChoice::Hagyoku,
            _ => StyleChoice::Auto,
        }
    }

    pub const fn key_str(self) -> &'static str {
        match self {
            StyleChoice::Auto => "auto",
            StyleChoice::Guild => "guild",
            StyleChoice::Striker => "striker",
            StyleChoice::Aerial => "aerial",
            StyleChoice::Adept => "adept",
            StyleChoice::Valor => "valor",
            StyleChoice::Alchemy => "alchemy",
            StyleChoice::Extreme => "extreme",
            StyleChoice::Hagyoku => "hagyoku",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        let b = s.as_bytes();
        if eq_ci(b, b"auto") || eq_ci(b, b"default") {
            Some(StyleChoice::Auto)
        } else if eq_ci(b, b"guild") || eq_ci(b, b"0") {
            Some(StyleChoice::Guild)
        } else if eq_ci(b, b"striker") || eq_ci(b, b"1") {
            Some(StyleChoice::Striker)
        } else if eq_ci(b, b"aerial") || eq_ci(b, b"2") {
            Some(StyleChoice::Aerial)
        } else if eq_ci(b, b"adept") || eq_ci(b, b"bushido") || eq_ci(b, b"3") {
            Some(StyleChoice::Adept)
        } else if eq_ci(b, b"valor") || eq_ci(b, b"brave") || eq_ci(b, b"4") {
            Some(StyleChoice::Valor)
        } else if eq_ci(b, b"alchemy") || eq_ci(b, b"5") {
            Some(StyleChoice::Alchemy)
        } else if eq_ci(b, b"extreme") || eq_ci(b, b"kyoku") {
            Some(StyleChoice::Extreme)
        } else if eq_ci(b, b"hagyoku") || eq_ci(b, b"bayu") {
            Some(StyleChoice::Hagyoku)
        } else {
            None
        }
    }

    pub const fn short_label(self) -> &'static str {
        if crate::LANG_EN {
            match self {
                StyleChoice::Auto => "Default",
                StyleChoice::Guild => "Guild",
                StyleChoice::Striker => "Striker",
                StyleChoice::Aerial => "Aerial",
                StyleChoice::Adept => "Adept",
                StyleChoice::Valor => "Valor",
                StyleChoice::Alchemy => "Alchemy",
                StyleChoice::Extreme => "Extreme",
                StyleChoice::Hagyoku => "Hagyoku",
            }
        } else {
            match self {
                StyleChoice::Auto => "默认",
                StyleChoice::Guild => "公会",
                StyleChoice::Striker => "强袭",
                StyleChoice::Aerial => "空战",
                StyleChoice::Adept => "武士道",
                StyleChoice::Valor => "勇气",
                StyleChoice::Alchemy => "炼金",
                StyleChoice::Extreme => "极之型",
                StyleChoice::Hagyoku => "霸玉",
            }
        }
    }

    pub const fn full_label(self) -> &'static str {
        if crate::LANG_EN {
            match self {
                StyleChoice::Auto => "Default (Auto)",
                StyleChoice::Guild => "Guild Style (2 Arts)",
                StyleChoice::Striker => "Striker Style (3 Arts)",
                StyleChoice::Aerial => "Aerial Style (1 Art)",
                StyleChoice::Adept => "Adept Style (1 Art)",
                StyleChoice::Valor => "Valor Style (1 Art)",
                StyleChoice::Alchemy => "Alchemy Style (3 SP)",
                StyleChoice::Extreme => "Extreme Style (SDK)",
                StyleChoice::Hagyoku => "Hagyoku Style (SDK)",
            }
        } else {
            match self {
                StyleChoice::Auto => "默认风格",
                StyleChoice::Guild => "公会风格 (2狩技)",
                StyleChoice::Striker => "强袭风格 (3狩技)",
                StyleChoice::Aerial => "空战风格 (1狩技)",
                StyleChoice::Adept => "武士道风格 (1狩技)",
                StyleChoice::Valor => "勇气风格 (1狩技)",
                StyleChoice::Alchemy => "炼金风格 (3SP狩技)",
                StyleChoice::Extreme => "极之型 (边境SDK)",
                StyleChoice::Hagyoku => "霸玉风格 (霸玉SDK)",
            }
        }
    }

    /// Returns the registered `1-frontier-weapons` Extreme Style ID for native `weapon_type`, if any.
    /// Verified directly against `super-wzk/mhgu-mods/plugins/*-extreme/src/lib.rs`.
    pub const fn extreme_style_id(weapon_type: u8) -> Option<u16> {
        match weapon_type {
            0 => Some(10),  // Great Sword Extreme
            11 => Some(11), // Dual Blades Extreme
            7 => Some(12),  // Long Sword Extreme
            8 => Some(13),  // Switch Axe Extreme
            1 => Some(14),  // Sword & Shield Extreme
            9 => Some(15),  // Gunlance Extreme
            _ => None,
        }
    }

    /// Returns the registered `霸玉风格` Hagyoku Style ID for native `weapon_type`, if any.
    /// Verified directly from `hagyoku_{lance,hbg,cb,bow}.nro` `Style` descriptors.
    pub const fn hagyoku_style_id(weapon_type: u8) -> Option<u16> {
        match weapon_type {
            3 => Some(50033),  // Hagyoku Lance
            4 => Some(50034),  // Hagyoku Heavy Bowgun
            14 => Some(50035), // Hagyoku Charge Blade
            10 => Some(50036), // Hagyoku Bow
            _ => None,
        }
    }

    /// Returns whether `self` is valid for a hunter with native `weapon_type` and independent
    /// extended weapon flag (`is_independent_ext`, true for Tonfa / Magnet Spike / Accel Axe).
    pub const fn is_compatible(self, weapon_type: u8, is_independent_ext: bool) -> bool {
        if is_independent_ext {
            return matches!(self, StyleChoice::Auto);
        }
        match self {
            StyleChoice::Auto
            | StyleChoice::Guild
            | StyleChoice::Striker
            | StyleChoice::Aerial
            | StyleChoice::Adept
            | StyleChoice::Valor
            | StyleChoice::Alchemy => true,
            StyleChoice::Extreme => Self::extreme_style_id(weapon_type).is_some(),
            StyleChoice::Hagyoku => Self::hagyoku_style_id(weapon_type).is_some(),
        }
    }

    pub fn next_compatible(self, weapon_type: u8, is_independent_ext: bool) -> Self {
        let mut idx = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        for _ in 0..Self::ALL.len() {
            idx = (idx + 1) % Self::ALL.len();
            let cand = Self::ALL[idx];
            if cand.is_compatible(weapon_type, is_independent_ext) {
                return cand;
            }
        }
        StyleChoice::Auto
    }

    pub fn prev_compatible(self, weapon_type: u8, is_independent_ext: bool) -> Self {
        let mut idx = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        for _ in 0..Self::ALL.len() {
            idx = (idx + Self::ALL.len() - 1) % Self::ALL.len();
            let cand = Self::ALL[idx];
            if cand.is_compatible(weapon_type, is_independent_ext) {
                return cand;
            }
        }
        StyleChoice::Auto
    }

    /// Resolves `(native_style_u8, ext_style_id_u16)` for a concrete weapon.
    pub const fn resolve(
        self,
        weapon_type: u8,
        default_native_style: u8,
        default_ext_style: u16,
        is_independent_ext: bool,
    ) -> (u8, u16) {
        if is_independent_ext {
            return (default_native_style, default_ext_style);
        }
        match self {
            StyleChoice::Auto => (default_native_style, default_ext_style),
            StyleChoice::Guild => (0, 0),
            StyleChoice::Striker => (1, 0),
            StyleChoice::Aerial => (2, 0),
            StyleChoice::Adept => (3, 0),
            StyleChoice::Valor => (4, 0),
            StyleChoice::Alchemy => (5, 0),
            StyleChoice::Extreme => match Self::extreme_style_id(weapon_type) {
                Some(id) => (0, id),
                None => (default_native_style, 0),
            },
            StyleChoice::Hagyoku => match Self::hagyoku_style_id(weapon_type) {
                Some(id) => (0, id),
                None => (default_native_style, 0),
            },
        }
    }

    /// Effective concrete style (resolving `Auto` via native style & ext_style_id).
    pub const fn effective(self, native_style: u8, ext_style_id: u16) -> Self {
        if !matches!(self, StyleChoice::Auto) {
            return self;
        }
        if ext_style_id >= 10 && ext_style_id <= 15 {
            StyleChoice::Extreme
        } else if ext_style_id >= 50033 && ext_style_id <= 50036 {
            StyleChoice::Hagyoku
        } else {
            match native_style {
                1 => StyleChoice::Striker,
                2 => StyleChoice::Aerial,
                3 => StyleChoice::Adept,
                4 => StyleChoice::Valor,
                5 => StyleChoice::Alchemy,
                _ => StyleChoice::Guild,
            }
        }
    }

    /// Number of Hunter Art slots supported by this resolved style (verified against GU `0x1628430`
    /// and SDK `Style.art_slots`).
    pub const fn art_slot_count(self, is_independent_ext: bool) -> usize {
        if is_independent_ext {
            return 3;
        }
        match self {
            StyleChoice::Guild | StyleChoice::Auto => 2,
            StyleChoice::Striker | StyleChoice::Alchemy | StyleChoice::Extreme => 3,
            StyleChoice::Aerial | StyleChoice::Adept | StyleChoice::Valor => 1,
            StyleChoice::Hagyoku => 2,
        }
    }
}

/// Curated optimal Lv3 Hunter Arts & SP mask for `(weapon_type, effective_style, is_independent_ext)`.
/// All IDs verified against MHGU 1.4 `hunterArtsData` (`1..=190`) and `0x277848`.
pub const fn default_hunter_arts(
    weapon_type: u8,
    effective_style: StyleChoice,
    is_independent_ext: bool,
) -> ([u16; 3], u8) {
    let cap = effective_style.art_slot_count(is_independent_ext);
    let base_arts: [u16; 3] = if is_independent_ext {
        // Independent extended weapons (Tonfa / Magnet Spike / Accel Axe) use universal arts.
        [2, 7, 5] // 绝对闪避【临战】, 狂龙之躯, 猎手的绿洲
    } else {
        match weapon_type {
            0 => [16, 19, 2],   // GS: 兽魂附身【雄狮】Ⅲ, 震怒龙怨斩Ⅲ, 绝对闪避【临战】
            1 => [34, 31, 28],  // SnS: 混沌刃药Ⅲ, 升龙击Ⅲ, 回旋斩Ⅲ
            2 => [46, 37, 2],   // Hammer: 冲击浪潮Ⅲ, 流星回旋Ⅲ, 绝对闪避【临战】
            3 => [55, 52, 2],   // Lance: 格挡蓄能Ⅲ, 螺旋推进Ⅲ, 绝对闪避【临战】
            4 => [67, 64, 2],   // HBG: 火药装填Ⅲ, 加速浴Ⅲ, 绝对闪避【临战】
            6 => [88, 85, 2],   // LBG: 全弹装填Ⅲ, 间歇爆炸Ⅲ, 绝对闪避【临战】
            7 => [97, 103, 100],// LS: 樱花气刃斩Ⅲ, 镜花构Ⅲ, 练气解放圆月斩Ⅲ
            8 => [112, 115, 109], // SA: 剑鬼形态Ⅲ, 能量累积Ⅲ, 变形斜斩Ⅲ
            9 => [127, 124, 121], // GL: 龙之气息Ⅲ, 爆风突进Ⅲ, 霸山龙击炮Ⅲ
            10 => [136, 133, 2],// Bow: 疾时雨Ⅲ, 渡鸦三飞Ⅲ, 绝对闪避【临战】
            11 => [151, 154, 145], // DB: 兽魂附身【饿狼】Ⅲ, 螺旋斩Ⅲ, 血风陀螺Ⅲ
            12 => [157, 160, 5],// HH: 光乐团之魂Ⅲ, 音波震荡Ⅲ, 猎手的绿洲
            13 => [169, 175, 172], // IG: 精华猎人Ⅲ, 飞翔虫斩破Ⅲ, 斗虫缠身Ⅲ
            14 => [190, 181, 184], // CB: 盾锯Ⅲ, 聚能光刃Ⅲ, 突破限制Ⅲ
            _ => [2, 7, 5],
        }
    };

    // For 1-slot styles (Aerial/Adept/Valor), pick the highest-impact single signature art!
    let mut out = [0u16; 3];
    if cap >= 1 {
        out[0] = base_arts[0];
    }
    if cap >= 2 {
        out[1] = base_arts[1];
    }
    if cap >= 3 {
        out[2] = base_arts[2];
    }

    // Alchemy marks all 3 slots SP (team-wide SP buffs!); other styles keep slot 0 normal or SP
    // only when explicitly requested.
    let sp_mask = if matches!(effective_style, StyleChoice::Alchemy) {
        0b111
    } else {
        0
    };
    (out, sp_mask)
}

/// Checks whether Hunter Art `art_id` is allowed on `(weapon_type, is_independent_ext)` per GU `0x277848`.
pub const fn is_art_valid_for_weapon(art_id: u16, weapon_type: u8, is_independent_ext: bool) -> bool {
    if art_id == 0 || art_id > 190 {
        return false;
    }
    if art_id <= 10 {
        return true; // Universal Hunter Arts (1..=10)
    }
    if is_independent_ext {
        return false;
    }
    let owner_wt = ((art_id - 11) / 12) as u8;
    owner_wt == weapon_type && owner_wt != 5
}

/// Returns the list of curated selectable Hunter Art IDs for ImGui dropdowns:
/// `0 (Auto/None)` + up to 4 weapon Lv3 arts + 8 combat universal arts.
pub fn selectable_arts_for_weapon(
    weapon_type: u8,
    is_independent_ext: bool,
    out: &mut [u16; 16],
) -> usize {
    let mut n = 0usize;
    out[n] = 0; // Auto / None
    n += 1;
    if !is_independent_ext && weapon_type <= 14 && weapon_type != 5 {
        let base = 11u16 + (weapon_type as u16) * 12;
        for k in 0..4u16 {
            out[n] = base + k * 3 + 2; // Lv III of each weapon art
            n += 1;
        }
    }
    const UNIVERSAL_PICKS: [u16; 8] = [2, 1, 7, 5, 3, 8, 9, 10];
    for &u in &UNIVERSAL_PICKS {
        if n < out.len() {
            out[n] = u;
            n += 1;
        }
    }
    n
}

/// Returns the localized display name for any MHGU Hunter Art ID (`0..=190`).
pub const fn hunter_art_name(art_id: u16) -> &'static str {
    if crate::LANG_EN {
        match art_id {
            0 => "Auto / Default",
            1 => "Absolute Evasion",
            2 => "Absolute Readiness",
            3 => "Heal Gain",
            4 => "Escape Runner",
            5 => "Hunter's Oasis",
            6 => "Mass Combiner",
            7 => "Frenzy Fever",
            8 => "Castle Walls",
            9 => "Fortress Walls",
            10 => "Arisen Phoenix",
            11..=13 => "Ground Slash III",
            14..=16 => "Lion's Maw III",
            17..=19 => "Brimstone Slash III",
            20..=22 => "Moonbreaker III",
            23..=25 => "Sword Dance III",
            26..=28 => "Round Force III",
            29..=31 => "Shoryugeki III",
            32..=34 => "Chaos Oil III",
            35..=37 => "Spinning Meteor III",
            38..=40 => "Provoke III",
            41..=43 => "Typhoon Trigger III",
            44..=46 => "Impact Press III",
            47..=49 => "Shield Assault III",
            50..=52 => "Corkscrew Jab III",
            53..=55 => "Enraged Guard III",
            56..=58 => "Healing Shield III",
            59..=61 => "Super Nova III",
            62..=64 => "Guns Blazing III",
            65..=67 => "Gunpowder Infusion III",
            68..=70 => "Void Piercer III",
            83..=85 => "Bullet Geyser III",
            86..=88 => "Full House III",
            89..=91 => "Rapid Fire Rain III",
            92..=94 => "Charge Shot III",
            95..=97 => "Sakura Slash III",
            98..=100 => "Unhinged Spirit III",
            101..=103 => "Critical Juncture III",
            104..=106 => "Devouring Demon III",
            107..=109 => "Trance Slash III",
            110..=112 => "Demon Riot III",
            113..=115 => "Energy Charge III",
            116..=118 => "Tempest Axe III",
            119..=121 => "Dragon Blast III",
            122..=124 => "Blast Dash III",
            125..=127 => "Dragon Breath III",
            128..=130 => "AA Flare III",
            131..=133 => "Triple Volley III",
            134..=136 => "Haste Rain III",
            137..=139 => "Blade Wire III",
            140..=142 => "Tactical Retreat III",
            143..=145 => "Blood Wind III",
            146..=148 => "Aerial Slam III",
            149..=151 => "Wolf's Maw III",
            152..=154 => "Spiral Slice III",
            155..=157 => "Euphony III",
            158..=160 => "Sonic Smash III",
            161..=163 => "Harmonize III",
            164..=166 => "Invigoration III",
            167..=169 => "Extract Hunter III",
            170..=172 => "Swarm III",
            173..=175 => "Bug Blow III",
            176..=178 => "Bug Majeure III",
            179..=181 => "Energy Blade III",
            182..=184 => "Limit Breaker III",
            185..=187 => "Healing Phial III",
            188..=190 => "Ripper Shield III",
            _ => "Unknown Art",
        }
    } else {
        match art_id {
            0 => "自动(推荐)",
            1 => "绝对闪避",
            2 => "绝对闪避【临战】",
            3 => "治愈增益",
            4 => "逃跑者",
            5 => "猎手的绿洲",
            6 => "完美调和",
            7 => "狂龙之躯",
            8 => "钢铁之躯",
            9 => "金刚之躯",
            10 => "不死鸟之气息",
            11..=13 => "拖刀斩Ⅲ",
            14..=16 => "兽魂附身【雄狮】Ⅲ",
            17..=19 => "震怒龙怨斩Ⅲ",
            20..=22 => "碎月斩Ⅲ",
            23..=25 => "剑舞Ⅲ",
            26..=28 => "回旋斩Ⅲ",
            29..=31 => "升龙击Ⅲ",
            32..=34 => "混沌刃药Ⅲ",
            35..=37 => "流星回旋Ⅲ",
            38..=40 => "强势挑衅Ⅲ",
            41..=43 => "台风预警Ⅲ",
            44..=46 => "冲击浪潮Ⅲ",
            47..=49 => "强袭盾冲Ⅲ",
            50..=52 => "螺旋推进Ⅲ",
            53..=55 => "格挡蓄能Ⅲ",
            56..=58 => "治愈盾Ⅲ",
            59..=61 => "超新星Ⅲ",
            62..=64 => "加速浴Ⅲ",
            65..=67 => "火药装填Ⅲ",
            68..=70 => "射突型裂孔弹Ⅲ",
            83..=85 => "间歇爆炸Ⅲ",
            86..=88 => "全弹装填Ⅲ",
            89..=91 => "速射天堂Ⅲ",
            92..=94 => "蓄力射击Ⅲ",
            95..=97 => "樱花气刃斩Ⅲ",
            98..=100 => "练气解放圆月斩Ⅲ",
            101..=103 => "镜花构Ⅲ",
            104..=106 => "妖刀罗刹Ⅲ",
            107..=109 => "变形斜斩Ⅲ",
            110..=112 => "剑鬼形态Ⅲ",
            113..=115 => "能量累积Ⅲ",
            116..=118 => "暴风狂斧Ⅲ",
            119..=121 => "霸山龙击炮Ⅲ",
            122..=124 => "爆风突进Ⅲ",
            125..=127 => "龙之气息Ⅲ",
            128..=130 => "对空炮火Ⅲ",
            131..=133 => "渡鸦三飞Ⅲ",
            134..=136 => "疾时雨Ⅲ",
            137..=139 => "钢缆箭刃Ⅲ",
            140..=142 => "躲避射法Ⅲ",
            143..=145 => "血风陀螺Ⅲ",
            146..=148 => "翔天破空断Ⅲ",
            149..=151 => "兽魂附身【饿狼】Ⅲ",
            152..=154 => "螺旋斩Ⅲ",
            155..=157 => "光乐团之魂Ⅲ",
            158..=160 => "音波震荡Ⅲ",
            161..=163 => "余音绕梁Ⅲ",
            164..=166 => "灵活演奏Ⅲ",
            167..=169 => "精华猎人Ⅲ",
            170..=172 => "斗虫缠身Ⅲ",
            173..=175 => "飞翔虫斩破Ⅲ",
            176..=178 => "猎虫觉醒Ⅲ",
            179..=181 => "聚能光刃Ⅲ",
            182..=184 => "突破限制Ⅲ",
            185..=187 => "治愈瓶Ⅲ",
            188..=190 => "盾锯Ⅲ",
            _ => "未知狩技",
        }
    }
}

pub const fn weapon_type_name(wt: u8) -> &'static str {
    if crate::LANG_EN {
        match wt {
            0 => "Great Sword",
            1 => "Sword & Shield",
            2 => "Hammer",
            3 => "Lance",
            4 => "Heavy Bowgun",
            6 => "Light Bowgun",
            7 => "Long Sword",
            8 => "Switch Axe",
            9 => "Gunlance",
            10 => "Bow",
            11 => "Dual Blades",
            12 => "Hunting Horn",
            13 => "Insect Glaive",
            14 => "Charge Blade",
            _ => "Weapon",
        }
    } else {
        match wt {
            0 => "大剑",
            1 => "片手剑",
            2 => "大锤",
            3 => "长枪",
            4 => "重弩",
            6 => "轻弩",
            7 => "太刀",
            8 => "斩击斧",
            9 => "铳枪",
            10 => "弓",
            11 => "双剑",
            12 => "狩猎笛",
            13 => "操虫棍",
            14 => "盾斧",
            _ => "武器",
        }
    }
}

fn eq_ci(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for i in 0..a.len() {
        let ca = if a[i].is_ascii_uppercase() { a[i] + 32 } else { a[i] };
        let cb = if b[i].is_ascii_uppercase() { b[i] + 32 } else { b[i] };
        if ca != cb {
            return false;
        }
    }
    true
}
