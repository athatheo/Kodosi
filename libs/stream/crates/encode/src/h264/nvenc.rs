//! Linux H.264 for pixel captures without a VA-API encoder. The driver libraries are
//! optional. Keep all CUDA and NVENC handles on the pixel worker that opened them.

use std::{ffi::c_void, ptr};

use mini_cuda::{CUdevice, CUresult, ContextScope, ensure_cuinit, try_init_driver};
use mini_nvcodec::{
    NvencApi, NvencApiVersion,
    guids::{NV_ENC_CODEC_H264_GUID, NV_ENC_H264_PROFILE_HIGH_GUID, NV_ENC_PRESET_P2_GUID},
    nvenc_sys::*,
    try_init_nvenc,
};

use super::{Pace, Planes};

const FORMAT: NV_ENC_BUFFER_FORMAT = NV_ENC_BUFFER_FORMAT::IYUV;
const TUNING: NV_ENC_TUNING_INFO = NV_ENC_TUNING_INFO::ULTRA_LOW_LATENCY;

// Use the ABI negotiated with this driver, including for nested parameter blocks.
macro_rules! params {
    ($name:ident, $version:expr $(, $field:ident: $value:expr)* $(,)?) => {
        $name {
            version: $version,
            $($field: $value,)*
            // SAFETY: The C parameter blocks contain integers, floats, integer
            // newtypes and raw pointers. The SDK requires zeroed reserved fields.
            ..unsafe { std::mem::zeroed() }
        }
    };
}

struct Primary {
    device: CUdevice,
    release: unsafe extern "C" fn(CUdevice) -> CUresult,
}

impl Drop for Primary {
    fn drop(&mut self) {
        // SAFETY: One matching retain, after popping the context on this thread.
        unsafe { (self.release)(self.device) };
    }
}

// The SDK requires four buffer pairs plus the number of B frames (zero).
// We still have only one picture in flight and reuse its input for static retries.
#[derive(Clone, Copy, Default)]
struct Buffers {
    input: NV_ENC_INPUT_PTR,
    output: NV_ENC_OUTPUT_PTR,
}

pub(super) struct Session {
    api: &'static NvencApi,
    handle: *mut c_void,
    buffers: [Buffers; 4],
    config: NV_ENC_CONFIG,
    width: u32,
    height: u32,
    // The session and its input planes keep this allocation across a resize.
    maximum: (u32, u32),
    pitch: u32,
    fps: u32,
    frame: u64,
    // Rust drops fields in declaration order, after destroying the encoder.
    _scope: ContextScope,
    _primary: Primary,
}

impl Session {
    pub(super) fn open(width: usize, height: usize, bitrate: u32, pace: Pace) -> Option<Box<Self>> {
        let width = u32::try_from(width).ok()?;
        let height = u32::try_from(height).ok()?;
        let api = try_init_nvenc()?;
        let driver = try_init_driver()?;
        ensure_cuinit().ok()?;
        let release = **driver.cuDevicePrimaryCtxRelease_v2.as_ref()?;
        let mut count = 0;
        // SAFETY: The initialized driver writes the device count to this stack slot.
        if unsafe { (driver.cuDeviceGetCount)(&mut count) } != CUresult::CUDA_SUCCESS {
            return None;
        }
        (0..count).find_map(|ordinal| {
            let mut device = 0;
            let mut context = ptr::null_mut();
            // SAFETY: Both outputs are local. Retain only a successfully enumerated device.
            unsafe {
                if (driver.cuDeviceGet)(&mut device, ordinal) != CUresult::CUDA_SUCCESS
                    || (driver.cuDevicePrimaryCtxRetain)(&mut context, device) != CUresult::CUDA_SUCCESS
                {
                    return None;
                }
            }
            let primary = Primary { device, release };
            if context.is_null() {
                return None;
            }
            // SAFETY: The primary reference outlives the scope, including early returns.
            let scope = unsafe { ContextScope::push(context) }.ok()?;
            let ver = api.created_with;
            let mut open = params!(
                NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS, ver.open_encode_session_ex_params_ver(),
                deviceType: NV_ENC_DEVICE_TYPE::CUDA, device: context.cast(), apiVersion: ver.nvencapi_version(),
            );
            let mut handle = ptr::null_mut();
            // SAFETY: The CUDA context stays current for this session's entire lifetime.
            check(unsafe { (api.nvEncOpenEncodeSessionEx)(&mut open, &mut handle) })?;
            if handle.is_null() {
                return None;
            }
            let mut session = Box::new(Self {
                api, handle, buffers: [Buffers::default(); 4],
                config: params!(NV_ENC_CONFIG, ver.config_ver()),
                width, height, maximum: (0, 0), pitch: 0, fps: 0, frame: 0,
                _scope: scope, _primary: primary,
            });
            session.initialize(bitrate, pace.frame_rate())?;
            Some(session)
        })
    }

