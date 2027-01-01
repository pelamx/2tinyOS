#!/bin/sh
# Boots the kernel in QEMU, types commands and checks the replies.
cd "$(dirname "$0")" || exit 1
export LC_ALL=C # the editor may draw half a character, which other locales reject
! command -v brew >/dev/null || export PATH="$(brew --prefix rustup)/bin:$PATH"
image=target/test-os.img
./build-img.sh "$image" || exit 1

# A disk of its own, so the tests never touch disk.img.
export DISK=target/test.img
export CORES=4 MEMORY=8M
rm -f "$DISK"
./disk.sh "$DISK" || exit 1

# The file system, with crashes at every write.
rustc --edition=2024 -O -o target/fstest tools/fstest.rs && target/fstest || exit 1

fail() { printf '%s\nFAIL: %s\n' "$out" "$1"; exit 1; }
# The shell itself may keep a little for its history and variables.
no_leak() {
    printf '%s\n' "$out" | grep -xE '[0-9]+ KB boş' | awk '{ if (NR == 1) first = $1; last = $1 }
        END { exit !(NR > 1 && first - last < 80 && last - first < 80) }' || fail 'memory leak'
}
expect() { printf '%s\n' "$out" | grep -xE "$1" >/dev/null || fail "missing line: $1"; }

# Types each argument after a pause. The first pause lets the firmware finish booting (it drops
# earlier input); later ones prove the timer keeps waking the idle shell. perl kills a hung QEMU, which ignores softer signals.
boot() {
    out=$(for keys; do sleep 3; printf "$keys"; done |
        perl -e '$pid = fork // die; if (!$pid) { exec @ARGV or die }
            $SIG{ALRM} = sub { kill 9, $pid; exit 124 }; alarm 30;
            waitpid $pid, 0; exit($? ? 1 : 0)' ./qemu.sh "$image" 2>&1)
    status=$?
    # Without the rights, owners and dates of ls -l, which have tests of their own.
    raw=$(printf '%s\n' "$out" | tr -d '\r')
    out=$(printf '%s\n' "$raw" | sed -E 's/^[-d][-rwxs]{9}	[a-z0-9]+	//;s/	[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}	/	/')
    [ $status -eq 0 ] || fail "QEMU exit code $status"
}

boot 'help\recho merhaba\recho abX\177c\recho aş\177b\ryok\r' 'uptime\rmem\rshutdown\r'
expect 'Kabuk +cd pwd write sh xargs ps kill strace mem uptime shutdown help'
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
expect '2 primes.[0-9]{4,} ms işlemci'

# Six seconds on four cores: each program gets a core of its own, and they do not share one.
boot "$long$long$long" '' 'ps\rshutdown\r'
[ "$(printf '%s\n' "$out" | grep -cE '^[2-4] primes.[4-9][0-9]{3} ms işlemci$')" -eq 3 ] || fail 'cores'

# Only memory limits the number of tasks. All of these run at once and must return their memory.
many=$(for i in $(seq 40); do printf 'hello &\\r'; done)
boot 'mem\r'"$many" '' 'mem\rshutdown\r'
expect '(.*> )?görev 42 başladı'
no_leak

# hack must die alone, loop must not block anything, and stopped programs must return their memory.
# arp comes first, because the network card keeps some memory from its first use on.
# What runs in the background may print in the middle of a line that is being typed.
boot 'arp\rmem\rhack &\rhello &\rloop &\r' 'echo hala ayakta\rps\rkill 0\redit x &\r' \
    'kill 5\rkill 6\rkill 10\rps\rmem\rshutdown\r'
expect '.*çekirdek, kendi belleğini yazdırmayı reddetti'
expect '.*çekirdek, kendi belleğinin üstüne dosya okumayı reddetti'
expect '.*çekirdek, kendi belleğini ağa göndermeyi reddetti'
expect '.*hack durdu: okuma hatası \(scause=0xd, komut=0x200001[0-9a-f]{4}, adres=0x80204000\)'
expect '.*merhaba, ben bir kullanıcı programıyım'
expect 'sayıyorum: 3'
expect 'hala ayakta'
expect '6 loop.[0-9]{3,} ms işlemci'
expect '0: durdurulamaz'
no_leak

boot 'hack job\recho sonra $?\r' 'ps\rshutdown\r'
expect 'çekirdek, başkasının işine girmeyi reddetti'
expect 'sonra 0'
printf '%s\n' "$out" | grep -qE '^[0-9]+ loop' && fail 'hack left a program behind'

boot 'write not.txt eski ve daha uzun bir yazı\rwrite not.txt kalıcı yazı\rwrite sil.txt x\rrm sil.txt\r' \
    'cat sil.txt\rwrite\rhead -c 100 /bin/hello > bozuk\rchmod +x bozuk\r./bozuk\rrm bozuk\rcat /bin/hello\rshutdown\r'
expect 'sil.txt: dosya bulunamadı'
expect 'geçersiz ad'
expect './bozuk: yüklenemedi: dosya bozuk ya da bellek dolu'
expect '/bin/hello: metin değil'
# Files must survive both a reboot and a reinstall of the programs.
./disk.sh "$DISK" || exit 1
boot 'ls -l\rls -l bin\rcat not.txt\rshutdown\r'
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
no_leak

# More files than fit in the first block of the directory, so it must grow. A big file must stay whole.
seq 1 20000 >target/page.txt
target/mkdisk "$DISK" target/page.txt || exit 1
files=$(for i in $(seq 100); do printf 'write d%d yazı %d\\r' "$i" "$i"; done)
boot "$files" 'ls -l\rcat d1\rcat d100\rcat page.txt\rshutdown\r'
[ "$(printf '%s\n' "$out" | grep -cE '^[0-9]+.d[0-9]+$')" -eq 100 ] || fail 'files'
expect 'yazı 1'
expect 'yazı 100'
printf '%s\n' "$out" | grep -E '^[0-9]+$' | cmp - target/page.txt || fail 'big file'

boot 'cp page.txt kopya\rmv kopya d1\rwc d1\rcat kopya\rhead -n 3 d1\rgrep 1999 d1\rhex d100\rcp yok x\rsleep 1\rmv d2 d2\rcat d2\r' 'shutdown\r'
expect '20000 satır, 20000 kelime, 108894 bayt'
expect 'yok -> x: dosya bulunamadı'
[ "$(printf '%s\n' "$out" | grep -cE '^[123]$')" -eq 3 ] || fail 'head'
[ "$(printf '%s\n' "$out" | grep -cE '^[0-9]*1999[0-9]*$')" -eq 12 ] || fail 'grep'
expect '00000000  79 61 7a c4 b1 20 31 30 30 0a +yaz.. 100.'
expect 'yazı 2'

# The text tools. Prompts mix with the first line of each output, so expect allows for them.
printf 'elma,3\narmut,10\nelma,3\nelma,3\nçilek,-2\n' >target/a.txt
printf 'elma,3\narmut,11\nelma,3\nçilek,-2\nson\n' >target/b.txt
printf '10 on\n9 dokuz\n-3 eksi\n9 dokuz\n' >target/n.txt
printf 'a\nb\nd\n' >target/c1
printf 'b\nc\n' >target/c2
base64 -i target/page.txt | tr -d '\n' | fold -w 76 >target/p.b64
echo >>target/p.b64
target/mkdisk "$DISK" target/a.txt target/b.txt target/n.txt target/c1 target/c2 target/p.b64 || exit 1

# Runs one command and compares its whole output with the second argument.
check() {
    boot "$1\r" 'shutdown\r'
    got=$(printf '%s\n' "$out" | sed -n '/^> /,$p' | sed '1d;/^> shutdown$/,$d')
    [ "$got" = "$2" ] || fail "$1: expected: $2"
}
check 'sort -rn n.txt\recho =\rsort -u n.txt\recho =\runiq -c a.txt\recho =\rtail -n 2 a.txt' "$(cat <<'END'
10 on
9 dokuz
9 dokuz
-3 eksi
> echo =
=
> sort -u n.txt
-3 eksi
10 on
9 dokuz
> echo =
=
> uniq -c a.txt
      1 elma,3
      1 armut,10
      2 elma,3
      1 çilek,-2
> echo =
=
> tail -n 2 a.txt
elma,3
çilek,-2
END
)"
check 'cut -d, -f2 a.txt\rcut -d " " -f1 n.txt\rtr a-z A-Z c1\rtr -d "a\\n" c1\recho\rsed s/l/LL/ a.txt\rsed "s|9 d|x y|g" n.txt' "$(cat <<'END'
3
10
3
3
-2
> cut -d " " -f1 n.txt
10
9
-3
9
> tr a-z A-Z c1
A
B
D
> tr -d "a\n" c1
bd> echo

