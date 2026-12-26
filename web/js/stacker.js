// The worker that stacks: takes the photos' pixels in order, shows the stack so far, and makes the
// picture and the video.
import { Engine, store } from './engine.js';
import { VideoMaker } from './video.js';

const PREVIEW_SIDE = 1600;
const TIFF_PREVIEW_SIDE = 4096; // the last one, shown in place of a TIFF
const PREVIEW_EVERY = 250; // ms
const FINISH_MEMORY = 128 << 20;
/** The photos' rows compared at a time take about this much. */
const STRIP_BYTES = 24 << 20;
/** Browsers may limit one private file to 2 GB, so the photos go in several. */
const FILE_BYTES = 1e9;
/** A video of trails building up ends on the finished picture for this long (s). */
const HOLD_SECONDS = 2;

let engine;
let job;
let video = null;
let videoProblem = null;
let added = 0;
/** The photos added, by their numbers in the job. */
const stacked = [];
let orientation = 1;
let lastPreview = 0;
let frames = null;
let size = null;
let compared = () => {};

// One message at a time, in the order they came.
let queue = Promise.resolve();
onmessage = ({ data }) => {
  // The stacker waits for these while it finishes.
  if (data.type === 'rows') return compared(data);
  queue = queue.then(() => handlers[data.type](data)).catch((e) => postMessage({ type: 'failed', error: e.message, code: e.code, needed: e.needed, free: e.free }));
};

const handlers = {
  async start(message) {
    const { files } = message;
    job = message.job;
    engine = await Engine.load();
    const [at, length] = engine.give(job.mode);
    engine.call('stack_new', at, length, job.cometLength, FINISH_MEMORY, job.lineUp ? 1 : 0);
    const exposures = await Promise.all(files.map((f) => f.slice(0, 256 << 10).arrayBuffer()));
    const stops = Float64Array.from(exposures, (start) => engine.x.exposure(...engine.give(start)));
    postMessage({ type: 'ready', first: engine.x.middle(...engine.give(stops.buffer)) });
  },

  /** The next photo: its pixels (and `extra`, if a decoder has lined it up), or why there are none. */
  async add({ index, width, height, pixels, extra, file, error }) {
    if (!error) {
      try {
        if (added === 0 && job.mode === 'median') frames = await openStore(width * height * 3, job.total);
        const at = engine.x.frame(width, height);
        engine.view(at, pixels.length).set(pixels);
        extra ? engine.call('stack_add_lined', ...engine.give(extra)) : engine.call('stack_add');
      } catch (e) {
        if (e.code) throw e;
        if (frames?.full) throw noRoom(width * height * 3 * job.total, width * height * 3 * added);
        error = e.message;
      }
    }
    if (error) {
      postMessage({ type: 'added', index, error });
      return;
    }
    added++;
    stacked.push(index);
    let aligner;
    if (added === 1) {
      size = [width, height];
      orientation = engine.call('stack_first', ...engine.give(await file.arrayBuffer()));
      if (job.video) await startVideo(width, height);
      // The decoders line up the rest, side by side. But a video of the photos as they are needs them
      // unmoved, so then the stacker does it.
      if (job.lineUp && !job.video?.plain) {
        engine.call('stack_aligner');
        aligner = engine.output();
      }
    }
    if (video) await videoFrame();
    postMessage({ type: 'added', index, aligner });
    if (performance.now() - lastPreview > PREVIEW_EVERY) preview();
  },

  async finish({ helpers }) {
    if (added === 0) {
      postMessage({ type: 'finished', added });
      return;
    }
    if (job.mode === 'median') await compareAll(helpers);
    preview(job.picture === 'tiff' ? TIFF_PREVIEW_SIDE : PREVIEW_SIDE);
    postMessage({ type: 'saving' });
    engine.call('stack_blurred');
    const blurred = [...new Uint32Array(engine.output().buffer)].map((i) => stacked[i]);
    const result = { type: 'finished', added, orientation, videoProblem, blurred };
    if (job.picture) {
      engine.call('stack_save', job.picture === 'tiff' ? 0 : 95, ...engine.give(`${job.description}: a stack of ${added} photos`));
      // Straight from the engine's memory: a TIFF can be hundreds of megabytes.
      result.picture = new Blob([engine.view(engine.x.out_ptr(), engine.x.out_len())], { type: job.picture === 'tiff' ? 'image/tiff' : 'image/jpeg' });
      engine.x.out_free();
    }
    if (video) {
      try {
        // The same frame each time, so it is made once.
        const hold = holdFrames();
        if (hold) engine.call('video_frame', 0);
        for (let i = 0; i < hold; i++) await video.add(engine.output());
        result.video = await video.finish();
        result.videoInfo = { width: video.width, height: video.height, seconds: video.count / job.video.fps, smaller: video.smaller };
      } catch (e) {
        result.videoProblem = { code: 'failed', reason: e.message };
      }
    }
    frames?.close();
    postMessage(result);
  },
};

