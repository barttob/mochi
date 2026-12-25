//! Which files are pictures, and reading `capture.*` and `wallpapers.*` commands into what their services do.

use crate::events::{CaptureKind, ServiceCommand};

/// Longest wait before a capture, seconds.
pub const MAX_WAIT: u8 = 60;

/// Whether a file of this name is a picture Windows shows as a wallpaper.
pub fn is_picture(name: &str) -> bool {
    const KINDS: [&str; 6] = ["png", "jpg", "jpeg", "bmp", "jfif", "webp"];
    name.rsplit_once('.')
        .is_some_and(|(stem, kind)| !stem.is_empty() && KINDS.iter().any(|known| known.eq_ignore_ascii_case(kind)))
}

/// The seconds to wait first that a `capture.*` command was given; 0 for none.
pub fn wait(arg: Option<&str>) -> Result<u8, String> {
    let Some(seconds) = arg.map(str::trim).filter(|arg| !arg.is_empty()) else { return Ok(0) };
    seconds
        .parse()
        .ok()
        .filter(|seconds| *seconds <= MAX_WAIT)
        .ok_or_else(|| format!("needs the seconds to wait first, 0 to {MAX_WAIT}, or nothing"))
}

/// The service command a `capture.*` name stands for, or what is wrong with its argument; None for other commands.
pub fn capture_command(name: &str, arg: Option<&str>) -> Option<Result<ServiceCommand, String>> {
    let kind = match name {
        "capture.region" => CaptureKind::Region,
        "capture.window" => CaptureKind::Window,
        "capture.screen" => CaptureKind::Screen,
        "capture.record" => CaptureKind::Record,
        _ => return None,
    };
    Some(wait(arg).map(|wait| ServiceCommand::Capture { kind, wait }))
}

/// The service command a `wallpapers.*` name stands for, as `capture_command`.
pub fn wallpaper_command(name: &str, arg: Option<&str>) -> Option<Result<ServiceCommand, String>> {
    let arg = arg.map(str::trim).filter(|arg| !arg.is_empty());
    Some(match name {
        "wallpapers.set" => arg
            .map(|path| ServiceCommand::WallpaperSet(path.into()))
            .ok_or_else(|| "needs a picture's full path".into()),
        "wallpapers.next" => Ok(ServiceCommand::WallpaperStep(1)),
        "wallpapers.previous" => Ok(ServiceCommand::WallpaperStep(-1)),
        "wallpapers.page" => arg
            .and_then(|page| page.parse::<usize>().ok()?.checked_sub(1))
            .map(ServiceCommand::WallpaperPage)
            .ok_or_else(|| "needs a page's number".into()),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_pictures_by_their_names() {
        for name in ["a.png", "Holiday 2026.JPG", "x.y.webp"] {
            assert!(is_picture(name), "{name}");
        }
        for name in ["png", ".png", "a.txt", "a.png.lnk", "Screen Recording.mp4"] {
            assert!(!is_picture(name), "{name}");
        }
    }

    #[test]
    fn reads_commands() {
        let capture = |name, arg| capture_command(name, arg).unwrap();
        let taken = |kind, wait| Ok(ServiceCommand::Capture { kind, wait });
        assert_eq!(capture("capture.screen", None), taken(CaptureKind::Screen, 0));
        assert_eq!(capture("capture.window", Some(" 5 ")), taken(CaptureKind::Window, 5));
        for bad in ["61", "-1", "soon"] {
            assert!(capture("capture.region", Some(bad)).is_err(), "{bad}");
        }
        assert_eq!(capture_command("capture.dance", None), None);

        let wallpaper = |name, arg| wallpaper_command(name, arg).unwrap();
        assert_eq!(
            wallpaper("wallpapers.set", Some(r"C:\My pictures\a.jpg")),
            Ok(ServiceCommand::WallpaperSet(r"C:\My pictures\a.jpg".into()))
        );
        assert_eq!(wallpaper("wallpapers.previous", None), Ok(ServiceCommand::WallpaperStep(-1)));
        assert_eq!(wallpaper("wallpapers.page", Some("1")), Ok(ServiceCommand::WallpaperPage(0)));
        assert!(wallpaper("wallpapers.set", None).is_err() && wallpaper("wallpapers.page", Some("0")).is_err());
        assert_eq!(wallpaper_command("capture.screen", None), None);
    }
}
