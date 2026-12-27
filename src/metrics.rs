use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PatchMetrics {
    pub view_nodes_built: usize,
    pub dom_nodes_created: usize,
    pub dom_nodes_reused: usize,
    pub dom_nodes_removed: usize,
    pub dom_nodes_mutated: usize,
    pub tracked_elements_built: usize,
    pub tracked_elements_created: usize,
    pub tracked_elements_reused: usize,
    pub tracked_elements_removed: usize,
    pub tracked_elements_mutated: usize,
}

impl PatchMetrics {
    pub fn accumulate(&mut self, other: &Self) {
        self.view_nodes_built += other.view_nodes_built;
        self.dom_nodes_created += other.dom_nodes_created;
        self.dom_nodes_reused += other.dom_nodes_reused;
        self.dom_nodes_removed += other.dom_nodes_removed;
        self.dom_nodes_mutated += other.dom_nodes_mutated;
        self.tracked_elements_built += other.tracked_elements_built;
        self.tracked_elements_created += other.tracked_elements_created;
        self.tracked_elements_reused += other.tracked_elements_reused;
        self.tracked_elements_removed += other.tracked_elements_removed;
        self.tracked_elements_mutated += other.tracked_elements_mutated;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderMetrics {
    pub passes: usize,
    pub style: Duration,
    pub style_full_cascades: usize,
    pub style_incremental: usize,
    pub style_cache_hits: usize,
    pub nodes_restyled: usize,
    pub motion: Duration,
    pub layout: Duration,
    pub layout_passes: usize,
    pub layout_reused: usize,
    pub visibility_passes: usize,
    pub paint: Duration,
    pub display_items: usize,
    pub lists: PatchMetrics,
}

impl RenderMetrics {
    pub fn accumulate(&mut self, other: &Self) {
        self.passes += other.passes;
        self.style += other.style;
        self.style_full_cascades += other.style_full_cascades;
        self.style_incremental += other.style_incremental;
        self.style_cache_hits += other.style_cache_hits;
        self.nodes_restyled += other.nodes_restyled;
        self.motion += other.motion;
        self.layout += other.layout;
        self.layout_passes += other.layout_passes;
        self.layout_reused += other.layout_reused;
        self.visibility_passes += other.visibility_passes;
        self.paint += other.paint;
        self.lists.accumulate(&other.lists);
        if other.passes > 0 {
            self.display_items = other.display_items;
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DispatchMetrics {
    pub total: Duration,
    pub handle: Duration,
    pub handle_render: RenderMetrics,
    pub update_messages: Duration,
    pub view_build: Duration,
    pub patch: Duration,
    pub post_focus_render: RenderMetrics,
    pub patch_counts: PatchMetrics,
    pub view_rebuilt: bool,
    pub messages_dispatched: usize,
}

impl DispatchMetrics {
    pub fn accumulate(&mut self, other: &Self) {
        self.total += other.total;
        self.handle += other.handle;
        self.handle_render.accumulate(&other.handle_render);
        self.update_messages += other.update_messages;
        self.view_build += other.view_build;
        self.patch += other.patch;
        self.post_focus_render.accumulate(&other.post_focus_render);
        self.patch_counts.accumulate(&other.patch_counts);
        self.view_rebuilt |= other.view_rebuilt;
        self.messages_dispatched += other.messages_dispatched;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawMetrics {
    pub total: Duration,
    pub render: RenderMetrics,
    pub damage: Duration,
    pub raster: Duration,
    pub damage_areas: usize,
    pub damage_pixels: usize,
}

impl DrawMetrics {
    pub fn accumulate(&mut self, other: &Self) {
        self.total += other.total;
        self.render.accumulate(&other.render);
        self.damage += other.damage;
        self.raster += other.raster;
        self.damage_areas += other.damage_areas;
        self.damage_pixels += other.damage_pixels;
    }
}
