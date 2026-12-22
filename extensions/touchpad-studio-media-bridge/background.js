const BRIDGE_URL = "ws://127.0.0.1:17845";
const MIN_BACKOFF_MS = 2000;
const MAX_BACKOFF_MS = 15000;
const KEEPALIVE_PING_MS = 20000;

let ws = null;
let backoffMs = MIN_BACKOFF_MS;
let reconnectTimer = null;
let keepaliveTimer = null;
let activeTabId = null;

// tabId -> Set<frameId>
const videoFramesByTab = new Map();
// "${tabId}:${frameId}" -> chrome.runtime.Port
const keepalivePorts = new Map();

function portKey(tabId, frameId) {
  return `${tabId}:${frameId}`;
}

function hasVideoInTab(tabId) {
  if (typeof tabId !== "number") {
    return false;
  }
  const frames = videoFramesByTab.get(tabId);
  return Boolean(frames && frames.size > 0);
}

function videoFrameCountInTab(tabId) {
  if (typeof tabId !== "number") {
    return 0;
  }
  const frames = videoFramesByTab.get(tabId);
  return frames ? frames.size : 0;
}

function anyVideoTracked() {
  for (const frames of videoFramesByTab.values()) {
    if (frames.size > 0) {
      return true;
    }
  }
  return false;
}

function setFrameVideoState(tabId, frameId, hasVideo) {
  if (typeof tabId !== "number") {
    return;
  }
  const fid = typeof frameId === "number" ? frameId : 0;
  let frames = videoFramesByTab.get(tabId);
  if (hasVideo) {
    if (!frames) {
      frames = new Set();
      videoFramesByTab.set(tabId, frames);
    }
    frames.add(fid);
  } else if (frames) {
    frames.delete(fid);
    if (frames.size === 0) {
      videoFramesByTab.delete(tabId);
    }
  }
}

function isDaemonConnected() {
  return Boolean(ws && ws.readyState === WebSocket.OPEN);
}

function buildStatus() {
  return {
    daemonConnected: isDaemonConnected(),
    hasVideo: hasVideoInTab(activeTabId),
    videoFrameCount: videoFrameCountInTab(activeTabId),
    bridgeUrl: BRIDGE_URL,
  };
}

function syncDaemonState() {
  if (!isDaemonConnected()) {
    return;
  }
  try {
    ws.send(JSON.stringify({ type: "state", hasVideo: hasVideoInTab(activeTabId) }));
  } catch (_) {
    // Ignore transient send failures.
  }
}

function stopKeepaliveTimer() {
  if (keepaliveTimer !== null) {
    clearInterval(keepaliveTimer);
    keepaliveTimer = null;
  }
}

function updateKeepaliveTimer() {
  const shouldKeepAlive = isDaemonConnected() && hasVideoInTab(activeTabId);
  if (!shouldKeepAlive) {
    stopKeepaliveTimer();
    return;
  }
  if (keepaliveTimer !== null) {
    return;
  }
  keepaliveTimer = setInterval(() => {
    if (!isDaemonConnected() || !hasVideoInTab(activeTabId)) {
      stopKeepaliveTimer();
      return;
    }
    try {
      ws.send(JSON.stringify({ type: "ping" }));
    } catch (_) {
      // Close handler will manage reconnection if needed.
    }
  }, KEEPALIVE_PING_MS);
}

function clearReconnectTimer() {
  if (reconnectTimer !== null) {
    clearTimeout(reconnectTimer);
    reconnectTimer = null;
  }
}

function scheduleReconnect() {
  if (reconnectTimer !== null || !anyVideoTracked()) {
    return;
  }
  const delay = backoffMs;
  backoffMs = Math.min(MAX_BACKOFF_MS, Math.round(backoffMs * 1.5));
  reconnectTimer = setTimeout(() => {
    reconnectTimer = null;
    if (anyVideoTracked()) {
      connect();
    }
  }, delay);
}

function broadcastReportState(tabId) {
  if (typeof tabId !== "number") {
    return;
  }
  chrome.tabs.sendMessage(tabId, { type: "reportState" }, () => {
    void chrome.runtime.lastError;
  });
}

function refreshActiveTab(callback) {
  chrome.tabs.query({ active: true, currentWindow: true }, (tabs) => {
    const tab = tabs && tabs[0];
    if (!tab || typeof tab.id !== "number") {
      activeTabId = null;
      syncDaemonState();
      updateKeepaliveTimer();
      if (callback) {
        callback();
      }
      return;
    }
    activeTabId = tab.id;
    syncDaemonState();
    updateKeepaliveTimer();
    broadcastReportState(tab.id);
    if (callback) {
      callback();
    }
  });
}