> sed s/l/LL/ a.txt
eLLma,3
armut,10
eLLma,3
eLLma,3
çiLLek,-2
> sed "s|9 d|x y|g" n.txt
10 on
x yokuz
-3 eksi
x yokuz
END
)"
check 'diff a.txt b.txt\rdiff c1 c1\rcmp a.txt b.txt\rcmp c1 c1\rcomm c1 c2\rpaste c1 c2\rtac c1\rrev a.txt\rnl c1\rfold -w 5 a.txt' "$(cat <<'END'
2,3c2
< armut,10
< elma,3
---
> armut,11
5a5
> son
> diff c1 c1
> cmp a.txt b.txt
farklı: bayt 15, satır 2
> cmp c1 c1
> comm c1 c2
a
		b
	c
d
> paste c1 c2
a	b
b	c
d	
> tac c1
d
b
a
> rev a.txt
3,amle
01,tumra
3,amle
3,amle
2-,keliç
> nl c1
     1	a
     2	b
     3	d
> fold -w 5 a.txt
elma,
3
armut
,10
elma,
3
elma,
3
çilek
,-2
END
)"
check 'seq 3\rseq -1 1\rexpr "2 * (3 + 4) - -1 %% 5"\rexpr 1 / 0\rexpr 9223372036854775807 + 1\rfactor 360\rfactor 97\rtouch c1\rcat c1\rtouch yeni\rwc yeni' "$(cat <<'END'
1
2
3
> seq -1 1
-1
0
1
> expr "2 * (3 + 4) - -1 % 5"
15
> expr 1 / 0
hesaplanamadı
> expr 9223372036854775807 + 1
hesaplanamadı
> factor 360
360: 2 2 2 3 3 5
> factor 97
97: 97
> touch c1
> cat c1
a
b
d
> touch yeni
> wc yeni
0 satır, 0 kelime, 0 bayt
END
)"
check 'base64 page.txt' "$(cat target/p.b64)"
check 'base64 -d p.b64' "$(cat target/page.txt)"
check 'sort -n page.txt' "$(cat target/page.txt)"
sums=$(cd target && shasum -a 256 c1 page.txt a.txt user/hello | sed 's|user/|/bin/|')
boot 'sha256sum c1\rsha256sum page.txt\rsha256sum a.txt\rsha256sum /bin/hello\rstrings /bin/hello\r' 'shutdown\r'
[ "$(printf '%s\n' "$out" | grep -xE '[0-9a-f]{64}  .*')" = "$sums" ] || fail 'sha256sum'
expect 'merhaba.*'
boot 'less page.txt\r' ' ' 'Gq' 'echo bitti\rshutdown\r'
expect '46.*'
expect '20000.*'
expect 'bitti'

# Folders. The disk stays the same between two boots.
boot 'mkdir a\rmkdir a/b\rcd a/b\rwrite x.txt derin yazı\rwc x.txt\rpwd\rrm -r ..\rrm -r /\rmv ../../a ../../z\rcd /\rcp c1 a\r' \
    'mkdir a\rmkdir yok/b\rmkdir c1\rrmdir a\rrm a\rcat a\rcat a/b/x.txt\rls -l a\rcd c1\rmv a a/b\rshutdown\r'
expect '1 satır, 2 kelime, 12 bayt'
expect '/a/b'
[ "$(printf '%s\n' "$out" | grep -c ': içinde bulunduğun klasör$')" -eq 3 ] || fail 'current folder'
[ "$(printf '%s\n' "$out" | grep -c '^a: bu bir klasör$')" -eq 2 ] || fail 'is a folder'
[ "$(printf '%s\n' "$out" | grep -c 'böyle bir klasör yok$')" -eq 2 ] || fail 'no folder'
expect 'a: klasör zaten var'
expect 'c1: bu adda bir dosya var'
expect 'a: klasör boş değil'
expect 'derin yazı'
expect '0.b/'
expect '6.c1'
expect 'a: geçersiz ad'
boot 'mv a z\rmkdir k\rmv z k\rcat k/z/b/x.txt\rcat k/z/c1\rmv k/z/c1 k\rcd k/z/b\rls -l ../..\rtouch ../y\rrm x.txt\rcd ..\rrmdir b\rcd\r' \
    'ls -l k/z\rrm -r k\rcd k\rcat k/c1\rls -l\rcat c1\rshutdown\r'
expect 'derin yazı'
expect '0.z/'
expect '6.c1'
expect '0.y'
expect 'k: böyle bir klasör yok'
expect 'k/c1: dosya bulunamadı'
[ "$(printf '%s\n' "$out" | grep -cx 'd')" -eq 2 ] || fail 'files outside the folder'
printf '%s\n' "$out" | grep -qE '^0.(b|k)/$' && fail 'removed folder'

# Runs commands, one per line, here and in the system; the output must be the same.
rm -rf target/files
mkdir target/files
cat >target/files/t1 <<'END'
foo bar 12
Foo baz 7

aab/x a.c abc
cdcdx  abab 100
the end foo
END
cat >target/files/t2 <<'END'
foo bar 12
Foo qux 7

