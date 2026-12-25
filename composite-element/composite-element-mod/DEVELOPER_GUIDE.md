# 边境复合属性（Composite Element）MHGU Recomp 开发与合并手册

本开发包提供 **怪物猎人边境（MHF-ZZ）复合属性系统** 在 **MHGU Recomp（GU 1.4）** 中的完整 Rust Forge 插件源码、编译配置、逆向地址文档以及示范配置（`真寶刀・天叢雲劍 / ls_wk325` 奏属性）。

插件默认以独立文件 `composite_element.nro` 运行，且**与 `cyan_sharpness.nro` 及 `0-mhgu-sdk` 零地址重叠、零冲突**；你也可以按第 6 节将其直接作为子模块合并进现有 `.nro` 插件。

> **SDK 上游参考**：凡涉及 `0-mhgu-sdk`（装备表、属性/伤害服务、武器注册与运行时钩子），请直接查阅 superwzk 的 GitHub 仓库：<https://github.com/super-wzk/mhgu-mods>（重点参考 `crates/mhgu-sdk/docs/` 与 `plugins/mhgu-sdk-runtime/docs/`）。

---

## 1. 开发包目录结构

```text
composite-element-mod/
├── DEVELOPER_GUIDE.md                     # 本文档（原理、地址表、扩展与合并指南）
├── Cargo.toml                             # Forge 插件清单（crate-type = ["cdylib"]）
├── Cargo.lock                             # 离线依赖锁文件（mhgu-forge 1.5.0）
├── build.rs                               # 链接脚本配置
├── rust-toolchain.toml                    # Rust nightly 工具链固定文件
├── armv7a-none-eabi.json                  # Switch 32-bit 目标规格（soft float ABI）
├── .cargo/config.toml                     # build-std + 目标配置
├── link/switch32.ld                       # Switch32 NRO 链接脚本
├── src/lib.rs                             # 完整插件源码（含全部 13 种复合属性配方）
├── composite_element.nro                  # 已编译成品（NRO0，24,576 B）
└── sample_mod_files/
    └── romfs/nativeNX/
        ├── plugins/composite_element.nro  # 可直接放入 mod 的插件路径
        └── table/equipment/weapon/w07/ls_wk325.json  # 真寶刀・天叢雲劍「奏 150」配置示例
```

---

## 2. 核心实现原理

### 2.1 复用 MHGU 原生多属性命中管线
逆向 MHGU 1.4（`exefs/main`）发现，游戏自身的近战/攻击命中结算函数 **`hit_main` (`0x176ad0`)** 与 **`hit_alt` (`0x173a24`)** **原生就是按 5 属性位掩码循环累加计算属性伤害的**：

- 命中对象 `hit + 0x48` 存放属性位掩码（`u32`），`hit + 0x50` 存放武器属性值（`u16`）。
- 引擎按**严格固定顺序**逐位检查 `hit + 0x48`：
  1. `0x0010` — 火（读取怪物肉质 `hitzone + 0x3`）
  2. `0x0020` — 水（读取怪物肉质 `hitzone + 0x4`）
  3. `0x0200` — 雷（读取怪物肉质 `hitzone + 0x5`）
  4. `0x0040` — 冰（读取怪物肉质 `hitzone + 0x6`）
  5. `0x0080` — 龙（读取怪物肉质 `hitzone + 0x7`）
- 每次命中都会对每个置位属性调用 `0x173944(mgr, target, hz_byte)`（原函数体仅 `mov r0, r2; bx lr`），随后将 5 个属性的 `elem_val * (ret / 100.0)` **全部相加**，再统一乘以：
  - 斩味属性倍率（**自动兼容空斩 1.35×**）；
  - 属性会心（技能 `0x95`）；
  - 其他全局伤害修正。

### 2.2 按边境百分比缩放肉质 + 优势属性特效（VFX）
1. **进入 `hit_main` / `hit_alt` 时**：
   - 验证命中为有效玩家属性攻击（跳过 `hit+0x3a == 0x42`、`hit+0x6d != 1`、`hit+0x50 == 0`、跳过位 `0x208000` 及非属性攻击，因此**龙属性异常、踢腿、爆弹等会自动抑制**）。
   - 通过 `vtable[0x1b4](actor, 0x300) == 1` 确认攻击者是 `uPlayer`（绝不会误解引用怪物/随从内存），调用 `0xdf814(*(actor + 0x13c4) + 4, 0)` 取出武器记录 `cEquipRecord`，匹配 `(cat, id)`。
   - 若命中注册表，将 `hit + 0x48` 的属性位替换为复合属性的组合掩码（例如奏 = `0x0020 | 0x0040`），同时激活 `ACTIVE_HIT` 状态机。
