# 2tinyOS

Rust ile sıfırdan yazılmış, çok küçük bir RISC-V işletim sistemi. Açılış dosyası **13.362 bayt**
(Rust 1.101 ile) ve dış kütüphane kullanmıyor. QEMU'da çalışır; gerçek donanımda denenmedi.

Bu boyutun içinde şunlar var:

- kullanıcılar ve dosya izinleri
- zamanlayıcıyla bölünen, bütün işlemci çekirdeklerinde aynı anda çalışan programlar
- sayfa tabloları: her program kendi belleğinde, çekirdekten yalıtılmış çalışır
- ELF yükleyici ve sistem çağrıları
- virtio disk sürücüsü ve basit bir dosya sistemi
- virtio ağ ve rastgele sayı sürücüleri

QEMU ile gelen OpenSBI firmware'i ve diskteki programlar (komut satırı `sh` de bunlardan biri) bu boyuta dahil değil.

## Çalıştırma

macOS ve Homebrew gerekir:

```sh
brew install qemu rustup
./run.sh
```

İlk çalıştırma, gereken Rust sürümünü ve şifreleme kütüphanelerini indirebilir ve `disk.img` adlı diski oluşturur. Dosyaların bu
diskte kalır; silersen onlar da gider. Aynı diskle iki kopya birden çalıştırma, disk bozulabilir.
Eski biçimdeki bir disk kendiliğinden yenisine taşınır; eskisi `disk.img.v3` gibi bir adla yedek olarak kalır.

Sistem, bulduğu bütün RAM'i, işlemci çekirdeklerini ve diski kullanır. Varsayılan 1 GB RAM, bilgisayarın
bütün çekirdekleri ve 1 GB disktir (disk dosyası yalnızca yazılan kadar yer kaplar):

```sh
MEMORY=8G CORES=4 ./run.sh   # 8 MB RAM de yeter
truncate -s 20G disk.img     # sistem kapalıyken diski büyütür
```

Kapatmak için `shutdown` yaz. Sistem takılırsa `Ctrl-A`, ardından `X`.

## Komutlar

Kabuğun kendi komutları:

| Komut | Ne yapar |
|---|---|
| `cd [klasör]`, `pwd` | Klasör değiştirir, yeri gösterir |
| `write <ad> <yazı>` | Dosyaya yazar; yazıda `\|` ve `>` de olabilir |
| `a \| b` | `a` programının çıktısını `b` programına verir: `cat not.txt \| grep elma \| wc -l` |
| `a > ad`, `a >> ad`, `a < ad` | Çıktıyı dosyaya yazar, dosyanın sonuna ekler, girdiyi dosyadan alır |
| `a 2> ad`, `a 2>> ad`, `a 2>&1`, `a >&2` | Hata yazılarını dosyaya yazar, dosyaya ekler, çıktıyla birleştirir; çıktıyı hata yazısı yapar |
| `<program> [parametre] [&]` | Programı çalıştırır (önce `/bin` klasörüne, sonra bulunduğun klasöre bakar); `&` arka planda başlatır |
| `a && b`, `a \|\| b`, `a; b` | `b` yalnızca `a` başarılıysa, başarısızsa, her durumda çalışır |
| `*.txt`, `?`, `[a-c]` | Adı uyan bütün dosyalar: `rm *.txt` |
| `Tab` | Komut ya da dosya adını tamamlar; birden çok olasılık varsa listeler |
| `Ctrl-C` | Çalışan programı, döngüyü ya da yazılan satırı durdurur |
| `↑` `↓` `←` `→`, `Home`, `End`, `Delete` | Önceki komutları getirir, satırın içinde gezer ve düzeltir; geçmiş kapanınca silinir |

Betik, içinde komutlar olan bir metin dosyasıdır; `sh betik` ile, `chmod +x betik` yazdıktan sonra `./betik` ile de çalışır:

```sh
# Kullanım: ./say klasör
if [ ! -d "$1" ]; then echo "klasör yok: $1"; exit 1; fi
toplam=0
for dosya in "$1"/*.txt; do
    satir=$(wc -l < "$dosya")
    toplam=$((toplam + satir))
done
echo "$toplam satır"
```

