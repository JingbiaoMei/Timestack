// The page: choosing photos, setting up, making, and the result.
import { Job, MAX_MEDIAN_PHOTOS } from './job.js';
import { drawTurned, dropped, jpegs, small, thumbnail } from './photos.js';
import { drawSky } from './sky.js';
import { LANGUAGES, duration, language, setLanguage, t } from './words.js';

const $ = (id) => document.getElementById(id);

/** The kinds of stack, and the video that can show each building up (none until every photo is in). */
const KINDS = {
  lighten: { title: 'kind_trails', text: 'kind_trails_text', image: 'trails', file: 'trails', building: ['style_trails', 'style_trails_text'] },
  comet: { title: 'kind_comet', text: 'kind_comet_text', image: 'comet', file: 'comet', building: ['kind_comet', 'style_comet_text'] },
  mean: { title: 'kind_average', text: 'kind_average_text', image: 'average', file: 'average', building: ['style_average', 'style_average_text'] },
  median: { title: 'kind_median', text: 'kind_median_text', image: 'clean', file: 'clean' },
  hdr: { title: 'kind_hdr', text: 'kind_hdr_text', image: 'hdr', file: 'hdr' },
  darken: { title: 'kind_darkest', text: 'kind_darkest_text', image: 'darkest', file: 'darkest', building: ['style_darkest', 'style_darkest_text'] },
};
/** The kinds that photos can be lined up for: the others show how things move past a still camera. */
const CAN_LINE_UP = ['mean', 'median', 'hdr'];
/** Time lapse styles: what each video frame shows, and what the result is called. */
const STYLES = {
  latest: { title: 'style_plain', text: 'style_plain_text', image: 'night', file: 'timelapse', made: 'title_time_lapse' },
  comet: { title: 'kind_comet', text: 'style_comet_text', image: 'comet', file: 'comet', made: 'title_comet_time_lapse' },
  lighten: { title: 'style_trails', text: 'style_trails_text', image: 'trails', file: 'trails', made: 'title_trails_time_lapse' },
  mean: { title: 'style_average', text: 'style_average_text', image: 'average', file: 'average', made: 'title_average_time_lapse' },
  darken: { title: 'style_darkest', text: 'style_darkest_text', image: 'darkest', file: 'darkest', made: 'title_darkest_time_lapse' },
};
const HOLD_SECONDS = 2;

// The choices, remembered for next time.
const choices = Object.assign(
  { make: 'stack', kind: 'lighten', style: 'latest', length: 30, format: 'jpeg', size: 2160, fps: 30, plain: true, lineUp: true },
  JSON.parse(localStorage.getItem('choices') ?? '{}'),
);
const remember = () => localStorage.setItem('choices', JSON.stringify(choices));

let files = [];
let leftOut = new Set();
let job = null;
let result = null; // {spec, count, seconds, picture, video, ...} once something is made
let urls = [];

const kept = () => files.filter((f) => !leftOut.has(f));
/** A few exposures of one view make no time lapse, so HDR is a picture only. */
const kinds = () => Object.entries(KINDS).filter(([kind]) => kind !== 'hdr' || choices.make !== 'both');
const kind = () => (kinds().some(([k]) => k === choices.kind) ? choices.kind : 'lighten');
const mode = () => (choices.make === 'timelapse' ? choices.style : kind());
const plainVideo = () => choices.make === 'both' && (choices.plain || !KINDS[kind()].building);
const lineUp = () => choices.make !== 'timelapse' && CAN_LINE_UP.includes(kind()) && choices.lineUp;

function el(tag, properties = {}, ...children) {
  const e = Object.assign(document.createElement(tag), properties);
  e.append(...children.filter((c) => c));
  return e;
}

// ---- Words

