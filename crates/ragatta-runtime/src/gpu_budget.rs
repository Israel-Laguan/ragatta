//! T-011: GPU memory from `VK_EXT_memory_budget`, read through wgpu's Vulkan hal.
//! `usage` is this process's estimate and `budget` is what the driver says it may use, so used/total is the right ratio for the
//! governor. On an iGPU the device-local heap is shared system RAM. Adapters or devices without the extension give `None` (the governor then keeps its RAM-only view); llvmpipe does expose it, as a figure derived from system RAM.

use ash::vk;
use bevy::render::renderer::RenderDevice;

/// Sums (usage, budget) in bytes over the device-local heaps; `heaps` is `(device_local, usage, budget)`.
pub(crate) fn device_local_totals(heaps: &[(bool, u64, u64)]) -> Option<(u64, u64)> {
    let (used, total) = heaps.iter().filter(|h| h.0).fold((0, 0), |(u, t), h| (u + h.1, t + h.2));
    (total > 0).then_some((used, total))
}

/// (used, total) bytes, or `None` if the device is not Vulkan or does not enable the extension.
pub(crate) fn read(device: &RenderDevice) -> Option<(u64, u64)> {
    // SAFETY: read-only queries on a live device; nothing from the hal handle escapes this function.
    let hal = unsafe { device.wgpu_device().as_hal::<wgpu::hal::api::Vulkan>() }?;
    if !hal.enabled_device_extensions().contains(&ash::ext::memory_budget::NAME) {
        return None;
    }
    let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
    let mut props = vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget);
    unsafe { hal.shared_instance().raw_instance().get_physical_device_memory_properties2(hal.raw_physical_device(), &mut props) };
    let mem = props.memory_properties;
    let heaps: Vec<_> = (0..mem.memory_heap_count as usize)
        .map(|i| (mem.memory_heaps[i].flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL), budget.heap_usage[i], budget.heap_budget[i]))
        .collect();
    device_local_totals(&heaps)
}

#[cfg(test)]
mod tests {
    use super::device_local_totals;

    #[test]
    fn only_device_local_heaps_count_and_an_empty_budget_is_none() {
        assert_eq!(device_local_totals(&[(true, 10, 100), (false, 5, 50), (true, 1, 20)]), Some((11, 120)));
        assert_eq!(device_local_totals(&[(false, 5, 50)]), None);
        assert_eq!(device_local_totals(&[(true, 0, 0)]), None);
        assert_eq!(device_local_totals(&[]), None);
    }
}
