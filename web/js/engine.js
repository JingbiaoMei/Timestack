// The engine (web/engine, WebAssembly), wrapped for the workers. Every worker has one of its own.

/** The frames a stack without passers-by keeps; set by the stacker before it adds the first one. */
export const store = { write: () => 0, read: () => 0 };

export class Engine {
  static async load(url = new URL('../engine.wasm', import.meta.url)) {
    let x;
    const bytes = (at, length) => new Uint8Array(x.memory.buffer, at, length);
    const imports = {
      timestack: {
        frames_write: (from, length, offset) => attempt(() => store.write(bytes(from, length), offset)),
        frames_read: (to, length, offset) => attempt(() => store.read(bytes(to, length), offset)),
      },
    };
    const response = await fetch(url);
    if (!response.ok) throw new Error(`The engine could not be loaded (${response.status}).`);
    const { instance } = await WebAssembly.instantiate(await response.arrayBuffer(), imports);
    x = instance.exports;
    x.init();
    return new Engine(x);
  }

  constructor(x) {
    this.x = x;
  }

  /** Calls the engine's `name`; throws its reason if it returns 0 (or crashes). */
  call(name, ...args) {
    let result;
    try {
      result = this.x[name](...args);
    } catch (e) {
      const reason = this.reason();
      // Running out of memory ends in a crash like any other.
      const memory = /alloc|memory|capacity/i.test(`${reason} ${e.message}`) || !reason;
      throw Object.assign(new Error(reason || e.message), { code: memory ? 'memory' : 'crash' });
    }
    if (result === 0) throw new Error(this.reason());
    return result;
  }

  reason() {
    return new TextDecoder().decode(this.view(this.x.error_ptr(), this.x.error_len()));
  }

  view(at, length) {
    return new Uint8Array(this.x.memory.buffer, at, length);
  }

  /** Copies `data` (bytes or text) into the engine: the pointer and length to hand to a call. */
  give(data) {
    const from = typeof data === 'string' ? new TextEncoder().encode(data) : new Uint8Array(data);
    let at;
    try {
      at = this.x.alloc(from.length);
    } catch (e) {
      throw Object.assign(new Error(e.message), { code: 'memory' });
    }
    this.view(at, from.length).set(from);
    return [at, from.length];
  }

  /** A copy of what the last call made. */
  output() {
    return this.view(this.x.out_ptr(), this.x.out_len()).slice();
  }
}

function attempt(f) {
  try {
    f();
    return 1;
  } catch (e) {
    console.error(e);
    return 0;
  }
}
