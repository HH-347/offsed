//! The window: it hands over what happens in it, and shows the picture that comes back.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use offsed_app::{Shell, host::Desktop};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Fullscreen, Window, WindowId};

type Surface = softbuffer::Surface<Rc<Window>, Rc<Window>>;

struct Program {
    shell: Shell,
    window: Option<(Rc<Window>, Surface, egui_winit::State)>,
    first: Option<PathBuf>,
    title: String,
}

impl Program {
    fn frame(&mut self, el: &ActiveEventLoop) {
        let Some((window, surface, state)) = &mut self.window else { return };
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width.min(16000)), NonZeroU32::new(size.height.min(16000))) else { return };
        let input = state.take_egui_input(window);
        if surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buffer) = surface.buffer_mut() else { return };
        let frame = self.shell.frame(input, &mut buffer, w.get() as usize, h.get() as usize);
        window.pre_present_notify();
        let _ = buffer.present();
        state.handle_platform_output(window, frame.output);
        let title = self.shell.app.title();
        if title != self.title {
            window.set_title(&title);
            self.title = title;
        }
        let full = self.shell.app.full_screen();
        if full != window.fullscreen().is_some() {
            window.set_fullscreen(full.then_some(Fullscreen::Borderless(None)));
        }
        let window = window.clone();
        // dialogs of the system and the like, now that the picture is shown
        if self.shell.app.work() {
            window.request_redraw();
        }
        if self.shell.app.quit {
            el.exit();
        }
        if frame.again.is_zero() {
            window.request_redraw();
        } else {
            el.set_control_flow(match Instant::now().checked_add(frame.again) {
                Some(at) => ControlFlow::WaitUntil(at),
                None => ControlFlow::Wait,
            });
        }
    }
}

impl ApplicationHandler for Program {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("offsed")
            .with_window_icon(icon())
            .with_min_inner_size(winit::dpi::LogicalSize::new(420.0, 320.0))
            .with_inner_size(winit::dpi::LogicalSize::new(1180.0, 800.0));
        let window = Rc::new(el.create_window(attributes).expect("no window"));
        window.set_ime_allowed(true);
        let context = softbuffer::Context::new(window.clone()).expect("no picture");
        let surface = softbuffer::Surface::new(&context, window.clone()).expect("no picture");
        let state = egui_winit::State::new(self.shell.ctx.clone(), egui::ViewportId::ROOT, el, Some(window.scale_factor() as f32), window.theme(), Some(8192));
        let mut host = Desktop::new();
        host.window = Some(window.clone());
        self.shell.app.host = Box::new(host);
        self.window = Some((window, surface, state));
        self.shell.app.start(self.first.take());
        self.frame(el);
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if let (StartCause::ResumeTimeReached { .. }, Some((window, ..))) = (cause, &self.window) {
            window.request_redraw();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some((window, _, state)) = &mut self.window else { return };
        if state.on_window_event(window, &event).repaint {
            window.request_redraw();
        }
        match event {
            WindowEvent::CloseRequested => {
                self.shell.app.close();
                window.request_redraw();
            }
            WindowEvent::RedrawRequested => self.frame(el),
            _ => {}
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.shell.app.end();
    }
}

fn icon() -> Option<winit::window::Icon> {
    let image = image::load_from_memory(include_bytes!("../icon.png")).ok()?.into_rgba8();
    let (w, h) = image.dimensions();
    winit::window::Icon::from_rgba(image.into_raw(), w, h).ok()
}

fn main() {
    let first = std::env::args_os().nth(1).map(PathBuf::from).filter(|p| p.is_file());
    let shell = Shell::new(Box::new(Desktop::new()));
    let mut program = Program { shell, window: None, first, title: String::new() };
    let el = EventLoop::new().expect("no window system");
    el.run_app(&mut program).expect("the window stopped");
}
