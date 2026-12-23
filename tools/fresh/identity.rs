//! Mochi's identity package: the package with external location that gives `mochi.exe` package identity (which
//! Windows requires before it lets Pings read notifications), how to build one, and how to put it in place.

use std::fs;
use std::path::{Path, PathBuf};

use mochi_windows::crypto::sha256;
use mochi_windows::identity::{self, Registered};

/// The package's name; `app/mochi.manifest` names the same package.
pub const NAME: &str = "MochiShell.Identity";
/// The one application in the package; `app/mochi.manifest` names the same one.
pub const APPLICATION: &str = "Mochi";
/// The package's version. Raise it with every change to what the package holds: the same version is left as it is
/// where it is registered.
pub const VERSION: [u16; 4] = [1, 0, 1, 0];
/// The publisher of a build made without `MOCHI_IDENTITY_PUBLISHER`. Not the OID publisher Windows wants for unsigned
/// packages: Windows will not start an exe whose manifest names that publisher, so identity always needs a signature.
pub const DEFAULT_PUBLISHER: &str = "CN=Mochi Shell";
/// This build's publisher: `MOCHI_IDENTITY_PUBLISHER` when it was built (release builds set it to the signing
/// certificate's subject), otherwise the default. `app/build.rs` puts the same one into mochi.exe's manifest.
pub const PUBLISHER: &str = match option_env!("MOCHI_IDENTITY_PUBLISHER") {
    Some(publisher) if !publisher.is_empty() => publisher,
    _ => DEFAULT_PUBLISHER,
};

/// The signed package `MOCHI_IDENTITY_PACKAGE` named when this build was made (see build.rs); empty when none.
static SIGNED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/identity.msix"));

const MANIFEST: &str = "AppxManifest.xml";
const BLOCK_MAP: &str = "AppxBlockMap.xml";
const CONTENT_TYPES: &str = "[Content_Types].xml";
/// Mochi's picture, which Windows shows beside its name. The manifest and block map write `\` for the `/` of the ZIP.
const PICTURE: &str = "Assets/Mochi.png";
static PICTURE_DATA: &[u8] = include_bytes!("../../assets/brand/mochi.png");
/// The block map hashes files in blocks of this size.
const BLOCK: usize = 64 * 1024;
/// The size of a ZIP local file header before its file name.
const LOCAL_HEADER: usize = 30;

/// What putting the identity package in place did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// This build carries no signed package, so there was nothing to register.
    NoPackage,
    /// The same package was already registered for the folder.
    Kept,
    Registered,
}

/// Whether this build carries a signed identity package.
pub fn carries_signed() -> bool {
    !SIGNED.is_empty()
}

/// Every identity package registered for this user, whatever its publisher or folder.
pub fn registered() -> Result<Vec<Registered>, String> {
    identity::find(NAME)
}

/// Registers this build's signed identity package for the programs in `dir`, replacing one registered for the same
/// folder or by the same publisher, and keeping the same version already registered there.
pub fn register_signed(dir: &Path) -> Result<Outcome, String> {
    if !carries_signed() {
        return Ok(Outcome::NoPackage);
    }
    put(SIGNED, dir)
}

/// Like `register_signed`, with a signed package file (say, signed with a test certificate trusted on this PC). Its
/// publisher must be this build's, or `mochi.exe` gets no identity from it.
pub fn register_file(package: &Path, dir: &Path) -> Result<Outcome, String> {
    let bytes = fs::read(package).map_err(|e| format!("cannot read {}: {e}", package.display()))?;
    put(&bytes, dir)
}

/// Removes the identity packages registered for the programs in `dir`; returns how many went.
pub fn remove_for(dir: &Path) -> Result<usize, String> {
    let owned: Vec<Registered> = registered()?.into_iter().filter(|package| belongs(package, PUBLISHER, dir)).collect();
    if identity::has_identity() && !owned.is_empty() {
        // Windows ends a package's processes when it removes the package, this one included (seen with `mochi
        // identity remove`): a hidden PowerShell, which has no identity, removes it once this process has gone.
        let names: Vec<&str> = owned.iter().map(|p| p.full_name.as_str()).collect();
        remove_later(&removal_command(&names)?)?;
        return Ok(owned.len());
    }
    for package in &owned {
        identity::remove(&package.full_name)?;
    }
    Ok(owned.len())
}

