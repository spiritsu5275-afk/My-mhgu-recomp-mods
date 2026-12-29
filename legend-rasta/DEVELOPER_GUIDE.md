# MHGU-Recomp 传奇赖狩人 (`z-legend-rasta`) 下游开发者指南

> **原作者 / Original Author**: `zeph`  
> **当前版本**: `v2.5`（17 位内置协助猎人 + 1 位完整自定义赖狩人，覆盖 MHGU 14 原生武器 + 穿龙棍 / 磁斩锤 / 爆速斧；支持同区零瞬移+智能绕障+换区区口错峰进场、三档强度平衡预设与全武器通用 AI 伤害缩放、防多人同时撒粉互斥与粉尘次数上限、完整耐力维持与全员受击伤害修复、扩展装备箱虚拟格精准配装修复、原生 6 大风格 + 边境极之型 + 霸玉风格独立 AI 与全狩技自动施放 + 原生道具箱捏脸/选装备 + Forge ImGui 可视化工作台）  
> **目标平台**: MHGU-Recomp（Switch 1.4.0 ARMv7 重编译版，`mhgu-forge` NRO 插件）  
> **SDK 上游参考**: 凡涉及 `0-mhgu-sdk`（`HunterPartyV1`、`GroundHoldV1`、装备注册、武器风格与运行时钩子等），请直接查阅 superwzk 的 GitHub 仓库：<https://github.com/super-wzk/mhgu-mods>（重点参考 `crates/mhgu-sdk/docs/`、`plugins/mhgu-sdk-runtime/docs/hunter-party.md` 与 `CHANGELOG.md`）。

---

## 一、源码包目录结构

```text
z-legend-rasta-src-1.2/
├── DEVELOPER_GUIDE.md          # 本文档（架构解析、编译步骤、二次开发指南）
├── 使用说明书.txt               # 玩家中文使用说明书
├── README_EN.txt               # 玩家英文使用说明书
├── legend-rasta-mod/           # [核心] NRO 插件 Rust 源码（no_std ARMv7 cdylib）
│   ├── Cargo.toml              # 依赖 mhgu-forge = "1.5.0"
│   ├── Cargo.lock
│   ├── build.rs                # 注入 switch32.ld 链接脚本
│   ├── rust-toolchain.toml     # nightly + rust-src
│   ├── armv7a-none-eabi.json   # 自定义目标三元组
│   ├── .cargo/config.toml      # build-std = ["core", "alloc"]
│   ├── link/switch32.ld
│   └── src/
│       ├── lib.rs              # 插件入口、19个引擎 Hook、Forge ImGui 注册、任务生命周期与状态隔离
│       ├── ai.rs               # 6状态机 AI、17种武器 + 8种风格专属 AI（含极之型/霸玉）与狩技自动施放
│       ├── box_menu.rs         # 原生道具箱多级菜单（选人 + 风格子菜单 + 一键同步自机配装/捏脸）
│       ├── config.rs           # no_std INI 解析器 + 存档目录持久化 (legend_rasta_squad.ini)
│       ├── custom.rs           # 自定义赖狩人数据结构、本地 cEquip 配装/捏脸抓拍与 savedata 持久化
│       ├── equip.rs            # 武器归档预加载、cEquip 构造、狩技/SP 安装、原生/SDK 召唤
│       ├── hud.rs              # 左侧队友血条与头顶中文名 HUD 挂载
│       ├── imgui_ui.rs         # Forge ImGui 面板（编队/风格/狩技下拉配置 + 自定义赖狩人工作室）
│       ├── offsets.rs          # MHGU Switch 1.4.0 函数地址、结构体偏移与内存安全读写
│       ├── party.rs            # 零依赖 0-mhgu-sdk `mhgu::HunterPartyV1` FFI 客户端
│       ├── presets.rs          # 17位内置角色配置（外观、防具/武器ID、体型颜色、AI角色）
│       └── styles.rs           # 风格注册表（原生6风格 + 极之型 10..=15 + 霸玉 50033..=50036）与 190 狩技表
├── rasta-asset-port/           # [可选工具] 资产移植脚本（仅需重做/新增模型时使用）
│   ├── Cargo.toml              # 依赖本地 mhgu-resource / mhf-resource（见下方说明）
│   └── src/
│       ├── main.rs             # MHF-Z 14位传奇赖狩人模型/贴图/武器移植器
│       └── bin/
│           ├── port_utsushi.rs # MHRise 倪泰模型移植器
│           └── port_nero.rs    # DMC4SE 尼禄模型移植器
└── mod-configs/                # 文本配置与 0-mhgu-sdk JSON 装备表（直接对应 romfs/nativeNX/）
    ├── legend_rasta.ini
    └── table/equipment/
        ├── armor/legend_rasta.json
        └── weapon/w00..w18/legend_rasta.json
```

