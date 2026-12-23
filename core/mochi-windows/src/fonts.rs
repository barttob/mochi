//! The fonts that come with Mochi, and the families installed on this PC, by the names DirectWrite finds them under.

use std::sync::LazyLock;

use mochi_core::config::{FONT, HEADING_FONT};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_UNICODE_RANGE,
    DWriteCreateFactory, IDWriteFactory, IDWriteFactory5, IDWriteFont, IDWriteFontCollection, IDWriteFontFallback,
    IDWriteFontFamily, IDWriteTextFormat, IDWriteTextFormat1,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, w};

/// Made by assets/make.py; their licences are beside them.
const FILES: [&[u8]; 3] = [
    include_bytes!("../../../assets/fonts/NunitoSans-Regular.ttf"),
    include_bytes!("../../../assets/fonts/NunitoSans-SemiBold.ttf"),
    include_bytes!("../../../assets/fonts/Fredoka-Medium.ttf"),
];
/// Windows' own font, for letters Mochi's fonts lack.
const WINDOWS_FONT: PCWSTR = w!("Segoe UI Variable Text");
/// Where `WINDOWS_FONT` steps in: the scripts it has. The rest, emoji and symbols among them, is left to Windows.
const LETTERS: [DWRITE_UNICODE_RANGE; 2] =
    [DWRITE_UNICODE_RANGE { first: 0x20, last: 0x52F }, DWRITE_UNICODE_RANGE { first: 0x1E00, last: 0x206F }];

/// Mochi's own fonts, and what stands in for the letters they lack.
struct Own {
    fonts: IDWriteFontCollection,
    fallback: IDWriteFontFallback,
    heading: IDWriteFont,
}

// SAFETY: DirectWrite's objects, made here by its shared factory, may be used from any thread.
unsafe impl Send for Own {}
// SAFETY: as above; nothing changes them once they are made.
unsafe impl Sync for Own {}

/// Read once in a process. None when Windows does not take them; then `WINDOWS_FONT` is used in their place.
fn own() -> Option<&'static Own> {
    static OWN: LazyLock<Option<Own>> = LazyLock::new(|| load().ok());
    OWN.as_ref()
}

fn load() -> crate::Result<Own> {
    let factory: IDWriteFactory5 = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let loader = unsafe { factory.CreateInMemoryFontFileLoader()? };
    unsafe { factory.RegisterFontFileLoader(&loader)? };
    let set = unsafe { factory.CreateFontSetBuilder()? };
    for data in FILES {
        // The data lives as long as the process, so naming an owner only keeps DirectWrite from copying it.
        // SAFETY: the pointer and length are those of a static slice.
        let file = unsafe {
            loader.CreateInMemoryFontFileReference(&factory, data.as_ptr().cast(), data.len() as u32, &factory)?
        };
        unsafe { set.AddFontFile(&file)? };
    }
    let fonts = unsafe { factory.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)? };
    let (mut index, mut exists) = (0, BOOL::default());
    unsafe { fonts.FindFamilyName(&HSTRING::from(HEADING_FONT), &mut index, &mut exists)? };
    let heading = unsafe { fonts.GetFontFamily(index)?.GetFont(0)? };
    let builder = unsafe { factory.CreateFontFallbackBuilder()? };
    unsafe { builder.AddMapping(&LETTERS, &[WINDOWS_FONT.0], None, None, None, 1.0)? };
    unsafe { builder.AddMappings(&factory.GetSystemFontFallback()?)? };
    Ok(Own { fonts: fonts.cast()?, fallback: unsafe { builder.CreateFontFallback()? }, heading: heading.cast()? })
}

/// Whether `text` in `family` would mix two fonts within its words, as the heading font lacks many accented letters.
/// Such a heading reads better in `FONT` as a whole.
pub(crate) fn needs_text_font(text: &str, family: &str) -> bool {
    !text.is_ascii()
        && HEADING_FONT.eq_ignore_ascii_case(family)
        && own().is_some_and(|own| {
            let has = |c: char| unsafe { own.heading.HasCharacter(u32::from(c)) }.is_ok_and(|has| has.as_bool());
            text.chars().any(|c| c.is_alphabetic() && !has(c))
        })
}

fn is_own(family: &str) -> bool {
    [FONT, HEADING_FONT].iter().any(|own| own.eq_ignore_ascii_case(family))
}

