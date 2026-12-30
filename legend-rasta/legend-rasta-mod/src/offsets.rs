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
pub const OFF_SESSION_MGR_PTR: u32 = 0x188ca48; // sSession* (0x3f8398 my_slot)
pub const OFF_SETTINGS_PTR: u32 = 0x1897f78;
pub const OFF_SOUND_MGR_PTR: u32 = 0x1896f5c; // sSound* (verified via GOT 0x1838be0 in 0x77110c)
pub const OFF_KEYBOARD_MGR_PTR: u32 = 0x1899458; // sKeyboard* (verified via GOT 0x1838bd8 in 0x729070/0x6704d0)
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
pub const OFF_CEQUIP_SET_HUNTER_ART: u32 = 0x00e79b4; // (cEquip+4, slot_0_to_2, art_id)
pub const OFF_CEQUIP_SET_HUNTER_ART_SP: u32 = 0x00e7a20; // (cEquip+4, slot_0_to_2, is_sp)
pub const OFF_EQUIPBOX_GET_SELECTION: u32 = 0x0143894; // (sSaveData*, kind=0, slot) -> cEquipItem*
pub const OFF_EQUIPBOX_IS_EQUIPPED: u32 = 0x0144590; // (sSaveData*, slot) -> u32 (hooked by 0-mhgu-sdk grid::equipped)
pub const OFF_EQUIPBOX_EQUIP_ITEM: u32 = 0x0144768; // (sSaveData*, slot, refresh) -> u32
pub const OFF_EQUIPBOX_CAN_EQUIP: u32 = 0x0144c04; // (sSaveData*, slot) -> u32 (hooked by 0-mhgu-sdk grid::can_equip)
pub const OFF_EQUIPBOX_APPLY_SET: u32 = 0x0146560; // (sSaveData*, set_slot) -> u32
pub const OFF_HUNTER_HIT: u32 = 0x0178b00; // (mgr, hit_raw, hunter, point, from, to) -> u32
pub const OFF_NET_GET_PROC: u32 = 0x0227b3c; // (sNetwork, proc_id) -> ptr
pub const OFF_NET_IS_IN_ROOM: u32 = 0x0227ba8; // (sNetwork) -> u32 (1 = in Hub/LDN room)
pub const OFF_NET_MARK_EQUIP_DIRTY: u32 = 0x022e474; // (sNetwork) -> void ([sNet + 0x1625a] = 1)
pub const OFF_GET_OTOMO_SLOT: u32 = 0x0258ffc; // (sOtomo, slot) -> otomo actor
pub const OFF_CEQUIP_CTOR: u32 = 0x026e354; // (cEquip)
pub const OFF_CEQUIP_INIT: u32 = 0x026e580; // (cEquip, mode)
pub const OFF_CEQUIP_COPY: u32 = 0x026e600; // (dest, src)
pub const OFF_CEQUIP_PREP_EQUIP: u32 = 0x026ea88; // (cEquip, mode) -> void
pub const OFF_CEQUIP_EQUIP_FROM_BOX: u32 = 0x026eaa8; // (cEquip, box_idx, refresh) -> void
pub const OFF_CEQUIP_IS_INCOMPATIBLE: u32 = 0x026ec84; // (cEquip, cEquipItem) -> u32 (1 = incompatible class/gender -> stripped by 0x26e964)
pub const OFF_CEQUIP_SET_COLOR: u32 = 0x026f5b0; // (cEquip, slot_0_to_8, *const u32 rgba)
pub const OFF_CEQUIP_RECALC: u32 = 0x026fc24; // (cEquip)
pub const OFF_CEQUIP_SET_VALID: u32 = 0x026fde8; // (cEquip, bool)
pub const OFF_GET_PLAYER_ACTIVE: u32 = 0x0274ce4; // (sPlayer, slot) -> actor (HUD active check)
pub const OFF_SPAWN_PLAYER: u32 = 0x0275a68; // (sPlayer, slot, mode, cEquip) -> actor
pub const OFF_GET_LOCAL_PLAYER: u32 = 0x0276278; // (sPlayer) -> actor
pub const OFF_DESTROY_PLAYER: u32 = 0x0276700; // (sPlayer, slot)
pub const OFF_GET_PLAYER: u32 = 0x0276748; // (sPlayer, slot) -> actor
pub const OFF_GET_PREVIEW_PLAYER: u32 = 0x02772c4; // (sPlayer) -> preview uPlayer* in Item Box
pub const OFF_GET_CAM_YAW: u32 = 0x027f4fc; // (actor) -> u16 yaw
pub const OFF_SET_EYE_COLOR: u32 = 0x02873f0; // (actor, eye_color_0_to_15) -> void (verified at 0x71e658/0x71e75c)
pub const OFF_GET_POUCH_ITEM_COUNT: u32 = 0x028802c; // (actor, item_id, flag) -> u32
pub const OFF_GET_ITEM_COUNT: u32 = 0x028813c; // (actor, item_id) -> i32 (sItem::getItemCount wrapper)
pub const OFF_REFRESH_HAIR_FACE_VIS: u32 = 0x02886e4; // (actor) -> void (in-place hair/face/makeup vis refresh, 0x71e1f8)
pub const OFF_REQUEST_LOAD_PART_MODEL: u32 = 0x02899fc; // (actor, part_slot, model_id) -> u32 (in-place face/hair reload, 0x71d8b4)
pub const OFF_APPLY_PART_COLORS: u32 = 0x0289ae0; // (actor) -> void (in-place skin/hair/makeup/innerwear/armor color sync, 0x71e200)
pub const OFF_UPDATE_INNERWEAR: u32 = 0x0289fb0; // (actor) -> void (in-place innerwear reload, 0x71cf58)
pub const OFF_LOAD_QUEST_RESOURCES: u32 = 0x029a498; // (actor) -> void (vtable +0x148)
pub const OFF_LOAD_CMD_TABLES: u32 = 0x029b514; // (actor) -> void (vtable +0x154)
pub const OFF_MODIFY_HEALTH: u32 = 0x02a451c; // (actor, delta_i32, flags_u32) -> u32
pub const OFF_CHANGE_ACTION: u32 = 0x02ab670; // (actor, group, slot, flags) -> u32
pub const OFF_FINISH_WEAPON_STATE: u32 = 0x02b6e5c; // (actor) -> void (returns to ground idle)
pub const OFF_UPLAYER_ACT_MOVE: u32 = 0x02e5810; // (actor) -> u32 (sheathed walk/jog/sprint/stop)
pub const OFF_SET_CMD_TABLE: u32 = 0x02e9b7c; // (actor, cmd_id, flags) -> void
pub const OFF_UPDATE_SELECTED_BULLET: u32 = 0x02fec70; // (actor) -> void (syncs bowgun bullet/clip)
pub const OFF_NET_GET_MY_SLOT: u32 = 0x03f8398; // (sNetwork) -> slot u32
pub const OFF_SOUND_CALC_CATEGORY: u32 = 0x04edefc; // (sSound*, req*, base_id) -> i32 (adds +100 for remote)
pub const OFF_SOUND_VOICE_BEGIN: u32 = 0x04ee444; // (sSound*) -> void (init Hunter voice preview mode=0)
pub const OFF_SOUND_VOICE_TICK: u32 = 0x04ee55c; // (sSound*, voice_1_to_20, gender_0_or_1) -> void (async load & play)
pub const OFF_SOUND_VOICE_END: u32 = 0x04ee810; // (sSound*) -> void (release preview archive & stop voice)
pub const OFF_SOUND_VOICE_PLAY: u32 = 0x04ee8ac; // (sSound*, clip_0_to_6) -> void (arm voice sample playback)
pub const OFF_SOUND_REQ_PLAYER_2D: u32 = 0x04ef6e4; // (sSound*, bank, se_id, actor, ...) -> 2D local-only player sound
pub const OFF_SOUND_REQ_PLAYER_3D: u32 = 0x04ef7a4; // (sSound*, bank, se_id, actor, ...) -> 3D player sound
pub const OFF_SOUND_REQ_PLAYER_BONE_3D: u32 = 0x04ef880; // (sSound*, bank, se_id, actor, ...) -> 3D bone player sound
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
pub const OFF_UI_HIDE_GUIDE_BAR: u32 = 0x065f480; // (i32 = -1) hides bottom guide bar before opening sKeyboard
pub const OFF_GET_PRIMARY_R_BTN: u32 = 0x065f93c; // () -> u32 (BTN_R or BTN_ZR per Control Type)
pub const OFF_ITEMBOX_OPEN_MANAGE_EQUIP: u32 = 0x0714b20; // (uUIItemBox*) -> opens native Manage Equipment screen

