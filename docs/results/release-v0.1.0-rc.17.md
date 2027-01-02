# RenderWeave v0.1.0-rc.17 公开发布

2027-01-02，`v0.1.0-rc.17` 由
[Release 工作流 53295362386](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53295362386)
成功发布为 [GitHub prerelease](https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.17)。
标签指向`4211a31`。

## 外部 runner 故障与标准恢复

attempt 1中Linux与Windows的完整测试、构建、归档均成功；macOS作业没有取得runner，
`runner_name`为空且没有任何执行步骤，GitHub将其标为`cancelled`。缺少第三份artifact使
publish跳过，整次run以`failure`结束。

没有移动标签或发布新RC；使用标准`rerun-failed-jobs`进入attempt 2，只重新执行macOS与
publish，保留Linux/Windows成功产物。macOS完整release tests通过，冷LTO构建、打包和
后处理成功；publish在12:41:41 UTC完成，最终run为`success`、`run_attempt=2`。从首次
触发到公开发布共31分45秒，其中attempt 2占14分08秒；这些是GitHub构建与调度时间，
不是产品渲染时间。

验证提交`5f77a15`的完整CI随后在12:57:18 UTC以`success`收尾，剩余的Windows与macOS
Chrome runtime作业也完成；三平台发布与恢复证据均保留在同一批次记录中。

## 公开资产复验

四份公开文件重新下载后，三份归档均与合并`SHA256SUMS`逐项一致：

| 资产 | 字节 | SHA-256 |
|---|---:|---|
| Linux x86_64 tar.gz | 29,116,318 | `9c789835a4479e6930ce6986cf48efe18afcd763a994a0b34275ad7a7a915f14` |
| macOS aarch64 tar.gz | 25,817,971 | `0f1aa8a35606b0a78ae05eccbedbbbcaca6bba7cba285466bc513f8541bac269` |
| Windows x86_64 ZIP | 29,441,320 | `56ea82f51a77e990fa4a2ccaa2b8b59b60466854f30527660dffefa45190b031` |
| 合并SHA256SUMS | 333 | `f01131aeabd8d0e8728bf7f0012bde162da23dd3b803e0de5431c9c45ba46609` |

公开Windows ZIP解压后的`bin/rweave.exe`为37,175,808字节，SHA-256为
`105bb24d0918d44845e429ecef7e0234d5c92d36c3801e91844c51368f763565`，运行`--version`
返回`rweave 0.1.0`。

## 公开安装包并发回归

跨版本CI暴露的缺陷是：多个内容相同的非overlap分段得到同一内容键，两个编码线程可能
同时写入或哈希同一个`.mp4`。RC17规划阶段用集合按内容键去重，只调度一次编码；其他
相同段复用最终不可变结果。

用公开Windows RC17二进制和实机安装的Chrome 159.0.8154.113复测：输入为64×36的纯色
静态页面，输出8帧，`--chunk-frames 2 --encode-workers 2`会让4个分段具有相同内容键。
命令退出码0，1,887 ms完成；回执`segments_created=1`、`segments_reused=0`、
`workers_launched=2`。输出MP4为4,039字节，SHA-256为
`77e10ff43de78b42325e9747e84db20b99502c6620312a4fe78a6dec4c9c0e65`。
公开包不再并发创建四个同键文件，且正常发布成片。

## 三平台 RC16→RC17 升级恢复

CI run `53299054876`在提交`5f77a15`上把公开安装包恢复矩阵扩展到Ubuntu x86_64、
Windows x86_64与macOS aarch64。每个平台都下载公开RC16与RC17包、安装真实Chrome并运行
同一固定64×36、30 fps、180帧、2捕获worker、15帧分段、2编码worker探针。

| 平台 | 旧包取消后校验PNG | RC17恢复命中/补捕 | 完全缓存命中/复用/启动浏览器 | 成片SHA-256（三种运行相同） |
|---|---:|---:|---:|---|
| Linux x86_64 | 26 | 26 / 154 | 180 / 12段 / 0 | `8e50ace519b6904823fa849e65b6804cce26560bcf016b5d87ac9004a9f432e9` |
| Windows x86_64 | 28 | 28 / 152 | 180 / 12段 / 0 | `52a0528c0537062e400e497623e2a52ab903e367633a1a4d7291b99e1a2ae3e7` |
| macOS aarch64 | 26 | 26 / 154 | 180 / 12段 / 0 | `297522b9e0e023787ed959fd2e825daf665a5515ff8f6f3e37786b5260fc5065` |

三个平台的旧RC16都在仍有后续帧时以退出码1正常取消，没有发布半成品MP4；公开RC17
均命中全部已落盘帧、补齐剩余帧并创建2个新编码段。随后完全缓存运行命中180帧、复用
12段且启动0个浏览器。每平台的中断续跑、完全缓存与独立空缓存基线成片逐字节相同，
`old_cancelled_without_output`、`old_cache_has_frames`、`new_reused_old_cache`、
`fully_cached_run_launched_no_browser`、`all_outputs_byte_identical`全部为`true`。

原始回执见[Linux](release-upgrade-rc16-to-rc17-linux.json)、
[Windows](release-upgrade-rc16-to-rc17-windows.json)与
[macOS](release-upgrade-rc16-to-rc17-macos.json)。证据覆盖三个平台的RC16→RC17升级方向；
没有据此宣称降级、所有未来格式或长期多版本共存。

## 本候选进入安装包的能力

- 非overlap内容寻址分段的同键规划去重，消除Windows `Access denied`及跨平台恢复竞态；
- RC16已有的容器级单节点CSS `drop-shadow`、进程树RSS观测、`--max-rss-mb`协作上限与
  捕获/编码两侧运行中降载；
- 既有Chrome安装、分段编码、恢复、缓存、诊断与纯Rust成片链。

## 阶段结论

RC17是RC16的并发热修复，使公开包能完成暴露缺陷的同键分段任务。本轮没有新的模型调用、
墙钟对照或吞吐实验，四维保持能力97、输出质量85、性能与token 85、工程化99，等权
91.5%，报告约**92%**；初步可推广预计仍为4–8周滚动。
