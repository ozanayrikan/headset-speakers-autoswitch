<p align="center">
  <img src="docs/logo.svg" width="120" alt="Headset Autoswitch logosu">
</p>

<h1 align="center">Headset Autoswitch</h1>

<p align="center"><strong>Windows'ta sesi kulaklık ile hoparlör arasında otomatik olarak geçirir.</strong></p>

<p align="center">
  Kulaklığı açınca ses oraya geçer; kapatınca ya da çıkarınca hoparlör devralır. Ses ayarlarında tıklamaya gerek kalmaz.<br>
  Kablolu, USB ve Bluetooth her kulaklıkla çalışır; SteelSeries Arctis kablosuz kulaklıkların açık / kapalı durumunu doğrudan okur.<br>
  Ekstralar: HRTF tabanlı sanal 7.1 surround ve sinema modu. SteelSeries GG / Sonar gerekmez.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?style=flat-square" alt="Windows 10 | 11">
  <img src="https://img.shields.io/badge/Rust-2024-B7410E?style=flat-square&logo=rust&logoColor=white" alt="Rust 2024">
  <img src="https://img.shields.io/badge/UI-14%20languages-ff5a1f?style=flat-square" alt="14 arayüz dili">
  <img src="https://img.shields.io/badge/SteelSeries%20GG-not%20required-555?style=flat-square" alt="SteelSeries GG gerekmez">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-2ea44f?style=flat-square" alt="MIT lisansı"></a>
</p>

<p align="center">
  <a href="README.md">English</a> · <b>Türkçe</b>
</p>

<p align="center">
  <img src="docs/screenshot.png" width="460" alt="Headset Autoswitch penceresi">
</p>

---

## Neler yapar

- **Otomatik kulaklık ↔ hoparlör geçişi.** Kulaklık açık: Windows oradan çalar. Kapalı: hoparlör devralır, sonra yine geri döner.
  Her kulaklık çalışır: kablolu ya da USB kulaklığı takmak, Bluetooth kulaklığı bağlamak açık sayılır. SteelSeries Arctis kablosuz
  kulaklıklar doğrudan alıcılarından okunur, kulaklığı açıp kapatman yeter. Hangi cihazın kulaklık, hangisinin hoparlör olduğunu
  uygulamada seçersin; monitör / HDMI çıkışları hiç seçilmez. Sinema modu açıkken de kapalıyken de çalışır.
- **Sanal 7.1 surround.** Headset Autoswitch, *Headset Autoswitch 7.1* adlı bir 7.1 ses cihazı ekler. Oyunlar ve filmler buna çalar; her kanal ölçülmüş
  HRTF'lerle (MIT KEMAR) başının etrafına yerleştirilir ve Sonar'ın ölçülen yanıtına göre ayarlanmıştır.
- **Sinema modu.** Tek düğme. Hafif / Normal / Güçlü, ayrıca **Mesafe** (yakın ↔ uzak) ve **Immersion** (net ↔ ortam). Diyalog ayrıca
  öne çıkarılır (orta kanal ya da stereonun ortası); müzik yükselmeden sesler netleşir. Yaptığın
  ayarlar her seviye için kaydedilir; ↺ düğmesi seviyeyi varsayılanına döndürür. Hoparlörde aynı kaydırıcılar gerçek odanın etrafına
  geniş bir oda ekler (Immersion = ne kadar, Mesafe = hoparlörlerin ne kadar geride duyulduğu) ve kendi ayarlarını ayrı tutar.
- **Stereo, odadaki hoparlörler gibi duyulur.** Stereo filmler, oyunlar ve müzik, Sonar'daki gibi küçük bir odadaki iki sanal ön hoparlörden
  gelir; kafanın içinde kalmaz.
- **GG'siz kulaklık ayarları** (Arctis Nova 5 / 5X, USB üzerinden): sidetone, mikrofon sesi, sessize alma LED'i, otomatik kapanma, ses
  sınırlayıcı ve 10 bantlı donanım EQ'su. Diğer Arctis modellerinde açık/kapalı ve pil görünür.
- **Hafif ve sessiz.** Tek küçük Rust programı, tepsi simgesi, 14 dil, istersen Windows'la başlar. Ses tuşları ve sessize alma her
  zamanki gibi çalışır.

Sinema modu kapalıyken ses hiç dokunulmadan doğrudan cihazına gider. Sinema modu için Headset Autoswitch'in açık kalması gerekir; kapatmak istersen
önce sorar.

## Kurulum

Windows 10 veya 11 (64 bit). Birini seç:

