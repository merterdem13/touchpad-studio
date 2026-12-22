# Touchpad Studio — v2 İyileştirmeler ve Evrensel Uyumluluk Tasarım Notları

**Tarih:** 2026-12-22  
**Durum:** Yeni oturum için onaylanmış çalışma kapsamı (Görev 9 — Adım 1 canlı geri bildirim sonrası)  
**Ana Tasarım Dokümanı:** [2026-12-22-touchpad-studio-design.md](file:///c:/Users/Mert/Documents/Project+Touchpad/docs/superpowers/specs/2026-12-22-touchpad-studio-design.md)  
**Uygulama Planı:** [2026-12-22-touchpad-studio.md](file:///c:/Users/Mert/Documents/Project+Touchpad/docs/superpowers/plans/2026-12-22-touchpad-studio.md)

---

## 0. Yeni Oturum Başlangıç Özeti (Mevcut Durum)

- **Repository:** `c:\Users\Mert\Documents\Project+Touchpad`
- **Dal (Branch):** `feat/touchpad-studio`
- **Son kod commit'i:** `a63d823` (`fix: resolve corner-overlap edge aborts, HUD re-show bug, and WMI brightness VT_I4 mismatch`)
- **Test durumu:** `cargo test --workspace` → **24 passed; 0 failed** (0 uyarı; canlı `CoreAudio` ve `root\WMI\WmiMonitorBrightness` sorgu testleri dahil)
- **Performans ölçümü (`touchpad-daemon.exe`):** `0.57 MB` binary, boşta **`0.20–0.24 MB` Working Set** (`1.60 MB` Private), 5 sn boşta **`0.000s` (%0.0) CPU**
- **Gerçek Donanım Kalibrasyonu:** `config/default_calibration.json` — `HID\UNIW0001&Col02`, `X [0..1309]`, `Y [0..906]`, `left [0.000, 0.085]`, `top [0.000, 0.119]`, `right [0.915, 1.000]`, `bottom [0.874, 1.000]`
- **Tamamlananlar:** Görev 1–8 + ilk canlı donanım hata düzeltme turu. Temel işlevler (sağ kenar ses, sağ-üst mute, sol kenar parlaklık, HUD, Studio canlı önizleme) gerçek cihazda çalışıyor.
- **Henüz silinmeyen geçici araç:** `crates/touchpad-probe/` ve `target/release/touchpad-probe.exe` (Görev 9 Adım 2'de tüm iyileştirmeler doğrulandıktan sonra temizlenecek).

---

## 1. Köşe ve Kenar Çakışmalarının Giderilmesi

### Sorun
Canlı kullanımda özellikle köşe dokunuşları ile kenar kaydırıcıları birbirine karışıyor:
- Köşe dikdörtgenleri kenar şeritleriyle birebir örtüşüyor.
- `activation_delta` (`0.012`) çok düşük olduğu için köşeye yakın başlayan bir kenar hareketi köşeyi, hafif oynayan bir köşe dokunuşu da kenar kaydırıcısını tetikleyebiliyor.

### Hedef Tasarım
1. **Köşe Koruma Boşluğu (Corner Inset):**
   - Kenar şeritleri köşe bölgelerinden fiziksel olarak ayrılacak:
     - `Sol / Sağ` kenar kaydırıcıları yalnızca `Y ∈ [top.band_max + inset, bottom.band_min - inset]` aralığında tetiklenir.
     - `Üst / Alt` kenar kaydırıcıları yalnızca `X ∈ [left.band_max + inset, right.band_min - inset]` aralığında tetiklenir.
   - Böylece köşe alanları (`TopLeft`, `TopRight`, `BottomLeft`, `BottomRight`) hiçbir kenar kaydırıcısıyla çakışmayan izole kutular olur.
2. **Ayarlanabilir Aktivasyon ve Çoklu Dokunuş Seçeneği:**
   - Kenar aktivasyon eşiği (`activation_delta`) yanlış tetiklemeyi azaltacak şekilde yeniden ayarlanabilir (`~0.020–0.028` aralığı canlı denemeyle doğrulanır).
   - Köşe dokunuşları için `tap_count: 1 | 2` desteği `GestureEngine`'de aktif edilir; kullanıcı dilerse kazara dokunmaları önlemek için köşeyi çift dokunuşa alabilir.
3. **Merkez Bölge ve Standart Hareketler:**
   - Standart 1/2/3/4 parmak Precision Touchpad hareketleri etkilenmemeye devam eder.

---

## 2. İleri-Geri Sar / Sanal Masaüstü Çakışması & Telefon Tarzı Akıcı Video Scrub

### Sorun
- `Desktop` profilinde alt kenara varsayılan `VirtualDesktopDelta` atandığı için, Brave/tarayıcı başlığı henüz eşleşmeden veya sekme geçişinde alt kenar dokunuşu yanlışlıkla sanal masaüstü değiştirebiliyor (Windows'un kendi 3-4 parmak geçişi zaten mevcut).
- Tarayıcıda (YouTube vb.) klavye kısayolu (`Sağ/Sol Ok` = 5 sn, `J/L` = 10 sn) kademeli atlama yapıyor; telefonlardaki gibi parmağı kaydırdıkça pürüzsüz akan bir `scrub` deneyimi vermiyor.

### Hedef Tasarım
1. **Varsayılan Çakışma Kaldırma:**
   - `Desktop` profilinde alt kenar varsayılan olarak **`ActionKind::None` (kapalı)** yapılır. İsteyen kullanıcı Studio'dan sanal masaüstü geçişini veya başka bir aksiyonu tekrar atayabilir.
2. **Opsiyonel ve Dağıtılabilir Tarayıcı Köprü Eklentisi (`extensions/touchpad-studio-media-bridge/`):**
   - Eklenti projenin **çekirdek zorunluluğu değil**, final sürümde diğer kullanıcıların da kolayca kurabileceği **opsiyonel yardımcı bileşen** olarak konumlandırılır:
     - **Manifest V3** (Brave, Chrome, Edge; uyumluluk katmanıyla Firefox) — yalnızca birkaç düzine satırlık hafif içerik betiği (arka planda gereksiz RAM yükü yok).
     - Final dağıtımda:
       - Paket içi kurulum klasörü (`extensions/touchpad-studio-media-bridge/`) + Studio içinde tek bakışta kurulum rehberi,
       - Gelecekte Chrome Web Store / Edge Add-ons mağazasına yüklenmeye hazır temiz izin kapsamı (minimum izin, telemetri yok).
   - **Protokol:** Daemon ile eklenti arasında yerel **Native Messaging** (tercih edilen, port açmaz, güvenlik uyarısı çıkarmaz) veya yalnızca `127.0.0.1` lokal köprü.
   - **Akıcı Scrub Davranışı:** Alt kenar kaydırılırken daemon `delta_seconds` (`±0.25s`, `±0.5s`, hıza duyarlı sürekli akış) gönderir; eklenti aktif sekmedeki `<video>.currentTime` değerini doğrudan günceller ve YouTube/Netflix/Twitch/tüm HTML5 videolarda telefon gibi pürüzsüz sarma sağlar.
3. **Sıfır Hata Otomatik Fallback:**
   - Eklenti kurulu değilse veya aktif sekmede köprü bağlantısı yoksa daemon hiçbir hata vermeden otomatik olarak klasik klavye moduna (`Sağ/Sol Ok` veya `J/L`) düşer.
   - Kullanıcı böylece eklenti kurmadan da uygulamayı tam çalışır halde kullanır; eklentiyi kuranlar akıcı telefon tarzı sarma kazanır.

---

## 3. Evrensel Ses Kanalı Yönlendirme (SteelSeries Sonar / VoiceMeeter / Standart Sistem Uyumlu)

### Problem & Evrensellik İlkesi
Kullanıcıda `SteelSeries Sonar` (`Gaming`, `Media`, `Chat`, `Aux` sanal cihazları) var ve `brave.exe` sesi `Sonar - Media` kanalına gidiyor; ancak **başka kullanıcılarda Sonar olmayabilir** (veya VoiceMeeter, Voicemeeter Banana, harici USB DAC/kulaklık vb. farklı kurulumlar olabilir). Bu yüzden **Sonar'a özel sabit kodlama (hardcoding) yapılmayacaktır.**

### Hedef Tasarım: Genel `VolumeRoutingMode` Soyutlaması
Windows CoreAudio (`IMMDeviceEnumerator::EnumAudioEndpoints` + `IAudioSessionManager2`) kullanılarak her Windows sisteminde çalışan 3 mod sunulur:

| Mod | Davranış | Varsayılan? | Kimler İçin? |
|---|---|---|---|
| **`DefaultEndpoint`** | Windows'un o anki varsayılan çıkış cihazını (`eRender / eConsole`) yönetir. | **Evet** (herkes için risksiz) | Standart tek çıkışlı kullanıcılar |
| **`ActiveAppEndpoint`** | Ön plandaki uygulamanın (`.exe` adı / süreç ağacı) aktif ses oturumunun **hangi çıkış cihazına bağlı olduğunu** bulur (`Sonar - Media`, `Sonar - Gaming`, `VoiceMeeter`, harici kulaklık vb.) ve o cihazın `IAudioEndpointVolume` sesini yönetir. | Hayır (opsiyonel) | Çoklu sanal/fiziksel mikser kullananlar (Sonar vb.) |
| **`ActiveAppSession`** | Yalnızca ön plandaki uygulamanın kendi ses düzeyini (`ISimpleAudioVolume`) kısar/açar. | Hayır (opsiyonel) | Uygulama bazlı ses mikseri isteyenler |

### Teknik Detaylar ve Güvenli Fallback Kuralları
1. **Çoklu Süreç Eşleştirmesi (Brave / Chrome / Electron):**
   - Sesi üreten PID pencereyi açan ana PID değil, tarayıcının `Audio Service` alt sürecidir. Eşleştirme tek PID yerine **`.exe` adı ve/veya süreç ağacı (parent PID)** üzerinden yapılır.
2. **Ön Plandaki Uygulamanın Ses Oturumu Yoksa (Fallback):**
   - Örneğin VS Code veya Masaüstü ön plandayken arkada Brave müzik çalıyorsa ön plandaki uygulamanın aktif ses oturumu yoktur.
   - Yapılandırılabilir fallback:
     - `DefaultEndpoint` (önerilen güvenli varsayılan), veya
     - `OnlyActivePlayingEndpoint` (o an ses çıkaran tek aktif cihaz/kanal varsa onu yönet).
3. **Sonar Uyumluluk Doğrulaması (İlk Uygulama Testi):**
   - Yeni oturumda kodlamaya başlamadan önce kısa bir PowerShell / Rust CoreAudio testiyle SteelSeries Sonar sanal `Media` / `Gaming` endpoint'lerinin `IAudioEndpointVolume` üzerinden ses değişimini Sonar arayüzüne gerçekten yansıtıp yansıtmadığı doğrulanacak.
4. **Sıfır Performans Kaybı:**
   - Ses cihazı taraması **arka planda polling ile yapılmaz**; yalnızca kullanıcı sağ kenara dokunup ses adımı tetiklediğinde veya ön plan uygulaması değiştiğinde (önbellekli olarak) çalışır. Boşta RAM/CPU etkisi `%0.0`.

---

## 4. Klavye Arka Aydınlatması (Varsayılan Kapalı + Studio Rehberi + Tuş/WMI Esnekliği)

### Ürün Kararı
Klavye arka aydınlatması donanıma ve üreticiye göre büyük farklılık gösterir (her laptopta aynı EC/WMI arayüzü yoktur; masaüstü PC'lerde veya ışıksız klavyelerde hiç yoktur). Bu nedenle:
- **İlk kurulumda varsayılan olarak üst kenara klavye ışığı atanmaz (`ActionKind::None` / kapalı).**
- Bunun yerine **Touchpad Studio** içinde klavye ışığı özelliğinin nasıl çalıştığını ve kendi cihazına nasıl bağlanabileceğini açıklayan özel bir rehber/kurulum bölümü bulunur.

### Teknik Yaklaşım (2 Aşamalı Doğrulama)
Birçok laptopta `Fn+F6` / `Fn+F7` doğrudan EC (Embedded Controller) tarafından yakalandığı için `Fn` tuşu Windows'a ulaşmaz; ancak bazı cihazlarda sürücü Windows'a bir HID Consumer / OEM sanal tuş kodu gönderir.

1. **Aşama A — Tuş Kodu Dinleme Testi (`Fn+F6` / `Fn+F7`):**
   - Kısa bir `WM_INPUT` / `WH_KEYBOARD_LL` testiyle `Fn+F6` ve `Fn+F7` basıldığında Windows'a herhangi bir `VK_*` veya HID Consumer Usage düşüp düşmediği kontrol edilir.
   - Düşüyorsa: `ActionKind::KeyChord` (veya kullanıcı tanımlı "Azalt/Artır Kısayolu") doğrudan bu tuşlara bağlanır ve **tüm marka laptoplarda** (kullanıcı kendi tuşunu Studio'da kaydederek) çalışır.
2. **Aşama B — EC / WMI Fallback (Monster Abra A5 V19.1 / Uniwill):**
   - Eğer `Fn+F6` / `Fn+F7` tamamen donanım içinde kalıp Windows'a tuş kodu göndermiyorsa, `UWACPIDriver` / `root\WMI\AcpiTest_MULong` üzerindeki gerçek okuma/yazma komutu canlı testle doğrulanır ve **yalnızca ilgili donanım algılandığında** opsiyonel `UniwillBacklight` sağlayıcısı olarak etkinleştirilir.

---

## 5. Touchpad Studio Geliştirmeleri (Sonraki Faz)

Kullanıcı kararı gereği `touchpad-studio.exe` arayüz geliştirmeleri, yukarıdaki çekirdek motor iyileştirmeleri tamamlanıp doğrulandıktan sonraki faza bırakılmıştır. O fazda Studio'ya eklenecek başlıklar:
- Köşe koruma boşluğu (inset) ve köşe tek/çift dokunuş görsel ayarı.
- `VolumeRoutingMode` (`Varsayılan Çıkış`, `Aktif Uygulama Çıkışı`, `Yalnızca Aktif Uygulama Sesi`) ve fallback seçici.
- Klavye arka aydınlatması açıklama/rehber kartı ("Tuşu Algıla / Kısayol Ata" + donanım sağlayıcı durumu).
- Opsiyonel tarayıcı medya köprü eklentisi bağlantı durumu ve kurulum adımları.
- Genel görsel cila, özel profil düzenleme/silme ve kısayol kaydedici.

---

## 6. Yeni Oturum İçin Önerilen Uygulama Sırası

1. **Hızlı Donanım Kontrolleri (Kod Yazmadan Önce):**
   - `Fn+F6` / `Fn+F7` Windows tuş / HID kodu düşürüyor mu?
   - `SteelSeries Sonar` sanal endpoint'leri CoreAudio `IAudioEndpointVolume` değişimini yansıtıyor mu?
2. **Çekirdek Düzeltmeler (`touchpad-core` + `touchpad-daemon`, TDD):**
   - Köşe koruma boşluğu (`corner_inset`) + `tap_count: 1 | 2` + `Desktop` alt kenarı varsayılan `None` + klavye ışığı üst kenar varsayılan `None`.
3. **Evrensel Ses Yönlendirme (`VolumeRoutingMode`):**
   - `DefaultEndpoint` (varsayılan), `ActiveAppEndpoint`, `ActiveAppSession` ve çoklu süreç (`.exe` / parent PID) eşleştirmesi.
4. **Opsiyonel Tarayıcı Medya Köprüsü (`extensions/touchpad-studio-media-bridge/`):**
   - Manifest V3 eklentisi + daemon Native Messaging (veya lokal köprü) + klavye fallback doğrulaması.
5. **Klavye Işığı Bağlantısı:**
   - Adım 1 sonucuna göre tuş eşleme veya doğrulanmış `UniwillBacklight` EC yazma desteği.
6. **Görev 9 Temizliği (`touchpad-probe` kaldırma) ve Final İnceleme.**
7. **Ayrı Faz:** Touchpad Studio arayüz geliştirmeleri.
