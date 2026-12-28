<div align="center">

<img src="screenshots/icon.png" width="112" alt="TK Share logosu">

# TK Share

**Android telefonunu Windows bilgisayarında gör ve kontrol et. Wi-Fi üzerinden; kablo, hesap ve bulut yok.**

[![Son sürüm](https://img.shields.io/github/v/release/TKaanYT/TK-Share?label=indir&color=22d3ee)](https://github.com/TKaanYT/TK-Share/releases/latest)
![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Android-blue)
[![İndirme](https://img.shields.io/github/downloads/TKaanYT/TK-Share/total?label=indirme&color=10b981)](https://github.com/TKaanYT/TK-Share/releases)

[English](README.md)

![Telefon ekranı bilgisayarda](screenshots/live.png)

</div>

## Ne yapar?

- Telefonun ekranını bilgisayarda canlı gösterir. İstersen fare ve klavyeyle kontrol de ettirir.
- Yalnızca **tek** bir bilgisayarı kabul eder: QR kodunu okuttuğunu. Hangi bilgisayarın bağlı olduğu telefonda hep görünür.
- Telefonu kendisi bulur, Wi-Fi kesilip gelince yeniden bağlanır.
- Hafiftir: bilgisayar programı Rust ile yazılmış 1,8 MB'lık tek dosyadır, denemelerimizde 60-70 MB bellek kullandı.

## Kurulum

64 bit Windows 11 ve Android 10 veya üstü bir telefon gerekir. İkisi de aynı ağda olmalı. Windows 10 da çalışmalı ama denenmedi.

1. [Son sürümü](https://github.com/TKaanYT/TK-Share/releases/latest) aç.
2. Bilgisayar: `TK-Share_X.Y.Z_windows.zip` dosyasını indir, klasöre çıkar, `TK Share.exe` dosyasını aç. Kurulum yok.
3. Telefon: `TK-Share_X.Y.Z_android.apk` dosyasını indir ve kur.
4. Telefonda **QR kodu tara**'ya dokun, bilgisayardaki kodu okut.
5. **Paylaşımı başlat**'a dokun ve tüm ekranı paylaşmayı onayla.

> Dosyalar ücretli bir sertifikayla imzalı değil. Windows SmartScreen uyarırsa: **Ek bilgi → Yine de çalıştır**. Uygulama yeni olduğu için Google Play Protect taramak isteyebilir. TK Share'i yalnızca bu sayfadan indir ve Play Protect'i açık bırak.

## Bilgisayardan kontrol (isteğe bağlı)

İndirilen uygulama yalnızca ekranı gösterir. Dokunmak ve yazmak için Android'in Erişilebilirlik hizmeti gerekir. Bu yüzden o bölüm ayrıdır ve bir kez, kendin eklersin. Android 11 veya üstü gerekir.

1. Kontrolü olmayan bir telefon ilk kez bağlanınca kurulum sayfası kendiliğinden açılır. Sonradan pencerenin altındaki **Kur**'a da basabilirsin.
2. Telefonda **Geliştirici seçenekleri → Kablosuz hata ayıklama → Eşleme kodu ile cihaz eşle**'yi aç.
3. Çıkan 6 haneli kodu bilgisayara yaz. Bununla bu bilgisayarın telefonu kullanmasına izin verirsin: TK Share kontrollü sürümü kurar, Erişilebilirlik iznini açar ve kablosuz hata ayıklamayı yeniden kapatır.
4. Paylaşımı yeniden başlat. Bundan sonra kontrol her bağlantıda açık olur. İstediğin zaman telefondaki uygulamadan kapatabilirsin.

Bunu ev ağında yap. `Kontrol eklentisi` klasörü `TK Share.exe` dosyasının yanında kalmalı.

| Bilgisayarda | Telefonda |
|---|---|
| Sol tık, sürükle | Dokun, kaydır |
| Tekerlek | Kaydır |
| Sağ tık veya Esc | Geri |
| Orta tık | Ana ekran |
| Klavye, Ctrl+V | Yaz, yapıştır |
| F11 | Tam ekran |

## Güvenlik

- **Eşleştirme:** QR kodu, rastgele 256 bitlik bir sırrı ve bilgisayarın anahtar izini ekrandan kameraya taşır. Sır ağdan hiç geçmez.
- **İki kat şifreleme:** iki tarafın da sabitlenmiş anahtarını kanıtladığı TLS 1.3 ve onun içinde, anahtarları QR sırrından türetilen AES-256-GCM. Wi-Fi'yi dinleyen ya da sahte Wi-Fi açan biri ikisine de sahip değildir.
- **Tek bilgisayar:** yeni bir bilgisayar eşleştirirsen eskisinin erişimi biter. Tanınmayan cihazlar hiçbir şey almadan düşürülür, reddedilen denemeler telefonda sayılır.
- **Söz sende:** Android her paylaşımdan önce sorar, paylaşırken bildirim hep görünür, kontrolü telefondan istediğin an kapatırsın.
- **Yalnızca yerel ağ:** sunucu, hesap ve izleme yok. Ev ağı dışındaki adresler reddedilir.
- İki ekranda da aynı 6 haneli **güvenlik kodu** görünür. Farklıysa bağlantıyı kes ve yeniden eşleştir.

Bu kişisel bir projedir, bağımsız bir güvenlik denetiminden geçmedi. Bir sorun bulursan, çalışan saldırı ayrıntılarını paylaşmadan bir "issue" aç.

## Bilmen gerekenler

- Banka uygulamaları ve Netflix siyah görünür. Bu, Android'in korumasıdır ve öyle kalır.
- Müzik, video ve oyun sesi bilgisayarda da çalar. Aramalar ve buna izin vermeyen uygulamalar hariçtir, telefon da çalmaya devam eder. Android bunun için ses kaydı izni ister; mikrofon hiç kullanılmaz.
- Yeni Android sürümleri, telefonu kilitleyince paylaşımı bitirir.
- Bazı modemler ve misafir ağları cihazları birbirinden ayırır. Telefon bulunamazsa bilgisayarda **Telefon bulunamıyor mu?** bölümüne telefonda yazan adresi gir.

## Kendin derle

[docs/BUILD.md](docs/BUILD.md) (İngilizce). Kullanılan başka projeler: [THIRD-PARTY.md](THIRD-PARTY.md).
