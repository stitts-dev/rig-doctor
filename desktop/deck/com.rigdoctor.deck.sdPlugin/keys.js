// What each live key shows and what a press asks for. No drawing and no network here, so it can be
// tested in Node; plugin.js does the rest.
(function () {
  const DASH = "–";
  /** A press this long is a hold. */
  const HOLD_MS = 600;
  const PAGE = { clock: "Clock", net: "Network", sys: "Hardware" };

  const n = (v) => (v == null ? DASH : String(Math.round(v)));
  const clock = (at) => {
    const d = new Date(at);
    return `${d.getHours() % 12 || 12}:${String(d.getMinutes()).padStart(2, "0")}`;
  };

  /**
   * A key's text. `state` is the app's last answer, or null when it didn't answer. `local` holds
   * what a press brought back for a moment: `marked` (a time) and `check` ({path, ms}, or "busy").
   */
  function face(kind, state, local = {}) {
    const f = (label, value, sub = "", invert = false) => ({ label, value, sub, invert });
    switch (kind) {
      case "claude": {
        const c = state?.claude;
        if (!c) return f("Claude", DASH);
        if (c.waiting) return f("Claude", String(c.waiting), "waiting", true);
        return c.working ? f("Claude", String(c.working), "working") : f("Claude", "0", "idle");
      }
      case "ping": {
        const p = state?.ping;
        if (!p) return f("Ping", DASH);
        return p.online ? f("Ping", n(p.ms), p.ms == null ? "lost" : "ms", p.alert) : f("Ping", "OFF", "no internet", true);
      }
      case "hw": {
        const h = state?.hw;
        if (!h) return f("GPU", DASH);
        return f("GPU", h.gpu_c == null ? DASH : `${h.gpu_c}°`, `CPU ${n(h.cpu_pct)}%`, h.hot);
      }
      case "panel": {
        const p = state?.panel;
        return p ? f("Screen", PAGE[p.page] ?? DASH, p.held ? "Held" : "Auto") : f("Screen", DASH);
      }
      case "route": {
        if (local.check === "busy") return f("Route", "…", "checking");
        if (local.check) return f("Now", n(local.check.ms), `ms ${local.check.path}`);
        const r = state?.route;
        if (!r) return f("Route", DASH);
        if (!r.enough) return f("Route", DASH, "needs matches");
        return r.tie ? f("Route", "Tie", "stay direct") : f("Best", r.best === "relay" ? "Relay" : "Direct", "from matches");
      }
      case "mark":
        return local.marked ? f("Marked", clock(local.marked), "saved", true) : f("Lag", "Mark", "last 2 min");
      default:
        return f("", DASH);
    }
  }

  /** The request a press makes, or null. */
  function action(kind, heldMs) {
    const held = heldMs >= HOLD_MS;
    switch (kind) {
      case "claude":
        return "/claude";
      case "ping":
        return "/panel/net";
      case "hw":
        return "/panel/sys";
      case "panel":
        return held ? "/panel/auto" : "/panel/next";
      case "route":
        return held ? "/open" : "/check";
      case "mark":
        return held ? "/marks" : "/mark";
      default:
        return null;
    }
  }

  globalThis.Keys = { face, action };
})();
