function setupThreeBench(_THREE, canvas, width, height) {
  const context = canvas.getContext('2d');
  const renderAt = seconds => {
    context.fillStyle = '#0f172a';
    context.fillRect(0, 0, width, height);
    context.font = '700 54px Arial';
    context.textAlign = 'center';
    context.textBaseline = 'middle';
    context.lineJoin = 'round';
    context.lineWidth = 6;
    const paint = context.createLinearGradient(28, 0, width - 28, 0);
    paint.addColorStop(0, '#fb7185');
    paint.addColorStop(0.5, '#facc15');
    paint.addColorStop(1, '#22d3ee');
    context.strokeStyle = paint;
    context.strokeText('RW', width / 2, height / 2);
    context.fillStyle = '#ffffff';
    context.fillRect(6 + Math.floor(seconds * 20), height - 6, 3, 2);
  };
  return renderAt;
}
