# My-mhgu-recomp-mods

**Author / 原创作者**: `zeph`

MHGU-Recomp（《怪物猎人 XX / GU》PC 重编译版）开源模组源码仓库，包含以下两套核心插件与开发文档：

1. **[legend-rasta/](legend-rasta/)** — **传奇赖狩人 (`z-legend-rasta` v1.2)**  
   为 MHGU-Recomp 单人任务加入类似《怪物猎人：边境 Z》(MHF-Z) 的 AI 协助猎人系统，内置 17 位可选同伴（14 位官方传奇赖狩人 + 李翔爆速斧 + 倪泰盾斧 + 尼禄操虫棍），支持原生道具箱二级选人菜单、等待玩家先开怪、仇恨开关、无猫车倒地恢复、生命粉尘支援，以及通过 `0-mhgu-sdk` (`mhgu::HunterPartyV1`) 驱动扩展武器（穿龙棍 / 磁斩锤 / 爆速斧）。
   - 下游开发者指南：[legend-rasta/DEVELOPER_GUIDE.md](legend-rasta/DEVELOPER_GUIDE.md)
   - 玩家使用说明书：[legend-rasta/使用说明书.txt](legend-rasta/使用说明书.txt) / [legend-rasta/README_EN.txt](legend-rasta/README_EN.txt)

2. **[accel-axe/](accel-axe/)** — **爆速斧 (`accel-axe` v1.1)**  
   将《怪物猎人：探险》(MHXR) 独占武器「爆速斧 (Accel Axe)」移植至 MHGU-Recomp，包含完整能量条、喷射冲刺、爆发斩、动作值与特效系统，并在 v1.1 中新增对 `0-mhgu-sdk` `HunterPartyV1` 协议的支持（可与传奇赖狩人李翔同时独立运行爆速斧）。
   - 武器说明与开发文档：[accel-axe/README.md](accel-axe/README.md) / [accel-axe/docs/使用与操作指南.md](accel-axe/docs/使用与操作指南.md) / [accel-axe/docs/爆速斧动作值与能量循环表.md](accel-axe/docs/爆速斧动作值与能量循环表.md)

---

## 目录结构

```text
My-mhgu-recomp-mods/
├── legend-rasta/
│   ├── DEVELOPER_GUIDE.md      # 传奇赖狩人下游开发指南
│   ├── 使用说明书.txt
│   ├── README_EN.txt
│   ├── legend-rasta-mod/       # NRO 插件核心 Rust 源码（可独立 cargo forge 编译）
│   ├── rasta-asset-port/       # 模型/贴图资产转换工具源码
│   └── mod-configs/            # legend_rasta.ini 与 0-mhgu-sdk JSON 装备表
└── accel-axe/
    ├── README.md
    ├── CREDITS.md
    ├── ID_USAGE.md
    ├── src/                    # 爆速斧 v1.1 插件 Rust 源码（含 party.rs）
    ├── docs/                   # 实现文档、动作值表与使用指南
    └── tests/                  # 自动化校验脚本
```

---

## 快速编译说明

前置工具：Rust `nightly` 工具链（含 `rust-src` 组件）与 `cargo-forge`。

### 1. 编译传奇赖狩人 (`legend_rasta.nro`)
```powershell
cd legend-rasta/legend-rasta-mod
cargo forge build --release
```
> 中/英文版通过 `src/lib.rs` 顶部的 `pub const LANG_EN: bool` 切换。

### 2. 编译爆速斧 (`accel_axe.nro`)
`accel-axe/Cargo.toml` 依赖上游 [super-wzk/mhgu-mods](https://github.com/super-wzk/mhgu-mods) 中的 `mhgu-sdk` 与 `mhxr-sdk` crate（默认路径 `../../crates/mhgu-sdk`）。将 `accel-axe/` 放入 `mhgu-mods/plugins/accel-axe/`（或在 `Cargo.toml` 中修改为本地路径）后执行：
```powershell
cd accel-axe
cargo forge build --release
```

---

## 成品包与二进制资产

本仓库仅存放纯净源码、JSON 配置与文档（不包含提取自游戏客户端的 `.arc` / `.tex` 模型贴图及编译产物）。  
开箱即用的玩家成品包（`z-legend-rasta-1.2.zip`、`MHGU-Recomp-爆速斧-1.1.zip`）请在 **Releases** 页面下载。

---

## 署名与开源协议 (License & Credits)

[![License: CC BY-NC-SA 4.0](https://img.shields.io/badge/License-CC_BY--NC--SA_4.0-lightgrey.svg)](https://creativecommons.org/licenses/by-nc-sa/4.0/)

本仓库全部原创代码与文档采用 **[CC BY-NC-SA 4.0（署名-非商业性使用-相同方式共享 4.0 国际）](LICENSE)** 协议发布：

- **允许**：免费使用、学习、二次开发、新增 Feature 与提交 PR；
- **必须（BY + SA）**：保留原作者署名 **`zeph`（`knivesphere`）**，且公开分发的衍生版本必须采用相同的 **CC BY-NC-SA 4.0** 协议开源；
- **严禁（NC）**：严禁任何形式的商用、倒卖、收费群/收费整合包/付费墙分发，严禁去署名搬运。

- 传奇赖狩人 (`legend-rasta`) 原创作者：**`zeph`**
- 爆速斧 (`accel-axe`) 上游致谢与声明详见 [accel-axe/CREDITS.md](accel-axe/CREDITS.md)

---

## 致谢 (Acknowledgements)

本仓库中的模组建立在以下上游开源项目的基础设施之上，谨向相关开发者致谢：

- **[super-wzk/mhgu-mods](https://github.com/super-wzk/mhgu-mods)** (`super-wzk`)：提供 `0-mhgu-sdk` 共享运行时、`mhgu::HunterPartyV1` 派对接口（支持传奇赖狩人与自机独立共用扩展武器）、`mhgu-sdk` / `mhxr-sdk` 以及 `mhgu-resource` / `mhf-resource` 工具库。
- **[forge-rs](https://github.com/Fexty12573/forge-rs)** (`Fexty12573`)：提供 `mhgu-forge` 与 `cargo-forge` Switch 1.4 `.nro` 插件开发与构建工具链。
- **[MHGURecomp](https://github.com/morerokk/MHGURecomp)** (`morerokk` 及社区开发者)：提供 *Monster Hunter Generations Ultimate* PC 重编译运行环境。
