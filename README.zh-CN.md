# Tendo — AI 原生纯 Rust 无头 2D 骨骼网格变形与角色动画引擎

> [English](./README.md) | **简体中文**

**`tendo` v4.5.31** 是一款纯 Rust 从零打造的极致轻量级（**lite 档 946 KB / 全功能档 1,126 KB** — 基于 `-Wl,-map` 专项无损瘦身双档直降 **-32 KB**、全库零 `HashMap`/`hashbrown`！**224 Full / 170 Lite 测试全绿**）、AI 原生无头 2D 骨骼绑定、多孤岛约束 Delaunay 三角剖分（CDT）网格蒙皮、**2D 网格蒙皮质量审计与 GPU 4 骨骼权重自动修复引擎（`audit_skinning_qa` / `fix_mesh_weights` / `tendo fix-weights` + `tendo validate` CI 卡点 + `WasmSession::audit_skinning_json`：全自动检出并一键修复未归一化/NaN/负权重/越界骨索引、超 GPU 4 骨影响上限、零权重孤儿顶点及退化/越界三角形至 0 缺陷！）**、**叠加层增量动画提取与按权重烘焙合成引擎（`extract_additive_clip` / `apply_additive_clip` / `tendo additive`：受击抖动/后坐力/瞄准增量按精确线性权重叠加至任意基础动作，严格 2:1 线性且下半身未受影响骨骼 100% 保持原姿态！）**、**规范 `.tendo` 源码格式化与 CI 卡点（`format_tendo_dsl` / `tendo fmt --check -w`：严格幂等 `fmt(fmt(x)) == fmt(x)`）**、**角色图集死图剔除与显存紧凑重打包器（`repack_rig_atlas` / `tendo atlas-repack`：自动剔除 `skin-bake`/`prune` 后残留的孤立废图，兼容 90° 旋转切图与 `--bleed`/`--premultiply`，削减 50%+ 图集显存且可见像素 0 误差！）**、**Spine 4.2 / DragonBones → 人类可读 `.tendo` DSL 反编译器（`export_tendo_dsl` / `tendo convert --out *.tendo`：完整打通双向闭环，重编译姿态偏差 `< 1e-3`！）**、**全角色一键紧致轮廓网格降 Overdraw 优化器（`optimize_rig_tight_meshes` / `tendo tight-mesh`：遍历默认与全部命名皮肤静态 `RegionAttachment`，从 `.atlas` 自动提取子图含 90° 旋转切图与反射绕序校正，按节省率阈值原位升级为标准 Spine 4.2 `MeshAttachment`，总 GPU Fill-Rate 节省 `> 20%` 且 0 像素裁切丢失！）**、**透明 PNG 紧致轮廓凸包网格自动追踪器（`trace_alpha_hull_mesh` / `tendo trace-mesh`：Andrew 单调链 + 外法线外扩 + 保包容性外部简化，100% 严格包围不透明像素同时削减手游 15%–50%+ GPU 透明过度绘制 Fill-Rate！）**、**全约束通用烘焙器（`bake_all_constraints` / `tendo bake-all`：IK + FABRIK + Transform + Path + Physics → 0 约束 100% 确定性纯 FK 关键帧，`< 0.2°` 精度，兼容 Spine 3.8/4.2/`.skel`）**、**GPU 抗黑边透明通道边缘溢色修复与预乘 Alpha 处理器（`bleed_alpha_edges` / `premultiply_alpha` / `tendo atlas-fix` + `tendo sheet --bleed --premultiply`）**、**IK/FABRIK 一键烘焙为纯 FK 确定性关键帧（`bake_ik_to_fk` / `tendo bake-ik --strip-ik`，`< 0.1°` 精度）**、**工作室批量角色构建与质检流水线（`tendo batch`，自动汇总 `batch_report.json`）**、**全动作四引擎大满贯大师精灵表导出器（`export_master_sprite_sheet` / `tendo sheet` — 单张共享 `master_sheet.png` + 统一 Aseprite `frameTags`、TexturePacker `animations`、多动作 Godot 4 `SpriteFrames .tres` 与 Unity 2D `.png.meta`）**、**角色骨骼/槽位/动作/皮肤安全重命名重构器（`rename_rig_symbols` / `tendo rename` — 支持同时互换、冲突严检、0 悬空引用且姿态零偏差 `< 1e-5`）**、**单帧定格姿态库提取与高清透明立绘快照（`extract_pose_clip` / `tendo pose --png --autocrop`，全约束求解世界矩阵精确反解 `< 1e-4` 含镜像与切变）**、**连招/过场多段动画无缝串接编排器（`concat_clips` / `tendo concat`，支持 `slice_clip` 精确逆运算与最短弧 `--crossfade` 平滑桥接）**、**移动端角色运行时 RAM 与 GPU 显存（RGBA8 / 1.33× Mipmap / ASTC 4×4）预算审计仪与 CI 门禁（`estimate_rig_budget` / `tendo budget --max-vram-kb`）**、**多引擎强类型动画/皮肤/事件/挂点常量代码生成器（`generate_bindings` / `tendo codegen`：Rust / TypeScript / Unity C# / Godot 4 GDScript）**、**长动画 de Casteljau 贝塞尔精确子片段切片器（`slice_clip` / `tendo slice`）**、**骨架死骨/空槽/孤立事件无损清扫器（`prune_rig_assets` / `tendo prune`）**、**零手工程序化六大游戏动作生成器（`generate_procedural_clip` / `tendo auto-anim`：`idle` 呼吸 / `walk` 行走 / `run` 冲刺 / `jump` 挤压拉伸跳跃 / `attack` 挥砍+自动 `"hit"` 打击事件 / `sway` 尾链行波）**、**万能跨格式骨骼动画一键转换器（`tendo convert`：`.tendo` / DragonBones 5.5 / Spine 4.2 & 3.8 JSON / 二进制 `.skel` 任意互转与可选 `--optimize` 压缩率统计）**、**静态图元规则网格细分 + 骨骼线段胶囊平滑自动蒙皮引擎（`subdivide_region_to_mesh` / `auto_weight_mesh` / `tendo auto-weight`）**、纯 Rust **SVG 矢量分层导入器（`tendo import-svg`）**、**DragonBones 5.5（`*_ske.json`）原生导入与一键迁移**、**Spine 3.8 经典运行时向后兼容导出器（`export_spine_38_json` / `--spine-version 3.8|4.2`）**、**多人动画师协同动作库合并与剪枝工具（`merge_clips` / `filter_clips` / `tendo merge-clips`）**、**移动端 GPU Draw-Call 合批打断审计（`audit_draw_calls`）与工作室 CI 批量质检门禁（`tendo validate --max-draw-calls --strict --json`）**、**动画循环跳变与 IK 翻转运动学质检审计（`audit_motion_qa` / `motionQa`）+ 变速/精确贝塞尔倒放/自动循环接缝修复器（`retime_clip` / `heal_loop_seam` / `tendo retime`）**、**跨骨架比例自适应动画重定向迁移器（`retarget_animation` / `tendo retarget`）**、**多档分辨率 `@0.5x`/`@0.25x` LOD 骨架与预乘 Alpha 图集一键无损缩放（`scale_rig` / `scale_atlas` / `tendo scale`）**、**物理模拟一键烘焙为确定性无缝循环关键帧（`bake_physics_to_keyframes` / `tendo bake-physics`）**、**矢量骨架与约束拓扑蓝图导出（`export_rig_svg` / `tendo rig-svg`）**、**帧精确音效/VFX 事件 Cue Sheet（`tendo events`）与动作/格斗游戏逐帧碰撞盒与挂点表导出（`extract_frame_hitboxes` / `tendo hitboxes`）**、**Spine `.atlas` 工业级逆向解包器（`tendo atlas-unpack`）**、**无损 RDP 关键帧精简优化器（`tendo optimize`）**、**最短弧过渡混合与骨骼子树遮罩分层（`tendo blend`）**、**RPG 多皮肤组合烘焙与孤立附件裁切（`tendo skin-bake` / `--skin A,B`）**、Live2D 级 **`WarpDeformer` 晶格笼变形器**、2.5D 参数网格与多边形蒙版裁剪、纯 Rust WAV 音频自动口型同步、浏览器原生 **WASM 零拷贝帧缓冲 API（含 `crossfade` / `eval_blended_pose` / `set_track_bone_mask` / 实时碰撞盒与挂点 JSON 查询）**、**动画师洋葱皮轨迹重影（`--onion-skin 1..3`）**、**一键水平镜像骨架与动画（`tendo mirror`）**、IK/路径与物理时间轴/碰撞物理仿真与跨平台 **ARM64 NEON + x86_64 SSE2** 全 5 模式 SIMD 加速 60fps 离线渲染引擎，正面替代高价闭源的 **Spine 2D Pro（$389+）** 与 **Live2D Cubism**。

