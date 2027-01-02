# 单浏览器多页面池与捕获协议隔离

2027-01-02，Chrome 后端完成浏览器进程与页面连接的所有权重构。结果是两条明确路径：
`HeadlessExperimental.beginFrame` 保留每 worker 一个浏览器，以隔离浏览器级合成时钟；
`Page.captureScreenshot` 可以让多个页面共享一个 Chrome 进程，以较低内存完成并发捕获。
默认 `auto` 根据捕获协议自动选择，并在回执中记录真实进程数。

## 执行模型

- 一个共享 Chrome 只启动一次，创建一个浏览器级 DevTools 连接和多个 page target。
  每个 worker 再建立独立浏览器 WebSocket 并 attach 自己的 target，使用独立 session；
  页面命令和截图仍可并行，GPU/浏览器主进程只有一份。
- 单 worker 和隔离模式继续由页面渲染器拥有 Chrome 进程；共享模式中页面只借用浏览器，
  主线程持有进程所有权，所有 worker 结束、失败或取消后才终止。
- 真实 Chrome 实验证明 beginFrame 是浏览器级合成时钟：多个独立 session 同时驱动时
  会返回无截图数据，不能作为安全并行模式。`auto` 检测到 beginFrame 就自动使用独立
  浏览器，`--chrome-separate-browsers` 也可显式强制隔离。
- `--chrome-capture-mode auto|begin-frame|screenshot` 可覆盖协议。共享浏览器当前只允许
  Screenshot；不会为了省内存而把 beginFrame 静默替换为截图。
- 最终仍由单一 FFmpeg 按帧序号编码。自动测试确认 Screenshot 下1与2 worker输出逐字节
  相同，三轮矩阵的成片大小均为245,007 B、解码PSNR均为45.172 dB。

## BeginFrame 自动隔离矩阵

1920×1080、30帧、CRF18、三轮交替；每侧使用相同 worker 数。进程树 RSS 每25ms采样，
包含全部 Chrome、GPU helper 和编码器。

| Worker | RenderWeave | HyperFrames | 相对HF | RW RSS | HF RSS | 实际浏览器进程 |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 3,126.631 ms | 8,134.746 ms | 2.60× / 降低61.56% | 477.0 MiB | 614.5 MiB | 1 |
| 2 | 2,679.645 ms | 8,571.491 ms | 3.20× / 降低68.74% | 661.0 MiB | 1,176.3 MiB | 2 |
| 4 | 2,784.662 ms | 9,232.552 ms | 3.32× / 降低69.84% | 1,340.4 MiB | 2,149.4 MiB | 4 |

2 worker相对单worker降低约14.29%墙钟，但RSS增加38.56%。4 worker比2 worker慢3.92%，
RSS却翻倍。该场景最快选择仍是2 worker的独立beginFrame浏览器。

3帧冷启动单worker为1,578.862ms对6,612.293ms，即4.19× / 降低76.12%；RSS为
321.9对503.8MiB。原始数据见[3帧](hyperframes-chrome-backend-1080.json)、
[1 worker](hyperframes-chrome-backend-1080-30f.json)、
[2 worker](hyperframes-chrome-backend-1080-30f-2w-auto.json)和
[4 worker](hyperframes-chrome-backend-1080-30f-4w-auto.json)。

## Screenshot 共享与独立对照

同一项目、30帧、2 worker、显式Screenshot：

| 浏览器所有权 | RenderWeave 墙钟 | 采样 RSS | 浏览器进程 |
|---|---:|---:|---:|
| 单 Chrome / 2页面共享 | 3,135.788 ms | 475.4 MiB | 1 |
| 每worker独立 Chrome | 3,223.013 ms | 649.9 MiB | 2 |

共享模式比独立截图浏览器快约2.78%，采样RSS低26.86%。它比最快的2 worker
beginFrame隔离模式慢约17.02%，但RSS低约28.08%，接近单worker的477MiB，适合优先
控制内存、且页面截图协议已足够准确的负载。HyperFrames列在脚本中仍按其默认渲染
执行器运行，因此不把这组跨协议时间当成同协议等价比较。原始数据见
[共享截图](hyperframes-chrome-backend-1080-30f-2w-shared-screenshot.json)与
[独立截图](hyperframes-chrome-backend-1080-30f-2w-separate-screenshot.json)。

## 并发恢复与失败收敛

- 4页面共享一个Chrome、Screenshot协议：取消后在第17帧边界停止，保留17帧；恢复只启动
  1个Chrome，命中16帧、重捕44帧、修复1个损坏检查点，外部墙钟3.777秒。全缓存编码
  1.253秒，启动0个浏览器，恢复/全缓存成片逐字节一致。
- 4 worker独立beginFrame浏览器：取消后保留19帧，恢复启动4个Chrome，命中18帧、
  重捕42帧并修复1帧，墙钟3.525秒；全缓存编码1.337秒、成片一致。
- 单worker最终复验保留14帧，恢复命中13帧、重捕47帧并修复1帧，墙钟4.385秒；全缓存
  1.345秒。所有共享或隔离路径都保留类型化失败和协作取消语义。
- 原始记录见[单worker](chrome-run-control-1080.json)、
  [4 worker自动隔离](chrome-run-control-1080-4w-auto.json)和
  [4页面共享截图](chrome-run-control-1080-4w-shared-screenshot.json)。

## Doctor 与能力边界

`rweave doctor` 现在分别声明 `shared_screenshot_worker_pool=true` 与
`shared_begin_frame_worker_pool=false`，并报告浏览器版本、是否headless-shell、预期
捕获模式；仍明确 `render_probe_performed=false`。CLI回执新增
`browser_processes_launched` 与 `shared_browser_pool`，因此调用者能验证请求是否真的共享。

仍未实现：在同一Chrome内安全多路复用beginFrame全局时钟；按显存/内存自动决定隔离或
共享、worker数和协议；同一缓存键的跨进程锁/淘汰；分段缓存、浏览器安装和Linux/macOS
压力矩阵。`--chunk-frames` 继续明确拒绝。本轮无模型调用，不新增token收益声明。

复现：

```powershell
python scripts/hyperframes_chrome_backend_benchmark.py --frames 30 --rounds 3 --workers 2
python scripts/hyperframes_chrome_backend_benchmark.py --frames 30 --rounds 3 --workers 2 --capture-mode screenshot
python scripts/hyperframes_chrome_backend_benchmark.py --frames 30 --rounds 3 --workers 2 --capture-mode screenshot --separate-browsers
python scripts/chrome_run_control_probe.py --workers 4 --capture-mode screenshot
```
