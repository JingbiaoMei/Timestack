// The chosen photos: finding the JPEGs, their order, and small pictures of them.

const order = new Intl.Collator('en', { numeric: true, sensitivity: 'base' });
const isJpeg = (file) => /\.jpe?g$/i.test(file.name) && !file.name.startsWith('._');

/** The JPEGs among `files`, in name order. */
export function jpegs(files) {
  return [...files].filter(isJpeg).sort((a, b) => order.compare(a.webkitRelativePath || a.name, b.webkitRelativePath || b.name));
}

/** Every file dropped, looking into folders. */
export async function dropped(transfer) {
  const entries = [...transfer.items].map((i) => i.webkitGetAsEntry?.()).filter(Boolean);
  if (!entries.length) return [...transfer.files];
  const files = [];
  const open = async (entry) => {
    if (entry.isFile) {
      files.push(await new Promise((done, failed) => entry.file(done, failed)));
      return;
    }
    const reader = entry.createReader();
    // A folder is read a part at a time, until a part is empty.
    for (let part; (part = await new Promise((done, failed) => reader.readEntries(done, failed))).length; ) {
      for (const e of part) await open(e);
    }
  };
  for (const entry of entries) await open(entry);
  return files;
}

/** The thumbnail most cameras put in a JPEG, and how the photo is turned; much quicker than decoding it. */
async function embedded(file) {
  const bytes = new DataView(await file.slice(0, 128 << 10).arrayBuffer());
  try {
    let at = 2;
    while (bytes.getUint16(at) !== 0xffe1 || bytes.getUint32(at + 4) !== 0x45786966) {
      if (bytes.getUint8(at) !== 0xff || bytes.getUint8(at + 1) === 0xda) return {};
      at += 2 + bytes.getUint16(at + 2);
    }
    const tiff = at + 10;
    const little = bytes.getUint16(tiff) === 0x4949;
    const u16 = (o) => bytes.getUint16(tiff + o, little);
    const u32 = (o) => bytes.getUint32(tiff + o, little);
    const entry = (directory, tag) => {
      for (let i = 0; i < u16(directory); i++) if (u16(directory + 2 + i * 12) === tag) return directory + 10 + i * 12;
      return null;
    };
    const main = u32(4);
    const turned = entry(main, 0x112);
    const orientation = turned ? u16(turned) : 1;
    const second = u32(main + 2 + u16(main) * 12);
    const [from, length] = second ? [entry(second, 0x201), entry(second, 0x202)] : [];
    if (!from || !length) return { orientation };
    const start = tiff + u32(from);
    return { orientation, thumbnail: file.slice(start, start + u32(length), 'image/jpeg') };
  } catch {
    return {};
  }
}

/** Draws `image` turned as the EXIF `orientation` says, filling `canvas` (which takes its shape). */
export function drawTurned(canvas, image, orientation, width = image.width, height = image.height) {
  const sideways = orientation >= 5;
  [canvas.width, canvas.height] = sideways ? [height, width] : [width, height];
  const c = canvas.getContext('2d');
  c.setTransform(...({
    2: [-1, 0, 0, 1, width, 0], 3: [-1, 0, 0, -1, width, height], 4: [1, 0, 0, -1, 0, height],
    5: [0, 1, 1, 0, 0, 0], 6: [0, 1, -1, 0, height, 0], 7: [0, -1, -1, 0, height, width], 8: [0, -1, 1, 0, 0, width],
  }[orientation] ?? [1, 0, 0, 1, 0, 0]));
  c.drawImage(image, 0, 0, width, height);
}

const jobs = [];
let running = 0;

/** Draws a small picture of `file` into `canvas`, a few at a time. */
export function thumbnail(file, canvas) {
  jobs.push(async () => {
    if (!canvas.isConnected) return;
    const { thumbnail: small, orientation = 1 } = await embedded(file);
    if (small) {
      const image = await createImageBitmap(small, { imageOrientation: 'none' }).catch(() => null);
      if (image) return drawTurned(canvas, image, orientation);
    }
    const image = await createImageBitmap(file, { resizeWidth: 252, resizeQuality: 'medium' });
    drawTurned(canvas, image, 1);
    image.close();
  });
  work();
}

function work() {
  while (running < 2 && jobs.length) {
    running++;
    jobs.shift()().catch(() => {}).finally(() => {
      running--;
      work();
    });
  }
}

/** A photo at up to `width` pixels wide, upright. */
export const small = (file, width) => createImageBitmap(file, { resizeWidth: width, resizeQuality: 'medium' });