开发者与 AI Agent 只需输入多图层透明 PNG 文件夹、分层 **8/16-bit Adobe PSD（`.psd`，含混合模式、透明度、可见性与 `lsct`/`lsdk` 图层组解析）**、**Illustrator/Figma 导出的 `.svg` 矢量角色（`tendo import-svg --auto-rig`）**、**DragonBones 5.5 `*_ske.json` 骨骼资产**（`tendo build` / `inspect` / `diff` / `render-spine` 自动识别，一键迁移至 Spine 4.2 JSON / `.skel` / Godot / Unity / HTML5）、`.wav` 语音文件（`tendo lipsync`）或内置专业 Cubic Bézier 矢量插画部件 —— 支持 **零手写 DSL 一键 `tendo auto-rig`**、声明式 `.tendo` DSL v3（含 `warp_deformer` 晶格笼、`param_grid` 2.5D 参数网格、`draw_order` 渲染层级、`attach` 附件切换、`hitbox` 多边形碰撞盒、`point` 特效挂点、路径约束 `position`/`spacing`/`mix` 与物理约束 `wind`/`gravity`/`mix`/`strength`/`damping`/`reset` 时间轴）、**Slim 5 工具 MCP 服务** 或浏览器 WebAssembly（`WasmSession`） —— 即可全自动完成：骨骼层级推理与防出血纹理图集打包（亦支持 `tendo atlas-unpack` 将任意多页 Spine `.atlas` 逆旋转+透明偏移无损还原为独立 PNG） → 多孤岛轮廓提取与曲率自适应 CDT 剖分 → 测地线热扩散自动权重绑定 → LBS/DQS 蒙皮 + Live2D `WarpDeformer` 双三次/Bernstein 晶格笼与 2.5D 双线性参数网格（`ParamAngleX/Y`、`ParamBodyAngleX`、`ParamEyeBallX/Y`、`ParamBreath`）+ **严格最短弧多动作平滑 Cross-Fade（`blend_local_poses` / `bake_transition_clip` / `tendo blend`）与上下半身 `BoneMask` 骨骼子树遮罩分层** & 真叠加层（`MixBlend::Add`）+ 2-Bone/FABRIK IK + **Spine 4.2 路径约束（`position`/`spacing`/`mix`）与物理约束动画时间轴（`wind`/`gravity`/`mix`/`strength`/`damping`/`inertia`/`mass`/`reset`）** + Spine 4.2 原生 14 参数物理 & 胶囊碰撞 Verlet/Spring 物理 + Live2D 动态蒙版裁剪 + **动态槽位渲染序（`drawOrder`）、槽位附件帧切换（`SlotAttachmentTimeline`）、可变形多边形碰撞盒（`Attachment::BoundingBox`）与 VFX/武器挂点（`Attachment::Point`）** + **多命名皮肤与 RPG 换装多皮肤组合烘焙（`compose_skins` / `tendo skin-bake --prune`）** + 动画事件 + 双色染色 → `tendo inspect`（内置 **`motionQa`** 循环跳变、60 FPS 角速度/IK 翻转尖峰、死骨与空槽检测）/ `tendo mirror` / `tendo blend` / `tendo skin-bake` / `tendo optimize` / `tendo diff --json` 毫秒级诊断、一键镜像、过渡烘焙、换装裁切、无损关键帧瘦身与语义差异对比、`eval --autofix` 动画体检自愈 → 一键导出 **Spine 4.2 兼容 JSON 与紧凑二进制 `.skel` + `.atlas` + 图集 PNG**，以及透明 **Sprite Sheet（支持 `--autocrop` 与 `--sheet-format texturepacker|aseprite|all` 直通 PixiJS / Phaser 3 / Cocos / Aseprite）、零插件 Godot 4 `SpriteFrames`（`.tres`，`--formats godot`）、Unity 2D 自动切片 `.png.meta`（`--formats unity`）、零 JS 纯 CSS `@keyframes`（`--formats css`）、零 CDN 单文件 HTML5 Live2D/Spine 交互检视器（支持多动画切换与可调 Crossfade 淡入淡出、实时骨骼/CDT 网格/WarpDeformer 晶格笼/绿色虚线 Hitbox/挂点准星/洋葱皮重影切换、多命名皮肤切换、2.5D 参数滑块与动画事件弹窗/日志）、60fps PNG 序列、洋葱皮/动态模糊帧、APNG、GIF89a 与 MP4/WebM**。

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

