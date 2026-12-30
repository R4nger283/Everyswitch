// Writes docs/index.html, the website. All its words are in here:
//   node tools/page.mjs

import { writeFileSync } from 'node:fs';

import { block, button, chance, dial, fader, flatten, gem, lever, place, plate, ring, slab, toggle } from '../docs/shapes.js';

const SITE = 'https://r4nger283.github.io/Everyswitch/';
const REPO = 'https://github.com/R4nger283/Everyswitch';
const SETUP = `${REPO}/releases/latest/download/Everyswitch-setup.exe`;
const DEB = `${REPO}/releases/latest/download/Everyswitch-amd64.deb`;

const TITLE = 'Everyswitch: control your whole computer from one window';
const ABOUT = 'A free and open source program for Windows and Linux. Sound, screen, power, programs, startup, services, disk, network and the settings that are hard to find, in one window.';

const TOY_TEXTS = {
  switch: 'Go on, flip it.',
  dark: "It's dark now. Your pointer is a flashlight.",
  back: "It's dark now. Flip it back.",
  fader: 'Push it up and down.',
  dial: 'Turn it. The light goes around the wall.',
  button: 'Press it.',
};

/** What can be typed, what goes with it, and the drawing. */
const TYPING = [
  ['volume 30', 'or chrome 20, for one program', speaker],
  ['brightness 60', 'without looking for the buttons on the monitor', sun],
  ['shut down in 45 min', 'or restart at 23:30', clock],
  ['close chrome', 'and open chrome when you want it back', closing],
  ['dark theme off', 'and on again in the evening', moon],
  ['lock', 'sleep and sign out work too', padlock],
  ['next', 'or pause, whatever is playing', next],
  ['ses 30', 'the same in Turkish, one of 24 languages', () => fader(0.3, 'mint')],
];

const INSIDE = [
  ['A mixing desk', 'Every program that makes sound has its own fader. If you have a setup you like, say for gaming, save it as a scene and bring it back with one click. It can also come by itself while a game is running, or every night at 11.'],
  ['Screen', "Brightness, contrast, resolution and refresh rate. If you don't confirm a new resolution within 15 seconds, the old one comes back."],
  ['Power', 'Shut down, restart, sleep or lock, now or later. The power plan is there too.'],
  ['Optimizer', 'Finds out what slows the computer down. Nothing changes until you press a button.'],
  ['Debloat', 'Removes the apps that came with Windows and nobody asked for, and turns off ads and tracking. Only on Windows.'],
  ['Running programs', 'See what keeps the computer busy. End it, freeze it or give it a lower priority.'],
  ['Installed programs', 'Open them, update them or remove them.'],
  ['Startup and services', 'See what runs without being asked, and turn it off.'],
  ['Disk', 'Clean up, and find out what takes up the space.'],
  ['Network', 'Change the DNS, measure the ping and see which programs are connected to what.'],
  ['Devices', 'Turn single devices off and on.'],
  ['Settings', 'The ones people look for most, on one page.'],
  ['Command line', 'Run commands and keep the ones you need again.'],
];

const escape = (text) => text.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');
const hex = (rgb) => `#${rgb.map((v) => v.toString(16).padStart(2, '0')).join('')}`;
const polygons = (triangles) => triangles.map(({ points, rgb }) => `<polygon points="${points.map((p) => p.map((v) => v.toFixed(0)).join()).join(' ')}" fill="${hex(rgb)}" stroke="${hex(rgb)}"/>`).join('');

/** A drawing as SVG. The box is as big as the drawing, or the one that is asked for. */
function drawing(parts, { view = {}, box, name = '' } = {}) {
  const triangles = flatten(parts, { turn: 0.42, lift: 0.36, size: 100, ...view });
  const all = [0, 1].map((axis) => triangles.flatMap(({ points }) => points.map((p) => p[axis])));
  const [left, top, right, bottom] = [Math.min(...all[0]), Math.min(...all[1]), Math.max(...all[0]), Math.max(...all[1])];
  const [w, h] = box ?? [right - left, bottom - top];
  const at = [(left + right - w) / 2, (top + bottom - h) / 2];
  return `<svg${name} viewBox="${[...at, w, h].map((v) => v.toFixed(0)).join(' ')}" aria-hidden="true">${polygons(triangles)}</svg>`;
}

