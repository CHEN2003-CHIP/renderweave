function setupThreeBench(_THREE, canvas, width, height) {
  const context = canvas.getContext('2d');
  const renderAt = seconds => {
    context.filter = 'none';
    context.fillStyle = '#0f172a';
    context.fillRect(0, 0, width, height);
    const wheel = context.createConicGradient(0, 30, 34);
    wheel.addColorStop(0, '#f97316');
    wheel.addColorStop(0.25, '#22c55e');
    wheel.addColorStop(0.5, '#3b82f6');
    wheel.addColorStop(0.75, '#eab308');
    wheel.addColorStop(1, '#f97316');
    context.fillStyle = wheel;
    context.beginPath();
    context.arc(30, 34, 26, 0, Math.PI * 2);
    context.fill();

    const rotated = context.createConicGradient(Math.PI / 2, 70, 62);
    rotated.addColorStop(0, '#f8fafc');
    rotated.addColorStop(0.5, '#ef4444');
    rotated.addColorStop(1, '#f8fafc');
    context.fillStyle = rotated;
    context.save();
    context.translate(70, 62);
    context.rotate(0.25);
    context.fillRect(-16, -20, 32, 40);
    context.restore();

    context.fillStyle = '#ffffff';
    context.fillRect(2 + Math.floor(seconds * 20), 2, 2, 2);
  };
  return renderAt;
}
