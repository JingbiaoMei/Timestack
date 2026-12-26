// The star trails at the top are stacked here, from separate photos: for every pixel, a canvas keeps
// the brighter of what it has and the next photo, which is what the engine's Trails does.

const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
const $ = (id) => document.getElementById(id);

// ---- Night

const PHOTOS = 48;
const KEEP_EVERY = 8; // the stack is kept after every so many photos, so that going back is quick
const ROAD = 0.9; // the photos' lowest part, a road, is left out: the slider takes its place
const FADE = 0.16; // of comet trails, with each photo

function night() {
  const canvas = $('sky');
  const slider = $('count');
  const one = document.querySelector('.one');
  const c = canvas.getContext('2d');
  const small = Math.max(innerWidth, innerHeight * 1.2) * Math.min(devicePixelRatio, 2) < 1300;
  const [width, height] = small ? [960, 540] : [1600, 900];
  const photos = [];
  let kind = 'trails';
  let wanted = 1;
  let playing = !still;
  let stack = surface();
  let done = 0;
  let kept = new Map();
  let running = false;
  let last = 0;

  function surface(from) {
    const s = new OffscreenCanvas(width, height).getContext('2d', { alpha: false });
    if (from) s.drawImage(from.canvas, 0, 0);
    return s;
  }

  function add(photo) {
    if (kind === 'comet' && done > 0) {
      stack.globalCompositeOperation = 'source-over';
      stack.fillStyle = `rgb(0 0 0 / ${FADE})`;
      stack.fillRect(0, 0, width, height);
    }
    stack.globalCompositeOperation = done ? 'lighten' : 'copy';
    stack.drawImage(photo, 0, 0);
    done++;
    if (done % KEEP_EVERY === 0 && !kept.has(done)) kept.set(done, surface(stack));
  }

  function backTo(n) {
    const from = Math.max(0, ...[...kept.keys()].filter((k) => k <= n));
    stack = from ? surface(kept.get(from)) : surface();
    done = from;
  }

  function draw() {
    const scale = Math.min(devicePixelRatio, 2);
    const [w, h] = [Math.round(canvas.clientWidth * scale), Math.round(canvas.clientHeight * scale)];
    if (canvas.width !== w) canvas.width = w;
    if (canvas.height !== h) canvas.height = h;
    // Fills the space, around the pole the stars turn about.
    const size = Math.max(w / width, h / (height * ROAD));
    const [sw, sh] = [w / size, h / size];
    const sx = Math.min(Math.max(width * 0.36 - sw * 0.42, 0), width - sw);
    c.drawImage(stack.canvas, sx, height * ROAD - sh, sw, sh, 0, 0, w, h);
    $('count-text').value = `${done} of ${PHOTOS}`;
    const share = (done - 1) / (PHOTOS - 1);
    slider.style.setProperty('--at', `${share * 100}%`);
    one.style.setProperty('--stretch', `${50 + share * (widest - 50)}%`);
    if (playing || slider !== document.activeElement) slider.value = done;
  }

  // As wide as the second line can stretch in this window.
  let widest = 150;
  function measure() {
    const room = one.parentElement.clientWidth;
    one.style.display = 'inline-block';
    for (widest = 150; widest > 50; widest -= 5) {
      one.style.setProperty('--stretch', `${widest}%`);
      if (one.offsetWidth <= room) break;
    }
    one.style.display = '';
  }

  function step(now) {
    // While it plays, a photo every so often, slower at first: the first ones change the most.
    if (playing && now - last > 60 + 260 / (done + 1)) {
      last = now;
      if (wanted < PHOTOS && photos[wanted]) wanted++;
      if (wanted === PHOTOS) playing = false;
    }
    if (wanted < done) backTo(wanted);
    let budget = 6;
    while (done < wanted && photos[done] && budget--) add(photos[done]);
    draw();
    running = playing || done !== wanted;
    if (running) requestAnimationFrame(step);
  }
  function run() {
    if (!running) requestAnimationFrame(step);
    running = true;
  }

  async function load(i) {
    const address = `media/${small ? 'night-small' : 'night'}/${String(i + 1).padStart(2, '0')}.webp`;
    for (let attempt = 0; attempt < 3 && !photos[i]; attempt++) {
      const image = new Image();
      image.src = attempt ? `${address}?${attempt}` : address;
      photos[i] = await image.decode().then(() => image, () => null);
    }
    // One that cannot be had is left out, so that the rest still stack.
    photos[i] ??= surface().canvas;
    run();
  }

  slider.addEventListener('input', () => {
    playing = false;
    wanted = +slider.value;
    run();
  });
  for (const button of document.querySelectorAll('[data-kind]')) {
    button.addEventListener('click', () => {
      kind = button.dataset.kind;
      for (const b of document.querySelectorAll('[data-kind]')) b.setAttribute('aria-pressed', String(b === button));
      [kept, stack, done] = [new Map(), surface(), 0];
      wanted = still ? PHOTOS : 1;
      playing = !still;
      run();
    });
  }
  document.fonts.ready.then(() => { measure(); draw(); });
  new ResizeObserver(() => { measure(); draw(); }).observe(canvas);

  (async () => {
    await load(0);
    if (still) wanted = PHOTOS;
    // A few at a time, in order.
    let next = 1;
    const worker = async () => { while (next < PHOTOS) await load(next++); };
    await Promise.all(Array.from({ length: 6 }, worker));
  })();
}

// ---- Pictures made from more and more photos

function steps(figure) {
  const counts = figure.dataset.steps.split(' ');
  const slider = figure.querySelector('input');
  const pictures = figure.querySelectorAll('.frame img');
  const show = () => {
    const at = +slider.value;
    // The ones below stay, so that nothing shines through while one fades in.
    pictures.forEach((p, i) => p.classList.toggle('on', i <= at));
    figure.querySelector('output').value = `${counts[at]} of ${counts.at(-1)}`;
    slider.setAttribute('aria-valuetext', `${counts[at]} of ${counts.at(-1)}`);
    slider.style.setProperty('--at', `${(at / (counts.length - 1)) * 100}%`);
    figure.querySelectorAll('.exposures img').forEach((e) => e.classList.toggle('on', +e.dataset.from <= at + 1));
  };
  slider.addEventListener('input', () => { clearInterval(playing); show(); });
  show();
  // Once, when it comes into view.
  let playing;
  new IntersectionObserver((entries, observer) => {
    if (!entries.some((e) => e.isIntersecting)) return;
    observer.disconnect();
    if (still) {
      slider.value = slider.max;
      return show();
    }
    playing = setInterval(() => {
      slider.value = +slider.value + 1;
      show();
      if (slider.value === slider.max) clearInterval(playing);
    }, 700);
  }, { threshold: 0.7 }).observe(figure.querySelector('.frame'));
}

night();
document.querySelectorAll('.steps').forEach(steps);

for (const video of document.querySelectorAll('video')) {
  if (still) video.controls = true;
  else new IntersectionObserver(([e]) => (e.isIntersecting ? video.play().catch(() => {}) : video.pause()), { threshold: 0.3 }).observe(video);
}
