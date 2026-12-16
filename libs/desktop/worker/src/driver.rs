use std::{
    collections::{HashMap, HashSet},
    io::Write,
    sync::Arc,
    time::{Duration, Instant},
};

use base64::{
    Engine as _,
    engine::{Simd, general_purpose::PAD},
};
use cua_driver_contract::{ActionDeliveryMode, ActionEffect, ActionRoute};
use cua_driver_sdk::{
    ConfiguredDriverOptions, CuaDriver, CuaDriverSession, RuntimeAuthorizationOptions,
    SessionPermissionMode::Bounded, ToolResult, TrustedSessionOptions,
};
use desktop::{
    Action, Command, Control, Effect, Failure, Image, MAX_CONTROLS, MAX_REPLY, MAX_TEXT,
    Observation, Open, Operation, Outcome, Point, Rect, Window, control_ref, is_toggle,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[cfg(target_os = "macos")]
mod activity;

const IMAGE_EDGE: u32 = 2048;
const VERIFY_FOR: Duration = Duration::from_millis(750);

#[derive(Clone, Copy)]
enum Input {
    Control,
    Menu,
    Pixels,
}

struct Element {
    control: Control,
    token: String,
    identifier: Option<String>,
}

#[derive(Hash, PartialEq, Eq)]
struct Identity<'a> {
    role: &'a str,
    read_only: bool,
    key: &'a str,
    frame: Option<[u64; 4]>,
}

impl Element {
    fn identity(&self) -> Option<Identity<'_>> {
        let control = &self.control;
        if control.role.trim().is_empty() {
            return None;
        }
        let (key, frame) = match &self.identifier {
            Some(id) => (id, None),
            None if !control.label.trim().is_empty() => {
                let f = control.frame?;
                (
                    &control.label,
                    Some([f.x, f.y, f.width, f.height].map(f64::to_bits)),
                )
            }
            None => return None,
        };
        Some(Identity {
            role: &control.role,
            read_only: control.read_only,
            key,
            frame,
        })
    }
}

struct Capture {
    view: String,
    width: u32,
    height: u32,
    id: String,
    bounds: Rect,
    at: Instant,
    digest: [u8; 32],
}

impl Capture {
    fn matches(&self, fresh: &Self) -> bool {
        self.view == fresh.view
            && self.at.elapsed() <= Duration::from_secs(30)
            && self.width == fresh.width
            && self.height == fresh.height
            && self.bounds == fresh.bounds
            && self.digest == fresh.digest
    }
}

struct View {
    id: String,
    partial: bool,
    image: Option<Image>,
}

pub struct Driver {
    sdk: Arc<CuaDriver>,
    session: Arc<CuaDriverSession>,
    window: Window,
    generation: String,
    directed: bool,
    revision: u64,
    elements: Vec<Element>,
    surface: Option<Surface>,
    last_sent: Option<String>,
    image: Option<Capture>,
    query: Option<String>,
}

impl Driver {
    pub fn open(open: &Open) -> Result<Self, Failure> {
        let mut file = tempfile::NamedTempFile::new().map_err(|_| Failure::Refused)?;
        let manifest = json!({
            "version": 3,
            "expires_after": "1h",
            "idle_timeout": "5m",
            "allow": {"tools": ["get_window_state", "click", "set_value", "type_text", "press_key", "scroll", "drag"]},
            "resources": {"desktop": {"windows": [{"pid":open.window.pid, "window_id":open.window.id}]}}
        });
        file.write_all(manifest.to_string().as_bytes())
            .map_err(|_| Failure::Refused)?;
        let path = file.path().to_str().ok_or(Failure::Refused)?.to_owned();
        let sdk = CuaDriver::create_configured(ConfiguredDriverOptions {
            claude_code_compatibility: false,
            authorization: RuntimeAuthorizationOptions {
                allowed_modes: vec![Bounded],
                compatibility_mode: Bounded,
                compatibility_capability_manifest_path: Some(path.clone()),
                compatibility_bounded_manifest_path: None,
                unrestricted_acknowledged: false,
                max_session_ttl_seconds: 3600,
                max_idle_ttl_seconds: 300,
            },
        })
        .map_err(|_| Failure::Unsupported)?;
        let session = sdk
            .create_trusted_session(TrustedSessionOptions {
                public_session: open.generation.clone(),
                mode: Bounded,
                ttl_seconds: 3600,
                idle_ttl_seconds: 300,
                capability_manifest_path: Some(path),
                bounded_manifest_path: None,
            })
            .map_err(|_| Failure::Refused)?;
        Ok(Self {
            sdk,
            session,
            window: open.window,
            generation: open.generation.clone(),
            directed: open.directed,
            revision: 0,
            elements: Vec::new(),
            surface: None,
            last_sent: None,
            image: None,
            query: None,
        })
    }

