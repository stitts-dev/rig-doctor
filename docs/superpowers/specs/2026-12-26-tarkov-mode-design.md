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
| Split, Focus, Grid, Put back, Desktop | Grey, and a press does nothing |
| Mini screen | Raid, quests and items pages in a raid. Quests, items, network and hardware between raids |

- Quests page: in a raid, the goals that can be done on this map, then goals that count anywhere. Between raids, every active quest with its maps, and the map most of them share.
- Items page: what active quests ask to hand over or place, how many, and whether it must be found in raid.
- Long lists turn their own pages. The offline and GPU hot pages still come first.

## Rules

- Reads log files and the list of running programs. Never opens the game for reading, draws over it or sends it input.
- The panel's own once-a-second look at the front window used to ask Windows for more access to that program than it needs. It now asks only for its name and path.
- Nothing about the player leaves the PC: the public data is fetched whole, with no quest, profile or name in the request. No IP address, profile id or message text is kept or passed on.
- A quest the public list doesn't know is left out.
- A finished quest starting again means the character was reset, so everything before it for that character is dropped. **[call]**
- A quest whose follow-up has started is finished, even when the log missed it. **[call]**

## Limits

- Logs say when a quest starts, fails or finishes, not how many items were handed over, so the counts are what the quest asks for in total.
- If Tarkov's logs were deleted, quests taken before that are unknown.
- Hideout items are not included: hideout levels are not in the logs.

## Tests

Parser, raid timeline, resets, follow-ups and lists on made-up log lines; key faces and presses in Node; an ignored test that replays the logs on this PC; then the installed app during a real session.
