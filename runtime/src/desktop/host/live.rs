use super::*;
use crate::{
    agents::{
        Launcher,
        decisions::{Account, Decisions},
    },
    desktop::{LiveControl, LiveKind},
};
use ::desktop::Direction;

const FRESH: Duration = Duration::from_secs(8);

#[derive(Default)]
pub(super) struct DecisionsContext {
    model: Mutex<Option<Arc<Decisions>>>,
    offered: Mutex<Option<Offered>>,
}

struct Offered {
    viewer: Viewer,
    run: String,
    generation: u64,
    at: Instant,
    words: String,
    controls: Vec<LiveControl>,
    superseded: CancellationToken,
}

impl Drop for Offered {
    fn drop(&mut self) {
        self.superseded.cancel();
    }
}

impl DecisionsContext {
    pub(super) fn clear(&self) {
        lock(&self.offered).take();
    }

    pub(super) fn replace_turn(&self, viewer: &Viewer, run: &str, generation: u64) {
        lock(&self.offered)
            .take_if(|o| o.viewer.same(viewer) && o.run == run && o.generation == generation);
    }

    pub(super) fn offer(&self, viewer: &Viewer, state: &State) {
        if !state.mine || lock(&self.model).is_none() {
            return;
        }
        let mut held = lock(&self.offered);
        *held = state
            .run
            .as_ref()
            .zip(state.target.as_ref())
            .filter(|_| {
                state.phase == Phase::Live
                    && !state.controls.is_empty()
                    && state.choice.is_none()
                    && viewer.live()
            })
            .map(|(run, words)| Offered {
                viewer: viewer.clone(),
                run: run.clone(),
                generation: state.generation,
                at: Instant::now(),
                words: words.clone(),
                controls: state.controls.clone(),
                superseded: CancellationToken::new(),
            });
    }
}

impl LiveControl {
    fn supports(&self, change: &Action) -> bool {
        match change {
            Action::Point { .. } => true,
            Action::Click { expect_ref: None } => {
                matches!(self.kind, LiveKind::Button | LiveKind::Toggle)
            }
            Action::Set { value } => {
                self.kind == LiveKind::Toggle && matches!(value.as_str(), "checked" | "unchecked")
            }
            Action::Type { .. } => self.kind == LiveKind::Field,
            Action::Scroll { .. } => self.kind == LiveKind::Scroll,
            _ => false,
        }
    }
}

fn live_controls(controls: &[::desktop::Control]) -> Vec<LiveControl> {
    let mut items = Vec::new();
    let mut counts = HashMap::<String, u32>::new();
    for c in controls {
        let role = c.role.to_ascii_lowercase();
        let label = c.label.trim();
        if c.read_only || label.len() > 160 || !super::super::short(label) {
            continue;
        }
        let kind = match role.trim_start_matches("ax") {
            role if ::desktop::is_toggle(role) => LiveKind::Toggle,
            "button" | "radio button" | "radiobutton" | "tab" | "tabitem" | "menu item"
            | "menuitem" | "popupbutton" | "link" => LiveKind::Button,
            "textfield" | "text field" | "textarea" | "text area" | "searchfield" | "edit" => {
                LiveKind::Field
            }
            "scrollarea" | "scroll area" | "list" | "table" | "outline" => LiveKind::Scroll,
            _ => continue,
        };
        let name = normalized(label);
        if c.enabled != Some(false) {
            items.push(LiveControl {
                reference: c.reference.clone(),
                label: label.to_owned(),
                kind,
            });
        }
        *counts.entry(name).or_default() += 1;
    }
    items.retain(|item| counts.get(&normalized(&item.label)) == Some(&1));
    items.truncate(64);
    items
}

fn rebind(
    controls: &[::desktop::Control],
    chosen: &LiveControl,
) -> Result<LiveControl, &'static str> {
    live_controls(controls)
        .into_iter()
        .find(|item| {
            item.label == chosen.label
                && item.kind == chosen.kind
                && controls
                    .iter()
                    .any(|c| c.reference == item.reference && c.follows(&chosen.reference))
        })
        .ok_or("stale_view")
}

