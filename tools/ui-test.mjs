// Opens the window beside the screen and checks every page in all languages, both themes and two sizes. Then it uses
// the window like a person would. Nothing on the computer is changed.
//
//   cargo build -p everyswitch
//   node tools/ui-test.mjs target/debug/everyswitch.exe [folder for pictures] [parts, like turkish,normal]
//   xvfb-run -a node tools/ui-test.mjs target/debug/everyswitch [folder for pictures] [parts]
//
// Wayland paints no window that is behind another. There the parts have to run one after the other.

import { join, resolve } from "node:path";
import { everyText, languages, textsOfWindows } from "./every-text.mjs";
import { pressEverything, standIn } from "./press-everything.mjs";
import { openWindow, wait } from "./window.mjs";

const [exe = "target/debug/everyswitch.exe", pictures, parts] = process.argv.slice(2);
const faults = [];
const known = new Set();
const onWindows = process.platform === "win32";
const PAGES = ["desk", "display", "power", "optimizer", onWindows && "debloat", "programs", "installed", "startup", "services", "disk", "network", "devices", "system", "console", "history", "settings"].filter(Boolean);

// Undoing this deletes a value that is not there, and on Linux a file that is not there.
const NOTHING = onWindows ? { type: "registry", values: [{ root: "HKCU", path: "Software\\Everyswitch test", name: "nothing", value: null }], announce: "nobody" } : { type: "autostart", enabled: false };
const CHANGE = { id: "1", time: Date.now(), title: "A test change", undo: [NOTHING] };

