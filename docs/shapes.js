// Small 3D shapes made of flat triangles. The page, the cover and the icon (tools/drawings.mjs) are all drawn with
// these, so they look alike. x goes right, y up, z towards whoever is looking.

/** From shadow to light. Every color is one of these, or a mix of two neighbors. */
const TONES = {
  mint: ['0c4a4d', '0f5f61', '137474', '1a8a84', '2b9f92', '5dcfb2', '8fe6cb', 'b5f3db', 'd6faec'],
  cream: ['a98458', 'c9a67c', 'd9b88f', 'e5c8a3', 'ebd2af', 'f3e0c1', 'faecd3', 'fdf3e0', 'fffaf1'],
  orange: ['943f0d', 'b04f12', 'c95d18', 'e06e22', 'ee8433', 'fb9f4d', 'ffb66b', 'ffc98a', 'ffdcb0'],
  dark: ['071b20', '0a2024', '0d2a2e', '0f3236', '143e42', '184a4d', '1f5a5c', '276a68', '327a74'],
};
const PALETTES = Object.fromEntries(Object.entries(TONES).map(([name, tones]) => [name, tones.map((tone) => [0, 2, 4].map((at) => parseInt(tone.slice(at, at + 2), 16)))]));

/** The color of a face: `light` runs from 0 to 1. */
export function color(material, light) {
  const tones = PALETTES[material];
  const at = Math.max(0, Math.min(0.9999, light)) * (tones.length - 1);
  const [low, high, part] = [tones[Math.floor(at)], tones[Math.floor(at) + 1], at % 1];
  return low.map((value, i) => Math.round(value + (high[i] - value) * part));
}

/** Always the same "random" number for the same `n`, from 0 to 1. */
export const chance = (n) => {
  const value = Math.sin(n * 127.1 + 11.7) * 43758.5453;
  return value - Math.floor(value);
};

/** The triangles of a wall: `[{ points, middle, own, rgb }]`. `own` makes each of them a little lighter or darker. */
export function wall(w, h) {
  const [near, far] = [[0x2f, 0x6d, 0x62], [0x11, 0x34, 0x3a]];
  const cell = Math.max(110, Math.min(190, w / 9));
  const [columns, rows] = [Math.ceil(w / cell) + 2, Math.ceil(h / cell) + 2];
  const at = (x, y) => [(x - 0.6 + (chance(x * 31 + y * 57) - 0.5) * 0.85) * cell, (y - 0.6 + (chance(x * 73 + y * 19 + 5) - 0.5) * 0.85) * cell];
  const out = [];
  for (let y = 0; y < rows; y += 1) {
    for (let x = 0; x < columns; x += 1) {
      const [a, b, d, e] = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
      const pair = chance(x * 11 + y * 3) > 0.5 ? [[a, b, e], [a, e, d]] : [[a, b, d], [b, e, d]];
      pair.forEach((points, i) => {
        const middle = [0, 1].map((axis) => (points[0][axis] + points[1][axis] + points[2][axis]) / 3);
        const down = Math.max(0, Math.min(1, 0.55 * (middle[0] / w) + 0.6 * (middle[1] / h)));
        const own = 1 + (chance(x * 17 + y * 41 + i * 7) - 0.5) * 0.2;
        out.push({ points, middle, own, rgb: near.map((v, k) => (v + (far[k] - v) * down) * own) });
      });
    }
  }
  return out;
}

const turnX = ([x, y, z], a) => [x, y * Math.cos(a) - z * Math.sin(a), y * Math.sin(a) + z * Math.cos(a)];
const turnY = ([x, y, z], a) => [x * Math.cos(a) + z * Math.sin(a), y, z * Math.cos(a) - x * Math.sin(a)];
const turnZ = ([x, y, z], a) => [x * Math.cos(a) - y * Math.sin(a), x * Math.sin(a) + y * Math.cos(a), z];

/** Moves and turns the faces of a part. */
export const place = (faces, { at = [0, 0, 0], x = 0, y = 0, z = 0, size = 1 } = {}) =>
  faces.map((face) => ({ ...face, points: face.points.map((p) => turnZ(turnY(turnX(p.map((v) => v * size), x), y), z).map((v, i) => v + at[i])) }));

/** An outline of `count` corners around the middle. */
export const ring = (count, radius, z, { turn = 0, wide = radius, at = [0, 0] } = {}) =>
  Array.from({ length: count }, (_, i) => {
    const angle = turn + (i / count) * Math.PI * 2;
    return [at[0] + Math.cos(angle) * wide, at[1] + Math.sin(angle) * radius, z];
  });

