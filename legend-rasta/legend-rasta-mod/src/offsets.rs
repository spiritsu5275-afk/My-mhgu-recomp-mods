//! Verified MHGU 1.4 Switch `main` NSO offsets, ABI helpers, and pure `no_std` math.
//!
//! Every address here was cross-checked directly against `data/exefs/main` (ARMv7 NSO0)
//! and verified to have zero hook overlap with `0-mhgu-sdk` and existing plugins.
#![allow(dead_code)]

// ============================================================================
// Singletons & Static Tables (relative to `forge::mem::text_addr()`)
// ============================================================================

pub const OFF_ENEMY_MGR_PTR: u32 = 0x1851fe0;
pub const OFF_NET_MGR_PTR: u32 = 0x18843f0;
pub const OFF_OTOMO_MGR_PTR: u32 = 0x1885468;
pub const OFF_PLAYER_MGR_PTR: u32 = 0x1885b58;
pub const OFF_UPLAYER_QUEST_DTI: u32 = 0x1886bb8;
pub const OFF_QUEST_MGR_PTR: u32 = 0x188ad90;
pub const OFF_PAD_MGR_PTR: u32 = 0x188c670;
pub const OFF_SETTINGS_PTR: u32 = 0x1897f78;
pub const OFF_MAIN_THREAD_PTR: u32 = 0x18a61c8;
pub const OFF_RARCHIVE_DTI: u32 = 0x2124df0;
pub const OFF_RESOURCE_MGR_PTR: u32 = 0x2126a64;

// ============================================================================
// Verified Native Function Offsets (pure integer ARMv7 ABI)
// ============================================================================

pub const OFF_SCAMERA_SET_TARGET: u32 = 0x001891c; // (scamera, actor) -> void
pub const OFF_UQUEST_CAMERA_UPDATE: u32 = 0x0021a90; // (uQuestCamera*) -> u32
pub const OFF_UQUEST_CAMERA_VTABLE: u32 = 0x1730d0c; // uQuestCamera vtable
pub const OFF_EQUIP_ITEM_INIT: u32 = 0x00daba4; // (item_ptr)
pub const OFF_EQUIP_ITEM_COPY: u32 = 0x00dadf0; // (dest_item, src_item) -> u32 (hooked by 0-mhgu-sdk records::replace_part)
pub const OFF_EQUIP_SET_BOX_IDX: u32 = 0x00e1018; // (cEquip+4, slot_idx, box_idx)
pub const OFF_HUNTER_HIT: u32 = 0x0178b00; // (mgr, hit_raw, hunter, point, from, to) -> u32
pub const OFF_NET_GET_PROC: u32 = 0x0227b3c; // (sNetwork, proc_id) -> ptr
pub const OFF_GET_OTOMO_SLOT: u32 = 0x0258ffc; // (sOtomo, slot) -> otomo actor
pub const OFF_CEQUIP_CTOR: u32 = 0x026e354; // (cEquip)
pub const OFF_CEQUIP_INIT: u32 = 0x026e580; // (cEquip, mode)
pub const OFF_CEQUIP_COPY: u32 = 0x026e600; // (dest, src)
pub const OFF_CEQUIP_IS_INCOMPATIBLE: u32 = 0x026ec84; // (cEquip, cEquipItem) -> u32 (1 = incompatible class/gender -> stripped by 0x26e964)
pub const OFF_CEQUIP_SET_COLOR: u32 = 0x026f5b0; // (cEquip, slot_0_to_8, *const u32 rgba)
pub const OFF_CEQUIP_RECALC: u32 = 0x026fc24; // (cEquip)
pub const OFF_CEQUIP_SET_VALID: u32 = 0x026fde8; // (cEquip, bool)
pub const OFF_GET_PLAYER_ACTIVE: u32 = 0x0274ce4; // (sPlayer, slot) -> actor (HUD active check)
pub const OFF_SPAWN_PLAYER: u32 = 0x0275a68; // (sPlayer, slot, mode, cEquip) -> actor
pub const OFF_GET_LOCAL_PLAYER: u32 = 0x0276278; // (sPlayer) -> actor
pub const OFF_DESTROY_PLAYER: u32 = 0x0276700; // (sPlayer, slot)
pub const OFF_GET_PLAYER: u32 = 0x0276748; // (sPlayer, slot) -> actor
pub const OFF_GET_CAM_YAW: u32 = 0x027f4fc; // (actor) -> u16 yaw
pub const OFF_GET_POUCH_ITEM_COUNT: u32 = 0x028802c; // (actor, item_id, flag) -> u32
pub const OFF_REQUEST_LOAD_PART_MODEL: u32 = 0x02899fc; // (actor, part_slot, model_id) -> u32
pub const OFF_LOAD_QUEST_RESOURCES: u32 = 0x029a498; // (actor) -> void (vtable +0x148)
pub const OFF_LOAD_CMD_TABLES: u32 = 0x029b514; // (actor) -> void (vtable +0x154)
pub const OFF_MODIFY_HEALTH: u32 = 0x02a451c; // (actor, delta_i32, flags_u32) -> u32
pub const OFF_CHANGE_ACTION: u32 = 0x02ab670; // (actor, group, slot, flags) -> u32
pub const OFF_FINISH_WEAPON_STATE: u32 = 0x02b6e5c; // (actor) -> void (returns to ground idle)
pub const OFF_UPLAYER_ACT_MOVE: u32 = 0x02e5810; // (actor) -> u32 (sheathed walk/jog/sprint/stop)
pub const OFF_SET_CMD_TABLE: u32 = 0x02e9b7c; // (actor, cmd_id, flags) -> void
pub const OFF_UPDATE_SELECTED_BULLET: u32 = 0x02fec70; // (actor) -> void (syncs bowgun bullet/clip)
pub const OFF_NET_GET_MY_SLOT: u32 = 0x03f8398; // (sNetwork) -> slot u32
pub const OFF_RESOURCE_RELEASE: u32 = 0x0887660; // (rResource)
pub const OFF_GET_CURRENT_THREAD: u32 = 0x13effd4; // () -> thread ptr

