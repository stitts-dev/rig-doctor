// What each live key shows and what a press asks for. No drawing and no network here, so it can be
// tested in Node; plugin.js does the rest.
(function () {
  const DASH = "–";
  /** A press this long is a hold. */
  const HOLD_MS = 600;

  const n = (v) => (v == null ? DASH : String(Math.round(v)));
  /** `off` draws the icon grey: there is nothing to show, or what it stands for is off. */
  const key = (icon, text, { alert = false, off = false } = {}) => ({ icon, text, alert, off });
  const none = (icon) => key(icon, DASH, { off: true });

  /**
   * A key's icon and the words under it, or `lines` for the one key that is all numbers. `state` is
   * the app's last answer, or null when it didn't answer. `local` holds what a press brought back
   * for a moment: `clipped`, `check` ({path, ms}, or "busy"), and `seen`, when the newest waiting
   * Claude session you already know about began to wait.
   */
  function face(kind, state, local = {}) {
    switch (kind) {
      case "claude": {
        const c = state?.claude;
        if (!c) return none("chat");
        if (c.waiting) return key("chat", `${c.waiting} waiting`, { alert: c.since > local.seen });
        return c.working ? key("chat", `${c.working} working`) : key("chat", "Idle", { off: true });
      }
      // The mini screen shows the numbers. These keys only bring up its pages, and speak up when
      // something is wrong, so nothing is on both screens.
      case "ping": {
        const p = state?.ping;
        if (!p) return none("wifi");
        if (!p.alert) return key("wifi", "Network");
        return key("wifi", !p.online ? "Offline" : p.ms == null ? "Lost" : "Spike", { alert: true });
      }
      case "hw": {
        const h = state?.hw;
        if (!h) return none("chip");
        return h.hot ? key("chip", "GPU hot", { alert: true }) : key("chip", "Hardware");
      }
      case "panel": {
        const p = state?.panel;
        if (!p) return none("cycle");
        return p.held ? key("pin", "Held") : key("cycle", "Auto");
      }
      case "route": {
        if (local.check === "busy") return key("route", "Checking");
        if (local.check) return key("route", `${n(local.check.ms)} ms`);
        const r = state?.route;
        if (!r?.enough) return none("route");
        return key("route", r.tie ? "Route tie" : r.best === "relay" ? "Relay" : "Direct");
      }
      case "mic": {
        const m = state?.mic;
        if (!m) return none("mic");
        return m.muted ? key("micOff", "Muted", { alert: true }) : key("mic", "Live");
      }
      case "work": {
        const d = state?.desktop;
        return d ? key(d.code ? "code" : "desktops", d.name) : none("desktops");
      }
      case "clip": {
        const c = state?.clip;
        if (!c) return none("film");
        if (local.clipped) return key("check", "Saved", { alert: true });
        return c.on ? key("record", "Save clip") : key("film", "Clips off", { off: true });
      }
      case "match": {
        const m = state?.match;
        if (!m) return key("trophy", state ? "No match" : DASH, { off: true });
        const s = Math.floor(m.seconds);
        const time = `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
        // The first minute has too few minions for a rate to mean anything.
        return { lines: [time, `${m.kills}/${m.deaths}/${m.assists}`, s < 60 ? "" : `${((m.cs * 60) / s).toFixed(1)} cs/min`], alert: false };
      }
      case "globe": {
        const g = state?.globe;
        if (!g) return none("globe");
        // Which view the desktop is on, like the switch in its corner.
        return g.on ? (g.home ? key("house", "Home") : key("globe", "World")) : key("globe", "Globe off", { off: true });
      }
      case "split":
        return key("split", "Split");
      case "main":
        return key("main", "Focus");
      case "grid":
        return key("grid", "Grid");
      case "undo":
        return key("undo", "Put back");
      default:
        return key("", DASH, { off: true });
    }
  }

  const PRESS = {
    claude: "/claude", ping: "/panel/net", hw: "/panel/sys", panel: "/panel/next", route: "/check", mic: "/mic", work: "/work", clip: "/clip",
    match: "/open", globe: "/globe", split: "/arrange/split", main: "/arrange/main", grid: "/arrange/grid", undo: "/arrange/undo",
  };
  const HOLD = { claude: "/panel/home", globe: "/globe/off", panel: "/panel/auto", route: "/open", clip: "/clip/stop" };

  /** The request a press makes, or null. */
  function action(kind, heldMs) {
    return (heldMs >= HOLD_MS && HOLD[kind]) || PRESS[kind] || null;
  }

  globalThis.Keys = { face, action };
})();
