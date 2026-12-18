//! Pure-Rust SLNP v1 3-lane mobile transport client (PRIMARY / INPUT / AUDIO).

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use mobile_wire::slnp::{CAP_DEFAULT_MOBILE, MAX_BODY_SIZE};
use mobile_wire::{DatagramHeader, DatagramKind, Lane};

/// Mobile-side SLNP datagram packetizer with strict per-lane sequence numbers.
pub struct SlnpPacketizer {
    started: Instant,
    seq_primary: AtomicU32,
    seq_input: AtomicU32,
    seq_audio: AtomicU32,
    msg_counter: AtomicU32,
}

impl SlnpPacketizer {
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            seq_primary: AtomicU32::new(1),
            seq_input: AtomicU32::new(1),
            seq_audio: AtomicU32::new(1),
            msg_counter: AtomicU32::new(1),
        }
    }

    pub fn build_hello(&self) -> Vec<u8> {
        let hdr = DatagramHeader {
            kind: DatagramKind::Hello,
            lane: Lane::Primary,
            flags: CAP_DEFAULT_MOBILE,
            sequence: 0,
            message_id: 0,
            fragment_index: 0,
            fragment_total: 1,
            timestamp_us: self.elapsed_us(),
        };
        hdr.serialize(&[])
    }

    pub fn packetize(&self, lane: Lane, payload: &[u8]) -> Vec<Vec<u8>> {
        let msg_id = self.msg_counter.fetch_add(1, Ordering::Relaxed);
        let chunks: Vec<&[u8]> = if payload.is_empty() {
            vec![&[]]
        } else {
            payload.chunks(MAX_BODY_SIZE).collect()
        };
        let total = chunks.len() as u16;
        let ts = self.elapsed_us();

        chunks
            .into_iter()
            .enumerate()
            .map(|(idx, chunk)| {
                let seq = self.next_seq(lane);
                let hdr = DatagramHeader {
                    kind: DatagramKind::Data,
                    lane,
                    flags: 0,
                    sequence: seq,
                    message_id: msg_id,
                    fragment_index: idx as u16,
                    fragment_total: total,
                    timestamp_us: ts,
                };
                hdr.serialize(chunk)
            })
            .collect()
    }

    fn next_seq(&self, lane: Lane) -> u32 {
        match lane {
            Lane::Primary => self.seq_primary.fetch_add(1, Ordering::Relaxed),
            Lane::Input => self.seq_input.fetch_add(1, Ordering::Relaxed),
            Lane::Audio => self.seq_audio.fetch_add(1, Ordering::Relaxed),
        }
    }

    fn elapsed_us(&self) -> u32 {
        (self.started.elapsed().as_micros() & 0xFFFF_FFFF) as u32
    }
}

impl Default for SlnpPacketizer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragments_large_message_cleanly() {
        let p = SlnpPacketizer::new();
        let data = vec![0xAB; MAX_BODY_SIZE * 2 + 17];
        let packets = p.packetize(Lane::Primary, &data);
        assert_eq!(packets.len(), 3);
        let (h0, b0) = DatagramHeader::parse(&packets[0]).unwrap();
        let (h2, b2) = DatagramHeader::parse(&packets[2]).unwrap();
        assert_eq!(h0.fragment_index, 0);
        assert_eq!(h0.fragment_total, 3);
        assert_eq!(b0.len(), MAX_BODY_SIZE);
        assert_eq!(h2.fragment_index, 2);
        assert_eq!(b2.len(), 17);
    }
}
