# Solis

Windows 11 görev çubuğunun yerine geçen, düzenini tamamen senin kurduğun bir bar. Rust, [Slint](https://slint.dev) ve Microsoft'un `windows` kütüphanesiyle yazıldı.

- Açık pencereler, klasörler, sabitlenen uygulamalar ve 100'den fazla widget
- Windows'un kendi çubuğunu sevenler için klasik düzen: tek parça bar, ortada başlat, arama ve uygulamalar
- Arama ve uygulama ekranı, hızlı ayarlar, pencere değiştirici, ada ve paneli
- Ada panelinin başı günün ufku: güneş ya da ay yolunda ilerler, saat onunla birlikte yürür
- Kullanıma göre profiller, pencere düzenleri, simge üstünde canlı önizleme
- Dikkat isteyen uygulamanın simgesi renklenir, indirme ve kopyalama yüzdesi simgenin altında dolar
- Sağ tıkta uygulamanın son dosyaları ve kendi kısayolları. Windows'un tuttuğu listeden yalnızca menü açılırken okunur, hiçbir yere yazılmaz
- İstenirse bir pencere ekranı kaplayınca gizlenir, fare kenara gelince geri döner
- Dosya rafı, hazır metinler, renk seçici ve ekrandan yazı kopyalama
- Bar altta, üstte, solda ya da sağda durur; uygulamalar ortada, Windows 10'daki gibi en solda ya da sağda olur. Birden çok ekranda her ekranın kendi barı olur
- Dosyayı bardaki bir uygulamanın üstüne bırakınca onunla açılır, boş yere bırakınca rafa girer
- Alınan ekran görüntüsü adanın yanına gelir, oradan istenen yere sürüklenir
- `Win+V` ile resimleri de gösteren kopyalama geçmişi. Yalnızca bellekte durur, bar kapanınca silinir; sabitlediklerin (`Ctrl+P` ya da iğne) Windows hesabına bağlı şifrelenip saklanır ve bilgisayar kapanıp açılınca da kalır; parola yöneticilerinin gizli işaretlediği kopyalar alınmaz
- Önizlemesi sürüklenen pencere bırakıldığı yere taşınır
- Türkçe ve İngilizce arayüz, ekran okuyucu etiketleri
- Temalar, vurgu renkleri, köşe ve yüzey seçenekleri. "Cam" temasında arkası görünür, açılan pencerelerde çok hafif bulanıktır; bunun için pencere açılırken ekrana bir kez bakılır, görüntü yalnızca bellekte durur ve pencere kapanınca silinir
- Uygulama kapanınca ya da çökünce Windows'un kendi görev çubuğu geri gelir

## Gizlilik

Solis'in sunucusu yoktur ve hiçbir bilgi toplamaz. Hesap, şifre ya da anahtar istemez. İnternete yalnızca kullandığın widget'lar için, doğrudan kaynağına çıkar: hava durumu Open-Meteo'dan, haberler TRT Haber'den, fiyatlar Yahoo Finance'ten gelir, gecikme ölçümü 1.1.1.1 adresine sorulur. Yeni sürüm yalnızca Düzenle > Davranış'taki "Denetle" düğmesine basınca GitHub'a sorulur.

## Derleme

```powershell
cargo build --release
```

`rust-toolchain.toml` gereken sürümü seçer. Çıkan dosya `target\release\solis.exe`; ilk açılışta kendini `%USERPROFILE%\.solis\bin` altına kopyalar. Ayarlar `%USERPROFILE%\.solis` klasöründeki `config.toml` ve `layout.toml` (klasik düzende `layout-classic.toml`) dosyalarındadır.

## Test

```powershell
cargo test
```

`vendor/softbuffer`, saydam pencereler için değiştirilmiş bir [softbuffer](https://github.com/rust-windowing/softbuffer) kopyasıdır ve kendi lisansını taşır.

Arayüz [Slint](https://slint.dev) ile yapıldı. Lisansı gereği aşağıdaki işaret, programın indirildiği sayfada görünür durmalı:

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev)
