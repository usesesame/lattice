use latticeui::layout::Rect;
use latticeui::paint::{DisplayList, Item};
use latticeui::platform::{
    self, App, ClipboardRequest, Event, FrameBackend, Reply, Waker, WindowCommand, WindowOptions,
};
use latticeui::raster::{Canvas, PixelRect, SurfaceInfo};
use latticeui::style::value::Rgba;
use latticeui::view::PreparedFrame;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Probe {
    list: DisplayList,
    frames: Vec<FrameBackend>,
    resized: bool,
    waker: Option<Waker>,
    worker: Arc<AtomicBool>,
    timer: Option<Instant>,
    redrawn: bool,
    shutdowns: usize,
    activation_deadline: Option<Instant>,
    accessibility_updates: usize,
    copy: Option<ClipboardRequest>,
    copied: Vec<bool>,
    closer: Option<Waker>,
    in_front: bool,
    hidden: bool,
    leaving: bool,
    leave: Arc<AtomicBool>,
    #[cfg(target_os = "windows")]
    excluded_before_shown: bool,
}

const TITLE: &str = "Lattice window test";
const LONGEST_GOODBYE: Duration = Duration::from_secs(5);

#[cfg(target_os = "windows")]
fn excluded_and_hidden() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowDisplayAffinity, IsWindowVisible, WDA_EXCLUDEFROMCAPTURE,
    };
    let title: Vec<u16> = TITLE.encode_utf16().chain([0]).collect();
    let mut affinity = 0;
    unsafe {
        let window = FindWindowW(std::ptr::null(), title.as_ptr());
        !window.is_null()
            && IsWindowVisible(window) == 0
            && GetWindowDisplayAffinity(window, &mut affinity) != 0
            && affinity == WDA_EXCLUDEFROMCAPTURE
    }
}

impl Probe {
    fn leave_from_a_worker(&mut self) {
        self.leaving = true;
        let leave = self.leave.clone();
        let waker = self.closer.take().unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            leave.store(true, Ordering::Release);
            waker.wake();
            std::thread::sleep(LONGEST_GOODBYE);
            eprintln!("the window stayed after a worker asked it to close");
            std::process::exit(1);
        });
    }

    fn scene(&mut self, surface: SurfaceInfo) {
        let (width, height) = surface.logical_size();
        let x = if self.worker.load(Ordering::Acquire) {
            width * 0.5
        } else {
            0.
        };
        self.list.items.clear();
        self.list.items.push(Item::Fill {
            rect: Rect {
                x,
                y: 0.,
                width: width * 0.5,
                height,
            },
            radii: Default::default(),
            color: Rgba::new(0.12, 0.42, 0.32, 1.),
        });
    }
}

impl App for Probe {
    fn connect(&mut self, waker: Waker) {
        self.closer = Some(waker.clone());
        self.waker = Some(waker);
    }

    fn excluded_from_capture(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event) -> Reply {
        #[cfg(target_os = "windows")]
        if matches!(event, Event::Settings(_)) && !self.resized {
            self.excluded_before_shown |= excluded_and_hidden();
        }
        if let Event::Focus(focused) = event {
            self.in_front = *focused;
        }
        if let Event::Resized {
            width,
            height,
            scale,
        } = event
        {
            self.resized = *width > 0. && *height > 0. && *scale > 0.;
        }
        Reply::default()
    }

    fn draw(&mut self, canvas: &mut Canvas) -> Vec<PixelRect> {
        self.scene(canvas.surface_info());
        let damage = vec![canvas.full()];
        canvas.redraw(&self.list, &damage);
        damage
    }