    pub async fn close(self) -> bool {
        self.session.close();
        self.sdk.shutdown().await.is_ok()
    }

    async fn call(&self, name: &str, mut args: Value) -> Result<ToolResult, Failure> {
        if cua_driver_core::input_revoked() {
            return Err(Failure::Refused);
        }
        // The bounded SDK authorizes the native window before resolving element tokens.
        args["pid"] = json!(self.window.pid);
        args["window_id"] = json!(self.window.id);
        let result = self
            .session
            .call_tool(name.to_owned(), args.to_string())
            .await
            .map_err(|_| Failure::OutcomeUnknown)?;
        if result.is_error {
            return Err(match result.error_code.as_deref() {
                Some("user_busy") => Failure::UserBusy,
                Some("desktop_busy") => Failure::Busy,
                Some(
                    "stale_element_token"
                    | "stale_snapshot"
                    | "stale_target"
                    | "stale_revision"
                    | "stale_capture",
                ) => Failure::StaleView,
                Some("window_id_not_found" | "window_owner_pid_mismatch") => Failure::TargetGone,
                Some("background_unavailable" | "background_occluded" | "unsupported") => {
                    Failure::Unsupported
                }
                Some("permission_denied" | "invalid_arguments") => Failure::Refused,
                _ => Failure::OutcomeUnknown,
            });
        }
        Ok(result)
    }

    async fn dispatch(&self, name: &str, mut args: Value) -> Result<Effect, Failure> {
        // The scoped read below replaces only the SDK's generic change-report wait.
        // The SDK keeps watching for focus changes and still finishes native delivery.
        if cfg!(target_os = "macos") {
            args["post_action_wait"] = json!("none");
        }
        let result = self.call(name, args).await?;
        let action = result.action.ok_or(Failure::OutcomeUnknown)?;
        if action.route == ActionRoute::GlobalInput
            || action
                .delivery
                .as_ref()
                .is_some_and(|d| d.mode == ActionDeliveryMode::Foreground)
        {
            return Err(Failure::OutcomeUnknown);
        }
        match action.effect {
            ActionEffect::Refused => Err(Failure::Refused),
            ActionEffect::Partial | ActionEffect::SuspectedNoop => Ok(Effect::NotObserved),
            ActionEffect::Confirmed | ActionEffect::Unverifiable => Ok(Effect::Sent),
        }
    }

    async fn read(&mut self, find: Option<String>, image: bool) -> Result<View, Failure> {
        self.revision = self.revision.checked_add(1).ok_or(Failure::StaleView)?;
        self.surface = None;
        self.last_sent = None;
        self.image = None;
        self.query = find;
        self.sample(image)
            .await
            .inspect_err(|_| self.elements.clear())
    }

    // A private read replaces the SDK tokens, not the agent's view. Once a
    // change is seen, only an explicit read (including wait) can rearm input.
    async fn check(&mut self, image: bool) -> Result<(), Failure> {
        if self.surface.is_none() || image && self.image.is_none() {
            return Err(Failure::StaleView);
        }
        if let Err(code) = self.sample(image).await {
            self.surface = None;
            self.image = None;
            if code != Failure::StaleView {
                self.elements.clear();
            }
            for element in &mut self.elements {
                element.token.clear();
                element.control.value = None;
            }
            return Err(match code {
                Failure::TargetGone => code,
                _ => Failure::StaleView,
            });
        }
        Ok(())
    }