fn normalized(words: &str) -> String {
    words
        .trim()
        .trim_end_matches(['.', '!', '。', '！', '?', '？'])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

// Both spoken and typed requests use this grammar. Never put a field's
// payload into the phrase offered to a model, even for an incomplete command.
fn instruction(words: &str) -> Option<(Action, String)> {
    let words = words.trim();
    let text = normalized(words);
    let after = |prefixes: &[&str]| {
        prefixes
            .iter()
            .find_map(|prefix| text.strip_prefix(prefix))
            .map(|name| name.strip_prefix("the ").unwrap_or(name))
    };
    let (change, name) = if text.starts_with("type ") {
        let split = words.to_ascii_lowercase().rfind(" into ")?;
        let value = words.get(5..split)?.trim();
        let field = normalized(&words[split + 6..]);
        if value.is_empty() || field.is_empty() {
            return None;
        }
        return Some((Action::Type { text: value.into() }, field));
    } else if let Some(name) = after(&[
        "where is ",
        "where’s ",
        "where's ",
        "show me ",
        "show ",
        "point to ",
        "highlight ",
        "find ",
    ]) {
        (Action::Point { note: None }, name)
    } else if words.ends_with(['?', '？']) {
        (Action::Point { note: None }, text.as_str())
    } else if let Some(name) = after(&["turn on ", "enable ", "check "]) {
        (
            Action::Set {
                value: "checked".into(),
            },
            name,
        )
    } else if let Some(name) = after(&["turn off ", "disable ", "uncheck "]) {
        (
            Action::Set {
                value: "unchecked".into(),
            },
            name,
        )
    } else if let Some(rest) = after(&["turn "]) {
        let (name, value) = rest.rsplit_once(' ')?;
        let value = match value {
            "on" => "checked",
            "off" => "unchecked",
            _ => return None,
        };
        (
            Action::Set {
                value: value.into(),
            },
            name,
        )
    } else if let Some(rest) = after(&["scroll "]) {
        let direction = match rest {
            "up" => Direction::Up,
            "down" => Direction::Down,
            "left" => Direction::Left,
            "right" => Direction::Right,
            _ => return None,
        };
        return Some((
            Action::Scroll {
                direction,
                amount: 3,
            },
            String::new(),
        ));
    } else {
        (
            Action::Click { expect_ref: None },
            after(&["click ", "press ", "tap ", "select "]).unwrap_or(&text),
        )
    };
    super::super::short(name).then(|| (change, name.to_owned()))
}

pub(super) struct Proposal {
    at: Instant,
    change: Action,
    controls: Vec<LiveControl>,
    target: Option<String>,
}

impl Proposal {
    pub(super) fn expired(&self) -> bool {
        self.at.elapsed() > FRESH
    }

    fn new(
        words: &str,
        previous: Option<&LiveControl>,
        view: &[::desktop::Control],
    ) -> Option<Self> {
        let (change, name) = instruction(words)?;
        let referring = matches!(name.as_str(), "it" | "this" | "that" | "that one");
        let mut controls = if referring {
            vec![rebind(view, previous?).ok()?]
        } else {
            live_controls(view)
        };
        controls.retain(|c| c.supports(&change));
        let mut target = None;
        if referring || name.is_empty() {
            if controls.len() != 1 {
                return None;
            }
        } else if let Some(exact) = controls.iter().position(|c| normalized(&c.label) == name) {
            controls = vec![controls.swap_remove(exact)];
        } else if view.iter().any(|c| normalized(&c.label) == name) {
            return None;
        } else {
            target = Some(name);
        }
        (!controls.is_empty()).then(|| Self {
            at: Instant::now(),
            change,
            controls,
            target,
        })
    }

    fn present(&self, state: &mut State) {
        if self.target.is_none() {
            state.choice = self.controls.first().map(|c| c.reference.clone());
        }
        state.target.clone_from(&self.target);
        state.controls.clone_from(&self.controls);
    }
}

impl WindowRun {
    pub(super) fn live_owner(&self, viewer: &Viewer, generation: u64) -> bool {
        self.state.phase == Phase::Live
            && self.state.generation == generation
            && self.owner.as_ref().is_some_and(|v| v.same(viewer))
            && self.target.as_ref().is_some_and(|target| {
                viewer.present(&target.binding.listing.current.borrow().watchers)
            })
    }

    pub(super) fn check_live_operation(
        &mut self,
        op: &Operation,
        source: &Source,
    ) -> Result<(), &'static str> {
        let offered = self.live_controls.take();
        match op {
            Operation::Inspect {
                find: None,
                image: false,
            } => Ok(()),
            Operation::Act {
                control,
                change,
                expect: None,
            } if self.geometry == Some(geometry(source))
                && offered.is_some_and(|proposal| {
                    !proposal.expired()
                        && proposal.change == *change
                        && proposal
                            .controls
                            .iter()
                            .any(|item| item.reference == *control && item.supports(change))
                }) =>
            {
                Ok(())
            }
            _ => Err("stale_view"),
        }
    }
}

