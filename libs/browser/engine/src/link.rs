use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

use futures_util::{SinkExt as _, StreamExt as _};
use shared_browser::link::{Address, EncodedFrame, EngineTab, FromEngine, ToEngine};
use stream::{Encoded, FrameKind};
use tokio::sync::{Notify, mpsc};
use tokio_tungstenite::tungstenite::Message;

const REPORTS_WAITING: usize = 1024;
const FRAMES_WAITING: usize = 4;

#[derive(Clone)]
pub(crate) struct Link {
    reports: mpsc::Sender<Message>,
    layers: Arc<Layers>,
    frames: mpsc::Sender<Queued>,
    pub(crate) sound: mpsc::Sender<crate::sound::Chunk>,
    active: Arc<Mutex<HashMap<i64, Active>>>,
}

// A static page may never paint again. Keep the newest display update per
// window independently of the bounded queue of ordinary browser events.
#[derive(Default)]
struct Layers {
    pending: Mutex<VecDeque<(i64, Message)>>,
    ready: Notify,
}

impl Layers {
    fn replace(&self, window: i64, update: Option<Message>) {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        pending.retain(|(id, _)| *id != window);
        if let Some(update) = update {
            pending.push_back((window, update));
            self.ready.notify_one();
        }
    }

    async fn next(&self) -> Message {
        loop {
            self.ready.notified().await;
            let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((_, message)) = pending.pop_front() {
                if !pending.is_empty() {
                    self.ready.notify_one();
                }
                return message;
            }
        }
    }
}

#[derive(Default)]
struct Active {
    tab: i64,
    video: Option<Arc<()>>,
    preview: Option<Arc<()>>,
}

impl Active {
    fn producer(&mut self, still: bool) -> &mut Option<Arc<()>> {
        if still {
            &mut self.preview
        } else {
            &mut self.video
        }
    }
}

struct Queued {
    lifetime: Weak<()>,
    message: Message,
}

impl Queued {
    fn current(self) -> Option<Message> {
        (self.lifetime.strong_count() != 0).then_some(self.message)
    }
}

impl Link {
    pub(crate) fn tabs(&self, tabs: Vec<EngineTab>) -> bool {
        self.send(&FromEngine::Tabs { tabs })
    }

    pub(crate) fn forget_layer(&self, window: i64) {
        self.layers.replace(window, None);
    }

    pub(crate) fn send(&self, report: &FromEngine) -> bool {
        if let FromEngine::Layer { window, .. } | FromEngine::NoLayer { window, .. } = report {
            let Ok(text) = serde_json::to_string(report) else {
                return false;
            };
            self.layers.replace(*window, Some(Message::text(text)));
            return true;
        }
        let Ok(room) = self.reports.try_reserve() else {
            return false;
        };
        let Ok(text) = serde_json::to_string(report) else {
            return false;
        };
        // Reports take priority on the socket. Retire the previous
        // selection's pictures before publishing the new tabs.
        if let FromEngine::Tabs { tabs } = report {
            let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
            *active = tabs
                .iter()
                .filter(|tab| tab.selection.is_some())
                .map(|tab| {
                    let page = active
                        .remove(&tab.window)
                        .filter(|page| page.tab == tab.id)
                        .unwrap_or_else(|| Active {
                            tab: tab.id,
                            ..Active::default()
                        });
                    (tab.window, page)
                })
                .collect();
        }
        room.send(Message::text(text));
        true
    }

    pub(crate) fn stop(&self, window: i64, still: bool) {
        if let Some(page) = self
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(&window)
        {
            page.producer(still).take();
        }
    }

    pub(crate) fn pictures(&self, window: i64, tab: i64, still: bool) -> Option<Arc<Pictures>> {
        let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        let page = active.get_mut(&window).filter(|page| page.tab == tab)?;
        let lifetime = page.producer(still).insert(Arc::default());
        Some(Arc::new(Pictures {
            window,
            still,
            link: self.clone(),
            lifetime: Arc::downgrade(lifetime),
            broken: AtomicBool::new(false),
        }))
    }
}

pub(crate) struct Pictures {
    window: i64,
    still: bool,
    link: Link,
    lifetime: Weak<()>,
    broken: AtomicBool,
}

