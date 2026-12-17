use std::collections::HashMap;

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::{CancellationToken, DropGuard};
use uuid::Uuid;

use super::{Completion, Runtime};
use crate::{
    Command, Error, Event, EventBody, Result,
    protocol::ListenSide,
    speech::{self, Feed, Frame, Input, Recognition, Settings, Source, Transcript},
};

struct Stream {
    consumer: Uuid,
    instance: Uuid,
    send: mpsc::Sender<Input>,
    _cancel: DropGuard,
    meeting: Option<(String, ListenSide)>,
}

pub(super) struct Message {
    stream: String,
    instance: Uuid,
    frame: Frame,
}

pub(super) struct Speech {
    revision: u64,
    settings: Settings,
    reading: bool,
    saving: bool,
    refresh: bool,
    streams: HashMap<String, Stream>,
    send: mpsc::Sender<Message>,
    receive: mpsc::Receiver<Message>,
}

impl Default for Speech {
    fn default() -> Self {
        let (send, receive) = mpsc::channel(64);
        Self {
            revision: 0,
            settings: Settings::default(),
            reading: false,
            saving: false,
            refresh: false,
            streams: HashMap::new(),
            send,
            receive,
        }
    }
}

impl Speech {
    pub(super) fn state(&self) -> Value {
        let settings = &self.settings;
        json!(EventBody::SpeechState {
            revision: self.revision,
            configured: settings.key.is_some(),
            enabled: settings.enabled,
            region: settings.region,
            voice: settings.voice.clone(),
        })
    }

    pub(super) async fn receive(&mut self) -> Option<Message> {
        self.receive.recv().await
    }
}

impl Runtime {
    pub(super) fn speech_client(&self, revision: u64) -> Result<speech::Client> {
        if self.speech.revision != revision || self.approved_account().is_none() {
            return Err(Error::Stale);
        }
        self.speech
            .settings
            .client(self.network.inner.http.websocket_tls.clone())
    }

    pub(super) fn speech_refresh(&mut self) {
        let Some((account, _)) = self.approved_account() else {
            return;
        };
        if self.speech.reading || self.speech.saving {
            self.speech.refresh = true;
            return;
        }
        self.speech.reading = true;
        let network = self.network.clone();
        self.spawn(async move {
            let result = network
                .speech_read(&account.to_string())
                .await
                .map_err(Error::from);
            Completion::Speech {
                request: None,
                result,
            }
        });
    }

    pub(super) fn speech_updated(
        &mut self,
        request: Option<String>,
        result: Result<(u64, Settings)>,
    ) {
        if request.is_some() {
            self.speech.saving = false;
        } else {
            self.speech.reading = false;
            let opt_out = matches!(&result, Ok((version, settings))
                if *version >= self.speech.revision && !settings.enabled);
            if !opt_out && std::mem::take(&mut self.speech.refresh) {
                self.speech_refresh();
                return;
            }
        }
        let result = result.and_then(|(version, settings)| {
            if version < self.speech.revision || self.approved_account().is_none() {
                return Err(Error::Stale);
            }
            if version != self.speech.revision || self.speech.settings != settings {
                self.speech_cancel_all();
                self.speech.revision = version;
                self.speech.settings = settings;
                self.emit(self.speech.state());
            }
            Ok(())
        });
        if let Some(id) = request {
            match result {
                Ok(()) => self
                    .emit(json!({"type":"speech.result","requestId":id,"operation":"speech.save"})),
                Err(error) => {
                    self.emit(json!({"type":"speech.error","requestId":id,"operation":"speech.save","message":error.text()}));
                    if !matches!(error, Error::Stale) {
                        self.speech.refresh = true;
                    }
                }
            }
        } else if result.is_err() && self.speech.settings.enabled {
            self.speech_disable();
        }
        if std::mem::take(&mut self.speech.refresh) {
            self.speech_refresh();
        }
    }

    fn speech_disable(&mut self) {
        self.speech.settings.enabled = false;
        self.speech_cancel_all();
        self.emit(self.speech.state());
    }

    pub(super) fn speech_unapproved(&mut self) {
        if self.speech.revision != 0 {
            self.speech_cancel_all();
            self.speech.settings = Settings::default();
            self.speech.revision = 0;
            self.emit(self.speech.state());
        }
    }

    fn speech_cancel_all(&mut self) {
        #[cfg(feature = "talk")]
        if self.talk.uses_soniox() {
            self.talk_end(None);
        }
        for (stream, owner) in std::mem::take(&mut self.speech.streams) {
            self.speech_closed(&owner, stream, Some(Error::Stale));
        }
    }

