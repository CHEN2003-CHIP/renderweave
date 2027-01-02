# 基于实测RSS的运行中捕获与编码并发调整

2027-01-02，Chrome执行器新增显式`--rss-high-water-mb N`。25 ms进程树采样超过高水位时，
正在运行的捕获并发与分段编码并发都从2降为1；RSS低于高水位80%后恢复原allowance。
它不是停止任务，而是通过共享队列把剩余帧/分段交给仍在工作的线程继续完成。

## 运行规则

- 只在显式设置`--rss-high-water-mb`时启用；默认渲染和`manual`/`evidence-auto`规划不变。
- 高水位触发后，worker 0暂停，保留后打开的worker 1继续消费共享队列；共享浏览器中
  保留前台页面可避免降载后只剩后台页面。工作项在出队前不绑定固定worker。
- 共享队列耗尽会设置`capture_exhausted`并唤醒所有暂停worker，避免一个worker做完后
  其他worker永久等待。这个死锁由真实探针发现并修复。
- 低于高水位80%时恢复原捕获allowance；使用严格小于，等于80%保持降载，避免在边界
  反复抖动。已暂停worker仍在进程中，只暂停领取帧；它们不会立即释放常驻内存。
- 高水位与`--max-rss-mb`独立：前者驱动降载，后者超限会协作终止并返回
  `MemoryLimitExceeded`。两者都不读取VRAM，也不承诺操作系统硬上限。
- 分段编码池使用各自共享队列与`encode_exhausted`唤醒；overlap与非overlap分段编码
  都遵守encode allowance。单段/非分段编码仍保持一个最终编码器。

回执新增`rss_high_water_bytes`、捕获侧`rss_downshift_count`/`rss_upshift_count`/
`minimum_active_capture_workers`，以及编码侧`rss_encode_downshift_count`/
`rss_encode_upshift_count`/`minimum_active_encode_workers`。没有触发时计数为0且最小
allowance保持请求并发；没有启用时高水位与两侧最小allowance为`null`。

## 真实捕获探针

固定64×36、30fps、180帧、2捕获worker、15帧分段、2编码worker，并为自适应运行设置
1 MiB人工高水位，确保采样立即触发降载。两次运行使用相同debug候选二进制，原始哈希与
完整回执见[自适应探针JSON](chrome-adaptive-rss.json)。

| 运行 | 外部墙钟 | 内部elapsed | 峰值RSS | 降载/恢复 | 最小allowance |
|---|---:|---:|---:|---:|---:|
| 默认基线 | 7,069 ms | 6,932 ms | 738,381,824 B / 15进程 | 0 / 0 | 捕获2 / 编码2 |
| 高水位1 MiB | 11,942 ms | 11,817 ms | 726,573,056 B / 15进程 | **捕获1/0，编码1/0** | **捕获1 / 编码1** |

两次成片均为14,711字节且SHA-256同为
`52a0528c0537062e400e497623e2a52ab903e367633a1a4d7291b99e1a2ae3e7`，证明降载未丢失、
重复或乱序帧。自适应运行用330次RSS样本完成180帧，外部墙钟变慢68.92%，这是强制
捕获与分段编码都只用一个worker的预期代价；本轮不把它写成吞吐收益。

人工阈值极低，Chrome常驻内存没有跌破其80%，因此真实运行没有恢复。
`adaptive_capture_uses_hysteresis_for_recovery`验证1,001超过1,000会降为1，800保持降载，
799才恢复到2。真实高水位下是否会恢复取决于工作负载和Chrome是否实际归还内存。

## 回归与阶段结论

Chrome库**14/14**、CLI单元**2/2**与两包全目标严格Clippy通过；真实Chrome探针验证
强制捕获/编码Downshift、完整成片和逐字节输出一致性。探针使用debug二进制，因此绝对墙钟与RSS
只用于功能验证，不替代Release性能矩阵。

能力覆盖因运行中资源信号同时驱动捕获与分段编码调整从95升至97；输出质量85、性能与
token 85、工程化99保持，等权91.5%，报告约**92%**。暂停线程不会立即降低Chrome常驻
RSS；下一阶段验证适合真实工作负载的滞回阈值，同时继续帧依赖捕获跳过与升级稳定窗口。
可推广预计仍为4–8周滚动。
