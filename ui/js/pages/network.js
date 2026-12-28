// The connections of this computer, and which programs use them.

import { add, button, choice, glyph, h, heading, linux, number, panel, picture, quiet, row, rows, shield, t, toggle } from "../kit.js";
import { act, ask, call, every, fill } from "../program.js";

export function network(root) {
  const adapters = h("div", { class: "stack" });
  const programs = h("div", {});
  const flush = () => act(call("flush_dns"), t("The stored addresses are forgotten"));
  add(root, heading(t("Network"), button(t("Forget stored addresses"), flush, { title: t("Helps when a site moved or does not open") })), h("div", { class: "stack" }, adapters, programs));

  const read = () => fill(adapters, () => call("read_network"), (state) => (state.adapters.length ? state.adapters.map((adapter) => adapterPanel(adapter, state, read)) : quiet(t("No network adapters were found"))));
  const readPrograms = () =>
    fill(programs, () => call("connections"), (list) => {
      const online = list.filter((program) => program.remote.length);
      const waiting = list.filter((program) => !program.remote.length);
      const refresh = button(t("Refresh"), readPrograms, { kind: "small" });
      return panel(
        t("Programs on the network"),
        h("div", { class: "line" }, quiet(t("Connected: {0}, waiting for a connection: {1}", number(online.length), number(waiting.length))), refresh),
        rows(online.map(connectionRow)),
        h("details", {}, h("summary", {}, t("Waiting for a connection")), rows(waiting.map(connectionRow))),
      );
    });
  read();
  readPrograms();
  return read;
}

function adapterPanel(adapter, { dnsOptions, dnsRedirected }, read) {
  const { id, device, name, model, enabled, connected, ip, gateway, dns, manualDns, mac, speed, wireless } = adapter;
  const change = async (on) => {
    const sure = on || !connected || (await ask(t("Turn {0} off?", name), t("You are offline until you turn it on again."), t("Turn off"), { danger: true }));
    if (!sure) return undefined;
    const done = await act(call("set_device", { device, name, enabled: on }));
    // The adapter needs a moment until it has an address again.
    if (done) setTimeout(read, on ? 3000 : 500);
    return done;
  };
  const status = !enabled ? t("Off") : connected ? t("Connected") : t("Not connected");
  const head = row({ icon: h("span", { class: "picture" }, glyph(wireless ? "devices" : "globe")), name, detail: model, lit: enabled && connected }, h("span", { class: "state" }, status), device && shield(!linux), device && toggle(name, enabled, change));
  if (!enabled || !connected) return panel("", rows(head));

  const facts = [
    [t("Address"), ip],
    [t("Router"), gateway],
    ["DNS", dns.join(", ")],
    [t("Speed"), speed > 0 && speed < 1e12 && (speed >= 1e9 ? `${number(speed / 1e9)} Gb/s` : `${number(speed / 1e6)} Mb/s`)],
    [t("Hardware address"), mac],
  ].filter(([, value]) => value);
  const same = (option) => option.servers.length > 0 && option.servers.every((server) => dns.includes(server));
  const own = dnsOptions.find(same);
  const options = dnsOptions.map((option) => [option.id, `${option.name} (${option.description})`]);
  const current = own?.id ?? (manualDns ? "own" : "automatic");
  if (current === "own") options.unshift(["own", t("Typed in by hand: {0}", dns.join(", "))]);
  const chooseDns = async (option) => {
    if (option === "own") return undefined;
    const done = await act(call("set_dns", { adapter: id, option }));
    // On Linux the adapter gets its address again as well.
    if (done) setTimeout(read, linux ? 1500 : 0);
    return done;
  };
  return panel(
    "",
    rows(head),
    h("dl", { class: "facts" }, facts.map(([title, value]) => h("div", {}, h("dt", {}, title), h("dd", {}, value)))),
    h("div", { class: "setting" }, h("span", {}, t("DNS server"), h("small", {}, dnsRedirected ? t("Another program redirects DNS on this computer, so this choice may change nothing") : t("Finds the address of a site by its name"))), h("div", { class: "line" }, shield(!linux), choice(t("DNS server"), options, current, chooseDns))),
    pings(gateway),
  );
}

/** How long an answer takes, once a second while the page is open. */
function pings(gateway) {
  const targets = [
    [t("To the router"), gateway],
    [t("To the internet"), "1.1.1.1"],
  ].filter(([, address]) => address);
  const cells = targets.map(([name, address]) => ({ address, times: [], output: h("strong", {}, "–"), detail: h("span", { class: "detail" }), name }));
  const element = h("div", { class: "pings" }, cells.map((cell) => h("div", {}, h("span", {}, cell.name), cell.output, cell.detail)));
  const ask = async (cell) => {
    const time = await call("ping", { address: cell.address }).catch(() => null);
    cell.times.push(time);
    if (cell.times.length > 30) cell.times.shift();
    const answered = cell.times.filter((one) => one !== null);
    const lost = cell.times.length - answered.length;
    cell.output.textContent = time === null ? t("no answer") : `${time} ms`;
    cell.detail.textContent = answered.length > 2 ? [t("longest {0} ms", Math.max(...answered)), lost > 0 && t("{0} lost", lost)].filter(Boolean).join(" · ") : "";
  };
  every(1, element, () => Promise.all(cells.map(ask)));
  return element;
}

function connectionRow({ name, path, remote, listening }) {
  const detail = remote.length ? remote.slice(0, 3).join(", ") + (remote.length > 3 ? ` +${remote.length - 3}` : "") : t("Ports {0}", listening.slice(0, 8).join(", "));
  const block = path && !linux && button(t("Block"), async () => {
    const sure = await ask(t("Keep {0} off the internet?", name), t("The Windows firewall stops what it sends. You can undo this in the history."), t("Block"));
    if (sure) await act(call("block_internet", { path, blocked: true }));
  }, { kind: "small" });
  const element = row({ icon: picture(path), name, detail }, remote.length > 1 && h("span", { class: "figure" }, t("Connections: {0}", number(remote.length))), shield(Boolean(block)), block);
  element.title = remote.join("\n");
  return element;
}
