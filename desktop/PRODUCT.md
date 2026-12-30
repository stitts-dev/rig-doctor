# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

Tauri 2 desktop app (Windows primary, macOS second). The UI is a web view, so web rules apply; there is no native design language to follow.

## Users

League of Legends NA players on Windows (macOS second) who suspect their route to Riot's Chicago game server costs them ping. They open the app before or between matches, glance at it mid-session, and want one answer: is my traffic going the fastest way, and is the relay worth paying for. The developer (Jaden) is also a daily user on his own gaming PC.

## Product Purpose

Rig Doctor Globe shows where game traffic actually goes, on a 3D globe, picks direct or relay per path, and proves the choice with measurements. Success is a player who can see in seconds which path their game uses, how many milliseconds each hop adds, and whether the relay measurably beats direct in real matches.

## Positioning

A game-traffic relay that proves its own value. Every match is measured direct vs relay from in-game logs, and any month without a measured gain is refunded. Competitors sell ping reduction without proof; Rig Doctor sells proof first.

## Operating Context

- Used on a gaming PC, often while a League client or match is running. The app must never steal focus or interrupt a game.
- Relay: WireGuard to a Vultr Chicago server that forwards only Riot game-server ranges. Modes: Manual (On/Off) and Auto (decides from match logs, 10 ms bar).
- Updates (Windows): the installed app finds newer published releases by itself and never installs one while a game is running. Started with Windows and left in the background, it updates without asking; with the window open it shows an Update notice with one button. Every update is signature-checked first, and a failed update leaves the running version untouched.
- Views: the globe with route cards, Relay control, Processes, Selected route, Relays, Journey, Routes, Hops, Proof drawer, Peak-hour log drawer.
- Wallpaper first (Windows): the desktop wallpaper is the main experience. It is on from the first start of a new install; an install that was used without it keeps it off. The app runs in the background, with or without the wallpaper: its window opens on the very first start and otherwise stays behind the icon by the clock, where closing it puts it too, until it is asked for (the tray, the wallpaper's menu, a second launch, or `--window` for testing). It opens by itself if the wallpaper has not come up after 30 seconds (at sign-in only its taskbar button does), and when the wallpaper is turned off from its own menu. The icon's menu opens the window, turns the wallpaper and Start with Windows on or off, switches World and Home, and quits. Relay, history, billing and updates are still controlled only there. On macOS the window is the app.
- World and Home: a switch in the bottom left, always in the same place, goes between the globe and the home view. World is what shows first. Home lists the Claude sessions on this PC, the ones waiting first, and the devices on its network, the ones without a name first. The wallpaper is never sent the keyboard, so everything in it works with the mouse, and typing a device's name opens a small window.
- Find devices: looks round the home network once, only when pressed, for at most a minute, and never while a game is running. On a network it has not looked round before it first asks whether that is home, and it refuses one without a router of its own (a VPN). It opens connections to a few ports and listens for announcements. It logs in to nothing and changes nothing. Names given to devices are saved on this PC with the device's hardware address; the page never gets an address, only the last part of one for a device without a name. Nothing about them leaves the PC.
- Layers: the desktop wallpaper (Windows) and the app's window draw the same live layers over the globe and have the same menu (bottom right), sorted into Traffic, Map and Space, with the home view's own switches while that is open. They share one set of switches, so a change in one shows in the other. Turning slowly is each window's own. The app's own views (History, Test relay and the rest) hide the layers while open.
- Performance section: the wallpaper draws at 30 frames a second (60 with Smoother wallpaper), the app's window at up to 60 (the screen's own rate with Match screen refresh rate), and Full resolution can be turned off on scaled displays. A minimized or hidden window draws nothing.
- Mini-screen panel (Windows): when a small extra display (800x480 class, not the primary) is plugged in, a second borderless window fills it. It shows the clock while nothing is being played and network and hardware numbers while a game has focus. Its Home page names the Claude sessions waiting (never what they said) and counts the devices: it has a turn when there is something to say, comes up by itself for 15 seconds when a session starts to wait and while Find devices looks, and never comes up by itself in a game. Lists turned off in the menu are off there too. It never takes focus, has no controls, and shows only measured numbers; a reading that is unavailable is a dash. The app's Mini screen section (shown once such a display is found) has its one setting, Start with Windows: the installed app then opens minimized at sign-in, so the panel is simply there. Off by default.
- Three screens, one job each: the wallpaper is where you act, with the mouse; the mini screen is what you glance at; the deck steers both.
- Key deck (Windows, set up by hand with `desktop/deck/install.mjs`): a VSD Inside M18 has live keys (Claude, Network, Hardware, Screen, Route, Mic, Desktop, Clip, Match, Globe, and Split, Focus, Grid and Put back for windows). It holds pages on the mini screen, pings the current path, mutes microphones, swaps Windows desktops, arranges the windows on the screen in use, and runs NVIDIA Instant Replay while a game is open. It talks to the app over a token-guarded port on this PC that exists only once a deck is set up. The Globe key goes between World and Home on the desktop, and turns the wallpaper off when held. The Claude key opens Claude, and brings Home up on the mini screen when held. No key switches the tunnel.

## Capabilities and Constraints

- Measured from the player's machine: traceroute hops, per-hop latency, in-game ping from League match logs. Relay-to-destination time is estimated from distance until measured in game.
- Map rules: nodes are bordered server boxes, not circles; routes are 3D arcs that bend with the globe; no overlap of lines, nodes or labels (enforced by `qa/overlap-check.cjs`).
- Public repo: no real IP addresses in fixtures or screenshots; use documentation ranges.
- Pricing target $4.99/mo, no-card trial, one-click cancel, auto-refund. Not yet live; the ship rule is a measured 10 ms in-game gain.

## Brand Commitments

- Name "Rig Doctor", app title "Rig Doctor Globe".
- Keep the existing palette: black ground, white ink, greys (secondary grey #7a7a7a). No blue.
- Voice: plain, factual, measured numbers over claims.

## Evidence on Hand

- Replay backend data for the UI (`src/replay-proof.ts`, dev server on port 1420).
- Measured: relay vs direct is a tie on Jaden's own line (about 30 ms both). No testimonials, customer counts or published benchmarks exist; do not invent them.

## Product Principles

1. Proof before promise: every claim on screen traces to a measurement, and estimates are labeled as estimates.
2. One glance answers "which path is my game on, and is it the fast one".
3. Never get in the way of a match: no focus theft, no surprise tunnel drops.
4. The globe is the hero; panels explain it rather than compete with it.
