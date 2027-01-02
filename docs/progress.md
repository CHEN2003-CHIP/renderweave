# RenderWeave 进度与预计交付

最近更新：2027-01-02

当前阶段：`feat/highres-chrome-conformance`

管理完成度估计：**约 92%（合理区间91%–93%）**，四维为能力覆盖 **97%**、输出质量 **85%**、性能与 token **85%**、工程化成熟度 **99%**；加权为91.5%。

这里按用户指定的四个维度等权评估：能力覆盖、输出质量、性能与 token 收益、工程化成熟度。旧报告中的“约 99%”是内部路线图贴近度，已废止；它会让读者把大量固定语料成果误当成真实 HyperFrames 项目的高替换率。现行评分及证据见[工业化记分卡](industrialization-scorecard.md)。

## 当前可以怎么理解约 90%

- Rust 已经拥有从脚本执行、DOM/CSS 布局、Canvas 2D、WebGL、音视频处理到 H.264/AAC 编码的完整自有主链，不再以逐帧启动 Chrome 截图作为生产路径。
- 固定语料上已经得到可复查的性能和 token 收益：公开 `v0.1.0-rc.10` Windows 二进制在 640×360、720p、1080p 完整媒体富页面相对 HyperFrames 0.10.81 分别为 **8.26x / 降低 87.90% 墙钟**、**5.92x / 降低 83.10% 墙钟**与 **4.82x / 降低 79.25% 墙钟**；三档全部通过成片质量门槛，跨批耗时仅作观察，优化归因使用受控二进制对照。结构化 Agent 编辑的实测总 token 降幅分布在 **51.25%–90.0%**，具体数值受任务、工具调用方式、模型与数据集约束。
- 同一 1080p 场景已拆成 HTML、独立 CSS、独立经典 JavaScript 和本地媒体资产目录；Rust 与 HyperFrames 的多文件成片哈希都与各自内联版本完全相同，证明目录化组织没有改变字体、背景、Canvas、视频或音频结果。
- 同一场景的入口已改为 `type="module"` 并相对 import 独立 `chart.js`；两侧 ES 模块成片哈希再次与内联及经典脚本版本完全相同，覆盖延迟初始化与模块导出函数。
- Chrome视频后端新增`--chrome-static-frame-mode auto|off|force`：自动模式只对保守证明为时间无关的本地静态HTML捕获1帧并复用其余PNG，动态页面保持逐帧捕获；实际复用策略进入检查点键，动态`auto`与`off`沿用RC17逐帧键，回执记录原因与复用帧数。
- Rust Web Runtime的预览、视频、MCP与完成进度现在输出`renderweave.web-diagnostics.v1`：已知脚本/媒体差距有稳定代码和`requires_browser_fallback`，WebGL绘制分别统计GPU、延迟GPU、CPU参考回退与未归类路径。旧`diagnostics`字符串数组保留；完整artifact缓存命中明确标为未重新求值。
- `v0.1.0-rc.17` 是当前公开 GitHub prerelease，Release run `53295362386`首个attempt因macOS hosted runner未分配而缺少artifact，保留Linux/Windows产物并用标准rerun-failed-jobs完成attempt 2。三份公开归档重新下载均通过`SHA256SUMS`；公开Windows包用4个同键分段实测只创建1个编码段并正常成片。
- `v0.1.0-rc.16` 保留为历史公开预发布，其三平台归档、公开包阴影、RSS上限/降载与Chrome探针复验继续保留。
- `v0.1.0-rc.15`保留为历史公开预发布，Release run `53280197818`的三平台归档和公开包复验继续保留。
- `v0.1.0-rc.14`保留为历史公开预发布，Release run `53272814270`的三平台归档与公开包复验继续保留。
- Chrome 运行时 CI run `53264711916` 在 Ubuntu、Windows、macOS 上全部成功：三平台均真实启动 Chromium 162、完成异步 seek、截图和 WebGL2 上下文探测；Linux 验证 SwiftShader 回退，Windows 验证并正确识别 WARP，受控 PNG 在三平台逐字节相同。
- `evidence-auto`现在读取启动时的系统可用内存，Linux同时考虑control group剩余额度，并用调用者预算与可用内存的较小值选择已验证的worker拐点；回执记录原始预算、有效预算、可用字节和来源。Windows真机把1,048,576 MiB声明预算收缩为当时6,199 MiB可用内存。共享Screenshot后台页不再死等`requestAnimationFrame`，修复后30帧成片与隔离浏览器逐字节相同；本次不调整四项分数，仍为能力94、质量83、性能与token 84、工程98，综合约90%。
- 固定浏览器安装器不再把Windows的`VERSION`文件当作所有平台的必要条件：官方Linux ZIP没有该文件。安装器现在对暂存可执行文件实际运行`--version`并精确匹配版本。CI run `53271755593` 的Ubuntu、macOS arm64、Windows Chrome job全部成功，三平台均完成首次在线安装、doctor/WebGL2、30帧共享/隔离成片逐字节一致和3帧实时内存规划。
- 发行包新增零外部依赖的 `examples/web-importmap/`：inline import map 映射 `@demo/draw` 到相对 Canvas 模块；公开 RC10 二进制已将其渲染为 24 帧 H.264 示例。
- 模块加载现支持 inline 与本地外部 import map 的精确、前缀、作用域、动态映射与 SHA-2 SRI 完整性校验；真实 1080p `@app/chart.js → assets/` 项目的 RenderWeave 与 HyperFrames 成片哈希继续与内联控制完全相同。
- 开发分支进一步支持本地 `#` package imports 的精确映射、最长尾斜杠前缀、作用域逐级回退到全局映射，以及静态和字面量动态 import；真实 Chrome 与 Rust 的模块结果、执行顺序和 80×40 最终图像素完全一致。mapped 模块也已纳入成片依赖摘要，修改或恢复文件会相应改变/恢复缓存键。该能力尚未进入公开安装包。
- `rweave doctor` 现输出版本化的 `renderweave.doctor.v1` 自检合同：报告二进制版本与目标平台、已编译的渲染/媒体/模块能力、FFmpeg/`libx264`/AAC 就绪度和已知不支持边界；缺依赖时仍返回可机器处理的成功 JSON。
- 官方 HyperFrames registry 提交 `b458ab3` 的 `nyt-graph`、`decision-tree`、`product-promo`、`kinetic-type`、`swiss-grid`、`vignelli`、`warm-grain`、`play-mode` 与 `path-traced-3d` 默认画面均已有本地化通过证据。Play Mode 七帧为 **28.31–36.76 dB**，覆盖Nunito、动态内在尺寸视频、祖先缩放预过滤、BT.709/采样相位与文本drop-shadow链；项目样本覆盖为 **9/9**，不等于任意模式或任意时长均通过。
- 最后一个 `path-traced-3d` 的纯 Rust 路径仍是已保留的负结果：派生 192×108 帧只有22.52 dB且耗时159.452秒，原始1080p超过6分钟无输出。`renderweave-chrome` 的最终候选单worker 3帧 **1.579秒对6.612秒**，30帧 **3.127秒对8.135秒**；最快2 worker beginFrame为 **2.680秒**。显式Screenshot时2页面可共享1个Chrome，3.136秒、475MiB，比独立截图浏览器快2.78%、内存低26.86%，但比最快beginFrame慢17.02%。完整证据见[共享页面池报告](results/chrome-shared-browser-pool.md)。
- “可上线”的边界是受支持语料和声明的浏览器子集。任意网站、完整 Chrome API、全部 HyperFrames 项目和任意字体/媒体组合仍没有等价证明，因此不能把约 90% 解读成“任意项目直接替换”。
- Chrome 后端已支持版本化进度、协作取消、校验 PNG 检查点、损坏修复、断点恢复、有界 worker 池、共享截图页面、跨进程键租约、预算淘汰和内容寻址分段编码。项目后半段变色探针重新捕获12帧，却复用1个未变编码段、只重建2段；再次运行复用3段并启动0个浏览器。
- Chrome后端新增显式分段捕获/编码重叠：1080p、180帧三轮中位由12,787ms降至10,829ms（1.181× / 降低15.32%），3/3配对更快，最低配对解码PSNR 63.52dB；代价是采样峰值RSS由817MiB升至1,069MiB（+30.87%），因此默认关闭并在进度中报告`capturing_and_encoding`。真实取消后重启命中10帧、复用22段、只创建8段，成片解码像素等于未中断基线。该能力位于RC14之后，尚未进入公开安装包。

## 最新阶段：Chrome静态帧安全复用

Chrome视频后端新增`ChromeStaticFrameMode::{Auto,Off,Force}`及CLI
`--chrome-static-frame-mode`，默认`auto`。分类器只接受不超过4 MiB的本机UTF-8静态HTML，
并拒绝脚本、链接资源、图片/音视频/Canvas/嵌入式文档、交互控件、CSS动画/过渡/外链
资源、SVG声明动画/外部引用与内联事件等；不能证明的页面继续逐帧捕获。`force`只作调用者显式断言。

启用时只启动1个捕获页面，第一张PNG复用于余下缺失帧，检查点与重叠编码仍看到每个
帧索引的完整PNG；worker、浏览器进程、实际PNG传输、复用帧数和稳定原因进入回执与完成
进度detail。静态`auto`/`force`写入独立检查点哈希，`off`及未启用的`auto`保持RC17
逐帧键，既防止复用/逐帧混用，也避免动态页面升级后无故全量重捕。

固定Windows、Chrome 159、FFmpeg 9.1、64×36/30fps/90帧、2请求worker、Screenshot和
ultrafast的开发debug受控对照，预热后做5组交替顺序配对：

| 指标 | off | auto | 变化 |
|---|---:|---:|---:|
| 外部墙钟中位 | 3,000.5 ms | **1,651 ms** | **降低44.98% / 1.817×** |
| 捕获累计回执中位 | 3,438 ms | **498 ms** | 降低85.51% / 6.904× |
| 实际捕获页面 | 2 | **1** | 复用89帧 |
| 采样峰值进程树RSS中位 | 665 MiB | **604 MiB** | 降低9.17% |

10份成片全部5,388字节且SHA-256同为`855c0c8b…91c`，`force`冒烟也相同。
`chrome-backend-seek.html`真实动态夹具在`auto`下报告`script_element_present`、复用0帧，
两个worker仍逐帧捕获且单/双worker输出相同。原始数据见
[静态帧复用报告](results/chrome-static-frame-reuse.md)。

Chrome库单元15/15与真实Chrome集成4/4通过（持久页、静态复用、动态并行、重叠编码）。
该收益限于可保守分类的静态视频；
任意脚本动画的帧依赖跳过仍未实现，且本轮为同debug二进制归因、无HyperFrames对照或
模型调用，因此四项分数保持97/85/85/99，等权91.5%，报告约**92%**。下一阶段继续任意
页面的像素级依赖清单、持久化遥测/VRAM与真实项目稳定窗口，ETA仍滚动4–8周。

## 上一阶段：结构化运行时与WebGL回退诊断

Rust Web Runtime的`render-web-preview`、`render-web`、MCP回执和完成进度新增
`adapter_diagnostics`。原有`diagnostics`字符串数组不变；新对象包含稳定代码、类别、
严重度、是否要求浏览器回退、256条事件上限、完整counts与WebGL适配器路径计数。
`evaluated=false`明确表示artifact缓存命中而未初始化页面，避免把未求值误读成无兼容差距。

新增`fixtures/web/runtime-diagnostics.html`同时包含远程脚本跳过和真实GLSL绘制。默认
预览记录`remote_classic_script_skipped=1`、WebGL绘制1次、CPU回退1次且原因
`gpu_path_opt_in_disabled=1`；设置`RW_GPU_FRAGMENTS=1`后记录GPU路径1次、CPU回退0次、
未归类0次。两条路径均输出519字节PNG，SHA-256同为`abdc5950…9f571`。这是路径计数与
视觉一致性证据，debug冷启动耗时不计作性能收益。

双worker、3帧视频对两个页面共同产生的远程脚本警告去重，保留1条发现；WebGL计数按
实际绘制累加为2次CPU参考回退、0次未归类。成片2,183字节，SHA-256为
`c24edcc0…c39b5`。Web库单元测试56/56、headless回归83/83、CLI集成15/15、MCP协议
3/3与受影响crate全目标严格Clippy均通过。原始回执见
[结构化适配器诊断报告](results/runtime-adapter-diagnostics.md)。

本轮关闭结构化适配器回退诊断开放项，但持久化遥测sink、VRAM读数、通用编码器故障恢复
和像素级捕获依赖图仍未完成；Chrome后端保持既有字符串诊断。没有新模型调用、受控墙钟
或token实验，四维保持97/85/85/99，等权91.5%，报告约**92%**。下一阶段继续帧依赖捕获、
长期多版本和真实外部项目稳定窗口，ETA保持4–8周滚动。

## 上一阶段：RC17公开热修复与安装包并发回归

`v0.1.0-rc.17`标签指向`4211a31`。Release run `53295362386`的attempt 1中Linux与
Windows完整测试、构建和归档成功；macOS hosted runner未分配且没有任何执行步骤，
被GitHub标为`cancelled`，publish因缺少artifact跳过。未移动标签或新建RC；标准
`rerun-failed-jobs`的attempt 2保留成功产物，只重跑macOS与publish，并在12:41:41 UTC
公开发布。三份公开归档重新下载后全部与`SHA256SUMS`一致。