/// The PowerShell command that removes the packages `full_names` after about 3 s; only for plain package full
/// names (letters, digits, `.`, `_`, `-`).
fn removal_command(full_names: &[&str]) -> Result<String, String> {
    let plain = |name: &&str| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    if let Some(bad) = full_names.iter().find(|name| !plain(name)) {
        return Err(format!("will not remove \"{bad}\": it is not a package full name"));
    }
    let removals: Vec<String> = full_names.iter().map(|name| format!("Remove-AppxPackage -Package '{name}'")).collect();
    Ok(format!("Start-Sleep -Seconds 3; {}", removals.join("; ")))
}

fn remove_later(command: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    /// No console window; the child outlives this process all the same.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let system = std::env::var_os("SystemRoot").ok_or("SystemRoot is not set")?;
    let powershell = Path::new(&system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    std::process::Command::new(powershell)
        .args(["-NoProfile", "-NonInteractive", "-Command", command])
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
        .map_err(|e| format!("cannot start removing the identity package: {e}"))
}

/// Writes this build's unsigned package (its publisher is `PUBLISHER`) to `path`, for signing.
pub fn pack(path: &Path) -> Result<(), String> {
    fs::write(path, package(PUBLISHER)).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn put(bytes: &[u8], dir: &Path) -> Result<Outcome, String> {
    let replaced = match plan(&registered()?, PUBLISHER, dir) {
        Plan::Keep => return Ok(Outcome::Kept),
        Plan::Register { replace } => replace,
    };
    for full_name in &replaced {
        identity::remove(full_name)?;
    }
    let file = std::env::temp_dir().join(format!("mochi-identity-{}.msix", std::process::id()));
    fs::write(&file, bytes).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    let result = identity::register(&file, dir);
    let _ = fs::remove_file(&file);
    result.map(|()| Outcome::Registered)
}

/// What registering for a folder needs, given what is registered.
#[derive(Debug, PartialEq, Eq)]
enum Plan {
    /// This version from this publisher is already registered for the folder.
    Keep,
    /// Register, after removing these packages (by full name).
    Register { replace: Vec<String> },
}

/// Packages from the same publisher clash with the new one whatever their folder (same name, same family), and
/// another publisher's package for the same folder would give the folder's programs a second identity.
fn plan(registered: &[Registered], publisher: &str, dir: &Path) -> Plan {
    let here = |package: &Registered| package.external.as_deref().is_some_and(|external| same_dir(external, dir));
    if registered.iter().any(|package| serves(package, publisher, dir)) {
        return Plan::Keep;
    }
    let replace = registered.iter().filter(|package| package.publisher == publisher || here(package));
    Plan::Register { replace: replace.map(|package| package.full_name.clone()).collect() }
}

/// Whether one of the registered packages gives this build's `mochi.exe` in `dir` its identity.
pub fn serves_folder(registered: &[Registered], dir: &Path) -> bool {
    registered.iter().any(|package| serves(package, PUBLISHER, dir))
}

/// Whether `package` is this version from `publisher`, registered for `dir`.
fn serves(package: &Registered, publisher: &str, dir: &Path) -> bool {
    package.publisher == publisher
        && package.version == VERSION
        && package.external.as_deref().is_some_and(|external| same_dir(external, dir))
}

/// Whether a registered package belongs to the programs in `dir`: registered for it, or by `publisher` when Windows
/// does not say for which folder.
fn belongs(package: &Registered, publisher: &str, dir: &Path) -> bool {
    match &package.external {
        Some(external) => same_dir(external, dir),
        None => package.publisher == publisher,
    }
}

/// Whether two folder paths are the same, ignoring case, a `\\?\` prefix and trailing separators.
fn same_dir(a: &Path, b: &Path) -> bool {
    let plain = |p: &Path| {
        let text = p.to_string_lossy().replace('/', "\\");
        let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
        text.trim_end_matches('\\').to_lowercase()
    };
    plain(a) == plain(b)
}

/// The folder of the running `mochi.exe`.
pub fn exe_dir() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    exe.parent().map(Path::to_path_buf).ok_or_else(|| format!("{} has no folder", exe.display()))
}

/// `1.0.0.0`.
pub fn version_text(version: [u16; 4]) -> String {
    version.map(|part| part.to_string()).join(".")
}

/// The package manifest: identity for `mochi.exe` in the external folder, with the capabilities Pings needs.
/// Its logos are all `PICTURE`, which Windows scales.
pub fn manifest(publisher: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10" xmlns:uap3="http://schemas.microsoft.com/appx/manifest/uap/windows10/3" xmlns:uap10="http://schemas.microsoft.com/appx/manifest/uap/windows10/10" xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities" IgnorableNamespaces="uap uap3 uap10 rescap">
  <Identity Name="{NAME}" Publisher="{publisher}" Version="{version}" ProcessorArchitecture="neutral"/>
  <Properties>
    <DisplayName>Mochi Shell</DisplayName>
    <PublisherDisplayName>Mochi Shell</PublisherDisplayName>
    <Logo>Assets\Mochi.png</Logo>
    <uap10:AllowExternalContent>true</uap10:AllowExternalContent>
  </Properties>
  <Resources>
    <Resource Language="en-us"/>
  </Resources>
  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.19041.0" MaxVersionTested="10.0.26100.0"/>
  </Dependencies>
  <Capabilities>
    <uap3:Capability Name="userNotificationListener"/>
    <rescap:Capability Name="runFullTrust"/>
    <rescap:Capability Name="unvirtualizedResources"/>
  </Capabilities>
  <Applications>
    <Application Id="{APPLICATION}" Executable="mochi.exe" uap10:TrustLevel="mediumIL" uap10:RuntimeBehavior="win32App">
      <uap:VisualElements DisplayName="Mochi Shell" Description="Mochi Shell" BackgroundColor="transparent" Square150x150Logo="Assets\Mochi.png" Square44x44Logo="Assets\Mochi.png" AppListEntry="none"/>
    </Application>
  </Applications>
</Package>
"#,
        publisher = escape(publisher),
        version = version_text(VERSION),
    )
}

