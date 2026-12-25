//! Files that are dropped on the window, on Wayland. The library that makes the
//! window passes them on everywhere else, but not there, so CUE asks the desktop
//! for them itself. What the desktop talks to is called a data device.
//!
//! The window's clipboard already has a data device, and desktops differ in what
//! they do with a program that has more than one:
//!
//! - KDE before Plasma 6.7.5 tells only the first one about files.
//! - Newer KDE, Sway, niri and COSMIC tell all of them, and the last answer counts.
//! - GNOME and Hyprland choose one, for files and for the clipboard. A second one
//!   could take the clipboard away.
//!
//! So CUE makes one before the clipboard does and one after it, or none at all.

use crate::app::App;
use eframe::egui;
use egui_winit::winit::event_loop::{EventLoop, OwnedDisplayHandle};
use egui_winit::winit::platform::run_on_demand::EventLoopExtRunOnDemand;
use egui_winit::winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::io::Errno;
use std::ffi::OsString;
use std::io::{ErrorKind, PipeReader, PipeWriter, Read};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use wayland_client::backend::{Backend, WaylandError};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{self, DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::{event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle};

/// What programs call a list of files.
const LIST: &str = "text/uri-list";
/// How long the program that a file comes from may take to name it.
const PATIENCE: Duration = Duration::from_secs(5);
/// The clipboard has made its data device by then.
const SETTLED: Duration = Duration::from_secs(1);

/// What the window has to know.
#[derive(Default)]
pub struct Files {
    over: AtomicBool,
    dropped: Mutex<Vec<PathBuf>>,
    window: OnceLock<egui::Context>,
}

impl Files {
    /// Puts them where they are on every other system.
    pub fn tell(&self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.window.get_or_init(|| ctx.clone());
        raw.hovered_files = if self.over.load(Relaxed) { vec![Default::default()] } else { Vec::new() };
        for p in std::mem::take(&mut *self.dropped.lock().unwrap()) {
            raw.dropped_files.push(Arc::new(Dropped(p)));
        }
    }
    fn wake(&self) {
        if let Some(w) = self.window.get() {
            w.request_repaint();
        }
    }
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// What `eframe::run_native` does, but dropped files arrive too.
pub fn run(name: &str, options: eframe::NativeOptions, new: impl FnOnce(&eframe::CreationContext<'_>) -> App) -> eframe::Result {
    let _ = log::set_logger(&Reason).map(|()| log::set_max_level(log::LevelFilter::Error));
    let mut events = EventLoop::with_user_event().build()?;
    let listener = listen(events.owned_display_handle());
    let files = listener.as_ref().map(|l| l.files.clone());
    let new = move |cc: &eframe::CreationContext<'_>| {
        let mut app = new(cc);
        app.drops = files.is_some();
        app.wayland = files;
        app
    };
    let mut window = eframe::create_native(name, options, Box::new(|cc| Ok(Box::new(new(cc)))), &events);
    events.run_app_on_demand(&mut window)?;
    match REASON.lock().unwrap().take() {
        Some(e) => Err(eframe::Error::AppCreation(e.into())),
        None => Ok(()),
    }
}

/// Why the window closed by itself. When a program brings its own event loop,
/// eframe tells that only to the log.
static REASON: Mutex<Option<String>> = Mutex::new(None);

struct Reason;

impl log::Log for Reason {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() == log::Level::Error
    }
    fn log(&self, r: &log::Record) {
        if let Some(e) = r.args().to_string().strip_prefix("Exiting because of error: ") {
            *REASON.lock().unwrap() = Some(e.to_string());
        }
    }
    fn flush(&self) {}
}

/// Hears about files until it is dropped.
struct Listener {
    files: Arc<Files>,
    /// The thread stops when this end of the pipe is gone.
    _stop: PipeWriter,
}

/// None if the desktop would take the clipboard away.
fn listen(display: OwnedDisplayHandle) -> Option<Listener> {
    let RawDisplayHandle::Wayland(raw) = display.display_handle().ok()?.as_raw() else {
        return None;
    };
    // SAFETY: the thread below owns `display`, which keeps this connection open
    // for as long as it is used, even if the window is long gone.
    let conn = Connection::from_backend(unsafe { Backend::from_foreign_display(raw.display.as_ptr().cast()) });
    let (globals, queue) = registry_queue_init::<State>(&conn).ok()?;
    if !globals.contents().with_list(|l| shares(l.iter().map(|g| g.interface.as_str()))) {
        return None;
    }
    let handle = queue.handle();
    let manager: WlDataDeviceManager = globals.bind(&handle, 3..=3, ()).ok()?;
    let seat: WlSeat = globals.bind(&handle, 1..=1, ()).ok()?;
    let files = Arc::new(Files::default());
    let state = State {
        files: files.clone(),
        _first: manager.get_data_device(&seat, &handle, ()),
        manager,
        seat,
        last: None,
        due: None,
        drags: Vec::new(),
        taken: None,
    };
    let (stopped, stop) = std::io::pipe().ok()?;
    std::thread::Builder::new()
        .name("dropped files".into())
        .spawn(move || {
            state.run(queue, &stopped);
            drop(display);
        })
        .ok()?;
    Some(Listener { files, _stop: stop })
}

/// Whether the desktop is one that tells every data device of a program about
/// the clipboard. The names are what it says that it can do.
fn shares<'a>(names: impl Iterator<Item = &'a str>) -> bool {
    let mut known = false;
    for n in names {
        // GNOME (and those that are built on it), and Hyprland.
        if n == "gtk_shell1" || n.starts_with("hyprland_") {
            return false;
        }
        known |= n == "zwlr_layer_shell_v1";
    }
    known
}

