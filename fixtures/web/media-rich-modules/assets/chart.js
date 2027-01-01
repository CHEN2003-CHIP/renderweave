export function drawChart(chart, canvas, time) {
  const p = Math.max(0, Math.min(1, time / 1.5));
  chart.fillStyle = '#0b1a2d';
  chart.fillRect(0, 0, canvas.width, canvas.height);
  chart.strokeStyle = '#1e3a56';
  chart.lineWidth = 1;
  for (let x = 22; x < 292; x += 38) {
    chart.beginPath(); chart.moveTo(x + .5, 14); chart.lineTo(x + .5, 104); chart.stroke();
  }
  for (let y = 24; y < 108; y += 24) {
    chart.beginPath(); chart.moveTo(14, y + .5); chart.lineTo(286, y + .5); chart.stroke();
  }
  chart.fillStyle = '#244e70';
  for (let i = 0; i < 8; i += 1) {
    const wave = .5 + .5 * Math.sin(i * .78 + p * 5.5);
    const height = 10 + 42 * wave;
    chart.fillRect(24 + i * 33, 104 - height, 16, height);
  }
  chart.strokeStyle = '#ffc24a';
  chart.lineWidth = 3;
  chart.beginPath();
  for (let i = 0; i < 9; i += 1) {
    const x = 18 + i * 33;
    const y = 65 + 27 * Math.sin(i * .72 + p * 6.4) * (.36 + .64 * p);
    if (i === 0) chart.moveTo(x, y); else chart.lineTo(x, y);
  }
  chart.stroke();
  chart.fillStyle = '#f4f8ff';
  chart.font = '12px BenchSans';
  chart.fillText('FRAME ' + String(Math.round(p * 35)).padStart(2, '0'), 15, 18);
  chart.fillStyle = '#58d9ff';
  chart.fillRect(221, 10, Math.max(2, 64 * p), 5);
}
