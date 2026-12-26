# Tendo — AI 原生纯 Rust 无头 2D 骨骼网格变形与角色动画引擎

> [English](./README.md) | **简体中文**

**`tendo`** 是一款纯 Rust 从零打造的极致轻量级（**lite 档 688 KB / 全功能档 753 KB**）、AI 原生无头 2D 骨骼绑定、约束 Delaunay 三角剖分（CDT）网格蒙皮、IK/物理仿真与 60fps 多核离线渲染引擎，正面替代高价闭源的 **Spine 2D Pro（$389+）** 与 **Live2D Cubism**。

开发者与 AI Agent 只需输入多图层透明 PNG 文件夹、分层 **Adobe PSD（`.psd`）** 或内置 SDF 矢量部件，配合约 15 行声明式 `.tendo` DSL（或直接通过 **Slim 5 工具 MCP 服务** 驱动），即可全自动完成：防出血纹理图集打包 → 透明轮廓提取与 CDT 三角网格剖分 → 测地线热扩散自动权重绑定 → LBS/DQS 蒙皮 + 2-Bone/FABRIK IK + Spring/Verlet 二级物理飘动 → `eval --autofix` 动画体检自愈 → 一键导出 **Spine 4.2 兼容 JSON + `.atlas` + 图集 PNG** 及透明 **Sprite Sheet、60fps PNG 序列、APNG、GIF89a 与 MP4**。

---

## 三套原创角色视觉实测（100% 由 `tendo` 自动绑骨、CDT 蒙皮并 SSAA2× 离线渲染）

### 1. 赛博武士「Kurogane」— 2-Bone IK + 三层混合 Verlet/Spring 物理（披风/马尾/红金围巾）+ 格挡反击 & 多轨混合
![赛博武士挥剑 8 帧胶片带](./docs/previews/cyber_ronin_slash_contact.png)
![赛博武士格挡反击 8 帧胶片带](./docs/previews/cyber_ronin_guard_parry_contact.png)
![赛博武士多轨混合 奔跑+挥剑](./docs/previews/cyber_ronin_run_slash_contact.png)
![赛博武士 CDT 网格 + 骨骼 + IK + 物理轨迹诊断图](./docs/previews/cyber_ronin_slash_wireframe.png)

### 2. 虚空魅影「Aether Leviathan」— 双节 DQS 柔性荧光翼 + 4 条 FABRIK/Verlet 柔软触手（悬停飞行 & 俯冲拉升）
![虚空魅影 12 帧飞行循环](./docs/previews/aether_leviathan_fly_contact.png)
![虚空魅影 12 帧俯冲拉升循环](./docs/previews/aether_leviathan_glide_surge_contact.png)
![虚空魅影线框诊断图](./docs/previews/aether_leviathan_fly_wireframe.png)

### 3. 星瞳少女「Lumina Portrait」— Live2D 级二次元立绘（FFD 眨眼 / 瞳孔追光 / A·I·U·E·O 五元音口型 / 发丝物理）
![星瞳少女 12 帧微表情胶片带](./docs/previews/lumina_portrait_express_contact.png)
![星瞳少女 12 帧五元音对白与追光眨眼](./docs/previews/lumina_portrait_lipsync_aiueo_contact.png)
![星瞳少女 FFD 网格线框诊断图](./docs/previews/lumina_portrait_express_wireframe.png)

---

## 核心特性

- **极致轻量化单二进制（零 Electron / 零 JVM / 零 Python）**：仅依赖唯一纯 Rust 压缩库 `miniz_oxide`。
  - **`release-lite` 纯 CPU 核心档**：**688 KB**（严格 `<= 1.4 MB`），冷启动 **4.4 ms**（中位数 **5.3 ms**）。
  - **`release` 全功能档（含 Spine 4.2 双向读写 / PSD 解包打包 / APNG / GIF / MP4 / MCP / 3 套角色）**：**753 KB**（严格 `<= 2.5 MB`），冷启动 **3.8 ms**（中位数 **5.6 ms**）。
- **分层贴图/PSD/矢量导入 + 高压缩图集打包**：
  - 原生支持透明 PNG 文件夹、轻量分层 **PSD（`8BPS`，Raw & PackBits RLE 解码）** 与内置抗锯齿 SDF 赛璐璐矢量部件合成。
  - 自动透明裁边 + **MaxRects Best-Short-Side-Fit** 打包 + 边缘外扩防出血 Padding（实测填充率 **56.9%–82.3%**，相对分层原始 RGBA 体积压缩 **63×–95×**）。
