# HyperFrames 官方 Product Promo 迁移验收

2027-01-01，对 HyperFrames 官方仓库提交
`b458ab34d1acc6dd497383ac9dd2ccfca9172247` 的
`registry/examples/product-promo` 完成第三个外部项目验收。源文件与字体哈希、迁移、
HyperFrames 参考帧和七个时间点比较见
[原始 JSON](hyperframes-product-promo-acceptance.json)。

## 迁移与能力覆盖

源项目包含三个 data-sized scene、一个根级 caption composition、GSAP master timeline、
Inter 400/500/600/800 与三份本地 SVG 注册资产。迁移只替换外部依赖：GSAP 改为固定
本地文件，移除三个子 scene 中重复的远端 GSAP 标签，四个 Inter TTF 与 OFL 由本地
`fonts.css` 声明。源 HTML、CSS、JavaScript、资产与 20 秒时间线不改，离线渲染禁用网络。

项目实测覆盖：

- 三个嵌套 scene 在 0–1.5s、1.5–14s、14–20s 切换，父 `main` 时间线独立运行；
- 根级 `captions` timeline 与 scene 本地时间并行，并通过 GSAP `innerText` 更新三句字幕；
- GSAP `xPercent/yPercent/scale/rotation`、颜色、透明度、outline、stagger 与快速打字回调；
- 1440×900 白色 Web UI、动态尺寸标签、三枚协作者光标、评论气泡和逐字输入；
- assets panel、拖拽卡片、三张盖章卡片、checkmark、颜色变化与向左擦除转场；
- scene1 五块彩色 SVG Logo 从四角汇聚，scene5 glow、Logo、tagline 与 URL pill 收尾；
- 24px 全屏深色重复径向渐变点阵通过缓存 Pattern 绘制。

## 修复的两个通用缺口

首轮运行只有部分光标，主体的白色 Web UI 不在画面中。根因是模板根只在
`data-width/data-height` 声明尺寸，没有 CSS 宽高；HyperFrames runtime 会根据 data 属性
设置盒尺寸，而旧 expander 只设置 host。现在展开 scene 时会把 data 尺寸落到 template
根内联样式，作者已有 inline style 仍排在后面保持覆盖优先级。decision-tree/NYT 的显式
CSS 根尺寸行为不变。

尺寸修复后 caption 仍停在第一句。最小复现确认 GSAP 的
`set(target,{innerText})` 被 inline-style Proxy 误判成 CSS 属性：Proxy 对任何名字都返回
存在，且前缀探测把 `innerText` 变成 `WebkitInnerText`。现对 `innerText/textContent/`
`innerHTML/outerHTML` 及 vendor-prefixed 变体返回 undefined / `in=false`，GSAP 因而采用
标准 DOM 属性 setter。根级命名 timeline 也由 runtime 按 data-start/duration 转为本地时间。

## HyperFrames 多时间点结果

两侧渲染同一本地化项目并禁用网络。HyperFrames 0.10.81 对每个 `T` 渲染
`T-0.2s..T`、10fps PNG sequence，取末帧比较：

| 时间 | 阶段 | RGB PSNR | 平均绝对通道差 | 超过 16 级通道 |
|---:|---|---:|---:|---:|
| 0.5s | Logo 汇聚中段 | **24.7750 dB** | 1.20075 | 0.7606% |
| 4s | Web UI 入场完成 | **35.5882 dB** | 0.55905 | 0.7805% |
| 8s | 评论与字幕协作 | **32.7803 dB** | 0.73335 | 1.0368% |
| 12s | 拖拽/盖章卡片 | **33.0633 dB** | 1.06607 | 1.3905% |
| 15s | 第二 Logo 入场中段 | **26.1217 dB** | 0.93157 | 0.6286% |
| 18s | outro 稳定态 | **37.3247 dB** | 0.13149 | 0.1762% |
| 19.5s | 淡出前稳定态 | **37.3247 dB** | 0.13149 | 0.1762% |

第 4/8/12/18/19.5 秒的布局、字体、点阵、按钮、颜色与动态元素均高度一致。0.5s 与
15s 处于快速缩放/回弹中段，对两套引擎采样时刻和中间 easing/transform 插值最敏感，
PSNR 较低但均高于 24 dB；没有删去这两个不利样本。12s 的资产面板、注释气泡和卡片与
参考一致，最大差异集中在文字阴影/中间滤波与抗锯齿边缘。

本阶段没有模型调用，不新增 token 或受控性能收益声明。参考与 RenderWeave 的 PNG 哈希、
每个时间点原始回执及耗时保存在 JSON 中，不将单机 debug 时间包装成相对 HyperFrames
的速度结论。

## 完成度

官方覆盖从 2/9 增至 **3/9**。四项等权估计从约 77% 更新为 **约 78%（区间 75%–81%）**：

| 维度 | 上一阶段 | 当前 | 依据 |
|---|---:|---:|---|
| 能力覆盖 | 74% | **76%** | 多 scene、根级 timeline、data 尺寸及 GSAP DOM 属性写入通过；仍余 6 项 |
| 输出质量 | 74% | **75%** | 第三个官方项目七帧为 24.78–37.32 dB；快速动画中段仍低于稳定态 |
| 性能与 token | 80% | **80%** | 本阶段未新增受控性能或模型 token 数据 |
| 工程化成熟度 | 81% | **82%** | 两项通用修复均有回归和官方项目证据；跨平台发布门槛仍待补 |

平均 **78.25%**。仍不能宣布通用 HyperFrames 完成：剩余六个官方项目、受控吞吐/TCO、
公开包升级恢复和跨平台视觉矩阵尚未完成。

## 回归

- WebRuntime 库单元新增 template data 尺寸回归；完整库单元 **49/49**。
- 真实 GSAP 外部测试新增根级独立 timeline 的本地时间与 `innerText` setter 验证，**2/2**。
- WebRuntime headless **72/72**；CLI 二进制单元 **2/2**、集成 **15/15**。
- 官方 product-promo 在 0.5s、4s、8s、12s、15s、18s、19.5s 均完成渲染与参考比较。
