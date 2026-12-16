use std::{io, time::Duration};

use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

use super::{
    Command, Failure, MAX_REPLY, MAX_REQUEST, Open, Operation, Outcome, Reply, Request, VERSION,
};

/// One connection per grant generation. A cancelled read must not be followed by another
/// action: the outstanding reply could be part-way through its frame.
pub struct Client<S> {
    stream: S,
    generation: String,
    sequence: u64,
    waiting: bool,
    writing: bool,
    body: Vec<u8>,
    offset: usize,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Client<S> {
    pub async fn open(stream: S, open: Open) -> Result<Self, Failure> {
        let mut client = Self {
            stream,
            generation: open.generation.clone(),
            sequence: 0,
            waiting: false,
            writing: false,
            body: vec![0; 4],
            offset: 0,
        };
        client.send(&open).await.map_err(|_| Failure::Unsupported)?;
        match client.receive().await? {
            Outcome::Ready { version: VERSION } => Ok(client),
            Outcome::Failed { code } => Err(code),
            _ => Err(Failure::Unsupported),
        }
    }

    pub async fn call(&mut self, operation: Operation) -> Result<Outcome, Failure> {
        if self.waiting || !operation.valid() || matches!(operation, Operation::Stop {}) {
            return Err(Failure::Refused);
        }
        self.issue(Command::Perform(operation)).await?;
        let answer = self.receive().await?;
        match answer {
            Outcome::Ready { .. } | Outcome::Checked | Outcome::Stopped => {
                Err(Failure::OutcomeUnknown)
            }
            _ => Ok(answer),
        }
    }

    pub async fn check(&mut self) -> Result<(), Failure> {
        if self.waiting {
            return Err(Failure::OutcomeUnknown);
        }
        self.issue(Command::Check).await?;
        match self.receive().await? {
            Outcome::Checked => Ok(()),
            Outcome::Failed { code } => Err(code),
            _ => Err(Failure::OutcomeUnknown),
        }
    }

    pub async fn stop(mut self) -> bool {
        if self.writing {
            // A partial command cannot be completed or followed by another frame.
            return false;
        }
        let confirmed = async {
            if self.acknowledged().await != Some(true) {
                return false;
            }
            // The bridge closes its writer only after the owned process has exited.
            matches!(self.stream.read(&mut [0; 1]).await, Ok(0))
        };
        matches!(
            tokio::time::timeout(Duration::from_secs(3), confirmed).await,
            Ok(true)
        )
    }

    async fn acknowledged(&mut self) -> Option<bool> {
        let earlier = self.waiting;
        self.issue(Command::Perform(Operation::Stop {}))
            .await
            .ok()?;
        if earlier {
            let reply = self.read().await.ok()?;
            if reply.sequence == self.sequence {
                return Some(matches!(reply.outcome, Outcome::Stopped));
            }
            if reply.sequence.checked_add(1) != Some(self.sequence) {
                return None;
            }
        }
        Some(matches!(self.receive().await, Ok(Outcome::Stopped)))
    }

    async fn issue(&mut self, command: Command) -> Result<(), Failure> {
        self.sequence = self.sequence.checked_add(1).ok_or(Failure::Refused)?;
        self.send(&Request {
            generation: self.generation.clone(),
            sequence: self.sequence,
            command,
        })
        .await
    }

    async fn send(&mut self, body: &impl serde::Serialize) -> Result<(), Failure> {
        let mut frame = Vec::new();
        super::write_frame(&mut frame, body, MAX_REQUEST).map_err(|_| Failure::Refused)?;
        self.waiting = true;
        self.writing = true;
        self.stream
            .write_all(&frame)
            .await
            .map_err(|_| Failure::OutcomeUnknown)?;
        self.writing = false;
        Ok(())
    }

    async fn receive(&mut self) -> Result<Outcome, Failure> {
        let reply = self.read().await.map_err(|_| Failure::OutcomeUnknown)?;
        if reply.sequence != self.sequence {
            return Err(Failure::OutcomeUnknown);
        }
        self.waiting = false;
        Ok(reply.outcome)
    }

    async fn fill(&mut self) -> io::Result<()> {
        while self.offset < self.body.len() {
            let n = self.stream.read(&mut self.body[self.offset..]).await?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.offset += n;
        }
        Ok(())
    }

    async fn read(&mut self) -> io::Result<Reply> {
        if self.body.len() == 4 {
            self.fill().await?;
            let size = u32::from_be_bytes(
                self.body[..4]
                    .try_into()
                    .map_err(|_| io::ErrorKind::InvalidData)?,
            ) as usize;
            if !(5..=MAX_REPLY).contains(&size) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            self.body.resize(size, 0);
            self.offset = 0;
        }
        self.fill().await?;
        let reply: Reply =
            serde_json::from_slice(&self.body).map_err(|_| io::ErrorKind::InvalidData)?;
        self.body.truncate(4);
        self.offset = 0;
        if reply.generation != self.generation {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Window, write_frame};

    #[tokio::test]
    async fn interrupted_receipts_require_a_matching_stop_and_process_exit() {
        let frame = |generation: &str, sequence, outcome| {
            let mut data = Vec::new();
            let reply = Reply {
                generation: generation.into(),
                sequence,
                outcome,
            };
            write_frame(&mut data, &reply, MAX_REPLY).unwrap();
            data
        };
        let ready = frame("current", 0, Outcome::Ready { version: VERSION });
        let previous = frame(
            "current",
            1,
            Outcome::Failed {
                code: Failure::Refused,
            },
        );
        for (generation, sequence, confirmed) in [
            ("current", 2, true),
            ("old", 2, false),
            ("current", 3, false),
        ] {
            for (cut, checking) in [1, 4, previous.len() - 1]
                .into_iter()
                .flat_map(|cut| [(cut, false), (cut, true)])
            {
                let (pipe, mut worker) = tokio::io::duplex(4096);
                worker.write_all(&ready).await.unwrap();
                let mut client = Client::open(
                    pipe,
                    Open {
                        version: VERSION,
                        window: Window { pid: 7, id: 1 },
                        generation: "current".into(),
                        directed: false,
                    },
                )
                .await
                .unwrap();
                worker.write_all(&previous[..cut]).await.unwrap();
                let pending = async {
                    if checking {
                        client.check().await
                    } else {
                        client
                            .call(Operation::Inspect {
                                find: None,
                                image: false,
                            })
                            .await
                            .map(|_| ())
                    }
                };
                tokio::select! {
                    biased;
                    _ = pending => panic!("incomplete frame"),
                    () = std::future::ready(()) => {}
                }
                worker.write_all(&previous[cut..]).await.unwrap();
                worker
                    .write_all(&frame(generation, sequence, Outcome::Stopped))
                    .await
                    .unwrap();
                worker.shutdown().await.unwrap();
                assert_eq!(client.stop().await, confirmed);
            }
        }
    }
}
