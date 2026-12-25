# MHGU Recomp 边境空斩（空色斩味 / Cyan Sharpness）开发与合并指南

本项目为 **Monster Hunter Generations Ultimate Recomp（MHGU 1.4）** 实现了来自《怪物猎人边境（MHF-ZZ）》的第 8 阶斩味——**空斩（空色斩味，Tier 7）**，采用纯 Forge `.nro` 插件方式运行，不修改游戏本体、不修改 `0-mhgu-sdk`、与原版 14 种武器及自定义武器（穿龙棍、磁斩斧、加速斧等）完全兼容。

> **SDK 上游参考**：凡涉及 `0-mhgu-sdk`（扩展武器装备面板、工房/商店渲染路径、伤害/弹刀接口与运行时钩子），请直接查阅 superwzk 的 GitHub 仓库：<https://github.com/super-wzk/mhgu-mods>（重点参考 `crates/mhgu-sdk/docs/` 与 `plugins/mhgu-sdk-runtime/docs/`）。

---

## 一、核心效果与设计规格

| 项目 | 当前设定 | 可调整位置 |
|---|---|---|
| 斩味阶数 | `grade == 7`（原版 0~6 为红/橙/黄/绿/蓝/白/紫） | `src/lib.rs` |
| 物理倍率 | **1.50x**（原版紫斩 1.39x） | `RAW_SHARP_8[7]` |
| 属性倍率 | **1.35x**（原版紫斩 1.20x） | `ELEM_SHARP_8[7]` |
| 斩味甜点表 | 扩展至 `8x6`，第 7 行同绿斩以上 `[1.0, 1.0, 1.0, 1.0, 1.05, 0.3]` | `SWEETSPOT_8X6[7]` |
| 真心眼效果 | 空斩期间：**永不弹刀**（全 14 原版武器 + `0-mhgu-sdk` 自定义武器），命中品质 `0 -> 2`，且**免除弹刀 2 倍耗斩**（保持正常 1 倍消耗） | `has_skill` / `hunter_hit` / `alternate_hit` / `consume_sharpness` |
| 视觉颜色 | 边境原版冰青色 **`#86F4F4`**（`RGB 134, 244, 244`，自动探测引擎 ABGR/ARGB 字节序） | `CYAN_R / CYAN_G / CYAN_B` |
| 战斗 HUD | `hud0.gui` `Anm_sharp` 驱动白斩底图动画并保留每顶点 Alpha 染色，保留原版黑描边、刀柄螺旋与立体高光 | `slash_gauge_update` / `gui_layout_update` |
| 装备详情条 | `menu_equipDetail.gui` `Pol_bar6` 右侧独立渲染空斩冰青色条，支持匠+1 / 匠+2，无退出崩溃 | `equip_detail_sharpness` / `polygon_draw` |

---

## 二、目录结构

```text
cyan-sharpness-mod/
├── Cargo.toml                  # Forge 插件依赖 (mhgu-forge = "1.5.0")
├── Cargo.lock
├── build.rs                    # Switch 32-bit 链接脚本配置
├── rust-toolchain.toml         # nightly + rust-src
├── armv7a-none-eabi.json       # MHGU Recomp 32-bit ARM 目标描述
├── .cargo/config.toml          # build-std = ["core", "alloc"]
├── link/switch32.ld            # NRO 链接脚本
├── src/lib.rs                  # 全部空斩逻辑（约 660 行，无外部依赖）
├── tools/patch_kireaji.py      # 斩味表 kireajiData 补丁工具（生成单条目 resident.arc）
├── cyan_sharpness.nro          # 预编译成品插件
└── DEVELOPER_GUIDE.md          # 本文档
```

---

## 三、如何直接合并进主 Mod

### 方式 A：直接随主 Mod 发布 `.nro` 插件（推荐，最省事）

主 Mod 只需包含以下 3 类文件即可：

