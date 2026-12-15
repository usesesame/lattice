#![forbid(unsafe_code)]

pub const MAX_LAYER_DEPTH: usize = 16;
pub const MAX_LAYER_VRAM_BYTES: u64 = 64 * 1024 * 1024;

pub(crate) struct LayerTexture {
    pub width: u32,
    pub height: u32,
    texture: wgpu::Texture,
    pub view: wgpu::TextureView,
}

impl LayerTexture {
    pub(crate) fn byte_size(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height) * 4
    }
}

impl Drop for LayerTexture {
    fn drop(&mut self) {
        self.texture.destroy();
    }
}

pub(crate) struct LayerPool {
    free: Vec<LayerTexture>,
    allocated_bytes: u64,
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
            free: Vec::new(),
            allocated_bytes: 0,
            cap_bytes: cap_bytes.min(MAX_LAYER_VRAM_BYTES),
        }
    }

    pub(crate) fn allocated_bytes(&self) -> u64 {
        self.allocated_bytes
    }

    pub(crate) fn cap_bytes(&self) -> u64 {
        self.cap_bytes
    }

    pub(crate) fn clear(&mut self) {
        for tex in self.free.drain(..) {
            self.allocated_bytes = self.allocated_bytes.saturating_sub(tex.byte_size());
        }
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
        if let Some(idx) = self
            .free
            .iter()
            .position(|t| t.width == width && t.height == height)
        {
            return Some(self.free.swap_remove(idx));
        }
        let best_fit = self
            .free
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                !exact
                    && t.width >= width
                    && t.height >= height
                    && t.byte_size() <= need_bytes.saturating_mul(2)
            })
            .min_by_key(|(_, t)| t.byte_size())
            .map(|(i, _)| i);
        if let Some(idx) = best_fit {
            return Some(self.free.swap_remove(idx));
        }
        while self.allocated_bytes.saturating_add(need_bytes) > self.cap_bytes {
            let old = self.free.pop()?;
            self.allocated_bytes = self.allocated_bytes.saturating_sub(old.byte_size());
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
        self.allocated_bytes = self.allocated_bytes.saturating_add(need_bytes);
        Some(LayerTexture {
            width,
            height,
            texture,
            view,
        })
    }

    pub(crate) fn release(&mut self, tex: LayerTexture) {
        self.free.push(tex);
    }
}
