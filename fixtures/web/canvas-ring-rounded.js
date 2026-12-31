function setupThreeBench(_THREE, canvas, width, height) {
  const context = canvas.getContext('2d');
  const renderAt = seconds => {
    context.fillStyle = '#111827';
    context.fillRect(0, 0, width, height);
    const ring = context.createRadialGradient(40, 40, 8, 40, 40, 34);
    ring.addColorStop(0, '#f8fafc');
    ring.addColorStop(0.5, '#38bdf8');
    ring.addColorStop(1, '#1d4ed8');
    context.fillStyle = ring;
    context.fillRect(0, 0, 80, 80);

    context.fillStyle = '#f97316';
    context.beginPath();
    context.moveTo(18, 54);
    context.arcTo(62, 54, 62, 74, 8);
    context.arcTo(62, 74, 18, 74, 8);
    context.arcTo(18, 74, 18, 54, 8);
    context.arcTo(18, 54, 62, 54, 8);
    context.closePath();
    context.fill();

    context.fillStyle = '#ffffff';
    context.fillRect(4 + Math.floor(seconds * 20), 4, 2, 2);
  };
  return renderAt;
}