function fillWords() {
  document.title = t('web_title');
  document.querySelectorAll('[data-t]').forEach((e) => (e.textContent = t(e.dataset.t)));
  $('gallery').replaceChildren(...Object.values(KINDS).map((k) => el('li', {},
    el('img', { src: `images/${k.image}.jpg`, alt: '', loading: 'lazy', width: 480, height: 300 }), el('strong', { textContent: t(k.title) }), el('p', { textContent: t(k.text, MAX_MEDIAN_PHOTOS) }))));
  if (files.length) {
    showPhotos();
    showSetup();
  }
  if (result) showResultWords();
}

function notice(text) {
  $('notice').textContent = text ?? '';
  $('notice').hidden = !text;
  if (text) $('notice').scrollIntoView({ block: 'nearest' });
}

// ---- Choosing photos

function choose(chosen) {
  if (job) return;
  const found = jpegs(chosen);
  if (!found.length) {
    if (chosen.length) notice(t('only_jpegs'));
    return;
  }
  notice();
  files = found;
  leftOut = new Set();
  clearResult();
  $('start').hidden = true;
  $('work').hidden = false;
  $('strip').replaceChildren(...files.map(photoButton));
  showPhotos();
  showSetup();
  showFirst();
  scrollTo({ top: 0 });
}

function photoButton(file) {
  const canvas = el('canvas');
  const button = el('button', { className: 'photo', type: 'button', title: file.name }, canvas);
  button.setAttribute('aria-label', file.name);
  button.setAttribute('aria-pressed', 'true');
  button.onclick = () => {
    if (job) return;
    leftOut.has(file) ? leftOut.delete(file) : leftOut.add(file);
    button.setAttribute('aria-pressed', String(!leftOut.has(file)));
    showPhotos();
    showSetup();
  };
  watcher.observe(Object.assign(canvas, { file }));
  return button;
}

// Thumbnails are made as they come into view: there may be hundreds.
const watcher = new IntersectionObserver((seen) => {
  for (const { isIntersecting, target } of seen) {
    if (!isIntersecting) continue;
    watcher.unobserve(target);
    thumbnail(target.file, target);
  }
}, { rootMargin: '300px' });

function showPhotos() {
  const photos = kept();
  $('photo-count').textContent = t('photos', photos.length) + (leftOut.size ? ` · ${t('left_out', leftOut.size)}` : '');
  $('photo-range').textContent = files.length > 1 ? t('first_to_last', files[0].name, files.at(-1).name) : files[0].name;
  $('keep-all').hidden = !leftOut.size;
}

async function showFirst() {
  const first = files[0];
  try {
    const image = await small(first, 1600);
    if (first === files[0] && !job && !result) drawTurned($('preview'), image, 1);
  } catch {
    // Not a photo after all; it will be skipped, and listed.
  }
}

// ---- Setting up

function radio(name, value, checked, change, ...content) {
  const input = el('input', { type: 'radio', name, value: String(value), checked });
  input.onchange = () => {
    change();
    remember();
    showSetup(input);
  };
  return el('label', {}, input, ...content);
}

function card(name, value, checked, change, { title, text, image, badge }) {
  const label = radio(name, value, checked, change,
    image && el('img', { src: `images/${image}.jpg`, alt: '' }),
    el('span', {}, el('strong', { textContent: title }), badge && el('span', { className: 'badge', textContent: badge }), el('p', { textContent: text })));
  label.className = image ? 'card' : 'card plain';
  return label;
}

function segments(name, options, chosen, change) {
  const box = el('div', { className: 'segments' }, ...options.map(([value, text]) => radio(name, value, value === chosen, () => change(value), text)));
  box.setAttribute('role', 'radiogroup');
  return box;
}

