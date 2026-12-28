// The things on this page that can be flipped, pushed, turned and pressed, and the wall of triangles they light up.
import { button, dial, fader, flatten, lever, toggle, wall as trianglesOf } from './shapes.js';

const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
const clamp = (value, low = 0, high = 1) => Math.max(low, Math.min(high, value));
const [NIGHT, LAMP] = [[0x0a, 0x22, 0x28], [0x9d, 0xec, 0xcf]];
/** What is left of a color in the dark. */
const DUSK = [0.17, 0.29, 0.3];

/** A canvas that is as sharp as the screen, and cleared. */
function sheet(canvas) {
  const scale = Math.min(devicePixelRatio, 2);
  const [w, h] = [canvas.clientWidth, canvas.clientHeight];
  const [wide, high] = [Math.round(w * scale), Math.round(h * scale)];
  if (canvas.width !== wide || canvas.height !== high) Object.assign(canvas, { width: wide, height: high });
  const c = canvas.getContext('2d');
  c.setTransform(scale, 0, 0, scale, 0, 0);
  c.clearRect(0, 0, w, h);
  return { c, w, h };
}

/**
 * A wall with a lamp. `power` is whether it is on, `level` how bright it is, `spot` where it hangs (0 to 1),
 * `waves` are rings of light that run outwards. The pointer is a second, weaker light, and a torch when it's dark.
 */
class Wall {
  constructor(section) {
    this.canvas = section.querySelector('.wall');
    this.words = [...section.querySelectorAll('h1, h2, p')];
    Object.assign(this, { power: 1, level: 0.6, spot: 0.3, waves: [], torch: null, pointer: null });
  }

  /** Lets the torch and the toy come a little closer to the pointer. True while they are on their way. */
  follow(toy) {
    if (!this.pointer) return false;
    this.torch = (this.torch ?? this.pointer).map((v, i) => v + (this.pointer[i] - v) * 0.16);
    const { clientWidth: w, clientHeight: h } = this.canvas;
    toy.lean = [(this.torch[0] / w - 0.5) * 0.24, (this.torch[1] / h - 0.5) * 0.18];
    return Math.hypot(this.pointer[0] - this.torch[0], this.pointer[1] - this.torch[1]) > 1;
  }

  paint(now) {
    const { c, w, h } = sheet(this.canvas);
    c.lineWidth = 1;
    if (this.size !== `${w} ${h}`) Object.assign(this, { size: `${w} ${h}`, triangles: trianglesOf(w, h) });
    const lamp = [w * (w < 900 ? 0.5 : 0.24) + Math.cos(Math.PI * (1 - this.spot)) * w * 0.3, h * 0.5 - Math.sin(Math.PI * this.spot) * h * 0.42];
    const box = this.canvas.getBoundingClientRect();
    // Behind the words the wall stays calm, so that they can be read.
    const quiet = this.words.map((node) => node.getBoundingClientRect()).map((r) => [r.left - box.left, r.top - box.top, r.right - box.left, r.bottom - box.top]);
    this.waves = this.waves.filter((wave) => now - wave.start < 1700);
    const glow = ([x, y], [px, py], wide) => Math.exp(-((x - px) ** 2 + (y - py) ** 2) / (2 * wide ** 2));
    for (const { points, middle, own, rgb } of this.triangles) {
      const [xs, ys] = [0, 1].map((axis) => points.map((p) => p[axis]));
      const calmHere = quiet.some(([left, top, right, bottom]) => Math.max(...xs) > left && Math.min(...xs) < right && Math.max(...ys) > top && Math.min(...ys) < bottom);
      let light = this.power * this.level * 0.62 * glow(middle, lamp, Math.max(w, h) * 0.2) * (calmHere ? 0.1 : 1);
      for (const wave of this.waves) {
        const age = (now - wave.start) / 1700;
        const far = Math.hypot(middle[0] - wave.at[0], middle[1] - wave.at[1]) - age * Math.hypot(w, h) * 0.95;
        light += 0.55 * (1 - age) * Math.exp(-(far * far) / (2 * 95 ** 2)) * (calmHere ? 0.35 : 1);
      }
      const torch = this.torch ? glow(middle, this.torch, 190) * (0.9 - 0.5 * this.power) * (calmHere ? 0.4 : 1) : 0;
      const day = clamp(this.power * (0.72 + 0.28 * this.level) + torch * 0.9);
      const color = rgb.map((v, k) => {
        const base = NIGHT[k] * own + (v - NIGHT[k] * own) * day;
        return Math.round(clamp(base * (1 + torch) + (LAMP[k] - base) * light * 0.5, 0, 255));
      });
      c.fillStyle = c.strokeStyle = `rgb(${color.join()})`;
      c.beginPath();
      for (const p of points) c.lineTo(...p);
      c.closePath();
      c.fill();
      c.stroke();
    }
  }
}