公开Windows `rweave.exe`为37,175,808字节，SHA-256为`105bb24d…63565`。用64×36纯色
静态页、8帧、`--chunk-frames 2 --encode-workers 2`复测跨版本CI暴露的同键竞态：4个
分段具有同一内容键，公开包只创建1个编码段、复用0段，两个捕获worker正常启动，1,887 ms
退出码0并产出4,039字节MP4，SHA-256为`77e10ff4…c0e65`。原始回执与资产哈希见
[RC17发布报告](results/release-v0.1.0-rc.17.md)。

CI run `53299054876`在提交`5f77a15`上把公开安装包恢复矩阵扩展到三个平台，作业全部
成功。每个平台都安装真实Chrome运行同一64×36、180帧、15帧分段、2编码worker任务：

- Linux x86_64：RC16取消后留下26个校验PNG；RC17命中26、补154帧；完全缓存命中180帧、
  复用12段并启动0个浏览器，三种运行成片SHA-256均为`8e50ace5…32e9`。
- Windows x86_64：旧包留下28个PNG；RC17命中28、补152帧；完全缓存命中180帧、复用12段
  并启动0个浏览器，三种运行成片SHA-256均为`52a0528c…ae3e7`。
- macOS aarch64：旧包留下26个PNG；RC17命中26、补154帧；完全缓存命中180帧、复用12段
  并启动0个浏览器，三种运行成片SHA-256均为`297522b9…5065`。

每平台旧包退出码1且无半成品，五项恢复检查全部为`true`；中断续跑、完全缓存和独立
空缓存基线逐字节相同。原始回执见[Linux](results/release-upgrade-rc16-to-rc17-linux.json)、
[Windows](results/release-upgrade-rc16-to-rc17-windows.json)与
[macOS](results/release-upgrade-rc16-to-rc17-macos.json)。

RC17让同键分段规划去重进入公开安装包，修复RC16的Windows `Access denied`及跨平台
恢复竞态；升级验证也从Windows单平台扩展到Linux、Windows和macOS的相邻版本方向。
本轮无模型调用、新墙钟或token实验，四维保持97/85/85/99，等权91.5%，报告约**92%**。
下一阶段扩展连续多版本、降级拒绝边界与长期稳定窗口，ETA仍为4–8周滚动。

## 上一阶段：连续三版本升级与旧缓存损坏修复

公开RC14→RC15→RC16链验证通过：RC14取消后留下18个PNG；RC15读取旧缓存并新增到39帧
后再次取消；人为破坏其中一个PNG后，RC16校验命中其余38帧、修复1帧、重捕142帧并创建
12段。完全缓存运行命中180帧、复用12段并启动0浏览器，成片与全新基线逐字节相同。
原始证据见[连续版本链JSON](results/release-upgrade-chain-rc14-to-rc16.json)。

覆盖范围仍仅Windows升级方向，不含Linux/macOS升级或降级；本轮无模型调用、新墙钟或
token实验，分数保持97/85/85/99，等权91.5%，报告约**92%**。下一阶段扩展跨平台/故障
矩阵并继续帧依赖捕获和项目稳定窗口，ETA仍为4–8周滚动。

## 上一阶段：RC15到RC16跨版本升级恢复

使用公开RC15/RC16 Windows二进制验证升级兼容。RC15在进度26帧时取消，退出码1、没有
MP4，最终留下28个校验PNG；RC16读取同一缓存后命中28帧、只补152帧并创建12个分段。
再次运行命中180帧、启动0个浏览器、复用全部12段；全新RC16基线另行生成。四份成片
逐字节一致，SHA-256为`52a0528c…ae3e7`。原始回执见
[升级恢复报告](results/release-upgrade-compatibility.md)。

这证明新版本可以识别、校验和复用上一公开版本的PNG/编码段状态，无需清缓存。边界只
覆盖Windows的RC15→RC16、无降级/Linux/macOS/长期多版本声明。本轮无模型调用、新墙钟
或token实验，分数保持97/85/85/99，等权91.5%，报告约**92%**。下一阶段扩展跨平台
连续版本/损坏降级矩阵并继续帧依赖捕获与项目稳定窗口，ETA仍为4–8周滚动。

## 上一阶段：RC16公开发布与安装包验收

`v0.1.0-rc.16`标签指向`9e8b0a4`。Release run `53289430878`的attempt 1中Linux与
Windows完整测试、构建和归档成功；macOS hosted runner多次分配失败被标为cancelled，
publish因缺少artifact跳过并出现GitHub内部服务器错误。未移动标签或新建RC；使用标准
`rerun-failed-jobs`触发attempt 2，只重跑macOS与publish。macOS release tests三分钟内
通过，冷LTO构建及打包在11:42:35 UTC成功，publish随后成功，最终run结论`success`。

三份公开归档重新下载后与合并`SHA256SUMS`一致：Linux 29,113,481字节、macOS arm64
25,816,098字节、Windows x86_64 29,440,484字节。公开Windows `rweave.exe` SHA-256为
`0dea7009…68136`，它实际完成：

- Chrome探针1,093ms通过，识别Chrome for Testing 159与RTX 4060 ANGLE/D3D11，编码依赖就绪；
- 固定容器阴影oracle整帧PSNR 28.771293dB、MAE 0.896135，两个主体/阴影样本与Chrome一致；
- 1 MiB高水位运行记录捕获与编码downshift各1，最小并发各1，334样本；输出哈希与开发
  基线相同；
- 64 MiB硬上限在533,278,720 B时终止，退出码1、无输出、进度failed。

RC16让容器filter修补、RSS观测/硬上限与两侧运行中降载进入公开安装包。本轮无新模型
调用、墙钟或token实验，四维保持97/85/85/99，等权91.5%，报告约**92%**。完整资产哈希
与公开回执见[RC16发布报告](results/release-v0.1.0-rc.16.md)。

## 上一阶段：RSS驱动的捕获与编码并发调整

显式`--rss-high-water-mb N`把25 ms进程树样本接入正在运行的捕获与分段编码调度：超过
高水位将两侧allowance都从2降为1，低于高水位80%后恢复。两边使用共享队列，队列耗尽
分别通过`capture_exhausted`/`encode_exhausted`唤醒等待者。探针发现并修复了“一个
worker做完、另一个永久等待”的收敛死锁。

强制1 MiB高水位的64×36/180帧真实运行把捕获与编码allowance都从2降到1，回执记录两类
downshift各1、minimum各1、330次样本并正常完成；成片与基线逐字节相同，SHA-256均为
`52a0528c…ae3e7`。debug外部墙钟由7.07秒增至11.94秒，是两侧各只留一个worker的预期
代价，不宣称吞吐收益。人工阈值下常驻RSS未跌破80%，真实未恢复；单元测试验证799/1000
恢复而800/1000保持滞回。回执见[自适应并发报告](results/chrome-adaptive-rss.md)。

Chrome库**14/14**、CLI单元**2/2**与两包全目标严格Clippy通过。暂停线程不会立即归还
内存，真实工作负载阈值仍需校准。能力覆盖从95升至97，其余85/85/99，等权91.5%，
报告约**92%**。本轮无模型调用或吞吐/token新声明；下一阶段继续帧依赖捕获跳过与升级
稳定窗口，可推广仍预计4–8周滚动。

## 上一阶段：产品内进程树RSS观测

Chrome视频执行新增25 ms进程树采样线程，使用sysinfo仅刷新进程关系与memory，不收集
CPU、磁盘、环境变量或线程。成功回执记录`peak_process_tree_rss_bytes`、向上取整MiB、
达到峰值时的进程数`peak_process_tree_process_count`与`memory_samples`；采样启动失败为
`null/0`。回执覆盖Rust主进程、Chrome页面/GPU/utility和FFmpeg子进程，是实际观测而非
静态估算、预留或VRAM读取。

真实release二进制在32×24、180帧自动规划任务中记录峰值718,737,408 B、15个进程、
175次样本；外部psutil记录718,700,544 B、15个进程、132次样本，差36,864 B（约0.005%）。
该任务实际启用重叠编码，编码worker忙碌104 ms。原始哈希与回执见
[RSS观测交叉验证](results/chrome-rss-sampler.json)。

显式`--max-rss-mb N`把观测用于协作保护：超限写取消标记，现有捕获/编码检查点停止，
公共入口返回带上限和观测值的`MemoryLimitExceeded`，删除已形成输出并写`failed`进度。
64 MiB上限在640×360/180帧任务中于509,698,048 B触发，退出码1且无输出；2048 MiB上限
在64×36/180帧任务成功发布，峰值732,405,760 B / 15进程 / 203样本。

Chrome库**11/11**、CLI单元**2/2**和两包全目标严格Clippy通过。本阶段只增加可观测性，
尚未用样本动态降低worker后再恢复，也未读取显存；25 ms采样可能漏掉更短峰值，协作
上限不替代操作系统硬限制。能力覆盖从94升至95、工程化从98升至99，其余85/85，等权
91.0%，报告约**91%**。本轮无模型调用、新墙钟
或token收益声明。下一阶段以真实峰值驱动运行中规划，并继续帧依赖捕获跳过；可推广
预计仍为4–8周滚动。

## 上一阶段：CSS容器阴影与Vello region修补

`renderweave-web`开启本地固定`anyrender_vello_cpu 0.19.0`的单节点filter路径，并修补
适配器重复施加anyrender filter region clip的问题。固定Chrome oracle夹具上，直接启用
上游feature虽把阴影带MAE从10.8227降至0.6084，却把贴纸主体MAE从1.5057恶化到4.0070并
降低整帧PSNR，因此拒绝该状态。移除冗余clip后，主体MAE恢复且保持1.5057，整帧PSNR从
23.8417升至28.7713dB，整帧MAE从3.4405降至0.8961；Chrome与Rust在主体、原贴纸和阴影
三个样本RGB完全一致。

修补后的crate固定于`vendor/anyrender_vello_cpu`并进入双许可证与修改说明。适配器只执行
恰好一个节点的filter graph；多节点链整条回退，避免只应用第一节点造成部分效果。
WebRuntime headless **83/83**与全目标严格Clippy通过，新夹具回归同时防止阴影消失和
源内容上半部被裁剪。候选指标绑定本轮开发二进制，公开RC15基线哈希与全部区段见
[容器阴影报告](results/css-container-drop-shadow.md)。

随后从固定上游重新物化官方Play Mode完整项目，由HyperFrames 0.10.81生成七个准确
时间参考。修补后在三个贴纸阶段分别提升0.37/0.31/0.31dB，另一次贴纸阶段提升0.04dB；
三个无增益时刻保持历史值，最低PSNR由28.31升至28.35dB。原始依赖与结果见
[官方七时间JSON](results/play-mode-container-shadow-hyperframes.json)。

输出质量从84升至85，其余为94/85/98，等权90.5%，报告仍约**90%**。官方完整项目已重验，
旧Play Mode报告中的拒绝结论作为历史保留；开发分支尚未进入公开RC15包。
本轮无模型调用或新墙钟/token实验。下一阶段继续官方项目重验、帧依赖捕获跳过及运行中
资源重规划，初步可推广预计仍为4–8周滚动。

## 上一阶段：RC15公开发布与安装包验收

`v0.1.0-rc.15`的Release run `53280197818`以`success`结束，三平台均通过完整workspace
测试、release构建和打包，总历时20分32秒，Publish job用时23秒。标签指向`4c9d8c7`。
三份公开归档重新下载后与合并`SHA256SUMS`一致：Linux 29,103,311字节、macOS arm64
25,805,465字节、Windows x86_64 29,426,239字节；合并清单SHA-256为`7991e257…a410d6`。

公开Windows ZIP中的`rweave.exe` SHA-256为`80a89809…7cd0e7`。它实际运行：

- `doctor --probe-chrome`：1,107 ms通过，识别Chrome for Testing 159与ANGLE/D3D11
  RTX 4060，FFmpeg/libx264/AAC就绪；
- 180帧自动规划探针：有效预算2048 MiB时选择并实际执行重叠，估算峰值1100 MiB，编码
  worker忙碌107 ms，成片SHA-256与开发探针相同；
- 过滤SVG颗粒预览：64×64 PNG在123 ms内完成，蓝通道有17个取值、范围224–240、空间
  标准差3.289637，证明公开包没有退回平色背景。

RC15首次把分段重叠、资源感知自动规划和程序化SVG颗粒一起送入用户可下载的三平台包。
本轮没有新模型调用、token或受控墙钟实验，四维保持94/84/85/98，综合90.25%，报告约
**90%**。完整资产哈希与公开包回执见[RC15发布报告](results/release-v0.1.0-rc.15.md)。

## 上一阶段：资源感知的自动重叠编码

`evidence-auto`在原有捕获/编码worker规划上新增保守重叠选择：至少180帧、`chunk_frames`
形成至少两个有意义分段，且启动时实时可用内存与调用者预算的较小值至少1536 MiB。
规则直接引用1080p/180帧实测重叠峰值1,069 MiB并留出467 MiB余量，估算回执为1100 MiB；
小于门槛或更短任务保持串行。显式`--overlap-encode`仍是人工覆盖，`manual`默认不变。

