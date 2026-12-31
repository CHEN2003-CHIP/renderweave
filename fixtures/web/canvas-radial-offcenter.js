function setupThreeBench(_THREE, canvas, width, height) {
  const context = canvas.getContext('2d');
  const renderAt = seconds => {
    context.filter = 'none';
    context.fillStyle = '#0f172a';
    context.fillRect(0, 0, width, height);
    const gradient = context.createRadialGradient(24, 28, 6, 36, 32, 32);
    gradient.addColorStop(0, '#f8fafc');
    gradient.addColorStop(0.45, '#f97316');
    gradient.addColorStop(1, '#1d4ed8');
    context.fillStyle = gradient;
    context.fillRect(6, 6, 66, 54);

    const second = context.createRadialGradient(68, 68, 2, 58, 60, 28);
    second.addColorStop(0, '#22d3ee');
    second.addColorStop(0.6, '#a855f7');
    second.addColorStop(1, '#0f172a');
    context.fillStyle = second;
    context.beginPath();
    context.arc(62, 64, 28, 0, Math.PI * 2);
    context.fill();
    context.fillStyle = '#ffffff';
    context.fillRect(2 + Math.floor(seconds * 20), 2, 2, 2);
  };
  return renderAt;
}
