use std::{
    ffi::{c_char, c_int, c_uint, c_void},
    fs::File,
    os::fd::AsRawFd,
    path::Path,
    ptr,
    sync::{Arc, OnceLock},
};

use crate::Dmabuf;

pub(super) type Id = c_uint;
pub(super) type Status = c_int;
type Handle = *mut c_void;
type Message = unsafe extern "C" fn(*mut c_void, *const c_char);

const SUCCESS: Status = 0;
const BAD_BITSTREAM: u32 = 0x8000;
pub(super) const ENCODING_ERROR: Status = 0x18;
pub(super) const OUT_OF_RANGE: Status = -1;
pub(super) const NO_ID: Id = Id::MAX;

pub(super) const H264_HIGH: c_int = 7;
pub(super) const HEVC_MAIN: c_int = 17;
pub(super) const NO_PROFILE: c_int = -1;
pub(super) const ENCODE: c_int = 6;
pub(super) const ENCODE_LOW_POWER: c_int = 8;
pub(super) const VIDEO_PROCESSING: c_int = 10;

pub(super) const ATTRIBUTE_FORMAT: c_int = 0;
pub(super) const ATTRIBUTE_RATE_CONTROL: c_int = 5;
pub(super) const ATTRIBUTE_PACKED_HEADERS: c_int = 10;
pub(super) const ATTRIBUTE_ROI: c_int = 25;
pub(super) const ATTRIBUTE_PREDICTION: c_int = 39;
pub(super) const ATTRIBUTE_HEVC_FEATURES: c_int = 50;
pub(super) const ATTRIBUTE_HEVC_BLOCKS: c_int = 51;
pub(super) const NOT_SUPPORTED: u32 = 0x8000_0000;
pub(super) const BOTH_LISTS: u32 = 0x4;
pub(super) const FORMAT_YUV420: u32 = 0x1;
pub(super) const FORMAT_RGB32: u32 = 0x2_0000;
pub(super) const CONSTANT_QUANTIZER: u32 = 0x10;
pub(super) const PACKED_SEQUENCE: u32 = 0x1;
pub(super) const PACKED_SLICE: u32 = 0x4;

pub(super) const FOURCC_NV12: u32 = u32::from_le_bytes(*b"NV12");
pub(super) const FOURCC_BGRX: u32 = u32::from_le_bytes(*b"BGRX");
const FOURCC_XRGB: u32 = u32::from_le_bytes(*b"XRGB");
const FOURCC_RGBX: u32 = u32::from_le_bytes(*b"RGBX");
const DRM_XRGB8888: u32 = u32::from_le_bytes(*b"XR24");
const DRM_XBGR8888: u32 = u32::from_le_bytes(*b"XB24");

const CODED: c_int = 21;
pub(super) const SEQUENCE: c_int = 22;
pub(super) const PICTURE: c_int = 23;
pub(super) const SLICE: c_int = 24;
pub(super) const PACKED_HEADER: c_int = 25;
pub(super) const PACKED_DATA: c_int = 26;
const MISC: c_int = 27;
const REGION_QUALITY: c_int = 10;
pub(super) const PIPELINE: c_int = 41;

pub(super) const SHORT_TERM_REFERENCE: u32 = 0x8;
pub(super) const CURRENT_BEFORE: u32 = 0x10;
const PICTURE_INVALID: u32 = 0x1;
const PROGRESSIVE: c_int = 1;
const ATTRIBUTE_PIXEL_FORMAT: c_int = 1;
const ATTRIBUTE_ALIGNMENT: c_int = 10;
const ATTRIBUTE_MEMORY_TYPE: c_int = 6;
const ATTRIBUTE_EXTERNAL_BUFFERS: c_int = 7;
const DRM_PRIME_2: i32 = 0x4000_0000;
const SETTABLE: u32 = 0x2;
const INTEGER: c_int = 1;
const POINTER: c_int = 3;

