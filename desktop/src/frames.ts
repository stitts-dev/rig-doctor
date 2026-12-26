// One frame rate for a whole page. Import this before anything that draws: every animation then asks
// for its frames here, so one cap covers them all (the globe, its layers, the home scene).
let frameMs = 0;

/** Frames a second from now on, at most. 0: as many as the screen shows. */
export function capFrames(fps: number): void {
  frameMs = fps ? 1000 / fps : 0;
}

const next = window.requestAnimationFrame.bind(window);
let last = 0;
let id = 0;
let queued = new Map<number, FrameRequestCallback>();
let waiting = false;
const run = (t: number): void => {
  // A frame comes due a little early or late: allow 4 ms, so a 60 Hz screen never skips one.
  if (t - last < frameMs - 4) {
    next(run);
    return;
  }
  waiting = false;
  last = t;
  const due = queued;
  queued = new Map();
  for (const cb of due.values()) cb(t);
};
window.requestAnimationFrame = (cb: FrameRequestCallback): number => {
  if (!waiting) (waiting = true), next(run);
  queued.set(++id, cb);
  return id;
};
window.cancelAnimationFrame = (n: number): void => void queued.delete(n);
