# Vanta Deck — Tasarım Özeti

Bu sayfa her tasarım işinden önce okunur: yeni ekran, bileşen, renk, hareket ya da laboratuvar turu. Kuralların ve token'ların kendisi `docs/ARCHITECTURE.md` §4'te ve `src/index.css`'tedir; burada değer yazılmaz, niyet yazılır. Bir karar bu sayfayla çelişirse önce bu sayfa güncellenir.

## Ruh

Kâğıda düşen mürekkep. Vanta Deck sakin bir alettir, oyuncak değildir: oyunları, indirmeleri ve bilgisayarı yönetir, sonra çekilir. Ekranda o an önemli olan şey açıkça görünür, gerisi kâğıdın içinde kaybolur. Karakteri süsten değil, birkaç imza dokunuştan gelir: fırçayla çizilen yükleyici, ensō, mürekkep lekeleri, mühür. Bunlar az olduğu için değerlidir.

Oyun oynarken uygulama yük olmamalı: görünmezken hareket etmez, ekran kartına dokunmaz, sesini kısar.

## İlkeler

1. **Mürekkep az ve yerinde.** Mürekkep yalnızca imza yerlerinde: boş durumlar, yükleyici, oyun durumu işaretleri, logo, açılış ekranı, tepsi panelindeki raf (kapakların durduğu fırça çizgisi; süren iş aynı çizginin üstüne çizilir) ve birkaç vurgu. İş yapan ikonlar lucide'dir; mürekkep bir düğmeyi, menüyü ya da tabloyu süslemez. Koyuluğu beş tondan biridir: koi (en koyu), chū, usu, awai, kasumi (sis gibi). Boş sayfa çizimi oturumda ilk görünüşünde ıslak başlar ve kurur (`InkArt settle`). Mühür ve yırtık kâğıt kenarı yok: denendi, bırakıldı.
2. **Hiçbir şey zıplamaz.** Kip, profil, dil ya da veri değişince yerleşim 0 px kayar. Açılan şey yer açarken yumuşakça açar; görünmez ama tıklanamaz duran "hayalet" durum yoktur: bir seçenek ya vardır ya yoktur.
3. **Renk rol taşır.** Vurgu = eylem ve şu an olan iş. Biten iş renksizdir. Amber yalnızca uyarı, kırmızı yalnızca hatadır; hiçbir veri kategorisi bu ikisini kullanmaz. Ekranda tek birincil eylem olur.
4. **Yazılan yer, basılan yer, bilgi birbirinden ayrılır.** Yazı ya da seçim kutusu durduğu zeminden **dolgusuyla** ayrılır, ince kenarı (≈ 2:1) yardımcıdır. Dolgu temaya ve zemine göre değişir: açık temada kâğıdın üstünde beyaz bir sayfa, kartın üstünde (kart zaten beyaz) karttan bir ton koyu; koyu temada her yerde zeminden bir ton açık. Kenarı odakta ve hatada belirginleşir. İkincil düğme kutudan güçlüdür: açıkta koyu yazılı gri dolgu ve yumuşak kenar, koyuda daha parlak dolgu, kenar yok. Yan yana seçenekler (`Segmented`) yumuşak bir zeminde durur, tek çizgi seçilenindir: iç içe iki yuvarlak çizgi basamaklı görünür. Listenin bir kısmını gizleyen süzgeç vurgu rengini taşır. Etiketin ya dolgusu ya ince kenarı olur, ikisi birden yalnızca düğmenindir (bir durumun rengini taşıyanlar ayrı: uyarı, hata, şu an geçerli). Silmeyi açan düğme sakin durur, üzerine gelince kızarır; asıl silen düğme baştan kırmızıdır.
5. **Rakamlar mono, birimler ve cümleler sakin.** Ölçülen her şeyin (süre, boyut, sıcaklık, hız, sürüm) rakamı JetBrains Mono ve sabit genişlikte durur, değişirken titremez. Birimi (GB, MB/sn, dk, °C) arayüzün yazısıdır ve büyük sayının yanında küçülür (`Figure`); yüzde işareti sayıyla kalır. Yol, sürüm ve dosya adı bütünüyle mono kalır. Cümledeki sayı cümlenin yazı tipinde kalır. İmza yazısı ayrıdır: boş ve hata sayfalarının başlığı Commissioner'la (fırça baskısı gibi genişleyen harf uçları, 20 px) yazılır; gövde ve öteki başlıklar seçilen arayüz yazı tipinde kalır. Açılış ekranının yazısı kullanıcının tasarımıdır, ona dokunulmaz.
6. **Hareket anlam taşıdığında.** Hareket bir şeyin nereden gelip nereye gittiğini söyler; süs için oynamaz. Yalnızca `transform` ve `opacity`, kısa ve yumuşak eğrilerle; sık kullanılan şey (palet, menü) neredeyse hiç oynamaz. Sistemde "animasyonları azalt" açıksa saygı gösterilir.

