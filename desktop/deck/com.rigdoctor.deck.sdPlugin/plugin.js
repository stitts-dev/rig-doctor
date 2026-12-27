// Runs inside VSD Craft: asks Rig Doctor for its numbers once a second, draws the keys that are on
// the deck, and sends presses back. Everything stays on this PC.
(function () {
  const PREFIX = "com.rigdoctor.deck.";
  const SIZE = 144;
  const POLL_MS = 1000;
  const CHECK_SHOWN_MS = 10_000;
  const CLIP_SHOWN_MS = 3000;
  const { port, token } = window.RIG_DOCTOR ?? {};

  /** The keys on the deck now, by VSD Craft's id for each. */
  const keys = new Map();
  /** What a press brought back, shown for a moment: see keys.js. */
  const local = {};
  let state = null;
  let socket = null;
  let polling = false;
  let again = false;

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

  /** Everything sits in the upper part: the key's frame hides the lowest quarter from the player. */
  function draw({ icon, text, lines, alert, off, on }) {
    g.fillStyle = alert ? "#fff" : "#000";
    g.fillRect(0, 0, SIZE, SIZE);
    g.textAlign = "center";
    g.textBaseline = "middle";
    const ink = alert ? "#000" : "#fff";
    const quiet = "#7a7a7a";
    // The page on the mini screen is this key's.
    if (on) {
      g.fillStyle = ink;
      g.fillRect(24, 0, SIZE - 48, 5);
    }
    if (lines) {
      const side = alert ? ink : quiet;
      line(lines[0], 17, 21, 600, side);
      line(lines[1], 54, 44, 700, off ? quiet : ink);
      line(lines[2], 92, 21, 600, side);
      return canvas.toDataURL("image/png");
    }
    const art = Icons[icon];
    if (art) {
      g.save();
      g.translate(SIZE / 2 - 32, 8);
      g.scale(64 / 24, 64 / 24);
      g.strokeStyle = g.fillStyle = off ? quiet : ink;
      g.lineWidth = 1.9;
      g.lineCap = g.lineJoin = "round";
      if (art.line) g.stroke(new Path2D(art.line));
      if (art.fill) g.fill(new Path2D(art.fill));
      g.restore();
    }
    line(text, 93, 25, 600, off ? quiet : ink);
    return canvas.toDataURL("image/png");
  }

  function render() {
    for (const [context, key] of keys) {
      const face = Keys.shown(key.kind, state, local);
      const drawn = JSON.stringify(face);
      if (drawn === key.drawn) continue;
      key.drawn = drawn;
      send("setImage", context, { image: draw(face), target: 0 });
    }
  }

  // ---------- asking and pressing ----------

  async function poll() {
    if (!keys.size) return;
    // A key pressed while an answer is on its way may not be in it.
    if (polling) {
      again = true;
      return;
    }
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
    if (again) {
      again = false;
      void poll();
    }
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
    const path = Keys.action(kind, heldMs, state);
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
      keys.set(context, { kind: action.slice(PREFIX.length), down: 0, done: false, drawn: "" });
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
      if (!key) return;
      key.down = Date.now();
      key.done = Keys.instant(key.kind, state);
      if (key.done) void press(context, key.kind, 0);
    },
    keyUp({ context }) {
      const key = keys.get(context);
      if (key && !key.done) void press(context, key.kind, key.down ? Date.now() - key.down : 0);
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