function showSetup(from) {
  // Built again after every choice, so the focus goes back to where it was.
  const focus = from && document.activeElement === from && [from.name, from.value];
  const { make } = choices;
  const n = kept().length;
  $('make').replaceChildren(...segments('make', [['stack', t('home_stack')], ['timelapse', t('home_time_lapse')], ['both', t('home_both')]], make, (v) => (choices.make = v)).childNodes);
  $('kind-title').textContent = t(make === 'timelapse' ? 'style' : 'what_to_make');
  const [all, key] = make === 'timelapse' ? [Object.entries(STYLES), 'style'] : [kinds(), 'kind'];
  $('kinds').replaceChildren(...all.flatMap(([value, k]) => {
    const chosen = mode() === value;
    const label = card(key, value, chosen, () => (choices[key] = value), { title: t(k.title), text: t(k.text, MAX_MEDIAN_PHOTOS), image: k.image });
    if (chosen && key === 'kind' && CAN_LINE_UP.includes(value)) return [label, lineUpSwitch()];
    return chosen && value === 'comet' ? [label, lengthSlider(n)] : [label];
  }));

  const save = [];
  if (make !== 'timelapse') {
    save.push(el('h2', { textContent: t(make === 'both' ? 'picture' : 'save_as') }), el('div', { className: 'cards' },
      card('format', 'jpeg', choices.format === 'jpeg', () => (choices.format = 'jpeg'), { title: 'JPEG', text: t('jpeg_text') }),
      card('format', 'tiff', choices.format === 'tiff', () => (choices.format = 'tiff'), { title: t('tiff'), text: t('tiff_text'), badge: ['mean', 'median'].includes(kind()) && t('best_for_average') })));
  }
  if (make !== 'stack') {
    save.push(el('h2', { textContent: t('video') }));
    if (make === 'both') {
      const { building } = KINDS[kind()];
      save.push(el('div', { className: 'cards' },
        card('plain', 'yes', plainVideo(), () => (choices.plain = true), { title: t('plain_time_lapse'), text: building ? t('style_plain_text') : t('two_sentences', t('style_plain_text'), t('plain_only')) }),
        building && card('plain', 'no', !plainVideo(), () => (choices.plain = false), { title: t(building[0]), text: t(building[1]) })));
    }
    const hold = mode() === 'lighten' && !plainVideo();
    save.push(
      segments('size', [[2160, '4K'], [1080, t('size_hd')]], choices.size, (v) => (choices.size = v)),
      segments('fps', [24, 30, 60].map((f) => [f, t('fps', f)]), choices.fps, (v) => (choices.fps = v)),
      el('p', { className: 'soft small', textContent: hold ? t('video_length_hold', n, n / choices.fps, HOLD_SECONDS) : t('video_length', n, n / choices.fps) }));
    if (typeof VideoEncoder === 'undefined') save.push(el('p', { className: 'warn small', textContent: t('no_video_here') }));
  }
  $('save').replaceChildren(...save);

  const tooMany = mode() === 'median' && n > MAX_MEDIAN_PHOTOS;
  $('go').disabled = n < 2 || tooMany || (make === 'timelapse' && typeof VideoEncoder === 'undefined');
  $('go').textContent = n < 2 ? t('keep_at_least_2') : tooMany ? t('up_to_photos_for_this', MAX_MEDIAN_PHOTOS) : make === 'stack' ? t('stack_photos', n) : t(make === 'both' ? 'make_both' : 'make_time_lapse');
  if (focus) document.querySelector(`input[name="${focus[0]}"][value="${focus[1]}"]`)?.focus();
}

function lineUpSwitch() {
  const input = el('input', { type: 'checkbox', name: 'lineUp', value: 'on', checked: choices.lineUp });
  input.onchange = () => {
    choices.lineUp = input.checked;
    remember();
  };
  return el('label', { className: 'switch' }, input, el('span', {}, el('strong', { textContent: t('line_up') }), el('p', { textContent: t('line_up_text') })));
}