Dili öbür Unix kabuklarınınkidir: değişkenler (`$ad`, `${ad:-yoksa}`, `$1`, `$#`, `"$@"`, `$?`), `$(komut)`, `$((hesap))`,
`if`, `while`, `until`, `for`, `case`, fonksiyonlar, `test`, `read`, `set`, `shift`, `break`, `continue`, `return`, `exit`, `. dosya`.
`set -e` ilk hatada betiği durdurur, `<<SON` ile `SON` satırı arasındaki yazı komuta girdi olur, `ad=değer komut` değişkeni yalnızca o komuta verir.
Programların ortam değişkeni yoktur: `ad=değer` yalnızca betiklere, fonksiyonlara ve kabuğun kendi komutlarına ulaşır.
Olmayanlar: `( )` alt kabuğu, `export`, `set -u`, `<<<`.

### Kullanıcılar

İlk açılışta parola sorulmaz ve her şeyi yapabilen yönetici (`root`) olursun. `adduser ali` ilk kullanıcıyı ekler; bundan sonra
açılışta ad ve parola sorulur. Her kullanıcının yalnızca kendisinin girebildiği bir klasörü vardır (`/home/ali`, kısaca `~`).

| Komut | Ne yapar |
|---|---|
| `adduser <ad>`, `deluser [-r] <ad>` | Kullanıcı ekler, siler (`-r` klasörüyle birlikte); yalnızca yönetici |
| `passwd [ad]` | Parolayı değiştirir |
| `su [ad]`, `su -c "apt install 2048"` | Başka kullanıcıya geçer ya da onun olarak tek komut çalıştırır; ad yazmazsan yönetici |
| `chmod`, `chown` | `chmod +x betik`, `chmod 600 gizli.txt`, `chmod -R o-rwx belge`, `chown ali a.txt` |
| `whoami`, `id`, `exit` | Kim olduğunu yazar, oturumu kapatır |

Parolalar yalnızca tuzlanmış ve yavaşlatılmış özet (PBKDF2, SHA-256, 600.000 tur) olarak durur; daha az turla saklanmış eski bir parola ilk doğru girişte yenilenir. Unutulan yönetici parolası geri alınamaz.

### Programlar

`/bin` içindeki programlar. `help` hepsini listeler, `help <program>` ne yaptığını, `<program> --help` seçeneklerini gösterir. Tek harfli seçenekler birleşebilir
(`ls -la`), boşluk içeren yazı tırnağa alınır (`grep "iki kelime" not.txt`).

