# Tarkov mode design

Approved in conversation 2026-12-26: raid data on the deck and mini screen, plus the quests and items being looked for, from real data. Items marked **[call]** are the author's, not the owner's.

## Why

The deck's Match and Route keys and the mini screen's in-game numbers only know League. In Tarkov they are blank, and the questions that make a player alt-tab (what do I need here, what am I looking for) are the ones a second screen should answer.

## Where the data comes from

| Data | Source |
|---|---|
| Map, server city, raid start and end, average ping of the last raid | Tarkov's own log files |
| Where the player is, which way they face and how high up | The names of the screenshots the game's own key takes, which hold all three. The pictures are read for the list below |
| The extracts this player has | The game's own list, read by Windows' text recognition from a screenshot the player took with the game's key while it was up |
| Which quests are active, per character (PvP, Season, PvE) | Quest messages in the same logs, replayed from the oldest log kept |
| Which places have been marked | The game's own output log, which names the place and says when the marker is down |
| Quest names, goals and items | `json.tarkov.dev`, the free public data the tarkov.dev site runs on; kept on disk and refreshed once a day, only while Tarkov runs |

## Approaches

| | Trade-off |
|---|---|
| **A. Logs plus public quest data (picked)** | No account or typing; sees progress inside a quest only for places marked |
| B. Sync from TarkovTracker | Has progress, but needs an account, a token and another program keeping it current |
| C. Read the screen or the game's memory | Most complete, and a ban risk. Ruled out |

## What shows

While Tarkov runs:

| Where | Shows |
|---|---|
| Match key | White with "Match found" from the moment a server is found until the raid starts. Map and time left; time in raid as a Scav, whose raid joins one already running. A press holds the quests page |
| Route key | Server city in a raid, the last raid's ping after it. A press holds the raid page, or between raids the history page |
| Desktop key: Map | Opens the map: the raid's, else the one with the most quests. Again: next floor. Hold: next map |
| Split key: Zoom | A close-up of each mark in turn, then the whole map |
| Focus and Grid keys: Previous, Next | Step through quests: on the map, those with goals there; elsewhere, every active one, with its goals and items |
| Globe key: Items | White with "Insurance" or "Sold" when something came in. A press holds the items page and counts as having seen it. A hold clears what came in |
| Put back key: Wiki | Opens the picked quest's wiki page. In a raid it takes a hold, since the browser covers the game |
| Items key, on the items page in a raid: Kits | A press holds the kits page, and another goes back to the items. Previous and Next step through the kits |
| Zoom and Put back keys, between raids with another page than the map up: Kits and Gunsmith | A press holds that page, grey with nothing on it. Previous and Next step through it, and a hold of Gunsmith opens the quest's wiki page. Map gives the two keys back. Tabbed out of the game, a second press of Match the guns to build |
| Mini screen | Raid, map, quests and items pages in a raid. Quests, items, history, network and hardware between raids |