| Yol | Komut / bağlantı |
|---|---|
| **winget** | `winget install ozanayrikan.HeadsetAutoswitch` |
| **Scoop** | `scoop bucket add headset-autoswitch https://github.com/ozanayrikan/headset-speakers-autoswitch`<br>`scoop install headset-autoswitch` |
| **Kurulum dosyası** | [Releases](https://github.com/ozanayrikan/headset-speakers-autoswitch/releases/latest) sayfasından `HeadsetAutoswitch-<sürüm>-Setup.exe`: Başlat menüsü kaydı, isteğe bağlı Windows ile başlatma, yönetici izni istemez |
| **Taşınabilir** | [Releases](https://github.com/ozanayrikan/headset-speakers-autoswitch/releases/latest) sayfasından `HeadsetAutoswitch-<sürüm>-x64.zip`: zip'i aç, `headset-autoswitch.exe`'yi çalıştır |

Kulaklık geçişi hemen çalışır. Sanal 7.1 / sinema modu için uygulamada bir kez **VB-CABLE'ı kur** düğmesine bas (bir kez yönetici
izni ister; aşağıya bak). Exe henüz kod imzalı değil, bu yüzden Windows SmartScreen ilk açılışta uyarabilir: *Ek bilgi* → *Yine de çalıştır*.
WebView2, Windows 11 ve Microsoft Edge ile birlikte gelir.

### Kaynaktan derleme

[Rust](https://rustup.rs) ve MSVC derleme araçları gerekir (Visual Studio Build Tools, "C++ ile masaüstü geliştirme").

```powershell
git clone https://github.com/ozanayrikan/headset-speakers-autoswitch.git
cd headset-speakers-autoswitch
powershell -ExecutionPolicy Bypass -File install.ps1
```

`install.ps1` Headset Autoswitch'i derler, masaüstü ve Başlat menüsü kısayollarını ekler, hemen ve her oturum açılışında tepside başlatır
ve Headset Autoswitch 7.1 cihazını kurar (bir kez yönetici izni ister). VB-CABLE ilk kez kurulduysa Windows'u yeniden başlat.

| Komut | Ne yapar |
|---|---|
| `install.ps1 -NoDevice` | Headset Autoswitch 7.1 cihaz adımı olmadan kurar |
| `uninstall.ps1` | Headset Autoswitch'i kapatır ve kısayolları kaldırır (ayarlar ve VB-CABLE kalır) |
| `cargo build --release` | Yalnızca derler: `target\x86_64-pc-windows-msvc\release\headset-autoswitch.exe` |
| `cargo install headset-autoswitch` | crates.io'dan derleyip exe'yi kurar |

### Headset Autoswitch 7.1 ve VB-CABLE

Windows yeni ses cihazlarını yalnızca Microsoft imzalı sürücülerden yükler; bu yüzden Headset Autoswitch 7.1, VB-Audio Software'in ücretsiz ve Microsoft
imzalı sanal ses sürücüsü **VB-CABLE** üzerinde çalışır. VB-CABLE yoksa uygulamadaki **VB-CABLE'ı kur** düğmesi (ya da `install.ps1`) resmî paketi indirir, SHA-256 değerini ve VB-Audio imzasını
doğrular ve paketi değiştirmeden kurar. Ardından cihaza *Headset Autoswitch 7.1* adını verir. Headset Autoswitch cihazı kendisi 7.1'e ayarlar ve kullanmadığı
VB-CABLE uçlarını gizler (Headset Autoswitch 7.1'i kapatınca geri gelirler).

> **VB-CABLE**: [www.vb-cable.com](https://www.vb-cable.com). VB-CABLE is a donationware, all participations are welcome.
> VB-Audio'nun [başka bir ürünle dağıtım koşullarına](https://vb-audio.com/Services/licensing.htm) göre olduğu gibi (AS IS) kurulur.
> Bireyler için ücretsizdir; **şirket ve kurumlar** kurulum yapıyorsa VB-Audio'dan VB-CABLE lisansı almalıdır.

## Desteklenen kulaklıklar

| Model | Açık/kapalı + pil | Kulaklık ayarları | Test |
|---|---|---|---|
| Arctis Nova 5 / 5X | ✓ | ✓ | Nova 5 gerçek cihazda |
| Nova 3P / 3X Wireless, Arctis 7+, Nova 7 / 7X / 7P / Gen 2, GameBuds, Nova Pro (GameHub, Wireless), Arctis 1 / 7X / 7P Wireless, Arctis 9 | ✓ | henüz yok | henüz değil |
| Arctis 7 / Pro | yalnızca pil ("kapalı" bilgisi vermezler) | henüz yok | henüz değil |
| Diğer kulaklıklar, kablolu ya da USB | çıkışının takılıp çıkarılması açık/kapalı sayılır | — | — |

Model tanımları HeadsetControl projesini izler. Test edilmemiş modellerin sahiplerinden gelecek geri bildirimler çok değerli.

## Ayarlar

Ayarlar, yedekler ve günlük `%LOCALAPPDATA%\HeadsetAutoswitch\` klasöründedir. Sinema ve oda değerlerini `%LOCALAPPDATA%\HeadsetAutoswitch\config.json` içinde
ayarla ([`config.example.json`](config.example.json) örneğine bak):

| Anahtar | Anlamı | Varsayılan |
|---|---|---|
| `speakersName` / `headsetName` | Arayüzde gösterilen adlar (boşsa Windows cihaz adı / algılanan model) | boş |
| `roomRightDb` | Dinleme noktasında sağ hoparlör farkı (dB, ≤ 0) | 0 |
| `roomPeq` | Hoparlör oda EQ'su satırları `[Hz, dB, Q, tür]` | yok |
| `headphoneLevels` | Hafif / Normal / Güçlü: `[mesafe, immersion, sub dB, diyalog dB]` | `[0.8,0.45,1,1]`, `[0.25,0.85,2,2]`, `[0.1,1,4,3]` |
| `speakerLevels` | Hoparlörde Hafif / Normal / Güçlü: `[mesafe, immersion, diyalog dB]` | `[0.3,0.2,1]`, `[0.4,0.4,1.5]`, `[0.55,0.65,2.5]` |

Varsayılanlar nötrdür; kendi odanı ve hoparlörlerini ölçüp doldur.

## Nasıl çalışır

| Parça | Yer |
|---|---|
| USB üzerinden kulaklık durumu ve ayarları | `src/hid.rs` (Arctis alıcıları, HID arayüz 3, usage page 0xFFC0), `src/headset.rs` |
| Çıkış listesi, varsayılan çıkış, denge, 7.1 ayarı, Windows Sonic | `src/winaudio.rs` (Core Audio, `IPolicyConfig`, WinRT) |
| Otomatik geçiş | `src/autoswitch.rs` |
| Headset Autoswitch 7.1 akışı (yakalama, yeniden örnekleme, saat kayması) | `src/vout.rs` |
| Sanal hoparlörler (HRTF evrişimi), oda, EQ, sınırlayıcı | `src/dsp.rs`, HRTF verisi `assets/hrir/kemar48.bin` (`tools/hrir/build_hrir.py` ile üretilir) |
| Sinema modu (seviyeler, çıkış cihazını takip) | `src/standalone.rs` |
| Cihaz kurulumu (yönetici) | `scripts/autoswitch-device.ps1`; `install.ps1` ya da uygulama (`src/setup.rs`) çalıştırır |
| Kurulum dosyası, sürüm derlemeleri, Scoop manifesti | `installer/headset-autoswitch.iss`, `.github/workflows/`, `bucket/headset-autoswitch.json` |
| Arayüz ve yerel API | `assets/index.html`, `src/server.rs` (yalnızca 127.0.0.1; Host, Origin ve `X-Autoswitch-UI` denetimleri) |
| Diller | `src/i18n.rs`, `assets/i18n/<kod>.json` |

`cargo test`; HID paketlerini, ses işlemeyi (her 7.1 kanalının yönü, kırpılma olmaması, gerçek zamandan hızlı çalışma), doğrulamayı ve tüm dil
dosyalarını sınar.

## Bilinen sınırlar

- Yalnızca Arctis Nova 5 gerçek cihazda test edildi.
- USB alıcısı takılı kalan başka markaların kablosuz kulaklıkları (Logitech, Razer, HyperX...) kapatılınca Windows'taki cihazları
  kaybolmaz, bu yüzden kapatıldıkları henüz algılanamıyor. Alıcıyı çıkarmak çalışır. Geri bildirim ve USB kayıtları memnuniyetle.
- Headset Autoswitch 7.1 olmadan sinema modu Windows Sonic'e döner: Mesafe / Immersion ve hoparlör EQ'su olmaz.

## Çeviriler

İngilizce ve Türkçe dışındaki diller makine desteğiyle çevrildi; ana dili konuşanlardan düzeltmeler memnuniyetle karşılanır.
`assets/i18n/en.json` dosyasını düzenle ya da kopyala, yeni dosyaları `src/i18n.rs` içindeki `LOCALES` listesine ekle ve `cargo test` çalıştır.

## Teşekkürler

- Arctis USB komutları için [HeadsetControl](https://github.com/Sapd/HeadsetControl) (burada yeniden yazıldı, kod kopyalanmadı).
- KEMAR HRTF ölçümleri için MIT Media Lab'den Bill Gardner ve Keith Martin (1994).
- VB-Audio Software'in [VB-CABLE](https://www.vb-cable.com) sürücüsü. VB-CABLE is a donationware, all participations are welcome.

## Lisans

[MIT](LICENSE). VB-CABLE bu depoda yer almaz ve kendi lisansına tabidir.

SteelSeries, Arctis, Sonar ve GG, SteelSeries ApS'nin ticari markalarıdır. Headset Autoswitch bağımsız bir projedir; SteelSeries ile bağlantılı değildir,
SteelSeries tarafından onaylanmamış ya da desteklenmemiştir.
