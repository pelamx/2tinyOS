#!/bin/sh
# Boots the kernel in QEMU, types commands and checks the replies.
cd "$(dirname "$0")" || exit 1
export LC_ALL=C # the editor may draw half a character, which other locales reject
export PATH="$(brew --prefix rustup)/bin:$PATH"
image=target/test-os.img
./build-img.sh "$image" || exit 1

# A disk of its own, so the tests never touch disk.img.
export DISK=target/test.img
export CORES=4 MEMORY=8M
rm -f "$DISK"
./disk.sh "$DISK" || exit 1

fail() { printf '%s\nFAIL: %s\n' "$out" "$1"; exit 1; }
expect() { printf '%s\n' "$out" | grep -xE "$1" >/dev/null || fail "missing line: $1"; }

# Types each argument after a pause. The first pause lets the firmware finish booting (it drops
# earlier input); later ones prove the timer keeps waking the idle shell. perl kills a hung QEMU, which ignores softer signals.
boot() {
    out=$(for keys; do sleep 3; printf "$keys"; done |
        perl -e '$pid = fork // die; if (!$pid) { exec @ARGV or die }
            $SIG{ALRM} = sub { kill 9, $pid; exit 124 }; alarm 30;
            waitpid $pid, 0; exit($? ? 1 : 0)' ./qemu.sh "$image" 2>&1)
    status=$?
    out=$(printf '%s\n' "$out" | tr -d '\r')
    [ $status -eq 0 ] || fail "QEMU exit code $status"
}

boot 'help\recho merhaba\recho abX\177c\recho aş\177b\ryok\r' 'uptime\rmem\rshutdown\r'
expect 'echo <yazı>, mem, uptime, shutdown'
expect 'merhaba'
expect 'abc'
expect 'ab'
expect 'bilinmeyen komut: yok \(help yaz\)'
expect '[1-9][0-9]* saniyedir açık'
expect '[0-9]{4} KB boş'

# The first task never finishes, so everything after it proves tasks are switched by force.
short='primes 100 &\rprimes 100 &\rprimes 100 &\rprimes 100 &\rprimes 100 &\r'
long='primes 9999999999 &\r'
boot "$long"'primes 200000 &\recho kabuk açık\r' "$short" "$short" \
    'ps\rshutdown\r'
expect 'kabuk açık'
expect '.*200000 sayısından küçük 17984 asal var'
[ "$(printf '%s\n' "$out" | grep -c '100 sayısından küçük 25 asal var$')" -eq 10 ] || fail 'short tasks'
expect '1 primes.[0-9]{4,} ms işlemci'

# Six seconds on four cores: each program gets a core of its own, and they do not share one.
boot "$long$long$long" '' 'ps\rshutdown\r'
[ "$(printf '%s\n' "$out" | grep -cE '^[1-3] primes.[4-9][0-9]{3} ms işlemci$')" -eq 3 ] || fail 'cores'

# Only memory limits the number of tasks. All of these run at once and must return their memory.
many=$(for i in $(seq 40); do printf 'hello &\\r'; done)
boot 'mem\r'"$many" '' 'mem\rshutdown\r'
expect '(.*> )?görev 40 başladı'
[ "$(printf '%s\n' "$out" | grep 'KB boş$' | uniq | wc -l)" -eq 1 ] || fail 'memory leak'

# hack must die alone, loop must not block anything, and stopped programs must return their memory.
# arp comes first, because the network card keeps some memory from its first use on.
boot 'arp\rmem\rrun hack &\rrun hello &\rloop &\r' 'echo hala ayakta\rps\rkill 0\redit x &\r' \
    'kill 3\rkill 4\rkill 5\rps\rmem\rshutdown\r'
expect '(> )?çekirdek, kendi belleğini yazdırmayı reddetti'
expect '(> )?çekirdek, kendi belleğinin üstüne dosya okumayı reddetti'
expect '(> )?çekirdek, kendi belleğini ağa göndermeyi reddetti'
expect 'hack durdu: okuma hatası \(scause=0xd, komut=0x200001[0-9a-f]{4}, adres=0x80202000\)'
expect '(> )?merhaba, ben bir kullanıcı programıyım'
expect 'sayıyorum: 3'
expect 'hala ayakta'
expect '4 loop.[0-9]{3,} ms işlemci'
expect 'durdurulamaz'
[ "$(printf '%s\n' "$out" | grep 'KB boş$' | uniq | wc -l)" -eq 1 ] || fail 'memory leak'

boot 'write not.txt eski ve daha uzun bir yazı\rwrite not.txt kalıcı yazı\rwrite sil.txt x\rrm sil.txt\r' \
    'cat sil.txt\rwrite\rrun not.txt\rcat hello\rshutdown\r'
expect 'dosya bulunamadı'
expect 'geçersiz ad'
expect 'yüklenemedi: dosya bozuk ya da bellek dolu'
expect 'metin değil'
# Files must survive both a reboot and a reinstall of the programs.
./disk.sh "$DISK" || exit 1
boot 'ls\rcat not.txt\rshutdown\r'
expect 'kalıcı yazı'
expect '15.not.txt'
expect '[0-9]{3,5}.hello'
if printf '%s\n' "$out" | grep -q 'sil\.txt'; then fail 'sil.txt was not deleted'; fi

# Types into the editor: Backspace, Enter, Up, Left, Ctrl-S, Ctrl-Q. Keys after that go to the shell.
boot 'edit yeni.txt\r' 'merhabb\177a\rikinci ş\033[A\033[DX\023\021cat yeni.txt\r' \
    'edit yeni.txt\r' 'silinmesin\021\021cat yeni.txt\r' 'mem\rloop\r' 'x\003' 'echo kurtuldu\rmem\rshutdown\r'
[ "$(printf '%s\n' "$out" | grep -cx 'merhabXa')" -eq 2 ] || fail 'edited text'
expect 'ikinci ş> edit yeni.txt.*'
expect 'durduruldu'
expect 'kurtuldu'
[ "$(printf '%s\n' "$out" | grep 'KB boş$' | uniq | wc -l)" -eq 1 ] || fail 'memory leak'

# More files than fit in the first block of the directory, so it must grow. A big file must stay whole.
seq 1 20000 >target/page.txt
target/mkdisk "$DISK" target/page.txt || exit 1
files=$(for i in $(seq 100); do printf 'write d%d yazı %d\\r' "$i" "$i"; done)
boot "$files" 'ls\rcat d1\rcat d100\rcat page.txt\rshutdown\r'
[ "$(printf '%s\n' "$out" | grep -cE '^[0-9]+.d[0-9]+$')" -eq 100 ] || fail 'files'
expect 'yazı 1'
expect 'yazı 100'
printf '%s\n' "$out" | grep -E '^[0-9]+$' | cmp - target/page.txt || fail 'big file'

boot 'cp page.txt kopya\rmv kopya d1\rwc d1\rcat kopya\rhead d1 3\rgrep 1999 d1\rhex d100\rcp yok x\rsleep 1\rmv d2 d2\rcat d2\r' 'shutdown\r'
expect '20000 satır, 20000 kelime, 108894 bayt'
expect 'dosya bulunamadı'
expect 'yok: dosya bulunamadı'
[ "$(printf '%s\n' "$out" | grep -cE '^[123]$')" -eq 3 ] || fail 'head'
[ "$(printf '%s\n' "$out" | grep -cE '^[0-9]*1999[0-9]*$')" -eq 12 ] || fail 'grep'
expect '00000000  79 61 7a c4 b1 20 31 30 30 0a +yaz.. 100.'
expect 'yazı 2'

# Disks in the older formats must keep their files.
for version in 1 2; do
    old=target/old.img
    rm -f "$old"*
    python3 - "$old" $version <<'END'
import struct, sys
data = b'eski veri\n' * 100
if sys.argv[2] == '1':
    disk = b'PELOS FS 1'.ljust(512, b'\0') + bytes(64) + b'a.txt'.ljust(56, b'\0') + struct.pack('<Q', len(data))
    disk = disk.ljust((9 + 128) * 512, b'\0') + data
    disk = disk.ljust((9 + 64 * 128) * 512, b'\0')
else:
    disk = b'PELOS FS 2'.ljust(16, b'\0') + struct.pack('<QQ', 1, 512)
    disk = disk.ljust(512, b'\0') + bytes(128) + b'a.txt'.ljust(112, b'\0') + struct.pack('<QQ', 2, len(data))
    disk = disk.ljust(1024, b'\0') + data
open(sys.argv[1], 'wb').write(disk)
END
    target/mkdisk "$old" || exit 1
    [ -f "$old.v$version" ] || fail 'backup of the old disk'
    DISK=$old
    boot 'cat a.txt\rshutdown\r'
    [ "$(printf '%s\n' "$out" | grep -cE '(> )?eski veri$')" -eq 100 ] || fail "disk version $version"
done
DISK=target/test.img

# RAM that does not end at a round address must work too, and so must a lot of it.
MEMORY=9M
boot 'mem\rshutdown\r'
expect '[0-9]{4} KB boş'
MEMORY=1G
boot 'mem\rshutdown\r'
expect '10[0-9]{5} KB boş'
# Here other devices follow the RAM directly.
MEMORY=14G
boot 'mem\rshutdown\r'
expect '146[0-9]{5} KB boş'
MEMORY=8M

# More rounds than the send queue has places, so it must wrap around.
arps=$(for i in $(seq 70); do printf 'arp\\r'; done)
boot "$arps" '' 'shutdown\r'
[ "$(printf '%s\n' "$out" | grep -c '^ağ geçidi: 52:55:0a:00:02:02$')" -eq 70 ] || fail 'network'

# A page larger than the receive window, from a small server on this computer.
python3 -m http.server 18099 --bind 127.0.0.1 --directory target >/dev/null 2>&1 &
server=$!
trap 'kill $server' EXIT
boot 'web 10.0.2.2:18099/page.txt\r' 'web 10.0.2.2:18098\rshutdown\r'
expect 'HTTP/1.0 200 OK'
expect 'bağlantı reddedildi'
printf '%s\n' "$out" | grep -E '^[0-9]+$' | cmp - target/page.txt || fail 'page'

# Several programs use the network at the same time.
page='web 10.0.2.2:18099/page.txt &\r'
boot "$page$page$page$page" '' 'shutdown\r'
[ "$(printf '%s\n' "$out" | grep -c 'HTTP/1.0 200 OK')" -eq 4 ] || fail 'parallel downloads'
# Their packets mix on the screen, so only the total can be checked.
[ "$(printf '%s\n' "$out" | wc -c)" -ge $((4 * $(wc -c <target/page.txt))) ] || fail 'parallel pages'

# The crash command exists only in this build.
./build-img.sh "$image" --features selftest || exit 1
boot 'crash okuma\r'
expect 'kabuk durdu: okuma hatası \(scause=0xd, komut=0x802[0-9a-f]+, adres=0x0\)'
boot 'crash kod\r'
expect 'kabuk durdu: yazma hatası \(scause=0xf, komut=0x802[0-9a-f]+, adres=0x802[0-9a-f]+\)'
boot 'crash veri\r'
expect 'kabuk durdu: çalıştırma hatası \(scause=0xc, komut=(0x802[0-9a-f]+), adres=\1\)'
boot 'crash yığın\r'
expect 'kabuk durdu: yığın taşması \(scause=0x[df], komut=0x802[0-9a-f]+, adres=0x802[0-9a-f]+\)'
echo PASS
