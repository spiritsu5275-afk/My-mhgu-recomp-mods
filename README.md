# My-mhgu-recomp-mods

**Author / 原创作者**: `zeph` (`knivesphere`)

> **SDK 上游参考**：本仓库内所有模组凡涉及 `0-mhgu-sdk`（如 `HunterPartyV1`、`GroundHoldV1`、`EquipmentTraitV1`、武器/风格注册、扩展装备与联机同步协议等），均可直接查阅 superwzk 的 GitHub 仓库：<https://github.com/super-wzk/mhgu-mods>（重点参考 `crates/mhgu-sdk/docs/`、`plugins/mhgu-sdk-runtime/docs/` 与 `CHANGELOG.md`）。

MHGU-Recomp（《怪物猎人 XX / GU》PC 重编译版）开源模组源码仓库，包含以下 **6 套**核心插件与开发文档：

1. **[legend-rasta/](legend-rasta/)** — **传奇赖狩人 (`z-legend-rasta` v2.0)**  
   为 MHGU-Recomp 单人任务加入《怪物猎人：边境 Z》(MHF-Z) 风格的 AI 协助猎人系统，内置 17 位可选同伴（14 位官方传奇赖狩人 + 李翔爆速斧 + 倪泰盾斧 + 尼禄操虫棍）+ **完全独立自定义赖狩人**（自由捏脸/肤色发色 RGB/语音试听、原生系统键盘改名、原生管理装备选装支持所有原版与 `0-mhgu-sdk` 扩展武器），全槽位支持**任意风格（6 大原版风格 + 极之型 + 霸玉）与对应狩技**、原生道具箱二级选人菜单、等待玩家先开怪、仇恨开关、无猫车倒地恢复、真实粉尘回血支援，以及通过 `0-mhgu-sdk`（`HunterPartyV1` + `EquipmentManagerV1`）驱动扩展武器。
   - 下游开发指南：[legend-rasta/DEVELOPER_GUIDE.md](legend-rasta/DEVELOPER_GUIDE.md)
   - 玩家使用说明书：[legend-rasta/使用说明书.txt](legend-rasta/使用说明书.txt) / [legend-rasta/README_EN.txt](legend-rasta/README_EN.txt)

2. **[accel-axe/](accel-axe/)** — **爆速斧 (`accel-axe` v2.0 / crate v1.4.0)**  
   将《怪物猎人：探险》(MHXR) 独占武器「爆速斧 (Accel Axe)」移植至 MHGU-Recomp，包含完整燃料槽/爆速槽/Full Accel/过热贷款/过燃机制、喷射冲刺、蓄力喷射、大回旋爆破斩、空中骑乘判定、动作值与特效系统，完整支持 `0-mhgu-sdk` `HunterPartyV1` 多猎人并发协议（自机与 AI 队友同场独立使用）。
   - 武器与开发文档：[accel-axe/README.md](accel-axe/README.md) / [accel-axe/docs/使用与操作指南.md](accel-axe/docs/使用与操作指南.md) / [accel-axe/docs/爆速斧动作值与能量循环表.md](accel-axe/docs/爆速斧动作值与能量循环表.md)

3. **[cyan-sharpness/](cyan-sharpness/)** — **边境空斩 / 青斩 (`cyan_sharpness` + `smithy_cyan_fix`)**  
   实现来自 MHF-ZZ 的第 8 阶斩味——**空斩（Tier 7，物理 1.50x / 属性 1.35x / 真心眼不弹刀免双倍耗斩 / `#86F4F4` 冰青色 HUD 与装备详情条）**，并附带铁匠铺界面空斩显示修复插件 `smithy-cyan-fix-mod` 与斩味表补丁脚本。
   - 开发与合并指南：[cyan-sharpness/cyan-sharpness-mod/DEVELOPER_GUIDE.md](cyan-sharpness/cyan-sharpness-mod/DEVELOPER_GUIDE.md) · [smithy-cyan-fix-mod/FIX_GUIDE.md](cyan-sharpness/smithy-cyan-fix-mod/FIX_GUIDE.md)

4. **[canghui/](canghui/)** — **边境苍辉 (`canghui` + `canghui-aura-builder`)**  
   实现 MHF-G / MHF-ZZ 的**苍辉印记（蒼輝 / リーチUP）**全套机制（内含完整 6 档武器长度引擎、仅占 6 个纯整数 Hook，可直接替代 `weapon_reach.nro`）以及苍蓝刀光气场离线构建工具。
   - 开发指南与特效说明：[canghui/canghui-mod/DEVELOPER_GUIDE.md](canghui/canghui-mod/DEVELOPER_GUIDE.md) · [canghui-aura-builder/out/README-苍辉原版特效落地说明.md](canghui/canghui-aura-builder/out/README-苍辉原版特效落地说明.md)

