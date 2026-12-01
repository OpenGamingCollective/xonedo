// Compiles the frozen C codec (tests/fuzz/gip_codec_ref.c) at -O2 so the
// benchmarks compare like with like.
fn main() {
    let fuzz = "../../tests/fuzz";
    println!("cargo:rerun-if-changed={fuzz}/gip_codec_ref.c");
    println!("cargo:rerun-if-changed={fuzz}/gip_codec_ref.h");
    cc::Build::new()
        .file(format!("{fuzz}/gip_codec_ref.c"))
        .include(fuzz)
        .include(format!("{fuzz}/include"))
        .opt_level(2)
        .warnings(false)
        .compile("gip_codec_ref");
}
