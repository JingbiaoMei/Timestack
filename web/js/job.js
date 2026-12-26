// Makes a stack, a time lapse, or both: decoders turn the photos into pixels side by side, and one
// stacker takes them in order.

export const MAX_MEDIAN_PHOTOS = 256;

const worker = (name) => new Worker(new URL(`./${name}.js`, import.meta.url), { type: 'module' });

/** Memory for photos being decoded or waiting to be added. */
function memoryBudget() {
  const phone = matchMedia('(pointer: coarse)').matches;
  return Math.min(navigator.deviceMemory ?? 4, phone ? 2 : 8) * 0.35e9;
}

export class Job {
  /**
   * `spec` is {mode, cometLength, lineUp, picture: 'jpeg' | 'tiff' | null, video: {shortSide, fps, plain} | null,
   * description}. `on` is told: progress({done, total}), preview(...), comparing(0 to 1), saving().
   */
  constructor(files, spec, on) {
    this.files = files;
    this.spec = spec;
    this.on = on;
    this.next = 0; // the next photo to decode
    this.sent = 0; // photos handed to the stacker
    this.done = 0; // photos it has added, or could not
    this.window = 1;
    this.waiting = new Map();
    this.skipped = [];
    this.idle = [];
    this.strips = []; // rows of every photo, to compare
    this.workers = [];
    this.result = new Promise((resolve, reject) => Object.assign(this, { resolve, reject }));
    this.stacker = this.employ('stacker', (m) => this.fromStacker(m));
    // Photos of different exposures are lined up on the one in the middle: the stacker finds it.
    this.stacker.postMessage({ type: 'start', job: { ...spec, total: files.length }, files: spec.mode === 'hdr' ? files : [] });
  }

  employ(name, receive) {
    const w = worker(name);
    w.onmessage = ({ data }) => receive(data, w);
    w.onerror = (e) => {
      e.preventDefault();
      this.fail(new Error(e.message || `The ${name} could not start.`));
    };
    this.workers.push(w);
    return w;
  }

  stop() {
    this.workers.forEach((w) => w.terminate());
    this.stopped = true;
  }

  fail(error) {
    if (this.stopped) return;
    this.stop();
    this.reject(error);
  }

  addDecoder() {
    this.idle.push(this.employ('decoder', (m, w) => {
      this.idle.push(w);
      if (this.finishing) {
        this.stacker.postMessage({ type: 'rows', ...m }, m.rows ? [m.rows.buffer] : []);
        return this.compare();
      }
      if (m.code === 'memory') return this.fail(Object.assign(new Error(m.error), { code: 'memory' }));
      this.waiting.set(m.index, m);
      if (!this.sized && !m.error) this.size(m.width * m.height * 3);
      this.pass();
      this.feed();
    }));
  }

  /** Once a photo's size is known: how many to decode side by side. */
  size(bytes) {
    this.sized = true;
    // A decoder takes about twice the photo it is working on.
    const most = Math.max((navigator.hardwareConcurrency ?? 4) - 1, 1);
    // Lining it up takes a copy more.
    const decoders = Math.max(1, Math.min(most, 8, Math.floor(memoryBudget() / (bytes * (this.spec.lineUp ? 4.5 : 3)))));
    this.window = decoders + 1;
    while (this.workers.length - 1 < Math.min(decoders, this.files.length)) this.addDecoder();
  }

  /** Gives idle decoders the next photos, as long as not too many are under way. */
  feed() {
    // The others are lined up on the first good photo, so that one goes alone.
    const window = this.spec.lineUp && !this.started ? 1 : this.window;
    while (this.idle.length && this.next < this.files.length && this.next - this.done < window) {
      this.idle.pop().postMessage({ index: this.next, file: this.files[this.next] });
      this.next++;
    }
  }

  /** Gives idle helpers the next strips to compare. */
  compare() {
    while (this.idle.length && this.strips.length) {
      const strip = this.strips.shift();
      this.idle.pop().postMessage(strip, [strip.strip.buffer]);
    }
  }

  /** Hands the stacker the photos that are next in order. */
  pass() {
    for (let m; (m = this.waiting.get(this.sent)); this.sent++) {
      this.waiting.delete(this.sent);
      // The stacker reads the first good photo's details from its file.
      this.stacker.postMessage({ type: 'add', file: this.files[this.sent], ...m }, [m.pixels, m.extra].filter(Boolean).map((a) => a.buffer));
    }
  }

  fromStacker(m) {
    if (m.type === 'ready') {
      if (m.first) this.files = [this.files[m.first], ...this.files.filter((_, i) => i !== m.first)];
      this.addDecoder();
      this.feed();
    } else if (m.type === 'added') {
      this.done++;
      if (m.error) this.skipped.push({ name: this.files[m.index].name, reason: m.error });
      else this.started = true;
      if (m.aligner) this.workers.slice(1).forEach((w) => w.postMessage({ aligner: m.aligner }));
      this.on.progress({ done: this.done, total: this.files.length });
      if (this.done === this.files.length) {
        // Comparing the photos takes every worker; otherwise the decoders' memory is worth more to the
        // stacker now.
        this.finishing = true;
        if (this.spec.mode !== 'median') this.workers.slice(1).forEach((w) => w.terminate());
        this.stacker.postMessage({ type: 'finish', helpers: this.workers.length - 1 });
      } else {
        this.feed();
      }
    } else if (m.type === 'strip') {
      this.strips.push(m);
      this.compare();
    } else if (m.type === 'preview') {
      this.on.preview(m);
    } else if (m.type === 'comparing') {
      this.on.comparing(m.done);
    } else if (m.type === 'saving') {
      this.on.saving();
    } else if (m.type === 'finished') {
      this.stop();
      this.resolve({ ...m, skipped: this.skipped, blurred: (m.blurred ?? []).map((i) => this.files[i].name) });
    } else if (m.type === 'failed') {
      this.fail(Object.assign(new Error(m.error), m));
    }
  }
}
