use std::f32::consts::TAU;

use super::{
    AudioProcessor, Device, DeviceInfo, DeviceKind, MidiEvent, ParameterId, ParameterInfo,
    ParameterKind, ParameterValue, ProcessContext, ProcessSpec,
};

pub const SYNTH_WAVEFORM: ParameterId = ParameterId(100);
pub const SYNTH_TRANSPOSE: ParameterId = ParameterId(101);
pub const SYNTH_VOLUME: ParameterId = ParameterId(102);
pub const SYNTH_ATTACK: ParameterId = ParameterId(103);
pub const SYNTH_DECAY: ParameterId = ParameterId(104);
pub const SYNTH_SUSTAIN: ParameterId = ParameterId(105);
pub const SYNTH_RELEASE: ParameterId = ParameterId(106);
pub const MAX_VOICES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnvelopeStage {
    Off,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    active: bool,
    note: u8,
    velocity: f32,
    phase: f32,
    envelope: f32,
    release_step: f32,
    stage: EnvelopeStage,
    age: u64,
}

impl Voice {
    const fn new() -> Self {
        Self {
            active: false,
            note: 0,
            velocity: 0.0,
            phase: 0.0,
            envelope: 0.0,
            release_step: 0.0,
            stage: EnvelopeStage::Off,
            age: 0,
        }
    }
}

/// Fixed-polyphony MIDI instrument with a basic ADSR envelope.
#[derive(Clone)]
pub struct PolySynthDevice {
    info: DeviceInfo,
    parameters: Vec<ParameterInfo>,
    voices: Vec<Voice>,
    sample_rate: f32,
    waveform: usize,
    transpose: f32,
    volume: f32,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    age: u64,
}

impl PolySynthDevice {
    pub fn new() -> Self {
        Self {
            info: DeviceInfo::new("Poly Synth", "HaDAW", DeviceKind::Instrument),
            parameters: vec![
                ParameterInfo::new(
                    SYNTH_WAVEFORM,
                    "Waveform",
                    ParameterKind::Choice {
                        options: vec![
                            "Sine".into(),
                            "Saw".into(),
                            "Square".into(),
                            "Triangle".into(),
                        ],
                        default: 0,
                    },
                ),
                float_param(SYNTH_TRANSPOSE, "Transpose", -24.0, 24.0, 0.0, "st"),
                float_param(SYNTH_VOLUME, "Volume", 0.0, 1.0, 0.2, ""),
                float_param(SYNTH_ATTACK, "Attack", 0.0, 5.0, 0.01, "s"),
                float_param(SYNTH_DECAY, "Decay", 0.0, 5.0, 0.12, "s"),
                float_param(SYNTH_SUSTAIN, "Sustain", 0.0, 1.0, 0.7, ""),
                float_param(SYNTH_RELEASE, "Release", 0.0, 10.0, 0.25, "s"),
            ],
            voices: vec![Voice::new(); MAX_VOICES],
            sample_rate: 48_000.0,
            waveform: 0,
            transpose: 0.0,
            volume: 0.2,
            attack: 0.01,
            decay: 0.12,
            sustain: 0.7,
            release: 0.25,
            age: 0,
        }
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|voice| voice.active).count()
    }

    pub fn frequency_for_note(note: u8, transpose: f32) -> f32 {
        440.0 * 2.0_f32.powf((note as f32 - 69.0 + transpose) / 12.0)
    }

    fn note_on(&mut self, note: u8, velocity: u8) {
        if velocity == 0 {
            self.note_off(note);
            return;
        }
        self.age = self.age.wrapping_add(1);
        let index = self
            .voices
            .iter()
            .position(|voice| !voice.active)
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, voice)| voice.age)
                    .map(|(index, _)| index)
                    .unwrap_or(0)
            });
        let voice = &mut self.voices[index];
        voice.active = true;
        voice.note = note;
        voice.velocity = velocity as f32 / 127.0;
        voice.phase = 0.0;
        voice.envelope = 0.0;
        voice.release_step = 0.0;
        voice.stage = if self.attack == 0.0 {
            voice.envelope = 1.0;
            if self.decay == 0.0 {
                voice.envelope = self.sustain;
                EnvelopeStage::Sustain
            } else {
                EnvelopeStage::Decay
            }
        } else {
            EnvelopeStage::Attack
        };
        voice.age = self.age;
    }

    fn note_off(&mut self, note: u8) {
        let release = self.release;
        let sample_rate = self.sample_rate;
        for voice in &mut self.voices {
            if voice.active && voice.note == note && voice.stage != EnvelopeStage::Release {
                Self::begin_release(voice, release, sample_rate);
            }
        }
    }

    fn begin_release(voice: &mut Voice, release: f32, sample_rate: f32) {
        if release == 0.0 {
            *voice = Voice::new();
        } else {
            voice.release_step = voice.envelope / (release * sample_rate);
            voice.stage = EnvelopeStage::Release;
        }
    }

    fn next_envelope(
        voice: &mut Voice,
        attack: f32,
        decay: f32,
        sustain: f32,
        sample_rate: f32,
    ) -> f32 {
        match voice.stage {
            EnvelopeStage::Off => return 0.0,
            EnvelopeStage::Attack => {
                voice.envelope += 1.0 / (attack * sample_rate);
                if voice.envelope >= 1.0 {
                    voice.envelope = 1.0;
                    voice.stage = if decay == 0.0 {
                        voice.envelope = sustain;
                        EnvelopeStage::Sustain
                    } else {
                        EnvelopeStage::Decay
                    };
                }
            }
            EnvelopeStage::Decay => {
                voice.envelope -= (1.0 - sustain) / (decay * sample_rate);
                if voice.envelope <= sustain {
                    voice.envelope = sustain;
                    voice.stage = EnvelopeStage::Sustain;
                }
            }
            EnvelopeStage::Sustain => voice.envelope = sustain,
            EnvelopeStage::Release => {
                voice.envelope -= voice.release_step;
                if voice.envelope <= 0.0 {
                    *voice = Voice::new();
                    return 0.0;
                }
            }
        }
        voice.envelope
    }

    fn waveform_sample(waveform: usize, phase: f32) -> f32 {
        match waveform {
            0 => (phase * TAU).sin(),
            1 => 2.0 * phase - 1.0,
            2 => {
                if phase < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            _ => 1.0 - 4.0 * (phase - 0.5).abs(),
        }
    }
}

