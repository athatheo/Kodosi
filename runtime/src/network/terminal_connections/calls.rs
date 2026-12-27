//! Questions from one computer to another, each on a connection of its own that waits for the next.

use std::{collections::BTreeMap, time::Duration};

use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use super::{channel::Channel, link::Pipe, wire::Frame};
use crate::network::{BackendClient, Error, Result, connection_lost, http::Credentials, invalid};

#[cfg(feature = "host")]
use super::{link::Visitor, wire::Refuse};
#[cfg(feature = "host")]
use crate::pipe::PipeEnds;
#[cfg(feature = "host")]
use futures_util::{StreamExt as _, future::BoxFuture, stream::FuturesUnordered};
#[cfg(feature = "host")]
use std::{pin::Pin, sync::Arc};
#[cfg(feature = "host")]
use tokio_util::sync::CancellationToken;

#[cfg(feature = "host")]
mod window;

const ANSWER_WAIT: Duration = Duration::from_secs(25);
const CALLER_IDLE: Duration = Duration::from_mins(1);
const WAITING_ASKS: usize = 16;
#[cfg(feature = "host")]
const HOST_IDLE: Duration = Duration::from_mins(2);
#[cfg(feature = "host")]
const CALLS: usize = crate::limits::CALLS_MOST;

pub(crate) struct Ask {
    request: Value,
    reply: oneshot::Sender<Result<Value>>,
}

#[derive(Default)]
pub(crate) struct Lines {
    regular: std::sync::Mutex<BTreeMap<String, mpsc::Sender<Ask>>>,
    #[cfg(feature = "host")]
    windows: std::sync::OnceLock<Welcoming>,
}

/// Takes what another computer of the same person opens to a window here: who asks, what they open in
/// the words of the windows, and until when.
#[cfg(feature = "host")]
pub(crate) type Welcoming = Arc<
    dyn Fn(String, String, CancellationToken) -> BoxFuture<'static, Option<PipeEnds>> + Send + Sync,
>;

#[cfg(feature = "host")]
pub(crate) type Answering =
    Arc<dyn Fn(Value) -> Pin<Box<dyn Future<Output = Value> + Send>> + Send + Sync>;

pub(crate) async fn ask(network: &BackendClient, device: &str, request: Value) -> Result<Value> {
    let credentials = network.credentials()?;
    if !credentials.enrolled {
        return Err(Error::EnrollmentRequired);
    }
    let (reply, answer) = oneshot::channel();
    let mut ask = Ask { request, reply };
    for _ in 0..2 {
        let line = line(network, &credentials, device)?;
        match line.try_send(ask) {
            Ok(()) => {
                return tokio::time::timeout(ANSWER_WAIT, answer)
                    .await
                    .map_err(|_| Error::Text(text!("The other computer did not answer in time.")))?
                    .map_err(|_| Error::Text(connection_lost()))?;
            }
            Err(mpsc::error::TrySendError::Full(_)) => return Err(Error::Busy),
            Err(mpsc::error::TrySendError::Closed(returned)) => ask = returned,
        }
    }
    Err(Error::Closed)
}

fn line(
    network: &BackendClient,
    credentials: &Credentials,
    device: &str,
) -> Result<mpsc::Sender<Ask>> {
    let mut lines = network
        .inner
        .calls
        .regular
        .lock()
        .map_err(|_| Error::Closed)?;
    if let Some(line) = lines.get(device).filter(|line| !line.is_closed()) {
        return Ok(line.clone());
    }
    let (sender, asks) = mpsc::channel(WAITING_ASKS);
    lines.insert(device.to_owned(), sender.clone());
    drop(lines);
    tokio::spawn(run_line(
        network.clone(),
        credentials.clone(),
        device.to_owned(),
        asks,
    ));
    Ok(sender)
}

async fn run_line(
    network: BackendClient,
    credentials: Credentials,
    device: String,
    mut asks: mpsc::Receiver<Ask>,
) {
    let mut waiting = BTreeMap::new();
    let calling = async {
        let channel = connect(&network, &credentials, &device).await?;
        exchange(channel, &mut asks, &mut waiting).await
    };
    let lifetime = &credentials.account.lifetime;
    let result = lifetime
        .run_until_cancelled(calling)
        .await
        .unwrap_or(Err(Error::Stale));
    asks.close();
    let error = match result {
        Ok(()) => return,
        Err(error) => error.text(),
    };
    for reply in waiting.into_values() {
        drop(reply.send(Err(Error::Text(error.clone()))));
    }
    while let Ok(ask) = asks.try_recv() {
        drop(ask.reply.send(Err(Error::Text(error.clone()))));
    }
}

