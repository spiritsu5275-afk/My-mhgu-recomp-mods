# 怪物猎人边境「苍辉（蒼輝 / リーチUP）」MHGU Recomp 开发文档

本开发包完整实现了《怪物猎人边境》（MHF-G / MHF-ZZ）的 **苍辉印记（`[片手]蒼輝剣`、`[槍]蒼輝槍`、`[大剣]蒼輝大剣`、`[太刀]蒼輝刀`、`[双剣]蒼輝双剣`、`[鎚]蒼輝鎚`）** 机制，并内置了完整的 6 档边境武器长度引擎。

> **SDK 上游参考**：凡涉及 `0-mhgu-sdk`（如 `EquipmentTraitV1`、扩展武器装备表、运行时钩子与兼容约定），请直接查阅 superwzk 的 GitHub 仓库：<https://github.com/super-wzk/mhgu-mods>（重点参考 `crates/mhgu-sdk/docs/` 与 `plugins/mhgu-sdk-runtime/docs/`）。

> **重要兼容性说明（针对 Recomp 1024 全局 Hook 上限）**：
> 本插件整合了 6 档武器长度引擎与苍辉全套机制，总共仅占用 **6 个纯整数 Hook**（零 VFP 浮点 ABI 风险）。
> **请直接用 `canghui.nro` 替代 `weapon_reach.nro`（不要同时加载两个 `.nro`）**，相对原有长度插件仅净增 **+1** 个 Hook；如果改用 `examples/sdk_trait_snippet.rs` 接入 `0-mhgu-sdk` 的 `EquipmentTraitV1`，更是可以做到 **5 个 Hook（净增 0）**。

---

## 一、边境原版机制还原清单

依据 MHF-ZZ 客户端 `mhfpac.bin` 原始词条与实机规则还原：

| 机制维度 | MHF-ZZ 原版规则 | 本开发包实现 |
|---|---|---|
| **长度档位提升** | 极短→短→中→长→极长，单枚 +1 档（最多叠加 3 枚，上限极长） | `ReachKind::apply_canghui(stacks)`，严格封顶 `VeryLong` |
| **排除规则** | 原版已是 **极长** 或 **特殊** 的武器不受苍辉加成 | 自动判定 `upgraded = false`：不改判定、不扣攻击、不触发蓝光 |
| **适用武器种** | 原版 6 近战（片手/枪/大剑/太刀/双剑/锤） | 默认 `ALLOW_ALL_MELEE_CLASSES = true` 支持全部 11 种近战，改为 `false` 即可严格锁定原版 6 种 |
| **物理模型 vs 实体判定** | 物理刀身不变长，靠拔刀缠绕的苍蓝气场延伸实际攻击判定与刀光 | 默认 `stretch_model: false`（刀身原长，判定与拖尾同步伸长）；也支持按武器设 `true` 同步拉伸模型 |
| **攻击力惩罚代价** | MHF-G 经典规则：真攻 `-1/14`（≈ `-7.14%`）；MHF-Z 后期：固定真攻 `-25`；多枚叠加**不重复扣攻** | `AttackPenalty::Ratio { num: 13, den: 14 }` / `Flat(25)` / `None` 可选；无论 `stacks` 为 1～3 均只扣一次，并在装备面板标红显示 |
| **拔刀苍蓝光辉 VFX** | 拔刀时武器缠绕蓝色光辉，收刀消失 | 支持 `AuraVfx::DrawGroup`（蓝光网格显隐）、`AuraVfx::Particle`（沿刀身多点发射 `.pel` 粒子）、`AuraVfx::Both` 三种模式 |
| **装备面板 UI** | 显示提升后的最终长度及苍辉标识 | 复用 Option C（LV 行 `group=0x11, part=4`），显示 `LV1 极长·苍` / `LV1 长·苍` / `LV1 中·苍` / `LV1 短·苍`，不污染武器名、不冲突双刀双属性 |

---

## 二、Hook 清单与内存偏移（MHGU 1.4）

全部 6 个 Hook 均为纯整数寄存器参数（ARMv7-A soft-float 安全），与 `cyan_sharpness.nro`、`composite_element.nro` **零偏移重叠**：