const VIEW = { turn: 0.42, lift: 0.42 };
/** How a toy is drawn (`parts` for its value), how big it is, and how a hand moves it. */
const TOYS = {
  switch: { parts: (v) => toggle(v, { track: v > 0.5 ? 'mint' : 'dark' }), size: 0.235, drag: ([x], start, unit) => start + x / (unit * 1.8) },
  fader: { parts: fader, size: 0.196, drag: ([, y], start, unit) => start - y / (unit * 2.8) },
  dial: { parts: dial, size: 0.215 },
  button: { parts: button, size: 0.215 },
  wall: { parts: lever, size: 0.215, drag: ([, y], start, unit) => start - y / (unit * 2.2) },
};

/** The drawn thing in a `.toy` box. It shows `kind` with `value`, and tells `hands` what is done with it. */
class Toy {
  constructor(box, hands) {
    this.canvas = document.createElement('canvas');
    this.canvas.setAttribute('aria-hidden', 'true');
    box.append(this.canvas);
    Object.assign(this, { hands, kind: 'switch', value: 1, light: 1, lean: [0, 0], shift: 0, triangles: [], held: null });
    const { canvas } = this;
    const place = (event) => {
      const rect = canvas.getBoundingClientRect();
      return [event.clientX - rect.left, event.clientY - rect.top];
    };
    canvas.addEventListener('pointerdown', (event) => {
      const at = place(event);
      if (event.button || !this.isOn(at)) return;
      this.held = { from: at, start: this.value, last: at, moved: false };
      canvas.setPointerCapture(event.pointerId);
      canvas.classList.add('held');
      hands.down?.(this.kind);
    });
    // A finger on the toy moves the toy; next to it, it scrolls the page.
    canvas.addEventListener('touchstart', (event) => {
      if (this.isOn(place(event.touches[0]))) event.preventDefault();
    }, { passive: false });
    canvas.addEventListener('pointermove', (event) => {
      const at = place(event);
      if (!this.held) return canvas.classList.toggle('over', this.isOn(at));
      const by = at.map((v, i) => v - this.held.from[i]);
      this.held.moved ||= Math.hypot(...by) > 5;
      if (!this.held.moved || this.kind === 'button') return;
      const unit = this.unit();
      if (this.kind === 'dial') {
        // Around its middle, the short way.
        const angle = ([x, y]) => Math.atan2(y - canvas.clientHeight / 2, x - canvas.clientWidth / 2);
        const step = angle(at) - angle(this.held.last);
        this.held.start += Math.atan2(Math.sin(step), Math.cos(step)) / (1.5 * Math.PI);
        hands.move(this.kind, clamp(this.held.start));
      } else hands.move(this.kind, clamp(TOYS[this.kind].drag(by, this.held.start, unit)));
      this.held.last = at;
    });
    for (const name of ['pointerup', 'pointercancel']) canvas.addEventListener(name, () => {
      if (!this.held) return;
      const { moved } = this.held;
      this.held = null;
      canvas.classList.remove('held');
      hands.up(this.kind, moved, name === 'pointercancel');
    });
  }

  unit() {
    return Math.min(this.canvas.clientWidth, this.canvas.clientHeight * 1.06) * TOYS[this.kind].size;
  }