    fn initialize(&mut self, bitrate: u32, fps: u32) -> Option<()> {
        let ver = self.api.created_with;
        let api = self.api;
        let h = self.handle;
        let codec = NV_ENC_CODEC_H264_GUID;
        // SAFETY: The open session lives through all four queries. Each count and
        // the corresponding array are provided by require, sized in elements.
        unsafe {
            require(
                codec,
                |n| (api.nvEncGetEncodeGUIDCount)(h, n),
                |p, n, used| (api.nvEncGetEncodeGUIDs)(h, p, n, used),
            )?;
            require(
                NV_ENC_PRESET_P2_GUID,
                |n| (api.nvEncGetEncodePresetCount)(h, codec, n),
                |p, n, used| (api.nvEncGetEncodePresetGUIDs)(h, codec, p, n, used),
            )?;
            require(
                NV_ENC_H264_PROFILE_HIGH_GUID,
                |n| (api.nvEncGetEncodeProfileGUIDCount)(h, codec, n),
                |p, n, used| (api.nvEncGetEncodeProfileGUIDs)(h, codec, p, n, used),
            )?;
            require(
                FORMAT,
                |n| (api.nvEncGetInputFormatCount)(h, codec, n),
                |p, n, used| (api.nvEncGetInputFormats)(h, codec, p, n, used),
            )?;
        }
        let mut preset = params!(NV_ENC_PRESET_CONFIG, ver.preset_config_ver(),
            presetCfg: params!(NV_ENC_CONFIG, ver.config_ver()));
        // SAFETY: The API and output structures use the same negotiated version.
        check(unsafe {
            (self.api.nvEncGetEncodePresetConfigEx)(
                self.handle,
                NV_ENC_CODEC_H264_GUID,
                NV_ENC_PRESET_P2_GUID,
                TUNING,
                &mut preset,
            )
        })?;
        self.config = preset.presetCfg;
        self.config.profileGUID = NV_ENC_H264_PROFILE_HIGH_GUID;
        self.config.gopLength = NVENC_INFINITE_GOPLENGTH;
        self.config.frameIntervalP = 1;
        // SAFETY: The selected H.264 preset initialized this member of the codec union.
        let avc = unsafe { &mut self.config.encodeCodecConfig.h264Config };
        avc.idrPeriod = NVENC_INFINITE_GOPLENGTH;
        avc.set_repeatSPSPPS(1);
        avc.set_disableSPSPPS(0);
        let vui = &mut avc.h264VUIParameters;
        vui.videoSignalTypePresentFlag = 1;
        vui.videoFormat = NV_ENC_VUI_VIDEO_FORMAT::UNSPECIFIED;
        vui.videoFullRangeFlag = 0;
        vui.colourDescriptionPresentFlag = 1;
        vui.colourPrimaries = NV_ENC_VUI_COLOR_PRIMARIES::BT709;
        vui.transferCharacteristics = NV_ENC_VUI_TRANSFER_CHARACTERISTIC::BT709;
        vui.colourMatrix = NV_ENC_VUI_MATRIX_COEFFS::BT709;

        let mut caps = params!(NV_ENC_CAPS_PARAM, ver.caps_param_ver(),
            capsToQuery: NV_ENC_CAPS::SUPPORT_DYN_RES_CHANGE);
        let mut supported = 0;
        // SAFETY: The live session writes the answer into a local integer.
        let status = unsafe { (api.nvEncGetEncodeCaps)(h, codec, &mut caps, &mut supported) };
        if status == NVENCSTATUS::SUCCESS && supported == 1 {
            // Round up to a small group of H.264 macroblocks. A small phone
            // surface should not reserve four full desktop buffers.
            let (w, h) = crate::LARGEST_ON_PROCESSOR;
            if self.width <= w && self.height <= h {
                self.maximum = (
                    self.width.next_multiple_of(128).min(w),
                    self.height.next_multiple_of(128).min(h),
                );
            }
        }
        self.configure(self.width, self.height, bitrate, fps)?;
        for buffers in &mut self.buffers {
            let mut input = params!(NV_ENC_CREATE_INPUT_BUFFER, ver.create_input_buffer_ver(),
                width: self.width.max(self.maximum.0), height: self.height.max(self.maximum.1),
                bufferFmt: FORMAT);
            let mut output = params!(
                NV_ENC_CREATE_BITSTREAM_BUFFER,
                ver.create_bitstream_buffer_ver()
            );
            // SAFETY: Each allocation belongs to this encoder and is recorded
            // immediately so Drop handles partial construction too.
            unsafe {
                check((api.nvEncCreateInputBuffer)(h, &mut input))?;
                buffers.input = ptr::NonNull::new(input.inputBuffer)?.as_ptr();
                check((api.nvEncCreateBitstreamBuffer)(h, &mut output))?;
                buffers.output = ptr::NonNull::new(output.bitstreamBuffer)?.as_ptr();
            }
        }
        Some(())
    }

