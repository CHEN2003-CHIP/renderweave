function setupThreeBench(_THREE, canvas, width, height) {
  const context = canvas.getContext('2d');
  const renderAt = seconds => {
    context.clearRect(0, 0, width, height);
    context.save();
    const paint = context.createLinearGradient(16, 0, width - 16, height);
    paint.addColorStop(0, '#fb7185');
    paint.addColorStop(1, '#7c3aed');
    context.fillStyle = paint;
    context.beginPath();
    context.roundRect(16, 12, width - 32, height - 24, [24, 8, 24, 8]);
    context.fill();
    context.strokeStyle = '#fef08a';
    context.lineWidth = 3;
    context.stroke();
    context.restore();
    context.fillStyle = '#ffffff';
    context.fillRect(8 + Math.floor(seconds * 20), height - 4, 3, 2);
  };
  return renderAt;
}