> **说明**：`z-legend-rasta-src-1.2.zip` 仅包含完整源码、文本配置与开发文档，未重复打包约 25 MB 的 `.arc` 二进制模型文件；运行时请配合玩家发布包 `z-legend-rasta-1.2.zip` 中的 `arc/rasta/...` 资产目录使用。

---

## 二、编译环境与构建步骤

### 1. 前置工具
- **Rust Nightly 工具链**（由 `rust-toolchain.toml` 自动指定，需带 `rust-src` 组件）：
  ```powershell
  rustup toolchain install nightly
  rustup component add rust-src --toolchain nightly
  ```
- **`cargo-forge`**（MHGU-Recomp 官方插件打包工具，负责将 ARMv7 ELF 转为 `.nro`）。

### 2. 编译插件
进入 `legend-rasta-mod/` 目录执行：
```powershell
cd legend-rasta-mod
cargo forge build --release
```
编译产物将输出为 `legend-rasta-mod/legend_rasta.nro`。

### 3. 切换中文版 / 英文版
语言切换在 `src/lib.rs` 顶部通过编译期常量控制（零运行期开销）：
```rust
// src/lib.rs:15
pub const LANG_EN: bool = false; // false = 简体中文版，true = 英文版
```
修改后重新执行 `cargo forge build --release` 即可生成对应语言版本的 `legend_rasta.nro`。

### 4. 部署测试
将生成的 `legend_rasta.nro` 覆盖到 MHGU-Recomp 模组目录：
```text
<MHGU-Recomp>/mods/z-legend-rasta/romfs/nativeNX/plugins/legend_rasta.nro
```
配置文件与 JSON 装备表路径：
```text
<MHGU-Recomp>/mods/z-legend-rasta/romfs/nativeNX/legend_rasta.ini
<MHGU-Recomp>/mods/z-legend-rasta/romfs/nativeNX/table/equipment/...
```

> **关于 `rasta-asset-port/`**：该目录是离线资产转换工具，其 `Cargo.toml` 引用了上游 `super-wzk/mhgu-mods` 仓库中的 `mhgu-resource` 与 `mhf-resource` 本地 crate；下游如果只开发玩法/AI/UI Feature，**无需编译 `rasta-asset-port`**，直接改 `legend-rasta-mod` 即可。

---

## 三、核心架构与运行原理

### 1. 两条驱动管线（原生武器 vs SDK 扩展武器）

| 管线 | 适用角色 | 驱动原理 | 核心代码 |
| :--- | :--- | :--- | :--- |
| **原生管线（Scoped `isLocal` + 虚拟手柄）** | 14 种 MHGU 原生武器 + 回退载体 | 通过 `sPlayer::spawnPlayer` 生成真实 `uPlayerQuest`（槽位 `1..=3`）；日常保持 `isLocal = 0`（对 HUD/相机/菜单表现为联机队友），仅在 `uPlayerQuest::move` 窗口内临时置位本地模拟态，并在 `uPlayerQuest::pollInput` 注入 AI 计算的虚拟手柄 (`VirtualPad`)。 | `lib.rs`, `equip.rs`, `ai.rs` |
| **SDK 管线（`mhgu::HunterPartyV1`）** | 穿龙棍 (`w17`) / 磁斩锤 (`w16`) / 爆速斧 (`w18`) 及支持派对协议的扩展风格 | 通过 `cDTI` 哈希查表动态定位 `0-mhgu-sdk` 发布的 `mhgu::HunterPartyV1` 服务，调用 `prepare` + `spawn` 生成独立模拟槽位，由 `Simulation::poll` 回调每帧喂入 `party::Sample`（摇杆、按键、朝向、瞄准点、狩技）。若未装新版 SDK 或武器插件，`prepare` 返回 0/拒绝时自动无缝回退到原生管线。 | `party.rs`, `equip.rs`, `ai.rs` |

### 2. 已挂载的 18 处引擎 Hook 清单（全部走 `mhgu-forge` 链式 Hook）

在 `src/lib.rs`、`src/hud.rs`、`src/box_menu.rs` 中共安装以下 Hook，**全部与 `0-mhgu-sdk` 安全共存**：