    pub(super) fn resize(&mut self, width: usize, height: usize, bitrate: u32, pace: Pace) -> bool {
        if width > self.maximum.0 as usize || height > self.maximum.1 as usize {
            return false;
        }
        self.configure(width as u32, height as u32, bitrate, pace.frame_rate())
            .is_some()
    }

    fn configure(&mut self, width: u32, height: u32, bitrate: u32, fps: u32) -> Option<()> {
        let resized = (width, height) != (self.width, self.height);
        if !resized && self.fps == fps && self.config.rcParams.averageBitRate == bitrate {
            return Some(());
        }
        let ver = self.api.created_with;
        self.config.rcParams = rate(ver, bitrate, fps);
        let mut init = params!(NV_ENC_INITIALIZE_PARAMS, ver.initialize_params_ver(),
            encodeGUID: NV_ENC_CODEC_H264_GUID, presetGUID: NV_ENC_PRESET_P2_GUID,
            encodeWidth: width, encodeHeight: height,
            maxEncodeWidth: self.maximum.0, maxEncodeHeight: self.maximum.1,
            darWidth: width, darHeight: height, frameRateNum: fps, frameRateDen: 1,
            enablePTD: 1, tuningInfo: TUNING, encodeConfig: &raw mut self.config,
        );
        if self.fps == 0 {
            // SAFETY: init points to the session's config for the synchronous call.
            check(unsafe { (self.api.nvEncInitializeEncoder)(self.handle, &mut init) })?;
        } else {
            let mut change = params!(NV_ENC_RECONFIGURE_PARAMS, ver.reconfigure_params_ver(),
                reInitEncodeParams: init);
            if resized {
                change.set_resetEncoder(1);
                change.set_forceIDR(1);
            }
            // SAFETY: The same config stays alive through this call as well.
            check(unsafe { (self.api.nvEncReconfigureEncoder)(self.handle, &mut change) })?;
        }
        if resized {
            self.width = width;
            self.height = height;
            self.pitch = 0;
        }
        self.fps = fps;
        Some(())
    }