- Quests page: in a raid, the goals that can be done on this map, then goals that count anywhere, each lot with what the raid is worth most to first. Goals known to be done are left out here, on the map and in the plan, and ticked on the quest's own page. Between raids, every active quest with its maps, and the map most of them share.
- Map page, once the player has taken a screenshot in the raid: an arrow where they are, a dotted line through where they were, and the floor they are on. The floor keys count from there, and the next screenshot brings it back. The arrow is hollow while another floor is up.
- Items page: what active quests ask to hand over or place, how many, and whether it must be found in raid.
- Map page: ways out stand out most, each with its name. Goals are small numbered dots. A Scav sees Scav exits. A goal the data gives no place for has a grey number.
- Items show their icons, up to four where several will do.
- When a raid ends, a held Tarkov page is let go and the menu pages take turns. If the next raid is joined within 60 s it was a transit, and the page comes back. **[call]** The logs don't tell the two apart sooner: `UserMatchOver` with status `Transfer` turned out to be an ordinary exit, and the one transit in them left through the same screens.
- Items page: insurance to collect and flea market sales come first, until cleared or, for insurance, until it runs out. The logs don't say when something was collected.
- History page: raids on servers, the share as a Scav, hours in raid, the middle queue time, the six servers with the lowest middle ping over at least three raids, and the last six raids. It covers every character, and only the logs still on disk.
- Kits page: the player's loadouts on the left, the one to take in white and the one being looked at outlined; its gun, ammo, gear, cost and way to play on the right. The one to take has the gun the most active quests ask for on the map, else is meant for the map, else is the first. A goal that also asks for a part or for clothes isn't counted, since the kit as it is wouldn't do. **[call]**
- The kits are `kits.json` in the app's Tarkov folder, read when the app starts and when the game closes. The app comes with none, since what is worth taking changes with the season and the player. Each kit has a `name`, `role`, `how`, `gun` (`id`, `name`, and `picture`, the id of the gun put together), `ammo` and `gear` (`id`, `name`, `count`), and may have a `cost` in roubles and the `maps` it is meant for. Ids are the game's own.
- Gunsmith page: every `buildWeapon` goal of the active quests, then of those that could be taken next, with the numbers and parts it asks for. Never one that is finished. It is kept on disk, so it shows with the game closed, where no key steps through it: the guns to build now, or else all of them, take turns of 30 s. It is let go when a raid begins.
- The app's window has a Tarkov view with the kits, the builds and the mini screen's keys as buttons. Its buttons go through the deck's own actions, limited to those that only change the mini screen (`IN_WINDOW` in `deck.rs`). What is picked in the window doesn't move the mini screen, and the other way round.
- Long lists turn their own pages. The offline and GPU hot pages still come first.

## Rules

- Reads log files, the game's own screenshots from the raid that is on and the list of running programs. Never opens the game for reading, draws over it or sends it input.
- The panel's own once-a-second look at the front window used to ask Windows for more access to that program than it needs. It now asks only for its name and path.
- No quest, profile or name is in any request. The quest data is fetched whole. Icons and maps are fetched one by one when first shown, so the site could infer which items and maps this PC looks at. No IP address, login token, message text or other player's name is kept or passed on.
- A marker counts for the character that was on, and only since its quest last started. One that two active goals could have wanted counts for neither, and goals to do in one raid are never taken as done.
- A quest the public list doesn't know is left out, and the quests page says how many there are.
- The game making a new character (`/client/game/profile/create` answered, in the `backend` log) means the character was reset, so its quests, sales and insurance from before that are dropped. The profile id stays the same. History keeps its raids. Only that call's address is looked for in that log, and nothing in it is kept.
- A finished quest starting again means the same, for when that log is gone. **[call]**
- A quest whose follow-up has started is finished, even when the log missed it. **[call]**

## Limits

- The maps are the tarkov.dev community's, under CC BY-NC-SA 4.0: non-commercial use, with credit, and never in a cheat. They are fetched and not shipped, but Rig Doctor sells a relay subscription, so this needs the authors' permission or other maps before it is released to customers.
- The place is as old as the last screenshot. The player presses the game's key for it. This never does.
- Reserve's upper floors have no drawing here, so a player on one is shown on the ground floor.
- No typing on the deck, so a quest is found by stepping to it.
- Logs say when a quest starts, fails or finishes, not how many items were handed over, so the counts are what the quest asks for in total. Kills, places visited, things picked up or left, and extracts aren't logged either. Only markers are.
- If Tarkov's logs were deleted, quests taken before that are unknown.
- The quest data gives what a build must have, not a finished build that has it. The wiki page shows one.
- The logs don't say which kit was brought into a raid, so the page can't tell which one works best.
- A kit's cost is what the list says, not today's price.
- Hideout items are not included: hideout levels are not in the logs.

## Tests

Parser, raid timeline, resets, follow-ups and lists on made-up log lines; key faces and presses in Node; an ignored test that replays the logs on this PC; then the installed app during a real session.
