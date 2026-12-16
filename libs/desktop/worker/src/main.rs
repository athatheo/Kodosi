mod driver;

use std::io::{self, IsTerminal};

use desktop::{
    Command, Failure, MAX_REPLY, MAX_REQUEST, Open, Operation, Outcome, Reply, Request, VERSION,
};
use tokio::sync::{mpsc, oneshot};

fn receive(generation: &str, work: mpsc::Sender<Request>, stop: oneshot::Sender<u64>) {
    let _revoke = std::mem::DropGuard::new((), |()| cua_driver_core::revoke_input());
    let mut input = io::stdin().lock();
    for next in 1.. {
        let Ok(request) = desktop::read_frame::<Request>(&mut input, MAX_REQUEST) else {
            return;
        };
        if request.generation != generation
            || request.sequence != next
            || matches!(&request.command, Command::Perform(op) if !op.valid())
        {
            return;
        }
        if matches!(request.command, Command::Perform(Operation::Stop {})) {
            cua_driver_core::revoke_input();
            let _ = stop.send(next);
            return;
        }
        if work.try_send(request).is_err() {
            return;
        }
    }
}

#[tokio::main(worker_threads = 2)]
async fn main() -> io::Result<()> {
    if io::stdin().is_terminal() || io::stdout().is_terminal() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let open: Open = desktop::read_frame(io::stdin().lock(), MAX_REQUEST)?;
    if open.version != VERSION
        || open.window.pid == 0
        || open.window.id == 0
        || open.generation.len() != 32
        || !open.generation.bytes().all(|c| c.is_ascii_hexdigit())
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let reply = |sequence, outcome| {
        let message = Reply {
            generation: open.generation.clone(),
            sequence,
            outcome,
        };
        desktop::write_frame(io::stdout().lock(), &message, MAX_REPLY)
    };
    let (sender, mut jobs) = mpsc::channel(1);
    let (stop, mut stopping) = oneshot::channel();
    let generation = open.generation.clone();
    std::thread::Builder::new()
        .name("desktop-input".into())
        .spawn(move || receive(&generation, sender, stop))?;
    let mut driver = match driver::Driver::open(&open) {
        Ok(driver) => driver,
        Err(code) => return reply(0, Outcome::Failed { code }),
    };
    reply(0, Outcome::Ready { version: VERSION })?;
    let mut drained = true;
    let last = loop {
        let request = tokio::select! {
            biased;
            stop = &mut stopping => break stop.ok(),
            request = jobs.recv() => match request {
                Some(request) => request,
                None => break None,
            }
        };
        let effectful = matches!(
            request.command,
            Command::Perform(
                Operation::Act { .. } | Operation::ClickAt { .. } | Operation::Drag { .. }
            )
        );
        let work = driver.perform(request.command);
        tokio::pin!(work);
        let outcome = tokio::select! {
            biased;
            stop = &mut stopping => {
                if effectful {
                    // The gate is already shut. Let a native down/up pair finish its release.
                    drained = tokio::time::timeout(std::time::Duration::from_secs(1),&mut work).await.is_ok();
                }
                break stop.ok();
            }
            result = &mut work => result.unwrap_or_else(|code| Outcome::Failed { code }),
        };
        reply(request.sequence, outcome)?;
    };
    let closed = driver.close().await;
    if let Some(sequence) = last {
        reply(
            sequence,
            if closed && drained {
                Outcome::Stopped
            } else {
                Outcome::Failed {
                    code: Failure::OutcomeUnknown,
                }
            },
        )?;
    }
    Ok(())
}
