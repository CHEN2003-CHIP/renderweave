# CSS容器级drop-shadow与Vello region修补

2027-01-02，`renderweave-web`启用`anyrender_vello_cpu 0.19.0`的单节点filter路径，并在
本地vendor副本中修复filter region被重复裁剪的问题。此前Vello CPU不执行Blitz记录的
CSS filter layer，因此`.sticker-stack`一类的容器阴影完全消失。

## 对照夹具

固定[容器阴影夹具](../../fixtures/web/css-container-drop-shadow.html)：192×144、浅蓝背景，
132×72贴纸由旋转-2°的蓝底与白底蓝边内容叠成，容器应用
`drop-shadow(0 12px 0 rgba(0, 87, 255, 0.35))`。Chrome参考由公开RC15二进制的Chrome后端
在同一页面截图；Rust基线为同一公开RC15二进制的原生输出。

可执行文件哈希、三项坐标样本、整帧与分区指标见
[原始JSON](css-container-drop-shadow.json)，复现脚本为
`scripts/chrome_css_drop_shadow_oracle.py`。

## 失败试验与修补结果

直接启用上游Vello `filters` feature时，阴影出现，但适配器把anyrender已经按CSS绝对坐标
扩展的filter region再次作为clip施加，贴纸上半部被裁掉：

| 方案 | 整帧PSNR | 整帧MAE | 阴影带MAE | 贴纸主体MAE |
|---|---:|---:|---:|---:|
| RC15原生基线，无容器filter | 23.841735 dB | 3.440502 | 10.822698 | 1.505682 |
| 仅启用上游Vello filters | 18.715750 dB | 4.943492 | 0.608413 | 4.006993 |
| 修补冗余region clip后 | **28.771293 dB** | **0.896135** | **0.608413** | **1.505682** |

上游feature虽然让阴影带接近参考，却把主体MAE恶化到4.01并降低整帧PSNR，因此明确拒绝
该状态。修补后主体MAE与基线完全相同，贴纸上半部保持完整；整帧PSNR提高4.93dB、MAE
降低73.96%，阴影带PSNR从19.28升到32.60dB。

修补后Rust与Chrome在三个坐标上的RGB完全一致：

- `(96,45)`白底：`[255,255,255]`，防回归检查主体上半部未被裁剪；
- `(96,106)`蓝色原贴纸：`[0,87,255]`，原内容位于阴影之上；
- `(96,110)`偏移阴影：`[155,189,255]`。

这些三个样本和整帧阈值已进入
`container_drop_shadow_preserves_source_and_paints_offset_shadow`，后续退回无阴影或恢复
区域裁剪都会失败。

## 实现边界

- 本地固定`anyrender_vello_cpu 0.19.0`，仅修补适配器：Vello filter layer自己计算源
  边界，不再额外施加anyrender region clip；上游双许可证全文与修改说明进入
  `THIRD_PARTY_NOTICES.md`和vendor目录。
- 只接受filter graph恰好一个节点的CSS filter；多节点链整条回退未过滤状态，避免只执行
  第一节点产生比不支持更差的部分效果。纯文本drop-shadow链继续走原有完整逐字形路径。
- Vello当前仍只支持单一均匀标准差等有限primitive；非均匀模糊、颜色矩阵、backdrop
  filter及任意SVG filter链不宣称等价。本阶段未启用多线程Vello filter。
- 本阶段验证为固定Chrome oracle夹具，不替代官方Play Mode带A-roll、GSAP及完整项目文件
  的七时间重验；官方项目报告中的旧拒绝结论保留为历史证据。

## 回归与阶段结论

WebRuntime headless **83/83**通过（含新阴影夹具），WebRuntime全目标严格Clippy通过。
修补对照基线来自公开RC15二进制；候选指标绑定本轮开发二进制，原始哈希见JSON。

输出质量因容器阴影这一已披露视觉差距在Chrome oracle上恢复从84升至85；能力覆盖94、
性能与token 85、工程化98保持，等权综合90.5%，报告约**90%**。该能力位于RC15之后，
尚未进入公开安装包。本轮无模型调用，不新增墙钟或token收益声明。下一阶段重验官方
Play Mode完整项目、帧依赖级捕获跳过及运行中资源重规划；可推广预计仍为4–8周滚动。
