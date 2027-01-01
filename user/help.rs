//! Lists the commands: help [-a] [COMMAND...]
#![no_std]
#![no_main]

mod sys;

use sys::alloc::string::String;
use sys::{Options, Out};

type Command = (&'static str, &'static str);

/// Every command with what it does. test.sh checks that no program is missing.
const GROUPS: [(&str, &[Command]); 9] = [
    ("Kabuk", &[
        ("cd", "klasör değiştirir: cd belge, cd .., cd"),
        ("pwd", "bulunduğun klasörü yazar"),
        ("write", "dosyaya tek satır yazar: write not.txt merhaba"),
        ("sh", "betik çalıştırır: sh betik.sh; dili için README'ye bak"),
        ("xargs", "gelen adları komuta parametre yapar: ls | xargs wc"),
        ("ps", "çalışan görevleri listeler"),
        ("kill", "bir görevi durdurur: kill 3"),
        ("strace", "programın sistem çağrılarını gösterir: strace cat a.txt"),
        ("mem", "boş belleği yazar"),
        ("uptime", "sistem ne kadardır açık"),
        ("shutdown", "sistemi kapatır"),
        ("help", "bu yardım: help, help ls, help -a"),
    ]),
    ("Dosya", &[
        ("ls", "klasörün içini listeler: ls -l belge"),
        ("cp", "kopyalar: cp a.txt b.txt, klasör için cp -r"),
        ("mv", "taşır ya da adını değiştirir: mv a.txt belge"),
        ("rm", "siler, geri alınamaz: rm a.txt, klasör için rm -r"),
        ("mkdir", "klasör açar: mkdir belge"),
        ("rmdir", "boş klasörü siler"),
        ("touch", "boş dosya açar"),
        ("find", "dosya arar: find / -name '*.txt'"),
        ("tree", "klasörleri ağaç olarak gösterir"),
        ("file", "dosyanın türünü söyler"),
        ("stat", "dosyanın boyutunu ve diskteki yerini yazar"),
        ("du", "klasörlerin boyutunu toplar: du -h"),
        ("df", "diskin doluluğunu gösterir: df -h"),
        ("which", "komutun hangi dosya olduğunu söyler"),
        ("truncate", "dosyayı kısaltır ya da uzatır: truncate -s 100 a.txt"),
        ("split", "dosyayı parçalara böler: split -l 100 a.txt"),
    ]),
    ("Kullanıcı", &[
        ("adduser", "kullanıcı ekler, ilkinden sonra açılışta parola sorulur: adduser ali"),
        ("deluser", "kullanıcıyı siler: deluser ali"),
        ("passwd", "parolayı değiştirir"),
        ("su", "başka kullanıcıya geçer: su, su ali, su -c \"apt install 2048\""),
        ("login", "ad ve parola sorar; sistem kendisi başlatır"),
        ("whoami", "hangi kullanıcısın"),
        ("id", "kullanıcının numarası"),
        ("chmod", "izinleri değiştirir: chmod +x betik, chmod 600 gizli.txt"),
        ("chown", "dosyayı başka kullanıcıya verir: chown ali a.txt"),
    ]),
    ("Okuma", &[
        ("cat", "dosyayı ekrana yazar: cat a.txt"),
        ("less", "dosyayı sayfa sayfa gösterir, q ile çıkılır"),
        ("head", "dosyanın başı: head -n 5 a.txt"),
        ("tail", "dosyanın sonu: tail -n 5 a.txt"),
        ("edit", "metin düzenleyici: Ctrl-S kaydeder, Ctrl-Q çıkar"),
        ("vi", "vim gibi düzenleyici: i yaz, Esc, :wq kaydet ve çık, :q! çık"),
        ("nl", "satırları numaralar"),
        ("tac", "satırları sondan başa yazar"),
        ("rev", "her satırı tersten yazar"),
        ("strings", "her tür dosyanın okunabilen kısımlarını yazar"),
        ("hex", "baytları onaltılık gösterir"),
        ("od", "baytları sekizlik ya da başka biçimde gösterir"),
        ("xxd", "baytları onaltılık gösterir, -r ile geri çevirir"),
        ("readelf", "bir programın yapısını gösterir: readelf /bin/ls"),
        ("objdump", "bir programın makine komutlarını yazar: objdump -d /bin/ls | less"),
    ]),
    ("Metin", &[
        ("grep", "desene uyan satırları bulur: grep -i elma a.txt"),
        ("sed", "yazı değiştirir: sed s/eski/yeni/g a.txt"),
        ("sort", "satırları sıralar: sort -n a.txt"),
        ("uniq", "art arda gelen aynı satırları teke indirir"),
        ("cut", "satırların bir kısmını alır: cut -d, -f2 a.txt"),
        ("tr", "karakter değiştirir ya da siler: tr a-z A-Z a.txt"),
        ("wc", "satır, kelime ve bayt sayar"),
        ("fold", "uzun satırları böler: fold -w 40 a.txt"),
        ("fmt", "paragrafları yeniden dizer"),
        ("expand", "sekmeleri boşluğa çevirir"),
        ("column", "alanları tablo gibi hizalar"),
        ("paste", "dosyaların satırlarını yan yana koyar"),
        ("join", "iki dosyayı ortak ilk alana göre birleştirir"),
        ("shuf", "satırları karıştırır: shuf -i 1-10"),
    ]),
    ("Karşılaştırma", &[
        ("diff", "iki dosyanın farkları: diff -u a.txt b.txt"),
        ("cmp", "iki dosyanın ilk farklı baytını bulur"),
        ("comm", "sıralı iki dosyanın ortak satırlarını bulur"),
        ("md5sum", "MD5 özeti"),
        ("sha256sum", "SHA-256 özeti"),
        ("base64", "Base64 olarak yazar, -d ile çözer"),
    ]),
    ("Ağ", &[
        ("web", "internetten sayfa indirir: web https://example.com"),
        ("apt", "internetten program kurar: apt search, apt install 2048"),
        ("arp", "ağ geçidine ulaşılıyor mu, denetler"),
    ]),
    ("Diğer", &[
        ("echo", "yazıyı ekrana yazar"),
        ("printf", "biçimli yazar: printf '%-5s %03d\\n' elma 7"),
        ("tee", "borudan geleni hem yazar hem dosyaya kaydeder"),
        ("yes", "durdurulana kadar aynı satırı yazar"),
        ("date", "tarih ve saat: date '+%H:%M'"),
        ("cal", "takvim: cal 12 2026"),
        ("expr", "hesaplar: expr \"2 * (3 + 4)\""),
        ("seq", "sayar: seq 1 10"),
        ("factor", "asal çarpanlara ayırır"),
        ("basename", "yolun son parçası"),
        ("dirname", "yolun klasör kısmı"),
        ("sleep", "bekler: sleep 0.5"),
        ("clear", "ekranı temizler"),
        ("uname", "sistemin adı ve sürümü: uname -a"),
    ]),
    ("Deneme", &[
        ("hello", "selam verir ve sayar"),
        ("primes", "asal sayıları sayar: primes 1000"),
        ("loop", "Ctrl-C ile durdurulana kadar çalışır"),
        ("hack", "çekirdek belleğine girmeye çalışır, durdurulur"),
    ]),
];