/** The outline of a pill: two half circles of `steps` pieces, `reach` away from the middle. */
export const pill = (steps, reach, radius, z) =>
  [1, -1].flatMap((side) =>
    Array.from({ length: steps + 1 }, (_, i) => {
      const angle = -Math.PI / 2 + (i / steps) * Math.PI;
      return [side * (reach + Math.cos(angle) * radius), side * Math.sin(angle) * radius, z];
    }));

/** A box with cut corners. */
export const plate = (wide, high, cut, z) => {
  const [x, y] = [wide / 2, high / 2];
  return [[x, -y + cut], [x, y - cut], [x - cut, y], [-x + cut, y], [-x, y - cut], [-x, -y + cut], [-x + cut, -y], [x - cut, -y]].map((p) => [...p, z]);
};

/** The triangles between two outlines with the same number of corners; `low` is the one that lies outside or behind. */
export function band(low, high, material, light = 0) {
  return low.flatMap((_, i) => {
    const next = (i + 1) % low.length;
    const [a, b, c, d] = [low[i], low[next], high[next], high[i]];
    const cuts = i % 2 ? [[a, b, c], [a, c, d]] : [[a, b, d], [b, c, d]];
    return cuts.map((points) => ({ points, material, light }));
  });
}

/** Closes an outline with triangles that meet in one point. */
export function lid(outline, middle, material, light = 0) {
  return outline.map((point, i) => ({ points: [point, outline[(i + 1) % outline.length], middle], material, light }));
}

const minus = (a, b) => a.map((v, i) => v - b[i]);
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const SUN = [-0.42, 0.66, 0.62];

/**
 * Turns parts into flat triangles, the ones at the back first: `[{ points: [[x, y] * 3], rgb }]`, y down.
 * Parts are drawn in the order in which they come; inside a part the faces are sorted.
 * `uneven` is how much two triangles of one flat side may differ, like folded paper.
 */
export function flatten(parts, { turn = 0, lift = 0, roll = 0, size = 100, at = [0, 0], far = 9, uneven = 0.09 } = {}) {
  const out = [];
  let number = 0;
  for (const part of parts) {
    const seen = [];
    for (const face of part) {
      number += 1;
      const points = face.points.map((p) => turnX(turnY(turnZ(p, roll), turn), lift));
      const normal = cross(minus(points[1], points[0]), minus(points[2], points[0]));
      const length = Math.hypot(...normal);
      if (length < 1e-9) continue;
      const flat = points.map(([x, y, z]) => [at[0] + (x * size * far) / (far - z), at[1] - (y * size * far) / (far - z)]);
      // What looks away from us is not drawn.
      const area = (flat[1][0] - flat[0][0]) * (flat[2][1] - flat[0][1]) - (flat[2][0] - flat[0][0]) * (flat[1][1] - flat[0][1]);
      if (area >= 0) continue;
      const sun = normal.reduce((sum, v, i) => sum + (v / length) * SUN[i], 0);
      const light = 0.42 + 0.46 * sun + (chance(number) - 0.5) * uneven + (face.light ?? 0);
      seen.push({ points: flat, rgb: color(face.material, light), depth: (points[0][2] + points[1][2] + points[2][2]) / 3 });
    }
    seen.sort((a, b) => a.depth - b.depth);
    out.push(...seen);
  }
  return out;
}

/** The gem that slides, turns or gets pressed: always orange, always the thing to touch. */
export function gem(radius, height, { corners = 8, material = 'orange', light = 0, table: flat = 0.5 } = {}) {
  const step = Math.PI / corners;
  const [foot, waist] = [ring(corners, radius * 0.84, -height * 0.55, { turn: step }), ring(corners, radius, 0, { turn: step })];
  const table = ring(corners, radius * flat, height * 0.62, { turn: step * 2 });
  const crown = waist.flatMap((point, i) => {
    const next = (i + 1) % corners;
    return [
      { points: [point, waist[next], table[i]], material, light },
      { points: [waist[next], table[next], table[i]], material, light },
    ];
  });
  return [...band(foot, waist, material, light - 0.06), ...crown, ...lid(table, [0, 0, height * 0.7], material, light + 0.05)];
}

