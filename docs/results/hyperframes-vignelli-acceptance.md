# HyperFrames 官方 Vignelli 迁移验收

2027-01-01，对 HyperFrames 官方仓库提交
`b458ab34d1acc6dd497383ac9dd2ccfca9172247` 的 `registry/examples/vignelli` 完成第六个
项目验收。输入、迁移、七帧指标及最终二进制哈希见
[原始 JSON](hyperframes-vignelli-acceptance.json)。

## 固定依赖与覆盖

该模板同样需要填入 `__VIDEO_SRC__/__VIDEO_DURATION__`。验收沿用前两个视频项目的口径，
填入固定 A-roll MP4 和 `14.72`，将 GSAP 3.14.2 本地化并删除两个子 composition 的重复
加载；构图、CSS、脚本、动画时间线和 overlays 自身硬编码的16.88秒时长不改，渲染时
网络关闭。视频 SHA-256 为
`7a1943dcffd08baa22e117e05868097f9cb1a6a0c9e55de3a6bc681644dd7819`。

项目实际覆盖：

- 1080×1920 竖屏版式、A-roll cover、嵌套 overlays/captions 与三个独立 timeline；
- GSAP `x:"100%"` 百分比变换测量、`tl.set`、`from` 与 expo easing；
- 黑/红 curtain 位移、A-roll opacity 隐藏与恢复；
- 47% 三栏卡、62% 全屏深色卡及红色侧栏、右侧 3/4 卡片、末尾 Hyperframes branding；
- 动态 caption 创建、`innerText`、逐组进入/退出和硬隐藏；
- Helvetica/Helvetica Neue 映射到嵌入 Inter 400/700/900 的确定性字体链。

## 根因与修复

首轮七帧中五帧为27.39–38.17 dB，但4.2s和5.5s分别只有14.54和11.36 dB。深色背景出现，
白色数字、说明和红色侧栏被盖住。节点查询证明 transforms、opacity、颜色和矩形都正确，
进一步跟踪发现 GSAP 在换算百分比变换时会临时把目标节点移到根节点，测量后用
`nextElementSibling` 作为锚点调用 `insertBefore` 恢复。

RenderWeave 的 DOM 桥原先没有实现兄弟节点属性，`nextElementSibling` 为 undefined，
GSAP 因而走 `appendChild` 恢复，把本应位于 `full-content` 之前的背景卡移到了 DOM 末尾。
现在补齐 `previousSibling`、`nextSibling`、`previousElementSibling`、
`nextElementSibling`，沿用真实 Blitz DOM 子节点次序并把文本节点与元素节点分别处理。

修复后同一 5.5s 帧从 **11.3631 dB 提升到 40.3717 dB**；4.2s 达到39.3060 dB。新增的
headless回归验证文本/元素兄弟遍历，以及“临时移出、按原兄弟插回”后顺序保持不变。

## 准确目标时间结果

两侧渲染同一固定项目。HyperFrames 0.10.81 用 `--no-browser-gpu` 为每个 T 生成
`T-0.1s..T+0.1s`、10fps PNG sequence；end 为开区间，末帧准确位于 T。

| 时间 | 阶段 | RGB PSNR | 平均绝对通道差 | 最大通道差 | 超过16级通道 | caption 区平均差 |
|---:|---|---:|---:|---:|---:|---:|
| 0.7s | 入场与首组字幕 | **27.3851 dB** | 3.16615 | 134 | 1.1260% | 21.7918 |
| 2.5s | 47% 卡片与字幕 | **37.8822 dB** | 2.12454 | 117 | 0.1892% | 1.5847 |
| 4.2s | 遮罩切换与62%入场 | **39.3060 dB** | 0.08667 | 255 | 0.1292% | 1.2266 |
| 5.5s | 62% 全屏稳定态 | **40.3717 dB** | 0.18444 | 116 | 0.2165% | 1.4281 |
| 8.5s | A-roll 返回与3/4卡片 | **32.8859 dB** | 2.59889 | 143 | 0.9150% | 9.9794 |
| 10.0s | 3/4 卡片后段 | **35.9817 dB** | 2.22231 | 143 | 0.2879% | 3.0298 |
| 13.2s | Hyperframes branding | **38.1740 dB** | 2.26927 | 110 | 0.0835% | 1.8401 |

七帧为 **27.3851–40.3717 dB**，全部高于24 dB。4.2s 的平均通道差只有0.087，但极少数
重采样边缘仍达到单通道255；没有用该低均值掩盖最大差。0.7s与8.5s的 caption 区域分别
为21.79和9.98，仍受淡入淡出定位、Windows字形栅格与视频色彩路径影响。

验收仍是逐帧 PNG 预览，没有把 A-roll 原音混入最终 MP4，也没有对16.88秒 overlays
声明与14.72秒固定视频间的模板差异做作者未要求的改写。

## 性能、token 与完成度

JSON 记录 debug `render-web-preview` 墙钟约7.56–12.60秒，包含每进程启动、视频探测、
脚本/布局和首帧准备；不作为相对 HyperFrames 的吞吐或内存收益。本阶段没有模型调用，
不新增 token 结论，既有受控性能/token 数据保持不变。

官方覆盖从5/9增至 **6/9**。能力覆盖79%→**80%**、输出质量79%→**80%**、性能与 token
保持**80%**、工程化成熟度83%→**84%**；四项等权平均81.0%，报告为约
**81%（合理区间78%–84%）**。剩余 `warm-grain`、`play-mode` 与 `path-traced-3d`。

## 回归

- WebRuntime库单元 **54/54**、headless **73/73**，其中新增兄弟节点与 GSAP 恢复顺序回归；
- CLI二进制单元 **2/2**、集成 **15/15**，真实 GSAP **2/2**，WebRuntime严格Clippy通过；
- 公开验收脚本 `scripts/hyperframes_vignelli_acceptance.py` 记录最终 `rweave.exe`、输入、
  GSAP、视频和七份参考帧的哈希，重复运行图像哈希与像素指标一致。
