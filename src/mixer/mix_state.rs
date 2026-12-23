use crate::tracks::TrackId;

/// Playback state of a track used by the mixer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackMixState {
    pub track_id: TrackId,
    pub muted: bool,
    pub solo: bool,
}

impl TrackMixState {
    pub fn new(track_id: TrackId, muted: bool, solo: bool) -> Self {
        Self {
            track_id,
            muted,
            solo,
        }
    }
}
