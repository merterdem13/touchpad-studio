const ZONE_LABELS = {
  "edge:left": "Sol Kenar",
  "edge:top": "Üst Kenar",
  "edge:right": "Sağ Kenar",
  "edge:bottom": "Alt Kenar",
  "corner:top_left": "Sol-Üst Köşe",
  "corner:top_right": "Sağ-Üst Köşe",
  "corner:bottom_left": "Sol-Alt Köşe",
  "corner:bottom_right": "Sağ-Alt Köşe",
};

let state = null;
let selectedProfileId = "desktop";
let selectedZoneKey = "edge:right";

function send(cmd, payload) {
  const msg = payload !== undefined ? { cmd, payload } : { cmd };
  window.ipc.postMessage(JSON.stringify(msg));
}

function actionToSelect(action) {
  if (!action) return "none";
  switch (action.type) {
    case "volume_delta": return "volume";
    case "mute_toggle": return "mute";
    case "brightness_delta": return "brightness";
    case "backlight_delta": return "backlight";
    case "video_seek_delta":
      return action.value && action.value.mode === "j_l" ? "seek_jl" : "seek_arrows";
    case "virtual_desktop_delta": return "desktop";
    default: return "none";
  }
}

function selectToAction(key) {
  switch (key) {
    case "volume": return { type: "volume_delta", value: 1 };
    case "mute": return { type: "mute_toggle" };
    case "brightness": return { type: "brightness_delta", value: 1 };
    case "backlight": return { type: "backlight_delta", value: 1 };
    case "seek_arrows": return { type: "video_seek_delta", value: { delta: 1, mode: "arrows" } };
    case "seek_jl": return { type: "video_seek_delta", value: { delta: 1, mode: "j_l" } };
    case "desktop": return { type: "virtual_desktop_delta", value: 1 };
    default: return { type: "none" };
  }
}

function currentProfile() {
  if (!state) return null;
  return state.config.profiles.find((p) => p.id === selectedProfileId) || state.config.profiles[0];
}

function findBinding(profile, zoneKey) {
  const [kind, id] = zoneKey.split(":");
  return profile.bindings.find((b) => {
    if (kind === "edge") return b.trigger.type === "edge_slider" && b.trigger.edge === id;
    return b.trigger.type === "corner_tap" && b.trigger.corner === id;
  });
}

function ensureBinding(profile, zoneKey) {
  let b = findBinding(profile, zoneKey);
  if (!b) {
    const [kind, id] = zoneKey.split(":");
    b = {
      trigger:
        kind === "edge"
          ? { type: "edge_slider", edge: id, inverted: false }
          : { type: "corner_tap", corner: id, tap_count: 1 },
      action: { type: "none" },
      enabled: false,
    };
    profile.bindings.push(b);
  }
  return b;
}

function renderProfiles() {
  const list = document.getElementById("profileList");
  list.innerHTML = "";
  for (const p of state.config.profiles) {
    const btn = document.createElement("button");
    btn.className = "profile-item" + (p.id === selectedProfileId ? " selected" : "");
    btn.onclick = () => {
      selectedProfileId = p.id;
      renderAll();
    };
    const title = document.createElement("span");
    title.textContent = p.name;
    btn.appendChild(title);
    if (p.id === state.active_profile_id) {
      const badge = document.createElement("span");
      badge.className = "badge-active";
      badge.textContent = "AKTİF";
      btn.appendChild(badge);
    }
    list.appendChild(btn);
  }
}

function renderTouchpadGeometry() {
  const cal = state.config.calibration;
  const lw = (cal.left.band_max * 100).toFixed(1) + "%";
  const rw = ((1 - cal.right.band_min) * 100).toFixed(1) + "%";
  const th = (cal.top.band_max * 100).toFixed(1) + "%";
  const bh = ((1 - cal.bottom.band_min) * 100).toFixed(1) + "%";

  const set = (sel, styles) => {
    const el = document.querySelector(sel);
    if (el) Object.assign(el.style, styles);
  };
  set(".edge-left", { width: lw });
  set(".edge-right", { width: rw });
  set(".edge-top", { height: th });
  set(".edge-bottom", { height: bh });
  set(".corner-tl", { width: lw, height: th });
  set(".corner-tr", { width: rw, height: th });
  set(".corner-bl", { width: lw, height: bh });
  set(".corner-br", { width: rw, height: bh });

  const profile = currentProfile();
  document.querySelectorAll(".zone").forEach((el) => {
    const key = el.dataset.zone;
    el.classList.toggle("selected", key === selectedZoneKey);
    const b = findBinding(profile, key);
    el.classList.toggle("disabled", !b || !b.enabled || b.action.type === "none");
  });
}

