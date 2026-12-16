//! Embeds the Windows application manifest into mochi.exe, with UIAccess switched on when MOCHI_UIACCESS=1.

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=mochi.manifest");
    println!("cargo:rerun-if-env-changed=MOCHI_UIACCESS");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let source = fs::read_to_string("mochi.manifest").expect("reading app/mochi.manifest");
    let manifest = if env::var("MOCHI_UIACCESS").as_deref() == Ok("1") {
        assert!(source.contains(r#"uiAccess="false""#), "mochi.manifest must declare uiAccess=\"false\"");
        source.replace(r#"uiAccess="false""#, r#"uiAccess="true""#)
    } else {
        source
    };
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is set by cargo")).join("mochi.manifest");
    fs::write(&out, manifest).expect("writing the manifest to OUT_DIR");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", out.display());
    // The manifest carries its own trustInfo; stop the linker from adding a second one.
    println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
}