pub(super) const STANDARD_BT709: c_int = 2;
pub(super) const RANGE_LIMITED: u8 = 1;
pub(super) const RANGE_FULL: u8 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct ConfigAttribute {
    pub(super) kind: c_int,
    pub(super) value: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
union Value {
    integer: i32,
    pointer: *mut c_void,
}

#[repr(C)]
struct SurfaceAttribute {
    kind: c_int,
    flags: u32,
    value_kind: c_int,
    value: Value,
}

#[repr(C)]
#[derive(Default)]
struct PrimeDescriptor {
    fourcc: u32,
    width: u32,
    height: u32,
    object_count: u32,
    objects: [PrimeObject; 4],
    layer_count: u32,
    layers: [PrimeLayer; 4],
}

#[repr(C)]
#[derive(Default)]
struct PrimeObject {
    fd: c_int,
    size: u32,
    modifier: u64,
}

#[repr(C)]
#[derive(Default)]
struct PrimeLayer {
    drm_format: u32,
    plane_count: u32,
    objects: [u32; 4],
    offsets: [u32; 4],
    pitches: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ImageFormat {
    fourcc: u32,
    byte_order: u32,
    bits_per_pixel: u32,
    depth: u32,
    red_mask: u32,
    green_mask: u32,
    blue_mask: u32,
    alpha_mask: u32,
    reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Image {
    id: Id,
    format: ImageFormat,
    buffer: Id,
    width: u16,
    height: u16,
    data_size: u32,
    planes: u32,
    pitches: [u32; 3],
    offsets: [u32; 3],
    palette_entries: i32,
    entry_bytes: i32,
    component_order: [i8; 4],
    reserved: [u32; 4],
}

#[repr(C)]
#[derive(Default)]
struct CodedSegment {
    size: u32,
    bit_offset: u32,
    status: u32,
    reserved: u32,
    data: *const u8,
    next: *const Self,
    padding: [u32; 4],
}

/// The linked segments and all non-null data pointers must stay valid for this call.
unsafe fn coded_bytes(mut segment: *const CodedSegment) -> Result<Vec<u8>, Status> {
    let mut data = Vec::new();
    // SAFETY: the caller keeps the entire segment list mapped.
    while let Some(current) = unsafe { segment.as_ref() } {
        if current.status & BAD_BITSTREAM != 0 {
            return Err(ENCODING_ERROR);
        }
        if current.size > 0 {
            if current.data.is_null() {
                return Err(ENCODING_ERROR);
            }
            // SAFETY: this mapped segment contains size bytes.
            data.extend_from_slice(unsafe {
                std::slice::from_raw_parts(current.data, current.size as usize)
            });
        }
        segment = current.next;
    }
    if data.is_empty() {
        return Err(ENCODING_ERROR);
    }
    Ok(data)
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct PackedHeader {
    pub(super) kind: u32,
    pub(super) bit_length: u32,
    pub(super) has_emulation_bytes: u8,
    pub(super) reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Rectangle {
    pub(super) x: i16,
    pub(super) y: i16,
    pub(super) width: u16,
    pub(super) height: u16,
}

#[repr(C)]
pub(super) struct RegionQuality {
    pub(super) rectangle: Rectangle,
    pub(super) delta: i8,
    pub(super) padding: u8,
}

#[repr(C)]
struct Regions {
    count: u32,
    maximum: i8,
    minimum: i8,
    padding: [u8; 2],
    regions: *const RegionQuality,
    flags: u32,
    reserved: [u32; 4],
}

// VAEncMiscParameterBuffer.data starts directly after its 32-bit tag,
// even when the contained parameter has a native-width pointer.
#[repr(C, packed(4))]
struct RegionBuffer {
    kind: c_int,
    parameters: Regions,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct ColourProperties {
    pub(super) chroma_sample_location: u8,
    pub(super) range: u8,
    pub(super) primaries: u8,
    pub(super) transfer: u8,
    pub(super) matrix: u8,
    pub(super) reserved: [u8; 3],
}

#[repr(C)]
pub(super) struct Pipeline {
    pub(super) surface: Id,
    pub(super) surface_region: *const Rectangle,
    pub(super) surface_standard: c_int,
    pub(super) output_region: *const Rectangle,
    pub(super) background: u32,
    pub(super) output_standard: c_int,
    pub(super) flags: u32,
    pub(super) filter_flags: u32,
    pub(super) filters: *mut Id,
    pub(super) filter_count: u32,
    pub(super) forward_references: *mut Id,
    pub(super) forward_reference_count: u32,
    pub(super) backward_references: *mut Id,
    pub(super) backward_reference_count: u32,
    pub(super) rotation: u32,
    pub(super) blend: *const c_void,
    pub(super) mirror: u32,
    pub(super) additional_outputs: *mut Id,
    pub(super) additional_output_count: u32,
    pub(super) input_surface_flag: u32,
    pub(super) output_surface_flag: u32,
    pub(super) input_colours: ColourProperties,
    pub(super) output_colours: ColourProperties,
    pub(super) processing_mode: c_int,
    pub(super) hdr_metadata: *mut c_void,
    pub(super) reserved: [u32; 16],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct PictureH264 {
    pub(super) surface: Id,
    pub(super) frame_index: u32,
    pub(super) flags: u32,
    pub(super) top_order: i32,
    pub(super) bottom_order: i32,
    pub(super) reserved: [u32; 4],
}

impl PictureH264 {
    pub(super) const NONE: Self = Self {
        surface: NO_ID,
        frame_index: 0,
        flags: PICTURE_INVALID,
        top_order: 0,
        bottom_order: 0,
        reserved: [0; 4],
    };
}

#[repr(C)]
pub(super) struct SequenceH264 {
    pub(super) sequence_set: u8,
    pub(super) level: u8,
    pub(super) intra_period: u32,
    pub(super) idr_period: u32,
    pub(super) ip_period: u32,
    pub(super) bits_per_second: u32,
    pub(super) reference_frames: u32,
    pub(super) width_in_blocks: u16,
    pub(super) height_in_blocks: u16,
    pub(super) fields: u32,
    pub(super) luma_depth_minus8: u8,
    pub(super) chroma_depth_minus8: u8,
    pub(super) frames_in_order_cycle: u8,
    pub(super) offset_for_non_reference: i32,
    pub(super) offset_for_top_to_bottom: i32,
    pub(super) offsets_for_reference: [i32; 256],
    pub(super) cropping: u8,
    pub(super) crop_left: u32,
    pub(super) crop_right: u32,
    pub(super) crop_top: u32,
    pub(super) crop_bottom: u32,
    pub(super) vui_present: u8,
    pub(super) vui_fields: u32,
    pub(super) aspect_ratio: u8,
    pub(super) sample_width: u32,
    pub(super) sample_height: u32,
    pub(super) units_in_tick: u32,
    pub(super) time_scale: u32,
    pub(super) reserved: [u32; 4],
}

#[repr(C)]
pub(super) struct PictureParametersH264 {
    pub(super) current: PictureH264,
    pub(super) references: [PictureH264; 16],
    pub(super) coded: Id,
    pub(super) picture_set: u8,
    pub(super) sequence_set: u8,
    pub(super) last_picture: u8,
    pub(super) frame_number: u16,
    pub(super) initial_quantizer: u8,
    pub(super) list0_references_minus1: u8,
    pub(super) list1_references_minus1: u8,
    pub(super) chroma_offset: i8,
    pub(super) second_chroma_offset: i8,
    pub(super) fields: u32,
    pub(super) reserved: [u32; 4],
}

#[repr(C)]
pub(super) struct SliceH264 {
    pub(super) first_block: u32,
    pub(super) blocks: u32,
    pub(super) block_info: Id,
    pub(super) slice_type: u8,
    pub(super) picture_set: u8,
    pub(super) idr_id: u16,
    pub(super) order_lsb: u16,
    pub(super) delta_order_bottom: i32,
    pub(super) delta_order: [i32; 2],
    pub(super) direct_spatial: u8,
    pub(super) override_references: u8,
    pub(super) list0_references_minus1: u8,
    pub(super) list1_references_minus1: u8,
    pub(super) list0: [PictureH264; 32],
    pub(super) list1: [PictureH264; 32],
    pub(super) weights: [u8; 778],
    pub(super) cabac_init: u8,
    pub(super) quantizer_delta: i8,
    pub(super) deblocking_off: u8,
    pub(super) alpha_offset: i8,
    pub(super) beta_offset: i8,
    pub(super) reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct PictureHevc {
    pub(super) surface: Id,
    pub(super) order: i32,
    pub(super) flags: u32,
    pub(super) reserved: [u32; 4],
}

impl PictureHevc {
    pub(super) const NONE: Self = Self {
        surface: NO_ID,
        order: 0,
        flags: PICTURE_INVALID,
        reserved: [0; 4],
    };
}

#[repr(C)]
pub(super) struct SequenceHevc {
    pub(super) profile: u8,
    pub(super) level: u8,
    pub(super) tier: u8,
    pub(super) intra_period: u32,
    pub(super) idr_period: u32,
    pub(super) ip_period: u32,
    pub(super) bits_per_second: u32,
    pub(super) width: u16,
    pub(super) height: u16,
    pub(super) fields: u32,
    pub(super) log2_min_block_minus3: u8,
    pub(super) log2_block_range: u8,
    pub(super) log2_min_transform_minus2: u8,
    pub(super) log2_transform_range: u8,
    pub(super) depth_inter: u8,
    pub(super) depth_intra: u8,
    pub(super) pcm_luma_depth_minus1: u32,
    pub(super) pcm_chroma_depth_minus1: u32,
    pub(super) log2_min_pcm_minus3: u32,
    pub(super) log2_max_pcm_minus3: u32,
    pub(super) vui_present: u8,
    pub(super) vui_fields: u32,
    pub(super) aspect_ratio: u8,
    pub(super) sample_width: u32,
    pub(super) sample_height: u32,
    pub(super) units_in_tick: u32,
    pub(super) time_scale: u32,
    pub(super) min_spatial_segmentation: u16,
    pub(super) max_bytes_per_picture_denominator: u8,
    pub(super) max_bits_per_block_denominator: u8,
    pub(super) screen_content_fields: u32,
    pub(super) reserved: [u32; 7],
}

#[repr(C)]
pub(super) struct PictureParametersHevc {
    pub(super) current: PictureHevc,
    pub(super) references: [PictureHevc; 15],
    pub(super) coded: Id,
    pub(super) collocated_reference: u8,
    pub(super) last_picture: u8,
    pub(super) initial_quantizer: u8,
    pub(super) quantizer_delta_depth: u8,
    pub(super) cb_offset: i8,
    pub(super) cr_offset: i8,
    pub(super) tile_columns_minus1: u8,
    pub(super) tile_rows_minus1: u8,
    pub(super) column_widths_minus1: [u8; 19],
    pub(super) row_heights_minus1: [u8; 21],
    pub(super) log2_parallel_merge_minus2: u8,
    pub(super) most_tree_bits: u8,
    pub(super) list0_default_minus1: u8,
    pub(super) list1_default_minus1: u8,
    pub(super) picture_set: u8,
    pub(super) nal_unit_type: u8,
    pub(super) fields: u32,
    pub(super) hierarchical_level_plus1: u8,
    pub(super) byte_reserved: u8,
    pub(super) screen_content_fields: u16,
    pub(super) reserved: [u32; 15],
}

#[repr(C)]
pub(super) struct SliceHevc {
    pub(super) address: u32,
    pub(super) trees: u32,
    pub(super) slice_type: u8,
    pub(super) picture_set: u8,
    pub(super) list0_references_minus1: u8,
    pub(super) list1_references_minus1: u8,
    pub(super) list0: [PictureHevc; 15],
    pub(super) list1: [PictureHevc; 15],
    pub(super) weights: [u8; 182],
    pub(super) merge_candidates: u8,
    pub(super) quantizer_delta: i8,
    pub(super) cb_offset: i8,
    pub(super) cr_offset: i8,
    pub(super) beta_offset: i8,
    pub(super) tc_offset: i8,
    pub(super) fields: u32,
    pub(super) weight_table_offset: u32,
    pub(super) weight_table_length: u32,
    pub(super) reserved: [u32; 6],
}

const _: () = {
    assert!(size_of::<ConfigAttribute>() == 8);
    assert!(size_of::<SurfaceAttribute>() == 24);
    assert!(size_of::<PrimeDescriptor>() == 312);
    assert!(size_of::<Image>() == 120);
    assert!(size_of::<CodedSegment>() == 48);
    assert!(size_of::<PackedHeader>() == 28);
    assert!(size_of::<RegionQuality>() == 10);
    assert!(size_of::<Regions>() == 40);
    assert!(size_of::<RegionBuffer>() == 44);
    assert!(std::mem::offset_of!(RegionBuffer, parameters) == 4);
    assert!(std::mem::offset_of!(Regions, regions) == 8);
    assert!(size_of::<Pipeline>() == 224);
    assert!(size_of::<PictureH264>() == 36);
    assert!(size_of::<SequenceH264>() == 1132);
    assert!(size_of::<PictureParametersH264>() == 648);
    assert!(size_of::<SliceH264>() == 3140);
    assert!(size_of::<PictureHevc>() == 28);
    assert!(size_of::<SequenceHevc>() == 116);
    assert!(size_of::<PictureParametersHevc>() == 576);
    assert!(size_of::<SliceHevc>() == 1076);
};

macro_rules! zeroed_by_default {
    ($($structure:ty),*) => {
        $(impl Default for $structure {
            fn default() -> Self {
                // SAFETY: the structure is plain C data: numbers, and pointers that may be null.
                unsafe { std::mem::zeroed() }
            }
        })*
    };
}

zeroed_by_default!(
    Pipeline,
    SequenceH264,
    PictureParametersH264,
    SliceH264,
    SequenceHevc,
    PictureParametersHevc,
    SliceHevc
);

macro_rules! library {
    ($($name:ident = $symbol:literal: fn($($argument:ty),*) -> $result:ty;)*) => {
        struct Library {
            $($name: unsafe extern "C" fn($($argument),*) -> $result,)*
        }

        impl Library {
            fn open() -> Option<Self> {
                // SAFETY: the name is a C string.
                let library = unsafe {
                    libc::dlopen(c"libva-drm.so.2".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL)
                };
                if library.is_null() {
                    return None;
                }
                Some(Self {
                    $($name: {
                        // SAFETY: the library is open and the name is a C string.
                        let function = unsafe { libc::dlsym(library, $symbol.as_ptr()) };
                        if function.is_null() {
                            return None;
                        }
                        // SAFETY: libva declares the function with this signature.
                        unsafe {
                            std::mem::transmute::<
                                *mut c_void,
                                unsafe extern "C" fn($($argument),*) -> $result,
                            >(function)
                        }
                    },)*
                })
            }
        }
    };
}

library! {
    display_drm = c"vaGetDisplayDRM": fn(c_int) -> Handle;
    initialize = c"vaInitialize": fn(Handle, *mut c_int, *mut c_int) -> Status;
    terminate = c"vaTerminate": fn(Handle) -> Status;
    error_messages = c"vaSetErrorCallback": fn(Handle, Option<Message>, *mut c_void) -> Option<Message>;
    info_messages = c"vaSetInfoCallback": fn(Handle, Option<Message>, *mut c_void) -> Option<Message>;
    most_entrypoints = c"vaMaxNumEntrypoints": fn(Handle) -> c_int;
    entrypoints = c"vaQueryConfigEntrypoints": fn(Handle, c_int, *mut c_int, *mut c_int) -> Status;
    attributes = c"vaGetConfigAttributes": fn(Handle, c_int, c_int, *mut ConfigAttribute, c_int) -> Status;
    create_config = c"vaCreateConfig": fn(Handle, c_int, c_int, *mut ConfigAttribute, c_int, *mut Id) -> Status;
    destroy_config = c"vaDestroyConfig": fn(Handle, Id) -> Status;
    create_surfaces = c"vaCreateSurfaces": fn(Handle, c_uint, c_uint, c_uint, *mut Id, c_uint, *mut SurfaceAttribute, c_uint) -> Status;
    destroy_surfaces = c"vaDestroySurfaces": fn(Handle, *mut Id, c_int) -> Status;
    create_context = c"vaCreateContext": fn(Handle, Id, c_int, c_int, c_int, *mut Id, c_int, *mut Id) -> Status;
    destroy_context = c"vaDestroyContext": fn(Handle, Id) -> Status;
    create_buffer = c"vaCreateBuffer": fn(Handle, Id, c_int, c_uint, c_uint, *mut c_void, *mut Id) -> Status;
    destroy_buffer = c"vaDestroyBuffer": fn(Handle, Id) -> Status;
    map_buffer = c"vaMapBuffer": fn(Handle, Id, *mut *mut c_void) -> Status;
    unmap_buffer = c"vaUnmapBuffer": fn(Handle, Id) -> Status;
    derive_image = c"vaDeriveImage": fn(Handle, Id, *mut Image) -> Status;
    destroy_image = c"vaDestroyImage": fn(Handle, Id) -> Status;
    begin_picture = c"vaBeginPicture": fn(Handle, Id, Id) -> Status;
    render_picture = c"vaRenderPicture": fn(Handle, Id, *mut Id, c_int) -> Status;
    end_picture = c"vaEndPicture": fn(Handle, Id) -> Status;
    sync_surface = c"vaSyncSurface": fn(Handle, Id) -> Status;
    surface_attributes = c"vaQuerySurfaceAttributes": fn(Handle, Id, *mut SurfaceAttribute, *mut c_uint) -> Status;
}

fn library() -> Option<&'static Library> {
    static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
    LIBRARY.get_or_init(Library::open).as_ref()
}

fn checked(status: Status) -> Result<(), Status> {
    (status == SUCCESS).ok_or(status)
}

fn int(value: usize) -> Result<c_int, Status> {
    c_int::try_from(value).map_err(|_| OUT_OF_RANGE)
}

fn unsigned(value: usize) -> Result<c_uint, Status> {
    c_uint::try_from(value).map_err(|_| OUT_OF_RANGE)
}

pub(crate) struct Display {
    library: &'static Library,
    handle: Handle,
    _node: File,
}

// SAFETY: libva is thread-safe per display, and one thread at a time uses a context or surface.
unsafe impl Send for Display {}
// SAFETY: libva is thread-safe per display, and one thread at a time uses a context or surface.
unsafe impl Sync for Display {}

impl Display {
    pub(super) fn open(node: &Path) -> Option<Self> {
        let library = library()?;
        let node = File::options().read(true).write(true).open(node).ok()?;
        // SAFETY: the descriptor stays open as long as the display.
        let handle = unsafe { (library.display_drm)(node.as_raw_fd()) };
        if handle.is_null() {
            return None;
        }
        let display = Self {
            library,
            handle,
            _node: node,
        };
        let (mut major, mut minor) = (0, 0);
        // SAFETY: the display is valid; without callbacks libva prints nothing.
        let status = unsafe {
            (library.error_messages)(handle, None, ptr::null_mut());
            (library.info_messages)(handle, None, ptr::null_mut());
            (library.initialize)(handle, &raw mut major, &raw mut minor)
        };
        (status == SUCCESS).then_some(display)
    }

    pub(super) fn entrypoints(&self, profile: c_int) -> Vec<c_int> {
        // SAFETY: the display is initialized.
        let most = unsafe { (self.library.most_entrypoints)(self.handle) };
        let mut entrypoints = vec![0; usize::try_from(most).unwrap_or_default()];
        let mut count = 0;
        // SAFETY: the list holds as many entrypoints as libva reports at most.
        let status = unsafe {
            (self.library.entrypoints)(
                self.handle,
                profile,
                entrypoints.as_mut_ptr(),
                &raw mut count,
            )
        };
        let found = if status == SUCCESS {
            usize::try_from(count).unwrap_or_default()
        } else {
            0
        };
        entrypoints.truncate(found);
        entrypoints
    }

    pub(super) fn attributes<const N: usize>(
        &self,
        profile: c_int,
        entrypoint: c_int,
        kinds: [c_int; N],
    ) -> Option<[u32; N]> {
        let mut attributes = kinds.map(|kind| ConfigAttribute { kind, value: 0 });
        // SAFETY: the list holds `N` attributes.
        let status = unsafe {
            (self.library.attributes)(
                self.handle,
                profile,
                entrypoint,
                attributes.as_mut_ptr(),
                int(N).ok()?,
            )
        };
        (status == SUCCESS).then(|| attributes.map(|attribute| attribute.value))
    }

    pub(super) fn create_config(
        &self,
        profile: c_int,
        entrypoint: c_int,
        attributes: &[ConfigAttribute],
    ) -> Result<Id, Status> {
        let mut attributes = attributes.to_vec();
        let mut config = NO_ID;
        // SAFETY: the list and the out pointer are valid for the call.
        checked(unsafe {
            (self.library.create_config)(
                self.handle,
                profile,
                entrypoint,
                attributes.as_mut_ptr(),
                int(attributes.len())?,
                &raw mut config,
            )
        })?;
        Ok(config)
    }

    pub(super) fn alignment(&self, config: Id) -> (usize, usize) {
        let mut count: c_uint = 0;
        // SAFETY: without a list, libva only counts the attributes.
        let counted = unsafe {
            (self.library.surface_attributes)(self.handle, config, ptr::null_mut(), &raw mut count)
        };
        let mut attributes: Vec<SurfaceAttribute> = (0..count)
            .map(|_| SurfaceAttribute {
                kind: 0,
                flags: 0,
                value_kind: 0,
                value: Value { integer: 0 },
            })
            .collect();
        // SAFETY: the list holds `count` attributes.
        let listed = counted == SUCCESS
            && unsafe {
                (self.library.surface_attributes)(
                    self.handle,
                    config,
                    attributes.as_mut_ptr(),
                    &raw mut count,
                )
            } == SUCCESS;
        attributes
            .iter()
            .take(if listed { count as usize } else { 0 })
            .find(|attribute| attribute.kind == ATTRIBUTE_ALIGNMENT)
            .map_or((1, 1), |attribute| {
                // SAFETY: libva sets the alignment as an integer.
                let log2 = unsafe { attribute.value.integer }.cast_unsigned();
                (1 << (log2 & 0xf), 1 << ((log2 >> 4) & 0xf))
            })
    }

    pub(super) fn destroy_config(&self, config: Id) {
        // SAFETY: the config belongs to this display.
        unsafe { (self.library.destroy_config)(self.handle, config) };
    }

    pub(super) fn create_surfaces<const N: usize>(
        &self,
        format: u32,
        fourcc: u32,
        (width, height): (usize, usize),
    ) -> Result<[Id; N], Status> {
        let mut surfaces = [NO_ID; N];
        let mut attribute = SurfaceAttribute {
            kind: ATTRIBUTE_PIXEL_FORMAT,
            flags: SETTABLE,
            value_kind: INTEGER,
            value: Value {
                integer: fourcc.cast_signed(),
            },
        };
        // SAFETY: the list holds `N` surfaces, and the attribute lives for the call.
        checked(unsafe {
            (self.library.create_surfaces)(
                self.handle,
                format,
                unsigned(width)?,
                unsigned(height)?,
                surfaces.as_mut_ptr(),
                unsigned(N)?,
                &raw mut attribute,
                1,
            )
        })?;
        Ok(surfaces)
    }

    fn import(&self, buffer: &Dmabuf<'_>) -> Result<Id, Status> {
        let (fourcc, drm_format) = if buffer.red_first {
            (FOURCC_RGBX, DRM_XBGR8888)
        } else {
            (FOURCC_BGRX, DRM_XRGB8888)
        };
        let size = buffer
            .pitch
            .checked_mul(buffer.height)
            .and_then(|plane| plane.checked_add(buffer.offset))
            .ok_or(OUT_OF_RANGE)?;
        let mut descriptor = PrimeDescriptor {
            fourcc,
            width: buffer.width,
            height: buffer.height,
            object_count: 1,
            layer_count: 1,
            ..PrimeDescriptor::default()
        };
        descriptor.objects[0] = PrimeObject {
            fd: buffer.fd.as_raw_fd(),
            size,
            modifier: buffer.modifier,
        };
        descriptor.layers[0] = PrimeLayer {
            drm_format,
            plane_count: 1,
            offsets: [buffer.offset, 0, 0, 0],
            pitches: [buffer.pitch, 0, 0, 0],
            ..PrimeLayer::default()
        };
        let mut attributes = [
            SurfaceAttribute {
                kind: ATTRIBUTE_MEMORY_TYPE,
                flags: SETTABLE,
                value_kind: INTEGER,
                value: Value {
                    integer: DRM_PRIME_2,
                },
            },
            SurfaceAttribute {
                kind: ATTRIBUTE_EXTERNAL_BUFFERS,
                flags: SETTABLE,
                value_kind: POINTER,
                value: Value {
                    pointer: (&raw mut descriptor).cast(),
                },
            },
        ];
        let mut surface = NO_ID;
        // SAFETY: the attributes outlive the call, and the driver leaves the descriptor open.
        checked(unsafe {
            (self.library.create_surfaces)(
                self.handle,
                FORMAT_RGB32,
                buffer.width,
                buffer.height,
                &raw mut surface,
                1,
                attributes.as_mut_ptr(),
                unsigned(attributes.len())?,
            )
        })?;
        Ok(surface)
    }

    pub(super) fn destroy_surfaces(&self, surfaces: &mut [Id]) {
        if let Ok(count) = int(surfaces.len()) {
            // SAFETY: the surfaces belong to this display.
            unsafe { (self.library.destroy_surfaces)(self.handle, surfaces.as_mut_ptr(), count) };
        }
    }

    pub(super) fn create_context(
        &self,
        config: Id,
        (width, height): (usize, usize),
        targets: &[Id],
    ) -> Result<Id, Status> {
        let mut targets = targets.to_vec();
        let mut context = NO_ID;
        // SAFETY: the list and the out pointer are valid for the call.
        checked(unsafe {
            (self.library.create_context)(
                self.handle,
                config,
                int(width)?,
                int(height)?,
                PROGRESSIVE,
                targets.as_mut_ptr(),
                int(targets.len())?,
                &raw mut context,
            )
        })?;
        Ok(context)
    }

    pub(super) fn destroy_context(&self, context: Id) {
        // SAFETY: the context belongs to this display.
        unsafe { (self.library.destroy_context)(self.handle, context) };
    }

    pub(super) fn create_coded(&self, context: Id, size: usize) -> Result<Id, Status> {
        let mut buffer = NO_ID;
        // SAFETY: without data, libva allocates `size` bytes.
        checked(unsafe {
            (self.library.create_buffer)(
                self.handle,
                context,
                CODED,
                unsigned(size)?,
                1,
                ptr::null_mut(),
                &raw mut buffer,
            )
        })?;
        Ok(buffer)
    }

    pub(super) fn create_buffer(
        &self,
        context: Id,
        kind: c_int,
        bytes: &[u8],
    ) -> Result<Id, Status> {
        // SAFETY: libva copies the bytes, which live for the call.
        unsafe { self.copied(context, kind, bytes.as_ptr().cast(), bytes.len()) }
    }

    pub(super) fn create_parameters<T>(
        &self,
        context: Id,
        kind: c_int,
        parameters: &T,
    ) -> Result<Id, Status> {
        // SAFETY: the parameters live for the call, and libva only copies their bytes.
        unsafe {
            self.copied(
                context,
                kind,
                ptr::from_ref(parameters).cast(),
                size_of::<T>(),
            )
        }
    }

    pub(super) fn regions(&self, context: Id, regions: &[RegionQuality]) -> Result<Id, Status> {
        let buffer = RegionBuffer {
            kind: REGION_QUALITY,
            parameters: Regions {
                count: unsigned(regions.len())?,
                maximum: 51,
                minimum: -51,
                padding: [0; 2],
                regions: regions.as_ptr(),
                flags: 1,
                reserved: [0; 4],
            },
        };
        self.create_parameters(context, MISC, &buffer)
    }

    /// # Safety
    ///
    /// `data` must point at `size` bytes that stay valid for the call.
    unsafe fn copied(
        &self,
        context: Id,
        kind: c_int,
        data: *const c_void,
        size: usize,
    ) -> Result<Id, Status> {
        let mut buffer = NO_ID;
        // SAFETY: the caller keeps `size` bytes at `data` valid, and libva copies them.
        checked(unsafe {
            (self.library.create_buffer)(
                self.handle,
                context,
                kind,
                unsigned(size)?,
                1,
                data.cast_mut(),
                &raw mut buffer,
            )
        })?;
        Ok(buffer)
    }

    pub(super) fn destroy_buffer(&self, buffer: Id) {
        // SAFETY: the buffer belongs to this display.
        unsafe { (self.library.destroy_buffer)(self.handle, buffer) };
    }

    fn mapped<R>(&self, buffer: Id, use_data: impl FnOnce(*mut c_void) -> R) -> Result<R, Status> {
        let mut data = ptr::null_mut();
        // SAFETY: the buffer belongs to this display.
        checked(unsafe { (self.library.map_buffer)(self.handle, buffer, &raw mut data) })?;
        let result = (!data.is_null()).then(|| use_data(data));
        // SAFETY: the buffer was mapped above.
        checked(unsafe { (self.library.unmap_buffer)(self.handle, buffer) })?;
        result.ok_or(OUT_OF_RANGE)
    }

    pub(super) fn read_coded(&self, buffer: Id) -> Result<Vec<u8>, Status> {
        self.mapped(buffer, |data| {
            // SAFETY: the driver owns the segments and their bytes until unmap.
            unsafe { coded_bytes(data.cast()) }
        })?
    }

    pub(super) fn derive_image(&self, surface: Id) -> Result<Image, Status> {
        let mut image = Image::default();
        // SAFETY: the surface belongs to this display, and the out pointer is valid.
        checked(unsafe { (self.library.derive_image)(self.handle, surface, &raw mut image) })?;
        Ok(image)
    }

    pub(super) fn destroy_image(&self, image: &Image) {
        // SAFETY: the image belongs to this display.
        unsafe { (self.library.destroy_image)(self.handle, image.id) };
    }

    pub(super) fn write(
        &self,
        image: &Image,
        (width, height): (usize, usize),
        bgra: &[u8],
    ) -> Result<(), Status> {
        let row = width * 4;
        let (pitch, offset) = (image.pitches[0] as usize, image.offsets[0] as usize);
        let end = offset + pitch * height.saturating_sub(1) + row;
        if pitch < row || bgra.len() < row * height || end > image.data_size as usize {
            return Err(OUT_OF_RANGE);
        }
        self.mapped(image.buffer, |data| {
            let data = data.cast::<u8>();
            for (index, source) in bgra.chunks_exact(row).take(height).enumerate() {
                // SAFETY: the image's data holds every row, as checked above.
                unsafe {
                    data.add(offset + index * pitch)
                        .copy_from_nonoverlapping(source.as_ptr(), row);
                }
            }
        })
    }

    pub(super) fn render(&self, context: Id, target: Id, buffers: &[Id]) -> Result<(), Status> {
        let count = int(buffers.len())?;
        // SAFETY: the context, target and buffers are this display's; libva only reads the list.
        unsafe {
            checked((self.library.begin_picture)(self.handle, context, target))?;
            checked((self.library.render_picture)(
                self.handle,
                context,
                buffers.as_ptr().cast_mut(),
                count,
            ))?;
            checked((self.library.end_picture)(self.handle, context))
        }
    }

    pub(super) fn sync(&self, surface: Id) -> Result<(), Status> {
        // SAFETY: the surface belongs to this display.
        checked(unsafe { (self.library.sync_surface)(self.handle, surface) })
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        // SAFETY: nothing uses the display after this.
        unsafe { (self.library.terminate)(self.handle) };
    }
}

pub(crate) struct Surface {
    display: Arc<Display>,
    id: Id,
    size: (usize, usize),
}

impl Surface {
    pub(super) fn new(
        display: &Arc<Display>,
        format: u32,
        fourcc: u32,
        size: (usize, usize),
    ) -> Result<Self, Status> {
        let [id] = display.create_surfaces(format, fourcc, size)?;
        Ok(Self {
            display: Arc::clone(display),
            id,
            size,
        })
    }

    pub(super) fn nv12(display: &Arc<Display>, size: (usize, usize)) -> Result<Self, Status> {
        Self::new(display, FORMAT_YUV420, FOURCC_NV12, size)
    }

    pub(super) fn import(display: &Arc<Display>, buffer: &Dmabuf<'_>) -> Result<Self, Status> {
        Ok(Self {
            display: Arc::clone(display),
            id: display.import(buffer)?,
            size: (buffer.width as usize, buffer.height as usize),
        })
    }

    pub(super) fn read_bgra<T>(
        &self,
        rect: Rectangle,
        read: impl FnOnce(&[u8], usize) -> Option<T>,
    ) -> Option<T> {
        let image = self.display.derive_image(self.id).ok()?;
        let result = self.display.mapped(image.buffer, |data| {
            let x = usize::try_from(rect.x).ok()?;
            let y = usize::try_from(rect.y).ok()?;
            let w = usize::from(rect.width);
            let h = usize::from(rect.height);
            let pitch = image.pitches[0] as usize;
            let offset = image.offsets[0] as usize + y * pitch + x * 4;
            let length = h.checked_sub(1)? * pitch + w * 4;
            // vaDeriveImage maps the imported bytes directly. Intel reports
            // the DRM word order (XRGB) for a little-endian BGRX plane.
            if image.planes != 1
                || image.format.bits_per_pixel != 32
                || !matches!(image.format.fourcc, FOURCC_BGRX | FOURCC_XRGB)
                || x + w > usize::from(image.width)
                || y + h > usize::from(image.height)
                || (x + w) * 4 > pitch
                || offset + length > image.data_size as usize
            {
                return None;
            }
            // SAFETY: the crop fits this mapped plane and read cannot keep the slice.
            let bytes =
                unsafe { std::slice::from_raw_parts(data.cast::<u8>().add(offset), length) };
            read(bytes, pitch)
        });
        self.display.destroy_image(&image);
        result.ok().flatten()
    }

    pub(super) const fn id(&self) -> Id {
        self.id
    }

    pub(super) const fn size(&self) -> (usize, usize) {
        self.size
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.display.destroy_surfaces(&mut [self.id]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_segment_rejects_the_whole_picture() {
        let mut last = CodedSegment {
            data: b"tail".as_ptr(),
            size: 4,
            ..Default::default()
        };
        let mut first = CodedSegment {
            data: b"head".as_ptr(),
            size: 4,
            status: 22,
            ..Default::default()
        };
        let mut read = |tail: &CodedSegment| {
            first.next = tail;
            // SAFETY: both segments are live and reference static bytes.
            unsafe { coded_bytes(&raw const first) }
        };
        assert_eq!(read(&last).as_deref(), Ok(&b"headtail"[..]));
        last.status = BAD_BITSTREAM;
        assert!(read(&last).is_err());
        last.status = 0;
        last.data = ptr::null();
        assert!(read(&last).is_err());
        // SAFETY: the empty segment has no data or successor.
        assert!(unsafe { coded_bytes(&CodedSegment::default()) }.is_err());
    }
}
