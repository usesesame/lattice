#![forbid(unsafe_code)]

use crate::glyph::FontCoords;
use std::collections::HashMap;

pub const ATLAS_SIZE: u32 = 2048;
pub const MAX_ATLAS_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum AtlasKey {
    Glyph {
        font: u64,
        index: u32,
        glyph: u32,
        ppem: u32,
        coords: FontCoords,
        skew: u32,
        embolden: bool,
        step: u8,
    },
    TransformedGlyph {
        font: u64,
        index: u32,
        glyph: u32,
        ppem: u32,
        coords: FontCoords,
        skew: u32,
        embolden: bool,
        linear: [u32; 4],
        step: [u8; 2],
    },
    Svg {
        fingerprint: u64,
        shape_index: usize,
        stroke_key: Option<(u32, u8, u8)>,
        linear: [u32; 4],
        frac: [u8; 2],
    },
    Picture {
        fingerprint: u64,
        linear: [u32; 4],
        step: [u8; 2],
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AtlasEntry {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
}

#[derive(Clone, Copy, Debug)]
struct Shelf {
    y: u32,
    height: u32,
    cursor_x: u32,
}

struct PendingUpload {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    data: Vec<u8>,
}

pub(crate) struct MaskAtlas {
    size: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    entries: HashMap<AtlasKey, AtlasEntry>,
    shelves: Vec<Shelf>,
    next_y: u32,
    pending: Vec<PendingUpload>,
    evictions: u64,
}

impl Drop for MaskAtlas {
    fn drop(&mut self) {
        self.texture.destroy();
    }
}

impl MaskAtlas {
    pub(crate) fn new(device: &wgpu::Device, requested_size: u32) -> MaskAtlas {
        let max_dim = device.limits().max_texture_dimension_2d;
        let size = requested_size.clamp(64, ATLAS_SIZE.min(max_dim));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lattice-mask-atlas"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        MaskAtlas {
            size,
            texture,
            view,
            entries: HashMap::new(),
            shelves: Vec::new(),
            next_y: 0,
            pending: Vec::new(),
            evictions: 0,
        }
    }

    pub(crate) fn size(&self) -> u32 {
        self.size
    }

    pub(crate) fn vram_bytes(&self) -> usize {
        self.size as usize * self.size as usize
    }

    pub(crate) fn evictions(&self) -> u64 {
        self.evictions
    }

    pub(crate) fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    pub(crate) fn get(&self, key: &AtlasKey) -> Option<AtlasEntry> {
        self.entries.get(key).copied()
    }

    pub(crate) fn fits_max_entry(&self, width: u32, height: u32) -> bool {
        width > 0 && height > 0 && width < self.size && height < self.size
    }

    pub(crate) fn insert(
        &mut self,
        key: AtlasKey,
        width: u32,
        height: u32,
        left: i32,
        top: i32,
        coverage: &[u8],
    ) -> Option<AtlasEntry> {
        if !self.fits_max_entry(width, height) || coverage.len() < width as usize * height as usize
        {
            return None;
        }
        let (x, y) = self.allocate(width, height)?;
        let entry = AtlasEntry {
            x,
            y,
            width,
            height,
            left,
            top,
        };
        let len = width as usize * height as usize;
        self.pending.push(PendingUpload {
            x,
            y,
            width,
            height,
            data: coverage[..len].to_vec(),
        });
        self.entries.insert(key, entry);
        Some(entry)
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.shelves.clear();
        self.next_y = 0;
        self.pending.clear();
        self.evictions = self.evictions.saturating_add(1);
    }

    pub(crate) fn forget_moved(&mut self) {
        self.entries
            .retain(|key, _| !matches!(key, AtlasKey::TransformedGlyph { .. }));
    }

    pub(crate) fn reset_and_scrub(&mut self, device: &wgpu::Device) {
        self.entries.clear();
        self.shelves.clear();
        self.next_y = 0;
        self.pending.clear();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lattice-mask-atlas"),
            size: wgpu::Extent3d {
                width: self.size,
                height: self.size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let old = std::mem::replace(&mut self.texture, texture);
        old.destroy();
        self.view = view;
    }

    pub(crate) fn flush_uploads(&mut self, queue: &wgpu::Queue) {
        for upload in self.pending.drain(..) {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: upload.x,
                        y: upload.y,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &upload.data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(upload.width),
                    rows_per_image: Some(upload.height),
                },
                wgpu::Extent3d {
                    width: upload.width,
                    height: upload.height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    fn allocate(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        let pw = width.checked_add(1)?;
        let ph = height.checked_add(1)?;
        if pw > self.size || ph > self.size {
            return None;
        }
        let mut best: Option<(usize, u32)> = None;
        for (i, shelf) in self.shelves.iter().enumerate() {
            if shelf.height >= ph
                && shelf.height <= ph.saturating_mul(2)
                && shelf.cursor_x.saturating_add(pw) <= self.size
            {
                let waste = shelf.height - ph;
                if best.is_none_or(|(_, bw)| waste < bw) {
                    best = Some((i, waste));
                }
            }
        }
        if let Some((idx, _)) = best {
            let shelf = &mut self.shelves[idx];
            let pos = (shelf.cursor_x, shelf.y);
            shelf.cursor_x += pw;
            return Some(pos);
        }
        if self.next_y.saturating_add(ph) <= self.size {
            let y = self.next_y;
            self.next_y += ph;
            self.shelves.push(Shelf {
                y,
                height: ph,
                cursor_x: pw,
            });
            return Some((0, y));
        }
        for shelf in &mut self.shelves {
            if shelf.height >= ph && shelf.cursor_x.saturating_add(pw) <= self.size {
                let pos = (shelf.cursor_x, shelf.y);
                shelf.cursor_x += pw;
                return Some(pos);
            }
        }
        None
    }
}
