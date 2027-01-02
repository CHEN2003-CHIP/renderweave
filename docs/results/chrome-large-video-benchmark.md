# Chrome 后端 6 秒 1080p 持续负载对照

2027-01-02，在固定 `path-traced-3d` 默认raster场景上把窗口从30帧扩大到项目完整的
6秒、180帧，以检查早期短任务收益是否随持续负载衰减。原始证据见
[180帧矩阵JSON](hyperframes-chrome-backend-1080-180f-2w-auto.json)。

两侧均为1920×1080、30fps、180帧、2 worker、CRF18；每轮交换先后顺序，共三轮。
RenderWeave的自动捕获协议解析为两个独立beginFrame Chrome；HyperFrames使用其默认
浏览器执行器和2 worker。外部墙钟包含启动、捕获、编码和发布，RSS每25ms采样整个
进程树。

| 指标 | RenderWeave Chrome | HyperFrames 0.10.81 | 结果 |
|---|---:|---:|---:|
| 外部墙钟中位 | 7,922.287 ms | 15,005.715 ms | **1.894× / 降低47.21%** |
| 三轮墙钟 | 8,664.3 / 7,906.7 / 7,922.3 ms | 15,800.2 / 15,005.7 / 14,790.6 ms | 双方三轮稳定 |
| 采样峰值RSS中位 | 881.387 MiB | 1,587.742 MiB | **降低44.49%** |
| 成片中位 | 1,726,704 B | 2,215,284 B | **小22.05%** |
| 三轮解码帧比较 | PSNR 44.759 dB | 参考 | 平均RGB差0.881 |

RenderWeave首轮内部回执为检查点键164ms、2浏览器启动675ms、捕获阶段5,875ms、
编码阶段2,413ms；累计seek 1,143ms/截图8,515ms可超过捕获墙钟，因为两个worker重叠。
PNG载荷约94.07MB。与之前30帧2 worker的3.20×相比，180帧的端到端优势回落到1.89×，
说明长任务相对收益会随固定开销摊薄而下降；但仍同时减少约47%墙钟、44%采样RSS和
22%文件体积，未出现大视频收益消失。

这些数字只覆盖该项目的默认raster模式、无音频H.264和当前主机，不代表可选path-tracing
采样模式、任意长片、媒体密集项目或跨机器结果。HyperFrames的编码封装设定没有与本
实现证明完全相同，因此文件体积不单独归因为编码器优势。本轮没有模型调用，不新增
token收益声明。

复现：

```powershell
cargo build --release -p renderweave-cli
python scripts/hyperframes_chrome_backend_benchmark.py --frames 180 --rounds 3 --workers 2
```
