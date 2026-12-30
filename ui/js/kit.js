// What every page is made of: texts, numbers and elements.

import { SIGNS } from "./signs.js";

// ---- where we are ----------------------------------------------------------------------------

/** Whether this is Linux and not Windows. */
export let linux = false;
let elevated = false;

export function settle(app) {
  linux = app.system === "linux";
  elevated = app.elevated;
}

// ---- texts and numbers -----------------------------------------------------------------------

let language = "en";
/** The same with the digits of the core, which are the same everywhere. */
let digits = "en";
let texts = {};
let whole;
let oneDigit;
let share;

export function speak(newLanguage, newTexts) {
  language = newLanguage;
  digits = `${language}-u-nu-latn`;
  texts = newTexts;
  document.documentElement.lang = language;
  document.documentElement.dir = rightToLeft() ? "rtl" : "ltr";
  whole = new Intl.NumberFormat(digits, { maximumFractionDigits: 0 });
  oneDigit = new Intl.NumberFormat(digits, { maximumFractionDigits: 1 });
  share = new Intl.NumberFormat(digits, { style: "percent" });
}

const rightToLeft = () => language === "ar";

/** The text in the language of the user; {0} stands for the first value. */
export const t = (text, ...values) => (texts[text] ?? text).replace(/\{(\d)\}/g, (place, i) => values[i] ?? place);

export const number = (value) => whole.format(value);
export const percent = (value) => share.format(Math.round(value) / 100);

/** Keeps something like "47 °C" together. In a line that is written from right to left its parts would else change places. */
export const figure = (text) => (rightToLeft() ? `\u2066${text}\u2069` : text);

/** 1.5 GB. The same rules as in core/src/text.rs. */
export function size(bytes) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let unit = 0;
  while (bytes >= 1024 && unit < units.length - 1) {
    bytes /= 1024;
    unit += 1;
  }
  return figure(`${(bytes >= 100 || unit <= 1 ? whole : oneDigit).format(bytes)} ${units[unit]}`);
}

/** How fast a network card is, as it says on its box: 2.5 Gb/s. */
export const speed = (bits) => figure(bits >= 1e9 ? `${oneDigit.format(bits / 1e9)} Gb/s` : `${whole.format(bits / 1e6)} Mb/s`);

export function duration(seconds) {
  const [days, hours, minutes] = [86400, 3600, 60].map((unit) => Math.floor(seconds / unit));
  if (days >= 1) return t("{0} d {1} h", days, hours % 24);
  if (hours >= 1 && minutes % 60 === 0) return t("{0} h", hours);
  if (hours >= 1) return t("{0} h {1} min", hours, minutes % 60);
  if (minutes >= 1) return t("{0} min", minutes);
  return t("{0} s", Math.floor(seconds));
}

export const clock = (time) => new Date(time).toLocaleTimeString(digits, { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });

/** 23:00 for minutes since midnight, and back from what somebody typed: "23:30", "23.30", "7", "11 pm". */
export const clockOf = (minute) => [Math.floor(minute / 60), minute % 60].map((part) => String(part).padStart(2, "0")).join(":");
export function minutesOf(text) {
  const [, hour, minute = 0, half] = /^\s*(\d{1,2})(?:[:.]?(\d{2}))?\s*([ap]m)?\s*$/i.exec(text) ?? [];
  const hours = half ? (hour % 12) + (half.toLowerCase() === "pm" ? 12 : 0) : Number(hour);
  return hours < 24 && minute < 60 ? hours * 60 + Number(minute) : undefined;
}

export const day = (time) => new Date(time).toLocaleDateString(digits, { day: "numeric", month: "long" });

/** "Çalışan Işık" becomes "calisan isik", so a search works without typing Turkish letters. */
export const fold = (text) => text.replace(/[İIı]/g, "i").toLowerCase().normalize("NFD").replace(/\p{M}/gu, "");