| 偏移 | 函数职责 | 作用维度 |
|---|---|---|
| `0x1696fc` | 玩家攻击碰撞展开 (`attack_expand`) | 维度 1：标记当前攻击所属猎人与有效长度档位（不影响受击框 `0x169c3c`） |
| `0x16de70` | 世界空间碰撞体求值 (`eval_shape_world`) | 维度 1：按升级后长度倍率拉伸胶囊/旋转柱/扫掠刀刃并执行极长根元无判定 (`deadzone`) |
| `0xE1FE4` | 装备面板与实战属性结算 (`equip_stat_calc`) | 维度 2：对激活苍辉的武器扣减 `calc+826` 攻击力并刷新 `calc+944` 红字标色（同时覆盖扩展武器与原版武器） |
| `0x307c8c` | 武器部件每帧更新 (`weapon_part_update`) | 维度 3：可选模型缩放 (`part+0x60`) + 拔刀蓝光 DrawGroup (`part+272`) / `.pel` 粒子调度 |
| `0x3267d0` | 粒子与刀光生成 (`particle_spawn`) | 维度 3：将武器挥砍刀光拖尾按 Property-30 (`proof+0x30`) 同步伸长到苍辉档位 |
| `0x58565c` | 装备详情页眉渲染 (`equip_detail_header`) | 维度 4：LV 行渲染 `LV{lv} 极长·苍` 等标签（覆盖装备详情/工房/强化/箱子/对比等 8 个界面） |

辅助原生调用地址（不占 Hook 槽）：
* `0xdf814`：读取装备槽位记录；`0x276278` + `0x1885b58`：获取本地猎人；`0x2864c4`：查询猎人技能激活状态（供苍辉珠扩展用）
* `0x2126a64` (`sResource`, DTI `0x1889fdc`) + `0x3268d8` / `0x3288c4` / `0x328900` / `0x326c78` / `0x32a400`：原生 `.pel` 加载、发射与停止
* `0xdb028` / `0x56e530` / `0x56e808`：读取武器等级与更新 GUI 文本可见性

---

## 三、目录结构与离线编译

```text
canghui-mod/
├── Cargo.toml                         # 独立无路径依赖（仅 mhgu-forge = "1.5.0"）
├── Cargo.lock
├── build.rs                           # NRO 链接脚本注入
├── link/                              # ARMv7-A NRO 段布局脚本
├── rust-toolchain.toml                # nightly 工具链
├── armv7a-none-eabi.json              # MHGU Recomp soft-float 目标规格
├── .cargo/config.toml
├── src/lib.rs                         # 苍辉 + 6 档长度完整源码
├── examples/
│   ├── ls_wk325_canghui_example.json  # 0-mhgu-sdk 内置 mhgu:particle 蓝光配置示例
│   └── sdk_trait_snippet.rs           # 可选：0 Hook 走 EquipmentTraitV1 的扣攻模板源码
├── prebuilt/canghui.nro               # 已编译验证的 Release NRO（含 NRO0 头）
└── DEVELOPER_GUIDE.md                 # 本文档
```

### 本地编译命令（Windows PowerShell）
```powershell
cd D:\MHGU\canghui-mod
$env:RUSTUP_TOOLCHAIN = $null
$env:CARGO_NET_OFFLINE = 'true'
cargo forge build --release
```
产物位于 `D:\MHGU\canghui-mod\canghui.nro`（部署时放入模组 `romfs\nativeNX\plugins\canghui.nro`，**同时移除旧版 `weapon_reach.nro`**）。

---

## 四、3 种快速接入方式

### 方式 A：在 `src/lib.rs` 的 `WEAPONS` 表直接登记武器（开箱即用）

武器分类 `equip_cat` 换算关系：`equip_cat = weapon_json_id + 7`（例如太刀 `weapon: 7` → `equip_cat::LS = 14`）：

