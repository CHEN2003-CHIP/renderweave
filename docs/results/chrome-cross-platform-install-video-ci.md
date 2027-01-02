# 固定浏览器安装的跨平台修复与真实成片矩阵

日期：2027-01-02。本轮把 Chrome 固定版本安装器和 Chrome 加速后端放进同一条三平台
CI 路径：从官方归档安装浏览器，运行实机 doctor/WebGL2 探针，再分别渲染共享浏览器、
隔离浏览器的30帧成片，最后用3帧任务检查实时内存自动规划。本轮没有调用语言模型，
不新增渲染速度或 token 收益声明。

## Linux/macOS 安装失败根因

上一候选的安装器要求每个归档包含`<version>.manifest`或根目录`VERSION`。Windows官方
归档包含`VERSION`，但检查 Chrome for Testing 159.0.8154.112 的官方 Linux 归档可见
309个条目中没有`VERSION`，只有正确位于`chrome-linux64/chrome`的可执行文件。因此
Linux在发布安装前校验处失败；同一假设不适用于所有平台。

安装器现在保留两项检查：`VERSION`存在时必须与请求精确匹配；随后在所有平台实际执行
暂存二进制的`--version`，输出必须含完整版本号，不能用前缀或子串通过。验证成功后才
写入完成标记并原子发布目录。Windows使用新release的在线安装实测完成：159.0.8154.112、
归档218,390,088 B、SHA-256
`15213afbf51b58d415731ad42d53fac7e2151b534c4325c2b14c5899e9ca9f31`，回执见
[Windows在线安装](chrome-provisioning-executable-version-windows.json)。

## 三平台真实成片门槛

流水线不再依赖只支持x64的第三方Chrome安装动作或只支持macOS x64的FFmpeg动作。它用
RenderWeave自己的固定安装器获取当前架构的 Stable浏览器，用Ubuntu apt、Windows
Chocolatey和macOS Homebrew安装本机FFmpeg，然后执行：

1. `doctor --probe-chrome`：启动刚安装的浏览器，等待异步seek，验证截图像素和WebGL2。
2. `render-web --workers 2 --chunk-frames 15 --encode-workers 2`：160×90、30帧、
   强制共享Chrome两个页面；断言1个浏览器进程、30个捕获、2个编码段。
3. 同参数加`--chrome-separate-browsers`：断言2个浏览器进程，并要求两个MP4逐字节相同。
4. 3帧`--worker-policy evidence-auto --memory-budget-mb 4096`：断言真实可用内存字节、
   有效预算不超过调用者上限、短任务选1个捕获worker与2个编码worker。

最终 run [`53271755593`](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53271755593)
在提交`218e8a1`上整体成功。Ubuntu、macOS arm64与Windows的Chrome job中，FFmpeg安装、
release构建、`Real Chrome doctor, capture and video probes`和证据上传全部成功，没有
跳过产品断言。三个job上传的归档分别为：

- Ubuntu：`chrome-runtime-ubuntu-latest`，93.9 KB，ZIP摘要
  `sha256:228aaad5d6e6d3c1ab2ff0eefd46917f1e47284e03e3caebc0b66b793f6b3f1b`。
- macOS arm64：`chrome-runtime-macos-15`，94.1 KB，ZIP摘要
  `sha256:898b459306235c564b39d55a8c8f81ff395d66d32b27874e64d8db50c3b2f8b9`。
- Windows：`chrome-runtime-windows-latest`，94.1 KB，ZIP摘要
  `sha256:983e092b1808931c1738fa657801c9d62b0e0c35e17245f79367df0bdf39dc4f`。

这些归档包含每平台安装回执、doctor、预览、共享/隔离成片回执与自动规划回执。CI只在
每个job内比较MP4字节，三个操作系统不互相要求H.264字节一致，因为FFmpeg构建可能不同。

提交`d2b2d92`的 run [`53270737376`](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53270737376)
先在Ubuntu与Windows证明了安装器修复和上述全部成片断言；该run的macOS job在第三方
`setup-chrome`动作中失败，错误为`Unsupported architecture (only x64 is supported)`，
尚未进入RenderWeave代码。最终流水线移除了该动作和x64-only FFmpeg动作。

## 边界与下一步

- CI证明三个runner上的当前Stable归档可安装、可启动并完成短夹具；不固定runner随时间的
  Stable版本，不把它当成长期可回放性能基准。受控版本与摘要仍由显式`--version`和
  `--sha256`提供。
- 160×90/30帧用于证明共享页、并发分段编码、实时内存字段和确定性，不用于宣称大视频
  吞吐。现有1080p/6秒结果继续按各自报告解释。
- Linux/macOS长视频、故障注入和稳定窗口仍是发布1.0前的开放项；帧依赖级捕获跳过也尚未
  实现。综合分维持能力94、质量83、性能与token 84、工程98，约90%。