const arc = (radius, from, to, steps, [x, y] = [0, 0]) => Array.from({ length: steps + 1 }, (_, i) => {
  const angle = ((from + ((to - from) * i) / steps) * Math.PI) / 180;
  return [x + Math.cos(angle) * radius, y + Math.sin(angle) * radius];
});
const turned = (outline, degrees, [x, y] = [0, 0]) => outline.map(([a, b]) => {
  const angle = (degrees * Math.PI) / 180;
  return [x + a * Math.cos(angle) - b * Math.sin(angle), y + a * Math.sin(angle) + b * Math.cos(angle)];
});
const bar = (long, thick) => [[-long / 2, -thick / 2], [long / 2, -thick / 2], [long / 2, thick / 2], [-long / 2, thick / 2]];

function speaker() {
  const wave = (radius) => slab([...arc(radius + 0.3, -42, 42, 4, [0.2, 0]), ...arc(radius, 42, -42, 4, [0.2, 0])], -0.2, 0.2, 'orange');
  return [slab([[-1.7, -0.6], [-0.95, -0.6], [0.2, -1.45], [0.2, 1.45], [-0.95, 0.6], [-1.7, 0.6]], -0.45, 0.45, 'mint'), wave(0.7), wave(1.35)];
}
function sun() {
  const rays = Array.from({ length: 8 }, (_, i) => slab(turned([[1.36, -0.32], [2.05, 0], [1.36, 0.32]], i * 45 + 22.5), -0.12, 0.16, 'orange', { light: 0.06 }));
  return [...rays, gem(1.08, 0.9)];
}
function clock() {
  const hand = (degrees, long, material) => slab(turned([[-0.12, -0.12], [long, -0.07], [long, 0.07], [-0.12, 0.12]], degrees), 0.3, 0.46, material);
  return [
    [...band12(1.72, -0.4, 1.8, 0.1), ...band12(1.8, 0.1, 1.5, 0.36), ...band12(1.5, 0.36, 1.4, 0.26)],
    slab(arc(1.4, 0, 330, 11), 0.2, 0.26, 'cream', { light: 0.04 }),
    hand(90, 1.05, 'dark'),
    hand(-20, 0.8, 'orange'),
  ];
}
function band12(low, back, high, front) {
  const [a, b] = [ring(12, low, back), ring(12, high, front)];
  return a.flatMap((_, i) => {
    const n = (i + 1) % 12;
    return [{ points: [a[i], a[n], b[i]], material: 'mint', light: 0 }, { points: [a[n], b[n], b[i]], material: 'mint', light: 0 }];
  });
}
function closing() {
  const pane = plate(3.7, 2.8, 0.34, 0).map(([x, y]) => [x, y]);
  const head = pane.filter(([, y]) => y > 0.9).concat([[-1.85, 0.72], [1.85, 0.72]]);
  return [
    slab(pane, -0.3, 0.2, 'mint'),
    slab([head[0], head[1], head[2], head[3], head[4], head[5]], 0.2, 0.26, 'mint', { light: -0.32 }),
    slab(turned(bar(1.9, 0.42), 45, [0, -0.32]), 0.2, 0.5, 'orange'),
    slab(turned(bar(1.9, 0.42), -45, [0, -0.32]), 0.2, 0.52, 'orange'),
  ];
}
function moon() {
  const star = Array.from({ length: 8 }, (_, i) => turned([[i % 2 ? 0.2 : 0.62, 0]], i * 45, [1.0, 0.75])[0]);
  return [slab([...arc(1.7, 62, 322, 9), ...arc(1.42, 296, 88, 7, [0.82, 0.36])], -0.4, 0.35, 'mint'), slab(star, -0.1, 0.25, 'orange')];
}
function padlock() {
  const arch = [...arc(1.0, 0, 180, 6, [0, 0.5]), [-1.0, -0.2], [-0.58, -0.2], ...arc(0.58, 180, 0, 6, [0, 0.5]), [0.58, -0.2], [1.0, -0.2]];
  const body = plate(2.9, 2.1, 0.34, 0).map(([x, y]) => [x, y - 0.95]);
  return [slab(arch, -0.2, 0.2, 'mint', { light: -0.3 }), block(body, -0.5, 0.42, 'mint', { middle: [0, -0.95], inset: 0.9 }), place(gem(0.42, 0.3, { corners: 6 }), { at: [0, -0.95, 0.5] })];
}
function next() {
  const arrow = (x) => block([[x, -1.15], [x + 1.55, 0], [x, 1.15]], -0.35, 0.35, 'mint', { middle: [x + 0.52, 0], bulge: 0.2 });
  return [arrow(-1.9), arrow(-0.45), slab([[1.25, -1.15], [1.7, -1.15], [1.7, 1.15], [1.25, 1.15]], -0.35, 0.35, 'orange')];
}

