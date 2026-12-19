//! Embeds the Windows application manifest into mochi.exe, with UIAccess switched on when MOCHI_UIACCESS=1 and the
//! identity package's publisher taken from MOCHI_IDENTITY_PUBLISHER when set.

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=mochi.manifest");
    println!("cargo:rerun-if-env-changed=MOCHI_UIACCESS");
    println!("cargo:rerun-if-env-changed=MOCHI_IDENTITY_PUBLISHER");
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
    let manifest = match env::var("MOCHI_IDENTITY_PUBLISHER") {
        Ok(publisher) if !publisher.is_empty() => with_publisher(&manifest, &escape(&publisher)),
        _ => manifest,
    };
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is set by cargo")).join("mochi.manifest");
    fs::write(&out, manifest).expect("writing the manifest to OUT_DIR");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", out.display());
    // The manifest carries its own trustInfo; stop the linker from adding a second one.
    println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
}

/// The manifest with the `<msix>` element's publisher replaced by `publisher` (already XML-escaped).
fn with_publisher(manifest: &str, publisher: &str) -> String {
    const ATTRIBUTE: &str = r#"publisher=""#;
    let msix = manifest.find("<msix ").expect("mochi.manifest must have an <msix> element");
    let start =
        msix + manifest[msix..].find(ATTRIBUTE).expect("the <msix> element must have a publisher") + ATTRIBUTE.len();
    let end = start + manifest[start..].find('"').expect("the publisher must end with a quote");
    format!("{}{publisher}{}", &manifest[..start], &manifest[end..])
}

/// `text` safe inside an XML attribute.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}