- **极致轻量化单二进制 + 浏览器原生 WASM API + 100% 零生产 Unwrap 加固**：仅依赖唯一纯 Rust 压缩库 `miniz_oxide`，全仓库 **`src/**/*.rs` 零生产 `.unwrap()/.expect()`（0 处）**；内置零依赖 **`WasmSession`**（`src/wasm_api.rs`，通过 `wasm32-unknown-unknown` 完整构建校验），支持浏览器端直接零拷贝 RGBA8 帧渲染、实时参数调节与时间轴推进；CI 与 Release 覆盖 **macOS arm64、Linux x86_64、Windows x86_64**：
  - **`release-lite` 纯 CPU 核心档**：**946 KB**（`968,960 B`，通过 `-Wl,-map` 专项无损瘦身：deflate-9 内嵌模板、`JsonObj` 紧凑构建器、类型擦除排序与跨模块去重，较 `v4.5.30` 逆向净降 **`-32.9 KB` / 回收 2 页 16 KB Mach-O 分页**，`<= 955 KB`，全库零 `HashMap`/`hashbrown`/`SipHash`），冷启动 **~3.5–5 ms**。
  - **`release` 全功能满血档（含 2D 网格蒙皮质量审计与 GPU 4 骨自动修复 `tendo fix-weights` / 叠加层增量动画引擎 `tendo additive` / 规范 `.tendo` 源码格式化 `tendo fmt` / 死图剔除与紧凑图集重打包 `tendo atlas-repack` / Spine&DragonBones→`.tendo` 反编译 `export_tendo_dsl` / 全角色紧致网格降 Overdraw 优化器 `tendo tight-mesh` / 紧致轮廓省过绘网格追踪 `tendo trace-mesh` / 全约束通用纯 FK 烘焙 `tendo bake-all` / GPU 抗黑边溢色与预乘 Alpha `tendo atlas-fix` / IK→FK 确定性烘焙 `tendo bake-ik` / 工作室批量构建流水线 `tendo batch` / 全动作四引擎大师精灵表 `tendo sheet` 含 `--bleed`/`--premultiply` 与 Aseprite+TexturePacker+Godot+Unity / 角色符号安全重命名重构器 `tendo rename` / 单帧定格姿态与高清立绘快照 `tendo pose` / 多段连招无缝串接 `tendo concat` / RAM&VRAM 显存预算审计 `tendo budget` / 多引擎强类型绑定代码生成 `tendo codegen` / 长动画精确子片段切片 `tendo slice` / 死骨空槽无损清扫 `tendo prune` / 六大游戏动作程序化生成 `tendo auto-anim` / 万能跨格式一键转换 `tendo convert` / 静态图元细分与骨骼胶囊自动蒙皮 `tendo auto-weight` / 多人协同动作库合并与剪枝 `tendo merge-clips` / Spine 3.8 经典导出 `--spine-version 3.8` / GPU Draw-Call 审计与 `tendo validate` CI 门禁 / `tendo bake-physics` 物理烘焙关键帧 / `tendo rig-svg` 矢量骨架蓝图 / `tendo scale` 多档 LOD 骨架图集缩放 / `tendo retarget` 跨骨架动画重定向 / `tendo hitboxes` 逐帧碰撞盒挂点表 / `tendo retime` 变速/倒放/循环接缝自愈 / `tendo events` Cue Sheet / DragonBones 5.5 导入 / 运动学质检 `motionQa` / `tendo skin-bake` / TexturePacker & Aseprite JSON / `tendo blend` 最短弧过渡与 `BoneMask` / 物理时间轴 / `tendo optimize` / 路径时间轴 / `tendo atlas-unpack` / 洋葱皮 `--onion-skin` / 一键镜像 `tendo mirror` / SVG 导入 / 动态 `drawOrder` & `SlotAttachment` / `BoundingBox` 碰撞盒 / `Point` 特效挂点 / `tendo inspect` & `diff` / Godot 4 `.tres` / Unity `.png.meta` / 纯 CSS `@keyframes` / `--autocrop` 精灵图集 / WarpDeformer / WASM API 含 Crossfade 与蒙皮质检 / Auto-Rig / WAV 口型 / 2.5D 参数网格 / Spine JSON/`.skel` / 8&16-bit PSD / 升级版 HTML5 检视器含 Crossfade / APNG / GIF / MP4 / MCP / Bézier 精绘与 3 套角色）**：**1,126 KB**（`1,153,232 B`，较 `v4.5.30` 净降 **`-32.9 KB`**，`1.10 MB <= 1,130 KB`），冷启动 **~4–5 ms**。
