// For a look at all texts in all languages: the answers that fill the pages with them, also with those that are only
// there on Windows. The texts themselves come from the sources of the program.

import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

const core = join(import.meta.dirname, "../core");
const read = (file) => readFileSync(join(core, file), "utf8");
const textsIn = (source) => [...source.matchAll(/t!\(\s*"((?:[^"\\]|\\.)*)"/g)].map(([, text]) => JSON.parse(`"${text}"`));

/** The languages by their codes. Each has all texts by their English ones. */
export const languages = () => Object.fromEntries(readdirSync(join(core, "languages")).map((file) => [file.replace(".json", ""), JSON.parse(read(`languages/${file}`))]));

/** What Windows has texts for: switches, apps and findings. */
export function textsOfWindows() {
  const switchesIn = (source, bloat) => {
    const read = (source) => {
      const [name] = textsIn(source);
      const [detail = ""] = textsIn(source.split(".about(")[1] ?? "");
      return { name, detail, options: textsIn(source.split(".options([")[1]?.split("])")[0] ?? ""), bloat };
    };
    return source.split(/\bnew\(/).slice(1).map(read).filter(({ name }) => name);
  };
  const [ordinary, bloat] = read("src/tweaks/windows.rs").split("fn bloat()");
  const findings = read("src/optimizer.rs") + read("src/optimizer/windows.rs");
  const names = [...findings.matchAll(/(?:finding\(\s*|name: )(t!\("[^"]*")/g)].flatMap(([, text]) => textsIn(text));
  return {
    switches: [...switchesIn(ordinary, false), ...switchesIn(bloat, true)],
    apps: textsIn(read("src/debloat.rs")),
    findings: { names, details: textsIn(findings).filter((text) => !names.includes(text)) },
  };
}

/** Runs before the scripts of the page. Lists are short, so that every page is there at once. */
export function everyText(core, { switches, apps, findings }) {
  let texts = {};
  const t = (text) => (texts[text] ?? text).replace(/\{(\d)\}/g, (place, i) => ["12", "34", "56"][i]);
  const about = (needsAdmin) => ({ keywords: "", needsExplorerRestart: false, needsRestart: false, needsAdmin, value: 1 });
  const made = {
    async start() {
      const start = await core.invoke("start");
      texts = start.texts;
      return { ...start, system: "windows" };
    },
    read_tweaks: () => switches.map(({ name, detail, options, bloat }, i) => ({ ...about(i % 3 === 0), id: String(i), group: t("Usage data"), name: t(name), description: t(detail), options: options.map(t), bloat })),
    // As much as it gets, so that the numbers are long.
    watch_metrics: ({ channel }) => {
      const metrics = { cpu: 100, memoryUsed: 127.9 * 2 ** 30, memoryTotal: 128 * 2 ** 30, gpu: { load: 100, temperature: 88, memoryUsed: 23.8 * 2 ** 30, memoryTotal: 24 * 2 ** 30, watts: 575 }, download: 88.8 * 2 ** 20, upload: 12.4 * 2 ** 20 };
      const next = () => channel.onmessage({ metrics, playing: null, schedule: null });
      next();
      clearInterval(window.everySecond);
      window.everySecond = setInterval(next, 1000);
    },
    read_bloat: () => apps.map((text, i) => ({ id: String(i), name: "Microsoft", description: t(text), icon: null, recommended: true, uninstaller: i ? null : "x" })),
    check_computer: () => findings.details.map((text, i) => ({ name: t(findings.names[i % findings.names.length]), detail: t(text), good: i % 2 === 1, remedy: i % 2 ? null : i % 4 ? { type: "plan", id: "x", name: t("Power plan") } : { type: "page", page: "optimizer" } })),
  };
  const shortened = (command) => async (values) => {
    const answer = await core.invoke(command, values);
    return Array.isArray(answer) ? answer.slice(0, 4) : answer;
  };
  return new Proxy(made, { get: (made, command) => made[command] ?? shortened(command) });
}