impl stream_encode::Output for Pictures {
    fn frame(&self, picture: Encoded) -> bool {
        if self.lifetime.strong_count() == 0 {
            // A retired encoder has nothing to repair.
            return true;
        }
        if picture.kind != FrameKind::Key && self.broken.load(Ordering::Acquire) {
            return false;
        }
        if picture.is_tile() && self.link.frames.capacity() < 2 {
            return false;
        }
        let Ok(room) = self.link.frames.try_reserve() else {
            if !picture.is_tile() {
                self.broken.store(true, Ordering::Release);
            }
            return false;
        };
        let frame = EncodedFrame {
            window: self.window,
            still: self.still,
            picture,
        };
        room.send(Queued {
            lifetime: self.lifetime.clone(),
            message: Message::binary(frame.to_message()),
        });
        self.broken.store(false, Ordering::Release);
        true
    }

    fn failed(&self, problem: String) {
        // Order failures with selection changes, including a quick
        // restart on the same tab. A preview has no video to restart.
        if self.still {
            return;
        }
        let _active = self
            .link
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.lifetime.strong_count() != 0 {
            self.link.send(&FromEngine::Failed {
                window: self.window,
                problem,
            });
        }
    }
}

pub(crate) fn connect(address: Address) -> Link {
    let (reports, waiting_reports) = mpsc::channel(REPORTS_WAITING);
    let (frames, waiting_frames) = mpsc::channel(FRAMES_WAITING);
    let (sound, hearing) = mpsc::channel(6);
    let layers = Arc::<Layers>::default();
    let updates = Arc::clone(&layers);
    let started = std::thread::Builder::new()
        .name("kodosi-link".to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            if let Ok(runtime) = runtime {
                runtime.block_on(carry(
                    address,
                    waiting_reports,
                    waiting_frames,
                    hearing,
                    updates,
                ));
            }
            crate::engine::post(ToEngine::Quit);
        });
    if started.is_err() {
        crate::engine::post(ToEngine::Quit);
    }
    Link {
        reports,
        layers,
        sound,
        frames,
        active: Arc::default(),
    }
}