impl Session {
    pub(crate) fn copilot(&self, launcher: &Arc<Launcher>, account: Option<Account>) {
        let mut model = lock(&self.channel.live.model);
        if model.as_ref().map(|m| &m.account) == account.as_ref() {
            return;
        }
        self.channel.live.clear();
        *model = account.map(|account| Arc::new(Decisions::new(launcher.clone(), account)));
    }

    async fn read_view(
        &self,
        viewer: &Viewer,
        id: &str,
        generation: u64,
    ) -> Result<Observation, &'static str> {
        let request = Uuid::now_v7().to_string();
        let reply = self
            .execute(
                Writer::Live(viewer, generation),
                &request,
                id,
                Operation::Inspect {
                    find: None,
                    image: false,
                },
            )
            .await?;
        let Reply::Observed { observation, .. } = reply else {
            return Err("stale_view");
        };
        Ok(observation)
    }

    pub(super) async fn live_read(
        &self,
        viewer: &Viewer,
        id: &str,
        generation: u64,
        words: Option<&str>,
        previous: Option<&LiveControl>,
    ) -> Result<State, &'static str> {
        let observation = self.read_view(viewer, id, generation).await?;
        let proposal =
            words.and_then(|words| Proposal::new(words, previous, &observation.controls));
        let mut held = lock(&self.host.0.run);
        let run = held
            .as_mut()
            .filter(|r| {
                self.same(r)
                    && r.id == id
                    && r.live_owner(viewer, generation)
                    && !r.inflight
                    && observation
                        .controls
                        .iter()
                        .all(|b| r.controls.contains_key(&b.reference))
            })
            .ok_or("stale_view")?;
        // A read started on a speech partial warms the next final phrase,
        // but offers no control and cannot authorize a model call or input.
        if words.is_none() {
            run.handoff = Some((Instant::now(), observation));
        }
        let mut state = self.visible(Some(run), viewer);
        if let Some(proposal) = &proposal {
            proposal.present(&mut state);
        }
        run.live_controls = proposal;
        Ok(state)
    }

    pub(super) async fn live_act(
        &self,
        viewer: &Viewer,
        id: &str,
        generation: u64,
        reference: String,
    ) -> Result<(), &'static str> {
        let (mut proposal, chosen, interruption) = {
            let mut held = lock(&self.host.0.run);
            let run = held
                .as_mut()
                .filter(|run| {
                    self.same(run)
                        && run.id == id
                        && run.live_owner(viewer, generation)
                        && !run.inflight
                })
                .ok_or("stale_view")?;
            let proposal = run.live_controls.take().ok_or("stale_view")?;
            let target = run.target.as_ref().ok_or("target_gone")?;
            if proposal.expired() || run.geometry != target.source().as_ref().map(geometry) {
                return Err("stale_view");
            }
            let item = proposal
                .controls
                .iter()
                .find(|c| c.reference == reference && c.supports(&proposal.change))
                .cloned()
                .ok_or("stale_view")?;
            let interruption = target.binding.listing.current.borrow().interruption;
            (proposal, item, interruption)
        };
        // A control can change meaning while the owner is speaking. Rebind
        // on the native host, without another network or model round trip.
        let observation = self.read_view(viewer, id, generation).await?;
        let current = rebind(&observation.controls, &chosen)?;
        let request = Uuid::now_v7().to_string();
        let action = Operation::Act {
            control: current.reference.clone(),
            change: proposal.change.clone(),
            expect: None,
        };
        {
            let mut held = lock(&self.host.0.run);
            let run = held
                .as_mut()
                .filter(|r| {
                    self.same(r)
                        && r.id == id
                        && r.live_owner(viewer, generation)
                        && !r.inflight
                        && r.controls.contains_key(&current.reference)
                        && r.target.as_ref().is_some_and(|t| {
                            t.binding.listing.current.borrow().interruption == interruption
                        })
                })
                .ok_or("stale_view")?;
            proposal.controls = vec![current];
            run.live_controls = Some(proposal);
        }
        self.execute(Writer::Live(viewer, generation), &request, id, action)
            .await?;
        Ok(())
    }

    pub(super) async fn live_model(
        &self,
        viewer: &Viewer,
        intent: Intent,
    ) -> Result<CanvasAnswer, &'static str> {
        if self.shared() || self.closed() || self.channel.origin.is_some() {
            return Err("refused");
        }
        let model = lock(&self.channel.live.model).clone();
        let current = |model: &Arc<Decisions>| {
            viewer.live()
                && !self.shared()
                && !self.closed()
                && lock(&self.channel.live.model)
                    .as_ref()
                    .is_some_and(|m| Arc::ptr_eq(m, model))
        };
        if matches!(intent, Intent::LiveReady {}) {
            let mut state = State::default();
            if let Some(model) = model {
                state.decisions = model.ready().await && current(&model);
            }
            return Ok(CanvasAnswer::Desktop { state });
        }
        let Intent::LiveChoose {
            run,
            generation,
            basis,
        } = intent
        else {
            return Err("refused");
        };
        let model = model.ok_or("unsupported")?;
        let (words, mut controls, expires, superseded) = {
            let mut held = lock(&self.channel.live.offered);
            let offer = held
                .as_mut()
                .filter(|o| {
                    o.viewer.same(viewer)
                        && o.run == run
                        && o.generation == generation
                        && o.controls.first().is_some_and(|c| c.reference == basis)
                        && o.at.elapsed() <= FRESH
                })
                .ok_or("stale_view")?;
            (
                std::mem::take(&mut offer.words),
                std::mem::take(&mut offer.controls),
                offer.at + FRESH,
                offer.superseded.clone(),
            )
        };
        // No client-supplied list of controls or inference prompt. Only the
        // latest owner observation may go to the current session's provider.
        let mut state = match self.route() {
            Some(route) => route.owner(viewer, Intent::State {}).await?,
            None => self.state(viewer),
        };
        if !state.mine
            || state.phase != Phase::Live
            || state.run.as_deref() != Some(&run)
            || state.generation != generation
            || !current(&model)
        {
            return Err("stale_view");
        }
        if controls.len() > 9 {
            let query = words.to_lowercase();
            controls.retain(|b| {
                b.label
                    .to_lowercase()
                    .split_whitespace()
                    .any(|s| s.len() > 2 && query.contains(s))
            });
        }
        if (1..=9).contains(&controls.len()) {
            let labels = controls.iter().map(|b| b.label.clone()).collect();
            let index = tokio::select! {
                biased;
                () = superseded.cancelled() => return Err("stale_view"),
                () = tokio::time::sleep_until(expires) => return Err("stale_view"),
                index = model.choose(words, labels) => index,
            };
            if !current(&model) || Instant::now() >= expires {
                return Err("stale_view");
            }
            state.choice = index
                .and_then(|i| controls.get(i))
                .map(|b| b.reference.clone());
        }
        Ok(CanvasAnswer::Desktop { state })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pointing_and_following_require_the_same_live_control_across_views() {
        let mut view = serde_json::from_value::<Vec<::desktop::Control>>(json!([
            {"ref":"grant-1-1-0","label":"Show icons","role":"AXCheckBox","actions":["press"]},
            {"ref":"grant-1-1-1","label":"Play","role":"AXButton","actions":["press"]}
        ]))
        .unwrap();
        let point = Proposal::new("Where is Show icons?", None, &view).unwrap();
        assert_eq!(point.change, Action::Point { note: None });
        let mut reply = State::default();
        point.present(&mut reply);
        assert_eq!(reply.choice.as_deref(), Some("grant-1-1-0"));
        assert!(reply.target.is_none());
        let last = reply.controls.first();
        assert!(Proposal::new("Turn it on.", last, &view).is_none());
        view[0].reference = "grant-2-1-0".into();
        let on = Proposal::new("Turn it on.", last, &view).unwrap();
        assert_eq!(
            on.change,
            Action::Set {
                value: "checked".into()
            }
        );
        assert_eq!(on.controls[0].reference, "grant-2-1-0");
        view[0].label = "Auto-play".into();
        assert!(Proposal::new("Turn it off", last, &view).is_none());
        assert!(Proposal::new("Turn on Play", None, &view).is_none());
        assert!(Proposal::new("Click that", None, &view).is_none());
    }

    #[test]
    fn the_matcher_never_gets_typed_content_or_a_choice_for_an_ambiguous_name() {
        let view = serde_json::from_value::<Vec<::desktop::Control>>(json!([
            {"ref":"a","label":"Title","role":"AXTextField","actions":["type"]},
            {"ref":"b","label":"Play","role":"AXButton","actions":["press"]},
            {"ref":"c","label":"PLAY.","role":"AXButton","actions":["press"]},
            {"ref":"d","label":"Save","role":"AXButton","actions":["press"]}
        ]))
        .unwrap();
        assert!(Proposal::new("Play", None, &view).is_none());
        assert!(Proposal::new("Type My Draft", None, &view).is_none());
        let edit = Proposal::new("Type My Draft into heading", None, &view).unwrap();
        assert_eq!(
            edit.change,
            Action::Type {
                text: "My Draft".into()
            }
        );
        let mut reply = State::default();
        edit.present(&mut reply);
        assert_eq!(reply.target.as_deref(), Some("heading"));
        assert!(reply.choice.is_none());
        assert_eq!(reply.controls.len(), 1);
        assert_eq!(reply.controls[0].label, "Title");
        assert!(!serde_json::to_string(&reply).unwrap().contains("My Draft"));
    }

    #[test]
    fn live_choices_exclude_duplicate_controls_and_never_include_field_contents() {
        let controls = serde_json::from_value::<Vec<::desktop::Control>>(json!([
            {"ref":"1","label":"Play","role":"AXButton","actions":["press"]},
            {"ref":"2","label":"Edit","role":"button","actions":["click"]},
            {"ref":"3","label":" edit ","role":"button","actions":["click"],"enabled":false},
            {"ref":"4","label":"Search","role":"AXTextField","value":"Personal text","actions":["type"]},
            {"ref":"5","label":"Title","role":"button","actions":[],"read_only":true},
            {"ref":"6","label":"Next","role":"button","actions":["press"],"enabled":false},
            {"ref":"7","label":"Save","role":"button","actions":["press"]}
        ]))
        .unwrap();
        assert_eq!(
            live_controls(&controls),
            vec![
                LiveControl {
                    reference: "1".into(),
                    label: "Play".into(),
                    kind: LiveKind::Button,
                },
                LiveControl {
                    reference: "4".into(),
                    label: "Search".into(),
                    kind: LiveKind::Field,
                },
                LiveControl {
                    reference: "7".into(),
                    label: "Save".into(),
                    kind: LiveKind::Button,
                }
            ]
        );
    }

    #[test]
    fn live_input_cannot_follow_a_renamed_button_or_a_recycled_row() {
        let selected = LiveControl {
            reference: "grant-2-1-0".into(),
            label: "Play".into(),
            kind: LiveKind::Button,
        };
        let mut controls = serde_json::from_value::<Vec<::desktop::Control>>(json!([
            {"ref":"grant-3-1-0","label":"Play","role":"AXButton","actions":["press"]}
        ]))
        .unwrap();
        assert_eq!(
            rebind(&controls, &selected).unwrap().reference,
            "grant-3-1-0"
        );
        controls[0].label = "Delete".into();
        assert!(rebind(&controls, &selected).is_err());
        controls[0].label = "Play".into();
        controls[0].reference = "grant-3-3-0".into();
        assert!(rebind(&controls, &selected).is_err());
    }
}