function renderInspector() {
  const profile = currentProfile();
  document.getElementById("selectedProfileTitle").textContent = profile.name;
  document.getElementById("inspectorTitle").textContent = ZONE_LABELS[selectedZoneKey] || selectedZoneKey;

  const b = findBinding(profile, selectedZoneKey);
  document.getElementById("inpEnabled").checked = Boolean(b && b.enabled);
  document.getElementById("inpAction").value = b ? actionToSelect(b.action) : "none";

  const [kind, id] = selectedZoneKey.split(":");
  const invertRow = document.getElementById("invertRow");
  const calSliders = document.getElementById("calSliders");
  if (kind === "edge") {
    invertRow.style.display = "flex";
    calSliders.style.display = "block";
    document.getElementById("inpInverted").checked = Boolean(b && b.trigger.inverted);
    const ec = state.config.calibration[id];
    const widthVal = id === "left" || id === "top" ? ec.band_max : 1 - ec.band_min;
    document.getElementById("inpBandWidth").value = widthVal.toFixed(3);
    document.getElementById("lblBandWidth").textContent = (widthVal * 100).toFixed(1) + "%";
    document.getElementById("inpStepDelta").value = ec.step_delta.toFixed(3);
    document.getElementById("lblStepDelta").textContent = (ec.step_delta * 100).toFixed(1) + "%";
  } else {
    invertRow.style.display = "none";
    calSliders.style.display = "none";
  }
}

function renderRulesAndStatus() {
  const lockBtn = document.getElementById("btnToggleLock");
  lockBtn.textContent = state.touchpad_enabled ? "Touchpad: AÇIK (Kilitle)" : "Touchpad: KİLİTLİ (Aç)";
  lockBtn.classList.toggle("locked", !state.touchpad_enabled);

  const caps = state.capabilities;
  const badges = document.getElementById("capsBadges");
  badges.innerHTML = "";
  const addChip = (label, cls) => {
    const span = document.createElement("span");
    span.className = "cap-chip " + cls;
    span.textContent = label;
    badges.appendChild(span);
  };
  addChip("Ses", caps.audio_available ? "ok" : "warn");
  addChip("Parlaklık", caps.brightness_available ? "ok" : "warn");
  addChip("Klavye: " + caps.backlight_status, caps.backlight_status === "Available" ? "ok" : "warn");

  document.getElementById("inpGameAuto").checked = state.config.game_auto_detect;
  document.getElementById("inpHudEnabled").checked = state.config.hud_enabled;
  document.getElementById("inpMediaKeywords").value = state.config.media_title_keywords.join(", ");
  document.getElementById("inpGameAllow").value = state.config.game_allowlist.join(", ");
  document.getElementById("inpGameDeny").value = state.config.game_denylist.join(", ");
}

function renderAll() {
  if (!state) return;
  renderProfiles();
  renderTouchpadGeometry();
  renderInspector();
  renderRulesAndStatus();
}

function renderLiveFrame(frame) {
  const layer = document.getElementById("fingerLayer");
  const readout = document.getElementById("liveReadout");
  const active = frame.contacts.filter((c) => c.tip_switch);
  layer.innerHTML = "";
  if (active.length === 0) {
    readout.textContent = "Canlı koordinat: temas bekleniyor";
    return;
  }
  const parts = [];
  for (const c of active) {
    const dot = document.createElement("div");
    dot.className = "finger-dot" + (c.confidence ? "" : " low-conf");
    dot.style.left = (c.x_norm * 100).toFixed(2) + "%";
    dot.style.top = (c.y_norm * 100).toFixed(2) + "%";
    layer.appendChild(dot);
    parts.push(`#${c.contact_id} (${c.x_norm.toFixed(2)}, ${c.y_norm.toFixed(2)})`);
  }
  readout.textContent = "Canlı: " + parts.join(" | ");
}

