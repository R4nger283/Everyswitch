// The desk: every volume and the brightness as faders, and what the computer is doing.

import { chart } from "../chart.js";
import { add, button, choice, figure, glyph, h, number, panel, percent, picture, quiet, size, t } from "../kit.js";
import { act, ask, call, channel, fill, newestOnly, say, whileOpen } from "../program.js";
import { powerButtons, timerForm } from "../timer.js";
import { history, watchVitals } from "../vitals.js";

export function desk(root) {
  add(root, h("div", { class: "desk" }, mixer(), h("div", { class: "side" }, music(), power(), scenes()), charts()));
}

// ---- faders ----------------------------------------------------------------------------------

function mixer() {
  const strips = new Map();
  let order = [];
  const chooseDevice = (devices) => (id) => {
    const device = devices().find((d) => d.id === id);
    return act(call("choose_audio_device", { device: id, name: device?.name ?? "" }));
  };
  let state = { outputs: [], inputs: [] };
  const output = choice(t("Speakers"), [], "", chooseDevice(() => state.outputs));
  const input = choice(t("Microphone"), [], "", chooseDevice(() => state.inputs));
  const silent = quiet(t("No speaker or headphones found"));
  silent.hidden = true;
  const channels = h("div", { class: "channels" }, silent);

  const showDevices = (select, devices) => {
    select.parentElement.hidden = devices.length === 0;
    select.show(devices.map((d) => [d.id, d.name]), devices.find((d) => d.isDefault)?.id ?? "");
  };
  const showState = (newState) => {
    state = newState;
    showDevices(output, state.outputs);
    showDevices(input, state.inputs);
    order = state.faders.map((fader) => fader.id);
    silent.hidden = order.length > 0;
    for (const [id, strip] of strips) {
      if (!order.includes(id)) {
        strip.remove();
        strips.delete(id);
      }
    }
    for (const fader of state.faders) {
      if (!strips.has(fader.id)) {
        const strip = soundStrip(fader);
        strips.set(fader.id, strip);
        channels.append(strip);
      }
      strips.get(fader.id).show(fader);
    }
  };
  const showPeaks = (peaks) => peaks.forEach((peak, i) => strips.get(order[i])?.peak(peak));

  whileOpen(() => {
    call("watch_sound", { channel: channel((update) => (update.state ? showState(update.state) : showPeaks(update.peaks))) });
    return () => call("stop_sound");
  });

  const place = h("div", { class: "mixer-body" }, channels);
  call("monitor_controls")
    .then((monitors) => {
      const brightness = monitors.find((monitor) => monitor.brightness !== null)?.brightness;
      if (brightness !== undefined) place.append(brightnessStrip(brightness));
    })
    .catch(() => {});

  return h(
    "section",
    { class: "mixer panel" },
    h(
      "header",
      {},
      h("h1", {}, t("Desk")),
      h("label", { class: "device" }, glyph("volume"), output),
      h("label", { class: "device" }, glyph("microphone"), input),
    ),
    place,
  );
}

/** A vertical fader with its value above it. `change` gets 0 to 100. */
function fader(name, value, change) {
  const output = h("output", {}, number(value));
  // The limits come first, or the value would be cut off.
  const range = h("input", { type: "range", class: "fader", min: 0, max: 100, step: 1, value, "aria-label": name });
  let held = false;
  let touched = 0;
  const set = (percentage) => {
    touched = Date.now();
    output.textContent = number(percentage);
    change(percentage);
  };
  range.addEventListener("input", () => set(Number(range.value)));
  range.addEventListener("pointerdown", () => (held = true));
  range.addEventListener("pointerup", () => (held = false));
  range.addEventListener("pointercancel", () => (held = false));
  // The wheel turns the volume up and down, like in other volume mixers.
  const wheel = (event) => {
    event.preventDefault();
    range.value = Number(range.value) - Math.sign(event.deltaY) * 2;
    set(Number(range.value));
  };
  return {
    output,
    range,
    wheel,
    show(percentage) {
      // The system repeats our own changes a moment later. They must not pull the fader out of the hand.
      if (held || Date.now() - touched < 400) return;
      range.value = percentage;
      output.textContent = number(percentage);
    },
  };
}

function soundStrip({ id, name, path }) {
  const isMicrophone = id === "microphone";
  const send = newestOnly((level) => call("set_level", { fader: id, level: level / 100 }));
  const { output, range, wheel, show } = fader(name, 0, send);
  const level = h("i");
  const [on, off] = isMicrophone ? ["microphone", "microphoneOff"] : ["volume", "mute"];
  let muted = false;
  const mute = h("button", { type: "button", class: "mute", "aria-pressed": "false" });
  const showMuted = (now) => {
    muted = now;
    mute.setAttribute("aria-pressed", String(muted));
    mute.setAttribute("aria-label", muted ? t("Unmute: {0}", name) : t("Mute: {0}", name));
    mute.title = mute.getAttribute("aria-label");
    mute.replaceChildren(glyph(muted ? off : on));
    element.classList.toggle("muted", muted);
  };
  mute.addEventListener("click", async () => {
    const before = muted;
    showMuted(!before);
    if ((await act(call("set_muted", { fader: id, muted: !before }))) === undefined) showMuted(before);
  });
  const own = id === "master" || isMicrophone;
  const icon = own ? h("span", { class: "picture" }, glyph(isMicrophone ? "microphone" : "speaker")) : picture(path, "speaker");
  const element = h("div", { class: "channel", "data-kind": own ? id : "program" }, output, h("div", { class: "throw" }, h("span", { class: "meter" }, level), h("span", { class: "way" }, range)), mute, icon, h("span", { class: "name", title: name }, name));
  element.addEventListener("wheel", wheel, { passive: false });
  element.show = (state) => {
    show(Math.round(state.level * 100));
    if (state.muted !== muted) showMuted(state.muted);
  };
  element.peak = (peak) => {
    // Ears hear loudness on a logarithmic scale: the meter shows -48 to 0 decibels.
    const height = peak > 0 ? Math.max(0, 1 + (20 * Math.log10(peak)) / 48) : 0;
    level.style.setProperty("--level", height.toFixed(3));
  };
  showMuted(false);
  return element;
}

