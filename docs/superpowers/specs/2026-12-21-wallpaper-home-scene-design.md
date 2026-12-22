# Wallpaper home scene: agents and home network

Date: 2026-12-21. Status: waiting for approval.

## Intent

The wallpaper globe shows where this PC is talking to in the world. It says nothing about what is
happening at this PC itself. The owner runs several Claude sessions at once and wants to see, from
the desktop, which ones are waiting on them and what is on the home network, in a way that looks
as good as the globe does.

A throwaway prototype (`desktop/proto-home.html`, `desktop/src/proto-home.ts`) was shown and
approved as the direction. This document is for building it properly into the wallpaper. The
prototype is not kept: it reads a snapshot file and is not part of the build.

## What the user sees

World view (the wallpaper as it is today), plus one thing:

- A small badge, bottom left: `3 agents waiting on you · 7 devices at home`. With no sessions
  running it reads `7 devices at home`; with sessions but none waiting, `2 agents working · 7
  devices at home`. It is as quiet as the menu handle at rest.

Clicking the badge dives the camera into this PC and the home scene fades in:

```
 AGENTS ON THIS PC                                              HOME NETWORK
 3 waiting on you · 1 other           ◇   ◆                     7 devices
 ┌────────────────────────┐        ◆    |    ◇                  ┌──────────────────┐
 │ api refactor  waiting  │           \ | /                     │ Router   gateway │
 │ "Want me to push it?"  │         ┌───────┐  this PC          │ DESKTOP  this PC │
 │ docs pass     waiting  │         │       │                   │ living-room-tv   │
 │ build fix     working  │   ▯ ─── ⬡ router ─── ▯   ▯          │ Device .42       │
 └────────────────────────┘                                     └──────────────────┘
                              [ Back to the world ]
```

- The router is a six-sided column at the centre. Each device is a smaller column on a ring round
  it, joined to the router by a line. This PC is the tall one at the front.
- Each Claude session is an eight-sided piece on a slow carousel above this PC. Waiting on you:
  solid white with a thin pulsing ring. Working: outlined, with a spark running up a line out of
  the top of the scene. 
- Left card lists the sessions, waiting ones first, each with its name, its state and (waiting
  only) the last line it said. Right card lists the devices.
- Hovering a row lights its piece and shows its name beside it; hovering a piece lights its row.
- Dragging turns the scene, with the same glide as the globe. It turns slowly on its own.
- "Back to the world" (a button, and a row in the menu while inside) flies back out.
- Cards sit over the scene at the left and right edges and never move the view.

Two new switches under Overlays: "Agents" and "Home network". Turning both off removes the badge.
Turning one off removes its half of the badge, its card and its pieces.

Same look as the rest of the wallpaper: black, white lines, no colour, no drop shadows, text no
smaller than 12px, motion stopped under reduced-motion.

## Goals

- Show at a glance how many sessions are waiting, from the desktop, without opening anything.
- Show what is on the home network using only what this PC already knows.
- Real data only. Nothing simulated, nothing guessed.
- No measurable cost in the world view, and none at all while the desktop is covered.

## Non-goals

