//! Copies the signed identity package named by MOCHI_IDENTITY_PACKAGE into OUT_DIR for Fresh to embed, or writes an
//! empty file there when this build carries none.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=MOCHI_IDENTITY_PACKAGE");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by cargo")).join("identity.msix");
    match env::var_os("MOCHI_IDENTITY_PACKAGE").filter(|path| !path.is_empty()) {
        Some(path) => {
            let path = Path::new(&path);
            println!("cargo:rerun-if-changed={}", path.display());
            fs::copy(path, &out)
                .unwrap_or_else(|e| panic!("cannot copy MOCHI_IDENTITY_PACKAGE {}: {e}", path.display()));
        }
        None => fs::write(&out, []).expect("writing an empty identity package to OUT_DIR"),
    }
}
