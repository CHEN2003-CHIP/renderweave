# HyperFrames 官方 NYT 图表迁移验收

2027-01-01，使用 HyperFrames 官方仓库提交
`b458ab34d1acc6dd497383ac9dd2ccfca9172247` 的
`registry/examples/nyt-graph` 做真实外部项目验收。源文件、字体与许可哈希、迁移记录、
截屏哈希和 HyperFrames 参考帧比较保存在
[原始 JSON](hyperframes-nyt-graph-acceptance.json)。

## 从官方源码到离线项目

原示例通过 jsDelivr 加载 GSAP、通过 Google Fonts 加载 Libre Baskerville 与 Libre
Franklin，并含两层 HyperFrames composition。迁移只替换外部资源地址：

- GSAP 3.14.2 改为项目内固定文件；
- Google Fonts 改为五个哈希固定的 TTF `@font-face`，并将两份 SIL OFL 1.1 许可随项目
  保存；
- 原始 HTML、CSS、JavaScript、尺寸和时间线不改。

固定字体位于 `fixtures/fonts/libre/`，不嵌入生产二进制。RenderWeave 与 HyperFrames
参考都渲染同一个完全本地化项目，因此质量比较不再混入在线字体是否成功加载的差异。

首次运行还暴露并修复了 HTTPS 构建缺陷：`ureq` 虽编译了 `native-tls`，却没有显式选择
provider，随后默认 WebPKI 根又拒绝本机可访问的证书链。现在固定使用 NativeTLS 与操作
系统根证书（`native-tls-platform-roots`）。独立探针允许 `unpkg.com`，首次含网络获取
的渲染回执为 **9,034 ms**，第二个新进程命中内容寻址缓存为 **64 ms**；两次 PNG 哈希
相同，盒子像素均为 `[34,197,94]`。这只是 HTTPS 与缓存正确性证据，不作为通用性能收益。

## 官方项目驱动的兼容修复

1. 原示例设置折线描边长度时调用 `SVGGeometryElement.getTotalLength()`。Rust DOM 现按
   用户单位求长度：path 用 kurbo 解析并计算曲线弧长，同时覆盖线、折线、多边形、圆、
   椭圆、普通和圆角矩形。HTML 元素不会错误获得 SVG-only 方法。
2. composition 时间驱动原先调用 GSAP `seek(t)`，默认跳过事件回调，百分比标签停在
   `0.0%`。根和子 composition 现使用 `seek(t, false)`，真实 GSAP 回归同时验证根与
   scene 在 `0.5s` 执行 `onUpdate` 并更新为 `0.50`。
3. Blitz 的 Stylo 能算出作者 CSS 的 `fill`、`stroke`、font 和 opacity，但旧版在把
   inline SVG 序列化给 usvg 时只复制原始属性，计算样式在到达绘制层前丢失。本项目以
   MIT/Apache-2.0 上游源码 vendoring `blitz-dom 0.3.0-beta.6` 到 `vendor/blitz-dom`，
   在序列化时追加 Stylo 已解析的展示属性，未替换或修改 Stylo/usvg。
4. 该版 Stylo 尚不解析 SVG `text-anchor`。作者在 `<style>`、外部 `.css` 文件或
   `style=` 中写入的 `start|middle|end` 现被保留为自定义属性，由 vendored 序列化器
   恢复为标准 `text-anchor`；选择器、级联和覆盖仍由 Stylo 决定。
5. `doctor` 现报告 SVG 几何、作者样式能力、网络策略、缓存和 TLS provider，并继续
   列出真实不支持边界。

官方项目在 1920×1080 的 `0s`、`5s`、`10s` 均成功渲染且三帧不同。最终帧可见正确
颜色的柱体与网格、居中标签、路径推进、移动点，以及由回调更新的 `2.1%`、`2.8%` 等
数值。

## 与 HyperFrames 的最终对照

同一本地化项目由 HyperFrames 0.10.81 渲染 `9.9–10.0s` 的 3 帧 PNG；3 帧哈希相同，
取末帧作为参考。RenderWeave 第 `10s` 帧比较如下：

| 指标 | 修复前 | 修复后 |
|---|---:|---:|
| RGB PSNR | 18.1193 dB | **33.8524 dB** |
| 平均绝对通道差 | 8.5363 | **0.2958** |
| 最大通道差 | 250 | 200 |
| 超过 16 级的通道比例 | 8.331% | **0.385%** |
| 柱体像素，RenderWeave / HyperFrames | `[0,0,0]` / `[92,92,92]` | 均为 `[92,92,92]` |
| 背景像素 | 一致 | 均为 `[250,249,246]` |

这项结果证明一个真实官方项目在固定依赖与字体后已经达到高结构一致性；最大差值仍集
中在极少数文字边缘像素，不把它描述成逐像素相同。当前没有对这一个外部项目做双渲染
SSIM 或跨平台重复，也没有把它加入标签发布门槛，因此它仍是阶段性外部验收，不是整个
HyperFrames 兼容集完成的证明。

本机复现 RenderWeave 三帧与比较的命令为：

```sh
python scripts/hyperframes_external_acceptance.py \
  --upstream-example target/upstream-hyperframes-b458ab3/registry/examples/nyt-graph \
  --gsap target/tools/npm-cache/_npx/5755502c08473b0d/node_modules/hyperframes/dist/vendor/npm/gsap@3.14.2/dist/gsap.min.js \
  --font-dir fixtures/fonts/libre \
  --reference target/external-acceptance/hf-nyt10-local/frame_000003.png
```

HyperFrames 参考使用原始 JSON 中记录的 `render --format png-sequence --start 9.9
--end 10 --fps 30 --workers 1 --no-browser-gpu` 命令渲染脚本生成的同一迁移目录。

## 完成度更新

上一阶段废止了“约 99%”路线图贴近度，改用四项等权证据评分。本阶段真实官方项目由
18.12 dB 提升到 33.85 dB，字体和许可已固定，SVG 样式修复也可被小型回归稳定复现，
因此将估计从约 75% 小幅更新为 **约 76%（合理区间 73%–79%）**：

| 维度 | 上一阶段 | 当前 | 依据 |
|---|---:|---:|---|
| 能力覆盖 | 72% | **73%** | 增强真实 SVG/CSS 与字体迁移能力；9 个官方项目仍只验证 1 个 |
| 输出质量 | 68% | **72%** | 官方项目 33.85 dB、柱体和字体一致；仍无完整外部矩阵和跨平台质量证明 |
| 性能与 token 收益 | 80% | **80%** | 固定语料收益成立；本阶段没有模型调用或同质量外部 TCO 新数据 |
| 工程化成熟度 | 78% | **80%** | 增加 vendored 最小上游补丁、OFL 资产、许可和回归；升级上游及发布门槛仍待完成 |

四项平均为 **76.25%**。下一阶段继续运行其余八个官方 registry 项目，再把外部项目质量、
安装、升级与恢复检查接入发行门槛。受支持范围初步可推广完成仍需持续验证，滚动估计
保持约 6–12 周；任意 Chrome 全量等价不设虚假的固定日期。

## 回归

- WebRuntime 库单元 **48/48**、headless **71/71**；新增静态/动态 SVG 作者样式像素测试与外链样式级联测试。
- CLI 二进制单元 **2/2**、集成 **15/15**。
- 真实 GSAP 外部测试 **2/2**，包含根/子 composition 回调。
- 官方 NYT 外部验收生成 `0s/5s/10s` 三帧，最终帧 33.8524 dB。
- 外部 Three.js 环境测试按原设计忽略；本阶段无模型 token 测量。
