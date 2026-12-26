# Accel Axe (`w18` / 爆速斧) — ID Usage Registry

Author: **knivesphere** (Bilibili)  
Mod Folder: `4-xr-weapons`  
Target Runtime: `mhgu-sdk` V9 (`MHGU Switch 1.4` / `MHGU Recomp`)

---

## 1. Core Weapon & Style Registration IDs

Defined in `plugins/accel-axe/src/lib.rs`:

| Field | Default Release Value | Hex | Notes |
|---|---:|---:|---|
| **Weapon / Equipment Type ID (`WeaponId`)** | `18` (`w18`) | `0x0012` | Custom range starts at `16` (`16` = Magnet Spike, `17` = Tonfa, `18` = Accel Axe) |
| **Style Key (`WeaponId::style_key`)** | `65554` | `0x10012` | Computed as `0x10000 \| WeaponId` |
| **Style ID (`STYLE_ID`)** | `18` | `0x0012` | Used for `HunterController`, `Style`, `part_motion`, `hud`, `melee`, `guard`, `physical`, `remote`, `fx`, `world_contact` |
| **Weapon Icon ID (`ICON_ID`)** | `253` | `0xFD` | Registered path: `GUI\xr_accel_axe\icon` (`romfs/nativeNX/GUI/xr_accel_axe/icon.tex`) |
| **Weapon Category** | Blademaster (`ranged = false`) | — | `independent = true`, `art_slots = 3` |
| **Custom Action IDs** | `0..=29` (`30` actions) | — | Registered via `Actions::new(30)` (scoped to `STYLE_ID = 18`) |

> **Optional Build Flag Note (`class19` / `accel_axe_c19`)**:  
> `lib.rs` includes a non-default compile-time override (`feature = "class19"` / `cfg(accel_axe_c19)`) that shifts `WeaponId = 19`, `STYLE_ID = 19`, and `ICON_ID = 252`. All standard/released builds use **`18` / `18` / `253`**.

---

## 2. Internal Weapon Equipment IDs (`EquipmentId`)

Table path: `romfs/nativeNX/table/equipment/weapon/w18/accel_axe.json`  
Custom `EquipmentId` range starts at `256` (`0x0100`).

| `EquipmentId` | Hex | Rarity | Model (`arc\xr\accel_axe`) | EN Name (G1–G4 Standalone) | Legacy CN Placeholder |
|---:|---:|---:|---|---|---|
| `4609` | `0x1201` | 8 | `weapon\xr\accel_axe\acaxe001` | Eltalite Jet Axe (G1→G4) | 试作型爆速斧（旧版） |
| `4610` | `0x1202` | 8 | `weapon\xr\accel_axe\acaxe002` | Rathalos Blaze Axe (G2→G4) | 豪火爆速斧（旧版） |
| `4611` | `0x1203` | 8 | `weapon\xr\accel_axe\acaxe003` | Astalos Volt Axe (G2→G4) | 迅雷爆速斧（旧版） |
| `4865` | `0x1301` | 8 | `weapon\xr\accel_axe\acaxe007` | Barioth Frostfang Axe (G2→G4) | 霸玉･冰牙爆速斧（旧版） |
| `4866` | `0x1302` | 10 | `weapon\xr\accel_axe\acaxe006` | Valstrax Crimson Comet Axe (G4) | 霸玉･极炎爆速斧（旧版） |
| `4867` | `0x1303` | 9 | `weapon\xr\accel_axe\acaxe005` | Mizutsune Skyrend Axe (G3→G4) | 霸玉･天翔爆速斧（旧版） |
| `30100` | `0x7594` | 8 | `weapon\xr\accel_axe\acaxe009` | Nargacuga Nightflash Axe (G2→G4) | *(EN standalone only)* |
| `30101` | `0x7595` | 9 | `weapon\xr\accel_axe\acaxe013` | Rajang Demonlord Axe (G3→G4) | *(EN standalone only)* |
| `30102` | `0x7596` | 9 | `weapon\xr\accel_axe\acaxe014` | Chameleos Mirage Axe (G3→G4) | *(EN standalone only)* |
| `30103` | `0x7597` | 10 | `weapon\xr\accel_axe\acaxe029` | Ahtal-Ka Sovereign Jet Axe (G4) | *(EN standalone only)* |

> **Distribution Note**:
> - **EN Standalone Bundle (`equipment_en.json`)**: All 10 IDs form an authentic G1→G4 Smithy crafting, derivation, and upgrade progression using 100% native MHGU G-rank gathering & monster materials (no Potion recipes, no Weapon Shop cheat, no external XR monster mods required). Preserving `4609/4610/4611/4865/4866/4867` keeps existing EN saves compatible.
> - **CN Release**: The original 6 IDs (`4609..4867`) are retained as retired 1-attack placeholders (no shop/forge/upgrade recipes) purely for old save compatibility; active weapons are supplied by the external XR weapon pack on `w18`.

---

## 3. Archive, Resource, HUD & Audio IDs

| Category | Identifier / Value | Path / Scope |
|---|---|---|
| **Archive Path** | `arc\xr\accel_axe` | `romfs/nativeNX/arc/xr/accel_axe.arc` |
| **Archive Route Namespaces** | `xr_ax`, `accel_axe` | Bound to `arc\xr\accel_axe` via `archive::Route` |
| **HUD `GaugePlate` ID (Fuel)** | `0x4D48_5852` (`"MHXR"`) | `GUI\xr_ax\gauge` (`5760x1024`, 24x10 cells) |
| **HUD `GaugePlate` ID (Accel)** | `0x4D48_5853` (`"MHXS"`) | `GUI\xr_ax\gauge_sub` (`2240x1024`, 7x32 cells) |
| **Sound Bank Group (Weapon SE)** | `10` | `sound\se\pl\xr_ax\weapon` (5 cues: `4096..=4100`) |
| **Sound Bank Group (Common SE)** | `11` | `sound\se\pl\xr_ax\common` (28 cues: `4096..=4123`) |
| **VFX Particle Bank (PEL)** | `effect\xr_ax\particles` | 45 routes inside `arc\xr\accel_axe` |
| **Motion Banks (LMT)** | `player\mot\xr_ax\{0,2,4}` | Plus weapon part LMT `weapon\xr\accel_axe\mot\0` |
| **Hitbox Shapes (HTS)** | `player\hit\xr_ax\*` | `melee_1..9`, `burst`, `crescent`, `shot`, `rising`, `heavy`, `dive`, `slam` |
| **Skill Highlight Hooks** | `152`, `266`, `284`, `293` | Native GU skill IDs (Focus & compound skills) |
