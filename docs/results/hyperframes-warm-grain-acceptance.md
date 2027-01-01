# HyperFrames 官方 Warm Grain 迁移验收

2027-01-01，对 HyperFrames 官方仓库提交
`b458ab34d1acc6dd497383ac9dd2ccfca9172247` 的 `registry/examples/warm-grain` 完成
第七个项目验收。迁移、七个准确时间点、字体资产与最终二进制哈希见
[原始 JSON](hyperframes-warm-grain-acceptance.json)。

## 固定依赖与覆盖

模板的 `__VIDEO_SRC__/__VIDEO_DURATION__` 使用与 Swiss Grid/Vignelli 相同的固定
A-roll MP4 和 `14.72`，GSAP 3.14.2 本地化，三个子 composition 的重复加载移除；源
CSS、脚本、时间线、SVG 与颗粒背景不改，渲染时网络关闭。视频 SHA-256 为
`7a1943dcffd08baa22e117e05868097f9cb1a6a0c9e55de3a6bc681644dd7819`。

覆盖内容包括：

- 1920×1080 奶油背景、圆角 A-roll、阴影、五段由 GSAP 驱动的视频取景和缩放；
- Outfit 400/700/900 的 47% 圆形、62% 胶囊、Editing Skills 圆角卡片；
- Inter 400/600/700 的 intro 标题/副标题与动态 caption；
- back-out easing、百分比位移、scale、opacity、`onStart` 字幕文本和退出；
- inline SVG 图标通过 `fill="currentColor"` 继承父级 `rgba(255,255,255,0.9)`；
- HyperFrames 直通 RGBA 参考帧按其声明的 `rgb(245,240,224)` 合成后比较。

## 三项实现修正

**Outfit 字体。** HyperFrames 把 Outfit 作为 canonical family，注入
`@fontsource/outfit` 400/700/900。RenderWeave 现嵌入相同三份未修改 WOFF2，仍只在
composition 文档启用、作者同族 `@font-face` 优先。5.8s 从约29.93升至35.50 dB；
Outfit 文件、许可和哈希记录在 `assets/fonts/README.md`。

**Inter 600。** `@fontsource/inter` 的内嵌基础面只有400/700/900，600会错误落到700，
使 intro 标题偏粗。新增的 `Inter-600.woff2` 来自仓库已固定的 Google Fonts Inter v21
SemiBold TTF，以WOFF2容器保存并继续使用同一 OFL；0.8s从27.63升至34.69 dB。

**SVG currentColor。** 3/4 卡片在首次运行时图标为黑色。Blitz序列化虽然把
`fill="currentColor"` 属性替换为继承色，却又追加 computed `fill:currentcolor`，usvg
最终采用后者。现在 computed `fill`/`stroke` 若为 `currentcolor`，会先解析成该节点的
computed color。10.0s从27.62升至35.00 dB，图标中心通道与参考在1级以内。新增独立
inline SVG currentColor 像素回归。

## 准确目标时间结果

HyperFrames 0.10.81 用 `--no-browser-gpu` 为每个 T 生成 `T-0.1s..T+0.1s`、10fps
PNG sequence；end 为开区间。Warm Grain 的 PNG 为直通 RGBA，参考工具报告的实际背景为
`rgb(245,240,224)`，因此两侧先按标准 alpha 合成再计算指标；RenderWeave PNG 本身是
alpha=255 的不透明成片。

| 时间 | 阶段 | RGB PSNR | 平均绝对通道差 | 最大通道差 | 超过16级通道 |
|---:|---|---:|---:|---:|---:|
| 0.8s | intro 标题与首组字幕 | **34.6887 dB** | 2.54616 | 104.94 | 0.4801% |
| 3.2s | 47% 圆形统计 | **34.2317 dB** | 2.70671 | 197.00 | 0.3324% |
| 5.8s | 62% 胶囊统计 | **35.4964 dB** | 2.52831 | 144.00 | 0.2284% |
| 7.2s | 62% 后段与字幕 | **35.4691 dB** | 2.53953 | 143.00 | 0.2305% |
| 10.0s | Editing Skills | **35.0025 dB** | 2.73851 | 121.00 | 0.2792% |
| 13.0s | Editing Skills 后段 | **35.0340 dB** | 2.73068 | 121.00 | 0.2679% |
| 14.6s | 最后取景与结尾字幕 | **33.5815 dB** | 3.98839 | 59.07 | 0.2554% |

七帧为 **33.5815–35.4964 dB**，全部高于24 dB。小数最大差来自 HyperFrames 半透明参考
和背景合成；RenderWeave 输出仍为整数通道。

## 已知差距

源项目的 `.grain-texture` 用 data-URL SVG `feTurbulence` 生成动态噪声，并以CSS steps
动画移动。当前原生 SVG 背景路径没有合成该程序化滤镜，因此奶油背景是平色。按参考
alpha与背景合成，纯背景带平均通道差约0.388、区域 PSNR约53.4；颗粒非常轻，整体仍
通过，但“暖色颗粒”特效本身没有被写成已实现。该滤镜生成器进入后续效果层，不降低
整帧门槛掩盖它。

验收为逐帧PNG预览，不包含 A-roll 音频混入 MP4。14.6s是固定视频结束前最后可准确
采样的完整十帧时间点，没有把只产生一帧的越界时间计入结果。

## 性能、token 与完成度

JSON 中 debug `render-web-preview` 墙钟约7.53–11.92秒，含每进程启动、视频探测、页面
解析与首帧准备，不作为吞吐、内存或冷启动收益。本阶段没有模型调用，不新增 token
结论；既有受控性能/token数据保持不变。

官方覆盖从6/9增至 **7/9**。能力覆盖80%→**81%**、输出质量80%→**81%**、性能与 token
保持**80%**、工程化成熟度84%→**85%**；四项等权平均81.75%，报告约
**82%（合理区间79%–85%）**。剩余 `play-mode` 与 `path-traced-3d`；颗粒滤镜和音频成片
仍是效果/交付层欠账。

## 回归

- WebRuntime库单元 **54/54**、headless **74/74**，新增 inline SVG currentColor 像素回归；
- CLI二进制单元 **2/2**、集成 **15/15**，真实 GSAP **2/2**，严格 Clippy 通过；
- `scripts/hyperframes_warm_grain_acceptance.py` 绑定最终二进制、GSAP、视频、字体许可、
  上游文件及七份参考帧哈希；最终二进制为
  `a6d12471724115006c0a95fd526079614080dff41bbecdc191eb7e2025371cb8`。