## Böyle görünmesin

- **Oyuncu RGB ve neon.** Parlayan kenarlar, kırmızı-siyah "agresif" temalar, eğik açılar, karbon fiber dokular, hız çizgileri, yanıp sönen sayaçlar. Vanta bir donanım panelinin "gaming" kostümü değildir; fan ve sıcaklık sayfası da kâğıt dilini korur.
- **Yapay zekâ izleri (kırmızı liste):**
  - mor-indigo varsayılanlar ve ham Tailwind renkleri (`#4f46e5` ve akrabaları);
  - yapay zekâ olmayan işte ✨ (`Sparkles`) ikonu;
  - mor-mavi degrade, degrade başlık, buzlu cam her yerde, ışıma ve parıltı (oyun sayfasının zemin ışığı tek bilinçli istisna);
  - emoji ikon, büyük harfli "eyebrow" başlıklar, her şeyi hap yapmak;
  - kart içinde kart, gerekçesiz bento ızgaraları, birbirinin aynısı üçlü kart sıraları;
  - her bileşene renkli sol kenar çizgisi (var olanlar bilinçli; yenisi eklenmez);
  - tek katmanlı ağır gri gölge;
  - her dosyada farklı yazılmış hareket eğrisi.

## Korunacaklar (kullanıcının kendi tasarımları)

Fırçayla çizilen yükleyici (saat yönünün tersine, 12'den 1:30'a, damlasıyla), dönen yenileme ikonu, ensō, mürekkep çizimleri ve logo kullanıcının kendi tasarımıdır. Bunlar "yapay zekâ izi" sayılmaz; dokunmadan önce sorulur.

## Ses tonu

Kısa, sakin, doğrudan. Kullanıcıya ne olduğunu ve ne yapabileceğini söyler; özür dilemez, abartmaz, ünlem kullanmaz. Teknik ayrıntı istenene dek gizlidir. Türkçe ve İngilizce aynı şeyi söyler; çeviri gibi değil, o dilde yazılmış gibi.

## Laboratuvar kontrol listesi

Laboratuvar görüntüsü kullanıcıya gösterilmeden önce bu listeyle değerlendirilir; zayıf madde önce düzeltilir, sonuç mesajda tek satırla söylenir.

1. **Tek birincil eylem:** ekranda dolu vurgulu tek düğme var. Aynı işi yapan eşit satır ya da kartlarda biri öne çıkarılmaz: hepsi sade kalır.
2. **Hiyerarşi:** göz önce o an önemli olana gidiyor.
3. **Boşluk ritmi:** aynı ilişkideki öğeler aynı aralıkta; sıkışık ya da boşlukta yüzen yer yok.
4. **Mürekkep yalnızca imza yerinde.**
5. **İki temada okunuyor:** Washi (`warm-paper`) ve Shikkoku (`obsidian`) (gerekirse bir koyu ve bir açık palet daha).
6. **Dar pencere ve ölçek:** 931 px (Rahat ölçekte en dar pencere) ve İngilizce metinle taşma, ikinci satıra düşen başlık yok.
7. **0 px kayma:** veri, kip ya da dil değişince hiçbir şey yer değiştirmiyor (gerekirse kare kare ölçülür).
8. **Kontrast:** metin ≥ 4,5:1, anahtar, onay kutusu ve seçili hap ≥ 3:1. Yazı kutusunun kenarı ≈ 2:1'dir, çünkü onu dolgusu ve içindeki yazı ya da ikon da tanıtır; ikonu, yazısı ve görünür etiketi olmayan bir kutu yapılırsa 3:1 ister.
9. **Kırmızı listede hiçbir şey yok.**
10. **Hareket yalnızca `transform` / `opacity`**, eğri ve süre token'lardan.