- **自动 CDT 三角剖分 + 测地线热扩散绑皮 + LBS/DQS 抗塌陷蒙皮 + FFD**：
  - Alpha 掩码膨胀防裁边 + **Marching Squares** 轮廓追踪 + 闭合 **RDP** 简化 + 六边形内点加密 + **Bowyer-Watson + Sloan 边翻转约束 Delaunay 三角剖分（CDT）** + 拉普拉斯内点平滑。
  - 基于网格图 Dijkstra 测地距离与离散热扩散（Pinocchio 2D）的自动骨骼权重绑定，严格满足权重归一化。
  - 同时支持 **LBS** 与 **2D 对偶四元数蒙皮（DQS）**（145° 极度折弯不发生糖果纸塌陷），以及顶点级 **FFD / Blendshapes**（导出 Spine 4.2 时自动烘焙为原生 `"deform"` 时间线）。
- **全套运动学、二级物理与多轨状态机**：
  - 完整层级骨骼变换（支持 Spine 4.2 全部 5 种 `InheritMode` 与缩放/剪切继承）。
  - **1-Bone / 2-Bone 解析 IK**（含 Softness / Stretch / Compress）、**多节 FABRIK IK**（收敛误差 `< 1e-4`）、**Transform 变换约束**与弧长参数化 **三次贝塞尔 Path 路径约束**。
  - **Verlet / Spring-Damper 二级物理链**：自动驱动披风、长发、触手、呆毛随角色运动产生自然惯性滞后与阵风涟漪，支持循环预热保证首尾无缝衔接。
  - Cubic Bézier / Stepped / Linear 曲线时间线，支持多轨 `Replace` / `Additive` 混合、骨骼遮罩（如“奔跑下半身 + 挥剑上半身 + 叠加呼吸”）与交叉淡入淡出。
- **全栈游戏运行时与影视级导出**：
  - 导出 **Spine 4.2 兼容 JSON + `.atlas` + 图集 PNG**（内置严格往返 Schema 校验，可直接接入 Godot / Unity / Unreal / PixiJS / Bevy）。
  - 8 核并行 CPU **SSAA 2×2** 抗锯齿渲染器（Apple M1 实测 `512×512` 1× 达 **495–1,305 fps**，SSAA 2× 达 **150–404 fps**），一键导出透明 **Sprite Sheet + JSON、60fps PNG 序列、原生 APNG、透明 GIF89a 与 H.264 MP4 / VP9 WebM**。
- **AI 原生开发闭环**：
  - **`.tendo` 声明式 DSL**：15 行简洁文本描述骨骼层级、自动绑皮、IK、物理链与动作循环。
  - **`eval --autofix` 动画体检自愈**：自动检测并修复网格翻转/自交、蒙皮撕裂/未归一化、骨骼极度拉伸、循环首尾跳帧、UV 越界/图集出血与物理发散。
  - **Slim 5 工具 MCP 服务（`tendo mcp`）**：标准 stdio JSON-RPC 2.0，精简暴露 `tendo_compile_dsl`、`tendo_inspect_rig`、`tendo_eval_and_fix`、`tendo_render_preview`、`tendo_export_assets`。

---

## 快速开始

### 编译双档二进制
```bash
# 全功能版（720 KB，含 PSD/APNG/GIF/MP4/MCP/内置角色）
cargo build --release

# 极简纯 CPU lite 版（655 KB）
cargo build --profile release-lite --no-default-features --features lite
```

### 一键运行内置三角色全格式导出与性能基准
```bash
# 生成全部三套角色的 Contact Sheet、CDT/骨骼线框诊断图、Spine 4.2 资产、PSD、SpriteSheet、APNG、GIF 与 MP4
./target/release/tendo showcase all --out ./showcase_out --fps 60 --media

# 同机实测多核 512x512 60fps 渲染吞吐、图集压缩率与 Spine 导出耗时
./target/release/tendo bench --frames 120 --size 512
```

### 使用声明式 DSL 与自动化体检/MCP
```bash
# 动画体检与自动自愈
./target/release/tendo eval examples/samurai_bot.tendo --autofix --json

# 从 DSL + PSD/PNG 图层一键导出全栈产物
./target/release/tendo build examples/samurai_bot.tendo --out ./dist \
  --formats spine,sheet,apng,gif,mp4,contact,wireframe --autofix

# 直接渲染并自愈任意外部 Spine 4.2 JSON + .atlas 资产
./target/release/tendo render-spine character.json --atlas character.atlas --out ./preview \
  --formats contact,wireframe,apng --autofix

# 纯 Rust 分层 PSD 解包 / 打包（无需 Photoshop 或 Python）
./target/release/tendo psd-unpack character.psd --out ./layers
./target/release/tendo psd-pack ./layers --out ./repacked.psd

# 启动 Slim 5 工具 MCP 服务（stdio JSON-RPC 2.0）
./target/release/tendo mcp
```

---

## 项目文档与报告
- [竞品深度调研报告 (`COMPETITOR_ANALYSIS.md`)](./COMPETITOR_ANALYSIS.md)
- [同机实测基准与体积报告 (`BENCHMARK_REPORT.md`)](./BENCHMARK_REPORT.md)
- [完整本地版本迭代日志 (`ITERATION_LOG.md`)](./ITERATION_LOG.md)

## 许可协议
MIT
