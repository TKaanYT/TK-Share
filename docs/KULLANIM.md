# TK Share

Telefon ekranını Wi-Fi üzerinden bilgisayarda gösterir ve bilgisayardan kontrol ettirir. Kablo gerekmez.

## İlk kurulum (bir kez)

1. `TK-Share_1.1.0_android.apk` dosyasını telefona gönder ve kur (Android 10 ve üstü). Android "bilinmeyen uygulama" izni ister.
2. Bilgisayarda `TK Share.exe` dosyasını aç. Kurulum yok. Windows "bilinmeyen yayıncı" uyarısı verirse: Ek bilgi, Yine de çalıştır.
3. Telefonda uygulamayı aç, **QR kodu tara**'ya dokun ve bilgisayardaki kodu okut.
4. **Paylaşımı başlat**'a dokun ve tüm ekranı paylaşmayı onayla.

Bu kadarı ekranı **görmek** için yeterli. Bilgisayar bu haliyle telefona dokunamaz.

## Bilgisayardan kontrol (istersen, bir kez)

Google Play Protect, indirilen bir uygulamada Erişilebilirlik hizmeti varsa bazı ülkelerde kurulumu engeller. Bilgisayardan dokunmak için bu hizmet gerekir. Bu yüzden ana uygulamada yok, sonradan, senin yazdığın kodla eklenir. Play Protect açık kalır.

Android 11 veya üstü gerekir. Bunu ev ağında yap, ortak Wi-Fi'de yapma. `Kontrol eklentisi` klasörü programın yanında durmalı.

1. Telefon ilk kez bağlanınca kurulum sayfası kendiliğinden açılır, adımlar ekranda yazar. **Yalnızca izle**'ye basarsan bir daha kendiliğinden açılmaz; sonradan pencerenin altındaki **Kur**'a basabilirsin.
2. Telefonda **Kablosuz hata ayıklama**'yı aç, **Eşleme kodu ile cihaz eşle**'ye dokun.
3. Çıkan 6 haneli kodu bilgisayara yaz. Son haneyle kurulum kendiliğinden başlar ve kontrol izni de açılır. Adresi telefon kendisi bildirir. Yine de bulunamazsa ekrandaki adresleri yaz.
4. Telefonda yeniden **Paylaşımı başlat**'a dokun. Bundan sonra kontrol her bağlantıda açıktır, istersen telefondaki uygulamadan kapatırsın.

Bilgisayar eşleşmen silinmez. Kurulum bitince kablosuz hata ayıklama kendiliğinden kapanır. Telefonda kapalı olduğuna bir kez bak. Günlük kullanımda gerekmez.

`TK-Share_1.1.0_android.apk` dosyasını sonradan yeniden kurarsan kontrol kalkar, bu adımları tekrarlaman gerekir.

## Play Protect yine uyarırsa

- **Uygulamayı tara** derse tarat. Google bu uygulamayı daha önce görmediği için sorabilir.
- **Zararlı uygulama** derse kurma ve uyarının ekran görüntüsünü al.
- Play Protect'i kapatma.

## Her gün

Bilgisayarda programı aç, telefonda **Paylaşımı başlat**'a dokun. Kendiliğinden bağlanır.

Kontrol kuruluysa:

| Bilgisayarda | Telefonda |
|---|---|
| Sol tık, sürükle | Dokun, kaydır |
| Tekerlek | Kaydır |
| Sağ tık veya Esc | Geri |
| Orta tık | Ana ekran |
| Klavye, Ctrl+V | Yazı yaz, yapıştır |
| F11 | Tam ekran (çıkmak için yine F11 ya da fareyi ekranın altına götür) |

## Güvenlik

- Telefona yalnızca QR ile eşleştirdiğin **tek bilgisayar** bağlanabilir. Yenisini eşleştirirsen eskisinin erişimi biter.
- Bağlanan bilgisayarın adı, adresi ve süresi telefonda ve bildirimde görünür. Reddedilen denemeler de sayılır.
- İki ekrandaki **güvenlik kodu** aynı olmalı. Farklıysa bağlantıyı kes ve yeniden eşleştir.
- Bağlantı iç içe iki kez şifrelenir (TLS 1.3 ve ayrıca AES-256-GCM). İkinci anahtar QR kodundan gelir ve ağdan hiç geçmez. Bu yüzden ağı dinleyen veya sahte Wi-Fi açan biri görüntüyü çözemez ve bağlanamaz.
- QR kodunun fotoğrafını kimseyle paylaşma. Telefonu kaybedersen bilgisayarda **Bu telefonu unut**'a bas.

## Bilmen gerekenler

- Android her paylaşımda yeniden onay ister. Bu kapatılamaz.
- Banka ve Netflix gibi uygulamalar siyah görünür.
- Telefonu kilitlersen yeni Android sürümleri paylaşımı bitirir.
- Müzik, video ve oyun sesi bilgisayarda da çalar, telefon da çalmaya devam eder. Pencerenin sağ üstündeki hoparlörle kapatırsın. Android ilk seferde ses kaydı izni ister; mikrofon hiç kullanılmaz.
- Aramalar ve sesini paylaşmaya izin vermeyen uygulamalar bilgisayarda duyulmaz.
- Bazı modemlerde ve misafir ağlarında cihazlar birbirini göremez. Telefon bulunamazsa bilgisayarda **Telefon bulunamıyor mu?** bölümüne telefonda yazan adresi gir. Olmazsa misafir ağından çık.
