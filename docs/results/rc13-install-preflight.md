# `v0.1.0-rc.13-local` 安装预检

2027-01-02，对下一候选的Windows x86_64本地归档执行安装预检。标签后缀`-local`
明确表示这是本地构建，不是推送标签或GitHub公开发布。三平台公开发布仍需完整CI runner
矩阵，本报告不把Windows结果外推到Linux/macOS。

归档为`renderweave-v0.1.0-rc.13-local-windows-x86_64.zip`，29,173,974 B，SHA-256
`51f228325c336425955f1b04ceebac22c7465270471187d6f5c0a400a00e44a8`。
归档内新增Chrome后端用户指南、发布规则和`examples/chrome-backend/`，同时保留原Rust
示例、安装文档、许可证、第三方声明、逐文件manifest与校验文件。

解压归档而不是使用源码构建二进制：

- 归档内`bin/rweave.exe`为37,265,408 B，SHA-256
  `a3d66176cd7ed6b1cd2a66daea6851aafdbf75a0f6938f77096e5cca9e787378`，
  与manifest一致。
- 直接运行`doctor --probe-chrome`成功；实际协议`begin_frame`，640ms完成，WebGL2
  适配器为NVIDIA RTX 4060 Laptop GPU / ANGLE D3D11，`software=false`，像素检查通过。
- 使用归档内`examples/chrome-backend/index.html`运行60帧320×180示例；
  `evidence-auto`在2048MiB预算下选择2捕获worker、1编码worker（未分段），输出
  6,709 B H.264并通过FFmpeg完整解码。
- `rweave-mcp`也在归档与manifest中；本预检未重新执行MCP协议测试。

原始输出见[安装包doctor](rc13-preflight-doctor.json)与
[安装包渲染回执](rc13-preflight-render.json)。安装包仍不包含Chrome，用户需要提供
受支持浏览器并遵守其许可；本地归档不替代三平台公开Release。
