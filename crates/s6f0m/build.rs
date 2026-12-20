fn main() {
    println!("cargo:rerun-if-changed=../../runtime/rp2040_runtime.bin");
    println!("cargo:rerun-if-changed=../../fogs/Halo.fog");
    println!("cargo:rerun-if-changed=../../fogs/Beacon.fog");
    println!("cargo:rerun-if-changed=../../fogs/Npxlm.fog");
    println!("cargo:rerun-if-changed=../../fogs/Thermo.fog");
}
