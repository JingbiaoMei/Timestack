// A worker that turns JPEG files into pixels, one at a time. Once all are in, it helps the stacker to
// compare them.
import { Engine } from './engine.js';

const loading = Engine.load();

onmessage = async ({ data: { index, file, strip, frames } }) => {
  try {
    if (strip) {
      const engine = await loading;
      engine.call('compare', ...engine.give(strip), frames);
      const rows = engine.output();
      postMessage({ index, rows }, [rows.buffer]);
      return;
    }
    const engine = await loading;
    engine.call('decode', ...engine.give(await file.arrayBuffer()));
    const pixels = engine.output();
    postMessage({ index, width: engine.x.out_width(), height: engine.x.out_height(), pixels }, [pixels.buffer]);
  } catch (e) {
    postMessage({ index, error: e.message, code: e.code });
  }
};
