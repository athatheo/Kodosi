use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use screen::link::{Capture as Wanted, WindowId};
use stream::Region;
use stream_encode::{Crop, Picture};
use tokio::sync::{mpsc, watch};
use windows::{
    Win32::{
        Foundation::{E_ACCESSDENIED, RECT},
        Graphics::{
            Direct3D11::{
                D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
                D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, ID3D11Device,
                ID3D11Texture2D,
            },
            Dxgi::{
                Common::{
                    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_ROTATE90,
                    DXGI_MODE_ROTATION_ROTATE180, DXGI_MODE_ROTATION_ROTATE270, DXGI_SAMPLE_DESC,
                },
                DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET,
                DXGI_ERROR_SESSION_DISCONNECTED, DXGI_OUTDUPL_FRAME_INFO, DXGI_OUTDUPL_MOVE_RECT,
                IDXGIResource,
            },
        },
    },
    core::Interface as _,
};

use super::{
    duplicated::{Duplicated, turn},
    input::Hands,
    pointer::Pointing,
    power::{Awake, session_away},
    sources,
};
use crate::{
    common::{Cursor, Frames},
    desktop::Event,
    taking::{self, Rows, Scaler, Taker},
};

const FRAME_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 60);
const WAIT: u32 = 100;
const AGAIN: Duration = Duration::from_millis(250);
const LOST_LIMIT: Duration = Duration::from_secs(5);

pub(super) struct Capture {
    pub(super) taker: Taker<Wanted>,
    pub(super) hands: Hands,
    pub(super) window: Option<WindowId>,
    _awake: Option<Awake>,
}

impl Capture {
    /// Takes the screen of this device, or a window with its scale.
    pub(super) async fn start(
        device: String,
        window: Option<(WindowId, f64)>,
        wanted: Wanted,
        frames: Arc<Frames>,
        cursor: Cursor,
        events: mpsc::UnboundedSender<Event>,
    ) -> Result<Self, String> {
        let output = Arc::clone(&frames);
        let open = move |wants| {
            let duplicated = Duplicated::device(&device, window.is_none())?;
            Ok(Taking::new(duplicated, wants, output, cursor, events))
        };
        let take = move |taking: Taking| taking.run(window).map_err(|error| error.message());
        Ok(Self {
            taker: Taker::start(wanted, frames, open, take).await?,
            hands: Hands::default(),
            window: window.map(|(window, _)| window),
            _awake: Awake::request(),
        })
    }

    pub(super) async fn stop(mut self) {
        self.hands.let_go();
        self.taker.stop().await;
    }
}

struct Taking {
    duplicated: Duplicated,
    wants: watch::Receiver<Wanted>,
    frames: Arc<Frames>,
    events: mpsc::UnboundedSender<Event>,
    pointing: Pointing,
    desktop: Option<ID3D11Texture2D>,
    staging: Option<(ID3D11Texture2D, u32, u32)>,
    scaler: Scaler,
    turned: Vec<u8>,
    moved: Vec<DXGI_OUTDUPL_MOVE_RECT>,
    dirty: Vec<RECT>,
    changed: f64,
    waiting: bool,
    encoded_at: Option<Instant>,
}

impl Taking {
    fn new(
        duplicated: Duplicated,
        wants: watch::Receiver<Wanted>,
        frames: Arc<Frames>,
        cursor: Cursor,
        events: mpsc::UnboundedSender<Event>,
    ) -> Self {
        Self {
            duplicated,
            wants,
            pointing: Pointing::new(cursor),
            frames,
            events,
            desktop: None,
            staging: None,
            scaler: Scaler::default(),
            turned: Vec::new(),
            moved: Vec::new(),
            dirty: Vec::new(),
            changed: 1.0,
            waiting: true,
            encoded_at: None,
        }
    }

    fn run(mut self, window: Option<(WindowId, f64)>) -> windows::core::Result<()> {
        match window {
            Some((window, scale)) => self.window(window, scale),
            None => self.display(),
        }
    }

    /// Waits while the session is locked. The helper looks at it, and stops a capture that
    /// nobody may see.
    fn wait_for_session(&mut self) {
        drop(self.events.send(Event::Changed));
        while !self.frames.stopped() && session_away().is_some() {
            std::thread::park_timeout(AGAIN);
        }
        self.changed = 1.0;
        self.waiting = true;
    }

