# HyperFrames 官方 Swiss Grid 迁移验收

2027-01-01，对 HyperFrames 官方仓库提交
`b458ab34d1acc6dd497383ac9dd2ccfca9172247` 的 `registry/examples/swiss-grid`
完成第五个项目验收。原始输入、迁移、五个时间的像素指标、字体许可和二进制哈希见
[原始 JSON](hyperframes-swiss-grid-acceptance.json)。

## 固定依赖与迁移

官方文件仍是带 `__VIDEO_SRC__/__VIDEO_DURATION__` 的 registry 模板，不能直接执行。
本验收沿用 Kinetic Type 的固定依赖口径：填入与原始 URL 文件名摘要一致的 9,671,596
字节 A-roll MP4（SHA-256
`7a1943dcffd08baa22e117e05868097f9cb1a6a0c9e55de3a6bc681644dd7819`），时长填
`14.72`，GSAP 3.14.2 改为本地固定文件，删除三个子 composition 中重复的远端 GSAP
标签。HTML/CSS/JavaScript 的构图、动画和时间线不改，渲染时网络关闭。

这一定义按“固定远程依赖后的官方项目”计数，不声称占位模板可以原样运行。此前
`getElementById("caption-container")` 随模板 ID 重写的问题已修复，由现有库单元回归
覆盖。最终覆盖：

- data-sized 根盒、A-roll 的位移和尺寸关键帧、圆角、阴影与 14.72 秒时长；
- intro、graphics、captions 三个嵌套 composition 及各自 GSAP 本地时钟；
- 动态创建 caption DOM、硬切 `display`、大写转换、负字距、1600px 限制与右侧裁剪；
- 决策图中的 900 Black、700 Bold、300 Light 请求和 Helvetica/Helvetica Neue/Arial
  字体族回退；
- Rust 原生 DOM/CSS、文字 shaping、视频解码、网格/SVG/卡片和整帧合成。

## 根因与修复

旧的 4.9s 负向诊断只有 19.0917 dB，caption 区平均绝对通道差 37.42。字体检查进一步
确认 Parley 当时确实选中了系统的 Arial Bold，且 CSS 已是 700 字重、72px；继续替换
本机字体名称不能解决问题。

读取 HyperFrames 运行中的 CSSOM 与 `document.fonts` 后定位到差别：HyperFrames
编译器会把 Helvetica/Helvetica Neue/Arial 映射到打包的 Inter，并向页面注入
`@font-face`。直接让 Chrome 加载原始 HTML 会走 Windows Arial，而 HyperFrames 成片
不会。RenderWeave 现对带 `data-composition-id` 的 composition 文档注册同一组
deterministic Inter 400/700/900；作者已有的同族 `@font-face` 优先，普通 HTML 仍按
Chrome 的系统字体规则解析。该路径同时进入 DOM 字体集合和 Canvas 字体注册表。

三份字体是 HyperFrames 0.10.81 使用的未修改 `@fontsource/inter` Latin WOFF2，共约
72KB，随二进制嵌入。文件 SHA-256、来源和 SIL OFL 1.1 全文分别在
`assets/fonts/README.md`、`assets/fonts/LICENSE-Inter.txt` 和原始 JSON 中。

新增 `RW_FONT_DIAGNOSTICS=1` 时，最终绘制 run 会在 stderr 输出实际 blob、字体族/子族、
face 字重、请求属性、合成标志、字号和字形数；默认关闭。该诊断直接区分了“请求分配给
哪个 CSS 族”和“最终栅格化选中哪个 face”。

## 准确目标时间结果

两侧渲染同一固定项目。HyperFrames 0.10.81 用 `--no-browser-gpu` 为每个 `T` 生成
`T-0.1s..T+0.1s`、10fps PNG sequence；end 为开区间，因此第二帧准确位于 T。

| 时间 | 阶段 | RGB PSNR | 平均绝对通道差 | 最大通道差 | 超过 16 级通道 | caption 区平均差 |
|---:|---|---:|---:|---:|---:|---:|
| 1.5s | intro 与 A-roll | **25.3002 dB** | 1.17716 | 235 | 1.0014% | 1.6532 |
| 2.8s | 47% 统计卡 | **32.6131 dB** | 1.10633 | 232 | 0.4584% | 2.3059 |
| 4.9s | 62% 统计卡与字幕 | **29.6140 dB** | 1.42900 | 232 | 0.6304% | 2.6695 |
| 9.4s | 3/4 统计卡与字幕 | **33.6487 dB** | 1.04658 | 232 | 0.3606% | 1.8153 |
| 13.0s | 后段版式与字幕 | **35.1394 dB** | 0.95148 | 232 | 0.1275% | 0.7848 |

五帧为 **25.3002–35.1394 dB**，全部高于 24 dB 门槛。4.9s 相比修复前提高
10.52 dB，caption 区平均差从 37.42 降到 2.67；早期标题阶段仍是最低点。

边界没有删掉：Inter 300 请求当前由最近的 400 face 承担，HyperFrames 则取更轻的
Inter 300，因此标题副文案和小标签的笔画宽度不同；视频帧还有既有的解码/色彩路径差。
本验收是逐帧 PNG 预览，不包含 A-roll 音频混入最终 MP4。`--no-browser-gpu` 参考的
4.9s PNG 与硬件 GPU 参考哈希不同，因此固定前者，避免把宿主 GPU 路径混入质量数据。

## 性能、token 与完成度

JSON 记录 debug `render-web-preview` 墙钟约 9.11–11.12 秒，包含每进程启动、视频探测、
页面解析与首帧准备。这是诊断观察，不包装成相对 HyperFrames 的速度、吞吐或内存结论；
本阶段没有模型调用，也不新增 token 收益声明。既有受控性能/token 数据保持不变。

官方覆盖从 4/9 增至 **5/9**。能力覆盖 78%→**79%**、输出质量 78%→**79%**、性能与
token 保持 **80%**、工程化成熟度 82%→**83%**；四项等权平均 80.25%，仍报告为约
**80%（合理区间 77%–83%）**。剩余四个项目、其余字体族、音频成片和安装包多平台
证据继续限制推广判断。

复现入口是 `scripts/hyperframes_swiss_grid_acceptance.py`；原始 JSON 绑定最终
`rweave.exe`、输入文件、字体、GSAP、视频和五份参考帧的哈希。

## 回归

- WebRuntime 库单元 **54/54**，含普通 HTML 保留系统字体、composition 注入、内联
  `@font-face` 优先和本地链接样式表 `@font-face` 优先四项字体回归；
- WebRuntime headless **72/72**，CLI 二进制单元 **2/2**、集成 **15/15**，真实 GSAP
  **2/2**；WebRuntime 严格 Clippy 通过；
- Product Promo 4s 重渲染 SHA-256 仍为
  `968619a6c531037e9d2ba52cb65e49f2e4ef19e8a1138c5962652c00253edfe4`，Kinetic Type
  0.5s 仍为
  `6fa335dae865b1e79c1f608cc10e085500527f4b93def9e500e18885b7577f30`，均与旧验收
  逐字节相同，链接 `fonts.css` 的作者 Inter face 没有被兼容层覆盖。
