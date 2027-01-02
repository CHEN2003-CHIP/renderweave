# Rust Web Runtime 结构化诊断

`rweave render-web-preview`、`render-web --backend rust` 与完成进度现在同时返回原有的
`diagnostics` 字符串数组和新的`adapter_diagnostics`对象。新对象使用版本化合同
`renderweave.web-diagnostics.v1`；脚本执行和媒体回退仍保留旧字段，已有调用方无需改写。
为保持MCP紧凑回执，`render_web_preview` / `render_web`只在存在发现或至少一次链接
WebGL绘制时增加这两个字段；没有发现且没有WebGL绘制的普通回执字节数不变。

完成后写入的 `progress-file` 快照也包含同一对象。一个普通的 Rust 视频回执形如：

```json
{
  "diagnostics": ["script[0] external source '…' was skipped: …"],
  "adapter_diagnostics": {
    "schema": "renderweave.web-diagnostics.v1",
    "evaluated": true,
    "requires_browser_fallback": true,
    "total_events": 1,
    "omitted_events": 0,
    "counts": { "remote_classic_script_skipped": 1 },
    "events": [{
      "category": "script_compatibility",
      "code": "remote_classic_script_skipped",
      "severity": "warning",
      "message": "…",
      "requires_browser_fallback": true
    }],
    "webgl_adapter": {
      "attempted_glsl_draws": 1,
      "gpu_path_draws": 0,
      "deferred_gpu_draws": 0,
      "cpu_fallback_draws": 1,
      "unclassified_glsl_draws": 0,
      "cpu_fallback_reasons": { "gpu_path_opt_in_disabled": 1 }
    }
  }
}
```

`events` 最多保留256条发现，`omitted_events`给出省略数；`counts`和`total_events`仍统计
全部发现。多 worker 对相同代码和消息去重，WebGL 路径计数则按实际绘制累加。

`evaluated=true`表示至少初始化并检查了一个当前页面。`evaluated=false`通常表示完整
MP4 或基线 artifact 缓存命中，渲染器没有重新执行页面；它不能解读为“没有兼容性差异”。
缓存目录只有部分命中时，会由实际初始化并渲染的 worker 产生诊断。

`requires_browser_fallback`只汇总已识别、会跳过或降级页面行为的发现，例如远程脚本、
不支持的脚本来源、未执行的 `innerHTML` 脚本和远程/blob 图片。它不把普通 console 日志
或 WebGL API 参数错误当作浏览器回退。WebGL 的 CPU 参考回退单独记录在 `webgl_adapter`；
原生 CPU 路径并不要求 Chrome。

当前稳定发现代码：

| 代码 | 含义 |
|---|---|
| `remote_classic_script_skipped` | 离线策略跳过了远程经典脚本 |
| `classic_script_source_skipped` | 经典脚本使用不支持的来源 |
| `remote_module_skipped` | 离线策略跳过了远程模块入口 |
| `module_source_skipped` | 模块使用不支持的来源 |
| `script_inner_html_not_executed` | 经 `innerHTML` 插入的脚本未执行 |
| `script_runtime_fallback` | JavaScript 桥报告其他非致命回退 |
| `dynamic_script_removed` | 待执行的动态脚本节点在执行前被移除 |
| `remote_image_source_unavailable` | 图片需要未启用的网络/blob 获取 |
| `local_image_source_unavailable` | 本地图片来源不可用 |
| `image_decode_failed` | 图片存在但解码失败 |
| `image_data_url_unsupported` | data URL 形式不受支持 |
| `image_registration_failed` | 解码结果的尺寸或字节数无效 |
| `console_message` | 页面 console 消息，不要求浏览器回退 |
| `webgl_api_failure` | WebGL API 错误及操作名 |

WebGL 适配器计数区分 `gpu_path_draws`、`deferred_gpu_draws`、`cpu_fallback_draws` 与
`unclassified_glsl_draws`。未归类的非零值表示链接绘制在产生路径结果前失败；它不冒充
CPU 回退，也不作为成功率分母被隐藏。当前 CPU 原因代码包括
`gpu_path_opt_in_disabled`、`gpu_admission_state_unsupported`、
`gpu_compositor_unavailable` 与 `gpu_renderer_unavailable`；后续可增加新原因，字段名和
计数语义由 schema v1 保持。

这些诊断报告的是已经观察到的差距，不是完整 Chrome 等价证明。Chrome 后端继续使用其
既有协议/诊断回执；本结构目前属于 Rust Web Runtime 适配器。

可复现夹具是 `fixtures/web/runtime-diagnostics.html`：

```powershell
rweave render-web-preview --input fixtures/web/runtime-diagnostics.html `
  --output target/runtime-diagnostics.png --width 64 --height 64 --time 0
```

原始样例与边界见[结构化适配器诊断报告](results/runtime-adapter-diagnostics.md)。
