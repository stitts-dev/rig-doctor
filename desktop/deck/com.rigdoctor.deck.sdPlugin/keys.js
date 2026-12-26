// What each live key shows and what a press asks for. No drawing and no network here, so it can be
// tested in Node; plugin.js does the rest.
(function () {
  const DASH = "–";
  /** A press this long is a hold. */
  const HOLD_MS = 600;

  const n = (v) => (v == null ? DASH : String(Math.round(v)));
  const clock = (at) => {
    const d = new Date(at);
    return `${d.getHours() % 12 || 12}:${String(d.getMinutes()).padStart(2, "0")}`;
  };

  /**
   * A key's text. `state` is the app's last answer, or null when it didn't answer. `local` holds
   * what a press brought back for a moment: `marked` ({at, clip}) `clipped`, `check` ({path, ms}, or "busy"),
   * and `seen`, when the newest waiting Claude session you already know about began to wait.
   */
  function face(kind, state, local = {}) {
    const f = (label, value, sub = "", invert = false) => ({ label, value, sub, invert });
    switch (kind) {
      case "claude": {
        const c = state?.claude;
        if (!c) return f("Claude", DASH);
        if (c.waiting) return f("Claude", String(c.waiting), "waiting", c.since > local.seen);
        return c.working ? f("Claude", String(c.working), "working") : f("Claude", "0", "idle");
      }
      // The mini screen shows the numbers. These keys only bring up its pages, and speak up when
      // something is wrong, so nothing is on both screens.
      case "ping": {
        const p = state?.ping;
        if (!p) return f("Show", DASH);
        if (!p.alert) return f("Show", "Network");
        return f("Network", !p.online ? "Off" : p.ms == null ? "Lost" : "Spike", "", true);
      }
      case "hw": {
        const h = state?.hw;
        if (!h) return f("Show", DASH);
        return h.hot ? f("GPU", "Hot", "", true) : f("Show", "Hardware");
      }
      case "panel": {
        const p = state?.panel;
        if (!p) return f("Screen", DASH);
        return p.held ? f("Screen", "Held", "hold for auto") : f("Screen", "Auto", "tap for next");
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
        return local.marked ? f("Marked", clock(local.marked.at), local.marked.clip ? "with clip" : "saved", true) : f("Lag", "Mark", "last 2 min");
      case "mic": {
        const m = state?.mic;
        if (!m) return f("Mic", DASH);
        return m.muted ? f("Mic", "Muted", "", true) : f("Mic", "On");
      }
      case "work": {
        const d = state?.desktop;
        return d ? f("Desktop", d.name, d.code ? "tap to leave" : "tap for Code") : f("Desktop", DASH);
      }
      case "clip": {
        const c = state?.clip;
        if (!c) return f("Clip", DASH);
        if (local.clipped) return f("Clip", "Saved", "", true);
        return c.on ? f("Clip", "Save", "hold to stop") : f("Clip", "Off", "tap to start");
      }
      case "match": {
        const m = state?.match;
        if (!m) return f("Match", DASH, state ? "no game" : "");
        const s = Math.floor(m.seconds);
        const time = `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
        // The first minute has too few minions for a rate to mean anything.
        return f(time, `${m.kills}/${m.deaths}/${m.assists}`, s < 60 ? "" : `${((m.cs * 60) / s).toFixed(1)} cs/min`);
      }
      case "globe": {
        const g = state?.globe;
        return g ? f("Globe", g.on ? "On" : "Off", "wallpaper") : f("Globe", DASH);
      }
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
      case "mic":
        return "/mic";
      case "work":
        return "/work";
      case "clip":
        return held ? "/clip/stop" : "/clip";
      case "match":
        return "/open";
      case "globe":
        return "/globe";
      default:
        return null;
    }
  }

  globalThis.Keys = { face, action };
})();
