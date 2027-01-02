# Chrome 运行时三平台 CI 矩阵

2027-01-02，代码提交 `1a1ba76` 的 GitHub Actions run
[`53264711916`](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53264711916)
全部 **8/8** 成功。新增的 `chrome-runtime` 矩阵在 Ubuntu、Windows 和 macOS 上分别安装
Chromium 162.0.8255.0，构建 release 版 `rweave`，执行
`doctor --probe-chrome`，再用 Chrome 后端从同一夹具捕获一张 32×24 PNG。

## 实测结果

| Runner | Chromium | 捕获协议 | 探针耗时 | WebGL2 适配器 | software |
|---|---|---|---:|---|---|
| Ubuntu x86_64 | 162.0.8255.0 | screenshot | 725 ms | ANGLE / Vulkan 1.3.0 SwiftShader Device (Subzero) | true |
| Windows x86_64 | 162.0.8255.0 | screenshot | 2,538 ms | ANGLE D3D11 / Microsoft Basic Render Driver（WARP） | true |
| macOS aarch64 | 162.0.8255.0 | screenshot | 7,723 ms | ANGLE Metal / Apple Paravirtual device | false |

三套探针都完成浏览器启动、DevTools 连接、页面异步 `hf-seek`、捕获协议执行、PNG
解码、首像素核对及 WebGL2 上下文/适配器读取。首像素均为
`[34, 197, 94, 255]`，`passed=true`，无探针错误。三个提交的 PNG 均为 **134 字节**，
SHA-256 同为
`dd5426c31c4f8437d1196ee14af8d4bc86361fb809fe2bb1bc00c640e28c53ab`；这证明该受控
帧在三套运行环境中的最终 PNG 字节一致。

原始 doctor 回执：

- [Ubuntu x86_64](chrome-runtime-ci-linux-x64.json)
- [Windows x86_64](chrome-runtime-ci-windows-x64.json)
- [macOS aarch64](chrome-runtime-ci-macos-arm64.json)

Chrome 专用 job 没有安装 FFmpeg，因此这些回执中的 `ffmpeg_available=false` 不是回归；
同一 run 的 `Real FFmpeg encode` job 完成真实编码并成功上传 MP4。

## 本阶段修复的部署问题

首轮 Ubuntu job 在 Chromium 自身启动时因受限容器无法建立沙箱而终止。CLI 现显式提供
`--chrome-disable-sandbox`，用于受信任 CI/容器页面；CI 显式传入该开关，普通桌面运行
仍保留沙箱。它只关闭 Chromium 进程沙箱，不改变宿主机其他安全边界。

第二轮 Ubuntu job 已能启动、seek 和截图，但因为没有硬件 GPU，回执如实显示
`webgl2=false`。Linux 参数随后由禁用软件光栅器改为在硬件 ANGLE/EGL 不可用时允许
Chromium 回退到 SwiftShader。最终 Ubuntu 与 Windows 都通过 WebGL2，并分别识别出
SwiftShader 与 WARP。Windows 的早期回执曾把 Microsoft Basic Render Driver 误报为
`software=false`；适配器识别现包含 WARP/Microsoft Basic Render Driver、SwiftShader、
llvmpipe、softpipe、lavapipe 与 swrast，CI 对已知 CPU 适配器强制断言
`software=true`。

矩阵同时运行现有 workspace 测试、Rust 1.101 全目标 Clippy、外部 GSAP 3.15.0 兼容与
真实 FFmpeg 编码 job；8 个 job 全部成功。该提交前，本地 Rust 1.101 Clippy 全 workspace
全目标零告警，`cargo test --workspace --locked -j 1` 的全部单元、集成和文档测试通过。

## 完成度与收益

四维估计更新为能力覆盖 **94%**、输出质量 **83%**、性能与 token **84%**、工程化成熟度
**98%**，等权平均 **89.75%**，报告约 **90%（合理区间 88%–91%）**。

- 能力覆盖增加 1 点：除既有 Windows headless-shell/beginFrame 路径外，现有三平台真实
  Chromium 启动、异步 seek、截图与 WebGL2 适配器读取证据，并验证无硬件环境的回退。
- 工程化增加 1 点：跨平台运行时已成为自动回归门槛，能发现并防止沙箱、软件回退及适配器
  误分类问题回归。
- 输出质量与性能/token 不提高：本轮没有新增成片质量或吞吐对照，也没有模型调用；探针
  耗时受 GitHub runner 冷启动和排队环境影响，只用于可用性诊断，不是速度基准。

受支持长视频性能证据不变：180 帧/6 秒 1080p 对照仍为 7.922 秒对 HyperFrames 15.006
秒（1.89×），RenderWeave 采样 RSS 881 对 1,588 MiB，PSNR 44.76 dB。三平台矩阵证明
运行时安装与基本捕获路径，不代表 Linux/macOS 已达到同一大规模吞吐。

## 边界与下一阶段

矩阵使用 `browser-actions/setup-chrome` 提供的完整 Chromium，`auto` 在三平台都选择
`screenshot`。因此本轮不宣称 beginFrame 已在 Linux/macOS 等价通过，也不把
Apple Paravirtual 或 WARP/SwiftShader 的适配器字段写成物理 GPU 加速证明。探针范围仍是
启动、异步 seek、单帧捕获和上下文发现，不是 PBR 画质、长项目兼容或性能基准；任意
Chrome API、任意网站和跨驱动逐像素等价仍未承诺。

下一阶段优先把固定版本浏览器安装/发现、三平台真实项目长任务、失败恢复与资源采样接入
同一发行门槛，再推进帧依赖级捕获跳过、实时 GPU/内存探测和后台缓存维护。跨平台真实
项目矩阵预计 **1–2 周**，取决于 runner 的 GPU、内存和可用并行容量；整体可推广完成
估计继续滚动为 **4–8 周**。
