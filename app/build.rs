//! Embeds Mochi's icon and the Windows application manifest into mochi.exe, with UIAccess switched on when
//! MOCHI_UIACCESS=1 and the identity package's publisher taken from MOCHI_IDENTITY_PUBLISHER when set.

use std::env;
use std::fs;
use std::path::PathBuf;

const ICON: &str = "../assets/brand/mochi.ico";

fn main() {
    println!("cargo:rerun-if-changed=mochi.manifest");
    println!("cargo:rerun-if-changed={ICON}");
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
    let folder = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is set by cargo"));
    let resources = folder.join("mochi.res");
    fs::write(&resources, icon_resources(&fs::read(ICON).expect("reading mochi.ico"))).expect("writing mochi.res");
    println!("cargo:rustc-link-arg-bins={}", resources.display());
    let out = folder.join("mochi.manifest");
    fs::write(&out, manifest).expect("writing the manifest to OUT_DIR");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", out.display());
    // The manifest carries its own trustInfo; stop the linker from adding a second one.
    println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
}

/// A compiled resource file (.res) with the pictures of the .ico file `ico`, and the icon that lists them as number 1.
/// Written here because the resource compiler, unlike the linker, is not always installed with Rust's needs.
fn icon_resources(ico: &[u8]) -> Vec<u8> {
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    const ENTRY: usize = 16;
    let long = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().expect("four bytes")) as usize;
    let count = usize::from(u16::from_le_bytes([ico[4], ico[5]]));
    // Every .res file opens with an empty resource.
    let mut out = resource(0, 0, &[]);
    let mut group = ico[..6].to_vec();
    for i in 0..count {
        let entry = 6 + i * ENTRY;
        let (size, start) = (long(entry + 8), long(entry + 12));
        let id = i as u16 + 1;
        out.extend(resource(RT_ICON, id, &ico[start..start + size]));
        // The list names each picture by its id where the file has its place.
        group.extend(&ico[entry..entry + 12]);
        group.extend(id.to_le_bytes());
    }
    out.extend(resource(RT_GROUP_ICON, 1, &group));
    out
}

/// One resource with its header, padded to a multiple of four bytes.
fn resource(kind: u16, id: u16, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(32 + data.len().next_multiple_of(4));
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    // 0xFFFF: a number follows, not a name.
    for part in [0xFFFF, kind, 0xFFFF, id] {
        out.extend(part.to_le_bytes());
    }
    // Data version, memory flags, language, version and characteristics: none matter to Windows today.
    out.extend([0; 16]);
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
    out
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
