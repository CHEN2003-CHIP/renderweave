function setupThreeBench(_THREE, canvas, width, height) {
  const source = document.createElement('canvas');
  source.width = 8;
  source.height = 8;
  const sourceContext = source.getContext('2d');
  sourceContext.fillStyle = '#0ea5e9';
  sourceContext.fillRect(0, 0, 8, 8);
  sourceContext.fillStyle = '#f97316';
  sourceContext.fillRect(0, 0, 4, 4);
  sourceContext.fillRect(4, 4, 4, 4);

  const context = canvas.getContext('2d');
  const renderAt = seconds => {
    context.clearRect(0, 0, width, height);
    context.imageSmoothingEnabled = false;
    context.fillStyle = '#020617';
    context.fillRect(0, 0, width, height);
    const pattern = context.createPattern(source, 'repeat');
    pattern.setTransform({ a: 1, b: 0, c: 0, d: 1, e: Math.floor(seconds * 20), f: 0 });
    context.fillStyle = pattern;
    context.font = '700 52px Arial';
    context.textAlign = 'center';
    context.textBaseline = 'middle';
    context.fillText('RW', width / 2, height / 2);
    context.fillStyle = '#ffffff';
    context.globalAlpha = 0.35 + seconds;
    context.fillRect(4, 4, 12 + Math.floor(seconds * 20), 4);
    context.globalAlpha = 1;
  };
  return renderAt;
}
