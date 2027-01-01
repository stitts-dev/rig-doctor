// What each live key shows and what a press asks for. A key that switches something names what a press
// does, never what is up now, and is grey while the thing is off. No drawing and no network here, so it can be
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
   * What the keys for windows, desktops and the wallpaper become in Tarkov: a press of their own
   * would pull the player out of a raid. Each is [icon, word, press, hold].
   */
  const TARKOV = {
    work: ["map", "Map", "/tarkov/map", "/tarkov/map/other"],
    split: ["zoom", "Zoom", "/tarkov/zoom"],
    main: ["prev", "Previous", "/tarkov/previous"],
    grid: ["next", "Next", "/tarkov/next"],
    globe: ["box", "Items", "/panel/items", "/tarkov/items/clear"],
    undo: ["exit", "Extracts", "/tarkov/layer", "/tarkov/wiki"],
  };

  /**
   * Between raids, with another page than the map up, Zoom and Extracts would have nothing to act on.
   * There they bring up what to take and what to build. Map gives them back.
   */
  const LOBBY = {
    split: ["vest", "Kits", "/panel/kits"],
    undo: ["wrench", "Gunsmith", "/panel/gunsmith", "/tarkov/wiki"],
  };

  /** What they become in League while Voxren's coach answers. */
  const COACH = {
    work: ["views", "View", "/coach/view"],
    main: ["prev", "Previous", "/coach/previous"],
    grid: ["next", "Next", "/coach/next"],
    globe: ["coach", "Coach", "/coach/toggle"],
    split: ["camera", "New chat", "/chat/new"],
    // The hold opens a window over the game, to write in.
    undo: ["chat", "Last chat", "/panel/chat", "/chat/open"],
  };

  /** The key that brings up each page. */
  const KEY_OF = { sys: "hw", crash: "hw", power: "power", visual: "power", raid: "route", history: "route", quests: "match", map: "work", quest: "work", items: "globe", kits: "globe", gunsmith: "match", call: "match", plan: "work", matchup: "work", chat: "undo" };

  /** Maps with one drawing, where there is no next floor (../../src/tarkov-map.ts). */
  const ONE_FLOOR = ["Lighthouse", "Terminal", "Woods"];

  /** Whether the window and desktop keys are Tarkov's now. Tabbed out of it, they do their own jobs. */
  const steering = (state) => !!state?.tarkov && state.tarkov.front !== false;

  /** Whether Kits and Gunsmith have keys of their own now. */
  const inLobby = (state) => steering(state) && !state.tarkov.raid && state.panel?.page !== "map";

  /** Where they don't: in a raid a second press of Items brings up the kits, and tabbed out one of Match the guns to build. */
  const toKits = (state) => state.panel?.page === "items" && !!state.tarkov.raid && !!state.tarkov.kits;
  const toBuilds = (state) => state.panel?.page === "quests" && !steering(state) && !state.tarkov.raid && !!state.tarkov.builds;

  /** The key that brings up the page on the mini screen. */
  const keyOf = (state) => (inLobby(state) && { kits: "split", gunsmith: "undo" }[state.panel?.page]) || KEY_OF[state?.panel?.page];

  /** Whether those keys are the coach's now. */
  const coaching = (state) => !!state?.coach?.front;

  const clock = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;

  /** The Match key in Tarkov: the map, and the time left. A Scav's raid was already running. */
  function raidFace({ raid, found }) {
    if (!raid) return found ? key("trophy", "Match found", { alert: true }) : key("trophy", "No raid", { off: true });
    // White from the moment a server is found until the raid starts, for a player who has tabbed out.
    if (!raid.since) return { lines: [raid.map, "Loading", "Match found"], alert: true };
    const gone = Math.max(0, (Date.now() - new Date(raid.since)) / 1000);
    if (raid.scav || !raid.minutes) return { lines: [raid.map, clock(gone), "in raid"], alert: false };
    return { lines: [raid.map, clock(Math.max(0, raid.minutes * 60 - gone)), "left"], alert: false };
  }

  /** The Route key in Tarkov: where the server is, then how the last raid's ping was. */
  function serverFace({ raid, last }) {
    if (raid) return key("route", raid.server ?? "This PC");
    return last ? key("route", `${n(last.ping)} ms`) : key("route", "No raid", { off: true });
  }

  /**
   * A key's icon and the words under it, or `lines` for the one key that is all numbers. `state` is
   * the app's last answer, or null when it didn't answer. `local` holds what a press brought back
   * for a moment: `clipped` and `check` ({path, ms}, or "busy").
   */
  function face(kind, state, local = {}) {
    if (state?.tarkov && state.panel?.scene !== "game") {
      if (kind === "match") return toBuilds(state) && !state.tarkov.found ? key("wrench", "Gunsmith") : raidFace(state.tarkov);
      if (kind === "route") return serverFace(state.tarkov);
    }
    if (inLobby(state) && LOBBY[kind]) return key(LOBBY[kind][0], LOBBY[kind][1], { off: !(kind === "split" ? state.tarkov.kits : state.tarkov.builds) });
    if (steering(state)) {
      const onMap = state.panel?.page === "map";
      // On the map a press switches to the other of the two. From another page it brings the map up as it was left.
      if (kind === "undo") return !!state.tarkov.quests === onMap ? key("exit", "Extracts") : key("book", "Quests");
      if (kind === "work" && onMap && !ONE_FLOOR.includes(state.tarkov.map)) return key("floors", "Next floor");
      if (kind === "globe" && state.tarkov.news) return key("box", state.tarkov.news === "sold" ? "Sold" : "Insurance", { alert: true });
      if (kind === "globe" && toKits(state)) return key("vest", "Kits");
      if (TARKOV[kind]) return key(TARKOV[kind][0], TARKOV[kind][1]);
    }
    if (coaching(state)) {
      const { on, any } = state.coach;
      if (kind === "globe") return key("coach", on ? "Stop coach" : "Start coach", { off: !on });
      const { busy, any: chatted, ready } = state.chat ?? {};
      if (kind === "split") return key("camera", busy ? "Thinking" : "New chat");
      if (kind === "undo") return ready && state.panel?.page !== "chat" ? key("chat", "Answer", { alert: true }) : key("chat", "Last chat", { off: !chatted });
      if (COACH[kind]) return key(COACH[kind][0], COACH[kind][1], { off: !any });
    }
    switch (kind) {
      // The mini screen shows the numbers. These keys only bring up its pages, and speak up when
      // something is wrong, so nothing is on both screens.
      case "power":
        if (!state?.panel) return none("bolt");
        if (state.visual?.ready && state.panel.page !== "visual") return key("chart", "New chart", { alert: true });
        return state.visual?.busy ? key("chart", "Drawing") : key("bolt", "Power");
      case "back":
        return key("back", "Back");
      case "hw": {
        const h = state?.hw;
        if (!h) return none("chip");
        const trouble = h.crashed ? "Crashed" : h.low ? "Memory low" : h.hot ? "GPU hot" : null;
        return key("chip", trouble ?? "Hardware", { alert: !!trouble });
      }
      case "panel":
        // Whether a page is held is on the mini screen.
        return state?.panel ? key("cycle", "Next page") : none("cycle");
      case "route": {
        if (local.check === "busy") return key("route", "Checking");
        if (local.check) return key("route", `${n(local.check.ms)} ms`);
        const r = state?.route;
        if (!r?.enough) return none("route");
        return key("route", r.tie ? "Route tie" : r.best === "relay" ? "Relay" : "Direct");
      }
      case "overlay": {
        const o = state?.overlay;
        return o ? key("gauge", o.on ? "Hide stats" : "Show stats", { off: !o.on }) : none("gauge");
      }
      case "work": {
        const d = state?.desktop;
        return d ? (d.code ? key("desktops", "Leave code") : key("code", "Code")) : none("desktops");
      }
      case "clip": {
        const c = state?.clip;
        if (!c) return none("film");
        if (local.clipped) return key("check", "Saved", { alert: true });
        return c.on ? key("record", "Save clip") : key("film", "Start clips", { off: true });
      }
      case "match": {
        const m = state?.match;
        if (!m) return key("trophy", state ? "No match" : DASH, { off: true });
        const s = Math.floor(m.seconds);
        // The first minute has too few minions for a rate to mean anything.
        return { lines: [clock(s), `${m.kills}/${m.deaths}/${m.assists}`, s < 60 ? "" : `${((m.cs * 60) / s).toFixed(1)} cs/min`], alert: !!state.coach?.fresh && coaching(state) };
      }
      case "globe": {
        const g = state?.globe;
        return g ? key("globe", g.on ? "Hide globe" : "Show globe", { off: !g.on }) : none("globe");
      }
      case "split":
        return key("split", "Split");
      case "main":
        return key("main", "Focus");
      case "grid":
        return key("grid", "Grid");
      case "undo":
        return key("undo", "Put back");
      case "snip":
        return key("snip", "Snip");
      default:
        return key("", DASH, { off: true });
    }
  }

  /**
   * A key as it is drawn: `on` marks the one whose page is on the mini screen, and with nobody there
   * every key goes grey with the screen, except one with news.
   */
  function shown(kind, state, local) {
    const f = face(kind, state, local);
    const mine = keyOf(state) === kind && (steering(state) || coaching(state) || (kind !== "work" && kind !== "globe")) && (state.panel.page !== "gunsmith" || !!state.tarkov);
    const afk = state?.panel?.scene === "afk";
    return { ...f, off: !!f.off || (afk && !f.alert), on: mine && !afk };
  }

  const PRESS = {
    power: "/panel/power", hw: "/panel/sys", back: "/panel/previous", panel: "/panel/next", route: "/check", overlay: "/overlay", work: "/work", clip: "/clip",
    match: "/open", globe: "/globe", split: "/arrange/split", main: "/arrange/main", grid: "/arrange/grid", undo: "/arrange/undo", snip: "/snip",
  };
  const HOLD = { power: "/visual", panel: "/panel/auto", route: "/open", clip: "/clip/stop" };

  /** The request a press makes, or null. */
  function action(kind, heldMs, state) {
    if (state?.tarkov && state.panel?.scene !== "game") {
      if (kind === "match") return toBuilds(state) && !state.tarkov.found ? "/panel/gunsmith" : "/panel/quests";
      if (kind === "route") return state.tarkov.raid ? "/panel/raid" : "/panel/history";
    }
    if (inLobby(state) && LOBBY[kind]) return (heldMs >= HOLD_MS && LOBBY[kind][3]) || LOBBY[kind][2];
    if (steering(state)) {
      if (kind === "globe" && heldMs < HOLD_MS && toKits(state) && !state.tarkov.news) return "/panel/kits";
      if (TARKOV[kind]) return (heldMs >= HOLD_MS && TARKOV[kind][3]) || TARKOV[kind][2];
    }
    if (coaching(state)) {
      if (kind === "match" && state.coach.any) return heldMs >= HOLD_MS ? PRESS.match : "/panel/call";
      if (COACH[kind]) return (heldMs >= HOLD_MS && COACH[kind][3]) || COACH[kind][2];
    }
    return (heldMs >= HOLD_MS && HOLD[kind]) || PRESS[kind] || null;
  }

  /** Whether a key does the same however long it is pressed, so it needn't wait to be let go. */
  const instant = (kind, state) => action(kind, 0, state) === action(kind, HOLD_MS, state);

  globalThis.Keys = { face, shown, action, instant };
})();
