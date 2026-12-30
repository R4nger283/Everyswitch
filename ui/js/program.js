// Talking to the program behind the page, and telling the user what came of it.

import { button, glyph, h, quiet, t } from "./kit.js";

const { invoke, Channel } = window.__TAURI__.core;

/** Calls a command from app/src/commands.rs. What it throws has a `code` of Windows and a `message` for the user. */
export async function call(command, values) {
  try {
    return await invoke(command, values);
  } catch (error) {
    throw Object.assign(new Error(error?.message ?? String(error)), { code: error?.code ?? 0 });
  }
}

/** What did not come from the program is a mistake in these scripts. The tests look for them in the console. */
function report(error) {
  if (error.code === undefined) console.error(error);
}

/** A channel through which the program sends many things for one call. */
export function channel(heard) {
  const pipe = new Channel();
  pipe.onmessage = heard;
  return pipe;
}

/**
 * For `watch_…` and `stop_…`: starts with a listener and answers with what stops it. Each command waits for the one
 * before. Otherwise a "stop" can arrive after the next "watch" and silence that one.
 */
export function watcher(what) {
  let last = Promise.resolve();
  const send = (command, values) => (last = last.catch(() => {}).then(() => call(command, values)));
  return (heard) => {
    send(`watch_${what}`, { channel: channel(heard) });
    return () => send(`stop_${what}`);
  };
}

// ---- the strip at the bottom -----------------------------------------------------------------

const message = h("div", { class: "message", role: "status" });
export const strip = message;

let undone = () => {};
/** Called after something was undone, so that the page can show how things are now. */
export const whenUndone = (work) => (undone = work);

export function say(text, { bad = false, line } = {}) {
  const parts = [h("span", { class: "text", title: text }, text)];
  if (bad) parts.unshift(glyph("warning"));
  if (line?.canUndo) parts.push(button(t("Undo"), () => undo(line.id), { kind: "small", sign: "undo" }));
  message.classList.toggle("bad", bad);
  message.replaceChildren(...parts);
}

export async function undo(id) {
  if (await act(call("undo", { id }))) undone();
}

/**
 * Waits for a command and tells what happened: the title of its line in the history, or `text`.
 * Answers `undefined` when it did not work.
 */
export async function act(work, text) {
  try {
    const result = await work;
    if (typeof result?.title === "string") say(result.title, { line: result });
    else if (text) say(text);
    return result ?? true;
  } catch (error) {
    report(error);
    say(error.message, { bad: true });
    return undefined;
  }
}

/** Calls `work` with the newest value only and never twice at once: dragging a fader makes hundreds of values. */
export function newestOnly(work) {
  let busy = false;
  let waiting = [];
  return async (value) => {
    waiting = [value];
    if (busy) return;
    busy = true;
    try {
      while (waiting.length) await work(waiting.pop());
    } catch (error) {
      say(error.message, { bad: true });
    } finally {
      busy = false;
    }
  };
}

/** Puts into `place` what `show` makes of the data, or what went wrong. Keeps the old content while it waits. */
export async function fill(place, read, show) {
  const late = setTimeout(() => place.childElementCount || place.append(quiet(t("One moment…"))), 250);
  place.setAttribute("aria-busy", "true");
  try {
    const data = await read();
    place.replaceChildren(...[show(data)].flat());
    return data;
  } catch (error) {
    report(error);
    place.replaceChildren(quiet(error.message), button(t("Try again"), () => fill(place, read, show)));
    return undefined;
  } finally {
    clearTimeout(late);
    place.removeAttribute("aria-busy");
  }
}

// ---- questions -------------------------------------------------------------------------------

/**
 * Asks before something that can't be taken back, or for more than a yes: `text` can be elements too. `check` runs
 * after a yes, and the question stays open when it answers `undefined`.
 */
export function ask(title, text, yes, { danger = false, seconds, check } = {}) {
  return new Promise((answer) => {
    const dialog = h("dialog", { class: "question", "aria-label": title });
    const left = h("span", { class: "left" });
    const close = (result) => () => dialog.close(result);
    const no = button(seconds ? t("Go back") : t("Cancel"), close("no"));
    // The Enter key takes the answer that breaks nothing.
    no.autofocus = danger || Boolean(seconds);
    const agree = async () => (check && (await check()) === undefined) || dialog.close("yes");
    dialog.append(
      h("h2", {}, title),
      typeof text === "string" ? h("p", {}, text, " ", left) : h("div", { class: "content" }, text),
      h(
        "div",
        { class: "answers" },
        button(yes, agree, { kind: danger ? "danger" : "main" }),
        no,
      ),
    );
    let timer;
    if (seconds) {
      const end = Date.now() + seconds * 1000;
      const count = () => {
        const rest = Math.ceil((end - Date.now()) / 1000);
        left.textContent = t("Going back in {0} s.", Math.max(rest, 0));
        if (rest <= 0) dialog.close("no");
      };
      count();
      timer = setInterval(count, 250);
    }
    dialog.addEventListener("close", () => {
      clearInterval(timer);
      dialog.remove();
      answer(dialog.returnValue === "yes");
    });
    document.body.append(dialog);
    dialog.showModal();
  });
}

// ---- work that goes on while a page is open --------------------------------------------------

let running = [];
let visible = true;

/** `start` answers with what stops it. It is stopped while nobody can see the window. */
export function whileOpen(start) {
  const work = { start, stop: visible ? start() : undefined };
  running.push(work);
}

/** Repeats `work` for as long as `element` is on the page. */
export function every(seconds, element, work) {
  whileOpen(() => {
    let stopped = false;
    // One after another: a slow computer must not collect them.
    const next = async () => {
      if (!element.isConnected) return;
      await work();
      if (!stopped) timer = setTimeout(next, seconds * 1000);
    };
    let timer = setTimeout(next, 0);
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  });
}

/** Its own uninstaller removes the program, or the user closes it. `then` is called when the program is really gone. */
export function whenGone(id, element, then) {
  if (element.dataset.going) return;
  element.dataset.going = "";
  let gone = false;
  every(2, element, async () => {
    if (gone || (await call("is_installed", { id }).catch(() => true))) return;
    gone = true;
    then();
  });
}

export function pageLeft() {
  running.forEach((work) => work.stop?.());
  running = [];
}

export function setVisible(now) {
  if (visible === now) return;
  visible = now;
  for (const work of running) {
    if (visible) work.stop = work.start();
    else work.stop?.();
  }
}
