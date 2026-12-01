// Compiles the frozen C code (tests/fuzz/*_ref.c) at -O2 so the
// benchmarks compare like with like.
fn main() {
    let fuzz = "../../tests/fuzz";
    println!("cargo:rerun-if-changed={fuzz}/gip_codec_ref.c");
    println!("cargo:rerun-if-changed={fuzz}/gip_codec_ref.h");
    println!("cargo:rerun-if-changed={fuzz}/mtnet_activity_ref.c");
    println!("cargo:rerun-if-changed={fuzz}/mtnet_activity_ref.h");
    cc::Build::new()
        .file(format!("{fuzz}/gip_codec_ref.c"))
        .file(format!("{fuzz}/mtnet_activity_ref.c"))
        .include(fuzz)
        .include(format!("{fuzz}/include"))
        .opt_level(2)
        .warnings(false)
        .compile("gip_codec_ref");
}
