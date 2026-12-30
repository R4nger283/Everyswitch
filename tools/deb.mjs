// Packs the program into a .deb, the package of Ubuntu, Debian and Linux Mint. Used by release.mjs.

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";

const ROOT = join(import.meta.dirname, "..");
const ID = "io.github.r4nger283.everyswitch";
const PAGE = "https://github.com/R4nger283/Everyswitch";

/** What has to be there. Ubuntu 22.04 and Debian 12 are the oldest systems that have all of it. */
const DEPENDS = [
  "libc6 (>= 2.35)",
  "libgcc-s1",
  "libgtk-3-0",
  "libwebkit2gtk-4.1-0 (>= 2.42)",
  "libpulse0",
  "libdbus-1-3",
  // The icon next to the clock.
  "libayatana-appindicator3-1",
  // `gsettings` and `gio`, for the settings of the desktop and the trash.
  "libglib2.0-bin",
  // Opens folders and pages of the internet.
  "xdg-utils",
  // Asks for the password.
  "pkexec",
];
/** The brightness of monitors with a plug of their own. */
const RECOMMENDS = ["ddcutil"];

const languages = readdirSync(join(ROOT, "core", "languages")).map((file) => ({
  code: basename(file, ".json").replace("-", "_"),
  texts: JSON.parse(readFileSync(join(ROOT, "core", "languages", file), "utf8")),
}));
/** The text in English and then in every other language, each written by `write(text, code)`. */
const t = (text) => (write) => [write(text), ...languages.map(({ code, texts }) => write(texts[text], code))].join("\n");

const inEntry = (key) => (text, code) => `${key}${code ? `[${code}]` : ""}=${text}`;
const desktopEntry = `[Desktop Entry]
Type=Application
Name=Everyswitch
${t("Control everything on your computer from one window")(inEntry("Comment"))}
${t("volume;sound;brightness;monitor;processes;services;startup;clean up;shut down;")(inEntry("Keywords"))}
Exec=everyswitch
TryExec=everyswitch
Icon=${ID}
Categories=System;
Actions=box;

[Desktop Action box]
${t("Open the command box")(inEntry("Name"))}
Exec=everyswitch --box
`;

const xml = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const inPolicy = (tag) => (text, code) => `    <${tag}${code ? ` xml:lang="${code}"` : ""}>${xml(text)}</${tag}>`;
/** What the window that asks for the password says. For a few minutes this one Everyswitch isn't asked again. */
const policy = `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE policyconfig PUBLIC "-//freedesktop//DTD PolicyKit Policy Configuration 1.0//EN" "http://www.freedesktop.org/standards/PolicyKit/1/policyconfig.dtd">
<policyconfig>
  <vendor>Everyswitch</vendor>
  <vendor_url>${PAGE}</vendor_url>
  <icon_name>${ID}</icon_name>
  <action id="${ID}.change">
${t("Change something for the whole computer")(inPolicy("description"))}
${t("Everyswitch wants to change something for the whole computer")(inPolicy("message"))}
    <defaults>
      <allow_any>auth_admin</allow_any>
      <allow_inactive>auth_admin</allow_inactive>
      <allow_active>auth_admin_keep</allow_active>
    </defaults>
    <annotate key="org.freedesktop.policykit.exec.path">/usr/bin/everyswitch</annotate>
  </action>
</policyconfig>
`;

const license = readFileSync(join(ROOT, "LICENSE"), "utf8").trim();
const copyright = `Everyswitch
${PAGE}

${license}

The licenses of the parts it is made of are in its settings, under "Open source licenses".
`;

/** Writes the package for `program` to `file`. */
export function pack({ program, version, file }) {
  const icon = (name) => readFileSync(join(ROOT, "app", "icons", name));
  const icons = [["32x32", "32x32.png"], ["64x64", "64x64.png"], ["128x128", "128x128.png"], ["256x256", "128x128@2x.png"], ["512x512", "icon.png"]];
  const files = {
    "usr/bin/everyswitch": readFileSync(program),
    [`usr/share/applications/${ID}.desktop`]: desktopEntry,
    [`usr/share/polkit-1/actions/${ID}.policy`]: policy,
    [`usr/share/icons/hicolor/scalable/apps/${ID}.svg`]: readFileSync(join(ROOT, "ui", "icon.svg")),
    ...Object.fromEntries(icons.map(([size, name]) => [`usr/share/icons/hicolor/${size}/apps/${ID}.png`, icon(name)])),
    "usr/share/doc/everyswitch/copyright": copyright,
  };
  const size = Object.values(files).reduce((sum, data) => sum + Buffer.byteLength(data), 0);
  const control = `Package: everyswitch
Version: ${version}
Architecture: amd64
Maintainer: R4nger283 <252844597+R4nger283@users.noreply.github.com>
Installed-Size: ${Math.ceil(size / 1024)}
Depends: ${DEPENDS.join(", ")}
Recommends: ${RECOMMENDS.join(", ")}
Section: utils
Priority: optional
Homepage: ${PAGE}
Description: Control everything on your computer from one window
 Volumes, screens, power, programs, services, disk space, network, devices and
 the settings of the desktop, with a history that can take changes back.
`;
  const sums = Object.entries(files).map(([path, data]) => `${createHash("md5").update(data).digest("hex")}  ${path}\n`);

  const folder = mkdtempSync(join(tmpdir(), "everyswitch-deb-"));
  try {
    chmodSync(folder, 0o755);
    for (const [path, data] of Object.entries({ ...files, "DEBIAN/control": control, "DEBIAN/md5sums": sums.join("") })) {
      mkdirSync(dirname(join(folder, path)), { recursive: true, mode: 0o755 });
      writeFileSync(join(folder, path), data);
      chmodSync(join(folder, path), path.startsWith("usr/bin/") ? 0o755 : 0o644);
    }
    execFileSync("dpkg-deb", ["--root-owner-group", "-Zxz", "--build", folder, file], { stdio: "inherit" });
  } finally {
    rmSync(folder, { recursive: true });
  }
}
