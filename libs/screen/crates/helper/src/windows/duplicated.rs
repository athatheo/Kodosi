use stream_encode::Crop;
use windows::{
    Win32::{
        Foundation::{HMODULE, RECT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::{
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
                ID3D11Device, ID3D11DeviceContext,
            },
            Dxgi::{
                Common::{
                    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION, DXGI_MODE_ROTATION_ROTATE90,
                    DXGI_MODE_ROTATION_ROTATE180, DXGI_MODE_ROTATION_ROTATE270,
                },
                DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
                IDXGIOutput5, IDXGIOutputDuplication, IDXGIResource,
            },
        },
    },
    core::Interface as _,
};

use super::sources;
use crate::taking::Rows;

/// A display that Windows copies for us, and the graphics device for it.
pub(super) struct Duplicated {
    pub(super) name: String,
    pub(super) device: ID3D11Device,
    pub(super) context: ID3D11DeviceContext,
    output: IDXGIOutput5,
    pub(super) duplication: Option<IDXGIOutputDuplication>,
    pub(super) rotation: DXGI_MODE_ROTATION,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) scale: f64,
}

impl Duplicated {
    pub(super) fn new(name: &str) -> Result<Self, String> {
        Self::device(name, true)
    }

    pub(super) fn device(name: &str, display: bool) -> Result<Self, String> {
        let (adapter, output) = sources::outputs()
            .into_iter()
            .find(|(_, output)| {
                sources::describe(output)
                    .is_some_and(|described| sources::device(&described) == name)
            })
            .ok_or("the display is gone")?;
        let (mut device, mut context) = (None, None);
        // SAFETY: both pointers are valid to write.
        unsafe {
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&raw mut device),
                None,
                Some(&raw mut context),
            )
        }
        .map_err(|error| error.message())?;
        let (Some(device), Some(context)) = (device, context) else {
            return Err("Windows made no graphics device".to_owned());
        };
        let mut duplicated = Self {
            name: name.to_owned(),
            device,
            context,
            output: output.cast().map_err(|error| error.message())?,
            duplication: None,
            rotation: DXGI_MODE_ROTATION::default(),
            width: 0,
            height: 0,
            scale: 1.0,
        };
        if display {
            duplicated.duplicate().map_err(|error| error.message())?;
        }
        Ok(duplicated)
    }

    pub(super) fn duplicate(&mut self) -> windows::core::Result<()> {
        self.duplication = None;
        // SAFETY: `self.device` outlives the duplication. The previous one was released above.
        let duplication = unsafe {
            self.output
                .DuplicateOutput1(&self.device, 0, &[DXGI_FORMAT_B8G8R8A8_UNORM])
        }?;
        // SAFETY: both `GetDesc` calls only read the duplication and the output.
        let (described, output) = unsafe { (duplication.GetDesc(), self.output.GetDesc()?) };
        let place = output.DesktopCoordinates;
        self.rotation = described.Rotation;
        self.width = u32::try_from(place.right - place.left).unwrap_or_default();
        self.height = u32::try_from(place.bottom - place.top).unwrap_or_default();
        self.scale = sources::scale(output.Monitor);
        self.duplication = Some(duplication);
        Ok(())
    }

    pub(super) fn next(
        &self,
        wait: u32,
    ) -> windows::core::Result<Option<(DXGI_OUTDUPL_FRAME_INFO, IDXGIResource)>> {
        let Some(duplication) = &self.duplication else {
            return Err(DXGI_ERROR_ACCESS_LOST.into());
        };
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        // SAFETY: both pointers are valid to write.
        match unsafe { duplication.AcquireNextFrame(wait, &raw mut info, &raw mut resource) } {
            Ok(()) => {
                if resource.is_none() {
                    self.release();
                }
                Ok(resource.map(|resource| (info, resource)))
            }
            Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) fn release(&self) {
        if let Some(duplication) = &self.duplication {
            // SAFETY: a frame is acquired, and nothing reads it once it is released.
            drop(unsafe { duplication.ReleaseFrame() });
        }
    }

    pub(super) fn unturned(&self, shown: RECT) -> RECT {
        let (width, height) = (signed(self.width), signed(self.height));
        match self.rotation {
            DXGI_MODE_ROTATION_ROTATE90 => RECT {
                left: shown.top,
                top: width - shown.right,
                right: shown.bottom,
                bottom: width - shown.left,
            },
            DXGI_MODE_ROTATION_ROTATE180 => RECT {
                left: width - shown.right,
                top: height - shown.bottom,
                right: width - shown.left,
                bottom: height - shown.top,
            },
            DXGI_MODE_ROTATION_ROTATE270 => RECT {
                left: height - shown.bottom,
                top: shown.left,
                right: height - shown.top,
                bottom: shown.right,
            },
            _ => shown,
        }
    }

    /// The whole pixels that hold this part.
    pub(super) fn bounds(&self, crop: Crop) -> RECT {
        let left = crop.left.floor() as i32;
        let top = crop.top.floor() as i32;
        let right = ((crop.left + crop.width).ceil() as i32).min(signed(self.width));
        let bottom = ((crop.top + crop.height).ceil() as i32).min(signed(self.height));
        RECT {
            left,
            top,
            right: right.max(left + 1),
            bottom: bottom.max(top + 1),
        }
    }

    pub(super) fn turned(&self, taken: RECT) -> RECT {
        let (width, height) = (signed(self.width), signed(self.height));
        match self.rotation {
            DXGI_MODE_ROTATION_ROTATE90 => RECT {
                left: width - taken.bottom,
                top: taken.left,
                right: width - taken.top,
                bottom: taken.right,
            },
            DXGI_MODE_ROTATION_ROTATE180 => RECT {
                left: width - taken.right,
                top: height - taken.bottom,
                right: width - taken.left,
                bottom: height - taken.top,
            },
            DXGI_MODE_ROTATION_ROTATE270 => RECT {
                left: taken.top,
                top: height - taken.right,
                right: taken.bottom,
                bottom: height - taken.left,
            },
            _ => taken,
        }
    }
}

pub(super) fn turn<'a>(
    shows: &Rows<'_>,
    rotation: DXGI_MODE_ROTATION,
    turned: &'a mut Vec<u8>,
) -> Rows<'a> {
    let (across, down) = (
        usize::try_from(shows.width).unwrap_or_default(),
        usize::try_from(shows.height).unwrap_or_default(),
    );
    let sideways = rotation != DXGI_MODE_ROTATION_ROTATE180;
    let (width, height) = if sideways {
        (down, across)
    } else {
        (across, down)
    };
    turned.resize(width * height * 4, 0);
    for row in 0..height {
        for column in 0..width {
            let (x, y) = match rotation {
                DXGI_MODE_ROTATION_ROTATE90 => (row, down - 1 - column),
                DXGI_MODE_ROTATION_ROTATE270 => (across - 1 - row, column),
                _ => (across - 1 - column, down - 1 - row),
            };
            let from = (y * shows.row as usize + x) * 4;
            let to = (row * width + column) * 4;
            turned[to..to + 4].copy_from_slice(&shows.pixels[from..from + 4]);
        }
    }
    Rows {
        pixels: turned,
        row: u32::try_from(width).unwrap_or_default(),
        width: u32::try_from(width).unwrap_or_default(),
        height: u32::try_from(height).unwrap_or_default(),
    }
}

fn signed(pixels: u32) -> i32 {
    i32::try_from(pixels).unwrap_or(i32::MAX)
}