- **纯 Rust SVG 矢量分层导入 + 零 DSL `tendo auto-rig` + WAV 自动口型同步 + 8/16-bit 分层 PSD**：
  - **`tendo import-svg <character.svg> --out <layers_dir> [--size 512] [--auto-rig]`**（`src/svg_io.rs`）零新增依赖解析 `<svg viewBox>`、命名分组 `<g id="...">`、`<path d="M/m/L/l/H/h/V/v/C/c/S/s/Q/q/T/t/Z/z">`、`<rect>`、`<circle>`、`<ellipse>`、`<polygon>`、hex/rgb 填充描边透明度及 `transform="translate/scale/rotate"`，依托内置抗锯齿 Bézier 光栅器输出对齐透明图层 PNG，加 `--auto-rig` 即可 **1 条命令完成 `.svg` → 分层 PNG → CDT 绑骨 `.tendo` + 呼吸待机动画**！
  - **`tendo auto-rig <dir|psd|svg> --out <rig.tendo>`**（及 MCP `auto_rig: true`）自动分析图层包围盒、Alpha 质心、重叠邻接关系与语义图层名，一键生成骨骼层级、CDT 槽位、头发/披风/丝带二级物理链与呼吸待机动画！
  - **`tendo lipsync <audio.wav> --out <lipsync.tendo|json>`**：零额外依赖解析 8/16-bit PCM 与 32-bit 浮点 WAV 音频（单/多声道），基于 7 频点 Goertzel 共振峰能量 + RMS/过零率迟滞滤波自动输出平滑 **A / I / U / E / O / Silence** 口型 BlendShape 与下颌关键帧。
  - 支持透明 PNG 文件夹、纯 Rust **8-bit / 16-bit 分层 Adobe PSD（`8BPS`，Raw & PackBits RLE）** 自动 16->8-bit 精确降采样，完整解析 **透明度、可见性、混合模式（`Normal`/`Multiply`/`Screen`/`Overlay`/`Additive`）、Unicode `luni` 命名与 `lsct`/`lsdk` 图层组结构**。
