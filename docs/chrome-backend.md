# Chrome 加速后端

Chrome 后端用于复杂 WebGL/PBR、媒体滤镜和需要浏览器兼容性的渲染。Rust 继续负责
依赖键、调度、取消/恢复、缓存、观测、最终拼接与编码；Chrome/headless-shell 由调用者
提供并遵守其许可。默认后端仍是Rust。

## 安装固定版本浏览器

发行包不内嵌浏览器，但提供 Rust 安装器从 Chrome for Testing 官方源获取当前平台归档：

```powershell
# 快速安装当前 Stable，并自动记录解析后的固定版本
rweave install-chrome --version stable

# 可复现安装：精确版本与受信任 SHA-256 双重约束
rweave install-chrome --version 159.0.8154.112 `
  --sha256 15213afbf51b58d415731ad42d53fac7e2151b534c4325c2b14c5899e9ca9f31

# 离线或内网：安装已通过可信渠道取得的官方归档
rweave install-chrome --version 159.0.8154.112 --archive C:/downloads/chrome-win64.zip `
  --sha256 15213afbf51b58d415731ad42d53fac7e2151b534c4325c2b14c5899e9ca9f31
```

默认安装到平台用户缓存下的`RenderWeave/browsers`，可用`--install-dir`覆盖；之后
`doctor`、`render-web-preview`与`render-web`无需再传`--chrome`即可发现使用，显式
`--chrome`和`RW_CHROME_EXECUTABLE`继续优先。安装器只从清单或精确版本生成的官方
`chrome-for-testing-public`存储地址下载，流式计算 SHA-256，校验ZIP路径、符号链接
边界、可选的内部版本文件、预期可执行文件，并实际运行暂存浏览器的`--version`核对
精确版本，然后原子发布；官方Linux归档不带`VERSION`，因此不能把该文件当作通用门槛。相同版本再次
安装直接复用。

`--version stable|beta|dev|canary`解析当时的官方channel；长期构建、CI和回放应使用
精确版本与此前审核的`--sha256`。不传`--sha256`时仍校验TLS、官方地址与归档完整性，
计算并记录摘要，但它不是预先固定的信任根；`expected_sha256_verified`会如实为
`false`。该命令下载浏览器到用户指定位置，不会把Chrome二进制重新打进RenderWeave
发行归档，浏览器本身仍受Chrome for Testing随包许可约束。

## 最小命令

```powershell
rweave doctor --chrome C:/path/chrome-headless-shell.exe --probe-chrome
rweave render-web --backend chrome --chrome C:/path/chrome-headless-shell.exe `
  --input project/index.html --output film.mp4 `
  --width 1920 --height 1080 --fps 30 --frames 180 `
  --worker-policy evidence-auto --memory-budget-mb 2048 `
  --cache-dir work/chunks --progress-file work/progress.json --cancel-file work/stop
```

`doctor --probe-chrome`实际启动浏览器、等待页面异步seek、捕获像素并读取WebGL2适配器；
不带该开关时只查版本与路径。`render-web-preview`也接受`--backend chrome`用于单帧。

在受信任页面运行的容器或 CI 中，如果 Chromium 因内核限制无法启动自身沙箱，可显式传入
`--chrome-disable-sandbox`（`doctor`、`render-web-preview`与`render-web`均支持）。该开关
只关闭 Chromium 的进程沙箱，不应处理不可信页面；普通桌面运行无需设置。

Linux 默认优先使用硬件 ANGLE/EGL；没有可用硬件 GL 时允许 Chromium 回退到
SwiftShader。探针会如实报告 `webgl2` 与 `software`，调用者可用这两个字段决定是否接受
CPU 渲染的质量或速度结果。`software`按浏览器返回的适配器名称识别 SwiftShader、
llvmpipe、WARP/Microsoft Basic Render Driver 等 CPU 光栅器；它不是性能基准。

## 捕获与并发

- `--chrome-capture-mode auto|begin-frame|screenshot`：auto对兼容headless-shell使用
  beginFrame，普通Chrome使用Page.captureScreenshot。
- `--chrome-static-frame-mode auto|off|force`默认`auto`：只有输入能被保守规则证明为
  时间无关的本地静态HTML时，才让Chrome捕获1帧并复用其余缺失帧；脚本、媒体、外链CSS、
  CSS动画/过渡、SVG动画/外部引用、交互控件或内联事件等都会拒绝自动复用并保持逐帧捕获。`force`由调用者
  承担画面恒定断言。回执记录决策原因与实际复用帧数；实际复用/强制策略使用独立
  检查点键，未启用复用的页面保留原逐帧键。
