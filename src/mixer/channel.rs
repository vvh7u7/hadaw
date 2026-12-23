use crate::dsp::smoothed_value::SmoothedValue;
use crate::tracks::TrackId;

const GAIN_SMOOTHING_MS: f32 = 20.0;
const MAX_GAIN: f32 = 2.0;

/// Audio parameters for one project track.
#[derive(Clone)]
pub struct MixerChannel {
    track_id: TrackId,
    gain: SmoothedValue,
}

impl MixerChannel {
    pub fn new(track_id: TrackId, sample_rate: f32) -> Result<Self, &'static str> {
        Ok(Self {
            track_id,
            gain: SmoothedValue::new(1.0, sample_rate, GAIN_SMOOTHING_MS)?,
        })
    }

    pub fn track_id(&self) -> TrackId {
        self.track_id
    }

    pub fn set_gain(&mut self, gain: f32) -> Result<(), &'static str> {
        if !gain.is_finite() {
            return Err("Channel gain must be finite");
        }

        self.gain.set_target(gain.clamp(0.0, MAX_GAIN))
    }

    pub fn gain(&self) -> f32 {
        self.gain.target()
    }

    pub fn is_gain_smoothing(&self) -> bool {
        self.gain.is_smoothing()
    }

    pub(crate) fn next_gain(&mut self) -> f32 {
        self.gain.next_value()
    }
}