2. **在 `0x173944` (`hitzone_elem_pass`) 中**：
   - 按固定顺序（火→水→雷→冰→龙）依次消费每个非零成分，返回四舍五入缩放后的等效肉质：
     $$\text{eff\_hz} = \left\lfloor \frac{\text{hz} \times \text{ratio\_pct} + 50}{100} \right\rfloor$$
   - 同步记录 `score = hz * ratio_pct` 最高的成分位 `best_bit`（平局取靠前的第一主属性）。
   - **当消费到最后一个有效成分时**：
     - 立即关闭 `state.active = false`（确保 `hit_main` 末尾 `0x177f34` / `hit_alt` 末尾 `0x174834` 的第 6 次 `0x173944` 调用完全透传不受干扰）；
     - 立即将 `hit + 0x48` 的属性位改写为 **仅包含 `best_bit`**。
   - 随后引擎调用 `hit_vfx` (`0x1798cc`) 时，读取 `hit + 0x48` 就会自动播放**当前部位优势属性的打击特效**（例如奏属性打弱冰部位出冰特效，打弱水部位出水特效），**完全无需 Hook 带硬浮点 `s0/s1` 参数的 `0x1798cc`**！
3. **退出 `hit_main` / `hit_alt` 时**：
   - 通过 RAII `HitGuard::drop` 无条件恢复 `hit + 0x48` 原始位掩码及前序状态。

### 2.3 UI 属性名称显示
- Hook `0x586574`（装备详情 / 状态 / 对比）和 `0x58801c`（装备箱 / 加工屋 / 生产强化单槽渲染）。
- 原函数渲染完成后，若 `record` 匹配复合属性武器，直接调用游戏原生文本设置接口 `0x56e808(panel, group, name_part, cstr)`，将属性名（如 `水`）替换为对应复合属性 UTF-8 名称（如 `奏`），**保留原版颜色、对齐与数值对比高亮**。

---

## 3. 全部 13 种边境复合属性配方表

`src/lib.rs` 的 `CompositeKind` 已内置 MHF-ZZ 全部 13 种复合属性，直接可用：

| MHF-ZZ ID | Rust 枚举 (`CompositeKind`) | UI 显示名 | 火 (`0x10`) | 水 (`0x20`) | 雷 (`0x200`) | 冰 (`0x40`) | 龙 (`0x80`) | JSON 推荐基底 `element` |
| :---: | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| 6 | `Flame` | 炎 | 70% | — | — | — | 70% | `1` (火) |
| 7 | `Light` | 光 | 70% | — | 70% | — | — | `1` (火) 或 `3` (雷) |
| 8 | `Thunderpole` | 雷極 | — | — | 70% | — | 70% | `3` (雷) |
| 9 | `Tenshou` | 天翔 | 30% | 100% | 70% | — | — | `2` (水) |
| 10 | `Okiko` | 熾凍 | 80% | — | — | 80% | 40% | `1` (火) 或 `4` (冰) |
| 11 | `BlackFlame` | 黒焔 | 50% | — | — | — | 150% | `5` (龙) |
| **12** | **`Kanade`** | **奏** | — | **100%** | — | **100%** | — | **`2` (水)** |
| 13 | `Darkness` | 闇 | — | — | — | 80% | 80% | `4` (冰) 或 `5` (龙) |
| 14 | `CrimsonDemon` | 紅魔 | 150% | — | — | — | 50% | `1` (火) |
| 15 | `Wind` | 風 | — | — | 80% | 80% | — | `3` (雷) 或 `4` (冰) |
| 16 | `Sound` | 響 | — | 100% | — | — | 100% | `2` (水) |
| 17 | `BurningZero` | 灼零 | 125% | — | — | 125% | — | `1` (火) |
| 18 | `EmperorsRoar` | 皇鳴 | — | — | 150% | — | 50% | `3` (雷) |

> **提示**：武器 JSON 的 `"element"` 字段必须是 `1..=5`（火/水/雷/冰/龙）之一，这样 MHGU 才会为攻击生成元素位掩码并读取 `element_value`；对应属性的「X属性攻击强化」技能与「属性攻击强化」也会自然生效。

---

## 4. MHGU 1.4 逆向地址与 Hook ABI 表

所有地址均为 **MHGU 1.4 (`exefs/main`)** 相对 `.text` 基址（`forge::mem::text_addr()`）偏移，前 8 字节均已验证无 PC-relative 指令，且全为纯整数寄存器/栈参数（兼容 `armv7a-none-eabi.json` 的 `soft` float ABI）：

### 4.1 插件 Hook 列表（共 5 个）