- Clicking a session to bring its window forward or answer it.
- Per-device traffic or speed (this PC cannot see other devices' traffic).
- Scanning the network (no ping sweep, no port probe).
- Device types or icons guessed from names or hardware addresses.
- macOS and Linux (the wallpaper is Windows-only today). The commands return empty lists there.
- Agents other than Claude Code sessions on this PC.

## Anti-goals

- Any address, hardware address, session name or session text leaving the machine, being logged,
  or appearing in a fixture or screenshot in this public repo.
- The home scene making the wallpaper busier at rest. The only addition to the world view is the
  badge.
- A keyboard hook. Input stays mouse-only.

## Approaches considered

- A. Orbit: agents as satellites circling this PC's marker on the globe, devices as a ring of
  dots round it. Cheapest, but at globe scale they pile onto the busiest spot on the map and
  cannot carry names.
- B. Home scene with a badge (picked by the owner): the world view gains only a badge; the detail
  lives in its own scene one click away. Keeps the globe minimal and gives the pieces room.
- C. Side rails only: two text cards over the globe. Useful, but nothing to look at, and always
  on screen.

## How it is built

Decided:

- It lives in the wallpaper page (`desktop/wallpaper.html`, `desktop/src/wallpaper.ts`), with the
  scene in a new module `desktop/src/home-scene.ts` and the data in a new backend module
  `desktop/src-tauri/src/home.rs`.
- Two commands. `home_agents` returns `[{ name, project, state: "waiting" | "working", said }]`.
  `home_devices` returns `[{ name, self, router, named }]`. No address of any kind crosses to the
  page; an unnamed device is called `Device .NN` from the last part of its address only.
- Agents come from `~/.claude/sessions/*.json` (fields used: `pid`, `procStart`, `sessionId`,
  `cwd`, `name`, `status`). A session counts only if its process is still running and started at
  `procStart` (a reused process number must not revive a dead session). `status` "busy" is
  working; "idle" is waiting. `said` is the last line of the last assistant text in the tail of
  `~/.claude/projects/*/<sessionId>.jsonl` (read the last 64 KB, not the file), markdown marks
  stripped, cut to 110 characters; empty when it cannot be read.
- Devices come from the operating system's neighbour table for the adapter that holds the default
  route, entries that are reachable or recently seen, broadcast and multicast entries left out.
  The router is the default gateway. Names come from reverse lookup, each with a short time limit,
  kept for the life of the app. This PC is added with its computer name.
- The page asks for agents every 15 s and devices every 60 s, only while the desktop is showing
  (the existing `wallpaper-active` gate). Nothing is asked for or drawn while it is covered.
- The scene's renderer is created the first time the badge is clicked. While inside, the globe and
  its layers are paused; while outside, the scene does not draw. One of the two draws at a time.
- New data updates the scene in place: pieces are added, removed and restyled without resetting
  the camera or the carousel.

- A session whose turn ended more than 12 hours ago (`statusUpdatedAt`) is "idle": drawn dim,
  listed last, and not counted in the badge. So the states are `waiting | working | idle`.
- More than 12 sessions or 24 devices: the first 12 / 24 are drawn (waiting, then working, then
  idle; named devices before unnamed) and the card ends with a `+N more` row. The badge counts all.
- This PC's place on the globe is unknown (the lookup failed): the badge still shows; clicking it
  fades to the scene without the fly-in.
- The session files are not a promised format. Anything missing or of the wrong type means that
  session is skipped; if none can be read there are simply no agents. No error is shown.
- The backend has no Windows bindings crate today (`Cargo.toml` has only the wallpaper plugins),
  so reading the neighbour table adds one (`windows-sys` with the IP Helper feature, or similar).
  Starting `arp` or PowerShell on every refresh is not acceptable. `sysinfo`, already a
  dependency, gives a process's start time for the `procStart` check.
- The commands are registered beside the `wallpaper_*` ones in `lib.rs`; the timers hang off
  `setActive` in `wallpaper.ts`, which already pauses the globe and its layers.
- The prefs key stays `wallpaper.prefs.2`: unknown keys keep their defaults, both new switches
  default on.
- A session with no name is called by the last part of its folder.
- The prototype files are deleted when the real scene lands.

Left to the builder:

- Exact sizes, opacities and timings; start from the prototype's.
- Reverse-lookup time limit and remembering failed lookups.
- Reading the transcript tail: drop a first partial line, skip turns with no text.
- Keeping hover name tags from sitting under the cards.

Open, for the owner:

- The waiting sessions' last line is on the desktop, where a screen share or screenshot shows it.
  Proposed: an Overlays switch "What agents said", on by default.

## Edge cases

- `~/.claude` missing or unreadable: no agents, badge shows devices only.
- No default route (offline): this PC alone, and the badge reads `1 device at home`.
- A session file that is half written or not JSON: skipped this time.
- Session names with emoji or markup: shown as text, never as markup.
- A game is running: the wallpaper already turns its mouse off; the scene needs nothing extra.
- The desktop is covered while inside the scene: drawing stops; it resumes in the scene.

## Checks

- Backend unit tests with made-up fixtures (no real names or addresses): state mapping, dead and
  reused process dropped, tail reading of a long transcript, bad file skipped, device naming
  fallback.
- `pnpm exec tsc --noEmit`, `cargo test`, release build.
- On screen, on the installed build: badge counts match the Claude app's sidebar; dive and return;
  hover links both ways; Overlays switches; graphics use in the world view no higher than before
  (last measured about 11.6% on, 0.5% off) and no higher inside the scene than in the world view.

## Known limit

"Waiting" means the session's turn ended in the last 12 hours. A session left open with nothing
more to do counts as waiting until then. The badge says "waiting on you", not "need you", for
that reason.
