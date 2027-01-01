# HyperFrames 官方 NYT 图表迁移验收

2027-01-01，使用 HyperFrames 官方仓库提交
`b458ab34d1acc6dd497383ac9dd2ccfca9172247` 的
`registry/examples/nyt-graph` 做真实外部项目验收。原文件哈希、迁移记录、截屏哈希和参考帧比较保存在 [原始 JSON](hyperframes-nyt-graph-acceptance.json)。

## 迁移方式与首个失败

原示例通过 jsDelivr 加载 GSAP、通过 Google Fonts 加载字体，并含两层 HyperFrames
composition。离线验收只把 GSAP 3.14.2 改为项目内固定文件，其余 HTML/CSS/JS 不改；
字体样式表保持原样，在没有网络授权时被跳过。

首次运行暴露了安装包的 HTTPS 缺陷：`ureq` 编译了 `native-tls`，但 provider 没有被
显式选中，报错要求未启用的 Rustls。选中 NativeTLS 后又发现默认 WebPKI 根拒绝本机
可访问的证书链。现在固定使用 `native-tls` 与操作系统根证书
（`native-tls-platform-roots`），Windows/macOS/Linux 都能随系统信任库更新，无需把固定
网站根证书打进 JSON 或二进制。

独立 HTTPS 探针允许 `unpkg.com`、渲染前下载并校验一个 GSAP 3.14.2 脚本，再用两个新
进程运行。首次含网络获取的渲染回执为 **9,034 ms**，第二次内容寻址缓存回执 **64 ms**；
两次 PNG SHA-256 相同，盒子像素都为 `[34,197,94]`。这只是网络获取与缓存正确性证据，
不作为一般渲染速度或冷启动收益。原始结果见 [HTTPS 探针](https-remote-script.json)。

## 官方示例打通的能力

`nyt-graph` 随后依次暴露并验证了三个能力：

1. 原示例在设置折线描边长度时调用标准 `SVGGeometryElement.getTotalLength()`。Rust
   DOM 现按用户单位返回长度：`path` 用 kurbo 解析 SVG path 并求弧长；还覆盖线、折线、
   多边形、圆、椭圆、普通矩形和圆角矩形。HTML 元素不会错误获得这个 SVG 方法。
2. composition 时间驱动原先调用 `timeline.seek(t)`，GSAP 默认跳过事件回调，因此官方
   图表的百分比标签停在 `0.0%`。根与子 composition 现在调用 `seek(t, false)`，每帧
   执行 `onUpdate`。真实 GSAP 回归同时检查根与 scene 在 `0.5s` 都更新为 `0.50`。
3. `doctor` 新增网络就绪字段：默认关闭、允许列表 HTTPS、固定内容缓存、TLS provider
   与配置变量；同时公开已知 `svg_stylesheet_presentation_properties` 边界。

官方项目在 1920×1080 的 `0s`、`5s`、`10s` 均成功渲染且三帧不同。最终帧能看到柱体
增长、折线描边推进、点沿路径移动，百分比标签由回调更新到 `2.1%` 等实际数值。

## 与 HyperFrames 的实际差距

同一迁移项目由 HyperFrames 0.10.81 渲染 `9.9–10.0s` 的 3 帧 PNG。3 帧哈希相同，取末帧
作为参考。RenderWeave `10s` 与参考帧比较：

| 指标 | 结果 |
|---|---:|
| RGB PSNR | **18.1193 dB** |
| 平均绝对通道差 | **8.5363** |
| 最大通道差 | 250 |
| 超过 16 级的通道比例 | **8.331%** |
| RenderWeave 柱体像素 | `[0,0,0]` |
| HyperFrames 柱体像素 | `[92,92,92]` |

差距不是随机噪声。Blink/Chrome 会应用作者样式表中的 SVG 展示属性；当前 Blitz 路线
对静态/动态 SVG 的 `fill`、`stroke`、`font-*`、初始 `opacity` 等类规则未生效，导致柱体
变黑、网格线缺失、标签字重/颜色/位置不同。参考项目还依赖未固定的 Google 字体，本
轮离线运行按系统字体回落。**因此该项目已经能运行和展示动画，但尚未达到视觉等价，
不能计为一次通过的 HyperFrames 替换验收。**

## 完成度口径纠正

旧报告中的“约 99%”来自计划任务贴近程度的内部指数，与用户指定的“能力覆盖、输出
质量、性能与 token 收益、工程化成熟度”综合口径不一致；真实官方示例出现 18.12 dB
差距后继续沿用 99% 会误导发布判断。本阶段废止该口径，改为四项等权、以证据约束的
区间评分：

| 维度 | 估计 | 依据 |
|---|---:|---|
| 能力覆盖 | 72% | 自有主链与多文件/模块能力较广；9 个官方示例只开始验证第 1 个，并发现 SVG 样式覆盖缺口 |
| 输出质量 | 68% | 固定媒体语料 SSIM 约 0.96–0.982；真实官方示例只有 18.12 dB，且存在明显样式差异 |
| 性能与 token 收益 | 80% | 受控固定语料有 4.82–8.26× 等收益和 51.25%–90% token 降幅；尚无完整外部项目同质量 TCO |
| 工程化成熟度 | 78% | 三平台包、doctor、恢复控制、CI 与严格检查已具备；HTTPS 构建缺陷仍逃逸到真实外部验收，字体固定和外部兼容认证不足 |

四项等权平均为 **74.5%**，对外报告为 **约 75%（合理区间 72%–78%）**。这不是代码倒退，
而是把“内部计划完成很多”与“用户可替换 HyperFrames 的程度”分开。达到可推广初步
完成的门槛应是声明范围内的真实项目通过视觉、稳定性、安装和恢复验收；当前仍未达到，
下一优先级是 SVG 作者样式、字体固定/授权、再扩展到其余官方 registry 示例。稳定 1.0
继续按滚动估算，不因本阶段修正百分比而给出虚假的固定日期。

## 回归

- WebRuntime 库单元 **48/48**、headless **69/69**，新增 SVG 几何与动态回调路径覆盖；
- CLI 二进制单元 **2/2**、集成 **15/15**；
- 真实 GSAP 外部测试 **2/2**：原 transform 测试与新增根/子 composition 回调测试；
- `cargo clippy -j 1 --locked -p renderweave-web -p renderweave-cli --all-targets -- -D warnings` 通过；
- 外部 Three.js 环境测试仍按原设计忽略；没有新增模型 token 测量。