真实CLI在32×24、180帧、15帧分段任务上故意只要求1捕获/1编码worker：实时可用约
6.7 GiB时，2048 MiB预算自动选2/2并实际重叠，1535 MiB预算保持2/2串行。两份成片均为
14,567字节且SHA-256完全相同；回执分别记录选择、实际发生、原因、估算峰值与编码忙碌
时间。Chrome库10项和CLI 2项通过，覆盖1536/1535 MiB、179/180帧、单段和无分段边界。

本轮只改善既有实测优化的可发现性与资源取舍，没有新模型调用、token或墙钟收益实验，
四维保持94/84/85/98，综合90.25%，报告约**90%**。下一阶段继续处理容器级drop-shadow、
帧依赖捕获跳过及运行中资源重规划，滚动ETA仍为4–8周。原始证据见
[自动重叠规划报告](results/chrome-auto-overlap-plan.md)。

## 上一阶段：Warm Grain程序化噪声恢复

Blitz的CSS SVG背景现在先识别带filter且声明具体固有宽高的SVG树，用同版本
`resvg 0.50`完成SVG filter栅格化，再交给已有raster背景平铺、定位、缩放和采样路径。
栅格位图以SVG树的弱引用身份缓存，最多32项；单图限制4096×4096且不超过4,194,304像素，
超出或缺少具体固有尺寸时保留原矢量路径，不把它写成任意SVG filter等价。

官方Warm Grain的顶部颗粒不再退化为平色：时间0.8秒背景带蓝通道空间标准差从**0**变为
**0.487041**，Chrome参考为**0.490459**，八个256px横向分块都出现噪声。七个准确时间的
整帧PSNR为**35.4235/35.2990/36.4707/36.8696/36.0298/36.0482/34.0590dB**，最低值
高于旧记录33.5815dB；旧记录来自较早二进制，不把全部差异单独归因于filter。噪声幅度、
分布和平铺行为接近参考，但图案与Chrome并非逐像素相关，背景带PSNR仍约53.5dB。

验收脚本新增硬门槛：背景带蓝通道标准差至少0.1且参考也含噪声，平色回归将失败。
WebRuntime headless **82/82**、新增确定性平铺测试、全目标严格Clippy和官方七帧最终
release验收通过；最终二进制SHA-256为`3e9952…9817c7`。本轮无模型调用，不新增性能或
token百分比。输出质量因一个已披露的可见效果恢复从83升至84，其余为94/85/98，等权
90.25%，报告仍约**90%**。下一阶段继续处理容器级drop-shadow、帧依赖捕获跳过、GPU/VRAM
探测与运行中资源重规划，滚动ETA仍为4–8周。详见
[程序化噪声报告](results/hyperframes-warm-grain-turbulence.md)。

## 上一阶段：Chrome分段捕获与编码重叠

`--overlap-encode`仅在同时配置缓存目录与`--chunk-frames`时生效。捕获线程写出一段的
全部校验PNG后，编码线程立即计算内容键、复用已有段或调用FFmpeg；后续帧继续捕获。
最终仍按原顺序不可变拼接并原子发布。相同内容键由进程内锁串行化，第二个持有者等待后
再次验证并复用，避免两个线程同时编码完全相同的段。

固定1080p、180帧、2捕获worker、15帧分段、2编码worker、CRF18和Screenshot的真实
三轮交替A/B中，外部墙钟为**12,787/20,926/12,706ms对10,508/11,001/10,829ms**，中位
**1.181× / 降低15.32%**。配对3/3更快；基线一轮环境慢点被保留，结论不依赖删除异常值。
重叠期间x264与Chrome并发使捕获墙钟中位由9,742升至10,376ms（+6.51%），但编码尾部
由2,914降至375ms；净收益来自约2.1秒编码工作与捕获重叠。

代价是采样峰值RSS中位由817.172升至1,069.395MiB（+252.224MiB / 30.87%）。因此该
模式默认关闭，不进入低内存默认策略。六份成片均完整解码，配对PSNR为
63.517/64.132/66.581dB；WebGL截图存在轻微GPU非确定性，未声称六个文件逐字节相同。
确定性小夹具、相同内容分段竞争回归与取消恢复探针验证了正确性。

故障注入在`capturing_and_encoding`、已就绪7帧时取消，进程退出码1、终态`cancelled`、
无半成品MP4；同一缓存恢复命中10帧和22段，仅创建8段，解码像素与基线相同。严格Clippy、
Chrome库10项、CLI 2项及真实Chrome/FFmpeg重叠回归通过。性能与token维度因该新增受控
墙钟收益从84升至85，其余为94/83/98，等权90.0%，报告仍约**90%**。本轮无模型调用，
不新增token百分比。下一阶段继续处理帧依赖级捕获跳过、GPU/VRAM探测和运行中重规划，
滚动ETA仍为4–8周。完整数据与边界见[重叠编码报告](results/chrome-overlap-encode.md)。

## 上一阶段：RC14公开发布与安装包复验

`v0.1.0-rc.14` 的Release run `53272814270` 以`success`结束，历时21分48秒，publish用时
26秒。Linux、macOS、Windows归档在08:54:47–08:54:48 UTC公开，合并`SHA256SUMS`随后
可下载。三份公开归档重新下载后与清单逐项一致；Windows ZIP为29,394,613字节，Linux与
macOS归档分别为29,080,238与25,778,603字节，完整哈希见
[RC14发布报告](results/release-v0.1.0-rc.14.md)。

公开Windows ZIP解压后的`rweave.exe` SHA-256为`02992f29…e11951`。它实际运行
`doctor --probe-chrome`，1,046 ms完成异步seek、像素和WebGL2探针，识别Chrome for
Testing 159与ANGLE/D3D11 RTX 4060，报告`software=false`；FFmpeg 9.1、libx264和AAC
就绪。同一解压包运行`render-html`渲染自带`poster.html`，162 ms产出2,501字节的
160×100、10帧H.264 MP4，FFprobe完整解码为10帧。

该阶段关闭RC14“标签已有、三平台安装包尚未公开”的交付缺口，没有新增渲染能力、
受控性能或模型token实验，四项分数保持94/83/84/98，综合仍约90%；滚动ETA仍为4–8周。

## 上一阶段：启动时内存探测与共享后台页修复

`plan_chrome_workers_live`在`evidence-auto`启动时读取一次可用RAM；Linux使用
`system+cgroup`，其余平台使用操作系统快照。有效预算只能小于或等于调用者预算，手动
策略和原有纯规划API保持不变。CLI回执新增`requested_memory_budget_mb`、
`effective_memory_budget_mb`、`available_memory_bytes`和`memory_source`。Windows真机
声明1,048,576 MiB、探测6,500,429,824 B，实际按6,199 MiB选择(2,2)个捕获/编码worker；
纯规划回归验证600 MiB快照会把捕获并发降为1，300 MiB则降为(1,1)。

首次共享浏览器实测还发现一个稳定性缺陷：后台页面不接收动画帧，旧代码无条件等待
双重`requestAnimationFrame`，导致一个页面完成15个奇数帧后，另一个在首帧等待
`Runtime.evaluate`直到180秒超时。现仅在页面可见时等待两帧，后台目标由截图刷新。
修复后的640×360/30帧共享Screenshot在2,128ms内完成，只启动1个Chrome、2个捕获页面
和2个编码worker，输出8,166 B H.264；显式隔离浏览器输出SHA-256相同，均为
`32dadd4f91e4449edfbfe74e3e1af01a4f0cbb1be2afaa90f485ec59c41fd6f3`。

库13项、CLI 17项和需要本机Chrome/FFmpeg的2项集成测试通过。该轮没有受控吞吐提升或模型调用，且只取得Windows真实快照，
因此不改变能力/质量/性能/工程四项分数。Linux cgroup、macOS、VRAM和运行中重新规划
仍未验证或实现；整体滚动估计仍为4–8周。原始数据与边界见
[实时内存与共享页修复](results/chrome-live-memory.md)。

跨平台验证随后发现安装器错误地要求Unix归档也包含`VERSION`。官方Linux ZIP实际不含
该文件；现改为存在时比对，并一律运行暂存浏览器的`--version`核对完整版本，成功后才
原子发布。Chrome runtime流水线也改为直接使用产品安装器，并增加共享两页面30帧、隔离
浏览器30帧及3帧`evidence-auto`三条真实渲染；Apple Silicon不再依赖只支持x64的第三方
Chrome/FFmpeg动作。最终run `53271755593`在Ubuntu、macOS arm64、Windows全部成功，
三份机器可读证据归档也已上传。该修复补齐既有安装能力的真实跨平台证明，没有新增
吞吐或模型调用，四项分数保持94/83/84/98。详见
[跨平台安装与成片CI](results/chrome-cross-platform-install-video-ci.md)。

### 上一子阶段：Chrome 运行时三平台 CI 与软件回退

代码提交`1a1ba76`的 CI run [`53264711916`](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53264711916)全部**8/8**成功。Ubuntu、Windows、macOS矩阵分别安装Chromium 162.0.8255.0，构建release CLI，运行`doctor --probe-chrome`，并用Chrome后端从同一夹具捕获32×24 PNG；探针耗时分别为725、2,538与7,723ms。Linux识别ANGLE/Vulkan SwiftShader且`software=true`，Windows识别ANGLE D3D11 Microsoft Basic Render Driver（WARP）且`software=true`，macOS识别ANGLE Metal Apple Paravirtual device且`software=false`。三平台均`passed=true`、WebGL2可用、首像素`[34,197,94,255]`；三个134字节PNG的SHA-256同为`dd5426c31c4f8437d1196ee14af8d4bc86361fb809fe2bb1bc00c640e28c53ab`。

本阶段修复了受限容器的Chromium沙箱启动、Linux无硬件GL时的SwiftShader回退，以及Windows把Microsoft Basic Render Driver误报为硬件的诊断错误。`--chrome-disable-sandbox`只供受信任CI/容器显式使用；普通桌面保持沙箱。GitHub runner的探针耗时受冷启动和负载影响，不是速度基准，也没有模型调用或token收益声明。矩阵使用完整Chromium并实际走`screenshot`，所以不宣称beginFrame已在Linux/macOS通过，也不把虚拟/软件适配器写成物理GPU加速。

能力覆盖因新增三平台真实运行与无GPU回退从93升至94，工程化成熟度因运行时矩阵和软件适配器回归断言从97升至98；输出质量83、性能与token仍84，等权89.75%，报告约**90%**。下一阶段是固定版本浏览器安装、三平台真实项目长任务、资源/故障注入和实时预算探测；跨平台项目矩阵预计1–2周，整体受支持范围仍滚动估计4–8周。原始回执与完整边界见[三平台CI报告](results/chrome-runtime-ci-matrix.md)。

### 上一子阶段：内容寻址分段编码与局部失效

`--chunk-frames`已接入Chrome后端，`--encode-workers N`用动态索引队列并发编码缺失段。每段H.264文件按段内PNG实际摘要、尺寸/fps、FFmpeg指纹、preset和CRF生成SHA-256键，带独立摘要sidecar；缺失或损坏段才重编码。未变段以`-c:v copy`无损拼接，配置音频时只在最终mux编码AAC。当前运行使用的段始终保留，其余段使用PNG淘汰后的剩余预算，并对最近5分钟的段设置保护窗口。

真实160×90/12帧探针以2个编码worker运行：初始项目捕获12帧并创建3段；修改外部脚本使后半段变色后，新项目检查点键迫使12帧重新捕获，但首段像素未变，结果复用1段、仅创建2段。v2再次运行命中12个PNG、复用3段、创建0段、启动0个浏览器，成片与上轮逐字节相同。v1/v2成片均完整解码，缓存最终含5个唯一段和5份摘要。该小夹具只证明并发正确性，不宣称吞吐提升。

1080p/90帧/6段三轮矩阵补充了性能证据：编码阶段1→2 worker由2,967降至2,040ms（1.45×），端到端7.042→6.182秒（1.14×），RSS几乎不变；4 worker编码1,880ms、端到端5.984秒，但RSS 821对668MiB且仅比2 worker端到端快3.2%。三次成片字节完全相同。当前场景推荐2编码worker，性能与token维度从82升至83，仍无新增模型token实验；等权86.0%，报告约86%。详见[分段缓存报告](results/chrome-segment-cache.md)与[并发矩阵](results/chrome-segment-encode-workers-1080.json)。

项目完整6秒/180帧持续负载对照进一步验证收益未消失：双方2 worker、CRF18，三轮中位为RenderWeave **7.922秒对15.006秒**，即1.89× / 降低47.21%；采样RSS **881对1,588MiB**，成片小22.05%，解码PSNR 44.759dB。相比30帧3.2×，优势随任务变长回落，但仍同时降低墙钟、内存和体积。性能与token维度由83升至84，仍无模型调用；等权86.25%，报告约86%。详见[6秒持续负载报告](results/chrome-large-video-benchmark.md)。

