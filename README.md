# 2tinyOS

Rust ile sıfırdan yazılmış, çok küçük bir RISC-V işletim sistemi. Açılış dosyası **7.548 bayt**
(Rust 1.101 ile) ve dış kütüphane kullanmıyor. QEMU'da çalışır; gerçek donanımda denenmedi.

Bu boyutun içinde şunlar var:

- komut satırı
- zamanlayıcıyla bölünen, bütün işlemci çekirdeklerinde aynı anda çalışan programlar
- sayfa tabloları: her program kendi belleğinde, çekirdekten yalıtılmış çalışır
- ELF yükleyici ve sistem çağrıları
- virtio disk sürücüsü ve basit bir dosya sistemi
- virtio ağ sürücüsü

QEMU ile gelen OpenSBI firmware'i ve diskteki programlar bu boyuta dahil değil.

## Çalıştırma

macOS ve Homebrew gerekir:

```sh
brew install qemu rustup
./run.sh
```

İlk çalıştırma, gereken Rust sürümünü indirebilir ve `disk.img` adlı diski oluşturur. Dosyaların bu
diskte kalır; silersen onlar da gider. Aynı diskle iki kopya birden çalıştırma, disk bozulabilir.
Eski biçimdeki bir disk kendiliğinden yenisine taşınır; eskisi `disk.img.v1` ya da `disk.img.v2` adıyla kalır.

Sistem, bulduğu bütün RAM'i, işlemci çekirdeklerini ve diski kullanır. Varsayılan 1 GB RAM, bilgisayarın
bütün çekirdekleri ve 1 GB disktir (disk dosyası yalnızca yazılan kadar yer kaplar):

```sh
MEMORY=8G CORES=4 ./run.sh   # 8 MB RAM de yeter
truncate -s 20G disk.img     # sistem kapalıyken diski büyütür
```

Kapatmak için `shutdown` yaz. Sistem takılırsa `Ctrl-A`, ardından `X`.

## Komutlar

| Komut | Ne yapar |
|---|---|
| `ls`, `cat <ad>`, `write <ad> <yazı>`, `rm <ad>`, `mv <ad> <yeni ad>` | Dosyalar |
| `cp <ad> <yeni ad>`, `head <ad> [satır]`, `grep <yazı> <ad>`, `wc <ad>`, `hex <ad>` | Dosyalar (diskteki programlar) |
| `clear`, `sleep <saniye>` | Ekranı temizler, bekler (diskteki programlar) |
| `<program> [parametre] [&]` | Diskteki programı çalıştırır; `&` arka planda başlatır |
| `Ctrl-C` | Çalışan programı durdurur |
| `ps`, `kill <no>` | Görevleri listeler, birini durdurur |
| `echo`, `mem`, `uptime`, `help`, `shutdown` | Diğerleri |

Diskteki diğer programlar: `edit` (metin düzenleyici), `web` (`web example.com` ile internetten sayfa
indirir), `arp` (ağ geçidine ulaşıp ulaşamadığını denetler),
`hello`, `primes`, `loop` ve çekirdek belleğine ulaşmaya çalışıp durdurulan `hack`.

## Yeni program eklemek

`user/` klasörüne bir `.rs` dosyası koy; `./run.sh` onu derleyip diske ekler:

```rust
#![no_std]
#![no_main]

mod sys;

fn main(args: &str) {
    println!("merhaba {args}");
}
```

Programların kullanabildiği her şey `user/sys.rs` içinde. Diskte aynı adlı bir dosya varsa üstüne yazılır.

## Kodun düzeni

| Yer | İçerik |
|---|---|
| `src/main.rs`, `linker.ld` | Açılış ve bellekteki yerleşim |
| `src/trap.rs`, `src/task.rs` | Kesmeler, hatalar ve görev değiştirme |
| `src/mem.rs` | Sayfa ayırıcı ve sayfa tabloları |
| `src/syscall.rs`, `src/program.rs` | Sistem çağrıları ve ELF yükleyici |
| `src/virtio.rs` | Disk ve ağ sürücülerinin ortak kısmı |
| `src/disk.rs`, `src/fs.rs`, `src/storage.rs` | Disk ve dosya sistemi |
| `src/net.rs` | Ağ sürücüsü |
| `src/shell.rs`, `src/keyboard.rs`, `src/sbi.rs` | Komut satırı, klavye ve ekran |
| `src/builtins.rs` | Derleyicinin çağırdığı küçük bellek fonksiyonları |
| `src/selftest.rs` | Yalnızca testlerdeki `crash` komutu |
| `user/` | Kullanıcı programları |
| `boot/`, `tools/squash.rs`, `build-img.sh` | Çekirdeği (yaklaşık 13 KB) sıkıştırıp kendi kendini açan dosyaya çevirir |
| `tools/mkdisk.rs` | Programları disk dosyasına koyan araç (Mac'te çalışır) |

## Test

```sh
./test.sh
```

Sistemi QEMU'da defalarca açar, komut yazar ve yanıtları denetler. Ayrı bir disk kullanır, `disk.img`
dosyasına dokunmaz.

## Sınırlar

- Dosya sayısını ve boyutunu disk, görev sayısını ve program boyutunu bellek sınırlar. Bir görev en az
  yaklaşık 36 KB kaplar.
- Dosya adı en fazla 112 bayt, komut satırı 4 KB; klasör yok. Bir dosya diskte tek parça durur, bu yüzden
  aralıksız o kadar boş yer gerekir.
- Çekirdeğin kendisi tek kilit kullanır: programlar aynı anda çalışır, ama sistem çağrıları sırayla yapılır.
- Programlar ondalıklı sayı kullanamaz.
- TCP/IP çekirdekte değil, `web` programının içinde. Şifreleme (https) yok. Programlar ağı aynı anda
  kullanabilir; her program gelen bütün paketleri görür ve ham paket gönderebilir.
- Çok sayıda program aynı anda hızla indirirse paket kaçabilir; TCP bunları yeniden ister, yalnızca yavaşlar.

## Lisans

[MIT](LICENSE)
