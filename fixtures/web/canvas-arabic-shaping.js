function setupThreeBench(_THREE, canvas, width, height) {
  const context = canvas.getContext('2d');
  const renderAt = seconds => {
    context.filter = 'none';
    context.fillStyle = '#0f172a';
    context.fillRect(0, 0, width, height);
    context.fillStyle = '#f8fafc';
    context.font = '30px Arial';
    context.textBaseline = 'top';
    context.fillText('سلام', 8, 8);
    context.fillStyle = '#38bdf8';
    context.font = '20px Arial';
    context.fillText('مكتبة', 34, 46);
    context.fillStyle = '#ffffff';
    context.fillRect(2 + Math.floor(seconds * 20), 2, 2, 2);
  };
  return renderAt;
}