/** The switch of the icon. `on` runs from 0 to 1, `rim` is how thick its edge is, `fall` where the shadow falls. */
export function toggle(on, { body = 'cream', track = 'mint', knob = 'orange', steps = 5, corners = 8, rim = 0.34, bulge = 1, reach = 0.92, fall = [0.06, -0.14] } = {}) {
  const [outer, hole] = [1.04, 1.04 - rim];
  const shell = [
    ...band(pill(steps, reach, outer - 0.06, -0.72), pill(steps, reach, outer, -0.12), body, -0.1),
    ...band(pill(steps, reach, outer, -0.12), pill(steps, reach, outer - rim * 0.52, 0.2), body),
    ...band(pill(steps, reach, outer - rim * 0.52, 0.2), pill(steps, reach, hole, 0.12), body, 0.04),
  ];
  const floor = [
    ...lid(pill(steps, reach, hole - 0.04, -0.16), [0, 0, -0.1], track, -0.1 + 0.16 * on),
    ...band(pill(steps, reach, hole, 0.12), pill(steps, reach, hole - 0.04, -0.16), track, -0.22 + 0.1 * on),
  ];
  const x = (on * 2 - 1) * reach;
  const under = [x + fall[0], fall[1]];
  const shadow = lid(ring(corners, 0.68 * bulge, -0.12, { turn: Math.PI / corners, at: under }), [...under, -0.12], track, -0.36 + 0.1 * on);
  return [floor, shadow, shell, place(gem(0.76 * bulge, 0.74 * bulge, { material: knob, corners }), { at: [x, 0, 0.26] })];
}

/** A solid piece with this outline: a wall around it and a front that bulges a little. */
export function block(outline, back, front, material, { light = 0, bulge = 0.04, inset = 1, middle = [0, 0] } = {}) {
  const at = (z, size) => outline.map(([x, y]) => [middle[0] + (x - middle[0]) * size, middle[1] + (y - middle[1]) * size, z]);
  const [behind, ahead] = [at(back, 1), at(front, inset)];
  return [...band(behind, ahead, material, light - 0.04), ...lid(ahead, [...middle, front + bulge], material, light)];
}

