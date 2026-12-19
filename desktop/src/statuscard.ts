// The status card: the one place the app says, in words, which way game traffic goes, what the
// player's own matches say about it, and the one thing to do next. It sits over the globe's top
// left and is always visible, so the answer doesn't depend on which panel is open.
//
// Everything on it comes from what the app already reads: the tunnel's status (relay_status), the
// race over finished matches (match_race), the last match's in-game ping (match_ingest) and the
// live match. `cardModel` turns those into text and is free of the DOM so its wording can be read
// and checked in one place.

import type { RelayStatus } from "./relay";
import type { MatchRace } from "./proof";

export interface CardInput {
  tunnel: RelayStatus | null;
  race: MatchRace | undefined;
  /** In-game median of the last finished match, ms. */
  lastMs: number | null;
  /** In-game ping right now, when a match is being read. */
  liveMs: number | null;
  /** The Relay section's state: Auto mode, an action in flight and what it is, the last error. */
  relay: { auto: boolean; busy: boolean; doing: string; error: string };
}

export type CardAction = "on" | "off" | "join" | "controls";

export interface CardModel {
  /** "direct", "via relay-chi-1": the bold part of the headline. */
  path: string;
  headline: string;
  /** The ping to show at the right, with what it is. */
  ms: number | null;
  msLabel: string;
  /** One sentence of evidence from the player's matches, or what is missing. */
  evidence: string;
  /** A warning or error line, when there is one. */
  alert: string;
  action: { kind: CardAction; label: string; primary: boolean } | null;
}

const round = (v: number): string => String(Math.round(Math.abs(v)));

/** What the matches say, as one sentence. `on` is whether the relay is in use now. */
function evidence(race: MatchRace | undefined, on: boolean): string {
  if (!race) return "No League matches measured yet. Play a few and this fills in.";
  const m = race.pick.matches;
  const need = race.min_matches;
  const { kind, saved_ms } = race.verdict;
  if (kind === "unknown" || saved_ms == null) {
    return m
      ? `Not enough matches to compare yet: ${Math.min(m.direct, need)} of ${need} direct, ${Math.min(m.relay, need)} of ${need} on the relay.`
      : `Not enough matches to compare yet. It takes ${need} on each path.`;
  }
  if (kind === "gain") return on ? `In your matches the relay is ${round(saved_ms)} ms faster. Keep it on.` : `In your matches the relay is ${round(saved_ms)} ms faster.`;
  if (kind === "worse") return on ? `In your matches direct is ${round(saved_ms)} ms faster. The relay isn't helping.` : `In your matches direct is ${round(saved_ms)} ms faster. Direct is the right call.`;
  return `In your matches direct and the relay are within ${race.bar_ms} ms. Either is fine.`;
}

export function cardModel(i: CardInput): CardModel {
  const t = i.tunnel;
  const ms = i.liveMs ?? i.lastMs;
  const msLabel = i.liveMs != null ? "in game now" : "last match";
  const base = { ms, msLabel, alert: i.relay.error };
  if (!t) return { ...base, path: "", headline: "Checking your route", evidence: "", action: null };

  // A match in progress: switching is allowed, and can drop the game.
  const inGame = t.game_state || t.client_phase;
  const caution = inGame ? `League is ${inGame}. Switching now can drop the game.` : "";
  const alert = i.relay.error || caution;

  if (!t.imported) {
    return { ...base, path: "direct", headline: "Your game goes", evidence: "No relay yet. Join one and the app measures whether it is faster for you.", action: { kind: "join", label: "Join a relay", primary: true } };
  }
  if (!t.installed) {
    return { ...base, path: "direct", headline: "Your game goes", evidence: "WireGuard isn't installed, so the relay can't be used.", action: { kind: "controls", label: "Open controls", primary: false } };
  }
  if (i.relay.busy) {
    return { ...base, alert, path: "", headline: i.relay.doing || "Working", evidence: evidence(i.race, t.state === "up"), action: null };
  }
  const on = t.state === "up";
  if (t.state !== "up" && t.state !== "down") {
    const text = t.state === "degraded" ? "Relay partly on" : `Relay ${t.state}`;
    return { ...base, alert, path: "", headline: text, evidence: t.state === "degraded" ? "Some game traffic may not be going through it. Turn it off and on again." : "", action: t.state === "degraded" ? { kind: "off", label: "Turn relay off", primary: false } : null };
  }
  const why = evidence(i.race, on);
  const path = on ? `via ${t.name ?? "relay"}` : "direct";
  if (i.relay.auto) {
    return { ...base, alert, path, headline: "Your game goes", evidence: `${why} Auto is on: the app switches for you, never during a match.`, action: { kind: "controls", label: "Auto settings", primary: false } };
  }
  const gain = i.race?.verdict.kind === "gain";
  return {
    ...base,
    alert,
    path,
    headline: "Your game goes",
    evidence: why,
    // The button is filled only when the matches say pressing it is the better path.
    action: on ? { kind: "off", label: "Go direct", primary: i.race?.verdict.kind === "worse" } : { kind: "on", label: "Use the relay", primary: gain },
  };
}

const esc = (s: string): string => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);

export function mountStatusCard(root: HTMLElement, act: (kind: CardAction) => void): (input: CardInput) => void {
  root.innerHTML = `
    <div class="sc-top"><div class="sc-head" data-s="head"></div><div class="sc-ms" data-s="ms"></div></div>
    <div class="sc-why" data-s="why"></div>
    <div class="sc-alert" data-s="alert" hidden></div>
    <button class="btn sc-act" type="button" data-s="act" hidden></button>`;
  const $ = <T extends HTMLElement>(k: string) => root.querySelector<T>(`[data-s="${k}"]`)!;
  const [head, msEl, why, alert, button] = [$("head"), $("ms"), $("why"), $("alert"), $<HTMLButtonElement>("act")];
  let kind: CardAction | null = null;
  button.addEventListener("click", () => kind && act(kind));
  let last = "";

  return (input) => {
    const m = cardModel(input);
    // The card is polled into; only touch the DOM when what it says changed.
    const key = JSON.stringify(m);
    if (key === last) return;
    last = key;
    head.innerHTML = m.path ? `${esc(m.headline)} <b>${esc(m.path)}</b>` : `<b>${esc(m.headline)}</b>`;
    msEl.innerHTML = m.ms == null ? "" : `${Math.round(m.ms)}<small>ms</small><span>${esc(m.msLabel)}</span>`;
    why.textContent = m.evidence;
    why.hidden = !m.evidence;
    alert.textContent = m.alert;
    alert.hidden = !m.alert;
    kind = m.action?.kind ?? null;
    button.hidden = !m.action;
    if (m.action) {
      button.textContent = m.action.label;
      button.classList.toggle("primary", m.action.primary);
    }
    root.hidden = false;
  };
}