- beginFrame使用浏览器级合成时钟，因此每worker一个Chrome进程；Screenshot默认共享
  单Chrome多页面，`--chrome-separate-browsers`可强制进程隔离。
- `--workers N`控制浏览器捕获并发；`--worker-policy evidence-auto`只选择已测1/2拐点，
  `--memory-budget-mb`是调用者提供的预算上限。自动策略启动前还读取一次系统可用内存，
  Linux同时考虑control group剩余额度，并用较小值规划；回执分别记录声明预算、有效
  预算、可用字节和来源。至少180帧、多个有效分段且有效预算达到1536 MiB时自动选择
  重叠编码，否则保持串行；`manual`策略和显式`--overlap-encode`语义不变。该快照不是
  预留，也不是VRAM探测。
- 默认`manual`；自动策略不会选择4+个worker。
- 共享Screenshot模式中，后台页面不等待不会送达的`requestAnimationFrame`；截图命令
  负责刷新该目标。可见页面仍等待两帧，避免后台页面让整个渲染永久停住。

## 缓存、取消与恢复

- `--cache-dir`保存带SHA-256 sidecar的PNG检查点；损坏条目自动重捕，活动键由OS文件
  租约保护，同键第二进程等待后可复用全部帧。
- `--progress-file`原子更新阶段/帧数；`--cancel-file`在捕获与编码边界协作停止。
- 每次Chrome渲染在回执中报告25 ms进程树采样的`peak_process_tree_rss_bytes`、峰值时
  进程数和`memory_samples`；它包含Chrome与FFmpeg子孙进程，是实际观测而非静态预算。
- `--max-rss-mb N`可选设置协作式进程树上限。超限会取消捕获/编码、返回带观测值的
  `MemoryLimitExceeded`并不发布输出；它是25 ms采样保护，不是OS硬限制，默认关闭。
- `--rss-high-water-mb N`可选启用运行中捕获与分段编码降载：高于阈值把两侧allowance
  降到1，低于80%恢复；共享队列保证不丢帧/段。默认关闭，暂停线程不会立即释放内存。
- `--cache-max-bytes`默认32GiB，按最旧非活动键淘汰PNG和旧编码段；`0`关闭预算。
- `--chunk-frames N --encode-workers M`把编码段按实际PNG内容寻址；未变段复用，
  变化段并发重编码，最终流复制拼接并只编码一次最终AAC。
- `--overlap-encode`在上述分段模式中，于某段PNG齐全后立即编码，同时继续捕获后续帧。
  1080p/180帧实测降低15.32%墙钟，但采样峰值RSS增加30.87%，因此默认关闭；进度阶段为
  `capturing_and_encoding`。相同内容键只在进程内编码一次，取消会停止捕获与编码两侧，
  恢复复用校验PNG和已完成段。选择前参考[重叠编码实测](results/chrome-overlap-encode.md)。
- `rweave cache-prune --cache-dir DIR --max-bytes N`可在渲染之外执行同样维护。

## 已知边界

任意Chrome API、未固定远程资源、跨GPU驱动像素和任意网站均无等价保证。低层PNG跨项目
仍是项目树级失效；同一运行中的静态页可复用唯一捕获，编码段才按像素内容跨失效复用。
静态分类器不会尝试证明任意脚本动画为静态，`force`可能冻结动态页面。三平台基础运行时
已有CI证据，Linux/macOS真实项目长任务、性能与故障恢复压力矩阵仍需验证。
CHUNK/worker自动策略来自当前1080p语料，其他工作负载应提供并行基准。
重叠编码用内存换吞吐；`evidence-auto`只在已声明的任务长度、分段数与有效预算门槛均
满足时开启，低预算或共享CPU/内存紧张环境保持先后执行。
可用内存只是启动时快照，实际运行中不会重新规划，也未读取显存；Linux容器与macOS的
真实快照仍待实机矩阵确认。

完整阶段证据从[Chrome后端总览](results/chrome-assisted-backend.md)开始，包括worker池、
共享浏览器、租约、分段缓存、运行探针与长视频对照。
