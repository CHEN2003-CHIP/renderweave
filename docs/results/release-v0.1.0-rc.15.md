# RenderWeave v0.1.0-rc.15 公开发布

2027-01-02，`v0.1.0-rc.15` 由
[Release 工作流 53280197818](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53280197818)
成功发布为 [GitHub prerelease](https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.15)。
标签指向`4c9d8c7`。运行总历时20分32秒，三平台package全部通过完整workspace测试、
release构建与归档上传，Publish job用时23秒。

## 公开资产复验

四份公开文件重新下载后，三份归档均与合并`SHA256SUMS`逐项一致：

| 资产 | 字节 | SHA-256 |
|---|---:|---|
| Linux x86_64 tar.gz | 29,103,311 | `7f48e79a36be7c82200b88952e73b65a9aeade5673c3325d65ca4e40ea78e3c4` |
| macOS aarch64 tar.gz | 25,805,465 | `f32b51bcbb3e1bf3b8b786631fee6739a742c6289a0245260519c2a47dab5ce6` |
| Windows x86_64 ZIP | 29,426,239 | `97a857b6e79686faec31a1a83238499aacefd104dcd5afb15e4d07306e5e9fe7` |
| 合并SHA256SUMS | 333 | `7991e257428862ba4f5d41052d42c3cc3d7ea942f58792011203ad9b46a410d6` |

公开Windows ZIP解压后的`bin/rweave.exe` SHA-256为
`80a8980929b941c48927f629dde69822a60df7f820ca76ac4765e099207cd0e7`。

## 安装包能力实测

**Chrome诊断。** `doctor --probe-chrome`返回`renderweave.doctor.v1`和产品版本0.1.0，
1,107 ms完成异步seek、像素捕获与WebGL2适配器探测。识别Google Chrome for Testing
159.0.8154.112及NVIDIA RTX 4060 ANGLE/D3D11，`software=false`；FFmpeg、libx264与AAC就绪。

**自动重叠规划。** `render-web --help`包含`--overlap-encode`。同一个公开二进制运行
32×24、30fps、180帧、15帧分段探针，并只传入1捕获/1编码worker与2048 MiB预算：
`evidence-auto`选择并实际执行重叠编码，估算峰值1100 MiB，编码worker累计忙碌107 ms，
产出14,567字节MP4，SHA-256为
`70086e0e4bd3cea5a51e5c0c5ad3a2b9d87e532edd783faf860d2e4d294d4adb`，与开发分支高低
预算探针中的成片完全相同。

**过滤SVG颗粒。** 公开二进制用Rust后端把含`feTurbulence` data-URL CSS背景的64×64
HTML渲染为PNG，123 ms完成，无diagnostics。蓝色通道有17个不同取值，范围224–240，
空间标准差3.289637；相同filter在官方Warm Grain的0.15透明度实测为0.487041，Chrome
参考0.490459。公开包中的噪声效果真实存在，未退化为旧版平色背景。

## 本候选进入安装包的能力

- `--overlap-encode`内容寻址分段的捕获/编码重叠，以及内容键竞争、取消与恢复修复；
- `evidence-auto`对至少180帧、多个有效分段和有效内存预算≥1536 MiB的长任务自动选择
  重叠，低预算与短任务保持串行，回执记录选择原因与估算峰值；
- 带具体固有尺寸的过滤SVG背景通过`resvg 0.50`栅格化与有界弱引用缓存恢复程序化颗粒；
- 固定Chrome安装、实机诊断、运行控制、检查点恢复、租约/淘汰、分段缓存与RC14已有能力。

## 阶段结论

RC15让开发分支的三组新能力真正进入用户可下载、可安装、可诊断的包，不再只存在于源码。
本轮没有模型调用或新的墙钟/token实验；性能与自动规划结论继续引用受控矩阵和真实CLI
探针。四项保持能力94、输出质量84、性能与token 85、工程化98，综合90.25%，报告仍约
**90%**。它仍是预发布：容器级阴影、任意Chrome/SVG filter等价、帧依赖捕获、运行中
显存感知重规划、跨平台长片与真实升级稳定窗口仍需继续验证。可推广预计保持4–8周滚动。
