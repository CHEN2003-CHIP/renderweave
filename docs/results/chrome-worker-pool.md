# Chrome 有界 Worker 池与浏览器诊断

> 本页记录独立浏览器 worker 池阶段。后续候选已加入单浏览器多页面截图池，并对
> beginFrame 自动保持进程隔离；当前实现与对照见
> [共享浏览器池报告](chrome-shared-browser-pool.md)。本页数值保留为该提交的历史证据。

2027-01-02，Chrome 后端新增 `--workers N` 和 `rweave doctor --chrome`。固定 1080p
`path-traced-3d` 的 release 三轮数据表明：2 worker 是本次 GPU 场景的收益拐点，
4 worker 不再提速且显著增加内存。原始证据见
[1 worker 3 帧](hyperframes-chrome-backend-1080.json)、
[1 worker 30 帧](hyperframes-chrome-backend-1080-30f.json)、
[2 worker](hyperframes-chrome-backend-1080-30f-2w.json)、
[4 worker](hyperframes-chrome-backend-1080-30f-4w.json)和
[doctor 输出](chrome-backend-doctor.json)。

## 并发模型

- 主线程先顺序检查已有检查点。全部命中时 `workers_launched=0`，不创建浏览器。
- 缺失帧索引按 worker 编号交错分配。每个 worker 独立启动并复用一份 Chrome、一个页面；
  只有检查点键和捕获参数相同，不共享可变页面状态。
- worker 将各自负责的 PNG 写入唯一索引文件；检查点 sidecar 与原子替换保证同一次运行的
  worker 不会写同一帧。帧完成事件回到主线程，由主线程串行更新进度计数与路径表。
- 任一 worker 返回失败后停止向其余 worker 调度新帧，等待正在合成的一帧和全部进程清理；
  取消标记优先于一般失败传播。
- 浏览器全部退出后才启动单一 FFmpeg；编码器始终按 0…N-1 顺序读取路径，因此 worker 数
  不改变成片帧顺序。标准测试验证 1 与 2 worker 的 H.264 文件逐字节相同，三轮矩阵的
  解码 PSNR 也保持一致。
- 回执记录请求 workers、实际启动数、每个浏览器的启动耗时、并发捕获阶段墙钟以及累计
  seek/screenshot 时间。累计耗时可大于墙钟，这是并行重叠的结果，不能相加速度。

示例：

```powershell
rweave render-web --backend chrome --chrome C:/path/chrome-headless-shell.exe `
  --input project/index.html --output film.mp4 --workers 2 `
  --cache-dir work/chrome-cache --progress-file work/progress.json `
  --cancel-file work/stop
