import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import zlib from 'node:zlib';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const outDir = path.resolve(__dirname, '../src-tauri/icons');
fs.mkdirSync(outDir, { recursive: true });

// CRC32 table for PNG chunks
const crcTable = new Uint32Array(256);
for (let n = 0; n < 256; n++) {
  let c = n;
  for (let k = 0; k < 8; k++) {
    c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
  }
  crcTable[n] = c >>> 0;
}

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = crcTable[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const t = Buffer.from(type, 'ascii');
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(Buffer.concat([t, data])), 0);
  return Buffer.concat([len, t, data, crcBuf]);
}

function encodePng(width, height, rgba) {
  const stride = width * 4;
  const raw = Buffer.alloc((stride + 1) * height);
  for (let y = 0; y < height; y++) {
    raw[y * (stride + 1)] = 0; // filter None
    rgba.copy(raw, y * (stride + 1) + 1, y * stride, (y + 1) * stride);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // RGBA
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;

  const signature = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  const compressed = zlib.deflateSync(raw, { level: 9 });
  return Buffer.concat([
    signature,
    chunk('IHDR', ihdr),
    chunk('IDAT', compressed),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

function sdRoundedBox(px, py, cx, cy, hw, hh, r) {
  const qx = Math.abs(px - cx) - (hw - r);
  const qy = Math.abs(py - cy) - (hh - r);
  const ox = Math.max(qx, 0);
  const oy = Math.max(qy, 0);
  return Math.hypot(ox, oy) + Math.min(Math.max(qx, qy), 0) - r;
}

function sdSegment(px, py, ax, ay, bx, by) {
  const pax = px - ax, pay = py - ay;
  const bax = bx - ax, bay = by - ay;
  const h = Math.max(0, Math.min(1, (pax * bax + pay * bay) / (bax * bax + bay * bay)));
  return Math.hypot(pax - bax * h, pay - bay * h);
}

function sdArcBottom(px, py, cx, cy, radius) {
  if (py >= cy) {
    return Math.abs(Math.hypot(px - cx, py - cy) - radius);
  }
  return Math.min(
    Math.hypot(px - (cx - radius), py - cy),
    Math.hypot(px - (cx + radius), py - cy)
  );
}

function blend(dst, r, g, b, a) {
  const sa = Math.max(0, Math.min(1, a));
  const da = dst[3];
  const outA = sa + da * (1 - sa);
  if (outA <= 0) {
    dst[0] = dst[1] = dst[2] = dst[3] = 0;
    return;
  }
  dst[0] = (r * sa + dst[0] * da * (1 - sa)) / outA;
  dst[1] = (g * sa + dst[1] * da * (1 - sa)) / outA;
  dst[2] = (b * sa + dst[2] * da * (1 - sa)) / outA;
  dst[3] = outA;
}

function smoothstepCoverage(dist, aa) {
  return Math.max(0, Math.min(1, 0.5 - dist / aa));
}

function renderIcon(size, { recording = false } = {}) {
  const rgba = Buffer.alloc(size * size * 4);
  const aa = 1.15 / size;
  const s = 1 / size;

  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const u = (x + 0.5) * s;
      const v = (y + 0.5) * s;
      const px = [0, 0, 0, 0];

      // Rounded Fluent squircle background (#0067C0 -> subtle depth to #005099)
      const bgDist = sdRoundedBox(u, v, 0.5, 0.5, 0.44, 0.44, 0.19);
      const bgCov = smoothstepCoverage(bgDist, aa);
      if (bgCov > 0) {
        const t = Math.max(0, Math.min(1, (v - 0.08) / 0.84));
        const br = 12 * (1 - t) + 0 * t;
        const bg = 126 * (1 - t) + 82 * t;
        const bb = 212 * (1 - t) + 158 * t;
        blend(px, br, bg, bb, bgCov);

        // Subtle inner highlight border
        const innerStroke = Math.abs(bgDist + 0.015) - 0.01;
        const stCov = smoothstepCoverage(innerStroke, aa) * 0.22 * bgCov;
        if (stCov > 0) blend(px, 140, 220, 255, stCov);
      }

      // Crisp white microphone capsule
      const micDist = sdRoundedBox(u, v, 0.5, 0.39, 0.115, 0.175, 0.115);
      const micCov = smoothstepCoverage(micDist, aa);
      if (micCov > 0) blend(px, 255, 255, 255, micCov);

      // U-shaped cradle arc
      const arcDist = sdArcBottom(u, v, 0.5, 0.46, 0.215) - 0.036;
      const arcCov = smoothstepCoverage(arcDist, aa);
      if (arcCov > 0) blend(px, 255, 255, 255, arcCov);

      // Vertical stem
      const stemDist = sdSegment(u, v, 0.5, 0.675, 0.5, 0.785) - 0.036;
      const stemCov = smoothstepCoverage(stemDist, aa);
      if (stemCov > 0) blend(px, 255, 255, 255, stemCov);

      // Base bar
      const baseDist = sdSegment(u, v, 0.38, 0.785, 0.62, 0.785) - 0.034;
      const baseCov = smoothstepCoverage(baseDist, aa);
      if (baseCov > 0) blend(px, 255, 255, 255, baseCov);

      // Recording live coral dot (top-right)
      if (recording) {
        const ringDist = Math.hypot(u - 0.78, v - 0.22) - 0.19;
        const ringCov = smoothstepCoverage(ringDist, aa);
        if (ringCov > 0) blend(px, 24, 24, 28, ringCov * 0.92);

        const dotDist = Math.hypot(u - 0.78, v - 0.22) - 0.135;
        const dotCov = smoothstepCoverage(dotDist, aa);
        if (dotCov > 0) blend(px, 255, 107, 107, dotCov);
      }

      const idx = (y * size + x) * 4;
      rgba[idx] = Math.round(Math.max(0, Math.min(255, px[0])));
      rgba[idx + 1] = Math.round(Math.max(0, Math.min(255, px[1])));
      rgba[idx + 2] = Math.round(Math.max(0, Math.min(255, px[2])));
      rgba[idx + 3] = Math.round(Math.max(0, Math.min(255, px[3] * 255)));
    }
  }
  return encodePng(size, size, rgba);
}

function buildIco(pngEntries) {
  // pngEntries: [{ size, data }]
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0); // reserved
  header.writeUInt16LE(1, 2); // icon type
  header.writeUInt16LE(pngEntries.length, 4);

  const dirEntries = [];
  let offset = 6 + 16 * pngEntries.length;
  for (const e of pngEntries) {
    const d = Buffer.alloc(16);
    d[0] = e.size >= 256 ? 0 : e.size;
    d[1] = e.size >= 256 ? 0 : e.size;
    d[2] = 0;
    d[3] = 0;
    d.writeUInt16LE(1, 4); // planes
    d.writeUInt16LE(32, 6); // bpp
    d.writeUInt32LE(e.data.length, 8);
    d.writeUInt32LE(offset, 12);
    dirEntries.push(d);
    offset += e.data.length;
  }
  return Buffer.concat([header, ...dirEntries, ...pngEntries.map(e => e.data)]);
}

function buildIcns(entries) {
  // entries: [{ type: 'ic07'|'ic08'|'ic09', data: Buffer }]
  const chunks = entries.map(({ type, data }) => {
    const header = Buffer.alloc(8);
    header.write(type, 0, 4, 'ascii');
    header.writeUInt32BE(8 + data.length, 4);
    return Buffer.concat([header, data]);
  });
  const totalLen = 8 + chunks.reduce((sum, c) => sum + c.length, 0);
  const fileHeader = Buffer.alloc(8);
  fileHeader.write('icns', 0, 4, 'ascii');
  fileHeader.writeUInt32BE(totalLen, 4);
  return Buffer.concat([fileHeader, ...chunks]);
}

const p16 = renderIcon(16);
const p32 = renderIcon(32);
const p48 = renderIcon(48);
const p64 = renderIcon(64);
const p128 = renderIcon(128);
const p256 = renderIcon(256);
const p512 = renderIcon(512);
const trayRec = renderIcon(32, { recording: true });

fs.writeFileSync(path.join(outDir, '32x32.png'), p32);
fs.writeFileSync(path.join(outDir, '128x128.png'), p128);
fs.writeFileSync(path.join(outDir, '128x128@2x.png'), p256);
fs.writeFileSync(path.join(outDir, '512x512.png'), p512);
fs.writeFileSync(path.join(outDir, 'tray-idle.png'), p32);
fs.writeFileSync(path.join(outDir, 'tray-recording.png'), trayRec);
fs.writeFileSync(
  path.join(outDir, 'icon.icns'),
  buildIcns([
    { type: 'ic07', data: p128 },
    { type: 'ic08', data: p256 },
    { type: 'ic09', data: p512 },
  ])
);
fs.writeFileSync(
  path.join(outDir, 'icon.ico'),
  buildIco([
    { size: 16, data: p16 },
    { size: 32, data: p32 },
    { size: 48, data: p48 },
    { size: 64, data: p64 },
    { size: 128, data: p128 },
    { size: 256, data: p256 },
  ])
);

console.log('Generated icons in', outDir);
