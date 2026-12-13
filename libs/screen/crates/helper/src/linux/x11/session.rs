use std::sync::Arc;

use bytes::Bytes;
use screen::link::{
    self, Access, Away, Display, FromHelper, Notice, Source, Sources, ToHelper, VERSION,
};
use stream::{Region, viewer::Input};
use stream_encode::{Encoder, Settings};
use tokio::sync::mpsc;

use super::{
    Monitor, Server, Unreached,
    capture::{self, Capture, Wanted},
    desk::Desk,
};
use crate::{
    common::{Frames, lets_go, read, write},
    linux::{
        Told,
        away::Watch,
        hand::Hand,
        notice::Tray,
        session::{LOOK_EVERY, MESSAGES, same_size},
    },
};

pub(super) enum Event {
    Stopped,
    Changed,
    Failed(u64, String),
    Redraw,
    Copied { generation: u64, text: String },
    Desk(Result<Desk, String>),
    Unnoticed,
    Gone,
}

impl Told for Event {
    fn stopped() -> Self {
        Self::Stopped
    }

    fn changed() -> Self {
        Self::Changed
    }
}

pub(in crate::linux) async fn serve(token: String, server: Server, virtual_screen: bool) {
    let (say, saying) = mpsc::channel(MESSAGES);
    let writing = tokio::spawn(write(saying));
    let (events, hearing) = mpsc::unbounded_channel();
    let hand = Arc::<Hand>::default();
    let opening = async {
        capture::check(server)?;
        Desk::open(server, events.clone(), Arc::clone(&hand)).await
    };
    let watching = async {
        if virtual_screen {
            return None;
        }
        Some(Watch::start(events.clone()).await)
    };
    let (desk, watch) = tokio::join!(opening, watching);
    let desk = match desk {
        Ok(desk) => desk,
        Err(problem) => {
            drop(
                say.send(link::json(&FromHelper::Failed {
                    generation: None,
                    problem,
                }))
                .await,
            );
            drop(say);
            drop(writing.await);
            return;
        }
    };
    let tray = (!virtual_screen).then(|| {
        let unnoticed = events.clone();
        Tray::start(
            events.clone(),
            Some(Arc::new(move || drop(unnoticed.send(Event::Unnoticed)))),
        )
    });
    let mut session = Session {
        server,
        say,
        events,
        desk: Some(desk),
        opening: false,
        watch,
        tray,
        hand,
        access: Access::default(),
        away: None,
        watched: false,
        monitors: Vec::new(),
        sources: Sources::default(),
        capture: None,
        frames: None,
        copied: None,
    };
    session.hello(token).await;
    session.run(hearing).await;
}

struct Session {
    server: Server,
    say: mpsc::Sender<Bytes>,
    events: mpsc::UnboundedSender<Event>,
    desk: Option<Desk>,
    opening: bool,
    watch: Option<Watch>,
    tray: Option<Tray>,
    hand: Arc<Hand>,
    access: Access,
    away: Option<Away>,
    watched: bool,
    monitors: Vec<Monitor>,
    sources: Sources,
    capture: Option<Capture>,
    frames: Option<Arc<Frames>>,
    copied: Option<String>,
}

impl Session {
    async fn hello(&mut self, token: String) {
        self.away = self.watch.as_ref().and_then(Watch::away);
        self.access = self.granted();
        self.tell(FromHelper::Hello {
            token,
            version: VERSION,
            encodable: Encoder::encodable(),
            largest: Encoder::largest(),
            access: self.access,
            away: self.away,
        })
        .await;
        self.look().await;
    }

    fn granted(&self) -> Access {
        Access {
            screen: true,
            input: self.desk.as_ref().is_some_and(Desk::takes_input),
        }
    }