/** Alphabetical order in the language of the user. */
export const byName = (a, b) => a.name.localeCompare(b.name, language);

// ---- elements --------------------------------------------------------------------------------

/**
 * Makes an element. Texts are always added as text and never as HTML: names of programs, windows and songs come
 * from outside.
 */
export function h(tag, props = {}, ...children) {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(props)) {
    if (value === undefined || value === null || value === false) continue;
    if (name.startsWith("on")) element.addEventListener(name.slice(2), value);
    // As an attribute these would only be the values to start with.
    else if (name === "value" || name === "checked") element[name] = value;
    else element.setAttribute(name, value === true ? "" : value);
  }
  // A long English name would else lose its beginning between Arabic texts, and not its end.
  if (rightToLeft() && ["name", "title", "artist"].includes(props.class)) element.dir = "auto";
  add(element, ...children);
  return element;
}

export function add(element, ...children) {
  element.append(...children.flat(3).filter((child) => child !== undefined && child !== null && child !== false));
  return element;
}

const DRAWING = "http://www.w3.org/2000/svg";
/** Signs that point somewhere. Where people read from right to left they point the other way. */
const POINTING = ["back", "right", "undo", "out", "signOut"];

export function glyph(name) {
  const sign = document.createElementNS(DRAWING, "svg");
  sign.setAttribute("class", POINTING.includes(name) ? "glyph pointing" : "glyph");
  sign.setAttribute("viewBox", "0 0 20 20");
  sign.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(DRAWING, "path");
  path.setAttribute("d", SIGNS[name]);
  sign.append(path);
  return sign;
}

/** The icon of a program, a file or a Start menu entry. A plain sign when it has none. */
export function picture(source, otherwise = "apps") {
  if (!source) return h("span", { class: "picture" }, glyph(otherwise));
  const image = h("img", { class: "picture", alt: "", loading: "lazy", decoding: "async" });
  image.addEventListener("error", () => image.replaceWith(picture(null, otherwise)));
  image.src = `${linux ? "icon://localhost" : "http://icon.localhost"}/${encodeURIComponent(source)}`;
  return image;
}

/** Shows that a change will ask for the approval of an administrator. */
export const shield = (needed = true) =>
  needed && !elevated && h("span", { class: "shield", title: t("The system will ask for your approval") }, glyph("shield"));

// ---- controls --------------------------------------------------------------------------------

/** Waits for `work` before it can be pressed again. */
export function button(text, work, { sign, kind = "", title, disabled } = {}) {
  const element = h("button", { type: "button", class: `button ${kind}`, title, disabled }, sign && glyph(sign), text);
  if (!text) element.setAttribute("aria-label", title);
  let busy = false;
  element.addEventListener("click", async (event) => {
    event.stopPropagation();
    if (busy) return;
    busy = true;
    // Not `disabled`, which would take the keyboard focus away.
    element.setAttribute("aria-busy", "true");
    try {
      await work();
    } finally {
      busy = false;
      element.removeAttribute("aria-busy");
    }
  });
  return element;
}

/** On and off. `change` answers `undefined` when it did not work, and the switch goes back. */
export function toggle(label, on, change, { disabled } = {}) {
  const element = h("button", { type: "button", role: "switch", class: "switch", "aria-label": label, "aria-checked": String(on), disabled }, h("span"));
  const show = (state) => element.setAttribute("aria-checked", String(state));
  let busy = false;
  element.addEventListener("click", async () => {
    if (busy) return;
    busy = true;
    const wanted = element.getAttribute("aria-checked") !== "true";
    show(wanted);
    if ((await change(wanted)) === undefined) show(!wanted);
    busy = false;
  });
  element.show = show;
  return element;
}

