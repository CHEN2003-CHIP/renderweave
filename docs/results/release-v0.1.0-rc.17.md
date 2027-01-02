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

## 本候选进入安装包的能力

- 非overlap内容寻址分段的同键规划去重，消除Windows `Access denied`及跨平台恢复竞态；
- RC16已有的容器级单节点CSS `drop-shadow`、进程树RSS观测、`--max-rss-mb`协作上限与
  捕获/编码两侧运行中降载；
- 既有Chrome安装、分段编码、恢复、缓存、诊断与纯Rust成片链。

## 阶段结论

RC17是RC16的并发热修复，使公开包能完成暴露缺陷的同键分段任务。本轮没有新的模型调用、
墙钟对照或吞吐实验，四维保持能力97、输出质量85、性能与token 85、工程化99，等权
91.5%，报告约**92%**；初步可推广预计仍为4–8周滚动。
