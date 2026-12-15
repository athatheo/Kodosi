use clap::Subcommand;
use serde_json::{Value, json};
use uuid::Uuid;

use super::Context;
use crate::{
    Error, Result,
    agents::Agent,
    protocol::{MeetingAction, MeetingTarget},
};

#[derive(Subcommand)]
pub(super) enum Action {
    /// List available call apps. Use room for the microphone alone or all for all Mac audio.
    Sources,
    /// Start a visible recording. The transcript opens on this session's canvas.
    Start {
        /// An app name from `kodosi meeting sources`, room, or all.
        source: String,
        /// The person confirmed that everyone speaking knows about the transcript.
        #[arg(long, required = true)]
        everyone_knows: bool,
        /// Keep the transcript without asking the agent to write notes.
        #[arg(long)]
        no_notes: bool,
    },
    /// Show the recording state and live transcript path.
    Status,
    /// Stop this session's recording and finish the transcript.
    Stop,
}

pub(super) fn command(action: Action, request: &str, context: &Context) -> Result<Value> {
    let target = if let Some(id) = super::this_session() {
        let id = Uuid::parse_str(&id).map_err(|_| Error::Stale)?;
        let session = context.session(id)?;
        let agent = session["program"]
            .as_str()
            .and_then(Agent::named)
            .ok_or_else(|| Error::Invalid(crate::agents::NO_RUNNING_AGENT.into()))?;
        Some(MeetingTarget {
            session_id: id.to_string(),
            incarnation_id: context.incarnation(id)?,
            agent,
        })
    } else if std::env::var_os(crate::dosi::TOKEN_VARIABLE).is_some() {
        None
    } else {
        return Err(Error::Invalid(
            "Run this in an agent session or Dosi on this Mac.".into(),
        ));
    };
    let action = match action {
        Action::Sources => MeetingAction::Sources,
        Action::Start {
            source,
            everyone_knows,
            no_notes,
        } => MeetingAction::Start {
            source,
            everyone_knows,
            notes: !no_notes,
        },
        Action::Status => MeetingAction::Status,
        Action::Stop => MeetingAction::Stop,
    };
    Ok(json!({"type":"meeting.control","requestId":request,"target":target,"action":action}))
}

pub(super) fn report(report: &Value) -> String {
    match report["state"].as_str() {
        Some("sources") => ["room", "all"]
            .into_iter()
            .chain(
                report["apps"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            )
            .collect::<Vec<_>>()
            .join("\n"),
        Some("preparing") => "Preparing to record. Check with `kodosi meeting status`.".to_owned(),
        Some("recording") => format!(
            "Recording {}.\nTranscript: {}",
            report["source"].as_str().unwrap_or_default(),
            report["file"].as_str().unwrap_or_default(),
        ),
        Some("stopping") => "Stopping and finishing the transcript.".to_owned(),
        Some("off") => "Not recording.".to_owned(),
        _ => report.to_string(),
    }
}