  isOn([x, y]) {
    const side = (a, b) => (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
    return this.triangles.some(({ points: [a, b, c] }) => {
      const sides = [side(a, b), side(b, c), side(c, a)];
      return sides.every((v) => v >= 0) || sides.every((v) => v <= 0);
    });
  }

  paint() {
    const { c, w, h } = sheet(this.canvas);
    const { kind, value, light, lean, shift } = this;
    const view = { turn: VIEW.turn + lean[0], lift: VIEW.lift + lean[1], size: this.unit(), at: [w / 2 + shift * innerWidth, h / 2] };
    this.triangles = flatten(TOYS[kind].parts(value), view);
    // Its shadow on the wall, one piece.
    c.fillStyle = `rgb(6 26 30 / ${0.16 + 0.2 * light})`;
    c.beginPath();
    for (const { points: [p, q, r] } of this.triangles) {
      c.moveTo(p[0] + w * 0.035, p[1] + h * 0.05);
      c.lineTo(q[0] + w * 0.035, q[1] + h * 0.05);
      c.lineTo(r[0] + w * 0.035, r[1] + h * 0.05);
      c.closePath();
    }
    c.fill();
    c.lineWidth = 1;
    c.lineJoin = 'round';
    for (const { points, rgb } of this.triangles) {
      // In the dark you can still find what is orange.
      const dim = (1 - light) * (rgb[0] > rgb[2] * 1.7 ? 0.35 : 0.9);
      c.fillStyle = c.strokeStyle = `rgb(${rgb.map((v, i) => Math.round(v * (1 - dim + DUSK[i] * dim))).join()})`;
      c.beginPath();
      for (const p of points) c.lineTo(...p);
      c.closePath();
      c.fill();
      c.stroke();
    }
  }
}

/** Moves numbers of an object to their goals, and calls `draw` until they are there. */
class Motion {
  constructor(target, draw) {
    Object.assign(this, { target, draw, goals: {}, speeds: {}, waiting: 0 });
    this.frame = (now) => {
      this.waiting = 0;
      const seconds = Math.min(0.05, (now - (this.last ?? now - 16)) / 1000);
      this.last = now;
      let busy = false;
      for (const [name, { to, stiff, soft }] of Object.entries(this.goals)) {
        const speed = (this.speeds[name] ?? 0) + ((to - target[name]) * stiff - (this.speeds[name] ?? 0) * soft) * seconds;
        const next = target[name] + speed * seconds;
        if (calm || (Math.abs(to - next) < 0.002 && Math.abs(speed) < 0.02)) {
          target[name] = to;
          delete this.goals[name];
          this.speeds[name] = 0;
        } else {
          target[name] = next;
          this.speeds[name] = speed;
          busy = true;
        }
      }
      if (draw(now) || busy) this.wake();
      else this.last = undefined;
    };
  }

  wake() {
    this.waiting ||= requestAnimationFrame(this.frame);
  }

  /** `stiff` is how hard it is pulled, `soft` how much it is slowed down. */
  go(name, to, stiff = 190, soft = 19) {
    this.goals[name] = { to, stiff, soft };
    this.wake();
  }