/** Runs in the page: what a person would find ugly or a screen reader would not understand. */
function lookForFaults() {
  const found = new Set();
  const clean = (element) => [...element.childNodes].filter((node) => !node.classList?.contains("glyph")).map((node) => node.textContent).join("").trim();
  const place = (element) => `${element.tagName.toLowerCase()}.${element.className} "${(clean(element) || element.getAttribute("aria-label") || "").slice(0, 50)}"`;
  const pen = document.createElement("canvas").getContext("2d");
  const widthOf = (text, style) => ((pen.font = style.font), pen.measureText(text).width);
  const shown = [...document.querySelectorAll("body *")].filter((element) => element.checkVisibility() && !element.closest("svg, option, script"));
  for (const element of shown) {
    const style = getComputedStyle(element);
    const own = [...element.childNodes].filter((node) => node.nodeType === Node.TEXT_NODE).map((node) => node.data).join("").trim();
    const texts = [own, element.title, element.getAttribute("aria-label"), element.placeholder].filter(Boolean);
    if (texts.some((text) => /undefined|NaN|\[object|Invalid Date|\{\d\}/.test(text))) found.add(`broken text: ${place(element)}`);
    if (element.matches("button, input, select, [role=option], [role=listbox], dialog")) {
      const label = element.getAttribute("aria-label") ?? (element.labels?.[0]?.textContent || clean(element));
      if (!label.trim()) found.add(`has no name: ${element.outerHTML.slice(0, 120)}`);
    }
    // Names of programs and windows may end with "…", texts of Everyswitch may not.
    const mayBeCut = !window.ownTexts?.has(own) && element.closest(".name, .detail, .title, .artist, .path, .output, .saved, .channels, .scene, .crumb, .device");
    const isBox = style.display !== "inline" && element.clientWidth > 0;
    if (own && isBox && !mayBeCut && element.scrollWidth > element.clientWidth + 1) found.add(`text is cut off: ${place(element)}`);
    if (own && style.webkitLineClamp !== "none" && !mayBeCut && element.scrollHeight > element.clientHeight + 1) found.add(`text needs more lines: ${place(element)}`);
    // Chinese, Japanese and Korean may go on in the next line anywhere.
    if (own && isBox && window.ownTexts?.has(own) && !/[\u3040-\u9fff\uac00-\ud7af]/.test(own)) {
      const broken = own.split(/[\s-]+/).find((word) => widthOf(word, style) > element.clientWidth + 1);
      if (broken) found.add(`"${broken}" is broken in two: ${place(element)}`);
    }
    if (element.matches(".about, .what") && element.clientWidth < 100) found.add(`has ${element.clientWidth} px: ${place(element)}`);
    if (element.matches("select, input[placeholder]") && !mayBeCut) {
      const text = element.placeholder ?? element.selectedOptions[0]?.text ?? "";
      const room = element.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
      if (widthOf(text, style) > room + 1) found.add(`${element.localName} is too small: ${text}`);
    }
    // Nothing may stick out of its panel. Lists that scroll sideways are the exception.
    const around = element.parentElement?.closest(".panel, #page, #rail, #strip, dialog");
    if (around && !element.closest(".channels, .output, .saved") && style.position !== "absolute") {
      const [inner, outer] = [element, around].map((one) => one.getBoundingClientRect());
      if (inner.width > 0 && (inner.right > outer.right + 1 || inner.left < outer.left - 1)) found.add(`sticks out: ${place(element)} by ${Math.round(Math.max(inner.right - outer.right, outer.left - inner.left))} px`);
    }
  }
  return [...found];
}

/** `name` is for the messages; `use` gets the window. */
async function withWindow(name, options, use) {
  known.add(name);
  if (parts && !parts.split(",").includes(name)) return;
  // GitHub has nothing to do with these tests.
  const window = await openWindow({ exe: resolve(exe), ...options, settings: { lookForUpdates: false, ...options.settings } });
  const check = (what, fine) => void (fine || faults.push(`${name}: ${what}`));
  const look = async (view, { picture = true } = {}) => {
    for (const fault of await window.run(lookForFaults)) faults.push(`${name}, ${view}: ${fault}`);
    if (pictures && picture) await window.picture(join(resolve(pictures), `${name}-${view}.png`));
  };
  try {
    await use(window, { check, look });
  } catch (error) {
    faults.push(`${name}: ${error.stack}`);
    if (pictures) await window.picture(join(resolve(pictures), `${name}-failed.png`));
  } finally {
    for (const problem of await window.problems()) faults.push(`${name}: ${problem}`);
    await window.close();
  }
}

/** Waits until a page has stopped growing: some lists take a second to come. */
async function settled(window, pause = 350) {
  let before = -1;
  for (let i = 0; i < 14000 / pause; i++) {
    const now = await window.run(() => (document.querySelector("#page [aria-busy]") ? -1 : document.querySelectorAll("#page *").length));
    if (now === before && now > 0) return;
    before = now;
    await wait(pause);
  }
}

async function visitAll(window, look) {
  for (const page of PAGES) {
    await window.go(page);
    await settled(window);
    await look(page);
  }
}

const text = (window, selector) => window.run((selector) => document.querySelector(selector)?.textContent ?? "", selector);

const use = () => withWindow("english", { port: 9391, settings: { language: "en", theme: "light", page: "power" }, files: { "history.jsonl": `${JSON.stringify(CHANGE)}\n` } }, async (window, { check, look }) => {
  check("opens on the page of the last time", (await text(window, "h1")) === "Power");

  // A timer that would lock the computer in two hours, and back.
  await window.until("the timer form", () => document.querySelector("#page .timer select"));
  await window.run(() => {
    const what = document.querySelector("#page .timer select");
    what.value = "lock";
    what.dispatchEvent(new Event("change", { bubbles: true }));
  });
  check("no warning when nothing gets closed", await window.run(() => document.querySelector("#page .timer .note").hidden));
  await window.click("2 h", "#page");
  await window.click("Set", "#page");
  await window.until("the timer", () => !document.querySelector(".pill").hidden);
  check("the timer counts", /^Lock in (2 h|1 h 59 min)$/.test(await text(window, ".pill span:nth-child(2)")));
  await look("timer");
  await window.click("Cancel", "#strip");
  await window.until("the end of the timer", () => document.querySelector(".pill").hidden);

  // A question can be answered with no.
  await window.click("Shut down", "#page");
  await window.until("the question", () => document.querySelector("dialog.question[open]"));
  await look("question");
  // Enter must not shut the computer down.
  check("the harmless answer comes first", (await window.run(() => document.activeElement.textContent)) === "Cancel");
  await window.click("Cancel", "dialog.question");
  await window.until("the end of the question", () => !document.querySelector("dialog.question"));

  // The command box, with the keyboard only.
  await window.press("k", { ctrl: true });
  await window.until("the command box", () => document.querySelector("dialog.box[open]"));
  await look("command box");
  await window.type("optimizer");
  await window.until("suggestions", () => document.querySelectorAll("#found [role=option]").length > 0);
  await look("suggestions");
  await window.press("Enter");
  await window.until("the page", () => document.querySelector("#page").dataset.page === "optimizer");
  // Where no monitor can be dimmed the box has to say so.
  if (!(await window.run(async () => (await window.__TAURI__.core.invoke("monitor_controls")).some((monitor) => monitor.brightness !== null)))) {
    await window.press("k", { ctrl: true });
    await window.until("the command box", () => document.querySelector("dialog.box[open]"));
    await window.type("brightness 60");
    await window.until("the suggestion", () => document.querySelector("#found [role=option]")?.textContent.includes("Brightness: 60"));
    await window.press("Enter");
    await window.until("why the brightness stays", () => document.querySelector(".message .text")?.textContent === "This screen does not let programs change its brightness.");
  }

  // Undoing a change.
  await window.go("history");
  await window.until("the history", () => document.querySelector("#page .row"));
  await look("history with a change");
  await window.click("Undo", "#page");
  await window.until("the undone change", () => document.querySelector("#page .undone"));
  check("says what was undone", (await text(window, ".message .text")) === "Undone: A test change");

  // A scene comes and goes.
  await window.go("desk");
  await window.run(() => document.querySelector(".side form input").focus());
  await window.type("Evening");
  await window.press("Enter");
  await window.until("the scene", () => document.querySelector(".scene"));
  await settled(window);
  await look("desk with a scene");
  // Then it comes by itself, because it is always that time.
  await window.click("Let Evening come by itself");
  await window.until("the question", () => document.querySelector("dialog.question[open]"));
  await window.click("Every day at these hours", "dialog.question");
  await window.run(() => ["0:00", "23:59"].forEach((time, i) => (document.querySelectorAll("dialog .time")[i].value = time)));
  await look("scene by itself");
  await window.click("Save", "dialog.question");
  await window.until("the hours", () => document.querySelector("#page .automatic")?.textContent === "00:00 – 23:59");
  await window.until("the scene that came by itself", () => document.querySelector('.scene[data-active="true"]'), 30);
  await window.click("Delete Evening");
  await window.until("the question", () => document.querySelector("dialog.question[open]"));
  await window.click("Delete", "dialog.question");
  await window.until("the end of the scene", () => !document.querySelector(".scene"));

  // The command line.
  await window.go("console");
  await window.run(() => document.querySelector("#page .command").focus());
  await window.type(onWindows ? "6 * 7; Write-Error 'that is wrong'" : "echo $((6 * 7)); echo 'that is wrong' >&2");
  await window.press("Enter");
  // The two ways out of a program don't wait for each other.
  await window.until("the answer", () => document.querySelector(".output").textContent.includes("42") && document.querySelector(".output .bad"));
  check("mistakes are red", (await text(window, ".output .bad")).includes("that is wrong"));
  await window.until("the end", () => [...document.querySelectorAll("#page .console button")].find((one) => one.textContent.trim() === "Stop").hidden);
  // Many lines must not hold up the window.
  await window.run(() => {
    window.longest = 0;
    let before = performance.now();
    window.ticking = setInterval(() => {
      const now = performance.now();
      window.longest = Math.max(window.longest, now - before);
      before = now;
    }, 20);
    document.querySelector("#page .command").focus();
  });
  await window.type(onWindows ? "1..60000" : "seq 60000");
  await window.press("Enter");
  await window.until("the last of many lines", () => document.querySelector(".output").lastChild.textContent === "60000", 40);
  const { longest, lines } = await window.run(() => {
    clearInterval(window.ticking);
    return { longest: window.longest, lines: document.querySelector(".output").childElementCount };
  });
  check(`many lines hold up the window for ${Math.round(longest)} ms`, longest < 1500);
  check(`${lines} lines are kept`, lines === 3000);

  // Whoever switches the view before the first one has its data must not get that one after all.
  const quickly = async (page, tab, expected) => {
    await window.run((page, tab) => {
      document.querySelector(`#rail [data-page="${page}"]`).click();
      [...document.querySelectorAll("#page [role=tab]")].find((one) => one.textContent === tab).click();
    }, page, tab);
    await wait(2500);
    const state = await window.run(() => ({ tab: document.querySelector("#page [aria-selected=true]").textContent, text: document.querySelector("#page").innerText }));
    if (state.tab !== tab || !state.text.includes(expected)) throw new Error(`"${tab}" shows ${state.tab}: ${state.text.slice(0, 200)}`);
  };
  await quickly("installed", "Update", "Look for updates");
  await quickly("disk", "What takes up space", "Lists the largest folders and files first.");

  // Keys that work from anywhere, where the desktop allows it.
  await window.go("settings");
  if (await window.run(() => Boolean(document.querySelector("#page .keys")))) {
    await window.run(() => document.querySelector("#page .keys").dispatchEvent(new KeyboardEvent("keydown", { key: "F9", keyCode: 120, ctrlKey: true, altKey: true, shiftKey: true, bubbles: true })));
    await window.click("Add", "#page .shortcut");
    await window.until("the shortcut", () => document.querySelector("#page .row kbd")?.textContent === "Ctrl+Alt+Shift+F9");
    check("the keys are free", !(await window.run(() => document.querySelector("#page .row .detail"))));
    await look("shortcut");
    await window.click("Delete Ctrl+Alt+Shift+F9");
    await window.until("the end of the shortcut", () => !document.querySelector("#page .row kbd"));
  }

  // The licenses of others.
  await window.click("Open source licenses");
  await window.until("the licenses", () => document.querySelector("dialog.licenses[open] pre").textContent.includes("Permission is hereby granted"));
  await look("licenses");
  await window.click("Close", "dialog.licenses");

  // Another language changes every text.
  await window.run(() => {
    const language = document.querySelector("#page select");
    language.value = "tr";
    language.dispatchEvent(new Event("change", { bubbles: true }));
  });
  await window.until("the other language", () => document.documentElement.lang === "tr" && document.querySelector("h1")?.textContent === "Ayarlar");
  check("still measures", await window.until("a reading", () => document.querySelector("#rail").textContent.includes("Masa")));
});

// The smallest window there can be, in the language with the longer words.
const smallest = () => withWindow("turkish", { port: 9392, settings: { language: "tr", theme: "dark", page: "desk" } }, async (window, { look }) => {
  await window.size(940, 600);
  await visitAll(window, look);
});
// The same pages in the usual size and the other colors.
const normal = () => withWindow("normal", { port: 9393, settings: { language: "en", theme: "light", page: "desk" } }, (window, { look }) => visitAll(window, look));

// What can't be tried for real, because it would update or delete something. These answers are made up.
function madeUpAnswers() {
  const update = (id, name) => ({ id, name, current: "1.0", available: "1.1" });
  const folder = (name, size, shared) => ({ name, path: `Z:\\${name}`, folder: true, size: size * 2 ** 30, files: 5, shared: shared * 2 ** 30, protected: null });
  const service = { id: "Some", name: "Some Service", description: "", state: "stopped", pid: 0, startType: "manual", program: null, system: false };
  const program = { id: "Old", name: "Old Program", publisher: "", version: "1", size: null, installed: null, icon: null, folder: null, origin: null, ownUninstaller: true };
  window.asked = [];
  window.uninstalled = false;
  return {
    read_installed: () => (window.uninstalled ? [] : [program]),
    is_installed: () => !window.uninstalled,
    uninstall: () => null,
    read_services: () => [{ ...service }],
    change_service({ step }) {
      service.state = step === "stop" ? "stopped" : "running";
      return { id: "2", time: Date.now(), title: `Service ${service.state}`, canUndo: true };
    },
    can_update: () => true,
    find_updates: () => [update("Some.Player", "Some Player"), update("Other.Tool", "Other Tool")],
    install_update({ id }) {
      window.asked.push(id);
      if (id === "Other.Tool") throw { code: 5, message: "The installer said no" };
    },
    analyze: () => ({ folder: folder("Z:", 30, 0), above: [], items: [folder("Game", 20, 15), folder("Videos", 10, 0)] }),
  };
}
const madeUp = () => withWindow("made up", { port: 9394, settings: { language: "en", theme: "dark", page: "installed" }, pretend: madeUpAnswers }, async (window, { check, look }) => {
  const rows = (selector) => window.run((selector) => [...document.querySelectorAll(selector)].map((row) => row.innerText.replace(/\s+/g, " ").trim()), selector);
  await window.until("the page", () => document.querySelector("#page [role=tab]"));
  await window.click("Remove", "#page .tabs");
  await window.until("the program", () => document.querySelector("#page .row"));
  await window.click("Remove", "#page .row");
  await window.until("the question", () => document.querySelector("dialog.question[open]"));
  await window.click("Remove", "dialog.question");
  await window.until("the uninstaller", () => document.querySelector(".message .text")?.textContent === "The uninstaller of Old Program is open");
  check("a program stays in the list while its uninstaller is open", (await rows("#page .row")).length === 1);
  await window.run(() => (window.uninstalled = true));
  check("a program leaves the list with the end of its uninstaller", await window.until("the end", () => !document.querySelector("#page .row") && document.querySelector(".message .text").textContent === "Finished removing: Old Program", 5).catch(() => false));

  await window.click("Update", "#page .tabs");
  await window.until("the button", () => document.querySelector("#page .stack.start button"));
  await window.click("Look for updates");
  await window.until("the updates", () => document.querySelectorAll("#page .row").length === 2);
  await look("updates");
  await window.click("Update all");
  await window.until("the end", () => document.querySelectorAll("#page .row")[1].innerText.includes("Try again"));
  check("every update is asked for once", (await window.run(() => window.asked.join())) === "Some.Player,Other.Tool");
  check("shows what was updated", /Some Player 1\.0 → 1\.1 Updated$/.test((await rows("#page .row"))[0]));
  check("shows what went wrong", (await text(window, ".message.bad .text")) === "The installer said no");

  await window.go("disk");
  await window.click("What takes up space");
  await window.until("the choice", () => document.querySelector("#page .stack select"));
  await window.click("Look");
  await window.until("the sizes", () => document.querySelectorAll(".size-row").length === 2);
  const sizes = await rows(".size-row");
  check("tells which files have a second name", sizes[0].includes("15 GB of it is also in another folder") && !sizes[1].includes("also"));
  await look("sizes");
  await window.click(onWindows ? "Move to the Recycle Bin" : "Move to the trash", ".size-row:first-child");
  await window.until("the question", () => document.querySelector("dialog.question[open]"));
  check("tells how much room there will be", (await text(window, "dialog.question p")).includes("Only 5 GB becomes free"));
  await look("sizes question");
  await window.click("Cancel", "dialog.question");

  await window.go("services");
  // The buttons are new after each change, and the new ones have to work like the first.
  for (const [button, state] of [["Start", "Running"], ["Stop", "Stopped"], ["Start", "Running"]]) {
    await window.until(`the button ${button}`, (name) => document.querySelector(`#page .row button[aria-label="${name}"], #page .row button[title="${name}"]`), 5, button);
    await window.click(button, "#page .row");
    const shows = await window.until(state, (state) => document.querySelector("#page .row .state").textContent === state, 3, state).catch(() => false);
    check(`the service shows "${state}" after "${button}"`, shows);
  }
});

// The page about bloat is only there on Windows, but it looks the same everywhere.
function answersOfWindows(core) {
  const app = (name, description, more) => ({ id: name, name, description, icon: null, recommended: true, uninstaller: null, ...more });
  const row = (id, group, description, needsAdmin = false) => ({ id, group, name: `The switch ${id}`, description, options: [], keywords: "", needsExplorerRestart: false, needsRestart: needsAdmin, needsAdmin, bloat: true, value: 1 });
  const switches = [row("a", "Ads and suggestions", ""), row("b", "In the background", "Starts with Windows and stays when you close it; when off, Edge says an organization manages it", true), row("c", "Usage data", "Short")];
  const line = (title) => ({ id: "1", time: Date.now(), title, canUndo: true, undone: false });
  window.asked = [];
  return {
    start: async () => ({ ...(await core.invoke("start")), system: "windows" }),
    read_bloat: () => [app("News", "News, with ads"), app("Tips", "Explains Windows"), app("Copilot", "It has an uninstaller of its own", { uninstaller: "x" }), app("Phone Link", "Shows the messages and pictures of your phone", { recommended: false })],
    has_restore_points: () => true,
    make_restore_point: () => (window.asked.push("restore point"), line("There is a restore point of today")),
    async remove_bloat({ id }) {
      window.asked.push(id);
      if (id === "Tips") throw { code: 5, message: "Windows could not remove it" };
      return line(`Removed: ${id}`);
    },
    read_tweaks: () => [...switches, { ...switches[0], id: "d", name: "Not bloat", bloat: false }],
    set_tweak: ({ id, value }) => ((switches.find((one) => one.id === id).value = value), line("A switch")),
    turn_off_bloat: () => (switches.forEach((one) => (one.value = 0)), line("Ads and tracking: off")),
    check_computer: () => [
      { name: "Refresh rate", detail: "A monitor with a long name: 60 Hz now, 144 Hz are possible", good: false, remedy: { type: "mode", device: "X", mode: { width: 1920, height: 1080, hz: 144 }, asksItself: false } },
      { name: "Monitor cable", detail: "Plugged into AMD Radeon(TM) Graphics, while NVIDIA GeForce RTX 5060 Laptop GPU has nothing to do. Put the cable into the other card", good: false, remedy: null },
      { name: "Startup", detail: "Start by themselves: 12 of 24", good: false, remedy: { type: "page", page: "startup" } },
      { name: "Memory", detail: "8.1 GB of 32 GB in use", good: true, remedy: null },
    ],
    try_mode: ({ mode }) => void window.asked.push(`${mode.hz} Hz`),
    restore_mode: () => void window.asked.push("back"),
  };
}
const debloat = () => withWindow("debloat", { port: 9396, settings: { language: "en", theme: "light", page: "debloat" }, pretend: answersOfWindows }, async (window, { check, look }) => {
  await window.size(940, 600);
  const chosen = () => window.run(() => [...document.querySelectorAll("#page .row input:checked")].length);
  await window.until("the apps", () => document.querySelectorAll("#page .row").length === 4);
  check("only what nobody misses is chosen", (await chosen()) === 2);
  check("the rail needs no scrolling", await window.run(() => document.querySelector("#rail").scrollHeight <= document.querySelector("#rail").clientHeight));
  await look("apps");
  await window.click("Remove", "#page .end");
  await window.until("the question", () => document.querySelector("dialog.question[open]"));
  check("names them", (await text(window, "dialog.question p")).startsWith("News, Tips. "));
  await window.click("Remove", "dialog.question");
  await window.until("the end", () => document.querySelector(".message.bad"));
  const states = await window.run(() => [...document.querySelectorAll("#page .state")].map((state) => state.textContent).join());
  check(`says what came of it: ${states}`, states === "Removed,,");
  check("asks for each of them", (await window.run(() => window.asked.join())) === "restore point,News,Tips");
  check("one restore point is enough", await window.run(() => !document.querySelector("#page .restore input").checked));

  await window.click("Ads and tracking", "#page .tabs");
  await window.until("the switches", () => document.querySelectorAll("#page [role=switch]").length === 3);
  check("counts them", (await text(window, "#page .line .quiet")) === "Switched on: 3 of 3");
  await window.click("The switch a");
  await window.until("the change", () => document.querySelector("#page .line .quiet").textContent === "Switched on: 2 of 3");
  await look("switches");
  await window.click("Turn everything off");
  await window.until("the end", () => document.querySelector("#page .line .quiet").textContent === "Switched on: 0 of 3");
  check("then there is nothing to turn off", await window.run(() => document.querySelector("#page .line .button").disabled));

  await window.go("optimizer");
  await window.until("the findings", () => document.querySelectorAll("#page .row").length === 4);
  await look("optimizer");
  await window.click("Set 144 Hz");
  await window.until("the question", () => document.querySelector("dialog.question[open]"));
  await window.click("Go back", "dialog.question");
  await window.until("the old picture", () => window.asked.at(-1) === "back");
  await window.until("the findings again", () => document.querySelectorAll("#page .row").length === 4);
  await window.click("Have a look");
  await window.until("the page", () => document.querySelector("#page").dataset.page === "startup");
});

// Every language, in the smallest window and as it looks on Windows. That one has more on its pages. There are more
// pictures of Arabic, because it is the only one that is written from right to left.
const all = Object.entries(languages());
const SHARES = 3;
const inLanguages = (share) => withWindow(`languages-${share + 1}`, { port: 9397 + share, settings: { language: "en", theme: share === 1 ? "light" : "dark", page: "settings" }, pretend: everyText, given: textsOfWindows() }, async (window, { look }) => {
  await window.size(940, 600);
  for (const [code, texts] of all.filter((_, i) => i % SHARES === share)) {
    await window.go("settings");
    await window.until("the choice", () => document.querySelector("#page select"));
    await window.run((code) => {
      const language = document.querySelector("#page select");
      language.value = code;
      language.dispatchEvent(new Event("change", { bubbles: true }));
    }, code);
    await window.until(code, (code) => document.documentElement.lang === code && document.querySelector("#page select"), 20, code);
    await window.run((texts) => void (window.ownTexts = new Set(texts)), Object.values(texts));
    // What is folded together is opened, and what only comes after a button is asked for.
    const unfold = async (selector) => {
      await settled(window, 100);
      await window.run((selector) => {
        for (const part of document.querySelectorAll("#page details")) part.open = true;
        for (const button of document.querySelectorAll(selector)) button.click();
      }, selector);
      await settled(window, 100);
    };
    for (const page of [...new Set([...PAGES, "debloat"])]) {
      await window.go(page);
      await unfold("#page button.program");
      await look(`${code} ${page}`, { picture: page === "desk" || page === "optimizer" || code === "ar" });
      const views = await window.run(() => document.querySelectorAll("#page .tabs [role=tab]").length);
      for (let i = 1; i < views; i++) {
        await window.run((i) => document.querySelectorAll("#page .tabs [role=tab]")[i].click(), i);
        await unfold(["installed", "disk"].includes(page) ? "#page .stack .main" : "none");
        await look(`${code} ${page} ${i + 1}`, { picture: page === "debloat" || code === "ar" });
      }
    }
  }
});

// The command box and the timer at the bottom belong to no page. They are used above, like the restore point.
const everything = () => withWindow("everything", { port: 9395, settings: { language: "en", theme: "dark", page: "desk" }, pretend: standIn }, (window, { check }) => pressEverything(window, { pages: PAGES, elsewhere: ["run_suggestion", "cancel_schedule", "make_restore_point"], check }));

const started = Date.now();
// Few at a time, so that a small computer can keep up.
await Promise.all([use().then(normal), smallest().then(madeUp).then(debloat), everything(), ...Array.from({ length: SHARES }, (_, share) => inLanguages(share))]);
for (const part of parts?.split(",") ?? []) if (!known.has(part)) faults.push(`there is no part "${part}", only ${[...known].join(", ")}`);
const seconds = Math.round((Date.now() - started) / 1000);
console.log(faults.length ? `${faults.join("\n")}\n\n${faults.length} faults, ${seconds} s` : `Everything is fine, ${seconds} s`);
process.exit(faults.length ? 1 : 0);
