//! A session of this computer that others can view: whom it is shared with, and what serves it.

use std::sync::{Arc, atomic::AtomicBool};

use tokio::sync::{Mutex, Notify, RwLock, mpsc};
use tokio_util::sync::CancellationToken;

use super::{Lines, stay_reachable};
use crate::network::{
    BackendClient, HostRequest, LocalPublication, PublicationOutput, PublishedStatus,
    http::Credentials, wire::SessionDto,
};

impl LocalPublication {
    pub(in crate::network) fn matches(&self, dto: &SessionDto, credentials: &Credentials) -> bool {
        self.session_id == dto.id
            && self.incarnation_id == dto.incarnation_id
            && dto.host_device_id == credentials.keys.device_id
            && dto.owner_user_id == credentials.user_id
            && self.dosi == dto.dosi
    }
}

/// Readers must see the owner's choices and the server's report from the same update.
pub(in crate::network) struct Sharing {
    pub(in crate::network) local: LocalPublication,
    pub(in crate::network) reported: SessionDto,
}

pub(crate) struct Publication {
    pub(in crate::network) drained: CancellationToken,
    pub(in crate::network) sharing: RwLock<Sharing>,
    /// Ends when the session does, or the sign-in that shares it.
    pub cancel: CancellationToken,
    pub refresh: Notify,
    // Serialize writes per session. A retry may only remove access. Do not replay a grant.
    pub(in crate::network) pending_revocations: Mutex<bool>,
    pub(super) closing: AtomicBool,
    pub(super) requests: mpsc::Sender<HostRequest>,
    pub(super) status: PublishedStatus,
    pub(super) lines: Arc<Lines>,
}

impl Publication {
    pub(crate) fn new(
        info: LocalPublication,
        requests: mpsc::Sender<HostRequest>,
        status: PublishedStatus,
        dto: SessionDto,
        cancel: CancellationToken,
    ) -> Self {
        Self {
            sharing: RwLock::new(Sharing {
                local: info,
                reported: dto,
            }),
            cancel,
            refresh: Notify::new(),
            drained: CancellationToken::new(),
            pending_revocations: Mutex::new(false),
            closing: AtomicBool::new(false),
            requests,
            status,
            lines: Arc::default(),
        }
    }

    pub(crate) async fn clear_sharing(&self) {
        let mut pending = self.pending_revocations.lock().await;
        let info = &mut self.sharing.write().await.local;
        info.shared_with.clear();
        info.project_id = None;
        *pending = false;
    }

    pub(crate) fn invalidate(&self) {
        self.refresh.notify_one();
    }
}

/// Lets others view the session. `output` is what it says from now on.
pub(crate) fn spawn_host(
    network: BackendClient,
    publication: Arc<Publication>,
    output: PublicationOutput,
) {
    tokio::spawn(async move {
        let _completion = publication.drained.drop_guard_ref();
        publication
            .cancel
            .run_until_cancelled(stay_reachable(&network, &publication, output))
            .await;
    });
}
