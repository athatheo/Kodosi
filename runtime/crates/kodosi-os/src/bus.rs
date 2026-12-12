use std::{sync::mpsc, thread, time::Duration};

use zbus::{Connection, connection::Builder};

const LIMIT: Duration = Duration::from_secs(3);

pub(crate) fn ask_session<T: Send + 'static>(
    question: impl AsyncFnOnce(&Connection) -> Option<T> + Send + 'static,
) -> Option<T> {
    ask(Builder::session, question)
}

pub(crate) fn ask_system<T: Send + 'static>(
    question: impl AsyncFnOnce(&Connection) -> Option<T> + Send + 'static,
) -> Option<T> {
    ask(Builder::system, question)
}

pub(crate) fn ask_on<T: Send + 'static>(
    connection: Connection,
    question: impl AsyncFnOnce(&Connection) -> Option<T> + Send + 'static,
) -> Option<T> {
    within(LIMIT, async move || question(&connection).await)
}

fn ask<T: Send + 'static>(
    bus: fn() -> Builder<'static>,
    question: impl AsyncFnOnce(&Connection) -> Option<T> + Send + 'static,
) -> Option<T> {
    within(LIMIT, async move || {
        let connection = bus().method_timeout(LIMIT).build().await.ok()?;
        question(&connection).await
    })
}

fn within<T: Send + 'static>(
    limit: Duration,
    work: impl AsyncFnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    // A method timeout starts after authentication. Cancel a stalled handshake
    // on the worker too, even if the caller has already stopped waiting.
    let deadline = tokio::time::Instant::now() + limit;
    let (answer, answered) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("kodosi-bus".into())
        .spawn(move || {
            let value = zbus::block_on(async {
                tokio::time::timeout_at(deadline, work())
                    .await
                    .ok()
                    .flatten()
            });
            drop(answer.send(value));
        })
        .ok()?;
    answered.recv_timeout(limit).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bus_that_never_answers_releases_both_the_caller_and_the_worker() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("bus.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let address = format!("unix:path={}", socket.display());
        let (worker, finished) = mpsc::channel::<()>();
        let started = std::time::Instant::now();
        let answer = within(Duration::from_millis(300), async move || {
            let _worker = worker;
            Builder::address(address.as_str())
                .build()
                .await
                .ok()
                .map(drop)
        });
        assert!(answer.is_none());
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(
            finished.recv_timeout(Duration::from_secs(2)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        drop(listener);
    }
}