// nn::fs imports
pub const OFF_FS_GET_FILE_SIZE: u32 = 0x13f043c; // (&mut i64, handle) -> rc
pub const OFF_FS_READ_FILE: u32 = 0x13f0448; // (&mut usize, handle, i64, *mut u8, usize) -> rc
pub const OFF_FS_WRITE_FILE: u32 = 0x13f0454; // (handle, i64, *const u8, usize, &u32) -> rc
pub const OFF_FS_CLOSE_FILE: u32 = 0x13f046c; // (handle)
pub const OFF_FS_CREATE_FILE: u32 = 0x13f04a8; // (*const u8, i64) -> rc
pub const OFF_FS_OPEN_FILE: u32 = 0x13f04b4; // (&mut u32, *const u8, i32) -> rc
pub const OFF_FS_SET_FILE_SIZE: u32 = 0x13f04c0; // (handle, i64) -> rc
pub const OFF_FS_COMMIT_SAVEDATA: u32 = 0x13f0db4; // (*const u8) -> rc

// Item Box & Resident Information Dialog UI functions (verified against GU 1.4 & 0-mhgu-sdk)
pub const OFF_UI_PLAY_SFX: u32 = 0x054f260; // (bank=0, sfx_id)
pub const OFF_UI_COLOR_PICK: u32 = 0x0550354; // (available, selected, 0, 0) -> color
pub const OFF_UI_SET_COLOR: u32 = 0x056e6fc; // (panel, widget, part, color)
pub const OFF_UI_SET_TEXT: u32 = 0x056e808; // (panel, group, part, cstr)
pub const OFF_UI_SET_LABEL: u32 = 0x056ea08; // (panel, widget, part, cstr)
pub const OFF_UI_SET_MSG: u32 = 0x056fc58; // (panel, widget, part, group, bank, msg_id)
pub const OFF_UI_HOME_INIT: u32 = 0x05c2034; // (panel)
pub const OFF_UI_HOME_SET_ROWS: u32 = 0x05c5500; // (panel, rows)
pub const OFF_UI_HOME_POS_CURSOR: u32 = 0x05c56e8; // (panel)
pub const OFF_UI_INFO_CLOSE: u32 = 0x064c600; // (info_panel)
pub const OFF_UI_GET_CHILD: u32 = 0x065cb3c; // (owner, idx) -> panel
pub const OFF_UI_INFO_PANEL: u32 = 0x065efd0; // () -> info_panel
pub const OFF_UI_INFO_OPEN: u32 = 0x065f190; // (mode, cstr, 0, 0, 0) -> ok
pub const OFF_GET_PRIMARY_R_BTN: u32 = 0x065f93c; // () -> u32 (BTN_R or BTN_ZR per Control Type)

