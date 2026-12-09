fn main() {
    println!("cargo:rerun-if-changed=../../shaders/hud.vert.spv");
    println!("cargo:rerun-if-changed=../../shaders/hud.frag.spv");
    println!("cargo:rerun-if-changed=../../shaders/tonemap.vert.spv");
    println!("cargo:rerun-if-changed=../../shaders/tonemap.frag.spv");
}