    async fn sample(&mut self, image: bool) -> Result<View, Failure> {
        let mut args = json!({
            "include_screenshot":image, "tree_format":"elements", "max_elements":MAX_CONTROLS,
        });
        if image {
            args["max_image_dimension"] = json!(IMAGE_EDGE);
        } else if let Some(query) = &self.query {
            args["query"] = json!(query);
        }
        let result = self.call("get_window_state", args).await?;
        let body: Value =
            serde_json::from_str(result.structured_json.as_deref().ok_or(Failure::Refused)?)
                .map_err(|_| Failure::Refused)?;
        if body["pid"].as_u64() != Some(u64::from(self.window.pid))
            || body["window_id"].as_u64() != Some(self.window.id)
        {
            return Err(Failure::TargetGone);
        }
        if body["ax_host_window_id"].is_number()
            || ["owned_windows", "dialogs", "popups"].iter().any(|key| {
                body[*key]
                    .as_array()
                    .is_some_and(|windows| !windows.is_empty())
            })
            || body["degraded_reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("identity_unproven"))
        {
            return Err(Failure::Refused);
        }
        let view = format!("{}-{}", self.generation, self.revision);
        let projection = project(
            &body,
            &view,
            if result.degraded { &[] } else { &self.elements },
        )?;
        if let Some(surface) = &self.surface
            && (result.degraded || !projection.matches(surface, &self.elements))
        {
            // Wait can still verify a delayed effect, but cannot follow a
            // control across a missing or ambiguous native match.
            let fresh = unique(&projection.elements);
            self.elements.retain(|old| {
                !result.degraded
                    && !projection.surface.truncated
                    && old
                        .identity()
                        .is_some_and(|id| matches!(fresh.get(&id), Some(Some(_))))
            });
            return Err(Failure::StaleView);
        }
        let Projection { elements, surface } = projection;
        let image = if image {
            if surface.protected
                || body["screenshot_composited"] == true
                || body["screenshot_frame_valid"] == false
                || body["screenshot_file_path"].is_string()
                || body["frame_suppressed"] == true
                || body["truncated"] == true
                || body["observations_truncated"] == true
                || body["truncation_reason"].is_string()
                || body["on_current_space"] == false
                || result.degraded
                || result.images.len() != 1
            {
                return Err(Failure::Refused);
            }
            let picture = result
                .images
                .into_iter()
                .next()
                .ok_or(Failure::Unsupported)?;
            if picture.data_base64.len() > MAX_REPLY / 2 || picture.mime_type != "image/png" {
                return Err(Failure::Refused);
            }
            let dimension = |name: &str| {
                body[name]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| (1..=IMAGE_EDGE).contains(n))
                    .ok_or(Failure::Unsupported)
            };
            let width = dimension("screenshot_width")?;
            let height = dimension("screenshot_height")?;
            let bytes = Simd::standard(PAD)
                .decode(&picture.data_base64)
                .map_err(|_| Failure::Refused)?;
            if !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
                || bytes.get(16..20) != Some(&width.to_be_bytes())
                || bytes.get(20..24) != Some(&height.to_be_bytes())
                || !bytes.ends_with(b"\0\0\0\0IEND\xaeB`\x82")
            {
                return Err(Failure::Refused);
            }
            let bounds = rect(&body["window_bounds"]).ok_or(Failure::Unsupported)?;
            let id = body["capture_id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or(Failure::Unsupported)?;
            let capture = Capture {
                view: view.clone(),
                width,
                height,
                bounds,
                id: id.to_owned(),
                at: self.image.as_ref().map_or_else(Instant::now, |old| old.at),
                digest: Sha256::digest(bytes).into(),
            };
            if self
                .image
                .as_ref()
                .is_some_and(|old| !old.matches(&capture))
            {
                return Err(Failure::StaleView);
            }
            self.image = Some(capture);
            Some(Image {
                width,
                height,
                mime: picture.mime_type,
                data: picture.data_base64,
            })
        } else {
            None
        };
        self.elements = elements;
        let partial = surface.partial || result.degraded;
        self.surface = (!result.degraded).then_some(surface);
        Ok(View {
            id: view,
            image,
            partial,
        })
    }

    // Intermediate verification reads never cross the pipe.
    fn observation(&self, view: View) -> Observation {
        Observation {
            view: view.id,
            controls: self.elements.iter().map(|e| e.control.clone()).collect(),
            image: view.image,
            partial: view.partial,
        }
    }

    pub async fn perform(&mut self, command: Command) -> Result<Outcome, Failure> {
        let Command::Perform(operation) = command else {
            if self.directed {
                return Err(Failure::Refused);
            }
            self.check(false).await?;
            return Ok(Outcome::Checked);
        };
        match operation {
            Operation::Inspect { find, image } => {
                if self.surface.is_none() {
                    self.elements.clear();
                }
                let view = self.read(find, image).await?;
                Ok(Outcome::Observed {
                    observation: self.observation(view),
                })
            }
            Operation::Act {
                control,
                change,
                expect,
            } => self.act(&control, change, expect).await,
            Operation::ClickAt { view, at } => self.pixels(&view, at, None).await,
            Operation::Drag { view, from, to } => self.pixels(&view, from, Some(to)).await,
            Operation::Wait {
                control,
                expect,
                seconds,
            } => {
                if self.last_sent.as_ref() != Some(&control)
                    && !self.elements.iter().any(|e| e.control.reference == control)
                {
                    return Err(Failure::StaleView);
                }
                self.readback(&control, &expect, Duration::from_secs(u64::from(seconds)))
                    .await
            }
            Operation::Stop {} => Err(Failure::Refused),
        }
    }

    // Takeover already rebinds the owner's choice immediately before delivery.
    // Only the autonomous writer waits for the user, then checks the native view.
    async fn prepare(&mut self, input: Input) -> Result<(), Failure> {
        #[cfg(target_os = "macos")]
        activity::defer(self.window, input).await?;
        self.check(matches!(input, Input::Pixels)).await?;
        #[cfg(target_os = "macos")]
        activity::confirm(self.window, input)?;
        Ok(())
    }

    fn identified(&self, reference: &str) -> Result<&Element, Failure> {
        let element = self
            .elements
            .iter()
            .find(|e| e.control.reference == reference)
            .ok_or(Failure::StaleView)?;
        let id = element.identity().ok_or(Failure::Unsupported)?;
        if !matches!(unique(&self.elements).get(&id), Some(Some(_))) {
            return Err(Failure::StaleView);
        }
        Ok(element)
    }

    async fn act(
        &mut self,
        reference: &str,
        change: Action,
        expect: Option<String>,
    ) -> Result<Outcome, Failure> {
        if self.surface.as_ref().is_none_or(|s| s.truncated) {
            return Err(Failure::StaleView);
        }
        let before = self.identified(reference)?;
        if before.control.read_only || before.control.enabled == Some(false) {
            return Err(Failure::Unsupported);
        }
        let check = match &change {
            Action::Click {
                expect_ref: Some(other),
            } => self.identified(other)?.control.reference.clone(),
            _ => reference.to_owned(),
        };
        if let Action::Set { value } = &change
            && matches_value(&before.control, value)
        {
            // No input is needed. Publish the fresh revision for the next step.
            let view = self.read(self.query.clone(), false).await?;
            let current = self.current(reference).ok_or(Failure::StaleView)?;
            if current.control.enabled == Some(false)
                || !matches_value(&current.control, value)
                || expect
                    .as_deref()
                    .is_some_and(|e| !matches_value(&current.control, e))
            {
                return Err(Failure::StaleView);
            }
            return Ok(Outcome::Applied {
                effect: Effect::Unchanged,
                observation: Some(self.observation(view)),
            });
        }
        if !self.directed {
            let input = match before.control.role.as_str() {
                "AXMenuButton" | "AXMenuBarItem" | "AXMenuItem" | "AXPopUpButton"
                | "AXComboBox" => Input::Menu,
                _ => Input::Control,
            };
            self.prepare(input).await?;
        } else if matches!(change, Action::Set { .. }) {
            self.check(false).await?;
        }
        self.image = None;
        let current = self.identified(reference)?;
        let mut args = json!({"element_token": current.token});
        let mut expected = expect;
        let name = match change {
            Action::Click { .. } => "click",
            Action::Set { value } => {
                expected.get_or_insert_with(|| value.clone());
                if is_toggle(&current.control.role) {
                    if checked(&value).is_none()
                        || current.control.value.as_deref().and_then(checked).is_none()
                    {
                        return Err(Failure::Unsupported);
                    }
                    "click"
                } else {
                    args["value"] = json!(value);
                    "set_value"
                }
            }
            Action::Type { text } => {
                args["text"] = json!(text);
                "type_text"
            }
            Action::Press { key } => {
                args["key"] = json!(key);
                "press_key"
            }
            Action::Scroll { direction, amount } => {
                args["direction"] = json!(direction);
                args["amount"] = json!(amount);
                "scroll"
            }
            Action::Point { .. } => return Err(Failure::Refused),
        };
        if !cfg!(target_os = "macos") || name != "set_value" {
            args["delivery_mode"] = json!("background");
        }
        let effect = self
            .dispatch(name, args)
            .await
            .inspect_err(|_| self.elements.clear())?;
        if effect == Effect::Sent
            && let Some(expected) = expected
        {
            self.readback(&check, &expected, VERIFY_FOR)
                .await
                .map_err(|_| Failure::OutcomeUnknown)
        } else {
            let observation = self.after().await?;
            // Preserve a locator for wait, not a reusable action token.
            self.last_sent = Some(reference.to_owned());
            Ok(Outcome::Applied {
                effect,
                observation: Some(observation),
            })
        }
    }

    async fn after(&mut self) -> Result<Observation, Failure> {
        let view = self
            .read(self.query.clone(), false)
            .await
            .map_err(|_| Failure::OutcomeUnknown)?;
        Ok(self.observation(view))
    }

    async fn readback(
        &mut self,
        before: &str,
        expected: &str,
        limit: Duration,
    ) -> Result<Outcome, Failure> {
        let started = Instant::now();
        let mut delay = Duration::from_millis(40);
        // Don't spend half the verification window asleep. Explicit waits can last 30s.
        let max_delay = Duration::from_millis(if limit <= VERIFY_FOR { 80 } else { 400 });
        loop {
            let view = self.read(self.query.clone(), false).await?;
            let current = self.current(before);
            let verified = current.is_some_and(|e| matches_value(&e.control, expected));
            if verified || current.is_none() || started.elapsed() >= limit {
                return Ok(Outcome::Applied {
                    effect: if verified {
                        Effect::Verified
                    } else {
                        Effect::NotObserved
                    },
                    observation: Some(self.observation(view)),
                });
            }
            tokio::time::sleep(delay.min(limit.saturating_sub(started.elapsed()))).await;
            delay = (delay * 2).min(max_delay);
        }
    }

    fn current(&self, before: &str) -> Option<&Element> {
        self.elements.iter().find(|e| e.control.follows(before))
    }

    async fn pixels(
        &mut self,
        view: &str,
        at: Point,
        end: Option<Point>,
    ) -> Result<Outcome, Failure> {
        let basis = self.image.as_ref().ok_or(Failure::StaleView)?;
        let within = |point: Point| point.x < basis.width && point.y < basis.height;
        if basis.view != view
            || !within(at)
            || !end.is_none_or(within)
            || basis.at.elapsed() > Duration::from_secs(30)
        {
            return Err(Failure::StaleView);
        }
        self.prepare(Input::Pixels).await?;
        let current = self.image.take().ok_or(Failure::StaleView)?;
        self.elements.clear();
        let mut args = json!({"delivery_mode":"background"});
        let name = if let Some(to) = end {
            args["from_x"] = json!(at.x);
            args["from_y"] = json!(at.y);
            args["to_x"] = json!(to.x);
            args["to_y"] = json!(to.y);
            "drag"
        } else {
            args["capture_id"] = json!(current.id);
            args["x"] = json!(at.x);
            args["y"] = json!(at.y);
            "click"
        };
        let effect = self.dispatch(name, args).await?;
        Ok(Outcome::Applied {
            effect,
            observation: Some(self.after().await?),
        })
    }
}

#[derive(PartialEq)]
struct Surface {
    title: Option<String>,
    total: Option<u64>,
    off_space: bool,
    protected: bool,
    partial: bool,
    truncated: bool,
}

struct Projection {
    elements: Vec<Element>,
    surface: Surface,
}

impl Projection {
    fn matches(&self, surface: &Surface, previous: &[Element]) -> bool {
        &self.surface == surface
            && self.elements.len() == previous.len()
            && self
                .elements
                .iter()
                .zip(previous)
                .all(|(a, b)| a.identifier == b.identifier && a.control == b.control)
    }
}

fn unique(elements: &[Element]) -> HashMap<Identity<'_>, Option<usize>> {
    let mut positions = HashMap::new();
    for (index, element) in elements.iter().enumerate() {
        if let Some(id) = element.identity() {
            positions
                .entry(id)
                .and_modify(|i| *i = None)
                .or_insert(Some(index));
        }
    }
    positions
}

