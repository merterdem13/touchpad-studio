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
  let keepalivePort = null;
  let keepaliveReconnectTimer = null;
  let mutationTimer = null;

  // Smooth scrub session state
  let scrubVideo = null;
  let scrubWasPlaying = false;
  let scrubStartTime = 0;
  let scrubTargetTime = 0;
  let scrubRafId = null;
  let scrubIdleTimer = null;
  let scrubPillEl = null;
  let scrubHideTimer = null;

  function formatTime(sec) {
    const s = Math.max(0, Math.floor(Number.isFinite(sec) ? sec : 0));
    const h = Math.floor(s / 3600);
    const m = Math.floor((s % 3600) / 60);
    const r = s % 60;
    const mm = String(m).padStart(2, "0");
    const rr = String(r).padStart(2, "0");
    return h > 0 ? `${h}:${mm}:${rr}` : `${mm}:${rr}`;
  }

  function ensureScrubPill() {
    const host = document.fullscreenElement || document.body || document.documentElement;
    if (!scrubPillEl) {
      const el = document.createElement("div");
      el.setAttribute("data-touchpad-studio-scrub-pill", "1");
      Object.assign(el.style, {
        position: "fixed",
        left: "50%",
        top: "50%",
        transform: "translate(-50%, -50%)",
        padding: "8px 14px",
        borderRadius: "999px",
        background: "rgba(15, 18, 26, 0.82)",
        color: "#f8fafc",
        fontFamily: '-apple-system, BlinkMacSystemFont, "Segoe UI", Consolas, monospace',
        fontSize: "13px",
        fontWeight: "600",
        letterSpacing: "0.2px",
        border: "1px solid rgba(255, 255, 255, 0.16)",
        boxShadow: "0 8px 24px rgba(0, 0, 0, 0.45)",
        backdropFilter: "blur(8px)",
        pointerEvents: "none",
        userSelect: "none",
        zIndex: "2147483647",
        opacity: "0",
        transition: "opacity 140ms ease",
        whiteSpace: "nowrap",
      });
      scrubPillEl = el;
    }
    if (host && scrubPillEl.parentNode !== host) {
      host.appendChild(scrubPillEl);
    }
    return scrubPillEl;
  }

  function updateScrubPill(video, targetTime, startTime) {
    if (scrubHideTimer !== null) {
      clearTimeout(scrubHideTimer);
      scrubHideTimer = null;
    }
    const pill = ensureScrubPill();
    const rect = video.getBoundingClientRect();
    const cx = rect.left + rect.width * 0.5;
    const cy = rect.bottom - Math.min(84, Math.max(40, rect.height * 0.16));
    pill.style.left = `${Math.round(cx)}px`;
    pill.style.top = `${Math.round(cy)}px`;

    const durText = Number.isFinite(video.duration) ? ` / ${formatTime(video.duration)}` : "";
    const diff = targetTime - startTime;
    const sign = diff >= 0 ? "+" : "-";
    pill.textContent = `${formatTime(targetTime)}${durText}  (${sign}${Math.abs(diff).toFixed(1)}s)`;
    pill.style.opacity = "1";
  }

  function scheduleHideScrubPill() {
    if (scrubHideTimer !== null) {
      clearTimeout(scrubHideTimer);
    }
    scrubHideTimer = setTimeout(() => {
      scrubHideTimer = null;
      if (scrubPillEl) {
        scrubPillEl.style.opacity = "0";
      }
    }, 400);
  }

  function flushScrubTarget() {
    scrubRafId = null;
    if (!scrubVideo) {
      return;
    }
    if (scrubVideo.seeking) {
      return;
    }
    if (Math.abs(scrubVideo.currentTime - scrubTargetTime) > 0.01) {
      scrubVideo.currentTime = scrubTargetTime;
    }
  }

  function onScrubSeeked() {
    if (!scrubVideo) {
      return;
    }
    if (Math.abs(scrubVideo.currentTime - scrubTargetTime) > 0.04) {
      scrubVideo.currentTime = scrubTargetTime;
    }
  }

  function clearScrubIdleTimer() {
    if (scrubIdleTimer !== null) {
      clearTimeout(scrubIdleTimer);
      scrubIdleTimer = null;
    }
  }

  function endScrubSession() {
    clearScrubIdleTimer();
    if (scrubRafId !== null) {
      cancelAnimationFrame(scrubRafId);
      scrubRafId = null;
    }
    if (!scrubVideo) {
      return;
    }
    const video = scrubVideo;
    const wasPlaying = scrubWasPlaying;
    const finalTime = scrubTargetTime;
    scrubVideo = null;
    scrubWasPlaying = false;

    video.removeEventListener("seeked", onScrubSeeked);
    if (Math.abs(video.currentTime - finalTime) > 0.01) {
      video.currentTime = finalTime;
    }
    if (wasPlaying) {
      const p = video.play();
      if (p && typeof p.catch === "function") {
        p.catch(() => {});
      }
    }
    scheduleHideScrubPill();
  }

  function applyScrubDelta(deltaSeconds) {
    if (!scrubVideo || !scrubVideo.isConnected) {
      const video = selectTargetVideo();
      if (!video) {
        return;
      }
      scrubVideo = video;
      scrubWasPlaying = !video.paused && !video.ended;
      scrubStartTime = video.currentTime;
      scrubTargetTime = video.currentTime;
      if (scrubWasPlaying) {
        video.pause();
      }
      video.addEventListener("seeked", onScrubSeeked);
    }

    const maxTime = Number.isFinite(scrubVideo.duration) ? scrubVideo.duration : Infinity;
    scrubTargetTime = Math.max(0, Math.min(maxTime, scrubTargetTime + deltaSeconds));
    updateScrubPill(scrubVideo, scrubTargetTime, scrubStartTime);

    if (scrubRafId === null) {
      scrubRafId = requestAnimationFrame(flushScrubTarget);
    }

    clearScrubIdleTimer();
    scrubIdleTimer = setTimeout(() => {
      endScrubSession();
    }, 300);
  }

  function clearKeepaliveReconnectTimer() {
    if (keepaliveReconnectTimer !== null) {
      clearTimeout(keepaliveReconnectTimer);
      keepaliveReconnectTimer = null;
    }
  }

  function ensureKeepalivePort() {
    if (keepalivePort !== null) {
      return;
    }
    clearKeepaliveReconnectTimer();
    try {
      const port = chrome.runtime.connect({ name: "video-keepalive" });
      keepalivePort = port;
      port.onDisconnect.addListener(() => {
        if (keepalivePort === port) {
          keepalivePort = null;
        }
        if (selectTargetVideo() !== null && keepaliveReconnectTimer === null) {
          keepaliveReconnectTimer = setTimeout(() => {
            keepaliveReconnectTimer = null;
            if (selectTargetVideo() !== null) {
              ensureKeepalivePort();
            }
          }, 1000);
        }
      });
    } catch (_) {
      keepalivePort = null;
    }
  }

  function dropKeepalivePort() {
    clearKeepaliveReconnectTimer();
    if (keepalivePort !== null) {
      const port = keepalivePort;
      keepalivePort = null;
      try {
        port.disconnect();
      } catch (_) {
        // Ignore disconnect errors if extension context reloaded.
      }
    }
  }

  function reportState(force = false) {
    const hasVideo = selectTargetVideo() !== null;
    if (hasVideo) {
      ensureKeepalivePort();
    } else {
      dropKeepalivePort();
    }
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

  function scheduleMutationReport() {
    if (mutationTimer !== null) {
      return;
    }
    mutationTimer = setTimeout(() => {
      mutationTimer = null;
      reportState();
    }, 500);
  }

  chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    if (!msg) {
      return;
    }
    if (msg.type === "queryState") {
      const hasVideo = selectTargetVideo() !== null;
      if (hasVideo) {
        ensureKeepalivePort();
      } else {
        dropKeepalivePort();
      }
      lastReported = hasVideo;
      sendResponse({ hasVideo });
      return;
    }
    if (msg.type === "reportState") {
      reportState(true);
      return;
    }
    if (msg.type === "scrub" && typeof msg.deltaSeconds === "number") {
      applyScrubDelta(msg.deltaSeconds);
      return;
    }
    if (msg.type === "scrubEnd") {
      endScrubSession();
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
  document.addEventListener("emptied", () => reportState(), true);
  document.addEventListener("yt-navigate-finish", () => reportState(true), true);
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) {
      reportState(true);
    }
  });

  if (document.documentElement) {
    const observer = new MutationObserver(() => {
      scheduleMutationReport();
    });
    observer.observe(document.documentElement, {
      childList: true,
      subtree: true,
    });
  }

  reportState(true);
})();