/** The mountains between two sections, in the colors of the lower one. */
function ridge(seed, base, tones) {
  const [n, w, h] = [15, 1600, 120];
  let count = seed * 100;
  const between = (low, high) => low + (high - low) * chance((count += 1));
  const edge = (i, by) => (i > 0 && i < n ? between(-by, by) : 0);
  const top = Array.from({ length: n + 1 }, (_, i) => [(w * i) / n + edge(i, 34), (i % 2 ? 14 : 78) + between(-12, 20)]);
  const low = Array.from({ length: n + 1 }, (_, i) => [(w * i) / n + edge(i, 20), h]);
  const face = (points, color) => `<polygon points="${points.map((p) => p.map((v) => v.toFixed(0)).join()).join(' ')}" fill="${color}" stroke="${color}"/>`;
  const faces = Array.from({ length: n }, (_, i) => face([top[i], top[i + 1], low[i]], tones[Math.floor(between(0, tones.length))]) + face([top[i + 1], low[i], low[i + 1]], base));
  return `<svg class="ridge" viewBox="0 0 ${w} ${h}" preserveAspectRatio="xMidYMax slice" aria-hidden="true">${faces.join('')}</svg>`;
}
/** The same for the last section, where the wall itself is cut. */
function peaks(seed, n = 11) {
  let count = seed * 100;
  const between = (low, high) => low + (high - low) * chance((count += 1));
  const top = Array.from({ length: n + 1 }, (_, i) => `${((100 * i) / n + (i > 0 && i < n ? between(-2, 2) : 0)).toFixed(1)}% calc(var(--ridge)*${((i % 2 ? 0.1 : 0.68) + between(-0.1, 0.16)).toFixed(2)})`);
  return `polygon(${top.join()},100% 100%,0 100%)`;
}
const CREAM = ['#fbf3e6', ['#fffaf1', '#f6ead6', '#fdf5e8', '#f1e3cb']];
const SAND = ['#fbf3e6', ['#faecd3', '#f3e0c1', '#fff9ef', '#eed7b5']];
const MINT = ['#b9f0dc', ['#a6eed5', '#8fe6cb', '#cdf6e8', '#73ddbf']];

const BOX = [600, 560];
const choice = (name, label, parts) => `<button type="button" data-toy="${name}" aria-label="${label}" title="${label}" aria-pressed="${name === 'switch'}">${drawing(parts, { box: [440, 440] })}</button>`;

const page = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${escape(TITLE)}</title>
<meta name="description" content="${escape(ABOUT)}">
<link rel="canonical" href="${SITE}">
<meta property="og:type" content="website">
<meta property="og:title" content="Everyswitch">
<meta property="og:description" content="${escape(ABOUT)}">
<meta property="og:url" content="${SITE}">
<meta property="og:image" content="${SITE}img/share.png">
<meta name="twitter:card" content="summary_large_image">
<meta name="theme-color" content="#1f5149">
<link rel="icon" type="image/svg+xml" href="icon.svg">
<link rel="preload" as="font" type="font/woff2" href="fonts/inter-latin-wght-normal.woff2" crossorigin>
<link rel="stylesheet" href="style.css">
<script src="page.js" type="module"></script>
</head>
<body>
<header class="top"><nav><a href="${REPO}">GitHub</a><a href="${REPO}/issues">Report a problem</a></nav></header>
<main>
<section class="hero">
  <canvas class="wall" aria-hidden="true"></canvas>
  <div class="toy">
    ${drawing(toggle(1), { view: { lift: 0.42 }, box: BOX })}
    <label><input type="checkbox" role="switch" data-toy="switch" checked>Light on the wall</label>
    <label hidden><input type="range" data-toy="fader" value="60">How bright the light is</label>
    <label hidden><input type="range" data-toy="dial" value="30">Where the light is</label>
    <button type="button" data-toy="button" hidden>Send a wave of light over the wall</button>
  </div>
  <div class="words">
    <h1>Everyswitch</h1>
    <p>I wanted one place to control everything on my computer, so I'm making this.</p>
    <p>Sound, screen, power, programs, startup, services, disk, network, and the settings that hide three menus deep.</p>
    <a class="go" href="${SETUP}"><span>Download for Windows</span></a>
    <p class="small">64-bit Windows 10 or 11, 3 MB, in 24 languages.</p>
    <p class="small"><a href="${DEB}">Download for Linux (.deb)</a>. The Linux version is a trial, for Ubuntu 22.04 or Debian 12 and newer.</p>
  </div>
  <div class="toys">
    <p aria-live="polite" data-texts="${escape(JSON.stringify(TOY_TEXTS))}">${escape(TOY_TEXTS.switch)}</p>
    <div class="choose">${choice('switch', 'Switch', toggle(1))}${choice('fader', 'Fader', fader(0.6))}${choice('dial', 'Knob', dial(0.3))}${choice('button', 'Button', button(0))}</div>
  </div>