    async fn run(&mut self, mut events: mpsc::UnboundedReceiver<Event>) {
        let (heard, mut hearing) = mpsc::channel(MESSAGES);
        tokio::spawn(read(heard));
        let mut looking = tokio::time::interval(LOOK_EVERY);
        looking.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                said = hearing.recv() => {
                    let Some(said) = said else {
                        break;
                    };
                    if !self.hear(said).await {
                        break;
                    }
                }
                Some(event) = events.recv() => {
                    if !self.event(event).await {
                        break;
                    }
                }
                _ = looking.tick() => self.look().await,
            }
        }
        self.stop().await;
        if let Some(tray) = &mut self.tray {
            tray.end().await;
        }
    }

    async fn hear(&mut self, said: ToHelper) -> bool {
        match said {
            ToHelper::Capture {
                generation,
                source,
                size,
                region,
                width,
                height,
                format,
                bitrate,
                pace,
            } => {
                let settings = Settings {
                    format,
                    bitrate,
                    pace,
                };
                let shown =
                    self.capture(generation, source, size, region, (width, height), settings);
                if let Err(problem) = shown.await {
                    self.fail(generation, problem).await;
                }
            }
            ToHelper::Stop => self.stop().await,
            ToHelper::Keyframe => self.with_frames(|f| f.lock().encoder.want_key()),
            ToHelper::Recover { marks } => self.with_frames(|f| f.lock().encoder.recover(&marks)),
            ToHelper::Held { marks } => self.with_frames(|f| f.lock().encoder.held(&marks)),
            ToHelper::Bitrate { bitrate } => {
                self.with_frames(|f| f.configure(|s| s.bitrate = bitrate))
            }
            ToHelper::Pace { pace } => self.with_frames(|f| f.configure(|s| s.pace = pace)),
            ToHelper::Input { input } => self.play(input),
            ToHelper::Notice { notice } => self.notice(notice).await,
            ToHelper::Clipboard { text } => {
                if !self.watched || self.away.is_some() || !self.access.screen {
                    return true;
                }
                self.copied = Some(text.clone());
                if let Some(desk) = &self.desk {
                    desk.put(text).await;
                }
            }
            ToHelper::Ask => {}
            ToHelper::Look => {
                self.access = self.granted();
                self.tell(FromHelper::Access {
                    access: self.access,
                })
                .await;
            }
            ToHelper::Quit => return false,
        }
        true
    }

    async fn capture(
        &mut self,
        generation: u64,
        source: Source,
        size: (f64, f64),
        region: Option<Region>,
        pixels: (u32, u32),
        settings: Settings,
    ) -> Result<(), String> {
        let Source::Display { id } = source else {
            return Err("Kodosi Screen shares displays on Linux, not windows".to_owned());
        };
        let monitor = display(&self.monitors, id).ok_or("the display is gone")?;
        if !same_size(monitor.size(), size) {
            return Ok(());
        }
        let desk = self.desk.as_ref().ok_or("the X server does not answer")?;
        let wanted = Wanted {
            monitor,
            region,
            width: pixels.0,
            height: pixels.1,
        };
        if let (Some(capture), Some(frames)) = (&self.capture, &self.frames)
            && frames.generation == generation
        {
            frames.configure(|current| *current = settings);
            capture.update(wanted);
            return Ok(());
        }
        if let Some(earlier) = self.capture.take() {
            desk.copies(None);
            earlier.stop().await;
        }
        let frames = Frames::new(
            generation,
            settings,
            self.say.clone(),
            self.events.clone(),
            Event::Failed,
            || Event::Redraw,
            Encoder::new,
        );
        self.frames = Some(Arc::clone(&frames));
        let started = Capture::start(
            self.server,
            id,
            wanted,
            frames,
            self.say.clone(),
            self.events.clone(),
            Arc::clone(&self.hand),
        );
        self.capture = Some(started.await?);
        desk.copies(Some(generation));
        Ok(())
    }

    async fn stop(&mut self) {
        if let Some(desk) = &self.desk {
            desk.copies(None);
            desk.let_go();
        }
        self.copied = None;
        self.frames = None;
        if let Some(capture) = self.capture.take() {
            capture.stop().await;
        }
    }

    async fn fail(&mut self, generation: u64, problem: String) {
        self.stop().await;
        self.tell(FromHelper::Failed {
            generation: Some(generation),
            problem,
        })
        .await;
        self.look().await;
    }

    fn with_frames(&self, work: impl FnOnce(&Frames)) {
        if let Some(frames) = &self.frames {
            work(frames);
        }
    }

    fn play(&self, input: Input) {
        if !self.access.input || (self.hand.busy() && !lets_go(&input)) {
            return;
        }
        let (Some(capture), Some(desk)) = (&self.capture, &self.desk) else {
            return;
        };
        if let Some(monitor) = display(&self.monitors, capture.display) {
            desk.play(input, monitor.origin());
        }
    }

    fn show(&self, notice: Option<Notice>) {
        if let Some(tray) = &self.tray {
            tray.show(notice);
        }
    }

    async fn notice(&mut self, notice: Option<Notice>) {
        let first = notice.is_some() && !self.watched;
        self.watched = notice.is_some();
        self.show(notice);
        if !self.watched {
            self.stop().await;
            return;
        }
        if first && let Some(watch) = &self.watch {
            watch.wake();
        }
    }

    async fn event(&mut self, event: Event) -> bool {
        match event {
            Event::Stopped => {
                self.stop().await;
                self.show(None);
                self.tell(FromHelper::Stopped).await;
            }
            Event::Changed => self.look().await,
            Event::Failed(generation, problem) => {
                if self
                    .frames
                    .as_ref()
                    .is_some_and(|frames| frames.generation == generation)
                {
                    self.fail(generation, problem).await;
                }
            }
            Event::Redraw => {
                if let Some(capture) = &self.capture {
                    capture.redraw();
                }
            }
            Event::Copied { generation, text } => {
                if self.watched
                    && self.away.is_none()
                    && self.access.screen
                    && self
                        .frames
                        .as_ref()
                        .is_some_and(|frames| frames.generation == generation)
                    && self.copied.as_ref() != Some(&text)
                {
                    self.copied = Some(text.clone());
                    self.tell(FromHelper::Copied { generation, text }).await;
                }
            }
            Event::Desk(opened) => {
                self.opening = false;
                if let Ok(desk) = opened {
                    self.desk = Some(desk);
                    self.look().await;
                }
            }
            Event::Unnoticed => self.tell(FromHelper::Unnoticed).await,
            Event::Gone => {
                self.tell(FromHelper::Failed {
                    generation: None,
                    problem: Unreached::Gone.to_string(),
                })
                .await;
                return false;
            }
        }
        true
    }

    async fn look(&mut self) {
        if self.desk.as_ref().is_some_and(|desk| !desk.serves()) {
            self.desk = None;
        }
        if self.desk.is_none() && !self.opening {
            self.opening = true;
            let (server, events, hand) = (self.server, self.events.clone(), Arc::clone(&self.hand));
            tokio::spawn(async move {
                let opened = Desk::open(server, events.clone(), hand).await;
                drop(events.send(Event::Desk(opened)));
            });
        }
        let access = self.granted();
        if access != self.access {
            self.access = access;
            self.tell(FromHelper::Access { access }).await;
        }
        let away = self.watch.as_ref().and_then(Watch::away);
        if away.is_none()
            && let Some(desk) = &self.desk
        {
            let monitors = desk.monitors().await;
            if !monitors.is_empty() {
                let sources = sources(&monitors);
                self.monitors = monitors;
                if sources != self.sources {
                    self.sources = sources.clone();
                    self.tell(FromHelper::Sources { sources }).await;
                }
            }
        }
        if away != self.away {
            self.away = away;
            self.tell(FromHelper::Away { away }).await;
        }
    }

    async fn tell(&self, message: FromHelper) {
        drop(self.say.send(link::json(&message)).await);
    }
}

fn sources(monitors: &[Monitor]) -> Sources {
    Sources {
        displays: (1..)
            .zip(monitors)
            .map(|(id, monitor)| Display {
                id,
                width: f64::from(monitor.width),
                height: f64::from(monitor.height),
                scale: 1.0,
            })
            .collect(),
        windows: Vec::new(),
    }
}

fn display(monitors: &[Monitor], id: u32) -> Option<Monitor> {
    monitors
        .get(usize::try_from(id.checked_sub(1)?).ok()?)
        .copied()
}
