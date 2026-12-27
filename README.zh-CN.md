# Tendo — AI 原生纯 Rust 无头 2D 骨骼网格变形与角色动画引擎

> [English](./README.md) | **简体中文**

**`tendo` v4.2.0** 是一款纯 Rust 从零打造的极致轻量级（**lite 档 719 KB / 全功能档 899 KB**）、AI 原生无头 2D 骨骼绑定、多孤岛约束 Delaunay 三角剖分（CDT）网格蒙皮、Live2D 级多边形蒙版裁剪、IK/碰撞物理仿真与跨平台 **ARM64 NEON + x86_64 SSE2** 全 5 模式 SIMD 加速 60fps 离线渲染引擎，正面替代高价闭源的 **Spine 2D Pro（$389+）** 与 **Live2D Cubism**。

开发者与 AI Agent 只需输入多图层透明 PNG 文件夹、分层 **8/16-bit Adobe PSD（`.psd`，含混合模式、透明度、可见性与 `lsct`/`lsdk` 图层组解析）** 或内置专业 Cubic Bézier 矢量插画部件 —— 支持 **零手写 DSL 一键 `tendo auto-rig`**、15 行声明式 `.tendo` DSL v3 或 **Slim 5 工具 MCP 服务** —— 即可全自动完成：骨骼层级推理与防出血纹理图集打包 → 多孤岛轮廓提取与曲率自适应 CDT 剖分 → 测地线热扩散自动权重绑定 → LBS/DQS 蒙皮 + 多轨姿态平滑 Cross-Fade（`mix_duration`）与真叠加层（`MixBlend::Add`）+ 2-Bone/FABRIK IK + Spine 4.2 原生 14 参数物理 & 胶囊碰撞 Verlet/Spring 物理 + Live2D 动态蒙版裁剪 + 多命名皮肤 + 动画事件 + 双色染色 → `eval --autofix` 动画体检自愈 → 一键导出 **Spine 4.2 兼容 JSON 与紧凑二进制 `.skel` + `.atlas` + 图集 PNG**，以及透明 **Sprite Sheet、零外部依赖单文件 HTML5 Canvas 交互预览页、60fps PNG 序列、动态模糊帧、APNG、GIF89a 与 MP4/WebM**。

---

## 三套原创角色视觉实测（100% 由 `tendo` 精绘、自动绑骨、CDT 蒙皮并 SSAA2× 离线渲染）

### 1. 星穹少女「Lumina Portrait」— 商业 Live2D 级精绘二次元立绘（`640×640` HD、真实动态 `Clipping` 眼白蒙版 + 独立宝石眼球骨骼 + 五元音口型 + 颊部胶囊防穿模发丝物理）
![星穹少女 12 帧微表情胶片带](./docs/previews/lumina_portrait_express_contact.png)
![星穹少女 12 帧五元音对白与追光眨眼](./docs/previews/lumina_portrait_lipsync_aiueo_contact.png)
![星穹少女 CDT 网格与骨骼物理线框诊断图](./docs/previews/lumina_portrait_express_wireframe.png)

### 2. 赛博浪人「Kurogane」— 切面机甲大铠 + 2-Bone IK + 三层混合 Verlet/Spring 物理 + 躯干胶囊碰撞体 + 4× 快门动态模糊斩击
![赛博浪人挥剑 8 帧胶片带](./docs/previews/cyber_ronin_slash_contact.png)
![赛博浪人 4x 快门动态模糊斩击](./docs/previews/cyber_ronin_slash_motionblur_contact.png)
![赛博浪人格挡反击 8 帧胶片带](./docs/previews/cyber_ronin_guard_parry_contact.png)
![赛博浪人多轨混合 奔跑+挥剑](./docs/previews/cyber_ronin_run_slash_contact.png)
![赛博浪人 CDT 网格 + 骨骼 + IK + 物理轨迹诊断图](./docs/previews/cyber_ronin_slash_wireframe.png)