// Quest Party HUD (left-side HP bars + overhead head names) verified against GU 1.4
pub const OFF_HUD_HEADNAME_RESET: u32 = 0x0614008; // (headname_widget)
pub const OFF_HUD_GAUGE_PREP: u32 = 0x0633be8; // ()
pub const OFF_HUD_GAUGE_SET_TARGET: u32 = 0x0633d08; // (gauge, slot_idx, kind)
pub const OFF_HUD_GAUGE_SET_ROW: u32 = 0x0633d14; // (gauge, row_idx)
pub const OFF_HUD_GAUGE_INIT: u32 = 0x0633d1c; // (gauge)
pub const OFF_HUD_GAUGE_HIDE: u32 = 0x06342e4; // (gauge)
pub const OFF_HUD_GET_PARTY_LIST: u32 = 0x0666908; // () -> party_list*

// Static UI tables for cUIOItemBox home menu
pub const OFF_UI_HOME_WIDGETS: u32 = 0x16328f0; // [u32; 9]
pub const OFF_UI_HOME_MSG_IDS: u32 = 0x1632974; // [u8; 9]

// sPad UI button offsets & masks (verified against 0x713ef8, 0x714010, 0x162d0c0)
pub const PAD_UI_PRESSED: u32 = 0x6bfc; // u32
pub const PAD_UI_REPEAT: u32 = 0x6c34; // u32

pub const UI_BTN_UP: u32 = 0x0010;
pub const UI_BTN_RIGHT: u32 = 0x0020;
pub const UI_BTN_DOWN: u32 = 0x0040;
pub const UI_BTN_LEFT: u32 = 0x0080;
pub const UI_BTN_A: u32 = 0x2000;
pub const UI_BTN_B: u32 = 0x4000;

// ============================================================================
// Struct Field Offsets
// ============================================================================

// sPlayer
pub const SPLAYER_PLAYERS_ARR: u32 = 0x1c; // [u32; 4]
pub const SPLAYER_QUEST_EQUIP_ARR: u32 = 0x5dc; // [cEquip; 4], stride 1376
pub const CEQUIP_STRIDE: u32 = 1376;

// cEquip (1376 bytes)
pub const CEQUIP_ITEMS_BASE: u32 = 24; // 7 slots, stride 44
pub const CEQUIP_ITEM_STRIDE: u32 = 44;
pub const CEQUIP_FINAL_ATTACK: u32 = 0x33e; // i16 (cEquip+4 + 0x33a, written by 0xe4568)
pub const CEQUIP_WEAPON_TYPE: u32 = 0x4d4; // u8
pub const CEQUIP_VOICE: u32 = 0x4d5; // u8 (verified at 0x1663e4)
pub const CEQUIP_EYE_COLOR: u32 = 0x4d6; // u8 (verified at 0x1663ec)
pub const CEQUIP_FACE: u32 = 0x4d7; // u8 (innerwear / base slot, verified at 0x26f398)
pub const CEQUIP_GENDER: u32 = 0x4d8; // u8 (0=Male, 1=Female)
pub const CEQUIP_STYLE: u32 = 0x4d9; // u8 (0=Guild..5=Alchemy)
pub const CEQUIP_MAKEUP: u32 = 0x4da; // u8 (part_slot 5 model id, verified at 0x2765e0)
pub const CEQUIP_CLOTHING: u32 = 0x4db; // u8 (part_slot 6 model id, verified at 0x2765e4)
pub const CEQUIP_HAIR: u32 = 0x4dc; // u8 (features/makeup id, verified at 0x26f380)
pub const CEQUIP_VALID_FLAGS: u32 = 0x504; // u16 (bit 3 = valid)
pub const CEQUIP_ACTOR_BACKREF: u32 = 1292; // u32 (0x50c)
pub const CEQUIP_HUNTER_NAME: u32 = 0x514; // [u8; 32], Hunter name (left HUD & overhead nameplate)
pub const CEQUIP_PROWLER_NAME: u32 = 0x534; // [u8; 32], Prowler name (null-terminated at +0x553)

