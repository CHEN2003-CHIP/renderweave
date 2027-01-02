# Chrome 后端示例

```powershell
rweave doctor --chrome C:/path/chrome-headless-shell.exe --probe-chrome
rweave render-web --backend chrome --chrome C:/path/chrome-headless-shell.exe `
  --input examples/chrome-backend/index.html --output chrome-demo.mp4 `
  --width 640 --height 360 --fps 30 --frames 60 --worker-policy evidence-auto `
  --memory-budget-mb 2048 --cache-dir work/chrome-demo
```

页面用标准的`hf-seek.waitUntil`等待异步工作，因此同一示例可用于beginFrame或截图模式。
安装包不包含Chrome；浏览器由调用者提供。
