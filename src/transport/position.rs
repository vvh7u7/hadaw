use crate::core::TimeSignature;

/// Number of ticks in one quarter note.
pub const TICKS_PER_QUARTER: u64 = 960;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MusicalPosition {
    /// One-based bar number.
    pub bar: u64,

    /// One-based beat number.
    pub beat: u32,

    /// Zero-based tick within the beat.
    pub tick: u32,
}

impl MusicalPosition {
    /// Converts absolute musical ticks into BAR.BEAT.TICK.
    pub fn from_ticks(
        absolute_ticks: u64,
        time_signature: TimeSignature,
    ) -> Result<Self, &'static str> {
        let time_signature =
            TimeSignature::new(time_signature.numerator, time_signature.denominator)?;

        let ticks_per_beat = TICKS_PER_QUARTER * 4 / time_signature.denominator as u64;

        let ticks_per_bar = ticks_per_beat * time_signature.numerator as u64;

        let bar = absolute_ticks / ticks_per_bar;
        let position_in_bar = absolute_ticks % ticks_per_bar;

        let beat = position_in_bar / ticks_per_beat;
        let tick = position_in_bar % ticks_per_beat;

        Ok(Self {
            bar: bar + 1,
            beat: beat as u32 + 1,
            tick: tick as u32,
        })
    }

    /// Converts BAR.BEAT.TICK into absolute musical ticks.
    pub fn to_ticks(self, time_signature: TimeSignature) -> Result<u64, &'static str> {
        let time_signature =
            TimeSignature::new(time_signature.numerator, time_signature.denominator)?;

        if self.bar == 0 || self.beat == 0 || self.beat > time_signature.numerator as u32 {
            return Err("Invalid musical position");
        }

        let ticks_per_beat = TICKS_PER_QUARTER * 4 / time_signature.denominator as u64;

        if self.tick as u64 >= ticks_per_beat {
            return Err("Tick is outside the beat");
        }

        let ticks_per_bar = ticks_per_beat * time_signature.numerator as u64;

        Ok((self.bar - 1) * ticks_per_bar
            + (self.beat as u64 - 1) * ticks_per_beat
            + self.tick as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_ticks_is_first_position() {
        let position = MusicalPosition::from_ticks(0, TimeSignature::default()).unwrap();

        assert_eq!(
            position,
            MusicalPosition {
                bar: 1,
                beat: 1,
                tick: 0,
            }
        );
    }

    #[test]
    fn converts_ticks_to_next_beat() {
        let position = MusicalPosition::from_ticks(960, TimeSignature::default()).unwrap();

        assert_eq!(
            position,
            MusicalPosition {
                bar: 1,
                beat: 2,
                tick: 0,
            }
        );
    }

    #[test]
    fn converts_ticks_to_next_bar() {
        let position = MusicalPosition::from_ticks(3840, TimeSignature::default()).unwrap();

        assert_eq!(
            position,
            MusicalPosition {
                bar: 2,
                beat: 1,
                tick: 0,
            }
        );
    }

    #[test]
    fn supports_eighth_note_beats() {
        let signature = TimeSignature::new(6, 8).unwrap();

        let position = MusicalPosition::from_ticks(480, signature).unwrap();

        assert_eq!(position.bar, 1);
        assert_eq!(position.beat, 2);
        assert_eq!(position.tick, 0);
    }

    #[test]
    fn position_round_trip() {
        let signature = TimeSignature::new(7, 8).unwrap();

        let original = MusicalPosition {
            bar: 12,
            beat: 5,
            tick: 123,
        };

        let ticks = original.to_ticks(signature).unwrap();

        let restored = MusicalPosition::from_ticks(ticks, signature).unwrap();

        assert_eq!(original, restored);
    }

    #[test]
    fn rejects_invalid_position() {
        let signature = TimeSignature::default();

        assert!(
            MusicalPosition {
                bar: 0,
                beat: 1,
                tick: 0,
            }
            .to_ticks(signature)
            .is_err()
        );

        assert!(
            MusicalPosition {
                bar: 1,
                beat: 5,
                tick: 0,
            }
            .to_ticks(signature)
            .is_err()
        );
    }
}