    pub(super) fn encode(
        &mut self,
        planes: &Planes,
        pace: Pace,
        key: bool,
        bitrate: u32,
        fresh: bool,
    ) -> Option<(Vec<u8>, bool)> {
        if (planes.width, planes.height) != (self.width as usize, self.height as usize) {
            return None;
        }
        self.configure(self.width, self.height, bitrate, pace.frame_rate())?;
        if fresh {
            self.buffers.rotate_left(1);
        }
        let Buffers { input, output } = self.buffers[0];
        let ver = self.api.created_with;
        let key = key || self.pitch == 0;
        if fresh || self.pitch == 0 {
            let mut lock =
                params!(NV_ENC_LOCK_INPUT_BUFFER, ver.lock_input_buffer_ver(), inputBuffer: input);
            // SAFETY: Only this worker owns the buffer. The previous picture finished
            // synchronously. No reference to the mapped data escapes the lock.
            unsafe {
                check((self.api.nvEncLockInputBuffer)(self.handle, &mut lock))?;
                let rows = self.height.max(self.maximum.1) as usize;
                let copied = upload(planes, lock.bufferDataPtr.cast(), lock.pitch as usize, rows);
                check((self.api.nvEncUnlockInputBuffer)(self.handle, input))?;
                copied?;
            }
            self.pitch = lock.pitch;
        }
        let mut pic = params!(NV_ENC_PIC_PARAMS, ver.pic_params_ver(),
            inputWidth: self.width, inputHeight: self.height, inputPitch: self.pitch,
            frameIdx: self.frame as u32, inputTimeStamp: self.frame, inputDuration: 1,
            inputBuffer: input, outputBitstream: output,
            bufferFmt: FORMAT, pictureStruct: NV_ENC_PIC_STRUCT::FRAME,
        );
        if key {
            pic.encodePicFlags = NV_ENC_PIC_FLAG_FORCEIDR | NV_ENC_PIC_FLAG_OUTPUT_SPSPPS;
        }
        let mut lock =
            params!(NV_ENC_LOCK_BITSTREAM, ver.lock_bitstream_ver(), outputBitstream: output);
        // SAFETY: Both buffers belong to this encoder. With no B frames or lookahead,
        // each submission produces one picture. The blocking lock waits for completion.
        unsafe {
            check((self.api.nvEncEncodePicture)(self.handle, &mut pic))?;
            check((self.api.nvEncLockBitstream)(self.handle, &mut lock))?;
        }
        let idr = lock.pictureType == NV_ENC_PIC_TYPE::IDR;
        let data = lock.bitstreamBufferPtr.cast::<u8>();
        let size = lock.bitstreamSizeInBytes as usize;
        let frame = (!data.is_null()
            && size > 0
            && size <= stream::media::MOST_FRAME_BYTES
            && (!key || idr))
            .then(|| {
                // SAFETY: The lock exposes exactly this many initialized bytes until unlock.
                let bytes = unsafe { std::slice::from_raw_parts(data, size) };
                (bytes.to_vec(), idr)
            });
        // SAFETY: No borrowed bitstream data remains, including on invalid output.
        check(unsafe { (self.api.nvEncUnlockBitstream)(self.handle, output) })?;
        self.frame += 1;
        frame
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.fps != 0 {
            let mut end = params!(NV_ENC_PIC_PARAMS, self.api.created_with.pic_params_ver(),
                encodePicFlags: NV_ENC_PIC_FLAG_EOS);
            // SAFETY: Only an initialized session receives the terminal picture.
            unsafe { (self.api.nvEncEncodePicture)(self.handle, &mut end) };
        }
        // SAFETY: The context is still current. Release only successful allocations
        // and continue teardown even if the device has been lost.
        unsafe {
            for buffers in &self.buffers {
                if !buffers.output.is_null() {
                    (self.api.nvEncDestroyBitstreamBuffer)(self.handle, buffers.output);
                }
                if !buffers.input.is_null() {
                    (self.api.nvEncDestroyInputBuffer)(self.handle, buffers.input);
                }
            }
            (self.api.nvEncDestroyEncoder)(self.handle);
        }
    }
}