async fn carry(
    address: Address,
    mut reports: mpsc::Receiver<Message>,
    mut frames: mpsc::Receiver<Queued>,
    mut hearing: mpsc::Receiver<crate::sound::Chunk>,
    layers: Arc<Layers>,
) {
    let url = format!("ws://127.0.0.1:{}{}", address.port, address.path());
    let Ok((socket, _)) = tokio_tungstenite::connect_async(url).await else {
        return;
    };
    let (mut sink, mut source) = socket.split();
    loop {
        let outgoing = tokio::select! {
            biased;
            incoming = source.next() => match incoming {
                Some(Ok(Message::Text(text))) => {
                    if let Ok(command) = serde_json::from_str::<ToEngine>(&text) {
                        crate::engine::post(command);
                    }
                    continue;
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => continue,
            },
            layer = layers.next() => Some(layer),
            report = reports.recv() => report,
            media = next_media(&mut frames, &mut hearing) => media,
        };
        let Some(outgoing) = outgoing else { return };
        if sink.send(outgoing).await.is_err() {
            return;
        }
    }
}

// Reports precede media. Give pictures and audio equal access when
// several windows are producing both, skipping retired producers.
async fn next_media(
    frames: &mut mpsc::Receiver<Queued>,
    hearing: &mut mpsc::Receiver<crate::sound::Chunk>,
) -> Option<Message> {
    loop {
        let message = tokio::select! {
            chunk = hearing.recv() => chunk?.encode().map(Message::binary),
            frame = frames.recv() => frame?.current(),
        };
        if message.is_some() {
            return message;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stream_encode::Output as _;

    fn connected() -> (Link, mpsc::Receiver<Message>, mpsc::Receiver<Queued>) {
        let (reports, waiting_reports) = mpsc::channel(4);
        let (frames, waiting_frames) = mpsc::channel(4);
        (
            Link {
                reports,
                layers: Arc::default(),
                sound: mpsc::channel(1).0,
                frames,
                active: Arc::default(),
            },
            waiting_reports,
            waiting_frames,
        )
    }

    fn active(window: i64, id: i64) -> EngineTab {
        EngineTab {
            window,
            id,
            target: None,
            title: String::new(),
            address: String::new(),
            selection: Some(1),
            loading: false,
            blocked: 0,
        }
    }

    fn picture(kind: FrameKind) -> Encoded {
        Encoded {
            kind,
            codec: stream::Codec::H264,
            detail: None,
            mark: None,
            region: None,
            data: b"frame".as_slice().into(),
        }
    }

    #[test]
    fn returning_to_a_tab_cannot_revive_old_frames_or_break_the_other_window() {
        let (link, _reports, mut frames) = connected();
        assert!(link.tabs(vec![active(1, 11), active(2, 22)]));
        let video = link.pictures(1, 11, false).unwrap();
        let preview = link.pictures(1, 11, true).unwrap();
        let other = link.pictures(2, 22, false).unwrap();
        for output in [&video, &preview, &other] {
            assert!(output.frame(picture(FrameKind::Key)));
        }
        assert!(link.tabs(vec![active(1, 12), active(2, 22)]));
        assert!(link.pictures(1, 11, false).is_none());
        assert!(link.tabs(vec![active(1, 11), active(2, 22)]));
        assert!(frames.try_recv().unwrap().current().is_none());
        assert!(frames.try_recv().unwrap().current().is_none());
        assert!(frames.try_recv().unwrap().current().is_some());
        assert!(video.frame(picture(FrameKind::Key)));
        assert!(frames.try_recv().is_err());
        assert!(other.frame(picture(FrameKind::Delta)));
        assert!(frames.try_recv().unwrap().current().is_some());
        let resumed = link.pictures(1, 11, false).unwrap();
        assert!(resumed.frame(picture(FrameKind::Key)));
        assert!(frames.try_recv().unwrap().current().is_some());
    }

    #[tokio::test]
    async fn a_full_report_queue_preserves_one_current_mapping_for_each_open_window() {
        let (link, _reports, _frames) = connected();
        for _ in 0..4 {
            assert!(link.tabs(Vec::new()));
        }
        assert!(!link.tabs(Vec::new()));
        for revision in 1..=20 {
            for window in 1..=3 {
                assert!(link.send(&FromEngine::Layer {
                    window,
                    context: 7,
                    revision
                }));
            }
        }
        link.forget_layer(2);
        assert_eq!(link.layers.pending.lock().unwrap().len(), 2);
        for window in [1, 3] {
            let message = link.layers.next().await;
            let said: FromEngine = serde_json::from_str(message.to_text().unwrap()).unwrap();
            assert_eq!(
                said,
                FromEngine::Layer {
                    window,
                    context: 7,
                    revision: 20
                }
            );
        }
        assert!(link.layers.pending.lock().unwrap().is_empty());
    }

    #[test]
    fn a_full_report_queue_keeps_the_current_capture_until_the_switch_is_sent() {
        let (link, mut reports, mut frames) = connected();
        for _ in 0..4 {
            assert!(link.tabs(vec![active(1, 11)]));
        }
        let first = link.pictures(1, 11, false).unwrap();
        assert!(!link.tabs(vec![active(1, 22)]));
        assert!(first.frame(picture(FrameKind::Key)));
        assert!(frames.try_recv().unwrap().current().is_some());
        reports.try_recv().unwrap();
        assert!(link.tabs(vec![active(1, 22)]));
        assert!(link.pictures(1, 11, false).is_none());
        assert!(link.pictures(1, 22, false).is_some());
    }

    #[test]
    fn restarting_video_on_the_same_tab_retires_only_the_previous_encoder() {
        let (link, mut reports, mut frames) = connected();
        assert!(link.tabs(vec![active(1, 11)]));
        reports.try_recv().unwrap();
        let first = link.pictures(1, 11, false).unwrap();
        let preview = link.pictures(1, 11, true).unwrap();
        assert!(first.frame(picture(FrameKind::Key)));
        let second = link.pictures(1, 11, false).unwrap();
        assert!(frames.try_recv().unwrap().current().is_none());
        first.failed("late callback".into());
        assert!(reports.try_recv().is_err());
        assert!(second.frame(picture(FrameKind::Key)));
        assert!(preview.frame(picture(FrameKind::Key)));
        link.stop(1, false);
        assert!(frames.try_recv().unwrap().current().is_none());
        assert!(frames.try_recv().unwrap().current().is_some());
        second.failed("already stopped".into());
        assert!(reports.try_recv().is_err());
    }

    #[test]
    fn losing_a_frame_requires_a_key_on_that_encoder_only() {
        let (link, _reports, mut frames) = connected();
        assert!(link.tabs(vec![active(1, 11), active(2, 22)]));
        let first = link.pictures(1, 11, false).unwrap();
        let other = link.pictures(2, 22, false).unwrap();
        for _ in 0..4 {
            assert!(first.frame(picture(FrameKind::Key)));
        }
        assert!(!first.frame(picture(FrameKind::Delta)));
        while frames.try_recv().is_ok() {}
        assert!(!first.frame(picture(FrameKind::Delta)));
        assert!(other.frame(picture(FrameKind::Delta)));
        assert!(first.frame(picture(FrameKind::Key)));
        assert!(first.frame(picture(FrameKind::Delta)));
    }
}
