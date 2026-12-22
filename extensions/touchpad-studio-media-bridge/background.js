const BRIDGE_URL = "ws://127.0.0.1:17845";
const MIN_BACKOFF_MS = 2000;
const MAX_BACKOFF_MS = 15000;

let ws = null;
let backoffMs = MIN_BACKOFF_MS;
let reconnectTimer = null;
let activeTabHasVideo = false;
let activeTabId = null;

function sendStateToDaemon(hasVideo) {
  activeTabHasVideo = Boolean(hasVideo);
  if (ws && ws.readyState === WebSocket.OPEN) {
    try {
      ws.send(JSON.stringify({ type: "state", hasVideo: activeTabHasVideo }));
    } catch (_) {
      // Ignore transient send failures.
    }
  }
}

function queryActiveTabVideoState() {
  chrome.tabs.query({ active: true, currentWindow: true }, (tabs) => {
    const tab = tabs && tabs[0];
    if (!tab || typeof tab.id !== "number") {
      activeTabId = null;
      sendStateToDaemon(false);
      return;
    }
    activeTabId = tab.id;
    chrome.tabs.sendMessage(tab.id, { type: "queryState" }, (resp) => {
      if (chrome.runtime.lastError || !resp) {
        sendStateToDaemon(false);
        return;
      }
      sendStateToDaemon(Boolean(resp.hasVideo));
    });
  });
}

function scheduleReconnect() {
  if (reconnectTimer !== null) {
    return;
  }
  const delay = backoffMs;
  backoffMs = Math.min(MAX_BACKOFF_MS, Math.round(backoffMs * 1.5));
  reconnectTimer = setTimeout(() => {
    reconnectTimer = null;
    connect();
  }, delay);
}

function connect() {
  if (ws && (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING)) {
    return;
  }
  try {
    ws = new WebSocket(BRIDGE_URL);
  } catch (_) {
    scheduleReconnect();
    return;
  }

  ws.addEventListener("open", () => {
    backoffMs = MIN_BACKOFF_MS;
    queryActiveTabVideoState();
  });

  ws.addEventListener("message", (event) => {
    let msg;
    try {
      msg = JSON.parse(event.data);
    } catch (_) {
      return;
    }
    if (msg && msg.type === "seek" && typeof msg.deltaSeconds === "number") {
      chrome.tabs.query({ active: true, currentWindow: true }, (tabs) => {
        const tab = tabs && tabs[0];
        if (!tab || typeof tab.id !== "number") {
          return;
        }
        chrome.tabs.sendMessage(tab.id, {
          type: "seek",
          deltaSeconds: msg.deltaSeconds,
        }, () => {
          void chrome.runtime.lastError;
        });
      });
    }
  });

  ws.addEventListener("close", () => {
    ws = null;
    scheduleReconnect();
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

chrome.runtime.onMessage.addListener((msg, sender) => {
  if (!msg || msg.type !== "state") {
    return;
  }
  const senderTabId = sender && sender.tab ? sender.tab.id : null;
  if (senderTabId === null || activeTabId === null || senderTabId === activeTabId) {
    sendStateToDaemon(Boolean(msg.hasVideo));
  }
});

chrome.tabs.onActivated.addListener(() => {
  queryActiveTabVideoState();
});

chrome.tabs.onUpdated.addListener((tabId, changeInfo) => {
  if (tabId === activeTabId && changeInfo.status === "complete") {
    queryActiveTabVideoState();
  }
});

chrome.windows.onFocusChanged.addListener((windowId) => {
  if (windowId !== chrome.windows.WINDOW_ID_NONE) {
    queryActiveTabVideoState();
  }
});

connect();