// uPlayerQuest (uFestaChar + uPlayerBase)
pub const PL_INIT_STATE: u32 = 0x04; // u8 (0=needs 0x29b7d4 init, 1=initialized)
pub const PL_DELTA_FRAMES: u32 = 0x1c; // f32 (30Hz delta)
pub const PL_POS_X: u32 = 0x40; // f32
pub const PL_POS_Y: u32 = 0x44; // f32
pub const PL_POS_Z: u32 = 0x48; // f32
pub const PL_MODEL_YAW: u32 = 0xfec; // u16
pub const PL_PREV_POS_X: u32 = 0x1000; // f32 (4096, sweep origin used by GU 0x2E8B04)
pub const PL_PREV_POS_Y: u32 = 0x1004; // f32
pub const PL_PREV_POS_Z: u32 = 0x1008; // f32
pub const PL_VEL_X: u32 = 0x1010; // f32 (4112)
pub const PL_VEL_Y: u32 = 0x1014; // f32
pub const PL_VEL_Z: u32 = 0x1018; // f32
pub const PL_ACCEL_X: u32 = 0x1020; // f32 (4128)
pub const PL_ACCEL_Y: u32 = 0x1024; // f32
pub const PL_ACCEL_Z: u32 = 0x1028; // f32
pub const PL_SLOT_INDEX: u32 = 0x1051; // u8 (0..3)
pub const PL_AREA: u32 = 0x1054; // u8
pub const PL_FLOOR_Y: u32 = 0x10f0; // f32 (4336, cached floor height)
pub const PL_EQUIP_PTR: u32 = 0x13c4; // u32 (cEquip*)
pub const PL_SPAWN_MODE: u32 = 0x13c8; // u32 (0=quest)
pub const PL_FLAGS: u32 = 0x13cc; // u32 (bit 0 = isLocal)
pub const PL_LOAD_STATE: u32 = 0x13d0; // u32 (3=models loaded)
pub const PL_HEALTH: u32 = 0x13d6; // i16
pub const PL_MAX_HEALTH: u32 = 0x13d8; // i16
pub const PL_RED_HEALTH: u32 = 0x13da; // i16
pub const PL_INPUT_LOCK_TIMER: u32 = 0x1464; // f32 (>0 blocks pollInput)
pub const PL_ACTION_LOCK: u32 = 0x1470; // u32 (!=0 freezes 0x29b8e8 & pollInput)
pub const PL_TARGET_YAW: u32 = 0x14a0; // u16
pub const PL_ACTIVE_CMD_TBL: u32 = 0x24a8; // rPlCmdTbl* active command table (checked by 0x2e9d54)
pub const PL_COMMON_CMD_TBL: u32 = 0x24ec; // rPlCmdTbl* common style command table (0x29b514)
pub const PL_WEAPON_CMD_TBL: u32 = 0x24f0; // rPlCmdTbl* weapon+style command table (0x29b514)
pub const PL_ACTION_GROUP: u32 = 0x2506; // u16
pub const PL_ACTION_SLOT: u32 = 0x250a; // u16
pub const PL_SHELL_COM_ARC: u32 = 0x2638; // rArchive* (arc\shell\pl\com)
pub const PL_SHELL_WPN_ARC: u32 = 0x263c; // rArchive* (arc\shell\pl\wXX)
pub const PL_WEAPON_DRAWN: u32 = 0x2749; // u8 (bit 0 = drawn, bit 6 / 0x40 = airborne)
pub const PL_AIRBORNE_BIT: u8 = 0x40;
pub const PL_SHARPNESS: u32 = 0x2774; // i32
pub const PL_SHARPNESS_MAX: u32 = 0x2778; // i32
pub const PL_EVADE_INVULN: u32 = 0x2b40; // f32

