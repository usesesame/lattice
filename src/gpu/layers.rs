#![forbid(unsafe_code)]

use std::collections::VecDeque;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

pub const MAX_LAYER_DEPTH: usize = 16;
pub const MAX_LAYER_VRAM_BYTES: u64 = 64 * 1024 * 1024;

pub(crate) struct LayerTexture {
    pub width: u32,
    pub height: u32,
    texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    in_use: Option<Arc<AtomicU64>>,
}

impl LayerTexture {
    pub(crate) fn byte_size(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height) * 4
    }
}

impl Drop for LayerTexture {
    fn drop(&mut self) {
        if let Some(in_use) = self.in_use.take() {
            in_use.fetch_sub(self.byte_size(), Ordering::AcqRel);
        }
        self.texture.destroy();
    }
}

pub(crate) struct LayerPool {
    free: VecDeque<LayerTexture>,
    free_bytes: u64,
    in_use_bytes: Arc<AtomicU64>,
    cap_bytes: u64,
}

impl Drop for LayerPool {
    fn drop(&mut self) {
        self.clear();
    }
}

impl LayerPool {
    pub(crate) fn new(cap_bytes: u64) -> LayerPool {
        LayerPool {
            free: VecDeque::new(),
            free_bytes: 0,
            in_use_bytes: Arc::new(AtomicU64::new(0)),
            cap_bytes: cap_bytes.min(MAX_LAYER_VRAM_BYTES),
        }
    }

    pub(crate) fn allocated_bytes(&self) -> u64 {
        self.in_use_bytes
            .load(Ordering::Acquire)
            .saturating_add(self.free_bytes)
    }

    pub(crate) fn cap_bytes(&self) -> u64 {
        self.cap_bytes
    }

    pub(crate) fn clear(&mut self) {
        self.free.clear();
        self.free_bytes = 0;
    }

    fn fitting(&self, width: u32, height: u32, need_bytes: u64, exact: bool) -> Option<usize> {
        self.free
            .iter()
            .position(|t| t.width == width && t.height == height)
            .or_else(|| {
                self.free
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| {
                        !exact
                            && t.width >= width
                            && t.height >= height
                            && t.byte_size() <= need_bytes.saturating_mul(2)
                    })
                    .min_by_key(|(_, t)| t.byte_size())
                    .map(|(i, _)| i)
            })
    }

    pub(crate) fn evicts_for(&self, width: u32, height: u32) -> bool {
        let need_bytes = u64::from(width) * u64::from(height) * 4;
        !self.free.is_empty()
            && self.allocated_bytes().saturating_add(need_bytes) > self.cap_bytes
            && self.fitting(width, height, need_bytes, false).is_none()
    }

    pub(crate) fn acquire(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        exact: bool,
    ) -> Option<LayerTexture> {
        let max_dim = device.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width > max_dim || height > max_dim {
            return None;
        }
        let need_bytes = u64::from(width)
            .checked_mul(u64::from(height))?
            .checked_mul(4)?;
        if need_bytes > self.cap_bytes {
            return None;
        }
        if let Some(idx) = self.fitting(width, height, need_bytes, exact) {
            let mut tex = self.free.remove(idx)?;
            let bytes = tex.byte_size();
            self.free_bytes = self.free_bytes.saturating_sub(bytes);
            self.in_use_bytes.fetch_add(bytes, Ordering::AcqRel);
            tex.in_use = Some(Arc::clone(&self.in_use_bytes));
            return Some(tex);
        }
        let in_use = self.in_use_bytes.load(Ordering::Acquire);
        if in_use.checked_add(need_bytes)? > self.cap_bytes {
            return None;
        }
        while self.allocated_bytes().saturating_add(need_bytes) > self.cap_bytes {
            let old = self.free.pop_front()?;
            self.free_bytes = self.free_bytes.saturating_sub(old.byte_size());
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lattice-layer-target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.in_use_bytes.fetch_add(need_bytes, Ordering::AcqRel);
        Some(LayerTexture {
            width,
            height,
            texture,
            view,
            in_use: Some(Arc::clone(&self.in_use_bytes)),
        })
    }

    pub(crate) fn release(&mut self, mut tex: LayerTexture) {
        let bytes = tex.byte_size();
        if tex.in_use.take().is_some() {
            self.in_use_bytes.fetch_sub(bytes, Ordering::AcqRel);
        }
        if self.allocated_bytes().saturating_add(bytes) <= self.cap_bytes {
            self.free_bytes = self.free_bytes.saturating_add(bytes);
            self.free.push_back(tex);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::{GpuFormat, GpuRenderer};

    #[test]
    fn layer_pool_preserves_free_textures_on_impossible_acquire_and_evicts_lru() {
        let renderer = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU");
        let device = renderer.device();
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let mut pool = LayerPool::new(1024);

        let t1 = pool.acquire(device, format, 8, 8, true).unwrap();
        let t2 = pool.acquire(device, format, 16, 4, true).unwrap();
        let t3 = pool.acquire(device, format, 4, 16, true).unwrap();
        assert_eq!(pool.allocated_bytes(), 768);

        pool.release(t1);
        pool.release(t2);
        assert_eq!(pool.allocated_bytes(), 768);
        assert_eq!(pool.free.len(), 2);

        assert!(pool.acquire(device, format, 16, 16, true).is_none());
        assert_eq!(pool.free.len(), 2);
        assert_eq!(pool.allocated_bytes(), 768);

        let t4 = pool.acquire(device, format, 12, 8, true).unwrap();
        assert_eq!(pool.free.len(), 1);
        assert_eq!((pool.free[0].width, pool.free[0].height), (16, 4));
        assert_eq!(pool.allocated_bytes(), 256 + 384 + 256);

        pool.clear();
        assert_eq!(pool.free.len(), 0);
        assert_eq!(pool.allocated_bytes(), 256 + 384);

        pool.release(t3);
        pool.release(t4);
        pool.clear();
        assert_eq!(pool.allocated_bytes(), 0);
    }

    #[test]
    fn dropped_layer_texture_reclaims_in_use_bytes() {
        let renderer = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU");
        let device = renderer.device();
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let mut pool = LayerPool::new(512);

        let leaked = pool.acquire(device, format, 8, 8, true).unwrap();
        assert_eq!(pool.allocated_bytes(), 256);
        drop(leaked);
        assert_eq!(pool.allocated_bytes(), 0);

        let full = pool.acquire(device, format, 16, 8, true).unwrap();
        assert_eq!(pool.allocated_bytes(), 512);
        drop(full);
        assert_eq!(pool.allocated_bytes(), 0);
    }
}
