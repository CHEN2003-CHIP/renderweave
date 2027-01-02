# RenderWeave v0.1.0-rc.14 公开发布

2027-01-02，`v0.1.0-rc.14` 由
[Release 工作流 53272814270](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53272814270)
成功发布为 [GitHub prerelease](https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.14)。
标签指向`ef5b5525e8d2f8121e1d045f75d4bba48897b756`。

## 流水线与公开资产

Linux、macOS 和 Windows 三个 package job 均先运行完整 workspace 测试，再构建
`rweave` 与 `rweave-mcp`、生成平台归档和逐包摘要。三份归档上传全部成功后，Publish
job才创建带合并`SHA256SUMS`的prerelease。运行结论为`success`，总历时21分48秒，
Publish job用时26秒；Linux、macOS、Windows作业分别在08:42:27、08:49:23、08:54:38 UTC
完成，发布在08:55:07 UTC完成。

四份公开文件重新下载后，三份归档均与公开`SHA256SUMS`逐项一致：

| 资产 | 字节 | SHA-256 |
|---|---:|---|
| Linux x86_64 tar.gz | 29,080,238 | `11039f732cc6d86293864d3c4981d13e5e0178c90e6b4d5ec180d21af79753ef` |
| macOS aarch64 tar.gz | 25,778,603 | `d71d1c41ec11ebbb979d30e13285891ec192ae19cd011f2660e718f5ed35d200` |
| Windows x86_64 ZIP | 29,394,613 | `6c7582171d1bcc06a0fd0c5812bb499d5035793229e1f1db2e6e4db0ef0b3326` |
| 合并SHA256SUMS | 333 | `c4082d15ea378261fe4484aad8bbf5a01a29ce5a8b2d3a386daa48cf6affc6b4` |

下载地址为
`https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.14`。这一步证明用户
能够取得安装包并识别包是否被完整传输；它不替代安装、升级、恢复和真实项目的长期验证。

## 安装包实机复验

公开Windows ZIP解压后的`bin/rweave.exe` SHA-256为
`02992f295f05581657ab89a74264807114630a13c0e93a7b069ee25522e11951`。归档包含两个
产品二进制、安装与发布说明、Chrome/网络指南、`poster.html`、Chrome示例和import-map
示例。

解压后的产品二进制直接运行`doctor --probe-chrome`，退出码为0：

- 发现固定目录中的Google Chrome for Testing 159.0.8154.112；
- 实际探针1,046 ms通过，异步seek与`[34,197,94,255]`像素捕获成功；
- WebGL2报告NVIDIA GeForce RTX 4060 Laptop GPU的ANGLE/D3D11适配器，`software=false`；
- FFmpeg 9.1、libx264与AAC就绪，报告结构与已知能力边界保持`renderweave.doctor.v1`。

同一个公开二进制继续渲染包内`examples/poster.html`，160×100、10 fps、10帧任务以162 ms
成功退出，产出2,501字节H.264 MP4，SHA-256为
`a121d083156d39b60212b423a6e1d399ed9d73e5e980fc8cd6f34c88d1845ce2`。FFprobe完整解码
确认编码为H.264、分辨率为160×100、实际帧数为10。

## 本候选包含的用户能力

- 固定版本、校验后原子安装Chrome for Testing的安装器，归档通过三平台真实成片CI；
- `evidence-auto`启动时读取可用内存，Linux同时约束于control group剩余额度；
- 修复共享Screenshot后台页不接收动画帧导致的等待，30帧共享/隔离成片逐字节一致；
- RC13已有的Chrome后端、worker池、进度取消、检查点恢复、租约淘汰、分段缓存、自动规划、
  实机诊断、用户指南与示例继续保留；
- Chrome二进制仍由用户按自身许可通过产品安装器取得，不重新打进RenderWeave归档。

本轮只补齐公开安装交付和对应证据，没有模型调用或新的受控吞吐实验。能力覆盖、输出
质量、性能与token、工程化成熟度仍为94、83、84、98，等权综合约90%。`v0.1.0-rc.14`
可以让用户安装、诊断并在已声明支持范围内完成项目，但仍是预发布；任意Chrome/HyperFrames
项目等价、帧依赖级跳过、GPU/VRAM探测、运行中重规划、跨平台长片压力以及真实项目升级
稳定窗口仍未完成。受支持范围的初步可推广估计保持4–8周，后续按验证结果滚动更新。
