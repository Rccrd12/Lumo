// The screen as Windows itself puts it together, for the device that watches
// the AI at work (computer_live.rs): Desktop Duplication hands over what is on
// screen with the parts that changed since the last time, so only those are
// read, and a still screen costs nothing. A screenshot reads all of it every
// time, on a large screen for longer than a picture may take to look live.
//
// Not for every screen (a turned one, HDR, a remote desktop) nor at every
// moment (while Windows asks for the administrator): there the screenshot stays.

use ::windows::core::{Interface, Result};
use ::windows::Win32::Foundation::{HMODULE, RECT};
use ::windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use ::windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG,
    D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use ::windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED, DXGI_SAMPLE_DESC,
};
use ::windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput, IDXGIOutput1, IDXGIOutput6, IDXGIOutputDuplication, IDXGIResource,
    DXGI_ERROR_NOT_FOUND, DXGI_ERROR_UNSUPPORTED, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, DXGI_OUTDUPL_MOVE_RECT,
};

use crate::computer_frames::Region;
use crate::screen_shrink::Shrink;

type Rect = (i32, i32, i32, i32);

/// More changed parts than this are read as one, with what is between them.
const PARTS: usize = 6;

/// One screen, followed.
pub struct Follower {
    rect: Rect,
    shrink: Shrink,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    /// Where the processor can read what the graphics card drew.
    staging: ID3D11Texture2D,
    /// The first picture counts whole.
    first: bool,
}

/// The screen `rect` among the outputs of the graphics cards.
fn output_of(rect: Rect) -> Result<(IDXGIAdapter1, IDXGIOutput)> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for adapter in (0..).map_while(|i| factory.EnumAdapters1(i).ok()) {
            for output in (0..).map_while(|i| adapter.EnumOutputs(i).ok()) {
                let desc = output.GetDesc()?;
                let at = desc.DesktopCoordinates;
                if (at.left, at.top, at.right, at.bottom) != rect {
                    continue;
                }
                let upright = [DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED].contains(&desc.Rotation);
                // HDR: its colours come out washed.
                let plain = output.cast::<IDXGIOutput6>().and_then(|o| o.GetDesc1()).map_or(true, |d| d.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020);
                return if upright && plain { Ok((adapter, output)) } else { Err(DXGI_ERROR_UNSUPPORTED.into()) };
            }
        }
        Err(DXGI_ERROR_NOT_FOUND.into())
    }
}

impl Follower {
    /// Follows the screen `rect`, for a picture of `w` × `h`.
    pub fn open(rect: Rect, w: u32, h: u32) -> Result<Self> {
        let (adapter, output) = output_of(rect)?;
        let (width, height) = ((rect.2 - rect.0) as u32, (rect.3 - rect.1) as u32);
        let nothing = || ::windows::core::Error::from(DXGI_ERROR_UNSUPPORTED);
        let shrink = Shrink::new((width, height), (w, h)).ok_or_else(nothing)?;
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(&adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
            let (device, context) = (device.ok_or_else(nothing)?, context.ok_or_else(nothing)?);
            let duplication = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
            let mode = duplication.GetDesc().ModeDesc;
            if (mode.Width, mode.Height) != (width, height) {
                return Err(nothing());
            }
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..Default::default()
            };
            let mut staging = None;
            device.CreateTexture2D(&desc, None, Some(&mut staging))?;
            Ok(Self { rect, shrink, context, duplication, staging: staging.ok_or_else(nothing)?, first: true })
        }
    }

    pub fn is_of(&self, rect: Rect) -> bool {
        self.rect == rect
    }

    /// Brings the picture `bgr` up to date with the screen: the part that
    /// changed, none when nothing did. After an error it is of no more use.
    pub fn look(&mut self, bgr: &mut [u8]) -> Result<Option<Region>> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        match unsafe { self.duplication.AcquireNextFrame(0, &mut info, &mut resource) } {
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            acquired => acquired?,
        }
        let copied = self.copy(&info, resource);
        unsafe { self.duplication.ReleaseFrame()? };
        let parts = copied?;
        if parts.is_empty() {
            return Ok(None);
        }
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let (width, height) = self.shrink.screen();
            let (width, height, pitch) = (width as usize, height as usize, mapped.RowPitch as usize);
            // SAFETY: a mapped texture has `height` rows, `pitch` bytes from each other, until Unmap.
            let screen = std::slice::from_raw_parts(mapped.pData as *const u8, pitch * (height - 1) + width * 4);
            let changed = parts.into_iter().filter_map(|part| self.shrink.draw(screen, pitch, part, bgr)).reduce(joined);
            self.context.Unmap(&self.staging, 0);
            Ok(changed)
        }
    }

    /// The changed parts of the frame go where the processor reads them; which they are, in the picture.
    fn copy(&mut self, info: &DXGI_OUTDUPL_FRAME_INFO, resource: Option<IDXGIResource>) -> Result<Vec<Region>> {
        // Without a present only the mouse moved.
        let (Some(resource), true) = (resource, info.LastPresentTime != 0) else { return Ok(Vec::new()) };
        let texture: ID3D11Texture2D = resource.cast()?;
        let (width, height) = self.shrink.screen();
        let parts = if std::mem::take(&mut self.first) || info.TotalMetadataBufferSize == 0 {
            vec![(0, 0, width, height)]
        } else {
            self.changes(info.TotalMetadataBufferSize as usize)?
        };
        let mut parts: Vec<Region> = parts.into_iter().filter_map(|part| self.shrink.touched(part)).collect();
        if parts.len() > PARTS {
            parts = parts.into_iter().reduce(joined).into_iter().collect();
        }
        for &part in &parts {
            let (left, top, right, bottom) = self.shrink.needs(part);
            let from = D3D11_BOX { left, top, front: 0, right, bottom, back: 1 };
            unsafe { self.context.CopySubresourceRegion(&self.staging, 0, left, top, 0, &texture, 0, Some(&from)) };
        }
        Ok(parts)
    }

    /// The parts of the screen that changed, or moved, up to this frame; `size` is what Windows needs to say them, in bytes.
    fn changes(&self, size: usize) -> Result<Vec<Region>> {
        const MOVE: usize = std::mem::size_of::<DXGI_OUTDUPL_MOVE_RECT>();
        const DIRTY: usize = std::mem::size_of::<RECT>();
        let mut used = 0u32;
        let mut moves = vec![DXGI_OUTDUPL_MOVE_RECT::default(); size / MOVE + 1];
        unsafe { self.duplication.GetFrameMoveRects((moves.len() * MOVE) as u32, moves.as_mut_ptr(), &mut used)? };
        moves.truncate(used as usize / MOVE);
        let mut dirty = vec![RECT::default(); size / DIRTY + 1];
        unsafe { self.duplication.GetFrameDirtyRects((dirty.len() * DIRTY) as u32, dirty.as_mut_ptr(), &mut used)? };
        dirty.truncate(used as usize / DIRTY);
        let at = |v: i32| v.max(0) as u32;
        Ok(moves.iter().map(|m| m.DestinationRect).chain(dirty).map(|r| (at(r.left), at(r.top), at(r.right), at(r.bottom))).collect())
    }
}

/// The smallest region that holds both.
pub fn joined(a: Region, b: Region) -> Region {
    (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
}
