# Chrome 加速后端

Chrome 后端用于复杂 WebGL/PBR、媒体滤镜和需要浏览器兼容性的渲染。Rust 继续负责
依赖键、调度、取消/恢复、缓存、观测、最终拼接与编码；Chrome/headless-shell 由调用者
提供并遵守其许可。默认后端仍是Rust。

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
- beginFrame使用浏览器级合成时钟，因此每worker一个Chrome进程；Screenshot默认共享
  单Chrome多页面，`--chrome-separate-browsers`可强制进程隔离。
- `--workers N`控制浏览器捕获并发；`--worker-policy evidence-auto`只选择已测1/2拐点，
  `--memory-budget-mb`是调用者提供的规划预算，不是实时内存探测。
- 默认`manual`；自动策略不会选择4+个worker。

## 缓存、取消与恢复

- `--cache-dir`保存带SHA-256 sidecar的PNG检查点；损坏条目自动重捕，活动键由OS文件
  租约保护，同键第二进程等待后可复用全部帧。
- `--progress-file`原子更新阶段/帧数；`--cancel-file`在捕获与编码边界协作停止。
- `--cache-max-bytes`默认32GiB，按最旧非活动键淘汰PNG和旧编码段；`0`关闭预算。
- `--chunk-frames N --encode-workers M`把编码段按实际PNG内容寻址；未变段复用，
  变化段并发重编码，最终流复制拼接并只编码一次最终AAC。
- `rweave cache-prune --cache-dir DIR --max-bytes N`可在渲染之外执行同样维护。

## 已知边界

任意Chrome API、未固定远程资源、跨GPU驱动像素和任意网站均无等价保证。低层PNG仍是
项目树级失效，编码段才有像素内容复用；三平台基础运行时已有CI证据，Linux/macOS真实
项目长任务、性能与故障恢复压力矩阵仍需验证。
CHUNK/worker自动策略来自当前1080p语料，其他工作负载应提供并行基准。

完整阶段证据从[Chrome后端总览](results/chrome-assisted-backend.md)开始，包括worker池、
共享浏览器、租约、分段缓存、运行探针与长视频对照。
