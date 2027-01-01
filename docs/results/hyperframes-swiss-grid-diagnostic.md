# HyperFrames Swiss Grid 迁移诊断

`swiss-grid` 是官方仓库中带 `__VIDEO_SRC__/__VIDEO_DURATION__` 占位符的模板，不能原样
执行。诊断用已固定哈希的 A-roll MP4 和 14.72s 时长填入占位符，再本地化 GSAP 与三个
scene 的重复引用。该替换仅用于发现平台能力，不计为未经修改的官方项目通过。

首次运行失败于 caption scene 的 `document.getElementById("caption-container")`：expander
已经重命名模板 ID，却只重写 `#id` 选择器，没有重写 `getElementById` 的字面量。现在
scoped script 的该调用按同一 ID 映射重写，并新增单元回归。修复后网格、62% 卡片、
视频、标题条和 caption 都能渲染。

与 HyperFrames 0.10.81 第5秒比较却只有 **18.8563 dB PSNR**、平均绝对通道差 **5.6523**，
低于24 dB门槛，因此**不通过**。误差主要是视频帧选择：RenderWeave 4.9s、5.0s、5.1s
的视频区相对 HyperFrames 5.0s 参考分别为 2.436、4.105、5.499；RenderWeave 4.9s 反而
最接近参考，表明稀疏关键帧/时间量化存在约0.1秒偏移。静态布局、文字和颜色没有同步
出现同等量级误差。

本阶段保留为负向诊断和通用 `getElementById` 修复。官方通过数仍为 **4/9**，综合完成度
保持约79%；下一项视频工作必须校准源帧时间选择并用多帧视频区域误差验证，而不是降低
全画面门槛。原始数值见[诊断 JSON](hyperframes-swiss-grid-diagnostic.json)。