// uQuestCamera target actor fields (verified at 0x229ec & 0x21a90)
pub const CAM_ALT_TARGET_ACTOR: u32 = 0x498; // u32 (1176)
pub const CAM_TARGET_ACTOR: u32 = 0x85c; // u32 (2140)

// Bowgun ammo / clip state on uPlayerQuest (verified against 0x2997d0, 0x2fec70, 0x2ad4f4)
pub const PL_BOWGUN_SEL_BULLET: u32 = 0x2b78; // u32 (0=Normal Lv1, 1=Normal Lv2, ..., 0x4A=NONE)
pub const PL_BOWGUN_PREV_BULLET: u32 = 0x2b7c; // u32
pub const PL_BOWGUN_POUCH_SLOT: u32 = 0x2b80; // u8 (0..0x28, 0xFF=NONE)
pub const PL_BOWGUN_PREV_SLOT: u32 = 0x2b81; // u8
pub const PL_BOWGUN_LOADED: u32 = 0x2b82; // u8 (rounds currently loaded in chamber)
pub const PL_BOWGUN_PREV_LOADED: u32 = 0x2b83; // u8
pub const PL_BOWGUN_MAX_CLIP: u32 = 0x2b84; // u8 (max clip capacity for selected bullet)
pub const PL_BOWGUN_PREV_MAX_CLIP: u32 = 0x2b85; // u8
pub const PL_BOWGUN_CLIP_ARR: u32 = 0x2b86; // [u8; 0x6C] loaded rounds per bullet_type
pub const ITEM_NORMAL_S_LV1: u16 = 0x0064; // Normal S Lv1 (bullet_type = 0, infinite)
pub const ITEM_NORMAL_S_LV2: u16 = 0x0065; // Normal S Lv2 (bullet_type = 1, 12 MV)
pub const BULLET_NORMAL_LV1: u32 = 0;
pub const BULLET_NORMAL_LV2: u32 = 1;
pub const BULLET_NONE: u32 = 0x4a;

// sPad raw input fields read by uPlayerQuest::pollInput (0x2a79cc)
pub const PAD_HELD: u32 = 0x6b9c; // u32
pub const PAD_RELEASED: u32 = 0x6ba0; // u32
pub const PAD_PRESSED: u32 = 0x6ba4; // u32
pub const PAD_STICK_ANGLE: u32 = 0x6bac; // u16
pub const PAD_RSTICK_ANGLE: u32 = 0x6bae; // u16
pub const PAD_STICK_STRENGTH: u32 = 0x6bb0; // u32
pub const PAD_RSTICK_STRENGTH: u32 = 0x6bb4; // u32

// Pad button masks (verified against 0x2a79cc & 0x27f590)
pub const BTN_Y: u32 = 0x0010;
pub const BTN_X: u32 = 0x0020;
pub const BTN_R: u32 = 0x0040;
pub const BTN_B: u32 = 0x0080;
pub const BTN_A: u32 = 0x0100;
pub const BTN_ZL: u32 = 0x0200;
pub const BTN_ZR: u32 = 0x0800;

// sEnemy roster & uEnemy
pub const ENEMY_ROSTER_ARR: u32 = 28; // [u32; 10]
pub const ENEMY_ROSTER_ACTIVE: u32 = 9492; // u8 (& 1)
pub const MAX_ENEMY_SLOTS: usize = 10;

pub const EM_AREA: u32 = 0x1054; // u8
pub const EM_STATUS_PTR: u32 = 0x1428; // u32
pub const EM_ACTION_GROUP: u32 = 0x73e0; // u8
pub const EM_ACTION_SLOT: u32 = 0x73e1; // u8
pub const EM_STATE_FLAG: u32 = 30290; // u8 (== 1)
pub const EM_INIT_FLAG: u32 = 46585; // u8 (!= 0)
pub const EM_SPECIES_ID: u32 = 0xb5f0; // u32 (low u16 = monster species ID matched by sQuest 0x3a8774)

