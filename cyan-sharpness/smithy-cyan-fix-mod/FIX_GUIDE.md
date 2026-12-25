# 工房 / 商店 / 扩展装备箱青斩不显示 — 根因定位与修复说明

> **SDK 上游参考**：凡涉及 `0-mhgu-sdk` 工房/商店/装备箱渲染流程及运行时源码，请直接查阅 superwzk 的 GitHub 仓库：<https://github.com/super-wzk/mhgu-mods>（重点参考 `plugins/mhgu-sdk-runtime/src/weapon/` 与 `plugins/mhgu-sdk-runtime/docs/`）。

## 一、根因（100% 实锤）

在 `0-mhgu-sdk`（`plugins/mhgu-sdk-runtime/src/weapon/trade/menu.rs:174`、`weapon/menu/grid.rs:521/534`、`weapon/menu.rs:255-301`）中，扩展武器（如穿龙棍 `4355` 翡电之极棍、磁斩锤 `4099` 棘贯斩锤）在**工房生产/强化、武器商店、扩展装备箱**预览时：

```text
trade/menu.rs:174 -> menu::details() -> stat_page() -> sharpness_bar()
```

**这条路径完全绕过了 MHGU 原生的 `0x5859f4`（`equip_detail_sharpness`）**！
因此原版 `cyan_sharpness.nro` 只挂 `0x5859f4`（外加两个直通未用的 `0x586574`/`0x58801c`）时，工房中预览穿龙棍 / 磁斩锤根本不会触发青斩条渲染逻辑。

## 二、统一修复方案（仅 1 个纯整数 Hook，同时覆盖原生 + SDK 全部界面）

对比 MHGU 原生 `0x5859f4` 与 `0-mhgu-sdk` 的 `menu.rs::sharpness_bar`，两者在设置完 `Pol_bar0..Pol_bar6` 宽度后，都会执行完全一致的调用序列：

1. 查询斩味行：`0x13f290` → `0x12db78`（`kireaji_get_row(table, kire_type)`，已写入 `LAST_KIRE_TYPE`）；
2. 用 `0x546afc` 写满 `Pol_bar0..Pol_bar6`（`group = 2, part = 12..18`）；
3. **调用 `0x56e530(panel, 2, 20, bonus != 0)`**（设置匠 `+1/+2` 文本可见性）。

经全二进制扫描 MHGU 1.4 `.text`，`0x56e530` 的 `(group = 2, part = 20)` 调用在全游戏仅出现在 `0x5859f4`（`0x585cb8` 与 `0x585d84` 两个互斥分支）及 `0-mhgu-sdk` 的 `menu.rs:283`，无任何误触发，且为纯 4 整数参数（ARMv7-A soft-float 100% 安全）。

## 三、两种使用方式

1. **即装即用（本修复包已内置）**：保留原作者最新 `cyan_sharpness.nro`（完整保留 `wk325_form` 与短棍肉质反转），附带 `plugins/smithy_cyan_fix.nro`（仅 3 个 Hook：`0x12db78`、`0x56e530`、`0xa4e7b4`），与 `cyan_sharpness.nro` 自动协同无双重绘制。
2. **合入 `cyan_sharpness.nro` 源码（推荐原作者最终合并，还能省 2 个 Hook）**：
   * 删除 `cyan_sharpness.nro` 中的 `0x5859f4`、`0x586574`、`0x58801c` 三个 Hook；
   * 改为挂 `0x56e530`（完整代码见 `D:\MHGU\smithy-cyan-fix-mod\src\lib.rs`），在 `group == 2 && part == 20` 时读取 `LAST_KIRE_TYPE` 并修剪 `Pol_bar6` / 写入 `CYAN_BAR_SLOTS`。
   * 合并后 `cyan_sharpness.nro` 总 Hook 数反而 **-2**，且一处代码通吃**装备详情、工房生产、工房强化、商店、扩展装备箱、状态对比**的全部原生与扩展武器。
