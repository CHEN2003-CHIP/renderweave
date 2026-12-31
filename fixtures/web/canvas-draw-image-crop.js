function setupThreeBench(_THREE, canvas, width, height) {
  const source = document.createElement('canvas');
  source.width = 20;
  source.height = 10;
  const sourceContext = source.getContext('2d');
  sourceContext.fillStyle = '#f97316';
  sourceContext.fillRect(0, 0, 20, 10);
  sourceContext.fillStyle = '#16a34a';
  sourceContext.fillRect(10, 0, 10, 5);
  sourceContext.fillStyle = '#eab308';
  sourceContext.fillRect(10, 5, 10, 5);

  const context = canvas.getContext('2d');
  const renderAt = seconds => {
    context.fillStyle = '#101010';
    context.fillRect(0, 0, width, height);
    context.imageSmoothingEnabled = false;
    context.drawImage(source, 0, 0, 10, 10, 0, 0, 10, 10);
    context.drawImage(source, 10, 0, 10, 10, 32, 20, 30, 30);
    context.fillStyle = '#ffffff';
    context.fillRect(0, height - 2, 1 + Math.floor(seconds * 10), 1);
  };
  return renderAt;
}