pub const EM_ST_POS_X: u32 = 0x40; // f32
pub const EM_ST_POS_Y: u32 = 0x44; // f32
pub const EM_ST_POS_Z: u32 = 0x48; // f32
pub const EM_ST_YAW: u32 = 0x54; // u16
pub const EM_ST_ALIVE: u32 = 416; // u8 (!= 0)
pub const EM_ST_HP: u32 = 880; // i32 (> 0)
pub const EM_ST_MAX_HP: u32 = 884; // i32 (> 0)

// sQuest objective table (`[base + 0x188ad90] + 0xec`, 3 slots x 12 bytes, verified at 0x3a871c & 0x3a8b28)
pub const SQUEST_OBJ_BASE: u32 = 0xec;
pub const SQUEST_OBJ_STRIDE: u32 = 12;
pub const SQUEST_OBJ_CAPTURE_BIT: u32 = 0x40000;
pub const SQUEST_OBJ_DONE_MASK: u32 = 0x60; // 0x20 cleared | 0x40 failed

// Control settings (`[base + 0x1897f78]`, verified at 0x27cf84)
pub const SETTINGS_BOW_CTRL_TYPE: u32 = 0x446d; // u8 (0 = Type 1 X-charge, 1 = Type 2 R/ZR-charge)

// ============================================================================
// Safe Unaligned Memory Accessors
// ============================================================================

#[inline(always)]
pub unsafe fn read_u8(addr: u32) -> u8 {
    unsafe { (addr as *const u8).read_unaligned() }
}

#[inline(always)]
pub unsafe fn read_u16(addr: u32) -> u16 {
    unsafe { (addr as *const u16).read_unaligned() }
}

#[inline(always)]
pub unsafe fn read_i16(addr: u32) -> i16 {
    unsafe { (addr as *const i16).read_unaligned() }
}

#[inline(always)]
pub unsafe fn read_u32(addr: u32) -> u32 {
    unsafe { (addr as *const u32).read_unaligned() }
}

#[inline(always)]
pub unsafe fn read_i32(addr: u32) -> i32 {
    unsafe { (addr as *const i32).read_unaligned() }
}

#[inline(always)]
pub unsafe fn read_f32(addr: u32) -> f32 {
    unsafe { (addr as *const f32).read_unaligned() }
}

#[inline(always)]
pub unsafe fn write_u8(addr: u32, val: u8) {
    unsafe { (addr as *mut u8).write_unaligned(val) }
}

#[inline(always)]
pub unsafe fn write_u16(addr: u32, val: u16) {
    unsafe { (addr as *mut u16).write_unaligned(val) }
}

#[inline(always)]
pub unsafe fn write_i16(addr: u32, val: i16) {
    unsafe { (addr as *mut i16).write_unaligned(val) }
}

#[inline(always)]
pub unsafe fn write_u32(addr: u32, val: u32) {
    unsafe { (addr as *mut u32).write_unaligned(val) }
}

#[inline(always)]
pub unsafe fn write_i32(addr: u32, val: i32) {
    unsafe { (addr as *mut i32).write_unaligned(val) }
}

#[inline(always)]
pub unsafe fn write_f32(addr: u32, val: f32) {
    unsafe { (addr as *mut f32).write_unaligned(val) }
}

// ============================================================================
// Game Call Wrappers (Integer Register ABI)
// ============================================================================

#[inline(always)]
pub unsafe fn is_main_thread(base: u32) -> bool {
    let main_thread = unsafe { read_u32(base + OFF_MAIN_THREAD_PTR) };
    if main_thread == 0 {
        return false;
    }
    let get_cur: unsafe extern "C" fn() -> u32 =
        unsafe { core::mem::transmute((base + OFF_GET_CURRENT_THREAD) as usize) };
    unsafe { get_cur() == main_thread }
}

#[inline(always)]
pub unsafe fn get_splayer(base: u32) -> u32 {
    unsafe { read_u32(base + OFF_PLAYER_MGR_PTR) }
}

#[inline(always)]
pub unsafe fn get_spad(base: u32) -> u32 {
    unsafe { read_u32(base + OFF_PAD_MGR_PTR) }
}

#[inline(always)]
pub unsafe fn get_snetwork(base: u32) -> u32 {
    unsafe { read_u32(base + OFF_NET_MGR_PTR) }
}