</section>
<section class="typing cream">${ridge(11, ...CREAM)}
  <div class="side">
    <div><h2>Just type it</h2><p>Press Ctrl+K and write what you want. You don't have to know which page it's on.</p><p>In the settings you can turn on Ctrl+Alt+K, which opens this box from any program, and pick more keys, for example to mute your microphone.</p></div>
    <img class="window" src="img/command-box.webp" width="1740" height="1140" loading="lazy" alt="Typing “shut down in 45 min” into the command box of Everyswitch">
  </div>
  <ul>${TYPING.map(([what, more, draw]) => `<li>${drawing(draw(), { box: [440, 380] })}<div><b>${escape(what)}</b><span>${escape(more)}</span></div></li>`).join('')}</ul>
</section>
<section class="inside mint">${ridge(37, ...MINT)}
  <h2>What's in it</h2>
  <div class="side">
    <div class="stays"><img class="window" src="img/desk.webp" width="1740" height="1140" loading="lazy" alt="The mixing desk of Everyswitch: a fader for every program that makes sound, one for the brightness, and how busy the computer is"><p>These are the real switches of your computer. If you turn off a device, it's off.</p></div>
    <dl>${INSIDE.map(([what, more]) => `<div><dt>${escape(what)}</dt><dd>${escape(more)}</dd></div>`).join('')}</dl>
  </div>
</section>
<section class="two cream">${ridge(41, ...SAND)}<div class="columns">
  <div><h2>Most of it can be undone</h2><p>Every change goes into a history with an undo button. It can't bring back files you cleaned up or a normal program you removed.</p><p>Changes that need an administrator have a small shield next to them, and your computer asks you first.</p></div>
  <div><h2>Windows will warn you</h2><p>You will probably see an “unknown publisher” message. Getting rid of it takes a paid certificate and I don't have one.</p><ol><li>Click <b>More info</b>.</li><li>Then click <b>Run anyway</b>.</li></ol></div>
</div></section>
<section class="two mint">${ridge(23, ...MINT)}<div class="columns">
  <div><h2>Nothing about you is collected</h2><p>There's no account. Once a day Everyswitch asks GitHub whether there's a newer version, and you can turn that off. The Network page pings your router and 1.1.1.1 while it's open, and looking for updates asks the package manager of your system.</p><p>It's free, and the source code is on <a href="${REPO}">GitHub</a>.</p></div>
  <div><h2>What doesn't work yet</h2><p>On Windows, brightness only works on monitors that programs can talk to. The built-in screen of a laptop doesn't work yet.</p></div>
</div></section>
<section class="end">
  <canvas class="wall" style="clip-path:${peaks(59)}" aria-hidden="true"></canvas>
  <div class="columns">
    <div class="words"><h2>Something will break</h2><p>Everyswitch is still new. When something breaks, <a href="${REPO}/issues">tell me here</a>.</p><a class="go" href="${SETUP}"><span>Download for Windows</span></a><p class="last" aria-live="polite" data-texts="${escape(JSON.stringify({ on: 'Turn off the light when you leave.', off: 'Thanks. Good night.' }))}">Turn off the light when you leave.</p></div>
    <div class="toy">${drawing(lever(1), { view: { lift: 0.42 }, box: [600, 560] })}<label><input type="checkbox" role="switch" checked>Light at the end of the page</label></div>
  </div>
</section>
</main>
</body>
</html>
`;

writeFileSync(new URL('../docs/index.html', import.meta.url), page);
writeFileSync(new URL('../docs/.nojekyll', import.meta.url), '');
console.log(`docs/index.html: ${page.length} characters`);
