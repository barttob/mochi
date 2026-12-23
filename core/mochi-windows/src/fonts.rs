//! The font families installed on this PC, by the names DirectWrite finds them under.

use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWriteCreateFactory, IDWriteFactory, IDWriteFontFamily,
};
use windows::core::{BOOL, w};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Family {
    pub name: String,
    /// Made of pictures, such as Wingdings: its own name cannot be read in it.
    pub symbols: bool,
}

/// Every installed family, by name. Reads each one's names, so call it off the interface thread.
pub fn installed() -> crate::Result<Vec<Family>> {
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let mut fonts = None;
    // Looks for changes, so a font installed a moment ago is there.
    unsafe { factory.GetSystemFontCollection(&mut fonts, true)? };
    let Some(fonts) = fonts else { return Ok(Vec::new()) };
    let count = unsafe { fonts.GetFontFamilyCount() };
    // A family that cannot be read is left out rather than hiding the others.
    let mut out: Vec<Family> = (0..count).filter_map(|i| read(&unsafe { fonts.GetFontFamily(i) }.ok()?).ok()).collect();
    out.sort_by_cached_key(|family| family.name.to_lowercase());
    out.dedup_by(|a, b| a.name == b.name);
    Ok(out)
}

fn read(family: &IDWriteFontFamily) -> crate::Result<Family> {
    let names = unsafe { family.GetFamilyNames()? };
    let (mut index, mut exists) = (0, BOOL::default());
    unsafe { names.FindLocaleName(w!("en-us"), &mut index, &mut exists)? };
    let index = if exists.as_bool() { index } else { 0 };
    let length = unsafe { names.GetStringLength(index)? } as usize;
    let mut name = vec![0; length + 1];
    unsafe { names.GetString(index, &mut name)? };
    let font = unsafe {
        family.GetFirstMatchingFont(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)?
    };
    let symbols = unsafe { font.IsSymbolFont() }.as_bool();
    Ok(Family { name: String::from_utf16_lossy(&name[..length]), symbols })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_own_fonts_are_listed_once_and_in_order() {
        let fonts = installed().unwrap();
        let find = |name: &str| fonts.iter().find(|family| family.name == name);
        assert!(!find("Segoe UI").unwrap().symbols);
        assert!(find("Wingdings").is_none_or(|family| family.symbols));
        assert!(fonts.is_sorted_by(|a, b| a.name.to_lowercase() <= b.name.to_lowercase() && a.name != b.name));
    }
}
