(() => {
  function selectTargetVideo() {
    const videos = Array.from(document.querySelectorAll("video"));
    if (videos.length === 0) {
      return null;
    }
    const visible = videos.filter((v) => {
      const rect = v.getBoundingClientRect();
      return rect.width >= 100 && rect.height >= 60 && v.readyState >= 1;
    });
    const candidates = visible.length > 0 ? visible : videos;
    const playing = candidates.find((v) => !v.paused && !v.ended);
    if (playing) {
      return playing;
    }
    return candidates.reduce((best, cur) => {
      const br = best.getBoundingClientRect();
      const cr = cur.getBoundingClientRect();
      return cr.width * cr.height > br.width * br.height ? cur : best;
    });
  }

  let lastReported = null;

  function reportState(force = false) {
    const hasVideo = selectTargetVideo() !== null;
    if (!force && hasVideo === lastReported) {
      return;
    }
    lastReported = hasVideo;
    try {
      chrome.runtime.sendMessage({ type: "state", hasVideo }, () => {
        void chrome.runtime.lastError;
      });
    } catch (_) {
      // Extension context may be invalidated after reload.
    }
  }

  chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    if (!msg) {
      return;
    }
    if (msg.type === "queryState") {
      const hasVideo = selectTargetVideo() !== null;
      lastReported = hasVideo;
      sendResponse({ hasVideo });
      return;
    }
    if (msg.type === "seek" && typeof msg.deltaSeconds === "number") {
      const video = selectTargetVideo();
      if (!video) {
        return;
      }
      const maxTime = Number.isFinite(video.duration) ? video.duration : Infinity;
      const nextTime = Math.max(0, Math.min(maxTime, video.currentTime + msg.deltaSeconds));
      video.currentTime = nextTime;
    }
  });

  document.addEventListener("loadedmetadata", () => reportState(), true);
  document.addEventListener("play", () => reportState(), true);
  document.addEventListener("pause", () => reportState(), true);
  document.addEventListener("ended", () => reportState(), true);
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) {
      reportState(true);
    }
  });

  reportState(true);
})();
