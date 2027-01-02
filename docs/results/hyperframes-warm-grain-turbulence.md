# Warm Grain 程序化噪声恢复

2027-01-02，Blitz CSS SVG背景路径开始对带filter、具有具体固有宽高的SVG图像使用
`resvg 0.50`按SVG规范栅格化，再把结果交给现有CSS背景平铺和缩放路径。此前
`anyrender_svg`虽能解析`feTurbulence`，但Vello CPU不执行该filter graph，颗粒层最终为空。

本例的`resvg`与现有`renderweave-web`所用版本相同，没有引入新的第三方项目。

## Warm Grain实测

固定官方HyperFrames registry提交`b458ab34d1acc6dd497383ac9dd2ccfca9172247`的
`warm-grain`、同一GSAP与A-roll、七个准确时间点。最终release二进制SHA-256为
`3e9952062166f1accb302dfb6c8967cb48a6dab941e1d7eded4064b6de9817c7`。
原始逐帧哈希、指标和依赖摘要见[turbulence JSON](hyperframes-warm-grain-turbulence.json)。

咖啡色背景由纯色变成全宽平铺的动态噪声。时间0.8秒顶部1920×80背景带中，蓝色通道
空间标准差由旧实现的 **0** 变为 **0.487041**，HyperFrames参考为 **0.490459**；八个
256px横向分块均有稳定噪声。验收脚本现把“背景带蓝通道标准差至少0.1且参考也存在
噪声”设为硬门槛，平色输出会失败。

| 时间 | 旧实现整帧PSNR | 当前整帧PSNR |
|---:|---:|---:|
| 0.8s | 34.6887 dB | 35.4235 dB |
| 3.2s | 34.2317 dB | 35.2990 dB |
| 5.8s | 35.4964 dB | 36.4707 dB |
| 7.2s | 35.4691 dB | 36.8696 dB |
| 10.0s | 35.0025 dB | 36.0298 dB |
| 13.0s | 35.0340 dB | 36.0482 dB |
| 14.6s | 33.5815 dB | 34.0590 dB |

最低整帧PSNR从33.5815升到34.0590dB，七点全部高于24dB门槛并高于历史同项目结果。
旧记录来自较早二进制，不能把全部PSNR差异单独归因于噪声filter；本轮新增的直接证据是
程序化颗粒从不存在变为稳定存在，且强度接近Chrome参考。

颗粒图案与Chrome并非逐像素相关：幅度、分布和平铺行为相近，但不是同一噪声样本。
背景带PSNR仍约53.5dB，14.6秒被内容覆盖区域为35.25dB；本轮没有把随机纹理写成逐像素
等价，也没有声称新增吞吐或token收益。

## 范围与资源边界

- 只对含filter、声明了具体固有宽度和高度、且尺寸不超过4096×4096、总像素不超过
  4,194,304的SVG背景启用软件栅格化；其他情况保留原矢量路径，不能声称任意SVG filter
  已完整支持。
- 栅格结果以SVG树身份的弱引用缓存，文档释放后可回收；缓存最多保留32项，避免长时间
  多文档渲染无限积累位图。
- 像素使用premultiplied RGBA直接进入Vello，保持SVG filter alpha语义；平铺、定位、
  `background-size`和`image-rendering`由已有raster背景路径处理。
- 本能力位于RC14之后的开发分支，尚未进入公开安装包。

## 回归与阶段结论

- `filtered_svg_background_restores_tiled_procedural_grain`验证小尺寸过滤SVG跨整个背景
  平铺、两次渲染逐像素相同且蓝通道标准差大于0.1；
- WebRuntime headless **82/82**通过，包含全部SVG、Canvas、WebGL、文本与媒体回归；
- WebRuntime全目标严格Clippy通过；
- 官方Warm Grain七个准确时间全部接受，输出与最终release二进制哈希绑定。

输出质量维度由83升至84，原因是已披露的可见颗粒效果恢复并有硬门禁；能力覆盖94、
性能与token 85、工程化98保持，等权综合由90.0%升至90.25%，报告仍约**90%**。本轮无
模型调用，不新增token百分比。下一阶段继续处理容器级drop-shadow、帧依赖捕获跳过和
运行中资源重规划；初步可推广预计仍滚动为**4–8周**。
