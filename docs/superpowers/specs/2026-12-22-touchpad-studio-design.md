# Touchpad Studio (Windows) — Tasarım Dokümanı

**Tarih:** 2026-12-22  
**Hedef Platform:** Windows 10 / 11 (x64, Windows Precision Touchpad uyumlu dizüstü bilgisayarlar; birincil doğrulama donanımı: **Monster Abra A5 V19.1 / Uniwill `UNIW0001`**)

---

## 1. Amaç ve Neden (Intent & Why)

macOS dizüstü bilgisayarlarda touchpad yalnızca imleç hareket ettiren bir yüzey değil, donanımı ve açık uygulamayı klavyeye uzanmadan yönetmeyi sağlayan akıcı bir kontrol merkezidir. Windows tarafında ise Precision Touchpad standart pencere geçişlerini ve iki parmak kaydırmayı çözse de; ses, ekran parlaklığı, klavye aydınlatması, video ileri/geri sarma ve oyun sırasında touchpad'in akıllıca devre dışı kalması/kısıtlanması gibi günlük akışı hızlandıran bağlam duyarlı kontroller eksiktir.

Bu projenin amacı:
1. Standart Windows touchpad etkileşimlerini (imleç, 2 parmak kaydırma/yakınlaştırma, 3-4 parmak pencere ve masaüstü geçişleri) **hiç bozmadan**,
2. Ekranda o an ne açık olduğunu milisaniyeler içinde algılayarak (masaüstü, tarayıcıda YouTube / video oynatıcı, tam ekran veya borderless oyun) **aktif profile göre touchpad kenar/köşe davranışlarını değiştiren**,
3. Arka planda oyun veya çalışma performansını etkilemeyecek kadar **düşük bellek (~4–8 MB RAM) ve sıfıra yakın CPU (%0.0 boşta)** tüketen kişisel ve genişletilebilir bir Windows touchpad kontrol sistemi inşa etmektir.

---

## 2. Hedefler, Kapsam Dışı Olanlar ve Karşıt Hedefler

### Hedefler (Goals)
- **Standart Windows Hareketleriyle Uyum:** Touchpad'in orta alanındaki 1, 2, 3 ve 4 parmak standart Windows Precision Touchpad hareketleri doğal haliyle çalışmaya devam edecek.
- **Doğrudan Kenar ve Köşe Kontrolleri (Edge Sliders & Corner Taps):**
  - Ses açma / kısma ve sessize alma (mute)
  - Ekran parlaklığı artırma / azaltma
  - Klavye arka aydınlatması artırma / azaltma (Monster Abra A5 V19.1 `Uniwill / UWACPIDriver` donanım desteği + genel adaptör soyutlaması)
  - Medya / YouTube açıkken videoyu ileri / geri sarma
