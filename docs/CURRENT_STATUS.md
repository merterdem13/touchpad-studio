# Touchpad Studio — Güncel Durum Özeti

**Son Güncelleme:** 2026-12-22  
**Durum:** v3 Bölüm 1–3 ve kesintisiz 100 Hz akıcı video `scrub` tamamlandı ve canlı kullanımda doğrulandı. İyileştirmeler devam edecek.

---

## 1. Depo ve Mimari Özeti

- **GitHub Deposu:** https://github.com/merterdem13/touchpad-studio
- **Aktif Dal (Branch):** `feat/touchpad-studio`
- **Bileşenler:**
  - `crates/touchpad-core` — HID parser, kalibrasyon (`CalibrationSpec`, `AccelerationConfig`), jest motoru (`GestureEngine`, `ScrubEvent`), profil eşleştirme ve IPC protokolü.
  - `crates/touchpad-daemon` — Raw Input PTP yakalama, oyun otomatik algılama/kilit, mini HUD, CoreAudio ses yönlendirme, WMI parlaklık, klavye ışığı, yerel WebSocket `MediaBridgeServer`.
  - `crates/touchpad-studio` — WebView2 tabanlı ayar ve canlı dokunmatik görselleştirme arayüzü.
  - `extensions/touchpad-studio-media-bridge` — Manifest V3 tarayıcı köprü eklentisi (`v1.2.0`), yerel `ws://127.0.0.1:17845`.

---

## 2. Tamamlanan ve Canlı Doğrulanan Özellikler (v1 → v3)

### v1 / v2 Temeli
- Uniwill `UNIW0001` Precision Touchpad için Raw Input PTP yakalama (pasif slotlar `tip_switch=false` filtrelenir).
- Profil motoru (`desktop` / `media` / `game` + özel profiller), oyun otomatik algılama (fullscreen/borderless) ve otomatik touchpad kilidi (`Ctrl + Alt + T` manuel toggle).
- Mini HUD (OSD) geri bildirimi.
- CoreAudio evrensel ses yönlendirme (`VolumeRoutingMode`) — canlı kullanımda onaylandı.
- WMI ekran parlaklığı ve yapılandırılabilir klavye ışığı kısayolu / Uniwill WMI fallback.
- Tek ve çift dokunuşlu köşe kısayolları (`CornerTap`).

