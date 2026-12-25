# 边境武器长度机制（Weapon Reach / リーチ）MHGU Recomp 开发与合并手册

本开发包提供 **怪物猎人边境（MHF-ZZ）武器长度机制（全 6 档 + 四维度完整实现）** 在 **MHGU Recomp（GU 1.4）** 中的完整 Rust Forge 插件源码、编译配置、逆向地址文档以及示范配置（`真寶刀・天叢雲劍 / ls_wk325` リーチ：長）。

本插件与 `0-mhgu-sdk`、`cyan_sharpness.nro` 及 `composite_element.nro` **全部 Hook 地址零重叠**，可直接并排运行，也可按第 6 节合并进你自己的主插件。

> **SDK 上游参考**：凡涉及 `0-mhgu-sdk`（扩展武器装备表、碰撞/伤害服务、部件挂点与运行时钩子），请直接查阅 superwzk 的 GitHub 仓库：<https://github.com/super-wzk/mhgu-mods>（重点参考 `crates/mhgu-sdk/docs/` 与 `plugins/mhgu-sdk-runtime/docs/`）。

---

## 1. 开发包目录结构

```text
weapon-reach-mod/
├── DEVELOPER_GUIDE.md                     # 本文档（原理、全6档参数、四维度逆向地址、扩展与合并指南）
├── Cargo.toml                             # Forge 插件清单（crate-type = ["cdylib"]）
├── Cargo.lock                             # 离线依赖锁文件（mhgu-forge 1.5.0）
├── build.rs                               # 链接脚本配置
├── rust-toolchain.toml                    # Rust nightly 工具链固定文件
├── armv7a-none-eabi.json                  # Switch 32-bit 目标规格（soft float ABI）
├── .cargo/config.toml                     # build-std + 目标配置
├── link/switch32.ld                       # Switch32 NRO 链接脚本
├── src/lib.rs                             # 完整插件源码（全 6 档 + 4 维度）
├── weapon_reach.nro                       # 已编译成品（NRO0，24,576 B）
└── sample_mod_files/
    └── romfs/nativeNX/
        └── plugins/weapon_reach.nro       # 可直接放入 mod 的插件路径
```

---

## 2. 全 6 档边境长度类型与默认参数（对照 `mhfdat.bin +0x1c`）

`src/lib.rs` 的 `ReachKind` + `ReachProfile` 完整覆盖 MHF-ZZ 全部 6 种长度类型：

| `mhfdat` ID | Rust 枚举 (`ReachKind`) | UI 标识 | 长度倍率 (`length_mult`) | 根元盲区 (`deadzone_frac`) | 半径倍率 (`radius_mult`) | 刀光倍率 (`trail_scale_z`) | 机制说明 |
| :---: | :--- | :---: | :---: | :---: | :---: | :---: | :--- |
| `0` | `Medium` | *(无)* | `1.00×` | `0.00` | `1.00×` | `1.00×` | 标准长度 |
| `1` | `Short` | `LV1 短` | `0.80×` | `0.00` | `0.95×` | `0.80×` | 缩短约 20%，精准打弱点、少误伤队友 |
| `2` | `VeryShort` | `LV1 极短` | `0.62×` | `0.00` | `0.88×` | `0.62×` | 必须贴身命中的极短武器 |
| **`3`** | **`Long`** | **`LV1 长`** | **`1.25×`** | **`0.00`** | **`1.00×`** | **`1.25×`** | **延长 25%，无根元盲区（如 `真寶刀・天叢雲劍`）** |
| `4` | `VeryLong` | `LV1 极长` | `1.50×` | **`0.38`** | `1.00×` | `1.50×` | **延长 50% + 边境经典「根元无判定」贴身盲区** |
| `5` | `Special` | `LV1 特殊` | 自定义 | 自定义 | 自定义 | 自定义 | 通过 `ReachProfile::special(...)` 为特殊武器逐把定制 |

### 两种模型预设构造器
- **`ReachProfile::frontier_model(kind)`**：用于**从边境移植的武器模型**（例如 `wk325` 真宝刀模型本身已经按“长”建模），保持 `model_scale_z = 1.0` 避免二次拉长，同时启用判定长度 + 刀光同步 + UI 标识。
- **`ReachProfile::scaled_vanilla_model(kind)`**：用于**基于 MHGU 原版模型改长度的武器**，额外将 `model_scale_z` 设为 `length_mult`，让 3D 模型沿刀身轴与判定/刀光同步伸缩。
- **`ReachProfile::special(...)`**：7 参数完全自定义（判定长度、盲区比例、判定半径、模型 X/Y、模型 Z、刀光 X/Y、刀光 Z）。

