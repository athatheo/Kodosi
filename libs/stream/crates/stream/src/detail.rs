//! Selkies' still-picture messages. Resets and clears travel inside the
//! corresponding video frame; a late PNG must never cover a newer edit.

use bytes::{BufMut, Bytes, BytesMut};

pub const MESSAGE: u8 = 8;
const TILE: u8 = 0;
const CLEAR: u8 = 1;
const RESET: u8 = 2;
// Local display instruction only. Peer packets cannot supply their own clip.
const CLIPPED: u8 = 3;
const HEADER: usize = 10;
const RECT: usize = 8;
pub const MAX_TILE_PIXELS: usize = 65_536;
pub const MAX_PIXELS: usize = 4096 * 2304;
const MAX_PACKET: usize = 256 * 1024;
pub const MAX_REFRESH: usize = 4 * 1024 * 1024;
pub const MAX_TILES: usize = 1024;
pub const BLOCK: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update(Bytes);

impl Update {
    pub fn decode(bytes: Bytes) -> Option<Self> {
        if bytes.len() > MAX_PACKET || *bytes.first()? != MESSAGE {
            return None;
        }
        let body = bytes.get(HEADER..)?;
        let number = |pair: &[u8]| usize::from(u16::from_be_bytes([pair[0], pair[1]]));
        let width = number(&bytes[6..]);
        let height = number(&bytes[8..]);
        if !(1..=MAX_PIXELS).contains(&(width * height)) || width.max(height) > 4096 {
            return None;
        }
        let rectangle = |rect: &[u8]| {
            let (x, y) = (number(rect), number(&rect[2..]));
            let (w, h) = (number(&rect[4..]), number(&rect[6..]));
            (w > 0 && h > 0 && x + w <= width && y + h <= height).then_some((w, h))
        };
        match bytes[1] {
            RESET if body.is_empty() => {}
            CLEAR if body.len() <= 256 * RECT && body.len().is_multiple_of(RECT) => {
                for rect in body.chunks_exact(RECT) {
                    rectangle(rect)?;
                }
            }
            TILE => {
                let (w, h) = rectangle(body.get(..RECT)?)?;
                let png = body.get(RECT..)?;
                if w * h > MAX_TILE_PIXELS
                    || !png.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
                    || png.get(16..20)? != u32::try_from(w).ok()?.to_be_bytes()
                    || png.get(20..24)? != u32::try_from(h).ok()?.to_be_bytes()
                {
                    return None;
                }
            }
            _ => return None,
        }
        Some(Self(bytes))
    }

    fn header(kind: u8, stamp: u32, size: [u16; 2], room: usize) -> BytesMut {
        let mut data = BytesMut::with_capacity(HEADER + room);
        data.put_u8(MESSAGE);
        data.put_u8(kind);
        data.put_u32(stamp);
        data.put_u16(size[0]);
        data.put_u16(size[1]);
        data
    }

    pub fn reset(stamp: u32, size: [u16; 2]) -> Self {
        Self(Self::header(RESET, stamp, size, 0).freeze())
    }

    pub fn clear(stamp: u32, size: [u16; 2], rects: &[[u16; 4]]) -> Self {
        let mut data = Self::header(CLEAR, stamp, size, rects.len() * RECT);
        for &value in rects.iter().flatten() {
            data.put_u16(value);
        }
        Self(data.freeze())
    }

    pub fn tile(stamp: u32, size: [u16; 2], rect: [u16; 4], png: &[u8]) -> Option<Self> {
        let mut data = Self::header(TILE, stamp, size, RECT + png.len());
        for value in rect {
            data.put_u16(value);
        }
        data.put_slice(png);
        Self::decode(data.freeze())
    }

    pub fn is_tile(&self) -> bool {
        self.0[1] == TILE
    }

    fn stamp(&self) -> u32 {
        u32::from_be_bytes([self.0[2], self.0[3], self.0[4], self.0[5]])
    }

    fn size(&self) -> [usize; 2] {
        [6, 8].map(|i| usize::from(u16::from_be_bytes([self.0[i], self.0[i + 1]])))
    }

    fn rectangles(&self) -> impl Iterator<Item = [usize; 4]> {
        self.0[HEADER..]
            .chunks_exact(RECT)
            .take(if self.is_tile() { 1 } else { 256 })
            .map(|rect| {
                [0, 2, 4, 6].map(|i| usize::from(u16::from_be_bytes([rect[i], rect[i + 1]])))
            })
    }

