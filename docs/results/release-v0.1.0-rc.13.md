# RenderWeave v0.1.0-rc.13 公开发布

2027-01-02，`v0.1.0-rc.13` 由
[Release 工作流 53259159944](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53259159944)
成功发布为 [GitHub prerelease](https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.13)。
标签指向`8cd6b319bdc755a4e931057ed8ac58f7d2fc2338`。

## 三平台作业

Linux、macOS、Windows都先通过完整workspace测试，再构建`rweave`与`rweave-mcp`、
生成平台归档和校验文件；三份上传全部成功后publish job才发布。

| Job | 开始UTC | 完成UTC | 结果 |
|---|---|---|---|
| Package linux | 06:18:18 | 06:26:18 | success |
| Package macos | 06:18:04 | 06:30:45 | success |
| Package windows | 06:18:03 | 06:33:16 | success |
| Publish GitHub release | 06:33:19 | 06:33:41 | success |

run从06:18:00到06:33:41 UTC，结论`success`，没有失败或重跑。

## 公开资产复验

三份公开归档与`SHA256SUMS`重新下载后逐项校验一致：

| 资产 | 字节 | SHA-256 |
|---|---:|---|
| Linux x86_64 tar.gz | 28,913,936 | `3a1acc587bc5fab9b1e7ba79cbfe4a946f0b0911ecfca0fb5141c5a51c2e4d03` |
| macOS aarch64 tar.gz | 25,654,000 | `19337ae8b61cd7683e95ae56db965e149934f432e90b0285f659760111c5f264` |
| Windows x86_64 ZIP | 29,259,951 | `0c30a3504813f1c801449bb28cdbab66fa27d276fdbe35ed749011fdc8c5a263` |
| 合并SHA256SUMS | 333 | `07b0a6091d75e2489c40a7663066cc02660a2bc934a66a9623689a7dc53ac0c0` |

公开Windows ZIP解压后的`bin/rweave.exe` SHA-256为
`83a1baaf5ec99f273cb642e508bc5ef798739828cc060497be1eef42bad7551d`。直接运行它：

- `doctor --probe-chrome`519ms通过，实际协议`begin_frame`；
- WebGL2适配器为NVIDIA RTX 4060 Laptop GPU / ANGLE D3D11，`software=false`；
- 异步seek与像素检查通过，无错误。

公开输出来自[Windows实机doctor](rc13-public-doctor.json)。Linux/macOS已完成测试、构建、
打包与校验，但本机没有在对应系统上执行Chrome实机探针；不把Windows结果外推。

## 本候选包含的用户能力

- 显式Chrome后端、beginFrame/截图协议、共享截图多页面池与进程隔离回退；
- 版本化进度、协作取消、校验PNG检查点、跨进程租约、预算淘汰与独立`cache-prune`；
- 内容寻址H.264分段、局部失效、并发编码和无重编码拼接；
- 证据约束自动worker规划与可执行`doctor --probe-chrome`；
- Chrome用户指南和可运行示例随安装包发布，Chrome二进制仍需调用者按自身许可提供。

RC13是候选安装包，不是稳定`1.0.0`。任意Chrome API、低层帧依赖跳过、Linux/macOS
实机压力矩阵和真实外部项目稳定窗口仍是后续工作。
