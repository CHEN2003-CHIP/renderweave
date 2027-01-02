<a id="renderweave"></a>

<div align="center">
  <img src="assets/brand/renderweave-banner.svg" alt="RenderWeave — deterministic, incremental, agent-native HTML-to-video infrastructure" width="100%">
</div>

<div align="center">

**面向 AI Agent 的 Rust 确定性 HTML 视频渲染内核**

*A deterministic, incremental rendering kernel for agent-authored video, written in Rust.*

[![CI](https://github.com/CHEN2003-CHIP/renderweave/actions/workflows/ci.yml/badge.svg)](https://github.com/CHEN2003-CHIP/renderweave/actions/workflows/ci.yml)
[![Prerelease](https://img.shields.io/badge/release-v0.1.0--rc.17-7c3aed)](https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.17)
[![Rust 1.95+](https://img.shields.io/badge/Rust-1.95%2B-orange?logo=rust)](rust-toolchain.toml)
[![MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![MCP](https://img.shields.io/badge/interface-MCP-8b5cf6.svg)](docs/mcp.md)
[![FFmpeg](https://img.shields.io/badge/encoder-FFmpeg-15803d?logo=ffmpeg)](docs/encoding.md)

[简体中文](#简体中文) · [English](#english)

[Quick start](#quick-start) · [Architecture](#architecture) · [Benchmarks](#measured-results) · [Industrialization scorecard](docs/industrialization-scorecard.md) · [Progress and ETA](docs/progress.md) · [Release policy](docs/release-policy.md) · [MCP](docs/mcp.md) · [Roadmap](docs/roadmap.md)

</div>

## 简体中文

RenderWeave 是一个**为 AI Agent 设计的确定性视频渲染内核**。它把受支持的
HTML/CSS 动画或原生 Scene JSON 编译成不可变场景图，由 Rust 直接生成 RGBA 帧，
再交给 FFmpeg 编码为 H.264 MP4。核心路径不依赖浏览器逐帧截图。

> [!NOTE]
> 当前处于 pre-1.0 阶段，适合实验项目和范围明确的动态图形管线。它不是完整 Chrome
> 兼容层，也不宣称支持任意 JavaScript、完整 CSS 或通用 NLE 工作流。

**核心能力**

- **确定性渲染**：整数微秒时间线、内容寻址版本、可重复的 RGBA 输出。
- **原生文字与动画**：自动换行、对齐、行高、二维平移、透明度、标准 CSS 贝塞尔缓动。
- **增量渲染**：帧指纹、LZ4 校验缓存、损坏修复和有界内存缓存。
- **Agent 编辑协议**：单节点或批量原子补丁，只修改属性并返回受影响帧，不必重写整个场景。
- **直接编码**：复用 RGBA 缓冲直通 FFmpeg，支持 H.264 MP4 和可选 AAC 音轨。
- **工程接口**：Rust workspace、`rweave` CLI、stdio MCP、JSON Schema、能力/依赖自检和跨平台 CI。

**快速开始**

需要 Rust 1.95+，以及带 `libx264` 的 FFmpeg/FFprobe：

```sh
git clone https://github.com/CHEN2003-CHIP/renderweave.git
cd renderweave
cargo run --release -q -p renderweave-cli -- doctor

cargo run --release -q -p renderweave-cli -- render-html \
  --input fixtures/html/poster.html \
  --output poster.mp4 \
  --width 160 --height 100 --fps 10 --duration-us 1000000
```

上面的命令会在内存中完成 HTML/CSS 编译、校验、光栅化和编码，不生成中间 Scene 文件。

推送 `v*` 版本标签会先运行 workspace 测试，再构建并发布 Linux、Windows 和 macOS
的 `rweave` / `rweave-mcp` 二进制包、逐包 SHA-256 与合并校验清单。下载用户可先运行
`bin/rweave doctor`，再直接渲染包内示例；校验、解压和 MCP 配置见
[二进制安装说明](INSTALL.md)。
需要 allowlisted HTTPS 脚本、样式或素材时，按[固定网络资产](docs/network.md)同时配置
主机允许列表与内容缓存目录；网络默认关闭。

当前公开预发布 [v0.1.0-rc.17](https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.17)
由Release run `53295362386`的attempt 2成功发布，三份归档与`SHA256SUMS`已重新下载校验。
它是RC16的并发热修复：非overlap分段编码在规划阶段按内容键去重，防止相同内容分段被
多个线程同时写入/哈希；公开Windows包用8帧、2帧分段、2编码线程的纯色页实测只创建
1个编码段并正常成片。它保留RC16的容器阴影、RSS观测/硬上限与捕获/编码两侧降载，详见
[RC17发布报告](docs/results/release-v0.1.0-rc.17.md)。

开发分支的Rust Web Runtime现在在预览、视频与完成进度中新增
`renderweave.web-diagnostics.v1`：脚本/媒体差距有稳定代码与浏览器回退标记，WebGL绘制
区分GPU、延迟GPU、CPU参考回退与未归类路径；MCP仅在存在发现或链接绘制时附带该对象，
普通干净回执保持原紧凑大小。旧`diagnostics`字符串字段保持兼容。默认
路径与显式GPU路径在诊断夹具上产出相同PNG哈希，双worker视频会去重页面警告并按实际
绘制累加计数器。详见[运行时诊断指南](docs/runtime-diagnostics.md)与
[验证报告](docs/results/runtime-adapter-diagnostics.md)；该能力尚未进入公开RC17包。

Chrome视频后端开发分支新增保守的静态帧复用：`--chrome-static-frame-mode auto`只在
没有脚本、媒体、外链CSS、CSS/SVG动画或内联事件的静态HTML上捕获一次PNG并复用其余帧；
动态页面继续逐帧捕获，`off/force`提供显式控制。Windows debug二进制、Chrome 159、
64×36/90帧的5组交替顺序配对中，外部墙钟中位由3,000.5降至1,651 ms（降低44.98%），
捕获累计回执中位由3,438降至498 ms（降低85.51%），采样峰值RSS由665降至604 MiB，
10份视频SHA-256全部相同。这是同一debug二进制的受控归因，不冒充release绝对速度；详见
[静态帧复用报告](docs/results/chrome-static-frame-reuse.md)。该能力尚未进入公开RC17包。

**实测收益（均与具体测试场景绑定）**

- 1080p、30 帧缓存基准：内存热缓存约 **44.8 ms**，较复用缓冲重渲快约 **5.8×**。
- 单节点编辑、28/30 帧命中时约 **88.6 ms**，较完整重渲快约 **2.9×**。
- 在预热后的 160×100 小任务对照中，RenderWeave CLI 中位耗时 **106 ms**，
  HyperFrames 为 **6,196 ms**；该比例受启动成本影响明显，不代表通用网页性能。
- 新的 640×360、24 fps、36 帧媒体富页面把 GSAP/DOM、Canvas、Web 字体、PNG/SVG
  背景、响应式图片、视频和 440 Hz 音频放入同一条成片流程。三轮交替新进程对照中，
  公开 RC10 二进制中位 **1,099 ms**，HyperFrames 0.10.81 为 **9,083 ms**，即 **8.26× /
  降低 87.90% 墙钟**；两侧 3/3 完整解码，各自三轮输出哈希一致，文件小 **16.87%**。
  Chrome 参考画质为 **SSIM 0.964495 / PSNR 25.0877 dB**；SSIM 的小幅负向变化已保留。
  本实验没有模型调用，不新增 token 收益声明。详见[实测矩阵](docs/results/rc7-public-binary-matrix.md)。在初始化期音频基础上
继续加入帧采样时间线自动混音、离线 Web Audio 图、缓冲/延迟/滤波与媒体元素路由、带延迟的反馈环路、立体声声像、1–6 声道拆分/合并与扬声器混音、节点声道布局配置、动态压缩、AudioParam 调制连接、分区 FFT 卷积与 true-stereo 混响、非线性波形整形与过采样、编码帧流水线重叠、WebAudio 预检/混音与页面帧生产重叠、显式网络资产、远程脚本固定、嵌套多文件场景变量、类/关键帧作用域、场景外部脚本、JavaScript FontFace、固定网络媒体、音频探测绘制抑制、可观测/可取消/可恢复的运行控制、BT.709 编码契约、替换媒体内容盒、内圆角与浮点 object-fit、720p/1080p Chrome 与完整 HyperFrames 对照、过滤双线性媒体采样、显式 RGB→BT.709 颜色转换、scoped/dynamic/external import maps、local package imports 与作用域回退、入口与依赖 integrity 校验、可运行模块示例、doctor v1 自检与Chrome诊断、显式 Chrome 加速后端、有界worker池、共享截图页面池、跨进程租约、预算淘汰、并发内容寻址分段编码、检查点/取消/恢复、资源感知重叠规划、过滤SVG程序化颗粒、三平台公开预发布与 Chrome 运行时三平台 CI 后，按能力覆盖、输出质量、性能与 token、工程化四项综合约为 **90%**（旧路线图贴近度 99% 已废止），事实依据见[工业化记分卡](docs/industrialization-scorecard.md)。当前发行候选为 `v0.1.0-rc.17`。纯 Rust 的 `path-traced-3d` 仍保留22.52 dB负结果；最终Chrome候选单worker为3帧 **4.19×**、30帧 **2.60×**；最快2 worker beginFrame为2.680秒。显式Screenshot时2页面共享1个Chrome，3.136秒、475MiB，比独立截图浏览器快2.78%、内存低26.86%，但比最快beginFrame慢17.02%，详见[共享浏览器池报告](docs/results/chrome-shared-browser-pool.md)。beginFrame因浏览器级合成时钟自动保持独立进程；同键两进程现由操作系统文件租约串行化，等待者复用全部帧、启动0个浏览器，`--cache-max-bytes`按预算淘汰非活动旧键，详见[缓存协调报告](docs/results/chrome-cache-coordination.md)。内容寻址H.264分段可在修改后半段后复用未变段并只重建变化段，2编码worker把1080p/90帧的编码阶段从2.967秒降到2.040秒，端到端降至1.14×且RSS基本不变；完整6秒180帧三轮仍为7.922秒对15.006秒（1.89×），RSS 881对1,588MiB，详见[分段缓存报告](docs/results/chrome-segment-cache.md)。显式`--worker-policy evidence-auto --memory-budget-mb`按任务长度与预算选择已测拐点，`doctor --probe-chrome`可实际启动浏览器、验证异步seek与捕获像素并识别WebGL2硬件适配器，`cache-prune`可离线清理非活动PNG键和旧编码段，帧依赖级捕获跳过、GPU/VRAM探测、运行中重新规划、后台缓存维护仍待实现（启动时可用RAM快照与固定浏览器安装已实现），详见[自动规划报告](docs/results/chrome-worker-plan.md)。受支持范围的初步可推广完成估计为 **4–8 周**，任意 Chrome 全量等价属于开放范围。详见[进度与预计交付](docs/progress.md)。
  不同批次的环境速度不可直接当作功能归因结论。
- Chrome后端开发分支新增显式`--overlap-encode --chunk-frames 15 --cache-dir ...`：段内PNG齐全即并行编码，同时继续捕获后续帧。1080p、180帧三轮中位由 **12,787 ms降至10,829 ms（1.181× / 降低15.32%）**，3/3配对更快，最低配对解码PSNR **63.52 dB**；代价是采样峰值RSS由 **817 MiB升至1,069 MiB（+30.87%）**，因此默认关闭。真实取消/恢复探针命中10帧、复用22段并只重建8段，最终解码像素与未中断基线相同；详见[重叠编码报告](docs/results/chrome-overlap-encode.md)。该能力尚未进入公开RC14安装包。
- CSS SVG背景现对带filter且具有具体固有尺寸的图像用`resvg`栅格化并缓存，恢复Warm Grain的程序化`feTurbulence`颗粒。时间0.8秒顶部背景蓝通道标准差由 **0变为0.487**，Chrome参考为 **0.490**；八个256px横向分块均有噪声。七个官方时间整帧PSNR为 **34.06–36.87 dB**，最低值高于旧记录33.58dB；噪声分布与强度接近参考，但不宣称图案逐像素相同。详见[程序化噪声报告](docs/results/hyperframes-warm-grain-turbulence.md)。
- `evidence-auto`现只在至少180帧、含多个有效分段且实时有效内存预算至少1536 MiB时自动选择重叠编码；低于门槛保持串行，显式`--overlap-encode`仍可人工开启。真实CLI探针在2048 MiB预算实际重叠、1535 MiB保持串行，两份成片字节和SHA-256完全相同；回执给出原因与估算1100 MiB重叠峰值。详见[自动重叠规划报告](docs/results/chrome-auto-overlap-plan.md)。
- 开发分支启用并修补Vello CPU单节点CSS filter：容器`drop-shadow`不再缺失，同时移除会裁剪源内容的重复region clip。Chrome oracle夹具整帧PSNR由 **23.84升至28.77 dB**，阴影带MAE由 **10.82降至0.61**，贴纸主体误差保持1.5057不变；Chrome与Rust在主体、原贴纸和偏移阴影三个采样点RGB完全一致。官方Play Mode七时间用HyperFrames 0.10.81重验通过，四个贴纸阶段提升0.04–0.37dB、其余保持，最低PSNR 28.35dB。多节点链与任意SVG filter仍明确回退，详见[容器阴影报告](docs/results/css-container-drop-shadow.md)。该能力尚未进入公开RC15安装包。
- Chrome视频回执新增产品内进程树RSS观测：每25 ms记录本进程及Chrome/FFmpeg子孙进程的峰值、峰值时进程数和有效样本数。真实180帧任务内置峰值 **718,737,408 B / 15进程**，与外部psutil的 **718,700,544 B / 15进程**仅差36,864 B；采样失败时字段为空而非伪造零。显式`--max-rss-mb N`可协作取消超限任务；`--rss-high-water-mb N`可把捕获与分段编码并发都从2降到1并在低于高水位80%后恢复，真实180帧强制降载成片与基线逐字节相同。详见[RSS观测报告](docs/results/chrome-rss-sampler.md)与[自适应并发报告](docs/results/chrome-adaptive-rss.md)。这些能力位于开发分支。
- 公开 RC10 二进制在 1280×720 的中位为 **1,578 ms** 对 HyperFrames **9,338 ms**，即 **5.92× / 降低 83.10% 墙钟**，成片小 **20.29%**，SSIM **0.979192 / PSNR 28.2339 dB**。相对旧报告 PSNR 提高 1.8550 dB、SSIM 提高 0.008340；详见[720p 原始报告](docs/results/web-media-rich-720-benchmark.md)。
- 公开 RC10 二进制在 1920×1080 完成三轮，RenderWeave 中位 **2,252 ms** 对 HyperFrames 0.10.81 **10,855 ms**，即 **4.82× / 降低 79.25% 墙钟**，成片小 **15.80%**，Chrome 参考 SSIM **0.982101 / PSNR 29.4738 dB**；详见 [1080p 发布门槛](docs/results/web-media-rich-1080-benchmark.md)。
- 分区审计发现旧路径的主要误差在右下高对比视频，而非 Canvas 或字体。媒体现在按 CSS 默认过滤双线性语义准备与采样；10 组双二进制新输出对照组中，新路径回执中位 **2,073 → 1,889.5 ms（降低 8.85%）**、墙钟 **2,163.95 → 1,977.7 ms（降低 8.61%）**，两组均 **10/10** 更快且各自输出哈希完全一致。代价是照片区 PSNR 略降 0.19 dB、成片增 1.27%；完整边界见[采样器报告](docs/results/web-media-bilinear-sampler.md)。无模型调用，不新增 token 百分比，完成度约 **96%**。
- RGB→BT.709 转换现于原生与 RGBA 编码入口统一为 `bilinear+accurate_rnd`。7 种过滤筛选否定了最近邻方案；最终路径相对上一版把 PSNR 再提高 0.0489 dB、平均绝对误差降低 3.90%、成片缩小 1.20%，Canvas 区 PSNR 从 35.47 升到 35.73 dB。受控对照测得回执慢 **1.36%**、墙钟慢 **1.69%**，因此只作为视觉与体积优化保留，不宣称提速。详见[颜色转换报告](docs/results/web-media-color-conversion.md)；无模型调用，完成度约 **97%**。
- 替换图片/视频现按边框样式解析真实 CSS 内容盒。修正前视频被错误放大到约 608×342 后再裁入 606×342 边框盒，条带边界最多漂移 6 像素；修正后各过渡均在期望值 2 像素内。视频区 PSNR **19.71 → 22.51 dB**、右下区域 **17.99 → 24.14 dB**，其他区域保持不变；整片 PSNR 达 **29.3880 dB**。10 组受控对照回执降低 **2.07%**、墙钟降低 **2.10%**、成片再小 **0.43%**，两侧均 7/10 配对更快；完整 WebRuntime 回归 **63/63**。详见[内容盒报告](docs/results/web-media-replaced-content-box.md)；完成度约 **98%**。
- 预缩放纹理现保留源布局的浮点 fit，不再从取整后的 600×338 纹理重算 cover。视频区 PSNR 再升到 **22.64 dB**、右下区域到 **24.38 dB**，整片 SSIM **0.982101 / PSNR 29.4738 dB**。这项修正使输出增 0.35%，受控对照回执慢 **0.71%**、墙钟慢 **1.14%**，因此作为 CSS 几何正确性保留，不宣称提速；完整回归 **63/63**、严格 Clippy 通过。详见[浮点 fit 报告](docs/results/web-media-fractional-fit.md)。
- 同一 1080p 场景已拆成 HTML、独立 CSS、独立经典脚本和本地资产目录。三轮对照两侧均 3/3 完整成片，RenderWeave 中位 **2,059 ms** 对 HyperFrames **9,434 ms**，成片小 **15.80%**，SSIM **0.982101 / PSNR 29.4738 dB**；两侧多文件输出的 SHA-256 都与各自内联版本完全相同。详见[多文件项目报告](docs/results/web-media-files-1080-benchmark.md)；本阶段验证已有架构，管理指数保持约 **98%**。
- 动画入口进一步改为原生 `type="module"` 并相对 import 独立 `chart.js`。RenderWeave 与 HyperFrames 的模块版成片哈希再次分别等于内联与经典脚本控制成片；三轮 RenderWeave 中位 **2,017 ms** 对 **9,403 ms**，SSIM **0.982101 / PSNR 29.4738 dB**。详见 [ES 模块项目报告](docs/results/web-media-modules-1080-benchmark.md)。
- 模块加载支持 inline 与本地外部 import map 的精确、前缀、最具体作用域映射，运行期 `import()`/top-level `await` 复用同一解析器；外部 map 地址按 map 文件目录解析，`integrity` 以 SHA-256/384/512 在源码声明前校验依赖与入口模块。1080p 项目三轮 RenderWeave 中位 **2,052 ms** 对 HyperFrames **9,336 ms**；双方成片哈希与内联控制完全相同。详见 [import map 报告](docs/results/web-media-importmap-1080-benchmark.md)；上述能力均已进入公开 `v0.1.0-rc.11`。
- 开发分支补齐本地 `#` package imports：精确项、最长尾斜杠前缀、作用域逐级回退到全局映射、静态 import、字面量动态 import 与 top-level `await` 共用解析器。真实 Chrome 与 Rust 的模块结果、执行顺序及 80×40 最终图像素完全一致；mapped 模块修改或恢复也会正确改变/恢复成片缓存键。该能力位于公开 RC12 之后，尚未进入安装包；详见 [package imports 报告](docs/results/package-import-maps.md)。
- HyperFrames 官方 registry 的 `nyt-graph` 现能运行嵌套 composition、SVG 路径动画、作者样式表展示属性、固定字体与 GSAP 回调。第 10 秒相对同一本地化项目的 HyperFrames 参考达到 **33.8524 dB PSNR**、平均绝对通道差 **0.2958**，柱体和背景像素一致；最大差值仍集中在极少数文字边缘。该阶段曾将综合完成度更新为约 **76%**；这些改动尚未进入公开 RC12 安装包。详见[官方项目验收](docs/results/hyperframes-nyt-graph-acceptance.md)。
- 第二个官方项目 `decision-tree` 覆盖多类 CSS、SVG 描边、GSAP stagger/callback、动态 `selection-border`、`innerHTML` 文本更正和重复径向渐变圆点；准确目标时间下 1s/3s/6s/9s 相对 HyperFrames 为 **52.03 / 39.37 / 37.06 / 36.45 dB PSNR**。规则渐变改用缓存 Pattern，避免 5,184 次逐 tile fill 的 15s 退化。详见[决策树验收](docs/results/hyperframes-decision-tree-acceptance.md)。
- 第三个官方项目 `product-promo` 覆盖 data-sized 多 scene、根级 caption timeline、GSAP `xPercent/innerText`、UI、三枚光标、拖拽盖章卡片和 20 秒转场；准确目标时间下七个时间点为 **24.74–37.32 dB PSNR**。详见[Product Promo 验收](docs/results/hyperframes-product-promo-acceptance.md)。
- 第四个官方项目 `kinetic-type` 使用 9.7MB 固定哈希视频、Inter/Playfair Display 字体和 graphics 时间线完成六时间点逐帧验收，准确目标时间下为 **29.45–48.13 dB PSNR**；暗部视频仍有均匀亮度路径差，且不包含 A-roll 音频成片 mux。详见[Kinetic Type 验收](docs/results/hyperframes-kinetic-type-acceptance.md)。
- 第五个官方项目 `swiss-grid` 固定 A-roll 与 GSAP 后完成五个准确目标时间验收，达到 **25.30–35.14 dB PSNR**。根因不是 Arial 选面，而是 HyperFrames 会把 Helvetica/Helvetica Neue/Arial 注入为随包 Inter；RenderWeave 现对 composition 文档启用同源 Inter 400/700/900 与 OFL 资产，普通 HTML 和作者 `@font-face` 的语义保持独立。4.9s caption 区平均差从37.42降到2.67，官方覆盖为 **5/9**；详见 [Swiss Grid 验收](docs/results/hyperframes-swiss-grid-acceptance.md)。
- 第六个官方项目 `vignelli` 完成1080×1920竖屏七帧验收，达到 **27.39–40.37 dB PSNR**。定位并补齐 GSAP 百分比变换测量所需的兄弟节点 DOM 契约后，62%全屏卡帧由11.36升至40.37 dB；curtain、三类统计卡、动态字幕与 branding 均通过。详见 [Vignelli 验收](docs/results/hyperframes-vignelli-acceptance.md)。
- 第七个官方项目 `warm-grain` 按参考直通 RGBA 与声明的奶油背景合成后，七帧达到 **33.58–35.50 dB PSNR**。新增同源 Outfit 400/700/900、固定 Inter 600，并修复 Blitz inline SVG computed `currentColor` 覆盖已解析属性的问题；程序化 feTurbulence 颗粒仍作为明确效果差距保留。详见 [Warm Grain 验收](docs/results/hyperframes-warm-grain-acceptance.md)。
- 第八个官方项目 `play-mode` 七帧达到 **28.31–36.76 dB PSNR**。补齐composition timeline预注册、视频widget内在尺寸失效、BT.709转换、祖先缩放感知预过滤、采样相位和文本drop-shadow链；容器级贴纸阴影仍作为效果差距披露。官方覆盖为 **8/9**，详见 [Play Mode 验收](docs/results/hyperframes-play-mode-acceptance.md)。
- 第九个官方项目 `path-traced-3d` 的默认画面由长驻Chrome执行器完成1080p输出。最终release三轮对照中，单worker 30帧 **3.127秒对8.135秒**、RSS **477对615 MiB**、PSNR **45.17 dB**；2 worker beginFrame **2.680秒对8.571秒**，即 **3.20×**。Screenshot共享1个Chrome/2页面为3.136秒、475MiB，独立截图浏览器3.223秒、650MiB；共享截图快2.78%、RSS低26.86%。共享4页面并发恢复最终保留17帧、恢复命中16帧/重捕44帧/修复1帧，全缓存不启动Chrome且成片逐字节一致。见[共享浏览器池报告](docs/results/chrome-shared-browser-pool.md)；项目样本覆盖9/9，不代表任意模式或所有Chrome API已通过。
- 首个公开预发布 **`v0.1.0-rc.7`** 已由四 job GitHub 工作流成功发布，提供 Linux x86_64、macOS aarch64、Windows x86_64 包。三份公开归档重新下载后全部通过 `SHA256SUMS`；公开 Windows 包解压后的 `rweave 0.1.0` 与 `doctor` 正常运行。详见[发布报告](docs/results/release-v0.1.0-rc.7.md)和 [GitHub prerelease](https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.7)；管理完成度约 **99%**。
- 历史公开预发布 **`v0.1.0-rc.12`** 在 attempt 1 完成 Linux、Windows、macOS 测试/构建/打包与 publish，三份归档通过公开 `SHA256SUMS`；解压的 Windows 二进制实际运行 `renderweave.doctor.v1` 报告，并在真实 FFmpeg 上确认 FFmpeg、`libx264` 与 AAC 就绪。详见 [RC12 发布报告](docs/results/release-v0.1.0-rc.12.md)和 [GitHub prerelease](https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.12)。
- 历史公开预发布 **`v0.1.0-rc.13`** 经 Release 工作流 `53259159944` 全绿发布 Linux、Windows、macOS 归档；三份公开下载均通过 `SHA256SUMS`。公开 Windows 二进制 SHA-256 为 `83a1baaf…551d`，解压后 `doctor --probe-chrome` 519ms识别 RTX 4060 ANGLE/D3D11并捕获成功。本候选首次把Chrome后端、worker/共享页面、租约/淘汰、分段缓存、自动规划、实机探针、用户指南和示例一起送入安装包；Chrome二进制仍需用户按许可提供。详见 [RC13 发布报告](docs/results/release-v0.1.0-rc.13.md)和 [GitHub prerelease](https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.13)。
- 历史公开预发布 **`v0.1.0-rc.14`** 汇总固定浏览器安装、实时RAM规划、共享后台页修复与三平台真实成片CI：Ubuntu、macOS arm64、Windows均用产品安装器取得当前Stable浏览器，完成实机WebGL2探针、30帧共享/隔离成片一致性及3帧自动规划。Release run `53272814270` 全绿并发布三平台归档，重新下载的三份包均通过`SHA256SUMS`；公开Windows包通过1,046 ms实机Chrome探针和包内10帧成片。该候选不改变无模型实验的吞吐/token结论；详见[RC14发布报告](docs/results/release-v0.1.0-rc.14.md)与[跨平台安装与成片CI](docs/results/chrome-cross-platform-install-video-ci.md)。
- 历史公开预发布 **`v0.1.0-rc.15`** 把显式捕获/编码重叠、180帧且有效预算≥1536 MiB时的`evidence-auto`自动选择、以及带具体固有尺寸CSS SVG背景的`feTurbulence`颗粒纳入安装包。Release run `53280197818`全绿并发布三平台归档，重新下载的三份包均通过`SHA256SUMS`；公开Windows包实际通过Chrome实机探针、自动重叠成片与程序化颗粒预览。该候选不新增模型调用或token结论；详见[RC15发布报告](docs/results/release-v0.1.0-rc.15.md)。
- 历史公开预发布 **`v0.1.0-rc.16`** 汇总容器级单节点CSS `drop-shadow`修补、25 ms进程树RSS回执、`--max-rss-mb`协作硬上限，以及`--rss-high-water-mb`驱动捕获与分段编码的运行中降载。Release run `53289430878`的attempt 2最终全绿，三平台归档公开并通过重新下载校验；公开Windows包完成阴影Chrome对照、捕获/编码两侧降载、硬上限失败和无输出验证。该候选不新增模型调用或token结论；详见[RC16发布报告](docs/results/release-v0.1.0-rc.16.md)。
- 当前公开预发布 **`v0.1.0-rc.17`** 修复非overlap内容寻址分段的同键竞争：规划阶段只调度一个编码任务，其他相同内容段复用同一结果，避免Windows Access denied及跨平台恢复竞态。Release run `53295362386`的attempt 2完成三平台构建与发布，三份归档重新下载均通过`SHA256SUMS`；公开Windows包用4个同键分段实测只创建1段并正常成片，详见[RC17发布报告](docs/results/release-v0.1.0-rc.17.md)。
- 公开RC16→RC17升级恢复已在CI run `53299054876`的Ubuntu、Windows、macOS三个作业全部通过：旧包分别留下26/28/26个校验PNG，RC17全部复用并补齐其余帧；完全缓存运行命中180帧、复用12段且启动0个浏览器。每平台中断续跑、完全缓存与全新基线成片逐字节相同。原始回执见[Linux](docs/results/release-upgrade-rc16-to-rc17-linux.json)、[Windows](docs/results/release-upgrade-rc16-to-rc17-windows.json)与[macOS](docs/results/release-upgrade-rc16-to-rc17-macos.json)。
- 公开RC15二进制创建28个校验PNG后被取消，升级到公开RC16后全部命中并补齐剩余152帧；随后完全缓存运行命中180帧与12个编码段、启动0个浏览器。中断输出、升级续跑、完全缓存与全新基线成片逐字节相同，见[跨版本升级恢复报告](docs/results/release-upgrade-compatibility.md)。该验证仅覆盖Windows上的RC15→RC16方向。
- 连续升级链RC14→RC15→RC16已验证：RC14留下18帧、RC15继续到39帧后再次中断；破坏其中一个旧PNG后，RC16校验命中38帧、修复1帧、补142帧并产出与全新基线逐字节相同的成片，完全缓存运行启动0个浏览器。详见[连续版本升级报告](docs/results/release-upgrade-compatibility.md)。
- Chrome 运行时 CI run [`53264711916`](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53264711916) 的 8 个 job 全部成功。Ubuntu、Windows、macOS 均真实启动 Chromium 162、异步 seek、截图并取得 WebGL2；Linux 走 SwiftShader、Windows 走 WARP 且都正确报告 `software=true`，macOS 报告 Apple Paravirtual Metal 与 `software=false`。三平台受控 PNG 逐字节相同。该阶段只增加跨平台运行证据与部署修复，不改长视频性能/token 结论；综合更新为约 **90%**，详见[三平台 CI 报告](docs/results/chrome-runtime-ci-matrix.md)。
- 发行包已附带零依赖 `examples/web-importmap/`：inline import map 将 `@demo/draw` 映射到相对 Canvas 模块。公开 RC10 二进制已实测它输出 24 帧、640×360 H.264；打包 dry run 含 10 个归档条目与 9 项 manifest。详见[模块快速开始示例](docs/results/rc10-quickstart-importmap-example.md)。
- 640×360、24 fps、72 帧完整 WebAudio 成片基准把双振荡器、双声道 FFT 卷积、动态压缩、4× 波形整形、LFO 声像/增益调制及 Canvas/GSAP 放入同一链路。5 轮交替实测中，单 Worker 中位 **2,933 ms**，双 Worker **1,493 ms**，即 **1.965× 墙钟收益 / 降低 49.10%**，RenderWeave 内部回执为 **2.033×**，10 份输出 SHA-256 完全一致。HyperFrames 0.10.81 五轮都输出了有效视频但 **0/5 含音频流**；同源墙钟 2.975× 仅是“完整成片对缺失音频的视频”的非等价比较，不计作同质量加速。首对视频 SSIM 0.739913，也未宣称视觉等价。本实验无模型调用，不新增 token 百分比；详见[完整报告](docs/results/webaudio-pipeline-benchmark.md)。
- 单 Worker 优化审计测得完整 WebAudio 成本约 **418 ms / 14.7%**，卷积约占 135 ms、4×过采样约 73 ms、压缩约 48 ms；其余 **85.3%** 在视频采样与编码路径。256/512、512/1024 卷积分区及两种过采样环形/对称 FIR 候选均未改善五轮单 Worker 主指标，全部回退，未把噪声包装成收益；详见[优化审计](docs/results/webaudio-render-optimization.md)。
- 无缓存 WebAudio 成片现在先启动页面帧生产，再与离线音频图计算/混音并行，音频和顺序帧就绪后才启动编码器；额外帧读前受约 32 MiB 有界预算约束。两个独立 release 二进制各做 10 组 AB/BA：单 Worker receipt 中位 **2,790.5 → 2,364 ms**、配对中位省 **421.5 ms（独立中位降15.28%）**，双 Worker **1,343 → 1,097.5 ms**、配对中位省 **260.5 ms（独立中位降18.28%）**；两组共40份输出哈希全同，20组receipt配对全部更快。缓存/检查点路径和逐帧探测顺序保持不变，详见[预检重叠报告](docs/results/webaudio-preflight-overlap.md)。
- WebAudio 逐帧探测现在跳过脚本不会读取的 Canvas 像素绘制；若静态来源无法排除或运行时动态读取 Canvas，则丢弃试探文档并完整重放。固定 640×360、72 帧完整音频夹具各做 10 组双二进制配对：单 Worker receipt 中位 **2,376 → 2,256 ms（-5.05%）**，双 Worker **1,121 → 1,009 ms（-9.99%）**，两个配置的回执和墙钟配对均为 10/10 更快，40份成片哈希全同。本阶段未调用模型，不新增 token 百分比；管理完成度推进至约 **92%**，详见[探测绘制抑制报告](docs/results/webaudio-probe-paint-suppression.md)。
- `render-web` 新增 `--progress-file` 与 `--cancel-file`；配合 `--cache-dir` 和 `--chunk-frames`，长任务可持续观测、协作式终止并从已完成且校验通过的分段恢复。完整 640×360、72 帧 WebAudio 任务被强杀后，重启复用 3/9 个分段和 36 个 RGBA 检查点、只新建剩余 6 段，最终 MP4 与不中断基线逐字节相同；独立运行中任务收到取消标记后以 `cancelled` 收尾、不发布半成品。该阶段不声称新增 token 收益，管理完成度推进至约 **93%**，详见[运行控制与崩溃恢复报告](docs/results/render-control-plane.md)。
- 编码器现统一输出 limited-range BT.709，并将替换图片/视频 Widget 裁剪到四角 CSS 圆角；真实 FFprobe 与 RGBA PNG 回归分别守卫色彩标签和裁剪。刷新后的 640×360 媒体富页面 SSIM **0.962336 → 0.964672**、RGB PSNR **24.7445 → 24.8210 dB**；新 1280×720 语料三轮全部成片，RenderWeave 中位 **1,587 ms** 对 HyperFrames 0.10.81 **9,910 ms**，即 **6.24× / 降低 83.99% 墙钟**，文件小 **18.55%**、SSIM **0.970852**。绝对通道差上升等负向指标已保留，详见[640×360](docs/results/web-media-rich-benchmark.md)和[720p](docs/results/web-media-rich-720-benchmark.md)报告；本阶段无新增 token 百分比，完成度约 **94%**。
- 单 Worker 编码路径改为最多缓存 2 帧的有界写入流水线，让下一帧采样与 FFmpeg stdin/编码背压重叠；不改变 preset、CRF、像素或帧顺序。同一时段 10 组 AB/BA 双二进制配对中，流水线在 **8/10** 组更快，receipt 中位 **2,888 → 2,864.5 ms**、配对中位节省 **31.5 ms（约1.1%）**，墙钟中位 **3,002 → 2,979.5 ms**，20份输出 SHA-256 全部一致；最坏单组回退也已披露，详见[编码流水线报告](docs/results/encode-pipeline-optimization.md)。
- WebFrame 到编码线程改为所有权转移，消除每帧 921,600 字节、72帧共约66.4 MB 的二次复制与分配。10组双二进制配对中 receipt 中位 **2,867.5 → 2,832.5 ms**、配对中位节省 **28.5 ms（约1%）**，9/10组更快；墙钟配对中位节省26.5 ms，20份输出哈希完全一致。直调时间钩子的后续实验因独立中位无改善且尾部离群而回退，详见[WebFrame 优化](docs/results/web-frame-copy-optimization.md)。
- Canvas 2D 消融把约355 ms可移除成本定位到真实路径构造/stroke与文字绘制；10组配对否定了“把287个moveTo/lineTo合并成一次native调用”的候选，候选receipt中位反而慢 **27.5 ms**、墙钟慢33 ms，已全部回退。该负结果说明瓶颈是矢量构建/栅格化而非跨语言调用次数，详见[Canvas绘制审计](docs/results/canvas2d-paint-audit.md)。
- Canvas 固定文本的 glyph outline 现按字体、文本、位置与字距进行每画布有界缓存（最多256项），命中后仍执行原有 tiny-skia fill 与 stem-darkening stroke。10组配对中 receipt 中位 **2,793 → 2,784.5 ms**、配对中位省15 ms，7/10组更快；墙钟配对中位省18 ms，20份输出哈希完全一致。收益仅针对重复文本，缓存未命中仍需创建轮廓，详见[Canvas文本轮廓缓存](docs/results/canvas-text-path-cache.md)。
- 同一次属性修改的协议载荷从 **888 tokens** 降到 **142 tokens**，减少 **84.0%**。
  该数据仅统计序列化载荷，不包含模型隐藏推理、工具包装和重试。
- `deepseek-v4-pro` 经 Codex CLI 的五次真实单属性编辑试验全部成功：语义 patch 中位
  **14,564 总 token / 85 输出 token**，改写等价 HyperFrames HTML/CSS/GSAP 源码为
  **15,203 / 424**，即总 token 降 **4.2%**、输出 token 降 **80.0%**，墙钟约快
  **2.03×**。固定 Codex 上下文约 14.2k cached input；这是单一小编辑结果，尚不代表
  多文件、工具调用、重试或多模型普遍收益。
- 真实工具流程的三轮对照没有复现总 token 收益：原生代理需创建 patch、运行
  `rweave patch` 并核对结果，中位 **94,092 总 token / 816 输出 / 7 次工具调用 /
  20.6 秒**；直接编辑 HyperFrames 文件为 **74,002 / 878 / 5 次 / 23.4 秒**。原生方案
  输出 token 少 **7.1%**、墙钟快 **12.0%**，但总 token 多 **27.1%**。补齐 CLI schema
  帮助前的一次诊断曾耗费 328,155 token 逆向二进制；修复后工具轮次和用量显著下降，
  但正式工具试验仍是负的总量结果。
- 将 `patch_scene` schema 通过本地 **MCP** 直接暴露给模型后，五轮全部成功且每轮只需
  **1 次工具调用**：中位 **29,907 总 token / 222 输出 token / 7.0 秒**。相对 shell
  原生 patch，总 token 降 **68.2%**、墙钟快 **2.93×**；相对真实工具编辑 HyperFrames
  源码，总 token 降 **59.6%**、输出 token 降 **74.7%**、墙钟快 **3.33×**。这是首个
  在真实工具流程中验证到端到端总 token 收益的方案；范围仍是单一小编辑、单一模型。
- 扩展到两个节点/两个属性的原子 `patch_nodes` 后，三轮中位 **30,614 总 token /
  528 输出 / 1 次工具调用 / 12.7 秒**；编辑 HyperFrames CSS 中位 **307,355 / 4,862 /
  14 次 / 78.7 秒**。结构化 MCP 总 token 降 **90.0%**、输出降 **89.1%**、墙钟快
  **6.20×**，三次全部成功。HyperFrames 各轮为 130k–474k token、6–19 次工具调用，
  波动保留在原始数据中。
- 失败恢复试验五轮均先用错误节点触发 MCP `isError`，再改用正确节点成功写出结果；
  原场景保持字节不变。中位 **45,255 总 token / 357 输出 / 2 次调用 / 10.5 秒**，
  相对直接成功 MCP 增加约 15.3k token 和 3.52 秒，但未产生部分写入。
- MCP 新增无 FFmpeg 依赖的 `render_preview`，五轮真实“修改后渲染”任务均以 2 次调用
  成功生成可解码的 160×100 PNG（743 字节），中位 **45,513 总 token / 269 输出 /
  8.62 秒**。实际光栅耗时低于返回值的 1 ms 分辨率；相比只修改场景，模型多花一轮调用
  和约 15.6k token。该结果验证原生预览闭环。
- 随后完成真实“编辑并交付 MP4”三轮配对：两边均须生成并解码 160×100、10 fps、
  10 帧、1 秒 H.264，6/6 成功。RenderWeave MCP 走 `patch_scene → render_scene`，
  中位 **44,748 总 token / 393 输出 / 2 次调用 / 15.0 秒**；HyperFrames 0.10.81
  真实源码编辑加 CLI 渲染为 **91,787 / 1,055 / 8 次 / 30.6 秒**。总 token 降
  **51.25%**、输出降 **62.75%**、非缓存输入降 **49.42%**、墙钟快 **2.04×**。
  两条成片解码比较为 SSIM All 0.996825、PSNR 46.41 dB。`deepseek-flash` 三轮同任务
  也 6/6 成功：RenderWeave **59,564 / 506 / 2 次 / 7.7 秒**，HyperFrames
  **91,519 / 1,031 / 5 次 / 20.1 秒**，总 token 降 **34.92%**、输出降 **50.92%**、
  墙钟快 **2.61×**。收益方向在两个模型均复现。随后把工作流扩大到 **27 节点**原生
  Scene（6,821 B）/ 7,122 B HyperFrames 源码，原子修改 accent 与 card opacity、保留
  24 个 tile 并交付同类 MP4。`deepseek-v4-pro` 中位为 RenderWeave
  **44,873 总 / 396 输出 / 2 调用 / 16.9 秒**，HyperFrames
  **105,527 / 1,690 / 8 次 / 44.7 秒**，总 token 降 **57.48%**、输出降 **76.57%**、
  墙钟快 **2.64×**；`deepseek-flash` 为 **60,293 / 670 / 2 / 8.9 秒** 对
  **161,699 / 1,705 / 8 / 26.4 秒**，总 token 降 **62.71%**、墙钟快 **2.98×**。
  两个场景、两个模型共 24/24 成片成功；它不代表多文件、长视频或任意 HyperFrames
  项目，方法与原始波动见
  [MP4 配对报告](docs/results/mp4-trials.md)。
- 跨模型 `deepseek-flash` 三轮四组全部成功：单属性 MCP 总 token 比 HyperFrames 编辑低
  **55.2%**、墙钟快 **3.17×**；双节点原子 MCP 低 **52.5%**、墙钟快 **2.01×**。两种模型
  与两类任务均复现了结构化工具的总 token 收益。
- 27 节点大场景三轮对照中，MCP 批量编辑中位 **30,725 总 token / 514 输出 / 1 次调用 /
  11.8 秒**，HyperFrames 大源码编辑为 **233,763 / 6,770 / 10 次 / 110.8 秒**。MCP
  总 token 降 **86.9%**、输出降 **92.4%**、墙钟快 **9.41×**，且 24 个 tile 全部保留。

**适用边界**

当前原生支持绝对定位矩形、内联 CSS、关键帧位移/透明度、嵌入的 DejaVu Sans 文字和
外部音轨封装。暂未原生支持通用 CSS 级联、Flex/Grid、图片/视频图层、任意 JavaScript、
WebGL 和音频图编辑，这些能力属于后续兼容后端或路线图。

**实验中的 Rust Web Runtime**

- `renderweave-web` 已用 Blitz/Stylo/Taffy/Parley + Vello CPU 渲染普通 HTML/CSS，
  支持 Flex、Grid、字体和显式时间采样。
- QuickJS 已接入真实 Blitz DOM、计算样式、CSSOM 几何、事件冒泡、文档生命周期、Promise 微任务与经典脚本加载；
  未修改的 GSAP 3.15 能读取真实布局并驱动动画。Canvas 2D 已支持路径、变换、裁剪、
  渐变、虚线、系统字体填充文字、Canvas/本地及 data URL 图片 blit、缩放、DOM `<img>`
  固有尺寸布局与重绘，以及 ImageData。
- WebGL 1 已有 Rust 后备的清屏、`readPixels`、缓冲、顶点属性、纹理上传与多 uniform。
  新增的 `renderweave-glsl` 先用 Naga 解析提升后的 GLSL ES，再由 Rust 解释类型化 IR；
  未修改的 Three.js 0.160 已能通过 `BufferGeometry + MeshBasicMaterial` 的相机投影、
  顶点/片元程序与三角形光栅化测试，并进一步通过 `DataTexture + UV + map` 的 varying
  透视插值与纹理采样测试。`texImage2D` 的 DOM 来源重载已支持 Canvas、ImageData、
  `Image`/`<img>`，并处理 `UNPACK_FLIP_Y_WEBGL` 与预乘 Alpha；`texSubImage2D` 已支持
  RGBA8 typed-array 与 DOM 来源的局部更新。当前仍是单材质、单个
  无光照纹理的纵向切片，尚不等于完整
  Three.js 或 WebGL 兼容。常量顶点属性 `vertexAttribNf/Nfv` 也已接入统一顶点属性状态。
- 1280×720、30 帧的真实 GSAP 页面三组试验中位值：Rust 初始化加渲染 **714 ms**，
  Chrome 捕获 **1554 ms**；峰值工作集 **130.8 MB** 对 **555.4 MB**；SSIM **0.9930**。
  这是单页 Chrome 捕获对照，不是完整 HyperFrames 或任意网页兼容结论。
- 160×90、30 帧的真实 Three.js 纹理页最终构建五组串行试验中，直线片元计划、每次绘制
  不变量缓存、每像素分配消除与直线 helper 内联把 Rust 30 帧中位耗时从 **944.68 ms** 降到
  **338.72 ms（2.79×）**，初始化加渲染为 **392.11 ms**，低于同页 Chrome SwiftShader
  记录的 **487.57 ms（1.24×）**；最终像素哈希保持一致，但纯 30 帧仍慢 **3.92×**，
  单次驻留内存样本为 25.92 MB，约为 Chrome 采样值的 1/24.2。优势只成立于这个启动
  占比较高的小夹具，
  不包含视频编码、HyperFrames 整链或任意 Three.js 页面，也不构成 token 收益证明。
- 同一 Three.js 纹理夹具扩大到 **1280×720、30 帧** 后，Rust 两组观测中位值为初始化
  **54.09 ms**、30 帧 **20,094.77 ms**、总耗时 **20,148.86 ms**；Chrome SwiftShader
  单次观测为 **1,691.29 ms**、**722.53 ms**、**2,413.82 ms**。Rust 启动快 **31.27×**，
  但纯帧慢 **27.81×**、总耗时慢 **8.35×**；Rust 峰值工作集 **246.61 MiB**，Chrome
  进程树采样 **661.14 MiB**。该规模结果明确要求数值寄存器化或 GPU 片元后端。
- 可选 `wgpu 31` 硬件片元原型已在 **NVIDIA GeForce RTX 4060 Laptop GPU / Vulkan**
  上验证。显式设置 `RW_GPU_FRAGMENTS=1` 后，直接合成 GPU 颜色/深度帧时，1280×720、
  30 帧七组 release 观测中位总耗时 **1,704.56 ms**，较 Rust CPU 路径
  **20,064.13 ms 快 11.77×**，也较记录的 Chrome SwiftShader **2,413.82 ms 快约 1.42×**；
  代表运行热帧中位 **31.85 ms**，CPU 为 **666.55 ms**。首帧仍含约 684–710 ms 管线构建，
  GPU/CPU **SSIM 0.9999706、PSNR 58.69 dB**、RGB 样本
  精确一致率 **99.8456%**。该路径目前只准入单三角形、全 viewport、无混合/模板/裁剪/
  颜色掩码且深度缓冲已清空的状态，其他状态回退 CPU；边缘覆盖尚非逐像素一致，独立
  显存未计入，572.75 MiB 是宿主工作集，私有提交为 747.51 MiB。
  另设 `RW_GPU_RECONCILE=1` 精度模式：只对 GPU/CPU 边缘覆盖不一致的像素执行 CPU
  片元或清除，并额外准入 blend、加性混合、颜色掩码与 scissor；GL clip z 通过
  `(z+w)/2` 转成 WebGPU 深度，GPU 写入后 CPU 后续 draw 可正确比较。该组合下 29 个
  WebRuntime 无头测试全部通过；代价约为热帧 +3–5 ms、默认总耗时约 +15%，因此默认
  性能路径保持原生 GPU 覆盖与窄准入。协调模式还支持无深度/混合/culling 的单次
  多三角形 draw，包含 strip/fan 展开，以及单三角形 stencil func/op/mask。它也能让
  后续单三角形 draw 在 CPU 深度缓冲非清空时走 GPU，由 CPU 精确执行深度比较与提交；
  depth-fail、写掩码及不改颜色/深度的行为已有像素测试。8 个重叠 Three.js Mesh 的
  10 帧深度夹具在 1280×720、3 组 release 样本中，中位总耗时由 CPU 的
  **13,184.70 ms** 降到 **2,283.85 ms（5.77×）**，热帧 **8.54×**；640×360、5 组样本
  为 **2.89× / 7.90×**。该结果仍逐 draw 提交/读回，不是跨 draw 批处理。硬件插值
  并非逐位相同：640×360 十帧中 0.390% 像素有差异，绝大多数只差 1 个灰阶；完整
  边界、SSIM/PSNR 与原始样本见结果报告。
  真实 Three.js 0.160 `MeshNormalMaterial` 现已通过 CPU 与 GPU+reconcile 回归：修复
  depth-packing helper 参数精度限定解析，并把 `gl_FrontFacing` 留给硬件片元 builtin。
  1280×720、10 帧四组 release 中位为 CPU **3,231.76 ms**、GPU+reconcile
  **1,056.78 ms（3.06×）**，热帧 **316.17 → 33.13 ms（9.54×）**，末帧哈希一致。
  该夹具的 Chrome SwiftShader 单次总耗时 646.79 ms，仍快于 Rust GPU；Chrome 只做
  1 像素 `readPixels` 完成边界，Rust 交付完整 RGBA，故不外推为浏览器胜出。
  固定长度标量/向量 uniform 数组现可正确反射 `name[0]`、元素个数与基类型，并把
  WebGL 扁平上传还原为 CPU `Value::Array` 或打包进 WGSL uniform 布局；CPU 与
  GPU+reconcile 的 `vec3[2]` 像素门禁均通过。Composite uniform 进一步支持 Struct
  数组 leaf，例如 `directionalLights[0].direction`，并完成 bool→uint lowering 与
  unsigned uniform setter。真实 Three.js `MeshLambertMaterial`（ambient + directional）
  已通过 CPU/GPU 门禁。640×360、10 帧四组 release 中位为 CPU **11,040.77 ms**、
  GPU+reconcile **822.49 ms（13.42×）**，热帧 **1,104.38 → 10.13 ms（109.06×）**，
  哈希一致；Chrome SwiftShader 单次 610.93 ms 仍更快，且使用 1 像素完成边界。
  `MeshPhongMaterial`（specular + shininess）与双 PointLight 场景也已通过 CPU/GPU
  门禁；多光源使用两个 stride-48 Struct，debug 像素差均不超过 1 个灰阶。双点光源
  640×360 单组 release 观测为 CPU **17,008.50 ms** 对 GPU **838.79 ms（20.28×）**。
  SpotLight 补齐 CPU `smoothstep` 后与 Standard BRDF 均通过 CPU/GPU 门禁，最大差
  1 个灰阶。PhysicalMaterial 进一步暴露 CPU 复用 Runtime 时私有全局跨片元累积；现于
  每次 invocation 恢复初始化快照后，clearcoat CPU/GPU 最大差降至 1 灰阶并加入通过语料。
  带 DataTexture 的 StandardPBR 联合验证 `vMapUv`、sampler、纹理上传与光照 struct；
  真实 NormalMap 进一步验证 `dFdx`/`dFdy` 切线空间、helper 导数传播与 GPU 补画一致性。
  修复后 CPU/GPU 三帧最大差均为 1 灰阶；160×90 末帧对 Chrome SwiftShader 截图分别为
  CPU **48.315 dB**（10 个不同像素）与 GPU+reconcile **48.303 dB**（48 个不同像素），
  剩余差异位于覆盖边界，边界像素不做逐像素一致承诺。
  定向光 PCF 阴影进一步验证了离屏 Framebuffer：RGBA8 颜色纹理 + DEPTH_COMPONENT16
  renderbuffer 支持清屏、深度测试绘制、`readPixels` 和重采样，同时补齐常量 sampler 数组、
  sampler helper 参数、mat4 uniform 数组与 `step(edge, x)` 参数顺序。160×90 三帧场景的
  最终 Rust CPU 帧与 Chrome 159 SwiftShader 截图 **0 个不同像素**。开启
  `RW_GPU_FRAGMENTS=1 RW_GPU_RECONCILE=1` 后，64×64 离屏阴影图、带阴影纹理的 Lambert
  接收端和 caster 投影都已在 RTX 4060 Vulkan 路径成功编译执行；GPU IR 副本把真实
  Three.js uniform struct 数组的 24 字节步长规范为 WebGPU 要求的 32 字节，并同步重排
  后续成员，CPU 解释器布局不变。640×360、3 帧、3 组 release 配对中位为 CPU
  **37,145.253 ms** 对 GPU+reconcile **761.969 ms（48.75×，配对加速中位 49.03×）**，
  热帧 **12,308.124 → 18.100 ms（680.03×）**。所有末帧 GPU/CPU 通道差最多 1 个
  8 位级，因此哈希不同，不宣称逐像素相等。12 个真实 Three.js 场景和 31 个 WebRuntime
  测试在 GPU+reconcile 下全部通过；原始样本与边界见
  [阴影硬件基准](docs/results/three-shadow-gpu-benchmark.md) 和
  [阴影门禁](docs/results/three-shadows.json)。
  默认不透明画布上的透明混合也已进入 Rust GPU：SourceOver 与 Additive 管线按需编译，
  RGBA8 硬件目标由现有预乘像素初始化，支持原生 scissor，并补齐 Three.js 使用的
  `blendFuncSeparate` 因子组合。真实 12 张透明 `MeshStandardMaterial` 卡片（24 个三角形、
  8 张普通混合、4 张加性混合）在 640×360、3 帧、3 组 release 配对中位为 CPU
  **40,708.601 ms** 对 GPU **1,306.414 ms（31.16×）**，热帧
  **14,870.444 → 192.342 ms（77.31×）**。该轮 CPU 处于更高外部负载，GPU 绝对耗时与此前
  基本一致，不能把比例提升归因于复用。GPU 在其内部完成片元与混合，CPU 只重算
  ≤0.05 像素的轮廓边界；末帧平均通道差 0.051769，最大差 **2 个 8 位级**，没有超过
  2 级的通道，但仍非逐字节一致。该收益依赖 PBR 片元成本，简单 `MeshBasicMaterial`
  小场景可能被整帧传输成本反超；开启 `RW_GPU_RECONCILE=1` 会保留完整 CPU 合成回退。
  原始证据见 [原生混合基准](docs/results/three-native-blend-benchmark.md)。画布还会保留
  `GpuCompositor` 的 RGBA8 颜色/深度目标纹理供后续 draw 复用；同拓扑的 160×90 简单
  `MeshBasicMaterial` 15 帧配对中，GPU 热帧 **17.822 ms** 快于 CPU **22.417 ms
  （1.26×）**，但首帧管线构建约 0.71–0.74 秒，使三组总耗时中位 CPU **374.009 ms**
  对 GPU **983.046 ms**，短任务总体反而慢 **2.63×**。因此复用改善稳定态，不能替代
  管线编译或跨 draw 批处理。
  同一进程内的独立文档现可共享编译管线：缓存以规范化 Naga 模块的 SHA-256 为键，
  保存 `Arc<GpuPipeline>`，容量上限 64 并采用 FIFO 淘汰。三次独立进程中，每进程创建
  五份新 DOM/WebGL 文档时均只发生 1 次 miss，随后累计 4 次 hit。640×360 PBR 首文档
  首帧中位 **892.809 ms**，缓存命中后 **230.362 ms（3.88×）**；160×90 简单材质从
  **674.075 → 33.930 ms（19.87×）**，命中后比 CPU 同进程的 **37.881 ms** 快 **1.12×**。
  所有 PBR 文档与进程末帧哈希一致。该缓存仅限当前进程与当前 GPU adapter，跨进程磁盘
  缓存未启用；wgpu 的预填充持久缓存接口需要 unsafe，未绕过工作区约束。见
  [进程内管线缓存基准](docs/results/three-pipeline-cache-benchmark.md)。
  显式开启 `RW_GPU_DEFER_BLEND=1` 后，连续透明 draw 可共用常驻 RGBA8 GPU 目标：首帧
  只上传一次，所有 draw 依次编码，到快照/`readPixels`/clear/非原生 draw 时一次提交、
  一次回读。Program uniform/模块与纹理为每个 draw 保存快照；CPU 仅对轮廓候选并集从初始
  目标顺序重放到批次末尾。640×360 透明 PBR 正式配对中位为 CPU **30,488.768 ms** 对
  GPU **957.724 ms（31.83×）**，热帧 **10,212.874 → 94.241 ms（108.37×）**；相较
  逐 draw 目标的 GPU 热帧 192.342 ms，批处理本身约快 **2.04×**。末帧平均通道差
  0.051602、最大 **2 级**，无超过 2 级的通道。简单材质热帧 **7.487 ms** 对 CPU
  **22.455 ms（3.00×）**，但首帧编译仍使 15 帧总耗时 GPU 819.459 ms 对 CPU
  365.828 ms 落后；因此该路径继续 opt-in，逐 draw 与完整 CPU 回退保留。原始数据见
  [常驻目标批处理基准](docs/results/three-deferred-blend-benchmark.md)。
  同一原生混合会话现已覆盖不透明 RGBA8 纹理 FBO：底部优先纹理在批处理前后转换行序，
  切 framebuffer 或 `readPixels` 前强制 flush，输出再由 GPU 单三角形采样到屏幕。12 张
  透明 PBR 卡片先进入无深度/模板 RenderTarget 的真实场景，在 640×360 三组配对中位为
  CPU **31,277.549 ms** 对 GPU **1,035.982 ms（30.19×）**，热帧 **10,388.415 →
  108.580 ms（95.68×）**。经 FBO 量化与最近邻采样后，末帧最大通道差 **6 级**、平均
  0.070880，质量边界与默认画布最大 2 级分开记录。透明 FBO、深度/模板混合与其他附件
  格式仍未开放。见 [FBO 原生混合基准](docs/results/three-deferred-fbo-benchmark.md)。

该 Web Runtime 已通过 `rweave render-web-preview` / `render_web` 与 MCP
`render_web_preview` / `render_web` 提供显式 PNG 和 H.264 视频入口。真实 GPU Three.js
预览产出 4,099 字节、哈希 `7c178168a6a0b37f` 的 160×90 图像；GPU 视频冒烟产出
4,776 字节、4 帧、160×90、10 fps H.264，`ffprobe` 实际解码确认 4 帧；单 worker 与
双 worker 的完整 MP4 SHA-256 相同。页面可用
`__rw_set_time(seconds)` 驱动逐帧状态。预览/视频完整 JSON-RPC 请求加紧凑回执分别为
292/374 字节、98/119 个 `cl100k_base` 协议 token，属于 payload 测量而非新模型试验。
`workers` 使用独立 Rust Web 文档并行采样绝对时间帧，再由编码器重排；60 帧轻量页面
三组中位 78 → 65 ms（1.20×），两臂 MP4 SHA-256 完全相同，未夸大为线性扩展。
`--cache-dir` / MCP `cache_dir` 提供经尺寸、LZ4 解压长度和像素 SHA-256 校验的帧检查点，
重启时跳过文档创建与渲染。60 帧轻量页面三对冷/热中位 89 → 71 ms（1.25×，60 hits/0
misses）；160×90 GPU PBR 四帧从 914 → 81 ms（11.28×，4 hits/0 misses），冷热 MP4
哈希完全相同。检查点恢复的是渲染阶段，FFmpeg 中断后会从缓存重新编码。
同一 `cache_dir` 还缓存完整 MP4 与 SHA-256 sidecar；命中前验证整文件哈希和 `ftyp`，
再原子复制。60 帧页面三对冷/成品热中位 **91 → 2 ms（45.5×）**；GPU PBR 四帧
**935 → 2 ms（467.5×）**，均报告 `artifact_cache_hit=true` 且冷热 MP4 字节一致。
成品热路径只测校验与复制，不再执行渲染或 FFmpeg，也不把它混入帧检查点命中数。
成品大文件使用 64 KiB 流式哈希与复制；通用帧缓存默认保留最多 100,000 项 / 8 GiB，
跨 worker 共享 LRU 淘汰；完整成品另设 256 个 / 32 GiB 上限，按时间清理并成对删除
SHA-256 sidecar，当前 key 不被该轮清理，避免两类缓存无限增长。
它尚未成为默认视频后端；
Mipmap LOD 选择、
点/聚光与 VSM 阴影、原生 comparison sampler、离屏/深度混合与任意 blend factors、WebGL2/WebGPU
与完整 Web 标准测试仍在实施。详见
[Web Runtime 基准](docs/results/web-gsap-benchmark.md)、
[Three.js Rust 着色器门槛](docs/results/three-rust-gate.md)、
[Three.js 纹理性能对照](docs/results/three-webgl-benchmark.md) 与
[实施计划](docs/plans/0002-rust-web-runtime.md)。

[架构设计](docs/architecture.md) · [HTML/CSS 支持范围](docs/html-subset.md) ·
[Agent API](docs/agent-api.md) · [MCP](docs/mcp.md) ·
[性能报告](docs/results/hyperframes-baseline.md) · [路线图](docs/roadmap.md)

<div align="right">[返回顶部 ↑](#renderweave)</div>

## English

> [!IMPORTANT]
> RenderWeave is a pre-1.0 native renderer with an explicit compatibility boundary. It is
> ready for experimentation and focused motion-graphics pipelines. It does not claim
> full Chrome, arbitrary JavaScript or general NLE compatibility.

### Why RenderWeave

Chromium makes HTML portable, but an agent-driven render worker spends substantial time
starting browsers, capturing frames and moving pixels through image codecs. RenderWeave
puts the deterministic path first:

- **Scene as an API.** A versioned IR gives every node a stable ID and every revision a
  SHA-256 identity. Agents edit intent instead of mouse coordinates.
- **Smaller semantic edits.** A patch changes one node or one atomic batch and returns
  affected frame ranges. Whole-document rewrites are unnecessary.
- **Incremental by construction.** Frame fingerprints drive a checksummed disk cache and
  a bounded in-process decoded-frame cache.
- **Direct frame pipeline.** Reused RGBA buffers stream straight into FFmpeg; no PNG
  sequence or screenshot round trip is required on the native path.
- **Machine-readable contracts.** JSON Schema, typed diagnostics, compact receipts and
  deterministic artifacts make failures easier for an agent to repair.

### Experimental Rust Web Runtime

The default native path above remains the stable reference importer. In parallel,
`renderweave-web` is building a headless Web renderer in Rust without browser UI,
profiles or unrelated Chromium services:

- Ordinary semantic HTML/CSS is laid out by Blitz/Stylo/Taffy/Parley and painted by
  Vello CPU, including classes, variables, Flex, Grid, shadows and installed fonts.
- QuickJS reaches real Blitz DOM, computed CSSOM styles and layout geometry. Unmodified
  GSAP 3.15 reads a cascading transform and drives a laid-out box through a timeline.
- Canvas 2D now has a Rust-owned `tiny-skia` surface rendered as a Blitz widget, with
  solid colors, paths, arcs, transforms, clipping, gradients, dashed strokes, compositing,
  system-font `fillText`, canvas/image `drawImage`, DOM `<img>` intrinsic-size layout and
  repaint with local/base64 data-URL decoding, plus ImageData read/write. Classic scripts, DOMContentLoaded/load
  and Promise microtasks run in order;
  bare/remote modules, remote fetching, advanced Canvas text/video and full WebGL/Three.js report explicit gaps.
- WebGL 1 now has Rust-backed clears, RGBA `readPixels`, buffers, vertex attributes, texture
  uploads and typed uniforms. A new `renderweave-glsl` crate lifts GLSL ES syntax, parses the
  typed IR with Naga, and executes it in Rust. Unmodified Three.js 0.160 now passes both an
  unlit `BufferGeometry + MeshBasicMaterial` camera-projection gate and a `DataTexture` +
  UV + `map` gate with perspective-correct varying interpolation and RGBA8 sampling. This
  remains a narrow single-material slice, not general Three.js compatibility. The 6-argument
  `texImage2D` overload accepts Canvas, ImageData and Image-backed sources with unpack row
  flipping and alpha premultiplication.
- GLSL `if`/`else`, `discard`, switches and bounded loops now compile to jump instructions
  on the pooled Rust executor, including fall-through, `break`, `continue` and `break_if`; plans containing
  control flow disable cross-fragment caching, the interpreter refreshes expression state
  per loop iteration. Runtime local/global indexing lowers to dynamic-place loads and
  stores; unsupported statements retain the complete fallback.
- On a 1280x720, 30-frame real GSAP fixture, three-trial medians were **714 ms** for Rust
  init + render versus **1554 ms** for Chrome warm CDP capture, **130.8 MB** versus
  **555.4 MB** sampled peak working set, and **0.9930 SSIM / 34.26 dB PSNR**. Rust timing
  excludes video encoding and PPM writes; Chrome timing includes PNG capture.
- On a 160x90, 30-frame Three.js `DataTexture` fixture, five sequential trials of the
  final build put the Rust 30-frame median at **338.72 ms**, **2.79x faster** than the
  earlier 944.68 ms interpreter after adding straight-line fragment plans, per-draw
  invariant caching, allocation removal and helper inlining. Init plus frames was
  **392.11 ms** versus **487.57 ms** in the recorded Chrome
  SwiftShader run (**1.24x faster**), with the same final pixel hash. Pure frame throughput
  remains **3.92x slower**; one held trial used 25.92 MB working set, about 1/24.2 of the
  Chrome sample. This is a small-fixture startup-inclusive result and does not establish
  video encoding, whole-HyperFrames, arbitrary Three.js or token savings.
- Scaling the same deterministic Three.js texture fixture to **1280x720, 30 frames**
  produced two Rust observations with medians of **54.09 ms** init, **20,094.77 ms**
  for 30 frames and **20,148.86 ms** end-to-end. One Chrome SwiftShader observation was
  **1,691.29 ms**, **722.53 ms** and **2,413.82 ms**. Rust startup was **31.27x faster**,
  while frames were **27.81x slower** and total time **8.35x slower**. Rust used
  **246.61 MiB** peak working set versus Chrome's **661.14 MiB** sampled process tree.
  This larger gate directly requires typed numeric registers or a GPU fragment backend.
- An opt-in `wgpu 31` hardware fragment prototype on an **NVIDIA GeForce RTX 4060 Laptop
  GPU / Vulkan** produced a seven-run median **1,704.56 ms** end-to-end for 1280x720, 30
  frames after direct color/depth-frame composition: **11.77x faster** than the Rust CPU
  path's 20,064.13 ms and about **1.42x faster** than the recorded 2,413.82 ms Chrome
  SwiftShader total. A saved run's warm GPU median was 31.85 ms versus 666.55 ms CPU; the
  first frame includes a 684–710 ms pipeline build.
  GPU/CPU agreement was **0.9999706 SSIM / 58.69 dB PSNR** with **99.8456% exact RGB
  samples**. Admission is explicit (`RW_GPU_FRAGMENTS=1`) and restricted to one triangle
  with full viewport, no blend/stencil/scissor/color-mask effects and a clear depth buffer;
  other states fall back to CPU. Edge coverage is not pixel-identical, dedicated VRAM was
  not measured; 572.75 MiB is host working set and 747.51 MiB is private commit.
  A separate `RW_GPU_RECONCILE=1` accuracy mode replays only mismatched CPU edge pixels
  and additionally admits blend/additive blend, color masks and scissor. GL clip depth is
  converted with `(z+w)/2` so later CPU draws see GPU-written depth. All 29 WebRuntime
  headless tests pass with this GPU+reconcile configuration; it costs roughly 3–5 ms per
  warm frame and about 15% end-to-end, so native GPU coverage and narrow admission remain
  the fast default. Reconciled mode also handles multiple triangles in one draw when
  depth/blend/culling are disabled, including CPU-expanded strips and fans, and applies
  single-triangle stencil func/op/masks in the CPU compositor after GPU shading.
  Reconciled single-triangle draws can also enter the GPU when earlier CPU depth writes
  already exist; CPU applies the comparison, depth-fail stencil operation and masked
  color/depth commit. A 10-frame eight-Mesh Three.js depth fixture measured a 1280x720
  median total of **2,283.85 ms versus 13,184.70 ms CPU (5.77x)** across three pairs and
  an **8.54x** warm-frame speedup; 640x360 measured 2.89x total and 7.90x warm across
  five pairs. These are separate submissions/readbacks rather than cross-draw batching.
  GPU interpolation is not bit-identical: 0.390% of 640x360 pixels differed, almost all
  by one 8-bit level, with rare adjacent-texel outliers on nearest-neighbor boundaries.
  Real Three.js 0.160 `MeshNormalMaterial` now passes CPU and GPU+reconcile gates after
  normalizing parameter precision qualifiers and passing `gl_FrontFacing` to the hardware
  fragment builtin. Across four 1280x720 ten-frame release runs, the median was
  **3,231.76 ms CPU versus 1,056.78 ms GPU+reconcile (3.06x)**, with warm frames
  **316.17 versus 33.13 ms (9.54x)** and the same final hash. One Chrome SwiftShader run
  took 646.79 ms total but uses a one-pixel `readPixels` completion boundary, so Chrome
  remains faster on this fixture and no browser-level speed claim is made.
  Fixed-length scalar/vector uniform arrays now reflect `name[0]`, true element count and
  base type, round-trip flat WebGL uploads into CPU `Value::Array`, and pack valid WGSL
  uniform layouts. Struct-array leaves such as `directionalLights[0].direction`, nested
  CPU values and std140 member packing now work, along with boolean-to-uint lowering.
  Real Three.js `MeshLambertMaterial` passes CPU and GPU+reconcile. Four 640x360,
  ten-frame release pairs measured **11,040.77 ms CPU versus 822.49 ms GPU (13.42x)**, with
  warm frames **1,104.38 versus 10.13 ms (109.06x)** and the same final hash. Chrome
  SwiftShader took 610.93 ms in one observation and remains faster on this fixture.
  Real `MeshPhongMaterial` specular lighting and a two-PointLight stride-48 struct array
  also pass CPU/GPU gates, with debug differences limited to one 8-bit level. One
  640x360 multi-light release pair measured **20.28x faster total** and **21.51x faster
  render** on GPU versus Rust CPU.
  Smoothstep support adds passing SpotLight and Standard BRDF gates with at most one-level
  rounding. `MeshPhysicalMaterial` exposed mutable private globals leaking across reused
  fragment invocations; restoring the initialized global snapshot per invocation brings
  clearcoat CPU/GPU differences down to one level and adds Physical to the passing corpus.
  A textured Standard PBR gate combines `vMapUv`, DataTexture sampling and light structs
  within one-level CPU/GPU agreement. Normal mapping propagates analytic varying derivatives through helpers,
  applies the WebGL Y-up `dFdy` convention in the shared GLSL path, and gives GPU coverage
  reconciliation the same derivative state as the full CPU raster. CPU/GPU final-frame
  agreement is within one channel level. Against the Chrome SwiftShader screenshot, CPU
  and GPU+reconcile reach 48.315 and 48.303 dB respectively; remaining differences are
  coverage-boundary pixels. Directional PCF shadows now pass through a Rust CPU
  framebuffer with an RGBA8 texture, a DEPTH_COMPONENT16 renderbuffer, constant sampler
  arrays, matrix-array uniforms and corrected step operand order. On the deterministic
  160x90 three-frame fixture, the final Rust frame matches Chrome's SwiftShader screenshot
  at zero differing pixels. With `RW_GPU_FRAGMENTS=1 RW_GPU_RECONCILE=1`, the 64x64
  offscreen shadow map, Lambert receiver and projected caster now compile and run on the
  RTX 4060 Vulkan path. The GPU IR clone pads a real Three.js 24-byte uniform struct-array
  stride to WebGPU's 32-byte requirement and realigns later members while leaving CPU
  layout unchanged. Three 640x360, three-frame release pairs measured **37,145.253 ms
  CPU versus 761.969 ms GPU+reconcile (48.75x total; 49.03x median paired speedup)**, with
  warm frames **12,308.124 versus 18.100 ms (680.03x)**. Every final GPU channel differs
  from CPU by at most one 8-bit level, so the hashes differ and pixel identity is not
  claimed. All twelve Three.js scenarios and all 31 WebRuntime tests pass with
  GPU+reconcile enabled. Raw samples and boundaries are in the
  [hardware shadow benchmark](docs/results/three-shadow-gpu-benchmark.md) and
  [shadow gate](docs/results/three-shadows.json).
  The default opaque canvas now also supports native SourceOver and Additive fragments.
  Lazy wgpu blend pipelines consume an RGBA8 target seeded from existing premultiplied
  canvas bytes, apply hardware scissor, and recognize the exact `blendFuncSeparate`
  tuples emitted by Three.js. Twelve transparent `MeshStandardMaterial` cards (24
  triangles, eight normal and four additive) measured **40,708.601 ms CPU versus
  1,306.414 ms GPU (31.16x)** over three paired 640x360/three-frame release runs, with
  warm frames **14,870.444 versus 192.342 ms (77.31x)**. CPU host load was higher in this
  capture; GPU absolute work stayed close to the earlier capture, so the ratio change is
  not attributed to reuse. A narrow 0.05-pixel CPU edge
  coordinator preserves exact integer contour compositing while GPU handles the
  interior. Mean absolute channel difference is 0.051769 levels, maximum is two levels,
  and no channel exceeds two; this remains a measured rounding boundary rather than
  byte identity. The gain depends on PBR fragment cost: a tiny simple-material probe was
  slower on GPU because per-draw frame transfer dominated. Setting
  `RW_GPU_RECONCILE=1` disables the native blend branch and retains the complete CPU
  compositor. Raw records are in
  [three-native-blend-benchmark.json](docs/results/three-native-blend-benchmark.json).
  `GpuCompositor` retains the normalized RGBA8 color/depth target allocation across
  sequential draws while still completing CPU edge coordination per draw. A paired
  160x90/15-frame basic-material probe measured warm GPU frames at **17.822 ms versus
  22.417 ms CPU (1.26x GPU advantage)**. Its 707.674-744.430 ms first-frame pipeline build
  kept 15-frame total time at 983.046 ms GPU versus 374.009 ms CPU, a 2.63x short-job
  regression. Target reuse improves steady state but does not remove compilation or
  provide deferred multi-draw batching.
  Independent documents in one process now share compiled pipelines through a
  SHA-256-keyed, 64-entry FIFO cache of `Arc<GpuPipeline>`. Across three processes that
  each constructed five fresh DOM/WebGL documents, every PBR process recorded one miss
  and four hits. First-document frame time fell from **892.809 ms to 230.362 ms after
  cache hits (3.88x)**; the basic-material arm fell from **674.075 to 33.930 ms
  (19.87x)** and became **1.12x faster than the 37.881 ms CPU frame** on cache hits. All
  PBR documents and processes produced one identical frame hash. The cache is process
  and adapter local; durable cross-process cache is not enabled because wgpu's
  pre-populated persistent-cache API requires unsafe code. Raw evidence is in
  [three-pipeline-cache-benchmark.json](docs/results/three-pipeline-cache-benchmark.json).
  With explicit `RW_GPU_DEFER_BLEND=1`, consecutive native blends share one resident RGBA8
  target: initial canvas upload once, ordered draw encoding without intermediate submits,
  then one submit/readback at an observation or dependency boundary. Program and texture
  snapshots preserve per-draw state. CPU replay starts from the original destination and
  applies the full ordered batch for each contour-candidate union pixel. Three paired
  640x360 transparent-PBR runs measured **30,488.768 ms CPU versus 957.724 ms GPU
  (31.83x total)** and warm frames **10,212.874 versus 94.241 ms (108.37x)**. Compared with
  per-draw target reuse at 192.342 ms, batching makes the warm GPU frame about 2.04x faster.
  Final frames remain within two channel levels (mean 0.051602, no channel above two).
  Basic-material warm frames are **7.487 ms GPU versus 22.455 ms CPU (3.00x)**, while lazy
  compilation still makes its 15-frame total slower at 819.459 versus 365.828 ms. The path
  therefore remains opt-in, with per-draw and full CPU reconciliation fallbacks retained.
  Raw evidence is in
  [three-deferred-blend-benchmark.json](docs/results/three-deferred-blend-benchmark.json).
  The same resident blend session now covers opaque RGBA8 texture FBOs. Bottom-first
  WebGL attachment storage is converted to a top-down seed and reversed when written back;
  framebuffer switches and `readPixels` flush before dependency. In a real scene that first
  renders twelve transparent PBR cards into a depth/stencil-free RenderTarget and then
  samples it through a GPU covering triangle, three paired 640x360 runs measured
  **31,277.549 ms CPU versus 1,035.982 ms GPU (30.19x total)** and warm frames
  **10,388.415 versus 108.580 ms (95.68x)**. After render-target quantization and nearest
  sampling, maximum channel difference is **six levels**, mean absolute RGB difference
  0.070880; this wider boundary is reported separately from the default-canvas maximum of
  two. Transparent FBOs, depth/stencil blending and other attachment formats remain open.
  Raw records are in
  [three-deferred-fbo-benchmark.json](docs/results/three-deferred-fbo-benchmark.json).
  The resident GPU session now retains depth as well as color. A depth-only clear or a
  safe per-pixel GPU seed initializes `Depth32Float`; later passes load that attachment,
  and queued draws snapshot WebGL comparison functions and `depthMask`. CPU contour replay
  uses the same initial depth and ordered test/write rules, then hardware depth is read
  back into the canvas. The real transparent-PBR fixture with `depthTest: true` measured
  **30,082.090 ms CPU versus 1,030.330 ms deferred GPU (29.20x total)** and warm frames
  **10,035.090 versus 97.408 ms (103.02x)** over three 640x360 pairs. The GPU hash matched
  the earlier depth-free result, with 32,153 differing pixels, mean channel difference
  0.051602 and maximum two levels. A separate depth-write smoke passed with maximum one
  level. Stencil blending, depth textures and partial color masks remain open; raw
  evidence is in
  [three-depth-native-blend-benchmark.md](docs/results/three-depth-native-blend-benchmark.md).
  Offscreen RGBA8 FBOs with a `DEPTH_COMPONENT16` renderbuffer now use the same resident
  depth session. Renderbuffer rows are reversed into the top-down seed and reversed again
  on color/depth writeback, allowing later CPU draws to continue with the GPU-written
  depth. A depth-write Standard-PBR RenderTarget scene measured **31,757.107 ms CPU
  versus 1,059.729 ms deferred GPU (29.97x total)** and warm frames **10,574.704 versus
  101.625 ms (104.06x)** over three 640x360 pairs. Maximum channel difference is six
  levels after target sampling. A separate GPU-write-to-CPU-continuation probe produced
  byte-identical CPU/GPU frames and zero differing pixels. Stencil, depth textures and
  other renderbuffer formats remain open; evidence is in
  [three-depth-fbo-benchmark.md](docs/results/three-depth-fbo-benchmark.md).
  Non-opaque RGBA8 RenderTargets now enter the same raw hardware path: arbitrary alpha is
  seeded and written back without premultiplied normalization. A transparent-clear
  Standard-PBR scene measured **32,847.461 ms CPU versus 1,039.838 ms deferred GPU
  (31.59x total)** and warm frames **10,940.075 versus 98.109 ms (111.51x)**, with maximum
  channel difference nine at clear alpha 0.25. Alpha-zero rounding was measured at a
  27-level extreme and is documented separately; evidence is in
  [three-transparent-fbo-benchmark.md](docs/results/three-transparent-fbo-benchmark.md).
  Native WebGL draws now snapshot four-bit color write masks per draw in deferred and
  per-draw compositors. Mask
  variants enter the bounded GPU pipeline cache; hardware enabled channels blend while
  masked channels retain the seeded destination, and CPU contour correction/replay uses the same
  mask. Release GPU tests pass **15/15**; evidence is in
  [webgl-native-color-mask.md](docs/results/webgl-native-color-mask.md).
  Persistent eight-bit WebGL stencil now runs inside the resident wgpu pass when the
  adapter exposes `DEPTH32FLOAT_STENCIL8`: all eight update operations, separate
  front/back state and masks, winding, dynamic reference, depth-fail updates, seed,
  readback and CPU contour replay are covered. Unblended stencil draws use fixed-function
  factors to premultiply straight-alpha output into the resident canvas target. A
  transparent Standard-PBR scene with
  depth and per-material stencil replacement measured **30,584.076 ms CPU versus
  982.784 ms deferred native GPU (31.12x total)** and warm frames **10,219.474 versus
  98.924 ms (103.31x)** across three 640x360 pairs, with maximum channel difference two.
  Framebuffer objects also support `STENCIL_INDEX8` and combined `DEPTH_STENCIL`
  renderbuffers with completeness, masked clear, CPU fallback and deferred GPU writeback.
  Synchronous `GpuCompositor::render_with_state` now seeds and returns depth/stencil on
  every native draw without requiring deferred batching. The current release GPU suite
  passes **21/21** and the deterministic headless suite passes **67/67**. Admission is
  opt-in for deferred or per-draw blended draws, full-mask unblended default-canvas
  stencil, and blended framebuffer stencil; unblended framebuffer stencil stays on CPU. See
  [three-native-stencil-benchmark.md](docs/results/three-native-stencil-benchmark.md).
  Native WebGL blending now carries explicit RGB and alpha source/destination factors.
  Straight and premultiplied SourceOver/Additive, Multiply, premultiplied Multiply,
  Screen and Subtractive share one factor engine across GPU pipelines, CPU fragments,
  depth-aware replay and FBO writeback. A Screen-blended Standard-PBR fixture measured
  **40,720.461 ms CPU versus 1,076.406 ms deferred GPU (37.83x total)** and warm frames
  **14,693.675 versus 99.590 ms (147.54x)** over three 640x360 pairs. Exactly 6,813 pixels
  differed, mean absolute RGB difference was 0.010064 and maximum channel difference was
  **one level**. Constant blend color remains explicit; evidence is in
  [three-screen-blend-benchmark.md](docs/results/three-screen-blend-benchmark.md).
  The factor engine now also accepts arbitrary constant-free RGB/Alpha recipes and
  independent Add, Subtract, ReverseSubtract, Min and Max equations. Three paired
  Subtract-RGB/Add-Alpha Standard-PBR runs measured **30,825.643 ms CPU versus
  980.229 ms deferred GPU (31.45x total)** and warm frames **10,261.172 versus 93.976 ms
  (109.19x)**, with 6,196 differing pixels, mean RGB difference 0.009175 and maximum one
  level. Evidence is in
  [three-subtract-blend-benchmark.md](docs/results/three-subtract-blend-benchmark.md).
  WebGL `blendColor` and constant color/alpha factors now enter the same recipe and
  per-pass wgpu constant state. Constant RGB with one-minus-constant destination produced
  **30,794.661 ms CPU versus 974.676 ms deferred GPU (31.59x total)** and warm frames
  **10,313.764 versus 93.858 ms (109.89x)**, with maximum channel difference four after
  twelve hardware blends. Mixed color/alpha constant kinds on RGB are rejected explicitly
  where wgpu has only one constant factor; evidence is in
  [three-constant-blend-benchmark.md](docs/results/three-constant-blend-benchmark.md).
  Canvas2D `drawImage` now supports its 3-, 5- and 9-argument forms. Source rectangles
  compose with destination scale, flips, transforms, clipping, smoothing and alpha in the
  existing TinySkia draw-pixmap path for both canvas and decoded-image sources. The full
  CPU WebRuntime headless suite passes **33/33**, including rendered-frame assertions for
  a scaled crop from a four-region source. Functional fixture data is in
  [canvas-draw-image-crop.json](docs/results/canvas-draw-image-crop.json).
  Canvas2D now also paints concentric radial gradients with a non-zero inner radius by
  remapping stop positions between `r0` and `r1`, with endpoint padding inside and outside
  the annulus. `arcTo` computes tangent points and an oriented circular sweep from the
  path's current point, emitting cubic Bézier arc segments. The CPU WebRuntime headless
  suite passes **34/34**, including annular midpoint/edge pixels and a four-call rounded
  rectangle. Off-center non-zero-inner-radius conics remain explicit `NotSupportedError`s;
  functional evidence is in
  [canvas-radial-arcto.md](docs/results/canvas-radial-arcto.md).
  Canvas2D `strokeText` now consumes TrueType/CFF vector outlines through `ttf-parser`
  using bytes cached by the system-font resolver, then strokes one combined glyph path
  through TinySkia. Solid/gradient stroke paint, width, caps, joins, dash, transforms
  and clipping share the ordinary path engine. The CPU WebRuntime suite passes **35/35**
  with solid and gradient outlined-text pixel assertions; functional evidence is in
  [canvas-stroke-text.md](docs/results/canvas-stroke-text.md).
  Gradient-filled `fillText` now shares that vector glyph outline builder instead of
  raising `NotSupportedError`; solid fills use the same path in the final text backend. The
  gradient shader uses TinySkia `fill_path`, so linear/radial stops, global alpha,
  compositing, transforms and clipping remain consistent with other Canvas paths. The
  CPU suite remains **35/35**, with red/blue coverage asserted on a rendered gradient
  headline. Functional evidence is in
  [canvas-gradient-fill-text.md](docs/results/canvas-gradient-fill-text.md).
  Canvas `letterSpacing` and `wordSpacing` now affect glyph advances in measureText,
  solid/gradient fillText and strokeText, with save/restore and reset support and
  px/em/rem/percent/normal parsing. The CPU suite passes **43/43** with both metric growth and rendered-width
  assertions; evidence is in [canvas-text-spacing.md](docs/results/canvas-text-spacing.md).
  Canvas2D `createPattern` now snapshots Canvas or decoded-Image pixels into an owned
  premultiplied TinySkia pattern for `repeat` tiling. Pattern identity survives save and
  restore, later source edits do not alter an existing pattern, and pattern paint works
  for rectangles, paths, strokes and glyph fills through the ordinary Paint path. The
  CPU WebRuntime suite passes **38/38**. `CanvasPattern.setTransform` accepts a finite
  affine matrix dictionary and drives tile translation/scale/rotation through the pattern
  shader. `repeat-x`, `repeat-y` and `no-repeat` use cached synthetic transparent periods
  sized from inverse-transformed visible bounds; evidence is in
  [canvas-repeating-pattern.md](docs/results/canvas-repeating-pattern.md).
  `DOMMatrix` and `DOMMatrixReadOnly` now provide the 2D affine constructor, translate,
  scale, rotate, multiply, inverse, point-transform and float serializers used by Canvas
  libraries. DOMPoint/DOMPointReadOnly add typed points with matrixTransform/fromPoint.
  DOMMatrix.setMatrixValue parses CSS matrix() and affine matrix3d() strings while
  rejecting 3D/projective values explicitly.
  `ctx.getTransform()`, `currentTransform`, matrix-object setTransform/
  transform and pattern.setTransform interoperate with the Rust TinySkia transform. The
  CPU suite currently passes **48/48**; evidence is in
  [dommatrix-canvas-transforms.md](docs/results/dommatrix-canvas-transforms.md).
  Canvas2D `roundRect` now accepts scalar or 1-4 corner radii, expands shorthand radii,
  scales overlaps to fit and emits tangent cubic-Bézier corners through the shared
  TinySkia path. The CPU suite passes **41/41** with direct rounded/sharp corner pixels;
  evidence is in [canvas-round-rect.md](docs/results/canvas-round-rect.md).
  An external 96x96 oracle against installed Chrome 159 (`--disable-gpu`) on the radial/
  arc fixture measured **55.960 dB PSNR**, mean absolute channel difference 0.064959 and
  maximum 13; 73 of 27,648 channels exceeded four levels and none exceeded sixteen. Raw values are in
  [chrome-canvas-oracle.json](docs/results/chrome-canvas-oracle.json).
  Canvas2D now implements `reset()`, `isContextLost()`, `isPointInPath()` and
  `isPointInStroke()` for the active path. Hit tests rasterize temporary TinySkia
  fill/stroke coverage with current transform and fill rule without mutating the Canvas;
  reset clears bitmap/state/path and restores defaults. The CPU suite passes **42/42**;
  evidence is in [canvas-reset-hit-testing.md](docs/results/canvas-reset-hit-testing.md).
  Reusable `Path2D` objects now support SVG path-string parsing, clone construction,
  path commands, affine `addPath`, and fill/stroke/clip/hit testing without changing the
  active context path, including tangent Path2D.arcTo. The CPU suite passes **48/48**; evidence is in
  [canvas-path2d.md](docs/results/canvas-path2d.md).
  Canvas backing stores export through `toDataURL` and asynchronous `toBlob` as PNG,
  lossy WebP or JPEG. WebP maps quality to libwebp's `0..100` scale, keeps alpha
  lossless and uses the Canvas default `0.92`; JPEG composites transparency onto black
  and maps quality to 1-100. Data URLs and Blob payloads decode through the runtime Image
  loader with valid PNG/JPEG/RIFF-WEBP signatures. On a fixed release 640x360 benchmark,
  WebP quality 92 was 88.85% smaller and 8.00x faster to encode than the previous
  lossless WebP, at 44.652 dB PSNR. Evidence is in
  [canvas-lossy-webp.md](docs/results/canvas-lossy-webp.md).
  OffscreenCanvas exposes detached 2D/WebGL surfaces, convertToBlob and
  transferToImageBitmap. Transfers now clear the source and produce immutable snapshots;
  createImageBitmap supports Canvas, ImageData and decoded Image sources, crop, resize and closed-source rejection. OffscreenCanvas
  and ImageBitmap remain accepted by drawImage, createPattern and WebGL texImage2D. The
  current CPU suite passes **67/67**; evidence is in
  [offscreen-canvas.md](docs/results/offscreen-canvas.md).
  Canvas shadows now render through an isolated source coverage mask with offset and
  blur, native save/restore and validated state for rectangles, paths, strokes, text and
  drawImage, including bilinear subpixel offsets. A 96x96 shadow fixture against installed
  Chrome 159 measured **49.282 dB PSNR**, mean absolute channel difference **0.174588**
  and maximum 28. The current CPU suite passes **67/67**. Large-blur approximation remains explicit
  limits; evidence is in [canvas-shadows.md](docs/results/canvas-shadows.md).
  Canvas CSS filters now execute ordered blur, brightness, contrast, grayscale, sepia,
  saturate, hue-rotate, invert, opacity and subpixel drop-shadow chains before shadows
  and final clipping. A
  96x96 Chrome 159 filter fixture measured **54.339 dB PSNR**, mean absolute channel
  difference **0.083695**, maximum 18 and one of 27,648 channels above sixteen. Evidence
  is in [canvas-filters.md](docs/results/canvas-filters.md). A separate drop-shadow
  fixture exposed and fixed the Gaussian blur mapping, then measured **53.159 dB PSNR**,
  mean absolute channel difference **0.082682**, maximum 14 and no channels above sixteen.
  Evidence is in [chrome-canvas-drop-shadow-oracle.md](docs/results/chrome-canvas-drop-shadow-oracle.md).
  `python scripts/canvas_oracle_suite.py` now runs radial/roundRect, shadows,
  color filters, drop-shadow, conic and non-concentric radial gradients together. Across
  193,536 RGB channels the aggregate is **40.756 dB PSNR**, mean absolute difference
  **0.158720**, worst channel difference 220;
  evidence is in [canvas-oracle-suite.md](docs/results/canvas-oracle-suite.md).
  createConicGradient supports clockwise stops around arbitrary centers and current
  transforms; the 96x96 Chrome fixture measured **50.835 dB PSNR**, mean absolute
  difference **0.098307**, maximum 27 and 14 channels above sixteen. Evidence is in
  [canvas-conic-gradient.md](docs/results/canvas-conic-gradient.md).
  General two-circle radial gradients now solve off-center inner/outer geometry and
  measured **55.627 dB PSNR**, mean absolute difference **0.082718**, maximum 25 and one
  channel above sixteen against Chrome 159; evidence is in
  [canvas-offcenter-radial-gradient.md](docs/results/canvas-offcenter-radial-gradient.md).
  Rustybuzz now performs GSUB/GPOS shaping for one shared TinySkia vector path, including
  connected Arabic forms and glyph offsets. The text backend also corrects Chrome-style
  `top`/`hanging` em-box placement and applies size-scaled grayscale stem darkening.
  An Arabic Chrome fixture measured **32.562 dB PSNR**, mean absolute difference
  **0.524089** and 237 channels above sixteen; platform text rasterization remains the
  weakest fixed-fixture visual boundary. Evidence is
  in [canvas-text-shaping.md](docs/results/canvas-text-shaping.md).

The runtime now exposes explicit PNG preview and H.264 video through
`rweave render-web-preview` / `render_web` and MCP `render_web_preview` / `render_web`.
A release GPU preview produced a 4,099-byte 160x90 PNG with hash `7c178168a6a0b37f`;
the video smoke produced a 4,776-byte, four-frame, 160x90 H.264 file decoded by `ffprobe`,
and one- versus two-worker GPU encodes were byte-identical.
Pages may expose `__rw_set_time(seconds)` for explicit per-frame scene updates. Preview
and video request+receipt payloads measure 292/374 bytes and 98/119 `cl100k_base` tokens.
Independent workers sample absolute timestamps concurrently; on a light 60-frame page,
three medians were 78 ms for one worker versus 65 ms for four (1.20x) with identical MP4
SHA-256, so no linear-scaling claim is made.
Frame checkpoints are enabled through `--cache-dir` / MCP `cache_dir`, with dimensions,
decompressed length and pixel SHA-256 verified before reuse. Three cold/warm pairs on the
60-frame page measured 89 -> 71 ms (1.25x, 60 hits); the four-frame GPU PBR page measured
914 -> 81 ms (11.28x, 4 hits) with byte-identical cold/warm MP4s. This resumes rendering,
not an interrupted FFmpeg process. Local classic scripts, literal static/dynamic module
imports and local images are recursively fingerprinted relative to the HTML directory;
remote/data dependencies retain Runtime support limits.
Completed MP4s and SHA-256 sidecars are cached under the same directory and verified in
full before atomic copy. Cold/artifact-warm medians measured 91 -> 2 ms on the 60-frame
page and 935 -> 2 ms for the GPU PBR job, with identical cold/warm bytes. Artifact hits
measure verification/copy only and are reported separately from frame checkpoint hits.
Artifact hashing/copying streams in 64 KiB chunks, and generic RGBA checkpoints default
to a 100,000-entry / 8 GiB cross-worker LRU budget.
Completed artifacts have a separate 256-file / 32 GiB budget that prunes oldest entries
and their sidecars while protecting the active key.
Static HTML `<audio src>` elements can now define an offline multi-track timeline with
`data-start`, `data-offset`, `data-duration`, `data-volume` and `loop`; seconds or explicit
`*-ms` attributes are accepted. Rust/FFmpeg normalize, delay, trim, gain and mix local
tracks with the existing external `--audio`, pad silence to the video duration and emit
one AAC stream. A release six-frame probe verified separate 440Hz/880Hz windows, a clean
overlap, exact 0.6s picture/audio duration and looping after the first source pass.
Evidence and limitations are in [web-audio-mix.md](docs/results/web-audio-mix.md).
Initialization-time script audio now feeds the same timeline. HTMLAudioElement exposes
volume/muted/loop/currentTime and Audio(src), while createElement('audio') plus
appendChild creates real connected DOM nodes. A release 160x90, 12-frame probe created
every source from script and decoded 660Hz at 0.200008 after a runtime currentTime seek,
880Hz at 0.059993 on the bed's second loop pass, the requested 0.299952 amplitude ratio,
silent edges, and no audible muted or detached tone. Single- and two-worker files were
byte-identical. Its verified warm artifact-cache hit returned in 5 ms without executing
the page, versus 166 ms cold, again with identical bytes; changing only the WAV bytes
invalidated that alias. The test also exposed and fixed an FFmpeg 9.1 all-delayed amix
truncation with an internal stereo silence anchor. See
[runtime audio](docs/results/runtime-audio-mix.md).
Frame-sampled timeline automation now runs __rw_set_time on a probe document without
painting or decoding a second set of video frames, snapshots connected nodes after every
hook, and compiles stable runs into continuous audio segments. A release 2.3-second
fixture began with zero audio nodes and passed 19/19 checks for hook-created nodes,
gain 0.5 to 1.0, mute/resume at the continuing source position, runtime seek,
source replacement, second loop passes and removal. Single/two-worker hashes match.
Its warmed artifact alias returned in 4 ms versus 209 ms cold, and changing swap-b.wav
invalidated it. Sub-frame curves, full media-event/clock parity and advanced Web Audio
graphs remain open; see [audio timeline automation](docs/results/audio-timeline-automation.md).
Rust now renders a deterministic offline Web Audio graph. AudioContext,
AudioParam, OscillatorNode, GainNode and ConstantSourceNode are forwarded by QuickJS
to a Rust-owned topology; sine/square/sawtooth/triangle, start/stop, cycle rejection,
linear/exponential/target automation and parameter cancellation feed synthesized stereo
PCM into the same mix as HTML audio. A pure-script release fixture with no audio files
passed **17/17** checks, including 440 Hz gain ramps, waveform harmonics, DC output from
a source created at the 1.9 s hook and single/two-worker identical SHA-256. A second
render measured both synthesized oscillators and a local 990 Hz HTML track in final AAC.
Waveforms are not band-limited yet, and broader convolution and Worklet support remain
open; see
[Web Audio graph](docs/results/webaudio-graph.md).
An earlier graph slice added bounded stereo AudioBufferSource with fractional playbackRate,
non-feedback DelayNode and lowpass/highpass/bandpass/notch/allpass Biquad filters.
Another no-input-audio release fixture passed **14/14** checks: two buffer channels
resampled independently to 660/1000 Hz, a 0.2 s delay stayed silent until arrival and
then measured 0.199979, and lowpass/highpass responses at 400/4000 Hz followed
second-order theory. Single/two-worker SHA-256 matched; convolution and worklets remain
open. See
[buffers and effects](docs/results/webaudio-buffers-effects.md).
Feedback cycles that cross a DelayNode now render as deterministic sample recurrences:
the delayed output reads stored history first, then current graph inputs are summed and
committed. A release 160x90/11-frame pure-script fixture sent a pulse around a 120 ms
delay and Gain 0.5 return path, passed **10/10** checks, and measured seven decoded AAC
echoes from 0.399930 down to 0.006245 RMS with adjacent amplitude ratios within
0.49897–0.50092. Delay-free cycles remain rejected; a zero-requested-time feedback delay
has a one-sample minimum. Unit PCM tests also cover exact single- and two-delay
recurrences, and single/two-worker hashes match. AudioWorklets and browser render-quantum
parity remain open; see [feedback delay](docs/results/webaudio-feedback-delay.md).
StereoPannerNode now applies the W3C mono equal-power law and stereo crossfeed rules
inside Rust. A release 160x90/46-frame fixture passed **22/22** checks: mono 440 Hz at
center measured 0.282801 on both sides against theoretical 0.282843, hard pans made
the opposite channel exactly zero, and a 660/1320 Hz stereo buffer combined both
tones on the selected side while staying independent at center. A linear pan sweep
moved left/right RMS from 0.271680/0.078319 to 0.078233/0.271820 while preserving
0.079944 versus 0.080007 combined power. Channel layout propagates separately from PCM
values, so mono equal-power panning is not confused with stereo crossfeed. Exact PCM
unit cases cover every pan branch and five automated samples; single/two-worker hashes
match. PannerNode/HRTF, more than six channels and Worklets remain open; see
[stereo panner](docs/results/webaudio-stereo-panner.md).
Web Audio connections now carry explicit output and input port indices, and internal
frames preserve mono through 5.1 layouts. ChannelSplitter and ChannelMerger support
1–6 ports, including both API defaults of 6. A release 160x90/24-frame fixture passed
**20/20** checks: a default splitter swapped 660/1320 Hz stereo channels through two
gains into a merger with left 1320 Hz measured 0.159990 against 0.16 and right 660 Hz
0.199948 against 0.2. A six-input merger then decoded front-left/right, center and
surround tones on the expected final stereo sides while excluding LFE 550 Hz; residuals
were at most 0.000015. Exact PCM tests cover port validation/disconnect, stereo-to-mono
merger inputs, mono-to-5.1 center upmix, six-channel preservation through Gain and Delay,
and standard W3C mono/stereo/quad/5.1 downmixes. Single/two-worker hashes match; counts
above 6, configurable hardware destination counts and Worklets remain open. See
[channel routing](docs/results/webaudio-channel-routing.md).
AudioNode channelCount, channelCountMode and channelInterpretation now live in the Rust
graph and change actual rendering. A release 160x90/23-frame stereo fixture passed
**16/16** checks: max with count 1 preserved left 660 Hz at 0.399973 and right 1320 Hz
at 0.199982; clamped-max downmixed to mono at exactly half amplitudes on both sides;
explicit plus discrete selected the left input, measuring 660 Hz at 0.399968 on both
sides with 1320 Hz residual about 2.1e-7. Exact PCM tests cover all defaults and
node-specific constraints, Gain counting modes, StereoPanner branch selection, Merger
and Destination interpretation. Single/two-worker hashes match. Counts above 6 and a
configurable Destination count remain open; see
[node layout](docs/results/webaudio-node-layout.md).
DynamicsCompressorNode now uses a Rust port of the Chromium kernel structure: 6 ms
look-ahead, exponential soft knee with ratio-matched slope, linked stereo detection,
32-frame envelope control, adaptive release, automatic makeup and dB reduction metering.
A release 160x90/40-frame fixture passed **10/10** checks: 440 Hz bypass measured
0.799916; threshold 0 dB / ratio 20 measured 0.799980; threshold -20 dB on the same 0.8
input measured 0.581821 at ratio 2 and 0.435892 at ratio 20, with zero left/right delta.
Direct DSP tests verify the 288-frame pre-delay, curve monotonicity and 1/ratio slope,
linked stereo gain, fast/slow attack and short/long release. Single/two-worker hashes
match. Manual makeupGain, sidechain, AudioParam modulation and exact browser sample
parity remain open; see
[dynamics compressor](docs/results/webaudio-dynamics-compressor.md).
AudioNode-to-AudioParam connections now participate in Rust dependency ordering and
cycle checks. Modulation sources are mono-downmixed, summed and added to intrinsic
AudioParam schedules; a-rate controls update per sample and k-rate compressor controls
snapshot per 128 frames. A release 160x90/19-frame fixture passed **11/11** checks: two
LFOs at depths 0.35/0.15 modulated a 440 Hz carrier at gain 0.5, decoding a 0.499946
carrier and 420/460 Hz sidebands at 0.174980/0.175002 plus 400/480 Hz sidebands at
0.074996/0.074995. A ConstantSource adding 0.5 to pan produced 1100 Hz amplitudes
0.382187/0.923729. Exact PCM tests cover fan-in, stereo modulation downmix, disconnect,
zero-delay cycle rejection and k-rate compressor threshold modulation. Single/two-worker
hashes match. Feedback-Delay parameter modulation, self-modulation and list-valued
connect overloads remain open; see
[param modulation](docs/results/webaudio-param-modulation.md).
ConvolverNode now applies impulse-response convolution with a 128-coefficient time-domain
head and 256-point frequency-domain tail partitions with no added block latency.
A release 160x90/14-frame fixture passed **9/9** checks with synthesized 12,000-sample
mono and 5,761-sample stereo IRs: 80/240 ms taps decoded at 0.321684/0.160828 against
0.32/0.16, while stereo left 660 Hz measured 0.199300 and right 1320 Hz 0.200435 with
cross-talk near 0.00277. The direct/FFT boundary at coefficient 130 is sample exact;
300-coefficient multi-partition PCM matches a time-domain reference below 1e-9.
Normalization uses the specification RMS formula. Single/two-worker hashes match.
Graph-wide convolution memory budgets and list-valued connect remain open; see
[FFT convolution](docs/results/webaudio-convolver.md).
AudioBuffer now supports one through six channels, and ConvolverNode accepts four-channel
true-stereo IRs with the full left/right cross matrix. A release 160x90/6-frame fixture
passed **12/12** checks: IR0 left→left measured 0.199821, IR1 left→right 0.100102, IR2
right→left 0.149989 and IR3 right→right 0.200357, with opposite-tone residuals below
0.0001. Exact PCM cases verify the `5*IR0 + 7*IR2`-style matrix sums, mono input across
all four virtual buses, true-stereo normalization compensation and quad BufferSource
downmix to 0.2/0.3. Single/two-worker hashes match; see
[true-stereo convolution](docs/results/webaudio-true-stereo.md).
WaveShaperNode now copies and locks a Float32Array curve, performs specification-exact
linear interpolation/clamping for odd and even curves, passes through when null and
supports deterministic `none`, `2x` and `4x` Blackman-windowed sinc oversampling. A
release 160x90/29-frame fixture passed **11/11** checks: tanh shaping produced a
1.215966 fundamental plus 0.297117 third and 0.107357 fifth harmonics; a 10 kHz drive
reduced its decoded 2 kHz alias from 0.093753 without oversampling to 0.033266 at 2x and
0.032627 at 4x while preserving the fundamental within 8.4%. Direct PCM tests require
2x alias below 25% and 4x below 10%; AAC noise masks additional 4x benefit at 2 kHz.
Single/two-worker hashes match; browser-identical oversampling filters and Worklets
remain open. See [wave shaping](docs/results/webaudio-waveshaper.md).
AudioContext.createMediaElementSource can now route a real local HTML audio element
through the Rust graph and remove it from the direct mix. A release 1.7-second fixture
with a 440 Hz WAV passed 9/9 checks: the 0.1 s graph Delay produced
silence before arrival, Gain 0.5 measured 0.070692 per channel through equal-power mono
upmix, Gain 1.0 after Delay measured 0.141433, and the element stayed silent outside
its visible window. Single/two-worker SHA-256 matched. HTML video-embedded audio,
remote streams and media-event gating remain open; see
[media element source](docs/results/webaudio-media-source.md).
Static local `<video src>` elements now render as deterministic offline video layers
with `poster`, delayed start, source offset, duration, playback-rate and loop controls.
Rust probes the container with FFprobe, decodes changed timestamps through FFmpeg into
the existing premultiplied image compositor, and includes video/poster bytes in checkpoint
keys. Unmuted video audio is mixed through the same timeline. A release probe verified
a red-to-blue source at delayed times, last-frame retention, repeat looping and a 660Hz
embedded AAC track. Constant-frame-rate layers retain one persistent sequential FFmpeg
decoder per document and restart only on wrap/backward seek; variable-rate media use
timestamp-accurate one-shot decode. On a fixed 30-frame release comparison, persistent
decode reduced median encode-receipt time from 1,818 to 160 ms (**11.36x**) with
byte-identical output. See [local video layers](docs/results/web-video-layer.md).
Custom image and video widgets honor CSS `object-fit: fill/contain/cover/none/scale-down`
and `object-position`, with content-box clipping for overflowing sources. A seven-cell
420x60 release probe against Chrome measured **38.954 dB PSNR** and **1.158** mean
absolute channel error; see [media object-fit](docs/results/media-object-fit.md).
Video state is now visible to `__rw_set_time`: Rust prepares decoded frames first, then
the hook can read effective `video.currentTime`, native `duration` and `ended` before
paint. CLI/MCP preview and video sampling share this order; assigning `currentTime`
now seeks the layer immediately and resumes from that source baseline; negative values
throw `TypeError`. A nine-frame release probe sought from 0.4s to 0.5s at timeline 0.6s,
observed the frame/currentTime jump, continued to source end and then reported `ended`.
See [video clock](docs/results/video-clock.md).
Assigning `video.src` now replaces the Rust video layer synchronously: local media is
reprobed, decoder/frame state is reset, intrinsic dimensions update immediately and a
valid new clip plays from `currentTime` zero. Invalid replacements keep the existing
widget and emit `error`. Literal media paths in page scripts enter checkpoint hashes.
See [dynamic video sources](docs/results/video-source-swap.md).
Documents with no initial `<video>` markup can also create a node with
`document.createElement('video')`, assign a local `src` and append it. WebDocument retains
the FFmpeg/base-directory tools, constructs the layer on demand, attaches the widget and
emits media lifecycle events; the new video then supports the same clock, seek, decode
and object-fit behavior. See [runtime video elements](docs/results/video-runtime-create.md).
Static video elements also support ordered local `<source src>` children: invalid or
missing candidates are skipped by actual FFprobe validation, while audio timelines use
the direct or first local child source. All video source candidates participate in
checkpoint hashes. A release probe skipped one missing and one corrupt video before
rendering a green third clip and mixed a 660Hz `<audio><source>` at amplitude 0.2495;
see [source fallback](docs/results/media-source-fallback.md).
Local and base64 data-URL `<img>` sources now accept static SVG through pure-Rust
`resvg/usvg 0.50.0`, aligned with Blitz's SVG paint stack. Gradients,
rounded shapes, strokes, transforms, opacity, embedded raster images and system-font text
enter the same premultiplied Widget and `object-fit` path. A 96x96 Chrome comparison
measured **42.105 dB** for vector shapes and **33.361 dB** with platform Arial text; the
data-URL render is pixel-identical to the local file. See
[SVG images](docs/results/svg-image.md).
CSS `background-image` is connected to a deterministic local `NetProvider`: relative
file, base64 and percent-encoded data URLs work; HTTP/HTTPS remain disabled unless the
pinning policy below is explicitly enabled, and local files are limited to 64 MiB.
Blitz handles tiling, sizing and composition. A 208x72 Chrome
comparison for a translucent PNG tile, local gradient SVG and inline data SVG measured
**46.620 dB PSNR**, mean absolute channel difference 0.188657. See
[local CSS assets](docs/results/css-local-assets.md).
Allowlisted HTTP(S) assets now use a required disk pin: each body has a SHA-256 digest,
normal renders reuse verified bytes without network, and RW_NETWORK_REFRESH=1 is the
only refresh path. Redirects are disabled and a release probe passed **13/13** checks:
remote CSS + relative PNG rendered red offline with the server returning 503, refresh
changed the tile to green and invalidated frame/artifact keys, an unauthorized host was
rejected and one corrupted cache byte failed verification. Remote scripts, streaming
media and runtime fetch remain open; see
[network assets](docs/results/network-asset-cache.md).
The same allowlisted pin cache now executes remote classic scripts and remote ES module
graphs. A release fixture loaded classic.js plus entry.mjs importing relative dep.mjs,
passed **14/14** checks, reproduced both rendered color regions while the server
returned 503, and invalidated output after explicit refresh changed both scripts and
dependency. Offline runs sent zero requests; default no-policy execution was rejected.
Dynamic-import execution, import attributes and bare packages remain open; see
[remote scripts](docs/results/remote-script-cache.md).
The same pin cache now resolves remote HTML video/audio/poster URLs to verified local
paths for FFprobe and FFmpeg. A release fixture fetched H.264+WAV, produced red/660Hz
output, reproduced it offline with the server returning 503 and identical artifact hash,
then refreshed to green/880Hz with cache invalidation. All **13/13** checks passed.
Remote poster/source fallback, live/range streaming, HLS/DASH and DRM remain open; see
[network media](docs/results/network-media.md).
Local HyperFrames-style data-composition-src templates now expand into scoped instances
before Blitz layout. A release 3-second fixture reused one GSAP card file in two host
windows plus a final scene, passed **11/11** checks, rewrote relative scene assets,
scoped IDs/CSS/selectors/timeline keys and switched red->green at the 2s boundary.
Changing only the scene-relative PNG invalidated frame/artifact caches and changed the
MP4 hash. Nested compositions, scene external scripts, variables, class/keyframe scoping
and SVG internal URLs remain open; see
[composition templates](docs/results/composition-templates.md).
Nested composition mounts now inherit per-instance variables through CSS var(),
data-var-text, data-var-src and scoped getVariables(); child windows are offset inside
and clipped to the parent. A release two-level fixture passed **10/10** checks with two
outer scenes, distinct colors/base images/text, inherited nested values and exact
parent clipping. Recursion is bounded at eight with cycle rejection; depths beyond two,
dynamic variables, class/keyframe scope and nested external scripts remain open. See
[nested compositions](docs/results/nested-composition-vars.md).
Scene instance isolation now rewrites .class selectors in CSS/scripts and
@keyframes/animation names. Local classic external scene scripts are resolved relative
to the scene file, inlined into isolated per-mount functions and receive selector,
timeline and variable scope. A release 4-second conflict fixture passed **11/11** checks:
two same-named keyframe/class instances moved in opposite directions and two instances
of action.js moved red/blue boxes independently from x30 to x70. External scene modules,
remote scene scripts, async/defer ordering, source maps and dynamic class construction
remain open; see [scene scope](docs/results/scene-scope-external.md).
Frame and completed-video cache keys recursively hash inline CSS `url()`/`@import`,
linked stylesheets and local background/webfont assets with cycle protection. A release
probe reused a warm MP4 for unchanged CSS, then invalidated both frame and artifact
caches when only the background PNG changed; see
[CSS cache invalidation](docs/results/css-cache-invalidation.md).
Blitz DOM `@font-face` now loads local TTF/OTF, WOFF and WOFF2 plus data-URL fonts
through the same provider and the bundled `wuff` decompressor. TTF, WOFF, WOFF2 and
data-URL WOFF2 of one face produced identical Rust RGBA hash
`47102e5ed4de8959`; WOFF2 reduced the font file by 65.89%. Chrome comparison is retained
at 24.093 dB because Windows text masks are heavier than Parley/Rust grayscale glyphs.
See [DOM webfonts](docs/results/webfont.md).
Canvas 2D now reads a separate registry scoped to each WebDocument. Static CSS
`@font-face` rules from inline/linked/imported CSS register TTF/OTF/WOFF/WOFF2 faces
before system-font fallback, keeping parallel workers isolated. TTF, WOFF, WOFF2 and
data-URL WOFF2 produced one Canvas RGBA hash `6aeeadc4b762572f`, distinct from the
fallback hash. Chrome glyph masks remain heavier, yielding 21.977 dB. See
[Canvas webfonts](docs/results/canvas-webfonts.md).
JavaScript FontFace/FontFaceSet now loads local/data/allowlisted url() fonts into the
Canvas registry and injects equivalent DOM @font-face rules. A dynamic-FontFace page
produced byte-identical MP4 and zero RGB difference against a static CSS @font-face
Canvas+DOM page; FontFaceSet add/delete/load/check/ready and warm cache identity passed
**6/6** checks. ArrayBuffer construction, unicode-range selection and DOM unload remain
open; see [FontFace API](docs/results/fontface-api.md).
Static `<img srcset>` density/width candidates and `<picture><source>` media/type
fallbacks now select before preload, and `HTMLImageElement.currentSrc` reports the
chosen file. A five-cell DPR=1 Chrome probe matched all screenshots byte-for-byte
(29,952 channels, zero difference). See
[responsive images](docs/results/responsive-images.md).
The runtime is not yet the default video backend and does not establish general
HyperFrames or arbitrary-site compatibility. See the
[benchmark report](docs/results/web-gsap-benchmark.md) for protocol and limits, and the
[Three.js Rust shader gate](docs/results/three-rust-gate.md),
[Three.js textured benchmark](docs/results/three-webgl-benchmark.md), plus the
[runtime plan](docs/plans/0002-rust-web-runtime.md) for open gates.

### At a glance

| | |
|---|---|
| **Language** | Rust, edition 2024, MSRV 1.95 |
| **Native input** | Versioned Scene JSON · supported HTML/CSS subset |
| **Native output** | Raw RGBA frame streams · H.264 MP4 |
| **Compositing** | Rectangles, alpha, 2D translation, opacity, wrapped text |
| **Animation** | Integer-microsecond timeline · standard CSS cubic-bezier curves |
| **Incremental** | Content-addressed frames · LZ4 disk cache · bounded memory cache |
| **Agent surface** | Rust crates · `rweave` CLI · stdio MCP server |
| **Media** | Video-only default · optional external audio muxed as AAC |

### Architecture

```mermaid
flowchart LR
    Input["HTML + CSS subset<br/>or native Scene JSON"] --> Compile["Import + semantic validation"]
    Compile --> IR["Immutable Scene IR<br/>content-addressed revision"]
    IR --> Timeline["Deterministic timeline<br/>integer microseconds"]
    Timeline --> Plan["Dirty-frame planner"]
    Plan --> Raster["Reference rasterizer<br/>reusable RGBA target"]
    Raster --> Encode["Streaming FFmpeg encoder"]
    Encode --> MP4["H.264 MP4"]
    IR --> Fingerprint["Frame fingerprints"]
    Fingerprint --> Cache["Memory + verified disk cache"]
    Cache --> Raster
    Agent["Agent / CLI / MCP"] --> Patch["Transactional semantic patches"]
    Patch --> IR
    Agent --> Plan
```

The CPU rasterizer is the deterministic reference path. Cache keys include the renderer
ABI and sampled visual state. See [the architecture contract](docs/architecture.md) and
[the cache protocol](docs/cache.md).

### Quick start

#### Requirements

- Rust 1.95 or newer
- FFmpeg and FFprobe on `PATH`, or passed explicitly
- A build of FFmpeg containing `libx264`

```sh
git clone https://github.com/CHEN2003-CHIP/renderweave.git
cd renderweave

cargo build --release -p renderweave-cli
./target/release/rweave doctor
```

Version tags build downloadable `rweave` and `rweave-mcp` archives for Linux, Windows
and macOS after the workspace tests pass. Every archive has a sidecar SHA-256 and an
internal per-file manifest. See [binary installation](INSTALL.md) for verification,
first-render and MCP setup without a source build.

The current published prerelease is
[v0.1.0-rc.11](https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.11),
with Linux x86_64, macOS aarch64 and Windows x86_64 archives after successful
workspace tests on all three platforms.

#### HTML → MP4 in one command

```sh
./target/release/rweave render-html \
  --input fixtures/html/poster.html \
  --output poster.mp4 \
  --width 1920 --height 1080 \
  --fps 30 --duration-us 2000000
```

The bundled [poster fixture](fixtures/html/poster.html) is an animated CSS card rendered
by the native engine. The command performs import, validation, rasterization and H.264
encoding without writing an intermediate scene.

#### Inspect, edit and render programmatically

```sh
# Inspect a native scene
./target/release/rweave inspect fixtures/basic/scene.json

# Apply a compact, validated node patch
./target/release/rweave patch \
  --scene fixtures/basic/scene.json \
  --patch fixtures/basic/patch.json \
  --output next.scene.json

# Render the next revision
./target/release/rweave encode --scene next.scene.json --output next.mp4
```

The patch in [fixtures/basic/patch.json](fixtures/basic/patch.json) changes only one
node's fill. The receipt includes before/after revisions and affected frames.

### Native capabilities

#### HTML and CSS

The native importer is intentionally strict: unsupported input fails with a typed error
instead of silently changing the picture.

| Area | Supported now |
|---|---|
| HTML | HTML5 parsing, `data-rw-id`, paint order, owned visible text |
| Box layout | Absolute positioning with px geometry |
| Paint | Solid fills, straight-alpha RGBA, named/hex/rgb/rgba colours |
| Text | Embedded DejaVu Sans, wrapping, left/center/right alignment, configurable line height |
| Motion | `translateX`, `translateY`, two-axis `translate`; opacity; delay and duration |
| Timing | `linear`, `ease`, `ease-in`, `ease-out`, `ease-in-out`, `cubic-bezier(...)` |
| Encoding | Video-only H.264; optional WAV/audio file muxed as AAC |

Not yet native: general CSS selectors and cascade, flex/grid and flow layout, gradients,
images, video layers, text shaping beyond the embedded font, arbitrary JavaScript and
WebGL. Full details and failure rules are in [the HTML/CSS contract](docs/html-subset.md).

#### Agent operations

The CLI and MCP share the same transactional core:

- `fill`, base `opacity`, `x`, `y`, `width`, `height`
- `translate` and `opacity_track` replacement or removal
- text replacement, typography and clearing
- multi-node atomic batches with combined dirty-frame evidence
- scene inspection, schema export, rendering and environment diagnostics

MCP exposes five high-level tools: `inspect_scene`, `patch_scene`, `patch_nodes`,
`render_scene` and `render_html`. A `--root` option confines inputs and outputs to one
workspace. See [MCP setup](docs/mcp.md) and [Agent API](docs/agent-api.md).

### Measured results

> Every number below is fixture-specific. Commands, hardware, versions and limitations
> are recorded in the linked reports; these are not universal speed-up claims.

#### Incremental native rendering

1920×1080, 30 frames, 24 translucent rectangles on Windows x86-64, Rust 1.95 release:

| Path | Time | Result |
|---|---:|---|
| Owning render, allocate each frame | 304.80 ms | baseline |
| Reused RGBA output target | 260.54 ms | fewer allocations |
| Live cache, 30/30 frames hit | **44.80 ms** | **5.8× faster than reused-render path** |
| One node edited: 28 hits + 2 misses | **88.63 ms** | **2.9× faster than full rerender** |

Reproduce with `cargo run --release -q -p renderweave-bench`. Raw results and caveats:
[foundation benchmark](docs/results/0001-foundation.md).

#### HyperFrames workflow baseline

Same 160×100, 10 fps, 10-frame scene, CRF 16, warm caches, three process-wall trials:

| Implementation | Median wall time |
|---|---:|
| HyperFrames 0.10.81, `looks` + CRF 16, one worker | 6,196 ms |
| RenderWeave import + encode | **106 ms** |

At 1920×1080 / 2 seconds / 20 frames, a single warm observation measured 7,118 ms for
HyperFrames and 284 ms for RenderWeave. Decoded SSIM was 0.9927 and average PSNR 37.26 dB.
The ratio drops from the tiny fixture because startup is amortized. These results compare
workflows, not identical authoring runtimes or quality-normalized codecs. Full protocol:
[HyperFrames baseline](docs/results/hyperframes-baseline.md).

#### Media-rich end-to-end comparison

The checked-in 640x360, 24 fps, 36-frame page combines real GSAP/DOM motion, Canvas 2D,
local webfonts, CSS PNG and SVG backgrounds, responsive picture sources, an H.264 video
layer and delayed 440 Hz audio. Three alternating fresh-process pairs with one worker,
CPU rendering and CRF 18 completed 6/6 and fully decoded both video and stereo AAC.

| Metric | RenderWeave | HyperFrames 0.10.81 | Difference |
|---|---:|---:|---|
| Median external wall time | **1,099 ms** | 9,083 ms | **8.26x faster / 87.90% less** |
| Output size, every run | **187,179 B** | 225,156 B | **16.87% smaller** |
| Chrome-reference visual agreement | SSIM **0.964495**, PSNR **25.0877 dB** | reference | small SSIM regression retained; below arbitrary-page parity |

Each arm produced one stable output hash across its three runs. Remaining visual error
is concentrated in Windows text masks and video resampling. The published RC10 binary
measured 1280x720 at **1,578 ms** versus **9,338 ms** (5.9176x), 20.29% smaller output,
SSIM **0.979192** and PSNR **28.2339 dB**. At 1920x1080 it completed 3/3 per arm with
a **2,252 ms** median versus **10,855 ms** (4.8202x), 15.80% smaller output, SSIM
**0.982101** and PSNR **29.4738 dB**. Those runs enforced full
completion, deterministic hashes, SSIM >= 0.95, PSNR >= 24 dB, speedup >= 2x and size
reduction >= 10%; all gate checks passed and a negative smoke returned exit code 1.
These runs do not invoke a model and add no token percentage. Raw data and controls are
in the [640x360 report](docs/results/web-media-rich-benchmark.md),
[720p report](docs/results/web-media-rich-720-benchmark.md) and
[1080p release-gate report](docs/results/web-media-rich-1080-benchmark.md) and
[published RC10 binary matrix](docs/results/rc10-public-binary-matrix.md). A separate
controlled ten-pair binary run measured **8.85% lower renderer receipt median** and
**8.61% lower external wall median** for filtered bilinear preparation, with both
walls and receipts faster in 10/10 pairs. Region audit and tradeoffs are in the
[sampler report](docs/results/web-media-bilinear-sampler.md).
The final encoder color conversion adds a measured 1.36% receipt cost and 1.69% wall
cost in a controlled binary pair while reducing mean absolute RGB error 3.90% and
output bytes 1.20%; it is reported as a visual and size tradeoff in the
[color-conversion report](docs/results/web-media-color-conversion.md).
Resolving replacement media inside the CSS border box raised video-region PSNR
19.71 to **22.51 dB** while a controlled binary pair reduced renderer receipt median
2.07%, wall median 2.10% and output bytes 0.43%; see the
[content-box report](docs/results/web-media-replaced-content-box.md).
Preserving fractional object-fit through the prepared texture added 0.000253 SSIM and
0.0858 dB PSNR while costing a controlled 0.71% renderer receipt and 1.14% wall time;
see [fractional-fit geometry](docs/results/web-media-fractional-fit.md).
The same 1080p scene also produced byte-identical complete outputs from both inline and
multi-file organization (`index.html`, external CSS/classic JavaScript and local
assets) in RenderWeave and HyperFrames. The paired multi-file run measured 2,059 ms
versus 9,434 ms, SSIM 0.982101 and PSNR 29.4738 dB; see the
[multi-file report](docs/results/web-media-files-1080-benchmark.md).
The animation entry was then converted to a native `type="module"` importing an
exported Canvas chart function from a relative module. RenderWeave and HyperFrames
again produced complete-file hashes identical to their inline controls; see the
[ES-module report](docs/results/web-media-modules-1080-benchmark.md).
Inline local import maps now resolve exact, longest-prefix and most-specific scoped mappings; a 1080p
`@app/chart.js` project again produced byte-identical outputs to every earlier
organization in both products. See the
[import-map report](docs/results/web-media-importmap-1080-benchmark.md).
After RC12, local package-style `#name` and `#prefix/` mappings use the same resolver,
including scope fallback and literal dynamic imports. A real Chrome comparison produced
the same module values, execution order and all 9,600 RGB channels as RenderWeave. The
complete-video dependency digest also tracks those mapped files, preventing stale Windows
artifact-cache reuse; see the [package-import report](docs/results/package-import-maps.md).

#### Agent payload reduction

For one fill edit on the checked-in fixture, measured with `tiktoken-rs` and
`cl100k_base`:

| Protocol payload | Bytes | Tokens |
|---|---:|---:|
| Old scene + complete rewritten scene | 2,336 B | 888 |
| Semantic patch + compact receipt | **326 B** | **142** |

That is an **84.0% reduction in serialized payload tokens**. System prompts, hidden
reasoning, tool wrappers and retries are excluded. See [Agent payload notes](docs/agent-api.md).

Five successful real-model `deepseek-v4-pro` trials through the authenticated Codex CLI
then measured one fill edit with the system and runtime overhead included. The semantic
patch used a median **14,564 total / 85 output tokens**, versus **15,203 / 424** for
rewriting the equivalent HyperFrames HTML/CSS/GSAP source and **15,365 / 495** for a full
RenderWeave scene rewrite. Versus the HyperFrames source edit, total tokens fell **4.2%**,
output tokens fell **80.0%**, and median wall time was about **2.03x faster**. About 14.2k
cached input tokens per run are fixed Codex context. This single tiny no-tool edit does
not establish multi-file, retry, rendering-success or cross-model savings; raw usage is
in [the token trial report](docs/results/token-trials.md).

A real workspace-tool follow-up did **not** preserve that total-token advantage. Across
three successful runs per arm, native agents creating a patch, invoking `rweave patch`
and checking the result used a median **94,092 total / 816 output tokens, 7 tool calls and
20.6 s**. Directly editing the HyperFrames project used **74,002 / 878, 5 calls and
23.4 s**. Native output tokens were 7.1% lower and wall time 12.0% faster, but total
tokens were **27.1% higher**. Adding the patch schema to `rweave patch --help` removed a
diagnostic binary reverse-engineering loop that had consumed 328,155 tokens, but the
formal tool result remains negative. Raw runs and scope are in the
[tool-trial report](docs/results/tool-trials.md).

Exposing the compact patch as a structured local MCP tool changed the result. Five
successful `patch_scene` trials each used **one tool call** and had medians of **29,907
total / 222 output tokens and 7.0 s**. Against the native shell-tool arm this reduced
total tokens **68.2%** and wall time **2.93x**; against tool-based HyperFrames editing it
reduced total tokens **59.6%**, output tokens **74.7%**, and wall time **3.33x**. This is
the first verified end-to-end total-token benefit in a real tool workflow, limited to
this tiny single-model edit. Raw runs are in the
[tool-trial report](docs/results/tool-trials.md).

For a two-node, two-property atomic `patch_nodes` task, three MCP trials succeeded with
medians of **30,614 total / 528 output tokens, one tool call and 12.7 s**. Direct
HyperFrames CSS editing used **307,355 / 4,862, 14 calls and 78.7 s** across the same
three-trial count. MCP reduced total tokens **90.0%**, output tokens **89.1%**, and wall
time **6.20x**. HyperFrames runs varied from 130k–474k tokens and 6–19 calls; the raw
variance is retained in the [tool-trial report](docs/results/tool-trials.md).

Five failed-call recovery trials first requested a nonexistent node (structured MCP
failure), then corrected to `accent` in the same task. Every run used exactly two calls,
left the original scene byte-identical, and produced only the valid final result. Median
usage was **45,255 total / 357 output tokens, 2 calls and 10.5 s**—about 15.3k tokens and
3.52 s over first-call success, with no partial publication.

The MCP server now also exposes `render_preview`, using the deterministic Rust rasterizer
to write PNG without FFmpeg. Five model edit-render trials each made exactly two calls
(`patch_scene`, then `render_preview`) and produced a decodable 160x100 PNG of 743 bytes.
Median usage was **45,513 total / 269 output tokens and 8.62 s**; raster time was below
the receipt's 1 ms resolution. The preview call added about 15.6k tokens over patch-only.
This closes the native edit-to-preview loop.

A matched three-pair edit-and-MP4 follow-up required both systems to deliver a decodable
160x100, 10 fps, ten-frame, one-second H.264 file. All six tasks succeeded. RenderWeave
MCP `patch_scene` plus `render_scene` had medians of **44,748 total / 393 output tokens,
two calls and 15.0 s**; HyperFrames 0.10.81 source editing plus real CLI rendering used
**91,787 / 1,055, eight calls and 30.6 s**. Total tokens fell **51.25%**, output tokens
**62.75%**, uncached input **49.42%**, and wall time improved **2.04x**. Decoded outputs
measured SSIM All 0.996825 / PSNR 46.41 dB. A `deepseek-flash` replication also succeeded
6/6: RenderWeave used **59,564 total / 506 output tokens, two calls and 7.7 s**, versus
HyperFrames **91,519 / 1,031, five calls and 20.1 s**, reducing total tokens **34.92%**,
output tokens **50.92%** and wall time **2.61x**. The direction reproduced on both models.
A larger matched task expanded the source to 27 nodes: 6,821 bytes of native JSON versus
7,122 bytes of HyperFrames HTML, with atomic accent/card edits and all 24 tiles retained.
For `deepseek-v4-pro`, RenderWeave used **44,873 total / 396 output tokens, two calls and
16.9 s** versus HyperFrames **105,527 / 1,690, eight calls and 44.7 s** (57.48% fewer
total tokens, 76.57% fewer output tokens, 2.64x faster). `deepseek-flash` measured
**60,293 / 670 / two calls / 8.9 s** versus **161,699 / 1,705 / eight calls / 26.4 s**
(62.71% fewer total tokens and 2.98x faster). Across both scenes and models, 24/24
decoded deliverables succeeded. These remain one-second videos rather than multi-file or
long-composition proof; the [MP4 trial report](docs/results/mp4-trials.md) records the
exact tasks, permission boundary, variance and raw samples.

The same four tool arms were repeated with `deepseek-flash` (12/12 tasks successful).
Single-edit MCP used **44,955 total / 318 output tokens**, 55.2% fewer total and 85.1%
fewer output tokens than HyperFrames editing, with 3.17x lower wall time. Atomic batch MCP
used **45,205 / 402**, 52.5% fewer total and 77.6% fewer output tokens, with 2.01x lower
wall time. The total-token benefit therefore reproduced across both models tested.

On a checked-in 27-node scene (6.8 KB JSON / 5.8 KB HTML with 24 tiles), three
`deepseek-v4-pro` trials per arm all succeeded. MCP `patch_nodes` used a median **30,725
total / 514 output tokens, one call and 11.8 s**; HyperFrames source editing used
**233,763 / 6,770, 10 calls and 110.8 s**. MCP reduced total tokens **86.9%**, output
tokens **92.4%**, and wall time **9.41x**. One MCP run inspected before patching; the other
two patched directly. This shows the structured path is largely insensitive to added
static source nodes on this corpus.

### Workspace

The repository is split by invariant boundary:

| Crate | Responsibility |
|---|---|
| `renderweave-ir` | Immutable scene model, timeline math, validation, hashes, dirty-frame planning |
| `renderweave-render` | CPU reference rasterizer, embedded-font text, reusable RGBA targets |
| `renderweave-cache` | Content-addressed disk cache and bounded decoded-frame memory layer |
| `renderweave-html` | HTML5 parsing and explicit inline-CSS/keyframe compilation |
| `renderweave-encode` | Direct-frame FFmpeg pipeline and optional AAC muxing |
| `renderweave-agent` | Transactional semantic node patches and receipts |
| `renderweave-mcp` | stdio MCP adapter with workspace-root confinement |
| `renderweave-cli` | Human/agent command line, diagnostics and schema export |
| `renderweave-bench` | Reproducible performance and tokenizer measurements |
| `renderweave-glsl` | GLSL ES lifting, Naga typed IR, compiled/interpreter CPU and opt-in wgpu fragment backends |
| `renderweave-script` | QuickJS execution with explicit virtual clock and timer/microtask queues |
| `renderweave-web` | Headless Blitz/Vello HTML runtime, DOM bridge, Canvas 2D and WebGL adapters |

### Quality and reproducibility

- Cross-platform CI on Ubuntu, Windows and macOS 15.
- Formatting, strict Clippy and locked dependency builds.
- Dedicated FFmpeg job performs real encode/decode validation.
- End-to-end CI renders the HTML/CSS fixture and uploads the MP4 as a workflow artifact.
- Checked-in [Scene JSON Schema](docs/scene.schema.json) is guarded against drift.
- Deterministic frame tests compare tight RGBA output byte-for-byte.
- Cache corruption tests reopen the disk layer and verify automatic repair.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo run --release -q -p renderweave-bench
```

### Project status

RenderWeave is building toward a production-ready native renderer on a deliberately
tested subset. The current repository is usable end-to-end, with parallel workers,
verified frame/artifact caches, bounded progress snapshots, cooperative cancellation and
crash-safe resume at independently encoded segment boundaries. The next engineering gates
are broader CSS/browser compatibility, larger cross-project quality and performance
corpora, wider token/TCO trials and a pinned Chrome conformance backend.

See [the roadmap](docs/roadmap.md) for the verified boundary and planned work.

### Contributing

Issues and focused pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) and
[SECURITY.md](SECURITY.md) before sending parser, cache, encoder or MCP changes.

### License

RenderWeave is released under the [MIT License](LICENSE). The embedded DejaVu Sans font is
distributed under its own license; see [third-party notices](THIRD_PARTY_NOTICES.md).
