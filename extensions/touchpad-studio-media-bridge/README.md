# Touchpad Studio Media Bridge (Opsiyonel)

HTML5 `<video>` oynatıcılarda (YouTube, Netflix, Twitch vb.) telefon tarzı akıcı sarma (`scrub`) sağlayan hafif Manifest V3 tarayıcı köprü eklentisidir.

- **İzinler:** Yalnızca `activeTab` ve `tabs` (sıfır telemetri, dış ağ bağlantısı yok).
- **Bağlantı:** Yalnızca yerel `ws://127.0.0.1:17845` (Touchpad Studio daemon).
- **v1.1 İyileştirmeleri:**
  - `tabId -> Set<frameId>` tabanlı iframe-farkında video takibi (reklam/analitik iframe'leri ana videonun durumunu ezmez, embed oynatıcılar desteklenir).
  - Yalnızca aktif sekmede `<video>` varken uzun ömürlü keepalive portu ve 20 sn WebSocket `ping`/`pong` (video yokken service worker uyur).
  - Eklenti ikonuna tıklayarak açılan durum göstergesi (`Daemon: Bağlı / Bağlı Değil`, `Video: Algılandı / Yok`).
- **Otomatik Fallback:** Eklenti kurulu değilse veya aktif sekmede video yoksa daemon hiçbir hata vermeden klasik klavye kısayol moduna (`Sağ/Sol Ok` veya `J/L`) döner.

## Kurulum (Brave / Chrome / Edge)

1. Tarayıcınızda eklentiler sayfasını açın:
   - Brave: `brave://extensions`
   - Chrome: `chrome://extensions`
   - Edge: `edge://extensions`
2. Sağ üstten **Geliştirici modu (Developer mode)** seçeneğini açın.
3. **Paketlenmemiş öğe yükle (Load unpacked)** düğmesine tıklayın ve bu klasörü (`extensions/touchpad-studio-media-bridge`) seçin.
4. Touchpad Studio içinde ilgili profilin alt kenarını `Video Seek` olarak ayarladığınızda akıcı sarma otomatik olarak etkinleşir.

---

# English Summary

Optional Manifest V3 browser extension for smooth HTML5 `<video>` scrubbing via local loopback (`ws://127.0.0.1:17845`). No telemetry, no external network calls. Load this folder unpacked via `chrome://extensions` (or `brave://extensions` / `edge://extensions`) with Developer Mode enabled. When not installed or no video is present on the active tab, Touchpad Studio automatically falls back to keyboard seeking (`Arrow` / `J/L`).