---

## 3. 四个维度的底层原理与逆向地址

全部地址均基于 **MHGU 1.4 (`exefs/main`)**，所有 5 个 Hook 均已验证为**纯整数寄存器 ABI**（无 VFP `s0/s1` 参数）且入口前 8 字节无 PC-relative 指令。

### 维度 1：攻击判定长度 & 极长根元盲区（`0x1696fc` + `0x16de70`）
- **`0x1696fc` (`attack_expand(contact: u32) -> u32`)**：
  - 仅在每帧展开**攻击接触体**时调用，不经过受击箱（`0x169c3c`）；
  - 严格过滤 `contact + 0x10 == 0`（玩家本体攻击）并校验 `vtable[0x1b4](actor, 0x300) == 1`，因此怪物攻击、随从攻击、玩家受击箱、道具/爆弹绝不会受影响。
- **`0x16de70` (`eval_shape_world(mgr, actor, desc, out_shape) -> u32`)**：
  - 读取临时栈结构 `desc` 中的局部 `HTS` 几何信息并按需修改（不污染共享 `rHitShape` 资源）：
    - 跳过 `joint0 == 0xff / 0x3e9 / 0x3f2`（猎人根节点冲击波、狩技气浪、踢腿等非刀身判定）；
    - **`kind = 1 / 2`（胶囊/圆柱：大剑、片手、大锤、太刀、斩斧、双剑、狩猎笛）**：沿手部原点缩放 `p0 (+0x10)` 与 `p1 (+0x20)`（大剑/太刀的 3 段刀根/刀腹 1.05× 甜区/刀尖会整体无缝拉伸，无断层）；
    - **`kind = 3`（带朝向圆柱：长枪、铳枪、操虫棍、盾斧）**：保持 `+0x10..0x18` 欧拉朝向不动，只缩放 `z_start (+0x20)` 与 `z_end (+0x28)`；
    - **`kind = 5`（扫掠长度包络：太刀、双剑、操虫棍）**：缩放长度值 `p1.x (+0x20)`；
    - **`kind = 0`（挂手球体）**：缩放中心偏移 `p0 (+0x10)` 与半径 `radius (+0x08)`。
  - **极长根元盲区 (`deadzone_cm = base_blade_cm(cat) * length_mult * deadzone_frac`)**：
    - 整段落在盲区内的胶囊（如极长大剑/太刀的刀根段 `s=1`）直接 `return 0`，`0x1706a8` 安全跳过；
    - 跨越盲区边界的胶囊自动把起点 `p0`（或 `z_start`）插值裁切前移到盲区外沿。

### 维度 2：3D 武器模型长度缩放（`0x307c8c`）
- **`0x307c8c` (`weapon_part_update(part: u32)`)**：
  - 由 `0x28ebb8` 每帧分别对主手武器（`actor + 0x23a0`）与副手武器（`actor + 0x23a4`）调用；
  - 当武器配置的 `model_scale_xy != 1.0 || model_scale_z != 1.0` 时，直接写入 `part + 0x60`（`mScale: [f32; 3]`），幂等更新，绝不累乘漂移；
  - 若为 `frontier_model(...)`（`1.0`），完全不触碰 `part + 0x60`，保留原模型比例及自定义特效动画（如 `cyan:wk325_form`）。

### 维度 3：挥砍刀光拖尾 VFX 长度同步（`0x3267d0`）
- **`0x3267d0` (`particle_spawn(mgr, unit, id, a3, selector, a5) -> u32`)**：
  - 检查新生成粒子 `unit + 0x80`（`proof`）：当 `anchor_mode (+12) == 2`（骨骼绑定）且 `parent (+192)` 为本地猎人（`0x1885b58 -> 0x276278`）的手部骨骼（`joint 8` 左手 / `12` 右手）或直接绑定在主/副手武器部件（`actor + 0x23a0 / 0x23a4`）上时；
  - 通过 MHGU 原生 **Property 30 缩放位**（`proof + 0x04 |= 1 << 30`，`proof + 0x30 = [sx, sy, sz]`，由引擎 `0x31c3a8` 自动乘算）同步拉伸或缩短挥砍刀光与武器粒子。