fn float_param(
    id: ParameterId,
    name: &str,
    min: f32,
    max: f32,
    default: f32,
    unit: &str,
) -> ParameterInfo {
    ParameterInfo::new(
        id,
        name,
        ParameterKind::Float {
            min,
            max,
            default,
            unit: (!unit.is_empty()).then(|| unit.to_owned()),
        },
    )
}

impl Default for PolySynthDevice {
    fn default() -> Self {
        Self::new()
    }
}

impl Device for PolySynthDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn parameters(&self) -> &[ParameterInfo] {
        &self.parameters
    }

    fn get_parameter(&self, id: ParameterId) -> Option<ParameterValue> {
        Some(match id {
            SYNTH_WAVEFORM => ParameterValue::Choice(self.waveform),
            SYNTH_TRANSPOSE => ParameterValue::Float(self.transpose),
            SYNTH_VOLUME => ParameterValue::Float(self.volume),
            SYNTH_ATTACK => ParameterValue::Float(self.attack),
            SYNTH_DECAY => ParameterValue::Float(self.decay),
            SYNTH_SUSTAIN => ParameterValue::Float(self.sustain),
            SYNTH_RELEASE => ParameterValue::Float(self.release),
            _ => return None,
        })
    }

    fn set_parameter(
        &mut self,
        id: ParameterId,
        value: ParameterValue,
    ) -> Result<(), &'static str> {
        self.parameters
            .iter()
            .find(|parameter| parameter.id == id)
            .ok_or("Unknown parameter")?
            .validate_value(&value)?;
        match (id, value) {
            (SYNTH_WAVEFORM, ParameterValue::Choice(value)) => self.waveform = value,
            (SYNTH_TRANSPOSE, ParameterValue::Float(value)) => self.transpose = value,
            (SYNTH_VOLUME, ParameterValue::Float(value)) => self.volume = value,
            (SYNTH_ATTACK, ParameterValue::Float(value)) => self.attack = value,
            (SYNTH_DECAY, ParameterValue::Float(value)) => self.decay = value,
            (SYNTH_SUSTAIN, ParameterValue::Float(value)) => self.sustain = value,
            (SYNTH_RELEASE, ParameterValue::Float(value)) => self.release = value,
            _ => return Err("Parameter value type mismatch"),
        }
        Ok(())
    }

    fn clone_box(&self) -> Option<Box<dyn Device>> {
        Some(Box::new(self.clone()))
    }

    fn handle_midi(&mut self, event: MidiEvent) -> bool {
        match event {
            MidiEvent::NoteOn { note, velocity } => self.note_on(note, velocity),
            MidiEvent::NoteOff { note } => self.note_off(note),
            MidiEvent::AllNotesOff => {
                let release = self.release;
                let sample_rate = self.sample_rate;
                for voice in &mut self.voices {
                    if voice.active {
                        Self::begin_release(voice, release, sample_rate);
                    }
                }
            }
        }
        true
    }
}