// Native system software keyboard (`sKeyboard` -> `nn::swkbd::ShowKeyboard`, verified from uUIItemBox 0x729050 & 0x72d5e8)
pub const OFF_KBD_CLOSE: u32 = 0x055c5f4; // (sKeyboard*) -> closes keyboard & restores guide bar
pub const OFF_KBD_INIT: u32 = 0x055f1bc; // (sKeyboard*) -> registers keyboard unit 67
pub const OFF_KBD_OPEN: u32 = 0x055f760; // (sKeyboard*, initial_utf8_cstr, mode=0) -> opens nn::swkbd
pub const SKBD_BUSY_FLAG: u32 = 0x200; // u8 (1 = active/running)
pub const SKBD_STATUS: u32 = 0x201; // u8 (1 = cancelled, 2|3 = confirmed)
pub const SKBD_UTF8_RESULT: u32 = 0x202; // [u8; ...] null-terminated UTF-8 result string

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
pub const SPLAYER_ROOM_EQUIP_ARR: u32 = 7004; // [cEquip; 4] (0x1b5c), Gathering Hub room records, stride 1376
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
pub const CEQUIP_COLORS_BASE: u32 = 0x4e0; // [u32; 9] (0..4 armor pigments, 5..8 skin/hair/features/clothing)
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
pub const PL_ENV_FLAGS: u32 = 0x1068; // u32 (bit 5 = 0x20 bans move/atk cmds in 0x2a7e18 & SDK input.rs; bit 13 = 0x2000 triggers 0x29bd54 area-exit freeze!)
pub const PL_FLOOR_Y: u32 = 0x10f0; // f32 (4336, cached floor height)
pub const PL_EQUIP_PTR: u32 = 0x13c4; // u32 (cEquip*)
pub const PL_SPAWN_MODE: u32 = 0x13c8; // u32 (0=quest)
pub const PL_FLAGS: u32 = 0x13cc; // u32 (bit 0 = isLocal)
pub const PL_LOAD_STATE: u32 = 0x13d0; // u32 (3=models loaded)
pub const PL_HEALTH: u32 = 0x13d6; // i16
pub const PL_MAX_HEALTH: u32 = 0x13d8; // i16
pub const PL_RED_HEALTH: u32 = 0x13da; // i16
pub const PL_STAMINA: u32 = 0x13e0; // f32 (5088: current stamina, 0.0..=900.0; 150 display = 900.0)
pub const PL_MAX_STAMINA: u32 = 0x13e4; // f32 (5092: max stamina, 150.0..=900.0)
pub const PL_HUNGER_TIMER: u32 = 0x13e8; // f32 (5096: hunger max-stamina decay timer, 21600.0 = 6 min)
pub const PL_INPUT_LOCK_TIMER: u32 = 0x1464; // f32 (>0 blocks pollInput)
pub const PL_ACTION_LOCK: u32 = 0x1470; // u32 (!=0 freezes 0x29b8e8 & pollInput)
pub const PL_ARTS_REQ: u32 = 0x143c; // u32 (5180: low 3 bits trigger Hunter Arts I/II/III)
pub const PL_TARGET_YAW: u32 = 0x14a0; // u16
pub const PL_DIRTY_PARTS_MASK: u32 = 0x2480; // u32 (9344: bits 0..5 schedule live part reload in 0x2861f0)
pub const PL_ACTIVE_CMD_TBL: u32 = 0x24a8; // rPlCmdTbl* active command table (checked by 0x2e9d54)
pub const PL_CMD_LOCK_TIMER: u32 = 0x24e0; // f32 (> 0.0 skips 0x2e9d54 command evaluator completely!)
pub const PL_COMMON_CMD_TBL: u32 = 0x24ec; // rPlCmdTbl* common style command table (0x29b514)
pub const PL_WEAPON_CMD_TBL: u32 = 0x24f0; // rPlCmdTbl* weapon+style command table (0x29b514)
pub const PL_ACTION_GROUP: u32 = 0x2506; // u16
pub const PL_ACTION_SLOT: u32 = 0x250a; // u16
pub const PL_ACT_FLAGS_LO: u32 = 0x2510; // u32 (0x28321c/0x283238 action state flags lo)
pub const PL_ACT_FLAGS_HI: u32 = 0x2514; // u32 (bit 10 / 0x400 set by 0x29bd54 skips 0x2e9d54 & act (1,0)!)
pub const PL_ITEM_USE_ID: u32 = 0x2520; // u16 (active item ID in item-use action)
pub const PL_SHELL_COM_ARC: u32 = 0x2638; // rArchive* (arc\shell\pl\com)
pub const PL_SHELL_WPN_ARC: u32 = 0x263c; // rArchive* (arc\shell\pl\wXX)
pub const PL_WEAPON_DRAWN: u32 = 0x2749; // u8 (bit 0 = drawn, bit 6 / 0x40 = airborne)
pub const PL_AIRBORNE_BIT: u8 = 0x40;
pub const PL_ART_QUEUED: u32 = 0x2754; // u32 (0..2 queued Hunter Art slot, 3 = none)
pub const PL_ART_GAUGE_CUR: u32 = 0x2758; // [i16; 3] current Hunter Art gauge
pub const PL_ART_GAUGE_MAX: u32 = 0x275e; // [i16; 3] max Hunter Art gauge (ready iff cur >= max > 0)
pub const PL_SHARPNESS: u32 = 0x2774; // i32
pub const PL_SHARPNESS_MAX: u32 = 0x2778; // i32
pub const PL_RESTRICT_CMD_TIMER: u32 = 0x28a0; // f32 (> 0.0 strips walk/run/atk/draw in 0x2a7df0 & SDK input.rs!)
pub const PL_MOUNT_PULL_FLAG: u32 = 0x296c; // u8 (!= 0 overrides PL_POS to monster in 0x29c090)
pub const PL_EVADE_INVULN: u32 = 0x2b40; // f32
pub const PL_ITEM_POUCH_SLOT: u32 = 0x3298; // u16 (selected regular item-bar pouch slot 0..23)

