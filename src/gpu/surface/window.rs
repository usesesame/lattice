use super::{GpuRenderer, GpuSurface, SurfacePlan, SurfacePresentResult, block_on};
use crate::gpu::{ATLAS_SIZE, MAX_LAYER_VRAM_BYTES};
use crate::paint::DisplayList;
use crate::platform::FrameBackend;
use crate::raster::SurfaceInfo;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use winit::window::Window;

const SETUP_TIMEOUT: Duration = Duration::from_secs(8);

struct Pending<T> {
    deadline: Instant,
    result: mpsc::Receiver<T>,
}

impl<T: Send + 'static> Pending<T> {
    fn start(build: impl FnOnce() -> T + Send + 'static) -> std::io::Result<Self> {
        let (sender, result) = mpsc::sync_channel(1);
        let deadline = Instant::now() + SETUP_TIMEOUT;
        std::thread::Builder::new()
            .name("lattice-gpu".into())
            .spawn(move || {
                let _ = sender.send(build());
            })?;
        Ok(Self { deadline, result })
    }

    fn poll(&self, now: Instant) -> Result<Option<T>, &'static str> {
        match self.result.try_recv() {
            Ok(value) => Ok(Some(value)),
            Err(mpsc::TryRecvError::Disconnected) => Err("device worker stopped"),
            Err(mpsc::TryRecvError::Empty) if now >= self.deadline => Err("device setup timed out"),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
        }
    }
}

type Finish = Box<dyn FnOnce() -> GpuRenderer + Send>;

enum Device {
    Starting(SurfacePlan, Pending<Result<Finish, crate::gpu::GpuError>>),
    Ready(Box<GpuSurface>),
}

struct Candidate {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    backend: FrameBackend,
}

impl Candidate {
    fn start(self, window: &Arc<Window>) -> Result<Device, crate::gpu::GpuError> {
        let surface = self
            .instance
            .create_surface(window.clone())
            .map_err(|e| crate::gpu::GpuError::DeviceInit(e.to_string()))?;
        let plan = SurfacePlan::new(surface, &self.adapter)?;
        let format = plan.format;
        let pending = Pending::start(move || {
            GpuRenderer::prepare_device(self.adapter, format, ATLAS_SIZE, MAX_LAYER_VRAM_BYTES)
                .map(|finish| Box::new(finish) as Finish)
        })
        .map_err(|e| crate::gpu::GpuError::DeviceInit(e.to_string()))?;
        Ok(Device::Starting(plan, pending))
    }
}

fn backends(preference: Option<&str>) -> Vec<(FrameBackend, wgpu::Backends)> {
    if cfg!(target_os = "macos") {
        return vec![(FrameBackend::Metal, wgpu::Backends::METAL)];
    }
    let mut order = vec![
        (FrameBackend::Vulkan, wgpu::Backends::VULKAN),
        (FrameBackend::DirectX12, wgpu::Backends::DX12),
    ];
    if preference.is_some_and(|p| p.eq_ignore_ascii_case("dx12")) {
        order.reverse();
    }
    order
}

fn candidates() -> impl Iterator<Item = Candidate> {
    backends(std::env::var("LATTICE_GPU_BACKEND").ok().as_deref())
        .into_iter()
        .flat_map(|(backend, backends)| {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends,
                ..wgpu::InstanceDescriptor::new_without_display_handle()
            });
            let mut adapters = block_on(instance.enumerate_adapters(backends));
            adapters.retain(|a| a.get_info().device_type != wgpu::DeviceType::Cpu);
            adapters.sort_by_key(|a| match a.get_info().device_type {
                wgpu::DeviceType::DiscreteGpu => 0,
                wgpu::DeviceType::IntegratedGpu => 1,
                _ => 2,
            });
            adapters.into_iter().map(move |adapter| Candidate {
                instance: instance.clone(),
                adapter,
                backend,
            })
        })
}

pub(crate) struct WindowGpu {
    remaining: Box<dyn Iterator<Item = Candidate>>,
    active: Option<(FrameBackend, Device)>,
}