function connect(force = false) {
  if (force) {
    clearReconnectTimer();
    backoffMs = MIN_BACKOFF_MS;
    if (ws) {
      try {
        ws.close();
      } catch (_) {
        // Ignore close errors.
      }
      ws = null;
    }
  }
  if (ws && (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING)) {
    return;
  }
  try {
    ws = new WebSocket(BRIDGE_URL);
  } catch (_) {
    ws = null;
    scheduleReconnect();
    return;
  }

  ws.addEventListener("open", () => {
    backoffMs = MIN_BACKOFF_MS;
    clearReconnectTimer();
    syncDaemonState();
    updateKeepaliveTimer();
    refreshActiveTab();
  });

  ws.addEventListener("message", (event) => {
    let msg;
    try {
      msg = JSON.parse(event.data);
    } catch (_) {
      return;
    }
    if (!msg || msg.type === "pong") {
      return;
    }
    if (
      (msg.type === "scrub" && typeof msg.deltaSeconds === "number") ||
      msg.type === "scrubEnd" ||
      (msg.type === "seek" && typeof msg.deltaSeconds === "number")
    ) {
      const forward = (tabId) => {
        const frames = videoFramesByTab.get(tabId);
        const targets = frames && frames.size > 0 ? Array.from(frames) : [0];
        for (const frameId of targets) {
          chrome.tabs.sendMessage(tabId, msg, { frameId }, () => {
            void chrome.runtime.lastError;
          });
        }
      };

      if (typeof activeTabId === "number") {
        forward(activeTabId);
      } else {
        chrome.tabs.query({ active: true, currentWindow: true }, (tabs) => {
          const tab = tabs && tabs[0];
          if (!tab || typeof tab.id !== "number") {
            return;
          }
          activeTabId = tab.id;
          forward(tab.id);
        });
      }
    }
  });

  ws.addEventListener("close", () => {
    ws = null;
    updateKeepaliveTimer();
    if (anyVideoTracked()) {
      scheduleReconnect();
    }
  });

  ws.addEventListener("error", () => {
    if (ws) {
      try {
        ws.close();
      } catch (_) {
        // Ignore close errors.
      }
    }
  });
}

chrome.runtime.onConnect.addListener((port) => {
  if (!port || port.name !== "video-keepalive") {
    return;
  }
  const tabId = port.sender && port.sender.tab ? port.sender.tab.id : null;
  const frameId = port.sender && typeof port.sender.frameId === "number" ? port.sender.frameId : 0;
  if (typeof tabId !== "number") {
    return;
  }
  const key = portKey(tabId, frameId);
  keepalivePorts.set(key, port);
  setFrameVideoState(tabId, frameId, true);
  connect();
  if (tabId === activeTabId) {
    syncDaemonState();
  }
  updateKeepaliveTimer();

  port.onDisconnect.addListener(() => {
    if (keepalivePorts.get(key) === port) {
      keepalivePorts.delete(key);
    }
    setFrameVideoState(tabId, frameId, false);
    if (tabId === activeTabId) {
      syncDaemonState();
    }
    updateKeepaliveTimer();
  });
});

chrome.runtime.onMessage.addListener((msg, sender, sendResponse) => {
  if (!msg) {
    return;
  }
  if (msg.type === "state") {
    const senderTabId = sender && sender.tab ? sender.tab.id : null;
    const senderFrameId = sender && typeof sender.frameId === "number" ? sender.frameId : 0;
    if (typeof senderTabId !== "number") {
      return;
    }
    const hasVideo = Boolean(msg.hasVideo);
    setFrameVideoState(senderTabId, senderFrameId, hasVideo);
    if (hasVideo) {
      connect();
    }
    if (activeTabId === null || senderTabId === activeTabId) {
      syncDaemonState();
    }
    updateKeepaliveTimer();
    return;
  }
  if (msg.type === "getStatus") {
    refreshActiveTab(() => {
      if (!isDaemonConnected()) {
        connect();
      }
      sendResponse(buildStatus());
    });
    return true;
  }
  if (msg.type === "reconnect") {
    connect(true);
    setTimeout(() => {
      refreshActiveTab(() => {
        sendResponse(buildStatus());
      });
    }, 250);
    return true;
  }
});

chrome.tabs.onActivated.addListener(() => {
  refreshActiveTab();
});

chrome.tabs.onUpdated.addListener((tabId, changeInfo) => {
  if (tabId === activeTabId && changeInfo.status === "complete") {
    refreshActiveTab();
  }
});

chrome.tabs.onRemoved.addListener((tabId) => {
  videoFramesByTab.delete(tabId);
  const prefix = `${tabId}:`;
  for (const key of Array.from(keepalivePorts.keys())) {
    if (key.startsWith(prefix)) {
      keepalivePorts.delete(key);
    }
  }
  if (tabId === activeTabId) {
    activeTabId = null;
    syncDaemonState();
  }
  updateKeepaliveTimer();
});

chrome.windows.onFocusChanged.addListener((windowId) => {
  if (windowId !== chrome.windows.WINDOW_ID_NONE) {
    refreshActiveTab();
  }
});

refreshActiveTab();