// Real MHGU 1.4 healing powder item IDs (verified from resident_chS.arc itemData_chS)
pub const ITEM_LIFEPOWDER: u16 = 0x001f; // 31 = 生命粉尘 (+50 HP)
pub const ITEM_DUST_OF_LIFE: u16 = 0x0020; // 32 = 大生命粉尘 (+80 HP)
pub const VFX_HEAL_SPARKLE: u32 = 11; // vtable[0x5c0](actor, 11) green healing sparkles VFX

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
pub const BTN_SPECIAL: u32 = 0x4000; // Special Attack / Kick / Hagyoku special

// sEnemy roster & uEnemy
pub const ENEMY_ROSTER_ARR: u32 = 28; // [u32; 10]
pub const ENEMY_ROSTER_ACTIVE: u32 = 9492; // u8 (& 1)
pub const SENEMY_UNTARGETABLE_MASK: u32 = 0x25ac; // u32 bitmask (bit 0..3 = slot untargetable, written by 0x692ac)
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

// sQuest objective table (`[base + 0x188ad90] + 0xec`, 3 slots x 12 bytes, verified at 0x3a7948..0x3a79bc):
//   bit 0 (0x01) = Monster Hunt objective
//   bit 3 (0x08) = Active objective
//   bit 5 (0x20) = Cleared
//   bit 6 (0x40) = Failed
//   bit 7 (0x80) = Capture-Only (slaying sets 0x40 and fails quest at 0x3a7980..0x3a7994!)
pub const SQUEST_OBJ_BASE: u32 = 0xec;
pub const SQUEST_OBJ_STRIDE: u32 = 12;
pub const SQUEST_OBJ_CAPTURE_BIT: u32 = 0x0080;
pub const SQUEST_OBJ_CAPTURE_MASK: u32 = 0x0089; // 0x01 Monster | 0x08 Active | 0x80 Capture-Only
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
/// in `sQuest` (`base + 0x188ad90`, verified directly against `sQuest::onMonsterRemoved` at
/// `0x3a7948..0x3a7998`: `(flags & 0x0089) == 0x0089 && (flags & 0x60) == 0`).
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
        if (flags & SQUEST_OBJ_CAPTURE_MASK) == SQUEST_OBJ_CAPTURE_MASK
            && (flags & SQUEST_OBJ_DONE_MASK) == 0
        {
            let target_id = unsafe { read_u16(obj + 4) };
            if target_id == 0 || target_id == em_species {
                return true;
            }
        }
    }
    false
}

