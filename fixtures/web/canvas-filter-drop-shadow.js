function setupThreeBench(_THREE, canvas, width, height) {
  const context = canvas.getContext('2d');
  const renderAt = seconds => {
    context.filter = 'none';
    context.fillStyle = '#0f172a';
    context.fillRect(0, 0, width, height);

    context.filter = 'drop-shadow(8px 6px 4px rgba(0, 160, 255, 0.9))';
    context.fillStyle = '#f97316';
    context.fillRect(14, 10, 28, 24);

    context.filter = 'drop-shadow(-4.5px 5px 2px #facc15) grayscale(0.25)';
    context.fillStyle = '#7c3aed';
    context.beginPath();
    context.arc(58, 24, 13, 0, Math.PI * 2);
    context.fill();

    context.filter = 'drop-shadow(3px -2px #22c55e)';
    context.fillStyle = '#f8fafc';
    context.beginPath();
    context.moveTo(24, 48);
    context.lineTo(70, 54);
    context.lineTo(56, 76);
    context.lineTo(20, 70);
    context.closePath();
    context.fill();
    context.filter = 'none';

    context.fillStyle = '#ffffff';
    context.fillRect(2 + Math.floor(seconds * 20), 2, 2, 2);
  };
  return renderAt;
}