/// The unsigned `.msix` for `publisher`: a ZIP of the manifest, the picture, their block map and the content types,
/// all stored.
pub fn package(publisher: &str) -> Vec<u8> {
    let manifest = manifest(publisher);
    let block_map = block_map(&[(MANIFEST, manifest.as_bytes()), (PICTURE, PICTURE_DATA)]);
    zip(&[
        (MANIFEST, manifest.as_bytes()),
        (PICTURE, PICTURE_DATA),
        (BLOCK_MAP, block_map.as_bytes()),
        (CONTENT_TYPES, content_types().as_bytes()),
    ])
}

/// The block map of stored files: SHA-256 of each 64 KiB block. Blocks of stored files carry no Size.
fn block_map(files: &[(&str, &[u8])]) -> String {
    let mut map = String::from(concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="no"?>"#,
        "\n",
        r#"<BlockMap xmlns="http://schemas.microsoft.com/appx/2010/blockmap" HashMethod="http://www.w3.org/2001/04/xmlenc#sha256">"#
    ));
    for (name, data) in files {
        map.push_str(&format!(
            r#"<File Name="{}" Size="{}" LfhSize="{}">"#,
            escape(&name.replace('/', "\\")),
            data.len(),
            LOCAL_HEADER + name.len()
        ));
        for block in data.chunks(BLOCK) {
            map.push_str(&format!(r#"<Block Hash="{}"/>"#, base64(&sha256(block))));
        }
        map.push_str("</File>");
    }
    map.push_str("</BlockMap>");
    map
}

fn content_types() -> &'static str {
    concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?>"#,
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        r#"<Default Extension="xml" ContentType="application/vnd.ms-appx.manifest+xml"/>"#,
        r#"<Default Extension="png" ContentType="image/png"/>"#,
        r#"<Override PartName="/AppxBlockMap.xml" ContentType="application/vnd.ms-appx.blockmap+xml"/>"#,
        "</Types>"
    )
}