const TIPS: &str = "
  a | b     Boru: a programının çıktısını b programına verir
  a > ad    çıktıyı dosyaya yazar (>> sonuna ekler, < dosyadan okur)
  a &       arka planda çalıştırır
  a && b    b yalnızca a başarılıysa çalışır (a || b: başarısızsa, a; b: her durumda)
  *.txt     adı .txt ile biten bütün dosyalar
  X=5       değişken; echo $X ile okunur
  Tab       adı tamamlar, yukarı ok önceki komutu getirir
  Ctrl-C    çalışan programı durdurur

  help ls   komutun ne yaptığı     ls --help   bütün seçenekleri
  help -a   bütün açıklamalar
";

/// The titles take this many columns, and a line at most 78.
const INDENT: usize = 15;

fn main(args: &str) {
    let options = Options::new(args, "a", 0, "help [-a bütün açıklamalar] [komut...]");
    let mut out = Out::default();
    if !options.names.is_empty() {
        for name in &options.names {
            match GROUPS.iter().flat_map(|(_, commands)| *commands).find(|command| command.0 == name) {
                Some(command) => describe(&mut out, command),
                None => eprintln!("{name}: böyle bir komut yok"),
            }
        }
        return;
    }
    for (title, commands) in GROUPS {
        if options.has('a') {
            out.line(title.as_bytes());
            commands.iter().for_each(|command| describe(&mut out, command));
            continue;
        }
        let mut line = pad(title, INDENT);
        for (name, _) in commands {
            if line.chars().count() + 1 + name.len() > 78 {
                out.line(line.trim_end().as_bytes());
                line = pad("", INDENT);
            }
            line.push_str(name);
            line.push(' ');
        }
        out.line(line.trim_end().as_bytes());
    }
    out.put(TIPS.as_bytes());
}

fn describe(out: &mut Out, (name, text): &Command) {
    out.line(sys::alloc::format!("  {}{text}", pad(name, 11)).as_bytes());
}

fn pad(text: &str, width: usize) -> String {
    sys::alloc::format!("{text:width$}")
}
