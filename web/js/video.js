// Encodes video frames with the browser's own encoder (WebCodecs) into an MP4.
import { mp4 } from './mp4.js';

/** Bits per pixel per frame: about 50 Mbit/s for 4K at 30 fps, as the Android app. */
const BITS_PER_PIXEL = 0.2;
/** Frames the encoder may have waiting: each is 12 MB at 4K. */
const WAITING = 4;

/** Codecs to try, best first: H.264 plays everywhere; VP9 where a browser has no H.264 encoder. */
function codecs(width, height, fps) {
  const blocks = Math.ceil(width / 16) * Math.ceil(height / 16) * fps;
  const level = [[245760, '28'], [522240, '2a'], [983040, '33'], [2073600, '34']].find(([most]) => blocks <= most)?.[1] ?? '3c';
  return [`avc1.6400${level}`, `avc1.4d00${level}`, `avc1.42e0${level}`, 'vp09.00.51.08.01.01.01.01.00'];
}

async function chooseConfig(width, height, fps) {
  for (const codec of codecs(width, height, fps)) {
    const config = {
      codec, width, height, framerate: fps,
      bitrate: Math.round(width * height * fps * BITS_PER_PIXEL),
      latencyMode: 'quality',
      ...(codec.startsWith('avc1') && { avc: { format: 'avc' } }),
    };
    try {
      if ((await VideoEncoder.isConfigSupported(config)).supported) return config;
    } catch {
      // Not even a codec this browser knows.
    }
  }
  return null;
}

export class VideoMaker {
  /** `size(shortSide)` gives the video's size. HD is tried if the browser cannot encode 4K. */
  static async start({ size, shortSide, fps, orientation }) {
    if (typeof VideoEncoder === 'undefined') throw Object.assign(new Error('no VideoEncoder'), { code: 'unsupported' });
    const asked = size(shortSide);
    if (!asked) throw new Error('The photos are too small for a video.');
    for (const side of [...new Set([shortSide, 1080, 720])].filter((s) => s <= shortSide)) {
      const [width, height] = size(side);
      const config = await chooseConfig(width, height, fps);
      if (config) return new VideoMaker(config, fps, orientation, asked);
    }
    throw Object.assign(new Error('no encoder'), { code: 'unsupported' });
  }

  constructor(config, fps, orientation, asked) {
    Object.assign(this, { config, fps, orientation, width: config.width, height: config.height, count: 0 });
    this.smaller = config.width < asked[0] || config.height < asked[1] ? asked : null;
    this.samples = [];
    this.problem = null;
    this.encoder = new VideoEncoder({
      output: (chunk, metadata) => {
        const data = new Uint8Array(chunk.byteLength);
        chunk.copyTo(data);
        this.samples.push({ data, key: chunk.type === 'key', frame: Math.round((chunk.timestamp * fps) / 1e6) });
        if (metadata?.decoderConfig?.description) this.description = bytesOf(metadata.decoderConfig.description);
      },
      error: (e) => (this.problem = e),
    });
    this.encoder.configure(config);
  }

  /** The next frame: its Y, U and V planes one after another. */
  async add(yuv) {
    while (this.encoder.encodeQueueSize >= WAITING && !this.problem) await new Promise((done) => setTimeout(done, 2));
    if (this.problem) throw this.problem;
    const frame = new VideoFrame(yuv, {
      format: 'I420', codedWidth: this.width, codedHeight: this.height,
      timestamp: Math.round((this.count * 1e6) / this.fps), duration: Math.round(1e6 / this.fps),
      colorSpace: { primaries: 'bt709', transfer: 'bt709', matrix: 'bt709', fullRange: false },
    });
    this.encoder.encode(frame, { keyFrame: this.count % this.fps === 0 });
    frame.close();
    this.count++;
  }

  async finish() {
    await this.encoder.flush();
    if (this.problem) throw this.problem;
    this.encoder.close();
    return mp4({ codec: this.config.codec, description: this.description, width: this.width, height: this.height, fps: this.fps, orientation: this.orientation, samples: this.samples });
  }
}

function bytesOf(source) {
  return source instanceof ArrayBuffer ? new Uint8Array(source) : new Uint8Array(source.buffer, source.byteOffset, source.byteLength);
}