fn require<T: Copy + Eq>(
    wanted: T,
    count: impl FnOnce(&mut u32) -> NVENCSTATUS,
    read: impl FnOnce(*mut T, u32, &mut u32) -> NVENCSTATUS,
) -> Option<()> {
    let mut capacity = 0;
    check(count(&mut capacity))?;
    if !(1..=256).contains(&capacity) {
        return None;
    }
    let mut values = vec![wanted; capacity as usize];
    let mut used = 0;
    check(read(values.as_mut_ptr(), capacity, &mut used))?;
    values.get(..used as usize)?.contains(&wanted).then_some(())
}

fn check(status: NVENCSTATUS) -> Option<()> {
    (status == NVENCSTATUS::SUCCESS).then_some(())
}

fn rate(ver: NvencApiVersion, bitrate: u32, fps: u32) -> NV_ENC_RC_PARAMS {
    // One frame of VBV. Clear any preset lookahead when changing the rate as well.
    let buffer = bitrate.div_ceil(fps);
    let mut rate = params!(NV_ENC_RC_PARAMS, ver.rc_params_ver(),
        rateControlMode: NV_ENC_PARAMS_RC_MODE::CBR, averageBitRate: bitrate, maxBitRate: bitrate,
        vbvBufferSize: buffer, vbvInitialDelay: buffer,
    );
    rate.set_zeroReorderDelay(1);
    rate
}

