//! kiss3d builds its own wgpu instance with `Backends::all()` and never reads `WGPU_ADAPTER_NAME`
//! (Bevy does). `Context::init` is public, so we pick the adapter ourselves and inject it before
//! the surface is created. No kiss3d patch needed.

use kiss3d::context::Context;

/// Returns the name of the adapter in use (ours if `WGPU_ADAPTER_NAME` is set, else kiss3d's pick after init).
pub fn init_from_env() -> Option<String> {
    let want = std::env::var("WGPU_ADAPTER_NAME").ok()?.to_lowercase();
    pollster_block(async move {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance
            .enumerate_adapters(wgpu::Backends::all())
            .await
            .into_iter()
            .find(|a| a.get_info().name.to_lowercase().contains(&want))
            .unwrap_or_else(|| panic!("no wgpu adapter matches WGPU_ADAPTER_NAME={want}"));
        let name = adapter.get_info().name;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("s002 device"),
                required_limits: adapter.limits(),
                ..Default::default()
            })
            .await
            .expect("request_device");
        // Same format kiss3d picks for its own headless context.
        Context::init(instance, device, queue, adapter, wgpu::TextureFormat::Rgba8Unorm);
        Some(name)
    })
}

pub fn adapter_name() -> String {
    Context::get().adapter.get_info().name
}

fn pollster_block<F: std::future::Future>(f: F) -> F::Output {
    kiss3d::pollster::block_on(f)
}
