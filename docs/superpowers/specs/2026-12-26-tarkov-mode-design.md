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
| Mini screen | Raid, map, quests and items pages in a raid. Quests, items, history, network and hardware between raids |

- Quests page: in a raid, the goals that can be done on this map, then goals that count anywhere, each lot with what the raid is worth most to first. Goals known to be done are left out here, on the map and in the plan, and ticked on the quest's own page. Between raids, every active quest with its maps, and the map most of them share.
- Map page, once the player has taken a screenshot in the raid: an arrow where they are, a dotted line through where they were, and the floor they are on. The floor keys count from there, and the next screenshot brings it back. The arrow is hollow while another floor is up.
- Items page: what active quests ask to hand over or place, how many, and whether it must be found in raid.
- Map page: ways out stand out most, each with its name. Goals are small numbered dots. A Scav sees Scav exits. A goal the data gives no place for has a grey number.
- Items show their icons, up to four where several will do.
- When a raid ends, a held Tarkov page is let go and the menu pages take turns. If the next raid is joined within 60 s it was a transit, and the page comes back. **[call]** The logs don't tell the two apart sooner: `UserMatchOver` with status `Transfer` turned out to be an ordinary exit, and the one transit in them left through the same screens.
- Items page: insurance to collect and flea market sales come first, until cleared or, for insurance, until it runs out. The logs don't say when something was collected.
- History page: raids on servers, the share as a Scav, hours in raid, the middle queue time, the six servers with the lowest middle ping over at least three raids, and the last six raids. It covers every character, and only the logs still on disk.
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
- Hideout items are not included: hideout levels are not in the logs.

## Tests

Parser, raid timeline, resets, follow-ups and lists on made-up log lines; key faces and presses in Node; an ignored test that replays the logs on this PC; then the installed app during a real session.
