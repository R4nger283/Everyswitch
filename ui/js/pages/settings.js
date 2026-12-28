// The settings of Everyswitch itself.

import { add, button, choice, h, heading, panel, quiet, t, toggle } from "../kit.js";
import { act, call } from "../program.js";

export function settings(root, app) {
  const change = async (values) => {
    const now = await act(call("change_settings", { change: values }));
    if (now) Object.assign(app.settings, now);
    return now;
  };
  const setting = (name, detail, control) => h("div", { class: "setting" }, h("span", {}, name, detail && h("small", {}, detail)), control);
  const onOff = (name, detail, on, work) => setting(name, detail, toggle(name, on, work));
  const language = choice(t("Language"), [["en", "English"], ["tr", "Türkçe"]], app.language, async (language) => {
    const done = await change({ language });
    // Every text on the page changes, so it starts anew.
    if (done) location.reload();
    return done;
  });
  const themes = [
    ["windows", t("Like Windows")],
    ["dark", t("Dark")],
    ["light", t("Light")],
  ];
  const parts = [
    panel(t("Appearance"), setting(t("Language"), "", language), setting(t("Theme"), "", choice(t("Theme"), themes, app.settings.theme, (theme) => change({ theme })))),
    panel(
      t("Start and close"),
      onOff(t("Start with Windows"), t("Opens as an icon next to the clock, without a window"), app.autostart, async (on) => {
        const done = await act(call("set_autostart", { on }));
        if (done) app.autostart = on;
        return done;
      }),
      onOff(t("Keep running next to the clock"), t("Closing the window leaves the icon there"), app.settings.stayInTray, (stayInTray) => change({ stayInTray })),
      onOff(t("Open with Ctrl + Alt + K"), t("From anywhere, as long as Everyswitch is running"), app.settings.hotkey, (hotkey) => change({ hotkey })),
    ),
    panel(
      t("Rights"),
      quiet(
        app.elevated
          ? t("Everyswitch runs as administrator. It does not ask before each change to the whole computer.")
          : t("Everyswitch runs with your normal rights. For changes to the whole computer Windows asks you first; those have a shield."),
      ),
      !app.elevated && button(t("Restart as administrator"), () => act(call("go_elevated", { page: "settings" })), { sign: "shield" }),
    ),
    panel(t("About"), quiet(t("Everyswitch {0}. Free and open source, under the MIT license.", app.version)), h("div", { class: "line" }, button(t("Open the project page"), () => act(call("open_project_page")), { sign: "out" }), button(t("Open source licenses"), showLicenses))),
  ];
  add(root, heading(t("Settings")), h("div", { class: "stack" }, parts));
}

/** The licenses of everything this program is made of. tools/licenses.mjs collects them. */
async function showLicenses() {
  const text = await (await fetch("licenses.txt")).text();
  const dialog = h("dialog", { class: "licenses", "aria-label": t("Open source licenses") }, h("pre", { tabindex: 0 }, text), button(t("Close"), () => dialog.close(), { kind: "main" }));
  dialog.addEventListener("close", () => dialog.remove());
  document.body.append(dialog);
  dialog.showModal();
}