```

默认仍为 `--workers 1`。不同 GPU、分辨率和媒体类型的拐点未知，当前不根据机器型号自动
选择并发数。

## 30 帧受控结果

1920×1080、30 fps、CRF 18。每格三轮并交换 RenderWeave/HyperFrames 先后顺序；两侧使用
相同 worker 数。RSS 是 25 ms 采样的整个进程树，包含全部 Chrome、GPU helper 和 FFmpeg。

| Worker | RenderWeave 墙钟中位 | HyperFrames 墙钟中位 | 相对同 worker HyperFrames | RW 采样 RSS | HF 采样 RSS | 输出大小 RW/HF | 解码 PSNR |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 3,167.161 ms | 7,956.868 ms | 2.51× / 降低 60.20% | 478.7 MiB | 614.8 MiB | 245,007 / 313,303 B | 45.172 dB |
| 2 | 2,642.051 ms | 8,539.226 ms | 3.23× / 降低 69.06% | 659.3 MiB | 1,120.2 MiB | 245,007 / 313,303 B | 45.172 dB |
| 4 | 2,664.599 ms | 8,530.293 ms | 3.20× / 降低 68.76% | 1,354.1 MiB | 2,144.3 MiB | 245,007 / 313,303 B | 45.172 dB |

2 worker 相对单 worker 把 RenderWeave 墙钟降低 16.58%，代价是采样 RSS 增加 37.73%。
4 worker 的 RenderWeave 中位反而比 2 worker 慢 0.85%，RSS 却再增加 105.39%；额外浏览器
没有换来吞吐。HyperFrames 在该短任务上增加 worker 也没有缩短墙钟，进程树内存则明显增长。

3 帧冷启动任务仍使用 1 worker：RenderWeave **1,523.985 ms** 对 HyperFrames
**6,398.019 ms**，即 **4.20× / 降低 76.18%**；采样 RSS 326.2 对 503.4 MiB，输出
42,779 对47,885 B，PNG 直接解码后的成片比较为44.914 dB。短任务不值得为每名 worker
重复支付浏览器启动、显存初始化和首次着色器编译成本。

## 并发取消与恢复

同参数 60 帧故障注入先跑 4 worker，再重复单 worker：

- 4 worker 在观察到约12个完成帧后取消，最终20帧边界停止，保留20个有效 PNG，未发布
  MP4。恢复启动4个浏览器，启动耗时分别998/1013/989/1085 ms；命中19帧、重捕41帧并
  修复1个故意破坏的检查点，外部墙钟3.633秒。
- 随后全缓存编码墙钟1.253秒，`cache_hits=60`、`cache_misses=0`、
  `workers_launched=0`、`chrome_startup_ms=0`。恢复与全缓存成片逐字节相同并通过解码。
- 单 worker 使用相同故障流程，最终保留14帧，恢复命中13帧、重捕47帧、修复1帧，
  外部墙钟4.404秒；全缓存墙钟1.328秒，成片同样一致。
- 详细原始数据见[单 worker 恢复](chrome-run-control-1080.json)与
  [4 worker 恢复](chrome-run-control-1080-4w.json)。

并行取消允许每个已经进入 GPU 合成的 worker 完成当前帧，所以最终帧数可能超过阈值。
这是一次有界收敛，不会无限等待，也不会发布未完成成片。

## 浏览器诊断

`rweave doctor --chrome <path>` 现在把浏览器状态加入原有机器可读报告：

```json
{
  "chrome": {
    "available": true,
    "version": "Google Chrome for Testing 158.0.8127.107",
    "headless_shell": true,
    "expected_capture_mode": "begin_frame",
    "render_probe_performed": false
  }
}
```

它还声明 persistent worker、bounded worker pool、begin-frame、进度/取消和校验检查点均
已编译；明确列出 `segmented_checkpoint_cache=false`、未随包提供 Chrome。该诊断只运行
`--version`并检查路径/文件名，不会启动页面或验证 GPU；真正渲染能力仍由真实浏览器回归和
故障注入证明。

## 尚未完成

- 当前是每 worker 一个独立 Chrome 进程，不是单浏览器多页面池；没有显存预算、浏览器共享
  或基于 GPU/内存压力自动降并发。
- 同一 `cache_dir/key` 只支持单次渲染进程内多 worker 写不同索引；多个 `rweave` 进程
  共享同一键时仍缺文件锁/租约。显式缓存目录没有自动淘汰，`--chunk-frames` 未实现。
- 并行意味着任一 worker 的启动/GPU 错误会中止整个任务，已有有效检查点可恢复；完整
  跨平台压力矩阵和 Linux/macOS 实机行为仍未验证。
- 本轮没有模型调用，不新增 token 收益。

复现：

```powershell
python scripts/hyperframes_chrome_backend_benchmark.py --frames 30 --rounds 3 --workers 1
python scripts/hyperframes_chrome_backend_benchmark.py --frames 30 --rounds 3 --workers 2
python scripts/hyperframes_chrome_backend_benchmark.py --frames 30 --rounds 3 --workers 4
python scripts/chrome_run_control_probe.py --workers 4
target/release/rweave.exe doctor --chrome C:/path/chrome-headless-shell.exe
```