/// The format of text in `family`, one of Mochi's own or an installed one.
pub(crate) fn format(
    factory: &IDWriteFactory,
    family: &str,
    size: f32,
    bold: bool,
) -> crate::Result<IDWriteTextFormat> {
    let create = |family: PCWSTR, fonts: Option<&IDWriteFontCollection>, weight: DWRITE_FONT_WEIGHT| unsafe {
        factory.CreateTextFormat(
            family,
            fonts,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        )
    };
    let weight = if bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
    let name = HSTRING::from(family);
    if !is_own(family) {
        return create(PCWSTR(name.as_ptr()), None, weight);
    }
    let Some(own) = own() else { return create(WINDOWS_FONT, None, weight) };
    // The heading font comes in one weight; asking for more would have DirectWrite thicken it.
    let weight = if HEADING_FONT.eq_ignore_ascii_case(family) { DWRITE_FONT_WEIGHT_MEDIUM } else { weight };
    let format = create(PCWSTR(name.as_ptr()), Some(&own.fonts), weight)?;
    unsafe { format.cast::<IDWriteTextFormat1>()?.SetFontFallback(&own.fallback)? };
    Ok(format)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Family {
    pub name: String,
    /// Made of pictures, such as Wingdings: its own name cannot be read in it.
    pub symbols: bool,
}

/// Every installed family and Mochi's own, by name. Reads each one's names, so call it off the interface thread.
pub fn installed() -> crate::Result<Vec<Family>> {
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let mut fonts = None;
    // Looks for changes, so a font installed a moment ago is there.
    unsafe { factory.GetSystemFontCollection(&mut fonts, true)? };
    let Some(fonts) = fonts else { return Ok(Vec::new()) };
    let count = unsafe { fonts.GetFontFamilyCount() };
    // A family that cannot be read is left out rather than hiding the others.
    let mut out: Vec<Family> = (0..count).filter_map(|i| read(&unsafe { fonts.GetFontFamily(i) }.ok()?).ok()).collect();
    out.extend([FONT, HEADING_FONT].map(|name| Family { name: name.into(), symbols: false }));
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
    use windows::Win32::Graphics::DirectWrite::DWRITE_FONT_SIMULATIONS_NONE;

    use super::*;

    #[test]
    fn windows_own_fonts_are_listed_once_and_in_order() {
        let fonts = installed().unwrap();
        let find = |name: &str| fonts.iter().find(|family| family.name == name);
        assert!(!find("Segoe UI").unwrap().symbols);
        assert!(find("Wingdings").is_none_or(|family| family.symbols));
        assert!([FONT, HEADING_FONT].iter().all(|name| find(name).is_some()), "Mochi's own can be chosen");
        assert!(fonts.is_sorted_by(|a, b| a.name.to_lowercase() <= b.name.to_lowercase() && a.name != b.name));
    }

    #[test]
    fn mochis_fonts_have_the_weights_used() {
        let own = own().expect("the fonts load");
        for (family, weights) in [(FONT, &[400, 600][..]), (HEADING_FONT, &[500])] {
            let (mut index, mut exists) = (0, BOOL::default());
            unsafe { own.fonts.FindFamilyName(&HSTRING::from(family), &mut index, &mut exists).unwrap() };
            assert!(exists.as_bool(), "{family}");
            let family = unsafe { own.fonts.GetFontFamily(index).unwrap() };
            let count = unsafe { family.GetFontCount() };
            // DirectWrite adds slanted ones it makes itself.
            let mut found: Vec<i32> = (0..count)
                .map(|i| unsafe { family.GetFont(i).unwrap() })
                .filter(|font| unsafe { font.GetSimulations() } == DWRITE_FONT_SIMULATIONS_NONE)
                .map(|font| unsafe { font.GetWeight() }.0)
                .collect();
            found.sort();
            assert_eq!(found, weights);
        }
    }

    #[test]
    fn letters_mochis_fonts_lack_come_from_windows() {
        let own = own().unwrap();
        let measurer = crate::paint::TextMeasurer::new().unwrap();
        let width = |text: &str, family: &str| {
            let font = mochi_ui::Font { family: family.into(), size: 100.0, bold: false };
            mochi_ui::Measure::text(&measurer, text, &font).0
        };
        // Greek is in neither of Mochi's fonts; Segoe UI Variable came with Windows 11.
        if installed().unwrap().iter().any(|family| family.name == "Segoe UI Variable Text") {
            for family in [FONT, HEADING_FONT] {
                assert_eq!(width("Ωμέγα", family), width("Ωμέγα", "Segoe UI Variable Text"), "{family}");
            }
        }
        assert_ne!(width("Mochi", FONT), width("Mochi", "Segoe UI Variable Text"));
        // One missing letter takes the whole heading along, not itself alone.
        for heading in ["Październik", "Настройки"] {
            assert_eq!(width(heading, HEADING_FONT), width(heading, FONT), "{heading}");
        }
        assert_ne!(width("Café · 5 min", HEADING_FONT), width("Café · 5 min", FONT));
        assert!(width("東京", FONT) > 150.0, "Windows' other fonts still stand in");
        assert_eq!(unsafe { own.fonts.GetFontFamilyCount() }, 2);
    }
}