### 3. 星界琉璃龙灵「Aether Leviathan」— 琉璃金脉蝶龙双翼 + 4 条 FABRIK/Verlet 极光丝带尾羽 + 双层星盘光环
![星界龙灵 12 帧飞行循环](./docs/previews/aether_leviathan_fly_contact.png)
![星界龙灵 12 帧俯冲拉升循环](./docs/previews/aether_leviathan_glide_surge_contact.png)
![星界龙灵线框诊断图](./docs/previews/aether_leviathan_fly_wireframe.png)

---

## 核心特性

- **极致轻量化单二进制（零 Electron / 零 JVM / 零 Python）**：仅依赖唯一纯 Rust 压缩库 `miniz_oxide`，跨平台 CI 与 Release 自动化覆盖 **macOS arm64、Linux x86_64、Windows x86_64**：
  - **`release-lite` 纯 CPU 核心档**：**719 KB**（严格 `<= 780 KB`），冷启动 **~3.5–5 ms**。
  - **`release` 全功能满血档（含 Auto-Rig / Spine JSON/`.skel` / 8&16-bit PSD / HTML5 预览 / APNG / GIF / MP4 / MCP / Bézier 精绘与 3 套角色）**：**899 KB**（严格 `<= 990 KB`），冷启动 **~4–5 ms**。
- **零 DSL `tendo auto-rig` + 生产级 8/16-bit 分层 PSD 导入 + 高压缩图集打包**：
  - **`tendo auto-rig <dir|psd> --out <rig.tendo>`**（及 MCP `auto_rig: true`）自动分析图层包围盒、Alpha 质心、重叠邻接关系与语义图层名，一键生成骨骼层级、CDT 槽位、头发/披风/丝带二级物理链与呼吸待机动画！
  - 支持透明 PNG 文件夹、纯 Rust **8-bit / 16-bit 分层 Adobe PSD（`8BPS`，Raw & PackBits RLE）** 自动 16->8-bit 精确降采样，完整解析并暴露图层 **透明度、可见性、混合模式（`Normal`/`Multiply`/`Screen`/`Overlay`/`Additive`）、Unicode `luni` 命名与 `lsct`/`lsdk` 图层组结构**。
  - 自动透明裁边 + **MaxRects Best-Short-Side-Fit** 防出血打包（填充率 **64.7%–82.1%**，相对原始分层 RGBA 最高压缩 **121×**）。
- **多孤岛自适应 CDT 三角剖分 + DQS 抗塌陷蒙皮 + Spine 4.2 / Live2D 高保真特性**：
  - 支持单图层多达 12 个独立不透明孤岛**各自独立 CDT 剖分**（零透明空白桥接三角形）+ 拐角曲率自适应加密（`> 32°` 自动细化）。
  - 网格图 Dijkstra 测地距离 + 离散热扩散（Pinocchio 2D）自动权重 + **LBS / 2D DQS 对偶四元数蒙皮**（`30°–165°` 大角度折弯零糖果纸塌陷）。
  - 原生实现 **Spine 4.2 / Live2D `Attachment::Clipping`** 动态多边形 Stencil 裁剪蒙版、**多命名皮肤（Named Skins）**、**动画事件（Events，含循环跨越触发求值）** 与 **双色染色（Two-Color Tint `dark` / `rgba2`）**！
- **全套运动学、Spine 4.2 原生 14 参数物理、多轨平滑 Cross-Fade 与真叠加层**：
  - Spine 4.2 全部 5 种 `InheritMode`、**1/2-Bone 解析 IK + 多节 FABRIK IK**（200 组随机压测 100% `< 1e-4` 误差）、Transform 约束与弧长参数化三次贝塞尔 Path 约束。
  - **姿态级平滑 Cross-Fade（`set_animation_with_mix`）**：最短弧旋转插值 + 平移/缩放/错切/槽位染色/FFD 顶点全通道无跳变过渡，搭配 **真叠加轨道（`MixBlend::Add`）** 叠加呼吸/受击/口型动画。
  - **原生 Spine 4.2 `PhysicsConstraintData`**（全部 14 项官方参数在 JSON 与 `.skel` 双向无损往返）+ **Verlet / Spring 胶囊碰撞物理**与周期收敛预热（首尾相位误差 `< 0.35 px`）。
