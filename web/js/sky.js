// The start screen's sky: star trails that draw themselves over the hills.

export function drawSky(canvas) {
  const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const c = canvas.getContext('2d');
  // The same stars every time.
  let seed = 7;
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  const stars = Array.from({ length: 330 }, () => ({
    radius: Math.sqrt(random()) * 1.15, angle: random() * 2 * Math.PI, bright: 0.18 + 0.82 * random() ** 3,
    colour: ['255,214,170', '255,255,255', '178,205,255'][Math.floor(random() * 3)], width: 0.6 + random() * 1.1,
  }));
  const hills = Array.from({ length: 4 }, () => random() * 6);
  let turned = still ? 0.55 : 0.02;
  let last = 0;

  function draw() {
    const scale = Math.min(devicePixelRatio, 2);
    const [w, h] = [canvas.clientWidth, canvas.clientHeight];
    if (canvas.width !== Math.round(w * scale)) canvas.width = Math.round(w * scale);
    if (canvas.height !== Math.round(h * scale)) canvas.height = Math.round(h * scale);
    c.setTransform(scale, 0, 0, scale, 0, 0);
    const sky = c.createLinearGradient(0, 0, 0, h);
    sky.addColorStop(0, '#050816');
    sky.addColorStop(0.7, '#101a3d');
    sky.addColorStop(1, '#26305c');
    c.fillStyle = sky;
    c.fillRect(0, 0, w, h);
    const [x, y, size] = [w * 0.68, h * 0.42, Math.hypot(w, h) * 0.75];
    c.lineCap = 'round';
    for (const s of stars) {
      c.strokeStyle = `rgba(${s.colour},${s.bright})`;
      c.lineWidth = s.width;
      c.beginPath();
      c.arc(x, y, s.radius * size, s.angle, s.angle + turned);
      c.stroke();
    }
    c.fillStyle = '#04060f';
    c.beginPath();
    c.moveTo(0, h);
    for (let i = 0; i < w + 6; i += 6) {
      const u = i / w;
      c.lineTo(i, h * (0.86 - 0.05 * Math.sin(u * 5 + hills[0]) - 0.03 * Math.sin(u * 11 + hills[1]) - 0.008 * Math.sin(u * 37 + hills[2])));
    }
    c.lineTo(w, h);
    c.fill();
  }

  function step(now) {
    if (!canvas.isConnected || canvas.closest('[hidden]')) return;
    // Slower and slower towards a third of a turn.
    turned += (1.1 - turned) * Math.min((now - last) / 1000, 0.1) * 0.11;
    last = now;
    draw();
    if (turned < 1.05) requestAnimationFrame(step);
  }
  draw();
  new ResizeObserver(draw).observe(canvas);
  if (!still) requestAnimationFrame((now) => step((last = now)));
}