- **Live2D 级 `WarpDeformer` 晶格笼 + 2.5D 参数网格 + 多孤岛 CDT 蒙皮 + Spine 4.2 高保真特性**：
  - **`WarpDeformer` 晶格笼变形器（`src/deformer.rs` / DSL `warp_deformer`）**：支持可配置 $M \times N$ 控制点网格（`3×3`、`4×4` 等）与精确恒等 **Bilinear**、$C^1$ 平滑 **Bicubic Catmull-Rom**、$C^\infty$ **Bernstein-Bézier** 曲面插值，将刘海/脸廓/裙摆网格嵌套其中并直接绑定至 `ParamRig` 联动变形！
  - **2D 双线性参数空间变形器（`ParamRig` / DSL `param_grid`）**：将连续参数（`ParamAngleX`、`ParamAngleY`、`ParamBodyAngleX`、`ParamEyeBallX/Y`、`ParamBreath`）映射到 1D/2D 骨骼变换、FFD 顶点与 `WarpDeformer` 晶格偏移网格，并在 `--formats html` 单文件预览中内嵌实时交互滑块！
  - 多孤岛独立 CDT 剖分 + 测地热扩散权重 + **LBS / 2D DQS** 蒙皮 + **Spine 4.2 / Live2D `Attachment::Clipping`** 动态裁剪蒙版、**动态槽位渲染序（`drawOrder`）与附件帧切换（`SlotAttachmentTimeline` / DSL `attach`）**、**刚性/蒙皮可变形多边形碰撞盒（`Attachment::BoundingBox` / DSL `hitbox`）与 VFX/武器挂点（`Attachment::Point` / DSL `point` / `compute_world_points`）**、**多命名皮肤（Named Skins）**、**动画事件（Events）** 与 **双色染色（Two-Color Tint `dark` / `rgba2`）**！
