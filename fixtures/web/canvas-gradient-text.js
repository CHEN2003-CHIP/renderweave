function setupThreeBench(_THREE, canvas, width, height) {
  const context = canvas.getContext('2d');
  const renderAt = seconds => {
    context.fillStyle = '#020617';
    context.fillRect(0, 0, width, height);
    context.font = '700 52px Arial';
    context.textAlign = 'center';
    context.textBaseline = 'middle';
    const paint = context.createLinearGradient(12, 0, width - 12, 0);
    paint.addColorStop(0, '#22d3ee');
    paint.addColorStop(0.5, '#e879f9');
    paint.addColorStop(1, '#fde047');
    context.fillStyle = paint;
    context.fillText('Rust', width / 2, height / 2);
    context.fillStyle = '#ffffff';
    context.fillRect(8 + Math.floor(seconds * 20), height - 6, 3, 2);
  };
  return renderAt;
}
