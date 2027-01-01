# 本地 package imports 与缓存失效修复

2027-01-01，开发分支 `feat/highres-chrome-conformance` 补齐本地 `#` package
imports，并用真实 Chrome 验证执行结果和最终像素。该能力位于公开 RC12 之后，不在
RC12 安装包中；RC12 的 `doctor` 仍按当时二进制如实报告 `package_maps` 不支持。

## 用户可见能力

- local import map 的 `#name` 精确映射和 `#prefix/` 最长尾斜杠前缀映射可解析；
- 入口、依赖模块和作用域内模块共用同一解析器，运行期字面量 `import()` 与
  top-level `await` 也可使用 package imports；
- 匹配作用域按路径长度从具体到宽泛检查。某个作用域没有匹配项时继续检查其余作用域，
  最后回退到全局 `imports`，与 Chrome 的 package import resolve 行为一致；
- 被映射模块内的相对 import 相对该模块真实文件解析；inline 与本地外部 map 的地址
  仍分别相对文档或 map 文件解析，既有 SHA-256/384/512 integrity 校验继续生效；
- `renderweave.doctor.v1` 报告 `capabilities.modules.package_import_maps=true`，并把
  已实现的 `package_maps` 从不支持列表移除。`remote_mapped_bare_modules` 仍保留，因为
  远程 mapped graph 尚未实现。

支持范围是本地 `.mjs`/JavaScript 模块、精确或尾斜杠前缀键、静态 import 和字面量动态
import。远程 map/模块、JSON/CSS module attributes、WASM、worker module graph 与 npm
安装目录解析不在本阶段声明内，未知输入继续显式失败。

## 渲染与缓存一致性

成片依赖摘要现在先按 import map 解析非相对说明符，再直接读取已解析的本地目标。旧
实现把解析后的路径重新当 URL 拆分 `?`/`#`，在 Windows `\\?\` verbatim 前缀处截断，
因此页面能运行但暖成片缓存不会感知 mapped 模块变化。现有路径直传逻辑同时覆盖普通
本地文件名中的 `?`/`#`。

`dependency_digest_tracks_package_import_map_targets` 验证三类目标都出现在依赖集合中，
并分别修改、恢复全局精确映射、作用域精确映射和尾斜杠前缀映射目标：修改必然改变摘要，
恢复后摘要回到原值。这使成片 artifact cache、帧缓存与重渲染采用同一个依赖事实。

## Chrome 对照

`scripts/package_import_maps_probe.py` 用本地 HTTP MIME 正确的环境运行同一份
`fixtures/web/module-package-imports.html`，Chrome 与 Rust 均得到：

- 模块结果：`global|scoped:global|42`；
- 排序后执行顺序：
  `DOMContentLoaded,classic,fallback:global,math:42,package:scoped:global,root:global,scoped:scoped`；
- 80×40、DPR 1 最终图中盒子中心均为 `[34, 197, 94]`；
- 9,600 个 RGB 通道的平均绝对差 **0**，最大通道差 **0**，PSNR 因零误差记为
  `null`，不写成有限值或性能收益。

原始回执见 [Chrome oracle JSON](package-import-maps-chrome-oracle.json)。本阶段只增加
兼容覆盖和正确性，不调用语言模型，不新增速度、资源或 token 百分比；管理规划指数保持
约 **99%**，因为稳定推广仍取决于外部项目验收、运维恢复与更广的浏览器/媒体覆盖。

![80×40 package-imports 最终帧](package-import-maps-preview.png)

## 回归范围

- `cargo test -j 1 --locked -p renderweave-script -p renderweave-cli -p renderweave-web`：
  CLI 2 个二进制单元测试 + 15 个集成测试、脚本边界 11/11、WebRuntime 68/68、
  `renderweave-web` 单元 48/48；外部 GSAP/Three.js 环境测试仍按原设计忽略。
- `cargo clippy -j 1 --locked -p renderweave-script -p renderweave-cli -p renderweave-web --all-targets -- -D warnings`：通过。
- `python scripts/package_import_maps_probe.py`：通过，证据写入本目录 JSON。
- `cargo fmt --all -- --check`：通过。

本阶段未声称全 workspace all-targets Clippy 通过；已有的其他 crate 测试规模与 GPU
路径仍按仓库主 CI 继续处理。下一阶段仍是真实外部项目安装/迁移验收、故障恢复演练与
稳定发布门槛，预计时间沿用滚动估计，不因一次兼容切片提前宣布 1.0。