- **Anlık Bağlam ve Profil Motoru:**
  - **Masaüstü / Genel Profil**
  - **Medya / Tarayıcı Video Profili** (YouTube vb. video sekmeleri ve medya oynatıcılar)
  - **Oyun Profili** (Fullscreen veya borderless oyun algılandığında touchpad'i otomatik kilitleme; kullanıcı isterse oyun içinden geri açabilme; açıldığında yalnızca oyun profilinde izin verilen güvenli bölgeleri çalıştırıp alt kenar kaydırma gibi oyunda istenmeyen hareketleri kapalı tutma)
  - Kullanıcı tanımlı ek uygulama profilleri oluşturabilme
- **macOS Tarzı Odak Çalmayan Mini HUD (OSD):** Ses, parlaklık, klavye ışığı, video sarma veya touchpad kilit durumu değiştiğinde ekranda beliren, pencere odağını çalmayan ve tıklamaları arkaya geçiren hafif gösterge.
- **Talep Üzerine Açılan Görsel Kontrol Paneli:** Sistem tepsisinden (tray) açıldığında touchpad bölgelerini, hassasiyeti ve profilleri görsel olarak düzenleme imkânı sunan; kapatıldığında ise **RAM'den tamamen silinen** modern ayar arayüzü.
- **Genişletilebilir Hareket Mimarisi:** İlk sürümde tek hamlelik kenar kaydırmaları ve köşe dokunuşları aktif olacak; ancak kural ve hareket tanıma motoru ileride **"tut-kaydır" (Hold + Slide)** ve özel çoklu parmak kombinasyonlarını yeni bir mimari değişikliğe gerek kalmadan ekleyebilecek soyutlamayla kurulacak.
- **Veriye Dayalı Nokta Atışı Kalibrasyon (Ezbere Eşik Yok):** Kenar genişlikleri, ölü bölgeler (bezel offset), `Confidence` davranışı ve kaydırma adımları tahmine göre yazılmayacak; önce geçici bir kayıt aracıyla (`touchpad-probe.exe`) **Sol, Üst, Sağ ve Alt** kenarların her biri ayrı ayrı gerçek kullanımda loglanacak ve motor bu ham verilerin analizine göre nokta atışı kalibre edilecek.

### Kapsam Dışı (Non-Goals — İlk Sürüm)
- Windows'un yerleşik imleç ivmelenmesi (pointer physics) veya iki parmak sayfa kaydırma ataletini (scroll inertia) sürücü seviyesinde yeniden yazmak.
- Bulut senkronizasyonu, kullanıcı hesabı veya telemetri.
- Dokunmatik ekran (touchscreen) veya harici grafik tablet desteği (yalnızca Precision Touchpad hedeflenir).

### Karşıt Hedefler (Anti-Goals — Teknik Olarak Çalışsa Bile Başarısızlık Sayılacaklar)
- **Arka planda yüksek kaynak tüketimi:** Arka plan servisinin Electron/Chromium gibi sürekli açık bir tarayıcı motoru tutarak 100+ MB RAM tüketmesi veya sürekli polling yaparak CPU uyandırması.
- **Oyun ve Anti-Cheat çakışması:** İmzasız çekirdek sürücüsü (kernel filter driver) yükleyerek veya oyun süreçlerine DLL enjekte ederek PunkBuster / Vanguard / EAC gibi anti-cheat sistemlerini tetiklemek ya da tam ekran oyunda HUD yüzünden FPS düşürmek / oyunu alta atmak (`Alt+Tab` etkisi).
- **Harici fareyi bozmak:** Touchpad kilitlendiğinde veya kenar kaydırması sırasında imleç sabitlendiğinde kullanıcının harici oyun faresinin (örn. `Razer DeathAdder V2 X HyperSpeed`) hareketinin veya tıklamalarının etkilenmesi.
- **Temel ayarlar için zahmetli hareket zorunluluğu:** Ses, parlaklık veya video sarma gibi sık kullanılan kontroller için kullanıcıyı çok adımlı zorlayıcı kombinasyonlara mecbur bırakmak.
- **Ezbere / Tahmini Bölge ve Hassasiyet Değerleri:** Fiziksel touchpad'in gerçek ham koordinat sınırlarını, çerçeve boşluklarını ve parmak temas izlerini loglayıp ölçmeden rastgele yüzde/eşik değerleriyle hareket motoru yazmak.

---

## 3. Kısıtlar (Constraints)

1. **Kaynak Bütçesi:**
   - Arka plan servisi (`touchpad-daemon`): Boşta **< 10 MB Working Set RAM**, parmak dokunuşu ve pencere değişimi yokken **%0.0 CPU** (tamamen bloklayıcı Win32 mesaj döngüsü `GetMessageW` ve işletim sistemi olay kancaları).
   - Görsel Kontrol Paneli (`touchpad-studio`): Yalnızca ayar penceresi açıkken çalışır; pencere kapatıldığında süreç sonlanır (`0 MB` kalıcı bellek yükü).
2. **Kullanıcı Katmanı (User-Mode Only):** Kernel sürücüsü yazılmayacak. Tüm okuma ve filtreleme işlemleri standart Win32 kullanıcı katmanı API'leri (`WM_INPUT`, `SetWinEventHook`, `WH_MOUSE_LL`, COM/WMI) ile yapılacak.
3. **Donanım Gerçekliği (Monster Abra A5 V19.1):**
   - Touchpad: `HID\UNIW0001&COL02` (`UsagePage = 0x0D` Digitizer, `Usage = 0x05` Touch Pad — Windows Precision Touchpad).
   - Ekran Parlaklığı: `root\WMI` -> `WmiMonitorBrightness` / `WmiMonitorBrightnessMethods`.
   - Klavye Işığı: Windows'ta evrensel bir API bulunmadığından sistemdeki `UWACPIDriver` / `root\WMI` (`AcpiTest_MULong` ve `HKLM\SOFTWARE\OEM\GamingCenter2\RGBKeyboard`) üzerinden çalışan **Uniwill/Monster Sağlayıcısı** yazılacak; diğer cihazlarda hata vermeden devre dışı kalan veya Windows 11 `LampArray` API'sine düşen bir `KeyboardBacklightProvider` arayüzü arkasına konulacak.
4. **Yetki ve UIPI (User Interface Privilege Isolation) Kısıtı:**
   - Yönetici (Administrator) olarak çalışan oyunlarda düşük yetkili bir sürecin `WH_MOUSE_LL` kancası Windows UIPI tarafından atlanır ve `root\WMI\AcpiTest_MULong` çağrıları yetki isteyebilir. Bu nedenle arka plan servisi Windows Görev Zamanlayıcı (Task Scheduler) üzerinden oturum açılışında UAC penceresi çıkarmadan yüksek yetkiyle (veya geliştirme/taşınabilir modda standart kullanıcı olarak çalışıp yetki gerektiren özellikleri arayüzde bildirerek) çalışacak şekilde tasarlanacaktır.

---

## 4. Değerlendirilen Yaklaşımlar ve Seçim (Approaches)

| Yaklaşım | Özet | Artıları | Eksileri | Karar |
|---|---|---|---|---|
| **1. İki Katmanlı Hibrit: Saf Rust Çekirdek Servisi + Talep Üzerine Açılan WebView2 Paneli** | 7/24 çalışan motor ve mini HUD saf Rust + Win32 ile yazılır; görsel kontrol paneli ayrı bir WebView2 süreci olarak sadece açıldığında çalışır. | Arka planda ~4–8 MB RAM ve %0 CPU; ayarlar kapatılınca 0 MB UI yükü; çok şık ve esnek interaktif touchpad bölge editörü. | Servis ile ayar arayüzü arasında yerel IPC (Named Pipe) ve ortak JSON şeması gerektirir. | **SEÇİLDİ** |
| **2. Tek Süreçli Saf Native Rust (`egui` / Native GPU UI)** | Hem motor hem ayar ekranı WebView olmadan tek Rust `.exe` içinde çizilir. | Tek küçük dosya, sıfır WebView bağımlılığı, düşük RAM. | Görsel touchpad haritasını ve modern macOS/Win11 estetiğini cilalamak daha zahmetli ve görsel olarak daha kısıtlı. | Elendi |
| **3. C# / .NET 8 Tek Çatı (`Win32 P/Invoke + WPF`)** | Tüm motor ve arayüz .NET 8 üzerinde tek dilde geliştirilir. | Hızlı geliştirme, kolay WMI/COM erişimi. | .NET runtime ve GC nedeniyle arka planda sürekli ~30–45 MB RAM tüketimi. | Elendi |

*(Not: Sürekli açık kalan Electron/Chromium tabanlı yaklaşımlar 200+ MB RAM tüketimi nedeniyle; çekirdek sürücüsü yaklaşımları ise anti-cheat riski nedeniyle değerlendirme dışı bırakılmıştır.)*

---

## 5. Sistem Mimarisi ve Kararlaştırılan Tasarım

```mermaid
flowchart LR
    subgraph OS["Windows İşletim Sistemi & Donanım"]
        PTP["Precision Touchpad (WM_INPUT HID 0x0D/0x05)"]
        EXT["Harici Fare (Razer vb.)"]
        WIN["Aktif Pencere Olayları (SetWinEventHook)"]
        HW["CoreAudio / WMI Parlaklık / Uniwill Klavye Işığı / SendInput"]
    end

    subgraph Daemon["touchpad-daemon.exe (7/24 Saf Rust, ~4-8 MB RAM)"]
        RAW["Ham Dokunma Okuyucu & Harici Fare Ayırıcı"]
        CTX["Anlık Bağlam & Profil Seçici"]
        ENG["Genişletilebilir Hareket & Bölge Motoru"]
        LOCK["İmleç/Tıklama Kilidi (Yalnızca Touchpad)"]
        ACT["Donanım & Medya Aksiyon Yöneticisi"]
        HUD["Native Win32 Katmanlı Mini HUD"]
        TRAY["Sistem Tepsisi (Tray) & Named Pipe Sunucusu"]
    end

    subgraph Studio["touchpad-studio.exe (Sadece Açıkken Çalışan WebView2)"]
        UI["Görsel Touchpad Bölge Editörü, Canlı Parmak Önizleme & Profil Kuralları"]
    end

    PTP --> RAW
    EXT --> LOCK
    WIN --> CTX
    CTX --> ENG
    RAW --> ENG
    ENG --> LOCK
    ENG --> ACT
    ACT --> HW
    ACT --> HUD
    TRAY <-->|"Named Pipe IPC + config.json"| UI
    RAW -.->|"Ayarlar açıkken canlı X/Y akışı"| UI
```

### 5.0. Aşama 0 — Geçici Kenar Kayıt ve Veri Toplama Aracı (`touchpad-probe.exe`)
Asıl `touchpad-daemon` hareket motoru yazılmadan önce, donanımın (`HID\UNIW0001&COL02`) gerçek davranışını ölçmek için **geçici ve bağımsız bir `touchpad-probe.exe`** oluşturulacaktır:

1. **4 Kenar İçin Ayrı Ayrı Kayıt Akışı:**
   - Araç yalnızca veri toplama ve loglama işlevi görür; sırasıyla şu dört oturumu ayrı ayrı kaydeder:
     1. **Sol Edge (`left_edge`)** — kullanıcının doğal sol kenar kaydırmaları
     2. **Üst Edge (`top_edge`)** — kullanıcının doğal üst kenar kaydırmaları
     3. **Sağ Edge (`right_edge`)** — kullanıcının doğal sağ kenar kaydırmaları
     4. **Alt Edge (`bottom_edge`)** — kullanıcının doğal alt kenar kaydırmaları
2. **Loglanacak Ham Veriler (`JSONL` formatında):**
   - Cihazın HID Descriptor üst verisi: `LogicalMin`, `LogicalMax`, `PhysicalMin`, `PhysicalMax`, rapor boyutu ve desteklenen HID Usage alanları.
   - Her `WM_INPUT` paketi için yüksek çözünürlüklü zaman damgası (`QueryPerformanceCounter` / µs), `ContactCount`, `ContactId`, ham `X` ve `Y`, `TipSwitch`, `Confidence` (donanımın kenarlarda parmağı avuç içi sanıp `Confidence=0` gönderip göndermediğini görmek için kritik) ve eşzamanlı imleç koordinatı değişimi.
3. **Veriden Nokta Atışı Motor Kalibrasyonu:**
   - Kaydedilen 4 ayrı log dosyası analiz edilerek; fiziksel çerçeveye (bezel) en yakın ulaşılabilen gerçek min/max `X-Y` değerleri, her kenarın doğal parmak temas şeridi kalınlığı (sol/sağ ile üst/alt parmak açısı farkları), başlangıç jitter/ölü bölgesi ve ideal adım mesafesi **ampirik olarak** çıkarılacak; `touchpad-daemon` içindeki hareket motoru doğrudan bu gerçek ölçümlere göre kodlanacaktır.
   - Kalibrasyon tamamlanıp ana motor doğrulandıktan sonra bu geçici `.exe` kaldırılacaktır.

### 5.1. İki Süreçli Çalışma Modeli (Ana Uygulama)
1. **`touchpad-daemon.exe` (7/24 Arka Plan Servisi):**
   - WebView2 veya herhangi bir ağır grafik çatısı içermez; yalnızca `Win32` sistem DLL'lerine bağlanır.
   - Sistem tepsisinde (System Tray) ikon gösterir: hızlı durum görüntüleme (aktif profil adı, touchpad açık/kilitli), "Touchpad Kilitle / Aç", "Kontrol Panelini Aç", "Başlangıçta Çalıştır" ve "Çıkış".
   - `%APPDATA%\TouchpadStudio\config.json` dosyasını bellekte tutar.
2. **`touchpad-studio.exe` (Görsel Kontrol Paneli):**
   - Tray menüsünden açıldığında veya tray ikonuna çift tıklandığında başlatılır (zaten açıksa öne getirilir).
   - Windows'ta yerleşik bulunan Edge WebView2 çalışma zamanını kullanır.
   - `\\.\pipe\TouchpadStudioIPC` Named Pipe üzerinden `touchpad-daemon` ile konuşur:
     - Yapılandırma değişikliklerini kaydettiğinde daemon profilleri yeniden başlatmaya gerek kalmadan anında (`< 1 ms`) bellekte günceller.
     - Pencere açıkken daemon ham parmak koordinatlarını pipe üzerinden arayüze aktarır; böylece kullanıcı kenar genişliklerini ayarlarken parmağının touchpad'in neresine bastığını ekrandaki sanal touchpad üzerinde canlı olarak görür.
   - Kullanıcı pencereyi kapattığında `touchpad-studio.exe` tamamen kapanır (`ExitProcess`); bellekte sıfır iz kalır.

### 5.2. Ham Touchpad Okuma, Dinamik İmleç Sabitleme ve İşletim Sistemi Seviyesi Oyun Kilidi
- **Ham Veri (`WM_INPUT`):**
  - Gizli bir mesaj penceresi `UsagePage = 0x0D` (Digitizer), `Usage = 0x05` (Touch Pad) için `RIDEV_INPUTSINK` ile kayıt olur.
  - Cihazın HID Report Descriptor'ı dinamik olarak çözümlenerek her dokunma karesinde: `ContactCount`, her parmak için `ContactId`, `TipSwitch` (basılı/kalktı), `Confidence` (avuç içi reddi için donanım güven bayrağı) ve `X`, `Y` koordinatları `[0.0, 1.0]` aralığına normalize edilir.
- **Kenar Hareketi Sırasında Dinamik İmleç Sabitleme (`[Tasarım Tercihi]`):**
  - `WH_MOUSE_LL` kancası **arka planda sürekli takılı tutulmaz** (normal kullanımda ve oyunlarda 1000Hz harici fare üzerinde sıfır kanca maliyeti).
  - Kanca yalnızca parmak aktif bir kenar/köşe bölgesine basıp hareketi başlattığı an (~0.5–1 saniyelik temas süresince) geçici olarak kurulur ve parmak kalktığı anda kaldırılır (`UnhookWindowsHookEx`).
  - Bu kısa kenar kaydırması esnasında `WM_INPUT` (`UsagePage = 0x01, Usage = 0x02`) üzerinden fiziksel bir harici fareden (`hDevice != NULL`, örn. `Razer DeathAdder V2 X HyperSpeed`) aynı anda hareket veya tıklama algılanırsa, yapay fare olayı (`SendInput`) üretmek yerine kenar imleç kilidi anında serbest bırakılır (harici fareye öncelik verilir; böylece hem fare ivmelenmesi bozulmaz hem de anti-cheat riskli sentetik fare enjeksiyonu hiç yapılmaz).
- **Oyun Modunda Gerçek Touchpad Kapatma (`[Tasarım Tercihi]`):**
  - Oyun kilidi için `WH_MOUSE_LL` kullanılmaz (çünkü kullanıcı katmanı fare kancası FPS oyunlarındaki `WM_INPUT` kamera kaymalarını ve Windows'un 3-4 parmak masaüstü geçişlerini engelleyemez).
  - Bunun yerine oyun algılandığında Windows Precision Touchpad doğrudan **işletim sistemi seviyesinde** kapatılır (Windows yerleşik Precision Touchpad durum geçişi `Win+Ctrl+F24` / `HKCU\Software\Microsoft\Windows\CurrentVersion\PrecisionTouchPad\Status\Enabled` doğrulaması). Bu sayede oyun sırasında hiçbir fare kancası çalışmaz (`%0.0 CPU`), FPS oyunlarında `WM_INPUT` kamera sapması ve 3-4 parmak `Alt+Tab` kazaları `%100` engellenir ve harici fare sıfır gecikmeyle çalışır.
  - **Önceki Durumu Koruma ve Kurtarma (Recovery Guard):** Daemon, oyuna girmeden önce touchpad'in zaten kullanıcı tarafından kapalı olup olmadığını (`previous_enabled_state`) kaydeder. Oyundan çıkıldığında, uygulama kapatıldığında veya beklenmedik bir kapanma sonrası bir sonraki açılışta touchpad güvenli biçimde oyun öncesi durumuna döndürülür.

### 5.3. Genişletilebilir Hareket ve Bölge Motoru
Touchpad yüzeyi `[0.0, 1.0] x [0.0, 1.0]` normalize koordinat sistemiyle modellenir:

1. **İlk Sürümde Aktif Tetikleyiciler:**
   - **Kenar Kaydırıcı (`EdgeSlider`):**
     - Bölgeler: `Sol Kenar` (dikey), `Sağ Kenar` (dikey), `Üst Kenar` (yatay), `Alt Kenar` (yatay).
     - Her bölgenin varsayılan şerit koordinat sınırları (`min/max X-Y`), başlangıç aktivasyon eşiği, `Confidence` filtresi ve adım hassasiyeti (`step_delta`) **Aşama 0 (`touchpad-probe.exe`) loglarından çıkan gerçek ölçümlerle** ayrı ayrı belirlenecek; ayrıca Kontrol Panelinden ince ayar yapılabilecektir.
     - **Davranış:** Tek parmak doğrudan kenar bölgesinin içine basar (`Confidence == true`) ve kenar ekseni boyunca kayarsa kaydırıcı kilitlenir; parmak kaldırılmadan yukarı/aşağı (veya sağa/sola) hareket ettirildikçe sürekli ve akıcı şekilde aksiyon üretir. Parmak kenardan başlayıp hemen merkeze doğru çıkarsa normal imleç hareketine bırakılır.
   - **Köşe Dokunuşu (`CornerTap`):**
     - Bölgeler: `Sol-Üst`, `Sağ-Üst`, `Sol-Alt`, `Sağ-Alt`.
     - Tek, çift veya üçlü hızlı dokunuş (`tap_count: 1 | 2 | 3`). Kısa temas süresi ve minimum kayma şartıyla tetiklenir (örn. Sağ-Üst tek dokunuş = Ses Kapat/Aç).
2. **Merkez Güvenli Bölge:**
   - Kenar/köşe bölgelerinin dışında başlayan tek parmak hareketleri ile 2, 3 ve 4 parmak hareketlerine müdahale edilmez; Windows Precision Touchpad bunları kendi doğal akışıyla işler.
3. **İleriye Dönük Genişleme Yuvası (`TriggerRule` Soyutlaması):**
   - Motor içindeki durum makinesi tek bir `GestureRecognizer` trait/enum hattı üzerinden çalışır. Şema ve motor; ileride eklenecek `HoldAndSlide` (bir parmak sabit + ikinci parmak kaydırma) ve `MultiFingerZoneSwipe` tetikleyicilerini aynı `Action` katmanına bağlayacak şekilde yapılandırılır.

### 5.4. Sıfır Gecikmeli Bağlam Algılama ve Profiller
Polling (sürekli tarama) **kullanılmaz**. Windows `SetWinEventHook` ile şu üç olay dinlenir:
- `EVENT_SYSTEM_FOREGROUND`: Aktif pencere değiştiğinde anında tetiklenir.
- `EVENT_OBJECT_NAMECHANGE`: Aktif pencerenin başlığı değiştiğinde tetiklenir (örneğin Chrome/Edge içinde normal bir sekmeden `"... - YouTube"` sekmesine geçildiği milisaniyede yakalanır).
- `EVENT_OBJECT_LOCATIONCHANGE`: Aktif pencere tam ekrana / borderless tam ekrana geçtiğinde veya küçüldüğünde tetiklenir.

#### Varsayılan Profil Öncelik Sırası (Yukarıdan Aşağıya)

1. **Oyun Profili (`Game` — En Yüksek Öncelik)**
   - **Eşleşme Kuralları:**
     - Kullanıcının oyun listesine eklediği `.exe` veya klasör yolları (örn. `Steam\steamapps\common\*`, `Epic Games\*`, `XboxGames\*`), **VEYA**
     - **Otomatik Fullscreen / Borderless Oyun Algılama:** Aktif pencere bulunduğu monitörün tam boyutunu kaplıyorsa (`fullscreen` veya `borderless`), Windows kabuk bileşeni (`explorer.exe`, `ShellExperienceHost` vb.) değilse ve tarayıcı / medya oynatıcı / üretkenlik istisna listesinde yer almıyorsa oyun olarak sınıflandırılır. (Arayüzden tek tıkla "Bu uygulamayı oyun say / oyun sayma" kuralı eklenebilir.)
   - **Davranış:**
     - Oyuna geçildiği anda touchpad **işletim sistemi seviyesinde otomatik olarak kapatılır** (hem imleç/Raw Input hem de 3-4 parmak Windows hareketleri tamamen susar).
     - **Oyun İçinde Manuel Açma / Kapatma (`[Tasarım Tercihi]`):** Touchpad tamamen kapatıldığı için oyun içinde geri açma işlemi küresel klavye kısayoluyla (varsayılan `Ctrl+Alt+T`, özelleştirilebilir) **veya** dizüstü bilgisayarın kendi yerleşik `Fn` touchpad açma/kapama tuşuyla yapılır. Daemon, `HKCU\Software\Microsoft\Windows\CurrentVersion\PrecisionTouchPad\Status` anahtarını sıfır CPU tüketen `RegNotifyChangeKeyValue` ile izler; böylece `Fn` tuşuyla açılsa bile anında haberdar olur.
     - **Oyun İçinde Açık Haldeki Kısıtlı Mod:** Touchpad oyun sırasında manuel açıldığında Masaüstü profiline dönmez; **Oyun Profili (Açık)** kuralları uygulanır:
       - Orta alan (normal imleç) çalışır.
       - **Alt kenar, sol kenar ve üst kenar kaydırmaları kapalıdır** (yanlışlıkla masaüstü geçişi veya parlaklık değişimi olmaz).
       - Yalnızca oyun profilinde açık bırakılan güvenli aksiyonlar çalışır (varsayılan: `Sağ-Üst Köşe = Ses Kapat/Aç (Mute)` ve isteğe bağlı `Sağ Kenar = Ses`).
     - Oyundan başka bir pencereye (`Alt+Tab` veya masaüstü) geçildiği anda touchpad oyun öncesi durumuna (`previous_enabled_state`) döndürülür ve yeni pencerenin profiline geçilir.

2. **Kullanıcı Tanımlı Özel Uygulama Profilleri (`Custom`)**
   - Belirli `.exe` adı ve/veya pencere başlığı deseniyle eşleşen özel profiller.

3. **Medya / Video Profili (`Media`)**
   - **Eşleşme Kuralları:**
     - Yerel video oynatıcılar (`vlc.exe`, `mpv.exe`, `PotPlayerMini64.exe`, `Microsoft.Media.Player.exe` vb.), **VEYA**
     - Desteklenen tarayıcılarda (`chrome.exe`, `msedge.exe`, `brave.exe`, `firefox.exe`, `opera.exe` vb.) pencere başlığı video platformu desenleriyle eşleştiğinde (varsayılan: `YouTube`, `Netflix`, `Twitch`, `Prime Video`, `Disney+` — arayüzden düzenlenebilir).
   - **Varsayılan Bölge Haritası:**
     - `Sağ Kenar (Yukarı/Aşağı)`: Sistem Sesi Artır / Azalt
     - `Sağ-Üst Köşe (Tek Dokunuş)`: Sesi Kapat / Aç (Mute)
     - `Sol Kenar (Yukarı/Aşağı)`: Ekran Parlaklığı Artır / Azalt
     - `Üst Kenar (Sağa/Sola)`: Klavye Işığı Artır / Azalt
     - `Alt Kenar (Sağa/Sola)`: **Videoyu İleri / Geri Sar** (varsayılan olarak `Sağ Ok` / `Sol Ok` tuşu gönderir; YouTube için isteğe bağlı `L` / `J` veya özel kısayol seçilebilir).

4. **Masaüstü / Genel Profil (`Desktop` — Varsayılan)**
   - Hiçbir üst profil eşleşmediğinde aktiftir.
   - **Varsayılan Bölge Haritası:**
     - `Sağ Kenar (Yukarı/Aşağı)`: Sistem Sesi Artır / Azalt
     - `Sağ-Üst Köşe (Tek Dokunuş)`: Sesi Kapat / Aç (Mute)
     - `Sol Kenar (Yukarı/Aşağı)`: Ekran Parlaklığı Artır / Azalt
     - `Üst Kenar (Sağa/Sola)`: Klavye Işığı Artır / Azalt
     - `Alt Kenar (Sağa/Sola)`: Sanal Masaüstleri Arası Geçiş (`Ctrl+Win+Sağ/Sol`) veya kullanıcı tanımlı masaüstü aksiyonu (arayüzden değiştirilebilir ya da kapatılabilir).

### 5.5. Donanım ve Sistem Aksiyon Adaptörleri
- **Ses (`CoreAudio`):** Windows `IMMDeviceEnumerator` + `IAudioEndpointVolume` COM arayüzü ile doğrudan yüzdelik ses okuma/yazma (varsayılan adım `%2`) ve anlık Mute aç/kapa. Windows'un kendi kaba medya OSD'sini tetiklemez; kendi mini HUD'umuzu gösterir.
- **Ekran Parlaklığı (`WMI`):** `root\WMI` `WmiMonitorBrightness` ve `WmiMonitorBrightnessMethods::WmiSetBrightness` ile doğrudan yüzdelik kontrol (varsayılan adım `%5`).
- **Klavye Aydınlatması (`KeyboardBacklightProvider`):**
  - **Birincil (Monster / Uniwill Sağlayıcısı):** `root\WMI` `AcpiTest_MULong` (`GetSetULong`) ve `HKLM\SOFTWARE\OEM\GamingCenter2\RGBKeyboard` kademeleri (`0..4` / parlaklık seviyesi) üzerinden doğrudan kontrol. İlk çalıştırmada güvenli okuma testi yapar.
  - **Yedek Sağlayıcı:** Windows 11 Dynamic Lighting (`LampArray`) veya devre dışı durumu (desteklenmeyen farklı bir bilgisayarda çökmeden yalnızca o aksiyonu pasif işaretler).
- **Klavye / Medya Girişi (`SendInput`):** Video ileri/geri sarma, masaüstü geçişi ve kullanıcı tanımlı kısayol kombinasyonları için düşük gecikmeli `SendInput`.

### 5.6. macOS Tarzı Mini HUD ve Görsel Kontrol Paneli
- **Mini HUD (Daemon İçinde Native Win32):**
  - Ekranın alt-orta kısmında (görev çubuğunun biraz üzerinde), yuvarlatılmış koyu yarı saydam kapsül görünümünde.
  - `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE` bayraklarıyla açılır: **asla aktif pencerenin odağını çalmaz**, fare tıklamaları içinden arkadaki pencereye geçer, son işlemden ~1.2 saniye sonra yumuşakça kaybolur.
  - **Oyun Güvenliği:** Tam ekran / borderless oyun aktifken sürekli bar göstergeleri bastırılır; yalnızca touchpad kilit açma/kapama geçişinde (borderless pencerede güvenli katmanda veya isteğe bağlı kısa sesli geri bildirimle) oyunu bozmadan durum bildirilir.
- **Görsel Kontrol Paneli (`touchpad-studio.exe`):**
  - **Profil Seçici & Kural Editörü:** `Masaüstü`, `Medya`, `Oyun` ve `+ Yeni Profil` sekmeleri; hangi uygulama veya pencere başlığında hangi profilin devreye gireceğini ve oyun istisna listesini yönetme.
  - **İnteraktif Touchpad Haritası:** Ekranda touchpad'in görsel şeması; sol/sağ/üst/alt kenar şeritlerine ve köşelere tıklayarak aksiyon atama, kenar genişliğini ve kaydırma hassasiyetini sürgüyle (slider) ayarlama ve parmağı touchpad'e koyduğunda sanal yüzey üzerinde **canlı temas noktası önizlemesi** görme.
  - **Genel Ayarlar:** Oyun kilidi açma kısayolu, HUD konumu/açık-kapalı durumu, Windows başlangıcında otomatik çalışma.

---

## 6. Uygulayıcıya Bırakılan Teknik Kararlar (Left to the Builder)

Aşağıdaki iç uygulama detayları, yukarıdaki hedefleri ve kaynak bütçesini koruduğu sürece geliştiriciye bırakılmıştır:
- Kullanılacak spesifik Rust crate sürümleri (örn. `windows` crate modülleri, WebView2 için `wry`/`tao` veya doğrudan hafif `webview2-com` sarmalayıcısı).
- Native HUD çizim tekniği (Direct2D veya 32-bit Per-Pixel Alpha GDI DIB + `UpdateLayeredWindow`).
- Named Pipe üzerindeki JSON-RPC / mesaj çerçeveleme formatı ve `config.json` serileştirme detayları.
- Monster Abra A5 V19.1 üzerinde `AcpiTest_MULong` klavye ışığı EC komut kodunun güvenli keşif/doğrulama testi ve varsa `GCUService` ile durum senkronizasyonu detayı.
- Kontrol Paneli arayüzünün renk paleti, ikon seti ve HTML/CSS düzen detayları (temiz, modern, koyu tema öncelikli masaüstü görünümü).