| 偏移 | 函数职责 | 入口指令 | Rust 签名（纯整数 ABI） | 与 `cyan_sharpness` 冲突？ |
| :--- | :--- | :--- | :--- | :---: |
| `0x176ad0` | `hit_main`（主攻击命中结算） | `stmdb sp!, {r4..r11,lr}; sub sp, #4` | `fn(a0, hit, a2, a3, a4, a5, a6, a7: u32)` | 无 |
| `0x173a24` | `hit_alt`（备用攻击命中结算） | `stmdb sp!, {r4..r11,lr}; sub sp, #4` | `fn(a0, hit, a2, a3, a4, a5, a6: u32)` | 无 |
| `0x173944` | `hitzone_elem_pass`（单属性肉质透传） | `mov r0, r2; bx lr` | `fn(mgr, target, hz: u32) -> u32` | 无 |
| `0x586574` | `equip_elem_ui`（装备详情/状态/对比属性 UI） | `stmdb sp!, {r4..r11,lr}; sub sp, #0x44` | `fn(panel, record, cmp_rec, slot0_desc, slot1_desc: u32)` | 无 |
| `0x58801c` | `equip_elem_single_ui`（装备箱/加工屋属性 UI） | `stmdb sp!, {r4..r11,lr}; sub sp, #0xc` | `fn(panel, record, cmp_rec, desc, slot: u32)` | 无 |

### 4.2 内部调用的引擎函数与关键结构偏移

| 偏移 / 字段 | 含义与签名 |
| :--- | :--- |
| `0xdf814` | `get_equip_slot(equip_mgr: u32, slot: u32) -> cEquipRecord*`（玩家主武器 `equip_mgr = *(actor + 0x13c4) + 4, slot = 0`） |
| `0x56e808` | `gui_set_text(panel: u32, group: u32, part: u32, utf8_cstr: *const u8)` |
| `cEquipRecord + 0x04` | `u16 & 0x1f` = `equip_category`（见第 4.3 节） |
| `cEquipRecord + 0x06` | `u16` = 武器 `id`（与 JSON 中 `"id"` 一致） |
| `slot_desc` (`0x586574` / `0x58801c`) | `{ group: u32 (+0x0), label_part: u16 (+0x4), name_part: u16 (+0x6), val_part: u16 (+0x8) }` |
| `actor` 玩家判定 | `vtable = *(actor + 0x0)`，`vtable[0x1b4](actor, 0x300) == 1` |
| `hit` 关键字段 | `+0x0c / +0x70` 攻击者（由 `+0x10 / +0x6e` 决定）、`+0x3a` 攻击类型、`+0x48` 属性位掩码、`+0x50` 属性值 `u16`、`+0x6d` 有效标记 |

### 4.3 武器 `equip_category` 对照表（`cat = weapon + 7`）

验证自 `0x13c208` 跳表与 `mhgu-sdk-runtime`：

| JSON `"weapon"` | 武器种 | `equip_cat` 常量 | 数值 |
| :---: | :--- | :--- | :---: |
| `0` | 大剑 (GS) | `equip_cat::GS` | `7` |
| `1` | 片手剑 (SnS) | `equip_cat::SNS` | `8` |
| `2` | 大锤 (Hammer) | `equip_cat::HAMMER` | `9` |
| `3` | 长枪 (Lance) | `equip_cat::LANCE` | `10` |
| `4` | 重弩 (HBG) | `equip_cat::HBG` | `11` |
| `6` | 轻弩 (LBG) | `equip_cat::LBG` | `13` |
| **`7`** | **太刀 (LS)** | **`equip_cat::LS`** | **`14`** |
| `8` | 斩斧 (SA) | `equip_cat::SA` | `15` |
| `9` | 铳枪 (GL) | `equip_cat::GL` | `16` |
| `10` | 弓 (Bow) | `equip_cat::BOW` | `17` |
| `11` | 双剑 (DB) | `equip_cat::DB` | `18` |
| `12` | 狩猎笛 (HH) | `equip_cat::HH` | `19` |
| `13` | 操虫棍 (IG) | `equip_cat::IG` | `20` |
| `14` | 盾斧 (CB) | `equip_cat::CB` | `21` |

> **注**：若后续要给 `0-mhgu-sdk` 的自定义武器种（如 `w16` 磁斩锤、`w17` 穿龙棍）加复合属性，只需查看它们在 `cEquipRecord` 中实际使用的 `cat`（例如穿龙棍基于双剑/片手扩展或自定义 `cat`），或改由武器 `id` / SDK 回调识别即可。

---

## 5. 如何为新武器添加复合属性

只需 **2 步**：

### 步骤 1：在 `src/lib.rs` 注册武器
在 `COMPOSITE_WEAPONS` 数组中追加一条记录：

