use std::io::{self, Read};

use serde::Deserialize;

use crate::{Action, Effect, Failure, Observation, Operation, reference_parts};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Step {
    Set {
        control: String,
        value: String,
    },
    Click {
        control: String,
        expect: String,
        expect_ref: Option<String>,
    },
    Press {
        control: String,
        key: String,
        expect: String,
    },
}

impl From<Step> for Operation {
    fn from(step: Step) -> Self {
        let (control, change, expect) = match step {
            Step::Set { control, value } => (control, Action::Set { value }, None),
            Step::Click {
                control,
                expect_ref,
                expect,
            } => (control, Action::Click { expect_ref }, Some(expect)),
            Step::Press {
                control,
                key,
                expect,
            } => (control, Action::Press { key }, Some(expect)),
        };
        Self::Act {
            control,
            change,
            expect,
        }
    }
}

/// Client-side only. Each step still requires an independent, ordinary host call.
pub struct Batch {
    pending: std::vec::IntoIter<Operation>,
    generation: String,
    revision: u64,
}

impl Batch {
    pub fn read(input: impl Read) -> io::Result<(Operation, Self)> {
        const LIMIT: u64 = 16 * 1024;
        let invalid = io::ErrorKind::InvalidData;
        let mut bytes = Vec::new();
        input.take(LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err(invalid.into());
        }
        let steps: Vec<Step> = serde_json::from_slice(&bytes).map_err(|_| invalid)?;
        if !(1..=8).contains(&steps.len()) {
            return Err(invalid.into());
        }
        let steps: Vec<_> = steps.into_iter().map(Operation::from).collect();
        let mut view = None;
        for step in &steps {
            let Operation::Act {
                control, change, ..
            } = step
            else {
                return Err(invalid.into());
            };
            let check = match change {
                Action::Click { expect_ref } => expect_ref.as_ref(),
                _ => None,
            };
            if !step.valid() {
                return Err(invalid.into());
            }
            for reference in std::iter::once(control).chain(check) {
                let (generation, revision, _) = reference_parts(reference).ok_or(invalid)?;
                if *view.get_or_insert((generation, revision)) != (generation, revision) {
                    return Err(invalid.into());
                }
            }
        }
        let (generation, revision) = view.ok_or(invalid)?;
        let generation = generation.to_owned();
        let mut pending = steps.into_iter();
        let first = pending.next().ok_or(invalid)?;
        Ok((
            first,
            Self {
                pending,
                generation,
                revision,
            },
        ))
    }

    pub fn advance(
        mut self,
        effect: Effect,
        observed: &Observation,
    ) -> Result<Option<(Operation, Self)>, Failure> {
        if !matches!(effect, Effect::Verified | Effect::Unchanged) {
            return Err(Failure::OutcomeUnknown);
        }
        let stale = Failure::StaleView;
        let (next, fresh) = observed.view.split_once('-').ok_or(stale)?;
        let revision = fresh.parse::<u64>().map_err(|_| stale)?;
        if self.generation != next || revision <= self.revision {
            return Err(stale);
        }
        let prefix = format!("{}-", observed.view);
        let refresh = |reference: &mut String, input: bool| -> Result<(), Failure> {
            let mut matches = observed
                .controls
                .iter()
                .filter(|c| c.reference.starts_with(&prefix) && c.follows(reference));
            let only = matches.next().ok_or(stale)?;
            if matches.next().is_some() || input && (only.read_only || only.enabled == Some(false))
            {
                return Err(stale);
            }
            reference.clone_from(&only.reference);
            Ok(())
        };
        // Never bridge a gap in the observations, even for a later step.
        for step in self.pending.as_mut_slice() {
            let Operation::Act {
                control, change, ..
            } = step
            else {
                return Err(Failure::Refused);
            };
            refresh(control, true)?;
            if let Action::Click {
                expect_ref: Some(check),
            } = change
            {
                refresh(check, false)?;
            }
        }
        self.revision = revision;
        Ok(self.pending.next().map(|step| (step, self)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rejects_unsafe_or_mixed_view_steps_before_returning_the_first() {
        let first = json!({"action":"set", "control":"grant-3-1-0", "value":"checked"});
        for invalid in [
            json!({"action":"click", "control":"grant-3-1-0"}),
            json!({"action":"press", "control":"grant-3-1-0", "key":"Return"}),
            json!({"action":"set", "control":"grant-3-1-1", "value":"no", "pid":7}),
            json!({"action":"set", "control":"grant-3-4-1", "value":"no"}),
            json!({"action":"set", "control":"other-3-1-1", "value":"no"}),
            json!({"action":"click", "control":"grant-3-1-0", "expect_ref":"grant-2-1-1", "expect":"2"}),
            json!({"action":"type", "control":"grant-3-1-0", "text":"text"}),
        ] {
            assert!(Batch::read(json!([first, invalid]).to_string().as_bytes()).is_err());
        }
        let too_many = serde_json::to_vec(&vec![first; 9]).unwrap();
        assert!(Batch::read(too_many.as_slice()).is_err());
        assert!(Batch::read(&b"[]"[..]).is_err());
        let mut oversized = br#"[{"action":"set","control":"grant-3-1-0","value":"ok"}]"#.to_vec();
        oversized.resize(16 * 1024 + 1, b' ');
        assert!(Batch::read(oversized.as_slice()).is_err());
    }

    #[test]
    fn only_a_verified_fresh_view_can_rebind_input_and_read_only_check() {
        let plan = br#"[
            {"action":"set","control":"grant-3-1-0","value":"checked"},
            {"action":"click","control":"grant-3-1-1","expect_ref":"grant-3-3-2","expect":"2"}
        ]"#;
        let load = || Batch::read(&plan[..]).unwrap().1;
        let mut view: Observation = serde_json::from_value(json!({
            "view":"grant-5","partial":true,"controls":[
                {"ref":"grant-5-3-2","read_only":true,"role":"text","label":"Total","actions":[]},
                {"ref":"grant-5-1-1","role":"button","label":"Add","actions":["press"]}
            ]
        }))
        .unwrap();
        for effect in [Effect::Sent, Effect::NotObserved] {
            assert!(load().advance(effect, &view).is_err());
        }
        for effect in [Effect::Verified, Effect::Unchanged] {
            let (step, _) = load().advance(effect, &view).unwrap().unwrap();
            assert_eq!(
                step,
                Operation::Act {
                    control: "grant-5-1-1".into(),
                    change: Action::Click {
                        expect_ref: Some("grant-5-3-2".into())
                    },
                    expect: Some("2".into()),
                }
            );
        }
        view.controls[1].enabled = Some(false);
        assert!(load().advance(Effect::Verified, &view).is_err());
        view.controls[1].enabled = None;
        view.controls[1].reference = "grant-5-5-1".into();
        assert!(load().advance(Effect::Verified, &view).is_err());
        for stale in ["grant-3", "other-6"] {
            view.view = stale.into();
            view.controls[0].reference = format!("{stale}-3-2");
            view.controls[1].reference = format!("{stale}-1-1");
            assert!(load().advance(Effect::Verified, &view).is_err());
        }
    }
}