- **全套运动学、Spine 4.2 原生 14 参数物理、多轨平滑 Cross-Fade 与真叠加层**：
  - Spine 4.2 全部 5 种 `InheritMode`、**1/2-Bone 解析 IK + 多节 FABRIK IK**、Transform 约束与弧长参数化三次贝塞尔 Path 约束（含 **`position` / `spacing` / `mix` 完整动画时间轴**，支持 `.tendo` DSL、Spine 4.2 JSON 与 `.skel` 双向无损往返）。
  - **严格最短弧姿态平滑 Cross-Fade（`blend_local_poses` / `bake_transition_clip` / `set_animation_with_mix` / `tendo blend`）+ 上下半身 `BoneMask` 骨骼子树遮罩分层** + **真叠加轨道（`MixBlend::Add`）** + **原生 Spine 4.2 `PhysicsConstraintData`**（全部 14 项官方参数 + **`wind` / `gravity` / `mix` / `strength` / `damping` / `inertia` / `mass` / `reset` 动态物理时间轴**在 `.tendo` DSL、JSON 与 `.skel` 双向无损往返）+ **Verlet / Spring 胶囊碰撞物理**。
- **跨平台全 5 模式 SIMD 混合光栅器（ARM64 NEON + x86_64 SSE2）+ 全栈生产导出**：
  - **双向 Spine 4.2 JSON 与原生紧凑二进制 `.skel`（体积再缩小 `2.6×`！）** + `.atlas` + PNG。
  - 8 核并行 + **ARM64 NEON & x86_64 SSE2 全 5 混合模式预乘 Alpha SIMD（`Normal` / `Additive` / `Multiply` / `Screen` / `Overlay`）+ 2×2 SSAA + 洋葱皮轨迹重影 `--onion-skin 1..3`（前帧青色/后帧品红）+ `--motion-blur`**，Apple M1 实测 `512×512` 1× 高达 **598–1,332 fps**，SSAA 2× 高达 **170–398 fps**！
  - 一键导出透明 **Sprite Sheet + JSON（支持 `--autocrop` 透明边联合自动裁剪及 TexturePacker/Godot/Unity `sourceSize`/`spriteSourceSize`/`pivot` 元数据）、零插件 Godot 4 `SpriteFrames`（`.tres`，`format=3`，`--formats godot`）、Unity 2D 自动切片 `.png.meta`（`--formats unity`，`spriteMode: 2`、左下角 Y-up 坐标与精确 `--autocrop` 轴心）、零 JS 纯 CSS `@keyframes`（`--formats css`，`steps(N)` + HTML 片段）、零 CDN 单文件 HTML5 Live2D/Spine 交互检视器（`--formats html`，支持骨骼/CDT 网格/WarpDeformer 晶格笼/绿色虚线 Hitbox/挂点准星/洋葱皮轨迹重影切换、多命名皮肤选择器、2.5D 参数滑块与动画事件弹窗/日志）、60fps PNG 序列、原生 APNG、透明 GIF89a 与 H.264 MP4 / VP9 WebM**。