```text
你的主Mod/
└── romfs/
    └── nativeNX/
        ├── plugins/
        │   └── cyan_sharpness.nro          # 空斩插件（可直接用编译好的，或改完源码重编）
        ├── loc/arc/
        │   └── resident.arc                # 含修改后 table\kireajiData 的单条目覆盖包
        └── table/equipment/weapon/
            └── wXX/xxx.json                # 武器配置里指定 sharpness_type / sharpness_level
```

> **注意 `resident.arc` 合并**：如果主 Mod 自己原本也覆盖了 `loc/arc/resident.arc`，请以**主 Mod 现有的 `resident.arc`** 作为 `--base-arc`，用 `tools/patch_kireaji.py` 打补丁，或者只替换里面 `table\kireajiData` 这一项，不要覆盖掉主 Mod 的其他资源。

### 方式 B：将 Rust 源码合入你自己的 Forge 插件工程

如果主 Mod 已经有自己的 Forge Rust 插件，只需把 `src/lib.rs` 中以下两部分并入：
1. 在 `#[forge::entry]` 里调用 `patch_got(base)` 并安装 10 个 Hook（若主插件已 Hook 了 `0x12db78`、`0x2864c4`、`0x544cc8` 等，将逻辑合并到同一个 Hook 函数中即可）。
2. 保留 `RAW_SHARP_8`、`ELEM_SHARP_8`、`SWEETSPOT_8X6` 三个静态表和 `CYAN_CURVES` 配置数组。

---

## 四、如何给更多武器添加空斩（3 步）

由于 MHGU 原版 `kireajiData` 每行只有 7 个累积断点（红/橙/黄/绿/蓝/白/紫），我们的方案是：
- **原版第 7 个值存「总斩味上限（紫+空）」**（例如 `400`）
- **插件里的 `CYAN_CURVES` 表声明「紫斩在哪结束、空斩在哪结束」**（例如 `purple_end: 360, cyan_end: 400`）

这样原版和 `0-mhgu-sdk` 的最大斩味、匠+1（+25）、匠+2（+50）、斩味消耗计算全都能无缝复用，不需要改动任何数据结构大小。

### 第 1 步：选定 `kireajiData` 行号并生成 `resident.arc`

选一个未使用的或专用的 `kireajiData` 行号（MHGU 共有 164 行，`0..163`；示例用行 `147` 还原了极吼穿龙棍 `wi529`）：

```powershell
python tools\patch_kireaji.py `
  --base-arc "D:\MHGU\data\romfs\nativeNX\loc\arc\resident.arc" `
  --out-arc  "你的Mod\romfs\nativeNX\loc\arc\resident.arc" `
  --row 147=60,80,110,240,260,310,400 `
  --row 148=50,80,120,220,270,320,400
```

数值含义（累积长度，范围 `0..450`，单调递增）：
- `60`：红 60
- `80`：橙 20
- `110`：黄 30
- `240`：绿 130
- `260`：蓝 20
- `310`：白 50
- `400`：紫 + 空合计 90（接下来由插件拆分）

### 第 2 步：在 `src/lib.rs` 注册 `CYAN_CURVES`

打开 `src/lib.rs`，在 `CYAN_CURVES` 数组里新增一行：

```rust
const CYAN_CURVES: &[CyanCurve] = &[
    // 行 147：紫斩到 360（50点紫），空斩 360..400（40点空）
    CyanCurve {
        kire_type: 147,
        purple_end: 360,
        cyan_end: 400,
    },
    // 行 148：紫斩到 350（30点紫），空斩 350..400（50点空）
    CyanCurve {
        kire_type: 148,
        purple_end: 350,
        cyan_end: 400,
    },
];
```

> **提示**：如果想支持“免匠自带空斩”，把 `purple_end` 设到武器基础上限以下即可（例如基础上限 `350`，`purple_end: 320`，那么不配匠就有 30 点空斩，匠+1 变 55 点，匠+2 变 80 点）。

### 第 3 步：在武器 JSON 中设置 `sharpness_type` 和 `sharpness_level`

MHGU 中 `sharpness_level` 决定**无匠 / 匠+1 / 匠+2** 的截断上限（`+1` 固定 +25，`+2` 固定 +50，上限 400）：

