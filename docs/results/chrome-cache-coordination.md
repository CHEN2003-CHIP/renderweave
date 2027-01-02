# Chrome 检查点跨进程租约与预算淘汰

2027-01-02，Chrome 检查点从“单进程多 worker 安全”推进到“多个独立 `rweave` 进程
共享同一缓存目录安全”。真实1080p探针让两个进程竞争同一检查点键，再创建第二个旧键
触发预算驱逐；原始数据见[协调探针JSON](chrome-cache-coordination-1080.json)。

## 租约协议

- 每个内容键目录有 `.lease.lock`。进程用操作系统独占文件锁保护“检查点读取、浏览器
  捕获、缓存修复和淘汰”阶段；不能取得锁时写
  `phase=waiting_for_checkpoint_lock`，每50ms重试并检查取消标记。
- 锁文件记录协议、PID、内容键和获取时间。锁由内核持有：进程正常退出、失败或直接终止
  时文件句柄关闭并自动释放，不依赖可能过期的PID存活猜测。
- 帧齐全并完成预算淘汰后立即解锁，再启动FFmpeg。等待进程无需等首个进程编码完成，
  可以在检查点不可变的前提下并行编码自己的输出。
- Windows不允许删除仍被打开文件所在的目录。淘汰先在锁内写 `.evicting` 标记，释放
  文件句柄后原子重命名到隔离目录再删除；新等待者看到驱逐标记会短暂退避，避免进入
  半删除目录。异常终止遗留超过5秒的标记会在取得独占锁后清理重试。

确定性单测验证同键第二租约确实阻塞、等待期间取消返回 `ChromeError::Cancelled`，
进度保留等待阶段；还验证最旧非活动键被删除而当前键和较新键保留。

## 两进程真实复用

两个独立 `rweave render-web --backend chrome` 以相同1920×1080、30fps、60帧和
缓存参数启动。第二个进程在首个已捕获8帧后启动，观察到等待租约；首个完成后第二个
直接复用全部帧。

| 指标 | 首个进程 | 等待进程 |
|---|---:|---:|
| 外部墙钟 | 4,206.484 ms | 2,776.044 ms |
| 检查点命中 | 0 | 60 |
| 新捕获/重捕 | 60 | 0 |
| 启动浏览器 | 2 | 0 |
| 浏览器捕获阶段 | 2,736 ms | 0 ms |
| 编码阶段 | 1,076 ms | 1,463 ms |
| 成片长度与哈希 | 504,444 B，逐字节一致 | 504,444 B，逐字节一致 |

等待进程在键计算约181ms后进入
`state=running / phase=waiting_for_checkpoint_lock`；取得锁后
`cache_hits=60`、`cache_misses=0`、`chrome_startup_ms=0`、
`workers_launched=0`。两进程输出逐字节相同。第二个进程与首个FFmpeg同时运行，编码
本身因CPU竞争比单独运行时慢，但开始时间提前且没有重复启动Chrome或重捕帧。

## 预算淘汰

CLI 新增 `--cache-max-bytes`，默认32GiB，`0`关闭自动淘汰。检查点按最旧目录修改时间
优先删除，直到估算总字节不超过预算；当前键始终保留，正在被其他进程持锁的键跳过。
若当前任务自身已超过预算，也先保留当前任务并如实报告剩余字节，不删除正在使用的帧。

探针先留下一个6,330,850 B的旧 Screenshot 协议键，再以当前beginFrame键读取与
编码为预算重跑。回执为：

- `cache_evicted_keys=1`
- `cache_evicted_bytes=6,330,850`
- `cache_remaining_bytes=30,011,213`
- `cache_hits=60`、`cache_misses=0`、`chrome_startup_ms=0`
- 旧键目录不存在，当前键存在，输出与无驱逐运行逐字节相同。

淘汰是显式缓存目录内的维护策略，不会删除项目资产；预算统计包含manifest、摘要、
租约和临时隔离前的键目录。遇到文件锁、权限或Windows重命名竞争时跳过候选而不是破坏
文件，因此有活动写者时实际占用可能暂时高于预算。

## Doctor 与剩余边界

`rweave doctor` 现声明 `cross_process_checkpoint_lease=true`、
`automatic_cache_eviction=true`，`segmented_checkpoint_cache=false` 保持不变。

仍未实现按分段清单的局部失效与重编码、后台独立缓存放缓存、浏览器固定安装和
Linux/macOS压力矩阵。当前租约文件由同一操作系统文件系统提供语义，不支持把同一显式
缓存目录放在不保证文件锁的网络文件系统上。检查点键仍只保证本地项目树与浏览器二进制
身份，不证明未固定远程资源或跨GPU驱动像素一致。本轮无模型调用，不新增token收益。

复现：

```powershell
cargo build --release -p renderweave-cli
python scripts/chrome_cache_coordination_probe.py
cargo test -p renderweave-chrome --lib
```
