export function draw(canvas, seconds) {
  const context = canvas.getContext('2d');
  const progress = Math.max(0, Math.min(1, seconds));
  const gradient = context.createLinearGradient(0, 0, canvas.width, canvas.height);
  gradient.addColorStop(0, '#0b1729');
  gradient.addColorStop(1, '#12304a');
  context.fillStyle = gradient;
  context.fillRect(0, 0, canvas.width, canvas.height);

  context.fillStyle = '#173956';
  for (let x = 40; x < canvas.width; x += 40) context.fillRect(x, 0, 1, canvas.height);
  for (let y = 40; y < canvas.height; y += 40) context.fillRect(0, y, canvas.width, 1);

  const orbitX = 150 + progress * 340;
  const orbitY = 180 + Math.sin(progress * Math.PI * 2) * 74;
  const glow = context.createRadialGradient(orbitX, orbitY, 4, orbitX, orbitY, 76);
  glow.addColorStop(0, '#fef3c7');
  glow.addColorStop(0.25, '#38bdf8');
  glow.addColorStop(1, 'rgba(56, 189, 248, 0)');
  context.fillStyle = glow;
  context.beginPath();
  context.arc(orbitX, orbitY, 76, 0, Math.PI * 2);
  context.fill();

  context.fillStyle = '#08111f';
  context.fillRect(56, 302, 528, 8);
  context.fillStyle = '#fbbf24';
  context.fillRect(56, 302, 528 * progress, 8);
}