| Program | Seçenekler |
|---|---|
| `sh`, `xargs` | `sh betik [parametre...]`, `sh -c "komutlar"`, `ls \| xargs -n 1 wc` |
| `ps`, `kill`, `mem`, `uptime`, `shutdown` | Görevleri listeler, `kill <no>` birini durdurur, boş bellek, açık kalma süresi, kapatma |
| `strace` | `strace cat a.txt` programın çekirdekten istediklerini gösterir, `2> iz.txt` ile dosyaya; `su` gibi programlar izlenirken sahibinin yetkisini almaz |
| `ls` | `-l -a -h -S -t -r -R -d`; `-l` izin, sahip, boyut ve tarih gösterir |
| `cp`, `mv`, `rm` | `cp -r -n -v`, `mv -n -v`, `rm -r -f -i -v`; `rm -r` içindekileri sormadan siler |
| `mkdir`, `rmdir`, `touch` | `mkdir -p -v`, `rmdir -v`, `touch -c`; `touch` var olan dosyanın tarihini şimdiye alır |
| `find`, `du` | `find <klasör> -name "*.txt" -iname -type f -maxdepth -size +10k -mtime -7 -newer`, `du -s -a -h` |
| `echo`, `tee`, `yes` | `echo -n -e`, `tee -a` |
| `cat`, `less`, `head`, `tail` | `cat -n -b -s -E`, `less -N`, `head -n -c -q`, `tail -n -n +3 -c -q` |
| `grep` | `-i -v -n -c -w -x -o -l -L -r -h -H -E -F -m -A -B -C -e -q` |
| `sed` | `-n -E -i -e`; `s/desen/yeni/gip2`, `d`, `p`, `q`, `=`, `a`, `i`, `c`; adresler `3`, `2,5`, `$`, `/desen/`, `!` |
| `sort`, `uniq` | `sort -n -r -u -f -b -s -c -k -t -o`, `uniq -c -d -u -i` |
| `cut`, `tr`, `paste`, `fold` | `cut -f -d -c -b -s`, `tr -c -d -s` (borusuz kullanımda son parametre dosyadır), `paste -d -s`, `fold -w -s` |
| `diff`, `cmp`, `comm` | `diff -u -q -i -w`, `cmp -l`, `comm -1 -2 -3` |
| `wc`, `nl`, `tac`, `rev`, `strings`, `hex` | `wc -l -w -m -c`, `nl -b -w -s -v`, `strings -n`, `hex -s -n` |
| `base64`, `sha256sum` | `base64 -d -w`, `sha256sum -c` |
| `file`, `stat`, `tree`, `which`, `df` | `file -b`, `tree -a -d -L`, `df -h` |
| `objdump` | `objdump -d /bin/hello` programın RISC-V komutlarını yazar. Kayan noktalı komutlar ve tanınmayanlar `?` görünür; fonksiyon adı yok |
| `xxd`, `readelf` | `xxd -s -l -c -g -u -p`, `xxd a > b` ve değiştirdikten sonra `xxd -r b > a`; `readelf -h -l -S` |
| `join`, `split`, `shuf`, `column`, `fmt`, `expand`, `truncate` | `join -t`, `split -l -b`, `shuf -n -i -e`, `column -s`, `fmt -w`, `expand -t`, `truncate -s` |
| `date`, `cal`, `uname` | `date '+%d.%m.%Y %H:%M'`, `cal 12 2026`, `uname -a` |
| `printf`, `basename`, `dirname`, `od`, `md5sum` | `printf '%-5s %03d\n' elma 7`, `od -A -t -c -j -N`, `md5sum -c` |
| `seq`, `expr`, `factor`, `sleep`, `clear` | `seq -w -s`, `expr "2 * (3 + 4) < 20"`, `sleep 0.5`, `sleep 3m` |
| `edit`, `arp` | Kolay metin düzenleyici, ağ geçidi denetimi |
| `vi` | vim'in temel komutları: `i a I A o O`, `h j k l w b e 0 ^ $ gg G f t`, `d c y` (`dd`, `cw`, `3yy`), `x D C J r p P u ~`, `/ ? n N`, `:w :q :q! :wq :12`. `:s`, `.`, görsel seçim ve renk yok |
| `web` | `web https://example.com` sayfayı gösterir, `web <adres> > ad` yalnızca sayfayı dosyaya yazar |
| `apt` | `apt search [kelime]`, `apt install <ad>`, `apt remove <ad>`, `apt list` |

Denemeler için: `hello`, `primes`, `loop` ve çekirdek belleğine ulaşmaya çalışıp durdurulan `hack`.

## Yeni program eklemek

`user/` klasörüne bir `.rs` dosyası koy; `./run.sh` onu derleyip diskteki `/bin` klasörüne ekler:

```rust
#![no_std]
#![no_main]

mod sys;

fn main(args: &str) {
    println!("merhaba {args}");
}
```

Birden çok parametreyi `sys::words(args)` ayırır. Programların kullanabildiği her şey `user/sys.rs` içinde. `/bin` içinde aynı adlı bir dosya varsa üstüne yazılır.

### Paketler

`apt` bu sistemin kendi paketlerini kurar; Debian ya da Ubuntu paketleri Linux programıdır, burada çalışmaz.
Yeni bir paket için programı `packages/src/` klasörüne koy (içinde `// about: ` ile başlayan bir açıklama
satırı olsun), `./packages.sh` çalıştır ve sonucu `main` dalına gönder. İnen her dosyanın SHA-256 özeti denetlenir.
Başka bir kaynak için `mkdir /apt`, sonra `write /apt/source https://adres/klasör`.

## Kodun düzeni