/// Returns true if `actor` is currently in Valor (Brave) State (`vtable[0x54c](actor, 4) != 0`,
/// verified at `0x29e924` and `0x2a2e5c`).
#[inline]
pub unsafe fn is_valor_state_active(actor: u32) -> bool {
    if actor == 0 {
        return false;
    }
    let vtbl = unsafe { read_u32(actor) };
    if vtbl == 0 {
        return false;
    }
    let fn_addr = unsafe { read_u32(vtbl + 0x54c) };
    if fn_addr == 0 {
        return false;
    }
    let f: unsafe extern "C" fn(u32, u32) -> u32 = unsafe { core::mem::transmute(fn_addr as usize) };
    unsafe { f(actor, 4) != 0 }
}

/// Reads the actor's live hunting style via `vtable[0x168](actor)` (`0x268818`).
#[inline]
pub unsafe fn get_actor_hunting_style(actor: u32) -> u32 {
    if actor == 0 {
        return 0;
    }
    let vtbl = unsafe { read_u32(actor) };
    if vtbl == 0 {
        return 0;
    }
    let fn_addr = unsafe { read_u32(vtbl + 0x168) };
    if fn_addr == 0 {
        return 0;
    }
    let f: unsafe extern "C" fn(u32) -> u32 = unsafe { core::mem::transmute(fn_addr as usize) };
    unsafe { f(actor) }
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
