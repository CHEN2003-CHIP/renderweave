# Chrome渲染进程树RSS产品内观测

2027-01-02，Chrome视频执行的每次成功渲染都会启动一个低频RSS采样线程，记录当前
`rweave`进程及其全部子孙进程的常驻内存峰值。此前只有外部Python基准使用psutil采样，
产品自身回执只有静态估算，用户无法从实际渲染结果核对内存。

## 回执合同

采样间隔为25 ms，只刷新进程关系和memory字段，不抓取CPU、磁盘、环境变量或任务线程。
每次渲染从执行主体前开始，到结果或错误收束前停止。成功结果新增：

- `peak_process_tree_rss_bytes`：采到的最大进程树RSS字节数；采样线程无法启动时为`null`；
- `peak_process_tree_rss_mib`：CLI提供的向上取整MiB便利字段；
- `peak_process_tree_process_count`：达到RSS峰值时的进程数，包括Rust主进程、Chrome页面/
  GPU/utility子进程和FFmpeg子进程；
- `memory_samples`：有效样本数；没有样本时为0，不把采样失败写成0字节。

采样是观测值，不是内存预留，也不是显存探测。25 ms窗口可能漏掉更短峰值，跨平台
进程父子关系也受操作系统报告影响；因此它适合定位和趋势比较，不替代操作系统级审计。

## 真实交叉验证

固定32×24、30fps、180帧、15帧分段、`evidence-auto --memory-budget-mb 2048`，使用
Windows release二进制SHA-256
`abc961a2612e6c705cfc790abc592ce3f4593e9160faf5d9d27676fcb0f10cfc`和公开安装的
Chrome for Testing 159.0.8154.112。

| 观测者 | 峰值RSS | 峰值时进程数 | 有效样本 |
|---|---:|---:|---:|
| 产品内置采样 | 718,737,408 B / 686 MiB | 15 | 175 |
| 外部psutil | 718,700,544 B / 685.406 MiB | 15 | 132 |

内置值比外部值高36,864 B，约0.005%；两者都观察到15个进程。该任务还实际选择并执行
重叠编码，编码worker忙碌104 ms、总回执6,036 ms。原始机器回执与二/浏览器哈希见
[采样交叉验证JSON](chrome-rss-sampler.json)。

复现：

```powershell
python scripts/chrome_rss_sampler_probe.py `
  --cli target/release/rweave.exe `
  --chrome C:/path/to/chrome.exe
```

## 协作式RSS上限

`--max-rss-mb N`为Chrome渲染设置进程树RSS上限。采样线程发现实际值超过上限后写入该
运行的取消标记；现有捕获与编码检查点会协作停止，公共入口最终返回带`limit_bytes`和
`observed_bytes`的`MemoryLimitExceeded`，删除任何已形成输出，进度终态为`failed`。
这是有采样间隔的协作保护，不是操作系统硬限制；超限后仍可能完成当前在途截图或编码块。

真实低/高上限探针绑定同一开发二进制；原始回执见[上限探针JSON](chrome-rss-limit.json)：

- 640×360、180帧、64 MiB上限：采样到509,698,048 B时触发，退出码1、0帧就绪、输出
  不存在，进度携带具体观测值与上限；
- 64×36、180帧、2048 MiB上限：正常发布，峰值732,405,760 B / 699 MiB / 15进程，
  203次样本，`rss_limit_enforced=true`。

上限只在显式传入时启用，不改变默认渲染，也不把规划用的`--memory-budget-mb`静默变成
硬限制。用户已有取消文件时复用该文件；没有时使用临时内部标记并在结束时清理。

## 回归与阶段结论

Chrome库**11/11**、CLI单元**2/2**与两包全目标严格Clippy通过。新增
`process_tree_sampler_records_current_process`确认当前进程可被采样且峰值非零；真实
Chrome/FFmpeg探针确认不止测到Rust主进程。

本阶段增加观测合同与可选协作上限，没有用采样值动态改变worker数量，也没有完成
降载后恢复、VRAM读取或后台自适应。工程化成熟度从98升至99、能力覆盖从94升至95；
输出质量85、性能与token 85保持，等权91.0%，报告约**91%**。本轮无模型调用，没有新
吞吐或token结论；下一步是以运行中样本驱动降载/恢复，并继续帧依赖捕获。
可推广预计仍为4–8周滚动。
