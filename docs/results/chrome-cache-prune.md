# 独立 Chrome 缓存维护命令

`rweave cache-prune --cache-dir DIR --max-bytes N` 提供渲染进程之外的缓存维护入口，供
定时任务或上层调度器在空闲窗口执行。它复用渲染路径相同的操作系统租约、驱逐标记和
Windows安全重命名，不启动Chrome或FFmpeg。

维护顺序：

1. 对PNG检查点键尝试独占租约；活动键跳过，非活动键按最旧优先驱逐到PNG预算。
2. 用剩余预算清理编码段；当前进程没有keep集合，但最近5分钟的段仍受并发写入保护。
3. 返回`renderweave.chrome-cache-prune.v1` JSON，包含PNG/段分别删除的键数、字节与
   剩余估算字节。

真实缓存探针在`max_bytes=0`时驱逐2个非活动PNG键共16,949 B，以及5个已超过保护窗口
的编码段共9,776 B，剩余0 B。回执见[缓存维护JSON](chrome-cache-prune-probe.json)。
如果另一个渲染仍持有PNG租约或最近5分钟内写入段，剩余字节会如实高于目标，而不会删除
正在使用的文件。

该命令补齐离线维护操作，不替代在线渲染的自动预算淘汰；显式缓存仍由调用者拥有与
删除，工具不会扫描或清理目录外文件。

复现：

```powershell
rweave cache-prune --cache-dir work/chrome-cache --max-bytes 34359738368
```