新增显式`--worker-policy evidence-auto --memory-budget-mb N`：短于24帧只选1捕获worker；长任务且预算≥768MiB选2，否则1；至少2段且预算≥512MiB选2编码worker；自动永不选4。真实2048/512MiB回执分别选择(2,2)与(1,2)，并输出估算RSS和理由。默认manual不变。探针同时修复相对缓存目录在FFmpeg concat清单中被重复解析的问题。能力覆盖88、工程化92，等权86.75%，报告约87%；仍是调用者预算约束的静态证据规划，不读取实时GPU/可用内存。详见[自动规划报告](results/chrome-worker-plan.md)。

`doctor --probe-chrome`新增可选实机探针：启动浏览器、等待内置页面`hf-seek`异步工作、捕获并核对像素；headless-shell158在861ms内以begin_frame成功，像素`[34,197,94,255]`。未指定时保持无副作用版本探测。范围明确只是一条离屏捕获链，不冒充完整GPU/PBR验证。能力覆盖升至89，工程化成熟度升至93，等权87.25%，仍报告约87%。详见[Chrome实机探针](results/chrome-runtime-probe.md)。

新增独立运维命令`rweave cache-prune --cache-dir DIR --max-bytes N`，复用租约与两阶段驱逐清理非活动PNG键和旧编码段，输出键数/字节/剩余占用JSON。真实`max_bytes=0`探针清理2个PNG键16,949B与5个段9,776B，剩余0。能力覆盖升至90，工程化成熟度升至94，等权87.75%，报告约88%。详见[缓存维护报告](results/chrome-cache-prune.md)。

`doctor --probe-chrome`进一步读取WebGL2真实适配器：本机返回Google Inc. (NVIDIA)与RTX 4060 Laptop GPU的ANGLE/D3D11 renderer，`software=false`，完整探针1.227秒通过。范围仍限定为上下文/适配器识别与单色捕获，不冒充PBR质量。能力覆盖升至91、工程化成熟度升至95，等权88.25%，仍报告约88%。

下一候选的Windows本地安装预检完成：归档包含Chrome后端指南与示例，解压二进制哈希与manifest一致；直接运行doctor在640ms识别RTX4060并捕获成功，归档内示例60帧通过自动规划与FFmpeg解码。该包标记`v0.1.0-rc.13-local`，未推标签/公开发布，Linux/macOS仍需CI。能力覆盖92、工程化96，等权88.75%，报告约89%。详见[RC13安装预检](results/rc13-install-preflight.md)。

随后已正式发布**`v0.1.0-rc.13`**：三平台package与publish全部成功，公开下载重新校验一致；公开Windows二进制519ms通过doctor探针并识别RTX4060。Chrome后端及指南/示例首次进入可下载安装包，但Chrome二进制仍需调用者提供。能力覆盖升至93、工程化成熟度97，等权89.25%，仍报告约89%。详见[RC13正式发布报告](results/release-v0.1.0-rc.13.md)。

`doctor`新增`content_addressed_encoded_segments=true`，并继续区分`segmented_checkpoint_cache=false`：当前局部失效发生在编码段层，项目树变化仍会重捕全部PNG；按帧依赖跳过未变化捕获仍是下一阶段。本轮不以小夹具时间差宣称大视频加速或token收益。

能力覆盖从86升至87，工程化成熟度从90升至91；输出质量83、性能与token仍82，等权85.75%，报告约86%。下一阶段是帧依赖级检查点跳过、并发段编码、后台缓存维护、资源感知自动校准、浏览器固定安装和Linux/macOS压力矩阵。ETA保持4–8周。原始数据见[分段缓存报告](results/chrome-segment-cache.md)。

## 上一阶段：跨进程检查点租约与预算淘汰

每个Chrome检查点键目录新增操作系统独占文件锁`.lease.lock`。租约保护读取、捕获、修复与淘汰，等待者每50ms重试并检查取消标记；锁由内核持有，进程退出或崩溃时自动关闭句柄释放。帧齐全且淘汰完成后立即解锁，第二进程可与首个进程的FFmpeg并行编码不可变检查点。

Windows淘汰采用两阶段协议：持锁写`.evicting`，释放句柄后原子重命名为隔离目录再删除；新等待者遇驱逐标记短暂退避，避免进入半删除目录。`--cache-max-bytes`默认32GiB，`0`禁用；按最旧键删除非活动缓存，当前键及被其他进程锁定的键不会删除。

真实1080p/60帧同键探针中，首个进程外部墙钟4.206秒并捕获60帧；第二个进程观察到`waiting_for_checkpoint_lock`，随后在2.776秒内复用60帧、启动0个浏览器并直接编码，成片逐字节一致。旧Screenshot键为6,330,850 B；以当前beginFrame键大小为预算重跑后，驱逐1键/6,330,850 B，保留当前键30,011,213 B，仍命中60帧、启动0个浏览器且输出一致。原始数据见[跨进程租约与淘汰](results/chrome-cache-coordination.md)。

能力覆盖因多实例共享缓存和自动容量控制从85升至86，工程化成熟度因操作系统租约、等待可取消、Windows安全驱逐和真实竞争证据从89升至90；输出质量83、性能与token仍82，无新增模型token实验。等权85.25%，仍报告约85%。下一阶段是分段清单与局部重编码、资源感知自动校准、缓存后台维护、浏览器固定安装和Linux/macOS压力矩阵。ETA保持4–8周。

## 上一阶段：单浏览器多页面池与捕获协议隔离

浏览器进程与页面连接已解耦。共享模式只启动一个Chrome，为每个worker创建一个page target和独立浏览器WebSocket/session；页面可并行截图，进程树只有一份浏览器/GPU资源。单worker与隔离模式仍由渲染器拥有Chrome，共享模式由主线程持有进程，所有页面退出、失败或取消后统一终止。CLI回执新增`browser_processes_launched`与`shared_browser_pool`，可验证请求是否真的共享。

真实Chrome实验发现beginFrame是浏览器级合成时钟，多session同时驱动会丢失截图数据。因此默认`auto`遇到beginFrame自动回退独立浏览器；共享池只用于`Page.captureScreenshot`，新增`--chrome-capture-mode auto|begin-frame|screenshot`显式选择，`--chrome-separate-browsers`可强制隔离。不会为节省内存把beginFrame静默换成截图。

最终三轮1080p/30帧结果：1 worker beginFrame为3.127秒、477MiB；2 worker自动隔离为2.680秒、661MiB；4 worker为2.785秒、1,340MiB，比2 worker慢3.92%且内存翻倍。Screenshot下2页面共享一个Chrome为3.136秒、475MiB；独立双浏览器截图3.223秒、650MiB，共享快2.78%、RSS低26.86%。共享截图牺牲相对最快beginFrame约17.02%速度，换来接近单worker的内存，是明确的资源优先选项。

并发故障注入覆盖共享页面池：4页面共享一个Chrome并在Screenshot下取消，最终保留17帧、一个浏览器；恢复命中16帧、重捕44帧、修复1帧，墙钟3.777秒；全缓存编码1.253秒、启动0个浏览器且成片逐字节一致。独立beginFrame的4 worker路径也完成同样恢复验证。

`doctor`分别声明`shared_screenshot_worker_pool=true`与`shared_begin_frame_worker_pool=false`，继续报告版本、路径、headless-shell与预期协议，且保持`render_probe_performed=false`。

能力覆盖因共享页面和显式协议从84升至85，工程化成熟度因进程/页面所有权、安全回退与并发恢复从88升至89；输出质量83、性能与token仍82，没有新增模型token实验。等权84.75%，报告约85%。下一阶段是资源感知的协议/并发/隔离自动校准、beginFrame全局多路调度研究、跨进程缓存锁与淘汰、分段缓存、浏览器固定安装和Linux/macOS矩阵。ETA保持4–8周。原始证据见[共享浏览器池报告](results/chrome-shared-browser-pool.md)。

## 上一阶段：有界 Chrome Worker 池与浏览器诊断

`render-web --backend chrome` 现在接受 `--workers N`。主线程先顺序校验缓存；缺失帧按编号交错分配给 N 个长驻 Chrome/页面，worker 只写自己的帧索引，主线程串行接收完成事件并更新进度。任一 worker 失败后停止调度新帧，等待在途帧和全部进程清理；取消优先传播。最终仍由一个 FFmpeg 按0…N-1顺序编码。测试确认1与2 worker的成片逐字节相同，三轮矩阵的PSNR也一致。

1920×1080、30帧、CRF18、三轮交替结果：

| Worker | RenderWeave | 同worker HyperFrames | 相对HF | RW RSS | HF RSS |
|---:|---:|---:|---:|---:|---:|
| 1 | 3,167.161 ms | 7,956.868 ms | 2.51× / 降低60.20% | 478.7 MiB | 614.8 MiB |
| 2 | 2,642.051 ms | 8,539.226 ms | 3.23× / 降低69.06% | 659.3 MiB | 1,120.2 MiB |
| 4 | 2,664.599 ms | 8,530.293 ms | 3.20× / 降低68.76% | 1,354.1 MiB | 2,144.3 MiB |

2 worker相对单worker快1.20× / 降低16.58%，代价是RSS增加37.73%；4 worker比2 worker慢0.85%，RSS却增加105.39%。因此这是当前GPU的收益拐点，CLI默认保持1，不盲目自动并发。3帧冷启动仍为单worker：1.524秒对6.398秒，即4.20× / 降低76.18%。

并发故障注入也通过：4 worker在阈值后最终20帧边界停止，保留20个检查点；恢复启动4个浏览器，命中19帧、重捕41帧、修复1个损坏帧，外部墙钟3.633秒；全缓存墙钟1.253秒、启动0个浏览器、命中60帧，成片与恢复逐字节相同。

`rweave doctor --chrome <path>` 新增浏览器可发现性、版本、路径、是否headless-shell和预期捕获协议，并声明 worker池/beginFrame/进度取消/校验检查点能力。它只执行`--version`，明确报告`render_probe_performed=false`，不把版本探针当作GPU渲染验证。

能力覆盖因有界并发和机器可读浏览器诊断从83升至84，工程化成熟度因错误收敛、并发恢复与实机诊断从87升至88；输出质量83、性能与token仍82，没有新增模型token实验。等权84.25%，仍报告约84%。下一阶段是单浏览器多页面共享、显存/内存预算与自动并发校准、多进程缓存锁、淘汰/分段缓存、浏览器安装和Linux/macOS矩阵。ETA保持4–8周。完整证据见[Worker池与浏览器诊断](results/chrome-worker-pool.md)。

## 上一阶段：Chrome 运行控制、检查点与真实恢复

Chrome 视频后端现接受 `--cache-dir`、`--progress-file` 和 `--cancel-file`。进度合同为 `renderweave.chrome-render-progress.v1`；取消在捕获前和编码每帧读取前协作检查，GPU 中正在完成的一帧允许结束。每帧 PNG 与 SHA-256 sidecar 保存在按内容键隔离的目录，读取时同时验证摘要与 IHDR 尺寸；缺失、损坏或尺寸不符会删除重捕，权限/I/O 错误则以带路径的类型化错误返回。

内容键覆盖OS/架构、分辨率、fps、实际捕获协议、额外浏览器参数、浏览器文件摘要和入口所在本地项目树；输出、缓存、进度与取消文件明确排除，所以运行控制自身写入不会导致键漂移。恢复时先检查已有帧，全部命中就完全不启动Chrome；第一次缺失或损坏时才创建一个浏览器并继续捕获。

真实60帧故障注入中，进度报告13帧后注入取消，最终在第14帧边界停止；1.932秒内退出，未发布MP4，保留14个PNG。故意破坏第0帧后恢复：外部墙钟4.404秒，命中13帧、重捕47帧、修复1帧，键计算169ms、Chrome启动555ms、编码959ms。随后全缓存编码墙钟1.328秒，命中60帧、启动0ms，恢复与全缓存成片SHA-256均为 `5662dacf…b9450` 并通过完整解码。原始数据见[运行控制与恢复报告](results/chrome-run-control.md)。

新键哈希使冷启动短任务比上一提交多约0.16–0.17秒；当时三轮对照仍为3帧 **3.91× / 降低74.41%**、30帧 **2.57× / 降低61.07%**。没有模型调用，不新增token收益；工程化成熟度因运行控制与真实恢复证据从86升至87，其余维度不提高。

仍未实现同一缓存键的并发写锁/租约、自动缓存淘汰、`chunk-frames`、页面/浏览器池、浏览器自动安装和Linux/macOS实机矩阵。未固定远程资源、GPU驱动及其他机器像素不在当前键保证内。受支持范围ETA保持 **4–8周**。

## 上一阶段：可复用 Chrome 执行器与受控 1080p 收益

新增独立 `renderweave-chrome` crate，并把 `--backend chrome` 接入 `render-web-preview` 与 `render-web`。默认 Rust 路径没有切换。Chrome 初始化后复用同一页面，派发 `hf-seek` 并等待页面 `waitUntil` Promise；headless-shell 使用 `Controlled beginFrame` 取得截图，普通 Chrome 使用 `Page.captureScreenshot` 回退。回执记录真实协议、浏览器启动、seek、截图、编码、临时 PNG 总量和诊断。Rust 默认保持 Chromium 沙箱开启。