aab/x a.c abc
one
two
three
four
the end foo
last
END
printf 'b:2:x\na:10:y\nC:1:z\na:10:y\nd:3\nplain\n' >target/files/t3
printf 'x 3\ny 1\nz 2\nw 10\n' >target/files/t4
printf 'a 1\nb 2\nb 3\nd 4\n' >target/files/j1
printf 'a x\nb y\nc z\nd w\n' >target/files/j2
printf 'a:1\nb:2\n' >target/files/j3
printf 'a\tb\n12345\tc\n' >target/files/tabs
printf 'short text' >target/files/short
seq 1 3000 >target/files/long
target/mkdisk "$DISK" target/files/* || exit 1
same() {
    boot "$(printf '%s\n' "$1" | sed 's/[\\%]/&&/g;s/$/\\r/' | tr -d '\n')" 'shutdown\r'
    got=$(printf '%s\n' "$out" | sed -n '/^> /,$p' | sed '/^> shutdown$/,$d')
    want=$(cd target/files && printf '%s\n' "$1" | while IFS= read -r line; do
        printf '> %s\n' "$line"
        eval "$line" </dev/null
    done)
    [ "$got" = "$want" ] && return
    printf '%s\n' "$got" >target/got.txt
    printf '%s\n' "$want" >target/want.txt
    diff target/want.txt target/got.txt
    out=
    fail 'other output than on this computer'
}
same "$(cat <<'END'
grep foo t1
grep -n -i foo t1 t2
grep -vc foo t1 t2
grep -o "[0-9]\+" t1
grep -Eo "(ab|cd)+x?" t1
grep -w end t1
grep -x one t2
grep -l baz t1 t2
grep -L baz t1 t2
grep -A1 -B1 baz t1
grep -n -C 1 two t2
grep -h bar t1 t2
grep -H bar t1
grep -m 1 foo t2
grep -F a.c t1
grep "a.c" t1
grep -n "^$" t1
grep "a\{2,3\}b" t1
grep "[[:digit:]]$" t1
grep -e "x " t1
grep -E "^(foo|the).*(12|foo)$" t1
grep -E "[^a-z ]{2}$" t1
grep -c "o*" t1
END
)"
same "$(cat <<'END'
sed "s/\(foo\) \(bar\)/\2 \1/" t1
sed -E "s/([a-z]+) ([a-z]+)/\2-\1/g" t1
sed -n 2,3p t1
sed "2d;4d" t1
sed '$d' t1
sed "/one/,/three/d" t2
sed "2!d" t1
sed "s/o/[&]/2" t1
sed -n "s/foo/X/p" t1
sed 3q t1
sed -n "/foo/=" t1
sed "s/x*/-/g" t1
sed "s,/,_,g" t1
sed "s/a\/x/\//" t1
sed -n '$p' t1 t2
sed -n "/two/,6p" t2
END
)"
same "$(cat <<'END'
sort t3
sort -r t3
sort -u t3
sort -t : -k 2,2n t3
sort -t : -k 2 t3
sort -f t3
sort -k 2 t4
sort -k2n t4
sort -nrk2 t4
sort -o s4 -k 2n t4
cat s4
cut -d: -f1,3 t3
cut -d : -f 2- t3
cut -c 2-3 t3
cut -d: -s -f2 t3
uniq -d s4
uniq -u t4
paste t3 t4
paste -d: t4 t3 t4
paste -s -d, t4
comm t1 t1
comm -12 t4 t4
nl -ba t1
fold -w 6 t1
fold -s -w 9 t1
rev t1
diff t1 t2
diff t2 t1
diff -i t1 t2
diff t1 t1
END
)"
same "$(cat <<'END'
cat -n t1
cat -s t1 t2
head -n 2 t1 t2
head -2 t1
head -c 5 t4
echo
tail -n 2 t1
tail -n +4 t1
tail -c 5 t4
seq 5 -2 -3
seq -w 8 11
mkdir -p d/e/f
cp t3 t4 d
cp -r d g
mv g/t3 g/e/new
mv t4 g/e
ls -F g
ls -F g/e
find d -type d
find g -name "n*"
find g -iname "N?W" -type f
find d -maxdepth 0
cat g/e/new
rmdir g/e/f
rm g/e/new g/e/t4
ls g/e
rm -rf d g yok
END
)"
boot 'diff -u t1 t2\recho .\r' 'shutdown\r'
got=$(printf '%s\n' "$out" | sed -n '/^@@/,/^> echo/p' | sed '$d')
[ "$got" = "$(diff -u target/files/t1 target/files/t2 | tail -n +3)" ] || fail 'diff -u'

same "$(cat <<'END'
basename /a/b/c.txt .txt
basename a/
dirname /a/b/c.txt
dirname a
dirname /a
printf "%-5s|%05d|%x|%s\n" elma 7 255 a armut -12 16 b
printf "%.2s %c %%\n" abcdef xyz
join j1 j2
join -t : j3 j3
expand -t 4 tabs
split -l 2 t1 p
cat pab
rm paa pab pac
split -b 30 t1 q
cat qaa qab qac
rm qaa qab qac
truncate -s 5 short
cat short
expr 7 % 4
END
)"
sums=$(cd target/files && python3 -c 'import hashlib,sys
for name in sys.argv[1:]: print(hashlib.md5(open(name,"rb").read()).hexdigest() + "  " + name)' t1 t2 t3 long)
boot 'md5sum t1 t2 t3 long\rfile t1 /bin/ls /bin\rwhich ls cd yok\rdate +%%F\rdate "+%%u %%j %%e"\rcal 2 2024\rcal 12 2026\rdf\runame -a\rshuf -i 1-5\rshuf -n 1 /bin/hello\rshuf /bin/hello | wc -l | grep -v "^0" && echo boruya yazdı\rmkdir -p t/a/b t/c\rtouch t/a/x t/z\rtree t\rrm -r t\rstat t1\r' 'shutdown\r'
[ "$(printf '%s\n' "$out" | grep -xE '[0-9a-f]{32}  .*')" = "$sums" ] || fail 'md5sum'
expect 't1: ASCII metin'
expect '/bin/ls: ELF programı, RISC-V'
expect '/bin: klasör'
expect '/bin/ls'
expect 'cd: kabuğun kendi komutu'
expect "$(date +%F)"
expect "$(date '+%u %j %e' | tr -s ' ')"
expect ' {10}1  2  3  4'
expect '26 27 28 29 '
expect '    1  2  3  4  5  6'
expect '28 29 30 31 '
expect '1073741824.[0-9]+.[0-9]+.%0'
expect '2tinyOS 0.1.0 riscv64'
[ "$(printf '%s\n' "$out" | grep -xE '[1-5]' | sort | tr -d '\n')" = 12345 ] || fail 'shuf'
# No program code on the screen, but it may go into a pipe.
expect '/bin/hello: metin değil'
expect 'boruya yazdı'
expect '├── a'
expect '│   ├── b'
expect '│   └── x'
expect '├── c'
expect '└── z'
expect '3 klasör, 2 dosya'

same "$(cat <<'END'
echo merhaba | cat
echo "a  b" c | tr a-c A-C
printf x | cat
echo
cat long | grep 99 | sort -r | head -n 3
cat long | tail -n 1
sort j1 | cut -d " " -f 2 | sort -n | head -1
grep -c "" long
yes | head -n 3
yes abc | head -c 6
echo
seq 1 5 | sed -n 2,4p | paste -s -d, -
seq 3 > out
cat out
seq 4 5 >> out
sort -r <out
sort -rn < out | head -n 2 > out2
cat out2
cat out2 | tee out3 | wc -l | tr -d " "
diff out2 out3
echo "a | b > c" | grep "|"
echo a\|b
seq 20 | grep 1 | grep -v 1$ | nl
printf "b\na\n" | sort | cat -n
echo x | tee -a out3 > out4
cat out3 out4
sort out3 > out3
cat out out | uniq -d
ls|grep out3
rm out out2 out3 out4
END
)"
# Bytes in hexadecimal and back, and what a program file is made of.
same "$(cat <<'END'
xxd t1
xxd -s 3 -l 20 t1
xxd -s 0x10 -l 0x8 -u t2
xxd -c 8 -g 1 t2
xxd -c 5 -g 4 -l 23 t1
xxd -g 0 -l 20 t1
xxd -p t1
xxd short | xxd -r
xxd -g 1 t1 | xxd -r | cmp - t1
xxd -p t1 | xxd -r -p | cmp - t1
xxd -l 5 t1 | sed "s/: [0-9a-f]*/: 4142/" | xxd -r | xxd
echo "00000004: 4142" | xxd -r | xxd
END
)"
boot 'xxd /bin/hello | xxd -r | cmp - /bin/hello && echo geri aynı\recho "00000000: 41zz" | xxd -r\recho "ffffffffffffffff: 41" | xxd -r\rxxd -c 0 t1\rreadelf /bin/hello\rhead -c 100 /bin/hello > kesik\rreadelf kesik\rreadelf t1; echo durum $?\rrm kesik\r' 'shutdown\r'
expect 'geri aynı'
[ "$(printf '%s\n' "$out" | grep -cx -- '-: satır 1 hatalı')" -eq 2 ] || fail 'xxd -r'
expect 'kullanım: xxd .*'
expect 'tür        program \(EXEC\)'
expect 'işlemci    RISC-V, 64 bit'
expect 'başlangıç  0x20000[0-9a-f]+'
expect 'LOAD +0x[0-9a-f]+ +0x2000010000 .* r-x'
expect '\.text +0x2000010000 .*'
expect 'kesik: dosya bozuk ya da eksik'
expect 't1: ELF dosyası değil'
expect 'durum 1'

