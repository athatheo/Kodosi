#[cfg(any(feature = "host", test))]
use flate2::{Compress, Compression, FlushCompress};
use flate2::{Decompress, FlushDecompress, Status};

use super::{Result, invalid};

// Live output has a fixed budget. A checkpoint can be much larger, so pack it
// with the streaming encoder below instead of allocating its worst-case size.
#[cfg(feature = "host")]
pub(super) fn pack_output(input: &[u8], output: &mut [u8]) -> Result<Option<usize>> {
    use libdeflater::{CompressionError, CompressionLvl, Compressor};
    use std::cell::RefCell;

    // Each call still produces an independent stream. Keep the large match
    // tables on workers that handle output instead of allocating them per frame.
    thread_local! {
        static OUTPUT: RefCell<Option<Compressor>> = const { RefCell::new(None) };
    }
    let level = CompressionLvl::new(4).map_err(|_| invalid("Invalid output compression level."))?;
    let result = OUTPUT.with_borrow_mut(|slot| {
        slot.get_or_insert_with(|| Compressor::new(level))
            .deflate_compress(input, output)
    });
    match result {
        Ok(size) => Ok(Some(size)),
        Err(CompressionError::InsufficientSpace) => Ok(None),
    }
}

#[cfg(any(feature = "host", test))]
pub(crate) fn pack(body: &[u8], level: u32) -> Result<Vec<u8>> {
    let mut stream = Compress::new(Compression::new(level), false);
    let mut packed = Vec::with_capacity(body.len() / 4 + 256);
    deflate(&mut stream, body, &mut packed)?;
    Ok(packed)
}

pub(crate) fn unpack(packed: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    inflate(&mut Decompress::new(false), packed, &mut output, limit)?;
    Ok(output)
}

fn consumed(before: u64, after: u64) -> Result<usize> {
    usize::try_from(after - before).map_err(|_| invalid("Terminal data is too large."))
}

#[cfg(any(feature = "host", test))]
fn deflate(stream: &mut Compress, mut input: &[u8], output: &mut Vec<u8>) -> Result<()> {
    loop {
        if output.len() == output.capacity() {
            output.reserve(output.len().max(256));
        }
        let before = stream.total_in();
        let status = stream
            .compress_vec(input, output, FlushCompress::Finish)
            .map_err(|_| invalid("Terminal data could not be packed."))?;
        input = &input[consumed(before, stream.total_in())?..];
        if status == Status::StreamEnd {
            return Ok(());
        }
    }
}

fn inflate(
    stream: &mut Decompress,
    mut input: &[u8],
    output: &mut Vec<u8>,
    limit: usize,
) -> Result<()> {
    let corrupt = || invalid("Remote terminal data could not be unpacked.");
    let room = limit.saturating_add(1);
    output.reserve_exact(input.len().saturating_mul(4).saturating_add(256).min(room));
    loop {
        if output.len() == output.capacity() {
            output.reserve_exact(output.len().max(256).min(room - output.len()));
        }
        let (before, produced) = (stream.total_in(), output.len());
        let status = stream
            .decompress_vec(input, output, FlushDecompress::Sync)
            .map_err(|_| corrupt())?;
        if output.len() > limit {
            return Err(invalid("Remote terminal data exceeds its bound."));
        }
        let used = consumed(before, stream.total_in())?;
        input = &input[used..];
        if status == Status::StreamEnd {
            return input.is_empty().ok_or_else(corrupt);
        }
        if input.is_empty() && output.len() < output.capacity() {
            return Err(corrupt());
        }
        if used == 0 && output.len() == produced && output.len() < output.capacity() {
            return Err(corrupt());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    proptest::proptest! {
        #[test]
        fn only_one_complete_stream_fits_its_unpacked_budget(
            pattern in proptest::collection::vec(proptest::num::u8::ANY, 1..256),
            repeats in 1..64usize,
            level in 0..=9u32,
            cut in proptest::num::usize::ANY,
        ) {
            let body = pattern.repeat(repeats);
            let mut packed = pack(&body, level).unwrap();
            assert_eq!(unpack(&packed, body.len()).unwrap(), body);
            assert!(unpack(&packed, body.len() - 1).is_err());
            assert!(unpack(&packed[..cut % packed.len()], body.len()).is_err());
            packed.push(0);
            assert!(unpack(&packed, body.len()).is_err());
        }
    }

    #[test]
    fn unpacked_data_cannot_exceed_its_bound_or_be_truncated() {
        let body = vec![b'x'; 1024 * 1024];
        let packed = pack(&body, 6).unwrap();
        assert!(packed.len() < 4096);
        assert_eq!(unpack(&packed, body.len()).unwrap(), body);
        assert!(unpack(&packed, body.len() - 1).is_err());
        assert!(unpack(&packed[..packed.len() - 1], body.len()).is_err());
    }
}