/// The paths in a list of files. It can also name other things, such as a page
/// on the internet.
fn paths(list: &[u8]) -> Vec<PathBuf> {
    let path = |line: &[u8]| {
        let mut path = line.strip_prefix(b"file:")?;
        // The name of the computer may come first: file://name/home/…
        if let Some(rest) = path.strip_prefix(b"//") {
            path = &rest[rest.iter().position(|c| *c == b'/')?..];
        }
        path.starts_with(b"/").then(|| percent_encoding::percent_decode(path).collect())
    };
    list.split(|c| matches!(c, b'\r' | b'\n' | 0)).filter_map(path).map(|p| OsString::from_vec(p).into()).collect()
}

struct State {
    files: Arc<Files>,
    manager: WlDataDeviceManager,
    seat: WlSeat,
    _first: WlDataDevice,
    last: Option<WlDataDevice>,
    /// When to make the last one anew.
    due: Option<Instant>,
    drags: Vec<Drag>,
    /// The drag whose files have arrived. Both data devices tell about it.
    taken: Option<u32>,
}

/// Something that is held over the window, as told to one of the data devices.
struct Drag {
    device: WlDataDevice,
    offer: WlDataOffer,
    /// The same for both of them.
    serial: u32,
    files: bool,
    dropped: bool,
}

impl State {
    fn run(mut self, mut queue: EventQueue<State>, stop: &PipeReader) {
        // It only fails when the desktop is gone, and the window with it.
        while queue.dispatch_pending(&mut self).is_ok() {
            while let Some(i) = self.drags.iter().position(|d| d.dropped) {
                let d = self.drags.remove(i);
                self.take(&queue, &d, stop);
            }
            let due = self.due.filter(|_| self.drags.is_empty());
            if due.is_some_and(|t| t <= Instant::now()) {
                self.due = None;
                let new = self.manager.get_data_device(&self.seat, &queue.handle(), ());
                if let Some(old) = self.last.replace(new) {
                    old.release();
                }
                continue;
            }
            // What does not fit goes out with the next one.
            let _ = queue.flush();
            let Some(guard) = queue.prepare_read() else { continue };
            match wait(guard.connection_fd(), stop, due) {
                Wait::Stop => return,
                Wait::Nothing => {}
                Wait::Ready => match guard.read() {
                    // Another thread was faster and has shared it out already.
                    Err(WaylandError::Io(e)) if e.kind() == ErrorKind::WouldBlock => {}
                    Err(_) => return,
                    Ok(_) => {}
                },
            }
        }
    }