# One of every kind of instruction that our programs use; llvm-objdump gave the same text.
cat >target/codes.txt <<'END'
9736 add a4, a4, a3
13fd addi t2, t2, -1
7179 addi sp, sp, -48
0b28 addi a0, sp, 408
2501 addiw a0, a0, 0
9c29 addw s0, s0, a0
8d75 and a0, a0, a3
9a41 andi a2, a2, -16
c155 beqz a0, 0x100b4
ed11 bnez a0, 0x1002e
a061 j 0x1009c
9602 jalr ra, 0(a2)
8082 ret
6914 ld a3, 16(a0)
6502 ld a0, 0(sp)
4e41 li t3, 16
6685 lui a3, 0x1
4110 lw a2, 0(a0)
5a32 lw s4, 44(sp)
87ba mv a5, a4
8d55 or a0, a0, a3
e188 sd a0, 0(a1)
f406 sd ra, 40(sp)
038e slli t2, t2, 3
96fd srai a3, a3, 63
8109 srli a0, a0, 2
8d19 sub a0, a0, a4
9d19 subw a0, a0, a4
d984 sw s1, 48(a1)
c02a sw a0, 0(sp)
0000 unimp
8e35 xor a2, a2, a3
00b606b3 add a3, a2, a1
00460613 addi a2, a2, 4
0005861b addiw a2, a1, 0
01130e3b addw t3, t1, a7
0144b52f amoadd.d a0, s4, (s1)
02b535af amoadd.d.rl a1, a1, (a0)
40d5a5af amoor.w a1, a3, (a1)
00fe7e33 and t3, t3, a5
07fbf513 andi a0, s7, 127
00009617 auipc a2, 0x9
18068363 beqz a3, 0x101ee
00055463 bge a0, zero, 0x10074
00957663 bgeu a0, s1, 0x1007c
08054c63 blt a0, zero, 0x1010c
007e6363 bltu t3, t2, 0x1007e
000b9463 bnez s7, 0x10084
c01027f3 csrrs a5, time, zero
02b545b3 div a1, a0, a1
03245533 divu a0, s0, s2
02d2d63b divuw a2, t0, a3
0285453b divw a0, a0, s0
00000073 ecall
0230000f fence r, rw
0e10106f j 0x1197c
72e080e7 jalr ra, 1838(ra)
001b8503 lb a0, 1(s7)
000bc503 lbu a0, 0(s7)
0006be03 ld t3, 0(a3)
00039383 lh t2, 0(t2)
0086d683 lhu a3, 8(a3)
1406b62f lr.d.aq a2, (a3)
555557b7 lui a5, 0x55555
03042d03 lw s10, 48(s0)
fc44e703 lwu a4, -60(s1)
026383b3 mul t2, t2, t1
031297b3 mulh a5, t0, a7
02a5b633 mulhu a2, a1, a0
01c3e3b3 or t2, t2, t3
0c066593 ori a1, a2, 192
03b56d33 rem s10, a0, s11
02b676b3 remu a3, a2, a1
02b5753b remuw a0, a0, a1
1c910823 sb s1, 464(sp)
18e6b5af sc.d a1, a4, (a3)
01de3023 sd t4, 0(t3)
1c911c23 sh s1, 472(sp)
00a59533 sll a0, a1, a0
00369713 slli a4, a3, 3
0016959b slliw a1, a3, 1
007895bb sllw a1, a7, t2
00a025b3 slt a1, zero, a0
fc07a793 slti a5, a5, -64
0016b713 sltiu a4, a3, 1
00a03533 sltu a0, zero, a0
438d5c93 srai s9, s10, 56
4036d71b sraiw a4, a3, 3
011e5e33 srl t3, t3, a7
0013de13 srli t3, t2, 1
0116d61b srliw a2, a3, 17
0073543b srlw s0, t1, t2
40e78733 sub a4, a5, a4
4179093b subw s2, s2, s7
02072823 sw zero, 48(a4)
01784833 xor a6, a6, s7
fff3c393 xori t2, t2, -1
00051073 csrrw zero, 0x0, a0
0000100f fence.i
0000 unimp
2108 ?
END
python3 - target/codes <<'END'
import struct, sys
code = b''.join(bytes.fromhex(line.split()[0])[::-1] for line in open('target/codes.txt'))
names = b'\0.text\0'
sections = bytes(64) + struct.pack('<IIQQQQQQQQ', 1, 1, 6, 0x10000, 64, len(code), 0, 0, 2, 0)
sections += struct.pack('<IIQQQQQQQQ', 0, 3, 0, 0, 64 + len(code), len(names), 0, 0, 1, 0)
head = b'\x7fELF\2\1\1' + bytes(9) + struct.pack('<HHIQQQIHHHHHH', 2, 243, 1, 0x10000, 0, 64 + len(code) + len(names), 0, 64, 56, 0, 64, 3, 2)
open(sys.argv[1], 'wb').write(head + code + names + sections)
END
target/mkdisk "$DISK" target/codes || exit 1
boot 'objdump -d /bin/codes\rrm /bin/codes\robjdump /bin/hello | head -n 4\robjdump t1; echo durum $?\rhead -c 3000 /bin/hello > kesik\robjdump kesik\rrm kesik\robjdump -d /bin/web | tail -n 1\r' 'shutdown\r'
printf '%s\n' "$out" | sed -nE 's/^1[0-9a-f]{4}: ([0-9a-f]+) +/\1 /p' | diff target/codes.txt - || fail 'objdump'
expect '2000010000: [0-9a-f]+ +[a-z].*'
expect 't1: ELF dosyası değil'
expect 'durum 1'
expect 'kesik: dosya bozuk ya da eksik'
expect '[0-9a-f]+: [0-9a-f]+ +[a-z?].*'

# What a program asks the kernel for. Reports wait for their reader, so none of many gets lost; the
# kernel's memory is not in them.
boot 'strace cat t1 > /dev/null\rstrace cat yok; echo durum $?\rstrace sh -c "seq 3 | tail -n 1" > /dev/null\rstrace find / -name "*" 2> iz > /dev/null; tail -n 1 iz\rstrace hack\ryes | strace head -n 1\r' 'rm iz\rshutdown\r'
expect 'read_file\("t1", ".*"\.\.\.\) = [0-9]+'
expect 'read_file\("yok", ""\) = dosya bulunamadı'
expect 'durum 1'
expect 'spawn\("seq\\03"\) = [0-9]+'
expect 'bitti, durum 0'
expect 'write\("(\\0){16}", 0\) = geçersiz adres'
expect 'bitti, durum 137'
expect 'read_input\("y\\ny.*"\.\.\., 0\) = [0-9]+'
boot 'strace sh -c "i=0; while [ \$i -lt 300 ]; do i=\$((i+1)); cd .; cd .; cd .; cd .; cd .; cd .; cd .; cd .; cd .; cd .; done" 2>&1 | { sleep 5; grep -c "^change_folder"; }\r' 'shutdown\r'
expect '3000'