5. **[weapon-reach/](weapon-reach/)** — **边境武器长度 (`weapon_reach`)**  
   独立的 MHF-ZZ **全 6 档武器长度机制（极短/短/中/长/极长/特殊）**四维度实现插件，与 `0-mhgu-sdk`、`cyan_sharpness`、`composite_element` 零 Hook 冲突。
   - 开发与合并手册：[weapon-reach/weapon-reach-mod/DEVELOPER_GUIDE.md](weapon-reach/weapon-reach-mod/DEVELOPER_GUIDE.md)

6. **[composite-element/](composite-element/)** — **边境复合属性 (`composite_element`)**  
   实现 MHF-ZZ **复合属性系统**（如奏属性、炎、雷极、光、黑焰、炽冻等双/三属性合并结算），与 `0-mhgu-sdk`、空斩、武器长度插件零 Hook 冲突。
   - 开发与合并手册：[composite-element/composite-element-mod/DEVELOPER_GUIDE.md](composite-element/composite-element-mod/DEVELOPER_GUIDE.md)

---

## 目录结构

```text
My-mhgu-recomp-mods/
├── LICENSE                         # CC BY-NC-SA 4.0 许可协议
├── README.md
├── legend-rasta/                   # 传奇赖狩人 v2.0（插件源码 + 资产导入工具 + 配置/JSON）
├── accel-axe/                      # 爆速斧 v2.0（v1.4.0 插件源码 + 动作值/指南 + 测试脚本）
├── cyan-sharpness/
│   ├── cyan-sharpness-mod/         # 空斩（青斩 Tier 7）主插件 + patch_kireaji.py
│   └── smithy-cyan-fix-mod/        # 铁匠铺空斩条显示修复插件
├── canghui/
│   ├── canghui-mod/                # 苍辉印记 + 内置 6 档长度引擎 + SDK 接入示例
│   └── canghui-aura-builder/       # 苍辉原版苍蓝气场特效离线构建工具
├── weapon-reach/
│   └── weapon-reach-mod/           # 独立 6 档武器长度引擎插件
└── composite-element/
    └── composite-element-mod/      # 边境复合属性结算插件
```

---

## 快速编译说明

前置工具：Rust `nightly` 工具链（含 `rust-src` 组件）与 `cargo-forge`。

- **独立插件（零外部本地 crate 依赖）**：`legend-rasta-mod`、`cyan-sharpness-mod`、`smithy-cyan-fix-mod`、`canghui-mod`、`weapon-reach-mod`、`composite-element-mod` 均只需进入各自目录执行：
  ```powershell
  cargo forge build --release
  ```
- **爆速斧 (`accel-axe`)**：`Cargo.toml` 依赖上游 [super-wzk/mhgu-mods](https://github.com/super-wzk/mhgu-mods) 中的 `mhgu-sdk` 与 `mhxr-sdk` crate（默认路径 `../../crates/mhgu-sdk`），配置路径后同样运行 `cargo forge build --release`。
- **注意**：`canghui.nro` 已内置完整 6 档武器长度引擎，**请勿同时加载 `canghui.nro` 与 `weapon_reach.nro`**。

---

## 成品包与二进制资产

本仓库仅存放纯净源码、JSON 配置与开发文档（不包含提取自游戏客户端的 `.arc` / `.tex` 模型贴图及编译产物 `.nro`）。  
开箱即用的玩家成品包请在 **Releases** 页面下载。

---

## 署名与开源协议 (License & Credits)

[![License: CC BY-NC-SA 4.0](https://img.shields.io/badge/License-CC_BY--NC--SA_4.0-lightgrey.svg)](https://creativecommons.org/licenses/by-nc-sa/4.0/)

本仓库全部原创代码与文档采用 **[CC BY-NC-SA 4.0（署名-非商业性使用-相同方式共享 4.0 国际）](LICENSE)** 协议发布：

- **允许**：免费使用、学习、二次开发、新增 Feature 与提交 PR；
- **必须（BY + SA）**：保留原作者署名 **`zeph`（`knivesphere`）**，且公开分发的衍生版本必须采用相同的 **CC BY-NC-SA 4.0** 协议开源；
- **严禁（NC）**：严禁任何形式的商用、倒卖、收费群/收费整合包/付费墙分发，严禁去署名搬运。

---

## 致谢 (Acknowledgements)

本仓库中的模组建立在以下上游开源项目的基础设施之上，谨向相关开发者致谢：

- **[super-wzk/mhgu-mods](https://github.com/super-wzk/mhgu-mods)** (`super-wzk`)：提供 `0-mhgu-sdk` 共享运行时、`mhgu::HunterPartyV1` 派对接口（支持传奇赖狩人与自机独立共用扩展武器）、`mhgu-sdk` / `mhxr-sdk` 以及 `mhgu-resource` / `mhf-resource` 工具库。
- **[forge-rs](https://github.com/Fexty12573/forge-rs)** (`Fexty12573`)：提供 `mhgu-forge` 与 `cargo-forge` Switch 1.4 `.nro` 插件开发与构建工具链。
- **[MHGURecomp](https://github.com/morerokk/MHGURecomp)** (`morerokk` 及社区开发者)：提供 *Monster Hunter Generations Ultimate* PC 重编译运行环境。
