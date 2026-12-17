//! Zero-copy Linux DMA-BUF import into `wgpu` via `wgpu::hal::api::Vulkan`.
//!
//! Uses `wgpu_hal::vulkan::Device::texture_from_dmabuf_fd` (built into `wgpu` 30) to bind an
//! exported VA-API plane directly as a sampled texture with zero GPU → CPU → GPU copies.

#![allow(unsafe_code)]

#[cfg(target_os = "linux")]
pub(crate) fn import_plane(
    device: &wgpu::Device,
    plane: &filmcraft_frame::dmabuf::DmabufPlane,
    format: wgpu::TextureFormat,
) -> Option<(wgpu::Texture, wgpu::TextureView)> {
    let fd = plane.fd.try_clone().ok()?;
    let size = wgpu::Extent3d { width: plane.width, height: plane.height, depth_or_array_layers: 1 };
    let hal_desc = wgpu::hal::TextureDescriptor {
        label: Some("filmcraft-dmabuf-plane"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::wgt::TextureUses::RESOURCE,
        memory_flags: wgpu::hal::MemoryFlags::empty(),
        view_formats: Vec::new(),
    };
    let wgpu_desc = wgpu::TextureDescriptor {
        label: Some("filmcraft-dmabuf-plane"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    };
    // SAFETY: `device` is a live wgpu device; we check that it is backed by Vulkan via `as_hal`,
    // pass a valid cloned DMA-BUF `OwnedFd` with its VA-API-reported modifier/stride/offset, and
    // hand ownership of the created HAL texture directly to `wgpu::Device::create_texture_from_hal`.
    let tex = unsafe {
        let hal_dev = device.as_hal::<wgpu::hal::api::Vulkan>()?;
        let hal_tex = match hal_dev.texture_from_dmabuf_fd(fd, &hal_desc, plane.modifier, plane.stride, plane.offset) {
            Ok(t) => t,
            Err(e) => {
                static LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                if !LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    log::warn!("DMA-BUF import failed (modifier={:#x}, stride={}, offset={}): {e:?}", plane.modifier, plane.stride, plane.offset);
                }
                return None;
            }
        };
        device.create_texture_from_hal::<wgpu::hal::api::Vulkan>(hal_tex, &wgpu_desc, wgpu::wgt::TextureUses::RESOURCE)
    };
    let view = tex.create_view(&Default::default());
    Some((tex, view))
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn import_plane(
    _device: &wgpu::Device,
    _plane: &filmcraft_frame::dmabuf::DmabufPlane,
    _format: wgpu::TextureFormat,
) -> Option<(wgpu::Texture, wgpu::TextureView)> {
    None
}
