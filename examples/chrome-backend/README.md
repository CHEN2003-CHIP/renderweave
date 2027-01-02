# Chrome 后端示例

```powershell
rweave install-chrome --version stable
rweave doctor --probe-chrome
rweave render-web --backend chrome `
  --input examples/chrome-backend/index.html --output chrome-demo.mp4 `
  --width 640 --height 360 --fps 30 --frames 60 --worker-policy evidence-auto `
  --memory-budget-mb 2048 --cache-dir work/chrome-demo
```

页面用标准的`hf-seek.waitUntil`等待异步工作，因此同一示例可用于beginFrame或截图模式。
安装器从Chrome for Testing官方源下载当前平台浏览器到用户缓存，发行包本身不内嵌Chrome。
也可继续用 `--chrome` 或 `RW_CHROME_EXECUTABLE` 指定已有兼容浏览器。
