# Chrome 实机运行探针

2027-01-02，`rweave doctor --chrome <path> --probe-chrome` 不再只执行版本查询。它启动
所选浏览器、加载内置离线页面、等待页面通过`hf-seek.waitUntil`完成的异步工作、捕获
32×24帧并核对绿色像素。真实输出见
[render-probe JSON](chrome-backend-doctor.render-probe.json)。

本次Chrome for Testing 158.0.8127.107 headless-shell结果：

- `available=true`、`headless_shell=true`、预期及实际 `capture_mode=begin_frame`。
- 探针墙钟1,227ms。
- 页面异步设置后的首像素为`[34,197,94,255]`，`passed=true`，无错误与诊断。
- WebGL2上下文可用；debug扩展报告的vendor为`Google Inc. (NVIDIA)`，renderer为
  `ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 Laptop GPU ... Direct3D11 ...)`，
  `software=false`。
- 未指定`--probe-chrome`时保持无副作用版本探测，`render_probe_performed=false`且
  `render_probe=null`，不会每次doctor都启动浏览器。

探针范围明确写入回执：它验证浏览器可启动、DevTools通信、页面脚本等待、实际捕获协议、
PNG解码、像素交付以及WebGL2上下文/适配器识别；它不是完整PBR画质、性能或任意项目
兼容证明。失败时doctor仍返回
机器可读JSON，包含`passed=false`、耗时与错误，不因运行探针本身崩溃退出。

这补上了安装后的第一条可操作检查：用户可先运行版本/路径探测，再显式运行实机捕获探针，
最后才进入真实项目。它不随包下载Chrome，调用者仍需遵守所选浏览器许可。

复现：

```powershell
rweave doctor --chrome C:/path/chrome-headless-shell.exe --probe-chrome
```
