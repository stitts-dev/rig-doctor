// A live camera view: takes MPEG-TS chunks (H.264 and AAC) as they arrive and plays them, muted,
// in a <video>, staying near live. mpegts.js turns them into what Media Source Extensions take. The
// chunks come from the app (src-tauri/src/blink.rs), so nothing here fetches anything. The video
// plays from a blob: address, which only a build with `unofficial-home` allows.
//
// Nothing imports this yet. Import it with `await import("./live-video")` once home_extras() says
// "cameras", so the usual build's pages never load the player.

import mpegts from "mpegts.js";

/** More than this waiting to be taken in means nothing is being played: give up. */
const WAITING_MAX = 8 << 20;

export interface LiveVideo {
  push(chunk: ArrayBuffer): void;
  /** Ends it and lets everything go. Safe to call more than once. */
  stop(): void;
}

export function playLive(video: HTMLVideoElement, onError: (why: string) => void = () => {}): LiveVideo {
  let stopped = false;
  let waiting: ArrayBuffer[] = [];
  let held = 0;
  let taken = 0;
  let feed: ((chunk: ArrayBuffer) => void) | null = null;

  /** mpegts.js asks a "loader" for the bytes; this one is handed them by push(). */
  class Pushed extends (mpegts.BaseLoader as unknown as new (name: string) => any) {
    constructor() {
      super("pushed");
    }
    open() {
      this._status = mpegts.LoaderStatus.kBuffering;
      feed = (chunk) => {
        const at = taken;
        taken += chunk.byteLength;
        this.onDataArrival?.(chunk, at, taken);
      };
      for (const chunk of waiting.splice(0)) feed(chunk);
      held = 0;
    }
    abort() {
      this._status = mpegts.LoaderStatus.kComplete;
      feed = null;
    }
    destroy() {
      this.abort();
      super.destroy();
    }
  }

  function stop() {
    if (stopped) return;
    stopped = true;
    feed = null;
    waiting = [];
    player?.destroy();
    video.removeAttribute("src");
    video.load();
  }

  function fail(why: string) {
    if (stopped) return;
    stop();
    onError(why);
  }

  let player: mpegts.Player | null = null;
  if (!mpegts.isSupported()) {
    fail("This window can't play live video.");
  } else {
    player = mpegts.createPlayer(
      { type: "mpegts", isLive: true, url: "pushed:" },
      {
        customLoader: Pushed as unknown as mpegts.CustomLoaderConstructor,
        enableWorker: false,
        enableStashBuffer: false,
        lazyLoad: false,
        liveBufferLatencyChasing: true,
        liveBufferLatencyMaxLatency: 2,
        liveBufferLatencyMinRemain: 0.5,
        autoCleanupSourceBuffer: true,
        autoCleanupMaxBackwardDuration: 20,
        autoCleanupMinBackwardDuration: 10,
      },
    );
    player.on(mpegts.Events.ERROR, () => fail("The live video couldn't be played."));
    video.muted = true;
    video.playsInline = true;
    video.autoplay = true;
    player.attachMediaElement(video);
    player.load();
    void Promise.resolve(player.play()).catch(() => {});
  }

  return {
    push(chunk) {
      if (stopped || !chunk.byteLength) return;
      if (feed) return feed(chunk);
      held += chunk.byteLength;
      if (held > WAITING_MAX) return fail("The live video couldn't be played.");
      waiting.push(chunk);
    },
    stop,
  };
}
