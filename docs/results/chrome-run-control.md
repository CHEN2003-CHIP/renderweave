# Chrome 运行控制、检查点与恢复

2027-01-02，Chrome 后端从“可捕获和编码”推进到可协作停止、观察和恢复。真实故障
注入使用固定 `path-traced-3d` 项目、1920×1080、30 fps、60 帧和 release 二进制，
原始结果见 [故障注入 JSON](chrome-run-control-1080.json)。

## 运行合同

- 进度文件使用 `renderweave.chrome-render-progress.v1`，包含 state、phase、
  `frames_total/frames_ready`、命中/重捕、修复数、检查点键、键计算耗时、缓存/取消
  路径、墙钟和结构化 detail。更新通过同目录临时文件替换，失败状态保留最后计数和错误。
- `cancel_file` 在每次捕获前、启动浏览器前和编码器读取每帧前检查。它采用协作取消：
  已进入 GPU 合成的一帧允许完成；若取消发生在最后一帧已交给 FFmpeg 之后，最终编码
  尾部可能正常发布。本次实测在观察到第 13 帧后写标记，最终保留第 14 帧并停止。
- `cache_dir/chrome-png-v1/<key>/` 为每帧保存原始 PNG 与
  `renderweave.chrome-png-checkpoint.v1 sha256:<hex>` sidecar。读取时同时验证摘要和
  IHDR 尺寸；缺失、损坏或尺寸不符的条目被删除并重捕，其他权限/I/O 错误作为带路径
  的类型化失败返回。
- 检查点键覆盖操作系统与架构、宽高、fps、捕获协议、额外浏览器参数、浏览器可执行文件
  摘要和入口所在本地项目树的路径/内容。输出、缓存、进度和取消文件从树摘要中排除，
  因此运行控制自身的写入不会使键漂移。修改入口模块或本地资产会改变键，不误用旧帧。
- 检查点全部命中时不会启动 Chrome。恢复时只启动一次浏览器，已有有效帧直接复用，
  第一次缺失或损坏的帧继续捕获。

CLI 已支持：

```powershell
rweave render-web --backend chrome --chrome C:/path/chrome-headless-shell.exe `
  --input project/index.html --output film.mp4 --width 1920 --height 1080 `
  --fps 30 --frames 60 --cache-dir work/chrome-cache `
  --progress-file work/progress.json --cancel-file work/stop
```

删除或移走 `stop` 后以相同参数重跑即可恢复。`--chunk-frames` 仍未实现，CLI 会明确
拒绝，不会静默忽略。

## 真实故障注入

1. 首次运行在进度文件报告 13 个已完成帧后写入取消标记。进程在约 1.987 秒后退出，
   最终进度为 `state=cancelled`、`frames_ready=14`，未发布 MP4，检查点目录保留
   14 个 PNG。
2. 把第 0 帧 PNG 覆盖为垃圾字节，保留其余 13 帧和 sidecar，然后删除取消标记。
3. 恢复运行外部墙钟 4,385 ms。回执为检查点键 163 ms、Chrome 启动 502 ms、
   `cache_hits=13`、`cache_misses=47`、`checkpoint_repairs=1`；编码阶段 1,000 ms，
   完整进度为 `state=completed`、`frames_ready=60`。
4. 立即以同一缓存再编码一次。外部墙钟 1,345 ms，回执
   `cache_hits=60/cache_misses=0/chrome_startup_ms=0`，检查点键 170 ms、编码
   1,032 ms。目录最终包含 60 个 PNG 和 60 份摘要。
5. 恢复成片与全缓存成片 SHA-256 都是
   `5662dacf42703771084736d9ed9a8a172a8ff31f8df8fcec065c27e72d6b9450`，两者
   均通过 FFmpeg 完整解码。

这里的 13/47 和 1 次修复来自真实损坏，不是 mock。全缓存重跑仍会重新计算内容键并对
60 帧做摘要、PNG 结构和编码工作；它证明可以完全跳过浏览器和 GPU，不代表零成本。

## 当前边界与下一步

- 恢复以单写者使用同一 `cache_dir/key` 为前提；并发 worker 写入同一键的锁与租约尚未
  实现。显式缓存目录目前不自动淘汰，长片磁盘预算需要调用者管理，后续要加入带上限的
  LRU 与分段清单。
- 键保证本地项目树和浏览器二进制身份一致，但不能证明未固定的远程资源、GPU 驱动或
  其他机器上的像素完全一致。跨机器共享检查点前仍需固定依赖与 GPU profile。
- 进度和取消仍然挂在单执行器上；页面/浏览器池、并发背压、浏览器发现/安装以及
  Linux/macOS 实机矩阵是下一阶段。
- 本轮没有模型调用，不新增 token 收益声明。运行控制使故障后只需重捕缺失帧：本次
  13 个有效帧直接复用，47 个缺失帧重捕，另有 1 个损坏帧被修复后重捕。

复现命令：

```powershell
cargo build --release -p renderweave-cli
python scripts/chrome_run_control_probe.py
cargo test -p renderweave-chrome --lib
```
