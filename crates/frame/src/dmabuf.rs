//! Zero-copy DMA-BUF video frame handle (Linux VA-API → Vulkan/wgpu).
//!
//! Holds exported DMA-BUF planes (Y and interleaved UV) and a lease guard that keeps the
//! underlying decoder surface pinned until both the frame cache and GPU compositor drop it.

use std::fmt;
use std::sync::Arc;

#[cfg(unix)]
use std::os::unix::io::OwnedFd;

/// One exported plane of a biplanar DMA-BUF surface (Y or UV).
#[derive(Clone)]
pub struct DmabufPlane {
    #[cfg(unix)]
    pub fd: Arc<OwnedFd>,
    pub offset: u64,
    pub stride: u64,
    pub modifier: u64,
    pub width: u32,
    pub height: u32,
}

impl fmt::Debug for DmabufPlane {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DmabufPlane")
            .field("offset", &self.offset)
            .field("stride", &self.stride)
            .field("modifier", &format_args!("{:#x}", self.modifier))
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

/// Biplanar 4:2:0 video frame resident in GPU memory (NV12 8-bit or P010 10-bit).
pub struct DmabufFrame {
    /// Stable `(session_id, surface_index)` key so the GPU compositor can import each decoder
    /// surface once and reuse its Vulkan textures across frames without per-frame `vkAllocateMemory`.
    pub surface_key: (u64, usize),
    /// Significant bits per sample (8 for NV12, 10 for P010).
    pub bits: u32,
    /// `[Y, UV]` planes.
    pub planes: [DmabufPlane; 2],
    /// Opaque guard keeping the decoder's surface leased while this frame is alive.
    pub _lease: Arc<dyn Send + Sync>,
}

impl fmt::Debug for DmabufFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DmabufFrame").field("bits", &self.bits).field("planes", &self.planes).finish()
    }
}