// SAFETY: dest must point to a locked IYUV buffer with the given pitch and
// allocated row count. Resizing changes the visible area, not the plane offsets.
unsafe fn upload(planes: &Planes, dest: *mut u8, pitch: usize, rows: usize) -> Option<()> {
    if dest.is_null() || pitch < planes.width || rows < planes.height {
        return None;
    }
    let chroma = pitch.div_ceil(2);
    let u = pitch * rows;
    let v = u + chroma * (rows / 2);
    for (src, width, stride, mut offset) in [
        (&planes.luma, planes.width, pitch, 0),
        (&planes.blue, planes.width / 2, chroma, u),
        (&planes.red, planes.width / 2, chroma, v),
    ] {
        let step = if width == stride { src.len() } else { width };
        for row in src.chunks_exact(step) {
            // SAFETY: The visible rows fit the locked plane. The source vectors
            // are distinct from the driver allocation and the dimensions are even.
            unsafe { ptr::copy_nonoverlapping(row.as_ptr(), dest.add(offset), step) };
            offset += stride;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_must_be_returned_by_the_driver() {
        let one = |n: &mut u32| {
            *n = 1;
            NVENCSTATUS::SUCCESS
        };
        for returned in [0, 2] {
            assert!(
                require(FORMAT, one, |_, _, used| {
                    *used = returned;
                    NVENCSTATUS::SUCCESS
                })
                .is_none()
            );
        }
        assert!(
            require(FORMAT, one, |formats, capacity, used| {
                assert_eq!(capacity, 1);
                // SAFETY: require provided a slot for one input format.
                unsafe { *formats = NV_ENC_BUFFER_FORMAT::NV12 };
                *used = 1;
                NVENCSTATUS::SUCCESS
            })
            .is_none()
        );
    }

    #[test]
    #[ignore = "requires a Linux host with a CUDA driver and H.264 NVENC"]
    fn hardware_recovery_after_a_missing_picture_decodes_without_history() {
        use openh264::{decoder::Decoder, formats::YUVSource};

        let mut session = Session::open(320, 180, 8_000_000, Pace::Acting).unwrap();
        let mut planes = Planes::new(320, 180);
        planes.read(&[0, 0, 255, 255].repeat(320 * 180)).unwrap();
        let (first, key) = session
            .encode(&planes, Pace::Acting, false, 8_000_000, true)
            .unwrap();
        assert!(key);
        let mut decoder = Decoder::new().unwrap();
        let red = decoder.decode(&first).unwrap().unwrap();
        assert_eq!(red.dimensions(), (320, 180));
        assert!(red.v()[0] > 200 && red.u()[0] < 140);

        // Drop the blue picture. Ask for a refresh at the new pace and rate
        // without supplying another capture, as we do on an idle desktop.
        planes.read(&[255, 0, 0, 255].repeat(320 * 180)).unwrap();
        session
            .encode(&planes, Pace::Acting, false, 8_000_000, true)
            .unwrap();
        let (retry, key) = session
            .encode(&planes, Pace::Watching, true, 5_000_000, false)
            .unwrap();
        assert!(key);
        let mut viewer = Decoder::new().unwrap();
        let blue = viewer.decode(&retry).unwrap().unwrap();
        assert_eq!(blue.dimensions(), (320, 180));
        assert!(blue.u()[0] > 200 && blue.v()[0] < 140);

        if session.maximum != (0, 0) {
            for (w, h) in [(288, 160), (320, 180)] {
                assert!(session.resize(w, h, 5_000_000, Pace::Watching));
                let mut resized = Planes::new(w, h);
                resized.read(&[0, 0, 255, 255].repeat(w * h)).unwrap();
                let (frame, key) = session
                    .encode(&resized, Pace::Watching, false, 5_000_000, true)
                    .unwrap();
                assert!(key);
                let mut joined = Decoder::new().unwrap();
                let red = joined.decode(&frame).unwrap().unwrap();
                assert_eq!(red.dimensions(), (w, h));
                assert!(red.v()[0] > 200 && red.u()[0] < 140);
            }
        }
    }

    #[test]
    fn upload_respects_luma_and_chroma_padding() {
        let mut planes = Planes::new(4, 2);
        planes.luma = (1..=8).collect();
        planes.blue = vec![9, 10];
        planes.red = vec![11, 12];
        let mut buf = [0; 18];
        // SAFETY: The array fits two rows at pitch 6 and two chroma rows at pitch 3.
        unsafe {
            assert!(upload(&planes, buf.as_mut_ptr(), 3, 2).is_none());
            assert!(upload(&planes, buf.as_mut_ptr(), 6, 2).is_some());
            assert_eq!(
                buf,
                [1, 2, 3, 4, 0, 0, 5, 6, 7, 8, 0, 0, 9, 10, 0, 11, 12, 0]
            );
            assert!(upload(&planes, buf.as_mut_ptr(), 4, 2).is_some());
            assert_eq!(buf[..12], [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        }

        let mut larger = [0; 36];
        // SAFETY: Four rows of luma at pitch 6 and two rows of each chroma plane at pitch 3.
        unsafe {
            assert!(upload(&planes, larger.as_mut_ptr(), 6, 4).is_some());
        }
        assert_eq!(larger[..12], [1, 2, 3, 4, 0, 0, 5, 6, 7, 8, 0, 0]);
        assert_eq!(larger[12..24], [0; 12]);
        assert_eq!(larger[24..], [9, 10, 0, 0, 0, 0, 11, 12, 0, 0, 0, 0]);
    }

    #[test]
    fn one_picture_vbv_at_each_pace_with_no_lookahead() {
        for fps in [Pace::Acting.frame_rate(), Pace::Watching.frame_rate()] {
            let rc = rate(NvencApiVersion::V12_0, 5_000_000, fps);
            assert_eq!(rc.vbvBufferSize, 5_000_000u32.div_ceil(fps));
            assert_eq!(rc.vbvInitialDelay, rc.vbvBufferSize);
            assert_eq!(rc.zeroReorderDelay(), 1);
            assert_eq!(rc.enableLookahead(), 0);
        }
    }
}
