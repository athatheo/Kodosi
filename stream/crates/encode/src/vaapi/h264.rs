use std::ffi::c_int;

use super::{
    bits::Bits,
    session::{Frame, PACKED_SETS, PACKED_SLICE, Shape, packed},
    va::{
        self, Display, Id, NO_ID, OUT_OF_RANGE, PictureH264, PictureParametersH264, SequenceH264,
        SliceH264, Status,
    },
};
use crate::FRAME_RATE;

pub(super) const BLOCK: usize = 16;
const BLOCKS: (usize, usize) = (BLOCK, BLOCK);
const LOG2_FRAME_NUMBERS: u32 = 8;
const FRAME_NUMBERS: u32 = 1 << LOG2_FRAME_NUMBERS;
const INITIAL_QUANTIZER: u8 = 26;
/// Keyframes come only when asked for, but drivers want a period, and some divide by it.
const INTRA_PERIOD: u32 = 1 << 15;
const HIGH: u32 = 100;
const CONSTRAINED: u32 = 0b0000_1100;
const UNSPECIFIED_FORMAT: u32 = 5;
const BT709: u32 = 1;
const LONGEST_MOTION: usize = 15;
const SEQUENCE_SET: u8 = 0x67;
const PICTURE_SET: u8 = 0x68;
const IDR_SLICE: u8 = 0x65;
const SLICE: u8 = 0x61;
const SLICE_P: u8 = 0;
const SLICE_I: u8 = 2;
const SEQUENCE_FIELDS: u32 = 1 | (1 << 2) | (1 << 5) | ((LOG2_FRAME_NUMBERS - 4) << 6) | (2 << 10);
const USABILITY_FIELDS: u32 = (1 << 2) | (15 << 3) | (15 << 8) | (1 << 15);
const PICTURE_FIELDS: u32 = (1 << 1) | (1 << 3) | (1 << 8) | (1 << 9);

/// Low power first: Intel graphics encode faster in it, and newer ones only in it.
pub(super) fn entrypoint(display: &Display) -> Option<c_int> {
    let offered = display.entrypoints(va::H264_HIGH);
    [va::ENCODE_LOW_POWER, va::ENCODE]
        .into_iter()
        .find(|entrypoint| offered.contains(entrypoint))
        .filter(|entrypoint| packs_headers(display, va::H264_HIGH, *entrypoint))
}

pub(super) fn packs_headers(display: &Display, profile: c_int, entrypoint: c_int) -> bool {
    let headers = va::PACKED_SEQUENCE | va::PACKED_SLICE;
    display
        .attributes(
            profile,
            entrypoint,
            [
                va::ATTRIBUTE_FORMAT,
                va::ATTRIBUTE_RATE_CONTROL,
                va::ATTRIBUTE_PACKED_HEADERS,
            ],
        )
        .is_some_and(|[format, rate_control, packed]| {
            format & va::FORMAT_YUV420 != 0
                && rate_control & va::CONSTANT_QUANTIZER != 0
                && packed & headers == headers
        })
}

pub(super) struct Syntax {
    shape: Shape,
    sequence: Box<SequenceH264>,
    parameter_sets: Vec<u8>,
}

impl Syntax {
    pub(super) fn new(shape: Shape) -> Self {
        Self {
            shape,
            sequence: Box::new(sequence(shape)),
            parameter_sets: [sequence_set(shape), picture_set()].concat(),
        }
    }

    pub(super) fn buffers(
        &self,
        display: &Display,
        context: Id,
        frame: &Frame,
        buffers: &mut Vec<Id>,
    ) -> Result<(), Status> {
        let current = picture(frame.number, frame.current, 0);
        let previous = (!frame.key).then(|| {
            picture(
                frame.number.wrapping_sub(1),
                frame.previous,
                va::SHORT_TERM_REFERENCE,
            )
        });
        if frame.key {
            buffers.push(display.create_parameters(context, va::SEQUENCE, &*self.sequence)?);
        }
        let mut parameters = PictureParametersH264 {
            current,
            references: [PictureH264::NONE; 16],
            coded: frame.coded,
            frame_number: u16::try_from(current.frame_index).map_err(|_| OUT_OF_RANGE)?,
            initial_quantizer: INITIAL_QUANTIZER,
            fields: u32::from(frame.key) | PICTURE_FIELDS,
            ..PictureParametersH264::default()
        };
        if let Some(previous) = previous {
            parameters.references[0] = previous;
        }
        buffers.push(display.create_parameters(context, va::PICTURE, &parameters)?);
        if frame.key {
            let length = self.parameter_sets.len() * 8;
            packed(
                display,
                context,
                PACKED_SETS,
                &self.parameter_sets,
                length,
                buffers,
            )?;
        }
        let (header, length) = slice_header(frame, current.frame_index);
        packed(display, context, PACKED_SLICE, &header, length, buffers)?;
        let mut slice = SliceH264 {
            blocks: u32::try_from(blocks(self.shape)).map_err(|_| OUT_OF_RANGE)?,
            block_info: NO_ID,
            slice_type: if frame.key { SLICE_I } else { SLICE_P },
            idr_id: frame.idr,
            list0: [PictureH264::NONE; 32],
            list1: [PictureH264::NONE; 32],
            quantizer_delta: quantizer_delta(frame.quantizer),
            ..SliceH264::default()
        };
        if let Some(previous) = previous {
            slice.list0[0] = previous;
        }
        buffers.push(display.create_parameters(context, va::SLICE, &slice)?);
        Ok(())
    }
}