/** A flat piece cut out along any outline that doesn't cross itself. */
export function slab(outline, back, front, material, { light = 0, wall = -0.06 } = {}) {
  const side = (a, b, c) => (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
  const area = outline.reduce((sum, [x, y], i) => sum + x * outline[(i + 1) % outline.length][1] - y * outline[(i + 1) % outline.length][0], 0);
  const way = area > 0 ? outline : [...outline].reverse();
  const at = (z) => way.map(([x, y]) => [x, y, z]);
  const faces = band(at(back), at(front), material, light + wall);
  // Cuts off one corner after the other.
  const left = at(front);
  while (left.length > 2) {
    const i = left.findIndex((b, n) => {
      const [a, c] = [left[(n + left.length - 1) % left.length], left[(n + 1) % left.length]];
      return side(a, b, c) > 0 && left.every((p) => p === a || p === b || p === c || side(a, b, p) < 0 || side(b, c, p) < 0 || side(c, a, p) < 0);
    });
    if (i < 0) break;
    faces.push({ points: [left[(i + left.length - 1) % left.length], left[i], left[(i + 1) % left.length]], material, light });
    left.splice(i, 1);
  }
  return faces;
}

/** Something to push up and down. `level` runs from 0 to 1. */
export function fader(level, main = 'cream') {
  const body = [
    ...band(plate(2.3, 4.5, 0.5, -0.5), plate(2.4, 4.6, 0.52, 0), main, -0.1),
    ...band(plate(2.4, 4.6, 0.52, 0), plate(2.0, 4.2, 0.42, 0.24), main),
    ...lid(plate(2.0, 4.2, 0.42, 0.24), [0, 0, 0.26], main, 0.02),
  ];
  const slot = lid(plate(0.3, 3.5, 0.12, 0.27), [0, 0, 0.27], 'dark', -0.2);
  const marks = Array.from({ length: 9 }, (_, i) => {
    const y = -1.6 + i * 0.4;
    const lit = level >= (i + 0.5) / 9;
    const material = lit && i > 6 ? 'orange' : lit && main !== 'mint' ? 'mint' : lit ? 'cream' : main;
    return [-1, 1].flatMap((side) => ({ points: side > 0 ? [[0.86, y - 0.13, 0.28], [0.86, y + 0.13, 0.28], [0.58, y, 0.28]] : [[-0.86, y + 0.13, 0.28], [-0.86, y - 0.13, 0.28], [-0.58, y, 0.28]], material, light: lit ? 0.02 : -0.34 }));
  }).flat();
  const y = -1.45 + level * 2.9;
  const cap = [
    ...band(plate(1.36, 0.92, 0.24, 0.3), plate(1.5, 1.06, 0.28, 0.6), 'orange', -0.06),
    ...band(plate(1.5, 1.06, 0.28, 0.6), plate(1.02, 0.4, 0.14, 1.0), 'orange'),
    ...lid(plate(1.02, 0.4, 0.14, 1.0), [0, 0, 1.03], 'orange', 0.05),
  ];
  const shadow = lid(plate(1.44, 1.0, 0.26, 0.29), [0, 0, 0.29], main, -0.4);
  return [body, slot, marks, place(shadow, { at: [0.06, y - 0.16, 0] }), place(cap, { at: [0, y, 0] })];
}

/** Something to turn. `level` runs from 0 to 1, which is three quarters of a circle. */
export function dial(level) {
  const count = 12;
  const base = [
    ...band(ring(count, 1.96, -0.5), ring(count, 2.04, 0), 'cream', -0.1),
    ...band(ring(count, 2.04, 0), ring(count, 1.8, 0.22), 'cream'),
    ...lid(ring(count, 1.8, 0.22), [0, 0, 0.24], 'cream', 0.02),
  ];
  const angleOf = (part) => (1.25 - part * 1.5) * Math.PI;
  const marks = Array.from({ length: 11 }, (_, i) => {
    const angle = angleOf(i / 10);
    const lit = level >= (i - 0.5) / 10;
    const spot = (radius, side) => [Math.cos(angle + side) * radius, Math.sin(angle + side) * radius, 0.27];
    return { points: [spot(1.72, -0.085), spot(1.72, 0.085), spot(1.46, 0)], material: !lit ? 'cream' : i > 8 ? 'orange' : 'mint', light: lit ? 0.02 : -0.34 };
  });
  const turn = angleOf(level);
  const shadow = lid(ring(10, 1.3, 0.26, { at: [0.08, -0.16] }), [0.08, -0.16, 0.26], 'cream', -0.4);
  const grip = [
    ...band(ring(10, 1.22, 0.26), ring(10, 1.26, 0.62), 'mint', -0.12),
    ...band(ring(10, 1.26, 0.62), ring(10, 1.0, 1.02), 'mint', -0.04),
    ...lid(ring(10, 1.0, 1.02), [0, 0, 1.06], 'mint', 0.02),
  ];
  const needle = block([[1.16, -0.1], [1.16, 0.1], [0.24, 0.24], [0.02, 0], [0.24, -0.24]], 1.0, 1.24, 'orange', { inset: 0.86, middle: [0.6, 0], light: 0.04 });
  return [base, marks, shadow, place(grip, { z: turn }), place(needle, { z: turn })];
}

/** Something to press. `down` runs from 0 to 1. */
export function button(down) {
  const base = [
    ...band(ring(8, 1.96, -0.5, { turn: Math.PI / 8 }), ring(8, 2.04, 0, { turn: Math.PI / 8 }), 'cream', -0.1),
    ...band(ring(8, 2.04, 0, { turn: Math.PI / 8 }), ring(8, 1.72, 0.26, { turn: Math.PI / 8 }), 'cream'),
    ...lid(ring(8, 1.72, 0.26, { turn: Math.PI / 8 }), [0, 0, 0.26], 'cream', -0.02),
  ];
  const collar = [
    ...band(ring(8, 1.62, 0.27, { turn: Math.PI / 8 }), ring(8, 1.52, 0.56, { turn: Math.PI / 8 }), 'mint', -0.04),
    ...band(ring(8, 1.52, 0.56, { turn: Math.PI / 8 }), ring(8, 1.3, 0.5, { turn: Math.PI / 8 }), 'mint'),
    ...lid(ring(8, 1.3, 0.5, { turn: Math.PI / 8 }), [0, 0, 0.44], 'dark', -0.2),
  ];
  return [base, collar, place(gem(1.24, 0.9, { corners: 10, table: 0.6 }), { at: [0, 0, 0.86 - down * 0.42] })];
}

/** The old kind of switch: a plate, a ring and a lever that points up or down. */
export function lever(on) {
  const under = [
    ...band(plate(2.5, 3.5, 0.46, -0.4), plate(2.6, 3.6, 0.5, 0), 'cream', -0.1),
    ...band(plate(2.6, 3.6, 0.5, 0), plate(2.2, 3.2, 0.4, 0.22), 'cream'),
    ...lid(plate(2.2, 3.2, 0.4, 0.22), [0, 0, 0.24], 'cream', 0.02),
  ];
  const collar = [
    ...band(ring(8, 0.8, 0.22), ring(8, 0.74, 0.56), 'mint', -0.06),
    ...band(ring(8, 0.74, 0.56), ring(8, 0.44, 0.64), 'mint', 0.04),
    ...lid(ring(8, 0.44, 0.64), [0, 0, 0.42], 'dark', -0.2),
  ];
  const [low, wide, top] = [ring(6, 0.24, 0.3), ring(6, 0.46, 1.75), ring(6, 0.28, 2.12)];
  const stick = [...band(low, wide, 'orange'), ...band(wide, top, 'orange'), ...lid(top, [0, 0, 2.2], 'orange')];
  return [under, collar, place(stick, { x: (on * 2 - 1) * -0.62 })];
}