| `sharpness_level` | 无匠上限 | 匠+1 上限 | 匠+2 上限 |
|---:|---:|---:|---:|
| 6 | 300 | 325 | 350 |
| 7 | 325 | 350 | 375 |
| 8 | 350 | 375 | 400 |
| 9 | 375 | 400 | 400 |
| 10 | 400 | 400 | 400 |

示例（`wi529` 极吼穿龙棍：无匠 40 紫，匠+1 出 15 空，匠+2 出 40 空）：

```json
"sharpness_type": 147,
"sharpness_level": 8
```

---

## 五、技术实现原理与 MHGU 1.4 逆向地址表

### 1. GOT 倍率表重定向（启动时一次写入，零运行时开销）

在 MHGU 1.4 `main` 中，伤害计算只通过 GOT 访问以下三张表，且**没有任何 `grade <= 6` 截断**：

| GOT 偏移 | 原 `.rodata` 地址 | 作用 | 原尺寸 -> 扩展后 |
|---|---|---|---|
| `0x183a9f4` | `0x1624b4c` | 物理斩味倍率表（使用点 `0x174978`, `0x1781b0`） | `[f32; 7]` -> `[f32; 8]` |
| `0x183a9f0` | `0x1624b68` | 属性斩味倍率表（使用点 `0x174974`, `0x17819c`） | `[f32; 7]` -> `[f32; 8]` |
| `0x183aa00` | `0x1624a8c` | 斩味甜点倍率表（使用点 `0x178188`，**必须扩展否则 grade=7 会越界读**） | `[[f32; 6]; 7]` -> `[[f32; 6]; 8]` |

### 2. Hook 清单（10 个，全部使用前 8 字节 PC 无关序言，无 IPS 冲突）

| 偏移 | 游戏函数 | 作用 |
|---|---|---|
| `0x12db78` | `rKireajiData::getRow(table, kire_type)` | 记录最近查询的 `kire_type`（原版武器和 `0-mhgu-sdk` 自定义武器均经过此函数） |
| `0x29cdfc` | `sharpness_grade(actor, remaining)` | 当 `kire_type` 在 `CYAN_CURVES` 中且 `remaining > purple_end` 时返回 `7`（存入 `actor + 0x13f0`） |
| `0x2864c4` | `has_skill(actor, skill)` | `skill == 87`（心眼）且当前空斩时返回 `1`（原生 `0x2a87a8` 与 `0-mhgu-sdk` `deflection.rs` 均查询此接口） |
| `0x178030` | `hunter_hit` | 追踪当前近战命中；空斩下若判定为弹刀品质 `*(u8*)(hit+6) == 0`，升级为正常命中 `2` |
| `0x1748a8` | `alternate_hit` | 同上，覆盖次要命中路径 |
| `0x2ad288` | `consume_sharpness(actor, delta, flag)` | 空斩触发原本会弹刀的肉质时，把 2 倍耗斩（`-2/-4/-6`）折半回正常 1 倍（`-1/-2/-3`） |
| `0x62bb0c` | `cUIOSlashGauge::update(widget)` | 战斗 HUD：空斩时临时以 `grade = 5`（白斩底图 `sharp_5` / `sharp_5a`）驱动动画，执行后恢复 `7` |
| `0x544cc8` | `uGUIResourceOwner::update(layout)` | 战斗 HUD：对 `hud0.gui` 组 `5`（`Anm_sharp`）中可见且 Alpha 非 0 的子节点逐顶点乘以 `#86F4F4`，保留原 Alpha |
| `0x5859f4` | `cUIOEquipDetail` 斩味条更新 | 装备详情：计算 `purple_px` / `cyan_end_px`，登记 `Pol_bar6`（组 `2` 部件 `18`）并截断其宽度 |
| `0xa4e7b4` | `cGUIObjPolygon::draw(poly, ctx)` | 装备详情：绘制 `Pol_bar6` 前再次锁定宽度为 `purple_px`，随后用独立未挂载的 `DETACHED_CYAN_POLY` 在右侧 `[purple_px..cyan_end_px]` 绘制冰青色空斩段 |

