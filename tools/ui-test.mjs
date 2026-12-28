// Opens the window beside the screen and checks every page in both languages, themes and sizes. Then it uses the
// window like a person would. Nothing on the computer is changed.
//
//   cargo build -p everyswitch
//   node tools/ui-test.mjs target/debug/everyswitch.exe [folder for pictures] [parts, like turkish,normal]
//   xvfb-run -a node tools/ui-test.mjs target/debug/everyswitch [folder for pictures] [parts]
//
// Wayland paints no window that is behind another. There the parts have to run one after the other.

import { join, resolve } from "node:path";
import { pressEverything, standIn } from "./press-everything.mjs";
import { openWindow, wait } from "./window.mjs";

const [exe = "target/debug/everyswitch.exe", pictures, parts] = process.argv.slice(2);
const faults = [];
const PAGES = ["desk", "display", "power", "programs", "installed", "startup", "services", "disk", "network", "devices", "system", "console", "history", "settings"];

const onWindows = process.platform === "win32";

// Undoing this deletes a value that is not there, and on Linux a file that is not there.
const NOTHING = onWindows ? { type: "registry", values: [{ root: "HKCU", path: "Software\\Everyswitch test", name: "nothing", value: null }], announce: "nobody" } : { type: "autostart", enabled: false };
const CHANGE = { id: "1", time: Date.now(), title: "A test change", undo: [NOTHING] };

/** Runs in the page: what a person would find ugly or a screen reader would not understand. */
function lookForFaults() {
  const found = new Set();
  const clean = (element) => [...element.childNodes].filter((node) => !node.classList?.contains("glyph")).map((node) => node.textContent).join("").trim();
  const place = (element) => `${element.tagName.toLowerCase()}.${element.className} "${(clean(element) || element.getAttribute("aria-label") || "").slice(0, 50)}"`;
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
    const mayBeCut = element.closest(".name, .detail, .title, .artist, .path, .output, .saved, .channels, .scene, .crumb, .device");
    const isBox = style.display !== "inline" && element.clientWidth > 0;
    if (own && isBox && !mayBeCut && element.scrollWidth > element.clientWidth + 1) found.add(`text is cut off: ${place(element)}`);
    if (element.matches("select") && !mayBeCut) {
      const pen = document.createElement("canvas").getContext("2d");
      pen.font = style.font;
      const needed = pen.measureText(element.selectedOptions[0]?.text ?? "").width + 34;
      if (needed > element.clientWidth) found.add(`choice is cut off: ${place(element)} ${element.selectedOptions[0].text}`);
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
  if (parts && !parts.split(",").includes(name)) return;
  const window = await openWindow({ exe: resolve(exe), ...options });
  const check = (what, fine) => void (fine || faults.push(`${name}: ${what}`));
  const look = async (view) => {
    for (const fault of await window.run(lookForFaults)) faults.push(`${name}, ${view}: ${fault}`);
    if (pictures) await window.picture(join(resolve(pictures), `${name}-${view}.png`));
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
async function settled(window) {
  let before = -1;
  for (let i = 0; i < 40; i++) {
    const now = await window.run(() => (document.querySelector("#page [aria-busy]") ? -1 : document.querySelectorAll("#page *").length));
    if (now === before && now > 0) return;
    before = now;
    await wait(350);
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
  await window.type("system settings");
  await window.until("suggestions", () => document.querySelectorAll("#found [role=option]").length > 0);
  await look("suggestions");
  await window.press("Enter");
  await window.until("the page", () => document.querySelector("#page").dataset.page === "system");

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
  await window.click("Delete Evening");
  await window.until("the question", () => document.querySelector("dialog.question[open]"));
  await window.click("Delete", "dialog.question");
  await window.until("the end of the scene", () => !document.querySelector(".scene"));

  // The command line.
  await window.go("console");
  await window.run(() => document.querySelector("#page .command").focus());
  await window.type(onWindows ? "6 * 7; Write-Error 'that is wrong'" : "echo $((6 * 7)); echo 'that is wrong' >&2");
  await window.press("Enter");
  await window.until("the answer", () => /42[^]*that is wrong/.test(document.querySelector(".output").textContent));
  check("mistakes are red", (await text(window, ".output .bad")).includes("that is wrong"));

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

  // The licenses of others.
  await window.go("settings");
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
  window.asked = [];
  return {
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
});

// The command box and the timer at the bottom belong to no page; they are used above.
const everything = () => withWindow("everything", { port: 9395, settings: { language: "en", theme: "dark", page: "desk" }, pretend: standIn }, (window, { check }) => pressEverything(window, { pages: PAGES, elsewhere: ["run_suggestion", "cancel_schedule"], check }));

const started = Date.now();
// Three at a time, so that a small computer can keep up.
await Promise.all([use().then(normal), smallest().then(madeUp), everything()]);
const seconds = Math.round((Date.now() - started) / 1000);
console.log(faults.length ? `${faults.join("\n")}\n\n${faults.length} faults, ${seconds} s` : `Everything is fine, ${seconds} s`);
process.exit(faults.length ? 1 : 0);