/** `options` are [value, text]. When `change` answers `undefined`, the choice goes back. */
export function choice(label, options, value, change, { disabled } = {}) {
  const element = h("select", { "aria-label": label, disabled });
  element.show = (newOptions, newValue) => {
    const same = element.options.length === newOptions.length && newOptions.every(([v, text], i) => element.options[i].value === String(v) && element.options[i].text === text);
    if (!same) element.replaceChildren(...newOptions.map(([v, text]) => h("option", { value: v, dir: rightToLeft() && "auto" }, text)));
    element.value = String(newValue);
    current = element.value;
  };
  let current;
  element.show(options, value);
  element.addEventListener("change", async () => {
    const before = current;
    current = element.value;
    if ((await change?.(element.value)) === undefined && change) element.value = current = before;
  });
  return element;
}

export function slider(label, { low = 0, high = 100, value, text = String }, change) {
  const output = h("output", {}, value === null ? "" : text(value));
  // The limits have to come first, or the value would be cut off at 100.
  const range = h("input", { type: "range", min: low, max: high, step: 1, value: value ?? low, "aria-label": label });
  const paint = () => range.style.setProperty("--filled", `${((range.value - low) / (high - low)) * 100}%`);
  paint();
  range.addEventListener("input", () => {
    output.textContent = text(Number(range.value));
    paint();
    change(Number(range.value), false);
  });
  range.addEventListener("change", () => change(Number(range.value), true));
  const element = h("div", { class: "slider" }, range, output);
  element.show = (newValue) => {
    range.value = newValue;
    output.textContent = text(newValue);
    paint();
  };
  return element;
}

export function searchBox(label, change) {
  const input = h("input", { type: "search", placeholder: label, "aria-label": label, spellcheck: "false" });
  input.addEventListener("input", () => change(fold(input.value.trim())));
  return h("label", { class: "search" }, glyph("search"), input);
}

// ---- parts of a page -------------------------------------------------------------------------

export const heading = (title, ...tools) => h("header", { class: "heading" }, h("h1", {}, title), h("div", { class: "tools" }, ...tools));

export const panel = (title, ...children) => h("section", { class: "panel" }, title && h("h2", {}, title), ...children);

export const quiet = (text) => h("p", { class: "quiet" }, text);

/** A line of a list: icon, name with something below it, and controls. */
export function row({ icon, name, detail, lit }, ...controls) {
  return h(
    "li",
    { class: "row", "data-lit": lit === undefined ? undefined : String(lit) },
    icon,
    h("div", { class: "about" }, h("span", { class: "name" }, name), detail && h("span", { class: "detail" }, detail)),
    h("div", { class: "controls" }, ...controls),
  );
}

export const rows = (...children) => h("ul", { class: "rows" }, ...children);

/**
 * Several views in the place of one. `views` are [name, open]; `open` gets the element to fill. It is a new one each
 * time, so an answer that comes after its view was left fills something nobody sees.
 */
export function tabs(views, place, open) {
  const buttons = views.map(([name], i) => h("button", { type: "button", role: "tab", onclick: () => show(i) }, name));
  function show(i) {
    buttons.forEach((element, at) => {
      element.setAttribute("aria-selected", String(at === i));
      element.tabIndex = at === i ? 0 : -1;
    });
    const view = h("div", { class: "stack" });
    place.replaceChildren(view);
    open(views[i][1], view, i);
  }
  const list = h("div", { class: "tabs", role: "tablist" }, ...buttons);
  list.addEventListener("keydown", (event) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key] * (rightToLeft() ? -1 : 1);
    if (!step) return;
    const next = (buttons.indexOf(document.activeElement) + step + buttons.length) % buttons.length;
    buttons[next].focus();
    show(next);
  });
  list.show = show;
  return list;
}

/** Shows only the elements whose text fits. Each has it in `element.words`. */
export function filter(elements, wanted) {
  let shown = 0;
  for (const element of elements) {
    element.hidden = !wanted.split(" ").every((word) => element.words.includes(word));
    shown += element.hidden ? 0 : 1;
  }
  return shown;
}
