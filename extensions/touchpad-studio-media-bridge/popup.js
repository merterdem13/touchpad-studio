function renderStatus(status) {
  const daemonDot = document.getElementById("daemonDot");
  const daemonText = document.getElementById("daemonText");
  const videoDot = document.getElementById("videoDot");
  const videoText = document.getElementById("videoText");
  const frameRow = document.getElementById("frameRow");
  const frameCount = document.getElementById("frameCount");
  const bridgeUrl = document.getElementById("bridgeUrl");

  const daemonConnected = Boolean(status && status.daemonConnected);
  const hasVideo = Boolean(status && status.hasVideo);
  const count = status && typeof status.videoFrameCount === "number" ? status.videoFrameCount : 0;

  daemonDot.classList.toggle("ok", daemonConnected);
  daemonText.textContent = daemonConnected ? "Bağlı" : "Bağlı Değil";

  videoDot.classList.toggle("ok", hasVideo);
  videoText.textContent = hasVideo ? "Algılandı" : "Yok";

  if (count > 0) {
    frameRow.style.display = "flex";
    frameCount.textContent = String(count);
  } else {
    frameRow.style.display = "none";
  }

  if (status && status.bridgeUrl) {
    bridgeUrl.textContent = status.bridgeUrl;
  }
}

function requestStatus() {
  chrome.runtime.sendMessage({ type: "getStatus" }, (resp) => {
    if (chrome.runtime.lastError || !resp) {
      renderStatus({ daemonConnected: false, hasVideo: false, videoFrameCount: 0 });
      return;
    }
    renderStatus(resp);
  });
}

document.getElementById("btnReconnect").addEventListener("click", () => {
  const btn = document.getElementById("btnReconnect");
  btn.disabled = true;
  chrome.runtime.sendMessage({ type: "reconnect" }, (resp) => {
    btn.disabled = false;
    if (chrome.runtime.lastError || !resp) {
      renderStatus({ daemonConnected: false, hasVideo: false, videoFrameCount: 0 });
      return;
    }
    renderStatus(resp);
  });
});

requestStatus();