1. `u_player_quest_move` (`lib.rs`)：主循环驱动、任务初始化/清理、Scoped `isLocal` 切换、AI 决策更新。
2. `u_player_quest_poll_input` (`lib.rs`)：对 AI 槽位跳过物理手柄读取，写入 `VirtualPad`（摇杆/按键/命令字）。
3. `u_player_quest_modify_health` (`lib.rs`)：承伤倍率缩放 (`damage_taken_pct`)、锁 1 血触发倒地恢复 (`no_cart`)。
4. `u_player_quest_trigger_faint` (`lib.rs`)：兜底拦截 AI 槽位猫车回调，绝不消耗任务猫车。
5. `s_stage_trigger_area_transition` (`lib.rs`)：禁止 AI 踩换区线把真人玩家拉进读图黑屏。
6. `u_player_quest_dtor` (`lib.rs`)：任务结束/销毁时及时清空槽位与缓存引用，防止悬空指针。
7. `cequip_get_part_model` / `u_player_request_load_part_model` (`lib.rs`)：外观幻化与自定义模型加载修复。
8. `u_player_quest_load_command_tables` (`lib.rs`)：确保 AI 槽位正确装载武器招式表。
9. `u_player_quest_get_pouch_slot` / `u_player_quest_consume_pouch_item` / `s_item_modify_item` (`lib.rs`)：远程 AI（轻弩/重弩/弓）无限虚拟弹药/瓶子供应，不消耗玩家背包道具。
10. `s_enemy_is_player_untargetable` (`lib.rs`)：实现「允许吸引仇恨 / 不吸引怪物」动态开关，以及倒地恢复期间的免仇恨。
11. `s_camera_set_target` (`0x1891c`) & `u_quest_camera_update` (`0x21a90`) (`lib.rs`)：防止任务退场或游玩期间相机切到 P2/P3/P4。
12. `s_hit_apply_hunter_hit` (`0x178b00`) (`lib.rs`)：屏蔽 AI 猎人对玩家及其他 AI 的友伤（击飞/绊倒/炮击吹飞），不影响怪物攻击和玩家自爆桶。
13. `hud::install` (`hud.rs`)：将已生成的赖狩人排在随从猫之前写入 `party_list`，驱动左侧血条与头顶姓名板。
14. `box_menu::install` (`box_menu.rs`)：在家里与集会所准备区道具箱插入原生「传奇赖狩人」二级菜单（自动识别并避让 `0-mhgu-sdk` 的「扩展装备箱」行）。

### 3. 关键开发铁律（修改 Hook 时必看）
- **主线程守卫**：几乎所有游戏对象访问与 Hook 分支都必须先检查 `is_main_thread(base)`，避免资源异步加载线程误触全局 `SyncCell`。
- **禁止重入污染全局状态**：`legend-rasta-mod` 是 `#![no_std]` 单线程全局状态机（`SyncCell<RastaManager>`），在 Hook 调回 `original!(...)` 期间切勿持有 `&mut RastaManager` 跨过 `original!` 调用，防止递归重入导致未定义行为（UB）。
- **绝不把 AI 槽位长期置为 `isLocal = 1`**：除 `move` 模拟窗口外必须立即恢复原值，否则相机、HUD、道具栏、猫车结算都会错乱。
- **单人限定**：所有逻辑在多人联机房间中自动静默跳过，不干扰联机同步。

---

## 四、二次开发 / 新增 Feature 指南

### 场景 1：新增一位内置协助猎人 / 同伴预设
按以下 4 步即可完整接入（全部 17 位现有角色均可直接照抄）：
1. **注册角色数据（`src/presets.rs`）**：
   - 如有新战斗风格，在 `RastaRole` 枚举中添加新变体；
   - 编写 `pub fn preset_xxx() -> RastaLoadout`，填写 `weapon_type`、`weapon_id`、`ext_weapon_id`（可选）、`head_id..leg_id`、`gender`、`style`、`face`、`hair`、`body_appearance`（可选）。
2. **注册菜单与 INI 键名（`src/config.rs`）**：
   - 在 `SlotChoice` 枚举、`SlotChoice::ALL`、`SlotChoice::PICKER_ORDER`、`key_str()`、`display_name()`、`from_key()` 及 `apply_choice()` 中加入新角色。
   - **去重逻辑**：`box_menu.rs` 和 `config.rs` 已内置禁止重复出战检查，新加入 `SlotChoice` 会自动享受防重保护。
