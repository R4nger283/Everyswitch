// Draws the icon, the cover of the README, the picture that is shown when somebody shares the website and the two of
// the setup, all with the shapes of the website (docs/shapes.js):
//   node tools/drawings.mjs [sheet.png]
// The sheet shows all sizes of the icon next to each other.

import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { deflateSync } from 'node:zlib';

import { flatten, toggle, wall } from '../docs/shapes.js';

const root = new URL('../', import.meta.url);
const [LIGHT, DARK] = [[0x36, 0x7b, 0x6e], [0x0c, 0x2a, 0x30]];

/** The switch on its square of 1024 units. Small sizes get fewer triangles and a thicker edge. */
function icon(size) {
  const small = size <= 24;
  const look = { fall: [-0.26, -0.12], ...(small ? { steps: 4, rim: 0.5, bulge: 1.1 } : { rim: size <= 48 ? 0.44 : 0.38, bulge: 1.06 }) };
  const triangles = flatten(toggle(1, look), { turn: -0.1, lift: 0.36, roll: 0.78, size: small ? 290 : 268, uneven: small ? 0 : 0.08 });
  // In the middle of the square, whatever its shape is.
  const middle = [0, 1].map((axis) => {
    const all = triangles.flatMap(({ points }) => points.map((p) => p[axis]));
    return (Math.min(...all) + Math.max(...all)) / 2;
  });
  for (const triangle of triangles) triangle.points = triangle.points.map((p) => p.map((v, axis) => v - middle[axis] + 512));
  return { triangles, edge: small ? 0 : 32, corner: small ? 210 : 216 };
}