function lengthSlider(n) {
  const text = el('span', { textContent: t('trails_fade_over', choices.length) });
  const input = el('input', { type: 'range', min: 5, max: 200, value: choices.length });
  input.oninput = () => {
    choices.length = +input.value;
    text.textContent = t('trails_fade_over', choices.length);
    remember();
  };
  return el('label', { className: 'slider' }, text, input, el('span', { className: 'soft small', textContent: t('longer_trails', n) }));
}

// ---- Making

async function make() {
  const photos = kept();
  const { make: what, format, size, fps } = choices;
  const spec = {
    make: what, mode: mode(), cometLength: choices.length, lineUp: lineUp(),
    picture: what === 'timelapse' ? null : format,
    video: what === 'stack' ? null : { shortSide: size, fps, plain: plainVideo() || mode() === 'latest' },
    description: { lighten: 'Trails', comet: 'Comet trails', mean: 'Average', median: 'Without passers-by', hdr: 'HDR', darken: 'Darkest', latest: 'Time lapse' }[mode()],
  };
  notice();
  clearResult();
  showPart('progress');
  $('progress-title').textContent = title(spec);
  $('bar').value = 0;
  $('progress-text').textContent = t('reading_first_photos');
  const started = performance.now();
  // A phone whose screen goes dark stops the page.
  const awake = await navigator.wakeLock?.request('screen').catch(() => null);
  job = new Job(photos, spec, {
    progress({ done, total }) {
      $('bar').value = done / total;
      const seconds = (performance.now() - started) / 1000;
      const left = seconds > 3 && done > 2 && done < total ? ` · ${t('about_left', duration((seconds / done) * (total - done)))}` : '';
      $('progress-text').textContent = t('done_of_photos', done, total) + left;
    },
    comparing(done) {
      $('bar').value = done;
      $('progress-text').textContent = t('comparing_percent', Math.round(done * 100));
    },
    saving: () => ($('progress-text').textContent = t('saving_result')),
    preview({ width, height, pixels, orientation }) {
      const image = new OffscreenCanvas(width, height);
      image.getContext('2d').putImageData(new ImageData(pixels, width, height), 0, 0);
      drawTurned($('preview'), image, orientation);
    },
  });
  const mine = job;
  try {
    const made = await job.result;
    result = { ...made, spec, first: photos.find((p) => !made.skipped.some((s) => s.name === p.name)) ?? photos[0], seconds: (performance.now() - started) / 1000 };
    if (made.added === 0) {
      result = null;
      const [why] = made.skipped;
      throw Object.assign(new Error(why.reason), { text: t('none_stacked_because', why.name, reason(why)) });
    }
    showResult();
  } catch (e) {
    console.error(e);
    notice(explain(e, spec));
    showPart('setup');
  } finally {
    awake?.release();
    if (job === mine) job = null;
  }
}

/** Why a photo was skipped. The engine's own words are in English. */
const reason = (skipped) => (skipped.reason.startsWith('it does not fit') ? t('does_not_fit') : skipped.reason);

function explain(e, spec) {
  if (e.text) return e.text;
  if (e.code === 'memory') return t('out_of_memory');
  if (e.code === 'unsupported') return t('no_video_here');
  if (e.code === 'room') return t('no_room_web', t(KINDS[spec.mode].title), e.needed, Math.max(e.free, 0));
  return t('went_wrong', e.message);
}

function showPart(name) {
  for (const id of ['setup', 'progress', 'result']) $(id).hidden = id !== name;
  $('choose-again').hidden = name === 'progress';
}

function title(spec) {
  if (spec.make === 'timelapse') return t(STYLES[spec.mode].made);
  return spec.make === 'both' ? t('title_both', t(KINDS[spec.mode].title)) : t(KINDS[spec.mode].title);
}

// ---- The result

function clearResult() {
  result = null;
  urls.forEach((u) => URL.revokeObjectURL(u));
  urls = [];
  for (const id of ['picture', 'video']) {
    $(id).removeAttribute('src');
    $(id).hidden = true;
  }
  $('video').load();
  $('tabs').hidden = true;
  $('preview').hidden = false;
  $('stage').classList.remove('zoomed');
}

