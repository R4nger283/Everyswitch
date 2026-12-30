// The settings of Everyswitch itself.

import { add, button, choice, h, heading, linux, panel, quiet, t, toggle } from "../kit.js";
import { act, call, say } from "../program.js";
import { shortcutsPanel } from "../shortcuts.js";

export function settings(root, app) {
  const { offers } = app;
  const change = async (values) => {
    const now = await act(call("change_settings", { change: values }));
    if (now) Object.assign(app.settings, now);
    return now;
  };
  const setting = (name, detail, control) => h("div", { class: "setting" }, h("span", {}, name, detail && h("small", {}, detail)), control);
  const onOff = (name, detail, on, work) => setting(name, detail, toggle(name, on, work));
  const language = choice(t("Language"), app.languages, app.language, async (language) => {
    const done = await change({ language });
    // Every text on the page changes, so it starts anew.
    if (done) location.reload();
    return done;
  });
  const themes = [
    ["system", t("Like the system")],
    ["dark", t("Dark")],
    ["light", t("Light")],
  ];
  const news = h("div", { class: "stack" });
  app.showNews = () => {
    news.hidden = !app.newer;
    if (app.newer) news.replaceChildren(newVersion(app.newer));
  };
  app.showNews();
  const lookNow = async () => {
    try {
      app.foundNewer(await call("newer_version", { urgent: true }));
    } catch (error) {
      return say(error.message, { bad: true });
    }
    if (app.newer) news.scrollIntoView({ block: "nearest" });
    else say(t("This is the newest version"));
  };
  const parts = [
    news,
    panel(t("Appearance"), setting(t("Language"), "", language), setting(t("Theme"), "", choice(t("Theme"), themes, app.settings.theme, (theme) => change({ theme })))),
    panel(
      t("Start and close"),
      onOff(t("Start at sign-in"), offers.tray ? t("As an icon in the tray, without a window") : "", app.autostart, async (on) => {
        const done = await act(call("set_autostart", { on }));
        if (done) app.autostart = on;
        return done;
      }),
      offers.tray && onOff(t("Keep running in the tray"), t("Closing the window leaves an icon there"), app.settings.stayInTray, (stayInTray) => change({ stayInTray })),
    ),
    offers.hotkey && shortcutsPanel(app, change),
    panel(
      t("Rights"),
      quiet(
        app.elevated
          ? t("Everyswitch runs as administrator. It does not ask before each change to the whole computer.")
          : t("Everyswitch runs with your normal rights. For changes to the whole computer the system asks you first; those have a shield."),
      ),
      !app.elevated && !linux && button(t("Restart as administrator"), () => act(call("go_elevated", { page: "settings" })), { sign: "shield" }),
    ),
    panel(
      t("New versions"),
      onOff(t("Look for new versions"), t("Asks GitHub once a day whether there is one"), app.settings.lookForUpdates, (lookForUpdates) => change({ lookForUpdates })),
      button(t("Look now"), lookNow, { sign: "restart" }),
    ),
    panel(t("About"), quiet(t("Everyswitch {0}. Free and open source, under the MIT license.", app.version)), h("div", { class: "line" }, button(t("Open the project page"), () => act(call("open_project_page")), { sign: "out" }), button(t("Open source licenses"), showLicenses))),
  ];
  add(root, heading(t("Settings")), h("div", { class: "stack" }, parts));
}

function newVersion({ version, canInstall }) {
  const page = () => act(call("open_release_page", { version }));
  const update = () => {
    say(t("Downloading version {0}…", version));
    return act(call("update_everyswitch"));
  };
  return panel(
    t("Version {0} is out", version),
    canInstall && quiet(t("Everyswitch closes for a moment and opens again. Your settings and scenes stay.")),
    h("div", { class: "line" }, canInstall && button(t("Update now"), update, { sign: "restart", kind: "main" }), button(canInstall ? t("What is new") : t("Download"), page, { sign: "out", kind: canInstall ? "" : "main" })),
  );
}

/** The licenses of everything this program is made of. tools/licenses.mjs collects them. */
async function showLicenses() {
  const text = await (await fetch("licenses.txt")).text();
  const dialog = h("dialog", { class: "licenses", "aria-label": t("Open source licenses") }, h("pre", { tabindex: 0 }, text), button(t("Close"), () => dialog.close(), { kind: "main" }));
  dialog.addEventListener("close", () => dialog.remove());
  document.body.append(dialog);
  dialog.showModal();
}