- **AI 原生开发闭环**：
  - **`.tendo` 声明式 DSL v3**：支持骨骼、CDT 槽位、IK/FABRIK/Path、`blendshape`、`clipping` 蒙版、`physics` 与 `capsule` 胶囊碰撞体。
  - **`eval --autofix`** 6 维动画体检自愈 + **Slim 5 工具 MCP 服务（`tendo mcp`）**。

---

## 快速开始

### 编译双档二进制
```bash
# 全功能版（1,126 KB，含 tendo fix-weights、tendo additive、tendo fmt、tendo atlas-repack、export_tendo_dsl、tendo tight-mesh、tendo trace-mesh、tendo bake-all、tendo atlas-fix、tendo bake-ik、tendo batch、tendo sheet 四引擎大满贯、tendo rename、tendo pose、tendo concat、tendo budget、tendo codegen、tendo slice、tendo prune、tendo auto-anim 六大动作、tendo convert、tendo auto-weight、tendo merge-clips、Spine 3.8 导出、GPU Draw-Call 审计与 tendo validate CI 门禁、tendo bake-physics、tendo rig-svg、tendo scale、tendo retarget、tendo hitboxes、tendo retime、tendo events、DragonBones 5.5 导入、运动学质检 motionQa、tendo skin-bake、TexturePacker/Aseprite JSON、tendo blend、物理时间轴、tendo optimize、路径时间轴、atlas-unpack、洋葱皮、tendo mirror、SVG 导入、drawOrder、SlotAttachment、BoundingBox 碰撞盒、Point 挂点、tendo inspect/diff、Godot 4 .tres、Unity .png.meta、CSS @keyframes、--autocrop、Auto-Rig、WAV 口型、WarpDeformer、2.5D 参数网格、WASM API、Spine JSON/.skel、8/16-bit PSD、升级版 HTML5 检视器含 Crossfade、APNG、GIF、MP4、MCP 与 3 套精绘角色）
cargo build --release

# 极简纯 CPU lite 版（946 KB，全库零 HashMap/hashbrown）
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
# 单命令从 Illustrator/Figma .svg -> 分层透明 PNG -> CDT 自动绑骨 .tendo + 呼吸待机动画
./target/release/tendo import-svg character.svg --out ./svg_layers --size 512 --auto-rig

# 零 DSL 一键从分层 PSD、SVG 或 PNG 文件夹自动推导骨骼、物理链与待机动画
./target/release/tendo auto-rig character.psd --out ./character.tendo --name hero

# 纯 Rust WAV 音频自动提取 A/I/U/E/O 口型关键帧（导出 .tendo 或 .json）
./target/release/tendo lipsync dialogue.wav --out ./lipsync.tendo --fps 60 --slot mouth --jaw jaw

# 毫秒级零渲染结构体检（含 motionQa 循环跳变与 IK 翻转审计）、DragonBones 5.5 一键迁移、镜像、上下半身遮罩过渡混合、RPG 多皮肤烘焙、无损关键帧精简与语义差异对比
./target/release/tendo inspect examples/samurai_bot.tendo --json
./target/release/tendo build dragon_ske.json --out ./migrated_spine --formats spine,skel
./target/release/tendo mirror hero_right.skel --out hero_left.skel
./target/release/tendo blend hero.skel --from run --to slash --duration 0.25 --mask-bone chest --out hero_blended.skel
./target/release/tendo skin-bake rpg.skel --skins "knight_armor,fire_weapon" --name paladin --prune --out paladin.skel
./target/release/tendo optimize baked_60fps.skel --out baked_opt.skel --tolerance 0.001 --json
./target/release/tendo retime hero.skel --clip walk --speed 1.5 --reverse --heal-loop --out hero_retimed.skel
./target/release/tendo retarget knight.skel --onto goblin.skel --clip run --map "sword_arm=dagger_arm" --scale-translations --out goblin_run.skel --json
./target/release/tendo scale hero_hd.skel --factor 0.5 --atlas hero_hd.atlas --out hero_mobile.skel
./target/release/tendo bake-physics cape_hero.skel --clip run --fps 30 --warmup 2 --tolerance 0.05 --strip-physics --spine-version 3.8 --out cape_38.json --json
./target/release/tendo bake-ik ik_hero.skel --fps 30 --tolerance 0.05 --strip-ik --out ik_hero_fk.skel --json
./target/release/tendo bake-all complex_hero.skel --fps 30 --warmup 2 --tolerance 0.05 --out pure_fk.skel --json
./target/release/tendo atlas-fix sprite_atlas.png --bleed 2 --out sprite_atlas_clean.png
./target/release/tendo atlas-repack hero_pruned.skel --atlas bloated.atlas --out compact.atlas --padding 2 --json
./target/release/tendo trace-mesh weapon.png --threshold 10 --padding 2 --max-verts 10 --out weapon_mesh.json --json
./target/release/tendo tight-mesh hero.skel --atlas hero.atlas --min-savings 10 --out hero_tight.skel --json
./target/release/tendo fix-weights hero_raw.json --max-influences 4 --out hero_fixed.skel --json
./target/release/tendo batch ./assets/characters --out ./dist/rigs --prune --optimize 0.01 --scale 0.5 --format skel --json
./target/release/tendo merge-clips hero_base.skel --from hero_locomotion.skel --from hero_combat.skel --drop debug_test --out hero_merged.skel --json
./target/release/tendo auto-weight cape_hero.json --slot cape --bones cape_1,cape_2,cape_3 --subdivide 4x8 --falloff 2.5 --out cape_weighted.skel --json
./target/release/tendo auto-anim hero.skel --kind attack --duration 0.8 --out hero_attack.skel --json
./target/release/tendo prune dirty_hero.skel --out clean_hero.skel --json
./target/release/tendo slice reel.skel --clip combo_reel --start 0.5 --end 2.0 --name strike --only --out strike.skel
./target/release/tendo concat hero.skel --clips windup,slash_1,slash_2 --crossfade 0.12 --name combo --out combo.skel
./target/release/tendo additive hero.skel --base run --overlay recoil --weight 0.8 --name run_recoil --out hero_add.skel
./target/release/tendo fmt examples/samurai_bot.tendo --check
./target/release/tendo pose hero.skel --clip slash --time 0.35 --name victory --out victory.skel --png victory_card.png --autocrop
./target/release/tendo sheet hero.skel --fps 24 --size 256 --autocrop --format all --out ./master_sheet
./target/release/tendo rename outsource.json --bones "ArmL=arm_l,ArmR=arm_r" --clips "Anim_01=idle" --out hero_clean.skel --json
./target/release/tendo budget ./assets/characters --max-vram-kb 2048 --json
./target/release/tendo codegen hero.skel --lang ts --out hero_rig.ts
./target/release/tendo convert dragon_ske.json --optimize 0.001 --out hero.skel --json
./target/release/tendo convert hero.skel --out hero_decompiled.tendo --json
./target/release/tendo validate ./assets/characters --max-draw-calls 4 --strict --json
./target/release/tendo rig-svg hero.skel --clip idle --time 0.25 --out hero_blueprint.svg
./target/release/tendo events hero.skel --fps 60 --format csv
./target/release/tendo hitboxes fighter.skel --clip slash --fps 30 --out hitboxes.json
./target/release/tendo diff hero_v1.skel hero_v2.skel --json

# 从 DSL + PSD/PNG 一键构建 Spine + TexturePacker/PixiJS/Aseprite + Godot 4 + Unity + CSS + HTML5 检视器
./target/release/tendo build examples/samurai_bot.tendo --out ./dist --motion-blur 3 --onion-skin 2 --autocrop \
  --sheet-format all --formats spine,skel,sheet,godot,unity,css,html,apng,gif,mp4,contact,wireframe --autofix

# 直接无头渲染并自愈任意外部 Spine 4.2 .json 或二进制 .skel + .atlas 资产（支持单文件 HTML5 预览）
./target/release/tendo render-spine character.skel --atlas character.atlas --out ./preview \
  --formats contact,wireframe,html,apng --autofix

# 工业级 Spine .atlas 逆向解包（支持多页、90° 旋转切图精确逆旋转还原与透明留白偏移复原 + manifest.json）
./target/release/tendo atlas-unpack character.atlas --out ./unpacked_layers --restore-offsets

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
