// Writes an MP4 file with one video track (ISO 14496-12 and -15).

const TIMESCALE = 90000; // 24, 25, 30 and 60 fps all divide it

const u8 = (...v) => v;
const u16 = (v) => [(v >>> 8) & 255, v & 255];
const u32 = (v) => [(v >>> 24) & 255, (v >>> 16) & 255, (v >>> 8) & 255, v & 255];
const text = (s) => [...s].map((c) => c.charCodeAt(0));
const zeros = (n) => new Array(n).fill(0);
const fixed = (v) => u32(Math.round(v * 65536));

function box(type, ...parts) {
  let length = 8;
  for (const p of parts) length += p.length;
  const out = new Uint8Array(length);
  out.set([...u32(length), ...text(type)]);
  let at = 8;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

const full = (type, version, flags, ...parts) => box(type, [version, (flags >> 16) & 255, (flags >> 8) & 255, flags & 255], ...parts);

/** The turn a player should give the picture, from the photos' EXIF orientation. */
function matrix(orientation, w, h) {
  const [a, b, c, d, x, y] = { 3: [-1, 0, 0, -1, w, h], 6: [0, 1, -1, 0, h, 0], 8: [0, -1, 1, 0, 0, w] }[orientation] ?? [1, 0, 0, 1, 0, 0];
  return [...fixed(a), ...fixed(b), ...u32(0), ...fixed(c), ...fixed(d), ...u32(0), ...fixed(x), ...fixed(y), ...u32(0x40000000)];
}

/** The codec's own set-up, for the decoder. */
function codecBox(codec, description) {
  if (codec.startsWith('avc1')) {
    if (!description) throw new Error('The encoder gave no description of its video.');
    return ['avc1', box('avcC', description)];
  }
  const [, profile, level, depth] = codec.split('.').map(Number);
  // 4:2:0 with the chroma beside every other line; BT.709; limited range.
  return ['vp09', full('vpcC', 1, 0, [profile, level, (depth << 4) | (1 << 1), 1, 1, 1, 0, 0])];
}

/** `samples` are in decoding order: {data, key, frame}, `frame` being the place it is shown at. */
export function mp4({ codec, description, width, height, fps, orientation, samples }) {
  if (!samples.length) throw new Error('The encoder gave no video.');
  const step = TIMESCALE / fps;
  const n = samples.length;
  const duration = n * step;
  // Frames shown in another order than they are decoded in need an offset each, never negative.
  const late = Math.max(0, ...samples.map((s, i) => i - s.frame));
  const reordered = samples.some((s, i) => s.frame !== i);
  const [entry, setUp] = codecBox(codec, description);

  // The samples go in chunks of one second.
  const chunks = [];
  for (let i = 0; i < n; i += fps) chunks.push(samples.slice(i, i + fps).reduce((sum, s) => sum + s.data.length, 0));
  const lastChunk = n - (chunks.length - 1) * fps;

  const moov = (dataAt) => {
    const offsets = [];
    let at = dataAt;
    for (const size of chunks) {
      offsets.push(...u32(at));
      at += size;
    }
    if (at > 0xffffffff) throw new Error('The video is over 4 GB.');
    const stbl = box('stbl',
      full('stsd', 0, 0, u32(1), box(entry,
        zeros(6), u16(1), zeros(16), u16(width), u16(height), u32(0x480000), u32(0x480000), u32(0), u16(1), zeros(32), u16(24), u16(0xffff),
        setUp, box('colr', text('nclx'), u16(1), u16(1), u16(1), u8(0)), box('pasp', u32(1), u32(1)))),
      full('stts', 0, 0, u32(1), u32(n), u32(step)),
      ...(reordered ? [full('ctts', 0, 0, u32(n), samples.flatMap((s, i) => [...u32(1), ...u32((s.frame - i + late) * step)]))] : []),
      full('stss', 0, 0, u32(samples.filter((s) => s.key).length), samples.flatMap((s, i) => (s.key ? u32(i + 1) : []))),
      full('stsc', 0, 0, ...(chunks.length > 1 && lastChunk !== fps
        ? [u32(2), u32(1), u32(fps), u32(1), u32(chunks.length), u32(lastChunk), u32(1)]
        : [u32(1), u32(1), u32(Math.min(fps, n)), u32(1)])),
      full('stsz', 0, 0, u32(0), u32(n), samples.flatMap((s) => u32(s.data.length))),
      full('stco', 0, 0, u32(chunks.length), offsets));
    return box('moov',
      full('mvhd', 0, 0, u32(0), u32(0), u32(TIMESCALE), u32(duration), u32(0x10000), u16(0x100), zeros(10), matrix(1), zeros(24), u32(2)),
      box('trak',
        full('tkhd', 0, 3, u32(0), u32(0), u32(1), u32(0), u32(duration), zeros(8), u16(0), u16(0), u16(0), u16(0), matrix(orientation, width, height), fixed(width), fixed(height)),
        ...(late ? [box('edts', full('elst', 0, 0, u32(1), u32(duration), u32(late * step), u32(0x10000)))] : []),
        box('mdia',
          full('mdhd', 0, 0, u32(0), u32(0), u32(TIMESCALE), u32(duration), u16(0x55c4), u16(0)),
          full('hdlr', 0, 0, u32(0), text('vide'), zeros(12), text('Timestack\0')),
          box('minf', full('vmhd', 0, 1, zeros(8)), box('dinf', full('dref', 0, 0, u32(1), full('url ', 0, 1))), stbl))));
  };

  const ftyp = box('ftyp', text('isom'), u32(0x200), text('isomiso2mp41'), text(entry === 'avc1' ? 'avc1' : 'vp09'));
  // The table's size does not depend on where the data starts.
  const dataAt = ftyp.length + moov(0).length + 8;
  const size = samples.reduce((sum, s) => sum + s.data.length, 8);
  return new Blob([ftyp, moov(dataAt), new Uint8Array([...u32(size), ...text('mdat')]), ...samples.map((s) => s.data)], { type: 'video/mp4' });
}