fn picture(number: u32, surface: Id, flags: u32) -> PictureH264 {
    let order = number.wrapping_mul(2).cast_signed();
    PictureH264 {
        surface,
        frame_index: number % FRAME_NUMBERS,
        flags,
        top_order: order,
        bottom_order: order,
        reserved: [0; 4],
    }
}

fn blocks(shape: Shape) -> usize {
    let (width, height) = shape.coded(BLOCKS);
    (width / BLOCK) * (height / BLOCK)
}

fn quantizer_delta(quantizer: u8) -> i8 {
    quantizer.cast_signed() - INITIAL_QUANTIZER.cast_signed()
}

fn sequence(shape: Shape) -> SequenceH264 {
    let (right, bottom) = shape.crop(BLOCKS);
    let (width, height) = shape.coded(BLOCKS);
    SequenceH264 {
        level: level(shape),
        intra_period: INTRA_PERIOD,
        idr_period: INTRA_PERIOD,
        ip_period: 1,
        reference_frames: 1,
        width_in_blocks: u16::try_from(width / BLOCK).unwrap_or(u16::MAX),
        height_in_blocks: u16::try_from(height / BLOCK).unwrap_or(u16::MAX),
        fields: SEQUENCE_FIELDS,
        cropping: u8::from(right > 0 || bottom > 0),
        crop_right: u32::try_from(right).unwrap_or_default(),
        crop_bottom: u32::try_from(bottom).unwrap_or_default(),
        vui_present: 1,
        vui_fields: USABILITY_FIELDS,
        ..SequenceH264::default()
    }
}

fn level(shape: Shape) -> u8 {
    const LEVELS: [(u8, usize, usize); 10] = [
        (31, 108_000, 3_600),
        (32, 216_000, 5_120),
        (40, 245_760, 8_192),
        (42, 522_240, 8_704),
        (50, 589_824, 22_080),
        (51, 983_040, 36_864),
        (52, 2_073_600, 36_864),
        (60, 4_177_920, 139_264),
        (61, 8_355_840, 139_264),
        (62, 16_711_680, 139_264),
    ];
    let blocks = blocks(shape);
    let (width, height) = shape.coded(BLOCKS);
    let side = width.max(height) / BLOCK;
    LEVELS
        .into_iter()
        .find(|(_, per_second, per_frame)| {
            blocks <= *per_frame
                && blocks * FRAME_RATE as usize <= *per_second
                && side * side <= 8 * per_frame
        })
        .map_or(62, |(level, ..)| level)
}

fn sequence_set(shape: Shape) -> Vec<u8> {
    let mut bits = Bits::default();
    bits.put(HIGH, 8);
    bits.put(CONSTRAINED, 8);
    bits.put(u32::from(level(shape)), 8);
    bits.number(0);
    bits.number(1);
    bits.number(0);
    bits.number(0);
    bits.flag(false);
    bits.flag(false);
    bits.number(LOG2_FRAME_NUMBERS as usize - 4);
    bits.number(2);
    bits.number(1);
    bits.flag(false);
    let (width, height) = shape.coded(BLOCKS);
    bits.number(width / BLOCK - 1);
    bits.number(height / BLOCK - 1);
    bits.flag(true);
    bits.flag(true);
    let (right, bottom) = shape.crop(BLOCKS);
    bits.flag(right > 0 || bottom > 0);
    if right > 0 || bottom > 0 {
        bits.number(0);
        bits.number(right);
        bits.number(0);
        bits.number(bottom);
    }
    bits.flag(true);
    write_usability(&mut bits);
    bits.ended(&[SEQUENCE_SET])
}

fn write_usability(bits: &mut Bits) {
    bits.flag(false);
    bits.flag(false);
    bits.flag(true);
    bits.put(UNSPECIFIED_FORMAT, 3);
    bits.flag(false);
    bits.flag(true);
    bits.put(BT709, 8);
    bits.put(BT709, 8);
    bits.put(BT709, 8);
    for _ in 0..5 {
        bits.flag(false);
    }
    bits.flag(true);
    bits.flag(true);
    bits.number(0);
    bits.number(0);
    bits.number(LONGEST_MOTION);
    bits.number(LONGEST_MOTION);
    bits.number(0);
    bits.number(1);
}

fn picture_set() -> Vec<u8> {
    let mut bits = Bits::default();
    bits.number(0);
    bits.number(0);
    bits.flag(true);
    bits.flag(false);
    bits.number(0);
    bits.number(0);
    bits.number(0);
    bits.flag(false);
    bits.put(0, 2);
    bits.number(0);
    bits.number(0);
    bits.number(0);
    bits.flag(true);
    bits.flag(false);
    bits.flag(false);
    bits.flag(true);
    bits.flag(false);
    bits.number(0);
    bits.ended(&[PICTURE_SET])
}

/// Mesa takes a slice's unit type only from a slice header written for it.
fn slice_header(frame: &Frame, frame_number: u32) -> (Vec<u8>, usize) {
    let mut bits = Bits::default();
    bits.number(0);
    bits.number(usize::from(if frame.key { SLICE_I } else { SLICE_P }));
    bits.number(0);
    bits.put(frame_number, LOG2_FRAME_NUMBERS);
    if frame.key {
        bits.number(usize::from(frame.idr));
        bits.flag(false);
        bits.flag(false);
    } else {
        bits.flag(false);
        bits.flag(false);
        bits.flag(false);
        bits.number(0);
    }
    bits.signed(quantizer_delta(frame.quantizer));
    bits.number(0);
    bits.number(0);
    bits.number(0);
    bits.unit(&[if frame.key { IDR_SLICE } else { SLICE }])
}
