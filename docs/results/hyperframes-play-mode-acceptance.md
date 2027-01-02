# HyperFrames 官方 Play Mode 迁移验收

2027-01-01，对 HyperFrames 官方仓库提交
`b458ab34d1acc6dd497383ac9dd2ccfca9172247` 的 `registry/examples/play-mode` 完成
第八个项目验收。固定依赖、七帧像素指标与最终二进制哈希见
[原始 JSON](hyperframes-play-mode-acceptance.json)。

## 固定依赖与覆盖

模板的视频占位符使用固定 A-roll MP4 与 `14.72`，GSAP 3.14.2 本地化；外部 Nunito
Google Fonts链接移除，由嵌入的确定性 Nunito 400/700/900 提供字体，渲染时网络关闭。
源CSS、脚本、三层统计卡、字幕和动画时间线不改。视频 SHA-256为
`7a1943dcffd08baa22e117e05868097f9cb1a6a0c9e55de3a6bc681644dd7819`。

实际覆盖包括：

- 1920×1080 白色/蓝色动态背景、带8px白色边框及圆角阴影的缩放A-roll；
- GSAP `elastic.out`、`back.out/in`、百分比位移、x/y/scale关键帧；
- 47%、62%、75% 三种旋转贴纸卡、装饰圆形/胶囊与黑色描边；
- Nunito 900 大数字/标签、动态粉红字幕、`backgroundColor` 插值；
- 根级 background/aroll timeline 在作者脚本访问 `window.__timelines` 前完成注册；
- 标题 `filter: drop-shadow(...) drop-shadow(...)` 的白色字形偏移与第二层阴影。

## 通用修复

**作者 timeline 注册表。** HyperFrames运行时在执行作者脚本前创建
`window.__timelines`。RenderWeave只创建内部scene注册表，background脚本因此报
`cannot set property 'background' of undefined`。现在所有含`data-composition-id`的
文档（包括没有子composition的单文件项目）都在body脚本之前初始化两个注册表。

**动态视频内在尺寸。** `<video style="width:100%; height:auto">` 首次布局时
custom widget 尚未附加，高度落为默认150px；后续帧更新只替换widget，未把内在尺寸变化
标成布局损伤。修复后初始附加/尺寸变化会触发布局，后续同尺寸帧更新不会重复重建。
视频从150px恢复到1080px，2.8s整帧由约4.13提升到24.08 dB。

**视频内容盒。** Blitz已在custom widget外层平移到内容盒，widget内部又扣除一次边框；
对8px边框产生双倍内缩。移除内层重复偏移后，5.5s继续提升，并在缩放视频上按祖先最终
尺度预过滤纹理，避免只在Vello bilinear阶段缩小原生帧。

**采样相位与BT.709。** 无色彩空间元数据的H.264由FFmpeg按显式BT.709矩阵和accurate
rounding转换；子像素分析发现仅预过滤仍存在随父级scale变化的纹理相位误差。widget
现在同时接收自身与祖先变换尺度，让内容裁剪、Lanczos/三角预过滤和最终映射使用同一
坐标系。2.8s提高到30.81 dB，5.5s提高到28.31 dB，最低帧不再贴着24 dB门槛。

**文本drop-shadow链。** Vello CPU当前只消费过滤器图首个节点。对纯文本元素的完整
drop-shadow列表，改为沿已有逐字形阴影路径绘制全部层，保持列表顺序。标题从缺少白
色偏移到1.2s达到33.79 dB。工作区可选的通用`filters` feature经实测会使贴纸边缘变差，
因此未启用；详见已知差距。

## 准确目标时间结果

HyperFrames 0.10.81 用 `--no-browser-gpu` 为每个 T 生成 `T-0.1s..T+0.1s`、10fps
PNG sequence；end 为开区间。参考按直通alpha合成到声明的白色背景后比较。

| 时间 | 阶段 | RGB PSNR | 平均绝对通道差 | 最大通道差 | 超过16级通道 |
|---:|---|---:|---:|---:|---:|
| 0.8s | 标题弹入与前段字幕 | **33.6748 dB** | 1.98375 | 160.00 | 1.1814% |
| 1.2s | 标题稳定与A-roll入场 | **33.7888 dB** | 2.00646 | 150.00 | 0.9914% |
| 2.8s | 47% 贴纸与视频放大 | **30.8084 dB** | 2.11341 | 255.00 | 1.0825% |
| 5.5s | Blue背景与62%贴纸 | **28.3095 dB** | 1.59397 | 255.00 | 0.8490% |
| 9.5s | 蓝底转白与75%贴纸 | **31.7939 dB** | 1.99195 | 255.00 | 0.7704% |
| 12.5s | 第三贴纸后段 | **31.6163 dB** | 2.04285 | 255.00 | 0.6603% |
| 14.6s | 最终取景与结尾字幕 | **36.7569 dB** | 2.01853 | 139.00 | 0.2193% |

七帧为 **28.3095–36.7569 dB**，全部高于24 dB；最低值仍有约4.3 dB余量。少量通道差
达到255，集中在动画图形边缘和高对比视频边界，没有用平均差掩盖。

共享视频路径还做了旧项目抽查：Swiss Grid 4.9s由29.6140提升到29.6942 dB，Kinetic
Type 9s由30.4223提升到30.4486 dB。历史JSON仍保留其原二进制证据；此次抽查证明新
BT.709/预过滤/相位路径没有造成旧视频项目质量退化。

## 已知差距

- `.sticker-stack` 的容器级单层`drop-shadow`尚无等价绘制；纯文本标题的两个drop-shadow
  已实现。Vello CPU的可选单节点filter路径经实测会恶化边缘，因此明确拒绝，不把它写成
  已通过。
- Warm Grain的程序化`feTurbulence`颗粒仍未实现，和容器阴影一起保留在效果层欠账。
- 验收为逐帧PNG，不包含A-roll音频混入MP4；时间点10ms精度与视频25fps帧边界仍有常规
  取整语义，本阶段未改视频时间映射。

## 性能、token与完成度

JSON中debug `render-web-preview`墙钟约9.17–12.88秒，含每进程启动、视频探测、预过滤、
页面解析与首帧准备，不作为吞吐/内存/冷启动收益。本阶段没有模型调用，不新增token
结论；既有受控性能/token数据保持不变。

官方覆盖从7/9增至 **8/9**。能力覆盖81%→**82%**、输出质量81%→**82%**、性能与token
保持**80%**、工程化成熟度85%→**86%**；四项等权平均82.5%，报告约
**83%（合理区间80%–86%）**。只剩`path-traced-3d`；它未验证前不报9/9。

## 回归

- WebRuntime库单元**54/54**、headless**76/76**；新增timeline预注册、inline SVG
  currentColor、文本drop-shadow与兄弟节点/临时重挂顺序回归；
- CLI二进制单元**2/2**、集成**15/15**，真实GSAP**2/2**，WebRuntime严格Clippy通过；
- `scripts/hyperframes_play_mode_acceptance.py`记录上游、GSAP、视频、字体许可、参考帧
  与最终二进制哈希；最终debug二进制为
  `34599c8ce253e137578e005c5d04dcfe0d738259a29c664d6af90378cf3ae242`。