const fileName = (kind, extension) => `${result.first.name.replace(/\.[^.]+$/, '')}_${kind}_${result.added}.${extension}`;

function showResult() {
  const { spec, picture, video } = result;
  const link = (id, blob, name) => {
    $(id).hidden = !blob;
    if (!blob) return null;
    const url = URL.createObjectURL(blob);
    urls.push(url);
    Object.assign($(id), { href: url, download: name });
    return url;
  };
  const kind = (KINDS[spec.mode] ?? STYLES[spec.mode]).file;
  const tiff = spec.picture === 'tiff';
  result.pictureName = picture && fileName(kind, tiff ? 'tif' : 'jpg');
  result.videoName = video && fileName(spec.video.plain ? 'timelapse' : kind, 'mp4');
  const pictureUrl = link('save-picture', picture, result.pictureName);
  const videoUrl = link('save-video', video, result.videoName);
  // No browser but Safari shows a TIFF: the last preview stays instead.
  if (pictureUrl && !tiff) $('picture').src = pictureUrl;
  if (videoUrl) $('video').src = videoUrl;
  $('tabs').hidden = !(picture && video);
  showSide(picture ? 'picture' : 'video');
  showResultWords();
  showPart('result');
  const shared = [picture && !tiff && new File([picture], result.pictureName, { type: picture.type }), video && new File([video], result.videoName, { type: video.type })].filter(Boolean);
  const canShare = matchMedia('(pointer: coarse)').matches && shared.length && navigator.canShare?.({ files: shared });
  $('share').hidden = !canShare;
  $('share').onclick = () => navigator.share({ files: shared }).catch(() => {});
}

function showResultWords() {
  const { spec, added, skipped, blurred, videoInfo, videoProblem, seconds } = result;
  $('result-title').textContent = title(spec);
  const photos = t('photos', added);
  const what = videoInfo ? t(spec.make === 'timelapse' ? 'summary_time_lapse_fps' : 'summary_video_fps', photos, videoInfo.seconds, spec.video.fps) : photos;
  $('result-text').textContent = `${what} · ${t('made_in', duration(Math.max(seconds, 1)))}`;
  const notes = [];
  if (blurred.length) notes.push(t('blurred_photos', blurred.join(', ')));
  if (videoInfo?.smaller) notes.push(t('video_smaller_web', videoInfo.width, videoInfo.height, ...videoInfo.smaller, spec.video.fps));
  if (videoProblem) notes.push(videoProblem.code === 'unsupported' ? t('no_video_here') : t('no_video', videoProblem.reason));
  $('result-notes').textContent = notes.join(' ');
  $('result-notes').hidden = !notes.length;
  $('skipped').hidden = !skipped.length;
  $('skipped').firstElementChild.textContent = t('photos_skipped', skipped.length);
  $('skipped').lastElementChild.replaceChildren(...skipped.map((s) => el('li', { textContent: `${s.name}: ${reason(s)}` })));
}

function showSide(side) {
  const tiff = result.spec.picture === 'tiff';
  $('preview').hidden = !(side === 'picture' && tiff);
  $('picture').hidden = !(side === 'picture' && !tiff);
  $('video').hidden = side !== 'video';
  $('stage').classList.remove('zoomed');
  side === 'video' ? $('video').play().catch(() => {}) : $('video').pause();
  for (const s of ['picture', 'video']) $(`tab-${s}`).setAttribute('aria-selected', String(s === side));
}

// ---- Samples

