# Chrome 自动规划读取实时可用内存，并修复共享后台页等待

日期：2027-01-02。环境：Windows x86_64、Chrome for Testing 159.0.8154.112、
NVIDIA RTX 4060 Laptop GPU（ANGLE/D3D11）、FFmpeg 9.1。本轮没有调用语言模型，
不新增 token 收益或渲染速度声明。

## 结果

`--worker-policy evidence-auto`现在先读取一次系统可用内存；Linux 同时读取 control
group 的剩余额度并取较小值。实际规划预算取“调用者预算”和“当时可用内存”的较小值，
再使用原先已验证的 1/2-worker 拐点。手动策略仍完全使用调用者指定值，不受探测影响。

同一 640×360、30 fps、30帧示例使用`--worker-policy evidence-auto`，故意给出
1,048,576 MiB 的调用者预算，并请求两个内容寻址编码段：

| 字段 | 实际回执 |
|---|---:|
| 调用者预算 | 1,048,576 MiB |
| 当时可用内存 | 6,500,429,824 B（6,199 MiB） |
| 有效预算 | 6,199 MiB |
| 探测来源 | `system` |
| 捕获/编码 worker | 2 / 2 |
| 浏览器进程 | 1（共享两页面） |
| 捕获协议 | `screenshot` |
| 端到端时间 | 2,128 ms |
| 成片 | 8,166 B，640×360 H.264，30帧 |
| 成片 SHA-256 | `32dadd4f91e4449edfbfe74e3e1af01a4f0cbb1be2afaa90f485ec59c41fd6f3` |

显式`--chrome-separate-browsers`的另一轮使用2个浏览器进程，输出仍为8,166 B且
SHA-256完全相同。两轮是功能验证，时间分别为2,128和2,286ms；环境状态并非替代对照，
因此不把时间差解释为共享或隔离的性能结论。机器可读回执见
[共享页面](chrome-live-memory-shared.json)与[隔离浏览器](chrome-live-memory-isolated.json)。

纯规划逻辑测试覆盖了阈值变化：90帧/两编码段、调用者预算2048 MiB时，600 MiB快照
把捕获并发从2降为1而保留2个编码 worker；300 MiB时降为1/1；调用者只给512 MiB时，
即使机器报告8 GiB可用，也保持调用者的512 MiB上限。这些是确定性阈值证据，不冒充
低内存机器的真实性能测试。

## 同时发现并修复的共享浏览器阻塞

首次真实共享页面运行没有产生成片：后台页面以18万毫秒超时，错误为
`Chrome command timed out after 180001 ms: Runtime.evaluate`。检查点显示一个页面完成
15个奇数帧，另一个页面在首帧前停住。根因是截图前的双重
`requestAnimationFrame` 等待：共享 Chrome 会把部分 page target 放到后台，后台页面
不会收到动画帧，而`Page.captureScreenshot`本身仍能刷新并捕获该目标。

修复后，只有`document.visibilityState === 'visible'`的页面等待两帧；后台目标直接进入
截图刷新。同一共享命令随后在2,128ms内完成30帧，未出现诊断错误；恢复后的共享与
隔离输出逐字节相同。可见页面保留原有动画帧收尾语义，其他捕获协议不变。

## 边界

- 内存值是规划时的短时快照，不是预留。其他进程随后分配内存时不会自动重新规划或
  改变正在运行的 worker 数。
- 本轮只在 Windows 主机取得真实回执；Linux cgroup 分支复用了跨平台内存库的只读查询，
  仍需 Linux 容器及 macOS runner 的实机矩阵证据。
- 只观察系统/容器 RAM，不读取 VRAM，也不据此自动切换 Chrome 协议或浏览器所有权。
- 本轮验证一个共享两页面夹具和一个 CLI 回归范围，不能外推为所有长视频、所有 GPU
  驱动或所有后台页面均无死锁。

## 复现

```powershell
cargo test -p renderweave-chrome --features provision --lib
cargo test -p renderweave-cli --tests

cargo run --release -p renderweave-cli -- render-web `
  --backend chrome --input examples/chrome-backend/index.html `
  --output work/demo.mp4 --width 640 --height 360 --fps 30 --frames 30 `
  --chunk-frames 15 --worker-policy evidence-auto `
  --memory-budget-mb 1048576 --cache-dir work/chrome-live-memory/cache
```

在回执的`worker_plan`中检查`available_memory_bytes`、`effective_memory_budget_mb`和
`memory_source`；再加`--chrome-separate-browsers`可验证隔离路径。

本轮还实际运行了2项需要本机 Chrome/FFmpeg 的已忽略集成测试，均通过：持久页面异步
seek、诊断保留、单/双 worker 共享浏览器输出逐字节一致。
