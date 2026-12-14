use super::{GpuError, GpuFormat, GpuRenderer, MAX_BUFFER_PIXELS, block_on, platform_backends};
use crate::paint::DisplayList;
use crate::raster::SurfaceInfo;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceAcquire {
    Success,
    Suboptimal,
    Outdated,
    Lost,
    Timeout,
    Occluded,
    Validation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryAction {
    Render,
    ReconfigureAndRetry,
    SkipFrame,
    FallbackToCpu,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SwapchainRecovery {
    consecutive_reconfigures: u8,
}

impl SwapchainRecovery {
    const MAX_RETRIES: u8 = 2;

    pub fn decide(&mut self, outcome: SurfaceAcquire) -> RecoveryAction {
        match outcome {
            SurfaceAcquire::Success => {
                self.consecutive_reconfigures = 0;
                RecoveryAction::Render
            }
            SurfaceAcquire::Timeout | SurfaceAcquire::Occluded => RecoveryAction::SkipFrame,
            SurfaceAcquire::Suboptimal | SurfaceAcquire::Outdated | SurfaceAcquire::Lost => {
                if self.consecutive_reconfigures >= Self::MAX_RETRIES {
                    RecoveryAction::FallbackToCpu
                } else {
                    self.consecutive_reconfigures += 1;
                    RecoveryAction::ReconfigureAndRetry
                }
            }
            SurfaceAcquire::Validation => RecoveryAction::FallbackToCpu,
        }
    }

    pub fn reset(&mut self) {
        self.consecutive_reconfigures = 0;
    }
}

pub fn choose_surface_format(formats: &[wgpu::TextureFormat]) -> Option<GpuFormat> {
    if formats.contains(&wgpu::TextureFormat::Bgra8Unorm) {
        Some(GpuFormat::Bgra8Unorm)
    } else if formats.contains(&wgpu::TextureFormat::Rgba8Unorm) {
        Some(GpuFormat::Rgba8Unorm)
    } else {
        None
    }
}

pub fn choose_present_mode(modes: &[wgpu::PresentMode]) -> wgpu::PresentMode {
    for preferred in [
        wgpu::PresentMode::Mailbox,
        wgpu::PresentMode::Immediate,
        wgpu::PresentMode::FifoRelaxed,
        wgpu::PresentMode::Fifo,
    ] {
        if modes.contains(&preferred) {
            return preferred;
        }
    }
    wgpu::PresentMode::Fifo
}

pub fn choose_alpha_mode(modes: &[wgpu::CompositeAlphaMode]) -> wgpu::CompositeAlphaMode {
    for preferred in [
        wgpu::CompositeAlphaMode::Opaque,
        wgpu::CompositeAlphaMode::PreMultiplied,
        wgpu::CompositeAlphaMode::Auto,
    ] {
        if modes.contains(&preferred) {
            return preferred;
        }
    }
    modes
        .first()
        .copied()
        .unwrap_or(wgpu::CompositeAlphaMode::Auto)
}

#[cfg(target_os = "linux")]
pub enum SurfacePresentResult {
    Presented,
    Skipped,
    FallbackToCpu(GpuError),
}

#[cfg(target_os = "linux")]
pub struct WaylandGpuSurface {
    surface: wgpu::Surface<'static>,
    renderer: GpuRenderer,
    config: wgpu::SurfaceConfiguration,
    configured: bool,
    recovery: SwapchainRecovery,
}

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
fn create_wayland_surface(
    instance: &wgpu::Instance,
    display: std::ptr::NonNull<std::ffi::c_void>,
    wl_surface: std::ptr::NonNull<std::ffi::c_void>,
) -> Result<wgpu::Surface<'static>, GpuError> {
    let raw_display =
        wgpu::rwh::RawDisplayHandle::Wayland(wgpu::rwh::WaylandDisplayHandle::new(display));
    let raw_window =
        wgpu::rwh::RawWindowHandle::Wayland(wgpu::rwh::WaylandWindowHandle::new(wl_surface));
    unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(raw_display),
            raw_window_handle: raw_window,
        })
    }
    .map_err(|e| GpuError::DeviceInit(e.to_string()))
}

