use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/io.c");
    println!("cargo:rerun-if-env-changed=HARP_ATXMEGA_MCU");
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("avr") {
        return;
    }
    let mcu =
        env::var("HARP_ATXMEGA_MCU").expect("use examples/atxmega/build.sh to select the MCU");
    assert!(
        [
            "atxmega32a4u",
            "atxmega64a4u",
            "atxmega128a4u",
            "atxmega128a1u"
        ]
        .contains(&mcu.as_str()),
        "unsupported ATxmega MCU {mcu}"
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    let object = out.join("io.o");
    let mut gcc = Command::new("avr-gcc");
    gcc.arg(format!("-mmcu={mcu}"))
        .args(["-std=gnu11", "-Os", "-Wall", "-Wextra", "-Werror"]);
    for feature in ["BEHAVIOR_HW2", "CLOCK_OUTPUT", "TIME_CODE"] {
        if env::var_os(format!("CARGO_FEATURE_{feature}")).is_some() {
            gcc.arg(format!("-DHARP_{feature}"));
        }
    }
    let status = gcc
        .args(["-c", "src/io.c", "-o"])
        .arg(&object)
        .status()
        .expect("run avr-gcc");
    assert!(status.success(), "compile ATxmega peripherals");
    let status = Command::new("avr-ar")
        .arg("crs")
        .arg(out.join("libharp_atxmega_io.a"))
        .arg(object)
        .status()
        .expect("run avr-ar");
    assert!(status.success(), "archive ATxmega peripheral object");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=harp_atxmega_io");
    println!("cargo:rustc-link-lib=c");
    println!("cargo:rustc-link-lib={mcu}");
}