/// A ZIP of stored (uncompressed) files, dated 1 January 1980 so the same input gives the same bytes.
fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    const LOCAL: u32 = 0x0403_4b50;
    const CENTRAL: u32 = 0x0201_4b50;
    const END: u32 = 0x0605_4b50;
    const NEEDS: u16 = 20;
    const DATE: u16 = (1 << 5) | 1;
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let offset = u32::try_from(out.len()).expect("an identity package is small");
        let size = u32::try_from(data.len()).expect("an identity package is small");
        let name_len = u16::try_from(name.len()).expect("file names are short");
        // Version needed, flags, method (stored), time, date, CRC-32, sizes, name length, extra length.
        let mut common = Vec::with_capacity(26);
        for half in [NEEDS, 0, 0, 0, DATE] {
            common.extend_from_slice(&half.to_le_bytes());
        }
        for word in [crc32(data), size, size] {
            common.extend_from_slice(&word.to_le_bytes());
        }
        common.extend_from_slice(&name_len.to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());

        out.extend_from_slice(&LOCAL.to_le_bytes());
        out.extend_from_slice(&common);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        central.extend_from_slice(&CENTRAL.to_le_bytes());
        central.extend_from_slice(&NEEDS.to_le_bytes()); // made by
        central.extend_from_slice(&common);
        // Comment length, disk, internal and external attributes, then the local header's offset.
        for half in [0u16, 0, 0, 0, 0] {
            central.extend_from_slice(&half.to_le_bytes());
        }
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let count = u16::try_from(files.len()).expect("a few files");
    let start = u32::try_from(out.len()).expect("an identity package is small");
    let length = u32::try_from(central.len()).expect("an identity package is small");
    out.extend_from_slice(&central);
    out.extend_from_slice(&END.to_le_bytes());
    for half in [0u16, 0, count, count] {
        out.extend_from_slice(&half.to_le_bytes());
    }
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// CRC-32 as ZIP uses it (reflected, polynomial 0xEDB88320).
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// Standard base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | (u32::from(b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                text.push(DIGITS[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// `text` safe inside an XML attribute or element.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removal_takes_only_package_full_names() {
        let name = "MochiShell.Identity_1.0.0.0_neutral__0kpdzgz8f6cp2";
        assert_eq!(
            removal_command(&[name]).unwrap(),
            format!("Start-Sleep -Seconds 3; Remove-AppxPackage -Package '{name}'")
        );
        for bad in ["", "x'; Remove-Item C:\\ -Recurse; '", "a b"] {
            assert!(removal_command(&[name, bad]).is_err(), "{bad}");
        }
    }

    fn u16_at(bytes: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([bytes[at], bytes[at + 1]])
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    /// The value of `attribute` in the first `<element ` tag of `xml`.
    fn attribute<'a>(xml: &'a str, element: &str, attribute: &str) -> Option<&'a str> {
        let start = xml.find(&format!("<{element} "))?;
        let tag = &xml[start..start + xml[start..].find('>')?];
        let at = tag.find(&format!(" {attribute}=\""))? + attribute.len() + 3;
        Some(&tag[at..at + tag[at..].find('"')?])
    }

    #[test]
    fn crc32_and_base64() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b"The quick brown fox jumps over the lazy dog"), 0x414F_A339);
        for (bytes, text) in
            [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE=")]
        {
            assert_eq!(base64(bytes.as_bytes()), text);
        }
        assert_eq!(base64(&[0xFF, 0xEF, 0xBE]), "/+++");
    }

    #[test]
    fn manifest_escapes_the_publisher() {
        assert_eq!(escape(r#"CN="A & B" <x> 'y'"#), "CN=&quot;A &amp; B&quot; &lt;x&gt; &apos;y&apos;");
        let manifest = manifest(r#"CN=Tom & "Jerry", O=Cats <Inc>"#);
        assert_eq!(
            attribute(&manifest, "Identity", "Publisher"),
            Some("CN=Tom &amp; &quot;Jerry&quot;, O=Cats &lt;Inc&gt;")
        );
        assert_eq!(attribute(&manifest, "Identity", "Name"), Some(NAME));
        let picture = PICTURE.replace('/', "\\");
        assert!(manifest.contains(&format!("<Logo>{picture}</Logo>")));
        for logo in ["Square150x150Logo", "Square44x44Logo"] {
            assert_eq!(attribute(&manifest, "uap:VisualElements", logo), Some(picture.as_str()));
        }
        assert_eq!(attribute(&manifest, "Application", "Id"), Some(APPLICATION));
        assert_eq!(attribute(&manifest, "Application", "Executable"), Some("mochi.exe"));
        for capability in ["runFullTrust", "unvirtualizedResources", "userNotificationListener"] {
            assert!(manifest.contains(&format!(r#"Capability Name="{capability}"/>"#)), "{capability}");
        }
        assert!(manifest.contains("<uap10:AllowExternalContent>true</uap10:AllowExternalContent>"));
    }

    #[test]
    fn the_app_manifest_names_this_package() {
        let app = include_str!("../../app/mochi.manifest");
        assert!(app.contains(r#"<msix xmlns="urn:schemas-microsoft-com:msix.v1" "#));
        assert_eq!(attribute(app, "msix", "packageName"), Some(NAME));
        assert_eq!(attribute(app, "msix", "applicationId"), Some(APPLICATION));
        assert_eq!(attribute(app, "msix", "publisher"), Some(escape(DEFAULT_PUBLISHER).as_str()));
    }

    #[test]
    fn block_map_hashes_each_block() {
        let data = vec![7u8; BLOCK + 10];
        let map = block_map(&[(MANIFEST, &data)]);
        assert_eq!(attribute(&map, "File", "Size"), Some("65546"));
        assert_eq!(attribute(&map, "File", "LfhSize"), Some("46"));
        assert_eq!(attribute(&map, "BlockMap", "HashMethod"), Some("http://www.w3.org/2001/04/xmlenc#sha256"));
        let hashes: Vec<&str> =
            map.split(r#"<Block Hash=""#).skip(1).map(|rest| &rest[..rest.find('"').unwrap()]).collect();
        assert_eq!(hashes, [base64(&sha256(&data[..BLOCK])), base64(&sha256(&data[BLOCK..]))]);
        let blocks = map.split("<Block ").skip(1).map(|rest| &rest[..rest.find("/>").unwrap()]);
        assert!(blocks.clone().all(|block| !block.contains("Size")), "blocks of stored files have no Size");
        assert_eq!(blocks.count(), 2);
    }

    #[test]
    fn package_is_a_stored_zip() {
        let bytes = package(DEFAULT_PUBLISHER);
        assert_eq!(package(DEFAULT_PUBLISHER), bytes, "the same input gives the same bytes");
        // The end of central directory record: entry count, central directory size and offset.
        let end = bytes.len() - 22;
        assert_eq!(u32_at(&bytes, end), 0x0605_4b50);
        assert_eq!(u16_at(&bytes, end + 10), 4);
        let (length, start) = (u32_at(&bytes, end + 12) as usize, u32_at(&bytes, end + 16) as usize);
        assert_eq!(start + length, end);

        let mut at = start;
        let mut names = Vec::new();
        for _ in 0..4 {
            assert_eq!(u32_at(&bytes, at), 0x0201_4b50);
            assert_eq!(u16_at(&bytes, at + 10), 0, "stored");
            let (crc, size) = (u32_at(&bytes, at + 16), u32_at(&bytes, at + 24) as usize);
            assert_eq!(u32_at(&bytes, at + 20) as usize, size);
            let name_len = u16_at(&bytes, at + 28) as usize;
            let name = std::str::from_utf8(&bytes[at + 46..at + 46 + name_len]).unwrap().to_string();
            let local = u32_at(&bytes, at + 42) as usize;
            assert_eq!(u32_at(&bytes, local), 0x0403_4b50);
            assert_eq!(bytes[local + 4..local + 30], bytes[at + 6..at + 32], "{name}: local and central headers agree");
            assert_eq!(&bytes[local + 30..local + 30 + name_len], name.as_bytes());
            let data = &bytes[local + LOCAL_HEADER + name_len..][..size];
            assert_eq!(crc32(data), crc, "{name}");
            if name == MANIFEST {
                assert_eq!(data, manifest(DEFAULT_PUBLISHER).as_bytes());
            }
            if name == BLOCK_MAP {
                let map = std::str::from_utf8(data).unwrap();
                let files: Vec<&str> =
                    map.split("<File Name=\"").skip(1).map(|rest| &rest[..rest.find('"').unwrap()]).collect();
                assert_eq!(files, [MANIFEST, r"Assets\Mochi.png"], "every file but the package's own");
            }
            if name == PICTURE {
                assert!(data.starts_with(b"\x89PNG"));
            }
            names.push(name);
            at += 46 + name_len;
        }
        assert_eq!(names, [MANIFEST, PICTURE, BLOCK_MAP, CONTENT_TYPES]);
    }

    fn registered(full_name: &str, publisher: &str, version: [u16; 4], external: Option<&str>) -> Registered {
        Registered {
            full_name: full_name.into(),
            publisher: publisher.into(),
            version,
            external: external.map(PathBuf::from),
        }
    }

    #[test]
    fn keeps_or_replaces_what_is_registered() {
        let dir = Path::new(r"C:\Users\a\AppData\Local\Programs\MochiShell");
        let ours = registered("ours", "CN=Us", VERSION, Some(r"c:\users\a\appdata\local\programs\mochishell\"));
        assert_eq!(plan(std::slice::from_ref(&ours), "CN=Us", dir), Plan::Keep);
        assert_eq!(plan(&[], "CN=Us", dir), Plan::Register { replace: vec![] });

        let elsewhere = registered("elsewhere", "CN=Us", VERSION, Some(r"D:\dev\mochi\target\debug"));
        let older = registered("older", "CN=Us", [0, 9, 0, 0], Some(dir.to_str().unwrap()));
        let theirs_here = registered("theirs-here", "CN=Other", VERSION, Some(dir.to_str().unwrap()));
        let theirs_away = registered("theirs-away", "CN=Other", VERSION, Some(r"D:\elsewhere"));
        let unknown = registered("unknown", "CN=Us", VERSION, None);
        assert_eq!(
            plan(&[elsewhere.clone(), older, theirs_here.clone(), theirs_away.clone(), unknown.clone()], "CN=Us", dir),
            Plan::Register {
                replace: vec!["elsewhere".into(), "older".into(), "theirs-here".into(), "unknown".into()]
            }
        );

        assert!(belongs(&ours, "CN=Us", dir));
        assert!(belongs(&theirs_here, "CN=Us", dir));
        assert!(belongs(&unknown, "CN=Us", dir));
        assert!(!belongs(&elsewhere, "CN=Us", dir));
        assert!(!belongs(&theirs_away, "CN=Us", dir));
        assert!(same_dir(Path::new(r"\\?\C:\A\B\"), Path::new("c:/a/b")));
        assert!(!same_dir(Path::new(r"C:\A\B"), Path::new(r"C:\A\BC")));
    }
}