# Lines that arrive in several parts.
same "$(cat <<'END'
seq 9000 | grep -n -C 1 "^4.00$"
seq 9000 | grep -B 3 -A 1 "999$" | tail -n 5
seq 9000 | tr "\n" " " | grep -o " 899[0-9] " | tail -n 1
seq 9000 | tr "\n" " " | wc -w | tr -d " "
seq 9000 | tr -d "\n" | wc -c | tr -d " "
seq 9000 | sed -n '$p'
seq 9000 | sed '$d' | tail -n 1
seq 9000 | sed -n "/^8998/,\$p"
seq 9000 | sed 's/$/ x/' | cut -d " " -f 2 | sort -u
seq 9000 | cat | cut -c 2- | sort | tail -n 1
printf 'a\nb' | cat | grep -c ""
printf 'a\nb' | wc -lwc | tr -s " " | sed "s/^ //"
grep -c foo t1 yok t2 2>/dev/null
END
)"
# What never ends, a result before the end, and more than fits in the memory: of 8 MB, less than 6 are free.
boot 'yes | grep -m 2 y\ryes | grep -q y; echo bulundu $?\ryes abc | tr a x | cat | cut -c 1-2 | sed 2q\ryes çğ | head -n 20000 | tr ç c | grep -c "^cğ$"\rsh -c "echo kilk; sleep 60" | cat | tr k K | cut -c 1- | sed s/i/I/ | grep K\r' \
    '' '\003' 'seq 700000 | tr 0 o | wc\r' '' 'shutdown\r'
[ "$(printf '%s\n' "$out" | grep -cx y)" -eq 2 ] || fail 'grep -m'
expect 'bulundu 0'
[ "$(printf '%s\n' "$out" | grep -cx xb)" -eq 2 ] || fail 'sed q'
expect '20000'
expect 'KIlK'
expect '700000 satır, 700000 kelime, 4788895 bayt'

