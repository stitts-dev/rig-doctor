// The screenshot chat's page: what was sent, and what Claude said. Its words are only ever set as text.
export interface Chat {
  busy: boolean;
  /** Empty while the page isn't up. */
  shots: { name: string; url: string }[];
  answer: { do: string; why: string } | null;
  error: string | null;
}

const $ = (id: string): HTMLElement => document.getElementById(id)!;
const make = (tag: string, cls = "", words = ""): HTMLElement => Object.assign(document.createElement(tag), { className: cls, textContent: words });

let drawn = "";
export function renderChat(c: Chat): void {
  const key = JSON.stringify(c);
  if (key === drawn) return;
  drawn = key;
  $("chatShots").replaceChildren(
    ...c.shots.slice(0, 4).map((s) => {
      const box = make("figure");
      const img = document.createElement("img");
      img.alt = "";
      img.src = s.url;
      box.append(img, make("figcaption", "", s.name));
      return box;
    }),
  );
  $("chatState").textContent = c.busy ? "Claude is looking" : "Claude";
  const what = c.busy ? "Looking at your screens" : c.error ? "No answer" : (c.answer?.do ?? "No answer");
  $("chatDo").textContent = what;
  $("chatDo").className = what.length > 60 ? "do long" : "do";
  $("chatWhy").textContent = c.busy ? "" : (c.error ?? c.answer?.why ?? "");
  $("chatMore").textContent = c.answer && !c.error ? "Hold Last chat to write back" : "";
}