    /// Fetches what was dropped.
    fn take(&mut self, queue: &EventQueue<State>, d: &Drag, stop: &PipeReader) {
        if d.files && self.taken != Some(d.serial) {
            self.taken = Some(d.serial);
            let list = ask(queue, &d.offer, stop);
            // Once is enough: some desktops end the connection over a second time.
            d.offer.finish();
            self.files.dropped.lock().unwrap().extend(paths(&list));
            self.files.wake();
        }
        d.offer.destroy();
    }

    /// Forgets what was held over the window. After a drop this comes too, but
    /// then the files are still needed.
    fn leave(&mut self, device: &WlDataDevice) {
        self.drags.retain(|d| {
            let gone = d.device == *device && !d.dropped;
            if gone {
                d.offer.destroy();
            }
            !gone
        });
    }

    /// Whether the window has to show that files can be dropped.
    fn show(&self) {
        let over = self.drags.iter().any(|d| d.files && !d.dropped);
        if self.files.over.swap(over, Relaxed) != over {
            self.files.wake();
        }
    }
}

/// The list of files. KDE can tell about a drop a moment before a program on X11
/// has let go. The list is empty then, so CUE asks again for up to a second.
fn ask(queue: &EventQueue<State>, offer: &WlDataOffer, stop: &PipeReader) -> Vec<u8> {
    for _ in 0..20 {
        match read(queue, offer, stop) {
            Some(list) if list.is_empty() => {}
            list => return list.unwrap_or_default(),
        }
        if let Wait::Stop = wait(stop.as_fd(), stop, Some(Instant::now() + Duration::from_millis(50))) {
            break;
        }
    }
    Vec::new()
}

