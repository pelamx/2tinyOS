fn main() {
    println!("cargo:rerun-if-changed=linker.ld");
    // The rest only makes the file smaller. nmagic leaves out the padding between segments, which
    // matters only to systems that map files directly.
    for arg in ["-Tlinker.ld", "--nmagic", "--icf=all", "-znosectionheader", "-znognustack"] {
        println!("cargo:rustc-link-arg={arg}");
    }
}