编码边界新增 PNG 流：浏览器原始 PNG 经过容量为两帧的有界通道进入 FFmpeg `image2pipe`，不需要先在 Rust 解码为 RGBA。Chrome 视频任务则先一次只写一张 PNG 到任务临时目录，关闭浏览器释放 GPU/内存后再启动编码器，成功或失败均清理。这样既保留端到端流式实现，也避免在 GPU 捕获阶段让 x264 使用大量 CPU 并抬高进程树内存。

实际三轮、每轮交换先后顺序，1920×1080/30fps/CRF18/单 worker 的结果如下：

| 任务 | RenderWeave 中位 | HyperFrames 中位 | 墙钟 | 采样RSS | 成片 | 解码PSNR |
|---|---:|---:|---:|---:|---:|---:|
| 3帧 | 1,523.985 ms | 6,398.019 ms | **4.20× / 降低76.18%** | 326.2 对503.4 MiB | 42,779 对47,885 B | 44.914 dB |
| 30帧 | 3,167.161 ms | 7,956.868 ms | **2.51× / 降低60.20%** | 478.7 对614.8 MiB | 245,007 对313,303 B | 45.172 dB |

优化不是一步得到。完整Chrome逐帧截图路径在30帧时中位38.247秒，比HyperFrames慢5.36倍，RSS达到1,119 MiB；PNG直通和两阶段编码都没有修复它。分项回执最终把问题定位到普通截图调用随帧数增长到1.6秒，而seek合计仍只有约0.4秒。补齐Windows ANGLE/D3D11硬件GPU参数并使用beginFrame后才恢复到秒级任务时间；加入运行控制后的最终分项回执与三轮数据见本页最新阶段。失败版本和数据均保留在报告中。

项目样本覆盖从8/9升至 **9/9**，四维更新为83/83/82/86%，等权83.5%，报告约 **84%（82%–87%）**。性能只上调两点：复杂WebGL的墙钟、采样RSS和体积已有受控收益，但仅覆盖一个项目，且本轮没有模型调用或token收益证据。工程化仍因缺少取消、进度、恢复、检查点、页面池和浏览器安装而不提高。

已知边界是：只验证默认raster模式前1秒30帧，未验证可选的path-tracing samples、完整6秒、音频、长视频并发或Linux/macOS；传入worker>1或检查点/进度/取消参数会明确报错。按剩余运营能力和跨平台实机风险，受支持范围的初步可推广估计从6–12周滚动为 **4–8周**。任意Chrome等价仍是开放范围。

## 上一阶段：`path-traced-3d` 诊断与浏览器加速方向

第九个官方项目是完整的 Three.js 0.180.0/three-gpu-pathtracer 场景。最初失败于相对模块入口和 inline module 的基目录，随后依次缺失 `AbortController`、元素 `dataset`、WebGL2 context、`texStorage2D`、GLSL ES 3.00 combined sampler 与现代函数入口。现在补上了绝对模块基目录、上述 Web 接口、ES 3.00 lowering、`modf`/`reflect()`、命名 fragment 输出、VAO 布局重放、浮点纹理上传/不可变存储的可运行支撑，以及 `hf-seek waitUntil` 的 Promise/虚拟定时器收敛。`render-web-preview` 也输出控制台和带操作名的 WebGL 失败诊断；GLSL 失败可用 `RW_GLSL_FAIL_TRACE=1` 定位到 draw 阶段。

派生 192×108 viewport 配合 `RW_GPU_FRAGMENTS=1` 第一次实际绘出圆环、球体、方块、底座和部分阴影，耗时159.452秒；相对原始1920×1080 HyperFrames参考帧缩小后为22.5171 dB，平均绝对RGB差10.242，非背景覆盖40.12%对61.81%。它证明链路不再只是背景或异常退出，同时明确暴露地面/背景、高光、阴影以及复杂 PBR/PMREM 性能仍不达标。原始1920×1080同路径尝试超过6分钟仍无结果，被人工终止；两条耗时分辨率和设置不同，只用于否定当前路径作为大视频后端的竞争力，不报告为受控加速比。

结合新的产品方向，复杂 GPU WebGL 和大视频将增加 Chrome 加速后端：Rust 继续掌握 composition 计划、固定依赖、缓存、调度、取消/恢复、观测、编码和 Agent 编辑，Chrome 作为可复用的执行器负责难以在短期等价复刻的 GPU/WebGL。优化重点是浏览器/页面池、编译与纹理缓存复用、批量 seek、截图背压和冷启动摊销，不把每帧启动 Chrome 作为目标。下一阶段先做 Rust 自有路径、Chrome 后端与 HyperFrames 三臂基准，质量通过且吞吐/恢复有可复现收益后再路由复杂页面。

当时官方覆盖保持 **8/9**，四维仍为82/82/80/86%，等权平均82.5%，报告约 **83%（80%–86%）**。该阶段没有模型调用或受控性能/token收益，不能用新增代码量提分。详细阻断、哈希、阈值和复现命令见[路径追踪诊断](results/hyperframes-path-traced-3d-diagnostic.md)。

## 上一阶段：Play Mode 视频合成与运行时合约

第八个官方项目`play-mode`首轮先后暴露两类平台缺口：background脚本在根脚本初始化前写入`window.__timelines`，以及视频widget附加后内在尺寸变化没有使Blitz替换元素重新布局，`width:100%;height:auto`错误得到150px高度。现在所有composition文档预初始化timeline注册表，custom widget只在内在尺寸改变时损伤布局，同尺寸逐帧更新不重建。

视频进一步修复内容盒双倍边框内缩；为无色彩标记H.264固定BT.709准确转换；把自身及祖先变换尺度传给视频widget，按最终屏幕尺度做Lanczos/三角预过滤，并补偿边框纹理在非1:1合成中的采样相位。2.8s从首轮约4.13升至30.81 dB，5.5s从23.20升至28.31 dB。共享路径抽查使Swiss Grid 4.9s和Kinetic Type 9s各提高约0.03–0.08 dB，未损伤旧视频项目。

标题两层CSS drop-shadow通过现有逐字形阴影路径完整绘制。Vello CPU可选filter路径因边缘退化被关闭并如实披露；`.sticker-stack`容器级阴影仍为效果层欠账。七帧最终为 **33.6748 / 33.7888 / 30.8084 / 28.3095 / 31.7939 / 31.6163 / 36.7569 dB**，最低仍有约4.3 dB余量；PNG不含A-roll音频成片。

本阶段无模型调用或新增受控性能/token收益。官方覆盖从7/9增至 **8/9**，四维更新为82/82/80/86%，等权平均82.5%，报告约 **83%（80%–86%）**。详见[Play Mode验收](results/hyperframes-play-mode-acceptance.md)。回归为库单元54/54、headless76/76、CLI 2/2+15/15、真实GSAP 2/2，严格Clippy通过。

## 上一阶段：Warm Grain 字体与 SVG currentColor

第七个官方项目 `warm-grain` 固定 A-roll/GSAP 后首轮约29.93 dB。两处字体缺口分别是 HyperFrames canonical Outfit 400/700/900 与 Inter 600：前者此前落到系统 sans，后者错误落到700。现嵌入与HyperFrames同源的Outfit三面及固定Inter v21 SemiBold一面，均保留SIL OFL与哈希；intro从27.63升至34.69 dB，62%卡片帧为35.50 dB。

3/4阶段的inline SVG图标此前为黑色。Blitz序列化同时输出已解析fill属性和computed `fill:currentcolor`，后者覆盖前者；现在computed fill/stroke中的currentcolor先解析成节点继承色。Editing Skills帧从27.62升至35.00 dB，并新增1级像素回归。

HyperFrames参考为直通RGBA透明PNG并报告背景`rgb(245,240,224)`；验收先按alpha合成。七帧最终为 **34.6887 / 34.2317 / 35.4964 / 35.4691 / 35.0025 / 35.0340 / 33.5815 dB**，全部超过24 dB。明确保留的差距是程序化SVG `feTurbulence` 颗粒尚未合成；其纯背景带平均差约0.388，不能写成已实现。本阶段无模型调用或新增受控性能/token收益。

官方覆盖从6/9增至 **7/9**，四维更新为81/81/80/85%，等权平均81.75%，报告约 **82%（79%–85%）**。详见[Warm Grain验收](results/hyperframes-warm-grain-acceptance.md)。回归为库单元54/54、headless74/74、CLI 2/2+15/15、真实GSAP 2/2，严格Clippy通过。

## 上一阶段：Vignelli 竖屏验收与兄弟节点 DOM 契约

第六个官方项目 `vignelli` 固定 A-roll 与 GSAP 后第一次运行有完整画面，但62%全屏卡片的4.2s/5.5s只有14.54/11.36 dB。确认最终 transforms、opacity、颜色和布局都正确后，跟踪 GSAP 百分比变换测得它会临时移动目标节点，再以 `nextElementSibling` 为锚点调用 `insertBefore` 恢复位置。DOM桥缺少兄弟属性，使 GSAP 只能把背景 `appendChild` 到末尾，结果背景盖住数字、说明和红色侧栏。

现在DOM桥实现文本与元素两侧的 `previousSibling`、`nextSibling`、`previousElementSibling`、`nextElementSibling`，并新增 headless 回归验证临时移出再插回不改变顺序。同一5.5s帧从11.36升至 **40.37 dB**；七帧最终为 **27.3851 / 37.8822 / 39.3060 / 40.3717 / 32.8859 / 35.9817 / 38.1740 dB**，全部超过24 dB。边界包括0.7s字幕区平均差21.79、视频色彩路径和仅PNG预览，不含A-roll音频成片。

本阶段没有模型调用，不新增速度、内存或token收益；官方覆盖从5/9增至 **6/9**，四维更新为80/80/80/84%，等权平均81.0%，报告约 **81%（78%–84%）**。详见[Vignelli验收](results/hyperframes-vignelli-acceptance.md)。

回归为WebRuntime库单元54/54、headless73/73、CLI二进制单元2/2与集成15/15、真实GSAP 2/2，严格Clippy通过。

## 上一阶段：Swiss Grid 验收与确定性字体族兼容

`swiss-grid` 官方模板固定 9.7MB A-roll、GSAP 3.14.2 并填入 14.72 秒时长后，第一次运行暴露 scoped script 的 `document.getElementById("caption-container")` 未随模板 ID 重命名；该通用问题已修复。旧字体实验只达到 19.0917 dB，但最终绘制 run 证实 Parley 已正确选中系统 Arial Bold，继续改本机字体名称不能解决差异。

读取 HyperFrames 页面 CSSOM 后确认其在编译阶段把 Helvetica、Helvetica Neue 与 Arial 映射到随包提供的 Inter，并注入 `@font-face`；原始 HTML 在普通浏览器中则会落到宿主系统字体。现在 composition 文档会自动注册 HyperFrames 同源的 Inter 400/700/900 WOFF2，作者已有同族声明仍优先，普通 HTML 的系统字体规则不变。三份字体及 SIL OFL 1.1 许可随二进制嵌入，DOM 与 Canvas 共用注册路径；`RW_FONT_DIAGNOSTICS=1` 可输出最终 face、字重、合成和字形数。

准确目标时间的五个阶段为 **25.3002 / 32.6131 / 29.6140 / 33.6487 / 35.1394 dB**，全部高于24 dB；4.9s 的 caption 区平均差从37.42降到2.67。最低点仍是 intro 标题阶段，原因是 300 字重暂由 400 face 承担；视频色彩路径差、完整字重的可变字体和 A-roll 音频成片仍是后续工作。本阶段没有模型调用，不新增受控性能或 token 收益；官方覆盖从4/9增至 **5/9**，四维更新为79/79/80/83%，等权平均80.25%，仍报告约 **80%（77%–83%）**。详见[Swiss Grid 验收](results/hyperframes-swiss-grid-acceptance.md)。

回归为 WebRuntime 库单元54/54、headless72/72、CLI二进制单元2/2与集成15/15、真实GSAP 2/2，严格Clippy通过。Product Promo 4s与Kinetic Type 0.5s重渲染SHA-256和旧验收逐字节相同，证明外部`fonts.css`的作者字体仍优先。

## 上一阶段：HyperFrames 官方 Kinetic Type 迁移

第四个官方项目 `kinetic-type` 固定 9.7MB 稀疏关键帧 A-roll MP4、GSAP、Inter 七组字体和 Playfair Display 三组字体后完成逐帧预览。视频 SHA-256 与原始 URL 摘要一致，六个时间点覆盖视频 reveal/hide、白底红网格排版、彩色 wipe 与 graphics scene 切换。

准确目标时间下相对 HyperFrames 0.10.81 为 **29.4536–48.1298 dB PSNR**；12s 最大通道差仅13但整帧均匀偏亮，13.7s 达到48.13 dB。结构和内容一致，但局部文字抗锯齿/视频色彩路径未达到逐像素等价。验收仅逐帧 PNG，未把 A-roll 音频混入 MP4。详见[Kinetic Type 验收报告](results/hyperframes-kinetic-type-acceptance.md)。

本阶段未改渲染核心、未调用模型，不新增性能或 token 结论；官方覆盖从3/9增至4/9，四项综合估计从约78%更新为约 **79%**，剩余五个官方项目。

## 上一阶段：HyperFrames 官方 Product Promo 迁移

