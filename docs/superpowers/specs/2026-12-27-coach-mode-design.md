# Coach mode design

Approved in conversation 2026-12-27: Voxren's League coaching on the mini screen, as four compact views with League's own icons, steered from the deck. The owner chose "views first": the chat with screenshots followed the same night. Items marked **[call]** are the author's.

## Why

In League the mini screen shows network numbers while the coach's call sits in a window behind the game. The call is what a player wants at a glance.

## Approaches

| | Trade-off |
|---|---|
| **A. Voxren serves a read-only feed, Rig Doctor draws it (picked)** | Covers Arena and never causes a paid coach call. Changes both apps |
| B. Rig Doctor reads what Voxren already serves | Reading the live line can ask the coach, and Arena's advice is only in Voxren's window |
| C. Voxren's own card on the mini screen | No Arena, no deck control |

## What shows

| View | Shows |
|---|---|
| Call | What happened, who it is about, what to do and why. In Arena, the cards on offer or the shop's picks |
| Plan | The lane plan, a row each, with the spells it names |
| Matchup | The player and the lane opponent: level, farm, score, items |

- Call is the page for a League game whenever there is coaching. Before the first call it shows the plan. With none, the network page, as before.
- A crash and a dropped line still come first.
- A new call never replaces an older one the player has stepped back to.
- In Arena the last board stays up through a fight. **[call]**

## Deck, while League is in front and Voxren runs

| Key | Becomes |
|---|---|
| Desktop | View: the next view that has something to show |
| Focus, Grid | Previous, Next: through this game's calls, or the plan's rows |
| Globe | Coach on, Coach off: Voxren's own Live coaching setting |
| Match | The score, white on a call not seen yet. A press brings up Call; a hold opens Rig Doctor |

| Key | Becomes |
|---|---|
| Split | New chat: a picture of every screen, and "What should I do now?" |
| Put back | Last chat, white when an answer is in. A hold opens it in a window, to write back |

## Screenshot chat

| Who answers | Trade-off |
|---|---|
| **Claude Code on this PC (picked by the author, as recommended) [call]** | Uses the owner's sign-in and plan, about 3 s an answer. Doesn't have Voxren's coaching rules |
| Voxren's coach | Has the rules and the history, but takes no pictures today: needs a coach change, a deploy and money a chat |

The pictures stay in memory. Claude Code's record of the chat, which holds them, is deleted when the next chat starts or the app does. A game in exclusive fullscreen can't be read, and the page says so.

## Rules

- The feed (`GET /api/coaching` on Voxren's launcher) reads only what the launcher already holds. It reads no game and asks no coach.
- No player name and no account is in it.
- Voxren's port is read from the file its launcher keeps. Only this PC's own Voxren is covered, not the packaged friend build.
- Champion, spell and item pictures come from Riot's Data Dragon the first time each is shown and are then kept on disk. The request names a champion or an item, nothing about the player.

## Tests

The feed's shape, its silence and its lack of names in Voxren; the watcher, the pages and the pictures' names in Rust; key faces and presses in Node; the pages drawn off screen from Voxren's scripted game; then a real game.
