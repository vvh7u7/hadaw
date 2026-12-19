#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ParameterId(pub u32);

/// Possible parameter values.
#[derive(Debug, Clone, PartialEq)]
pub enum ParameterValue {
    Float(f32),
    Bool(bool),
    Choice(usize),
}

/// Parameter type and its constraints.
#[derive(Debug, Clone, PartialEq)]
pub enum ParameterKind {
    Float {
        min: f32,
        max: f32,
        default: f32,
        unit: Option<String>,
    },
    Bool {
        default: bool,
    },
    Choice {
        options: Vec<String>,
        default: usize,
    },
}

/// Metadata describing a device parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct ParameterInfo {
    pub id: ParameterId,
    pub name: String,
    pub kind: ParameterKind,
}

impl ParameterInfo {
    pub fn new(id: ParameterId, name: impl Into<String>, kind: ParameterKind) -> Self {
        Self {
            id,
            name: name.into(),
            kind,
        }
    }

    /// Checks whether a value matches this parameter's type and constraints.
    pub fn validate_value(&self, value: &ParameterValue) -> Result<(), &'static str> {
        match (&self.kind, value) {
            (ParameterKind::Float { min, max, .. }, ParameterValue::Float(value)) => {
                if !value.is_finite() {
                    return Err("Parameter value must be finite");
                }

                if value < min || value > max {
                    return Err("Parameter value is out of range");
                }

                Ok(())
            }

            (ParameterKind::Bool { .. }, ParameterValue::Bool(_)) => Ok(()),

            (ParameterKind::Choice { options, .. }, ParameterValue::Choice(index)) => {
                if *index >= options.len() {
                    return Err("Invalid choice index");
                }

                Ok(())
            }

            _ => Err("Parameter value type mismatch"),
        }
    }
}


// Tests
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_float_value_is_accepted() {
        let parameter = ParameterInfo::new(
            ParameterId(1),
            "Frequency",
            ParameterKind::Float {
                min: 20.0,
                max: 20_000.0,
                default: 440.0,
                unit: Some("Hz".into()),
            },
        );

        assert!(
            parameter
                .validate_value(&ParameterValue::Float(880.0))
                .is_ok()
        );
    }

    #[test]
    fn float_value_out_of_range_is_rejected() {
        let parameter = ParameterInfo::new(
            ParameterId(1),
            "Frequency",
            ParameterKind::Float {
                min: 20.0,
                max: 20_000.0,
                default: 440.0,
                unit: Some("Hz".into()),
            },
        );

        assert!(
            parameter
                .validate_value(&ParameterValue::Float(25_000.0))
                .is_err()
        );
    }

    #[test]
    fn non_finite_float_value_is_rejected() {
        let parameter = ParameterInfo::new(
            ParameterId(1),
            "Frequency",
            ParameterKind::Float {
                min: 20.0,
                max: 20_000.0,
                default: 440.0,
                unit: None,
            },
        );

        assert!(
            parameter
                .validate_value(&ParameterValue::Float(f32::NAN))
                .is_err()
        );
        assert!(
            parameter
                .validate_value(&ParameterValue::Float(f32::INFINITY))
                .is_err()
        );
    }

    #[test]
    fn valid_bool_value_is_accepted() {
        let parameter = ParameterInfo::new(
            ParameterId(2),
            "Enabled",
            ParameterKind::Bool { default: true },
        );

        assert!(
            parameter
                .validate_value(&ParameterValue::Bool(false))
                .is_ok()
        );
    }

    #[test]
    fn valid_choice_value_is_accepted() {
        let parameter = ParameterInfo::new(
            ParameterId(3),
            "Waveform",
            ParameterKind::Choice {
                options: vec![
                    "Sine".into(),
                    "Square".into(),
                    "Saw".into(),
                    "Triangle".into(),
                ],
                default: 0,
            },
        );

        assert!(parameter.validate_value(&ParameterValue::Choice(2)).is_ok());
    }

    #[test]
    fn invalid_choice_index_is_rejected() {
        let parameter = ParameterInfo::new(
            ParameterId(3),
            "Waveform",
            ParameterKind::Choice {
                options: vec!["Sine".into(), "Square".into()],
                default: 0,
            },
        );

        assert!(
            parameter
                .validate_value(&ParameterValue::Choice(5))
                .is_err()
        );
    }

    #[test]
    fn mismatched_parameter_type_is_rejected() {
        let parameter = ParameterInfo::new(
            ParameterId(1),
            "Frequency",
            ParameterKind::Float {
                min: 20.0,
                max: 20_000.0,
                default: 440.0,
                unit: None,
            },
        );

        assert!(
            parameter
                .validate_value(&ParameterValue::Bool(true))
                .is_err()
        );
    }
}