async function sample(name) {
  const buttons = document.querySelectorAll('.sample');
  buttons.forEach((b) => (b.disabled = true));
  try {
    const { photos } = (await (await fetch('samples/samples.json')).json())[name];
    choose(await Promise.all(photos.map(async (p) => new File([await (await fetch(`samples/${name}/${p}`)).blob()], p, { type: 'image/jpeg' }))));
    // What suits the scene; it stays the visitor's own choice.
    if (name === 'valley') choices.make = 'stack';
    if (choices.make !== 'timelapse') choices.kind = { night: 'lighten', square: 'median', valley: 'hdr' }[name];
    showSetup();
  } catch (e) {
    notice(t('went_wrong', e.message));
  } finally {
    buttons.forEach((b) => (b.disabled = false));
  }
}

// ---- Starting up

async function start() {
  await setLanguage(localStorage.getItem('language'));
  $('language').append(...Object.entries(LANGUAGES).map(([tag, name]) => el('option', { value: tag, textContent: name, lang: tag })));
  $('language').value = language;
  $('language').onchange = async () => {
    localStorage.setItem('language', $('language').value);
    await setLanguage($('language').value);
    fillWords();
  };
  fillWords();
  drawSky($('sky'));
  if (typeof WebAssembly === 'undefined' || typeof OffscreenCanvas === 'undefined') notice(t('too_old'));

  $('choose-photos').onclick = () => $('pick-photos').click();
  $('choose-folder').onclick = () => $('pick-folder').click();
  // Phones have no folders to choose.
  $('choose-folder').hidden = !('webkitdirectory' in HTMLInputElement.prototype) || (matchMedia('(pointer: coarse)').matches && /iPhone|iPad|Android/.test(navigator.userAgent));
  for (const id of ['pick-photos', 'pick-folder']) {
    $(id).onchange = () => {
      choose([...$(id).files]);
      $(id).value = '';
    };
  }
  addEventListener('dragover', (e) => {
    e.preventDefault();
    $('drop').classList.add('over');
  });
  addEventListener('dragleave', (e) => e.relatedTarget ?? $('drop').classList.remove('over'));
  addEventListener('drop', async (e) => {
    e.preventDefault();
    $('drop').classList.remove('over');
    choose(await dropped(e.dataTransfer));
  });
  document.querySelectorAll('.sample').forEach((b) => (b.onclick = () => sample(b.dataset.sample)));

  $('keep-all').onclick = () => {
    leftOut.clear();
    document.querySelectorAll('.photo').forEach((b) => b.setAttribute('aria-pressed', 'true'));
    showPhotos();
    showSetup();
  };
  $('choose-again').onclick = () => {
    clearResult();
    files = [];
    notice();
    showPart('setup');
    $('work').hidden = true;
    $('start').hidden = false;
  };
  $('setup').onsubmit = (e) => {
    e.preventDefault();
    make();
  };
  $('stop').onclick = () => {
    job?.stop();
    job = null;
    showPart('setup');
    showFirst();
  };
  $('again').onclick = () => {
    clearResult();
    showPart('setup');
    showSetup();
    showFirst();
  };
  $('tab-picture').onclick = () => showSide('picture');
  $('tab-video').onclick = () => showSide('video');
  $('picture').onclick = () => {
    const img = $('picture');
    if ($('stage').classList.toggle('zoomed')) {
      // A pixel of the picture for each of the screen's, which on most phones and many laptops are finer than
      // the page's. A small picture, which that would not make bigger, gets one for each of the page's.
      const real = img.naturalWidth / devicePixelRatio;
      const fitted = Math.min($('stage').clientWidth, ($('stage').clientHeight * img.naturalWidth) / img.naturalHeight);
      img.style.setProperty('--real', real > fitted * 1.2 ? `${real}px` : 'auto');
    }
  };
  addEventListener('beforeunload', (e) => job && e.preventDefault());
}

start()
  .catch((e) => {
    console.error(e);
    // There may be no words in any language yet.
    notice('Timestack could not load. Check the connection, then reload the page.');
  })
  // The page is hidden until now: without its words, and deaf to clicks, it would only look ready.
  .finally(() => (document.documentElement.dataset.ready = ''));
