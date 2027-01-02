# RenderWeave v0.1.0-rc.16 公开发布

2027-01-02，`v0.1.0-rc.16` 由
[Release 工作流 53289430878](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53289430878)
成功发布为 [GitHub prerelease](https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.16)。
标签指向`9e8b0a4`。

## 基础设施故障与标准恢复

attempt 1中Linux与Windows完整测试、构建和归档成功；macOS hosted runner多次分配失败，
GitHub将其标为`cancelled`，缺少第三份artifact使publish跳过并出现GitHub内部服务器错误。
没有删除或移动标签，也没有发布新RC；使用标准`rerun-failed-jobs`只重跑失败作业。

attempt 2保留Linux/Windows成功归档，只重新执行macOS与publish：macOS完整release tests
3分钟内通过，冷LTO构建及打包在11:42:35 UTC成功；publish在11:42:48 UTC成功。最终run
结论`success`、`run_attempt=2`。从首次触发的11:13:48到最终完成11:42:49约29分钟，其中
包含外部runner等待/失败与重跑，不是产品渲染时间。

## 公开资产复验

四份公开文件重新下载后，三份归档均与合并`SHA256SUMS`逐项一致：

| 资产 | 字节 | SHA-256 |
|---|---:|---|
| Linux x86_64 tar.gz | 29,113,481 | `3dcf849e39e364cfe61e017574422d2996df4911be335af3dfbd4677d990b592` |
| macOS aarch64 tar.gz | 25,816,098 | `8d1557647904e08a04e932fa2c10fa804cfa58ff97a142526cd0818c28c5c590` |
| Windows x86_64 ZIP | 29,440,484 | `a88cb3482f692b7879ec8daf71f86e7308774139e140fb9445f89232a7954975` |
| 合并SHA256SUMS | 333 | `669cf6fb36860a5b5faf4f8864528209325f52b186bf291eb6846c4ccc550805` |

公开Windows ZIP解压后的`bin/rweave.exe` SHA-256为
`0dea7009528a4b2040ca3cab09eea7943227275e3dc1db8d834584daec068136`。

## 公开安装包能力实测

**Chrome诊断。** `doctor --probe-chrome`返回`renderweave.doctor.v1`和产品版本0.1.0，
1,093 ms完成实机探测。识别Chrome for Testing 159.0.8154.112与RTX 4060 ANGLE/D3D11，
`software=false`；FFmpeg、libx264、AAC均就绪。

**容器阴影。** 公开二进制的Rust预览与同包Chrome后端在固定192×144贴纸夹具上比较，
整帧PSNR 28.771293dB、MAE 0.896135、阴影带MAE 0.608413；主体、原贴纸与偏移阴影的
RGB样本分别为`[255,255,255]`、`[0,87,255]`、`[155,189,255]`，与Chrome一致。

**RSS自适应。** 64×36、180帧强制1 MiB高水位运行记录捕获downshift 1次、编码downshift
1次，最小捕获/编码并发都为1；334次样本观察到峰值709,890,048 B / 14进程。输出14,711
字节，SHA-256为`52a0528c…ae3e7`，与开发探针基线一致。

**RSS硬上限。** 640×360、180帧设置64 MiB上限后，在533,278,720 B时以退出码1收尾；
没有输出文件，进度终态`failed`，detail包含实际观测值与上限。

## 本候选进入安装包的能力

- 容器级单节点CSS `drop-shadow`，移除会裁剪源内容的重复Vello filter region clip；
- 每25 ms产品内进程树RSS回执，覆盖Rust、Chrome与FFmpeg子孙进程；
- `--max-rss-mb`显式协作上限、类型化`MemoryLimitExceeded`、失败进度与无半成品；
- `--rss-high-water-mb`驱动捕获与分段编码两侧运行中降载及80%滞回恢复；
- RC15已有的Chrome安装、重叠编码、自动规划、过滤SVG颗粒、恢复、缓存与诊断。

## 阶段结论

RC16让近期Web filter、资源观测和运行中控制能力进入可下载安装包。多节点filter链、
非均匀模糊、backdrop filter、任意SVG filter、VRAM读取、帧依赖捕获及暂停后立即释放
Chrome内存仍是边界。本轮没有模型调用或新的墙钟/token实验，综合保持能力97、输出质量
85、性能与token 85、工程化99，等权91.5%，报告约**92%**。初步可推广预计仍为4–8周滚动。