```rust
// 1. 拔刀蓝光网格模式（最推荐、零运行时资源开销）：
//    在武器 MOD 里增加一层加算蓝色流光/光刃网格并分配到 draw_group = 2
WeaponEntry {
    cat: equip_cat::LS,
    id: 206,
    base: ReachProfile::frontier_model(ReachKind::Long),
    canghui: Some(CanghuiConfig::standard(AuraVfx::DrawGroup {
        group: 2,
        show_in_preview: false,
    })),
},

// 2. 拔刀蓝光 PEL 粒子模式（沿刀身多点持续发射）：
//    【极其重要】Frontier effect.bin bank 4105 编译为 MHGU PEL 时的 3 条硬性规则：
//    ① 命名空间必须在 `frontier_` 后只用小写字母+数字、**绝不能再含下划线**
//      （例如 `frontier_wh285` 或 `frontier_canghui`，不能用 `frontier_wh285_aura`！）
//      因为 `1-frontier-weapons` 的 `mhfz-sdk/src/effects/model.rs` 只匹配 `effect\frontier_<alnum>\...`；
//      若含第二个下划线，m13/m19/m37/m84 等 type-5 粒子网格会被跳过不渲染！
//    ② 依据 `mhfo-hd.dll @ 0xad19fd` 反编译实锤：边境原版拔刀苍辉常驻蓝光为
//      `effect.bin bank 4105` 的 `selectors 6..9`（`6 + tier`，使用 `m37/m84` 网格，挂武器骨骼）；
//      `selectors 2..5` 使用 `m13/m19` 网格。
//    ③ `canghui.nro` 已修复 `proof + 192` 挂点父指针：必须传 `part->vtable[+304](part)`
//      （`particle_parent(part)`），不能直接传裸 `part`！
WeaponEntry {
    cat: equip_cat::LS,
    id: 207,
    base: ReachProfile::frontier_model(ReachKind::Medium),
    canghui: Some(CanghuiConfig::mhfz_flat(AuraVfx::Particle {
        pel_path: b"effect\\frontier_canghui\\particles\0",
        selector: 0,
        joint: 0,
        offsets: &[[0.0, 0.0, 90.0], [0.0, 0.0, 175.0], [0.0, 0.0, 260.0]],
        interval_frames: 60.0, // >0 为短爆发循环；0.0 为常驻循环 PEL（收刀自动停止）
    })),
},
```

> **提示**：开发包预编译的 `canghui.nro` 默认对 `真寶刀・天叢雲劍 (LS id=206)` 开启了 `长 → 极长·苍` + `-1/14` 真攻示例（`AuraVfx::None`，因尚未放入自定义蓝色 `.pel`）；正式合并时按需把 `AuraVfx::None` 替换为你制作好的蓝光网格 group 或 `.pel` 路径，或者将不需要默认带苍辉的武器设为 `canghui: None`（保留原 6 档长度）。

### 方式 B：接入 `0-mhgu-sdk`（0 新增 Hook 方案）

如果你的主插件本身就依赖 `mhgu-sdk`：
1. **攻击力扣减**：直接把 `examples/sdk_trait_snippet.rs` 拷进主插件，在入口调用 `install_sdk_canghui_trait()`，即可在武器 JSON 中通过 `"traits": [{ "template": "frontier:canghui", "params": { "mode": "ratio", "num": 13, "den": 14 } }]` 扣减攻击力（**不需要再挂 `0xE1FE4` Hook**）。
2. **拔刀蓝光粒子**：直接在武器 JSON 的 `"effects"` 中挂载 `0-mhgu-sdk` 原生内置的 `"mhgu:particle"`（见 `examples/ls_wk325_canghui_example.json`，`"states": [1]` 表示仅拔刀态生效，同样 **0 新增 Hook**）。

### 方式 C：做成全武器通用的「苍辉珠 / 苍辉技能」

如果想还原边境“给任意武器打上苍辉印记/珠子即可生效”的体验：
1. 用 **partial `resident.arc`**（只包含 `table\decoData`、`table\skillTypeData` 及对应文本，不覆盖其他模组条目，可与《世界珠子》共存）新增一个「苍辉」技能（假设激活技能 ID 为 `S`）和对应「苍辉珠」；
2. 将 `src/lib.rs` 顶部的 `CANGHUI_SKILL_ID` 改为 `Some(S)` 并配置好 `SKILL_TRIGGER_CANGHUI`；
3. 重新编译后，**任意符合条件的近战武器（包括 GU 原版武器）** 只要配出该技能，即自动生效 `长度+1 + 扣攻 + 拔刀蓝光 + 面板「·苍」标记`，且依然无需新增任何 Hook！

---

## 五、合并进作者主 `.nro` 时的注意事项

1. **勿与 `weapon_reach.nro` 共存**：两者挂在相同的 5 个长度偏移上，合并后保留一份即可。
2. **与 `cyan_sharpness.nro` / `composite_element.nro` 完美共存**：三者 Hook 偏移完全互斥，合并进同一个主插件时只需按模块合并 `#[forge::entry]` 中的 `install_hook!` 即可。
3. **穿龙棍 / 磁斩锤说明**：`0x1696fc` / `0x16de70` 覆盖全部 11 种 GU 原生近战武器；穿龙棍（w17）和磁斩锤（w16）由 `1-frontier-weapons` 插件自定义动作/判定驱动，如需对二者加苍辉，直接在 `1-frontier-weapons` 的对应武器控制器里复用 `ReachKind::apply_canghui` 与 `AttackPenalty::apply` 即可。
