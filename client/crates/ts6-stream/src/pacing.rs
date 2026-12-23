//! Paces the picture without ever holding the sound back.
//!
//! The library's pacer is one queue for everything. A keyframe is many times
//! a normal frame and takes a couple of hundred milliseconds to leave at the
//! allowed rate, and the sound behind it waited just as long: a cut at every
//! keyframe, two seconds apart, and at every new picture a viewer asked for.

use crate::peer::OPUS_PAYLOAD_TYPE;
use rtc::interceptor::{
    Attribute, Interceptor, PacerBuilder, PacerInterceptor, Packet, StreamInfo, TaggedPacket,
};
use rtc::sansio::Protocol;
use rtc::shared::error::Error;
use rtc::shared::marshal::MarshalSize;
use std::collections::VecDeque;
use std::time::Instant;

/// Most that leaves at once, as time at the allowed rate. The library's own
/// 100 ms fills the queue of a home router, and the call's voice waits in that
/// queue too. Longer than two ticks of a coarse system timer, so the rate is
/// still reached.
const BURST_SECONDS: f64 = 0.04;

/// The library's pacer for the picture, with a way past it for the sound.
/// Sits in `Slot::Pacer`.
pub struct SoundFirstPacer {
    inner: PacerInterceptor,
    sound: VecDeque<TaggedPacket>,
}

impl SoundFirstPacer {
    pub fn new(bits_per_second: f64) -> Self {
        Self {
            inner: PacerBuilder::new()
                .with_target_bitrate(bits_per_second)
                .with_burst_bits(bits_per_second * BURST_SECONDS)
                .build(),
            sound: VecDeque::new(),
        }
    }
}

impl Protocol<TaggedPacket, TaggedPacket, ()> for SoundFirstPacer {
    type Rout = TaggedPacket;
    type Wout = TaggedPacket;
    type Eout = ();
    type Error = Error;
    type Time = Instant;

    fn handle_read(&mut self, msg: TaggedPacket) -> Result<(), Self::Error> {
        let changed = msg.message.get(&Attribute::TargetBitrateChanged {
            bits_per_second: 0.0,
        });
        if let Some(Attribute::TargetBitrateChanged { bits_per_second }) = changed {
            // A chosen burst does not follow the rate by itself.
            let burst = bits_per_second * BURST_SECONDS;
            let pacer = self.inner.pacer_mut();
            *pacer = pacer.clone().with_burst_bits(burst);
        }
        self.inner.handle_read(msg)
    }

    fn poll_read(&mut self) -> Option<Self::Rout> {
        self.inner.poll_read()
    }

    fn handle_write(&mut self, msg: TaggedPacket) -> Result<(), Self::Error> {
        if let Packet::Rtp(rtp) = &msg.message.packet {
            if rtp.header.payload_type == OPUS_PAYLOAD_TYPE {
                // It still counts: the picture gives way by as much.
                let bits = (rtp.marshal_size() * 8) as f64;
                let pacer = self.inner.pacer_mut();
                pacer.refill(msg.now);
                pacer.consume(bits);
                self.sound.push_back(msg);
                return Ok(());
            }
        }
        self.inner.handle_write(msg)
    }

    fn poll_write(&mut self) -> Option<Self::Wout> {
        self.sound.pop_front().or_else(|| self.inner.poll_write())
    }

    fn handle_timeout(&mut self, now: Instant) -> Result<(), Self::Error> {
        self.inner.handle_timeout(now)
    }

    fn poll_timeout(&mut self) -> Option<Instant> {
        self.inner.poll_timeout()
    }
}

impl Interceptor for SoundFirstPacer {
    fn bind_local_stream(&mut self, info: &StreamInfo) {
        self.inner.bind_local_stream(info);
    }
    fn unbind_local_stream(&mut self, info: &StreamInfo) {
        self.inner.unbind_local_stream(info);
    }
    fn bind_remote_stream(&mut self, info: &StreamInfo) {
        self.inner.bind_remote_stream(info);
    }
    fn unbind_remote_stream(&mut self, info: &StreamInfo) {
        self.inner.unbind_remote_stream(info);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtc::interceptor::AttributedPacket;

    #[test]
    fn the_burst_stays_short_when_the_rate_changes() {
        let mut pacer = SoundFirstPacer::new(8_000_000.0);
        assert_eq!(pacer.inner.pacer().burst_bits(), 320_000.0);
        let estimate = Attribute::TargetBitrateChanged {
            bits_per_second: 2_000_000.0,
        };
        pacer
            .handle_read(TaggedPacket {
                now: Instant::now(),
                transport: Default::default(),
                message: AttributedPacket::new(Packet::Rtcp(Vec::new())).with(estimate),
            })
            .unwrap();
        assert_eq!(pacer.inner.pacer().target_bitrate(), 2_000_000.0);
        assert_eq!(pacer.inner.pacer().burst_bits(), 80_000.0);
    }
}
