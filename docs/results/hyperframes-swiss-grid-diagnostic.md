# HyperFrames Swiss Grid 迁移诊断

> 历史负向记录：字体兼容层加入后，同一项目的准确时间验收已升至 25.30–35.14 dB，
> 见 [Swiss Grid 验收](hyperframes-swiss-grid-acceptance.md)。本文保留修复前证据。

`swiss-grid` 是官方仓库中带 `__VIDEO_SRC__/__VIDEO_DURATION__` 占位符的模板，不能原样
执行。诊断用已固定哈希的 A-roll MP4 和 14.72s 时长填入占位符，再本地化 GSAP 与三个
scene 的重复引用。该替换仅用于发现平台能力，不计为未经修改的官方项目通过。

首次运行失败于 caption scene 的 `document.getElementById("caption-container")`：expander
已经重命名模板 ID，却只重写 `#id` 选择器，没有重写 `getElementById` 的字面量。现在
scoped script 的该调用按同一 ID 映射重写，并新增单元回归。修复后网格、62% 卡片、
视频、标题条和 caption 都能渲染。

复核 CLI 区间语义后确认，HyperFrames `--start 4.8 --end 5.0 --fps 10` 实际输出4.8s、
4.9s 两帧，end 为开区间。此前把末帧误标为5.0s；正确匹配 RenderWeave 4.9s 后为
**19.0917 dB PSNR**、平均绝对通道差 **5.1746**，仍低于24 dB门槛，因此**不通过**。
这不是0.1秒视频选择缺陷：网格、卡片和视频区整体结构已接近，视频区平均差约2.43；
但 caption 区平均绝对通道差达到37.42，主要来自字体字形宽度、字重/位置和右侧裁剪与
Chrome字体回退不同。卡片区与网格区也有较小的字体/阴影误差。

随后做了两项受控字体实验：把 Helvetica 显式替换为 Arial，指标完全不变；声明 OFL
授权、度量兼容 Arial 的本地 Arimo Regular/Bold `@font-face` 后 PSNR 为18.70 dB，caption
区平均差仍为37.40。结果否定了“只是字体名称映射错误”的假设，下一步应直接检查动态
`.caption-text` 的字体选面和 Parley 合成粗体路径，而不是继续替换字体名称。

直接读取动态节点的 `getComputedStyle` 得到 `font-weight:700`、
`font-family:Helvetica, Arial, sans-serif`、`font-size:72px`，样例文本为
`We asked what you needed.`。CSS 级联和动态 DOM 样式桥接因此可排除，剩余问题位于
Parley/Blitz 的字体族实际回退、粗体字面选择和最终文本栅格化。

本阶段保留为负向诊断和通用 `getElementById` 修复。官方通过数仍为 **4/9**，综合完成度
保持约79%；下一步应固定与 Chrome 一致的无衬线字体度量或改进默认字体选择，并重新
生成准确时间戳的参考帧，而不是降低全画面门槛。原始数值见
[诊断 JSON](hyperframes-swiss-grid-diagnostic.json)。同时发现既有 HyperFrames 参考脚本
使用 `T-0.2..T` 时末帧实际为 `T-0.1`，后续验收脚本必须改为明确选择目标时间戳。