fn project(body: &Value, view: &str, previous: &[Element]) -> Result<Projection, Failure> {
    let rows = body["elements"].as_array().ok_or(Failure::Refused)?;
    let labels = body["observations"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let mut protected = rows.len() > MAX_CONTROLS || labels.iter().any(sensitive);
    let truncated = body["truncated"] == true
        || body["observations_truncated"] == true
        || rows.len() + labels.len() > MAX_CONTROLS;
    let mut partial = truncated || body["elements_complete"] != true;

    // A secure field's value can also appear in its display-only descendants.
    // Projected native indices are sparse and need not equal array offsets.
    let mut hidden: HashSet<_> = rows
        .iter()
        .filter(|r| sensitive(r))
        .filter_map(|r| r["element_index"].as_u64())
        .collect();
    while !hidden.is_empty() {
        let count = hidden.len();
        for row in rows.iter().take(MAX_CONTROLS) {
            if let Some(index) = row["element_index"].as_u64()
                && row["parent_index"]
                    .as_u64()
                    .is_some_and(|p| hidden.contains(&p))
            {
                hidden.insert(index);
            }
        }
        if count == hidden.len() {
            break;
        }
    }
    let mut elements = Vec::new();
    let mut indices = HashMap::new();
    let mut parents = Vec::new();
    for (index, row) in rows.iter().chain(labels).take(MAX_CONTROLS).enumerate() {
        let parent = row["parent_index"].as_u64();
        let native = row["element_index"].as_u64();
        if sensitive(row)
            || [parent, native]
                .into_iter()
                .flatten()
                .any(|i| hidden.contains(&i))
        {
            protected = true;
            partial = true;
            continue;
        }
        let read_only = index >= rows.len();
        let token = if read_only {
            ""
        } else if let Some(token) = row["element_token"].as_str().filter(|s| !s.is_empty()) {
            token
        } else {
            partial = true;
            continue;
        };
        if !read_only
            && let Some(native) = native
            && indices.insert(native, elements.len()).is_some()
        {
            return Err(Failure::Refused);
        }
        let role = text(&row["role"]).unwrap_or_default();
        let value = text(&row["value"]).or_else(|| {
            if is_toggle(&role) {
                text(&row["selected"])
            } else {
                None
            }
        });
        let control = Control {
            reference: String::new(),
            read_only,
            role,
            label: text(&row["label"]).unwrap_or_default(),
            enabled: row["enabled"].as_bool(),
            selected: row["selected"].as_bool(),
            parent: None,
            actions: row["actions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|name| name.len() <= 64)
                .take(16)
                .map(str::to_owned)
                .collect(),
            value,
            frame: rect(&row["frame"]),
        };
        parents.push(parent);
        elements.push(Element {
            control,
            token: token.to_owned(),
            identifier: text(&row["automation_id"]).filter(|id| !id.trim().is_empty()),
        });
    }

    // Require a one-to-one match in both walks. Never carry SDK tokens forward.
    let mut origins = vec![None; elements.len()];
    if !previous.is_empty() && !truncated {
        let old = unique(previous);
        for (id, index) in unique(&elements) {
            if let Some(index) = index
                && let Some(Some(prior)) = old.get(&id)
            {
                origins[index] = Some(&previous[*prior].control);
            }
        }
    }
    for (index, e) in elements.iter_mut().enumerate() {
        e.control.reference = control_ref(view, index, origins[index]);
    }
    for (index, parent) in parents.into_iter().enumerate() {
        if let Some(&p) = parent.and_then(|p| indices.get(&p))
            && p != index
        {
            elements[index].control.parent = Some(elements[p].control.reference.clone());
        }
    }
    Ok(Projection {
        elements,
        surface: Surface {
            title: text(&body["window_title"]),
            total: body["total_element_count"].as_u64(),
            off_space: body["on_current_space"] == false,
            protected,
            partial,
            truncated,
        },
    })
}

fn sensitive(row: &Value) -> bool {
    ["role", "subrole"]
        .iter()
        .filter_map(|key| row[*key].as_str())
        .any(|role| {
            let role = role.to_ascii_lowercase();
            role.contains("password") || role.contains("secure")
        })
        || ["protected", "secure", "is_password"]
            .iter()
            .any(|key| row[*key] == true)
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if s.len() <= MAX_TEXT => Some(s.clone()),
        Value::Number(_) | Value::Bool(_) => Some(value.to_string()),
        _ => None,
    }
}

fn rect(value: &Value) -> Option<Rect> {
    let frame = Rect {
        x: value["x"].as_f64()?,
        y: value["y"].as_f64()?,
        width: value["w"].as_f64().or_else(|| value["width"].as_f64())?,
        height: value["h"].as_f64().or_else(|| value["height"].as_f64())?,
    };
    (frame.width > 0.0 && frame.height > 0.0).then_some(frame)
}

fn checked(s: &str) -> Option<bool> {
    match s {
        "1" | "true" | "checked" | "on" => Some(true),
        "0" | "false" | "unchecked" | "off" => Some(false),
        _ => None,
    }
}

fn matches_value(control: &Control, expected: &str) -> bool {
    let Some(value) = control.value.as_deref() else {
        return false;
    };
    if is_toggle(&control.role)
        && let Some(next) = checked(expected)
    {
        return checked(value) == Some(next);
    }
    value == expected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_checks_accept_fresh_tokens_but_not_changed_targets_or_dialogs_outside_a_filter() {
        let mut body = json!({
            "window_title":"Editor", "total_element_count":8,
            "elements":[{"element_token":"first","automation_id":"save","role":"AXButton",
                "label":"Save","enabled":true,"frame":{"x":5,"y":7,"w":40,"h":30}}]
        });
        let first = project(&body, "grant-1", &[]).unwrap();
        let current = project(&body, "grant-2", &first.elements).unwrap();
        let same = |state: &Value| {
            project(state, "grant-2", &current.elements)
                .unwrap()
                .matches(&current.surface, &current.elements)
        };
        body["elements"][0]["element_token"] = json!("fresh");
        assert!(same(&body));
        for (field, value) in [
            ("label", json!("Delete")),
            ("automation_id", json!("other")),
            ("enabled", json!(false)),
            ("value", json!("changed")),
            ("frame", json!({"x":55,"y":7,"w":40,"h":30})),
        ] {
            let mut changed = body.clone();
            changed["elements"][0][field] = value;
            assert!(!same(&changed));
        }
        body["total_element_count"] = json!(10);
        assert!(!same(&body));
    }

    #[test]
    fn projected_parents_are_public_refs_and_secure_subtrees_never_escape() {
        let state = json!({
            "elements_complete":true,
            "elements":[
                {"element_index":40,"element_token":"private","role":"AXGroup","parent_index":29},
                {"element_index":29,"element_token":"private","subrole":"AXSecureTextField","value":"hidden"},
                {"element_index":7,"element_token":"private","role":"AXGroup","automation_id":"private"},
                {"element_index":31,"element_token":"private","role":"AXCheckBox","parent_index":7,
                 "enabled":false,"selected":true}
            ],
            "observations":[
                {"parent_index":40,"role":"AXStaticText","label":"hidden"},
                {"parent_index":7,"role":"AXStaticText","label":"Total"}
            ]
        });
        let projected = project(&state, "grant-1", &[]).unwrap();
        assert!(projected.surface.partial && projected.surface.protected);
        let visible: Vec<_> = projected.elements.iter().map(|e| &e.control).collect();
        assert_eq!(visible.len(), 3);
        assert_eq!(visible[1].enabled, Some(false));
        assert_eq!(visible[1].selected, Some(true));
        assert!(visible[2].read_only);
        for row in &visible[1..] {
            assert_eq!(row.parent.as_ref(), Some(&visible[0].reference));
        }
        let public = serde_json::to_string(&visible).unwrap();
        assert!(!public.contains("hidden") && !public.contains("private"));
    }

    #[test]
    fn fresh_tokens_follow_unique_native_controls_not_recycled_rows() {
        let button = |id: &str, token: &str| {
            json!({
                "role":"button","label":"Apply","automation_id":id,"element_token":token
            })
        };
        let first = project(
            &json!({"elements":[button("A","a"),button("B","b")]}),
            "grant-1",
            &[],
        )
        .unwrap();
        let second = project(
            &json!({"elements":[button("B","new"),button("C","c")]}),
            "grant-2",
            &first.elements,
        )
        .unwrap();
        assert_eq!(second.elements[0].token, "new");
        let original = &first.elements[1].control.reference;
        assert!(second.elements[0].control.follows(original));
        assert!(!second.elements[1].control.follows(original));
        let ambiguous = project(
            &json!({"elements":[button("B","x"),button("B","y")]}),
            "grant-3",
            &second.elements,
        )
        .unwrap();
        assert!(
            ambiguous
                .elements
                .iter()
                .all(|e| !e.control.follows(original))
        );
        let later = project(
            &json!({"elements":[button("B","z")]}),
            "grant-4",
            &ambiguous.elements,
        )
        .unwrap();
        assert!(
            ambiguous
                .elements
                .iter()
                .all(|e| !later.elements[0].control.follows(&e.control.reference))
        );
    }
}