  set(name, to) {
    delete this.goals[name];
    this.speeds[name] = 0;
    this.target[name] = to;
    this.wake();
  }
}

function startHero(hero) {
  const wall = new Wall(hero);
  const hint = hero.querySelector('.toys p');
  const texts = JSON.parse(hint.dataset.texts);
  const dark = !calm && matchMedia('(hover: hover)').matches ? texts.dark : texts.back;
  const inputs = Object.fromEntries([...hero.querySelectorAll('.toy [data-toy]')].map((node) => [node.dataset.toy, node]));
  const choices = [...hero.querySelectorAll('.choose button')];
  const values = { switch: 1, fader: 0.6, dial: 0.3, button: 0 };
  // Everything that moves, in one place.
  const stage = { value: 1, power: 1, level: 0.6, spot: 0.3, light: 1, shift: 0 };
  let kind = 'switch';

  const wave = () => {
    const [a, b] = [toy.canvas.getBoundingClientRect(), wall.canvas.getBoundingClientRect()];
    wall.waves.push({ start: performance.now(), at: [a.left - b.left + a.width / 2, a.top - b.top + a.height / 2] });
    motion.wake();
  };
  const say = () => {
    hint.textContent = kind === 'switch' && !values.switch ? dark : texts[kind];
  };
  function change(what, value, moving = false) {
    values[what] = value;
    if (what === kind) moving ? motion.set('value', value) : motion.go('value', value, 320, 22);
    if (what === 'switch') {
      motion.go('power', value > 0.5 ? 1 : 0, 120, 21);
      inputs.switch.checked = value > 0.5;
    }
    if (what === 'fader') motion.go('level', value, 260, 30);
    if (what === 'dial') motion.go('spot', value, 90, 16);
    if (what === 'fader' || what === 'dial') inputs[what].value = Math.round(value * 100);
    say();
  }
  const press = () => {
    if (!calm) wave();
    motion.set('value', 1);
    setTimeout(() => kind === 'button' && motion.go('value', 0, 420, 18), 90);
  };
  const toy = new Toy(hero.querySelector('.toy'), {
    down: (what) => what === 'button' && motion.go('value', 1, 900, 50),
    move: (what, value) => change(what, value, true),
    up(what, moved, lost) {
      if (what === 'button') {
        if (!lost && !calm) wave();
        motion.go('value', 0, 420, 18);
      } else if (what === 'switch') change(what, moved ? Math.round(values.switch) : 1 - Math.round(values.switch));
    },
  });
  const motion = new Motion(stage, (now) => {
    Object.assign(wall, { power: stage.power, level: stage.level, spot: stage.spot });
    Object.assign(toy, { kind, value: clamp(stage.value, -0.04, 1.04), light: stage.power, shift: stage.shift });
    const coming = wall.follow(toy);
    wall.paint(now);
    toy.paint();
    return coming || wall.waves.length > 0;
  });

  function choose(next) {
    if (next === kind) return;
    // The old one leaves to the left, the new one comes from the left edge as well: the words stay where they are.
    kind = next;
    for (const node of choices) node.setAttribute('aria-pressed', String(node.dataset.toy === kind));
    for (const [name, node] of Object.entries(inputs)) (node.closest('label') ?? node).hidden = name !== kind;
    motion.set('value', values[kind]);
    motion.set('shift', calm ? 0 : -0.42);
    motion.go('shift', 0, 150, 20);
    say();
  }
  for (const node of choices) node.addEventListener('click', () => choose(node.dataset.toy));
  inputs.switch.addEventListener('change', () => change('switch', inputs.switch.checked ? 1 : 0));
  for (const name of ['fader', 'dial']) inputs[name].addEventListener('input', () => change(name, inputs[name].value / 100));
  inputs.button.addEventListener('click', press);
  return { wall, motion, toy };
}

function startEnd(section) {
  const wall = new Wall(section);
  Object.assign(wall, { level: 0.5, spot: 0.5 });
  const input = section.querySelector('.toy input');
  const last = section.querySelector('.last');
  const texts = JSON.parse(last.dataset.texts);
  const stage = { value: 1, power: 1 };
  const change = (on) => {
    input.checked = on;
    last.textContent = on ? texts.on : texts.off;
    motion.go('value', on ? 1 : 0, 520, 24);
    motion.go('power', on ? 1 : 0, 120, 21);
  };
  const toy = new Toy(section.querySelector('.toy'), {
    move: (_, value) => motion.set('value', value),
    up: (_, moved) => change(moved ? stage.value > 0.5 : !input.checked),
  });
  toy.kind = 'wall';
  const motion = new Motion(stage, (now) => {
    wall.power = stage.power;
    Object.assign(toy, { value: clamp(stage.value, -0.06, 1.06), light: stage.power });
    const coming = wall.follow(toy);
    wall.paint(now);
    toy.paint();
    return coming;
  });
  input.addEventListener('change', () => change(input.checked));
  return { wall, motion, toy };
}

const scenes = [startHero(document.querySelector('.hero')), startEnd(document.querySelector('.end'))];
document.documentElement.classList.add('plays');
const wake = () => scenes.forEach(({ motion }) => motion.wake());
wake();
addEventListener('resize', wake);
document.fonts?.ready.then(wake);

if (!calm && matchMedia('(hover: hover)').matches) {
  addEventListener('pointermove', (event) => {
    for (const { wall, motion } of scenes) {
      const box = wall.canvas.getBoundingClientRect();
      if (event.clientY < box.top || event.clientY > box.bottom) continue;
      wall.pointer = [event.clientX - box.left, event.clientY - box.top];
      motion.wake();
    }
  }, { passive: true });
}
