# 固定网络资产

RenderWeave 默认禁止网络。需要读取 HTTPS 脚本、样式、字体或媒体时，安装者必须同时
给出主机允许列表和本地内容缓存目录：

```sh
RW_NETWORK_ALLOW=unpkg.com \
RW_ASSET_CACHE_DIR="$HOME/.cache/renderweave/assets" \
rweave render-web-preview --input project/index.html --output preview.png
```

PowerShell 使用 `$env:RW_NETWORK_ALLOW='unpkg.com'` 与
`$env:RW_ASSET_CACHE_DIR='C:/renderweave-cache'`。允许列表逗号分隔，支持精确主机、
`host:port` 和 `*.example.com` 后缀；协议只接受 HTTP(S)，HTTP 重定向保持关闭。

默认优先读取缓存并验证相邻 SHA-256；`RW_NETWORK_REFRESH=1` 只让当前进程重新获取每个
URL 一次，然后原子发布新内容与摘要。HTTPS 使用系统 NativeTLS 和操作系统根证书。
`rweave doctor` 的 `capabilities.network` 报告这些编译能力，但不会替用户访问外网。

网络策略只授权明确列出的来源，不代表任意网站兼容。跨域模块、服务端渲染、认证、
代理自动配置、重定向策略、缓存容量回收与字体许可仍由调用方和后续发行能力约束。
当前实测覆盖一个 allowlisted HTTPS 经典脚本的获取、执行和二次进程缓存，见
[HTTPS 原始回执](results/https-remote-script.json)。