### v3 Ergonomi & İvmelenme
- **Köşe Başlangıçlı Yönlü Kenar Ayrımı ([gesture.rs](file:///c:/Users/Mert/Documents/Project+Touchpad/crates/touchpad-core/src/gesture.rs)):**
  - Katı `corner_inset` dışlaması kaldırıldı (`corner_inset` serde varsayılanıyla geriye dönük uyumluluk için korunuyor).
  - Köşe bölgesinde dokunulduğunda iki komşu kenar aday olarak tutulur; deadzone sonrası baskın eksen (`CORNER_AXIS_DOMINANCE = 1.15`) ilgili kenar kaydırıcısını kilitler.
  - Deadzone içi kısa dokunuşlar `CornerTap` olarak çalışır; 45° merkeze sürükleme ve salt-dokunuşlu köşeden dışarı sürükleme iptal olup imleç kilidini bırakır.
- **Deadzone ve Sapma Toleransı:**
  - `CalibrationSpec.direction_deadzone` (varsayılan `0.03`, [default_calibration.json](file:///c:/Users/Mert/Documents/Project+Touchpad/config/default_calibration.json)).
  - `Candidate` aşamasında genişletilmiş içeri iptal eşiği (`INWARD_ABORT_MULTIPLIER = 2.5`).
  - `ActiveEdge` kilidi kurulduktan sonra dik sapmalar hareketi iptal etmez.
- **EMA Hız Tabanlı İvmelenme ([calibration.rs](file:///c:/Users/Mert/Documents/Project+Touchpad/crates/touchpad-core/src/calibration.rs), [gesture.rs](file:///c:/Users/Mert/Documents/Project+Touchpad/crates/touchpad-core/src/gesture.rs)):**
  - `AccelerationConfig` varsayılanları: `enabled = true`, `volume_max_mult = 3.0`, `brightness_max_mult = 3.0`, `video_seek_max_mult = 4.0`.
  - `BacklightDelta` ve `VirtualDesktopDelta` sabit `1.0x`.
  - Hız yalnızca aktif kenar ekseni boyunca EMA (`VELOCITY_EMA_ALPHA = 0.35`) ile hesaplanır; yön değişimi veya `150 ms` duraklamada sıfırlanır.

### v3 Medya Köprü Eklentisi (`v1.2.0`) & Akıcı Timeline Scrub
- **Iframe-Farkında Durum Takibi ([background.js](file:///c:/Users/Mert/Documents/Project+Touchpad/extensions/touchpad-studio-media-bridge/background.js)):** `tabId -> Set<frameId>` haritası kullanılır; reklam/analitik iframe'leri ana videonun durumunu ezmez.
- **Video-Only Keepalive:** `content.js` yalnızca sayfada `<video>` varken `video-keepalive` portu açar; `background.js` yalnızca aktif sekmede video varken 20 sn'de bir WebSocket `ping` yollar ([media_bridge.rs](file:///c:/Users/Mert/Documents/Project+Touchpad/crates/touchpad-daemon/src/actions/media_bridge.rs) `pong` yanıtlar). Video yokken service worker uyur.
- **Durum Göstergesi ([popup.html](file:///c:/Users/Mert/Documents/Project+Touchpad/extensions/touchpad-studio-media-bridge/popup.html), [popup.js](file:///c:/Users/Mert/Documents/Project+Touchpad/extensions/touchpad-studio-media-bridge/popup.js)):** `Daemon: Bağlı / Bağlı Değil`, `Video: Algılandı / Yok`, çerçeve sayısı ve `Yeniden Bağlan` düğmesi.
- **Kesintisiz 100 Hz Akıcı Timeline Scrub ([gesture.rs](file:///c:/Users/Mert/Documents/Project+Touchpad/crates/touchpad-core/src/gesture.rs), [mod.rs](file:///c:/Users/Mert/Documents/Project+Touchpad/crates/touchpad-daemon/src/actions/mod.rs), [main.rs](file:///c:/Users/Mert/Documents/Project+Touchpad/crates/touchpad-daemon/src/main.rs), [content.js](file:///c:/Users/Mert/Documents/Project+Touchpad/extensions/touchpad-studio-media-bridge/content.js)):**
  - `ScrubEvent::Delta(f32)` her dokunmatik karede, `ScrubEvent::End` parmak kalkınca/iptalde üretilir.
  - `SMOOTH_SCRUB_SECONDS_PER_WIDTH = 12.0` (daemon → WebSocket `scrub` / `scrubEnd` mesajları).
  - `background.js` mesajları `tabs.query` çağırmadan doğrudan `activeTabId` içindeki video frame'lerine iletir.
  - `content.js` sürükleme sırasında videoyu geçici duraklatır, `requestAnimationFrame` + `seeked` birleştirmesiyle decoder'ı boğmadan sarar, video alt-ortasında canlı zaman hapı (`01:24 / 12:30  (+4.2s)`) gösterir ve bırakınca (`scrubEnd` veya 300 ms hareketsizlik) önceden oynuyorsa devam ettirir.
  - Kullanıcı tarafından canlı kullanımda onaylandı.
- **Kesintisiz Fallback:** Eklenti kurulu değilse veya aktif sekmede video yoksa klasik klavye kısayolu (`Arrows` / `J/L`) fallback'i korunur.

---

## 3. Test, Derleme ve Çalışma Ortamı Notları

- **Son Doğrulama (2026-12-22):**
  - `cargo test --workspace` → **36 passed; 0 failed** (0 uyarı; `touchpad-core`: 21, `touchpad-daemon`: 14, `touchpad-studio`: 1).
  - `node --check` (`background.js`, `content.js`, `popup.js`) → **geçti**.
  - `cargo build --release -p touchpad-daemon` → **başarılı (0 uyarı)** ve güncel daemon çalışıyor (not: `touchpad-studio.exe` açıkken `target\release\touchpad-studio.exe` Windows tarafından kilitli kalır; tüm workspace `--release` derlemeden önce açık process'leri durdurun).
- **Kullanıcı Konfigürasyonu:** `%APPDATA%\TouchpadStudio\config.json` (yeni v3 alanları serde varsayılanlarıyla otomatik doldurulur).
- **Tarayıcı Eklentisi:** `extensions/touchpad-studio-media-bridge` klasörü Brave/Chrome/Edge içinde Geliştirici Modu → **Load unpacked** ile yüklüdür. JS değişikliklerinden sonra eklentide **Reload** yapıp açık video sekmesini **`F5`** ile yenilemek gerekir.
- **Kabuk Ortamı:** Windows PowerShell 5.1 (`&&` / `||` yok; `;` ve `$LASTEXITCODE` kullan).

---

## 4. İlgili Dokümanlar

- [2026-12-22-touchpad-studio-design.md](file:///c:/Users/Mert/Documents/Project+Touchpad/docs/superpowers/specs/2026-12-22-touchpad-studio-design.md)
- [2026-12-22-touchpad-studio-v2-improvements.md](file:///c:/Users/Mert/Documents/Project+Touchpad/docs/superpowers/specs/2026-12-22-touchpad-studio-v2-improvements.md)
- [2026-12-22-touchpad-studio-v3-ux-and-media.md](file:///c:/Users/Mert/Documents/Project+Touchpad/docs/superpowers/specs/2026-12-22-touchpad-studio-v3-ux-and-media.md)

---

## 5. Sonraki Oturum İçin Açık İyileştirme Alanları

- *(Kullanıcının paylaşacağı yeni iyileştirme maddeleri burada ve ilgili spec altında takip edilecek.)*
- İleride gerekirse: `touchpad-studio` arayüzünden `direction_deadzone`, ivmelenme çarpanları ve `SMOOTH_SCRUB_SECONDS_PER_WIDTH` hassasiyet ayarı eklenebilir.
- İleride Chrome Web Store / installer aşamasında Native Messaging yeniden değerlendirilebilir.
