use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=memory-rp2040.x");
    println!("cargo:rerun-if-changed=memory-rp2350.x");
    let memory = if cfg!(feature = "rp2350") {
        include_bytes!("memory-rp2350.x").as_slice()
    } else {
        include_bytes!("memory-rp2040.x").as_slice()
    };
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("memory.x"), memory).unwrap();
    println!("cargo:rustc-link-search={}", out.display());
    println!("cargo:rustc-link-arg=-Tlink.x");
    if cfg!(feature = "rp2040") {
        println!("cargo:rustc-link-arg=-Tlink-rp.x");
    }
}