function flashHint(text) {
  const el = document.getElementById("saveHint");
  el.textContent = text;
  setTimeout(() => { if (el.textContent === text) el.textContent = ""; }, 2200);
}

window.__tpOnConnection = function (connected) {
  const dot = document.querySelector("#connStatus .dot");
  const label = document.getElementById("connLabel");
  dot.classList.toggle("online", connected);
  dot.classList.toggle("offline", !connected);
  label.textContent = connected ? "Servise Bağlı" : "Daemon Bekleniyor…";
};

window.__tpOnDaemonEvent = function (msg) {
  if (msg.event === "state") {
    const firstLoad = !state;
    state = msg.payload;
    if (firstLoad) selectedProfileId = state.active_profile_id || "desktop";
    renderAll();
  } else if (msg.event === "live_frame") {
    renderLiveFrame(msg.payload);
  }
};

document.querySelectorAll(".zone").forEach((el) => {
  el.addEventListener("click", () => {
    selectedZoneKey = el.dataset.zone;
    renderAll();
  });
});

document.getElementById("inpEnabled").addEventListener("change", (e) => {
  if (!state) return;
  ensureBinding(currentProfile(), selectedZoneKey).enabled = e.target.checked;
  renderTouchpadGeometry();
});

document.getElementById("inpAction").addEventListener("change", (e) => {
  if (!state) return;
  const b = ensureBinding(currentProfile(), selectedZoneKey);
  b.action = selectToAction(e.target.value);
  if (e.target.value !== "none") b.enabled = true;
  document.getElementById("inpEnabled").checked = b.enabled;
  renderTouchpadGeometry();
});

document.getElementById("inpInverted").addEventListener("change", (e) => {
  if (!state) return;
  const b = ensureBinding(currentProfile(), selectedZoneKey);
  if (b.trigger.type === "edge_slider") b.trigger.inverted = e.target.checked;
});

document.getElementById("inpBandWidth").addEventListener("input", (e) => {
  if (!state) return;
  const [kind, id] = selectedZoneKey.split(":");
  if (kind !== "edge") return;
  const v = parseFloat(e.target.value);
  const ec = state.config.calibration[id];
  if (id === "left" || id === "top") {
    ec.band_min = 0;
    ec.band_max = v;
  } else {
    ec.band_min = 1 - v;
    ec.band_max = 1;
  }
  document.getElementById("lblBandWidth").textContent = (v * 100).toFixed(1) + "%";
  renderTouchpadGeometry();
});

document.getElementById("inpStepDelta").addEventListener("input", (e) => {
  if (!state) return;
  const [kind, id] = selectedZoneKey.split(":");
  if (kind !== "edge") return;
  const v = parseFloat(e.target.value);
  state.config.calibration[id].step_delta = v;
  document.getElementById("lblStepDelta").textContent = (v * 100).toFixed(1) + "%";
});

document.getElementById("btnToggleLock").addEventListener("click", () => send("toggle_lock"));

document.getElementById("btnAddProfile").addEventListener("click", () => {
  if (!state) return;
  const idx = state.config.profiles.length + 1;
  const name = prompt("Yeni profil adı:", "Özel Profil " + idx);
  if (!name) return;
  const exe = prompt("Eşleşecek .exe adı (boş bırakılabilir):", "") || "";
  const id = "custom_" + Date.now();
  state.config.profiles.push({
    id,
    name,
    exe_names: exe.trim() ? [exe.trim()] : [],
    title_keywords: [],
    bindings: [],
  });
  selectedProfileId = id;
  renderAll();
});

document.getElementById("btnSave").addEventListener("click", () => {
  if (!state) return;
  const splitCsv = (s) => s.split(",").map((x) => x.trim()).filter(Boolean);
  state.config.game_auto_detect = document.getElementById("inpGameAuto").checked;
  state.config.hud_enabled = document.getElementById("inpHudEnabled").checked;
  state.config.media_title_keywords = splitCsv(document.getElementById("inpMediaKeywords").value);
  state.config.game_allowlist = splitCsv(document.getElementById("inpGameAllow").value);
  state.config.game_denylist = splitCsv(document.getElementById("inpGameDeny").value);
  send("save_config", state.config);
  flashHint("Kaydedildi ve servise aktarıldı.");
});
