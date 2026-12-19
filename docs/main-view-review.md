# Main view review: what it shows, what to simplify, and the wallpaper idea

Written 2026-12-19 from a read of `desktop/index.html`, `desktop/src/main.ts` and the section
modules. Nothing here is built yet. Items marked [UNVERIFIED] were inferred from code, not seen
running.

## 1. What the main window has today

| Region | Contents |
|---|---|
| Header | Brand, "Game traffic" chip (direct / via relay), last match's in-game ping, connection count, 8 buttons: Home, Fit, Spin, Race, Passport, ISPs, Proof, Peak log |
| Left panel (closed at start) | Filter box, Update, Relay, Billing, Mini screen, Processes, Destinations |
| Globe | This PC, traced hops and arcs, relay boxes, four Riot reference boxes, faint arcs for every live connection, legend |
| Right panel (closed at start, summary card stays) | Selected route, Relays, Journey, Routes, Hops |
| Bottom drawers | Relay proof, Peak-hour log |
| Corner keys | Race (with live match and replay), Passport, ISP gain map |

Counts: 8 header buttons, 16 sections across panels, drawers and keys, about 40 backend commands,
9 polling loops.

## 2. What people can do with it

**Player tasks (the product's promise)**

1. See whether my game is on the relay or direct right now.
2. Turn the relay on or off, or let Auto decide.
3. Join a relay from an invite.
4. See whether the relay is actually faster in my matches (Race).
5. See this month's verdict: gain, or a refund is due.
6. Watch ping during a live match; replay the last match with its worst minute.
7. Subscribe, manage or cancel billing.
8. Update the app; run the mini screen.

**Curiosity tasks**

9. See where this PC's traffic goes on the globe.
10. See which cities and networks my traffic has crossed (Passport).
11. See which ISPs the relay helps (ISPs).

**Diagnostic tasks (useful to the developer and to power users)**

12. Trace any destination and read its hops, journey and route changes.
13. Pin a process so its destinations trace automatically.
14. Add an arbitrary host as a candidate relay and preview its route.
15. Run a direct-versus-relay ping comparison against a target (Proof).
16. Schedule ping samples at the evening peak (Peak log).
17. Import a raw WireGuard config; test the relay link; pick which game is watched.

## 3. What makes it hard to understand

- **The answer to the main question is small and the controls are hidden.** "Is my game on the
  fastest path?" is a chip in the header. The Relay controls, including Join for a first-time
  user, sit inside a panel that starts closed, and Join is inside a collapsed "Setup and testing".
- **Relay state appears in six places**: header chip, Relay label, the "Via X / Direct" line, the
  Relays row, a globe card and the legend.
- **Relays are managed in two lists**, one on each side, and there are four verbs for getting one:
  Add, Join, Import config, Use this relay. Clicking a relay row previews it; it does not connect.
- **Eight header buttons with insider names.** Race, Passport, ISPs, Proof and Peak log don't say
  what they answer. Fit changes meaning by mode.
- **Diagnostics share the stage with player features.** Hops, Journey, Routes, Processes,
  Destinations, the per-host Auto table and "score" are traceroute tooling.
- **Jargon**: p90, p95, jitter, hops, ASN ("AS7922"), handshake, stale, tunnel, "score 12",
  "Entered Riot Direct", "slow for distance", "N backwards", "Path A / Path B", "clean match",
  "Est. = gain check".
- **The promised proof is two clicks away.** The monthly verdict lives in Billing (only when
  billed) and in the Proof drawer's history.
- **The connection count** ("monitoring 79 connections") sits beside the traffic chip, carries a
  tooltip saying it is not the relay state, and answers no player question.
- **Race opens by itself during a match** and replaces the globe.

## 4. Proposal: one answer first, tools second

**Principle.** The window opens on the answer to one question, in plain words, with one action.
Everything diagnostic stays, one level down.

**A. A status card, always visible (replaces the chip and the closed left panel as the entry point)**

```
┌───────────────────────────────────────────────┐
│  Your game goes DIRECT                  40 ms │
│  Relay in your last 10 matches: 9 ms faster   │
│  [ Use the relay ]      Let the app decide ○  │
└───────────────────────────────────────────────┘
```

- States: no relay yet ("Join a relay" with the invite box right there), relay off, relay on,
  Auto watching, in a match (controls warn), not enough matches to judge.
- One sentence carries the evidence: how many matches, how many ms, or "not enough matches yet".
- This is the single place relay state is shown in words. The globe keeps showing it as a line.

**B. Header: three plain buttons and a Tools menu**

| Today | Proposed | Where |
|---|---|---|
| Race | Direct vs relay | Header |
| Proof (history and monthly verdict) | This month | Header |
| Passport | History | Header |
| ISPs | Who it helps | Tools |
| Proof (run a comparison) | Test the relay now | Tools |
| Peak log | Evening log | Tools |
| Home, Fit, Spin | Small icons on the globe itself | Globe corner |

**C. One relay list.** Keep the left Relay section as the only place to join, pick and switch
relays. The right-hand Relays list becomes "Compare a candidate" inside Tools.

**D. "Details" for the traceroute tooling.** Processes, Destinations, Hops, Journey and Routes move
behind one Details toggle on the right. Closed by default, remembered.

**E. Plain words.** p90/p95 → "worst 1 in 10" / "worst 1 in 20"; jitter → "steadiness"; hops →
"stops"; handshake/stale → "relay not answering"; "score" → dropped from the default view;
"Path A/B" → named by the network they cross.

**F. Race stops taking over.** During a match, the status card shows live ping and a "Watch this
match" link. The globe changes only if the user asks.

**G. Other games.** The relay is League-only, so for any other game the card says so plainly:
"Call of Duty goes direct. The relay only carries League." plus line health (ping, loss), which
the mini screen already measures.

### Suggested order

1. **Words and defaults** (small, low risk): rename buttons, drop the connection count from the
   header, open the Relay section by default on first run, move Join out of "Setup and testing".
2. **Status card**: new component fed by existing commands (`relay_status`, `match_race`,
   `match_ingest`). Remove the duplicate state lines.
3. **Tools menu and Details toggle**: regroup, no feature removed.
4. **Race behaviour and other-games message.**

Each step is shippable by itself and none removes a capability.

## 5. Interactive wallpaper instead of a window

**Is it possible?** Yes on Windows, with caveats. It is how Lively Wallpaper and Wallpaper Engine
work: the app's window is placed inside the desktop's own window, above the wallpaper image and
below the icons.

**What the research found**

- The classic method sends an undocumented message (`0x052C`) to the desktop's `Progman` window,
  then parents the app's window to the `WorkerW` window that appears behind the icons.
- **Windows 11 24H2 and later changed this** (build 26100 and up; this PC runs 26300). The icons
  now stay inside `Progman`, and a wallpaper window must be a *layered child* of `Progman`, placed
  just below the icon view. Apps using only the old method show nothing. Lively documents both
  layouts.
- **A wallpaper never receives the mouse.** The icon layer sits above it. Interactive wallpapers
  listen to raw mouse input system-wide, check that the desktop (not another app) is in front, and
  inject the events into their page. Posting ordinary mouse messages to a Chromium-based view is
  reported not to work reliably; projects inject through the browser engine's own input API.
- Explorer rebuilds these windows when it restarts, so the wallpaper has to re-attach itself.

Sources: Lively's `WinDesktopCore.cs` and its issue #2074 (24H2 layout), a 2026 dev.to write-up on
the 24H2 change, and the `folia-major` wallpaper helper's notes on mouse forwarding.

**Three ways to do it**

| Option | What it is | Effort | Main risk |
|---|---|---|---|
| A. Built-in wallpaper mode | A "Show on desktop" setting: the globe window re-parents itself under the icons. View-only first; mouse later. | Medium for view-only, high for interaction | Undocumented Windows behaviour that changed once already; WebView2 input injection is unproven here [UNVERIFIED] |
| B. Ship a Lively / Wallpaper Engine wallpaper | The globe as a web wallpaper; those apps handle embedding and mouse. Rig Doctor serves its numbers to it over a local port. | Medium | Users must install a second app; a local data port is new attack surface |
| C. Keep the window, add a desktop widget | A small always-visible card (like the mini-screen panel, but on the main display's corner) | Low | Not a wallpaper |

**Costs that apply to any wallpaper**

- The 3D globe would render all day. It must pause whenever a fullscreen app or game is in front,
  or it takes GPU time from the game, which breaks the product rule of never getting in the way
  of a match. The mini-screen panel's focus detection can drive that pause.
- Controls (relay on/off, join, billing) still need a normal window. A wallpaper suits the
  glanceable parts: the route, the current path, live ping.
- macOS has no equivalent that takes input. This would be Windows only.

**Recommendation.** Do a one-day spike of option A, view-only: put the existing globe behind the
icons on this PC (the new 26100+ layout), confirm it survives an Explorer restart, and measure GPU
use idle and with a game in front. If that holds, add click-through interaction as a second step.
If it doesn't, option C gives most of the "always there" value for little work.

## 6. Decisions needed

1. Section 4: go with the status-card direction, and start with step 1?
2. Which header names read best to you (table in 4B)?
3. Wallpaper: run the view-only spike, or settle for the corner widget?