#[inline(always)]
pub unsafe fn get_senemy(base: u32) -> u32 {
    unsafe { read_u32(base + OFF_ENEMY_MGR_PTR) }
}

#[inline(always)]
pub unsafe fn get_local_player(base: u32, splayer: u32) -> u32 {
    if splayer == 0 {
        return 0;
    }
    let f: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_GET_LOCAL_PLAYER) as usize) };
    unsafe { f(splayer) }
}

#[inline(always)]
pub unsafe fn get_player_slot(base: u32, splayer: u32, slot: u32) -> u32 {
    if splayer == 0 || slot >= 4 {
        return 0;
    }
    let f: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_GET_PLAYER) as usize) };
    unsafe { f(splayer, slot) }
}

/// Returns true only if this client is a guest in a multiplayer lobby (`local_actor.slot != 0`)
/// or another real hunter already occupies `sPlayer->players[1..=3]`.
/// Solo Village quests AND solo-hosted Hub quests (`0 player(s) joined`) return `false`.
#[inline(always)]
pub unsafe fn is_multiplayer_session(splayer: u32, local_actor: u32) -> bool {
    if local_actor != 0 && unsafe { read_u8(local_actor + PL_SLOT_INDEX) } != 0 {
        return true;
    }
    if splayer != 0 {
        for slot in 1..4u32 {
            if unsafe { read_u32(splayer + SPLAYER_PLAYERS_ARR + slot * 4) } != 0 {
                return true;
            }
        }
    }
    false
}

/// Checks whether `actor` derives from `uPlayerQuest` via its DTI chain (`parent` is at `+0x10`).
#[inline(always)]
pub unsafe fn is_uplayer_quest(base: u32, actor: u32) -> bool {
    if actor == 0 {
        return false;
    }
    let vtbl = unsafe { read_u32(actor) };
    if vtbl == 0 {
        return false;
    }
    let get_dti: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute(read_u32(vtbl + 20) as usize) };
    let mut dti = unsafe { get_dti(actor) };
    let target = base + OFF_UPLAYER_QUEST_DTI;
    let target_id = unsafe { read_u32(target + 4) };
    let mut depth = 0u32;
    while dti != 0 && depth < 16 {
        if dti == target || unsafe { read_u32(dti + 4) } == target_id {
            return true;
        }
        // GU cDTI parent pointer is at +0x10 (verified at 0x713e78).
        dti = unsafe { read_u32(dti + 0x10) };
        depth += 1;
    }
    false
}

#[inline(always)]
pub unsafe fn get_cam_yaw(base: u32, actor: u32) -> u16 {
    let f: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute((base + OFF_GET_CAM_YAW) as usize) };
    (unsafe { f(actor) } & 0xffff) as u16
}

/// Returns the player's active primary R shoulder mask (`BTN_R = 0x40` or `BTN_ZR = 0x800`)
/// according to Switch Control Type (`settings + 0x446e`, verified at `0x65f93c`).
#[inline(always)]
pub unsafe fn get_primary_r_btn(base: u32) -> u32 {
    let f: unsafe extern "C" fn() -> u32 =
        unsafe { core::mem::transmute((base + OFF_GET_PRIMARY_R_BTN) as usize) };
    let mask = unsafe { f() };
    if mask == BTN_ZR || mask == BTN_R {
        mask
    } else {
        BTN_R
    }
}

/// Returns MHGU's Bow Control Type setting (`0 = Type 1: Hold X to charge`,
/// `1 = Type 2: Hold R/ZR to charge`, verified at `0x27cf84`).
#[inline(always)]
pub unsafe fn get_bow_control_type(base: u32) -> u8 {
    let settings = unsafe { read_u32(base + OFF_SETTINGS_PTR) };
    if settings == 0 {
        return 0;
    }
    unsafe { read_u8(settings + SETTINGS_BOW_CTRL_TYPE) }
}