    pub fn receipt(&self) -> Option<[u32; 2]> {
        self.is_tile().then(|| {
            [
                self.stamp(),
                u32::from_be_bytes([self.0[10], self.0[11], self.0[12], self.0[13]]),
            ]
        })
    }

    pub(crate) fn keeps(&self, tile: &Self) -> bool {
        let Some([x, y, w, h]) = tile.rectangles().next() else {
            return false;
        };
        self.0[1] == CLEAR
            && self.size() == tile.size()
            && !self
                .rectangles()
                .any(|[a, b, c, d]| a <= x && b <= y && a + c >= x + w && b + d >= y + h)
    }

    pub fn bytes(&self) -> &Bytes {
        &self.0
    }

    pub fn write(&self, buffer: &mut impl BufMut) {
        buffer.put_u32(u32::try_from(self.0.len()).unwrap_or_default());
        buffer.put_slice(&self.0);
    }

    pub fn read(data: &mut Bytes) -> Option<Self> {
        let length = usize::try_from(u32::from_be_bytes(data.get(..4)?.try_into().ok()?)).ok()?;
        let end = 4_usize
            .checked_add(length)
            .filter(|end| *end <= data.len())?;
        Self::decode(data.split_to(end).slice(4..))
    }
}

// Video can overtake a tile on the reliable channel. A late tile can
// restore the rest of a line without painting over the word just typed.
#[derive(Debug)]
pub struct Coverage {
    size: [usize; 2],
    latest: u32,
    cleared: Vec<u32>,
}

impl Coverage {
    pub const fn empty() -> Self {
        Self {
            size: [0; 2],
            latest: 0,
            cleared: Vec::new(),
        }
    }

    pub fn show(&mut self, update: Option<&Update>) {
        let Some(update) = update else {
            self.size = [0; 2];
            return;
        };
        self.latest = update.stamp();
        let [width, height] = update.size();
        let columns = width.div_ceil(BLOCK);
        if self.size != [width, height] || update.0[1] == RESET {
            self.size = [width, height];
            self.cleared
                .resize(columns * height.div_ceil(BLOCK), self.latest);
            self.cleared.fill(self.latest);
        } else {
            for rect in update.rectangles() {
                for row in rows(columns, rect) {
                    self.cleared[row].fill(self.latest);
                }
            }
        }
    }

    pub fn reached(&self, tile: &Update) -> bool {
        self.size != [0; 2] && crate::flow::precedes(tile.stamp(), self.latest)
    }

    pub fn display(&self, tile: &Update) -> Option<Bytes> {
        if !tile.is_tile() || self.size != tile.size() || !self.reached(tile) {
            return None;
        }
        let rect @ [x, y, w, h] = tile.rectangles().next()?;
        let cols = self.size[0].div_ceil(BLOCK);
        let current = |&at: &u32| crate::flow::precedes(at, tile.stamp());
        if rows(cols, rect).all(|row| self.cleared[row].iter().all(current)) {
            return Some(tile.0.clone());
        }

        let mut clips = BytesMut::new();
        for row in rows(cols, rect) {
            let top = row.start / cols * BLOCK;
            let blocks = &self.cleared[row];
            let mut col = 0;
            while let Some(start) = blocks[col..].iter().position(current) {
                col += start;
                let left = (x / BLOCK + col) * BLOCK;
                let count = blocks[col..].iter().take_while(|at| current(at)).count();
                let right = (left + count * BLOCK).min(x + w);
                let bottom = (top + BLOCK).min(y + h);
                for n in [
                    left.saturating_sub(x),
                    top.saturating_sub(y),
                    right - left.max(x),
                    bottom - top.max(y),
                ] {
                    clips.put_u16(u16::try_from(n).ok()?);
                }
                col += count;
            }
        }
        if clips.is_empty() {
            return None;
        }
        let mut data = BytesMut::with_capacity(tile.0.len() + 2 + clips.len());
        data.put_u8(MESSAGE);
        data.put_u8(CLIPPED);
        data.put_slice(&tile.0[2..HEADER + RECT]);
        data.put_u16(u16::try_from(clips.len() / RECT).ok()?);
        data.put_slice(&clips);
        data.put_slice(&tile.0[HEADER + RECT..]);
        Some(data.freeze())
    }
}

fn rows(columns: usize, [x, y, w, h]: [usize; 4]) -> impl Iterator<Item = std::ops::Range<usize>> {
    (y / BLOCK..(y + h).div_ceil(BLOCK)).map(move |row| {
        let start = row * columns;
        start + x / BLOCK..start + (x + w).div_ceil(BLOCK)
    })
}
