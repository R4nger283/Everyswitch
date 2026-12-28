// The last minute as a strip, like the paper of a recorder: the newest value comes in from the right.

import { h, t } from "./kit.js";
import { LENGTH } from "./vitals.js";

const WIDTH = LENGTH - 1;
const HEIGHT = 100;

function svg(tag, attributes, ...children) {
  const element = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, value);
  element.append(...children);
  return element;
}

/**
 * `lines` are the names of the values, one or two of them. `text` writes one value. Without `top` the scale follows
 * the highest value, and is written next to the name.
 */
export function chart({ name, lines, text, top }) {
  const area = svg("path", { class: "area" });
  const paths = lines.map((_, i) => svg("path", { class: `line line-${i + 1}` }));
  const cross = svg("line", { class: "cross", y1: 0, y2: HEIGHT, visibility: "hidden" });
  const grid = [0, 50, 100].map((y) => svg("line", { class: "grid", x1: 0, x2: WIDTH, y1: y, y2: y }));
  const plot = svg("svg", { viewBox: `0 0 ${WIDTH} ${HEIGHT}`, preserveAspectRatio: "none", "aria-hidden": "true" }, ...grid, area, ...paths, cross);

  const value = h("div", { class: "now" });
  const detail = h("div", { class: "detail" });
  const box = h("div", { class: "plot" });
  box.append(plot);
  const element = h("section", { class: `chart panel ${lines.length > 1 ? "two" : ""}`, role: "group", "aria-label": name }, h("h2", {}, name), value, detail, box);

  let samples = [];
  let note = "";
  let pointed = null;

  /** One value as it is; two with a line in their color, so that nobody has to guess. */
  const write = (sample) =>
    lines.length === 1 ? [text(sample[0])] : lines.map((line, i) => h("span", { class: "part" }, h("i", { class: `key key-${i + 1}`, title: line }), text(sample[i])));

  function paint() {
    const highest = top ?? niceTop(Math.max(...samples.flat(), 0));
    const x = (i) => WIDTH - (samples.length - 1 - i);
    const y = (amount) => HEIGHT - (Math.min(amount, highest) / highest) * HEIGHT;
    paths.forEach((path, line) => path.setAttribute("d", samples.map((sample, i) => `${i ? "L" : "M"}${x(i)} ${y(sample[line]).toFixed(1)}`).join("")));
    if (samples.length > 1) area.setAttribute("d", `${paths[0].getAttribute("d")}V${HEIGHT}H${x(0)}Z`);
    const at = pointed === null ? -1 : samples.length - 1 - pointed;
    const old = samples[at];
    cross.setAttribute("visibility", old ? "visible" : "hidden");
    if (old) {
      cross.setAttribute("x1", x(at));
      cross.setAttribute("x2", x(at));
    }
    const shown = old ?? samples.at(-1);
    value.replaceChildren(...(shown ? write(shown) : ["–"]));
    detail.textContent = old ? t("{0} s ago", pointed) : top ? note : `0–${text(highest)}`;
  }

  // The nearest second counts, so nobody has to hit the line.
  plot.addEventListener("pointermove", (event) => {
    const { left, width } = plot.getBoundingClientRect();
    pointed = Math.round((1 - (event.clientX - left) / width) * WIDTH);
    paint();
  });
  plot.addEventListener("pointerleave", () => {
    pointed = null;
    paint();
  });

  element.show = (newSamples, newNote = "") => {
    samples = newSamples;
    note = newNote;
    paint();
  };
  return element;
}

/** The next higher 1, 2 or 5 with zeros, in the units people read: 200 KB, 5 MB. At least 100 KB. */
function niceTop(highest) {
  let unit = 1024;
  while (highest / unit > 500) unit *= 1024;
  for (const step of [1, 2, 5, 10, 20, 50, 100, 200, 500]) {
    if (highest <= step * unit) return Math.max(step * unit, 100 * 1024);
  }
  return highest;
}
