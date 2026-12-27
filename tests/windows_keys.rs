//! The way from Windows to CUE: what Windows says when somebody presses a key,
//! through the window toolkit. Only real Windows can tell. In Wine this fails:
//! there twelve letters are taken for other keys, and C for "less sound".
#![cfg(windows)]
use std::sync::mpsc::channel;
use std::time::Duration;

use egui_winit::winit::application::ApplicationHandler;
use egui_winit::winit::event::WindowEvent;
use egui_winit::winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use egui_winit::winit::platform::windows::EventLoopBuilderExtWindows;
use egui_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use egui_winit::winit::window::{Window, WindowId};
use egui_winit::{egui, State};

#[link(name = "user32")]
extern "system" {
    fn MapVirtualKeyW(key: u32, kind: u32) -> u32;
    fn SetKeyboardState(keys: *const u8) -> i32;
    fn SendMessageW(window: isize, message: u32, key: usize, more: isize) -> isize;
}

/// A window that nobody sees, and what it hears.
#[derive(Default)]
struct Ear {
    window: Option<(Window, State)>,
    heard: Vec<egui::Event>,
    rounds: u32,
}

/// Tells the window that a key goes down and up again, as Windows does.
fn press(window: isize, key: u8, ctrl: bool) {
    const CTRL: [usize; 2] = [0x11, 0xA2]; // any of them, and the left one
    let mut keys = [0u8; 256];
    if ctrl {
        CTRL.into_iter().for_each(|k| keys[k] = 0x80);
    }
    unsafe {
        let place = (MapVirtualKeyW(key.into(), 0) as isize) << 16 | 1;
        keys[key as usize] = 0x80;
        SetKeyboardState(keys.as_ptr());
        SendMessageW(window, 0x100, key.into(), place);
        keys[key as usize] = 0;
        SetKeyboardState(keys.as_ptr());
        SendMessageW(window, 0x101, key.into(), place | 0b11 << 30);
    }
}

impl ApplicationHandler for Ear {
    fn resumed(&mut self, app: &ActiveEventLoop) {
        // The toolkit would go on for ever if this panicked.
        let Ok(window) = app.create_window(Window::default_attributes().with_visible(false)) else { return app.exit() };
        let Ok(RawWindowHandle::Win32(h)) = window.window_handle().map(|h| h.as_raw()) else { return app.exit() };
        (b'A'..=b'Z').for_each(|k| press(h.hwnd.get(), k, false));
        [b'X', b'C'].into_iter().for_each(|k| press(h.hwnd.get(), k, true));
        let state = State::new(Default::default(), egui::ViewportId::ROOT, &window, None, None, None);
        self.window = Some((window, state));
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        let Some((window, state)) = &mut self.window else { return };
        let _ = state.on_window_event(window, &e);
        self.heard.append(&mut state.take_egui_input(window).events);
    }

    fn about_to_wait(&mut self, app: &ActiveEventLoop) {
        self.rounds += 1;
        if self.rounds > 20 {
            app.exit();
        }
    }
}

#[test]
fn every_letter_is_heard_as_itself_and_two_cut_and_copy() {
    let (tell, told) = channel();
    std::thread::spawn(move || {
        let app = EventLoop::builder().with_any_thread(true).build().unwrap();
        app.set_control_flow(ControlFlow::Poll);
        let mut ear = Ear::default();
        app.run_app(&mut ear).unwrap();
        tell.send(ear.heard)
    });
    let heard = told.recv_timeout(Duration::from_secs(60)).expect("the window does not answer");
    let letter = |e: &egui::Event| match e {
        egui::Event::Key { key, pressed: true, .. } => Some(key.name()),
        egui::Event::Cut => Some("cut"),
        egui::Event::Copy => Some("copy"),
        _ => None,
    };
    let heard: Vec<&str> = heard.iter().filter_map(letter).collect();
    assert_eq!(heard.join(" "), "A B C D E F G H I J K L M N O P Q R S T U V W X Y Z cut copy");
}
