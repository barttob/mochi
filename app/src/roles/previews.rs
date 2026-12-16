//! The previews role: shows live DWM previews of other windows and reports what they cost.

use std::process::{Child, Command, ExitCode};
use std::thread::sleep;
use std::time::{Duration, Instant};

use mochi_core::geometry::Rect;
use mochi_ui::grid;
use mochi_windows::composition;
use mochi_windows::process::{self, Usage};
use mochi_windows::system;
use mochi_windows::thumbnails::Thumbnail;
use mochi_windows::toplevel::{self, AppWindow};
use mochi_windows::window::{self, Window, WindowEvent, WindowKind, WindowSpec};

use crate::args::PreviewOptions;

const EXIT_TIMER: usize = 1;
const MB: f64 = 1024.0 * 1024.0;

/// Kills the dummy windows when the run ends, however it ends.
struct Dummies(Vec<Child>);

impl Drop for Dummies {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn dwm_usage() -> Option<Usage> {
    process::find_by_name("dwm.exe").into_iter().find_map(|pid| process::usage_of_pid(pid).ok())
}

fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / MB)
}

fn delta_mb(before: u64, after: u64) -> String {
    format!("{:+.2} MB", (after as f64 - before as f64) / MB)
}

pub fn run(options: PreviewOptions) -> crate::Result {
    system::quit_on_console_close(window::current_thread_id());
    let exe = std::env::current_exe()?;
    let dummies = Dummies(
        (0..options.spawn)
            .map(|i| Command::new(&exe).args(["dummy", "--index", &i.to_string()]).spawn())
            .collect::<Result<_, _>>()?,
    );
    let is_dummy = |w: &AppWindow| w.title.starts_with("Mochi dummy ");
    let deadline = Instant::now() + Duration::from_secs(5);
    while (toplevel::app_windows().iter().filter(|w| is_dummy(w)).count() as u32) < options.spawn
        && Instant::now() < deadline
    {
        sleep(Duration::from_millis(50));
    }

    let me = std::process::id();
    let mut sources: Vec<AppWindow> = toplevel::app_windows().into_iter().filter(|w| w.pid != me).collect();
    // Dummies first, so a run with --spawn previews the same windows every time.
    sources.sort_by_key(|w| !is_dummy(w));
    sources.truncate(options.count as usize);
    if sources.is_empty() {
        return Err("no windows to preview; try --spawn 10".into());
    }

    let monitor = system::primary_monitor();
    let (width, height) = (monitor.width * 7 / 10, monitor.height * 7 / 10);
    let rect =
        Rect::new(monitor.x + (monitor.width - width) / 2, monitor.y + (monitor.height - height) / 2, width, height);
    let spec = WindowSpec { title: "Mochi previews", kind: WindowKind::Normal, rect };
    let host = Window::create(&spec, |window, event| match event {
        WindowEvent::CloseRequested | WindowEvent::Timer(EXIT_TIMER) => {
            window.destroy();
            window::quit();
        }
        _ => {}
    })?;
    host.show();
    composition::wait_for_frame()?;
    let bare = process::usage();
    let dwm_bare = dwm_usage();

    let started = Instant::now();
    let (client_w, client_h) = host.client_size();
    let cells = grid::grid(sources.len(), Rect::new(0, 0, client_w, client_h), 12, 16.0 / 10.0);
    let mut thumbnails = Vec::with_capacity(sources.len());
    for (source, cell) in sources.iter().zip(&cells) {
        match Thumbnail::register(&host, source.id) {
            Ok(thumbnail) => {
                let (w, h) = thumbnail.source_size().unwrap_or((cell.width, cell.height));
                thumbnail.show(grid::fit(w, h, *cell))?;
                thumbnails.push(thumbnail);
            }
            Err(error) => println!("cannot preview {:?}: {error}", source.title),
        }
    }
    let register_ms = started.elapsed().as_secs_f64() * 1000.0;
    composition::wait_for_frame()?;
    let visible_ms = started.elapsed().as_secs_f64() * 1000.0;
    let shown = process::usage();
    let dwm_shown = dwm_usage();

    println!("previews: {} of {} windows", thumbnails.len(), sources.len());
    for source in &sources {
        println!("  {}", source.title);
    }
    println!("register + place: {register_ms:.1} ms; on screen after {visible_ms:.1} ms");
    println!(
        "mochi private bytes: {} -> {} ({})",
        mb(bare.private_bytes),
        mb(shown.private_bytes),
        delta_mb(bare.private_bytes, shown.private_bytes)
    );
    println!(
        "mochi working set:   {} -> {} ({})",
        mb(bare.working_set),
        mb(shown.working_set),
        delta_mb(bare.working_set, shown.working_set)
    );
    println!(
        "mochi GDI / USER objects: {} / {} -> {} / {}",
        bare.gdi_objects, bare.user_objects, shown.gdi_objects, shown.user_objects
    );
    match (dwm_bare, dwm_shown) {
        (Some(before), Some(after)) => println!(
            "dwm.exe private bytes: {} -> {} ({})",
            mb(before.private_bytes),
            mb(after.private_bytes),
            delta_mb(before.private_bytes, after.private_bytes)
        ),
        _ => println!("dwm.exe: not readable from this process"),
    }

    if let Some(seconds) = options.seconds {
        host.set_timer(EXIT_TIMER, seconds * 1000);
    } else {
        println!("Close the window or press Ctrl+C to stop.");
    }
    let idle_from = (Instant::now(), process::usage().cpu_ms);
    window::run_message_loop();
    let elapsed_ms = idle_from.0.elapsed().as_millis().max(1) as f64;
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
    let cpu = (process::usage().cpu_ms - idle_from.1) as f64 / elapsed_ms / cores * 100.0;
    println!("mochi processor while showing: {cpu:.3}% over {:.1} s ({cores} logical processors)", elapsed_ms / 1000.0);
    drop(thumbnails);
    drop(dummies);
    Ok(ExitCode::SUCCESS)
}