### 维度 4：装备面板 LV 行长度显示（`0x58565c`，方案 C）
- **`0x58565c` (`equip_detail_header(panel: u32, record: u32)`)**：
  - 覆盖全部 8 处装备面板头部（装备详情、加工屋、生产/强化、装备箱、对比、状态界面）；
  - 调用原生 `0xdb028(record)` 获取武器当前等级 `lv`，隐藏独立的右对齐等级数字位（`0x56e530(panel, 0x11, 7, 0)`），在左对齐的 LV 栏（`group=0x11, part=4`）直接写入 `LV{lv} 极短/短/长/极长/特殊`（`0x56e808`）；
  - 保持武器标题完全干净，且哪怕**双剑同时占满两行属性（如水 + 麻痹）也完全零冲突**；紧凑排版确保即便 `LV10 极长` 也绝不触碰右侧 `属性` 标签。

---

## 4. Hook 地址总表与零冲突确认

| 偏移 | 职责 | `0-mhgu-sdk` 冲突？ | `cyan_sharpness` 冲突？ | `composite_element` 冲突？ |
| :--- | :--- | :---: | :---: | :---: |
| `0x1696fc` | 玩家攻击接触体展开 | 无 | 无 | 无 |
| `0x16de70` | 世界坐标碰撞体生成 | 无 | 无 | 无 |
| `0x307c8c` | 主/副手武器模型姿态更新 | 无 | 无 | 无 |
| `0x3267d0` | 骨骼绑定刀光/武器粒子生成 | 无 | 无 | 无 |
| `0x58565c` | 装备详情/加工屋/装备箱标题栏 | 无 | 无 | 无 |

---

## 5. 如何注册新武器

编辑 `src/lib.rs` 的 `REACH_WEAPONS` 数组即可（`cat = weapon_json + 7`）：

```rust
const REACH_WEAPONS: &[ReachWeapon] = &[
    // 1. 边境移植模型（模型本身已带长度，只需改判定+刀光+UI）
    ReachWeapon {
        cat: equip_cat::LS, // weapon: 7
        id: 206,            // 真寶刀・天叢雲劍 (リーチ：長)
        profile: ReachProfile::frontier_model(ReachKind::Long),
    },
    // 2. 边境极长模型（1.50x + 根元贴身盲区）
    // ReachWeapon {
    //     cat: equip_cat::LS,
    //     id: 207,
    //     profile: ReachProfile::frontier_model(ReachKind::VeryLong),
    // },
    // 3. MHGU 原版模型改长度（3D 模型一起伸缩）
    // ReachWeapon {
    //     cat: equip_cat::GS,
    //     id: 10,
    //     profile: ReachProfile::scaled_vanilla_model(ReachKind::VeryShort),
    // },
    // 4. 边境「特殊」长度（全 7 参数自定义）
    // ReachWeapon {
    //     cat: equip_cat::HAMMER,
    //     id: 201,
    //     profile: ReachProfile::special(1.30, 0.30, 1.20, 1.0, 1.0, 1.15, 1.30),
    // },
];
```

> **武器 `equip_cat` 速查**：`GS=7, SnS=8, Hammer=9, Lance=10, HBG=11, LBG=13, LS=14, SA=15, GL=16, Bow=17, DB=18, HH=19, IG=20, CB=21`。

---

## 6. 合并进你自己的主插件（可选）

如果不想放多个独立 `.nro` 文件，可以把 `src/lib.rs` 复制为你工程的 `src/weapon_reach.rs`（去掉顶部 `#![no_std]` 和底部 `#[forge::entry]`），暴露一个安装函数：

```rust
pub fn install(base: usize) {
    forge::install_hook!(base, attack_expand);
    forge::install_hook!(base, eval_shape_world);
    forge::install_hook!(base, weapon_part_update);
    forge::install_hook!(base, particle_spawn);
    forge::install_hook!(base, equip_detail_header);
    forge::log::prelude::error!(
        "[weapon_reach] initialized: weapons={} (all 6 tiers + 4 dimensions active)",
        REACH_WEAPONS.len()
    );
}
```

然后在你主插件的 `#[forge::entry]` 中调用 `weapon_reach::install(base);`，并删除独立的 `weapon_reach.nro` 即可。

---

## 7. 编译命令

```powershell
Set-Location D:\MHGU\weapon-reach-mod
$env:RUSTUP_TOOLCHAIN = $null
$env:CARGO_NET_OFFLINE = 'true'
cargo forge build --release
```

输出 `weapon_reach.nro`，放入 Mod 的 `romfs\nativeNX\plugins\` 目录即可生效。启动后检查 `log.txt` 中是否出现 `[weapon_reach] initialized: weapons=1 (all 6 tiers + 4 dimensions active)`。
