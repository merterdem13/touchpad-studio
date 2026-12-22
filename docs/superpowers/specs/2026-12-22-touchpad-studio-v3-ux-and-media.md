# Touchpad Studio — v3 Ergonomi, İvmelenme ve Medya Köprüsü Notları

**Tarih:** 2026-12-22  
**Durum:** Bölüm 1–3 ve kesintisiz 100 Hz akıcı video `scrub` uygulandı ve canlı kullanımda doğrulandı (bkz. [CURRENT_STATUS.md](file:///c:/Users/Mert/Documents/Project+Touchpad/docs/CURRENT_STATUS.md))  
**Önceki Doküman:** [2026-12-22-touchpad-studio-v2-improvements.md](file:///c:/Users/Mert/Documents/Project+Touchpad/docs/superpowers/specs/2026-12-22-touchpad-studio-v2-improvements.md)

---

## 0. Mevcut Durum (v2 Sonrası)

- **GitHub Deposu:** https://github.com/merterdem13/touchpad-studio
- **Dal (Branch):** `feat/touchpad-studio`
- **Son Commit:** `6d5ffa1` (`chore: remove temporary touchpad-probe crate after hardware calibration`)
- **Test / Build Durumu:** `cargo test --workspace` → **32 passed; 0 failed** (0 uyarı), `cargo build --release --workspace` → **0 uyarı**
- **Doğrulananlar:** Evrensel ses yönlendirme (`VolumeRoutingMode`) canlı kullanımda çalışıyor ve kullanıcı tarafından onaylandı.
- **Açık Konular:** YouTube / tarayıcı akıcı video `scrub` çalışmadı (eklenti yaklaşımı konuşulacak) ve kenar hareket ergonomisi ile ivmelenme eklenecek.

---

## 1. Köşe Başlangıçlı Yönlü Kenar Seçimi, Deadzone ve Sapma Toleransı (Tek Parmak)

### Sorun
- İnsan eliyle touchpad kenarını cetvelle çizilmiş gibi düz bir çizgide kaydırmak zor.
- v2'de eklenen katı `corner_inset` izolasyonu, doğal olarak köşeden başlayıp kenar boyunca kaydırmak isteyen tek parmak hareketlerini engelliyor.

### Hedef Tasarım
1. **Köşe Başlangıçlı Yönlü Ayrım (Corner-Origin Directional Disambiguation):**
   - Tek parmak bir köşe bölgesine dokunduğunda (ör. **Sol Üst**), o köşeye komşu iki kenar birden aday olarak tutulur (`Top` ve `Left`):
     - Deadzone sonrasında ağırlıklı olarak **sağa** gidilirse → **`Top` kenar kaydırıcısı** kilitlenir.
     - Deadzone sonrasında ağırlıklı olarak **aşağı** gidilirse → **`Left` kenar kaydırıcısı** kilitlenir.
   - Aynı mantık diğer tüm köşeler için geçerlidir (`TopRight` → `Top` / `Right`, `BottomLeft` → `Bottom` / `Left`, `BottomRight` → `Bottom` / `Right`).
   - Parmağı deadzone içinde tutup kısa sürede kaldırma → hâlâ **köşe dokunuşu (`CornerTap`)** olarak çalışmaya devam eder.
2. **Yön Kilidi Öncesi Deadzone:**
   - Yön kararı vermeden önce belirgin bir başlangıç hareket eşiği (`deadzone`, önerilen başlangıç aralığı `~0.025–0.035`) uygulanır.
   - Deadzone aşıldığında baskın eksen (`|dx|` vs `|dy|`) temiz şekilde yatay veya dikey kenarı kilitler; mikro titremeler yanlış kenarı tetiklemez.
3. **Artırılmış Dik Sapma Toleransı:**
   - `Candidate` aşamasında içeri doğru iptal (`inward abort`) eşiği genişletilir; hafif kavisli başlayan insan hareketleri imleç hareketine düşüp iptal olmaz.
   - Bir kenar `ActiveEdge` olarak kilitlendikten sonra parmak doğal olarak hafif içeri/dışarı kaysa bile hareket iptal edilmez ve kaydırma akıcı şekilde sürer.

---

## 2. Kenar Kaydırıcılarında İvmelenme (Velocity-Based Acceleration)

### Sorun
- Sabit adımlı (`step_delta`) kaydırmada sesi/parlaklığı baştan sona değiştirmek veya uzun bir videoda ileri-geri gitmek yavaş ve yorucu kalabiliyor.

### Hedef Tasarım
- **Yavaş / hassas hareket:** Küçük hızlarda `1x` hassas adım (ince ses, parlaklık veya sahne ayarı).
- **Hızlı kaydırma:** Parmak hızı (`|delta_axis| / dt`) arttıkça yumuşak (EMA ile filtrelenmiş) ve üst sınırı olan bir ivmelenme çarpanı (ör. `1x → 2x → 3x–4x`) uygulanır.
- İvme yalnızca aktif kenar ekseni boyunca hesaplanır; eksen dışı titremeler ivmeyi şişirmez.
- Aynı hız eğrisi hem ses/parlaklık adımlarında hem de video `scrub` (`delta_seconds`) akışında kullanılabilir (aksiyon tipine göre ayarlanabilir çarpan tavanı ile).

---

## 3. YouTube / Tarayıcı Video Scrub ve Medya Köprü Eklentisi (Karar Verildi: Seçenek A)

### Tespit Edilen Kök Nedenler (v2)
1. **Iframe Çakışması (`"all_frames": true`):** [manifest.json](file:///c:/Users/Mert/Documents/Project+Touchpad/extensions/touchpad-studio-media-bridge/manifest.json) içinde `"all_frames": true` açık olduğu için YouTube'daki reklamsız/videosuz alt iframe'ler `hasVideo: false` mesajı gönderip [background.js](file:///c:/Users/Mert/Documents/Project+Touchpad/extensions/touchpad-studio-media-bridge/background.js) içindeki ana sayfanın `hasVideo: true` durumunu ezebiliyor.
2. **Manifest V3 Service Worker Uykusu:** Tarayıcı service worker'ı yaklaşık ~30 sn boşta kaldıktan sonra uykuya geçiyor ve yerel `WebSocket` bağlantısını düşürüyor. Bağlantıyı ayakta tutan bir mekanizma (ör. `chrome.alarms` / offscreen document / content-script ping) veya Native Messaging kullanılmadığı için bağlantı kopabiliyor.
3. **Alt Kenar `corner_inset` Engeli:** v2'deki `corner_inset`, alt-sol veya alt-sağ köşeye yakın başlayan alt kenar sarma hareketlerinin hiç tetiklenmemesine yol açabiliyor (Bölüm 1 ile çözülecek).
4. **Mevcut `config.json`:** `%APPDATA%\TouchpadStudio\config.json` dosyası önceden oluşmuşsa eski `activation_delta` ve profil bağlama değerlerini korumaya devam ediyor.

### Onaylanan Tasarım (Seçenek A — MV3 WebSocket Köprüsünü Düzelt)
- **Iframe-farkında durum takibi:** [background.js](file:///c:/Users/Mert/Documents/Project+Touchpad/extensions/touchpad-studio-media-bridge/background.js) içinde sekme durumu tek `boolean` yerine `tabId -> Set<frameId>` olarak tutulur. Böylece reklam/analitik iframe'leri `hasVideo: false` gönderse bile ana videonun durumu ezilmez ve gömülü (embed) oynatıcılar çalışmaya devam eder.
- **Yalnızca video varken canlı kalma (keepalive):** `content.js` sayfada gerçek bir `<video>` gördüğünde `background.js`'e `chrome.runtime.connect()` ile uzun ömürlü bir port açar; `background.js` de yalnızca video sekmesi aktifken daemon WebSocket'ine 20 saniyede bir hafif bir `ping` yollar. Video yokken service worker normal şekilde uyur (0 kaynak tüketimi).
- **Hızlı teşhis için durum göstergesi:** Eklenti ikonuna tıklanınca açılan küçük durum göstergesi (`Daemon: Bağlı / Video: Algılandı`) ile olası bağlantı sorunları anında görülür.
- **Kesintisiz fallback:** Eklenti kurulu değilse veya aktif sekmede video yoksa klasik klavye kısayolu (`Arrows` / `J/L`) fallback'i aynen korunur.
- **Not (Native Messaging):** Native Messaging yalnızca ileride eklenti Chrome Web Store'a çıkıp sabit Extension ID aldığında ve Windows installer hazırlandığında yeniden değerlendirilecek.

---

## 4. Ek Maddeler

*(Kullanıcının paylaşacağı yeni maddeler bu bölüme eklenecek.)*
