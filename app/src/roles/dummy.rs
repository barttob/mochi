//! The dummy role: one plain window to preview, so preview measurements do not depend on what the user has open.

use std::process::ExitCode;

use mochi_core::geometry::Rect;
use mochi_windows::window::{self, Window, WindowEvent, WindowKind, WindowSpec};

pub fn run(index: u32) -> crate::Result {
    let offset = 40 * index as i32;
    let title = format!("Mochi dummy {index}");
    let spec =
        WindowSpec { title: &title, kind: WindowKind::Normal, rect: Rect::new(80 + offset, 80 + offset, 640, 400) };
    let window = Window::create(&spec, |window, event| {
        if event == WindowEvent::CloseRequested {
            window.destroy();
            window::quit();
        }
    })?;
    window.show();
    window::run_message_loop();
    Ok(ExitCode::SUCCESS)
}