第三个官方项目 `product-promo` 固定 GSAP 与 Inter 400/500/600/800 后直接运行。它暴露并修复两项通用能力：scene 模板根的 `data-width/data-height` 现在落到实际盒尺寸；GSAP 的 `innerText/innerHTML` 不再被 inline-style Proxy 及 vendor-prefix 探测误判为 CSS。根级独立命名 timeline 也按 data-start/duration 转为本地时间。

三个 nested scene、根级 captions、UI/光标/评论气泡/拖拽盖章卡片/outro 均运行。准确目标时间下与 HyperFrames 0.10.81 的七个时间点为 **24.7439–37.3247 dB**；0.5s 仍是最低快速动画中段，稳定末段为37.32 dB。新增 template 尺寸与 GSAP DOM setter 回归。详见[Product Promo 验收报告](results/hyperframes-product-promo-acceptance.md)。

本阶段无模型调用、token 或受控速度新声明；官方覆盖 3/9，四项综合估计从约77%更新为约 **78%**，剩余六个官方项目。

## 上一阶段：HyperFrames 官方决策树迁移

第二个官方项目 `registry/examples/decision-tree` 在固定 GSAP 与 Inter 400/500/600 后直接运行。它覆盖多类 CSS、绝对定位、SVG 描边、GSAP stagger/ease/callback、动态 `selection-border`、`innerHTML` 高亮及逐字更正。

首轮发现全屏 20px 重复径向渐变圆点被上游 500 tile 上限跳过。提高上限的循环 fill 虽恢复画面，但 debug 单帧需要 15.07s；最终改用一次 `anyrender::Pattern` 录制并缓存 20×20 tile，观察到 2.259s，像素哈希不变，非规则 tiling 保留 8,192 次 fill 的有界回退。HyperFrames 同项目四个时间点比较为 **33.07–52.03 dB PSNR**，圆点像素两侧均为 `[229,229,229]`。详见[决策树验收报告](results/hyperframes-decision-tree-acceptance.md)。

新增 570 tile 重复渐变像素回归；完整 headless **72/72**、库单元 **48/48**、CLI 2+15、真实 GSAP 2/2。本阶段没有模型调用、受控吞吐或 token 收益新声明。官方覆盖 2/9，四项综合估计从约 76% 更新为约 **77%**；下一步继续其余七个 registry 示例。

## 上一阶段：HyperFrames NYT 图表迁移验收

固定并运行官方 `registry/examples/nyt-graph`。首次失败定位到安装包虽然编译了 NativeTLS，却没有选择 provider，随后又因 WebPKI 根不适配本机证书链失败；现统一使用 NativeTLS 与操作系统根证书。独立 HTTPS 探针完成 unpkg GSAP 下载、执行和二次进程缓存，两次图像 SHA-256 相同。

官方示例随后暴露缺失的 SVG `getTotalLength()` 与 GSAP `seek` 跳过回调。Rust 几何层现已实现 path 弧长及线、折线、多边形、圆、椭圆和矩形总长度；根与子 composition 以 `seek(t, false)` 驱动，真实 GSAP 回归验证 `onUpdate`。官方 0s/5s/10s 三帧均可生成且不同，百分比标签实际更新。

首轮对照只有 18.1193 dB，定位到 Blitz 的 Stylo 已正确计算作者 CSS，却在为 usvg 序列化 inline SVG 时丢弃了除 `currentColor` 外的计算展示属性；同时该版 Stylo 不解析 `text-anchor`。本项目以 MIT/Apache-2.0 源码 vendoring `blitz-dom 0.3.0-beta.6`，最小修改为序列化 `fill`、`stroke`、字体、透明度和 display 等计算值，并通过自定义属性保留/恢复作者 `text-anchor` 级联。五个 Libre 字体及其 SIL OFL 许可也已固定到项目和测试资产，双方离线渲染同一份本地化项目。

最终第 10 秒达到 **33.8524 dB PSNR、平均绝对通道差 0.2958、0.385% 通道差超过 16 级**，相比修复前 PSNR 提升 15.7331 dB，柱体、背景、网格、字体和居中标签一致；剩余极端文字边缘差异没有被写成逐像素相同。受影响回归为 WebRuntime 库单元 48/48、headless 71/71、CLI 2+15、真实 GSAP 2/2。本阶段没有模型调用和性能收益声明；综合完成度从约 75% 小幅更新为约 **76%**。下一阶段逐个运行其余八个官方 registry 项目，并把外部项目质量、安装、升级和恢复检查接入发行门槛。详见[官方项目验收报告](results/hyperframes-nyt-graph-acceptance.md)。

## 上一阶段：本地 package imports 与缓存失效

模块解析器现支持 `#name` 精确映射、`#prefix/` 最长前缀映射、作用域按具体程度逐级查找并在无匹配时回退到全局映射。inline/本地外部 map、静态 import、字面量 `import()` 与 top-level `await` 共用解析器；被映射模块内的相对依赖按其真实文件位置解析。`renderweave.doctor.v1` 在源码构建中报告 `package_import_maps=true`，不再把 `package_maps` 列为不支持，仍保留远程 mapped graph 边界。公开 RC12 二进制早于本改动，因此其自检报告没有被改写。

