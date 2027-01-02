# Chrome 加速后端与 1080p 对照

2027-01-02，在 HyperFrames 固定提交
`b458ab34d1acc6dd497383ac9dd2ccfca9172247` 的官方
`path-traced-3d` 项目上，新增了可复用的 Chrome 执行后端。该项目的默认 WebGL
raster 画面现在可以由 `rweave --backend chrome` 生成 1080p H.264；纯 Rust
后端此前只能输出 22.52 dB 的低分辨率派生帧，证据仍保留在
[路径追踪诊断](hyperframes-path-traced-3d-diagnostic.md)，没有被覆盖或改写成通过。

## 已落地的边界

`renderweave-chrome` 把 Chrome 作为长驻执行器，Rust 仍负责页面生命周期、时间
seek、诊断、捕获背压、临时帧管理、最终编码和 CLI 回执。一个页面只启动一次：

1. 通过本机 DevTools 连接一个独立临时 profile。进程沙箱默认保持开启，只有值得信任的
   容器环境才可显式关闭。
2. 派发 HyperFrames `hf-seek`，等待页面通过 `waitUntil` 注册的全部 Promise。
3. headless-shell 使用 `HeadlessExperimental.beginFrame` 显式推进并取得帧；普通完整
   Chrome 使用 `Page.captureScreenshot` 回退。回执记录最终实际模式。
4. 原始 PNG 立即写入本次任务专属的临时序列，内存一次只保留一个浏览器帧。
5. 先关闭浏览器，再让 FFmpeg 的 `image2pipe` 读取 PNG 序列。这样不会在 Rust 中
   做一遍无意义的 PNG→RGBA 解码，也避免 x264 的 CPU 工作与 GPU 合成同时争用。
6. 无论成功或失败，临时 profile 和 PNG 序列都由 Rust 清理。

Windows 的硬件路径固定到 ANGLE/D3D11、GPU rasterization 和 WebGPU 对应启动参数。
这些参数来自 HyperFrames 已公开的实现行为与 Chromium 自身协议；仓库没有复制
HyperFrames 源文件、分发 Chrome/headless-shell 二进制或更改其许可。新增网络依赖
只有负责本机 WebSocket 帧传输的 `tungstenite` 及其常规传递依赖。

CLI 使用方式：

```powershell
rweave render-web-preview --backend chrome `
  --chrome C:/path/to/chrome-headless-shell.exe `
  --input project/index.html --output preview.png `
  --width 1920 --height 1080 --time 0

rweave render-web --backend chrome `
  --chrome C:/path/to/chrome-headless-shell.exe `
  --input project/index.html --output film.mp4 `
  --width 1920 --height 1080 --fps 30 --frames 30 `
  --crf 18 --preset medium
