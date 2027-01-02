# Chrome静态帧复用

2027-01-02，Chrome视频后端新增`--chrome-static-frame-mode auto|off|force`，默认`auto`。
对可证明没有时间驱动内容的本地静态页面，浏览器只捕获一次PNG，其余缺失帧复用同一
已捕获字节，不再逐帧执行seek、截图、base64传输和PNG解码。动态页面继续逐帧捕获。

## 安全分类边界

`auto`只在输入为不超过4 MiB的UTF-8本地HTML，且未发现以下内容时启用：脚本、链接资源、
图片、视频、音频、Canvas、嵌套/嵌入式文档、可编辑或表单控件、SVG声明动画/外部引用、
marquee/blink、meta refresh、CSS `@import` / `@keyframes` / animation / transition、
CSS `url()` / `image-set()`或内联事件处理器。
分类非常保守，文本包含普通单词`on`不会触发误判；任何可能随时间变化或执行脚本的元素
都会使页面保持完整逐帧路径。不能由这些条件证明的页面可使用`force`由调用者显式承担
恒定画面断言，或用`off`关闭。

回执记录`static_frame_mode`、`static_frames_eligible`、稳定`static_frame_reason`和
`static_frames_reused`。完成进度detail包含相同字段。检查点键只加入实际复用策略：
静态`auto`与`force`带独立标记，`off`及未通过自动分类的`auto`都沿用逐帧旧键。因此
复用/逐帧结果不会混用，动态页面升级到默认`auto`也不会无故丢失既有PNG缓存。

真实动态夹具`fixtures/web/chrome-backend-seek.html`在`auto`下实际运行仍按2 worker
逐帧捕获，报告`script_element_present`、复用0帧；同一真实Chrome集成测试证明单worker/
双worker输出字节仍然完全相同。只有静态夹具
`fixtures/web/chrome-static-probe.html`进入89帧复用路径。

## 受控A/B结果

固定Windows x86_64、开发debug二进制、Chrome 159.0.8154.113、FFmpeg 9.1、64×36、
30 fps、90帧、2请求worker、Screenshot、ultrafast和4 GiB协作RSS上限。先分别预热
`off`与`auto`，随后做5组交替顺序配对；每组都产出MP4，共10份。

| 指标 | `off`逐帧 | `auto`静态复用 | 变化 |
|---|---:|---:|---:|
| 外部墙钟中位 | 3,000.5 ms | **1,651 ms** | **降低44.98% / 1.817×** |
| 回执中位 | 2,851 ms | **1,506.5 ms** | 降低47.16% |
| 捕获累计回执中位 | 3,438 ms | **498 ms** | 降低85.51% / 6.904× |
| 实际启动捕获worker | 2 | **1** | 少1个页面 |
| 静态复用帧数 | 0 | **89** | 只捕获1帧 |
| 采样峰值进程树RSS中位 | 665 MiB | **604 MiB** | 降低9.17% |

十份视频全部为5,388字节，SHA-256均为
`855c0c8b79729b6294a623d333882b824c23c6b11526395a5bb8e4c692d0091c`；`force`冒烟
也得到同一哈希。因此墙钟和RSS收益没有以不同像素、CRF、preset或编码体积换取。

原始逐次记录见[10次运行JSON](chrome-static-frame-reuse-runs.json)，中位汇总见
[配对汇总JSON](chrome-static-frame-reuse-summary.json)。这些是同一debug二进制的受控
优化归因，不冒充release绝对速度或HyperFrames同机对照；跨版本通用收益仍需release
与更多静态网页语料确认，因此四项分数暂不提高。

## 回归

- Chrome库单元测试覆盖静态文档、脚本、CSS动画、外链资源、内联事件、SVG动画、图片、
  meta refresh的拒绝原因，静态`auto`/`force`与逐帧键的隔离，以及动态`auto`保留
  RC17逐帧缓存键；
- 真实Chrome静态重复键回归通过：1个worker、复用7/8帧、仅创建1个编码段；
- 真实Chrome动态三角色夹具在`auto`下拒绝静态优化，2个worker逐帧捕获，单/双worker
  输出逐字节相同；
- Chrome库单元**15/15**，真实Chrome集成**4/4**；重叠回归按RC17语义验证该动态夹具
  只有2种唯一段：非重叠创建2段，重叠创建2段并复用2个后续重复段；
- 没有语言模型调用，也不新增token百分比；本轮没有HyperFrames墙钟对照。