审计还发现并修复了一个会返回陈旧成片的缓存问题：Windows 已解析路径带 `\\?\` 前缀，旧摘要逻辑把它按 URL 的 `?` 截断，导致 mapped 模块虽能渲染却不进入 artifact cache 依赖键。现在解析后的本地路径不再经过 URL 拆分；全局精确、作用域精确和前缀目标被修改时摘要必变，恢复后摘要回到原值。

[Chrome oracle](results/package-import-maps.md) 在真实 Chrome 与 Rust 上得到相同模块结果 `global|scoped:global|42`、相同执行顺序和相同 80×40 最终图；9,600 个 RGB 通道最大差为 0。相关回归为 CLI 2 个二进制单元 + 15 个集成测试、脚本边界 11/11、WebRuntime 68/68、WebRuntime 库单元 48/48，三包 all-targets 严格 Clippy 与格式检查通过。本阶段未调用模型，不新增性能、资源或 token 百分比；当时沿用旧路线图指数“约 99%”，现行四项综合口径已在本页顶部纠正。

## 上一阶段：RC12 自检能力公开发布

`rweave doctor` 新增带版本号的 `renderweave.doctor.v1` JSON 合同，同时保留原有 FFmpeg 字段。报告现在包含 RenderWeave 与 `rweave` 的版本、目标 OS/架构、渲染/离线媒体/模块解析能力、输出就绪度和已知不支持边界；新增 `aac_available`，并与 `libx264_available` 一起按 FFmpeg 编码器名称列判断，避免把描述中的编码器名字误判为可用。

`v0.1.0-rc.12` 已由 [Release 工作流 53163103278](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53163103278) 在 attempt 1 成功发布，标签指向 `0393ba3`。Linux、Windows 与 macOS 均通过完整 workspace 测试、release 构建和打包；macOS 等待约 10 分钟获得 runner，随后成功，本轮没有失败作业重跑。三份重新下载的公开归档均通过合并 `SHA256SUMS`。

解压公开 Windows ZIP 后，包内 `rweave.exe` 与真实 FFmpeg 9.1 返回 `renderweave.doctor.v1`，正确报告 FFmpeg、`libx264`、AAC 与已编译能力；指定不存在的 FFmpeg 时仍成功返回 JSON，保留能力与两项不支持边界并把依赖就绪度标为 false。二进制 SHA-256、全部资产大小/哈希、工作流时间与原始正向报告见 [RC12 发布报告](results/release-v0.1.0-rc.12.md)。

缺失 FFmpeg 时，自检仍以成功退出返回完整 JSON，并把依赖就绪度标为 false；本机 FFmpeg 9.1 正向返回 FFmpeg、`libx264` 与 AAC 均可用。CLI 包运行 2 项二进制单元测试与 15 项集成测试，全部通过；`cargo clippy -p renderweave-cli --all-targets -- -D warnings` 通过。全 workspace 的 all-targets 严格 Clippy 仍被既有的 `renderweave-glsl/tests/gpu.rs:1332` 105/100 行测试函数阻断，本阶段没有把它写成全仓通过。

这提升的是安装诊断、能力透明度和机器可读边界，不改变渲染吞吐、模型调用或 token 证据，因此管理完成度保持 **约 99%**。字段语义见 [Doctor v1 报告](results/doctor-capability-contract.md)与[编码文档](encoding.md)；版本号为何递增到 RC12、今后如何降低候选发布密度，见[版本号与预发布节奏](release-policy.md)。

## 上一阶段：RC11 模块示例发行

`v0.1.0-rc.11` 由 [Release 工作流 53158383145](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53158383145) 的 attempt 2 成功发布。首轮 Linux/Windows 成功；macOS 等待 runner 15 分钟后取消，只重跑失败 job 的 attempt 2 在等待约 5 分钟后取得 runner，完成 WebRuntime 67/67、脚本边界 10/10、release 构建和上传，publish 最后成功。

三份公开归档下载后均通过 `SHA256SUMS`。解压公开 Windows 包可见 `examples/web-importmap/index.html` 与 `draw.mjs`，包内二进制实际从包内示例渲染 24 帧、640×360 H.264，80,145 B，编码回执 191 ms；FFprobe 确认 24 帧。发布大小、完整 SHA-256 与 runner 恢复见 [RC11 报告](results/release-v0.1.0-rc.11.md)。本阶段无模型调用，不新增 token 百分比；管理指数保持约 99%。

## 上一阶段：发行包模块快速开始示例

新增 `examples/web-importmap/index.html` 与 `draw.mjs`，不使用 GSAP、网络或额外依赖；inline map 将 `@demo/draw` 映射为相对模块，模块通过 `__rw_set_time` 绘制确定性 Canvas 动画。公开下载的 RC10 Windows 二进制实际输出 24 帧、640×360 H.264，80,145 B，编码回执 196 ms，FFprobe 确认完整 24 帧。

`package_release.py` 现递归打包整个示例目录。本地 Windows 打包 dry run 得到 10 个归档条目和 9 项内部 manifest；`INSTALL.md` 已加入从解压包运行模块示例的命令。RC10 公开包早于该示例加入，下一 RC 将包含。证据见 [快速开始示例报告](results/rc10-quickstart-importmap-example.md)。本阶段无模型调用，不新增 token 百分比；管理指数保持约 99%。

## 上一阶段：RC10 发布与 runner 恢复

`v0.1.0-rc.10` 由 [Release 工作流 53153854508](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53153854508) 的 attempt 2 成功发布。首轮 Linux/Windows 完整成功；macOS 未取得 hosted runner，在排队 15 分钟后被 GitHub `cancelled`，未执行任何测试或构建。使用标准 `rerun-failed-jobs` 仅重跑 macOS 与被阻塞的 publish job，保留 Linux/Windows 产物。macOS 随后取得 runner，通过 WebRuntime 67/67、脚本边界 10/10、release 构建与上传，最终 publish 成功。

三份公开归档重新下载后均通过 `SHA256SUMS`。下载解压的 RC10 Windows 二进制报告 `rweave 0.1.0`，并实际加载 `module-integrity.html`；入口与依赖 SHA-384 校验通过，输出 165 B、16×16 PNG，像素哈希 `51d88627df287325`，耗时 19 ms。

同一发行包内的 `rweave-mcp.exe` 还在隔离 `--root` 工作区经真实 stdio JSON-RPC 完成 initialize、8 个工具枚举、原子 `patch_scene`、PNG 预览与 10 帧 H.264 渲染；FFprobe 确认输出为 160×100、10 帧 H.264，原始回执见 [MCP 发行验收](results/release-v0.1.0-rc.10-mcp-acceptance.json)。

公开大小、完整 SHA-256、runner 取消/重跑证据与发布后检查见 [RC10 发布报告](results/release-v0.1.0-rc.10.md)。本阶段无模型调用，不新增 token 百分比；管理指数保持 **约 99%**。

## 上一阶段：RC9 三平台预发布

`v0.1.0-rc.9` 由 [Release 工作流 53151137158](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53151137158) 成功发布。Linux x86_64、macOS aarch64、Windows x86_64 都通过完整锁定 workspace 测试（WebRuntime 67/67、脚本边界 9/9），再构建两个 release 二进制并上传；全部成功后才创建 prerelease。

三份公开归档重新下载后全部通过 `SHA256SUMS`。下载解压的 RC9 Windows 二进制实际执行 `module-integrity.html`：正确 SHA-384 映射通过，`render-web-preview` 输出 165 B、16×16 PNG，像素哈希 `51d88627df287325`，单次耗时 14 ms，证明公开可执行文件包含 integrity Loader。

公开大小、完整 SHA-256、工作流和发布后检查见 [RC9 发布报告](results/release-v0.1.0-rc.9.md)。本阶段无模型调用，不新增 token 百分比；管理指数保持 **约 99%**。

## 上一阶段：外部 import map 与完整性校验

`<script type="importmap" src="…">` 现可读取本地 map 文件，并将其中 `imports` 与 `scopes` 的相对目标按 map 文件所在目录解析，而不是按 HTML 文档目录。新增 `maps/external.map.json` 实际通过 `../module-packages/...` 导入 scoped 模块，定向回归通过。

顶层本地 `integrity` 映射现由模块 Loader 在源码声明前校验，支持 `sha256/sha384/sha512` SRI；多个强度并存时以最强算法决定结果。正确 SHA-384 映射通过，篡改摘要字符会以 `module integrity check failed` 阻止加载；入口模块源码同样在 `Module::declare` 前验证，不能绕过 Loader。完整 WebRuntime 现为 **67/67**、脚本边界 **10/10**，严格 Clippy 通过。外部 map 与依赖 integrity 已进入 `v0.1.0-rc.9`，入口模块校验补丁位于 RC9 之后；package maps 和远程 mapped modules/maps 仍开放。本阶段无模型调用，不新增 token 百分比，管理指数保持 **约 99%**。详见 [import map 报告](results/web-media-importmap-1080-benchmark.md)。

## 上一阶段：RC8 三平台预发布

`v0.1.0-rc.8` 由 [Release 工作流 53147736759](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53147736759) 成功发布。Linux x86_64、macOS aarch64、Windows x86_64 三个 package job 都先通过完整 workspace 测试（WebRuntime 65/65、脚本边界 9/9），再构建两个 release 二进制、打包并上传；publish job 在三者成功后汇总 `SHA256SUMS` 并创建 prerelease。

三份公开归档重新下载后全部通过 `SHA256SUMS`。下载解压的 RC8 Windows 二进制实际渲染 1080p import-map 项目：36 帧、582,328 B、单次暖机 2,638 ms，成片 SHA-256 为 `c2c7dd…d3cf`，与内联、经典多文件、相对 ES 模块控制成片完全相同，证明公开发布的可执行文件确实包含新模块解析能力。

公开资产大小、完整 SHA-256、工作流与边界见 [RC8 发布报告](results/release-v0.1.0-rc.8.md)。本阶段没有调用模型，不新增 token 百分比；管理指数保持 **约 99%**。

## 上一阶段：Inline import map 模块解析

模块加载器现解析模块执行前的 inline `<script type="importmap">`，将本地 `imports` 与 `scopes` 地址规范化后传入 QuickJS Resolver，支持精确裸说明符、最长尾斜杠前缀映射和按导入方路径选择最具体作用域。相对 import 仍以当前模块文件为基准，未映射裸模块继续显式失败；外部 import map 返回明确不支持错误。

新增真实 1080p `media-rich-importmap` 夹具，`assets/app.js` 使用 `@app/chart.js`，通过 `@app/ → ./assets/` 映射加载独立 Canvas 模块。三轮两侧 3/3 完整成片，RenderWeave 中位 **2,052 ms** 对 HyperFrames **9,336 ms**，即 **4.5497x / 降低 78.02%**；双方模块化输出 SHA-256 再次与各自内联控制完全相同，SSIM **0.982101**、PSNR **29.4738 dB**、音频与所有门槛保持一致。

作用域回归让同一 `@app/value` 在匹配目录解析为 scoped 模块、在兄弟目录解析为全局模块。运行期 `import()` 复用同一 Resolver 与模块缓存，top-level `await import()` 在 `DOMContentLoaded` 前完成；虚拟入口通过 canonicalize 已存在父目录保留 scope 身份。脚本边界 **9/9**、WebRuntime **65/65**、严格 Clippy 全部通过。这些能力随后经 `v0.1.0-rc.8` 的三平台测试并公开发布。详见 [import map 报告](results/web-media-importmap-1080-benchmark.md) 与[原始数据](results/web-media-importmap-1080-benchmark.json)。本阶段无模型调用，不新增 token 百分比；管理指数保持 **约 99%**。

## 上一阶段：三平台公开预发布

`v0.1.0-rc.7` 由 [Release 工作流 53142884865](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53142884865) 发布。Linux、macOS、Windows 三个 package job 分别运行完整 workspace 测试、构建 `rweave` 与 `rweave-mcp`、打包并上传；全部成功后才由 publish job 汇总 `SHA256SUMS` 并创建 prerelease。

公开资产为 Linux x86_64 tar.gz（27,858,897 B）、macOS aarch64 tar.gz（24,652,515 B）和 Windows x86_64 ZIP（28,198,780 B），另含逐包校验与合并校验。三份重新下载的归档均通过 `SHA256SUMS`；公开 Windows 包解压后执行 `rweave 0.1.0 --version` 与 `rweave doctor`，正确发现 FFmpeg 9.1 和 libx264，包内 manifest 的版本、平台、架构和 7 个文件校验正确。

预发布过程中发现并修复了真实跨平台问题：Linux 构建缺少 fontconfig 开发库、最小 runner 缺少字体、Canvas 缺失字体时 generic fallback 不稳定，以及阿拉伯塑形测试依赖 Arial 特定度量。产品字体回退现在先尝试已知宽覆盖字体，再 generic/任意已安装字体；测试只保留字体无关的塑形、像素与基线不变量。失败候选标签均已删除，只保留成功发布的 `v0.1.0-rc.7`。

重新使用公开下载的 RC7 Windows 可执行文件完成三档复核：640×360 PSNR **25.0877 dB**、SSIM 0.964495，相对旧报告 PSNR 提高 0.2667 dB、SSIM 小幅下降 0.000177；1280×720 PSNR **28.2339 dB**、SSIM **0.979192**，分别提高 1.8550 dB 与 0.008340；1920×1080 PSNR **29.4738 dB**、SSIM **0.982101**。三份最新 JSON 都记录同一公开可执行文件哈希 `739426…18c8` 且 `release_gate.passed=true`。

发布地址、三平台完整 SHA-256、各 job 时间、公开二进制三档结果与边界见[发布报告](results/release-v0.1.0-rc.7.md)和[公开二进制矩阵](results/rc7-public-binary-matrix.md)。本阶段没有调用模型，不新增 token 百分比；管理完成度从约 98% 推进到 **约 99%**。

## 上一阶段：ES 模块组件图等价

新增 `media-rich-modules` 1080p 夹具，把动画入口改为原生 `type="module"`，从相对路径 `./chart.js` 导入导出的 Canvas 图表函数；GSAP、响应式图片、字体、CSS 资产、H.264 与音频工作负载保持一致。三轮交替新进程均 3/3 完整成片，RenderWeave 墙钟中位 **2,017 ms** 对 HyperFrames **9,403 ms**，即 **4.6619x / 降低 78.55%**；成片小 **15.80%**。

完整性结果再次精确等价：RenderWeave 模块版 SHA-256 `c2c7dd…d3cf` 与内联和经典多文件成片相同；HyperFrames 模块版 `209ab5…15be` 也与其两个控制版本相同。SSIM **0.982101**、PSNR **29.4738 dB**、平均绝对通道差 **2.746121**、逐帧指标与 440 Hz 音频信号全部保持一致。延迟模块初始化在帧 0 前完成，全局 GSAP 与模块导出函数可共同工作。

该证据覆盖静态相对 ES import 图；import map、动态 `import()`、循环模块、任意 Worker 模块、嵌套组件 schema 与远程生产模块仍分开验证。详见 [ES 模块报告](results/web-media-modules-1080-benchmark.md) 和[原始数据](results/web-media-modules-1080-benchmark.json)。本阶段没有新增渲染能力或模型调用，管理指数保持约 **98%**，token 结论不变。

## 上一阶段：多文件媒体富项目等价

新增 `media-rich-files` 1080p 夹具，把样式和动画脚本移到 `assets/scene.css` 与 `assets/app.js`，并按样式表位置重定位字体、PNG 和 SVG URL。三轮交替新进程两侧 3/3 完整成片，RenderWeave 墙钟中位 **2,059 ms**、HyperFrames **9,434 ms**，即本批 **4.5818x / 降低 78.17%**；成片小 **15.80%**。HyperFrames 本批范围 9,359–13,212 ms，全部保留，不把跨批比值当作能力变化。

更重要的是完整性等价：RenderWeave 多文件输出 SHA-256 为 `c2c7dd…d3cf`，与内联 1080p 控制成片逐字节相同；HyperFrames 多文件输出 `209ab5…15be` 也与其内联输出相同。SSIM **0.982101**、PSNR **29.4738 dB**、平均绝对通道差 **2.746121**、逐帧 PSNR 范围 28.9954–30.7455 dB 与内联对照完全一致，全部质量、性能、体积与确定性门槛通过。

这项结果验证了 CSS 相对依赖、外部经典脚本、Canvas、响应式图片、视频、时间线音频与 AAC 的目录化交付。嵌套组件、ES 模块组件图和远程生产资产仍未纳入同一对照。详见 [多文件报告](results/web-media-files-1080-benchmark.md) 与[原始数据](results/web-media-files-1080-benchmark.json)。本阶段没有新增渲染能力或模型调用，管理指数保持约 **98%**，既有 token 证据不变。

## 上一阶段：保留浮点 object-fit 几何

内容盒修复后，`object-fit: cover` 的原始浮点 fit 仍会在纹理取整时丢失：320×180 源放入 600×336 内容盒应先得到 600×337.5，再以 600×338 整数纹素存储；旧变换却按 338 重新计算 cover，实际显示为 600×336。`prepared_pixels` 现在同时返回整数纹理尺寸和原始布局的浮点 fit，变换只把纹理映射到保留后的 fit，取整不再改变 CSS 尺寸或裁剪。

最终三轮门槛结果为 SSIM **0.982101**、PSNR **29.4738 dB**、平均绝对通道差 **2.746121**、超过 16 级通道 **2.2196%**；视频区从 22.51 升到 **22.64 dB**、右下区域从 24.14 升到 **24.38 dB**，其他区域保持不变。相对上一版 PSNR 提高 0.0858 dB、SSIM 提高 0.000253、MAE 降低 0.47%，输出增 0.35%。

隔离二进制 10 组对照中，回执中位 **1,899 → 1,912.5 ms（慢 0.71%）**、墙钟 **1,988 → 2,010.75 ms（慢 1.14%）**，回执/墙钟分别 5/10、4/10 配对更快。保留原因是它修复了 CSS 浮点几何语义而非宣称提速；完整 WebRuntime headless 回归 **63/63**、严格 Clippy 通过。详情见[浮点 fit 报告](results/web-media-fractional-fit.md)与[受控 A/B](results/web-media-fractional-fit-ab.json)。本阶段未调用模型，不新增 token 百分比，管理指数保持 **约 98%**。

## 上一阶段：替换媒体的 CSS 内容盒几何

条带边界审计发现旧路径把 320×180 视频放大到约 608×342，再裁入 606×342 的边框盒，导致最后一处条带边界向右漂移 6 像素。根因是自定义图片/视频 Widget 直接使用完整边框盒做 object-fit，没有扣除 CSS 边框形成 600×336 的内容盒。

Widget 现在按边框样式解析四边宽度，`none`/`hidden` 解析为零，再计算内容盒尺寸与原点、内圆角、媒体预缩放和裁剪。新增真实 PNG 四色条带回归分别守卫“4 像素边框必须内缩”和“无边框不得内缩”；完整 WebRuntime headless **63/63** 通过。修正后各条带过渡都在按源图缩放期望值 2 像素内。

最终 1080p 三轮门槛全部通过：SSIM **0.981848**、RGB PSNR **29.3880 dB**、平均绝对通道差 **2.759204**、超过 16 级通道 **2.2300%**；相对上一版分别改善 0.008262、2.3788 dB、0.370986 与 0.359 个百分点，成片再缩小 0.43%。分区上视频 PSNR 从 19.71 升到 **22.51 dB**，右下区域从 17.99 升到 **24.14 dB**，其余区域保持不变，证明收益来自几何修正。

对 HyperFrames 的最终三轮成片为 RenderWeave 墙钟中位 **2,084 ms** 对 **10,196 ms**，即 **4.8925x / 降低 79.56%**；成片 **580,315 B** 对 **691,575 B**，小 **16.09%**。隔离二进制的 10 组 A/B 中，新路径回执中位 **1,984 → 1,943 ms（降低 2.07%）**、墙钟 **2,073.8 → 2,030.2 ms（降低 2.10%）**，回执与墙钟均 **7/10** 配对更快；两侧各 10 份输出哈希一致。

完整边界测量、区域结果与原始 A/B 见[内容盒报告](results/web-media-replaced-content-box.md)、[几何原始数据](results/web-media-border-geometry.json)和[受控性能数据](results/web-media-border-box-ab.json)。本阶段没有模型调用，不新增 token 百分比；管理完成度从约 97% 推进到 **约 98%**。

## 上一阶段：显式 RGB→BT.709 颜色转换

颜色转换筛选比较了 7 种契约。直接模仿 HyperFrames 的最近邻色度会降低 PSNR/SSIM 并增大文件；`bilinear+accurate_rnd` 在 PSNR、SSIM、平均绝对误差和体积上综合最好。最终只在原生场景和 RGBA 帧入口保留一个固定过滤字符串，实验环境开关已经删除。

最终 1080p 三轮门槛全部通过：RenderWeave 墙钟中位 **2,029 ms** 对 HyperFrames **9,801 ms**，即 **4.8305x / 降低 79.30%**；成片 **582,822 B** 对 **691,575 B**，小 **15.73%**。Chrome 参考对照为 SSIM **0.973586**、RGB PSNR **27.0092 dB**、平均绝对通道差 **3.130190**，超过 16 级的通道降到 **2.5890%**。相对上一版，PSNR 提高 0.0489 dB、SSIM 提高 0.000315、平均绝对误差降低 3.90%、输出缩小 1.20%。Canvas 区从 35.47 升到 **35.73 dB**，视频区从 19.65 升到 **19.71 dB**；徽章和照片区仍有轻微回退。

这项优化不是速度提升。隔离二进制的 10 组对照中，回执中位 **1,871.5 → 1,897 ms（慢 1.36%）**、墙钟 **1,958.4 → 1,991.45 ms（慢 1.69%）**，仅 2/10 回执和 1/10 墙钟配对更快；它用约 1–2% 的渲染开销换来视觉误差和体积改善，同时整条链路仍保持约 4.83x 对 HyperFrames 的墙钟优势。

最终编码器与 CLI 的 **5/5** 编码集成测试和 **15/15** CLI 集成测试通过。筛选表、逐区结果和成本对照见[颜色转换报告](results/web-media-color-conversion.md)、[受控 A/B](results/web-media-color-conversion-ab.json)和[最终 1080p 报告](results/web-media-rich-1080-benchmark.md)。本阶段无模型调用，不新增 token 百分比；完成度从约 96% 推进到 **约 97%**。

## 上一阶段：媒体采样与误差定位

新的逐帧分区审计把 1080p 误差定位到右下视频：旧双三次路径的视频区 PSNR 为 19.61 dB，而 Canvas 为 35.47 dB、照片为 33.95 dB。此前把所有剩余误差主要归于字体的判断不够准确；视频缩放、高对比边缘与重采样仍是主因。

替换图片/视频 Widget 现在按 CSS 默认的过滤双线性语义采样；提交给 Vello 前先按显示尺寸准备像素，缩小用 Lanczos3，放大用三角核。刷新后的 1080p 整片为 SSIM **0.973271**、PSNR **26.9603 dB**，较旧双三次基线分别提高 0.000054 与 0.0268 dB；平均绝对通道差和超过 16 级的通道比例也下降。视频区 PSNR 从 19.61 到 **19.65 dB**，但照片区从 33.95 到 **33.76 dB**、输出字节增加 **1.27%**，两项代价均已保留。

两枚 release 二进制的 10 组 AB/BA 新输出对照中，旧路径回执中位 **2,073 ms**、墙钟中位 **2,163.95 ms**；新路径为 **1,889.5 ms** 与 **1,977.7 ms**，独立中位降低 **8.85% / 8.61%**，配对回执节省中位 180.5 ms，回执与墙钟均为 **10/10** 更快。两侧各 10 份输出内部哈希一致并全部完整解码。完整 62 项 Web headless 回归通过。

逐区审计、二进制约 A/B 和原始数据分别见[采样器报告](results/web-media-bilinear-sampler.md)、[区域差异](results/web-media-rich-1080-region-diff.json)与[受控 A/B](results/web-media-sampler-ab.json)。新审计脚本已纳入 `scripts`。本阶段没有调用模型，不新增 token 百分比；管理完成度从约 95% 推进到 **约 96%**。

## 上一阶段：可校验的二进制发行链路

`scripts/package_release.py` 现在把 `rweave`、`rweave-mcp`、许可证、安装说明、README 和可渲染示例包装为带版本的 ZIP 或 tar.gz，并生成包内 `release-manifest.json` 与相邻 `.sha256`。归档内文件顺序、时间戳和权限被规范化；同一输入重复打包会得到相同字节。脚本会拒绝把当前主机构建错误标成另一平台或架构。

新增的 `Release binaries` 工作流仅在 `v*` 标签触发。它先在 Linux、Windows 与 macOS runner 上运行整个 workspace 测试，再构建两个产品二进制、按 runner 实际架构打包并上传；全部包成功后，才汇总 `SHA256SUMS` 并创建 GitHub Release。目前没有为此阶段创建正式标签，因此三平台 runner 实测仍需在首个发行标签时完成，管理指数暂不计入这部分未验证覆盖。

本机实际发行包冒烟结果：Windows ZIP 为 **28,478,934 B**，SHA-256 为 `d073dacbeea69f9592eb925599c1ec68a3cf074e95b42214d7ea1e94665298ec`；从压缩包解出的 `rweave doctor` 找到 FFmpeg 9.1 和 libx264，使用包内 `examples/poster.html` 完成 10 帧、160×100、10 fps 的 H.264 成片，包内 `rweave-mcp` 返回 MCP `initialize` 能力。逐文件清单 7 项校验全部一致，重复构建的 Windows ZIP 哈希一致；tar.gz 路径也以非空归档完成重复哈希检查。跨主机标签负向测试返回退出码 1。

完整说明见 [二进制安装说明](../INSTALL.md)。该阶段提高的是分发和可复现性；三平台实际运行结果尚未回来，因此管理完成度保持 **约 95%**。

## 上一阶段：1080p 质量门槛

1920×1080 媒体富语料沿用 640×360 场景的 `scale(3)` 版本，三轮交替新进程均完整输出视频和立体声 AAC。RenderWeave 墙钟中位 **2,289 ms**，HyperFrames 0.10.81 为 **12,864 ms**，即 **5.6199x / 降低 82.21%**；成片中位 **582,548 B** 对 **691,575 B**，小 **15.77%**。两侧各自三轮输出哈希一致，音频静音边界和 440 Hz 纯度均通过。

Chrome 参考对照为 **SSIM 0.973217 / RGB PSNR 26.9335 dB**，平均绝对通道差 3.258164，2.608% 的 RGB 通道差超过 16 级；逐帧 PSNR 为 26.4444–27.8669 dB。该结果仍属于声明语料上的可用成片，不是任意页面的视觉等价证明。HyperFrames 本次墙钟范围 9,518–16,691 ms 波动较大，原始样本全部保留，因此不把单机时延外推为通用吞吐保证。

基准脚本现在支持最低 SSIM、PSNR、加速比、体积降幅和确定性门槛；缺少对照臂、渲染不完整或门槛未达标时返回非零。负向冒烟已实际得到退出码 1，并以 `release_gate.passed: false` 写入结果。1080p 本轮启用并全部通过：完整 3/3、两侧确定性、SSIM ≥ 0.95、PSNR ≥ 24 dB、加速 ≥ 2x、体积至少小 10%。报告同时记录实际被测 `rweave`、FFmpeg 和固定 Chrome 的可执行文件哈希。

完整命令、哈希、逐帧数据、未过阈值的像素差异和复现边界见 [1080p 报告](results/web-media-rich-1080-benchmark.md)。本阶段没有调用模型，不新增 token 百分比。管理完成度估计由约 94% 推进到 **约 95%**。

## 上一阶段：720p Chrome 对照与视觉修复

编码器现在把原生路径和 RGBA 帧路径统一转换为 limited-range BT.709，并写入完整的 matrix、range、transfer 与 primaries。替换图片/视频 Widget 现在解析四角 CSS 椭圆半径、执行半径重叠归一化，并用路径裁剪内容，修复了 720p 下视频仍呈方角而 Chrome 已显示圆角的问题。真实 FFprobe 测试与 RGBA PNG 像素测试分别守卫这两项契约。

两个分辨率的完整对照均为三轮交替新进程：

| 指标 | 640×360 | 1280×720 |
|---|---:|---:|
| RenderWeave 墙钟中位 | **877 ms** | **1,587 ms** |
| HyperFrames 0.10.81 墙钟中位 | 8,158 ms | 9,910 ms |
| 墙钟加速 / 降幅 | **9.30x / 89.25%** | **6.24x / 83.99%** |
| 成片体积相对 HyperFrames | **-16.35%** | **-18.55%** |
| Chrome 参考 SSIM | **0.964672** | **0.970852** |
| RGB PSNR | **24.8210 dB** | **26.3789 dB** |

640×360 相比旧报告 SSIM 提高 0.002336、PSNR 提高 0.0765 dB；平均绝对通道差略有上升，报告已明确披露。1280×720 的剩余差异主要来自 Windows 字体灰度和视频高对比边缘的重采样/色度转换，仍未达到任意页面视觉等价。两份[640×360 报告](results/web-media-rich-benchmark.md)与[720p 报告](results/web-media-rich-720-benchmark.md)包含原始数据、工具版本、命令、哈希与边界。

本阶段没有模型调用，不新增 token 百分比。管理完成度估计由约 93% 推进到 **约 94%**。

## 上一阶段：运行控制与崩溃恢复

`render-web` 新增可选 `--progress-file` 与 `--cancel-file`。进度文件给出总帧数、已准备帧数、阶段、耗时、缓存与分段结果以及最终状态；取消文件在音频探测、逐帧生产、分段编码和最终拼接前被协作式检查。

在 640×360、24 fps、72 帧完整 WebAudio 成片任务中，验证结果为：

- 不中断基线用 9 个独立分段完成，输出 365,538 字节。
- 运行到 582 ms 时强杀整个进程树，最终 MP4 尚不存在；磁盘保留了 3 个已通过 SHA-256 校验的分段。
- 同一命令重启后复用 3 个分段、创建剩余 6 个分段，并命中 36 个 RGBA 帧检查点；新生成的 MP4 与不中断基线逐字节一致。
- 另一进程在已有完成分段且状态为 `running` 时收到取消标记，629 ms 时以 `render cancelled` 结束，状态转为 `cancelled`，最终输出不存在。

五项自动检查全部通过。该阶段提高的是长任务的运维成熟度；恢复场景的墙钟差异不是受控性能结论，也没有调用模型或新增 token 百分比。原始数据、快照、哈希和复现命令见 [运行控制报告](results/render-control-plane.md)。管理完成度估计因此从约 92% 推进到 **约 93%**。

## 上一阶段的验证收益

WebAudio 逐帧探测只需要收集音频状态，但此前仍会执行时间钩子里的全部 Canvas 绘制。现在脚本没有可见像素读取时，探测文档跳过绘制；若动态构造的 API 在运行时读取像素，则丢弃本次探测并从第 0 帧完整重放。

固定 640×360、24 fps、72 帧完整 WebAudio 夹具，每个 worker 配置做 10 组 AB/BA 交替新进程配对：

| 指标 | 单 worker 优化前 → 后 | 双 worker 优化前 → 后 |
|---|---:|---:|
| 独立回执中位耗时 | 2,376 → **2,256 ms（-5.05%）** | 1,121 → **1,009 ms（-9.99%）** |
| 独立墙钟中位耗时 | 2,485.5 → **2,362 ms（-4.97%）** | 1,231.5 → **1,120.5 ms（-9.01%）** |
| 回执中位吞吐 | 30.30 → **31.91 frames/s** | 64.23 → **71.36 frames/s** |

候选在两个配置下都赢得 **10/10** 回执配对和 **10/10** 墙钟配对；两组共 40 份成片 SHA-256 完全相同。动态像素读取驱动音量的真实 FFmpeg 回归也通过。这个阶段没有调用语言模型，因此不新增 token 百分比；已有结构化编辑的 token 收益保持不变。

完整证据见 [收益报告](results/webaudio-probe-paint-suppression.md)，数据透明度与历史验证见 [工业化记分卡](industrialization-scorecard.md)。该阶段把完成度从约 91% 推进到约 92%，随后由运行控制阶段推进到约 93%。

## 预计多久完成

按当前每阶段交付速度、九个官方项目默认画面已有本地证据、Chrome运行控制/共享页面/恢复与结构化诊断已实测，但帧依赖跳过和外部稳定窗口尚未补齐的结果滚动估算：

| 时间 | 目标出口 |
|---|---|
| 未来 0–1 周 | 建立像素级帧依赖/脏帧捕获跳过与跨版本清单；补持久化遥测、VRAM读数与通用编码器故障恢复 |
| 未来 1–3 周 | 完成Linux/macOS长视频、音视频和真实浏览器API压力矩阵，验证失败恢复、资源上限与公平性 |
| 未来 4–8 周 | 用安装包完成外部项目安装、升级、恢复和稳定窗口验证；冻结声明能力清单后形成初步可推广 1.0 |

当前公开预发布是 `v0.1.0-rc.17`，同键分段规划去重已修复RC16的公开并发恢复缺陷，三份公开归档已重新下载校验；测试与资产回执见[RC17发布报告](results/release-v0.1.0-rc.17.md)。Chrome二进制仍需用户提供，低层帧依赖跳过、Linux/macOS实机压力、音视频长片和真实外部升级稳定窗口仍是主要未知量。**初步可推广完成预计滚动为约 4–8 周**。

任意网页与完整 Chrome 渲染等价属于开放范围，当前证据不足以给出可信的固定完工日期。项目会继续缩短受支持范围与通用浏览器之间的差距，并用每阶段的新语料和回归结果调整上述估计。

## 下一阶段顺序

1. 建立帧级像素依赖/脏帧规划，让项目局部修改只重捕受影响的Chrome帧，并为格式变化保留可验证清单。
2. 增加持久化遥测sink、VRAM读数与通用编码器故障恢复，把现有内存样本和结构化诊断接入可查询历史。
3. 扩充剩余浏览器/媒体API，完成Linux/macOS长视频、音视频和资源压力矩阵。
4. 用外部项目验证安装、升级、恢复和稳定窗口，以新证据更新四项分数与日期。
5. 通过新的完整能力集合合并下一次候选发布，不因内部小提交单独增加RC编号。