### 3. 开发过程中的关键避坑经验（重要）

1. **为什么战斗 HUD 不能直接 `set_obj_color` 整组染色？**
   - `hud0.gui` 的 `Anm_sharp` 组里包含默认全透明（`alpha == 0`）的闪光遮罩 `Txt_sharpefx`。直接把整组颜色设为 `0xFFxxxxxx` 会把透明遮罩强制变成不透明色块，遮住刀刃描边。
   - 正确做法：跳过 `(flags & 1) == 0` 和四顶点 Alpha 全为 0 的节点，通过 `0xa4e0b8`（`set_vertex_color`）逐顶点只乘 RGB、严格保留每个顶点原有 Alpha。
2. **为什么装备详情条不能往原生 GUI 组里添加子节点？**
   - `menu_equipDetail.gui` 组 `2` 的 `members[]` 数组容量固定为 53；用 `0xa4844c` 往里追加节点会导致 `0xa38ffc` 返回 54，退出界面析构（`0x5456e4`）时越界读 `members[53]` 触发 `no function at 0` 崩溃。
3. **为什么装备详情条不能对同一个 `Pol_bar6` 改色画两次？**
   - `cGUIObjPolygon` 在 `+0xbc` 持有每对象唯一的 96 字节 GPU 顶点缓冲；同帧连续画两次 `Pol_bar6`，第二次会覆写第一次写入的缓冲，导致空斩段变黑。
   - 正确做法：通过 `0xa4d0a0` 懒分配一个**永不挂载到任何 GUI 树**的独立 `DETACHED_CYAN_POLY`，它有自己独立的 `+0xbc` 顶点缓冲；在 `0xa4e7b4` 绘制完 `Pol_bar6` 后，把矩阵向右平移 `purple_px`、宽度设为 `cyan_end_px - purple_px` 直接画在紫斩右侧最上层（并在每次绘制前确保 `Pol_bar6` 宽度锁定在 `purple_px`）。

---

## 六、编译环境与构建方法

### 环境准备
1. 安装 Rust nightly 工具链与 `rust-src`（`rust-toolchain.toml` 已指定）：
   ```powershell
   rustup toolchain install nightly
   rustup component add rust-src --toolchain nightly
   ```
2. 安装 `cargo-forge`（MHGU Recomp 官方插件构建工具，与 `mhgu-forge = "1.5.0"` 配套）。
3. Windows 需安装 Visual Studio C++ Build Tools（用于编译构建脚本 `build.rs`）。

### 构建命令

在 `cyan-sharpness-mod/` 目录下执行：

```powershell
cargo forge build --release
```

> 若系统环境变量里设置了全局 `RUSTUP_TOOLCHAIN`，先清除 `$env:RUSTUP_TOOLCHAIN = $null` 以使用目录内的 `rust-toolchain.toml`（nightly）。

构建成功后会在当前目录生成 **`cyan_sharpness.nro`**，复制到主 Mod 的 `romfs\nativeNX\plugins\cyan_sharpness.nro` 即可生效。启动游戏后查看 `log.txt`，出现如下日志即代表加载成功：

```text
[cyan_sharpness] initialized: raw=1.50x elem=1.35x true_minds_eye=on color=#86F4F4 curves=1
```

---

## 七、后续可扩展方向（供主 Mod 作者参考）

- **更多界面的空斩条显示**：目前装备详情面板（`0x5859f4`）已完整支持；如果希望铁匠铺列表 / 装备箱预览等使用其他面板函数的界面也显示空斩条，可按同样模式 Hook 对应面板的斩味更新函数，登记对应的 `Pol_bar6` 指针到 `CYAN_BAR_SLOTS` 即可，`polygon_draw` 渲染层无需改动。
- **动态从 JSON/配置文件读取 `CYAN_CURVES`**：当前 `CYAN_CURVES` 为静态常量表（零 IO、最稳定）；如果未来空斩武器增多到几十把，可以直接扩充 `CYAN_CURVES` 数组，或改为启动时读取 `romfs:/nativeNX/table/cyan_curves.json`。
