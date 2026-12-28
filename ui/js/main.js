// Starts the page: the rail on the left, the strip at the bottom and the command box.

import { button, glyph, h, picture, quiet, setElevated, speak, t } from "./kit.js";
import { desk } from "./pages/desk.js";
import { devices } from "./pages/devices.js";
import { disk } from "./pages/disk.js";
import { display } from "./pages/display.js";
import { commandLine } from "./pages/console.js";
import { history } from "./pages/history.js";
import { installed } from "./pages/installed.js";
import { network } from "./pages/network.js";
import { power } from "./pages/power.js";
import { programs } from "./pages/programs.js";
import { services } from "./pages/services.js";
import { settings } from "./pages/settings.js";
import { startup } from "./pages/startup.js";
import { windows } from "./pages/windows.js";
import { act, call, pageLeft, say, setVisible, strip, whenUndone } from "./program.js";
import * as timer from "./timer.js";
import * as vitals from "./vitals.js";

const { listen } = window.__TAURI__.event;

const app = await call("start");
speak(app.language, app.texts);
setElevated(app.elevated);
timer.setHibernation(app.hibernation);

/** The words after the name are for the command box, in both languages and without Turkish letters. */
const GROUPS = [
  [
    { id: "desk", name: t("Desk"), sign: "faders", open: desk, keywords: "masa mixer ses volume sahne scene ana home" },
    { id: "display", name: t("Display"), sign: "monitor", open: display, keywords: "ekran monitor cozunurluk resolution hertz kontrast" },
    { id: "power", name: t("Power"), sign: "power", open: power, keywords: "guc uyku sleep zamanlayici timer plan" },
  ],
  [
    { id: "programs", name: t("Running programs"), sign: "pulse", open: programs, keywords: "calisan programlar gorev yoneticisi task manager islem surec process pencere" },
    { id: "installed", name: t("Installed programs"), sign: "apps", open: installed, keywords: "yuklu programlar kaldir uninstall guncelle update uygulama app" },
    { id: "startup", name: t("Startup"), sign: "bolt", open: startup, keywords: "acilis baslangic autostart otomatik" },
    { id: "services", name: t("Services"), sign: "gears", open: services, keywords: "servisler hizmet services" },
  ],
  [
    { id: "disk", name: t("Disk"), sign: "disk", open: disk, keywords: "temizlik temizle cleanup yer alan bos space cache onbellek" },
    { id: "network", name: t("Network"), sign: "globe", open: network, keywords: "ag internet dns ping ip wifi baglanti" },
    { id: "devices", name: t("Devices"), sign: "devices", open: devices, keywords: "aygitlar donanim hardware bluetooth kamera" },
    { id: "windows", name: t("Windows settings"), sign: "paint", open: windows, keywords: "windows ayarlari tema theme gorev cubugu fare mouse klavye" },
  ],
  [
    { id: "console", name: t("Command line"), sign: "prompt", open: commandLine, keywords: "komut satiri powershell terminal cmd" },
    { id: "history", name: t("History"), sign: "history", open: history, keywords: "gecmis geri al undo" },
    { id: "settings", name: t("Settings"), sign: "settings", open: settings, keywords: "everyswitch ayarlari uygulama dil language" },
  ],
];
const PAGES = GROUPS.flat();

// ---- pages -----------------------------------------------------------------------------------

const root = document.getElementById("page");
let current;
let reload = () => {};

function open(id) {
  pageLeft();
  current = PAGES.find((page) => page.id === id) ?? PAGES[0];
  for (const element of document.querySelectorAll("#rail [data-page]")) {
    if (element.dataset.page === current.id) element.setAttribute("aria-current", "page");
    else element.removeAttribute("aria-current");
  }
  root.replaceChildren();
  root.scrollTop = 0;
  root.dataset.page = current.id;
  reload = current.open(root, app) ?? (() => {});
  whenUndone(reload);
}

function go(id) {
  open(id);
  call("change_settings", { change: { page: current.id } }).catch(() => {});
}

const link = ({ id, name, sign }) => h("button", { type: "button", class: "place", "data-page": id, onclick: () => go(id) }, glyph(sign), name);

const rights = app.elevated
  ? h("p", { class: "rights" }, glyph("shield"), t("Administrator"))
  : button(t("As administrator"), () => act(call("go_elevated", { page: current.id })), { sign: "shield", kind: "rights", title: t("Restart Everyswitch as administrator, so that Windows does not ask each time") });

document.getElementById("rail").append(
  h("div", { class: "brand" }, h("img", { src: "icon.svg", alt: "" }), h("span", {}, "Everyswitch")),
  h("button", { type: "button", class: "ask", onclick: () => openBox() }, glyph("search"), h("span", {}, t("What to do?")), h("kbd", {}, "Ctrl K")),
  ...GROUPS.map((group) => h("div", { class: "group" }, group.map(link))),
  rights,
);
document.getElementById("strip").append(strip, timer.pill);

