# RenderWeave v0.1.0-rc.12 公开发布

2027-01-01，`v0.1.0-rc.12` 由
[Release 工作流 53163103278](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53163103278)
在 attempt 1 成功发布：
[GitHub 预发布](https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.12)。
标签指向 `0393ba3d9161d8dfd5cd3f1fa326c46b136caade`。

## 三平台作业

工作流创建于 2027-01-01 16:04:33 UTC，16:23:44 UTC 完成。Linux、Windows 与 macOS
均先通过完整 workspace 测试，再构建 `rweave` 与 `rweave-mcp`、生成确定性归档并上传；
三份上传全部成功后，发布作业才汇总校验文件并创建预发布。

| 作业 | 开始 UTC | 完成 UTC | 结果 |
|---|---|---|---|
| Linux package | 16:04:36 | 16:12:56 | success |
| Windows package | 16:04:36 | 16:17:35 | success |
| macOS package | 16:14:38 | 16:23:18 | success |
| Publish GitHub release | 16:23:21 | 16:23:43 | success |

macOS 从工作流创建到获得 runner 等待约 10 分钟，随后完成测试、构建和上传，未触发
runner 超时或失败作业重跑。本轮没有 attempt 2，也没有删除或重建标签。

## 公开资产

三份归档均从 GitHub Release 重新下载，并与合并 `SHA256SUMS` 逐项核对一致。

| 资产 | 字节 | SHA-256 |
|---|---:|---|
| Linux x86_64 tar.gz | 27,914,305 | `c154301e67f89ced94501374032aacebcfd3caae8827fc6572713497042cd817` |
| macOS aarch64 tar.gz | 24,697,521 | `bb673d9935551156fb6129aca8fcdcbe465668d31b8be7707ae58e655141de67` |
| Windows x86_64 ZIP | 28,253,971 | `253bd2bce9b075e65b39b19feb0ed2a4f47154f10f9ede2e08a2074175a16516` |

## 公开二进制自检验收

RC12 Windows ZIP 解压后的 `bin/rweave.exe` SHA-256 为
`76f848e924b499b02147964158d004b89ab70629bbfaee3ecabdaa3e4263a8c6`。直接执行这枚
公开二进制：

- 配合本机 FFmpeg 9.1 时，返回 `report_schema=renderweave.doctor.v1`、版本 `0.1.0`、
  `ffmpeg_available=true`、`libx264_available=true`、`aac_available=true`，并报告完整
  渲染、离线媒体和模块能力；
- 指定不存在的 FFmpeg 时，仍成功退出并返回同一 schema，FFmpeg/编码器就绪度为 false，
  同时保留已编译的 Canvas 2D 等能力以及 `package_maps`、
  `remote_mapped_bare_modules` 两项明确不支持边界。

正向原始报告保存在 [rc12-public-doctor.json](rc12-public-doctor.json)。负向结果由同一次
公开二进制验收直接检查关键字段，不复用源码构建产物。

## 边界与进度

RC12 新增的是安装诊断和能力/边界自检，没有修改渲染算法。CLI 包的 2 项二进制单元测试与
15 项集成测试、CLI 严格 Clippy 与三平台 release workspace 测试均通过；全 workspace
all-targets Clippy 仍有既有的测试函数行数告警，未计入通过项。

本轮没有调用语言模型，也没有新增性能或 token 百分比。已有受控媒体矩阵和结构化编辑
token 证据保持不变。管理完成度仍为 **约 99%**；支持范围边界、外部项目验收、稳定发布
与兼容性缺口仍按[进度报告](../progress.md)执行。RC12 是候选安装包，不是稳定 `1.0.0`。