    fn window(&mut self, target: WindowId, scale: f64) -> windows::core::Result<()> {
        use windows::{
            Foundation::TypedEventHandler,
            Graphics::{
                Capture::{
                    Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
                },
                DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
            },
            Win32::{
                Foundation::E_FAIL,
                Graphics::Dxgi::IDXGIDevice,
                System::WinRT::{
                    Direct3D11::{
                        CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
                    },
                    Graphics::Capture::IGraphicsCaptureItemInterop,
                    RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
                },
            },
        };
        // SAFETY: this is a dedicated capture thread. All WinRT objects are released before the apartment.
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        // SAFETY: balance this thread's successful RoInitialize exactly once.
        let _apartment = std::mem::DropGuard::new((), |()| unsafe { RoUninitialize() });
        if !GraphicsCaptureSession::IsSupported()? {
            return Err(E_FAIL.into());
        }
        let handle = sources::handle(target).ok_or(E_FAIL)?;
        let factory = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        // SAFETY: a checked, process-owned HWND is the only source, even when it is covered.
        let item: GraphicsCaptureItem = unsafe { factory.CreateForWindow(handle)? };
        let dxgi: IDXGIDevice = self.duplicated.device.cast()?;
        // SAFETY: dxgi is the live D3D11 device held by the capture.
        let device: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        let format = DirectXPixelFormat::B8G8R8A8UIntNormalized;
        let mut size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, format, 2, size)?;
        let _close_pool = std::mem::DropGuard::new((), |()| drop(pool.Close()));
        let session = pool.CreateCaptureSession(&item)?;
        let _close_session = std::mem::DropGuard::new((), |()| drop(session.Close()));
        // Window capture has no separate DXGI cursor stream.
        session.SetIsCursorCaptureEnabled(true)?;
        let thread = std::thread::current();
        let wake = pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            thread.unpark();
            Ok(())
        }))?;
        let _remove_wake =
            std::mem::DropGuard::new(wake, |token| drop(pool.RemoveFrameArrived(token)));
        let closed = Arc::new(AtomicBool::new(false));
        let gone = Arc::clone(&closed);
        let thread = std::thread::current();
        let end = item.Closed(&TypedEventHandler::new(move |_, _| {
            gone.store(true, Ordering::Release);
            thread.unpark();
            Ok(())
        }))?;
        let _remove_end = std::mem::DropGuard::new(end, |token| drop(item.RemoveClosed(token)));
        if session_away().is_some() {
            self.wait_for_session();
        }
        session.StartCapture()?;
        self.duplicated.scale = scale;
        while !self.frames.stopped() {
            if closed.load(Ordering::Acquire) || sources::handle(target) != Some(handle) {
                return Err(E_FAIL.into());
            }
            if session_away().is_some() {
                self.wait_for_session();
                continue;
            }
            if let Ok(frame) = pool.TryGetNextFrame() {
                let release = std::mem::DropGuard::new((), |()| drop(frame.Close()));
                let current = frame.ContentSize()?;
                if current.Width <= 0 || current.Height <= 0 {
                    return Err(E_FAIL.into());
                }
                if current != size {
                    drop(release);
                    size = current;
                    pool.Recreate(&device, format, 2, size)?;
                    self.desktop = None;
                    continue;
                }
                let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
                // SAFETY: WGC returns an ID3D11Texture2D retained by this frame.
                let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
                self.duplicated.width = current.Width as u32;
                self.duplicated.height = current.Height as u32;
                if !self.copy(&texture) {
                    return Err(E_FAIL.into());
                }
                drop(release);
                self.waiting = true;
                self.changed = 1.0;
            }
            if taking::news(&mut self.wants).is_some() {
                self.waiting = true;
            }
            if self.waiting && self.desktop.is_some() && self.wait() == 0 {
                self.encode();
            }
            std::thread::park_timeout(Duration::from_millis(u64::from(self.wait().max(1))));
        }
        Ok(())
    }

    fn display(&mut self) -> windows::core::Result<()> {
        let mut lost_at = None;
        while !self.frames.stopped() {
            if session_away().is_some() {
                self.wait_for_session();
                continue;
            }
            if taking::news(&mut self.wants).is_some() {
                self.changed = 1.0;
                self.waiting = true;
            }
            match self.duplicated.next(self.wait()) {
                Ok(Some((info, resource))) => {
                    lost_at = None;
                    if self.frames.showing() {
                        self.took(&info, resource);
                    }
                    self.duplicated.release();
                }
                Ok(None) => {}
                Err(error) => {
                    self.recover(error, &mut lost_at)?;
                    continue;
                }
            }
            if self.waiting && self.wait() == 0 {
                self.encode();
            }
        }
        Ok(())
    }

    fn wait(&self) -> u32 {
        if !self.waiting || self.desktop.is_none() {
            return WAIT;
        }
        self.encoded_at.map_or(0, |at| {
            let left = FRAME_INTERVAL.saturating_sub(at.elapsed());
            u32::try_from(left.as_millis()).unwrap_or(WAIT).min(WAIT)
        })
    }

    fn took(&mut self, info: &DXGI_OUTDUPL_FRAME_INFO, resource: IDXGIResource) {
        if info.LastPresentTime != 0 {
            let copied = resource
                .cast::<ID3D11Texture2D>()
                .is_ok_and(|picture| self.copy(&picture));
            if copied {
                let changed = self.dirty(info);
                self.changed = (self.changed + changed).min(1.0);
                self.waiting = true;
            }
        }
        drop(resource);
        if info.LastMouseUpdateTime != 0
            && let Some(duplication) = &self.duplicated.duplication
        {
            self.pointing
                .update(duplication, info, self.duplicated.scale);
        }
    }

    fn copy(&mut self, picture: &ID3D11Texture2D) -> bool {
        let mut described = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: `described` is valid to write.
        unsafe { picture.GetDesc(&raw mut described) };
        let fits = self.desktop.as_ref().is_some_and(|desktop| {
            let mut kept = D3D11_TEXTURE2D_DESC::default();
            // SAFETY: `kept` is valid to write.
            unsafe { desktop.GetDesc(&raw mut kept) };
            (kept.Width, kept.Height, kept.Format)
                == (described.Width, described.Height, described.Format)
        });
        if !fits {
            self.desktop = texture(
                &self.duplicated.device,
                D3D11_TEXTURE2D_DESC {
                    Width: described.Width,
                    Height: described.Height,
                    Format: described.Format,
                    Usage: D3D11_USAGE_DEFAULT,
                    ..plain()
                },
            );
            self.changed = 1.0;
        }
        let Some(desktop) = &self.desktop else {
            return false;
        };
        // SAFETY: both textures have the same size and format.
        unsafe { self.duplicated.context.CopyResource(desktop, picture) };
        true
    }

    fn dirty(&mut self, info: &DXGI_OUTDUPL_FRAME_INFO) -> f64 {
        let Some(duplication) = &self.duplicated.duplication else {
            return 1.0;
        };
        let size = info.TotalMetadataBufferSize;
        if size == 0 {
            return 1.0;
        }
        let bytes = usize::try_from(size).unwrap_or_default();
        self.moved.resize(
            bytes / size_of::<DXGI_OUTDUPL_MOVE_RECT>() + 1,
            DXGI_OUTDUPL_MOVE_RECT::default(),
        );
        self.dirty
            .resize(bytes / size_of::<RECT>() + 1, RECT::default());
        let (mut moved, mut dirty) = (0, 0);
        // SAFETY: each buffer holds at least `size` bytes, and the counts are valid to write.
        let read = unsafe {
            duplication
                .GetFrameMoveRects(size, self.moved.as_mut_ptr(), &raw mut moved)
                .and_then(|()| {
                    duplication.GetFrameDirtyRects(size, self.dirty.as_mut_ptr(), &raw mut dirty)
                })
        };
        if read.is_err() {
            return 1.0;
        }
        let moved =
            usize::try_from(moved).unwrap_or_default() / size_of::<DXGI_OUTDUPL_MOVE_RECT>();
        let dirty = usize::try_from(dirty).unwrap_or_default() / size_of::<RECT>();
        let shown = self.duplicated.bounds(self.crop().0);
        let area =
            |rect: RECT| f64::from(rect.right - rect.left) * f64::from(rect.bottom - rect.top);
        let changed: f64 = self.moved[..moved.min(self.moved.len())]
            .iter()
            .map(|moved| moved.DestinationRect)
            .chain(self.dirty[..dirty.min(self.dirty.len())].iter().copied())
            .filter_map(|taken| intersection(self.duplicated.turned(taken), shown))
            .map(area)
            .sum();
        (changed / area(shown).max(1.0)).min(1.0)
    }

    fn encode(&mut self) {
        self.encoded_at = Some(Instant::now());
        let wanted = *self.wants.borrow();
        let (crop, region) = self.crop();
        let held = self.duplicated.bounds(crop);
        let taken = self.duplicated.unturned(held);
        let (Ok(across), Ok(down)) = (
            u32::try_from(taken.right - taken.left),
            u32::try_from(taken.bottom - taken.top),
        ) else {
            return;
        };
        let (Some(desktop), Some(staging)) = (self.desktop.clone(), self.staging(across, down))
        else {
            return;
        };
        let context = &self.duplicated.context;
        let copied = D3D11_BOX {
            left: unsigned(taken.left),
            top: unsigned(taken.top),
            front: 0,
            right: unsigned(taken.right),
            bottom: unsigned(taken.bottom),
            back: 1,
        };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the box lies within the desktop's picture and fits the staging texture.
        let read = unsafe {
            context.CopySubresourceRegion(
                &staging,
                0,
                0,
                0,
                0,
                &desktop,
                0,
                Some(&raw const copied),
            );
            context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))
        };
        if read.is_err() {
            return;
        }
        let pitch = usize::try_from(mapped.RowPitch).unwrap_or_default();
        let rows = usize::try_from(down).unwrap_or_default();
        // SAFETY: the mapped texture holds `rows` rows of `pitch` bytes until it is unmapped.
        let pixels = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), pitch * rows) };
        let shows = Rows {
            pixels,
            row: mapped.RowPitch / 4,
            width: across,
            height: down,
        };
        let shows = if matches!(
            self.duplicated.rotation,
            DXGI_MODE_ROTATION_ROTATE90
                | DXGI_MODE_ROTATION_ROTATE180
                | DXGI_MODE_ROTATION_ROTATE270
        ) {
            turn(&shows, self.duplicated.rotation, &mut self.turned)
        } else {
            shows
        };
        let inside = Crop {
            left: crop.left - f64::from(held.left),
            top: crop.top - f64::from(held.top),
            ..crop
        };
        let picture = self
            .scaler
            .fit(shows, inside, (wanted.width, wanted.height));
        if let Some(bgra) = picture {
            self.frames.encode(
                Picture::Pixels {
                    bgra,
                    width: usize::try_from(wanted.width).unwrap_or_default(),
                    height: usize::try_from(wanted.height).unwrap_or_default(),
                },
                region,
                std::mem::take(&mut self.changed),
            );
            self.waiting = false;
        }
        // SAFETY: the texture was mapped above and nothing reads it any longer.
        unsafe { context.Unmap(&staging, 0) };
    }

    fn crop(&self) -> (Crop, Option<Region>) {
        let pixels = (
            f64::from(self.duplicated.width).max(1.0),
            f64::from(self.duplicated.height).max(1.0),
        );
        let scale = self.duplicated.scale;
        let points = (pixels.0 / scale, pixels.1 / scale);
        taking::crop(self.wants.borrow().region, points, pixels)
    }

    fn staging(&mut self, width: u32, height: u32) -> Option<ID3D11Texture2D> {
        if let Some((staging, across, down)) = &self.staging
            && (*across, *down) == (width, height)
        {
            return Some(staging.clone());
        }
        let staging = texture(
            &self.duplicated.device,
            D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: u32::try_from(D3D11_CPU_ACCESS_READ.0).unwrap_or_default(),
                ..plain()
            },
        )?;
        self.staging = Some((staging.clone(), width, height));
        Some(staging)
    }

    /// Takes the screen anew after its mode changed, or fails with what went wrong.
    fn recover(
        &mut self,
        error: windows::core::Error,
        lost_at: &mut Option<Instant>,
    ) -> windows::core::Result<()> {
        if ![
            DXGI_ERROR_ACCESS_LOST,
            DXGI_ERROR_DEVICE_REMOVED,
            DXGI_ERROR_DEVICE_RESET,
        ]
        .contains(&error.code())
        {
            return Err(error);
        }
        let since = *lost_at.get_or_insert_with(Instant::now);
        let mut told = false;
        while !self.frames.stopped() {
            match self.duplicate_again() {
                Ok(()) => {
                    self.desktop = None;
                    self.changed = 1.0;
                    self.waiting = true;
                    break;
                }
                Err(error) if denied(&error) => {
                    if !std::mem::replace(&mut told, true) {
                        drop(self.events.send(Event::Changed));
                    }
                }
                Err(error) if since.elapsed() >= LOST_LIMIT => return Err(error),
                Err(_) => {}
            }
            std::thread::park_timeout(AGAIN);
        }
        Ok(())
    }

    fn duplicate_again(&mut self) -> windows::core::Result<()> {
        let error = match self.duplicated.duplicate() {
            Ok(()) => return Ok(()),
            Err(error) if denied(&error) => return Err(error),
            Err(error) => error,
        };
        let fresh = Duplicated::new(&self.duplicated.name).map_err(|_| error)?;
        self.duplicated = fresh;
        self.staging = None;
        Ok(())
    }
}

fn denied(error: &windows::core::Error) -> bool {
    error.code() == E_ACCESSDENIED || error.code() == DXGI_ERROR_SESSION_DISCONNECTED
}

fn intersection(one: RECT, other: RECT) -> Option<RECT> {
    let both = RECT {
        left: one.left.max(other.left),
        top: one.top.max(other.top),
        right: one.right.min(other.right),
        bottom: one.bottom.min(other.bottom),
    };
    (both.left < both.right && both.top < both.bottom).then_some(both)
}

fn texture(device: &ID3D11Device, described: D3D11_TEXTURE2D_DESC) -> Option<ID3D11Texture2D> {
    let mut texture = None;
    // SAFETY: the description is complete and `texture` is valid to write.
    unsafe { device.CreateTexture2D(&raw const described, None, Some(&raw mut texture)) }.ok()?;
    texture
}

fn plain() -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        MipLevels: 1,
        ArraySize: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..D3D11_TEXTURE2D_DESC::default()
    }
}

fn unsigned(pixel: i32) -> u32 {
    u32::try_from(pixel).unwrap_or_default()
}