/// What the program that the files come from sends.
fn read(queue: &EventQueue<State>, offer: &WlDataOffer, stop: &PipeReader) -> Option<Vec<u8>> {
    let (mut from, to) = std::io::pipe().ok()?;
    offer.receive(LIST.into(), to.as_fd());
    let _ = queue.flush();
    // Or the list would never end.
    drop(to);
    let until = Instant::now() + PATIENCE;
    let (mut list, mut part) = (Vec::new(), [0; 4096]);
    while Instant::now() < until && list.len() < 1 << 20 {
        match wait(from.as_fd(), stop, Some(until)) {
            Wait::Stop => return None,
            Wait::Nothing => {}
            Wait::Ready => match from.read(&mut part) {
                Ok(0) => return Some(list),
                Ok(n) => list.extend(&part[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return None,
            },
        }
    }
    None
}

enum Wait {
    Ready,
    Stop,
    Nothing,
}

/// Waits until there is something to read, CUE closes or the time is up.
fn wait(fd: BorrowedFd, stop: &PipeReader, until: Option<Instant>) -> Wait {
    let left = until.and_then(|t| Timespec::try_from(t.saturating_duration_since(Instant::now())).ok());
    let mut both = [PollFd::from_borrowed_fd(fd, PollFlags::IN), PollFd::new(stop, PollFlags::IN)];
    match poll(&mut both, left.as_ref()) {
        Ok(0) | Err(Errno::INTR) => Wait::Nothing,
        Ok(_) if both[1].revents().is_empty() => Wait::Ready,
        _ => Wait::Stop,
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(state: &mut State, device: &WlDataDevice, event: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {
        match event {
            wl_data_device::Event::Enter { serial, id: Some(offer), .. } => {
                state.leave(device);
                let files = offer.data::<AtomicBool>().is_some_and(|f| f.load(Relaxed));
                if files {
                    offer.accept(serial, Some(LIST.into()));
                    // Never "move": the other program would delete the file.
                    offer.set_actions(DndAction::Copy, DndAction::Copy);
                }
                state.drags.push(Drag { device: device.clone(), offer, serial, files, dropped: false });
            }
            wl_data_device::Event::Leave => state.leave(device),
            wl_data_device::Event::Drop => {
                if let Some(d) = state.drags.iter_mut().find(|d| d.device == *device) {
                    d.dropped = true;
                }
            }
            // The clipboard has a data device of its own for this.
            wl_data_device::Event::Selection { id: Some(offer) } => offer.destroy(),
            _ => {}
        }
        state.show();
    }

    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, AtomicBool::new(false)),
    ]);
}

/// With each offer CUE keeps whether it has files.
impl Dispatch<WlDataOffer, AtomicBool> for State {
    fn event(_: &mut State, _: &WlDataOffer, event: wl_data_offer::Event, files: &AtomicBool, _: &Connection, _: &QueueHandle<State>) {
        if matches!(event, wl_data_offer::Event::Offer { mime_type } if mime_type == LIST) {
            files.store(true, Relaxed);
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(state: &mut State, _: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {
        // At the start, and when a keyboard comes or goes. The clipboard makes
        // its data device anew then.
        if matches!(event, wl_seat::Event::Capabilities { .. }) {
            state.due = Some(Instant::now() + SETTLED);
        }
    }
}

impl Dispatch<WlDataDeviceManager, ()> for State {
    fn event(_: &mut State, _: &WlDataDeviceManager, _: wl_data_device_manager::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {}
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut State, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<State>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_files_is_understood() {
        let read = |list: &str| paths(list.as_bytes());
        assert_eq!(read("file:///home/me/a%20b.mp4\r\n"), [Path::new("/home/me/a b.mp4")]);
        assert_eq!(read("# two files\r\nfile:///a.mp4\r\nfile:///b.srt\r\n"), [Path::new("/a.mp4"), Path::new("/b.srt")]);
        assert_eq!(read("file:///%E0%B8%81%20100%25.mov\n"), [Path::new("/ก 100%.mov")]);
        assert_eq!(read("file://laptop/home/a.mp4"), [Path::new("/home/a.mp4")], "with the name of the computer");
        assert_eq!(read("file:/home/a.mp4\0"), [Path::new("/home/a.mp4")], "as Java writes it");
        for other in ["", "\r\n", "https://example.com/a.mp4", "smb://disk/a.mp4", "file://laptop", "file:a.mp4", "/home/a.mp4"] {
            assert!(read(other).is_empty(), "{other}");
        }
        let odd = &paths(b"file:///caf%E9.mp4")[0];
        assert_eq!(odd.as_os_str().as_encoded_bytes(), b"/caf\xe9.mp4", "a name that is not Unicode");
    }

    #[test]
    fn a_dropped_file_reaches_the_window_once() {
        let (files, ctx) = (Files::default(), egui::Context::default());
        let look = || {
            let mut raw = egui::RawInput { hovered_files: vec![Default::default(); 2], ..Default::default() };
            files.tell(&ctx, &mut raw);
            (raw.hovered_files.len(), raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect::<Vec<_>>())
        };
        assert_eq!(look(), (0, vec![]));
        files.over.store(true, Relaxed);
        assert_eq!(look(), (1, vec![]));
        files.over.store(false, Relaxed);
        files.dropped.lock().unwrap().push("/a.mp4".into());
        assert_eq!(look(), (0, vec!["/a.mp4".into()]));
        assert_eq!(look(), (0, vec![]));
    }

    #[test]
    fn the_clipboard_stays_where_only_one_may_listen() {
        let kde = ["wl_compositor", "wl_seat", "zwlr_layer_shell_v1", "org_kde_plasma_shell"];
        assert!(shares(kde.into_iter()));
        assert!(!shares(["wl_compositor", "wl_seat", "gtk_shell1"].into_iter()), "GNOME");
        assert!(!shares(["zwlr_layer_shell_v1", "hyprland_toplevel_export_manager_v1"].into_iter()), "Hyprland");
        assert!(!shares(["wl_compositor", "wl_seat"].into_iter()), "one that nobody tried");
    }
}
