function setupThreeBench(_THREE, canvas, width, height) {
  const context = canvas.getContext('2d');
  const renderAt = seconds => {
    context.shadowColor = 'rgba(0, 0, 0, 0)';
    context.shadowBlur = 0;
    context.shadowOffsetX = 0;
    context.shadowOffsetY = 0;
    context.fillStyle = '#0f172a';
    context.fillRect(0, 0, width, height);

    context.save();
    context.shadowColor = '#f97316';
    context.shadowBlur = 8;
    context.shadowOffsetX = 4;
    context.shadowOffsetY = 4;
    context.fillStyle = '#1d4ed8';
    context.fillRect(10, 10, 28, 28);
    context.restore();

    context.save();
    context.shadowColor = 'rgba(34, 197, 94, 0.85)';
    context.shadowBlur = 2;
    context.shadowOffsetX = 5;
    context.shadowOffsetY = 4;
    context.strokeStyle = '#f8fafc';
    context.lineWidth = 3;
    context.strokeRect(52, 10, 26, 26);
    context.restore();

    context.save();
    context.shadowColor = '#facc15';
    context.shadowOffsetX = 4.5;
    context.shadowOffsetY = -2.5;
    context.fillStyle = '#7c3aed';
    context.beginPath();
    context.arc(24, 66, 12, 0, Math.PI * 2);
    context.fill();
    context.restore();

    context.save();
    context.shadowColor = 'rgba(236, 72, 153, 0.8)';
    context.shadowBlur = 4;
    context.shadowOffsetX = 3;
    context.shadowOffsetY = 3;
    context.fillStyle = '#22d3ee';
    context.beginPath();
    context.moveTo(58, 52);
    context.lineTo(84, 58);
    context.lineTo(61, 82);
    context.closePath();
    context.fill();
    context.restore();

    context.fillStyle = '#ffffff';
    context.fillRect(2 + Math.floor(seconds * 20), 2, 2, 2);
  };
  return renderAt;
}