// ---- command box -----------------------------------------------------------------------------

const box = commandBox();
const openBox = () => box.open();

function commandBox() {
  const input = h("input", { type: "text", role: "combobox", "aria-expanded": "true", "aria-controls": "found", "aria-autocomplete": "list", "aria-label": t("What to do?"), placeholder: t("Volume 30, close Chrome, shut down in 45 min…"), spellcheck: "false", autocomplete: "off" });
  const list = h("div", { id: "found", role: "listbox", "aria-label": t("Suggestions") });
  const dialog = h("dialog", { class: "box" }, h("label", {}, glyph("search"), input), list);
  document.body.append(dialog);
  let found = [];
  let chosen = 0;
  let asked = 0;

  const mark = (at) => {
    chosen = at;
    [...list.querySelectorAll("[role=option]")].forEach((option, i) => {
      option.setAttribute("aria-selected", String(i === chosen));
      if (i === chosen) option.scrollIntoView({ block: "nearest" });
    });
    input.setAttribute("aria-activedescendant", found.length ? `found-${chosen}` : "");
  };
  const option = (suggestion, i) => {
    const { title, detail, icon } = suggestion;
    const element = h("div", { role: "option", id: `found-${i}` }, icon ? picture(icon) : h("span", { class: "picture" }, glyph(signOf(suggestion.command))), h("span", { class: "name" }, title), h("span", { class: "detail" }, detail));
    element.addEventListener("click", () => run(suggestion));
    element.addEventListener("pointermove", () => chosen !== i && mark(i));
    return element;
  };
  async function suggest() {
    const text = input.value.trim();
    const number = ++asked;
    if (!text) {
      found = [];
      const examples = [t("volume 30"), t("shut down in 45 min"), t("dark theme off"), t("brightness 60")];
      list.replaceChildren(h("p", { class: "quiet" }, t("Type what you want, like:")), h("div", { class: "chips" }, examples.map((example) => button(example, () => ((input.value = example), input.focus(), suggest()), { kind: "chip" }))));
      return;
    }
    const answer = await call("suggest", { text });
    // A slower answer to an older text.
    if (number !== asked) return;
    found = answer;
    list.replaceChildren(...(found.length ? found.map(option) : [quiet(t("Nothing fits that"))]));
    mark(0);
  }
  async function run(suggestion) {
    dialog.close();
    const { command, title } = suggestion;
    if (command.type === "page") return go(command.page);
    if (command.type === "power" && !(await timer.isSure(command.action))) return;
    const answer = await act(call("run_suggestion", { command }));
    if (answer !== undefined) say(typeof answer === "string" ? answer : title);
    if (["tweak", "plan", "scene"].includes(command.type)) reload();
  }
  input.addEventListener("input", suggest);
  input.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && found[chosen]) {
      event.preventDefault();
      run(found[chosen]);
    }
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (step && found.length) {
      event.preventDefault();
      mark((chosen + step + found.length) % found.length);
    }
  });
  // A click beside the box closes it.
  dialog.addEventListener("click", (event) => event.target === dialog && dialog.close());
  return {
    open() {
      if (document.querySelector("dialog[open]")) return;
      input.value = "";
      dialog.showModal();
      suggest();
      lookAround().then(suggest, () => {});
    },
  };
}

const signOf = ({ type, action }) =>
  ({ level: "volume", mute: "volume", brightness: "brightness", screenOff: "moon", media: "play", tweak: "paint", windowsPage: "out", plan: "bolt", scene: "faders", cancelSchedule: "cancel", schedule: "history" })[type] ?? (type === "page" ? "right" : (timer.actions().find(({ id }) => id === action)?.sign ?? "right"));

/** Programs come and go, so the command box looks again each time. */
const lookAround = () => call("refresh_suggestions", { pages: PAGES.map(({ id, name, keywords }) => ({ id, name, keywords })) });

// ---- keys, visibility ------------------------------------------------------------------------

document.addEventListener("keydown", (event) => {
  if (event.ctrlKey && !event.altKey && event.key.toLowerCase() === "k") {
    event.preventDefault();
    openBox();
  } else if (event.key === "F5") {
    reload();
  }
});
// The menu of the browser would offer to print or reload this window.
document.addEventListener("contextmenu", (event) => event.target.closest("input, .output") || event.preventDefault());

const measuring = vitals.start();
function seen(now) {
  setVisible(now);
  if (now) measuring.show();
  else measuring.hide();
}
window.addEventListener("unhandledrejection", ({ reason }) => say(reason?.message ?? String(reason), { bad: true }));

timer.followTimer();
seen(!app.hidden);
open(app.page);
listen("seen", ({ payload }) => seen(payload));
listen("command-box", openBox);
say(t("Ctrl + K opens the command box from every page."));
if (app.commandBox) openBox();
call("ready");
// The first look takes a second because of the Start menu, so it is done before somebody waits for it.
setTimeout(() => lookAround().catch(() => {}), 1500);