    pub(super) fn speech_command(
        &mut self,
        command: &Command,
        consumer: Uuid,
        lifetime: CancellationToken,
    ) -> Result<()> {
        match command {
            Command::SpeechSave {
                request_id,
                revision,
                enabled,
                region,
                voice,
                key,
                remove,
            } => {
                let (account, _) = self.approved_account().ok_or(Error::Stale)?;
                if *revision != self.speech.revision {
                    return Err(Error::Stale);
                }
                if self.speech.saving {
                    return Err(Error::Busy);
                }
                self.job_capacity()?;
                let settings = if *remove {
                    Settings::default()
                } else if !enabled {
                    Settings {
                        enabled: false,
                        ..self.speech.settings.clone()
                    }
                } else {
                    if key.is_none() && *region != self.speech.settings.region {
                        return Err(speech::invalid_key());
                    }
                    Settings {
                        enabled: *enabled,
                        key: key.clone().or_else(|| self.speech.settings.key.clone()),
                        region: *region,
                        voice: voice.trim().to_owned(),
                    }
                };
                settings.validate()?;
                let client = if settings.enabled {
                    Some(settings.client(self.network.inner.http.websocket_tls.clone())?)
                } else {
                    self.speech_disable();
                    None
                };
                let network = self.network.clone();
                let (request, revision) = (Some(request_id.clone()), *revision);
                self.speech.saving = true;
                self.speech.refresh |= self.speech.reading;
                self.spawn(async move {
                    let result = async {
                        if let Some(client) = client {
                            client.check().await?;
                        }
                        network
                            .speech_save(&account.to_string(), revision, &settings)
                            .await?;
                        let next = revision
                            .checked_add(1)
                            .ok_or_else(|| Error::Invalid("Invalid speech settings.".into()))?;
                        Ok((next, settings))
                    }
                    .await;
                    Completion::Speech { request, result }
                });
            }
            Command::SpeechOpen {
                revision,
                stream,
                source,
                ..
            } => {
                let client = self.speech_client(*revision)?;
                if self.speech.streams.len() >= 4 || self.speech.streams.contains_key(stream) {
                    return Err(Error::Busy);
                }
                let meeting = if let Source::Meeting { call, side, .. } = source {
                    #[cfg(feature = "host")]
                    if !self.is_meeting_app(consumer, call) {
                        return Err(Error::Stale);
                    }
                    #[cfg(not(feature = "host"))]
                    {
                        let _ = (call, side);
                        return Err(Error::Stale);
                    }
                    #[cfg(feature = "host")]
                    Some((call.clone(), *side))
                } else {
                    None
                };
                let instance = Uuid::now_v7();
                let (send, input) = mpsc::channel(128);
                let cancel = lifetime.child_token();
                self.speech.streams.insert(
                    stream.clone(),
                    Stream {
                        consumer,
                        instance,
                        send,
                        _cancel: cancel.clone().drop_guard(),
                        meeting,
                    },
                );
                let (source, stream, tx) =
                    (source.clone(), stream.clone(), self.speech.send.clone());
                tokio::spawn(async move {
                    let message = |frame| Message {
                        stream: stream.clone(),
                        instance,
                        frame,
                    };
                    let deliver = |frame| tx.try_send(message(frame)).map_err(|_| Error::Busy);
                    let problem = run(client, source, input, &cancel, deliver)
                        .await
                        .err()
                        .map(|error| error.text());
                    drop(tx.send(message(Frame::Closed { problem })).await);
                });
                self.result(command);
            }
            Command::SpeechFeed { stream, feed, .. } => {
                let Some(owner) = self
                    .speech
                    .streams
                    .get(stream)
                    .filter(|s| s.consumer == consumer)
                else {
                    return Ok(());
                };
                let input = match feed {
                    Feed::Cancel => {
                        if let Some(owner) = self.speech.streams.remove(stream) {
                            self.speech_closed(&owner, stream.clone(), Some(Error::Stale));
                        }
                        return Ok(());
                    }
                    Feed::Audio { data } => BASE64
                        .decode(data)
                        .ok()
                        .filter(|pcm| !pcm.is_empty() && pcm.len() <= 32_000 && pcm.len() % 2 == 0)
                        .map(Input::Audio),
                    Feed::Flush => Some(Input::Flush),
                    Feed::Finish => Some(Input::Finish),
                };
                if !input.is_some_and(|i| owner.send.try_send(i).is_ok())
                    && let Some(owner) = self.speech.streams.remove(stream)
                {
                    self.speech_closed(&owner, stream.clone(), Some(Error::Busy));
                }
            }
            _ => return Err(Error::Stale),
        }
        Ok(())
    }

    fn speech_emit(&self, consumer: Uuid, stream: String, frame: Frame) {
        self.send_event(Event {
            account_user_id: self.scope.user.clone(),
            account_epoch: self.scope.epoch,
            recipient: Some(consumer),
            event: EventBody::SpeechFrame { stream, frame },
        });
    }

    fn speech_closed(&mut self, owner: &Stream, stream: String, error: Option<Error>) {
        #[cfg(feature = "host")]
        if error.is_some()
            && let Some((call, _)) = &owner.meeting
        {
            self.meeting_incomplete(call);
        }
        self.speech_emit(
            owner.consumer,
            stream,
            Frame::Closed {
                problem: error.map(|e| e.text()),
            },
        );
    }

