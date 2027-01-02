# HyperFrames `path-traced-3d` 诊断阶段

2027-01-02，在 HyperFrames 固定提交
`b458ab34d1acc6dd497383ac9dd2ccfca9172247` 上检查最后一个官方项目
`registry/examples/path-traced-3d`。原始 1920×1080 项目仍**没有通过**，因此官方覆盖
保持 **8/9**。本阶段把“进入 Three.js 后立即崩溃且没有可诊断信息”推进到能够生成可见的
派生低分辨率帧，并明确暴露出 PBR/PMREM 的质量与性能门槛。原始输入、输出哈希和度量见
[诊断 JSON](hyperframes-path-traced-3d-diagnostic.json)。

## 已修复的真实阻断

- 相对 CLI HTML 入口的模块名和脚本基目录未规范化，外部入口和 inline module 会把相对
  import 再拼一次目录或丢掉 `..`。现在两者都从真实绝对目录解析；相对入口回归通过。
- 三条 Three.js 启动所需的 Web 基础接口之前缺失：`AbortController`/`AbortSignal`、
  `HTMLElement.dataset`，以及 WebGL2 context 的创建入口。它们现在有状态、属性映射和幂等
  行为测试；WebGL2 仍复用现有 WebGL 状态机，并未被声称为完整 WebGL2。
- GLSL ES 3.00 现在有独立提升路径：只保留一个版本头，去除 ES precision/兼容宏，转换
  shader I/O，拆分 combined sampler，并在 `texture*`、`textureLod/Grad/Proj*` 调用点重组
  texture 与 sampler。带空白的旧式函数调用也会按完整标识符处理。
- Naga 前端缺少的 `modf` 由四个等价的 float/vector helper 实现；执行器补上 `reflect()`，
  fragment 输出接受 shader 自己声明的 location 0 输出（Three 使用 `pc_fragColor`）。
- WebGL2 增加 VAO 对象和布局重放、不可变 2D texture storage，以及常用 RGBA half/float
  常量和上传转换。当前高精度纹理在软件颜色面中仍落为 RGBA8，因此这只是可运行支撑，
  不是 HDR 数值等价。3D texture、MRT、多样本与 half-float render target 的真实精度尚未完成。
- HyperFrames 的 `hf-seek` 现在通过 `waitUntil` 注册帧工作；Promise 可以由 microtask 或虚拟
  定时器链收敛，并设有 4096 个虚拟计时回合的超时。Three 的 `compileAsync` 定时轮询因此
  能被等待，而不会被退出码掩盖。
- `render-web-preview` 的 JSON 输出增加 `diagnostics`。控制台错误和带操作名称的 WebGL
  失败会出现在回执中；`RW_GLSL_FAIL_TRACE=1` 可进一步定位 draw 失败的阶段。

## 可见输出与门槛

为了缩短诊断周期，验收脚本只把派生副本的 viewport、根 `data-width/data-height` 从
1920×1080 改为 192×108，其余 Three.js 场景、材质、灯光和代码不变。RenderWeave 使用
`RW_GPU_FRAGMENTS=1`，实际墙钟 **159,452 ms** 后产出 192×108 PNG；非背景像素占
**40.12%**，证明圆环、球体、方块、底座与部分阴影确实被绘制。

HyperFrames 0.10.81 用 `--no-browser-gpu` 对原始 1920×1080 项目生成 0s 参考帧，日志报告
**4.7 s**。把该参考帧缩至 192×108 后比较，RenderWeave 仅 **22.5171 dB PSNR**、平均绝对
RGB 差 **10.242**；非背景像素为 40.12% 对 61.81%，可见地面/背景、高光与阴影仍有明显
缺失。22.52 dB 低于本项目其他 HyperFrames 验收采用的 24 dB 门槛，因此派生帧也没有被
写成通过。

两者的分辨率、计时范围和 `RW_GPU_FRAGMENTS` 设置不同，以上耗时**不是受控加速比**。但
RenderWeave 用更低分辨率仍慢约两个数量级，足以否定当前软件/零散 GPU 路径作为大视频
生产后端的合理性。另一次对原始 1920×1080 项目的同路径尝试在超过 6 分钟后仍无输出，
被人工终止；它只证明没有完成，不进入吞吐中位数。

输入 Three 聚合包 SHA-256 为
`a247cb7f88eff8b1d423a2892e5ca27c7d03d83939fe0ca6fa9a11c7f9f21fc9`。诊断二进制
SHA-256 为 `fa3f708dd4931d3f8c936d6d3ceac82c06b698411543a5d816b95c8fd34bb8a8`。
RenderWeave PNG 为
`bf1ebff96d65f06fb9ba5e8f59af9c01119f360c45a900e03664f171c4d91305`，HyperFrames
1920×1080 参考 PNG 为
`19700fe2be4c99796bf753241f3906f551c651879834bff99e6abf530e583c8c`。

复现命令：

```powershell
python scripts/hyperframes_path_traced_3d_diagnostic.py
```

脚本会固定上游文件、生成派生副本、运行两侧、计算质量并重写 JSON；
`--measure-only` 可在保留现有产物时只重新计算度量。原始可见 PNG 位于被 Git 忽略的
`target/external-acceptance/`，长期结论由脚本、尺寸、SHA-256 和 JSON 绑定。

## 下一阶段：浏览器加速后端

这组数据改变了纯 Rust 覆盖复杂 GPU 页面的优先级。下一阶段应增加一个稳定的渲染后端
接口，让 Rust 继续负责 composition 计划、依赖固定、任务调度、缓存、观测、恢复、编码和
MCP/Agent 编辑，而对复杂 WebGL、PBR、媒体滤镜及快速性能回退使用 Chrome 执行。Chrome
应作为**可复用的执行器**而不是每帧启动的截图命令：复用浏览器和页面池，保留编译后的
shader/纹理缓存，用显式 `hf-seek`/帧确认协议按批推进，限制未决屏幕截图数量，再通过
Rust 编码流水线输出。这样可以直接借鉴 HyperFrames 已验证的浏览器效果，同时把优化重点
放在冷启动摊销、吞吐、背压、取消/恢复、资源上限和减少重复上下文/token。

下一阶段先以本项目和固定大视频构造三臂数据：Rust 自有路径、Chrome 后端、HyperFrames；
记录首帧、热帧、整片墙钟、峰值 RSS、GPU/CPU 时间和最终质量。只有 Chrome 后端在质量
通过且吞吐或恢复能力有可复现收益后，才把复杂 GPU 页面路由给它。

## 完成度与滚动预计

官方覆盖仍为 **8/9**；能力覆盖 **82%**、输出质量 **82%**、性能与 token **80%**、工程化
成熟度 **86%**，等权平均 82.5%，继续报告 **约 83%（80%–86%）**。本阶段新增的是实际
阻断定位、平台基础能力和正向可见输出证据；它没有通过最后一个官方项目，也没有受控的
速度、资源或模型调用收益，不提高四维分数。

原先“路径追踪若需要大型 GPU/计算着色器扩展则上调 ETA”的风险已经发生。受支持范围的
初步可推广完成估计从 4–8 周滚动调整为 **6–12 周**；首项交付是可切换的 Chrome 加速
后端与三臂基准，随后才继续字体、颗粒、阴影、安装升级和稳定窗口。该日期不覆盖任意
Chrome 等价这一开放范围。
