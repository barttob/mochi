//! Mochi Snap's overlay: the zones of a screen, shown while a window is dragged over it with Shift held.
//!
//! The Snap service decides what to show (`SnapNews`) and moves the window; the overlay only draws. It is a
//! click-through window over the screen's work area, made when zones show and dropped when they go, so nothing is
//! kept between drags.

pub mod view;

use std::rc::Rc;

use mochi_core::config::Config;
use mochi_core::events::{Need, SnapNews, SnapSettings};
use mochi_core::geometry::Rect;
use mochi_glaze::Theme;
use mochi_windows::composition::{Compositor, Fill, Layer};
use mochi_windows::paint::{Painter, Surface};
use mochi_windows::window::{Window, WindowKind, WindowSpec};

/// The zones shown while a window is dragged. Runs on the interface thread.
pub struct Snap {
    compositor: Rc<Compositor>,
    painter: Rc<Painter>,
    /// What the Snap service does; None while Snap is off.
    settings: Option<SnapSettings>,
    theme: Theme,
    overlay: Option<Overlay>,
}

struct Overlay {
    window: Window,
    layer: Layer,
    /// The screen and zones it was made for; another set needs another window.
    work: Rect,
    zones: Vec<(Rect, String)>,
    scale_percent: u32,
    /// The zones' names, one picture each, kept while they show.
    _names: Vec<Surface>,
}

impl Snap {
    pub fn new(compositor: Rc<Compositor>, painter: Rc<Painter>) -> Self {
        Self { compositor, painter, settings: None, theme: Theme::default(), overlay: None }
    }

    /// Takes `[snap]` and the theme.
    pub fn apply(&mut self, config: &Config, theme: Theme) {
        self.settings = config.snap.enabled.then(|| config.snap.settings());
        self.theme = theme;
        self.overlay = None;
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        self.overlay = None;
    }

    /// `[Need::Snap(…)]` while enabled, else empty.
    pub fn needs(&self) -> Vec<Need> {
        self.settings.iter().cloned().map(Need::Snap).collect()
    }

    /// Shows zones, or takes them away. Logs what fails: the window still goes where it is dropped.
    pub fn news(&mut self, news: SnapNews) {
        let SnapNews::Show { work, zones, scale_percent, active } = news else {
            self.overlay = None;
            return;
        };
        if self.settings.is_none() {
            return;
        }
        let fits = |o: &Overlay| o.work == work && o.zones == zones && o.scale_percent == scale_percent;
        if !self.overlay.as_ref().is_some_and(fits) {
            self.overlay = None;
            match self.create(work, zones, scale_percent) {
                Ok(overlay) => self.overlay = Some(overlay),
                Err(error) => eprintln!("mochi: snap: {error}"),
            }
        }
        if let Some(overlay) = &self.overlay
            && let Err(error) = overlay.paint(active, &self.theme)
        {
            eprintln!("mochi: snap: {error}");
        }
    }

    fn create(&self, work: Rect, zones: Vec<(Rect, String)>, scale_percent: u32) -> mochi_windows::Result<Overlay> {
        let spec = WindowSpec { title: "Mochi Snap", kind: WindowKind::Overlay, rect: work };
        let window = Window::create(&spec, |_, _| {})?;
        let made = (|| {
            window.set_click_through();
            let layer = Layer::attach(&self.compositor, &window)?;
            let scale = scale_percent as f32 / 100.0;
            let mut names = Vec::new();
            for (rect, name) in &zones {
                let ops = view::name(name, &self.theme);
                let (w, h) = (rect.width.max(1) as u32, (view::NAME * scale).ceil() as u32);
                let surface = self.painter.surface(w, h)?;
                self.painter.draw(&surface, &ops(rect.width as f32 / scale), scale)?;
                let y = rect.y - work.y + (rect.height - h as i32) / 2;
                layer.add_surface(&surface, (rect.x - work.x) as f32, y as f32)?;
                names.push(surface);
            }
            Ok((layer, names))
        })();
        match made {
            Ok((layer, names)) => {
                window.show();
                Ok(Overlay { window, layer, work, zones, scale_percent, _names: names })
            }
            Err(error) => {
                window.destroy();
                Err(error)
            }
        }
    }
}

impl Overlay {
    /// Draws the zones, the active one in the accent colour.
    fn paint(&self, active: Option<usize>, theme: &Theme) -> mochi_windows::Result<()> {
        self.layer.clear_panels()?;
        let radius = theme.radius * self.scale_percent as f32 / 100.0;
        for (i, (rect, _)) in self.zones.iter().enumerate() {
            let fill = Fill::Solid(view::colour(active == Some(i), theme));
            let (x, y) = ((rect.x - self.work.x) as f32, (rect.y - self.work.y) as f32);
            self.layer.add_panel(x, y, rect.width as f32, rect.height as f32, radius, fill)?;
        }
        Ok(())
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.window.destroy();
    }
}
