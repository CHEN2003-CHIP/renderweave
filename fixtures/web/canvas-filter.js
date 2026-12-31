function setupThreeBench(_THREE, canvas, width, height) {
  const context = canvas.getContext('2d');
  const renderAt = seconds => {
    context.filter = 'none';
    context.fillStyle = '#0f172a';
    context.fillRect(0, 0, width, height);

    context.filter = 'grayscale(1)';
    context.fillStyle = '#ff4d2e';
    context.fillRect(6, 8, 26, 24);

    context.filter = 'sepia(0.8) brightness(1.15)';
    context.fillStyle = '#38bdf8';
    context.fillRect(38, 8, 26, 24);

    context.filter = 'hue-rotate(90deg) saturate(1.4)';
    context.fillStyle = '#f97316';
    context.beginPath();
    context.arc(24, 64, 14, 0, Math.PI * 2);
    context.fill();

    context.filter = 'blur(3px) opacity(0.8)';
    context.fillStyle = '#22d3ee';
    context.fillRect(54, 48, 24, 28);
    context.filter = 'none';

    context.fillStyle = '#ffffff';
    context.fillRect(2 + Math.floor(seconds * 20), 2, 2, 2);
  };
  return renderAt;
}
