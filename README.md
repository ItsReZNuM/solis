# Solis

Windows 11 görev çubuğunun yerine geçen, düzenini tamamen senin kurduğun bir bar. Rust, [Slint](https://slint.dev) ve Microsoft'un `windows` kütüphanesiyle yazıldı.

- Açık pencereler, klasörler, sabitlenen uygulamalar ve 100'den fazla widget
- Windows'un kendi çubuğunu sevenler için klasik düzen: tek parça bar, ortada başlat, arama ve uygulamalar
- Arama ve uygulama ekranı, hızlı ayarlar, pencere değiştirici, ada ve paneli
- Kullanıma göre profiller, pencere düzenleri, simge üstünde canlı önizleme
- Dosya rafı, hazır metinler, renk seçici ve ekrandan yazı kopyalama
- Temalar, vurgu renkleri, köşe ve yüzey seçenekleri. "Cam" temasında arkası görünür, açılan pencerelerde çok hafif bulanıktır; bunun için pencere açılırken ekrana bir kez bakılır, görüntü yalnızca bellekte durur ve pencere kapanınca silinir
- Yapay zekâ sohbet kartları ve hesap kartları (Gmail, Google Takvim, GitHub, Linear, Stripe, Shopify, YouTube)
- Uygulama kapanınca ya da çökünce Windows'un kendi görev çubuğu geri gelir

## Gizlilik

Solis'in sunucusu yoktur ve hiçbir bilgi toplamaz. Widget'lar doğrudan ilgili servisle konuşur, anahtarlar Windows Kimlik Bilgisi Yöneticisi'nde durur.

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