# Scripts must do the same as in this computer's shell.
cat >target/files/s1 <<'END'
mkdir betikler
cd betikler
printf 'elma 3\narmut 10\n\nkiraz  7 x\n' > a.txt
echo b > b.txt
mkdir k k/m
echo 1 > k/1.c
echo 2 > k/m/2.c
echo g > .gizli
x=5; y="a  b"
echo $x "$y" $y '$x' \$x ${x}y ${yok:-varsayilan} ${#y}
echo *.txt; echo "*.txt" '*'.txt \*.txt k/*/*.c k/* [ab].txt [!a]*.txt ?.txt *.yok .g*
echo $((x * 3 + 2)) $(( (x-1) % 3 )) $((-x)) $((x>3))
for i in 1 2 3; do echo "i=$i"; done
i=0; while [ $i -lt 3 ]; do i=$((i + 1)); if [ $i -eq 2 ]; then continue; fi; echo w$i; done
until [ $i = 0 ]; do i=$((i-1)); done; echo $i
if false; then echo a; elif test -d k; then echo dir; else echo c; fi
case abc.txt in *.c) echo c;; a*|b*) echo ab;; *) echo other;; esac
true && echo yes || echo no
false && echo yes || echo no
! true; echo $?
f() { echo "f $# $1"; return 3; }
f "bir iki" uc; echo $?
END
cat >target/files/s2 <<'END'
cd betikler
echo $# "$1" $2
for a in "$@"; do echo "[$a]"; done
for a; do echo "<$a>"; done
echo "$@" "$*"
shift; echo $1 $#
set -- p q r; echo $2 $#
cat a.txt | while read ad sayi kalan; do echo "$ad:$sayi:$kalan"; done
while read -r l; do echo "l=$l"; done < a.txt
{ echo bir; echo iki; } > k/out; cat k/out
for i in 1 2 3; do echo $i; done | sort -r | head -n 2
echo eklendi >> k/out; wc -l < k/out | tr -d ' '
x=$(cat a.txt | grep elma); echo "$x"
echo "ic: $(echo "a b" | tr a-z A-Z)" `echo eski`
rm k/out
v="*.txt"; echo $v "$v"
echo a#b # yorum
echo devam \
  eden
echo 'tek
satir'
[ -n "$x" -a -f a.txt ] && echo ve
[ -z "" ] && [ ! -e yok ] && echo bos
e=; echo "[$e]" [$e] ""x
echo "a\"b" a\ b '\'
END
cat >target/files/s3 <<'END'
cd betikler
fact() { if [ $1 -le 1 ]; then echo 1; else echo $(( $1 * $(fact $(($1 - 1))) )); fi; }
fact 6
for i in 1 2 3; do for j in 1 2 3; do [ $j = 2 ] && break; [ $i = 2 ] && continue 2; echo $i$j; done; done
grep -q elma a.txt && echo var; grep -q yok a.txt || echo yok
ls *.txt | xargs -n 1 echo dosya
x=1
x=$(x=2; echo $x)$x; echo $x
cd k; pwd | sed 's/.*k$/k/'; echo *; cd ..
true | false; echo $?
echo son; exit 4
echo gorunmez
END
cat >target/files/s4 <<'END'
cd betikler
printf 'inc=5\necho inc $1\n' > inc.sh
a() { echo $x; x=9; }
x=1; a; echo $x
echo ${x}1 "$x"'q'"w"
n=0; for f in k/* k/m/*; do [ -d $f ] && continue; n=$((n+1)); done; echo $n
if [ "$x" -gt 5 ] && [ "$x" -lt 10 ]; then echo arada; fi
case $x in [0-5]) echo az;; [6-9]) echo cok;; esac
seq 3 | while read i; do echo $i | cat; done
echo $(seq 5)
echo "$(seq 2)"
. ./inc.sh; echo $inc
sh inc.sh; echo $?
test 3 -ge 4; echo $?
echo a > /dev/null; echo b | cat > k/o; cat < k/o > k/p; cat k/p; rm k/o k/p
false; echo $?
END
cat >target/files/s5 <<'END'
mkdir betikler
cd betikler
f() { echo out $1; echo err $1 >&2; return 3; }
f 1 2> e; echo $?; cat e
f 2 2>> e 1> o; cat o e
f 3 > all 2>&1; cat all
f 4 2>&1 | sort
x=$(f 5 2>&1 >/dev/null); echo "[$x]"
{ f 6 2>/dev/null; f 7; } 2> e; cat e
{ echo a >&2; sh -c 'echo b >&2; echo c'; } 2> e > o; cat e o
for i in 1 2; do echo $i 1>&2; done 2> e; cat e
if true; then f 8; fi 2>/dev/null
echo 2 >o; cat o; echo 2>o; cat o; echo a2>o; cat o
cat yok 2>/dev/null || echo 'no file'
cd yok 2>/dev/null || echo 'no folder'
yokboyle 2>/dev/null; echo $?
echo yok | xargs cat 2> e; [ -s e ] && echo message
cat yok 2>&1 >/dev/null | grep -c yok
cd ..
rm -r betikler
END
cat >target/files/s6 <<'END'
sh -c 'set -e; echo a; false; echo b'; echo $?
sh -c 'set -e; false || echo c; false && echo x; ! true; if false; then :; fi; while false; do :; done; echo d'; echo $?
sh -c 'set -e; f() { false; echo in; }; f || echo no; f; echo x'; echo $?
sh -c 'set -e; x=$(false); echo x'; echo $?
sh -c 'set -e; false && true; x=1; echo e; true && false; echo x'; echo $?
sh -c 'set -e; set +e; false; echo f'
sh -c 'set -e; false | true; echo g; true | false; echo x'; echo $?
sh -c 'set -e; for i in 1 2; do echo $i; [ $i = 2 ]; done; echo x'; echo $?
sh -c 'set -e; { echo h; false; echo x; } | cat; echo i'
sh -c 'set -e; yokboyle 2>/dev/null; echo x'; echo $?
set -e -- p q; echo $2 $#; set +e
false; x=5; echo $?
{ echo 1; exit 3; } | cat; echo still
x=1
f() { echo "$x $y"; }
x=2 y=4 f
x=1 # some shells keep the 2 after a function
x=2 sh -c 'echo $x'; echo $x
unset q; q='a  b' sh -c 'echo "$q" $0 $1' m n; echo "[$q]"
printf 'echo $z $1\n' > s; chmod +x s; z=9 ./s k; rm s
x=2 echo $x
x=8 cd .; echo $x
END
cat >target/files/s7 <<'END'
x=5
cat <<E
a $x "q" 'r' \$x \\ \" $(echo "in  side") `echo b` $((x+1)) ${x}y
  two  *  ~  joined \
line

E
cat <<'E'
$x "q" 'r' \\ `no` \
E
cat <<-E | tr a-z A-Z
	tab $x
		E
cat <<A; cat << "B B"
first
A
second $x
B B
while read l; do echo "[$l]"; done <<E
one
two
E
f() { cat <<E
arg $1
E
}
f z
cat <<E > o 2>&1; cat o; rm o
to file
E
x=$(cat <<E
in $x
E
); echo "$x"
if true; then cat <<E
inside
E
fi
cat <<E
E
cat <<E || echo x
last
E
END
target/mkdisk "$DISK" target/files/s? || exit 1
same "$(cat <<'END'
sh s1
sh s2 "bir iki" uc dort
sh s3; echo $?
sh s4
x=5; echo "$x" | cat; echo ${x}a
sh -c 'echo $0 $1 $#' ad bir iki
cat s4 | wc -l | tr -d " "
seq 3 | xargs echo a
for i in a b; do echo $i; done > o && cat o; rm o
rm -r betikler
sh s5
sh s6
sh s7
END
)"

# The messages themselves, and what does not go with them.
boot 'cat yok 2> e\rcat e\rhack 2> e; echo sonra $?\rwc -l e\recho x 3> e\rcat yok 2>\rcat yok\rrm e\rshutdown\r'
[ "$(printf '%s\n' "$out" | grep -cx 'yok: dosya bulunamadı')" -eq 2 ] || fail '2>'
expect '.*hack durdu: .*'
expect '0 e'
expect '3> yanlış yerde'
expect '2> yanlış yerde'

# At the keyboard, << asks for more lines, and an error does not end the session after set -e.
boot 'cat <<E\rbir $((1+1))\rE\rset -e\rfalse\recho burada $?\rset -u\rcat <<E &\rarka $((2+2))\rE\r' 'printf "cat <<E\\nx\\n" > s\rsh s\rrm s\rshutdown\r'
expect 'bir 2'
expect 'burada 1'
expect 'set -u: yalnızca set -e ve set \+e var'
expect '(.*> )?arka 4'
expect 's: sonu eksik'

# What only a person at the keyboard sees: Tab, lines that go on, Ctrl-C, and scripts as commands.
# The network card and the shell keep what they need the first time, so arp and Tab come first.
boot 'arp\rls bi\t\rmem\recho "echo merhaba \\$1; exit 7" > betik\r./betik Ali; chmod +x betik; ./betik Ali; echo $?\recho uzun "a\rb"\rif true; then\recho içeride\rfi\recho "yarım' \
    '\003echo tamam\rcat bet\t| wc -w\rhack; echo sonra $?\r{ sleep 1; echo arkadan; } &\r' 'fi\rmem\rexit\r' 'rm betik\rshutdown\r'
expect './betik: çalıştırma izni yok, vermek için: chmod \+x ./betik'
expect 'merhaba Ali'
expect '7'
expect '\.\.\. b"'
expect 'uzun a'
expect 'içeride'
expect 'tamam'
expect '> cat betik \| wc -w'
expect 'sonra 137'
expect '(.*> )?arkadan'
expect 'fi yanlış yerde'
no_leak
boot 'while true; do :; done; echo görünmez\r' '\003' 'while true; do sleep 0.1; done\r' '\003' \
    'sleep 20 | cat; echo görünmez\r' '\003echo $?\r' 'x=$(sleep 20)\r' '\003shutdown\r'
expect '130'
[ "$(printf '%s\n' "$out" | grep -cx 'durduruldu')" -eq 4 ] || fail 'Ctrl-C'
printf '%s\n' "$out" | grep -qx 'görünmez' && fail 'commands after Ctrl-C'

# Dates. The clock counts seconds, so there is a pause between the files.
boot 'mkdir z\rcd z\recho 1 > a\rsleep 1.1\recho 2 > b\rmkdir c\rls -t | head -n 2 | sort | paste -s -d, -\rfind . -newer a -type f\rfind /bin/ls -mtime 0\rfind a -mtime +0\rsleep 1.1\rtouch a\rls -t | head -n 1\rls -l a | cut -f 4\rstat b\rcd ..\r' 'rm -r z\rshutdown\r'
expect 'b,c/'
expect './b'
expect '/bin/ls'
expect 'a'
expect "$(date +%F) [0-9]{2}:[0-9]{2}"
expect '  son değişiklik: [0-9]+ .* [0-9]{2}:[0-9]{2}:[0-9]{2}'

# Arrow keys bring back earlier commands and move in the line.
up='\033[A' down='\033[B' right='\033[C' left='\033[D'
boot "echo bir\recho iki\r$up$up\r$up$up$up$up$up$up$down\177\177ki üç\r" \
    "eho çark$left$left$left$left$left$left${left}c\033[F!\033[HX$left\033[3~\r$up$left\177ş\r$up$down\recho a$left$left$right\033[5~b\rshutdown\r"
[ "$(printf '%s\n' "$out" | grep -cx bir)" -eq 2 ] || fail 'history'
expect 'iki üç'
expect 'çark!'
expect 'çarş!'
expect 'ba'

# The same keys must change a file as in this computer's vi.
printf 'bir iki  uc, dort\n  bes alti\n\nyedi (sekiz) dokuz\non bir\nson satir\n' >target/vi.txt
number=0
while IFS= read -r line; do
    number=$((number + 1))
    cp target/vi.txt "target/vi$number"
    printf "$line:wq\r" >target/keys
    vim -u NONE -N -i NONE -n -s target/keys "target/vi$number" >/dev/null 2>&1 </dev/null
    boot "printf 'bir iki  uc, dort\\\\n  bes alti\\\\n\\\\nyedi (sekiz) dokuz\\\\non bir\\\\nson satir\\\\n' > v\rvi v\r" "$line:wq\r" 'clear\rcat -E v\rrm v\rshutdown\r'
    printf '%s\n' "$out" | sed -n '/cat -E v$/,/rm v$/p' | sed '1d;$d;s/\$$//' | cmp - "target/vi$number" || fail "vi: $line"
done <<'END'
wcwIKI\033wdwjddjp
2dwA!\033jjJx3Gofoo\rbar\033kP
yyjp2jyw$pGo\033iend\033ggOilk\033
/bir\rnxx?iki\rD4GfsrSt)~Gkx
jw2x$XebiZ\033GddkddP0C new\033
yej$p3Gp:4\r2dd2Gwcc!\033k^d$
lly2lP3p2jdGggG
END
# u is missing above, because vi takes back all keys of a script at once. The screen shows the messages.
boot 'echo bir iki > v\rvi v\r' 'dwxuuiş\033[D\033[C\177ç\033oyeni\033u:q\r' ':wq\rcat -E v\rvi v\r' 'ddix\033:q!\rcat v\rrm v\rshutdown\r'
expect 'çbir iki\$'
expect 'çbir iki'
printf '%s\n' "$out" | grep -q 'KAYDEDİLMEDİ! :w kaydeder' || fail 'vi: unsaved'

# Users, on a disk of their own, because from the first one on there is a login. These passwords exist only here.
DISK=target/users.img
rm -f "$DISK"
target/mkdisk "$DISK" target/user/* || exit 1
boot 'echo sir > sir\rchmod 600 sir\rchmod +x yok\radduser Ali\radduser ali\r' 'kok1\rkok1\rali1\rali2\r' \
    'adduser ali\rali1\rali1\r' 'ls -l /etc /home /bin/su sir\rexit\r' 'ali\ryanlis\r' 'shutdown\rx\rali\rali1\r' \
    'whoami\rcat /sir /etc/passwords\recho x > /bin/ls\recho x > a\rcat ~/a\rchmod o-r a\rls -l\rshutdown\r'
expect "ad küçük harfle başlar.*"
expect 'iki parola aynı değil'
[ "$(printf '%s\n' "$out" | grep -cx 'ad ya da parola yanlış')" -eq 2 ] || fail 'login'
expect 'ali'
expect '/sir: izin yok'
expect '/etc/passwords: izin yok'
expect '/bin/ls: izin yok'
expect 'x'
printf '%s\n' "$raw" | grep -qE '^-rw-------.root.[0-9]+.*passwords$' || fail 'passwords are open'
printf '%s\n' "$raw" | grep -qE '^drwx------.ali.0.*ali/$' || fail 'home'
printf '%s\n' "$raw" | grep -qE '^-rwsr-xr-x.root.*su$' || fail 'su has no rights'
printf '%s\n' "$raw" | grep -qE '^-rw-r-----.ali.2.*a$' || fail 'chmod'
printf '%s\n' "$raw" | grep -qE 'kok1|ali1' && fail 'a password on the screen'
# Whoever watches su would see the passwords, so it must not get root's rights then.
boot 'ali\rali1\r' 'strace su -c whoami\rkok1\r' 'shutdown\r'
expect '/etc/passwords: izin yok'
expect 'read_file\("/etc/passwords", ""\) = izin yok'
printf '%s\n' "$out" | grep -qx root && fail 'strace su'
# How a password looked when it was stored with fewer rounds; at the end, ali gets it.
old=$(python3 -c 'import hashlib; print(hashlib.pbkdf2_hmac("sha256", b"yeni", b"tuz", 20000).hex())')
boot 'ali\rali1\r' 'su -c whoami\ryanlis\r' 'su -c "whoami; cat /sir"\rkok1\r' 'su\rkok1\r' '\003echo $?hala\rloop &\rchown ali sir\rcd /\rchown ali sir\rexit\r' \
    'cat /sir\rkill $(ps | grep loop | cut -d " " -f 1)\rpasswd\rali1\ryeni\ryeni\r' 'su ali -c "echo $((40+2))"\ryeni\r' 'su\rkok1\r' "$(printf 'sed -i "s/^ali:.*/ali:20000:tuz:%s/" /etc/passwords\\rls /home\\rshutdown\\r' "$old")"
expect 'parola yanlış'
expect 'root'
[ "$(printf '%s\n' "$out" | grep -cx sir)" -eq 2 ] || fail 'su'
expect '0hala'
expect '[0-9]+: durdurulamaz'
expect 'parola değişti'
expect '42'
# Whoever ends their own login is out, and nothing they started gets the next password.
boot 'ali\ryeni\r' 'login\rali\ryeni\r' 'loop &\rsh\r' 'kill 1\r' 'root\rkok1\r' 'whoami\rps | grep -c " sh"\rcut -d : -f 1,2 /etc/passwords\rcp -v /etc/passwords /kopya\rls -l /kopya\recho once$(ps | grep -c loop)\rdeluser -r ali\recho sonra$(ps | grep -c loop)\rls /home | wc -l\rshutdown\r'
# Without root's rights it cannot read the passwords. That must end it, and not look like an empty file:
# passwd uses the same function and would save the file without the other users.
expect '/etc/passwords: izin yok'
expect 'Merhaba root! .*'
expect 'root'
expect '1'
expect '0'
expect 'root:600000'
expect 'ali:600000'
# The programs of a removed user end, and the copy of a secret is one too.
expect 'once1'
expect 'sonra0'
printf '%s\n' "$raw" | grep -qE '^-rw-------.root.[1-9][0-9]*.*kopya$' || fail 'the copy is open'
DISK=target/test.img

# Every program must be in the help.
boot 'help -a\rhelp sort yok\r' 'shutdown\r'
for program in target/user/*; do expect "  $(basename "$program") +[^ ].*"; done
expect 'yok: böyle bir komut yok'

# The programs in a pipe run at the same time, end together and give all their memory back.
boot 'cat t1 | cat\rmem\rhello | head -n 2\rcat /bin/web | cat | cat | sha256sum\rls /bin | yok\ryes | yok | cat\rcat yok | wc -l\rps | grep sh\rhelp | grep -c Boru\r| cat\rcat t1 >\rcat < yok\recho a > yok/b\rseq 9 | grep 5 &\r' \
    'yes > dolu\r' '\003' 'ls dolu\rcat t1 | | cat\rmem\rshutdown\r'
no_leak
expect 'sayıyorum: 1'
printf '%s\n' "$out" | grep -q 'sayıyorum: 3' && fail 'hello did not end'
expect "$(shasum -a 256 <target/user/web | cut -d ' ' -f 1)  -"
[ "$(printf '%s\n' "$out" | grep -c 'bilinmeyen komut: yok (help yaz)$')" -eq 2 ] || fail 'unknown command in a pipe'
expect 'yok: dosya bulunamadı'
expect '0'
expect '1 sh.*'
expect '1'
[ "$(printf '%s\n' "$out" | grep -c '^[|>] yanlış yerde$')" -eq 3 ] || fail 'wrong syntax'
expect 'yok/b: böyle bir klasör yok'
expect '(.*> )?5'
expect 'dolu: dosya bulunamadı'

# What differs from this computer's tools on purpose. Types the lines after > and compares everything.
cat >target/want.txt <<'END'
> mkdir k
> cp t1 k/.gizli
> cp t3 k/a
> cp t1 k/b
> ls k
a
b
> ls -a k
.gizli
a
b
> ls -l k
36	a
64	b
> ls -lSr k
36	a
64	b
> ls yok
yok: dosya bulunamadı
> ls -R k
k:
a
b
> du k
164	k
> wc -l t1
6 t1
> wc -lc t1 t3
6 64 t1
6 36 t3
12 100 toplam
> tr [:lower:] [:upper:] t4
X 3
Y 1
Z 2
W 10
> tr -cd "[:digit:]\n" t4
3
1
2
10
> tr -s a-z t1
fo bar 12
Fo baz 7

ab/x a.c abc
cdcdx  abab 100
the end fo
> rm -v k/a
silindi: k/a
> rm k
k: bu bir klasör
> cp k m
k: bu bir klasör (cp -r kullan)
> cp -rv k m
k/.gizli -> m/.gizli
k/b -> m/b
> sed -i s/foo/yeni/ t1
> head -1 t1
yeni bar 12
> grep -r yeni k t1
t1:yeni bar 12
t1:the end yeni
> expr "2 < 3"
1
> expr 3 != 3
0
> base64 -w 8 t4
eCAzCnkg
MQp6IDIK
dyAxMAo=
> sleep 0.1
> rm -rf k m
> shutdown
END
printf 'x 3\ny 1\nz 2\nw 10\n' >target/t4
target/mkdisk "$DISK" target/t4 || exit 1
boot "$(sed -n 's/^> //p' target/want.txt | sed 's/[\\%]/&&/g;s/$/\\r/' | tr -d '\n')"
printf '%s\n' "$out" | sed -n '/^> /,$p' | diff target/want.txt - || fail 'own output'

# Programs from the time before /bin move there, but the user's own file with such a name stays.
boot 'cp /bin/hello hello\rwrite wc benim\rshutdown\r'
target/mkdisk "$DISK" target/user/* || exit 1
boot 'ls -l\rcat wc\rmkdir bos\rcd bos\rhello\rhead /wc\rshutdown\r'
expect '0.bin/'
expect '6.wc'
[ "$(printf '%s\n' "$out" | grep -cx 'benim')" -eq 2 ] || fail 'own file'
expect 'merhaba, ben bir kullanıcı programıyım'
printf '%s\n' "$out" | grep -qE '^[0-9]+.(hello|sort)$' && fail 'programs in the root'

# Disks in the older formats must keep their files.
for version in 1 2 3; do
    old=target/old.img
    rm -f "$old"*
    python3 - "$old" $version <<'END'
import struct, sys
data = b'eski veri\n' * 100
if sys.argv[2] == '1':
    disk = b'PELOS FS 1'.ljust(512, b'\0') + bytes(64) + b'a.txt'.ljust(56, b'\0') + struct.pack('<Q', len(data))
    disk = disk.ljust((9 + 128) * 512, b'\0') + data
    disk = disk.ljust((9 + 64 * 128) * 512, b'\0')
elif sys.argv[2] == '2':
    disk = b'PELOS FS 2'.ljust(16, b'\0') + struct.pack('<QQ', 1, 512)
    disk = disk.ljust(512, b'\0') + bytes(128) + b'a.txt'.ljust(112, b'\0') + struct.pack('<QQ', 2, len(data))
    disk = disk.ljust(1024, b'\0') + data
else:
    disk = (b'PELOS FS 3'.ljust(16, b'\0') + struct.pack('<QQ', 1, 4096)).ljust(4096, b'\0')
    # A file may stand before its folder in the list.
    for name, start, size in (b'k/a.txt', 2, len(data)), (b'k/', 0, 0), (b'a.txt', 2, len(data)):
        disk += name.ljust(112, b'\0') + struct.pack('<QQ', start, size)
    disk = disk.ljust(8192, b'\0') + data
open(sys.argv[1], 'wb').write(disk)
END
    target/mkdisk "$old" target/user/cat target/user/sh target/user/shutdown target/user/wc || exit 1
    [ -f "$old.v$version" ] || fail 'backup of the old disk'
    DISK=$old
    boot 'cat a.txt\rcat k/a.txt | wc -l\rshutdown\r'
    [ $version = 3 ] && expect '100'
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
boot "$page$page$page$page" 'while ps | grep -q web; do sleep 0.2; done; shutdown\r'
[ "$(printf '%s\n' "$out" | grep -c 'HTTP/1.0 200 OK')" -eq 4 ] || fail 'parallel downloads'
# Their packets mix on the screen, so only the total can be checked.
[ "$(printf '%s\n' "$out" | wc -c)" -ge $((4 * $(wc -c <target/page.txt))) ] || fail 'parallel pages'

# Into a file goes only the page, and an error page does not count.
boot 'web 10.0.2.2:18099/page.txt | sha256sum\rweb 10.0.2.2:18099/yok > hata.txt\r' 'wc -c hata.txt\rrm hata.txt\rshutdown\r'
expect "$(shasum -a 256 <target/page.txt | cut -d ' ' -f 1)  -"
expect 'sayfa alınamadı'

# A server that cannot prove who it is must not get the request.
openssl req -x509 -newkey rsa:2048 -nodes -keyout target/key.pem -out target/cert.pem -days 2 -subj /CN=10.0.2.2 2>/dev/null
openssl s_server -accept 18097 -cert target/cert.pem -key target/key.pem -tls1_3 -www >target/s_server.txt 2>&1 &
secure=$!
trap 'kill $server $secure' EXIT
boot 'web https://10.0.2.2:18097/\r' '' 'shutdown\r'
expect 'sunucunun kimliği doğrulanamadı, bağlantı kesildi'
# The rest needs the internet.
if curl -fsm 10 https://example.com >/dev/null; then
    boot 'web https://example.com > e.html\r' '' 'grep -c "Example Domain" e.html\rrm e.html\rshutdown\r'
    expect 1
else
    echo 'no internet: https was not tested' >&2
fi

# apt, with a copy of the real packages and a damaged one.
while read -r name size sum about; do
    [ "$(shasum -a 256 <"packages/$name")" = "$sum  -" ] || fail "run packages.sh: $name"
done <packages/index.txt
rm -rf target/packages
mkdir target/packages
cp packages/index.txt packages/2048 packages/life target/packages
echo 'bad 6 00 bozuk' >>target/packages/index.txt
echo 'ls 6 00 sahte' >>target/packages/index.txt
echo hello >target/packages/bad
boot 'mkdir apt\rwrite apt/source http://10.0.2.2:18099/packages\rapt search oyunu\rapt install 2048 bad ls life\r' \
    'life 2 | tail -n 1\rapt remove life ls\rlife\rapt list\r2048\r' 'q' 'which 2048 bad\rapt remove 2048\rrm -r apt\rshutdown\r'
expect '2048 +2048 oyunu: .* \(5\.[0-9]K\)'
expect '2048 kuruldu .*'
expect 'bad: inen dosya bozuk, kurulmadı'
expect 'ls: sistemin kendi programı, değiştirilmedi'
expect 'tur 2'
expect 'life silindi'
expect 'ls: apt ile kurulmamış'
expect 'bilinmeyen komut: life \(help yaz\)'
expect '2048 +2048 oyunu: [^(]*'
expect 'oklar ya da w a s d: .*'
expect '/bin/2048'
printf '%s\n' "$out" | grep -qx '/bin/bad' && fail 'damaged package'
echo 'bozuk ../x' >target/packages/index.txt
boot 'mkdir apt\rwrite apt/source http://10.0.2.2:18099/packages\rapt search\r' 'rm -r apt\rshutdown\r'
expect 'paket listesi bozuk'

# The crash command exists only in this build.
./build-img.sh "$image" --features selftest || exit 1
boot 'crash okuma\r'
expect 'çekirdek durdu: okuma hatası \(scause=0xd, komut=0x802[0-9a-f]+, adres=0x0\)'
boot 'crash kod\r'
expect 'çekirdek durdu: yazma hatası \(scause=0xf, komut=0x802[0-9a-f]+, adres=0x802[0-9a-f]+\)'
boot 'crash veri\r'
expect 'çekirdek durdu: çalıştırma hatası \(scause=0xc, komut=(0x802[0-9a-f]+), adres=\1\)'
boot 'crash yığın\r'
expect 'çekirdek durdu: yığın taşması \(scause=0x[df], komut=0x802[0-9a-f]+, adres=0x802[0-9a-f]+\)'
echo PASS
