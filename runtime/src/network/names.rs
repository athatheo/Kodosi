//! Where Kodosi's servers are. A device that wakes up reaches them at once, but the lookup of their
//! names can stay without an answer for a long while after that.

use std::{
    collections::BTreeMap,
    io,
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use futures_util::future::BoxFuture;
use reqwest::{
    Url,
    dns::{Addrs, Name, Resolve, Resolving},
};
use tokio::net::TcpStream;

use crate::saver::Saver;

/// A lookup answers within some milliseconds, or takes long.
const PATIENCE: Duration = Duration::from_millis(300);

type Lookup = fn(String) -> BoxFuture<'static, io::Result<Vec<IpAddr>>>;

/// Looks up names, and remembers where the servers were the last time.
#[derive(Clone)]
pub(crate) struct Names(Arc<Kept>);

struct Kept {
    servers: Mutex<BTreeMap<String, Server>>,
    look_up: Lookup,
    saver: Saver,
}

#[derive(Default)]
struct Server {
    addresses: Vec<IpAddr>,
    /// The last lookup took too long and none has answered since, so nobody waits for the next one.
    late: bool,
    /// The newest lookup, and the newest that answered. What an older one finds counts no more.
    asked: u64,
    answered: u64,
}

impl Names {
    pub(crate) fn load<'a>(file: PathBuf, servers: impl IntoIterator<Item = &'a Url>) -> Self {
        Self::with(file, servers, |host| {
            Box::pin(async move {
                let found = tokio::net::lookup_host((host, 0)).await?;
                Ok(found.map(|address| address.ip()).collect())
            })
        })
    }

    fn with<'a>(
        file: PathBuf,
        servers: impl IntoIterator<Item = &'a Url>,
        look_up: Lookup,
    ) -> Self {
        let (saved, saver): (BTreeMap<String, Vec<IpAddr>>, _) =
            Saver::load(file, "the addresses of the servers");
        let servers = servers.into_iter().filter_map(Url::host_str).map(|host| {
            let addresses = saved.get(host).cloned().unwrap_or_default();
            let server = Server {
                addresses,
                ..Server::default()
            };
            (host.to_owned(), server)
        });
        Self(Arc::new(Kept {
            servers: Mutex::new(servers.collect()),
            look_up,
            saver,
        }))
    }

    fn servers(&self) -> MutexGuard<'_, BTreeMap<String, Server>> {
        self.0
            .servers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The addresses of this name. Those of a server that the last lookup found count when this one
    /// takes too long.
    async fn find(&self, host: &str) -> io::Result<Vec<IpAddr>> {
        let (number, known, late) = match self.servers().get_mut(host) {
            Some(server) => {
                server.asked += 1;
                (server.asked, server.addresses.clone(), server.late)
            }
            None => (0, Vec::new(), false),
        };
        let (names, name) = (self.clone(), host.to_owned());
        // It goes on when nobody waits any more, so that the next one has its answer.
        let mut looking = tokio::spawn(async move {
            let found = (names.0.look_up)(name.clone()).await?;
            names.learn(&name, number, &found);
            Ok::<_, io::Error>(found)
        });
        if known.is_empty() {
            return looking.await.map_err(io::Error::other)?;
        }
        let patience = if late { Duration::ZERO } else { PATIENCE };
        let looked = tokio::time::timeout(patience, &mut looking).await;
        if looked.is_err()
            && let Some(server) = self.servers().get_mut(host)
        {
            server.late = true;
        }
        match looked {
            Ok(Ok(Ok(found))) if !found.is_empty() => Ok(found),
            _ => Ok(known),
        }
    }

    fn learn(&self, host: &str, number: u64, found: &[IpAddr]) {
        let mut servers = self.servers();
        let newer = |server: &&mut Server| !found.is_empty() && number > server.answered;
        let Some(server) = servers.get_mut(host).filter(newer) else {
            return;
        };
        (server.answered, server.late) = (number, false);
        let before = std::mem::replace(&mut server.addresses, found.to_vec());
        if before.len() != found.len() || !before.iter().all(|address| found.contains(address)) {
            let addresses = servers
                .iter()
                .map(|(host, server)| (host, &server.addresses));
            self.0
                .saver
                .save_json(&addresses.collect::<BTreeMap<_, _>>());
        }
    }

    /// Opens a connection to the server of this address.
    pub(super) async fn connect(&self, url: &Url) -> io::Result<TcpStream> {
        let (host, port) = url
            .host_str()
            .zip(url.port_or_known_default())
            .ok_or(io::ErrorKind::InvalidInput)?;
        let found = self.find(host.trim_matches(['[', ']'])).await?;
        let addresses = found
            .into_iter()
            .map(|address| SocketAddr::new(address, port));
        let stream = TcpStream::connect(&*addresses.collect::<Vec<_>>()).await?;
        stream.set_nodelay(true)?;
        Ok(stream)
    }
}

impl Resolve for Names {
    fn resolve(&self, name: Name) -> Resolving {
        let names = self.clone();
        Box::pin(async move {
            let found = names.find(name.as_str()).await?;
            let found = found.into_iter().map(|address| SocketAddr::new(address, 0));
            Ok(Box::new(found) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_server_is_reached_where_it_was_while_nobody_answers_for_its_name() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("names.json");
        let server = Url::parse("https://api.example.com").unwrap();
        let address: IpAddr = "192.0.2.7".parse().unwrap();

        let awake = Names::with(file.clone(), [&server], |_| {
            Box::pin(async { Ok(vec!["192.0.2.7".parse().unwrap()]) })
        });
        assert_eq!(awake.find("api.example.com").await.unwrap(), [address]);
        awake.0.saver.saved().await;

        // A self-hosted issuer can share the API's hostname.
        let issuer = server.join("auth").unwrap();
        let waking = Names::with(file, [&server, &issuer], |_| {
            Box::pin(async {
                tokio::time::sleep(Duration::from_secs(30)).await;
                Ok(Vec::new())
            })
        });
        let begun = tokio::time::Instant::now();
        assert_eq!(waking.find("api.example.com").await.unwrap(), [address]);
        assert_eq!(begun.elapsed(), PATIENCE);
        assert_eq!(waking.find("api.example.com").await.unwrap(), [address]);
        assert_eq!(begun.elapsed(), PATIENCE, "the next one waits no more");
    }
}