| Yer | İçerik |
|---|---|
| `src/main.rs`, `linker.ld` | Açılış ve bellekteki yerleşim |
| `src/trap.rs`, `src/task.rs` | Kesmeler, hatalar ve görev değiştirme |
| `src/mem.rs` | Sayfa ayırıcı ve sayfa tabloları |
| `src/syscall.rs`, `src/program.rs` | Sistem çağrıları ve ELF yükleyici |
| `src/virtio.rs` | Disk ve ağ sürücülerinin ortak kısmı |
| `src/disk.rs`, `src/fs.rs`, `src/storage.rs` | Disk ve dosya sistemi |
| `src/net.rs`, `src/random.rs` | Ağ ve rastgele sayı sürücüleri |
| `src/pipe.rs` | Borular |
| `src/console.rs`, `src/keyboard.rs`, `src/sbi.rs` | Kabuğu açık tutar; klavye ve ekran |
| `src/builtins.rs` | Derleyicinin çağırdığı küçük bellek fonksiyonları |
| `src/selftest.rs` | Yalnızca testlerdeki `crash` komutu |
| `user/` | Kullanıcı programları |
| `user/sh.rs`, `user/parser/`, `user/editor/` | Kabuk: komutları çalıştırma, dilini okuma, satır düzenleme |
| `web/` | `web` ve `apt`: TCP/IP, https ve paketler. Kütüphane kullanan tek yer burası (rustls, RustCrypto) |
| `packages/`, `packages.sh` | `apt` ile kurulan programlar ve listeleri |
| `boot/`, `tools/squash.rs`, `build-img.sh` | Çekirdeği (yaklaşık 22 KB) sıkıştırıp kendi kendini açan dosyaya çevirir |
| `tools/mkdisk.rs` | Programları disk dosyasına koyan araç (Mac'te çalışır) |
| `tools/fstest.rs` | Dosya sistemini her yazmada "elektriği keserek" deneyen test (Mac'te çalışır) |

## Test

```sh
./test.sh
```

Sistemi QEMU'da defalarca açar, komut yazar ve yanıtları denetler. Ayrı bir disk kullanır, `disk.img`
dosyasına dokunmaz.

## Sınırlar

- Dosya sayısını ve boyutunu disk, görev sayısını ve program boyutunu bellek sınırlar. Bir görev en az
  yaklaşık 36 KB kaplar.
- Dosya adı, klasörleriyle birlikte en fazla 112 bayt, komut satırı 4 KB. Bir dosya diskte en fazla
  14 parçaya bölünebilir.
- Sistem ya da bilgisayar bir yazmanın ortasında kapanırsa dosyalar o işlemden önceki ya da sonraki halindedir, yarım kalmaz.
  Bir klasörün tarihi, içi değişince değişmez.
- Çekirdeğin kendisi tek kilit kullanır: programlar aynı anda çalışır, ama sistem çağrıları sırayla yapılır.
- Kabuğun kendi yaptığı bir bölüm (örneğin bir döngü) bir borunun solundaysa, sağındaki ancak o bitince başlar.
- `cat`, `grep`, `sed`, `tr`, `cut`, `wc` ve `head` borudan geleni geldikçe işler. Öbür araçlar (ve `cat -n`) her şeyi okuyup
  sonra çalışır; onlarda veri belleğe sığmalıdır. Dosyalar hep bütün olarak okunur. Düzenli ifadelerde
  `\1` gibi geri başvuru desende kullanılamaz, `sed`in yeni yazısında kullanılabilir.
- Kullanıcı grupları yok; `chmod 640` içindeki ortadaki sayı bir işe yaramaz. Disk şifreli değildir: `disk.img` dosyasını
  açabilen herkes içini okuyabilir. Ağ paketlerini ve kapatmayı her kullanıcı kullanabilir.
- Programlar ondalıklı sayı kullanamaz.
- TCP/IP çekirdekte değil, `web` ve `apt` programlarının içinde. https yalnızca TLS 1.3 ve ChaCha20 ile çalışır; eski
  sunucular açılmaz. `web` yönlendirmeleri (301) izlemez. Programlar ağı aynı anda
  kullanabilir; her program gelen bütün paketleri görür ve ham paket gönderebilir.
- Çok sayıda program aynı anda hızla indirirse paket kaçabilir; TCP bunları yeniden ister, yalnızca yavaşlar.

## Lisans

[MIT](LICENSE)