    fn prepare(&mut self, surface: SurfaceInfo) -> Option<PreparedFrame<'_>> {
        self.scene(surface);
        Some(PreparedFrame::Ready {
            display_list: &self.list,
            frame_serial: self.frames.len() as u64,
            surface,
        })
    }

    fn presented(&mut self, backend: FrameBackend) {
        assert!(self.resized);
        self.frames.push(backend);
        if self.activation_deadline.is_some() {
            return;
        }
        if let Some(waker) = self.waker.take() {
            let ready = self.worker.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                ready.store(true, Ordering::Release);
                waker.wake();
            });
        } else if self.worker.load(Ordering::Acquire) {
            self.redrawn = true;
            self.timer
                .get_or_insert_with(|| Instant::now() + Duration::from_millis(100));
        }
    }

    fn tick(&mut self, now: Instant) -> Reply {
        if self.hidden && !self.in_front && self.copied.is_empty() {
            self.copy.get_or_insert_with(|| ClipboardRequest::Copy {
                text: "asked for behind another window".into(),
                sensitive: true,
                clear_after: Some(Duration::from_secs(20)),
            });
        }
        if self.task_deadline().is_some_and(|t| t <= now) {
            self.leave_from_a_worker();
        }
        Reply {
            redraw: !self.redrawn && self.worker.load(Ordering::Acquire),
            close: self.leave.load(Ordering::Acquire),
            ..Default::default()
        }
    }

    fn task_deadline(&self) -> Option<Instant> {
        self.activation_deadline
            .or(self.timer)
            .filter(|_| !self.leaving)
    }
    fn wake(&mut self) -> Option<Instant> {
        None
    }
    fn take_window_command(&mut self) -> Option<WindowCommand> {
        (!std::mem::replace(&mut self.hidden, self.redrawn) && self.redrawn)
            .then_some(WindowCommand::Hide)
    }
    fn shutdown(&mut self) {
        self.shutdowns += 1;
    }
    fn clipboard(&mut self) -> Vec<ClipboardRequest> {
        self.copy.take().into_iter().collect()
    }
    fn clipboard_written(&mut self, success: bool) {
        self.copied.push(success);
    }
    fn text_input(&mut self) -> Option<platform::ime::TextInput> {
        None
    }
    fn accessibility(&mut self, title: &str, full: bool) -> latticeui::accesskit::TreeUpdate {
        use latticeui::accesskit::{Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
        assert!(self.accessibility_updates > 0 || full);
        self.activation_deadline = None;
        self.accessibility_updates += 1;
        let root = NodeId(1);
        let mut window = Node::new(Role::Window);
        window.set_label(title);
        TreeUpdate {
            nodes: vec![(root, window)],
            tree: full.then(|| TreeInfo::new(root)),
            tree_id: TreeId::ROOT,
            focus: root,
        }
    }
}

fn main() {
    let mut options = WindowOptions::new(TITLE, "dev.lattice.window-test", 320, 240);
    options.start_minimized = platform::shell::launched_minimized(std::env::args_os().skip(1));
    let require_access = std::env::args().any(|arg| arg == "--require-accessibility");
    let mut probe = Probe {
        activation_deadline: require_access.then(|| Instant::now() + Duration::from_secs(30)),
        ..Default::default()
    };
    platform::run(options.clone(), &mut probe).unwrap();
    if require_access {
        assert!(
            probe.accessibility_updates >= 2,
            "expected activation and an accessibility update"
        );
        println!("Accessibility updates: {}", probe.accessibility_updates);
    }
    assert!(probe.redrawn && probe.timer.is_some_and(|t| Instant::now() >= t));
    assert_eq!(probe.shutdowns, 1);
    assert!(probe.frames.len() >= 2);
    #[cfg(target_os = "windows")]
    assert!(
        probe.excluded_before_shown,
        "the window was shown before it left screenshots"
    );
    println!("Presented frames using {:?}", probe.frames);
    if std::env::args().any(|arg| arg == "--require-gpu") {
        assert!(
            !probe.frames.contains(&FrameBackend::Cpu),
            "CPU fallback during GPU check"
        );
    }
    if !cfg!(feature = "gpu")
        || platform::RendererChoice::from_env() == platform::RendererChoice::Cpu
    {
        assert!(
            probe
                .frames
                .iter()
                .all(|backend| *backend == FrameBackend::Cpu)
        );
    }
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        assert_eq!(
            probe.copied,
            [true],
            "a copy asked for behind another window must reach the clipboard"
        );
        assert!(platform::run(options, &mut probe).is_err());
        assert_eq!(probe.shutdowns, 2);
    }
}
