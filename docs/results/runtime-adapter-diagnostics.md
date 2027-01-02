# Rust Web Runtime 结构化适配器诊断

2027-01-02，Rust Web Runtime 的CLI预览、视频与完成进度回执增加
`adapter_diagnostics`，合同为 `renderweave.web-diagnostics.v1`；MCP在存在发现或链接
WebGL绘制时附带同一对象，普通干净回执保持原紧凑大小。原有`diagnostics`字符串数组
保留，因此已有调用方无需迁移。字段与稳定代码见
[运行时诊断指南](../runtime-diagnostics.md)。

## 默认路径与显式GPU路径

新增可复现夹具 `fixtures/web/runtime-diagnostics.html`，包含一个离线渲染时会跳过的
远程经典脚本和一个真实链接、绘制三角形的 WebGL 程序。使用开发 debug 二进制在64×64
画布运行 `render-web-preview`：

| 运行 | 兼容性发现 | WebGL路径计数 | 输出 |
|---|---|---|---|
| 默认 | `remote_classic_script_skipped=1`，要求浏览器回退 | 绘制1、GPU 0、CPU回退1，原因`gpu_path_opt_in_disabled=1`，未归类0 | 519字节PNG |
| `RW_GPU_FRAGMENTS=1` | 同上 | 绘制1、GPU 1、CPU回退0，未归类0 | 519字节PNG |

两次预览的`pixel_hash_fnv64`均为`6a62131007ad3f25`，PNG SHA-256均为
`abdc5950e8f35bb7992cbc26669081a2c9af520fcf44abec521b185fc789f571`。这条夹具证明计数
与实际路径一致，且CPU参考和显式GPU路径在此绘制上输出相同；debug耗时受冷启动和GPU
初始化影响，本轮不将它作为性能收益。

原始回执见[默认预览](runtime-diagnostics-preview.json)、
[显式GPU预览](runtime-diagnostics-preview-gpu.json)与
[输出哈希](runtime-diagnostics-hashes.json)。

## 双worker视频与进度快照

`render-web --backend rust`使用2个worker、64×64、10 fps、3帧。两个worker各初始化一个
页面并完成一次GLSL绘制；每个页面都发现同一条远程脚本警告，但回执按代码和消息去重，
因此`total_events=1`、`remote_classic_script_skipped=1`、`requires_browser_fallback=true`，
WebGL计数器则累加为`attempted_glsl_draws=2`、`cpu_fallback_draws=2`、
`unclassified_glsl_draws=0`。输出MP4为2,183字节，SHA-256为
`c24edcc0cda9b53d45342ab45dc8a14d79417dc455a0621712b215f58d2c39b5`。

原始回执见[双worker视频](runtime-diagnostics-video.json)。完成后写出的进度文件同样
保留schema、requires标记、发现数量与WebGL计数，见
[完成进度JSON](runtime-diagnostics-progress.json)。完整artifact缓存命中没有重新初始化
页面，回执明确给出`evaluated=false`、`total_events=0`；CLI回归对此作了断言，避免把
未检查误当成无差距。

## 回归与边界

- `renderweave-web`库单元测试**56/56**，包含256条事件边界、完整counts保留及GPU/CPU/
  未归类路径计数测试；
- Web Runtime headless回归**83/83**，覆盖远程脚本/图片结构化发现、真实GLSL绘制的路径
  分类和既有像素结果；
- CLI集成测试**15/15**，视频用例额外断言新字段、worker聚合与artifact缓存未求值语义；
- MCP协议测试**3/3**，普通无发现回执不追加诊断字段以保持既有token测量体积；受影响
  三个crate全目标严格Clippy通过；
- 测试首次并行构建曾因本机Windows提交内存不足触发`os error 1455`，单并发重试后完整
  通过；这是构建资源限制，不是产品行为失败。

本轮关闭开放项中的“结构化适配器回退诊断”：已有脚本跳过、图片来源和WebGL路径现在可
机器查询，且未知/失败路径不会被伪装成CPU回退。持久化遥测sink、VRAM读数、通用编码器
故障恢复和像素级捕获依赖图仍未完成；Chrome后端继续使用既有字符串诊断。没有新模型
调用、受控墙钟或token实验，四维保持能力97、输出质量85、性能与token 85、工程化99，
等权91.5%，报告约**92%**。