#[cfg(target_os = "linux")]
impl WaylandGpuSurface {
    pub fn new(
        display_ptr: *mut std::ffi::c_void,
        surface_ptr: *mut std::ffi::c_void,
        initial_width: u32,
        initial_height: u32,
    ) -> Result<WaylandGpuSurface, GpuError> {
        let Some(display) = std::ptr::NonNull::new(display_ptr) else {
            return Err(GpuError::InvalidSurface("null wl_display pointer"));
        };
        let Some(wl_surface) = std::ptr::NonNull::new(surface_ptr) else {
            return Err(GpuError::InvalidSurface("null wl_surface pointer"));
        };
        let backends = platform_backends();
        if backends.is_empty() {
            return Err(GpuError::NoAdapter);
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface = create_wayland_surface(&instance, display, wl_surface)?;

        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .or_else(|_| {
            block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: Some(&surface),
                force_fallback_adapter: true,
                apply_limit_buckets: false,
            }))
        })
        .map_err(|_| GpuError::NoAdapter)?;

        let caps = surface.get_capabilities(&adapter);
        let format = choose_surface_format(&caps.formats).ok_or(GpuError::InvalidSurface(
            "no non-sRGB surface format supported",
        ))?;
        let present_mode = choose_present_mode(&caps.present_modes);
        let alpha_mode = choose_alpha_mode(&caps.alpha_modes);
        let renderer = GpuRenderer::from_adapter(
            adapter,
            format,
            super::ATLAS_SIZE,
            super::MAX_LAYER_VRAM_BYTES,
        )?;

        let max_dim = renderer.max_texture_dimension_2d();
        let width = initial_width.clamp(1, max_dim);
        let height = initial_height.clamp(1, max_dim);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: format.texture_format(),
            color_space: wgpu::SurfaceColorSpace::Auto,
            width,
            height,
            present_mode,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: Vec::new(),
        };

        Ok(WaylandGpuSurface {
            surface,
            renderer,
            config,
            configured: false,
            recovery: SwapchainRecovery::default(),
        })
    }

    pub fn format(&self) -> GpuFormat {
        self.renderer.format()
    }

    pub fn present_mode(&self) -> wgpu::PresentMode {
        self.config.present_mode
    }

    pub fn adapter_name(&self) -> &str {
        self.renderer.adapter_name()
    }

    fn configure(&mut self, width: u32, height: u32) -> Result<(), GpuError> {
        let max_dim = self.renderer.max_texture_dimension_2d();
        if width == 0 || height == 0 || width > max_dim || height > max_dim {
            return Err(GpuError::InvalidSurface("swapchain dimension out of range"));
        }
        let pixels = u64::from(width)
            .checked_mul(u64::from(height))
            .ok_or(GpuError::InvalidSurface("swapchain pixel count overflow"))?;
        if pixels > MAX_BUFFER_PIXELS {
            return Err(GpuError::InvalidSurface(
                "swapchain pixel count exceeds MAX_BUFFER_PIXELS",
            ));
        }
        self.configured = false;
        self.config.width = width;
        self.config.height = height;
        let device = self.renderer.device();
        let validation_guard = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let oom_guard = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal_guard = device.push_error_scope(wgpu::ErrorFilter::Internal);
        self.surface.configure(device, &self.config);
        super::pop_error_scopes(internal_guard, oom_guard, validation_guard)?;
        self.renderer.take_uncaptured_error()?;
        self.configured = true;
        Ok(())
    }

    fn discard_frame(&self, frame: wgpu::SurfaceTexture) -> Result<(), GpuError> {
        let device = self.renderer.device();
        let validation_guard = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let oom_guard = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal_guard = device.push_error_scope(wgpu::ErrorFilter::Internal);
        drop(frame);
        super::pop_error_scopes(internal_guard, oom_guard, validation_guard)?;
        self.renderer.take_uncaptured_error()
    }

    pub fn render_and_present(
        &mut self,
        list: &DisplayList,
        surface_info: SurfaceInfo,
        before_present: impl FnOnce(),
    ) -> SurfacePresentResult {
        let (width, height, _) = match self.renderer.validate_surface(surface_info) {
            Ok(v) => v,
            Err(err) => return SurfacePresentResult::FallbackToCpu(err),
        };
        if !self.configured || self.config.width != width || self.config.height != height {
            if let Err(err) = self.configure(width, height) {
                return SurfacePresentResult::FallbackToCpu(err);
            }
            self.recovery.reset();
        }

        let mut before_present = Some(before_present);
        loop {
            let (outcome, frame, acquire_err) = {
                let device = self.renderer.device();
                let validation_guard = device.push_error_scope(wgpu::ErrorFilter::Validation);
                let oom_guard = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
                let internal_guard = device.push_error_scope(wgpu::ErrorFilter::Internal);
                let acquired = self.surface.get_current_texture();
                let (outcome, frame) = match acquired {
                    wgpu::CurrentSurfaceTexture::Success(tex) => {
                        (SurfaceAcquire::Success, Some(tex))
                    }
                    wgpu::CurrentSurfaceTexture::Suboptimal(tex) => {
                        drop(tex);
                        (SurfaceAcquire::Suboptimal, None)
                    }
                    wgpu::CurrentSurfaceTexture::Outdated => (SurfaceAcquire::Outdated, None),
                    wgpu::CurrentSurfaceTexture::Lost => (SurfaceAcquire::Lost, None),
                    wgpu::CurrentSurfaceTexture::Timeout => (SurfaceAcquire::Timeout, None),
                    wgpu::CurrentSurfaceTexture::Occluded => (SurfaceAcquire::Occluded, None),
                    wgpu::CurrentSurfaceTexture::Validation => (SurfaceAcquire::Validation, None),
                };
                let scope_res =
                    super::pop_error_scopes(internal_guard, oom_guard, validation_guard);
                let uncaptured_res = self.renderer.take_uncaptured_error();
                (outcome, frame, scope_res.and(uncaptured_res).err())
            };
            if let Some(err) = acquire_err {
                if let Some(frame) = frame {
                    let _ = self.discard_frame(frame);
                }
                return SurfacePresentResult::FallbackToCpu(err);
            }
            match self.recovery.decide(outcome) {
                RecoveryAction::Render => {
                    let Some(frame) = frame else {
                        return SurfacePresentResult::FallbackToCpu(GpuError::Internal(
                            "missing swapchain frame".into(),
                        ));
                    };
                    let (view, view_err) = {
                        let device = self.renderer.device();
                        let validation_guard =
                            device.push_error_scope(wgpu::ErrorFilter::Validation);
                        let oom_guard = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
                        let internal_guard = device.push_error_scope(wgpu::ErrorFilter::Internal);
                        let view = frame
                            .texture
                            .create_view(&wgpu::TextureViewDescriptor::default());
                        let scope_res =
                            super::pop_error_scopes(internal_guard, oom_guard, validation_guard);
                        let uncaptured_res = self.renderer.take_uncaptured_error();
                        (view, scope_res.and(uncaptured_res).err())
                    };
                    if let Some(err) = view_err {
                        drop(view);
                        let _ = self.discard_frame(frame);
                        return SurfacePresentResult::FallbackToCpu(err);
                    }
                    if let Err(err) = self.renderer.render_to_view(list, surface_info, &view) {
                        drop(view);
                        let _ = self.discard_frame(frame);
                        return SurfacePresentResult::FallbackToCpu(err);
                    }
                    drop(view);
                    if let Some(hook) = before_present.take() {
                        hook();
                    }
                    let present_err = {
                        let device = self.renderer.device();
                        let validation_guard =
                            device.push_error_scope(wgpu::ErrorFilter::Validation);
                        let oom_guard = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
                        let internal_guard = device.push_error_scope(wgpu::ErrorFilter::Internal);
                        self.renderer.queue().present(frame);
                        let scope_res =
                            super::pop_error_scopes(internal_guard, oom_guard, validation_guard);
                        let uncaptured_res = self.renderer.take_uncaptured_error();
                        scope_res.and(uncaptured_res).err()
                    };
                    if let Some(err) = present_err {
                        return SurfacePresentResult::FallbackToCpu(err);
                    }
                    return SurfacePresentResult::Presented;
                }
                RecoveryAction::ReconfigureAndRetry => {
                    if let Some(frame) = frame
                        && let Err(err) = self.discard_frame(frame)
                    {
                        return SurfacePresentResult::FallbackToCpu(err);
                    }
                    if let Err(err) = self.configure(width, height) {
                        return SurfacePresentResult::FallbackToCpu(err);
                    }
                }
                RecoveryAction::SkipFrame => {
                    if let Some(frame) = frame
                        && let Err(err) = self.discard_frame(frame)
                    {
                        return SurfacePresentResult::FallbackToCpu(err);
                    }
                    return SurfacePresentResult::Skipped;
                }
                RecoveryAction::FallbackToCpu => {
                    if let Some(frame) = frame {
                        let _ = self.discard_frame(frame);
                    }
                    return SurfacePresentResult::FallbackToCpu(GpuError::Internal(
                        "swapchain recovery exhausted".into(),
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_format_selection_rejects_srgb_and_prefers_unorm() {
        assert_eq!(
            choose_surface_format(&[
                wgpu::TextureFormat::Bgra8UnormSrgb,
                wgpu::TextureFormat::Rgba8UnormSrgb,
            ]),
            None
        );
        assert_eq!(
            choose_surface_format(&[
                wgpu::TextureFormat::Bgra8UnormSrgb,
                wgpu::TextureFormat::Bgra8Unorm,
                wgpu::TextureFormat::Rgba8Unorm,
            ]),
            Some(GpuFormat::Bgra8Unorm)
        );
        assert_eq!(
            choose_surface_format(&[
                wgpu::TextureFormat::Rgba8UnormSrgb,
                wgpu::TextureFormat::Rgba8Unorm,
            ]),
            Some(GpuFormat::Rgba8Unorm)
        );
    }

    #[test]
    fn present_mode_selection_prefers_non_blocking_modes_over_fifo() {
        assert_eq!(
            choose_present_mode(&[
                wgpu::PresentMode::Fifo,
                wgpu::PresentMode::Immediate,
                wgpu::PresentMode::Mailbox,
            ]),
            wgpu::PresentMode::Mailbox
        );
        assert_eq!(
            choose_present_mode(&[wgpu::PresentMode::Fifo, wgpu::PresentMode::Immediate]),
            wgpu::PresentMode::Immediate
        );
        assert_eq!(
            choose_present_mode(&[wgpu::PresentMode::Fifo, wgpu::PresentMode::FifoRelaxed]),
            wgpu::PresentMode::FifoRelaxed
        );
        assert_eq!(
            choose_present_mode(&[wgpu::PresentMode::Fifo]),
            wgpu::PresentMode::Fifo
        );
        assert_eq!(choose_present_mode(&[]), wgpu::PresentMode::Fifo);
    }

    #[test]
    fn swapchain_recovery_handles_outdated_lost_occluded_and_permanent_failure() {
        let mut recovery = SwapchainRecovery::default();
        assert_eq!(
            recovery.decide(SurfaceAcquire::Occluded),
            RecoveryAction::SkipFrame
        );
        assert_eq!(
            recovery.decide(SurfaceAcquire::Timeout),
            RecoveryAction::SkipFrame
        );
        assert_eq!(
            recovery.decide(SurfaceAcquire::Outdated),
            RecoveryAction::ReconfigureAndRetry
        );
        assert_eq!(
            recovery.decide(SurfaceAcquire::Lost),
            RecoveryAction::ReconfigureAndRetry
        );
        assert_eq!(
            recovery.decide(SurfaceAcquire::Lost),
            RecoveryAction::FallbackToCpu
        );

        recovery.reset();
        assert_eq!(
            recovery.decide(SurfaceAcquire::Suboptimal),
            RecoveryAction::ReconfigureAndRetry
        );
        assert_eq!(
            recovery.decide(SurfaceAcquire::Success),
            RecoveryAction::Render
        );
        assert_eq!(
            recovery.decide(SurfaceAcquire::Outdated),
            RecoveryAction::ReconfigureAndRetry
        );
        assert_eq!(
            recovery.decide(SurfaceAcquire::Validation),
            RecoveryAction::FallbackToCpu
        );
    }
}