impl AudioProcessor for PolySynthDevice {
    fn prepare(&mut self, spec: ProcessSpec) -> Result<(), &'static str> {
        spec.validate()?;
        self.sample_rate = spec.sample_rate;
        Ok(())
    }

    fn process(&mut self, buffer: &mut [f32], context: &ProcessContext) {
        if context.channels == 0 {
            return;
        }
        let attack = self.attack;
        let decay = self.decay;
        let sustain = self.sustain;
        let transpose = self.transpose;
        let sample_rate = self.sample_rate;
        let volume = self.volume;
        let waveform = self.waveform;
        for frame in buffer.chunks_mut(context.channels) {
            let mut sample = 0.0;
            for voice in &mut self.voices {
                if !voice.active {
                    continue;
                }
                let envelope = Self::next_envelope(voice, attack, decay, sustain, sample_rate);
                if !voice.active {
                    continue;
                }
                let frequency = Self::frequency_for_note(voice.note, transpose);
                sample += Self::waveform_sample(waveform, voice.phase) * envelope * voice.velocity;
                voice.phase = (voice.phase + frequency / sample_rate).fract();
            }
            sample *= volume;
            for channel in frame {
                *channel = sample;
            }
        }
    }

    fn reset(&mut self) {
        self.voices.fill(Voice::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth() -> PolySynthDevice {
        let mut synth = PolySynthDevice::new();
        synth
            .prepare(ProcessSpec {
                sample_rate: 1000.0,
                channels: 1,
                max_block_size: 128,
            })
            .unwrap();
        synth
    }

    #[test]
    fn midi_note_frequency_is_correct() {
        assert!((PolySynthDevice::frequency_for_note(69, 0.0) - 440.0).abs() < 0.001);
        assert!((PolySynthDevice::frequency_for_note(60, 0.0) - 261.6256).abs() < 0.01);
    }

    #[test]
    fn note_on_allocates_voice_and_note_off_releases_it() {
        let mut synth = synth();
        synth.handle_midi(MidiEvent::NoteOn {
            note: 60,
            velocity: 100,
        });
        assert_eq!(synth.active_voice_count(), 1);
        synth.handle_midi(MidiEvent::NoteOff { note: 60 });
        assert_eq!(synth.voices[0].stage, EnvelopeStage::Release);
    }

    #[test]
    fn velocity_changes_generated_level() {
        let mut quiet = synth();
        let mut loud = synth();
        quiet
            .set_parameter(SYNTH_ATTACK, ParameterValue::Float(0.0))
            .unwrap();
        loud.set_parameter(SYNTH_ATTACK, ParameterValue::Float(0.0))
            .unwrap();
        quiet.handle_midi(MidiEvent::NoteOn {
            note: 69,
            velocity: 32,
        });
        loud.handle_midi(MidiEvent::NoteOn {
            note: 69,
            velocity: 127,
        });
        let mut a = [0.0; 8];
        let mut b = [0.0; 8];
        quiet.process(
            &mut a,
            &ProcessContext {
                sample_rate: 1000.0,
                channels: 1,
            },
        );
        loud.process(
            &mut b,
            &ProcessContext {
                sample_rate: 1000.0,
                channels: 1,
            },
        );
        assert!(b.iter().map(|x| x.abs()).sum::<f32>() > a.iter().map(|x| x.abs()).sum::<f32>());
    }

    #[test]
    fn attack_decay_sustain_and_release_advance() {
        let mut synth = synth();
        synth
            .set_parameter(SYNTH_ATTACK, ParameterValue::Float(0.01))
            .unwrap();
        synth
            .set_parameter(SYNTH_DECAY, ParameterValue::Float(0.02))
            .unwrap();
        synth
            .set_parameter(SYNTH_SUSTAIN, ParameterValue::Float(0.5))
            .unwrap();
        synth.handle_midi(MidiEvent::NoteOn {
            note: 60,
            velocity: 100,
        });
        let mut buffer = [0.0; 40];
        synth.process(
            &mut buffer,
            &ProcessContext {
                sample_rate: 1000.0,
                channels: 1,
            },
        );
        assert_eq!(synth.voices[0].stage, EnvelopeStage::Sustain);
        assert!((synth.voices[0].envelope - 0.5).abs() < 0.001);
        synth.handle_midi(MidiEvent::NoteOff { note: 60 });
        let mut release = [0.0; 500];
        synth.process(
            &mut release,
            &ProcessContext {
                sample_rate: 1000.0,
                channels: 1,
            },
        );
        assert_eq!(synth.active_voice_count(), 0);
    }

    #[test]
    fn voice_count_is_bounded_and_oldest_voice_is_stolen() {
        let mut synth = synth();
        for note in 0..=MAX_VOICES as u8 {
            synth.handle_midi(MidiEvent::NoteOn {
                note,
                velocity: 100,
            });
        }
        assert_eq!(synth.active_voice_count(), MAX_VOICES);
        assert!(
            !synth
                .voices
                .iter()
                .any(|voice| voice.active && voice.note == 0)
        );
        assert!(
            synth
                .voices
                .iter()
                .any(|voice| voice.active && voice.note == MAX_VOICES as u8)
        );
    }

    #[test]
    fn all_notes_off_releases_active_voices() {
        let mut synth = synth();
        synth.handle_midi(MidiEvent::NoteOn {
            note: 60,
            velocity: 100,
        });
        synth.handle_midi(MidiEvent::AllNotesOff);
        assert_eq!(synth.voices[0].stage, EnvelopeStage::Release);
    }

    #[test]
    fn waveforms_produce_distinct_samples() {
        let mut synth = synth();
        synth
            .set_parameter(SYNTH_ATTACK, ParameterValue::Float(0.0))
            .unwrap();
        synth
            .set_parameter(SYNTH_WAVEFORM, ParameterValue::Choice(1))
            .unwrap();
        synth.handle_midi(MidiEvent::NoteOn {
            note: 60,
            velocity: 100,
        });
        let mut saw = [0.0; 8];
        synth.process(
            &mut saw,
            &ProcessContext {
                sample_rate: 1000.0,
                channels: 1,
            },
        );
        synth.reset();
        synth
            .set_parameter(SYNTH_WAVEFORM, ParameterValue::Choice(2))
            .unwrap();
        synth.handle_midi(MidiEvent::NoteOn {
            note: 60,
            velocity: 100,
        });
        let mut square = [0.0; 8];
        synth.process(
            &mut square,
            &ProcessContext {
                sample_rate: 1000.0,
                channels: 1,
            },
        );
        assert_ne!(saw, square);
    }

    #[test]
    fn multiple_notes_sound_at_once() {
        let mut synth = synth();
        synth.handle_midi(MidiEvent::NoteOn {
            note: 60,
            velocity: 100,
        });
        synth.handle_midi(MidiEvent::NoteOn {
            note: 67,
            velocity: 100,
        });
        assert_eq!(synth.active_voice_count(), 2);
    }
}