function brightnessStrip(value) {
  const name = t("Brightness");
  const { output, range, wheel } = fader(name, value, newestOnly((percentage) => call("set_control", { device: null, control: "brightness", percent: percentage })));
  const element = h("div", { class: "channel", "data-kind": "brightness" }, output, h("div", { class: "throw" }, h("span", { class: "way" }, range)), h("span", { class: "picture" }, glyph("brightness")), h("span", { class: "name" }, name));
  element.addEventListener("wheel", wheel, { passive: false });
  return element;
}

// ---- charts ----------------------------------------------------------------------------------

function charts() {
  const cpu = chart({ name: t("Processor"), lines: [t("Processor")], text: percent, top: 100 });
  const gpu = chart({ name: t("Graphics"), lines: [t("Graphics")], text: percent, top: 100 });
  const memory = chart({ name: t("Memory"), lines: [t("Memory")], text: percent, top: 100 });
  const network = chart({ name: t("Network"), lines: [t("Download"), t("Upload")], text: (bytes) => t("{0}/s", size(bytes)) });
  const show = () => {
    const now = history.at(-1);
    if (!now) return;
    cpu.show(history.map((r) => [r.cpu]));
    gpu.hidden = !now.gpu;
    if (now.gpu) {
      const { temperature, memoryUsed, memoryTotal, watts } = now.gpu;
      const facts = [
        temperature !== null && figure(`${number(temperature)} °C`),
        memoryUsed !== null && (memoryTotal ? `${size(memoryUsed)} / ${size(memoryTotal)}` : size(memoryUsed)),
        watts !== null && figure(`${number(watts)} W`),
      ];
      gpu.show(history.map((r) => [r.gpu?.load ?? 0]), facts.filter(Boolean).join(" · "));
    }
    memory.show(history.map((r) => [(100 * r.memoryUsed) / r.memoryTotal]), `${size(now.memoryUsed)} / ${size(now.memoryTotal)}`);
    network.show(history.map((r) => [r.download, r.upload]));
  };
  show();
  watchVitals(show);
  return h("div", { class: "charts" }, cpu, gpu, memory, network);
}

// ---- the right side --------------------------------------------------------------------------

function music() {
  const title = h("span", { class: "title" });
  const artist = h("span", { class: "artist" });
  const press = (name, sign, title) => button("", () => act(call("press_media", { button: name })), { sign, title, kind: "round" });
  const play = press("playPause", "play", t("Play or pause"));
  const element = panel(t("Now playing"), h("div", { class: "song" }, title, artist), h("div", { class: "keys" }, press("previous", "previous", t("Previous track")), play, press("next", "next", t("Next track"))));
  element.classList.add("music");
  const show = ({ playing }) => {
    element.classList.toggle("silent", !playing);
    title.textContent = playing?.title ?? t("Nothing is playing");
    title.title = title.textContent;
    artist.textContent = playing?.artist ?? "";
    play.replaceChildren(glyph(playing?.playing ? "pause" : "play"));
  };
  show({ playing: null });
  watchVitals(show);
  return element;
}

const power = () => panel(t("Power"), powerButtons(["lock", "sleep", "restart", "shutDown"]), h("details", {}, h("summary", {}, t("Do it later")), timerForm()));

function scenes() {
  const list = h("div", { class: "scenes" });
  const name = h("input", { type: "text", maxlength: 40, placeholder: t("Name, like Gaming"), "aria-label": t("Name of the scene") });
  const read = () =>
    fill(list, () => call("read_scenes"), (scenes) =>
      scenes.length
        ? scenes.map((scene) => h("div", { class: "scene" }, applyButton(scene), button("", () => remove(scene), { sign: "cancel", title: t("Delete {0}", scene.name), kind: "round" })))
        : quiet(t("Remembers the volumes, brightness, theme and power plan of this moment.")),
    );
  const applyButton = (scene) => button(scene.name, () => act(call("apply_scene", { name: scene.name })).then((text) => typeof text === "string" && say(text)), { title: scene.text, kind: "wide" });
  const remove = async (scene) => {
    if (await ask(t("Delete {0}?", scene.name), scene.text, t("Delete"), { danger: true })) {
      await act(call("delete_scene", { name: scene.name }), t("Scene deleted: {0}", scene.name));
      await read();
    }
  };
  const save = async () => {
    const wanted = name.value.trim();
    if (await act(call("save_scene", { name: wanted }), t("Scene saved: {0}", wanted))) {
      name.value = "";
      await read();
    }
  };
  const form = h("form", { class: "line", onsubmit: (event) => (event.preventDefault(), save()) }, name, button(t("Save"), save));
  read();
  return panel(t("Scenes"), list, form);
}