```

默认后端仍是 Rust。只有在真实项目完成质量、吞吐、资源及恢复门槛后，产品才会自动
路由到 Chrome；当前没有根据扩展名或 WebGL 调用静默切换后端。

## 受控对照

[3 帧原始证据](hyperframes-chrome-backend-1080.json)与
[30 帧原始证据](hyperframes-chrome-backend-1080-30f.json)各运行三轮，每轮交换先后
顺序。两侧均为 1920×1080、30 fps、CRF 18、单 worker，外部墙钟包含进程启动和
完整输出发布；RSS 每 25 ms 对进程树采样一次。

| 项目 | RenderWeave | HyperFrames 0.10.81 | 结果 |
|---|---:|---:|---:|
| 3 帧外部墙钟中位 | 1,531.103 ms | 5,983.184 ms | 3.91×，降低 74.41% |
| 3 帧采样峰值进程树 RSS | 316.277 MiB | 502.699 MiB | 降低 37.08% |
| 3 帧成片中位 | 42,779 B | 47,885 B | 小 10.66% |
| 3 帧三轮解码质量 | PSNR 44.914 dB | 参考 | 平均 RGB 差 0.858 |
| 30 帧外部墙钟中位 | 3,140.617 ms | 8,067.051 ms | 2.57×，降低 61.07% |
| 30 帧采样峰值进程树 RSS | 478.105 MiB | 614.980 MiB | 降低 22.26% |
| 30 帧成片中位 | 245,007 B | 313,303 B | 小 21.80% |
| 30 帧三轮解码质量 | PSNR 45.172 dB | 参考 | 平均 RGB 差 0.843 |

此表对应加入运行控制和检查点后的最终候选二进制。30 帧 RenderWeave 回执总耗时
3,009 ms，其中检查点键计算 170 ms、从检查点准备到捕获结束 2,224 ms、编码阶段
540 ms，其余是本进程调度和回执发布开销；2,224 ms 中包含一次性浏览器启动 517 ms，
二者不是可相加的独立阶段。捕获阶段中 seek 298 ms、beginFrame 截图 1,316 ms，最大
单次截图 123 ms；不再出现普通截图路径随帧数涨到秒级等待的现象。PNG 总载荷约 15.44 MB，
Rust RGBA 解码耗时为 0。三轮成片字节完全一致，最终文件通过 FFmpeg 完整解码。

这里的 44.91/45.17 dB 比较的是两侧各自经 libx264 编码后的逐帧解码结果，能说明两种
执行链最终观感接近，不能当成无损浏览器截图一致性；同一 CRF 下两侧封装器和 x264
preset 没有证明完全相同，因此输出体积只作为该命令实际交付结果，不单独归因为编码器
改进。

## 被保留的负结果

首版使用完整 Chrome 158/159 与 `Page.captureScreenshot`，虽然 3 帧已经比
HyperFrames 快，但 30 帧中位反而为 38.247 秒，比 HyperFrames 的 7.135 秒慢约
5.36 倍；采样 RSS 为 1,119 MiB 对 612 MiB。随后先加入 PNG 直通 FFmpeg，再把
捕获和编码分成两阶段，长任务仍要 43–45 秒。回执把原因定位到截图本身：它从首帧
约 0.5 秒增长到单次 1.6 秒，而页面 seek 一直只有合计约 0.4 秒。

最后对比实际执行器与启动配置，补齐 Windows ANGLE/D3D11 硬件 GPU 启动参数，并让
兼容 headless-shell 使用 beginFrame 控制，才得到上面的最终结果。这段失败历史说明：
复用浏览器、分阶段编码或换一个二进制名称本身都不能证明性能改善；必须观察实际 GPU
参数、捕获协议和逐帧回执。

## 当前边界

- 已验证的是该项目默认 raster 模式的前 1 秒 30 帧；项目可选的 `renderer=path`、
  64 samples、完整 6 秒和音频成片尚未验证。
- Chrome 后端目前只有一个 worker，仍不支持 `chunk_frames` 分段缓存、页面池和浏览器
  自动安装；进度、协作取消、逐帧检查点与恢复已经实现并通过
  [故障注入报告](chrome-run-control.md)验证。
- 二进制没有随安装包提供 Chrome。调用者通过 `--chrome` 或
  `RW_CHROME_EXECUTABLE` 提供可执行文件；Chrome/headless-shell 各自仍受其许可约束。
- 高性能 beginFrame 路径已在 Windows 的 Chrome for Testing 158 headless-shell 上
  验证；完整 Chrome 的截图回退通过小型真实页面测试，但长任务会走慢路径。Linux、
  macOS 的启动参数与 beginFrame 行为尚需各自实机验证。
- RSS 是 25 ms 采样的进程树 RSS，可能漏掉很短的峰值，也会重复计入共享页，不能
  当作内核精确 PSS。
- 本轮没有模型调用。命令行字节数不作为 token 节省；结构化 Agent/MCP 路由收益仍
  需单独试验。

## 复现与回归

```powershell
cargo build --release -p renderweave-cli
python scripts/hyperframes_chrome_backend_benchmark.py --frames 3 --rounds 3
python scripts/hyperframes_chrome_backend_benchmark.py --frames 30 --rounds 3
cargo test -p renderweave-encode
cargo test -p renderweave-chrome
cargo test -p renderweave-chrome --test backend -- --ignored --nocapture
```

脚本从固定 HyperFrames 安装读取它实际使用的 headless-shell 路径和版本，把入口、
Three.js 聚合包、浏览器、`rweave` 的 SHA-256 与三轮原始数据写入 JSON。普通测试
不要求机器安装 Chrome；真实浏览器用例显式标为 ignored，避免 CI 将“没有浏览器”
误报为产品回归。

## 完成度与下一步

九个官方项目的默认画面均有本地化通过证据，故项目样本覆盖从 8/9 更新为 **9/9**；
这不等于九个项目任意模式、任意视频长度或任意 Chrome API 均已验证。四维更新为
能力覆盖 **83%**、输出质量 **83%**、性能与 token **82%**、工程化成熟度 **87%**，
等权 83.75%，报告约 **84%（合理区间 82%–87%）**。性能分只在上一提交小幅上调两点：速度和
资源收益已有三轮受控结果，但只覆盖一个复杂 WebGL 项目，也没有 token 收益证据。

下一道门槛是把单执行器扩展成可运营后端：可配置的页面/浏览器池与背压；浏览器发现或
安装；Linux/macOS 实机矩阵；大型媒体、长视频和并发吞吐对照。运行控制与恢复已通过
60 帧真实故障注入：取消后保留 14 个有效检查点，恢复命中 13 个、修复 1 个损坏帧并
重捕 47 个，全缓存运行命中 60 个且不启动 Chrome，两份成片逐字节相同。受支持范围的
初步可推广完成时间保持 **4–8 周**；
任意 Chrome 等价仍不设固定日期。
