# 证据约束的自动 Worker 规划

2027-01-02，Chrome CLI新增显式
`--worker-policy evidence-auto --memory-budget-mb N`。它不是根据CPU核数无限扩张，而是
把已测得的收益拐点固化为保守规划器；默认仍是`manual`，手动`--workers`与
`--encode-workers`行为不变。真实高低预算回执见[规划探针](chrome-worker-plan-probe.json)。

## 规划规则

| 决策 | 规则 | 理由 |
|---|---|---|
| 短任务捕获 | 少于24帧固定1 worker | 启动第二个Chrome的固定成本高于收益 |
| 长任务捕获 | ≥24帧且预算≥768MiB选2，否则1 | 1080p实测2 worker是拐点，4 worker更慢且RSS翻倍 |
| 分段编码 | 至少2段且预算≥512MiB选2，否则1 | 1080p六段实测2编码worker降低编码阶段31.2% |
| 上限 | 自动永不选4及以上 | 4编码worker端到端收益仅比2多约3%，RSS却增加约23% |

768/512MiB是显式预算门槛，不是声称所有页面只需该内存；估算捕获RSS为1 worker约
400MiB、2 worker约700MiB，回执同时给出预算、选择、估算和理由。用户可在低内存主机
降低预算，高预算也不会自动把并发推到4。规划器不使用未经验证的CPU比例缩放。

## 真实回执

同一160×90、30帧、两段任务：

| 预算 | 选定捕获worker | 选定编码worker | 估算捕获RSS |
|---:|---:|---:|---:|
| 2,048 MiB | 2 | 2 | 700 MiB |
| 512 MiB | 1 | 2 | 400 MiB |

两次成片均成功发布。高预算回执说明任务足够长且预算覆盖两个实测beginFrame worker；
低预算回执说明低于768MiB时保留一个捕获worker，但512MiB仍允许两个独立段编码器。
手动策略仍可指定任意正数，自动策略只影响显式选择`evidence-auto`的调用。

探针还暴露并修复了相对`cache_dir`问题：FFmpeg concat清单会相对清单目录解析条目，
而调用者给的段路径相对进程工作目录，导致目录被拼两次。编码边界现在先规范化每个已验证
段为绝对路径再写清单；高/低预算探针随后均通过。

## 当前边界

- 预算由调用者或上层调度器提供；当前不读取实时可用内存、GPU显存或容器限制，因此
  仍是静态证据规划，不是在线性能自适应。
- 24帧、768/512MiB和估算RSS来自当前1080p语料；其他分辨率、媒体滤镜和GPU需要增加
  语料后才应调整门槛。自动模式不会回退到更多并发来掩盖单worker异常。
- 默认手动策略保持稳定；自动规则只引用已提交成果，不声称超过HyperFrames的所有场景。
  本轮无模型调用，不新增token收益。

复现：

```powershell
cargo test -p renderweave-chrome --lib evidence_auto_worker_plan
rweave render-web --backend chrome --chrome C:/path/chrome-headless-shell.exe `
  --input project/index.html --output film.mp4 --frames 30 --chunk-frames 15 `
  --worker-policy evidence-auto --memory-budget-mb 2048 --cache-dir work/cache
```

## 后续：自动选择重叠编码

上述初始报告随后增加了捕获/编码重叠路径。`evidence-auto`现对至少180帧、形成至少两个
有意义分段且有效预算≥1536 MiB的任务自动开启重叠；它引用1,069 MiB实测峰值并报告
1,100 MiB估算。真实2048/1535 MiB CLI探针分别验证实际重叠与串行回退，成片SHA-256相同；
规则、回执与边界见[自动重叠规划](chrome-auto-overlap-plan.md)。
