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
- Layers: the desktop wallpaper (Windows) and the app's window draw the same live layers over the globe and have the same menu (bottom right) and home badge (bottom left). They share one set of switches, so a change in one shows in the other. Turning slowly is each window's own. The app's own views (History, Test relay and the rest) hide the layers while open.
- Performance section: the wallpaper draws at 30 frames a second (60 with Smoother wallpaper), the app's window at up to 60 (the screen's own rate with Match screen refresh rate), and Full resolution can be turned off on scaled displays. A minimized or hidden window draws nothing.
- Mini-screen panel (Windows): when a small extra display (800x480 class, not the primary) is plugged in, a second borderless window fills it. One page stays up for each situation, and changes only with it: the clock on the desktop, network numbers while a game has focus, the map in a Tarkov raid, the quests between raids. Out of a game's window it goes back to the clock, with a running raid's time left, and after five minutes with nobody at the PC to a dim clock alone. A page asked for with the deck is kept for the place it was asked for in, the game or out of it. It never takes focus, has no controls, and shows only measured numbers; a reading that is unavailable is a dash. The app's Mini screen section (shown once such a display is found) has its one setting, Start with Windows: the installed app then opens minimized at sign-in, so the panel is simply there. Off by default. If the app closes without being asked to, on any setting, it starts again in the background within seconds; one that keeps closing starts at most every five minutes. Quit and closing the window still end it.
- Power page (Windows): the mini screen draws what the GPU and the CPU drew over the last half hour, with the average and the peak. Each figure is the part's own report (`nvidia-smi` and the processor's energy counter), so it is not what the whole PC draws at the wall.
- Chart page (Windows, with a key deck): holding the Power key has Claude pick one chart from what this PC has recorded: Tarkov raids (map, server city, side, time, length, ping, queue), League matches (time, ping, path), power by the minute and game crashes. It runs the player's own Claude Code, signed in as them, with no tools, and only when asked. Those tables are sent to Claude; no address, account, player name or relay name is. Claude answers with a choice (table, grouping, average) and a sentence, and the app works out every number itself.
- Game crashes (Windows): when a game crashes or freezes, the mini screen shows why for three minutes: out of memory (with the programs that held the most), a graphics driver reset, a freeze, or the file it crashed in. It is read from Windows' own event logs. The deck's Hardware key turns white for a crash and when less than a tenth of RAM and page file is left.
- Key deck (Windows, set up by hand with `desktop/deck/install.mjs`): a VSD Inside M18 has live keys (Power, Hardware, Back, Screen, Route, Overlay, Desktop, Clip, Match, Globe, and Split, Focus, Grid and Put back for windows). It holds pages on the mini screen, pings the current path, shows NVIDIA's statistics over the game, swaps Windows desktops, arranges the windows on the screen in use, and runs NVIDIA Instant Replay while a game is open. It talks to the app over a token-guarded port on this PC that exists only once a deck is set up. The key whose page is on the mini screen is marked, and with nobody there the keys go grey with it. No key switches the tunnel.
- Tarkov mode (Windows): while Escape from Tarkov runs, the mini screen shows the raid (map, time left, server city), a map with the quest goals and ways out marked, the goals for that map, and the items active quests ask for with their icons, and between raids the raid to play next: the map where one raid moves the active quests the most (what a quest leads to weighs more than its experience, and a long kill count little), its goals, what to bring and keep, and the two raids after it. A goal to mark a place counts as done once the logs show the marker going down, and then leaves the plan, the lists and the map; the picked quest's page shows it ticked. That is the only kind of goal the logs show progress for, and they never say the player's level or keys. In a raid the goals are in order of what that raid is worth to the quests, those of the map before those for any map. The deck's Match and Route keys show the raid and its server, and the keys for windows, desktops and the wallpaper become Map, Zoom, Previous, Next, Items and Extracts or Quests while it is in front, which steer those pages. Every key names what a press does: on the map, Extracts or Quests is the one it switches to and Map becomes Next floor. A hold of Extracts or Quests opens the picked quest's wiki page in the browser. A raid begins with the extracts, and picking a quest switches to the quests. Match turns white when a match is found and Items when insurance comes back or something sells on the flea market. A history page sums up the raids in the logs, with the usual ping to each server. Raids and quests are read from the log files the game writes, never from the game itself. What a quest asks for comes from json.tarkov.dev, fetched whole once a day while the game runs, so nothing about the player is sent. Item icons and maps come from assets.tarkov.dev and maps.tarkov.dev the first time each is shown, and are then kept on disk. On the map, a raid shows the ways out this player has: the game lists them on screen as the raid begins and on a double press of O, and when the player takes a screenshot with the game's own key while the list is up, Windows' own text recognition reads it from that picture on this PC. The picture is left as it is, and the app takes none of its own. Each such screenshot reads the list again, one that caught only part of it takes no exit away, and an exit the game says is hostile is shown closed. Under each exit is what it asks for, as far as known: a car's fee from the public data, the season's rules from a table in the app, and near an exit the game's own words for what is lacking. A name on the map that would cover another is left out. Until it is read the map shows every way out that side could have, with the Scav exits the logs say a PMC was given. Outside a raid it shows both sides' and the transits. The maps are licensed for non-commercial use only (CC BY-NC-SA 4.0). For every other goal the logs don't say how much is done, so counts are totals. Active quests the public data doesn't have yet are counted on the quests page.
- Kits and builds in Tarkov mode: a kits page lists the player's loadouts with the one to take in white, and shows what is in one: the gun and its picture, ammo, gear, rough cost and how to play it. The one to take is the one whose gun the most active quests ask for on the map, else the one meant for the map, else the first in the list. The map is the raid's, or between raids the raid to play next, whose page names the kit too. The list is `kits.json` in the app's Tarkov folder; the app comes with none. A Gunsmith page shows each gun a quest wants built: the numbers to reach and the parts it must have. It stays available with the game closed, where the guns take turns, and leaves when a raid begins. On the deck, between raids and with another page than the map up, Zoom and Extracts become Kits and Gunsmith; Map gives them back. In a raid a second press of Items brings up the kits, and tabbed out of the game a second press of Match the builds. Previous and Next step through either. The public data has no finished build, so the page has none; holding Extracts or Quests there opens the quest's wiki page.
- Tarkov view (Windows): the app's window has the same kits and builds behind its Tarkov button, with the game running or not, and Load kits file to pick the player's list (the one it replaces is kept beside it). Beside them, one button for each of the mini screen's pages and for stepping, zooming and switching the map does what the deck's keys do, so a deck isn't needed. Buttons that need the game are grey without it.
- Coach mode (Windows, with Voxren's companion running on the same PC): in a League game the mini screen shows the coach's call, or the lane plan before the first one, in place of the network numbers. In Arena it shows the cards on offer or what to weigh up in the shop. The deck's window and wallpaper keys become View (call, plan, matchup), Previous, Next and Stop or Start coach while League is in front, and Match turns white on a call not seen yet. It reads a local, read-only feed from Voxren, which costs no coach answer and has no player's name in it. Champion, spell and item pictures come from Riot's Data Dragon the first time each is shown, and are then kept on disk.
- Screenshot chat (Windows, with coach mode): the deck's New chat key takes a picture of every screen and asks Claude what to do now, with the match and the coach's last call beside it. A two-line answer shows on the mini screen. It runs the player's own Claude Code, signed in as them, with no tools, and only on a press. Anything open on any screen is in those pictures and is sent to Claude. The app never writes them to disk. Claude Code keeps the chat's record so it can be gone on with (a hold of Last chat opens it in a window), and that record is deleted when the next chat starts or the app does.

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
