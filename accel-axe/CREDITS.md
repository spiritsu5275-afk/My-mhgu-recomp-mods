# Credits & Acknowledgements / 致谢与引用项目清单

本项目（**MHGU Recomp 爆速斧 / Accel Axe Mod**，作者：**knivesphere (Bilibili)**）离不开以下开源项目、逆向工程基础设施与社区开发者的贡献，谨致以诚挚感谢：

---

## 1. 核心开源框架与仓库（Upstream GitHub Projects）

| 项目 | 仓库地址 | 作者 / 维护者 | 在本项目中的用途 |
| :--- | :--- | :--- | :--- |
| **MHGU Mods / `mhgu-sdk`** | https://github.com/super-wzk/mhgu-mods | **super-wzk** | 本仓库版本使用本地 `mhgu-sdk`、`mhxr-sdk`、`mhgu-resource` 和共享运行时 `0-mhgu-sdk`。扩展武器注册、独立近战判定、自定义 HUD、部件动画与联机同步均直接复用其 SDK，并参考了其磁斩锤 / 穿龙棍移植架构与排查经验。 |
| **MHGU Forge (`forge-rs`)** | https://github.com/Fexty12573/forge-rs | **Fexty12573** | 提供 `mhgu-forge`、`mhgu-forge-sys`、`mhgu-forge-macros`、`mhgu-forge-rt` 与 `cargo-mhgu-forge` 工具链，使本项目能够以 `no_std` Rust 编译为 MHGU Switch 1.4 原生 ARM32 `.nro` 插件。 |
| **MHGU Forge Runtime (`forge`)** | https://github.com/Fexty12573/forge<br>https://github.com/jeffi6375/forge | **Fexty12573** / **jeffi6375** | 提供 MHGU Switch 1.4 插件加载、运行时 Hook 与内存补丁底层环境。 |
| **MHGURecomp** | https://github.com/morerokk/MHGURecomp | **morerokk** 及贡献者 | *Monster Hunter Generations Ultimate* 静态重编译 PC 移植运行环境，本 MOD 的主要目标运行平台与测试环境。 |
| **MHXR 社区归档与 FPK / ARCC 逆向参考** | MHXR Community / MHXR Heroic 生态（如 `MHXR-ServerHeroic` 等） | MHXR 复活与逆向社区开发者 | 参考了《怪物猎人：探险（MHXR）》客户端 `.fpk` / `ARCC` 归档格式、扩展名哈希表与资源结构说明，用于编写离线资源提取与 `mhxr2mhgu` 转换管线。 |

---

## 2. 使用的开源 Rust Crates

| Crate | 许可证 | 用途 |
| :--- | :---: | :--- |
| [`mhgu-forge`](https://crates.io/crates/mhgu-forge) (`1.5.0`) | MIT | MHGU Forge 插件开发 API 与构建宏 |
| [`libm`](https://crates.io/crates/libm) (`0.2`) | MIT / Apache-2.0 | `no_std` 环境下的三角函数与浮点数学运算 |
| [`glam`](https://crates.io/crates/glam) (`0.33`) | MIT / Apache-2.0 | `mhxr2mhgu` 中的骨骼四元数、矩阵与向量变换 |
| [`anyhow`](https://crates.io/crates/anyhow) (`1`) | MIT / Apache-2.0 | `mhxr2mhgu` 离线转换工具错误处理 |
| [`texture2ddecoder`](https://crates.io/crates/texture2ddecoder) (`0.1`) | MIT | MHXR iOS/Android 贴图（PVRTC / ETC 等）解码并转为 Switch TEX v160 |

---

Android 资源读取另使用 RustCrypto 的 `blowfish`、`flate2` 和 `tempfile`。FWSE 音频由[转换器](../../tools/mhxr2mhgu/src/sound.rs)直接解码。

## 3. 版权与免责声明（Disclaimer）

- *Monster Hunter Generations Ultimate (MHGU)*、*Monster Hunter Explore (MHXR)* 以及 **爆速斧（Accel Axe）** 的角色、模型、动作、音效、特效等原始游戏素材版权均归 **CAPCOM Co., Ltd.** 所有。
- **本 GitHub 仓库不包含任何 CAPCOM 受版权保护的游戏原始素材或编译产物**（如 `.arc` / `.tex` / `.mod` / `.lmt` / `.efl` / `.mca` / `.nro`）；开发者如需自行构建资源包，需使用合法自持的 MHGU 1.4 RomFS 与 MHXR 客户端资源运行 `tools/mhxr2mhgu`。
- 如需在本 MOD 基础上制作二次兼容扩展（例如新增自定义爆速斧武器或魔改派生），请在发布说明中保留原作者署名 **`knivesphere`（Bilibili）** 以及上述上游项目致谢。