async fn exchange(
    mut channel: Channel<impl super::channel::Transport>,
    asks: &mut mpsc::Receiver<Ask>,
    waiting: &mut BTreeMap<String, oneshot::Sender<Result<Value>>>,
) -> Result<()> {
    let mut open = true;
    loop {
        if !open {
            waiting.retain(|_, reply| !reply.is_closed());
            if waiting.is_empty() {
                return Ok(());
            }
        }
        tokio::select! {
            // Keep old request IDs reserved until the queue drains. A late reply must
            // not satisfy a retry on the next line.
            () = std::future::poll_fn(|cx| {
                for reply in waiting.values_mut() {
                    if reply.poll_closed(cx).is_ready() {
                        return std::task::Poll::Ready(());
                    }
                }
                std::task::Poll::Pending
            }), if !open || !asks.is_closed() => asks.close(),
            ask = asks.recv(), if open => {
                let Some(Ask { request, reply }) = ask else {
                    open = false;
                    continue;
                };
                if reply.is_closed() {
                    continue;
                }
                if waiting.len() >= WAITING_ASKS {
                    drop(reply.send(Err(Error::Busy)));
                    continue;
                }
                let id = request["requestId"].as_str().unwrap_or_default().to_owned();
                if id.is_empty() || waiting.contains_key(&id) {
                    drop(reply.send(Err(Error::Text(text!("That request is already in progress.")))));
                    continue;
                }
                waiting.insert(id, reply);
                tokio::time::timeout(ANSWER_WAIT, channel.send(&Frame::Request(request)))
                    .await.map_err(|_| Error::Closed)??;
            }
            frame = channel.receive() => match frame? {
                Some((Frame::Answer(answer), _)) => {
                    if let Some(reply) = answer["requestId"].as_str().and_then(|id| waiting.remove(id)) {
                        drop(reply.send(Ok(answer)));
                    }
                }
                Some((Frame::Refuse(refuse), _)) => return Err(refuse.into()),
                Some(_) => return Err(invalid("The other computer sent a frame that a call does not use.")),
                None => return Err(Error::Closed),
            },
            () = tokio::time::sleep(CALLER_IDLE), if open && waiting.is_empty() => asks.close(),
        }
    }
}

async fn connect(
    network: &BackendClient,
    credentials: &Credentials,
    device: &str,
) -> Result<Channel<Pipe>> {
    if device == credentials.keys.device_id {
        return Err(Error::Text(text!("This is the computer that you use now.")));
    }
    let key = network
        .device_key(credentials, None, &credentials.user_id, device)
        .await?
        .ok_or_else(|| Error::Trust(text!("That computer is not an approved device of yours.")))?;
    let pipe = network.inner.link.call(device).await?;
    Channel::connect(pipe, &network.peers(credentials)?.keys, device, &key).await
}

#[cfg(feature = "host")]
pub(crate) fn answer(network: BackendClient, answering: Answering) {
    let (callers, mut calls) = mpsc::channel(CALLS);
    network.inner.link.take_calls(callers);
    tokio::spawn(async move {
        let mut running = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                () = network.inner.shutdown.cancelled() => break,
                caller = calls.recv() => match caller {
                    Some(caller) if running.len() < CALLS => {
                        running.spawn(take_call(network.clone(), caller, Arc::clone(&answering)));
                    }
                    Some(caller) => drop(caller),
                    None => break,
                },
                Some(_) = running.join_next(), if !running.is_empty() => {}
            }
        }
    });
}

#[cfg(feature = "host")]
async fn take_call(network: BackendClient, caller: Visitor, answering: Answering) {
    let Visitor { pipe, user, device } = caller;
    let result = async {
        let credentials = network.credentials()?;
        let peers = network.peers(&credentials)?;
        let mut channel = Channel::accept(pipe, &peers.keys).await?;
        let key = channel.peer_key()?;
        if let Err(refuse) = admit(&network, &credentials, (&user, &device), &key).await {
            channel.send(&Frame::Refuse(refuse)).await?;
            channel.close().await;
            return Ok(());
        }
        let ended = serve(
            &mut channel,
            &answering,
            &credentials,
            &network,
            device,
            key,
        )
        .await;
        if ended.is_ok() {
            channel.close().await;
        }
        ended
    }
    .await;
    if let Err(error) = result
        && !matches!(error, Error::Closed | Error::Stale)
    {
        tracing::warn!(%error, "a call from another device ended");
    }
}

#[cfg(feature = "host")]
async fn admit(
    network: &BackendClient,
    credentials: &Credentials,
    (user, device): (&str, &str),
    key: &[u8],
) -> std::result::Result<(), Refuse> {
    if user != credentials.user_id {
        return Err(Refuse::access(text!(
            "Only your own devices can use this computer."
        )));
    }
    match network.device_key(credentials, None, user, device).await {
        Ok(Some(approved)) if approved == key => Ok(()),
        Err(error) if error.unanswered() => Err(Refuse::unchecked()),
        Ok(_) | Err(_) => Err(Refuse::access(text!("This device is not approved."))),
    }
}

#[cfg(feature = "host")]
async fn serve(
    channel: &mut Channel<Pipe>,
    answering: &Answering,
    credentials: &Credentials,
    network: &BackendClient,
    device: String,
    key: Vec<u8>,
) -> Result<()> {
    let mut answers = FuturesUnordered::new();
    let mut first = true;
    loop {
        tokio::select! {
            () = credentials.account.lifetime.cancelled() => return Err(Error::Stale),
            frame = channel.receive(), if answers.len() < WAITING_ASKS => match frame? {
                Some((Frame::Request(request), _)) => {
                    first = false;
                    answers.push(answering(request));
                }
                Some((Frame::PipeOpen {pipe, key: pipe_key, name}, _)) if first => {
                    return window::accept(network, credentials, device, &key, channel, pipe, &pipe_key, &name).await;
                }
                Some(_) => return Err(invalid("The other device sent a frame that a call does not use.")),
                None => return Ok(()),
            },
            Some(answer) = answers.next(), if !answers.is_empty() => {
                channel.send(&Frame::Answer(answer)).await?;
            }
            () = tokio::time::sleep(HOST_IDLE), if answers.is_empty() => return Ok(()),
        }
    }
}

#[cfg(all(test, feature = "host"))]
mod tests;