function svg() {
  const { triangles, edge, corner } = icon(1024);
  const side = 1024 - 2 * edge;
  const hex = (rgb) => `#${rgb.map((value) => value.toString(16).padStart(2, '0')).join('')}`;
  const shapes = triangles.map(({ points, rgb }) => `<path d="M${points.map((p) => p.map((v) => v.toFixed(0)).join(' ')).join('L')}z" fill="${hex(rgb)}" stroke="${hex(rgb)}"/>`);
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024">
<defs><linearGradient id="g" x1=".2" y1="0" x2=".8" y2="1"><stop offset="0" stop-color="${hex(LIGHT)}"/><stop offset="1" stop-color="${hex(DARK)}"/></linearGradient></defs>
<rect x="${edge}" y="${edge}" width="${side}" height="${side}" rx="${corner}" fill="url(#g)"/>
<g stroke-width="1.5" stroke-linejoin="round">
${shapes.join('\n')}
</g>
</svg>
`;
}

/** Paints the icon as `size` by `size` pixels of red, green, blue and alpha. */
function pixels(size) {
  const { triangles, edge, corner } = icon(size);
  const finer = size > 128 ? 4 : 8;
  const wide = size * finer;
  const unit = 1024 / wide;
  const big = new Uint8Array(wide * wide * 4);
  const inside = (x, y) => {
    const [dx, dy] = [Math.max(edge + corner - x, x - (1024 - edge - corner), 0), Math.max(edge + corner - y, y - (1024 - edge - corner), 0)];
    return x >= edge && y >= edge && x <= 1024 - edge && y <= 1024 - edge && dx * dx + dy * dy <= corner * corner;
  };
  for (let row = 0; row < wide; row += 1) {
    for (let column = 0; column < wide; column += 1) {
      const [x, y] = [(column + 0.5) * unit, (row + 0.5) * unit];
      if (!inside(x, y)) continue;
      // Like the gradient of the SVG, from the top left to the bottom right.
      const way = Math.max(0, Math.min(1, ((x / 1024 - 0.2) * 0.6 + y / 1024) / 1.36));
      big.set([...LIGHT.map((value, i) => value + (DARK[i] - value) * way), 255], (row * wide + column) * 4);
    }
  }
  for (const { points, rgb } of triangles) {
    const [a, b, c] = points.map((p) => p.map((v) => v / unit));
    const [top, bottom] = [Math.max(0, Math.floor(Math.min(a[1], b[1], c[1]))), Math.min(wide - 1, Math.ceil(Math.max(a[1], b[1], c[1])))];
    for (let row = top; row <= bottom; row += 1) {
      const y = row + 0.5;
      const cuts = [[a, b], [b, c], [c, a]].filter(([p, q]) => p[1] <= y !== q[1] <= y).map(([p, q]) => p[0] + ((y - p[1]) / (q[1] - p[1])) * (q[0] - p[0]));
      if (cuts.length < 2) continue;
      const [from, to] = [Math.max(0, Math.ceil(Math.min(...cuts) - 0.5)), Math.min(wide - 1, Math.floor(Math.max(...cuts) - 0.5))];
      for (let column = from; column <= to; column += 1) {
        const at = (row * wide + column) * 4;
        if (big[at + 3]) big.set(rgb, at);
      }
    }
  }
  const out = new Uint8Array(size * size * 4);
  for (let i = 0; i < size * size; i += 1) {
    const sum = [0, 0, 0, 0];
    for (let y = 0; y < finer; y += 1) {
      for (let x = 0; x < finer; x += 1) {
        const at = ((Math.floor(i / size) * finer + y) * wide + (i % size) * finer + x) * 4;
        if (!big[at + 3]) continue;
        for (let channel = 0; channel < 3; channel += 1) sum[channel] += big[at + channel];
        sum[3] += 1;
      }
    }
    if (sum[3]) out.set([...sum.slice(0, 3).map((v) => Math.round(v / sum[3])), Math.round((sum[3] * 255) / finer ** 2)], i * 4);
  }
  return out;
}

const crcs = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
const crc = (data) => (data.reduce((c, byte) => crcs[(c ^ byte) & 255] ^ (c >>> 8), 0xffffffff) ^ 0xffffffff) >>> 0;

function png(wide, high, data) {
  const chunk = (name, body) => {
    const out = Buffer.alloc(body.length + 12);
    out.writeUInt32BE(body.length, 0);
    out.write(name, 4, 'latin1');
    out.set(body, 8);
    out.writeUInt32BE(crc(out.subarray(4, body.length + 8)), body.length + 8);
    return out;
  };
  const head = Buffer.from([0, 0, 0, 0, 0, 0, 0, 0, 8, 6, 0, 0, 0]);
  head.writeUInt32BE(wide, 0);
  head.writeUInt32BE(high, 4);
  const rows = Buffer.alloc((wide * 4 + 1) * high);
  for (let y = 0; y < high; y += 1) rows.set(data.subarray(y * wide * 4, (y + 1) * wide * 4), y * (wide * 4 + 1) + 1);
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', head), chunk('IDAT', deflateSync(rows, { level: 9 })), chunk('IEND', Buffer.alloc(0))]);
}

const drawn = new Map();
const picture = (size) => {
  if (!drawn.has(size)) drawn.set(size, pixels(size));
  return drawn.get(size);
};
const file = (size) => png(size, size, picture(size));

function ico(sizes) {
  const files = sizes.map(file);
  const head = Buffer.alloc(6 + 16 * sizes.length);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(sizes.length, 4);
  let offset = head.length;
  sizes.forEach((size, i) => {
    const at = 6 + 16 * i;
    head[at] = head[at + 1] = size % 256;
    head.writeUInt16LE(1, at + 4);
    head.writeUInt16LE(32, at + 6);
    head.writeUInt32LE(files[i].length, at + 8);
    head.writeUInt32LE(offset, at + 12);
    offset += files[i].length;
  });
  return Buffer.concat([head, ...files]);
}

/** As the setup wants its pictures. */
function bmp(wide, high, data) {
  const row = Math.ceil((wide * 3) / 4) * 4;
  const out = Buffer.alloc(54 + row * high);
  out.write('BM', 0, 'latin1');
  for (const [at, value] of [[2, out.length], [10, 54], [14, 40], [18, wide], [22, high], [34, row * high]]) out.writeUInt32LE(value, at);
  out.writeUInt16LE(1, 26);
  out.writeUInt16LE(24, 28);
  // From the bottom to the top, and blue comes first.
  for (let i = 0; i < wide * high; i += 1) for (let k = 0; k < 3; k += 1) out[54 + (high - 1 - Math.floor(i / wide)) * row + (i % wide) * 3 + k] = data[i * 4 + 2 - k];
  return out;
}

/**
 * A wall with the switch and, if there is a `nameAt`, the name on it. `switchAt` and `nameAt` are middles, `letters` is
 * the size of the font. A small picture needs a `wallSize` below 1 to have more than two or three triangles.
 */
function banner(w, h, { unit, switchAt, letters, nameAt, wallSize = 1, save = png }) {
  const finer = 4;
  const [wide, high] = [w * finer, h * finer];
  const big = new Uint8Array(wide * high * 3);
  // Fills everything inside the outlines; an outline that runs the other way around cuts a hole.
  const fill = (outlines, rgb, cover = 1) => {
    const edges = outlines.flatMap((outline) => outline.map((p, i) => [p, outline[(i + 1) % outline.length]].map((q) => q.map((v) => v * finer))));
    const ys = edges.flat().map((p) => p[1]);
    for (let row = Math.max(0, Math.floor(Math.min(...ys))); row <= Math.min(high - 1, Math.max(...ys)); row += 1) {
      const y = row + 0.5;
      const cuts = edges.filter(([p, q]) => p[1] <= y !== q[1] <= y).map(([p, q]) => [p[0] + ((y - p[1]) / (q[1] - p[1])) * (q[0] - p[0]), q[1] > p[1] ? 1 : -1]).sort((p, q) => p[0] - q[0]);
      let inside = 0;
      cuts.forEach(([x, way], i) => {
        inside += way;
        if (!inside || !cuts[i + 1]) return;
        for (let column = Math.max(0, Math.ceil(x - 0.5)); column <= Math.min(wide - 1, cuts[i + 1][0] - 0.5); column += 1) {
          const at = (row * wide + column) * 3;
          for (let k = 0; k < 3; k += 1) big[at + k] += Math.round((rgb[k] - big[at + k]) * cover);
        }
      });
    }
  };
  for (const { points, rgb } of wall(w / wallSize, h / wallSize)) fill([points.map((p) => p.map((v) => v * wallSize))], rgb);
  const triangles = flatten(toggle(1), { turn: 0.42, lift: 0.42, size: unit, at: switchAt });
  fill(triangles.map(({ points }) => points.map(([x, y]) => [x + unit * 0.16, y + unit * 0.22])), [6, 26, 30], 0.36);
  for (const { points, rgb } of triangles) fill([points], rgb);
  // The letters are outlines of Inter (weight 760), a thousand units to the size of the font.
  const name = readFileSync(new URL('title-outlines.txt', import.meta.url), 'utf8').split(';').map((outline) => outline.split(' ').map((p) => p.split(',').map(Number)));
  const [left, right] = [Math.min, Math.max].map((edge) => edge(...name.flat().map((p) => p[0])));
  if (nameAt) fill(name.map((outline) => outline.map(([x, y]) => [nameAt[0] + ((x - (left + right) / 2) * letters) / 1000, nameAt[1] - ((y - 364) * letters) / 1000])), [0xfb, 0xf3, 0xe6]);
  const out = new Uint8Array(w * h * 4).fill(255);
  for (let i = 0; i < w * h; i += 1) {
    for (let k = 0; k < 3; k += 1) {
      let sum = 0;
      for (let y = 0; y < finer; y += 1) for (let x = 0; x < finer; x += 1) sum += big[((Math.floor(i / w) * finer + y) * wide + (i % w) * finer + x) * 3 + k];
      out[i * 4 + k] = Math.round(sum / finer ** 2);
    }
  }
  return save(w, h, out);
}

const SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256];
const write = (path, data) => {
  mkdirSync(new URL('./', new URL(path, root)), { recursive: true });
  writeFileSync(new URL(path, root), data);
  console.log(`${path}: ${data.length} bytes`);
};
const drawing = svg();
write('ui/icon.svg', drawing);
write('docs/icon.svg', drawing);
write('app/icons/icon.ico', ico(SIZES));
for (const [name, size] of [['32x32', 32], ['64x64', 64], ['128x128', 128], ['128x128@2x', 256], ['icon', 512]]) write(`app/icons/${name}.png`, file(size));
write('images/cover.png', banner(1600, 480, { unit: 134, switchAt: [330, 236], letters: 158, nameAt: [1070, 240] }));
write('docs/img/share.png', banner(1280, 640, { unit: 122, switchAt: [630, 232], letters: 148, nameAt: [640, 508] }));
write('app/installer/side.bmp', banner(164, 314, { unit: 34, switchAt: [80, 122], letters: 24, nameAt: [82, 216], wallSize: 0.4, save: bmp }));
write('app/installer/top.bmp', banner(150, 57, { unit: 14, switchAt: [74, 27], wallSize: 0.3, save: bmp }));

if (process.argv[2]) {
  const [wide, high] = [SIZES.reduce((sum, size) => sum + size + 12, 12), 560];
  const sheet = new Uint8Array(wide * high * 4);
  for (let i = 0; i < wide * high; i += 1) sheet.set(i < (wide * high) / 2 ? [243, 243, 243, 255] : [32, 32, 32, 255], i * 4);
  for (const top of [12, 292]) {
    let left = 12;
    for (const size of SIZES) {
      const data = picture(size);
      for (let i = 0; i < size * size; i += 1) {
        const at = ((top + Math.floor(i / size)) * wide + left + (i % size)) * 4;
        const part = data[i * 4 + 3] / 255;
        for (let c = 0; c < 3; c += 1) sheet[at + c] = Math.round(sheet[at + c] * (1 - part) + data[i * 4 + c] * part);
      }
      left += size + 12;
    }
  }
  writeFileSync(process.argv[2], png(wide, high, sheet));
}