/// Returns true if `em_ptr` matches an active (uncompleted, unfailed) Capture Quest objective
/// in `sQuest` (`base + 0x188ad90`, verified at `0x3a871c` and `0x3a8b28`).
#[inline]
pub unsafe fn is_monster_capture_target(base: u32, em_ptr: u32) -> bool {
    let squest = unsafe { read_u32(base + OFF_QUEST_MGR_PTR) };
    if squest == 0 || em_ptr == 0 {
        return false;
    }
    let em_species = (unsafe { read_u32(em_ptr + EM_SPECIES_ID) } & 0xffff) as u16;
    for k in 0..3u32 {
        let obj = squest + SQUEST_OBJ_BASE + k * SQUEST_OBJ_STRIDE;
        let flags = unsafe { read_u32(obj) };
        if (flags & SQUEST_OBJ_CAPTURE_BIT) != 0 && (flags & SQUEST_OBJ_DONE_MASK) == 0 {
            let target_id = unsafe { read_u16(obj + 4) };
            let remaining = unsafe { read_u16(obj + 6) };
            if remaining > 0 && (target_id == 0 || target_id == em_species) {
                return true;
            }
        }
    }
    false
}

#[inline(always)]
pub const fn is_weapon_type_gunner(wt: u8) -> bool {
    matches!(wt, 4 | 6 | 10)
}

// ============================================================================
// Pure `no_std` Fast Math (no `libm` / no VFP ABI boundary)
// ============================================================================

pub const PI: f32 = core::f32::consts::PI;

#[inline]
pub fn sqrtf(x: f32) -> f32 {
    if x <= 0.0 || !x.is_finite() {
        return 0.0;
    }
    // Fast initial guess via IEEE-754 bit trick + 3 Newton-Raphson iterations.
    let mut y = f32::from_bits(0x1fbd_1df5 + (x.to_bits() >> 1));
    y = 0.5 * (y + x / y);
    y = 0.5 * (y + x / y);
    y = 0.5 * (y + x / y);
    y
}

/// Accurate `atan2f(y, x)` in radians `[-PI, PI]` (max error < 0.0005 rad).
#[inline]
pub fn atan2f(y: f32, x: f32) -> f32 {
    if x == 0.0 && y == 0.0 {
        return 0.0;
    }
    let ax = if x < 0.0 { -x } else { x };
    let ay = if y < 0.0 { -y } else { y };
    let a = if ax < ay { ax / ay } else { ay / ax };
    let s = a * a;
    // Minimax polynomial for atan(a) on [0, 1]
    let mut r = ((-0.046_496_474 * s + 0.159_314_22) * s - 0.327_622_76) * s * a + a;
    if ay > ax {
        r = 1.570_796_4 - r;
    }
    if x < 0.0 {
        r = PI - r;
    }
    if y < 0.0 {
        r = -r;
    }
    r
}

/// Converts a world direction `(dx, dz)` into MHGU's 16-bit yaw (`0..65536`),
/// matching `0x27f4fc`: `atan2f(dx, dz) * (32768.0 / PI)`.
#[inline]
pub fn world_dir_to_yaw(dx: f32, dz: f32) -> u16 {
    let rad = atan2f(dx, dz);
    let scaled = rad * (32768.0 / PI);
    (scaled as i32 as u32 & 0xffff) as u16
}

/// Computes `(sin, cos)` for an MHGU 16-bit yaw (`0..65536`).
#[inline]
pub fn sin_cos_yaw(yaw: u16) -> (f32, f32) {
    let rad = (yaw as i16 as f32) * (PI / 32768.0);
    (sinf(rad), cosf(rad))
}

#[inline]
pub fn sinf(mut x: f32) -> f32 {
    // Wrap to [-PI, PI]
    while x > PI {
        x -= 2.0 * PI;
    }
    while x < -PI {
        x += 2.0 * PI;
    }
    // Bhaskara / parabolic + correction (~0.001 max error)
    let b = 4.0 / PI;
    let c = -4.0 / (PI * PI);
    let abs_x = if x < 0.0 { -x } else { x };
    let y = b * x + c * x * abs_x;
    let abs_y = if y < 0.0 { -y } else { y };
    0.225 * (y * abs_y - y) + y
}

#[inline]
pub fn cosf(x: f32) -> f32 {
    sinf(x + 0.5 * PI)
}
