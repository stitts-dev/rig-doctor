// Runs inside VSD Craft: asks Rig Doctor for its numbers once a second, draws the keys that are on
// the deck, and sends presses back. Everything stays on this PC.
(function () {
  const PREFIX = "com.rigdoctor.deck.";
  const SIZE = 144;
  const POLL_MS = 1000;
  const CHECK_SHOWN_MS = 10_000;
  const MARK_SHOWN_MS = 5000;
  const CLIP_SHOWN_MS = 3000;
  const { port, token } = window.RIG_DOCTOR ?? {};

  /** The keys on the deck now, by VSD Craft's id for each. */
  const keys = new Map();
  /** What a press brought back, shown for a moment: see keys.js. */
  const local = {};
  let state = null;
  let socket = null;
  let polling = false;

  async function ask(path, method, timeout) {
    const stop = new AbortController();
    const timer = setTimeout(() => stop.abort(), timeout);
    try {
      const r = await fetch(`http://127.0.0.1:${port}${path}`, { method, headers: { "X-Rig-Doctor-Token": token }, signal: stop.signal });
      const body = await r.json();
      if (!r.ok) throw new Error(body.error);
      return body;
    } finally {
      clearTimeout(timer);
    }
  }

  const send = (event, context, payload) => socket?.readyState === 1 && socket.send(JSON.stringify({ event, context, payload }));

  // ---------- drawing ----------

  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = SIZE;
  const g = canvas.getContext("2d");

  function line(text, y, size, weight, colour) {
    g.fillStyle = colour;
    do {
      g.font = `${weight} ${size}px "Segoe UI", sans-serif`;
    } while (g.measureText(text).width > SIZE - 16 && --size > 12);
    g.fillText(text, SIZE / 2, y);
  }

  function draw({ label, value, sub, invert }) {
    g.fillStyle = invert ? "#fff" : "#000";
    g.fillRect(0, 0, SIZE, SIZE);
    g.textAlign = "center";
    g.textBaseline = "middle";
    const ink = invert ? "#000" : "#fff";
    const quiet = invert ? "#000" : "#7a7a7a";
    // The key's frame hides the lowest quarter of its screen from where the player sits.
    line(label, 17, 21, 600, quiet);
    line(value, 57, 50, 700, ink);
    line(sub, 95, 20, 600, quiet);
    return canvas.toDataURL("image/png");
  }

  function render() {
    for (const [context, key] of keys) {
      const face = Keys.face(key.kind, state, local);
      const drawn = JSON.stringify(face);
      if (drawn === key.drawn) continue;
      key.drawn = drawn;
      send("setImage", context, { image: draw(face), target: 0 });
    }
  }

  // ---------- asking and pressing ----------

  async function poll() {
    if (polling || !keys.size) return;
    polling = true;
    try {
      const answer = await ask("/state", "GET", 2000);
      state = keys.size ? answer : null;
      // Sessions already waiting when the deck starts are not news.
      local.seen ??= answer.claude.since ?? 0;
    } catch {
      state = null;
    }
    polling = false;
    render();
  }

  function showFor(name, value, ms) {
    local[name] = value;
    render();
    setTimeout(() => {
      if (local[name] !== value) return;
      delete local[name];
      render();
    }, ms);
  }

  async function press(context, kind, heldMs) {
    const path = Keys.action(kind, heldMs);
    if (!path || (path === "/check" && local.check === "busy")) return;
    if (path === "/check") {
      local.check = "busy";
      render();
    }
    if (kind === "claude" && state?.claude.since) {
      local.seen = Math.max(local.seen ?? 0, state.claude.since);
      render();
    }
    try {
      const r = await ask(path, "POST", path === "/check" ? 60_000 : path === "/work" ? 15_000 : 5000);
      if (path === "/check") showFor("check", { path: r.path, ms: r.ms }, CHECK_SHOWN_MS);
      if (path === "/mark") showFor("marked", { at: r.at, clip: r.clip }, MARK_SHOWN_MS);
      if (path === "/clip" && r.saved) showFor("clipped", Date.now(), CLIP_SHOWN_MS);
      void poll();
    } catch {
      if (path === "/check") delete local.check;
      render();
      send("showAlert", context);
    }
  }

  const events = {
    willAppear({ context, action }) {
      keys.set(context, { kind: action.slice(PREFIX.length), down: 0, drawn: "" });
      render();
      void poll();
    },
    willDisappear({ context }) {
      keys.delete(context);
      // Nothing is asked while no key shows, so what is known now would be old by the next time.
      if (!keys.size) state = null;
    },
    keyDown({ context }) {
      const key = keys.get(context);
      if (key) key.down = Date.now();
    },
    keyUp({ context }) {
      const key = keys.get(context);
      if (key) void press(context, key.kind, key.down ? Date.now() - key.down : 0);
    },
  };

  /** VSD Craft calls this once the page has loaded. */
  function connect(socketPort, uuid, registerEvent) {
    socket = new WebSocket(`ws://127.0.0.1:${socketPort}`);
    socket.onopen = () => socket.send(JSON.stringify({ event: registerEvent, uuid }));
    socket.onmessage = ({ data }) => {
      const message = JSON.parse(data);
      events[message.event]?.(message);
    };
  }
  window.connectElgatoStreamDeckSocket = connect;
  window.connectSDSocket = connect;

  // This page is never on screen, and a hidden page's own timers are slowed to one a minute. A
  // worker's are not.
  const beat = new Worker(URL.createObjectURL(new Blob([`setInterval(() => postMessage(0), ${POLL_MS})`])));
  beat.onmessage = () => void poll();
})();