pub(crate) enum Outcome {
    Presented(FrameBackend),
    Deferred,
    Exhausted,
}

impl WindowGpu {
    pub fn new() -> Self {
        Self {
            remaining: Box::new(candidates()),
            active: None,
        }
    }

    pub fn scrub_session(&mut self) {
        if let Some((_, Device::Ready(gpu))) = self.active.as_mut() {
            gpu.scrub_session();
        }
    }

    pub fn present(
        &mut self,
        window: &Arc<Window>,
        list: &DisplayList,
        info: SurfaceInfo,
        current: impl Fn() -> bool,
    ) -> Outcome {
        loop {
            if !current() {
                return Outcome::Deferred;
            }
            let (backend, device) = match self.active.take() {
                Some(active) => active,
                None => {
                    let Some(candidate) = self.remaining.next() else {
                        return Outcome::Exhausted;
                    };
                    let backend = candidate.backend;
                    match candidate.start(window) {
                        Ok(device) => (backend, device),
                        Err(_) => {
                            eprintln!("lattice: {backend:?} surface unavailable");
                            continue;
                        }
                    }
                }
            };
            let mut gpu = match device {
                Device::Starting(plan, pending) => match pending.poll(Instant::now()) {
                    Ok(None) => {
                        self.active = Some((backend, Device::Starting(plan, pending)));
                        return Outcome::Deferred;
                    }
                    Ok(Some(Ok(finish))) => {
                        Box::new(plan.attach(finish(), info.width as u32, info.height as u32))
                    }
                    Ok(Some(Err(_))) => {
                        eprintln!("lattice: {backend:?} device setup failed");
                        continue;
                    }
                    Err(reason) => {
                        eprintln!("lattice: {backend:?} {reason}");
                        continue;
                    }
                },
                Device::Ready(gpu) => gpu,
            };
            let outcome = match gpu.render_and_present(list, info, || {
                if !current() {
                    return false;
                }
                window.pre_present_notify();
                true
            }) {
                SurfacePresentResult::Presented => Outcome::Presented(backend),
                SurfacePresentResult::Skipped => Outcome::Deferred,
                SurfacePresentResult::FallbackToCpu(_reason) => {
                    eprintln!("lattice: {backend:?} presentation failed");
                    continue;
                }
            };
            self.active = Some((backend, Device::Ready(gpu)));
            return outcome;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_backend_order_retains_the_other_gpu_path() {
        let order = |choice| {
            backends(choice)
                .into_iter()
                .map(|(backend, _)| backend)
                .collect::<Vec<_>>()
        };
        if cfg!(target_os = "macos") {
            assert_eq!(order(None), [FrameBackend::Metal]);
            assert_eq!(order(Some("dx12")), [FrameBackend::Metal]);
        } else {
            assert_eq!(order(None), [FrameBackend::Vulkan, FrameBackend::DirectX12]);
            assert_eq!(
                order(Some("DX12")),
                [FrameBackend::DirectX12, FrameBackend::Vulkan]
            );
            assert_eq!(order(Some("unknown")), order(None));
        }
    }

    #[test]
    fn a_stalled_attempt_expires_without_accepting_its_late_result() {
        let (sender, result) = mpsc::sync_channel(1);
        let now = Instant::now();
        let pending = Pending {
            deadline: now + SETUP_TIMEOUT,
            result,
        };
        assert_eq!(pending.poll(now), Ok(None));
        assert_eq!(
            pending.poll(pending.deadline),
            Err("device setup timed out")
        );
        drop(pending);
        assert!(sender.send(1).is_err());
    }

    #[test]
    fn completed_and_disconnected_workers_do_not_wait_for_a_timeout() {
        let (sender, result) = mpsc::sync_channel(1);
        let now = Instant::now();
        let pending = Pending {
            deadline: now + SETUP_TIMEOUT,
            result,
        };
        sender.send(42).unwrap();
        drop(sender);
        assert_eq!(pending.poll(now), Ok(Some(42)));
        assert_eq!(pending.poll(now), Err("device worker stopped"));
    }
}