3. **准备 JSON 装备表（`mod-configs/table/equipment/`）**：
   - 遵循 ID 号段约定（见第五节），在 `armor/legend_rasta.json` 和对应 `weapon/wXX/legend_rasta.json` 添加条目，并把对应的 `.arc` 放进 `romfs/nativeNX/arc/rasta/<slug>/`。
4. **更新菜单项数常量（如需）**：
   - `box_menu.rs` 的第二级角色列表是动态按 `SlotChoice::PICKER_ORDER.len()` 滚动分页的，通常无需硬编码行数。

### 场景 2：新增武器 AI 或调整战斗策略
核心都在 `src/ai.rs`：
- **顶层状态机**：`IdleFollow`（非战斗宽松跟随+随机漫游）→ `Approach`（接敌走位）→ `Combat`（按 `RastaRole` 分派具体出招函数）→ `Support`（生命粉尘）→ `AreaFollow`（延迟换区跟随）→ `RecoverDown`（无猫车倒地恢复）。
- **开怪检测**：`EngagementTracker` 负责追踪「等待玩家先开怪」，玩家命中怪物/近身挥刀/受击后置位 engaged，怪物换区自动重置，确保不抢眠爆。
- **脱困看门狗**：`ai.rs` 内置坐标 `NaN`、长时卡死、异常垂直跌落（如熔岩岛跳台滞空）脱困逻辑，会自动把失联 AI 安全拉回玩家侧翼。
- **扩展武器 AI**：参考 `combat_tonfa_sdk`、`combat_magnet_spike_sdk`、`combat_accel_axe_sdk`，通过 `party::Sample` 控制摇杆、按键掩码与瞄准点。

### 场景 3：新增道具箱菜单开关并持久化到存档
1. 在 `src/config.rs` 的 `GlobalConfig` 与 `SquadSelection` 中新增字段，并在 INI 读取 (`parse_ini`) 和存档写入 (`save_squad_to_savedata` -> `<savedata>:/legend_rasta_squad.ini`) 中完成序列化/反序列化。
2. 在 `src/box_menu.rs` 中将 `OVERVIEW_ROWS` 加 1，并在编队总览渲染与按键处理 (`A` / `←` / `→`) 中加入对应行与中英文文案常量（注意同步适配 `crate::LANG_EN`）。

### 场景 4：基于 `0-mhgu-sdk` 接入更多扩展武器或极限风格
- `src/party.rs` 已完整封装 `mhgu::HunterPartyV1`（结构体 ABI 严格对齐 `super-wzk/mhgu-mods` 的 `crates/mhgu-sdk/src/hunter/party.rs`）。
- 只需在 `RastaLoadout` 设置 `ext_weapon_id`（及可选 `ext_style_id`），`equip.rs` 会在召唤时自动尝试 `party::prepare` + `party::spawn`，失败或旧版插件返回 `prepare_rejected` 时自动回退到原生 `(weapon_type, weapon_id, style)`。

---

## 五、ID 号段规范（避免与其他大型 Mod 冲突）

新增资产请统一落在 **`30001 ~ 39999`** 保留区间，避免与 MH4U-DE、MHXR 怪物包、边境武器包冲突：

| 类型 | 当前已占用范围 | 建议新增起始号 |
| :--- | :--- | :--- |
| 防具 ID & 防具 `model_id` | `30001 ~ 30017` | `30018+` |
| 武器 `model_id` | `30001 ~ 30014`, `30016`, `30017` | `30018+` |
| SDK 扩展武器 ID (`w16/w17/w18`) | `30013` (莱拉穿龙棍), `30014` (格拉汉姆磁斩锤), `30015` (李翔爆速斧) | `30018+` |
| 原生武器表 ID (`w00..w14`) | `252`（全部14原生类）, `253`（w02/w11 回退用） | `254+` |

---

## 六、日志调试与排障

运行 MHGU-Recomp 后查看游戏根目录 `log.txt`，过滤 `[legend_rasta]`：
- `[legend_rasta] initialized by zeph ...`：确认插件成功加载与 Hook 安装完成。
- `spawn slot=...`：确认各号位使用的预设、武器管线（原生 vs `HunterPartyV1`）及实际防具/武器 ID。
- `prepare_rejected`：表示目标扩展武器插件版本不支持 `HunterPartyV1`，插件已自动回退到原生武器载体。
- `combat_tick` / `rescue`：用于定位 AI 进入战斗的首次出招、坐标脱困与换区重定位。

---

## 七、署名说明

本项目原创作者为 **`zeph`**，欢迎下游开发者在此基础上进行二次开发、添加新角色/新 AI/新功能特性；对外分发衍生版本时请保留原作者署名信息。