/** Has the photos compared strip by strip, by as many helpers as there are, and takes the results in order. */
async function compareAll(helpers) {
  const [width, height] = size;
  const rows = Math.max(1, Math.min(Math.floor(STRIP_BYTES / (width * 3 * added)), Math.ceil(height / 20)));
  const strips = Math.ceil(height / rows);
  const waiting = new Map();
  let wake = () => {};
  compared = (m) => {
    waiting.set(m.index, m);
    wake();
  };
  for (let sent = 0, taken = 0; taken < strips; ) {
    while (sent < strips && sent - taken < helpers * 2) {
      engine.call('stack_strip', sent * rows, Math.min((sent + 1) * rows, height));
      const strip = engine.output();
      postMessage({ type: 'strip', index: sent, strip, frames: added }, [strip.buffer]);
      sent++;
    }
    if (!waiting.has(taken)) await new Promise((done) => (wake = done));
    for (let m; (m = waiting.get(taken)); taken++) {
      waiting.delete(taken);
      if (m.error) throw Object.assign(new Error(m.error), { code: m.code });
      engine.call('stack_finish_rows', ...engine.give(m.rows));
    }
    postMessage({ type: 'comparing', done: taken / strips });
    if (performance.now() - lastPreview > 2 * PREVIEW_EVERY) preview();
  }
}

function preview(side = PREVIEW_SIDE) {
  engine.call('stack_preview', side);
  const pixels = new Uint8ClampedArray(engine.output().buffer);
  postMessage({ type: 'preview', width: engine.x.out_width(), height: engine.x.out_height(), orientation, pixels }, [pixels.buffer]);
  lastPreview = performance.now();
}

function holdFrames() {
  return job.mode === 'lighten' && !job.video.plain ? HOLD_SECONDS * job.video.fps : 0;
}

async function startVideo(width, height) {
  const size = (shortSide) => {
    const packed = engine.x.video_size(width, height, shortSide);
    return packed ? [packed >>> 16, packed & 0xffff] : null;
  };
  try {
    video = await VideoMaker.start({ size, orientation, ...job.video });
    engine.call('video_start', video.width, video.height);
  } catch (e) {
    video = null;
    videoProblem = { code: e.code ?? 'failed', reason: e.message };
    // With no picture either, there is nothing to make.
    if (!job.picture) throw Object.assign(e, { code: e.code ?? 'video' });
  }
}

async function videoFrame() {
  engine.call('video_frame', job.video.plain ? 1 : 0);
  await video.add(engine.output());
}

const noRoom = (needed, free) => Object.assign(new Error('no room'), { code: 'room', needed: needed / 1e9, free: free / 1e9 });

/** Room for `total` frames of `bytes` each: in the browser's own private files, or in memory without them. */
async function openStore(bytes, total) {
  const { quota = Infinity, usage = 0 } = (await navigator.storage?.estimate?.().catch(() => null)) ?? {};
  let folder;
  const files = [];
  const perFile = Math.max(1, Math.floor(FILE_BYTES / bytes));
  const place = (offset) => {
    const file = Math.floor(offset / (perFile * bytes));
    return [files[file][1], { at: offset - file * perFile * bytes }];
  };
  const close = () => {
    for (const [name, file] of files) {
      file.close();
      folder.removeEntry(name).catch(() => {});
    }
  };
  try {
    folder = await (await navigator.storage.getDirectory()).getDirectoryHandle('frames', { create: true });
    // What a closed tab left behind; another tab's files are in use, and stay.
    for await (const name of folder.keys()) await folder.removeEntry(name).catch(() => {});
    const start = `${Date.now()}-${Math.random().toString(36).slice(2)}`;
    for (let i = 0; i < Math.ceil(total / perFile); i++) {
      const name = `${start}-${i}`;
      files.push([name, await (await folder.getFileHandle(name, { create: true })).createSyncAccessHandle()]);
    }
  } catch (e) {
    close();
    console.info('No private files here, so the photos are kept in memory:', e.message);
    const kept = [];
    store.write = (from) => kept.push(from.slice());
    store.read = (to, offset) => {
      const k = Math.floor(offset / bytes);
      to.set(kept[k].subarray(offset - k * bytes, offset - k * bytes + to.length));
    };
    return { close: () => kept.splice(0) };
  }
  if (bytes * total > quota - usage) {
    close();
    throw noRoom(bytes * total, quota - usage);
  }
  const opened = { full: false, close };
  store.write = (from, offset) => {
    const [file, at] = place(offset);
    try {
      if (file.write(from, at) !== from.length) throw new Error('cut short');
    } catch (e) {
      opened.full = true;
      throw e;
    }
  };
  store.read = (to, offset) => {
    const [file, at] = place(offset);
    if (file.read(to, at) !== to.length) throw new Error('cut short');
  };
  return opened;
}
