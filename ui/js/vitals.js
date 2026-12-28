// What the computer is doing, measured once a second for as long as the window can be seen.

import { call, channel, whileOpen } from "./program.js";

/** How many seconds the charts reach back. */
export const LENGTH = 60;

/** The last readings, the newest at the end. */
export const history = [];
let last = 0;
const listeners = new Set();

export function start() {
  let stop = () => {};
  return {
    show() {
      const pipe = channel((vitals) => {
        const now = Date.now();
        // After a pause the old ones would claim to be the last minute.
        if (now - last > 5000) history.length = 0;
        last = now;
        history.push(vitals.metrics);
        if (history.length > LENGTH) history.shift();
        listeners.forEach((listener) => listener(vitals));
      });
      call("watch_metrics", { channel: pipe });
      stop = () => call("stop_metrics");
    },
    hide: () => stop(),
  };
}

export function listen(listener) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Hears every reading while the page is open. */
export const watchVitals = (listener) => whileOpen(() => listen(listener));