```rust
const COMPOSITE_WEAPONS: &[CompositeWeapon] = &[
    // 真寶刀・天叢雲劍 (w07, id=206) -> 奏 (100%水 + 100%冰)
    CompositeWeapon {
        cat: equip_cat::LS,
        id: 206,
        kind: CompositeKind::Kanade,
    },
    // 示例：给某把 id=210 的大剑加上「熾凍」(80%火 + 80%冰 + 40%龙)
    // CompositeWeapon {
    //     cat: equip_cat::GS,
    //     id: 210,
    //     kind: CompositeKind::Okiko,
    // },
];
```

### 步骤 2：在武器 JSON 中配置基底属性与数值
在对应的武器 JSON（参考 `sample_mod_files/.../ls_wk325.json`）：
- 在装备对象顶层设置 `"element"`（`1`=火, `2`=水, `3`=雷, `4`=冰, `5`=龙）；
- 在 `levels[i]` 中设置 `"element_value"`（如按边境 `÷10` 换算或自定义平衡数值；后续调数值**只需改 JSON，无需重新编译插件**）。

```json
{
  "id": 206,
  "element": 2,
  "levels": [
    {
      "attack": 304,
      "affinity": 25,
      "slots": 3,
      "element_value": 150,
      "sharpness_type": 153,
      "sharpness_level": 8
    }
  ]
}
```

---

## 6. 如何合并进现有插件（例如 `cyan_sharpness.nro`）

本插件与 `cyan_sharpness.nro` 没有任何 Hook 地址或全局符号重叠，合并只需 3 分钟：

1. 将本包的 `src/lib.rs` 复制到你的项目作为 `src/composite_element.rs`（移除顶部的 `#![no_std]` 和底部的 `#[forge::entry] fn start()`）。
2. 在 `src/composite_element.rs` 暴露一个安装函数：
   ```rust
   pub fn install(base: usize) {
       forge::install_hook!(base, hit_main);
       forge::install_hook!(base, hit_alt);
       forge::install_hook!(base, hitzone_elem_pass);
       forge::install_hook!(base, equip_elem_ui);
       forge::install_hook!(base, equip_elem_single_ui);
       forge::log::prelude::error!(
           "[composite_element] initialized: weapons={}",
           COMPOSITE_WEAPONS.len()
       );
   }
   ```
3. 在你主插件（如 `cyan_sharpness`）的 `src/lib.rs` 中：
   ```rust
   mod composite_element;

   #[forge::entry]
   fn start() {
       let base = forge::mem::text_addr();
       // ... 你原有的 cyan_sharpness / wk325_form 初始化与 Hook ...
       composite_element::install(base);
   }
   ```
4. 合并后删除旧的独立 `composite_element.nro`，避免两个 `.nro` 对同一地址重复装 Hook。

---

## 7. 编译与部署

### 环境要求
- Rust `nightly`（见 `rust-toolchain.toml`）+ `rust-src` 组件
- `cargo-forge`（MHGU Recomp Forge 构建工具）
- Windows 下需要 Visual Studio C++ Build Tools（用于编译 proc-macro 构建脚本的 `link.exe`）

### 编译命令（PowerShell）
```powershell
Set-Location D:\MHGU\composite-element-mod
$env:RUSTUP_TOOLCHAIN = $null
$env:CARGO_NET_OFFLINE = 'true'   # 离线编译（依赖已缓存时）
cargo forge build --release
```

编译成功后输出 `composite_element.nro`，复制到 Mod 目录的 `romfs\nativeNX\plugins\composite_element.nro` 即可。

---

## 8. 验证与后续可扩展方向

- **日志验证**：启动游戏后检查 `log.txt`，出现 `[composite_element] initialized: weapons=1 (...)` 即表示加载成功。
- **战斗验证**：
  - 装备 `真寶刀・天叢雲劍`，查看装备详情/加工屋显示 `奏 150`。
  - 攻击弱水部位出**水特效**，攻击弱冰部位出**冰特效**，双弱水冰部位叠加两份属性伤害并享受空斩 1.35× 属性倍率。
- **可选扩展**：
  1. **动态配置表**：若不想每加一把武器都改 Rust 重编译，可与 `0-mhgu-sdk` 的自定义 `effects` 模板联动（类似 `cyan:wk325_form`），在装备加载时把 `(cat, id, kind)` 动态写入静态表。
  2. **双异常/属性+异常（如 `wk325` 原版副麻痹 35）**：原生太刀仅有单一属性槽；如需还原边境「复合属性 + 副异常」，可在 `hit_main` 命中后直接调用怪物异常积蓄函数追加麻痹积蓄值。
  3. **多界面补全**：当前已覆盖最常用的 `0x586574`（装备详情/状态对比）与 `0x58801c`（装备箱/加工屋）；如需在猎人状态总览 (`0x5ebfb8`) 或装备箱右侧预览 (`0x5a582c`) 也显示复合属性名，可按同样方式拦截对应面板的 `0x56ea08` 文本设置调用。
