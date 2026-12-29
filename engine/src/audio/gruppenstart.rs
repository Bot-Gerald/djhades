//! Ein besitzfreier Start an der gemeinsamen Geräte-Uhr.
use std::sync::atomic::{AtomicU16, AtomicU32, AtomicU64, Ordering};

/// Ein Schreiber im Callback, begrenzter Leser im Steuerpfad.
#[derive(Debug, Default)]
pub struct GroupTelemetry {
    sequence: AtomicU64,
    request: AtomicU32,
    mask: AtomicU16,
    frame: AtomicU64,
    result: AtomicU32,
    through_frame: AtomicU64,
    positions: [AtomicU64; crate::deck::MAX_KANAELE],
    playing: AtomicU16,
    underruns: AtomicU64,
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupReceipt {
    pub request: u32,
    pub mask: u16,
    pub device_frame: u64,
    /// 1: angewendet, 2: neuerer Halt, 3: Quelle/Loop nicht bereit.
    pub result: u32,
    pub through_frame: u64,
    pub positions: [u64; crate::deck::MAX_KANAELE],
    pub playing: u16,
    pub underruns: u64,
}

impl GroupTelemetry {
    pub(super) fn publish(&self, request: u32, mask: u16, frame: u64, result: u32) {
        self.sequence.fetch_add(1, Ordering::AcqRel);
        self.request.store(request, Ordering::Relaxed);
        self.mask.store(mask, Ordering::Relaxed);
        self.frame.store(frame, Ordering::Relaxed);
        self.result.store(result, Ordering::Relaxed);
        self.through_frame.store(frame, Ordering::Relaxed);
        self.playing.store(0, Ordering::Relaxed);
        self.underruns.store(0, Ordering::Relaxed);
        for position in &self.positions {
            position.store(0, Ordering::Relaxed);
        }
        self.sequence.fetch_add(1, Ordering::Release);
    }

    pub(super) fn progress(
        &self,
        frame: u64,
        positions: [u64; crate::deck::MAX_KANAELE],
        playing: u16,
        underruns: u64,
    ) {
        self.sequence.fetch_add(1, Ordering::AcqRel);
        self.through_frame.store(frame, Ordering::Relaxed);
        self.playing.store(playing, Ordering::Relaxed);
        self.underruns.store(underruns, Ordering::Relaxed);
        for (target, position) in self.positions.iter().zip(positions) {
            target.store(position, Ordering::Relaxed);
        }
        self.sequence.fetch_add(1, Ordering::Release);
    }

    pub fn read(&self) -> Option<GroupReceipt> {
        let before = self.sequence.load(Ordering::Acquire);
        if before & 1 != 0 || before == 0 {
            return None;
        }
        let receipt = GroupReceipt {
            request: self.request.load(Ordering::Relaxed),
            mask: self.mask.load(Ordering::Relaxed),
            device_frame: self.frame.load(Ordering::Relaxed),
            result: self.result.load(Ordering::Relaxed),
            through_frame: self.through_frame.load(Ordering::Relaxed),
            positions: std::array::from_fn(|i| self.positions[i].load(Ordering::Relaxed)),
            playing: self.playing.load(Ordering::Relaxed),
            underruns: self.underruns.load(Ordering::Relaxed),
        };
        std::sync::atomic::fence(Ordering::Acquire);
        (before == self.sequence.load(Ordering::Relaxed)).then_some(receipt)
    }
}
