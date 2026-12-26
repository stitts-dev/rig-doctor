# Tarkov mode design

Approved in conversation 2026-12-26: raid data on the deck and mini screen, plus the quests and items being looked for, from real data. Items marked **[call]** are the author's, not the owner's.

## Why

The deck's Match and Route keys and the mini screen's in-game numbers only know League. In Tarkov they are blank, and the questions that make a player alt-tab (what do I need here, what am I looking for) are the ones a second screen should answer.

## Where the data comes from

| Data | Source |
|---|---|
| Map, server city, raid start and end, average ping of the last raid | Tarkov's own log files |
| Which quests are active, per character (PvP, Season, PvE) | Quest messages in the same logs, replayed from the oldest log kept |
| Quest names, goals and items | `json.tarkov.dev`, the free public data the tarkov.dev site runs on; kept on disk and refreshed once a day, only while Tarkov runs |

## Approaches

| | Trade-off |
|---|---|
| **A. Logs plus public quest data (picked)** | No account or typing; can't see progress inside a quest |
| B. Sync from TarkovTracker | Has progress, but needs an account, a token and another program keeping it current |
| C. Read the screen or the game's memory | Most complete, and a ban risk. Ruled out |

## What shows

While Tarkov runs:

| Where | Shows |
|---|---|
| Match key | Map and time left; time in raid as a Scav, whose raid joins one already running. A press holds the quests page |
| Route key | Server city in a raid, the last raid's average ping after it. A press holds the raid page |
| Desktop key: Map | Opens the map: the raid's, else the one with the most quests. Again: next floor. Hold: next map |
| Split key: Zoom | A close-up of each mark in turn, then the whole map |
| Focus and Grid keys: Previous, Next | Step through quests: on the map, those with goals there; elsewhere, every active one, with its goals and items |
| Globe key: Items | Holds the items page |
| Put back key: Wiki | Opens the picked quest's wiki page. In a raid it takes a hold, since the browser covers the game |
| Mini screen | Raid, map, quests and items pages in a raid. Quests, items, network and hardware between raids |

- Quests page: in a raid, the goals that can be done on this map, then goals that count anywhere. Between raids, every active quest with its maps, and the map most of them share.
- Items page: what active quests ask to hand over or place, how many, and whether it must be found in raid.
- Map page: ways out stand out most, each with its name. Goals are small numbered dots. A Scav sees Scav exits. A goal the data gives no place for has a grey number.
- Items show their icons, up to four where several will do.
- When a raid ends, a held Tarkov page is let go and the menu pages take turns.
- Long lists turn their own pages. The offline and GPU hot pages still come first.

## Rules

- Reads log files and the list of running programs. Never opens the game for reading, draws over it or sends it input.
- The panel's own once-a-second look at the front window used to ask Windows for more access to that program than it needs. It now asks only for its name and path.
- No quest, profile or name is in any request. The quest data is fetched whole. Icons and maps are fetched one by one when first shown, so the site could infer which items and maps this PC looks at. No IP address, profile id or message text is kept or passed on.
- A quest the public list doesn't know is left out.
- A finished quest starting again means the character was reset, so everything before it for that character is dropped. **[call]**
- A quest whose follow-up has started is finished, even when the log missed it. **[call]**

## Limits

- The maps are the tarkov.dev community's, under CC BY-NC-SA 4.0: non-commercial use, with credit, and never in a cheat. They are fetched and not shipped, but Rig Doctor sells a relay subscription, so this needs the authors' permission or other maps before it is released to customers.
- No typing on the deck, so a quest is found by stepping to it.
- Logs say when a quest starts, fails or finishes, not how many items were handed over, so the counts are what the quest asks for in total.
- If Tarkov's logs were deleted, quests taken before that are unknown.
- Hideout items are not included: hideout levels are not in the logs.

## Tests

Parser, raid timeline, resets, follow-ups and lists on made-up log lines; key faces and presses in Node; an ignored test that replays the logs on this PC; then the installed app during a real session.
