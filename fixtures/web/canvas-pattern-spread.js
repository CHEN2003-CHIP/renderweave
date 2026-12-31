function setupThreeBench(_THREE, canvas, width, height) {
  const source = document.createElement('canvas');
  source.width = 8;
  source.height = 4;
  const sourceContext = source.getContext('2d');
  sourceContext.fillStyle = '#06b6d4';
  sourceContext.fillRect(0, 0, 4, 4);
  sourceContext.fillStyle = '#f97316';
  sourceContext.fillRect(4, 0, 4, 4);

  const context = canvas.getContext('2d');
  const renderAt = seconds => {
    context.fillStyle = '#020617';
    context.fillRect(0, 0, width, height);
    context.imageSmoothingEnabled = false;
    const horizontal = context.createPattern(source, 'repeat-x');
    context.fillStyle = horizontal;
    context.fillRect(0, 0, width, height / 2);
    const once = context.createPattern(source, 'no-repeat');
    once.setTransform({ e: 8 + Math.floor(seconds * 20), f: height / 2 + 8 });
    context.fillStyle = once;
    context.fillRect(0, 0, width, height);
    context.fillStyle = '#ffffff';
    context.fillRect(4, height - 4, 2, 2);
  };
  return renderAt;
}