- **跨平台全 5 模式 SIMD 混合光栅器（ARM64 NEON + x86_64 SSE2）+ 全栈生产导出**：
  - **双向 Spine 4.2 JSON 与原生紧凑二进制 `.skel`（体积再缩小 `2.6×`！）** + `.atlas` + PNG（完整往返 Named Skins、Events、Two-Color Tint 与 14 参数原生 Physics；Godot / Unity / Unreal / PixiJS / Bevy 开箱即用）。
  - 8 核并行 + **ARM64 NEON & x86_64 SSE2 全 5 混合模式预乘 Alpha SIMD（`Normal` / `Additive` / `Multiply` / `Screen` / `Overlay`）+ 精确扫描线区间裁剪 + 2×2 SSAA + 多子帧 `--motion-blur`**，Apple M1 实测 `512×512` 1× 高达 **433–1,045+ fps**，SSAA 2× 高达 **71–194+ fps**！
  - 一键导出透明 **Sprite Sheet + JSON、零外部 CDN 依赖单文件 HTML5 Canvas 交互预览（`--formats html`）、60fps PNG 序列、原生 APNG、透明 GIF89a 与 H.264 MP4 / VP9 WebM**。
- **AI 原生开发闭环**：
  - **`.tendo` 声明式 DSL v3**：支持骨骼、CDT 槽位、IK/FABRIK/Path、`blendshape`、`clipping` 蒙版、`physics` 与 `capsule` 胶囊碰撞体。
  - **`eval --autofix`** 6 维动画体检自愈 + **Slim 5 工具 MCP 服务（`tendo mcp`）**。

---

## 快速开始

### 编译双档二进制
```bash
# 全功能版（899 KB，含 Auto-Rig、Spine JSON/.skel、8/16-bit PSD、HTML5 预览、APNG、GIF、MP4、MCP 与 3 套精绘角色）
cargo build --release

# 极简纯 CPU lite 版（719 KB）
cargo build --profile release-lite --no-default-features --features lite
```

### 一键运行内置三角色全格式导出与性能基准
```bash
# 导出全部三套角色的 Contact Sheet、动态模糊斩击、线框诊断图、Spine 4.2 JSON + .skel、PSD、SpriteSheet、APNG、GIF 与 MP4
./target/release/tendo showcase all --out ./showcase_out --fps 60 --media

# 同机实测 8 核 NEON SIMD 512x512 渲染吞吐与图集压缩率
./target/release/tendo bench --frames 120 --size 512
```

### 零 DSL 自动绑骨、声明式 DSL v3、直接渲染 Spine `.skel`/`.json` 与 MCP
```bash
# 零 DSL 一键从分层 PSD 或 PNG 文件夹自动推导骨骼、物理链与待机动画
./target/release/tendo auto-rig character.psd --out ./character.tendo --name hero

# 动画体检与自动自愈
./target/release/tendo eval examples/samurai_bot.tendo --autofix --json

# 从 DSL + PSD/PNG 一键构建 Spine JSON + 二进制 .skel + 单文件 HTML5 交互预览 + 3x 动态模糊序列/视频
./target/release/tendo build examples/samurai_bot.tendo --out ./dist --motion-blur 3 \
  --formats spine,skel,sheet,html,apng,gif,mp4,contact,wireframe --autofix

# 直接无头渲染并自愈任意外部 Spine 4.2 .json 或二进制 .skel + .atlas 资产（支持单文件 HTML5 预览）
./target/release/tendo render-spine character.skel --atlas character.atlas --out ./preview \
  --formats contact,wireframe,html,apng --autofix

# 纯 Rust 分层 PSD 解包 / 打包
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
