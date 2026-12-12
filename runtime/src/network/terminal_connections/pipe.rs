use bytes::Bytes;
use tokio::sync::mpsc;

use super::{Result, invalid, wire};
use crate::canvas::MOST_PIPE_FRAME;

pub(super) fn parts(frame: Vec<u8>) -> impl Iterator<Item = (bool, Bytes)> {
    let mut frame = Bytes::from(frame);
    std::iter::from_fn(move || take_part(&mut frame))
}

pub(super) fn take_part(frame: &mut Bytes) -> Option<(bool, Bytes)> {
    if frame.is_empty() {
        return None;
    }
    let part = frame.split_to(frame.len().min(wire::PIPE_PART));
    Some((!frame.is_empty(), part))
}

pub(super) struct Incoming {
    pub(super) frames: mpsc::Sender<Vec<u8>>,
    filling: Vec<u8>,
}

impl Incoming {
    pub(super) fn new(frames: mpsc::Sender<Vec<u8>>) -> Self {
        Self {
            frames,
            filling: Vec::new(),
        }
    }

    // Keep the rest of the connection responsive. A closed or overloaded
    // consumer ends its own pipe without dropping a fragment from the middle.
    pub(super) fn accept(&mut self, part: Bytes, more: bool) -> Result<bool> {
        if part.len() > MOST_PIPE_FRAME - self.filling.len() {
            return Err(invalid("A document frame exceeds its bound."));
        }
        if more && self.frames.is_closed() {
            return Ok(false);
        }
        if self.filling.is_empty() {
            self.filling = part.into();
        } else {
            self.filling.extend_from_slice(&part);
        }
        Ok(more
            || self
                .frames
                .try_send(std::mem::take(&mut self.filling))
                .is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_share_the_outgoing_allocation_and_arrive_in_order() {
        let (send, mut read) = mpsc::channel(1);
        let mut incoming = Incoming::new(send);
        let size = wire::PIPE_PART;
        assert_eq!(parts(Vec::new()).count(), 0);
        for len in [1, size - 1, size, size + 1, size * 2, size * 2 + 11] {
            let frame: Vec<_> = (0..len).map(|n| (n % 251) as u8).collect();
            let expected = frame.clone();
            let start = frame.as_ptr();
            let mut offset = 0;
            for (more, part) in parts(frame) {
                assert_eq!(part.as_ptr(), start.wrapping_add(offset));
                assert_eq!(part.len(), size.min(len - offset));
                offset += part.len();
                assert_eq!(more, offset < len);
                assert!(incoming.accept(part, more).unwrap());
                if more {
                    assert!(read.try_recv().is_err());
                }
            }
            assert_eq!(read.try_recv().unwrap(), expected);
        }
    }

    #[test]
    fn a_single_part_transfers_ownership_without_a_copy() {
        let (send, mut read) = mpsc::channel(1);
        let mut incoming = Incoming::new(send);
        let part = Bytes::copy_from_slice(b"pointer");
        let start = part.as_ptr();
        assert!(incoming.accept(part, false).unwrap());
        let received = read.try_recv().unwrap();
        assert_eq!(received.as_ptr(), start);
        assert_eq!(received, b"pointer");
    }

    #[test]
    fn a_full_or_closed_pipe_stops_without_delivering_a_partial_message() {
        let (send, mut read) = mpsc::channel(1);
        let mut incoming = Incoming::new(send);
        let part = Bytes::from_static(b"one");
        assert!(incoming.accept(part.clone(), false).unwrap());
        assert!(incoming.accept(part.clone(), true).unwrap());
        assert!(!incoming.accept(part.clone(), false).unwrap());
        assert_eq!(read.try_recv().unwrap(), b"one");
        assert!(read.try_recv().is_err());
        drop(read);
        assert!(!incoming.accept(part, true).unwrap());
        assert!(incoming.filling.is_empty());
    }

    #[test]
    fn a_fragment_over_the_bound_is_rejected_before_it_is_appended() {
        let (send, mut read) = mpsc::channel(1);
        let mut incoming = Incoming::new(send);
        assert!(incoming.accept(Bytes::from_static(b"a"), true).unwrap());
        let too_much = Bytes::from(vec![0; MOST_PIPE_FRAME]);
        assert!(incoming.accept(too_much, false).is_err());
        assert_eq!(incoming.filling, b"a");
        assert!(read.try_recv().is_err());
    }
}
