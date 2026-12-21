use super::error;
use crate::platform::{App, PlatformError};
use crate::raster::{Canvas, SurfaceInfo};
use std::sync::Arc;
use winit::window::Window;

#[cfg(feature = "gpu")]
use crate::gpu::surface::window::{Outcome, WindowGpu};
use crate::platform::FrameBackend;

pub(super) struct Presenter {
    #[cfg(feature = "gpu")]
    gpu: Option<WindowGpu>,
    #[cfg(feature = "gpu")]
    retry_gpu: bool,
    cpu: Option<Cpu>,
    cpu_dirty: bool,
}

impl Default for Presenter {
    fn default() -> Self {
        Self {
            #[cfg(feature = "gpu")]
            gpu: None,
            #[cfg(feature = "gpu")]
            retry_gpu: true,
            cpu: None,
            cpu_dirty: true,
        }
    }
}

struct Cpu {
    surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
    canvas: Canvas,
}

pub(super) enum Frame {
    Presented(FrameBackend),
    Unchanged,
    #[cfg(feature = "gpu")]
    Deferred,
    Empty,
}

impl Presenter {
    pub fn invalidate(&mut self) {
        #[cfg(feature = "gpu")]
        {
            self.retry_gpu = true;
        }
        self.cpu_dirty = true;
    }

    pub fn reset_session(&mut self) {
        self.invalidate();
        #[cfg(feature = "gpu")]
        if let Some(gpu) = &mut self.gpu {
            gpu.scrub_session();
        }
        if let Some(cpu) = &mut self.cpu {
            cpu.canvas
                .reset(1, 1, 1.0, crate::style::value::Rgba::WHITE);
            cpu.canvas.glyphs.clear();
        }
    }

    pub fn present(
        &mut self,
        window: &Arc<Window>,
        app: &mut dyn App,
        info: SurfaceInfo,
    ) -> Result<Frame, PlatformError> {
        if let Some(cpu) = &mut self.cpu {
            let result = cpu.present(window, app, info, self.cpu_dirty)?;
            if matches!(result, Frame::Presented(_)) {
                self.cpu_dirty = false;
            }
            return Ok(result);
        }
        #[cfg(feature = "gpu")]
        {
            use crate::platform::{GpuPrepareStep, RendererChoice, prepare_for_gpu};
            let gate = app.session_monitor().map(|m| m.gate());
            if self.gpu.is_some() || RendererChoice::from_env() != RendererChoice::Cpu {
                match prepare_for_gpu(app, info, self.retry_gpu) {
                    GpuPrepareStep::Render(list) => {
                        match self.gpu.get_or_insert_with(WindowGpu::new).present(
                            window,
                            list,
                            info,
                            || current(gate.as_ref()),
                        ) {
                            Outcome::Presented(backend) => {
                                self.retry_gpu = false;
                                return Ok(Frame::Presented(backend));
                            }
                            Outcome::Deferred => {
                                self.retry_gpu = true;
                                return Ok(Frame::Deferred);
                            }
                            Outcome::Exhausted => {
                                eprintln!("lattice: no usable GPU remains, using CPU")
                            }
                        }
                    }
                    GpuPrepareStep::Skip => return Ok(Frame::Unchanged),
                    GpuPrepareStep::Empty => {
                        self.retry_gpu = true;
                        return Ok(Frame::Empty);
                    }
                    GpuPrepareStep::Fallback => {}
                }
                self.gpu = None;
            }
        }
        let context = softbuffer::Context::new(window.clone()).map_err(error)?;
        let cpu = self.cpu.insert(Cpu {
            surface: softbuffer::Surface::new(&context, window.clone()).map_err(error)?,
            canvas: Canvas::new(info.width, info.height, info.scale, info.background),
        });
        let result = cpu.present(window, app, info, true)?;
        if matches!(result, Frame::Presented(_)) {
            self.cpu_dirty = false;
        }
        Ok(result)
    }
}

impl Cpu {
    fn present(
        &mut self,
        window: &Window,
        app: &mut dyn App,
        info: SurfaceInfo,
        force: bool,
    ) -> Result<Frame, PlatformError> {
        self.canvas
            .ensure(info.width, info.height, info.scale, info.background);
        let areas = app.draw(&mut self.canvas);
        if areas.is_empty() && !force {
            return Ok(Frame::Unchanged);
        }
        let width = (info.width as u32).try_into().map_err(error)?;
        let height = (info.height as u32).try_into().map_err(error)?;
        self.surface.resize(width, height).map_err(error)?;
        let mut pixels = self.surface.buffer_mut().map_err(error)?;
        self.canvas.write_xrgb8888(&mut pixels);
        if !current(app.session_monitor().map(|monitor| monitor.gate()).as_ref()) {
            return Ok(Frame::Empty);
        }
        window.pre_present_notify();
        pixels.present().map_err(error)?;
        Ok(Frame::Presented(FrameBackend::Cpu))
    }
}

fn current(gate: Option<&crate::platform::session::Gate>) -> bool {
    gate.is_none_or(|gate| !gate.pending())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::session::{HostState, Monitor};

    #[test]
    fn a_reset_during_rendering_cancels_the_old_frame_but_allows_the_lock_screen() {
        let (monitor, mut source) = Monitor::from_host(HostState::Active);
        let gate = monitor.gate();
        assert!(current(Some(&gate)));
        source.notify(HostState::Blocked);
        assert!(!current(Some(&gate)));
        assert!(monitor.take() && monitor.blocked());
        assert!(current(Some(&gate)));
        source.notify(HostState::Active);
        assert!(!current(Some(&gate)));
    }
}