    pub(super) fn speech_message(&mut self, message: Message) {
        let Message {
            stream,
            instance,
            frame,
        } = message;
        let Some(owner) = self
            .speech
            .streams
            .get(&stream)
            .filter(|s| s.instance == instance)
        else {
            return;
        };
        let consumer = owner.consumer;
        if let Frame::Closed { problem } = frame {
            if let Some(owner) = self.speech.streams.remove(&stream) {
                self.speech_closed(&owner, stream, problem.map(Error::Text));
            }
        } else if let Frame::Heard { words, until } = frame {
            let Some((call, side)) = owner.meeting.clone() else {
                return;
            };
            #[cfg(feature = "host")]
            if let Err(error) = self.hear_meeting(consumer, &call, side, words, until)
                && let Some(owner) = self.speech.streams.remove(&stream)
            {
                self.speech_closed(&owner, stream, Some(error));
            }
            #[cfg(not(feature = "host"))]
            drop((call, side, words, until));
        } else {
            self.speech_emit(consumer, stream, frame);
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn stop_meeting_speech(&mut self, call: &str) -> bool {
        let stopped: Vec<_> = self
            .speech
            .streams
            .extract_if(|_, s| s.meeting.as_ref().is_some_and(|(id, _)| id == call))
            .collect();
        let interrupted = !stopped.is_empty();
        for (stream, owner) in stopped {
            self.speech_closed(&owner, stream, None);
        }
        interrupted
    }
}

async fn run(
    client: speech::Client,
    source: Source,
    input: mpsc::Receiver<Input>,
    cancel: &CancellationToken,
    output: impl Fn(Frame) -> Result<()>,
) -> Result<()> {
    let (mode, languages) = match source {
        Source::Read { text, language } => {
            let mut voice = cancel
                .run_until_cancelled(speech::Synthesis::connect(&client))
                .await
                .ok_or(Error::Stopped)??;
            let languages = speech::hints(&[language]);
            let language = languages.first().map_or("en", String::as_str);
            let reading = speech::speak(&mut voice, &text, language, false, None, |audio, _| {
                output(Frame::Audio {
                    data: BASE64.encode(audio),
                })
            });
            let result = cancel.run_until_cancelled(reading).await;
            voice.close().await;
            return result.ok_or(Error::Stopped)?;
        }
        Source::Dictation { languages } => (Recognition::Dictation, languages),
        Source::Meeting {
            side, languages, ..
        } => (
            Recognition::Meeting {
                speakers: side == ListenSide::Others,
            },
            languages,
        ),
    };
    speech::listen(client, mode, languages, input, cancel, |result| {
        output(match result {
            Transcript::Phrase {
                text,
                settled,
                start,
                end,
                language,
            } => Frame::Words {
                text,
                settled,
                start,
                end,
                language,
            },
            Transcript::Meeting { words, until } => Frame::Heard { words, until },
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        protocol::CommandEnvelope,
        speech::{ProjectKey, Region},
    };

    #[tokio::test]
    async fn losing_device_approval_stops_speech_without_a_change_of_account() {
        let (mut runtime, _root) = crate::runtime::tests::registry_fixture();
        let user = Uuid::now_v7().to_string();
        let identity = |enrolled| crate::network::Identity {
            user_id: user.clone(),
            device_id: "phone".into(),
            display_name: "You".into(),
            enrolled,
        };
        runtime.network.assume_identity(identity(true));
        runtime.synchronize_account().unwrap();
        let epoch = runtime.scope.epoch;
        let settings = Settings {
            enabled: true,
            key: Some(ProjectKey("not-a-real-speech-credential".into())),
            ..Settings::default()
        };
        runtime.speech_updated(None, Ok((1, settings)));
        let active = CancellationToken::new();
        let (send, _input) = mpsc::channel(1);
        runtime.speech.streams.insert(
            Uuid::now_v7().to_string(),
            Stream {
                consumer: Uuid::now_v7(),
                instance: Uuid::now_v7(),
                send,
                _cancel: active.clone().drop_guard(),
                meeting: None,
            },
        );

        runtime.network.assume_identity(identity(false));
        runtime.synchronize_account().unwrap();
        assert_eq!(runtime.scope.epoch, epoch);
        assert!(active.is_cancelled());
        assert!(runtime.speech.settings.key.is_none());
        assert!(!runtime.speech.settings.enabled);
    }

    #[test]
    fn speech_credentials_never_appear_in_debug_text_or_settings_events() {
        let key = "not-a-real-speech-credential";
        let command = Command::SpeechSave {
            request_id: Uuid::now_v7().to_string(),
            revision: 0,
            enabled: true,
            region: Region::Us,
            voice: "Emma".into(),
            key: Some(ProjectKey(key.into())),
            remove: false,
        };
        let envelope = CommandEnvelope {
            account_user_id: Some(Uuid::now_v7().to_string()),
            account_epoch: 1,
            computer: None,
            command,
        };
        let mut speech = Speech::default();
        speech.settings.key = Some(ProjectKey(key.into()));
        assert!(!format!("{envelope:?}").contains(key));
        assert!(!speech.state().to_string().contains(key));
        assert!(!envelope.command.runs_on_other_computers());
    }
}
