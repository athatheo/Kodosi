#[derive(Default)]
pub(super) struct Bits {
    bytes: Vec<u8>,
    count: usize,
}

impl Bits {
    pub(super) fn put(&mut self, value: u32, width: u32) {
        for shift in (0..width).rev() {
            if self.count.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if (value >> shift) & 1 == 1
                && let Some(last) = self.bytes.last_mut()
            {
                *last |= 0x80 >> (self.count % 8);
            }
            self.count += 1;
        }
    }

    pub(super) fn flag(&mut self, on: bool) {
        self.put(u32::from(on), 1);
    }

    pub(super) fn number(&mut self, value: usize) {
        let coded = u32::try_from(value + 1).unwrap_or(u32::MAX);
        let width = coded.bit_width();
        self.put(0, width - 1);
        self.put(coded, width);
    }

    pub(super) fn signed(&mut self, value: i8) {
        let magnitude = usize::from(value.unsigned_abs());
        self.number(if value > 0 {
            2 * magnitude - 1
        } else {
            2 * magnitude
        });
    }

    pub(super) fn align(&mut self) {
        self.put(1, 1);
        self.count = self.bytes.len() * 8;
    }

    pub(super) fn unit(&self, header: &[u8]) -> (Vec<u8>, usize) {
        let mut unit = vec![0, 0, 0, 1];
        unit.extend(escape(header, &self.bytes));
        let unused = (8 - self.count % 8) % 8;
        let length = unit.len() * 8 - unused;
        (unit, length)
    }

    pub(super) fn ended(mut self, header: &[u8]) -> Vec<u8> {
        self.align();
        self.unit(header).0
    }
}

fn escape(header: &[u8], rbsp: &[u8]) -> Vec<u8> {
    let mut nal = header.to_vec();
    let mut zeros = 0;
    for &byte in rbsp {
        if zeros >= 2 && byte <= 3 {
            nal.push(3);
            zeros = 0;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        nal.push(byte);
    }
    nal
}

#[cfg(test)]
mod tests {
    use super::escape;

    #[test]
    fn the_bytes_that_would_look_like_a_start_code_get_an_escape() {
        assert_eq!(
            escape(&[0x67], &[0x42, 0, 0, 0, 1, 0, 0, 3]),
            [0x67, 0x42, 0, 0, 3, 0, 1, 0, 0, 3, 3]
        );
    }
}
