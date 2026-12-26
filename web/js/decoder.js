// A worker that turns JPEG files into pixels, one at a time, and lines them up once the stacker has the
// first one. Once all are in, it helps the stacker to compare them.
import { Engine } from './engine.js';

const loading = Engine.load();
let lines = false;

onmessage = async ({ data: { index, file, strip, frames, aligner } }) => {
  try {
    if (strip) {
      const engine = await loading;
      engine.call('compare', ...engine.give(strip), frames);
      const rows = engine.output();
      postMessage({ index, rows }, [rows.buffer]);
      return;
    }
    const engine = await loading;
    if (aligner) {
      engine.call('aligner', ...engine.give(aligner));
      lines = true;
      return;
    }
    engine.call('decode', ...engine.give(await file.arrayBuffer()));
    if (lines) engine.call('line_up');
    const extra = lines ? engine.view(engine.x.extra_ptr(), engine.x.extra_len()).slice() : null;
    const pixels = engine.output();
    postMessage({ index, width: engine.x.out_width(), height: engine.x.out_height(), pixels, extra }, extra ? [pixels.buffer, extra.buffer] : [pixels.buffer]);
  } catch (e) {
    postMessage({ index, error: e.message, code: e.code });
  }
};
